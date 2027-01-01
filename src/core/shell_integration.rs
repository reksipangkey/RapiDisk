use crate::core::fast_copy::CopyOperation;
use crate::core::safety::normalize_windows_path;
use serde::{Deserialize, Serialize};
use std::path::{Path, PathBuf};

pub const DEFAULT_IPC_PIPE_NAME: &str = r"\\.\pipe\RapiDisk_IPC_v1";

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub enum CliLaunchCommand {
    Normal,
    FastCopy(Vec<PathBuf>),
    FastMove(Vec<PathBuf>),
    FastPaste(PathBuf),
    InstallShellSilent,
    UninstallShellSilent,
}

#[derive(Debug, Clone, PartialEq, Eq, Default)]
pub enum ExplorerMenuStatus {
    #[default]
    NotInstalled,
    InstalledCurrentExe,
    InstalledDifferentExe(String),
}

/// Menormalisasi argumen path dari Windows Registry (`"%1"` / `"%V"`).
/// Menangani kasus khas CRT Windows pada root drive `"D:\"` yang kadang diterima sebagai `D:"`.
pub fn sanitize_explorer_path_arg(raw: &str) -> PathBuf {
    let trimmed = raw.trim();
    // Kasus khas `"D:\"` -> `D:"` (escaped trailing quote dari backslash root drive)
    let bytes = trimmed.as_bytes();
    if bytes.len() == 3
        && bytes[0].is_ascii_alphabetic()
        && bytes[1] == b':'
        && bytes[2] == b'"'
    {
        return PathBuf::from(format!("{}:\\", bytes[0] as char));
    }
    let unquoted = trimmed.trim_matches('"').trim();
    let ubytes = unquoted.as_bytes();
    if ubytes.len() == 2 && ubytes[0].is_ascii_alphabetic() && ubytes[1] == b':' {
        return PathBuf::from(format!("{unquoted}\\"));
    }
    PathBuf::from(unquoted)
}

/// Mem-parse argumen CLI RapiDisk (tanpa `argv[0]`).
pub fn parse_cli_args<I, S>(args: I) -> CliLaunchCommand
where
    I: IntoIterator<Item = S>,
    S: AsRef<str>,
{
    let list: Vec<String> = args.into_iter().map(|s| s.as_ref().to_owned()).collect();
    if list.is_empty() {
        return CliLaunchCommand::Normal;
    }

    let first = list[0].trim();
    if first.eq_ignore_ascii_case("--install-shell") {
        return CliLaunchCommand::InstallShellSilent;
    }
    if first.eq_ignore_ascii_case("--uninstall-shell") {
        return CliLaunchCommand::UninstallShellSilent;
    }
    if first.eq_ignore_ascii_case("--fast-copy") {
        let paths: Vec<PathBuf> = list[1..]
            .iter()
            .filter(|s| !s.trim().is_empty())
            .map(|s| sanitize_explorer_path_arg(s))
            .collect();
        return if paths.is_empty() {
            CliLaunchCommand::Normal
        } else {
            CliLaunchCommand::FastCopy(paths)
        };
    }
    if first.eq_ignore_ascii_case("--fast-move") {
        let paths: Vec<PathBuf> = list[1..]
            .iter()
            .filter(|s| !s.trim().is_empty())
            .map(|s| sanitize_explorer_path_arg(s))
            .collect();
        return if paths.is_empty() {
            CliLaunchCommand::Normal
        } else {
            CliLaunchCommand::FastMove(paths)
        };
    }
    if first.eq_ignore_ascii_case("--fast-paste") {
        if let Some(dest) = list.get(1).filter(|s| !s.trim().is_empty()) {
            return CliLaunchCommand::FastPaste(sanitize_explorer_path_arg(dest));
        }
        return CliLaunchCommand::Normal;
    }

    CliLaunchCommand::Normal
}

pub fn parse_process_cli_args() -> CliLaunchCommand {
    parse_cli_args(std::env::args().skip(1))
}

// ============================================================================
// Implementasi Win32: HKCU Explorer Context Menu, Clipboard CF_HDROP, & IPC
// ============================================================================

#[cfg(windows)]
mod win32_shell {
    use super::*;
    use std::ffi::{c_void, OsString};
    use std::os::windows::ffi::OsStringExt;
    use std::time::{Duration, Instant};
    use windows_sys::Win32::Foundation::{CloseHandle, HANDLE, INVALID_HANDLE_VALUE};
    use windows_sys::Win32::Storage::FileSystem::{CreateFileW, OPEN_EXISTING};

    type Hkey = isize;
    const HKEY_CURRENT_USER: Hkey = 0x8000_0001u32 as isize;
    const KEY_READ: u32 = 0x0002_0019;
    const KEY_WRITE: u32 = 0x0002_0006;
    const REG_SZ: u32 = 1;
    const ERROR_SUCCESS: u32 = 0;
    const ERROR_ALREADY_EXISTS: u32 = 183;
    const ERROR_PIPE_CONNECTED: u32 = 535;

    const GENERIC_WRITE: u32 = 0x4000_0000;
    const PIPE_ACCESS_INBOUND: u32 = 0x0000_0001;
    const PIPE_TYPE_BYTE: u32 = 0x0000_0000;
    const PIPE_READMODE_BYTE: u32 = 0x0000_0000;
    const PIPE_WAIT: u32 = 0x0000_0000;
    const PIPE_UNLIMITED_INSTANCES: u32 = 255;

    const CF_HDROP: u32 = 15;
    const DROPEFFECT_MOVE: u32 = 2;

    const SHELL_ROOT_KEYS: [&str; 5] = [
        r"Software\Classes\*\shell\RapiDiskFastCopy",
        r"Software\Classes\Directory\shell\RapiDiskFastCopy",
        r"Software\Classes\Directory\Background\shell\RapiDiskFastCopy",
        r"Software\Classes\Drive\shell\RapiDiskFastCopy",
        r"Software\Classes\Drive\Background\shell\RapiDiskFastCopy",
    ];

    const MUTEX_NAME: &str = r"Local\RapiDisk_SingleInstance_v1";

    #[link(name = "advapi32")]
    extern "system" {
        fn RegCreateKeyExW(
            h_key: Hkey,
            lp_sub_key: *const u16,
            reserved: u32,
            lp_class: *const u16,
            dw_options: u32,
            sam_desired: u32,
            lp_security_attributes: *const c_void,
            phk_result: *mut Hkey,
            lpdw_disposition: *mut u32,
        ) -> u32;
        fn RegOpenKeyExW(
            h_key: Hkey,
            lp_sub_key: *const u16,
            ul_options: u32,
            sam_desired: u32,
            phk_result: *mut Hkey,
        ) -> u32;
        fn RegSetValueExW(
            h_key: Hkey,
            lp_value_name: *const u16,
            reserved: u32,
            dw_type: u32,
            lp_data: *const u8,
            cb_data: u32,
        ) -> u32;
        fn RegQueryValueExW(
            h_key: Hkey,
            lp_value_name: *const u16,
            lp_reserved: *mut u32,
            lp_type: *mut u32,
            lp_data: *mut u8,
            lpcb_data: *mut u32,
        ) -> u32;
        fn RegDeleteTreeW(h_key: Hkey, lp_sub_key: *const u16) -> u32;
        fn RegCloseKey(h_key: Hkey) -> u32;
    }

    #[link(name = "kernel32")]
    extern "system" {
        fn CreateMutexW(
            lp_mutex_attributes: *const c_void,
            b_initial_owner: i32,
            lp_name: *const u16,
        ) -> HANDLE;
        fn GetLastError() -> u32;
        fn CreateNamedPipeW(
            lp_name: *const u16,
            dw_open_mode: u32,
            dw_pipe_mode: u32,
            n_max_instances: u32,
            n_out_buffer_size: u32,
            n_in_buffer_size: u32,
            n_default_time_out: u32,
            lp_security_attributes: *const c_void,
        ) -> HANDLE;
        fn ConnectNamedPipe(h_named_pipe: HANDLE, lp_overlapped: *mut c_void) -> i32;
        fn DisconnectNamedPipe(h_named_pipe: HANDLE) -> i32;
        fn WaitNamedPipeW(lp_named_pipe_name: *const u16, n_time_out: u32) -> i32;
        fn ReadFile(
            h_file: HANDLE,
            lp_buffer: *mut u8,
            n_number_of_bytes_to_read: u32,
            lp_number_of_bytes_read: *mut u32,
            lp_overlapped: *mut c_void,
        ) -> i32;
        fn WriteFile(
            h_file: HANDLE,
            lp_buffer: *const u8,
            n_number_of_bytes_to_write: u32,
            lp_number_of_bytes_written: *mut u32,
            lp_overlapped: *mut c_void,
        ) -> i32;
        fn FlushFileBuffers(h_file: HANDLE) -> i32;
        fn GlobalLock(h_mem: HANDLE) -> *const c_void;
        fn GlobalUnlock(h_mem: HANDLE) -> i32;
    }

    #[link(name = "user32")]
    extern "system" {
        fn OpenClipboard(h_wnd_new_owner: HANDLE) -> i32;
        fn CloseClipboard() -> i32;
        fn GetClipboardData(u_format: u32) -> HANDLE;
        fn RegisterClipboardFormatW(lpsz_format: *const u16) -> u32;
    }

    #[link(name = "shell32")]
    extern "system" {
        fn DragQueryFileW(
            h_drop: HANDLE,
            i_file: u32,
            lpsz_file: *mut u16,
            cch: u32,
        ) -> u32;
    }

    fn to_wide(s: &str) -> Vec<u16> {
        s.encode_utf16().chain(std::iter::once(0)).collect()
    }

    fn reg_set_sz(subkey: &str, value_name: Option<&str>, data: &str) -> Result<(), String> {
        let sub_w = to_wide(subkey);
        let mut hkey: Hkey = 0;
        let rc = unsafe {
            RegCreateKeyExW(
                HKEY_CURRENT_USER,
                sub_w.as_ptr(),
                0,
                std::ptr::null(),
                0,
                KEY_WRITE,
                std::ptr::null(),
                &mut hkey,
                std::ptr::null_mut(),
            )
        };
        if rc != ERROR_SUCCESS {
            return Err(format!("RegCreateKeyExW gagal pada {subkey} (kode {rc})."));
        }

        let name_w = value_name.map(to_wide);
        let name_ptr = name_w
            .as_ref()
            .map(|v| v.as_ptr())
            .unwrap_or(std::ptr::null());
        let data_w = to_wide(data);
        let cb_data = (data_w.len() * 2) as u32;
        let set_rc = unsafe {
            RegSetValueExW(
                hkey,
                name_ptr,
                0,
                REG_SZ,
                data_w.as_ptr().cast::<u8>(),
                cb_data,
            )
        };
        unsafe {
            RegCloseKey(hkey);
        }
        if set_rc != ERROR_SUCCESS {
            return Err(format!("RegSetValueExW gagal pada {subkey} (kode {set_rc})."));
        }
        Ok(())
    }

    fn reg_read_sz(subkey: &str, value_name: Option<&str>) -> Option<String> {
        let sub_w = to_wide(subkey);
        let mut hkey: Hkey = 0;
        let rc = unsafe {
            RegOpenKeyExW(
                HKEY_CURRENT_USER,
                sub_w.as_ptr(),
                0,
                KEY_READ,
                &mut hkey,
            )
        };
        if rc != ERROR_SUCCESS {
            return None;
        }
        let name_w = value_name.map(to_wide);
        let name_ptr = name_w
            .as_ref()
            .map(|v| v.as_ptr())
            .unwrap_or(std::ptr::null());

        let mut buf = vec![0u16; 512];
        let mut cb = (buf.len() * 2) as u32;
        let mut rtype: u32 = 0;
        let qrc = unsafe {
            RegQueryValueExW(
                hkey,
                name_ptr,
                std::ptr::null_mut(),
                &mut rtype,
                buf.as_mut_ptr().cast::<u8>(),
                &mut cb,
            )
        };
        unsafe {
            RegCloseKey(hkey);
        }
        if qrc != ERROR_SUCCESS || cb < 2 {
            return None;
        }
        let chars = (cb as usize) / 2;
        let slice = &buf[..chars];
        let len = slice.iter().position(|&c| c == 0).unwrap_or(slice.len());
        Some(OsString::from_wide(&slice[..len]).to_string_lossy().into_owned())
    }

    fn write_submenu_root(root_key: &str, icon_val: &str) -> Result<(), String> {
        reg_set_sz(root_key, Some("MUIVerb"), "RapiDisk")?;
        reg_set_sz(root_key, Some("Icon"), icon_val)?;
        reg_set_sz(root_key, Some("SubCommands"), "")?;
        Ok(())
    }

    fn write_submenu_verb(
        root_key: &str,
        verb_id: &str,
        label: &str,
        icon_val: &str,
        command_line: &str,
        multi_select: bool,
    ) -> Result<(), String> {
        let verb_key = format!(r"{root_key}\shell\{verb_id}");
        reg_set_sz(&verb_key, Some("MUIVerb"), label)?;
        reg_set_sz(&verb_key, Some("Icon"), icon_val)?;
        if multi_select {
            reg_set_sz(&verb_key, Some("MultiSelectModel"), "Document")?;
        }
        let cmd_key = format!(r"{verb_key}\command");
        reg_set_sz(&cmd_key, None, command_line)?;
        Ok(())
    }

    /// Memasang submenu `RapiDisk` pada klik kanan Windows Explorer (HKCU, tanpa Admin).
    pub fn install_explorer_menu(exe_path: &Path) -> Result<(), String> {
        let exe_str = exe_path.display().to_string();
        let icon_val = format!("{exe_str},0");
        let cmd_copy = format!("\"{exe_str}\" --fast-copy \"%1\"");
        let cmd_move = format!("\"{exe_str}\" --fast-move \"%1\"");
        let cmd_paste_1 = format!("\"{exe_str}\" --fast-paste \"%1\"");
        let cmd_paste_v = format!("\"{exe_str}\" --fast-paste \"%V\"");

        // Bersihkan entri lama dulu agar tidak ada sisa sub-verb lama
        let _ = uninstall_explorer_menu();

        // 1. Klik kanan File (*)
        let k_file = SHELL_ROOT_KEYS[0];
        write_submenu_root(k_file, &icon_val)?;
        write_submenu_verb(
            k_file,
            "01_copy",
            "Salin Cepat dengan RapiDisk",
            &icon_val,
            &cmd_copy,
            true,
        )?;
        write_submenu_verb(
            k_file,
            "02_move",
            "Pindah Cepat dengan RapiDisk",
            &icon_val,
            &cmd_move,
            true,
        )?;

        // 2. Klik kanan Folder (Directory)
        let k_dir = SHELL_ROOT_KEYS[1];
        write_submenu_root(k_dir, &icon_val)?;
        write_submenu_verb(
            k_dir,
            "01_copy",
            "Salin Cepat dengan RapiDisk",
            &icon_val,
            &cmd_copy,
            true,
        )?;
        write_submenu_verb(
            k_dir,
            "02_move",
            "Pindah Cepat dengan RapiDisk",
            &icon_val,
            &cmd_move,
            true,
        )?;
        write_submenu_verb(
            k_dir,
            "03_paste",
            "Tempel ke Folder Ini (Salin Cepat)",
            &icon_val,
            &cmd_paste_1,
            false,
        )?;

        // 3. Klik kanan Area Kosong Folder (Directory\Background)
        let k_bg = SHELL_ROOT_KEYS[2];
        write_submenu_root(k_bg, &icon_val)?;
        write_submenu_verb(
            k_bg,
            "01_paste",
            "Tempel dengan RapiDisk (Salin Cepat)",
            &icon_val,
            &cmd_paste_v,
            false,
        )?;

        // 4. Klik kanan Drive (Drive)
        let k_drv = SHELL_ROOT_KEYS[3];
        write_submenu_root(k_drv, &icon_val)?;
        write_submenu_verb(
            k_drv,
            "01_paste",
            "Tempel dengan RapiDisk (Salin Cepat)",
            &icon_val,
            &cmd_paste_1,
            false,
        )?;

        // 5. Klik kanan Area Kosong Drive (Drive\Background)
        let k_drv_bg = SHELL_ROOT_KEYS[4];
        write_submenu_root(k_drv_bg, &icon_val)?;
        write_submenu_verb(
            k_drv_bg,
            "01_paste",
            "Tempel dengan RapiDisk (Salin Cepat)",
            &icon_val,
            &cmd_paste_v,
            false,
        )?;

        Ok(())
    }

    /// Menghapus seluruh entri submenu `RapiDisk` dari HKCU Windows Explorer.
    pub fn uninstall_explorer_menu() -> Result<(), String> {
        for key in SHELL_ROOT_KEYS {
            let sub_w = to_wide(key);
            unsafe {
                let _ = RegDeleteTreeW(HKEY_CURRENT_USER, sub_w.as_ptr());
            }
        }
        Ok(())
    }

    /// Mengecek apakah integrasi menu klik kanan Explorer terpasang dan menunjuk ke `.exe` saat ini.
    pub fn query_explorer_menu_status() -> ExplorerMenuStatus {
        let Some(cmd) = reg_read_sz(
            r"Software\Classes\*\shell\RapiDiskFastCopy\shell\01_copy\command",
            None,
        ) else {
            return ExplorerMenuStatus::NotInstalled;
        };

        let registered_exe = extract_exe_from_command(&cmd);
        let current_exe = std::env::current_exe().ok();
        match (registered_exe, current_exe) {
            (Some(reg), Some(cur)) => {
                if normalize_windows_path(Path::new(&reg)) == normalize_windows_path(&cur) {
                    ExplorerMenuStatus::InstalledCurrentExe
                } else {
                    ExplorerMenuStatus::InstalledDifferentExe(reg)
                }
            }
            (Some(reg), None) => ExplorerMenuStatus::InstalledDifferentExe(reg),
            _ => ExplorerMenuStatus::NotInstalled,
        }
    }

    fn extract_exe_from_command(cmd: &str) -> Option<String> {
        let trimmed = cmd.trim();
        if let Some(rest) = trimmed.strip_prefix('"') {
            let end = rest.find('"')?;
            Some(rest[..end].to_owned())
        } else {
            trimmed.split_whitespace().next().map(str::to_owned)
        }
    }

    /// Membaca daftar berkas dari Windows Clipboard (`CF_HDROP`) + mendeteksi `Ctrl+C` (Copy) vs `Ctrl+X` (Move).
    pub fn read_clipboard_files() -> Result<(Vec<PathBuf>, CopyOperation), String> {
        struct ClipboardGuard;
        impl Drop for ClipboardGuard {
            fn drop(&mut self) {
                unsafe {
                    CloseClipboard();
                }
            }
        }

        if unsafe { OpenClipboard(std::ptr::null_mut()) } == 0 {
            return Err("Gagal membuka Clipboard Windows (sedang dipakai aplikasi lain).".to_owned());
        }
        let _guard = ClipboardGuard;

        let hdrop = unsafe { GetClipboardData(CF_HDROP) };
        if hdrop.is_null() {
            return Ok((Vec::new(), CopyOperation::Copy));
        }

        let count = unsafe { DragQueryFileW(hdrop, 0xFFFF_FFFF, std::ptr::null_mut(), 0) };
        let mut paths = Vec::with_capacity(count as usize);
        for i in 0..count {
            let needed = unsafe { DragQueryFileW(hdrop, i, std::ptr::null_mut(), 0) };
            if needed == 0 {
                continue;
            }
            let mut buf = vec![0u16; (needed as usize) + 1];
            let written = unsafe { DragQueryFileW(hdrop, i, buf.as_mut_ptr(), buf.len() as u32) };
            if written > 0 {
                let p = PathBuf::from(OsString::from_wide(&buf[..written as usize]));
                if p.exists() {
                    paths.push(p);
                }
            }
        }

        // Deteksi apakah user menekan Ctrl+X (DROPEFFECT_MOVE = 2) atau Ctrl+C (DROPEFFECT_COPY = 1)
        let mut op = CopyOperation::Copy;
        let fmt_w = to_wide("Preferred DropEffect");
        let fmt_id = unsafe { RegisterClipboardFormatW(fmt_w.as_ptr()) };
        if fmt_id != 0 {
            let h_eff = unsafe { GetClipboardData(fmt_id) };
            if !h_eff.is_null() {
                let ptr = unsafe { GlobalLock(h_eff) };
                if !ptr.is_null() {
                    let eff = unsafe { *(ptr.cast::<u32>()) };
                    if (eff & DROPEFFECT_MOVE) != 0 {
                        op = CopyOperation::Move;
                    }
                    unsafe {
                        GlobalUnlock(h_eff);
                    }
                }
            }
        }

        Ok((paths, op))
    }

    /// Penjaga *Single-Instance* berbasis Named Mutex Windows.
    pub struct SingleInstanceGuard {
        handle: HANDLE,
    }

    impl Drop for SingleInstanceGuard {
        fn drop(&mut self) {
            if !self.handle.is_null() && self.handle != INVALID_HANDLE_VALUE {
                unsafe {
                    CloseHandle(self.handle);
                }
            }
        }
    }

    /// Mencoba menjadi instance utama RapiDisk.
    /// Mengembalikan `Some(guard)` jika instance ini adalah yang pertama, atau `None` jika sudah ada instance aktif.
    pub fn try_acquire_single_instance() -> Option<SingleInstanceGuard> {
        let name_w = to_wide(MUTEX_NAME);
        let h = unsafe { CreateMutexW(std::ptr::null(), 0, name_w.as_ptr()) };
        if h.is_null() || h == INVALID_HANDLE_VALUE {
            // Jika CreateMutexW gagal, tetap izinkan aplikasi berjalan
            return Some(SingleInstanceGuard {
                handle: std::ptr::null_mut(),
            });
        }
        let err = unsafe { GetLastError() };
        if err == ERROR_ALREADY_EXISTS {
            unsafe {
                CloseHandle(h);
            }
            None
        } else {
            Some(SingleInstanceGuard { handle: h })
        }
    }

    /// Mengirim `CliLaunchCommand` ke instance utama lewat Named Pipe dengan retry singkat (2,5 dtk)
    /// agar burst multi-file dari Windows Explorer terserap tuntas tanpa jendela duplikat.
    pub fn send_command_to_pipe(pipe_name: &str, cmd: &CliLaunchCommand) -> bool {
        let Ok(payload) = serde_json::to_vec(cmd) else {
            return false;
        };
        let pipe_w = to_wide(pipe_name);
        let deadline = Instant::now() + Duration::from_millis(2_500);

        while Instant::now() < deadline {
            let h = unsafe {
                CreateFileW(
                    pipe_w.as_ptr(),
                    GENERIC_WRITE,
                    0,
                    std::ptr::null(),
                    OPEN_EXISTING,
                    0,
                    std::ptr::null_mut(),
                )
            };
            if h != INVALID_HANDLE_VALUE && !h.is_null() {
                let mut written: u32 = 0;
                let ok = unsafe {
                    WriteFile(
                        h,
                        payload.as_ptr(),
                        payload.len() as u32,
                        &mut written,
                        std::ptr::null_mut(),
                    )
                };
                unsafe {
                    FlushFileBuffers(h);
                    CloseHandle(h);
                }
                return ok != 0 && written as usize == payload.len();
            }

            unsafe {
                WaitNamedPipeW(pipe_w.as_ptr(), 120);
            }
            std::thread::sleep(Duration::from_millis(35));
        }

        false
    }

    /// Menjalankan server Named Pipe di thread latar belakang untuk menerima perintah dari klik kanan Explorer.
    pub fn spawn_ipc_server<F>(pipe_name: String, on_command: F)
    where
        F: Fn(CliLaunchCommand) + Send + 'static,
    {
        std::thread::spawn(move || {
            let pipe_w = to_wide(&pipe_name);
            loop {
                let h_pipe = unsafe {
                    CreateNamedPipeW(
                        pipe_w.as_ptr(),
                        PIPE_ACCESS_INBOUND,
                        PIPE_TYPE_BYTE | PIPE_READMODE_BYTE | PIPE_WAIT,
                        PIPE_UNLIMITED_INSTANCES,
                        0,
                        64 * 1024,
                        0,
                        std::ptr::null(),
                    )
                };
                if h_pipe == INVALID_HANDLE_VALUE || h_pipe.is_null() {
                    std::thread::sleep(Duration::from_millis(250));
                    continue;
                }

                let connected =
                    unsafe { ConnectNamedPipe(h_pipe, std::ptr::null_mut()) } != 0
                        || unsafe { GetLastError() } == ERROR_PIPE_CONNECTED;

                if connected {
                    let mut data = Vec::new();
                    let mut buf = [0u8; 4096];
                    loop {
                        let mut read_len: u32 = 0;
                        let ok = unsafe {
                            ReadFile(
                                h_pipe,
                                buf.as_mut_ptr(),
                                buf.len() as u32,
                                &mut read_len,
                                std::ptr::null_mut(),
                            )
                        };
                        if ok == 0 || read_len == 0 {
                            break;
                        }
                        data.extend_from_slice(&buf[..read_len as usize]);
                        if data.len() > 2 * 1024 * 1024 {
                            break;
                        }
                    }
                    if let Ok(cmd) = serde_json::from_slice::<CliLaunchCommand>(&data) {
                        on_command(cmd);
                    }
                    unsafe {
                        DisconnectNamedPipe(h_pipe);
                    }
                }

                unsafe {
                    CloseHandle(h_pipe);
                }
            }
        });
    }
}

#[cfg(windows)]
pub use win32_shell::{
    install_explorer_menu, query_explorer_menu_status, read_clipboard_files, send_command_to_pipe,
    spawn_ipc_server, try_acquire_single_instance, uninstall_explorer_menu,
};

#[cfg(not(windows))]
pub struct SingleInstanceGuard;

#[cfg(not(windows))]
pub fn install_explorer_menu(_exe_path: &Path) -> Result<(), String> {
    Err("Integrasi Explorer hanya didukung pada Windows.".to_owned())
}

#[cfg(not(windows))]
pub fn uninstall_explorer_menu() -> Result<(), String> {
    Ok(())
}

#[cfg(not(windows))]
pub fn query_explorer_menu_status() -> ExplorerMenuStatus {
    ExplorerMenuStatus::NotInstalled
}

#[cfg(not(windows))]
pub fn read_clipboard_files() -> Result<(Vec<PathBuf>, CopyOperation), String> {
    Ok((Vec::new(), CopyOperation::Copy))
}

#[cfg(not(windows))]
pub fn try_acquire_single_instance() -> Option<SingleInstanceGuard> {
    Some(SingleInstanceGuard)
}

#[cfg(not(windows))]
pub fn send_command_to_pipe(_pipe_name: &str, _cmd: &CliLaunchCommand) -> bool {
    false
}

#[cfg(not(windows))]
pub fn spawn_ipc_server<F>(_pipe_name: String, _on_command: F)
where
    F: Fn(CliLaunchCommand) + Send + 'static,
{
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn test_parse_cli_args_and_drive_root_quote_fix() {
        assert_eq!(parse_cli_args::<_, &str>([]), CliLaunchCommand::Normal);
        assert_eq!(
            parse_cli_args(["--install-shell"]),
            CliLaunchCommand::InstallShellSilent
        );
        assert_eq!(
            parse_cli_args(["--uninstall-shell"]),
            CliLaunchCommand::UninstallShellSilent
        );

        // Kasus khas root drive Windows `"D:\"` -> `D:"`
        assert_eq!(
            parse_cli_args(["--fast-paste", r#"D:""#]),
            CliLaunchCommand::FastPaste(PathBuf::from(r"D:\"))
        );
        assert_eq!(
            parse_cli_args(["--fast-paste", "E:"]),
            CliLaunchCommand::FastPaste(PathBuf::from(r"E:\"))
        );
        assert_eq!(
            parse_cli_args(["--fast-copy", r"C:\My Videos\clip 01.mp4"]),
            CliLaunchCommand::FastCopy(vec![PathBuf::from(r"C:\My Videos\clip 01.mp4")])
        );
        assert_eq!(
            parse_cli_args(["--fast-move", r"D:\Work\A.zip", r"D:\Work\B.zip"]),
            CliLaunchCommand::FastMove(vec![
                PathBuf::from(r"D:\Work\A.zip"),
                PathBuf::from(r"D:\Work\B.zip"),
            ])
        );
    }

    #[test]
    fn test_shell_command_ipc_serialization_roundtrip() {
        let cmd = CliLaunchCommand::FastPaste(PathBuf::from(r"F:\Backup\2027"));
        let bytes = serde_json::to_vec(&cmd).unwrap();
        let decoded: CliLaunchCommand = serde_json::from_slice(&bytes).unwrap();
        assert_eq!(decoded, cmd);
    }

    #[cfg(windows)]
    #[test]
    fn test_named_pipe_ipc_loopback() {
        use std::sync::mpsc;
        use std::time::{Duration, SystemTime, UNIX_EPOCH};

        let nonce = SystemTime::now()
            .duration_since(UNIX_EPOCH)
            .unwrap()
            .as_nanos();
        let pipe_name = format!(r"\\.\pipe\RapiDisk_TestPipe_{nonce}");
        let (tx, rx) = mpsc::channel();

        spawn_ipc_server(pipe_name.clone(), move |cmd| {
            let _ = tx.send(cmd);
        });

        // Kirim 3 pesan multi-file secara konkuren
        let mut handles = Vec::new();
        for i in 0..3 {
            let p = pipe_name.clone();
            handles.push(std::thread::spawn(move || {
                let cmd = CliLaunchCommand::FastCopy(vec![PathBuf::from(format!(
                    r"D:\Test\file_{i}.bin"
                ))]);
                assert!(send_command_to_pipe(&p, &cmd));
            }));
        }
        for h in handles {
            h.join().unwrap();
        }

        let mut received = Vec::new();
        for _ in 0..3 {
            received.push(rx.recv_timeout(Duration::from_secs(3)).unwrap());
        }
        assert_eq!(received.len(), 3);
    }
}
