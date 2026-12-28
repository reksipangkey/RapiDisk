use crate::core::disk_temp::{query_hardware_for_letters, DiskHardwareInfo};
use crate::core::elevation::is_elevated;
use std::path::PathBuf;

/// Tingkat kesehatan kapasitas drive sesuai PRD Bagian 2.1:
/// - Sehat: bebas >= 25%
/// - Waspada: bebas 15% - 24,99%
/// - Kritis: bebas < 15%
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum DriveHealth {
    Healthy,
    Warning,
    Critical,
}

impl DriveHealth {
    pub fn from_free_percent(free_pct: f32) -> Self {
        if free_pct < 15.0 {
            DriveHealth::Critical
        } else if free_pct < 25.0 {
            DriveHealth::Warning
        } else {
            DriveHealth::Healthy
        }
    }

    pub fn label(self) -> &'static str {
        match self {
            DriveHealth::Healthy => "Sehat",
            DriveHealth::Warning => "Waspada",
            DriveHealth::Critical => "Kritis",
        }
    }
}

#[derive(Debug, Clone)]
pub struct DriveInfo {
    pub letter: String,     // mis. "C:"
    pub root_path: PathBuf, // mis. "C:\"
    pub label: String,      // mis. "Windows" atau "Local Disk"
    pub filesystem: String, // mis. "NTFS"
    pub is_removable: bool,
    pub total_bytes: u64,
    pub free_bytes: u64,
    pub used_bytes: u64,
    pub used_percent: f32,
    pub free_percent: f32,
    pub health: DriveHealth,
    pub hardware: DiskHardwareInfo,
}

/// Memindai seluruh drive lokal & removable yang siap dibaca di Windows.
#[cfg(windows)]
pub fn list_drives() -> Vec<DriveInfo> {
    use std::ffi::OsString;
    use std::os::windows::ffi::OsStringExt;
    use windows_sys::Win32::Storage::FileSystem::{
        GetDiskFreeSpaceExW, GetDriveTypeW, GetLogicalDrives, GetVolumeInformationW,
    };

    const DRIVE_REMOVABLE: u32 = 2;
    const DRIVE_FIXED: u32 = 3;

    let mask = unsafe { GetLogicalDrives() };
    let mut drives = Vec::new();

    for i in 0..26u32 {
        if (mask & (1 << i)) == 0 {
            continue;
        }
        let ch = (b'A' + i as u8) as char;
        let root = format!("{ch}:\\");
        let root_wide: Vec<u16> = root.encode_utf16().chain(std::iter::once(0)).collect();

        let drive_type = unsafe { GetDriveTypeW(root_wide.as_ptr()) };
        if drive_type != DRIVE_FIXED && drive_type != DRIVE_REMOVABLE {
            continue;
        }

        let mut free_avail: u64 = 0;
        let mut total_bytes: u64 = 0;
        let mut total_free: u64 = 0;
        let ok = unsafe {
            GetDiskFreeSpaceExW(
                root_wide.as_ptr(),
                &mut free_avail,
                &mut total_bytes,
                &mut total_free,
            )
        };
        if ok == 0 || total_bytes == 0 {
            continue;
        }

        let mut vol_buf = [0u16; 261];
        let mut fs_buf = [0u16; 64];
        let vol_ok = unsafe {
            GetVolumeInformationW(
                root_wide.as_ptr(),
                vol_buf.as_mut_ptr(),
                vol_buf.len() as u32,
                std::ptr::null_mut(),
                std::ptr::null_mut(),
                std::ptr::null_mut(),
                fs_buf.as_mut_ptr(),
                fs_buf.len() as u32,
            )
        };

        let (label, filesystem) = if vol_ok != 0 {
            let vol_len = vol_buf.iter().position(|&c| c == 0).unwrap_or(0);
            let fs_len = fs_buf.iter().position(|&c| c == 0).unwrap_or(0);
            let vol_str = OsString::from_wide(&vol_buf[..vol_len])
                .to_string_lossy()
                .trim()
                .to_owned();
            let fs_str = OsString::from_wide(&fs_buf[..fs_len])
                .to_string_lossy()
                .trim()
                .to_owned();
            (
                if vol_str.is_empty() {
                    if drive_type == DRIVE_REMOVABLE {
                        "Removable Disk".to_owned()
                    } else {
                        "Local Disk".to_owned()
                    }
                } else {
                    vol_str
                },
                if fs_str.is_empty() {
                    "Unknown".to_owned()
                } else {
                    fs_str
                },
            )
        } else {
            ("Local Disk".to_owned(), "NTFS".to_owned())
        };

        let free_bytes = total_free;
        let used_bytes = total_bytes.saturating_sub(free_bytes);
        let used_percent = ((used_bytes as f64 / total_bytes as f64) * 100.0) as f32;
        let free_percent = (100.0 - used_percent).clamp(0.0, 100.0);
        let health = DriveHealth::from_free_percent(free_percent);

        drives.push(DriveInfo {
            letter: format!("{ch}:"),
            root_path: PathBuf::from(root),
            label,
            filesystem,
            is_removable: drive_type == DRIVE_REMOVABLE,
            total_bytes,
            free_bytes,
            used_bytes,
            used_percent,
            free_percent,
            health,
            hardware: DiskHardwareInfo::default(),
        });
    }

    if !drives.is_empty() {
        let letters: Vec<String> = drives.iter().map(|d| d.letter.clone()).collect();
        let mut hw_map = query_hardware_for_letters(&letters, is_elevated());
        for d in &mut drives {
            if let Some(hw) = hw_map.remove(&d.letter) {
                d.hardware = hw;
            }
        }
    }

    drives
}

#[cfg(not(windows))]
pub fn list_drives() -> Vec<DriveInfo> {
    Vec::new()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn test_drive_health_thresholds() {
        assert_eq!(DriveHealth::from_free_percent(50.0), DriveHealth::Healthy);
        assert_eq!(DriveHealth::from_free_percent(25.0), DriveHealth::Healthy);
        assert_eq!(DriveHealth::from_free_percent(24.9), DriveHealth::Warning);
        assert_eq!(DriveHealth::from_free_percent(15.0), DriveHealth::Warning);
        assert_eq!(DriveHealth::from_free_percent(14.9), DriveHealth::Critical);
        assert_eq!(DriveHealth::from_free_percent(2.0), DriveHealth::Critical);
    }
}
