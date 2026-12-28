use champy_core::model::{Accent, ThemeMode, UiSettings};
use egui::{Color32, CornerRadius, Stroke, Style, Visuals};

#[derive(Debug, Clone, Copy)]
pub struct M3Palette {
    pub dark: bool,
    pub background: Color32,
    pub surface_lowest: Color32,
    pub surface_low: Color32,
    pub surface: Color32,
    pub surface_high: Color32,
    pub surface_highest: Color32,
    pub on_surface: Color32,
    pub on_surface_variant: Color32,
    pub outline: Color32,
    pub primary: Color32,
    pub on_primary: Color32,
    pub primary_container: Color32,
    pub on_primary_container: Color32,
    pub secondary_container: Color32,
    pub on_secondary_container: Color32,
    pub green: Color32,
    pub amber: Color32,
    pub red: Color32,
}

impl M3Palette {
    pub fn resolve(ui: &UiSettings, windows_dark: bool, windows_accent: Option<[u8; 3]>, time_secs: f64) -> Self {
        let dark = match ui.theme_mode {
            ThemeMode::System => windows_dark,
            ThemeMode::Light => false,
            ThemeMode::Dark | ThemeMode::Amoled => true,
        };
        let amoled = dark && ui.theme_mode == ThemeMode::Amoled;

        let hue = match ui.accent {
            Accent::Adaptive => windows_accent
                .map(|[r, g, b]| rgb_to_hsl(r, g, b).0)
                .unwrap_or_else(|| Accent::Sky.hue()),
            Accent::Rainbow => ((time_secs / 12.0) * 360.0) as f32 % 360.0,
            Accent::Custom => parse_hex_rgb(&ui.custom_accent_hex)
                .map(|[r, g, b]| rgb_to_hsl(r, g, b).0)
                .unwrap_or_else(|| Accent::Sky.hue()),
            other => other.hue(),
        };

        let is_mono = ui.accent == Accent::Mono;
        let sat = if is_mono { 0.0 } else { 0.72 };
        let neutral_sat = if is_mono { 0.0 } else { 0.14 };

        let (bg, lowest, low, surf, high, highest, on_surf, on_var, outline) = if dark {
            (
                hsl_color(hue, neutral_sat, 0.07),
                hsl_color(hue, neutral_sat, 0.05),
                hsl_color(hue, neutral_sat, 0.10),
                hsl_color(hue, neutral_sat, 0.12),
                hsl_color(hue, neutral_sat, 0.16),
                hsl_color(hue, neutral_sat, 0.21),
                Color32::from_rgb(232, 232, 238),
                Color32::from_rgb(176, 178, 190),
                Color32::from_rgba_unmultiplied(255, 255, 255, 26),
            )
        } else {
            (
                hsl_color(hue, neutral_sat, 0.96),
                Color32::WHITE,
                hsl_color(hue, neutral_sat, 0.94),
                hsl_color(hue, neutral_sat, 0.92),
                hsl_color(hue, neutral_sat, 0.89),
                hsl_color(hue, neutral_sat, 0.85),
                Color32::from_rgb(28, 28, 34),
                Color32::from_rgb(92, 94, 108),
                Color32::from_rgba_unmultiplied(0, 0, 0, 26),
            )
        };

        let (primary, on_primary, primary_container, on_primary_container, sec_container, on_sec_container) =
            if is_mono {
                if dark {
                    (
                        Color32::from_rgb(236, 236, 240),
                        Color32::from_rgb(20, 20, 24),
                        Color32::from_rgb(230, 225, 233),
                        Color32::from_rgb(29, 27, 32),
                        Color32::from_rgb(56, 56, 62),
                        Color32::from_rgb(230, 230, 235),
                    )
                } else {
                    (
                        Color32::from_rgb(28, 28, 34),
                        Color32::WHITE,
                        Color32::from_rgb(73, 69, 79),
                        Color32::WHITE,
                        Color32::from_rgb(224, 224, 230),
                        Color32::from_rgb(28, 28, 34),
                    )
                }
            } else if dark {
                (
                    hsl_color(hue, sat, 0.72),
                    hsl_color(hue, sat, 0.14),
                    hsl_color(hue, sat * 0.85, 0.28),
                    hsl_color(hue, sat * 0.75, 0.91),
                    hsl_color(hue, 0.28, 0.25),
                    hsl_color(hue, 0.35, 0.90),
                )
            } else {
                (
                    hsl_color(hue, sat, 0.40),
                    Color32::WHITE,
                    hsl_color(hue, sat * 0.85, 0.88),
                    hsl_color(hue, sat, 0.18),
                    hsl_color(hue, 0.32, 0.86),
                    hsl_color(hue, 0.38, 0.20),
                )
            };

        let mut p = Self {
            dark,
            background: bg,
            surface_lowest: lowest,
            surface_low: low,
            surface: surf,
            surface_high: high,
            surface_highest: highest,
            on_surface: on_surf,
            on_surface_variant: on_var,
            outline,
            primary,
            on_primary,
            primary_container,
            on_primary_container,
            secondary_container: sec_container,
            on_secondary_container: on_sec_container,
            green: Color32::from_rgb(56, 206, 128),
            amber: Color32::from_rgb(245, 184, 65),
            red: Color32::from_rgb(242, 95, 102),
        };

        if amoled {
            p.background = Color32::BLACK;
            p.surface_lowest = Color32::BLACK;
            p.surface_low = lerp_color(p.surface_low, Color32::BLACK, 0.5);
            p.surface = lerp_color(p.surface, Color32::BLACK, 0.5);
            p.surface_high = lerp_color(p.surface_high, Color32::BLACK, 0.5);
            p.surface_highest = lerp_color(p.surface_highest, Color32::BLACK, 0.5);
        }
        p
    }

    pub fn apply_to_ctx(&self, ctx: &egui::Context) {
        let mut style = Style::default();
        let mut visuals = if self.dark {
            Visuals::dark()
        } else {
            Visuals::light()
        };
        visuals.panel_fill = self.background;
        visuals.window_fill = self.surface_low;
        visuals.window_corner_radius = CornerRadius::same(22);
        visuals.menu_corner_radius = CornerRadius::same(16);
        visuals.window_stroke = Stroke::new(1.0, self.outline);
        visuals.override_text_color = Some(self.on_surface);
        visuals.hyperlink_color = self.primary;
        visuals.selection.bg_fill = self.primary_container;
        visuals.selection.stroke = Stroke::new(1.0, self.primary);

        visuals.widgets.noninteractive.bg_fill = self.surface;
        visuals.widgets.noninteractive.weak_bg_fill = self.surface_low;
        visuals.widgets.noninteractive.fg_stroke = Stroke::new(1.0, self.on_surface);
        visuals.widgets.noninteractive.bg_stroke = Stroke::new(1.0, self.outline);
        visuals.widgets.noninteractive.corner_radius = CornerRadius::same(16);

        visuals.widgets.inactive.bg_fill = self.surface_high;
        visuals.widgets.inactive.weak_bg_fill = self.surface_high;
        visuals.widgets.inactive.fg_stroke = Stroke::new(1.0, self.on_surface);
        visuals.widgets.inactive.bg_stroke = Stroke::NONE;
        visuals.widgets.inactive.corner_radius = CornerRadius::same(14);

        visuals.widgets.hovered.bg_fill = self.surface_highest;
        visuals.widgets.hovered.weak_bg_fill = self.surface_highest;
        visuals.widgets.hovered.fg_stroke = Stroke::new(1.0, self.on_surface);
        visuals.widgets.hovered.bg_stroke = Stroke::new(1.0, self.primary.linear_multiply(0.55));
        visuals.widgets.hovered.corner_radius = CornerRadius::same(14);

        visuals.widgets.active.bg_fill = self.primary_container;
        visuals.widgets.active.weak_bg_fill = self.primary_container;
        visuals.widgets.active.fg_stroke = Stroke::new(1.0, self.on_primary_container);
        visuals.widgets.active.corner_radius = CornerRadius::same(14);

        style.visuals = visuals;
        style.spacing.item_spacing = egui::vec2(8.0, 8.0);
        style.spacing.button_padding = egui::vec2(12.0, 7.0);
        style.spacing.window_margin = egui::Margin::same(14);
        ctx.set_theme(if self.dark { egui::ThemePreference::Dark } else { egui::ThemePreference::Light });
        ctx.set_global_style(style);
    }

    pub fn bento_frame(&self, fill: Color32) -> egui::Frame {
        egui::Frame::new()
            .fill(fill)
            .corner_radius(CornerRadius::same(22))
            .stroke(Stroke::new(1.0, self.outline))
            .inner_margin(egui::Margin::same(16))
    }
}

pub fn hsl_color(h: f32, s: f32, l: f32) -> Color32 {
    let h = ((h % 360.0) + 360.0) % 360.0;
    let c = (1.0 - (2.0 * l - 1.0).abs()) * s;
    let x = c * (1.0 - ((h / 60.0) % 2.0 - 1.0).abs());
    let m = l - c / 2.0;
    let (r1, g1, b1) = if h < 60.0 {
        (c, x, 0.0)
    } else if h < 120.0 {
        (x, c, 0.0)
    } else if h < 180.0 {
        (0.0, c, x)
    } else if h < 240.0 {
        (0.0, x, c)
    } else if h < 300.0 {
        (x, 0.0, c)
    } else {
        (c, 0.0, x)
    };
    Color32::from_rgb(
        ((r1 + m).clamp(0.0, 1.0) * 255.0) as u8,
        ((g1 + m).clamp(0.0, 1.0) * 255.0) as u8,
        ((b1 + m).clamp(0.0, 1.0) * 255.0) as u8,
    )
}

pub fn rgb_to_hsl(r: u8, g: u8, b: u8) -> (f32, f32, f32) {
    let rf = r as f32 / 255.0;
    let gf = g as f32 / 255.0;
    let bf = b as f32 / 255.0;
    let max = rf.max(gf).max(bf);
    let min = rf.min(gf).min(bf);
    let d = max - min;
    let l = (max + min) / 2.0;
    if d.abs() < 1e-5 {
        return (211.0, 0.0, l);
    }
    let s = d / (1.0 - (2.0 * l - 1.0).abs());
    let h = if (max - rf).abs() < 1e-5 {
        60.0 * (((gf - bf) / d) % 6.0)
    } else if (max - gf).abs() < 1e-5 {
        60.0 * ((bf - rf) / d + 2.0)
    } else {
        60.0 * ((rf - gf) / d + 4.0)
    };
    (((h % 360.0) + 360.0) % 360.0, s.clamp(0.0, 1.0), l.clamp(0.0, 1.0))
}

pub fn lerp_color(a: Color32, b: Color32, t: f32) -> Color32 {
    let t = t.clamp(0.0, 1.0);
    Color32::from_rgba_unmultiplied(
        (a.r() as f32 + (b.r() as f32 - a.r() as f32) * t) as u8,
        (a.g() as f32 + (b.g() as f32 - a.g() as f32) * t) as u8,
        (a.b() as f32 + (b.b() as f32 - a.b() as f32) * t) as u8,
        (a.a() as f32 + (b.a() as f32 - a.a() as f32) * t) as u8,
    )
}

pub fn parse_hex_rgb(hex: &str) -> Option<[u8; 3]> {
    let h = hex.trim().trim_start_matches('#');
    if h.len() != 6 {
        return None;
    }
    let r = u8::from_str_radix(&h[0..2], 16).ok()?;
    let g = u8::from_str_radix(&h[2..4], 16).ok()?;
    let b = u8::from_str_radix(&h[4..6], 16).ok()?;
    Some([r, g, b])
}
