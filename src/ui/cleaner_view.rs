use crate::core::cleaner::{
    CleanMode, CleanReport, CleanTarget, CleanerCategory, CleanerProgressKind,
    CleanerProgressSnapshot, DeletePreference, TargetKind,
};
use crate::core::config::RapiDiskConfig;
use crate::core::format::{format_bytes, format_count};
use crate::ui::icons::{paint_icon, IconKind};
use crate::ui::theme::{
    bold_font, card_frame, inset_frame, mono_font, with_alpha, ACCENT_CYAN, BG_CANVAS, BG_CARD,
    BG_CARD_HOVER, BG_INSET, BORDER_SUBTLE, STATUS_AMBER, STATUS_EMERALD, STATUS_ROSE, TEXT_MUTED,
    TEXT_PRIMARY, TEXT_SECONDARY,
};
use eframe::egui::{
    self, pos2, vec2, Align, Color32, CornerRadius, Margin, Sense, Stroke, StrokeKind,
};
use std::collections::HashSet;
use std::path::PathBuf;

pub enum CleanerAction {
    None,
    OpenFolder(PathBuf),
    OpenRecycleBin,
    RunDryRun,
    RequestClean,
    CancelOperation,
    RescanTargets,
    RequestAdminMode,
    BrowseCustomFolder,
    AddCustomTarget { name: String, path: String },
    RemoveCustomTarget(String),
    BrowseWhitelistFolder,
    AddWhitelist(String),
    RemoveWhitelist(usize),
    OpenConfigFolder,
}

#[derive(Default)]
pub struct CleanerUiInputs {
    pub custom_name: String,
    pub custom_path: String,
    pub whitelist_path: String,
    pub show_empty_targets: bool,
    pub expanded_targets: HashSet<String>,
    pub focused_target_id: Option<String>,
    pub scroll_to_focused: bool,
}

/// Mengembalikan daftar `target.id` yang saat ini tampil di Tab Pembersih sesuai urutan visual
/// (Aman -> Browser & Kreatif -> Sistem -> Kustom) untuk navigasi keyboard `↑` / `↓`.
pub fn visible_cleaner_target_ids(
    targets: &[CleanTarget],
    is_admin: bool,
    show_empty_targets: bool,
) -> Vec<String> {
    let mut out = Vec::new();
    for category in [
        CleanerCategory::Safe,
        CleanerCategory::BrowserCreative,
        CleanerCategory::System,
    ] {
        let hide_empty = !show_empty_targets && (category != CleanerCategory::System || is_admin);
        let mut indices: Vec<usize> = targets
            .iter()
            .enumerate()
            .filter(|(_, t)| t.category == category && (!hide_empty || !t.is_empty_after_scan()))
            .map(|(i, _)| i)
            .collect();
        indices.sort_by(|&a, &b| {
            targets[b]
                .size_bytes
                .cmp(&targets[a].size_bytes)
                .then_with(|| targets[b].file_count.cmp(&targets[a].file_count))
                .then_with(|| a.cmp(&b))
        });
        for i in indices {
            out.push(targets[i].id.clone());
        }
    }
    for t in targets.iter().filter(|t| t.category == CleanerCategory::Custom) {
        out.push(t.id.clone());
    }
    out
}

/// Konten utama scrollable Tab 2 — Pembersih Terkurasi (4 Grup Dinamis).
pub fn show_cleaner_content(
    ui: &mut egui::Ui,
    targets: &mut [CleanTarget],
    config: &RapiDiskConfig,
    inputs: &mut CleanerUiInputs,
    is_admin: bool,
    is_busy: bool,
) -> CleanerAction {
    let mut action = CleanerAction::None;

    // 0. Bar Ringkasan Hasil Temuan Scan Dinamis + Toggle Target Kosong (0 B)
    let hidden_empty_count = targets
        .iter()
        .filter(|t| {
            t.is_empty_after_scan()
                && match t.category {
                    CleanerCategory::Safe | CleanerCategory::BrowserCreative => true,
                    CleanerCategory::System => is_admin,
                    CleanerCategory::Custom => false,
                }
        })
        .count();
    let active_found_count = targets
        .iter()
        .filter(|t| t.scanned && (t.size_bytes > 0 || t.file_count > 0))
        .count();
    let total_found_bytes: u64 = targets.iter().map(|t| t.size_bytes).sum();

    inset_frame().show(ui, |ui| {
        ui.set_width(ui.available_width());
        ui.horizontal(|ui| {
            let (ic, _) = ui.allocate_exact_size(vec2(15.0, 15.0), Sense::hover());
            paint_icon(ui.painter(), ic, IconKind::Sparkles, ACCENT_CYAN);

            if targets.iter().any(|t| t.scanned) {
                ui.label(
                    egui::RichText::new(format!(
                        "Hasil Scan Dinamis: {} target berisi  •  {}",
                        active_found_count,
                        format_bytes(total_found_bytes)
                    ))
                    .font(bold_font(12.0))
                    .color(TEXT_PRIMARY),
                );
                if hidden_empty_count > 0 && !inputs.show_empty_targets {
                    ui.label(
                        egui::RichText::new(format!(
                            "({hidden_empty_count} target kosong disembunyikan)"
                        ))
                        .size(11.5)
                        .color(TEXT_MUTED),
                    );
                }
            } else {
                ui.label(
                    egui::RichText::new("Memindai lokasi cache dinamis pada PC ini...")
                        .size(12.0)
                        .color(TEXT_SECONDARY),
                );
            }

            ui.with_layout(egui::Layout::right_to_left(Align::Center), |ui| {
                let toggle_text = if inputs.show_empty_targets {
                    format!("Sembunyikan target kosong ({hidden_empty_count})")
                } else {
                    format!("Tampilkan target kosong ({hidden_empty_count})")
                };
                let active = inputs.show_empty_targets;
                let btn = egui::Button::new(
                    egui::RichText::new(toggle_text)
                        .font(bold_font(11.0))
                        .color(if active { ACCENT_CYAN } else { TEXT_SECONDARY }),
                )
                .fill(if active {
                    with_alpha(ACCENT_CYAN, 22)
                } else {
                    BG_CARD
                })
                .stroke(Stroke::new(
                    1.0_f32,
                    if active {
                        with_alpha(ACCENT_CYAN, 110)
                    } else {
                        BORDER_SUBTLE
                    },
                ))
                .corner_radius(CornerRadius::same(7))
                .min_size(vec2(0.0, 26.0));
                let resp = ui.add_enabled(hidden_empty_count > 0 || active, btn);
                if (hidden_empty_count > 0 || active) && resp.hovered() {
                    ui.ctx().set_cursor_icon(egui::CursorIcon::PointingHand);
                }
                if resp.clicked() {
                    inputs.show_empty_targets = !inputs.show_empty_targets;
                }
            });
        });
    });

    ui.add_space(12.0);

    let focused_id_clone = inputs.focused_target_id.clone();

    // 1. Grup 1 — Aman (Safe Quick Clean)
    if let Some(a) = show_category_group(
        ui,
        targets,
        CleanerCategory::Safe,
        "Aman — Safe Quick Clean",
        "File sementara, dump crash, app updaters (*-updater), cache GPU (NVIDIA/AMD/Intel/DirectX), & dev caches yang terdeteksi di PC ini.",
        "Dicentang Default",
        IconKind::ShieldCheck,
        STATUS_EMERALD,
        is_admin,
        is_busy,
        false,
        inputs.show_empty_targets,
        &mut inputs.expanded_targets,
        focused_id_clone.as_deref(),
        &mut inputs.scroll_to_focused,
    ) {
        action = a;
    }

    ui.add_space(14.0);

    // 2. Grup 2 — Browser, Aplikasi Populer & Kreatif (Perlu Konfirmasi)
    if let Some(a) = show_category_group(
        ui,
        targets,
        CleanerCategory::BrowserCreative,
        "Browser, Aplikasi & Kreatif — Perlu Konfirmasi",
        "Cache browser multi-profil (Chrome/Edge/Brave/Firefox/Opera/Vivaldi), cache aplikasi (Adobe, Discord, Spotify, VS Code, Steam, CapCut), & Recycle Bin.",
        "Perlu Konfirmasi",
        IconKind::Sparkles,
        STATUS_AMBER,
        is_admin,
        is_busy,
        false,
        inputs.show_empty_targets,
        &mut inputs.expanded_targets,
        focused_id_clone.as_deref(),
        &mut inputs.scroll_to_focused,
    ) {
        action = a;
    }

    ui.add_space(14.0);

    // 3. Grup 3 — Sistem (Memerlukan Mode Administrator)
    if let Some(a) = show_category_group(
        ui,
        targets,
        CleanerCategory::System,
        "Sistem Windows — Mode Administrator",
        "Delivery Optimization, log Panther (.log/.xml/.etl), Windows Update Download Cache, dan Windows Error Reporting.",
        if is_admin { "Admin Aktif" } else { "Perlu Admin" },
        if is_admin {
            IconKind::ShieldCheck
        } else {
            IconKind::Lock
        },
        if is_admin { STATUS_EMERALD } else { STATUS_ROSE },
        is_admin,
        is_busy,
        !is_admin,
        inputs.show_empty_targets,
        &mut inputs.expanded_targets,
        focused_id_clone.as_deref(),
        &mut inputs.scroll_to_focused,
    ) {
        action = a;
    }

    ui.add_space(14.0);

    // 4. Grup 4 — Target Kustom & Whitelist (config.json)
    if let Some(a) = show_custom_and_whitelist_group(ui, targets, config, inputs, is_busy) {
        action = a;
    }

    ui.add_space(12.0);
    action
}

#[allow(clippy::too_many_arguments)]
fn show_category_group(
    ui: &mut egui::Ui,
    targets: &mut [CleanTarget],
    category: CleanerCategory,
    title: &str,
    description: &str,
    badge_text: &str,
    icon: IconKind,
    accent: Color32,
    is_admin: bool,
    is_busy: bool,
    show_admin_banner: bool,
    show_empty_targets: bool,
    expanded_targets: &mut HashSet<String>,
    focused_target_id: Option<&str>,
    scroll_to_focused: &mut bool,
) -> Option<CleanerAction> {
    let mut action = None;

    // Grup Sistem selalu tampil saat Mode Standar agar potensi Admin tetap terlihat;
    // selain itu, sembunyikan target 0 B kecuali toggle "Tampilkan target kosong" aktif.
    let hide_empty = !show_empty_targets && (category != CleanerCategory::System || is_admin);

    let mut visible_indices: Vec<usize> = targets
        .iter()
        .enumerate()
        .filter(|(_, t)| t.category == category && (!hide_empty || !t.is_empty_after_scan()))
        .map(|(i, _)| i)
        .collect();

    // Urutkan target di dalam grup dari ukuran terbesar ke terkecil
    visible_indices.sort_by(|&a, &b| {
        targets[b]
            .size_bytes
            .cmp(&targets[a].size_bytes)
            .then_with(|| targets[b].file_count.cmp(&targets[a].file_count))
            .then_with(|| a.cmp(&b))
    });

    let hidden_in_group = targets
        .iter()
        .filter(|t| t.category == category && hide_empty && t.is_empty_after_scan())
        .count();

    card_frame().show(ui, |ui| {
        ui.set_width(ui.available_width());

        // Header Grup
        ui.horizontal(|ui| {
            let (ic_rect, _) = ui.allocate_exact_size(vec2(20.0, 20.0), Sense::hover());
            paint_icon(ui.painter(), ic_rect, icon, accent);

            ui.vertical(|ui| {
                ui.spacing_mut().item_spacing.y = 1.0;
                ui.horizontal(|ui| {
                    ui.label(
                        egui::RichText::new(title)
                            .font(bold_font(15.5))
                            .color(TEXT_PRIMARY),
                    );
                    pill(ui, badge_text, accent);
                });
                ui.label(
                    egui::RichText::new(description)
                        .size(12.0)
                        .color(TEXT_SECONDARY),
                );
            });

            // Tombol Pilih Semua / Aktifkan Mode Admin di kanan
            ui.with_layout(egui::Layout::right_to_left(Align::Center), |ui| {
                if show_admin_banner {
                    let admin_btn = egui::Button::new(
                        egui::RichText::new("Aktifkan Mode Admin")
                            .font(bold_font(11.5))
                            .color(STATUS_ROSE),
                    )
                    .fill(with_alpha(STATUS_ROSE, 24))
                    .stroke(Stroke::new(1.0_f32, with_alpha(STATUS_ROSE, 100)))
                    .corner_radius(CornerRadius::same(7));
                    let resp = ui.add(admin_btn);
                    if resp.hovered() {
                        ui.ctx().set_cursor_icon(egui::CursorIcon::PointingHand);
                    }
                    if resp.clicked() {
                        action = Some(CleanerAction::RequestAdminMode);
                    }
                } else {
                    let actionable_indices: Vec<usize> = visible_indices
                        .iter()
                        .copied()
                        .filter(|&i| !targets[i].is_empty_after_scan())
                        .collect();
                    let all_selected = !actionable_indices.is_empty()
                        && actionable_indices.iter().all(|&i| targets[i].selected);
                    let toggle_label = if all_selected {
                        "Batal Pilih Semua"
                    } else {
                        "Pilih Semua"
                    };
                    if ui
                        .add_enabled(
                            !is_busy && !actionable_indices.is_empty(),
                            egui::Button::new(
                                egui::RichText::new(toggle_label)
                                    .size(11.5)
                                    .color(TEXT_SECONDARY),
                            )
                            .fill(BG_INSET)
                            .stroke(Stroke::new(1.0_f32, BORDER_SUBTLE))
                            .corner_radius(CornerRadius::same(7)),
                        )
                        .clicked()
                    {
                        let next = !all_selected;
                        for idx in actionable_indices {
                            targets[idx].set_all_selected(next);
                        }
                    }
                }
            });
        });

        if show_admin_banner {
            ui.add_space(10.0);
            egui::Frame::new()
                .fill(with_alpha(STATUS_ROSE, 18))
                .stroke(Stroke::new(1.0_f32, with_alpha(STATUS_ROSE, 70)))
                .corner_radius(CornerRadius::same(8))
                .inner_margin(Margin::symmetric(12, 8))
                .show(ui, |ui| {
                    ui.set_width(ui.available_width());
                    ui.horizontal(|ui| {
                        let (ic, _) = ui.allocate_exact_size(vec2(15.0, 15.0), Sense::hover());
                        paint_icon(ui.painter(), ic, IconKind::Lock, STATUS_ROSE);
                        ui.label(
                            egui::RichText::new(
                                "Item sistem terkunci di Mode Standar. Klik \"Aktifkan Mode Admin\" untuk membuka kunci lewat UAC Windows.",
                            )
                            .size(12.0)
                            .color(TEXT_PRIMARY),
                        );
                    });
                });
        }

        ui.add_space(12.0);

        if visible_indices.is_empty() {
            inset_frame().show(ui, |ui| {
                ui.set_width(ui.available_width());
                ui.horizontal(|ui| {
                    let (ic, _) = ui.allocate_exact_size(vec2(15.0, 15.0), Sense::hover());
                    paint_icon(ui.painter(), ic, IconKind::CheckCircle, STATUS_EMERALD);
                    let note = if hidden_in_group > 0 {
                        format!(
                            "Semua bersih (0 B) — {hidden_in_group} target yang dipantau tidak memiliki file sampah."
                        )
                    } else {
                        "Semua bersih (0 B) — tidak ada sampah ditemukan di kategori ini.".to_owned()
                    };
                    ui.label(egui::RichText::new(note).size(12.0).color(TEXT_SECONDARY));
                });
            });
        } else {
            for idx in visible_indices {
                let is_focused = focused_target_id == Some(targets[idx].id.as_str());
                if let Some(a) = target_row(
                    ui,
                    &mut targets[idx],
                    is_admin,
                    is_busy,
                    false,
                    show_empty_targets,
                    expanded_targets,
                    is_focused,
                    scroll_to_focused,
                ) {
                    action = Some(a);
                }
                ui.add_space(8.0);
            }
        }
    });

    action
}

fn show_custom_and_whitelist_group(
    ui: &mut egui::Ui,
    targets: &mut [CleanTarget],
    config: &RapiDiskConfig,
    inputs: &mut CleanerUiInputs,
    is_busy: bool,
) -> Option<CleanerAction> {
    let mut action = None;

    card_frame().show(ui, |ui| {
        ui.set_width(ui.available_width());

        // Header Grup 4
        ui.horizontal(|ui| {
            let (ic_rect, _) = ui.allocate_exact_size(vec2(20.0, 20.0), Sense::hover());
            paint_icon(ui.painter(), ic_rect, IconKind::FolderOpen, ACCENT_CYAN);

            ui.vertical(|ui| {
                ui.spacing_mut().item_spacing.y = 1.0;
                ui.horizontal(|ui| {
                    ui.label(
                        egui::RichText::new("Target Kustom & Whitelist")
                            .font(bold_font(15.5))
                            .color(TEXT_PRIMARY),
                    );
                    pill(ui, "config.json", ACCENT_CYAN);
                });
                ui.label(
                    egui::RichText::new(
                        "Tambahkan folder target milik Anda sendiri atau lindungi path tertentu lewat Whitelist permanen.",
                    )
                    .size(12.0)
                    .color(TEXT_SECONDARY),
                );
            });

            ui.with_layout(egui::Layout::right_to_left(Align::Center), |ui| {
                if ui
                    .add(
                        egui::Button::new(
                            egui::RichText::new("Buka Folder Config")
                                .size(11.5)
                                .color(TEXT_SECONDARY),
                        )
                        .fill(BG_INSET)
                        .stroke(Stroke::new(1.0_f32, BORDER_SUBTLE))
                        .corner_radius(CornerRadius::same(7)),
                    )
                    .clicked()
                {
                    action = Some(CleanerAction::OpenConfigFolder);
                }
            });
        });

        ui.add_space(12.0);

        // Sub-bagian A: Target Kustom
        ui.label(
            egui::RichText::new("Folder Target Kustom")
                .font(bold_font(13.0))
                .color(TEXT_PRIMARY),
        );
        ui.add_space(4.0);

        inset_frame().show(ui, |ui| {
            ui.set_width(ui.available_width());
            ui.horizontal(|ui| {
                ui.add_enabled(
                    !is_busy,
                    egui::TextEdit::singleline(&mut inputs.custom_name)
                        .desired_width(140.0)
                        .hint_text("Nama (opsional)"),
                );
                ui.add_enabled(
                    !is_busy,
                    egui::TextEdit::singleline(&mut inputs.custom_path)
                        .desired_width((ui.available_width() - 210.0).max(160.0))
                        .hint_text(r"Path folder, mis. D:\RenderCache"),
                );

                if ui
                    .add_enabled(
                        !is_busy,
                        egui::Button::new(egui::RichText::new("Pilih...").size(12.0))
                            .fill(BG_CARD)
                            .stroke(Stroke::new(1.0_f32, BORDER_SUBTLE))
                            .corner_radius(CornerRadius::same(7)),
                    )
                    .clicked()
                {
                    action = Some(CleanerAction::BrowseCustomFolder);
                }

                let can_add = !is_busy && !inputs.custom_path.trim().is_empty();
                if ui
                    .add_enabled(
                        can_add,
                        egui::Button::new(
                            egui::RichText::new("+ Tambah")
                                .font(bold_font(12.0))
                                .color(if can_add { ACCENT_CYAN } else { TEXT_MUTED }),
                        )
                        .fill(if can_add {
                            with_alpha(ACCENT_CYAN, 22)
                        } else {
                            BG_CARD
                        })
                        .stroke(Stroke::new(
                            1.0_f32,
                            if can_add {
                                with_alpha(ACCENT_CYAN, 95)
                            } else {
                                BORDER_SUBTLE
                            },
                        ))
                        .corner_radius(CornerRadius::same(7)),
                    )
                    .clicked()
                {
                    action = Some(CleanerAction::AddCustomTarget {
                        name: inputs.custom_name.clone(),
                        path: inputs.custom_path.clone(),
                    });
                }
            });
        });

        ui.add_space(8.0);

        let mut has_custom = false;
        let focused_custom = inputs.focused_target_id.clone();
        for target in targets
            .iter_mut()
            .filter(|t| t.category == CleanerCategory::Custom)
        {
            has_custom = true;
            let is_focused = focused_custom.as_deref() == Some(target.id.as_str());
            if let Some(a) = target_row(
                ui,
                target,
                true,
                is_busy,
                true,
                inputs.show_empty_targets,
                &mut inputs.expanded_targets,
                is_focused,
                &mut inputs.scroll_to_focused,
            ) {
                action = Some(a);
            }
            ui.add_space(6.0);
        }
        if !has_custom {
            ui.label(
                egui::RichText::new("Belum ada folder target kustom. Folder sistem kritis & data pribadi otomatis ditolak guardrail.")
                    .size(11.5)
                    .color(TEXT_MUTED),
            );
        }

        ui.add_space(14.0);
        ui.separator();
        ui.add_space(10.0);

        // Sub-bagian B: Daftar Whitelist (Pengecualian)
        ui.horizontal(|ui| {
            let (ic, _) = ui.allocate_exact_size(vec2(16.0, 16.0), Sense::hover());
            paint_icon(ui.painter(), ic, IconKind::Shield, STATUS_EMERALD);
            ui.label(
                egui::RichText::new("Whitelist (Pengecualian Permanen)")
                    .font(bold_font(13.0))
                    .color(TEXT_PRIMARY),
            );
            pill(
                ui,
                &format!("{} path dilindungi", config.whitelist.len()),
                STATUS_EMERALD,
            );
        });
        ui.label(
            egui::RichText::new(
                "Path dalam Whitelist dijamin tidak akan pernah dihapus oleh simulasi maupun eksekusi pembersih.",
            )
            .size(11.5)
            .color(TEXT_SECONDARY),
        );
        ui.add_space(6.0);

        inset_frame().show(ui, |ui| {
            ui.set_width(ui.available_width());
            ui.horizontal(|ui| {
                ui.add_enabled(
                    !is_busy,
                    egui::TextEdit::singleline(&mut inputs.whitelist_path)
                        .desired_width((ui.available_width() - 220.0).max(180.0))
                        .hint_text(r"Path folder/file untuk dilindungi, mis. C:\Users\...\Keep"),
                );
                if ui
                    .add_enabled(
                        !is_busy,
                        egui::Button::new(egui::RichText::new("Pilih...").size(12.0))
                            .fill(BG_CARD)
                            .stroke(Stroke::new(1.0_f32, BORDER_SUBTLE))
                            .corner_radius(CornerRadius::same(7)),
                    )
                    .clicked()
                {
                    action = Some(CleanerAction::BrowseWhitelistFolder);
                }

                let can_wl = !is_busy && !inputs.whitelist_path.trim().is_empty();
                if ui
                    .add_enabled(
                        can_wl,
                        egui::Button::new(
                            egui::RichText::new("+ Lindungi")
                                .font(bold_font(12.0))
                                .color(if can_wl { STATUS_EMERALD } else { TEXT_MUTED }),
                        )
                        .fill(if can_wl {
                            with_alpha(STATUS_EMERALD, 22)
                        } else {
                            BG_CARD
                        })
                        .stroke(Stroke::new(
                            1.0_f32,
                            if can_wl {
                                with_alpha(STATUS_EMERALD, 95)
                            } else {
                                BORDER_SUBTLE
                            },
                        ))
                        .corner_radius(CornerRadius::same(7)),
                    )
                    .clicked()
                {
                    action = Some(CleanerAction::AddWhitelist(inputs.whitelist_path.clone()));
                }
            });
        });

        if !config.whitelist.is_empty() {
            ui.add_space(8.0);
            for (idx, wl_path) in config.whitelist.iter().enumerate() {
                egui::Frame::new()
                    .fill(BG_INSET)
                    .stroke(Stroke::new(1.0_f32, with_alpha(STATUS_EMERALD, 55)))
                    .corner_radius(CornerRadius::same(8))
                    .inner_margin(Margin::symmetric(12, 7))
                    .show(ui, |ui| {
                        ui.set_width(ui.available_width());
                        ui.horizontal(|ui| {
                            ui.label(
                                egui::RichText::new(wl_path)
                                    .font(mono_font(11.5))
                                    .color(TEXT_PRIMARY),
                            );
                            ui.with_layout(egui::Layout::right_to_left(Align::Center), |ui| {
                                if ui
                                    .add_enabled(
                                        !is_busy,
                                        egui::Button::new(
                                            egui::RichText::new("Hapus")
                                                .size(11.0)
                                                .color(STATUS_ROSE),
                                        )
                                        .fill(with_alpha(STATUS_ROSE, 18))
                                        .stroke(Stroke::new(1.0_f32, with_alpha(STATUS_ROSE, 70)))
                                        .corner_radius(CornerRadius::same(6)),
                                    )
                                    .clicked()
                                {
                                    action = Some(CleanerAction::RemoveWhitelist(idx));
                                }
                            });
                        });
                    });
                ui.add_space(4.0);
            }
        }
    });

    action
}

/// Sticky Bottom Action Bar khusus Tab Pembersih (menempel permanen di bawah).
pub fn show_cleaner_sticky_bar(
    ctx: &egui::Context,
    targets: &[CleanTarget],
    delete_pref: &mut DeletePreference,
    is_admin: bool,
    is_scanning: bool,
    is_cleaning: bool,
    progress: Option<&CleanerProgressSnapshot>,
) -> CleanerAction {
    let mut action = CleanerAction::None;

    let selected_targets: Vec<&CleanTarget> = targets
        .iter()
        .filter(|t| t.selected && !t.is_locked_for_user(is_admin))
        .collect();
    let selected_count = selected_targets.len();
    let selected_bytes: u64 = selected_targets.iter().map(|t| t.selected_bytes()).sum();
    let selected_files: u64 = selected_targets.iter().map(|t| t.selected_files()).sum();

    let busy = is_scanning || is_cleaning;
    let can_execute = !busy && selected_count > 0;
    let is_permanent = *delete_pref == DeletePreference::Permanent;

    egui::TopBottomPanel::bottom("rapidisk_cleaner_sticky_bar")
        .exact_height(72.0)
        .frame(
            egui::Frame::new()
                .fill(BG_CARD)
                .stroke(Stroke::new(
                    1.0_f32,
                    if is_permanent {
                        with_alpha(STATUS_ROSE, 110)
                    } else {
                        BORDER_SUBTLE
                    },
                ))
                .inner_margin(Margin::symmetric(24, 12)),
        )
        .show(ctx, |ui| {
            ui.horizontal_centered(|ui| {
                // Kiri: Ringkasan pilihan + Switch Mode Hapus (Recycle Bin vs Permanen)
                ui.vertical(|ui| {
                    ui.spacing_mut().item_spacing.y = 4.0;
                    ui.horizontal(|ui| {
                        ui.label(
                            egui::RichText::new(format!("{selected_count} target dipilih"))
                                .font(bold_font(13.0))
                                .color(TEXT_PRIMARY),
                        );
                        ui.label(egui::RichText::new("•").color(TEXT_MUTED));
                        ui.label(
                            egui::RichText::new(format_bytes(selected_bytes))
                                .font(mono_font(13.5))
                                .color(if is_permanent {
                                    STATUS_ROSE
                                } else {
                                    ACCENT_CYAN
                                }),
                        );
                        ui.label(egui::RichText::new("•").color(TEXT_MUTED));
                        ui.label(
                            egui::RichText::new(format!("{} file", format_count(selected_files)))
                                .font(mono_font(12.0))
                                .color(TEXT_SECONDARY),
                        );
                    });

                    ui.horizontal(|ui| {
                        ui.spacing_mut().item_spacing.x = 6.0;
                        ui.label(egui::RichText::new("Mode Hapus:").size(11.0).color(TEXT_MUTED));

                        if mode_toggle_pill(
                            ui,
                            "Recycle Bin",
                            *delete_pref == DeletePreference::RecycleBin,
                            STATUS_EMERALD,
                            !busy,
                        ) {
                            *delete_pref = DeletePreference::RecycleBin;
                        }
                        if mode_toggle_pill(
                            ui,
                            "Permanen",
                            *delete_pref == DeletePreference::Permanent,
                            STATUS_ROSE,
                            !busy,
                        ) {
                            *delete_pref = DeletePreference::Permanent;
                        }

                        ui.add_space(4.0);
                        let rb_btn = egui::Button::new(
                            egui::RichText::new("Buka Recycle Bin")
                                .size(10.5)
                                .color(TEXT_SECONDARY),
                        )
                        .fill(BG_INSET)
                        .stroke(Stroke::new(1.0_f32, BORDER_SUBTLE))
                        .corner_radius(CornerRadius::same(10))
                        .min_size(vec2(0.0, 22.0));
                        let rb_resp = ui.add(rb_btn);
                        if rb_resp.hovered() {
                            ui.ctx().set_cursor_icon(egui::CursorIcon::PointingHand);
                        }
                        if rb_resp.clicked() {
                            action = CleanerAction::OpenRecycleBin;
                        }
                    });
                });

                // Kanan: Tombol Simulasi (Dry-Run) & Bersihkan Sekarang / Hapus Permanen
                ui.with_layout(egui::Layout::right_to_left(Align::Center), |ui| {
                    ui.spacing_mut().item_spacing.x = 10.0;

                    if is_cleaning || is_scanning {
                        let default_kind = if is_scanning {
                            CleanerProgressKind::Scan
                        } else if is_permanent {
                            CleanerProgressKind::Permanent
                        } else {
                            CleanerProgressKind::RecycleBin
                        };
                        let kind = progress.map(|p| p.kind).unwrap_or(default_kind);
                        let accent = match kind {
                            CleanerProgressKind::Permanent => STATUS_ROSE,
                            CleanerProgressKind::RecycleBin => STATUS_EMERALD,
                            CleanerProgressKind::DryRun | CleanerProgressKind::Scan => ACCENT_CYAN,
                        };
                        let cancelling = progress.map(|p| p.cancelled).unwrap_or(false);

                        // Tombol Batal di ujung paling kanan
                        let cancel_label = if cancelling { "Membatalkan..." } else { "Batal" };
                        let cancel_btn = egui::Button::new(
                            egui::RichText::new(cancel_label)
                                .font(bold_font(12.0))
                                .color(if cancelling { TEXT_MUTED } else { STATUS_ROSE }),
                        )
                        .fill(if cancelling {
                            BG_INSET
                        } else {
                            with_alpha(STATUS_ROSE, 20)
                        })
                        .stroke(Stroke::new(
                            1.0_f32,
                            if cancelling {
                                BORDER_SUBTLE
                            } else {
                                with_alpha(STATUS_ROSE, 95)
                            },
                        ))
                        .corner_radius(CornerRadius::same(8))
                        .min_size(vec2(if cancelling { 112.0 } else { 76.0 }, 34.0));
                        let cancel_resp = ui.add_enabled(!cancelling, cancel_btn);
                        if !cancelling && cancel_resp.hovered() {
                            ui.ctx().set_cursor_icon(egui::CursorIcon::PointingHand);
                        }
                        if cancel_resp.clicked() {
                            action = CleanerAction::CancelOperation;
                        }

                        // Kolom Progress Bar + Info Ringkas Live
                        let bar_w = ui.available_width().clamp(240.0, 460.0);
                        ui.allocate_ui_with_layout(
                            vec2(bar_w, 44.0),
                            egui::Layout::top_down(Align::LEFT),
                            |ui| {
                                ui.spacing_mut().item_spacing.y = 5.0;
                                let (pct, frac, status_line) = if let Some(snap) = progress {
                                    let p = snap.percent();
                                    let f = snap.fraction();
                                    let tgt = truncate_label(&snap.current_target, 24);
                                    let line = if snap.kind == CleanerProgressKind::Scan {
                                        if snap.targets_total > 0 {
                                            let cur_n =
                                                (snap.targets_done + 1).min(snap.targets_total);
                                            if tgt.is_empty() {
                                                format!(
                                                    "{p}% • Memindai target ({cur_n}/{}) • {} file",
                                                    snap.targets_total,
                                                    format_count(snap.files_done)
                                                )
                                            } else {
                                                format!(
                                                    "{p}% • Memindai {tgt} ({cur_n}/{})",
                                                    snap.targets_total
                                                )
                                            }
                                        } else {
                                            "Memindai target pembersih...".to_owned()
                                        }
                                    } else {
                                        let done_f =
                                            snap.files_done.saturating_add(snap.skipped_locked);
                                        let prefix = if tgt.is_empty() {
                                            snap.kind_label().to_owned()
                                        } else {
                                            tgt
                                        };
                                        if snap.files_total > 0 {
                                            format!(
                                                "{p}% • {prefix} • {}/{} file • {}",
                                                format_count(done_f),
                                                format_count(snap.files_total),
                                                format_bytes(snap.bytes_done)
                                            )
                                        } else {
                                            format!(
                                                "{p}% • {prefix} • {} file • {}",
                                                format_count(done_f),
                                                format_bytes(snap.bytes_done)
                                            )
                                        }
                                    };
                                    (p, f, line)
                                } else {
                                    let fallback = if is_scanning {
                                        "Memindai target pembersih..."
                                    } else {
                                        "Memproses pembersihan..."
                                    };
                                    (0, 0.0, fallback.to_owned())
                                };

                                ui.horizontal(|ui| {
                                    ui.spacing_mut().item_spacing.x = 6.0;
                                    ui.spinner();
                                    ui.add(
                                        egui::Label::new(
                                            egui::RichText::new(status_line)
                                                .font(bold_font(11.5))
                                                .color(if cancelling {
                                                    STATUS_AMBER
                                                } else {
                                                    TEXT_PRIMARY
                                                }),
                                        )
                                        .truncate(),
                                    );
                                });

                                paint_compact_progress_bar(ui, bar_w, 8.0, frac, accent, pct == 0);
                            },
                        );
                    } else {
                        let primary_label = if is_permanent {
                            "Hapus Permanen..."
                        } else {
                            "Bersihkan Sekarang"
                        };
                        let primary_bg = if !can_execute {
                            BG_INSET
                        } else if is_permanent {
                            STATUS_ROSE
                        } else {
                            ACCENT_CYAN
                        };
                        let primary_fg = if !can_execute {
                            TEXT_MUTED
                        } else if is_permanent {
                            TEXT_PRIMARY
                        } else {
                            BG_CANVAS
                        };

                        let clean_btn = egui::Button::new(
                            egui::RichText::new(primary_label)
                                .font(bold_font(13.0))
                                .color(primary_fg),
                        )
                        .fill(primary_bg)
                        .stroke(if can_execute {
                            Stroke::NONE
                        } else {
                            Stroke::new(1.0_f32, BORDER_SUBTLE)
                        })
                        .corner_radius(CornerRadius::same(8))
                        .min_size(vec2(162.0, 38.0));

                        let clean_resp = ui.add_enabled(can_execute, clean_btn);
                        if can_execute && clean_resp.hovered() {
                            ui.ctx().set_cursor_icon(egui::CursorIcon::PointingHand);
                        }
                        if clean_resp.clicked() {
                            action = CleanerAction::RequestClean;
                        }

                        let dry_btn = egui::Button::new(
                            egui::RichText::new("Simulasi (Dry-Run)")
                                .font(bold_font(12.5))
                                .color(if can_execute { ACCENT_CYAN } else { TEXT_MUTED }),
                        )
                        .fill(if can_execute {
                            with_alpha(ACCENT_CYAN, 20)
                        } else {
                            BG_INSET
                        })
                        .stroke(Stroke::new(
                            1.0_f32,
                            if can_execute {
                                with_alpha(ACCENT_CYAN, 95)
                            } else {
                                BORDER_SUBTLE
                            },
                        ))
                        .corner_radius(CornerRadius::same(8))
                        .min_size(vec2(146.0, 38.0));

                        let dry_resp = ui.add_enabled(can_execute, dry_btn);
                        if can_execute && dry_resp.hovered() {
                            ui.ctx().set_cursor_icon(egui::CursorIcon::PointingHand);
                        }
                        if dry_resp.clicked() {
                            action = CleanerAction::RunDryRun;
                        }

                        let refresh_btn = egui::Button::new(
                            egui::RichText::new("Pindai Ulang")
                                .size(12.0)
                                .color(TEXT_SECONDARY),
                        )
                        .fill(BG_INSET)
                        .stroke(Stroke::new(1.0_f32, BORDER_SUBTLE))
                        .corner_radius(CornerRadius::same(8))
                        .min_size(vec2(0.0, 38.0));

                        if ui.add(refresh_btn).clicked() {
                            action = CleanerAction::RescanTargets;
                        }
                    }
                });
            });
        });

    action
}

/// Modal Konfirmasi Ganda untuk Mode Hapus Permanen (wajib mencentang pernyataan sadar risiko).
pub fn show_permanent_confirm_modal(
    ctx: &egui::Context,
    open: &mut bool,
    ack_checked: &mut bool,
    targets: &[CleanTarget],
    is_admin: bool,
) -> bool {
    if !*open {
        return false;
    }

    let selected: Vec<&CleanTarget> = targets
        .iter()
        .filter(|t| t.selected && !t.is_locked_for_user(is_admin))
        .collect();
    let total_bytes: u64 = selected.iter().map(|t| t.selected_bytes()).sum();
    let total_files: u64 = selected.iter().map(|t| t.selected_files()).sum();

    let mut confirmed_execute = false;
    let mut should_close = false;

    if !ctx.wants_keyboard_input() && ctx.input(|i| i.key_pressed(egui::Key::Escape)) {
        should_close = true;
    }

    egui::Window::new("rapidisk_permanent_confirm_modal")
        .title_bar(false)
        .collapsible(false)
        .resizable(false)
        .anchor(egui::Align2::CENTER_CENTER, vec2(0.0, 0.0))
        .default_width(470.0)
        .max_width(470.0)
        .frame(
            egui::Frame::new()
                .fill(BG_CARD)
                .stroke(Stroke::new(1.5_f32, STATUS_ROSE))
                .corner_radius(CornerRadius::same(14))
                .inner_margin(Margin::same(20)),
        )
        .show(ctx, |ui| {
            ui.set_width(470.0);

            ui.horizontal(|ui| {
                let (ic, _) = ui.allocate_exact_size(vec2(22.0, 22.0), Sense::hover());
                paint_icon(ui.painter(), ic, IconKind::Warning, STATUS_ROSE);
                ui.label(
                    egui::RichText::new("Konfirmasi Hapus Permanen")
                        .font(bold_font(16.5))
                        .color(STATUS_ROSE),
                );
            });

            ui.add_space(8.0);
            ui.label(
                egui::RichText::new(
                    "Anda memilih mode HAPUS PERMANEN. Berkas yang dihapus akan melewati Recycle Bin dan TIDAK DAPAT DIPULIHKAN.",
                )
                .size(12.5)
                .color(TEXT_PRIMARY),
            );

            ui.add_space(12.0);
            inset_frame().show(ui, |ui| {
                ui.set_width(ui.available_width());
                ui.horizontal(|ui| {
                    ui.label(egui::RichText::new("Target dipilih:").size(12.0).color(TEXT_MUTED));
                    ui.label(
                        egui::RichText::new(format!("{} target", selected.len()))
                            .font(mono_font(12.0))
                            .color(TEXT_PRIMARY),
                    );
                    ui.add_space(12.0);
                    ui.label(egui::RichText::new("Estimasi:").size(12.0).color(TEXT_MUTED));
                    ui.label(
                        egui::RichText::new(format!(
                            "{} ({} file)",
                            format_bytes(total_bytes),
                            format_count(total_files)
                        ))
                        .font(mono_font(12.0))
                        .color(STATUS_ROSE),
                    );
                });
            });

            ui.add_space(12.0);
            ui.checkbox(
                ack_checked,
                egui::RichText::new(
                    "Saya memahami file yang dihapus permanen tidak dapat dikembalikan dari Recycle Bin.",
                )
                .size(12.0)
                .color(TEXT_SECONDARY),
            );

            ui.add_space(16.0);
            ui.with_layout(egui::Layout::right_to_left(Align::Center), |ui| {
                ui.spacing_mut().item_spacing.x = 10.0;

                let exec_btn = egui::Button::new(
                    egui::RichText::new("Ya, Hapus Permanen")
                        .font(bold_font(12.5))
                        .color(if *ack_checked { TEXT_PRIMARY } else { TEXT_MUTED }),
                )
                .fill(if *ack_checked { STATUS_ROSE } else { BG_INSET })
                .stroke(if *ack_checked {
                    Stroke::NONE
                } else {
                    Stroke::new(1.0_f32, BORDER_SUBTLE)
                })
                .corner_radius(CornerRadius::same(8))
                .min_size(vec2(160.0, 34.0));

                if ui.add_enabled(*ack_checked, exec_btn).clicked() {
                    confirmed_execute = true;
                    should_close = true;
                }

                let cancel_btn = egui::Button::new(
                    egui::RichText::new("Batal")
                        .font(bold_font(12.5))
                        .color(TEXT_PRIMARY),
                )
                .fill(BG_INSET)
                .stroke(Stroke::new(1.0_f32, BORDER_SUBTLE))
                .corner_radius(CornerRadius::same(8))
                .min_size(vec2(90.0, 34.0));
                if ui.add(cancel_btn).clicked() {
                    should_close = true;
                }
            });
        });

    if should_close {
        *open = false;
        *ack_checked = false;
    }

    confirmed_execute
}

/// Modal ringkasan hasil Simulasi (Dry-Run), Recycle Bin, atau Hapus Permanen.
/// Mengembalikan `true` jika pengguna mengklik tombol "Buka Recycle Bin".
pub fn show_clean_report_modal(ctx: &egui::Context, report_slot: &mut Option<CleanReport>) -> bool {
    let Some(report) = report_slot.as_ref() else {
        return false;
    };

    let (accent, heading, subtitle) = if report.cancelled {
        (
            STATUS_AMBER,
            if report.mode == CleanMode::DryRun {
                "Simulasi Dibatalkan"
            } else {
                "Pembersihan Dibatalkan Sebagian"
            },
            "Proses dihentikan oleh pengguna sebelum selesai. Berikut rincian berkas yang sudah sempat diproses."
                .to_owned(),
        )
    } else {
        match report.mode {
            CleanMode::DryRun => (
                ACCENT_CYAN,
                "Hasil Simulasi (Dry-Run)",
                format!(
                    "Simulasi {} target selesai — tidak ada file yang dihapus atau diubah pada disk Anda.",
                    report.targets_count
                ),
            ),
            CleanMode::RecycleBin => (
                STATUS_EMERALD,
                "Pembersihan Selesai",
                format!(
                    "Pembersihan {} target selesai — file telah dipindahkan ke Recycle Bin dan masih dapat dipulihkan.",
                    report.targets_count
                ),
            ),
            CleanMode::Permanent => (
                STATUS_ROSE,
                "Pembersihan Permanen Selesai",
                format!(
                    "Penghapusan permanen {} target telah selesai dengan perlindungan guardrail keamanan & Whitelist.",
                    report.targets_count
                ),
            ),
        }
    };

    let is_dry = report.mode == CleanMode::DryRun;
    let is_recycle = report.mode == CleanMode::RecycleBin;
    let mut close_clicked = false;
    let mut open_rb_clicked = false;

    if !ctx.wants_keyboard_input()
        && ctx.input(|i| {
            i.key_pressed(egui::Key::Escape) || i.key_pressed(egui::Key::Enter)
        })
    {
        close_clicked = true;
    }

    egui::Window::new("rapidisk_clean_report_modal")
        .title_bar(false)
        .collapsible(false)
        .resizable(false)
        .anchor(egui::Align2::CENTER_CENTER, vec2(0.0, 0.0))
        .default_width(470.0)
        .max_width(470.0)
        .frame(
            egui::Frame::new()
                .fill(BG_CARD)
                .stroke(Stroke::new(1.0_f32, with_alpha(accent, 110)))
                .corner_radius(CornerRadius::same(14))
                .inner_margin(Margin::same(20)),
        )
        .show(ctx, |ui| {
            ui.set_width(470.0);

            ui.horizontal(|ui| {
                let (ic_rect, _) = ui.allocate_exact_size(vec2(22.0, 22.0), Sense::hover());
                paint_icon(
                    ui.painter(),
                    ic_rect,
                    if is_dry {
                        IconKind::Info
                    } else {
                        IconKind::CheckCircle
                    },
                    accent,
                );
                ui.label(
                    egui::RichText::new(heading)
                        .font(bold_font(16.5))
                        .color(TEXT_PRIMARY),
                );
                ui.with_layout(egui::Layout::right_to_left(Align::Center), |ui| {
                    pill(ui, report.mode.label(), accent);
                });
            });

            ui.add_space(6.0);
            ui.label(egui::RichText::new(subtitle).size(12.5).color(TEXT_SECONDARY));

            ui.add_space(14.0);

            ui.columns(3, |cols| {
                inset_frame().show(&mut cols[0], |ui| {
                    ui.set_width(ui.available_width());
                    ui.label(
                        egui::RichText::new(if is_dry { "Estimasi Hemat" } else { "Ruang Dihemat" })
                            .size(11.0)
                            .color(TEXT_MUTED),
                    );
                    ui.label(
                        egui::RichText::new(format_bytes(report.reclaimed_bytes))
                            .font(mono_font(15.5))
                            .color(accent),
                    );
                });
                inset_frame().show(&mut cols[1], |ui| {
                    ui.set_width(ui.available_width());
                    ui.label(
                        egui::RichText::new(if is_dry { "File Siap Hapus" } else { "File Dibersihkan" })
                            .size(11.0)
                            .color(TEXT_MUTED),
                    );
                    ui.label(
                        egui::RichText::new(format_count(report.files_processed))
                            .font(mono_font(15.5))
                            .color(TEXT_PRIMARY),
                    );
                });
                inset_frame().show(&mut cols[2], |ui| {
                    ui.set_width(ui.available_width());
                    ui.label(
                        egui::RichText::new("Terkunci (Skip)")
                            .size(11.0)
                            .color(TEXT_MUTED),
                    );
                    ui.label(
                        egui::RichText::new(format_count(report.skipped_locked))
                            .font(mono_font(15.5))
                            .color(if report.skipped_locked > 0 {
                                STATUS_AMBER
                            } else {
                                TEXT_SECONDARY
                            }),
                    );
                });
            });

            if report.skipped_reparse > 0 || report.skipped_protected > 0 {
                ui.add_space(8.0);
                ui.label(
                    egui::RichText::new(format!(
                        "Guardrail keamanan melewati {} reparse point/junction dan {} path dilindungi/Whitelist.",
                        report.skipped_reparse, report.skipped_protected
                    ))
                    .size(11.5)
                    .color(TEXT_MUTED),
                );
            }

            if !report.locked_samples.is_empty() {
                ui.add_space(10.0);
                ui.label(
                    egui::RichText::new("Contoh file sedang dipakai aplikasi (dilewati otomatis):")
                        .font(bold_font(11.5))
                        .color(STATUS_AMBER),
                );
                ui.add_space(4.0);
                inset_frame().show(ui, |ui| {
                    ui.set_width(ui.available_width());
                    egui::ScrollArea::vertical()
                        .max_height(110.0)
                        .show(ui, |ui| {
                            for sample in &report.locked_samples {
                                ui.label(
                                    egui::RichText::new(sample)
                                        .font(mono_font(10.5))
                                        .color(TEXT_SECONDARY),
                                );
                            }
                        });
                });
            }

            ui.add_space(16.0);
            ui.with_layout(egui::Layout::right_to_left(Align::Center), |ui| {
                ui.spacing_mut().item_spacing.x = 10.0;
                let close_btn = egui::Button::new(
                    egui::RichText::new("Tutup")
                        .font(bold_font(12.5))
                        .color(if report.mode == CleanMode::Permanent {
                            TEXT_PRIMARY
                        } else {
                            BG_CANVAS
                        }),
                )
                .fill(accent)
                .stroke(Stroke::NONE)
                .corner_radius(CornerRadius::same(8))
                .min_size(vec2(96.0, 34.0));
                if ui.add(close_btn).clicked() {
                    close_clicked = true;
                }

                if is_recycle {
                    let rb_btn = egui::Button::new(
                        egui::RichText::new("Buka Recycle Bin")
                            .font(bold_font(12.0))
                            .color(TEXT_PRIMARY),
                    )
                    .fill(BG_INSET)
                    .stroke(Stroke::new(1.0_f32, BORDER_SUBTLE))
                    .corner_radius(CornerRadius::same(8))
                    .min_size(vec2(132.0, 34.0));
                    let resp = ui.add(rb_btn);
                    if resp.hovered() {
                        ui.ctx().set_cursor_icon(egui::CursorIcon::PointingHand);
                    }
                    if resp.clicked() {
                        open_rb_clicked = true;
                    }
                }
            });
        });

    if close_clicked {
        *report_slot = None;
    }

    open_rb_clicked
}

#[allow(clippy::too_many_arguments)]
fn target_row(
    ui: &mut egui::Ui,
    target: &mut CleanTarget,
    is_admin: bool,
    is_busy: bool,
    removable_custom: bool,
    show_empty_targets: bool,
    expanded_targets: &mut HashSet<String>,
    is_focused: bool,
    scroll_to_focused: &mut bool,
) -> Option<CleanerAction> {
    let mut act = None;
    let locked_admin = target.is_locked_for_user(is_admin);
    let existing_path = target.primary_existing_path().cloned();
    let is_empty = target.is_empty_after_scan();
    let can_expand = !matches!(target.kind, TargetKind::RecycleBin) && !target.locations.is_empty();
    let is_expanded = can_expand && expanded_targets.contains(&target.id);
    let partial_counts = target.partial_selection_counts();
    let non_empty_locs = target
        .locations
        .iter()
        .filter(|l| !target.scanned || l.size_bytes > 0 || l.file_count > 0)
        .count();

    let row_frame = egui::Frame::new()
        .fill(if is_focused {
            with_alpha(ACCENT_CYAN, 20)
        } else {
            BG_INSET
        })
        .stroke(Stroke::new(
            if is_focused { 1.3_f32 } else { 1.0_f32 },
            if is_focused {
                ACCENT_CYAN
            } else if locked_admin || is_empty {
                BORDER_SUBTLE
            } else if partial_counts.is_some() {
                with_alpha(STATUS_AMBER, 105)
            } else if target.selected {
                with_alpha(ACCENT_CYAN, 75)
            } else {
                BORDER_SUBTLE
            },
        ))
        .corner_radius(CornerRadius::same(10))
        .inner_margin(Margin::symmetric(14, 12));

    let row_resp = row_frame.show(ui, |ui| {
        ui.set_width(ui.available_width());
        ui.horizontal(|ui| {
            // Checkbox atau ikon Gembok jika butuh Mode Admin
            if locked_admin {
                let (lock_rect, _) = ui.allocate_exact_size(vec2(18.0, 18.0), Sense::hover());
                paint_icon(ui.painter(), lock_rect, IconKind::Lock, STATUS_ROSE);
            } else {
                let mut checked = target.selected;
                let cb = ui.add_enabled(
                    !is_busy && (!is_empty || removable_custom),
                    egui::Checkbox::without_text(&mut checked),
                );
                if cb.changed() {
                    target.set_all_selected(checked);
                }
            }

            // Tombol chevron vektor Expand/Collapse rincian folder temuan (bebas missing glyph)
            if can_expand {
                let (chev_rect, chev_resp) =
                    ui.allocate_exact_size(vec2(22.0, 22.0), Sense::click());
                let chev_fill = if is_expanded {
                    with_alpha(ACCENT_CYAN, 22)
                } else if chev_resp.hovered() {
                    BG_CARD_HOVER
                } else {
                    BG_CARD
                };
                let chev_stroke = if is_expanded {
                    with_alpha(ACCENT_CYAN, 110)
                } else {
                    BORDER_SUBTLE
                };
                ui.painter()
                    .rect_filled(chev_rect, CornerRadius::same(6), chev_fill);
                ui.painter().rect_stroke(
                    chev_rect,
                    CornerRadius::same(6),
                    Stroke::new(1.0_f32, chev_stroke),
                    StrokeKind::Inside,
                );
                let c = chev_rect.center();
                let chev_color = if is_expanded {
                    ACCENT_CYAN
                } else {
                    TEXT_SECONDARY
                };
                let chev_pts = if is_expanded {
                    vec![
                        pos2(c.x - 4.0, c.y - 2.0),
                        pos2(c.x, c.y + 2.5),
                        pos2(c.x + 4.0, c.y - 2.0),
                    ]
                } else {
                    vec![
                        pos2(c.x - 2.0, c.y - 4.0),
                        pos2(c.x + 2.5, c.y),
                        pos2(c.x - 2.0, c.y + 4.0),
                    ]
                };
                ui.painter()
                    .add(egui::Shape::line(chev_pts, Stroke::new(1.7_f32, chev_color)));

                let chev_resp =
                    chev_resp.on_hover_text("Lihat & pilih rincian folder yang ditemukan");
                if chev_resp.hovered() {
                    ui.ctx().set_cursor_icon(egui::CursorIcon::PointingHand);
                }
                if chev_resp.clicked() {
                    if is_expanded {
                        expanded_targets.remove(&target.id);
                    } else {
                        expanded_targets.insert(target.id.clone());
                    }
                }
            }

            // Batasi lebar kolom kiri agar deskripsi/path panjang membungkus rapi & tidak menabrak angka ukuran di kanan
            let right_reserve = if matches!(target.kind, TargetKind::RecycleBin) {
                260.0
            } else if removable_custom {
                300.0
            } else {
                235.0
            };
            let left_max_w = (ui.available_width() - right_reserve).max(160.0);

            // Nama, badge proses aktif / jumlah lokasi / sebagian, deskripsi, dan path
            ui.vertical(|ui| {
                ui.set_max_width(left_max_w);
                ui.spacing_mut().item_spacing.y = 2.0;
                ui.horizontal_wrapped(|ui| {
                    ui.label(
                        egui::RichText::new(&target.name)
                            .font(bold_font(13.5))
                            .color(if locked_admin || is_empty {
                                TEXT_SECONDARY
                            } else {
                                TEXT_PRIMARY
                            }),
                    );
                    if can_expand {
                        let loc_count = if non_empty_locs > 0 && !show_empty_targets {
                            non_empty_locs
                        } else {
                            target.locations.len()
                        };
                        let loc_btn = egui::Button::new(
                            egui::RichText::new(format!("{loc_count} lokasi"))
                                .font(bold_font(9.5))
                                .color(if is_expanded { ACCENT_CYAN } else { TEXT_SECONDARY }),
                        )
                        .fill(if is_expanded {
                            with_alpha(ACCENT_CYAN, 22)
                        } else {
                            BG_CARD
                        })
                        .stroke(Stroke::new(
                            1.0_f32,
                            if is_expanded {
                                with_alpha(ACCENT_CYAN, 90)
                            } else {
                                BORDER_SUBTLE
                            },
                        ))
                        .corner_radius(CornerRadius::same(10))
                        .min_size(vec2(0.0, 18.0));
                        let r = ui
                            .add(loc_btn)
                            .on_hover_text("Klik untuk membuka/menutup daftar folder temuan");
                        if r.hovered() {
                            ui.ctx().set_cursor_icon(egui::CursorIcon::PointingHand);
                        }
                        if r.clicked() {
                            if is_expanded {
                                expanded_targets.remove(&target.id);
                            } else {
                                expanded_targets.insert(target.id.clone());
                            }
                        }
                    }
                    if let Some((sel, tot)) = partial_counts {
                        pill(ui, &format!("Sebagian ({sel}/{tot})"), STATUS_AMBER);
                    }
                    if !target.running_processes.is_empty() {
                        let proc_list = target.running_processes.join(", ");
                        pill(ui, &format!("Aktif: {proc_list}"), STATUS_AMBER);
                    }
                });
                ui.label(
                    egui::RichText::new(&target.description)
                        .size(12.0)
                        .color(TEXT_SECONDARY),
                );
                ui.label(
                    egui::RichText::new(target.display_paths())
                        .font(mono_font(10.5))
                        .color(TEXT_MUTED),
                );
            });

            // Sisi kanan: Ukuran fisik + jumlah file + tombol aksi
            ui.with_layout(egui::Layout::right_to_left(Align::Center), |ui| {
                ui.spacing_mut().item_spacing.x = 8.0;

                if removable_custom {
                    if ui
                        .add_enabled(
                            !is_busy,
                            egui::Button::new(
                                egui::RichText::new("Hapus").size(11.0).color(STATUS_ROSE),
                            )
                            .fill(with_alpha(STATUS_ROSE, 18))
                            .stroke(Stroke::new(1.0_f32, with_alpha(STATUS_ROSE, 75)))
                            .corner_radius(CornerRadius::same(7))
                            .min_size(vec2(56.0, 28.0)),
                        )
                        .clicked()
                    {
                        act = Some(CleanerAction::RemoveCustomTarget(target.id.clone()));
                    }
                }

                // Tombol Buka Recycle Bin atau Buka Folder
                if matches!(target.kind, TargetKind::RecycleBin) {
                    let (btn_rect, btn_resp) =
                        ui.allocate_exact_size(vec2(126.0, 28.0), Sense::click());
                    let fill = if btn_resp.hovered() {
                        BG_CARD_HOVER
                    } else {
                        BG_CARD
                    };
                    ui.painter()
                        .rect_filled(btn_rect, CornerRadius::same(7), fill);
                    ui.painter().rect_stroke(
                        btn_rect,
                        CornerRadius::same(7),
                        Stroke::new(1.0_f32, BORDER_SUBTLE),
                        StrokeKind::Inside,
                    );
                    let ic = egui::Rect::from_center_size(
                        pos2(btn_rect.left() + 14.0, btn_rect.center().y),
                        vec2(13.0, 13.0),
                    );
                    paint_icon(ui.painter(), ic, IconKind::Trash, TEXT_PRIMARY);
                    ui.painter().text(
                        pos2(btn_rect.left() + 26.0, btn_rect.center().y),
                        egui::Align2::LEFT_CENTER,
                        "Buka Recycle Bin",
                        egui::FontId::proportional(11.0),
                        TEXT_PRIMARY,
                    );
                    if btn_resp.hovered() {
                        ui.ctx().set_cursor_icon(egui::CursorIcon::PointingHand);
                    }
                    if btn_resp.clicked() {
                        act = Some(CleanerAction::OpenRecycleBin);
                    }
                } else {
                    let has_folder = existing_path.is_some();
                    let (btn_rect, btn_resp) = ui.allocate_exact_size(
                        vec2(96.0, 28.0),
                        if has_folder {
                            Sense::click()
                        } else {
                            Sense::hover()
                        },
                    );
                    let fill = if has_folder && btn_resp.hovered() {
                        BG_CARD_HOVER
                    } else {
                        BG_CARD
                    };
                    let fg = if has_folder { TEXT_PRIMARY } else { TEXT_MUTED };
                    ui.painter()
                        .rect_filled(btn_rect, CornerRadius::same(7), fill);
                    ui.painter().rect_stroke(
                        btn_rect,
                        CornerRadius::same(7),
                        Stroke::new(1.0_f32, BORDER_SUBTLE),
                        StrokeKind::Inside,
                    );
                    let ic = egui::Rect::from_center_size(
                        pos2(btn_rect.left() + 14.0, btn_rect.center().y),
                        vec2(13.0, 13.0),
                    );
                    paint_icon(ui.painter(), ic, IconKind::FolderOpen, fg);
                    ui.painter().text(
                        pos2(btn_rect.left() + 26.0, btn_rect.center().y),
                        egui::Align2::LEFT_CENTER,
                        "Buka Folder",
                        egui::FontId::proportional(11.0),
                        fg,
                    );
                    if has_folder && btn_resp.hovered() {
                        ui.ctx().set_cursor_icon(egui::CursorIcon::PointingHand);
                    }
                    if let (true, Some(p)) = (btn_resp.clicked(), existing_path) {
                        act = Some(CleanerAction::OpenFolder(p));
                    }
                }

                // Ukuran & jumlah file (jika sebagian dipilih, tampilkan info pilihan juga)
                ui.vertical(|ui| {
                    ui.with_layout(egui::Layout::top_down(Align::RIGHT), |ui| {
                        ui.spacing_mut().item_spacing.y = 1.0;
                        let display_bytes = if partial_counts.is_some() {
                            target.selected_bytes()
                        } else {
                            target.size_bytes
                        };
                        let display_files = if partial_counts.is_some() {
                            target.selected_files()
                        } else {
                            target.file_count
                        };
                        let size_text = if !target.scanned {
                            "...".to_owned()
                        } else {
                            format_bytes(display_bytes)
                        };
                        let size_color = if partial_counts.is_some() {
                            STATUS_AMBER
                        } else if display_bytes > 0 {
                            TEXT_PRIMARY
                        } else {
                            TEXT_MUTED
                        };
                        ui.add(
                            egui::Label::new(
                                egui::RichText::new(size_text)
                                    .font(mono_font(13.5))
                                    .color(size_color),
                            )
                            .wrap_mode(egui::TextWrapMode::Extend),
                        );
                        let sub_text = if partial_counts.is_some() {
                            format!(
                                "{} file • dari {}",
                                format_count(display_files),
                                format_bytes(target.size_bytes)
                            )
                        } else {
                            format!("{} file", format_count(display_files))
                        };
                        ui.add(
                            egui::Label::new(
                                egui::RichText::new(sub_text)
                                    .font(mono_font(10.5))
                                    .color(TEXT_MUTED),
                            )
                            .wrap_mode(egui::TextWrapMode::Extend),
                        );
                    });
                });
            });
        });

        // Sub-daftar folder temuan (saat kartu di-expand)
        if is_expanded {
            ui.add_space(10.0);
            let show_all_locs = show_empty_targets || non_empty_locs == 0;
            let mut any_loc_changed = false;

            egui::Frame::new()
                .fill(BG_CARD)
                .stroke(Stroke::new(1.0_f32, BORDER_SUBTLE))
                .corner_radius(CornerRadius::same(8))
                .inner_margin(Margin::symmetric(12, 8))
                .show(ui, |ui| {
                    ui.set_width(ui.available_width());
                    let mut shown_count = 0usize;
                    for loc in &mut target.locations {
                        let loc_empty = target.scanned && loc.size_bytes == 0 && loc.file_count == 0;
                        if !show_all_locs && loc_empty {
                            continue;
                        }
                        if shown_count > 0 {
                            ui.add_space(5.0);
                            ui.separator();
                            ui.add_space(5.0);
                        }
                        shown_count += 1;

                        ui.horizontal(|ui| {
                            if locked_admin {
                                let (ic, _) =
                                    ui.allocate_exact_size(vec2(14.0, 14.0), Sense::hover());
                                paint_icon(ui.painter(), ic, IconKind::Lock, TEXT_MUTED);
                            } else {
                                let cb = ui.add_enabled(
                                    !is_busy && (!loc_empty || removable_custom),
                                    egui::Checkbox::without_text(&mut loc.selected),
                                );
                                if cb.changed() {
                                    any_loc_changed = true;
                                }
                            }

                            let sub_left_w = (ui.available_width() - 220.0).max(140.0);
                            ui.vertical(|ui| {
                                ui.set_max_width(sub_left_w);
                                ui.spacing_mut().item_spacing.y = 1.0;
                                ui.label(
                                    egui::RichText::new(&loc.label)
                                        .font(bold_font(11.5))
                                        .color(if loc_empty || locked_admin {
                                            TEXT_SECONDARY
                                        } else {
                                            TEXT_PRIMARY
                                        }),
                                );
                                ui.label(
                                    egui::RichText::new(loc.path.display().to_string())
                                        .font(mono_font(10.0))
                                        .color(TEXT_MUTED),
                                );
                            });

                            ui.with_layout(egui::Layout::right_to_left(Align::Center), |ui| {
                                ui.spacing_mut().item_spacing.x = 8.0;

                                let open_btn = egui::Button::new(
                                    egui::RichText::new("Buka")
                                        .size(10.5)
                                        .color(TEXT_PRIMARY),
                                )
                                .fill(BG_INSET)
                                .stroke(Stroke::new(1.0_f32, BORDER_SUBTLE))
                                .corner_radius(CornerRadius::same(6))
                                .min_size(vec2(48.0, 22.0));
                                let r = ui
                                    .add(open_btn)
                                    .on_hover_text(format!("Buka {}", loc.path.display()));
                                if r.hovered() {
                                    ui.ctx().set_cursor_icon(egui::CursorIcon::PointingHand);
                                }
                                if r.clicked() {
                                    act = Some(CleanerAction::OpenFolder(loc.path.clone()));
                                }

                                ui.add(
                                    egui::Label::new(
                                        egui::RichText::new(format!(
                                            "{}  •  {} file",
                                            format_bytes(loc.size_bytes),
                                            format_count(loc.file_count)
                                        ))
                                        .font(mono_font(11.0))
                                        .color(if loc.size_bytes > 0 {
                                            TEXT_PRIMARY
                                        } else {
                                            TEXT_MUTED
                                        }),
                                    )
                                    .wrap_mode(egui::TextWrapMode::Extend),
                                );
                            });
                        });
                    }
                });

            if any_loc_changed {
                target.sync_selected_from_locations();
            }
        }
    })
    .response;

    if is_focused {
        let r = row_resp.rect;
        let bar = egui::Rect::from_min_max(
            pos2(r.left() + 1.0, r.top() + 6.0),
            pos2(r.left() + 4.0, r.bottom() - 6.0),
        );
        ui.painter()
            .rect_filled(bar, CornerRadius::same(2), ACCENT_CYAN);
        if *scroll_to_focused {
            row_resp.scroll_to_me(Some(Align::Center));
            *scroll_to_focused = false;
        }
    }

    act
}

fn mode_toggle_pill(
    ui: &mut egui::Ui,
    label: &str,
    active: bool,
    accent: Color32,
    enabled: bool,
) -> bool {
    let fill = if active {
        with_alpha(accent, 34)
    } else {
        BG_INSET
    };
    let border = if active {
        with_alpha(accent, 130)
    } else {
        BORDER_SUBTLE
    };
    let fg = if active { accent } else { TEXT_MUTED };

    let btn = egui::Button::new(egui::RichText::new(label).font(bold_font(10.5)).color(fg))
        .fill(fill)
        .stroke(Stroke::new(1.0_f32, border))
        .corner_radius(CornerRadius::same(10))
        .min_size(vec2(0.0, 22.0));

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

trait ProgressKindLabel {
    fn kind_label(&self) -> &'static str;
}

impl ProgressKindLabel for CleanerProgressSnapshot {
    fn kind_label(&self) -> &'static str {
        match self.kind {
            CleanerProgressKind::Scan => "Memindai",
            CleanerProgressKind::DryRun => "Simulasi",
            CleanerProgressKind::RecycleBin => "Membersihkan",
            CleanerProgressKind::Permanent => "Menghapus",
        }
    }
}

fn truncate_label(text: &str, max_chars: usize) -> String {
    let count = text.chars().count();
    if count <= max_chars {
        text.to_owned()
    } else {
        let head: String = text.chars().take(max_chars.saturating_sub(1)).collect();
        format!("{head}…")
    }
}

/// Menggambar progress bar ramping dengan animasi shimmer halus saat tahap inisialisasi (`indeterminate`).
pub fn paint_compact_progress_bar(
    ui: &mut egui::Ui,
    width: f32,
    height: f32,
    fraction: f32,
    accent: Color32,
    indeterminate: bool,
) {
    let (rect, _) = ui.allocate_exact_size(vec2(width, height), Sense::hover());
    let painter = ui.painter();
    let rad = CornerRadius::same((height * 0.5).round() as u8);
    painter.rect_filled(rect, rad, BG_INSET);
    painter.rect_stroke(
        rect,
        rad,
        Stroke::new(1.0_f32, BORDER_SUBTLE),
        StrokeKind::Inside,
    );

    let clamped = fraction.clamp(0.0, 1.0);
    if indeterminate && clamped < 0.03 {
        let t = ui.input(|i| i.time) as f32;
        let phase = (t * 0.85) % 1.0;
        let seg_w = (rect.width() * 0.28).max(24.0);
        let start_x = rect.left() - seg_w + phase * (rect.width() + seg_w);
        let x0 = start_x.max(rect.left());
        let x1 = (start_x + seg_w).min(rect.right());
        if x1 > x0 {
            let seg = egui::Rect::from_min_max(pos2(x0, rect.top()), pos2(x1, rect.bottom()));
            painter.rect_filled(seg, rad, with_alpha(accent, 200));
        }
    } else if clamped > 0.0 {
        let fill_w = (rect.width() * clamped).max(height);
        let fill_rect =
            egui::Rect::from_min_size(rect.min, vec2(fill_w.min(rect.width()), rect.height()));
        painter.rect_filled(fill_rect, rad, accent);
    }
}
