use crate::core::format::{format_bytes, format_count};
use crate::core::history::{HistoryEntry, HistoryKind, HistoryStore};
use crate::ui::theme::{
    bold_font, card_frame, inset_frame, mono_font, with_alpha, ACCENT_CYAN, BG_CARD, BG_INSET,
    BORDER_SUBTLE, STATUS_AMBER, STATUS_EMERALD, STATUS_ROSE, TEXT_MUTED, TEXT_PRIMARY,
    TEXT_SECONDARY,
};
use eframe::egui::{self, vec2, Align, Color32, CornerRadius, Margin, Stroke};

pub enum HistoryAction {
    None,
    CopyLog(String),
    OpenConfigFolder,
    ClearHistory,
}

#[derive(Default)]
pub struct HistoryUiState {
    pub filter: Option<HistoryKind>,
    pub confirm_clear: bool,
}

pub fn show_history_view(
    ui: &mut egui::Ui,
    store: &HistoryStore,
    state: &mut HistoryUiState,
) -> HistoryAction {
    let mut action = HistoryAction::None;

    // 1. Ringkasan Kumulatif 3 KPI
    ui.columns(3, |cols| {
        kpi_card(
            &mut cols[0],
            "Total Kumulatif Ruang Dihemat",
            &format_bytes(store.total_reclaimed_bytes()),
            "Tersimpan permanen di history.json",
            STATUS_EMERALD,
        );
        kpi_card(
            &mut cols[1],
            "Total Berkas Dibersihkan",
            &format_count(store.total_files_cleaned()),
            "Tidak termasuk simulasi Dry-Run",
            ACCENT_CYAN,
        );
        kpi_card(
            &mut cols[2],
            "Total Sesi Tercatat",
            &format_count(store.entries.len() as u64),
            "Dry-Run, Pembersih, Analyzer & Relokasi",
            TEXT_PRIMARY,
        );
    });

    ui.add_space(14.0);

    // 2. Toolbar Filter & Aksi Log
    card_frame().show(ui, |ui| {
        ui.set_width(ui.available_width());

        ui.horizontal_wrapped(|ui| {
            ui.spacing_mut().item_spacing.x = 6.0;

            if filter_pill(ui, "Semua", state.filter.is_none(), ACCENT_CYAN) {
                state.filter = None;
            }
            for kind in HistoryKind::ALL {
                if filter_pill(
                    ui,
                    kind.label(),
                    state.filter == Some(kind),
                    kind_color(kind),
                ) {
                    state.filter = Some(kind);
                }
            }
        });

        ui.add_space(10.0);

        ui.horizontal(|ui| {
            let copy_btn = egui::Button::new(
                egui::RichText::new("Salin Log")
                    .font(bold_font(12.0))
                    .color(ACCENT_CYAN),
            )
            .fill(with_alpha(ACCENT_CYAN, 22))
            .stroke(Stroke::new(1.0_f32, with_alpha(ACCENT_CYAN, 95)))
            .corner_radius(CornerRadius::same(7))
            .min_size(vec2(96.0, 30.0));
            let copy_resp = ui.add_enabled(!store.entries.is_empty(), copy_btn);
            if !store.entries.is_empty() && copy_resp.hovered() {
                ui.ctx().set_cursor_icon(egui::CursorIcon::PointingHand);
            }
            if copy_resp.clicked() {
                action = HistoryAction::CopyLog(store.format_plain_log(state.filter));
            }

            let cfg_btn = egui::Button::new(
                egui::RichText::new("Buka Folder Konfigurasi")
                    .size(12.0)
                    .color(TEXT_PRIMARY),
            )
            .fill(BG_INSET)
            .stroke(Stroke::new(1.0_f32, BORDER_SUBTLE))
            .corner_radius(CornerRadius::same(7))
            .min_size(vec2(0.0, 30.0));
            if ui.add(cfg_btn).clicked() {
                action = HistoryAction::OpenConfigFolder;
            }

            ui.with_layout(egui::Layout::right_to_left(Align::Center), |ui| {
                if state.confirm_clear {
                    if ui
                        .add(
                            egui::Button::new(
                                egui::RichText::new("Ya, Hapus Semua")
                                    .font(bold_font(11.5))
                                    .color(TEXT_PRIMARY),
                            )
                            .fill(STATUS_ROSE)
                            .stroke(Stroke::NONE)
                            .corner_radius(CornerRadius::same(7)),
                        )
                        .clicked()
                    {
                        state.confirm_clear = false;
                        action = HistoryAction::ClearHistory;
                    }
                    if ui
                        .add(
                            egui::Button::new(egui::RichText::new("Batal").size(11.5))
                                .fill(BG_INSET)
                                .stroke(Stroke::new(1.0_f32, BORDER_SUBTLE))
                                .corner_radius(CornerRadius::same(7)),
                        )
                        .clicked()
                    {
                        state.confirm_clear = false;
                    }
                } else if !store.entries.is_empty() {
                    if ui
                        .add(
                            egui::Button::new(
                                egui::RichText::new("Hapus Riwayat")
                                    .size(11.5)
                                    .color(STATUS_ROSE),
                            )
                            .fill(with_alpha(STATUS_ROSE, 18))
                            .stroke(Stroke::new(1.0_f32, with_alpha(STATUS_ROSE, 75)))
                            .corner_radius(CornerRadius::same(7)),
                        )
                        .clicked()
                    {
                        state.confirm_clear = true;
                    }
                }
            });
        });
    });

    ui.add_space(14.0);

    // 3. Daftar Entri Riwayat
    let filtered: Vec<&HistoryEntry> = store
        .entries
        .iter()
        .filter(|e| state.filter.map(|f| f == e.kind).unwrap_or(true))
        .collect();

    if filtered.is_empty() {
        card_frame().show(ui, |ui| {
            ui.set_width(ui.available_width());
            ui.vertical_centered(|ui| {
                ui.add_space(28.0);
                ui.label(
                    egui::RichText::new("Belum Ada Riwayat Aktivitas")
                        .font(bold_font(15.0))
                        .color(TEXT_PRIMARY),
                );
                ui.label(
                    egui::RichText::new(
                        "Setiap sesi Simulasi (Dry-Run), Pembersihan, Hapus Analyzer, Relokasi, atau Pemeliharaan akan otomatis dicatat di sini.",
                    )
                    .size(12.5)
                    .color(TEXT_SECONDARY),
                );
                ui.add_space(28.0);
            });
        });
    } else {
        card_frame().show(ui, |ui| {
            ui.set_width(ui.available_width());
            for entry in filtered {
                history_entry_row(ui, entry);
                ui.add_space(8.0);
            }
        });
    }

    action
}

fn history_entry_row(ui: &mut egui::Ui, entry: &HistoryEntry) {
    let color = kind_color(entry.kind);

    inset_frame().show(ui, |ui| {
        ui.set_width(ui.available_width());

        ui.horizontal(|ui| {
            pill(ui, entry.kind.label(), color);
            ui.label(
                egui::RichText::new(&entry.title)
                    .font(bold_font(13.0))
                    .color(TEXT_PRIMARY),
            );
            ui.with_layout(egui::Layout::right_to_left(Align::Center), |ui| {
                ui.label(
                    egui::RichText::new(&entry.timestamp)
                        .font(mono_font(10.5))
                        .color(TEXT_MUTED),
                );
            });
        });

        ui.add_space(4.0);
        ui.horizontal(|ui| {
            ui.label(
                egui::RichText::new(&entry.summary)
                    .size(12.0)
                    .color(TEXT_SECONDARY),
            );
            ui.with_layout(egui::Layout::right_to_left(Align::Center), |ui| {
                if entry.skipped_locked > 0 {
                    pill(
                        ui,
                        &format!("{} terkunci", format_count(entry.skipped_locked)),
                        STATUS_AMBER,
                    );
                }
                if entry.reclaimed_bytes > 0 {
                    ui.label(
                        egui::RichText::new(format_bytes(entry.reclaimed_bytes))
                            .font(mono_font(12.5))
                            .color(color),
                    );
                }
            });
        });

        if !entry.details.is_empty() {
            ui.add_space(4.0);
            for line in entry.details.iter().take(4) {
                ui.label(
                    egui::RichText::new(format!("• {line}"))
                        .font(mono_font(10.5))
                        .color(TEXT_MUTED),
                );
            }
        }
    });
}

fn kpi_card(ui: &mut egui::Ui, title: &str, value: &str, sub: &str, accent: Color32) {
    card_frame().show(ui, |ui| {
        ui.set_width(ui.available_width());
        ui.spacing_mut().item_spacing.y = 3.0;
        ui.label(egui::RichText::new(title).size(11.5).color(TEXT_MUTED));
        ui.label(egui::RichText::new(value).font(mono_font(20.0)).color(accent));
        ui.label(egui::RichText::new(sub).size(11.0).color(TEXT_SECONDARY));
    });
}

fn kind_color(kind: HistoryKind) -> Color32 {
    match kind {
        HistoryKind::DryRun => ACCENT_CYAN,
        HistoryKind::CleanRecycleBin => STATUS_EMERALD,
        HistoryKind::CleanPermanent => STATUS_ROSE,
        HistoryKind::AnalyzerDelete => STATUS_AMBER,
        HistoryKind::DuplicateDelete => Color32::from_rgb(0xFB, 0x92, 0x3C),
        HistoryKind::Relocate => Color32::from_rgb(0x81, 0x8C, 0xF8),
        HistoryKind::Maintenance => ACCENT_CYAN,
        HistoryKind::FastCopy => Color32::from_rgb(0x38, 0xBD, 0xF8),
    }
}

fn filter_pill(ui: &mut egui::Ui, label: &str, active: bool, accent: Color32) -> bool {
    let btn = egui::Button::new(
        egui::RichText::new(label)
            .font(bold_font(11.0))
            .color(if active { accent } else { TEXT_SECONDARY }),
    )
    .fill(if active {
        with_alpha(accent, 26)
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
    .corner_radius(CornerRadius::same(10))
    .min_size(vec2(0.0, 26.0));
    let resp = ui.add(btn);
    if resp.hovered() {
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
