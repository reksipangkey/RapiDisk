use crate::core::config::RapiDiskConfig;
use crate::core::process::{find_running_matches, list_running_processes};
use crate::core::safety::{
    check_delete_safety, is_reparse_point, normalize_windows_path, SafetyDecision,
};
use std::collections::HashSet;
use std::fs::{self, OpenOptions};
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicBool, AtomicU64, AtomicUsize, Ordering};
use std::sync::{Arc, Mutex};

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
pub struct DiscoveredLocation {
    pub label: String,
    pub path: PathBuf,
    pub size_bytes: u64,
    pub file_count: u64,
    pub selected: bool,
}

#[derive(Debug, Clone)]
pub struct CleanTarget {
    pub id: String,
    pub name: String,
    pub description: String,
    pub category: CleanerCategory,
    pub kind: TargetKind,
    pub paths: Vec<PathBuf>,
    /// Rincian sub-lokasi yang terdeteksi secara dinamis di disk beserta ukuran & status centang masing-masing.
    pub locations: Vec<DiscoveredLocation>,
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
        self.locations
            .iter()
            .find(|l| l.path.exists())
            .map(|l| &l.path)
            .or_else(|| self.paths.iter().find(|p| p.exists()))
    }

    pub fn is_locked_for_user(&self, is_admin: bool) -> bool {
        self.requires_admin && !is_admin
    }

    pub fn is_empty_after_scan(&self) -> bool {
        self.scanned && self.size_bytes == 0 && self.file_count == 0
    }

    /// Total byte yang benar-benar dipilih (memperhitungkan checkbox per sub-lokasi).
    pub fn selected_bytes(&self) -> u64 {
        if !self.selected {
            return 0;
        }
        if matches!(self.kind, TargetKind::RecycleBin) || self.locations.is_empty() {
            return self.size_bytes;
        }
        self.locations
            .iter()
            .filter(|l| l.selected)
            .map(|l| l.size_bytes)
            .sum()
    }

    /// Total jumlah file yang benar-benar dipilih (memperhitungkan checkbox per sub-lokasi).
    pub fn selected_files(&self) -> u64 {
        if !self.selected {
            return 0;
        }
        if matches!(self.kind, TargetKind::RecycleBin) || self.locations.is_empty() {
            return self.file_count;
        }
        self.locations
            .iter()
            .filter(|l| l.selected)
            .map(|l| l.file_count)
            .sum()
    }

    /// Mengembalikan `(jumlah_dipilih, total_lokasi_berisi)` untuk menampilkan badge "Sebagian (M/N)".
    pub fn partial_selection_counts(&self) -> Option<(usize, usize)> {
        if self.locations.len() <= 1 {
            return None;
        }
        let non_empty: Vec<&DiscoveredLocation> = self
            .locations
            .iter()
            .filter(|l| !self.scanned || l.size_bytes > 0 || l.file_count > 0)
            .collect();
        let pool = if non_empty.is_empty() {
            self.locations.iter().collect::<Vec<_>>()
        } else {
            non_empty
        };
        let total = pool.len();
        let checked = pool.iter().filter(|l| l.selected).count();
        if checked > 0 && checked < total {
            Some((checked, total))
        } else {
            None
        }
    }

    /// Menyetel status pilih target induk beserta seluruh sub-lokasi yang relevan.
    pub fn set_all_selected(&mut self, val: bool) {
        self.selected = val;
        for loc in &mut self.locations {
            if val {
                loc.selected = !self.scanned || loc.size_bytes > 0 || loc.file_count > 0;
            } else {
                loc.selected = false;
            }
        }
    }

    /// Menyelaraskan status `target.selected` berdasarkan checkbox sub-lokasi.
    pub fn sync_selected_from_locations(&mut self) {
        if !self.locations.is_empty() {
            self.selected = self.locations.iter().any(|l| l.selected);
        }
    }

    /// Ringkasan path untuk ditampilkan di kartu target.
    pub fn display_paths(&self) -> String {
        if matches!(self.kind, TargetKind::RecycleBin) {
            return "Recycle Bin Windows (semua drive)".to_owned();
        }
        let active_locs: Vec<&DiscoveredLocation> = self
            .locations
            .iter()
            .filter(|l| !self.scanned || l.size_bytes > 0 || l.file_count > 0)
            .collect();
        if !active_locs.is_empty() {
            if active_locs.len() == 1 {
                active_locs[0].path.display().to_string()
            } else {
                format!(
                    "{} (+{} lokasi berisi)",
                    active_locs[0].path.display(),
                    active_locs.len() - 1
                )
            }
        } else {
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
                "Tidak ada lokasi ditemukan pada PC ini".to_owned()
            }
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
    pub locations: Vec<DiscoveredLocation>,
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
    pub cancelled: bool,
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
            cancelled: false,
        }
    }

    fn record_locked(&mut self, path: &Path) {
        self.skipped_locked += 1;
        if self.locked_samples.len() < 20 {
            self.locked_samples.push(path.display().to_string());
        }
    }
}

/// Jenis operasi yang sedang dilaporkan oleh `CleanerProgress`.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum CleanerProgressKind {
    Scan,
    DryRun,
    RecycleBin,
    Permanent,
}

impl From<CleanMode> for CleanerProgressKind {
    fn from(mode: CleanMode) -> Self {
        match mode {
            CleanMode::DryRun => CleanerProgressKind::DryRun,
            CleanMode::RecycleBin => CleanerProgressKind::RecycleBin,
            CleanMode::Permanent => CleanerProgressKind::Permanent,
        }
    }
}

/// Snapshot ringan status progres pemindaian/pembersihan untuk dirender di UI.
#[derive(Debug, Clone)]
pub struct CleanerProgressSnapshot {
    pub kind: CleanerProgressKind,
    pub current_target: String,
    pub targets_done: usize,
    pub targets_total: usize,
    pub files_done: u64,
    pub files_total: u64,
    pub bytes_done: u64,
    pub bytes_total: u64,
    pub skipped_locked: u64,
    pub cancelled: bool,
}

impl CleanerProgressSnapshot {
    /// Fraksi progres `0.0..=1.0`.
    pub fn fraction(&self) -> f32 {
        match self.kind {
            CleanerProgressKind::Scan => {
                if self.targets_total == 0 {
                    0.0
                } else {
                    (self.targets_done as f32 / self.targets_total as f32).clamp(0.0, 1.0)
                }
            }
            CleanerProgressKind::DryRun
            | CleanerProgressKind::RecycleBin
            | CleanerProgressKind::Permanent => {
                if self.files_total > 0 {
                    let done = self.files_done.saturating_add(self.skipped_locked);
                    (done as f32 / self.files_total as f32).clamp(0.0, 1.0)
                } else if self.bytes_total > 0 {
                    (self.bytes_done as f32 / self.bytes_total as f32).clamp(0.0, 1.0)
                } else if self.targets_total > 0 {
                    (self.targets_done as f32 / self.targets_total as f32).clamp(0.0, 1.0)
                } else {
                    0.0
                }
            }
        }
    }

    pub fn percent(&self) -> u8 {
        (self.fraction() * 100.0).round().clamp(0.0, 100.0) as u8
    }
}

/// Handle progres bersama (thread-safe, lock-free untuk counter) antara worker pembersih & UI.
#[derive(Clone)]
pub struct CleanerProgress {
    kind: CleanerProgressKind,
    current_target: Arc<Mutex<String>>,
    targets_done: Arc<AtomicUsize>,
    targets_total: Arc<AtomicUsize>,
    files_done: Arc<AtomicU64>,
    files_total: Arc<AtomicU64>,
    bytes_done: Arc<AtomicU64>,
    bytes_total: Arc<AtomicU64>,
    skipped_locked: Arc<AtomicU64>,
    cancel: Arc<AtomicBool>,
}

impl CleanerProgress {
    pub fn new(
        kind: CleanerProgressKind,
        targets_total: usize,
        files_total: u64,
        bytes_total: u64,
    ) -> Self {
        Self {
            kind,
            current_target: Arc::new(Mutex::new(String::new())),
            targets_done: Arc::new(AtomicUsize::new(0)),
            targets_total: Arc::new(AtomicUsize::new(targets_total)),
            files_done: Arc::new(AtomicU64::new(0)),
            files_total: Arc::new(AtomicU64::new(files_total)),
            bytes_done: Arc::new(AtomicU64::new(0)),
            bytes_total: Arc::new(AtomicU64::new(bytes_total)),
            skipped_locked: Arc::new(AtomicU64::new(0)),
            cancel: Arc::new(AtomicBool::new(false)),
        }
    }

    pub fn set_current_target(&self, name: impl Into<String>) {
        if let Ok(mut guard) = self.current_target.lock() {
            *guard = name.into();
        }
    }

    pub fn set_targets_total(&self, total: usize) {
        self.targets_total.store(total, Ordering::Relaxed);
    }

    pub fn inc_targets_done(&self) {
        self.targets_done.fetch_add(1, Ordering::Relaxed);
    }

    pub fn ensure_files_total_at_least(&self, min_total: u64) {
        self.files_total.fetch_max(min_total, Ordering::Relaxed);
    }

    pub fn ensure_bytes_total_at_least(&self, min_total: u64) {
        self.bytes_total.fetch_max(min_total, Ordering::Relaxed);
    }

    pub fn add_processed(&self, files: u64, bytes: u64) {
        if files > 0 {
            self.files_done.fetch_add(files, Ordering::Relaxed);
        }
        if bytes > 0 {
            self.bytes_done.fetch_add(bytes, Ordering::Relaxed);
        }
    }

    pub fn add_skipped_locked(&self, count: u64) {
        if count > 0 {
            self.skipped_locked.fetch_add(count, Ordering::Relaxed);
        }
    }

    pub fn request_cancel(&self) {
        self.cancel.store(true, Ordering::Relaxed);
    }

    pub fn is_cancelled(&self) -> bool {
        self.cancel.load(Ordering::Relaxed)
    }

    pub fn snapshot(&self) -> CleanerProgressSnapshot {
        let current_target = self
            .current_target
            .lock()
            .map(|g| g.clone())
            .unwrap_or_default();
        CleanerProgressSnapshot {
            kind: self.kind,
            current_target,
            targets_done: self.targets_done.load(Ordering::Relaxed),
            targets_total: self.targets_total.load(Ordering::Relaxed),
            files_done: self.files_done.load(Ordering::Relaxed),
            files_total: self.files_total.load(Ordering::Relaxed),
            bytes_done: self.bytes_done.load(Ordering::Relaxed),
            bytes_total: self.bytes_total.load(Ordering::Relaxed),
            skipped_locked: self.skipped_locked.load(Ordering::Relaxed),
            cancelled: self.cancel.load(Ordering::Relaxed),
        }
    }
}

/// Snapshot progres pengosongan Recycle Bin untuk Tab Pemeliharaan.
#[derive(Debug, Clone)]
pub struct RecycleBinProgressSnapshot {
    pub active_drive: String,
    pub drives_done: usize,
    pub drives_total: usize,
    pub initial_items: u64,
    pub initial_bytes: u64,
    pub remaining_items: u64,
    pub remaining_bytes: u64,
    pub cleared_items_direct: u64,
    pub cleared_bytes_direct: u64,
    pub cancelled: bool,
}

impl RecycleBinProgressSnapshot {
    pub fn cleared_items(&self) -> u64 {
        let by_rem = self.initial_items.saturating_sub(self.remaining_items);
        by_rem
            .max(self.cleared_items_direct)
            .min(self.initial_items.max(self.cleared_items_direct))
    }

    pub fn cleared_bytes(&self) -> u64 {
        let by_rem = self.initial_bytes.saturating_sub(self.remaining_bytes);
        by_rem
            .max(self.cleared_bytes_direct)
            .min(self.initial_bytes.max(self.cleared_bytes_direct))
    }

    /// Fraksi progres `0.0..=1.0` berdasarkan item/byte terhapus (per-file paralel) atau drive selesai.
    pub fn fraction(&self) -> f32 {
        let total_i = self.initial_items.max(self.cleared_items_direct);
        let total_b = self.initial_bytes.max(self.cleared_bytes_direct);
        let by_items = if total_i > 0 {
            self.cleared_items() as f32 / total_i as f32
        } else {
            0.0
        };
        let by_bytes = if total_b > 0 {
            self.cleared_bytes() as f32 / total_b as f32
        } else {
            0.0
        };
        let by_drives = if self.drives_total > 0 {
            self.drives_done as f32 / self.drives_total as f32
        } else {
            0.0
        };
        by_items.max(by_bytes).max(by_drives).clamp(0.0, 1.0)
    }

    pub fn percent(&self) -> u8 {
        (self.fraction() * 100.0).round().clamp(0.0, 100.0) as u8
    }
}

/// Handle progres bersama untuk pengosongan Recycle Bin paralel secara asinkron.
#[derive(Clone)]
pub struct RecycleBinProgress {
    active_drive: Arc<Mutex<String>>,
    drives_done: Arc<AtomicUsize>,
    drives_total: Arc<AtomicUsize>,
    initial_items: Arc<AtomicU64>,
    initial_bytes: Arc<AtomicU64>,
    remaining_items: Arc<AtomicU64>,
    remaining_bytes: Arc<AtomicU64>,
    cleared_items_direct: Arc<AtomicU64>,
    cleared_bytes_direct: Arc<AtomicU64>,
    cancel: Arc<AtomicBool>,
}

impl RecycleBinProgress {
    pub fn new(initial_bytes: u64, initial_items: u64) -> Self {
        Self {
            active_drive: Arc::new(Mutex::new("Recycle Bin".to_owned())),
            drives_done: Arc::new(AtomicUsize::new(0)),
            drives_total: Arc::new(AtomicUsize::new(0)),
            initial_items: Arc::new(AtomicU64::new(initial_items)),
            initial_bytes: Arc::new(AtomicU64::new(initial_bytes)),
            remaining_items: Arc::new(AtomicU64::new(initial_items)),
            remaining_bytes: Arc::new(AtomicU64::new(initial_bytes)),
            cleared_items_direct: Arc::new(AtomicU64::new(0)),
            cleared_bytes_direct: Arc::new(AtomicU64::new(0)),
            cancel: Arc::new(AtomicBool::new(false)),
        }
    }

    pub fn set_active_drive(&self, label: impl Into<String>) {
        if let Ok(mut g) = self.active_drive.lock() {
            *g = label.into();
        }
    }

    pub fn set_drives_total(&self, total: usize) {
        self.drives_total.store(total, Ordering::Relaxed);
    }

    pub fn inc_drives_done(&self) {
        self.drives_done.fetch_add(1, Ordering::Relaxed);
    }

    pub fn ensure_totals_at_least(&self, min_items: u64, min_bytes: u64) {
        self.initial_items.fetch_max(min_items, Ordering::Relaxed);
        self.initial_bytes.fetch_max(min_bytes, Ordering::Relaxed);
    }

    pub fn add_cleared(&self, items: u64, bytes: u64) {
        if items > 0 {
            self.cleared_items_direct.fetch_add(items, Ordering::Relaxed);
        }
        if bytes > 0 {
            self.cleared_bytes_direct.fetch_add(bytes, Ordering::Relaxed);
        }
    }

    pub fn update_remaining(&self, bytes: u64, items: u64) {
        self.remaining_bytes.store(bytes, Ordering::Relaxed);
        self.remaining_items.store(items, Ordering::Relaxed);
    }

    pub fn request_cancel(&self) {
        self.cancel.store(true, Ordering::Relaxed);
    }

    pub fn is_cancelled(&self) -> bool {
        self.cancel.load(Ordering::Relaxed)
    }

    pub fn snapshot(&self) -> RecycleBinProgressSnapshot {
        let active_drive = self
            .active_drive
            .lock()
            .map(|g| g.clone())
            .unwrap_or_default();
        RecycleBinProgressSnapshot {
            active_drive,
            drives_done: self.drives_done.load(Ordering::Relaxed),
            drives_total: self.drives_total.load(Ordering::Relaxed),
            initial_items: self.initial_items.load(Ordering::Relaxed),
            initial_bytes: self.initial_bytes.load(Ordering::Relaxed),
            remaining_items: self.remaining_items.load(Ordering::Relaxed),
            remaining_bytes: self.remaining_bytes.load(Ordering::Relaxed),
            cleared_items_direct: self.cleared_items_direct.load(Ordering::Relaxed),
            cleared_bytes_direct: self.cleared_bytes_direct.load(Ordering::Relaxed),
            cancelled: self.cancel.load(Ordering::Relaxed),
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

fn build_labeled_locations(
    labeled: Vec<(String, PathBuf)>,
    default_selected: bool,
) -> (Vec<PathBuf>, Vec<DiscoveredLocation>) {
    let mut seen = HashSet::new();
    let mut paths = Vec::new();
    let mut locations = Vec::new();
    for (label, path) in labeled {
        let key = normalize_windows_path(&path);
        if key.is_empty() || !seen.insert(key) {
            continue;
        }
        paths.push(path.clone());
        locations.push(DiscoveredLocation {
            label,
            path,
            size_bytes: 0,
            file_count: 0,
            selected: default_selected,
        });
    }
    (paths, locations)
}

fn prettify_updater_label(folder_name: &str) -> String {
    if folder_name.eq_ignore_ascii_case("squirreltemp") {
        return "Squirrel Installer Temp".to_owned();
    }
    let stripped = folder_name
        .strip_suffix("-updater")
        .or_else(|| folder_name.strip_suffix("-Updater"))
        .or_else(|| {
            let lower = folder_name.to_ascii_lowercase();
            lower
                .strip_suffix("-updater")
                .map(|s| &folder_name[..s.len()])
        })
        .unwrap_or(folder_name);
    let nice: String = stripped
        .split([' ', '_', '-'])
        .filter(|w| !w.is_empty())
        .map(|w| {
            let mut chars = w.chars();
            match chars.next() {
                Some(first) => format!("{}{}", first.to_uppercase(), chars.as_str()),
                None => String::new(),
            }
        })
        .collect::<Vec<_>>()
        .join(" ");
    if nice.is_empty() {
        folder_name.to_owned()
    } else {
        format!("{nice} Updater")
    }
}

/// Memindai 1 tingkat di `%LOCALAPPDATA%` secara dinamis untuk seluruh folder pembaruan
/// berpola `*-updater` dan `SquirrelTemp` yang benar-benar ada di PC ini.
pub fn discover_app_updater_dirs(local_app: &Path) -> Vec<(String, PathBuf)> {
    let mut found = Vec::new();
    if !local_app.exists() || is_reparse_point(local_app) {
        return found;
    }
    if let Ok(entries) = fs::read_dir(local_app) {
        for entry in entries.flatten() {
            let path = entry.path();
            if !path.is_dir() || is_reparse_point(&path) {
                continue;
            }
            let name = entry.file_name().to_string_lossy().into_owned();
            let lower = name.to_ascii_lowercase();
            if lower.ends_with("-updater") || lower == "squirreltemp" {
                found.push((prettify_updater_label(&name), path));
            }
        }
    }
    found.sort_by(|a, b| a.0.to_ascii_lowercase().cmp(&b.0.to_ascii_lowercase()));
    found
}

/// Mendeteksi otomatis cache shader & driver GPU yang benar-benar terpasang (NVIDIA, AMD, Intel, DirectX).
fn discover_gpu_cache_dirs(local_app: Option<&Path>) -> (String, String, Vec<(String, PathBuf)>) {
    let mut found = Vec::new();
    let mut vendors: Vec<&'static str> = Vec::new();

    let mut push_if_exists = |vendor: &'static str, label: &str, path: PathBuf| {
        if path.is_dir() && !is_reparse_point(&path) {
            if !vendors.contains(&vendor) {
                vendors.push(vendor);
            }
            found.push((label.to_owned(), path));
        }
    };

    if let Some(la) = local_app {
        push_if_exists("NVIDIA", "NVIDIA DXCache", la.join(r"NVIDIA\DXCache"));
        push_if_exists("NVIDIA", "NVIDIA GLCache", la.join(r"NVIDIA\GLCache"));
        push_if_exists("AMD", "AMD DxCache", la.join(r"AMD\DxCache"));
        push_if_exists("AMD", "AMD GLCache", la.join(r"AMD\GLCache"));
        push_if_exists("AMD", "AMD DxcCache", la.join(r"AMD\DxcCache"));
        push_if_exists("Intel", "Intel ShaderCache", la.join(r"Intel\ShaderCache"));
        push_if_exists("DirectX", "DirectX Shader Cache (D3DSCache)", la.join("D3DSCache"));
    }
    push_if_exists(
        "NVIDIA",
        "NVIDIA Driver Downloader",
        PathBuf::from(r"C:\ProgramData\NVIDIA Corporation\Downloader"),
    );

    let title = if vendors.is_empty() {
        "GPU Shader & Driver Cache".to_owned()
    } else {
        format!("GPU Shader & Driver Cache ({})", vendors.join(", "))
    };
    let desc = if vendors.is_empty() {
        "Cache shader GPU (NVIDIA, AMD, Intel, DirectX) yang aman dibangun ulang otomatis."
            .to_owned()
    } else {
        format!(
            "Cache shader & sisa installer driver terdeteksi untuk {} (aman dibangun ulang otomatis).",
            vendors.join(", ")
        )
    };
    (title, desc, found)
}

/// Mendeteksi otomatis cache package manager developer yang benar-benar ada di disk.
fn discover_dev_cache_dirs(
    local_app: Option<&Path>,
    roaming_app: Option<&Path>,
    user_profile: Option<&Path>,
) -> Vec<(String, PathBuf)> {
    let mut candidates: Vec<(&str, PathBuf)> = Vec::new();
    if let Some(la) = local_app {
        candidates.push(("npm Cache (Local)", la.join("npm-cache")));
        candidates.push(("pnpm Cache", la.join("pnpm-cache")));
        candidates.push(("pip Cache", la.join(r"pip\Cache")));
        candidates.push(("Yarn Cache", la.join(r"Yarn\Cache")));
        candidates.push(("uv Cache", la.join(r"uv\cache")));
        candidates.push(("NuGet v3 Cache", la.join(r"NuGet\v3-cache")));
        candidates.push(("Go Build Cache", la.join("go-build")));
    }
    if let Some(ra) = roaming_app {
        candidates.push(("npm Cache (Roaming)", ra.join("npm-cache")));
    }
    if let Some(up) = user_profile {
        candidates.push(("Bun Package Cache", up.join(r".bun\install\cache")));
        candidates.push(("Gradle Caches", up.join(r".gradle\caches")));
    }

    candidates
        .into_iter()
        .filter(|(_, p)| p.is_dir() && !is_reparse_point(p))
        .map(|(label, p)| (label.to_owned(), p))
        .collect()
}

pub fn build_custom_targets(cfg: &RapiDiskConfig) -> Vec<CleanTarget> {
    cfg.custom_targets
        .iter()
        .map(|entry| {
            let p = PathBuf::from(&entry.path);
            let (paths, locations) =
                build_labeled_locations(vec![(entry.name.clone(), p)], false);
            CleanTarget {
                id: entry.id.clone(),
                name: entry.name.clone(),
                description: "Folder target kustom yang ditambahkan pengguna.".to_owned(),
                category: CleanerCategory::Custom,
                kind: TargetKind::Directories {
                    allowed_extensions: None,
                },
                paths,
                locations,
                requires_admin: false,
                watched_processes: Vec::new(),
                running_processes: Vec::new(),
                selected: false,
                scanned: false,
                size_bytes: 0,
                file_count: 0,
                skipped_reparse: 0,
            }
        })
        .collect()
}

/// Grup 1 — Aman (*Safe Quick Clean* — deteksi dinamis lintas PC; hanya yang > 0 B otomatis dicentang).
pub fn build_safe_targets() -> Vec<CleanTarget> {
    let local_app = std::env::var_os("LOCALAPPDATA").map(PathBuf::from);
    let roaming_app = std::env::var_os("APPDATA").map(PathBuf::from);
    let user_profile = std::env::var_os("USERPROFILE").map(PathBuf::from);
    let user_temp = std::env::var_os("TEMP")
        .or_else(|| std::env::var_os("TMP"))
        .map(PathBuf::from);

    let mut temp_labeled = Vec::new();
    if let Some(t) = user_temp {
        temp_labeled.push(("User Temp (%TEMP%)".to_owned(), t));
    }
    temp_labeled.push(("Windows Temp".to_owned(), PathBuf::from(r"C:\Windows\Temp")));
    let (temp_paths, temp_locs) = build_labeled_locations(temp_labeled, true);

    let mut crash_labeled = Vec::new();
    if let Some(ref la) = local_app {
        crash_labeled.push(("Windows CrashDumps".to_owned(), la.join("CrashDumps")));
    }
    let (crash_paths, crash_locs) = build_labeled_locations(crash_labeled, true);

    let updater_labeled = local_app
        .as_deref()
        .map(discover_app_updater_dirs)
        .unwrap_or_default();
    let updater_desc = if updater_labeled.is_empty() {
        "Sisa paket installer pembaruan otomatis aplikasi (*-updater & SquirrelTemp).".to_owned()
    } else {
        let preview_names: Vec<&str> = updater_labeled
            .iter()
            .take(4)
            .map(|(lbl, _)| lbl.as_str())
            .collect();
        let extra = if updater_labeled.len() > 4 {
            format!(" +{} lainnya", updater_labeled.len() - 4)
        } else {
            String::new()
        };
        format!(
            "Sisa paket pembaruan terdeteksi: {}{extra}.",
            preview_names.join(", ")
        )
    };
    let (updater_paths, updater_locs) = build_labeled_locations(updater_labeled, true);

    let (gpu_title, gpu_desc, gpu_labeled) = discover_gpu_cache_dirs(local_app.as_deref());
    let (gpu_paths, gpu_locs) = build_labeled_locations(gpu_labeled, true);

    let dev_labeled = discover_dev_cache_dirs(
        local_app.as_deref(),
        roaming_app.as_deref(),
        user_profile.as_deref(),
    );
    let dev_desc = if dev_labeled.is_empty() {
        "Cache unduhan package manager developer (npm, pnpm, pip, yarn, uv, NuGet, Go, Bun, Gradle)."
            .to_owned()
    } else {
        let names: Vec<&str> = dev_labeled
            .iter()
            .take(5)
            .map(|(l, _)| l.as_str())
            .collect();
        format!(
            "Cache package manager terdeteksi: {} (aman dibangun ulang).",
            names.join(", ")
        )
    };
    let (dev_paths, dev_locs) = build_labeled_locations(dev_labeled, true);

    let (adobe_tmp_paths, adobe_tmp_locs) = build_labeled_locations(
        vec![("Adobe Installer Temp".to_owned(), PathBuf::from(r"C:\adobeTemp"))],
        true,
    );

    vec![
        CleanTarget {
            id: "temp_files".to_owned(),
            name: "Temporary Files (User & Windows)".to_owned(),
            description: "File sementara aplikasi pengguna (%TEMP%) dan sistem (C:\\Windows\\Temp)."
                .to_owned(),
            category: CleanerCategory::Safe,
            kind: TargetKind::Directories {
                allowed_extensions: None,
            },
            paths: temp_paths,
            locations: temp_locs,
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
            id: "gpu_shader_cache".to_owned(),
            name: gpu_title,
            description: gpu_desc,
            category: CleanerCategory::Safe,
            kind: TargetKind::Directories {
                allowed_extensions: None,
            },
            paths: gpu_paths,
            locations: gpu_locs,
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
            description: updater_desc,
            category: CleanerCategory::Safe,
            kind: TargetKind::Directories {
                allowed_extensions: None,
            },
            paths: updater_paths,
            locations: updater_locs,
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
            description: dev_desc,
            category: CleanerCategory::Safe,
            kind: TargetKind::Directories {
                allowed_extensions: None,
            },
            paths: dev_paths,
            locations: dev_locs,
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
            paths: crash_paths,
            locations: crash_locs,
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
            id: "adobe_temp".to_owned(),
            name: "Adobe Installer Temp".to_owned(),
            description: "Sisa ekstraksi installer Adobe (ETR*.tmp & berkas sementara).".to_owned(),
            category: CleanerCategory::Safe,
            kind: TargetKind::Directories {
                allowed_extensions: None,
            },
            paths: adobe_tmp_paths,
            locations: adobe_tmp_locs,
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

/// Menemukan folder cache berlabel ramah pada profil browser Chromium.
fn discover_browser_cache_labeled(user_data_dir: &Path) -> Vec<(String, PathBuf)> {
    discover_browser_cache_paths(user_data_dir)
        .into_iter()
        .map(|p| {
            let rel = p
                .strip_prefix(user_data_dir)
                .map(|r| r.display().to_string().replace('\\', " · "))
                .unwrap_or_else(|_| {
                    p.file_name()
                        .map(|n| n.to_string_lossy().into_owned())
                        .unwrap_or_else(|| p.display().to_string())
                });
            (rel, p)
        })
        .collect()
}

/// Menemukan folder `cache2` pada seluruh profil Mozilla Firefox (tidak menyentuh cookies/bookmarks/logins).
fn discover_firefox_cache_labeled(local_app: &Path) -> Vec<(String, PathBuf)> {
    let profiles_root = local_app.join(r"Mozilla\Firefox\Profiles");
    let mut found = Vec::new();
    if !profiles_root.is_dir() || is_reparse_point(&profiles_root) {
        return found;
    }
    if let Ok(entries) = fs::read_dir(&profiles_root) {
        for entry in entries.flatten() {
            let prof = entry.path();
            if !prof.is_dir() || is_reparse_point(&prof) {
                continue;
            }
            let cache2 = prof.join("cache2");
            if cache2.is_dir() && !is_reparse_point(&cache2) {
                let pname = entry.file_name().to_string_lossy().into_owned();
                found.push((format!("{pname} · cache2"), cache2));
            }
        }
    }
    found
}

/// Grup 2 — Browser, Aplikasi Populer & Kreatif (*Perlu Konfirmasi* — deteksi dinamis lintas PC).
pub fn build_browser_creative_targets() -> Vec<CleanTarget> {
    let local_app = std::env::var_os("LOCALAPPDATA").map(PathBuf::from);
    let roaming_app = std::env::var_os("APPDATA").map(PathBuf::from);
    let mut targets = Vec::new();

    // 1. Adobe Media Cache
    let mut adobe_labeled = Vec::new();
    if let Some(ref ra) = roaming_app {
        let common = ra.join(r"Adobe\Common");
        for (lbl, sub) in [
            ("Media Cache", "Media Cache"),
            ("Media Cache Files", "Media Cache Files"),
            ("Peak Files", "Peak Files"),
            ("Team Projects Cache", "Team Projects Cache"),
        ] {
            let p = common.join(sub);
            if p.is_dir() && !is_reparse_point(&p) {
                adobe_labeled.push((lbl.to_owned(), p));
            }
        }
    }
    let (adobe_paths, adobe_locs) = build_labeled_locations(adobe_labeled, false);
    targets.push(CleanTarget {
        id: "adobe_media_cache".to_owned(),
        name: "Adobe Media Cache".to_owned(),
        description:
            "Cache media & peak files After Effects, Premiere Pro, dan Photoshop (akan dibuat ulang otomatis)."
                .to_owned(),
        category: CleanerCategory::BrowserCreative,
        kind: TargetKind::Directories {
            allowed_extensions: None,
        },
        paths: adobe_paths,
        locations: adobe_locs,
        requires_admin: false,
        watched_processes: vec!["AfterFX.exe", "Photoshop.exe", "Adobe Premiere Pro.exe"],
        running_processes: Vec::new(),
        selected: false,
        scanned: false,
        size_bytes: 0,
        file_count: 0,
        skipped_reparse: 0,
    });

    // 2. Browser Chromium (Chrome, Edge, Brave, Opera/GX, Vivaldi) & Firefox
    let chromium_specs: &[(&str, &str, &str, &[&str], bool)] = &[
        (
            "browser_chrome",
            "Google Chrome Cache (Multi-Profil)",
            r"Google\Chrome\User Data",
            &["chrome.exe"],
            true,
        ),
        (
            "browser_edge",
            "Microsoft Edge Cache (Multi-Profil)",
            r"Microsoft\Edge\User Data",
            &["msedge.exe"],
            true,
        ),
        (
            "browser_brave",
            "Brave Browser Cache (Multi-Profil)",
            r"BraveSoftware\Brave-Browser\User Data",
            &["brave.exe"],
            false,
        ),
        (
            "browser_vivaldi",
            "Vivaldi Browser Cache (Multi-Profil)",
            r"Vivaldi\User Data",
            &["vivaldi.exe"],
            false,
        ),
    ];

    for &(id, name, rel_user_data, procs, always_register) in chromium_specs {
        let labeled = local_app
            .as_ref()
            .map(|la| discover_browser_cache_labeled(&la.join(rel_user_data)))
            .unwrap_or_default();
        if always_register || !labeled.is_empty() {
            let (paths, locations) = build_labeled_locations(labeled, false);
            targets.push(CleanTarget {
                id: id.to_owned(),
                name: name.to_owned(),
                description:
                    "Khusus folder Cache, Code Cache & GPUCache seluruh profil — cookies, password & bookmark tetap aman."
                        .to_owned(),
                category: CleanerCategory::BrowserCreative,
                kind: TargetKind::Directories {
                    allowed_extensions: None,
                },
                paths,
                locations,
                requires_admin: false,
                watched_processes: procs.to_vec(),
                running_processes: Vec::new(),
                selected: false,
                scanned: false,
                size_bytes: 0,
                file_count: 0,
                skipped_reparse: 0,
            });
        }
    }

    // Opera & Opera GX (cache di %LOCALAPPDATA%\Opera Software\...)
    if let Some(ref la) = local_app {
        let mut opera_labeled = Vec::new();
        for (lbl, rel) in [
            ("Opera Stable · Cache", r"Opera Software\Opera Stable\Cache\Cache_Data"),
            ("Opera Stable · Cache", r"Opera Software\Opera Stable\Cache"),
            ("Opera GX · Cache", r"Opera Software\Opera GX Stable\Cache\Cache_Data"),
            ("Opera GX · Cache", r"Opera Software\Opera GX Stable\Cache"),
        ] {
            let p = la.join(rel);
            if p.is_dir() && !is_reparse_point(&p) {
                opera_labeled.push((lbl.to_owned(), p));
            }
        }
        if !opera_labeled.is_empty() {
            let (paths, locations) = build_labeled_locations(opera_labeled, false);
            targets.push(CleanTarget {
                id: "browser_opera".to_owned(),
                name: "Opera / Opera GX Cache".to_owned(),
                description:
                    "Khusus folder cache browser Opera — cookies, password & bookmark tetap aman."
                        .to_owned(),
                category: CleanerCategory::BrowserCreative,
                kind: TargetKind::Directories {
                    allowed_extensions: None,
                },
                paths,
                locations,
                requires_admin: false,
                watched_processes: vec!["opera.exe"],
                running_processes: Vec::new(),
                selected: false,
                scanned: false,
                size_bytes: 0,
                file_count: 0,
                skipped_reparse: 0,
            });
        }

        // Mozilla Firefox (khusus cache2)
        let ff_labeled = discover_firefox_cache_labeled(la);
        if !ff_labeled.is_empty() {
            let (paths, locations) = build_labeled_locations(ff_labeled, false);
            targets.push(CleanTarget {
                id: "browser_firefox".to_owned(),
                name: "Mozilla Firefox Cache (Multi-Profil)".to_owned(),
                description:
                    "Khusus folder cache2 seluruh profil Firefox — bookmark, cookies & password tetap aman."
                        .to_owned(),
                category: CleanerCategory::BrowserCreative,
                kind: TargetKind::Directories {
                    allowed_extensions: None,
                },
                paths,
                locations,
                requires_admin: false,
                watched_processes: vec!["firefox.exe"],
                running_processes: Vec::new(),
                selected: false,
                scanned: false,
                size_bytes: 0,
                file_count: 0,
                skipped_reparse: 0,
            });
        }
    }

    // 3. Cache Aplikasi Desktop Populer (muncul dinamis hanya jika foldernya ada di PC ini)
    let mut push_app_target = |id: &str,
                               name: &str,
                               desc: &str,
                               procs: &[&'static str],
                               candidates: Vec<(&str, PathBuf)>| {
        let existing: Vec<(String, PathBuf)> = candidates
            .into_iter()
            .filter(|(_, p)| p.is_dir() && !is_reparse_point(p))
            .map(|(l, p)| (l.to_owned(), p))
            .collect();
        if !existing.is_empty() {
            let (paths, locations) = build_labeled_locations(existing, false);
            targets.push(CleanTarget {
                id: id.to_owned(),
                name: name.to_owned(),
                description: desc.to_owned(),
                category: CleanerCategory::BrowserCreative,
                kind: TargetKind::Directories {
                    allowed_extensions: None,
                },
                paths,
                locations,
                requires_admin: false,
                watched_processes: procs.to_vec(),
                running_processes: Vec::new(),
                selected: false,
                scanned: false,
                size_bytes: 0,
                file_count: 0,
                skipped_reparse: 0,
            });
        }
    };

    if let Some(ref ra) = roaming_app {
        push_app_target(
            "app_discord_cache",
            "Discord Media & Web Cache",
            "Cache gambar/video sementara Discord (akun & chat tetap aman di server).",
            &["Discord.exe"],
            vec![
                ("Discord Cache", ra.join(r"discord\Cache\Cache_Data")),
                ("Discord Code Cache", ra.join(r"discord\Code Cache")),
                ("Discord GPUCache", ra.join(r"discord\GPUCache")),
            ],
        );
        push_app_target(
            "app_vscode_cache",
            "Visual Studio Code Cache",
            "Cache aset & bytecode sementara VS Code (ekstensi & pengaturan tetap aman).",
            &["Code.exe"],
            vec![
                ("VS Code Cache", ra.join(r"Code\Cache\Cache_Data")),
                ("VS Code CachedData", ra.join(r"Code\CachedData")),
                ("VS Code Code Cache", ra.join(r"Code\Code Cache")),
                ("VS Code GPUCache", ra.join(r"Code\GPUCache")),
            ],
        );
    }

    if let Some(ref la) = local_app {
        push_app_target(
            "app_spotify_cache",
            "Spotify Audio & Media Cache",
            "Cache pemutaran sementara Spotify (playlist & akun tetap aman).",
            &["Spotify.exe"],
            vec![("Spotify Storage Cache", la.join(r"Spotify\Storage"))],
        );
        push_app_target(
            "app_steam_cache",
            "Steam Browser Cache",
            "Cache tampilan toko/komunitas Steam (file game & save data tidak tersentuh).",
            &["steam.exe"],
            vec![("Steam htmlcache", la.join(r"Steam\htmlcache"))],
        );
        push_app_target(
            "app_capcut_cache",
            "CapCut Media Cache",
            "Cache sementara pratinjau/render CapCut (file proyek utama tidak tersentuh).",
            &["CapCut.exe"],
            vec![("CapCut User Data Cache", la.join(r"CapCut\User Data\Cache"))],
        );
    }

    // 4. Recycle Bin Windows
    targets.push(CleanTarget {
        id: "empty_recycle_bin".to_owned(),
        name: "Kosongkan Recycle Bin".to_owned(),
        description:
            "Mengosongkan seluruh berkas di Recycle Bin Windows (tidak dapat dibatalkan setelah dikosongkan)."
                .to_owned(),
        category: CleanerCategory::BrowserCreative,
        kind: TargetKind::RecycleBin,
        paths: Vec::new(),
        locations: Vec::new(),
        requires_admin: false,
        watched_processes: Vec::new(),
        running_processes: Vec::new(),
        selected: false,
        scanned: false,
        size_bytes: 0,
        file_count: 0,
        skipped_reparse: 0,
    });

    targets
}

/// Grup 3 — Sistem (*Memerlukan Mode Administrator*).
pub fn build_system_targets() -> Vec<CleanTarget> {
    let (deliv_paths, deliv_locs) = build_labeled_locations(
        vec![(
            "DeliveryOptimization Cache".to_owned(),
            PathBuf::from(
                r"C:\Windows\ServiceProfiles\NetworkService\AppData\Local\Microsoft\Windows\DeliveryOptimization\Cache",
            ),
        )],
        false,
    );
    let (panther_paths, panther_locs) = build_labeled_locations(
        vec![("Windows Panther Logs".to_owned(), PathBuf::from(r"C:\Windows\Panther"))],
        false,
    );
    let (wu_paths, wu_locs) = build_labeled_locations(
        vec![(
            "SoftwareDistribution Download".to_owned(),
            PathBuf::from(r"C:\Windows\SoftwareDistribution\Download"),
        )],
        false,
    );
    let (wer_paths, wer_locs) = build_labeled_locations(
        vec![
            (
                "WER ReportQueue".to_owned(),
                PathBuf::from(r"C:\ProgramData\Microsoft\Windows\WER\ReportQueue"),
            ),
            (
                "WER ReportArchive".to_owned(),
                PathBuf::from(r"C:\ProgramData\Microsoft\Windows\WER\ReportArchive"),
            ),
            (
                "WER Temp".to_owned(),
                PathBuf::from(r"C:\ProgramData\Microsoft\Windows\WER\Temp"),
            ),
        ],
        false,
    );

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
            paths: deliv_paths,
            locations: deliv_locs,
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
            paths: panther_paths,
            locations: panther_locs,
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
            paths: wu_paths,
            locations: wu_locs,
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
            paths: wer_paths,
            locations: wer_locs,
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

/// Mengambil ukuran & jumlah item Recycle Bin Windows untuk seluruh drive (`None`) atau drive tertentu.
#[cfg(windows)]
pub fn query_recycle_bin_for_root(root: Option<&Path>) -> (u64, u64) {
    use std::mem::size_of;
    use windows_sys::Win32::System::Com::{
        CoInitializeEx, CoUninitialize, COINIT_APARTMENTTHREADED,
    };
    use windows_sys::Win32::UI::Shell::{SHQueryRecycleBinW, SHQUERYRBINFO};

    let wide: Option<Vec<u16>> = root.map(|r| {
        r.to_string_lossy()
            .encode_utf16()
            .chain(std::iter::once(0))
            .collect()
    });
    let root_ptr = wide
        .as_ref()
        .map(|w| w.as_ptr())
        .unwrap_or(std::ptr::null());

    unsafe {
        let co_hr = CoInitializeEx(std::ptr::null(), COINIT_APARTMENTTHREADED as u32);
        let should_uninit = co_hr >= 0;

        let mut info = SHQUERYRBINFO {
            cbSize: size_of::<SHQUERYRBINFO>() as u32,
            i64Size: 0,
            i64NumItems: 0,
        };
        let hr = SHQueryRecycleBinW(root_ptr, &mut info);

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
pub fn query_recycle_bin_for_root(_root: Option<&Path>) -> (u64, u64) {
    (0, 0)
}

/// Mengambil ukuran & jumlah item Recycle Bin Windows secara real-time (`SHQueryRecycleBinW`).
pub fn query_recycle_bin() -> (u64, u64) {
    query_recycle_bin_for_root(None)
}

/// Mengambil SID pengguna Windows saat ini (mis. `"S-1-5-21-..."`) agar pengosongan paralel
/// hanya menyentuh `X:\$Recycle.Bin\<SID-pengguna>\` milik pengguna aktif.
#[cfg(windows)]
fn current_user_sid_string() -> Option<String> {
    use std::ffi::c_void;
    use windows_sys::Win32::Foundation::{CloseHandle, LocalFree, HANDLE};
    use windows_sys::Win32::Security::{
        GetTokenInformation, TokenUser, TOKEN_QUERY, TOKEN_USER,
    };
    use windows_sys::Win32::System::Threading::{GetCurrentProcess, OpenProcessToken};

    #[link(name = "advapi32")]
    extern "system" {
        fn ConvertSidToStringSidW(sid: *mut c_void, string_sid: *mut *mut u16) -> i32;
    }

    unsafe {
        let mut token: HANDLE = std::ptr::null_mut();
        if OpenProcessToken(GetCurrentProcess(), TOKEN_QUERY, &mut token) == 0 {
            return None;
        }

        let mut needed: u32 = 0;
        GetTokenInformation(token, TokenUser, std::ptr::null_mut(), 0, &mut needed);
        if needed == 0 {
            CloseHandle(token);
            return None;
        }

        let mut buf = vec![0u8; needed as usize];
        let ok = GetTokenInformation(
            token,
            TokenUser,
            buf.as_mut_ptr().cast::<c_void>(),
            needed,
            &mut needed,
        );
        CloseHandle(token);
        if ok == 0 {
            return None;
        }

        let token_user = &*(buf.as_ptr() as *const TOKEN_USER);
        let mut wide_ptr: *mut u16 = std::ptr::null_mut();
        if ConvertSidToStringSidW(token_user.User.Sid, &mut wide_ptr) == 0 || wide_ptr.is_null() {
            return None;
        }

        let mut len = 0usize;
        while *wide_ptr.add(len) != 0 {
            len += 1;
        }
        let slice = std::slice::from_raw_parts(wide_ptr, len);
        let sid_str = String::from_utf16_lossy(slice);
        LocalFree(wide_ptr.cast::<c_void>());
        if sid_str.starts_with("S-1-") {
            Some(sid_str)
        } else {
            None
        }
    }
}

/// Menghapus file dengan melepas atribut `READONLY` secara otomatis bila gagal pertama kali.
fn remove_file_clearing_readonly(path: &Path) -> bool {
    if fs::remove_file(path).is_ok() {
        return true;
    }
    #[cfg(windows)]
    {
        use std::os::windows::ffi::OsStrExt;
        use windows_sys::Win32::Storage::FileSystem::{SetFileAttributesW, FILE_ATTRIBUTE_NORMAL};
        let wide: Vec<u16> = path
            .as_os_str()
            .encode_wide()
            .chain(std::iter::once(0))
            .collect();
        unsafe {
            SetFileAttributesW(wide.as_ptr(), FILE_ATTRIBUTE_NORMAL);
        }
    }
    fs::remove_file(path).is_ok()
}

/// Menghapus folder kosong (atau junction tanpa menelusuri isinya) dengan melepas atribut `READONLY`.
fn remove_dir_clearing_readonly(path: &Path) -> bool {
    if fs::remove_dir(path).is_ok() {
        return true;
    }
    #[cfg(windows)]
    {
        use std::os::windows::ffi::OsStrExt;
        use windows_sys::Win32::Storage::FileSystem::{SetFileAttributesW, FILE_ATTRIBUTE_NORMAL};
        let wide: Vec<u16> = path
            .as_os_str()
            .encode_wide()
            .chain(std::iter::once(0))
            .collect();
        unsafe {
            SetFileAttributesW(wide.as_ptr(), FILE_ATTRIBUTE_NORMAL);
        }
    }
    fs::remove_dir(path).is_ok()
}

/// Menghapus seluruh isi folder Recycle Bin pengguna (`$Recycle.Bin\<SID>`) secara paralel
/// multi-thread (hingga 8 core), menjaga `desktop.ini`, tidak pernah mengikuti junction/symlink,
/// dan melaporkan progres per-file serta mendukung pembatalan aman.
fn empty_recycle_bin_dir_parallel(
    user_bin_dir: &Path,
    rb_progress: Option<&RecycleBinProgress>,
    cleaner_progress: Option<&CleanerProgress>,
) -> (u64, u64, bool) {
    let is_cancelled = || {
        rb_progress.map(|p| p.is_cancelled()).unwrap_or(false)
            || cleaner_progress.map(|p| p.is_cancelled()).unwrap_or(false)
    };

    if !user_bin_dir.is_dir() || is_reparse_point(user_bin_dir) {
        return (0, 0, false);
    }

    let Ok(top_entries) = fs::read_dir(user_bin_dir) else {
        return (0, 0, false);
    };

    let mut files: Vec<(PathBuf, u64)> = Vec::new();
    let mut dirs_to_remove: Vec<PathBuf> = Vec::new();
    let mut stack: Vec<PathBuf> = Vec::new();

    for entry in top_entries.flatten() {
        let name_lower = entry.file_name().to_string_lossy().to_ascii_lowercase();
        if name_lower == "desktop.ini" {
            continue;
        }
        stack.push(entry.path());
    }

    let mut steps: u32 = 0;
    while let Some(cur) = stack.pop() {
        steps = steps.wrapping_add(1);
        if steps & 63 == 0 && is_cancelled() {
            return (0, 0, true);
        }
        let Ok(meta) = fs::symlink_metadata(&cur) else {
            continue;
        };
        // Jangan pernah mengikuti junction/symlink; hapus hanya pointer-nya sendiri
        if is_reparse_point(&cur) || meta.file_type().is_symlink() {
            if meta.is_dir() {
                dirs_to_remove.push(cur);
            } else {
                files.push((cur, 0));
            }
            continue;
        }
        if meta.is_dir() {
            dirs_to_remove.push(cur.clone());
            if let Ok(subs) = fs::read_dir(&cur) {
                for sub in subs.flatten() {
                    stack.push(sub.path());
                }
            }
        } else {
            files.push((cur, meta.len()));
        }
    }

    let total_files_found = files.len() as u64;
    let total_bytes_found: u64 = files.iter().map(|(_, s)| *s).sum();
    if let Some(p) = rb_progress {
        p.ensure_totals_at_least(total_files_found, total_bytes_found);
    }
    if let Some(cp) = cleaner_progress {
        cp.ensure_files_total_at_least(total_files_found);
        cp.ensure_bytes_total_at_least(total_bytes_found);
    }

    let deleted_files = AtomicU64::new(0);
    let deleted_bytes = AtomicU64::new(0);
    let was_cancelled = AtomicBool::new(false);

    if !files.is_empty() {
        let workers = std::thread::available_parallelism()
            .map(|n| n.get())
            .unwrap_or(4)
            .clamp(2, 8)
            .min(files.len());
        let cursor = AtomicUsize::new(0);
        let chunk_sz = 16usize;

        std::thread::scope(|s| {
            for _ in 0..workers {
                s.spawn(|| loop {
                    if is_cancelled() {
                        was_cancelled.store(true, Ordering::Relaxed);
                        break;
                    }
                    let start = cursor.fetch_add(chunk_sz, Ordering::Relaxed);
                    if start >= files.len() {
                        break;
                    }
                    let end = (start + chunk_sz).min(files.len());
                    let mut local_f = 0u64;
                    let mut local_b = 0u64;
                    for (path, sz) in &files[start..end] {
                        if remove_file_clearing_readonly(path) {
                            local_f += 1;
                            local_b = local_b.saturating_add(*sz);
                        }
                    }
                    if local_f > 0 {
                        deleted_files.fetch_add(local_f, Ordering::Relaxed);
                        deleted_bytes.fetch_add(local_b, Ordering::Relaxed);
                        if let Some(p) = rb_progress {
                            p.add_cleared(local_f, local_b);
                        }
                        if let Some(cp) = cleaner_progress {
                            cp.add_processed(local_f, local_b);
                        }
                    }
                });
            }
        });
    }

    let cancelled_now = was_cancelled.load(Ordering::Relaxed) || is_cancelled();
    if !cancelled_now && !dirs_to_remove.is_empty() {
        dirs_to_remove.sort_by(|a, b| b.components().count().cmp(&a.components().count()));
        for dir in &dirs_to_remove {
            if is_cancelled() {
                return (
                    deleted_files.load(Ordering::Relaxed),
                    deleted_bytes.load(Ordering::Relaxed),
                    true,
                );
            }
            let _ = remove_dir_clearing_readonly(dir);
        }
    }

    (
        deleted_files.load(Ordering::Relaxed),
        deleted_bytes.load(Ordering::Relaxed),
        cancelled_now,
    )
}

/// Mengosongkan Recycle Bin Windows secara ultra-cepat (penghapusan paralel multi-thread langsung
/// pada `X:\$Recycle.Bin\<SID>\` per drive, diakhiri sinkronisasi ikon Shell `SHEmptyRecycleBinW`).
/// Mengembalikan `Ok(cancelled)` atau `Err(pesan)`.
#[cfg(windows)]
pub fn empty_recycle_bin_with_progress(
    rb_progress: Option<&RecycleBinProgress>,
    cleaner_progress: Option<&CleanerProgress>,
) -> Result<bool, String> {
    use crate::core::drives::list_drives;
    use windows_sys::Win32::System::Com::{
        CoInitializeEx, CoUninitialize, COINIT_APARTMENTTHREADED,
    };
    use windows_sys::Win32::UI::Shell::{
        SHEmptyRecycleBinW, SHERB_NOCONFIRMATION, SHERB_NOPROGRESSUI, SHERB_NOSOUND,
    };

    let is_cancelled = || {
        rb_progress.map(|p| p.is_cancelled()).unwrap_or(false)
            || cleaner_progress.map(|p| p.is_cancelled()).unwrap_or(false)
    };

    let flags = SHERB_NOCONFIRMATION | SHERB_NOPROGRESSUI | SHERB_NOSOUND;
    let (start_size, start_items) = query_recycle_bin();

    let drives = list_drives();
    let user_sid = current_user_sid_string();
    let mut non_empty_drives: Vec<(String, PathBuf)> = Vec::new();
    for drv in &drives {
        let (sz, cnt) = query_recycle_bin_for_root(Some(&drv.root_path));
        if sz > 0 || cnt > 0 {
            non_empty_drives.push((drv.letter.clone(), drv.root_path.clone()));
        }
    }

    if let Some(p) = rb_progress {
        p.set_drives_total(non_empty_drives.len().max(1));
        p.update_remaining(start_size, start_items);
    }

    let mut cancelled = false;

    // Fase 1: Penghapusan paralel super cepat pada X:\$Recycle.Bin\<SID-pengguna>\ untuk tiap drive berisi
    if let Some(ref sid) = user_sid {
        let targets: Vec<(String, PathBuf)> = if non_empty_drives.is_empty() {
            drives
                .iter()
                .map(|d| (d.letter.clone(), d.root_path.clone()))
                .collect()
        } else {
            non_empty_drives.clone()
        };

        for (letter, root_path) in &targets {
            if is_cancelled() {
                cancelled = true;
                break;
            }
            let user_bin = root_path.join("$Recycle.Bin").join(sid);
            if !user_bin.is_dir() {
                continue;
            }
            if let Some(p) = rb_progress {
                p.set_active_drive(format!("Drive {letter}"));
            }
            if let Some(cp) = cleaner_progress {
                cp.set_current_target(format!("Recycle Bin ({letter})"));
            }

            let (_df, _db, did_cancel) =
                empty_recycle_bin_dir_parallel(&user_bin, rb_progress, cleaner_progress);
            let (cur_sz, cur_cnt) = query_recycle_bin();
            if let Some(p) = rb_progress {
                p.update_remaining(cur_sz, cur_cnt);
                if !did_cancel {
                    p.inc_drives_done();
                }
            }
            if did_cancel {
                cancelled = true;
                break;
            }
        }
    }

    if cancelled {
        let (final_size, final_count) = query_recycle_bin();
        if let Some(p) = rb_progress {
            p.update_remaining(final_size, final_count);
        }
        return Ok(true);
    }

    // Fase 2: Sinkronisasi akhir via SHEmptyRecycleBinW (sangat cepat karena isi sudah terhapus paralel,
    // sekaligus menyapu sisa izin/drive khusus & menyegarkan ikon Recycle Bin di Desktop/Explorer).
    let mut last_hr: i32;
    unsafe {
        let co_hr = CoInitializeEx(std::ptr::null(), COINIT_APARTMENTTHREADED as u32);
        let should_uninit = co_hr >= 0;

        last_hr = SHEmptyRecycleBinW(std::ptr::null_mut(), std::ptr::null(), flags);
        let (rem_sz, rem_cnt) = query_recycle_bin();
        if rem_sz > 0 || rem_cnt > 0 {
            for (letter, root_path) in &non_empty_drives {
                if is_cancelled() {
                    cancelled = true;
                    break;
                }
                if let Some(p) = rb_progress {
                    p.set_active_drive(format!("Sinkronisasi {letter}"));
                }
                let root_wide: Vec<u16> = root_path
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
    }

    let (final_size, final_count) = query_recycle_bin();
    if let Some(p) = rb_progress {
        p.update_remaining(final_size, final_count);
    }

    if cancelled {
        Ok(true)
    } else if final_size == 0 && final_count == 0 {
        Ok(false)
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

#[cfg(not(windows))]
pub fn empty_recycle_bin_with_progress(
    _rb_progress: Option<&RecycleBinProgress>,
    _cleaner_progress: Option<&CleanerProgress>,
) -> Result<bool, String> {
    Err("Kosongkan Recycle Bin hanya didukung pada Windows.".to_owned())
}

/// Memindai semua target dengan pelaporan progres live dan dukungan pembatalan aman.
/// Mengembalikan `(hasil_scan, dibatalkan)`.
pub fn scan_targets_with_progress(
    targets: &[CleanTarget],
    whitelist: &[PathBuf],
    progress: Option<&CleanerProgress>,
) -> (Vec<TargetScanOutcome>, bool) {
    if let Some(p) = progress {
        p.set_targets_total(targets.len());
    }
    let running = list_running_processes();
    let mut outcomes = Vec::with_capacity(targets.len());
    let mut cancelled = false;

    for target in targets {
        if progress.map(|p| p.is_cancelled()).unwrap_or(false) {
            cancelled = true;
            break;
        }
        if let Some(p) = progress {
            p.set_current_target(&target.name);
        }
        let outcome = scan_single_target_inner(target, whitelist, &running, progress);
        if progress.map(|p| p.is_cancelled()).unwrap_or(false) {
            cancelled = true;
            break;
        }
        outcomes.push(outcome);
        if let Some(p) = progress {
            p.inc_targets_done();
        }
    }

    (outcomes, cancelled)
}

#[cfg(test)]
pub fn scan_single_target(
    target: &CleanTarget,
    whitelist: &[PathBuf],
    running_procs: &HashSet<String>,
) -> TargetScanOutcome {
    scan_single_target_inner(target, whitelist, running_procs, None)
}

fn scan_single_target_inner(
    target: &CleanTarget,
    whitelist: &[PathBuf],
    running_procs: &HashSet<String>,
    progress: Option<&CleanerProgress>,
) -> TargetScanOutcome {
    let running_matches = find_running_matches(running_procs, &target.watched_processes);

    if matches!(target.kind, TargetKind::RecycleBin) {
        let (size_bytes, file_count) = query_recycle_bin();
        if let Some(p) = progress {
            p.add_processed(file_count, size_bytes);
        }
        return TargetScanOutcome {
            id: target.id.clone(),
            size_bytes,
            file_count,
            skipped_reparse: 0,
            running_processes: running_matches,
            locations: Vec::new(),
        };
    }

    let allowed_exts = match target.kind {
        TargetKind::Directories { allowed_extensions } => allowed_extensions,
        TargetKind::RecycleBin => None,
    };

    let candidate_locations: Vec<(String, PathBuf, bool)> = if !target.locations.is_empty() {
        target
            .locations
            .iter()
            .map(|l| (l.label.clone(), l.path.clone(), l.selected))
            .collect()
    } else {
        target
            .paths
            .iter()
            .map(|p| {
                let lbl = p
                    .file_name()
                    .map(|n| n.to_string_lossy().into_owned())
                    .filter(|s| !s.is_empty())
                    .unwrap_or_else(|| p.display().to_string());
                (lbl, p.clone(), target.selected)
            })
            .collect()
    };

    let mut total_size: u64 = 0;
    let mut total_files: u64 = 0;
    let mut total_reparse: u64 = 0;
    let mut scanned_locations: Vec<DiscoveredLocation> = Vec::new();
    let mut steps_since_check: u32 = 0;

    for (label, root, prev_selected) in candidate_locations {
        if progress.map(|p| p.is_cancelled()).unwrap_or(false) {
            break;
        }
        if !root.exists() {
            continue;
        }
        if is_reparse_point(&root) {
            total_reparse += 1;
            continue;
        }
        let Ok(entries) = fs::read_dir(&root) else {
            continue;
        };

        let mut loc_size: u64 = 0;
        let mut loc_files: u64 = 0;
        let mut loc_reparse: u64 = 0;

        let mut stack: Vec<PathBuf> = Vec::new();
        for entry in entries.flatten() {
            let path = entry.path();
            match check_delete_safety(&path, whitelist) {
                SafetyDecision::Allowed => stack.push(path),
                SafetyDecision::SkippedReparsePoint => loc_reparse += 1,
                SafetyDecision::DeniedProtected(_) | SafetyDecision::DeniedWhitelist(_) => {}
            }
        }

        while let Some(current) = stack.pop() {
            steps_since_check = steps_since_check.wrapping_add(1);
            if steps_since_check & 63 == 0 && progress.map(|p| p.is_cancelled()).unwrap_or(false) {
                break;
            }
            if is_reparse_point(&current) {
                loc_reparse += 1;
                continue;
            }
            let Ok(meta) = fs::symlink_metadata(&current) else {
                continue;
            };
            if meta.file_type().is_symlink() {
                loc_reparse += 1;
                continue;
            }
            if meta.is_dir() {
                if let Ok(sub_entries) = fs::read_dir(&current) {
                    for sub in sub_entries.flatten() {
                        let sub_path = sub.path();
                        match check_delete_safety(&sub_path, whitelist) {
                            SafetyDecision::Allowed => stack.push(sub_path),
                            SafetyDecision::SkippedReparsePoint => loc_reparse += 1,
                            SafetyDecision::DeniedProtected(_)
                            | SafetyDecision::DeniedWhitelist(_) => {}
                        }
                    }
                }
            } else if meta.is_file() && matches_allowed_extension(&current, allowed_exts) {
                let sz = file_size_on_disk(&current, meta.len());
                loc_files += 1;
                loc_size = loc_size.saturating_add(sz);
                if let Some(p) = progress {
                    p.add_processed(1, sz);
                }
            }
        }

        total_size = total_size.saturating_add(loc_size);
        total_files = total_files.saturating_add(loc_files);
        total_reparse = total_reparse.saturating_add(loc_reparse);

        let has_content = loc_size > 0 || loc_files > 0;
        scanned_locations.push(DiscoveredLocation {
            label,
            path: root,
            size_bytes: loc_size,
            file_count: loc_files,
            selected: prev_selected && has_content,
        });
    }

    scanned_locations.sort_by(|a, b| {
        b.size_bytes
            .cmp(&a.size_bytes)
            .then_with(|| b.file_count.cmp(&a.file_count))
            .then_with(|| a.label.to_ascii_lowercase().cmp(&b.label.to_ascii_lowercase()))
    });

    TargetScanOutcome {
        id: target.id.clone(),
        size_bytes: total_size,
        file_count: total_files,
        skipped_reparse: total_reparse,
        running_processes: running_matches,
        locations: scanned_locations,
    }
}

/// Menjalankan simulasi (Dry-Run), Recycle Bin, atau Hapus Permanen untuk target terpilih.
/// Menerapkan guardrail `safety` pada setiap item, menegakkan batas Admin, & *graceful skip* file terkunci.
#[cfg(test)]
pub fn execute_clean(
    targets: &[CleanTarget],
    mode: CleanMode,
    whitelist: &[PathBuf],
    is_admin: bool,
) -> CleanReport {
    execute_clean_with_progress(targets, mode, whitelist, is_admin, None)
}

/// Unit pemindahan ke Recycle Bin: bisa berupa 1 subfolder utuh (O(1) NTFS rename)
/// atau 1 berkas individual.
#[derive(Debug, Clone)]
struct RecycleUnit {
    path: PathBuf,
    file_count: u64,
    total_bytes: u64,
    is_dir: bool,
}

/// Merencanakan daftar `RecycleUnit` yang optimal untuk satu folder `root` target:
/// - Subfolder tingkat atas yang 100% bersih (bebas whitelist/proteksi/reparse/file terkunci/path panjang)
///   digabung menjadi 1 unit folder utuh agar `SHFileOperationW` cukup melakukan 1 rename NTFS (~5 ms).
/// - Subfolder yang berisi item terkunci atau dilindungi otomatis dipecah ke level berkas individual.
fn plan_recycle_units_for_root(
    root: &Path,
    allowed_exts: Option<&[&str]>,
    whitelist: &[PathBuf],
    progress: Option<&CleanerProgress>,
    report: &mut CleanReport,
    discovered_files: &mut u64,
    discovered_bytes: &mut u64,
) -> (Vec<RecycleUnit>, Vec<PathBuf>, bool) {
    let mut units: Vec<RecycleUnit> = Vec::new();
    let mut dirs_to_prune: Vec<PathBuf> = Vec::new();

    let Ok(top_entries) = fs::read_dir(root) else {
        return (units, dirs_to_prune, false);
    };

    for entry in top_entries.flatten() {
        if progress.map(|p| p.is_cancelled()).unwrap_or(false) {
            return (units, dirs_to_prune, true);
        }
        let top_path = entry.path();
        match check_delete_safety(&top_path, whitelist) {
            SafetyDecision::Allowed => {}
            SafetyDecision::SkippedReparsePoint => {
                report.skipped_reparse += 1;
                continue;
            }
            SafetyDecision::DeniedProtected(_) | SafetyDecision::DeniedWhitelist(_) => {
                report.skipped_protected += 1;
                continue;
            }
        }
        if is_reparse_point(&top_path) {
            report.skipped_reparse += 1;
            continue;
        }
        let Ok(meta) = fs::symlink_metadata(&top_path) else {
            continue;
        };
        if meta.file_type().is_symlink() {
            report.skipped_reparse += 1;
            continue;
        }

        if meta.is_file() {
            if !matches_allowed_extension(&top_path, allowed_exts) {
                continue;
            }
            let sz = file_size_on_disk(&top_path, meta.len());
            *discovered_files = discovered_files.saturating_add(1);
            *discovered_bytes = discovered_bytes.saturating_add(sz);
            if is_file_locked(&top_path) {
                report.record_locked(&top_path);
                if let Some(p) = progress {
                    p.add_skipped_locked(1);
                }
            } else {
                units.push(RecycleUnit {
                    path: top_path,
                    file_count: 1,
                    total_bytes: sz,
                    is_dir: false,
                });
            }
            continue;
        }

        if !meta.is_dir() {
            continue;
        }

        // Telusuri seluruh sub-pohon dari subfolder tingkat atas ini untuk menilai apakah
        // aman dipindahkan utuh sebagai 1 folder ke Recycle Bin.
        let mut can_move_whole_dir =
            allowed_exts.is_none() && top_path.as_os_str().len() < 245;
        let mut sub_unlocked_files: Vec<(PathBuf, u64)> = Vec::new();
        let mut sub_dirs: Vec<PathBuf> = vec![top_path.clone()];
        let mut walk_stack: Vec<PathBuf> = Vec::new();

        if let Ok(subs) = fs::read_dir(&top_path) {
            for sub in subs.flatten() {
                walk_stack.push(sub.path());
            }
        }

        let mut walk_steps: u32 = 0;
        while let Some(cur) = walk_stack.pop() {
            walk_steps = walk_steps.wrapping_add(1);
            if walk_steps & 63 == 0 && progress.map(|p| p.is_cancelled()).unwrap_or(false) {
                return (units, dirs_to_prune, true);
            }
            match check_delete_safety(&cur, whitelist) {
                SafetyDecision::Allowed => {}
                SafetyDecision::SkippedReparsePoint => {
                    report.skipped_reparse += 1;
                    can_move_whole_dir = false;
                    continue;
                }
                SafetyDecision::DeniedProtected(_) | SafetyDecision::DeniedWhitelist(_) => {
                    report.skipped_protected += 1;
                    can_move_whole_dir = false;
                    continue;
                }
            }
            if is_reparse_point(&cur) {
                report.skipped_reparse += 1;
                can_move_whole_dir = false;
                continue;
            }
            let Ok(cmeta) = fs::symlink_metadata(&cur) else {
                can_move_whole_dir = false;
                continue;
            };
            if cmeta.file_type().is_symlink() {
                report.skipped_reparse += 1;
                can_move_whole_dir = false;
                continue;
            }
            if cur.as_os_str().len() >= 245 {
                can_move_whole_dir = false;
            }

            if cmeta.is_dir() {
                sub_dirs.push(cur.clone());
                if let Ok(children) = fs::read_dir(&cur) {
                    for ch in children.flatten() {
                        walk_stack.push(ch.path());
                    }
                }
            } else if cmeta.is_file() {
                if !matches_allowed_extension(&cur, allowed_exts) {
                    can_move_whole_dir = false;
                    continue;
                }
                let sz = file_size_on_disk(&cur, cmeta.len());
                *discovered_files = discovered_files.saturating_add(1);
                *discovered_bytes = discovered_bytes.saturating_add(sz);
                if is_file_locked(&cur) {
                    report.record_locked(&cur);
                    if let Some(p) = progress {
                        p.add_skipped_locked(1);
                    }
                    can_move_whole_dir = false;
                } else {
                    sub_unlocked_files.push((cur, sz));
                }
            }
        }

        if can_move_whole_dir && sub_unlocked_files.len() >= 2 {
            let total_b: u64 = sub_unlocked_files.iter().map(|(_, s)| *s).sum();
            units.push(RecycleUnit {
                path: top_path,
                file_count: sub_unlocked_files.len() as u64,
                total_bytes: total_b,
                is_dir: true,
            });
        } else {
            for (fp, sz) in sub_unlocked_files {
                units.push(RecycleUnit {
                    path: fp,
                    file_count: 1,
                    total_bytes: sz,
                    is_dir: false,
                });
            }
            if allowed_exts.is_none() {
                dirs_to_prune.extend(sub_dirs);
            }
        }
    }

    (units, dirs_to_prune, false)
}

/// Mengirim batch `RecycleUnit` ke Recycle Bin Windows dengan *binary-split fallback*
/// agar 1 file terkunci tidak memaksa panggilan Shell 1-per-1 untuk seluruh batch.
fn send_recycle_slice_binary_split(
    slice: &[RecycleUnit],
    whitelist: &[PathBuf],
    progress: Option<&CleanerProgress>,
    report: &mut CleanReport,
) -> bool {
    if slice.is_empty() {
        return false;
    }
    if progress.map(|p| p.is_cancelled()).unwrap_or(false) {
        return true;
    }

    let paths: Vec<&Path> = slice.iter().map(|u| u.path.as_path()).collect();
    if send_paths_to_recycle_bin(&paths).is_ok() {
        let total_f: u64 = slice.iter().map(|u| u.file_count).sum();
        let total_b: u64 = slice.iter().map(|u| u.total_bytes).sum();
        report.files_processed = report.files_processed.saturating_add(total_f);
        report.reclaimed_bytes = report.reclaimed_bytes.saturating_add(total_b);
        if let Some(p) = progress {
            p.add_processed(total_f, total_b);
        }
        return false;
    }

    if slice.len() == 1 {
        let unit = &slice[0];
        if unit.is_dir {
            // Jika subfolder utuh mendadak gagal (mis. ada file baru terkunci), pecah & pindahkan file yang bebas
            let mut dummy_f = 0u64;
            let mut dummy_b = 0u64;
            let (fallback_units, fallback_dirs, cancelled) = plan_recycle_units_for_root(
                &unit.path,
                None,
                whitelist,
                progress,
                report,
                &mut dummy_f,
                &mut dummy_b,
            );
            if cancelled {
                return true;
            }
            for chunk in fallback_units.chunks(128) {
                if send_recycle_slice_binary_split(chunk, whitelist, progress, report) {
                    return true;
                }
            }
            let mut dirs = fallback_dirs;
            dirs.push(unit.path.clone());
            dirs.sort_by(|a, b| b.components().count().cmp(&a.components().count()));
            for d in dirs {
                let _ = fs::remove_dir(&d);
            }
        } else {
            report.record_locked(&unit.path);
            if let Some(p) = progress {
                p.add_skipped_locked(1);
            }
        }
        return false;
    }

    let mid = slice.len() / 2;
    if send_recycle_slice_binary_split(&slice[..mid], whitelist, progress, report) {
        return true;
    }
    send_recycle_slice_binary_split(&slice[mid..], whitelist, progress, report)
}

/// Versi berprogres dari `execute_clean` dengan pelaporan live & dukungan pembatalan aman (*graceful cancel*).
pub fn execute_clean_with_progress(
    targets: &[CleanTarget],
    mode: CleanMode,
    whitelist: &[PathBuf],
    is_admin: bool,
    progress: Option<&CleanerProgress>,
) -> CleanReport {
    let selected: Vec<&CleanTarget> = targets
        .iter()
        .filter(|t| t.selected && !t.is_locked_for_user(is_admin))
        .collect();
    let mut report = CleanReport::new(mode, selected.len());

    let est_files: u64 = selected.iter().map(|t| t.selected_files()).sum();
    let est_bytes: u64 = selected.iter().map(|t| t.selected_bytes()).sum();
    if let Some(p) = progress {
        p.set_targets_total(selected.len());
        p.ensure_files_total_at_least(est_files);
        p.ensure_bytes_total_at_least(est_bytes);
    }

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

    let mut discovered_files_so_far: u64 = 0;
    let mut discovered_bytes_so_far: u64 = 0;

    'outer_targets: for target in regular_targets {
        if progress.map(|p| p.is_cancelled()).unwrap_or(false) {
            report.cancelled = true;
            break;
        }
        if let Some(p) = progress {
            p.set_current_target(&target.name);
        }

        let allowed_exts = match target.kind {
            TargetKind::Directories { allowed_extensions } => allowed_extensions,
            TargetKind::RecycleBin => None,
        };

        let active_roots: Vec<&PathBuf> = if !target.locations.is_empty() {
            target
                .locations
                .iter()
                .filter(|l| l.selected)
                .map(|l| &l.path)
                .collect()
        } else {
            target.paths.iter().collect()
        };

        for root in active_roots {
            if progress.map(|p| p.is_cancelled()).unwrap_or(false) {
                report.cancelled = true;
                break 'outer_targets;
            }
            if !root.exists() {
                continue;
            }
            if is_reparse_point(root) {
                report.skipped_reparse += 1;
                continue;
            }

            if mode == CleanMode::RecycleBin {
                let (units, mut dirs_to_prune, cancelled) = plan_recycle_units_for_root(
                    root,
                    allowed_exts,
                    whitelist,
                    progress,
                    &mut report,
                    &mut discovered_files_so_far,
                    &mut discovered_bytes_so_far,
                );
                if let Some(p) = progress {
                    p.ensure_files_total_at_least(discovered_files_so_far);
                    p.ensure_bytes_total_at_least(discovered_bytes_so_far);
                }
                if cancelled {
                    report.cancelled = true;
                    break 'outer_targets;
                }

                // Batch adaptif 128 unit (subfolder utuh + file lepas) + binary-split fallback
                for chunk in units.chunks(128) {
                    if send_recycle_slice_binary_split(chunk, whitelist, progress, &mut report) {
                        report.cancelled = true;
                        break 'outer_targets;
                    }
                }

                if allowed_exts.is_none() {
                    dirs_to_prune
                        .sort_by(|a, b| b.components().count().cmp(&a.components().count()));
                    for dir in dirs_to_prune {
                        let _ = fs::remove_dir(&dir);
                    }
                }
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

            let mut walk_steps: u32 = 0;
            while let Some(current) = walk_stack.pop() {
                walk_steps = walk_steps.wrapping_add(1);
                if walk_steps & 63 == 0 && progress.map(|p| p.is_cancelled()).unwrap_or(false) {
                    report.cancelled = true;
                    break 'outer_targets;
                }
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
                    discovered_files_so_far = discovered_files_so_far.saturating_add(1);
                    discovered_bytes_so_far = discovered_bytes_so_far.saturating_add(size);
                    files_to_clean.push((current, size));
                }
            }

            if let Some(p) = progress {
                p.ensure_files_total_at_least(discovered_files_so_far);
                p.ensure_bytes_total_at_least(discovered_bytes_so_far);
            }

            match mode {
                CleanMode::DryRun => {
                    for (file_path, size) in &files_to_clean {
                        if progress.map(|p| p.is_cancelled()).unwrap_or(false) {
                            report.cancelled = true;
                            break 'outer_targets;
                        }
                        if is_file_locked(file_path) {
                            report.record_locked(file_path);
                            if let Some(p) = progress {
                                p.add_skipped_locked(1);
                            }
                        } else {
                            report.files_processed += 1;
                            report.reclaimed_bytes = report.reclaimed_bytes.saturating_add(*size);
                            if let Some(p) = progress {
                                p.add_processed(1, *size);
                            }
                        }
                    }
                }
                CleanMode::RecycleBin => {
                    // Sudah ditangani oleh jalur teroptimasi `plan_recycle_units_for_root` di atas.
                }
                CleanMode::Permanent => {
                    for (file_path, size) in files_to_clean {
                        if progress.map(|p| p.is_cancelled()).unwrap_or(false) {
                            report.cancelled = true;
                            break 'outer_targets;
                        }
                        if is_file_locked(&file_path) {
                            report.record_locked(&file_path);
                            if let Some(p) = progress {
                                p.add_skipped_locked(1);
                            }
                            continue;
                        }
                        if fs::remove_file(&file_path).is_ok() {
                            report.files_processed += 1;
                            report.reclaimed_bytes = report.reclaimed_bytes.saturating_add(size);
                            if let Some(p) = progress {
                                p.add_processed(1, size);
                            }
                        } else {
                            report.record_locked(&file_path);
                            if let Some(p) = progress {
                                p.add_skipped_locked(1);
                            }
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

        if let Some(p) = progress {
            p.inc_targets_done();
        }
    }

    if recycle_bin_selected && !report.cancelled {
        if progress.map(|p| p.is_cancelled()).unwrap_or(false) {
            report.cancelled = true;
        } else {
            if let Some(p) = progress {
                p.set_current_target("Recycle Bin Windows");
            }
            let (rb_size, rb_items) = query_recycle_bin();
            if let Some(p) = progress {
                p.ensure_files_total_at_least(
                    report
                        .files_processed
                        .saturating_add(report.skipped_locked)
                        .saturating_add(rb_items),
                );
                p.ensure_bytes_total_at_least(report.reclaimed_bytes.saturating_add(rb_size));
            }
            match mode {
                CleanMode::DryRun => {
                    report.reclaimed_bytes = report.reclaimed_bytes.saturating_add(rb_size);
                    report.files_processed = report.files_processed.saturating_add(rb_items);
                    if let Some(p) = progress {
                        p.add_processed(rb_items, rb_size);
                    }
                }
                CleanMode::RecycleBin | CleanMode::Permanent => {
                    if rb_items > 0 || rb_size > 0 {
                        let res = empty_recycle_bin_with_progress(None, progress);
                        let (after_size, after_items) = query_recycle_bin();
                        let freed_bytes = rb_size.saturating_sub(after_size);
                        let freed_items = rb_items.saturating_sub(after_items);
                        report.reclaimed_bytes = report.reclaimed_bytes.saturating_add(freed_bytes);
                        report.files_processed = report.files_processed.saturating_add(freed_items);
                        match res {
                            Ok(true) => {
                                report.cancelled = true;
                            }
                            Ok(false) => {}
                            Err(err) => {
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
            if let Some(p) = progress {
                p.inc_targets_done();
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
            locations: Vec::new(),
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

    #[test]
    fn test_discover_app_updaters_dynamic_patterns() {
        let root = make_temp_test_dir("updaters");
        fs::create_dir_all(root.join("discord-updater")).unwrap();
        fs::create_dir_all(root.join("my_custom_app-updater")).unwrap();
        fs::create_dir_all(root.join("SquirrelTemp")).unwrap();
        fs::create_dir_all(root.join("NormalDocuments")).unwrap();

        let found = discover_app_updater_dirs(&root);
        assert_eq!(found.len(), 3);
        let labels: Vec<&str> = found.iter().map(|(l, _)| l.as_str()).collect();
        assert!(labels.contains(&"Discord Updater"));
        assert!(labels.contains(&"My Custom App Updater"));
        assert!(labels.contains(&"Squirrel Installer Temp"));
        assert!(!labels.iter().any(|l| l.contains("Normal")));

        let _ = fs::remove_dir_all(&root);
    }

    #[test]
    fn test_per_location_selection_and_partial_clean() {
        let root = make_temp_test_dir("partial_loc");
        let loc_a = root.join("loc_a");
        let loc_b = root.join("loc_b");
        fs::create_dir_all(&loc_a).unwrap();
        fs::create_dir_all(&loc_b).unwrap();
        let fa = loc_a.join("a.tmp");
        let fb = loc_b.join("b.tmp");
        fs::write(&fa, vec![1u8; 4096]).unwrap();
        fs::write(&fb, vec![2u8; 8192]).unwrap();

        let mut target = make_dir_target("multi", vec![loc_a.clone(), loc_b.clone()], None);
        let outcome = scan_single_target(&target, &[], &HashSet::new());
        target.locations = outcome.locations;
        target.size_bytes = outcome.size_bytes;
        target.file_count = outcome.file_count;
        target.scanned = true;
        target.sync_selected_from_locations();

        assert_eq!(target.locations.len(), 2);
        // Uncheck loc_b (yang lebih besar, index 0 karena urut terbesar)
        assert_eq!(target.locations[0].path, loc_b);
        target.locations[0].selected = false;
        target.sync_selected_from_locations();

        assert!(target.selected);
        assert_eq!(target.partial_selection_counts(), Some((1, 2)));
        assert_eq!(target.selected_files(), 1);
        assert!(target.selected_bytes() < target.size_bytes);

        let report = execute_clean(&[target], CleanMode::Permanent, &[], false);
        assert_eq!(report.files_processed, 1);
        assert!(!fa.exists(), "loc_a yang dicentang harus terhapus");
        assert!(fb.exists(), "loc_b yang tidak dicentang tidak boleh terhapus");

        let _ = fs::remove_dir_all(&root);
    }

    #[test]
    fn test_empty_safe_target_not_auto_selected() {
        let root = make_temp_test_dir("empty_safe");
        let empty_dir = root.join("empty_sub");
        fs::create_dir_all(&empty_dir).unwrap();

        let mut target = make_dir_target("empty_t", vec![empty_dir], None);
        let outcome = scan_single_target(&target, &[], &HashSet::new());
        target.locations = outcome.locations;
        target.size_bytes = outcome.size_bytes;
        target.file_count = outcome.file_count;
        target.scanned = true;
        target.sync_selected_from_locations();

        assert!(target.is_empty_after_scan());
        assert!(!target.selected, "Target 0 B tidak boleh otomatis tercentang");

        let _ = fs::remove_dir_all(&root);
    }

    #[test]
    fn test_cleaner_progress_updates_and_graceful_cancel() {
        let root = make_temp_test_dir("clean_prog");
        for i in 0..5 {
            fs::write(root.join(format!("f{i}.tmp")), vec![9u8; 2048]).unwrap();
        }
        let target = make_dir_target("prog_t", vec![root.clone()], None);

        // 1. Scan dengan progres
        let scan_prog = CleanerProgress::new(CleanerProgressKind::Scan, 1, 0, 0);
        let (outcomes, scan_cancelled) =
            scan_targets_with_progress(&[target.clone()], &[], Some(&scan_prog));
        assert!(!scan_cancelled);
        assert_eq!(outcomes.len(), 1);
        let ssnap = scan_prog.snapshot();
        assert_eq!(ssnap.targets_done, 1);
        assert_eq!(ssnap.targets_total, 1);
        assert_eq!(ssnap.files_done, 5);
        assert_eq!(ssnap.percent(), 100);

        // 2. Dry-Run dengan progres penuh
        let mut scanned_target = target.clone();
        scanned_target.file_count = outcomes[0].file_count;
        scanned_target.size_bytes = outcomes[0].size_bytes;
        scanned_target.locations = outcomes[0].locations.clone();
        scanned_target.scanned = true;

        let dry_prog = CleanerProgress::new(
            CleanerProgressKind::DryRun,
            1,
            scanned_target.selected_files(),
            scanned_target.selected_bytes(),
        );
        let dry_rep = execute_clean_with_progress(
            &[scanned_target.clone()],
            CleanMode::DryRun,
            &[],
            false,
            Some(&dry_prog),
        );
        assert!(!dry_rep.cancelled);
        assert_eq!(dry_rep.files_processed, 5);
        assert_eq!(dry_prog.snapshot().percent(), 100);

        // 3. Pembatalan sebelum mulai (cancel flag aktif)
        let cancel_prog = CleanerProgress::new(CleanerProgressKind::Permanent, 1, 5, 10240);
        cancel_prog.request_cancel();
        let cancel_rep = execute_clean_with_progress(
            &[scanned_target],
            CleanMode::Permanent,
            &[],
            false,
            Some(&cancel_prog),
        );
        assert!(cancel_rep.cancelled);
        assert_eq!(cancel_rep.files_processed, 0);
        // Semua file masih utuh karena dibatalkan sebelum diproses
        assert!(root.join("f0.tmp").exists());

        let _ = fs::remove_dir_all(&root);
    }

    #[test]
    fn test_recycle_bin_progress_math() {
        let prog = RecycleBinProgress::new(10_000, 100);
        prog.set_drives_total(2);
        prog.set_active_drive("Drive C:");
        prog.update_remaining(4_000, 40);
        let snap = prog.snapshot();
        assert_eq!(snap.cleared_items(), 60);
        assert_eq!(snap.cleared_bytes(), 6_000);
        assert_eq!(snap.percent(), 60);
        assert_eq!(snap.active_drive, "Drive C:");
    }

    #[test]
    fn test_parallel_recycle_bin_dir_empty_preserves_desktop_ini_and_clears_readonly() {
        let bin_dir = make_temp_test_dir("sim_rb_bin");
        let desktop_ini = bin_dir.join("desktop.ini");
        fs::write(&desktop_ini, b"[.ShellClassInfo]\r\n").unwrap();

        let sub_dir = bin_dir.join("$R12345");
        fs::create_dir_all(&sub_dir).unwrap();
        let ro_file = sub_dir.join("readonly.tmp");
        fs::write(&ro_file, vec![7u8; 4096]).unwrap();
        let mut perms = fs::metadata(&ro_file).unwrap().permissions();
        perms.set_readonly(true);
        fs::set_permissions(&ro_file, perms).unwrap();

        for i in 0..24 {
            fs::write(bin_dir.join(format!("$I{i}.tmp")), vec![3u8; 512]).unwrap();
        }

        let prog = RecycleBinProgress::new(0, 0);
        let (deleted_f, deleted_b, cancelled) =
            empty_recycle_bin_dir_parallel(&bin_dir, Some(&prog), None);

        assert!(!cancelled);
        assert_eq!(deleted_f, 25);
        assert!(deleted_b >= 4096 + 24 * 512);
        assert!(desktop_ini.exists(), "desktop.ini wajib dipertahankan");
        assert!(!ro_file.exists(), "file read-only harus terhapus");
        assert!(!sub_dir.exists(), "subfolder kosong harus ikut terhapus");
        assert_eq!(prog.snapshot().percent(), 100);

        let _ = fs::remove_dir_all(&bin_dir);
    }

    #[test]
    fn test_plan_recycle_units_groups_clean_subfolder_and_splits_whitelisted() {
        let root = make_temp_test_dir("plan_units");
        let clean_dir = root.join("clean_cache");
        let mixed_dir = root.join("mixed_cache");
        fs::create_dir_all(&clean_dir).unwrap();
        fs::create_dir_all(&mixed_dir).unwrap();

        fs::write(clean_dir.join("a.tmp"), vec![1u8; 1024]).unwrap();
        fs::write(clean_dir.join("b.tmp"), vec![2u8; 2048]).unwrap();
        fs::write(clean_dir.join("c.tmp"), vec![3u8; 1024]).unwrap();

        let keep_file = mixed_dir.join("keep.tmp");
        let drop_file = mixed_dir.join("drop.tmp");
        fs::write(&keep_file, vec![4u8; 1024]).unwrap();
        fs::write(&drop_file, vec![5u8; 1024]).unwrap();

        let whitelist = vec![keep_file.clone()];
        let mut report = CleanReport::new(CleanMode::RecycleBin, 1);
        let mut disc_f = 0u64;
        let mut disc_b = 0u64;

        let (units, _dirs, cancelled) = plan_recycle_units_for_root(
            &root,
            None,
            &whitelist,
            None,
            &mut report,
            &mut disc_f,
            &mut disc_b,
        );

        assert!(!cancelled);
        assert_eq!(report.skipped_protected, 1);
        // clean_cache harus digabung jadi 1 unit folder utuh (3 file)
        let dir_unit = units.iter().find(|u| u.is_dir && u.path == clean_dir);
        assert!(dir_unit.is_some(), "clean_cache harus jadi 1 unit folder O(1)");
        assert_eq!(dir_unit.unwrap().file_count, 3);
        // mixed_cache harus dipecah: drop.tmp ada, keep.tmp tidak boleh masuk
        assert!(units.iter().any(|u| !u.is_dir && u.path == drop_file));
        assert!(!units.iter().any(|u| u.path == keep_file || u.path == mixed_dir));

        let _ = fs::remove_dir_all(&root);
    }
}
