use crate::core::drives::DriveInfo;
use crate::core::fast_copy::{
    estimate_eta_secs, is_same_volume, quick_source_file_size, ConflictPolicy, CopyOperation,
    FastCopyProgress, FastCopyReport, ThreadMode,
};
use crate::core::format::{format_bytes, format_count, format_duration_secs};
use crate::core::safety::normalize_windows_path;
use crate::core::shell_integration::ExplorerMenuStatus;
use crate::ui::icons::{paint_icon, IconKind};
use crate::ui::theme::{
    bold_font, card_frame, inset_frame, mono_font, with_alpha, ACCENT_CYAN, BG_CANVAS, BG_CARD,
    BG_INSET, BORDER_SUBTLE, STATUS_AMBER, STATUS_EMERALD, STATUS_ROSE, TEXT_MUTED, TEXT_PRIMARY,
    TEXT_SECONDARY,
};
use eframe::egui::{
    self, pos2, vec2, Align, Align2, Color32, CornerRadius, Margin, Sense, Stroke, StrokeKind,
};
use std::collections::VecDeque;
use std::path::{Path, PathBuf};
use std::time::Instant;

const MAX_SPEED_SAMPLES: usize = 60;

pub enum FastCopyAction {
    None,
    BrowseAddFiles,
    BrowseAddFolder,
    BrowseDestFolder,
    StartTransfer,
    TogglePause,
    CancelTransfer,
    RetryFailed,
    OpenDestFolder(PathBuf),
    InstallExplorerMenu,
    UninstallExplorerMenu,
}

#[derive(Debug, Clone)]
pub struct SourceQueueItem {
    pub path: PathBuf,
    pub name: String,
    pub is_dir: bool,
    pub file_size: Option<u64>,
}

pub struct FastCopyUiState {
    pub sources: Vec<SourceQueueItem>,
    pub dest_input: String,
    pub operation: CopyOperation,
    pub conflict_policy: ConflictPolicy,
    pub thread_mode: ThreadMode,
    pub verify_checksum: bool,
    pub is_running: bool,
    pub active_progress: Option<FastCopyProgress>,
    pub last_report: Option<FastCopyReport>,
    pub focused_source_row: Option<usize>,
    pub scroll_to_focused: bool,
    pub explorer_menu_status: ExplorerMenuStatus,
    // Telemetri kecepatan live (rolling sparkline)
    pub speed_samples_mbps: VecDeque<f32>,
    pub current_speed_mbps: f64,
    pub peak_speed_mbps: f64,
    last_sample_time: Option<Instant>,
    last_sample_bytes: u64,
    started_at: Option<Instant>,
}

impl Default for FastCopyUiState {
    fn default() -> Self {
        Self {
            sources: Vec::new(),
            dest_input: String::new(),
            operation: CopyOperation::Copy,
            conflict_policy: ConflictPolicy::SmartSkip,
            thread_mode: ThreadMode::Auto,
            verify_checksum: false,
            is_running: false,
            active_progress: None,
            last_report: None,
            focused_source_row: None,
            scroll_to_focused: false,
            explorer_menu_status: ExplorerMenuStatus::NotInstalled,
            speed_samples_mbps: VecDeque::with_capacity(MAX_SPEED_SAMPLES),
            current_speed_mbps: 0.0,
            peak_speed_mbps: 0.0,
            last_sample_time: None,
            last_sample_bytes: 0,
            started_at: None,
        }
    }
}

impl FastCopyUiState {
    pub fn clamp_focus(&mut self) {
        if self.sources.is_empty() {
            self.focused_source_row = None;
        } else if let Some(idx) = self.focused_source_row {
            if idx >= self.sources.len() {
                self.focused_source_row = Some(self.sources.len() - 1);
            }
        }
    }

    /// Menambahkan satu atau banyak path sumber ke antrean dengan deduplikasi otomatis.
    /// Mengembalikan jumlah item baru yang berhasil ditambahkan.
    pub fn add_sources(&mut self, paths: impl IntoIterator<Item = PathBuf>) -> usize {
        let mut added = 0usize;
        for path in paths {
            if !path.exists() {
                continue;
            }
            let norm = normalize_windows_path(&path);
            if norm.is_empty()
                || self
                    .sources
                    .iter()
                    .any(|s| normalize_windows_path(&s.path) == norm)
            {
                continue;
            }
            let is_dir = path.is_dir();
            let name = path
                .file_name()
                .map(|n| n.to_string_lossy().into_owned())
                .filter(|s| !s.is_empty())
                .unwrap_or_else(|| path.display().to_string());
            let file_size = if is_dir {
                None
            } else {
                quick_source_file_size(&path)
            };
            self.sources.push(SourceQueueItem {
                path,
                name,
                is_dir,
                file_size,
            });
            added += 1;
        }
        added
    }

    pub fn reset_telemetry_for_start(&mut self) {
        self.speed_samples_mbps.clear();
        self.current_speed_mbps = 0.0;
        self.peak_speed_mbps = 0.0;
        self.last_sample_time = Some(Instant::now());
        self.last_sample_bytes = 0;
        self.started_at = Some(Instant::now());
        self.last_report = None;
    }

    /// Memperbarui sampel kecepatan live tiap >= 250 ms saat transfer berjalan.
    pub fn sample_speed(&mut self, bytes_done: u64, is_paused: bool) {
        let now = Instant::now();
        let Some(prev_t) = self.last_sample_time else {
            self.last_sample_time = Some(now);
            self.last_sample_bytes = bytes_done;
            return;
        };
        let dt = now.duration_since(prev_t).as_secs_f64();
        if dt < 0.25 {
            return;
        }
        let delta_bytes = bytes_done.saturating_sub(self.last_sample_bytes);
        let mbps = if is_paused {
            0.0
        } else {
            (delta_bytes as f64 / (1024.0 * 1024.0)) / dt
        };
        // Exponential moving average halus agar grafik enak dibaca
        self.current_speed_mbps = if self.speed_samples_mbps.is_empty() || is_paused {
            mbps
        } else {
            self.current_speed_mbps * 0.35 + mbps * 0.65
        };
        if self.current_speed_mbps > self.peak_speed_mbps {
            self.peak_speed_mbps = self.current_speed_mbps;
        }
        if self.speed_samples_mbps.len() >= MAX_SPEED_SAMPLES {
            self.speed_samples_mbps.pop_front();
        }
        self.speed_samples_mbps
            .push_back(self.current_speed_mbps as f32);
        self.last_sample_time = Some(now);
        self.last_sample_bytes = bytes_done;
    }

    /// Persentase progres (0..=100) untuk badge dinamis pada Sidebar.
    pub fn progress_percent(&self) -> Option<u8> {
        if !self.is_running {
            return None;
        }
        let snap = self.active_progress.as_ref()?.snapshot();
        if snap.total_bytes > 0 {
            let pct = ((snap.bytes_done as f64 / snap.total_bytes as f64) * 100.0)
                .clamp(0.0, 100.0) as u8;
            Some(pct)
        } else if snap.total_files > 0 {
            let pct = ((snap.files_done as f64 / snap.total_files as f64) * 100.0)
                .clamp(0.0, 100.0) as u8;
            Some(pct)
        } else {
            Some(0)
        }
    }
}

pub fn show_fast_copy_view(
    ui: &mut egui::Ui,
    state: &mut FastCopyUiState,
    drives: &[DriveInfo],
    is_dragging_files: bool,
) -> FastCopyAction {
    let mut action = FastCopyAction::None;
    let running = state.is_running;

    // 0. Bar Integrasi Menu Klik Kanan Windows Explorer (HKCU, tanpa Admin)
    inset_frame().show(ui, |ui| {
        ui.set_width(ui.available_width());
        ui.horizontal(|ui| {
            let (ic, _) = ui.allocate_exact_size(vec2(16.0, 16.0), Sense::hover());
            let (status_text, status_color) = match &state.explorer_menu_status {
                ExplorerMenuStatus::InstalledCurrentExe => ("Aktif", STATUS_EMERALD),
                ExplorerMenuStatus::InstalledDifferentExe(_) => ("Path Berubah", STATUS_AMBER),
                ExplorerMenuStatus::NotInstalled => ("Belum Terpasang", TEXT_MUTED),
            };
            paint_icon(ui.painter(), ic, IconKind::Sparkles, status_color);

            ui.vertical(|ui| {
                ui.spacing_mut().item_spacing.y = 1.0;
                ui.horizontal(|ui| {
                    ui.label(
                        egui::RichText::new("Integrasi Klik Kanan Windows Explorer")
                            .font(bold_font(12.5))
                            .color(TEXT_PRIMARY),
                    );
                    pill(ui, status_text, status_color);
                });
                let desc = match &state.explorer_menu_status {
                    ExplorerMenuStatus::InstalledDifferentExe(old) => format!(
                        "Terdaftar di lokasi lain ({old}). Klik 'Perbarui Path' agar menunjuk ke .exe ini."
                    ),
                    _ => "Submenu RapiDisk: Salin/Pindah Cepat & Tempel Cepat (Ctrl+C/X -> Shift+Klik Kanan di Win 11).".to_owned(),
                };
                ui.label(egui::RichText::new(desc).size(11.0).color(TEXT_SECONDARY));
            });

            ui.with_layout(egui::Layout::right_to_left(Align::Center), |ui| {
                ui.spacing_mut().item_spacing.x = 6.0;
                match &state.explorer_menu_status {
                    ExplorerMenuStatus::InstalledCurrentExe => {
                        let rm_btn = egui::Button::new(
                            egui::RichText::new("Hapus dari Explorer")
                                .font(bold_font(11.5))
                                .color(STATUS_ROSE),
                        )
                        .fill(with_alpha(STATUS_ROSE, 20))
                        .stroke(Stroke::new(1.0_f32, with_alpha(STATUS_ROSE, 90)))
                        .corner_radius(CornerRadius::same(7))
                        .min_size(vec2(138.0, 28.0));
                        let r = ui.add(rm_btn);
                        if r.hovered() {
                            ui.ctx().set_cursor_icon(egui::CursorIcon::PointingHand);
                        }
                        if r.clicked() {
                            action = FastCopyAction::UninstallExplorerMenu;
                        }
                    }
                    ExplorerMenuStatus::InstalledDifferentExe(_) => {
                        let rm_btn = egui::Button::new(
                            egui::RichText::new("Hapus")
                                .size(11.5)
                                .color(STATUS_ROSE),
                        )
                        .fill(with_alpha(STATUS_ROSE, 18))
                        .stroke(Stroke::new(1.0_f32, with_alpha(STATUS_ROSE, 80)))
                        .corner_radius(CornerRadius::same(7))
                        .min_size(vec2(62.0, 28.0));
                        if ui.add(rm_btn).clicked() {
                            action = FastCopyAction::UninstallExplorerMenu;
                        }
                        let upd_btn = egui::Button::new(
                            egui::RichText::new("Perbarui Path")
                                .font(bold_font(11.5))
                                .color(BG_CANVAS),
                        )
                        .fill(STATUS_AMBER)
                        .stroke(Stroke::NONE)
                        .corner_radius(CornerRadius::same(7))
                        .min_size(vec2(104.0, 28.0));
                        let r = ui.add(upd_btn);
                        if r.hovered() {
                            ui.ctx().set_cursor_icon(egui::CursorIcon::PointingHand);
                        }
                        if r.clicked() {
                            action = FastCopyAction::InstallExplorerMenu;
                        }
                    }
                    ExplorerMenuStatus::NotInstalled => {
                        let add_btn = egui::Button::new(
                            egui::RichText::new("Pasang ke Explorer")
                                .font(bold_font(11.5))
                                .color(BG_CANVAS),
                        )
                        .fill(STATUS_EMERALD)
                        .stroke(Stroke::NONE)
                        .corner_radius(CornerRadius::same(7))
                        .min_size(vec2(138.0, 28.0));
                        let r = ui
                            .add(add_btn)
                            .on_hover_text("Pasang submenu RapiDisk ke HKCU tanpa perlu Admin");
                        if r.hovered() {
                            ui.ctx().set_cursor_icon(egui::CursorIcon::PointingHand);
                        }
                        if r.clicked() {
                            action = FastCopyAction::InstallExplorerMenu;
                        }
                    }
                }
            });
        });
    });

    ui.add_space(12.0);

    // 1. Kartu Sumber (Drop Zone + Daftar File/Folder)
    card_frame().show(ui, |ui| {
        ui.set_width(ui.available_width());

        ui.horizontal(|ui| {
            let (ic, _) = ui.allocate_exact_size(vec2(18.0, 18.0), Sense::hover());
            paint_icon(ui.painter(), ic, IconKind::FastCopy, ACCENT_CYAN);
            ui.vertical(|ui| {
                ui.spacing_mut().item_spacing.y = 1.0;
                ui.horizontal(|ui| {
                    ui.label(
                        egui::RichText::new("1. File & Folder Sumber")
                            .font(bold_font(15.0))
                            .color(TEXT_PRIMARY),
                    );
                    if !state.sources.is_empty() {
                        pill(
                            ui,
                            &format!("{} item", format_count(state.sources.len() as u64)),
                            ACCENT_CYAN,
                        );
                    }
                });
                ui.label(
                    egui::RichText::new(
                        "Seret & lepas (Drag & Drop) file/folder dari Windows Explorer ke jendela ini, atau pilih lewat tombol di kanan.",
                    )
                    .size(11.5)
                    .color(TEXT_SECONDARY),
                );
            });

            ui.with_layout(egui::Layout::right_to_left(Align::Center), |ui| {
                ui.spacing_mut().item_spacing.x = 6.0;

                if !state.sources.is_empty() {
                    let clr = egui::Button::new(
                        egui::RichText::new("Bersihkan")
                            .size(11.5)
                            .color(if running { TEXT_MUTED } else { STATUS_ROSE }),
                    )
                    .fill(if running {
                        BG_INSET
                    } else {
                        with_alpha(STATUS_ROSE, 18)
                    })
                    .stroke(Stroke::new(
                        1.0_f32,
                        if running {
                            BORDER_SUBTLE
                        } else {
                            with_alpha(STATUS_ROSE, 80)
                        },
                    ))
                    .corner_radius(CornerRadius::same(7))
                    .min_size(vec2(74.0, 28.0));
                    if ui.add_enabled(!running, clr).clicked() {
                        state.sources.clear();
                    }
                }

                let add_dir = egui::Button::new(
                    egui::RichText::new("+ Tambah Folder")
                        .font(bold_font(11.5))
                        .color(if running { TEXT_MUTED } else { TEXT_PRIMARY }),
                )
                .fill(BG_INSET)
                .stroke(Stroke::new(1.0_f32, BORDER_SUBTLE))
                .corner_radius(CornerRadius::same(7))
                .min_size(vec2(114.0, 28.0));
                let dir_resp = ui.add_enabled(!running, add_dir);
                if !running && dir_resp.hovered() {
                    ui.ctx().set_cursor_icon(egui::CursorIcon::PointingHand);
                }
                if dir_resp.clicked() {
                    action = FastCopyAction::BrowseAddFolder;
                }

                let add_files = egui::Button::new(
                    egui::RichText::new("+ Tambah File")
                        .font(bold_font(11.5))
                        .color(if running { TEXT_MUTED } else { BG_CANVAS }),
                )
                .fill(if running { BG_INSET } else { ACCENT_CYAN })
                .stroke(Stroke::NONE)
                .corner_radius(CornerRadius::same(7))
                .min_size(vec2(106.0, 28.0));
                let file_resp = ui.add_enabled(!running, add_files);
                if !running && file_resp.hovered() {
                    ui.ctx().set_cursor_icon(egui::CursorIcon::PointingHand);
                }
                if file_resp.clicked() {
                    action = FastCopyAction::BrowseAddFiles;
                }
            });
        });

        ui.add_space(10.0);

        if state.sources.is_empty() {
            // Drop Zone kosong bergaya modern
            let border_col = if is_dragging_files {
                ACCENT_CYAN
            } else {
                BORDER_SUBTLE
            };
            let bg_col = if is_dragging_files {
                with_alpha(ACCENT_CYAN, 22)
            } else {
                BG_INSET
            };
            egui::Frame::new()
                .fill(bg_col)
                .stroke(Stroke::new(
                    if is_dragging_files { 1.6_f32 } else { 1.0_f32 },
                    border_col,
                ))
                .corner_radius(CornerRadius::same(10))
                .inner_margin(Margin::symmetric(16, 22))
                .show(ui, |ui| {
                    ui.set_width(ui.available_width());
                    ui.vertical_centered(|ui| {
                        let (ic_r, _) = ui.allocate_exact_size(vec2(32.0, 32.0), Sense::hover());
                        paint_icon(
                            ui.painter(),
                            ic_r,
                            IconKind::FastCopy,
                            if is_dragging_files {
                                ACCENT_CYAN
                            } else {
                                TEXT_MUTED
                            },
                        );
                        ui.add_space(6.0);
                        ui.label(
                            egui::RichText::new(if is_dragging_files {
                                "Lepaskan file atau folder di sini untuk ditambahkan ke antrean!"
                            } else {
                                "Belum ada sumber — Drag & Drop file/folder ke sini, klik '+ Tambah File/Folder', atau kirim dari Analisis Disk."
                            })
                            .font(bold_font(12.0))
                            .color(if is_dragging_files {
                                ACCENT_CYAN
                            } else {
                                TEXT_SECONDARY
                            }),
                        );
                    });
                });
        } else {
            let mut remove_idx: Option<usize> = None;
            egui::Frame::new()
                .fill(if is_dragging_files {
                    with_alpha(ACCENT_CYAN, 14)
                } else {
                    BG_INSET
                })
                .stroke(Stroke::new(
                    1.0_f32,
                    if is_dragging_files {
                        ACCENT_CYAN
                    } else {
                        BORDER_SUBTLE
                    },
                ))
                .corner_radius(CornerRadius::same(9))
                .inner_margin(Margin::symmetric(10, 8))
                .show(ui, |ui| {
                    ui.set_width(ui.available_width());
                    egui::ScrollArea::vertical()
                        .id_salt("fast_copy_sources_scroll")
                        .max_height(170.0)
                        .auto_shrink([false, true])
                        .show(ui, |ui| {
                            let mut scrolled_focus = false;
                            for (idx, item) in state.sources.iter().enumerate() {
                                if idx > 0 {
                                    ui.add_space(4.0);
                                }
                                let is_focused = state.focused_source_row == Some(idx);
                                let row_resp = egui::Frame::new()
                                    .fill(if is_focused {
                                        with_alpha(ACCENT_CYAN, 22)
                                    } else {
                                        Color32::TRANSPARENT
                                    })
                                    .stroke(if is_focused {
                                        Stroke::new(1.0_f32, ACCENT_CYAN)
                                    } else {
                                        Stroke::NONE
                                    })
                                    .corner_radius(CornerRadius::same(6))
                                    .inner_margin(Margin::symmetric(6, 4))
                                    .show(ui, |ui| {
                                        ui.set_width(ui.available_width());
                                        ui.horizontal(|ui| {
                                            let (ic, _) = ui.allocate_exact_size(
                                                vec2(14.0, 14.0),
                                                Sense::hover(),
                                            );
                                            paint_icon(
                                                ui.painter(),
                                                ic,
                                                if item.is_dir {
                                                    IconKind::FolderOpen
                                                } else {
                                                    IconKind::FastCopy
                                                },
                                                if item.is_dir {
                                                    ACCENT_CYAN
                                                } else {
                                                    STATUS_EMERALD
                                                },
                                            );

                                            let left_w =
                                                (ui.available_width() - 125.0).max(150.0);
                                            ui.vertical(|ui| {
                                                ui.set_max_width(left_w);
                                                ui.spacing_mut().item_spacing.y = 0.0;
                                                ui.label(
                                                    egui::RichText::new(&item.name)
                                                        .font(bold_font(12.0))
                                                        .color(if is_focused {
                                                            ACCENT_CYAN
                                                        } else {
                                                            TEXT_PRIMARY
                                                        }),
                                                );
                                                ui.label(
                                                    egui::RichText::new(
                                                        item.path.display().to_string(),
                                                    )
                                                    .font(mono_font(10.0))
                                                    .color(TEXT_MUTED),
                                                );
                                            });

                                            ui.with_layout(
                                                egui::Layout::right_to_left(Align::Center),
                                                |ui| {
                                                    ui.spacing_mut().item_spacing.x = 6.0;
                                                    let rm = egui::Button::new(
                                                        egui::RichText::new("×")
                                                            .font(bold_font(12.0))
                                                            .color(TEXT_SECONDARY),
                                                    )
                                                    .fill(BG_CARD)
                                                    .stroke(Stroke::new(1.0_f32, BORDER_SUBTLE))
                                                    .corner_radius(CornerRadius::same(5))
                                                    .min_size(vec2(22.0, 22.0));
                                                    if ui.add_enabled(!running, rm).clicked() {
                                                        remove_idx = Some(idx);
                                                    }
                                                    let sz_lbl = match item.file_size {
                                                        Some(sz) => format_bytes(sz),
                                                        None => "Folder".to_owned(),
                                                    };
                                                    ui.add(
                                                        egui::Label::new(
                                                            egui::RichText::new(sz_lbl)
                                                                .font(mono_font(11.0))
                                                                .color(TEXT_SECONDARY),
                                                        )
                                                        .wrap_mode(egui::TextWrapMode::Extend),
                                                    );
                                                },
                                            );
                                        });
                                    })
                                    .response;

                                if is_focused && state.scroll_to_focused {
                                    row_resp.scroll_to_me(Some(Align::Center));
                                    scrolled_focus = true;
                                }
                            }
                            if scrolled_focus {
                                state.scroll_to_focused = false;
                            }
                        });
                });
            if let Some(idx) = remove_idx {
                state.sources.remove(idx);
                state.clamp_focus();
            }
        }
    });

    ui.add_space(12.0);

    // 2. Kartu Tujuan & Pengaturan Mesin Transfer
    let dest_path = PathBuf::from(state.dest_input.trim());
    let all_same_volume = !state.sources.is_empty()
        && !state.dest_input.trim().is_empty()
        && state
            .sources
            .iter()
            .all(|s| is_same_volume(&s.path, &dest_path));
    let instant_move_ready =
        state.operation == CopyOperation::Move && all_same_volume && !state.verify_checksum;

    card_frame().show(ui, |ui| {
        ui.set_width(ui.available_width());

        ui.horizontal(|ui| {
            ui.label(
                egui::RichText::new("2. Folder Tujuan & Optimasi")
                    .font(bold_font(15.0))
                    .color(TEXT_PRIMARY),
            );
            if instant_move_ready {
                pill(ui, "Instant Move (< 5 ms)", STATUS_EMERALD);
            } else if !state.sources.is_empty() && !state.dest_input.trim().is_empty() {
                let badge_lbl = if all_same_volume {
                    "Satu Drive (Adaptif 8 MB)"
                } else {
                    "Lintas Drive (Pipeline 8 MB + Paralel)"
                };
                pill(ui, badge_lbl, ACCENT_CYAN);
            }
        });

        ui.add_space(8.0);

        // Drive pills cepat (dengan sisa ruang)
        if !drives.is_empty() {
            ui.horizontal_wrapped(|ui| {
                ui.spacing_mut().item_spacing.x = 6.0;
                ui.label(
                    egui::RichText::new("Drive Tujuan:")
                        .size(11.5)
                        .color(TEXT_SECONDARY),
                );
                for drv in drives {
                    let drv_str = drv.root_path.display().to_string();
                    let active = !state.dest_input.trim().is_empty()
                        && is_same_volume(Path::new(state.dest_input.trim()), &drv.root_path);
                    let lbl = format!(
                        "{} {} ({} bebas)",
                        drv.letter,
                        drv.label,
                        format_bytes(drv.free_bytes)
                    );
                    if option_pill(ui, &lbl, active, ACCENT_CYAN, !running) {
                        state.dest_input = drv_str;
                    }
                }
            });
            ui.add_space(8.0);
        }

        // Input Path Tujuan + Pilih Tujuan...
        ui.horizontal(|ui| {
            let input_w = (ui.available_width() - 122.0).max(160.0);
            ui.add_enabled(
                !running,
                egui::TextEdit::singleline(&mut state.dest_input)
                    .font(mono_font(12.0))
                    .desired_width(input_w)
                    .hint_text(r"Masukkan atau pilih folder tujuan, mis. D:\Backup"),
            );
            let browse_btn = egui::Button::new(
                egui::RichText::new("Pilih Tujuan...")
                    .font(bold_font(11.5))
                    .color(if running { TEXT_MUTED } else { TEXT_PRIMARY }),
            )
            .fill(BG_INSET)
            .stroke(Stroke::new(1.0_f32, BORDER_SUBTLE))
            .corner_radius(CornerRadius::same(8))
            .min_size(vec2(110.0, 30.0));
            let resp = ui.add_enabled(!running, browse_btn);
            if !running && resp.hovered() {
                ui.ctx().set_cursor_icon(egui::CursorIcon::PointingHand);
            }
            if resp.clicked() {
                action = FastCopyAction::BrowseDestFolder;
            }
        });

        ui.add_space(12.0);

        // Baris Opsi: Mode Operasi, Kebijakan Konflik, Thread, Checksum
        inset_frame().show(ui, |ui| {
            ui.set_width(ui.available_width());

            ui.horizontal_wrapped(|ui| {
                ui.spacing_mut().item_spacing.x = 6.0;
                ui.label(
                    egui::RichText::new("Mode:")
                        .font(bold_font(11.5))
                        .color(TEXT_SECONDARY),
                );
                if option_pill(
                    ui,
                    "Salin (Copy)",
                    state.operation == CopyOperation::Copy,
                    ACCENT_CYAN,
                    !running,
                ) {
                    state.operation = CopyOperation::Copy;
                }
                if option_pill(
                    ui,
                    "Pindah (Move)",
                    state.operation == CopyOperation::Move,
                    STATUS_AMBER,
                    !running,
                ) {
                    state.operation = CopyOperation::Move;
                }

                ui.add_space(12.0);
                ui.label(
                    egui::RichText::new("Konflik:")
                        .font(bold_font(11.5))
                        .color(TEXT_SECONDARY),
                );
                for &pol in &ConflictPolicy::ALL {
                    let active = state.conflict_policy == pol;
                    let btn = egui::Button::new(
                        egui::RichText::new(pol.label())
                            .font(bold_font(11.0))
                            .color(if active { STATUS_EMERALD } else { TEXT_SECONDARY }),
                    )
                    .fill(if active {
                        with_alpha(STATUS_EMERALD, 22)
                    } else {
                        BG_CARD
                    })
                    .stroke(Stroke::new(
                        1.0_f32,
                        if active {
                            with_alpha(STATUS_EMERALD, 110)
                        } else {
                            BORDER_SUBTLE
                        },
                    ))
                    .corner_radius(CornerRadius::same(7))
                    .min_size(vec2(0.0, 25.0));
                    let r = ui
                        .add_enabled(!running, btn)
                        .on_hover_text(pol.description());
                    if !running && r.hovered() {
                        ui.ctx().set_cursor_icon(egui::CursorIcon::PointingHand);
                    }
                    if r.clicked() {
                        state.conflict_policy = pol;
                    }
                }
            });

            ui.add_space(8.0);

            ui.horizontal_wrapped(|ui| {
                ui.spacing_mut().item_spacing.x = 6.0;
                ui.label(
                    egui::RichText::new("Worker Paralel:")
                        .font(bold_font(11.5))
                        .color(TEXT_SECONDARY),
                );
                for &tm in &ThreadMode::CHOICES {
                    if option_pill(ui, tm.label(), state.thread_mode == tm, ACCENT_CYAN, !running) {
                        state.thread_mode = tm;
                    }
                }

                ui.add_space(12.0);
                let verify_on = state.verify_checksum;
                let cb = ui.add_enabled(
                    !running,
                    egui::Checkbox::new(
                        &mut state.verify_checksum,
                        egui::RichText::new("Verifikasi Integritas (Checksum)")
                            .size(11.5)
                            .color(if verify_on {
                                STATUS_EMERALD
                            } else {
                                TEXT_SECONDARY
                            }),
                    ),
                );
                cb.on_hover_text(
                    "Membaca ulang file tujuan untuk memastikan bit 100% identik (lebih lambat, cocok untuk backup penting).",
                );
            });
        });

        ui.add_space(12.0);

        // Baris Tombol Mulai / Kontrol Transfer
        ui.horizontal(|ui| {
            let can_start =
                !running && !state.sources.is_empty() && !state.dest_input.trim().is_empty();
            let start_label = match state.operation {
                CopyOperation::Copy => "Mulai Salin Cepat",
                CopyOperation::Move => {
                    if instant_move_ready {
                        "Mulai Pindah Instan"
                    } else {
                        "Mulai Pindah Cepat"
                    }
                }
            };
            let accent = if state.operation == CopyOperation::Move {
                STATUS_AMBER
            } else {
                ACCENT_CYAN
            };
            let start_btn = egui::Button::new(
                egui::RichText::new(start_label)
                    .font(bold_font(13.0))
                    .color(if can_start { BG_CANVAS } else { TEXT_MUTED }),
            )
            .fill(if can_start { accent } else { BG_INSET })
            .stroke(Stroke::NONE)
            .corner_radius(CornerRadius::same(8))
            .min_size(vec2(170.0, 36.0));
            let s_resp = ui.add_enabled(can_start, start_btn);
            if can_start && s_resp.hovered() {
                ui.ctx().set_cursor_icon(egui::CursorIcon::PointingHand);
            }
            if s_resp.clicked() {
                action = FastCopyAction::StartTransfer;
            }

            if running {
                if let Some(prog) = &state.active_progress {
                    let paused = prog.is_paused();
                    let pause_btn = egui::Button::new(
                        egui::RichText::new(if paused { "Lanjutkan" } else { "Jeda" })
                            .font(bold_font(12.5))
                            .color(if paused { BG_CANVAS } else { STATUS_AMBER }),
                    )
                    .fill(if paused {
                        STATUS_EMERALD
                    } else {
                        with_alpha(STATUS_AMBER, 24)
                    })
                    .stroke(Stroke::new(
                        1.0_f32,
                        if paused {
                            STATUS_EMERALD
                        } else {
                            with_alpha(STATUS_AMBER, 110)
                        },
                    ))
                    .corner_radius(CornerRadius::same(8))
                    .min_size(vec2(104.0, 36.0));
                    let p_resp = ui.add(pause_btn);
                    if p_resp.hovered() {
                        ui.ctx().set_cursor_icon(egui::CursorIcon::PointingHand);
                    }
                    if p_resp.clicked() {
                        action = FastCopyAction::TogglePause;
                    }

                    let cancel_btn = egui::Button::new(
                        egui::RichText::new("Batal")
                            .font(bold_font(12.5))
                            .color(TEXT_PRIMARY),
                    )
                    .fill(STATUS_ROSE)
                    .stroke(Stroke::NONE)
                    .corner_radius(CornerRadius::same(8))
                    .min_size(vec2(88.0, 36.0));
                    let c_resp = ui.add(cancel_btn);
                    if c_resp.hovered() {
                        ui.ctx().set_cursor_icon(egui::CursorIcon::PointingHand);
                    }
                    if c_resp.clicked() {
                        action = FastCopyAction::CancelTransfer;
                    }
                }
            }

            ui.with_layout(egui::Layout::right_to_left(Align::Center), |ui| {
                ui.label(
                    egui::RichText::new(state.conflict_policy.description())
                        .size(11.0)
                        .color(TEXT_MUTED),
                );
            });
        });
    });

    // 3. Kartu Progres Live & Grafik Kecepatan (tampil saat berjalan)
    if running {
        if let Some(prog) = state.active_progress.clone() {
            let snap = prog.snapshot();
            state.sample_speed(snap.bytes_done, snap.is_paused);
            ui.ctx()
                .request_repaint_after(std::time::Duration::from_millis(80));

            ui.add_space(12.0);
            card_frame().show(ui, |ui| {
                ui.set_width(ui.available_width());

                let ratio = if snap.total_bytes > 0 {
                    (snap.bytes_done as f64 / snap.total_bytes as f64).clamp(0.0, 1.0) as f32
                } else if snap.total_files > 0 {
                    (snap.files_done as f64 / snap.total_files as f64).clamp(0.0, 1.0) as f32
                } else {
                    0.0
                };
                let pct = ratio * 100.0;

                // Header status + persentase
                ui.horizontal(|ui| {
                    if !snap.is_paused {
                        ui.spinner();
                    }
                    let phase_text = if snap.is_paused {
                        "Dijeda — klik 'Lanjutkan' untuk meneruskan transfer"
                    } else {
                        snap.phase.label()
                    };
                    ui.label(
                        egui::RichText::new(phase_text)
                            .font(bold_font(13.5))
                            .color(if snap.is_paused {
                                STATUS_AMBER
                            } else {
                                ACCENT_CYAN
                            }),
                    );
                    ui.with_layout(egui::Layout::right_to_left(Align::Center), |ui| {
                        ui.label(
                            egui::RichText::new(format!("{pct:.1}%"))
                                .font(mono_font(15.0))
                                .color(TEXT_PRIMARY),
                        );
                    });
                });

                ui.add_space(8.0);

                // Progress bar utama
                let bar_w = ui.available_width();
                let (bar_rect, _) = ui.allocate_exact_size(vec2(bar_w, 10.0), Sense::hover());
                ui.painter()
                    .rect_filled(bar_rect, CornerRadius::same(5), BG_INSET);
                let fill_w = (bar_rect.width() * ratio).max(if ratio > 0.0 { 4.0 } else { 0.0 });
                let fill_rect =
                    egui::Rect::from_min_size(bar_rect.min, vec2(fill_w, bar_rect.height()));
                ui.painter().rect_filled(
                    fill_rect,
                    CornerRadius::same(5),
                    if snap.is_paused {
                        STATUS_AMBER
                    } else {
                        ACCENT_CYAN
                    },
                );

                ui.add_space(10.0);

                // 4 Metrik Telemetri Live
                let elapsed_secs = state
                    .started_at
                    .map(|t| t.elapsed().as_secs_f64().max(0.1))
                    .unwrap_or(0.1);
                let avg_mbps = (snap.bytes_done as f64 / (1024.0 * 1024.0)) / elapsed_secs;
                let eta_str = estimate_eta_secs(
                    snap.bytes_done,
                    snap.total_bytes,
                    state.current_speed_mbps * 1024.0 * 1024.0,
                )
                .map(format_duration_secs)
                .unwrap_or_else(|| "—".to_owned());

                ui.columns(4, |cols| {
                    metric_box(
                        &mut cols[0],
                        "Kecepatan Live",
                        &format!("{:.1} MB/s", state.current_speed_mbps).replace('.', ","),
                        &format!("Puncak {:.1} MB/s", state.peak_speed_mbps).replace('.', ","),
                        ACCENT_CYAN,
                    );
                    metric_box(
                        &mut cols[1],
                        "Data Disalin",
                        &format_bytes(snap.bytes_done),
                        &format!("dari {}", format_bytes(snap.total_bytes)),
                        TEXT_PRIMARY,
                    );
                    metric_box(
                        &mut cols[2],
                        "Berkas",
                        &format!(
                            "{} / {}",
                            format_count(snap.files_done + snap.files_skipped),
                            format_count(snap.total_files)
                        ),
                        &format!(
                            "{} skip • {} gagal",
                            format_count(snap.files_skipped),
                            format_count(snap.files_failed)
                        ),
                        STATUS_EMERALD,
                    );
                    metric_box(
                        &mut cols[3],
                        "Estimasi Sisa (ETA)",
                        &eta_str,
                        &format!("Rata-rata {:.1} MB/s", avg_mbps).replace('.', ","),
                        STATUS_AMBER,
                    );
                });

                ui.add_space(10.0);

                // Grafik Sparkline Kecepatan Live
                draw_speed_sparkline(ui, &state.speed_samples_mbps, state.peak_speed_mbps as f32);

                if !snap.current_file.is_empty() {
                    ui.add_space(6.0);
                    ui.horizontal(|ui| {
                        ui.label(egui::RichText::new("Aktif:").size(11.0).color(TEXT_MUTED));
                        ui.add(
                            egui::Label::new(
                                egui::RichText::new(&snap.current_file)
                                    .font(mono_font(11.0))
                                    .color(TEXT_SECONDARY),
                            )
                            .truncate(),
                        );
                    });
                }
            });
        }
    }

    // 4. Kartu Ringkasan Selesai & Daftar Error + Tombol Coba Ulang
    if !running {
        if let Some(report) = state.last_report.clone() {
            ui.add_space(12.0);
            let has_failures = !report.failures.is_empty();
            let accent = if report.was_cancelled {
                STATUS_AMBER
            } else if has_failures {
                STATUS_AMBER
            } else {
                STATUS_EMERALD
            };

            card_frame().show(ui, |ui| {
                ui.set_width(ui.available_width());
                ui.horizontal(|ui| {
                    let (ic, _) = ui.allocate_exact_size(vec2(18.0, 18.0), Sense::hover());
                    paint_icon(
                        ui.painter(),
                        ic,
                        if has_failures || report.was_cancelled {
                            IconKind::Warning
                        } else {
                            IconKind::CheckCircle
                        },
                        accent,
                    );
                    let heading = if report.was_cancelled {
                        format!("{} Dibatalkan", report.operation.label())
                    } else if has_failures {
                        format!(
                            "{} Selesai ({} file gagal/terkunci)",
                            report.operation.label(),
                            report.failures.len()
                        )
                    } else {
                        format!("{} Cepat Selesai!", report.operation.label())
                    };
                    ui.label(
                        egui::RichText::new(heading)
                            .font(bold_font(15.0))
                            .color(TEXT_PRIMARY),
                    );

                    ui.with_layout(egui::Layout::right_to_left(Align::Center), |ui| {
                        ui.spacing_mut().item_spacing.x = 6.0;
                        let open_btn = egui::Button::new(
                            egui::RichText::new("Buka Folder Tujuan")
                                .font(bold_font(11.5))
                                .color(TEXT_PRIMARY),
                        )
                        .fill(BG_INSET)
                        .stroke(Stroke::new(1.0_f32, BORDER_SUBTLE))
                        .corner_radius(CornerRadius::same(7))
                        .min_size(vec2(130.0, 28.0));
                        let o_resp = ui.add(open_btn);
                        if o_resp.hovered() {
                            ui.ctx().set_cursor_icon(egui::CursorIcon::PointingHand);
                        }
                        if o_resp.clicked() {
                            action = FastCopyAction::OpenDestFolder(report.dest_dir.clone());
                        }

                        if has_failures {
                            let retry_btn = egui::Button::new(
                                egui::RichText::new(format!(
                                    "Coba Ulang yang Gagal ({})",
                                    report.failures.len()
                                ))
                                .font(bold_font(11.5))
                                .color(BG_CANVAS),
                            )
                            .fill(STATUS_AMBER)
                            .stroke(Stroke::NONE)
                            .corner_radius(CornerRadius::same(7))
                            .min_size(vec2(160.0, 28.0));
                            let r_resp = ui.add(retry_btn);
                            if r_resp.hovered() {
                                ui.ctx().set_cursor_icon(egui::CursorIcon::PointingHand);
                            }
                            if r_resp.clicked() {
                                action = FastCopyAction::RetryFailed;
                            }
                        }
                    });
                });

                ui.add_space(10.0);

                ui.columns(4, |cols| {
                    metric_box(
                        &mut cols[0],
                        "Total Data",
                        &format_bytes(report.bytes_copied),
                        if report.instant_moved > 0 {
                            format!("+ {} Instant Move", report.instant_moved)
                        } else {
                            format!("{} file selesai", format_count(report.files_copied))
                        }
                        .as_str(),
                        STATUS_EMERALD,
                    );
                    metric_box(
                        &mut cols[1],
                        "Kecepatan Rata-rata",
                        &format!("{:.1} MB/s", report.avg_mb_per_sec).replace('.', ","),
                        &format!("Durasi {:.2} dtk", report.elapsed_secs).replace('.', ","),
                        ACCENT_CYAN,
                    );
                    metric_box(
                        &mut cols[2],
                        "Dilewati / Verifikasi",
                        &format!("{} skip", format_count(report.files_skipped)),
                        &format!("{} terverifikasi", format_count(report.files_verified)),
                        TEXT_PRIMARY,
                    );
                    metric_box(
                        &mut cols[3],
                        "Gagal / Terkunci",
                        &format_count(report.failures.len() as u64),
                        if has_failures {
                            "Klik 'Coba Ulang' di atas"
                        } else {
                            "Tanpa kendala"
                        },
                        if has_failures {
                            STATUS_ROSE
                        } else {
                            TEXT_SECONDARY
                        },
                    );
                });

                if !state.speed_samples_mbps.is_empty() {
                    ui.add_space(8.0);
                    draw_speed_sparkline(
                        ui,
                        &state.speed_samples_mbps,
                        state.peak_speed_mbps as f32,
                    );
                }

                if has_failures {
                    ui.add_space(10.0);
                    ui.label(
                        egui::RichText::new("Daftar Berkas Gagal / Terkunci (Dilewati Otomatis):")
                            .font(bold_font(12.0))
                            .color(STATUS_ROSE),
                    );
                    ui.add_space(4.0);
                    inset_frame().show(ui, |ui| {
                        ui.set_width(ui.available_width());
                        egui::ScrollArea::vertical()
                            .id_salt("fast_copy_failures_scroll")
                            .max_height(140.0)
                            .show(ui, |ui| {
                                for fail in &report.failures {
                                    ui.add(
                                        egui::Label::new(
                                            egui::RichText::new(
                                                fail.source_path.display().to_string(),
                                            )
                                            .font(mono_font(10.5))
                                            .color(TEXT_PRIMARY),
                                        )
                                        .sense(Sense::hover()),
                                    )
                                    .on_hover_text(format!(
                                        "Tujuan: {}",
                                        fail.dest_path.display()
                                    ));
                                    ui.label(
                                        egui::RichText::new(format!("  ↳ {}", fail.reason))
                                            .size(10.5)
                                            .color(STATUS_AMBER),
                                    );
                                    ui.add_space(3.0);
                                }
                            });
                    });
                }
            });
        }
    }

    action
}

fn draw_speed_sparkline(ui: &mut egui::Ui, samples: &VecDeque<f32>, peak_mbps: f32) {
    let w = ui.available_width();
    let h = 64.0;
    let (rect, _) = ui.allocate_exact_size(vec2(w, h), Sense::hover());
    let painter = ui.painter();

    painter.rect_filled(rect, CornerRadius::same(8), BG_INSET);
    painter.rect_stroke(
        rect,
        CornerRadius::same(8),
        Stroke::new(1.0_f32, BORDER_SUBTLE),
        StrokeKind::Inside,
    );

    // Garis grid horizontal tipis
    for frac in [0.33_f32, 0.66_f32] {
        let y = rect.top() + rect.height() * frac;
        painter.line_segment(
            [pos2(rect.left() + 6.0, y), pos2(rect.right() - 6.0, y)],
            Stroke::new(1.0_f32, with_alpha(BORDER_SUBTLE, 90)),
        );
    }

    let max_val = peak_mbps.max(10.0);
    if samples.len() >= 2 {
        let inner = rect.shrink2(vec2(8.0, 8.0));
        let count = samples.len();
        let mut pts = Vec::with_capacity(count);
        for (i, &val) in samples.iter().enumerate() {
            let x = inner.left() + (i as f32 / (count - 1) as f32) * inner.width();
            let norm = (val / max_val).clamp(0.0, 1.0);
            let y = inner.bottom() - norm * inner.height();
            pts.push(pos2(x, y));
        }

        // Isi area lembut di bawah kurva
        for pair in pts.windows(2) {
            let quad = vec![
                pair[0],
                pair[1],
                pos2(pair[1].x, inner.bottom()),
                pos2(pair[0].x, inner.bottom()),
            ];
            painter.add(egui::Shape::convex_polygon(
                quad,
                with_alpha(ACCENT_CYAN, 28),
                Stroke::NONE,
            ));
        }
        painter.add(egui::Shape::line(pts, Stroke::new(2.0_f32, ACCENT_CYAN)));
    } else {
        painter.text(
            rect.center(),
            Align2::CENTER_CENTER,
            "Menunggu sampel kecepatan throughput...",
            egui::FontId::proportional(11.0),
            TEXT_MUTED,
        );
    }

    // Label skala puncak di pojok kanan atas
    let peak_lbl = format!("Max {:.0} MB/s", max_val);
    painter.text(
        pos2(rect.right() - 8.0, rect.top() + 8.0),
        Align2::RIGHT_TOP,
        peak_lbl,
        mono_font(9.5),
        TEXT_MUTED,
    );
}

fn metric_box(ui: &mut egui::Ui, title: &str, value: &str, sub: &str, color: Color32) {
    inset_frame().show(ui, |ui| {
        ui.set_width(ui.available_width());
        ui.label(egui::RichText::new(title).size(10.5).color(TEXT_MUTED));
        ui.label(egui::RichText::new(value).font(mono_font(15.0)).color(color));
        ui.label(egui::RichText::new(sub).size(10.5).color(TEXT_SECONDARY));
    });
}

fn option_pill(
    ui: &mut egui::Ui,
    label: &str,
    active: bool,
    accent: Color32,
    enabled: bool,
) -> bool {
    let btn = egui::Button::new(
        egui::RichText::new(label)
            .font(bold_font(11.0))
            .color(if active { accent } else { TEXT_SECONDARY }),
    )
    .fill(if active {
        with_alpha(accent, 22)
    } else {
        BG_CARD
    })
    .stroke(Stroke::new(
        1.0_f32,
        if active {
            with_alpha(accent, 110)
        } else {
            BORDER_SUBTLE
        },
    ))
    .corner_radius(CornerRadius::same(7))
    .min_size(vec2(0.0, 25.0));
    let resp = ui.add_enabled(enabled, btn);
    if enabled && resp.hovered() {
        ui.ctx().set_cursor_icon(egui::CursorIcon::PointingHand);
    }
    resp.clicked()
}

fn pill(ui: &mut egui::Ui, text: &str, color: Color32) {
    egui::Frame::new()
        .fill(with_alpha(color, 24))
        .stroke(Stroke::new(1.0_f32, with_alpha(color, 85)))
        .corner_radius(CornerRadius::same(10))
        .inner_margin(Margin::symmetric(8, 2))
        .show(ui, |ui| {
            ui.label(egui::RichText::new(text).font(bold_font(10.0)).color(color));
        });
}
