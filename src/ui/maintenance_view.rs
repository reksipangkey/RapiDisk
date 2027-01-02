use crate::core::cleaner::RecycleBinProgress;
use crate::core::format::{format_bytes, format_count};
use crate::core::relocate::{DevToolKind, RelocationOverview};
use crate::ui::cleaner_view::paint_compact_progress_bar;
use crate::ui::icons::{paint_icon, IconKind};
use crate::ui::theme::{
    bold_font, card_frame, inset_frame, mono_font, with_alpha, ACCENT_CYAN, BG_CANVAS, BG_CARD,
    BG_INSET, BORDER_SUBTLE, STATUS_AMBER, STATUS_EMERALD, STATUS_ROSE, TEXT_MUTED, TEXT_PRIMARY,
    TEXT_SECONDARY,
};
use eframe::egui::{self, vec2, Align, Color32, CornerRadius, Margin, Sense, Stroke};
use std::path::PathBuf;

pub enum MaintenanceAction {
    None,
    RunDismCleanup,
    OpenDiskCleanup,
    OpenStorageSense,
    EmptyRecycleBin,
    CancelEmptyRecycleBin,
    OpenRecycleBin,
    QueryCompactOs,
    RefreshRelocationOverview,
    BrowseRelocateDest(DevToolKind),
    ExecuteRelocate {
        tool: DevToolKind,
        dest: String,
        clean_old: bool,
    },
    OpenFolder(PathBuf),
}

pub struct MaintenanceUiState {
    pub overview: RelocationOverview,
    pub overview_loaded: bool,
    pub overview_loading: bool,
    pub compact_os_output: Option<String>,
    pub compact_os_loading: bool,
    pub npm_dest: String,
    pub npm_clean_old: bool,
    pub pnpm_dest: String,
    pub pnpm_clean_old: bool,
    pub relocating: bool,
    pub recycle_bin_size: u64,
    pub recycle_bin_items: u64,
    pub recycle_bin_progress: Option<RecycleBinProgress>,
}

impl Default for MaintenanceUiState {
    fn default() -> Self {
        Self {
            overview: RelocationOverview::default(),
            overview_loaded: false,
            overview_loading: false,
            compact_os_output: None,
            compact_os_loading: false,
            npm_dest: r"F:\DevCache\npm-cache".to_owned(),
            npm_clean_old: true,
            pnpm_dest: r"F:\DevCache\pnpm-store".to_owned(),
            pnpm_clean_old: false,
            relocating: false,
            recycle_bin_size: 0,
            recycle_bin_items: 0,
            recycle_bin_progress: None,
        }
    }
}

pub fn show_maintenance_view(
    ui: &mut egui::Ui,
    state: &mut MaintenanceUiState,
    is_admin: bool,
) -> MaintenanceAction {
    let mut action = MaintenanceAction::None;

    // 1. Seksi Pemeliharaan Windows (Hybrid Elevated Sub-Command)
    ui.horizontal(|ui| {
        ui.label(
            egui::RichText::new("Pemeliharaan Sistem Windows")
                .font(bold_font(15.5))
                .color(TEXT_PRIMARY),
        );
        pill(
            ui,
            if is_admin { "Admin Aktif" } else { "Hybrid UAC" },
            if is_admin { STATUS_EMERALD } else { ACCENT_CYAN },
        );
    });
    ui.add_space(8.0);

    ui.columns(2, |cols| {
        // Kiri Atas: WinSxS Cleanup (DISM)
        card_frame().show(&mut cols[0], |ui| {
            ui.set_width(ui.available_width());
            ui.horizontal(|ui| {
                let (ic, _) = ui.allocate_exact_size(vec2(18.0, 18.0), Sense::hover());
                paint_icon(ui.painter(), ic, IconKind::Maintenance, ACCENT_CYAN);
                ui.label(
                    egui::RichText::new("WinSxS Cleanup (DISM)")
                        .font(bold_font(14.0))
                        .color(TEXT_PRIMARY),
                );
                ui.with_layout(egui::Layout::right_to_left(Align::Center), |ui| {
                    pill(ui, if is_admin { "Siap" } else { "1× UAC" }, STATUS_AMBER);
                });
            });
            ui.add_space(4.0);
            ui.label(
                egui::RichText::new(
                    "Membersihkan versi komponen Windows Update lama secara aman melalui DISM resmi Windows.",
                )
                .size(12.0)
                .color(TEXT_SECONDARY),
            );
            ui.add_space(6.0);
            ui.label(
                egui::RichText::new("DISM /Online /Cleanup-Image /StartComponentCleanup")
                    .font(mono_font(10.5))
                    .color(TEXT_MUTED),
            );
            ui.add_space(10.0);
            if primary_btn(ui, "Jalankan DISM Cleanup", ACCENT_CYAN, true) {
                action = MaintenanceAction::RunDismCleanup;
            }
        });

        // Kanan Atas: Recycle Bin Windows
        card_frame().show(&mut cols[1], |ui| {
            ui.set_width(ui.available_width());
            ui.horizontal(|ui| {
                let (ic, _) = ui.allocate_exact_size(vec2(18.0, 18.0), Sense::hover());
                paint_icon(ui.painter(), ic, IconKind::Trash, STATUS_AMBER);
                ui.label(
                    egui::RichText::new("Recycle Bin Windows")
                        .font(bold_font(14.0))
                        .color(TEXT_PRIMARY),
                );
                ui.with_layout(egui::Layout::right_to_left(Align::Center), |ui| {
                    pill(
                        ui,
                        &format_bytes(state.recycle_bin_size),
                        if state.recycle_bin_size > 0 {
                            STATUS_AMBER
                        } else {
                            STATUS_EMERALD
                        },
                    );
                });
            });
            ui.add_space(4.0);
            ui.label(
                egui::RichText::new(format!(
                    "Saat ini berisi {} item ({}) di seluruh drive lokal.",
                    format_count(state.recycle_bin_items),
                    format_bytes(state.recycle_bin_size)
                ))
                .size(12.0)
                .color(TEXT_SECONDARY),
            );
            if let Some(rb_prog) = &state.recycle_bin_progress {
                let snap = rb_prog.snapshot();
                let pct = snap.percent();
                let frac = snap.fraction();
                ui.add_space(10.0);
                ui.horizontal(|ui| {
                    ui.spacing_mut().item_spacing.x = 6.0;
                    ui.spinner();
                    let status_text = if snap.cancelled {
                        "Membatalkan pengosongan Recycle Bin...".to_owned()
                    } else if snap.initial_items > 0 {
                        format!(
                            "{pct}% • Mengosongkan {} • {}/{} item ({})",
                            snap.active_drive,
                            format_count(snap.cleared_items()),
                            format_count(snap.initial_items),
                            format_bytes(snap.cleared_bytes())
                        )
                    } else {
                        format!("Mengosongkan {}...", snap.active_drive)
                    };
                    ui.add(
                        egui::Label::new(
                            egui::RichText::new(status_text)
                                .font(bold_font(11.5))
                                .color(STATUS_AMBER),
                        )
                        .truncate(),
                    );
                });
                ui.add_space(6.0);
                ui.horizontal(|ui| {
                    ui.spacing_mut().item_spacing.x = 8.0;
                    let cancel_w = if snap.cancelled { 104.0 } else { 62.0 };
                    let bar_w = (ui.available_width() - cancel_w - 8.0).max(100.0);
                    paint_compact_progress_bar(ui, bar_w, 8.0, frac, STATUS_AMBER, pct == 0);

                    let cancel_btn = egui::Button::new(
                        egui::RichText::new(if snap.cancelled { "Membatalkan..." } else { "Batal" })
                            .font(bold_font(10.5))
                            .color(if snap.cancelled { TEXT_MUTED } else { STATUS_ROSE }),
                    )
                    .fill(if snap.cancelled {
                        BG_INSET
                    } else {
                        with_alpha(STATUS_ROSE, 20)
                    })
                    .stroke(Stroke::new(
                        1.0_f32,
                        if snap.cancelled {
                            BORDER_SUBTLE
                        } else {
                            with_alpha(STATUS_ROSE, 90)
                        },
                    ))
                    .corner_radius(CornerRadius::same(6))
                    .min_size(vec2(cancel_w, 22.0));
                    let resp = ui.add_enabled(!snap.cancelled, cancel_btn);
                    if !snap.cancelled && resp.hovered() {
                        ui.ctx().set_cursor_icon(egui::CursorIcon::PointingHand);
                    }
                    if resp.clicked() {
                        action = MaintenanceAction::CancelEmptyRecycleBin;
                    }
                });
            } else {
                ui.add_space(26.0);
                ui.horizontal(|ui| {
                    if subtle_accent_btn(
                        ui,
                        "Kosongkan Recycle Bin",
                        STATUS_ROSE,
                        state.recycle_bin_size > 0 || state.recycle_bin_items > 0,
                    ) {
                        action = MaintenanceAction::EmptyRecycleBin;
                    }
                    if subtle_btn(ui, "Buka Recycle Bin", true) {
                        action = MaintenanceAction::OpenRecycleBin;
                    }
                });
            }
        });
    });

    ui.add_space(12.0);

    ui.columns(2, |cols| {
        // Kiri Bawah: Disk Cleanup & Storage Sense
        card_frame().show(&mut cols[0], |ui| {
            ui.set_width(ui.available_width());
            ui.label(
                egui::RichText::new("Utilitas Bawaan Windows")
                    .font(bold_font(14.0))
                    .color(TEXT_PRIMARY),
            );
            ui.add_space(4.0);
            ui.label(
                egui::RichText::new(
                    "Pintasan cepat menuju Disk Cleanup klasik (cleanmgr) dan Storage Sense Pengaturan Windows.",
                )
                .size(12.0)
                .color(TEXT_SECONDARY),
            );
            ui.add_space(12.0);
            ui.horizontal(|ui| {
                if subtle_btn(ui, "Disk Cleanup (cleanmgr)", true) {
                    action = MaintenanceAction::OpenDiskCleanup;
                }
                if subtle_btn(ui, "Storage Sense", true) {
                    action = MaintenanceAction::OpenStorageSense;
                }
            });
        });

        // Kanan Bawah: Cek Status Compact OS
        card_frame().show(&mut cols[1], |ui| {
            ui.set_width(ui.available_width());
            ui.horizontal(|ui| {
                ui.label(
                    egui::RichText::new("Status Compact OS")
                        .font(bold_font(14.0))
                        .color(TEXT_PRIMARY),
                );
                ui.with_layout(egui::Layout::right_to_left(Align::Center), |ui| {
                    if state.compact_os_loading {
                        ui.spinner();
                    } else if subtle_accent_btn(ui, "Cek Status", ACCENT_CYAN, true) {
                        action = MaintenanceAction::QueryCompactOs;
                    }
                });
            });
            ui.add_space(4.0);
            ui.label(
                egui::RichText::new(
                    "Memeriksa apakah biner sistem Windows saat ini terkompresi via compact /compactos:query.",
                )
                .size(12.0)
                .color(TEXT_SECONDARY),
            );
            if let Some(out) = &state.compact_os_output {
                ui.add_space(8.0);
                inset_frame().show(ui, |ui| {
                    ui.set_width(ui.available_width());
                    ui.add(
                        egui::Label::new(
                            egui::RichText::new(out)
                                .font(mono_font(11.0))
                                .color(ACCENT_CYAN),
                        )
                        .wrap(),
                    );
                });
            }
        });
    });

    ui.add_space(20.0);

    // 2. Helper Relokasi Cache Developer (npm & pnpm)
    ui.horizontal(|ui| {
        ui.label(
            egui::RichText::new("Auto-Relokasi Cache Developer ke Drive Lega")
                .font(bold_font(15.5))
                .color(TEXT_PRIMARY),
        );
        if state.overview_loading || state.relocating {
            ui.spinner();
        }
        ui.with_layout(egui::Layout::right_to_left(Align::Center), |ui| {
            if subtle_btn(ui, "Periksa Ulang", !state.overview_loading && !state.relocating) {
                action = MaintenanceAction::RefreshRelocationOverview;
            }
        });
    });
    ui.add_space(8.0);

    // Kartu npm
    if let Some(a) = dev_relocate_card(
        ui,
        DevToolKind::Npm,
        state.overview.npm_available,
        state.overview.npm_current_path.as_deref(),
        state.overview.npm_size_bytes,
        &mut state.npm_dest,
        &mut state.npm_clean_old,
        state.relocating,
    ) {
        action = a;
    }

    ui.add_space(12.0);

    // Kartu pnpm
    if let Some(a) = dev_relocate_card(
        ui,
        DevToolKind::Pnpm,
        state.overview.pnpm_available,
        state.overview.pnpm_current_path.as_deref(),
        state.overview.pnpm_size_bytes,
        &mut state.pnpm_dest,
        &mut state.pnpm_clean_old,
        state.relocating,
    ) {
        action = a;
    }

    ui.add_space(20.0);

    // 3. Panduan & Pintasan Terarah (Adobe Media Cache & Google DriveFS)
    ui.label(
        egui::RichText::new("Panduan & Pintasan Relokasi Aplikasi Besar")
            .font(bold_font(15.5))
            .color(TEXT_PRIMARY),
    );
    ui.add_space(8.0);

    ui.columns(2, |cols| {
        // Adobe Media Cache
        card_frame().show(&mut cols[0], |ui| {
            ui.set_width(ui.available_width());
            ui.horizontal(|ui| {
                ui.label(
                    egui::RichText::new("Adobe Media Cache")
                        .font(bold_font(14.0))
                        .color(TEXT_PRIMARY),
                );
                ui.with_layout(egui::Layout::right_to_left(Align::Center), |ui| {
                    pill(
                        ui,
                        &format!("Di C: {}", format_bytes(state.overview.adobe_cache_bytes)),
                        if state.overview.adobe_cache_bytes > 500 * 1024 * 1024 {
                            STATUS_AMBER
                        } else {
                            STATUS_EMERALD
                        },
                    );
                });
            });
            ui.add_space(6.0);
            ui.label(
                egui::RichText::new(
                    "1. Buka Premiere Pro / After Effects → Edit → Preferences → Media Cache.\n\
                     2. Ubah 'Media Cache Files' & 'Media Cache Database' ke drive lega (mis. F:\\AdobeCache).\n\
                     3. Pilih 'Move' atau 'Delete' cache lama setelah memindahkan lokasi.",
                )
                .size(12.0)
                .color(TEXT_SECONDARY),
            );
            ui.add_space(10.0);
            let exists = state.overview.adobe_cache_path.exists();
            if subtle_btn(ui, "Buka Folder Cache Adobe", exists) {
                action = MaintenanceAction::OpenFolder(state.overview.adobe_cache_path.clone());
            }
        });

        // Google DriveFS
        card_frame().show(&mut cols[1], |ui| {
            ui.set_width(ui.available_width());
            ui.horizontal(|ui| {
                ui.label(
                    egui::RichText::new("Google DriveFS Cache")
                        .font(bold_font(14.0))
                        .color(TEXT_PRIMARY),
                );
                ui.with_layout(egui::Layout::right_to_left(Align::Center), |ui| {
                    pill(
                        ui,
                        &format!("Di C: {}", format_bytes(state.overview.drivefs_cache_bytes)),
                        if state.overview.drivefs_cache_bytes > 1024 * 1024 * 1024 {
                            STATUS_AMBER
                        } else {
                            STATUS_EMERALD
                        },
                    );
                });
            });
            ui.add_space(6.0);
            ui.label(
                egui::RichText::new(
                    "1. Klik ikon Google Drive di system tray → Ikon Gerigi → Preferences.\n\
                     2. Masuk ke menu Settings (gerigi kanan atas) → Local cached files directory.\n\
                     3. Pilih folder baru di drive lega (mis. F:\\DriveFSCache) lalu restart Google Drive.",
                )
                .size(12.0)
                .color(TEXT_SECONDARY),
            );
            ui.add_space(10.0);
            let exists = state.overview.drivefs_cache_path.exists();
            if subtle_btn(ui, "Buka Folder DriveFS", exists) {
                action = MaintenanceAction::OpenFolder(state.overview.drivefs_cache_path.clone());
            }
        });
    });

    ui.add_space(16.0);
    action
}

#[allow(clippy::too_many_arguments)]
fn dev_relocate_card(
    ui: &mut egui::Ui,
    tool: DevToolKind,
    available: bool,
    current_path: Option<&str>,
    current_size: u64,
    dest_input: &mut String,
    clean_old: &mut bool,
    busy: bool,
) -> Option<MaintenanceAction> {
    let mut act = None;

    card_frame().show(ui, |ui| {
        ui.set_width(ui.available_width());

        ui.horizontal(|ui| {
            ui.label(
                egui::RichText::new(format!("Relokasi Cache {}", tool.label()))
                    .font(bold_font(14.0))
                    .color(TEXT_PRIMARY),
            );
            if available {
                pill(ui, "Terdeteksi", STATUS_EMERALD);
            } else {
                pill(ui, "Tidak Ditemukan di PATH", TEXT_MUTED);
            }
            ui.with_layout(egui::Layout::right_to_left(Align::Center), |ui| {
                ui.label(
                    egui::RichText::new(format!("Ukuran saat ini: {}", format_bytes(current_size)))
                        .font(mono_font(11.5))
                        .color(if current_size > 0 { ACCENT_CYAN } else { TEXT_MUTED }),
                );
            });
        });

        ui.add_space(4.0);
        ui.label(
            egui::RichText::new(format!(
                "Lokasi aktif: {}",
                current_path.unwrap_or("(belum terdeteksi)")
            ))
            .font(mono_font(11.0))
            .color(TEXT_SECONDARY),
        );

        ui.add_space(8.0);
        ui.horizontal(|ui| {
            ui.label(egui::RichText::new("Tujuan baru:").size(12.0).color(TEXT_SECONDARY));
            let w = (ui.available_width() - 250.0).max(180.0);
            ui.add_enabled(
                available && !busy,
                egui::TextEdit::singleline(dest_input)
                    .font(mono_font(12.0))
                    .desired_width(w),
            );
            if subtle_btn(ui, "Pilih...", available && !busy) {
                act = Some(MaintenanceAction::BrowseRelocateDest(tool));
            }
            let can_run = available && !busy && !dest_input.trim().is_empty();
            if primary_btn(ui, "Relokasi & Verifikasi", ACCENT_CYAN, can_run) {
                act = Some(MaintenanceAction::ExecuteRelocate {
                    tool,
                    dest: dest_input.clone(),
                    clean_old: *clean_old,
                });
            }
        });

        ui.add_space(6.0);
        inset_frame().show(ui, |ui| {
            ui.set_width(ui.available_width());
            ui.horizontal(|ui| {
                ui.label(egui::RichText::new("Pratinjau:").size(11.0).color(TEXT_MUTED));
                ui.label(
                    egui::RichText::new(tool.config_preview(dest_input))
                        .font(mono_font(11.0))
                        .color(ACCENT_CYAN),
                );
            });
        });

        ui.add_space(6.0);
        ui.add_enabled(
            available && !busy,
            egui::Checkbox::new(
                clean_old,
                egui::RichText::new(
                    "Pindahkan cache lama di C: ke Recycle Bin otomatis setelah konfigurasi baru terverifikasi",
                )
                .size(11.5)
                .color(TEXT_SECONDARY),
            ),
        );
    });

    act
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

fn primary_btn(ui: &mut egui::Ui, label: &str, accent: Color32, enabled: bool) -> bool {
    let btn = egui::Button::new(
        egui::RichText::new(label)
            .font(bold_font(12.0))
            .color(if enabled { BG_CANVAS } else { TEXT_MUTED }),
    )
    .fill(if enabled { accent } else { BG_INSET })
    .stroke(if enabled {
        Stroke::NONE
    } else {
        Stroke::new(1.0_f32, BORDER_SUBTLE)
    })
    .corner_radius(CornerRadius::same(8))
    .min_size(vec2(0.0, 32.0));
    let resp = ui.add_enabled(enabled, btn);
    if enabled && resp.hovered() {
        ui.ctx().set_cursor_icon(egui::CursorIcon::PointingHand);
    }
    resp.clicked()
}

fn subtle_accent_btn(ui: &mut egui::Ui, label: &str, accent: Color32, enabled: bool) -> bool {
    let btn = egui::Button::new(
        egui::RichText::new(label)
            .font(bold_font(11.5))
            .color(if enabled { accent } else { TEXT_MUTED }),
    )
    .fill(if enabled {
        with_alpha(accent, 22)
    } else {
        BG_INSET
    })
    .stroke(Stroke::new(
        1.0_f32,
        if enabled {
            with_alpha(accent, 90)
        } else {
            BORDER_SUBTLE
        },
    ))
    .corner_radius(CornerRadius::same(7))
    .min_size(vec2(0.0, 30.0));
    let resp = ui.add_enabled(enabled, btn);
    if enabled && resp.hovered() {
        ui.ctx().set_cursor_icon(egui::CursorIcon::PointingHand);
    }
    resp.clicked()
}

fn subtle_btn(ui: &mut egui::Ui, label: &str, enabled: bool) -> bool {
    let btn = egui::Button::new(
        egui::RichText::new(label)
            .size(11.5)
            .color(if enabled { TEXT_PRIMARY } else { TEXT_MUTED }),
    )
    .fill(BG_CARD)
    .stroke(Stroke::new(1.0_f32, BORDER_SUBTLE))
    .corner_radius(CornerRadius::same(7))
    .min_size(vec2(0.0, 30.0));
    let resp = ui.add_enabled(enabled, btn);
    if enabled && resp.hovered() {
        ui.ctx().set_cursor_icon(egui::CursorIcon::PointingHand);
    }
    resp.clicked()
}
