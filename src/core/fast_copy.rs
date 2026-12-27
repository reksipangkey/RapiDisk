use crate::core::safety::{is_reparse_point, normalize_windows_path};
use std::fs::{self, File, OpenOptions};
use std::io::{Read, Write};
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicBool, AtomicU64, AtomicU8, AtomicUsize, Ordering};
use std::sync::{mpsc, Arc, Mutex};
use std::time::{Duration, Instant, SystemTime};

/// Ambang ukuran file yang menggunakan jalur *double-buffered 8 MB pipeline* (16 MB).
pub const LARGE_COPY_THRESHOLD_BYTES: u64 = 16 * 1024 * 1024;
/// Ukuran buffer streaming untuk file besar (8 MB).
const LARGE_PIPE_BUFFER_BYTES: usize = 8 * 1024 * 1024;
/// Ukuran buffer reusable per worker untuk file kecil/menengah (512 KB).
const SMALL_WORKER_BUFFER_BYTES: usize = 512 * 1024;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum CopyOperation {
    Copy,
    Move,
}

impl CopyOperation {
    pub fn label(self) -> &'static str {
        match self {
            CopyOperation::Copy => "Salin",
            CopyOperation::Move => "Pindah",
        }
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum ConflictPolicy {
    /// Lewati jika file tujuan sudah ada dengan ukuran & waktu modifikasi sama (ideal untuk resume).
    SmartSkip,
    /// Timpa semua file yang sudah ada di tujuan.
    Overwrite,
    /// Lewati semua file yang sudah ada di tujuan.
    SkipExisting,
    /// Buat nama baru otomatis (mis. `video (1).mp4`).
    AutoRename,
}

impl ConflictPolicy {
    pub const ALL: [ConflictPolicy; 4] = [
        ConflictPolicy::SmartSkip,
        ConflictPolicy::Overwrite,
        ConflictPolicy::SkipExisting,
        ConflictPolicy::AutoRename,
    ];

    pub fn label(self) -> &'static str {
        match self {
            ConflictPolicy::SmartSkip => "Smart Skip",
            ConflictPolicy::Overwrite => "Timpa Semua",
            ConflictPolicy::SkipExisting => "Lewati Ada",
            ConflictPolicy::AutoRename => "Ganti Nama",
        }
    }

    pub fn description(self) -> &'static str {
        match self {
            ConflictPolicy::SmartSkip => {
                "Lewati jika ukuran & waktu modifikasi sama; timpa jika berubah (ideal untuk resume)."
            }
            ConflictPolicy::Overwrite => "Timpa langsung seluruh file tujuan yang bernama sama.",
            ConflictPolicy::SkipExisting => "Lewati seluruh file yang sudah ada di folder tujuan.",
            ConflictPolicy::AutoRename => {
                "Simpan keduanya dengan menambahkan angka, mis. file (1).ext."
            }
        }
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum ThreadMode {
    Auto,
    Fixed(usize),
}

impl ThreadMode {
    pub const CHOICES: [ThreadMode; 5] = [
        ThreadMode::Auto,
        ThreadMode::Fixed(2),
        ThreadMode::Fixed(4),
        ThreadMode::Fixed(8),
        ThreadMode::Fixed(12),
    ];

    pub fn label(self) -> &'static str {
        match self {
            ThreadMode::Auto => "Auto",
            ThreadMode::Fixed(2) => "2",
            ThreadMode::Fixed(4) => "4",
            ThreadMode::Fixed(8) => "8",
            ThreadMode::Fixed(12) => "12",
            ThreadMode::Fixed(_) => "Kustom",
        }
    }

    pub fn resolve(self, same_volume: bool) -> usize {
        match self {
            ThreadMode::Auto => {
                let cores = std::thread::available_parallelism()
                    .map(|n| n.get())
                    .unwrap_or(4);
                if same_volume {
                    cores.clamp(2, 3)
                } else {
                    cores.clamp(4, 6)
                }
            }
            ThreadMode::Fixed(n) => n.clamp(1, 16),
        }
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
#[repr(u8)]
pub enum FastCopyPhase {
    Preparing = 0,
    Transferring = 1,
    Finished = 2,
}

impl FastCopyPhase {
    fn from_u8(v: u8) -> Self {
        match v {
            0 => FastCopyPhase::Preparing,
            1 => FastCopyPhase::Transferring,
            _ => FastCopyPhase::Finished,
        }
    }

    pub fn label(self) -> &'static str {
        match self {
            FastCopyPhase::Preparing => "Menghitung berkas & menyiapkan antrean...",
            FastCopyPhase::Transferring => "Menyalin / memindahkan data...",
            FastCopyPhase::Finished => "Selesai",
        }
    }
}

#[derive(Debug, Clone)]
pub struct FastCopyConfig {
    pub sources: Vec<PathBuf>,
    pub dest_dir: PathBuf,
    pub operation: CopyOperation,
    pub conflict_policy: ConflictPolicy,
    pub thread_mode: ThreadMode,
    pub verify_checksum: bool,
    pub preserve_timestamps: bool,
}

#[derive(Debug, Clone)]
pub struct CopyFailure {
    pub source_path: PathBuf,
    pub dest_path: PathBuf,
    pub reason: String,
}

#[derive(Debug, Clone)]
pub struct FastCopyProgressSnapshot {
    pub phase: FastCopyPhase,
    pub total_files: u64,
    pub total_bytes: u64,
    pub files_done: u64,
    pub bytes_done: u64,
    pub files_skipped: u64,
    pub files_failed: u64,
    pub files_verified: u64,
    pub instant_moved: u64,
    pub is_paused: bool,
    pub is_cancelled: bool,
    pub current_file: String,
}

#[derive(Clone)]
pub struct FastCopyProgress {
    phase: Arc<AtomicU8>,
    total_files: Arc<AtomicU64>,
    total_bytes: Arc<AtomicU64>,
    files_done: Arc<AtomicU64>,
    bytes_done: Arc<AtomicU64>,
    files_skipped: Arc<AtomicU64>,
    files_failed: Arc<AtomicU64>,
    files_verified: Arc<AtomicU64>,
    instant_moved: Arc<AtomicU64>,
    paused: Arc<AtomicBool>,
    cancelled: Arc<AtomicBool>,
    current_file: Arc<Mutex<String>>,
}

impl FastCopyProgress {
    pub fn new() -> Self {
        Self {
            phase: Arc::new(AtomicU8::new(FastCopyPhase::Preparing as u8)),
            total_files: Arc::new(AtomicU64::new(0)),
            total_bytes: Arc::new(AtomicU64::new(0)),
            files_done: Arc::new(AtomicU64::new(0)),
            bytes_done: Arc::new(AtomicU64::new(0)),
            files_skipped: Arc::new(AtomicU64::new(0)),
            files_failed: Arc::new(AtomicU64::new(0)),
            files_verified: Arc::new(AtomicU64::new(0)),
            instant_moved: Arc::new(AtomicU64::new(0)),
            paused: Arc::new(AtomicBool::new(false)),
            cancelled: Arc::new(AtomicBool::new(false)),
            current_file: Arc::new(Mutex::new(String::new())),
        }
    }

    pub fn set_phase(&self, phase: FastCopyPhase) {
        self.phase.store(phase as u8, Ordering::Relaxed);
    }

    pub fn set_paused(&self, paused: bool) {
        self.paused.store(paused, Ordering::Relaxed);
    }

    pub fn is_paused(&self) -> bool {
        self.paused.load(Ordering::Relaxed)
    }

    pub fn cancel(&self) {
        self.cancelled.store(true, Ordering::Relaxed);
        self.paused.store(false, Ordering::Relaxed);
    }

    pub fn is_cancelled(&self) -> bool {
        self.cancelled.load(Ordering::Relaxed)
    }

    /// Menunggu selama status `paused` aktif; mengembalikan `true` jika transfer dibatalkan.
    fn wait_if_paused(&self) -> bool {
        while self.paused.load(Ordering::Relaxed) {
            if self.cancelled.load(Ordering::Relaxed) {
                return true;
            }
            std::thread::sleep(Duration::from_millis(40));
        }
        self.cancelled.load(Ordering::Relaxed)
    }

    fn set_current_file(&self, name: &str) {
        if let Ok(mut guard) = self.current_file.try_lock() {
            guard.clear();
            guard.push_str(name);
        }
    }

    pub fn snapshot(&self) -> FastCopyProgressSnapshot {
        let current_file = self
            .current_file
            .lock()
            .map(|g| g.clone())
            .unwrap_or_default();
        FastCopyProgressSnapshot {
            phase: FastCopyPhase::from_u8(self.phase.load(Ordering::Relaxed)),
            total_files: self.total_files.load(Ordering::Relaxed),
            total_bytes: self.total_bytes.load(Ordering::Relaxed),
            files_done: self.files_done.load(Ordering::Relaxed),
            bytes_done: self.bytes_done.load(Ordering::Relaxed),
            files_skipped: self.files_skipped.load(Ordering::Relaxed),
            files_failed: self.files_failed.load(Ordering::Relaxed),
            files_verified: self.files_verified.load(Ordering::Relaxed),
            instant_moved: self.instant_moved.load(Ordering::Relaxed),
            is_paused: self.paused.load(Ordering::Relaxed),
            is_cancelled: self.cancelled.load(Ordering::Relaxed),
            current_file,
        }
    }
}

#[derive(Debug, Clone)]
pub struct FastCopyReport {
    pub operation: CopyOperation,
    pub dest_dir: PathBuf,
    pub files_copied: u64,
    pub bytes_copied: u64,
    pub files_skipped: u64,
    pub files_verified: u64,
    pub instant_moved: u64,
    pub elapsed_secs: f64,
    pub avg_mb_per_sec: f64,
    pub was_cancelled: bool,
    pub failures: Vec<CopyFailure>,
}

/// Memeriksa apakah dua path berada pada volume/huruf drive Windows yang sama.
pub fn is_same_volume(a: &Path, b: &Path) -> bool {
    let na = normalize_windows_path(a);
    let nb = normalize_windows_path(b);
    let root_a = volume_prefix(&na);
    let root_b = volume_prefix(&nb);
    !root_a.is_empty() && root_a == root_b
}

fn volume_prefix(norm: &str) -> &str {
    let bytes = norm.as_bytes();
    if bytes.len() >= 2 && bytes[1] == b':' {
        &norm[..2]
    } else if let Some(rest) = norm.strip_prefix(r"\\") {
        // UNC \\server\share
        let mut slashes = 0usize;
        for (i, ch) in rest.char_indices() {
            if ch == '\\' {
                slashes += 1;
                if slashes == 2 {
                    return &norm[..2 + i];
                }
            }
        }
        norm
    } else {
        ""
    }
}

/// Guard anti-rekursi: bernilai `true` jika `dest` adalah `src` itu sendiri atau subfolder di dalam `src`.
pub fn is_self_or_subdir(src: &Path, dest: &Path) -> bool {
    let ns = normalize_windows_path(src);
    let nd = normalize_windows_path(dest);
    let s_trim = ns.trim_end_matches('\\');
    let d_trim = nd.trim_end_matches('\\');
    if s_trim.is_empty() || d_trim.is_empty() {
        return false;
    }
    if d_trim == s_trim {
        return true;
    }
    d_trim
        .strip_prefix(s_trim)
        .map(|rest| rest.starts_with('\\'))
        .unwrap_or(false)
}

struct FileCopyJob {
    src: PathBuf,
    dest: PathBuf,
    size: u64,
    src_root_idx: usize,
}

/// Menjalankan mesin Salin/Pindah Cepat secara sinkron (dipanggil dari worker thread `app.rs`).
pub fn execute_fast_copy(
    config: &FastCopyConfig,
    progress: &FastCopyProgress,
) -> Result<FastCopyReport, String> {
    let started = Instant::now();
    progress.set_phase(FastCopyPhase::Preparing);

    if config.sources.is_empty() {
        return Err("Belum ada file atau folder sumber yang dipilih.".to_owned());
    }
    if config.dest_dir.as_os_str().is_empty() {
        return Err("Folder tujuan belum ditentukan.".to_owned());
    }

    // Pastikan folder tujuan tersedia (buat jika belum ada)
    if !config.dest_dir.exists() {
        fs::create_dir_all(&config.dest_dir)
            .map_err(|e| format!("Gagal membuat folder tujuan: {e}"))?;
    } else if !config.dest_dir.is_dir() {
        return Err(format!(
            "Path tujuan bukan folder: {}",
            config.dest_dir.display()
        ));
    }

    // 1. Validasi anti-rekursi & keberadaan sumber
    for src in &config.sources {
        if !src.exists() {
            return Err(format!("Sumber tidak ditemukan: {}", src.display()));
        }
        if src.is_dir() && is_self_or_subdir(src, &config.dest_dir) {
            return Err(format!(
                "Tidak dapat menyalin folder \"{}\" ke dalam dirinya sendiri ({}).",
                src.display(),
                config.dest_dir.display()
            ));
        }
    }

    let mut failures: Vec<CopyFailure> = Vec::new();
    let mut dirs_to_create: Vec<PathBuf> = Vec::new();
    let mut jobs: Vec<FileCopyJob> = Vec::new();
    let mut source_dirs_for_prune: Vec<(usize, PathBuf)> = Vec::new();
    let mut same_volume_all = true;

    // 2. Coba Instant Move terlebih dahulu untuk mode Move di partisi yang sama
    for (root_idx, src) in config.sources.iter().enumerate() {
        if progress.wait_if_paused() {
            break;
        }
        if !is_same_volume(src, &config.dest_dir) {
            same_volume_all = false;
        }

        let Some(base_name) = src.file_name() else {
            failures.push(CopyFailure {
                source_path: src.clone(),
                dest_path: config.dest_dir.clone(),
                reason: "Tidak dapat menyalin root drive secara langsung; pilih folder di dalamnya."
                    .to_owned(),
            });
            progress.files_failed.fetch_add(1, Ordering::Relaxed);
            continue;
        };
        let target_top = config.dest_dir.join(base_name);

        // Jika sumber & tujuan adalah path yang sama persis
        if normalize_windows_path(src) == normalize_windows_path(&target_top) {
            if config.conflict_policy == ConflictPolicy::AutoRename {
                // Akan di-handle sebagai copy/move dengan auto-rename di bawah
            } else {
                progress.files_skipped.fetch_add(1, Ordering::Relaxed);
                continue;
            }
        }

        // Instant Move: jika mode Move, satu partisi, dan target belum ada (atau AutoRename)
        if config.operation == CopyOperation::Move
            && is_same_volume(src, &config.dest_dir)
            && !config.verify_checksum
        {
            let instant_target = if !target_top.exists() {
                Some(target_top.clone())
            } else if config.conflict_policy == ConflictPolicy::AutoRename {
                Some(unique_renamed_path(&target_top))
            } else {
                None
            };

            if let Some(move_dest) = instant_target {
                let name_str = base_name.to_string_lossy();
                progress.set_current_file(&format!("Instant Move: {name_str}"));
                if fs::rename(src, &move_dest).is_ok() {
                    progress.instant_moved.fetch_add(1, Ordering::Relaxed);
                    progress.files_done.fetch_add(1, Ordering::Relaxed);
                    progress.total_files.fetch_add(1, Ordering::Relaxed);
                    continue;
                }
            }
        }

        // Enumerasi standar (Win32 cepat) untuk salin atau pindah lintas-drive / merge
        if src.is_dir() {
            source_dirs_for_prune.push((root_idx, src.clone()));
            let dest_root = if target_top.exists()
                && config.conflict_policy == ConflictPolicy::AutoRename
                && normalize_windows_path(src) == normalize_windows_path(&target_top)
            {
                unique_renamed_path(&target_top)
            } else {
                target_top
            };
            dirs_to_create.push(dest_root.clone());
            enumerate_dir_jobs(
                src,
                &dest_root,
                root_idx,
                &mut dirs_to_create,
                &mut jobs,
                progress,
            );
        } else if let Ok(meta) = fs::symlink_metadata(src) {
            if !meta.file_type().is_symlink() && !is_reparse_point(src) {
                let sz = meta.len();
                progress.total_files.fetch_add(1, Ordering::Relaxed);
                progress.total_bytes.fetch_add(sz, Ordering::Relaxed);
                jobs.push(FileCopyJob {
                    src: src.clone(),
                    dest: target_top,
                    size: sz,
                    src_root_idx: root_idx,
                });
            }
        }
    }

    if progress.is_cancelled() {
        progress.set_phase(FastCopyPhase::Finished);
        return Ok(build_report(config, progress, started, failures));
    }

    // 3. Cek ruang kosong tujuan (hanya untuk bytes yang perlu disalin; abaikan jika semua Instant Move)
    let planned_bytes: u64 = jobs.iter().map(|j| j.size).sum();
    if planned_bytes > 0 {
        if let Some(free_bytes) = destination_free_bytes(&config.dest_dir) {
            if planned_bytes > free_bytes {
                return Err(format!(
                    "Ruang kosong di tujuan tidak mencukupi (butuh {}, tersedia {}).",
                    crate::core::format::format_bytes(planned_bytes),
                    crate::core::format::format_bytes(free_bytes)
                ));
            }
        }
    }

    // 4. Buat seluruh struktur folder tujuan terlebih dahulu
    for dir in &dirs_to_create {
        if progress.is_cancelled() {
            break;
        }
        let _ = fs::create_dir_all(dir);
    }

    progress.set_phase(FastCopyPhase::Transferring);

    // 5. Pisahkan job file besar (>= 16 MB) dan file kecil/menengah (< 16 MB)
    let mut large_jobs: Vec<FileCopyJob> = Vec::new();
    let mut small_jobs: Vec<FileCopyJob> = Vec::new();
    for job in jobs {
        if job.size >= LARGE_COPY_THRESHOLD_BYTES {
            large_jobs.push(job);
        } else {
            small_jobs.push(job);
        }
    }

    // Lacak root folder mana yang mengalami error/skip agar tidak dihapus pada mode Move
    let root_had_issue = Arc::new(Mutex::new(std::collections::HashSet::<usize>::new()));
    let shared_failures = Arc::new(Mutex::new(failures));

    // 6. Jalankan file kecil/menengah dengan Multi-Thread Worker Pool adaptif
    if !small_jobs.is_empty() && !progress.is_cancelled() {
        let worker_count = config
            .thread_mode
            .resolve(same_volume_all)
            .min(small_jobs.len())
            .max(1);
        let jobs_arc = Arc::new(small_jobs);
        let next_idx = Arc::new(AtomicUsize::new(0));

        std::thread::scope(|scope| {
            for _ in 0..worker_count {
                let jobs_ref = Arc::clone(&jobs_arc);
                let idx_ref = Arc::clone(&next_idx);
                let prog_ref = progress.clone();
                let fail_ref = Arc::clone(&shared_failures);
                let issue_ref = Arc::clone(&root_had_issue);

                scope.spawn(move || {
                    let mut buf = vec![0u8; SMALL_WORKER_BUFFER_BYTES];
                    loop {
                        if prog_ref.wait_if_paused() {
                            break;
                        }
                        let i = idx_ref.fetch_add(1, Ordering::Relaxed);
                        let Some(job) = jobs_ref.get(i) else {
                            break;
                        };
                        process_single_job(
                            job,
                            config,
                            &prog_ref,
                            &fail_ref,
                            &issue_ref,
                            Some(&mut buf),
                        );
                    }
                });
            }
        });
    }

    // 7. Jalankan file besar secara berurutan dengan Double-Buffered 8 MB Pipeline
    //    (mencegah thrashing head/SSD sambil memaksimalkan throughput baca+tulis simultan)
    for job in &large_jobs {
        if progress.wait_if_paused() {
            break;
        }
        process_single_job(
            job,
            config,
            progress,
            &shared_failures,
            &root_had_issue,
            None,
        );
    }

    // 8. Mode Move: bersihkan folder sumber yang sudah kosong (hanya bila tidak ada error/skip & tidak dibatalkan)
    if config.operation == CopyOperation::Move && !progress.is_cancelled() {
        let issues = root_had_issue
            .lock()
            .map(|g| g.clone())
            .unwrap_or_default();
        for (root_idx, src_dir) in source_dirs_for_prune {
            if !issues.contains(&root_idx) {
                prune_empty_dirs_bottom_up(&src_dir);
            }
        }
    }

    progress.set_phase(FastCopyPhase::Finished);
    let final_failures = shared_failures
        .lock()
        .map(|g| g.clone())
        .unwrap_or_default();
    Ok(build_report(config, progress, started, final_failures))
}

fn build_report(
    config: &FastCopyConfig,
    progress: &FastCopyProgress,
    started: Instant,
    failures: Vec<CopyFailure>,
) -> FastCopyReport {
    let snap = progress.snapshot();
    let elapsed_secs = started.elapsed().as_secs_f64().max(0.001);
    let avg_mb_per_sec = (snap.bytes_done as f64 / (1024.0 * 1024.0)) / elapsed_secs;
    FastCopyReport {
        operation: config.operation,
        dest_dir: config.dest_dir.clone(),
        files_copied: snap.files_done,
        bytes_copied: snap.bytes_done,
        files_skipped: snap.files_skipped,
        files_verified: snap.files_verified,
        instant_moved: snap.instant_moved,
        elapsed_secs,
        avg_mb_per_sec,
        was_cancelled: snap.is_cancelled,
        failures,
    }
}

fn process_single_job(
    job: &FileCopyJob,
    config: &FastCopyConfig,
    progress: &FastCopyProgress,
    failures: &Arc<Mutex<Vec<CopyFailure>>>,
    root_had_issue: &Arc<Mutex<std::collections::HashSet<usize>>>,
    reusable_buf: Option<&mut [u8]>,
) {
    let fname = job
        .src
        .file_name()
        .map(|n| n.to_string_lossy().into_owned())
        .unwrap_or_else(|| job.src.display().to_string());
    progress.set_current_file(&fname);

    // Resolusi konflik tujuan
    let final_dest = match resolve_destination_conflict(&job.src, &job.dest, config.conflict_policy)
    {
        ConflictResolution::Skip => {
            progress.files_skipped.fetch_add(1, Ordering::Relaxed);
            // Hitung byte file yang di-skip agar progress bar mencapai 100%
            progress.bytes_done.fetch_add(job.size, Ordering::Relaxed);
            if let Ok(mut g) = root_had_issue.lock() {
                g.insert(job.src_root_idx);
            }
            return;
        }
        ConflictResolution::Proceed(dest_path) => dest_path,
    };

    if let Some(parent) = final_dest.parent() {
        if !parent.exists() {
            let _ = fs::create_dir_all(parent);
        }
    }

    // Lakukan penyalinan (pipelined 8 MB untuk file besar, reusable buffer untuk file kecil)
    let copy_outcome = if job.size >= LARGE_COPY_THRESHOLD_BYTES {
        copy_file_pipelined_8mb(&job.src, &final_dest, job.size, config, progress)
    } else if let Some(buf) = reusable_buf {
        copy_file_buffered(&job.src, &final_dest, job.size, config, progress, buf)
    } else {
        let mut temp_buf = vec![0u8; SMALL_WORKER_BUFFER_BYTES];
        copy_file_buffered(&job.src, &final_dest, job.size, config, progress, &mut temp_buf)
    };

    match copy_outcome {
        Ok(src_digest) => {
            if config.verify_checksum {
                if progress.wait_if_paused() {
                    let _ = fs::remove_file(&final_dest);
                    return;
                }
                progress.set_current_file(&format!("Verifikasi: {fname}"));
                match compute_file_digest(&final_dest, progress) {
                    Ok((dst_digest, dst_len)) => {
                        if dst_digest != src_digest || dst_len != job.size {
                            let _ = fs::remove_file(&final_dest);
                            record_failure(
                                job,
                                &final_dest,
                                "Verifikasi checksum gagal (data tujuan tidak identik dengan sumber)."
                                    .to_owned(),
                                progress,
                                failures,
                                root_had_issue,
                            );
                            return;
                        }
                        progress.files_verified.fetch_add(1, Ordering::Relaxed);
                    }
                    Err(err) => {
                        record_failure(
                            job,
                            &final_dest,
                            format!("Gagal memverifikasi file tujuan: {err}"),
                            progress,
                            failures,
                            root_had_issue,
                        );
                        return;
                    }
                }
            }

            // Mode Move: hapus sumber hanya setelah salin (+ verifikasi) 100% sukses
            if config.operation == CopyOperation::Move {
                if let Err(err) = fs::remove_file(&job.src) {
                    record_failure(
                        job,
                        &final_dest,
                        format!("Salinan berhasil, namun gagal menghapus sumber: {err}"),
                        progress,
                        failures,
                        root_had_issue,
                    );
                    return;
                }
            }

            progress.files_done.fetch_add(1, Ordering::Relaxed);
        }
        Err(CopyErr::Cancelled) => {
            let _ = fs::remove_file(&final_dest);
        }
        Err(CopyErr::Io(reason)) => {
            let _ = fs::remove_file(&final_dest);
            record_failure(job, &final_dest, reason, progress, failures, root_had_issue);
        }
    }
}

fn record_failure(
    job: &FileCopyJob,
    final_dest: &Path,
    reason: String,
    progress: &FastCopyProgress,
    failures: &Arc<Mutex<Vec<CopyFailure>>>,
    root_had_issue: &Arc<Mutex<std::collections::HashSet<usize>>>,
) {
    progress.files_failed.fetch_add(1, Ordering::Relaxed);
    if let Ok(mut g) = root_had_issue.lock() {
        g.insert(job.src_root_idx);
    }
    if let Ok(mut f) = failures.lock() {
        f.push(CopyFailure {
            source_path: job.src.clone(),
            dest_path: final_dest.to_path_buf(),
            reason,
        });
    }
}

enum ConflictResolution {
    Skip,
    Proceed(PathBuf),
}

fn resolve_destination_conflict(
    src: &Path,
    dest: &Path,
    policy: ConflictPolicy,
) -> ConflictResolution {
    if !dest.exists() {
        return ConflictResolution::Proceed(dest.to_path_buf());
    }
    match policy {
        ConflictPolicy::Overwrite => ConflictResolution::Proceed(dest.to_path_buf()),
        ConflictPolicy::SkipExisting => ConflictResolution::Skip,
        ConflictPolicy::AutoRename => ConflictResolution::Proceed(unique_renamed_path(dest)),
        ConflictPolicy::SmartSkip => {
            if files_match_size_and_mtime(src, dest) {
                ConflictResolution::Skip
            } else {
                ConflictResolution::Proceed(dest.to_path_buf())
            }
        }
    }
}

fn files_match_size_and_mtime(src: &Path, dest: &Path) -> bool {
    let (Ok(sm), Ok(dm)) = (fs::metadata(src), fs::metadata(dest)) else {
        return false;
    };
    if sm.len() != dm.len() {
        return false;
    }
    let (Ok(st), Ok(dt)) = (sm.modified(), dm.modified()) else {
        return false;
    };
    // Toleransi 2 detik untuk perbedaan presisi FAT32/exFAT vs NTFS
    let diff = match st.duration_since(dt) {
        Ok(d) => d,
        Err(e) => e.duration(),
    };
    diff <= Duration::from_secs(2)
}

pub fn unique_renamed_path(path: &Path) -> PathBuf {
    let parent = path.parent().unwrap_or_else(|| Path::new(""));
    let stem = path
        .file_stem()
        .map(|s| s.to_string_lossy().into_owned())
        .unwrap_or_else(|| "file".to_owned());
    let ext = path
        .extension()
        .map(|e| format!(".{}", e.to_string_lossy()))
        .unwrap_or_default();

    for n in 1..10_000u32 {
        let candidate = parent.join(format!("{stem} ({n}){ext}"));
        if !candidate.exists() {
            return candidate;
        }
    }
    parent.join(format!("{stem}_copy{ext}"))
}

enum CopyErr {
    Cancelled,
    Io(String),
}

/// Hash 64-bit streaming super cepat (FNV-1a / splitmix64 per blok) untuk verifikasi integritas opsional.
struct FastDigest64 {
    state: u64,
}

impl FastDigest64 {
    fn new() -> Self {
        Self {
            state: 0xcbf2_9ce4_8422_2325,
        }
    }

    fn update(&mut self, data: &[u8]) {
        let mut h = self.state;
        let mut chunks = data.chunks_exact(8);
        for chunk in &mut chunks {
            let word = u64::from_le_bytes([
                chunk[0], chunk[1], chunk[2], chunk[3], chunk[4], chunk[5], chunk[6], chunk[7],
            ]);
            h ^= word;
            h = h.wrapping_mul(0x1000_0000_01b3);
            h = h.rotate_left(13);
        }
        for &b in chunks.remainder() {
            h ^= b as u64;
            h = h.wrapping_mul(0x1000_0000_01b3);
        }
        self.state = h;
    }

    fn finish(self) -> u64 {
        let mut z = self.state;
        z = (z ^ (z >> 30)).wrapping_mul(0xbf58_476d_1ce4_e5b9);
        z = (z ^ (z >> 27)).wrapping_mul(0x94d0_49bb_1331_11eb);
        z ^ (z >> 31)
    }
}

fn compute_file_digest(path: &Path, progress: &FastCopyProgress) -> Result<(u64, u64), String> {
    let mut file = open_sequential_read(path).map_err(|e| e.to_string())?;
    let mut buf = vec![0u8; 4 * 1024 * 1024];
    let mut digest = FastDigest64::new();
    let mut total = 0u64;
    loop {
        if progress.wait_if_paused() {
            return Err("Dibatalkan saat verifikasi.".to_owned());
        }
        let n = file.read(&mut buf).map_err(|e| e.to_string())?;
        if n == 0 {
            break;
        }
        digest.update(&buf[..n]);
        total = total.saturating_add(n as u64);
    }
    Ok((digest.finish(), total))
}

fn open_sequential_read(path: &Path) -> std::io::Result<File> {
    let mut opts = OpenOptions::new();
    opts.read(true);
    #[cfg(windows)]
    {
        use std::os::windows::fs::OpenOptionsExt;
        use windows_sys::Win32::Storage::FileSystem::FILE_FLAG_SEQUENTIAL_SCAN;
        opts.custom_flags(FILE_FLAG_SEQUENTIAL_SCAN);
    }
    opts.open(path)
}

fn open_preallocated_write(path: &Path, size: u64) -> std::io::Result<File> {
    let file = OpenOptions::new()
        .write(true)
        .create(true)
        .truncate(true)
        .open(path)?;
    if size > 0 {
        // Pra-alokasi klaster kontinu di NTFS untuk menekan fragmentasi & overhead ekstensi
        let _ = file.set_len(size);
    }
    Ok(file)
}

/// Menyalin file kecil/menengah dengan buffer reusable per worker thread.
fn copy_file_buffered(
    src: &Path,
    dest: &Path,
    src_size: u64,
    config: &FastCopyConfig,
    progress: &FastCopyProgress,
    buf: &mut [u8],
) -> Result<u64, CopyErr> {
    let mut reader = open_sequential_read(src)
        .map_err(|e| CopyErr::Io(format!("Gagal membuka sumber: {e}")))?;
    let mut writer = open_preallocated_write(dest, src_size)
        .map_err(|e| CopyErr::Io(format!("Gagal membuat file tujuan: {e}")))?;

    let mut digest = FastDigest64::new();
    let mut written_total: u64 = 0;

    loop {
        if progress.wait_if_paused() {
            return Err(CopyErr::Cancelled);
        }
        let n = reader
            .read(buf)
            .map_err(|e| CopyErr::Io(format!("Gagal membaca sumber: {e}")))?;
        if n == 0 {
            break;
        }
        if config.verify_checksum {
            digest.update(&buf[..n]);
        }
        writer
            .write_all(&buf[..n])
            .map_err(|e| CopyErr::Io(format!("Gagal menulis tujuan: {e}")))?;
        written_total = written_total.saturating_add(n as u64);
        progress.bytes_done.fetch_add(n as u64, Ordering::Relaxed);
    }

    if written_total != src_size {
        let _ = writer.set_len(written_total);
    }
    if config.preserve_timestamps {
        copy_file_timestamps(&reader, &writer);
    }
    Ok(digest.finish())
}

/// Menyalin file besar (>= 16 MB) dengan *Double-Buffered 8 MB Pipeline*:
/// thread pembaca & penulis berjalan simultan di atas `sync_channel(2)`.
fn copy_file_pipelined_8mb(
    src: &Path,
    dest: &Path,
    src_size: u64,
    config: &FastCopyConfig,
    progress: &FastCopyProgress,
) -> Result<u64, CopyErr> {
    let mut reader = open_sequential_read(src)
        .map_err(|e| CopyErr::Io(format!("Gagal membuka sumber: {e}")))?;
    let mut writer = open_preallocated_write(dest, src_size)
        .map_err(|e| CopyErr::Io(format!("Gagal membuat file tujuan: {e}")))?;

    // Saluran data (reader -> writer) dan saluran daur ulang buffer (writer -> reader)
    // agar alokasi 8 MB hanya terjadi 3 kali saja (puncak RAM ~24 MB)
    let (data_tx, data_rx) = mpsc::sync_channel::<Result<(Vec<u8>, usize), CopyErr>>(2);
    let (pool_tx, pool_rx) = mpsc::sync_channel::<Vec<u8>>(3);
    for _ in 0..3 {
        let _ = pool_tx.send(vec![0u8; LARGE_PIPE_BUFFER_BYTES]);
    }

    let verify = config.verify_checksum;
    let prog_read = progress.clone();
    let mut written_total: u64 = 0;

    let read_result: Result<u64, CopyErr> = std::thread::scope(|scope| {
        let reader_handle = scope.spawn(move || -> Result<u64, CopyErr> {
            let mut digest = FastDigest64::new();
            loop {
                if prog_read.wait_if_paused() {
                    let _ = data_tx.send(Err(CopyErr::Cancelled));
                    return Err(CopyErr::Cancelled);
                }
                let Ok(mut buf) = pool_rx.recv() else {
                    return Err(CopyErr::Cancelled);
                };
                let mut filled = 0usize;
                while filled < buf.len() {
                    match reader.read(&mut buf[filled..]) {
                        Ok(0) => break,
                        Ok(n) => filled += n,
                        Err(e) => {
                            let msg = format!("Gagal membaca sumber: {e}");
                            let _ = data_tx.send(Err(CopyErr::Io(msg.clone())));
                            return Err(CopyErr::Io(msg));
                        }
                    }
                }
                if filled == 0 {
                    break;
                }
                if verify {
                    digest.update(&buf[..filled]);
                }
                if data_tx.send(Ok((buf, filled))).is_err() {
                    return Err(CopyErr::Cancelled);
                }
            }
            drop(data_tx);
            Ok(digest.finish())
        });

        let mut write_err: Option<CopyErr> = None;
        for msg in data_rx {
            match msg {
                Ok((buf, len)) => {
                    if progress.wait_if_paused() {
                        write_err = Some(CopyErr::Cancelled);
                        break;
                    }
                    if let Err(e) = writer.write_all(&buf[..len]) {
                        write_err = Some(CopyErr::Io(format!("Gagal menulis tujuan: {e}")));
                        break;
                    }
                    written_total = written_total.saturating_add(len as u64);
                    progress.bytes_done.fetch_add(len as u64, Ordering::Relaxed);
                    let _ = pool_tx.send(buf);
                }
                Err(err) => {
                    write_err = Some(err);
                    break;
                }
            }
        }
        drop(pool_tx);

        let reader_out = reader_handle
            .join()
            .unwrap_or(Err(CopyErr::Io("Thread pembaca berhenti tak terduga.".to_owned())));
        if let Some(we) = write_err {
            Err(we)
        } else {
            reader_out
        }
    });

    let digest_val = read_result?;
    if written_total != src_size {
        let _ = writer.set_len(written_total);
    }
    if config.preserve_timestamps {
        if let Ok(src_handle) = open_sequential_read(src) {
            copy_file_timestamps(&src_handle, &writer);
        }
    }
    Ok(digest_val)
}

#[cfg(windows)]
fn copy_file_timestamps(src: &File, dest: &File) {
    use std::os::windows::io::AsRawHandle;
    use windows_sys::Win32::Foundation::FILETIME;
    use windows_sys::Win32::Storage::FileSystem::{GetFileTime, SetFileTime};

    let mut creation = FILETIME {
        dwLowDateTime: 0,
        dwHighDateTime: 0,
    };
    let mut access = FILETIME {
        dwLowDateTime: 0,
        dwHighDateTime: 0,
    };
    let mut write = FILETIME {
        dwLowDateTime: 0,
        dwHighDateTime: 0,
    };

    unsafe {
        if GetFileTime(
            src.as_raw_handle(),
            &mut creation,
            &mut access,
            &mut write,
        ) != 0
        {
            let _ = SetFileTime(dest.as_raw_handle(), &creation, &access, &write);
        }
    }
}

#[cfg(not(windows))]
fn copy_file_timestamps(_src: &File, _dest: &File) {}

#[cfg(windows)]
fn destination_free_bytes(dest_dir: &Path) -> Option<u64> {
    use std::os::windows::ffi::OsStrExt;
    use windows_sys::Win32::Storage::FileSystem::GetDiskFreeSpaceExW;

    let wide: Vec<u16> = dest_dir
        .as_os_str()
        .encode_wide()
        .chain(std::iter::once(0))
        .collect();
    let mut free_avail: u64 = 0;
    let mut total: u64 = 0;
    let mut total_free: u64 = 0;
    let ok = unsafe {
        GetDiskFreeSpaceExW(
            wide.as_ptr(),
            &mut free_avail,
            &mut total,
            &mut total_free,
        )
    };
    if ok != 0 {
        Some(free_avail)
    } else {
        None
    }
}

#[cfg(not(windows))]
fn destination_free_bytes(_dest_dir: &Path) -> Option<u64> {
    None
}

/// Enumerasi rekursif cepat (Win32 `FindFirstFileExW` + `FIND_FIRST_EX_LARGE_FETCH`).
fn enumerate_dir_jobs(
    src_root: &Path,
    dest_root: &Path,
    src_root_idx: usize,
    dirs_to_create: &mut Vec<PathBuf>,
    jobs: &mut Vec<FileCopyJob>,
    progress: &FastCopyProgress,
) {
    let mut stack: Vec<(PathBuf, PathBuf)> = vec![(src_root.to_path_buf(), dest_root.to_path_buf())];

    while let Some((cur_src, cur_dest)) = stack.pop() {
        if progress.wait_if_paused() {
            return;
        }
        for (name, is_dir, size) in list_dir_entries_fast(&cur_src) {
            let child_src = cur_src.join(&name);
            let child_dest = cur_dest.join(&name);
            if is_dir {
                dirs_to_create.push(child_dest.clone());
                stack.push((child_src, child_dest));
            } else {
                progress.total_files.fetch_add(1, Ordering::Relaxed);
                progress.total_bytes.fetch_add(size, Ordering::Relaxed);
                jobs.push(FileCopyJob {
                    src: child_src,
                    dest: child_dest,
                    size,
                    src_root_idx,
                });
            }
        }
    }
}

#[cfg(windows)]
fn list_dir_entries_fast(dir_path: &Path) -> Vec<(String, bool, u64)> {
    use std::ffi::OsString;
    use std::os::windows::ffi::{OsStrExt, OsStringExt};
    use windows_sys::Win32::Foundation::INVALID_HANDLE_VALUE;
    use windows_sys::Win32::Storage::FileSystem::{
        FindClose, FindFirstFileExW, FindNextFileW, FindExInfoBasic, FindExSearchNameMatch,
        FILE_ATTRIBUTE_DIRECTORY, FILE_ATTRIBUTE_REPARSE_POINT, FIND_FIRST_EX_LARGE_FETCH,
        WIN32_FIND_DATAW,
    };

    let raw = dir_path.to_string_lossy().replace('/', r"\");
    let mut pattern = if raw.starts_with(r"\\?\") {
        raw
    } else if let Some(unc) = raw.strip_prefix(r"\\") {
        format!(r"\\?\UNC\{unc}")
    } else {
        format!(r"\\?\{raw}")
    };
    if !pattern.ends_with('\\') {
        pattern.push('\\');
    }
    pattern.push('*');
    let wide: Vec<u16> = std::ffi::OsStr::new(&pattern)
        .encode_wide()
        .chain(std::iter::once(0))
        .collect();

    let mut find_data: WIN32_FIND_DATAW = unsafe { std::mem::zeroed() };
    let handle = unsafe {
        FindFirstFileExW(
            wide.as_ptr(),
            FindExInfoBasic,
            (&mut find_data as *mut WIN32_FIND_DATAW).cast(),
            FindExSearchNameMatch,
            std::ptr::null(),
            FIND_FIRST_EX_LARGE_FETCH,
        )
    };
    if handle == INVALID_HANDLE_VALUE {
        return Vec::new();
    }

    let mut out = Vec::new();
    loop {
        let len = find_data
            .cFileName
            .iter()
            .position(|&c| c == 0)
            .unwrap_or(find_data.cFileName.len());
        let slice = &find_data.cFileName[..len];
        let is_dot = slice == [b'.' as u16] || slice == [b'.' as u16, b'.' as u16];
        if !is_dot && !slice.is_empty() {
            let attrs = find_data.dwFileAttributes;
            if (attrs & FILE_ATTRIBUTE_REPARSE_POINT) == 0 {
                let name = OsString::from_wide(slice).to_string_lossy().into_owned();
                let is_dir = (attrs & FILE_ATTRIBUTE_DIRECTORY) != 0;
                let size = ((find_data.nFileSizeHigh as u64) << 32) | (find_data.nFileSizeLow as u64);
                out.push((name, is_dir, size));
            }
        }
        if unsafe { FindNextFileW(handle, &mut find_data) } == 0 {
            break;
        }
    }
    unsafe {
        FindClose(handle);
    }
    out
}

#[cfg(not(windows))]
fn list_dir_entries_fast(dir_path: &Path) -> Vec<(String, bool, u64)> {
    let Ok(rd) = fs::read_dir(dir_path) else {
        return Vec::new();
    };
    let mut out = Vec::new();
    for entry in rd.flatten() {
        let p = entry.path();
        let Ok(meta) = fs::symlink_metadata(&p) else {
            continue;
        };
        if meta.file_type().is_symlink() {
            continue;
        }
        let name = entry.file_name().to_string_lossy().into_owned();
        out.push((name, meta.is_dir(), meta.len()));
    }
    out
}

fn prune_empty_dirs_bottom_up(root: &Path) {
    let mut dirs = Vec::new();
    let mut stack = vec![root.to_path_buf()];
    while let Some(d) = stack.pop() {
        if is_reparse_point(&d) {
            continue;
        }
        dirs.push(d.clone());
        if let Ok(entries) = fs::read_dir(&d) {
            for e in entries.flatten() {
                let p = e.path();
                if p.is_dir() && !is_reparse_point(&p) {
                    stack.push(p);
                }
            }
        }
    }
    dirs.sort_by(|a, b| b.components().count().cmp(&a.components().count()));
    for d in dirs {
        let _ = fs::remove_dir(&d);
    }
}

/// Helper opsional untuk mendapatkan ukuran cepat 1 item sumber di daftar UI.
pub fn quick_source_file_size(path: &Path) -> Option<u64> {
    let meta = fs::symlink_metadata(path).ok()?;
    if meta.is_file() {
        Some(meta.len())
    } else {
        None
    }
}

/// Menghitung perkiraan sisa waktu (ETA) dalam detik.
pub fn estimate_eta_secs(bytes_done: u64, total_bytes: u64, speed_bytes_per_sec: f64) -> Option<u64> {
    if total_bytes <= bytes_done || speed_bytes_per_sec < 1024.0 {
        return None;
    }
    let rem = (total_bytes - bytes_done) as f64;
    Some((rem / speed_bytes_per_sec).ceil() as u64)
}

#[allow(dead_code)]
fn _keep_system_time_used(_t: SystemTime) {}

#[cfg(test)]
mod tests {
    use super::*;
    use std::time::UNIX_EPOCH;

    fn make_temp_copy_dir(tag: &str) -> PathBuf {
        let nanos = SystemTime::now()
            .duration_since(UNIX_EPOCH)
            .unwrap()
            .as_nanos();
        let dir = std::env::temp_dir().join(format!("rapidisk_fc_{tag}_{nanos}"));
        fs::create_dir_all(&dir).unwrap();
        dir
    }

    #[test]
    fn test_fast_copy_large_pipelined_and_small_parallel_with_checksum() {
        let root = make_temp_copy_dir("large_small");
        let src = root.join("src");
        let dst = root.join("dst");
        fs::create_dir_all(src.join("nested")).unwrap();
        fs::create_dir_all(&dst).unwrap();

        // 1 file besar (17 MB -> memicu jalur double-buffered 8 MB pipeline)
        let large_size = 17 * 1024 * 1024;
        let mut large_data = vec![0u8; large_size];
        for (i, b) in large_data.iter_mut().enumerate() {
            *b = ((i * 31) ^ (i >> 7)) as u8;
        }
        let large_src = src.join("movie.bin");
        fs::write(&large_src, &large_data).unwrap();

        // 25 file kecil di subfolder
        for i in 0..25u8 {
            fs::write(src.join("nested").join(format!("f_{i:02}.dat")), vec![i; 4096]).unwrap();
        }

        let cfg = FastCopyConfig {
            sources: vec![src.clone()],
            dest_dir: dst.clone(),
            operation: CopyOperation::Copy,
            conflict_policy: ConflictPolicy::Overwrite,
            thread_mode: ThreadMode::Fixed(4),
            verify_checksum: true,
            preserve_timestamps: true,
        };
        let prog = FastCopyProgress::new();
        let report = execute_fast_copy(&cfg, &prog).unwrap();

        assert!(!report.was_cancelled);
        assert!(report.failures.is_empty());
        assert_eq!(report.files_copied, 26);
        assert_eq!(report.files_verified, 26);
        assert_eq!(report.bytes_copied, large_size as u64 + 25 * 4096);

        let copied_large = fs::read(dst.join("src").join("movie.bin")).unwrap();
        assert_eq!(copied_large, large_data);

        let _ = fs::remove_dir_all(&root);
    }

    #[test]
    fn test_conflict_policies_smart_skip_overwrite_and_autorename() {
        let root = make_temp_copy_dir("conflicts");
        let src = root.join("src");
        let dst = root.join("dst");
        fs::create_dir_all(&src).unwrap();
        fs::create_dir_all(&dst).unwrap();

        let src_file = src.join("note.txt");
        fs::write(&src_file, b"hello world v1").unwrap();

        // Copy pertama
        let mut cfg = FastCopyConfig {
            sources: vec![src_file.clone()],
            dest_dir: dst.clone(),
            operation: CopyOperation::Copy,
            conflict_policy: ConflictPolicy::SmartSkip,
            thread_mode: ThreadMode::Auto,
            verify_checksum: false,
            preserve_timestamps: true,
        };
        let r1 = execute_fast_copy(&cfg, &FastCopyProgress::new()).unwrap();
        assert_eq!(r1.files_copied, 1);

        // SmartSkip pada file identik -> dilewati
        let r2 = execute_fast_copy(&cfg, &FastCopyProgress::new()).unwrap();
        assert_eq!(r2.files_skipped, 1);
        assert_eq!(r2.files_copied, 0);

        // Ubah isi sumber -> SmartSkip menimpa karena ukuran berubah
        fs::write(&src_file, b"hello world version 2 longer").unwrap();
        let r3 = execute_fast_copy(&cfg, &FastCopyProgress::new()).unwrap();
        assert_eq!(r3.files_copied, 1);
        assert_eq!(
            fs::read(dst.join("note.txt")).unwrap(),
            b"hello world version 2 longer"
        );

        // SkipExisting -> lewati meski berubah
        fs::write(&src_file, b"v3").unwrap();
        cfg.conflict_policy = ConflictPolicy::SkipExisting;
        let r4 = execute_fast_copy(&cfg, &FastCopyProgress::new()).unwrap();
        assert_eq!(r4.files_skipped, 1);
        assert_eq!(
            fs::read(dst.join("note.txt")).unwrap(),
            b"hello world version 2 longer"
        );

        // AutoRename -> buat note (1).txt
        cfg.conflict_policy = ConflictPolicy::AutoRename;
        let r5 = execute_fast_copy(&cfg, &FastCopyProgress::new()).unwrap();
        assert_eq!(r5.files_copied, 1);
        assert_eq!(fs::read(dst.join("note (1).txt")).unwrap(), b"v3");

        let _ = fs::remove_dir_all(&root);
    }

    #[test]
    fn test_move_instant_and_cross_dir_preserves_data_and_cleans_source() {
        let root = make_temp_copy_dir("move_ok");
        let src_dir = root.join("folder_a");
        let dst_dir = root.join("dest");
        fs::create_dir_all(&src_dir).unwrap();
        fs::create_dir_all(&dst_dir).unwrap();
        fs::write(src_dir.join("data.bin"), b"payload_123").unwrap();

        let cfg = FastCopyConfig {
            sources: vec![src_dir.clone()],
            dest_dir: dst_dir.clone(),
            operation: CopyOperation::Move,
            conflict_policy: ConflictPolicy::Overwrite,
            thread_mode: ThreadMode::Auto,
            verify_checksum: false,
            preserve_timestamps: true,
        };
        let rep = execute_fast_copy(&cfg, &FastCopyProgress::new()).unwrap();
        assert!(rep.failures.is_empty());
        assert_eq!(rep.instant_moved, 1);
        assert!(!src_dir.exists());
        assert_eq!(
            fs::read(dst_dir.join("folder_a").join("data.bin")).unwrap(),
            b"payload_123"
        );

        let _ = fs::remove_dir_all(&root);
    }

    #[test]
    fn test_self_copy_into_subdirectory_blocked() {
        let root = make_temp_copy_dir("self_guard");
        let sub = root.join("inside");
        fs::create_dir_all(&sub).unwrap();

        assert!(is_self_or_subdir(&root, &root));
        assert!(is_self_or_subdir(&root, &sub));
        assert!(!is_self_or_subdir(&sub, &root));

        let cfg = FastCopyConfig {
            sources: vec![root.clone()],
            dest_dir: sub.clone(),
            operation: CopyOperation::Copy,
            conflict_policy: ConflictPolicy::Overwrite,
            thread_mode: ThreadMode::Auto,
            verify_checksum: false,
            preserve_timestamps: true,
        };
        let res = execute_fast_copy(&cfg, &FastCopyProgress::new());
        assert!(res.is_err());

        let _ = fs::remove_dir_all(&root);
    }

    #[test]
    fn test_cancel_mid_transfer_stops_cleanly() {
        let root = make_temp_copy_dir("cancel");
        let src = root.join("a.bin");
        let dst = root.join("out");
        fs::create_dir_all(&dst).unwrap();
        fs::write(&src, vec![7u8; 4096]).unwrap();

        let prog = FastCopyProgress::new();
        prog.cancel();
        let cfg = FastCopyConfig {
            sources: vec![src],
            dest_dir: dst.clone(),
            operation: CopyOperation::Copy,
            conflict_policy: ConflictPolicy::Overwrite,
            thread_mode: ThreadMode::Auto,
            verify_checksum: false,
            preserve_timestamps: true,
        };
        let rep = execute_fast_copy(&cfg, &prog).unwrap();
        assert!(rep.was_cancelled);
        assert_eq!(rep.files_copied, 0);
        assert!(!dst.join("a.bin").exists());

        let _ = fs::remove_dir_all(&root);
    }
}
