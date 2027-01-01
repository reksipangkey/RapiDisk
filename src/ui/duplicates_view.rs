use crate::core::drives::DriveInfo;
use crate::core::duplicates::{
    compute_smart_selection, format_modified_secs, DupCategoryFilter, DupDeleteMode,
    DupMinSizePreset, DuplicatePhase, DuplicateScanProgress, DuplicateScanResult, SmartSelectRule,
};
use crate::core::format::{format_bytes, format_count};
use crate::core::safety::normalize_windows_path;
use crate::ui::icons::{paint_icon, IconKind};
use crate::ui::theme::{
    bold_font, card_frame, inset_frame, mono_font, with_alpha, ACCENT_CYAN, BG_CANVAS, BG_CARD,
    BG_INSET, BG_SIDEBAR, BORDER_SUBTLE, STATUS_AMBER, STATUS_EMERALD, STATUS_ROSE, TEXT_MUTED,
    TEXT_PRIMARY, TEXT_SECONDARY,
};
use eframe::egui::{
    self, pos2, vec2, Align, Align2, Color32, CornerRadius, Margin, Sense, Stroke, StrokeKind,
};
use std::collections::HashSet;
use std::path::PathBuf;
use std::time::Duration;

const GROUPS_PAGE_SIZE: usize = 50;

pub enum DuplicatesAction {
    None,
    BrowseAddFolder,
    StartScan,
    CancelScan,
    SelectPreviewFile(PathBuf),
    SelectInExplorer(PathBuf),
    RequestDelete,
}

pub struct DuplicatesUiState {
    pub roots: Vec<PathBuf>,
    pub min_size_preset: DupMinSizePreset,
    pub category: DupCategoryFilter,
    pub skip_system_and_whitelist: bool,
    pub skip_dev_folders: bool,
    pub delete_mode: DupDeleteMode,
    pub is_scanning: bool,
    pub is_deleting: bool,
    pub active_progress: Option<DuplicateScanProgress>,
    pub result: Option<DuplicateScanResult>,
    pub selected_paths: HashSet<String>,
    pub search_query: String,
    pub display_group_limit: usize,
    pub focused_row: Option<usize>,
    pub last_selected_row: Option<usize>,
    pub scroll_to_focused: bool,
    pub confirm_modal_open: bool,
    pub confirm_danger_checked: bool,
}

impl Default for DuplicatesUiState {
    fn default() -> Self {
        Self {
            roots: Vec::new(),
            min_size_preset: DupMinSizePreset::Kb100,
            category: DupCategoryFilter::All,
            skip_system_and_whitelist: true,
            skip_dev_folders: true,
            delete_mode: DupDeleteMode::RecycleBin,
            is_scanning: false,
            is_deleting: false,
            active_progress: None,
            result: None,
            selected_paths: HashSet::new(),
            search_query: String::new(),
            display_group_limit: GROUPS_PAGE_SIZE,
            focused_row: None,
            last_selected_row: None,
            scroll_to_focused: false,
            confirm_modal_open: false,
            confirm_danger_checked: false,
        }
    }
}

impl DuplicatesUiState {
    pub fn is_busy(&self) -> bool {
        self.is_scanning || self.is_deleting
    }

    pub fn add_roots(&mut self, paths: impl IntoIterator<Item = PathBuf>) -> usize {
        let mut added = 0usize;
        for raw in paths {
            let dir = if raw.is_file() {
                match raw.parent() {
                    Some(p) => p.to_path_buf(),
                    None => continue,
                }
            } else {
                raw
            };
            if !dir.exists() || !dir.is_dir() {
                continue;
            }
            let norm = normalize_windows_path(&dir);
            if norm.is_empty()
                || self
                    .roots
                    .iter()
                    .any(|r| normalize_windows_path(r) == norm)
            {
                continue;
            }
            self.roots.push(dir);
            added += 1;
        }
        added
    }

    pub fn toggle_drive_root(&mut self, root: PathBuf) {
        let norm = normalize_windows_path(&root);
        if let Some(pos) = self
            .roots
            .iter()
            .position(|r| normalize_windows_path(r) == norm)
        {
            self.roots.remove(pos);
        } else {
            self.roots.push(root);
        }
    }

    pub fn apply_smart_select(&mut self, rule: SmartSelectRule) {
        if let Some(res) = &self.result {
            self.selected_paths = compute_smart_selection(&res.groups, rule);
        }
    }

    pub fn clear_selection(&mut self) {
        self.selected_paths.clear();
        self.last_selected_row = None;
    }

    /// `Ctrl+A` aman di File Duplikat: bila sudah ada pilihan -> batal pilih semua;
    /// bila belum ada pilihan -> jalankan Smart Select (pertahankan 1 salinan tertua di tiap grup).
    pub fn toggle_select_all_safe(&mut self) {
        if !self.selected_paths.is_empty() {
            self.clear_selection();
        } else {
            self.apply_smart_select(SmartSelectRule::KeepOldest);
        }
    }

    /// Seleksi rentang `Shift+Klik` / `Shift+↑/↓` dengan melewati file terlindungi guardrail.
    pub fn apply_shift_range_selection(&mut self, anchor: usize, target: usize) {
        let rows = self.visible_file_rows();
        if rows.is_empty() {
            return;
        }
        let lo = anchor.min(target).min(rows.len() - 1);
        let hi = anchor.max(target).min(rows.len() - 1);
        for (_, norm, is_protected) in &rows[lo..=hi] {
            if !*is_protected {
                self.selected_paths.insert(norm.clone());
            }
        }
        self.last_selected_row = Some(target.min(rows.len() - 1));
    }

    /// Mengembalikan `(jumlah_file_terpilih, total_bytes_terpilih, jumlah_grup_yang_semua_salinannya_dicentang)`.
    pub fn selected_summary(&self) -> (usize, u64, usize) {
        let Some(res) = &self.result else {
            return (0, 0, 0);
        };
        let mut count = 0usize;
        let mut bytes = 0u64;
        let mut full_groups = 0usize;
        for g in &res.groups {
            let mut in_group = 0usize;
            for f in &g.files {
                if self.selected_paths.contains(&f.norm_path) {
                    count += 1;
                    bytes = bytes.saturating_add(f.size_bytes);
                    in_group += 1;
                }
            }
            if !g.files.is_empty() && in_group == g.files.len() {
                full_groups += 1;
            }
        }
        (count, bytes, full_groups)
    }

    pub fn selected_items_for_delete(&self) -> Vec<(PathBuf, u64)> {
        let Some(res) = &self.result else {
            return Vec::new();
        };
        let mut out = Vec::new();
        for g in &res.groups {
            for f in &g.files {
                if !f.is_protected && self.selected_paths.contains(&f.norm_path) {
                    out.push((f.path.clone(), f.size_bytes));
                }
            }
        }
        out
    }

    pub fn current_previewable_files(&self) -> Vec<PathBuf> {
        self.visible_file_rows()
            .into_iter()
            .map(|(p, _, _)| p)
            .collect()
    }

    /// Daftar datar `(path, norm_path, is_protected)` untuk seluruh baris file yang tampil saat ini
    /// (mengikuti filter pencarian & batas paginasi grup).
    pub fn visible_file_rows(&self) -> Vec<(PathBuf, String, bool)> {
        let Some(res) = &self.result else {
            return Vec::new();
        };
        let q = self.search_query.trim().to_ascii_lowercase();
        let mut out = Vec::new();
        let mut shown = 0usize;
        for g in &res.groups {
            if !q.is_empty()
                && !g.files.iter().any(|f| {
                    f.name.to_ascii_lowercase().contains(&q)
                        || f.dir_display.to_ascii_lowercase().contains(&q)
                })
            {
                continue;
            }
            if shown >= self.display_group_limit {
                break;
            }
            shown += 1;
            for f in &g.files {
                out.push((f.path.clone(), f.norm_path.clone(), f.is_protected));
            }
        }
        out
    }

    pub fn visible_row_count(&self) -> usize {
        self.visible_file_rows().len()
    }

    pub fn visible_row_info(&self, flat_idx: usize) -> Option<(PathBuf, String, bool)> {
        self.visible_file_rows().into_iter().nth(flat_idx)
    }

    pub fn find_visible_row_by_norm(&self, target_norm: &str) -> Option<usize> {
        self.visible_file_rows()
            .iter()
            .position(|(_, norm, _)| norm == target_norm)
    }

    pub fn toggle_row_selection(&mut self, flat_idx: usize, shift: bool) -> Result<(), String> {
        let Some((_, norm, is_protected)) = self.visible_row_info(flat_idx) else {
            return Ok(());
        };
        if is_protected {
            return Err("File ini dilindungi guardrail sistem atau Whitelist.".to_owned());
        }
        if shift {
            if let Some(anchor) = self.last_selected_row {
                self.apply_shift_range_selection(anchor, flat_idx);
                return Ok(());
            }
        }
        if !self.selected_paths.remove(&norm) {
            self.selected_paths.insert(norm);
        }
        self.last_selected_row = Some(flat_idx);
        Ok(())
    }

    pub fn clamp_focus(&mut self) {
        let total = self.visible_row_count();
        if total == 0 {
            self.focused_row = None;
        } else if let Some(idx) = self.focused_row {
            if idx >= total {
                self.focused_row = Some(total - 1);
            }
        }
    }

    pub fn wasted_bytes(&self) -> u64 {
        self.result.as_ref().map(|r| r.total_wasted_bytes).unwrap_or(0)
    }
}

pub fn show_duplicates_view(
    ui: &mut egui::Ui,
    state: &mut DuplicatesUiState,
    drives: &[DriveInfo],
    selected_preview_norm: Option<&str>,
    is_dragging_files: bool,
) -> DuplicatesAction {
    let mut action = DuplicatesAction::None;
    let is_busy = state.is_busy();

    if state.is_scanning {
        ui.ctx().request_repaint_after(Duration::from_millis(80));
    }

    // 1. Kartu Pemilihan Lokasi & Filter Scan
    card_frame().show(ui, |ui| {
        ui.set_width(ui.available_width());

        // Baris 1: Drive Pills Multi-Toggle + Tambah Folder
        ui.horizontal_wrapped(|ui| {
            ui.spacing_mut().item_spacing.x = 6.0;
            ui.spacing_mut().item_spacing.y = 6.0;
            ui.label(
                egui::RichText::new("Lokasi Pindai:")
                    .font(bold_font(12.0))
                    .color(TEXT_SECONDARY),
            );

            for drv in drives {
                let drv_norm = normalize_windows_path(&drv.root_path);
                let is_on = state
                    .roots
                    .iter()
                    .any(|r| normalize_windows_path(r) == drv_norm);
                let label = format!("{} {}", drv.letter, drv.label);
                let btn = egui::Button::new(
                    egui::RichText::new(label)
                        .font(bold_font(11.5))
                        .color(if is_on { ACCENT_CYAN } else { TEXT_PRIMARY }),
                )
                .fill(if is_on {
                    with_alpha(ACCENT_CYAN, 26)
                } else {
                    BG_INSET
                })
                .stroke(Stroke::new(
                    1.0_f32,
                    if is_on {
                        with_alpha(ACCENT_CYAN, 115)
                    } else {
                        BORDER_SUBTLE
                    },
                ))
                .corner_radius(CornerRadius::same(7));
                let resp = ui.add_enabled(!is_busy, btn);
                if !is_busy && resp.hovered() {
                    ui.ctx().set_cursor_icon(egui::CursorIcon::PointingHand);
                }
                if resp.clicked() {
                    state.toggle_drive_root(drv.root_path.clone());
                }
            }

            let add_btn = egui::Button::new(
                egui::RichText::new("+ Tambah Folder")
                    .font(bold_font(11.5))
                    .color(STATUS_EMERALD),
            )
            .fill(with_alpha(STATUS_EMERALD, 20))
            .stroke(Stroke::new(1.0_f32, with_alpha(STATUS_EMERALD, 90)))
            .corner_radius(CornerRadius::same(7));
            let add_resp = ui.add_enabled(!is_busy, add_btn);
            if !is_busy && add_resp.hovered() {
                ui.ctx().set_cursor_icon(egui::CursorIcon::PointingHand);
            }
            if add_resp.clicked() {
                action = DuplicatesAction::BrowseAddFolder;
            }
        });

        ui.add_space(8.0);

        // Baris 2: Daftar Chip Lokasi Aktif + Drop Zone Hint
        let drop_stroke = if is_dragging_files && !is_busy {
            Stroke::new(1.5_f32, ACCENT_CYAN)
        } else {
            Stroke::new(1.0_f32, BORDER_SUBTLE)
        };
        let drop_fill = if is_dragging_files && !is_busy {
            with_alpha(ACCENT_CYAN, 18)
        } else {
            BG_INSET
        };

        egui::Frame::new()
            .fill(drop_fill)
            .stroke(drop_stroke)
            .corner_radius(CornerRadius::same(8))
            .inner_margin(Margin::symmetric(10, 8))
            .show(ui, |ui| {
                ui.set_width(ui.available_width());
                if state.roots.is_empty() {
                    ui.label(
                        egui::RichText::new(if is_dragging_files {
                            "Lepaskan folder di sini untuk menambahkannya ke target pindai duplikat..."
                        } else {
                            "Belum ada folder dipilih — klik Drive di atas, klik \"+ Tambah Folder\", atau seret folder dari Explorer ke sini."
                        })
                        .size(11.5)
                        .color(if is_dragging_files {
                            ACCENT_CYAN
                        } else {
                            TEXT_MUTED
                        }),
                    );
                } else {
                    let mut remove_idx: Option<usize> = None;
                    ui.horizontal_wrapped(|ui| {
                        ui.spacing_mut().item_spacing.x = 6.0;
                        ui.spacing_mut().item_spacing.y = 6.0;
                        for (idx, root) in state.roots.iter().enumerate() {
                            egui::Frame::new()
                                .fill(BG_CARD)
                                .stroke(Stroke::new(1.0_f32, with_alpha(ACCENT_CYAN, 80)))
                                .corner_radius(CornerRadius::same(6))
                                .inner_margin(Margin::symmetric(8, 3))
                                .show(ui, |ui| {
                                    ui.horizontal(|ui| {
                                        ui.spacing_mut().item_spacing.x = 5.0;
                                        ui.label(
                                            egui::RichText::new(root.display().to_string())
                                                .font(mono_font(11.0))
                                                .color(TEXT_PRIMARY),
                                        );
                                        if !is_busy {
                                            let rm = ui.add(
                                                egui::Button::new(
                                                    egui::RichText::new("×")
                                                        .font(bold_font(11.0))
                                                        .color(TEXT_SECONDARY),
                                                )
                                                .fill(Color32::TRANSPARENT)
                                                .stroke(Stroke::NONE)
                                                .min_size(vec2(16.0, 16.0)),
                                            );
                                            if rm.hovered() {
                                                ui.ctx().set_cursor_icon(
                                                    egui::CursorIcon::PointingHand,
                                                );
                                            }
                                            if rm.clicked() {
                                                remove_idx = Some(idx);
                                            }
                                        }
                                    });
                                });
                        }
                        if !is_busy && state.roots.len() > 1 {
                            let clr = ui.add(
                                egui::Button::new(
                                    egui::RichText::new("Kosongkan").size(11.0).color(STATUS_ROSE),
                                )
                                .fill(Color32::TRANSPARENT)
                                .stroke(Stroke::NONE),
                            );
                            if clr.hovered() {
                                ui.ctx().set_cursor_icon(egui::CursorIcon::PointingHand);
                            }
                            if clr.clicked() {
                                state.roots.clear();
                            }
                        }
                    });
                    if let Some(idx) = remove_idx {
                        if idx < state.roots.len() {
                            state.roots.remove(idx);
                        }
                    }
                }
            });

        ui.add_space(10.0);

        // Baris 3: Filter Ukuran Min & Kategori
        ui.horizontal_wrapped(|ui| {
            ui.spacing_mut().item_spacing.x = 6.0;
            ui.spacing_mut().item_spacing.y = 6.0;
            ui.label(
                egui::RichText::new("Ukuran Min:")
                    .font(bold_font(11.5))
                    .color(TEXT_SECONDARY),
            );
            for preset in DupMinSizePreset::ALL {
                let active = state.min_size_preset == preset;
                if filter_pill(ui, preset.label(), active, ACCENT_CYAN, !is_busy) {
                    state.min_size_preset = preset;
                }
            }

            ui.add_space(10.0);
            ui.label(
                egui::RichText::new("Kategori:")
                    .font(bold_font(11.5))
                    .color(TEXT_SECONDARY),
            );
            for cat in DupCategoryFilter::ALL {
                let active = state.category == cat;
                if filter_pill(ui, cat.label(), active, STATUS_EMERALD, !is_busy) {
                    state.category = cat;
                }
            }
        });

        ui.add_space(10.0);

        // Baris 4: Opsi Proteksi + Lewati Folder Dev + Tombol Pindai / Batal
        ui.horizontal(|ui| {
            let mut skip_sys = state.skip_system_and_whitelist;
            if ui
                .add_enabled(
                    !is_busy,
                    egui::Checkbox::new(
                        &mut skip_sys,
                        egui::RichText::new("Lewati folder sistem & Whitelist")
                            .size(11.5)
                            .color(TEXT_SECONDARY),
                    ),
                )
                .changed()
            {
                state.skip_system_and_whitelist = skip_sys;
            }

            let mut skip_dev = state.skip_dev_folders;
            if ui
                .add_enabled(
                    !is_busy,
                    egui::Checkbox::new(
                        &mut skip_dev,
                        egui::RichText::new("Lewati folder dev (node_modules, .git, target, .venv)")
                            .size(11.5)
                            .color(TEXT_SECONDARY),
                    ),
                )
                .on_hover_text(
                    "Mempercepat scan drastis pada drive kerja dengan melewati direktori dependensi/build.",
                )
                .changed()
            {
                state.skip_dev_folders = skip_dev;
            }

            ui.with_layout(egui::Layout::right_to_left(Align::Center), |ui| {
                if state.is_scanning {
                    let cancel_btn = egui::Button::new(
                        egui::RichText::new("Batalkan Scan")
                            .font(bold_font(12.5))
                            .color(TEXT_PRIMARY),
                    )
                    .fill(STATUS_ROSE)
                    .stroke(Stroke::NONE)
                    .corner_radius(CornerRadius::same(8))
                    .min_size(vec2(142.0, 34.0));
                    let resp = ui.add(cancel_btn);
                    if resp.hovered() {
                        ui.ctx().set_cursor_icon(egui::CursorIcon::PointingHand);
                    }
                    if resp.clicked() {
                        action = DuplicatesAction::CancelScan;
                    }
                } else {
                    let can_start = !is_busy && !state.roots.is_empty();
                    let start_btn = egui::Button::new(
                        egui::RichText::new("Pindai Duplikat")
                            .font(bold_font(12.5))
                            .color(if can_start { BG_CANVAS } else { TEXT_MUTED }),
                    )
                    .fill(if can_start { ACCENT_CYAN } else { BG_INSET })
                    .stroke(Stroke::NONE)
                    .corner_radius(CornerRadius::same(8))
                    .min_size(vec2(150.0, 34.0));
                    let resp = ui.add_enabled(can_start, start_btn);
                    if can_start && resp.hovered() {
                        ui.ctx().set_cursor_icon(egui::CursorIcon::PointingHand);
                    }
                    if resp.clicked() {
                        action = DuplicatesAction::StartScan;
                    }
                }
            });
        });

        // Progres Live 3-Tahap
        if state.is_scanning {
            ui.add_space(10.0);
            if let Some(prog) = &state.active_progress {
                let snap = prog.snapshot();
                inset_frame().show(ui, |ui| {
                    ui.set_width(ui.available_width());
                    let phase_text = if snap.is_cancelled {
                        "Membatalkan pemindaian duplikat..."
                    } else {
                        snap.phase.label()
                    };
                    let (frac, bar_color) = match snap.phase {
                        DuplicatePhase::Enumerating => (0.18, ACCENT_CYAN),
                        DuplicatePhase::PreHashing => {
                            let p = if snap.hashed_total > 0 {
                                (snap.hashed_done as f32 / snap.hashed_total as f32).clamp(0.0, 1.0)
                            } else {
                                0.0
                            };
                            (0.20 + p * 0.35, ACCENT_CYAN)
                        }
                        DuplicatePhase::FullHashing => {
                            let p = if snap.hashed_total > 0 {
                                (snap.hashed_done as f32 / snap.hashed_total as f32).clamp(0.0, 1.0)
                            } else {
                                0.0
                            };
                            (0.55 + p * 0.44, STATUS_EMERALD)
                        }
                        DuplicatePhase::Done => (1.0, STATUS_EMERALD),
                    };

                    ui.horizontal(|ui| {
                        ui.spinner();
                        ui.label(
                            egui::RichText::new(phase_text)
                                .font(bold_font(12.0))
                                .color(TEXT_PRIMARY),
                        );
                        ui.with_layout(egui::Layout::right_to_left(Align::Center), |ui| {
                            let stat = match snap.phase {
                                DuplicatePhase::Enumerating => {
                                    format!("{} file dipindai", format_count(snap.files_scanned))
                                }
                                DuplicatePhase::PreHashing => {
                                    format!(
                                        "{} / {} kandidat ukuran • {} dibaca",
                                        format_count(snap.hashed_done),
                                        format_count(snap.size_candidates.max(snap.hashed_total)),
                                        format_bytes(snap.bytes_hashed)
                                    )
                                }
                                DuplicatePhase::FullHashing => {
                                    format!(
                                        "{} / {} kandidat SHA-256 • {} dibaca",
                                        format_count(snap.hashed_done),
                                        format_count(snap.hashed_total),
                                        format_bytes(snap.bytes_hashed)
                                    )
                                }
                                DuplicatePhase::Done => "Menyusun grup...".to_owned(),
                            };
                            ui.label(
                                egui::RichText::new(stat)
                                    .font(mono_font(11.0))
                                    .color(bar_color),
                            );
                        });
                    });
                    ui.add_space(6.0);
                    paint_progress_bar(ui, frac, bar_color);
                });
            }
        }
    });

    ui.add_space(14.0);

    // 2. Empty State (belum pernah scan)
    let Some(res) = state.result.as_ref() else {
        card_frame().show(ui, |ui| {
            ui.set_width(ui.available_width());
            ui.vertical_centered(|ui| {
                ui.add_space(30.0);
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
                paint_icon(
                    ui.painter(),
                    ic_box.shrink(12.0),
                    IconKind::Duplicates,
                    ACCENT_CYAN,
                );
                ui.add_space(12.0);
                ui.label(
                    egui::RichText::new("Analisa File Duplikat Akurat 100% (SHA-256)")
                        .font(bold_font(16.0))
                        .color(TEXT_PRIMARY),
                );
                ui.label(
                    egui::RichText::new(
                        "Pilih satu atau beberapa folder/drive di atas lalu klik \"Pindai Duplikat\".\n\
                         Pipeline 3-tahap (Ukuran → Pre-Hash 64 KB → Full SHA-256) menemukan duplikat identik \
                         secara cepat sambil melewati hardlink NTFS secara otomatis.",
                    )
                    .size(12.5)
                    .color(TEXT_SECONDARY),
                );
                ui.add_space(30.0);
            });
        });
        return action;
    };

    // 3. Ringkasan KPI Hasil Scan
    let total_groups = res.groups.len();
    let total_dup_files = res.total_duplicate_files;
    let total_wasted = res.total_wasted_bytes;
    let total_scanned = res.total_files_scanned;
    let hardlinks_skipped = res.hardlinks_skipped;
    let skipped_inaccessible = res.skipped_inaccessible;
    let elapsed_secs = res.elapsed_secs;

    let scanned_sub = if skipped_inaccessible > 0 {
        format!(
            "Selesai dalam {elapsed_secs:.2} dtk • {} tak terjangkau dilewati",
            format_count(skipped_inaccessible)
        )
    } else {
        format!("Selesai dalam {elapsed_secs:.2} dtk (3-tahap SHA-256)")
    };

    ui.columns(3, |cols| {
        kpi_card(
            &mut cols[0],
            "Potensi Ruang Dihemat",
            &format_bytes(total_wasted),
            &format!(
                "{} grup • {} total salinan",
                format_count(total_groups as u64),
                format_count(total_dup_files as u64)
            ),
            if total_wasted > 0 {
                STATUS_AMBER
            } else {
                STATUS_EMERALD
            },
        );
        kpi_card(
            &mut cols[1],
            "Total File Diperiksa",
            &format_count(total_scanned),
            &scanned_sub,
            ACCENT_CYAN,
        );
        kpi_card(
            &mut cols[2],
            "Hardlink NTFS Dilewati",
            &format_count(hardlinks_skipped),
            "Tautan inode identik tidak dianggap boros ruang",
            STATUS_EMERALD,
        );
    });

    ui.add_space(12.0);

    if total_groups == 0 {
        card_frame().show(ui, |ui| {
            ui.set_width(ui.available_width());
            ui.vertical_centered(|ui| {
                ui.add_space(22.0);
                ui.label(
                    egui::RichText::new("Tidak Ditemukan File Duplikat!")
                        .font(bold_font(15.5))
                        .color(STATUS_EMERALD),
                );
                ui.label(
                    egui::RichText::new(
                        "Seluruh file pada lokasi & filter yang dipilih unik (atau sudah selesai dibersihkan).",
                    )
                    .size(12.5)
                    .color(TEXT_SECONDARY),
                );
                ui.add_space(22.0);
            });
        });
        return action;
    }

    // 4. Toolbar Smart Auto-Select + Pencarian Grup
    let mut smart_rule_clicked: Option<SmartSelectRule> = None;
    let mut clear_sel_clicked = false;

    card_frame().show(ui, |ui| {
        ui.set_width(ui.available_width());

        ui.horizontal_wrapped(|ui| {
            ui.spacing_mut().item_spacing.x = 6.0;
            ui.spacing_mut().item_spacing.y = 6.0;
            ui.label(
                egui::RichText::new("Smart Auto-Select:")
                    .font(bold_font(11.5))
                    .color(ACCENT_CYAN),
            );
            if smart_btn(
                ui,
                "Pertahankan Terlama",
                "Pilih semua salinan lebih baru, wajib sisakan 1 salinan tertua di tiap grup",
                !is_busy,
            ) {
                smart_rule_clicked = Some(SmartSelectRule::KeepOldest);
            }
            if smart_btn(
                ui,
                "Pertahankan Terbaru",
                "Pilih semua salinan lebih lama, wajib sisakan 1 salinan terbaru di tiap grup",
                !is_busy,
            ) {
                smart_rule_clicked = Some(SmartSelectRule::KeepNewest);
            }
            if smart_btn(
                ui,
                "Pertahankan Path Terpendek",
                "Pertahankan salinan di folder paling utama/pendek, pilih salinan di subfolder dalam",
                !is_busy,
            ) {
                smart_rule_clicked = Some(SmartSelectRule::KeepShortestPath);
            }
            if !state.selected_paths.is_empty() {
                let clr_btn = egui::Button::new(
                    egui::RichText::new("Batal Pilih Semua")
                        .size(11.5)
                        .color(TEXT_SECONDARY),
                )
                .fill(BG_INSET)
                .stroke(Stroke::new(1.0_f32, BORDER_SUBTLE))
                .corner_radius(CornerRadius::same(7));
                let r = ui.add_enabled(!is_busy, clr_btn);
                if !is_busy && r.hovered() {
                    ui.ctx().set_cursor_icon(egui::CursorIcon::PointingHand);
                }
                if r.clicked() {
                    clear_sel_clicked = true;
                }
            }
        });

        ui.add_space(8.0);

        // Baris pencarian grup
        let mut search_changed = false;
        ui.horizontal(|ui| {
            let input_w = (ui.available_width() - 90.0).max(160.0);
            if ui
                .add(
                    egui::TextEdit::singleline(&mut state.search_query)
                        .desired_width(input_w)
                        .hint_text("Saring grup berdasarkan nama file atau folder..."),
                )
                .changed()
            {
                search_changed = true;
            }
            if !state.search_query.is_empty()
                && ui
                    .add(
                        egui::Button::new(egui::RichText::new("Reset").size(11.5))
                            .fill(BG_INSET)
                            .stroke(Stroke::new(1.0_f32, BORDER_SUBTLE))
                            .corner_radius(CornerRadius::same(7)),
                    )
                    .clicked()
            {
                state.search_query.clear();
                search_changed = true;
            }
        });
        if search_changed {
            state.focused_row = None;
        }
    });

    if let Some(rule) = smart_rule_clicked {
        state.apply_smart_select(rule);
    }
    if clear_sel_clicked {
        state.clear_selection();
    }

    ui.add_space(12.0);

    // 5. Daftar Grup Duplikat (Paginasi 50 grup)
    let query_lower = state.search_query.trim().to_ascii_lowercase();
    let shift_held = ui.input(|i| i.modifiers.shift);
    let mut toggle_events: Vec<(usize, String, bool)> = Vec::new();
    let mut clicked_focus_row: Option<usize> = None;
    let mut scrolled_focus = false;
    let mut total_matched_groups = 0usize;
    let mut shown_groups = 0usize;
    let mut flat_row_idx = 0usize;

    if let Some(res) = state.result.as_ref() {
        for group in &res.groups {
            if !query_lower.is_empty()
                && !group.files.iter().any(|f| {
                    f.name.to_ascii_lowercase().contains(&query_lower)
                        || f.dir_display.to_ascii_lowercase().contains(&query_lower)
                })
            {
                continue;
            }
            total_matched_groups += 1;
            if shown_groups >= state.display_group_limit {
                continue;
            }
            shown_groups += 1;

            let selected_in_group = group
                .files
                .iter()
                .filter(|f| state.selected_paths.contains(&f.norm_path))
                .count();
            let all_selected_danger =
                !group.files.is_empty() && selected_in_group == group.files.len();

            let card_border = if all_selected_danger {
                Stroke::new(1.2_f32, STATUS_ROSE)
            } else {
                Stroke::new(1.0_f32, BORDER_SUBTLE)
            };

            egui::Frame::new()
                .fill(BG_CARD)
                .stroke(card_border)
                .corner_radius(CornerRadius::same(12))
                .inner_margin(Margin::same(14))
                .show(ui, |ui| {
                    ui.set_width(ui.available_width());

                    // Header Grup
                    ui.horizontal(|ui| {
                        let sample_name = group
                            .files
                            .first()
                            .map(|f| f.name.as_str())
                            .unwrap_or("Duplikat");
                        ui.label(
                            egui::RichText::new(sample_name)
                                .font(bold_font(13.5))
                                .color(TEXT_PRIMARY),
                        );
                        mini_pill(
                            ui,
                            &format!("{} salinan", group.files.len()),
                            ACCENT_CYAN,
                        );
                        mini_pill(
                            ui,
                            &format!("{} / file", format_bytes(group.file_size)),
                            TEXT_SECONDARY,
                        );
                        mini_pill(
                            ui,
                            &format!("Hemat {}", format_bytes(group.wasted_bytes)),
                            STATUS_AMBER,
                        );
                        if all_selected_danger {
                            mini_pill(ui, "Semua salinan dicentang!", STATUS_ROSE);
                        }

                        ui.with_layout(egui::Layout::right_to_left(Align::Center), |ui| {
                            let short_hash = &group.hash_hex[..group.hash_hex.len().min(10)];
                            ui.label(
                                egui::RichText::new(format!("SHA256 #{short_hash}"))
                                    .font(mono_font(10.0))
                                    .color(TEXT_MUTED),
                            )
                            .on_hover_text(&group.hash_hex);
                        });
                    });

                    ui.add_space(8.0);

                    // Baris per file dalam grup
                    for file in &group.files {
                        let row_idx = flat_row_idx;
                        flat_row_idx += 1;
                        let is_checked = state.selected_paths.contains(&file.norm_path);
                        let is_focused = state.focused_row == Some(row_idx);
                        let is_previewed = selected_preview_norm
                            .map(|p| p == file.norm_path)
                            .unwrap_or(false);

                        let row_fill = if is_focused {
                            with_alpha(ACCENT_CYAN, 26)
                        } else if is_previewed {
                            with_alpha(ACCENT_CYAN, 18)
                        } else if is_checked {
                            with_alpha(STATUS_ROSE, 14)
                        } else {
                            BG_INSET
                        };
                        let row_border = if is_focused {
                            Stroke::new(1.2_f32, ACCENT_CYAN)
                        } else if is_previewed {
                            Stroke::new(1.0_f32, with_alpha(ACCENT_CYAN, 110))
                        } else if is_checked {
                            Stroke::new(1.0_f32, with_alpha(STATUS_ROSE, 75))
                        } else {
                            Stroke::new(1.0_f32, BORDER_SUBTLE)
                        };

                        let frame_resp = egui::Frame::new()
                            .fill(row_fill)
                            .stroke(row_border)
                            .corner_radius(CornerRadius::same(8))
                            .inner_margin(Margin::symmetric(10, 7))
                            .show(ui, |ui| {
                                ui.set_width(ui.available_width());
                                ui.horizontal(|ui| {
                                    // Checkbox hapus
                                    let mut chk = is_checked;
                                    let chk_resp = ui.add_enabled(
                                        !is_busy && !file.is_protected,
                                        egui::Checkbox::without_text(&mut chk),
                                    );
                                    if file.is_protected {
                                        chk_resp.on_hover_text(
                                            "Dilindungi guardrail sistem atau Whitelist.",
                                        );
                                    } else if chk_resp.changed() {
                                        toggle_events.push((row_idx, file.norm_path.clone(), shift_held));
                                        clicked_focus_row = Some(row_idx);
                                    }

                                    // Badge status ASLI / HAPUS / LINDUNG
                                    if file.is_protected {
                                        mini_pill(ui, "LINDUNG", TEXT_MUTED);
                                    } else if is_checked {
                                        mini_pill(ui, "HAPUS", STATUS_ROSE);
                                    } else if selected_in_group > 0 {
                                        mini_pill(ui, "ASLI", STATUS_EMERALD);
                                    }

                                    // Nama file (klik -> Preview) + folder
                                    let left_w = (ui.available_width() - 210.0).max(140.0);
                                    ui.allocate_ui_with_layout(
                                        vec2(left_w, 32.0),
                                        egui::Layout::top_down(Align::LEFT),
                                        |ui| {
                                            ui.spacing_mut().item_spacing.y = 1.0;
                                            let name_resp = ui
                                                .add(
                                                    egui::Label::new(
                                                        egui::RichText::new(&file.name)
                                                            .font(bold_font(12.0))
                                                            .color(if is_focused || is_previewed {
                                                                ACCENT_CYAN
                                                            } else {
                                                                TEXT_PRIMARY
                                                            }),
                                                    )
                                                    .truncate()
                                                    .sense(Sense::click()),
                                                )
                                                .on_hover_text(format!(
                                                    "Klik untuk pratinjau file\n{}",
                                                    file.path.display()
                                                ));
                                            if name_resp.hovered() {
                                                ui.ctx().set_cursor_icon(
                                                    egui::CursorIcon::PointingHand,
                                                );
                                            }
                                            if name_resp.clicked() {
                                                clicked_focus_row = Some(row_idx);
                                                action = DuplicatesAction::SelectPreviewFile(
                                                    file.path.clone(),
                                                );
                                            }

                                            ui.add(
                                                egui::Label::new(
                                                    egui::RichText::new(&file.dir_display)
                                                        .font(mono_font(10.5))
                                                        .color(TEXT_MUTED),
                                                )
                                                .truncate(),
                                            );
                                        },
                                    );

                                    // Kanan: Tanggal ubah + tombol Preview & Explorer
                                    ui.with_layout(
                                        egui::Layout::right_to_left(Align::Center),
                                        |ui| {
                                            ui.spacing_mut().item_spacing.x = 6.0;
                                            let exp_btn = egui::Button::new(
                                                egui::RichText::new("Explorer")
                                                    .size(11.0)
                                                    .color(TEXT_PRIMARY),
                                            )
                                            .fill(BG_CARD)
                                            .stroke(Stroke::new(1.0_f32, BORDER_SUBTLE))
                                            .corner_radius(CornerRadius::same(6));
                                            let exp_resp = ui.add(exp_btn);
                                            if exp_resp.hovered() {
                                                ui.ctx().set_cursor_icon(
                                                    egui::CursorIcon::PointingHand,
                                                );
                                            }
                                            if exp_resp.clicked() {
                                                clicked_focus_row = Some(row_idx);
                                                action = DuplicatesAction::SelectInExplorer(
                                                    file.path.clone(),
                                                );
                                            }

                                            let prev_btn = egui::Button::new(
                                                egui::RichText::new("Preview")
                                                    .size(11.0)
                                                    .color(ACCENT_CYAN),
                                            )
                                            .fill(with_alpha(ACCENT_CYAN, 18))
                                            .stroke(Stroke::new(
                                                1.0_f32,
                                                with_alpha(ACCENT_CYAN, 80),
                                            ))
                                            .corner_radius(CornerRadius::same(6));
                                            let prev_resp = ui.add(prev_btn);
                                            if prev_resp.hovered() {
                                                ui.ctx().set_cursor_icon(
                                                    egui::CursorIcon::PointingHand,
                                                );
                                            }
                                            if prev_resp.clicked() {
                                                clicked_focus_row = Some(row_idx);
                                                action = DuplicatesAction::SelectPreviewFile(
                                                    file.path.clone(),
                                                );
                                            }

                                            ui.label(
                                                egui::RichText::new(format_modified_secs(
                                                    file.modified_secs,
                                                ))
                                                .font(mono_font(10.0))
                                                .color(TEXT_SECONDARY),
                                            );
                                        },
                                    );
                                });
                            })
                            .response;

                        // Garis aksen cyan di tepi kiri baris yang sedang difokuskan keyboard
                        if is_focused {
                            let r = frame_resp.rect;
                            let bar = egui::Rect::from_min_max(
                                pos2(r.left() + 1.0, r.top() + 5.0),
                                pos2(r.left() + 4.0, r.bottom() - 5.0),
                            );
                            ui.painter()
                                .rect_filled(bar, CornerRadius::same(2), ACCENT_CYAN);
                            if state.scroll_to_focused {
                                frame_resp.scroll_to_me(Some(Align::Center));
                                scrolled_focus = true;
                            }
                        }
                        ui.add_space(4.0);
                    }
                });
            ui.add_space(10.0);
        }
    }

    if let Some(row) = clicked_focus_row {
        state.focused_row = Some(row);
    }
    if scrolled_focus {
        state.scroll_to_focused = false;
    }

    for (row_idx, norm, with_shift) in toggle_events {
        if with_shift {
            if let Some(anchor) = state.last_selected_row {
                state.apply_shift_range_selection(anchor, row_idx);
                continue;
            }
        }
        if !state.selected_paths.remove(&norm) {
            state.selected_paths.insert(norm);
        }
        state.last_selected_row = Some(row_idx);
    }

    // Tombol Muat Lebih Banyak (Paginasi)
    if total_matched_groups > shown_groups {
        let remaining = total_matched_groups - shown_groups;
        ui.vertical_centered(|ui| {
            let more_btn = egui::Button::new(
                egui::RichText::new(format!(
                    "Muat {} grup lagi (sisa {remaining} grup)",
                    GROUPS_PAGE_SIZE.min(remaining)
                ))
                .font(bold_font(12.0))
                .color(ACCENT_CYAN),
            )
            .fill(with_alpha(ACCENT_CYAN, 20))
            .stroke(Stroke::new(1.0_f32, with_alpha(ACCENT_CYAN, 90)))
            .corner_radius(CornerRadius::same(8))
            .min_size(vec2(240.0, 32.0));
            let r = ui.add(more_btn);
            if r.hovered() {
                ui.ctx().set_cursor_icon(egui::CursorIcon::PointingHand);
            }
            if r.clicked() {
                state.display_group_limit += GROUPS_PAGE_SIZE;
            }
        });
        ui.add_space(10.0);
    }

    action
}

/// Sticky Bottom Action Bar khusus Tab File Duplikat (muncul bila ada hasil grup duplikat).
pub fn show_duplicates_sticky_bar(
    ctx: &egui::Context,
    state: &mut DuplicatesUiState,
) -> DuplicatesAction {
    let has_groups = state
        .result
        .as_ref()
        .map(|r| !r.groups.is_empty())
        .unwrap_or(false);
    if !has_groups {
        return DuplicatesAction::None;
    }

    let mut action = DuplicatesAction::None;
    let (sel_count, sel_bytes, full_groups) = state.selected_summary();
    let is_busy = state.is_busy();

    egui::TopBottomPanel::bottom("rapidisk_duplicates_sticky_bar")
        .exact_height(64.0)
        .frame(
            egui::Frame::new()
                .fill(BG_SIDEBAR)
                .stroke(Stroke::new(1.0_f32, BORDER_SUBTLE))
                .inner_margin(Margin::symmetric(24, 10)),
        )
        .show(ctx, |ui| {
            ui.horizontal_centered(|ui| {
                // Kiri: Ringkasan terpilih + peringatan jika ada grup tercentang 100%
                ui.vertical(|ui| {
                    ui.spacing_mut().item_spacing.y = 2.0;
                    ui.horizontal(|ui| {
                        ui.label(
                            egui::RichText::new(format!("{} file dipilih", format_count(sel_count as u64)))
                                .font(bold_font(12.5))
                                .color(TEXT_PRIMARY),
                        );
                        ui.label(egui::RichText::new("•").color(TEXT_MUTED));
                        ui.label(
                            egui::RichText::new(format!("Hemat {}", format_bytes(sel_bytes)))
                                .font(mono_font(12.5))
                                .color(if sel_count > 0 {
                                    STATUS_EMERALD
                                } else {
                                    TEXT_MUTED
                                }),
                        );
                        if full_groups > 0 {
                            mini_pill(
                                ui,
                                &format!("Peringatan: {full_groups} grup tercentang penuh!"),
                                STATUS_ROSE,
                            );
                        }
                    });

                    // Toggle Mode Hapus: Recycle Bin / Permanen
                    ui.horizontal(|ui| {
                        ui.spacing_mut().item_spacing.x = 6.0;
                        ui.label(
                            egui::RichText::new("Mode Hapus:")
                                .size(11.0)
                                .color(TEXT_MUTED),
                        );
                        if mode_chip(
                            ui,
                            "Recycle Bin",
                            state.delete_mode == DupDeleteMode::RecycleBin,
                            STATUS_EMERALD,
                            !is_busy,
                        ) {
                            state.delete_mode = DupDeleteMode::RecycleBin;
                        }
                        if mode_chip(
                            ui,
                            "Permanen",
                            state.delete_mode == DupDeleteMode::Permanent,
                            STATUS_ROSE,
                            !is_busy,
                        ) {
                            state.delete_mode = DupDeleteMode::Permanent;
                        }
                    });
                });

                // Kanan: Tombol Hapus Utama
                ui.with_layout(egui::Layout::right_to_left(Align::Center), |ui| {
                    let can_delete = !is_busy && sel_count > 0;
                    let (btn_text, btn_fill, btn_fg) = if state.is_deleting {
                        ("Menghapus...", BG_INSET, TEXT_MUTED)
                    } else if state.delete_mode == DupDeleteMode::Permanent {
                        (
                            "Hapus Permanen",
                            if can_delete { STATUS_ROSE } else { BG_INSET },
                            if can_delete { TEXT_PRIMARY } else { TEXT_MUTED },
                        )
                    } else {
                        (
                            "Pindahkan ke Recycle Bin",
                            if can_delete { ACCENT_CYAN } else { BG_INSET },
                            if can_delete { BG_CANVAS } else { TEXT_MUTED },
                        )
                    };

                    let btn = egui::Button::new(
                        egui::RichText::new(btn_text)
                            .font(bold_font(12.5))
                            .color(btn_fg),
                    )
                    .fill(btn_fill)
                    .stroke(Stroke::NONE)
                    .corner_radius(CornerRadius::same(8))
                    .min_size(vec2(188.0, 36.0));
                    let resp = ui.add_enabled(can_delete, btn);
                    if can_delete && resp.hovered() {
                        ui.ctx().set_cursor_icon(egui::CursorIcon::PointingHand);
                    }
                    if resp.clicked() {
                        action = DuplicatesAction::RequestDelete;
                    }
                });
            });
        });

    action
}

/// Modal Konfirmasi Hapus File Duplikat (konfirmasi ganda wajib untuk Permanen atau grup 100% tercentang).
pub fn show_duplicates_confirm_modal(
    ctx: &egui::Context,
    state: &mut DuplicatesUiState,
) -> Option<(Vec<(PathBuf, u64)>, DupDeleteMode)> {
    if !state.confirm_modal_open {
        return None;
    }

    let (esc_pressed, enter_pressed) = if !ctx.wants_keyboard_input() {
        ctx.input(|i| {
            (
                i.key_pressed(egui::Key::Escape),
                i.key_pressed(egui::Key::Enter),
            )
        })
    } else {
        (false, false)
    };
    if esc_pressed {
        state.confirm_modal_open = false;
        state.confirm_danger_checked = false;
        return None;
    }

    let (sel_count, sel_bytes, full_groups) = state.selected_summary();
    if sel_count == 0 {
        state.confirm_modal_open = false;
        return None;
    }

    let is_permanent = state.delete_mode == DupDeleteMode::Permanent;
    let needs_extra_check = is_permanent || full_groups > 0;
    let mut confirmed = !needs_extra_check && enter_pressed;
    let mut cancelled = false;

    egui::Window::new("rapidisk_duplicates_confirm_modal")
        .title_bar(false)
        .collapsible(false)
        .resizable(false)
        .anchor(Align2::CENTER_CENTER, vec2(0.0, 0.0))
        .default_width(480.0)
        .max_width(480.0)
        .frame(
            egui::Frame::new()
                .fill(BG_CARD)
                .stroke(Stroke::new(
                    1.2_f32,
                    if needs_extra_check {
                        STATUS_ROSE
                    } else {
                        with_alpha(ACCENT_CYAN, 120)
                    },
                ))
                .corner_radius(CornerRadius::same(14))
                .inner_margin(Margin::same(22)),
        )
        .show(ctx, |ui| {
            ui.set_width(480.0);

            ui.horizontal(|ui| {
                let (ic, _) = ui.allocate_exact_size(vec2(22.0, 22.0), Sense::hover());
                paint_icon(
                    ui.painter(),
                    ic,
                    if needs_extra_check {
                        IconKind::Warning
                    } else {
                        IconKind::Trash
                    },
                    if needs_extra_check {
                        STATUS_ROSE
                    } else {
                        ACCENT_CYAN
                    },
                );
                ui.label(
                    egui::RichText::new(if is_permanent {
                        "Konfirmasi Hapus Permanen Duplikat"
                    } else {
                        "Pindahkan Duplikat ke Recycle Bin?"
                    })
                    .font(bold_font(16.0))
                    .color(TEXT_PRIMARY),
                );
            });

            ui.add_space(12.0);

            inset_frame().show(ui, |ui| {
                ui.set_width(ui.available_width());
                ui.label(
                    egui::RichText::new(format!(
                        "{} file duplikat ({}) akan {}.",
                        format_count(sel_count as u64),
                        format_bytes(sel_bytes),
                        if is_permanent {
                            "dihapus permanen dari disk"
                        } else {
                            "dipindahkan ke Recycle Bin (masih dapat dipulihkan)"
                        }
                    ))
                    .size(12.5)
                    .color(TEXT_PRIMARY),
                );
            });

            if full_groups > 0 {
                ui.add_space(10.0);
                egui::Frame::new()
                    .fill(with_alpha(STATUS_ROSE, 22))
                    .stroke(Stroke::new(1.0_f32, with_alpha(STATUS_ROSE, 110)))
                    .corner_radius(CornerRadius::same(8))
                    .inner_margin(Margin::symmetric(12, 9))
                    .show(ui, |ui| {
                        ui.set_width(ui.available_width());
                        ui.label(
                            egui::RichText::new(format!(
                                "Peringatan: Ada {full_groups} grup yang SELURUH salinannya Anda centang (tidak menyisakan salinan asli). Pastikan ini memang disengaja."
                            ))
                            .font(bold_font(11.5))
                            .color(STATUS_ROSE),
                        );
                    });
            }

            if needs_extra_check {
                ui.add_space(10.0);
                let mut chk = state.confirm_danger_checked;
                let chk_text = if is_permanent && full_groups > 0 {
                    "Saya mengerti file akan dihapus permanen dan beberapa grup tidak menyisakan salinan asli."
                } else if is_permanent {
                    "Saya mengerti berkas yang dihapus permanen tidak dapat dikembalikan dari Recycle Bin."
                } else {
                    "Saya sadar beberapa grup tidak menyisakan salinan asli dan tetap ingin melanjutkan."
                };
                if ui
                    .checkbox(
                        &mut chk,
                        egui::RichText::new(chk_text)
                            .size(11.5)
                            .color(TEXT_SECONDARY),
                    )
                    .changed()
                {
                    state.confirm_danger_checked = chk;
                }
            }

            ui.add_space(16.0);

            ui.horizontal(|ui| {
                ui.with_layout(egui::Layout::right_to_left(Align::Center), |ui| {
                    let allow_ok = !needs_extra_check || state.confirm_danger_checked;
                    let ok_btn = egui::Button::new(
                        egui::RichText::new(if is_permanent {
                            "Ya, Hapus Permanen"
                        } else {
                            "Pindahkan ke Recycle Bin"
                        })
                        .font(bold_font(12.0))
                        .color(if allow_ok {
                            if is_permanent {
                                TEXT_PRIMARY
                            } else {
                                BG_CANVAS
                            }
                        } else {
                            TEXT_MUTED
                        }),
                    )
                    .fill(if allow_ok {
                        if is_permanent {
                            STATUS_ROSE
                        } else {
                            ACCENT_CYAN
                        }
                    } else {
                        BG_INSET
                    })
                    .stroke(Stroke::NONE)
                    .corner_radius(CornerRadius::same(8))
                    .min_size(vec2(175.0, 34.0));
                    let ok_resp = ui.add_enabled(allow_ok, ok_btn);
                    if allow_ok && ok_resp.hovered() {
                        ui.ctx().set_cursor_icon(egui::CursorIcon::PointingHand);
                    }
                    if ok_resp.clicked() {
                        confirmed = true;
                    }

                    let cancel_btn = egui::Button::new(
                        egui::RichText::new("Batal (Esc)")
                            .size(12.0)
                            .color(TEXT_PRIMARY),
                    )
                    .fill(BG_INSET)
                    .stroke(Stroke::new(1.0_f32, BORDER_SUBTLE))
                    .corner_radius(CornerRadius::same(8))
                    .min_size(vec2(96.0, 34.0));
                    if ui.add(cancel_btn).clicked() {
                        cancelled = true;
                    }
                });
            });
        });

    if cancelled {
        state.confirm_modal_open = false;
        state.confirm_danger_checked = false;
        return None;
    }

    if confirmed {
        state.confirm_modal_open = false;
        state.confirm_danger_checked = false;
        let items = state.selected_items_for_delete();
        if !items.is_empty() {
            return Some((items, state.delete_mode));
        }
    }

    None
}

fn kpi_card(ui: &mut egui::Ui, title: &str, value: &str, sub: &str, accent: Color32) {
    card_frame().show(ui, |ui| {
        ui.set_width(ui.available_width());
        ui.spacing_mut().item_spacing.y = 3.0;
        ui.label(egui::RichText::new(title).size(11.5).color(TEXT_MUTED));
        ui.label(egui::RichText::new(value).font(mono_font(19.0)).color(accent));
        ui.label(egui::RichText::new(sub).size(11.0).color(TEXT_SECONDARY));
    });
}

fn filter_pill(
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
    .corner_radius(CornerRadius::same(7))
    .min_size(vec2(0.0, 25.0));
    let r = ui.add_enabled(enabled, btn);
    if enabled && r.hovered() {
        ui.ctx().set_cursor_icon(egui::CursorIcon::PointingHand);
    }
    r.clicked()
}

fn smart_btn(ui: &mut egui::Ui, label: &str, tooltip: &str, enabled: bool) -> bool {
    let btn = egui::Button::new(
        egui::RichText::new(label)
            .font(bold_font(11.5))
            .color(if enabled { TEXT_PRIMARY } else { TEXT_MUTED }),
    )
    .fill(BG_INSET)
    .stroke(Stroke::new(1.0_f32, BORDER_SUBTLE))
    .corner_radius(CornerRadius::same(7))
    .min_size(vec2(0.0, 27.0));
    let r = ui.add_enabled(enabled, btn).on_hover_text(tooltip);
    if enabled && r.hovered() {
        ui.ctx().set_cursor_icon(egui::CursorIcon::PointingHand);
    }
    r.clicked()
}

fn mode_chip(
    ui: &mut egui::Ui,
    label: &str,
    active: bool,
    accent: Color32,
    enabled: bool,
) -> bool {
    let btn = egui::Button::new(
        egui::RichText::new(label)
            .font(bold_font(10.5))
            .color(if active { accent } else { TEXT_MUTED }),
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
    .corner_radius(CornerRadius::same(6))
    .min_size(vec2(0.0, 21.0));
    let r = ui.add_enabled(enabled, btn);
    if enabled && r.hovered() {
        ui.ctx().set_cursor_icon(egui::CursorIcon::PointingHand);
    }
    r.clicked()
}

fn mini_pill(ui: &mut egui::Ui, text: &str, color: Color32) {
    egui::Frame::new()
        .fill(with_alpha(color, 22))
        .stroke(Stroke::new(1.0_f32, with_alpha(color, 85)))
        .corner_radius(CornerRadius::same(6))
        .inner_margin(Margin::symmetric(7, 2))
        .show(ui, |ui| {
            ui.label(egui::RichText::new(text).font(bold_font(10.0)).color(color));
        });
}

fn paint_progress_bar(ui: &mut egui::Ui, fraction: f32, fill_color: Color32) {
    let desired = vec2(ui.available_width(), 8.0);
    let (rect, _) = ui.allocate_exact_size(desired, Sense::hover());
    let painter = ui.painter();
    painter.rect_filled(rect, CornerRadius::same(4), BG_CARD);
    let clamped = fraction.clamp(0.0, 1.0);
    if clamped > 0.005 {
        let fill_w = (rect.width() * clamped).max(8.0).min(rect.width());
        let fill_rect =
            egui::Rect::from_min_size(pos2(rect.left(), rect.top()), vec2(fill_w, rect.height()));
        painter.rect_filled(fill_rect, CornerRadius::same(4), fill_color);
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::core::duplicates::{DuplicateFileItem, DuplicateGroup};
    use std::path::Path;

    #[test]
    fn test_duplicates_keyboard_focus_and_toggle_selection() {
        let mk = |path: &str, name: &str, prot: bool| DuplicateFileItem {
            path: PathBuf::from(path),
            norm_path: normalize_windows_path(Path::new(path)),
            name: name.to_owned(),
            dir_display: r"D:\Test".to_owned(),
            size_bytes: 2048,
            modified_secs: 100,
            is_protected: prot,
        };

        let mut st = DuplicatesUiState::default();
        st.result = Some(DuplicateScanResult {
            groups: vec![
                DuplicateGroup {
                    id: 0,
                    hash_hex: "aa".repeat(32),
                    file_size: 2048,
                    wasted_bytes: 2048,
                    files: vec![
                        mk(r"D:\Test\a1.jpg", "a1.jpg", false),
                        mk(r"D:\Test\a2.jpg", "a2.jpg", true),
                    ],
                },
                DuplicateGroup {
                    id: 1,
                    hash_hex: "bb".repeat(32),
                    file_size: 4096,
                    wasted_bytes: 4096,
                    files: vec![
                        mk(r"D:\Test\b1.mp4", "b1.mp4", false),
                        mk(r"D:\Test\b2.mp4", "b2.mp4", false),
                    ],
                },
            ],
            total_files_scanned: 10,
            total_duplicate_files: 4,
            total_wasted_bytes: 6144,
            hardlinks_skipped: 0,
            skipped_inaccessible: 0,
            elapsed_secs: 0.1,
            was_cancelled: false,
        });

        assert_eq!(st.visible_row_count(), 4);
        assert!(st.toggle_row_selection(0, false).is_ok());
        assert_eq!(st.selected_paths.len(), 1);
        // Baris 1 dilindungi -> harus Err dan tidak masuk seleksi
        assert!(st.toggle_row_selection(1, false).is_err());
        assert_eq!(st.selected_paths.len(), 1);

        // Shift+Range dari baris 0 ke 3 -> memilih 0, 2, 3 (melewati baris 1 yang dilindungi)
        st.apply_shift_range_selection(0, 3);
        assert_eq!(st.selected_paths.len(), 3);

        // Ctrl+A ketika sudah ada pilihan -> bersihkan; tekan lagi -> Smart Select sisakan 1 per grup
        st.toggle_select_all_safe();
        assert!(st.selected_paths.is_empty());
        st.toggle_select_all_safe();
        assert_eq!(st.selected_paths.len(), 2);

        // Filter pencarian "mp4" -> hanya 2 baris tampil
        st.search_query = "mp4".to_owned();
        assert_eq!(st.visible_row_count(), 2);
        st.focused_row = Some(3);
        st.clamp_focus();
        assert_eq!(st.focused_row, Some(1));
    }
}
