use egui::{Align2, Color32, CornerRadius, FontId, Rect, Stroke, Ui};

/// Renders a crisp rounded country flag pill directly with `egui::Painter`
/// (zero emoji tofu boxes on Windows regardless of installed color emoji fonts).
pub fn draw_flag_badge(ui: &mut Ui, code: Option<&str>, size: egui::Vec2, fallback_bg: Color32, fallback_fg: Color32) {
    let (rect, _) = ui.allocate_exact_size(size, egui::Sense::hover());
    let painter = ui.painter_at(rect);
    let r = CornerRadius::same((size.y * 0.28).round().clamp(4.0, 12.0) as u8);

    match code.map(|c| c.to_ascii_uppercase()).as_deref() {
        Some("DE") => h3(&painter, rect, r, Color32::from_rgb(28, 28, 28), Color32::from_rgb(218, 41, 28), Color32::from_rgb(255, 205, 0)),
        Some("NL") => h3(&painter, rect, r, Color32::from_rgb(174, 28, 40), Color32::WHITE, Color32::from_rgb(33, 70, 139)),
        Some("RU") => h3(&painter, rect, r, Color32::WHITE, Color32::from_rgb(0, 57, 166), Color32::from_rgb(213, 43, 30)),
        Some("AT") => h3(&painter, rect, r, Color32::from_rgb(237, 41, 57), Color32::WHITE, Color32::from_rgb(237, 41, 57)),
        Some("EE") => h3(&painter, rect, r, Color32::from_rgb(0, 114, 206), Color32::from_rgb(20, 20, 20), Color32::WHITE),
        Some("LT") => h3(&painter, rect, r, Color32::from_rgb(253, 185, 19), Color32::from_rgb(0, 106, 68), Color32::from_rgb(193, 39, 45)),
        Some("LV") => h3(&painter, rect, r, Color32::from_rgb(158, 48, 57), Color32::WHITE, Color32::from_rgb(158, 48, 57)),
        Some("FR") => v3(&painter, rect, r, Color32::from_rgb(0, 85, 164), Color32::WHITE, Color32::from_rgb(239, 65, 53)),
        Some("IT") => v3(&painter, rect, r, Color32::from_rgb(0, 146, 70), Color32::WHITE, Color32::from_rgb(206, 43, 55)),
        Some("PL") => h2(&painter, rect, r, Color32::WHITE, Color32::from_rgb(220, 20, 60)),
        Some("UA") => h2(&painter, rect, r, Color32::from_rgb(0, 87, 183), Color32::from_rgb(255, 215, 0)),
        Some("FI") => cross(&painter, rect, r, Color32::WHITE, Color32::from_rgb(0, 53, 128)),
        Some("SE") => cross(&painter, rect, r, Color32::from_rgb(0, 106, 167), Color32::from_rgb(254, 204, 0)),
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
            painter.circle_filled(rect.center() + egui::vec2(rect.height() * 0.08, 0.0), rect.height() * 0.18, Color32::from_rgb(227, 10, 23));
        }
        Some("US") => {
            painter.rect_filled(rect, r, Color32::from_rgb(178, 34, 52));
            let stripes = 5;
            let sh = rect.height() / stripes as f32;
            for i in [1, 3] {
                painter.rect_filled(
                    Rect::from_min_max(
                        egui::pos2(rect.left(), rect.top() + i as f32 * sh),
                        egui::pos2(rect.right(), rect.top() + (i + 1) as f32 * sh),
                    ),
                    0.0,
                    Color32::WHITE,
                );
            }
            painter.rect_filled(
                Rect::from_min_max(rect.min, egui::pos2(rect.left() + rect.width() * 0.45, rect.top() + rect.height() * 0.55)),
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
            painter.rect_filled(rect, r, fallback_bg);
            painter.text(
                rect.center(),
                Align2::CENTER_CENTER,
                cc,
                FontId::proportional((size.y * 0.46).max(9.0)),
                fallback_fg,
            );
        }
        None => {
            painter.rect_filled(rect, r, fallback_bg);
            painter.circle_stroke(rect.center(), rect.height() * 0.28, Stroke::new(1.4, fallback_fg));
            painter.line_segment(
                [
                    egui::pos2(rect.center().x - rect.height() * 0.26, rect.center().y),
                    egui::pos2(rect.center().x + rect.height() * 0.26, rect.center().y),
                ],
                Stroke::new(1.1, fallback_fg),
            );
        }
    }
    painter.rect_stroke(
        rect,
        r,
        Stroke::new(0.8, Color32::from_rgba_unmultiplied(255, 255, 255, 36)),
        egui::StrokeKind::Inside,
    );
}

fn h2(p: &egui::Painter, rect: Rect, r: CornerRadius, c1: Color32, c2: Color32) {
    let mid = rect.center().y;
    p.rect_filled(Rect::from_min_max(rect.min, egui::pos2(rect.right(), mid)), CornerRadius { nw: r.nw, ne: r.ne, sw: 0, se: 0 }, c1);
    p.rect_filled(Rect::from_min_max(egui::pos2(rect.left(), mid), rect.max), CornerRadius { nw: 0, ne: 0, sw: r.sw, se: r.se }, c2);
}

fn h3(p: &egui::Painter, rect: Rect, r: CornerRadius, c1: Color32, c2: Color32, c3: Color32) {
    let y1 = rect.top() + rect.height() / 3.0;
    let y2 = rect.top() + rect.height() * 2.0 / 3.0;
    p.rect_filled(Rect::from_min_max(rect.min, egui::pos2(rect.right(), y1)), CornerRadius { nw: r.nw, ne: r.ne, sw: 0, se: 0 }, c1);
    p.rect_filled(Rect::from_min_max(egui::pos2(rect.left(), y1), egui::pos2(rect.right(), y2)), 0.0, c2);
    p.rect_filled(Rect::from_min_max(egui::pos2(rect.left(), y2), rect.max), CornerRadius { nw: 0, ne: 0, sw: r.sw, se: r.se }, c3);
}

fn v3(p: &egui::Painter, rect: Rect, r: CornerRadius, c1: Color32, c2: Color32, c3: Color32) {
    let x1 = rect.left() + rect.width() / 3.0;
    let x2 = rect.left() + rect.width() * 2.0 / 3.0;
    p.rect_filled(Rect::from_min_max(rect.min, egui::pos2(x1, rect.bottom())), CornerRadius { nw: r.nw, ne: 0, sw: r.sw, se: 0 }, c1);
    p.rect_filled(Rect::from_min_max(egui::pos2(x1, rect.top()), egui::pos2(x2, rect.bottom())), 0.0, c2);
    p.rect_filled(Rect::from_min_max(egui::pos2(x2, rect.top()), rect.max), CornerRadius { nw: 0, ne: r.ne, sw: 0, se: r.se }, c3);
}

fn cross(p: &egui::Painter, rect: Rect, r: CornerRadius, bg: Color32, fg: Color32) {
    p.rect_filled(rect, r, bg);
    let t = rect.height() * 0.24;
    let vx = rect.left() + rect.width() * 0.34;
    p.rect_filled(Rect::from_center_size(egui::pos2(rect.center().x, rect.center().y), egui::vec2(rect.width(), t)), 0.0, fg);
    p.rect_filled(Rect::from_center_size(egui::pos2(vx, rect.center().y), egui::vec2(t, rect.height())), 0.0, fg);
}
