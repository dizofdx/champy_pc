pub mod flags;
pub mod icons;
pub mod kawase_blur;
pub mod modals;
pub mod stats;
pub mod theme;
pub mod wallpaper;
pub mod widgets;

use crate::controller::{BackendCmd, BackendHandle, SharedState};
use champy_core::auto_switch::PhysicalTransport;
use champy_core::link_utils::{extract_country_code, now_epoch_seconds, now_millis, strip_flags_from_remarks};
use champy_core::model::{
    format_bytes_binary, format_rate_bps, is_light_hour, normalize_bento_order, ping_tier,
    snap_ui_scale, validate_dns_server, Accent, AppSettings, BentoBlock, DnsPreset, FlagStyle,
    FontChoice, GeoDatabasePreset, GreetingMode, HeadingFontStyle, IconStyle, NavStyle, PingTier,
    ProcessSplitMode, Profile, ProfileType, RoutingMode, ServersSort, SpoofMode, Subscription,
    SurfaceMaterial, ThemeMode, ThemePresetV1, TunnelMode, TunnelState, UiLanguage, WallpaperFit,
    WfpLeakPreset, PING_FAILED, PING_MEASURING, STANDALONE_SUBSCRIPTION_ID,
};
use champy_core::security::{classify_import_uri, profile_to_share_link, ImportKind};
use champy_core::spoof::SpoofField;
use champy_core::storage::{filter_and_sort_profiles, resolve_balancer_members};
use champy_core::sub_headers::format_subscription_info;
use champy_win::elevation::ServiceInstallState;
use champy_win::hotkeys::{
    register_global_hotkey, unregister_global_hotkey, HOTKEY_ID_FASTEST_SERVER,
    HOTKEY_ID_TOGGLE_VPN,
};
use champy_win::process_picker::list_running_processes;
use champy_win::window::{
    apply_system_backdrop, is_window_maximized, make_hit_rect, HitTestRegions, NativeBackdrop,
    NativeWindowEvent, NcButton,
};
use chrono::{Local, TimeZone, Timelike};
use egui::epaint::{Mesh, Vertex};
use egui::{
    pos2, vec2, Align, Align2, Color32, CornerRadius, FontFamily, FontId, Layout, Pos2, Rect,
    RichText, Sense, Shape, Stroke, Vec2, ViewportCommand,
};
use flags::FlagCache;
use icons::Icon;
use kawase_blur::KawaseBlur;
use std::collections::HashMap;
use std::sync::{Arc, Mutex};
use theme::M3Palette;
use wallpaper::WallpaperEngine;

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

#[derive(Clone)]
pub enum TrayAction {
    ShowMain,
    ToggleConnect,
    SwitchMode(TunnelMode),
    SwitchRouting(RoutingMode),
    SelectProfile(String),
    Quit,
}

#[derive(Clone)]
pub struct FadeBackdrop {
    pub canvas: Color32,
    pub scrim: f32,
    pub wallpaper: Option<FrostedBg>,
    pub transparent_mica: bool,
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
    tray_actions: Arc<Mutex<HashMap<tray_icon::menu::MenuId, TrayAction>>>,
    last_tray_sig: String,
    hwnd_raw: isize,
    hit_regions: Arc<Mutex<HitTestRegions>>,
    snap_installed: bool,
    initial_transparent: bool,
    last_applied_backdrop: Option<(SurfaceMaterial, bool)>,
    last_icon_state: Option<(IconStyle, bool, [u8; 3], u8)>,
    last_ui_scale: f32,
    last_specular: bool,
    last_hotkeys: Option<(String, String)>,
    hotkey_error: Option<String>,
    pending_startup_uri: Option<String>,
    show_theme_import_modal: bool,
    theme_import_buf: String,
    theme_export_name: String,
    process_picker: modals::ProcessPickerState,
    qr_modal: modals::QrModalState,
    backup_modal: modals::BackupModalState,
    show_update_modal: bool,
    dns_custom_buf: String,
    dns_synced: bool,
    log_search: String,
    log_level: stats::LogLevelFilter,
    compact_window: bool,
    saved_window_size: [f32; 2],
    installed_font: FontChoice,
    flag_cache: FlagCache,
    wallpaper: WallpaperEngine,
    kawase: KawaseBlur,
    last_wallpaper_palette_tick: u64,
}

impl ChampyApp {
    #[allow(clippy::too_many_arguments)]
    pub fn new(
        backend: BackendHandle,
        tray_rx: std::sync::mpsc::Receiver<TrayAction>,
        tray_keepalive: Option<tray_icon::TrayIcon>,
        tray_actions: Arc<Mutex<HashMap<tray_icon::menu::MenuId, TrayAction>>>,
        startup_uri: Option<String>,
        start_minimized: bool,
        initial_font: FontChoice,
        hwnd_raw: isize,
        hit_regions: Arc<Mutex<HitTestRegions>>,
        snap_installed: bool,
        initial_transparent: bool,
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
            tray_actions,
            last_tray_sig: String::new(),
            hwnd_raw,
            hit_regions,
            snap_installed,
            initial_transparent,
            last_applied_backdrop: None,
            last_icon_state: None,
            last_ui_scale: 0.0,
            last_specular: true,
            last_hotkeys: None,
            hotkey_error: None,
            pending_startup_uri: startup_uri,
            show_theme_import_modal: false,
            theme_import_buf: String::new(),
            theme_export_name: "My Chumpy Theme".to_string(),
            process_picker: modals::ProcessPickerState::default(),
            qr_modal: modals::QrModalState::default(),
            backup_modal: modals::BackupModalState::default(),
            show_update_modal: false,
            dns_custom_buf: String::new(),
            dns_synced: false,
            log_search: String::new(),
            log_level: stats::LogLevelFilter::default(),
            compact_window: false,
            saved_window_size: [1080.0, 700.0],
            installed_font: initial_font,
            flag_cache: FlagCache::default(),
            wallpaper: WallpaperEngine::default(),
            kawase: KawaseBlur::default(),
            last_wallpaper_palette_tick: 0,
        }
    }

    fn paint_global_backdrop(
        &self,
        ctx: &egui::Context,
        full_rect: Rect,
        p: &M3Palette,
        ui_cfg: &champy_core::model::UiSettings,
    ) -> (Option<FrostedBg>, Option<FrostedBg>) {
        let painter = ctx.layer_painter(egui::LayerId::background());
        let is_mica_like = matches!(
            ui_cfg.surface_material,
            SurfaceMaterial::WindowsMica | SurfaceMaterial::WindowsAcrylic
        );

        if is_mica_like && self.initial_transparent {
            // Leave background transparent so Windows 11 DWM Mica/Acrylic shines through WGL.
            return (None, None);
        }

        painter.rect_filled(full_rect, 0.0, p.canvas);

        if is_mica_like {
            // Fallback atmospheric glow if window wasn't started transparent yet.
            paint_ambient_glow(&painter, full_rect, p);
            return (None, None);
        }

        if let (Some(tex), Some((draw_rect, uv))) = (
            self.wallpaper.main_tex.as_ref(),
            self.wallpaper
                .compute_uv(full_rect, ui_cfg.wallpaper_fit, ui_cfg.wallpaper_focal),
        ) {
            painter.image(tex.id(), draw_rect, uv, Color32::WHITE);
            widgets::vignette_overlay(&painter, full_rect, ui_cfg.wallpaper_vignette);
            let alpha = (ui_cfg.wallpaper_scrim.clamp(0.20, 0.90) * 255.0) as u8;
            let scrim_col = Color32::from_rgba_unmultiplied(p.canvas.r(), p.canvas.g(), p.canvas.b(), alpha);
            painter.rect_filled(full_rect, 0.0, scrim_col);

            // Schedule real-time 2-pass GPU Kawase Blur before any frosted panel samples blur_tex.
            let blur_fg = self.wallpaper.blur_tex.as_ref().map(|btex| {
                if !self.kawase.is_failed() && ui_cfg.surface_material == SurfaceMaterial::LiquidGlass {
                    painter.add(self.kawase.make_paint_callback(
                        Rect::from_min_size(full_rect.min, Vec2::splat(1.0)),
                        tex.id(),
                        btex.id(),
                        ui_cfg.blur_strength.clamp(2.0, 24.0),
                        self.wallpaper.version_tick,
                    ));
                }
                FrostedBg {
                    tex_id: btex.id(),
                    screen_rect: draw_rect,
                    uv_rect: uv,
                }
            });
            let wp_fg = FrostedBg {
                tex_id: tex.id(),
                screen_rect: draw_rect,
                uv_rect: uv,
            };
            return (blur_fg, Some(wp_fg));
        }

        paint_ambient_glow(&painter, full_rect, p);
        (None, None)
    }

    fn render_titlebar(
        &mut self,
        ui: &mut egui::Ui,
        ctx: &egui::Context,
        p: &M3Palette,
        ru: bool,
        nav_style: NavStyle,
    ) {
        let bar_h = 36.0;
        let (bar_rect, bar_resp) =
            ui.allocate_exact_size(Vec2::new(ui.available_width(), bar_h), Sense::drag());
        let ppp = ctx.pixels_per_point();
        let maximized = is_window_maximized(self.hwnd_raw);

        // Minimalist right-aligned window controls: — | □/❐ | ×
        let btn_w = 44.0;
        let close_rect = Rect::from_min_size(pos2(bar_rect.right() - btn_w, bar_rect.top()), vec2(btn_w, bar_h));
        let max_rect = Rect::from_min_size(pos2(close_rect.left() - btn_w, bar_rect.top()), vec2(btn_w, bar_h));
        let min_rect = Rect::from_min_size(pos2(max_rect.left() - btn_w, bar_rect.top()), vec2(btn_w, bar_h));

        let (nc_hov, nc_prs) = self
            .hit_regions
            .lock()
            .map(|r| (r.nc_hovered, r.nc_pressed))
            .unwrap_or((None, None));

        // Subtle left brand mark when using BottomPill navigation (no sidebar logo)
        if nav_style == NavStyle::BottomPill {
            let logo_r = Rect::from_center_size(pos2(bar_rect.left() + 26.0, bar_rect.center().y), Vec2::splat(22.0));
            draw_chumpy_logo(ui.painter(), logo_r, p);
            ui.painter().text(
                pos2(bar_rect.left() + 44.0, bar_rect.center().y),
                Align2::LEFT_CENTER,
                "Chumpy",
                FontId::proportional(13.0),
                p.on_surface_muted,
            );
        }

        // Compact vertical window mode toggle (`420x680` <-> previous size)
        let compact_rect = Rect::from_min_size(pos2(min_rect.left() - btn_w, bar_rect.top()), vec2(btn_w, bar_h));
        let r_compact = ui.interact(compact_rect, egui::Id::unique("cap_btn_compact"), Sense::click());
        if r_compact.hovered() {
            ui.painter().rect_filled(compact_rect, CornerRadius::ZERO, p.on_surface.linear_multiply(0.10));
        }
        icons::paint(
            ui.painter(),
            Rect::from_center_size(compact_rect.center(), Vec2::splat(13.0)),
            Icon::CompactPanel,
            if self.compact_window { p.primary } else { p.on_surface_muted },
        );
        if r_compact
            .on_hover_text(if self.compact_window {
                if ru { "Обычный размер окна" } else { "Normal window size" }
            } else if ru {
                "Компактный режим (420×680)"
            } else {
                "Compact mode (420×680)"
            })
            .clicked()
        {
            if !self.compact_window {
                let sz = ctx.input(|i| i.viewport().inner_rect.map(|r| [r.width(), r.height()]).unwrap_or([1080.0, 700.0]));
                self.saved_window_size = sz;
                self.compact_window = true;
                ctx.send_viewport_cmd(ViewportCommand::MinInnerSize(vec2(380.0, 560.0)));
                ctx.send_viewport_cmd(ViewportCommand::InnerSize(vec2(420.0, 680.0)));
            } else {
                self.compact_window = false;
                ctx.send_viewport_cmd(ViewportCommand::MinInnerSize(vec2(880.0, 600.0)));
                ctx.send_viewport_cmd(ViewportCommand::InnerSize(vec2(
                    self.saved_window_size[0].max(880.0),
                    self.saved_window_size[1].max(600.0),
                )));
            }
        }

        // Update physical hit-test regions for Win32 SetWindowSubclass (Win11 Snap Layouts!)
        if let Ok(mut hr) = self.hit_regions.lock() {
            hr.titlebar_height_px = (bar_h * ppp).round() as i32;
            hr.resize_border_px = (6.0 * ppp).round() as i32;
            hr.min_btn = Some(make_hit_rect(min_rect.left(), min_rect.top(), min_rect.right(), min_rect.bottom(), ppp));
            hr.max_btn = Some(make_hit_rect(max_rect.left(), max_rect.top(), max_rect.right(), max_rect.bottom(), ppp));
            hr.close_btn = Some(make_hit_rect(close_rect.left(), close_rect.top(), close_rect.right(), close_rect.bottom(), ppp));
            hr.drag_excluded.clear();
            hr.drag_excluded.push(make_hit_rect(compact_rect.left(), compact_rect.top(), compact_rect.right(), compact_rect.bottom(), ppp));
        }

        let draw_cap_btn = |rect: Rect, kind: NcButton, icon: Icon, is_close: bool| -> egui::Response {
            let resp = ui.interact(rect, egui::Id::unique(("cap_btn", kind as u8)), Sense::click());
            let hovered = resp.hovered() || nc_hov == Some(kind);
            let pressed = resp.is_pointer_button_down_on() || nc_prs == Some(kind);
            let bg = if pressed {
                if is_close { Color32::from_rgb(0xB8, 0x2A, 0x2A) } else { p.surface_highest }
            } else if hovered {
                if is_close { Color32::from_rgb(0xD8, 0x3B, 0x3B) } else { p.on_surface.linear_multiply(0.10) }
            } else {
                Color32::TRANSPARENT
            };
            let fg = if is_close && (hovered || pressed) {
                Color32::WHITE
            } else if hovered {
                p.on_surface
            } else {
                p.on_surface_muted
            };
            if bg.a() > 0 {
                ui.painter().rect_filled(rect, CornerRadius::ZERO, bg);
            }
            icons::paint(ui.painter(), Rect::from_center_size(rect.center(), Vec2::splat(13.0)), icon, fg);
            resp
        };

        let r_min = draw_cap_btn(min_rect, NcButton::Min, Icon::WinMin, false)
            .on_hover_text(if ru { "Свернуть" } else { "Minimize" });
        let r_max = draw_cap_btn(
            max_rect,
            NcButton::Max,
            if maximized { Icon::WinRestore } else { Icon::WinMax },
            false,
        )
        .on_hover_text(if maximized {
            if ru { "Восстановить" } else { "Restore" }
        } else if ru {
            "Развернуть"
        } else {
            "Maximize"
        });
        let r_close = draw_cap_btn(close_rect, NcButton::Close, Icon::Close, true)
            .on_hover_text(if ru { "Закрыть" } else { "Close" });

        // Fallback click/drag handling when Win32 subclass isn't active
        if !self.snap_installed {
            if r_min.clicked() {
                ctx.send_viewport_cmd(ViewportCommand::Minimized(true));
            }
            if r_max.clicked() {
                ctx.send_viewport_cmd(ViewportCommand::Maximized(!maximized));
            }
            if r_close.clicked() {
                ctx.send_viewport_cmd(ViewportCommand::Close);
            }
            if bar_resp.drag_started() {
                ctx.send_viewport_cmd(ViewportCommand::StartDrag);
            }
        }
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
                TrayAction::SwitchRouting(rm) => {
                    let mut s = snap.settings.clone();
                    s.connection.routing_mode = rm;
                    snap.settings = s.clone();
                    self.backend.send(BackendCmd::SaveSettings(s));
                }
                TrayAction::SelectProfile(id) => {
                    self.backend.send(BackendCmd::SelectProfile(id));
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
        rail_mode: bool,
    ) {
        let ru = lang == UiLanguage::Ru;
        ui.vertical(|ui| {
            ui.add_space(10.0);
            if rail_mode {
                ui.vertical_centered(|ui| {
                    let (logo_r, _) = ui.allocate_exact_size(Vec2::splat(34.0), Sense::hover());
                    draw_chumpy_logo(ui.painter(), logo_r, p);
                });
            } else {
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
            }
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
                let sel_t = ctx.animate_bool_with_time_and_easing(
                    egui::Id::unique(("nav_sel", t as u8)),
                    selected,
                    0.20 * motion_scale,
                    theme::ease_m3_standard,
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
                if rail_mode {
                    icons::paint(
                        ui.painter(),
                        Rect::from_center_size(draw_rect.center(), Vec2::splat(18.0)),
                        icon,
                        icon_col,
                    );
                } else {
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
                }
                let final_resp = if rail_mode { resp.on_hover_text(label) } else { resp };
                if final_resp.clicked() && self.tab != t {
                    self.tab = t;
                    self.tab_changed_at = ctx.input(|i| i.time);
                }
                ui.add_space(2.0);
            }

            ui.with_layout(Layout::bottom_up(if rail_mode { Align::Center } else { Align::LEFT }), |ui| {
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
                let dot_c = match st.service_state {
                    ServiceInstallState::Running => p.ping_good,
                    ServiceInstallState::Stopped => p.ping_mid,
                    ServiceInstallState::NotInstalled => p.on_surface_subtle,
                };
                if rail_mode {
                    let (dr, dresp) = ui.allocate_exact_size(Vec2::splat(16.0), Sense::hover());
                    ui.painter().circle_filled(dr.center(), 4.0, dot_c);
                    dresp.on_hover_text(svc_text);
                } else {
                    ui.horizontal(|ui| {
                        let (dr, _) = ui.allocate_exact_size(Vec2::splat(8.0), Sense::hover());
                        ui.painter().circle_filled(dr.center(), 3.2, dot_c);
                        ui.label(RichText::new(svc_text).size(10.5).color(p.on_surface_subtle));
                    });
                }
            });
        });
    }

    fn render_bottom_pill_nav(
        &mut self,
        ctx: &egui::Context,
        p: &M3Palette,
        lang: UiLanguage,
        frosted: Option<&FrostedBg>,
        motion_scale: f32,
    ) {
        let ru = lang == UiLanguage::Ru;
        egui::Area::new(egui::Id::unique("floating_bottom_pill_nav"))
            .order(egui::Order::Foreground)
            .anchor(Align2::CENTER_BOTTOM, vec2(0.0, -14.0))
            .show(ctx, |ui| {
                let fill = if frosted.is_some() { p.card_glass } else { p.surface_low };
                draw_frosted_panel_radius(
                    ui,
                    fill,
                    CornerRadius::same(28),
                    egui::Margin::symmetric(10, 6),
                    frosted,
                    |ui| {
                        ui.horizontal(|ui| {
                            ui.spacing_mut().item_spacing.x = 6.0;
                            for (t, icon, label) in [
                                (Tab::Home, Icon::Home, if ru { "Главная" } else { "Home" }),
                                (Tab::Servers, Icon::Globe, if ru { "Серверы" } else { "Servers" }),
                                (Tab::Routing, Icon::Route, if ru { "Маршруты" } else { "Routing" }),
                                (Tab::Stats, Icon::Stats, if ru { "Статистика" } else { "Stats" }),
                                (Tab::Settings, Icon::Settings, if ru { "Настройки" } else { "Settings" }),
                            ] {
                                let sel = self.tab == t;
                                let sel_t = ctx.animate_bool_with_time_and_easing(
                                    egui::Id::unique(("pill_nav_sel", t as u8)),
                                    sel,
                                    0.20 * motion_scale,
                                    theme::ease_m3_standard,
                                );
                                let w = if sel { 112.0 } else { 44.0 };
                                let (rect, resp) = ui.allocate_exact_size(Vec2::new(w, 40.0), Sense::click());
                                let bg = theme::lerp_color(Color32::TRANSPARENT, p.primary, sel_t);
                                let fg = theme::lerp_color(p.on_surface_muted, p.on_primary, sel_t);
                                ui.painter().rect_filled(rect, CornerRadius::same(20), bg);
                                if sel {
                                    icons::paint(
                                        ui.painter(),
                                        Rect::from_center_size(pos2(rect.left() + 20.0, rect.center().y), Vec2::splat(16.0)),
                                        icon,
                                        fg,
                                    );
                                    ui.painter().text(
                                        pos2(rect.left() + 34.0, rect.center().y),
                                        Align2::LEFT_CENTER,
                                        label,
                                        FontId::proportional(12.5),
                                        fg,
                                    );
                                } else {
                                    icons::paint(
                                        ui.painter(),
                                        Rect::from_center_size(rect.center(), Vec2::splat(17.0)),
                                        icon,
                                        fg,
                                    );
                                }
                                if resp.on_hover_text(label).clicked() && self.tab != t {
                                    self.tab = t;
                                    self.tab_changed_at = ctx.input(|i| i.time);
                                }
                            }
                        });
                    },
                );
            });
    }

    #[allow(clippy::too_many_arguments)]
    fn render_home(
        &mut self,
        ui: &mut egui::Ui,
        ctx: &egui::Context,
        p: &M3Palette,
        st: &SharedState,
        frosted: Option<&FrostedBg>,
        fade_bg: &FadeBackdrop,
        motion_scale: f32,
        extra_bottom_pad: f32,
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

        let scroll_out = egui::ScrollArea::vertical().id_salt("home_scroll").auto_shrink([false, false]).show(ui, |ui| {
            ui.add_space(6.0);
            if st.settings.ui.greeting_mode != GreetingMode::Hidden {
                ui.label(RichText::new("Chumpy").size(13.5).strong().color(p.primary));
                let g_text = match st.settings.ui.greeting_mode {
                    GreetingMode::Auto => time_of_day_greeting(ru).to_string(),
                    GreetingMode::Custom => {
                        let t = st.settings.ui.custom_greeting.trim();
                        if t.is_empty() { time_of_day_greeting(ru).to_string() } else { t.to_string() }
                    }
                    GreetingMode::Hidden => String::new(),
                };
                let g_font = match st.settings.ui.heading_font_style {
                    HeadingFontStyle::Serif => FontId::new(40.0, FontFamily::Name("display".into())),
                    HeadingFontStyle::Sans => FontId::new(36.0, FontFamily::Proportional),
                };
                ui.label(RichText::new(g_text).font(g_font).color(p.on_surface));
                ui.add_space(10.0);
            }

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
                        if let Some(prof) = selected_profile.filter(|pr| pr.profile_type == ProfileType::Balancer) {
                            flags::draw_balancer_badge(
                                ui,
                                ctx,
                                "home_hero",
                                up,
                                48.0,
                                p.primary,
                                p.on_primary,
                                p.surface_high,
                                p.on_surface,
                                motion_scale,
                            );
                            let _ = prof;
                        } else {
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
                        }
                        ui.add_space(8.0);
                        ui.vertical(|ui| {
                            let src_name = selected_sub
                                .map(|s| format!("{} →", s.name))
                                .unwrap_or_else(|| if ru { "Вручную →".to_string() } else { "Manual →".to_string() });
                            ui.label(RichText::new(src_name).size(12.0).color(p.on_surface_muted));
                            if let Some(prof) = selected_profile {
                                let clean_name = display_profile_remark(&prof.remarks, st.settings.connection.unmerge_configs);
                                flags::render_remark_with_emojis(
                                    ui,
                                    ctx,
                                    &mut app.flag_cache,
                                    &clean_name,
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

                ui.add_space(6.0);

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

                if st.kill_switch_active && !up {
                    ui.add_space(8.0);
                    egui::Frame::new()
                        .fill(p.ping_bad.linear_multiply(0.18))
                        .corner_radius(CornerRadius::same(12))
                        .stroke(Stroke::NONE)
                        .inner_margin(egui::Margin::symmetric(12, 7))
                        .show(ui, |ui| {
                            ui.label(
                                RichText::new(if ru {
                                    "Kill Switch активен — прямой трафик заблокирован"
                                } else {
                                    "Kill Switch active — direct traffic is blocked"
                                })
                                .size(12.0)
                                .strong()
                                .color(p.ping_bad),
                            );
                        });
                }

                // Quick action chips for selected node (Speedtest + QR code)
                if let Some(prof) = selected_profile {
                    ui.add_space(8.0);
                    ui.horizontal_wrapped(|ui| {
                        ui.spacing_mut().item_spacing = vec2(6.0, 6.0);
                        let testing = st.speedtest_profile_id.as_deref() == Some(prof.id.as_str());
                        let sp_lbl = if testing {
                            if ru { "■ Стоп тест" } else { "■ Cancel test" }.to_string()
                        } else if let Some(mbps) = st.speedtest_results_mbps.get(&prof.id) {
                            format!("{mbps:.1} Mbps")
                        } else if ru {
                            "Тест скорости".to_string()
                        } else {
                            "Speedtest".to_string()
                        };
                        if tonal_chip_selectable(ui, p, testing, &sp_lbl).clicked() {
                            if testing {
                                app.backend.send(BackendCmd::CancelSpeedtest);
                            } else {
                                app.backend.send(BackendCmd::StartSpeedtest(prof.id.clone()));
                            }
                        }
                        if prof.profile_type != ProfileType::Balancer {
                            if let Some(link) = profile_to_share_link(prof) {
                                if tonal_chip_selectable(ui, p, false, if ru { "QR-код" } else { "QR code" }).clicked() {
                                    app.qr_modal.show(display_profile_remark(&prof.remarks, st.settings.connection.unmerge_configs), link);
                                }
                            }
                        }
                    });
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

            let bento = st.settings.ui.home_bento.clone();
            let bento_order = normalize_bento_order(&st.settings.ui.bento_order);
            let draw_side_col = |app: &mut ChampyApp, ui: &mut egui::Ui| {
                ui.spacing_mut().item_spacing.y = 12.0;
                for block in &bento_order {
                    match block {
                        BentoBlock::Subscription => {
                            draw_frosted_panel(ui, card_fill, 26, 20, frosted, |ui| {
                                ui.set_width(ui.available_width());
                                if wide && !bento.show_sparkline && !bento.show_quick_toggles && !bento.show_exit_ip && !bento.show_session {
                                    ui.set_min_height(128.0);
                                }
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
                                            ui.label(RichText::new(&sub.name).size(16.0).strong().color(p.on_surface));
                                            if let Some(upd) = format_updated_hm(sub.last_updated_at, ru) {
                                                ui.label(RichText::new(upd).size(11.5).color(p.on_surface_subtle));
                                            }
                                        });
                                        ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                                            if let Some(days) = &info.days_label {
                                                ui.label(
                                                    RichText::new(days)
                                                        .size(22.0)
                                                        .strong()
                                                        .color(if info.is_expired { p.ping_bad } else { p.primary }),
                                                );
                                            }
                                        });
                                    });
                                    ui.add_space(10.0);
                                    if let Some(traffic) = &info.traffic_label {
                                        ui.label(RichText::new(traffic).size(13.0).color(p.on_surface_muted));
                                    } else if sub.total_bytes <= 0 && !info.is_expired {
                                        ui.label(
                                            RichText::new(if ru { "Безлимитный трафик" } else { "Unlimited traffic" })
                                                .size(13.0)
                                                .color(p.on_surface_muted),
                                        );
                                    }
                                    if let Some(progress) = info.progress {
                                        let bar_col = if info.is_expired || progress < 0.25 {
                                            p.ping_bad
                                        } else if progress < 0.45 {
                                            p.ping_mid
                                        } else {
                                            p.primary
                                        };
                                        ui.add_space(10.0);
                                        draw_progress_bar(ui, progress, bar_col, p.surface_highest);
                                    }
                                } else {
                                    ui.label(
                                        RichText::new(if ru { "Подписка" } else { "Subscription" })
                                            .size(16.0)
                                            .strong()
                                            .color(p.on_surface),
                                    );
                                    ui.add_space(4.0);
                                    ui.label(
                                        RichText::new(if ru { "Нет активной подписки" } else { "No active subscription" })
                                            .size(13.0)
                                            .color(p.on_surface_muted),
                                    );
                                    ui.add_space(10.0);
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
                        }
                        BentoBlock::Sparkline if bento.show_sparkline => {
                            draw_frosted_panel(ui, card_fill, 22, 14, frosted, |ui| {
                                ui.set_width(ui.available_width());
                                let now = now_millis();
                                let start = now - 60_000;
                                let samples: Vec<_> = st.traffic_history.iter().filter(|s| s.ts_ms >= start).collect();
                                let peak = samples.iter().map(|s| s.down_bps.max(s.up_bps)).max().unwrap_or(0);
                                ui.horizontal(|ui| {
                                    ui.label(RichText::new(if ru { "Скорость · 60 с" } else { "Speed · 60s" }).size(12.0).strong().color(p.on_surface));
                                    ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                                        ui.label(
                                            RichText::new(format!("↓ {} · ↑ {}", format_rate_bps(if up { st.telemetry.down_bps } else { 0 }), format_rate_bps(if up { st.telemetry.up_bps } else { 0 })))
                                                .size(11.0)
                                                .color(p.on_surface_muted),
                                        );
                                    });
                                });
                                ui.add_space(6.0);
                                let (rect, _) = ui.allocate_exact_size(Vec2::new(ui.available_width(), 44.0), Sense::hover());
                                let painter = ui.painter();
                                painter.rect_filled(rect, CornerRadius::same(10), p.surface_low.linear_multiply(0.55));
                                if samples.len() >= 2 {
                                    let y_max = (peak.max(1024) as f32) * 1.15;
                                    let mut d_pts = Vec::with_capacity(samples.len());
                                    let mut u_pts = Vec::with_capacity(samples.len());
                                    for s in &samples {
                                        let tx = ((s.ts_ms - start) as f32 / 60_000.0).clamp(0.0, 1.0);
                                        let x = rect.left() + 4.0 + tx * (rect.width() - 8.0);
                                        let yd = rect.bottom() - 4.0 - (s.down_bps as f32 / y_max).clamp(0.0, 1.0) * (rect.height() - 8.0);
                                        let yu = rect.bottom() - 4.0 - (s.up_bps as f32 / y_max).clamp(0.0, 1.0) * (rect.height() - 8.0);
                                        d_pts.push(pos2(x, yd));
                                        u_pts.push(pos2(x, yu));
                                    }
                                    painter.add(Shape::line(d_pts, Stroke::new(2.0, p.primary)));
                                    painter.add(Shape::line(u_pts, Stroke::new(1.6, p.tx_warm)));
                                } else {
                                    painter.text(
                                        rect.center(),
                                        Align2::CENTER_CENTER,
                                        if up { if ru { "Сбор данных…" } else { "Sampling…" } } else if ru { "Нет трафика" } else { "Idle" },
                                        FontId::proportional(11.0),
                                        p.on_surface_subtle,
                                    );
                                }
                            });
                        }
                        BentoBlock::QuickToggles if bento.show_quick_toggles => {
                            draw_frosted_panel(ui, card_fill, 22, 14, frosted, |ui| {
                                ui.set_width(ui.available_width());
                                ui.horizontal_wrapped(|ui| {
                                    ui.spacing_mut().item_spacing = vec2(6.0, 6.0);
                                    let bypass_ru = st.settings.connection.routing_mode == RoutingMode::BypassRu;
                                    if tonal_chip_selectable(ui, p, bypass_ru, if ru { "Обход РФ" } else { "Bypass RU" }).clicked() {
                                        let mut s = st.settings.clone();
                                        s.connection.routing_mode = if bypass_ru { RoutingMode::Disabled } else { RoutingMode::BypassRu };
                                        app.backend.send(BackendCmd::SaveSettings(s));
                                    }
                                    if tonal_chip_selectable(ui, p, st.settings.connection.bypass_lan, "LAN").clicked() {
                                        let mut s = st.settings.clone();
                                        s.connection.bypass_lan = !s.connection.bypass_lan;
                                        app.backend.send(BackendCmd::SaveSettings(s));
                                    }
                                    if tonal_chip_selectable(ui, p, st.settings.connection.kill_switch_enabled, "Kill Switch").clicked() {
                                        app.backend.send(BackendCmd::SetKillSwitch(!st.settings.connection.kill_switch_enabled));
                                    }
                                    let sp_on = st.settings.connection.spoof.mode != SpoofMode::Off;
                                    let sp_lbl = match st.settings.connection.spoof.mode {
                                        SpoofMode::Happ => "Happ",
                                        SpoofMode::Incy => "INCY",
                                        SpoofMode::Off => if ru { "Спуф: выкл" } else { "Spoof: off" },
                                    };
                                    if tonal_chip_selectable(ui, p, sp_on, sp_lbl).clicked() {
                                        let mut s = st.settings.clone();
                                        let next = match s.connection.spoof.mode {
                                            SpoofMode::Happ => SpoofMode::Incy,
                                            SpoofMode::Incy => SpoofMode::Off,
                                            SpoofMode::Off => SpoofMode::Happ,
                                        };
                                        s.connection.spoof.mode = next;
                                        s.connection.spoof_mode = next;
                                        app.backend.send(BackendCmd::SaveSettings(s));
                                    }
                                });
                                if up && st.active_tunnel_settings_dirty {
                                    ui.add_space(6.0);
                                    if tonal_chip_selectable(
                                        ui,
                                        p,
                                        true,
                                        if ru { "↻ Применить (переподключить)" } else { "↻ Apply (reconnect)" },
                                    )
                                    .clicked()
                                    {
                                        app.backend.send(BackendCmd::Disconnect);
                                        app.backend.send(BackendCmd::Connect);
                                    }
                                }
                            });
                        }
                        BentoBlock::ExitIp if bento.show_exit_ip => {
                            draw_frosted_panel(ui, card_fill, 22, 14, frosted, |ui| {
                                ui.set_width(ui.available_width());
                                ui.horizontal(|ui| {
                                    ui.vertical(|ui| {
                                        ui.label(RichText::new(if ru { "Выходной IP" } else { "Exit IP" }).size(12.0).strong().color(p.on_surface));
                                        if !up {
                                            ui.label(RichText::new(if ru { "Только при активном VPN" } else { "Connect VPN first" }).size(11.5).color(p.on_surface_subtle));
                                        } else if st.exit_ip_loading {
                                            ui.label(RichText::new(if ru { "Проверка через SOCKS5h…" } else { "Checking via SOCKS5h…" }).size(11.5).color(p.on_surface_muted));
                                        } else if let Some(info) = &st.exit_ip {
                                            let shown_ip = if bento.mask_exit_ip { "•••.•••.•••.•••".to_string() } else { info.ip.clone() };
                                            ui.label(RichText::new(shown_ip).size(13.5).strong().color(p.on_surface));
                                            let loc = [info.city.as_deref(), info.country.as_deref()]
                                                .into_iter()
                                                .flatten()
                                                .filter(|s| !s.is_empty())
                                                .collect::<Vec<_>>()
                                                .join(", ");
                                            if !loc.is_empty() {
                                                ui.label(RichText::new(loc).size(11.0).color(p.on_surface_muted));
                                            }
                                        } else if let Some(err) = &st.exit_ip_error {
                                            ui.label(RichText::new(err).size(11.0).color(p.ping_bad));
                                        } else {
                                            ui.label(RichText::new(if ru { "Нажмите обновить" } else { "Click refresh" }).size(11.5).color(p.on_surface_muted));
                                        }
                                    });
                                    ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                                        ui.spacing_mut().item_spacing.x = 6.0;
                                        if icon_square_btn(
                                            ui,
                                            Icon::Refresh,
                                            p.surface_high,
                                            p.surface_highest,
                                            if up { p.primary } else { p.on_surface_subtle },
                                            30.0,
                                            if ru { "Обновить Exit IP" } else { "Refresh Exit IP" },
                                        )
                                        .clicked()
                                            && up
                                            && !st.exit_ip_loading
                                        {
                                            app.backend.send(BackendCmd::FetchExitIp);
                                        }
                                        if icon_square_btn(
                                            ui,
                                            if bento.mask_exit_ip { Icon::EyeOff } else { Icon::Eye },
                                            p.surface_high,
                                            p.surface_highest,
                                            p.on_surface_muted,
                                            30.0,
                                            if bento.mask_exit_ip {
                                                if ru { "Показать IP" } else { "Show IP" }
                                            } else if ru {
                                                "Скрыть IP"
                                            } else {
                                                "Mask IP"
                                            },
                                        )
                                        .clicked()
                                        {
                                            let mut s = st.settings.clone();
                                            s.ui.home_bento.mask_exit_ip = !s.ui.home_bento.mask_exit_ip;
                                            app.backend.send(BackendCmd::SaveSettings(s));
                                        }
                                    });
                                });
                            });
                        }
                        BentoBlock::Session if bento.show_session => {
                            draw_frosted_panel(ui, card_fill, 22, 14, frosted, |ui| {
                                ui.set_width(ui.available_width());
                                let elapsed_s = if up {
                                    st.connected_at_ms
                                        .map(|t0| ((now_millis() - t0).max(0) / 1000) as u64)
                                        .unwrap_or(0)
                                } else {
                                    0
                                };
                                let hrs = elapsed_s / 3600;
                                let mins = (elapsed_s % 3600) / 60;
                                let secs = elapsed_s % 60;
                                ui.horizontal(|ui| {
                                    ui.label(RichText::new(if ru { "Текущая сессия" } else { "Current session" }).size(12.0).strong().color(p.on_surface));
                                    ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                                        ui.label(
                                            RichText::new(format!("{hrs:02}:{mins:02}:{secs:02}"))
                                                .monospace()
                                                .size(12.5)
                                                .strong()
                                                .color(if up { p.primary } else { p.on_surface_subtle }),
                                        );
                                    });
                                });
                                ui.add_space(4.0);
                                ui.label(
                                    RichText::new(format!(
                                        "↓ {}   ·   ↑ {}",
                                        format_bytes_binary(st.session_rx_bytes.min(i64::MAX as u64) as i64),
                                        format_bytes_binary(st.session_tx_bytes.min(i64::MAX as u64) as i64)
                                    ))
                                    .size(11.5)
                                    .color(p.on_surface_muted),
                                );
                            });
                        }
                        _ => {}
                    }
                }
            };

            if wide {
                let total_w = ui.available_width();
                let left_w = (total_w * 0.58).floor();
                let right_w = (total_w - left_w - 14.0).max(240.0);
                ui.horizontal_top(|ui| {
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
            ui.add_space(28.0 + extra_bottom_pad);
        });
        paint_scroll_edge_fade(ui.painter(), &scroll_out, fade_bg);
    }

    #[allow(clippy::too_many_arguments)]
    fn render_servers(
        &mut self,
        ui: &mut egui::Ui,
        ctx: &egui::Context,
        p: &M3Palette,
        st: &SharedState,
        frosted: Option<&FrostedBg>,
        fade_bg: &FadeBackdrop,
        motion_scale: f32,
        extra_bottom_pad: f32,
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

        // 3. M3 Expressive segmented server list (`gap: 3px`, fixed geometry — zero jump on select)
        let count = visible.len();
        let compact = st.settings.ui.compact_server_list;
        let row_height = if compact { 56.0 } else { 70.0 };
        let row_pad_y: i8 = if compact { 8 } else { 9 };
        let badge_side = if compact { 34.0 } else { 42.0 };
        let row_inner_h = (row_height - 2.0 * row_pad_y as f32).max(20.0);
        let row_idle_fill = if frosted.is_some() {
            Color32::from_rgba_unmultiplied(p.card_glass.r(), p.card_glass.g(), p.card_glass.b(), 230)
        } else {
            p.surface
        };
        let selected_id = st.settings.connection.selected_profile_id.clone();

        ui.scope(|ui| {
            ui.spacing_mut().item_spacing.y = 3.0;
            let scroll_out = egui::ScrollArea::vertical()
                .id_salt("servers_scroll")
                .auto_shrink([false, false])
                .show_rows(ui, row_height, count, |ui, range| {
                    for idx in range {
                        let prof = &visible[idx];
                        let is_sel = selected_id.as_deref() == Some(prof.id.as_str());
                        let sel_t = ctx.animate_bool_with_time_and_easing(
                            egui::Id::unique(("srv_sel_morph", prof.id.as_str())),
                            is_sel,
                            0.20 * motion_scale,
                            theme::ease_m3_standard,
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
                        let bg = theme::lerp_color(row_idle_fill, p.selected_row, sel_t);
                        let fg = p.on_surface;
                        let sub_fg = if is_sel { p.on_surface.linear_multiply(0.82) } else { p.on_surface_muted };
                        let cc = extract_country_code(&prof.remarks);

                        // Individual scrolling server rows use clean translucent tonal fill without
                        // per-row backdrop blur meshes, avoiding subpixel edge halos and flicker.
                        let resp = draw_frosted_panel_radius(
                            ui,
                            bg,
                            radius,
                            egui::Margin::symmetric(14, row_pad_y),
                            None,
                            |ui| {
                                ui.set_min_height(row_inner_h);
                                ui.set_max_height(row_inner_h);
                                ui.horizontal(|ui| {
                                    if prof.profile_type == ProfileType::Balancer {
                                        flags::draw_balancer_badge(
                                            ui,
                                            ctx,
                                            &prof.id,
                                            is_sel,
                                            badge_side,
                                            p.primary,
                                            p.on_primary,
                                            p.surface_high,
                                            p.on_surface,
                                            motion_scale,
                                        );
                                    } else {
                                        flags::draw_scalloped_flag_badge(
                                            ui,
                                            ctx,
                                            &mut self.flag_cache,
                                            flag_style,
                                            &prof.id,
                                            cc.as_deref(),
                                            is_sel,
                                            badge_side,
                                            p.primary,
                                            p.surface_high,
                                            p.on_surface,
                                            motion_scale,
                                        );
                                    }
                                    ui.add_space(6.0);
                                    ui.vertical(|ui| {
                                        ui.horizontal(|ui| {
                                            let shown_remark = display_profile_remark(&prof.remarks, unmerged);
                                            flags::render_remark_with_emojis(
                                                ui,
                                                ctx,
                                                &mut self.flag_cache,
                                                &shown_remark,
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
                                        if !compact {
                                            let subtitle = if prof.profile_type == ProfileType::Balancer {
                                                let n = resolve_balancer_members(prof, &st.profiles).len();
                                                if ru {
                                                    format!("Автовыбор · {n} серв.")
                                                } else {
                                                    format!("Auto-select · {n} servers")
                                                }
                                            } else if mask {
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
                                        let testing = st.speedtest_profile_id.as_deref() == Some(prof.id.as_str());
                                        if icon_square_btn(
                                            ui,
                                            Icon::Speed,
                                            Color32::TRANSPARENT,
                                            p.surface_highest,
                                            if testing { p.ping_mid } else { p.on_surface_muted },
                                            26.0,
                                            if testing {
                                                if ru { "Отменить тест скорости" } else { "Cancel speedtest" }
                                            } else if ru {
                                                "Тест скорости"
                                            } else {
                                                "Speedtest"
                                            },
                                        )
                                        .clicked()
                                        {
                                            if testing {
                                                self.backend.send(BackendCmd::CancelSpeedtest);
                                            } else {
                                                self.backend.send(BackendCmd::StartSpeedtest(prof.id.clone()));
                                            }
                                        }
                                        if prof.profile_type != ProfileType::Balancer {
                                            if let Some(link) = profile_to_share_link(prof) {
                                                if icon_square_btn(
                                                    ui,
                                                    Icon::QrCode,
                                                    Color32::TRANSPARENT,
                                                    p.surface_highest,
                                                    p.on_surface_muted,
                                                    26.0,
                                                    if ru { "QR-код и ссылка" } else { "QR code & link" },
                                                )
                                                .clicked()
                                                {
                                                    self.qr_modal.show(display_profile_remark(&prof.remarks, unmerged), link);
                                                }
                                            }
                                        }
                                        if let Some(mbps) = st.speedtest_results_mbps.get(&prof.id) {
                                            ui.label(RichText::new(format!("{mbps:.1} Mbps")).size(11.0).color(p.primary));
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
                    }
                    ui.add_space(28.0 + extra_bottom_pad);
                });
            paint_scroll_edge_fade(ui.painter(), &scroll_out, fade_bg);
        });
    }

    #[allow(clippy::too_many_arguments)]
    fn render_routing(
        &mut self,
        ui: &mut egui::Ui,
        ctx: &egui::Context,
        p: &M3Palette,
        st: &SharedState,
        frosted: Option<&FrostedBg>,
        fade_bg: &FadeBackdrop,
        extra_bottom_pad: f32,
    ) {
        let ru = st.settings.ui.language == UiLanguage::Ru;
        let card_fill = if frosted.is_some() { p.card_glass } else { p.surface };
        let mut s = st.settings.clone();
        let mut changed = false;

        let scroll_out = egui::ScrollArea::vertical().id_salt("routing_scroll").auto_shrink([false, false]).show(ui, |ui| {
            ui.add_space(6.0);
            draw_frosted_panel(ui, card_fill, 24, 18, frosted, |ui| {
                ui.set_width(ui.available_width());
                ui.label(RichText::new(if ru { "Режим маршрутизации" } else { "Routing mode" }).size(15.0).strong());
                ui.add_space(8.0);
                ui.horizontal_wrapped(|ui| {
                    ui.spacing_mut().item_spacing = vec2(6.0, 6.0);
                    for mode in RoutingMode::ALL {
                        let lbl = if ru { mode.label_ru() } else { mode.label_en() };
                        let sel = s.connection.routing_mode == *mode;
                        let flag_tex = mode.region().and_then(|cc| self.flag_cache.get_or_load(ctx, cc));
                        let lead_icon = match mode {
                            RoutingMode::Disabled => Some(Icon::Globe),
                            RoutingMode::Global => Some(Icon::Route),
                            _ => None,
                        };
                        let has_lead = mode.region().is_some() || lead_icon.is_some();
                        let fg = if sel { p.on_primary } else { p.on_surface_muted };
                        let galley = ui.painter().layout_no_wrap(
                            lbl.to_string(),
                            FontId::proportional(12.0),
                            fg,
                        );
                        let chip_w = 20.0 + galley.size().x + if has_lead { 21.0 } else { 0.0 };
                        let (rect, resp) = ui.allocate_exact_size(Vec2::new(chip_w, 30.0), Sense::click());
                        let bg = if sel {
                            if resp.hovered() { p.primary_hover } else { p.primary }
                        } else if resp.hovered() {
                            p.surface_highest
                        } else {
                            p.surface_high
                        };
                        ui.painter().rect_filled(rect, CornerRadius::same(14), bg);
                        let mut tx = rect.left() + 10.0;
                        if let Some(tex) = flag_tex {
                            let fr = Rect::from_center_size(pos2(tx + 7.5, rect.center().y), Vec2::splat(15.0));
                            ui.painter().image(
                                tex.id(),
                                fr,
                                Rect::from_min_max(pos2(0.0, 0.0), pos2(1.0, 1.0)),
                                Color32::WHITE,
                            );
                            tx += 21.0;
                        } else if let Some(cc) = mode.region() {
                            let fr = Rect::from_center_size(pos2(tx + 7.5, rect.center().y), vec2(15.0, 11.0));
                            flags::draw_flag_in_rect(ui.painter(), fr, Some(cc), p.surface_highest, fg);
                            tx += 21.0;
                        } else if let Some(icon) = lead_icon {
                            let ir = Rect::from_center_size(pos2(tx + 7.0, rect.center().y), Vec2::splat(13.5));
                            icons::paint(ui.painter(), ir, icon, fg);
                            tx += 21.0;
                        }
                        ui.painter().galley(
                            pos2(tx, rect.center().y - galley.size().y * 0.5),
                            galley,
                            fg,
                        );
                        if resp.clicked() {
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
                toggle_row_inline(ui, p, if ru { "Kill Switch (WFP — блокировать прямой трафик)" } else { "Kill Switch (WFP — block direct traffic)" }, &mut s.connection.kill_switch_enabled, Icon::Ban, &mut changed);
                if st.kill_switch_active {
                    ui.label(RichText::new(if ru { "● WFP Kill Switch активен" } else { "● WFP Kill Switch active" }).size(11.5).color(p.ping_good));
                }
                ui.add_space(4.0);
                toggle_row_inline(ui, p, if ru { "FakeDNS (198.18.0.0/15)" } else { "FakeDNS (198.18.0.0/15)" }, &mut s.connection.enable_fakedns, Icon::Globe, &mut changed);
                ui.add_space(6.0);
                if !self.dns_synced {
                    self.dns_custom_buf = s.connection.tun_dns.join(", ");
                    self.dns_synced = true;
                }
                let active_dns_preset = DnsPreset::detect(&s.connection.tun_dns);
                ui.horizontal_wrapped(|ui| {
                    ui.spacing_mut().item_spacing = vec2(6.0, 6.0);
                    ui.label(RichText::new("DNS:").color(p.on_surface_muted));
                    for preset in DnsPreset::ALL {
                        if tonal_chip_selectable(ui, p, active_dns_preset == *preset, preset.label(ru)).clicked() {
                            if *preset != DnsPreset::Custom {
                                s.connection.tun_dns = preset.servers().iter().map(|x| x.to_string()).collect();
                                self.dns_custom_buf = s.connection.tun_dns.join(", ");
                                changed = true;
                            } else {
                                s.connection.tun_dns = vec![];
                            }
                        }
                    }
                });
                ui.add_space(4.0);
                ui.horizontal_wrapped(|ui| {
                    if m3_input_pill(ui, p, &mut self.dns_custom_buf, "1.1.1.1, https://dns.quad9.net/dns-query", 320.0).changed() {
                        let parsed: Vec<String> = self
                            .dns_custom_buf
                            .split([',', ';', ' '])
                            .map(str::trim)
                            .filter(|x| validate_dns_server(x))
                            .map(str::to_string)
                            .collect();
                        if !parsed.is_empty() {
                            s.connection.tun_dns = parsed;
                            changed = true;
                        }
                    }
                });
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
                ui.add_space(4.0);
            });

            ui.add_space(14.0);
            draw_frosted_panel(ui, card_fill, 24, 18, frosted, |ui| {
                ui.set_width(ui.available_width());
                ui.label(RichText::new(if ru { "Гео-базы (geoip.dat / geosite.dat)" } else { "Geodata (geoip.dat / geosite.dat)" }).size(15.0).strong());
                ui.add_space(4.0);
                let geo_total = (st.geo_sizes.0 + st.geo_sizes.1) as i64;
                let updated_txt = if s.connection.geo_last_updated_ms > 0 {
                    format_updated_hm(s.connection.geo_last_updated_ms, ru).unwrap_or_default()
                } else if ru {
                    "Не обновлялись из приложения".to_string()
                } else {
                    "Bundled version".to_string()
                };
                ui.label(
                    RichText::new(format!("{} · {updated_txt}", format_bytes_binary(geo_total)))
                        .size(11.5)
                        .color(p.on_surface_muted),
                );
                ui.add_space(6.0);
                ui.horizontal_wrapped(|ui| {
                    ui.spacing_mut().item_spacing = vec2(6.0, 6.0);
                    for preset in GeoDatabasePreset::ALL {
                        if tonal_chip_selectable(ui, p, s.connection.geo_preset == *preset, preset.label(ru)).clicked() {
                            s.connection.geo_preset = *preset;
                            changed = true;
                        }
                    }
                    if tonal_chip_selectable(
                        ui,
                        p,
                        st.geo_updating,
                        if st.geo_updating {
                            if ru { "Обновление…" } else { "Updating…" }
                        } else if ru {
                            "Обновить сейчас"
                        } else {
                            "Update now"
                        },
                    )
                    .clicked()
                        && !st.geo_updating
                    {
                        self.backend.send(BackendCmd::UpdateGeodata(s.connection.geo_preset));
                    }
                });
                ui.add_space(6.0);
                toggle_row_inline(
                    ui,
                    p,
                    if ru { "Автообновление раз в 7 дней" } else { "Auto-update every 7 days" },
                    &mut s.connection.geo_auto_update,
                    Icon::Refresh,
                    &mut changed,
                );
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
                    if ui.button(if ru { "Выбрать из запущенных…" } else { "Pick running…" }).clicked() {
                        self.process_picker.entries = list_running_processes();
                        self.process_picker.search.clear();
                        self.process_picker.open = true;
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

            ui.add_space(28.0 + extra_bottom_pad);
        });
        paint_scroll_edge_fade(ui.painter(), &scroll_out, fade_bg);

        if changed {
            self.backend.send(BackendCmd::SaveSettings(s));
        }
    }

    #[allow(clippy::too_many_arguments)]
    fn render_settings(
        &mut self,
        ui: &mut egui::Ui,
        ctx: &egui::Context,
        p: &M3Palette,
        st: &SharedState,
        frosted: Option<&FrostedBg>,
        fade_bg: &FadeBackdrop,
        motion_scale: f32,
        extra_bottom_pad: f32,
    ) {
        let ru = st.settings.ui.language == UiLanguage::Ru;
        let card_fill = if frosted.is_some() { p.card_glass } else { p.surface };
        let sticky_fill = if frosted.is_some() {
            Color32::from_rgba_unmultiplied(p.card_glass.r(), p.card_glass.g(), p.card_glass.b(), (p.card_glass.a().saturating_add(16)).min(242))
        } else {
            p.surface
        };

        // Full-width sticky glass sub-tab bar (no side gaps)
        draw_frosted_panel_radius(
            ui,
            sticky_fill,
            CornerRadius::same(22),
            egui::Margin::symmetric(8, 7),
            frosted,
            |ui| {
                ui.set_width(ui.available_width());
                ui.horizontal(|ui| {
                    let count = 3.0_f32;
                    let gap = 6.0_f32;
                    let tab_w = ((ui.available_width() - gap * (count - 1.0)) / count).max(110.0);
                    ui.spacing_mut().item_spacing.x = gap;
                    for (sub, icon, lbl) in [
                        (SettingsSubTab::Appearance, Icon::Palette, if ru { "Интерфейс" } else { "Appearance" }),
                        (SettingsSubTab::Connection, Icon::Network, if ru { "Подключение" } else { "Connection" }),
                        (SettingsSubTab::About, Icon::Info, if ru { "О приложении" } else { "About" }),
                    ] {
                        let sel = self.settings_sub == sub;
                        let sel_t = ctx.animate_bool_with_time_and_easing(
                            egui::Id::unique(("settings_sub_sel", sub as u8)),
                            sel,
                            0.18 * motion_scale,
                            theme::ease_m3_standard,
                        );
                        let (rect, resp) = ui.allocate_exact_size(Vec2::new(tab_w, 36.0), Sense::click());
                        let idle_bg = if resp.hovered() { p.surface_high } else { Color32::TRANSPARENT };
                        let bg = theme::lerp_color(idle_bg, p.primary, sel_t);
                        let fg = theme::lerp_color(p.on_surface_muted, p.on_primary, sel_t);
                        ui.painter().rect_filled(rect, CornerRadius::same(16), bg);
                        let text_w = ui.painter().layout_no_wrap(lbl.to_string(), FontId::proportional(13.0), fg).size().x;
                        let group_w = 15.0 + 7.0 + text_w;
                        let gx = rect.center().x - group_w * 0.5;
                        icons::paint(
                            ui.painter(),
                            Rect::from_center_size(pos2(gx + 7.5, rect.center().y), Vec2::splat(15.0)),
                            icon,
                            fg,
                        );
                        ui.painter().text(
                            pos2(gx + 22.0, rect.center().y),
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
            },
        );

        ui.add_space(4.0);
        let sub_t = (((ctx.input(|i| i.time) - self.settings_sub_changed_at) / (0.20 * motion_scale as f64)) as f32).clamp(0.0, 1.0);
        if sub_t < 1.0 {
            ctx.request_repaint_after(std::time::Duration::from_millis(16));
        }
        let sub_ease = theme::ease_m3_standard(sub_t);
        let mut s = st.settings.clone();
        let mut changed = false;

        ui.scope(|ui| {
            ui.set_opacity(sub_t.powf(0.75));
            ui.add_space((1.0 - sub_ease) * 10.0);
            match self.settings_sub {
                SettingsSubTab::Appearance => {
                    self.render_settings_appearance(ui, p, &mut s, &mut changed, ru, card_fill, frosted, fade_bg, extra_bottom_pad);
                }
                SettingsSubTab::Connection => {
                    self.render_settings_connection(ui, ctx, p, st, &mut s, &mut changed, ru, card_fill, frosted, fade_bg, motion_scale, extra_bottom_pad);
                }
                SettingsSubTab::About => {
                    self.render_settings_about(ui, ctx, p, st, &mut s, &mut changed, ru, card_fill, frosted, fade_bg, extra_bottom_pad);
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
        fade_bg: &FadeBackdrop,
        extra_bottom_pad: f32,
    ) {
        let scroll_out = egui::ScrollArea::vertical().id_salt("settings_appearance_scroll").auto_shrink([false, false]).show(ui, |ui| {
            ui.add_space(12.0);
            ui.spacing_mut().item_spacing.y = 3.0;

            // Theme presets & Export / Import
            seg_panel(ui, card_fill, true, false, frosted, |ui| {
                ui.set_width(ui.available_width());
                ui.horizontal(|ui| {
                    ui.label(RichText::new(if ru { "Пресеты тем" } else { "Theme presets" }).size(14.5).strong().color(p.on_surface));
                    ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                        ui.spacing_mut().item_spacing.x = 6.0;
                        if icon_square_btn(
                            ui,
                            Icon::UploadFile,
                            p.surface_high,
                            p.surface_highest,
                            p.on_surface,
                            34.0,
                            if ru { "Импорт темы (JSON или строка)" } else { "Import theme (JSON or code)" },
                        )
                        .clicked()
                        {
                            self.theme_import_buf.clear();
                            self.show_theme_import_modal = true;
                        }
                        if icon_square_btn(
                            ui,
                            Icon::DownloadFile,
                            p.surface_high,
                            p.surface_highest,
                            p.on_surface,
                            34.0,
                            if ru { "Экспорт темы в .json" } else { "Export theme to .json" },
                        )
                        .clicked()
                        {
                            let preset = ThemePresetV1::from_ui(&s.ui, &self.theme_export_name);
                            if let Ok(json) = preset.export_json() {
                                if let Some(path) = rfd::FileDialog::new()
                                    .add_filter("Chumpy Theme", &["json"])
                                    .set_file_name("chumpy-theme.json")
                                    .save_file()
                                {
                                    let res = std::fs::write(&path, json);
                                    if let Ok(mut g) = self.backend.shared.lock() {
                                        match res {
                                            Ok(()) => g.status_toast = Some(if ru { "Тема экспортирована в JSON".to_string() } else { "Theme exported to JSON".to_string() }),
                                            Err(e) => g.error_banner = Some(format!("Export failed: {e}")),
                                        }
                                    }
                                }
                            }
                        }
                        if icon_square_btn(
                            ui,
                            Icon::Copy,
                            p.surface_high,
                            p.surface_highest,
                            p.on_surface,
                            34.0,
                            if ru { "Копировать код темы (champy-theme:v1:…)" } else { "Copy theme code (champy-theme:v1:…)" },
                        )
                        .clicked()
                        {
                            let preset = ThemePresetV1::from_ui(&s.ui, &self.theme_export_name);
                            if let Ok(code) = preset.export_compact() {
                                if let Ok(mut cb) = arboard::Clipboard::new() {
                                    let _ = cb.set_text(code);
                                }
                                if let Ok(mut g) = self.backend.shared.lock() {
                                    g.status_toast = Some(if ru { "Код темы скопирован в буфер".to_string() } else { "Theme code copied".to_string() });
                                }
                            }
                        }
                    });
                });
                ui.add_space(6.0);
                ui.horizontal_wrapped(|ui| {
                    ui.spacing_mut().item_spacing = vec2(6.0, 6.0);
                    for preset in ThemePresetV1::built_ins() {
                        let active = s.ui.surface_material == preset.surface_material
                            && s.ui.accent == preset.accent
                            && s.ui.theme_mode == preset.theme_mode;
                        if tonal_chip_selectable(ui, p, active, &preset.name).clicked() {
                            preset.apply_to(&mut s.ui);
                            *changed = true;
                        }
                    }
                });
            });

            // Material & Navigation style
            seg_panel(ui, card_fill, false, false, frosted, |ui| {
                ui.set_width(ui.available_width());
                ui.label(RichText::new(if ru { "Материал поверхностей" } else { "Surface material" }).size(14.0).strong());
                ui.add_space(6.0);
                ui.horizontal_wrapped(|ui| {
                    ui.spacing_mut().item_spacing = vec2(6.0, 6.0);
                    for (mat, lbl) in [
                        (SurfaceMaterial::LiquidGlass, if ru { "Liquid Glass" } else { "Liquid Glass" }),
                        (SurfaceMaterial::WindowsMica, "Windows Mica"),
                        (SurfaceMaterial::WindowsAcrylic, "Windows Acrylic"),
                        (SurfaceMaterial::SolidM3, "Solid M3"),
                        (SurfaceMaterial::Amoled, "AMOLED"),
                    ] {
                        if tonal_chip_selectable(ui, p, s.ui.surface_material == mat, lbl).clicked() {
                            s.ui.surface_material = mat;
                            s.ui.amoled = mat == SurfaceMaterial::Amoled;
                            s.ui.frosted_glass = mat == SurfaceMaterial::LiquidGlass;
                            if mat == SurfaceMaterial::Amoled {
                                s.ui.theme_mode = ThemeMode::Amoled;
                            } else if s.ui.theme_mode == ThemeMode::Amoled {
                                s.ui.theme_mode = ThemeMode::Dark;
                            }
                            *changed = true;
                        }
                    }
                });
                let wants_mica = matches!(s.ui.surface_material, SurfaceMaterial::WindowsMica | SurfaceMaterial::WindowsAcrylic);
                if wants_mica && !self.initial_transparent {
                    ui.add_space(4.0);
                    ui.label(
                        RichText::new(if ru {
                            "Для прозрачности Mica/Acrylic перезапустите приложение. Пока используется фоновая подсветка."
                        } else {
                            "Restart the app to enable native Mica/Acrylic transparency. Using ambient glow fallback."
                        })
                        .size(11.0)
                        .color(p.ping_mid),
                    );
                } else if wants_mica {
                    ui.add_space(4.0);
                    ui.label(
                        RichText::new(if ru {
                            "Экспериментально: системный фон Windows 11 DWM заменяет обои."
                        } else {
                            "Experimental: native Windows 11 DWM backdrop replaces wallpaper."
                        })
                        .size(11.0)
                        .color(p.on_surface_subtle),
                    );
                }
            });

            seg_panel(ui, card_fill, false, true, frosted, |ui| {
                ui.set_width(ui.available_width());
                ui.horizontal(|ui| {
                    ui.label(RichText::new(if ru { "Навигация" } else { "Navigation" }).size(14.0).strong());
                    ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                        ui.spacing_mut().item_spacing.x = 6.0;
                        for (ns, lbl) in [
                            (NavStyle::BottomPill, if ru { "Нижняя pill" } else { "Bottom pill" }),
                            (NavStyle::Rail, if ru { "Узкая" } else { "Rail" }),
                            (NavStyle::Sidebar, if ru { "Сайдбар" } else { "Sidebar" }),
                        ] {
                            if tonal_chip_selectable(ui, p, s.ui.nav_style == ns, lbl).clicked() {
                                s.ui.nav_style = ns;
                                *changed = true;
                            }
                        }
                    });
                });
            });

            ui.add_space(12.0);

            // Colors card (System / Light / Dark + AMOLED)
            seg_panel(ui, card_fill, true, false, frosted, |ui| {
                ui.set_width(ui.available_width());
                ui.horizontal(|ui| {
                    ui.label(RichText::new(if ru { "Цвета" } else { "Colors" }).size(14.5).strong().color(p.on_surface));
                    ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                        ui.spacing_mut().item_spacing.x = 6.0;
                        let is_dark = s.ui.theme_mode == ThemeMode::Dark || s.ui.theme_mode == ThemeMode::Amoled || s.ui.amoled;
                        if toggle_icon_btn(ui, p, is_dark, Icon::Moon, if ru { "Тёмная тема" } else { "Dark theme" }).clicked() {
                            s.ui.theme_mode = ThemeMode::Dark;
                            if s.ui.surface_material == SurfaceMaterial::Amoled {
                                s.ui.surface_material = SurfaceMaterial::LiquidGlass;
                                s.ui.amoled = false;
                            }
                            *changed = true;
                        }
                        if toggle_icon_btn(ui, p, s.ui.theme_mode == ThemeMode::Light && !s.ui.amoled, Icon::Sun, if ru { "Светлая тема" } else { "Light theme" }).clicked() {
                            s.ui.theme_mode = ThemeMode::Light;
                            s.ui.amoled = false;
                            if s.ui.surface_material == SurfaceMaterial::Amoled {
                                s.ui.surface_material = SurfaceMaterial::LiquidGlass;
                            }
                            *changed = true;
                        }
                        if toggle_icon_btn(ui, p, s.ui.theme_mode == ThemeMode::System && !s.ui.amoled, Icon::Settings, if ru { "Как в Windows" } else { "System theme" }).clicked() {
                            s.ui.theme_mode = ThemeMode::System;
                            s.ui.amoled = false;
                            if s.ui.surface_material == SurfaceMaterial::Amoled {
                                s.ui.surface_material = SurfaceMaterial::LiquidGlass;
                            }
                            *changed = true;
                        }
                    });
                });
            });

            // Auto-extracted wallpaper palette (at front!) + preset accents + saturation
            seg_panel(ui, card_fill, false, true, frosted, |ui| {
                ui.set_width(ui.available_width());
                ui.horizontal_wrapped(|ui| {
                    ui.spacing_mut().item_spacing = vec2(8.0, 8.0);
                    for (idx, rgb) in s.ui.wallpaper_palette.iter().enumerate() {
                        let selected = s.ui.wallpaper_palette_index == Some(idx as u8);
                        let dot_col = Color32::from_rgb(rgb[0], rgb[1], rgb[2]);
                        let (r, resp) = ui.allocate_exact_size(Vec2::splat(34.0), Sense::click());
                        if selected {
                            ui.painter().circle_stroke(r.center(), 15.5, Stroke::new(2.2, p.primary));
                            ui.painter().circle_filled(r.center(), 11.5, dot_col);
                        } else {
                            ui.painter().circle_filled(r.center(), 13.0, dot_col);
                            ui.painter().circle_stroke(r.center(), 13.0, Stroke::new(1.0, p.on_surface.linear_multiply(0.18)));
                        }
                        let tip = if ru {
                            format!("Цвет из обоев #{} (#{:02X}{:02X}{:02X})", idx + 1, rgb[0], rgb[1], rgb[2])
                        } else {
                            format!("Wallpaper color #{} (#{:02X}{:02X}{:02X})", idx + 1, rgb[0], rgb[1], rgb[2])
                        };
                        if resp.on_hover_text(tip).clicked() {
                            s.ui.wallpaper_palette_index = Some(idx as u8);
                            *changed = true;
                        }
                    }
                    for acc in Accent::PRESETS {
                        let selected = s.ui.wallpaper_palette_index.is_none() && s.ui.accent == *acc;
                        let dot_col = match acc {
                            Accent::Mono => Color32::from_rgb(0x46, 0x46, 0x46),
                            Accent::Rainbow => Color32::from_rgb(0xE0, 0x86, 0xB8),
                            Accent::Adaptive => Color32::from_rgb(0x64, 0x9C, 0xE8),
                            Accent::Custom => {
                                let hx = champy_core::model::normalize_hex_color(&s.ui.custom_accent_hex);
                                let rv = u8::from_str_radix(&hx[1..3], 16).unwrap_or(0xC8);
                                let gv = u8::from_str_radix(&hx[3..5], 16).unwrap_or(0xDA);
                                let bv = u8::from_str_radix(&hx[5..7], 16).unwrap_or(0x9B);
                                Color32::from_rgb(rv, gv, bv)
                            }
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
                            s.ui.wallpaper_palette_index = None;
                            s.ui.accent = *acc;
                            *changed = true;
                        }
                    }
                });
                if s.ui.accent == Accent::Custom && s.ui.wallpaper_palette_index.is_none() {
                    ui.add_space(6.0);
                    ui.horizontal(|ui| {
                        ui.label(RichText::new("HEX:").size(12.5).color(p.on_surface_muted));
                        if m3_input_pill(ui, p, &mut s.ui.custom_accent_hex, "#C8DA9B", 110.0).changed() {
                            *changed = true;
                        }
                    });
                }
                ui.add_space(8.0);
                let sat_readout = format!("{}%", (s.ui.accent_saturation * 100.0).round() as i32);
                if widgets::m3_slider(
                    ui,
                    p,
                    "accent_sat",
                    &mut s.ui.accent_saturation,
                    0.0..=1.5,
                    if ru { "Насыщенность акцента" } else { "Accent saturation" }.to_string(),
                    sat_readout,
                )
                .changed()
                {
                    *changed = true;
                }
            });

            ui.add_space(12.0);

            // Live / Static Wallpaper card
            seg_panel(ui, card_fill, true, true, frosted, |ui| {
                ui.set_width(ui.available_width());
                ui.horizontal(|ui| {
                    ui.vertical(|ui| {
                        ui.label(RichText::new(if ru { "Обои (статика / GIF / WebP / MP4)" } else { "Wallpaper (Image / GIF / WebP / MP4)" }).size(14.5).strong().color(p.on_surface));
                        let sub_txt = if self.wallpaper.is_animated() {
                            if ru { "Живые обои · автопауза в трее и при сворачивании" } else { "Live wallpaper · auto-pauses when minimized or hidden" }
                        } else if ru {
                            "Фон позади карточек (при Mica/Acrylic скрыт)"
                        } else {
                            "Background behind cards (hidden under Mica/Acrylic)"
                        };
                        ui.label(RichText::new(sub_txt).size(11.5).color(p.on_surface_muted));
                    });
                    ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                        ui.spacing_mut().item_spacing.x = 6.0;
                        if s.ui.wallpaper_path.is_some()
                            && icon_square_btn(ui, Icon::Trash, p.surface_high, p.surface_highest, p.ping_bad, 38.0, if ru { "Убрать обои" } else { "Clear wallpaper" }).clicked()
                        {
                            s.ui.wallpaper_path = None;
                            s.ui.wallpaper_palette.clear();
                            s.ui.wallpaper_palette_index = None;
                            self.wallpaper.clear();
                            *changed = true;
                        }
                        if icon_square_btn(ui, Icon::Image, p.selected_row, p.selected_row_hover, p.primary, 38.0, if ru { "Выбрать изображение, GIF, WebP или MP4…" } else { "Choose image, GIF, WebP or MP4…" }).clicked() {
                            if let Some(path) = rfd::FileDialog::new()
                                .add_filter("Images & Video", &["png", "jpg", "jpeg", "webp", "gif", "mp4"])
                                .pick_file()
                            {
                                s.ui.wallpaper_path = Some(path.to_string_lossy().into_owned());
                                s.ui.wallpaper_palette_index = None;
                                *changed = true;
                            }
                        }
                    });
                });
                if let Some(err) = &self.wallpaper.last_error {
                    ui.add_space(4.0);
                    ui.label(RichText::new(err).size(11.5).color(p.ping_bad));
                }
                ui.add_space(8.0);
                let glass_readout = format!("{}%", (s.ui.glass_opacity * 100.0).round() as i32);
                if widgets::m3_slider(
                    ui,
                    p,
                    "glass_opacity",
                    &mut s.ui.glass_opacity,
                    0.35..=0.98,
                    if ru { "Плотность стекла" } else { "Glass opacity" }.to_string(),
                    glass_readout,
                )
                .changed()
                {
                    *changed = true;
                }
                if s.ui.wallpaper_path.is_some() {
                    let scrim_readout = format!("{}%", (s.ui.wallpaper_scrim * 100.0).round() as i32);
                    if widgets::m3_slider(
                        ui,
                        p,
                        "wp_scrim",
                        &mut s.ui.wallpaper_scrim,
                        0.25..=0.88,
                        if ru { "Затемнение обоев" } else { "Wallpaper scrim" }.to_string(),
                        scrim_readout,
                    )
                    .changed()
                    {
                        *changed = true;
                    }
                    let blur_readout = format!("{} px", s.ui.blur_strength.round() as i32);
                    if widgets::m3_slider(
                        ui,
                        p,
                        "wp_blur",
                        &mut s.ui.blur_strength,
                        2.0..=24.0,
                        if ru { "Размытие стекла" } else { "Glass blur" }.to_string(),
                        blur_readout,
                    )
                    .changed()
                    {
                        *changed = true;
                    }
                    let vig_readout = format!("{}%", (s.ui.wallpaper_vignette * 100.0).round() as i32);
                    if widgets::m3_slider(
                        ui,
                        p,
                        "wp_vignette",
                        &mut s.ui.wallpaper_vignette,
                        0.0..=0.90,
                        if ru { "Виньетка" } else { "Vignette" }.to_string(),
                        vig_readout,
                    )
                    .changed()
                    {
                        *changed = true;
                    }
                    ui.add_space(4.0);
                    ui.horizontal(|ui| {
                        ui.label(RichText::new(if ru { "Кадрирование" } else { "Fit" }).size(12.5).color(p.on_surface_muted));
                        ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                            ui.spacing_mut().item_spacing.x = 6.0;
                            if tonal_chip_selectable(ui, p, s.ui.wallpaper_fit == WallpaperFit::Contain, if ru { "Вписать" } else { "Contain" }).clicked() {
                                s.ui.wallpaper_fit = WallpaperFit::Contain;
                                *changed = true;
                            }
                            if tonal_chip_selectable(ui, p, s.ui.wallpaper_fit == WallpaperFit::Cover, if ru { "Заполнить" } else { "Cover" }).clicked() {
                                s.ui.wallpaper_fit = WallpaperFit::Cover;
                                *changed = true;
                            }
                        });
                    });
                    if s.ui.wallpaper_fit == WallpaperFit::Cover {
                        let fx_readout = format!("{}%", (s.ui.wallpaper_focal[0] * 100.0).round() as i32);
                        if widgets::m3_slider(
                            ui,
                            p,
                            "wp_focal_x",
                            &mut s.ui.wallpaper_focal[0],
                            0.0..=1.0,
                            if ru { "Фокус X" } else { "Focal X" }.to_string(),
                            fx_readout,
                        )
                        .changed()
                        {
                            *changed = true;
                        }
                        let fy_readout = format!("{}%", (s.ui.wallpaper_focal[1] * 100.0).round() as i32);
                        if widgets::m3_slider(
                            ui,
                            p,
                            "wp_focal_y",
                            &mut s.ui.wallpaper_focal[1],
                            0.0..=1.0,
                            if ru { "Фокус Y" } else { "Focal Y" }.to_string(),
                            fy_readout,
                        )
                        .changed()
                        {
                            *changed = true;
                        }
                    }
                }
            });

            ui.add_space(12.0);

            // Home Bento Builder & Personalization
            seg_toggle_row(
                ui,
                card_fill,
                true,
                false,
                frosted,
                p,
                if ru { "Спарклайн скорости на Главной" } else { "Home speed sparkline" },
                if ru { "Живой график ↓/↑ за последние 60 секунд" } else { "Live ↓/↑ graph for last 60 seconds" },
                Icon::Stats,
                &mut s.ui.home_bento.show_sparkline,
                changed,
            );
            seg_toggle_row(
                ui,
                card_fill,
                false,
                false,
                frosted,
                p,
                if ru { "Быстрые тумблеры на Главной" } else { "Home quick toggles" },
                if ru { "Обход РФ, LAN и спуффер в правой колонке" } else { "Bypass RU, LAN and spoofer pills" },
                Icon::Swap,
                &mut s.ui.home_bento.show_quick_toggles,
                changed,
            );
            seg_toggle_row(
                ui,
                card_fill,
                false,
                false,
                frosted,
                p,
                if ru { "Карточка выходного IP (опционально)" } else { "Exit IP card (opt-in)" },
                if ru { "Запрашивается строго через активный SOCKS5h прокси" } else { "Fetched strictly via active SOCKS5h tunnel" },
                Icon::Eye,
                &mut s.ui.home_bento.show_exit_ip,
                changed,
            );
            seg_toggle_row(
                ui,
                card_fill,
                false,
                false,
                frosted,
                p,
                if ru { "Счётчик текущей сессии" } else { "Current session card" },
                if ru { "Аптайм HH:MM:SS и трафик ↓/↑ за подключение" } else { "Uptime HH:MM:SS and session ↓/↑ bytes" },
                Icon::Clock,
                &mut s.ui.home_bento.show_session,
                changed,
            );
            seg_panel(ui, card_fill, false, false, frosted, |ui| {
                ui.set_width(ui.available_width());
                ui.label(RichText::new(if ru { "Порядок блоков правой колонки (Bento)" } else { "Home Bento block order" }).size(13.5).strong());
                ui.add_space(6.0);
                let mut order = normalize_bento_order(&s.ui.bento_order);
                let mut reordered = false;
                for i in 0..order.len() {
                    ui.horizontal(|ui| {
                        ui.label(RichText::new(order[i].label(ru)).size(12.5).color(p.on_surface));
                        ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                            ui.spacing_mut().item_spacing.x = 4.0;
                            if ui.add_enabled(i + 1 < order.len(), egui::Button::new("↓").corner_radius(CornerRadius::same(8))).clicked() {
                                order.swap(i, i + 1);
                                reordered = true;
                            }
                            if ui.add_enabled(i > 0, egui::Button::new("↑").corner_radius(CornerRadius::same(8))).clicked() {
                                order.swap(i, i - 1);
                                reordered = true;
                            }
                        });
                    });
                }
                if reordered {
                    s.ui.bento_order = order;
                    *changed = true;
                }
            });
            seg_panel(ui, card_fill, false, false, frosted, |ui| {
                ui.set_width(ui.available_width());
                ui.horizontal(|ui| {
                    ui.label(RichText::new(if ru { "Приветствие" } else { "Greeting" }).size(14.0).strong());
                    ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                        ui.spacing_mut().item_spacing.x = 6.0;
                        for (gm, lbl) in [
                            (GreetingMode::Hidden, if ru { "Скрыть" } else { "Hide" }),
                            (GreetingMode::Custom, if ru { "Своё" } else { "Custom" }),
                            (GreetingMode::Auto, if ru { "Авто" } else { "Auto" }),
                        ] {
                            if tonal_chip_selectable(ui, p, s.ui.greeting_mode == gm, lbl).clicked() {
                                s.ui.greeting_mode = gm;
                                *changed = true;
                            }
                        }
                    });
                });
                if s.ui.greeting_mode == GreetingMode::Custom {
                    ui.add_space(6.0);
                    if m3_input_pill(
                        ui,
                        p,
                        &mut s.ui.custom_greeting,
                        if ru { "Например: Привет, пилот" } else { "e.g. Welcome back" },
                        280.0,
                    )
                    .changed()
                    {
                        *changed = true;
                    }
                }
            });
            seg_panel(ui, card_fill, false, true, frosted, |ui| {
                ui.set_width(ui.available_width());
                ui.horizontal_wrapped(|ui| {
                    ui.spacing_mut().item_spacing = vec2(8.0, 6.0);
                    ui.label(RichText::new(if ru { "Заголовок:" } else { "Heading:" }).size(13.0).color(p.on_surface_muted));
                    if tonal_chip_selectable(ui, p, s.ui.heading_font_style == HeadingFontStyle::Serif, "Serif").clicked() {
                        s.ui.heading_font_style = HeadingFontStyle::Serif;
                        *changed = true;
                    }
                    if tonal_chip_selectable(ui, p, s.ui.heading_font_style == HeadingFontStyle::Sans, "Sans").clicked() {
                        s.ui.heading_font_style = HeadingFontStyle::Sans;
                        *changed = true;
                    }
                    ui.add_space(8.0);
                    ui.label(RichText::new(if ru { "Масштаб:" } else { "Scale:" }).size(13.0).color(p.on_surface_muted));
                    for (sc, lbl) in [(0.9_f32, "90%"), (1.0, "100%"), (1.1, "110%")] {
                        if tonal_chip_selectable(ui, p, (s.ui.ui_scale - sc).abs() < 0.02, lbl).clicked() {
                            s.ui.ui_scale = sc;
                            *changed = true;
                        }
                    }
                    ui.add_space(8.0);
                    ui.label(RichText::new(if ru { "Иконка:" } else { "Icon:" }).size(13.0).color(p.on_surface_muted));
                    for (ist, lbl) in [
                        (IconStyle::Color, if ru { "Цветная" } else { "Color" }),
                        (IconStyle::Mono, if ru { "Моно" } else { "Mono" }),
                        (IconStyle::Accent, if ru { "Акцент" } else { "Accent" }),
                    ] {
                        if tonal_chip_selectable(ui, p, s.ui.icon_style == ist, lbl).clicked() {
                            s.ui.icon_style = ist;
                            *changed = true;
                        }
                    }
                });
            });

            ui.add_space(12.0);

            // Segmented Appearance stack (Fonts, Flags, Glass highlights, Toggles)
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
                if ru { "Верхний блик стекла" } else { "Top glass highlight" },
                if ru { "Мягкий световой блик сверху карточек Liquid Glass" } else { "Subtle top sheen on Liquid Glass cards" },
                Icon::Blur,
                &mut s.ui.specular_highlight,
                changed,
            );
            seg_toggle_row(
                ui,
                card_fill,
                false,
                false,
                frosted,
                p,
                if ru { "Анимированная иконка трея" } else { "Animated tray icon" },
                if ru { "2–4 FPS при подключении, мягкий пульс при активном VPN, 0% в простое" } else { "Pulses while connecting/active, 0% CPU when idle" },
                Icon::Speed,
                &mut s.ui.animated_tray_icon,
                changed,
            );
            seg_panel(ui, card_fill, false, false, frosted, |ui| {
                ui.set_width(ui.available_width());
                ui.horizontal(|ui| {
                    ui.vertical(|ui| {
                        ui.label(RichText::new(if ru { "Слайд-шоу обоев" } else { "Wallpaper slideshow" }).size(14.0).strong());
                        let sub = s.ui.wallpaper_slideshow_dir.as_deref().unwrap_or(if ru { "Папка не выбрана" } else { "No folder selected" });
                        ui.label(RichText::new(sub).size(11.0).color(p.on_surface_muted));
                    });
                    ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                        ui.spacing_mut().item_spacing.x = 6.0;
                        if s.ui.wallpaper_slideshow_dir.is_some()
                            && icon_square_btn(ui, Icon::Trash, p.surface_high, p.surface_highest, p.ping_bad, 34.0, if ru { "Отключить слайд-шоу" } else { "Clear folder" }).clicked()
                        {
                            s.ui.wallpaper_slideshow_dir = None;
                            *changed = true;
                        }
                        if ui.button(if ru { "Папка…" } else { "Folder…" }).clicked() {
                            if let Some(dir) = rfd::FileDialog::new().pick_folder() {
                                s.ui.wallpaper_slideshow_dir = Some(dir.to_string_lossy().into_owned());
                                *changed = true;
                            }
                        }
                    });
                });
                if s.ui.wallpaper_slideshow_dir.is_some() {
                    ui.add_space(6.0);
                    let mut mins = s.ui.wallpaper_slideshow_minutes as f32;
                    let r_txt = format!("{} {}", s.ui.wallpaper_slideshow_minutes, if ru { "мин" } else { "min" });
                    if widgets::m3_slider(
                        ui,
                        p,
                        "wp_slide_min",
                        &mut mins,
                        1.0..=60.0,
                        if ru { "Интервал смены" } else { "Interval" }.to_string(),
                        r_txt,
                    )
                    .changed()
                    {
                        s.ui.wallpaper_slideshow_minutes = mins.round().clamp(1.0, 60.0) as u32;
                        *changed = true;
                    }
                }
            });
            seg_panel(ui, card_fill, false, false, frosted, |ui| {
                ui.set_width(ui.available_width());
                toggle_row_inline(
                    ui,
                    p,
                    if ru { "Тема по расписанию" } else { "Scheduled theme" },
                    &mut s.ui.theme_schedule_enabled,
                    Icon::Sun,
                    changed,
                );
                if s.ui.theme_schedule_enabled {
                    ui.add_space(6.0);
                    ui.horizontal_wrapped(|ui| {
                        ui.spacing_mut().item_spacing = vec2(8.0, 6.0);
                        ui.label(RichText::new(if ru { "Светлая с:" } else { "Light from:" }).size(12.0).color(p.on_surface_muted));
                        if ui.add(egui::DragValue::new(&mut s.ui.theme_light_start_hour).range(0..=23).suffix(":00")).changed() {
                            *changed = true;
                        }
                        ui.label(RichText::new(if ru { "Тёмная с:" } else { "Dark from:" }).size(12.0).color(p.on_surface_muted));
                        if ui.add(egui::DragValue::new(&mut s.ui.theme_dark_start_hour).range(0..=23).suffix(":00")).changed() {
                            *changed = true;
                        }
                    });
                }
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

            ui.add_space(28.0 + extra_bottom_pad);
        });
        paint_scroll_edge_fade(ui.painter(), &scroll_out, fade_bg);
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
        fade_bg: &FadeBackdrop,
        motion_scale: f32,
        extra_bottom_pad: f32,
    ) {
        if !self.ports_synced {
            self.http_port_buf = s.connection.http_port.to_string();
            self.socks_port_buf = s.connection.socks_port.to_string();
            self.ports_synced = true;
        }

        let scroll_out = egui::ScrollArea::vertical().id_salt("settings_connection_scroll").auto_shrink([false, false]).show(ui, |ui| {
            ui.add_space(12.0);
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
                    Icon::TrayGrid,
                    &mut s.connection.close_to_tray,
                    changed,
                );
                seg_toggle_row(
                    ui,
                    card_fill,
                    false,
                    true,
                    frosted,
                    p,
                    if ru { "Автозапуск с Windows" } else { "Start with Windows" },
                    if ru { "Запускать свёрнутым при входе" } else { "Launch minimized at sign-in" },
                    Icon::Power,
                    &mut s.connection.autostart_windows,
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
                    ui.spacing_mut().item_spacing = vec2(8.0, 6.0);
                    m3_input_pill(ui, p, &mut self.new_ssid_name, "SSID", 150.0);
                    let mut opt = if self.new_ssid_profile.is_empty() { None } else { Some(self.new_ssid_profile.clone()) };
                    let mut dummy = false;
                    profile_dropdown(ui, "ssid_prof", &mut opt, &selectable, ru, &mut dummy);
                    self.new_ssid_profile = opt.unwrap_or_default();
                    if tonal_chip_selectable(ui, p, !self.new_ssid_name.trim().is_empty() && !self.new_ssid_profile.is_empty(), "+ SSID").clicked()
                        && !self.new_ssid_name.trim().is_empty()
                        && !self.new_ssid_profile.is_empty()
                    {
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

            // Ports & Delay URL card (unified M3 segmented stack)
            ui.vertical(|ui| {
                ui.spacing_mut().item_spacing.y = 3.0;
                seg_panel(ui, card_fill, true, false, frosted, |ui| {
                    ui.set_width(ui.available_width());
                    ui.horizontal(|ui| {
                        ui.vertical(|ui| {
                            ui.label(RichText::new("SOCKS5").size(14.0).strong().color(p.on_surface));
                            ui.label(RichText::new(if ru { "Локальный порт прокси" } else { "Local proxy port" }).size(11.5).color(p.on_surface_muted));
                        });
                        ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                            if m3_input_pill(ui, p, &mut self.socks_port_buf, "10808", 92.0).changed() {
                                if let Ok(port) = self.socks_port_buf.trim().parse::<u16>() {
                                    if port >= 1024 {
                                        s.connection.socks_port = port;
                                        *changed = true;
                                    }
                                }
                            }
                        });
                    });
                });
                seg_panel(ui, card_fill, false, false, frosted, |ui| {
                    ui.set_width(ui.available_width());
                    ui.horizontal(|ui| {
                        ui.vertical(|ui| {
                            ui.label(RichText::new("HTTP").size(14.0).strong().color(p.on_surface));
                            ui.label(RichText::new(if ru { "Порт системного прокси" } else { "System proxy port" }).size(11.5).color(p.on_surface_muted));
                        });
                        ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                            if m3_input_pill(ui, p, &mut self.http_port_buf, "10809", 92.0).changed() {
                                if let Ok(port) = self.http_port_buf.trim().parse::<u16>() {
                                    if port >= 1024 {
                                        s.connection.http_port = port;
                                        *changed = true;
                                    }
                                }
                            }
                        });
                    });
                });
                seg_panel(ui, card_fill, false, true, frosted, |ui| {
                    ui.set_width(ui.available_width());
                    ui.horizontal(|ui| {
                        ui.label(RichText::new("Delay URL").size(13.5).strong().color(p.on_surface));
                        ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                            let w = (ui.available_width() - 8.0).clamp(160.0, 340.0);
                            if m3_input_pill(ui, p, &mut s.connection.delay_test_url, "https://...", w).changed() {
                                *changed = true;
                            }
                        });
                    });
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

            ui.add_space(14.0);

            // Automation, Hotkeys, Notifications & Encrypted Backup
            ui.vertical(|ui| {
                ui.spacing_mut().item_spacing.y = 3.0;
                seg_toggle_row(
                    ui,
                    card_fill,
                    true,
                    false,
                    frosted,
                    p,
                    if ru { "Автоподключение при запуске" } else { "Auto-connect on start" },
                    if ru { "Поднимать выбранный сервер сразу после старта" } else { "Connect selected profile on launch" },
                    Icon::Power,
                    &mut s.connection.auto_connect_on_start,
                    changed,
                );
                seg_toggle_row(
                    ui,
                    card_fill,
                    false,
                    false,
                    frosted,
                    p,
                    if ru { "Восстанавливать после сна Windows" } else { "Reconnect after Windows sleep" },
                    if ru { "Переподключает туннель через 2.5 с после пробуждения ПК" } else { "Reconnects 2.5s after resume if previously active" },
                    Icon::Refresh,
                    &mut s.connection.auto_reconnect_on_resume,
                    changed,
                );
                seg_toggle_row(
                    ui,
                    card_fill,
                    false,
                    false,
                    frosted,
                    p,
                    if ru { "Уведомления Windows" } else { "Windows notifications" },
                    if ru { "Обрывы, переключение сети и напоминание об истечении подписки" } else { "Disconnects, auto-switch and expiry reminders" },
                    Icon::Info,
                    &mut s.connection.desktop_notifications,
                    changed,
                );
                seg_panel(ui, card_fill, false, false, frosted, |ui| {
                    ui.set_width(ui.available_width());
                    ui.label(RichText::new(if ru { "Глобальные хоткеи (RegisterHotKey)" } else { "Global hotkeys" }).size(14.0).strong());
                    ui.add_space(6.0);
                    ui.horizontal_wrapped(|ui| {
                        ui.label(RichText::new(if ru { "Вкл/выкл VPN:" } else { "Toggle VPN:" }).size(12.0).color(p.on_surface_muted));
                        if m3_input_pill(ui, p, &mut s.connection.hotkey_toggle_vpn, "Ctrl+Alt+V", 120.0).changed() {
                            *changed = true;
                        }
                        ui.add_space(8.0);
                        ui.label(RichText::new(if ru { "Быстрейший:" } else { "Fastest:" }).size(12.0).color(p.on_surface_muted));
                        if m3_input_pill(ui, p, &mut s.connection.hotkey_fastest_server, "Ctrl+Alt+S", 120.0).changed() {
                            *changed = true;
                        }
                    });
                    if let Some(err) = &self.hotkey_error {
                        ui.add_space(4.0);
                        ui.label(RichText::new(err).size(11.5).color(p.ping_bad));
                    }
                });
                seg_panel(ui, card_fill, false, true, frosted, |ui| {
                    ui.set_width(ui.available_width());
                    ui.horizontal(|ui| {
                        ui.vertical(|ui| {
                            ui.label(RichText::new(if ru { "Зашифрованный бэкап" } else { "Encrypted backup" }).size(14.0).strong());
                            ui.label(RichText::new(if ru { "Настройки, подписки и правила под паролем (scrypt + XChaCha20)" } else { "Password-encrypted settings & subscriptions" }).size(11.5).color(p.on_surface_muted));
                        });
                        ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                            ui.spacing_mut().item_spacing.x = 6.0;
                            if tonal_chip_selectable(ui, p, false, if ru { "Импорт…" } else { "Import…" }).clicked() {
                                self.backup_modal.is_import = true;
                                self.backup_modal.password.clear();
                                self.backup_modal.error = None;
                                self.backup_modal.open = true;
                            }
                            if tonal_chip_selectable(ui, p, true, if ru { "Экспорт…" } else { "Export…" }).clicked() {
                                self.backup_modal.is_import = false;
                                self.backup_modal.password.clear();
                                self.backup_modal.error = None;
                                self.backup_modal.open = true;
                            }
                        });
                    });
                });
            });

            ui.add_space(28.0 + extra_bottom_pad);
        });
        paint_scroll_edge_fade(ui.painter(), &scroll_out, fade_bg);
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
        fade_bg: &FadeBackdrop,
        extra_bottom_pad: f32,
    ) {
        let scroll_out = egui::ScrollArea::vertical().id_salt("settings_about_scroll").auto_shrink([false, false]).show(ui, |ui| {
            ui.add_space(12.0);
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
            draw_frosted_panel(ui, card_fill, 24, 18, frosted, |ui| {
                ui.set_width(ui.available_width());
                ui.horizontal(|ui| {
                    ui.vertical(|ui| {
                        ui.label(RichText::new(if ru { "Обновления" } else { "Updates" }).size(14.0).strong());
                        let mode_str = if crate::backend_ext::is_portable_mode() { "Portable ZIP" } else { "Setup EXE" };
                        ui.label(
                            RichText::new(format!(
                                "v{} · {mode_str}",
                                env!("CARGO_PKG_VERSION")
                            ))
                            .size(11.5)
                            .color(p.on_surface_muted),
                        );
                    });
                    ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                        ui.spacing_mut().item_spacing.x = 6.0;
                        if st.available_update.is_some()
                            && tonal_chip_selectable(ui, p, true, if ru { "Установить…" } else { "Install…" }).clicked()
                        {
                            self.show_update_modal = true;
                        }
                        if tonal_chip_selectable(
                            ui,
                            p,
                            st.update_checking,
                            if st.update_checking {
                                if ru { "Проверка…" } else { "Checking…" }
                            } else if ru {
                                "Проверить обновления"
                            } else {
                                "Check for updates"
                            },
                        )
                        .clicked()
                            && !st.update_checking
                        {
                            self.backend.send(BackendCmd::CheckAppUpdate);
                        }
                    });
                });
                if let Some(msg) = &st.update_status {
                    ui.add_space(4.0);
                    ui.label(RichText::new(msg).size(11.5).color(p.primary));
                }
                ui.add_space(6.0);
                toggle_row_inline(
                    ui,
                    p,
                    if ru { "Проверять при запуске (раз в сутки)" } else { "Check on start (daily)" },
                    &mut s.connection.check_updates_on_start,
                    Icon::Refresh,
                    changed,
                );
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

            ui.add_space(28.0 + extra_bottom_pad);
        });
        paint_scroll_edge_fade(ui.painter(), &scroll_out, fade_bg);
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
                        let rot_t = ctx.animate_bool_with_time_and_easing(
                            egui::Id::unique("spoof_chevron_rot"),
                            self.spoof_expanded,
                            0.20 * motion_scale,
                            theme::ease_m3_standard,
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

            let open_t = ctx.animate_bool_with_time_and_easing(
                egui::Id::unique("spoof_drawer_fade"),
                self.spoof_expanded,
                0.20 * motion_scale,
                theme::ease_m3_standard,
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
    fn render_theme_import_modal(&mut self, ctx: &egui::Context, p: &M3Palette, st: &SharedState) {
        let ru = st.settings.ui.language == UiLanguage::Ru;
        egui::Window::new(if ru { "Импорт темы" } else { "Import theme" })
            .collapsible(false)
            .resizable(false)
            .anchor(Align2::CENTER_CENTER, Vec2::ZERO)
            .frame(p.tonal_card(p.surface, 24, 20))
            .show(ctx, |ui| {
                ui.label(
                    RichText::new(if ru {
                        "Вставьте строку champy-theme:v1:… или JSON (до 16 КБ). Локальные пути и подписки игнорируются."
                    } else {
                        "Paste a champy-theme:v1:… string or JSON (<= 16 KB). Local paths and subscriptions are never imported."
                    })
                    .size(12.0)
                    .color(p.on_surface_muted),
                );
                ui.add_space(8.0);
                ui.add(egui::TextEdit::multiline(&mut self.theme_import_buf).desired_rows(5).desired_width(380.0));
                ui.add_space(8.0);
                ui.horizontal(|ui| {
                    if ui
                        .add(
                            egui::Button::new(RichText::new(if ru { "Применить" } else { "Apply" }).color(p.on_primary))
                                .fill(p.primary)
                                .stroke(Stroke::NONE)
                                .corner_radius(CornerRadius::same(14)),
                        )
                        .clicked()
                    {
                        match ThemePresetV1::import_from_str(&self.theme_import_buf) {
                            Ok(preset) => {
                                let mut s = st.settings.clone();
                                preset.apply_to(&mut s.ui);
                                self.backend.send(BackendCmd::SaveSettings(s));
                                if let Ok(mut g) = self.backend.shared.lock() {
                                    g.status_toast = Some(if ru {
                                        format!("Тема «{}» применена", preset.name)
                                    } else {
                                        format!("Applied theme '{}'", preset.name)
                                    });
                                }
                                self.show_theme_import_modal = false;
                            }
                            Err(e) => {
                                if let Ok(mut g) = self.backend.shared.lock() {
                                    g.error_banner = Some(e);
                                }
                            }
                        }
                    }
                    if ui.button(if ru { "Открыть .json…" } else { "Open .json…" }).clicked() {
                        if let Some(path) = rfd::FileDialog::new().add_filter("Chumpy Theme", &["json"]).pick_file() {
                            if let Ok(meta) = std::fs::metadata(&path) {
                                if meta.len() <= ThemePresetV1::MAX_IMPORT_BYTES as u64 {
                                    if let Ok(raw) = std::fs::read_to_string(&path) {
                                        self.theme_import_buf = raw;
                                    }
                                }
                            }
                        }
                    }
                    if ui.button(if ru { "Отмена" } else { "Cancel" }).clicked() {
                        self.show_theme_import_modal = false;
                    }
                });
            });
    }
}

impl eframe::App for ChampyApp {
    fn clear_color(&self, _visuals: &egui::Visuals) -> [f32; 4] {
        if self.initial_transparent {
            [0.0, 0.0, 0.0, 0.0]
        } else {
            [0.07, 0.075, 0.065, 1.0]
        }
    }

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
        let mut snap = self.backend.shared.lock().unwrap().clone();
        let ru = snap.settings.ui.language == UiLanguage::Ru;

        if self.installed_font != snap.settings.ui.font_choice {
            crate::install_fonts(&ctx, snap.settings.ui.font_choice);
            self.installed_font = snap.settings.ui.font_choice;
        }

        let target_scale = snap_ui_scale(snap.settings.ui.ui_scale);
        if (self.last_ui_scale - target_scale).abs() > 0.005 {
            ctx.set_zoom_factor(target_scale);
            self.last_ui_scale = target_scale;
        }

        self.backend.send(BackendCmd::SetUiVisibility {
            main_visible: self.show_main_window,
        });

        let mut resolved_ui = snap.settings.ui.clone();
        if resolved_ui.theme_schedule_enabled {
            let hr = Local::now().hour() as u8;
            resolved_ui.theme_mode = if is_light_hour(hr, resolved_ui.theme_light_start_hour, resolved_ui.theme_dark_start_hour) {
                ThemeMode::Light
            } else {
                ThemeMode::Dark
            };
        }
        let palette = M3Palette::resolve(
            &resolved_ui,
            snap.windows_dark,
            snap.windows_accent,
            ctx.input(|i| i.time),
        );
        palette.apply_to_ctx(&ctx);

        // Drain startup URI and Win32 subclass native events (Power Resume, Global Hotkeys, WM_COPYDATA URI)
        let mut incoming_uris: Vec<String> = Vec::new();
        if let Some(u) = self.pending_startup_uri.take() {
            incoming_uris.push(u);
        }
        let native_events: Vec<NativeWindowEvent> = self
            .hit_regions
            .lock()
            .map(|mut r| std::mem::take(&mut r.pending_events))
            .unwrap_or_default();
        for ev in native_events {
            match ev {
                NativeWindowEvent::SystemResume => {
                    self.backend.send(BackendCmd::SystemResume);
                }
                NativeWindowEvent::Hotkey(id) => {
                    if id == HOTKEY_ID_TOGGLE_VPN {
                        self.backend.send(BackendCmd::ToggleConnect);
                    } else if id == HOTKEY_ID_FASTEST_SERVER {
                        self.backend.send(BackendCmd::SelectFastestServer);
                    }
                }
                NativeWindowEvent::ImportUri(u) => {
                    self.show_main_window = true;
                    ctx.send_viewport_cmd(ViewportCommand::Visible(true));
                    ctx.send_viewport_cmd(ViewportCommand::Focus);
                    incoming_uris.push(u);
                }
            }
        }
        // Global Ctrl+V smart import outside TextEdit fields (always opens confirmation modal, never silent!)
        if !ctx.egui_wants_keyboard_input() {
            let pasted_event = ctx.input(|i| {
                i.events.iter().find_map(|e| {
                    if let egui::Event::Paste(t) = e {
                        Some(t.clone())
                    } else {
                        None
                    }
                })
            });
            if let Some(txt) = pasted_event {
                if classify_import_uri(&txt).is_some() {
                    incoming_uris.push(txt);
                }
            } else if ctx.input(|i| (i.modifiers.ctrl || i.modifiers.command) && i.key_pressed(egui::Key::V)) {
                if let Ok(mut cb) = arboard::Clipboard::new() {
                    if let Ok(txt) = cb.get_text() {
                        if classify_import_uri(&txt).is_some() {
                            incoming_uris.push(txt);
                        }
                    }
                }
            }
        }
        for raw_uri in incoming_uris {
            match classify_import_uri(&raw_uri) {
                Some(ImportKind::SubscriptionUrl(u)) => {
                    self.import_url = u;
                    self.import_tab_raw = false;
                    self.show_import_modal = true;
                }
                Some(ImportKind::RawProfileLinks(r)) => {
                    self.import_raw = r;
                    self.import_tab_raw = true;
                    self.show_import_modal = true;
                }
                Some(ImportKind::ThemePreset(t)) => {
                    self.theme_import_buf = t;
                    self.show_theme_import_modal = true;
                }
                None => {}
            }
        }

        // Sync global Win32 hotkeys when changed
        let hk_pair = (
            snap.settings.connection.hotkey_toggle_vpn.clone(),
            snap.settings.connection.hotkey_fastest_server.clone(),
        );
        if self.hwnd_raw != 0 && self.last_hotkeys.as_ref() != Some(&hk_pair) {
            let mut errs = Vec::new();
            if let Err(e) = register_global_hotkey(self.hwnd_raw, HOTKEY_ID_TOGGLE_VPN, &hk_pair.0) {
                errs.push(e);
            }
            if let Err(e) = register_global_hotkey(self.hwnd_raw, HOTKEY_ID_FASTEST_SERVER, &hk_pair.1) {
                errs.push(e);
            }
            self.hotkey_error = if errs.is_empty() { None } else { Some(errs.join(" · ")) };
            self.last_hotkeys = Some(hk_pair);
        }

        // Rebuild dynamic tray menu when selection, routing, mode, or recent/pinned list changes
        let tray_sig = format!(
            "{:?}|{:?}|{:?}|{}|{:?}",
            snap.settings.connection.selected_profile_id,
            snap.settings.connection.routing_mode,
            snap.settings.connection.tunnel_mode,
            snap.profiles.len(),
            snap.settings.connection.last_used_profile_ids
        );
        if tray_sig != self.last_tray_sig {
            if let Some(tray) = self._tray_keepalive.as_mut() {
                crate::rebuild_tray_menu(
                    tray,
                    &self.tray_actions,
                    snap.settings.connection.selected_profile_id.as_deref(),
                    &snap.profiles,
                    &snap.settings.connection.last_used_profile_ids,
                    snap.settings.connection.routing_mode,
                    snap.settings.connection.tunnel_mode,
                );
            }
            self.last_tray_sig = tray_sig;
        }

        self.last_specular = snap.settings.ui.specular_highlight
            && snap.settings.ui.surface_material == SurfaceMaterial::LiquidGlass;
        set_specular_highlight(self.last_specular);

        // Sync native Windows 11 DWM Mica/Acrylic backdrop
        let is_dark = !matches!(resolved_ui.theme_mode, ThemeMode::Light)
            && !(resolved_ui.theme_mode == ThemeMode::System && !snap.windows_dark);
        let backdrop_key = (snap.settings.ui.surface_material, is_dark);
        if self.last_applied_backdrop != Some(backdrop_key) && self.hwnd_raw != 0 {
            let nb = match snap.settings.ui.surface_material {
                SurfaceMaterial::WindowsMica => NativeBackdrop::Mica,
                SurfaceMaterial::WindowsAcrylic => NativeBackdrop::Acrylic,
                _ => NativeBackdrop::None,
            };
            apply_system_backdrop(self.hwnd_raw, nb, is_dark);
            self.last_applied_backdrop = Some(backdrop_key);
        }

        // Sync unified app & tray icon (0% CPU in Down; 2-4 FPS only in Connecting; subtle pulse in Up)
        let is_up = snap.tunnel_state == TunnelState::Up;
        let is_conn = snap.tunnel_state == TunnelState::Connecting;
        let pulse_phase: u8 = if snap.settings.ui.animated_tray_icon && is_conn {
            ((ctx.input(|i| i.time) * 3.0) as u64 % 2) as u8
        } else if snap.settings.ui.animated_tray_icon && is_up {
            ((ctx.input(|i| i.time) * 1.0) as u64 % 2) as u8
        } else {
            0
        };
        if snap.settings.ui.animated_tray_icon && is_conn {
            ctx.request_repaint_after(std::time::Duration::from_millis(330));
        } else if snap.settings.ui.animated_tray_icon && is_up {
            ctx.request_repaint_after(std::time::Duration::from_millis(1000));
        }
        let show_dot = if is_conn { pulse_phase == 1 } else if is_up { true } else { false };
        let accent_rgb = [palette.primary.r(), palette.primary.g(), palette.primary.b()];
        let icon_key = (snap.settings.ui.icon_style, show_dot, accent_rgb, pulse_phase);
        if self.last_icon_state != Some(icon_key) {
            let rgba = widgets::build_app_icon_rgba(snap.settings.ui.icon_style, show_dot, accent_rgb, 32);
            if let Ok(ticon) = tray_icon::Icon::from_rgba(rgba.clone(), 32, 32) {
                if let Some(tray) = self._tray_keepalive.as_mut() {
                    let _ = tray.set_icon(Some(ticon));
                }
            }
            ctx.send_viewport_cmd(ViewportCommand::Icon(Some(Arc::new(egui::IconData {
                rgba,
                width: 32,
                height: 32,
            }))));
            self.last_icon_state = Some(icon_key);
        }

        // Strict autopause: 0% CPU/GPU when hidden to tray or minimized
        let minimized = ctx.input(|i| i.viewport().minimized).unwrap_or(false);
        let is_mica_like = matches!(
            snap.settings.ui.surface_material,
            SurfaceMaterial::WindowsMica | SurfaceMaterial::WindowsAcrylic
        );
        self.wallpaper.set_paused(!self.show_main_window || minimized || is_mica_like);

        let use_gpu_blur = !self.kawase.is_failed()
            && snap.settings.ui.surface_material == SurfaceMaterial::LiquidGlass;
        if !is_mica_like {
            let slide_path = self.wallpaper.resolve_slideshow_path(
                snap.settings.ui.wallpaper_slideshow_dir.as_deref(),
                snap.settings.ui.wallpaper_slideshow_minutes,
            );
            let effective_wp = slide_path.as_deref().or(snap.settings.ui.wallpaper_path.as_deref());
            self.wallpaper.ensure_loaded(
                &ctx,
                effective_wp,
                snap.settings.ui.blur_strength,
                use_gpu_blur,
            );
            self.wallpaper.tick(&ctx, use_gpu_blur);

            // Auto-persist extracted dominant wallpaper palette
            if self.wallpaper.version_tick != self.last_wallpaper_palette_tick {
                self.last_wallpaper_palette_tick = self.wallpaper.version_tick;
                if let Some(extracted) = self.wallpaper.palette_extracted.clone() {
                    if snap.settings.ui.wallpaper_palette != extracted {
                        let mut s = snap.settings.clone();
                        s.ui.wallpaper_palette = extracted;
                        self.backend.send(BackendCmd::SaveSettings(s));
                    }
                }
            }
        }

        if snap.settings.ui.accent == Accent::Rainbow {
            ctx.request_repaint_after(std::time::Duration::from_millis(66));
        }

        let motion_scale = if snap.settings.ui.slow_animations { 2.0 } else { 1.0 };

        if self.show_main_window {
            let full_rect = ui.max_rect();
            let (blur_opt, wp_opt) = self.paint_global_backdrop(&ctx, full_rect, &palette, &snap.settings.ui);
            let frosted = blur_opt
                .as_ref()
                .filter(|_| snap.settings.ui.surface_material == SurfaceMaterial::LiquidGlass && snap.settings.ui.frosted_glass);
            let fade_bg = FadeBackdrop {
                canvas: palette.canvas,
                scrim: snap.settings.ui.wallpaper_scrim.clamp(0.20, 0.90),
                wallpaper: wp_opt,
                transparent_mica: is_mica_like && self.initial_transparent,
            };

            let nav_style = if self.compact_window {
                NavStyle::BottomPill
            } else {
                snap.settings.ui.nav_style
            };
            let extra_bottom_pad = if nav_style == NavStyle::BottomPill { 76.0 } else { 0.0 };

            let sidebar_fill = if frosted.is_some() {
                Color32::from_rgba_unmultiplied(
                    palette.sidebar.r(),
                    palette.sidebar.g(),
                    palette.sidebar.b(),
                    (snap.settings.ui.glass_opacity.clamp(0.35, 0.98) * 208.0).round() as u8,
                )
            } else if is_mica_like && self.initial_transparent {
                Color32::from_rgba_unmultiplied(palette.sidebar.r(), palette.sidebar.g(), palette.sidebar.b(), 155)
            } else {
                palette.sidebar
            };

            if nav_style != NavStyle::BottomPill {
                let rail_mode = nav_style == NavStyle::Rail;
                let panel_w = if rail_mode { 68.0 } else { 198.0 };
                let pad_x = if rail_mode { 8 } else { 14 };
                egui::Panel::left("nav_rail")
                    .resizable(false)
                    .exact_size(panel_w)
                    .frame(
                        egui::Frame::new()
                            .fill(if frosted.is_some() { Color32::TRANSPARENT } else { sidebar_fill })
                            .stroke(Stroke::NONE)
                            .inner_margin(egui::Margin::symmetric(pad_x, 12)),
                    )
                    .show(ui, |ui| {
                        let bg_rect = ui.max_rect().expand2(vec2(pad_x as f32, 12.0));
                        if let Some(fg) = frosted {
                            paint_rounded_blurred_image(ui.painter(), bg_rect, CornerRadius::ZERO, fg);
                            ui.painter().rect_filled(bg_rect, CornerRadius::ZERO, sidebar_fill);
                        }
                        self.render_nav(ui, &ctx, &palette, snap.settings.ui.language, &snap, frosted, motion_scale, rail_mode);
                    });
            }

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
            let banner_t = (((now_t - self.banner_shown_at) / (0.20 * motion_scale as f64)) as f32).clamp(0.0, 1.0);
            if banner_key != "|" && banner_t < 1.0 {
                ctx.request_repaint_after(std::time::Duration::from_millis(16));
            }
            // Auto-dismiss transient status toasts after 5 seconds (never leave cancelled messages stuck)
            if snap.status_toast.is_some() {
                let elapsed = now_t - self.banner_shown_at;
                if elapsed >= 5.0 {
                    if let Ok(mut g) = self.backend.shared.lock() {
                        g.status_toast = None;
                    }
                    snap.status_toast = None;
                    self.last_banner_key.clear();
                    ctx.request_repaint();
                } else {
                    ctx.request_repaint_after(std::time::Duration::from_secs_f64((5.0 - elapsed).max(0.05)));
                }
            }

            let tab_t = (((now_t - self.tab_changed_at) / (0.20 * motion_scale as f64)) as f32).clamp(0.0, 1.0);
            if tab_t < 1.0 {
                ctx.request_repaint_after(std::time::Duration::from_millis(16));
            }
            let tab_ease = theme::ease_m3_standard(tab_t);

            egui::CentralPanel::default()
                .frame(
                    egui::Frame::new()
                        .fill(Color32::TRANSPARENT)
                        .stroke(Stroke::NONE)
                        .inner_margin(egui::Margin::ZERO),
                )
                .show(ui, |ui| {
                    // Seamless frameless titlebar reaching the very top of the window
                    self.render_titlebar(ui, &ctx, &palette, ru, nav_style);

                    egui::Frame::new()
                        .fill(Color32::TRANSPARENT)
                        .stroke(Stroke::NONE)
                        .inner_margin(egui::Margin {
                            left: 22,
                            right: 22,
                            top: 4,
                            bottom: 14,
                        })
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
                                let lower = toast.to_lowercase();
                                let toast_col = if lower.contains("отмен") || lower.contains("cancel") {
                                    palette.ping_mid
                                } else {
                                    palette.ping_good
                                };
                                ui.scope(|ui| {
                                    ui.set_opacity(banner_t);
                                    p_banner(ui, toast_col, toast, || {
                                        if let Ok(mut g) = self.backend.shared.lock() {
                                            g.status_toast = None;
                                        }
                                    });
                                });
                                ui.add_space(8.0);
                            }

                            ui.scope(|ui| {
                                ui.set_opacity(tab_t.powf(0.75));
                                ui.add_space((1.0 - tab_ease) * 12.0);
                                match self.tab {
                                    Tab::Home => self.render_home(ui, &ctx, &palette, &snap, frosted, &fade_bg, motion_scale, extra_bottom_pad),
                                    Tab::Servers => self.render_servers(ui, &ctx, &palette, &snap, frosted, &fade_bg, motion_scale, extra_bottom_pad),
                                    Tab::Routing => self.render_routing(ui, &ctx, &palette, &snap, frosted, &fade_bg, extra_bottom_pad),
                                    Tab::Stats => stats::render_stats_tab(
                                        ui,
                                        &ctx,
                                        &palette,
                                        &snap,
                                        frosted,
                                        &fade_bg,
                                        &mut self.logs_expanded,
                                        &mut self.show_config_json,
                                        &mut self.log_search,
                                        &mut self.log_level,
                                        motion_scale,
                                        extra_bottom_pad,
                                    ),
                                    Tab::Settings => self.render_settings(ui, &ctx, &palette, &snap, frosted, &fade_bg, motion_scale, extra_bottom_pad),
                                }
                            });
                        });
                });

            if nav_style == NavStyle::BottomPill {
                self.render_bottom_pill_nav(&ctx, &palette, snap.settings.ui.language, frosted, motion_scale);
            }
            if self.show_import_modal {
                self.render_import_modal(&ctx, &palette, &snap);
            }
            if self.show_theme_import_modal {
                self.render_theme_import_modal(&ctx, &palette, &snap);
            }
            let mut proc_settings = snap.settings.clone();
            let mut proc_changed = false;
            self.process_picker.show_modal(&ctx, &palette, &mut proc_settings, &mut proc_changed, ru);
            if proc_changed {
                self.backend.send(BackendCmd::SaveSettings(proc_settings));
            }
            self.qr_modal.draw(&ctx, &palette, ru);
            self.backup_modal.draw(&ctx, &palette, &self.backend, ru);
            modals::draw_update_modal(&ctx, &palette, &snap, &self.backend, &mut self.show_update_modal);
        }
    }
}

impl Drop for ChampyApp {
    fn drop(&mut self) {
        if self.hwnd_raw != 0 {
            unregister_global_hotkey(self.hwnd_raw, HOTKEY_ID_TOGGLE_VPN);
            unregister_global_hotkey(self.hwnd_raw, HOTKEY_ID_FASTEST_SERVER);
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
    let anim_t = ctx.animate_bool_with_time_and_easing(
        egui::Id::unique("chumpy_wave_active"),
        is_active,
        0.22 * motion_scale,
        theme::ease_m3_standard,
    );
    let morph_t = ctx.animate_bool_with_time_and_easing(
        egui::Id::unique("chumpy_wave_connecting"),
        state == TunnelState::Connecting,
        0.22 * motion_scale,
        theme::ease_m3_standard,
    );

    let size = Vec2::new(ui.available_width(), 74.0);
    let (rect, resp) = ui.allocate_exact_size(size, if disabled { Sense::hover() } else { Sense::click() });
    let hover_t = ctx.animate_bool_with_time_and_easing(
        egui::Id::unique("chumpy_connect_hover"),
        resp.hovered() && !disabled,
        0.18 * motion_scale,
        theme::ease_m3_standard,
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

use std::sync::atomic::{AtomicBool, Ordering};

static SPECULAR_HIGHLIGHT_ENABLED: AtomicBool = AtomicBool::new(true);

fn set_specular_highlight(enabled: bool) {
    SPECULAR_HIGHLIGHT_ENABLED.store(enabled, Ordering::Relaxed);
}

fn specular_highlight_enabled() -> bool {
    SPECULAR_HIGHLIGHT_ENABLED.load(Ordering::Relaxed)
}

/// Display-only cleanup: hides trailing `" · proxy"` when `#DIR` unmerge is disabled,
/// without ever mutating `Profile::remarks`, `link_key`, or the SQLite database.
pub fn display_profile_remark(raw: &str, unmerged: bool) -> String {
    let stripped = strip_flags_from_remarks(raw);
    if !unmerged {
        if let Some(trimmed) = stripped.strip_suffix(" · proxy") {
            return trimmed.trim_end().to_string();
        }
    }
    stripped
}

/// Soft atmospheric glow used behind Solid / fallback surfaces when no wallpaper is active.
fn paint_ambient_glow(painter: &egui::Painter, rect: Rect, p: &M3Palette) {
    let c1 = pos2(rect.left() + rect.width() * 0.18, rect.top() + rect.height() * 0.14);
    let c2 = pos2(rect.right() - rect.width() * 0.14, rect.bottom() - rect.height() * 0.12);
    let r1 = rect.width().max(rect.height()) * 0.42;
    let r2 = rect.width().max(rect.height()) * 0.36;
    painter.circle_filled(c1, r1, p.primary.linear_multiply(0.055));
    painter.circle_filled(c2, r2, p.glow.linear_multiply(0.32));
}

/// Unified Material 3 rounded tonal input field (replaces raw bordered text boxes).
fn m3_input_pill(
    ui: &mut egui::Ui,
    p: &M3Palette,
    text: &mut String,
    hint: &str,
    width: f32,
) -> egui::Response {
    egui::Frame::new()
        .fill(p.surface_highest)
        .corner_radius(CornerRadius::same(14))
        .stroke(Stroke::NONE)
        .inner_margin(egui::Margin::symmetric(12, 7))
        .show(ui, |ui| {
            ui.add(
                egui::TextEdit::singleline(text)
                    .hint_text(hint)
                    .frame(egui::Frame::NONE)
                    .desired_width(width),
            )
        })
        .inner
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
    if frosted.is_some() && radius.nw >= 18 && specular_highlight_enabled() {
        widgets::specular_top_highlight(ui.painter(), rect, radius, 0.85);
    }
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
    let on_t = ui.ctx().animate_bool_with_time_and_easing(
        egui::Id::unique(("toggle_btn", tooltip, rect.min.x as i32, rect.min.y as i32)),
        active,
        0.18,
        theme::ease_m3_standard,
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

/// Paints smooth vertical top/bottom fade masks inside a `ScrollArea` viewport so scrolled
/// cards dissolve cleanly beneath sticky headers instead of clipping along a razor edge.
pub fn paint_scroll_edge_fade<R>(
    painter: &egui::Painter,
    out: &egui::scroll_area::ScrollAreaOutput<R>,
    bg: &FadeBackdrop,
) {
    if bg.transparent_mica {
        return;
    }
    let vp = out.inner_rect;
    if vp.height() < 24.0 || vp.width() < 2.0 {
        return;
    }
    let clipped = painter.with_clip_rect(vp);
    let top_h = 30.0_f32.min(vp.height() * 0.25);
    let top_strength = (out.state.clamped_offset().y / top_h).clamp(0.0, 1.0);
    if top_strength > 0.01 {
        let strip = Rect::from_min_max(vp.left_top(), pos2(vp.right(), vp.top() + top_h));
        paint_fade_strip(&clipped, strip, bg, top_strength, true);
    }

    let overflow_y = (out.content_size.y - vp.height()).max(0.0);
    let dist_bottom = (overflow_y - out.state.clamped_offset().y).max(0.0);
    let bot_h = 20.0_f32.min(vp.height() * 0.20);
    let bot_strength = (dist_bottom / bot_h).clamp(0.0, 1.0);
    if bot_strength > 0.01 {
        let strip = Rect::from_min_max(pos2(vp.left(), vp.bottom() - bot_h), vp.right_bottom());
        paint_fade_strip(&clipped, strip, bg, bot_strength, false);
    }
}

fn paint_fade_strip(
    painter: &egui::Painter,
    rect: Rect,
    bg: &FadeBackdrop,
    strength: f32,
    fade_top: bool,
) {
    let c = bg.canvas;
    if let Some(wp) = &bg.wallpaper {
        let bands = 6usize;
        let mut wp_mesh = Mesh::with_texture(wp.tex_id);
        let mut tint_mesh = Mesh::default();
        for i in 0..=bands {
            let f = i as f32 / bands as f32;
            let y = rect.top() + rect.height() * f;
            let mask_t = (if fade_top { 1.0 - f } else { f }) * strength;
            let a2 = (mask_t * bg.scrim).clamp(0.0, 1.0);
            let a1 = if 1.0 - a2 > 0.001 {
                ((mask_t * (1.0 - bg.scrim)) / (1.0 - a2)).clamp(0.0, 1.0)
            } else {
                0.0
            };
            let wp_col = Color32::from_white_alpha((a1 * 255.0).round() as u8);
            let tint_col = Color32::from_rgba_unmultiplied(c.r(), c.g(), c.b(), (a2 * 255.0).round() as u8);
            let pl = pos2(rect.left(), y);
            let pr = pos2(rect.right(), y);
            wp_mesh.vertices.push(Vertex { pos: pl, uv: wp.uv_at(pl), color: wp_col });
            wp_mesh.vertices.push(Vertex { pos: pr, uv: wp.uv_at(pr), color: wp_col });
            tint_mesh.vertices.push(Vertex { pos: pl, uv: egui::epaint::WHITE_UV, color: tint_col });
            tint_mesh.vertices.push(Vertex { pos: pr, uv: egui::epaint::WHITE_UV, color: tint_col });
        }
        for i in 0..(bands as u32) {
            let b = i * 2;
            wp_mesh.indices.extend_from_slice(&[b, b + 1, b + 2, b + 1, b + 3, b + 2]);
            tint_mesh.indices.extend_from_slice(&[b, b + 1, b + 2, b + 1, b + 3, b + 2]);
        }
        painter.add(Shape::mesh(wp_mesh));
        painter.add(Shape::mesh(tint_mesh));
    } else {
        let mut mesh = Mesh::default();
        let edge_col = Color32::from_rgba_unmultiplied(c.r(), c.g(), c.b(), (strength * 255.0).round() as u8);
        let top_col = if fade_top { edge_col } else { Color32::TRANSPARENT };
        let bot_col = if fade_top { Color32::TRANSPARENT } else { edge_col };
        mesh.vertices.push(Vertex { pos: rect.left_top(), uv: egui::epaint::WHITE_UV, color: top_col });
        mesh.vertices.push(Vertex { pos: rect.right_top(), uv: egui::epaint::WHITE_UV, color: top_col });
        mesh.vertices.push(Vertex { pos: rect.left_bottom(), uv: egui::epaint::WHITE_UV, color: bot_col });
        mesh.vertices.push(Vertex { pos: rect.right_bottom(), uv: egui::epaint::WHITE_UV, color: bot_col });
        mesh.indices.extend_from_slice(&[0, 1, 2, 1, 3, 2]);
        painter.add(Shape::mesh(mesh));
    }
}

fn paint_rounded_blurred_image(painter: &egui::Painter, rect: Rect, radius: CornerRadius, fb: &FrostedBg) {
    painter.add(build_rounded_image_shape(rect, radius, fb));
}

fn build_rounded_image_shape(rect: Rect, radius: CornerRadius, fb: &FrostedBg) -> Shape {
    let mut mesh = Mesh::with_texture(fb.tex_id);
    // Shrink mesh slightly inside the AA feather of the overlaying tinted rect so bright
    // un-tinted blurred wallpaper pixels never peek out as a 1px white rim on rounded corners.
    let inset = if radius == CornerRadius::ZERO { 0.0 } else { 0.65 };
    let mesh_rect = rect.shrink(inset);
    let mesh_radius = CornerRadius {
        nw: (radius.nw as f32 - inset).max(0.0).round() as u8,
        ne: (radius.ne as f32 - inset).max(0.0).round() as u8,
        sw: (radius.sw as f32 - inset).max(0.0).round() as u8,
        se: (radius.se as f32 - inset).max(0.0).round() as u8,
    };
    let ring = rounded_rect_points(mesh_rect, mesh_radius, 8);
    let c = mesh_rect.center();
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
        .fill(color.linear_multiply(0.16))
        .corner_radius(CornerRadius::same(14))
        .stroke(Stroke::NONE)
        .inner_margin(egui::Margin::symmetric(14, 8))
        .show(ui, |ui| {
            ui.horizontal(|ui| {
                ui.label(RichText::new(text).color(color).size(12.0));
                ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                    let (cr, resp) = ui.allocate_exact_size(Vec2::splat(22.0), Sense::click());
                    if resp.hovered() {
                        ui.painter().circle_filled(cr.center(), 10.0, color.linear_multiply(0.18));
                    }
                    icons::paint(
                        ui.painter(),
                        Rect::from_center_size(cr.center(), Vec2::splat(10.0)),
                        Icon::Close,
                        if resp.hovered() { color } else { color.linear_multiply(0.85) },
                    );
                    if resp.clicked() {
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
