#![cfg_attr(not(debug_assertions), windows_subsystem = "windows")]

mod backend_ext;
mod controller;
mod ui;

use champy_core::model::{FontChoice, IconStyle, Profile, ProfileType, RoutingMode, SurfaceMaterial, ThemeMode, TunnelMode};
use champy_core::security::classify_import_uri;
use champy_win::accent::{is_windows_dark_mode, read_windows_accent_rgb};
use champy_win::single_instance::SingleInstanceGuard;
use champy_win::window::{apply_system_backdrop, install_snap_subclass, HitTestRegions, NativeBackdrop};
use controller::BackendHandle;
use egui::{FontData, FontDefinitions, FontFamily};
use raw_window_handle::{HasWindowHandle, RawWindowHandle};
use std::collections::HashMap;
use std::sync::{mpsc, Arc, Mutex};
use tray_icon::menu::{CheckMenuItem, Menu, MenuEvent, MenuId, MenuItem, PredefinedMenuItem, Submenu};
use tray_icon::{Icon, TrayIcon, TrayIconBuilder};
use ui::{widgets, ChampyApp, TrayAction};

fn main() -> eframe::Result<()> {
    let startup_uri = std::env::args()
        .skip(1)
        .find(|a| !a.starts_with('-') && classify_import_uri(a).is_some());

    // Enforce single instance BEFORE creating tray or window (native Win32 Named Mutex + WM_COPYDATA URI).
    let Some(single_instance) = SingleInstanceGuard::acquire_or_signal_existing_with_uri(startup_uri.as_deref()) else {
        return Ok(());
    };

    let start_minimized = std::env::args().any(|a| a == "--minimized");

    let (tray_tx, tray_rx) = mpsc::channel::<TrayAction>();
    let ui_ctx_slot: Arc<Mutex<Option<egui::Context>>> = Arc::new(Mutex::new(None));

    // Wake the running instance when a second launch hits the mutex (works even from tray!).
    {
        let tx = tray_tx.clone();
        let ctx_slot = ui_ctx_slot.clone();
        single_instance.spawn_activation_listener(move || {
            let _ = tx.send(TrayAction::ShowMain);
            if let Ok(guard) = ctx_slot.lock() {
                if let Some(ctx) = guard.as_ref() {
                    ctx.send_viewport_cmd(egui::ViewportCommand::Visible(true));
                    ctx.send_viewport_cmd(egui::ViewportCommand::Minimized(false));
                    ctx.send_viewport_cmd(egui::ViewportCommand::Focus);
                    ctx.request_repaint();
                }
            }
        });
    }

    let initial_ui_cfg = {
        let p = controller::resolve_data_dir().join("settings.json");
        std::fs::read_to_string(p)
            .ok()
            .and_then(|s| serde_json::from_str::<champy_core::model::AppSettings>(&s).ok())
            .map(|a| a.ui)
            .unwrap_or_default()
    };
    let initial_transparent = matches!(
        initial_ui_cfg.surface_material,
        SurfaceMaterial::WindowsMica | SurfaceMaterial::WindowsAcrylic
    );
    let win_dark = is_windows_dark_mode();
    let initial_dark = match initial_ui_cfg.theme_mode {
        ThemeMode::System => win_dark,
        ThemeMode::Light => false,
        ThemeMode::Dark | ThemeMode::Amoled => true,
    };
    let initial_accent_rgb = read_windows_accent_rgb().unwrap_or([0xC8, 0xDA, 0x9B]);
    let initial_icon_rgba =
        widgets::build_app_icon_rgba(initial_ui_cfg.icon_style, false, initial_accent_rgb, 32);

    let tray_actions: Arc<Mutex<HashMap<MenuId, TrayAction>>> = Arc::new(Mutex::new(HashMap::new()));
    let tray_icon = build_tray(tray_tx, tray_actions.clone(), ui_ctx_slot.clone(), &initial_icon_rgba);
    let hit_regions = Arc::new(Mutex::new(HitTestRegions::default()));
    let hit_regions_cc = hit_regions.clone();

    let options = eframe::NativeOptions {
        viewport: egui::ViewportBuilder::default()
            .with_title("champy_pc")
            .with_inner_size([1080.0, 700.0])
            .with_min_inner_size([880.0, 600.0])
            .with_decorations(false)
            .with_transparent(initial_transparent)
            .with_icon(Arc::new(egui::IconData {
                rgba: initial_icon_rgba.clone(),
                width: 32,
                height: 32,
            }))
            .with_visible(!start_minimized),
        ..Default::default()
    };

    let res = eframe::run_native(
        "champy_pc",
        options,
        Box::new(move |cc| {
            if let Ok(mut slot) = ui_ctx_slot.lock() {
                *slot = Some(cc.egui_ctx.clone());
            }
            let hwnd_raw = cc
                .window_handle()
                .ok()
                .and_then(|wh| match wh.as_raw() {
                    RawWindowHandle::Win32(w) => Some(w.hwnd.get()),
                    _ => None,
                })
                .unwrap_or(0);
            let snap_installed = if hwnd_raw != 0 {
                install_snap_subclass(hwnd_raw, hit_regions_cc.clone())
            } else {
                false
            };
            let initial_backdrop = match initial_ui_cfg.surface_material {
                SurfaceMaterial::WindowsMica => NativeBackdrop::Mica,
                SurfaceMaterial::WindowsAcrylic => NativeBackdrop::Acrylic,
                _ => NativeBackdrop::None,
            };
            if hwnd_raw != 0 {
                let _ = apply_system_backdrop(hwnd_raw, initial_backdrop, initial_dark);
            }

            let backend = BackendHandle::spawn(cc.egui_ctx.clone());
            let initial_font = backend
                .shared
                .lock()
                .map(|s| s.settings.ui.font_choice)
                .unwrap_or(FontChoice::GoogleSans);
            install_fonts(&cc.egui_ctx, initial_font);
            Ok(Box::new(ChampyApp::new(
                backend,
                tray_rx,
                tray_icon,
                tray_actions,
                startup_uri,
                start_minimized,
                initial_font,
                hwnd_raw,
                hit_regions_cc,
                snap_installed,
                initial_transparent,
            )))
        }),
    );

    drop(single_instance);
    res
}

pub fn install_fonts(ctx: &egui::Context, choice: FontChoice) {
    let mut fonts = FontDefinitions::default();

    // Always embed bundled Google Sans, Inter, and Cyrillic serif Lora offline.
    let google_sans_bytes = include_bytes!("../assets/fonts/GoogleSans.ttf");
    let inter_bytes = include_bytes!("../assets/fonts/InterVariable.ttf");
    let lora_bytes = include_bytes!("../assets/fonts/Lora.ttf");

    fonts.font_data.insert(
        "google_sans".to_owned(),
        FontData::from_static(google_sans_bytes).into(),
    );
    fonts.font_data.insert(
        "inter".to_owned(),
        FontData::from_static(inter_bytes).into(),
    );
    fonts.font_data.insert(
        "lora".to_owned(),
        FontData::from_static(lora_bytes).into(),
    );

    let prop = fonts.families.entry(FontFamily::Proportional).or_default();
    match choice {
        FontChoice::GoogleSans => {
            prop.insert(0, "google_sans".to_owned());
            prop.insert(1, "inter".to_owned());
        }
        FontChoice::Inter => {
            prop.insert(0, "inter".to_owned());
            prop.insert(1, "google_sans".to_owned());
        }
        FontChoice::System => {
            if let Ok(segoe_bytes) = std::fs::read(r"C:\Windows\Fonts\segoeui.ttf") {
                fonts.font_data.insert(
                    "segoe_ui".to_owned(),
                    FontData::from_owned(segoe_bytes).into(),
                );
                prop.insert(0, "segoe_ui".to_owned());
            } else {
                prop.insert(0, "inter".to_owned());
            }
        }
    }

    // Expressive Cyrillic serif display font for Hero greeting (Lora -> Georgia -> Google Sans).
    let mut display_chain = vec!["lora".to_owned()];
    if let Ok(georgia_bytes) = std::fs::read(r"C:\Windows\Fonts\georgia.ttf") {
        fonts.font_data.insert(
            "georgia".to_owned(),
            FontData::from_owned(georgia_bytes).into(),
        );
        display_chain.push("georgia".to_owned());
    }
    display_chain.push("google_sans".to_owned());
    fonts
        .families
        .insert(FontFamily::Name("display".into()), display_chain);

    ctx.set_fonts(fonts);
}

pub fn rebuild_tray_menu(
    tray: &mut TrayIcon,
    action_map: &Arc<Mutex<HashMap<MenuId, TrayAction>>>,
    selected_profile_id: Option<&str>,
    profiles: &[Profile],
    recent_ids: &[String],
    routing_mode: RoutingMode,
    tunnel_mode: TunnelMode,
) {
    let menu = Menu::new();
    let mut map: HashMap<MenuId, TrayAction> = HashMap::new();

    let item_show = MenuItem::new("Показать champy_pc", true, None);
    let item_toggle = MenuItem::new("Подключить / Отключить", true, None);
    map.insert(item_show.id().clone(), TrayAction::ShowMain);
    map.insert(item_toggle.id().clone(), TrayAction::ToggleConnect);

    let sub_mode = Submenu::new("Режим туннеля", true);
    let m_proxy = CheckMenuItem::new("System Proxy", true, tunnel_mode == TunnelMode::SystemProxy, None);
    let m_tun = CheckMenuItem::new("Native TUN", true, tunnel_mode == TunnelMode::Tun, None);
    map.insert(m_proxy.id().clone(), TrayAction::SwitchMode(TunnelMode::SystemProxy));
    map.insert(m_tun.id().clone(), TrayAction::SwitchMode(TunnelMode::Tun));
    let _ = sub_mode.append(&m_proxy);
    let _ = sub_mode.append(&m_tun);

    let sub_route = Submenu::new("Маршрутизация", true);
    for (rm, lbl) in [
        (RoutingMode::BypassRu, "Обход РФ"),
        (RoutingMode::Disabled, "Весь трафик"),
        (RoutingMode::Global, "По подписке"),
    ] {
        let mi = CheckMenuItem::new(lbl, true, routing_mode == rm, None);
        map.insert(mi.id().clone(), TrayAction::SwitchRouting(rm));
        let _ = sub_route.append(&mi);
    }

    let sub_srv = Submenu::new("Сервер", true);
    let mut added_ids: Vec<String> = Vec::new();
    for p in profiles.iter().filter(|p| p.profile_type == ProfileType::Balancer && p.is_selectable()).take(2) {
        let label = champy_core::link_utils::strip_flags_from_remarks(&p.remarks);
        let mi = CheckMenuItem::new(label, true, selected_profile_id == Some(p.id.as_str()), None);
        map.insert(mi.id().clone(), TrayAction::SelectProfile(p.id.clone()));
        let _ = sub_srv.append(&mi);
        added_ids.push(p.id.clone());
    }
    let pinned_items: Vec<&Profile> = profiles
        .iter()
        .filter(|p| p.pinned && p.is_selectable() && !added_ids.contains(&p.id))
        .take(5)
        .collect();
    for p in pinned_items {
        let label = format!("★ {}", champy_core::link_utils::strip_flags_from_remarks(&p.remarks));
        let mi = CheckMenuItem::new(label, true, selected_profile_id == Some(p.id.as_str()), None);
        map.insert(mi.id().clone(), TrayAction::SelectProfile(p.id.clone()));
        let _ = sub_srv.append(&mi);
        added_ids.push(p.id.clone());
    }
    for rid in recent_ids.iter().take(5) {
        if added_ids.contains(rid) {
            continue;
        }
        if let Some(p) = profiles.iter().find(|p| &p.id == rid && p.is_selectable()) {
            let label = champy_core::link_utils::strip_flags_from_remarks(&p.remarks);
            let mi = CheckMenuItem::new(label, true, selected_profile_id == Some(p.id.as_str()), None);
            map.insert(mi.id().clone(), TrayAction::SelectProfile(p.id.clone()));
            let _ = sub_srv.append(&mi);
            added_ids.push(p.id.clone());
        }
    }
    if added_ids.is_empty() {
        let empty = MenuItem::new("Нет серверов", false, None);
        let _ = sub_srv.append(&empty);
    }

    let item_quit = MenuItem::new("Выход", true, None);
    map.insert(item_quit.id().clone(), TrayAction::Quit);

    let _ = menu.append(&item_show);
    let _ = menu.append(&PredefinedMenuItem::separator());
    let _ = menu.append(&item_toggle);
    let _ = menu.append(&sub_srv);
    let _ = menu.append(&sub_route);
    let _ = menu.append(&sub_mode);
    let _ = menu.append(&PredefinedMenuItem::separator());
    let _ = menu.append(&item_quit);

    if let Ok(mut g) = action_map.lock() {
        *g = map;
    }
    tray.set_menu(Some(Box::new(menu)));
}

fn build_tray(
    tx: mpsc::Sender<TrayAction>,
    action_map: Arc<Mutex<HashMap<MenuId, TrayAction>>>,
    ctx_slot: Arc<Mutex<Option<egui::Context>>>,
    icon_rgba: &[u8],
) -> Option<TrayIcon> {
    let menu = Menu::new();
    let item_show = MenuItem::new("Показать champy_pc", true, None);
    let item_toggle = MenuItem::new("Подключить / Отключить", true, None);
    let item_quit = MenuItem::new("Выход", true, None);
    let _ = menu.append(&item_show);
    let _ = menu.append(&PredefinedMenuItem::separator());
    let _ = menu.append(&item_toggle);
    let _ = menu.append(&PredefinedMenuItem::separator());
    let _ = menu.append(&item_quit);
    if let Ok(mut g) = action_map.lock() {
        g.insert(item_show.id().clone(), TrayAction::ShowMain);
        g.insert(item_toggle.id().clone(), TrayAction::ToggleConnect);
        g.insert(item_quit.id().clone(), TrayAction::Quit);
    }

    std::thread::spawn(move || {
        while let Ok(event) = MenuEvent::receiver().recv() {
            let act = action_map.lock().ok().and_then(|m| m.get(&event.id).cloned());
            let Some(act) = act else { continue };
            if tx.send(act).is_err() {
                break;
            }
            if let Ok(guard) = ctx_slot.lock() {
                if let Some(ctx) = guard.as_ref() {
                    ctx.request_repaint();
                }
            }
        }
    });

    let icon = Icon::from_rgba(icon_rgba.to_vec(), 32, 32).expect("tray icon");
    TrayIconBuilder::new()
        .with_menu(Box::new(menu))
        .with_tooltip("champy_pc — Xray-core VPN")
        .with_icon(icon)
        .build()
        .ok()
}

#[allow(dead_code)]
fn _keep_icon_style(_: IconStyle) {}
