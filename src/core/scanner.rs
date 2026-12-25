use crate::core::cleaner::{file_size_on_disk, send_paths_to_recycle_bin};
use crate::core::safety::{check_delete_safety, is_reparse_point, normalize_windows_path, SafetyDecision};
use std::fs;
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicBool, AtomicU64, Ordering};
use std::sync::{Arc, Mutex};
use std::time::Instant;

/// Ambang batas default panel "File Terbesar" sesuai PRD Bagian 3.3 (> 250 MB).
pub const LARGE_FILE_THRESHOLD_BYTES: u64 = 250 * 1024 * 1024;
const MAX_LARGE_FILES: usize = 200;

#[derive(Debug, Clone)]
pub struct DiskNode {
    pub name: String,
    pub path: PathBuf,
    pub is_dir: bool,
    pub size_on_disk: u64,
    pub logical_size: u64,
    pub is_sparse: bool,
    pub file_count: u64,
    pub dir_count: u64,
    pub children: Vec<DiskNode>,
}

impl DiskNode {
    /// Menemukan node subfolder berdasarkan urutan indeks drill-down dari root.
    pub fn resolve_path_indices(&self, indices: &[usize]) -> &DiskNode {
        let mut curr = self;
        for &idx in indices {
            if let Some(child) = curr.children.get(idx) {
                curr = child;
            } else {
                break;
            }
        }
        curr
    }

    /// Menghapus node tertentu dari pohon in-memory setelah berhasil dipindahkan ke Recycle Bin
    /// dan langsung memperbarui total ukuran & jumlah file pada semua parent.
    pub fn remove_by_norm_path(&mut self, target_norm: &str) -> bool {
        if let Some(pos) = self
            .children
            .iter()
            .position(|c| normalize_windows_path(&c.path) == target_norm)
        {
            self.children.remove(pos);
            self.recompute_totals();
            return true;
        }
        for child in &mut self.children {
            if child.is_dir && child.remove_by_norm_path(target_norm) {
                self.recompute_totals();
                return true;
            }
        }
        false
    }

    fn recompute_totals(&mut self) {
        if !self.is_dir {
            return;
        }
        self.size_on_disk = self.children.iter().map(|c| c.size_on_disk).sum();
        self.logical_size = self.children.iter().map(|c| c.logical_size).sum();
        self.file_count = self
            .children
            .iter()
            .map(|c| if c.is_dir { c.file_count } else { 1 })
            .sum();
        self.dir_count = self
            .children
            .iter()
            .map(|c| if c.is_dir { 1 + c.dir_count } else { 0 })
            .sum();
        self.children
            .sort_by(|a, b| b.size_on_disk.cmp(&a.size_on_disk));
    }
}

#[derive(Debug, Clone)]
pub struct LargeFileEntry {
    pub name: String,
    pub path: PathBuf,
    pub size_on_disk: u64,
    pub logical_size: u64,
    pub is_sparse: bool,
}

#[derive(Debug, Clone)]
pub struct ScanProgress {
    pub files_scanned: Arc<AtomicU64>,
    pub dirs_scanned: Arc<AtomicU64>,
    pub bytes_scanned: Arc<AtomicU64>,
    pub skipped_reparse: Arc<AtomicU64>,
    pub cancel_flag: Arc<AtomicBool>,
}

impl ScanProgress {
    pub fn new() -> Self {
        Self {
            files_scanned: Arc::new(AtomicU64::new(0)),
            dirs_scanned: Arc::new(AtomicU64::new(0)),
            bytes_scanned: Arc::new(AtomicU64::new(0)),
            skipped_reparse: Arc::new(AtomicU64::new(0)),
            cancel_flag: Arc::new(AtomicBool::new(false)),
        }
    }

    pub fn cancel(&self) {
        self.cancel_flag.store(true, Ordering::Relaxed);
    }

    pub fn is_cancelled(&self) -> bool {
        self.cancel_flag.load(Ordering::Relaxed)
    }

    pub fn snapshot(&self) -> (u64, u64, u64, u64) {
        (
            self.files_scanned.load(Ordering::Relaxed),
            self.dirs_scanned.load(Ordering::Relaxed),
            self.bytes_scanned.load(Ordering::Relaxed),
            self.skipped_reparse.load(Ordering::Relaxed),
        )
    }
}

impl Default for ScanProgress {
    fn default() -> Self {
        Self::new()
    }
}

#[derive(Debug, Clone)]
pub struct ScanResult {
    pub root: DiskNode,
    pub large_files: Vec<LargeFileEntry>,
    pub elapsed_secs: f32,
    pub was_cancelled: bool,
    pub skipped_reparse: u64,
}

/// Memindai direktori atau drive secara paralel (multi-thread), *sparse-aware*
/// (`GetCompressedFileSizeW`), anti-junction (`FILE_ATTRIBUTE_REPARSE_POINT`), dan *cancelable*.
pub fn scan_directory_parallel(
    root_path: PathBuf,
    progress: ScanProgress,
    large_threshold: u64,
) -> Result<ScanResult, String> {
    if !root_path.exists() {
        return Err(format!("Path tidak ditemukan: {}", root_path.display()));
    }
    if !root_path.is_dir() {
        return Err(format!("Target scan harus berupa folder/drive: {}", root_path.display()));
    }

    let start = Instant::now();
    let large_collector: Arc<Mutex<Vec<LargeFileEntry>>> = Arc::new(Mutex::new(Vec::new()));

    let root_name = root_display_name(&root_path);
    if progress.is_cancelled() {
        return Ok(ScanResult {
            root: empty_dir_node(root_name, root_path),
            large_files: Vec::new(),
            elapsed_secs: start.elapsed().as_secs_f32(),
            was_cancelled: true,
            skipped_reparse: 0,
        });
    }

    let entries = fs::read_dir(&root_path)
        .map_err(|e| format!("Gagal membaca direktori {}: {e}", root_path.display()))?;

    let mut top_dirs: Vec<PathBuf> = Vec::new();
    let mut top_files: Vec<DiskNode> = Vec::new();

    for entry in entries.flatten() {
        if progress.is_cancelled() {
            break;
        }
        let path = entry.path();
        if is_reparse_point(&path) {
            progress.skipped_reparse.fetch_add(1, Ordering::Relaxed);
            continue;
        }
        let Ok(meta) = fs::symlink_metadata(&path) else {
            continue;
        };
        if meta.file_type().is_symlink() {
            progress.skipped_reparse.fetch_add(1, Ordering::Relaxed);
            continue;
        }
        if meta.is_dir() {
            top_dirs.push(path);
        } else if meta.is_file() {
            let node = build_file_node(&path, meta.len(), &progress, &large_collector, large_threshold);
            top_files.push(node);
        }
    }

    // Distribusikan pemindaian subfolder tingkat atas ke worker thread pool (maks 8 thread)
    let worker_count = std::thread::available_parallelism()
        .map(|n| n.get().clamp(2, 8))
        .unwrap_or(4)
        .min(top_dirs.len().max(1));

    let work_queue = Arc::new(Mutex::new(top_dirs));
    let dir_results: Arc<Mutex<Vec<DiskNode>>> = Arc::new(Mutex::new(Vec::new()));

    if !progress.is_cancelled() {
        std::thread::scope(|s| {
            for _ in 0..worker_count {
                let q = Arc::clone(&work_queue);
                let res = Arc::clone(&dir_results);
                let prog = progress.clone();
                let large = Arc::clone(&large_collector);
                s.spawn(move || {
                    let mut local_large = Vec::new();
                    loop {
                        if prog.is_cancelled() {
                            break;
                        }
                        let next_dir = {
                            let mut guard = q.lock().unwrap();
                            guard.pop()
                        };
                        let Some(dir_path) = next_dir else {
                            break;
                        };
                        let node = scan_subtree_recursive(
                            dir_path,
                            &prog,
                            &mut local_large,
                            large_threshold,
                        );
                        res.lock().unwrap().push(node);
                    }
                    if !local_large.is_empty() {
                        large.lock().unwrap().extend(local_large);
                    }
                });
            }
        });
    }

    let mut children = dir_results.lock().unwrap().drain(..).collect::<Vec<_>>();
    children.extend(top_files);
    children.sort_by(|a, b| b.size_on_disk.cmp(&a.size_on_disk));

    let size_on_disk: u64 = children.iter().map(|c| c.size_on_disk).sum();
    let logical_size: u64 = children.iter().map(|c| c.logical_size).sum();
    let file_count: u64 = children
        .iter()
        .map(|c| if c.is_dir { c.file_count } else { 1 })
        .sum();
    let dir_count: u64 = children
        .iter()
        .map(|c| if c.is_dir { 1 + c.dir_count } else { 0 })
        .sum();

    let mut large_files = large_collector.lock().unwrap().drain(..).collect::<Vec<_>>();
    large_files.sort_by(|a, b| b.size_on_disk.cmp(&a.size_on_disk));
    large_files.truncate(MAX_LARGE_FILES);

    let root = DiskNode {
        name: root_name,
        path: root_path,
        is_dir: true,
        size_on_disk,
        logical_size,
        is_sparse: false,
        file_count,
        dir_count,
        children,
    };

    Ok(ScanResult {
        root,
        large_files,
        elapsed_secs: start.elapsed().as_secs_f32(),
        was_cancelled: progress.is_cancelled(),
        skipped_reparse: progress.skipped_reparse.load(Ordering::Relaxed),
    })
}

fn scan_subtree_recursive(
    dir_path: PathBuf,
    progress: &ScanProgress,
    local_large: &mut Vec<LargeFileEntry>,
    large_threshold: u64,
) -> DiskNode {
    progress.dirs_scanned.fetch_add(1, Ordering::Relaxed);
    let name = root_display_name(&dir_path);
    let mut children = Vec::new();
    let mut size_on_disk: u64 = 0;
    let mut logical_size: u64 = 0;
    let mut file_count: u64 = 0;
    let mut dir_count: u64 = 0;

    if let Ok(entries) = fs::read_dir(&dir_path) {
        for entry in entries.flatten() {
            if progress.is_cancelled() {
                break;
            }
            let path = entry.path();
            if is_reparse_point(&path) {
                progress.skipped_reparse.fetch_add(1, Ordering::Relaxed);
                continue;
            }
            let Ok(meta) = fs::symlink_metadata(&path) else {
                continue;
            };
            if meta.file_type().is_symlink() {
                progress.skipped_reparse.fetch_add(1, Ordering::Relaxed);
                continue;
            }
            if meta.is_dir() {
                let child = scan_subtree_recursive(path, progress, local_large, large_threshold);
                size_on_disk = size_on_disk.saturating_add(child.size_on_disk);
                logical_size = logical_size.saturating_add(child.logical_size);
                file_count = file_count.saturating_add(child.file_count);
                dir_count = dir_count.saturating_add(1 + child.dir_count);
                children.push(child);
            } else if meta.is_file() {
                let log_sz = meta.len();
                let phys_sz = file_size_on_disk(&path, log_sz);
                let sparse = is_sparse_file(phys_sz, log_sz);
                let fname = root_display_name(&path);

                progress.files_scanned.fetch_add(1, Ordering::Relaxed);
                progress.bytes_scanned.fetch_add(phys_sz, Ordering::Relaxed);

                if phys_sz >= large_threshold {
                    local_large.push(LargeFileEntry {
                        name: fname.clone(),
                        path: path.clone(),
                        size_on_disk: phys_sz,
                        logical_size: log_sz,
                        is_sparse: sparse,
                    });
                }

                size_on_disk = size_on_disk.saturating_add(phys_sz);
                logical_size = logical_size.saturating_add(log_sz);
                file_count += 1;

                children.push(DiskNode {
                    name: fname,
                    path,
                    is_dir: false,
                    size_on_disk: phys_sz,
                    logical_size: log_sz,
                    is_sparse: sparse,
                    file_count: 1,
                    dir_count: 0,
                    children: Vec::new(),
                });
            }
        }
    }

    children.sort_by(|a, b| b.size_on_disk.cmp(&a.size_on_disk));

    DiskNode {
        name,
        path: dir_path,
        is_dir: true,
        size_on_disk,
        logical_size,
        is_sparse: false,
        file_count,
        dir_count,
        children,
    }
}

fn build_file_node(
    path: &Path,
    logical_size: u64,
    progress: &ScanProgress,
    large_collector: &Arc<Mutex<Vec<LargeFileEntry>>>,
    large_threshold: u64,
) -> DiskNode {
    let size_on_disk = file_size_on_disk(path, logical_size);
    let sparse = is_sparse_file(size_on_disk, logical_size);
    let name = root_display_name(path);

    progress.files_scanned.fetch_add(1, Ordering::Relaxed);
    progress.bytes_scanned.fetch_add(size_on_disk, Ordering::Relaxed);

    if size_on_disk >= large_threshold {
        large_collector.lock().unwrap().push(LargeFileEntry {
            name: name.clone(),
            path: path.to_path_buf(),
            size_on_disk,
            logical_size,
            is_sparse: sparse,
        });
    }

    DiskNode {
        name,
        path: path.to_path_buf(),
        is_dir: false,
        size_on_disk,
        logical_size,
        is_sparse: sparse,
        file_count: 1,
        dir_count: 0,
        children: Vec::new(),
    }
}

/// Menandai file sebagai `[Sparse]` jika ukuran logis jauh lebih besar dari ukuran fisik di disk
/// (mis. `userdata.img` Google Play Games 512 GB yang secara fisik hanya memakan beberapa GB).
pub fn is_sparse_file(size_on_disk: u64, logical_size: u64) -> bool {
    logical_size >= 64 * 1024 && size_on_disk < logical_size.saturating_sub(logical_size / 5)
}

fn root_display_name(path: &Path) -> String {
    path.file_name()
        .map(|n| n.to_string_lossy().into_owned())
        .filter(|s| !s.is_empty())
        .unwrap_or_else(|| path.display().to_string())
}

fn empty_dir_node(name: String, path: PathBuf) -> DiskNode {
    DiskNode {
        name,
        path,
        is_dir: true,
        size_on_disk: 0,
        logical_size: 0,
        is_sparse: false,
        file_count: 0,
        dir_count: 0,
        children: Vec::new(),
    }
}

/// Menghapus 1 file/folder dari Tab Analisis Disk ke Recycle Bin dengan proteksi penuh `safety`.
pub fn delete_item_to_recycle_bin(path: &Path, whitelist: &[PathBuf]) -> Result<(), String> {
    match check_delete_safety(path, whitelist) {
        SafetyDecision::Allowed => {}
        SafetyDecision::DeniedProtected(reason) => return Err(reason),
        SafetyDecision::DeniedWhitelist(reason) => return Err(reason),
        SafetyDecision::SkippedReparsePoint => {
            return Err("Reparse point / junction tidak boleh dihapus demi keamanan.".to_owned());
        }
    }
    send_paths_to_recycle_bin(&[path])
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::time::{SystemTime, UNIX_EPOCH};

    fn make_temp_scan_dir(tag: &str) -> PathBuf {
        let nanos = SystemTime::now()
            .duration_since(UNIX_EPOCH)
            .unwrap()
            .as_nanos();
        let dir = std::env::temp_dir().join(format!("rapidisk_scan_{tag}_{nanos}"));
        fs::create_dir_all(&dir).unwrap();
        dir
    }

    #[test]
    fn test_parallel_scan_tree_sorting_and_large_files() {
        let root = make_temp_scan_dir("tree");
        let dir_small = root.join("small_dir");
        let dir_big = root.join("big_dir");
        fs::create_dir_all(&dir_small).unwrap();
        fs::create_dir_all(&dir_big).unwrap();

        fs::write(dir_small.join("a.bin"), vec![1u8; 4096]).unwrap();
        fs::write(dir_big.join("big.bin"), vec![2u8; 32_768]).unwrap();
        fs::write(dir_big.join("mid.bin"), vec![3u8; 8192]).unwrap();

        let prog = ScanProgress::new();
        let res = scan_directory_parallel(root.clone(), prog, 16_384).unwrap();

        assert!(!res.was_cancelled);
        assert_eq!(res.root.file_count, 3);
        assert_eq!(res.root.dir_count, 2);
        assert_eq!(res.root.children.len(), 2);
        assert_eq!(res.root.children[0].name, "big_dir");
        assert_eq!(res.root.children[1].name, "small_dir");
        assert_eq!(res.large_files.len(), 1);
        assert_eq!(res.large_files[0].name, "big.bin");

        let _ = fs::remove_dir_all(&root);
    }

    #[test]
    fn test_scanner_respects_cancel_flag() {
        let root = make_temp_scan_dir("cancel");
        fs::write(root.join("file.bin"), vec![0u8; 4096]).unwrap();

        let prog = ScanProgress::new();
        prog.cancel();

        let res = scan_directory_parallel(root.clone(), prog, LARGE_FILE_THRESHOLD_BYTES).unwrap();
        assert!(res.was_cancelled);
        assert_eq!(res.root.file_count, 0);

        let _ = fs::remove_dir_all(&root);
    }

    #[test]
    fn test_analyzer_delete_blocks_protected_and_whitelist() {
        assert!(delete_item_to_recycle_bin(Path::new(r"C:\Windows\System32"), &[]).is_err());
        let wl = vec![PathBuf::from(r"C:\Users\User\AppData\Local\Temp\ProtectedDir")];
        assert!(delete_item_to_recycle_bin(
            Path::new(r"C:\Users\User\AppData\Local\Temp\ProtectedDir\file.tmp"),
            &wl
        )
        .is_err());
    }

    #[test]
    fn test_sparse_detection() {
        // 512 GB logical, 12 GB physical -> sparse!
        assert!(is_sparse_file(12 * 1024 * 1024 * 1024, 512 * 1024 * 1024 * 1024));
        // Normal file -> not sparse
        assert!(!is_sparse_file(4096, 4096));
        assert!(!is_sparse_file(100 * 1024 * 1024, 100 * 1024 * 1024));
    }
}
