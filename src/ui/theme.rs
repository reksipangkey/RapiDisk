use eframe::egui::{
    self, Color32, CornerRadius, FontData, FontDefinitions, FontFamily, FontId, Margin, Stroke,
    Visuals,
};
use std::sync::Arc;

/// Palet warna *Sleek Dark Precision* sesuai PRD v1.2 (Bagian 2.1).
pub const BG_CANVAS: Color32 = Color32::from_rgb(0x0B, 0x0D, 0x12);
pub const BG_SIDEBAR: Color32 = Color32::from_rgb(0x0E, 0x11, 0x18);
pub const BG_CARD: Color32 = Color32::from_rgb(0x13, 0x17, 0x22);
pub const BG_CARD_HOVER: Color32 = Color32::from_rgb(0x19, 0x1F, 0x2E);
pub const BG_INSET: Color32 = Color32::from_rgb(0x0D, 0x10, 0x17);
pub const BORDER_SUBTLE: Color32 = Color32::from_rgb(0x1F, 0x26, 0x36);

pub const TEXT_PRIMARY: Color32 = Color32::from_rgb(0xF1, 0xF5, 0xF9);
pub const TEXT_SECONDARY: Color32 = Color32::from_rgb(0x94, 0xA3, 0xB8);
pub const TEXT_MUTED: Color32 = Color32::from_rgb(0x64, 0x74, 0x8B);

pub const ACCENT_CYAN: Color32 = Color32::from_rgb(0x22, 0xD3, 0xEE);
pub const ACCENT_CYAN_DIM: Color32 = Color32::from_rgba_premultiplied(0x0A, 0x29, 0x33, 0xFF);
pub const STATUS_EMERALD: Color32 = Color32::from_rgb(0x10, 0xB9, 0x81);
pub const STATUS_AMBER: Color32 = Color32::from_rgb(0xF5, 0x9E, 0x0B);
pub const STATUS_ROSE: Color32 = Color32::from_rgb(0xF4, 0x3F, 0x5E);

pub const FONT_BOLD_FAMILY: &str = "SegoeBold";

#[derive(Debug, Clone)]
pub struct LoadedFonts {
    pub segoe_ui: bool,
    pub segoe_bold: bool,
    pub consolas: bool,
}

/// Memuat font native Windows (`Segoe UI`, `Segoe UI Bold`, `Consolas`)
/// dengan fallback otomatis ke font bawaan `egui`.
pub fn setup_fonts(ctx: &egui::Context) -> LoadedFonts {
    let mut fonts = FontDefinitions::default();
    let mut status = LoadedFonts {
        segoe_ui: false,
        segoe_bold: false,
        consolas: false,
    };

    if let Ok(bytes) = std::fs::read(r"C:\Windows\Fonts\segoeui.ttf") {
        fonts
            .font_data
            .insert("segoe_ui".to_owned(), Arc::new(FontData::from_owned(bytes)));
        fonts
            .families
            .entry(FontFamily::Proportional)
            .or_default()
            .insert(0, "segoe_ui".to_owned());
        status.segoe_ui = true;
    }

    let mut bold_chain = fonts
        .families
        .get(&FontFamily::Proportional)
        .cloned()
        .unwrap_or_default();

    if let Ok(bytes) = std::fs::read(r"C:\Windows\Fonts\segoeuib.ttf") {
        fonts.font_data.insert(
            "segoe_ui_bold".to_owned(),
            Arc::new(FontData::from_owned(bytes)),
        );
        bold_chain.insert(0, "segoe_ui_bold".to_owned());
        status.segoe_bold = true;
    }
    fonts
        .families
        .insert(FontFamily::Name(FONT_BOLD_FAMILY.into()), bold_chain);

    if let Ok(bytes) = std::fs::read(r"C:\Windows\Fonts\consola.ttf") {
        fonts
            .font_data
            .insert("consolas".to_owned(), Arc::new(FontData::from_owned(bytes)));
        fonts
            .families
            .entry(FontFamily::Monospace)
            .or_default()
            .insert(0, "consolas".to_owned());
        status.consolas = true;
    }

    ctx.set_fonts(fonts);
    status
}

pub fn bold_font(size: f32) -> FontId {
    FontId::new(size, FontFamily::Name(FONT_BOLD_FAMILY.into()))
}

pub fn mono_font(size: f32) -> FontId {
    FontId::new(size, FontFamily::Monospace)
}

/// Menerapkan tema global *Sleek Dark Precision*.
pub fn apply_theme(ctx: &egui::Context) {
    let mut style = (*ctx.style()).clone();
    let mut visuals = Visuals::dark();

    visuals.panel_fill = BG_CANVAS;
    visuals.window_fill = BG_CARD;
    visuals.extreme_bg_color = BG_INSET;
    visuals.faint_bg_color = BG_SIDEBAR;
    visuals.code_bg_color = BG_INSET;
    visuals.override_text_color = Some(TEXT_PRIMARY);
    visuals.hyperlink_color = ACCENT_CYAN;
    visuals.warn_fg_color = STATUS_AMBER;
    visuals.error_fg_color = STATUS_ROSE;

    visuals.window_corner_radius = CornerRadius::same(12);
    visuals.window_stroke = Stroke::new(1.0_f32, BORDER_SUBTLE);
    visuals.menu_corner_radius = CornerRadius::same(10);

    visuals.selection.bg_fill = Color32::from_rgba_unmultiplied(0x22, 0xD3, 0xEE, 46);
    visuals.selection.stroke = Stroke::new(1.0_f32, ACCENT_CYAN);

    // Non-interactive widgets
    visuals.widgets.noninteractive.bg_fill = BG_CARD;
    visuals.widgets.noninteractive.weak_bg_fill = BG_INSET;
    visuals.widgets.noninteractive.bg_stroke = Stroke::new(1.0_f32, BORDER_SUBTLE);
    visuals.widgets.noninteractive.fg_stroke = Stroke::new(1.0_f32, TEXT_SECONDARY);
    visuals.widgets.noninteractive.corner_radius = CornerRadius::same(8);

    // Inactive interactive widgets (buttons, checkboxes)
    visuals.widgets.inactive.bg_fill = BG_CARD;
    visuals.widgets.inactive.weak_bg_fill = Color32::from_rgb(0x16, 0x1C, 0x2A);
    visuals.widgets.inactive.bg_stroke = Stroke::new(1.0_f32, BORDER_SUBTLE);
    visuals.widgets.inactive.fg_stroke = Stroke::new(1.0_f32, TEXT_PRIMARY);
    visuals.widgets.inactive.corner_radius = CornerRadius::same(8);

    // Hovered widgets
    visuals.widgets.hovered.bg_fill = BG_CARD_HOVER;
    visuals.widgets.hovered.weak_bg_fill = BG_CARD_HOVER;
    visuals.widgets.hovered.bg_stroke = Stroke::new(1.0_f32, Color32::from_rgb(0x2E, 0x39, 0x52));
    visuals.widgets.hovered.fg_stroke = Stroke::new(1.0_f32, TEXT_PRIMARY);
    visuals.widgets.hovered.corner_radius = CornerRadius::same(8);

    // Active / pressed widgets
    visuals.widgets.active.bg_fill = ACCENT_CYAN_DIM;
    visuals.widgets.active.weak_bg_fill = ACCENT_CYAN_DIM;
    visuals.widgets.active.bg_stroke = Stroke::new(1.0_f32, ACCENT_CYAN);
    visuals.widgets.active.fg_stroke = Stroke::new(1.0_f32, TEXT_PRIMARY);
    visuals.widgets.active.corner_radius = CornerRadius::same(8);

    // Open combo/popup
    visuals.widgets.open.bg_fill = BG_CARD_HOVER;
    visuals.widgets.open.weak_bg_fill = BG_CARD_HOVER;
    visuals.widgets.open.bg_stroke = Stroke::new(1.0_f32, ACCENT_CYAN);
    visuals.widgets.open.fg_stroke = Stroke::new(1.0_f32, TEXT_PRIMARY);
    visuals.widgets.open.corner_radius = CornerRadius::same(8);

    style.visuals = visuals;
    style.spacing.item_spacing = egui::vec2(10.0, 10.0);
    style.spacing.button_padding = egui::vec2(12.0, 7.0);
    style.spacing.window_margin = Margin::same(16);
    style.spacing.scroll.bar_width = 7.0;
    style.animation_time = 0.14;

    ctx.set_style(style);
}

/// Kartu elevasi modern standar (`#131722`, radius `12px`, border `1px`, padding `16px`).
pub fn card_frame() -> egui::Frame {
    egui::Frame::new()
        .fill(BG_CARD)
        .stroke(Stroke::new(1.0_f32, BORDER_SUBTLE))
        .corner_radius(CornerRadius::same(12))
        .inner_margin(Margin::same(16))
}

/// Panel inset untuk log, pratinjau kode, atau track bar (`#0D1017`).
pub fn inset_frame() -> egui::Frame {
    egui::Frame::new()
        .fill(BG_INSET)
        .stroke(Stroke::new(1.0_f32, BORDER_SUBTLE))
        .corner_radius(CornerRadius::same(8))
        .inner_margin(Margin::symmetric(12, 10))
}

/// Membuat warna dengan tingkat transparansi tertentu.
pub fn with_alpha(color: Color32, alpha: u8) -> Color32 {
    Color32::from_rgba_unmultiplied(color.r(), color.g(), color.b(), alpha)
}
