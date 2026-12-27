use crate::core::config::RapiDiskConfig;
use crate::core::process::{find_running_matches, list_running_processes};
use crate::core::safety::{
    check_delete_safety, is_reparse_point, normalize_windows_path, SafetyDecision,
};
use std::collections::HashSet;
use std::fs::{self, OpenOptions};
use std::path::{Path, PathBuf};

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum CleanerCategory {
    Safe,
    BrowserCreative,
    System,
    Custom,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum CleanMode {
    DryRun,
    RecycleBin,
    Permanent,
}

impl CleanMode {
    pub fn label(self) -> &'static str {
        match self {
            CleanMode::DryRun => "Simulasi (Dry-Run)",
            CleanMode::RecycleBin => "Recycle Bin",
            CleanMode::Permanent => "Hapus Permanen",
        }
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum DeletePreference {
    RecycleBin,
    Permanent,
}

#[derive(Debug, Clone)]
pub enum TargetKind {
    Directories {
        /// Jika `Some`, hanya file dengan ekstensi lowercase berikut yang dihitung/dihapus
        /// (mis. `Windows\Panther` -> `.log`, `.xml`, `.etl`).
        allowed_extensions: Option<&'static [&'static str]>,
    },
    RecycleBin,
}

#[derive(Debug, Clone)]
pub struct CleanTarget {
    pub id: String,
    pub name: String,
    pub description: String,
    pub category: CleanerCategory,
    pub kind: TargetKind,
    pub paths: Vec<PathBuf>,
    pub requires_admin: bool,
    pub watched_processes: Vec<&'static str>,
    pub running_processes: Vec<String>,
    pub selected: bool,
    pub scanned: bool,
    pub size_bytes: u64,
    pub file_count: u64,
    pub skipped_reparse: u64,
}

impl CleanTarget {
    /// Mengembalikan folder pertama yang benar-benar ada di disk untuk tombol "Buka Folder".
    pub fn primary_existing_path(&self) -> Option<&PathBuf> {
        self.paths.iter().find(|p| p.exists())
    }

    pub fn is_locked_for_user(&self, is_admin: bool) -> bool {
        self.requires_admin && !is_admin
    }

    /// Ringkasan path untuk ditampilkan di kartu target.
    pub fn display_paths(&self) -> String {
        if matches!(self.kind, TargetKind::RecycleBin) {
            return "Recycle Bin Windows (semua drive)".to_owned();
        }
        let existing: Vec<String> = self
            .paths
            .iter()
            .filter(|p| p.exists())
            .map(|p| p.display().to_string())
            .collect();
        if !existing.is_empty() {
            if existing.len() == 1 {
                existing[0].clone()
            } else {
                format!("{} (+{} lokasi)", existing[0], existing.len() - 1)
            }
        } else if let Some(first) = self.paths.first() {
            format!("{} (tidak ditemukan)", first.display())
        } else {
            "Tidak ada profil/lokasi ditemukan".to_owned()
        }
    }
}

#[derive(Debug, Clone)]
pub struct TargetScanOutcome {
    pub id: String,
    pub size_bytes: u64,
    pub file_count: u64,
    pub skipped_reparse: u64,
    pub running_processes: Vec<String>,
}

#[derive(Debug, Clone)]
pub struct CleanReport {
    pub mode: CleanMode,
    pub targets_count: usize,
    pub reclaimed_bytes: u64,
    pub files_processed: u64,
    pub skipped_locked: u64,
    pub skipped_reparse: u64,
    pub skipped_protected: u64,
    pub locked_samples: Vec<String>,
}

impl CleanReport {
    pub fn new(mode: CleanMode, targets_count: usize) -> Self {
        Self {
            mode,
            targets_count,
            reclaimed_bytes: 0,
            files_processed: 0,
            skipped_locked: 0,
            skipped_reparse: 0,
            skipped_protected: 0,
            locked_samples: Vec::new(),
        }
    }

    fn record_locked(&mut self, path: &Path) {
        self.skipped_locked += 1;
        if self.locked_samples.len() < 20 {
            self.locked_samples.push(path.display().to_string());
        }
    }
}

const PANTHER_EXTENSIONS: &[&str] = &["log", "xml", "etl"];

/// Membangun seluruh 4 grup target pembersih sesuai PRD v1.2 Bagian 3.2:
/// 1. Aman (dicentang default)
/// 2. Browser & Kreatif (tidak dicentang default + deteksi proses)
/// 3. Sistem (memerlukan Mode Admin, tidak dicentang default)
/// 4. Target Kustom dari `%APPDATA%\RapiDisk\config.json`
pub fn build_all_targets(cfg: &RapiDiskConfig) -> Vec<CleanTarget> {
    let mut targets = Vec::new();
    targets.extend(build_safe_targets());
    targets.extend(build_browser_creative_targets());
    targets.extend(build_system_targets());
    targets.extend(build_custom_targets(cfg));
    targets
}

pub fn build_custom_targets(cfg: &RapiDiskConfig) -> Vec<CleanTarget> {
    cfg.custom_targets
        .iter()
        .map(|entry| CleanTarget {
            id: entry.id.clone(),
            name: entry.name.clone(),
            description: "Folder target kustom yang ditambahkan pengguna.".to_owned(),
            category: CleanerCategory::Custom,
            kind: TargetKind::Directories {
                allowed_extensions: None,
            },
            paths: vec![PathBuf::from(&entry.path)],
            requires_admin: false,
            watched_processes: Vec::new(),
            running_processes: Vec::new(),
            selected: false,
            scanned: false,
            size_bytes: 0,
            file_count: 0,
            skipped_reparse: 0,
        })
        .collect()
}

/// Grup 1 — Aman (*Safe Quick Clean* — dicentang default).
pub fn build_safe_targets() -> Vec<CleanTarget> {
    let local_app = std::env::var_os("LOCALAPPDATA").map(PathBuf::from);
    let roaming_app = std::env::var_os("APPDATA").map(PathBuf::from);
    let user_temp = std::env::var_os("TEMP")
        .or_else(|| std::env::var_os("TMP"))
        .map(PathBuf::from);

    let mut temp_paths = Vec::new();
    if let Some(t) = user_temp {
        temp_paths.push(t);
    }
    temp_paths.push(PathBuf::from(r"C:\Windows\Temp"));

    let mut crash_paths = Vec::new();
    if let Some(ref la) = local_app {
        crash_paths.push(la.join("CrashDumps"));
    }

    let mut updater_paths = Vec::new();
    if let Some(ref la) = local_app {
        updater_paths.push(la.join("tiktok live studio-updater"));
        updater_paths.push(la.join("antigravity-updater"));
    }

    let mut nvidia_paths = Vec::new();
    if let Some(ref la) = local_app {
        nvidia_paths.push(la.join(r"NVIDIA\DXCache"));
        nvidia_paths.push(la.join(r"NVIDIA\GLCache"));
        nvidia_paths.push(la.join("D3DSCache"));
    }
    nvidia_paths.push(PathBuf::from(
        r"C:\ProgramData\NVIDIA Corporation\Downloader",
    ));

    let mut dev_paths = Vec::new();
    if let Some(ref la) = local_app {
        dev_paths.push(la.join("npm-cache"));
        dev_paths.push(la.join("pnpm-cache"));
        dev_paths.push(la.join(r"pip\Cache"));
        dev_paths.push(la.join(r"Yarn\Cache"));
        dev_paths.push(la.join(r"uv\cache"));
    }
    if let Some(ref ra) = roaming_app {
        dev_paths.push(ra.join("npm-cache"));
    }

    vec![
        CleanTarget {
            id: "adobe_temp".to_owned(),
            name: "Adobe Installer Temp".to_owned(),
            description: "Sisa ekstraksi installer Adobe (ETR*.tmp & berkas sementara).".to_owned(),
            category: CleanerCategory::Safe,
            kind: TargetKind::Directories {
                allowed_extensions: None,
            },
            paths: dedup_paths(vec![PathBuf::from(r"C:\adobeTemp")]),
            requires_admin: false,
            watched_processes: Vec::new(),
            running_processes: Vec::new(),
            selected: true,
            scanned: false,
            size_bytes: 0,
            file_count: 0,
            skipped_reparse: 0,
        },
        CleanTarget {
            id: "temp_files".to_owned(),
            name: "Temporary Files (User & Windows)".to_owned(),
            description: "File sementara aplikasi pengguna (%TEMP%) dan sistem (C:\\Windows\\Temp)."
                .to_owned(),
            category: CleanerCategory::Safe,
            kind: TargetKind::Directories {
                allowed_extensions: None,
            },
            paths: dedup_paths(temp_paths),
            requires_admin: false,
            watched_processes: Vec::new(),
            running_processes: Vec::new(),
            selected: true,
            scanned: false,
            size_bytes: 0,
            file_count: 0,
            skipped_reparse: 0,
        },
        CleanTarget {
            id: "crash_dumps".to_owned(),
            name: "Windows CrashDumps".to_owned(),
            description: "Berkas dump memori sisa aplikasi yang pernah crash.".to_owned(),
            category: CleanerCategory::Safe,
            kind: TargetKind::Directories {
                allowed_extensions: None,
            },
            paths: dedup_paths(crash_paths),
            requires_admin: false,
            watched_processes: Vec::new(),
            running_processes: Vec::new(),
            selected: true,
            scanned: false,
            size_bytes: 0,
            file_count: 0,
            skipped_reparse: 0,
        },
        CleanTarget {
            id: "app_updaters".to_owned(),
            name: "App Updaters Cache".to_owned(),
            description: "Sisa paket installer pembaruan (TikTok LIVE Studio, Antigravity)."
                .to_owned(),
            category: CleanerCategory::Safe,
            kind: TargetKind::Directories {
                allowed_extensions: None,
            },
            paths: dedup_paths(updater_paths),
            requires_admin: false,
            watched_processes: Vec::new(),
            running_processes: Vec::new(),
            selected: true,
            scanned: false,
            size_bytes: 0,
            file_count: 0,
            skipped_reparse: 0,
        },
        CleanTarget {
            id: "nvidia_cache".to_owned(),
            name: "NVIDIA Shader & Downloader Cache".to_owned(),
            description:
                "Cache shader DXCache/D3DSCache dan sisa unduhan installer driver NVIDIA."
                    .to_owned(),
            category: CleanerCategory::Safe,
            kind: TargetKind::Directories {
                allowed_extensions: None,
            },
            paths: dedup_paths(nvidia_paths),
            requires_admin: false,
            watched_processes: Vec::new(),
            running_processes: Vec::new(),
            selected: true,
            scanned: false,
            size_bytes: 0,
            file_count: 0,
            skipped_reparse: 0,
        },
        CleanTarget {
            id: "dev_caches".to_owned(),
            name: "Developer Package Caches".to_owned(),
            description:
                "Cache unduhan npm-cache, pnpm-cache, pip, yarn, dan uv (aman dibangun ulang)."
                    .to_owned(),
            category: CleanerCategory::Safe,
            kind: TargetKind::Directories {
                allowed_extensions: None,
            },
            paths: dedup_paths(dev_paths),
            requires_admin: false,
            watched_processes: Vec::new(),
            running_processes: Vec::new(),
            selected: true,
            scanned: false,
            size_bytes: 0,
            file_count: 0,
            skipped_reparse: 0,
        },
    ]
}

/// Grup 2 — Browser & Kreatif (*Perlu Konfirmasi* — tidak dicentang default).
pub fn build_browser_creative_targets() -> Vec<CleanTarget> {
    let local_app = std::env::var_os("LOCALAPPDATA").map(PathBuf::from);
    let roaming_app = std::env::var_os("APPDATA").map(PathBuf::from);

    let mut adobe_paths = Vec::new();
    if let Some(ref ra) = roaming_app {
        let common = ra.join(r"Adobe\Common");
        adobe_paths.push(common.join("Media Cache"));
        adobe_paths.push(common.join("Media Cache Files"));
        adobe_paths.push(common.join("Peak Files"));
        adobe_paths.push(common.join("Team Projects Cache"));
    }

    let chrome_paths = local_app
        .as_ref()
        .map(|la| discover_browser_cache_paths(&la.join(r"Google\Chrome\User Data")))
        .unwrap_or_default();
    let edge_paths = local_app
        .as_ref()
        .map(|la| discover_browser_cache_paths(&la.join(r"Microsoft\Edge\User Data")))
        .unwrap_or_default();
    let brave_paths = local_app
        .as_ref()
        .map(|la| discover_browser_cache_paths(&la.join(r"BraveSoftware\Brave-Browser\User Data")))
        .unwrap_or_default();

    vec![
        CleanTarget {
            id: "adobe_media_cache".to_owned(),
            name: "Adobe Media Cache".to_owned(),
            description:
                "Cache media & peak files After Effects, Premiere Pro, dan Photoshop (akan dibuat ulang otomatis)."
                    .to_owned(),
            category: CleanerCategory::BrowserCreative,
            kind: TargetKind::Directories {
                allowed_extensions: None,
            },
            paths: dedup_paths(adobe_paths),
            requires_admin: false,
            watched_processes: vec!["AfterFX.exe", "Photoshop.exe", "Adobe Premiere Pro.exe"],
            running_processes: Vec::new(),
            selected: false,
            scanned: false,
            size_bytes: 0,
            file_count: 0,
            skipped_reparse: 0,
        },
        CleanTarget {
            id: "browser_chrome".to_owned(),
            name: "Google Chrome Cache (Multi-Profil)".to_owned(),
            description:
                "Khusus folder Cache, Code Cache & GPUCache seluruh profil — tidak menyentuh cookies, password, atau bookmark."
                    .to_owned(),
            category: CleanerCategory::BrowserCreative,
            kind: TargetKind::Directories {
                allowed_extensions: None,
            },
            paths: dedup_paths(chrome_paths),
            requires_admin: false,
            watched_processes: vec!["chrome.exe"],
            running_processes: Vec::new(),
            selected: false,
            scanned: false,
            size_bytes: 0,
            file_count: 0,
            skipped_reparse: 0,
        },
        CleanTarget {
            id: "browser_edge".to_owned(),
            name: "Microsoft Edge Cache (Multi-Profil)".to_owned(),
            description:
                "Khusus folder Cache, Code Cache & GPUCache seluruh profil — cookies, password & bookmark tetap aman."
                    .to_owned(),
            category: CleanerCategory::BrowserCreative,
            kind: TargetKind::Directories {
                allowed_extensions: None,
            },
            paths: dedup_paths(edge_paths),
            requires_admin: false,
            watched_processes: vec!["msedge.exe"],
            running_processes: Vec::new(),
            selected: false,
            scanned: false,
            size_bytes: 0,
            file_count: 0,
            skipped_reparse: 0,
        },
        CleanTarget {
            id: "browser_brave".to_owned(),
            name: "Brave Browser Cache (Multi-Profil)".to_owned(),
            description:
                "Khusus folder Cache, Code Cache & GPUCache seluruh profil — cookies, password & bookmark tetap aman."
                    .to_owned(),
            category: CleanerCategory::BrowserCreative,
            kind: TargetKind::Directories {
                allowed_extensions: None,
            },
            paths: dedup_paths(brave_paths),
            requires_admin: false,
            watched_processes: vec!["brave.exe"],
            running_processes: Vec::new(),
            selected: false,
            scanned: false,
            size_bytes: 0,
            file_count: 0,
            skipped_reparse: 0,
        },
        CleanTarget {
            id: "empty_recycle_bin".to_owned(),
            name: "Kosongkan Recycle Bin".to_owned(),
            description:
                "Mengosongkan seluruh berkas di Recycle Bin Windows (tidak dapat dibatalkan setelah dikosongkan)."
                    .to_owned(),
            category: CleanerCategory::BrowserCreative,
            kind: TargetKind::RecycleBin,
            paths: Vec::new(),
            requires_admin: false,
            watched_processes: Vec::new(),
            running_processes: Vec::new(),
            selected: false,
            scanned: false,
            size_bytes: 0,
            file_count: 0,
            skipped_reparse: 0,
        },
    ]
}

/// Grup 3 — Sistem (*Memerlukan Mode Administrator*).
pub fn build_system_targets() -> Vec<CleanTarget> {
    vec![
        CleanTarget {
            id: "sys_delivery_opt".to_owned(),
            name: "Delivery Optimization Cache".to_owned(),
            description: "Cache distribusi pembaruan Windows (DeliveryOptimization\\Cache)."
                .to_owned(),
            category: CleanerCategory::System,
            kind: TargetKind::Directories {
                allowed_extensions: None,
            },
            paths: vec![PathBuf::from(
                r"C:\Windows\ServiceProfiles\NetworkService\AppData\Local\Microsoft\Windows\DeliveryOptimization\Cache",
            )],
            requires_admin: true,
            watched_processes: Vec::new(),
            running_processes: Vec::new(),
            selected: false,
            scanned: false,
            size_bytes: 0,
            file_count: 0,
            skipped_reparse: 0,
        },
        CleanTarget {
            id: "sys_panther_logs".to_owned(),
            name: "Windows Setup/Upgrade Logs (Panther)".to_owned(),
            description:
                "Khusus berkas log instalasi/upgrade (.log, .xml, .etl) di C:\\Windows\\Panther."
                    .to_owned(),
            category: CleanerCategory::System,
            kind: TargetKind::Directories {
                allowed_extensions: Some(PANTHER_EXTENSIONS),
            },
            paths: vec![PathBuf::from(r"C:\Windows\Panther")],
            requires_admin: true,
            watched_processes: Vec::new(),
            running_processes: Vec::new(),
            selected: false,
            scanned: false,
            size_bytes: 0,
            file_count: 0,
            skipped_reparse: 0,
        },
        CleanTarget {
            id: "sys_win_update".to_owned(),
            name: "Windows Update Download Cache".to_owned(),
            description:
                "Sisa paket unduhan Windows Update di C:\\Windows\\SoftwareDistribution\\Download."
                    .to_owned(),
            category: CleanerCategory::System,
            kind: TargetKind::Directories {
                allowed_extensions: None,
            },
            paths: vec![PathBuf::from(r"C:\Windows\SoftwareDistribution\Download")],
            requires_admin: true,
            watched_processes: Vec::new(),
            running_processes: Vec::new(),
            selected: false,
            scanned: false,
            size_bytes: 0,
            file_count: 0,
            skipped_reparse: 0,
        },
        CleanTarget {
            id: "sys_wer".to_owned(),
            name: "Windows Error Reporting (WER)".to_owned(),
            description: "Arsip & antrean laporan error Windows di ProgramData\\Microsoft\\Windows\\WER."
                .to_owned(),
            category: CleanerCategory::System,
            kind: TargetKind::Directories {
                allowed_extensions: None,
            },
            paths: vec![
                PathBuf::from(r"C:\ProgramData\Microsoft\Windows\WER\ReportQueue"),
                PathBuf::from(r"C:\ProgramData\Microsoft\Windows\WER\ReportArchive"),
                PathBuf::from(r"C:\ProgramData\Microsoft\Windows\WER\Temp"),
            ],
            requires_admin: true,
            watched_processes: Vec::new(),
            running_processes: Vec::new(),
            selected: false,
            scanned: false,
            size_bytes: 0,
            file_count: 0,
            skipped_reparse: 0,
        },
    ]
}

/// Menemukan folder cache spesifik pada seluruh profil browser Chromium (Chrome / Edge / Brave).
/// TIDAK PERNAH menyertakan folder/file Cookies, Bookmarks, Login Data, History, atau Extensions.
pub fn discover_browser_cache_paths(user_data_dir: &Path) -> Vec<PathBuf> {
    let mut found = Vec::new();
    if !user_data_dir.exists() || is_reparse_point(user_data_dir) {
        return found;
    }

    // Cache tingkat root User Data (shader GPU)
    for root_cache in ["ShaderCache", "GrShaderCache", "GraphiteDawnCache"] {
        let p = user_data_dir.join(root_cache);
        if p.is_dir() && !is_reparse_point(&p) {
            found.push(p);
        }
    }

    // Pindai setiap profil (Default, Profile 1, Profile 2, Guest Profile, dll.)
    if let Ok(entries) = fs::read_dir(user_data_dir) {
        for entry in entries.flatten() {
            let profile_dir = entry.path();
            if !profile_dir.is_dir() || is_reparse_point(&profile_dir) {
                continue;
            }
            let cache_data = profile_dir.join(r"Cache\Cache_Data");
            if cache_data.is_dir() && !is_reparse_point(&cache_data) {
                found.push(cache_data);
            } else {
                let cache_root = profile_dir.join("Cache");
                if cache_root.is_dir() && !is_reparse_point(&cache_root) {
                    found.push(cache_root);
                }
            }

            for rel in [
                "Code Cache",
                "GPUCache",
                r"Service Worker\CacheStorage",
                r"Service Worker\ScriptCache",
            ] {
                let p = profile_dir.join(rel);
                if p.is_dir() && !is_reparse_point(&p) {
                    found.push(p);
                }
            }
        }
    }

    found
}

fn dedup_paths(paths: Vec<PathBuf>) -> Vec<PathBuf> {
    let mut seen = HashSet::new();
    let mut out = Vec::new();
    for p in paths {
        let key = normalize_windows_path(&p);
        if !key.is_empty() && seen.insert(key) {
            out.push(p);
        }
    }
    out
}

fn matches_allowed_extension(path: &Path, allowed: Option<&[&str]>) -> bool {
    let Some(exts) = allowed else {
        return true;
    };
    let Some(ext) = path.extension().and_then(|e| e.to_str()) else {
        return false;
    };
    let lower = ext.to_lowercase();
    exts.iter().any(|allowed_ext| *allowed_ext == lower)
}

/// Menghitung ukuran fisik file di disk (sparse-aware via `GetCompressedFileSizeW`).
#[cfg(windows)]
pub fn file_size_on_disk(path: &Path, fallback_len: u64) -> u64 {
    use std::os::windows::ffi::OsStrExt;
    use windows_sys::Win32::Foundation::{GetLastError, NO_ERROR};
    use windows_sys::Win32::Storage::FileSystem::{GetCompressedFileSizeW, INVALID_FILE_SIZE};

    let wide: Vec<u16> = path
        .as_os_str()
        .encode_wide()
        .chain(std::iter::once(0))
        .collect();

    let mut high: u32 = 0;
    let low = unsafe { GetCompressedFileSizeW(wide.as_ptr(), &mut high) };
    if low == INVALID_FILE_SIZE {
        let err = unsafe { GetLastError() };
        if err != NO_ERROR {
            return fallback_len;
        }
    }
    ((high as u64) << 32) | (low as u64)
}

#[cfg(not(windows))]
pub fn file_size_on_disk(_path: &Path, fallback_len: u64) -> u64 {
    fallback_len
}

/// Mengambil ukuran & jumlah item Recycle Bin Windows secara real-time (`SHQueryRecycleBinW`).
#[cfg(windows)]
pub fn query_recycle_bin() -> (u64, u64) {
    use std::mem::size_of;
    use windows_sys::Win32::System::Com::{
        CoInitializeEx, CoUninitialize, COINIT_APARTMENTTHREADED,
    };
    use windows_sys::Win32::UI::Shell::{SHQueryRecycleBinW, SHQUERYRBINFO};

    unsafe {
        let co_hr = CoInitializeEx(std::ptr::null(), COINIT_APARTMENTTHREADED as u32);
        let should_uninit = co_hr >= 0;

        let mut info = SHQUERYRBINFO {
            cbSize: size_of::<SHQUERYRBINFO>() as u32,
            i64Size: 0,
            i64NumItems: 0,
        };
        let hr = SHQueryRecycleBinW(std::ptr::null(), &mut info);

        if should_uninit {
            CoUninitialize();
        }

        if hr == 0 {
            (info.i64Size.max(0) as u64, info.i64NumItems.max(0) as u64)
        } else {
            (0, 0)
        }
    }
}

#[cfg(not(windows))]
pub fn query_recycle_bin() -> (u64, u64) {
    (0, 0)
}

/// Mengosongkan Recycle Bin Windows (`SHEmptyRecycleBinW`) dengan inisialisasi COM STA
/// serta fallback per-drive agar kegagalan pada satu drive tidak menggagalkan drive lain.
#[cfg(windows)]
pub fn empty_recycle_bin() -> Result<(), String> {
    use crate::core::drives::list_drives;
    use windows_sys::Win32::System::Com::{
        CoInitializeEx, CoUninitialize, COINIT_APARTMENTTHREADED,
    };
    use windows_sys::Win32::UI::Shell::{
        SHEmptyRecycleBinW, SHERB_NOCONFIRMATION, SHERB_NOPROGRESSUI, SHERB_NOSOUND,
    };

    let flags = SHERB_NOCONFIRMATION | SHERB_NOPROGRESSUI | SHERB_NOSOUND;

    unsafe {
        let co_hr = CoInitializeEx(std::ptr::null(), COINIT_APARTMENTTHREADED as u32);
        let should_uninit = co_hr >= 0;

        let mut last_hr = SHEmptyRecycleBinW(std::ptr::null_mut(), std::ptr::null(), flags);

        // Jika panggilan global gagal atau masih ada item tersisa, coba kosongkan tiap drive
        let (rem_size, rem_count) = query_recycle_bin();
        if last_hr != 0 || rem_size > 0 || rem_count > 0 {
            for drv in list_drives() {
                let root_wide: Vec<u16> = drv
                    .root_path
                    .to_string_lossy()
                    .encode_utf16()
                    .chain(std::iter::once(0))
                    .collect();
                let hr_drv = SHEmptyRecycleBinW(std::ptr::null_mut(), root_wide.as_ptr(), flags);
                if hr_drv == 0 {
                    last_hr = 0;
                }
            }
        }

        if should_uninit {
            CoUninitialize();
        }

        let (final_size, final_count) = query_recycle_bin();
        if final_size == 0 && final_count == 0 {
            Ok(())
        } else if last_hr == 0 {
            Err(format!(
                "Masih tersisa {final_count} item di Recycle Bin (mungkin butuh Mode Admin atau sedang digunakan)."
            ))
        } else {
            Err(format!(
                "Gagal mengosongkan Recycle Bin (HRESULT 0x{:08X}). Coba aktifkan Mode Admin.",
                last_hr as u32
            ))
        }
    }
}

#[cfg(not(windows))]
pub fn empty_recycle_bin() -> Result<(), String> {
    Err("Kosongkan Recycle Bin hanya didukung pada Windows.".to_owned())
}

/// Memindai semua target + mendeteksi proses aktif untuk badge peringatan.
pub fn scan_targets(targets: &[CleanTarget], whitelist: &[PathBuf]) -> Vec<TargetScanOutcome> {
    let running = list_running_processes();
    targets
        .iter()
        .map(|target| scan_single_target(target, whitelist, &running))
        .collect()
}

pub fn scan_single_target(
    target: &CleanTarget,
    whitelist: &[PathBuf],
    running_procs: &HashSet<String>,
) -> TargetScanOutcome {
    let running_matches = find_running_matches(running_procs, &target.watched_processes);

    if matches!(target.kind, TargetKind::RecycleBin) {
        let (size_bytes, file_count) = query_recycle_bin();
        return TargetScanOutcome {
            id: target.id.clone(),
            size_bytes,
            file_count,
            skipped_reparse: 0,
            running_processes: running_matches,
        };
    }

    let allowed_exts = match target.kind {
        TargetKind::Directories { allowed_extensions } => allowed_extensions,
        TargetKind::RecycleBin => None,
    };

    let mut size_bytes: u64 = 0;
    let mut file_count: u64 = 0;
    let mut skipped_reparse: u64 = 0;

    for root in &target.paths {
        if !root.exists() {
            continue;
        }
        if is_reparse_point(root) {
            skipped_reparse += 1;
            continue;
        }
        let Ok(entries) = fs::read_dir(root) else {
            continue;
        };

        let mut stack: Vec<PathBuf> = Vec::new();
        for entry in entries.flatten() {
            let path = entry.path();
            match check_delete_safety(&path, whitelist) {
                SafetyDecision::Allowed => stack.push(path),
                SafetyDecision::SkippedReparsePoint => skipped_reparse += 1,
                SafetyDecision::DeniedProtected(_) | SafetyDecision::DeniedWhitelist(_) => {}
            }
        }

        while let Some(current) = stack.pop() {
            if is_reparse_point(&current) {
                skipped_reparse += 1;
                continue;
            }
            let Ok(meta) = fs::symlink_metadata(&current) else {
                continue;
            };
            if meta.file_type().is_symlink() {
                skipped_reparse += 1;
                continue;
            }
            if meta.is_dir() {
                if let Ok(sub_entries) = fs::read_dir(&current) {
                    for sub in sub_entries.flatten() {
                        let sub_path = sub.path();
                        match check_delete_safety(&sub_path, whitelist) {
                            SafetyDecision::Allowed => stack.push(sub_path),
                            SafetyDecision::SkippedReparsePoint => skipped_reparse += 1,
                            SafetyDecision::DeniedProtected(_)
                            | SafetyDecision::DeniedWhitelist(_) => {}
                        }
                    }
                }
            } else if meta.is_file() && matches_allowed_extension(&current, allowed_exts) {
                file_count += 1;
                size_bytes = size_bytes.saturating_add(file_size_on_disk(&current, meta.len()));
            }
        }
    }

    TargetScanOutcome {
        id: target.id.clone(),
        size_bytes,
        file_count,
        skipped_reparse,
        running_processes: running_matches,
    }
}

/// Menjalankan simulasi (Dry-Run), Recycle Bin, atau Hapus Permanen untuk target terpilih.
/// Menerapkan guardrail `safety` pada setiap item, menegakkan batas Admin, & *graceful skip* file terkunci.
pub fn execute_clean(
    targets: &[CleanTarget],
    mode: CleanMode,
    whitelist: &[PathBuf],
    is_admin: bool,
) -> CleanReport {
    let selected: Vec<&CleanTarget> = targets
        .iter()
        .filter(|t| t.selected && !t.is_locked_for_user(is_admin))
        .collect();
    let mut report = CleanReport::new(mode, selected.len());

    // Jalankan target non-RecycleBin terlebih dahulu agar jika "Kosongkan Recycle Bin"
    // ikut dicentang, Recycle Bin dikosongkan terakhir secara bersih.
    let mut regular_targets = Vec::new();
    let mut recycle_bin_selected = false;

    for t in selected {
        match t.kind {
            TargetKind::RecycleBin => recycle_bin_selected = true,
            TargetKind::Directories { .. } => regular_targets.push(t),
        }
    }

    for target in regular_targets {
        let allowed_exts = match target.kind {
            TargetKind::Directories { allowed_extensions } => allowed_extensions,
            TargetKind::RecycleBin => None,
        };

        for root in &target.paths {
            if !root.exists() {
                continue;
            }
            if is_reparse_point(root) {
                report.skipped_reparse += 1;
                continue;
            }

            let Ok(entries) = fs::read_dir(root) else {
                continue;
            };

            let mut files_to_clean: Vec<(PathBuf, u64)> = Vec::new();
            let mut dirs_to_prune: Vec<PathBuf> = Vec::new();
            let mut walk_stack: Vec<PathBuf> = Vec::new();

            for entry in entries.flatten() {
                let p = entry.path();
                match check_delete_safety(&p, whitelist) {
                    SafetyDecision::Allowed => walk_stack.push(p),
                    SafetyDecision::SkippedReparsePoint => report.skipped_reparse += 1,
                    SafetyDecision::DeniedProtected(_) | SafetyDecision::DeniedWhitelist(_) => {
                        report.skipped_protected += 1;
                    }
                }
            }

            while let Some(current) = walk_stack.pop() {
                if is_reparse_point(&current) {
                    report.skipped_reparse += 1;
                    continue;
                }
                let Ok(meta) = fs::symlink_metadata(&current) else {
                    continue;
                };
                if meta.file_type().is_symlink() {
                    report.skipped_reparse += 1;
                    continue;
                }
                if meta.is_dir() {
                    dirs_to_prune.push(current.clone());
                    if let Ok(sub_entries) = fs::read_dir(&current) {
                        for sub in sub_entries.flatten() {
                            let sp = sub.path();
                            match check_delete_safety(&sp, whitelist) {
                                SafetyDecision::Allowed => walk_stack.push(sp),
                                SafetyDecision::SkippedReparsePoint => report.skipped_reparse += 1,
                                SafetyDecision::DeniedProtected(_)
                                | SafetyDecision::DeniedWhitelist(_) => {
                                    report.skipped_protected += 1;
                                }
                            }
                        }
                    }
                } else if meta.is_file() && matches_allowed_extension(&current, allowed_exts) {
                    let size = file_size_on_disk(&current, meta.len());
                    files_to_clean.push((current, size));
                }
            }

            match mode {
                CleanMode::DryRun => {
                    for (file_path, size) in &files_to_clean {
                        if is_file_locked(file_path) {
                            report.record_locked(file_path);
                        } else {
                            report.files_processed += 1;
                            report.reclaimed_bytes = report.reclaimed_bytes.saturating_add(*size);
                        }
                    }
                }
                CleanMode::RecycleBin => {
                    let mut unlocked_batch: Vec<(PathBuf, u64)> = Vec::new();
                    for (file_path, size) in files_to_clean {
                        if is_file_locked(&file_path) {
                            report.record_locked(&file_path);
                        } else {
                            unlocked_batch.push((file_path, size));
                        }
                    }

                    for chunk in unlocked_batch.chunks(64) {
                        let paths: Vec<&Path> = chunk.iter().map(|(p, _)| p.as_path()).collect();
                        if send_paths_to_recycle_bin(&paths).is_ok() {
                            for (_, size) in chunk {
                                report.files_processed += 1;
                                report.reclaimed_bytes =
                                    report.reclaimed_bytes.saturating_add(*size);
                            }
                        } else {
                            for (p, size) in chunk {
                                if send_paths_to_recycle_bin(&[p.as_path()]).is_ok() {
                                    report.files_processed += 1;
                                    report.reclaimed_bytes =
                                        report.reclaimed_bytes.saturating_add(*size);
                                } else {
                                    report.record_locked(p);
                                }
                            }
                        }
                    }

                    // Jika target berfilter ekstensi (mis. Panther), jangan hapus subfolder sistem
                    if allowed_exts.is_none() {
                        dirs_to_prune
                            .sort_by(|a, b| b.components().count().cmp(&a.components().count()));
                        for dir in dirs_to_prune {
                            let _ = fs::remove_dir(&dir);
                        }
                    }
                }
                CleanMode::Permanent => {
                    for (file_path, size) in files_to_clean {
                        if is_file_locked(&file_path) {
                            report.record_locked(&file_path);
                            continue;
                        }
                        if fs::remove_file(&file_path).is_ok() {
                            report.files_processed += 1;
                            report.reclaimed_bytes = report.reclaimed_bytes.saturating_add(size);
                        } else {
                            report.record_locked(&file_path);
                        }
                    }

                    if allowed_exts.is_none() {
                        dirs_to_prune
                            .sort_by(|a, b| b.components().count().cmp(&a.components().count()));
                        for dir in dirs_to_prune {
                            let _ = fs::remove_dir(&dir);
                        }
                    }
                }
            }
        }
    }

    if recycle_bin_selected {
        let (rb_size, rb_items) = query_recycle_bin();
        match mode {
            CleanMode::DryRun => {
                report.reclaimed_bytes = report.reclaimed_bytes.saturating_add(rb_size);
                report.files_processed = report.files_processed.saturating_add(rb_items);
            }
            CleanMode::RecycleBin | CleanMode::Permanent => {
                if rb_items > 0 || rb_size > 0 {
                    let res = empty_recycle_bin();
                    let (after_size, after_items) = query_recycle_bin();
                    let freed_bytes = rb_size.saturating_sub(after_size);
                    let freed_items = rb_items.saturating_sub(after_items);
                    report.reclaimed_bytes = report.reclaimed_bytes.saturating_add(freed_bytes);
                    report.files_processed = report.files_processed.saturating_add(freed_items);
                    if let Err(err) = res {
                        report.skipped_locked =
                            report.skipped_locked.saturating_add(after_items.max(1));
                        if report.locked_samples.len() < 20 {
                            report.locked_samples.push(format!("Recycle Bin: {err}"));
                        }
                    }
                }
            }
        }
    }

    report
}

/// Memeriksa secara non-destruktif apakah file sedang terkunci atau tidak memiliki izin tulis.
fn is_file_locked(path: &Path) -> bool {
    #[cfg(windows)]
    {
        use std::os::windows::fs::OpenOptionsExt;
        OpenOptions::new()
            .read(true)
            .write(true)
            .share_mode(0)
            .open(path)
            .is_err()
    }
    #[cfg(not(windows))]
    {
        OpenOptions::new().read(true).write(true).open(path).is_err()
    }
}

/// Memindahkan daftar file/folder ke Recycle Bin Windows via `SHFileOperationW` (`FOF_ALLOWUNDO`).
#[cfg(windows)]
pub fn send_paths_to_recycle_bin(paths: &[&Path]) -> Result<(), String> {
    use std::os::windows::ffi::OsStrExt;
    use windows_sys::Win32::UI::Shell::{
        SHFileOperationW, FOF_ALLOWUNDO, FOF_NOCONFIRMATION, FOF_NOERRORUI, FOF_SILENT, FO_DELETE,
        SHFILEOPSTRUCTW,
    };

    if paths.is_empty() {
        return Ok(());
    }

    let mut wide_buf: Vec<u16> = Vec::new();
    for path in paths {
        wide_buf.extend(path.as_os_str().encode_wide());
        wide_buf.push(0);
    }
    wide_buf.push(0);

    let mut op = SHFILEOPSTRUCTW {
        hwnd: std::ptr::null_mut(),
        wFunc: FO_DELETE,
        pFrom: wide_buf.as_ptr(),
        pTo: std::ptr::null(),
        fFlags: (FOF_ALLOWUNDO | FOF_NOCONFIRMATION | FOF_NOERRORUI | FOF_SILENT) as u16,
        fAnyOperationsAborted: 0,
        hNameMappings: std::ptr::null_mut(),
        lpszProgressTitle: std::ptr::null(),
    };

    let code = unsafe { SHFileOperationW(&mut op) };
    if code == 0 && op.fAnyOperationsAborted == 0 {
        Ok(())
    } else {
        Err(format!("SHFileOperationW gagal (kode {code})"))
    }
}

#[cfg(not(windows))]
pub fn send_paths_to_recycle_bin(_paths: &[&Path]) -> Result<(), String> {
    Err("Recycle Bin hanya didukung pada Windows.".to_owned())
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::time::{SystemTime, UNIX_EPOCH};

    fn make_temp_test_dir(tag: &str) -> PathBuf {
        let nanos = SystemTime::now()
            .duration_since(UNIX_EPOCH)
            .unwrap()
            .as_nanos();
        let dir = std::env::temp_dir().join(format!("rapidisk_test_{tag}_{nanos}"));
        fs::create_dir_all(&dir).unwrap();
        dir
    }

    fn make_dir_target(id: &str, paths: Vec<PathBuf>, exts: Option<&'static [&'static str]>) -> CleanTarget {
        CleanTarget {
            id: id.to_owned(),
            name: id.to_owned(),
            description: "Test".to_owned(),
            category: CleanerCategory::Safe,
            kind: TargetKind::Directories {
                allowed_extensions: exts,
            },
            paths,
            requires_admin: false,
            watched_processes: Vec::new(),
            running_processes: Vec::new(),
            selected: true,
            scanned: false,
            size_bytes: 0,
            file_count: 0,
            skipped_reparse: 0,
        }
    }

    #[test]
    fn test_scan_and_dry_run_preserves_all_files() {
        let root = make_temp_test_dir("dryrun");
        let f1 = root.join("alpha.tmp");
        let sub = root.join("nested");
        fs::create_dir_all(&sub).unwrap();
        let f2 = sub.join("beta.tmp");

        fs::write(&f1, vec![b'a'; 4096]).unwrap();
        fs::write(&f2, vec![b'b'; 8192]).unwrap();

        let target = make_dir_target("test_target", vec![root.clone()], None);
        let empty_procs = HashSet::new();

        let scan = scan_single_target(&target, &[], &empty_procs);
        assert_eq!(scan.file_count, 2);
        assert!(scan.size_bytes >= 12_288);

        let report = execute_clean(&[target], CleanMode::DryRun, &[], false);
        assert_eq!(report.mode, CleanMode::DryRun);
        assert_eq!(report.files_processed, 2);
        assert_eq!(report.skipped_locked, 0);
        assert!(report.reclaimed_bytes >= 12_288);
        assert!(f1.exists());
        assert!(f2.exists());

        let _ = fs::remove_dir_all(&root);
    }

    #[test]
    fn test_whitelist_excludes_protected_subfolder_even_in_permanent_mode() {
        let root = make_temp_test_dir("whitelist_perm");
        let keep_dir = root.join("keep_me");
        let clean_dir = root.join("clean_me");
        fs::create_dir_all(&keep_dir).unwrap();
        fs::create_dir_all(&clean_dir).unwrap();

        let kept_file = keep_dir.join("important.tmp");
        let deleted_file = clean_dir.join("junk.tmp");
        fs::write(&kept_file, vec![1u8; 4096]).unwrap();
        fs::write(&deleted_file, vec![2u8; 4096]).unwrap();

        let target = make_dir_target("test_wl", vec![root.clone()], None);
        let whitelist = vec![keep_dir.clone()];

        let report = execute_clean(&[target], CleanMode::Permanent, &whitelist, false);
        assert_eq!(report.files_processed, 1);
        assert!(report.skipped_protected >= 1);
        assert!(kept_file.exists(), "File dalam Whitelist TIDAK BOLEH terhapus!");
        assert!(!deleted_file.exists(), "File di luar Whitelist harus terhapus.");

        let _ = fs::remove_dir_all(&root);
    }

    #[test]
    fn test_extension_filter_for_panther_logs() {
        let root = make_temp_test_dir("panther_filter");
        let log_f = root.join("setupact.log");
        let xml_f = root.join("unattend.xml");
        let etl_f = root.join("trace.etl");
        let dll_f = root.join("important.dll");

        fs::write(&log_f, vec![1u8; 1024]).unwrap();
        fs::write(&xml_f, vec![2u8; 1024]).unwrap();
        fs::write(&etl_f, vec![3u8; 1024]).unwrap();
        fs::write(&dll_f, vec![4u8; 1024]).unwrap();

        let target = make_dir_target("panther", vec![root.clone()], Some(PANTHER_EXTENSIONS));
        let empty_procs = HashSet::new();
        let scan = scan_single_target(&target, &[], &empty_procs);
        assert_eq!(scan.file_count, 3);

        let report = execute_clean(&[target], CleanMode::Permanent, &[], true);
        assert_eq!(report.files_processed, 3);
        assert!(!log_f.exists());
        assert!(!xml_f.exists());
        assert!(!etl_f.exists());
        assert!(dll_f.exists(), "File non-log/xml/etl tidak boleh tersentuh!");

        let _ = fs::remove_dir_all(&root);
    }

    #[test]
    fn test_browser_cache_discovery_ignores_sensitive_files() {
        let root = make_temp_test_dir("browser_profiles");
        let def = root.join("Default");
        let prof1 = root.join("Profile 1");
        fs::create_dir_all(def.join(r"Cache\Cache_Data")).unwrap();
        fs::create_dir_all(def.join("Code Cache")).unwrap();
        fs::create_dir_all(def.join("Extensions")).unwrap();
        fs::write(def.join("Cookies"), b"secret_cookie").unwrap();
        fs::write(def.join("Bookmarks"), b"my_bookmarks").unwrap();
        fs::create_dir_all(prof1.join("GPUCache")).unwrap();

        let paths = discover_browser_cache_paths(&root);
        assert_eq!(paths.len(), 3);
        for p in &paths {
            let s = p.to_string_lossy().to_lowercase();
            assert!(!s.contains("cookies"));
            assert!(!s.contains("bookmarks"));
            assert!(!s.contains("extensions"));
        }

        let _ = fs::remove_dir_all(&root);
    }

    #[test]
    fn test_protected_system_path_never_cleaned() {
        let target = make_dir_target("bad_target", vec![PathBuf::from(r"C:\Windows\System32")], None);
        let report = execute_clean(&[target], CleanMode::DryRun, &[], true);
        assert_eq!(report.files_processed, 0);
        assert_eq!(report.reclaimed_bytes, 0);
        assert!(report.skipped_protected > 0);
    }
}
