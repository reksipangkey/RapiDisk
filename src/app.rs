use crate::core::cleaner::{
    build_all_targets, empty_recycle_bin_with_progress, execute_clean_with_progress,
    query_recycle_bin, scan_targets_with_progress, CleanMode, CleanReport, CleanTarget,
    CleanerCategory, CleanerProgress, CleanerProgressKind, DeletePreference, RecycleBinProgress,
    TargetScanOutcome,
};
use crate::core::config::{config_dir, load_config, save_config, RapiDiskConfig};
use crate::core::disk_temp::{
    query_hardware_for_letters, DiskHardwareInfo, DiskTempHealth, DiskTempStatus,
};
use crate::core::drives::{list_drives, DriveHealth, DriveInfo};
use crate::core::duplicates::{
    execute_duplicate_delete, scan_duplicates, DupDeleteMode, DuplicateDeleteReport,
    DuplicateScanConfig, DuplicateScanProgress, DuplicateScanResult,
};
use crate::core::elevation;
use crate::core::fast_copy::{
    execute_fast_copy, CopyOperation, FastCopyConfig, FastCopyProgress, FastCopyReport,
};
use crate::core::format::{
    format_bytes, format_count, open_in_explorer, open_recycle_bin, open_select_in_explorer,
    open_with_default_app,
};
use crate::core::history::{load_history, save_history, HistoryKind, HistoryStore};
use crate::core::maintenance::{
    launch_disk_cleanup, launch_dism_component_cleanup, open_storage_sense, query_compact_os_status,
};
use crate::core::preview::{load_file_preview, PreviewData};
use crate::core::relocate::{
    execute_dev_relocation, inspect_relocation_overview, suggest_dev_cache_dir, DevToolKind,
    RelocateResult, RelocationOverview,
};
use crate::core::safety::{normalize_windows_path, validate_custom_target_dir};
use crate::core::scanner::{
    delete_item_to_recycle_bin, scan_directory_parallel, ScanProgress, ScanResult,
    LARGE_FILE_THRESHOLD_BYTES, MAX_LARGE_FILES,
};
use crate::core::shell_integration::{
    install_explorer_menu, query_explorer_menu_status, read_clipboard_files, spawn_ipc_server,
    uninstall_explorer_menu, CliLaunchCommand, DEFAULT_IPC_PIPE_NAME,
};
use crate::core::temp_log::{load_temp_log, now_unix_secs, save_temp_log, TempLogStore};
use crate::core::updater::{
    check_latest_release, current_app_version, download_and_verify_installer, launch_installer,
    open_url_in_browser, ReleaseInfo, UpdateDownloadProgress,
};
use crate::ui::analyzer_view::{
    show_analyzer_delete_modal, AnalyzerAction, AnalyzerState, AnalyzerSubView,
    PendingAnalyzerDelete,
};
use crate::ui::cleaner_view::{
    show_clean_report_modal, show_cleaner_sticky_bar, show_permanent_confirm_modal,
    visible_cleaner_target_ids, CleanerAction, CleanerUiInputs,
};
use crate::ui::dashboard::{DashboardAction, DashboardAnimState};
use crate::ui::duplicates_view::{
    show_duplicates_confirm_modal, show_duplicates_sticky_bar, DuplicatesAction, DuplicatesUiState,
};
use crate::ui::dwm::apply_dark_titlebar;
use crate::ui::fast_copy_view::{FastCopyAction, FastCopyUiState};
use crate::ui::history_view::{HistoryAction, HistorySubTab, HistoryUiState};
use crate::ui::icons::IconKind;
use crate::ui::maintenance_view::{MaintenanceAction, MaintenanceUiState};
use crate::ui::preview_panel::{
    show_preview_inspector_panel, show_preview_lightbox_modal, PreviewAction, PreviewUiState,
};
use crate::ui::shortcuts::{
    move_focus_row, resolve_analyzer_delete_targets, show_shortcuts_modal,
};
use crate::ui::sidebar::{show_sidebar, SidebarAction, SidebarBadges};
use crate::ui::theme::{apply_theme, setup_fonts, ACCENT_CYAN, STATUS_EMERALD, STATUS_ROSE};
use crate::ui::toast::ToastManager;
use crate::ui::update_modal::{show_update_modal, UpdateAction, UpdateUiState};
use crate::ui::views::{show_main_content, MainContentAction};
use eframe::egui;
use std::collections::{HashMap, HashSet};
use std::path::PathBuf;
use std::sync::mpsc::{self, Receiver, Sender};
use std::time::{Duration, Instant};

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum NavTab {
    Dashboard,
    Cleaner,
    Analyzer,
    Duplicates,
    FastCopy,
    Maintenance,
    History,
}

impl NavTab {
    pub const ALL: [NavTab; 7] = [
        NavTab::Dashboard,
        NavTab::Cleaner,
        NavTab::Analyzer,
        NavTab::Duplicates,
        NavTab::FastCopy,
        NavTab::Maintenance,
        NavTab::History,
    ];

    pub fn label(self) -> &'static str {
        match self {
            NavTab::Dashboard => "Dasbor",
            NavTab::Cleaner => "Pembersih",
            NavTab::Analyzer => "Analisis Disk",
            NavTab::Duplicates => "File Duplikat",
            NavTab::FastCopy => "Salin Cepat",
            NavTab::Maintenance => "Pemeliharaan",
            NavTab::History => "Riwayat & Log",
        }
    }

    pub fn title(self) -> &'static str {
        match self {
            NavTab::Dashboard => "Dasbor Drive",
            NavTab::Cleaner => "Pembersih Terkurasi",
            NavTab::Analyzer => "Analisis Disk Visual",
            NavTab::Duplicates => "Analisa File Duplikat",
            NavTab::FastCopy => "Salin & Pindah Cepat",
            NavTab::Maintenance => "Pemeliharaan & Relokasi Cache",
            NavTab::History => "Riwayat & Log Aktivitas",
        }
    }

    pub fn subtitle(self) -> &'static str {
        match self {
            NavTab::Dashboard => "Ringkasan kesehatan seluruh drive dan potensi optimasi ruang.",
            NavTab::Cleaner => {
                "Bersihkan target Aman, Browser/Kreatif, Sistem (Admin), dan Target Kustom."
            }
            NavTab::Analyzer => "Peta treemap interaktif, pratinjau media, dan daftar file terbesar.",
            NavTab::Duplicates => {
                "Temukan berkas identik 100% (SHA-256 3-tahap), anti-hardlink NTFS, & Smart Auto-Select."
            }
            NavTab::FastCopy => {
                "Transfer file besar (pipeline 8 MB + pra-alokasi NTFS) & ribuan file paralel."
            }
            NavTab::Maintenance => {
                "Pemeliharaan Windows (DISM, cleanmgr, Compact OS) & relokasi cache ke drive lega."
            }
            NavTab::History => "Catatan permanen seluruh sesi simulasi, pembersihan, dan relokasi.",
        }
    }

    pub fn icon(self) -> IconKind {
        match self {
            NavTab::Dashboard => IconKind::Dashboard,
            NavTab::Cleaner => IconKind::Cleaner,
            NavTab::Analyzer => IconKind::Analyzer,
            NavTab::Duplicates => IconKind::Duplicates,
            NavTab::FastCopy => IconKind::FastCopy,
            NavTab::Maintenance => IconKind::Maintenance,
            NavTab::History => IconKind::History,
        }
    }
}

enum AnalyzerScanMode {
    FullRoot,
    SubtreeInPlace { target_path: PathBuf },
}

enum BgEvent {
    ScanFinished {
        drives: Vec<DriveInfo>,
        discovered: Vec<CleanTarget>,
        outcomes: Vec<TargetScanOutcome>,
        recycle_bin: (u64, u64),
        notify_toast: bool,
        cancelled: bool,
    },
    CleanFinished {
        report: CleanReport,
    },
    RecycleBinEmptied {
        initial_bytes: u64,
        initial_items: u64,
        remaining_bytes: u64,
        remaining_items: u64,
        result: Result<bool, String>,
    },
    AnalyzerFinished {
        mode: AnalyzerScanMode,
        outcome: Result<ScanResult, String>,
    },
    AnalyzerDeleteFinished {
        succeeded: Vec<PendingAnalyzerDelete>,
        failed: Vec<(PendingAnalyzerDelete, String)>,
    },
    PreviewLoaded {
        request_id: u64,
        data: PreviewData,
    },
    CompactOsFinished {
        outcome: Result<String, String>,
    },
    RelocationOverviewFinished {
        overview: RelocationOverview,
    },
    RelocateFinished {
        outcome: Result<RelocateResult, String>,
    },
    FastCopyFinished {
        outcome: Result<FastCopyReport, String>,
    },
    UpdateCheckFinished {
        manual: bool,
        outcome: Result<Option<ReleaseInfo>, String>,
    },
    UpdateDownloadFinished {
        outcome: Result<PathBuf, String>,
    },
    DiskTempsUpdated {
        readings: HashMap<String, DiskHardwareInfo>,
    },
    DuplicateScanFinished {
        result: DuplicateScanResult,
    },
    DuplicateDeleteFinished {
        report: DuplicateDeleteReport,
    },
    ShellCommandReceived(CliLaunchCommand),
}

pub struct RapiDiskApp {
    active_tab: NavTab,
    is_admin: bool,
    drives: Vec<DriveInfo>,
    config: RapiDiskConfig,
    targets: Vec<CleanTarget>,
    cleaner_inputs: CleanerUiInputs,
    delete_pref: DeletePreference,
    confirm_permanent_open: bool,
    confirm_permanent_checked: bool,
    is_scanning: bool,
    is_cleaning: bool,
    cleaner_progress: Option<CleanerProgress>,
    active_report: Option<CleanReport>,
    analyzer: AnalyzerState,
    duplicates: DuplicatesUiState,
    preview: PreviewUiState,
    fast_copy: FastCopyUiState,
    maintenance: MaintenanceUiState,
    history_store: HistoryStore,
    temp_log: TempLogStore,
    history_ui: HistoryUiState,
    dashboard_anim: DashboardAnimState,
    shortcuts_modal_open: bool,
    pending_page_scroll_y: f32,
    update_ui: UpdateUiState,
    last_temp_poll: Instant,
    last_temp_log_save: Instant,
    is_polling_temps: bool,
    warned_hot_disks: HashSet<u32>,
    spike_cooldowns: HashMap<String, Instant>,
    last_shell_batch_at: Option<Instant>,
    toasts: ToastManager,
    brand_icon: Option<egui::TextureHandle>,
    bg_tx: Sender<BgEvent>,
    bg_rx: Receiver<BgEvent>,
}

impl RapiDiskApp {
    pub fn new(cc: &eframe::CreationContext<'_>, initial_cmd: CliLaunchCommand) -> Self {
        let _loaded_fonts = setup_fonts(&cc.egui_ctx);
        apply_theme(&cc.egui_ctx);
        apply_dark_titlebar(cc);

        let brand_icon = image::load_from_memory(crate::APP_ICON_PNG).ok().map(|img| {
            let rgba = img.into_rgba8();
            let size = [rgba.width() as usize, rgba.height() as usize];
            let color_image = egui::ColorImage::from_rgba_unmultiplied(size, rgba.as_raw());
            cc.egui_ctx.load_texture(
                "rapidisk_brand_icon",
                color_image,
                egui::TextureOptions::LINEAR,
            )
        });

        let is_admin = elevation::is_elevated();
        let drives = list_drives();
        let config = load_config();
        let targets = build_all_targets(&config);
        let history_store = load_history();
        let temp_log = load_temp_log();
        let (bg_tx, bg_rx) = mpsc::channel();

        let mut analyzer = AnalyzerState::default();
        if let Some(first_drv) = drives.first() {
            analyzer.path_input = first_drv.root_path.display().to_string();
        }

        let mut maintenance = MaintenanceUiState::default();
        maintenance.npm_dest = suggest_dev_cache_dir(&drives, "npm-cache");
        maintenance.pnpm_dest = suggest_dev_cache_dir(&drives, "pnpm-store");
        let (rb_size, rb_items) = query_recycle_bin();
        maintenance.recycle_bin_size = rb_size;
        maintenance.recycle_bin_items = rb_items;

        let mut fast_copy = FastCopyUiState::default();
        fast_copy.explorer_menu_status = query_explorer_menu_status();

        let mut app = Self {
            active_tab: NavTab::Dashboard,
            is_admin,
            drives,
            config,
            targets,
            cleaner_inputs: CleanerUiInputs::default(),
            delete_pref: DeletePreference::RecycleBin,
            confirm_permanent_open: false,
            confirm_permanent_checked: false,
            is_scanning: false,
            is_cleaning: false,
            cleaner_progress: None,
            active_report: None,
            analyzer,
            duplicates: DuplicatesUiState::default(),
            preview: PreviewUiState::default(),
            fast_copy,
            maintenance,
            history_store,
            temp_log,
            history_ui: HistoryUiState::default(),
            dashboard_anim: DashboardAnimState::new(),
            shortcuts_modal_open: false,
            pending_page_scroll_y: 0.0,
            update_ui: UpdateUiState::default(),
            last_temp_poll: Instant::now(),
            last_temp_log_save: Instant::now(),
            is_polling_temps: false,
            warned_hot_disks: HashSet::new(),
            spike_cooldowns: HashMap::new(),
            last_shell_batch_at: None,
            toasts: ToastManager::default(),
            brand_icon,
            bg_tx,
            bg_rx,
        };

        // Nyalakan server Named Pipe IPC untuk menerima burst klik kanan Windows Explorer
        let ipc_tx = app.bg_tx.clone();
        let ipc_ctx = cc.egui_ctx.clone();
        spawn_ipc_server(DEFAULT_IPC_PIPE_NAME.to_owned(), move |cmd| {
            let _ = ipc_tx.send(BgEvent::ShellCommandReceived(cmd));
            ipc_ctx.request_repaint();
        });

        app.record_temp_samples_and_alerts(true);
        app.check_hot_disk_warnings();
        app.start_background_scan(&cc.egui_ctx, false);
        if app.config.auto_check_updates {
            app.start_update_check(&cc.egui_ctx, false);
        }
        if !matches!(initial_cmd, CliLaunchCommand::Normal) {
            app.handle_shell_command(&cc.egui_ctx, initial_cmd);
        }
        app
    }

    fn record_history(
        &mut self,
        kind: HistoryKind,
        title: impl Into<String>,
        summary: impl Into<String>,
        reclaimed_bytes: u64,
        files_affected: u64,
        skipped_locked: u64,
        details: Vec<String>,
    ) {
        self.history_store.record(
            kind,
            title,
            summary,
            reclaimed_bytes,
            files_affected,
            skipped_locked,
            details,
        );
        let _ = save_history(&self.history_store);
    }

    fn rebuild_targets_preserving_selection(&mut self) {
        let prev_sel: HashMap<String, bool> = self
            .targets
            .iter()
            .map(|t| (t.id.clone(), t.selected))
            .collect();
        let prev_loc_sel: HashMap<(String, String), bool> = self
            .targets
            .iter()
            .flat_map(|t| {
                t.locations
                    .iter()
                    .map(|l| ((t.id.clone(), normalize_windows_path(&l.path)), l.selected))
            })
            .collect();
        let mut rebuilt = build_all_targets(&self.config);
        for t in &mut rebuilt {
            if let Some(&was_selected) = prev_sel.get(&t.id) {
                t.selected = was_selected;
            }
            for loc in &mut t.locations {
                let key = (t.id.clone(), normalize_windows_path(&loc.path));
                if let Some(&was_loc_sel) = prev_loc_sel.get(&key) {
                    loc.selected = was_loc_sel;
                }
            }
        }
        self.targets = rebuilt;
    }

    fn request_admin_elevation(&mut self, ctx: &egui::Context) {
        if self.is_admin {
            self.toasts.info(
                "Sudah di Mode Admin",
                Some("Hak akses Administrator sudah aktif.".to_owned()),
            );
            return;
        }
        match elevation::relaunch_as_admin() {
            Ok(()) => {
                ctx.send_viewport_cmd(egui::ViewportCommand::Close);
            }
            Err(err) => {
                self.toasts.warning("Elevasi Mode Admin", Some(err));
            }
        }
    }

    fn start_background_scan(&mut self, ctx: &egui::Context, notify_toast: bool) {
        if self.is_scanning || self.is_cleaning {
            return;
        }
        self.is_scanning = true;
        let progress = CleanerProgress::new(CleanerProgressKind::Scan, self.targets.len(), 0, 0);
        self.cleaner_progress = Some(progress.clone());

        let config_snapshot = self.config.clone();
        let whitelist_snapshot = self.config.whitelist_paths();
        let tx = self.bg_tx.clone();
        let repaint_ctx = ctx.clone();

        std::thread::spawn(move || {
            let drives = list_drives();
            let discovered = build_all_targets(&config_snapshot);
            let (outcomes, cancelled) =
                scan_targets_with_progress(&discovered, &whitelist_snapshot, Some(&progress));
            let recycle_bin = query_recycle_bin();
            let _ = tx.send(BgEvent::ScanFinished {
                drives,
                discovered,
                outcomes,
                recycle_bin,
                notify_toast,
                cancelled,
            });
            repaint_ctx.request_repaint();
        });
    }

    fn start_background_clean(&mut self, ctx: &egui::Context, mode: CleanMode) {
        if self.is_scanning || self.is_cleaning {
            return;
        }
        let selected_targets: Vec<&CleanTarget> = self
            .targets
            .iter()
            .filter(|t| t.selected && !t.is_locked_for_user(self.is_admin))
            .collect();
        let selected_count = selected_targets.len();
        if selected_count == 0 {
            self.toasts.warning(
                "Belum Ada Target Dipilih",
                Some("Centang minimal satu target pembersih terlebih dahulu.".to_owned()),
            );
            return;
        }

        let est_files: u64 = selected_targets.iter().map(|t| t.selected_files()).sum();
        let est_bytes: u64 = selected_targets.iter().map(|t| t.selected_bytes()).sum();

        self.is_cleaning = true;
        let progress = CleanerProgress::new(
            CleanerProgressKind::from(mode),
            selected_count,
            est_files,
            est_bytes,
        );
        self.cleaner_progress = Some(progress.clone());

        let targets_snapshot = self.targets.clone();
        let whitelist_snapshot = self.config.whitelist_paths();
        let is_admin = self.is_admin;
        let tx = self.bg_tx.clone();
        let repaint_ctx = ctx.clone();

        std::thread::spawn(move || {
            let report = execute_clean_with_progress(
                &targets_snapshot,
                mode,
                &whitelist_snapshot,
                is_admin,
                Some(&progress),
            );
            let _ = tx.send(BgEvent::CleanFinished { report });
            repaint_ctx.request_repaint();
        });
    }

    fn start_empty_recycle_bin(&mut self, ctx: &egui::Context) {
        if self.maintenance.recycle_bin_progress.is_some() {
            return;
        }
        let (initial_bytes, initial_items) = query_recycle_bin();
        if initial_bytes == 0 && initial_items == 0 {
            self.maintenance.recycle_bin_size = 0;
            self.maintenance.recycle_bin_items = 0;
            self.toasts.info(
                "Recycle Bin Sudah Kosong",
                Some("Tidak ada item di Recycle Bin untuk dikosongkan.".to_owned()),
            );
            return;
        }

        let progress = RecycleBinProgress::new(initial_bytes, initial_items);
        self.maintenance.recycle_bin_progress = Some(progress.clone());
        let tx = self.bg_tx.clone();
        let repaint_ctx = ctx.clone();

        std::thread::spawn(move || {
            let result = empty_recycle_bin_with_progress(Some(&progress), None);
            let (remaining_bytes, remaining_items) = query_recycle_bin();
            let _ = tx.send(BgEvent::RecycleBinEmptied {
                initial_bytes,
                initial_items,
                remaining_bytes,
                remaining_items,
                result,
            });
            repaint_ctx.request_repaint();
        });
    }

    fn start_analyzer_scan(&mut self, ctx: &egui::Context, path: PathBuf) {
        if self.analyzer.is_busy() {
            return;
        }
        if !path.exists() || !path.is_dir() {
            self.toasts.error(
                "Path Tidak Valid",
                Some(format!("Folder/drive tidak ditemukan: {}", path.display())),
            );
            return;
        }

        // Jika memindai root yang sama (Pindai Ulang Drive), lepas pohon lama segera agar
        // tidak ada dua pohon raksasa bersamaan di RAM. Jika root berbeda, parkirkan ke cache (move, tanpa clone).
        let new_root_norm = normalize_windows_path(&path);
        let is_same_root = self
            .analyzer
            .result
            .as_ref()
            .map(|r| normalize_windows_path(&r.root.path) == new_root_norm)
            .unwrap_or(false);
        if is_same_root {
            self.analyzer.result = None;
        } else {
            self.analyzer.park_current_in_cache();
        }
        self.analyzer.drop_cached_drive(&path);

        let progress = ScanProgress::new();
        self.analyzer.path_input = path.display().to_string();
        self.analyzer.is_scanning = true;
        self.analyzer.scanning_label = Some(format!("Memindai penuh {}...", path.display()));
        self.analyzer.active_progress = Some(progress.clone());
        self.analyzer.nav_indices.clear();
        self.analyzer.clear_selection();
        self.analyzer.release_flat_cache();
        self.preview.close();

        let tx = self.bg_tx.clone();
        let repaint_ctx = ctx.clone();

        std::thread::spawn(move || {
            let outcome = scan_directory_parallel(path, progress, LARGE_FILE_THRESHOLD_BYTES);
            let _ = tx.send(BgEvent::AnalyzerFinished {
                mode: AnalyzerScanMode::FullRoot,
                outcome,
            });
            repaint_ctx.request_repaint();
        });
    }

    fn start_analyzer_subtree_rescan(&mut self, ctx: &egui::Context, target_path: PathBuf) {
        if self.analyzer.is_busy() {
            return;
        }
        if !target_path.exists() || !target_path.is_dir() {
            self.toasts.error(
                "Folder Tidak Ditemukan",
                Some(format!("Folder mungkin sudah dihapus: {}", target_path.display())),
            );
            return;
        }

        let folder_name = target_path
            .file_name()
            .map(|n| n.to_string_lossy().into_owned())
            .filter(|s| !s.is_empty())
            .unwrap_or_else(|| target_path.display().to_string());

        let progress = ScanProgress::new();
        self.analyzer.is_scanning = true;
        self.analyzer.scanning_label = Some(format!("Memindai ulang folder {folder_name}..."));
        self.analyzer.active_progress = Some(progress.clone());

        let tx = self.bg_tx.clone();
        let repaint_ctx = ctx.clone();
        let scan_target = target_path.clone();

        std::thread::spawn(move || {
            let outcome = scan_directory_parallel(scan_target, progress, LARGE_FILE_THRESHOLD_BYTES);
            let _ = tx.send(BgEvent::AnalyzerFinished {
                mode: AnalyzerScanMode::SubtreeInPlace { target_path },
                outcome,
            });
            repaint_ctx.request_repaint();
        });
    }

    fn select_drive_pill(&mut self, root_path: PathBuf) {
        if self.analyzer.is_busy() {
            return;
        }
        let target_norm = normalize_windows_path(&root_path);

        // Jika sudah berada di drive yang sama, cukup pastikan path_input bersih
        if let Some(curr) = &self.analyzer.result {
            if normalize_windows_path(&curr.root.path) == target_norm {
                self.analyzer.path_input = root_path.display().to_string();
                return;
            }
        }

        self.analyzer.path_input = root_path.display().to_string();

        if let Some(age_secs) = self.analyzer.restore_drive_from_cache(&root_path) {
            let age_str = if age_secs < 60 {
                format!("{age_secs} dtk lalu")
            } else {
                format!("{} mnt lalu", age_secs / 60)
            };
            self.analyzer.clear_selection();
            self.analyzer.anim.restart();
            self.preview.close();
            self.toasts.info(
                format!("Dimuat dari Cache ({})", root_path.display()),
                Some(format!("Dipindai {age_str}. Klik \"Pindai Ulang Drive\" untuk memperbarui.")),
            );
        }
    }

    fn cancel_analyzer_scan(&mut self) {
        if let Some(prog) = &self.analyzer.active_progress {
            prog.cancel();
            self.toasts.warning(
                "Membatalkan Pemindaian",
                Some("Menghentikan worker scanner secara aman...".to_owned()),
            );
        }
    }

    fn start_relocation_overview_scan(&mut self, ctx: &egui::Context) {
        if self.maintenance.overview_loading {
            return;
        }
        self.maintenance.overview_loading = true;
        let tx = self.bg_tx.clone();
        let repaint_ctx = ctx.clone();
        std::thread::spawn(move || {
            let overview = inspect_relocation_overview();
            let _ = tx.send(BgEvent::RelocationOverviewFinished { overview });
            repaint_ctx.request_repaint();
        });
    }

    fn start_compact_os_query(&mut self, ctx: &egui::Context) {
        if self.maintenance.compact_os_loading {
            return;
        }
        self.maintenance.compact_os_loading = true;
        let tx = self.bg_tx.clone();
        let repaint_ctx = ctx.clone();
        std::thread::spawn(move || {
            let outcome = query_compact_os_status();
            let _ = tx.send(BgEvent::CompactOsFinished { outcome });
            repaint_ctx.request_repaint();
        });
    }

    fn start_dev_relocation(
        &mut self,
        ctx: &egui::Context,
        tool: DevToolKind,
        dest: String,
        clean_old: bool,
    ) {
        if self.maintenance.relocating {
            return;
        }
        let dest_path = PathBuf::from(dest.trim());
        let old_path = match tool {
            DevToolKind::Npm => self.maintenance.overview.npm_current_path.clone(),
            DevToolKind::Pnpm => self.maintenance.overview.pnpm_current_path.clone(),
        }
        .map(PathBuf::from);
        let whitelist = self.config.whitelist_paths();

        self.maintenance.relocating = true;
        let tx = self.bg_tx.clone();
        let repaint_ctx = ctx.clone();
        std::thread::spawn(move || {
            let outcome = execute_dev_relocation(
                tool,
                &dest_path,
                old_path.as_deref(),
                clean_old,
                &whitelist,
            );
            let _ = tx.send(BgEvent::RelocateFinished { outcome });
            repaint_ctx.request_repaint();
        });
    }

    fn open_file_preview(&mut self, ctx: &egui::Context, path: PathBuf) {
        let req_id = self.preview.begin_load(path.clone());
        let tx = self.bg_tx.clone();
        let repaint_ctx = ctx.clone();

        std::thread::spawn(move || {
            let data = load_file_preview(&path);
            let _ = tx.send(BgEvent::PreviewLoaded {
                request_id: req_id,
                data,
            });
            repaint_ctx.request_repaint();
        });
    }

    fn active_previewable_files(&self) -> Vec<PathBuf> {
        match self.active_tab {
            NavTab::Analyzer => self.analyzer.current_previewable_files(),
            NavTab::Duplicates => self.duplicates.current_previewable_files(),
            _ => Vec::new(),
        }
    }

    fn preview_position_info(&self) -> Option<(usize, usize)> {
        let sel = self.preview.selected_path.as_ref()?;
        let sel_norm = normalize_windows_path(sel);
        let list = self.active_previewable_files();
        let pos = list
            .iter()
            .position(|p| normalize_windows_path(p) == sel_norm)?;
        Some((pos, list.len()))
    }

    fn navigate_preview(&mut self, ctx: &egui::Context, delta: isize) {
        let list = self.active_previewable_files();
        if list.len() <= 1 {
            return;
        }
        let current_idx = self
            .preview
            .selected_path
            .as_ref()
            .and_then(|sel| {
                let norm = normalize_windows_path(sel);
                list.iter().position(|p| normalize_windows_path(p) == norm)
            })
            .unwrap_or(0);
        let len = list.len() as isize;
        let next_idx = (current_idx as isize + delta).rem_euclid(len) as usize;
        let next_path = list[next_idx].clone();
        let next_norm = normalize_windows_path(&next_path);
        if self.active_tab == NavTab::Analyzer {
            if let Some(row_idx) = self.analyzer.find_visible_row_by_norm(&next_norm) {
                self.analyzer.focused_row = Some(row_idx);
                self.analyzer.scroll_to_focused = true;
            }
        } else if self.active_tab == NavTab::Duplicates {
            if let Some(row_idx) = self.duplicates.find_visible_row_by_norm(&next_norm) {
                self.duplicates.focused_row = Some(row_idx);
                self.duplicates.scroll_to_focused = true;
            }
        }
        self.open_file_preview(ctx, next_path);
    }

    fn handle_preview_action(&mut self, ctx: &egui::Context, action: PreviewAction) {
        match action {
            PreviewAction::None => {}
            PreviewAction::Close => {
                self.preview.close();
            }
            PreviewAction::NavigatePrev => {
                self.navigate_preview(ctx, -1);
            }
            PreviewAction::NavigateNext => {
                self.navigate_preview(ctx, 1);
            }
            PreviewAction::OpenDefaultApp(path) => {
                if let Err(err) = open_with_default_app(&path) {
                    self.toasts
                        .error("Gagal Membuka Aplikasi Default", Some(err));
                }
            }
            PreviewAction::SelectInExplorer(path) => {
                if let Err(err) = open_select_in_explorer(&path) {
                    self.toasts.error("Gagal Membuka Explorer", Some(err));
                }
            }
            PreviewAction::RequestDelete(item) => {
                if self.active_tab == NavTab::Duplicates {
                    let norm = normalize_windows_path(&item.path);
                    self.duplicates.selected_paths.insert(norm);
                    self.duplicates.confirm_danger_checked = false;
                    self.duplicates.confirm_modal_open = true;
                } else {
                    self.analyzer.pending_delete = Some(vec![item]);
                }
            }
        }
    }

    fn start_analyzer_delete_batch(
        &mut self,
        ctx: &egui::Context,
        items: Vec<PendingAnalyzerDelete>,
    ) {
        if items.is_empty() || self.analyzer.is_busy() {
            return;
        }
        self.analyzer.is_deleting = true;
        let wl = self.config.whitelist_paths();
        let tx = self.bg_tx.clone();
        let repaint_ctx = ctx.clone();

        std::thread::spawn(move || {
            let mut succeeded = Vec::new();
            let mut failed = Vec::new();
            for item in items {
                match delete_item_to_recycle_bin(&item.path, &wl) {
                    Ok(()) => succeeded.push(item),
                    Err(err) => failed.push((item, err)),
                }
            }
            let _ = tx.send(BgEvent::AnalyzerDeleteFinished { succeeded, failed });
            repaint_ctx.request_repaint();
        });
    }

    fn finish_analyzer_delete_batch(
        &mut self,
        ctx: &egui::Context,
        succeeded: Vec<PendingAnalyzerDelete>,
        failed: Vec<(PendingAnalyzerDelete, String)>,
    ) {
        self.analyzer.is_deleting = false;

        if !succeeded.is_empty() {
            let deleted_norms: Vec<String> = succeeded
                .iter()
                .map(|item| normalize_windows_path(&item.path))
                .collect();

            let preview_was_deleted = self
                .preview
                .selected_path
                .as_ref()
                .map(|p| {
                    let p_norm = normalize_windows_path(p);
                    deleted_norms.iter().any(|d| d == &p_norm)
                })
                .unwrap_or(false);

            if let Some(res) = &mut self.analyzer.result {
                // Simpan path folder yang sedang dibuka sebelum pengurutan ulang `children`
                let mut stay_dir = res
                    .root
                    .resolve_path_indices(&self.analyzer.nav_indices)
                    .path
                    .clone();

                for norm in &deleted_norms {
                    res.root.remove_by_norm_path(norm);
                }
                res.large_files.retain(|f| {
                    let f_norm = normalize_windows_path(&f.path);
                    !deleted_norms.iter().any(|d| d == &f_norm)
                });

                // Cari ulang indeks terbaru untuk folder yang sama (atau parent terdekat jika folder itu sendiri dihapus)
                let mut resolved_indices = None;
                loop {
                    let stay_norm = normalize_windows_path(&stay_dir);
                    if let Some(found) = res.root.find_indices_by_norm_path(&stay_norm) {
                        resolved_indices = Some(found);
                        break;
                    }
                    if let Some(parent) = stay_dir.parent() {
                        stay_dir = parent.to_path_buf();
                    } else {
                        break;
                    }
                }
                self.analyzer.nav_indices = resolved_indices.unwrap_or_default();
            }

            for norm in &deleted_norms {
                self.analyzer.selected_paths.remove(norm);
            }
            self.analyzer.last_selected_row = None;
            self.analyzer.release_flat_cache();

            if preview_was_deleted {
                self.preview.close();
            }

            let total_bytes: u64 = succeeded.iter().map(|i| i.size_on_disk).sum();
            let ok_count = succeeded.len() as u64;
            let fail_count = failed.len() as u64;

            let title = if succeeded.len() == 1 {
                format!("Hapus {}", succeeded[0].name)
            } else {
                format!("Hapus {} item (Analisis Disk)", succeeded.len())
            };
            let summary = if failed.is_empty() {
                "Dipindahkan ke Recycle Bin dari Tab Analisis Disk.".to_owned()
            } else {
                format!(
                    "{ok_count} item dipindahkan ke Recycle Bin • {fail_count} item gagal/terkunci."
                )
            };
            let mut details: Vec<String> = succeeded
                .iter()
                .take(8)
                .map(|i| i.path.display().to_string())
                .collect();
            if succeeded.len() > 8 {
                details.push(format!("... dan {} item lainnya", succeeded.len() - 8));
            }
            for (item, err) in failed.iter().take(4) {
                details.push(format!("Gagal ({}): {err}", item.name));
            }

            self.record_history(
                HistoryKind::AnalyzerDelete,
                title,
                summary,
                total_bytes,
                ok_count,
                fail_count,
                details,
            );

            if failed.is_empty() {
                if succeeded.len() == 1 {
                    self.toasts.success(
                        "Dipindahkan ke Recycle Bin",
                        Some(format!(
                            "{} ({}) berhasil dipindahkan.",
                            succeeded[0].name,
                            format_bytes(total_bytes)
                        )),
                    );
                } else {
                    self.toasts.success(
                        "Dipindahkan ke Recycle Bin",
                        Some(format!(
                            "{} item ({}) berhasil dipindahkan.",
                            succeeded.len(),
                            format_bytes(total_bytes)
                        )),
                    );
                }
            } else {
                self.toasts.warning(
                    "Sebagian Item Dipindahkan",
                    Some(format!(
                        "{} item ({}) berhasil • {} item gagal/terkunci.",
                        succeeded.len(),
                        format_bytes(total_bytes),
                        failed.len()
                    )),
                );
            }
            self.start_background_scan(ctx, false);
        } else if !failed.is_empty() {
            let msg = if failed.len() == 1 {
                failed[0].1.clone()
            } else {
                format!(
                    "{} item gagal dipindahkan (contoh: {} — {}).",
                    failed.len(),
                    failed[0].0.name,
                    failed[0].1
                )
            };
            self.toasts
                .error("Gagal Memindahkan ke Recycle Bin", Some(msg));
        }
    }

    fn poll_background_events(&mut self, ctx: &egui::Context) {
        while let Ok(event) = self.bg_rx.try_recv() {
            match event {
                BgEvent::ScanFinished {
                    drives,
                    mut discovered,
                    outcomes,
                    recycle_bin,
                    notify_toast,
                    cancelled,
                } => {
                    self.is_scanning = false;
                    self.cleaner_progress = None;
                    self.drives = drives;
                    self.last_temp_poll = Instant::now();
                    self.record_temp_samples_and_alerts(false);
                    self.check_hot_disk_warnings();
                    self.maintenance.recycle_bin_size = recycle_bin.0;
                    self.maintenance.recycle_bin_items = recycle_bin.1;

                    if cancelled {
                        self.toasts.info(
                            "Pemindaian Dibatalkan",
                            Some("Pemindaian target pembersih dihentikan oleh pengguna.".to_owned()),
                        );
                        continue;
                    }

                    let prev_target_state: HashMap<String, (bool, bool)> = self
                        .targets
                        .iter()
                        .map(|t| (t.id.clone(), (t.scanned, t.selected)))
                        .collect();
                    let prev_loc_state: HashMap<(String, String), bool> = self
                        .targets
                        .iter()
                        .filter(|t| t.scanned)
                        .flat_map(|t| {
                            t.locations.iter().map(|l| {
                                ((t.id.clone(), normalize_windows_path(&l.path)), l.selected)
                            })
                        })
                        .collect();
                    let mut outcome_map: HashMap<String, TargetScanOutcome> = outcomes
                        .into_iter()
                        .map(|o| (o.id.clone(), o))
                        .collect();

                    for target in &mut discovered {
                        if let Some(outcome) = outcome_map.remove(&target.id) {
                            target.size_bytes = outcome.size_bytes;
                            target.file_count = outcome.file_count;
                            target.skipped_reparse = outcome.skipped_reparse;
                            target.running_processes = outcome.running_processes;
                            target.locations = outcome.locations;
                            target.scanned = true;
                        }

                        let has_content = target.size_bytes > 0 || target.file_count > 0;
                        let is_safe = matches!(target.category, CleanerCategory::Safe);
                        let is_custom = matches!(target.category, CleanerCategory::Custom);
                        let (was_scanned, prev_sel) = prev_target_state
                            .get(&target.id)
                            .copied()
                            .unwrap_or((false, false));

                        if !target.locations.is_empty() {
                            for loc in &mut target.locations {
                                let loc_has_content = loc.size_bytes > 0 || loc.file_count > 0;
                                let key = (target.id.clone(), normalize_windows_path(&loc.path));
                                if was_scanned {
                                    if let Some(&prev_l) = prev_loc_state.get(&key) {
                                        loc.selected = prev_l && (loc_has_content || is_custom);
                                    } else {
                                        loc.selected = is_safe && loc_has_content;
                                    }
                                } else {
                                    loc.selected = is_safe && loc_has_content;
                                }
                            }
                            target.sync_selected_from_locations();
                        } else if was_scanned {
                            target.selected = prev_sel && (has_content || is_custom);
                        } else {
                            target.selected = is_safe && has_content;
                        }
                    }

                    self.targets = discovered;

                    let total_bytes: u64 = self.targets.iter().map(|t| t.size_bytes).sum();
                    if self.active_tab == NavTab::Dashboard {
                        self.dashboard_anim.restart();
                    }
                    if notify_toast {
                        let non_empty = self
                            .targets
                            .iter()
                            .filter(|t| t.size_bytes > 0 || t.file_count > 0)
                            .count();
                        self.toasts.success(
                            "Pemindaian Selesai",
                            Some(format!(
                                "{} drive • {} target berisi • Potensi hemat {}.",
                                self.drives.len(),
                                non_empty,
                                format_bytes(total_bytes)
                            )),
                        );
                    }
                }
                BgEvent::CleanFinished { report } => {
                    self.is_cleaning = false;
                    self.cleaner_progress = None;
                    let hist_kind = match report.mode {
                        CleanMode::DryRun => HistoryKind::DryRun,
                        CleanMode::RecycleBin => HistoryKind::CleanRecycleBin,
                        CleanMode::Permanent => HistoryKind::CleanPermanent,
                    };
                    let cancel_suffix = if report.cancelled { " • Dibatalkan" } else { "" };
                    let title = format!(
                        "{} ({} target){cancel_suffix}",
                        report.mode.label(),
                        report.targets_count
                    );
                    let summary = format!(
                        "{} berkas diproses • {} terkunci dilewati",
                        format_count(report.files_processed),
                        format_count(report.skipped_locked)
                    );
                    let details: Vec<String> = report
                        .locked_samples
                        .iter()
                        .take(5)
                        .map(|s| format!("Terkunci: {s}"))
                        .collect();

                    self.record_history(
                        hist_kind,
                        title,
                        summary,
                        report.reclaimed_bytes,
                        report.files_processed,
                        report.skipped_locked,
                        details,
                    );

                    if report.cancelled {
                        self.toasts.warning(
                            if report.mode == CleanMode::DryRun {
                                "Simulasi Dibatalkan"
                            } else {
                                "Pembersihan Dibatalkan Sebagian"
                            },
                            Some(format!(
                                "{} ({} file) sempat diproses sebelum dibatalkan.",
                                format_bytes(report.reclaimed_bytes),
                                format_count(report.files_processed)
                            )),
                        );
                        if report.mode != CleanMode::DryRun
                            && (report.files_processed > 0 || report.reclaimed_bytes > 0)
                        {
                            self.start_background_scan(ctx, false);
                        }
                    } else {
                        match report.mode {
                            CleanMode::DryRun => {
                                self.toasts.info(
                                    "Simulasi (Dry-Run) Selesai",
                                    Some(format!(
                                        "Estimasi hemat {} ({} file, {} terkunci).",
                                        format_bytes(report.reclaimed_bytes),
                                        format_count(report.files_processed),
                                        format_count(report.skipped_locked)
                                    )),
                                );
                            }
                            CleanMode::RecycleBin | CleanMode::Permanent => {
                                let dest = if report.mode == CleanMode::Permanent {
                                    "dihapus permanen"
                                } else {
                                    "dipindahkan ke Recycle Bin"
                                };
                                if report.skipped_locked > 0 {
                                    self.toasts.warning(
                                        "Pembersihan Selesai (Sebagian Terkunci)",
                                        Some(format!(
                                            "{} {dest} • {} file terkunci dilewati.",
                                            format_bytes(report.reclaimed_bytes),
                                            format_count(report.skipped_locked)
                                        )),
                                    );
                                } else {
                                    self.toasts.success(
                                        "Pembersihan Selesai",
                                        Some(format!(
                                            "{} ({} file) {dest}.",
                                            format_bytes(report.reclaimed_bytes),
                                            format_count(report.files_processed)
                                        )),
                                    );
                                }
                                self.start_background_scan(ctx, false);
                            }
                        }
                    }
                    self.active_report = Some(report);
                }
                BgEvent::RecycleBinEmptied {
                    initial_bytes,
                    initial_items,
                    remaining_bytes,
                    remaining_items,
                    result,
                } => {
                    self.maintenance.recycle_bin_progress = None;
                    self.maintenance.recycle_bin_size = remaining_bytes;
                    self.maintenance.recycle_bin_items = remaining_items;
                    let freed_bytes = initial_bytes.saturating_sub(remaining_bytes);
                    let freed_items = initial_items.saturating_sub(remaining_items);
                    match result {
                        Ok(false) => {
                            self.record_history(
                                HistoryKind::Maintenance,
                                "Kosongkan Recycle Bin".to_owned(),
                                format!(
                                    "{} item dikosongkan dari Recycle Bin.",
                                    format_count(freed_items.max(initial_items))
                                ),
                                freed_bytes.max(initial_bytes),
                                freed_items.max(initial_items),
                                0,
                                vec![],
                            );
                            self.toasts.success(
                                "Recycle Bin Dikosongkan",
                                Some(format!(
                                    "{} dibebaskan.",
                                    format_bytes(freed_bytes.max(initial_bytes))
                                )),
                            );
                        }
                        Ok(true) => {
                            if freed_items > 0 || freed_bytes > 0 {
                                self.record_history(
                                    HistoryKind::Maintenance,
                                    "Kosongkan Recycle Bin • Dibatalkan".to_owned(),
                                    format!(
                                        "{} item dikosongkan sebelum dibatalkan • {} tersisa.",
                                        format_count(freed_items),
                                        format_count(remaining_items)
                                    ),
                                    freed_bytes,
                                    freed_items,
                                    0,
                                    vec![],
                                );
                            }
                            self.toasts.warning(
                                "Pengosongan Recycle Bin Dibatalkan",
                                Some(format!(
                                    "{} sempat dibebaskan • {} item tersisa.",
                                    format_bytes(freed_bytes),
                                    format_count(remaining_items)
                                )),
                            );
                        }
                        Err(err) => {
                            if freed_items > 0 || freed_bytes > 0 {
                                self.record_history(
                                    HistoryKind::Maintenance,
                                    "Kosongkan Recycle Bin (Sebagian)".to_owned(),
                                    format!(
                                        "{} item dikosongkan • {} tersisa.",
                                        format_count(freed_items),
                                        format_count(remaining_items)
                                    ),
                                    freed_bytes,
                                    freed_items,
                                    remaining_items,
                                    vec![err.clone()],
                                );
                            }
                            self.toasts
                                .error("Gagal Mengosongkan Recycle Bin", Some(err));
                        }
                    }
                    self.start_background_scan(ctx, false);
                }
                BgEvent::AnalyzerFinished { mode, outcome } => {
                    self.analyzer.is_scanning = false;
                    self.analyzer.scanning_label = None;
                    self.analyzer.active_progress = None;
                    match outcome {
                        Ok(res) => match mode {
                            AnalyzerScanMode::FullRoot => {
                                let cancelled = res.was_cancelled;
                                let total = format_bytes(res.root.size_on_disk);
                                let files = format_count(res.root.file_count);
                                let secs = res.elapsed_secs;
                                self.analyzer.result = Some(res);
                                self.analyzer.nav_indices.clear();
                                self.analyzer.release_flat_cache();
                                self.analyzer.anim.restart();

                                if cancelled {
                                    self.toasts.warning(
                                        "Analisis Dibatalkan",
                                        Some(format!(
                                            "Hasil parsial ditampilkan ({total}, {files} file)."
                                        )),
                                    );
                                } else {
                                    self.toasts.success(
                                        "Analisis Disk Selesai",
                                        Some(format!("{total} ({files} file) dalam {secs:.2} dtk.")),
                                    );
                                }
                            }
                            AnalyzerScanMode::SubtreeInPlace { target_path } => {
                                let target_norm = normalize_windows_path(&target_path);
                                let folder_name = res.root.name.clone();
                                let sub_total = format_bytes(res.root.size_on_disk);
                                let sub_files = format_count(res.root.file_count);
                                let secs = res.elapsed_secs;
                                let cancelled = res.was_cancelled;

                                if let Some(existing) = &mut self.analyzer.result {
                                    let stay_dir = existing
                                        .root
                                        .resolve_path_indices(&self.analyzer.nav_indices)
                                        .path
                                        .clone();
                                    let replaced = existing
                                        .root
                                        .replace_subtree_by_norm_path(&target_norm, res.root);
                                    if replaced {
                                        existing.large_files = existing.root.collect_large_files(
                                            LARGE_FILE_THRESHOLD_BYTES,
                                            MAX_LARGE_FILES,
                                        );
                                        existing.elapsed_secs = secs;
                                        existing.was_cancelled = cancelled;
                                        existing.scanned_at = std::time::Instant::now();

                                        // Pastikan posisi folder tetap identik meski urutan ukuran berubah
                                        let stay_norm = normalize_windows_path(&stay_dir);
                                        if let Some(new_idx) =
                                            existing.root.find_indices_by_norm_path(&stay_norm)
                                        {
                                            self.analyzer.nav_indices = new_idx;
                                        }
                                    }
                                    self.analyzer.release_flat_cache();
                                    self.analyzer.anim.restart();
                                } else {
                                    self.analyzer.result = Some(res);
                                    self.analyzer.nav_indices.clear();
                                    self.analyzer.release_flat_cache();
                                    self.analyzer.anim.restart();
                                }

                                if cancelled {
                                    self.toasts.warning(
                                        format!("Pindai Folder {folder_name} Dibatalkan"),
                                        Some(format!(
                                            "Hasil parsial diterapkan ({sub_total}, {sub_files} file)."
                                        )),
                                    );
                                } else {
                                    self.toasts.success(
                                        format!("Folder {folder_name} Diperbarui"),
                                        Some(format!(
                                            "{sub_total} ({sub_files} file) dalam {secs:.2} dtk."
                                        )),
                                    );
                                }
                            }
                        },
                        Err(err) => {
                            self.toasts.error("Gagal Memindai Disk", Some(err));
                        }
                    }
                }
                BgEvent::AnalyzerDeleteFinished { succeeded, failed } => {
                    self.finish_analyzer_delete_batch(ctx, succeeded, failed);
                }
                BgEvent::PreviewLoaded { request_id, data } => {
                    self.preview.apply_loaded(ctx, request_id, data);
                }
                BgEvent::CompactOsFinished { outcome } => {
                    self.maintenance.compact_os_loading = false;
                    match outcome {
                        Ok(out) => {
                            self.maintenance.compact_os_output = Some(out.clone());
                            self.toasts.info(
                                "Status Compact OS Diperiksa",
                                Some("Hasil query tampil di kartu Compact OS.".to_owned()),
                            );
                        }
                        Err(err) => {
                            self.maintenance.compact_os_output = Some(format!("Error: {err}"));
                            self.toasts.error("Gagal Memeriksa Compact OS", Some(err));
                        }
                    }
                }
                BgEvent::RelocationOverviewFinished { overview } => {
                    self.maintenance.overview_loading = false;
                    self.maintenance.overview_loaded = true;
                    self.maintenance.overview = overview;
                }
                BgEvent::RelocateFinished { outcome } => {
                    self.maintenance.relocating = false;
                    match outcome {
                        Ok(res) => {
                            self.record_history(
                                HistoryKind::Relocate,
                                format!("Relokasi Cache {}", res.tool.label()),
                                format!("Dipindahkan & terverifikasi ke {}", res.verified_value),
                                res.cleaned_old_bytes,
                                0,
                                0,
                                res.notes,
                            );
                            self.toasts.success(
                                format!("Relokasi {} Berhasil", res.tool.label()),
                                Some(format!("Aktif di {}", res.new_path)),
                            );
                            self.start_relocation_overview_scan(ctx);
                            self.start_background_scan(ctx, false);
                        }
                        Err(err) => {
                            self.toasts.error("Relokasi Gagal", Some(err));
                        }
                    }
                }
                BgEvent::FastCopyFinished { outcome } => {
                    self.fast_copy.is_running = false;
                    self.fast_copy.active_progress = None;
                    match outcome {
                        Ok(report) => {
                            let op_lbl = report.operation.label();
                            let title = if report.was_cancelled {
                                format!("{op_lbl} Cepat Dibatalkan")
                            } else {
                                format!("{op_lbl} Cepat ({} file)", format_count(report.files_copied))
                            };
                            let summary = format!(
                                "{} • {:.1} MB/s dalam {:.2} dtk • {} skip • {} gagal",
                                format_bytes(report.bytes_copied),
                                report.avg_mb_per_sec,
                                report.elapsed_secs,
                                format_count(report.files_skipped),
                                report.failures.len()
                            );
                            let mut details: Vec<String> = vec![format!(
                                "Tujuan: {}",
                                report.dest_dir.display()
                            )];
                            for fail in report.failures.iter().take(6) {
                                details.push(format!(
                                    "Gagal: {} — {}",
                                    fail.source_path.display(),
                                    fail.reason
                                ));
                            }
                            self.record_history(
                                HistoryKind::FastCopy,
                                title,
                                summary.clone(),
                                report.bytes_copied,
                                report.files_copied,
                                report.failures.len() as u64,
                                details,
                            );

                            if report.was_cancelled {
                                self.toasts.warning(
                                    format!("{op_lbl} Dibatalkan"),
                                    Some(summary),
                                );
                            } else if !report.failures.is_empty() {
                                self.toasts.warning(
                                    format!("{op_lbl} Selesai dengan Kendala"),
                                    Some(format!(
                                        "{} selesai • {} file gagal (klik 'Coba Ulang').",
                                        format_bytes(report.bytes_copied),
                                        report.failures.len()
                                    )),
                                );
                            } else if report.instant_moved > 0 && report.bytes_copied == 0 {
                                self.toasts.success(
                                    "Instant Move Selesai",
                                    Some(format!(
                                        "{} item dipindahkan instan dalam {:.2} dtk.",
                                        report.instant_moved, report.elapsed_secs
                                    )),
                                );
                            } else {
                                self.toasts.success(
                                    format!("{op_lbl} Cepat Selesai"),
                                    Some(format!(
                                        "{} ({:.1} MB/s) dalam {:.2} dtk.",
                                        format_bytes(report.bytes_copied),
                                        report.avg_mb_per_sec,
                                        report.elapsed_secs
                                    )),
                                );
                            }
                            self.fast_copy.last_report = Some(report);
                            self.start_background_scan(ctx, false);
                        }
                        Err(err) => {
                            self.toasts.error("Salin Cepat Gagal", Some(err));
                        }
                    }
                }
                BgEvent::UpdateCheckFinished { manual, outcome } => {
                    self.update_ui.checking = false;
                    match outcome {
                        Ok(Some(info)) => {
                            let is_skipped = !manual
                                && self.config.skipped_update_version.as_deref()
                                    == Some(info.version.as_str());
                            if !is_skipped {
                                if manual
                                    && self.config.skipped_update_version.as_deref()
                                        == Some(info.version.as_str())
                                {
                                    self.config.skipped_update_version = None;
                                    let _ = save_config(&self.config);
                                }
                                let tag = info.tag_name.clone();
                                let toast_detail = if !info.changelog_highlights.is_empty() {
                                    let preview = info
                                        .changelog_highlights
                                        .iter()
                                        .take(2)
                                        .cloned()
                                        .collect::<Vec<_>>()
                                        .join(" • ");
                                    format!(
                                        "Yang baru: {preview}. Klik Update untuk melihat changelog & memasang."
                                    )
                                } else {
                                    "Klik banner hijau atau tombol Update di sidebar untuk melihat changelog & memasang."
                                        .to_owned()
                                };
                                self.update_ui.available_release = Some(info);
                                self.update_ui.banner_dismissed = false;
                                self.update_ui.download_error = None;
                                if manual {
                                    self.update_ui.modal_open = true;
                                }
                                self.toasts.info(
                                    format!("Pembaruan RapiDisk {tag} Tersedia"),
                                    Some(toast_detail),
                                );
                            }
                        }
                        Ok(None) => {
                            self.update_ui.available_release = None;
                            if manual {
                                self.toasts.success(
                                    "Sudah Versi Terbaru",
                                    Some(format!(
                                        "RapiDisk v{} adalah rilis terbaru.",
                                        current_app_version()
                                    )),
                                );
                            }
                        }
                        Err(err) => {
                            if manual {
                                self.toasts.warning("Gagal Memeriksa Pembaruan", Some(err));
                            }
                        }
                    }
                }
                BgEvent::UpdateDownloadFinished { outcome } => {
                    self.update_ui.downloading = false;
                    self.update_ui.download_progress = None;
                    match outcome {
                        Ok(installer_path) => match launch_installer(&installer_path) {
                            Ok(()) => {
                                ctx.send_viewport_cmd(egui::ViewportCommand::Close);
                            }
                            Err(err) => {
                                self.update_ui.download_error = Some(err.clone());
                                self.toasts
                                    .error("Gagal Menjalankan Installer", Some(err));
                            }
                        },
                        Err(err) => {
                            self.update_ui.download_error = Some(err.clone());
                            if err.contains("dibatalkan") {
                                self.toasts.warning("Unduhan Dibatalkan", Some(err));
                            } else {
                                self.toasts
                                    .error("Gagal Mengunduh Pembaruan", Some(err));
                            }
                        }
                    }
                }
                BgEvent::DiskTempsUpdated { mut readings } => {
                    self.is_polling_temps = false;
                    self.last_temp_poll = Instant::now();
                    for drv in &mut self.drives {
                        if let Some(hw) = readings.remove(&drv.letter) {
                            drv.hardware = hw;
                        }
                    }
                    self.record_temp_samples_and_alerts(false);
                    self.check_hot_disk_warnings();
                }
                BgEvent::DuplicateScanFinished { result } => {
                    self.duplicates.is_scanning = false;
                    self.duplicates.active_progress = None;
                    let groups = result.groups.len();
                    let wasted = result.total_wasted_bytes;
                    let elapsed = result.elapsed_secs;
                    let cancelled = result.was_cancelled;
                    self.duplicates.result = Some(result);
                    self.duplicates.selected_paths.clear();
                    self.duplicates.focused_row = None;
                    self.duplicates.display_group_limit = 50;

                    if cancelled {
                        self.toasts.warning(
                            "Analisa Duplikat Dibatalkan",
                            Some("Pemindaian dihentikan sebelum selesai.".to_owned()),
                        );
                    } else if groups == 0 {
                        self.toasts.success(
                            "Tidak Ada File Duplikat",
                            Some(format!("Selesai diperiksa dalam {elapsed:.2} dtk.")),
                        );
                    } else {
                        self.toasts.info(
                            format!("{groups} Grup Duplikat Ditemukan"),
                            Some(format!(
                                "Potensi hemat {} dalam {elapsed:.2} dtk.",
                                format_bytes(wasted)
                            )),
                        );
                    }
                }
                BgEvent::DuplicateDeleteFinished { report } => {
                    self.duplicates.is_deleting = false;
                    let ok_count = report.deleted_paths.len();
                    let fail_count = report.failed.len();

                    if ok_count > 0 {
                        let deleted_norms: HashSet<String> = report
                            .deleted_paths
                            .iter()
                            .map(|p| normalize_windows_path(p))
                            .collect();

                        if let Some(prev) = &self.preview.selected_path {
                            if deleted_norms.contains(&normalize_windows_path(prev)) {
                                self.preview.close();
                            }
                        }

                        if let Some(res) = &mut self.duplicates.result {
                            res.remove_deleted_paths(&deleted_norms);
                        }
                        self.duplicates
                            .selected_paths
                            .retain(|p| !deleted_norms.contains(p));
                        self.duplicates.clamp_focus();

                        let mode_lbl = report.mode.label();
                        let mut details: Vec<String> = report
                            .deleted_paths
                            .iter()
                            .take(6)
                            .map(|p| p.display().to_string())
                            .collect();
                        if ok_count > 6 {
                            details.push(format!("... dan {} file lainnya", ok_count - 6));
                        }
                        for (p, err) in report.failed.iter().take(4) {
                            details.push(format!("Gagal ({}): {err}", p.display()));
                        }

                        self.record_history(
                            HistoryKind::DuplicateDelete,
                            format!("Hapus {ok_count} File Duplikat ({mode_lbl})"),
                            format!(
                                "{} dibebaskan • {} gagal/terkunci",
                                format_bytes(report.reclaimed_bytes),
                                fail_count
                            ),
                            report.reclaimed_bytes,
                            ok_count as u64,
                            fail_count as u64,
                            details,
                        );

                        if fail_count == 0 {
                            self.toasts.success(
                                "File Duplikat Dibersihkan",
                                Some(format!(
                                    "{ok_count} file ({}) berhasil melalui {mode_lbl}.",
                                    format_bytes(report.reclaimed_bytes)
                                )),
                            );
                        } else {
                            self.toasts.warning(
                                "Sebagian Duplikat Dibersihkan",
                                Some(format!(
                                    "{ok_count} file ({}) berhasil • {fail_count} gagal/terkunci.",
                                    format_bytes(report.reclaimed_bytes)
                                )),
                            );
                        }
                        self.start_background_scan(ctx, false);
                    } else if fail_count > 0 {
                        let first = &report.failed[0];
                        self.toasts.error(
                            "Gagal Menghapus File Duplikat",
                            Some(format!("{} — {}", first.0.display(), first.1)),
                        );
                    }
                }
                BgEvent::ShellCommandReceived(cmd) => {
                    self.handle_shell_command(ctx, cmd);
                }
            }
        }
    }

    fn handle_shell_command(&mut self, ctx: &egui::Context, cmd: CliLaunchCommand) {
        // Bawa jendela RapiDisk ke depan & kembalikan dari minimize
        ctx.send_viewport_cmd(egui::ViewportCommand::Minimized(false));
        ctx.send_viewport_cmd(egui::ViewportCommand::Focus);

        let is_move = matches!(cmd, CliLaunchCommand::FastMove(_));
        match cmd {
            CliLaunchCommand::Normal
            | CliLaunchCommand::InstallShellSilent
            | CliLaunchCommand::UninstallShellSilent => {}
            CliLaunchCommand::FastCopy(paths) | CliLaunchCommand::FastMove(paths) => {
                let op = if is_move {
                    CopyOperation::Move
                } else {
                    CopyOperation::Copy
                };
                self.switch_tab(NavTab::FastCopy);
                if self.fast_copy.is_running {
                    self.toasts.warning(
                        "Transfer Sedang Berjalan",
                        Some(
                            "Selesaikan atau batalkan transfer Salin Cepat aktif sebelum menambahkan antrean baru."
                                .to_owned(),
                        ),
                    );
                    return;
                }
                // Gabungkan burst multi-file dari Explorer (dalam 1,5 dtk) ke antrean yang sama
                let in_burst = self
                    .last_shell_batch_at
                    .map(|t| t.elapsed() < Duration::from_millis(1500))
                    .unwrap_or(false)
                    && self.fast_copy.operation == op;
                if !in_burst {
                    self.fast_copy.sources.clear();
                    self.fast_copy.focused_source_row = None;
                }
                self.fast_copy.operation = op;
                let added = self.fast_copy.add_sources(paths);
                self.last_shell_batch_at = Some(Instant::now());

                if !in_burst && added > 0 {
                    let op_lbl = op.label();
                    self.toasts.info(
                        format!("Siap {op_lbl} Cepat dari Explorer"),
                        Some("Pilih folder tujuan di Tab Salin Cepat lalu klik Mulai.".to_owned()),
                    );
                }
            }
            CliLaunchCommand::FastPaste(dest_dir) => {
                self.switch_tab(NavTab::FastCopy);
                if self.fast_copy.is_running {
                    self.toasts.warning(
                        "Transfer Sedang Berjalan",
                        Some(
                            "Selesaikan atau batalkan transfer aktif sebelum menempel file baru."
                                .to_owned(),
                        ),
                    );
                    return;
                }
                self.fast_copy.dest_input = dest_dir.display().to_string();
                match read_clipboard_files() {
                    Ok((paths, op)) if !paths.is_empty() => {
                        self.fast_copy.sources.clear();
                        self.fast_copy.focused_source_row = None;
                        self.fast_copy.operation = op;
                        let added = self.fast_copy.add_sources(paths);
                        if added > 0 {
                            self.start_fast_copy(ctx, None);
                        }
                    }
                    Ok(_) => {
                        self.toasts.warning(
                            "Clipboard Kosong",
                            Some(
                                "Salin file/folder di Windows Explorer dengan Ctrl+C atau Ctrl+X terlebih dahulu."
                                    .to_owned(),
                            ),
                        );
                    }
                    Err(err) => {
                        self.toasts.error("Gagal Membaca Clipboard", Some(err));
                    }
                }
            }
        }
    }

    fn start_duplicate_scan(&mut self, ctx: &egui::Context) {
        if self.duplicates.is_busy() {
            return;
        }
        if self.duplicates.roots.is_empty() {
            self.toasts.warning(
                "Belum Ada Lokasi Dipilih",
                Some("Pilih minimal satu drive atau folder untuk dianalisa.".to_owned()),
            );
            return;
        }

        let cfg = DuplicateScanConfig {
            roots: self.duplicates.roots.clone(),
            min_size_bytes: self.duplicates.min_size_preset.bytes(),
            category: self.duplicates.category,
            skip_system_and_whitelist: self.duplicates.skip_system_and_whitelist,
            skip_dev_folders: self.duplicates.skip_dev_folders,
        };
        let wl = self.config.whitelist_paths();
        let progress = DuplicateScanProgress::new();
        self.duplicates.is_scanning = true;
        self.duplicates.active_progress = Some(progress.clone());
        self.duplicates.selected_paths.clear();
        self.duplicates.focused_row = None;
        self.duplicates.display_group_limit = 50;
        self.preview.close();

        let tx = self.bg_tx.clone();
        let repaint_ctx = ctx.clone();
        std::thread::spawn(move || {
            let result = scan_duplicates(&cfg, &wl, progress);
            let _ = tx.send(BgEvent::DuplicateScanFinished { result });
            repaint_ctx.request_repaint();
        });
    }

    fn start_duplicate_delete(
        &mut self,
        ctx: &egui::Context,
        items: Vec<(PathBuf, u64)>,
        mode: DupDeleteMode,
    ) {
        if self.duplicates.is_busy() || items.is_empty() {
            return;
        }
        self.duplicates.is_deleting = true;
        let wl = self.config.whitelist_paths();
        let tx = self.bg_tx.clone();
        let repaint_ctx = ctx.clone();
        std::thread::spawn(move || {
            let report = execute_duplicate_delete(&items, mode, &wl);
            let _ = tx.send(BgEvent::DuplicateDeleteFinished { report });
            repaint_ctx.request_repaint();
        });
    }

    fn handle_duplicates_action(&mut self, ctx: &egui::Context, action: DuplicatesAction) {
        match action {
            DuplicatesAction::None => {}
            DuplicatesAction::BrowseAddFolder => {
                if let Some(dir) =
                    elevation::browse_folder_dialog("Pilih Folder untuk Analisa File Duplikat")
                {
                    let added = self.duplicates.add_roots(vec![dir]);
                    if added > 0 {
                        self.toasts.info(
                            "Folder Ditambahkan",
                            Some("Folder masuk ke daftar target analisa duplikat.".to_owned()),
                        );
                    }
                }
            }
            DuplicatesAction::StartScan => {
                self.start_duplicate_scan(ctx);
            }
            DuplicatesAction::CancelScan => {
                if let Some(prog) = &self.duplicates.active_progress {
                    prog.cancel();
                }
            }
            DuplicatesAction::SelectPreviewFile(path) => {
                self.open_file_preview(ctx, path);
            }
            DuplicatesAction::SelectInExplorer(path) => {
                if let Err(err) = open_select_in_explorer(&path) {
                    self.toasts.error("Gagal Membuka Explorer", Some(err));
                }
            }
            DuplicatesAction::RequestDelete => {
                self.duplicates.confirm_danger_checked = false;
                self.duplicates.confirm_modal_open = true;
            }
        }
    }

    fn start_temp_poll(&mut self, ctx: &egui::Context) {
        if self.is_polling_temps || !self.is_admin || self.drives.is_empty() {
            return;
        }
        self.is_polling_temps = true;
        self.last_temp_poll = Instant::now();
        let letters: Vec<String> = self.drives.iter().map(|d| d.letter.clone()).collect();
        let is_admin = self.is_admin;
        let tx = self.bg_tx.clone();
        let repaint_ctx = ctx.clone();

        std::thread::spawn(move || {
            let readings = query_hardware_for_letters(&letters, is_admin);
            let _ = tx.send(BgEvent::DiskTempsUpdated { readings });
            repaint_ctx.request_repaint();
        });
    }

    fn record_temp_samples_and_alerts(&mut self, force_save: bool) {
        if !self.is_admin || self.drives.is_empty() {
            return;
        }
        let now = now_unix_secs();
        let spikes = self.temp_log.record_snapshot(&self.drives, now);

        let mut any_spike_notified = false;
        for alert in spikes {
            let can_notify = self
                .spike_cooldowns
                .get(&alert.disk_key)
                .map(|last| last.elapsed() >= Duration::from_secs(300))
                .unwrap_or(true);
            if can_notify {
                self.spike_cooldowns
                    .insert(alert.disk_key.clone(), Instant::now());
                any_spike_notified = true;
                let drvs = if alert.letters.is_empty() {
                    alert.disk_key.clone()
                } else {
                    alert.letters.join(", ")
                };
                let model_suffix = alert
                    .model
                    .as_deref()
                    .map(|m| format!(" ({m})"))
                    .unwrap_or_default();
                self.toasts.warning(
                    format!("Lonjakan Suhu Disk (+{} °C / 1 mnt)", alert.delta_c),
                    Some(format!(
                        "Drive {drvs}{model_suffix} naik cepat dari {} °C ke {} °C. Pantau di Riwayat → Log Suhu.",
                        alert.from_c, alert.to_c
                    )),
                );
            }
        }

        // Simpan berkala ke temp_log.json setiap 30 detik (atau segera saat lonjakan) agar tulis SSD minim
        if force_save
            || any_spike_notified
            || self.last_temp_log_save.elapsed() >= Duration::from_secs(30)
        {
            if save_temp_log(&self.temp_log).is_ok() {
                self.last_temp_log_save = Instant::now();
            }
        }
    }

    fn check_hot_disk_warnings(&mut self) {
        let mut hot_by_phys: HashMap<u32, (i16, Option<String>, Vec<String>)> = HashMap::new();
        for (idx, drv) in self.drives.iter().enumerate() {
            if let DiskTempStatus::Available(reading) = &drv.hardware.temp {
                if reading.health == DiskTempHealth::Hot {
                    let phys_key = drv
                        .hardware
                        .physical_disk_number
                        .unwrap_or(10_000 + idx as u32);
                    let entry = hot_by_phys.entry(phys_key).or_insert_with(|| {
                        (reading.temp_c, drv.hardware.model.clone(), Vec::new())
                    });
                    entry.0 = entry.0.max(reading.temp_c);
                    entry.2.push(drv.letter.clone());
                }
            }
        }

        for (phys_key, (temp_c, model, letters)) in hot_by_phys {
            if self.warned_hot_disks.insert(phys_key) {
                let drv_list = letters.join(", ");
                let model_suffix = model
                    .map(|m| format!(" ({m})"))
                    .unwrap_or_default();
                self.toasts.warning(
                    format!("Suhu Disk Tinggi ({temp_c} °C)"),
                    Some(format!(
                        "Drive {drv_list}{model_suffix} berada pada suhu panas. Periksa aliran udara atau pendinginan PC."
                    )),
                );
            }
        }
    }

    fn start_update_check(&mut self, ctx: &egui::Context, manual: bool) {
        if self.update_ui.checking || self.update_ui.downloading {
            return;
        }
        self.update_ui.checking = true;
        let tx = self.bg_tx.clone();
        let repaint_ctx = ctx.clone();

        std::thread::spawn(move || {
            let outcome = check_latest_release();
            let _ = tx.send(BgEvent::UpdateCheckFinished { manual, outcome });
            repaint_ctx.request_repaint();
        });
    }

    fn start_update_download(&mut self, ctx: &egui::Context) {
        if self.update_ui.downloading {
            return;
        }
        let Some(release) = self.update_ui.available_release.clone() else {
            return;
        };
        let progress = UpdateDownloadProgress::new(release.installer_size);
        self.update_ui.downloading = true;
        self.update_ui.download_error = None;
        self.update_ui.download_progress = Some(progress.clone());

        let tx = self.bg_tx.clone();
        let repaint_ctx = ctx.clone();

        std::thread::spawn(move || {
            let outcome = download_and_verify_installer(&release, &progress);
            let _ = tx.send(BgEvent::UpdateDownloadFinished { outcome });
            repaint_ctx.request_repaint();
        });
    }

    fn handle_update_action(&mut self, ctx: &egui::Context, action: UpdateAction) {
        match action {
            UpdateAction::None => {}
            UpdateAction::OpenModal => {
                self.update_ui.modal_open = true;
            }
            UpdateAction::DismissBanner => {
                self.update_ui.banner_dismissed = true;
            }
            UpdateAction::StartDownload => {
                self.start_update_download(ctx);
            }
            UpdateAction::CancelDownload => {
                if let Some(prog) = &self.update_ui.download_progress {
                    prog.cancel();
                }
            }
            UpdateAction::OpenReleaseInBrowser(url) => {
                if let Err(err) = open_url_in_browser(&url) {
                    self.toasts.error("Gagal Membuka Browser", Some(err));
                }
            }
            UpdateAction::SkipVersion(ver) => {
                self.config.skipped_update_version = Some(ver.clone());
                let _ = save_config(&self.config);
                self.update_ui.available_release = None;
                self.update_ui.modal_open = false;
                self.update_ui.banner_dismissed = false;
                self.toasts.info(
                    "Versi Dilewati",
                    Some(format!(
                        "Notifikasi otomatis untuk v{ver} disembunyikan. Klik versi di sidebar untuk cek ulang."
                    )),
                );
            }
            UpdateAction::CheckNow => {
                self.start_update_check(ctx, true);
            }
            UpdateAction::ToggleAutoCheck(enabled) => {
                self.config.auto_check_updates = enabled;
                if let Err(err) = save_config(&self.config) {
                    self.toasts.error("Gagal Menyimpan config.json", Some(err));
                }
            }
        }
    }

    fn start_fast_copy(&mut self, ctx: &egui::Context, sources_override: Option<Vec<PathBuf>>) {
        if self.fast_copy.is_running {
            return;
        }
        let sources: Vec<PathBuf> = sources_override.unwrap_or_else(|| {
            self.fast_copy
                .sources
                .iter()
                .map(|s| s.path.clone())
                .collect()
        });
        if sources.is_empty() {
            self.toasts.warning(
                "Belum Ada Sumber",
                Some("Tambahkan minimal satu file atau folder sumber terlebih dahulu.".to_owned()),
            );
            return;
        }
        let dest_trimmed = self.fast_copy.dest_input.trim();
        if dest_trimmed.is_empty() {
            self.toasts.warning(
                "Folder Tujuan Kosong",
                Some("Pilih atau ketik folder tujuan terlebih dahulu.".to_owned()),
            );
            return;
        }

        let config = FastCopyConfig {
            sources,
            dest_dir: PathBuf::from(dest_trimmed),
            operation: self.fast_copy.operation,
            conflict_policy: self.fast_copy.conflict_policy,
            thread_mode: self.fast_copy.thread_mode,
            verify_checksum: self.fast_copy.verify_checksum,
            preserve_timestamps: true,
        };
        let progress = FastCopyProgress::new();
        self.fast_copy.is_running = true;
        self.fast_copy.active_progress = Some(progress.clone());
        self.fast_copy.reset_telemetry_for_start();

        let tx = self.bg_tx.clone();
        let repaint_ctx = ctx.clone();
        std::thread::spawn(move || {
            let outcome = execute_fast_copy(&config, &progress);
            let _ = tx.send(BgEvent::FastCopyFinished { outcome });
            repaint_ctx.request_repaint();
        });
    }

    fn handle_fast_copy_action(&mut self, ctx: &egui::Context, action: FastCopyAction) {
        match action {
            FastCopyAction::None => {}
            FastCopyAction::BrowseAddFiles => {
                let files = elevation::browse_files_dialog("Pilih File untuk Disalin Cepat");
                if !files.is_empty() {
                    let added = self.fast_copy.add_sources(files);
                    if added > 0 {
                        self.toasts.info(
                            "File Ditambahkan",
                            Some(format!("{added} file masuk ke antrean Salin Cepat.")),
                        );
                    }
                }
            }
            FastCopyAction::BrowseAddFolder => {
                if let Some(dir) =
                    elevation::browse_folder_dialog("Pilih Folder Sumber untuk Salin Cepat")
                {
                    let added = self.fast_copy.add_sources(vec![dir]);
                    if added > 0 {
                        self.toasts.info(
                            "Folder Ditambahkan",
                            Some("Folder masuk ke antrean Salin Cepat.".to_owned()),
                        );
                    }
                }
            }
            FastCopyAction::BrowseDestFolder => {
                if let Some(dir) =
                    elevation::browse_folder_dialog("Pilih Folder Tujuan Salin Cepat")
                {
                    self.fast_copy.dest_input = dir.display().to_string();
                }
            }
            FastCopyAction::StartTransfer => {
                self.start_fast_copy(ctx, None);
            }
            FastCopyAction::TogglePause => {
                if let Some(prog) = &self.fast_copy.active_progress {
                    let next = !prog.is_paused();
                    prog.set_paused(next);
                }
            }
            FastCopyAction::CancelTransfer => {
                if let Some(prog) = &self.fast_copy.active_progress {
                    prog.cancel();
                    self.toasts.warning(
                        "Membatalkan Transfer",
                        Some("Menghentikan worker dan membersihkan berkas parsial...".to_owned()),
                    );
                }
            }
            FastCopyAction::RetryFailed => {
                if let Some(report) = &self.fast_copy.last_report {
                    let retry_paths: Vec<PathBuf> = report
                        .failures
                        .iter()
                        .map(|f| f.source_path.clone())
                        .collect();
                    if !retry_paths.is_empty() {
                        self.start_fast_copy(ctx, Some(retry_paths));
                    }
                }
            }
            FastCopyAction::OpenDestFolder(path) => {
                if let Err(err) = open_in_explorer(&path) {
                    self.toasts.error("Gagal Membuka Folder Tujuan", Some(err));
                }
            }
            FastCopyAction::InstallExplorerMenu => match std::env::current_exe() {
                Ok(exe) => match install_explorer_menu(&exe) {
                    Ok(()) => {
                        self.fast_copy.explorer_menu_status = query_explorer_menu_status();
                        self.toasts.success(
                            "Integrasi Explorer Aktif",
                            Some(
                                "Submenu RapiDisk ditambahkan ke klik kanan Explorer (Win 11: Shift+Klik Kanan / Show more options)."
                                    .to_owned(),
                            ),
                        );
                    }
                    Err(err) => {
                        self.toasts
                            .error("Gagal Memasang Integrasi Explorer", Some(err));
                    }
                },
                Err(err) => {
                    self.toasts.error(
                        "Gagal Menemukan Lokasi rapidisk.exe",
                        Some(err.to_string()),
                    );
                }
            },
            FastCopyAction::UninstallExplorerMenu => match uninstall_explorer_menu() {
                Ok(()) => {
                    self.fast_copy.explorer_menu_status = query_explorer_menu_status();
                    self.toasts.info(
                        "Integrasi Explorer Dihapus",
                        Some("Submenu RapiDisk telah dihapus bersih dari menu klik kanan Explorer.".to_owned()),
                    );
                }
                Err(err) => {
                    self.toasts
                        .error("Gagal Menghapus Integrasi Explorer", Some(err));
                }
            },
        }
    }

    fn persist_config_and_rescan(&mut self, ctx: &egui::Context, success_msg: &str) {
        match save_config(&self.config) {
            Ok(()) => {
                self.rebuild_targets_preserving_selection();
                self.toasts
                    .success("Konfigurasi Disimpan", Some(success_msg.to_owned()));
                self.start_background_scan(ctx, false);
            }
            Err(err) => {
                self.toasts.error("Gagal Menyimpan config.json", Some(err));
            }
        }
    }

    fn handle_cleaner_action(&mut self, ctx: &egui::Context, action: CleanerAction) {
        match action {
            CleanerAction::None => {}
            CleanerAction::OpenFolder(path) => {
                if let Err(err) = open_in_explorer(&path) {
                    self.toasts.error("Gagal Membuka Folder", Some(err));
                }
            }
            CleanerAction::OpenRecycleBin => {
                if let Err(err) = open_recycle_bin() {
                    self.toasts.error("Gagal Membuka Recycle Bin", Some(err));
                }
            }
            CleanerAction::RunDryRun => {
                self.start_background_clean(ctx, CleanMode::DryRun);
            }
            CleanerAction::RequestClean => match self.delete_pref {
                DeletePreference::RecycleBin => {
                    self.start_background_clean(ctx, CleanMode::RecycleBin);
                }
                DeletePreference::Permanent => {
                    self.confirm_permanent_checked = false;
                    self.confirm_permanent_open = true;
                }
            },
            CleanerAction::CancelOperation => {
                if let Some(prog) = &self.cleaner_progress {
                    prog.request_cancel();
                    ctx.request_repaint();
                }
            }
            CleanerAction::RescanTargets => {
                self.start_background_scan(ctx, true);
            }
            CleanerAction::RequestAdminMode => {
                self.request_admin_elevation(ctx);
            }
            CleanerAction::BrowseCustomFolder => {
                if let Some(dir) =
                    elevation::browse_folder_dialog("Pilih Folder Target Kustom untuk RapiDisk")
                {
                    self.cleaner_inputs.custom_path = dir.display().to_string();
                }
            }
            CleanerAction::AddCustomTarget { name, path } => {
                let path_buf = PathBuf::from(path.trim());
                let wl = self.config.whitelist_paths();
                if let Err(reason) = validate_custom_target_dir(&path_buf, &wl) {
                    self.toasts
                        .error("Target Kustom Ditolak Guardrail", Some(reason));
                    return;
                }
                if let Err(err) = self.config.add_custom_target(name, path_buf) {
                    self.toasts.warning("Target Kustom", Some(err));
                    return;
                }
                self.cleaner_inputs.custom_name.clear();
                self.cleaner_inputs.custom_path.clear();
                self.persist_config_and_rescan(ctx, "Folder target kustom berhasil ditambahkan.");
            }
            CleanerAction::RemoveCustomTarget(id) => {
                self.config.remove_custom_target(&id);
                self.persist_config_and_rescan(ctx, "Target kustom dihapus dari config.json.");
            }
            CleanerAction::BrowseWhitelistFolder => {
                if let Some(dir) =
                    elevation::browse_folder_dialog("Pilih Folder untuk Dilindungi di Whitelist")
                {
                    self.cleaner_inputs.whitelist_path = dir.display().to_string();
                }
            }
            CleanerAction::AddWhitelist(path) => {
                let path_buf = PathBuf::from(path.trim());
                if let Err(err) = self.config.add_whitelist(path_buf) {
                    self.toasts.warning("Whitelist", Some(err));
                    return;
                }
                self.cleaner_inputs.whitelist_path.clear();
                self.persist_config_and_rescan(
                    ctx,
                    "Path berhasil ditambahkan ke Whitelist pengecualian.",
                );
            }
            CleanerAction::RemoveWhitelist(idx) => {
                self.config.remove_whitelist(idx);
                self.persist_config_and_rescan(ctx, "Entri dihapus dari Whitelist.");
            }
            CleanerAction::OpenConfigFolder => {
                let dir = config_dir();
                let _ = std::fs::create_dir_all(&dir);
                if let Err(err) = open_in_explorer(&dir) {
                    self.toasts.error("Gagal Membuka Folder Config", Some(err));
                }
            }
        }
    }

    fn handle_analyzer_action(&mut self, ctx: &egui::Context, action: AnalyzerAction) {
        match action {
            AnalyzerAction::None => {}
            AnalyzerAction::StartFullScan(path) => {
                self.start_analyzer_scan(ctx, path);
            }
            AnalyzerAction::RescanSubtree(target_path) => {
                self.start_analyzer_subtree_rescan(ctx, target_path);
            }
            AnalyzerAction::SelectDrivePill(root_path) => {
                self.select_drive_pill(root_path);
            }
            AnalyzerAction::CancelScan => {
                self.cancel_analyzer_scan();
            }
            AnalyzerAction::BrowsePath => {
                if let Some(dir) =
                    elevation::browse_folder_dialog("Pilih Drive atau Folder untuk Dianalisis")
                {
                    self.analyzer.path_input = dir.display().to_string();
                }
            }
            AnalyzerAction::OpenFolder(path) => {
                if let Err(err) = open_in_explorer(&path) {
                    self.toasts.error("Gagal Membuka Explorer", Some(err));
                }
            }
            AnalyzerAction::SelectInExplorer(path) => {
                if let Err(err) = open_select_in_explorer(&path) {
                    self.toasts.error("Gagal Membuka Explorer", Some(err));
                }
            }
            AnalyzerAction::SelectPreviewFile(path) => {
                self.open_file_preview(ctx, path);
            }
            AnalyzerAction::RequestDelete(item) => {
                self.analyzer.pending_delete = Some(vec![item]);
            }
            AnalyzerAction::RequestDeleteBatch(items) => {
                if !items.is_empty() {
                    self.analyzer.pending_delete = Some(items);
                }
            }
            AnalyzerAction::SendToFastCopy(paths) => {
                let added = self.fast_copy.add_sources(paths);
                self.switch_tab(NavTab::FastCopy);
                self.toasts.info(
                    "Dikirim ke Salin Cepat",
                    Some(format!(
                        "{added} item ditambahkan ke antrean — pilih folder tujuan lalu mulai."
                    )),
                );
            }
            AnalyzerAction::FindDuplicatesInFolder(path) => {
                self.duplicates.roots = vec![path];
                self.switch_tab(NavTab::Duplicates);
                self.start_duplicate_scan(ctx);
            }
        }
    }

    fn handle_maintenance_action(&mut self, ctx: &egui::Context, action: MaintenanceAction) {
        match action {
            MaintenanceAction::None => {}
            MaintenanceAction::RunDismCleanup => match launch_dism_component_cleanup(self.is_admin)
            {
                Ok(msg) => {
                    self.record_history(
                        HistoryKind::Maintenance,
                        "WinSxS Cleanup (DISM)".to_owned(),
                        msg.clone(),
                        0,
                        0,
                        0,
                        vec!["DISM /Online /Cleanup-Image /StartComponentCleanup".to_owned()],
                    );
                    self.toasts.info("DISM Diluncurkan", Some(msg));
                }
                Err(err) => {
                    self.toasts.warning("DISM WinSxS", Some(err));
                }
            },
            MaintenanceAction::OpenDiskCleanup => {
                if let Err(err) = launch_disk_cleanup() {
                    self.toasts.error("Disk Cleanup", Some(err));
                }
            }
            MaintenanceAction::OpenStorageSense => {
                if let Err(err) = open_storage_sense() {
                    self.toasts.error("Storage Sense", Some(err));
                }
            }
            MaintenanceAction::EmptyRecycleBin => {
                self.start_empty_recycle_bin(ctx);
            }
            MaintenanceAction::CancelEmptyRecycleBin => {
                if let Some(prog) = &self.maintenance.recycle_bin_progress {
                    prog.request_cancel();
                    ctx.request_repaint();
                }
            }
            MaintenanceAction::OpenRecycleBin => {
                if let Err(err) = open_recycle_bin() {
                    self.toasts.error("Gagal Membuka Recycle Bin", Some(err));
                }
            }
            MaintenanceAction::QueryCompactOs => {
                self.start_compact_os_query(ctx);
            }
            MaintenanceAction::RefreshRelocationOverview => {
                self.start_relocation_overview_scan(ctx);
            }
            MaintenanceAction::BrowseRelocateDest(tool) => {
                if let Some(dir) = elevation::browse_folder_dialog(&format!(
                    "Pilih Folder Tujuan Baru untuk Cache {}",
                    tool.label()
                )) {
                    let s = dir.display().to_string();
                    match tool {
                        DevToolKind::Npm => self.maintenance.npm_dest = s,
                        DevToolKind::Pnpm => self.maintenance.pnpm_dest = s,
                    }
                }
            }
            MaintenanceAction::ExecuteRelocate {
                tool,
                dest,
                clean_old,
            } => {
                self.start_dev_relocation(ctx, tool, dest, clean_old);
            }
            MaintenanceAction::OpenFolder(path) => {
                if let Err(err) = open_in_explorer(&path) {
                    self.toasts.error("Gagal Membuka Folder", Some(err));
                }
            }
        }
    }

    fn handle_history_action(&mut self, ctx: &egui::Context, action: HistoryAction) {
        match action {
            HistoryAction::None => {}
            HistoryAction::CopyLog(log_text) => {
                ctx.copy_text(log_text);
                self.toasts.success(
                    "Log Disalin",
                    Some("Riwayat aktivitas berhasil disalin ke clipboard.".to_owned()),
                );
            }
            HistoryAction::OpenConfigFolder => {
                let dir = config_dir();
                let _ = std::fs::create_dir_all(&dir);
                if let Err(err) = open_in_explorer(&dir) {
                    self.toasts.error("Gagal Membuka Folder Konfigurasi", Some(err));
                }
            }
            HistoryAction::ClearHistory => {
                self.history_store.clear();
                let _ = save_history(&self.history_store);
                self.toasts.info(
                    "Riwayat Dibersihkan",
                    Some("Seluruh entri di history.json telah dihapus.".to_owned()),
                );
            }
            HistoryAction::ExportTempCsv(csv_text) => {
                let target_dir = std::env::var_os("USERPROFILE")
                    .map(|u| PathBuf::from(u).join("Documents"))
                    .filter(|d| d.exists())
                    .unwrap_or_else(config_dir);
                let _ = std::fs::create_dir_all(&target_dir);
                let file_name = format!("RapiDisk-LogSuhu-{}.csv", now_unix_secs());
                let dest = target_dir.join(file_name);
                match std::fs::write(&dest, csv_text) {
                    Ok(()) => {
                        self.toasts.success(
                            "Log Suhu Diekspor ke CSV",
                            Some(format!("Tersimpan di {}", dest.display())),
                        );
                        let _ = open_select_in_explorer(&dest);
                    }
                    Err(err) => {
                        self.toasts
                            .error("Gagal Mengekspor CSV Suhu", Some(err.to_string()));
                    }
                }
            }
            HistoryAction::CopyTempLog(text) => {
                ctx.copy_text(text);
                self.toasts.success(
                    "Log Suhu Disalin",
                    Some("Catatan log suhu drive berhasil disalin ke clipboard.".to_owned()),
                );
            }
            HistoryAction::ClearTempLog => {
                self.temp_log.clear();
                let _ = save_temp_log(&self.temp_log);
                self.toasts.info(
                    "Log Suhu Dibersihkan",
                    Some("Seluruh riwayat suhu di temp_log.json telah dihapus.".to_owned()),
                );
            }
            HistoryAction::RequestAdminMode => {
                self.request_admin_elevation(ctx);
            }
        }
    }
    fn switch_tab(&mut self, target: NavTab) {
        if self.active_tab == target {
            return;
        }
        if self.active_tab == NavTab::Analyzer && target != NavTab::Analyzer {
            self.analyzer.release_flat_cache();
        }
        self.active_tab = target;
        if target == NavTab::Dashboard {
            self.dashboard_anim.restart();
        } else if target == NavTab::Analyzer {
            self.analyzer.anim.restart();
        }
    }

    fn handle_keyboard_shortcuts(&mut self, ctx: &egui::Context) {
        self.pending_page_scroll_y = 0.0;
        if ctx.wants_keyboard_input() {
            return;
        }

        let (
            esc,
            f1,
            f5,
            question,
            cmd,
            shift,
            alt,
            num1,
            num2,
            num3,
            num4,
            num5,
            num6,
            num7,
            key_a,
            up,
            down,
            left,
            right,
            home,
            end,
            page_up,
            page_down,
            space,
            enter,
            backspace,
            delete,
        ) = ctx.input(|i| {
            let m = i.modifiers;
            let q = i.key_pressed(egui::Key::Questionmark)
                || i.events
                    .iter()
                    .any(|ev| matches!(ev, egui::Event::Text(t) if t == "?"));
            (
                i.key_pressed(egui::Key::Escape),
                i.key_pressed(egui::Key::F1),
                i.key_pressed(egui::Key::F5),
                q,
                m.command,
                m.shift,
                m.alt,
                i.key_pressed(egui::Key::Num1),
                i.key_pressed(egui::Key::Num2),
                i.key_pressed(egui::Key::Num3),
                i.key_pressed(egui::Key::Num4),
                i.key_pressed(egui::Key::Num5),
                i.key_pressed(egui::Key::Num6),
                i.key_pressed(egui::Key::Num7),
                i.key_pressed(egui::Key::A),
                i.key_pressed(egui::Key::ArrowUp),
                i.key_pressed(egui::Key::ArrowDown),
                i.key_pressed(egui::Key::ArrowLeft),
                i.key_pressed(egui::Key::ArrowRight),
                i.key_pressed(egui::Key::Home),
                i.key_pressed(egui::Key::End),
                i.key_pressed(egui::Key::PageUp),
                i.key_pressed(egui::Key::PageDown),
                i.key_pressed(egui::Key::Space),
                i.key_pressed(egui::Key::Enter),
                i.key_pressed(egui::Key::Backspace),
                i.key_pressed(egui::Key::Delete),
            )
        });

        // 1. Jika Modal Panduan Pintasan terbuka -> hanya Esc / F1 / ? untuk menutup
        if self.shortcuts_modal_open {
            if esc || f1 || question {
                self.shortcuts_modal_open = false;
            }
            return;
        }

        // 2. Jika ada modal konfirmasi, laporan, atau pembaruan aktif -> serahkan Esc/Enter ke modal tsb.
        if self.confirm_permanent_open
            || self.analyzer.pending_delete.is_some()
            || self.active_report.is_some()
            || self.update_ui.modal_open
            || self.duplicates.confirm_modal_open
        {
            return;
        }

        // 3. Pintasan Global: ? / F1 -> Buka Modal Panduan Pintasan
        if f1 || (question && !cmd && !alt) {
            self.shortcuts_modal_open = true;
            return;
        }

        // 4. Pintasan Global: Ctrl + 1..7 -> Pindah Tab
        if cmd && !shift && !alt {
            if num1 {
                self.switch_tab(NavTab::Dashboard);
                return;
            } else if num2 {
                self.switch_tab(NavTab::Cleaner);
                return;
            } else if num3 {
                self.switch_tab(NavTab::Analyzer);
                return;
            } else if num4 {
                self.switch_tab(NavTab::Duplicates);
                return;
            } else if num5 {
                self.switch_tab(NavTab::FastCopy);
                return;
            } else if num6 {
                self.switch_tab(NavTab::Maintenance);
                return;
            } else if num7 {
                self.switch_tab(NavTab::History);
                return;
            }
        }

        // 5. Pintasan Global: F5 -> Pindai Ulang Kontekstual
        if f5 && !cmd && !alt {
            if self.active_tab == NavTab::Analyzer {
                if !self.analyzer.is_busy() {
                    if let Some((curr_dir, root_dir, in_sub)) =
                        self.analyzer.current_folder_and_root()
                    {
                        if in_sub {
                            self.start_analyzer_subtree_rescan(ctx, curr_dir);
                        } else {
                            self.start_analyzer_scan(ctx, root_dir);
                        }
                    } else if !self.analyzer.path_input.trim().is_empty() {
                        let p = PathBuf::from(self.analyzer.path_input.trim());
                        self.start_analyzer_scan(ctx, p);
                    }
                }
            } else if self.active_tab == NavTab::Duplicates {
                if !self.duplicates.is_busy() && !self.duplicates.roots.is_empty() {
                    self.start_duplicate_scan(ctx);
                }
            } else {
                self.start_background_scan(ctx, true);
            }
            return;
        }

        // 5b. Scroll halaman cepat PageUp / PageDown di semua tab
        if (page_up || page_down) && !cmd && !alt && !self.preview.lightbox_open {
            self.pending_page_scroll_y += if page_up { 340.0 } else { -340.0 };
            return;
        }

        // 6. Pintasan Lengkap pada Tab File Duplikat (↑/↓, Shift+↑/↓, Home/End, Space, Ctrl+A, Enter, Delete, ←/→, Esc)
        if self.active_tab == NavTab::Duplicates {
            if self.preview.lightbox_open {
                if esc {
                    self.preview.lightbox_open = false;
                } else if left {
                    self.navigate_preview(ctx, -1);
                } else if right {
                    self.navigate_preview(ctx, 1);
                }
                return;
            }

            // Ctrl + A -> Smart Select aman (sisakan 1 asli per grup) / Batal Pilih Semua
            if cmd && !shift && !alt && key_a {
                if !self.duplicates.is_busy() {
                    self.duplicates.toggle_select_all_safe();
                }
                return;
            }

            // Navigasi baris: Up / Down / Home / End (+ Shift rentang + Auto-Scroll + Live Preview)
            if (up || down || home || end) && !cmd && !alt {
                let total = self.duplicates.visible_row_count();
                let next_idx = if home {
                    (total > 0).then_some(0)
                } else if end {
                    (total > 0).then_some(total - 1)
                } else if down {
                    move_focus_row(self.duplicates.focused_row, 1, total)
                } else {
                    move_focus_row(self.duplicates.focused_row, -1, total)
                };

                if let Some(new_idx) = next_idx {
                    if shift && (up || down) {
                        let anchor = self
                            .duplicates
                            .last_selected_row
                            .or(self.duplicates.focused_row)
                            .unwrap_or(new_idx);
                        self.duplicates.apply_shift_range_selection(anchor, new_idx);
                    }
                    self.duplicates.focused_row = Some(new_idx);
                    self.duplicates.scroll_to_focused = true;

                    // Live Preview otomatis saat panel Preview terbuka
                    if self.preview.is_open {
                        if let Some((path, norm, _)) = self.duplicates.visible_row_info(new_idx) {
                            let is_same = self
                                .preview
                                .selected_path
                                .as_ref()
                                .map(|p| normalize_windows_path(p) == norm)
                                .unwrap_or(false);
                            if !is_same {
                                self.open_file_preview(ctx, path);
                            }
                        }
                    }
                }
                return;
            }

            // Space -> Centang / batal centang file yang difokuskan (+ Shift rentang)
            if space && !cmd && !alt {
                if !self.duplicates.is_busy() {
                    if let Some(idx) = self.duplicates.focused_row {
                        ctx.memory_mut(|m| {
                            if let Some(id) = m.focused() {
                                m.surrender_focus(id);
                            }
                        });
                        ctx.input_mut(|i| {
                            i.consume_key(egui::Modifiers::NONE, egui::Key::Space);
                            i.consume_key(egui::Modifiers::SHIFT, egui::Key::Space);
                        });
                        if let Err(reason) = self.duplicates.toggle_row_selection(idx, shift) {
                            self.toasts.warning("File Dilindungi", Some(reason));
                        }
                    }
                }
                return;
            }

            // Enter -> Buka Preview (atau buka Lightbox bila file sudah dipratinjau)
            if enter && !cmd && !alt {
                if let Some(idx) = self.duplicates.focused_row {
                    if let Some((path, norm, _)) = self.duplicates.visible_row_info(idx) {
                        ctx.memory_mut(|m| {
                            if let Some(id) = m.focused() {
                                m.surrender_focus(id);
                            }
                        });
                        ctx.input_mut(|i| {
                            i.consume_key(egui::Modifiers::NONE, egui::Key::Enter);
                        });
                        let already_previewed = self.preview.is_open
                            && self
                                .preview
                                .selected_path
                                .as_ref()
                                .map(|p| normalize_windows_path(p) == norm)
                                .unwrap_or(false);
                        if already_previewed {
                            self.preview.lightbox_open = true;
                        } else {
                            self.open_file_preview(ctx, path);
                        }
                    }
                }
                return;
            }

            // Delete -> Buka Modal Konfirmasi Hapus (file terpilih, atau file yang difokuskan)
            if delete && !cmd && !alt {
                if !self.duplicates.is_busy() {
                    if !self.duplicates.selected_paths.is_empty() {
                        self.duplicates.confirm_danger_checked = false;
                        self.duplicates.confirm_modal_open = true;
                    } else if let Some(idx) = self.duplicates.focused_row {
                        if let Some((_, norm, is_protected)) = self.duplicates.visible_row_info(idx)
                        {
                            if is_protected {
                                self.toasts.warning(
                                    "File Dilindungi",
                                    Some(
                                        "File ini dilindungi guardrail sistem atau Whitelist."
                                            .to_owned(),
                                    ),
                                );
                            } else {
                                self.duplicates.selected_paths.insert(norm);
                                self.duplicates.confirm_danger_checked = false;
                                self.duplicates.confirm_modal_open = true;
                            }
                        }
                    }
                }
                return;
            }

            // Left / Right -> Navigasi file pratinjau sebelumnya / berikutnya
            if (left || right) && !cmd && !alt && self.preview.is_open {
                self.navigate_preview(ctx, if left { -1 } else { 1 });
                return;
            }

            // Esc -> Bertingkat: Tutup Preview -> Batal Pilih -> Lepas Fokus
            if esc {
                if self.preview.is_open {
                    self.preview.close();
                } else if !self.duplicates.selected_paths.is_empty() {
                    self.duplicates.clear_selection();
                } else if self.duplicates.focused_row.is_some() {
                    self.duplicates.focused_row = None;
                }
            }
            return;
        }

        // 6B. Pintasan Tab Pembersih (↑/↓, Home/End, Space centang, Enter/←/→ expand, Ctrl+A, Esc)
        if self.active_tab == NavTab::Cleaner {
            let visible_ids = visible_cleaner_target_ids(
                &self.targets,
                self.is_admin,
                self.cleaner_inputs.show_empty_targets,
            );

            if (up || down || home || end) && !cmd && !alt {
                let curr_idx = self
                    .cleaner_inputs
                    .focused_target_id
                    .as_deref()
                    .and_then(|id| visible_ids.iter().position(|v| v == id));
                let next_idx = if home {
                    (!visible_ids.is_empty()).then_some(0)
                } else if end {
                    (!visible_ids.is_empty()).then_some(visible_ids.len() - 1)
                } else if down {
                    move_focus_row(curr_idx, 1, visible_ids.len())
                } else {
                    move_focus_row(curr_idx, -1, visible_ids.len())
                };
                if let Some(idx) = next_idx {
                    self.cleaner_inputs.focused_target_id = Some(visible_ids[idx].clone());
                    self.cleaner_inputs.scroll_to_focused = true;
                }
                return;
            }

            if space && !cmd && !alt && !self.is_scanning && !self.is_cleaning {
                if let Some(fid) = self.cleaner_inputs.focused_target_id.clone() {
                    ctx.memory_mut(|m| {
                        if let Some(id) = m.focused() {
                            m.surrender_focus(id);
                        }
                    });
                    ctx.input_mut(|i| {
                        i.consume_key(egui::Modifiers::NONE, egui::Key::Space);
                    });
                    if let Some(t) = self.targets.iter_mut().find(|t| t.id == fid) {
                        if t.is_locked_for_user(self.is_admin) {
                            self.toasts.warning(
                                "Perlu Mode Admin",
                                Some("Aktifkan Mode Admin di Sidebar untuk memilih target Sistem.".to_owned()),
                            );
                        } else if !t.is_empty_after_scan()
                            || t.category == crate::core::cleaner::CleanerCategory::Custom
                        {
                            let next = !t.selected;
                            t.set_all_selected(next);
                        }
                    }
                }
                return;
            }

            if (enter || left || right) && !cmd && !alt {
                if let Some(fid) = self.cleaner_inputs.focused_target_id.clone() {
                    if let Some(t) = self.targets.iter().find(|t| t.id == fid) {
                        if !t.locations.is_empty() {
                            if enter {
                                ctx.memory_mut(|m| {
                                    if let Some(id) = m.focused() {
                                        m.surrender_focus(id);
                                    }
                                });
                                ctx.input_mut(|i| {
                                    i.consume_key(egui::Modifiers::NONE, egui::Key::Enter);
                                });
                                if !self.cleaner_inputs.expanded_targets.remove(&fid) {
                                    self.cleaner_inputs.expanded_targets.insert(fid);
                                }
                            } else if right {
                                self.cleaner_inputs.expanded_targets.insert(fid);
                            } else if left {
                                self.cleaner_inputs.expanded_targets.remove(&fid);
                            }
                        }
                    }
                }
                return;
            }

            if cmd && !shift && !alt && key_a && !self.is_scanning && !self.is_cleaning {
                let any_unselected = self.targets.iter().any(|t| {
                    visible_ids.contains(&t.id)
                        && !t.is_locked_for_user(self.is_admin)
                        && !t.is_empty_after_scan()
                        && !t.selected
                });
                for t in &mut self.targets {
                    if visible_ids.contains(&t.id)
                        && !t.is_locked_for_user(self.is_admin)
                        && !t.is_empty_after_scan()
                    {
                        t.set_all_selected(any_unselected);
                    }
                }
                return;
            }

            if esc && self.cleaner_inputs.focused_target_id.is_some() {
                self.cleaner_inputs.focused_target_id = None;
            }
            return;
        }

        // 6C. Pintasan Tab Salin Cepat (↑/↓ antrean sumber, Delete hapus dari antrean, Space Jeda/Lanjut)
        if self.active_tab == NavTab::FastCopy {
            if (up || down || home || end) && !cmd && !alt {
                let total = self.fast_copy.sources.len();
                if total > 0 {
                    let next_idx = if home {
                        Some(0)
                    } else if end {
                        Some(total - 1)
                    } else if down {
                        move_focus_row(self.fast_copy.focused_source_row, 1, total)
                    } else {
                        move_focus_row(self.fast_copy.focused_source_row, -1, total)
                    };
                    if let Some(idx) = next_idx {
                        self.fast_copy.focused_source_row = Some(idx);
                        self.fast_copy.scroll_to_focused = true;
                    }
                } else if up || down {
                    self.pending_page_scroll_y += if up { 120.0 } else { -120.0 };
                }
                return;
            }

            if (delete || backspace) && !cmd && !alt && !self.fast_copy.is_running {
                if let Some(idx) = self.fast_copy.focused_source_row {
                    if idx < self.fast_copy.sources.len() {
                        self.fast_copy.sources.remove(idx);
                        self.fast_copy.clamp_focus();
                    }
                }
                return;
            }

            if space && !cmd && !alt && self.fast_copy.is_running {
                ctx.input_mut(|i| {
                    i.consume_key(egui::Modifiers::NONE, egui::Key::Space);
                });
                if let Some(prog) = &self.fast_copy.active_progress {
                    prog.set_paused(!prog.is_paused());
                }
                return;
            }

            if esc && self.fast_copy.focused_source_row.is_some() {
                self.fast_copy.focused_source_row = None;
            }
            return;
        }

        // 6D. Scroll halaman halus via ↑/↓/Home/End pada Tab Dasbor, Pemeliharaan, & Riwayat
        if matches!(
            self.active_tab,
            NavTab::Dashboard | NavTab::Maintenance | NavTab::History
        ) {
            if !cmd && !alt {
                if up {
                    self.pending_page_scroll_y += 120.0;
                } else if down {
                    self.pending_page_scroll_y -= 120.0;
                } else if home {
                    self.pending_page_scroll_y += 4000.0;
                } else if end {
                    self.pending_page_scroll_y -= 4000.0;
                }
            }
            return;
        }

        // 6. Pintasan khusus Tab Analisis Disk
        if self.active_tab != NavTab::Analyzer {
            return;
        }
        if self.analyzer.sub_view == AnalyzerSubView::AllFilesFlat {
            self.analyzer.ensure_flat_cache();
        }

        // 6a. Jika Lightbox terbuka -> hanya Esc, Left, Right
        if self.preview.lightbox_open {
            if esc {
                self.preview.lightbox_open = false;
            } else if left {
                self.navigate_preview(ctx, -1);
            } else if right {
                self.navigate_preview(ctx, 1);
            }
            return;
        }

        // 6b. Backspace -> Naik 1 level folder
        if backspace && !cmd && !alt {
            if !self.analyzer.is_busy() && self.analyzer.go_up_level() {
                self.preview.close();
            }
            return;
        }

        // 6c. Ctrl + A -> Pilih Semua / Batal Pilih Semua
        if cmd && !shift && !alt && key_a {
            let wl = self.config.whitelist_paths();
            self.analyzer.toggle_select_all_visible(&wl);
            return;
        }

        // 6d. Navigasi baris: Up / Down / Home / End (+ Shift rentang & Live Preview)
        if (up || down || home || end) && !cmd && !alt {
            let total = self.analyzer.visible_row_count();
            let next_idx = if home {
                (total > 0).then_some(0)
            } else if end {
                (total > 0).then_some(total - 1)
            } else if down {
                move_focus_row(self.analyzer.focused_row, 1, total)
            } else {
                move_focus_row(self.analyzer.focused_row, -1, total)
            };

            if let Some(new_idx) = next_idx {
                if shift && (up || down) {
                    let anchor = self
                        .analyzer
                        .last_selected_row
                        .or(self.analyzer.focused_row)
                        .unwrap_or(new_idx);
                    let wl = self.config.whitelist_paths();
                    self.analyzer
                        .apply_shift_range_selection(anchor, new_idx, &wl);
                }
                self.analyzer.focused_row = Some(new_idx);
                self.analyzer.scroll_to_focused = true;

                // Live Preview: bila panel Preview terbuka & baris baru adalah file, ikuti otomatis
                if self.preview.is_open {
                    if let Some(entry) = self.analyzer.visible_row_entry(new_idx) {
                        if !entry.is_dir {
                            let is_same = self
                                .preview
                                .selected_path
                                .as_ref()
                                .map(|p| normalize_windows_path(p) == entry.norm_path)
                                .unwrap_or(false);
                            if !is_same {
                                self.open_file_preview(ctx, entry.path);
                            }
                        }
                    }
                }
            }
            return;
        }

        // 6e. Space -> Centang / batal centang baris yang difokuskan
        if space && !cmd && !alt {
            if !self.analyzer.is_busy() {
                if let Some(idx) = self.analyzer.focused_row {
                    ctx.memory_mut(|m| {
                        if let Some(id) = m.focused() {
                            m.surrender_focus(id);
                        }
                    });
                    ctx.input_mut(|i| {
                        i.consume_key(egui::Modifiers::NONE, egui::Key::Space);
                        i.consume_key(egui::Modifiers::SHIFT, egui::Key::Space);
                    });
                    let wl = self.config.whitelist_paths();
                    if let Err(reason) = self.analyzer.toggle_row_selection(idx, &wl, shift) {
                        self.toasts.warning("Item Dilindungi", Some(reason));
                    }
                }
            }
            return;
        }

        // 6f. Enter -> Drill-down folder atau buka Preview / Lightbox pada file
        if enter && !cmd && !alt {
            if let Some(idx) = self.analyzer.focused_row {
                if let Some(entry) = self.analyzer.visible_row_entry(idx) {
                    ctx.memory_mut(|m| {
                        if let Some(id) = m.focused() {
                            m.surrender_focus(id);
                        }
                    });
                    ctx.input_mut(|i| {
                        i.consume_key(egui::Modifiers::NONE, egui::Key::Enter);
                    });
                    if entry.is_dir {
                        if !self.analyzer.is_busy() && self.analyzer.drill_into_row(idx) {
                            self.preview.close();
                        }
                    } else {
                        let already_previewed = self.preview.is_open
                            && self
                                .preview
                                .selected_path
                                .as_ref()
                                .map(|p| normalize_windows_path(p) == entry.norm_path)
                                .unwrap_or(false);
                        if already_previewed {
                            self.preview.lightbox_open = true;
                        } else {
                            self.open_file_preview(ctx, entry.path);
                        }
                    }
                }
            }
            return;
        }

        // 6g. Delete -> Buka Modal Konfirmasi Recycle Bin (multi-seleksi -> fokus -> preview)
        if delete && !cmd && !alt {
            if !self.analyzer.is_busy() {
                let wl = self.config.whitelist_paths();
                let selected_items = self.analyzer.selected_visible_items(&wl);
                let focused_item = self
                    .analyzer
                    .focused_row
                    .and_then(|idx| self.analyzer.visible_row_entry(idx))
                    .map(|e| e.to_pending_delete());
                let preview_item = if self.preview.is_open {
                    self.preview.selected_path.as_ref().and_then(|p| {
                        let norm = normalize_windows_path(p);
                        self.analyzer
                            .find_visible_row_by_norm(&norm)
                            .and_then(|idx| self.analyzer.visible_row_entry(idx))
                            .map(|e| e.to_pending_delete())
                    })
                } else {
                    None
                };
                match resolve_analyzer_delete_targets(selected_items, focused_item, preview_item, &wl) {
                    Ok(targets) if !targets.is_empty() => {
                        self.analyzer.pending_delete = Some(targets);
                    }
                    Ok(_) => {}
                    Err(reason) => {
                        self.toasts.warning("Item Dilindungi", Some(reason));
                    }
                }
            }
            return;
        }

        // 6h. Left / Right -> Navigasi file pratinjau sebelumnya / berikutnya
        if (left || right) && !cmd && !alt && self.preview.is_open {
            self.navigate_preview(ctx, if left { -1 } else { 1 });
            return;
        }

        // 6i. Esc -> Bertingkat: Tutup Preview -> Bersihkan Seleksi -> Lepas Fokus
        if esc {
            if self.preview.is_open {
                self.preview.close();
            } else if !self.analyzer.selected_paths.is_empty() {
                self.analyzer.selected_paths.clear();
                self.analyzer.last_selected_row = None;
            } else if self.analyzer.focused_row.is_some() {
                self.analyzer.focused_row = None;
            }
        }
    }
}

impl eframe::App for RapiDiskApp {
    fn update(&mut self, ctx: &egui::Context, _frame: &mut eframe::Frame) {
        self.poll_background_events(ctx);

        // Muat status relokasi otomatis saat pertama kali membuka Tab Pemeliharaan
        if self.active_tab == NavTab::Maintenance
            && !self.maintenance.overview_loaded
            && !self.maintenance.overview_loading
        {
            self.start_relocation_overview_scan(ctx);
        }

        // Perekaman suhu disk kontinu tiap 5 detik di SEMUA tab (Mode Admin) agar kenaikan saat Salin Cepat/Scan terekam penuh
        if self.is_admin && !self.drives.is_empty() {
            ctx.request_repaint_after(Duration::from_secs(5));
            if !self.is_polling_temps && self.last_temp_poll.elapsed() >= Duration::from_secs(5) {
                self.start_temp_poll(ctx);
            }
        }

        // Segarkan UI secara halus selama progres pembersihan, pemindaian, atau pengosongan Recycle Bin berjalan
        if self.is_scanning || self.is_cleaning || self.maintenance.recycle_bin_progress.is_some() {
            ctx.request_repaint_after(Duration::from_millis(60));
        }

        let cleaner_snap = self.cleaner_progress.as_ref().map(|p| p.snapshot());
        let cleaner_badge_progress = cleaner_snap.as_ref().map(|s| {
            let col = match s.kind {
                CleanerProgressKind::Permanent => STATUS_ROSE,
                CleanerProgressKind::RecycleBin => STATUS_EMERALD,
                CleanerProgressKind::DryRun | CleanerProgressKind::Scan => ACCENT_CYAN,
            };
            (s.percent(), col)
        });
        let maint_badge_progress = self
            .maintenance
            .recycle_bin_progress
            .as_ref()
            .map(|p| p.snapshot().percent());

        let badges = SidebarBadges {
            critical_drives: self
                .drives
                .iter()
                .filter(|d| d.health == DriveHealth::Critical)
                .count(),
            warning_drives: self
                .drives
                .iter()
                .filter(|d| d.health == DriveHealth::Warning)
                .count(),
            cleanable_bytes: self.targets.iter().map(|t| t.size_bytes).sum(),
            cleaner_progress: cleaner_badge_progress,
            maintenance_progress: maint_badge_progress,
            is_busy: self.is_scanning || self.is_cleaning,
            is_analyzing: self.analyzer.is_scanning,
            is_scanning_duplicates: self.duplicates.is_scanning,
            duplicate_wasted_bytes: self.duplicates.wasted_bytes(),
            fast_copy_progress: self.fast_copy.progress_percent(),
            history_count: self.history_store.entries.len(),
            update_available_tag: self
                .update_ui
                .available_release
                .as_ref()
                .map(|r| r.tag_name.clone()),
            is_checking_update: self.update_ui.checking,
        };

        // 1. Sidebar Kiri (picu ulang animasi Dasbor bila berpindah masuk ke Tab Dasbor)
        let prev_tab = self.active_tab;
        let sidebar_action = show_sidebar(
            ctx,
            &mut self.active_tab,
            self.is_admin,
            &badges,
            self.brand_icon.as_ref(),
        );
        if prev_tab == NavTab::Analyzer && self.active_tab != NavTab::Analyzer {
            self.analyzer.release_flat_cache();
        }
        if prev_tab != NavTab::Dashboard && self.active_tab == NavTab::Dashboard {
            self.dashboard_anim.restart();
        }
        if prev_tab != NavTab::Analyzer && self.active_tab == NavTab::Analyzer {
            self.analyzer.anim.restart();
        }
        match sidebar_action {
            SidebarAction::None => {}
            SidebarAction::RequestAdminMode => {
                self.request_admin_elevation(ctx);
            }
            SidebarAction::RescanAll => {
                self.start_background_scan(ctx, true);
            }
            SidebarAction::OpenShortcutsHelp => {
                self.shortcuts_modal_open = !self.shortcuts_modal_open;
            }
            SidebarAction::OpenUpdateModal => {
                self.update_ui.modal_open = true;
            }
            SidebarAction::CheckForUpdates => {
                self.start_update_check(ctx, true);
            }
        }

        // Pintasan keyboard global & Analisis Disk (dengan prioritas modal dan guard TextEdit)
        self.handle_keyboard_shortcuts(ctx);

        // 2. Sticky Bottom Action Bar (Tab Pembersih & Tab File Duplikat)
        if self.active_tab == NavTab::Cleaner {
            let sticky_act = show_cleaner_sticky_bar(
                ctx,
                &self.targets,
                &mut self.delete_pref,
                self.is_admin,
                self.is_scanning,
                self.is_cleaning,
                cleaner_snap.as_ref(),
            );
            self.handle_cleaner_action(ctx, sticky_act);
        } else if self.active_tab == NavTab::Duplicates {
            let dup_sticky = show_duplicates_sticky_bar(ctx, &mut self.duplicates);
            self.handle_duplicates_action(ctx, dup_sticky);
        }

        // 2b. Panel Pratinjau Sisi Kanan / Inspector (Tab Analisis Disk & File Duplikat)
        let preview_tab_active = matches!(self.active_tab, NavTab::Analyzer | NavTab::Duplicates);
        let preview_pos = if preview_tab_active && self.preview.is_open {
            self.preview_position_info()
        } else {
            None
        };
        if preview_tab_active && self.preview.is_open {
            let wl = self.config.whitelist_paths();
            let prev_act = show_preview_inspector_panel(ctx, &mut self.preview, preview_pos, &wl);
            self.handle_preview_action(ctx, prev_act);
        }

        let selected_preview_norm = if self.preview.is_open {
            self.preview
                .selected_path
                .as_ref()
                .map(|p| normalize_windows_path(p))
        } else {
            None
        };

        // Drag & Drop file/folder dari Windows Explorer saat berada di Tab Salin Cepat
        let (is_dragging_files, dropped_paths): (bool, Vec<PathBuf>) = ctx.input(|i| {
            let dragging = !i.raw.hovered_files.is_empty();
            let dropped = i
                .raw
                .dropped_files
                .iter()
                .filter_map(|f| f.path.clone())
                .collect();
            (dragging, dropped)
        });
        if self.active_tab == NavTab::FastCopy
            && !self.fast_copy.is_running
            && !dropped_paths.is_empty()
        {
            let added = self.fast_copy.add_sources(dropped_paths);
            if added > 0 {
                self.toasts.info(
                    "Ditambahkan via Drag & Drop",
                    Some(format!("{added} item masuk ke antrean Salin Cepat.")),
                );
            }
        } else if self.active_tab == NavTab::Duplicates
            && !self.duplicates.is_busy()
            && !dropped_paths.is_empty()
        {
            let added = self.duplicates.add_roots(dropped_paths);
            if added > 0 {
                self.toasts.info(
                    "Folder Ditambahkan via Drag & Drop",
                    Some(format!("{added} lokasi masuk ke target analisa duplikat.")),
                );
            }
        }

        // 3. Panel Konten Utama
        let main_act = show_main_content(
            ctx,
            self.active_tab,
            &self.drives,
            &mut self.targets,
            &self.config,
            &mut self.cleaner_inputs,
            &mut self.analyzer,
            &mut self.duplicates,
            &mut self.fast_copy,
            &mut self.maintenance,
            &self.history_store,
            &self.temp_log,
            &mut self.history_ui,
            &self.dashboard_anim,
            &self.update_ui,
            selected_preview_norm.as_deref(),
            is_dragging_files,
            self.pending_page_scroll_y,
            self.is_admin,
            self.is_scanning,
            self.is_cleaning,
        );

        match main_act {
            MainContentAction::None => {}
            MainContentAction::Dashboard(dash_act) => match dash_act {
                DashboardAction::None => {}
                DashboardAction::OpenCleaner => {
                    self.active_tab = NavTab::Cleaner;
                }
                DashboardAction::RescanAll => {
                    self.start_background_scan(ctx, true);
                }
                DashboardAction::RequestAdminMode => {
                    self.request_admin_elevation(ctx);
                }
                DashboardAction::OpenDriveExplorer(path) => {
                    if let Err(err) = open_in_explorer(&path) {
                        self.toasts.error("Gagal Membuka Explorer", Some(err));
                    }
                }
                DashboardAction::AnalyzeDrive(root_path) => {
                    self.active_tab = NavTab::Analyzer;
                    self.start_analyzer_scan(ctx, root_path);
                }
                DashboardAction::OpenTempLog(disk_key) => {
                    self.history_ui.sub_tab = HistorySubTab::TempLog;
                    self.history_ui.temp_disk_filter = disk_key;
                    self.switch_tab(NavTab::History);
                }
            },
            MainContentAction::Cleaner(clean_act) => {
                self.handle_cleaner_action(ctx, clean_act);
            }
            MainContentAction::Analyzer(an_act) => {
                self.handle_analyzer_action(ctx, an_act);
            }
            MainContentAction::Duplicates(dup_act) => {
                self.handle_duplicates_action(ctx, dup_act);
            }
            MainContentAction::FastCopy(fc_act) => {
                self.handle_fast_copy_action(ctx, fc_act);
            }
            MainContentAction::Maintenance(m_act) => {
                self.handle_maintenance_action(ctx, m_act);
            }
            MainContentAction::History(h_act) => {
                self.handle_history_action(ctx, h_act);
            }
            MainContentAction::Update(upd_act) => {
                self.handle_update_action(ctx, upd_act);
            }
        }

        // 4. Modal Konfirmasi Ganda Mode Hapus Permanen
        if show_permanent_confirm_modal(
            ctx,
            &mut self.confirm_permanent_open,
            &mut self.confirm_permanent_checked,
            &self.targets,
            self.is_admin,
        ) {
            self.start_background_clean(ctx, CleanMode::Permanent);
        }

        // 5. Modal Konfirmasi Hapus Item Analisis Disk ke Recycle Bin (Tunggal / Massal)
        if let Some(confirmed_items) =
            show_analyzer_delete_modal(ctx, &mut self.analyzer.pending_delete)
        {
            self.start_analyzer_delete_batch(ctx, confirmed_items);
        }

        // 6. Modal Hasil Simulasi / Pembersihan
        if show_clean_report_modal(ctx, &mut self.active_report) {
            if let Err(err) = open_recycle_bin() {
                self.toasts.error("Gagal Membuka Recycle Bin", Some(err));
            }
        }

        // 6b. Modal Lightbox Pratinjau Ukuran Penuh (Analisis Disk & File Duplikat)
        if preview_tab_active && self.preview.lightbox_open {
            let lb_act = show_preview_lightbox_modal(ctx, &mut self.preview, preview_pos);
            self.handle_preview_action(ctx, lb_act);
        }

        // 6e. Modal Konfirmasi Hapus File Duplikat (Recycle Bin / Permanen / Grup Penuh)
        if let Some((items, mode)) = show_duplicates_confirm_modal(ctx, &mut self.duplicates) {
            self.start_duplicate_delete(ctx, items, mode);
        }

        // 6c. Modal Panduan Pintasan Keyboard (? / F1)
        show_shortcuts_modal(ctx, &mut self.shortcuts_modal_open);

        // 6d. Modal Pembaruan RapiDisk (In-App Updater)
        let upd_modal_act = show_update_modal(
            ctx,
            &mut self.update_ui,
            &mut self.config.auto_check_updates,
        );
        self.handle_update_action(ctx, upd_modal_act);

        // 7. Floating Toast Notifications
        self.toasts.show(ctx);
    }

    fn on_exit(&mut self, _gl: Option<&eframe::glow::Context>) {
        if self.temp_log.total_samples() > 0 {
            let _ = save_temp_log(&self.temp_log);
        }
    }
}
