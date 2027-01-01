use eframe::egui::{self, pos2, vec2, Color32, CornerRadius, Painter, Rect, Stroke, StrokeKind};

#[allow(dead_code)]
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum IconKind {
    BrandLogo,
    Dashboard,
    Cleaner,
    Analyzer,
    Maintenance,
    History,
    Shield,
    ShieldCheck,
    Refresh,
    CheckCircle,
    Info,
    Warning,
    Error,
    Close,
    Sparkles,
    FolderOpen,
    Trash,
    Lock,
    Play,
    FastCopy,
    Duplicates,
    Thermometer,
}

/// Menggambar ikon vektor tajam langsung via `egui::Painter` (bebas missing glyph di segala DPI).
pub fn paint_icon(painter: &Painter, rect: Rect, kind: IconKind, color: Color32) {
    let c = rect.center();
    let s = rect.width().min(rect.height());
    let stroke = Stroke::new((s * 0.095).clamp(1.3, 2.2), color);

    match kind {
        IconKind::BrandLogo => {
            // Ikon disk + aksen kecepatan
            let r = s * 0.42;
            painter.circle_stroke(c, r, Stroke::new(2.0_f32, color));
            painter.circle_filled(c, r * 0.24, color);
            // Garis potong diagonal kecil untuk memberi kesan presisi
            let p1 = c + vec2(r * 0.28, -r * 0.28);
            let p2 = c + vec2(r * 0.72, -r * 0.72);
            painter.line_segment([p1, p2], Stroke::new(2.0_f32, color));
        }
        IconKind::Dashboard => {
            // 4 kotak grid modern (2x2)
            let gap = s * 0.10;
            let cell = (s * 0.76 - gap) * 0.5;
            let left = c.x - cell - gap * 0.5;
            let top = c.y - cell - gap * 0.5;
            let cr = CornerRadius::same(2);
            let rects = [
                Rect::from_min_size(pos2(left, top), vec2(cell, cell)),
                Rect::from_min_size(pos2(left + cell + gap, top), vec2(cell, cell)),
                Rect::from_min_size(pos2(left, top + cell + gap), vec2(cell, cell)),
                Rect::from_min_size(pos2(left + cell + gap, top + cell + gap), vec2(cell, cell)),
            ];
            for r in rects {
                painter.rect_stroke(r, cr, stroke, StrokeKind::Middle);
            }
        }
        IconKind::Cleaner => {
            // Sparkle / sapu bersih (bintang 4 sudut + titik kilau)
            let r = s * 0.36;
            let mid = s * 0.11;
            let cx = c.x - s * 0.04;
            let cy = c.y + s * 0.04;
            let pts = vec![
                pos2(cx, cy - r),
                pos2(cx + mid, cy - mid),
                pos2(cx + r, cy),
                pos2(cx + mid, cy + mid),
                pos2(cx, cy + r),
                pos2(cx - mid, cy + mid),
                pos2(cx - r, cy),
                pos2(cx - mid, cy - mid),
                pos2(cx, cy - r),
            ];
            painter.add(egui::Shape::line(pts, stroke));
            // Kilau kecil di kanan atas
            let sc = pos2(c.x + s * 0.28, c.y - s * 0.28);
            let sr = s * 0.11;
            painter.line_segment([pos2(sc.x - sr, sc.y), pos2(sc.x + sr, sc.y)], stroke);
            painter.line_segment([pos2(sc.x, sc.y - sr), pos2(sc.x, sc.y + sr)], stroke);
        }
        IconKind::Analyzer => {
            // Treemap / blok proporsional
            let outer = Rect::from_center_size(c, vec2(s * 0.78, s * 0.74));
            painter.rect_stroke(outer, CornerRadius::same(2), stroke, StrokeKind::Middle);
            let split_x = outer.left() + outer.width() * 0.52;
            painter.line_segment(
                [pos2(split_x, outer.top()), pos2(split_x, outer.bottom())],
                stroke,
            );
            let split_y = outer.top() + outer.height() * 0.52;
            painter.line_segment(
                [pos2(split_x, split_y), pos2(outer.right(), split_y)],
                stroke,
            );
        }
        IconKind::Maintenance => {
            // Roda gigi / slider perawatan (3 garis horizontal + knob)
            let w = s * 0.76;
            let left = c.x - w * 0.5;
            let right = c.x + w * 0.5;
            let ys = [c.y - s * 0.24, c.y, c.y + s * 0.24];
            let knobs = [left + w * 0.28, left + w * 0.72, left + w * 0.42];
            for (y, kx) in ys.into_iter().zip(knobs) {
                painter.line_segment([pos2(left, y), pos2(right, y)], stroke);
                painter.circle_filled(pos2(kx, y), s * 0.095, color);
            }
        }
        IconKind::History => {
            // Jam riwayat (lingkaran + jarum)
            let r = s * 0.37;
            painter.circle_stroke(c, r, stroke);
            painter.line_segment([c, pos2(c.x, c.y - r * 0.58)], stroke);
            painter.line_segment([c, pos2(c.x + r * 0.45, c.y + r * 0.22)], stroke);
        }
        IconKind::Shield | IconKind::ShieldCheck => {
            // Perisai keamanan
            let w = s * 0.34;
            let top = c.y - s * 0.38;
            let mid = c.y + s * 0.04;
            let bot = c.y + s * 0.40;
            let pts = vec![
                pos2(c.x, top),
                pos2(c.x + w, top + s * 0.13),
                pos2(c.x + w, mid),
                pos2(c.x, bot),
                pos2(c.x - w, mid),
                pos2(c.x - w, top + s * 0.13),
                pos2(c.x, top),
            ];
            painter.add(egui::Shape::line(pts, stroke));
            if kind == IconKind::ShieldCheck {
                painter.line_segment(
                    [
                        pos2(c.x - s * 0.13, c.y + s * 0.01),
                        pos2(c.x - s * 0.02, c.y + s * 0.12),
                    ],
                    stroke,
                );
                painter.line_segment(
                    [
                        pos2(c.x - s * 0.02, c.y + s * 0.12),
                        pos2(c.x + s * 0.16, c.y - s * 0.10),
                    ],
                    stroke,
                );
            }
        }
        IconKind::Refresh => {
            // Busur panah pindai ulang
            let r = s * 0.34;
            let steps = 16;
            let start = -0.35_f32;
            let end = std::f32::consts::TAU - 1.15;
            let mut pts = Vec::with_capacity(steps + 1);
            for i in 0..=steps {
                let t = start + (end - start) * (i as f32 / steps as f32);
                pts.push(pos2(c.x + r * t.cos(), c.y + r * t.sin()));
            }
            painter.add(egui::Shape::line(pts, stroke));
            let tip = pos2(c.x + r * start.cos(), c.y + r * start.sin());
            painter.line_segment([tip, tip + vec2(-s * 0.16, -s * 0.04)], stroke);
            painter.line_segment([tip, tip + vec2(-s * 0.02, -s * 0.18)], stroke);
        }
        IconKind::CheckCircle => {
            let r = s * 0.38;
            painter.circle_stroke(c, r, stroke);
            painter.line_segment(
                [
                    pos2(c.x - s * 0.16, c.y + s * 0.01),
                    pos2(c.x - s * 0.03, c.y + s * 0.14),
                ],
                stroke,
            );
            painter.line_segment(
                [
                    pos2(c.x - s * 0.03, c.y + s * 0.14),
                    pos2(c.x + s * 0.18, c.y - s * 0.12),
                ],
                stroke,
            );
        }
        IconKind::Info => {
            let r = s * 0.38;
            painter.circle_stroke(c, r, stroke);
            painter.circle_filled(pos2(c.x, c.y - s * 0.16), s * 0.06, color);
            painter.line_segment(
                [pos2(c.x, c.y - s * 0.03), pos2(c.x, c.y + s * 0.19)],
                stroke,
            );
        }
        IconKind::Warning => {
            let top = pos2(c.x, c.y - s * 0.36);
            let br = pos2(c.x + s * 0.38, c.y + s * 0.32);
            let bl = pos2(c.x - s * 0.38, c.y + s * 0.32);
            painter.add(egui::Shape::line(vec![top, br, bl, top], stroke));
            painter.line_segment(
                [pos2(c.x, c.y - s * 0.12), pos2(c.x, c.y + s * 0.10)],
                stroke,
            );
            painter.circle_filled(pos2(c.x, c.y + s * 0.21), s * 0.055, color);
        }
        IconKind::Error => {
            let r = s * 0.38;
            painter.circle_stroke(c, r, stroke);
            let d = s * 0.14;
            painter.line_segment([pos2(c.x - d, c.y - d), pos2(c.x + d, c.y + d)], stroke);
            painter.line_segment([pos2(c.x + d, c.y - d), pos2(c.x - d, c.y + d)], stroke);
        }
        IconKind::Close => {
            let d = s * 0.24;
            painter.line_segment([pos2(c.x - d, c.y - d), pos2(c.x + d, c.y + d)], stroke);
            painter.line_segment([pos2(c.x + d, c.y - d), pos2(c.x - d, c.y + d)], stroke);
        }
        IconKind::Sparkles => {
            let r = s * 0.32;
            painter.line_segment([pos2(c.x - r, c.y), pos2(c.x + r, c.y)], stroke);
            painter.line_segment([pos2(c.x, c.y - r), pos2(c.x, c.y + r)], stroke);
            let d = r * 0.55;
            painter.line_segment([pos2(c.x - d, c.y - d), pos2(c.x + d, c.y + d)], stroke);
            painter.line_segment([pos2(c.x + d, c.y - d), pos2(c.x - d, c.y + d)], stroke);
        }
        IconKind::FolderOpen => {
            let w = s * 0.78;
            let h = s * 0.60;
            let left = c.x - w * 0.5;
            let top = c.y - h * 0.5;
            let pts = vec![
                pos2(left, top + h),
                pos2(left, top),
                pos2(left + w * 0.38, top),
                pos2(left + w * 0.48, top + h * 0.22),
                pos2(left + w, top + h * 0.22),
                pos2(left + w, top + h),
                pos2(left, top + h),
            ];
            painter.add(egui::Shape::line(pts, stroke));
        }
        IconKind::Trash => {
            let w = s * 0.56;
            let top = c.y - s * 0.26;
            let bot = c.y + s * 0.36;
            // Tutup tong sampah
            painter.line_segment(
                [pos2(c.x - s * 0.36, top), pos2(c.x + s * 0.36, top)],
                stroke,
            );
            painter.line_segment(
                [
                    pos2(c.x - s * 0.14, top - s * 0.10),
                    pos2(c.x + s * 0.14, top - s * 0.10),
                ],
                stroke,
            );
            // Badan
            let body = Rect::from_min_max(pos2(c.x - w * 0.5, top), pos2(c.x + w * 0.5, bot));
            painter.rect_stroke(body, CornerRadius::same(2), stroke, StrokeKind::Middle);
            painter.line_segment(
                [pos2(c.x - s * 0.10, top + s * 0.12), pos2(c.x - s * 0.10, bot - s * 0.10)],
                stroke,
            );
            painter.line_segment(
                [pos2(c.x + s * 0.10, top + s * 0.12), pos2(c.x + s * 0.10, bot - s * 0.10)],
                stroke,
            );
        }
        IconKind::Lock => {
            let body = Rect::from_center_size(
                pos2(c.x, c.y + s * 0.12),
                vec2(s * 0.58, s * 0.44),
            );
            painter.rect_stroke(body, CornerRadius::same(2), stroke, StrokeKind::Middle);
            // Lengkungan gembok atas
            let r = s * 0.18;
            let arc_c = pos2(c.x, body.top());
            let mut pts = Vec::with_capacity(11);
            for i in 0..=10 {
                let a = std::f32::consts::PI + std::f32::consts::PI * (i as f32 / 10.0);
                pts.push(pos2(arc_c.x + r * a.cos(), arc_c.y + r * a.sin()));
            }
            painter.add(egui::Shape::line(pts, stroke));
        }
        IconKind::Play => {
            let pts = vec![
                pos2(c.x - s * 0.22, c.y - s * 0.30),
                pos2(c.x + s * 0.30, c.y),
                pos2(c.x - s * 0.22, c.y + s * 0.30),
                pos2(c.x - s * 0.22, c.y - s * 0.30),
            ];
            painter.add(egui::Shape::line(pts, stroke));
        }
        IconKind::FastCopy => {
            // Ikon salin cepat: dua berkas bertumpuk + panah arah kanan
            let back = Rect::from_min_max(
                pos2(c.x - s * 0.36, c.y - s * 0.34),
                pos2(c.x + s * 0.08, c.y + s * 0.14),
            );
            painter.rect_stroke(back, CornerRadius::same(2), stroke, StrokeKind::Middle);
            let front = Rect::from_min_max(
                pos2(c.x - s * 0.12, c.y - s * 0.10),
                pos2(c.x + s * 0.36, c.y + s * 0.36),
            );
            painter.rect_stroke(front, CornerRadius::same(2), stroke, StrokeKind::Middle);
            // Panah cepat kecil di dalam kartu depan
            let ay = front.center().y;
            painter.line_segment(
                [pos2(front.left() + s * 0.10, ay), pos2(front.right() - s * 0.10, ay)],
                stroke,
            );
            painter.add(egui::Shape::line(
                vec![
                    pos2(front.right() - s * 0.19, ay - s * 0.09),
                    pos2(front.right() - s * 0.09, ay),
                    pos2(front.right() - s * 0.19, ay + s * 0.09),
                ],
                stroke,
            ));
        }
        IconKind::Duplicates => {
            // Dua lembar dokumen identik bertumpuk + tanda sama dengan (=)
            let back = Rect::from_min_max(
                pos2(c.x - s * 0.36, c.y - s * 0.36),
                pos2(c.x + s * 0.10, c.y + s * 0.16),
            );
            painter.rect_stroke(back, CornerRadius::same(2), stroke, StrokeKind::Middle);
            let front = Rect::from_min_max(
                pos2(c.x - s * 0.10, c.y - s * 0.14),
                pos2(c.x + s * 0.36, c.y + s * 0.36),
            );
            painter.rect_stroke(front, CornerRadius::same(2), stroke, StrokeKind::Middle);
            let lx = front.left() + s * 0.11;
            let rx = front.right() - s * 0.11;
            painter.line_segment(
                [pos2(lx, front.center().y - s * 0.06), pos2(rx, front.center().y - s * 0.06)],
                stroke,
            );
            painter.line_segment(
                [pos2(lx, front.center().y + s * 0.06), pos2(rx, front.center().y + s * 0.06)],
                stroke,
            );
        }
        IconKind::Thermometer => {
            // Ikon termometer vektor: tabung tipis + pentol bawah + garis merkuri
            let stem_w = (s * 0.24).max(3.0);
            let stem = Rect::from_min_max(
                pos2(c.x - stem_w * 0.5, c.y - s * 0.40),
                pos2(c.x + stem_w * 0.5, c.y + s * 0.14),
            );
            painter.rect_stroke(stem, CornerRadius::same(3), stroke, StrokeKind::Middle);
            let bulb_center = pos2(c.x, c.y + s * 0.24);
            let bulb_r = (s * 0.19).max(2.6);
            painter.circle_filled(bulb_center, bulb_r, color);
            painter.line_segment(
                [pos2(c.x, c.y - s * 0.12), bulb_center],
                Stroke::new((s * 0.13).max(1.5), color),
            );
        }
    }
}
