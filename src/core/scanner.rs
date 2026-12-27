use crate::core::cleaner::{file_size_on_disk, send_paths_to_recycle_bin};
use crate::core::safety::{check_delete_safety, normalize_windows_path, SafetyDecision};
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicBool, AtomicU64, Ordering};
use std::sync::{Arc, Mutex};
use std::time::Instant;

/// Ambang batas default panel "File Terbesar" sesuai PRD Bagian 3.3 (> 250 MB).
pub const LARGE_FILE_THRESHOLD_BYTES: u64 = 250 * 1024 * 1024;
pub const MAX_LARGE_FILES: usize = 200;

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

    /// Mencari urutan indeks drill-down terbaru untuk folder/node berdasarkan path ternormalisasi.
    /// Penting agar posisi folder tetap sama meskipun urutan `children` berubah setelah pengurutan ulang.
    pub fn find_indices_by_norm_path(&self, target_norm: &str) -> Option<Vec<usize>> {
        let self_norm = normalize_windows_path(&self.path);
        if self_norm == target_norm {
            return Some(Vec::new());
        }
        if !self.is_dir {
            return None;
        }
        for (idx, child) in self.children.iter().enumerate() {
            let child_norm = normalize_windows_path(&child.path);
            if child_norm == target_norm {
                return Some(vec![idx]);
            }
            if child.is_dir {
                let prefix = child_norm.trim_end_matches('\\');
                let is_ancestor = target_norm
                    .strip_prefix(prefix)
                    .map(|rest| rest.starts_with('\\'))
                    .unwrap_or(false);
                if is_ancestor {
                    if let Some(mut sub) = child.find_indices_by_norm_path(target_norm) {
                        let mut out = Vec::with_capacity(1 + sub.len());
                        out.push(idx);
                        out.append(&mut sub);
                        return Some(out);
                    }
                }
            }
        }
        None
    }

    /// Mengganti satu subfolder secara *in-place* berdasarkan path ternormalisasi,
    /// lalu otomatis menghitung ulang total & mengurutkan seluruh folder induk hingga root.
    pub fn replace_subtree_by_norm_path(
        &mut self,
        target_norm: &str,
        replacement: DiskNode,
    ) -> bool {
        let mut slot = Some(replacement);
        self.replace_subtree_inner(target_norm, &mut slot)
    }

    fn replace_subtree_inner(
        &mut self,
        target_norm: &str,
        replacement: &mut Option<DiskNode>,
    ) -> bool {
        if normalize_windows_path(&self.path) == target_norm {
            if let Some(node) = replacement.take() {
                *self = node;
            }
            return true;
        }
        if !self.is_dir {
            return false;
        }
        for child in &mut self.children {
            let child_norm = normalize_windows_path(&child.path);
            if child_norm == target_norm {
                if let Some(node) = replacement.take() {
                    *child = node;
                }
                self.recompute_totals();
                return true;
            }
            if child.is_dir {
                let prefix = child_norm.trim_end_matches('\\');
                let is_ancestor = target_norm
                    .strip_prefix(prefix)
                    .map(|rest| rest.starts_with('\\'))
                    .unwrap_or(false);
                if is_ancestor && child.replace_subtree_inner(target_norm, replacement) {
                    self.recompute_totals();
                    return true;
                }
            }
        }
        false
    }

    /// Menyusun ulang daftar file terbesar (>= `threshold`) dari pohon in-memory.
    pub fn collect_large_files(&self, threshold: u64, limit: usize) -> Vec<LargeFileEntry> {
        let mut out = Vec::new();
        self.collect_large_files_inner(threshold, &mut out);
        out.sort_by(|a, b| b.size_on_disk.cmp(&a.size_on_disk));
        out.truncate(limit);
        out
    }

    fn collect_large_files_inner(&self, threshold: u64, out: &mut Vec<LargeFileEntry>) {
        if !self.is_dir {
            if self.size_on_disk >= threshold {
                out.push(LargeFileEntry {
                    name: self.name.clone(),
                    path: self.path.clone(),
                    size_on_disk: self.size_on_disk,
                    logical_size: self.logical_size,
                    is_sparse: self.is_sparse,
                });
            }
            return;
        }
        // Optimasi pruning: jika seluruh folder < threshold, tidak mungkin ada file >= threshold di dalamnya
        if self.size_on_disk < threshold {
            return;
        }
        for child in &self.children {
            child.collect_large_files_inner(threshold, out);
        }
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

    /// Mengumpulkan seluruh file (tanpa folder) secara rekursif dari node ini ke bawah,
    /// lengkap dengan path relatif subfolder (`rel_dir`) terhadap node aktif.
    #[cfg(test)]
    pub fn collect_all_files_flat(&self) -> Vec<FlatFileEntry> {
        self.collect_files_flat_filtered(|_, _| true).0
    }

    /// Mengumpulkan file secara rekursif dalam 1 lintasan (*single-pass*) dengan penyaringan
    /// langsung sebelum alokasi `FlatFileEntry`, dan berbagi `Arc<str>` untuk `rel_dir`
    /// antar-file dalam folder yang sama guna menghemat RAM secara signifikan.
    /// Mengembalikan `(entri_cocok, total_semua_file_dalam_scope)`.
    pub fn collect_files_flat_filtered<F>(&self, mut predicate: F) -> (Vec<FlatFileEntry>, usize)
    where
        F: FnMut(&DiskNode, &str) -> bool,
    {
        let mut out = Vec::new();
        let mut total_files = 0usize;
        let root_rel: Arc<str> = Arc::from("");
        self.collect_files_flat_inner(&root_rel, &mut predicate, &mut out, &mut total_files);
        (out, total_files)
    }

    fn collect_files_flat_inner<F>(
        &self,
        rel_prefix: &Arc<str>,
        predicate: &mut F,
        out: &mut Vec<FlatFileEntry>,
        total_files: &mut usize,
    ) where
        F: FnMut(&DiskNode, &str) -> bool,
    {
        if !self.is_dir {
            *total_files += 1;
            if predicate(self, rel_prefix.as_ref()) {
                out.push(FlatFileEntry {
                    name: self.name.clone(),
                    path: self.path.clone(),
                    rel_dir: Arc::clone(rel_prefix),
                    size_on_disk: self.size_on_disk,
                    logical_size: self.logical_size,
                    is_sparse: self.is_sparse,
                });
            }
            return;
        }
        for child in &self.children {
            if child.is_dir {
                let next_rel: Arc<str> = if rel_prefix.is_empty() {
                    Arc::from(format!("{}\\", child.name))
                } else {
                    Arc::from(format!("{}{}\\", rel_prefix, child.name))
                };
                child.collect_files_flat_inner(&next_rel, predicate, out, total_files);
            } else {
                *total_files += 1;
                if predicate(child, rel_prefix.as_ref()) {
                    out.push(FlatFileEntry {
                        name: child.name.clone(),
                        path: child.path.clone(),
                        rel_dir: Arc::clone(rel_prefix),
                        size_on_disk: child.size_on_disk,
                        logical_size: child.logical_size,
                        is_sparse: child.is_sparse,
                    });
                }
            }
        }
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
pub struct FlatFileEntry {
    pub name: String,
    pub path: PathBuf,
    /// Path relatif subfolder terhadap folder aktif (kosong bila langsung di folder aktif),
    /// dibagikan lewat `Arc<str>` untuk seluruh file di dalam subfolder yang sama.
    pub rel_dir: Arc<str>,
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
    pub scanned_at: Instant,
}

/// Hasil pembacaan cepat 1 direktori (tanpa syscall ekstra per file).
struct FastDirEntries {
    subdirs: Vec<PathBuf>,
    files: Vec<DiskNode>,
    skipped_reparse: u64,
}

/// Memindai direktori atau drive secara paralel (multi-core fan-out kedalaman 2),
/// menggunakan Win32 `FindFirstFileExW` (`FIND_FIRST_EX_LARGE_FETCH`), *sparse-aware*,
/// anti-junction (`FILE_ATTRIBUTE_REPARSE_POINT`), dan *cancelable*.
pub fn scan_directory_parallel(
    root_path: PathBuf,
    progress: ScanProgress,
    large_threshold: u64,
) -> Result<ScanResult, String> {
    if !root_path.exists() {
        return Err(format!("Path tidak ditemukan: {}", root_path.display()));
    }
    if !root_path.is_dir() {
        return Err(format!(
            "Target scan harus berupa folder/drive: {}",
            root_path.display()
        ));
    }

    let start = Instant::now();
    let root_name = root_display_name(&root_path);
    if progress.is_cancelled() {
        return Ok(ScanResult {
            root: empty_dir_node(root_name, root_path),
            large_files: Vec::new(),
            elapsed_secs: start.elapsed().as_secs_f32(),
            was_cancelled: true,
            skipped_reparse: 0,
            scanned_at: Instant::now(),
        });
    }

    let top = read_dir_fast(&root_path, &progress)
        .ok_or_else(|| format!("Gagal membaca direktori {}", root_path.display()))?;
    if top.skipped_reparse > 0 {
        progress
            .skipped_reparse
            .fetch_add(top.skipped_reparse, Ordering::Relaxed);
    }

    // Fan-out kedalaman 2: expand setiap folder tingkat-1 satu level agar folder raksasa
    // (seperti `C:\Users` atau `C:\Windows`) dibagi rata ke seluruh core CPU.
    struct Level1Bucket {
        path: PathBuf,
        name: String,
        direct_files: Vec<DiskNode>,
        sub_results: Mutex<Vec<DiskNode>>,
    }

    let mut buckets: Vec<Arc<Level1Bucket>> = Vec::with_capacity(top.subdirs.len());
    let mut work_items: Vec<(usize, PathBuf)> = Vec::new();

    for l1_path in top.subdirs {
        if progress.is_cancelled() {
            break;
        }
        progress.dirs_scanned.fetch_add(1, Ordering::Relaxed);
        let l1_idx = buckets.len();
        let l1_name = root_display_name(&l1_path);

        if let Some(l1_entries) = read_dir_fast(&l1_path, &progress) {
            if l1_entries.skipped_reparse > 0 {
                progress
                    .skipped_reparse
                    .fetch_add(l1_entries.skipped_reparse, Ordering::Relaxed);
            }
            for l2_dir in l1_entries.subdirs {
                work_items.push((l1_idx, l2_dir));
            }
            buckets.push(Arc::new(Level1Bucket {
                path: l1_path,
                name: l1_name,
                direct_files: l1_entries.files,
                sub_results: Mutex::new(Vec::new()),
            }));
        } else {
            buckets.push(Arc::new(Level1Bucket {
                path: l1_path,
                name: l1_name,
                direct_files: Vec::new(),
                sub_results: Mutex::new(Vec::new()),
            }));
        }
    }

    let worker_count = std::thread::available_parallelism()
        .map(|n| n.get().clamp(2, 8))
        .unwrap_or(4)
        .min(work_items.len().max(1));

    let work_queue = Arc::new(Mutex::new(work_items));

    if !progress.is_cancelled() && !work_queue.lock().unwrap().is_empty() {
        std::thread::scope(|s| {
            for _ in 0..worker_count {
                let q = Arc::clone(&work_queue);
                let prog = progress.clone();
                let buckets_ref = &buckets;
                s.spawn(move || loop {
                    if prog.is_cancelled() {
                        break;
                    }
                    let next_item = {
                        let mut guard = q.lock().unwrap();
                        guard.pop()
                    };
                    let Some((bucket_idx, dir_path)) = next_item else {
                        break;
                    };
                    let node = scan_subtree_recursive(dir_path, &prog);
                    buckets_ref[bucket_idx].sub_results.lock().unwrap().push(node);
                });
            }
        });
    }

    // Rakit kembali setiap folder tingkat-1
    let mut children: Vec<DiskNode> = Vec::with_capacity(buckets.len() + top.files.len());
    for bucket_arc in buckets {
        let mut l1_children = bucket_arc
            .sub_results
            .lock()
            .unwrap()
            .drain(..)
            .collect::<Vec<_>>();
        l1_children.extend(bucket_arc.direct_files.iter().cloned());
        l1_children.sort_by(|a, b| b.size_on_disk.cmp(&a.size_on_disk));
        if l1_children.capacity() > l1_children.len() + 8 {
            l1_children.shrink_to_fit();
        }

        let size_on_disk: u64 = l1_children.iter().map(|c| c.size_on_disk).sum();
        let logical_size: u64 = l1_children.iter().map(|c| c.logical_size).sum();
        let file_count: u64 = l1_children
            .iter()
            .map(|c| if c.is_dir { c.file_count } else { 1 })
            .sum();
        let dir_count: u64 = l1_children
            .iter()
            .map(|c| if c.is_dir { 1 + c.dir_count } else { 0 })
            .sum();

        children.push(DiskNode {
            name: bucket_arc.name.clone(),
            path: bucket_arc.path.clone(),
            is_dir: true,
            size_on_disk,
            logical_size,
            is_sparse: false,
            file_count,
            dir_count,
            children: l1_children,
        });
    }

    children.extend(top.files);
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

    let large_files = root.collect_large_files(large_threshold, MAX_LARGE_FILES);

    Ok(ScanResult {
        root,
        large_files,
        elapsed_secs: start.elapsed().as_secs_f32(),
        was_cancelled: progress.is_cancelled(),
        skipped_reparse: progress.skipped_reparse.load(Ordering::Relaxed),
        scanned_at: Instant::now(),
    })
}

fn scan_subtree_recursive(dir_path: PathBuf, progress: &ScanProgress) -> DiskNode {
    progress.dirs_scanned.fetch_add(1, Ordering::Relaxed);
    let name = root_display_name(&dir_path);
    let mut children = Vec::new();
    let mut size_on_disk: u64 = 0;
    let mut logical_size: u64 = 0;
    let mut file_count: u64 = 0;
    let mut dir_count: u64 = 0;

    if let Some(entries) = read_dir_fast(&dir_path, progress) {
        if entries.skipped_reparse > 0 {
            progress
                .skipped_reparse
                .fetch_add(entries.skipped_reparse, Ordering::Relaxed);
        }

        for file_node in entries.files {
            size_on_disk = size_on_disk.saturating_add(file_node.size_on_disk);
            logical_size = logical_size.saturating_add(file_node.logical_size);
            file_count += 1;
            children.push(file_node);
        }

        for sub_dir in entries.subdirs {
            if progress.is_cancelled() {
                break;
            }
            let child = scan_subtree_recursive(sub_dir, progress);
            size_on_disk = size_on_disk.saturating_add(child.size_on_disk);
            logical_size = logical_size.saturating_add(child.logical_size);
            file_count = file_count.saturating_add(child.file_count);
            dir_count = dir_count.saturating_add(1 + child.dir_count);
            children.push(child);
        }
    }

    children.sort_by(|a, b| b.size_on_disk.cmp(&a.size_on_disk));
    if children.capacity() > children.len() + 8 {
        children.shrink_to_fit();
    }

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

/// Enumerator cepat native Windows menggunakan `FindFirstFileExW` (`FindExInfoBasic` +
/// `FIND_FIRST_EX_LARGE_FETCH`) dan dukungan long-path (`\\?\`).
/// Memangkas ~99,5% syscall dengan hanya memanggil `GetCompressedFileSizeW` untuk berkas
/// yang memiliki atribut `SPARSE`, `COMPRESSED`, `OFFLINE`, atau `RECALL_ON_DATA_ACCESS`.
#[cfg(windows)]
fn read_dir_fast(dir_path: &Path, progress: &ScanProgress) -> Option<FastDirEntries> {
    use std::ffi::OsString;
    use std::os::windows::ffi::OsStringExt;
    use windows_sys::Win32::Foundation::INVALID_HANDLE_VALUE;
    use windows_sys::Win32::Storage::FileSystem::{
        FindClose, FindExInfoBasic, FindExSearchNameMatch, FindFirstFileExW, FindNextFileW,
        FILE_ATTRIBUTE_COMPRESSED, FILE_ATTRIBUTE_DIRECTORY, FILE_ATTRIBUTE_OFFLINE,
        FILE_ATTRIBUTE_RECALL_ON_DATA_ACCESS, FILE_ATTRIBUTE_REPARSE_POINT,
        FILE_ATTRIBUTE_SPARSE_FILE, FIND_FIRST_EX_LARGE_FETCH, WIN32_FIND_DATAW,
    };

    const SPECIAL_SIZE_ATTRS: u32 = FILE_ATTRIBUTE_SPARSE_FILE
        | FILE_ATTRIBUTE_COMPRESSED
        | FILE_ATTRIBUTE_OFFLINE
        | FILE_ATTRIBUTE_RECALL_ON_DATA_ACCESS;

    // Susun wildcard pencarian dengan prefix long-path `\\?\` agar folder sangat dalam (> 260 char) aman
    let pattern_wide = build_win32_search_pattern(dir_path);

    let mut find_data: WIN32_FIND_DATAW = unsafe { std::mem::zeroed() };
    let handle = unsafe {
        FindFirstFileExW(
            pattern_wide.as_ptr(),
            FindExInfoBasic,
            (&mut find_data as *mut WIN32_FIND_DATAW).cast(),
            FindExSearchNameMatch,
            std::ptr::null(),
            FIND_FIRST_EX_LARGE_FETCH,
        )
    };

    if handle == INVALID_HANDLE_VALUE || handle.is_null() {
        return None;
    }

    let mut subdirs = Vec::new();
    let mut files = Vec::new();
    let mut skipped_reparse = 0u64;
    let mut local_files = 0u64;
    let mut local_bytes = 0u64;

    loop {
        if progress.is_cancelled() {
            break;
        }

        let name_len = find_data
            .cFileName
            .iter()
            .position(|&c| c == 0)
            .unwrap_or(find_data.cFileName.len());
        let name_slice = &find_data.cFileName[..name_len];

        // Lewati entri "." dan ".." tanpa alokasi String
        let is_dot = name_slice == [b'.' as u16] || name_slice == [b'.' as u16, b'.' as u16];
        if !is_dot && !name_slice.is_empty() {
            let attrs = find_data.dwFileAttributes;
            if (attrs & FILE_ATTRIBUTE_REPARSE_POINT) != 0 {
                skipped_reparse += 1;
            } else {
                let os_name = OsString::from_wide(name_slice);
                let child_path = dir_path.join(&os_name);

                if (attrs & FILE_ATTRIBUTE_DIRECTORY) != 0 {
                    subdirs.push(child_path);
                } else {
                    let log_sz =
                        ((find_data.nFileSizeHigh as u64) << 32) | (find_data.nFileSizeLow as u64);
                    let phys_sz = if (attrs & SPECIAL_SIZE_ATTRS) != 0 {
                        // Hanya file sparse/compressed/cloud yang perlu query ukuran fisik terkompresi
                        let query_path = to_long_path_if_needed(&child_path);
                        file_size_on_disk(&query_path, log_sz)
                    } else {
                        log_sz
                    };
                    let sparse = is_sparse_file(phys_sz, log_sz);
                    let fname = os_name.to_string_lossy().into_owned();

                    local_files += 1;
                    local_bytes = local_bytes.saturating_add(phys_sz);

                    files.push(DiskNode {
                        name: fname,
                        path: child_path,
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

        let has_next = unsafe { FindNextFileW(handle, &mut find_data) };
        if has_next == 0 {
            break;
        }
    }

    unsafe {
        FindClose(handle);
    }

    // Batch update atomic counter per direktori (mengurangi contention lintas core)
    if local_files > 0 {
        progress.files_scanned.fetch_add(local_files, Ordering::Relaxed);
        progress.bytes_scanned.fetch_add(local_bytes, Ordering::Relaxed);
    }

    Some(FastDirEntries {
        subdirs,
        files,
        skipped_reparse,
    })
}

#[cfg(windows)]
fn build_win32_search_pattern(dir_path: &Path) -> Vec<u16> {
    use std::os::windows::ffi::OsStrExt;
    let raw = dir_path.to_string_lossy();
    let normalized = raw.replace('/', r"\");
    let mut base = if normalized.starts_with(r"\\?\") {
        normalized
    } else if let Some(unc) = normalized.strip_prefix(r"\\") {
        format!(r"\\?\UNC\{unc}")
    } else {
        format!(r"\\?\{normalized}")
    };
    if !base.ends_with('\\') {
        base.push('\\');
    }
    base.push('*');
    std::ffi::OsStr::new(&base)
        .encode_wide()
        .chain(std::iter::once(0))
        .collect()
}

#[cfg(windows)]
fn to_long_path_if_needed(path: &Path) -> PathBuf {
    let s = path.to_string_lossy();
    if s.len() >= 240 && !s.starts_with(r"\\?\") {
        if let Some(unc) = s.strip_prefix(r"\\") {
            PathBuf::from(format!(r"\\?\UNC\{unc}"))
        } else {
            PathBuf::from(format!(r"\\?\{s}"))
        }
    } else {
        path.to_path_buf()
    }
}

#[cfg(not(windows))]
fn read_dir_fast(dir_path: &Path, progress: &ScanProgress) -> Option<FastDirEntries> {
    use crate::core::safety::is_reparse_point;
    let entries = std::fs::read_dir(dir_path).ok()?;
    let mut subdirs = Vec::new();
    let mut files = Vec::new();
    let mut skipped_reparse = 0u64;

    for entry in entries.flatten() {
        if progress.is_cancelled() {
            break;
        }
        let path = entry.path();
        if is_reparse_point(&path) {
            skipped_reparse += 1;
            continue;
        }
        let Ok(meta) = std::fs::symlink_metadata(&path) else {
            continue;
        };
        if meta.file_type().is_symlink() {
            skipped_reparse += 1;
            continue;
        }
        if meta.is_dir() {
            subdirs.push(path);
        } else if meta.is_file() {
            let sz = meta.len();
            progress.files_scanned.fetch_add(1, Ordering::Relaxed);
            progress.bytes_scanned.fetch_add(sz, Ordering::Relaxed);
            files.push(DiskNode {
                name: root_display_name(&path),
                path,
                is_dir: false,
                size_on_disk: sz,
                logical_size: sz,
                is_sparse: false,
                file_count: 1,
                dir_count: 0,
                children: Vec::new(),
            });
        }
    }

    Some(FastDirEntries {
        subdirs,
        files,
        skipped_reparse,
    })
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
    use std::fs;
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
        let deep = dir_big.join("lvl2").join("lvl3");
        fs::create_dir_all(&dir_small).unwrap();
        fs::create_dir_all(&deep).unwrap();

        fs::write(dir_small.join("a.bin"), vec![1u8; 4096]).unwrap();
        fs::write(dir_big.join("big.bin"), vec![2u8; 32_768]).unwrap();
        fs::write(deep.join("deep.bin"), vec![3u8; 8192]).unwrap();

        let prog = ScanProgress::new();
        let res = scan_directory_parallel(root.clone(), prog, 16_384).unwrap();

        assert!(!res.was_cancelled);
        assert_eq!(res.root.file_count, 3);
        assert_eq!(res.root.dir_count, 4); // small_dir, big_dir, lvl2, lvl3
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
        assert!(is_sparse_file(
            12 * 1024 * 1024 * 1024,
            512 * 1024 * 1024 * 1024
        ));
        assert!(!is_sparse_file(4096, 4096));
        assert!(!is_sparse_file(100 * 1024 * 1024, 100 * 1024 * 1024));
    }

    #[test]
    fn test_remove_and_resort_keeps_same_folder_via_path_lookup() {
        let root_path = PathBuf::from(r"F:\TestRoot");
        let dir_a = root_path.join("FolderA");
        let dir_b = root_path.join("FolderB");
        let big_file = dir_a.join("huge.mp4");
        let small_file = dir_a.join("keep.txt");

        let mut root = DiskNode {
            name: "TestRoot".to_owned(),
            path: root_path.clone(),
            is_dir: true,
            size_on_disk: 160,
            logical_size: 160,
            is_sparse: false,
            file_count: 3,
            dir_count: 2,
            children: vec![
                DiskNode {
                    name: "FolderA".to_owned(),
                    path: dir_a.clone(),
                    is_dir: true,
                    size_on_disk: 110,
                    logical_size: 110,
                    is_sparse: false,
                    file_count: 2,
                    dir_count: 0,
                    children: vec![
                        DiskNode {
                            name: "huge.mp4".to_owned(),
                            path: big_file.clone(),
                            is_dir: false,
                            size_on_disk: 100,
                            logical_size: 100,
                            is_sparse: false,
                            file_count: 1,
                            dir_count: 0,
                            children: vec![],
                        },
                        DiskNode {
                            name: "keep.txt".to_owned(),
                            path: small_file,
                            is_dir: false,
                            size_on_disk: 10,
                            logical_size: 10,
                            is_sparse: false,
                            file_count: 1,
                            dir_count: 0,
                            children: vec![],
                        },
                    ],
                },
                DiskNode {
                    name: "FolderB".to_owned(),
                    path: dir_b.clone(),
                    is_dir: true,
                    size_on_disk: 50,
                    logical_size: 50,
                    is_sparse: false,
                    file_count: 1,
                    dir_count: 0,
                    children: vec![DiskNode {
                        name: "other.bin".to_owned(),
                        path: dir_b.join("other.bin"),
                        is_dir: false,
                        size_on_disk: 50,
                        logical_size: 50,
                        is_sparse: false,
                        file_count: 1,
                        dir_count: 0,
                        children: vec![],
                    }],
                },
            ],
        };

        assert_eq!(root.resolve_path_indices(&[0]).name, "FolderA");
        assert!(root.remove_by_norm_path(&normalize_windows_path(&big_file)));
        assert_eq!(root.children[0].name, "FolderB");
        assert_eq!(root.children[1].name, "FolderA");

        let updated = root
            .find_indices_by_norm_path(&normalize_windows_path(&dir_a))
            .expect("FolderA harus tetap ditemukan");
        assert_eq!(updated, vec![1]);
        assert_eq!(root.resolve_path_indices(&updated).name, "FolderA");
    }

    #[test]
    fn test_replace_subtree_in_place_recomputes_ancestors_and_large_files() {
        let root = make_temp_scan_dir("inplace");
        let sub_a = root.join("SubA");
        let sub_b = root.join("SubB");
        fs::create_dir_all(&sub_a).unwrap();
        fs::create_dir_all(&sub_b).unwrap();

        fs::write(sub_a.join("a1.bin"), vec![1u8; 4096]).unwrap();
        fs::write(sub_b.join("b1.bin"), vec![2u8; 20_480]).unwrap();

        let mut full = scan_directory_parallel(root.clone(), ScanProgress::new(), 16_384).unwrap();
        assert_eq!(full.root.children[0].name, "SubB");
        assert_eq!(full.large_files.len(), 1);
        assert_eq!(full.large_files[0].name, "b1.bin");

        // Tambahkan file besar baru di SubA secara eksternal lalu pindai ulang HANYA SubA
        fs::write(sub_a.join("new_giant.bin"), vec![9u8; 40_960]).unwrap();
        let sub_scan = scan_directory_parallel(sub_a.clone(), ScanProgress::new(), 16_384).unwrap();

        let replaced = full
            .root
            .replace_subtree_by_norm_path(&normalize_windows_path(&sub_a), sub_scan.root);
        assert!(replaced);

        // SubA kini terbesar (45.056) > SubB (20.480) dan total root ikut diperbarui!
        assert_eq!(full.root.children[0].name, "SubA");
        assert_eq!(full.root.file_count, 3);
        assert_eq!(full.root.size_on_disk, 4096 + 40_960 + 20_480);

        let updated_large = full.root.collect_large_files(16_384, MAX_LARGE_FILES);
        assert_eq!(updated_large.len(), 2);
        assert_eq!(updated_large[0].name, "new_giant.bin");

        let _ = fs::remove_dir_all(&root);
    }

    #[test]
    fn test_collect_all_files_flat_preserves_relative_subfolders() {
        let root = make_temp_scan_dir("flat");
        let nested = root.join("renders").join("scene-02");
        fs::create_dir_all(&nested).unwrap();
        fs::write(root.join("top.txt"), vec![1u8; 512]).unwrap();
        fs::write(root.join("renders").join("mid.mp4"), vec![2u8; 4096]).unwrap();
        fs::write(nested.join("clip.mov"), vec![3u8; 8192]).unwrap();

        let scan = scan_directory_parallel(root.clone(), ScanProgress::new(), 16_384).unwrap();
        let flat = scan.root.collect_all_files_flat();
        assert_eq!(flat.len(), 3);

        let top = flat.iter().find(|f| f.name == "top.txt").unwrap();
        assert_eq!(top.rel_dir.as_ref(), "");

        let mid = flat.iter().find(|f| f.name == "mid.mp4").unwrap();
        assert_eq!(mid.rel_dir.as_ref(), r"renders\");

        let deep = flat.iter().find(|f| f.name == "clip.mov").unwrap();
        assert_eq!(deep.rel_dir.as_ref(), r"renders\scene-02\");

        let _ = fs::remove_dir_all(&root);
    }
}
