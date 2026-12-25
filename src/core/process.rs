use std::collections::HashSet;

/// Mengembalikan himpunan nama executable (lowercase, mis. `"chrome.exe"`) dari seluruh
/// proses yang sedang berjalan di Windows via `CreateToolhelp32Snapshot`.
/// Bersifat read-only — RapiDisk TIDAK pernah menutup paksa proses pengguna.
#[cfg(windows)]
pub fn list_running_processes() -> HashSet<String> {
    use std::ffi::OsString;
    use std::mem::size_of;
    use std::os::windows::ffi::OsStringExt;
    use windows_sys::Win32::Foundation::{CloseHandle, INVALID_HANDLE_VALUE};
    use windows_sys::Win32::System::Diagnostics::ToolHelp::{
        CreateToolhelp32Snapshot, Process32FirstW, Process32NextW, PROCESSENTRY32W,
        TH32CS_SNAPPROCESS,
    };

    let mut result = HashSet::new();
    unsafe {
        let snapshot = CreateToolhelp32Snapshot(TH32CS_SNAPPROCESS, 0);
        if snapshot == INVALID_HANDLE_VALUE || snapshot.is_null() {
            return result;
        }

        let mut entry: PROCESSENTRY32W = std::mem::zeroed();
        entry.dwSize = size_of::<PROCESSENTRY32W>() as u32;

        if Process32FirstW(snapshot, &mut entry) != 0 {
            loop {
                let len = entry
                    .szExeFile
                    .iter()
                    .position(|&c| c == 0)
                    .unwrap_or(entry.szExeFile.len());
                let name = OsString::from_wide(&entry.szExeFile[..len])
                    .to_string_lossy()
                    .to_lowercase();
                if !name.is_empty() {
                    result.insert(name);
                }
                if Process32NextW(snapshot, &mut entry) == 0 {
                    break;
                }
            }
        }

        CloseHandle(snapshot);
    }
    result
}

#[cfg(not(windows))]
pub fn list_running_processes() -> HashSet<String> {
    HashSet::new()
}

/// Mencocokkan daftar nama proses yang diawasi (mis. `["AfterFX.exe", "Photoshop.exe"]`)
/// terhadap snapshot proses aktif, mengembalikan daftar nama asli yang sedang berjalan.
pub fn find_running_matches(running: &HashSet<String>, watched: &[&str]) -> Vec<String> {
    watched
        .iter()
        .filter(|proc_name| running.contains(&proc_name.to_lowercase()))
        .map(|s| (*s).to_owned())
        .collect()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn test_find_running_matches_case_insensitive() {
        let mut running = HashSet::new();
        running.insert("chrome.exe".to_owned());
        running.insert("afterfx.exe".to_owned());

        let matches = find_running_matches(
            &running,
            &["AfterFX.exe", "Photoshop.exe", "Adobe Premiere Pro.exe"],
        );
        assert_eq!(matches, vec!["AfterFX.exe"]);

        let none = find_running_matches(&running, &["brave.exe", "msedge.exe"]);
        assert!(none.is_empty());
    }

    #[cfg(windows)]
    #[test]
    fn test_list_running_processes_non_empty() {
        let procs = list_running_processes();
        assert!(!procs.is_empty(), "Snapshot proses Windows seharusnya tidak kosong");
    }
}
