use std::path::{Component, Path, PathBuf};

/// Alasan mengapa suatu path ditolak atau dilewati oleh guardrail keamanan.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum SafetyDecision {
    Allowed,
    DeniedProtected(String),
    DeniedWhitelist(String),
    SkippedReparsePoint,
}

#[allow(dead_code)]
impl SafetyDecision {
    pub fn is_allowed(&self) -> bool {
        matches!(self, SafetyDecision::Allowed)
    }
}

/// Menormalisasi path Windows untuk perbandingan konsisten:
/// - Menghapus prefix extended-length (`\\?\`)
/// - Menggunakan backslash (`\`), lowercase, tanpa trailing slash (kecuali root drive `c:\`)
pub fn normalize_windows_path(path: &Path) -> String {
    let raw = path.to_string_lossy();
    let stripped = raw
        .strip_prefix(r"\\?\UNC\")
        .map(|s| format!(r"\\{s}"))
        .or_else(|| raw.strip_prefix(r"\\?\").map(|s| s.to_owned()))
        .unwrap_or_else(|| raw.into_owned());

    let mut clean = PathBuf::new();
    for comp in Path::new(&stripped).components() {
        match comp {
            Component::CurDir => {}
            Component::ParentDir => {
                clean.pop();
            }
            other => clean.push(other.as_os_str()),
        }
    }

    let mut s = clean.to_string_lossy().replace('/', r"\").to_lowercase();
    while s.len() > 3 && s.ends_with('\\') {
        s.pop();
    }
    // Pastikan root drive seperti "c:" memiliki trailing backslash "c:\"
    if s.len() == 2 && s.as_bytes()[1] == b':' {
        s.push('\\');
    }
    s
}

/// Mencoba `canonicalize` path; jika path belum/tidak ada atau gagal di-canonicalize,
/// tetap mengembalikan path ternormalisasi secara leksikal agar guardrail tetap bekerja.
pub fn canonical_normalized(path: &Path) -> String {
    match std::fs::canonicalize(path) {
        Ok(canon) => normalize_windows_path(&canon),
        Err(_) => normalize_windows_path(path),
    }
}

/// Memeriksa apakah path merupakan Reparse Point (Junction / Symlink / Mount Point).
/// WAJIB diperiksa sebelum mengikuti folder atau menghapus item.
#[cfg(windows)]
pub fn is_reparse_point(path: &Path) -> bool {
    use std::os::windows::ffi::OsStrExt;
    use windows_sys::Win32::Storage::FileSystem::{
        GetFileAttributesW, FILE_ATTRIBUTE_REPARSE_POINT, INVALID_FILE_ATTRIBUTES,
    };

    let wide: Vec<u16> = path
        .as_os_str()
        .encode_wide()
        .chain(std::iter::once(0))
        .collect();

    let attrs = unsafe { GetFileAttributesW(wide.as_ptr()) };
    if attrs == INVALID_FILE_ATTRIBUTES {
        return false;
    }
    (attrs & FILE_ATTRIBUTE_REPARSE_POINT) != 0
}

#[cfg(not(windows))]
pub fn is_reparse_point(path: &Path) -> bool {
    std::fs::symlink_metadata(path)
        .map(|m| m.file_type().is_symlink())
        .unwrap_or(false)
}

/// Sub-target eksplisit di bawah `C:\Windows` yang diizinkan untuk dibersihkan ISINYA
/// (folder induknya sendiri tetap dilindungi; hanya file/subfolder di dalamnya yang boleh dihapus).
const ALLOWED_WINDOWS_CLEANER_ROOTS: &[&str] = &[
    r"windows\temp",
    r"windows\panther",
    r"windows\softwaredistribution\download",
    r"windows\serviceprofiles\networkservice\appdata\local\microsoft\windows\deliveryoptimization\cache",
];

/// Folder pribadi pengguna yang dilindungi keras dari penghapusan otomatis.
const PROTECTED_USER_FOLDERS: &[&str] = &[
    "documents",
    "pictures",
    "videos",
    "desktop",
    "music",
    "downloads",
    "onedrive",
    "favorites",
    "contacts",
    "saved games",
];

/// Mengevaluasi apakah suatu path aman untuk dihapus.
/// Menerapkan alur PRD Bagian 4:
/// Canonicalize -> Protected System Path? -> Whitelist User? -> Reparse Point/Junction?
pub fn check_delete_safety(path: &Path, whitelist: &[PathBuf]) -> SafetyDecision {
    // 1. Cek reparse point terlebih dahulu sebelum canonicalize mengikuti target junction!
    if is_reparse_point(path) {
        return SafetyDecision::SkippedReparsePoint;
    }

    let norm = canonical_normalized(path);

    // 2. Cek Hardcoded Deny-List (Protected System & Personal Paths)
    if let Some(reason) = match_protected_path(&norm) {
        return SafetyDecision::DeniedProtected(reason);
    }

    // 3. Cek Whitelist pengguna (exact match atau berada di dalam folder whitelist)
    for wl in whitelist {
        let wl_norm = canonical_normalized(wl);
        if wl_norm.is_empty() {
            continue;
        }
        if is_same_or_child(&norm, &wl_norm) {
            return SafetyDecision::DeniedWhitelist(format!(
                "Dilindungi Whitelist: {}",
                wl.display()
            ));
        }
    }

    SafetyDecision::Allowed
}

/// Memvalidasi apakah folder yang dipilih pengguna layak ditambahkan sebagai Target Kustom.
/// Menolak folder sistem kritis, folder pribadi, root drive, reparse point, atau path di Whitelist.
pub fn validate_custom_target_dir(path: &Path, whitelist: &[PathBuf]) -> Result<(), String> {
    if !path.exists() {
        return Err("Folder tidak ditemukan pada disk.".to_owned());
    }
    if is_reparse_point(path) {
        return Err(
            "Folder ini adalah junction/symlink (reparse point) dan ditolak demi keamanan."
                .to_owned(),
        );
    }
    if !path.is_dir() {
        return Err("Target kustom harus berupa folder (direktori), bukan file.".to_owned());
    }
    match check_delete_safety(path, whitelist) {
        SafetyDecision::Allowed => Ok(()),
        SafetyDecision::DeniedProtected(reason) => Err(reason),
        SafetyDecision::DeniedWhitelist(reason) => Err(reason),
        SafetyDecision::SkippedReparsePoint => {
            Err("Reparse point / junction ditolak demi keamanan.".to_owned())
        }
    }
}

/// Memeriksa apakah path ternormalisasi masuk dalam daftar larangan keras (Hardcoded Deny-List).
fn match_protected_path(norm: &str) -> Option<String> {
    if norm.is_empty() {
        return Some("Path kosong ditolak.".to_owned());
    }

    // Root drive (mis. "c:\", "d:\")
    let bytes = norm.as_bytes();
    if bytes.len() == 3 && bytes[0].is_ascii_alphabetic() && bytes[1] == b':' && bytes[2] == b'\\' {
        return Some(format!("Root drive '{}' dilindungi keras.", norm.to_uppercase()));
    }

    // Ekstrak bagian setelah "<drive>:\"
    let rel = if bytes.len() > 3 && bytes[1] == b':' && bytes[2] == b'\\' {
        &norm[3..]
    } else {
        norm
    };

    // Lindungi folder sistem inti (Program Files, Recovery, Boot, System Volume Information, dll.)
    let hard_roots = [
        ("program files", "Folder Program Files dilindungi."),
        ("program files (x86)", "Folder Program Files (x86) dilindungi."),
        ("system volume information", "System Volume Information dilindungi."),
        ("$recycle.bin", "Folder sistem $Recycle.Bin dilindungi."),
        ("recovery", "Folder Recovery dilindungi."),
        ("boot", "Folder Boot dilindungi."),
        ("efi", "Folder EFI dilindungi."),
        ("perflogs", "Folder sistem PerfLogs dilindungi."),
    ];
    for (root, msg) in hard_roots {
        if is_same_or_child(rel, root) {
            return Some(msg.to_owned());
        }
    }

    // Lindungi root ProgramData (hanya subfolder spesifik seperti NVIDIA Downloader / WER yang boleh)
    if rel == "programdata" {
        return Some("Root ProgramData dilindungi.".to_owned());
    }

    // Lindungi C:\Windows kecuali ISI di dalam sub-target terkurasi eksplisit
    if is_same_or_child(rel, "windows") {
        // System32, SysWOW64, WinSxS selalu ditolak keras
        for critical in ["windows\\system32", "windows\\syswow64", "windows\\winsxs"] {
            if is_same_or_child(rel, critical) {
                return Some(format!("Folder sistem kritis '{critical}' dilindungi keras."));
            }
        }

        // Boleh HANYA jika berada ketat di DALAM (child dari) salah satu sub-target terkurasi
        let inside_allowed_curated = ALLOWED_WINDOWS_CLEANER_ROOTS
            .iter()
            .any(|allowed| is_strict_child(rel, allowed));

        if !inside_allowed_curated {
            return Some(
                "Folder Windows dilindungi (hanya isi sub-target terkurasi yang diizinkan)."
                    .to_owned(),
            );
        }
    }

    // Lindungi C:\Users, root profil user (C:\Users\<nama>), dan folder data pribadi
    if rel == "users" {
        return Some("Folder Users dilindungi keras.".to_owned());
    }
    if let Some(after_users) = rel.strip_prefix("users\\") {
        let mut parts = after_users.split('\\');
        let _username = parts.next();
        match parts.next() {
            // Root profil user: C:\Users\<nama>
            None => {
                return Some("Root profil pengguna dilindungi keras.".to_owned());
            }
            // Subfolder tingkat 1 dalam profil user
            Some(first_sub) => {
                if PROTECTED_USER_FOLDERS.contains(&first_sub) {
                    return Some(format!(
                        "Folder data pribadi pengguna ('{first_sub}') dilindungi keras."
                    ));
                }
            }
        }
    }

    None
}

fn is_same_or_child(path: &str, base: &str) -> bool {
    if path == base {
        return true;
    }
    is_strict_child(path, base)
}

fn is_strict_child(path: &str, base: &str) -> bool {
    let base_trimmed = base.trim_end_matches('\\');
    if let Some(rest) = path.strip_prefix(base_trimmed) {
        rest.starts_with('\\') && rest.len() > 1
    } else {
        false
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn test_denies_root_drives() {
        for drv in ["C:\\", "D:\\", "F:\\", "c:"] {
            let dec = check_delete_safety(Path::new(drv), &[]);
            assert!(
                matches!(dec, SafetyDecision::DeniedProtected(_)),
                "Expected root drive {drv} to be denied, got {dec:?}"
            );
        }
    }

    #[test]
    fn test_denies_windows_system_paths() {
        let blocked = [
            r"C:\Windows",
            r"C:\Windows\System32",
            r"C:\Windows\System32\cmd.exe",
            r"C:\Windows\SysWOW64\kernel32.dll",
            r"C:\Windows\WinSxS",
            r"C:\Windows\WinSxS\amd64_test",
            r"C:\Windows\Temp", // Folder Temp-nya sendiri dilindungi; isinya yang boleh
            r"C:\Program Files",
            r"C:\Program Files\SomeApp\app.exe",
            r"C:\Program Files (x86)\Test",
            r"C:\ProgramData",
        ];
        for p in blocked {
            let dec = check_delete_safety(Path::new(p), &[]);
            assert!(
                matches!(dec, SafetyDecision::DeniedProtected(_)),
                "Expected {p} to be denied, got {dec:?}"
            );
        }
    }

    #[test]
    fn test_allows_curated_windows_subcontents() {
        let allowed = [
            r"C:\Windows\Temp\sample_123.tmp",
            r"C:\Windows\Panther\setupact.log",
            r"C:\Windows\SoftwareDistribution\Download\abc\update.cab",
            r"C:\adobeTemp\ETR1234.tmp",
            r"C:\ProgramData\NVIDIA Corporation\Downloader\driver.exe",
        ];
        for p in allowed {
            let dec = check_delete_safety(Path::new(p), &[]);
            assert_eq!(
                dec,
                SafetyDecision::Allowed,
                "Expected curated target {p} to be allowed"
            );
        }
    }

    #[test]
    fn test_denies_users_and_personal_folders() {
        let blocked = [
            r"C:\Users",
            r"C:\Users\User",
            r"C:\Users\User\Documents",
            r"C:\Users\User\Documents\skripsi.docx",
            r"C:\Users\User\Desktop\note.txt",
            r"C:\Users\User\Pictures\foto.jpg",
            r"C:\Users\User\Videos\clip.mp4",
            r"C:\Users\User\Music\song.mp3",
        ];
        for p in blocked {
            let dec = check_delete_safety(Path::new(p), &[]);
            assert!(
                matches!(dec, SafetyDecision::DeniedProtected(_)),
                "Expected personal path {p} to be denied, got {dec:?}"
            );
        }
    }

    #[test]
    fn test_allows_user_appdata_temp_and_caches() {
        let allowed = [
            r"C:\Users\User\AppData\Local\Temp\foo.tmp",
            r"C:\Users\User\AppData\Local\CrashDumps\app.dmp",
            r"C:\Users\User\AppData\Local\NVIDIA\DXCache\shader.bin",
            r"C:\Users\User\AppData\Local\npm-cache\_cacache\abc",
        ];
        for p in allowed {
            let dec = check_delete_safety(Path::new(p), &[]);
            assert_eq!(
                dec,
                SafetyDecision::Allowed,
                "Expected cache path {p} to be allowed"
            );
        }
    }

    #[test]
    fn test_whitelist_blocks_exact_and_children() {
        let wl = vec![PathBuf::from(r"C:\Users\User\AppData\Local\Temp\KeepMe")];

        let exact = check_delete_safety(Path::new(r"C:\Users\User\AppData\Local\Temp\KeepMe"), &wl);
        assert!(matches!(exact, SafetyDecision::DeniedWhitelist(_)));

        let child = check_delete_safety(
            Path::new(r"C:\Users\User\AppData\Local\Temp\KeepMe\nested\data.bin"),
            &wl,
        );
        assert!(matches!(child, SafetyDecision::DeniedWhitelist(_)));

        // Folder tetangga dengan prefix nama mirip tidak ikut terblokir
        let sibling = check_delete_safety(
            Path::new(r"C:\Users\User\AppData\Local\Temp\KeepMeNot\file.tmp"),
            &wl,
        );
        assert_eq!(sibling, SafetyDecision::Allowed);
    }

    #[test]
    fn test_extended_length_prefix_normalization() {
        assert_eq!(
            normalize_windows_path(Path::new(r"\\?\C:\Windows\System32\")),
            r"c:\windows\system32"
        );
        assert_eq!(
            normalize_windows_path(Path::new(r"\\?\C:\")),
            r"c:\"
        );
    }
}
