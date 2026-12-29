pub mod flags;
pub mod icons;
pub mod stats;
pub mod theme;

use crate::controller::{BackendCmd, BackendHandle, SharedState};
use champy_core::auto_switch::PhysicalTransport;
use champy_core::link_utils::{extract_country_code, now_epoch_seconds, now_millis, strip_flags_from_remarks};
use champy_core::model::{
    format_rate_bps, ping_tier, Accent, AppSettings, FlagStyle, FontChoice, PingTier,
    ProcessSplitMode, Profile, RoutingMode, ServersSort, SpoofMode, Subscription, ThemeMode,
    TunnelMode, TunnelState, UiLanguage, WfpLeakPreset, PING_FAILED, PING_MEASURING,
    STANDALONE_SUBSCRIPTION_ID,
};
use champy_core::spoof::SpoofField;
use champy_core::storage::filter_and_sort_profiles;
use champy_core::sub_headers::format_subscription_info;
use champy_win::elevation::ServiceInstallState;
use chrono::{Local, TimeZone, Timelike};
use egui::epaint::{Mesh, Vertex};
use egui::{
    pos2, vec2, Align, Align2, Color32, ColorImage, CornerRadius, FontFamily, FontId, Layout,
    Pos2, Rect, RichText, Sense, Shape, Stroke, TextureHandle, TextureOptions, Vec2,
    ViewportBuilder, ViewportCommand, ViewportId,
};
use flags::FlagCache;
use icons::Icon;
use std::collections::HashMap;
use theme::M3Palette;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Tab {
    Home,
    Servers,
    Routing,
    Stats,
    Settings,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum SettingsSubTab {
    Appearance,
    Connection,
    About,
}

pub enum TrayAction {
    ShowMain,
    ToggleConnect,
    SwitchMode(TunnelMode),
    ToggleWidget,
    Quit,
}

/// Pre-blurred wallpaper snapshot mapped to the root window rect so any card or sidebar
/// can render real-time frosted glass (`blur`) at 120 FPS in native `egui`.
#[derive(Clone)]
pub struct FrostedBg {
    pub tex_id: egui::TextureId,
    pub screen_rect: Rect,
    pub uv_rect: Rect,
}

impl FrostedBg {
    fn uv_at(&self, p: Pos2) -> Pos2 {
        let tx = ((p.x - self.screen_rect.left()) / self.screen_rect.width().max(1.0)).clamp(0.0, 1.0);
        let ty = ((p.y - self.screen_rect.top()) / self.screen_rect.height().max(1.0)).clamp(0.0, 1.0);
        pos2(
            self.uv_rect.left() + tx * self.uv_rect.width(),
            self.uv_rect.top() + ty * self.uv_rect.height(),
        )
    }
}

pub struct ChampyApp {
    pub backend: BackendHandle,
    pub tab: Tab,
    pub settings_sub: SettingsSubTab,
    tab_changed_at: f64,
    settings_sub_changed_at: f64,
    banner_shown_at: f64,
    last_banner_key: String,
    pub search_query: String,
    pub search_expanded: bool,
    pub protocol_filter: String,
    pub alive_only: bool,
    pub show_import_modal: bool,
    pub import_name: String,
    pub import_url: String,
    pub import_raw: String,
    pub import_tab_raw: bool,
    pub new_proc_entry: String,
    pub new_ssid_name: String,
    pub new_ssid_profile: String,
    pub new_custom_block: String,
    pub new_custom_direct: String,
    pub new_custom_proxy: String,
    pub spoof_expanded: bool,
    pub editing_spoof_field: Option<SpoofField>,
    pub spoof_edit_buf: String,
    pub spoof_edit_focus_pending: bool,
    pub logs_expanded: bool,
    pub show_config_json: bool,
    pub http_port_buf: String,
    pub socks_port_buf: String,
    pub ports_synced: bool,
    pub show_main_window: bool,
    pub quitting: bool,
    pub tray_rx: std::sync::mpsc::Receiver<TrayAction>,
    _tray_keepalive: Option<tray_icon::TrayIcon>,
    installed_font: FontChoice,
    flag_cache: FlagCache,
    wallpaper_loaded_path: Option<String>,
    wallpaper_loaded_blur: f32,
    wallpaper_tex: Option<TextureHandle>,
    wallpaper_blur_tex: Option<TextureHandle>,
}

impl ChampyApp {
    pub fn new(
        backend: BackendHandle,
        tray_rx: std::sync::mpsc::Receiver<TrayAction>,
        tray_keepalive: Option<tray_icon::TrayIcon>,
        start_minimized: bool,
        initial_font: FontChoice,
    ) -> Self {
        Self {
            backend,
            tab: Tab::Home,
            settings_sub: SettingsSubTab::Appearance,
            tab_changed_at: -10.0,
            settings_sub_changed_at: -10.0,
            banner_shown_at: -10.0,
            last_banner_key: String::new(),
            search_query: String::new(),
            search_expanded: false,
            protocol_filter: String::new(),
            alive_only: false,
            show_import_modal: false,
            import_name: String::new(),
            import_url: String::new(),
            import_raw: String::new(),
            import_tab_raw: false,
            new_proc_entry: String::new(),
            new_ssid_name: String::new(),
            new_ssid_profile: String::new(),
            new_custom_block: String::new(),
            new_custom_direct: String::new(),
            new_custom_proxy: String::new(),
            spoof_expanded: false,
            editing_spoof_field: None,
            spoof_edit_buf: String::new(),
            spoof_edit_focus_pending: false,
            logs_expanded: false,
            show_config_json: false,
            http_port_buf: String::new(),
            socks_port_buf: String::new(),
            ports_synced: false,
            show_main_window: !start_minimized,
            quitting: false,
            tray_rx,
            _tray_keepalive: tray_keepalive,
            installed_font: initial_font,
            flag_cache: FlagCache::default(),
            wallpaper_loaded_path: None,
            wallpaper_loaded_blur: 0.0,
            wallpaper_tex: None,
            wallpaper_blur_tex: None,
        }
    }

    fn ensure_wallpaper_textures(&mut self, ctx: &egui::Context, path: Option<&str>, blur_strength: f32) {
        let sigma = blur_strength.clamp(2.0, 24.0);
        let same_path = self.wallpaper_loaded_path.as_deref() == path;
        let same_blur = (self.wallpaper_loaded_blur - sigma).abs() < 0.75;
        if same_path && same_blur {
            return;
        }
        self.wallpaper_loaded_path = path.map(str::to_string);
        self.wallpaper_loaded_blur = sigma;
        self.wallpaper_tex = None;
        self.wallpaper_blur_tex = None;
        let Some(p) = path.filter(|s| !s.trim().is_empty()) else {
            return;
        };
        let Ok(img) = image::open(p) else {
            return;
        };
        let resized = if img.width() > 1600 || img.height() > 1000 {
            img.resize(1600, 1000, image::imageops::FilterType::Triangle)
        } else {
            img
        };
        let rgba = resized.to_rgba8();
        let size = [rgba.width() as usize, rgba.height() as usize];
        let color_img = ColorImage::from_rgba_unmultiplied(size, rgba.as_raw());
        self.wallpaper_tex = Some(ctx.load_texture("app_wallpaper", color_img, TextureOptions::LINEAR));

        // Downscale sharply before Gaussian blur so large blur radii remain fast (<15ms) and ultra-smooth.
        let small = resized.resize(360, 225, image::imageops::FilterType::Triangle);
        let blurred = image::imageops::blur(&small, (sigma * 0.45).clamp(1.2, 10.0));
        let bsize = [blurred.width() as usize, blurred.height() as usize];
        let bimg = ColorImage::from_rgba_unmultiplied(bsize, blurred.as_raw());
        self.wallpaper_blur_tex = Some(ctx.load_texture("app_wallpaper_blur", bimg, TextureOptions::LINEAR));
    }

    fn compute_cover_uv(&self, full_rect: Rect) -> Option<Rect> {
        let tex = self.wallpaper_tex.as_ref()?;
        let tex_sz = tex.resolution_vec2();
        let rect_ar = full_rect.width() / full_rect.height().max(1.0);
        let tex_ar = tex_sz.x / tex_sz.y.max(1.0);
        Some(if rect_ar > tex_ar {
            let h = tex_ar / rect_ar;
            let y0 = (1.0 - h) * 0.5;
            Rect::from_min_max(pos2(0.0, y0), pos2(1.0, y0 + h))
        } else {
            let w = rect_ar / tex_ar;
            let x0 = (1.0 - w) * 0.5;
            Rect::from_min_max(pos2(x0, 0.0), pos2(x0 + w, 1.0))
        })
    }

    fn paint_global_backdrop(&self, ctx: &egui::Context, full_rect: Rect, p: &M3Palette, scrim: f32) -> Option<FrostedBg> {
        let painter = ctx.layer_painter(egui::LayerId::background());
        painter.rect_filled(full_rect, 0.0, p.canvas);

        if let (Some(tex), Some(uv)) = (self.wallpaper_tex.as_ref(), self.compute_cover_uv(full_rect)) {
            painter.image(tex.id(), full_rect, uv, Color32::WHITE);
            let alpha = (scrim.clamp(0.20, 0.90) * 255.0) as u8;
            let scrim_col = Color32::from_rgba_unmultiplied(p.canvas.r(), p.canvas.g(), p.canvas.b(), alpha);
            painter.rect_filled(full_rect, 0.0, scrim_col);
            return self.wallpaper_blur_tex.as_ref().map(|btex| FrostedBg {
                tex_id: btex.id(),
                screen_rect: full_rect,
                uv_rect: uv,
            });
        }

        // Warm olive-sage atmospheric radial glow matching Chumpy when no wallpaper is set
        let center = pos2(
            full_rect.left() + full_rect.width() * 0.68,
            full_rect.top() + full_rect.height() * 0.22,
        );
        let max_r = full_rect.width().max(full_rect.height()) * 0.72;
        for step in 0..8 {
            let t = 1.0 - (step as f32 / 8.0);
            let r = max_r * t;
            let a = ((p.glow.a() as f32) * 0.14 * (1.0 - t * 0.55)) as u8;
            painter.circle_filled(
                center,
                r,
                Color32::from_rgba_unmultiplied(p.glow.r(), p.glow.g(), p.glow.b(), a),
            );
        }
        None
    }

    fn drain_tray(&mut self, ctx: &egui::Context, snap: &mut SharedState) {
        while let Ok(act) = self.tray_rx.try_recv() {
            match act {
                TrayAction::ShowMain => {
                    self.show_main_window = true;
                    ctx.send_viewport_cmd(ViewportCommand::Visible(true));
                    ctx.send_viewport_cmd(ViewportCommand::Minimized(false));
                    ctx.send_viewport_cmd(ViewportCommand::Focus);
                }
                TrayAction::ToggleConnect => self.backend.send(BackendCmd::ToggleConnect),
                TrayAction::SwitchMode(m) => {
                    let mut s = snap.settings.clone();
                    s.connection.tunnel_mode = m;
                    snap.settings = s.clone();
                    self.backend.send(BackendCmd::SaveSettings(s));
                }
                TrayAction::ToggleWidget => {
                    let mut s = snap.settings.clone();
                    s.connection.mini_widget_enabled = !s.connection.mini_widget_enabled;
                    snap.settings = s.clone();
                    self.backend.send(BackendCmd::SaveSettings(s));
                }
                TrayAction::Quit => {
                    self.quitting = true;
                    self.backend.send(BackendCmd::Shutdown);
                    ctx.send_viewport_cmd(ViewportCommand::Close);
                }
            }
        }
    }

    fn render_nav(
        &mut self,
        ui: &mut egui::Ui,
        ctx: &egui::Context,
        p: &M3Palette,
        lang: UiLanguage,
        st: &SharedState,
        frosted: Option<&FrostedBg>,
        motion_scale: f32,
    ) {
        let ru = lang == UiLanguage::Ru;
        ui.vertical(|ui| {
            ui.add_space(6.0);
            ui.horizontal(|ui| {
                let (logo_r, _) = ui.allocate_exact_size(Vec2::splat(36.0), Sense::hover());
                draw_chumpy_logo(ui.painter(), logo_r, p);
                ui.add_space(2.0);
                ui.vertical(|ui| {
                    ui.label(RichText::new("Chumpy").size(16.0).strong().color(p.on_surface));
                    ui.label(
                        RichText::new("Xray · Rust")
                            .size(10.5)
                            .color(p.on_surface_subtle),
                    );
                });
            });
            ui.add_space(22.0);

            let items = [
                (Tab::Home, Icon::Home, if ru { "Главная" } else { "Home" }),
                (Tab::Servers, Icon::Globe, if ru { "Серверы" } else { "Servers" }),
                (Tab::Routing, Icon::Route, if ru { "Маршруты" } else { "Routing" }),
                (Tab::Stats, Icon::Stats, if ru { "Статистика" } else { "Stats" }),
                (Tab::Settings, Icon::Settings, if ru { "Настройки" } else { "Settings" }),
            ];
            for (t, icon, label) in items {
                let selected = self.tab == t;
                let sel_t = ctx.animate_bool_with_time(
                    egui::Id::unique(("nav_sel", t as u8)),
                    selected,
                    0.20 * motion_scale,
                );
                let idle_bg = Color32::TRANSPARENT;
                let active_bg = if frosted.is_some() {
                    p.nav_active.linear_multiply(0.92)
                } else {
                    p.nav_active
                };
                let (rect, resp) = ui.allocate_exact_size(Vec2::new(ui.available_width(), 42.0), Sense::click());
                let press_s = if resp.is_pointer_button_down_on() { 0.96 } else { 1.0 };
                let draw_rect = Rect::from_center_size(rect.center(), rect.size() * press_s);
                let base_bg = theme::lerp_color(idle_bg, active_bg, sel_t);
                let draw_bg = if resp.hovered() && !selected {
                    p.surface_low.linear_multiply(if frosted.is_some() { 0.65 } else { 1.0 })
                } else {
                    base_bg
                };
                let fg = theme::lerp_color(p.on_surface_muted, p.on_surface, sel_t);
                let icon_col = theme::lerp_color(p.on_surface_muted, p.primary, sel_t);
                ui.painter().rect_filled(draw_rect, CornerRadius::same(21), draw_bg);
                let icon_rect = Rect::from_center_size(
                    pos2(draw_rect.left() + 22.0, draw_rect.center().y),
                    Vec2::splat(17.0),
                );
                icons::paint(ui.painter(), icon_rect, icon, icon_col);
                ui.painter().text(
                    pos2(draw_rect.left() + 40.0, draw_rect.center().y),
                    Align2::LEFT_CENTER,
                    label,
                    FontId::proportional(13.5),
                    fg,
                );
                if resp.clicked() && self.tab != t {
                    self.tab = t;
                    self.tab_changed_at = ctx.input(|i| i.time);
                }
                ui.add_space(2.0);
            }

            ui.with_layout(Layout::bottom_up(Align::LEFT), |ui| {
                ui.add_space(4.0);
                let svc_text = match st.service_state {
                    ServiceInstallState::Running => {
                        if ru { "TUN-служба активна" } else { "TUN service running" }
                    }
                    ServiceInstallState::Stopped => {
                        if ru { "TUN-служба остановлена" } else { "TUN service stopped" }
                    }
                    ServiceInstallState::NotInstalled => {
                        if ru { "Портативный режим" } else { "Portable mode (UAC)" }
                    }
                };
                ui.horizontal(|ui| {
                    let dot_c = match st.service_state {
                        ServiceInstallState::Running => p.ping_good,
                        ServiceInstallState::Stopped => p.ping_mid,
                        ServiceInstallState::NotInstalled => p.on_surface_subtle,
                    };
                    let (dr, _) = ui.allocate_exact_size(Vec2::splat(8.0), Sense::hover());
                    ui.painter().circle_filled(dr.center(), 3.2, dot_c);
                    ui.label(RichText::new(svc_text).size(10.5).color(p.on_surface_subtle));
                });
                ui.add_space(6.0);
                let widget_on = st.settings.connection.mini_widget_enabled;
                let wlabel = if ru {
                    if widget_on { "Виджет: вкл" } else { "Мини-виджет" }
                } else if widget_on {
                    "Widget: on"
                } else {
                    "Mini-widget"
                };
                let (wrect, wresp) = ui.allocate_exact_size(Vec2::new(ui.available_width(), 36.0), Sense::click());
                let wbg = if widget_on {
                    p.selected_row
                } else if wresp.hovered() {
                    p.surface_high
                } else {
                    p.surface_low.linear_multiply(if frosted.is_some() { 0.72 } else { 1.0 })
                };
                let wfg = if widget_on { p.primary } else { p.on_surface_muted };
                ui.painter().rect_filled(wrect, CornerRadius::same(18), wbg);
                icons::paint(
                    ui.painter(),
                    Rect::from_center_size(pos2(wrect.left() + 19.0, wrect.center().y), Vec2::splat(15.0)),
                    Icon::Widget,
                    wfg,
                );
                ui.painter().text(
                    pos2(wrect.left() + 34.0, wrect.center().y),
                    Align2::LEFT_CENTER,
                    wlabel,
                    FontId::proportional(12.5),
                    if widget_on { p.on_surface } else { wfg },
                );
                if wresp.clicked() {
                    let mut s = st.settings.clone();
                    s.connection.mini_widget_enabled = !s.connection.mini_widget_enabled;
                    self.backend.send(BackendCmd::SaveSettings(s));
                }
            });
        });
    }

    fn render_home(
        &mut self,
        ui: &mut egui::Ui,
        ctx: &egui::Context,
        p: &M3Palette,
        st: &SharedState,
        frosted: Option<&FrostedBg>,
        motion_scale: f32,
    ) {
        let ru = st.settings.ui.language == UiLanguage::Ru;
        let up = st.tunnel_state == TunnelState::Up;
        let connecting = st.tunnel_state == TunnelState::Connecting;
        let busy = matches!(st.tunnel_state, TunnelState::Connecting | TunnelState::Disconnecting);
        let flag_style = st.settings.ui.flag_style;
        let card_fill = if frosted.is_some() { p.card_glass } else { p.surface };

        let selected_profile = st
            .settings
            .connection
            .selected_profile_id
            .as_deref()
            .and_then(|id| st.profiles.iter().find(|pr| pr.id == id));
        let selected_sub = selected_profile
            .and_then(|pr| pr.subscription_id.as_deref())
            .and_then(|sid| st.subscriptions.iter().find(|s| s.id == sid))
            .or_else(|| {
                st.subscriptions
                    .iter()
                    .find(|s| s.id == st.settings.connection.selected_subscription_id)
            });

        if up || connecting {
            ctx.request_repaint_after(std::time::Duration::from_millis(33));
        }

        let wide = ui.available_width() >= 760.0;
        let uptime_str = if let Some(since) = st.connected_at_ms.filter(|_| up) {
            let secs = ((now_millis() - since).max(0) / 1000) as u64;
            format!("{:02}:{:02}:{:02}", secs / 3600, (secs % 3600) / 60, secs % 60)
        } else {
            "00:00:00".to_string()
        };

        egui::ScrollArea::vertical().auto_shrink([false, false]).show(ui, |ui| {
            ui.add_space(10.0);
            ui.label(RichText::new("Chumpy").size(13.5).strong().color(p.primary));
            ui.label(
                RichText::new(time_of_day_greeting(ru))
                    .font(FontId::new(42.0, FontFamily::Name("display".into())))
                    .color(p.on_surface),
            );
            ui.add_space(12.0);

            // Row 1 chips: [● Status] (+ [⏱ Uptime] [Ping ms] when connected!)
            ui.horizontal_wrapped(|ui| {
                let (status_txt, status_col) = match st.tunnel_state {
                    TunnelState::Up => (if ru { "Подключено" } else { "Connected" }, p.ping_good),
                    TunnelState::Connecting => (if ru { "Подключение…" } else { "Connecting…" }, p.ping_mid),
                    TunnelState::Disconnecting => (if ru { "Отключение…" } else { "Disconnecting…" }, p.ping_mid),
                    TunnelState::Down => (if ru { "Не подключено" } else { "Disconnected" }, p.on_surface_muted),
                };
                p.chip_frame(p.chip_bg).show(ui, |ui| {
                    ui.horizontal(|ui| {
                        let (dr, _) = ui.allocate_exact_size(Vec2::splat(10.0), Sense::hover());
                        if up || connecting {
                            ui.painter().circle_filled(dr.center(), 4.2, if up { p.on_surface } else { status_col });
                        } else {
                            ui.painter().circle_stroke(dr.center(), 3.8, Stroke::new(1.5, p.on_surface_muted));
                        }
                        ui.label(RichText::new(status_txt).size(12.5).strong().color(p.on_surface));
                    });
                });

                if up {
                    p.chip_frame(p.chip_bg).show(ui, |ui| {
                        ui.horizontal(|ui| {
                            let (ir, _) = ui.allocate_exact_size(Vec2::splat(13.0), Sense::hover());
                            icons::paint(ui.painter(), ir, Icon::Clock, p.on_surface_muted);
                            ui.label(RichText::new(&uptime_str).size(12.5).color(p.on_surface));
                        });
                    });

                    let (ping_txt, ping_col) = format_ping_badge(st.telemetry.ping_ms, p, ru);
                    let ping_resp = p.chip_frame(p.chip_bg).show(ui, |ui| {
                        ui.label(RichText::new(ping_txt).size(12.5).strong().color(ping_col));
                    });
                    if ping_resp
                        .response
                        .interact(Sense::click())
                        .on_hover_text(if ru { "Перемерить пинг" } else { "Refresh ping" })
                        .clicked()
                    {
                        self.backend.send(BackendCmd::PingActive);
                    }
                }
            });

            ui.add_space(3.0);
            // Row 2 chips: speed (when UP) + compact [System Proxy | Native TUN]
            ui.horizontal_wrapped(|ui| {
                if up {
                    p.chip_frame(p.chip_bg).show(ui, |ui| {
                        let down = format_rate_bps(st.telemetry.down_bps);
                        let upload = format_rate_bps(st.telemetry.up_bps);
                        ui.horizontal(|ui| {
                            ui.label(RichText::new(format!("↓ {down}")).size(12.5).color(p.on_surface));
                            ui.label(RichText::new("·").size(12.5).color(p.on_surface_subtle));
                            ui.label(RichText::new(format!("↑ {upload}")).size(12.5).color(p.on_surface));
                        });
                    });
                }

                egui::Frame::new()
                    .fill(p.chip_bg)
                    .corner_radius(CornerRadius::same(14))
                    .stroke(Stroke::NONE)
                    .inner_margin(egui::Margin::same(3))
                    .show(ui, |ui| {
                        ui.horizontal(|ui| {
                            ui.spacing_mut().item_spacing.x = 2.0;
                            for (mode, lbl) in [
                                (TunnelMode::SystemProxy, "System Proxy"),
                                (TunnelMode::Tun, "Native TUN"),
                            ] {
                                let active = st.settings.connection.tunnel_mode == mode;
                                let btn = egui::Button::new(
                                    RichText::new(lbl)
                                        .size(12.0)
                                        .strong()
                                        .color(if active { p.on_primary } else { p.on_surface_muted }),
                                )
                                .fill(if active { p.primary } else { Color32::TRANSPARENT })
                                .stroke(Stroke::NONE)
                                .corner_radius(CornerRadius::same(11))
                                .min_size(Vec2::new(0.0, 26.0));
                                if ui.add(btn).clicked() {
                                    let mut s = st.settings.clone();
                                    s.connection.tunnel_mode = mode;
                                    self.backend.send(BackendCmd::SaveSettings(s));
                                }
                            }
                        });
                    });
            });

            ui.add_space(20.0);

            let draw_primary_col = |app: &mut ChampyApp, ui: &mut egui::Ui| {
                // Wide frosted server card (`border-radius: 26`, click -> Servers)
                let card_resp = draw_frosted_panel(ui, card_fill, 26, 16, frosted, |ui| {
                    ui.set_width(ui.available_width());
                    ui.horizontal(|ui| {
                        let cc = selected_profile.and_then(|pr| extract_country_code(&pr.remarks));
                        flags::draw_scalloped_flag_badge(
                            ui,
                            ctx,
                            &mut app.flag_cache,
                            flag_style,
                            "home_hero",
                            cc.as_deref(),
                            up,
                            48.0,
                            p.primary,
                            p.surface_high,
                            p.on_surface,
                            motion_scale,
                        );
                        ui.add_space(8.0);
                        ui.vertical(|ui| {
                            let src_name = selected_sub
                                .map(|s| format!("{} →", s.name))
                                .unwrap_or_else(|| if ru { "Вручную →".to_string() } else { "Manual →".to_string() });
                            ui.label(RichText::new(src_name).size(12.0).color(p.on_surface_muted));
                            if let Some(prof) = selected_profile {
                                flags::render_remark_with_emojis(
                                    ui,
                                    ctx,
                                    &mut app.flag_cache,
                                    &prof.remarks,
                                    16.5,
                                    true,
                                    p.on_surface,
                                );
                            } else {
                                ui.label(
                                    RichText::new(if ru { "Выберите сервер" } else { "Choose a server" })
                                        .size(16.0)
                                        .strong()
                                        .color(p.on_surface_muted),
                                );
                            }
                        });
                        ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                            let (cr, _) = ui.allocate_exact_size(Vec2::splat(18.0), Sense::hover());
                            icons::paint(ui.painter(), cr, Icon::ChevronRight, p.on_surface_muted);
                        });
                    });
                });
                if card_resp.response.interact(Sense::click()).clicked() {
                    app.tab = Tab::Servers;
                    app.tab_changed_at = ctx.input(|i| i.time);
                }

                ui.add_space(14.0);

                // Signature Chumpy wide pill connect button:
                // - Disconnected: dark translucent pill with flat horizontal bar + hover/press response!
                // - Connecting/Connected: `primary` pill with smooth animated sine wave!
                let clicked = draw_wavy_connect_button(
                    ui,
                    ctx,
                    p,
                    frosted,
                    st.tunnel_state,
                    busy,
                    ru,
                    motion_scale,
                );
                if clicked && !busy {
                    app.backend.send(BackendCmd::ToggleConnect);
                }

                if !st.xray_present || (st.settings.connection.tunnel_mode == TunnelMode::Tun && !st.wintun_present) {
                    ui.add_space(8.0);
                    ui.label(
                        RichText::new(if ru {
                            "Нет xray.exe / wintun.dll — запустите scripts/fetch-assets.ps1"
                        } else {
                            "Missing xray.exe / wintun.dll — run scripts/fetch-assets.ps1"
                        })
                        .size(11.5)
                        .color(p.ping_mid),
                    );
                }
            };

            let draw_side_col = |app: &mut ChampyApp, ui: &mut egui::Ui| {
                draw_frosted_panel(ui, card_fill, 26, 18, frosted, |ui| {
                    ui.set_width(ui.available_width());
                    if let Some(sub) = selected_sub {
                        let info = format_subscription_info(
                            sub.upload_bytes,
                            sub.download_bytes,
                            sub.total_bytes,
                            sub.expire_epoch_seconds,
                            now_epoch_seconds(),
                            st.settings.ui.language,
                        );
                        ui.horizontal(|ui| {
                            ui.vertical(|ui| {
                                ui.label(RichText::new(&sub.name).size(15.0).strong().color(p.on_surface));
                                if let Some(upd) = format_updated_hm(sub.last_updated_at, ru) {
                                    ui.label(RichText::new(upd).size(11.0).color(p.on_surface_subtle));
                                }
                            });
                            ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                                if let Some(days) = &info.days_label {
                                    ui.label(
                                        RichText::new(days)
                                            .size(20.0)
                                            .strong()
                                            .color(if info.is_expired { p.ping_bad } else { p.primary }),
                                    );
                                }
                            });
                        });
                        if let Some(traffic) = &info.traffic_label {
                            ui.add_space(6.0);
                            ui.label(RichText::new(traffic).size(12.5).color(p.on_surface_muted));
                        }
                        if let Some(progress) = info.progress {
                            let bar_col = if info.is_expired || progress < 0.25 {
                                p.ping_bad
                            } else if progress < 0.45 {
                                p.ping_mid
                            } else {
                                p.primary
                            };
                            ui.add_space(8.0);
                            draw_progress_bar(ui, progress, bar_col, p.surface_highest);
                        }
                    } else {
                        ui.label(
                            RichText::new(if ru { "Нет активной подписки" } else { "No active subscription" })
                                .size(13.5)
                                .color(p.on_surface_muted),
                        );
                        ui.add_space(6.0);
                        if tonal_chip_selectable(
                            ui,
                            p,
                            true,
                            if ru { "+ Импорт подписки" } else { "+ Import subscription" },
                        )
                        .clicked()
                        {
                            app.show_import_modal = true;
                        }
                    }
                });

                ui.add_space(12.0);
                draw_frosted_panel(ui, card_fill, 22, 14, frosted, |ui| {
                    ui.set_width(ui.available_width());
                    ui.horizontal(|ui| {
                        let (ir, _) = ui.allocate_exact_size(Vec2::splat(18.0), Sense::hover());
                        icons::paint(ui.painter(), ir, Icon::Widget, p.primary);
                        ui.vertical(|ui| {
                            ui.label(
                                RichText::new(if ru { "Мини-виджет" } else { "Mini-widget" })
                                    .size(13.0)
                                    .strong()
                                    .color(p.on_surface),
                            );
                            ui.label(
                                RichText::new(if ru { "Поверх всех окон · скорость и пинг" } else { "Always on top · speed & ping" })
                                    .size(10.5)
                                    .color(p.on_surface_subtle),
                            );
                        });
                        ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                            let on = st.settings.connection.mini_widget_enabled;
                            if toggle_icon_btn(ui, p, on, Icon::Widget, if ru { "Мини-виджет" } else { "Mini-widget" }).clicked() {
                                let mut s = st.settings.clone();
                                s.connection.mini_widget_enabled = !on;
                                app.backend.send(BackendCmd::SaveSettings(s));
                            }
                        });
                    });
                });
            };

            if wide {
                let total_w = ui.available_width();
                let left_w = (total_w * 0.60).floor();
                let right_w = (total_w - left_w - 14.0).max(220.0);
                ui.horizontal(|ui| {
                    ui.allocate_ui_with_layout(Vec2::new(left_w, 0.0), Layout::top_down(Align::LEFT), |ui| {
                        draw_primary_col(self, ui);
                    });
                    ui.add_space(6.0);
                    ui.allocate_ui_with_layout(Vec2::new(right_w, 0.0), Layout::top_down(Align::LEFT), |ui| {
                        draw_side_col(self, ui);
                    });
                });
            } else {
                draw_primary_col(self, ui);
                ui.add_space(14.0);
                draw_side_col(self, ui);
            }
            ui.add_space(28.0);
        });
    }

    fn render_servers(
        &mut self,
        ui: &mut egui::Ui,
        ctx: &egui::Context,
        p: &M3Palette,
        st: &SharedState,
        frosted: Option<&FrostedBg>,
        motion_scale: f32,
    ) {
        let ru = st.settings.ui.language == UiLanguage::Ru;
        let unmerged = st.settings.connection.unmerge_configs;
        let flag_style = st.settings.ui.flag_style;
        let card_fill = if frosted.is_some() { p.card_glass } else { p.surface };
        let selected_sub_id = st.settings.connection.selected_subscription_id.clone();

        let sub_names: HashMap<String, String> = {
            let mut m = HashMap::new();
            m.insert(
                STANDALONE_SUBSCRIPTION_ID.to_string(),
                if ru { "Вручную" } else { "Manual" }.to_string(),
            );
            for s in &st.subscriptions {
                m.insert(s.id.clone(), s.name.clone());
            }
            m
        };
        let active_sub = st.subscriptions.iter().find(|s| s.id == selected_sub_id);

        // 1. Top subscription hero card
        draw_frosted_panel(ui, card_fill, 26, 16, frosted, |ui| {
            ui.set_width(ui.available_width());
            ui.horizontal(|ui| {
                ui.vertical(|ui| {
                    ui.spacing_mut().item_spacing.y = 6.0;
                    if icon_square_btn(
                        ui,
                        Icon::Plus,
                        p.surface_high,
                        p.surface_highest,
                        p.on_surface,
                        36.0,
                        if ru { "Импорт / добавить подписку" } else { "Import subscription" },
                    )
                    .clicked()
                    {
                        self.show_import_modal = true;
                    }
                    let can_refresh = !unmerged && selected_sub_id != STANDALONE_SUBSCRIPTION_ID;
                    let is_refreshing = st.refreshing_sub_id.as_deref() == Some(selected_sub_id.as_str()) || st.is_pinging;
                    let (rrect, rresp) = ui.allocate_exact_size(Vec2::splat(36.0), Sense::click());
                    let rps = if rresp.is_pointer_button_down_on() { 0.92 } else { 1.0 };
                    let rdraw = Rect::from_center_size(rrect.center(), rrect.size() * rps);
                    let rbg = if rresp.hovered() && can_refresh {
                        p.selected_row_hover
                    } else if can_refresh {
                        p.selected_row
                    } else {
                        p.surface_high
                    };
                    let rfg = if can_refresh { p.primary } else { p.on_surface_subtle };
                    ui.painter().rect_filled(rdraw, CornerRadius::same(12), rbg);
                    let spin_angle = if is_refreshing {
                        ctx.request_repaint_after(std::time::Duration::from_millis(33));
                        (ctx.input(|i| i.time) as f32) * (std::f32::consts::TAU / (0.9 * motion_scale))
                    } else {
                        0.0
                    };
                    icons::paint_rotated(
                        ui.painter(),
                        Rect::from_center_size(rdraw.center(), Vec2::splat(18.0)),
                        Icon::Refresh,
                        rfg,
                        spin_angle,
                    );
                    if rresp
                        .on_hover_text(if ru { "Обновить подписку" } else { "Refresh subscription" })
                        .clicked()
                        && can_refresh
                        && st.refreshing_sub_id.is_none()
                    {
                        self.backend.send(BackendCmd::RefreshSubscription(selected_sub_id.clone()));
                    }
                });

                ui.add_space(6.0);
                ui.vertical(|ui| {
                    ui.horizontal_wrapped(|ui| {
                        let cur_label = if unmerged {
                            if ru { "Все подписки (#DIR)" } else { "All subscriptions (#DIR)" }.to_string()
                        } else {
                            sub_names.get(&selected_sub_id).cloned().unwrap_or_else(|| "—".to_string())
                        };
                        if !unmerged {
                            egui::ComboBox::from_id_salt("sub_picker_hero")
                                .selected_text(RichText::new(&cur_label).size(15.5).strong())
                                .show_ui(ui, |ui| {
                                    let mut pick = selected_sub_id.clone();
                                    ui.selectable_value(&mut pick, STANDALONE_SUBSCRIPTION_ID.to_string(), if ru { "Вручную" } else { "Manual" });
                                    for sub in &st.subscriptions {
                                        ui.selectable_value(&mut pick, sub.id.clone(), &sub.name);
                                    }
                                    if pick != selected_sub_id {
                                        let mut s = st.settings.clone();
                                        s.connection.selected_subscription_id = pick;
                                        self.backend.send(BackendCmd::SaveSettings(s));
                                    }
                                });
                        } else {
                            ui.label(RichText::new(cur_label).size(15.5).strong().color(p.on_surface));
                        }

                        if !unmerged && selected_sub_id != STANDALONE_SUBSCRIPTION_ID {
                            if icon_square_btn(
                                ui,
                                Icon::Trash,
                                Color32::TRANSPARENT,
                                p.surface_high,
                                p.ping_bad,
                                28.0,
                                if ru { "Удалить подписку" } else { "Delete subscription" },
                            )
                            .clicked()
                            {
                                self.backend.send(BackendCmd::DeleteSubscription(selected_sub_id.clone()));
                            }
                        }
                    });

                    if let Some(sub) = active_sub.filter(|_| !unmerged) {
                        let info = format_subscription_info(
                            sub.upload_bytes,
                            sub.download_bytes,
                            sub.total_bytes,
                            sub.expire_epoch_seconds,
                            now_epoch_seconds(),
                            st.settings.ui.language,
                        );
                        if let Some(progress) = info.progress {
                            ui.add_space(4.0);
                            draw_progress_bar(ui, progress, if info.is_expired { p.ping_bad } else { p.primary }, p.surface_highest);
                        }
                        ui.add_space(4.0);
                        ui.horizontal_wrapped(|ui| {
                            if let Some(upd) = format_updated_hm(sub.last_updated_at, ru) {
                                ui.label(RichText::new(upd).size(11.5).color(p.on_surface_subtle));
                            }
                            if let Some(days) = &info.days_label {
                                ui.label(RichText::new("·").size(11.5).color(p.on_surface_subtle));
                                ui.label(
                                    RichText::new(days)
                                        .size(12.0)
                                        .strong()
                                        .color(if info.is_expired { p.ping_bad } else { p.primary }),
                                );
                            }
                            if let Some(traffic) = &info.traffic_label {
                                ui.label(RichText::new("·").size(11.5).color(p.on_surface_subtle));
                                ui.label(RichText::new(traffic).size(11.5).color(p.on_surface_muted));
                            }
                        });
                    } else if unmerged {
                        ui.label(
                            RichText::new(if ru {
                                "Все конфиги без дедупликации с бейджами источников"
                            } else {
                                "All configs across every subscription with source badges"
                            })
                            .size(11.5)
                            .color(p.on_surface_muted),
                        );
                    }
                });
            });
        });

        let scope_rows: Vec<Profile> = if unmerged {
            st.profiles.clone()
        } else {
            st.profiles
                .iter()
                .filter(|pr| {
                    let sid = pr.subscription_id.as_deref().unwrap_or(STANDALONE_SUBSCRIPTION_ID);
                    sid == selected_sub_id
                })
                .cloned()
                .collect()
        };

        let mut visible = filter_and_sort_profiles(
            &scope_rows,
            unmerged,
            st.settings.connection.hide_duplicate_profiles,
            st.settings.connection.selected_profile_id.as_deref(),
            st.settings.connection.servers_sort,
        );

        let q = self.search_query.trim().to_ascii_lowercase();
        let mask = st.settings.ui.mask_addresses;
        visible.retain(|pr| {
            if !self.protocol_filter.is_empty() && pr.profile_type.label() != self.protocol_filter {
                return false;
            }
            if self.alive_only && pr.test_delay_ms.unwrap_or(-1) < 0 {
                return false;
            }
            if q.is_empty() {
                return true;
            }
            let src = sub_names
                .get(pr.subscription_id.as_deref().unwrap_or(STANDALONE_SUBSCRIPTION_ID))
                .map(String::as_str)
                .unwrap_or("");
            pr.remarks.to_lowercase().contains(&q)
                || pr.profile_type.label().contains(&q)
                || (!mask && pr.server.to_lowercase().contains(&q))
                || (unmerged && src.to_lowercase().contains(&q))
        });

        ui.add_space(10.0);

        // 2. Compact wrapping toolbar (zero horizontal clipping at 880px!)
        ui.horizontal_wrapped(|ui| {
            ui.spacing_mut().item_spacing = vec2(8.0, 8.0);
            p.chip_frame(card_fill).show(ui, |ui| {
                ui.horizontal(|ui| {
                    let (ir, _) = ui.allocate_exact_size(Vec2::splat(13.0), Sense::hover());
                    icons::paint(ui.painter(), ir, Icon::Globe, p.on_surface_muted);
                    ui.label(
                        RichText::new(format!("{}: {}", if ru { "Серверов" } else { "Servers" }, visible.len()))
                            .size(12.0)
                            .strong()
                            .color(p.on_surface),
                    );
                });
            });

            let dir_bg = if unmerged { p.primary } else { card_fill };
            let dir_fg = if unmerged { p.on_primary } else { p.on_surface };
            let dir_resp = egui::Frame::new()
                .fill(dir_bg)
                .corner_radius(CornerRadius::same(14))
                .stroke(Stroke::NONE)
                .inner_margin(egui::Margin::symmetric(10, 7))
                .show(ui, |ui| {
                    ui.horizontal(|ui| {
                        ui.spacing_mut().item_spacing.x = 5.0;
                        let (ir, _) = ui.allocate_exact_size(Vec2::splat(13.0), Sense::hover());
                        icons::paint(ui.painter(), ir, Icon::Unmerge, dir_fg);
                        ui.label(
                            RichText::new(if unmerged { "#DIR: ВКЛ" } else { "#DIR" })
                                .size(12.0)
                                .strong()
                                .color(dir_fg),
                        );
                    });
                })
                .response
                .interact(Sense::click())
                .on_hover_text(if ru {
                    "Разъединить все подписки в плоский список"
                } else {
                    "Unmerge all subscriptions into flat list"
                });
            if dir_resp.clicked() {
                let mut s = st.settings.clone();
                s.connection.unmerge_configs = !s.connection.unmerge_configs;
                self.backend.send(BackendCmd::SaveSettings(s));
            }

            let proto_lbl = if self.protocol_filter.is_empty() {
                if ru { "Протокол: Все" } else { "Proto: All" }.to_string()
            } else {
                format!("{}: {}", if ru { "Протокол" } else { "Proto" }, self.protocol_filter)
            };
            egui::ComboBox::from_id_salt("proto_filter_dd")
                .selected_text(RichText::new(proto_lbl).size(12.0))
                .show_ui(ui, |ui| {
                    for proto in ["", "vless", "vmess", "trojan", "ss", "hy2", "wireguard", "socks", "http"] {
                        let lbl = if proto.is_empty() { if ru { "Все" } else { "All" } } else { proto };
                        ui.selectable_value(&mut self.protocol_filter, proto.to_string(), lbl);
                    }
                });

            let alive_btn = egui::Button::new(
                RichText::new(if ru { "Только живые" } else { "Alive only" })
                    .size(12.0)
                    .color(if self.alive_only { p.on_primary } else { p.on_surface_muted }),
            )
            .fill(if self.alive_only { p.primary } else { card_fill })
            .stroke(Stroke::NONE)
            .corner_radius(CornerRadius::same(14))
            .min_size(Vec2::new(0.0, 32.0));
            if ui.add(alive_btn).clicked() {
                self.alive_only = !self.alive_only;
            }

            let sort_cur = st.settings.connection.servers_sort;
            let sort_lbl = match sort_cur {
                ServersSort::Order => if ru { "Порядок" } else { "Order" },
                ServersSort::Name => if ru { "Имя" } else { "Name" },
                ServersSort::Ping => if ru { "по Пингу" } else { "Ping" },
                ServersSort::LastUsed => if ru { "Недавние" } else { "Recent" },
            };
            p.chip_frame(card_fill).show(ui, |ui| {
                ui.horizontal(|ui| {
                    ui.spacing_mut().item_spacing.x = 4.0;
                    let (ir, _) = ui.allocate_exact_size(Vec2::splat(13.0), Sense::hover());
                    icons::paint(ui.painter(), ir, Icon::Sort, p.on_surface_muted);
                    egui::ComboBox::from_id_salt("sort_picker_dd")
                        .selected_text(RichText::new(sort_lbl).size(12.0))
                        .show_ui(ui, |ui| {
                            let mut next = sort_cur;
                            ui.selectable_value(&mut next, ServersSort::Order, if ru { "Порядок" } else { "Order" });
                            ui.selectable_value(&mut next, ServersSort::Name, if ru { "Имя" } else { "Name" });
                            ui.selectable_value(&mut next, ServersSort::Ping, if ru { "По пингу" } else { "Ping" });
                            ui.selectable_value(&mut next, ServersSort::LastUsed, if ru { "Недавние" } else { "Recent" });
                            if next != sort_cur {
                                let mut s = st.settings.clone();
                                s.connection.servers_sort = next;
                                self.backend.send(BackendCmd::SaveSettings(s));
                            }
                        });
                });
            });

            let search_active = self.search_expanded || !self.search_query.is_empty();
            if icon_square_btn(
                ui,
                Icon::Search,
                if search_active { p.selected_row } else { card_fill },
                p.surface_high,
                if search_active { p.primary } else { p.on_surface_muted },
                32.0,
                if ru { "Поиск" } else { "Search" },
            )
            .clicked()
            {
                self.search_expanded = !self.search_expanded;
            }

            let visible_ids: Vec<String> = visible.iter().map(|pr| pr.id.clone()).collect();
            let ping_lbl = if st.is_pinging {
                if ru { "Пинг…" } else { "Pinging…" }
            } else if ru {
                "Пропинговать все"
            } else {
                "Ping all"
            };
            let ping_btn = egui::Button::new(RichText::new(ping_lbl).size(12.0).strong().color(p.on_surface))
                .fill(p.surface_high)
                .stroke(Stroke::NONE)
                .corner_radius(CornerRadius::same(14))
                .min_size(Vec2::new(0.0, 32.0));
            if ui.add_enabled(!st.is_pinging && !visible_ids.is_empty(), ping_btn).clicked() {
                self.backend.send(BackendCmd::PingAllVisible(visible_ids));
            }
        });

        if self.search_expanded || !self.search_query.is_empty() {
            ui.add_space(6.0);
            draw_frosted_panel(ui, card_fill, 16, 8, frosted, |ui| {
                ui.set_width(ui.available_width());
                ui.add(
                    egui::TextEdit::singleline(&mut self.search_query)
                        .hint_text(if ru { "Поиск по имени, протоколу или источнику…" } else { "Search name, protocol, or source…" })
                        .frame(egui::Frame::NONE)
                        .desired_width(ui.available_width()),
                );
            });
        }

        ui.add_space(10.0);

        // 3. M3 Expressive segmented server list (`gap: 3px`)
        let count = visible.len();
        let row_height = if st.settings.ui.compact_server_list { 54.0 } else { 68.0 };
        let selected_id = st.settings.connection.selected_profile_id.clone();

        egui::ScrollArea::vertical()
            .auto_shrink([false, false])
            .show_rows(ui, row_height, count, |ui, range| {
                ui.spacing_mut().item_spacing.y = 3.0;
                for idx in range {
                    let prof = &visible[idx];
                    let is_sel = selected_id.as_deref() == Some(prof.id.as_str());
                    let sel_t = ctx.animate_bool_with_time(
                        egui::Id::unique(("srv_sel_morph", prof.id.as_str())),
                        is_sel,
                        0.22 * motion_scale,
                    );
                    let is_first = idx == 0;
                    let is_last = idx + 1 == count;
                    let lerp_r = |a: f32, b: f32| (a + (b - a) * sel_t).round() as u8;
                    let radius = CornerRadius {
                        nw: lerp_r(if is_first { 24.0 } else { 6.0 }, 22.0),
                        ne: lerp_r(if is_first { 24.0 } else { 6.0 }, 22.0),
                        sw: lerp_r(if is_last { 24.0 } else { 6.0 }, 22.0),
                        se: lerp_r(if is_last { 24.0 } else { 6.0 }, 22.0),
                    };
                    let bg = theme::lerp_color(card_fill, p.selected_row, sel_t);
                    let fg = p.on_surface;
                    let sub_fg = if is_sel { p.on_surface.linear_multiply(0.82) } else { p.on_surface_muted };
                    let cc = extract_country_code(&prof.remarks);

                    if is_sel && !is_first {
                        ui.add_space(2.0);
                    }
                    let resp = draw_frosted_panel_radius(
                        ui,
                        bg,
                        radius,
                        egui::Margin::symmetric(14, 9),
                        if sel_t > 0.5 { None } else { frosted },
                        |ui| {
                            ui.set_min_height(row_height - 22.0);
                            ui.horizontal(|ui| {
                                flags::draw_scalloped_flag_badge(
                                    ui,
                                    ctx,
                                    &mut self.flag_cache,
                                    flag_style,
                                    &prof.id,
                                    cc.as_deref(),
                                    is_sel,
                                    42.0,
                                    p.primary,
                                    p.surface_high,
                                    p.on_surface,
                                    motion_scale,
                                );
                                ui.add_space(6.0);
                                ui.vertical(|ui| {
                                    ui.horizontal(|ui| {
                                        flags::render_remark_with_emojis(
                                            ui,
                                            ctx,
                                            &mut self.flag_cache,
                                            &prof.remarks,
                                            14.0,
                                            true,
                                            fg,
                                        );
                                        if unmerged {
                                            let badge = sub_names
                                                .get(prof.subscription_id.as_deref().unwrap_or(STANDALONE_SUBSCRIPTION_ID))
                                                .cloned()
                                                .unwrap_or_default();
                                            egui::Frame::new()
                                                .fill(if is_sel { p.primary.linear_multiply(0.24) } else { p.surface_high })
                                                .corner_radius(CornerRadius::same(7))
                                                .stroke(Stroke::NONE)
                                                .inner_margin(egui::Margin::symmetric(6, 2))
                                                .show(ui, |ui| {
                                                    ui.label(RichText::new(badge).size(10.0).color(if is_sel { p.on_surface } else { p.on_surface_muted }));
                                                });
                                        }
                                    });
                                    if !st.settings.ui.compact_server_list {
                                        let subtitle = if mask {
                                            prof.profile_type.label().to_string()
                                        } else {
                                            format!("{} · {}:{}", prof.profile_type.label(), prof.server, prof.server_port)
                                        };
                                        ui.label(RichText::new(subtitle).size(11.5).color(sub_fg));
                                    }
                                });
                                ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                                    if icon_square_btn(ui, Icon::Trash, Color32::TRANSPARENT, p.surface_highest, p.on_surface_subtle, 26.0, if ru { "Удалить" } else { "Delete" }).clicked() {
                                        self.backend.send(BackendCmd::DeleteProfile(prof.id.clone()));
                                    }
                                    if icon_square_btn(
                                        ui,
                                        Icon::Star(prof.pinned),
                                        Color32::TRANSPARENT,
                                        p.surface_highest,
                                        if prof.pinned { p.ping_mid } else { p.on_surface_subtle },
                                        26.0,
                                        if ru { "Закрепить" } else { "Pin" },
                                    )
                                    .clicked()
                                    {
                                        self.backend.send(BackendCmd::TogglePinProfile(prof.id.clone(), !prof.pinned));
                                    }
                                    if icon_square_btn(ui, Icon::Bolt, Color32::TRANSPARENT, p.surface_highest, p.primary, 26.0, "Ping").clicked() {
                                        self.backend.send(BackendCmd::PingSingle(prof.id.clone()));
                                    }
                                    let p_val = if st.pinging_ids.contains(&prof.id) {
                                        Some(PING_MEASURING)
                                    } else {
                                        prof.test_delay_ms
                                    };
                                    let (ptxt, pcol) = format_ping_badge(p_val, p, ru);
                                    ui.label(RichText::new(ptxt).size(12.0).strong().color(pcol));
                                    let (dr, _) = ui.allocate_exact_size(Vec2::splat(8.0), Sense::hover());
                                    ui.painter().circle_filled(dr.center(), 3.4, pcol);
                                });
                            });
                        },
                    );
                    if resp.response.interact(Sense::click()).clicked() {
                        self.backend.send(BackendCmd::SelectProfile(prof.id.clone()));
                    }
                    if is_sel && !is_last {
                        ui.add_space(2.0);
                    }
                }
                ui.add_space(28.0);
            });
    }

    fn render_routing(
        &mut self,
        ui: &mut egui::Ui,
        p: &M3Palette,
        st: &SharedState,
        frosted: Option<&FrostedBg>,
    ) {
        let ru = st.settings.ui.language == UiLanguage::Ru;
        let card_fill = if frosted.is_some() { p.card_glass } else { p.surface };
        let mut s = st.settings.clone();
        let mut changed = false;

        egui::ScrollArea::vertical().auto_shrink([false, false]).show(ui, |ui| {
            draw_frosted_panel(ui, card_fill, 24, 18, frosted, |ui| {
                ui.set_width(ui.available_width());
                ui.label(RichText::new(if ru { "Режим маршрутизации" } else { "Routing mode" }).size(15.0).strong());
                ui.add_space(8.0);
                ui.horizontal_wrapped(|ui| {
                    ui.spacing_mut().item_spacing = vec2(6.0, 6.0);
                    for mode in RoutingMode::ALL {
                        let lbl = if ru { mode.label_ru() } else { mode.label_en() };
                        if tonal_chip_selectable(ui, p, s.connection.routing_mode == *mode, lbl).clicked() {
                            s.connection.routing_mode = *mode;
                            changed = true;
                        }
                    }
                });
                ui.add_space(10.0);
                toggle_row_inline(ui, p, if ru { "Обходить LAN (geoip:private / <local>)" } else { "Bypass LAN" }, &mut s.connection.bypass_lan, Icon::Wifi, &mut changed);
                ui.add_space(4.0);
                toggle_row_inline(ui, p, if ru { "Блокировать UDP 443 (QUIC → TCP sniffing)" } else { "Block UDP 443 (QUIC)" }, &mut s.connection.block_udp_443, Icon::Ban, &mut changed);
            });

            ui.add_space(14.0);
            draw_frosted_panel(ui, card_fill, 24, 18, frosted, |ui| {
                ui.set_width(ui.available_width());
                ui.label(RichText::new(if ru { "Native TUN и защита от утечек DNS (WFP)" } else { "Native TUN & DNS leak protection (WFP)" }).size(15.0).strong());
                ui.add_space(8.0);
                toggle_row_inline(ui, p, if ru { "Маршрутизировать IPv6 (::/0)" } else { "Route IPv6 (::/0)" }, &mut s.connection.tun_ipv6, Icon::Globe, &mut changed);
                if st.ipv6_disabled_in_registry {
                    ui.label(
                        RichText::new(if ru {
                            "Обнаружен DisabledComponents & 0x10 в реестре — маршрут ::/0 автоматически пропускается."
                        } else {
                            "Registry DisabledComponents & 0x10 detected — ::/0 route automatically skipped."
                        })
                        .size(11.5)
                        .color(p.ping_mid),
                    );
                }
                ui.add_space(8.0);
                ui.horizontal_wrapped(|ui| {
                    ui.spacing_mut().item_spacing = vec2(6.0, 6.0);
                    ui.label(RichText::new("WFP:").color(p.on_surface_muted));
                    for (preset, lbl) in [
                        (WfpLeakPreset::Off, "Off"),
                        (WfpLeakPreset::DnsAndMisconfig, "dns + misconfigtun"),
                        (WfpLeakPreset::AllExceptLan, "allexceptlan + misconfigtun"),
                    ] {
                        if tonal_chip_selectable(ui, p, s.connection.wfp_leak_preset == preset, lbl).clicked() {
                            s.connection.wfp_leak_preset = preset;
                            changed = true;
                        }
                    }
                });
            });

            ui.add_space(14.0);
            draw_frosted_panel(ui, card_fill, 24, 18, frosted, |ui| {
                ui.set_width(ui.available_width());
                ui.label(RichText::new(if ru { "Split-tunneling по процессам Windows" } else { "Per-process split tunneling (Windows)" }).size(15.0).strong());
                ui.add_space(6.0);
                ui.horizontal_wrapped(|ui| {
                    ui.spacing_mut().item_spacing = vec2(6.0, 6.0);
                    for (m, lbl) in [
                        (ProcessSplitMode::Off, if ru { "Выкл" } else { "Off" }),
                        (ProcessSplitMode::BypassListed, if ru { "Обходить список" } else { "Bypass listed" }),
                        (ProcessSplitMode::ProxyOnlyListed, if ru { "Только список" } else { "Only listed" }),
                    ] {
                        if tonal_chip_selectable(ui, p, s.connection.process_split_mode == m, lbl).clicked() {
                            s.connection.process_split_mode = m;
                            changed = true;
                        }
                    }
                });
                ui.add_space(8.0);
                ui.horizontal_wrapped(|ui| {
                    ui.add(
                        egui::TextEdit::singleline(&mut self.new_proc_entry)
                            .hint_text("chrome.exe / C:/Path/App.exe / folder/")
                            .desired_width(240.0),
                    );
                    if ui.button(if ru { "Добавить" } else { "Add" }).clicked() && !self.new_proc_entry.trim().is_empty() {
                        s.connection.process_list.push(self.new_proc_entry.trim().to_string());
                        self.new_proc_entry.clear();
                        changed = true;
                    }
                    if ui.button(if ru { "Выбрать .exe…" } else { "Browse .exe…" }).clicked() {
                        if let Some(path) = rfd::FileDialog::new().add_filter("Executable", &["exe"]).pick_file() {
                            s.connection.process_list.push(path.to_string_lossy().into_owned());
                            changed = true;
                        }
                    }
                });
                let mut remove_idx = None;
                for (i, entry) in s.connection.process_list.iter().enumerate() {
                    ui.horizontal(|ui| {
                        ui.label(entry);
                        if ui.small_button("×").clicked() {
                            remove_idx = Some(i);
                        }
                    });
                }
                if let Some(i) = remove_idx {
                    s.connection.process_list.remove(i);
                    changed = true;
                }
            });

            ui.add_space(14.0);
            draw_frosted_panel(ui, card_fill, 24, 18, frosted, |ui| {
                ui.set_width(ui.available_width());
                toggle_row_inline(
                    ui,
                    p,
                    if ru { "Пользовательские правила (эксклюзивно)" } else { "Custom routing (exclusive)" },
                    &mut s.connection.custom_routing.enabled,
                    Icon::Route,
                    &mut changed,
                );
                if s.connection.custom_routing.enabled {
                    ui.add_space(8.0);
                    render_rule_list(ui, "BLOCKED", &mut s.connection.custom_routing.blocked, &mut self.new_custom_block, &mut changed);
                    render_rule_list(ui, "DIRECT", &mut s.connection.custom_routing.direct, &mut self.new_custom_direct, &mut changed);
                    render_rule_list(ui, "PROXY", &mut s.connection.custom_routing.proxy, &mut self.new_custom_proxy, &mut changed);
                }
            });

            ui.add_space(28.0);
        });

        if changed {
            self.backend.send(BackendCmd::SaveSettings(s));
        }
    }

    fn render_settings(
        &mut self,
        ui: &mut egui::Ui,
        ctx: &egui::Context,
        p: &M3Palette,
        st: &SharedState,
        frosted: Option<&FrostedBg>,
        motion_scale: f32,
    ) {
        let ru = st.settings.ui.language == UiLanguage::Ru;
        let card_fill = if frosted.is_some() { p.card_glass } else { p.surface };

        // Top segmented Settings sub-tab bar: Интерфейс | Подключение | О приложении
        draw_frosted_panel(ui, card_fill, 20, 6, frosted, |ui| {
            ui.horizontal(|ui| {
                ui.spacing_mut().item_spacing.x = 6.0;
                for (sub, icon, lbl) in [
                    (SettingsSubTab::Appearance, Icon::Settings, if ru { "Интерфейс" } else { "Appearance" }),
                    (SettingsSubTab::Connection, Icon::Network, if ru { "Подключение" } else { "Connection" }),
                    (SettingsSubTab::About, Icon::Info, if ru { "О приложении" } else { "About" }),
                ] {
                    let sel = self.settings_sub == sub;
                    let (rect, resp) = ui.allocate_exact_size(Vec2::new(148.0, 34.0), Sense::click());
                    let bg = if sel { p.primary } else if resp.hovered() { p.surface_high } else { Color32::TRANSPARENT };
                    let fg = if sel { p.on_primary } else { p.on_surface_muted };
                    ui.painter().rect_filled(rect, CornerRadius::same(14), bg);
                    icons::paint(
                        ui.painter(),
                        Rect::from_center_size(pos2(rect.left() + 20.0, rect.center().y), Vec2::splat(15.0)),
                        icon,
                        fg,
                    );
                    ui.painter().text(
                        pos2(rect.left() + 34.0, rect.center().y),
                        Align2::LEFT_CENTER,
                        lbl,
                        FontId::proportional(13.0),
                        fg,
                    );
                    if resp.clicked() && self.settings_sub != sub {
                        self.settings_sub = sub;
                        self.settings_sub_changed_at = ctx.input(|i| i.time);
                    }
                }
            });
        });

        ui.add_space(12.0);
        let sub_t = (((ctx.input(|i| i.time) - self.settings_sub_changed_at) / (0.19 * motion_scale as f64)) as f32).clamp(0.0, 1.0);
        if sub_t < 1.0 {
            ctx.request_repaint_after(std::time::Duration::from_millis(16));
        }
        let sub_ease = 1.0 - (1.0 - sub_t).powi(3);
        let mut s = st.settings.clone();
        let mut changed = false;

        ui.scope(|ui| {
            ui.set_opacity(sub_t.powf(0.75));
            ui.add_space((1.0 - sub_ease) * 10.0);
            match self.settings_sub {
                SettingsSubTab::Appearance => {
                    self.render_settings_appearance(ui, p, &mut s, &mut changed, ru, card_fill, frosted);
                }
                SettingsSubTab::Connection => {
                    self.render_settings_connection(ui, ctx, p, st, &mut s, &mut changed, ru, card_fill, frosted, motion_scale);
                }
                SettingsSubTab::About => {
                    self.render_settings_about(ui, ctx, p, st, &mut s, &mut changed, ru, card_fill, frosted);
                }
            }
        });

        if changed {
            self.backend.send(BackendCmd::SaveSettings(s));
        }
    }

    #[allow(clippy::too_many_arguments)]
    fn render_settings_appearance(
        &mut self,
        ui: &mut egui::Ui,
        p: &M3Palette,
        s: &mut AppSettings,
        changed: &mut bool,
        ru: bool,
        card_fill: Color32,
        frosted: Option<&FrostedBg>,
    ) {
        egui::ScrollArea::vertical().auto_shrink([false, false]).show(ui, |ui| {
            ui.spacing_mut().item_spacing.y = 3.0;

            // Colors card (System / Light / Dark + AMOLED)
            seg_panel(ui, card_fill, true, false, frosted, |ui| {
                ui.set_width(ui.available_width());
                ui.horizontal(|ui| {
                    ui.label(RichText::new(if ru { "Цвета" } else { "Colors" }).size(14.5).strong().color(p.on_surface));
                    ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                        ui.spacing_mut().item_spacing.x = 6.0;
                        let is_dark = s.ui.theme_mode == ThemeMode::Dark || s.ui.amoled;
                        if toggle_icon_btn(ui, p, is_dark, Icon::Moon, if ru { "Тёмная тема" } else { "Dark theme" }).clicked() {
                            s.ui.theme_mode = ThemeMode::Dark;
                            *changed = true;
                        }
                        if toggle_icon_btn(ui, p, s.ui.theme_mode == ThemeMode::Light && !s.ui.amoled, Icon::Sun, if ru { "Светлая тема" } else { "Light theme" }).clicked() {
                            s.ui.theme_mode = ThemeMode::Light;
                            s.ui.amoled = false;
                            *changed = true;
                        }
                        if toggle_icon_btn(ui, p, s.ui.theme_mode == ThemeMode::System && !s.ui.amoled, Icon::Settings, if ru { "Как в Windows" } else { "System theme" }).clicked() {
                            s.ui.theme_mode = ThemeMode::System;
                            s.ui.amoled = false;
                            *changed = true;
                        }
                    });
                });
            });

            // Circular accent swatches row (matching Chumpy screenshot!)
            seg_panel(ui, card_fill, false, true, frosted, |ui| {
                ui.set_width(ui.available_width());
                ui.horizontal_wrapped(|ui| {
                    ui.spacing_mut().item_spacing = vec2(8.0, 8.0);
                    for acc in Accent::PRESETS {
                        let selected = s.ui.accent == *acc;
                        let dot_col = match acc {
                            Accent::Mono => Color32::from_rgb(0x46, 0x46, 0x46),
                            Accent::Rainbow => Color32::from_rgb(0xE0, 0x86, 0xB8),
                            Accent::Adaptive => Color32::from_rgb(0x64, 0x9C, 0xE8),
                            other => theme::oklch_color(0.62, 0.12, other.oklch_hue(), 255),
                        };
                        let (r, resp) = ui.allocate_exact_size(Vec2::splat(34.0), Sense::click());
                        if selected {
                            ui.painter().circle_stroke(r.center(), 15.5, Stroke::new(2.2, p.primary));
                            ui.painter().circle_filled(r.center(), 11.5, dot_col);
                        } else {
                            ui.painter().circle_filled(r.center(), 13.0, dot_col);
                        }
                        if resp.on_hover_text(acc.label(ru)).clicked() {
                            s.ui.accent = *acc;
                            *changed = true;
                        }
                    }
                    let amoled_btn = tonal_chip_selectable(ui, p, s.ui.amoled, "AMOLED");
                    if amoled_btn.clicked() {
                        s.ui.amoled = !s.ui.amoled;
                        if s.ui.amoled {
                            s.ui.theme_mode = ThemeMode::Dark;
                        }
                        *changed = true;
                    }
                });
                if s.ui.accent == Accent::Custom {
                    ui.add_space(6.0);
                    ui.horizontal(|ui| {
                        ui.label("Hex:");
                        if ui.text_edit_singleline(&mut s.ui.custom_accent_hex).changed() {
                            *changed = true;
                        }
                    });
                }
            });

            ui.add_space(12.0);

            // Wallpaper card
            seg_panel(ui, card_fill, true, true, frosted, |ui| {
                ui.set_width(ui.available_width());
                ui.horizontal(|ui| {
                    ui.vertical(|ui| {
                        ui.label(RichText::new(if ru { "Обои" } else { "Wallpaper" }).size(14.5).strong().color(p.on_surface));
                        ui.label(
                            RichText::new(if ru { "Фон позади приложения" } else { "Background behind the app" })
                                .size(11.5)
                                .color(p.on_surface_muted),
                        );
                    });
                    ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                        ui.spacing_mut().item_spacing.x = 6.0;
                        if s.ui.wallpaper_path.is_some()
                            && icon_square_btn(ui, Icon::Trash, p.surface_high, p.surface_highest, p.ping_bad, 38.0, if ru { "Убрать обои" } else { "Clear wallpaper" }).clicked()
                        {
                            s.ui.wallpaper_path = None;
                            *changed = true;
                        }
                        if icon_square_btn(ui, Icon::Image, p.selected_row, p.selected_row_hover, p.primary, 38.0, if ru { "Выбрать изображение…" } else { "Choose image…" }).clicked() {
                            if let Some(path) = rfd::FileDialog::new()
                                .add_filter("Images", &["png", "jpg", "jpeg", "webp"])
                                .pick_file()
                            {
                                s.ui.wallpaper_path = Some(path.to_string_lossy().into_owned());
                                *changed = true;
                            }
                        }
                    });
                });
                if s.ui.wallpaper_path.is_some() {
                    ui.add_space(8.0);
                    ui.horizontal(|ui| {
                        ui.label(RichText::new(if ru { "Затемнение:" } else { "Scrim:" }).size(12.0).color(p.on_surface_muted));
                        if ui.add(egui::Slider::new(&mut s.ui.wallpaper_scrim, 0.25..=0.88)).changed() {
                            *changed = true;
                        }
                    });
                    ui.horizontal(|ui| {
                        ui.label(RichText::new(if ru { "Размытие:" } else { "Blur:" }).size(12.0).color(p.on_surface_muted));
                        if ui.add(egui::Slider::new(&mut s.ui.blur_strength, 2.0..=22.0)).changed() {
                            *changed = true;
                        }
                    });
                }
            });

            ui.add_space(12.0);

            // Segmented Appearance stack (Fonts, Flags, Toggles)
            seg_panel(ui, card_fill, true, false, frosted, |ui| {
                ui.set_width(ui.available_width());
                ui.horizontal(|ui| {
                    ui.vertical(|ui| {
                        ui.label(RichText::new(if ru { "Шрифты" } else { "Fonts" }).size(14.5).strong());
                        let fname = match s.ui.font_choice {
                            FontChoice::GoogleSans => "Google Sans",
                            FontChoice::Inter => "Inter",
                            FontChoice::System => if ru { "Системный" } else { "System" },
                        };
                        ui.label(RichText::new(fname).size(11.5).color(p.on_surface_muted));
                    });
                    ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                        ui.spacing_mut().item_spacing.x = 6.0;
                        if tonal_chip_selectable(ui, p, s.ui.font_choice == FontChoice::System, if ru { "Сист." } else { "Sys" }).clicked() {
                            s.ui.font_choice = FontChoice::System;
                            *changed = true;
                        }
                        if tonal_chip_selectable(ui, p, s.ui.font_choice == FontChoice::Inter, "Inter").clicked() {
                            s.ui.font_choice = FontChoice::Inter;
                            *changed = true;
                        }
                        if tonal_chip_selectable(ui, p, s.ui.font_choice == FontChoice::GoogleSans, "Google Sans").clicked() {
                            s.ui.font_choice = FontChoice::GoogleSans;
                            *changed = true;
                        }
                    });
                });
            });

            seg_panel(ui, card_fill, false, false, frosted, |ui| {
                ui.set_width(ui.available_width());
                ui.horizontal(|ui| {
                    ui.vertical(|ui| {
                        ui.label(RichText::new(if ru { "Стиль флагов" } else { "Flag style" }).size(14.5).strong());
                        let fl = match s.ui.flag_style {
                            FlagStyle::Twemoji => "Twemoji",
                            FlagStyle::Geometric => if ru { "Векторные" } else { "Geometric" },
                            FlagStyle::Text => if ru { "Код страны" } else { "ISO code" },
                        };
                        ui.label(RichText::new(fl).size(11.5).color(p.on_surface_muted));
                    });
                    ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                        ui.spacing_mut().item_spacing.x = 6.0;
                        if tonal_chip_selectable(ui, p, s.ui.flag_style == FlagStyle::Text, "ISO").clicked() {
                            s.ui.flag_style = FlagStyle::Text;
                            *changed = true;
                        }
                        if tonal_chip_selectable(ui, p, s.ui.flag_style == FlagStyle::Geometric, if ru { "Вектор" } else { "Vector" }).clicked() {
                            s.ui.flag_style = FlagStyle::Geometric;
                            *changed = true;
                        }
                        if tonal_chip_selectable(ui, p, s.ui.flag_style == FlagStyle::Twemoji, "Twemoji").clicked() {
                            s.ui.flag_style = FlagStyle::Twemoji;
                            *changed = true;
                        }
                    });
                });
            });

            seg_toggle_row(
                ui,
                card_fill,
                false,
                false,
                frosted,
                p,
                if ru { "Компактный список серверов" } else { "Compact server list" },
                if ru { "Карточки в одну строку: флаг, имя и пинг" } else { "One-line rows: flag, name, ping" },
                Icon::ListCompact,
                &mut s.ui.compact_server_list,
                changed,
            );
            seg_toggle_row(
                ui,
                card_fill,
                false,
                false,
                frosted,
                p,
                if ru { "Матовое стекло" } else { "Frosted glass" },
                if ru { "Размытие обоев под карточками и навигацией" } else { "Blur wallpaper under cards and sidebar" },
                Icon::Blur,
                &mut s.ui.frosted_glass,
                changed,
            );
            seg_toggle_row(
                ui,
                card_fill,
                false,
                false,
                frosted,
                p,
                if ru { "Скрывать адреса" } else { "Mask server addresses" },
                if ru { "IP-адреса и домены не показываются в списках" } else { "Hide IPs and domains in server list" },
                Icon::EyeOff,
                &mut s.ui.mask_addresses,
                changed,
            );
            seg_toggle_row(
                ui,
                card_fill,
                false,
                false,
                frosted,
                p,
                if ru { "Медленные анимации" } else { "Slow animations" },
                if ru { "Движения становятся плавнее" } else { "Smoother, slightly slower transitions" },
                Icon::Speed,
                &mut s.ui.slow_animations,
                changed,
            );
            seg_panel(ui, card_fill, false, true, frosted, |ui| {
                ui.set_width(ui.available_width());
                ui.horizontal(|ui| {
                    ui.label(RichText::new(if ru { "Язык интерфейса" } else { "Language" }).size(14.0).strong());
                    ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                        ui.spacing_mut().item_spacing.x = 6.0;
                        if tonal_chip_selectable(ui, p, s.ui.language == UiLanguage::En, "English").clicked() {
                            s.ui.language = UiLanguage::En;
                            *changed = true;
                        }
                        if tonal_chip_selectable(ui, p, s.ui.language == UiLanguage::Ru, "Русский").clicked() {
                            s.ui.language = UiLanguage::Ru;
                            *changed = true;
                        }
                    });
                });
            });

            ui.add_space(28.0);
        });
    }

    #[allow(clippy::too_many_arguments)]
    fn render_settings_connection(
        &mut self,
        ui: &mut egui::Ui,
        ctx: &egui::Context,
        p: &M3Palette,
        st: &SharedState,
        s: &mut AppSettings,
        changed: &mut bool,
        ru: bool,
        card_fill: Color32,
        frosted: Option<&FrostedBg>,
        motion_scale: f32,
    ) {
        if !self.ports_synced {
            self.http_port_buf = s.connection.http_port.to_string();
            self.socks_port_buf = s.connection.socks_port.to_string();
            self.ports_synced = true;
        }

        egui::ScrollArea::vertical().auto_shrink([false, false]).show(ui, |ui| {
            // Core toggles stack
            ui.vertical(|ui| {
                ui.spacing_mut().item_spacing.y = 3.0;
                seg_toggle_row(
                    ui,
                    card_fill,
                    true,
                    false,
                    frosted,
                    p,
                    if ru { "Разрешить локальную сеть" } else { "Allow LAN" },
                    if ru { "Локальный трафик идёт мимо VPN" } else { "Local traffic bypasses VPN" },
                    Icon::Wifi,
                    &mut s.connection.bypass_lan,
                    changed,
                );
                seg_toggle_row(
                    ui,
                    card_fill,
                    false,
                    false,
                    frosted,
                    p,
                    if ru { "Автопинг при старте" } else { "Auto-ping on start" },
                    if ru { "Проверять задержку после запуска" } else { "Measure latency on launch" },
                    Icon::Speed,
                    &mut s.connection.auto_ping_on_start,
                    changed,
                );
                seg_toggle_row(
                    ui,
                    card_fill,
                    false,
                    false,
                    frosted,
                    p,
                    if ru { "Сворачивать в трей при закрытии" } else { "Close to tray" },
                    if ru { "Фоновая работа в области уведомлений" } else { "Keep running in system tray" },
                    Icon::Widget,
                    &mut s.connection.close_to_tray,
                    changed,
                );
                seg_toggle_row(
                    ui,
                    card_fill,
                    false,
                    false,
                    frosted,
                    p,
                    if ru { "Автозапуск с Windows" } else { "Start with Windows" },
                    if ru { "Запускать свёрнутым при входе" } else { "Launch minimized at sign-in" },
                    Icon::Power,
                    &mut s.connection.autostart_windows,
                    changed,
                );
                seg_toggle_row(
                    ui,
                    card_fill,
                    false,
                    true,
                    frosted,
                    p,
                    if ru { "Мини-виджет поверх всех окон" } else { "Always-on-top mini-widget" },
                    if ru { "Компактное окно скорости и пинга" } else { "Floating speed & ping bar" },
                    Icon::Widget,
                    &mut s.connection.mini_widget_enabled,
                    changed,
                );
            });

            ui.add_space(14.0);

            // Auto-switch (#expiemember)
            draw_frosted_panel(ui, card_fill, 24, 18, frosted, |ui| {
                ui.set_width(ui.available_width());
                ui.horizontal(|ui| {
                    ui.vertical(|ui| {
                        ui.label(
                            RichText::new(if ru {
                                "Автопереключение по сети (#expiemember)"
                            } else {
                                "Network auto-switch (#expiemember)"
                            })
                            .size(14.5)
                            .strong(),
                        );
                        let net_desc = match &st.effective_network {
                            Some(n) => {
                                let t = match n.transport {
                                    PhysicalTransport::Wifi => "Wi-Fi",
                                    PhysicalTransport::Ethernet => "Ethernet",
                                };
                                match &n.ssid {
                                    Some(ssid) => format!("{t} ({ssid})"),
                                    None => t.to_string(),
                                }
                            }
                            None => if ru { "Не обнаружено" } else { "None" }.to_string(),
                        };
                        ui.label(
                            RichText::new(format!(
                                "{net_desc} · {}: {}",
                                if ru { "отфильтровано виртуальных/Wintun" } else { "virtual/Wintun filtered" },
                                st.filtered_virtual_count
                            ))
                            .size(11.5)
                            .color(p.on_surface_muted),
                        );
                    });
                    ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                        if toggle_icon_btn(ui, p, s.connection.network_auto_switch_enabled, Icon::Swap, if ru { "Включить автопереключение" } else { "Enable auto-switch" }).clicked() {
                            s.connection.network_auto_switch_enabled = !s.connection.network_auto_switch_enabled;
                            *changed = true;
                        }
                    });
                });
                ui.add_space(8.0);
                toggle_row_inline(
                    ui,
                    p,
                    if ru { "Приоритет Ethernet над Wi-Fi" } else { "Prefer Ethernet over Wi-Fi" },
                    &mut s.connection.preferred_transport_is_ethernet,
                    Icon::Network,
                    changed,
                );
                let selectable: Vec<&Profile> = st.profiles.iter().filter(|pr| pr.is_selectable()).collect();
                ui.add_space(6.0);
                ui.horizontal_wrapped(|ui| {
                    ui.label("Wi-Fi:");
                    profile_dropdown(ui, "wifi_prof", &mut s.connection.wifi_profile_id, &selectable, ru, changed);
                    ui.add_space(12.0);
                    ui.label("Ethernet:");
                    profile_dropdown(ui, "eth_prof", &mut s.connection.ethernet_profile_id, &selectable, ru, changed);
                });
                ui.add_space(6.0);
                ui.horizontal_wrapped(|ui| {
                    ui.add(egui::TextEdit::singleline(&mut self.new_ssid_name).hint_text("SSID").desired_width(140.0));
                    let mut opt = if self.new_ssid_profile.is_empty() { None } else { Some(self.new_ssid_profile.clone()) };
                    let mut dummy = false;
                    profile_dropdown(ui, "ssid_prof", &mut opt, &selectable, ru, &mut dummy);
                    self.new_ssid_profile = opt.unwrap_or_default();
                    if ui.button("+ SSID").clicked() && !self.new_ssid_name.trim().is_empty() && !self.new_ssid_profile.is_empty() {
                        s.connection.ssid_profile_rules.insert(self.new_ssid_name.trim().to_string(), self.new_ssid_profile.clone());
                        self.new_ssid_name.clear();
                        *changed = true;
                    }
                });
                let mut del_ssid = None;
                for (ssid, pid) in &s.connection.ssid_profile_rules {
                    let pname = st.profiles.iter().find(|pr| &pr.id == pid).map(|pr| pr.remarks.as_str()).unwrap_or("?");
                    ui.horizontal(|ui| {
                        ui.label(format!("{ssid} → {pname}"));
                        if ui.small_button("×").clicked() {
                            del_ssid = Some(ssid.clone());
                        }
                    });
                }
                if let Some(k) = del_ssid {
                    s.connection.ssid_profile_rules.remove(&k);
                    *changed = true;
                }
            });

            ui.add_space(14.0);

            // Ports & Delay URL card
            draw_frosted_panel(ui, card_fill, 24, 16, frosted, |ui| {
                ui.set_width(ui.available_width());
                ui.horizontal_wrapped(|ui| {
                    ui.label("SOCKS port:");
                    if ui.add(egui::TextEdit::singleline(&mut self.socks_port_buf).desired_width(72.0)).changed() {
                        if let Ok(port) = self.socks_port_buf.trim().parse::<u16>() {
                            if port >= 1024 {
                                s.connection.socks_port = port;
                                *changed = true;
                            }
                        }
                    }
                    ui.add_space(12.0);
                    ui.label("HTTP port:");
                    if ui.add(egui::TextEdit::singleline(&mut self.http_port_buf).desired_width(72.0)).changed() {
                        if let Ok(port) = self.http_port_buf.trim().parse::<u16>() {
                            if port >= 1024 {
                                s.connection.http_port = port;
                                *changed = true;
                            }
                        }
                    }
                });
                ui.add_space(6.0);
                ui.horizontal_wrapped(|ui| {
                    ui.label("Delay URL:");
                    if ui.add(egui::TextEdit::singleline(&mut s.connection.delay_test_url).desired_width(290.0)).changed() {
                        *changed = true;
                    }
                });
            });

            ui.add_space(14.0);

            // Spoofer (Happ / INCY / Off) with real Windows device identity & Reset-to-PC!
            self.render_spoofer_section(ui, ctx, p, s, changed, ru, card_fill, frosted, motion_scale);

            ui.add_space(14.0);

            // #DIR unmerge & dedup stack right beneath Spoofer (matching screenshot!)
            ui.vertical(|ui| {
                ui.spacing_mut().item_spacing.y = 3.0;
                seg_toggle_row(
                    ui,
                    card_fill,
                    true,
                    false,
                    frosted,
                    p,
                    if ru { "Разъединять конфиги (#DIR)" } else { "Unmerge configs (#DIR)" },
                    if ru { "Разворачивать все конфиги из всех подписок в плоский список" } else { "Flatten all subscriptions into one list" },
                    Icon::Unmerge,
                    &mut s.connection.unmerge_configs,
                    changed,
                );
                seg_toggle_row(
                    ui,
                    card_fill,
                    false,
                    true,
                    frosted,
                    p,
                    if ru { "Скрывать одинаковые профили" } else { "Hide duplicate profiles" },
                    if ru { "Объединять идентичные подключения в списке" } else { "Deduplicate identical nodes" },
                    Icon::Globe,
                    &mut s.connection.hide_duplicate_profiles,
                    changed,
                );
            });

            ui.add_space(14.0);

            // Service management
            draw_frosted_panel(ui, card_fill, 24, 18, frosted, |ui| {
                ui.set_width(ui.available_width());
                ui.label(RichText::new("ChampyVpnService (C2 TUN)").size(14.5).strong());
                ui.label(
                    RichText::new(format!("State: {:?} · Assets: {}", st.service_state, st.assets_dir.display()))
                        .size(11.5)
                        .color(p.on_surface_muted),
                );
                ui.add_space(6.0);
                toggle_row_inline(
                    ui,
                    p,
                    if ru { "Использовать службу (без повторных UAC)" } else { "Prefer service (no repeated UAC)" },
                    &mut s.connection.prefer_service_for_tun,
                    Icon::Network,
                    changed,
                );
                ui.add_space(8.0);
                ui.horizontal_wrapped(|ui| {
                    if ui.button(if ru { "Установить / обновить службу (UAC)" } else { "Install / update service (UAC)" }).clicked() {
                        self.backend.send(BackendCmd::InstallService);
                    }
                    if ui.button(if ru { "Удалить службу" } else { "Uninstall service" }).clicked() {
                        self.backend.send(BackendCmd::UninstallService);
                    }
                });
            });

            ui.add_space(28.0);
        });
    }

    #[allow(clippy::too_many_arguments)]
    fn render_settings_about(
        &mut self,
        ui: &mut egui::Ui,
        ctx: &egui::Context,
        p: &M3Palette,
        st: &SharedState,
        s: &mut AppSettings,
        changed: &mut bool,
        ru: bool,
        card_fill: Color32,
        frosted: Option<&FrostedBg>,
    ) {
        egui::ScrollArea::vertical().auto_shrink([false, false]).show(ui, |ui| {
            ui.add_space(8.0);
            let (logo_r, _) = ui.allocate_exact_size(Vec2::splat(78.0), Sense::hover());
            draw_chumpy_logo(ui.painter(), logo_r, p);
            ui.add_space(6.0);
            ui.label(RichText::new("Chumpy").font(FontId::new(34.0, FontFamily::Proportional)).strong().color(p.on_surface));
            ui.label(
                RichText::new(if ru {
                    "Xray-клиент, обёрнутый в Material 3 Expressive"
                } else {
                    "Xray client wrapped in Material 3 Expressive"
                })
                .size(13.5)
                .color(p.on_surface_muted),
            );
            ui.add_space(16.0);

            ui.vertical(|ui| {
                ui.spacing_mut().item_spacing.y = 3.0;
                seg_panel(ui, card_fill, true, false, frosted, |ui| {
                    ui.set_width(ui.available_width());
                    ui.label(RichText::new(if ru { "Версия" } else { "Version" }).size(14.0).strong());
                    ui.horizontal(|ui| {
                        ui.label(RichText::new(env!("CARGO_PKG_VERSION")).size(12.5).color(p.on_surface_muted));
                        pill_tag(ui, p.surface_high, p.on_surface, "champy_pc");
                    });
                });
                seg_panel(ui, card_fill, false, false, frosted, |ui| {
                    ui.set_width(ui.available_width());
                    ui.label(RichText::new(if ru { "Ядро" } else { "Core" }).size(14.0).strong());
                    ui.horizontal(|ui| {
                        ui.label(
                            RichText::new(format!("Xray-core {}", st.xray_version))
                                .size(12.5)
                                .color(p.on_surface_muted),
                        );
                        let running = st.tunnel_state == TunnelState::Up;
                        pill_tag(
                            ui,
                            if running { p.ping_good.linear_multiply(0.22) } else { p.surface_high },
                            if running { p.ping_good } else { p.on_surface_muted },
                            if running {
                                if ru { "работает" } else { "running" }
                            } else if ru {
                                "остановлено"
                            } else {
                                "stopped"
                            },
                        );
                    });
                });
                seg_panel(ui, card_fill, false, true, frosted, |ui| {
                    ui.set_width(ui.available_width());
                    ui.label(RichText::new(if ru { "Дата сборки" } else { "Build date" }).size(14.0).strong());
                    ui.label(RichText::new(env!("CHAMPY_BUILD_DATE")).size(12.5).color(p.on_surface_muted));
                });
            });

            ui.add_space(12.0);
            ui.vertical(|ui| {
                ui.spacing_mut().item_spacing.y = 3.0;
                seg_panel(ui, card_fill, true, false, frosted, |ui| {
                    ui.set_width(ui.available_width());
                    ui.horizontal(|ui| {
                        ui.vertical(|ui| {
                            ui.label(RichText::new(if ru { "Язык" } else { "Language" }).size(14.0).strong());
                            ui.label(
                                RichText::new(if ru { "русский (Россия)" } else { "English" })
                                    .size(12.0)
                                    .color(p.on_surface_muted),
                            );
                        });
                        ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                            if icon_square_btn(ui, Icon::Globe, p.surface_high, p.surface_highest, p.on_surface, 36.0, if ru { "Переключить язык" } else { "Toggle language" }).clicked() {
                                s.ui.language = if ru { UiLanguage::En } else { UiLanguage::Ru };
                                *changed = true;
                            }
                        });
                    });
                });
                seg_panel(ui, card_fill, false, false, frosted, |ui| {
                    ui.set_width(ui.available_width());
                    ui.label(RichText::new(if ru { "Платформа и шрифты" } else { "Platform & fonts" }).size(14.0).strong());
                    ui.label(
                        RichText::new("Windows x64 · Native Rust / egui · Google Sans (OFL) · Lora (OFL) · Twemoji")
                            .size(12.0)
                            .color(p.on_surface_muted),
                    );
                });
                let gh_resp = seg_panel(ui, card_fill, false, true, frosted, |ui| {
                    ui.set_width(ui.available_width());
                    ui.horizontal(|ui| {
                        ui.vertical(|ui| {
                            ui.label(RichText::new("GitHub").size(14.0).strong());
                            ui.label(RichText::new("github.com/dizofdx/champy_pc").size(12.0).color(p.on_surface_muted));
                        });
                        ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                            let (r, _) = ui.allocate_exact_size(Vec2::splat(36.0), Sense::hover());
                            ui.painter().rect_filled(r, CornerRadius::same(12), p.surface_high);
                            icons::paint(ui.painter(), Rect::from_center_size(r.center(), Vec2::splat(16.0)), Icon::ChevronRight, p.on_surface);
                        });
                    });
                });
                if gh_resp.response.interact(Sense::click()).clicked() {
                    ctx.open_url(egui::OpenUrl::new_tab("https://github.com/dizofdx/champy_pc"));
                }
            });

            ui.add_space(28.0);
        });
    }

    #[allow(clippy::too_many_arguments)]
    fn render_spoofer_section(
        &mut self,
        ui: &mut egui::Ui,
        ctx: &egui::Context,
        p: &M3Palette,
        s: &mut AppSettings,
        changed: &mut bool,
        ru: bool,
        card_fill: Color32,
        frosted: Option<&FrostedBg>,
        motion_scale: f32,
    ) {
        let mode = s.connection.spoof.mode;
        let subtitle = match mode {
            SpoofMode::Happ => if ru { "Маскировка под Happ" } else { "Spoofing as Happ" },
            SpoofMode::Incy => if ru { "Маскировка под INCY" } else { "Spoofing as INCY" },
            SpoofMode::Off => if ru { "Выключено" } else { "Off" },
        };

        ui.vertical(|ui| {
            ui.spacing_mut().item_spacing.y = 3.0;

            seg_panel(ui, card_fill, true, false, frosted, |ui| {
                ui.set_width(ui.available_width());
                ui.horizontal(|ui| {
                    ui.vertical(|ui| {
                        ui.label(RichText::new(if ru { "Спуффер" } else { "Spoofer" }).size(15.0).strong().color(p.on_surface));
                        ui.label(RichText::new(subtitle).size(12.0).color(p.on_surface_muted));
                    });
                    ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                        ui.spacing_mut().item_spacing.x = 6.0;
                        if spoof_ban_btn(ui, p, mode == SpoofMode::Off, if ru { "Выключить спуффер" } else { "Disable spoofer" }).clicked() {
                            s.connection.spoof.mode = SpoofMode::Off;
                            s.connection.spoof_mode = SpoofMode::Off;
                            self.editing_spoof_field = None;
                            *changed = true;
                        }
                        if spoof_text_btn(ui, p, mode == SpoofMode::Incy, "INCY", 54.0, if ru { "Маскировка под INCY" } else { "Spoof as INCY" }).clicked() {
                            s.connection.spoof.mode = SpoofMode::Incy;
                            s.connection.spoof_mode = SpoofMode::Incy;
                            self.editing_spoof_field = None;
                            *changed = true;
                        }
                        if spoof_happ_btn(ui, p, mode == SpoofMode::Happ, if ru { "Маскировка под Happ" } else { "Spoof as Happ" }).clicked() {
                            s.connection.spoof.mode = SpoofMode::Happ;
                            s.connection.spoof_mode = SpoofMode::Happ;
                            self.editing_spoof_field = None;
                            *changed = true;
                        }
                    });
                });
            });

            let toggle_resp = seg_panel(ui, card_fill, false, !self.spoof_expanded, frosted, |ui| {
                ui.set_width(ui.available_width());
                ui.horizontal(|ui| {
                    ui.label(
                        RichText::new(if ru { "Изменить данные маскировки" } else { "Edit spoof fingerprint" })
                            .size(13.5)
                            .color(p.on_surface),
                    );
                    ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                        let (r, _) = ui.allocate_exact_size(Vec2::new(36.0, 28.0), Sense::hover());
                        ui.painter().rect_filled(r, CornerRadius::same(11), p.surface_high);
                        let rot_t = ctx.animate_bool_with_time(
                            egui::Id::unique("spoof_chevron_rot"),
                            self.spoof_expanded,
                            0.22 * motion_scale,
                        );
                        icons::paint_rotated(
                            ui.painter(),
                            Rect::from_center_size(r.center(), Vec2::splat(16.0)),
                            Icon::ChevronRight,
                            p.on_surface_muted,
                            rot_t * std::f32::consts::FRAC_PI_2,
                        );
                    });
                });
            });
            if toggle_resp.response.interact(Sense::click()).clicked() {
                self.spoof_expanded = !self.spoof_expanded;
                if !self.spoof_expanded {
                    self.editing_spoof_field = None;
                }
            }

            let open_t = ctx.animate_bool_with_time(
                egui::Id::unique("spoof_drawer_fade"),
                self.spoof_expanded,
                0.22 * motion_scale,
            );
            if open_t <= 0.02 {
                return;
            }
            ui.scope(|ui| {
                ui.set_opacity(open_t);
                ui.spacing_mut().item_spacing.y = 3.0;

            seg_toggle_row(
                ui,
                card_fill,
                false,
                false,
                frosted,
                p,
                if ru { "Отправлять HWID" } else { "Send HWID" },
                if ru {
                    "Передавать идентификатор устройства при подмене клиента"
                } else {
                    "Send device identifier (x-hwid / X-Device-ID) when spoofing"
                },
                Icon::Phone,
                &mut s.connection.spoof.send_hwid,
                changed,
            );

            seg_panel(ui, card_fill, false, false, frosted, |ui| {
                ui.set_width(ui.available_width());
                ui.horizontal(|ui| {
                    ui.vertical(|ui| {
                        ui.label(RichText::new(if ru { "Пересоздать личность" } else { "Regenerate identity" }).size(13.5).strong());
                        ui.add_space(4.0);
                        ui.horizontal_wrapped(|ui| {
                            ui.spacing_mut().item_spacing = vec2(6.0, 4.0);
                            let is_win = s.connection.spoof.os_name.eq_ignore_ascii_case("Windows");
                            let is_android = s.connection.spoof.os_name.eq_ignore_ascii_case("Android");
                            if tonal_chip_selectable(ui, p, is_win, "Windows").clicked() {
                                s.connection.spoof.apply_windows_preset();
                                self.editing_spoof_field = None;
                                *changed = true;
                            }
                            if tonal_chip_selectable(ui, p, is_android, "Android").clicked() {
                                s.connection.spoof.apply_android_preset();
                                self.editing_spoof_field = None;
                                *changed = true;
                            }
                            if tonal_chip_selectable(ui, p, false, if ru { "Сбросить на данные ПК" } else { "Reset to PC data" }).clicked() {
                                self.editing_spoof_field = None;
                                self.backend.send(BackendCmd::ResetSpoofToDevice);
                            }
                        });
                    });
                    ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                        if icon_square_btn(
                            ui,
                            Icon::Refresh,
                            p.surface_high,
                            p.surface_highest,
                            p.on_surface,
                            40.0,
                            if ru { "Сгенерировать случайные ID и HWID" } else { "Generate random user ID & HWID" },
                        )
                        .clicked()
                        {
                            self.editing_spoof_field = None;
                            self.backend.send(BackendCmd::RegenerateSpoofIdentity);
                        }
                    });
                });
            });

            let version_label = match mode {
                SpoofMode::Incy => if ru { "Версия приложения (INCY)" } else { "App version (INCY)" },
                SpoofMode::Happ => if ru { "Версия приложения (Happ)" } else { "App version (Happ)" },
                SpoofMode::Off => if ru { "Версия приложения" } else { "App version" },
            };
            let fields = [
                (SpoofField::AppVersion, version_label),
                (SpoofField::Language, if ru { "Язык" } else { "Language" }),
                (SpoofField::OsName, if ru { "ОС" } else { "OS" }),
                (SpoofField::OsVersion, if ru { "Версия ОС" } else { "OS version" }),
                (SpoofField::DeviceModel, if ru { "Модель устройства" } else { "Device model" }),
                (SpoofField::UserId, if ru { "ID пользователя" } else { "User ID" }),
                (SpoofField::Hwid, "HWID"),
            ];

            for (idx, (field, label)) in fields.iter().enumerate() {
                let is_last = idx + 1 == fields.len();
                let is_editing = self.editing_spoof_field == Some(*field);
                let current_val = s.connection.spoof.field_value(*field).to_string();

                seg_panel(ui, card_fill, false, is_last, frosted, |ui| {
                    ui.set_width(ui.available_width());
                    if is_editing {
                        ui.horizontal(|ui| {
                            let edit_w = (ui.available_width() - 86.0).max(140.0);
                            let resp = ui.add(egui::TextEdit::singleline(&mut self.spoof_edit_buf).desired_width(edit_w));
                            if self.spoof_edit_focus_pending {
                                resp.request_focus();
                                self.spoof_edit_focus_pending = false;
                            }
                            let enter = resp.lost_focus() && ui.input(|i| i.key_pressed(egui::Key::Enter));
                            let esc = ui.input(|i| i.key_pressed(egui::Key::Escape));
                            if enter
                                || icon_square_btn(ui, Icon::Check, p.primary, p.primary_hover, p.on_primary, 32.0, if ru { "Сохранить" } else { "Save" }).clicked()
                            {
                                s.connection.spoof.set_field(*field, &self.spoof_edit_buf);
                                self.editing_spoof_field = None;
                                *changed = true;
                            }
                            if esc
                                || icon_square_btn(ui, Icon::Close, p.surface_high, p.surface_highest, p.on_surface_muted, 32.0, if ru { "Отмена" } else { "Cancel" }).clicked()
                            {
                                self.editing_spoof_field = None;
                            }
                        });
                        ui.label(RichText::new(*label).size(11.5).color(p.on_surface_muted));
                    } else {
                        let row_resp = ui.horizontal(|ui| {
                            ui.vertical(|ui| {
                                let text_col = if mode == SpoofMode::Off { p.on_surface_muted } else { p.on_surface };
                                ui.add(egui::Label::new(RichText::new(&current_val).size(14.0).strong().color(text_col)).wrap());
                                ui.label(RichText::new(*label).size(11.5).color(p.on_surface_muted));
                            });
                            ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                                let (rect, btn_resp) = ui.allocate_exact_size(Vec2::new(38.0, 34.0), Sense::click());
                                let fill = if btn_resp.hovered() { p.selected_row_hover } else { p.selected_row };
                                ui.painter().rect_filled(rect, CornerRadius::same(17), fill);
                                icons::paint(ui.painter(), Rect::from_center_size(rect.center(), Vec2::splat(16.0)), Icon::Edit, p.primary);
                                if btn_resp.on_hover_text(if ru { "Изменить" } else { "Edit" }).clicked() {
                                    self.editing_spoof_field = Some(*field);
                                    self.spoof_edit_buf = current_val.clone();
                                    self.spoof_edit_focus_pending = true;
                                }
                            });
                        });
                        if row_resp.response.interact(Sense::click()).clicked() {
                            self.editing_spoof_field = Some(*field);
                            self.spoof_edit_buf = current_val;
                            self.spoof_edit_focus_pending = true;
                        }
                    }
                });
            }
            });
        });
    }

    fn render_import_modal(&mut self, ctx: &egui::Context, p: &M3Palette, st: &SharedState) {
        let ru = st.settings.ui.language == UiLanguage::Ru;
        egui::Window::new(if ru { "Импорт подписки или конфигов" } else { "Import subscription or configs" })
            .collapsible(false)
            .resizable(false)
            .anchor(Align2::CENTER_CENTER, Vec2::ZERO)
            .frame(p.tonal_card(p.surface, 24, 20))
            .show(ctx, |ui| {
                ui.horizontal(|ui| {
                    if tonal_chip_selectable(ui, p, !self.import_tab_raw, if ru { "URL подписки" } else { "Subscription URL" }).clicked() {
                        self.import_tab_raw = false;
                    }
                    if tonal_chip_selectable(ui, p, self.import_tab_raw, if ru { "Ссылки / JSON / YAML / WG" } else { "Links / JSON / YAML / WG" }).clicked() {
                        self.import_tab_raw = true;
                    }
                });
                ui.add_space(10.0);
                if !self.import_tab_raw {
                    ui.label(if ru { "Название (необязательно):" } else { "Name (optional):" });
                    ui.add(egui::TextEdit::singleline(&mut self.import_name).desired_width(360.0));
                    ui.label("URL:");
                    ui.add(egui::TextEdit::singleline(&mut self.import_url).password(true).desired_width(360.0));
                    ui.add_space(8.0);
                    ui.horizontal(|ui| {
                        if ui.add(egui::Button::new(RichText::new(if ru { "Добавить" } else { "Add" }).color(p.on_primary)).fill(p.primary).stroke(Stroke::NONE).corner_radius(CornerRadius::same(14))).clicked()
                            && !self.import_url.trim().is_empty()
                        {
                            self.backend.send(BackendCmd::ImportSubscription {
                                name: self.import_name.clone(),
                                url: self.import_url.clone(),
                            });
                            self.import_name.clear();
                            self.import_url.clear();
                            self.show_import_modal = false;
                        }
                        if ui.button(if ru { "Отмена" } else { "Cancel" }).clicked() {
                            self.show_import_modal = false;
                        }
                    });
                } else {
                    ui.add(egui::TextEdit::multiline(&mut self.import_raw).desired_rows(7).desired_width(380.0));
                    ui.add_space(8.0);
                    ui.horizontal(|ui| {
                        if ui.add(egui::Button::new(RichText::new(if ru { "Импортировать" } else { "Import" }).color(p.on_primary)).fill(p.primary).stroke(Stroke::NONE).corner_radius(CornerRadius::same(14))).clicked()
                            && !self.import_raw.trim().is_empty()
                        {
                            self.backend.send(BackendCmd::ImportRawProfiles(self.import_raw.clone()));
                            self.import_raw.clear();
                            self.show_import_modal = false;
                        }
                        if ui.button(if ru { "Отмена" } else { "Cancel" }).clicked() {
                            self.show_import_modal = false;
                        }
                    });
                }
            });
    }

    fn render_mini_widget(&mut self, ctx: &egui::Context, p: &M3Palette, st: &SharedState, motion_scale: f32) {
        let ru = st.settings.ui.language == UiLanguage::Ru;
        let flag_style = st.settings.ui.flag_style;
        let mut builder = ViewportBuilder::default()
            .with_title("champy_pc widget")
            .with_inner_size([320.0, 152.0])
            .with_decorations(false)
            .with_always_on_top()
            .with_transparent(true)
            .with_resizable(false)
            .with_taskbar(false);
        if let Some([x, y]) = st.settings.connection.mini_widget_pos {
            builder = builder.with_position([x, y]);
        }

        ctx.show_viewport_immediate(ViewportId::from_hash_of("mini_widget"), builder, |wui, _class| {
            let wctx = wui.ctx().clone();
            p.apply_to_ctx(&wctx);
            egui::CentralPanel::default()
                .frame(p.tonal_card(p.surface_low, 24, 14))
                .show(wui, |ui| {
                    let drag_resp = ui.interact(ui.max_rect(), egui::Id::unique("wgt_drag"), Sense::drag());
                    if drag_resp.drag_started() {
                        wctx.send_viewport_cmd(ViewportCommand::StartDrag);
                    }

                    let up = st.tunnel_state == TunnelState::Up;
                    let prof = st
                        .settings
                        .connection
                        .selected_profile_id
                        .as_deref()
                        .and_then(|id| st.profiles.iter().find(|pr| pr.id == id));
                    let sub = prof
                        .and_then(|pr| pr.subscription_id.as_deref())
                        .and_then(|sid| st.subscriptions.iter().find(|s| s.id == sid));

                    ui.horizontal(|ui| {
                        let cc = prof.and_then(|pr| extract_country_code(&pr.remarks));
                        flags::draw_scalloped_flag_badge(
                            ui,
                            &wctx,
                            &mut self.flag_cache,
                            flag_style,
                            "widget_hero",
                            cc.as_deref(),
                            up,
                            36.0,
                            p.primary,
                            p.surface_high,
                            p.on_surface,
                            motion_scale,
                        );
                        ui.vertical(|ui| {
                            if let Some(pr) = prof {
                                flags::render_remark_with_emojis(
                                    ui,
                                    &wctx,
                                    &mut self.flag_cache,
                                    &pr.remarks,
                                    13.0,
                                    true,
                                    p.on_surface,
                                );
                            } else {
                                ui.label(RichText::new("Chumpy").size(13.0).strong().color(p.on_surface));
                            }
                            let (dot_txt, dot_col) = match st.tunnel_state {
                                TunnelState::Up => ("● UP", p.ping_good),
                                TunnelState::Connecting | TunnelState::Disconnecting => ("● …", p.ping_mid),
                                TunnelState::Down => ("○ OFF", p.on_surface_subtle),
                            };
                            ui.label(RichText::new(dot_txt).size(10.5).color(dot_col));
                        });
                        ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                            if icon_square_btn(ui, Icon::Close, Color32::TRANSPARENT, p.surface_high, p.on_surface_muted, 24.0, if ru { "Закрыть" } else { "Close" }).clicked() {
                                let mut s = st.settings.clone();
                                s.connection.mini_widget_enabled = false;
                                self.backend.send(BackendCmd::SaveSettings(s));
                            }
                            if icon_square_btn(
                                ui,
                                Icon::Power,
                                if up { p.primary } else { p.surface_high },
                                if up { p.primary_hover } else { p.surface_highest },
                                if up { p.on_primary } else { p.primary },
                                32.0,
                                if up { "Stop" } else { "Start" },
                            )
                            .clicked()
                            {
                                self.backend.send(BackendCmd::ToggleConnect);
                            }
                        });
                    });

                    ui.add_space(6.0);
                    ui.horizontal(|ui| {
                        ui.label(
                            RichText::new(format!(
                                "↓ {}   ↑ {}",
                                if up { format_rate_bps(st.telemetry.down_bps) } else { "—".into() },
                                if up { format_rate_bps(st.telemetry.up_bps) } else { "—".into() }
                            ))
                            .size(11.5)
                            .color(p.on_surface),
                        );
                        ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                            if icon_square_btn(ui, Icon::Refresh, p.surface_high, p.surface_highest, p.on_surface_muted, 24.0, "Ping").clicked() && up {
                                self.backend.send(BackendCmd::PingActive);
                            }
                            let (ptxt, pcol) = format_ping_badge(st.telemetry.ping_ms, p, ru);
                            ui.label(RichText::new(ptxt).size(11.5).strong().color(pcol));
                        });
                    });

                    if let Some(sub) = sub {
                        let info = format_subscription_info(
                            sub.upload_bytes,
                            sub.download_bytes,
                            sub.total_bytes,
                            sub.expire_epoch_seconds,
                            now_epoch_seconds(),
                            st.settings.ui.language,
                        );
                        ui.add_space(4.0);
                        ui.horizontal(|ui| {
                            if let Some(d) = &info.days_label {
                                ui.label(RichText::new(d).size(10.5).color(if info.is_expired { p.ping_bad } else { p.on_surface_muted }));
                            }
                            if let Some(t) = &info.traffic_label {
                                ui.label(RichText::new(t).size(10.5).color(p.on_surface_subtle));
                            }
                        });
                        if let Some(progress) = info.progress {
                            draw_progress_bar(ui, progress, if info.is_expired { p.ping_bad } else { p.primary }, p.surface_highest);
                        }
                    }
                });
        });
    }
}

impl eframe::App for ChampyApp {
    fn logic(&mut self, ctx: &egui::Context, _frame: &mut eframe::Frame) {
        let mut snap = self.backend.shared.lock().unwrap().clone();
        self.drain_tray(ctx, &mut snap);

        if ctx.input(|i| i.viewport().close_requested()) && !self.quitting {
            if snap.settings.connection.close_to_tray {
                ctx.send_viewport_cmd(ViewportCommand::CancelClose);
                ctx.send_viewport_cmd(ViewportCommand::Visible(false));
                self.show_main_window = false;
            } else {
                self.quitting = true;
                self.backend.send(BackendCmd::Shutdown);
            }
        }
    }

    fn ui(&mut self, ui: &mut egui::Ui, _frame: &mut eframe::Frame) {
        let ctx = ui.ctx().clone();
        let snap = self.backend.shared.lock().unwrap().clone();

        if self.installed_font != snap.settings.ui.font_choice {
            crate::install_fonts(&ctx, snap.settings.ui.font_choice);
            self.installed_font = snap.settings.ui.font_choice;
        }

        let widget_on = snap.settings.connection.mini_widget_enabled;
        self.backend.send(BackendCmd::SetUiVisibility {
            main_visible: self.show_main_window,
            widget_visible: widget_on,
        });

        let palette = M3Palette::resolve(
            &snap.settings.ui,
            snap.windows_dark,
            snap.windows_accent,
            ctx.input(|i| i.time),
        );
        palette.apply_to_ctx(&ctx);
        self.ensure_wallpaper_textures(
            &ctx,
            snap.settings.ui.wallpaper_path.as_deref(),
            snap.settings.ui.blur_strength,
        );

        if snap.settings.ui.accent == Accent::Rainbow {
            ctx.request_repaint_after(std::time::Duration::from_millis(66));
        }

        let motion_scale = if snap.settings.ui.slow_animations { 2.0 } else { 1.0 };

        if self.show_main_window {
            let full_rect = ui.max_rect();
            let frosted_opt = self.paint_global_backdrop(&ctx, full_rect, &palette, snap.settings.ui.wallpaper_scrim);
            let frosted = frosted_opt
                .as_ref()
                .filter(|_| snap.settings.ui.frosted_glass);

            let sidebar_fill = if frosted.is_some() {
                Color32::from_rgba_unmultiplied(
                    palette.sidebar.r(),
                    palette.sidebar.g(),
                    palette.sidebar.b(),
                    178,
                )
            } else {
                palette.sidebar
            };

            egui::Panel::left("nav_rail")
                .resizable(false)
                .exact_size(198.0)
                .frame(
                    egui::Frame::new()
                        .fill(if frosted.is_some() { Color32::TRANSPARENT } else { sidebar_fill })
                        .stroke(Stroke::NONE)
                        .inner_margin(egui::Margin::symmetric(14, 16)),
                )
                .show(ui, |ui| {
                    if let Some(fg) = frosted {
                        paint_rounded_blurred_image(ui.painter(), ui.max_rect().expand2(vec2(14.0, 16.0)), CornerRadius::ZERO, fg);
                        ui.painter().rect_filled(ui.max_rect().expand2(vec2(14.0, 16.0)), CornerRadius::ZERO, sidebar_fill);
                    }
                    self.render_nav(ui, &ctx, &palette, snap.settings.ui.language, &snap, frosted, motion_scale);
                });

            let now_t = ctx.input(|i| i.time);
            let banner_key = format!(
                "{}|{}",
                snap.error_banner.as_deref().unwrap_or(""),
                snap.status_toast.as_deref().unwrap_or("")
            );
            if banner_key != self.last_banner_key {
                self.last_banner_key = banner_key.clone();
                if banner_key != "|" {
                    self.banner_shown_at = now_t;
                }
            }
            let banner_t = (((now_t - self.banner_shown_at) / (0.22 * motion_scale as f64)) as f32).clamp(0.0, 1.0);
            if banner_key != "|" && banner_t < 1.0 {
                ctx.request_repaint_after(std::time::Duration::from_millis(16));
            }

            let tab_t = (((now_t - self.tab_changed_at) / (0.21 * motion_scale as f64)) as f32).clamp(0.0, 1.0);
            if tab_t < 1.0 {
                ctx.request_repaint_after(std::time::Duration::from_millis(16));
            }
            let tab_ease = 1.0 - (1.0 - tab_t).powi(3);

            egui::CentralPanel::default()
                .frame(
                    egui::Frame::new()
                        .fill(Color32::TRANSPARENT)
                        .stroke(Stroke::NONE)
                        .inner_margin(egui::Margin::symmetric(22, 18)),
                )
                .show(ui, |ui| {
                    if let Some(err) = snap.error_banner.clone() {
                        ui.scope(|ui| {
                            ui.set_opacity(banner_t);
                            p_banner(ui, palette.ping_bad, err, || {
                                if let Ok(mut g) = self.backend.shared.lock() {
                                    g.error_banner = None;
                                }
                            });
                        });
                        ui.add_space(8.0);
                    }
                    if let Some(toast) = snap.status_toast.clone() {
                        ui.scope(|ui| {
                            ui.set_opacity(banner_t);
                            p_banner(ui, palette.ping_good, toast, || {
                                if let Ok(mut g) = self.backend.shared.lock() {
                                    g.status_toast = None;
                                }
                            });
                        });
                        ui.add_space(8.0);
                    }

                    ui.scope(|ui| {
                        ui.set_opacity(tab_t.powf(0.75));
                        ui.add_space((1.0 - tab_ease) * 14.0);
                        match self.tab {
                            Tab::Home => self.render_home(ui, &ctx, &palette, &snap, frosted, motion_scale),
                            Tab::Servers => self.render_servers(ui, &ctx, &palette, &snap, frosted, motion_scale),
                            Tab::Routing => self.render_routing(ui, &palette, &snap, frosted),
                            Tab::Stats => stats::render_stats_tab(
                                ui,
                                &ctx,
                                &palette,
                                &snap,
                                frosted,
                                &mut self.logs_expanded,
                                &mut self.show_config_json,
                                motion_scale,
                            ),
                            Tab::Settings => self.render_settings(ui, &ctx, &palette, &snap, frosted, motion_scale),
                        }
                    });
                });

            if self.show_import_modal {
                self.render_import_modal(&ctx, &palette, &snap);
            }
        }

        if widget_on && !self.quitting {
            self.render_mini_widget(&ctx, &palette, &snap, motion_scale);
        }
    }
}

/// Signature Chumpy wide pill connect button (`height: 74px`):
/// - Disconnected: dark translucent pill with flat horizontal bar that expands & glows on hover!
/// - Connecting: morphs border-radius (37→28) with fast flowing sine wave.
/// - Connected: warm `primary` lime-olive pill with smooth continuous sine wave.
#[allow(clippy::too_many_arguments)]
fn draw_wavy_connect_button(
    ui: &mut egui::Ui,
    ctx: &egui::Context,
    p: &M3Palette,
    frosted: Option<&FrostedBg>,
    state: TunnelState,
    disabled: bool,
    ru: bool,
    motion_scale: f32,
) -> bool {
    let is_active = matches!(state, TunnelState::Up | TunnelState::Connecting);
    let anim_t = ctx.animate_bool_with_time(
        egui::Id::unique("chumpy_wave_active"),
        is_active,
        0.26 * motion_scale,
    );
    let morph_t = ctx.animate_bool_with_time(
        egui::Id::unique("chumpy_wave_connecting"),
        state == TunnelState::Connecting,
        0.24 * motion_scale,
    );

    let size = Vec2::new(ui.available_width(), 74.0);
    let (rect, resp) = ui.allocate_exact_size(size, if disabled { Sense::hover() } else { Sense::click() });
    let hover_t = ctx.animate_bool_with_time(
        egui::Id::unique("chumpy_connect_hover"),
        resp.hovered() && !disabled,
        0.16 * motion_scale,
    );
    let press_scale = if resp.is_pointer_button_down_on() && !disabled {
        0.975
    } else {
        1.0 + 0.008 * hover_t
    };
    let draw_rect = Rect::from_center_size(rect.center(), rect.size() * press_scale);

    let radius_val = (37.0 - 9.0 * morph_t).round() as u8;
    let radius = CornerRadius::same(radius_val);
    let idle_fill_base = if frosted.is_some() { p.card_glass } else { p.surface_high };
    let idle_bg = theme::lerp_color(idle_fill_base, p.surface_highest, hover_t);
    let active_bg = theme::lerp_color(p.primary, p.primary_hover, hover_t);
    let bg = theme::lerp_color(idle_bg, active_bg, anim_t);
    let idle_fg = theme::lerp_color(p.on_surface_subtle, p.on_surface_muted, hover_t);
    let fg = theme::lerp_color(idle_fg, p.on_primary, anim_t);

    let painter = ui.painter();
    if anim_t < 0.95 {
        if let Some(fb) = frosted {
            paint_rounded_blurred_image(painter, draw_rect, radius, fb);
        }
    }
    painter.rect_filled(draw_rect, radius, bg);

    // Smooth morph between flat horizontal bar (hover expands width!) and flowing sine wave!
    let pad_x = 34.0 - 12.0 * hover_t - 8.0 * anim_t;
    let wave_rect = draw_rect.shrink2(vec2(pad_x.max(18.0), 0.0));
    let period = 48.0_f32;
    let speed = if state == TunnelState::Connecting {
        48.0 / (0.75 * motion_scale)
    } else {
        48.0 / (2.2 * motion_scale)
    };
    let phase = (ctx.input(|i| i.time) as f32 * speed) % period;
    let amp = 7.5 * anim_t;
    let stroke_w = 4.6 + 0.5 * hover_t;
    let cy = draw_rect.center().y;
    let steps = ((wave_rect.width() / 3.0).ceil() as usize).max(20);

    if anim_t <= 0.01 {
        if hover_t > 0.02 {
            painter.line_segment(
                [pos2(wave_rect.left(), cy), pos2(wave_rect.right(), cy)],
                Stroke::new(stroke_w + 5.0, p.primary.linear_multiply(0.16 * hover_t)),
            );
        }
        painter.line_segment(
            [pos2(wave_rect.left(), cy), pos2(wave_rect.right(), cy)],
            Stroke::new(stroke_w, fg),
        );
    } else {
        let mut pts = Vec::with_capacity(steps + 1);
        for i in 0..=steps {
            let x = wave_rect.left() + (wave_rect.width() * i as f32 / steps as f32);
            let y = cy + ((x + phase) / period * std::f32::consts::TAU).sin() * amp;
            pts.push(pos2(x, y));
        }
        let fade_w = 20.0_f32;
        for w in pts.windows(2) {
            let xm = (w[0].x + w[1].x) * 0.5;
            let dl = (xm - wave_rect.left()).max(0.0);
            let dr = (wave_rect.right() - xm).max(0.0);
            let edge = (dl.min(dr) / fade_w).clamp(0.0, 1.0);
            let seg_col = Color32::from_rgba_unmultiplied(fg.r(), fg.g(), fg.b(), (255.0 * (0.25 + 0.75 * edge)) as u8);
            painter.line_segment([w[0], w[1]], Stroke::new(stroke_w, seg_col));
        }
    }

    let tip = match state {
        TunnelState::Up => if ru { "Отключить VPN" } else { "Disconnect VPN" },
        TunnelState::Connecting => if ru { "Подключение…" } else { "Connecting…" },
        TunnelState::Disconnecting => if ru { "Отключение…" } else { "Disconnecting…" },
        TunnelState::Down => if ru { "Подключить VPN" } else { "Connect VPN" },
    };
    resp.on_hover_text(tip).clicked() && !disabled
}

/// Renders a rounded-rectangle frosted panel backed by the screen-space blurred wallpaper texture.
pub fn draw_frosted_panel<R>(
    ui: &mut egui::Ui,
    fill: Color32,
    radius: u8,
    pad: i8,
    frosted: Option<&FrostedBg>,
    add_contents: impl FnOnce(&mut egui::Ui) -> R,
) -> egui::InnerResponse<R> {
    draw_frosted_panel_radius(
        ui,
        fill,
        CornerRadius::same(radius),
        egui::Margin::same(pad),
        frosted,
        add_contents,
    )
}

pub fn draw_frosted_panel_radius<R>(
    ui: &mut egui::Ui,
    fill: Color32,
    radius: CornerRadius,
    margin: egui::Margin,
    frosted: Option<&FrostedBg>,
    add_contents: impl FnOnce(&mut egui::Ui) -> R,
) -> egui::InnerResponse<R> {
    let blur_idx = ui.painter().add(Shape::Noop);
    let tint_idx = ui.painter().add(Shape::Noop);
    let inner = egui::Frame::new()
        .fill(Color32::TRANSPARENT)
        .stroke(Stroke::NONE)
        .inner_margin(margin)
        .show(ui, add_contents);
    let rect = inner.response.rect;
    if let Some(fb) = frosted {
        ui.painter().set(blur_idx, build_rounded_image_shape(rect, radius, fb));
    }
    ui.painter().set(tint_idx, Shape::rect_filled(rect, radius, fill));
    inner
}

fn seg_panel<R>(
    ui: &mut egui::Ui,
    fill: Color32,
    first: bool,
    last: bool,
    frosted: Option<&FrostedBg>,
    add_contents: impl FnOnce(&mut egui::Ui) -> R,
) -> egui::InnerResponse<R> {
    draw_frosted_panel_radius(
        ui,
        fill,
        CornerRadius {
            nw: if first { 24 } else { 6 },
            ne: if first { 24 } else { 6 },
            sw: if last { 24 } else { 6 },
            se: if last { 24 } else { 6 },
        },
        egui::Margin::symmetric(18, 13),
        frosted,
        add_contents,
    )
}

#[allow(clippy::too_many_arguments)]
fn seg_toggle_row(
    ui: &mut egui::Ui,
    fill: Color32,
    first: bool,
    last: bool,
    frosted: Option<&FrostedBg>,
    p: &M3Palette,
    title: &str,
    subtitle: &str,
    icon: Icon,
    value: &mut bool,
    changed: &mut bool,
) {
    seg_panel(ui, fill, first, last, frosted, |ui| {
        ui.set_width(ui.available_width());
        let resp = ui.horizontal(|ui| {
            ui.vertical(|ui| {
                ui.label(RichText::new(title).size(14.0).strong().color(p.on_surface));
                ui.label(RichText::new(subtitle).size(11.5).color(p.on_surface_muted));
            });
            ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                if toggle_icon_btn(ui, p, *value, icon, title).clicked() {
                    *value = !*value;
                    *changed = true;
                }
            });
        });
        let _ = resp;
    });
}

fn toggle_row_inline(
    ui: &mut egui::Ui,
    p: &M3Palette,
    label: &str,
    value: &mut bool,
    icon: Icon,
    changed: &mut bool,
) {
    ui.horizontal(|ui| {
        ui.label(RichText::new(label).size(13.0).color(p.on_surface));
        ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
            if toggle_icon_btn(ui, p, *value, icon, label).clicked() {
                *value = !*value;
                *changed = true;
            }
        });
    });
}

fn toggle_icon_btn(
    ui: &mut egui::Ui,
    p: &M3Palette,
    active: bool,
    icon: Icon,
    tooltip: &str,
) -> egui::Response {
    let (rect, resp) = ui.allocate_exact_size(Vec2::new(44.0, 36.0), Sense::click());
    let on_t = ui.ctx().animate_bool_with_time(
        egui::Id::unique(("toggle_btn", tooltip, rect.min.x as i32, rect.min.y as i32)),
        active,
        0.18,
    );
    let ps = if resp.is_pointer_button_down_on() { 0.92 } else { 1.0 };
    let drect = Rect::from_center_size(rect.center(), rect.size() * ps);
    let off_bg = if resp.hovered() { p.surface_highest } else { p.surface_high };
    let on_bg = if resp.hovered() { p.primary_hover } else { p.primary };
    let bg = theme::lerp_color(off_bg, on_bg, on_t);
    let fg = theme::lerp_color(p.on_surface_muted, p.on_primary, on_t);
    ui.painter().rect_filled(drect, CornerRadius::same(12), bg);
    icons::paint(ui.painter(), Rect::from_center_size(drect.center(), Vec2::splat(17.0)), icon, fg);
    resp.on_hover_text(tooltip)
}

fn paint_rounded_blurred_image(painter: &egui::Painter, rect: Rect, radius: CornerRadius, fb: &FrostedBg) {
    painter.add(build_rounded_image_shape(rect, radius, fb));
}

fn build_rounded_image_shape(rect: Rect, radius: CornerRadius, fb: &FrostedBg) -> Shape {
    let mut mesh = Mesh::with_texture(fb.tex_id);
    let ring = rounded_rect_points(rect, radius, 5);
    let c = rect.center();
    mesh.vertices.push(Vertex {
        pos: c,
        uv: fb.uv_at(c),
        color: Color32::WHITE,
    });
    for pt in &ring {
        mesh.vertices.push(Vertex {
            pos: *pt,
            uv: fb.uv_at(*pt),
            color: Color32::WHITE,
        });
    }
    let n = ring.len() as u32;
    for i in 0..n {
        mesh.indices.push(0);
        mesh.indices.push(1 + i);
        mesh.indices.push(1 + ((i + 1) % n));
    }
    Shape::mesh(mesh)
}

fn rounded_rect_points(rect: Rect, r: CornerRadius, segs: usize) -> Vec<Pos2> {
    let max_r = (rect.width().min(rect.height()) * 0.5).max(0.0);
    let nw = (r.nw as f32).min(max_r);
    let ne = (r.ne as f32).min(max_r);
    let se = (r.se as f32).min(max_r);
    let sw = (r.sw as f32).min(max_r);
    let corners = [
        (pos2(rect.right() - ne, rect.top() + ne), ne, -std::f32::consts::FRAC_PI_2, 0.0),
        (pos2(rect.right() - se, rect.bottom() - se), se, 0.0, std::f32::consts::FRAC_PI_2),
        (pos2(rect.left() + sw, rect.bottom() - sw), sw, std::f32::consts::FRAC_PI_2, std::f32::consts::PI),
        (pos2(rect.left() + nw, rect.top() + nw), nw, std::f32::consts::PI, 3.0 * std::f32::consts::FRAC_PI_2),
    ];
    let mut pts = Vec::with_capacity(4 * (segs + 1));
    for (center, rad, a0, a1) in corners {
        for i in 0..=segs {
            let t = i as f32 / segs as f32;
            let a = a0 + (a1 - a0) * t;
            pts.push(pos2(center.x + rad * a.cos(), center.y + rad * a.sin()));
        }
    }
    pts
}

fn draw_chumpy_logo(painter: &egui::Painter, rect: Rect, p: &M3Palette) {
    let c = rect.center();
    let rad = rect.width().min(rect.height()) * 0.44;
    let mut pts = Vec::with_capacity(32);
    for i in 0..32 {
        let theta = (i as f32 / 32.0) * std::f32::consts::TAU;
        let rx = theta.cos().signum() * theta.cos().abs().powf(0.62) * rad;
        let ry = theta.sin().signum() * theta.sin().abs().powf(0.62) * rad;
        // 45° rotated rounded diamond matching Chumpy logo
        let rot_x = (rx - ry) * 0.7071;
        let rot_y = (rx + ry) * 0.7071;
        pts.push(pos2(c.x + rot_x, c.y + rot_y));
    }
    painter.add(Shape::convex_polygon(pts, p.selected_row, Stroke::NONE));
    let globe_rect = Rect::from_center_size(c + vec2(-rad * 0.28, rad * 0.28), Vec2::splat(rad * 1.15));
    icons::paint(painter, globe_rect, Icon::Globe, p.primary);
}

fn pill_tag(ui: &mut egui::Ui, bg: Color32, fg: Color32, text: &str) {
    egui::Frame::new()
        .fill(bg)
        .corner_radius(CornerRadius::same(10))
        .stroke(Stroke::NONE)
        .inner_margin(egui::Margin::symmetric(8, 2))
        .show(ui, |ui| {
            ui.label(RichText::new(text).size(11.0).strong().color(fg));
        });
}

fn p_banner(ui: &mut egui::Ui, color: Color32, text: String, on_close: impl FnOnce()) {
    egui::Frame::new()
        .fill(color.linear_multiply(0.18))
        .corner_radius(CornerRadius::same(14))
        .stroke(Stroke::NONE)
        .inner_margin(egui::Margin::symmetric(14, 9))
        .show(ui, |ui| {
            ui.horizontal(|ui| {
                ui.label(RichText::new(text).color(color).size(12.0));
                ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                    if ui.small_button("×").clicked() {
                        on_close();
                    }
                });
            });
        });
}

fn tonal_chip_selectable(ui: &mut egui::Ui, p: &M3Palette, selected: bool, label: &str) -> egui::Response {
    let btn = egui::Button::new(
        RichText::new(label)
            .size(12.0)
            .strong()
            .color(if selected { p.on_primary } else { p.on_surface_muted }),
    )
    .fill(if selected { p.primary } else { p.surface_high })
    .stroke(Stroke::NONE)
    .corner_radius(CornerRadius::same(14))
    .min_size(Vec2::new(0.0, 30.0));
    ui.add(btn)
}

pub fn icon_square_btn(
    ui: &mut egui::Ui,
    icon: Icon,
    bg: Color32,
    hover_bg: Color32,
    fg: Color32,
    side: f32,
    tooltip: &str,
) -> egui::Response {
    let (rect, resp) = ui.allocate_exact_size(Vec2::splat(side), Sense::click());
    let ps = if resp.is_pointer_button_down_on() { 0.92 } else { 1.0 };
    let drect = Rect::from_center_size(rect.center(), rect.size() * ps);
    let fill = if resp.hovered() { hover_bg } else { bg };
    if fill.a() > 0 {
        ui.painter()
            .rect_filled(drect, CornerRadius::same((side * 0.34).round() as u8), fill);
    }
    let icon_rect = Rect::from_center_size(drect.center(), Vec2::splat(side * 0.50));
    icons::paint(ui.painter(), icon_rect, icon, fg);
    resp.on_hover_text(tooltip)
}

fn spoof_happ_btn(ui: &mut egui::Ui, p: &M3Palette, active: bool, tooltip: &str) -> egui::Response {
    let (rect, resp) = ui.allocate_exact_size(Vec2::new(42.0, 38.0), Sense::click());
    let bg = if active {
        if resp.hovered() { p.primary_hover } else { p.primary }
    } else if resp.hovered() {
        p.surface_highest
    } else {
        p.surface_high
    };
    let fg = if active { p.on_primary } else { p.on_surface };
    ui.painter().rect_filled(rect, CornerRadius::same(12), bg);
    let c = rect.center();
    let st = Stroke::new(3.0, fg);
    ui.painter().line_segment([pos2(c.x - 4.0, c.y - 8.5), pos2(c.x - 7.5, c.y + 8.5)], st);
    ui.painter().line_segment([pos2(c.x + 7.5, c.y - 8.5), pos2(c.x + 4.0, c.y + 8.5)], st);
    ui.painter().line_segment([pos2(c.x - 5.5, c.y), pos2(c.x + 5.5, c.y)], Stroke::new(2.8, fg));
    resp.on_hover_text(tooltip)
}

fn spoof_text_btn(
    ui: &mut egui::Ui,
    p: &M3Palette,
    active: bool,
    label: &str,
    width: f32,
    tooltip: &str,
) -> egui::Response {
    let (rect, resp) = ui.allocate_exact_size(Vec2::new(width, 38.0), Sense::click());
    let bg = if active {
        if resp.hovered() { p.primary_hover } else { p.primary }
    } else if resp.hovered() {
        p.surface_highest
    } else {
        p.surface_high
    };
    let fg = if active { p.on_primary } else { p.on_surface };
    ui.painter().rect_filled(rect, CornerRadius::same(12), bg);
    ui.painter().text(rect.center(), Align2::CENTER_CENTER, label, FontId::new(12.5, FontFamily::Proportional), fg);
    resp.on_hover_text(tooltip)
}

fn spoof_ban_btn(ui: &mut egui::Ui, p: &M3Palette, active: bool, tooltip: &str) -> egui::Response {
    let (rect, resp) = ui.allocate_exact_size(Vec2::new(42.0, 38.0), Sense::click());
    let bg = if active {
        if resp.hovered() { p.primary_hover } else { p.primary }
    } else if resp.hovered() {
        p.surface_highest
    } else {
        p.surface_high
    };
    let fg = if active { p.on_primary } else { p.on_surface_muted };
    ui.painter().rect_filled(rect, CornerRadius::same(12), bg);
    icons::paint(ui.painter(), Rect::from_center_size(rect.center(), Vec2::splat(18.0)), Icon::Ban, fg);
    resp.on_hover_text(tooltip)
}

fn time_of_day_greeting(ru: bool) -> &'static str {
    let hour = Local::now().hour();
    if ru {
        match hour {
            5..=11 => "Доброе утро",
            12..=17 => "Добрый день",
            18..=22 => "Добрый вечер",
            _ => "Доброй ночи",
        }
    } else {
        match hour {
            5..=11 => "Good morning",
            12..=17 => "Good afternoon",
            18..=22 => "Good evening",
            _ => "Good night",
        }
    }
}

fn format_updated_hm(ts_ms: i64, ru: bool) -> Option<String> {
    if ts_ms <= 0 {
        return None;
    }
    let dt = Local.timestamp_millis_opt(ts_ms).single()?;
    Some(if ru {
        format!("Обновлена в {:02}:{:02}", dt.hour(), dt.minute())
    } else {
        format!("Updated at {:02}:{:02}", dt.hour(), dt.minute())
    })
}

fn format_ping_badge(ping_ms: Option<i64>, p: &M3Palette, ru: bool) -> (String, Color32) {
    let col = match ping_tier(ping_ms) {
        PingTier::Good => p.ping_good,
        PingTier::Medium => p.ping_mid,
        PingTier::Bad => p.ping_bad,
        PingTier::None => p.on_surface_muted,
    };
    let unit = if ru { "мс" } else { "ms" };
    let text = match ping_ms {
        None => "—".to_string(),
        Some(PING_MEASURING) => "…".to_string(),
        Some(PING_FAILED) => "ERR".to_string(),
        Some(ms) => format!("{ms} {unit}"),
    };
    (text, col)
}

fn draw_progress_bar(ui: &mut egui::Ui, progress: f32, fg: Color32, bg: Color32) {
    let (rect, _) = ui.allocate_exact_size(Vec2::new(ui.available_width(), 6.0), Sense::hover());
    ui.painter().rect_filled(rect, CornerRadius::same(3), bg);
    let fill_w = (rect.width() * progress.clamp(0.0, 1.0)).max(0.0);
    if fill_w > 0.0 {
        ui.painter().rect_filled(Rect::from_min_size(rect.min, Vec2::new(fill_w, rect.height())), CornerRadius::same(3), fg);
    }
}

fn profile_dropdown(
    ui: &mut egui::Ui,
    id: &str,
    target: &mut Option<String>,
    profiles: &[&Profile],
    ru: bool,
    changed: &mut bool,
) {
    let label = target
        .as_deref()
        .and_then(|pid| profiles.iter().find(|p| p.id == pid).map(|p| strip_flags_from_remarks(&p.remarks)))
        .unwrap_or_else(|| if ru { "Не задано".to_string() } else { "Unset".to_string() });
    egui::ComboBox::from_id_salt(id).selected_text(label).show_ui(ui, |ui| {
        if ui.selectable_value(target, None, if ru { "Не задано" } else { "Unset" }).changed() {
            *changed = true;
        }
        for pr in profiles {
            if ui.selectable_value(target, Some(pr.id.clone()), strip_flags_from_remarks(&pr.remarks)).changed() {
                *changed = true;
            }
        }
    });
}

fn render_rule_list(ui: &mut egui::Ui, title: &str, list: &mut Vec<String>, draft: &mut String, changed: &mut bool) {
    ui.label(RichText::new(title).size(12.0).strong());
    ui.horizontal_wrapped(|ui| {
        ui.add(egui::TextEdit::singleline(draft).hint_text("domain.com / geosite:... / geoip:... / CIDR").desired_width(240.0));
        if ui.button("+").clicked() && !draft.trim().is_empty() {
            list.push(draft.trim().to_string());
            draft.clear();
            *changed = true;
        }
    });
    let mut rm = None;
    for (i, item) in list.iter().enumerate() {
        ui.horizontal(|ui| {
            ui.label(item);
            if ui.small_button("×").clicked() {
                rm = Some(i);
            }
        });
    }
    if let Some(i) = rm {
        list.remove(i);
        *changed = true;
    }
}

#[allow(dead_code)]
fn _keep_app_settings(_: AppSettings) {}
#[allow(dead_code)]
fn _keep_sub(_: Subscription) {}
