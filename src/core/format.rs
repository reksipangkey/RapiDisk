use std::path::Path;
use std::time::{SystemTime, UNIX_EPOCH};

/// Format ukuran byte ke format manusiawi ala Indonesia (koma desimal, mis. `9,48 GB`).
pub fn format_bytes(bytes: u64) -> String {
    const KB: f64 = 1024.0;
    const MB: f64 = KB * 1024.0;
    const GB: f64 = MB * 1024.0;
    const TB: f64 = GB * 1024.0;

    let b = bytes as f64;
    let raw = if bytes == 0 {
        return "0 B".to_owned();
    } else if b >= TB {
        format!("{:.2} TB", b / TB)
    } else if b >= GB {
        format!("{:.2} GB", b / GB)
    } else if b >= MB {
        if b >= 100.0 * MB {
            format!("{:.1} MB", b / MB)
        } else {
            format!("{:.2} MB", b / MB)
        }
    } else if b >= KB {
        format!("{:.1} KB", b / KB)
    } else {
        return format!("{bytes} B");
    };

    raw.replace('.', ",")
}

/// Format ukuran singkat untuk badge sidebar (mis. `4,2 GB`, `820 MB`).
pub fn format_bytes_compact(bytes: u64) -> String {
    const KB: f64 = 1024.0;
    const MB: f64 = KB * 1024.0;
    const GB: f64 = MB * 1024.0;
    const TB: f64 = GB * 1024.0;

    let b = bytes as f64;
    let raw = if bytes == 0 {
        return "0 B".to_owned();
    } else if b >= TB {
        format!("{:.1} TB", b / TB)
    } else if b >= GB {
        format!("{:.1} GB", b / GB)
    } else if b >= MB {
        format!("{:.0} MB", b / MB)
    } else if b >= KB {
        format!("{:.0} KB", b / KB)
    } else {
        return format!("{bytes} B");
    };

    raw.replace('.', ",")
}

/// Format angka bulat dengan pemisah ribuan titik ala Indonesia (mis. `1.240`).
pub fn format_count(n: u64) -> String {
    let s = n.to_string();
    let bytes = s.as_bytes();
    let mut out = String::with_capacity(s.len() + s.len() / 3);
    for (i, &ch) in bytes.iter().enumerate() {
        if i > 0 && (bytes.len() - i) % 3 == 0 {
            out.push('.');
        }
        out.push(ch as char);
    }
    out
}

/// Menyiapkan string path bersih untuk Windows Explorer (menghapus prefiks `\\?\` bila aman).
fn clean_explorer_path(path: &Path) -> String {
    let raw = path.display().to_string().replace('/', r"\");
    if let Some(rest) = raw.strip_prefix(r"\\?\UNC\") {
        format!(r"\\{rest}")
    } else if let Some(rest) = raw.strip_prefix(r"\\?\") {
        rest.to_owned()
    } else {
        raw
    }
}

/// Membuka folder atau drive di Windows Explorer.
pub fn open_in_explorer(path: &Path) -> Result<(), String> {
    if !path.exists() {
        return Err(format!("Folder tidak ditemukan: {}", path.display()));
    }
    let clean = clean_explorer_path(path);
    std::process::Command::new("explorer.exe")
        .arg(clean)
        .spawn()
        .map(|_| ())
        .map_err(|e| format!("Gagal membuka Explorer: {e}"))
}

/// Membuka Windows Explorer dan langsung menyorot file/folder target.
/// Menggunakan Win32 `SHOpenFolderAndSelectItems` agar path berspasi, koma, dan Unicode
/// selalu membuka folder yang tepat (tidak fallback ke Documents), dengan fallback `raw_arg`.
#[cfg(windows)]
pub fn open_select_in_explorer(path: &Path) -> Result<(), String> {
    use std::os::windows::ffi::OsStrExt;
    use std::os::windows::process::CommandExt;
    use windows_sys::Win32::System::Com::{
        CoInitializeEx, CoUninitialize, COINIT_APARTMENTTHREADED,
    };
    use windows_sys::Win32::UI::Shell::{ILCreateFromPathW, ILFree, SHOpenFolderAndSelectItems};

    if !path.exists() {
        return Err(format!("Item tidak ditemukan: {}", path.display()));
    }

    let clean = clean_explorer_path(path);
    let wide: Vec<u16> = std::ffi::OsStr::new(&clean)
        .encode_wide()
        .chain(std::iter::once(0))
        .collect();

    unsafe {
        let co_hr = CoInitializeEx(std::ptr::null_mut(), COINIT_APARTMENTTHREADED as u32);
        let should_uninit = co_hr >= 0;
        let pidl = ILCreateFromPathW(wide.as_ptr());
        let shell_ok = if !pidl.is_null() {
            let hr = SHOpenFolderAndSelectItems(pidl, 0, std::ptr::null(), 0);
            ILFree(pidl);
            hr >= 0
        } else {
            false
        };
        if should_uninit {
            CoUninitialize();
        }
        if shell_ok {
            return Ok(());
        }
    }

    // Fallback CLI dengan `raw_arg` agar tanda kutip hanya membungkus path, bukan `/select,`
    std::process::Command::new("explorer.exe")
        .raw_arg(format!("/select,\"{clean}\""))
        .spawn()
        .map(|_| ())
        .map_err(|e| format!("Gagal membuka Explorer: {e}"))
}

#[cfg(not(windows))]
pub fn open_select_in_explorer(path: &Path) -> Result<(), String> {
    if !path.exists() {
        return Err(format!("Item tidak ditemukan: {}", path.display()));
    }
    std::process::Command::new("explorer.exe")
        .arg(format!("/select,{}", path.display()))
        .spawn()
        .map(|_| ())
        .map_err(|e| format!("Gagal membuka Explorer: {e}"))
}

/// Membuka jendela Recycle Bin Windows (`explorer.exe shell:RecycleBinFolder`).
pub fn open_recycle_bin() -> Result<(), String> {
    std::process::Command::new("explorer.exe")
        .arg("shell:RecycleBinFolder")
        .spawn()
        .map(|_| ())
        .map_err(|e| format!("Gagal membuka Recycle Bin: {e}"))
}

/// Membuka file (foto, video, dokumen, dll.) menggunakan aplikasi default Windows (`ShellExecuteW("open")`).
#[cfg(windows)]
pub fn open_with_default_app(path: &Path) -> Result<(), String> {
    use std::os::windows::ffi::OsStrExt;
    use windows_sys::Win32::UI::Shell::ShellExecuteW;
    use windows_sys::Win32::UI::WindowsAndMessaging::SW_SHOWNORMAL;

    if !path.exists() {
        return Err(format!("File tidak ditemukan: {}", path.display()));
    }

    let verb: Vec<u16> = "open\0".encode_utf16().collect();
    let file: Vec<u16> = path
        .as_os_str()
        .encode_wide()
        .chain(std::iter::once(0))
        .collect();

    let res = unsafe {
        ShellExecuteW(
            std::ptr::null_mut(),
            verb.as_ptr(),
            file.as_ptr(),
            std::ptr::null(),
            std::ptr::null(),
            SW_SHOWNORMAL,
        )
    };
    if (res as isize) > 32 {
        Ok(())
    } else {
        Err(format!(
            "Gagal membuka file dengan aplikasi default (kode {}).",
            res as isize
        ))
    }
}

#[cfg(not(windows))]
pub fn open_with_default_app(_path: &Path) -> Result<(), String> {
    Err("Hanya didukung pada Windows.".to_owned())
}

/// Memformat durasi detik menjadi `MM:SS` atau `H:MM:SS`.
pub fn format_duration_secs(total_secs: u64) -> String {
    let hours = total_secs / 3600;
    let mins = (total_secs % 3600) / 60;
    let secs = total_secs % 60;
    if hours > 0 {
        format!("{hours}:{mins:02}:{secs:02}")
    } else {
        format!("{mins:02}:{secs:02}")
    }
}

/// Mengonversi `SystemTime` menjadi komponen waktu lokal `(year, month, day, hour, minute, second)`
/// menggunakan Win32 `SystemTimeToTzSpecificLocalTime` (mengikuti zona waktu Windows pengguna).
#[cfg(windows)]
fn system_time_to_local_parts(st: SystemTime) -> Option<(u16, u16, u16, u16, u16, u16)> {
    const WINDOWS_EPOCH_DIFF_SECS: u64 = 11_644_473_600;

    #[repr(C)]
    #[derive(Clone, Copy)]
    struct FileTime {
        dw_low_date_time: u32,
        dw_high_date_time: u32,
    }

    #[repr(C)]
    #[derive(Clone, Copy)]
    struct WinSystemTime {
        w_year: u16,
        w_month: u16,
        w_day_of_week: u16,
        w_day: u16,
        w_hour: u16,
        w_minute: u16,
        w_second: u16,
        w_milliseconds: u16,
    }

    #[link(name = "kernel32")]
    extern "system" {
        fn FileTimeToSystemTime(lp_file_time: *const FileTime, lp_system_time: *mut WinSystemTime) -> i32;
        fn SystemTimeToTzSpecificLocalTime(
            lp_time_zone_information: *const std::ffi::c_void,
            lp_universal_time: *const WinSystemTime,
            lp_local_time: *mut WinSystemTime,
        ) -> i32;
    }

    let dur = st.duration_since(UNIX_EPOCH).ok()?;
    let ticks = dur
        .as_secs()
        .checked_add(WINDOWS_EPOCH_DIFF_SECS)?
        .checked_mul(10_000_000)?;
    let ft = FileTime {
        dw_low_date_time: (ticks & 0xFFFF_FFFF) as u32,
        dw_high_date_time: (ticks >> 32) as u32,
    };

    let mut utc_st: WinSystemTime = unsafe { std::mem::zeroed() };
    if unsafe { FileTimeToSystemTime(&ft, &mut utc_st) } == 0 {
        return None;
    }
    let mut local_st: WinSystemTime = unsafe { std::mem::zeroed() };
    if unsafe {
        SystemTimeToTzSpecificLocalTime(std::ptr::null(), &utc_st, &mut local_st)
    } == 0
    {
        return Some((
            utc_st.w_year,
            utc_st.w_month,
            utc_st.w_day,
            utc_st.w_hour,
            utc_st.w_minute,
            utc_st.w_second,
        ));
    }

    Some((
        local_st.w_year,
        local_st.w_month,
        local_st.w_day,
        local_st.w_hour,
        local_st.w_minute,
        local_st.w_second,
    ))
}

#[cfg(not(windows))]
fn system_time_to_local_parts(st: SystemTime) -> Option<(u16, u16, u16, u16, u16, u16)> {
    let dur = st.duration_since(UNIX_EPOCH).ok()?;
    let total_secs = dur.as_secs() as i64;
    let days = total_secs.div_euclid(86_400);
    let secs_of_day = total_secs.rem_euclid(86_400);
    let hour = (secs_of_day / 3600) as u16;
    let minute = ((secs_of_day % 3600) / 60) as u16;
    let second = (secs_of_day % 60) as u16;

    let z = days + 719_468;
    let era = if z >= 0 { z } else { z - 146_096 } / 146_097;
    let doe = (z - era * 146_097) as u64;
    let yoe = (doe - doe / 1460 + doe / 36524 - doe / 146_096) / 365;
    let y = yoe as i64 + era * 400;
    let doy = doe - (365 * yoe + yoe / 4 - yoe / 100);
    let mp = (5 * doy + 2) / 153;
    let d = (doy - (153 * mp + 2) / 5 + 1) as u16;
    let m = (if mp < 10 { mp + 3 } else { mp - 9 }) as u16;
    let year = (if m <= 2 { y + 1 } else { y }) as u16;

    Some((year, m, d, hour, minute, second))
}

/// Memformat `SystemTime` menjadi string tanggal lokal `YYYY-MM-DD HH:MM`.
pub fn format_system_time(st: SystemTime) -> String {
    let Some((year, m, d, hour, minute, _)) = system_time_to_local_parts(st) else {
        return "-".to_owned();
    };
    format!("{year:04}-{m:02}-{d:02} {hour:02}:{minute:02}")
}

/// Memformat `SystemTime` menjadi string tanggal lokal presisi detik `YYYY-MM-DD HH:MM:SS`.
pub fn format_local_datetime_with_secs(st: SystemTime) -> String {
    let Some((year, m, d, hour, minute, second)) = system_time_to_local_parts(st) else {
        return "-".to_owned();
    };
    format!("{year:04}-{m:02}-{d:02} {hour:02}:{minute:02}:{second:02}")
}

/// Memformat `SystemTime` menjadi jam lokal ringkas `HH:MM:SS` (untuk sumbu grafik & puncak suhu).
pub fn format_local_clock(st: SystemTime) -> String {
    let Some((_, _, _, hour, minute, second)) = system_time_to_local_parts(st) else {
        return "-".to_owned();
    };
    format!("{hour:02}:{minute:02}:{second:02}")
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn test_format_bytes_indonesian() {
        assert_eq!(format_bytes(0), "0 B");
        assert_eq!(format_bytes(512), "512 B");
        assert_eq!(format_bytes(1536), "1,5 KB");
        assert_eq!(format_bytes(10 * 1024 * 1024), "10,00 MB");
        assert_eq!(format_bytes(10_179_072_000), "9,48 GB");
    }

    #[test]
    fn test_format_count() {
        assert_eq!(format_count(0), "0");
        assert_eq!(format_count(999), "999");
        assert_eq!(format_count(1_240), "1.240");
        assert_eq!(format_count(1_234_567), "1.234.567");
    }

    #[test]
    fn test_format_duration_secs() {
        assert_eq!(format_duration_secs(45), "00:45");
        assert_eq!(format_duration_secs(192), "03:12");
        assert_eq!(format_duration_secs(3930), "1:05:30");
    }
}
