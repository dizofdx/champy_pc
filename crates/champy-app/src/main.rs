#![cfg_attr(not(debug_assertions), windows_subsystem = "windows")]

mod controller;
mod ui;

use champy_core::model::{FontChoice, TunnelMode};
use champy_win::single_instance::SingleInstanceGuard;
use controller::BackendHandle;
use egui::{FontData, FontDefinitions, FontFamily};
use std::sync::{mpsc, Arc, Mutex};
use tray_icon::menu::{Menu, MenuEvent, MenuItem, PredefinedMenuItem};
use tray_icon::{Icon, TrayIcon, TrayIconBuilder};
use ui::{ChampyApp, TrayAction};

fn main() -> eframe::Result<()> {
    // Enforce single instance BEFORE creating tray or window (native Win32 Named Mutex).
    let Some(single_instance) = SingleInstanceGuard::acquire_or_signal_existing() else {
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

    let tray_icon = build_tray(tray_tx, ui_ctx_slot.clone());

    let options = eframe::NativeOptions {
        viewport: egui::ViewportBuilder::default()
            .with_title("champy_pc")
            .with_inner_size([1080.0, 700.0])
            .with_min_inner_size([880.0, 600.0])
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
                start_minimized,
                initial_font,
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

fn build_tray(
    tx: mpsc::Sender<TrayAction>,
    ctx_slot: Arc<Mutex<Option<egui::Context>>>,
) -> Option<TrayIcon> {
    let menu = Menu::new();
    let item_show = MenuItem::new("Показать champy_pc", true, None);
    let item_toggle = MenuItem::new("Подключить / Отключить", true, None);
    let item_proxy = MenuItem::new("Режим: System Proxy", true, None);
    let item_tun = MenuItem::new("Режим: Native TUN", true, None);
    let item_widget = MenuItem::new("Мини-виджет", true, None);
    let item_quit = MenuItem::new("Выход", true, None);

    let _ = menu.append(&item_show);
    let _ = menu.append(&PredefinedMenuItem::separator());
    let _ = menu.append(&item_toggle);
    let _ = menu.append(&item_proxy);
    let _ = menu.append(&item_tun);
    let _ = menu.append(&item_widget);
    let _ = menu.append(&PredefinedMenuItem::separator());
    let _ = menu.append(&item_quit);

    let id_show = item_show.id().clone();
    let id_toggle = item_toggle.id().clone();
    let id_proxy = item_proxy.id().clone();
    let id_tun = item_tun.id().clone();
    let id_widget = item_widget.id().clone();
    let id_quit = item_quit.id().clone();

    std::thread::spawn(move || {
        while let Ok(event) = MenuEvent::receiver().recv() {
            let act = if event.id == id_show {
                TrayAction::ShowMain
            } else if event.id == id_toggle {
                TrayAction::ToggleConnect
            } else if event.id == id_proxy {
                TrayAction::SwitchMode(TunnelMode::SystemProxy)
            } else if event.id == id_tun {
                TrayAction::SwitchMode(TunnelMode::Tun)
            } else if event.id == id_widget {
                TrayAction::ToggleWidget
            } else if event.id == id_quit {
                TrayAction::Quit
            } else {
                continue;
            };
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

    let icon = make_chumpy_icon();
    TrayIconBuilder::new()
        .with_menu(Box::new(menu))
        .with_tooltip("champy_pc — Xray-core VPN")
        .with_icon(icon)
        .build()
        .ok()
}

fn make_chumpy_icon() -> Icon {
    let size = 32u32;
    let mut rgba = vec![0u8; (size * size * 4) as usize];
    let c = (size as f32 - 1.0) / 2.0;
    for y in 0..size {
        for x in 0..size {
            let dx = x as f32 - c;
            let dy = y as f32 - c;
            // Rotated rounded-diamond silhouette matching Chumpy's olive logo
            let rx = (dx + dy) * 0.7071;
            let ry = (dx - dy) * 0.7071;
            let dist = (rx.abs().powf(3.2) + ry.abs().powf(3.2)).powf(1.0 / 3.2);
            let idx = ((y * size + x) * 4) as usize;
            if dist <= 12.6 {
                // Olive-sage container (#768259) with warm lime inner globe ring (#C8DA9B)
                rgba[idx] = 0x76;
                rgba[idx + 1] = 0x82;
                rgba[idx + 2] = 0x59;
                rgba[idx + 3] = 255;
                let gdist = ((dx + 3.0).powi(2) + (dy - 4.0).powi(2)).sqrt();
                if (6.8..=8.6).contains(&gdist) || (gdist < 8.0 && ((dy - 4.0).abs() < 0.9 || (dx + 3.0).abs() < 0.9)) {
                    rgba[idx] = 0xD8;
                    rgba[idx + 1] = 0xE6;
                    rgba[idx + 2] = 0xA8;
                }
            }
        }
    }
    Icon::from_rgba(rgba, size, size).expect("tray icon")
}
