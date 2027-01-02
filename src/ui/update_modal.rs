use crate::core::format::format_bytes;
use crate::core::updater::{
    current_app_version, current_version_changelog, parse_changelog_markdown, ChangelogKind,
    ReleaseInfo, UpdateDownloadPhase, UpdateDownloadProgress,
};
use crate::ui::icons::{paint_icon, IconKind};
use crate::ui::theme::{
    bold_font, inset_frame, mono_font, with_alpha, ACCENT_CYAN, BG_CARD, BG_INSET, BORDER_SUBTLE,
    STATUS_AMBER, STATUS_EMERALD, STATUS_ROSE, TEXT_MUTED, TEXT_PRIMARY, TEXT_SECONDARY,
};
use eframe::egui::{
    self, pos2, text::LayoutJob, vec2, Align, Align2, Color32, CornerRadius, Margin, Sense, Stroke,
    TextFormat,
};
use std::time::Duration;

#[derive(Debug, Clone)]
pub enum UpdateAction {
    None,
    OpenModal,
    DismissBanner,
    StartDownload,
    CancelDownload,
    OpenReleaseInBrowser(String),
    SkipVersion(String),
    CheckNow,
    ToggleAutoCheck(bool),
}

#[derive(Default)]
pub struct UpdateUiState {
    pub checking: bool,
    pub available_release: Option<ReleaseInfo>,
    pub modal_open: bool,
    pub banner_dismissed: bool,
    pub downloading: bool,
    pub download_progress: Option<UpdateDownloadProgress>,
    pub download_error: Option<String>,
}

/// Banner ringkas di bagian atas panel konten saat ada rilis baru yang belum di-dismiss.
pub fn show_update_banner(ui: &mut egui::Ui, state: &UpdateUiState) -> UpdateAction {
    let Some(rel) = &state.available_release else {
        return UpdateAction::None;
    };
    if state.banner_dismissed {
        return UpdateAction::None;
    }

    let mut action = UpdateAction::None;

    egui::Frame::new()
        .fill(with_alpha(STATUS_EMERALD, 20))
        .stroke(Stroke::new(1.0_f32, with_alpha(STATUS_EMERALD, 95)))
        .corner_radius(CornerRadius::same(10))
        .inner_margin(Margin::symmetric(14, 9))
        .show(ui, |ui| {
            ui.set_width(ui.available_width());
            ui.horizontal(|ui| {
                let (ic, _) = ui.allocate_exact_size(vec2(16.0, 16.0), Sense::hover());
                paint_icon(ui.painter(), ic, IconKind::Sparkles, STATUS_EMERALD);

                ui.label(
                    egui::RichText::new(format!("Pembaruan RapiDisk {} tersedia", rel.tag_name))
                        .font(bold_font(12.5))
                        .color(TEXT_PRIMARY),
                );
                ui.label(
                    egui::RichText::new(format!("(saat ini v{})", current_app_version()))
                        .size(11.5)
                        .color(TEXT_SECONDARY),
                );

                ui.with_layout(egui::Layout::right_to_left(Align::Center), |ui| {
                    ui.spacing_mut().item_spacing.x = 8.0;

                    if !state.downloading {
                        let dismiss_btn = egui::Button::new(
                            egui::RichText::new("×")
                                .font(bold_font(13.0))
                                .color(TEXT_SECONDARY),
                        )
                        .fill(Color32::TRANSPARENT)
                        .stroke(Stroke::NONE)
                        .corner_radius(CornerRadius::same(6))
                        .min_size(vec2(24.0, 24.0));
                        let dismiss_resp = ui
                            .add(dismiss_btn)
                            .on_hover_text("Sembunyikan banner untuk sesi ini");
                        if dismiss_resp.hovered() {
                            ui.ctx().set_cursor_icon(egui::CursorIcon::PointingHand);
                        }
                        if dismiss_resp.clicked() {
                            action = UpdateAction::DismissBanner;
                        }
                    }

                    let cta_label = if state.downloading {
                        "Lihat Progres Unduhan"
                    } else {
                        "Changelog & Pasang"
                    };
                    let cta_btn = egui::Button::new(
                        egui::RichText::new(cta_label)
                            .font(bold_font(11.5))
                            .color(BG_INSET),
                    )
                    .fill(STATUS_EMERALD)
                    .stroke(Stroke::NONE)
                    .corner_radius(CornerRadius::same(7))
                    .min_size(vec2(138.0, 26.0));
                    let cta_resp = ui.add(cta_btn);
                    if cta_resp.hovered() {
                        ui.ctx().set_cursor_icon(egui::CursorIcon::PointingHand);
                    }
                    if cta_resp.clicked() {
                        action = UpdateAction::OpenModal;
                    }
                });
            });

            if !rel.changelog_highlights.is_empty() {
                ui.add_space(4.0);
                ui.horizontal(|ui| {
                    ui.add_space(22.0);
                    ui.label(
                        egui::RichText::new("Yang baru:")
                            .font(bold_font(11.0))
                            .color(STATUS_EMERALD),
                    );
                    let preview = rel.changelog_highlights.join("  •  ");
                    ui.add(
                        egui::Label::new(
                            egui::RichText::new(preview)
                                .size(11.0)
                                .color(TEXT_SECONDARY),
                        )
                        .truncate(),
                    );
                });
            }
        });

    action
}

/// Modal Pembaruan RapiDisk: catatan rilis, verifikasi SHA-256, progres unduhan live, & preferensi cek otomatis.
pub fn show_update_modal(
    ctx: &egui::Context,
    state: &mut UpdateUiState,
    auto_check_updates: &mut bool,
) -> UpdateAction {
    if !state.modal_open {
        return UpdateAction::None;
    }

    if state.downloading {
        ctx.request_repaint_after(Duration::from_millis(80));
    }

    let esc_pressed = !state.downloading
        && !ctx.wants_keyboard_input()
        && ctx.input(|i| i.key_pressed(egui::Key::Escape));

    let mut close_modal = esc_pressed;
    let mut action = UpdateAction::None;
    let release_clone = state.available_release.clone();

    egui::Window::new("rapidisk_update_modal")
        .title_bar(false)
        .collapsible(false)
        .resizable(false)
        .anchor(Align2::CENTER_CENTER, vec2(0.0, 0.0))
        .default_width(580.0)
        .max_width(580.0)
        .frame(
            egui::Frame::new()
                .fill(BG_CARD)
                .stroke(Stroke::new(1.0_f32, with_alpha(STATUS_EMERALD, 115)))
                .corner_radius(CornerRadius::same(14))
                .inner_margin(Margin::same(22)),
        )
        .show(ctx, |ui| {
            ui.set_width(580.0);

            // Header Modal
            ui.horizontal(|ui| {
                let (ic, _) = ui.allocate_exact_size(vec2(22.0, 22.0), Sense::hover());
                paint_icon(
                    ui.painter(),
                    ic,
                    IconKind::Sparkles,
                    if release_clone.is_some() {
                        STATUS_EMERALD
                    } else {
                        ACCENT_CYAN
                    },
                );
                ui.vertical(|ui| {
                    ui.spacing_mut().item_spacing.y = 1.0;
                    let title = if release_clone.is_some() {
                        "Pembaruan RapiDisk Tersedia"
                    } else {
                        "Pembaruan RapiDisk"
                    };
                    let subtitle = if release_clone.is_some() {
                        "Rilis resmi dari GitHub Releases dengan verifikasi integritas SHA-256."
                    } else {
                        "Kelola pemeriksaan pembaruan aplikasi RapiDisk."
                    };
                    ui.label(
                        egui::RichText::new(title)
                            .font(bold_font(16.5))
                            .color(TEXT_PRIMARY),
                    );
                    ui.label(
                        egui::RichText::new(subtitle)
                            .size(11.5)
                            .color(TEXT_SECONDARY),
                    );
                });

                ui.with_layout(egui::Layout::right_to_left(Align::Center), |ui| {
                    let close_btn = egui::Button::new(
                        egui::RichText::new("Tutup (Esc)")
                            .font(bold_font(11.5))
                            .color(if state.downloading {
                                TEXT_MUTED
                            } else {
                                TEXT_PRIMARY
                            }),
                    )
                    .fill(BG_INSET)
                    .stroke(Stroke::new(1.0_f32, BORDER_SUBTLE))
                    .corner_radius(CornerRadius::same(7))
                    .min_size(vec2(88.0, 28.0));
                    let resp = ui.add_enabled(!state.downloading, close_btn);
                    if !state.downloading && resp.hovered() {
                        ui.ctx().set_cursor_icon(egui::CursorIcon::PointingHand);
                    }
                    if resp.clicked() {
                        close_modal = true;
                    }
                });
            });

            ui.add_space(14.0);

            if let Some(rel) = &release_clone {
                // Kartu Ringkasan Versi & Integritas
                inset_frame().show(ui, |ui| {
                    ui.set_width(ui.available_width());
                    ui.horizontal(|ui| {
                        ui.label(
                            egui::RichText::new(format!("v{}", current_app_version()))
                                .font(mono_font(12.5))
                                .color(TEXT_SECONDARY),
                        );
                        ui.label(
                            egui::RichText::new("→")
                                .font(bold_font(13.0))
                                .color(TEXT_MUTED),
                        );
                        ui.label(
                            egui::RichText::new(&rel.tag_name)
                                .font(mono_font(13.5))
                                .color(STATUS_EMERALD),
                        );

                        ui.with_layout(egui::Layout::right_to_left(Align::Center), |ui| {
                            ui.spacing_mut().item_spacing.x = 6.0;
                            let (sha_text, sha_color) = if rel.checksums_url.is_some() {
                                ("Verifikasi SHA-256", STATUS_EMERALD)
                            } else {
                                ("Tanpa SHA256SUMS", STATUS_AMBER)
                            };
                            mini_pill(ui, sha_text, sha_color);

                            if rel.installer_size > 0 {
                                mini_pill(ui, &format_bytes(rel.installer_size), ACCENT_CYAN);
                            }
                            if rel.published_at != "-" {
                                ui.label(
                                    egui::RichText::new(&rel.published_at)
                                        .size(11.0)
                                        .color(TEXT_MUTED),
                                );
                            }
                        });
                    });
                });

                ui.add_space(12.0);

                // Changelog & Catatan Rilis Terstruktur
                ui.horizontal(|ui| {
                    ui.label(
                        egui::RichText::new("Changelog & Catatan Rilis")
                            .font(bold_font(12.5))
                            .color(TEXT_PRIMARY),
                    );
                    ui.with_layout(egui::Layout::right_to_left(Align::Center), |ui| {
                        ui.label(
                            egui::RichText::new("CHANGELOG.md")
                                .font(mono_font(10.0))
                                .color(TEXT_MUTED),
                        );
                    });
                });
                ui.add_space(5.0);
                render_structured_changelog(
                    ui,
                    "update_release_notes_scroll",
                    &rel.release_notes,
                    240.0,
                );

                // Progres Unduhan Live
                if state.downloading {
                    ui.add_space(12.0);
                    let snap = state.download_progress.as_ref().map(|p| p.snapshot());
                    inset_frame().show(ui, |ui| {
                        ui.set_width(ui.available_width());
                        let (phase_label, frac, detail_text, bar_color) = if let Some(s) = snap {
                            let f = match s.phase {
                                UpdateDownloadPhase::FetchingChecksums => 0.05,
                                UpdateDownloadPhase::Downloading => {
                                    if s.total_bytes > 0 {
                                        (s.bytes_downloaded as f32 / s.total_bytes as f32)
                                            .clamp(0.05, 0.96)
                                    } else {
                                        0.35
                                    }
                                }
                                UpdateDownloadPhase::Verifying => 0.98,
                                UpdateDownloadPhase::Done => 1.0,
                            };
                            let detail = if s.total_bytes > 0 {
                                let pct = (s.bytes_downloaded as f64 / s.total_bytes as f64 * 100.0)
                                    .clamp(0.0, 100.0);
                                format!(
                                    "{} / {} ({:.0}%)",
                                    format_bytes(s.bytes_downloaded),
                                    format_bytes(s.total_bytes),
                                    pct
                                )
                            } else if s.bytes_downloaded > 0 {
                                format_bytes(s.bytes_downloaded)
                            } else {
                                "Menyiapkan...".to_owned()
                            };
                            let color = if s.is_cancelled {
                                STATUS_AMBER
                            } else if matches!(
                                s.phase,
                                UpdateDownloadPhase::Verifying | UpdateDownloadPhase::Done
                            ) {
                                STATUS_EMERALD
                            } else {
                                ACCENT_CYAN
                            };
                            let lbl = if s.is_cancelled {
                                "Membatalkan unduhan..."
                            } else {
                                s.phase.label()
                            };
                            (lbl, f, detail, color)
                        } else {
                            (
                                "Menyiapkan unduhan...",
                                0.05,
                                "Menghubungi GitHub...".to_owned(),
                                ACCENT_CYAN,
                            )
                        };

                        ui.horizontal(|ui| {
                            ui.label(
                                egui::RichText::new(phase_label)
                                    .font(bold_font(12.0))
                                    .color(TEXT_PRIMARY),
                            );
                            ui.with_layout(egui::Layout::right_to_left(Align::Center), |ui| {
                                ui.label(
                                    egui::RichText::new(detail_text)
                                        .font(mono_font(11.0))
                                        .color(bar_color),
                                );
                            });
                        });
                        ui.add_space(6.0);
                        paint_progress_bar(ui, frac, bar_color);
                    });
                }

                // Pesan Error Unduhan / Verifikasi (bila ada)
                if let Some(err) = &state.download_error {
                    ui.add_space(10.0);
                    egui::Frame::new()
                        .fill(with_alpha(STATUS_ROSE, 22))
                        .stroke(Stroke::new(1.0_f32, with_alpha(STATUS_ROSE, 100)))
                        .corner_radius(CornerRadius::same(8))
                        .inner_margin(Margin::symmetric(12, 9))
                        .show(ui, |ui| {
                            ui.set_width(ui.available_width());
                            ui.add(
                                egui::Label::new(
                                    egui::RichText::new(err).size(11.5).color(STATUS_ROSE),
                                )
                                .wrap(),
                            );
                        });
                }
            } else {
                // Status Up-to-date / Sedang Memeriksa
                inset_frame().show(ui, |ui| {
                    ui.set_width(ui.available_width());
                    ui.horizontal(|ui| {
                        let (ic, _) = ui.allocate_exact_size(vec2(18.0, 18.0), Sense::hover());
                        paint_icon(ui.painter(), ic, IconKind::CheckCircle, STATUS_EMERALD);
                        ui.vertical(|ui| {
                            ui.spacing_mut().item_spacing.y = 2.0;
                            let msg = if state.checking {
                                "Sedang memeriksa rilis terbaru di GitHub..."
                            } else {
                                "RapiDisk Anda sudah menggunakan versi terbaru."
                            };
                            ui.label(
                                egui::RichText::new(msg)
                                    .font(bold_font(12.5))
                                    .color(TEXT_PRIMARY),
                            );
                            ui.label(
                                egui::RichText::new(format!(
                                    "Versi terpasang: v{}",
                                    current_app_version()
                                ))
                                .size(11.5)
                                .color(TEXT_SECONDARY),
                            );
                        });
                    });
                });

                ui.add_space(12.0);
                ui.label(
                    egui::RichText::new(format!(
                        "Changelog Versi Saat Ini (v{})",
                        current_app_version()
                    ))
                    .font(bold_font(12.0))
                    .color(TEXT_PRIMARY),
                );
                ui.add_space(5.0);
                render_structured_changelog(
                    ui,
                    "current_version_changelog_scroll",
                    &current_version_changelog(),
                    190.0,
                );
            }

            ui.add_space(12.0);

            // Preferensi Cek Otomatis
            let mut auto_chk = *auto_check_updates;
            if ui
                .checkbox(
                    &mut auto_chk,
                    egui::RichText::new("Cek pembaruan otomatis saat aplikasi dibuka")
                        .size(11.5)
                        .color(TEXT_SECONDARY),
                )
                .changed()
            {
                *auto_check_updates = auto_chk;
                action = UpdateAction::ToggleAutoCheck(auto_chk);
            }

            ui.add_space(14.0);

            // Footer Tombol Aksi
            ui.horizontal(|ui| {
                ui.spacing_mut().item_spacing.x = 8.0;

                if let Some(rel) = &release_clone {
                    if !state.downloading {
                        let skip_btn = egui::Button::new(
                            egui::RichText::new("Lewati Versi Ini")
                                .size(11.5)
                                .color(TEXT_SECONDARY),
                        )
                        .fill(BG_INSET)
                        .stroke(Stroke::new(1.0_f32, BORDER_SUBTLE))
                        .corner_radius(CornerRadius::same(7))
                        .min_size(vec2(106.0, 32.0));
                        let skip_resp = ui.add(skip_btn);
                        if skip_resp.hovered() {
                            ui.ctx().set_cursor_icon(egui::CursorIcon::PointingHand);
                        }
                        if skip_resp.clicked() {
                            action = UpdateAction::SkipVersion(rel.version.clone());
                            close_modal = true;
                        }

                        let gh_btn = egui::Button::new(
                            egui::RichText::new("Buka di GitHub")
                                .size(11.5)
                                .color(TEXT_PRIMARY),
                        )
                        .fill(BG_INSET)
                        .stroke(Stroke::new(1.0_f32, BORDER_SUBTLE))
                        .corner_radius(CornerRadius::same(7))
                        .min_size(vec2(104.0, 32.0));
                        let gh_resp = ui.add(gh_btn);
                        if gh_resp.hovered() {
                            ui.ctx().set_cursor_icon(egui::CursorIcon::PointingHand);
                        }
                        if gh_resp.clicked() {
                            action = UpdateAction::OpenReleaseInBrowser(rel.html_url.clone());
                        }
                    }

                    ui.with_layout(egui::Layout::right_to_left(Align::Center), |ui| {
                        if state.downloading {
                            let cancel_btn = egui::Button::new(
                                egui::RichText::new("Batalkan Unduhan")
                                    .font(bold_font(12.0))
                                    .color(STATUS_ROSE),
                            )
                            .fill(with_alpha(STATUS_ROSE, 24))
                            .stroke(Stroke::new(1.0_f32, with_alpha(STATUS_ROSE, 110)))
                            .corner_radius(CornerRadius::same(8))
                            .min_size(vec2(138.0, 34.0));
                            let cancel_resp = ui.add(cancel_btn);
                            if cancel_resp.hovered() {
                                ui.ctx().set_cursor_icon(egui::CursorIcon::PointingHand);
                            }
                            if cancel_resp.clicked() {
                                action = UpdateAction::CancelDownload;
                            }
                        } else if rel.installer_url.is_some() {
                            let install_btn = egui::Button::new(
                                egui::RichText::new("Unduh & Pasang Sekarang")
                                    .font(bold_font(12.0))
                                    .color(BG_INSET),
                            )
                            .fill(STATUS_EMERALD)
                            .stroke(Stroke::NONE)
                            .corner_radius(CornerRadius::same(8))
                            .min_size(vec2(182.0, 34.0));
                            let install_resp = ui.add(install_btn);
                            if install_resp.hovered() {
                                ui.ctx().set_cursor_icon(egui::CursorIcon::PointingHand);
                            }
                            if install_resp.clicked() {
                                action = UpdateAction::StartDownload;
                            }
                        } else {
                            let open_btn = egui::Button::new(
                                egui::RichText::new("Unduh di GitHub")
                                    .font(bold_font(12.0))
                                    .color(BG_INSET),
                            )
                            .fill(ACCENT_CYAN)
                            .stroke(Stroke::NONE)
                            .corner_radius(CornerRadius::same(8))
                            .min_size(vec2(140.0, 34.0));
                            let open_resp = ui.add(open_btn);
                            if open_resp.hovered() {
                                ui.ctx().set_cursor_icon(egui::CursorIcon::PointingHand);
                            }
                            if open_resp.clicked() {
                                action = UpdateAction::OpenReleaseInBrowser(rel.html_url.clone());
                            }
                        }
                    });
                } else {
                    ui.with_layout(egui::Layout::right_to_left(Align::Center), |ui| {
                        let chk_label = if state.checking {
                            "Memeriksa..."
                        } else {
                            "Cek Ulang Sekarang"
                        };
                        let chk_btn = egui::Button::new(
                            egui::RichText::new(chk_label)
                                .font(bold_font(12.0))
                                .color(if state.checking { TEXT_MUTED } else { BG_INSET }),
                        )
                        .fill(if state.checking {
                            BG_INSET
                        } else {
                            ACCENT_CYAN
                        })
                        .stroke(Stroke::NONE)
                        .corner_radius(CornerRadius::same(8))
                        .min_size(vec2(148.0, 32.0));
                        let chk_resp = ui.add_enabled(!state.checking, chk_btn);
                        if !state.checking && chk_resp.hovered() {
                            ui.ctx().set_cursor_icon(egui::CursorIcon::PointingHand);
                        }
                        if chk_resp.clicked() {
                            action = UpdateAction::CheckNow;
                        }
                    });
                }
            });
        });

    if close_modal && !state.downloading {
        state.modal_open = false;
    }

    action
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
    let desired = vec2(ui.available_width(), 9.0);
    let (rect, _) = ui.allocate_exact_size(desired, Sense::hover());
    let painter = ui.painter();
    painter.rect_filled(rect, CornerRadius::same(4), BG_CARD);
    let clamped = fraction.clamp(0.0, 1.0);
    if clamped > 0.005 {
        let fill_w = (rect.width() * clamped).max(8.0).min(rect.width());
        let fill_rect = egui::Rect::from_min_size(pos2(rect.left(), rect.top()), vec2(fill_w, rect.height()));
        painter.rect_filled(fill_rect, CornerRadius::same(4), fill_color);
    }
}

fn changelog_kind_color(kind: ChangelogKind) -> Color32 {
    match kind {
        ChangelogKind::Added => STATUS_EMERALD,
        ChangelogKind::Changed => ACCENT_CYAN,
        ChangelogKind::Fixed => STATUS_AMBER,
        ChangelogKind::Security => STATUS_ROSE,
        ChangelogKind::Removed => TEXT_MUTED,
        ChangelogKind::Other => TEXT_SECONDARY,
    }
}

fn render_structured_changelog(ui: &mut egui::Ui, id_salt: &str, markdown: &str, max_height: f32) {
    let blocks = parse_changelog_markdown(markdown);

    inset_frame().show(ui, |ui| {
        ui.set_width(ui.available_width());
        egui::ScrollArea::vertical()
            .id_salt(id_salt)
            .max_height(max_height)
            .auto_shrink([false, false])
            .show(ui, |ui| {
                if blocks.is_empty() {
                    ui.add(
                        egui::Label::new(
                            egui::RichText::new(markdown)
                                .size(12.0)
                                .color(TEXT_SECONDARY),
                        )
                        .wrap(),
                    );
                    return;
                }

                for (b_idx, block) in blocks.iter().enumerate() {
                    if b_idx > 0 {
                        ui.add_space(10.0);
                        ui.separator();
                        ui.add_space(8.0);
                    }

                    if let Some(ver) = &block.version_label {
                        ui.horizontal(|ui| {
                            mini_pill(ui, ver, STATUS_EMERALD);
                            if let Some(dt) = &block.date {
                                ui.label(
                                    egui::RichText::new(dt)
                                        .font(mono_font(10.5))
                                        .color(TEXT_MUTED),
                                );
                            }
                        });
                        ui.add_space(6.0);
                    }

                    for (g_idx, group) in block.groups.iter().enumerate() {
                        if g_idx > 0 {
                            ui.add_space(8.0);
                        }
                        let g_col = changelog_kind_color(group.kind);
                        ui.horizontal(|ui| {
                            mini_pill(ui, &group.heading, g_col);
                        });
                        ui.add_space(4.0);

                        for item in &group.items {
                            ui.horizontal_top(|ui| {
                                ui.spacing_mut().item_spacing.x = 6.0;
                                let left_pad = if item.indent > 0 { 16.0 } else { 4.0 };
                                ui.add_space(left_pad);

                                let bullet_glyph = if item.indent > 0 { "◦" } else { "•" };
                                ui.label(
                                    egui::RichText::new(bullet_glyph)
                                        .font(bold_font(12.0))
                                        .color(g_col),
                                );

                                let mut job = LayoutJob::default();
                                if let Some(lead) = &item.lead {
                                    job.append(
                                        lead,
                                        0.0,
                                        TextFormat {
                                            font_id: bold_font(11.8),
                                            color: TEXT_PRIMARY,
                                            ..Default::default()
                                        },
                                    );
                                    if !item.text.is_empty() {
                                        job.append(
                                            ": ",
                                            0.0,
                                            TextFormat {
                                                font_id: bold_font(11.8),
                                                color: TEXT_MUTED,
                                                ..Default::default()
                                            },
                                        );
                                    }
                                }
                                if !item.text.is_empty() {
                                    job.append(
                                        &item.text,
                                        0.0,
                                        TextFormat {
                                            font_id: egui::FontId::proportional(11.8),
                                            color: TEXT_SECONDARY,
                                            ..Default::default()
                                        },
                                    );
                                }
                                ui.add(egui::Label::new(job).wrap());
                            });
                            ui.add_space(3.0);
                        }
                    }
                }
            });
    });
}
