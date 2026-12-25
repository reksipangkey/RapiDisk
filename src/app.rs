use crate::core::cleaner::{
    build_all_targets, empty_recycle_bin, execute_clean, query_recycle_bin, scan_targets,
    CleanMode, CleanReport, CleanTarget, DeletePreference, TargetScanOutcome,
};
use crate::core::config::{config_dir, load_config, save_config, RapiDiskConfig};
use crate::core::drives::{list_drives, DriveHealth, DriveInfo};
use crate::core::elevation;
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
    LARGE_FILE_THRESHOLD_BYTES,
};
use crate::ui::analyzer_view::{
    show_analyzer_delete_modal, AnalyzerAction, AnalyzerState, PendingAnalyzerDelete,
};
use crate::ui::cleaner_view::{
    show_clean_report_modal, show_cleaner_sticky_bar, show_permanent_confirm_modal, CleanerAction,
    CleanerUiInputs,
};
use crate::ui::dashboard::DashboardAction;
use crate::ui::dwm::apply_dark_titlebar;
use crate::ui::history_view::{HistoryAction, HistoryUiState};
use crate::ui::icons::IconKind;
use crate::ui::maintenance_view::{MaintenanceAction, MaintenanceUiState};
use crate::ui::preview_panel::{
    show_preview_inspector_panel, show_preview_lightbox_modal, PreviewAction, PreviewUiState,
};
use crate::ui::sidebar::{show_sidebar, SidebarAction, SidebarBadges};
use crate::ui::theme::{apply_theme, setup_fonts};
use crate::ui::toast::ToastManager;
use crate::ui::views::{show_main_content, MainContentAction};
use eframe::egui;
use std::collections::HashMap;
use std::path::PathBuf;
use std::sync::mpsc::{self, Receiver, Sender};

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum NavTab {
    Dashboard,
    Cleaner,
    Analyzer,
    Maintenance,
    History,
}

impl NavTab {
    pub const ALL: [NavTab; 5] = [
        NavTab::Dashboard,
        NavTab::Cleaner,
        NavTab::Analyzer,
        NavTab::Maintenance,
        NavTab::History,
    ];

    pub fn label(self) -> &'static str {
        match self {
            NavTab::Dashboard => "Dasbor",
            NavTab::Cleaner => "Pembersih",
            NavTab::Analyzer => "Analisis Disk",
            NavTab::Maintenance => "Pemeliharaan",
            NavTab::History => "Riwayat & Log",
        }
    }

    pub fn title(self) -> &'static str {
        match self {
            NavTab::Dashboard => "Dasbor Drive",
            NavTab::Cleaner => "Pembersih Terkurasi",
            NavTab::Analyzer => "Analisis Disk Visual",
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
            NavTab::Maintenance => IconKind::Maintenance,
            NavTab::History => IconKind::History,
        }
    }
}

enum BgEvent {
    ScanFinished {
        drives: Vec<DriveInfo>,
        outcomes: Vec<TargetScanOutcome>,
        recycle_bin: (u64, u64),
        notify_toast: bool,
    },
    CleanFinished {
        report: CleanReport,
    },
    AnalyzerFinished {
        outcome: Result<ScanResult, String>,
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
    active_report: Option<CleanReport>,
    analyzer: AnalyzerState,
    preview: PreviewUiState,
    maintenance: MaintenanceUiState,
    history_store: HistoryStore,
    history_ui: HistoryUiState,
    toasts: ToastManager,
    brand_icon: Option<egui::TextureHandle>,
    bg_tx: Sender<BgEvent>,
    bg_rx: Receiver<BgEvent>,
}

impl RapiDiskApp {
    pub fn new(cc: &eframe::CreationContext<'_>) -> Self {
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
            active_report: None,
            analyzer,
            preview: PreviewUiState::default(),
            maintenance,
            history_store,
            history_ui: HistoryUiState::default(),
            toasts: ToastManager::default(),
            brand_icon,
            bg_tx,
            bg_rx,
        };

        app.start_background_scan(&cc.egui_ctx, false);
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
        let mut rebuilt = build_all_targets(&self.config);
        for t in &mut rebuilt {
            if let Some(&was_selected) = prev_sel.get(&t.id) {
                t.selected = was_selected;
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
        let targets_snapshot = self.targets.clone();
        let whitelist_snapshot = self.config.whitelist_paths();
        let tx = self.bg_tx.clone();
        let repaint_ctx = ctx.clone();

        std::thread::spawn(move || {
            let drives = list_drives();
            let outcomes = scan_targets(&targets_snapshot, &whitelist_snapshot);
            let recycle_bin = query_recycle_bin();
            let _ = tx.send(BgEvent::ScanFinished {
                drives,
                outcomes,
                recycle_bin,
                notify_toast,
            });
            repaint_ctx.request_repaint();
        });
    }

    fn start_background_clean(&mut self, ctx: &egui::Context, mode: CleanMode) {
        if self.is_scanning || self.is_cleaning {
            return;
        }
        let selected_count = self
            .targets
            .iter()
            .filter(|t| t.selected && !t.is_locked_for_user(self.is_admin))
            .count();
        if selected_count == 0 {
            self.toasts.warning(
                "Belum Ada Target Dipilih",
                Some("Centang minimal satu target pembersih terlebih dahulu.".to_owned()),
            );
            return;
        }

        self.is_cleaning = true;
        let targets_snapshot = self.targets.clone();
        let whitelist_snapshot = self.config.whitelist_paths();
        let is_admin = self.is_admin;
        let tx = self.bg_tx.clone();
        let repaint_ctx = ctx.clone();

        std::thread::spawn(move || {
            let report = execute_clean(&targets_snapshot, mode, &whitelist_snapshot, is_admin);
            let _ = tx.send(BgEvent::CleanFinished { report });
            repaint_ctx.request_repaint();
        });
    }

    fn start_analyzer_scan(&mut self, ctx: &egui::Context, path: PathBuf) {
        if self.analyzer.is_scanning {
            return;
        }
        if !path.exists() || !path.is_dir() {
            self.toasts.error(
                "Path Tidak Valid",
                Some(format!("Folder/drive tidak ditemukan: {}", path.display())),
            );
            return;
        }

        let progress = ScanProgress::new();
        self.analyzer.path_input = path.display().to_string();
        self.analyzer.is_scanning = true;
        self.analyzer.active_progress = Some(progress.clone());
        self.analyzer.nav_indices.clear();
        self.preview.close();

        let tx = self.bg_tx.clone();
        let repaint_ctx = ctx.clone();

        std::thread::spawn(move || {
            let outcome = scan_directory_parallel(path, progress, LARGE_FILE_THRESHOLD_BYTES);
            let _ = tx.send(BgEvent::AnalyzerFinished { outcome });
            repaint_ctx.request_repaint();
        });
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

    fn preview_position_info(&self) -> Option<(usize, usize)> {
        let sel = self.preview.selected_path.as_ref()?;
        let sel_norm = normalize_windows_path(sel);
        let list = self.analyzer.current_previewable_files();
        let pos = list
            .iter()
            .position(|p| normalize_windows_path(p) == sel_norm)?;
        Some((pos, list.len()))
    }

    fn navigate_preview(&mut self, ctx: &egui::Context, delta: isize) {
        let list = self.analyzer.current_previewable_files();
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
        self.open_file_preview(ctx, list[next_idx].clone());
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
                self.analyzer.pending_delete = Some(item);
            }
        }
    }

    fn execute_analyzer_delete(&mut self, ctx: &egui::Context, item: PendingAnalyzerDelete) {
        let wl = self.config.whitelist_paths();
        match delete_item_to_recycle_bin(&item.path, &wl) {
            Ok(()) => {
                let norm = normalize_windows_path(&item.path);
                let deleted_was_previewed = self
                    .preview
                    .selected_path
                    .as_ref()
                    .map(|p| normalize_windows_path(p) == norm)
                    .unwrap_or(false);
                if let Some(res) = &mut self.analyzer.result {
                    res.root.remove_by_norm_path(&norm);
                    res.large_files
                        .retain(|f| normalize_windows_path(&f.path) != norm);
                    let mut cursor = &res.root;
                    let mut valid_len = 0;
                    for &idx in &self.analyzer.nav_indices {
                        if let Some(next) = cursor.children.get(idx) {
                            cursor = next;
                            valid_len += 1;
                        } else {
                            break;
                        }
                    }
                    self.analyzer.nav_indices.truncate(valid_len);
                }

                if deleted_was_previewed {
                    self.preview.close();
                }

                self.record_history(
                    HistoryKind::AnalyzerDelete,
                    format!("Hapus {}", item.name),
                    "Dipindahkan ke Recycle Bin dari Tab Analisis Disk.".to_owned(),
                    item.size_on_disk,
                    1,
                    0,
                    vec![item.path.display().to_string()],
                );

                self.toasts.success(
                    "Dipindahkan ke Recycle Bin",
                    Some(format!(
                        "{} ({}) berhasil dipindahkan.",
                        item.name,
                        format_bytes(item.size_on_disk)
                    )),
                );
                self.start_background_scan(ctx, false);
            }
            Err(err) => {
                self.toasts
                    .error("Gagal Memindahkan ke Recycle Bin", Some(err));
            }
        }
    }

    fn poll_background_events(&mut self, ctx: &egui::Context) {
        while let Ok(event) = self.bg_rx.try_recv() {
            match event {
                BgEvent::ScanFinished {
                    drives,
                    outcomes,
                    recycle_bin,
                    notify_toast,
                } => {
                    self.is_scanning = false;
                    self.drives = drives;
                    self.maintenance.recycle_bin_size = recycle_bin.0;
                    self.maintenance.recycle_bin_items = recycle_bin.1;
                    for outcome in outcomes {
                        if let Some(target) = self.targets.iter_mut().find(|t| t.id == outcome.id) {
                            target.size_bytes = outcome.size_bytes;
                            target.file_count = outcome.file_count;
                            target.skipped_reparse = outcome.skipped_reparse;
                            target.running_processes = outcome.running_processes;
                            target.scanned = true;
                        }
                    }

                    let total_bytes: u64 = self.targets.iter().map(|t| t.size_bytes).sum();
                    if notify_toast {
                        self.toasts.success(
                            "Pemindaian Selesai",
                            Some(format!(
                                "{} drive terdeteksi • Potensi hemat {}.",
                                self.drives.len(),
                                format_bytes(total_bytes)
                            )),
                        );
                    }
                }
                BgEvent::CleanFinished { report } => {
                    self.is_cleaning = false;
                    let hist_kind = match report.mode {
                        CleanMode::DryRun => HistoryKind::DryRun,
                        CleanMode::RecycleBin => HistoryKind::CleanRecycleBin,
                        CleanMode::Permanent => HistoryKind::CleanPermanent,
                    };
                    let title = format!("{} ({} target)", report.mode.label(), report.targets_count);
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
                    self.active_report = Some(report);
                }
                BgEvent::AnalyzerFinished { outcome } => {
                    self.analyzer.is_scanning = false;
                    self.analyzer.active_progress = None;
                    match outcome {
                        Ok(res) => {
                            let cancelled = res.was_cancelled;
                            let total = format_bytes(res.root.size_on_disk);
                            let files = format_count(res.root.file_count);
                            let secs = res.elapsed_secs;
                            self.analyzer.result = Some(res);
                            self.analyzer.nav_indices.clear();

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
                                    Some(format!("{total} ({files} file) dalam {secs:.1} dtk.")),
                                );
                            }
                        }
                        Err(err) => {
                            self.toasts.error("Gagal Memindai Disk", Some(err));
                        }
                    }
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
            }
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
            AnalyzerAction::StartScan(path) => {
                self.start_analyzer_scan(ctx, path);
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
                self.analyzer.pending_delete = Some(item);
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
                let (rb_sz, rb_cnt) = query_recycle_bin();
                match empty_recycle_bin() {
                    Ok(()) => {
                        self.maintenance.recycle_bin_size = 0;
                        self.maintenance.recycle_bin_items = 0;
                        self.record_history(
                            HistoryKind::Maintenance,
                            "Kosongkan Recycle Bin".to_owned(),
                            format!("{} item dikosongkan dari Recycle Bin.", format_count(rb_cnt)),
                            rb_sz,
                            rb_cnt,
                            0,
                            vec![],
                        );
                        self.toasts.success(
                            "Recycle Bin Dikosongkan",
                            Some(format!("{} dibebaskan.", format_bytes(rb_sz))),
                        );
                        self.start_background_scan(ctx, false);
                    }
                    Err(err) => {
                        self.toasts.error("Gagal Mengosongkan Recycle Bin", Some(err));
                    }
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
            is_busy: self.is_scanning || self.is_cleaning,
            is_analyzing: self.analyzer.is_scanning,
            history_count: self.history_store.entries.len(),
        };

        // 1. Sidebar Kiri
        let sidebar_action = show_sidebar(
            ctx,
            &mut self.active_tab,
            self.is_admin,
            &badges,
            self.brand_icon.as_ref(),
        );
        match sidebar_action {
            SidebarAction::None => {}
            SidebarAction::RequestAdminMode => {
                self.request_admin_elevation(ctx);
            }
            SidebarAction::RescanAll => {
                self.start_background_scan(ctx, true);
            }
        }

        // Pintasan keyboard untuk Panel Preview & Lightbox di Tab Analisis Disk
        if self.active_tab == NavTab::Analyzer
            && self.preview.is_open
            && !ctx.wants_keyboard_input()
        {
            let (esc, left, right) = ctx.input(|i| {
                (
                    i.key_pressed(egui::Key::Escape),
                    i.key_pressed(egui::Key::ArrowLeft),
                    i.key_pressed(egui::Key::ArrowRight),
                )
            });
            if esc {
                if self.preview.lightbox_open {
                    self.preview.lightbox_open = false;
                } else {
                    self.preview.close();
                }
            } else if left {
                self.navigate_preview(ctx, -1);
            } else if right {
                self.navigate_preview(ctx, 1);
            }
        }

        // 2. Sticky Bottom Action Bar (khusus Tab Pembersih)
        if self.active_tab == NavTab::Cleaner {
            let sticky_act = show_cleaner_sticky_bar(
                ctx,
                &self.targets,
                &mut self.delete_pref,
                self.is_admin,
                self.is_scanning,
                self.is_cleaning,
            );
            self.handle_cleaner_action(ctx, sticky_act);
        }

        // 2b. Panel Pratinjau Sisi Kanan / Inspector (khusus Tab Analisis Disk)
        let preview_pos = if self.active_tab == NavTab::Analyzer && self.preview.is_open {
            self.preview_position_info()
        } else {
            None
        };
        if self.active_tab == NavTab::Analyzer && self.preview.is_open {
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

        // 3. Panel Konten Utama
        let main_act = show_main_content(
            ctx,
            self.active_tab,
            &self.drives,
            &mut self.targets,
            &self.config,
            &mut self.cleaner_inputs,
            &mut self.analyzer,
            &mut self.maintenance,
            &self.history_store,
            &mut self.history_ui,
            selected_preview_norm.as_deref(),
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
                DashboardAction::OpenDriveExplorer(path) => {
                    if let Err(err) = open_in_explorer(&path) {
                        self.toasts.error("Gagal Membuka Explorer", Some(err));
                    }
                }
                DashboardAction::AnalyzeDrive(root_path) => {
                    self.active_tab = NavTab::Analyzer;
                    self.start_analyzer_scan(ctx, root_path);
                }
            },
            MainContentAction::Cleaner(clean_act) => {
                self.handle_cleaner_action(ctx, clean_act);
            }
            MainContentAction::Analyzer(an_act) => {
                self.handle_analyzer_action(ctx, an_act);
            }
            MainContentAction::Maintenance(m_act) => {
                self.handle_maintenance_action(ctx, m_act);
            }
            MainContentAction::History(h_act) => {
                self.handle_history_action(ctx, h_act);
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

        // 5. Modal Konfirmasi Hapus Item Analisis Disk ke Recycle Bin
        if let Some(confirmed_item) =
            show_analyzer_delete_modal(ctx, &mut self.analyzer.pending_delete)
        {
            self.execute_analyzer_delete(ctx, confirmed_item);
        }

        // 6. Modal Hasil Simulasi / Pembersihan
        if show_clean_report_modal(ctx, &mut self.active_report) {
            if let Err(err) = open_recycle_bin() {
                self.toasts.error("Gagal Membuka Recycle Bin", Some(err));
            }
        }

        // 6b. Modal Lightbox Pratinjau Ukuran Penuh
        if self.active_tab == NavTab::Analyzer && self.preview.lightbox_open {
            let lb_act = show_preview_lightbox_modal(ctx, &mut self.preview, preview_pos);
            self.handle_preview_action(ctx, lb_act);
        }

        // 7. Floating Toast Notifications
        self.toasts.show(ctx);
    }
}
