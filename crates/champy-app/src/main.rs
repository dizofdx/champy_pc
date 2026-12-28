#![cfg_attr(not(debug_assertions), windows_subsystem = "windows")]

mod controller;
mod ui;

use champy_core::model::TunnelMode;
use controller::BackendHandle;
use egui::{FontData, FontDefinitions, FontFamily};
use std::sync::mpsc;
use tray_icon::menu::{Menu, MenuEvent, MenuItem, PredefinedMenuItem};
use tray_icon::{Icon, TrayIcon, TrayIconBuilder};
use ui::{ChampyApp, TrayAction};

fn main() -> eframe::Result<()> {
    let start_minimized = std::env::args().any(|a| a == "--minimized");

    let (tray_tx, tray_rx) = mpsc::channel::<TrayAction>();
    let tray_icon = build_tray(tray_tx);

    let options = eframe::NativeOptions {
        viewport: egui::ViewportBuilder::default()
            .with_title("champy_pc")
            .with_inner_size([1060.0, 680.0])
            .with_min_inner_size([880.0, 600.0])
            .with_visible(!start_minimized),
        ..Default::default()
    };

    eframe::run_native(
        "champy_pc",
        options,
        Box::new(move |cc| {
            install_fonts(&cc.egui_ctx);
            let backend = BackendHandle::spawn(cc.egui_ctx.clone());
            Ok(Box::new(ChampyApp::new(backend, tray_rx, tray_icon, start_minimized)))
        }),
    )
}

fn install_fonts(ctx: &egui::Context) {
    let mut fonts = FontDefinitions::default();
    let inter_bytes = include_bytes!("../assets/fonts/InterVariable.ttf");
    fonts.font_data.insert(
        "inter".to_owned(),
        FontData::from_static(inter_bytes).into(),
    );
    fonts
        .families
        .entry(FontFamily::Proportional)
        .or_default()
        .insert(0, "inter".to_owned());

    // Expressive serif display font for Hero greeting (Windows built-in Georgia, Inter fallback)
    let mut display_chain = Vec::new();
    if let Ok(georgia_bytes) = std::fs::read(r"C:\Windows\Fonts\georgia.ttf") {
        fonts.font_data.insert(
            "georgia".to_owned(),
            FontData::from_owned(georgia_bytes).into(),
        );
        display_chain.push("georgia".to_owned());
    }
    display_chain.push("inter".to_owned());
    fonts
        .families
        .insert(FontFamily::Name("display".into()), display_chain);

    ctx.set_fonts(fonts);
}

fn build_tray(tx: mpsc::Sender<TrayAction>) -> Option<TrayIcon> {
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
        }
    });

    let icon = make_orb_icon();
    TrayIconBuilder::new()
        .with_menu(Box::new(menu))
        .with_tooltip("champy_pc — Xray-core VPN")
        .with_icon(icon)
        .build()
        .ok()
}

fn make_orb_icon() -> Icon {
    let size = 32u32;
    let mut rgba = vec![0u8; (size * size * 4) as usize];
    let center = (size as f32 - 1.0) / 2.0;
    for y in 0..size {
        for x in 0..size {
            let dx = x as f32 - center;
            let dy = y as f32 - center;
            let dist = (dx * dx + dy * dy).sqrt();
            let idx = ((y * size + x) * 4) as usize;
            if dist <= 14.0 {
                // champy SKY-blue orb
                rgba[idx] = 0x6F;
                rgba[idx + 1] = 0xAC;
                rgba[idx + 2] = 0xED;
                rgba[idx + 3] = 255;
                if (6.5..=9.0).contains(&dist) {
                    rgba[idx] = 255;
                    rgba[idx + 1] = 255;
                    rgba[idx + 2] = 255;
                }
            }
        }
    }
    Icon::from_rgba(rgba, size, size).expect("tray icon")
}
