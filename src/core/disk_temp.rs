use std::collections::HashMap;

/// Ambang batas standar (fallback) apabila sensor disk tidak melaporkan ambang hardware.
pub const DEFAULT_WARM_THRESHOLD_C: i16 = 48;
pub const DEFAULT_HOT_THRESHOLD_C: i16 = 60;

/// Status kesehatan suhu disk untuk pewarnaan badge & peringatan Toast.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum DiskTempHealth {
    Normal,
    Warm,
    Hot,
}

impl DiskTempHealth {
    pub fn label(self) -> &'static str {
        match self {
            DiskTempHealth::Normal => "Normal",
            DiskTempHealth::Warm => "Hangat",
            DiskTempHealth::Hot => "Panas",
        }
    }
}

/// Sumber API tempat pembacaan suhu berhasil diambil.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum DiskTempSource {
    StorageProperty,
    NvmeHealthLog,
    AtaSmart,
}

impl DiskTempSource {
    pub fn label(self) -> &'static str {
        match self {
            DiskTempSource::StorageProperty => "Win32 Storage Property (NVMe/SATA)",
            DiskTempSource::NvmeHealthLog => "NVMe SMART / Health Log (0x02)",
            DiskTempSource::AtaSmart => "SATA S.M.A.R.T.",
        }
    }
}

/// Hasil pembacaan sensor suhu yang valid.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct DiskTempReading {
    pub temp_c: i16,
    pub warning_c: Option<i16>,
    pub critical_c: Option<i16>,
    pub health: DiskTempHealth,
    pub source: DiskTempSource,
    pub extra_sensors: Vec<i16>,
}

impl DiskTempReading {
    /// Ambang batas efektif (Hangat, Panas) yang dipakai untuk klasifikasi warna.
    pub fn effective_thresholds(&self) -> (i16, i16, bool) {
        effective_thresholds(self.warning_c, self.critical_c)
    }
}

/// Status ketersediaan pembacaan suhu pada sebuah drive.
#[derive(Debug, Clone, PartialEq, Eq, Default)]
pub enum DiskTempStatus {
    Available(DiskTempReading),
    RequiresAdmin,
    #[default]
    Unavailable,
}

/// Metadata perangkat keras & suhu disk fisik yang melekat pada `DriveInfo`.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct DiskHardwareInfo {
    pub physical_disk_number: Option<u32>,
    pub model: Option<String>,
    pub bus_type: Option<String>,
    pub temp: DiskTempStatus,
}

/// Memvalidasi apakah nilai ambang suhu dari hardware masuk akal (bukan `0x7FFF` / 0 / negatif).
fn sanitize_threshold(val: Option<i16>, min_c: i16, max_c: i16) -> Option<i16> {
    val.filter(|&v| v >= min_c && v <= max_c)
}

/// Mengembalikan `(warn_c, hot_c, is_from_sensor)`.
pub fn effective_thresholds(warning_c: Option<i16>, critical_c: Option<i16>) -> (i16, i16, bool) {
    let warn = sanitize_threshold(warning_c, 40, 95);
    let crit = sanitize_threshold(critical_c, 45, 110);

    match (warn, crit) {
        (Some(w), Some(c)) if c > w => (w, c, true),
        (Some(w), _) => (w, (w + 10).min(110), true),
        (None, Some(c)) => ((c - 10).max(40), c, true),
        (None, None) => (DEFAULT_WARM_THRESHOLD_C, DEFAULT_HOT_THRESHOLD_C, false),
    }
}

/// Mengklasifikasikan suhu disk (`temp_c`) berdasarkan ambang bawaan sensor dengan fallback standar.
pub fn classify_temperature(
    temp_c: i16,
    warning_c: Option<i16>,
    critical_c: Option<i16>,
) -> DiskTempHealth {
    let (warn_c, hot_c, _) = effective_thresholds(warning_c, critical_c);
    if temp_c >= hot_c {
        DiskTempHealth::Hot
    } else if temp_c >= warn_c {
        DiskTempHealth::Warm
    } else {
        DiskTempHealth::Normal
    }
}

/// Mem-parse buffer biner `STORAGE_TEMPERATURE_DATA_DESCRIPTOR` (Win32 `StorageDeviceTemperatureProperty`).
pub fn parse_storage_temperature_descriptor(bytes: &[u8]) -> Option<DiskTempReading> {
    // Header 24 byte: Version(4) + Size(4) + Critical(2) + Warning(2) + InfoCount(2) + Reserved0(2) + Reserved1(8)
    if bytes.len() < 24 + 16 {
        return None;
    }
    let raw_crit = i16::from_le_bytes([bytes[8], bytes[9]]);
    let raw_warn = i16::from_le_bytes([bytes[10], bytes[11]]);
    let info_count = u16::from_le_bytes([bytes[12], bytes[13]]) as usize;
    if info_count == 0 {
        return None;
    }

    let max_possible = (bytes.len() - 24) / 16;
    let count = info_count.min(max_possible).min(16);

    let mut primary_temp: Option<i16> = None;
    let mut primary_over_thresh: Option<i16> = None;
    let mut extra_sensors = Vec::new();

    for i in 0..count {
        let off = 24 + i * 16;
        let temp = i16::from_le_bytes([bytes[off + 2], bytes[off + 3]]);
        let over = i16::from_le_bytes([bytes[off + 4], bytes[off + 5]]);

        // Validasi rentang wajar Celsius (menolak 0x7FFF / nilai sensor tidak aktif)
        if !(-20..=130).contains(&temp) {
            continue;
        }
        if primary_temp.is_none() {
            primary_temp = Some(temp);
            primary_over_thresh = sanitize_threshold(Some(over), 40, 100);
        } else {
            extra_sensors.push(temp);
        }
    }

    let temp_c = primary_temp?;
    let warning_c = sanitize_threshold(Some(raw_warn), 40, 95).or(primary_over_thresh);
    let critical_c = sanitize_threshold(Some(raw_crit), 45, 110);
    let health = classify_temperature(temp_c, warning_c, critical_c);

    Some(DiskTempReading {
        temp_c,
        warning_c,
        critical_c,
        health,
        source: DiskTempSource::StorageProperty,
        extra_sensors,
    })
}

/// Mem-parse 512-byte NVMe SMART / Health Information Log (Log Page `0x02`).
/// Byte `1..3` = Composite Temperature (Kelvin, LE); byte `200..216` = 8 sensor tambahan (Kelvin, LE).
pub fn parse_nvme_health_log(log_bytes: &[u8]) -> Option<DiskTempReading> {
    if log_bytes.len() < 216 {
        return None;
    }
    let comp_kelvin = u16::from_le_bytes([log_bytes[1], log_bytes[2]]);
    let mut primary_c: Option<i16> = kelvin_to_valid_celsius(comp_kelvin);
    let mut extra_sensors = Vec::new();

    for i in 0..8 {
        let off = 200 + i * 2;
        let k = u16::from_le_bytes([log_bytes[off], log_bytes[off + 1]]);
        if let Some(c) = kelvin_to_valid_celsius(k) {
            if primary_c.is_none() {
                primary_c = Some(c);
            } else {
                extra_sensors.push(c);
            }
        }
    }

    let temp_c = primary_c?;
    let health = classify_temperature(temp_c, None, None);
    Some(DiskTempReading {
        temp_c,
        warning_c: None,
        critical_c: None,
        health,
        source: DiskTempSource::NvmeHealthLog,
        extra_sensors,
    })
}

fn kelvin_to_valid_celsius(kelvin: u16) -> Option<i16> {
    if kelvin == 0 {
        return None;
    }
    let c = kelvin as i32 - 273;
    if (-20..=130).contains(&c) {
        Some(c as i16)
    } else {
        None
    }
}

/// Mem-parse sektor 512-byte tabel atribut S.M.A.R.T. (fallback SATA HDD/SSD).
/// Prioritas atribut: `194 (0xC2)` Temperature_Celsius -> `190 (0xBE)` Airflow -> `231 (0xE7)`.
pub fn parse_smart_temperature_table(sector: &[u8]) -> Option<DiskTempReading> {
    if sector.len() < 2 + 30 * 12 {
        return None;
    }

    let mut attr_194: Option<i16> = None;
    let mut attr_190: Option<i16> = None;
    let mut attr_231: Option<i16> = None;

    for i in 0..30 {
        let off = 2 + i * 12;
        let id = sector[off];
        if id == 0 {
            continue;
        }
        let raw_c = sector[off + 5] as i16;
        if !(1..=120).contains(&raw_c) {
            continue;
        }
        match id {
            194 => attr_194 = Some(raw_c),
            190 => attr_190 = Some(raw_c),
            231 => attr_231 = Some(raw_c),
            _ => {}
        }
    }

    let temp_c = attr_194.or(attr_190).or(attr_231)?;
    let health = classify_temperature(temp_c, None, None);

    Some(DiskTempReading {
        temp_c,
        warning_c: None,
        critical_c: None,
        health,
        source: DiskTempSource::AtaSmart,
        extra_sensors: Vec::new(),
    })
}

/// Mem-parse `STORAGE_DEVICE_DESCRIPTOR` untuk mengekstrak nama model disk & tipe bus.
pub fn parse_storage_device_descriptor(bytes: &[u8]) -> (Option<String>, Option<String>) {
    if bytes.len() < 32 {
        return (None, None);
    }
    let vendor_off = u32::from_le_bytes([bytes[12], bytes[13], bytes[14], bytes[15]]) as usize;
    let product_off = u32::from_le_bytes([bytes[16], bytes[17], bytes[18], bytes[19]]) as usize;
    let bus_code = u32::from_le_bytes([bytes[28], bytes[29], bytes[30], bytes[31]]);

    let vendor = read_c_string(bytes, vendor_off);
    let product = read_c_string(bytes, product_off);

    let model = match (vendor, product) {
        (Some(v), Some(p)) => {
            if p.to_ascii_lowercase().starts_with(&v.to_ascii_lowercase()) {
                Some(p)
            } else {
                Some(format!("{v} {p}"))
            }
        }
        (None, Some(p)) => Some(p),
        (Some(v), None) => Some(v),
        (None, None) => None,
    };

    let bus = match bus_code {
        1 => Some("SCSI"),
        2 => Some("ATAPI"),
        3 => Some("ATA"),
        7 => Some("USB"),
        8 => Some("RAID"),
        10 => Some("SAS"),
        11 => Some("SATA"),
        12 => Some("SD"),
        13 => Some("MMC"),
        14 => Some("Virtual"),
        17 => Some("NVMe"),
        18 => Some("SCM"),
        _ => None,
    }
    .map(str::to_owned);

    (model, bus)
}

fn read_c_string(buf: &[u8], offset: usize) -> Option<String> {
    if offset == 0 || offset >= buf.len() {
        return None;
    }
    let slice = &buf[offset..];
    let end = slice.iter().position(|&b| b == 0).unwrap_or(slice.len());
    let s = String::from_utf8_lossy(&slice[..end]).trim().to_owned();
    if s.is_empty() {
        None
    } else {
        Some(s)
    }
}

/// Mengambil informasi hardware & suhu untuk sekumpulan huruf drive (mis. `["C:", "D:", "E:"]`).
/// Melakukan deduplikasi per `PhysicalDriveN` agar partisi pada disk fisik yang sama hanya di-query 1x.
#[cfg(windows)]
pub fn query_hardware_for_letters(
    letters: &[String],
    is_admin: bool,
) -> HashMap<String, DiskHardwareInfo> {
    let mut letter_to_disk: Vec<(String, Option<u32>)> = Vec::with_capacity(letters.len());
    let mut disk_cache: HashMap<u32, DiskHardwareInfo> = HashMap::new();

    for letter in letters {
        let disk_num = query_volume_disk_number(letter);
        letter_to_disk.push((letter.clone(), disk_num));
        if let Some(num) = disk_num {
            disk_cache
                .entry(num)
                .or_insert_with(|| query_physical_disk_info(num, is_admin));
        }
    }

    let mut out = HashMap::with_capacity(letters.len());
    for (letter, disk_num) in letter_to_disk {
        let info = match disk_num {
            Some(num) => disk_cache.get(&num).cloned().unwrap_or_else(|| DiskHardwareInfo {
                physical_disk_number: Some(num),
                model: None,
                bus_type: None,
                temp: if is_admin {
                    DiskTempStatus::Unavailable
                } else {
                    DiskTempStatus::RequiresAdmin
                },
            }),
            None => DiskHardwareInfo {
                physical_disk_number: None,
                model: None,
                bus_type: None,
                temp: if is_admin {
                    DiskTempStatus::Unavailable
                } else {
                    DiskTempStatus::RequiresAdmin
                },
            },
        };
        out.insert(letter, info);
    }
    out
}

#[cfg(not(windows))]
pub fn query_hardware_for_letters(
    letters: &[String],
    is_admin: bool,
) -> HashMap<String, DiskHardwareInfo> {
    letters
        .iter()
        .map(|l| {
            (
                l.clone(),
                DiskHardwareInfo {
                    physical_disk_number: None,
                    model: None,
                    bus_type: None,
                    temp: if is_admin {
                        DiskTempStatus::Unavailable
                    } else {
                        DiskTempStatus::RequiresAdmin
                    },
                },
            )
        })
        .collect()
}

// ============================================================================
// Win32 Native IOCTL Implementation (kernel32.dll — 0 crate eksternal)
// ============================================================================

#[cfg(windows)]
mod win32_ioctl {
    use super::*;
    use std::ffi::c_void;
    use windows_sys::Win32::Foundation::{CloseHandle, HANDLE, INVALID_HANDLE_VALUE};
    use windows_sys::Win32::Storage::FileSystem::{
        CreateFileW, FILE_SHARE_READ, FILE_SHARE_WRITE, OPEN_EXISTING,
    };

    const GENERIC_READ: u32 = 0x8000_0000;
    const GENERIC_WRITE: u32 = 0x4000_0000;
    const IOCTL_STORAGE_GET_DEVICE_NUMBER: u32 = 0x002D_1080;
    const IOCTL_STORAGE_QUERY_PROPERTY: u32 = 0x002D_1400;
    const SMART_RCV_DRIVE_DATA: u32 = 0x0007_C088;

    const STORAGE_DEVICE_PROPERTY: u32 = 0;
    const STORAGE_ADAPTER_PROTOCOL_SPECIFIC_PROPERTY: u32 = 49;
    const STORAGE_DEVICE_PROTOCOL_SPECIFIC_PROPERTY: u32 = 50;
    const STORAGE_ADAPTER_TEMPERATURE_PROPERTY: u32 = 51;
    const STORAGE_DEVICE_TEMPERATURE_PROPERTY: u32 = 52;
    const PROTOCOL_TYPE_NVME: u32 = 3;
    const NVME_DATA_TYPE_LOG_PAGE: u32 = 2;
    const NVME_LOG_PAGE_HEALTH_INFO: u32 = 2;

    #[link(name = "kernel32")]
    extern "system" {
        fn DeviceIoControl(
            h_device: HANDLE,
            dw_io_control_code: u32,
            lp_in_buffer: *const c_void,
            n_in_buffer_size: u32,
            lp_out_buffer: *mut c_void,
            n_out_buffer_size: u32,
            lp_bytes_returned: *mut u32,
            lp_overlapped: *mut c_void,
        ) -> i32;
    }

    struct SafeHandle(HANDLE);

    impl Drop for SafeHandle {
        fn drop(&mut self) {
            if self.0 != INVALID_HANDLE_VALUE && !self.0.is_null() {
                unsafe {
                    CloseHandle(self.0);
                }
            }
        }
    }

    fn open_device(path: &str, access: u32) -> Option<SafeHandle> {
        let wide: Vec<u16> = path.encode_utf16().chain(std::iter::once(0)).collect();
        let h = unsafe {
            CreateFileW(
                wide.as_ptr(),
                access,
                FILE_SHARE_READ | FILE_SHARE_WRITE,
                std::ptr::null(),
                OPEN_EXISTING,
                0,
                std::ptr::null_mut(),
            )
        };
        if h == INVALID_HANDLE_VALUE || h.is_null() {
            None
        } else {
            Some(SafeHandle(h))
        }
    }

    pub fn query_volume_disk_number(letter: &str) -> Option<u32> {
        let clean = letter.trim_end_matches('\\');
        let vol_path = format!(r"\\.\{clean}");
        let handle = open_device(&vol_path, 0)?;

        let mut out_buf = [0u8; 12];
        let mut returned: u32 = 0;
        let ok = unsafe {
            DeviceIoControl(
                handle.0,
                IOCTL_STORAGE_GET_DEVICE_NUMBER,
                std::ptr::null(),
                0,
                out_buf.as_mut_ptr().cast::<c_void>(),
                out_buf.len() as u32,
                &mut returned,
                std::ptr::null_mut(),
            )
        };
        if ok != 0 && returned >= 8 {
            Some(u32::from_le_bytes([
                out_buf[4], out_buf[5], out_buf[6], out_buf[7],
            ]))
        } else {
            None
        }
    }

    pub fn query_physical_disk_info(disk_num: u32, is_admin: bool) -> DiskHardwareInfo {
        if !is_admin {
            return DiskHardwareInfo {
                physical_disk_number: Some(disk_num),
                model: None,
                bus_type: None,
                temp: DiskTempStatus::RequiresAdmin,
            };
        }

        let dev_path = format!(r"\\.\PhysicalDrive{disk_num}");
        // Buka dengan READ|WRITE agar fallback SMART SATA juga dapat berjalan; fallback ke READ / 0 bila dibatasi
        let handle = open_device(&dev_path, GENERIC_READ | GENERIC_WRITE)
            .or_else(|| open_device(&dev_path, GENERIC_READ))
            .or_else(|| open_device(&dev_path, 0));

        let Some(handle) = handle else {
            return DiskHardwareInfo {
                physical_disk_number: Some(disk_num),
                model: None,
                bus_type: None,
                temp: DiskTempStatus::Unavailable,
            };
        };

        let (model, bus_type) = query_device_descriptor(handle.0);

        // Tier 1: Win32 StorageDeviceTemperatureProperty (52) & AdapterTemperatureProperty (51)
        let reading = query_storage_temperature(handle.0, STORAGE_DEVICE_TEMPERATURE_PROPERTY)
            .or_else(|| query_storage_temperature(handle.0, STORAGE_ADAPTER_TEMPERATURE_PROPERTY))
            // Tier 2: NVMe SMART / Health Information Log (Log Page 0x02) via ProtocolSpecificProperty
            .or_else(|| {
                query_nvme_health_log_temperature(
                    handle.0,
                    STORAGE_ADAPTER_PROTOCOL_SPECIFIC_PROPERTY,
                )
            })
            .or_else(|| {
                query_nvme_health_log_temperature(
                    handle.0,
                    STORAGE_DEVICE_PROTOCOL_SPECIFIC_PROPERTY,
                )
            })
            // Tier 3: Fallback SATA S.M.A.R.T. (SMART_RCV_DRIVE_DATA)
            .or_else(|| query_ata_smart_temperature(handle.0, disk_num));

        let temp = match reading {
            Some(r) => DiskTempStatus::Available(r),
            None => DiskTempStatus::Unavailable,
        };

        DiskHardwareInfo {
            physical_disk_number: Some(disk_num),
            model,
            bus_type,
            temp,
        }
    }

    fn query_device_descriptor(handle: HANDLE) -> (Option<String>, Option<String>) {
        let mut query = [0u8; 12];
        query[0..4].copy_from_slice(&STORAGE_DEVICE_PROPERTY.to_le_bytes());

        let mut out_buf = vec![0u8; 1024];
        let mut returned: u32 = 0;
        let ok = unsafe {
            DeviceIoControl(
                handle,
                IOCTL_STORAGE_QUERY_PROPERTY,
                query.as_ptr().cast::<c_void>(),
                query.len() as u32,
                out_buf.as_mut_ptr().cast::<c_void>(),
                out_buf.len() as u32,
                &mut returned,
                std::ptr::null_mut(),
            )
        };
        if ok != 0 && returned >= 32 {
            parse_storage_device_descriptor(&out_buf[..returned as usize])
        } else {
            (None, None)
        }
    }

    fn query_storage_temperature(handle: HANDLE, property_id: u32) -> Option<DiskTempReading> {
        let mut query = [0u8; 12];
        query[0..4].copy_from_slice(&property_id.to_le_bytes());

        let mut out_buf = [0u8; 512];
        let mut returned: u32 = 0;
        let ok = unsafe {
            DeviceIoControl(
                handle,
                IOCTL_STORAGE_QUERY_PROPERTY,
                query.as_ptr().cast::<c_void>(),
                query.len() as u32,
                out_buf.as_mut_ptr().cast::<c_void>(),
                out_buf.len() as u32,
                &mut returned,
                std::ptr::null_mut(),
            )
        };
        if ok != 0 && returned >= 40 {
            parse_storage_temperature_descriptor(&out_buf[..returned as usize])
        } else {
            None
        }
    }

    fn query_nvme_health_log_temperature(
        handle: HANDLE,
        property_id: u32,
    ) -> Option<DiskTempReading> {
        // STORAGE_PROPERTY_QUERY (8 byte header) + STORAGE_PROTOCOL_SPECIFIC_DATA (40 byte) + 512 byte Log Page
        const HEADER_BYTES: usize = 8;
        const PROTO_DATA_BYTES: usize = 40;
        const LOG_BYTES: usize = 512;
        let mut buf = vec![0u8; HEADER_BYTES + PROTO_DATA_BYTES + LOG_BYTES];

        // STORAGE_PROPERTY_QUERY
        buf[0..4].copy_from_slice(&property_id.to_le_bytes());
        buf[4..8].copy_from_slice(&0u32.to_le_bytes()); // PropertyStandardQuery

        // STORAGE_PROTOCOL_SPECIFIC_DATA (dimulai di offset 8)
        let p = HEADER_BYTES;
        buf[p..p + 4].copy_from_slice(&PROTOCOL_TYPE_NVME.to_le_bytes());
        buf[p + 4..p + 8].copy_from_slice(&NVME_DATA_TYPE_LOG_PAGE.to_le_bytes());
        buf[p + 8..p + 12].copy_from_slice(&NVME_LOG_PAGE_HEALTH_INFO.to_le_bytes());
        buf[p + 12..p + 16].copy_from_slice(&0u32.to_le_bytes()); // SubValue
        buf[p + 16..p + 20].copy_from_slice(&(PROTO_DATA_BYTES as u32).to_le_bytes()); // ProtocolDataOffset
        buf[p + 20..p + 24].copy_from_slice(&(LOG_BYTES as u32).to_le_bytes()); // ProtocolDataLength

        let mut returned: u32 = 0;
        let ok = unsafe {
            DeviceIoControl(
                handle,
                IOCTL_STORAGE_QUERY_PROPERTY,
                buf.as_ptr().cast::<c_void>(),
                buf.len() as u32,
                buf.as_mut_ptr().cast::<c_void>(),
                buf.len() as u32,
                &mut returned,
                std::ptr::null_mut(),
            )
        };
        if ok == 0 || (returned as usize) < HEADER_BYTES + PROTO_DATA_BYTES + 216 {
            return None;
        }
        let data_offset = u32::from_le_bytes([
            buf[p + 16],
            buf[p + 17],
            buf[p + 18],
            buf[p + 19],
        ]) as usize;
        let data_len = u32::from_le_bytes([
            buf[p + 20],
            buf[p + 21],
            buf[p + 22],
            buf[p + 23],
        ]) as usize;
        let start = HEADER_BYTES.saturating_add(data_offset);
        let end = start.saturating_add(data_len).min(returned as usize);
        if end > start {
            parse_nvme_health_log(&buf[start..end])
        } else {
            None
        }
    }

    fn query_ata_smart_temperature(handle: HANDLE, disk_num: u32) -> Option<DiskTempReading> {
        // SENDCMDINPARAMS (packed 1-byte, 32 byte header tanpa bBuffer)
        let mut in_buf = [0u8; 32];
        in_buf[0..4].copy_from_slice(&512u32.to_le_bytes()); // cBufferSize
        in_buf[4] = 0xD0; // READ_ATTRIBUTES
        in_buf[5] = 1; // bSectorCountReg
        in_buf[6] = 1; // bSectorNumberReg
        in_buf[7] = 0x4F; // SMART_CYL_LOW
        in_buf[8] = 0xC2; // SMART_CYL_HI
        in_buf[9] = 0xA0; // bDriveHeadReg
        in_buf[10] = 0xB0; // SMART_CMD
        in_buf[12] = (disk_num & 0xFF) as u8; // bDriveNumber

        // SENDCMDOUTPARAMS (16 byte header + 512 byte buffer = 528 byte)
        let mut out_buf = [0u8; 528];
        let mut returned: u32 = 0;
        let ok = unsafe {
            DeviceIoControl(
                handle,
                SMART_RCV_DRIVE_DATA,
                in_buf.as_ptr().cast::<c_void>(),
                in_buf.len() as u32,
                out_buf.as_mut_ptr().cast::<c_void>(),
                out_buf.len() as u32,
                &mut returned,
                std::ptr::null_mut(),
            )
        };
        if ok != 0 && returned >= 528 && out_buf[4] == 0 {
            parse_smart_temperature_table(&out_buf[16..528])
        } else {
            None
        }
    }
}

#[cfg(windows)]
use win32_ioctl::{query_physical_disk_info, query_volume_disk_number};

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn test_classify_temperature_sensor_and_fallback_thresholds() {
        // Fallback standar: <48 Normal, 48..=59 Warm, >=60 Hot
        assert_eq!(classify_temperature(36, None, None), DiskTempHealth::Normal);
        assert_eq!(classify_temperature(47, None, None), DiskTempHealth::Normal);
        assert_eq!(classify_temperature(48, None, None), DiskTempHealth::Warm);
        assert_eq!(classify_temperature(59, None, None), DiskTempHealth::Warm);
        assert_eq!(classify_temperature(60, None, None), DiskTempHealth::Hot);

        // Ambang hardware NVMe valid (Warning 75°C, Critical 82°C)
        assert_eq!(
            classify_temperature(62, Some(75), Some(82)),
            DiskTempHealth::Normal
        );
        assert_eq!(
            classify_temperature(76, Some(75), Some(82)),
            DiskTempHealth::Warm
        );
        assert_eq!(
            classify_temperature(83, Some(75), Some(82)),
            DiskTempHealth::Hot
        );

        // Ambang korup (0x7FFF / 0 / negatif) -> fallback ke standar
        assert_eq!(
            effective_thresholds(Some(0x7FFF), Some(0)),
            (DEFAULT_WARM_THRESHOLD_C, DEFAULT_HOT_THRESHOLD_C, false)
        );
    }

    #[test]
    fn test_parse_storage_temperature_descriptor() {
        // Header 24 byte + 2 sensor (2 * 16 = 32 byte) = 56 byte
        let mut buf = vec![0u8; 56];
        buf[0..4].copy_from_slice(&1u32.to_le_bytes()); // Version
        buf[4..8].copy_from_slice(&56u32.to_le_bytes()); // Size
        buf[8..10].copy_from_slice(&82i16.to_le_bytes()); // CriticalTemperature = 82°C
        buf[10..12].copy_from_slice(&75i16.to_le_bytes()); // WarningTemperature = 75°C
        buf[12..14].copy_from_slice(&2u16.to_le_bytes()); // InfoCount = 2

        // Sensor 0 (Composite): 42°C
        buf[24..26].copy_from_slice(&0u16.to_le_bytes());
        buf[26..28].copy_from_slice(&42i16.to_le_bytes());

        // Sensor 1 (Controller): 51°C
        buf[40..42].copy_from_slice(&1u16.to_le_bytes());
        buf[42..44].copy_from_slice(&51i16.to_le_bytes());

        let reading = parse_storage_temperature_descriptor(&buf).unwrap();
        assert_eq!(reading.temp_c, 42);
        assert_eq!(reading.warning_c, Some(75));
        assert_eq!(reading.critical_c, Some(82));
        assert_eq!(reading.health, DiskTempHealth::Normal);
        assert_eq!(reading.source, DiskTempSource::StorageProperty);
        assert_eq!(reading.extra_sensors, vec![51]);

        // Nilai 0x7FFF pada sensor harus diabaikan
        let mut invalid = vec![0u8; 40];
        invalid[12..14].copy_from_slice(&1u16.to_le_bytes());
        invalid[26..28].copy_from_slice(&i16::MAX.to_le_bytes());
        assert!(parse_storage_temperature_descriptor(&invalid).is_none());
    }

    #[test]
    fn test_parse_smart_temperature_table() {
        let mut sector = [0u8; 512];
        // Entri 0: Attr 190 (Airflow) = 39°C
        sector[2] = 190;
        sector[2 + 5] = 39;
        // Entri 1: Attr 194 (Temperature_Celsius) = 49°C (harus diprioritaskan atas 190)
        sector[2 + 12] = 194;
        sector[2 + 12 + 5] = 49;

        let reading = parse_smart_temperature_table(&sector).unwrap();
        assert_eq!(reading.temp_c, 49);
        assert_eq!(reading.health, DiskTempHealth::Warm);
        assert_eq!(reading.source, DiskTempSource::AtaSmart);

        // Tanpa Attr 194 -> fallback ke Attr 190
        sector[2 + 12] = 0;
        let fallback = parse_smart_temperature_table(&sector).unwrap();
        assert_eq!(fallback.temp_c, 39);
        assert_eq!(fallback.health, DiskTempHealth::Normal);
    }

    #[test]
    fn test_parse_storage_device_descriptor() {
        let mut buf = vec![0u8; 128];
        let vendor = b"Samsung\0";
        let product = b"SSD 980 PRO 1TB\0";
        let v_off = 48usize;
        let p_off = 64usize;
        buf[12..16].copy_from_slice(&(v_off as u32).to_le_bytes());
        buf[16..20].copy_from_slice(&(p_off as u32).to_le_bytes());
        buf[28..32].copy_from_slice(&17u32.to_le_bytes()); // BusTypeNvme
        buf[v_off..v_off + vendor.len()].copy_from_slice(vendor);
        buf[p_off..p_off + product.len()].copy_from_slice(product);

        let (model, bus) = parse_storage_device_descriptor(&buf);
        assert_eq!(model.as_deref(), Some("Samsung SSD 980 PRO 1TB"));
        assert_eq!(bus.as_deref(), Some("NVMe"));
    }

    #[test]
    fn test_parse_nvme_health_log_kelvin_to_celsius() {
        let mut log = [0u8; 512];
        // Composite temperature: 314 K -> 41 °C
        log[1..3].copy_from_slice(&314u16.to_le_bytes());
        // Sensor 1: 318 K -> 45 °C
        log[200..202].copy_from_slice(&318u16.to_le_bytes());

        let reading = parse_nvme_health_log(&log).unwrap();
        assert_eq!(reading.temp_c, 41);
        assert_eq!(reading.health, DiskTempHealth::Normal);
        assert_eq!(reading.source, DiskTempSource::NvmeHealthLog);
        assert_eq!(reading.extra_sensors, vec![45]);

        // Log kosong (0 K) harus None
        assert!(parse_nvme_health_log(&[0u8; 512]).is_none());
    }
}
