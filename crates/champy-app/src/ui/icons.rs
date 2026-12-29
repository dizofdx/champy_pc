use egui::{pos2, vec2, Color32, Painter, Rect, Shape, Stroke, StrokeKind};

#[derive(Debug, Clone, Copy)]
pub enum Icon {
    Home,
    Globe,
    Route,
    Network,
    TrayGrid,
    Power,
    Plus,
    Refresh,
    Search,
    Unmerge,
    ChevronRight,
    Clock,
    Trash,
    Star(bool),
    Bolt,
    Sort,
    Image,
    Close,
    Ban,
    Phone,
    Edit,
    Check,
    Stats,
    Settings,
    Info,
    Copy,
    EyeOff,
    Blur,
    Sun,
    Moon,
    Swap,
    Wifi,
    Download,
    Loss,
    ListCompact,
    Speed,
    AutoSelect,
    Eye,
    Palette,
    WinMin,
    WinMax,
    WinRestore,
    CompactPanel,
    DownloadFile,
    UploadFile,
    QrCode,
}

/// Paints crisp minimalist rounded vector icons directly via `egui::Painter`
/// (zero missing glyphs across Windows font setups).
pub fn paint(p: &Painter, rect: Rect, icon: Icon, color: Color32) {
    let c = rect.center();
    let s = rect.width().min(rect.height()) * 0.5;
    let sw = (s * 0.21).clamp(1.4, 2.3);
    let st = Stroke::new(sw, color);

    paint_with_offset(p, c, s, sw, st, icon, color, 0.0);
}

/// Paints an icon rotated around its center by `angle_rad` (for spinning refresh
/// and smoothly rotating chevrons on collapsible drawers).
pub fn paint_rotated(p: &Painter, rect: Rect, icon: Icon, color: Color32, angle_rad: f32) {
    let c = rect.center();
    let s = rect.width().min(rect.height()) * 0.5;
    let sw = (s * 0.21).clamp(1.4, 2.3);
    let st = Stroke::new(sw, color);
    paint_with_offset(p, c, s, sw, st, icon, color, angle_rad);
}

fn rot_pt(pt: egui::Pos2, c: egui::Pos2, angle: f32) -> egui::Pos2 {
    if angle.abs() < 0.001 {
        return pt;
    }
    let dx = pt.x - c.x;
    let dy = pt.y - c.y;
    let (sn, cs) = angle.sin_cos();
    pos2(c.x + dx * cs - dy * sn, c.y + dx * sn + dy * cs)
}

#[allow(clippy::too_many_arguments)]
fn paint_with_offset(
    p: &Painter,
    c: egui::Pos2,
    s: f32,
    sw: f32,
    st: Stroke,
    icon: Icon,
    color: Color32,
    angle: f32,
) {
    match icon {
        Icon::Refresh if angle.abs() >= 0.001 => {
            let r = s * 0.62;
            let mut arc = Vec::with_capacity(20);
            let start = -35.0_f32.to_radians() + angle;
            let end = 260.0_f32.to_radians() + angle;
            for i in 0..=18 {
                let a = start + (end - start) * (i as f32 / 18.0);
                arc.push(pos2(c.x + r * a.cos(), c.y + r * a.sin()));
            }
            p.add(Shape::line(arc, st));
            let tip = pos2(c.x + r * start.cos(), c.y + r * start.sin());
            p.line_segment([tip, rot_pt(tip + vec2(-s * 0.34, -s * 0.02), tip, angle)], st);
            p.line_segment([tip, rot_pt(tip + vec2(s * 0.04, -s * 0.34), tip, angle)], st);
            return;
        }
        Icon::ChevronRight if angle.abs() >= 0.001 => {
            let pts = vec![
                rot_pt(pos2(c.x - s * 0.24, c.y - s * 0.50), c, angle),
                rot_pt(pos2(c.x + s * 0.28, c.y), c, angle),
                rot_pt(pos2(c.x - s * 0.24, c.y + s * 0.50), c, angle),
            ];
            p.add(Shape::line(pts, st));
            return;
        }
        _ => {}
    }

    match icon {
        Icon::Home => {
            let roof = vec![
                pos2(c.x - s * 0.78, c.y - s * 0.02),
                pos2(c.x, c.y - s * 0.76),
                pos2(c.x + s * 0.78, c.y - s * 0.02),
            ];
            p.add(Shape::line(roof, st));
            let body = Rect::from_min_max(
                pos2(c.x - s * 0.54, c.y - s * 0.14),
                pos2(c.x + s * 0.54, c.y + s * 0.74),
            );
            p.rect_stroke(body, 2.0, st, StrokeKind::Middle);
            p.line_segment(
                [pos2(c.x, c.y + s * 0.24), pos2(c.x, c.y + s * 0.72)],
                st,
            );
        }
        Icon::Globe => {
            let r = s * 0.72;
            p.circle_stroke(c, r, st);
            p.line_segment([pos2(c.x - r, c.y), pos2(c.x + r, c.y)], Stroke::new(sw * 0.85, color));
            p.line_segment([pos2(c.x, c.y - r), pos2(c.x, c.y + r)], Stroke::new(sw * 0.85, color));
            // Simplified meridian ellipse via polyline
            let mut pts_l = Vec::with_capacity(13);
            let mut pts_r = Vec::with_capacity(13);
            for i in 0..=12 {
                let t = -std::f32::consts::FRAC_PI_2 + std::f32::consts::PI * (i as f32 / 12.0);
                let dy = r * t.sin();
                let dx = r * 0.42 * t.cos();
                pts_l.push(pos2(c.x - dx, c.y + dy));
                pts_r.push(pos2(c.x + dx, c.y + dy));
            }
            p.add(Shape::line(pts_l, Stroke::new(sw * 0.8, color)));
            p.add(Shape::line(pts_r, Stroke::new(sw * 0.8, color)));
        }
        Icon::Route => {
            p.circle_stroke(pos2(c.x - s * 0.52, c.y + s * 0.46), s * 0.22, st);
            p.circle_stroke(pos2(c.x + s * 0.52, c.y - s * 0.46), s * 0.22, st);
            let pts = vec![
                pos2(c.x - s * 0.30, c.y + s * 0.46),
                pos2(c.x + s * 0.14, c.y + s * 0.46),
                pos2(c.x - s * 0.14, c.y - s * 0.46),
                pos2(c.x + s * 0.30, c.y - s * 0.46),
            ];
            p.add(Shape::line(pts, st));
        }
        Icon::Network => {
            // Two-bar sliders/network switch icon
            for (dy, kx) in [(-s * 0.36, -s * 0.18), (s * 0.36, s * 0.20)] {
                p.line_segment(
                    [pos2(c.x - s * 0.72, c.y + dy), pos2(c.x + s * 0.72, c.y + dy)],
                    st,
                );
                p.circle_filled(pos2(c.x + kx, c.y + dy), s * 0.25, color);
            }
        }
        Icon::TrayGrid => {
            let r1 = Rect::from_min_max(pos2(c.x - s * 0.68, c.y - s * 0.68), pos2(c.x - s * 0.12, c.y + s * 0.04));
            let r2 = Rect::from_min_max(pos2(c.x + s * 0.12, c.y - s * 0.68), pos2(c.x + s * 0.68, c.y - s * 0.16));
            let r3 = Rect::from_min_max(pos2(c.x + s * 0.12, c.y + s * 0.08), pos2(c.x + s * 0.68, c.y + s * 0.68));
            let r4 = Rect::from_min_max(pos2(c.x - s * 0.68, c.y + s * 0.26), pos2(c.x - s * 0.12, c.y + s * 0.68));
            for r in [r1, r2, r3, r4] {
                p.rect_stroke(r, 2.0, Stroke::new(sw * 0.9, color), StrokeKind::Middle);
            }
        }
        Icon::Power => {
            let r = s * 0.68;
            let mut arc = Vec::with_capacity(20);
            let start = -50.0_f32.to_radians();
            let end = 230.0_f32.to_radians();
            for i in 0..=18 {
                let a = start + (end - start) * (i as f32 / 18.0);
                arc.push(pos2(c.x + r * a.cos(), c.y + r * a.sin()));
            }
            p.add(Shape::line(arc, st));
            p.line_segment([pos2(c.x, c.y - r * 1.08), pos2(c.x, c.y - r * 0.12)], st);
        }
        Icon::Plus => {
            p.line_segment([pos2(c.x - s * 0.62, c.y), pos2(c.x + s * 0.62, c.y)], st);
            p.line_segment([pos2(c.x, c.y - s * 0.62), pos2(c.x, c.y + s * 0.62)], st);
        }
        Icon::Refresh => {
            let r = s * 0.62;
            let mut arc = Vec::with_capacity(20);
            let start = -35.0_f32.to_radians();
            let end = 260.0_f32.to_radians();
            for i in 0..=18 {
                let a = start + (end - start) * (i as f32 / 18.0);
                arc.push(pos2(c.x + r * a.cos(), c.y + r * a.sin()));
            }
            p.add(Shape::line(arc, st));
            let tip = pos2(c.x + r * start.cos(), c.y + r * start.sin());
            p.line_segment([tip, tip + vec2(-s * 0.34, -s * 0.02)], st);
            p.line_segment([tip, tip + vec2(s * 0.04, -s * 0.34)], st);
        }
        Icon::Search => {
            let cc = c - vec2(s * 0.14, s * 0.14);
            let r = s * 0.48;
            p.circle_stroke(cc, r, st);
            p.line_segment(
                [cc + vec2(r * 0.72, r * 0.72), pos2(c.x + s * 0.68, c.y + s * 0.68)],
                st,
            );
        }
        Icon::Unmerge => {
            // Flat-list split icon matching champy ic_unmerge
            for dy in [-s * 0.44, 0.0, s * 0.44] {
                p.line_segment([pos2(c.x - s * 0.65, c.y + dy), pos2(c.x + s * 0.65, c.y + dy)], st);
            }
        }
        Icon::ChevronRight => {
            p.add(Shape::line(
                vec![
                    pos2(c.x - s * 0.24, c.y - s * 0.50),
                    pos2(c.x + s * 0.28, c.y),
                    pos2(c.x - s * 0.24, c.y + s * 0.50),
                ],
                st,
            ));
        }
        Icon::Clock => {
            let r = s * 0.68;
            p.circle_stroke(c, r, st);
            p.line_segment([c, pos2(c.x, c.y - r * 0.52)], Stroke::new(sw * 0.9, color));
            p.line_segment([c, pos2(c.x + r * 0.38, c.y + r * 0.14)], Stroke::new(sw * 0.9, color));
        }
        Icon::Trash => {
            p.line_segment([pos2(c.x - s * 0.60, c.y - s * 0.36), pos2(c.x + s * 0.60, c.y - s * 0.36)], st);
            p.line_segment([pos2(c.x - s * 0.24, c.y - s * 0.62), pos2(c.x + s * 0.24, c.y - s * 0.62)], st);
            let body = Rect::from_min_max(pos2(c.x - s * 0.44, c.y - s * 0.22), pos2(c.x + s * 0.44, c.y + s * 0.66));
            p.rect_stroke(body, 2.0, st, StrokeKind::Middle);
        }
        Icon::Star(filled) => {
            let mut pts = Vec::with_capacity(10);
            for i in 0..10 {
                let r = if i % 2 == 0 { s * 0.72 } else { s * 0.32 };
                let a = -std::f32::consts::FRAC_PI_2 + i as f32 * std::f32::consts::PI / 5.0;
                pts.push(pos2(c.x + r * a.cos(), c.y + r * a.sin()));
            }
            if filled {
                p.add(Shape::convex_polygon(pts, color, Stroke::NONE));
            } else {
                pts.push(pts[0]);
                p.add(Shape::line(pts, Stroke::new(sw * 0.85, color)));
            }
        }
        Icon::Bolt => {
            let pts = vec![
                pos2(c.x + s * 0.16, c.y - s * 0.76),
                pos2(c.x - s * 0.46, c.y + s * 0.06),
                pos2(c.x + s * 0.04, c.y + s * 0.06),
                pos2(c.x - s * 0.16, c.y + s * 0.76),
                pos2(c.x + s * 0.46, c.y - s * 0.06),
                pos2(c.x - s * 0.04, c.y - s * 0.06),
                pos2(c.x + s * 0.16, c.y - s * 0.76),
            ];
            p.add(Shape::line(pts, st));
        }
        Icon::Sort => {
            p.line_segment([pos2(c.x - s * 0.65, c.y - s * 0.42), pos2(c.x + s * 0.65, c.y - s * 0.42)], st);
            p.line_segment([pos2(c.x - s * 0.42, c.y), pos2(c.x + s * 0.42, c.y)], st);
            p.line_segment([pos2(c.x - s * 0.18, c.y + s * 0.42), pos2(c.x + s * 0.18, c.y + s * 0.42)], st);
        }
        Icon::Image => {
            let frame = Rect::from_min_max(pos2(c.x - s * 0.68, c.y - s * 0.56), pos2(c.x + s * 0.68, c.y + s * 0.56));
            p.rect_stroke(frame, 2.5, st, StrokeKind::Middle);
            p.circle_filled(pos2(c.x - s * 0.28, c.y - s * 0.20), s * 0.14, color);
            let mt = vec![
                pos2(c.x - s * 0.58, c.y + s * 0.44),
                pos2(c.x - s * 0.08, c.y - s * 0.06),
                pos2(c.x + s * 0.22, c.y + s * 0.24),
                pos2(c.x + s * 0.42, c.y + s * 0.04),
                pos2(c.x + s * 0.60, c.y + s * 0.44),
            ];
            p.add(Shape::line(mt, Stroke::new(sw * 0.85, color)));
        }
        Icon::Close => {
            p.line_segment([pos2(c.x - s * 0.48, c.y - s * 0.48), pos2(c.x + s * 0.48, c.y + s * 0.48)], st);
            p.line_segment([pos2(c.x + s * 0.48, c.y - s * 0.48), pos2(c.x - s * 0.48, c.y + s * 0.48)], st);
        }
        Icon::Ban => {
            let r = s * 0.68;
            p.circle_stroke(c, r, st);
            let d = r * 0.707;
            p.line_segment([pos2(c.x - d, c.y - d), pos2(c.x + d, c.y + d)], st);
        }
        Icon::Phone => {
            let body = Rect::from_min_max(
                pos2(c.x - s * 0.46, c.y - s * 0.72),
                pos2(c.x + s * 0.46, c.y + s * 0.72),
            );
            p.rect_stroke(body, 2.5, st, StrokeKind::Middle);
            p.line_segment(
                [pos2(c.x - s * 0.16, c.y + s * 0.48), pos2(c.x + s * 0.16, c.y + s * 0.48)],
                Stroke::new(sw * 0.9, color),
            );
        }
        Icon::Edit => {
            // Vertical pill-style pencil matching Chumpy's edit icons
            let body = Rect::from_min_max(
                pos2(c.x - s * 0.18, c.y - s * 0.56),
                pos2(c.x + s * 0.18, c.y + s * 0.34),
            );
            p.rect_stroke(body, 1.0, st, StrokeKind::Middle);
            let tip = vec![
                pos2(c.x - s * 0.18, c.y + s * 0.34),
                pos2(c.x, c.y + s * 0.68),
                pos2(c.x + s * 0.18, c.y + s * 0.34),
            ];
            p.add(Shape::line(tip, st));
        }
        Icon::Check => {
            p.add(Shape::line(
                vec![
                    pos2(c.x - s * 0.56, c.y + s * 0.04),
                    pos2(c.x - s * 0.14, c.y + s * 0.46),
                    pos2(c.x + s * 0.60, c.y - s * 0.42),
                ],
                st,
            ));
        }
        Icon::Stats => {
            let bw = s * 0.30;
            p.rect_filled(Rect::from_min_max(pos2(c.x - s * 0.62, c.y - s * 0.08), pos2(c.x - s * 0.62 + bw, c.y + s * 0.68)), 2.0, color);
            p.rect_filled(Rect::from_min_max(pos2(c.x - bw * 0.5, c.y - s * 0.68), pos2(c.x + bw * 0.5, c.y + s * 0.68)), 2.0, color);
            p.rect_filled(Rect::from_min_max(pos2(c.x + s * 0.62 - bw, c.y + s * 0.14), pos2(c.x + s * 0.62, c.y + s * 0.68)), 2.0, color);
        }
        Icon::Settings => {
            let r = s * 0.58;
            p.circle_stroke(c, r, st);
            p.circle_stroke(c, r * 0.40, Stroke::new(sw * 0.9, color));
            for i in 0..6 {
                let a = i as f32 * std::f32::consts::PI / 3.0;
                p.line_segment(
                    [pos2(c.x + r * 0.95 * a.cos(), c.y + r * 0.95 * a.sin()), pos2(c.x + s * 0.80 * a.cos(), c.y + s * 0.80 * a.sin())],
                    Stroke::new(sw * 1.15, color),
                );
            }
        }
        Icon::Info => {
            p.circle_stroke(c, s * 0.72, st);
            p.circle_filled(pos2(c.x, c.y - s * 0.34), sw * 0.65, color);
            p.line_segment([pos2(c.x, c.y - s * 0.04), pos2(c.x, c.y + s * 0.44)], st);
        }
        Icon::Copy => {
            let back = Rect::from_min_max(pos2(c.x - s * 0.56, c.y - s * 0.64), pos2(c.x + s * 0.24, c.y + s * 0.24));
            let front = Rect::from_min_max(pos2(c.x - s * 0.22, c.y - s * 0.24), pos2(c.x + s * 0.58, c.y + s * 0.64));
            p.rect_stroke(back, 2.0, Stroke::new(sw * 0.85, color), StrokeKind::Middle);
            p.rect_stroke(front, 2.0, st, StrokeKind::Middle);
        }
        Icon::EyeOff => {
            p.circle_stroke(c, s * 0.30, st);
            p.line_segment([pos2(c.x - s * 0.64, c.y - s * 0.58), pos2(c.x + s * 0.64, c.y + s * 0.58)], st);
        }
        Icon::Blur => {
            for gx in -1..=1 {
                for gy in -1..=1 {
                    let r = if gx == 0 && gy == 0 { s * 0.17 } else { s * 0.11 };
                    p.circle_filled(pos2(c.x + gx as f32 * s * 0.40, c.y + gy as f32 * s * 0.40), r, color);
                }
            }
        }
        Icon::Sun => {
            p.circle_stroke(c, s * 0.34, st);
            for i in 0..8 {
                let a = i as f32 * std::f32::consts::FRAC_PI_4;
                p.line_segment(
                    [pos2(c.x + s * 0.54 * a.cos(), c.y + s * 0.54 * a.sin()), pos2(c.x + s * 0.76 * a.cos(), c.y + s * 0.76 * a.sin())],
                    Stroke::new(sw * 0.9, color),
                );
            }
        }
        Icon::Moon => {
            let mut pts = Vec::with_capacity(20);
            for i in 0..=16 {
                let a = (-55.0 + 250.0 * (i as f32 / 16.0)).to_radians();
                pts.push(pos2(c.x + s * 0.64 * a.cos(), c.y + s * 0.64 * a.sin()));
            }
            p.add(Shape::line(pts, st));
        }
        Icon::Swap => {
            p.line_segment([pos2(c.x - s * 0.58, c.y - s * 0.24), pos2(c.x + s * 0.58, c.y - s * 0.24)], st);
            p.line_segment([pos2(c.x + s * 0.28, c.y - s * 0.50), pos2(c.x + s * 0.58, c.y - s * 0.24)], st);
            p.line_segment([pos2(c.x - s * 0.58, c.y + s * 0.24), pos2(c.x + s * 0.58, c.y + s * 0.24)], st);
            p.line_segment([pos2(c.x - s * 0.28, c.y + s * 0.50), pos2(c.x - s * 0.58, c.y + s * 0.24)], st);
        }
        Icon::Wifi => {
            p.circle_filled(pos2(c.x, c.y + s * 0.50), s * 0.14, color);
            for r in [s * 0.44, s * 0.74] {
                let mut arc = Vec::with_capacity(14);
                for i in 0..=12 {
                    let a = (-135.0 + 90.0 * (i as f32 / 12.0)).to_radians();
                    arc.push(pos2(c.x + r * a.cos(), c.y + s * 0.48 + r * a.sin()));
                }
                p.add(Shape::line(arc, st));
            }
        }
        Icon::Download => {
            p.line_segment([pos2(c.x, c.y - s * 0.66), pos2(c.x, c.y + s * 0.26)], st);
            p.add(Shape::line(vec![pos2(c.x - s * 0.36, c.y - s * 0.06), pos2(c.x, c.y + s * 0.30), pos2(c.x + s * 0.36, c.y - s * 0.06)], st));
            p.line_segment([pos2(c.x - s * 0.58, c.y + s * 0.62), pos2(c.x + s * 0.58, c.y + s * 0.62)], st);
        }
        Icon::Loss => {
            let doc = Rect::from_min_max(pos2(c.x - s * 0.46, c.y - s * 0.66), pos2(c.x + s * 0.46, c.y + s * 0.66));
            p.rect_stroke(doc, 2.0, st, StrokeKind::Middle);
            p.line_segment([pos2(c.x - s * 0.22, c.y - s * 0.20), pos2(c.x + s * 0.22, c.y + s * 0.24)], Stroke::new(sw * 0.9, color));
            p.line_segment([pos2(c.x + s * 0.22, c.y - s * 0.20), pos2(c.x - s * 0.22, c.y + s * 0.24)], Stroke::new(sw * 0.9, color));
        }
        Icon::ListCompact => {
            for dy in [-s * 0.36, s * 0.36] {
                let r = Rect::from_min_max(pos2(c.x - s * 0.64, c.y + dy - s * 0.18), pos2(c.x + s * 0.64, c.y + dy + s * 0.18));
                p.rect_stroke(r, 2.0, Stroke::new(sw * 0.85, color), StrokeKind::Middle);
            }
        }
        Icon::Speed => {
            let mut arc = Vec::with_capacity(16);
            for i in 0..=14 {
                let a = (-200.0 + 220.0 * (i as f32 / 14.0)).to_radians();
                arc.push(pos2(c.x + s * 0.64 * a.cos(), c.y + s * 0.12 + s * 0.64 * a.sin()));
            }
            p.add(Shape::line(arc, st));
            p.line_segment([pos2(c.x, c.y + s * 0.16), pos2(c.x + s * 0.38, c.y - s * 0.30)], st);
        }
        Icon::AutoSelect => {
            // Crisp four-point spark/auto icon for Balancer profiles (replaces raw "AQ")
            let mut pts = Vec::with_capacity(8);
            for i in 0..8 {
                let r = if i % 2 == 0 { s * 0.72 } else { s * 0.24 };
                let a = -std::f32::consts::FRAC_PI_2 + i as f32 * std::f32::consts::FRAC_PI_4;
                pts.push(pos2(c.x + r * a.cos(), c.y + r * a.sin()));
            }
            p.add(Shape::convex_polygon(pts, color, Stroke::NONE));
        }
        Icon::Eye => {
            let mut top = Vec::with_capacity(12);
            let mut bot = Vec::with_capacity(12);
            for i in 0..=10 {
                let t = -1.0 + 2.0 * (i as f32 / 10.0);
                let x = c.x + t * s * 0.74;
                let dy = (1.0 - t * t) * s * 0.44;
                top.push(pos2(x, c.y - dy));
                bot.push(pos2(x, c.y + dy));
            }
            p.add(Shape::line(top, st));
            p.add(Shape::line(bot, st));
            p.circle_filled(c, s * 0.22, color);
        }
        Icon::Palette => {
            p.circle_stroke(c, s * 0.68, st);
            for (dx, dy) in [(-0.28, -0.22), (0.20, -0.26), (0.30, 0.16), (-0.18, 0.28)] {
                p.circle_filled(pos2(c.x + dx * s, c.y + dy * s), s * 0.14, color);
            }
        }
        Icon::WinMin => {
            p.line_segment([pos2(c.x - s * 0.56, c.y), pos2(c.x + s * 0.56, c.y)], Stroke::new(1.3, color));
        }
        Icon::WinMax => {
            let r = Rect::from_center_size(c, vec2(s * 1.05, s * 1.05));
            p.rect_stroke(r, 1.5, Stroke::new(1.25, color), StrokeKind::Middle);
        }
        Icon::WinRestore => {
            let back = Rect::from_center_size(c + vec2(s * 0.14, -s * 0.14), vec2(s * 0.85, s * 0.85));
            let front = Rect::from_center_size(c + vec2(-s * 0.14, s * 0.14), vec2(s * 0.85, s * 0.85));
            p.rect_stroke(back, 1.2, Stroke::new(1.15, color), StrokeKind::Middle);
            p.rect_stroke(front, 1.2, Stroke::new(1.25, color), StrokeKind::Middle);
        }
        Icon::CompactPanel => {
            // Balanced mini-window frame matching WinMax height (no tall oval/"0" lookalike)
            let frame = Rect::from_center_size(c, vec2(s * 1.15, s * 1.05));
            p.rect_stroke(frame, 1.5, Stroke::new(1.25, color), StrokeKind::Middle);
            let split_x = frame.right() - frame.width() * 0.36;
            p.line_segment(
                [pos2(split_x, frame.top() + 0.5), pos2(split_x, frame.bottom() - 0.5)],
                Stroke::new(1.15, color),
            );
            p.rect_filled(
                Rect::from_min_max(pos2(split_x + 0.6, frame.top() + 0.6), frame.right_bottom() - vec2(0.6, 0.6)),
                egui::CornerRadius { nw: 0, ne: 1, sw: 0, se: 1 },
                color.linear_multiply(0.35),
            );
        }
        Icon::DownloadFile => {
            p.line_segment([pos2(c.x, c.y - s * 0.62), pos2(c.x, c.y + s * 0.22)], st);
            p.add(Shape::line(vec![pos2(c.x - s * 0.34, c.y - s * 0.08), pos2(c.x, c.y + s * 0.26), pos2(c.x + s * 0.34, c.y - s * 0.08)], st));
            p.line_segment([pos2(c.x - s * 0.58, c.y + s * 0.58), pos2(c.x + s * 0.58, c.y + s * 0.58)], st);
        }
        Icon::UploadFile => {
            p.line_segment([pos2(c.x, c.y + s * 0.28), pos2(c.x, c.y - s * 0.58)], st);
            p.add(Shape::line(vec![pos2(c.x - s * 0.34, c.y - s * 0.24), pos2(c.x, c.y - s * 0.58), pos2(c.x + s * 0.34, c.y - s * 0.24)], st));
            p.line_segment([pos2(c.x - s * 0.58, c.y + s * 0.58), pos2(c.x + s * 0.58, c.y + s * 0.58)], st);
        }
        Icon::QrCode => {
            let swq = Stroke::new((s * 0.17).clamp(1.1, 1.8), color);
            for (dx, dy) in [(-0.38, -0.38), (0.38, -0.38), (-0.38, 0.38)] {
                let r = Rect::from_center_size(pos2(c.x + dx * s, c.y + dy * s), vec2(s * 0.48, s * 0.48));
                p.rect_stroke(r, 1.0, swq, StrokeKind::Middle);
            }
            p.rect_filled(Rect::from_center_size(pos2(c.x + s * 0.22, c.y + s * 0.22), vec2(s * 0.22, s * 0.22)), 0.5, color);
            p.rect_filled(Rect::from_center_size(pos2(c.x + s * 0.52, c.y + s * 0.52), vec2(s * 0.22, s * 0.22)), 0.5, color);
            p.rect_filled(Rect::from_center_size(pos2(c.x + s * 0.52, c.y + s * 0.22), vec2(s * 0.18, s * 0.18)), 0.5, color);
        }
    }
}
