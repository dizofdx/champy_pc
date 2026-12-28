pub mod flags;
pub mod theme;

use crate::controller::{BackendCmd, BackendHandle, SharedState};
use champy_core::auto_switch::PhysicalTransport;
use champy_core::link_utils::{extract_country_code, now_epoch_seconds};
use champy_core::model::{
    format_rate_bps, ping_tier, Accent, AppSettings, PingTier, ProcessSplitMode, Profile,
    RoutingMode, ServersSort, SpoofMode, Subscription, ThemeMode, TunnelMode, TunnelState,
    UiLanguage, WfpLeakPreset, PING_FAILED, PING_MEASURING, STANDALONE_SUBSCRIPTION_ID,
};
use champy_core::storage::filter_and_sort_profiles;
use champy_core::sub_headers::format_subscription_info;
use champy_win::elevation::ServiceInstallState;
use egui::{
    Align, Color32, CornerRadius, Layout, RichText, Sense, Stroke, Vec2, ViewportBuilder,
    ViewportCommand, ViewportId,
};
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
    pub show_main_window: bool,
    pub quitting: bool,
    pub tray_rx: std::sync::mpsc::Receiver<TrayAction>,
    _tray_keepalive: Option<tray_icon::TrayIcon>,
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
            show_main_window: !start_minimized,
            quitting: false,
            tray_rx,
            _tray_keepalive: tray_keepalive,
        }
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
                let (dot_r, _) = ui.allocate_exact_size(Vec2::splat(28.0), Sense::hover());
                let dot_color = match st.tunnel_state {
                    TunnelState::Up => p.green,
                    TunnelState::Connecting | TunnelState::Disconnecting => p.amber,
                    TunnelState::Down => p.primary,
                };
                ui.painter().rect_filled(dot_r, CornerRadius::same(10), dot_color.linear_multiply(0.22));
                ui.painter().circle_filled(dot_r.center(), 6.0, dot_color);
                ui.vertical(|ui| {
                    ui.label(RichText::new("champy_pc").size(16.0).strong().color(p.on_surface));
                    ui.label(RichText::new("Xray-core · Rust").size(10.5).color(p.on_surface_variant));
                });
            });
            ui.add_space(16.0);

            let items = [
                (Tab::Home, if ru { "Главная" } else { "Home" }),
                (Tab::Servers, if ru { "Серверы" } else { "Servers" }),
                (Tab::Routing, if ru { "Маршруты" } else { "Routing" }),
                (Tab::NetworkSettings, if ru { "Сеть и вид" } else { "Network & UI" }),
                (Tab::Logs, if ru { "Логи" } else { "Logs" }),
            ];
            for (t, label) in items {
                let selected = self.tab == t;
                let bg = if selected { p.secondary_container } else { Color32::TRANSPARENT };
                let fg = if selected { p.on_secondary_container } else { p.on_surface_variant };
                let btn = egui::Button::new(RichText::new(label).size(13.5).strong().color(fg))
                    .fill(bg)
                    .stroke(Stroke::NONE)
                    .corner_radius(CornerRadius::same(16))
                    .min_size(Vec2::new(ui.available_width(), 38.0));
                if ui.add(btn).clicked() {
                    self.tab = t;
                }
            }

            ui.with_layout(Layout::bottom_up(Align::LEFT), |ui| {
                ui.add_space(4.0);
                let widget_on = st.settings.connection.mini_widget_enabled;
                let wlabel = if ru {
                    if widget_on { "Виджет: вкл" } else { "Мини-виджет" }
                } else if widget_on {
                    "Widget: on"
                } else {
                    "Mini-widget"
                };
                if ui
                    .add(
                        egui::Button::new(
                            RichText::new(wlabel)
                                .size(12.5)
                                .color(if widget_on { p.on_primary_container } else { p.on_surface_variant }),
                        )
                        .fill(if widget_on { p.primary_container } else { p.surface_high })
                        .corner_radius(CornerRadius::same(14))
                        .min_size(Vec2::new(ui.available_width(), 32.0)),
                    )
                    .clicked()
                {
                    let mut s = st.settings.clone();
                    s.connection.mini_widget_enabled = !s.connection.mini_widget_enabled;
                    self.backend.send(BackendCmd::SaveSettings(s));
                }
                ui.add_space(4.0);
                let svc_text = match st.service_state {
                    ServiceInstallState::Running => if ru { "TUN-служба активна" } else { "TUN service running" },
                    ServiceInstallState::Stopped => if ru { "TUN-служба остановлена" } else { "TUN service stopped" },
                    ServiceInstallState::NotInstalled => if ru { "Портативный режим (UAC)" } else { "Portable mode (UAC)" },
                };
                ui.label(RichText::new(svc_text).size(10.5).color(p.on_surface_variant));
            });
        });
    }

    fn render_home(&mut self, ui: &mut egui::Ui, ctx: &egui::Context, p: &M3Palette, st: &SharedState) {
        let ru = st.settings.ui.language == UiLanguage::Ru;
        let up = st.tunnel_state == TunnelState::Up;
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

        // Expressive animation factor for connect orb
        let anim_speed = if st.settings.ui.slow_animations { 0.45 } else { 0.18 };
        let conn_t = ctx.animate_bool_with_time(
            egui::Id::unique("connect_orb_anim"),
            up,
            anim_speed,
        );

        ui.horizontal(|ui| {
            // Hero connect Bento card
            p.bento_frame(p.surface_low).show(ui, |ui| {
                ui.set_width((ui.available_width() * 0.56).max(300.0));
                ui.vertical_centered(|ui| {
                    ui.add_space(6.0);
                    let status_text = match st.tunnel_state {
                        TunnelState::Up => if ru { "Подключено" } else { "Connected" },
                        TunnelState::Connecting => if ru { "Подключение…" } else { "Connecting…" },
                        TunnelState::Disconnecting => if ru { "Отключение…" } else { "Disconnecting…" },
                        TunnelState::Down => if ru { "Отключено" } else { "Disconnected" },
                    };
                    let status_color = match st.tunnel_state {
                        TunnelState::Up => p.green,
                        TunnelState::Connecting | TunnelState::Disconnecting => p.amber,
                        TunnelState::Down => p.on_surface_variant,
                    };
                    ui.horizontal(|ui| {
                        let (r, _) = ui.allocate_exact_size(Vec2::splat(10.0), Sense::hover());
                        ui.painter().circle_filled(r.center(), 4.5, status_color);
                        ui.label(RichText::new(status_text).size(13.5).strong().color(status_color));
                    });
                    ui.add_space(12.0);

                    // Large expressive morphing squircle -> circle connect button
                    let btn_size = 136.0;
                    let (rect, resp) = ui.allocate_exact_size(Vec2::splat(btn_size), Sense::click());
                    let scale = if resp.is_pointer_button_down_on() {
                        0.95
                    } else if resp.hovered() {
                        1.03
                    } else {
                        1.0
                    };
                    let draw_rect = egui::Rect::from_center_size(rect.center(), Vec2::splat(btn_size * scale));
                    let radius = (34.0 + conn_t * 34.0) as u8;
                    let fill = if busy {
                        p.amber.linear_multiply(0.85)
                    } else {
                        theme::lerp_color(p.surface_highest, p.primary, conn_t)
                    };
                    let glyph = theme::lerp_color(p.primary, p.on_primary, conn_t);
                    ui.painter().rect_filled(draw_rect, CornerRadius::same(radius), fill);
                    if up {
                        ui.painter().rect_stroke(
                            draw_rect.expand(5.0),
                            CornerRadius::same(radius.saturating_add(4)),
                            Stroke::new(2.0, p.primary.linear_multiply(0.32)),
                            egui::StrokeKind::Outside,
                        );
                    }
                    // Power glyph drawn crisply via Painter
                    let c = draw_rect.center();
                    let pr = 22.0;
                    ui.painter().circle_stroke(c, pr, Stroke::new(4.2, glyph));
                    ui.painter().rect_filled(
                        egui::Rect::from_center_size(c - egui::vec2(0.0, pr * 0.85), Vec2::new(14.0, 14.0)),
                        0.0,
                        fill,
                    );
                    ui.painter().line_segment(
                        [c - egui::vec2(0.0, pr + 4.0), c - egui::vec2(0.0, 2.0)],
                        Stroke::new(4.2, glyph),
                    );
                    if resp.clicked() && !busy {
                        self.backend.send(BackendCmd::ToggleConnect);
                    }

                    ui.add_space(16.0);
                    // Mode toggle pill: System Proxy vs Native TUN
                    egui::Frame::new()
                        .fill(p.surface_high)
                        .corner_radius(CornerRadius::same(18))
                        .inner_margin(egui::Margin::same(4))
                        .show(ui, |ui| {
                            ui.horizontal(|ui| {
                                for (mode, lbl) in [
                                    (TunnelMode::SystemProxy, "System Proxy"),
                                    (TunnelMode::Tun, "Native TUN"),
                                ] {
                                    let active = st.settings.connection.tunnel_mode == mode;
                                    let btn = egui::Button::new(
                                        RichText::new(lbl)
                                            .size(12.5)
                                            .strong()
                                            .color(if active { p.on_primary } else { p.on_surface_variant }),
                                    )
                                    .fill(if active { p.primary } else { Color32::TRANSPARENT })
                                    .stroke(Stroke::NONE)
                                    .corner_radius(CornerRadius::same(14));
                                    if ui.add(btn).clicked() {
                                        let mut s = st.settings.clone();
                                        s.connection.tunnel_mode = mode;
                                        self.backend.send(BackendCmd::SaveSettings(s));
                                    }
                                }
                            });
                        });
                    ui.add_space(6.0);
                    if !st.xray_present || (st.settings.connection.tunnel_mode == TunnelMode::Tun && !st.wintun_present) {
                        ui.label(
                            RichText::new(if ru {
                                "Нет xray.exe / wintun.dll — запустите scripts/fetch-assets.ps1"
                            } else {
                                "Missing xray.exe / wintun.dll — run scripts/fetch-assets.ps1"
                            })
                            .size(11.0)
                            .color(p.amber),
                        );
                    }
                });
            });

            // Right column Bento cards: Speed ↓/↑ + Active server + Quota
            ui.vertical(|ui| {
                p.bento_frame(p.surface_low).show(ui, |ui| {
                    ui.set_width(ui.available_width());
                    if let Some(prof) = selected_profile {
                        let cc = extract_country_code(&prof.remarks);
                        ui.horizontal(|ui| {
                            flags::draw_flag_badge(ui, cc.as_deref(), Vec2::new(34.0, 24.0), p.surface_highest, p.on_surface);
                            ui.vertical(|ui| {
                                ui.label(RichText::new(&prof.remarks).size(14.5).strong().color(p.on_surface));
                                let meta = if st.settings.ui.mask_addresses {
                                    prof.profile_type.label().to_string()
                                } else {
                                    format!("{} · {}:{}", prof.profile_type.label(), prof.server, prof.server_port)
                                };
                                ui.label(RichText::new(meta).size(11.5).color(p.on_surface_variant));
                            });
                        });
                    } else {
                        ui.label(
                            RichText::new(if ru { "Сервер не выбран" } else { "No server selected" })
                                .size(14.0)
                                .color(p.on_surface_variant),
                        );
                        if ui.button(if ru { "Открыть серверы" } else { "Pick server" }).clicked() {
                            self.tab = Tab::Servers;
                        }
                    }
                    ui.add_space(6.0);
                    ui.horizontal(|ui| {
                        let (ping_txt, ping_col) = format_ping_badge(st.telemetry.ping_ms, p);
                        ui.label(RichText::new(format!("Ping: {ping_txt}")).size(12.5).strong().color(ping_col));
                        ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                            if ui
                                .add_enabled(
                                    up,
                                    egui::Button::new(RichText::new(if ru { "Обновить пинг" } else { "Ping" }).size(11.5)),
                                )
                                .clicked()
                            {
                                self.backend.send(BackendCmd::PingActive);
                            }
                        });
                    });
                });

                ui.add_space(8.0);
                // Speed cards ↓ / ↑
                ui.horizontal(|ui| {
                    let half = (ui.available_width() - 8.0) / 2.0;
                    p.bento_frame(p.surface_low).show(ui, |ui| {
                        ui.set_width((half - 32.0).max(80.0));
                        ui.label(RichText::new("↓ Download").size(11.0).color(p.green));
                        let txt = if up { format_rate_bps(st.telemetry.down_bps) } else { "—".to_string() };
                        ui.label(RichText::new(txt).size(16.0).strong().color(p.on_surface));
                    });
                    p.bento_frame(p.surface_low).show(ui, |ui| {
                        ui.set_width((half - 32.0).max(80.0));
                        ui.label(RichText::new("↑ Upload").size(11.0).color(p.primary));
                        let txt = if up { format_rate_bps(st.telemetry.up_bps) } else { "—".to_string() };
                        ui.label(RichText::new(txt).size(16.0).strong().color(p.on_surface));
                    });
                });

                ui.add_space(8.0);
                // Subscription Bento card (honest unlimited display: hide progress bar when total <= 0!)
                p.bento_frame(p.surface_low).show(ui, |ui| {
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
                            ui.label(RichText::new(&sub.name).size(13.5).strong());
                            ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                                if let Some(days) = &info.days_label {
                                    ui.label(
                                        RichText::new(days)
                                            .size(12.5)
                                            .strong()
                                            .color(if info.is_expired { p.red } else { p.primary }),
                                    );
                                }
                            });
                        });
                        if let Some(traffic) = &info.traffic_label {
                            ui.label(RichText::new(traffic).size(12.0).color(p.on_surface_variant));
                        }
                        if let Some(progress) = info.progress {
                            let bar_col = if info.is_expired || progress < 0.25 {
                                p.red
                            } else if progress < 0.45 {
                                p.amber
                            } else {
                                p.primary
                            };
                            ui.add_space(4.0);
                            draw_progress_bar(ui, progress, bar_col, p.surface_highest);
                        }
                    } else {
                        ui.label(
                            RichText::new(if ru { "Нет активной подписки" } else { "No active subscription" })
                                .size(12.5)
                                .color(p.on_surface_variant),
                        );
                    }
                });
            });
        });
    }

    fn render_servers(&mut self, ui: &mut egui::Ui, p: &M3Palette, st: &SharedState) {
        let ru = st.settings.ui.language == UiLanguage::Ru;
        let unmerged = st.settings.connection.unmerge_configs;
        let selected_sub = st.settings.connection.selected_subscription_id.clone();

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

        // Header toolbar Bento card
        p.bento_frame(p.surface_low).show(ui, |ui| {
            ui.horizontal_wrapped(|ui| {
                // Unmerge toggle (#DIR)
                let unmerge_btn = egui::Button::new(
                    RichText::new(if ru {
                        if unmerged { "Плоский список (#DIR): ВКЛ" } else { "Разъединить (#DIR)" }
                    } else if unmerged {
                        "Flat list (#DIR): ON"
                    } else {
                        "Unmerge (#DIR)"
                    })
                    .size(12.5)
                    .strong()
                    .color(if unmerged { p.on_secondary_container } else { p.on_surface }),
                )
                .fill(if unmerged { p.secondary_container } else { p.surface_high })
                .corner_radius(CornerRadius::same(14));
                if ui.add(unmerge_btn).clicked() {
                    let mut s = st.settings.clone();
                    s.connection.unmerge_configs = !s.connection.unmerge_configs;
                    self.backend.send(BackendCmd::SaveSettings(s));
                }

                if !unmerged {
                    let cur_name = sub_names
                        .get(&selected_sub)
                        .cloned()
                        .unwrap_or_else(|| "—".to_string());
                    egui::ComboBox::from_id_salt("sub_picker")
                        .selected_text(cur_name)
                        .show_ui(ui, |ui| {
                            let mut pick = selected_sub.clone();
                            ui.selectable_value(&mut pick, STANDALONE_SUBSCRIPTION_ID.to_string(), if ru { "Вручную" } else { "Manual" });
                            for sub in &st.subscriptions {
                                ui.selectable_value(&mut pick, sub.id.clone(), &sub.name);
                            }
                            if pick != selected_sub {
                                let mut s = st.settings.clone();
                                s.connection.selected_subscription_id = pick;
                                self.backend.send(BackendCmd::SaveSettings(s));
                            }
                        });
                    if selected_sub != STANDALONE_SUBSCRIPTION_ID {
                        if ui.button(if ru { "Обновить" } else { "Refresh" }).clicked() {
                            self.backend.send(BackendCmd::RefreshSubscription(selected_sub.clone()));
                        }
                        if ui.button(if ru { "Удалить" } else { "Delete" }).clicked() {
                            self.backend.send(BackendCmd::DeleteSubscription(selected_sub.clone()));
                        }
                    }
                }

                if ui.button(if ru { "+ Импорт" } else { "+ Import" }).clicked() {
                    self.show_import_modal = true;
                }

                let sort_cur = st.settings.connection.servers_sort;
                egui::ComboBox::from_id_salt("sort_picker")
                    .selected_text(match sort_cur {
                        ServersSort::Order => if ru { "Порядок" } else { "Order" },
                        ServersSort::Name => if ru { "Имя" } else { "Name" },
                        ServersSort::Ping => "Ping",
                        ServersSort::LastUsed => if ru { "Недавние" } else { "Recent" },
                    })
                    .show_ui(ui, |ui| {
                        let mut next = sort_cur;
                        ui.selectable_value(&mut next, ServersSort::Order, if ru { "Порядок" } else { "Order" });
                        ui.selectable_value(&mut next, ServersSort::Name, if ru { "Имя" } else { "Name" });
                        ui.selectable_value(&mut next, ServersSort::Ping, "Ping");
                        ui.selectable_value(&mut next, ServersSort::LastUsed, if ru { "Недавние" } else { "Recent" });
                        if next != sort_cur {
                            let mut s = st.settings.clone();
                            s.connection.servers_sort = next;
                            self.backend.send(BackendCmd::SaveSettings(s));
                        }
                    });
            });

            ui.add_space(6.0);
            ui.horizontal(|ui| {
                ui.add(
                    egui::TextEdit::singleline(&mut self.search_query)
                        .hint_text(if ru { "Поиск по имени, протоколу или источнику…" } else { "Search name, protocol, or source…" })
                        .desired_width(260.0),
                );
                ui.checkbox(&mut self.alive_only, if ru { "Только живые" } else { "Alive only" });
                for proto in ["", "vless", "vmess", "trojan", "ss", "hy2", "wireguard"] {
                    let lbl = if proto.is_empty() { if ru { "Все" } else { "All" } } else { proto };
                    if ui.selectable_label(self.protocol_filter == proto, lbl).clicked() {
                        self.protocol_filter = proto.to_string();
                    }
                }
            });
        });

        let scope_rows: Vec<Profile> = if unmerged {
            st.profiles.clone()
        } else {
            st.profiles
                .iter()
                .filter(|pr| {
                    let sid = pr.subscription_id.as_deref().unwrap_or(STANDALONE_SUBSCRIPTION_ID);
                    sid == selected_sub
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

        ui.add_space(6.0);
        ui.horizontal(|ui| {
            ui.label(RichText::new(format!("{}: {}", if ru { "Показано" } else { "Shown" }, visible.len())).size(12.0).color(p.on_surface_variant));
            let visible_ids: Vec<String> = visible.iter().map(|pr| pr.id.clone()).collect();
            let ping_lbl = if st.is_pinging {
                if ru { "Пинг (Semaphore 6)…" } else { "Pinging (Semaphore 6)…" }
            } else if ru {
                "Пропинговать все"
            } else {
                "Ping all"
            };
            if ui.add_enabled(!st.is_pinging && !visible_ids.is_empty(), egui::Button::new(ping_lbl)).clicked() {
                self.backend.send(BackendCmd::PingAllVisible(visible_ids));
            }
        });

        ui.add_space(4.0);
        let row_height = if st.settings.ui.compact_server_list { 44.0 } else { 62.0 };
        let selected_id = st.settings.connection.selected_profile_id.clone();

        // Virtualized row rendering for smooth 500+ `#DIR` flat lists
        egui::ScrollArea::vertical().auto_shrink([false, false]).show_rows(
            ui,
            row_height,
            visible.len(),
            |ui, range| {
                for idx in range {
                    let prof = &visible[idx];
                    let is_sel = selected_id.as_deref() == Some(prof.id.as_str());
                    let bg = if is_sel { p.primary_container } else { p.surface_low };
                    let fg = if is_sel { p.on_primary_container } else { p.on_surface };
                    let sub_fg = if is_sel { p.on_primary_container.linear_multiply(0.8) } else { p.on_surface_variant };
                    let cc = extract_country_code(&prof.remarks);

                    let frame = egui::Frame::new()
                        .fill(bg)
                        .corner_radius(CornerRadius::same(16))
                        .stroke(if is_sel { Stroke::new(1.2, p.primary) } else { Stroke::new(1.0, p.outline) })
                        .inner_margin(egui::Margin::symmetric(12, 8));
                    let resp = frame.show(ui, |ui| {
                        ui.set_min_height(row_height - 20.0);
                        ui.horizontal(|ui| {
                            flags::draw_flag_badge(ui, cc.as_deref(), Vec2::new(30.0, 21.0), p.surface_highest, p.on_surface);
                            ui.vertical(|ui| {
                                ui.horizontal(|ui| {
                                    ui.label(RichText::new(&prof.remarks).size(13.5).strong().color(fg));
                                    if unmerged {
                                        let badge = sub_names
                                            .get(prof.subscription_id.as_deref().unwrap_or(STANDALONE_SUBSCRIPTION_ID))
                                            .cloned()
                                            .unwrap_or_default();
                                        egui::Frame::new()
                                            .fill(if is_sel { p.primary.linear_multiply(0.22) } else { p.secondary_container })
                                            .corner_radius(CornerRadius::same(6))
                                            .inner_margin(egui::Margin::symmetric(6, 1))
                                            .show(ui, |ui| {
                                                ui.label(RichText::new(badge).size(10.0).color(if is_sel { p.on_primary_container } else { p.on_secondary_container }));
                                            });
                                    }
                                });
                                if !st.settings.ui.compact_server_list {
                                    let subtitle = if mask {
                                        prof.profile_type.label().to_string()
                                    } else {
                                        format!("{} · {}:{}", prof.profile_type.label(), prof.server, prof.server_port)
                                    };
                                    ui.label(RichText::new(subtitle).size(11.0).color(sub_fg));
                                }
                            });
                            ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                                if ui.small_button("×").on_hover_text(if ru { "Удалить" } else { "Delete" }).clicked() {
                                    self.backend.send(BackendCmd::DeleteProfile(prof.id.clone()));
                                }
                                let pin_lbl = if prof.pinned { "★" } else { "☆" };
                                if ui.small_button(pin_lbl).clicked() {
                                    self.backend.send(BackendCmd::TogglePinProfile(prof.id.clone(), !prof.pinned));
                                }
                                if ui.small_button("⚡").on_hover_text("Ping").clicked() {
                                    self.backend.send(BackendCmd::PingSingle(prof.id.clone()));
                                }
                                let p_val = if st.pinging_ids.contains(&prof.id) {
                                    Some(PING_MEASURING)
                                } else {
                                    prof.test_delay_ms
                                };
                                let (ptxt, pcol) = format_ping_badge(p_val, p);
                                ui.label(RichText::new(ptxt).size(12.0).strong().color(pcol));
                            });
                        });
                    });
                    if resp.response.interact(Sense::click()).clicked() {
                        self.backend.send(BackendCmd::SelectProfile(prof.id.clone()));
                    }
                    ui.add_space(4.0);
                }
            },
        );
    }

    fn render_routing(&mut self, ui: &mut egui::Ui, p: &M3Palette, st: &SharedState) {
        let ru = st.settings.ui.language == UiLanguage::Ru;
        let mut s = st.settings.clone();
        let mut changed = false;

        egui::ScrollArea::vertical().show(ui, |ui| {
            p.bento_frame(p.surface_low).show(ui, |ui| {
                ui.set_width(ui.available_width());
                ui.label(RichText::new(if ru { "Режим маршрутизации" } else { "Routing mode" }).size(15.0).strong());
                ui.add_space(6.0);
                ui.horizontal_wrapped(|ui| {
                    for mode in RoutingMode::ALL {
                        let lbl = if ru { mode.label_ru() } else { mode.label_en() };
                        if ui.selectable_label(s.connection.routing_mode == *mode, lbl).clicked() {
                            s.connection.routing_mode = *mode;
                            changed = true;
                        }
                    }
                });
                ui.add_space(6.0);
                changed |= ui.checkbox(&mut s.connection.bypass_lan, if ru { "Обходить LAN (geoip:private / <local>)" } else { "Bypass LAN" }).changed();
                changed |= ui.checkbox(&mut s.connection.block_udp_443, if ru { "Блокировать UDP 443 (QUIC → TCP sniffing)" } else { "Block UDP 443 (QUIC)" }).changed();
            });

            ui.add_space(8.0);
            p.bento_frame(p.surface_low).show(ui, |ui| {
                ui.set_width(ui.available_width());
                ui.label(RichText::new(if ru { "Native TUN & защита от утечек DNS (WFP)" } else { "Native TUN & DNS leak protection (WFP)" }).size(15.0).strong());
                ui.add_space(4.0);
                changed |= ui.checkbox(&mut s.connection.tun_ipv6, if ru { "Маршрутизировать IPv6 (::/0)" } else { "Route IPv6 (::/0)" }).changed();
                if st.ipv6_disabled_in_registry {
                    ui.label(
                        RichText::new(if ru {
                            "Обнаружен DisabledComponents & 0x10 в реестре — маршрут ::/0 автоматически пропускается."
                        } else {
                            "Registry DisabledComponents & 0x10 detected — ::/0 route automatically skipped."
                        })
                        .size(11.0)
                        .color(p.amber),
                    );
                }
                ui.horizontal(|ui| {
                    ui.label("WFP:");
                    for (preset, lbl) in [
                        (WfpLeakPreset::Off, "Off"),
                        (WfpLeakPreset::DnsAndMisconfig, "dns + misconfigtun"),
                        (WfpLeakPreset::AllExceptLan, "allexceptlan + misconfigtun"),
                    ] {
                        if ui.selectable_label(s.connection.wfp_leak_preset == preset, lbl).clicked() {
                            s.connection.wfp_leak_preset = preset;
                            changed = true;
                        }
                    }
                });
            });

            ui.add_space(8.0);
            p.bento_frame(p.surface_low).show(ui, |ui| {
                ui.set_width(ui.available_width());
                ui.label(RichText::new(if ru { "Split-tunneling по процессам Windows" } else { "Per-process split tunneling (Windows)" }).size(15.0).strong());
                ui.horizontal(|ui| {
                    for (m, lbl) in [
                        (ProcessSplitMode::Off, if ru { "Выкл" } else { "Off" }),
                        (ProcessSplitMode::BypassListed, if ru { "Обходить список" } else { "Bypass listed" }),
                        (ProcessSplitMode::ProxyOnlyListed, if ru { "Только список" } else { "Only listed" }),
                    ] {
                        if ui.selectable_label(s.connection.process_split_mode == m, lbl).clicked() {
                            s.connection.process_split_mode = m;
                            changed = true;
                        }
                    }
                });
                ui.horizontal(|ui| {
                    ui.add(egui::TextEdit::singleline(&mut self.new_proc_entry).hint_text("chrome.exe / C:/Path/App.exe / folder/"));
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

            ui.add_space(8.0);
            p.bento_frame(p.surface_low).show(ui, |ui| {
                ui.set_width(ui.available_width());
                changed |= ui.checkbox(&mut s.connection.custom_routing.enabled, if ru { "Пользовательские правила (эксклюзивно)" } else { "Custom routing (exclusive)" }).changed();
                if s.connection.custom_routing.enabled {
                    render_rule_list(ui, "BLOCKED", &mut s.connection.custom_routing.blocked, &mut self.new_custom_block, &mut changed);
                    render_rule_list(ui, "DIRECT", &mut s.connection.custom_routing.direct, &mut self.new_custom_direct, &mut changed);
                    render_rule_list(ui, "PROXY", &mut s.connection.custom_routing.proxy, &mut self.new_custom_proxy, &mut changed);
                }
            });
        });

        if changed {
            self.backend.send(BackendCmd::SaveSettings(s));
        }
    }

    fn render_network_settings(&mut self, ui: &mut egui::Ui, p: &M3Palette, st: &SharedState) {
        let ru = st.settings.ui.language == UiLanguage::Ru;
        let mut s = st.settings.clone();
        let mut changed = false;

        egui::ScrollArea::vertical().show(ui, |ui| {
            // Auto-switch (#expiemember)
            p.bento_frame(p.surface_low).show(ui, |ui| {
                ui.set_width(ui.available_width());
                ui.label(RichText::new(if ru { "Автопереключение Wi-Fi ↔ Ethernet / SSID (#expiemember)" } else { "Wi-Fi ↔ Ethernet / SSID auto-switch (#expiemember)" }).size(15.0).strong());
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
                    .color(p.on_surface_variant),
                );
                if let Some(pend) = &st.pending_auto_switch {
                    ui.label(RichText::new(format!("Debounce 3s → {:?}", pend.transport)).size(11.0).color(p.amber));
                }
                changed |= ui.checkbox(&mut s.connection.network_auto_switch_enabled, if ru { "Включить автопереключение (debounce 3 с)" } else { "Enable auto-switch (3s debounce)" }).changed();
                changed |= ui.checkbox(&mut s.connection.preferred_transport_is_ethernet, if ru { "Приоритет Ethernet над Wi-Fi" } else { "Prefer Ethernet over Wi-Fi" }).changed();

                let selectable: Vec<&Profile> = st.profiles.iter().filter(|pr| pr.is_selectable()).collect();
                ui.horizontal(|ui| {
                    ui.label("Wi-Fi:");
                    profile_dropdown(ui, "wifi_prof", &mut s.connection.wifi_profile_id, &selectable, ru, &mut changed);
                });
                ui.horizontal(|ui| {
                    ui.label("Ethernet:");
                    profile_dropdown(ui, "eth_prof", &mut s.connection.ethernet_profile_id, &selectable, ru, &mut changed);
                });
                ui.horizontal(|ui| {
                    ui.add(egui::TextEdit::singleline(&mut self.new_ssid_name).hint_text("SSID"));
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

            ui.add_space(8.0);
            // Theme & accents
            p.bento_frame(p.surface_low).show(ui, |ui| {
                ui.set_width(ui.available_width());
                ui.label(RichText::new(if ru { "Внешний вид (Material 3 Expressive)" } else { "Appearance (Material 3 Expressive)" }).size(15.0).strong());
                ui.horizontal(|ui| {
                    for (m, lbl) in [
                        (ThemeMode::System, "System"),
                        (ThemeMode::Light, "Light"),
                        (ThemeMode::Dark, "Dark"),
                        (ThemeMode::Amoled, "AMOLED"),
                    ] {
                        if ui.selectable_label(s.ui.theme_mode == m, lbl).clicked() {
                            s.ui.theme_mode = m;
                            changed = true;
                        }
                    }
                });
                ui.horizontal_wrapped(|ui| {
                    for acc in Accent::PRESETS {
                        if ui.selectable_label(s.ui.accent == *acc, format!("{acc:?}")).clicked() {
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
                ui.horizontal(|ui| {
                    ui.label(if ru { "Язык:" } else { "Language:" });
                    if ui.selectable_label(s.ui.language == UiLanguage::Ru, "Русский").clicked() {
                        s.ui.language = UiLanguage::Ru;
                        changed = true;
                    }
                    if ui.selectable_label(s.ui.language == UiLanguage::En, "English").clicked() {
                        s.ui.language = UiLanguage::En;
                        changed = true;
                    }
                });
                changed |= ui.checkbox(&mut s.ui.compact_server_list, if ru { "Компактный список серверов" } else { "Compact server list" }).changed();
                changed |= ui.checkbox(&mut s.ui.mask_addresses, if ru { "Скрывать адреса серверов" } else { "Mask server addresses" }).changed();
                changed |= ui.checkbox(&mut s.ui.slow_animations, if ru { "Замедленные анимации (0.5×)" } else { "Slow animations (0.5×)" }).changed();
                changed |= ui.checkbox(&mut s.connection.close_to_tray, if ru { "Сворачивать в трей при закрытии" } else { "Minimize to tray on close" }).changed();
                changed |= ui.checkbox(&mut s.connection.autostart_windows, if ru { "Автозапуск с Windows" } else { "Start with Windows" }).changed();
                changed |= ui.checkbox(&mut s.connection.mini_widget_enabled, if ru { "Окно мини-виджета поверх всех окон" } else { "Always-on-top mini-widget" }).changed();
                ui.horizontal(|ui| {
                    ui.label("Spoof UA:");
                    for (m, lbl) in [(SpoofMode::Happ, "Happ"), (SpoofMode::Incy, "INCY"), (SpoofMode::Off, "Off")] {
                        if ui.selectable_label(s.connection.spoof_mode == m, lbl).clicked() {
                            s.connection.spoof_mode = m;
                            changed = true;
                        }
                    }
                });
                ui.horizontal(|ui| {
                    ui.label("Delay URL:");
                    if ui.add(egui::TextEdit::singleline(&mut s.connection.delay_test_url).desired_width(300.0)).changed() {
                        changed = true;
                    }
                });
            });

            ui.add_space(8.0);
            // Service management
            p.bento_frame(p.surface_low).show(ui, |ui| {
                ui.set_width(ui.available_width());
                ui.label(RichText::new("ChampyVpnService (C2 TUN)").size(15.0).strong());
                ui.label(
                    RichText::new(format!("State: {:?} · Assets: {}", st.service_state, st.assets_dir.display()))
                        .size(11.5)
                        .color(p.on_surface_variant),
                );
                changed |= ui.checkbox(&mut s.connection.prefer_service_for_tun, if ru { "Использовать службу (без повторных UAC)" } else { "Prefer service (no repeated UAC)" }).changed();
                ui.horizontal(|ui| {
                    if ui.button(if ru { "Установить / обновить службу (UAC)" } else { "Install / update service (UAC)" }).clicked() {
                        self.backend.send(BackendCmd::InstallService);
                    }
                    if ui.button(if ru { "Удалить службу" } else { "Uninstall service" }).clicked() {
                        self.backend.send(BackendCmd::UninstallService);
                    }
                });
            });
        });

        if changed {
            self.backend.send(BackendCmd::SaveSettings(s));
        }
    }

    fn render_logs(&mut self, ui: &mut egui::Ui, p: &M3Palette, st: &SharedState) {
        let ru = st.settings.ui.language == UiLanguage::Ru;
        ui.horizontal(|ui| {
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
        ui.add_space(6.0);
        p.bento_frame(p.surface_low).show(ui, |ui| {
            ui.set_width(ui.available_width());
            egui::ScrollArea::vertical().max_height(260.0).stick_to_bottom(true).show(ui, |ui| {
                for line in &st.logs {
                    ui.label(RichText::new(line).monospace().size(11.0).color(p.on_surface_variant));
                }
            });
        });
        if !st.last_config_redacted.is_empty() {
            ui.add_space(8.0);
            p.bento_frame(p.surface_low).show(ui, |ui| {
                ui.set_width(ui.available_width());
                ui.label(RichText::new("Xray JSON (redacted)").size(12.5).strong());
                egui::ScrollArea::vertical().max_height(220.0).show(ui, |ui| {
                    ui.label(RichText::new(&st.last_config_redacted).monospace().size(10.5).color(p.on_surface_variant));
                });
            });
        }
    }

    fn render_import_modal(&mut self, ctx: &egui::Context, st: &SharedState) {
        let ru = st.settings.ui.language == UiLanguage::Ru;
        egui::Window::new(if ru { "Импорт подписки или конфигов" } else { "Import subscription or configs" })
            .collapsible(false)
            .resizable(false)
            .anchor(egui::Align2::CENTER_CENTER, Vec2::ZERO)
            .show(ctx, |ui| {
                ui.horizontal(|ui| {
                    ui.selectable_value(&mut self.import_tab_raw, false, if ru { "URL подписки" } else { "Subscription URL" });
                    ui.selectable_value(&mut self.import_tab_raw, true, if ru { "Ссылки / JSON / YAML / WG" } else { "Links / JSON / YAML / WG" });
                });
                ui.add_space(6.0);
                if !self.import_tab_raw {
                    ui.label(if ru { "Название (необязательно):" } else { "Name (optional):" });
                    ui.add(egui::TextEdit::singleline(&mut self.import_name).desired_width(360.0));
                    ui.label("URL:");
                    ui.add(egui::TextEdit::singleline(&mut self.import_url).password(true).desired_width(360.0));
                    ui.horizontal(|ui| {
                        if ui.button(if ru { "Добавить" } else { "Add" }).clicked() && !self.import_url.trim().is_empty() {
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
                    ui.horizontal(|ui| {
                        if ui.button(if ru { "Импортировать" } else { "Import" }).clicked() && !self.import_raw.trim().is_empty() {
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
        let mut builder = ViewportBuilder::default()
            .with_title("champy_pc widget")
            .with_inner_size([310.0, 148.0])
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
                .frame(
                    egui::Frame::new()
                        .fill(p.surface_low.linear_multiply(0.96))
                        .corner_radius(CornerRadius::same(22))
                        .stroke(Stroke::new(1.2, p.outline))
                        .inner_margin(egui::Margin::same(12)),
                )
                .show(wui, |ui| {
                    // Drag widget anywhere on header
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
                        flags::draw_flag_badge(ui, cc.as_deref(), Vec2::new(28.0, 20.0), p.surface_highest, p.on_surface);
                        ui.vertical(|ui| {
                            ui.label(
                                RichText::new(prof.map(|pr| pr.remarks.as_str()).unwrap_or("champy_pc"))
                                    .size(13.0)
                                    .strong()
                                    .color(p.on_surface),
                            );
                            let dot_txt = match st.tunnel_state {
                                TunnelState::Up => "● UP",
                                TunnelState::Connecting => "● …",
                                TunnelState::Disconnecting => "● …",
                                TunnelState::Down => "○ OFF",
                            };
                            let dot_col = if up { p.green } else { p.on_surface_variant };
                            ui.label(RichText::new(dot_txt).size(10.5).color(dot_col));
                        });
                        ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                            if ui.small_button("×").clicked() {
                                let mut s = st.settings.clone();
                                s.connection.mini_widget_enabled = false;
                                self.backend.send(BackendCmd::SaveSettings(s));
                            }
                            let toggle_lbl = if up { "■" } else { "▶" };
                            let tbtn = egui::Button::new(
                                RichText::new(toggle_lbl)
                                    .strong()
                                    .color(if up { p.on_primary } else { p.primary }),
                            )
                            .fill(if up { p.primary } else { p.surface_highest })
                            .corner_radius(CornerRadius::same(12))
                            .min_size(Vec2::splat(30.0));
                            if ui.add(tbtn).clicked() {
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
                            if ui.add_enabled(up, egui::Button::new("↻").small()).clicked() {
                                self.backend.send(BackendCmd::PingActive);
                            }
                            let (ptxt, pcol) = format_ping_badge(st.telemetry.ping_ms, p);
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
                                ui.label(RichText::new(d).size(10.5).color(if info.is_expired { p.red } else { p.on_surface_variant }));
                            }
                            if let Some(t) = &info.traffic_label {
                                ui.label(RichText::new(t).size(10.5).color(p.on_surface_variant));
                            }
                        });
                        // Hide progress bar completely when total <= 0 (unlimited!)
                        if let Some(progress) = info.progress {
                            draw_progress_bar(ui, progress, if info.is_expired { p.red } else { p.primary }, p.surface_highest);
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

        if snap.settings.ui.accent == Accent::Rainbow {
            ctx.request_repaint_after(std::time::Duration::from_millis(66));
        }

        if self.show_main_window {
            egui::Panel::left("nav_rail")
                .resizable(false)
                .exact_size(184.0)
                .frame(
                    egui::Frame::new()
                        .fill(palette.surface_lowest)
                        .inner_margin(egui::Margin::symmetric(12, 12)),
                )
                .show(ui, |ui| {
                    self.render_nav(ui, &palette, snap.settings.ui.language, &snap);
                });

            egui::CentralPanel::default()
                .frame(
                    egui::Frame::new()
                        .fill(palette.background)
                        .inner_margin(egui::Margin::same(16)),
                )
                .show(ui, |ui| {
                    if let Some(err) = snap.error_banner.clone() {
                        egui::Frame::new()
                            .fill(palette.red.linear_multiply(0.18))
                            .corner_radius(CornerRadius::same(12))
                            .inner_margin(egui::Margin::symmetric(12, 8))
                            .show(ui, |ui| {
                                ui.horizontal(|ui| {
                                    ui.label(RichText::new(err).color(palette.red).size(12.0));
                                    ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                                        if ui.small_button("×").clicked() {
                                            if let Ok(mut g) = self.backend.shared.lock() {
                                                g.error_banner = None;
                                            }
                                        }
                                    });
                                });
                            });
                        ui.add_space(6.0);
                    }
                    if let Some(toast) = snap.status_toast.clone() {
                        egui::Frame::new()
                            .fill(palette.green.linear_multiply(0.16))
                            .corner_radius(CornerRadius::same(12))
                            .inner_margin(egui::Margin::symmetric(12, 6))
                            .show(ui, |ui| {
                                ui.horizontal(|ui| {
                                    ui.label(RichText::new(toast).color(palette.green).size(12.0));
                                    ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                                        if ui.small_button("×").clicked() {
                                            if let Ok(mut g) = self.backend.shared.lock() {
                                                g.status_toast = None;
                                            }
                                        }
                                    });
                                });
                            });
                        ui.add_space(6.0);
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
                self.render_import_modal(&ctx, &snap);
            }
        }

        // Secondary frameless/topmost mini-widget viewport is ONLY emitted when enabled
        // (closing it completely destroys the viewport — zero hidden window overhead).
        if widget_on && !self.quitting {
            self.render_mini_widget(&ctx, &palette, &snap);
        }
    }
}

fn format_ping_badge(ping_ms: Option<i64>, p: &M3Palette) -> (String, Color32) {
    let col = match ping_tier(ping_ms) {
        PingTier::Good => p.green,
        PingTier::Medium => p.amber,
        PingTier::Bad => p.red,
        PingTier::None => p.on_surface_variant,
    };
    let text = match ping_ms {
        None => "—".to_string(),
        Some(PING_MEASURING) => "…".to_string(),
        Some(PING_FAILED) => "ERR".to_string(),
        Some(ms) => format!("{ms} ms"),
    };
    (text, col)
}

fn draw_progress_bar(ui: &mut egui::Ui, progress: f32, fg: Color32, bg: Color32) {
    let (rect, _) = ui.allocate_exact_size(Vec2::new(ui.available_width(), 6.0), Sense::hover());
    ui.painter().rect_filled(rect, CornerRadius::same(3), bg);
    let fill_w = (rect.width() * progress.clamp(0.0, 1.0)).max(0.0);
    if fill_w > 0.0 {
        let fill_rect = egui::Rect::from_min_size(rect.min, Vec2::new(fill_w, rect.height()));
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
    ui.horizontal(|ui| {
        ui.add(egui::TextEdit::singleline(draft).hint_text("domain.com / geosite:... / geoip:... / CIDR"));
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
