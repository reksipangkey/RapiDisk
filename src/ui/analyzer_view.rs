use crate::core::drives::DriveInfo;
use crate::core::format::{format_bytes, format_count};
use crate::core::preview::{classify_extension, PreviewCategory};
use crate::core::safety::{check_delete_safety, normalize_windows_path, SafetyDecision};
use crate::core::scanner::{DiskNode, LargeFileEntry, ScanProgress, ScanResult};
use crate::ui::icons::{paint_icon, IconKind};
use crate::ui::theme::{
    bold_font, card_frame, inset_frame, mono_font, with_alpha, ACCENT_CYAN, BG_CANVAS, BG_CARD,
    BG_INSET, BORDER_SUBTLE, STATUS_AMBER, STATUS_EMERALD, STATUS_ROSE, TEXT_MUTED, TEXT_PRIMARY,
    TEXT_SECONDARY,
};
use crate::ui::treemap::{show_squarified_treemap, TreemapAnimState, TreemapClick};
use eframe::egui::{
    self, vec2, Align, Color32, CornerRadius, Margin, Sense, Stroke, StrokeKind,
};
use std::collections::{HashMap, HashSet};
use std::path::{Path, PathBuf};

const MAX_RANKED_ROWS: usize = 100;
const MAX_CACHED_DRIVES: usize = 6;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum AnalyzerSubView {
    RankedChildren,
    LargeFiles,
}

#[derive(Debug, Clone)]
pub struct PendingAnalyzerDelete {
    pub name: String,
    pub path: PathBuf,
    pub size_on_disk: u64,
    pub is_dir: bool,
}

pub enum AnalyzerAction {
    None,
    StartFullScan(PathBuf),
    RescanSubtree(PathBuf),
    SelectDrivePill(PathBuf),
    CancelScan,
    BrowsePath,
    OpenFolder(PathBuf),
    SelectInExplorer(PathBuf),
    SelectPreviewFile(PathBuf),
    RequestDelete(PendingAnalyzerDelete),
    RequestDeleteBatch(Vec<PendingAnalyzerDelete>),
}

#[derive(Clone)]
pub struct CachedDriveScan {
    pub result: ScanResult,
    pub nav_indices: Vec<usize>,
}

pub struct AnalyzerState {
    pub path_input: String,
    pub is_scanning: bool,
    pub is_deleting: bool,
    pub scanning_label: Option<String>,
    pub active_progress: Option<ScanProgress>,
    pub result: Option<ScanResult>,
    /// Rantai indeks anak dari root menuju folder drill-down saat ini.
    pub nav_indices: Vec<usize>,
    /// Cache hasil scan per root drive/folder selama sesi aktif (maks 6 entri).
    pub scan_cache: HashMap<String, CachedDriveScan>,
    pub sub_view: AnalyzerSubView,
    pub anim: TreemapAnimState,
    /// Path ternormalisasi item yang sedang dicentang pada Ranked Bars / File Terbesar.
    pub selected_paths: HashSet<String>,
    /// Indeks baris terakhir yang diklik checkbox-nya (untuk seleksi rentang Shift+Klik).
    pub last_selected_row: Option<usize>,
    pub pending_delete: Option<Vec<PendingAnalyzerDelete>>,
}

impl Default for AnalyzerState {
    fn default() -> Self {
        Self {
            path_input: r"C:\".to_owned(),
            is_scanning: false,
            is_deleting: false,
            scanning_label: None,
            active_progress: None,
            result: None,
            nav_indices: Vec::new(),
            scan_cache: HashMap::new(),
            sub_view: AnalyzerSubView::RankedChildren,
            anim: TreemapAnimState::new(),
            selected_paths: HashSet::new(),
            last_selected_row: None,
            pending_delete: None,
        }
    }
}

impl AnalyzerState {
    /// Menghapus seluruh pilihan aktif (dipanggil saat berpindah folder, drive, atau sub-tab).
    pub fn clear_selection(&mut self) {
        self.selected_paths.clear();
        self.last_selected_row = None;
    }

    pub fn is_busy(&self) -> bool {
        self.is_scanning || self.is_deleting
    }
    /// Daftar berurutan path file yang dapat dinavigasi (← / →) sesuai sub-tampilan aktif.
    pub fn current_previewable_files(&self) -> Vec<PathBuf> {
        let Some(res) = &self.result else {
            return Vec::new();
        };
        match self.sub_view {
            AnalyzerSubView::RankedChildren => {
                let node = res.root.resolve_path_indices(&self.nav_indices);
                node.children
                    .iter()
                    .take(MAX_RANKED_ROWS)
                    .filter(|c| !c.is_dir)
                    .map(|c| c.path.clone())
                    .collect()
            }
            AnalyzerSubView::LargeFiles => res.large_files.iter().map(|f| f.path.clone()).collect(),
        }
    }

    pub fn has_cached_drive(&self, root_path: &Path) -> bool {
        let key = normalize_windows_path(root_path);
        self.scan_cache.contains_key(&key)
    }

    /// Menyimpan hasil scan aktif ke cache memori (maksimal `MAX_CACHED_DRIVES` entri).
    pub fn store_current_in_cache(&mut self) {
        let Some(res) = self.result.clone() else {
            return;
        };
        let key = normalize_windows_path(&res.root.path);
        if key.is_empty() {
            return;
        }
        if !self.scan_cache.contains_key(&key) && self.scan_cache.len() >= MAX_CACHED_DRIVES {
            // Hapus entri cache paling lama
            if let Some(oldest_key) = self
                .scan_cache
                .iter()
                .min_by_key(|(_, v)| v.result.scanned_at)
                .map(|(k, _)| k.clone())
            {
                self.scan_cache.remove(&oldest_key);
            }
        }
        self.scan_cache.insert(
            key,
            CachedDriveScan {
                result: res,
                nav_indices: self.nav_indices.clone(),
            },
        );
    }
}

pub fn show_analyzer_view(
    ui: &mut egui::Ui,
    state: &mut AnalyzerState,
    drives: &[DriveInfo],
    whitelist: &[PathBuf],
    selected_preview_norm: Option<&str>,
) -> AnalyzerAction {
    let mut action = AnalyzerAction::None;

    // 1. Toolbar Scan (Pilihan Drive Cepat + Input Path + Tombol Pindai / Batal)
    card_frame().show(ui, |ui| {
        ui.set_width(ui.available_width());

        // Baris 1: Drive Pills Cepat (dengan indikator titik hijau bila sudah di-cache)
        ui.horizontal_wrapped(|ui| {
            ui.label(
                egui::RichText::new("Drive Cepat:")
                    .font(bold_font(12.0))
                    .color(TEXT_SECONDARY),
            );
            let active_root_norm = state
                .result
                .as_ref()
                .map(|r| normalize_windows_path(&r.root.path));

            for drv in drives {
                let drv_root = drv.root_path.display().to_string();
                let drv_norm = normalize_windows_path(&drv.root_path);
                let is_selected = state.path_input.eq_ignore_ascii_case(&drv_root)
                    || active_root_norm.as_deref() == Some(drv_norm.as_str());
                let is_cached = state.has_cached_drive(&drv.root_path)
                    || active_root_norm.as_deref() == Some(drv_norm.as_str());

                let pill_text = if is_cached {
                    format!("● {} {}", drv.letter, drv.label)
                } else {
                    format!("{} {}", drv.letter, drv.label)
                };

                let btn = egui::Button::new(
                    egui::RichText::new(pill_text)
                        .font(bold_font(11.5))
                        .color(if is_selected {
                            ACCENT_CYAN
                        } else if is_cached {
                            STATUS_EMERALD
                        } else {
                            TEXT_PRIMARY
                        }),
                )
                .fill(if is_selected {
                    with_alpha(ACCENT_CYAN, 26)
                } else if is_cached {
                    with_alpha(STATUS_EMERALD, 16)
                } else {
                    BG_INSET
                })
                .stroke(Stroke::new(
                    1.0_f32,
                    if is_selected {
                        with_alpha(ACCENT_CYAN, 110)
                    } else if is_cached {
                        with_alpha(STATUS_EMERALD, 80)
                    } else {
                        BORDER_SUBTLE
                    },
                ))
                .corner_radius(CornerRadius::same(7));

                let is_busy = state.is_busy();
                let mut resp = ui.add_enabled(!is_busy, btn);
                if is_cached {
                    resp = resp.on_hover_text("Hasil scan tersedia di cache (klik untuk buka instan)");
                }
                if !is_busy && resp.hovered() {
                    ui.ctx().set_cursor_icon(egui::CursorIcon::PointingHand);
                }
                if resp.clicked() {
                    action = AnalyzerAction::SelectDrivePill(drv.root_path.clone());
                }
            }
        });

        ui.add_space(10.0);

        // Deteksi apakah pengguna sedang berada di dalam subfolder & path_input belum diganti ke target lain
        let contextual_subfolder: Option<(PathBuf, PathBuf)> = state.result.as_ref().and_then(|res| {
            if state.nav_indices.is_empty() {
                return None;
            }
            let root_norm = normalize_windows_path(&res.root.path);
            let curr = res.root.resolve_path_indices(&state.nav_indices);
            let curr_norm = normalize_windows_path(&curr.path);
            let input_norm = normalize_windows_path(Path::new(state.path_input.trim()));
            if input_norm == root_norm || input_norm == curr_norm {
                Some((curr.path.clone(), res.root.path.clone()))
            } else {
                None
            }
        });

        // Baris 2: Input Path Kustom + Browse + Tombol Pindai Kontekstual / Batal
        let is_busy = state.is_busy();
        ui.horizontal(|ui| {
            let right_reserve = if contextual_subfolder.is_some() && !state.is_scanning {
                372.0
            } else {
                235.0
            };
            let input_w = (ui.available_width() - right_reserve).max(160.0);
            ui.add_enabled(
                !is_busy,
                egui::TextEdit::singleline(&mut state.path_input)
                    .font(mono_font(12.5))
                    .desired_width(input_w)
                    .hint_text(r"Masukkan drive atau path folder, mis. C:\ atau F:\"),
            );

            if ui
                .add_enabled(
                    !is_busy,
                    egui::Button::new(egui::RichText::new("Pilih...").size(12.0))
                        .fill(BG_INSET)
                        .stroke(Stroke::new(1.0_f32, BORDER_SUBTLE))
                        .corner_radius(CornerRadius::same(8))
                        .min_size(vec2(72.0, 32.0)),
                )
                .clicked()
            {
                action = AnalyzerAction::BrowsePath;
            }

            if state.is_scanning {
                let cancel_btn = egui::Button::new(
                    egui::RichText::new("Batal Scan")
                        .font(bold_font(12.5))
                        .color(TEXT_PRIMARY),
                )
                .fill(STATUS_ROSE)
                .stroke(Stroke::NONE)
                .corner_radius(CornerRadius::same(8))
                .min_size(vec2(130.0, 32.0));
                let resp = ui.add(cancel_btn);
                if resp.hovered() {
                    ui.ctx().set_cursor_icon(egui::CursorIcon::PointingHand);
                }
                if resp.clicked() {
                    action = AnalyzerAction::CancelScan;
                }
            } else if let Some((sub_path, root_path)) = contextual_subfolder {
                let sub_btn = egui::Button::new(
                    egui::RichText::new("Pindai Folder Ini")
                        .font(bold_font(12.5))
                        .color(if !is_busy { BG_CANVAS } else { TEXT_MUTED }),
                )
                .fill(if !is_busy { ACCENT_CYAN } else { BG_INSET })
                .stroke(Stroke::NONE)
                .corner_radius(CornerRadius::same(8))
                .min_size(vec2(132.0, 32.0));
                let sub_resp = ui
                    .add_enabled(!is_busy, sub_btn)
                    .on_hover_text(format!("Pindai ulang cepat hanya: {}", sub_path.display()));
                if !is_busy && sub_resp.hovered() {
                    ui.ctx().set_cursor_icon(egui::CursorIcon::PointingHand);
                }
                if sub_resp.clicked() {
                    action = AnalyzerAction::RescanSubtree(sub_path);
                }

                let full_btn = egui::Button::new(
                    egui::RichText::new("Pindai Ulang Drive")
                        .font(bold_font(11.5))
                        .color(if !is_busy { TEXT_PRIMARY } else { TEXT_MUTED }),
                )
                .fill(BG_INSET)
                .stroke(Stroke::new(1.0_f32, BORDER_SUBTLE))
                .corner_radius(CornerRadius::same(8))
                .min_size(vec2(128.0, 32.0));
                let full_resp = ui
                    .add_enabled(!is_busy, full_btn)
                    .on_hover_text(format!("Pindai penuh dari awal: {}", root_path.display()));
                if !is_busy && full_resp.hovered() {
                    ui.ctx().set_cursor_icon(egui::CursorIcon::PointingHand);
                }
                if full_resp.clicked() {
                    action = AnalyzerAction::StartFullScan(root_path);
                }
            } else {
                let can_scan = !is_busy && !state.path_input.trim().is_empty();
                let scan_btn = egui::Button::new(
                    egui::RichText::new("Pindai Sekarang")
                        .font(bold_font(12.5))
                        .color(if can_scan { BG_CANVAS } else { TEXT_MUTED }),
                )
                .fill(if can_scan { ACCENT_CYAN } else { BG_INSET })
                .stroke(Stroke::NONE)
                .corner_radius(CornerRadius::same(8))
                .min_size(vec2(130.0, 32.0));
                let resp = ui.add_enabled(can_scan, scan_btn);
                if can_scan && resp.hovered() {
                    ui.ctx().set_cursor_icon(egui::CursorIcon::PointingHand);
                }
                if resp.clicked() {
                    action = AnalyzerAction::StartFullScan(PathBuf::from(state.path_input.trim()));
                }
            }
        });

        // Indikator Progres Real-Time saat Scanning
        if state.is_scanning {
            ui.add_space(10.0);
            if let Some(prog) = &state.active_progress {
                let (files, dirs, bytes, skipped) = prog.snapshot();
                ui.ctx().request_repaint_after(std::time::Duration::from_millis(80));
                inset_frame().show(ui, |ui| {
                    ui.set_width(ui.available_width());
                    ui.horizontal(|ui| {
                        ui.spinner();
                        let label = state
                            .scanning_label
                            .as_deref()
                            .unwrap_or("Memindai paralel (sparse-aware)...");
                        ui.label(
                            egui::RichText::new(label)
                                .font(bold_font(12.0))
                                .color(ACCENT_CYAN),
                        );
                        ui.label(
                            egui::RichText::new(format!(
                                "{} file  •  {} folder  •  {} di disk",
                                format_count(files),
                                format_count(dirs),
                                format_bytes(bytes)
                            ))
                            .font(mono_font(11.5))
                            .color(TEXT_PRIMARY),
                        );
                        if skipped > 0 {
                            ui.label(
                                egui::RichText::new(format!("• {skipped} junction dilewati"))
                                    .size(11.0)
                                    .color(TEXT_MUTED),
                            );
                        }
                    });
                });
            }
        }
    });

    ui.add_space(14.0);

    // 2. Jika belum ada hasil scan -> tampilkan Empty State elegan
    let Some(result) = state.result.as_ref() else {
        card_frame().show(ui, |ui| {
            ui.set_width(ui.available_width());
            ui.vertical_centered(|ui| {
                ui.add_space(34.0);
                let (ic_box, _) = ui.allocate_exact_size(vec2(54.0, 54.0), Sense::hover());
                ui.painter().rect_filled(
                    ic_box,
                    CornerRadius::same(14),
                    with_alpha(ACCENT_CYAN, 22),
                );
                ui.painter().rect_stroke(
                    ic_box,
                    CornerRadius::same(14),
                    Stroke::new(1.0_f32, with_alpha(ACCENT_CYAN, 80)),
                    StrokeKind::Inside,
                );
                paint_icon(ui.painter(), ic_box.shrink(12.0), IconKind::Analyzer, ACCENT_CYAN);

                ui.add_space(12.0);
                ui.label(
                    egui::RichText::new("Siap Menganalisis Penggunaan Disk")
                        .font(bold_font(16.0))
                        .color(TEXT_PRIMARY),
                );
                ui.label(
                    egui::RichText::new(
                        "Pilih drive di atas lalu klik \"Pindai Sekarang\" untuk melihat Treemap interaktif, \
                         ukuran fisik akurat (sparse-aware), dan daftar file > 250 MB.",
                    )
                    .size(12.5)
                    .color(TEXT_SECONDARY),
                );
                ui.add_space(34.0);
            });
        });
        return action;
    };

    // Siapkan rantai breadcrumb dari root -> current node
    let mut breadcrumb_nodes: Vec<(&str, usize)> = Vec::new();
    {
        let mut cursor = &result.root;
        breadcrumb_nodes.push((cursor.name.as_str(), 0));
        for (depth, &idx) in state.nav_indices.iter().enumerate() {
            if let Some(next) = cursor.children.get(idx) {
                cursor = next;
                breadcrumb_nodes.push((cursor.name.as_str(), depth + 1));
            } else {
                break;
            }
        }
    }
    let current_node = result.root.resolve_path_indices(&state.nav_indices);
    let current_path = current_node.path.clone();

    // 3. Kartu Treemap + Breadcrumb Navigasi
    let mut jump_to_depth: Option<usize> = None;
    let mut drill_into_idx: Option<usize> = None;

    card_frame().show(ui, |ui| {
        ui.set_width(ui.available_width());

        // Baris Breadcrumb + Tombol Naik Level + Explorer
        ui.horizontal(|ui| {
            let can_go_up = !state.nav_indices.is_empty();
            let up_btn = egui::Button::new(
                egui::RichText::new("↑ Naik Level")
                    .font(bold_font(11.5))
                    .color(if can_go_up { TEXT_PRIMARY } else { TEXT_MUTED }),
            )
            .fill(BG_INSET)
            .stroke(Stroke::new(1.0_f32, BORDER_SUBTLE))
            .corner_radius(CornerRadius::same(7));
            if ui.add_enabled(can_go_up, up_btn).clicked() {
                jump_to_depth = Some(state.nav_indices.len().saturating_sub(1));
            }

            ui.add_space(6.0);

            // Breadcrumb klikable
            ui.horizontal_wrapped(|ui| {
                ui.spacing_mut().item_spacing.x = 4.0;
                for (i, (label, depth)) in breadcrumb_nodes.iter().enumerate() {
                    if i > 0 {
                        ui.label(egui::RichText::new("›").size(13.0).color(TEXT_MUTED));
                    }
                    let is_last = i + 1 == breadcrumb_nodes.len();
                    let crumb = ui.add(
                        egui::Label::new(
                            egui::RichText::new(*label)
                                .font(if is_last {
                                    bold_font(12.5)
                                } else {
                                    egui::FontId::proportional(12.5)
                                })
                                .color(if is_last { ACCENT_CYAN } else { TEXT_SECONDARY }),
                        )
                        .sense(Sense::click()),
                    );
                    if !is_last && crumb.hovered() {
                        ui.ctx().set_cursor_icon(egui::CursorIcon::PointingHand);
                    }
                    if crumb.clicked() && !is_last {
                        jump_to_depth = Some(*depth);
                    }
                }
            });

            // Kanan: Statistik folder saat ini + tombol Pindai Folder Ini + Explorer
            ui.with_layout(egui::Layout::right_to_left(Align::Center), |ui| {
                ui.spacing_mut().item_spacing.x = 6.0;

                if ui
                    .add(
                        egui::Button::new(
                            egui::RichText::new("Explorer").size(11.5).color(TEXT_PRIMARY),
                        )
                        .fill(BG_INSET)
                        .stroke(Stroke::new(1.0_f32, BORDER_SUBTLE))
                        .corner_radius(CornerRadius::same(7)),
                    )
                    .clicked()
                {
                    action = AnalyzerAction::OpenFolder(current_path.clone());
                }

                if can_go_up {
                    let busy_now = state.is_scanning || state.is_deleting;
                    let rescan_sub_btn = egui::Button::new(
                        egui::RichText::new("↻ Pindai Folder Ini")
                            .font(bold_font(11.5))
                            .color(if busy_now {
                                TEXT_MUTED
                            } else {
                                ACCENT_CYAN
                            }),
                    )
                    .fill(if busy_now {
                        BG_INSET
                    } else {
                        with_alpha(ACCENT_CYAN, 20)
                    })
                    .stroke(Stroke::new(
                        1.0_f32,
                        if busy_now {
                            BORDER_SUBTLE
                        } else {
                            with_alpha(ACCENT_CYAN, 90)
                        },
                    ))
                    .corner_radius(CornerRadius::same(7));
                    let resp = ui.add_enabled(!busy_now, rescan_sub_btn);
                    if !busy_now && resp.hovered() {
                        ui.ctx().set_cursor_icon(egui::CursorIcon::PointingHand);
                    }
                    if resp.clicked() {
                        action = AnalyzerAction::RescanSubtree(current_path.clone());
                    }
                }

                ui.label(
                    egui::RichText::new(format!(
                        "{}  •  {} file",
                        format_bytes(current_node.size_on_disk),
                        format_count(current_node.file_count)
                    ))
                    .font(mono_font(12.0))
                    .color(TEXT_PRIMARY),
                );
            });
        });

        ui.add_space(10.0);

        // Canvas Interactive Squarified Treemap
        if let Some(click) = show_squarified_treemap(
            ui,
            current_node,
            330.0,
            selected_preview_norm,
            &state.anim,
        ) {
            match click {
                TreemapClick::DrillDownDir(idx) => {
                    drill_into_idx = Some(idx);
                }
                TreemapClick::PreviewFile(idx) => {
                    if let Some(file_node) = current_node.children.get(idx) {
                        action = AnalyzerAction::SelectPreviewFile(file_node.path.clone());
                    }
                }
            }
        }

        ui.add_space(6.0);
        ui.horizontal(|ui| {
            let age_secs = result.scanned_at.elapsed().as_secs();
            let age_str = if age_secs < 10 {
                "baru saja".to_owned()
            } else if age_secs < 60 {
                format!("{age_secs} dtk lalu")
            } else {
                format!("{} mnt lalu", age_secs / 60)
            };
            let status_note = if result.was_cancelled {
                format!(
                    "Pemindaian dibatalkan sebagian ({:.1} dtk) • {} junction dilewati",
                    result.elapsed_secs, result.skipped_reparse
                )
            } else {
                format!(
                    "Selesai {:.2} dtk ({age_str}) • {} file, {} folder • {} junction dilewati",
                    result.elapsed_secs,
                    format_count(result.root.file_count),
                    format_count(result.root.dir_count),
                    result.skipped_reparse
                )
            };
            ui.label(egui::RichText::new(status_note).size(11.0).color(TEXT_MUTED));
            ui.with_layout(egui::Layout::right_to_left(Align::Center), |ui| {
                ui.label(
                    egui::RichText::new(
                        "Tip: Klik folder untuk drill-down • Klik file foto/video untuk pratinjau",
                    )
                    .size(11.0)
                    .color(TEXT_MUTED),
                );
            });
        });
    });

    ui.add_space(14.0);

    // 4. Kartu Bawah: Ranked Horizontal Bars & Panel File Terbesar (> 250 MB)
    card_frame().show(ui, |ui| {
        ui.set_width(ui.available_width());

        // Header Switch Tab Sub-panel
        ui.horizontal(|ui| {
            let children_label = format!(
                "Ranked Bars — Isi Folder ({})",
                format_count(current_node.children.len() as u64)
            );
            let large_label = format!(
                "File Terbesar > 250 MB ({})",
                result.large_files.len()
            );

            if subview_tab_btn(
                ui,
                &children_label,
                state.sub_view == AnalyzerSubView::RankedChildren,
                ACCENT_CYAN,
            ) {
                if state.sub_view != AnalyzerSubView::RankedChildren {
                    state.sub_view = AnalyzerSubView::RankedChildren;
                    state.selected_paths.clear();
                    state.last_selected_row = None;
                    state.anim.restart();
                }
            }
            if subview_tab_btn(
                ui,
                &large_label,
                state.sub_view == AnalyzerSubView::LargeFiles,
                STATUS_AMBER,
            ) {
                if state.sub_view != AnalyzerSubView::LargeFiles {
                    state.sub_view = AnalyzerSubView::LargeFiles;
                    state.selected_paths.clear();
                    state.last_selected_row = None;
                    state.anim.restart();
                }
            }

            if state.is_deleting {
                ui.with_layout(egui::Layout::right_to_left(Align::Center), |ui| {
                    ui.label(
                        egui::RichText::new("Memindahkan item ke Recycle Bin...")
                            .font(bold_font(11.5))
                            .color(STATUS_AMBER),
                    );
                    ui.spinner();
                });
            }
        });

        ui.add_space(10.0);

        let is_busy = state.is_scanning || state.is_deleting;
        match state.sub_view {
            AnalyzerSubView::RankedChildren => {
                if let Some((act, drill)) = show_ranked_children_list(
                    ui,
                    current_node,
                    whitelist,
                    selected_preview_norm,
                    &state.anim,
                    &mut state.selected_paths,
                    &mut state.last_selected_row,
                    is_busy,
                ) {
                    if let Some(a) = act {
                        action = a;
                    }
                    if let Some(idx) = drill {
                        drill_into_idx = Some(idx);
                    }
                }
            }
            AnalyzerSubView::LargeFiles => {
                if let Some(a) = show_large_files_panel(
                    ui,
                    &result.large_files,
                    whitelist,
                    selected_preview_norm,
                    &state.anim,
                    &mut state.selected_paths,
                    &mut state.last_selected_row,
                    is_busy,
                ) {
                    action = a;
                }
            }
        }
    });

    // Terapkan navigasi breadcrumb / drill-down setelah borrow `result` selesai
    if let Some(depth) = jump_to_depth {
        state.nav_indices.truncate(depth);
        state.clear_selection();
        state.anim.restart();
    } else if let Some(idx) = drill_into_idx {
        state.nav_indices.push(idx);
        state.clear_selection();
        state.anim.restart();
    }

    action
}

enum SelectionToolbarAction {
    None,
    ToggleSelectAll,
    ClearSelection,
    DeleteSelected,
}

fn apply_selection_toggle(
    selected_paths: &mut HashSet<String>,
    last_selected_row: &mut Option<usize>,
    selectable_rows: &[(usize, String)],
    clicked_idx: usize,
    clicked_norm: &str,
    new_checked: bool,
    shift_held: bool,
) {
    if shift_held {
        if let Some(anchor) = *last_selected_row {
            let lo = anchor.min(clicked_idx);
            let hi = anchor.max(clicked_idx);
            for (row_idx, norm_path) in selectable_rows {
                if *row_idx >= lo && *row_idx <= hi {
                    if new_checked {
                        selected_paths.insert(norm_path.clone());
                    } else {
                        selected_paths.remove(norm_path);
                    }
                }
            }
            *last_selected_row = Some(clicked_idx);
            return;
        }
    }
    if new_checked {
        selected_paths.insert(clicked_norm.to_owned());
    } else {
        selected_paths.remove(clicked_norm);
    }
    *last_selected_row = Some(clicked_idx);
}

fn show_selection_toolbar(
    ui: &mut egui::Ui,
    selectable_count: usize,
    selected_count: usize,
    selected_bytes: u64,
    all_selected: bool,
    is_busy: bool,
) -> SelectionToolbarAction {
    let mut act = SelectionToolbarAction::None;
    let has_sel = selected_count > 0;

    egui::Frame::new()
        .fill(if has_sel {
            with_alpha(STATUS_AMBER, 14)
        } else {
            BG_INSET
        })
        .stroke(Stroke::new(
            1.0_f32,
            if has_sel {
                with_alpha(STATUS_AMBER, 100)
            } else {
                BORDER_SUBTLE
            },
        ))
        .corner_radius(CornerRadius::same(8))
        .inner_margin(Margin::symmetric(10, 6))
        .show(ui, |ui| {
            ui.set_width(ui.available_width());
            ui.horizontal(|ui| {
                // Tombol Pilih Semua / Batal Pilih Semua
                let toggle_label = if all_selected && selectable_count > 0 {
                    format!("☑ Batal Pilih Semua ({selectable_count})")
                } else {
                    format!("☐ Pilih Semua ({selectable_count})")
                };
                let can_toggle = selectable_count > 0 && !is_busy;
                let toggle_btn = egui::Button::new(
                    egui::RichText::new(toggle_label)
                        .font(bold_font(11.0))
                        .color(if can_toggle { TEXT_PRIMARY } else { TEXT_MUTED }),
                )
                .fill(BG_CARD)
                .stroke(Stroke::new(1.0_f32, BORDER_SUBTLE))
                .corner_radius(CornerRadius::same(6))
                .min_size(vec2(0.0, 26.0));
                let toggle_resp = ui.add_enabled(can_toggle, toggle_btn);
                if can_toggle && toggle_resp.hovered() {
                    ui.ctx().set_cursor_icon(egui::CursorIcon::PointingHand);
                }
                if toggle_resp.clicked() {
                    act = SelectionToolbarAction::ToggleSelectAll;
                }

                if has_sel {
                    ui.add_space(6.0);
                    ui.label(
                        egui::RichText::new(format!(
                            "{} item dipilih  •  {}",
                            format_count(selected_count as u64),
                            format_bytes(selected_bytes)
                        ))
                        .font(mono_font(11.5))
                        .color(STATUS_AMBER),
                    );

                    ui.with_layout(egui::Layout::right_to_left(Align::Center), |ui| {
                        ui.spacing_mut().item_spacing.x = 6.0;

                        let del_btn = egui::Button::new(
                            egui::RichText::new(format!(
                                "Pindahkan ke Recycle Bin ({selected_count})"
                            ))
                            .font(bold_font(11.5))
                            .color(if !is_busy { TEXT_PRIMARY } else { TEXT_MUTED }),
                        )
                        .fill(if !is_busy {
                            with_alpha(STATUS_ROSE, 210)
                        } else {
                            BG_CARD
                        })
                        .stroke(Stroke::NONE)
                        .corner_radius(CornerRadius::same(6))
                        .min_size(vec2(0.0, 26.0));
                        let del_resp = ui.add_enabled(!is_busy, del_btn);
                        if !is_busy && del_resp.hovered() {
                            ui.ctx().set_cursor_icon(egui::CursorIcon::PointingHand);
                        }
                        if del_resp.clicked() {
                            act = SelectionToolbarAction::DeleteSelected;
                        }

                        let clear_btn = egui::Button::new(
                            egui::RichText::new("Batal Pilih")
                                .size(11.0)
                                .color(TEXT_SECONDARY),
                        )
                        .fill(BG_CARD)
                        .stroke(Stroke::new(1.0_f32, BORDER_SUBTLE))
                        .corner_radius(CornerRadius::same(6))
                        .min_size(vec2(0.0, 26.0));
                        let clear_resp = ui.add_enabled(!is_busy, clear_btn);
                        if !is_busy && clear_resp.hovered() {
                            ui.ctx().set_cursor_icon(egui::CursorIcon::PointingHand);
                        }
                        if clear_resp.clicked() {
                            act = SelectionToolbarAction::ClearSelection;
                        }
                    });
                } else {
                    ui.with_layout(egui::Layout::right_to_left(Align::Center), |ui| {
                        let tip = if selectable_count == 0 {
                            "Semua item di tampilan ini dilindungi guardrail sistem/whitelist."
                        } else {
                            "Centang item untuk hapus massal • Shift+Klik untuk pilih rentang"
                        };
                        ui.label(egui::RichText::new(tip).size(10.5).color(TEXT_MUTED));
                    });
                }
            });
        });

    ui.add_space(8.0);
    act
}

#[allow(clippy::too_many_arguments)]
fn show_ranked_children_list(
    ui: &mut egui::Ui,
    parent: &DiskNode,
    whitelist: &[PathBuf],
    selected_preview_norm: Option<&str>,
    anim: &TreemapAnimState,
    selected_paths: &mut HashSet<String>,
    last_selected_row: &mut Option<usize>,
    is_busy: bool,
) -> Option<(Option<AnalyzerAction>, Option<usize>)> {
    if parent.children.is_empty() {
        ui.label(
            egui::RichText::new("Tidak ada subfolder atau file di direktori ini.")
                .size(12.5)
                .color(TEXT_MUTED),
        );
        return None;
    }

    let visible_children = &parent.children[..parent.children.len().min(MAX_RANKED_ROWS)];
    if anim.is_animating(visible_children.len()) {
        ui.ctx().request_repaint();
    }

    // Evaluasi keamanan & status seleksi sekali untuk seluruh baris yang tampil
    let mut row_meta: Vec<(String, bool, Option<String>)> =
        Vec::with_capacity(visible_children.len());
    let mut selectable_rows: Vec<(usize, String)> = Vec::new();
    let mut selected_items: Vec<PendingAnalyzerDelete> = Vec::new();
    let mut selected_bytes: u64 = 0;

    for (idx, child) in visible_children.iter().enumerate() {
        let norm = normalize_windows_path(&child.path);
        let safety = check_delete_safety(&child.path, whitelist);
        let can_delete = safety.is_allowed();
        let deny_reason = match safety {
            SafetyDecision::Allowed => None,
            SafetyDecision::DeniedProtected(r) | SafetyDecision::DeniedWhitelist(r) => Some(r),
            SafetyDecision::SkippedReparsePoint => {
                Some("Reparse point / junction dilindungi.".to_owned())
            }
        };
        if can_delete {
            selectable_rows.push((idx, norm.clone()));
            if selected_paths.contains(&norm) {
                selected_bytes = selected_bytes.saturating_add(child.size_on_disk);
                selected_items.push(PendingAnalyzerDelete {
                    name: child.name.clone(),
                    path: child.path.clone(),
                    size_on_disk: child.size_on_disk,
                    is_dir: child.is_dir,
                });
            }
        }
        row_meta.push((norm, can_delete, deny_reason));
    }

    let all_selected = !selectable_rows.is_empty()
        && selectable_rows
            .iter()
            .all(|(_, norm)| selected_paths.contains(norm));

    let mut action = None;
    let mut drill = None;

    match show_selection_toolbar(
        ui,
        selectable_rows.len(),
        selected_items.len(),
        selected_bytes,
        all_selected,
        is_busy,
    ) {
        SelectionToolbarAction::None => {}
        SelectionToolbarAction::ToggleSelectAll => {
            if all_selected {
                for (_, norm) in &selectable_rows {
                    selected_paths.remove(norm);
                }
                *last_selected_row = None;
            } else {
                for (_, norm) in &selectable_rows {
                    selected_paths.insert(norm.clone());
                }
            }
        }
        SelectionToolbarAction::ClearSelection => {
            selected_paths.clear();
            *last_selected_row = None;
        }
        SelectionToolbarAction::DeleteSelected => {
            if !selected_items.is_empty() {
                action = Some(AnalyzerAction::RequestDeleteBatch(selected_items));
            }
        }
    }

    let parent_total = parent.size_on_disk.max(1);
    let max_child = parent
        .children
        .first()
        .map(|c| c.size_on_disk)
        .unwrap_or(1)
        .max(1);

    for (idx, child) in visible_children.iter().enumerate() {
        let pct_parent = (child.size_on_disk as f64 / parent_total as f64) * 100.0;
        let bar_ratio = (child.size_on_disk as f64 / max_child as f64).clamp(0.0, 1.0) as f32;
        let (norm, can_delete, deny_reason) = &row_meta[idx];
        let can_delete = *can_delete;

        let is_previewed = !child.is_dir
            && selected_preview_norm
                .map(|sel| norm == sel)
                .unwrap_or(false);
        let is_checked = can_delete && selected_paths.contains(norm);
        let media_cat = if child.is_dir {
            None
        } else {
            Some(classify_extension(&child.path))
        };

        let (row_fill, row_stroke) = match (is_previewed, is_checked) {
            (true, true) => (with_alpha(ACCENT_CYAN, 20), with_alpha(STATUS_AMBER, 145)),
            (true, false) => (with_alpha(ACCENT_CYAN, 18), with_alpha(ACCENT_CYAN, 130)),
            (false, true) => (with_alpha(STATUS_AMBER, 16), with_alpha(STATUS_AMBER, 115)),
            (false, false) => (BG_INSET, BORDER_SUBTLE),
        };

        egui::Frame::new()
            .fill(row_fill)
            .stroke(Stroke::new(1.0_f32, row_stroke))
            .corner_radius(CornerRadius::same(9))
            .inner_margin(Margin::symmetric(12, 9))
            .show(ui, |ui| {
                ui.set_width(ui.available_width());
                ui.horizontal(|ui| {
                    // Checkbox seleksi (nonaktif untuk path sistem/whitelist)
                    let mut checked_val = is_checked;
                    let mut cb_resp = ui.add_enabled(
                        can_delete && !is_busy,
                        egui::Checkbox::without_text(&mut checked_val),
                    );
                    if let Some(reason) = deny_reason.as_deref() {
                        cb_resp = cb_resp.on_disabled_hover_text(reason);
                    } else if !is_busy && cb_resp.hovered() {
                        ui.ctx().set_cursor_icon(egui::CursorIcon::PointingHand);
                    }
                    if cb_resp.changed() {
                        let shift_held = ui.input(|i| i.modifiers.shift);
                        apply_selection_toggle(
                            selected_paths,
                            last_selected_row,
                            &selectable_rows,
                            idx,
                            norm,
                            checked_val,
                            shift_held,
                        );
                    }

                    // Ikon folder / file / foto / video
                    let (ic_rect, _) = ui.allocate_exact_size(vec2(16.0, 16.0), Sense::hover());
                    let (ic_kind, ic_color) = if child.is_dir {
                        (IconKind::FolderOpen, ACCENT_CYAN)
                    } else if child.is_sparse {
                        (IconKind::Analyzer, STATUS_AMBER)
                    } else {
                        match media_cat {
                            Some(PreviewCategory::Image) => (IconKind::Sparkles, ACCENT_CYAN),
                            Some(PreviewCategory::Video) => (IconKind::Play, STATUS_AMBER),
                            _ => (IconKind::Analyzer, TEXT_SECONDARY),
                        }
                    };
                    paint_icon(ui.painter(), ic_rect, ic_kind, ic_color);

                    // Nama + Horizontal Bar Proporsional
                    ui.vertical(|ui| {
                        ui.spacing_mut().item_spacing.y = 4.0;
                        ui.horizontal(|ui| {
                            let name_resp = ui.add(
                                egui::Label::new(
                                    egui::RichText::new(&child.name)
                                        .font(bold_font(12.5))
                                        .color(if is_previewed {
                                            ACCENT_CYAN
                                        } else if is_checked {
                                            STATUS_AMBER
                                        } else {
                                            TEXT_PRIMARY
                                        }),
                                )
                                .sense(Sense::click()),
                            );
                            if name_resp.hovered() {
                                ui.ctx().set_cursor_icon(egui::CursorIcon::PointingHand);
                            }
                            if name_resp.clicked() {
                                if child.is_dir {
                                    drill = Some(idx);
                                } else {
                                    action =
                                        Some(AnalyzerAction::SelectPreviewFile(child.path.clone()));
                                }
                            }

                            match media_cat {
                                Some(PreviewCategory::Image) => badge(ui, "Foto", ACCENT_CYAN),
                                Some(PreviewCategory::Video) => badge(ui, "Video", STATUS_AMBER),
                                _ => {}
                            }

                            if child.is_sparse {
                                badge(
                                    ui,
                                    &format!("Sparse • Logis {}", format_bytes(child.logical_size)),
                                    STATUS_AMBER,
                                );
                            }
                            if child.is_dir {
                                ui.label(
                                    egui::RichText::new(format!(
                                        "{} file",
                                        format_count(child.file_count)
                                    ))
                                    .size(11.0)
                                    .color(TEXT_MUTED),
                                );
                            }
                        });

                        // Ranked horizontal bar (menyapu halus mengikuti `anim`)
                        let bar_w = (ui.available_width() - 295.0).clamp(110.0, 420.0);
                        let (bar_rect, _) =
                            ui.allocate_exact_size(vec2(bar_w, 6.0), Sense::hover());
                        ui.painter()
                            .rect_filled(bar_rect, CornerRadius::same(3), BG_CARD);
                        let bar_t = anim.bar_factor(idx);
                        let animated_ratio = bar_ratio * bar_t;
                        let fill_w = (bar_rect.width() * animated_ratio).max(
                            if child.size_on_disk > 0 && bar_t > 0.02 {
                                3.0
                            } else {
                                0.0
                            },
                        );
                        let fill_rect =
                            egui::Rect::from_min_size(bar_rect.min, vec2(fill_w, bar_rect.height()));
                        let bar_color = if child.is_sparse {
                            STATUS_AMBER
                        } else if child.is_dir {
                            ACCENT_CYAN
                        } else {
                            STATUS_EMERALD
                        };
                        ui.painter()
                            .rect_filled(fill_rect, CornerRadius::same(3), bar_color);
                    });

                    // Kanan: Ukuran + % + Tombol Explorer & Recycle Bin
                    ui.with_layout(egui::Layout::right_to_left(Align::Center), |ui| {
                        ui.spacing_mut().item_spacing.x = 6.0;

                        // Tombol Recycle Bin (otomatis nonaktif untuk path sistem/whitelist)
                        let rb_enabled = can_delete && !is_busy;
                        let rb_btn = egui::Button::new(
                            egui::RichText::new("Recycle Bin")
                                .size(11.0)
                                .color(if rb_enabled { STATUS_ROSE } else { TEXT_MUTED }),
                        )
                        .fill(if rb_enabled {
                            with_alpha(STATUS_ROSE, 18)
                        } else {
                            BG_CARD
                        })
                        .stroke(Stroke::new(
                            1.0_f32,
                            if rb_enabled {
                                with_alpha(STATUS_ROSE, 80)
                            } else {
                                BORDER_SUBTLE
                            },
                        ))
                        .corner_radius(CornerRadius::same(6))
                        .min_size(vec2(76.0, 26.0));
                        let mut rb_resp = ui.add_enabled(rb_enabled, rb_btn);
                        if let Some(reason) = deny_reason.as_deref() {
                            rb_resp = rb_resp.on_disabled_hover_text(reason);
                        } else if rb_enabled && rb_resp.hovered() {
                            ui.ctx().set_cursor_icon(egui::CursorIcon::PointingHand);
                        }
                        if rb_resp.clicked() {
                            action = Some(AnalyzerAction::RequestDelete(PendingAnalyzerDelete {
                                name: child.name.clone(),
                                path: child.path.clone(),
                                size_on_disk: child.size_on_disk,
                                is_dir: child.is_dir,
                            }));
                        }

                        // Tombol Explorer (/select,<path>)
                        let exp_btn = egui::Button::new(
                            egui::RichText::new("Explorer").size(11.0).color(TEXT_PRIMARY),
                        )
                        .fill(BG_CARD)
                        .stroke(Stroke::new(1.0_f32, BORDER_SUBTLE))
                        .corner_radius(CornerRadius::same(6))
                        .min_size(vec2(64.0, 26.0));
                        let exp_resp = ui.add(exp_btn);
                        if exp_resp.hovered() {
                            ui.ctx().set_cursor_icon(egui::CursorIcon::PointingHand);
                        }
                        if exp_resp.clicked() {
                            action = Some(AnalyzerAction::SelectInExplorer(child.path.clone()));
                        }

                        // Ukuran di disk + persentase
                        ui.add_space(4.0);
                        ui.vertical(|ui| {
                            ui.with_layout(egui::Layout::top_down(Align::RIGHT), |ui| {
                                ui.spacing_mut().item_spacing.y = 0.0;
                                ui.label(
                                    egui::RichText::new(format_bytes(child.size_on_disk))
                                        .font(mono_font(12.5))
                                        .color(TEXT_PRIMARY),
                                );
                                ui.label(
                                    egui::RichText::new(format!("{pct_parent:.1}%"))
                                        .font(mono_font(10.0))
                                        .color(TEXT_MUTED),
                                );
                            });
                        });
                    });
                });
            });
        ui.add_space(6.0);
    }

    if parent.children.len() > MAX_RANKED_ROWS {
        ui.label(
            egui::RichText::new(format!(
                "Menampilkan {MAX_RANKED_ROWS} item terbesar dari total {} item di folder ini.",
                format_count(parent.children.len() as u64)
            ))
            .size(11.5)
            .color(TEXT_MUTED),
        );
    }

    if action.is_some() || drill.is_some() {
        Some((action, drill))
    } else {
        None
    }
}

#[allow(clippy::too_many_arguments)]
fn show_large_files_panel(
    ui: &mut egui::Ui,
    large_files: &[LargeFileEntry],
    whitelist: &[PathBuf],
    selected_preview_norm: Option<&str>,
    anim: &TreemapAnimState,
    selected_paths: &mut HashSet<String>,
    last_selected_row: &mut Option<usize>,
    is_busy: bool,
) -> Option<AnalyzerAction> {
    if large_files.is_empty() {
        ui.label(
            egui::RichText::new("Tidak ditemukan file dengan ukuran fisik di atas 250 MB pada hasil scan ini.")
                .size(12.5)
                .color(TEXT_MUTED),
        );
        return None;
    }

    if anim.is_animating(large_files.len()) {
        ui.ctx().request_repaint();
    }

    let mut row_meta: Vec<(String, bool, Option<String>)> = Vec::with_capacity(large_files.len());
    let mut selectable_rows: Vec<(usize, String)> = Vec::new();
    let mut selected_items: Vec<PendingAnalyzerDelete> = Vec::new();
    let mut selected_bytes: u64 = 0;

    for (row_idx, file) in large_files.iter().enumerate() {
        let norm = normalize_windows_path(&file.path);
        let safety = check_delete_safety(&file.path, whitelist);
        let can_delete = safety.is_allowed();
        let deny_reason = match safety {
            SafetyDecision::Allowed => None,
            SafetyDecision::DeniedProtected(r) | SafetyDecision::DeniedWhitelist(r) => Some(r),
            SafetyDecision::SkippedReparsePoint => {
                Some("Reparse point / junction dilindungi.".to_owned())
            }
        };
        if can_delete {
            selectable_rows.push((row_idx, norm.clone()));
            if selected_paths.contains(&norm) {
                selected_bytes = selected_bytes.saturating_add(file.size_on_disk);
                selected_items.push(PendingAnalyzerDelete {
                    name: file.name.clone(),
                    path: file.path.clone(),
                    size_on_disk: file.size_on_disk,
                    is_dir: false,
                });
            }
        }
        row_meta.push((norm, can_delete, deny_reason));
    }

    let all_selected = !selectable_rows.is_empty()
        && selectable_rows
            .iter()
            .all(|(_, norm)| selected_paths.contains(norm));

    let mut action = None;

    match show_selection_toolbar(
        ui,
        selectable_rows.len(),
        selected_items.len(),
        selected_bytes,
        all_selected,
        is_busy,
    ) {
        SelectionToolbarAction::None => {}
        SelectionToolbarAction::ToggleSelectAll => {
            if all_selected {
                for (_, norm) in &selectable_rows {
                    selected_paths.remove(norm);
                }
                *last_selected_row = None;
            } else {
                for (_, norm) in &selectable_rows {
                    selected_paths.insert(norm.clone());
                }
            }
        }
        SelectionToolbarAction::ClearSelection => {
            selected_paths.clear();
            *last_selected_row = None;
        }
        SelectionToolbarAction::DeleteSelected => {
            if !selected_items.is_empty() {
                action = Some(AnalyzerAction::RequestDeleteBatch(selected_items));
            }
        }
    }

    let max_size = large_files[0].size_on_disk.max(1);

    for (row_idx, file) in large_files.iter().enumerate() {
        let ratio = (file.size_on_disk as f64 / max_size as f64).clamp(0.0, 1.0) as f32;
        let (norm, can_delete, deny_reason) = &row_meta[row_idx];
        let can_delete = *can_delete;

        let is_previewed = selected_preview_norm
            .map(|sel| norm == sel)
            .unwrap_or(false);
        let is_checked = can_delete && selected_paths.contains(norm);
        let media_cat = classify_extension(&file.path);

        let (row_fill, row_stroke) = match (is_previewed, is_checked) {
            (true, true) => (with_alpha(ACCENT_CYAN, 20), with_alpha(STATUS_AMBER, 145)),
            (true, false) => (with_alpha(ACCENT_CYAN, 18), with_alpha(ACCENT_CYAN, 130)),
            (false, true) => (with_alpha(STATUS_AMBER, 16), with_alpha(STATUS_AMBER, 115)),
            (false, false) => (BG_INSET, BORDER_SUBTLE),
        };

        egui::Frame::new()
            .fill(row_fill)
            .stroke(Stroke::new(1.0_f32, row_stroke))
            .corner_radius(CornerRadius::same(9))
            .inner_margin(Margin::symmetric(12, 9))
            .show(ui, |ui| {
                ui.set_width(ui.available_width());
                ui.horizontal(|ui| {
                    // Checkbox seleksi
                    let mut checked_val = is_checked;
                    let mut cb_resp = ui.add_enabled(
                        can_delete && !is_busy,
                        egui::Checkbox::without_text(&mut checked_val),
                    );
                    if let Some(reason) = deny_reason.as_deref() {
                        cb_resp = cb_resp.on_disabled_hover_text(reason);
                    } else if !is_busy && cb_resp.hovered() {
                        ui.ctx().set_cursor_icon(egui::CursorIcon::PointingHand);
                    }
                    if cb_resp.changed() {
                        let shift_held = ui.input(|i| i.modifiers.shift);
                        apply_selection_toggle(
                            selected_paths,
                            last_selected_row,
                            &selectable_rows,
                            row_idx,
                            norm,
                            checked_val,
                            shift_held,
                        );
                    }

                    ui.vertical(|ui| {
                        ui.spacing_mut().item_spacing.y = 3.0;
                        ui.horizontal(|ui| {
                            let name_resp = ui.add(
                                egui::Label::new(
                                    egui::RichText::new(&file.name)
                                        .font(bold_font(12.5))
                                        .color(if is_previewed {
                                            ACCENT_CYAN
                                        } else if is_checked {
                                            STATUS_AMBER
                                        } else {
                                            TEXT_PRIMARY
                                        }),
                                )
                                .sense(Sense::click()),
                            );
                            if name_resp.hovered() {
                                ui.ctx().set_cursor_icon(egui::CursorIcon::PointingHand);
                            }
                            if name_resp.clicked() {
                                action =
                                    Some(AnalyzerAction::SelectPreviewFile(file.path.clone()));
                            }

                            match media_cat {
                                PreviewCategory::Image => badge(ui, "Foto", ACCENT_CYAN),
                                PreviewCategory::Video => badge(ui, "Video", STATUS_AMBER),
                                _ => {}
                            }
                            if file.is_sparse {
                                badge(
                                    ui,
                                    &format!("Sparse • Logis {}", format_bytes(file.logical_size)),
                                    STATUS_AMBER,
                                );
                            }
                        });
                        ui.label(
                            egui::RichText::new(file.path.display().to_string())
                                .font(mono_font(10.5))
                                .color(TEXT_MUTED),
                        );

                        let bar_w = (ui.available_width() - 280.0).clamp(110.0, 420.0);
                        let (bar_rect, _) =
                            ui.allocate_exact_size(vec2(bar_w, 5.0), Sense::hover());
                        ui.painter()
                            .rect_filled(bar_rect, CornerRadius::same(3), BG_CARD);
                        let bar_t = anim.bar_factor(row_idx);
                        let anim_w = (bar_rect.width() * ratio * bar_t).max(if bar_t > 0.02 {
                            3.0
                        } else {
                            0.0
                        });
                        let fill_rect =
                            egui::Rect::from_min_size(bar_rect.min, vec2(anim_w, bar_rect.height()));
                        ui.painter().rect_filled(
                            fill_rect,
                            CornerRadius::same(3),
                            if file.is_sparse { STATUS_AMBER } else { STATUS_ROSE },
                        );
                    });

                    ui.with_layout(egui::Layout::right_to_left(Align::Center), |ui| {
                        ui.spacing_mut().item_spacing.x = 6.0;

                        let rb_enabled = can_delete && !is_busy;
                        let rb_btn = egui::Button::new(
                            egui::RichText::new("Recycle Bin")
                                .size(11.0)
                                .color(if rb_enabled { STATUS_ROSE } else { TEXT_MUTED }),
                        )
                        .fill(if rb_enabled {
                            with_alpha(STATUS_ROSE, 18)
                        } else {
                            BG_CARD
                        })
                        .stroke(Stroke::new(
                            1.0_f32,
                            if rb_enabled {
                                with_alpha(STATUS_ROSE, 80)
                            } else {
                                BORDER_SUBTLE
                            },
                        ))
                        .corner_radius(CornerRadius::same(6))
                        .min_size(vec2(76.0, 26.0));
                        let mut rb_resp = ui.add_enabled(rb_enabled, rb_btn);
                        if let Some(reason) = deny_reason.as_deref() {
                            rb_resp = rb_resp.on_disabled_hover_text(reason);
                        } else if rb_enabled && rb_resp.hovered() {
                            ui.ctx().set_cursor_icon(egui::CursorIcon::PointingHand);
                        }
                        if rb_resp.clicked() {
                            action = Some(AnalyzerAction::RequestDelete(PendingAnalyzerDelete {
                                name: file.name.clone(),
                                path: file.path.clone(),
                                size_on_disk: file.size_on_disk,
                                is_dir: false,
                            }));
                        }

                        let exp_btn = egui::Button::new(
                            egui::RichText::new("Explorer").size(11.0).color(TEXT_PRIMARY),
                        )
                        .fill(BG_CARD)
                        .stroke(Stroke::new(1.0_f32, BORDER_SUBTLE))
                        .corner_radius(CornerRadius::same(6))
                        .min_size(vec2(64.0, 26.0));
                        let exp_resp = ui.add(exp_btn);
                        if exp_resp.hovered() {
                            ui.ctx().set_cursor_icon(egui::CursorIcon::PointingHand);
                        }
                        if exp_resp.clicked() {
                            action = Some(AnalyzerAction::SelectInExplorer(file.path.clone()));
                        }

                        ui.add_space(4.0);
                        ui.label(
                            egui::RichText::new(format_bytes(file.size_on_disk))
                                .font(mono_font(13.0))
                                .color(TEXT_PRIMARY),
                        );
                    });
                });
            });
        ui.add_space(6.0);
    }

    action
}

/// Modal konfirmasi pemindahan 1 atau beberapa item dari Analisis Disk ke Recycle Bin.
pub fn show_analyzer_delete_modal(
    ctx: &egui::Context,
    pending: &mut Option<Vec<PendingAnalyzerDelete>>,
) -> Option<Vec<PendingAnalyzerDelete>> {
    let items = pending.as_ref()?;
    if items.is_empty() {
        *pending = None;
        return None;
    }

    let is_single = items.len() == 1;
    let total_bytes: u64 = items.iter().map(|i| i.size_on_disk).sum();
    let mut confirmed = false;
    let mut cancelled = false;

    egui::Window::new("rapidisk_analyzer_delete_modal")
        .title_bar(false)
        .collapsible(false)
        .resizable(false)
        .anchor(egui::Align2::CENTER_CENTER, vec2(0.0, 0.0))
        .default_width(480.0)
        .max_width(480.0)
        .frame(
            egui::Frame::new()
                .fill(BG_CARD)
                .stroke(Stroke::new(1.0_f32, with_alpha(STATUS_AMBER, 130)))
                .corner_radius(CornerRadius::same(14))
                .inner_margin(Margin::same(20)),
        )
        .show(ctx, |ui| {
            ui.set_width(480.0);
            ui.horizontal(|ui| {
                let (ic, _) = ui.allocate_exact_size(vec2(20.0, 20.0), Sense::hover());
                paint_icon(ui.painter(), ic, IconKind::Trash, STATUS_AMBER);
                let title = if is_single {
                    "Pindahkan ke Recycle Bin?".to_owned()
                } else {
                    format!("Pindahkan {} Item ke Recycle Bin?", items.len())
                };
                ui.label(
                    egui::RichText::new(title)
                        .font(bold_font(16.0))
                        .color(TEXT_PRIMARY),
                );
            });
            ui.add_space(8.0);

            if is_single {
                let item = &items[0];
                ui.label(
                    egui::RichText::new(format!(
                        "{} berikut akan dipindahkan ke Recycle Bin Windows (masih dapat dipulihkan):",
                        if item.is_dir { "Folder" } else { "File" }
                    ))
                    .size(12.5)
                    .color(TEXT_SECONDARY),
                );
                ui.add_space(8.0);
                inset_frame().show(ui, |ui| {
                    ui.set_width(ui.available_width());
                    ui.label(
                        egui::RichText::new(&item.name)
                            .font(bold_font(13.0))
                            .color(TEXT_PRIMARY),
                    );
                    ui.label(
                        egui::RichText::new(item.path.display().to_string())
                            .font(mono_font(10.5))
                            .color(TEXT_MUTED),
                    );
                    ui.add_space(2.0);
                    ui.label(
                        egui::RichText::new(format!(
                            "Ukuran fisik di disk: {}",
                            format_bytes(item.size_on_disk)
                        ))
                        .font(mono_font(12.0))
                        .color(ACCENT_CYAN),
                    );
                });
            } else {
                ui.label(
                    egui::RichText::new(
                        "Seluruh item berikut akan dipindahkan ke Recycle Bin Windows (masih dapat dipulihkan):",
                    )
                    .size(12.5)
                    .color(TEXT_SECONDARY),
                );
                ui.add_space(8.0);
                inset_frame().show(ui, |ui| {
                    ui.set_width(ui.available_width());
                    egui::ScrollArea::vertical()
                        .max_height(190.0)
                        .auto_shrink([false, true])
                        .show(ui, |ui| {
                            for item in items {
                                ui.horizontal(|ui| {
                                    badge(
                                        ui,
                                        if item.is_dir { "Folder" } else { "File" },
                                        if item.is_dir { ACCENT_CYAN } else { STATUS_EMERALD },
                                    );
                                    ui.add(
                                        egui::Label::new(
                                            egui::RichText::new(&item.name)
                                                .font(bold_font(11.5))
                                                .color(TEXT_PRIMARY),
                                        )
                                        .truncate(),
                                    );
                                    ui.with_layout(
                                        egui::Layout::right_to_left(Align::Center),
                                        |ui| {
                                            ui.label(
                                                egui::RichText::new(format_bytes(item.size_on_disk))
                                                    .font(mono_font(11.0))
                                                    .color(TEXT_SECONDARY),
                                            );
                                        },
                                    );
                                });
                                ui.add_space(3.0);
                            }
                        });
                    ui.add_space(6.0);
                    ui.separator();
                    ui.add_space(4.0);
                    ui.horizontal(|ui| {
                        ui.label(
                            egui::RichText::new(format!("Total {} item", items.len()))
                                .font(bold_font(12.0))
                                .color(TEXT_SECONDARY),
                        );
                        ui.with_layout(egui::Layout::right_to_left(Align::Center), |ui| {
                            ui.label(
                                egui::RichText::new(format_bytes(total_bytes))
                                    .font(mono_font(12.5))
                                    .color(ACCENT_CYAN),
                            );
                        });
                    });
                });
            }

            ui.add_space(16.0);
            ui.with_layout(egui::Layout::right_to_left(Align::Center), |ui| {
                ui.spacing_mut().item_spacing.x = 10.0;
                let confirm_label = if is_single {
                    "Pindahkan ke Recycle Bin".to_owned()
                } else {
                    format!("Pindahkan {} Item ke Recycle Bin", items.len())
                };
                if ui
                    .add(
                        egui::Button::new(
                            egui::RichText::new(confirm_label)
                                .font(bold_font(12.5))
                                .color(BG_CANVAS),
                        )
                        .fill(STATUS_AMBER)
                        .stroke(Stroke::NONE)
                        .corner_radius(CornerRadius::same(8))
                        .min_size(vec2(190.0, 34.0)),
                    )
                    .clicked()
                {
                    confirmed = true;
                }
                if ui
                    .add(
                        egui::Button::new(
                            egui::RichText::new("Batal")
                                .font(bold_font(12.5))
                                .color(TEXT_PRIMARY),
                        )
                        .fill(BG_INSET)
                        .stroke(Stroke::new(1.0_f32, BORDER_SUBTLE))
                        .corner_radius(CornerRadius::same(8))
                        .min_size(vec2(86.0, 34.0)),
                    )
                    .clicked()
                {
                    cancelled = true;
                }
            });
        });

    if confirmed {
        pending.take()
    } else if cancelled {
        *pending = None;
        None
    } else {
        None
    }
}

fn subview_tab_btn(ui: &mut egui::Ui, label: &str, active: bool, accent: Color32) -> bool {
    let btn = egui::Button::new(
        egui::RichText::new(label)
            .font(bold_font(12.0))
            .color(if active { accent } else { TEXT_SECONDARY }),
    )
    .fill(if active {
        with_alpha(accent, 26)
    } else {
        BG_INSET
    })
    .stroke(Stroke::new(
        1.0_f32,
        if active {
            with_alpha(accent, 110)
        } else {
            BORDER_SUBTLE
        },
    ))
    .corner_radius(CornerRadius::same(8))
    .min_size(vec2(0.0, 30.0));
    let resp = ui.add(btn);
    if resp.hovered() {
        ui.ctx().set_cursor_icon(egui::CursorIcon::PointingHand);
    }
    resp.clicked()
}

fn badge(ui: &mut egui::Ui, text: &str, color: Color32) {
    egui::Frame::new()
        .fill(with_alpha(color, 24))
        .stroke(Stroke::new(1.0_f32, with_alpha(color, 85)))
        .corner_radius(CornerRadius::same(8))
        .inner_margin(Margin::symmetric(7, 1))
        .show(ui, |ui| {
            ui.label(egui::RichText::new(text).font(bold_font(9.5)).color(color));
        });
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn test_range_selection_skips_protected_items() {
        let mut selected = HashSet::new();
        let mut last_row = None;
        // Baris 1 dilindungi sehingga tidak ada di `selectable_rows`
        let selectable = vec![
            (0usize, r"d:\data\a.bin".to_owned()),
            (2usize, r"d:\data\c.bin".to_owned()),
            (3usize, r"d:\data\d.bin".to_owned()),
            (4usize, r"d:\data\e.bin".to_owned()),
        ];

        apply_selection_toggle(
            &mut selected,
            &mut last_row,
            &selectable,
            0,
            r"d:\data\a.bin",
            true,
            false,
        );
        assert_eq!(selected.len(), 1);
        assert_eq!(last_row, Some(0));

        // Shift+Klik baris 3 memilih baris 0, 2, 3 (melewati baris 1 yang dilindungi)
        apply_selection_toggle(
            &mut selected,
            &mut last_row,
            &selectable,
            3,
            r"d:\data\d.bin",
            true,
            true,
        );
        assert_eq!(selected.len(), 3);
        assert!(selected.contains(r"d:\data\a.bin"));
        assert!(selected.contains(r"d:\data\c.bin"));
        assert!(selected.contains(r"d:\data\d.bin"));
        assert!(!selected.contains(r"d:\data\e.bin"));

        // Shift+Klik uncheck baris 2 -> membersihkan rentang 2..=3
        apply_selection_toggle(
            &mut selected,
            &mut last_row,
            &selectable,
            2,
            r"d:\data\c.bin",
            false,
            true,
        );
        assert_eq!(selected.len(), 1);
        assert!(selected.contains(r"d:\data\a.bin"));
    }
}
