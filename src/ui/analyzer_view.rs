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
use crate::ui::treemap::{show_squarified_treemap, TreemapClick};
use eframe::egui::{
    self, vec2, Align, Color32, CornerRadius, Margin, Sense, Stroke, StrokeKind,
};
use std::path::PathBuf;

const MAX_RANKED_ROWS: usize = 100;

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
    StartScan(PathBuf),
    CancelScan,
    BrowsePath,
    OpenFolder(PathBuf),
    SelectInExplorer(PathBuf),
    SelectPreviewFile(PathBuf),
    RequestDelete(PendingAnalyzerDelete),
}

pub struct AnalyzerState {
    pub path_input: String,
    pub is_scanning: bool,
    pub active_progress: Option<ScanProgress>,
    pub result: Option<ScanResult>,
    /// Rantai indeks anak dari root menuju folder drill-down saat ini.
    pub nav_indices: Vec<usize>,
    pub sub_view: AnalyzerSubView,
    pub pending_delete: Option<PendingAnalyzerDelete>,
}

impl Default for AnalyzerState {
    fn default() -> Self {
        Self {
            path_input: r"C:\".to_owned(),
            is_scanning: false,
            active_progress: None,
            result: None,
            nav_indices: Vec::new(),
            sub_view: AnalyzerSubView::RankedChildren,
            pending_delete: None,
        }
    }
}

impl AnalyzerState {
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

        // Baris 1: Drive Pills Cepat
        ui.horizontal_wrapped(|ui| {
            ui.label(
                egui::RichText::new("Drive Cepat:")
                    .font(bold_font(12.0))
                    .color(TEXT_SECONDARY),
            );
            for drv in drives {
                let drv_root = drv.root_path.display().to_string();
                let is_selected = state.path_input.eq_ignore_ascii_case(&drv_root);
                let btn = egui::Button::new(
                    egui::RichText::new(format!("{} {}", drv.letter, drv.label))
                        .font(bold_font(11.5))
                        .color(if is_selected { ACCENT_CYAN } else { TEXT_PRIMARY }),
                )
                .fill(if is_selected {
                    with_alpha(ACCENT_CYAN, 26)
                } else {
                    BG_INSET
                })
                .stroke(Stroke::new(
                    1.0_f32,
                    if is_selected {
                        with_alpha(ACCENT_CYAN, 110)
                    } else {
                        BORDER_SUBTLE
                    },
                ))
                .corner_radius(CornerRadius::same(7));

                let resp = ui.add_enabled(!state.is_scanning, btn);
                if !state.is_scanning && resp.hovered() {
                    ui.ctx().set_cursor_icon(egui::CursorIcon::PointingHand);
                }
                if resp.clicked() {
                    state.path_input = drv_root;
                }
            }
        });

        ui.add_space(10.0);

        // Baris 2: Input Path Kustom + Browse + Tombol Pindai/Batal
        ui.horizontal(|ui| {
            let input_w = (ui.available_width() - 235.0).max(200.0);
            ui.add_enabled(
                !state.is_scanning,
                egui::TextEdit::singleline(&mut state.path_input)
                    .font(mono_font(12.5))
                    .desired_width(input_w)
                    .hint_text(r"Masukkan drive atau path folder, mis. C:\ atau F:\"),
            );

            if ui
                .add_enabled(
                    !state.is_scanning,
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
            } else {
                let can_scan = !state.path_input.trim().is_empty();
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
                    action = AnalyzerAction::StartScan(PathBuf::from(state.path_input.trim()));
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
                        ui.label(
                            egui::RichText::new("Memindai paralel (sparse-aware)...")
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

            // Kanan: Statistik folder saat ini + tombol Explorer
            ui.with_layout(egui::Layout::right_to_left(Align::Center), |ui| {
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
        if let Some(click) = show_squarified_treemap(ui, current_node, 330.0, selected_preview_norm)
        {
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
            let status_note = if result.was_cancelled {
                format!(
                    "Pemindaian dibatalkan sebagian ({:.1} dtk) • {} junction dilewati",
                    result.elapsed_secs, result.skipped_reparse
                )
            } else {
                format!(
                    "Selesai dalam {:.2} dtk • {} file, {} folder • {} junction dilewati",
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
                state.sub_view = AnalyzerSubView::RankedChildren;
            }
            if subview_tab_btn(
                ui,
                &large_label,
                state.sub_view == AnalyzerSubView::LargeFiles,
                STATUS_AMBER,
            ) {
                state.sub_view = AnalyzerSubView::LargeFiles;
            }
        });

        ui.add_space(12.0);

        match state.sub_view {
            AnalyzerSubView::RankedChildren => {
                if let Some((act, drill)) = show_ranked_children_list(
                    ui,
                    current_node,
                    whitelist,
                    selected_preview_norm,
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
                if let Some(a) =
                    show_large_files_panel(ui, &result.large_files, whitelist, selected_preview_norm)
                {
                    action = a;
                }
            }
        }
    });

    // Terapkan navigasi breadcrumb / drill-down setelah borrow `result` selesai
    if let Some(depth) = jump_to_depth {
        state.nav_indices.truncate(depth);
    } else if let Some(idx) = drill_into_idx {
        state.nav_indices.push(idx);
    }

    action
}

fn show_ranked_children_list(
    ui: &mut egui::Ui,
    parent: &DiskNode,
    whitelist: &[PathBuf],
    selected_preview_norm: Option<&str>,
) -> Option<(Option<AnalyzerAction>, Option<usize>)> {
    if parent.children.is_empty() {
        ui.label(
            egui::RichText::new("Tidak ada subfolder atau file di direktori ini.")
                .size(12.5)
                .color(TEXT_MUTED),
        );
        return None;
    }

    let mut action = None;
    let mut drill = None;
    let parent_total = parent.size_on_disk.max(1);
    let max_child = parent
        .children
        .first()
        .map(|c| c.size_on_disk)
        .unwrap_or(1)
        .max(1);

    for (idx, child) in parent.children.iter().take(MAX_RANKED_ROWS).enumerate() {
        let pct_parent = (child.size_on_disk as f64 / parent_total as f64) * 100.0;
        let bar_ratio = (child.size_on_disk as f64 / max_child as f64).clamp(0.0, 1.0) as f32;
        let safety = check_delete_safety(&child.path, whitelist);
        let can_delete = safety.is_allowed();
        let deny_reason = match safety {
            SafetyDecision::Allowed => None,
            SafetyDecision::DeniedProtected(r) | SafetyDecision::DeniedWhitelist(r) => Some(r),
            SafetyDecision::SkippedReparsePoint => Some("Reparse point / junction dilindungi.".to_owned()),
        };

        let is_selected = !child.is_dir
            && selected_preview_norm
                .map(|sel| normalize_windows_path(&child.path) == sel)
                .unwrap_or(false);
        let media_cat = if child.is_dir {
            None
        } else {
            Some(classify_extension(&child.path))
        };

        egui::Frame::new()
            .fill(if is_selected {
                with_alpha(ACCENT_CYAN, 18)
            } else {
                BG_INSET
            })
            .stroke(Stroke::new(
                1.0_f32,
                if is_selected {
                    with_alpha(ACCENT_CYAN, 130)
                } else {
                    BORDER_SUBTLE
                },
            ))
            .corner_radius(CornerRadius::same(9))
            .inner_margin(Margin::symmetric(12, 9))
            .show(ui, |ui| {
                ui.set_width(ui.available_width());
                ui.horizontal(|ui| {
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
                                        .color(if is_selected { ACCENT_CYAN } else { TEXT_PRIMARY }),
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

                        // Ranked horizontal bar
                        let bar_w = (ui.available_width() - 295.0).clamp(110.0, 420.0);
                        let (bar_rect, _) =
                            ui.allocate_exact_size(vec2(bar_w, 6.0), Sense::hover());
                        ui.painter()
                            .rect_filled(bar_rect, CornerRadius::same(3), BG_CARD);
                        let fill_w = (bar_rect.width() * bar_ratio).max(if child.size_on_disk > 0 {
                            3.0
                        } else {
                            0.0
                        });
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
                        let rb_btn = egui::Button::new(
                            egui::RichText::new("Recycle Bin")
                                .size(11.0)
                                .color(if can_delete { STATUS_ROSE } else { TEXT_MUTED }),
                        )
                        .fill(if can_delete {
                            with_alpha(STATUS_ROSE, 18)
                        } else {
                            BG_CARD
                        })
                        .stroke(Stroke::new(
                            1.0_f32,
                            if can_delete {
                                with_alpha(STATUS_ROSE, 80)
                            } else {
                                BORDER_SUBTLE
                            },
                        ))
                        .corner_radius(CornerRadius::same(6))
                        .min_size(vec2(76.0, 26.0));
                        let mut rb_resp = ui.add_enabled(can_delete, rb_btn);
                        if let Some(reason) = deny_reason {
                            rb_resp = rb_resp.on_disabled_hover_text(reason);
                        } else if rb_resp.hovered() {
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

fn show_large_files_panel(
    ui: &mut egui::Ui,
    large_files: &[LargeFileEntry],
    whitelist: &[PathBuf],
    selected_preview_norm: Option<&str>,
) -> Option<AnalyzerAction> {
    if large_files.is_empty() {
        ui.label(
            egui::RichText::new("Tidak ditemukan file dengan ukuran fisik di atas 250 MB pada hasil scan ini.")
                .size(12.5)
                .color(TEXT_MUTED),
        );
        return None;
    }

    let mut action = None;
    let max_size = large_files[0].size_on_disk.max(1);

    for file in large_files {
        let ratio = (file.size_on_disk as f64 / max_size as f64).clamp(0.0, 1.0) as f32;
        let safety = check_delete_safety(&file.path, whitelist);
        let can_delete = safety.is_allowed();
        let deny_reason = match safety {
            SafetyDecision::Allowed => None,
            SafetyDecision::DeniedProtected(r) | SafetyDecision::DeniedWhitelist(r) => Some(r),
            SafetyDecision::SkippedReparsePoint => Some("Reparse point / junction dilindungi.".to_owned()),
        };

        let is_selected = selected_preview_norm
            .map(|sel| normalize_windows_path(&file.path) == sel)
            .unwrap_or(false);
        let media_cat = classify_extension(&file.path);

        egui::Frame::new()
            .fill(if is_selected {
                with_alpha(ACCENT_CYAN, 18)
            } else {
                BG_INSET
            })
            .stroke(Stroke::new(
                1.0_f32,
                if is_selected {
                    with_alpha(ACCENT_CYAN, 130)
                } else {
                    BORDER_SUBTLE
                },
            ))
            .corner_radius(CornerRadius::same(9))
            .inner_margin(Margin::symmetric(12, 9))
            .show(ui, |ui| {
                ui.set_width(ui.available_width());
                ui.horizontal(|ui| {
                    ui.vertical(|ui| {
                        ui.spacing_mut().item_spacing.y = 3.0;
                        ui.horizontal(|ui| {
                            let name_resp = ui.add(
                                egui::Label::new(
                                    egui::RichText::new(&file.name)
                                        .font(bold_font(12.5))
                                        .color(if is_selected { ACCENT_CYAN } else { TEXT_PRIMARY }),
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
                        let fill_rect = egui::Rect::from_min_size(
                            bar_rect.min,
                            vec2((bar_rect.width() * ratio).max(3.0), bar_rect.height()),
                        );
                        ui.painter().rect_filled(
                            fill_rect,
                            CornerRadius::same(3),
                            if file.is_sparse { STATUS_AMBER } else { STATUS_ROSE },
                        );
                    });

                    ui.with_layout(egui::Layout::right_to_left(Align::Center), |ui| {
                        ui.spacing_mut().item_spacing.x = 6.0;

                        let rb_btn = egui::Button::new(
                            egui::RichText::new("Recycle Bin")
                                .size(11.0)
                                .color(if can_delete { STATUS_ROSE } else { TEXT_MUTED }),
                        )
                        .fill(if can_delete {
                            with_alpha(STATUS_ROSE, 18)
                        } else {
                            BG_CARD
                        })
                        .stroke(Stroke::new(
                            1.0_f32,
                            if can_delete {
                                with_alpha(STATUS_ROSE, 80)
                            } else {
                                BORDER_SUBTLE
                            },
                        ))
                        .corner_radius(CornerRadius::same(6))
                        .min_size(vec2(76.0, 26.0));
                        let mut rb_resp = ui.add_enabled(can_delete, rb_btn);
                        if let Some(reason) = deny_reason {
                            rb_resp = rb_resp.on_disabled_hover_text(reason);
                        } else if rb_resp.hovered() {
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

/// Modal konfirmasi pemindahan 1 item dari Analisis Disk ke Recycle Bin.
pub fn show_analyzer_delete_modal(
    ctx: &egui::Context,
    pending: &mut Option<PendingAnalyzerDelete>,
) -> Option<PendingAnalyzerDelete> {
    let item = pending.as_ref()?;
    let mut confirmed = false;
    let mut cancelled = false;

    egui::Window::new("rapidisk_analyzer_delete_modal")
        .title_bar(false)
        .collapsible(false)
        .resizable(false)
        .anchor(egui::Align2::CENTER_CENTER, vec2(0.0, 0.0))
        .default_width(460.0)
        .max_width(460.0)
        .frame(
            egui::Frame::new()
                .fill(BG_CARD)
                .stroke(Stroke::new(1.0_f32, with_alpha(STATUS_AMBER, 130)))
                .corner_radius(CornerRadius::same(14))
                .inner_margin(Margin::same(20)),
        )
        .show(ctx, |ui| {
            ui.set_width(460.0);
            ui.horizontal(|ui| {
                let (ic, _) = ui.allocate_exact_size(vec2(20.0, 20.0), Sense::hover());
                paint_icon(ui.painter(), ic, IconKind::Trash, STATUS_AMBER);
                ui.label(
                    egui::RichText::new("Pindahkan ke Recycle Bin?")
                        .font(bold_font(16.0))
                        .color(TEXT_PRIMARY),
                );
            });
            ui.add_space(8.0);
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

            ui.add_space(16.0);
            ui.with_layout(egui::Layout::right_to_left(Align::Center), |ui| {
                ui.spacing_mut().item_spacing.x = 10.0;
                if ui
                    .add(
                        egui::Button::new(
                            egui::RichText::new("Pindahkan ke Recycle Bin")
                                .font(bold_font(12.5))
                                .color(BG_CANVAS),
                        )
                        .fill(STATUS_AMBER)
                        .stroke(Stroke::NONE)
                        .corner_radius(CornerRadius::same(8))
                        .min_size(vec2(180.0, 34.0)),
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
