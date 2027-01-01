use crate::core::safety::{check_delete_safety, SafetyDecision};
use crate::ui::analyzer_view::PendingAnalyzerDelete;
use crate::ui::icons::{paint_icon, IconKind};
use crate::ui::theme::{
    bold_font, inset_frame, mono_font, with_alpha, ACCENT_CYAN, BG_CARD, BG_INSET, BORDER_SUBTLE,
    STATUS_AMBER, STATUS_EMERALD, TEXT_MUTED, TEXT_PRIMARY, TEXT_SECONDARY,
};
use eframe::egui::{self, vec2, Align, Align2, Color32, CornerRadius, Margin, Sense, Stroke};
use std::path::PathBuf;

/// Menggeser indeks kursor fokus baris secara aman dengan clamping `0..total_rows`.
/// Jika belum ada fokus (`None`), tombol bawah (`delta >= 0`) mulai dari baris 0 dan
/// tombol atas (`delta < 0`) mulai dari baris terakhir.
pub fn move_focus_row(current: Option<usize>, delta: isize, total_rows: usize) -> Option<usize> {
    if total_rows == 0 {
        return None;
    }
    match current {
        None => Some(if delta >= 0 { 0 } else { total_rows - 1 }),
        Some(idx) => {
            let next = (idx as isize + delta).clamp(0, (total_rows - 1) as isize);
            Some(next as usize)
        }
    }
}

/// Menentukan target penghapusan tombol `Delete` di Tab Analisis Disk secara berurutan:
/// 1. Seluruh item yang dicentang (`selected_items`) bila ada;
/// 2. Baris yang sedang difokuskan kursor keyboard (`focused_item`) bila diizinkan guardrail;
/// 3. File yang sedang dipratinjau (`preview_item`) bila diizinkan guardrail.
///
/// Mengembalikan `Err(alasan)` apabila kandidat tunggal terfokus/dipratinjau diblokir guardrail.
pub fn resolve_analyzer_delete_targets(
    selected_items: Vec<PendingAnalyzerDelete>,
    focused_item: Option<PendingAnalyzerDelete>,
    preview_item: Option<PendingAnalyzerDelete>,
    whitelist: &[PathBuf],
) -> Result<Vec<PendingAnalyzerDelete>, String> {
    if !selected_items.is_empty() {
        return Ok(selected_items);
    }

    let candidate = focused_item.or(preview_item);
    let Some(item) = candidate else {
        return Ok(Vec::new());
    };

    match check_delete_safety(&item.path, whitelist) {
        SafetyDecision::Allowed => Ok(vec![item]),
        SafetyDecision::DeniedProtected(reason) | SafetyDecision::DeniedWhitelist(reason) => {
            Err(reason)
        }
        SafetyDecision::SkippedReparsePoint => {
            Err("Reparse point / junction dilindungi guardrail.".to_owned())
        }
    }
}

/// Modal Panduan Pintasan Keyboard (`?` atau `F1` atau klik tombol `?` di Sidebar).
pub fn show_shortcuts_modal(ctx: &egui::Context, open: &mut bool) {
    if !*open {
        return;
    }

    let mut close = false;

    egui::Window::new("rapidisk_shortcuts_modal")
        .title_bar(false)
        .collapsible(false)
        .resizable(false)
        .anchor(Align2::CENTER_CENTER, vec2(0.0, 0.0))
        .default_width(660.0)
        .max_width(660.0)
        .frame(
            egui::Frame::new()
                .fill(BG_CARD)
                .stroke(Stroke::new(1.0_f32, with_alpha(ACCENT_CYAN, 110)))
                .corner_radius(CornerRadius::same(14))
                .inner_margin(Margin::same(22)),
        )
        .show(ctx, |ui| {
            ui.set_width(660.0);

            // Header modal
            ui.horizontal(|ui| {
                let (ic, _) = ui.allocate_exact_size(vec2(20.0, 20.0), Sense::hover());
                paint_icon(ui.painter(), ic, IconKind::Info, ACCENT_CYAN);
                ui.vertical(|ui| {
                    ui.spacing_mut().item_spacing.y = 1.0;
                    ui.label(
                        egui::RichText::new("Panduan Pintasan Keyboard")
                            .font(bold_font(16.5))
                            .color(TEXT_PRIMARY),
                    );
                    ui.label(
                        egui::RichText::new(
                            "Otomatis nonaktif saat mengetik pada kotak input teks.",
                        )
                        .size(11.5)
                        .color(TEXT_SECONDARY),
                    );
                });

                ui.with_layout(egui::Layout::right_to_left(Align::Center), |ui| {
                    let close_btn = egui::Button::new(
                        egui::RichText::new("Tutup (Esc)")
                            .font(bold_font(11.5))
                            .color(TEXT_PRIMARY),
                    )
                    .fill(BG_INSET)
                    .stroke(Stroke::new(1.0_f32, BORDER_SUBTLE))
                    .corner_radius(CornerRadius::same(7))
                    .min_size(vec2(88.0, 28.0));
                    let resp = ui.add(close_btn);
                    if resp.hovered() {
                        ui.ctx().set_cursor_icon(egui::CursorIcon::PointingHand);
                    }
                    if resp.clicked() {
                        close = true;
                    }
                });
            });

            ui.add_space(14.0);

            ui.columns(2, |cols| {
                // Kolom 1: Global, Pembersih, Salin Cepat & Scroll
                cols[0].vertical(|ui| {
                    section_heading(ui, "Global & Modal", ACCENT_CYAN);
                    ui.add_space(6.0);
                    inset_frame().show(ui, |ui| {
                        ui.set_width(ui.available_width());
                        shortcut_row(ui, "Ctrl + 1..7", "Pindah antar 7 tab navigasi");
                        shortcut_row(ui, "F5", "Pindai ulang kontekstual di tab aktif");
                        shortcut_row(ui, "PgUp / PgDn", "Scroll halaman cepat di semua tab");
                        shortcut_row(ui, "?  /  F1", "Buka atau tutup panduan ini");
                        shortcut_row(ui, "Enter", "Konfirmasi cepat Modal Recycle Bin");
                        shortcut_row(ui, "Esc", "Tutup modal / Lightbox / Preview / fokus");
                    });

                    ui.add_space(10.0);
                    section_heading(ui, "Pembersih, Salin Cepat & Lainnya", STATUS_AMBER);
                    ui.add_space(6.0);
                    inset_frame().show(ui, |ui| {
                        ui.set_width(ui.available_width());
                        shortcut_row(ui, "↑  /  ↓", "Pindah fokus target/antrean atau scroll");
                        shortcut_row(ui, "Space", "Centang target Pembersih / Jeda Salin");
                        shortcut_row(ui, "Enter / ← / →", "Expand / collapse sub-lokasi Pembersih");
                        shortcut_row(ui, "Delete", "Hapus item fokus dari antrean Salin Cepat");
                        shortcut_row(ui, "Ctrl + A", "Pilih / batal pilih semua target Pembersih");
                    });
                });

                // Kolom 2: Analisis Disk & File Duplikat
                cols[1].vertical(|ui| {
                    section_heading(ui, "Analisis Disk & File Duplikat", STATUS_EMERALD);
                    ui.add_space(6.0);
                    inset_frame().show(ui, |ui| {
                        ui.set_width(ui.available_width());
                        shortcut_row(ui, "↑  /  ↓", "Geser fokus baris + Live Preview");
                        shortcut_row(ui, "Shift + ↑/↓", "Seleksi rentang baris aman");
                        shortcut_row(ui, "Home / End", "Lompat ke baris pertama / terakhir");
                        shortcut_row(ui, "Space", "Centang / batal centang baris fokus");
                        shortcut_row(ui, "Enter", "Masuk folder / buka Preview & Lightbox");
                        shortcut_row(ui, "Backspace", "Naik satu level folder (Analisis Disk)");
                        shortcut_row(ui, "Delete", "Hapus item terpilih/fokus (Modal aman)");
                        shortcut_row(ui, "Ctrl + A", "Pilih semua / Smart Select aman");
                        shortcut_row(ui, "←  /  →", "File prev / next saat Preview aktif");
                    });
                });
            });

            ui.add_space(12.0);
            ui.horizontal(|ui| {
                ui.label(
                    egui::RichText::new("Tips:")
                        .font(bold_font(11.0))
                        .color(STATUS_AMBER),
                );
                ui.label(
                    egui::RichText::new(
                        "Tekan Delete lalu Enter untuk memindahkan item ke Recycle Bin dalam 2 ketukan cepat (tetap aman dengan konfirmasi).",
                    )
                    .size(11.0)
                    .color(TEXT_MUTED),
                );
            });
        });

    if close {
        *open = false;
    }
}

fn section_heading(ui: &mut egui::Ui, title: &str, accent: Color32) {
    ui.horizontal(|ui| {
        let (dot, _) = ui.allocate_exact_size(vec2(8.0, 8.0), Sense::hover());
        ui.painter().circle_filled(dot.center(), 3.5, accent);
        ui.label(
            egui::RichText::new(title)
                .font(bold_font(12.5))
                .color(TEXT_PRIMARY),
        );
    });
}

fn shortcut_row(ui: &mut egui::Ui, keys: &str, desc: &str) {
    ui.horizontal(|ui| {
        egui::Frame::new()
            .fill(BG_CARD)
            .stroke(Stroke::new(1.0_f32, BORDER_SUBTLE))
            .corner_radius(CornerRadius::same(5))
            .inner_margin(Margin::symmetric(7, 2))
            .show(ui, |ui| {
                ui.set_min_width(78.0);
                ui.label(
                    egui::RichText::new(keys)
                        .font(mono_font(10.5))
                        .color(ACCENT_CYAN),
                );
            });
        ui.add_space(4.0);
        ui.label(
            egui::RichText::new(desc)
                .size(11.0)
                .color(TEXT_SECONDARY),
        );
    });
    ui.add_space(4.0);
}

#[cfg(test)]
mod tests {
    use super::*;

    fn dummy_item(name: &str, path: &str) -> PendingAnalyzerDelete {
        PendingAnalyzerDelete {
            name: name.to_owned(),
            path: PathBuf::from(path),
            size_on_disk: 1024,
            is_dir: false,
        }
    }

    #[test]
    fn test_move_focus_row_bounds_and_init() {
        assert_eq!(move_focus_row(None, 1, 0), None);
        assert_eq!(move_focus_row(None, 1, 5), Some(0));
        assert_eq!(move_focus_row(None, -1, 5), Some(4));
        assert_eq!(move_focus_row(Some(0), -1, 5), Some(0));
        assert_eq!(move_focus_row(Some(4), 1, 5), Some(4));
        assert_eq!(move_focus_row(Some(1), 2, 5), Some(3));
        assert_eq!(move_focus_row(Some(3), -2, 5), Some(1));
    }

    #[test]
    fn test_resolve_delete_targets_priority() {
        let sel = vec![
            dummy_item("a.tmp", r"D:\Work\a.tmp"),
            dummy_item("b.tmp", r"D:\Work\b.tmp"),
        ];
        let focused = Some(dummy_item("c.tmp", r"D:\Work\c.tmp"));
        let preview = Some(dummy_item("d.tmp", r"D:\Work\d.tmp"));

        // 1. Multi-seleksi selalu didahulukan
        let res = resolve_analyzer_delete_targets(sel.clone(), focused.clone(), preview.clone(), &[])
            .unwrap();
        assert_eq!(res.len(), 2);
        assert_eq!(res[0].name, "a.tmp");

        // 2. Tanpa seleksi -> pakai baris fokus
        let res = resolve_analyzer_delete_targets(vec![], focused, preview.clone(), &[]).unwrap();
        assert_eq!(res.len(), 1);
        assert_eq!(res[0].name, "c.tmp");

        // 3. Tanpa seleksi & fokus -> pakai file preview
        let res = resolve_analyzer_delete_targets(vec![], None, preview, &[]).unwrap();
        assert_eq!(res.len(), 1);
        assert_eq!(res[0].name, "d.tmp");

        // 4. Kandidat dilindungi sistem -> kembalikan Err
        let protected = Some(dummy_item("System32", r"C:\Windows\System32"));
        assert!(resolve_analyzer_delete_targets(vec![], protected, None, &[]).is_err());

        // 5. Kandidat masuk whitelist -> kembalikan Err
        let wl = vec![PathBuf::from(r"D:\Work\KeepMe")];
        let wl_item = Some(dummy_item("keep.bin", r"D:\Work\KeepMe\keep.bin"));
        assert!(resolve_analyzer_delete_targets(vec![], wl_item, None, &wl).is_err());
    }
}
