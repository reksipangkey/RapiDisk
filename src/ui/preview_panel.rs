use crate::core::format::{format_bytes, format_duration_secs};
use crate::core::preview::{PreviewCategory, PreviewData};
use crate::core::safety::{check_delete_safety, SafetyDecision};
use crate::ui::analyzer_view::PendingAnalyzerDelete;
use crate::ui::icons::{paint_icon, IconKind};
use crate::ui::theme::{
    bold_font, inset_frame, mono_font, with_alpha, ACCENT_CYAN, BG_CANVAS, BG_CARD, BG_INSET,
    BG_SIDEBAR, BORDER_SUBTLE, STATUS_AMBER, STATUS_EMERALD, STATUS_ROSE, TEXT_MUTED, TEXT_PRIMARY,
    TEXT_SECONDARY,
};
use eframe::egui::{
    self, pos2, vec2, Align, Align2, Color32, ColorImage, CornerRadius, Margin, Sense, Stroke,
    StrokeKind, TextureHandle, TextureOptions,
};
use std::path::PathBuf;

pub enum PreviewAction {
    None,
    Close,
    NavigatePrev,
    NavigateNext,
    OpenDefaultApp(PathBuf),
    SelectInExplorer(PathBuf),
    RequestDelete(PendingAnalyzerDelete),
}

#[derive(Default)]
pub struct PreviewUiState {
    pub is_open: bool,
    pub lightbox_open: bool,
    pub request_id: u64,
    pub loading: bool,
    pub selected_path: Option<PathBuf>,
    pub data: Option<PreviewData>,
    pub texture: Option<TextureHandle>,
}

impl PreviewUiState {
    pub fn close(&mut self) {
        self.is_open = false;
        self.lightbox_open = false;
        self.loading = false;
        self.selected_path = None;
        self.data = None;
        self.texture = None;
    }

    pub fn begin_load(&mut self, path: PathBuf) -> u64 {
        self.request_id = self.request_id.wrapping_add(1);
        self.is_open = true;
        self.loading = true;
        self.selected_path = Some(path);
        // Bersihkan tekstur lama agar RAM/VRAM segera dilepas
        self.texture = None;
        self.data = None;
        self.request_id
    }

    pub fn apply_loaded(&mut self, ctx: &egui::Context, request_id: u64, data: PreviewData) {
        if request_id != self.request_id || !self.is_open {
            return;
        }
        self.loading = false;
        self.texture = data.image.as_ref().map(|px| {
            let color_img = ColorImage::from_rgba_unmultiplied([px.width, px.height], &px.rgba);
            ctx.load_texture(
                format!("rapidisk_preview_{request_id}"),
                color_img,
                TextureOptions::LINEAR,
            )
        });
        self.data = Some(data);
    }
}

/// Panel Pratinjau Sisi Kanan (*Inspector*, dapat diperbesar/diperkecil secara dinamis
/// dengan menyeret tepi kirinya) pada Tab Analisis Disk.
pub fn show_preview_inspector_panel(
    ctx: &egui::Context,
    state: &mut PreviewUiState,
    position_info: Option<(usize, usize)>,
    whitelist: &[PathBuf],
) -> PreviewAction {
    if !state.is_open {
        return PreviewAction::None;
    }

    let mut action = PreviewAction::None;
    let max_panel_w = (ctx.screen_rect().width() * 0.65).max(380.0);

    egui::SidePanel::right("rapidisk_preview_inspector")
        .resizable(true)
        .default_width(360.0)
        .width_range(290.0..=max_panel_w)
        .frame(
            egui::Frame::new()
                .fill(BG_SIDEBAR)
                .stroke(Stroke::new(1.0_f32, BORDER_SUBTLE))
                .inner_margin(Margin::symmetric(16, 18)),
        )
        .show(ctx, |ui| {
            // 1. Header Panel: Kategori + Prev/Next + Tombol Tutup
            ui.horizontal(|ui| {
                let (cat_label, cat_color) = state
                    .data
                    .as_ref()
                    .map(|d| (d.category.label(), category_color(d.category)))
                    .unwrap_or(("Pratinjau", ACCENT_CYAN));
                pill(ui, cat_label, cat_color);

                if let Some((idx, total)) = position_info {
                    ui.label(
                        egui::RichText::new(format!("{} / {}", idx + 1, total))
                            .font(mono_font(11.0))
                            .color(TEXT_MUTED),
                    );
                }

                ui.with_layout(egui::Layout::right_to_left(Align::Center), |ui| {
                    ui.spacing_mut().item_spacing.x = 4.0;

                    // Tombol tutup (×)
                    let (close_rect, close_resp) =
                        ui.allocate_exact_size(vec2(26.0, 26.0), Sense::click());
                    ui.painter().rect_filled(
                        close_rect,
                        CornerRadius::same(6),
                        if close_resp.hovered() {
                            BG_CARD
                        } else {
                            BG_INSET
                        },
                    );
                    ui.painter().rect_stroke(
                        close_rect,
                        CornerRadius::same(6),
                        Stroke::new(1.0_f32, BORDER_SUBTLE),
                        StrokeKind::Inside,
                    );
                    paint_icon(
                        ui.painter(),
                        close_rect.shrink(6.0),
                        IconKind::Close,
                        if close_resp.hovered() {
                            TEXT_PRIMARY
                        } else {
                            TEXT_SECONDARY
                        },
                    );
                    if close_resp.hovered() {
                        ui.ctx().set_cursor_icon(egui::CursorIcon::PointingHand);
                    }
                    if close_resp.clicked() {
                        action = PreviewAction::Close;
                    }

                    // Tombol Berikutnya (→) & Sebelumnya (←)
                    let has_nav = position_info.map(|(_, t)| t > 1).unwrap_or(false);
                    if nav_small_button(ui, "→", has_nav, "File berikutnya (Panah Kanan)") {
                        action = PreviewAction::NavigateNext;
                    }
                    if nav_small_button(ui, "←", has_nav, "File sebelumnya (Panah Kiri)") {
                        action = PreviewAction::NavigatePrev;
                    }
                });
            });

            ui.add_space(12.0);

            // 2. Konten Scrollable Tengah (Visual + Metadata)
            let bottom_reserved = 104.0;
            let scroll_h = (ui.available_height() - bottom_reserved).max(160.0);
            // Tinggi pratinjau ikut membesar secara dinamis saat pengguna melebarkan panel
            let max_canvas_h = (scroll_h * 0.68).clamp(210.0, 560.0);
            let preview_h = (ui.available_width() * 0.72).clamp(210.0, max_canvas_h);

            egui::ScrollArea::vertical()
                .max_height(scroll_h)
                .auto_shrink([false, false])
                .show(ui, |ui| {
                    // Area Visual Pratinjau
                    if state.loading {
                        show_loading_canvas(ui, preview_h);
                    } else if let Some(tex) = &state.texture {
                        let is_video = state
                            .data
                            .as_ref()
                            .map(|d| d.category == PreviewCategory::Video)
                            .unwrap_or(false);
                        let duration = state.data.as_ref().and_then(|d| d.duration_secs);
                        if show_texture_canvas(ui, tex, preview_h, is_video, duration) {
                            state.lightbox_open = true;
                        }
                    } else if let Some(snippet) =
                        state.data.as_ref().and_then(|d| d.text_snippet.as_ref())
                    {
                        inset_frame().show(ui, |ui| {
                            ui.set_width(ui.available_width());
                            egui::ScrollArea::vertical()
                                .id_salt("preview_text_snippet_scroll")
                                .max_height(preview_h)
                                .show(ui, |ui| {
                                    ui.add(
                                        egui::Label::new(
                                            egui::RichText::new(snippet)
                                                .font(mono_font(10.5))
                                                .color(TEXT_SECONDARY),
                                        )
                                        .wrap(),
                                    );
                                });
                        });
                    } else {
                        show_no_visual_canvas(
                            ui,
                            state.data.as_ref(),
                            156.0,
                        );
                    }

                    ui.add_space(12.0);

                    // Nama File & Path
                    if let Some(data) = &state.data {
                        ui.add(
                            egui::Label::new(
                                egui::RichText::new(&data.name)
                                    .font(bold_font(14.5))
                                    .color(TEXT_PRIMARY),
                            )
                            .wrap(),
                        );
                        ui.add_space(3.0);
                        ui.add(
                            egui::Label::new(
                                egui::RichText::new(data.path.display().to_string())
                                    .font(mono_font(10.0))
                                    .color(TEXT_MUTED),
                            )
                            .wrap(),
                        );

                        if let Some(note) = &data.error_note {
                            ui.add_space(8.0);
                            egui::Frame::new()
                                .fill(with_alpha(STATUS_AMBER, 18))
                                .stroke(Stroke::new(1.0_f32, with_alpha(STATUS_AMBER, 75)))
                                .corner_radius(CornerRadius::same(8))
                                .inner_margin(Margin::symmetric(10, 8))
                                .show(ui, |ui| {
                                    ui.set_width(ui.available_width());
                                    ui.add(
                                        egui::Label::new(
                                            egui::RichText::new(note)
                                                .size(11.5)
                                                .color(TEXT_SECONDARY),
                                        )
                                        .wrap(),
                                    );
                                });
                        }

                        ui.add_space(12.0);

                        // Kartu Metadata Lengkap
                        inset_frame().show(ui, |ui| {
                            ui.set_width(ui.available_width());
                            ui.spacing_mut().item_spacing.y = 6.0;

                            meta_row(
                                ui,
                                "Ukuran di Disk",
                                &format_bytes(data.size_on_disk),
                                ACCENT_CYAN,
                            );
                            if data.logical_size != data.size_on_disk || data.is_sparse {
                                let log_str = if data.is_sparse {
                                    format!("{} [Sparse]", format_bytes(data.logical_size))
                                } else {
                                    format_bytes(data.logical_size)
                                };
                                meta_row(
                                    ui,
                                    "Ukuran Logis",
                                    &log_str,
                                    if data.is_sparse {
                                        STATUS_AMBER
                                    } else {
                                        TEXT_SECONDARY
                                    },
                                );
                            }
                            if let Some((w, h)) = data.dimensions {
                                meta_row(ui, "Resolusi", &format!("{w} × {h} px"), TEXT_PRIMARY);
                            }
                            if let Some(dur) = data.duration_secs {
                                meta_row(
                                    ui,
                                    "Durasi",
                                    &format_duration_secs(dur),
                                    STATUS_AMBER,
                                );
                            }
                            if !data.extension.is_empty() {
                                meta_row(
                                    ui,
                                    "Format",
                                    &format!(".{}", data.extension.to_uppercase()),
                                    TEXT_SECONDARY,
                                );
                            }
                            meta_row(ui, "Diubah", &data.modified_display, TEXT_SECONDARY);
                            if let Some(src) = &data.image_source_note {
                                meta_row(ui, "Sumber", src, TEXT_MUTED);
                            }
                        });
                    } else if let Some(path) = &state.selected_path {
                        ui.add(
                            egui::Label::new(
                                egui::RichText::new(path.display().to_string())
                                    .font(mono_font(10.5))
                                    .color(TEXT_MUTED),
                            )
                            .wrap(),
                        );
                    }
                });

            // 3. Bar Aksi Cepat di Bawah Panel
            ui.with_layout(egui::Layout::bottom_up(Align::LEFT), |ui| {
                ui.spacing_mut().item_spacing.y = 8.0;

                if let Some(path) = state.selected_path.clone() {
                    let is_video = state
                        .data
                        .as_ref()
                        .map(|d| d.category == PreviewCategory::Video)
                        .unwrap_or(false);
                    let has_visual = state.texture.is_some();

                    let safety = check_delete_safety(&path, whitelist);
                    let can_delete = safety.is_allowed();
                    let deny_reason = match safety {
                        SafetyDecision::Allowed => None,
                        SafetyDecision::DeniedProtected(r) | SafetyDecision::DeniedWhitelist(r) => {
                            Some(r)
                        }
                        SafetyDecision::SkippedReparsePoint => {
                            Some("Reparse point / junction dilindungi.".to_owned())
                        }
                    };

                    // Baris tombol sekunder: Perbesar + Explorer + Recycle Bin
                    ui.horizontal(|ui| {
                        ui.spacing_mut().item_spacing.x = 6.0;

                        if has_visual {
                            let zoom_btn = egui::Button::new(
                                egui::RichText::new("Perbesar")
                                    .font(bold_font(11.5))
                                    .color(ACCENT_CYAN),
                            )
                            .fill(with_alpha(ACCENT_CYAN, 20))
                            .stroke(Stroke::new(1.0_f32, with_alpha(ACCENT_CYAN, 90)))
                            .corner_radius(CornerRadius::same(7))
                            .min_size(vec2(82.0, 32.0));
                            let resp = ui.add(zoom_btn);
                            if resp.hovered() {
                                ui.ctx().set_cursor_icon(egui::CursorIcon::PointingHand);
                            }
                            if resp.clicked() {
                                state.lightbox_open = true;
                            }
                        }

                        let exp_btn = egui::Button::new(
                            egui::RichText::new("Explorer")
                                .font(bold_font(11.5))
                                .color(TEXT_PRIMARY),
                        )
                        .fill(BG_CARD)
                        .stroke(Stroke::new(1.0_f32, BORDER_SUBTLE))
                        .corner_radius(CornerRadius::same(7))
                        .min_size(vec2(78.0, 32.0));
                        let exp_resp = ui.add(exp_btn);
                        if exp_resp.hovered() {
                            ui.ctx().set_cursor_icon(egui::CursorIcon::PointingHand);
                        }
                        if exp_resp.clicked() {
                            action = PreviewAction::SelectInExplorer(path.clone());
                        }

                        let rb_btn = egui::Button::new(
                            egui::RichText::new("Recycle Bin")
                                .font(bold_font(11.5))
                                .color(if can_delete { STATUS_ROSE } else { TEXT_MUTED }),
                        )
                        .fill(if can_delete {
                            with_alpha(STATUS_ROSE, 20)
                        } else {
                            BG_INSET
                        })
                        .stroke(Stroke::new(
                            1.0_f32,
                            if can_delete {
                                with_alpha(STATUS_ROSE, 85)
                            } else {
                                BORDER_SUBTLE
                            },
                        ))
                        .corner_radius(CornerRadius::same(7))
                        .min_size(vec2(ui.available_width(), 32.0));
                        let mut rb_resp = ui.add_enabled(can_delete, rb_btn);
                        if let Some(reason) = deny_reason {
                            rb_resp = rb_resp.on_disabled_hover_text(reason);
                        } else if rb_resp.hovered() {
                            ui.ctx().set_cursor_icon(egui::CursorIcon::PointingHand);
                        }
                        if rb_resp.clicked() {
                            let name = state
                                .data
                                .as_ref()
                                .map(|d| d.name.clone())
                                .unwrap_or_else(|| path.display().to_string());
                            let sz = state
                                .data
                                .as_ref()
                                .map(|d| d.size_on_disk)
                                .unwrap_or(0);
                            action = PreviewAction::RequestDelete(PendingAnalyzerDelete {
                                name,
                                path: path.clone(),
                                size_on_disk: sz,
                                is_dir: false,
                            });
                        }
                    });

                    // Tombol Utama Penuh: Putar Video / Buka di Aplikasi Default
                    let open_label = if is_video {
                        "▶  Putar Video di Aplikasi Default"
                    } else {
                        "Buka di Aplikasi Default"
                    };
                    let open_btn = egui::Button::new(
                        egui::RichText::new(open_label)
                            .font(bold_font(12.5))
                            .color(BG_CANVAS),
                    )
                    .fill(if is_video { STATUS_AMBER } else { ACCENT_CYAN })
                    .stroke(Stroke::NONE)
                    .corner_radius(CornerRadius::same(8))
                    .min_size(vec2(ui.available_width(), 36.0));
                    let open_resp = ui.add(open_btn);
                    if open_resp.hovered() {
                        ui.ctx().set_cursor_icon(egui::CursorIcon::PointingHand);
                    }
                    if open_resp.clicked() {
                        action = PreviewAction::OpenDefaultApp(path);
                    }
                }
            });
        });

    action
}

/// Modal Lightbox berukuran penuh (~84% viewport) untuk melihat foto/thumbnail secara jelas.
pub fn show_preview_lightbox_modal(
    ctx: &egui::Context,
    state: &mut PreviewUiState,
    position_info: Option<(usize, usize)>,
) -> PreviewAction {
    if !state.is_open || !state.lightbox_open {
        return PreviewAction::None;
    }

    let mut action = PreviewAction::None;
    let screen = ctx.screen_rect();
    let modal_w = (screen.width() * 0.84).clamp(560.0, 1180.0);
    let modal_h = (screen.height() * 0.84).clamp(420.0, 860.0);

    // Latar gelap transparan di belakang lightbox
    egui::Area::new(egui::Id::new("rapidisk_lightbox_backdrop"))
        .fixed_pos(screen.min)
        .order(egui::Order::Middle)
        .show(ctx, |ui| {
            let (rect, resp) = ui.allocate_exact_size(screen.size(), Sense::click());
            ui.painter()
                .rect_filled(rect, CornerRadius::ZERO, Color32::from_rgba_unmultiplied(4, 6, 10, 195));
            if resp.clicked() {
                state.lightbox_open = false;
            }
        });

    let mut close_lightbox = false;

    egui::Window::new("rapidisk_preview_lightbox_modal")
        .title_bar(false)
        .collapsible(false)
        .resizable(false)
        .order(egui::Order::Foreground)
        .anchor(Align2::CENTER_CENTER, vec2(0.0, 0.0))
        .fixed_size(vec2(modal_w, modal_h))
        .frame(
            egui::Frame::new()
                .fill(BG_CARD)
                .stroke(Stroke::new(1.0_f32, with_alpha(ACCENT_CYAN, 110)))
                .corner_radius(CornerRadius::same(14))
                .inner_margin(Margin::same(16)),
        )
        .show(ctx, |ui| {
            ui.set_width(modal_w - 32.0);
            ui.set_height(modal_h - 32.0);

            // Header Lightbox
            ui.horizontal(|ui| {
                if let Some(data) = &state.data {
                    pill(ui, data.category.label(), category_color(data.category));
                    ui.label(
                        egui::RichText::new(&data.name)
                            .font(bold_font(14.5))
                            .color(TEXT_PRIMARY),
                    );
                    if let Some((w, h)) = data.dimensions {
                        ui.label(
                            egui::RichText::new(format!("{w}×{h}"))
                                .font(mono_font(11.5))
                                .color(TEXT_MUTED),
                        );
                    }
                }
                if let Some((idx, total)) = position_info {
                    ui.label(
                        egui::RichText::new(format!("({} / {})", idx + 1, total))
                            .font(mono_font(11.5))
                            .color(TEXT_SECONDARY),
                    );
                }

                ui.with_layout(egui::Layout::right_to_left(Align::Center), |ui| {
                    ui.spacing_mut().item_spacing.x = 6.0;
                    if ui
                        .add(
                            egui::Button::new(
                                egui::RichText::new("Tutup (Esc)")
                                    .font(bold_font(11.5))
                                    .color(TEXT_PRIMARY),
                            )
                            .fill(BG_INSET)
                            .stroke(Stroke::new(1.0_f32, BORDER_SUBTLE))
                            .corner_radius(CornerRadius::same(7)),
                        )
                        .clicked()
                    {
                        close_lightbox = true;
                    }

                    let has_nav = position_info.map(|(_, t)| t > 1).unwrap_or(false);
                    if nav_small_button(ui, "→", has_nav, "Berikutnya (→)") {
                        action = PreviewAction::NavigateNext;
                    }
                    if nav_small_button(ui, "←", has_nav, "Sebelumnya (←)") {
                        action = PreviewAction::NavigatePrev;
                    }
                });
            });

            ui.add_space(10.0);

            // Area gambar utama (*aspect-fit*)
            let canvas_h = (ui.available_height() - 48.0).max(200.0);
            if state.loading {
                show_loading_canvas(ui, canvas_h);
            } else if let Some(tex) = &state.texture {
                let is_video = state
                    .data
                    .as_ref()
                    .map(|d| d.category == PreviewCategory::Video)
                    .unwrap_or(false);
                let dur = state.data.as_ref().and_then(|d| d.duration_secs);
                let _ = show_texture_canvas(ui, tex, canvas_h, is_video, dur);
            } else {
                show_no_visual_canvas(ui, state.data.as_ref(), canvas_h);
            }

            ui.add_space(10.0);

            // Footer Lightbox
            ui.horizontal(|ui| {
                if let Some(data) = &state.data {
                    ui.label(
                        egui::RichText::new(format!(
                            "{}  •  {}",
                            format_bytes(data.size_on_disk),
                            data.path.display()
                        ))
                        .font(mono_font(11.0))
                        .color(TEXT_MUTED),
                    );
                }

                if let Some(path) = state.selected_path.clone() {
                    let is_video = state
                        .data
                        .as_ref()
                        .map(|d| d.category == PreviewCategory::Video)
                        .unwrap_or(false);
                    ui.with_layout(egui::Layout::right_to_left(Align::Center), |ui| {
                        let btn = egui::Button::new(
                            egui::RichText::new(if is_video {
                                "▶ Putar Video"
                            } else {
                                "Buka di Aplikasi Default"
                            })
                            .font(bold_font(12.0))
                            .color(BG_CANVAS),
                        )
                        .fill(if is_video { STATUS_AMBER } else { ACCENT_CYAN })
                        .stroke(Stroke::NONE)
                        .corner_radius(CornerRadius::same(7));
                        if ui.add(btn).clicked() {
                            action = PreviewAction::OpenDefaultApp(path);
                        }
                    });
                }
            });
        });

    if close_lightbox {
        state.lightbox_open = false;
    }

    action
}

fn show_loading_canvas(ui: &mut egui::Ui, height: f32) {
    let w = ui.available_width();
    let (rect, _) = ui.allocate_exact_size(vec2(w, height), Sense::hover());
    ui.painter().rect_filled(rect, CornerRadius::same(10), BG_INSET);
    ui.painter().rect_stroke(
        rect,
        CornerRadius::same(10),
        Stroke::new(1.0_f32, BORDER_SUBTLE),
        StrokeKind::Inside,
    );
    ui.painter().text(
        rect.center(),
        Align2::CENTER_CENTER,
        "Memuat pratinjau...",
        egui::FontId::proportional(12.5),
        TEXT_SECONDARY,
    );
    ui.ctx().request_repaint_after(std::time::Duration::from_millis(50));
}

fn show_texture_canvas(
    ui: &mut egui::Ui,
    tex: &TextureHandle,
    height: f32,
    is_video: bool,
    duration_secs: Option<u64>,
) -> bool {
    let w = ui.available_width();
    let (rect, resp) = ui.allocate_exact_size(vec2(w, height), Sense::click());
    let painter = ui.painter();

    painter.rect_filled(rect, CornerRadius::same(10), BG_INSET);
    painter.rect_stroke(
        rect,
        CornerRadius::same(10),
        Stroke::new(
            1.0_f32,
            if resp.hovered() {
                with_alpha(ACCENT_CYAN, 130)
            } else {
                BORDER_SUBTLE
            },
        ),
        StrokeKind::Inside,
    );

    // Hitung kotak aspect-fit di dalam canvas
    let inner = rect.shrink(8.0);
    let tex_sz = tex.size_vec2();
    if tex_sz.x > 0.0 && tex_sz.y > 0.0 && inner.width() > 0.0 && inner.height() > 0.0 {
        let scale = (inner.width() / tex_sz.x).min(inner.height() / tex_sz.y);
        let draw_sz = tex_sz * scale;
        let img_rect = egui::Rect::from_center_size(inner.center(), draw_sz);
        painter.image(
            tex.id(),
            img_rect,
            egui::Rect::from_min_max(pos2(0.0, 0.0), pos2(1.0, 1.0)),
            Color32::WHITE,
        );
    }

    // Lencana durasi video di pojok kanan bawah canvas
    if is_video {
        let badge_text = duration_secs
            .map(|s| format!("▶ {}", format_duration_secs(s)))
            .unwrap_or_else(|| "▶ VIDEO".to_owned());
        let galley = painter.layout_no_wrap(badge_text, bold_font(11.0), TEXT_PRIMARY);
        let bw = galley.size().x + 14.0;
        let bh = 22.0;
        let b_rect = egui::Rect::from_min_size(
            pos2(rect.right() - bw - 10.0, rect.bottom() - bh - 10.0),
            vec2(bw, bh),
        );
        painter.rect_filled(
            b_rect,
            CornerRadius::same(6),
            Color32::from_rgba_unmultiplied(11, 13, 18, 215),
        );
        painter.rect_stroke(
            b_rect,
            CornerRadius::same(6),
            Stroke::new(1.0_f32, with_alpha(STATUS_AMBER, 150)),
            StrokeKind::Inside,
        );
        painter.galley(
            pos2(
                b_rect.center().x - galley.size().x * 0.5,
                b_rect.center().y - galley.size().y * 0.5,
            ),
            galley,
            Color32::TRANSPARENT,
        );
    }

    if resp.hovered() {
        ui.ctx().set_cursor_icon(egui::CursorIcon::PointingHand);
    }
    resp.clicked()
}

fn show_no_visual_canvas(ui: &mut egui::Ui, data: Option<&PreviewData>, height: f32) {
    let w = ui.available_width();
    let (rect, _) = ui.allocate_exact_size(vec2(w, height), Sense::hover());
    let painter = ui.painter();
    painter.rect_filled(rect, CornerRadius::same(10), BG_INSET);
    painter.rect_stroke(
        rect,
        CornerRadius::same(10),
        Stroke::new(1.0_f32, BORDER_SUBTLE),
        StrokeKind::Inside,
    );

    let (icon, color, label) = match data.map(|d| d.category) {
        Some(PreviewCategory::Video) => (IconKind::Play, STATUS_AMBER, "Pratinjau Video"),
        Some(PreviewCategory::Image) => (IconKind::Sparkles, ACCENT_CYAN, "Pratinjau Foto"),
        Some(PreviewCategory::Text) => (IconKind::Info, STATUS_EMERALD, "Berkas Teks"),
        _ => (IconKind::Analyzer, TEXT_SECONDARY, "Tidak Ada Thumbnail Visual"),
    };

    let ic_rect = egui::Rect::from_center_size(pos2(rect.center().x, rect.center().y - 12.0), vec2(32.0, 32.0));
    paint_icon(painter, ic_rect, icon, color);
    painter.text(
        pos2(rect.center().x, rect.center().y + 20.0),
        Align2::CENTER_CENTER,
        label,
        egui::FontId::proportional(12.0),
        TEXT_MUTED,
    );
}

fn category_color(cat: PreviewCategory) -> Color32 {
    match cat {
        PreviewCategory::Image => ACCENT_CYAN,
        PreviewCategory::Video => STATUS_AMBER,
        PreviewCategory::Text => STATUS_EMERALD,
        PreviewCategory::Other => TEXT_SECONDARY,
    }
}

fn meta_row(ui: &mut egui::Ui, label: &str, value: &str, color: Color32) {
    ui.horizontal(|ui| {
        ui.label(egui::RichText::new(label).size(11.5).color(TEXT_MUTED));
        ui.with_layout(egui::Layout::right_to_left(Align::Center), |ui| {
            ui.label(egui::RichText::new(value).font(mono_font(11.5)).color(color));
        });
    });
}

fn nav_small_button(ui: &mut egui::Ui, label: &str, enabled: bool, tooltip: &str) -> bool {
    let btn = egui::Button::new(
        egui::RichText::new(label)
            .font(bold_font(12.0))
            .color(if enabled { TEXT_PRIMARY } else { TEXT_MUTED }),
    )
    .fill(BG_INSET)
    .stroke(Stroke::new(1.0_f32, BORDER_SUBTLE))
    .corner_radius(CornerRadius::same(6))
    .min_size(vec2(26.0, 26.0));
    let resp = ui.add_enabled(enabled, btn).on_hover_text(tooltip);
    if enabled && resp.hovered() {
        ui.ctx().set_cursor_icon(egui::CursorIcon::PointingHand);
    }
    resp.clicked()
}

fn pill(ui: &mut egui::Ui, text: &str, color: Color32) {
    egui::Frame::new()
        .fill(with_alpha(color, 26))
        .stroke(Stroke::new(1.0_f32, with_alpha(color, 90)))
        .corner_radius(CornerRadius::same(10))
        .inner_margin(Margin::symmetric(8, 2))
        .show(ui, |ui| {
            ui.label(egui::RichText::new(text).font(bold_font(10.5)).color(color));
        });
}
