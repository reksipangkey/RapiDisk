use crate::app::NavTab;
use crate::core::format::format_bytes_compact;
use crate::core::updater::current_app_version;
use crate::ui::icons::{paint_icon, IconKind};
use crate::ui::theme::{
    bold_font, with_alpha, ACCENT_CYAN, BG_CARD, BG_CARD_HOVER, BG_INSET, BG_SIDEBAR,
    BORDER_SUBTLE, STATUS_AMBER, STATUS_EMERALD, STATUS_ROSE, TEXT_MUTED, TEXT_PRIMARY,
    TEXT_SECONDARY,
};
use eframe::egui::{self, pos2, vec2, Color32, CornerRadius, Margin, Sense, Stroke, StrokeKind};

pub enum SidebarAction {
    None,
    RequestAdminMode,
    RescanAll,
    OpenShortcutsHelp,
    OpenUpdateModal,
    CheckForUpdates,
}

pub struct SidebarBadges {
    pub critical_drives: usize,
    pub warning_drives: usize,
    pub cleanable_bytes: u64,
    pub cleaner_progress: Option<(u8, Color32)>,
    pub maintenance_progress: Option<u8>,
    pub is_busy: bool,
    pub is_analyzing: bool,
    pub is_scanning_duplicates: bool,
    pub duplicate_wasted_bytes: u64,
    pub fast_copy_progress: Option<u8>,
    pub history_count: usize,
    pub update_available_tag: Option<String>,
    pub is_checking_update: bool,
}

pub fn show_sidebar(
    ctx: &egui::Context,
    active_tab: &mut NavTab,
    is_admin: bool,
    badges: &SidebarBadges,
    brand_icon: Option<&egui::TextureHandle>,
) -> SidebarAction {
    let mut action = SidebarAction::None;

    egui::SidePanel::left("rapidisk_sidebar")
        .exact_width(216.0)
        .resizable(false)
        .frame(
            egui::Frame::new()
                .fill(BG_SIDEBAR)
                .stroke(Stroke::new(1.0_f32, BORDER_SUBTLE))
                .inner_margin(Margin::symmetric(14, 18)),
        )
        .show(ctx, |ui| {
            // 1. Header Branding
            ui.horizontal(|ui| {
                if let Some(tex) = brand_icon {
                    let (logo_rect, _) =
                        ui.allocate_exact_size(vec2(34.0, 34.0), Sense::hover());
                    ui.painter().image(
                        tex.id(),
                        logo_rect,
                        egui::Rect::from_min_max(pos2(0.0, 0.0), pos2(1.0, 1.0)),
                        Color32::WHITE,
                    );
                } else {
                    let (logo_rect, _) =
                        ui.allocate_exact_size(vec2(30.0, 30.0), Sense::hover());
                    ui.painter().rect_filled(
                        logo_rect,
                        CornerRadius::same(8),
                        with_alpha(ACCENT_CYAN, 28),
                    );
                    ui.painter().rect_stroke(
                        logo_rect,
                        CornerRadius::same(8),
                        Stroke::new(1.0_f32, with_alpha(ACCENT_CYAN, 95)),
                        StrokeKind::Inside,
                    );
                    paint_icon(
                        ui.painter(),
                        logo_rect.shrink(4.0),
                        IconKind::BrandLogo,
                        ACCENT_CYAN,
                    );
                }

                ui.add_space(4.0);
                ui.vertical(|ui| {
                    ui.spacing_mut().item_spacing.y = 0.0;
                    ui.label(
                        egui::RichText::new("RapiDisk")
                            .font(bold_font(16.0))
                            .color(TEXT_PRIMARY),
                    );
                    ui.label(
                        egui::RichText::new("Optimasi Penyimpanan")
                            .size(11.0)
                            .color(TEXT_MUTED),
                    );
                });
            });

            ui.add_space(18.0);
            ui.label(
                egui::RichText::new("NAVIGASI")
                    .font(bold_font(10.5))
                    .color(TEXT_MUTED),
            );
            ui.add_space(6.0);

            // 2. Menu 5 Tab Navigasi dengan Badge Dinamis
            for tab in NavTab::ALL {
                let is_active = *active_tab == tab;
                let badge_info = dynamic_badge(tab, badges);
                if nav_button(ui, tab, is_active, badge_info) {
                    *active_tab = tab;
                }
                ui.add_space(3.0);
            }

            // 3. Footer Sidebar: Status Mode + Tombol Mode Admin & Pindai Ulang
            ui.with_layout(egui::Layout::bottom_up(egui::Align::LEFT), |ui| {
                ui.spacing_mut().item_spacing.y = 8.0;

                // Tombol Pindai Ulang
                let rescan_label = if badges.is_busy {
                    "Memindai..."
                } else {
                    "Pindai Ulang"
                };
                if footer_action_button(
                    ui,
                    rescan_label,
                    IconKind::Refresh,
                    if badges.is_busy {
                        TEXT_MUTED
                    } else {
                        ACCENT_CYAN
                    },
                    !badges.is_busy,
                ) {
                    action = SidebarAction::RescanAll;
                }

                // Tombol Mode Admin
                let admin_label = if is_admin {
                    "Admin Aktif"
                } else {
                    "Mode Admin"
                };
                if footer_action_button(
                    ui,
                    admin_label,
                    if is_admin {
                        IconKind::ShieldCheck
                    } else {
                        IconKind::Shield
                    },
                    if is_admin {
                        STATUS_EMERALD
                    } else {
                        TEXT_SECONDARY
                    },
                    !is_admin,
                ) {
                    action = SidebarAction::RequestAdminMode;
                }

                ui.add_space(2.0);

                // Badge Status Hak Akses
                let (badge_text, badge_color) = if is_admin {
                    ("Mode Admin", STATUS_EMERALD)
                } else {
                    ("Mode Standar", TEXT_SECONDARY)
                };

                egui::Frame::new()
                    .fill(BG_INSET)
                    .stroke(Stroke::new(1.0_f32, BORDER_SUBTLE))
                    .corner_radius(CornerRadius::same(8))
                    .inner_margin(Margin::symmetric(10, 8))
                    .show(ui, |ui| {
                        ui.set_width(ui.available_width());
                        ui.horizontal(|ui| {
                            let (dot_rect, _) =
                                ui.allocate_exact_size(vec2(8.0, 8.0), Sense::hover());
                            ui.painter()
                                .circle_filled(dot_rect.center(), 3.5, badge_color);
                            ui.label(
                                egui::RichText::new(badge_text)
                                    .font(bold_font(11.5))
                                    .color(if is_admin {
                                        STATUS_EMERALD
                                    } else {
                                        TEXT_PRIMARY
                                    }),
                            );
                            ui.with_layout(
                                egui::Layout::right_to_left(egui::Align::Center),
                                |ui| {
                                    ui.spacing_mut().item_spacing.x = 5.0;
                                    let help_btn = egui::Button::new(
                                        egui::RichText::new("?")
                                            .font(bold_font(10.5))
                                            .color(ACCENT_CYAN),
                                    )
                                    .fill(with_alpha(ACCENT_CYAN, 20))
                                    .stroke(Stroke::new(1.0_f32, with_alpha(ACCENT_CYAN, 85)))
                                    .corner_radius(CornerRadius::same(6))
                                    .min_size(vec2(20.0, 20.0));
                                    let help_resp = ui
                                        .add(help_btn)
                                        .on_hover_text("Panduan Pintasan Keyboard (? atau F1)");
                                    if help_resp.hovered() {
                                        ui.ctx().set_cursor_icon(egui::CursorIcon::PointingHand);
                                    }
                                    if help_resp.clicked() {
                                        action = SidebarAction::OpenShortcutsHelp;
                                    }

                                    let ver_text = if badges.is_checking_update {
                                        "Cek...".to_owned()
                                    } else {
                                        format!("v{}", current_app_version())
                                    };
                                    let ver_resp = ui
                                        .add(
                                            egui::Label::new(
                                                egui::RichText::new(ver_text)
                                                    .size(10.5)
                                                    .color(if badges.update_available_tag.is_some() {
                                                        STATUS_EMERALD
                                                    } else {
                                                        TEXT_MUTED
                                                    }),
                                            )
                                            .sense(Sense::click()),
                                        )
                                        .on_hover_text(
                                            "Klik untuk cek pembaruan RapiDisk",
                                        );
                                    if ver_resp.hovered() {
                                        ui.ctx().set_cursor_icon(egui::CursorIcon::PointingHand);
                                    }
                                    if ver_resp.clicked() {
                                        if badges.update_available_tag.is_some() {
                                            action = SidebarAction::OpenUpdateModal;
                                        } else {
                                            action = SidebarAction::CheckForUpdates;
                                        }
                                    }
                                },
                            );
                        });
                    });

                // Pill Notifikasi Update Tersedia (di atas kartu Mode Standar)
                if let Some(tag) = &badges.update_available_tag {
                    let desired_size = vec2(ui.available_width(), 32.0);
                    let (rect, resp) = ui.allocate_exact_size(desired_size, Sense::click());
                    let bg = if resp.hovered() {
                        with_alpha(STATUS_EMERALD, 40)
                    } else {
                        with_alpha(STATUS_EMERALD, 24)
                    };
                    let painter = ui.painter();
                    painter.rect_filled(rect, CornerRadius::same(8), bg);
                    painter.rect_stroke(
                        rect,
                        CornerRadius::same(8),
                        Stroke::new(1.0_f32, with_alpha(STATUS_EMERALD, 120)),
                        StrokeKind::Inside,
                    );
                    let ic_rect = egui::Rect::from_center_size(
                        pos2(rect.left() + 18.0, rect.center().y),
                        vec2(14.0, 14.0),
                    );
                    paint_icon(painter, ic_rect, IconKind::Sparkles, STATUS_EMERALD);
                    painter.text(
                        pos2(rect.left() + 32.0, rect.center().y),
                        egui::Align2::LEFT_CENTER,
                        format!("Update {tag}"),
                        bold_font(12.0),
                        STATUS_EMERALD,
                    );
                    if resp.hovered() {
                        ui.ctx().set_cursor_icon(egui::CursorIcon::PointingHand);
                    }
                    let resp =
                        resp.on_hover_text("Klik untuk melihat catatan rilis & pasang pembaruan");
                    if resp.clicked() {
                        action = SidebarAction::OpenUpdateModal;
                    }
                }
            });
        });

    action
}

fn dynamic_badge(tab: NavTab, badges: &SidebarBadges) -> Option<(String, Color32)> {
    match tab {
        NavTab::Dashboard => {
            if badges.critical_drives > 0 {
                Some((format!("{} Kritis", badges.critical_drives), STATUS_ROSE))
            } else if badges.warning_drives > 0 {
                Some((format!("{} Waspada", badges.warning_drives), STATUS_AMBER))
            } else {
                None
            }
        }
        NavTab::Cleaner => {
            if let Some((pct, col)) = badges.cleaner_progress {
                Some((format!("{pct}%"), col))
            } else if badges.cleanable_bytes > 0 {
                Some((format_bytes_compact(badges.cleanable_bytes), ACCENT_CYAN))
            } else {
                None
            }
        }
        NavTab::Analyzer => {
            if badges.is_analyzing {
                Some(("Scan...".to_owned(), ACCENT_CYAN))
            } else {
                None
            }
        }
        NavTab::Duplicates => {
            if badges.is_scanning_duplicates {
                Some(("Scan...".to_owned(), ACCENT_CYAN))
            } else if badges.duplicate_wasted_bytes > 0 {
                Some((
                    format_bytes_compact(badges.duplicate_wasted_bytes),
                    STATUS_AMBER,
                ))
            } else {
                None
            }
        }
        NavTab::FastCopy => badges
            .fast_copy_progress
            .map(|pct| (format!("{pct}%"), STATUS_EMERALD)),
        NavTab::Maintenance => badges.maintenance_progress.map(|pct| {
            let txt = if pct > 0 {
                format!("{pct}%")
            } else {
                "...".to_owned()
            };
            (txt, STATUS_AMBER)
        }),
        NavTab::History => {
            if badges.history_count > 0 {
                Some((badges.history_count.to_string(), TEXT_MUTED))
            } else {
                None
            }
        }
    }
}

fn nav_button(
    ui: &mut egui::Ui,
    tab: NavTab,
    is_active: bool,
    badge: Option<(String, Color32)>,
) -> bool {
    let desired_size = vec2(ui.available_width(), 38.0);
    let (rect, response) = ui.allocate_exact_size(desired_size, Sense::click());

    let hover_t = ui.ctx().animate_bool(
        response.id.with("hover"),
        response.hovered() && !is_active,
    );
    let active_t = ui.ctx().animate_bool(response.id.with("active"), is_active);

    let bg = if active_t > 0.01 {
        Color32::from_rgba_unmultiplied(0x22, 0xD3, 0xEE, (active_t * 24.0) as u8)
    } else if hover_t > 0.01 {
        with_alpha(BG_CARD_HOVER, (hover_t * 210.0) as u8)
    } else {
        Color32::TRANSPARENT
    };

    let painter = ui.painter();
    painter.rect_filled(rect, CornerRadius::same(8), bg);

    if active_t > 0.01 {
        let pill = egui::Rect::from_min_size(
            pos2(rect.left() + 2.0, rect.top() + 9.0),
            vec2(3.0, rect.height() - 18.0),
        );
        painter.rect_filled(
            pill,
            CornerRadius::same(2),
            with_alpha(ACCENT_CYAN, (active_t * 255.0) as u8),
        );
    }

    let icon_color = if is_active {
        ACCENT_CYAN
    } else if response.hovered() {
        TEXT_PRIMARY
    } else {
        TEXT_SECONDARY
    };
    let text_color = if is_active || response.hovered() {
        TEXT_PRIMARY
    } else {
        TEXT_SECONDARY
    };

    let icon_rect = egui::Rect::from_center_size(
        pos2(rect.left() + 20.0, rect.center().y),
        vec2(16.0, 16.0),
    );
    paint_icon(painter, icon_rect, tab.icon(), icon_color);

    painter.text(
        pos2(rect.left() + 36.0, rect.center().y),
        egui::Align2::LEFT_CENTER,
        tab.label(),
        if is_active {
            bold_font(13.0)
        } else {
            egui::FontId::proportional(13.0)
        },
        text_color,
    );

    if let Some((badge_text, badge_color)) = badge {
        let badge_galley = painter.layout_no_wrap(
            badge_text,
            bold_font(9.5),
            badge_color,
        );
        let bw = badge_galley.size().x + 10.0;
        let bh = 18.0;
        let badge_rect = egui::Rect::from_min_size(
            pos2(rect.right() - bw - 8.0, rect.center().y - bh * 0.5),
            vec2(bw, bh),
        );
        let badge_bg = if badge_color == TEXT_MUTED {
            BG_INSET
        } else {
            with_alpha(badge_color, 26)
        };
        painter.rect_filled(badge_rect, CornerRadius::same(5), badge_bg);
        painter.galley(
            pos2(
                badge_rect.center().x - badge_galley.size().x * 0.5,
                badge_rect.center().y - badge_galley.size().y * 0.5,
            ),
            badge_galley,
            Color32::TRANSPARENT,
        );
    }

    if response.hovered() {
        ui.ctx().set_cursor_icon(egui::CursorIcon::PointingHand);
    }

    response.clicked()
}

fn footer_action_button(
    ui: &mut egui::Ui,
    label: &str,
    icon: IconKind,
    icon_color: Color32,
    enabled: bool,
) -> bool {
    let desired_size = vec2(ui.available_width(), 34.0);
    let sense = if enabled {
        Sense::click()
    } else {
        Sense::hover()
    };
    let (rect, response) = ui.allocate_exact_size(desired_size, sense);

    let bg = if !enabled {
        BG_INSET
    } else if response.hovered() {
        BG_CARD_HOVER
    } else {
        BG_CARD
    };
    let border = if enabled && response.hovered() {
        Color32::from_rgb(0x2E, 0x39, 0x52)
    } else {
        BORDER_SUBTLE
    };

    let painter = ui.painter();
    painter.rect_filled(rect, CornerRadius::same(8), bg);
    painter.rect_stroke(
        rect,
        CornerRadius::same(8),
        Stroke::new(1.0_f32, border),
        StrokeKind::Inside,
    );

    let icon_rect = egui::Rect::from_center_size(
        pos2(rect.left() + 18.0, rect.center().y),
        vec2(15.0, 15.0),
    );
    paint_icon(painter, icon_rect, icon, icon_color);

    painter.text(
        pos2(rect.left() + 34.0, rect.center().y),
        egui::Align2::LEFT_CENTER,
        label,
        bold_font(12.5),
        if enabled { TEXT_PRIMARY } else { TEXT_MUTED },
    );

    if enabled && response.hovered() {
        ui.ctx().set_cursor_icon(egui::CursorIcon::PointingHand);
    }

    enabled && response.clicked()
}
