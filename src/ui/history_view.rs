use crate::core::disk_temp::{
    effective_thresholds, DiskTempHealth, DEFAULT_HOT_THRESHOLD_C, DEFAULT_WARM_THRESHOLD_C,
};
use crate::core::format::{format_bytes, format_count};
use crate::core::history::{HistoryEntry, HistoryKind, HistoryStore};
use crate::core::temp_log::{
    format_short_clock, format_unix_timestamp, now_unix_secs, DiskTempSeries, TempLogStore,
    TempSample,
};
use crate::ui::icons::{paint_icon, IconKind};
use crate::ui::theme::{
    bold_font, card_frame, inset_frame, mono_font, with_alpha, ACCENT_CYAN, BG_CANVAS, BG_CARD,
    BG_INSET, BORDER_SUBTLE, STATUS_AMBER, STATUS_EMERALD, STATUS_ROSE, TEXT_MUTED, TEXT_PRIMARY,
    TEXT_SECONDARY,
};
use eframe::egui::{
    self, pos2, vec2, Align, Align2, Color32, CornerRadius, Margin, Sense, Stroke, StrokeKind,
};

const SERIES_PALETTE: [Color32; 5] = [
    ACCENT_CYAN,
    STATUS_EMERALD,
    STATUS_AMBER,
    Color32::from_rgb(0xA7, 0x8B, 0xFA),
    Color32::from_rgb(0xF4, 0x72, 0xB6),
];

#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub enum HistorySubTab {
    #[default]
    ActivityLog,
    TempLog,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub enum TempTimeWindow {
    Min15,
    #[default]
    Hour1,
    Hour6,
    Hour24,
}

impl TempTimeWindow {
    pub const ALL: [TempTimeWindow; 4] = [
        TempTimeWindow::Min15,
        TempTimeWindow::Hour1,
        TempTimeWindow::Hour6,
        TempTimeWindow::Hour24,
    ];

    pub fn label(self) -> &'static str {
        match self {
            TempTimeWindow::Min15 => "15 Menit",
            TempTimeWindow::Hour1 => "1 Jam",
            TempTimeWindow::Hour6 => "6 Jam",
            TempTimeWindow::Hour24 => "24 Jam",
        }
    }

    pub fn secs(self) -> u64 {
        match self {
            TempTimeWindow::Min15 => 15 * 60,
            TempTimeWindow::Hour1 => 60 * 60,
            TempTimeWindow::Hour6 => 6 * 60 * 60,
            TempTimeWindow::Hour24 => 24 * 60 * 60,
        }
    }
}

pub enum HistoryAction {
    None,
    CopyLog(String),
    OpenConfigFolder,
    ClearHistory,
    ExportTempCsv(String),
    CopyTempLog(String),
    ClearTempLog,
    RequestAdminMode,
}

pub struct HistoryUiState {
    pub sub_tab: HistorySubTab,
    pub filter: Option<HistoryKind>,
    pub confirm_clear: bool,
    pub temp_disk_filter: Option<String>,
    pub temp_window: TempTimeWindow,
    pub temp_only_changes: bool,
    pub confirm_clear_temp: bool,
}

impl Default for HistoryUiState {
    fn default() -> Self {
        Self {
            sub_tab: HistorySubTab::ActivityLog,
            filter: None,
            confirm_clear: false,
            temp_disk_filter: None,
            temp_window: TempTimeWindow::Hour1,
            temp_only_changes: true,
            confirm_clear_temp: false,
        }
    }
}

pub fn show_history_view(
    ui: &mut egui::Ui,
    store: &HistoryStore,
    temp_log: &TempLogStore,
    state: &mut HistoryUiState,
    is_admin: bool,
) -> HistoryAction {
    // Switcher Sub-Tab: Log Aktivitas vs Log Suhu Drive
    ui.horizontal(|ui| {
        ui.spacing_mut().item_spacing.x = 8.0;
        let act_lbl = format!("Log Aktivitas ({})", format_count(store.entries.len() as u64));
        if subtab_pill(
            ui,
            &act_lbl,
            state.sub_tab == HistorySubTab::ActivityLog,
            ACCENT_CYAN,
        ) {
            state.sub_tab = HistorySubTab::ActivityLog;
        }
        let temp_lbl = format!("Log Suhu Drive ({} disk)", temp_log.series.len());
        if subtab_pill(
            ui,
            &temp_lbl,
            state.sub_tab == HistorySubTab::TempLog,
            STATUS_EMERALD,
        ) {
            state.sub_tab = HistorySubTab::TempLog;
        }
    });

    ui.add_space(12.0);

    match state.sub_tab {
        HistorySubTab::ActivityLog => show_activity_log_subtab(ui, store, state),
        HistorySubTab::TempLog => show_temp_log_subtab(ui, temp_log, state, is_admin),
    }
}

fn show_activity_log_subtab(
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
            "Dry-Run, Pembersih, Analyzer, Duplikat & Relokasi",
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
                        "Setiap sesi Simulasi, Pembersihan, Hapus Duplikat, Salin Cepat, dan Relokasi otomatis dicatat di sini.",
                    )
                    .size(12.5)
                    .color(TEXT_SECONDARY),
                );
                ui.add_space(28.0);
            });
        });
    } else {
        for entry in filtered {
            history_row(ui, entry);
            ui.add_space(8.0);
        }
    }

    action
}

fn show_temp_log_subtab(
    ui: &mut egui::Ui,
    temp_log: &TempLogStore,
    state: &mut HistoryUiState,
    is_admin: bool,
) -> HistoryAction {
    let mut action = HistoryAction::None;

    // Validasi filter disk bila sudah terhapus
    if let Some(fk) = &state.temp_disk_filter {
        if !temp_log.series.iter().any(|s| &s.disk_key == fk) {
            state.temp_disk_filter = None;
        }
    }

    if temp_log.series.is_empty() {
        card_frame().show(ui, |ui| {
            ui.set_width(ui.available_width());
            ui.vertical_centered(|ui| {
                ui.add_space(28.0);
                let (ic_box, _) = ui.allocate_exact_size(vec2(52.0, 52.0), Sense::hover());
                ui.painter().rect_filled(
                    ic_box,
                    CornerRadius::same(14),
                    with_alpha(ACCENT_CYAN, 20),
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
                    IconKind::Thermometer,
                    ACCENT_CYAN,
                );
                ui.add_space(10.0);
                if !is_admin {
                    ui.label(
                        egui::RichText::new("Perekaman Log Suhu Memerlukan Mode Admin")
                            .font(bold_font(15.5))
                            .color(TEXT_PRIMARY),
                    );
                    ui.label(
                        egui::RichText::new(
                            "Aktifkan Mode Admin agar RapiDisk dapat merekam suhu seluruh SSD NVMe & HDD SATA tiap 5 detik di semua tab (termasuk saat Salin Cepat & Scan Duplikat).",
                        )
                        .size(12.5)
                        .color(TEXT_SECONDARY),
                    );
                    ui.add_space(12.0);
                    let adm_btn = egui::Button::new(
                        egui::RichText::new("Aktifkan Mode Admin")
                            .font(bold_font(12.5))
                            .color(BG_CANVAS),
                    )
                    .fill(ACCENT_CYAN)
                    .stroke(Stroke::NONE)
                    .corner_radius(CornerRadius::same(8))
                    .min_size(vec2(170.0, 34.0));
                    let r = ui.add(adm_btn);
                    if r.hovered() {
                        ui.ctx().set_cursor_icon(egui::CursorIcon::PointingHand);
                    }
                    if r.clicked() {
                        action = HistoryAction::RequestAdminMode;
                    }
                } else {
                    ui.label(
                        egui::RichText::new("Menunggu Sampel Suhu Pertama...")
                            .font(bold_font(15.5))
                            .color(TEXT_PRIMARY),
                    );
                    ui.label(
                        egui::RichText::new(
                            "Perekaman berjalan otomatis setiap 5 detik dan disimpan di temp_log.json.",
                        )
                        .size(12.5)
                        .color(TEXT_SECONDARY),
                    );
                }
                ui.add_space(28.0);
            });
        });
        return action;
    }

    let now = now_unix_secs();
    let window_secs = state.temp_window.secs();

    // 1. Toolbar Filter Disk + Rentang Waktu + Aksi Ekspor
    card_frame().show(ui, |ui| {
        ui.set_width(ui.available_width());

        ui.horizontal_wrapped(|ui| {
            ui.spacing_mut().item_spacing.x = 6.0;
            ui.spacing_mut().item_spacing.y = 6.0;

            if filter_pill(
                ui,
                "Semua Disk",
                state.temp_disk_filter.is_none(),
                ACCENT_CYAN,
            ) {
                state.temp_disk_filter = None;
            }
            for (idx, s) in temp_log.series.iter().enumerate() {
                let col = SERIES_PALETTE[idx % SERIES_PALETTE.len()];
                let active = state.temp_disk_filter.as_deref() == Some(s.disk_key.as_str());
                let cur_str = s
                    .samples
                    .last()
                    .map(|smp| format!("{} ({}°C)", s.short_label(), smp.temp_c))
                    .unwrap_or_else(|| s.short_label());
                if filter_pill(ui, &cur_str, active, col) {
                    state.temp_disk_filter = Some(s.disk_key.clone());
                }
            }
        });

        ui.add_space(10.0);

        ui.horizontal_wrapped(|ui| {
            ui.spacing_mut().item_spacing.x = 6.0;
            ui.label(
                egui::RichText::new("Rentang:")
                    .font(bold_font(11.5))
                    .color(TEXT_SECONDARY),
            );
            for w in TempTimeWindow::ALL {
                if filter_pill(ui, w.label(), state.temp_window == w, STATUS_EMERALD) {
                    state.temp_window = w;
                }
            }

            ui.with_layout(egui::Layout::right_to_left(Align::Center), |ui| {
                ui.spacing_mut().item_spacing.x = 6.0;

                if state.confirm_clear_temp {
                    if ui
                        .add(
                            egui::Button::new(
                                egui::RichText::new("Ya, Hapus")
                                    .font(bold_font(11.0))
                                    .color(TEXT_PRIMARY),
                            )
                            .fill(STATUS_ROSE)
                            .stroke(Stroke::NONE)
                            .corner_radius(CornerRadius::same(7)),
                        )
                        .clicked()
                    {
                        state.confirm_clear_temp = false;
                        action = HistoryAction::ClearTempLog;
                    }
                    if ui
                        .add(
                            egui::Button::new(egui::RichText::new("Batal").size(11.0))
                                .fill(BG_INSET)
                                .stroke(Stroke::new(1.0_f32, BORDER_SUBTLE))
                                .corner_radius(CornerRadius::same(7)),
                        )
                        .clicked()
                    {
                        state.confirm_clear_temp = false;
                    }
                } else {
                    if ui
                        .add(
                            egui::Button::new(
                                egui::RichText::new("Bersihkan")
                                    .size(11.5)
                                    .color(STATUS_ROSE),
                            )
                            .fill(with_alpha(STATUS_ROSE, 18))
                            .stroke(Stroke::new(1.0_f32, with_alpha(STATUS_ROSE, 75)))
                            .corner_radius(CornerRadius::same(7)),
                        )
                        .clicked()
                    {
                        state.confirm_clear_temp = true;
                    }
                }

                let copy_btn = egui::Button::new(
                    egui::RichText::new("Salin Log")
                        .font(bold_font(11.5))
                        .color(TEXT_PRIMARY),
                )
                .fill(BG_INSET)
                .stroke(Stroke::new(1.0_f32, BORDER_SUBTLE))
                .corner_radius(CornerRadius::same(7));
                if ui.add(copy_btn).clicked() {
                    action = HistoryAction::CopyTempLog(
                        temp_log.format_plain_log(state.temp_disk_filter.as_deref(), 200),
                    );
                }

                let csv_btn = egui::Button::new(
                    egui::RichText::new("Ekspor CSV")
                        .font(bold_font(11.5))
                        .color(ACCENT_CYAN),
                )
                .fill(with_alpha(ACCENT_CYAN, 22))
                .stroke(Stroke::new(1.0_f32, with_alpha(ACCENT_CYAN, 95)))
                .corner_radius(CornerRadius::same(7));
                let csv_resp = ui.add(csv_btn);
                if csv_resp.hovered() {
                    ui.ctx().set_cursor_icon(egui::CursorIcon::PointingHand);
                }
                if csv_resp.clicked() {
                    action = HistoryAction::ExportTempCsv(
                        temp_log.format_csv(state.temp_disk_filter.as_deref()),
                    );
                }
            });
        });

        if !is_admin {
            ui.add_space(8.0);
            ui.horizontal(|ui| {
                ui.label(
                    egui::RichText::new(
                        "Menampilkan data tersimpan dari sesi sebelumnya. Aktifkan Mode Admin untuk melanjutkan perekaman live.",
                    )
                    .size(11.0)
                    .color(STATUS_AMBER),
                );
                if ui
                    .add(
                        egui::Button::new(
                            egui::RichText::new("Mode Admin")
                                .font(bold_font(10.5))
                                .color(ACCENT_CYAN),
                        )
                        .fill(with_alpha(ACCENT_CYAN, 20))
                        .stroke(Stroke::new(1.0_f32, with_alpha(ACCENT_CYAN, 85)))
                        .corner_radius(CornerRadius::same(6)),
                    )
                    .clicked()
                {
                    action = HistoryAction::RequestAdminMode;
                }
            });
        }
    });

    ui.add_space(12.0);

    // Kumpulkan seri yang aktif ditampilkan
    let active_series: Vec<(usize, &DiskTempSeries)> = temp_log
        .series
        .iter()
        .enumerate()
        .filter(|(_, s)| {
            state
                .temp_disk_filter
                .as_deref()
                .map(|fk| s.disk_key == fk)
                .unwrap_or(true)
        })
        .collect();

    // 2. Ringkasan 4 KPI Suhu (berdasarkan disk terpilih atau agregat seluruh disk)
    let mut overall_cur: Option<(i16, Option<i16>)> = None;
    let mut overall_min = i16::MAX;
    let mut overall_max = i16::MIN;
    let mut peak_ts: u64 = 0;
    let mut peak_disk = String::new();
    let mut sum_avg = 0.0f64;
    let mut count_avg = 0usize;

    for (_, s) in &active_series {
        if let Some(st) = s.stats_for_window(Some(window_secs), now) {
            if overall_cur.map(|(c, _)| st.current_c > c).unwrap_or(true) {
                overall_cur = Some((st.current_c, st.delta_1m));
            }
            if st.min_c < overall_min {
                overall_min = st.min_c;
            }
            if st.max_c >= overall_max {
                overall_max = st.max_c;
                peak_ts = st.peak_ts_secs;
                peak_disk = s.short_label();
            }
            sum_avg += st.avg_c as f64 * st.sample_count as f64;
            count_avg += st.sample_count;
        }
    }

    if let Some((cur_c, delta_1m)) = overall_cur {
        let delta_sub = match delta_1m {
            Some(d) if d > 0 => format!("+{d} °C dalam 1 menit terakhir"),
            Some(d) if d < 0 => format!("{d} °C dalam 1 menit terakhir"),
            _ => "Stabil dalam 1 menit terakhir".to_owned(),
        };
        let avg_val = if count_avg > 0 {
            format!("{:.1} °C", sum_avg / count_avg as f64)
        } else {
            "-".to_owned()
        };
        let peak_sub = if peak_ts > 0 {
            format!("{} pada {}", peak_disk, format_short_clock(peak_ts))
        } else {
            "-".to_owned()
        };

        ui.columns(4, |cols| {
            kpi_card(
                &mut cols[0],
                if active_series.len() == 1 {
                    "Suhu Saat Ini"
                } else {
                    "Suhu Tertinggi Kini"
                },
                &format!("{cur_c} °C"),
                &delta_sub,
                if cur_c >= 60 {
                    STATUS_ROSE
                } else if cur_c >= 48 {
                    STATUS_AMBER
                } else {
                    STATUS_EMERALD
                },
            );
            kpi_card(
                &mut cols[1],
                "Minimum",
                &format!("{overall_min} °C"),
                &format!("Dalam {} terakhir", state.temp_window.label()),
                ACCENT_CYAN,
            );
            kpi_card(
                &mut cols[2],
                "Rata-Rata",
                &avg_val,
                &format!("{} sampel tercatat", format_count(count_avg as u64)),
                TEXT_PRIMARY,
            );
            kpi_card(
                &mut cols[3],
                "Puncak (Maks)",
                &format!("{overall_max} °C"),
                &peak_sub,
                if overall_max >= 60 {
                    STATUS_ROSE
                } else if overall_max >= 48 {
                    STATUS_AMBER
                } else {
                    STATUS_EMERALD
                },
            );
        });
        ui.add_space(12.0);
    }

    // 3. Grafik Garis Riwayat Suhu Interaktif
    card_frame().show(ui, |ui| {
        ui.set_width(ui.available_width());
        ui.horizontal_wrapped(|ui| {
            ui.label(
                egui::RichText::new("Grafik Tren Suhu Drive")
                    .font(bold_font(14.0))
                    .color(TEXT_PRIMARY),
            );
            ui.label(
                egui::RichText::new("(arahkan kursor ke grafik untuk membaca detail per waktu)")
                    .size(11.0)
                    .color(TEXT_MUTED),
            );
            ui.with_layout(egui::Layout::right_to_left(Align::Center), |ui| {
                ui.spacing_mut().item_spacing.x = 10.0;
                // Legenda status warna titik suhu (Normal / Hangat / Panas)
                for (lbl, col) in [
                    ("Panas", STATUS_ROSE),
                    ("Hangat", STATUS_AMBER),
                    ("Normal", STATUS_EMERALD),
                ] {
                    ui.horizontal(|ui| {
                        ui.spacing_mut().item_spacing.x = 4.0;
                        let (dot, _) = ui.allocate_exact_size(vec2(8.0, 8.0), Sense::hover());
                        ui.painter().circle_filled(dot.center(), 3.5, col);
                        ui.label(
                            egui::RichText::new(lbl)
                                .font(bold_font(10.5))
                                .color(col),
                        );
                    });
                }

                // Legenda garis disk saat menampilkan lebih dari 1 disk atau label disk aktif
                if !active_series.is_empty() {
                    ui.label(
                        egui::RichText::new("│")
                            .size(11.0)
                            .color(BORDER_SUBTLE),
                    );
                    for (orig_idx, s) in active_series.iter().rev() {
                        let col = SERIES_PALETTE[*orig_idx % SERIES_PALETTE.len()];
                        ui.horizontal(|ui| {
                            ui.spacing_mut().item_spacing.x = 4.0;
                            if active_series.len() > 1 {
                                let (bar, _) =
                                    ui.allocate_exact_size(vec2(12.0, 8.0), Sense::hover());
                                ui.painter().line_segment(
                                    [
                                        pos2(bar.left(), bar.center().y),
                                        pos2(bar.right(), bar.center().y),
                                    ],
                                    Stroke::new(2.2_f32, col),
                                );
                            }
                            ui.label(
                                egui::RichText::new(s.short_label())
                                    .font(bold_font(11.0))
                                    .color(TEXT_SECONDARY),
                            );
                        });
                    }
                }
            });
        });

        ui.add_space(8.0);
        paint_temperature_chart(ui, &active_series, window_secs, now);
    });

    ui.add_space(12.0);

    // 4. Tabel Catatan Perubahan / Log Suhu
    card_frame().show(ui, |ui| {
        ui.set_width(ui.available_width());
        ui.horizontal(|ui| {
            ui.label(
                egui::RichText::new("Catatan Log Suhu")
                    .font(bold_font(14.0))
                    .color(TEXT_PRIMARY),
            );
            ui.with_layout(egui::Layout::right_to_left(Align::Center), |ui| {
                let mut only_chg = state.temp_only_changes;
                if ui
                    .checkbox(
                        &mut only_chg,
                        egui::RichText::new("Hanya tampilkan saat suhu berubah (Δ ≠ 0)")
                            .size(11.5)
                            .color(TEXT_SECONDARY),
                    )
                    .changed()
                {
                    state.temp_only_changes = only_chg;
                }
            });
        });

        ui.add_space(8.0);

        // Kumpulkan baris log dengan delta terhadap sampel sebelumnya pada disk yang sama
        let cutoff = now.saturating_sub(window_secs);
        struct LogRow<'a> {
            ts: u64,
            series: &'a DiskTempSeries,
            color: Color32,
            sample: TempSample,
            delta_prev: Option<i16>,
        }

        let mut rows: Vec<LogRow<'_>> = Vec::new();
        for &(orig_idx, s) in &active_series {
            let col = SERIES_PALETTE[orig_idx % SERIES_PALETTE.len()];
            let mut prev_temp: Option<i16> = None;
            for &smp in &s.samples {
                let delta = prev_temp.map(|p| smp.temp_c - p);
                prev_temp = Some(smp.temp_c);
                if smp.ts_secs < cutoff {
                    continue;
                }
                if state.temp_only_changes && delta == Some(0) {
                    continue;
                }
                rows.push(LogRow {
                    ts: smp.ts_secs,
                    series: s,
                    color: col,
                    sample: smp,
                    delta_prev: delta,
                });
            }
        }
        rows.sort_by(|a, b| b.ts.cmp(&a.ts).then_with(|| a.series.disk_key.cmp(&b.series.disk_key)));

        if rows.is_empty() {
            ui.label(
                egui::RichText::new("Belum ada perubahan suhu pada rentang waktu ini.")
                    .size(12.0)
                    .color(TEXT_MUTED),
            );
        } else {
            inset_frame().show(ui, |ui| {
                ui.set_width(ui.available_width());
                egui::ScrollArea::vertical()
                    .id_salt("temp_log_table_scroll")
                    .max_height(260.0)
                    .auto_shrink([false, true])
                    .show(ui, |ui| {
                        for (i, r) in rows.iter().take(200).enumerate() {
                            if i > 0 {
                                ui.add_space(4.0);
                            }
                            ui.horizontal(|ui| {
                                ui.label(
                                    egui::RichText::new(format_unix_timestamp(r.ts))
                                        .font(mono_font(11.0))
                                        .color(TEXT_MUTED),
                                );
                                ui.add_space(8.0);
                                let (dot, _) =
                                    ui.allocate_exact_size(vec2(7.0, 7.0), Sense::hover());
                                ui.painter().circle_filled(dot.center(), 3.0, r.color);
                                ui.label(
                                    egui::RichText::new(r.series.display_name())
                                        .font(bold_font(11.5))
                                        .color(TEXT_PRIMARY),
                                );

                                ui.with_layout(
                                    egui::Layout::right_to_left(Align::Center),
                                    |ui| {
                                        ui.spacing_mut().item_spacing.x = 8.0;
                                        let h = r.sample.health_enum();
                                        let hc = match h {
                                            DiskTempHealth::Normal => STATUS_EMERALD,
                                            DiskTempHealth::Warm => STATUS_AMBER,
                                            DiskTempHealth::Hot => STATUS_ROSE,
                                        };
                                        pill(ui, h.label(), hc);

                                        if let Some(d) = r.delta_prev {
                                            let (d_str, d_col) = if d > 0 {
                                                (
                                                    format!("+{d} °C"),
                                                    if d >= 3 { STATUS_ROSE } else { STATUS_AMBER },
                                                )
                                            } else if d < 0 {
                                                (format!("{d} °C"), STATUS_EMERALD)
                                            } else {
                                                ("0 °C".to_owned(), TEXT_MUTED)
                                            };
                                            ui.label(
                                                egui::RichText::new(d_str)
                                                    .font(mono_font(11.0))
                                                    .color(d_col),
                                            );
                                        }

                                        ui.label(
                                            egui::RichText::new(format!("{} °C", r.sample.temp_c))
                                                .font(mono_font(12.0))
                                                .color(hc),
                                        );
                                    },
                                );
                            });
                        }
                    });
            });
        }
    });

    action
}

fn paint_temperature_chart(
    ui: &mut egui::Ui,
    active_series: &[(usize, &DiskTempSeries)],
    window_secs: u64,
    now: u64,
) {
    let desired = vec2(ui.available_width(), 220.0);
    let (outer_rect, resp) = ui.allocate_exact_size(desired, Sense::hover());
    let painter = ui.painter();

    painter.rect_filled(outer_rect, CornerRadius::same(10), BG_INSET);
    painter.rect_stroke(
        outer_rect,
        CornerRadius::same(10),
        Stroke::new(1.0_f32, BORDER_SUBTLE),
        StrokeKind::Inside,
    );

    let plot = egui::Rect::from_min_max(
        pos2(outer_rect.left() + 44.0, outer_rect.top() + 14.0),
        pos2(outer_rect.right() - 16.0, outer_rect.bottom() - 26.0),
    );
    if plot.width() < 40.0 || plot.height() < 40.0 {
        return;
    }

    let cutoff = now.saturating_sub(window_secs);
    let mut min_t = i16::MAX;
    let mut max_t = i16::MIN;
    let mut min_ts = u64::MAX;
    let mut max_ts = 0u64;

    for (_, s) in active_series {
        for smp in &s.samples {
            if smp.ts_secs < cutoff {
                continue;
            }
            min_t = min_t.min(smp.temp_c);
            max_t = max_t.max(smp.temp_c);
            min_ts = min_ts.min(smp.ts_secs);
            max_ts = max_ts.max(smp.ts_secs);
        }
    }

    if min_t == i16::MAX {
        painter.text(
            plot.center(),
            Align2::CENTER_CENTER,
            "Belum ada sampel pada rentang waktu ini.",
            egui::FontId::proportional(12.0),
            TEXT_MUTED,
        );
        return;
    }

    let y_min = ((min_t as f32 - 5.0) / 5.0).floor() * 5.0;
    let y_max = (((max_t as f32 + 5.0) / 5.0).ceil() * 5.0).max(y_min + 15.0);
    let y_span = (y_max - y_min).max(1.0);

    let t_start = min_ts;
    let t_end = max_ts.max(t_start + 5);
    let t_span = (t_end - t_start) as f32;

    // Grid horizontal + label sumbu Y (°C)
    let y_steps = 4usize;
    for i in 0..=y_steps {
        let frac = i as f32 / y_steps as f32;
        let val = y_min + frac * y_span;
        let y = plot.bottom() - frac * plot.height();
        painter.line_segment(
            [pos2(plot.left(), y), pos2(plot.right(), y)],
            Stroke::new(1.0_f32, with_alpha(BORDER_SUBTLE, 140)),
        );
        painter.text(
            pos2(plot.left() - 6.0, y),
            Align2::RIGHT_CENTER,
            format!("{val:.0}°"),
            mono_font(9.5),
            TEXT_MUTED,
        );
    }

    // Garis panduan ambang Hangat & Panas (pakai ambang sensor jika 1 disk, atau standar 48/60 °C)
    let (warn_line_c, hot_line_c) = if active_series.len() == 1 {
        let (w, h, _) =
            effective_thresholds(active_series[0].1.warning_c, active_series[0].1.critical_c);
        (w as f32, h as f32)
    } else {
        (
            DEFAULT_WARM_THRESHOLD_C as f32,
            DEFAULT_HOT_THRESHOLD_C as f32,
        )
    };
    if warn_line_c >= y_min && warn_line_c <= y_max {
        let y_warn = plot.bottom() - ((warn_line_c - y_min) / y_span) * plot.height();
        paint_dashed_h_line(
            painter,
            plot.left(),
            plot.right(),
            y_warn,
            Stroke::new(1.0_f32, with_alpha(STATUS_AMBER, 85)),
        );
        painter.text(
            pos2(plot.right() - 4.0, y_warn - 3.0),
            Align2::RIGHT_BOTTOM,
            format!("Hangat {:.0}°", warn_line_c),
            mono_font(9.0),
            with_alpha(STATUS_AMBER, 175),
        );
    }
    if hot_line_c >= y_min && hot_line_c <= y_max {
        let y_hot = plot.bottom() - ((hot_line_c - y_min) / y_span) * plot.height();
        paint_dashed_h_line(
            painter,
            plot.left(),
            plot.right(),
            y_hot,
            Stroke::new(1.0_f32, with_alpha(STATUS_ROSE, 105)),
        );
        painter.text(
            pos2(plot.right() - 4.0, y_hot - 3.0),
            Align2::RIGHT_BOTTOM,
            format!("Panas {:.0}°", hot_line_c),
            mono_font(9.0),
            with_alpha(STATUS_ROSE, 195),
        );
    }

    // Label sumbu X (awal, tengah, akhir)
    let x_marks = [
        (0.0_f32, t_start),
        (0.5_f32, t_start + (t_end - t_start) / 2),
        (1.0_f32, t_end),
    ];
    for (frac, ts) in x_marks {
        let x = plot.left() + frac * plot.width();
        let align = if frac <= 0.01 {
            Align2::LEFT_TOP
        } else if frac >= 0.99 {
            Align2::RIGHT_TOP
        } else {
            Align2::CENTER_TOP
        };
        painter.text(
            pos2(x, plot.bottom() + 6.0),
            align,
            format_short_clock(ts),
            mono_font(9.5),
            TEXT_MUTED,
        );
    }

    let single_series = active_series.len() == 1;

    // Gambar garis kurva & titik status suhu untuk tiap disk
    for &(orig_idx, s) in active_series {
        let series_col = SERIES_PALETTE[orig_idx % SERIES_PALETTE.len()];
        let mut pts: Vec<(egui::Pos2, TempSample)> = Vec::new();
        for &smp in &s.samples {
            if smp.ts_secs < cutoff {
                continue;
            }
            let x = plot.left() + ((smp.ts_secs - t_start) as f32 / t_span) * plot.width();
            let y = plot.bottom() - ((smp.temp_c as f32 - y_min) / y_span) * plot.height();
            pts.push((pos2(x, y), smp));
        }

        // 1) Garis penghubung antar titik
        if pts.len() >= 2 {
            if single_series {
                // Pada mode 1 disk, warnai segmen garis mengikuti status suhu tertinggi di segmen tsb
                for pair in pts.windows(2) {
                    let (p0, s0) = pair[0];
                    let (p1, s1) = pair[1];
                    let seg_health = max_temp_health(s0.health_enum(), s1.health_enum());
                    let seg_col = temp_health_color(seg_health);
                    painter.line_segment([p0, p1], Stroke::new(4.2_f32, with_alpha(seg_col, 34)));
                    painter.line_segment([p0, p1], Stroke::new(2.0_f32, seg_col));
                }
            } else {
                // Pada mode multi-disk, pertahankan warna garis per-disk agar jalur mudah dibedakan
                let line_pts: Vec<egui::Pos2> = pts.iter().map(|(p, _)| *p).collect();
                painter.add(egui::Shape::line(
                    line_pts.clone(),
                    Stroke::new(3.6_f32, with_alpha(series_col, 28)),
                ));
                painter.add(egui::Shape::line(
                    line_pts,
                    Stroke::new(1.8_f32, with_alpha(series_col, 210)),
                ));
            }
        }

        // 2) Titik sampel hanya ditempatkan saat suhu/status berubah (Δ ≠ 0) + titik ujung terbaru
        let mut last_normal_x = f32::NEG_INFINITY;
        let total = pts.len();
        for (i, &(pt, smp)) in pts.iter().enumerate() {
            let is_last = i + 1 == total;
            let health = smp.health_enum();
            let changed = if i == 0 {
                health != DiskTempHealth::Normal
            } else {
                smp.temp_c != pts[i - 1].1.temp_c || smp.health != pts[i - 1].1.health
            };

            if !changed && !is_last {
                continue;
            }
            if !is_last && health == DiskTempHealth::Normal && (pt.x - last_normal_x).abs() < 4.5 {
                continue;
            }

            let dot_col = temp_health_color(health);
            match health {
                DiskTempHealth::Hot => {
                    painter.circle_filled(pt, 6.2, with_alpha(dot_col, 50));
                    painter.circle_filled(pt, 4.2, BG_INSET);
                    painter.circle_filled(pt, if is_last { 3.8 } else { 3.2 }, dot_col);
                }
                DiskTempHealth::Warm => {
                    painter.circle_filled(pt, 5.6, with_alpha(dot_col, 44));
                    painter.circle_filled(pt, 3.9, BG_INSET);
                    painter.circle_filled(pt, if is_last { 3.6 } else { 3.0 }, dot_col);
                }
                DiskTempHealth::Normal => {
                    painter.circle_filled(pt, if is_last { 4.2 } else { 3.2 }, BG_INSET);
                    painter.circle_filled(pt, if is_last { 3.4 } else { 2.3 }, dot_col);
                    last_normal_x = pt.x;
                }
            }
        }
    }

    // Crosshair interaktif saat kursor berada di atas grafik
    if let Some(hover_pos) = resp.hover_pos() {
        if plot.contains(hover_pos) {
            let frac = ((hover_pos.x - plot.left()) / plot.width()).clamp(0.0, 1.0);
            let hover_ts = t_start + (frac * t_span).round() as u64;
            painter.line_segment(
                [pos2(hover_pos.x, plot.top()), pos2(hover_pos.x, plot.bottom())],
                Stroke::new(1.0_f32, with_alpha(TEXT_SECONDARY, 120)),
            );

            // Sorot titik terdekat pada grafik dengan warna status suhunya
            for &(_, s) in active_series {
                if let Some(nearest) = s
                    .samples
                    .iter()
                    .filter(|smp| smp.ts_secs >= cutoff)
                    .min_by_key(|smp| smp.ts_secs.abs_diff(hover_ts))
                {
                    let nx =
                        plot.left() + ((nearest.ts_secs - t_start) as f32 / t_span) * plot.width();
                    let ny = plot.bottom()
                        - ((nearest.temp_c as f32 - y_min) / y_span) * plot.height();
                    let npt = pos2(nx, ny);
                    let hc = temp_health_color(nearest.health_enum());
                    painter.circle_filled(npt, 7.5, with_alpha(hc, 55));
                    painter.circle_stroke(npt, 5.2, Stroke::new(1.5_f32, TEXT_PRIMARY));
                    painter.circle_filled(npt, 3.8, hc);
                }
            }

            resp.on_hover_ui_at_pointer(|ui| {
                ui.label(
                    egui::RichText::new(format_unix_timestamp(hover_ts))
                        .font(mono_font(10.5))
                        .color(TEXT_SECONDARY),
                );
                for &(_, s) in active_series {
                    if let Some(nearest) = s
                        .samples
                        .iter()
                        .filter(|smp| smp.ts_secs >= cutoff)
                        .min_by_key(|smp| smp.ts_secs.abs_diff(hover_ts))
                    {
                        let health = nearest.health_enum();
                        let hc = temp_health_color(health);
                        ui.horizontal(|ui| {
                            let (dot, _) =
                                ui.allocate_exact_size(vec2(7.0, 7.0), Sense::hover());
                            ui.painter().circle_filled(dot.center(), 3.2, hc);
                            ui.label(
                                egui::RichText::new(format!("{}:", s.short_label()))
                                    .font(bold_font(11.0))
                                    .color(TEXT_PRIMARY),
                            );
                            ui.label(
                                egui::RichText::new(format!(
                                    "{} °C ({})",
                                    nearest.temp_c,
                                    health.label()
                                ))
                                .font(mono_font(11.0))
                                .color(hc),
                            );
                        });
                    }
                }
            });
        }
    }
}

fn temp_health_color(health: DiskTempHealth) -> Color32 {
    match health {
        DiskTempHealth::Normal => STATUS_EMERALD,
        DiskTempHealth::Warm => STATUS_AMBER,
        DiskTempHealth::Hot => STATUS_ROSE,
    }
}

fn max_temp_health(a: DiskTempHealth, b: DiskTempHealth) -> DiskTempHealth {
    match (a, b) {
        (DiskTempHealth::Hot, _) | (_, DiskTempHealth::Hot) => DiskTempHealth::Hot,
        (DiskTempHealth::Warm, _) | (_, DiskTempHealth::Warm) => DiskTempHealth::Warm,
        _ => DiskTempHealth::Normal,
    }
}

fn paint_dashed_h_line(
    painter: &egui::Painter,
    x_start: f32,
    x_end: f32,
    y: f32,
    stroke: Stroke,
) {
    let dash = 6.0_f32;
    let gap = 4.0_f32;
    let mut x = x_start;
    while x < x_end {
        let nx = (x + dash).min(x_end);
        painter.line_segment([pos2(x, y), pos2(nx, y)], stroke);
        x += dash + gap;
    }
}

fn history_row(ui: &mut egui::Ui, entry: &HistoryEntry) {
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
                        &format!("{} skip", format_count(entry.skipped_locked)),
                        STATUS_AMBER,
                    );
                }
                if entry.files_affected > 0 {
                    pill(
                        ui,
                        &format!("{} file", format_count(entry.files_affected)),
                        TEXT_SECONDARY,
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
        ui.label(egui::RichText::new(value).font(mono_font(19.0)).color(accent));
        ui.label(egui::RichText::new(sub).size(11.0).color(TEXT_SECONDARY));
    });
}

fn subtab_pill(ui: &mut egui::Ui, label: &str, active: bool, accent: Color32) -> bool {
    let btn = egui::Button::new(
        egui::RichText::new(label)
            .font(bold_font(12.5))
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
            with_alpha(accent, 115)
        } else {
            BORDER_SUBTLE
        },
    ))
    .corner_radius(CornerRadius::same(9))
    .min_size(vec2(0.0, 32.0));
    let resp = ui.add(btn);
    if resp.hovered() {
        ui.ctx().set_cursor_icon(egui::CursorIcon::PointingHand);
    }
    resp.clicked()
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
