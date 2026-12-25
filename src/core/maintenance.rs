use std::process::Command;

#[cfg(windows)]
use std::os::windows::process::CommandExt;

#[cfg(windows)]
const CREATE_NO_WINDOW: u32 = 0x0800_0000;

/// Menjalankan pembersihan komponen Windows WinSxS:
/// `DISM /Online /Cleanup-Image /StartComponentCleanup`.
/// Menggunakan mode hybrid elevated (`runas` 1× UAC bila belum Admin) di jendela konsol
/// agar progres persen DISM terlihat transparan oleh pengguna.
#[cfg(windows)]
pub fn launch_dism_component_cleanup(is_admin: bool) -> Result<String, String> {
    use windows_sys::Win32::UI::Shell::ShellExecuteW;
    use windows_sys::Win32::UI::WindowsAndMessaging::SW_SHOWNORMAL;

    let verb: Vec<u16> = if is_admin { "open\0" } else { "runas\0" }
        .encode_utf16()
        .collect();
    let file: Vec<u16> = "cmd.exe\0".encode_utf16().collect();
    let params: Vec<u16> =
        "/k echo === RapiDisk: Menjalankan DISM WinSxS Cleanup === && DISM /Online /Cleanup-Image /StartComponentCleanup && echo. && echo Selesai! Anda dapat menutup jendela ini.\0"
            .encode_utf16()
            .collect();

    let res = unsafe {
        ShellExecuteW(
            std::ptr::null_mut(),
            verb.as_ptr(),
            file.as_ptr(),
            params.as_ptr(),
            std::ptr::null(),
            SW_SHOWNORMAL,
        )
    };
    if (res as isize) > 32 {
        Ok("DISM WinSxS Cleanup diluncurkan di jendela konsol elevated.".to_owned())
    } else {
        Err("Peluncuran DISM dibatalkan (UAC ditolak atau gagal dijalankan).".to_owned())
    }
}

#[cfg(not(windows))]
pub fn launch_dism_component_cleanup(_is_admin: bool) -> Result<String, String> {
    Err("DISM hanya tersedia di Windows.".to_owned())
}

/// Membuka utilitas bawaan Disk Cleanup Windows (`cleanmgr.exe`).
pub fn launch_disk_cleanup() -> Result<(), String> {
    Command::new("cleanmgr.exe")
        .spawn()
        .map(|_| ())
        .map_err(|e| format!("Gagal membuka Disk Cleanup (cleanmgr): {e}"))
}

/// Membuka halaman Storage Sense pada Pengaturan Windows (`ms-settings:storagesense`).
#[cfg(windows)]
pub fn open_storage_sense() -> Result<(), String> {
    use windows_sys::Win32::UI::Shell::ShellExecuteW;
    use windows_sys::Win32::UI::WindowsAndMessaging::SW_SHOWNORMAL;

    let verb: Vec<u16> = "open\0".encode_utf16().collect();
    let target: Vec<u16> = "ms-settings:storagesense\0".encode_utf16().collect();

    let res = unsafe {
        ShellExecuteW(
            std::ptr::null_mut(),
            verb.as_ptr(),
            target.as_ptr(),
            std::ptr::null(),
            std::ptr::null(),
            SW_SHOWNORMAL,
        )
    };
    if (res as isize) > 32 {
        Ok(())
    } else {
        Err("Gagal membuka halaman Storage Sense Windows.".to_owned())
    }
}

#[cfg(not(windows))]
pub fn open_storage_sense() -> Result<(), String> {
    Err("Storage Sense hanya tersedia di Windows.".to_owned())
}

/// Memeriksa status kompresi sistem Windows (`compact /compactos:query`).
pub fn query_compact_os_status() -> Result<String, String> {
    let mut cmd = Command::new("compact.exe");
    cmd.arg("/compactos:query");
    #[cfg(windows)]
    cmd.creation_flags(CREATE_NO_WINDOW);

    let output = cmd
        .output()
        .map_err(|e| format!("Gagal menjalankan compact.exe: {e}"))?;

    let stdout = String::from_utf8_lossy(&output.stdout).trim().to_owned();
    let stderr = String::from_utf8_lossy(&output.stderr).trim().to_owned();

    if output.status.success() {
        if stdout.is_empty() {
            Ok("Perintah compact /compactos:query selesai tanpa output.".to_owned())
        } else {
            Ok(stdout)
        }
    } else if !stderr.is_empty() {
        Err(stderr)
    } else if !stdout.is_empty() {
        Ok(stdout)
    } else {
        Err(format!(
            "compact.exe keluar dengan kode {:?}.",
            output.status.code()
        ))
    }
}
