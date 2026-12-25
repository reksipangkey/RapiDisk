use crate::ui::icons::{paint_icon, IconKind};
use crate::ui::theme::{
    bold_font, with_alpha, ACCENT_CYAN, BG_CARD, BORDER_SUBTLE, STATUS_AMBER, STATUS_EMERALD,
    STATUS_ROSE, TEXT_PRIMARY, TEXT_SECONDARY,
};
use eframe::egui::{self, vec2, Align, Align2, Color32, CornerRadius, Margin, Order, Sense, Stroke};
use std::time::{Duration, Instant};

const TOAST_TTL: Duration = Duration::from_secs(4);
const MAX_TOASTS: usize = 4;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum ToastLevel {
    Success,
    Info,
    Warning,
    Error,
}

impl ToastLevel {
    fn accent(self) -> Color32 {
        match self {
            ToastLevel::Success => STATUS_EMERALD,
            ToastLevel::Info => ACCENT_CYAN,
            ToastLevel::Warning => STATUS_AMBER,
            ToastLevel::Error => STATUS_ROSE,
        }
    }

    fn icon(self) -> IconKind {
        match self {
            ToastLevel::Success => IconKind::CheckCircle,
            ToastLevel::Info => IconKind::Info,
            ToastLevel::Warning => IconKind::Warning,
            ToastLevel::Error => IconKind::Error,
        }
    }
}

struct ToastItem {
    id: u64,
    level: ToastLevel,
    title: String,
    detail: Option<String>,
    created_at: Instant,
}

/// Pengelola Floating Toast Notifications di pojok kanan bawah (hilang otomatis 4 detik).
#[derive(Default)]
pub struct ToastManager {
    next_id: u64,
    items: Vec<ToastItem>,
}

impl ToastManager {
    pub fn push(&mut self, level: ToastLevel, title: impl Into<String>, detail: Option<String>) {
        self.next_id += 1;
        self.items.push(ToastItem {
            id: self.next_id,
            level,
            title: title.into(),
            detail,
            created_at: Instant::now(),
        });
        if self.items.len() > MAX_TOASTS {
            let overflow = self.items.len() - MAX_TOASTS;
            self.items.drain(0..overflow);
        }
    }

    pub fn success(&mut self, title: impl Into<String>, detail: impl Into<Option<String>>) {
        self.push(ToastLevel::Success, title, detail.into());
    }

    pub fn info(&mut self, title: impl Into<String>, detail: impl Into<Option<String>>) {
        self.push(ToastLevel::Info, title, detail.into());
    }

    pub fn warning(&mut self, title: impl Into<String>, detail: impl Into<Option<String>>) {
        self.push(ToastLevel::Warning, title, detail.into());
    }

    pub fn error(&mut self, title: impl Into<String>, detail: impl Into<Option<String>>) {
        self.push(ToastLevel::Error, title, detail.into());
    }

    pub fn show(&mut self, ctx: &egui::Context) {
        let now = Instant::now();
        self.items
            .retain(|item| now.saturating_duration_since(item.created_at) < TOAST_TTL);

        if self.items.is_empty() {
            return;
        }

        // Pastikan animasi fade & bar progres berjalan halus
        ctx.request_repaint_after(Duration::from_millis(33));

        let mut dismissed_id: Option<u64> = None;

        // Area di-anchor ke pojok kanan bawah; isi disusun vertikal top-to-bottom
        // (toast terbaru di bagian bawah) agar tidak pernah terpotong di tepi bawah jendela.
        egui::Area::new(egui::Id::new("rapidisk_floating_toasts"))
            .anchor(Align2::RIGHT_BOTTOM, vec2(-20.0, -20.0))
            .order(Order::Foreground)
            .constrain(true)
            .interactable(true)
            .show(ctx, |ui| {
                ui.set_width(348.0);
                ui.with_layout(egui::Layout::top_down(Align::LEFT), |ui| {
                    ui.spacing_mut().item_spacing.y = 10.0;

                    for item in &self.items {
                        let elapsed = now
                            .saturating_duration_since(item.created_at)
                            .as_secs_f32();
                        let ttl = TOAST_TTL.as_secs_f32();
                        let remaining_ratio = (1.0 - elapsed / ttl).clamp(0.0, 1.0);

                        // Fade-in cepat 0.18s & fade-out 0.35s di akhir
                        let alpha_f = if elapsed < 0.18 {
                            elapsed / 0.18
                        } else if elapsed > ttl - 0.35 {
                            ((ttl - elapsed) / 0.35).clamp(0.0, 1.0)
                        } else {
                            1.0
                        };
                        let alpha = (alpha_f * 255.0) as u8;
                        let accent = item.level.accent();

                        let frame = egui::Frame::new()
                            .fill(with_alpha(BG_CARD, alpha.max(24)))
                            .stroke(Stroke::new(1.0_f32, with_alpha(BORDER_SUBTLE, alpha)))
                            .corner_radius(CornerRadius::same(10))
                            .inner_margin(Margin {
                                left: 14,
                                right: 12,
                                top: 12,
                                bottom: 14,
                            });

                        let response = frame.show(ui, |ui| {
                            ui.set_width(322.0);
                            ui.with_layout(egui::Layout::left_to_right(Align::TOP), |ui| {
                                ui.spacing_mut().item_spacing.x = 10.0;

                                // Ikon status di sisi kiri
                                let (icon_rect, _) =
                                    ui.allocate_exact_size(vec2(18.0, 18.0), Sense::hover());
                                paint_icon(
                                    ui.painter(),
                                    icon_rect,
                                    item.level.icon(),
                                    with_alpha(accent, alpha),
                                );

                                // Judul & deskripsi di tengah (dengan word-wrap rapi)
                                ui.allocate_ui_with_layout(
                                    vec2(262.0, 0.0),
                                    egui::Layout::top_down(Align::LEFT),
                                    |ui| {
                                        ui.spacing_mut().item_spacing.y = 3.0;
                                        ui.add(
                                            egui::Label::new(
                                                egui::RichText::new(&item.title)
                                                    .font(bold_font(13.0))
                                                    .color(with_alpha(TEXT_PRIMARY, alpha)),
                                            )
                                            .wrap(),
                                        );
                                        if let Some(detail) = &item.detail {
                                            ui.add(
                                                egui::Label::new(
                                                    egui::RichText::new(detail)
                                                        .size(12.0)
                                                        .color(with_alpha(TEXT_SECONDARY, alpha)),
                                                )
                                                .wrap(),
                                            );
                                        }
                                    },
                                );

                                // Tombol tutup (×) di kanan atas
                                let (close_rect, close_resp) =
                                    ui.allocate_exact_size(vec2(18.0, 18.0), Sense::click());
                                let close_color = if close_resp.hovered() {
                                    TEXT_PRIMARY
                                } else {
                                    TEXT_SECONDARY
                                };
                                paint_icon(
                                    ui.painter(),
                                    close_rect,
                                    IconKind::Close,
                                    with_alpha(close_color, alpha),
                                );
                                if close_resp.hovered() {
                                    ui.ctx().set_cursor_icon(egui::CursorIcon::PointingHand);
                                }
                                if close_resp.clicked() {
                                    dismissed_id = Some(item.id);
                                }
                            });
                        });

                        // Garis aksen progres tipis di bagian bawah kartu toast
                        let rect = response.response.rect;
                        let bar_rect = egui::Rect::from_min_max(
                            egui::pos2(rect.left() + 10.0, rect.bottom() - 3.0),
                            egui::pos2(
                                rect.left() + 10.0 + (rect.width() - 20.0) * remaining_ratio,
                                rect.bottom() - 1.0,
                            ),
                        );
                        ui.painter().rect_filled(
                            bar_rect,
                            CornerRadius::same(2),
                            with_alpha(accent, alpha),
                        );
                    }
                });
            });

        if let Some(id) = dismissed_id {
            self.items.retain(|i| i.id != id);
        }
    }
}
