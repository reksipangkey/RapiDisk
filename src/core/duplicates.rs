use crate::core::cleaner::send_paths_to_recycle_bin;
use crate::core::preview::{classify_extension, PreviewCategory};
use crate::core::safety::{check_delete_safety, normalize_windows_path, SafetyDecision};
use crate::core::updater::Sha256;
use std::collections::{HashMap, HashSet};
use std::fs::{self, File};
use std::io::{Read, Seek, SeekFrom};
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicBool, AtomicU64, AtomicU8, AtomicUsize, Ordering};
use std::sync::{Arc, Mutex};
use std::time::{Instant, UNIX_EPOCH};

const HEAD_CHUNK_BYTES: usize = 4 * 1024;
const TAIL_CHUNK_BYTES: usize = 4 * 1024;
const SMALL_DIRECT_HASH_THRESHOLD: u64 = 16 * 1024;
const FULL_HASH_BUF_BYTES: usize = 1024 * 1024; // 1 MB streaming buffer untuk NVMe throughput penuh

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum DupMinSizePreset {
    AllNonEmpty,
    Kb100,
    Mb1,
    Mb10,
    Mb100,
}

impl DupMinSizePreset {
    pub const ALL: [DupMinSizePreset; 5] = [
        DupMinSizePreset::AllNonEmpty,
        DupMinSizePreset::Kb100,
        DupMinSizePreset::Mb1,
        DupMinSizePreset::Mb10,
        DupMinSizePreset::Mb100,
    ];

    pub fn label(self) -> &'static str {
        match self {
            DupMinSizePreset::AllNonEmpty => "> 0 B",
            DupMinSizePreset::Kb100 => "≥ 100 KB",
            DupMinSizePreset::Mb1 => "≥ 1 MB",
            DupMinSizePreset::Mb10 => "≥ 10 MB",
            DupMinSizePreset::Mb100 => "≥ 100 MB",
        }
    }

    pub fn bytes(self) -> u64 {
        match self {
            DupMinSizePreset::AllNonEmpty => 1,
            DupMinSizePreset::Kb100 => 100 * 1024,
            DupMinSizePreset::Mb1 => 1024 * 1024,
            DupMinSizePreset::Mb10 => 10 * 1024 * 1024,
            DupMinSizePreset::Mb100 => 100 * 1024 * 1024,
        }
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum DupCategoryFilter {
    All,
    Image,
    Video,
    Document,
    ArchiveInstaller,
    Audio,
}

impl DupCategoryFilter {
    pub const ALL: [DupCategoryFilter; 6] = [
        DupCategoryFilter::All,
        DupCategoryFilter::Image,
        DupCategoryFilter::Video,
        DupCategoryFilter::Document,
        DupCategoryFilter::ArchiveInstaller,
        DupCategoryFilter::Audio,
    ];

    pub fn label(self) -> &'static str {
        match self {
            DupCategoryFilter::All => "Semua",
            DupCategoryFilter::Image => "Foto",
            DupCategoryFilter::Video => "Video",
            DupCategoryFilter::Document => "Dokumen",
            DupCategoryFilter::ArchiveInstaller => "Arsip/Installer",
            DupCategoryFilter::Audio => "Audio",
        }
    }

    /// Pemeriksaan kategori *zero-allocation* (tanpa alokasi `String`).
    pub fn matches_path(self, path: &Path) -> bool {
        if self == DupCategoryFilter::All {
            return true;
        }
        match self {
            DupCategoryFilter::All => true,
            DupCategoryFilter::Image => classify_extension(path) == PreviewCategory::Image,
            DupCategoryFilter::Video => classify_extension(path) == PreviewCategory::Video,
            DupCategoryFilter::Document => {
                let Some(ext) = path.extension().and_then(|e| e.to_str()) else {
                    return false;
                };
                ext_eq_any(
                    ext,
                    &[
                        "pdf", "doc", "docx", "xls", "xlsx", "ppt", "pptx", "txt", "md", "csv",
                        "rtf", "odt", "ods", "odp", "epub", "psd", "ai",
                    ],
                )
            }
            DupCategoryFilter::ArchiveInstaller => {
                let Some(ext) = path.extension().and_then(|e| e.to_str()) else {
                    return false;
                };
                ext_eq_any(
                    ext,
                    &[
                        "zip", "rar", "7z", "tar", "gz", "xz", "bz2", "iso", "img", "exe", "msi",
                        "msix", "cab", "apk",
                    ],
                )
            }
            DupCategoryFilter::Audio => {
                let Some(ext) = path.extension().and_then(|e| e.to_str()) else {
                    return false;
                };
                ext_eq_any(
                    ext,
                    &[
                        "mp3", "wav", "flac", "aac", "m4a", "ogg", "opus", "wma", "aiff",
                    ],
                )
            }
        }
    }
}

#[inline]
fn ext_eq_any(ext: &str, list: &[&str]) -> bool {
    list.iter().any(|cand| ext.eq_ignore_ascii_case(cand))
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum SmartSelectRule {
    KeepOldest,
    KeepNewest,
    KeepShortestPath,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum DupDeleteMode {
    RecycleBin,
    Permanent,
}

impl DupDeleteMode {
    pub fn label(self) -> &'static str {
        match self {
            DupDeleteMode::RecycleBin => "Recycle Bin",
            DupDeleteMode::Permanent => "Hapus Permanen",
        }
    }
}

#[derive(Debug, Clone)]
pub struct DuplicateScanConfig {
    pub roots: Vec<PathBuf>,
    pub min_size_bytes: u64,
    pub category: DupCategoryFilter,
    pub skip_system_and_whitelist: bool,
    pub skip_dev_folders: bool,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
#[repr(u8)]
pub enum DuplicatePhase {
    Enumerating = 0,
    PreHashing = 1,
    FullHashing = 2,
    Done = 3,
}

impl DuplicatePhase {
    fn from_u8(v: u8) -> Self {
        match v {
            0 => DuplicatePhase::Enumerating,
            1 => DuplicatePhase::PreHashing,
            2 => DuplicatePhase::FullHashing,
            _ => DuplicatePhase::Done,
        }
    }

    pub fn label(self) -> &'static str {
        match self {
            DuplicatePhase::Enumerating => {
                "Tahap 1/3 — Enumerasi paralel & pengelompokan ukuran..."
            }
            DuplicatePhase::PreHashing => {
                "Tahap 2/3 — Pre-Hash cepat 4 KB (awal → akhir) & cek hardlink..."
            }
            DuplicatePhase::FullHashing => {
                "Tahap 3/3 — Verifikasi Full SHA-256 (Hardware CNG)..."
            }
            DuplicatePhase::Done => "Selesai",
        }
    }
}

#[derive(Debug, Clone)]
pub struct DuplicateProgressSnapshot {
    pub phase: DuplicatePhase,
    pub files_scanned: u64,
    pub size_candidates: u64,
    pub hashed_done: u64,
    pub hashed_total: u64,
    pub bytes_hashed: u64,
    pub is_cancelled: bool,
}

#[derive(Clone)]
pub struct DuplicateScanProgress {
    phase: Arc<AtomicU8>,
    files_scanned: Arc<AtomicU64>,
    size_candidates: Arc<AtomicU64>,
    hashed_done: Arc<AtomicU64>,
    hashed_total: Arc<AtomicU64>,
    bytes_hashed: Arc<AtomicU64>,
    cancelled: Arc<AtomicBool>,
}

impl Default for DuplicateScanProgress {
    fn default() -> Self {
        Self::new()
    }
}

impl DuplicateScanProgress {
    pub fn new() -> Self {
        Self {
            phase: Arc::new(AtomicU8::new(DuplicatePhase::Enumerating as u8)),
            files_scanned: Arc::new(AtomicU64::new(0)),
            size_candidates: Arc::new(AtomicU64::new(0)),
            hashed_done: Arc::new(AtomicU64::new(0)),
            hashed_total: Arc::new(AtomicU64::new(0)),
            bytes_hashed: Arc::new(AtomicU64::new(0)),
            cancelled: Arc::new(AtomicBool::new(false)),
        }
    }

    pub fn set_phase(&self, phase: DuplicatePhase) {
        self.phase.store(phase as u8, Ordering::Relaxed);
    }

    pub fn cancel(&self) {
        self.cancelled.store(true, Ordering::Relaxed);
    }

    pub fn is_cancelled(&self) -> bool {
        self.cancelled.load(Ordering::Relaxed)
    }

    pub fn snapshot(&self) -> DuplicateProgressSnapshot {
        DuplicateProgressSnapshot {
            phase: DuplicatePhase::from_u8(self.phase.load(Ordering::Relaxed)),
            files_scanned: self.files_scanned.load(Ordering::Relaxed),
            size_candidates: self.size_candidates.load(Ordering::Relaxed),
            hashed_done: self.hashed_done.load(Ordering::Relaxed),
            hashed_total: self.hashed_total.load(Ordering::Relaxed),
            bytes_hashed: self.bytes_hashed.load(Ordering::Relaxed),
            is_cancelled: self.cancelled.load(Ordering::Relaxed),
        }
    }
}

#[derive(Debug, Clone)]
pub struct DuplicateFileItem {
    pub path: PathBuf,
    pub norm_path: String,
    pub name: String,
    pub dir_display: String,
    pub size_bytes: u64,
    pub modified_secs: u64,
    pub is_protected: bool,
}

#[derive(Debug, Clone)]
pub struct DuplicateGroup {
    pub id: usize,
    pub hash_hex: String,
    pub file_size: u64,
    pub wasted_bytes: u64,
    pub files: Vec<DuplicateFileItem>,
}

#[derive(Debug, Clone)]
pub struct DuplicateScanResult {
    pub groups: Vec<DuplicateGroup>,
    pub total_files_scanned: u64,
    pub total_duplicate_files: usize,
    pub total_wasted_bytes: u64,
    pub hardlinks_skipped: u64,
    pub skipped_inaccessible: u64,
    pub elapsed_secs: f64,
    pub was_cancelled: bool,
}

impl DuplicateScanResult {
    /// Menghapus path yang berhasil dihapus dari hasil in-memory dan meruntuhkan grup
    /// yang menyisakan kurang dari 2 salinan.
    pub fn remove_deleted_paths(&mut self, deleted_norms: &HashSet<String>) {
        if deleted_norms.is_empty() {
            return;
        }
        for group in &mut self.groups {
            group.files.retain(|f| !deleted_norms.contains(&f.norm_path));
            if group.files.len() >= 2 {
                group.wasted_bytes = group.file_size * (group.files.len() as u64 - 1);
            } else {
                group.wasted_bytes = 0;
            }
        }
        self.groups.retain(|g| g.files.len() >= 2);
        self.groups.sort_by(|a, b| {
            b.wasted_bytes
                .cmp(&a.wasted_bytes)
                .then_with(|| b.file_size.cmp(&a.file_size))
        });
        for (idx, g) in self.groups.iter_mut().enumerate() {
            g.id = idx;
        }
        self.total_duplicate_files = self.groups.iter().map(|g| g.files.len()).sum();
        self.total_wasted_bytes = self.groups.iter().map(|g| g.wasted_bytes).sum();
    }
}

#[derive(Debug, Clone)]
pub struct DuplicateDeleteReport {
    pub mode: DupDeleteMode,
    pub deleted_paths: Vec<PathBuf>,
    pub failed: Vec<(PathBuf, String)>,
    pub reclaimed_bytes: u64,
}

/// Menghilangkan root duplikat & subfolder bersarang agar sebuah berkas tidak pernah
/// dipindai dua kali dan dilaporkan sebagai duplikat dari dirinya sendiri.
pub fn deduplicate_roots(roots: &[PathBuf]) -> Vec<PathBuf> {
    let mut normalized: Vec<(String, PathBuf)> = Vec::new();
    for r in roots {
        if !r.exists() || !r.is_dir() {
            continue;
        }
        let norm = normalize_windows_path(r);
        if norm.is_empty() {
            continue;
        }
        if normalized.iter().any(|(existing, _)| existing == &norm) {
            continue;
        }
        normalized.push((norm, r.clone()));
    }

    normalized.sort_by_key(|(n, _)| n.len());
    let mut kept: Vec<(String, PathBuf)> = Vec::new();
    for (norm, path) in normalized {
        let covered = kept.iter().any(|(parent, _)| {
            let p_trim = parent.trim_end_matches('\\');
            norm == *parent
                || norm
                    .strip_prefix(p_trim)
                    .map(|rest| rest.starts_with('\\'))
                    .unwrap_or(false)
        });
        if !covered {
            kept.push((norm, path));
        }
    }
    kept.into_iter().map(|(_, p)| p).collect()
}

/// Memilih otomatis path yang akan dihapus per grup sesuai `SmartSelectRule` dengan jaminan
/// minimal 1 salinan asli dipertahankan di setiap grup dan tidak pernah memilih file terlindungi.
pub fn compute_smart_selection(
    groups: &[DuplicateGroup],
    rule: SmartSelectRule,
) -> HashSet<String> {
    let mut selected = HashSet::new();
    for group in groups {
        if group.files.len() < 2 {
            continue;
        }
        let keeper_idx = pick_keeper_index(&group.files, rule);
        for (idx, file) in group.files.iter().enumerate() {
            if idx != keeper_idx && !file.is_protected {
                selected.insert(file.norm_path.clone());
            }
        }
    }
    selected
}

fn pick_keeper_index(files: &[DuplicateFileItem], rule: SmartSelectRule) -> usize {
    if let Some((idx, _)) = files.iter().enumerate().find(|(_, f)| f.is_protected) {
        return idx;
    }

    let mut best_idx = 0usize;
    for idx in 1..files.len() {
        let cand = &files[idx];
        let best = &files[best_idx];
        let is_better = match rule {
            SmartSelectRule::KeepOldest => {
                (cand.modified_secs, cand.norm_path.len(), &cand.norm_path)
                    < (best.modified_secs, best.norm_path.len(), &best.norm_path)
            }
            SmartSelectRule::KeepNewest => {
                cand.modified_secs > best.modified_secs
                    || (cand.modified_secs == best.modified_secs
                        && (cand.norm_path.len(), &cand.norm_path)
                            < (best.norm_path.len(), &best.norm_path))
            }
            SmartSelectRule::KeepShortestPath => {
                let cand_depth = cand.path.components().count();
                let best_depth = best.path.components().count();
                (cand_depth, cand.norm_path.len(), cand.modified_secs, &cand.norm_path)
                    < (best_depth, best.norm_path.len(), best.modified_secs, &best.norm_path)
            }
        };
        if is_better {
            best_idx = idx;
        }
    }
    best_idx
}

/// Entri ringan Tahap 1 — tanpa alokasi `norm_path` sehingga enumerasi ratusan ribu file super cepat.
struct EnumCandidate {
    path: PathBuf,
    name: String,
    size_bytes: u64,
    modified_secs: u64,
}

/// Hasil Tahap 2A: hash 4 KB awal (atau langsung full SHA-256 untuk file <= 16 KB) + ID hardlink NTFS inline.
struct HeadHashOutcome {
    digest: [u8; 32],
    is_full: bool,
    hardlink_id: Option<(u32, u64)>,
}

/// Menjalankan analisa file duplikat teroptimasi:
/// 1. Enumerasi paralel multi-core (`FindFirstFileExW`, tanpa alokasi `norm_path` untuk file unik)
/// 2. Pre-Hash 2-lapis ultra-ringan (`4 KB` awal + cek hardlink NTFS inline -> `4 KB` akhir hanya jika kolisi)
/// 3. Full SHA-256 paralel berakselerasi hardware via Windows CNG (`bcrypt.dll` SHA-NI/AVX2) + `FILE_FLAG_SEQUENTIAL_SCAN` + buffer 1 MB.
pub fn scan_duplicates(
    config: &DuplicateScanConfig,
    whitelist: &[PathBuf],
    progress: DuplicateScanProgress,
) -> DuplicateScanResult {
    let started = Instant::now();
    let dedup_roots = deduplicate_roots(&config.roots);
    if dedup_roots.is_empty() {
        progress.set_phase(DuplicatePhase::Done);
        return DuplicateScanResult {
            groups: Vec::new(),
            total_files_scanned: 0,
            total_duplicate_files: 0,
            total_wasted_bytes: 0,
            hardlinks_skipped: 0,
            skipped_inaccessible: 0,
            elapsed_secs: started.elapsed().as_secs_f64(),
            was_cancelled: false,
        };
    }

    // Siapkan whitelist ternormalisasi sekali saja sebelum paralelisasi (0 alokasi ulang per folder)
    let norm_whitelist: Vec<String> = whitelist
        .iter()
        .map(|p| normalize_windows_path(p))
        .filter(|s| !s.is_empty())
        .collect();

    // ── TAHAP 1: Enumerasi paralel multi-core & pengelompokan ukuran identik ──
    progress.set_phase(DuplicatePhase::Enumerating);
    let enum_workers = std::thread::available_parallelism()
        .map(|n| n.get().clamp(2, 8))
        .unwrap_or(4);

    let (mut size_buckets, mut skipped_inaccessible) = enumerate_roots_parallel(
        &dedup_roots,
        config,
        &norm_whitelist,
        &progress,
        enum_workers,
    );

    let total_files_scanned = progress.files_scanned.load(Ordering::Relaxed);
    if progress.is_cancelled() {
        progress.set_phase(DuplicatePhase::Done);
        return DuplicateScanResult {
            groups: Vec::new(),
            total_files_scanned,
            total_duplicate_files: 0,
            total_wasted_bytes: 0,
            hardlinks_skipped: 0,
            skipped_inaccessible,
            elapsed_secs: started.elapsed().as_secs_f64(),
            was_cancelled: true,
        };
    }

    // Buang seluruh ukuran unik (len < 2) — memangkas ~95%+ file dengan 0 baca disk
    size_buckets.retain(|_, v| v.len() >= 2);

    let mut head_candidates: Vec<EnumCandidate> = Vec::new();
    for (_sz, bucket) in size_buckets {
        head_candidates.extend(bucket);
    }

    progress
        .size_candidates
        .store(head_candidates.len() as u64, Ordering::Relaxed);

    if head_candidates.is_empty() || progress.is_cancelled() {
        progress.set_phase(DuplicatePhase::Done);
        return DuplicateScanResult {
            groups: Vec::new(),
            total_files_scanned,
            total_duplicate_files: 0,
            total_wasted_bytes: 0,
            hardlinks_skipped: 0,
            skipped_inaccessible,
            elapsed_secs: started.elapsed().as_secs_f64(),
            was_cancelled: progress.is_cancelled(),
        };
    }

    let hash_workers = std::thread::available_parallelism()
        .map(|n| n.get().clamp(2, 6))
        .unwrap_or(4);

    // ── TAHAP 2A: Parallel 4 KB Head Hash + Inline NTFS Hardlink Check (1x open per file!) ──
    progress.set_phase(DuplicatePhase::PreHashing);
    progress.hashed_done.store(0, Ordering::Relaxed);
    progress
        .hashed_total
        .store(head_candidates.len() as u64, Ordering::Relaxed);

    let head_results = run_parallel_hash(
        &head_candidates,
        hash_workers,
        SMALL_DIRECT_HASH_THRESHOLD as usize,
        &progress,
        |cand, prog, buf, hasher| compute_head_and_hardlink(cand, prog, buf, hasher),
    );

    let mut finalized_groups: HashMap<(u64, [u8; 32]), Vec<EnumCandidate>> = HashMap::new();
    let mut head_buckets: HashMap<(u64, [u8; 32]), Vec<EnumCandidate>> = HashMap::new();
    let mut seen_inodes_per_size: HashMap<u64, HashSet<(u32, u64)>> = HashMap::new();
    let mut hardlinks_skipped: u64 = 0;

    for (cand, res) in head_candidates.into_iter().zip(head_results.into_iter()) {
        match res {
            Some(outcome) => {
                // Deduplikasi hardlink NTFS yang dibaca inline dari handle yang sama
                if let Some(inode_key) = outcome.hardlink_id {
                    let set = seen_inodes_per_size.entry(cand.size_bytes).or_default();
                    if !set.insert(inode_key) {
                        hardlinks_skipped += 1;
                        continue;
                    }
                }
                if outcome.is_full {
                    finalized_groups
                        .entry((cand.size_bytes, outcome.digest))
                        .or_default()
                        .push(cand);
                } else {
                    head_buckets
                        .entry((cand.size_bytes, outcome.digest))
                        .or_default()
                        .push(cand);
                }
            }
            None => {
                skipped_inaccessible += 1;
            }
        }
    }
    drop(seen_inodes_per_size);

    // Kumpulkan hanya file > 16 KB yang kolisi pada (size, head_4KB)
    let mut tail_candidates: Vec<EnumCandidate> = Vec::new();
    for (_key, bucket) in head_buckets {
        if bucket.len() >= 2 {
            tail_candidates.extend(bucket);
        }
    }

    // ── TAHAP 2B: Parallel 4 KB Tail (+ Mid) Hash — hanya untuk file yang lolos Tahap 2A ──
    let mut full_hash_candidates: Vec<EnumCandidate> = Vec::new();
    if !tail_candidates.is_empty() && !progress.is_cancelled() {
        progress.hashed_done.store(0, Ordering::Relaxed);
        progress
            .hashed_total
            .store(tail_candidates.len() as u64, Ordering::Relaxed);

        let tail_results = run_parallel_hash(
            &tail_candidates,
            hash_workers,
            TAIL_CHUNK_BYTES,
            &progress,
            |cand, prog, buf, hasher| compute_tail_mid_hash(cand, prog, buf, hasher),
        );

        let mut tail_buckets: HashMap<(u64, [u8; 32]), Vec<EnumCandidate>> = HashMap::new();
        for (cand, res) in tail_candidates.into_iter().zip(tail_results.into_iter()) {
            match res {
                Some(digest) => {
                    tail_buckets
                        .entry((cand.size_bytes, digest))
                        .or_default()
                        .push(cand);
                }
                None => {
                    skipped_inaccessible += 1;
                }
            }
        }

        for (_key, bucket) in tail_buckets {
            if bucket.len() >= 2 {
                full_hash_candidates.extend(bucket);
            }
        }
    }

    // ── TAHAP 3: Parallel Full SHA-256 (Hardware CNG bcrypt.dll + SEQUENTIAL_SCAN + 1 MB buffer) ──
    if !full_hash_candidates.is_empty() && !progress.is_cancelled() {
        progress.set_phase(DuplicatePhase::FullHashing);
        progress.hashed_done.store(0, Ordering::Relaxed);
        progress
            .hashed_total
            .store(full_hash_candidates.len() as u64, Ordering::Relaxed);

        let full_results = run_parallel_hash(
            &full_hash_candidates,
            hash_workers,
            FULL_HASH_BUF_BYTES,
            &progress,
            |cand, prog, buf, hasher| compute_full_sha256(&cand.path, prog, buf, hasher),
        );

        for (cand, res) in full_hash_candidates
            .into_iter()
            .zip(full_results.into_iter())
        {
            match res {
                Some(digest) => {
                    finalized_groups
                        .entry((cand.size_bytes, digest))
                        .or_default()
                        .push(cand);
                }
                None => {
                    skipped_inaccessible += 1;
                }
            }
        }
    }

    // Bangun hasil akhir (alokasi `norm_path` & cek guardrail hanya untuk duplikat terkonfirmasi!)
    let mut groups: Vec<DuplicateGroup> = Vec::new();
    for ((file_size, digest), bucket) in finalized_groups {
        if bucket.len() < 2 {
            continue;
        }
        let mut files: Vec<DuplicateFileItem> = bucket
            .into_iter()
            .map(|c| {
                let is_protected =
                    !matches!(check_delete_safety(&c.path, whitelist), SafetyDecision::Allowed);
                let norm_path = normalize_windows_path(&c.path);
                let dir_display = c
                    .path
                    .parent()
                    .map(|p| p.display().to_string())
                    .unwrap_or_default();
                DuplicateFileItem {
                    path: c.path,
                    norm_path,
                    name: c.name,
                    dir_display,
                    size_bytes: c.size_bytes,
                    modified_secs: c.modified_secs,
                    is_protected,
                }
            })
            .collect();

        files.sort_by(|a, b| {
            a.modified_secs
                .cmp(&b.modified_secs)
                .then_with(|| a.norm_path.len().cmp(&b.norm_path.len()))
                .then_with(|| a.norm_path.cmp(&b.norm_path))
        });

        let wasted_bytes = file_size.saturating_mul(files.len() as u64 - 1);
        groups.push(DuplicateGroup {
            id: 0,
            hash_hex: bytes_to_hex(&digest),
            file_size,
            wasted_bytes,
            files,
        });
    }

    groups.sort_by(|a, b| {
        b.wasted_bytes
            .cmp(&a.wasted_bytes)
            .then_with(|| b.file_size.cmp(&a.file_size))
    });
    for (idx, g) in groups.iter_mut().enumerate() {
        g.id = idx;
    }

    let total_duplicate_files = groups.iter().map(|g| g.files.len()).sum();
    let total_wasted_bytes = groups.iter().map(|g| g.wasted_bytes).sum();
    let was_cancelled = progress.is_cancelled();
    progress.set_phase(DuplicatePhase::Done);

    DuplicateScanResult {
        groups,
        total_files_scanned,
        total_duplicate_files,
        total_wasted_bytes,
        hardlinks_skipped,
        skipped_inaccessible,
        elapsed_secs: started.elapsed().as_secs_f64(),
        was_cancelled,
    }
}

/// Menghapus berkas duplikat terpilih dengan validasi ulang guardrail keamanan.
pub fn execute_duplicate_delete(
    items: &[(PathBuf, u64)],
    mode: DupDeleteMode,
    whitelist: &[PathBuf],
) -> DuplicateDeleteReport {
    let mut deleted_paths = Vec::new();
    let mut failed = Vec::new();
    let mut reclaimed_bytes = 0u64;

    for (path, size_bytes) in items {
        match check_delete_safety(path, whitelist) {
            SafetyDecision::Allowed => {}
            SafetyDecision::DeniedProtected(reason) | SafetyDecision::DeniedWhitelist(reason) => {
                failed.push((path.clone(), reason));
                continue;
            }
            SafetyDecision::SkippedReparsePoint => {
                failed.push((
                    path.clone(),
                    "Reparse point / symlink dilewati oleh guardrail.".to_owned(),
                ));
                continue;
            }
        }

        let op_res = match mode {
            DupDeleteMode::RecycleBin => send_paths_to_recycle_bin(&[path.as_path()]),
            DupDeleteMode::Permanent => fs::remove_file(path)
                .map_err(|e| format!("Gagal menghapus permanen: {e}")),
        };

        match op_res {
            Ok(()) => {
                deleted_paths.push(path.clone());
                reclaimed_bytes = reclaimed_bytes.saturating_add(*size_bytes);
            }
            Err(err) => {
                failed.push((path.clone(), err));
            }
        }
    }

    DuplicateDeleteReport {
        mode,
        deleted_paths,
        failed,
        reclaimed_bytes,
    }
}

fn bytes_to_hex(bytes: &[u8; 32]) -> String {
    let mut s = String::with_capacity(64);
    for b in bytes {
        use std::fmt::Write as _;
        let _ = write!(s, "{b:02x}");
    }
    s
}

// ============================================================================
// Hardware-Accelerated SHA-256 via Windows CNG (bcrypt.dll — SHA-NI / AVX2)
// dengan fallback otomatis ke Pure Rust Sha256
// ============================================================================

struct FastSha256Engine {
    #[cfg(windows)]
    cng: Option<cng_sha256::CngSha256>,
    soft: Option<Sha256>,
}

impl FastSha256Engine {
    fn new() -> Self {
        #[cfg(windows)]
        {
            Self {
                cng: cng_sha256::CngSha256::new(),
                soft: None,
            }
        }
        #[cfg(not(windows))]
        {
            Self { soft: None }
        }
    }

    fn begin(&mut self) {
        #[cfg(windows)]
        if self.cng.is_some() {
            return;
        }
        self.soft = Some(Sha256::new());
    }

    fn update(&mut self, data: &[u8]) {
        #[cfg(windows)]
        if let Some(cng) = &mut self.cng {
            if cng.update(data) {
                return;
            }
            // Jika CNG gagal secara tak terduga, nonaktifkan CNG pada worker ini
            self.cng = None;
        }
        if let Some(soft) = &mut self.soft {
            soft.update(data);
        }
    }

    fn finish(&mut self) -> [u8; 32] {
        #[cfg(windows)]
        if let Some(cng) = &mut self.cng {
            if let Some(digest) = cng.finish() {
                return digest;
            }
        }
        self.soft
            .take()
            .map(Sha256::finalize_bytes)
            .unwrap_or([0u8; 32])
    }
}

#[cfg(windows)]
mod cng_sha256 {
    use std::ffi::c_void;

    type NtStatus = i32;
    type BcryptAlgHandle = *mut c_void;
    type BcryptHashHandle = *mut c_void;

    const BCRYPT_HASH_REUSABLE_FLAG: u32 = 0x0000_0020;

    #[link(name = "bcrypt")]
    extern "system" {
        fn BCryptOpenAlgorithmProvider(
            ph_algorithm: *mut BcryptAlgHandle,
            psz_alg_id: *const u16,
            psz_implementation: *const u16,
            dw_flags: u32,
        ) -> NtStatus;
        fn BCryptCloseAlgorithmProvider(h_algorithm: BcryptAlgHandle, dw_flags: u32) -> NtStatus;
        fn BCryptCreateHash(
            h_algorithm: BcryptAlgHandle,
            ph_hash: *mut BcryptHashHandle,
            pb_hash_object: *mut u8,
            cb_hash_object: u32,
            pb_secret: *const u8,
            cb_secret: u32,
            dw_flags: u32,
        ) -> NtStatus;
        fn BCryptHashData(
            h_hash: BcryptHashHandle,
            pb_input: *const u8,
            cb_input: u32,
            dw_flags: u32,
        ) -> NtStatus;
        fn BCryptFinishHash(
            h_hash: BcryptHashHandle,
            pb_output: *mut u8,
            cb_output: u32,
            dw_flags: u32,
        ) -> NtStatus;
        fn BCryptDestroyHash(h_hash: BcryptHashHandle) -> NtStatus;
    }

    pub struct CngSha256 {
        alg: BcryptAlgHandle,
        hash: BcryptHashHandle,
    }

    impl CngSha256 {
        pub fn new() -> Option<Self> {
            let alg_id: [u16; 7] = [
                b'S' as u16,
                b'H' as u16,
                b'A' as u16,
                b'2' as u16,
                b'5' as u16,
                b'6' as u16,
                0,
            ];
            let mut alg: BcryptAlgHandle = std::ptr::null_mut();
            let st_alg = unsafe {
                BCryptOpenAlgorithmProvider(
                    &mut alg,
                    alg_id.as_ptr(),
                    std::ptr::null(),
                    BCRYPT_HASH_REUSABLE_FLAG,
                )
            };
            if st_alg < 0 || alg.is_null() {
                return None;
            }

            let mut hash: BcryptHashHandle = std::ptr::null_mut();
            let st_hash = unsafe {
                BCryptCreateHash(
                    alg,
                    &mut hash,
                    std::ptr::null_mut(),
                    0,
                    std::ptr::null(),
                    0,
                    BCRYPT_HASH_REUSABLE_FLAG,
                )
            };
            if st_hash < 0 || hash.is_null() {
                unsafe {
                    BCryptCloseAlgorithmProvider(alg, 0);
                }
                return None;
            }

            Some(Self { alg, hash })
        }

        pub fn update(&mut self, data: &[u8]) -> bool {
            if data.is_empty() {
                return true;
            }
            let st = unsafe { BCryptHashData(self.hash, data.as_ptr(), data.len() as u32, 0) };
            st >= 0
        }

        /// Menghasilkan 32-byte digest dan otomatis me-reset handle (karena `BCRYPT_HASH_REUSABLE_FLAG`).
        pub fn finish(&mut self) -> Option<[u8; 32]> {
            let mut out = [0u8; 32];
            let st = unsafe { BCryptFinishHash(self.hash, out.as_mut_ptr(), 32, 0) };
            if st >= 0 {
                Some(out)
            } else {
                None
            }
        }
    }

    impl Drop for CngSha256 {
        fn drop(&mut self) {
            unsafe {
                if !self.hash.is_null() {
                    BCryptDestroyHash(self.hash);
                }
                if !self.alg.is_null() {
                    BCryptCloseAlgorithmProvider(self.alg, 0);
                }
            }
        }
    }
}

fn run_parallel_hash<T, F>(
    items: &[EnumCandidate],
    worker_count: usize,
    buf_bytes: usize,
    progress: &DuplicateScanProgress,
    hash_fn: F,
) -> Vec<Option<T>>
where
    T: Send,
    F: Fn(&EnumCandidate, &DuplicateScanProgress, &mut Vec<u8>, &mut FastSha256Engine) -> Option<T>
        + Sync,
{
    let len = items.len();
    let next_idx = AtomicUsize::new(0);
    let results: Vec<Mutex<Option<T>>> = (0..len).map(|_| Mutex::new(None)).collect();
    let actual_workers = worker_count.min(len).max(1);

    std::thread::scope(|scope| {
        for _ in 0..actual_workers {
            scope.spawn(|| {
                let mut buf = vec![0u8; buf_bytes];
                let mut hasher = FastSha256Engine::new();
                loop {
                    if progress.is_cancelled() {
                        break;
                    }
                    let idx = next_idx.fetch_add(1, Ordering::Relaxed);
                    if idx >= len {
                        break;
                    }
                    let out = hash_fn(&items[idx], progress, &mut buf, &mut hasher);
                    if let Ok(mut slot) = results[idx].lock() {
                        *slot = out;
                    }
                    progress.hashed_done.fetch_add(1, Ordering::Relaxed);
                }
            });
        }
    });

    results
        .into_iter()
        .map(|m| m.into_inner().ok().flatten())
        .collect()
}

fn open_file_sequential(path: &Path) -> Option<File> {
    #[cfg(windows)]
    {
        use std::os::windows::fs::OpenOptionsExt;
        const FILE_FLAG_SEQUENTIAL_SCAN: u32 = 0x0800_0000;
        std::fs::OpenOptions::new()
            .read(true)
            .custom_flags(FILE_FLAG_SEQUENTIAL_SCAN)
            .open(path)
            .ok()
    }
    #[cfg(not(windows))]
    {
        File::open(path).ok()
    }
}

/// Tahap 2A: 1× buka file -> cek hardlink NTFS inline + baca 4 KB awal (atau full jika <= 16 KB).
fn compute_head_and_hardlink(
    cand: &EnumCandidate,
    progress: &DuplicateScanProgress,
    buf: &mut Vec<u8>,
    hasher: &mut FastSha256Engine,
) -> Option<HeadHashOutcome> {
    if progress.is_cancelled() {
        return None;
    }
    let mut file = File::open(&cand.path).ok()?;
    let hardlink_id = query_hardlink_from_open_file(&file);

    hasher.begin();

    if cand.size_bytes <= SMALL_DIRECT_HASH_THRESHOLD {
        // File <= 16 KB: baca tuntas sekali jalan -> langsung Full SHA-256!
        loop {
            if progress.is_cancelled() {
                let _ = hasher.finish(); // reset reusable CNG handle
                return None;
            }
            let n = match file.read(buf) {
                Ok(n) => n,
                Err(_) => {
                    let _ = hasher.finish();
                    return None;
                }
            };
            if n == 0 {
                break;
            }
            hasher.update(&buf[..n]);
            progress.bytes_hashed.fetch_add(n as u64, Ordering::Relaxed);
        }
        return Some(HeadHashOutcome {
            digest: hasher.finish(),
            is_full: true,
            hardlink_id,
        });
    }

    // File > 16 KB: baca HANYA 4 KB pertama (1 cluster NTFS, tanpa seek!)
    let head_slice = &mut buf[..HEAD_CHUNK_BYTES];
    let Some(n_head) = read_up_to(&mut file, head_slice) else {
        let _ = hasher.finish();
        return None;
    };
    hasher.update(&cand.size_bytes.to_le_bytes());
    hasher.update(&head_slice[..n_head]);
    progress
        .bytes_hashed
        .fetch_add(n_head as u64, Ordering::Relaxed);

    Some(HeadHashOutcome {
        digest: hasher.finish(),
        is_full: false,
        hardlink_id,
    })
}

/// Tahap 2B: hanya untuk file > 16 KB yang kolisi pada (size, head_4KB).
/// Membaca 4 KB akhir (+ 4 KB tengah untuk file > 256 KB) sebelum masuk Tahap 3.
fn compute_tail_mid_hash(
    cand: &EnumCandidate,
    progress: &DuplicateScanProgress,
    buf: &mut Vec<u8>,
    hasher: &mut FastSha256Engine,
) -> Option<[u8; 32]> {
    if progress.is_cancelled() {
        return None;
    }
    let mut file = File::open(&cand.path).ok()?;
    hasher.begin();
    hasher.update(&cand.size_bytes.to_le_bytes());

    // Baca 4 KB tengah jika file > 256 KB untuk menggugurkan file dengan header+footer mirip
    if cand.size_bytes > 256 * 1024 {
        let mid_pos = (cand.size_bytes / 2).saturating_sub((TAIL_CHUNK_BYTES / 2) as u64);
        if file.seek(SeekFrom::Start(mid_pos)).is_err() {
            let _ = hasher.finish();
            return None;
        }
        let slice = &mut buf[..TAIL_CHUNK_BYTES];
        let Some(n_mid) = read_up_to(&mut file, slice) else {
            let _ = hasher.finish();
            return None;
        };
        hasher.update(&slice[..n_mid]);
        progress
            .bytes_hashed
            .fetch_add(n_mid as u64, Ordering::Relaxed);
    }

    if progress.is_cancelled() {
        let _ = hasher.finish();
        return None;
    }

    let tail_pos = cand.size_bytes.saturating_sub(TAIL_CHUNK_BYTES as u64);
    if file.seek(SeekFrom::Start(tail_pos)).is_err() {
        let _ = hasher.finish();
        return None;
    }
    let slice = &mut buf[..TAIL_CHUNK_BYTES];
    let Some(n_tail) = read_up_to(&mut file, slice) else {
        let _ = hasher.finish();
        return None;
    };
    hasher.update(&slice[..n_tail]);
    progress
        .bytes_hashed
        .fetch_add(n_tail as u64, Ordering::Relaxed);

    Some(hasher.finish())
}

/// Tahap 3: Full SHA-256 streaming dengan `FILE_FLAG_SEQUENTIAL_SCAN` + buffer 1 MB + CNG hardware.
fn compute_full_sha256(
    path: &Path,
    progress: &DuplicateScanProgress,
    buf: &mut Vec<u8>,
    hasher: &mut FastSha256Engine,
) -> Option<[u8; 32]> {
    let mut file = open_file_sequential(path)?;
    hasher.begin();
    loop {
        if progress.is_cancelled() {
            let _ = hasher.finish();
            return None;
        }
        let n = match file.read(buf) {
            Ok(n) => n,
            Err(_) => {
                let _ = hasher.finish();
                return None;
            }
        };
        if n == 0 {
            break;
        }
        hasher.update(&buf[..n]);
        progress.bytes_hashed.fetch_add(n as u64, Ordering::Relaxed);
    }
    Some(hasher.finish())
}

fn read_up_to(file: &mut File, buf: &mut [u8]) -> Option<usize> {
    let mut total = 0usize;
    while total < buf.len() {
        match file.read(&mut buf[total..]) {
            Ok(0) => break,
            Ok(n) => total += n,
            Err(_) => return None,
        }
    }
    Some(total)
}

#[inline]
fn is_dev_folder_name(name: &str) -> bool {
    name.eq_ignore_ascii_case("node_modules")
        || name.eq_ignore_ascii_case(".git")
        || name.eq_ignore_ascii_case("target")
        || name.eq_ignore_ascii_case(".venv")
        || name.eq_ignore_ascii_case("venv")
        || name.eq_ignore_ascii_case("__pycache__")
        || name.eq_ignore_ascii_case(".next")
        || name.eq_ignore_ascii_case(".nuxt")
        || name.eq_ignore_ascii_case(".gradle")
        || name.eq_ignore_ascii_case(".cache")
}

fn should_skip_dir_fast(
    dir_name: &str,
    dir_path: &Path,
    config: &DuplicateScanConfig,
    norm_whitelist: &[String],
) -> bool {
    if config.skip_dev_folders && is_dev_folder_name(dir_name) {
        return true;
    }
    if !config.skip_system_and_whitelist {
        return false;
    }
    if dir_name.eq_ignore_ascii_case("$Recycle.Bin")
        || dir_name.eq_ignore_ascii_case("System Volume Information")
    {
        return true;
    }
    // Cek cepat folder sistem root (hanya bila berada dekat root drive, mis. C:\Windows)
    if dir_name.eq_ignore_ascii_case("Windows")
        || dir_name.eq_ignore_ascii_case("Program Files")
        || dir_name.eq_ignore_ascii_case("Program Files (x86)")
    {
        let norm = normalize_windows_path(dir_path);
        let lower = norm.to_ascii_lowercase();
        if lower.len() <= 24
            && (lower.ends_with(r":\windows")
                || lower.ends_with(r":\program files")
                || lower.ends_with(r":\program files (x86)"))
        {
            return true;
        }
    }

    if !norm_whitelist.is_empty() {
        let norm = normalize_windows_path(dir_path);
        for wl_norm in norm_whitelist {
            let wl_trim = wl_norm.trim_end_matches('\\');
            if norm == *wl_norm
                || norm
                    .strip_prefix(wl_trim)
                    .map(|r| r.starts_with('\\'))
                    .unwrap_or(false)
            {
                return true;
            }
        }
    }
    false
}

/// Tahap 1 Paralel: mengekspansi subfolder tingkat atas menjadi antrean kerja,
/// lalu menjalankan worker multi-core tanpa contention lock.
fn enumerate_roots_parallel(
    roots: &[PathBuf],
    config: &DuplicateScanConfig,
    norm_whitelist: &[String],
    progress: &DuplicateScanProgress,
    worker_count: usize,
) -> (HashMap<u64, Vec<EnumCandidate>>, u64) {
    let mut top_buckets: HashMap<u64, Vec<EnumCandidate>> = HashMap::new();
    let mut work_dirs: Vec<PathBuf> = Vec::new();
    let mut top_skipped: u64 = 0;

    // Ekspansi level-1 pada setiap root untuk membagi sub-pohon ke banyak core
    for root in roots {
        if progress.is_cancelled() {
            break;
        }
        let mut lvl1_dirs = Vec::new();
        scan_single_dir_level(
            root,
            config,
            norm_whitelist,
            progress,
            &mut top_buckets,
            &mut lvl1_dirs,
            &mut top_skipped,
        );
        // Jika sub-direktori masih sedikit, ekspansi 1 level lagi agar kerja merata antar-core
        if lvl1_dirs.len() < worker_count * 2 {
            for sub in lvl1_dirs {
                if progress.is_cancelled() {
                    break;
                }
                scan_single_dir_level(
                    &sub,
                    config,
                    norm_whitelist,
                    progress,
                    &mut top_buckets,
                    &mut work_dirs,
                    &mut top_skipped,
                );
            }
        } else {
            work_dirs.extend(lvl1_dirs);
        }
    }

    if work_dirs.is_empty() || progress.is_cancelled() {
        return (top_buckets, top_skipped);
    }

    let next_idx = AtomicUsize::new(0);
    let actual_workers = worker_count.min(work_dirs.len()).max(1);
    let worker_outputs: Vec<Mutex<(HashMap<u64, Vec<EnumCandidate>>, u64)>> = (0..actual_workers)
        .map(|_| Mutex::new((HashMap::new(), 0)))
        .collect();

    std::thread::scope(|scope| {
        for slot in &worker_outputs {
            let work_ref = &work_dirs;
            let next_ref = &next_idx;
            scope.spawn(move || {
                let mut local_buckets: HashMap<u64, Vec<EnumCandidate>> = HashMap::new();
                let mut local_skipped: u64 = 0;
                let mut stack: Vec<PathBuf> = Vec::with_capacity(64);

                loop {
                    if progress.is_cancelled() {
                        break;
                    }
                    let idx = next_ref.fetch_add(1, Ordering::Relaxed);
                    if idx >= work_ref.len() {
                        break;
                    }
                    stack.push(work_ref[idx].clone());
                    while let Some(curr_dir) = stack.pop() {
                        if progress.is_cancelled() {
                            break;
                        }
                        scan_single_dir_level(
                            &curr_dir,
                            config,
                            norm_whitelist,
                            progress,
                            &mut local_buckets,
                            &mut stack,
                            &mut local_skipped,
                        );
                    }
                }

                if let Ok(mut guard) = slot.lock() {
                    *guard = (local_buckets, local_skipped);
                }
            });
        }
    });

    for m in worker_outputs {
        if let Ok((local_map, local_skip)) = m.into_inner() {
            top_skipped += local_skip;
            for (sz, mut list) in local_map {
                top_buckets.entry(sz).or_default().append(&mut list);
            }
        }
    }

    (top_buckets, top_skipped)
}

#[cfg(windows)]
fn filetime_to_unix_secs(low: u32, high: u32) -> u64 {
    const WINDOWS_EPOCH_DIFF_SECS: u64 = 11_644_473_600;
    let ticks = ((high as u64) << 32) | (low as u64);
    let secs = ticks / 10_000_000;
    secs.saturating_sub(WINDOWS_EPOCH_DIFF_SECS)
}

#[cfg(windows)]
fn scan_single_dir_level(
    curr_dir: &Path,
    config: &DuplicateScanConfig,
    norm_whitelist: &[String],
    progress: &DuplicateScanProgress,
    buckets: &mut HashMap<u64, Vec<EnumCandidate>>,
    out_subdirs: &mut Vec<PathBuf>,
    skipped_inaccessible: &mut u64,
) {
    use std::ffi::OsString;
    use std::os::windows::ffi::OsStringExt;
    use windows_sys::Win32::Foundation::INVALID_HANDLE_VALUE;
    use windows_sys::Win32::Storage::FileSystem::{
        FindClose, FindFirstFileExW, FindNextFileW, FindExInfoBasic, FindExSearchNameMatch,
        FILE_ATTRIBUTE_DIRECTORY, FILE_ATTRIBUTE_REPARSE_POINT, FIND_FIRST_EX_LARGE_FETCH,
        WIN32_FIND_DATAW,
    };

    let dir_str = curr_dir.to_string_lossy();
    let trimmed = dir_str.trim_end_matches('\\');
    let pattern = if trimmed.starts_with(r"\\?\") {
        format!("{trimmed}\\*")
    } else {
        format!(r"\\?\{trimmed}\*")
    };
    let pattern_w: Vec<u16> = pattern.encode_utf16().chain(std::iter::once(0)).collect();

    let mut data: WIN32_FIND_DATAW = unsafe { std::mem::zeroed() };
    let handle = unsafe {
        FindFirstFileExW(
            pattern_w.as_ptr(),
            FindExInfoBasic,
            (&mut data as *mut WIN32_FIND_DATAW).cast(),
            FindExSearchNameMatch,
            std::ptr::null(),
            FIND_FIRST_EX_LARGE_FETCH,
        )
    };
    if handle == INVALID_HANDLE_VALUE || handle.is_null() {
        *skipped_inaccessible += 1;
        return;
    }

    let mut local_count: u64 = 0;

    loop {
        if progress.is_cancelled() {
            break;
        }

        let name_len = data
            .cFileName
            .iter()
            .position(|&c| c == 0)
            .unwrap_or(data.cFileName.len());
        let is_dots = (name_len == 1 && data.cFileName[0] == b'.' as u16)
            || (name_len == 2
                && data.cFileName[0] == b'.' as u16
                && data.cFileName[1] == b'.' as u16);

        if !is_dots && name_len > 0 {
            let attrs = data.dwFileAttributes;
            let is_reparse = (attrs & FILE_ATTRIBUTE_REPARSE_POINT) != 0;
            let is_dir = (attrs & FILE_ATTRIBUTE_DIRECTORY) != 0;

            if !is_reparse {
                if is_dir {
                    let name_os = OsString::from_wide(&data.cFileName[..name_len]);
                    let name_str = name_os.to_string_lossy();
                    let child_path = curr_dir.join(&name_os);
                    if !should_skip_dir_fast(&name_str, &child_path, config, norm_whitelist) {
                        out_subdirs.push(child_path);
                    }
                } else {
                    local_count += 1;
                    let size_bytes =
                        ((data.nFileSizeHigh as u64) << 32) | (data.nFileSizeLow as u64);
                    if size_bytes >= config.min_size_bytes {
                        let name_os = OsString::from_wide(&data.cFileName[..name_len]);
                        let child_path = curr_dir.join(&name_os);
                        if config.category.matches_path(&child_path) {
                            let modified_secs = filetime_to_unix_secs(
                                data.ftLastWriteTime.dwLowDateTime,
                                data.ftLastWriteTime.dwHighDateTime,
                            );
                            buckets.entry(size_bytes).or_default().push(EnumCandidate {
                                name: name_os.to_string_lossy().into_owned(),
                                path: child_path,
                                size_bytes,
                                modified_secs,
                            });
                        }
                    }
                }
            }
        }

        if unsafe { FindNextFileW(handle, &mut data) } == 0 {
            break;
        }
    }

    if local_count > 0 {
        progress
            .files_scanned
            .fetch_add(local_count, Ordering::Relaxed);
    }

    unsafe {
        FindClose(handle);
    }
}

#[cfg(not(windows))]
fn scan_single_dir_level(
    curr_dir: &Path,
    config: &DuplicateScanConfig,
    norm_whitelist: &[String],
    progress: &DuplicateScanProgress,
    buckets: &mut HashMap<u64, Vec<EnumCandidate>>,
    out_subdirs: &mut Vec<PathBuf>,
    skipped_inaccessible: &mut u64,
) {
    let Ok(rd) = fs::read_dir(curr_dir) else {
        *skipped_inaccessible += 1;
        return;
    };
    let mut local_count: u64 = 0;
    for entry in rd.flatten() {
        if progress.is_cancelled() {
            break;
        }
        let p = entry.path();
        let Ok(meta) = fs::symlink_metadata(&p) else {
            continue;
        };
        if meta.file_type().is_symlink() {
            continue;
        }
        let name_str = entry.file_name().to_string_lossy().into_owned();
        if meta.is_dir() {
            if !should_skip_dir_fast(&name_str, &p, config, norm_whitelist) {
                out_subdirs.push(p);
            }
        } else if meta.is_file() {
            local_count += 1;
            let sz = meta.len();
            if sz >= config.min_size_bytes && config.category.matches_path(&p) {
                let modified_secs = meta
                    .modified()
                    .ok()
                    .and_then(|t| t.duration_since(UNIX_EPOCH).ok())
                    .map(|d| d.as_secs())
                    .unwrap_or(0);
                buckets.entry(sz).or_default().push(EnumCandidate {
                    name: name_str,
                    path: p,
                    size_bytes: sz,
                    modified_secs,
                });
            }
        }
    }
    if local_count > 0 {
        progress
            .files_scanned
            .fetch_add(local_count, Ordering::Relaxed);
    }
}

/// Membaca ID hardlink NTFS langsung dari `File` yang SUDAH terbuka di Tahap 2A (0 extra `CreateFileW`!).
#[cfg(windows)]
fn query_hardlink_from_open_file(file: &File) -> Option<(u32, u64)> {
    use std::os::windows::io::AsRawHandle;
    use windows_sys::Win32::Foundation::HANDLE;

    #[repr(C)]
    #[allow(non_snake_case)]
    struct ByHandleFileInfo {
        dwFileAttributes: u32,
        ftCreationTimeLow: u32,
        ftCreationTimeHigh: u32,
        ftLastAccessTimeLow: u32,
        ftLastAccessTimeHigh: u32,
        ftLastWriteTimeLow: u32,
        ftLastWriteTimeHigh: u32,
        dwVolumeSerialNumber: u32,
        nFileSizeHigh: u32,
        nFileSizeLow: u32,
        nNumberOfLinks: u32,
        nFileIndexHigh: u32,
        nFileIndexLow: u32,
    }

    #[link(name = "kernel32")]
    extern "system" {
        fn GetFileInformationByHandle(
            h_file: HANDLE,
            lp_file_information: *mut ByHandleFileInfo,
        ) -> i32;
    }

    let handle = file.as_raw_handle() as HANDLE;
    let mut info: ByHandleFileInfo = unsafe { std::mem::zeroed() };
    let ok = unsafe { GetFileInformationByHandle(handle, &mut info) };
    if ok != 0 && info.nNumberOfLinks > 1 {
        let idx = ((info.nFileIndexHigh as u64) << 32) | (info.nFileIndexLow as u64);
        Some((info.dwVolumeSerialNumber, idx))
    } else {
        None
    }
}

#[cfg(not(windows))]
fn query_hardlink_from_open_file(_file: &File) -> Option<(u32, u64)> {
    None
}

/// Memformat `modified_secs` (Unix timestamp) menjadi string tanggal ringkas.
pub fn format_modified_secs(secs: u64) -> String {
    if secs == 0 {
        return "-".to_owned();
    }
    let st = UNIX_EPOCH + std::time::Duration::from_secs(secs);
    crate::core::format::format_system_time(st)
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::io::Write;
    use std::time::{SystemTime, UNIX_EPOCH};

    fn make_temp_dir(tag: &str) -> PathBuf {
        let nonce = SystemTime::now()
            .duration_since(UNIX_EPOCH)
            .unwrap()
            .as_nanos();
        let dir = std::env::temp_dir().join(format!("rapidisk_dup_test_{tag}_{nonce}"));
        fs::create_dir_all(&dir).unwrap();
        dir
    }

    #[test]
    fn test_cng_hardware_sha256_matches_nist_and_software() {
        let mut engine = FastSha256Engine::new();

        // 1. Vektor kosong
        engine.begin();
        let empty = bytes_to_hex(&engine.finish());
        assert_eq!(
            empty,
            "e3b0c44298fc1c149afbf4c8996fb92427ae41e4649b934ca495991b7852b855"
        );

        // 2. Vektor "abc" (memastikan reusable handle ter-reset bersih!)
        engine.begin();
        engine.update(b"abc");
        let abc = bytes_to_hex(&engine.finish());
        assert_eq!(
            abc,
            "ba7816bf8f01cfea414140de5dae2223b00361a396177a9cb410ff61f20015ad"
        );

        // 3. Buffer 300 KB acak deterministik harus 100% identik dengan Pure Rust Sha256
        let payload: Vec<u8> = (0..300_000u32).map(|i| (i.wrapping_mul(31) & 0xFF) as u8).collect();
        engine.begin();
        engine.update(&payload[..123_456]);
        engine.update(&payload[123_456..]);
        let hw_digest = engine.finish();

        let mut soft = Sha256::new();
        soft.update(&payload);
        let soft_digest = soft.finalize_bytes();
        assert_eq!(hw_digest, soft_digest);
    }

    #[test]
    fn test_3stage_duplicate_detection_exact_and_same_size_diff_middle() {
        let root = make_temp_dir("3stage");

        // 1. Duplikat file kecil (<= 16 KB): langsung Full SHA-256
        let small_data = vec![0x42u8; 4096];
        fs::write(root.join("small_a.jpg"), &small_data).unwrap();
        fs::write(root.join("small_b.jpg"), &small_data).unwrap();

        // 2. Duplikat file besar (> 256 KB): melewati Tahap 1, 2A, 2B, dan 3
        let mut big_a = vec![0x11u8; 320 * 1024];
        big_a[50 * 1024] = 0xAA;
        fs::write(root.join("big_dup_1.bin"), &big_a).unwrap();
        fs::write(root.join("big_dup_2.bin"), &big_a).unwrap();

        // 3. Jebakan: ukuran sama, 4 KB awal, 4 KB tengah, & 4 KB akhir identik, TETAPI beda di offset 50 KB!
        // Harus ditolak oleh Tahap 3 (Full SHA-256)
        let mut big_diff_mid = big_a.clone();
        big_diff_mid[50 * 1024] = 0xBB;
        fs::write(root.join("big_diff_middle.bin"), &big_diff_mid).unwrap();

        let cfg = DuplicateScanConfig {
            roots: vec![root.clone()],
            min_size_bytes: 1,
            category: DupCategoryFilter::All,
            skip_system_and_whitelist: false,
            skip_dev_folders: false,
        };
        let res = scan_duplicates(&cfg, &[], DuplicateScanProgress::new());

        assert!(!res.was_cancelled);
        assert_eq!(res.groups.len(), 2, "Harus tepat 2 grup duplikat");
        assert_eq!(res.groups[0].file_size, 320 * 1024);
        assert_eq!(res.groups[0].files.len(), 2);
        assert_eq!(res.groups[0].wasted_bytes, 320 * 1024);
        assert!(res.groups[0]
            .files
            .iter()
            .all(|f| f.name != "big_diff_middle.bin"));

        assert_eq!(res.groups[1].file_size, 4096);
        assert_eq!(res.groups[1].files.len(), 2);

        let _ = fs::remove_dir_all(&root);
    }

    #[test]
    fn test_deduplicate_nested_roots_and_min_size_category_filter() {
        let root = make_temp_dir("nested");
        let sub = root.join("sub");
        fs::create_dir_all(&sub).unwrap();

        let deduped = deduplicate_roots(&[sub.clone(), root.clone(), sub.clone()]);
        assert_eq!(deduped.len(), 1);
        assert_eq!(
            normalize_windows_path(&deduped[0]),
            normalize_windows_path(&root)
        );

        let img_bytes = vec![0x77u8; 2048];
        fs::write(root.join("pic1.png"), &img_bytes).unwrap();
        fs::write(sub.join("pic2.png"), &img_bytes).unwrap();
        fs::write(root.join("doc1.txt"), &img_bytes).unwrap();
        fs::write(sub.join("doc2.txt"), &img_bytes).unwrap();

        let cfg = DuplicateScanConfig {
            roots: vec![root.clone(), sub.clone()],
            min_size_bytes: 1024,
            category: DupCategoryFilter::Image,
            skip_system_and_whitelist: false,
            skip_dev_folders: false,
        };
        let res = scan_duplicates(&cfg, &[], DuplicateScanProgress::new());
        assert_eq!(res.groups.len(), 1);
        assert!(res.groups[0].files.iter().all(|f| f.name.ends_with(".png")));

        let cfg_big = DuplicateScanConfig {
            roots: vec![root.clone()],
            min_size_bytes: 1024 * 1024,
            category: DupCategoryFilter::All,
            skip_system_and_whitelist: false,
            skip_dev_folders: false,
        };
        let res_big = scan_duplicates(&cfg_big, &[], DuplicateScanProgress::new());
        assert!(res_big.groups.is_empty());

        let _ = fs::remove_dir_all(&root);
    }

    #[test]
    fn test_skip_dev_folders_filter() {
        let root = make_temp_dir("devskip");
        let nm = root.join("node_modules");
        fs::create_dir_all(&nm).unwrap();
        let data = vec![0x33u8; 2048];
        fs::write(root.join("lib.js"), &data).unwrap();
        fs::write(nm.join("lib_copy.js"), &data).unwrap();

        // skip_dev_folders = true -> node_modules dilewati -> 0 grup
        let cfg_skip = DuplicateScanConfig {
            roots: vec![root.clone()],
            min_size_bytes: 1,
            category: DupCategoryFilter::All,
            skip_system_and_whitelist: false,
            skip_dev_folders: true,
        };
        let res_skip = scan_duplicates(&cfg_skip, &[], DuplicateScanProgress::new());
        assert!(res_skip.groups.is_empty());

        // skip_dev_folders = false -> node_modules ikut dipindai -> 1 grup
        let cfg_inc = DuplicateScanConfig {
            skip_dev_folders: false,
            ..cfg_skip
        };
        let res_inc = scan_duplicates(&cfg_inc, &[], DuplicateScanProgress::new());
        assert_eq!(res_inc.groups.len(), 1);

        let _ = fs::remove_dir_all(&root);
    }

    #[test]
    fn test_smart_select_rules_always_keep_one_copy() {
        let mk = |path: &str, mtime: u64, protected: bool| DuplicateFileItem {
            path: PathBuf::from(path),
            norm_path: normalize_windows_path(Path::new(path)),
            name: "x.bin".to_owned(),
            dir_display: String::new(),
            size_bytes: 1000,
            modified_secs: mtime,
            is_protected: protected,
        };

        let group = DuplicateGroup {
            id: 0,
            hash_hex: "00".repeat(32),
            file_size: 1000,
            wasted_bytes: 2000,
            files: vec![
                mk(r"D:\Deep\Nested\Folder\old.bin", 100, false),
                mk(r"D:\short.bin", 200, false),
                mk(r"D:\Mid\newest.bin", 300, false),
            ],
        };

        let sel_old = compute_smart_selection(&[group.clone()], SmartSelectRule::KeepOldest);
        assert_eq!(sel_old.len(), 2);
        assert!(!sel_old.contains(&group.files[0].norm_path));

        let sel_new = compute_smart_selection(&[group.clone()], SmartSelectRule::KeepNewest);
        assert_eq!(sel_new.len(), 2);
        assert!(!sel_new.contains(&group.files[2].norm_path));

        let sel_short =
            compute_smart_selection(&[group.clone()], SmartSelectRule::KeepShortestPath);
        assert_eq!(sel_short.len(), 2);
        assert!(!sel_short.contains(&group.files[1].norm_path));

        let mut prot_group = group;
        prot_group.files[2].is_protected = true;
        let sel_prot = compute_smart_selection(&[prot_group.clone()], SmartSelectRule::KeepOldest);
        assert!(!sel_prot.contains(&prot_group.files[2].norm_path));
        assert_eq!(sel_prot.len(), 2);
    }

    #[test]
    fn test_ntfs_hardlink_not_reported_as_duplicate() {
        let root = make_temp_dir("hardlink");
        let orig = root.join("orig.dat");
        let link = root.join("link.dat");
        {
            let mut f = File::create(&orig).unwrap();
            f.write_all(&vec![0x5Au8; 8192]).unwrap();
        }
        if fs::hard_link(&orig, &link).is_ok() {
            let cfg = DuplicateScanConfig {
                roots: vec![root.clone()],
                min_size_bytes: 1,
                category: DupCategoryFilter::All,
                skip_system_and_whitelist: false,
                skip_dev_folders: false,
            };
            let res = scan_duplicates(&cfg, &[], DuplicateScanProgress::new());
            assert!(
                res.groups.is_empty(),
                "Hardlink NTFS tidak boleh dilaporkan sebagai duplikat boros ruang"
            );
            assert!(res.hardlinks_skipped >= 1);
        }
        let _ = fs::remove_dir_all(&root);
    }

    #[test]
    fn test_duplicate_scan_cancellation_and_safe_delete() {
        let root = make_temp_dir("cancel_del");
        let wl_dir = root.join("keep_wl");
        fs::create_dir_all(&wl_dir).unwrap();

        let data = vec![0x99u8; 4096];
        let f1 = root.join("a.bin");
        let f2 = root.join("b.bin");
        let f_wl = wl_dir.join("c.bin");
        fs::write(&f1, &data).unwrap();
        fs::write(&f2, &data).unwrap();
        fs::write(&f_wl, &data).unwrap();

        let cancel_prog = DuplicateScanProgress::new();
        cancel_prog.cancel();
        let cfg = DuplicateScanConfig {
            roots: vec![root.clone()],
            min_size_bytes: 1,
            category: DupCategoryFilter::All,
            skip_system_and_whitelist: false,
            skip_dev_folders: false,
        };
        let cancelled_res = scan_duplicates(&cfg, &[], cancel_prog);
        assert!(cancelled_res.was_cancelled);

        let mut res = scan_duplicates(&cfg, &[wl_dir.clone()], DuplicateScanProgress::new());
        assert_eq!(res.groups.len(), 1);
        assert_eq!(res.groups[0].files.len(), 3);

        let report = execute_duplicate_delete(
            &[(f2.clone(), 4096), (f_wl.clone(), 4096)],
            DupDeleteMode::Permanent,
            &[wl_dir.clone()],
        );
        assert_eq!(report.deleted_paths.len(), 1);
        assert_eq!(report.failed.len(), 1);
        assert!(!f2.exists());
        assert!(f_wl.exists());

        let mut del_set = HashSet::new();
        del_set.insert(normalize_windows_path(&f2));
        res.remove_deleted_paths(&del_set);
        assert_eq!(res.groups.len(), 1);
        assert_eq!(res.groups[0].files.len(), 2);

        del_set.insert(normalize_windows_path(&f1));
        res.remove_deleted_paths(&del_set);
        assert!(res.groups.is_empty());

        let _ = fs::remove_dir_all(&root);
    }
}
