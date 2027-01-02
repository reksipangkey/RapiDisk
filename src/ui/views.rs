use crate::app::NavTab;
use crate::core::cleaner::CleanTarget;
use crate::core::config::RapiDiskConfig;
use crate::core::drives::DriveInfo;
use crate::core::history::HistoryStore;
use crate::core::temp_log::TempLogStore;
use crate::core::updater::current_app_version;
use crate::ui::analyzer_view::{show_analyzer_view, AnalyzerAction, AnalyzerState};
use crate::ui::cleaner_view::{show_cleaner_content, CleanerAction, CleanerUiInputs};
use crate::ui::dashboard::{show_dashboard, DashboardAction, DashboardAnimState};
use crate::ui::duplicates_view::{show_duplicates_view, DuplicatesAction, DuplicatesUiState};
use crate::ui::fast_copy_view::{show_fast_copy_view, FastCopyAction, FastCopyUiState};
use crate::ui::history_view::{show_history_view, HistoryAction, HistoryUiState};
use crate::ui::maintenance_view::{
    show_maintenance_view, MaintenanceAction, MaintenanceUiState,
};
use crate::ui::theme::{
    bold_font, with_alpha, ACCENT_CYAN, BG_CANVAS, STATUS_EMERALD, TEXT_PRIMARY, TEXT_SECONDARY,
};
use crate::ui::update_modal::{show_update_banner, UpdateAction, UpdateUiState};
use eframe::egui::{self, Color32, CornerRadius, Margin, Stroke};

pub enum MainContentAction {
    None,
    Dashboard(DashboardAction),
    Cleaner(CleanerAction),
    Analyzer(AnalyzerAction),
    Duplicates(DuplicatesAction),
    FastCopy(FastCopyAction),
    Maintenance(MaintenanceAction),
    History(HistoryAction),
    Update(UpdateAction),
}

#[allow(clippy::too_many_arguments)]
pub fn show_main_content(
    ctx: &egui::Context,
    active_tab: NavTab,
    drives: &[DriveInfo],
    targets: &mut [CleanTarget],
    config: &RapiDiskConfig,
    cleaner_inputs: &mut CleanerUiInputs,
    analyzer: &mut AnalyzerState,
    duplicates: &mut DuplicatesUiState,
    fast_copy: &mut FastCopyUiState,
    maintenance: &mut MaintenanceUiState,
    history_store: &HistoryStore,
    temp_log: &TempLogStore,
    history_ui: &mut HistoryUiState,
    dashboard_anim: &DashboardAnimState,
    update_ui: &UpdateUiState,
    selected_preview_norm: Option<&str>,
    is_dragging_files: bool,
    page_scroll_delta_y: f32,
    is_admin: bool,
    is_scanning: bool,
    is_cleaning: bool,
) -> MainContentAction {
    let mut out = MainContentAction::None;

    egui::CentralPanel::default()
        .frame(
            egui::Frame::new()
                .fill(BG_CANVAS)
                .inner_margin(Margin::symmetric(28, 22)),
        )
        .show(ctx, |ui| {
            // Header Tab
            ui.horizontal(|ui| {
                ui.vertical(|ui| {
                    ui.spacing_mut().item_spacing.y = 3.0;
                    ui.label(
                        egui::RichText::new(active_tab.title())
                            .font(bold_font(22.0))
                            .color(TEXT_PRIMARY),
                    );
                    ui.label(
                        egui::RichText::new(active_tab.subtitle())
                            .size(13.0)
                            .color(TEXT_SECONDARY),
                    );
                });

                ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                    let ver_pill = format!("RapiDisk v{}", current_app_version());
                    let (pill_label, pill_color) = match active_tab {
                        NavTab::Dashboard => (ver_pill.as_str(), STATUS_EMERALD),
                        NavTab::Cleaner => ("4 Grup Terkurasi", STATUS_EMERALD),
                        NavTab::Analyzer => ("Treemap & Preview", STATUS_EMERALD),
                        NavTab::Duplicates => ("SHA-256 3-Tahap", ACCENT_CYAN),
                        NavTab::FastCopy => ("Pipeline 8 MB", ACCENT_CYAN),
                        NavTab::Maintenance => ("DISM & Relokasi", ACCENT_CYAN),
                        NavTab::History => ("history.json", ACCENT_CYAN),
                    };
                    pill_badge(ui, pill_label, pill_color);
                });
            });

            if update_ui.available_release.is_some() && !update_ui.banner_dismissed {
                ui.add_space(12.0);
                let upd_act = show_update_banner(ui, update_ui);
                if !matches!(upd_act, UpdateAction::None) {
                    out = MainContentAction::Update(upd_act);
                }
                ui.add_space(12.0);
            } else {
                ui.add_space(18.0);
            }

            egui::ScrollArea::vertical()
                .auto_shrink([false, false])
                .show(ui, |ui| {
                    if page_scroll_delta_y.abs() > 0.1 {
                        ui.scroll_with_delta(egui::vec2(0.0, page_scroll_delta_y));
                    }
                    match active_tab {
                    NavTab::Dashboard => {
                        let act = show_dashboard(
                            ui,
                            drives,
                            targets,
                            temp_log,
                            is_admin,
                            is_scanning,
                            history_store.total_reclaimed_bytes(),
                            dashboard_anim,
                        );
                        if !matches!(act, DashboardAction::None) {
                            out = MainContentAction::Dashboard(act);
                        }
                    }
                    NavTab::Cleaner => {
                        let act = show_cleaner_content(
                            ui,
                            targets,
                            config,
                            cleaner_inputs,
                            is_admin,
                            is_scanning || is_cleaning,
                        );
                        if !matches!(act, CleanerAction::None) {
                            out = MainContentAction::Cleaner(act);
                        }
                    }
                    NavTab::Analyzer => {
                        let wl = config.whitelist_paths();
                        let act = show_analyzer_view(
                            ui,
                            analyzer,
                            drives,
                            &wl,
                            selected_preview_norm,
                        );
                        if !matches!(act, AnalyzerAction::None) {
                            out = MainContentAction::Analyzer(act);
                        }
                    }
                    NavTab::Duplicates => {
                        let act = show_duplicates_view(
                            ui,
                            duplicates,
                            drives,
                            selected_preview_norm,
                            is_dragging_files,
                        );
                        if !matches!(act, DuplicatesAction::None) {
                            out = MainContentAction::Duplicates(act);
                        }
                    }
                    NavTab::FastCopy => {
                        let act = show_fast_copy_view(ui, fast_copy, drives, is_dragging_files);
                        if !matches!(act, FastCopyAction::None) {
                            out = MainContentAction::FastCopy(act);
                        }
                    }
                    NavTab::Maintenance => {
                        let act = show_maintenance_view(ui, maintenance, is_admin);
                        if !matches!(act, MaintenanceAction::None) {
                            out = MainContentAction::Maintenance(act);
                        }
                    }
                    NavTab::History => {
                        let act =
                            show_history_view(ui, history_store, temp_log, history_ui, is_admin);
                        if !matches!(act, HistoryAction::None) {
                            out = MainContentAction::History(act);
                        }
                    }
                    }
                });
        });

    out
}

fn pill_badge(ui: &mut egui::Ui, text: &str, color: Color32) {
    egui::Frame::new()
        .fill(with_alpha(color, 26))
        .stroke(Stroke::new(1.0_f32, with_alpha(color, 90)))
        .corner_radius(CornerRadius::same(14))
        .inner_margin(Margin::symmetric(12, 4))
        .show(ui, |ui| {
            ui.label(egui::RichText::new(text).font(bold_font(11.5)).color(color));
        });
}
