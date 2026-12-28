pub mod flags;
pub mod icons;
pub mod theme;

use crate::controller::{BackendCmd, BackendHandle, SharedState};
use champy_core::auto_switch::PhysicalTransport;
use champy_core::link_utils::{extract_country_code, now_epoch_seconds, now_millis};
use champy_core::model::{
    format_rate_bps, ping_tier, Accent, AppSettings, PingTier, ProcessSplitMode, Profile,
    RoutingMode, ServersSort, SpoofMode, Subscription, ThemeMode, TunnelMode, TunnelState,
    UiLanguage, WfpLeakPreset, PING_FAILED, PING_MEASURING, STANDALONE_SUBSCRIPTION_ID,
};
use champy_core::spoof::SpoofField;
use champy_core::storage::filter_and_sort_profiles;
use champy_core::sub_headers::format_subscription_info;
use champy_win::elevation::ServiceInstallState;
use chrono::{Local, TimeZone, Timelike};
use egui::{
    pos2, vec2, Align, Color32, ColorImage, CornerRadius, FontFamily, FontId, Layout, Rect,
    RichText, Sense, Shape, Stroke, TextureHandle, TextureOptions, Vec2, ViewportBuilder,
    ViewportCommand, ViewportId,
};
use icons::Icon;
use std::collections::HashMap;
use theme::M3Palette;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Tab {
    Home,
    Servers,
    Routing,
    NetworkSettings,
    Logs,
}

pub enum TrayAction {
    ShowMain,
    ToggleConnect,
    SwitchMode(TunnelMode),
    ToggleWidget,
    Quit,
}

pub struct ChampyApp {
    pub backend: BackendHandle,
    pub tab: Tab,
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
    pub show_main_window: bool,
    pub quitting: bool,
    pub tray_rx: std::sync::mpsc::Receiver<TrayAction>,
    _tray_keepalive: Option<tray_icon::TrayIcon>,
    wallpaper_loaded_path: Option<String>,
    wallpaper_tex: Option<TextureHandle>,
}

impl ChampyApp {
    pub fn new(
        backend: BackendHandle,
        tray_rx: std::sync::mpsc::Receiver<TrayAction>,
        tray_keepalive: Option<tray_icon::TrayIcon>,
        start_minimized: bool,
    ) -> Self {
        Self {
            backend,
            tab: Tab::Home,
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
            show_main_window: !start_minimized,
            quitting: false,
            tray_rx,
            _tray_keepalive: tray_keepalive,
            wallpaper_loaded_path: None,
            wallpaper_tex: None,
        }
    }

    fn ensure_wallpaper_texture(&mut self, ctx: &egui::Context, path: Option<&str>) {
        if self.wallpaper_loaded_path.as_deref() == path {
            return;
        }
        self.wallpaper_loaded_path = path.map(str::to_string);
        self.wallpaper_tex = None;
        let Some(p) = path.filter(|s| !s.trim().is_empty()) else {
            return;
        };
        let Ok(img) = image::open(p) else {
            return;
        };
        // Downscale giant wallpapers to keep GPU texture tiny and fast
        let resized = if img.width() > 1600 || img.height() > 1000 {
            img.resize(1600, 1000, image::imageops::FilterType::Triangle)
        } else {
            img
        };
        let rgba = resized.to_rgba8();
        let size = [rgba.width() as usize, rgba.height() as usize];
        let color_img = ColorImage::from_rgba_unmultiplied(size, rgba.as_raw());
        self.wallpaper_tex = Some(ctx.load_texture("home_wallpaper", color_img, TextureOptions::LINEAR));
    }

    fn drain_tray(&mut self, ctx: &egui::Context, snap: &mut SharedState) {
        while let Ok(act) = self.tray_rx.try_recv() {
            match act {
                TrayAction::ShowMain => {
                    self.show_main_window = true;
                    ctx.send_viewport_cmd(ViewportCommand::Visible(true));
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

    fn render_nav(&mut self, ui: &mut egui::Ui, p: &M3Palette, lang: UiLanguage, st: &SharedState) {
        let ru = lang == UiLanguage::Ru;
        ui.vertical(|ui| {
            ui.add_space(6.0);
            ui.horizontal(|ui| {
                let (dot_r, _) = ui.allocate_exact_size(Vec2::splat(34.0), Sense::hover());
                let dot_color = match st.tunnel_state {
                    TunnelState::Up => p.ping_good,
                    TunnelState::Connecting | TunnelState::Disconnecting => p.ping_mid,
                    TunnelState::Down => p.primary,
                };
                ui.painter()
                    .rect_filled(dot_r, CornerRadius::same(12), dot_color.linear_multiply(0.18));
                ui.painter().circle_filled(dot_r.center(), 6.0, dot_color);
                ui.add_space(2.0);
                ui.vertical(|ui| {
                    ui.label(
                        RichText::new("Chumpy")
                            .size(16.0)
                            .strong()
                            .color(p.on_surface),
                    );
                    ui.label(
                        RichText::new("Xray · Rust")
                            .size(10.5)
                            .color(p.on_surface_subtle),
                    );
                });
            });
            ui.add_space(20.0);

            let items = [
                (Tab::Home, Icon::Home, if ru { "Главная" } else { "Home" }),
                (Tab::Servers, Icon::Globe, if ru { "Серверы" } else { "Servers" }),
                (Tab::Routing, Icon::Route, if ru { "Маршруты" } else { "Routing" }),
                (Tab::NetworkSettings, Icon::Network, if ru { "Сеть и вид" } else { "Network & UI" }),
                (Tab::Logs, Icon::Logs, if ru { "Логи" } else { "Logs" }),
            ];
            for (t, icon, label) in items {
                let selected = self.tab == t;
                let bg = if selected { p.nav_active } else { Color32::TRANSPARENT };
                let fg = if selected { p.on_surface } else { p.on_surface_muted };
                let (rect, resp) = ui.allocate_exact_size(Vec2::new(ui.available_width(), 42.0), Sense::click());
                let draw_bg = if resp.hovered() && !selected {
                    p.surface_low
                } else {
                    bg
                };
                ui.painter()
                    .rect_filled(rect, CornerRadius::same(21), draw_bg);
                let icon_rect = Rect::from_center_size(
                    pos2(rect.left() + 22.0, rect.center().y),
                    Vec2::splat(17.0),
                );
                icons::paint(ui.painter(), icon_rect, icon, if selected { p.primary } else { fg });
                ui.painter().text(
                    pos2(rect.left() + 40.0, rect.center().y),
                    egui::Align2::LEFT_CENTER,
                    label,
                    FontId::proportional(13.5),
                    fg,
                );
                if resp.clicked() {
                    self.tab = t;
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
                    p.surface_low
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
                    egui::Align2::LEFT_CENTER,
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

    fn paint_home_backdrop(&self, ui: &mut egui::Ui, full_rect: Rect, p: &M3Palette, scrim: f32) {
        let painter = ui.painter();
        painter.rect_filled(full_rect, 0.0, p.canvas);

        if let Some(tex) = &self.wallpaper_tex {
            // Cover-fit user wallpaper
            let tex_sz = tex.resolution_vec2();
            let rect_ar = full_rect.width() / full_rect.height().max(1.0);
            let tex_ar = tex_sz.x / tex_sz.y.max(1.0);
            let uv = if rect_ar > tex_ar {
                let h = tex_ar / rect_ar;
                let y0 = (1.0 - h) * 0.5;
                Rect::from_min_max(pos2(0.0, y0), pos2(1.0, y0 + h))
            } else {
                let w = rect_ar / tex_ar;
                let x0 = (1.0 - w) * 0.5;
                Rect::from_min_max(pos2(x0, 0.0), pos2(x0 + w, 1.0))
            };
            painter.image(tex.id(), full_rect, uv, Color32::WHITE);
            let alpha = (scrim.clamp(0.25, 0.92) * 255.0) as u8;
            let scrim_col = Color32::from_rgba_unmultiplied(p.canvas.r(), p.canvas.g(), p.canvas.b(), alpha);
            painter.rect_filled(full_rect, 0.0, scrim_col);
        } else {
            // Soft layered atmospheric accent glow in upper-right matching `.chumpy-home-backdrop`
            let center = pos2(full_rect.left() + full_rect.width() * 0.65, full_rect.top() + full_rect.height() * 0.20);
            let max_r = full_rect.width().max(full_rect.height()) * 0.68;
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
        }
    }

    fn render_home(&mut self, ui: &mut egui::Ui, ctx: &egui::Context, p: &M3Palette, st: &SharedState) {
        let ru = st.settings.ui.language == UiLanguage::Ru;
        let up = st.tunnel_state == TunnelState::Up;
        let connecting = st.tunnel_state == TunnelState::Connecting;
        let busy = matches!(st.tunnel_state, TunnelState::Connecting | TunnelState::Disconnecting);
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

        egui::ScrollArea::vertical()
            .auto_shrink([false, false])
            .show(ui, |ui| {
                ui.add_space(4.0);
                // Eyebrow + expressive serif time-of-day greeting
                ui.label(
                    RichText::new("Chumpy")
                        .size(13.0)
                        .strong()
                        .color(p.primary),
                );
                let greeting = time_of_day_greeting(ru);
                ui.label(
                    RichText::new(greeting)
                        .font(FontId::new(40.0, FontFamily::Name("display".into())))
                        .color(p.on_surface),
                );
                ui.add_space(10.0);

                // Row 1 chips: [● Status] [⏱ Uptime] [Ping ms]
                ui.horizontal_wrapped(|ui| {
                    let (status_txt, status_col) = match st.tunnel_state {
                        TunnelState::Up => (if ru { "Подключено" } else { "Connected" }, p.ping_good),
                        TunnelState::Connecting => (if ru { "Подключение…" } else { "Connecting…" }, p.ping_mid),
                        TunnelState::Disconnecting => (if ru { "Отключение…" } else { "Disconnecting…" }, p.ping_mid),
                        TunnelState::Down => (if ru { "Отключено" } else { "Disconnected" }, p.on_surface_muted),
                    };
                    p.chip_frame(p.chip_bg).show(ui, |ui| {
                        ui.horizontal(|ui| {
                            let (dr, _) = ui.allocate_exact_size(Vec2::splat(9.0), Sense::hover());
                            ui.painter().circle_filled(dr.center(), 4.0, status_col);
                            ui.label(RichText::new(status_txt).size(12.5).strong().color(p.on_surface));
                        });
                    });

                    p.chip_frame(p.chip_bg).show(ui, |ui| {
                        ui.horizontal(|ui| {
                            let (ir, _) = ui.allocate_exact_size(Vec2::splat(13.0), Sense::hover());
                            icons::paint(ui.painter(), ir, Icon::Clock, p.on_surface_muted);
                            ui.label(RichText::new(&uptime_str).size(12.5).color(if up { p.on_surface } else { p.on_surface_muted }));
                        });
                    });

                    let (ping_txt, ping_col) = format_ping_badge(st.telemetry.ping_ms, p, ru);
                    let ping_resp = p.chip_frame(p.chip_bg).show(ui, |ui| {
                        ui.horizontal(|ui| {
                            let (dr, _) = ui.allocate_exact_size(Vec2::splat(8.0), Sense::hover());
                            ui.painter().circle_filled(dr.center(), 3.6, ping_col);
                            ui.label(RichText::new(ping_txt).size(12.5).strong().color(ping_col));
                        });
                    });
                    if ping_resp.response.interact(Sense::click()).on_hover_text(if ru { "Перемерить пинг" } else { "Refresh ping" }).clicked() && up {
                        self.backend.send(BackendCmd::PingActive);
                    }
                });

                ui.add_space(2.0);
                // Row 2 chips: [↓ 0 B/s · ↑ 0 B/s] + compact [System Proxy | Native TUN]
                ui.horizontal_wrapped(|ui| {
                    p.chip_frame(p.chip_bg).show(ui, |ui| {
                        let down = if up { format_rate_bps(st.telemetry.down_bps) } else { "0 B/s".to_string() };
                        let upload = if up { format_rate_bps(st.telemetry.up_bps) } else { "0 B/s".to_string() };
                        ui.horizontal(|ui| {
                            ui.label(RichText::new(format!("↓ {down}")).size(12.5).color(if up { p.ping_good } else { p.on_surface_muted }));
                            ui.label(RichText::new("·").size(12.5).color(p.on_surface_subtle));
                            ui.label(RichText::new(format!("↑ {upload}")).size(12.5).color(if up { p.primary } else { p.on_surface_muted }));
                        });
                    });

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

                ui.add_space(22.0);

                // Responsive 2-column (or stacked) lower Bento grid
                let draw_primary_col = |app: &mut ChampyApp, ui: &mut egui::Ui| {
                    // Wide active server card (border-radius: 26, click -> Servers)
                    let card_resp = p.tonal_card(p.card_glass, 26, 16).show(ui, |ui| {
                        ui.set_width(ui.available_width());
                        ui.horizontal(|ui| {
                            let cc = selected_profile.and_then(|pr| extract_country_code(&pr.remarks));
                            flags::draw_scalloped_flag_badge(
                                ui,
                                cc.as_deref(),
                                up,
                                46.0,
                                p.primary,
                                p.surface_high,
                                p.on_surface,
                            );
                            ui.add_space(6.0);
                            ui.vertical(|ui| {
                                let src_name = selected_sub
                                    .map(|s| format!("{} →", s.name))
                                    .unwrap_or_else(|| if ru { "Вручную →".to_string() } else { "Manual →".to_string() });
                                ui.label(RichText::new(src_name).size(11.5).color(p.on_surface_muted));
                                if let Some(prof) = selected_profile {
                                    ui.label(
                                        RichText::new(&prof.remarks)
                                            .size(16.0)
                                            .strong()
                                            .color(p.on_surface),
                                    );
                                    let meta = if st.settings.ui.mask_addresses {
                                        prof.profile_type.label().to_string()
                                    } else {
                                        format!("{} · {}:{}", prof.profile_type.label(), prof.server, prof.server_port)
                                    };
                                    ui.label(RichText::new(meta).size(11.5).color(p.on_surface_subtle));
                                } else {
                                    ui.label(
                                        RichText::new(if ru { "Выберите сервер" } else { "Choose a server" })
                                            .size(15.5)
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
                    }

                    ui.add_space(14.0);

                    // Signature Chumpy wide pill wavy connect button (`height: 72px`)
                    let wave_clicked = draw_wavy_connect_button(
                        ui,
                        ctx,
                        p,
                        st.tunnel_state,
                        busy,
                        ru,
                        st.settings.ui.slow_animations,
                    );
                    if wave_clicked && !busy {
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
                    // Subscription card
                    p.tonal_card(p.card_glass, 26, 18).show(ui, |ui| {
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
                                    ui.label(RichText::new(&sub.name).size(14.5).strong().color(p.on_surface));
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
                            ui.add_space(4.0);
                            if ui.button(if ru { "+ Импорт подписки" } else { "+ Import subscription" }).clicked() {
                                app.show_import_modal = true;
                            }
                        }
                    });

                    ui.add_space(12.0);
                    // Quick mini-widget toggle card
                    p.tonal_card(p.card_glass, 22, 14).show(ui, |ui| {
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
                                let btn = egui::Button::new(
                                    RichText::new(if on { if ru { "Выкл" } else { "Off" } } else { if ru { "Вкл" } else { "On" } })
                                        .size(12.0)
                                        .strong()
                                        .color(if on { p.on_primary } else { p.on_surface }),
                                )
                                .fill(if on { p.primary } else { p.surface_high })
                                .stroke(Stroke::NONE)
                                .corner_radius(CornerRadius::same(12));
                                if ui.add(btn).clicked() {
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

    fn render_servers(&mut self, ui: &mut egui::Ui, p: &M3Palette, st: &SharedState) {
        let ru = st.settings.ui.language == UiLanguage::Ru;
        let unmerged = st.settings.connection.unmerge_configs;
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

        // 1. Top subscription hero card (stacked 2 icon buttons left, metadata right)
        p.tonal_card(p.surface, 26, 16).show(ui, |ui| {
            ui.set_width(ui.available_width());
            ui.horizontal(|ui| {
                // Stacked 2 rounded icon buttons: Import + Refresh
                ui.vertical(|ui| {
                    ui.spacing_mut().item_spacing.y = 6.0;
                    if icon_square_btn(ui, Icon::Plus, p.surface_high, p.surface_highest, p.on_surface, 36.0, if ru { "Импорт / добавить подписку" } else { "Import subscription" }).clicked() {
                        self.show_import_modal = true;
                    }
                    let can_refresh = !unmerged && selected_sub_id != STANDALONE_SUBSCRIPTION_ID;
                    if icon_square_btn(
                        ui,
                        Icon::Refresh,
                        if can_refresh { p.selected_row } else { p.surface_high },
                        p.selected_row_hover,
                        if can_refresh { p.primary } else { p.on_surface_subtle },
                        36.0,
                        if ru { "Обновить подписку" } else { "Refresh subscription" },
                    )
                    .clicked()
                        && can_refresh
                    {
                        self.backend.send(BackendCmd::RefreshSubscription(selected_sub_id.clone()));
                    }
                });

                ui.add_space(6.0);

                // Subscription title, switcher, update timestamp, quota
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
                            if icon_square_btn(ui, Icon::Trash, Color32::TRANSPARENT, p.surface_high, p.ping_bad, 28.0, if ru { "Удалить подписку" } else { "Delete subscription" }).clicked() {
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
                        if let Some(progress) = info.progress {
                            ui.add_space(4.0);
                            draw_progress_bar(ui, progress, if info.is_expired { p.ping_bad } else { p.primary }, p.surface_highest);
                        }
                    } else if unmerged {
                        ui.label(
                            RichText::new(if ru {
                                "Показаны все конфиги без дедупликации с бейджами источников"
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

        // 2. Compact wrapping toolbar — ZERO clipping even at 860–880px width!
        ui.horizontal_wrapped(|ui| {
            ui.spacing_mut().item_spacing = vec2(8.0, 8.0);

            // Server count chip
            p.chip_frame(p.surface).show(ui, |ui| {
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

            // #DIR unmerge toggle chip with vector icon
            let dir_bg = if unmerged { p.primary } else { p.surface };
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

            // Compact Protocol dropdown (FIXES `wiregu...` overflow!)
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

            // Alive-only chip
            let alive_btn = egui::Button::new(
                RichText::new(if ru { "Только живые" } else { "Alive only" })
                    .size(12.0)
                    .color(if self.alive_only { p.on_primary } else { p.on_surface_muted }),
            )
            .fill(if self.alive_only { p.primary } else { p.surface })
            .stroke(Stroke::NONE)
            .corner_radius(CornerRadius::same(14))
            .min_size(Vec2::new(0.0, 32.0));
            if ui.add(alive_btn).clicked() {
                self.alive_only = !self.alive_only;
            }

            // Sort dropdown with vector icon
            let sort_cur = st.settings.connection.servers_sort;
            let sort_lbl = match sort_cur {
                ServersSort::Order => if ru { "Порядок" } else { "Order" },
                ServersSort::Name => if ru { "Имя" } else { "Name" },
                ServersSort::Ping => if ru { "по Пингу" } else { "Ping" },
                ServersSort::LastUsed => if ru { "Недавние" } else { "Recent" },
            };
            p.chip_frame(p.surface).show(ui, |ui| {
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

            // Search toggle / adaptive input
            let search_active = self.search_expanded || !self.search_query.is_empty();
            if icon_square_btn(
                ui,
                Icon::Search,
                if search_active { p.selected_row } else { p.surface },
                p.surface_high,
                if search_active { p.primary } else { p.on_surface_muted },
                32.0,
                if ru { "Поиск" } else { "Search" },
            )
            .clicked()
            {
                self.search_expanded = !self.search_expanded;
            }

            // Bulk ping button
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
            p.tonal_card(p.surface, 16, 8).show(ui, |ui| {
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

        // 3. M3 Expressive segmented server list (`gap: 3px`, virtualized `show_rows`)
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
                    let is_first = idx == 0;
                    let is_last = idx + 1 == count;

                    let radius = if is_sel {
                        CornerRadius::same(22)
                    } else {
                        CornerRadius {
                            nw: if is_first { 24 } else { 6 },
                            ne: if is_first { 24 } else { 6 },
                            sw: if is_last { 24 } else { 6 },
                            se: if is_last { 24 } else { 6 },
                        }
                    };
                    let bg = if is_sel { p.selected_row } else { p.surface };
                    let fg = p.on_surface;
                    let sub_fg = if is_sel {
                        p.on_surface.linear_multiply(0.80)
                    } else {
                        p.on_surface_muted
                    };
                    let cc = extract_country_code(&prof.remarks);

                    if is_sel && !is_first {
                        ui.add_space(2.0);
                    }
                    let row_frame = egui::Frame::new()
                        .fill(bg)
                        .corner_radius(radius)
                        .stroke(Stroke::NONE)
                        .inner_margin(egui::Margin::symmetric(14, 9));
                    let resp = row_frame.show(ui, |ui| {
                        ui.set_min_height(row_height - 22.0);
                        ui.horizontal(|ui| {
                            flags::draw_scalloped_flag_badge(
                                ui,
                                cc.as_deref(),
                                is_sel,
                                42.0,
                                p.primary,
                                p.surface_high,
                                p.on_surface,
                            );
                            ui.add_space(4.0);
                            ui.vertical(|ui| {
                                ui.horizontal(|ui| {
                                    ui.label(RichText::new(&prof.remarks).size(14.0).strong().color(fg));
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
                    });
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

    fn render_routing(&mut self, ui: &mut egui::Ui, p: &M3Palette, st: &SharedState) {
        let ru = st.settings.ui.language == UiLanguage::Ru;
        let mut s = st.settings.clone();
        let mut changed = false;

        egui::ScrollArea::vertical().auto_shrink([false, false]).show(ui, |ui| {
            p.tonal_card(p.surface, 24, 18).show(ui, |ui| {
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
                changed |= ui.checkbox(&mut s.connection.bypass_lan, if ru { "Обходить LAN (geoip:private / <local>)" } else { "Bypass LAN" }).changed();
                changed |= ui.checkbox(&mut s.connection.block_udp_443, if ru { "Блокировать UDP 443 (QUIC → TCP sniffing)" } else { "Block UDP 443 (QUIC)" }).changed();
            });

            ui.add_space(14.0);
            p.tonal_card(p.surface, 24, 18).show(ui, |ui| {
                ui.set_width(ui.available_width());
                ui.label(RichText::new(if ru { "Native TUN и защита от утечек DNS (WFP)" } else { "Native TUN & DNS leak protection (WFP)" }).size(15.0).strong());
                ui.add_space(6.0);
                changed |= ui.checkbox(&mut s.connection.tun_ipv6, if ru { "Маршрутизировать IPv6 (::/0)" } else { "Route IPv6 (::/0)" }).changed();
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
                ui.add_space(6.0);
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
            p.tonal_card(p.surface, 24, 18).show(ui, |ui| {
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
            p.tonal_card(p.surface, 24, 18).show(ui, |ui| {
                ui.set_width(ui.available_width());
                changed |= ui.checkbox(&mut s.connection.custom_routing.enabled, if ru { "Пользовательские правила (эксклюзивно)" } else { "Custom routing (exclusive)" }).changed();
                if s.connection.custom_routing.enabled {
                    ui.add_space(6.0);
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


    fn render_network_settings(&mut self, ui: &mut egui::Ui, p: &M3Palette, st: &SharedState) {
        let ru = st.settings.ui.language == UiLanguage::Ru;
        let mut s = st.settings.clone();
        let mut changed = false;

        egui::ScrollArea::vertical().auto_shrink([false, false]).show(ui, |ui| {
            // Spoofer (Happ / INCY / Off) — Chumpy M3 Expressive segmented card stack
            self.render_spoofer_section(ui, p, &mut s, &mut changed, ru);
            ui.add_space(14.0);

            // Auto-switch (#expiemember)
            p.tonal_card(p.surface, 24, 18).show(ui, |ui| {
                ui.set_width(ui.available_width());
                ui.label(
                    RichText::new(if ru {
                        "Автопереключение Wi-Fi ↔ Ethernet / SSID (#expiemember)"
                    } else {
                        "Wi-Fi ↔ Ethernet / SSID auto-switch (#expiemember)"
                    })
                    .size(15.0)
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
                    None => if ru { "Не обнаружено" } else { "None detected" }.to_string(),
                };
                ui.label(
                    RichText::new(format!(
                        "{}: {net_desc} · {}: {}",
                        if ru { "Текущая физическая сеть" } else { "Current physical network" },
                        if ru { "отфильтровано виртуальных/Wintun" } else { "virtual/Wintun filtered" },
                        st.filtered_virtual_count
                    ))
                    .size(11.5)
                    .color(p.on_surface_muted),
                );
                if let Some(pend) = &st.pending_auto_switch {
                    ui.label(RichText::new(format!("Debounce 3s → {:?}", pend.transport)).size(11.5).color(p.ping_mid));
                }
                ui.add_space(4.0);
                changed |= ui.checkbox(&mut s.connection.network_auto_switch_enabled, if ru { "Включить автопереключение (debounce 3 с)" } else { "Enable auto-switch (3s debounce)" }).changed();
                changed |= ui.checkbox(&mut s.connection.preferred_transport_is_ethernet, if ru { "Приоритет Ethernet над Wi-Fi" } else { "Prefer Ethernet over Wi-Fi" }).changed();

                let selectable: Vec<&Profile> = st.profiles.iter().filter(|pr| pr.is_selectable()).collect();
                ui.add_space(4.0);
                ui.horizontal_wrapped(|ui| {
                    ui.label("Wi-Fi:");
                    profile_dropdown(ui, "wifi_prof", &mut s.connection.wifi_profile_id, &selectable, ru, &mut changed);
                    ui.add_space(12.0);
                    ui.label("Ethernet:");
                    profile_dropdown(ui, "eth_prof", &mut s.connection.ethernet_profile_id, &selectable, ru, &mut changed);
                });
                ui.add_space(4.0);
                ui.horizontal_wrapped(|ui| {
                    ui.add(egui::TextEdit::singleline(&mut self.new_ssid_name).hint_text("SSID").desired_width(140.0));
                    let mut opt = if self.new_ssid_profile.is_empty() { None } else { Some(self.new_ssid_profile.clone()) };
                    let mut dummy = false;
                    profile_dropdown(ui, "ssid_prof", &mut opt, &selectable, ru, &mut dummy);
                    self.new_ssid_profile = opt.unwrap_or_default();
                    if ui.button("+ SSID").clicked() && !self.new_ssid_name.trim().is_empty() && !self.new_ssid_profile.is_empty() {
                        s.connection.ssid_profile_rules.insert(self.new_ssid_name.trim().to_string(), self.new_ssid_profile.clone());
                        self.new_ssid_name.clear();
                        changed = true;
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
                    changed = true;
                }
            });

            ui.add_space(14.0);
            // Theme, AMOLED, Accents & Wallpaper
            p.tonal_card(p.surface, 24, 18).show(ui, |ui| {
                ui.set_width(ui.available_width());
                ui.label(RichText::new(if ru { "Внешний вид (Material 3 Expressive)" } else { "Appearance (Material 3 Expressive)" }).size(15.0).strong());
                ui.add_space(6.0);
                ui.horizontal_wrapped(|ui| {
                    ui.spacing_mut().item_spacing = vec2(6.0, 6.0);
                    for (m, lbl) in [
                        (ThemeMode::System, "System"),
                        (ThemeMode::Dark, "Dark"),
                        (ThemeMode::Light, "Light"),
                    ] {
                        let active = s.ui.theme_mode == m && !s.ui.amoled;
                        if tonal_chip_selectable(ui, p, active, lbl).clicked() {
                            s.ui.theme_mode = m;
                            if m == ThemeMode::Light {
                                s.ui.amoled = false;
                            }
                            changed = true;
                        }
                    }
                    changed |= ui.checkbox(&mut s.ui.amoled, "AMOLED (#000)").changed();
                });

                ui.add_space(8.0);
                ui.label(RichText::new(if ru { "Акцент:" } else { "Accent:" }).size(12.0).color(p.on_surface_muted));
                ui.horizontal_wrapped(|ui| {
                    ui.spacing_mut().item_spacing = vec2(6.0, 6.0);
                    for acc in Accent::PRESETS {
                        if tonal_chip_selectable(ui, p, s.ui.accent == *acc, acc.label(ru)).clicked() {
                            s.ui.accent = *acc;
                            changed = true;
                        }
                    }
                });
                if s.ui.accent == Accent::Custom {
                    ui.horizontal(|ui| {
                        ui.label("Hex:");
                        if ui.text_edit_singleline(&mut s.ui.custom_accent_hex).changed() {
                            changed = true;
                        }
                    });
                }

                ui.add_space(10.0);
                // Optional Home wallpaper picker + scrim opacity slider
                ui.horizontal_wrapped(|ui| {
                    let (ir, _) = ui.allocate_exact_size(Vec2::splat(16.0), Sense::hover());
                    icons::paint(ui.painter(), ir, Icon::Image, p.primary);
                    ui.label(RichText::new(if ru { "Обои Главной:" } else { "Home wallpaper:" }).size(12.5).strong());
                    if ui.button(if ru { "Выбрать изображение…" } else { "Choose image…" }).clicked() {
                        if let Some(path) = rfd::FileDialog::new()
                            .add_filter("Images", &["png", "jpg", "jpeg", "webp"])
                            .pick_file()
                        {
                            s.ui.wallpaper_path = Some(path.to_string_lossy().into_owned());
                            changed = true;
                        }
                    }
                    if s.ui.wallpaper_path.is_some() {
                        if ui.button(if ru { "Убрать" } else { "Clear" }).clicked() {
                            s.ui.wallpaper_path = None;
                            changed = true;
                        }
                    }
                });
                if s.ui.wallpaper_path.is_some() {
                    ui.horizontal(|ui| {
                        ui.label(RichText::new(if ru { "Затемнение:" } else { "Scrim:" }).size(12.0).color(p.on_surface_muted));
                        if ui.add(egui::Slider::new(&mut s.ui.wallpaper_scrim, 0.30..=0.90)).changed() {
                            changed = true;
                        }
                    });
                }

                ui.add_space(10.0);
                ui.horizontal_wrapped(|ui| {
                    ui.label(if ru { "Язык:" } else { "Language:" });
                    if tonal_chip_selectable(ui, p, s.ui.language == UiLanguage::Ru, "Русский").clicked() {
                        s.ui.language = UiLanguage::Ru;
                        changed = true;
                    }
                    if tonal_chip_selectable(ui, p, s.ui.language == UiLanguage::En, "English").clicked() {
                        s.ui.language = UiLanguage::En;
                        changed = true;
                    }
                });
                ui.add_space(6.0);
                changed |= ui.checkbox(&mut s.ui.compact_server_list, if ru { "Компактный список серверов" } else { "Compact server list" }).changed();
                changed |= ui.checkbox(&mut s.ui.mask_addresses, if ru { "Скрывать адреса серверов" } else { "Mask server addresses" }).changed();
                changed |= ui.checkbox(&mut s.ui.slow_animations, if ru { "Замедленные анимации (0.5×)" } else { "Slow animations (0.5×)" }).changed();
                changed |= ui.checkbox(&mut s.connection.close_to_tray, if ru { "Сворачивать в трей при закрытии" } else { "Minimize to tray on close" }).changed();
                changed |= ui.checkbox(&mut s.connection.autostart_windows, if ru { "Автозапуск с Windows" } else { "Start with Windows" }).changed();
                changed |= ui.checkbox(&mut s.connection.mini_widget_enabled, if ru { "Окно мини-виджета поверх всех окон" } else { "Always-on-top mini-widget" }).changed();
                ui.add_space(4.0);
                ui.horizontal_wrapped(|ui| {
                    ui.label("Delay URL:");
                    if ui.add(egui::TextEdit::singleline(&mut s.connection.delay_test_url).desired_width(280.0)).changed() {
                        changed = true;
                    }
                });
            });

            ui.add_space(14.0);
            // Service management
            p.tonal_card(p.surface, 24, 18).show(ui, |ui| {
                ui.set_width(ui.available_width());
                ui.label(RichText::new("ChampyVpnService (C2 TUN)").size(15.0).strong());
                ui.label(
                    RichText::new(format!("State: {:?} · Assets: {}", st.service_state, st.assets_dir.display()))
                        .size(11.5)
                        .color(p.on_surface_muted),
                );
                changed |= ui.checkbox(&mut s.connection.prefer_service_for_tun, if ru { "Использовать службу (без повторных UAC)" } else { "Prefer service (no repeated UAC)" }).changed();
                ui.add_space(6.0);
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

        if changed {
            self.backend.send(BackendCmd::SaveSettings(s));
        }
    }

    fn render_spoofer_section(
        &mut self,
        ui: &mut egui::Ui,
        p: &M3Palette,
        s: &mut AppSettings,
        changed: &mut bool,
        ru: bool,
    ) {
        let seg_frame = |first: bool, last: bool| -> egui::Frame {
            egui::Frame::new()
                .fill(p.surface)
                .stroke(Stroke::NONE)
                .corner_radius(CornerRadius {
                    nw: if first { 24 } else { 6 },
                    ne: if first { 24 } else { 6 },
                    sw: if last { 24 } else { 6 },
                    se: if last { 24 } else { 6 },
                })
                .inner_margin(egui::Margin::symmetric(18, 14))
        };

        let mode = s.connection.spoof.mode;
        let subtitle = match mode {
            SpoofMode::Happ => if ru { "Маскировка под Happ" } else { "Spoofing as Happ" },
            SpoofMode::Incy => if ru { "Маскировка под INCY" } else { "Spoofing as INCY" },
            SpoofMode::Off => if ru { "Выключено" } else { "Off" },
        };

        ui.vertical(|ui| {
            ui.spacing_mut().item_spacing.y = 3.0;

            // 1. Header card: "Спуффер" + [H] [INCY] [⊘]
            seg_frame(true, false).show(ui, |ui| {
                ui.set_width(ui.available_width());
                ui.horizontal(|ui| {
                    ui.vertical(|ui| {
                        ui.label(
                            RichText::new(if ru { "Спуффер" } else { "Spoofer" })
                                .size(15.0)
                                .strong()
                                .color(p.on_surface),
                        );
                        ui.label(
                            RichText::new(subtitle)
                                .size(12.0)
                                .color(p.on_surface_muted),
                        );
                    });
                    ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                        ui.spacing_mut().item_spacing.x = 6.0;
                        // Right-to-left order: [⊘] [INCY] [H]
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

            // 2. Expandable drawer toggle: "Изменить данные маскировки"
            let toggle_resp = seg_frame(false, !self.spoof_expanded).show(ui, |ui| {
                ui.set_width(ui.available_width());
                ui.horizontal(|ui| {
                    ui.label(
                        RichText::new(if ru {
                            "Изменить данные маскировки"
                        } else {
                            "Edit spoof fingerprint"
                        })
                        .size(13.5)
                        .color(p.on_surface),
                    );
                    ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                        let (r, _) = ui.allocate_exact_size(Vec2::new(36.0, 28.0), Sense::hover());
                        ui.painter().rect_filled(r, CornerRadius::same(11), p.surface_high);
                        let icon = if self.spoof_expanded {
                            Icon::ChevronDown
                        } else {
                            Icon::ChevronRight
                        };
                        icons::paint(
                            ui.painter(),
                            Rect::from_center_size(r.center(), Vec2::splat(16.0)),
                            icon,
                            p.on_surface_muted,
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

            if !self.spoof_expanded {
                return;
            }

            // 3. "Отправлять HWID" toggle row
            seg_frame(false, false).show(ui, |ui| {
                ui.set_width(ui.available_width());
                ui.horizontal(|ui| {
                    ui.vertical(|ui| {
                        ui.label(
                            RichText::new(if ru { "Отправлять HWID" } else { "Send HWID" })
                                .size(13.5)
                                .strong()
                                .color(p.on_surface),
                        );
                        ui.label(
                            RichText::new(if ru {
                                "Передавать идентификатор устройства при подмене клиента"
                            } else {
                                "Send device identifier (x-hwid / X-Device-ID) when spoofing"
                            })
                            .size(11.5)
                            .color(p.on_surface_muted),
                        );
                    });
                    ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                        let active = s.connection.spoof.send_hwid;
                        let bg = if active { p.primary } else { p.surface_high };
                        let hbg = if active { p.primary_hover } else { p.surface_highest };
                        let fg = if active { p.on_primary } else { p.on_surface_muted };
                        let (rect, resp) = ui.allocate_exact_size(Vec2::new(44.0, 36.0), Sense::click());
                        ui.painter().rect_filled(
                            rect,
                            CornerRadius::same(12),
                            if resp.hovered() { hbg } else { bg },
                        );
                        icons::paint(
                            ui.painter(),
                            Rect::from_center_size(rect.center(), Vec2::splat(18.0)),
                            Icon::Phone,
                            fg,
                        );
                        if resp
                            .on_hover_text(if active {
                                if ru { "HWID отправляется" } else { "HWID enabled" }
                            } else if ru {
                                "HWID скрыт"
                            } else {
                                "HWID disabled"
                            })
                            .clicked()
                        {
                            s.connection.spoof.send_hwid = !active;
                            *changed = true;
                        }
                    });
                });
            });

            // 4. "Пересоздать личность" + Android/Windows quick presets
            seg_frame(false, false).show(ui, |ui| {
                ui.set_width(ui.available_width());
                ui.horizontal(|ui| {
                    ui.vertical(|ui| {
                        ui.label(
                            RichText::new(if ru {
                                "Пересоздать личность"
                            } else {
                                "Regenerate identity"
                            })
                            .size(13.5)
                            .strong()
                            .color(p.on_surface),
                        );
                        ui.add_space(4.0);
                        ui.horizontal_wrapped(|ui| {
                            ui.spacing_mut().item_spacing = vec2(6.0, 4.0);
                            let is_android = s.connection.spoof.os_name.eq_ignore_ascii_case("Android");
                            let is_win = s.connection.spoof.os_name.eq_ignore_ascii_case("Windows");
                            if tonal_chip_selectable(ui, p, is_android, "Android").clicked() {
                                s.connection.spoof.apply_android_preset();
                                self.editing_spoof_field = None;
                                *changed = true;
                            }
                            if tonal_chip_selectable(ui, p, is_win, "Windows").clicked() {
                                s.connection.spoof.apply_windows_preset();
                                self.editing_spoof_field = None;
                                *changed = true;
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
                            if ru {
                                "Сгенерировать новые ID пользователя и HWID"
                            } else {
                                "Generate new random user ID and HWID"
                            },
                        )
                        .clicked()
                        {
                            self.editing_spoof_field = None;
                            self.backend.send(BackendCmd::RegenerateSpoofIdentity);
                        }
                    });
                });
            });

            // 5. 7 editable fingerprint rows matching Chumpy Android screenshots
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

                seg_frame(false, is_last).show(ui, |ui| {
                    ui.set_width(ui.available_width());
                    if is_editing {
                        ui.horizontal(|ui| {
                            let edit_w = (ui.available_width() - 86.0).max(140.0);
                            let resp = ui.add(
                                egui::TextEdit::singleline(&mut self.spoof_edit_buf)
                                    .desired_width(edit_w),
                            );
                            if self.spoof_edit_focus_pending {
                                resp.request_focus();
                                self.spoof_edit_focus_pending = false;
                            }
                            let enter = resp.lost_focus() && ui.input(|i| i.key_pressed(egui::Key::Enter));
                            let esc = ui.input(|i| i.key_pressed(egui::Key::Escape));

                            if enter
                                || icon_square_btn(
                                    ui,
                                    Icon::Check,
                                    p.primary,
                                    p.primary_hover,
                                    p.on_primary,
                                    32.0,
                                    if ru { "Сохранить" } else { "Save" },
                                )
                                .clicked()
                            {
                                s.connection.spoof.set_field(*field, &self.spoof_edit_buf);
                                self.editing_spoof_field = None;
                                *changed = true;
                            }
                            if esc
                                || icon_square_btn(
                                    ui,
                                    Icon::Close,
                                    p.surface_high,
                                    p.surface_highest,
                                    p.on_surface_muted,
                                    32.0,
                                    if ru { "Отмена" } else { "Cancel" },
                                )
                                .clicked()
                            {
                                self.editing_spoof_field = None;
                            }
                        });
                        ui.label(RichText::new(*label).size(11.5).color(p.on_surface_muted));
                    } else {
                        let row_resp = ui.horizontal(|ui| {
                            ui.vertical(|ui| {
                                let text_col = if mode == SpoofMode::Off {
                                    p.on_surface_muted
                                } else {
                                    p.on_surface
                                };
                                ui.add(
                                    egui::Label::new(
                                        RichText::new(&current_val)
                                            .size(14.0)
                                            .strong()
                                            .color(text_col),
                                    )
                                    .wrap(),
                                );
                                ui.label(
                                    RichText::new(*label)
                                        .size(11.5)
                                        .color(p.on_surface_muted),
                                );
                            });
                            ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                                let (rect, btn_resp) =
                                    ui.allocate_exact_size(Vec2::new(38.0, 34.0), Sense::click());
                                let fill = if btn_resp.hovered() {
                                    p.selected_row_hover
                                } else {
                                    p.selected_row
                                };
                                ui.painter().rect_filled(rect, CornerRadius::same(17), fill);
                                icons::paint(
                                    ui.painter(),
                                    Rect::from_center_size(rect.center(), Vec2::splat(16.0)),
                                    Icon::Edit,
                                    p.primary,
                                );
                                if btn_resp
                                    .on_hover_text(if ru { "Изменить" } else { "Edit" })
                                    .clicked()
                                {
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
    }

    fn render_logs(&mut self, ui: &mut egui::Ui, p: &M3Palette, st: &SharedState) {
        let ru = st.settings.ui.language == UiLanguage::Ru;
        egui::ScrollArea::vertical().auto_shrink([false, false]).show(ui, |ui| {
            ui.horizontal_wrapped(|ui| {
                if ui.button(if ru { "Копировать логи" } else { "Copy logs" }).clicked() {
                    if let Ok(mut cb) = arboard::Clipboard::new() {
                        let _ = cb.set_text(st.logs.join("\n"));
                    }
                }
                if ui.button(if ru { "Копировать конфиг (redacted)" } else { "Copy redacted config" }).clicked() {
                    if let Ok(mut cb) = arboard::Clipboard::new() {
                        let _ = cb.set_text(st.last_config_redacted.clone());
                    }
                }
            });
            ui.add_space(10.0);
            p.tonal_card(p.surface, 22, 16).show(ui, |ui| {
                ui.set_width(ui.available_width());
                ui.label(RichText::new(if ru { "Журнал событий" } else { "Event log" }).size(13.0).strong());
                ui.add_space(4.0);
                egui::ScrollArea::vertical().id_salt("logs_inner").max_height(260.0).stick_to_bottom(true).show(ui, |ui| {
                    if st.logs.is_empty() {
                        ui.label(RichText::new(if ru { "Записей пока нет" } else { "No log entries yet" }).size(11.5).color(p.on_surface_subtle));
                    }
                    for line in &st.logs {
                        ui.label(RichText::new(line).monospace().size(11.0).color(p.on_surface_muted));
                    }
                });
            });
            if !st.last_config_redacted.is_empty() {
                ui.add_space(14.0);
                p.tonal_card(p.surface, 22, 16).show(ui, |ui| {
                    ui.set_width(ui.available_width());
                    ui.label(RichText::new("Xray JSON (redacted)").size(13.0).strong());
                    ui.add_space(4.0);
                    egui::ScrollArea::vertical().id_salt("cfg_inner").max_height(240.0).show(ui, |ui| {
                        ui.label(RichText::new(&st.last_config_redacted).monospace().size(10.5).color(p.on_surface_muted));
                    });
                });
            }
            ui.add_space(28.0);
        });
    }

    fn render_import_modal(&mut self, ctx: &egui::Context, p: &M3Palette, st: &SharedState) {
        let ru = st.settings.ui.language == UiLanguage::Ru;
        egui::Window::new(if ru { "Импорт подписки или конфигов" } else { "Import subscription or configs" })
            .collapsible(false)
            .resizable(false)
            .anchor(egui::Align2::CENTER_CENTER, Vec2::ZERO)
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

    fn render_mini_widget(&self, ctx: &egui::Context, p: &M3Palette, st: &SharedState) {
        let ru = st.settings.ui.language == UiLanguage::Ru;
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
                        flags::draw_scalloped_flag_badge(ui, cc.as_deref(), up, 36.0, p.primary, p.surface_high, p.on_surface);
                        ui.vertical(|ui| {
                            ui.label(
                                RichText::new(prof.map(|pr| pr.remarks.as_str()).unwrap_or("Chumpy"))
                                    .size(13.0)
                                    .strong()
                                    .color(p.on_surface),
                            );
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
        self.ensure_wallpaper_texture(&ctx, snap.settings.ui.wallpaper_path.as_deref());

        if snap.settings.ui.accent == Accent::Rainbow {
            ctx.request_repaint_after(std::time::Duration::from_millis(66));
        }

        if self.show_main_window {
            // Tone-separated sidebar with NO vertical divider line
            egui::Panel::left("nav_rail")
                .resizable(false)
                .exact_size(196.0)
                .frame(
                    egui::Frame::new()
                        .fill(palette.sidebar)
                        .stroke(Stroke::NONE)
                        .inner_margin(egui::Margin::symmetric(14, 16)),
                )
                .show(ui, |ui| {
                    self.render_nav(ui, &palette, snap.settings.ui.language, &snap);
                });

            egui::CentralPanel::default()
                .frame(
                    egui::Frame::new()
                        .fill(palette.canvas)
                        .stroke(Stroke::NONE)
                        .inner_margin(egui::Margin::symmetric(22, 18)),
                )
                .show(ui, |ui| {
                    if self.tab == Tab::Home {
                        let outer = ui.max_rect().expand2(vec2(22.0, 18.0));
                        self.paint_home_backdrop(ui, outer, &palette, snap.settings.ui.wallpaper_scrim);
                    }

                    if let Some(err) = snap.error_banner.clone() {
                        p_banner(ui, &palette, palette.ping_bad, err, || {
                            if let Ok(mut g) = self.backend.shared.lock() {
                                g.error_banner = None;
                            }
                        });
                        ui.add_space(8.0);
                    }
                    if let Some(toast) = snap.status_toast.clone() {
                        p_banner(ui, &palette, palette.ping_good, toast, || {
                            if let Ok(mut g) = self.backend.shared.lock() {
                                g.status_toast = None;
                            }
                        });
                        ui.add_space(8.0);
                    }

                    match self.tab {
                        Tab::Home => self.render_home(ui, &ctx, &palette, &snap),
                        Tab::Servers => self.render_servers(ui, &palette, &snap),
                        Tab::Routing => self.render_routing(ui, &palette, &snap),
                        Tab::NetworkSettings => self.render_network_settings(ui, &palette, &snap),
                        Tab::Logs => self.render_logs(ui, &palette, &snap),
                    }
                });

            if self.show_import_modal {
                self.render_import_modal(&ctx, &palette, &snap);
            }
        }

        if widget_on && !self.quitting {
            self.render_mini_widget(&ctx, &palette, &snap);
        }
    }
}

/// Signature Chumpy wide pill connect button (`height: 72px`) with animated seamless sine wave
/// matching `ChumpyConnectButton.tsx` (`WAVE_PERIOD = 48`, `strokeWidth = 4.4`, morphs radius when connecting).
fn draw_wavy_connect_button(
    ui: &mut egui::Ui,
    ctx: &egui::Context,
    p: &M3Palette,
    state: TunnelState,
    disabled: bool,
    ru: bool,
    slow: bool,
) -> bool {
    let is_active = matches!(state, TunnelState::Up | TunnelState::Connecting);
    let anim_t = ctx.animate_bool_with_time(
        egui::Id::unique("chumpy_wave_active"),
        is_active,
        if slow { 0.45 } else { 0.24 },
    );

    let size = Vec2::new(ui.available_width(), 72.0);
    let (rect, resp) = ui.allocate_exact_size(size, if disabled { Sense::hover() } else { Sense::click() });
    let press_scale = if resp.is_pointer_button_down_on() && !disabled { 0.985 } else { 1.0 };
    let draw_rect = Rect::from_center_size(rect.center(), rect.size() * press_scale);

    let radius = match state {
        TunnelState::Connecting => CornerRadius::same(28),
        _ => CornerRadius::same(36),
    };
    let idle_bg = if resp.hovered() && !disabled { p.surface_highest } else { p.surface_high };
    let active_bg = if resp.hovered() && !disabled { p.primary_hover } else { p.primary };
    let bg = theme::lerp_color(idle_bg, active_bg, anim_t);
    let fg = theme::lerp_color(p.on_surface, p.on_primary, anim_t);

    let painter = ui.painter();
    painter.rect_filled(draw_rect, radius, bg);

    // Draw smooth continuous sine wave when connecting / connected
    if anim_t > 0.01 {
        let wave_rect = draw_rect.shrink2(vec2(26.0, 0.0));
        let period = 48.0_f32;
        let speed = if state == TunnelState::Connecting { 48.0 / 0.85 } else { 48.0 / 2.4 };
        let phase = (ctx.input(|i| i.time) as f32 * speed) % period;
        let amp = 7.5 * anim_t;
        let cy = draw_rect.center().y;
        let steps = ((wave_rect.width() / 3.0).ceil() as usize).max(20);
        let wave_col = Color32::from_rgba_unmultiplied(fg.r(), fg.g(), fg.b(), (anim_t * 255.0) as u8);

        let mut pts = Vec::with_capacity(steps + 1);
        for i in 0..=steps {
            let x = wave_rect.left() + (wave_rect.width() * i as f32 / steps as f32);
            let y = cy + ((x + phase) / period * std::f32::consts::TAU).sin() * amp;
            pts.push(pos2(x, y));
        }
        // Soft fade mask near left/right edges using segmented alpha strokes
        let fade_w = 24.0_f32;
        for w in pts.windows(2) {
            let xm = (w[0].x + w[1].x) * 0.5;
            let dl = (xm - wave_rect.left()).max(0.0);
            let dr = (wave_rect.right() - xm).max(0.0);
            let edge = (dl.min(dr) / fade_w).clamp(0.0, 1.0);
            let seg_col = Color32::from_rgba_unmultiplied(
                wave_col.r(),
                wave_col.g(),
                wave_col.b(),
                (wave_col.a() as f32 * edge) as u8,
            );
            painter.line_segment([w[0], w[1]], Stroke::new(4.4, seg_col));
        }
    }

    // Disconnected / disconnecting label + power icon
    let label_alpha = (1.0 - anim_t).clamp(0.0, 1.0);
    if label_alpha > 0.02 {
        let lbl_col = Color32::from_rgba_unmultiplied(fg.r(), fg.g(), fg.b(), (label_alpha * 255.0) as u8);
        let text = if state == TunnelState::Disconnecting {
            if ru { "Отключение…" } else { "Disconnecting…" }
        } else if ru {
            "Подключить"
        } else {
            "Connect"
        };
        let galley = painter.layout_no_wrap(
            text.to_string(),
            FontId::proportional(16.0),
            lbl_col,
        );
        let icon_sz = 20.0_f32;
        let gap = 10.0_f32;
        let total_w = icon_sz + gap + galley.size().x;
        let start_x = draw_rect.center().x - total_w * 0.5;
        let icon_rect = Rect::from_center_size(
            pos2(start_x + icon_sz * 0.5, draw_rect.center().y),
            Vec2::splat(icon_sz),
        );
        icons::paint(painter, icon_rect, Icon::Power, lbl_col);
        painter.galley(
            pos2(start_x + icon_sz + gap, draw_rect.center().y - galley.size().y * 0.5),
            galley,
            lbl_col,
        );
    }

    let _ = Shape::Noop;
    resp.clicked() && !disabled
}

fn p_banner(ui: &mut egui::Ui, _p: &M3Palette, color: Color32, text: String, on_close: impl FnOnce()) {
    egui::Frame::new()
        .fill(color.linear_multiply(0.16))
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

fn icon_square_btn(
    ui: &mut egui::Ui,
    icon: Icon,
    bg: Color32,
    hover_bg: Color32,
    fg: Color32,
    side: f32,
    tooltip: &str,
) -> egui::Response {
    let (rect, resp) = ui.allocate_exact_size(Vec2::splat(side), Sense::click());
    let fill = if resp.hovered() { hover_bg } else { bg };
    if fill.a() > 0 {
        ui.painter()
            .rect_filled(rect, CornerRadius::same((side * 0.34).round() as u8), fill);
    }
    let icon_rect = Rect::from_center_size(rect.center(), Vec2::splat(side * 0.50));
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
    // Bold slanted "H" glyph echoing Happ's mark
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
    ui.painter().text(
        rect.center(),
        egui::Align2::CENTER_CENTER,
        label,
        FontId::new(12.5, FontFamily::Proportional),
        fg,
    );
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
    icons::paint(
        ui.painter(),
        Rect::from_center_size(rect.center(), Vec2::splat(18.0)),
        Icon::Ban,
        fg,
    );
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
        let fill_rect = Rect::from_min_size(rect.min, Vec2::new(fill_w, rect.height()));
        ui.painter().rect_filled(fill_rect, CornerRadius::same(3), fg);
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
        .and_then(|pid| profiles.iter().find(|p| p.id == pid).map(|p| p.remarks.as_str()))
        .unwrap_or(if ru { "Не задано" } else { "Unset" });
    egui::ComboBox::from_id_salt(id).selected_text(label).show_ui(ui, |ui| {
        if ui.selectable_value(target, None, if ru { "Не задано" } else { "Unset" }).changed() {
            *changed = true;
        }
        for pr in profiles {
            if ui.selectable_value(target, Some(pr.id.clone()), &pr.remarks).changed() {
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
