use crate::core::cleaner::{CleanTarget, CleanerCategory};
use crate::core::disk_temp::{DiskHardwareInfo, DiskTempHealth, DiskTempStatus};
use crate::core::drives::{DriveHealth, DriveInfo};
use crate::core::format::{format_bytes, format_count};
use crate::core::temp_log::{now_unix_secs, DiskTempSeries, TempLogStore};
use crate::ui::icons::{paint_icon, IconKind};
use crate::ui::theme::{
    bold_font, card_frame, inset_frame, mono_font, with_alpha, ACCENT_CYAN, BG_CANVAS, BG_CARD,
    BG_CARD_HOVER, BG_INSET, BORDER_SUBTLE, STATUS_AMBER, STATUS_EMERALD, STATUS_ROSE, TEXT_MUTED,
    TEXT_PRIMARY, TEXT_SECONDARY,
};
use eframe::egui::{self, pos2, vec2, Align, Align2, Color32, CornerRadius, Margin, Sense, Stroke, StrokeKind};
use std::path::PathBuf;
use std::time::Instant;

const ANIM_DURATION_SECS: f32 = 0.65;
const STAGGER_STEP_SECS: f32 = 0.07;
const MAX_STAGGER_SECS: f32 = 0.35;

/// Kurva easing *cubic ease-out*: cepat di awal, melambat halus hingga berhenti presisi.
pub fn ease_out_cubic(t: f32) -> f32 {
    let u = 1.0 - t.clamp(0.0, 1.0);
    1.0 - u * u * u
}

/// Menghitung jeda stagger per indeks kartu drive (dibatasi maks 350 ms).
pub fn drive_stagger_delay(index: usize) -> f32 {
    (index as f32 * STAGGER_STEP_SECS).min(MAX_STAGGER_SECS)
}

/// Status animasi masuk (*entrance*) untuk seluruh grafik dan KPI di Tab Dasbor.
/// Hanya memicu repaint selama durasi animasi aktif agar CPU tetap 0% saat idle.
pub struct DashboardAnimState {
    started_at: Instant,
}

impl Default for DashboardAnimState {
    fn default() -> Self {
        Self::new()
    }
}

impl DashboardAnimState {
    pub fn new() -> Self {
        Self {
            started_at: Instant::now(),
        }
    }

    pub fn restart(&mut self) {
        self.started_at = Instant::now();
    }

    pub fn hero_factor(&self) -> f32 {
        let elapsed = self.started_at.elapsed().as_secs_f32();
        ease_out_cubic(elapsed / ANIM_DURATION_SECS)
    }

    pub fn drive_factor(&self, index: usize) -> f32 {
        let elapsed = self.started_at.elapsed().as_secs_f32();
        let delay = drive_stagger_delay(index);
        if elapsed <= delay {
            0.0
        } else {
            ease_out_cubic((elapsed - delay) / ANIM_DURATION_SECS)
        }
    }

    pub fn is_animating(&self, drive_count: usize) -> bool {
        let max_delay = if drive_count == 0 {
            0.0
        } else {
            drive_stagger_delay(drive_count - 1)
        };
        self.started_at.elapsed().as_secs_f32() < max_delay + ANIM_DURATION_SECS + 0.02
    }
}

pub enum DashboardAction {
    None,
    OpenCleaner,
    RescanAll,
    RequestAdminMode,
    OpenDriveExplorer(PathBuf),
    AnalyzeDrive(PathBuf),
    OpenTempLog(Option<String>),
}

#[allow(clippy::too_many_arguments)]
pub fn show_dashboard(
    ui: &mut egui::Ui,
    drives: &[DriveInfo],
    targets: &[CleanTarget],
    temp_log: &TempLogStore,
    is_admin: bool,
    is_scanning: bool,
    cumulative_reclaimed_bytes: u64,
    anim: &DashboardAnimState,
) -> DashboardAction {
    let mut action = DashboardAction::None;

    if anim.is_animating(drives.len()) {
        ui.ctx().request_repaint();
    }
    let hero_t = anim.hero_factor();

    let safe_bytes: u64 = targets
        .iter()
        .filter(|t| t.category == CleanerCategory::Safe)
        .map(|t| t.size_bytes)
        .sum();
    let safe_files: u64 = targets
        .iter()
        .filter(|t| t.category == CleanerCategory::Safe)
        .map(|t| t.file_count)
        .sum();

    let browser_bytes: u64 = targets
        .iter()
        .filter(|t| t.category == CleanerCategory::BrowserCreative)
        .map(|t| t.size_bytes)
        .sum();
    let browser_files: u64 = targets
        .iter()
        .filter(|t| t.category == CleanerCategory::BrowserCreative)
        .map(|t| t.file_count)
        .sum();

    let system_bytes: u64 = targets
        .iter()
        .filter(|t| t.category == CleanerCategory::System)
        .map(|t| t.size_bytes)
        .sum();
    let system_files: u64 = targets
        .iter()
        .filter(|t| t.category == CleanerCategory::System)
        .map(|t| t.file_count)
        .sum();

    let total_cleanable: u64 = targets.iter().map(|t| t.size_bytes).sum();
    let total_cleanable_files: u64 = targets.iter().map(|t| t.file_count).sum();
    let any_scanned = targets.iter().any(|t| t.scanned);

    // 1. Hero Card "Potensi Optimasi"
    card_frame().show(ui, |ui| {
        ui.set_width(ui.available_width());

        ui.horizontal(|ui| {
            // Sisi Kiri: KPI Utama
            ui.vertical(|ui| {
                ui.spacing_mut().item_spacing.y = 4.0;
                ui.horizontal(|ui| {
                    let (ic_rect, _) = ui.allocate_exact_size(vec2(18.0, 18.0), Sense::hover());
                    paint_icon(ui.painter(), ic_rect, IconKind::Cleaner, ACCENT_CYAN);
                    ui.label(
                        egui::RichText::new("POTENSI OPTIMASI RUANG")
                            .font(bold_font(11.0))
                            .color(ACCENT_CYAN),
                    );
                    if is_scanning {
                        ui.add_space(6.0);
                        ui.spinner();
                        ui.label(
                            egui::RichText::new("Memindai target aman...")
                                .size(11.5)
                                .color(TEXT_SECONDARY),
                        );
                    }
                });

                let animated_total = ((total_cleanable as f64) * (hero_t as f64)).round() as u64;
                let hero_value = if !any_scanned && is_scanning {
                    "Menghitung...".to_owned()
                } else {
                    format_bytes(animated_total)
                };
                let hero_color = if total_cleanable > 0 {
                    TEXT_PRIMARY
                } else {
                    STATUS_EMERALD
                };

                ui.label(
                    egui::RichText::new(hero_value)
                        .font(mono_font(28.0))
                        .color(hero_color),
                );

                let desc = if is_scanning && !any_scanned {
                    "Sedang menghitung ukuran fisik file sampah aman di disk Anda.".to_owned()
                } else if total_cleanable > 0 {
                    format!(
                        "{} file sampah aman siap dibersihkan ke Recycle Bin.",
                        format_count(total_cleanable_files)
                    )
                } else {
                    "Seluruh target pembersih aman saat ini sudah bersih.".to_owned()
                };
                ui.label(egui::RichText::new(desc).size(12.5).color(TEXT_SECONDARY));
            });

            // Sisi Kanan: Tombol Aksi Cepat
            ui.with_layout(egui::Layout::right_to_left(Align::Center), |ui| {
                ui.spacing_mut().item_spacing.x = 10.0;

                if primary_cyan_button(ui, "Buka Pembersih") {
                    action = DashboardAction::OpenCleaner;
                }
                if subtle_button(ui, "Pindai Ulang", IconKind::Refresh, !is_scanning) {
                    action = DashboardAction::RescanAll;
                }
            });
        });

        ui.add_space(10.0);

        // Bar Komposisi Tersegmentasi (Aman / Browser & Kreatif / Sistem) yang menyapu halus
        let sys_color = if is_admin { STATUS_EMERALD } else { STATUS_ROSE };
        paint_composition_bar(
            ui,
            &[
                (safe_bytes, STATUS_EMERALD),
                (browser_bytes, STATUS_AMBER),
                (system_bytes, sys_color),
            ],
            hero_t,
        );

        ui.add_space(10.0);

        // Pemecahan per Kategori + Total Pernah Dihemat (count-up halus)
        let anim_safe = ((safe_bytes as f64) * (hero_t as f64)).round() as u64;
        let anim_browser = ((browser_bytes as f64) * (hero_t as f64)).round() as u64;
        let anim_system = ((system_bytes as f64) * (hero_t as f64)).round() as u64;
        let anim_cumul = ((cumulative_reclaimed_bytes as f64) * (hero_t as f64)).round() as u64;

        ui.columns(4, |cols| {
            metric_mini_card(
                &mut cols[0],
                "Kategori Aman",
                &format_bytes(anim_safe),
                &format!("{} file • 6 target", format_count(safe_files)),
                STATUS_EMERALD,
            );
            metric_mini_card(
                &mut cols[1],
                "Browser & Kreatif",
                &format_bytes(anim_browser),
                &format!("{} file • 5 target", format_count(browser_files)),
                STATUS_AMBER,
            );
            metric_mini_card(
                &mut cols[2],
                "Sistem (Admin)",
                &format_bytes(anim_system),
                &if is_admin {
                    format!("{} file • Admin aktif", format_count(system_files))
                } else {
                    format!("{} file • Perlu Admin", format_count(system_files))
                },
                sys_color,
            );
            metric_mini_card(
                &mut cols[3],
                "Total Pernah Dihemat",
                &format_bytes(anim_cumul),
                "Kumulatif seluruh sesi (history.json)",
                ACCENT_CYAN,
            );
        });
    });

    ui.add_space(18.0);

    // 2. Judul Seksi Drive
    ui.horizontal(|ui| {
        ui.label(
            egui::RichText::new("Status Drive Lokal")
                .font(bold_font(15.5))
                .color(TEXT_PRIMARY),
        );
        ui.add_space(6.0);
        let critical_count = drives
            .iter()
            .filter(|d| d.health == DriveHealth::Critical)
            .count();
        let warning_count = drives
            .iter()
            .filter(|d| d.health == DriveHealth::Warning)
            .count();

        if critical_count > 0 {
            health_pill(
                ui,
                &format!("{critical_count} Kritis"),
                STATUS_ROSE,
            );
        }
        if warning_count > 0 {
            health_pill(
                ui,
                &format!("{warning_count} Waspada"),
                STATUS_AMBER,
            );
        }
        if critical_count == 0 && warning_count == 0 && !drives.is_empty() {
            health_pill(ui, "Semua Sehat", STATUS_EMERALD);
        }
    });

    ui.add_space(10.0);

    // 3. Grid Kartu Drive dengan Donut Gauge
    if drives.is_empty() {
        card_frame().show(ui, |ui| {
            ui.set_width(ui.available_width());
            ui.label(
                egui::RichText::new("Tidak ada drive lokal terdeteksi.")
                    .size(13.0)
                    .color(TEXT_SECONDARY),
            );
        });
    } else {
        let col_count = if ui.available_width() >= 1020.0 && drives.len() >= 3 {
            3
        } else if ui.available_width() >= 580.0 {
            2
        } else {
            1
        };

        for (row_idx, row) in drives.chunks(col_count).enumerate() {
            ui.columns(col_count, |cols| {
                for (i, drive) in row.iter().enumerate() {
                    let global_idx = row_idx * col_count + i;
                    let factor = anim.drive_factor(global_idx);
                    let series = temp_log.series_for_drive(drive);
                    if let Some(drv_act) = drive_card(&mut cols[i], drive, series, factor) {
                        action = drv_act;
                    }
                }
            });
            ui.add_space(14.0);
        }
    }

    action
}

fn drive_card(
    ui: &mut egui::Ui,
    drive: &DriveInfo,
    temp_series: Option<&DiskTempSeries>,
    anim_factor: f32,
) -> Option<DashboardAction> {
    let mut act = None;
    let health_color = match drive.health {
        DriveHealth::Healthy => STATUS_EMERALD,
        DriveHealth::Warning => STATUS_AMBER,
        DriveHealth::Critical => STATUS_ROSE,
    };

    card_frame().show(ui, |ui| {
        ui.set_width(ui.available_width());

        // Header kartu: Nama Drive + Filesystem + Badge Kesehatan
        ui.horizontal(|ui| {
            ui.label(
                egui::RichText::new(&drive.letter)
                    .font(bold_font(17.0))
                    .color(TEXT_PRIMARY),
            );
            ui.label(
                egui::RichText::new(if drive.is_removable {
                    format!("{} (USB)", drive.label)
                } else {
                    drive.label.clone()
                })
                .size(13.5)
                .color(TEXT_SECONDARY),
            );

            ui.with_layout(egui::Layout::right_to_left(Align::Center), |ui| {
                health_pill(ui, drive.health.label(), health_color);
                ui.add_space(4.0);
                egui::Frame::new()
                    .fill(BG_INSET)
                    .stroke(Stroke::new(1.0_f32, BORDER_SUBTLE))
                    .corner_radius(CornerRadius::same(5))
                    .inner_margin(Margin::symmetric(6, 2))
                    .show(ui, |ui| {
                        ui.label(
                            egui::RichText::new(&drive.filesystem)
                                .font(mono_font(10.0))
                                .color(TEXT_MUTED),
                        );
                    });
            });
        });

        ui.add_space(12.0);

        // Konten Utama: Donut Gauge di kiri + Detail Monospace di kanan
        ui.horizontal(|ui| {
            let animated_ratio = (drive.used_percent / 100.0) * anim_factor;
            let animated_pct = drive.used_percent * anim_factor;

            paint_donut_gauge(ui, animated_ratio, animated_pct, health_color);

            ui.add_space(10.0);

            ui.vertical(|ui| {
                ui.spacing_mut().item_spacing.y = 5.0;

                ui.label(
                    egui::RichText::new("Sisa Ruang")
                        .size(11.0)
                        .color(TEXT_MUTED),
                );
                ui.label(
                    egui::RichText::new(format!(
                        "{}  ({:.1}%)",
                        format_bytes(drive.free_bytes),
                        drive.free_percent
                    ))
                    .font(mono_font(14.5))
                    .color(health_color),
                );

                ui.add_space(2.0);

                ui.horizontal(|ui| {
                    ui.label(egui::RichText::new("Terpakai:").size(11.5).color(TEXT_MUTED));
                    ui.label(
                        egui::RichText::new(format_bytes(drive.used_bytes))
                            .font(mono_font(11.5))
                            .color(TEXT_PRIMARY),
                    );
                });
                ui.horizontal(|ui| {
                    ui.label(egui::RichText::new("Total:").size(11.5).color(TEXT_MUTED));
                    ui.label(
                        egui::RichText::new(format_bytes(drive.total_bytes))
                            .font(mono_font(11.5))
                            .color(TEXT_SECONDARY),
                    );
                });
            });
        });

        // Mini-grafik riwayat suhu & Min/Maks (tampil saat suhu tersedia di Mode Admin)
        if let (DiskTempStatus::Available(reading), Some(series)) =
            (&drive.hardware.temp, temp_series)
        {
            if !series.samples.is_empty() {
                ui.add_space(10.0);
                if drive_temp_sparkline_strip(ui, series, reading.health) {
                    act = Some(DashboardAction::OpenTempLog(Some(series.disk_key.clone())));
                }
            }
        }

        ui.add_space(12.0);

        // Footer kartu: Tombol Analisis & Explorer di kiri, Badge Suhu Disk di kanan
        ui.horizontal(|ui| {
            if subtle_accent_button(ui, "Analisis", IconKind::Analyzer, ACCENT_CYAN) {
                act = Some(DashboardAction::AnalyzeDrive(drive.root_path.clone()));
            }
            if subtle_button(ui, "Explorer", IconKind::FolderOpen, true) {
                act = Some(DashboardAction::OpenDriveExplorer(drive.root_path.clone()));
            }
            ui.with_layout(egui::Layout::right_to_left(Align::Center), |ui| {
                match drive_temp_badge(ui, &drive.hardware) {
                    TempBadgeClick::None => {}
                    TempBadgeClick::RequestAdmin => {
                        act = Some(DashboardAction::RequestAdminMode);
                    }
                    TempBadgeClick::OpenLog => {
                        let key = temp_series.map(|s| s.disk_key.clone());
                        act = Some(DashboardAction::OpenTempLog(key));
                    }
                }
            });
        });
    });

    act
}

enum TempBadgeClick {
    None,
    RequestAdmin,
    OpenLog,
}

/// Strip ringkas grafik sparkline suhu + Min/Maks + tren 1 menit pada kartu drive Dasbor.
/// Klik untuk langsung membuka grafik & log suhu lengkap di Tab Riwayat & Log.
fn drive_temp_sparkline_strip(
    ui: &mut egui::Ui,
    series: &DiskTempSeries,
    health: DiskTempHealth,
) -> bool {
    let now = now_unix_secs();
    let Some(stats) = series.stats_for_window(Some(3600), now) else {
        return false;
    };

    let line_color = match health {
        DiskTempHealth::Normal => STATUS_EMERALD,
        DiskTempHealth::Warm => STATUS_AMBER,
        DiskTempHealth::Hot => STATUS_ROSE,
    };

    let desired = vec2(ui.available_width(), 28.0);
    let (rect, resp) = ui.allocate_exact_size(desired, Sense::click());
    let hovered = resp.hovered();
    if hovered {
        ui.ctx().set_cursor_icon(egui::CursorIcon::PointingHand);
    }

    let painter = ui.painter();
    painter.rect_filled(
        rect,
        CornerRadius::same(7),
        if hovered { BG_CARD_HOVER } else { BG_INSET },
    );
    painter.rect_stroke(
        rect,
        CornerRadius::same(7),
        Stroke::new(
            1.0_f32,
            if hovered {
                with_alpha(line_color, 110)
            } else {
                BORDER_SUBTLE
            },
        ),
        StrokeKind::Inside,
    );

    // Teks kanan: Min / Maks + delta 1 mnt
    let delta_text = match stats.delta_1m {
        Some(d) if d > 0 => format!(" +{d}°"),
        Some(d) if d < 0 => format!(" {d}°"),
        _ => String::new(),
    };
    let delta_color = match stats.delta_1m {
        Some(d) if d >= 6 => STATUS_ROSE,
        Some(d) if d >= 2 => STATUS_AMBER,
        Some(d) if d <= -2 => STATUS_EMERALD,
        _ => TEXT_MUTED,
    };

    let minmax_str = format!("Min {}°  Maks {}°", stats.min_c, stats.max_c);
    let mm_galley = painter.layout_no_wrap(minmax_str, mono_font(10.0), TEXT_SECONDARY);
    let delta_galley = if !delta_text.is_empty() {
        Some(painter.layout_no_wrap(delta_text, bold_font(10.0), delta_color))
    } else {
        None
    };

    let right_pad = 8.0;
    let delta_w = delta_galley.as_ref().map(|g| g.size().x).unwrap_or(0.0);
    let text_total_w = mm_galley.size().x + delta_w + 10.0;

    if let Some(dg) = delta_galley {
        painter.galley(
            pos2(rect.right() - right_pad - dg.size().x, rect.center().y - dg.size().y * 0.5),
            dg,
            Color32::TRANSPARENT,
        );
    }
    painter.galley(
        pos2(
            rect.right() - right_pad - delta_w - mm_galley.size().x,
            rect.center().y - mm_galley.size().y * 0.5,
        ),
        mm_galley,
        Color32::TRANSPARENT,
    );

    // Area Sparkline di sisi kiri
    let spark_rect = egui::Rect::from_min_max(
        pos2(rect.left() + 8.0, rect.top() + 5.0),
        pos2(
            (rect.right() - right_pad - text_total_w).max(rect.left() + 28.0),
            rect.bottom() - 5.0,
        ),
    );
    let recent_start = series.samples.len().saturating_sub(36);
    let recent = &series.samples[recent_start..];
    if recent.len() >= 2 && spark_rect.width() >= 18.0 {
        let lo = (stats.min_c as f32 - 2.0).min(stats.current_c as f32 - 2.0);
        let hi = (stats.max_c as f32 + 2.0).max(lo + 6.0);
        let span = (hi - lo).max(1.0);
        let n = (recent.len() - 1) as f32;

        let mut pts = Vec::with_capacity(recent.len());
        for (idx, s) in recent.iter().enumerate() {
            let x = spark_rect.left() + (idx as f32 / n) * spark_rect.width();
            let norm = ((s.temp_c as f32 - lo) / span).clamp(0.0, 1.0);
            let y = spark_rect.bottom() - norm * spark_rect.height();
            pts.push((pos2(x, y), s.temp_c, s.health_enum()));
        }
        for pair in pts.windows(2) {
            let (p0, _, h0) = pair[0];
            let (p1, _, h1) = pair[1];
            let seg_col = match (h0, h1) {
                (DiskTempHealth::Hot, _) | (_, DiskTempHealth::Hot) => STATUS_ROSE,
                (DiskTempHealth::Warm, _) | (_, DiskTempHealth::Warm) => STATUS_AMBER,
                _ => STATUS_EMERALD,
            };
            painter.line_segment([p0, p1], Stroke::new(3.0_f32, with_alpha(seg_col, 40)));
            painter.line_segment([p0, p1], Stroke::new(1.5_f32, seg_col));
        }
        // Tandai titik hanya saat suhu berubah pada status Hangat/Panas serta titik ujung terbaru
        let mut last_mark_x = f32::NEG_INFINITY;
        for (i, &(pt, temp_c, h)) in pts.iter().enumerate() {
            let is_last = i + 1 == pts.len();
            let changed = i == 0 || temp_c != pts[i - 1].1 || h != pts[i - 1].2;
            if is_last
                || (changed && h != DiskTempHealth::Normal && (pt.x - last_mark_x).abs() >= 4.5)
            {
                let c = match h {
                    DiskTempHealth::Normal => STATUS_EMERALD,
                    DiskTempHealth::Warm => STATUS_AMBER,
                    DiskTempHealth::Hot => STATUS_ROSE,
                };
                painter.circle_filled(pt, if is_last { 2.6 } else { 2.2 }, c);
                last_mark_x = pt.x;
            }
        }
    } else if let Some(s) = recent.last() {
        painter.line_segment(
            [
                pos2(spark_rect.left(), spark_rect.center().y),
                pos2(spark_rect.right(), spark_rect.center().y),
            ],
            Stroke::new(1.2_f32, with_alpha(line_color, 130)),
        );
        let _ = s;
    }

    let resp = resp.on_hover_text(
        "Riwayat suhu 1 jam terakhir (auto-record tiap 5 dtk di semua tab).\nKlik untuk membuka grafik detail & tabel log suhu.",
    );
    resp.clicked()
}

/// Badge pill suhu disk di sudut kanan bawah kartu drive lengkap dengan tooltip detail hardware.
fn drive_temp_badge(ui: &mut egui::Ui, hw: &DiskHardwareInfo) -> TempBadgeClick {
    match &hw.temp {
        DiskTempStatus::Available(reading) => {
            let color = match reading.health {
                DiskTempHealth::Normal => STATUS_EMERALD,
                DiskTempHealth::Warm => STATUS_AMBER,
                DiskTempHealth::Hot => STATUS_ROSE,
            };
            let label = format!("{} °C", reading.temp_c);
            let galley = ui
                .painter()
                .layout_no_wrap(label, mono_font(12.0), color);
            let desired = vec2(galley.size().x + 30.0, 28.0);
            let (rect, resp) = ui.allocate_exact_size(desired, Sense::click());
            if resp.hovered() {
                ui.ctx().set_cursor_icon(egui::CursorIcon::PointingHand);
            }

            let painter = ui.painter();
            painter.rect_filled(
                rect,
                CornerRadius::same(7),
                with_alpha(color, if resp.hovered() { 36 } else { 22 }),
            );
            painter.rect_stroke(
                rect,
                CornerRadius::same(7),
                Stroke::new(1.0_f32, with_alpha(color, 95)),
                StrokeKind::Inside,
            );
            let ic_rect = egui::Rect::from_center_size(
                pos2(rect.left() + 13.0, rect.center().y),
                vec2(13.5, 13.5),
            );
            paint_icon(painter, ic_rect, IconKind::Thermometer, color);
            painter.galley(
                pos2(rect.left() + 23.0, rect.center().y - galley.size().y * 0.5),
                galley,
                Color32::TRANSPARENT,
            );

            let resp = resp.on_hover_ui(|ui| {
                ui.set_max_width(300.0);
                ui.spacing_mut().item_spacing.y = 4.0;
                ui.label(
                    egui::RichText::new(format!(
                        "Suhu Disk: {} °C ({})",
                        reading.temp_c,
                        reading.health.label()
                    ))
                    .font(bold_font(12.5))
                    .color(color),
                );
                if let Some(model) = &hw.model {
                    ui.label(
                        egui::RichText::new(format!("Model: {model}"))
                            .size(11.5)
                            .color(TEXT_PRIMARY),
                    );
                }
                let mut dev_parts = Vec::new();
                if let Some(num) = hw.physical_disk_number {
                    dev_parts.push(format!("PhysicalDrive{num}"));
                }
                if let Some(bus) = &hw.bus_type {
                    dev_parts.push(format!("Bus: {bus}"));
                }
                if !dev_parts.is_empty() {
                    ui.label(
                        egui::RichText::new(dev_parts.join(" • "))
                            .font(mono_font(10.5))
                            .color(TEXT_SECONDARY),
                    );
                }
                if !reading.extra_sensors.is_empty() {
                    let extras: Vec<String> = reading
                        .extra_sensors
                        .iter()
                        .map(|t| format!("{t} °C"))
                        .collect();
                    ui.label(
                        egui::RichText::new(format!("Sensor tambahan: {}", extras.join(", ")))
                            .size(11.0)
                            .color(TEXT_SECONDARY),
                    );
                }
                let (warn_c, hot_c, from_sensor) = reading.effective_thresholds();
                let thresh_kind = if from_sensor {
                    "Ambang sensor"
                } else {
                    "Ambang standar"
                };
                ui.label(
                    egui::RichText::new(format!(
                        "{thresh_kind}: Hangat {warn_c} °C • Panas {hot_c} °C"
                    ))
                    .size(11.0)
                    .color(TEXT_MUTED),
                );
                ui.label(
                    egui::RichText::new(format!(
                        "Sumber: {} • Klik untuk buka Log Suhu",
                        reading.source.label()
                    ))
                    .size(10.5)
                    .color(TEXT_MUTED),
                );
            });

            if resp.clicked() {
                TempBadgeClick::OpenLog
            } else {
                TempBadgeClick::None
            }
        }
        DiskTempStatus::RequiresAdmin => {
            let label = "Suhu (Admin)";
            let desired = vec2(96.0, 28.0);
            let (rect, resp) = ui.allocate_exact_size(desired, Sense::click());

            let hovered = resp.hovered();
            let fg = if hovered { ACCENT_CYAN } else { TEXT_SECONDARY };
            let bg = if hovered {
                with_alpha(ACCENT_CYAN, 20)
            } else {
                BG_INSET
            };
            let border = if hovered {
                with_alpha(ACCENT_CYAN, 110)
            } else {
                BORDER_SUBTLE
            };

            let painter = ui.painter();
            painter.rect_filled(rect, CornerRadius::same(7), bg);
            painter.rect_stroke(
                rect,
                CornerRadius::same(7),
                Stroke::new(1.0_f32, border),
                StrokeKind::Inside,
            );
            let ic_rect = egui::Rect::from_center_size(
                pos2(rect.left() + 13.0, rect.center().y),
                vec2(13.0, 13.0),
            );
            paint_icon(painter, ic_rect, IconKind::Thermometer, fg);
            painter.text(
                pos2(rect.left() + 23.0, rect.center().y),
                Align2::LEFT_CENTER,
                label,
                bold_font(10.5),
                fg,
            );

            if hovered {
                ui.ctx().set_cursor_icon(egui::CursorIcon::PointingHand);
            }
            let resp = resp.on_hover_ui(|ui| {
                ui.set_max_width(270.0);
                ui.label(
                    egui::RichText::new("Suhu Disk Memerlukan Mode Admin")
                        .font(bold_font(12.0))
                        .color(ACCENT_CYAN),
                );
                ui.label(
                    egui::RichText::new(
                        "Kernel Windows mewajibkan hak akses Administrator untuk membaca sensor NVMe/SMART. Klik untuk beralih ke Mode Admin (UAC).",
                    )
                    .size(11.0)
                    .color(TEXT_SECONDARY),
                );
                if let Some(num) = hw.physical_disk_number {
                    ui.label(
                        egui::RichText::new(format!("Perangkat terpetakan: PhysicalDrive{num}"))
                            .font(mono_font(10.5))
                            .color(TEXT_MUTED),
                    );
                }
            });
            if resp.clicked() {
                TempBadgeClick::RequestAdmin
            } else {
                TempBadgeClick::None
            }
        }
        DiskTempStatus::Unavailable => {
            let desired = vec2(52.0, 28.0);
            let (rect, resp) = ui.allocate_exact_size(desired, Sense::hover());
            let painter = ui.painter();
            painter.rect_filled(rect, CornerRadius::same(7), BG_INSET);
            painter.rect_stroke(
                rect,
                CornerRadius::same(7),
                Stroke::new(1.0_f32, BORDER_SUBTLE),
                StrokeKind::Inside,
            );
            let ic_rect = egui::Rect::from_center_size(
                pos2(rect.left() + 13.0, rect.center().y),
                vec2(13.0, 13.0),
            );
            paint_icon(painter, ic_rect, IconKind::Thermometer, TEXT_MUTED);
            painter.text(
                pos2(rect.left() + 23.0, rect.center().y),
                Align2::LEFT_CENTER,
                "N/A",
                mono_font(10.5),
                TEXT_MUTED,
            );

            resp.on_hover_ui(|ui| {
                ui.set_max_width(260.0);
                ui.label(
                    egui::RichText::new("Sensor Suhu Tidak Tersedia")
                        .font(bold_font(12.0))
                        .color(TEXT_PRIMARY),
                );
                if let Some(model) = &hw.model {
                    ui.label(
                        egui::RichText::new(format!("Model: {model}"))
                            .size(11.0)
                            .color(TEXT_SECONDARY),
                    );
                }
                ui.label(
                    egui::RichText::new(
                        "Perangkat atau enclosure USB ini tidak mengekspos sensor suhu ke Windows.",
                    )
                    .size(11.0)
                    .color(TEXT_MUTED),
                );
            });
            TempBadgeClick::None
        }
    }
}

/// Menggambar Ring / Donut Gauge melingkar tajam via `egui::Painter`.
fn paint_donut_gauge(ui: &mut egui::Ui, progress: f32, display_pct: f32, active_color: Color32) {
    let size = 92.0;
    let (rect, _) = ui.allocate_exact_size(vec2(size, size), Sense::hover());
    let painter = ui.painter();
    let center = rect.center();
    let radius = 37.0;
    let thickness = 8.5;

    // 1. Track lingkaran penuh
    painter.circle_stroke(center, radius, Stroke::new(thickness, BG_INSET));
    painter.circle_stroke(
        center,
        radius + thickness * 0.5,
        Stroke::new(1.0_f32, with_alpha(BORDER_SUBTLE, 140)),
    );

    // 2. Busur aktif (mulai dari jam 12 searah jarum jam)
    let clamped = progress.clamp(0.0, 1.0);
    if clamped > 0.005 {
        let start_angle = -std::f32::consts::FRAC_PI_2;
        let sweep = std::f32::consts::TAU * clamped;
        let segments = ((clamped * 64.0).ceil() as usize).max(8);

        let mut points = Vec::with_capacity(segments + 1);
        for i in 0..=segments {
            let a = start_angle + sweep * (i as f32 / segments as f32);
            points.push(pos2(center.x + radius * a.cos(), center.y + radius * a.sin()));
        }

        // Glow lembut di belakang busur
        painter.add(egui::Shape::line(
            points.clone(),
            Stroke::new(thickness + 3.5, with_alpha(active_color, 34)),
        ));
        // Busur utama
        painter.add(egui::Shape::line(points, Stroke::new(thickness, active_color)));

        // Ujung membulat (rounded caps)
        let cap_r = thickness * 0.5;
        let p_start = pos2(
            center.x + radius * start_angle.cos(),
            center.y + radius * start_angle.sin(),
        );
        let end_angle = start_angle + sweep;
        let p_end = pos2(
            center.x + radius * end_angle.cos(),
            center.y + radius * end_angle.sin(),
        );
        painter.circle_filled(p_start, cap_r, active_color);
        painter.circle_filled(p_end, cap_r, active_color);
    }

    // 3. Teks persentase di tengah Donut
    painter.text(
        pos2(center.x, center.y - 5.0),
        Align2::CENTER_CENTER,
        format!("{:.0}%", display_pct.clamp(0.0, 100.0)),
        bold_font(16.0),
        TEXT_PRIMARY,
    );
    painter.text(
        pos2(center.x, center.y + 11.0),
        Align2::CENTER_CENTER,
        "terpakai",
        egui::FontId::proportional(9.5),
        TEXT_MUTED,
    );
}

fn metric_mini_card(
    ui: &mut egui::Ui,
    title: &str,
    value: &str,
    subtitle: &str,
    accent: Color32,
) {
    inset_frame().show(ui, |ui| {
        ui.set_width(ui.available_width());
        ui.spacing_mut().item_spacing.y = 3.0;
        ui.label(egui::RichText::new(title).size(11.0).color(TEXT_MUTED));
        ui.label(
            egui::RichText::new(value)
                .font(mono_font(14.5))
                .color(accent),
        );
        ui.label(egui::RichText::new(subtitle).size(10.5).color(TEXT_SECONDARY));
    });
}

fn health_pill(ui: &mut egui::Ui, label: &str, color: Color32) {
    egui::Frame::new()
        .fill(with_alpha(color, 26))
        .stroke(Stroke::new(1.0_f32, with_alpha(color, 90)))
        .corner_radius(CornerRadius::same(12))
        .inner_margin(Margin::symmetric(8, 2))
        .show(ui, |ui| {
            ui.label(egui::RichText::new(label).font(bold_font(10.5)).color(color));
        });
}

fn primary_cyan_button(ui: &mut egui::Ui, label: &str) -> bool {
    let btn = egui::Button::new(
        egui::RichText::new(label)
            .font(bold_font(13.0))
            .color(BG_CANVAS),
    )
    .fill(ACCENT_CYAN)
    .stroke(Stroke::NONE)
    .corner_radius(CornerRadius::same(8))
    .min_size(vec2(0.0, 34.0));
    let resp = ui.add(btn);
    if resp.hovered() {
        ui.ctx().set_cursor_icon(egui::CursorIcon::PointingHand);
    }
    resp.clicked()
}

fn subtle_accent_button(ui: &mut egui::Ui, label: &str, icon: IconKind, accent: Color32) -> bool {
    icon_text_button(
        ui,
        label,
        icon,
        accent,
        with_alpha(accent, 22),
        with_alpha(accent, 90),
        true,
    )
}

fn subtle_button(ui: &mut egui::Ui, label: &str, icon: IconKind, enabled: bool) -> bool {
    icon_text_button(
        ui,
        label,
        icon,
        if enabled { TEXT_PRIMARY } else { TEXT_MUTED },
        BG_INSET,
        BORDER_SUBTLE,
        enabled,
    )
}

fn icon_text_button(
    ui: &mut egui::Ui,
    label: &str,
    icon: IconKind,
    fg: Color32,
    bg: Color32,
    border: Color32,
    enabled: bool,
) -> bool {
    let galley = ui
        .painter()
        .layout_no_wrap(label.to_owned(), bold_font(12.0), fg);
    let desired = vec2(galley.size().x + 36.0, 30.0);
    let sense = if enabled { Sense::click() } else { Sense::hover() };
    let (rect, resp) = ui.allocate_exact_size(desired, sense);

    let fill = if enabled && resp.hovered() {
        BG_CARD_HOVER
    } else if !enabled {
        BG_CARD
    } else {
        bg
    };

    let painter = ui.painter();
    painter.rect_filled(rect, CornerRadius::same(7), fill);
    painter.rect_stroke(
        rect,
        CornerRadius::same(7),
        Stroke::new(1.0_f32, border),
        StrokeKind::Inside,
    );

    let icon_rect = egui::Rect::from_center_size(
        pos2(rect.left() + 15.0, rect.center().y),
        vec2(13.5, 13.5),
    );
    paint_icon(painter, icon_rect, icon, fg);
    painter.galley(
        pos2(rect.left() + 26.0, rect.center().y - galley.size().y * 0.5),
        galley,
        Color32::TRANSPARENT,
    );

    if enabled && resp.hovered() {
        ui.ctx().set_cursor_icon(egui::CursorIcon::PointingHand);
    }
    enabled && resp.clicked()
}

/// Bar komposisi horizontal tersegmentasi pada Hero Card (menyapu halus mengikuti `anim_t`).
fn paint_composition_bar(ui: &mut egui::Ui, segments: &[(u64, Color32)], anim_t: f32) {
    let w = ui.available_width();
    let (rect, _) = ui.allocate_exact_size(vec2(w, 7.0), Sense::hover());
    let painter = ui.painter();

    painter.rect_filled(rect, CornerRadius::same(4), BG_INSET);
    painter.rect_stroke(
        rect,
        CornerRadius::same(4),
        Stroke::new(1.0_f32, with_alpha(BORDER_SUBTLE, 140)),
        StrokeKind::Inside,
    );

    let total: u64 = segments.iter().map(|(v, _)| *v).sum();
    if total == 0 || anim_t <= 0.005 {
        return;
    }

    let inner = rect.shrink(1.0);
    let active_total_w = inner.width() * anim_t.clamp(0.0, 1.0);
    let mut cursor_x = inner.left();

    for &(val, color) in segments {
        if val == 0 {
            continue;
        }
        let seg_w = ((val as f64 / total as f64) * active_total_w as f64) as f32;
        if seg_w < 1.5 {
            continue;
        }
        let right_x = (cursor_x + seg_w).min(inner.right());
        let seg_rect = egui::Rect::from_min_max(
            pos2(cursor_x, inner.top()),
            pos2(right_x, inner.bottom()),
        );
        painter.rect_filled(seg_rect, CornerRadius::same(3), color);
        cursor_x = right_x + 1.5;
        if cursor_x >= inner.right() {
            break;
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn test_ease_out_cubic_boundaries_and_monotonic() {
        assert_eq!(ease_out_cubic(0.0), 0.0);
        assert_eq!(ease_out_cubic(1.0), 1.0);
        assert_eq!(ease_out_cubic(-0.5), 0.0);
        assert_eq!(ease_out_cubic(1.5), 1.0);

        let mid = ease_out_cubic(0.5);
        assert!(mid > 0.5 && mid < 1.0, "ease-out harus lebih cepat di paruh awal: {mid}");

        let mut prev = 0.0;
        for step in 1..=20 {
            let cur = ease_out_cubic(step as f32 / 20.0);
            assert!(cur >= prev);
            prev = cur;
        }
    }

    #[test]
    fn test_stagger_delay_capped() {
        assert_eq!(drive_stagger_delay(0), 0.0);
        assert!((drive_stagger_delay(1) - 0.07).abs() < 1e-5);
        assert!((drive_stagger_delay(2) - 0.14).abs() < 1e-5);
        assert!((drive_stagger_delay(12) - MAX_STAGGER_SECS).abs() < 1e-5);
    }
}
