use egui::{pos2, Align2, Color32, CornerRadius, FontId, Rect, Shape, Stroke, Ui};

/// Signature M3 Expressive scalloped "cookie" badge (`ScallopedFlagBadge`)
/// surrounding the active server's flag on the Servers list & Home hero card.
pub fn draw_scalloped_flag_badge(
    ui: &mut Ui,
    code: Option<&str>,
    active: bool,
    outer_size: f32,
    active_bg: Color32,
    inactive_bg: Color32,
    fallback_fg: Color32,
) {
    let (rect, _) = ui.allocate_exact_size(egui::Vec2::splat(outer_size), egui::Sense::hover());
    let painter = ui.painter();
    let center = rect.center();
    let base_r = outer_size * 0.44;

    if active {
        // 12-lobe smooth wavy scalloped cookie polygon matching ScallopedFlagBadge SVG
        let steps = 72usize;
        let mut pts = Vec::with_capacity(steps);
        for i in 0..steps {
            let theta = (i as f32 / steps as f32) * std::f32::consts::TAU;
            let r = base_r * (1.0 + 0.095 * (12.0 * theta).cos());
            pts.push(pos2(center.x + r * theta.cos(), center.y + r * theta.sin()));
        }
        painter.add(Shape::convex_polygon(pts, active_bg, Stroke::NONE));
    } else {
        painter.circle_filled(center, base_r * 0.96, inactive_bg);
    }

    let flag_w = outer_size * 0.56;
    let flag_h = outer_size * 0.40;
    let flag_rect = Rect::from_center_size(center, egui::vec2(flag_w, flag_h));
    draw_flag_in_rect(painter, flag_rect, code, Color32::from_black_alpha(0), fallback_fg);
}

pub fn draw_flag_in_rect(
    painter: &egui::Painter,
    rect: Rect,
    code: Option<&str>,
    fallback_bg: Color32,
    fallback_fg: Color32,
) {
    let r = CornerRadius::same((rect.height() * 0.28).round().clamp(3.0, 10.0) as u8);

    match code.map(|c| c.to_ascii_uppercase()).as_deref() {
        Some("DE") => h3(painter, rect, r, Color32::from_rgb(28, 28, 28), Color32::from_rgb(218, 41, 28), Color32::from_rgb(255, 205, 0)),
        Some("NL") => h3(painter, rect, r, Color32::from_rgb(174, 28, 40), Color32::WHITE, Color32::from_rgb(33, 70, 139)),
        Some("RU") => h3(painter, rect, r, Color32::WHITE, Color32::from_rgb(0, 57, 166), Color32::from_rgb(213, 43, 30)),
        Some("AT") => h3(painter, rect, r, Color32::from_rgb(237, 41, 57), Color32::WHITE, Color32::from_rgb(237, 41, 57)),
        Some("EE") => h3(painter, rect, r, Color32::from_rgb(0, 114, 206), Color32::from_rgb(20, 20, 20), Color32::WHITE),
        Some("LT") => h3(painter, rect, r, Color32::from_rgb(253, 185, 19), Color32::from_rgb(0, 106, 68), Color32::from_rgb(193, 39, 45)),
        Some("LV") => h3(painter, rect, r, Color32::from_rgb(158, 48, 57), Color32::WHITE, Color32::from_rgb(158, 48, 57)),
        Some("FR") => v3(painter, rect, r, Color32::from_rgb(0, 85, 164), Color32::WHITE, Color32::from_rgb(239, 65, 53)),
        Some("IT") => v3(painter, rect, r, Color32::from_rgb(0, 146, 70), Color32::WHITE, Color32::from_rgb(206, 43, 55)),
        Some("PL") => h2(painter, rect, r, Color32::WHITE, Color32::from_rgb(220, 20, 60)),
        Some("UA") => h2(painter, rect, r, Color32::from_rgb(0, 87, 183), Color32::from_rgb(255, 215, 0)),
        Some("FI") => cross(painter, rect, r, Color32::WHITE, Color32::from_rgb(0, 53, 128)),
        Some("SE") => cross(painter, rect, r, Color32::from_rgb(0, 106, 167), Color32::from_rgb(254, 204, 0)),
        Some("JP") => {
            painter.rect_filled(rect, r, Color32::WHITE);
            painter.circle_filled(rect.center(), rect.height() * 0.27, Color32::from_rgb(188, 0, 45));
        }
        Some("CH") => {
            painter.rect_filled(rect, r, Color32::from_rgb(218, 41, 28));
            let t = rect.height() * 0.16;
            let l = rect.height() * 0.56;
            painter.rect_filled(Rect::from_center_size(rect.center(), egui::vec2(l, t)), 1.0, Color32::WHITE);
            painter.rect_filled(Rect::from_center_size(rect.center(), egui::vec2(t, l)), 1.0, Color32::WHITE);
        }
        Some("TR") => {
            painter.rect_filled(rect, r, Color32::from_rgb(227, 10, 23));
            painter.circle_filled(rect.center(), rect.height() * 0.23, Color32::WHITE);
            painter.circle_filled(
                rect.center() + egui::vec2(rect.height() * 0.08, 0.0),
                rect.height() * 0.18,
                Color32::from_rgb(227, 10, 23),
            );
        }
        Some("US") => {
            painter.rect_filled(rect, r, Color32::from_rgb(178, 34, 52));
            let sh = rect.height() / 5.0;
            for i in [1, 3] {
                painter.rect_filled(
                    Rect::from_min_max(
                        pos2(rect.left(), rect.top() + i as f32 * sh),
                        pos2(rect.right(), rect.top() + (i + 1) as f32 * sh),
                    ),
                    0.0,
                    Color32::WHITE,
                );
            }
            painter.rect_filled(
                Rect::from_min_max(rect.min, pos2(rect.left() + rect.width() * 0.45, rect.top() + rect.height() * 0.55)),
                CornerRadius { nw: r.nw, ne: 0, sw: 0, se: 0 },
                Color32::from_rgb(60, 59, 110),
            );
        }
        Some("GB") => {
            painter.rect_filled(rect, r, Color32::from_rgb(1, 33, 105));
            let t = rect.height() * 0.28;
            painter.rect_filled(Rect::from_center_size(rect.center(), egui::vec2(rect.width(), t)), 0.0, Color32::WHITE);
            painter.rect_filled(Rect::from_center_size(rect.center(), egui::vec2(t, rect.height())), 0.0, Color32::WHITE);
            let t2 = rect.height() * 0.15;
            painter.rect_filled(Rect::from_center_size(rect.center(), egui::vec2(rect.width(), t2)), 0.0, Color32::from_rgb(200, 16, 46));
            painter.rect_filled(Rect::from_center_size(rect.center(), egui::vec2(t2, rect.height())), 0.0, Color32::from_rgb(200, 16, 46));
        }
        Some(cc) => {
            if fallback_bg.a() > 0 {
                painter.rect_filled(rect, r, fallback_bg);
            }
            painter.text(
                rect.center(),
                Align2::CENTER_CENTER,
                cc,
                FontId::proportional((rect.height() * 0.58).max(9.0)),
                fallback_fg,
            );
        }
        None => {
            if fallback_bg.a() > 0 {
                painter.rect_filled(rect, r, fallback_bg);
            }
            crate::ui::icons::paint(painter, rect.shrink(1.0), crate::ui::icons::Icon::Globe, fallback_fg);
        }
    }
}

fn h2(p: &egui::Painter, rect: Rect, r: CornerRadius, c1: Color32, c2: Color32) {
    let mid = rect.center().y;
    p.rect_filled(Rect::from_min_max(rect.min, pos2(rect.right(), mid)), CornerRadius { nw: r.nw, ne: r.ne, sw: 0, se: 0 }, c1);
    p.rect_filled(Rect::from_min_max(pos2(rect.left(), mid), rect.max), CornerRadius { nw: 0, ne: 0, sw: r.sw, se: r.se }, c2);
}

fn h3(p: &egui::Painter, rect: Rect, r: CornerRadius, c1: Color32, c2: Color32, c3: Color32) {
    let y1 = rect.top() + rect.height() / 3.0;
    let y2 = rect.top() + rect.height() * 2.0 / 3.0;
    p.rect_filled(Rect::from_min_max(rect.min, pos2(rect.right(), y1)), CornerRadius { nw: r.nw, ne: r.ne, sw: 0, se: 0 }, c1);
    p.rect_filled(Rect::from_min_max(pos2(rect.left(), y1), pos2(rect.right(), y2)), 0.0, c2);
    p.rect_filled(Rect::from_min_max(pos2(rect.left(), y2), rect.max), CornerRadius { nw: 0, ne: 0, sw: r.sw, se: r.se }, c3);
}

fn v3(p: &egui::Painter, rect: Rect, r: CornerRadius, c1: Color32, c2: Color32, c3: Color32) {
    let x1 = rect.left() + rect.width() / 3.0;
    let x2 = rect.left() + rect.width() * 2.0 / 3.0;
    p.rect_filled(Rect::from_min_max(rect.min, pos2(x1, rect.bottom())), CornerRadius { nw: r.nw, ne: 0, sw: r.sw, se: 0 }, c1);
    p.rect_filled(Rect::from_min_max(pos2(x1, rect.top()), pos2(x2, rect.bottom())), 0.0, c2);
    p.rect_filled(Rect::from_min_max(pos2(x2, rect.top()), rect.max), CornerRadius { nw: 0, ne: r.ne, sw: 0, se: r.se }, c3);
}

fn cross(p: &egui::Painter, rect: Rect, r: CornerRadius, bg: Color32, fg: Color32) {
    p.rect_filled(rect, r, bg);
    let t = rect.height() * 0.24;
    let vx = rect.left() + rect.width() * 0.34;
    p.rect_filled(Rect::from_center_size(rect.center(), egui::vec2(rect.width(), t)), 0.0, fg);
    p.rect_filled(Rect::from_center_size(pos2(vx, rect.center().y), egui::vec2(t, rect.height())), 0.0, fg);
}
