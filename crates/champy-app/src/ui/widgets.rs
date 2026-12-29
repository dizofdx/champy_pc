use crate::ui::theme::{self, M3Palette};
use champy_core::model::IconStyle;
use egui::epaint::{Mesh, Vertex};
use egui::{pos2, vec2, Align2, Color32, CornerRadius, FontId, Painter, Rect, Response, Sense, Shape, Ui, Vec2};
use std::ops::RangeInclusive;

/// Material 3 Expressive thick pill slider with formatted readout (`62%`, `12 px`, `100%`).
pub fn m3_slider(
    ui: &mut Ui,
    p: &M3Palette,
    id_salt: &str,
    value: &mut f32,
    range: RangeInclusive<f32>,
    label_text: String,
    readout: String,
) -> Response {
    let min = *range.start();
    let max = *range.end();
    let span = (max - min).max(1e-5);
    let mut changed = false;

    let resp = ui.horizontal(|ui| {
        ui.label(egui::RichText::new(label_text).size(12.5).color(p.on_surface_muted));
        ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
            let (pill_r, _) = ui.allocate_exact_size(Vec2::new(56.0, 24.0), Sense::hover());
            ui.painter().rect_filled(pill_r, CornerRadius::same(12), p.surface_high);
            ui.painter().text(
                pill_r.center(),
                Align2::CENTER_CENTER,
                &readout,
                FontId::proportional(11.5),
                p.on_surface,
            );
            ui.add_space(8.0);
            let track_w = (ui.available_width() - 8.0).clamp(90.0, 260.0);
            let (hit, sresp) = ui.allocate_exact_size(Vec2::new(track_w, 26.0), Sense::click_and_drag());
            if sresp.clicked() || sresp.dragged() {
                if let Some(pos) = sresp.interact_pointer_pos() {
                    let t = ((pos.x - hit.left() - 6.0) / (hit.width() - 12.0).max(1.0)).clamp(0.0, 1.0);
                    let next = min + t * span;
                    if (next - *value).abs() > 1e-4 {
                        *value = next;
                        changed = true;
                    }
                }
            }
            let frac = ((*value - min) / span).clamp(0.0, 1.0);
            let hover_t = ui.ctx().animate_bool_with_time_and_easing(
                egui::Id::unique(("m3_sld_hov", id_salt)),
                sresp.hovered() || sresp.dragged(),
                0.16,
                theme::ease_m3_standard,
            );

            let track_h = 12.0 + 2.0 * hover_t;
            let track = Rect::from_center_size(hit.center(), vec2(hit.width(), track_h));
            let painter = ui.painter();
            painter.rect_filled(track, CornerRadius::same((track_h * 0.5).round() as u8), p.surface_highest);

            let thumb_x = track.left() + 6.0 + frac * (track.width() - 12.0).max(0.0);
            if frac > 0.01 {
                let active_r = Rect::from_min_max(track.left_top(), pos2((thumb_x - 3.0).max(track.left() + 6.0), track.bottom()));
                painter.rect_filled(active_r, CornerRadius::same((track_h * 0.5).round() as u8), p.primary);
            }
            let thumb_w = 5.0 + 1.5 * hover_t;
            let thumb_h = 20.0 + 2.0 * hover_t;
            let thumb_r = Rect::from_center_size(pos2(thumb_x, hit.center().y), vec2(thumb_w, thumb_h));
            painter.rect_filled(thumb_r, CornerRadius::same(3), p.primary);
            sresp
        }).inner
    }).inner;

    let mut out = resp;
    if changed {
        out.mark_changed();
    }
    out
}

/// Soft Liquid Glass top specular highlight (gentle top-edge sheen without harsh full 1px border).
pub fn specular_top_highlight(painter: &Painter, rect: Rect, radius: CornerRadius, strength: f32) {
    if strength <= 0.01 || rect.width() < 24.0 || rect.height() < 16.0 {
        return;
    }
    let inset_l = (radius.nw as f32).max(10.0).min(rect.width() * 0.30);
    let inset_r = (radius.ne as f32).max(10.0).min(rect.width() * 0.30);
    let y0 = rect.top() + 0.5;
    let y1 = y0 + 1.6;
    let x0 = rect.left() + inset_l;
    let x1 = rect.right() - inset_r;
    if x1 <= x0 + 2.0 {
        return;
    }
    let xm = (x0 + x1) * 0.5;
    let peak = Color32::from_white_alpha((strength * 46.0).round() as u8);
    let zero = Color32::TRANSPARENT;

    let mut mesh = Mesh::default();
    let xs = [x0, xm, x1];
    let cols_top = [zero, peak, zero];
    for i in 0..3 {
        mesh.vertices.push(Vertex { pos: pos2(xs[i], y0), uv: egui::epaint::WHITE_UV, color: cols_top[i] });
        mesh.vertices.push(Vertex { pos: pos2(xs[i], y1), uv: egui::epaint::WHITE_UV, color: zero });
    }
    mesh.indices.extend_from_slice(&[0, 1, 2, 1, 3, 2, 2, 3, 4, 3, 5, 4]);
    painter.add(Shape::mesh(mesh));
}

/// Smooth 4-edge vignette overlay drawn over wallpapers.
pub fn vignette_overlay(painter: &Painter, rect: Rect, strength: f32) {
    let s = strength.clamp(0.0, 0.90);
    if s <= 0.01 {
        return;
    }
    let alpha = (s * 180.0).round() as u8;
    let dark = Color32::from_black_alpha(alpha);
    let zero = Color32::TRANSPARENT;
    let cx = rect.center().x;
    let cy = rect.center().y;
    let edge_w = (rect.width() * 0.28).max(40.0);
    let edge_h = (rect.height() * 0.30).max(40.0);

    // Top, Bottom, Left, Right gradient strips
    let strips = [
        (rect.left_top(), rect.right_top(), pos2(rect.left(), rect.top() + edge_h), pos2(rect.right(), rect.top() + edge_h), dark, zero),
        (pos2(rect.left(), rect.bottom() - edge_h), pos2(rect.right(), rect.bottom() - edge_h), rect.left_bottom(), rect.right_bottom(), zero, dark),
        (rect.left_top(), pos2(rect.left() + edge_w, rect.top()), rect.left_bottom(), pos2(rect.left() + edge_w, rect.bottom()), dark, zero),
        (pos2(rect.right() - edge_w, rect.top()), rect.right_top(), pos2(rect.right() - edge_w, rect.bottom()), rect.right_bottom(), zero, dark),
    ];
    for (idx, (p0, p1, p2, p3, ca, cb)) in strips.into_iter().enumerate() {
        let mut m = Mesh::default();
        if idx < 2 {
            m.vertices.push(Vertex { pos: p0, uv: egui::epaint::WHITE_UV, color: ca });
            m.vertices.push(Vertex { pos: p1, uv: egui::epaint::WHITE_UV, color: ca });
            m.vertices.push(Vertex { pos: p2, uv: egui::epaint::WHITE_UV, color: cb });
            m.vertices.push(Vertex { pos: p3, uv: egui::epaint::WHITE_UV, color: cb });
        } else {
            m.vertices.push(Vertex { pos: p0, uv: egui::epaint::WHITE_UV, color: ca });
            m.vertices.push(Vertex { pos: p1, uv: egui::epaint::WHITE_UV, color: cb });
            m.vertices.push(Vertex { pos: p2, uv: egui::epaint::WHITE_UV, color: ca });
            m.vertices.push(Vertex { pos: p3, uv: egui::epaint::WHITE_UV, color: cb });
        }
        m.indices.extend_from_slice(&[0, 1, 2, 1, 3, 2]);
        painter.add(Shape::mesh(m));
    }
    let _ = (cx, cy);
}

/// Unified RGBA generator for both the Window icon and Tray icon (`Color` / `Mono` / `Accent`)
/// with a crisp green connection-status indicator dot when `connected == true`.
pub fn build_app_icon_rgba(style: IconStyle, connected: bool, accent_rgb: [u8; 3], size: u32) -> Vec<u8> {
    let mut rgba = vec![0u8; (size * size * 4) as usize];
    let c = (size as f32 - 1.0) / 2.0;
    let s = size as f32 / 32.0;

    let (bg, fg) = match style {
        IconStyle::Color => ([0x76u8, 0x82, 0x59], [0xD8u8, 0xE6, 0xA8]),
        IconStyle::Mono => ([0x2E, 0x2E, 0x32], [0xEE, 0xEE, 0xF0]),
        IconStyle::Accent => {
            let bg = [
                (accent_rgb[0] as f32 * 0.48) as u8,
                (accent_rgb[1] as f32 * 0.48) as u8,
                (accent_rgb[2] as f32 * 0.48) as u8,
            ];
            (bg, accent_rgb)
        }
    };

    for y in 0..size {
        for x in 0..size {
            let dx = (x as f32 - c) / s;
            let dy = (y as f32 - c) / s;
            let rx = (dx + dy) * 0.7071;
            let ry = (dx - dy) * 0.7071;
            let dist = (rx.abs().powf(3.2) + ry.abs().powf(3.2)).powf(1.0 / 3.2);
            let idx = ((y * size + x) * 4) as usize;
            if dist <= 12.6 {
                rgba[idx] = bg[0];
                rgba[idx + 1] = bg[1];
                rgba[idx + 2] = bg[2];
                rgba[idx + 3] = 255;
                let gdist = ((dx + 3.0).powi(2) + (dy - 4.0).powi(2)).sqrt();
                if (6.8..=8.6).contains(&gdist)
                    || (gdist < 8.0 && ((dy - 4.0).abs() < 0.9 || (dx + 3.0).abs() < 0.9))
                {
                    rgba[idx] = fg[0];
                    rgba[idx + 1] = fg[1];
                    rgba[idx + 2] = fg[2];
                    rgba[idx + 3] = 255;
                }
            }
            if connected {
                let dcx = dx - 9.2;
                let dcy = dy - 9.2;
                let dot = (dcx * dcx + dcy * dcy).sqrt();
                if dot <= 4.3 {
                    // Subtle dark ring around dot for crisp visibility on light/dark taskbars
                    if dot >= 3.2 {
                        rgba[idx] = 0x16;
                        rgba[idx + 1] = 0x18;
                        rgba[idx + 2] = 0x16;
                        rgba[idx + 3] = 255;
                    } else {
                        rgba[idx] = 0x62;
                        rgba[idx + 1] = 0xE0;
                        rgba[idx + 2] = 0x84;
                        rgba[idx + 3] = 255;
                    }
                }
            }
        }
    }
    rgba
}
