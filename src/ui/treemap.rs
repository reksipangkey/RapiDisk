use crate::core::format::{format_bytes, format_count};
use crate::core::safety::normalize_windows_path;
use crate::core::scanner::DiskNode;
use crate::ui::dashboard::ease_out_cubic;
use crate::ui::theme::{
    bold_font, mono_font, with_alpha, ACCENT_CYAN, BG_CARD, BG_INSET, BORDER_SUBTLE, STATUS_AMBER,
    STATUS_EMERALD, STATUS_ROSE, TEXT_MUTED, TEXT_PRIMARY, TEXT_SECONDARY,
};
use eframe::egui::{self, pos2, vec2, Align2, Color32, CornerRadius, Rect, Sense, Stroke, StrokeKind};
use std::time::Instant;

const MAX_TREEMAP_TILES: usize = 42;
const TILE_ANIM_DURATION_SECS: f32 = 0.36;
const TILE_STAGGER_SECS: f32 = 0.012;
const TILE_MAX_STAGGER_SECS: f32 = 0.16;
const BAR_ANIM_DURATION_SECS: f32 = 0.42;
const BAR_STAGGER_SECS: f32 = 0.014;
const BAR_MAX_STAGGER_SECS: f32 = 0.18;

/// Status animasi masuk (*Zoom-Pop + Stagger*) untuk Treemap & Ranked Horizontal Bars.
/// Hanya memicu repaint selama durasi animasi aktif agar CPU tetap 0% saat idle.
pub struct TreemapAnimState {
    started_at: Instant,
}

impl Default for TreemapAnimState {
    fn default() -> Self {
        Self::new()
    }
}

impl TreemapAnimState {
    pub fn new() -> Self {
        Self {
            started_at: Instant::now(),
        }
    }

    pub fn restart(&mut self) {
        self.started_at = Instant::now();
    }

    pub fn tile_stagger_delay(tile_idx: usize) -> f32 {
        (tile_idx as f32 * TILE_STAGGER_SECS).min(TILE_MAX_STAGGER_SECS)
    }

    pub fn tile_factor(&self, tile_idx: usize) -> f32 {
        let elapsed = self.started_at.elapsed().as_secs_f32();
        let delay = Self::tile_stagger_delay(tile_idx);
        if elapsed <= delay {
            0.0
        } else {
            ease_out_cubic((elapsed - delay) / TILE_ANIM_DURATION_SECS)
        }
    }

    pub fn bar_factor(&self, row_idx: usize) -> f32 {
        let elapsed = self.started_at.elapsed().as_secs_f32();
        let delay = (row_idx as f32 * BAR_STAGGER_SECS).min(BAR_MAX_STAGGER_SECS);
        if elapsed <= delay {
            0.0
        } else {
            ease_out_cubic((elapsed - delay) / BAR_ANIM_DURATION_SECS)
        }
    }

    pub fn is_animating(&self, item_count: usize) -> bool {
        let max_tile_delay = if item_count == 0 {
            0.0
        } else {
            Self::tile_stagger_delay(item_count.saturating_sub(1))
        };
        let max_bar_delay = if item_count == 0 {
            0.0
        } else {
            ((item_count.saturating_sub(1)) as f32 * BAR_STAGGER_SECS).min(BAR_MAX_STAGGER_SECS)
        };
        let total_window =
            (max_tile_delay + TILE_ANIM_DURATION_SECS).max(max_bar_delay + BAR_ANIM_DURATION_SECS);
        self.started_at.elapsed().as_secs_f32() < total_window + 0.02
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum TreemapClick {
    DrillDownDir(usize),
    PreviewFile(usize),
}

/// Palet warna harmonis gelap (dirancang khusus untuk kontras tinggi pada latar `#0D1017`).
const TILE_PALETTE: [Color32; 8] = [
    Color32::from_rgb(0x0E, 0x74, 0x90), // Cyan Deep
    Color32::from_rgb(0x43, 0x38, 0xCA), // Indigo Deep
    Color32::from_rgb(0x04, 0x78, 0x57), // Emerald Deep
    Color32::from_rgb(0x0F, 0x76, 0x6E), // Teal Deep
    Color32::from_rgb(0xB4, 0x53, 0x09), // Amber Deep
    Color32::from_rgb(0x6D, 0x28, 0xD9), // Violet Deep
    Color32::from_rgb(0x03, 0x69, 0xA1), // Sky Deep
    Color32::from_rgb(0xBE, 0x12, 0x3C), // Rose Deep
];

#[derive(Debug, Clone)]
pub struct TreemapTile {
    /// `Some(idx)` merujuk ke `parent.children[idx]`; `None` adalah tile agregat "Lainnya".
    pub child_index: Option<usize>,
    pub label: String,
    pub size_on_disk: u64,
    pub logical_size: u64,
    pub is_dir: bool,
    pub is_sparse: bool,
    pub file_count: u64,
    pub path_display: String,
    pub rect: Rect,
    pub color: Color32,
}

/// Menggambar Interactive Squarified Treemap via `egui::Painter` dengan animasi Zoom-Pop + Stagger.
/// Mengembalikan `TreemapClick::DrillDownDir(idx)` saat kotak folder diklik,
/// atau `TreemapClick::PreviewFile(idx)` saat kotak file diklik.
pub fn show_squarified_treemap(
    ui: &mut egui::Ui,
    node: &DiskNode,
    height: f32,
    selected_file_norm: Option<&str>,
    anim: &TreemapAnimState,
) -> Option<TreemapClick> {
    let available_w = ui.available_width().max(260.0);
    let (canvas_rect, _) = ui.allocate_exact_size(vec2(available_w, height), Sense::hover());

    let painter = ui.painter();
    painter.rect_filled(canvas_rect, CornerRadius::same(10), BG_INSET);
    painter.rect_stroke(
        canvas_rect,
        CornerRadius::same(10),
        Stroke::new(1.0_f32, BORDER_SUBTLE),
        StrokeKind::Inside,
    );

    let inner_bounds = canvas_rect.shrink(6.0);
    if node.children.is_empty() || node.size_on_disk == 0 {
        painter.text(
            canvas_rect.center(),
            Align2::CENTER_CENTER,
            "Folder ini kosong atau tidak memiliki berkas terukur (0 B).",
            egui::FontId::proportional(13.0),
            TEXT_MUTED,
        );
        return None;
    }

    let tiles = build_treemap_tiles(node, inner_bounds);
    if anim.is_animating(tiles.len()) {
        ui.ctx().request_repaint();
    }

    let mut click_event: Option<TreemapClick> = None;
    let pointer_pos = ui.input(|i| i.pointer.hover_pos());
    let mut hovered_tile: Option<&TreemapTile> = None;

    for (tile_idx, tile) in tiles.iter().enumerate() {
        let base_rect = tile.rect.shrink(1.5);
        if base_rect.width() < 2.0 || base_rect.height() < 2.0 {
            continue;
        }

        let t = anim.tile_factor(tile_idx);
        if t <= 0.005 {
            continue;
        }

        // Skala Zoom-Pop halus 86% -> 100% dari pusat kotak
        let scale = 0.86 + 0.14 * t;
        let draw_rect = Rect::from_center_size(base_rect.center(), base_rect.size() * scale);

        let is_hovered = pointer_pos
            .map(|p| base_rect.contains(p))
            .unwrap_or(false);
        if is_hovered {
            hovered_tile = Some(tile);
        }

        let is_selected_file = !tile.is_dir
            && tile.child_index.is_some()
            && selected_file_norm
                .map(|sel| {
                    tile.child_index
                        .and_then(|ci| node.children.get(ci))
                        .map(|c| normalize_windows_path(&c.path) == sel)
                        .unwrap_or(false)
                })
                .unwrap_or(false);

        let tile_id = ui.id().with(("treemap_tile", tile_idx, &tile.label));
        let sense = if tile.child_index.is_some() {
            Sense::click()
        } else {
            Sense::hover()
        };
        let resp = ui.interact(base_rect, tile_id, sense);
        if resp.hovered() && tile.child_index.is_some() {
            ui.ctx().set_cursor_icon(egui::CursorIcon::PointingHand);
        }
        if resp.clicked() {
            if let Some(ci) = tile.child_index {
                click_event = Some(if tile.is_dir {
                    TreemapClick::DrillDownDir(ci)
                } else {
                    TreemapClick::PreviewFile(ci)
                });
            }
        }

        // Transisi hover halus menggunakan animate_bool
        let hover_t = ui
            .ctx()
            .animate_bool(tile_id.with("hover_glow"), is_hovered || is_selected_file);

        let target_alpha = 185.0 + 53.0 * hover_t;
        let fill_alpha = (target_alpha * t).clamp(0.0, 255.0) as u8;
        let fill = with_alpha(tile.color, fill_alpha);

        let border_base = if is_selected_file {
            ACCENT_CYAN
        } else {
            lerp_color(tile.color, TEXT_PRIMARY, hover_t * 0.85)
        };
        let border_color = with_alpha(border_base, (255.0 * t).clamp(0.0, 255.0) as u8);
        let border_w = if is_selected_file {
            2.2_f32
        } else {
            1.0_f32 + 0.7_f32 * hover_t
        };

        painter.rect_filled(draw_rect, CornerRadius::same(5), fill);
        painter.rect_stroke(
            draw_rect,
            CornerRadius::same(5),
            Stroke::new(border_w, border_color),
            StrokeKind::Inside,
        );

        // Gambar label & ukuran jika kotak cukup lega (fade-in halus mengikuti `t`)
        let text_alpha = ((t - 0.15) / 0.85).clamp(0.0, 1.0);
        if text_alpha > 0.02 && draw_rect.width() >= 54.0 && draw_rect.height() >= 28.0 {
            let clip = painter.with_clip_rect(draw_rect.shrink(5.0));
            let text_pos = pos2(draw_rect.left() + 7.0, draw_rect.top() + 6.0);
            let title_text = if tile.is_sparse {
                format!("{} [Sparse]", tile.label)
            } else {
                tile.label.clone()
            };
            clip.text(
                text_pos,
                Align2::LEFT_TOP,
                title_text,
                bold_font(11.5),
                with_alpha(TEXT_PRIMARY, (255.0 * text_alpha) as u8),
            );

            if draw_rect.height() >= 44.0 {
                let pct = if node.size_on_disk > 0 {
                    (tile.size_on_disk as f64 / node.size_on_disk as f64) * 100.0
                } else {
                    0.0
                };
                let sub = if draw_rect.width() >= 112.0 {
                    format!("{} • {:.1}%", format_bytes(tile.size_on_disk), pct)
                } else {
                    format_bytes(tile.size_on_disk)
                };
                clip.text(
                    pos2(draw_rect.left() + 7.0, draw_rect.top() + 23.0),
                    Align2::LEFT_TOP,
                    sub,
                    mono_font(10.5),
                    with_alpha(TEXT_PRIMARY, (215.0 * text_alpha) as u8),
                );
            }
        }
    }

    // Rich hover tooltip mengikuti kursor
    if let Some(tile) = hovered_tile {
        let pct = if node.size_on_disk > 0 {
            (tile.size_on_disk as f64 / node.size_on_disk as f64) * 100.0
        } else {
            0.0
        };

        egui::show_tooltip_at_pointer(
            ui.ctx(),
            ui.layer_id(),
            egui::Id::new("rapidisk_treemap_tooltip"),
            |ui| {
                ui.set_max_width(340.0);
                ui.spacing_mut().item_spacing.y = 4.0;

                ui.horizontal(|ui| {
                    ui.label(
                        egui::RichText::new(&tile.label)
                            .font(bold_font(13.0))
                            .color(TEXT_PRIMARY),
                    );
                    if tile.is_sparse {
                        ui.label(
                            egui::RichText::new("[Sparse]")
                                .font(bold_font(10.5))
                                .color(STATUS_AMBER),
                        );
                    }
                });

                if !tile.path_display.is_empty() {
                    ui.label(
                        egui::RichText::new(&tile.path_display)
                            .font(mono_font(10.5))
                            .color(TEXT_MUTED),
                    );
                }

                ui.add_space(2.0);
                tooltip_kv(
                    ui,
                    "Ukuran di Disk (Fisik)",
                    &format!("{} ({:.1}%)", format_bytes(tile.size_on_disk), pct),
                    ACCENT_CYAN,
                );
                if tile.logical_size != tile.size_on_disk {
                    tooltip_kv(
                        ui,
                        "Ukuran Logis",
                        &format_bytes(tile.logical_size),
                        if tile.is_sparse {
                            STATUS_AMBER
                        } else {
                            TEXT_SECONDARY
                        },
                    );
                }
                if tile.is_dir {
                    tooltip_kv(
                        ui,
                        "Jumlah File",
                        &format!("{} file", format_count(tile.file_count)),
                        TEXT_SECONDARY,
                    );
                }

                if tile.is_dir && tile.child_index.is_some() {
                    ui.add_space(2.0);
                    ui.label(
                        egui::RichText::new("Klik kotak untuk masuk ke folder (drill-down)")
                            .size(11.0)
                            .color(STATUS_EMERALD),
                    );
                } else if !tile.is_dir && tile.child_index.is_some() {
                    ui.add_space(2.0);
                    ui.label(
                        egui::RichText::new("Klik kotak untuk melihat pratinjau file")
                            .size(11.0)
                            .color(ACCENT_CYAN),
                    );
                }
            },
        );
    }

    click_event
}

fn lerp_color(a: Color32, b: Color32, t: f32) -> Color32 {
    let t = t.clamp(0.0, 1.0);
    let r = (a.r() as f32 + (b.r() as f32 - a.r() as f32) * t).round() as u8;
    let g = (a.g() as f32 + (b.g() as f32 - a.g() as f32) * t).round() as u8;
    let bl = (a.b() as f32 + (b.b() as f32 - a.b() as f32) * t).round() as u8;
    Color32::from_rgb(r, g, bl)
}

fn tooltip_kv(ui: &mut egui::Ui, k: &str, v: &str, color: Color32) {
    ui.horizontal(|ui| {
        ui.label(egui::RichText::new(format!("{k}:")).size(11.5).color(TEXT_SECONDARY));
        ui.label(egui::RichText::new(v).font(mono_font(11.5)).color(color));
    });
}

fn build_treemap_tiles(parent: &DiskNode, bounds: Rect) -> Vec<TreemapTile> {
    let total = parent.size_on_disk;
    if total == 0 || bounds.width() <= 1.0 || bounds.height() <= 1.0 {
        return Vec::new();
    }

    let mut entries: Vec<(Option<usize>, f64)> = Vec::new();
    let mut others_size: u64 = 0;
    let mut others_logical: u64 = 0;
    let mut others_files: u64 = 0;
    let mut others_count: usize = 0;

    for (idx, child) in parent.children.iter().enumerate() {
        if child.size_on_disk == 0 {
            continue;
        }
        let ratio = child.size_on_disk as f64 / total as f64;
        if entries.len() < MAX_TREEMAP_TILES && ratio >= 0.0035 {
            entries.push((Some(idx), child.size_on_disk as f64));
        } else {
            others_size = others_size.saturating_add(child.size_on_disk);
            others_logical = others_logical.saturating_add(child.logical_size);
            others_files = others_files.saturating_add(child.file_count);
            others_count += 1;
        }
    }

    if others_size > 0 {
        entries.push((None, others_size as f64));
    }

    let weights: Vec<f64> = entries.iter().map(|(_, w)| *w).collect();
    let rects = squarify_rects(&weights, bounds);

    let mut tiles = Vec::with_capacity(entries.len());
    for (i, ((child_opt, _), rect)) in entries.into_iter().zip(rects).enumerate() {
        match child_opt {
            Some(child_idx) => {
                let c = &parent.children[child_idx];
                let color = if c.is_sparse {
                    STATUS_ROSE
                } else if c.is_dir {
                    TILE_PALETTE[i % TILE_PALETTE.len()]
                } else {
                    Color32::from_rgb(0x33, 0x41, 0x55) // Slate elegan untuk file tunggal
                };
                tiles.push(TreemapTile {
                    child_index: Some(child_idx),
                    label: c.name.clone(),
                    size_on_disk: c.size_on_disk,
                    logical_size: c.logical_size,
                    is_dir: c.is_dir,
                    is_sparse: c.is_sparse,
                    file_count: c.file_count,
                    path_display: c.path.display().to_string(),
                    rect,
                    color,
                });
            }
            None => {
                tiles.push(TreemapTile {
                    child_index: None,
                    label: format!("Lainnya ({others_count} item)"),
                    size_on_disk: others_size,
                    logical_size: others_logical,
                    is_dir: false,
                    is_sparse: false,
                    file_count: others_files,
                    path_display: "Gabungan item berukuran kecil di folder ini".to_owned(),
                    rect,
                    color: BG_CARD,
                });
            }
        }
    }

    tiles
}

/// Algoritma **Squarified Treemap** (Bruls, Huizing, van Wijk) yang membagi `bounds`
/// menjadi kotak-kotak proporsional sesuai bobot `weights` (terurut menurun) dengan rasio aspek mendekati persegi.
pub fn squarify_rects(weights: &[f64], bounds: Rect) -> Vec<Rect> {
    let total_weight: f64 = weights.iter().copied().filter(|&w| w > 0.0).sum();
    if weights.is_empty() || total_weight <= 0.0 || bounds.width() <= 0.0 || bounds.height() <= 0.0 {
        return vec![Rect::NOTHING; weights.len()];
    }

    let total_area = (bounds.width() as f64) * (bounds.height() as f64);
    let areas: Vec<f64> = weights
        .iter()
        .map(|&w| (w.max(0.0) / total_weight) * total_area)
        .collect();

    let mut out = vec![Rect::NOTHING; weights.len()];
    let mut rem_rect = bounds;
    let mut start = 0usize;

    while start < areas.len() {
        let short_side = (rem_rect.width().min(rem_rect.height()) as f64).max(1e-6);
        let mut end = start + 1;
        let mut row_sum = areas[start];
        let mut best_worst = worst_aspect_ratio(&areas[start..end], row_sum, short_side);

        while end < areas.len() {
            let next_sum = row_sum + areas[end];
            let candidate_worst = worst_aspect_ratio(&areas[start..=end], next_sum, short_side);
            if candidate_worst <= best_worst {
                row_sum = next_sum;
                best_worst = candidate_worst;
                end += 1;
            } else {
                break;
            }
        }

        // Susun baris `start..end` sepanjang sisi terpendek `rem_rect`
        let horizontal_strip = rem_rect.width() >= rem_rect.height();
        if horizontal_strip {
            // Strip vertikal di sisi kiri `rem_rect`
            let strip_w = ((row_sum / (rem_rect.height() as f64).max(1e-6)) as f32)
                .clamp(0.0, rem_rect.width());
            let mut y = rem_rect.top();
            for i in start..end {
                let h = if i + 1 == end {
                    (rem_rect.bottom() - y).max(0.0)
                } else {
                    ((areas[i] / (strip_w as f64).max(1e-6)) as f32)
                        .clamp(0.0, (rem_rect.bottom() - y).max(0.0))
                };
                out[i] = Rect::from_min_size(pos2(rem_rect.left(), y), vec2(strip_w, h));
                y += h;
            }
            rem_rect = Rect::from_min_max(
                pos2((rem_rect.left() + strip_w).min(rem_rect.right()), rem_rect.top()),
                rem_rect.max,
            );
        } else {
            // Strip horizontal di sisi atas `rem_rect`
            let strip_h = ((row_sum / (rem_rect.width() as f64).max(1e-6)) as f32)
                .clamp(0.0, rem_rect.height());
            let mut x = rem_rect.left();
            for i in start..end {
                let w = if i + 1 == end {
                    (rem_rect.right() - x).max(0.0)
                } else {
                    ((areas[i] / (strip_h as f64).max(1e-6)) as f32)
                        .clamp(0.0, (rem_rect.right() - x).max(0.0))
                };
                out[i] = Rect::from_min_size(pos2(x, rem_rect.top()), vec2(w, strip_h));
                x += w;
            }
            rem_rect = Rect::from_min_max(
                pos2(rem_rect.left(), (rem_rect.top() + strip_h).min(rem_rect.bottom())),
                rem_rect.max,
            );
        }

        start = end;
    }

    out
}

fn worst_aspect_ratio(row: &[f64], row_sum: f64, side: f64) -> f64 {
    if row.is_empty() || row_sum <= 0.0 || side <= 0.0 {
        return f64::INFINITY;
    }
    let s2 = side * side;
    let sum2 = row_sum * row_sum;
    let mut worst = 0.0_f64;
    for &a in row {
        if a <= 0.0 {
            continue;
        }
        let r1 = (s2 * a) / sum2;
        let r2 = sum2 / (s2 * a);
        worst = worst.max(r1.max(r2));
    }
    worst
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn test_squarified_treemap_bounds_and_total_area() {
        let bounds = Rect::from_min_size(pos2(0.0, 0.0), vec2(600.0, 400.0));
        let weights = vec![60.0, 60.0, 40.0, 30.0, 20.0, 20.0, 10.0];
        let rects = squarify_rects(&weights, bounds);

        assert_eq!(rects.len(), weights.len());
        let mut total_area = 0.0_f64;
        for r in &rects {
            assert!(r.width() > 0.0 && r.height() > 0.0);
            assert!(r.left() >= bounds.left() - 0.1);
            assert!(r.top() >= bounds.top() - 0.1);
            assert!(r.right() <= bounds.right() + 0.1);
            assert!(r.bottom() <= bounds.bottom() + 0.1);
            total_area += (r.width() as f64) * (r.height() as f64);
        }
        let expected_area = 600.0 * 400.0;
        assert!(
            (total_area - expected_area).abs() < 5.0,
            "Total area mismatch: got {total_area}, expected {expected_area}"
        );
    }

    #[test]
    fn test_treemap_anim_stagger_capped() {
        assert_eq!(TreemapAnimState::tile_stagger_delay(0), 0.0);
        assert!((TreemapAnimState::tile_stagger_delay(5) - 0.06).abs() < 1e-5);
        assert!((TreemapAnimState::tile_stagger_delay(40) - TILE_MAX_STAGGER_SECS).abs() < 1e-5);
    }
}
