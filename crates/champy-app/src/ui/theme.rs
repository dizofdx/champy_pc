use champy_core::model::{Accent, SurfaceMaterial, ThemeMode, UiSettings};
use egui::{Color32, CornerRadius, Stroke, Style, Visuals};

/// Material 3 Expressive OKLCH tonal palette matching Chumpy's `chumpy-theme.css`.
/// Zero `1px solid` borders on cards — hierarchy comes strictly from tonal surface steps.
#[derive(Debug, Clone, Copy)]
pub struct M3Palette {
    pub dark: bool,
    pub canvas: Color32,
    pub sidebar: Color32,
    pub surface_low: Color32,
    pub surface: Color32,
    pub surface_high: Color32,
    pub surface_highest: Color32,
    pub chip_bg: Color32,
    pub card_glass: Color32,
    pub glow: Color32,
    pub on_surface: Color32,
    pub on_surface_muted: Color32,
    pub on_surface_subtle: Color32,
    pub primary: Color32,
    pub primary_hover: Color32,
    pub on_primary: Color32,
    pub selected_row: Color32,
    pub selected_row_hover: Color32,
    pub nav_active: Color32,
    pub ping_good: Color32,
    pub ping_mid: Color32,
    pub ping_bad: Color32,
    pub tx_warm: Color32,
}

impl M3Palette {
    pub fn resolve(
        ui: &UiSettings,
        windows_dark: bool,
        windows_accent: Option<[u8; 3]>,
        time_secs: f64,
    ) -> Self {
        let dark = match ui.theme_mode {
            ThemeMode::System => windows_dark,
            ThemeMode::Light => false,
            ThemeMode::Dark | ThemeMode::Amoled => true,
        };
        let amoled = dark
            && (ui.amoled
                || ui.theme_mode == ThemeMode::Amoled
                || ui.surface_material == SurfaceMaterial::Amoled);
        let is_mica_like = matches!(
            ui.surface_material,
            SurfaceMaterial::WindowsMica | SurfaceMaterial::WindowsAcrylic
        );

        let hue = if let Some(idx) = ui.wallpaper_palette_index {
            ui.wallpaper_palette
                .get(idx as usize)
                .map(|&[r, g, b]| srgb_to_oklch_hue(r, g, b))
                .unwrap_or_else(|| Accent::Olive.oklch_hue())
        } else {
            match ui.accent {
                Accent::Adaptive => windows_accent
                    .map(|[r, g, b]| srgb_to_oklch_hue(r, g, b))
                    .unwrap_or_else(|| Accent::Olive.oklch_hue()),
                Accent::Rainbow => ((time_secs / 12.0) * 360.0) as f32 % 360.0,
                Accent::Custom => parse_hex_rgb(&ui.custom_accent_hex)
                    .map(|[r, g, b]| srgb_to_oklch_hue(r, g, b))
                    .unwrap_or_else(|| Accent::Olive.oklch_hue()),
                other => other.oklch_hue(),
            }
        };
        let base_chroma = if ui.accent == Accent::Mono { 0.0 } else { 1.0 };
        let chroma = base_chroma * ui.accent_saturation.clamp(0.0, 1.5);
        let glass_a = (ui.glass_opacity.clamp(0.35, 0.98) * 255.0).round() as u8;
        let mica_card_a = if is_mica_like { (glass_a as f32 * 0.80).round() as u8 } else { glass_a };

        if dark {
            let (canvas, sidebar, surface_low, surface, surface_high, surface_highest) = if amoled {
                (
                    Color32::BLACK,
                    Color32::BLACK,
                    oklch_color(0.13, 0.012 * chroma, hue, 255),
                    oklch_color(0.17, 0.015 * chroma, hue, 255),
                    oklch_color(0.22, 0.018 * chroma, hue, 255),
                    oklch_color(0.27, 0.022 * chroma, hue, 255),
                )
            } else {
                (
                    oklch_color(0.16, 0.014 * chroma, hue, 255),
                    oklch_color(0.135, 0.012 * chroma, hue, 255),
                    oklch_color(0.20, 0.016 * chroma, hue, 255),
                    oklch_color(0.235, 0.019 * chroma, hue, 255),
                    oklch_color(0.285, 0.023 * chroma, hue, 255),
                    oklch_color(0.34, 0.026 * chroma, hue, 255),
                )
            };
            Self {
                dark: true,
                canvas,
                sidebar,
                surface_low,
                surface,
                surface_high,
                surface_highest,
                chip_bg: oklch_color(0.19, 0.018 * chroma, hue, glass_a.min(230)),
                card_glass: oklch_color(0.23, 0.020 * chroma, hue, mica_card_a),
                glow: oklch_color(0.42, 0.075 * chroma, hue, 88),
                on_surface: oklch_color(0.93, 0.012 * chroma, hue, 255),
                on_surface_muted: oklch_color(0.73, 0.018 * chroma, hue, 255),
                on_surface_subtle: oklch_color(0.58, 0.016 * chroma, hue, 255),
                primary: oklch_color(0.83, 0.090 * chroma, hue, 255),
                primary_hover: oklch_color(0.87, 0.095 * chroma, hue, 255),
                on_primary: oklch_color(0.25, 0.055 * chroma, hue, 255),
                selected_row: oklch_color(0.41, 0.068 * chroma, hue, 255),
                selected_row_hover: oklch_color(0.45, 0.072 * chroma, hue, 255),
                nav_active: oklch_color(0.33, 0.045 * chroma, hue, 255),
                ping_good: Color32::from_rgb(0x7B, 0xD8, 0x8F),
                ping_mid: Color32::from_rgb(0xF2, 0xC1, 0x4E),
                ping_bad: Color32::from_rgb(0xF2, 0x8B, 0x82),
                tx_warm: Color32::from_rgb(0xF5, 0xE7, 0xC4),
            }
        } else {
            Self {
                dark: false,
                canvas: oklch_color(0.96, 0.010 * chroma, hue, 255),
                sidebar: oklch_color(0.93, 0.012 * chroma, hue, 255),
                surface_low: oklch_color(0.985, 0.006 * chroma, hue, 255),
                surface: oklch_color(0.945, 0.010 * chroma, hue, 255),
                surface_high: oklch_color(0.90, 0.014 * chroma, hue, 255),
                surface_highest: oklch_color(0.85, 0.018 * chroma, hue, 255),
                chip_bg: oklch_color(0.91, 0.014 * chroma, hue, glass_a.min(234)),
                card_glass: oklch_color(0.97, 0.008 * chroma, hue, mica_card_a),
                glow: oklch_color(0.82, 0.065 * chroma, hue, 78),
                on_surface: oklch_color(0.18, 0.016 * chroma, hue, 255),
                on_surface_muted: oklch_color(0.40, 0.018 * chroma, hue, 255),
                on_surface_subtle: oklch_color(0.54, 0.015 * chroma, hue, 255),
                primary: oklch_color(0.42, 0.095 * chroma, hue, 255),
                primary_hover: oklch_color(0.37, 0.100 * chroma, hue, 255),
                on_primary: Color32::WHITE,
                selected_row: oklch_color(0.86, 0.060 * chroma, hue, 255),
                selected_row_hover: oklch_color(0.82, 0.068 * chroma, hue, 255),
                nav_active: oklch_color(0.85, 0.045 * chroma, hue, 255),
                ping_good: Color32::from_rgb(0x1E, 0x8E, 0x52),
                ping_mid: Color32::from_rgb(0xB8, 0x7A, 0x00),
                ping_bad: Color32::from_rgb(0xC5, 0x39, 0x29),
                tx_warm: Color32::from_rgb(0xC8, 0x8A, 0x2B),
            }
        }
    }

    pub fn apply_to_ctx(&self, ctx: &egui::Context) {
        let mut style = Style::default();
        let mut visuals = if self.dark {
            Visuals::dark()
        } else {
            Visuals::light()
        };
        visuals.panel_fill = self.canvas;
        visuals.window_fill = self.surface;
        visuals.extreme_bg_color = self.surface_low;
        visuals.faint_bg_color = self.surface_low;
        visuals.window_corner_radius = CornerRadius::same(24);
        visuals.menu_corner_radius = CornerRadius::same(18);
        visuals.window_stroke = Stroke::NONE;
        visuals.window_highlight_topmost = false;
        visuals.interact_cursor = None;
        visuals.popup_shadow = egui::epaint::Shadow {
            offset: [0, 8],
            blur: 24,
            spread: 0,
            color: Color32::from_black_alpha(if self.dark { 110 } else { 36 }),
        };
        visuals.override_text_color = Some(self.on_surface);
        visuals.hyperlink_color = self.primary;
        visuals.selection.bg_fill = self.selected_row;
        visuals.selection.stroke = Stroke::NONE;

        visuals.widgets.noninteractive.bg_fill = self.surface;
        visuals.widgets.noninteractive.weak_bg_fill = self.surface_low;
        visuals.widgets.noninteractive.fg_stroke = Stroke::new(1.0, self.on_surface);
        visuals.widgets.noninteractive.bg_stroke = Stroke::NONE;
        visuals.widgets.noninteractive.corner_radius = CornerRadius::same(16);
        visuals.widgets.noninteractive.expansion = 0.0;

        visuals.widgets.inactive.bg_fill = self.surface_high;
        visuals.widgets.inactive.weak_bg_fill = self.surface_high;
        visuals.widgets.inactive.fg_stroke = Stroke::new(1.0, self.on_surface);
        visuals.widgets.inactive.bg_stroke = Stroke::NONE;
        visuals.widgets.inactive.corner_radius = CornerRadius::same(14);
        visuals.widgets.inactive.expansion = 0.0;

        visuals.widgets.hovered.bg_fill = self.surface_highest;
        visuals.widgets.hovered.weak_bg_fill = self.surface_highest;
        visuals.widgets.hovered.fg_stroke = Stroke::new(1.0, self.on_surface);
        visuals.widgets.hovered.bg_stroke = Stroke::NONE;
        visuals.widgets.hovered.corner_radius = CornerRadius::same(14);
        visuals.widgets.hovered.expansion = 0.0;

        visuals.widgets.active.bg_fill = self.selected_row;
        visuals.widgets.active.weak_bg_fill = self.selected_row;
        visuals.widgets.active.fg_stroke = Stroke::new(1.0, self.on_surface);
        visuals.widgets.active.bg_stroke = Stroke::NONE;
        visuals.widgets.active.corner_radius = CornerRadius::same(14);
        visuals.widgets.active.expansion = 0.0;

        visuals.widgets.open.bg_fill = self.surface_highest;
        visuals.widgets.open.weak_bg_fill = self.surface_highest;
        visuals.widgets.open.fg_stroke = Stroke::new(1.0, self.on_surface);
        visuals.widgets.open.bg_stroke = Stroke::NONE;
        visuals.widgets.open.corner_radius = CornerRadius::same(14);
        visuals.widgets.open.expansion = 0.0;

        style.visuals = visuals;
        style.interaction.selectable_labels = false;
        style.interaction.multi_widget_text_select = false;
        style.spacing.item_spacing = egui::vec2(8.0, 8.0);
        style.spacing.button_padding = egui::vec2(12.0, 7.0);
        style.spacing.window_margin = egui::Margin::same(16);
        style.spacing.scroll = egui::style::ScrollStyle {
            floating: true,
            bar_width: 6.0,
            handle_min_length: 28.0,
            bar_inner_margin: 4.0,
            bar_outer_margin: 1.0,
            floating_width: 5.0,
            floating_allocated_width: 0.0,
            foreground_color: true,
            dormant_background_opacity: 0.0,
            active_background_opacity: 0.08,
            interact_background_opacity: 0.14,
            dormant_handle_opacity: 0.20,
            active_handle_opacity: 0.40,
            interact_handle_opacity: 0.65,
            fade: egui::style::ScrollFadeStyle {
                strength: 0.0,
                size: 30.0,
            },
            ..egui::style::ScrollStyle::floating()
        };
        ctx.set_theme(if self.dark {
            egui::ThemePreference::Dark
        } else {
            egui::ThemePreference::Light
        });
        ctx.set_global_style(style);
    }

    /// Tonal card frame with ZERO `1px` borders.
    pub fn tonal_card(&self, fill: Color32, radius: u8, pad: i8) -> egui::Frame {
        egui::Frame::new()
            .fill(fill)
            .corner_radius(CornerRadius::same(radius))
            .stroke(Stroke::NONE)
            .inner_margin(egui::Margin::same(pad))
    }

    pub fn chip_frame(&self, fill: Color32) -> egui::Frame {
        egui::Frame::new()
            .fill(fill)
            .corner_radius(CornerRadius::same(14))
            .stroke(Stroke::NONE)
            .inner_margin(egui::Margin::symmetric(12, 7))
    }
}

/// Converts OKLCH (L in 0..1, C in 0..0.4, H in degrees) to sRGB Color32.
pub fn oklch_color(l: f32, c: f32, h_deg: f32, alpha: u8) -> Color32 {
    let h = h_deg.to_radians();
    let a = c * h.cos();
    let b = c * h.sin();

    let l_ = l + 0.3963377774 * a + 0.2158037573 * b;
    let m_ = l - 0.1055613458 * a - 0.0638541728 * b;
    let s_ = l - 0.0894841775 * a - 1.2914855480 * b;

    let l3 = l_ * l_ * l_;
    let m3 = m_ * m_ * m_;
    let s3 = s_ * s_ * s_;

    let r_lin = 4.0767416621 * l3 - 3.3077115913 * m3 + 0.2309699292 * s3;
    let g_lin = -1.2684380046 * l3 + 2.6097574011 * m3 - 0.3413193965 * s3;
    let b_lin = -0.0041960863 * l3 - 0.7034186147 * m3 + 1.7076147010 * s3;

    Color32::from_rgba_unmultiplied(
        linear_to_srgb_u8(r_lin),
        linear_to_srgb_u8(g_lin),
        linear_to_srgb_u8(b_lin),
        alpha,
    )
}

fn linear_to_srgb_u8(x: f32) -> u8 {
    let c = x.clamp(0.0, 1.0);
    let s = if c <= 0.0031308 {
        12.92 * c
    } else {
        1.055 * c.powf(1.0 / 2.4) - 0.055
    };
    (s.clamp(0.0, 1.0) * 255.0).round() as u8
}

fn srgb_to_linear(u: u8) -> f32 {
    let c = u as f32 / 255.0;
    if c <= 0.04045 {
        c / 12.92
    } else {
        ((c + 0.055) / 1.055).powf(2.4)
    }
}

pub fn srgb_to_oklch_hue(r: u8, g: u8, b: u8) -> f32 {
    let rl = srgb_to_linear(r);
    let gl = srgb_to_linear(g);
    let bl = srgb_to_linear(b);

    let l = (0.4122214708 * rl + 0.5363325363 * gl + 0.0514459929 * bl).cbrt();
    let m = (0.2119034982 * rl + 0.6806995451 * gl + 0.1073969566 * bl).cbrt();
    let s = (0.0883024619 * rl + 0.2817188376 * gl + 0.6299787005 * bl).cbrt();

    let ok_a = 1.9779984951 * l - 2.4285922050 * m + 0.4505937099 * s;
    let ok_b = 0.0259040371 * l + 0.7827717662 * m - 0.8086757660 * s;
    if (ok_a * ok_a + ok_b * ok_b).sqrt() < 0.01 {
        return Accent::Olive.oklch_hue();
    }
    let h = ok_b.atan2(ok_a).to_degrees();
    (h + 360.0) % 360.0
}

pub fn ease_m3_standard(t: f32) -> f32 {
    let t = t.clamp(0.0, 1.0);
    if t <= 0.0 || t >= 1.0 {
        return t;
    }
    // Exact CSS cubic-bezier(0.2, 0.0, 0.0, 1.0) via Newton-Raphson (monotone, zero overshoot).
    let mut u = t;
    for _ in 0..6 {
        let x = 0.6 * u - 1.2 * u * u + 1.6 * u * u * u;
        let dx = 0.6 - 2.4 * u + 4.8 * u * u;
        if dx.abs() < 1e-6 {
            break;
        }
        u = (u - (x - t) / dx).clamp(0.0, 1.0);
    }
    3.0 * u * u - 2.0 * u * u * u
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
