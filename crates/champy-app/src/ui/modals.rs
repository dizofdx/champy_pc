use crate::controller::{BackendCmd, SharedState};
use crate::ui::theme::M3Palette;
use champy_core::model::{AppSettings, UiLanguage};
use champy_core::security::render_qr_rgba;
use champy_win::process_picker::{extract_exe_icon_rgba, list_running_processes, RunningProcessInfo};
use std::collections::HashMap;
use std::path::Path;

use egui::{Align2, Color32, ColorImage, CornerRadius, Rect, RichText, Sense, Stroke, TextureHandle, TextureOptions, Vec2};

#[derive(Default)]
pub struct ProcessPickerState {
    pub open: bool,
    pub search: String,
    pub entries: Vec<RunningProcessInfo>,
    pub icon_cache: HashMap<String, Option<TextureHandle>>,
}

impl ProcessPickerState {
    pub fn show_modal(&mut self, ctx: &egui::Context, p: &M3Palette, s: &mut AppSettings, changed: &mut bool, ru: bool) {
        if !self.open {
            return;
        }
        let mut close = false;
        egui::Window::new(if ru { "Выбор запущенного процесса" } else { "Pick running process" })
            .collapsible(false)
            .resizable(false)
            .fixed_size(Vec2::new(480.0, 420.0))
            .anchor(Align2::CENTER_CENTER, Vec2::ZERO)
            .frame(p.tonal_card(p.surface, 24, 18))
            .show(ctx, |ui| {
                ui.horizontal(|ui| {
                    ui.add(
                        egui::TextEdit::singleline(&mut self.search)
                            .hint_text(if ru { "Поиск .exe или пути…" } else { "Search .exe or path…" })
                            .desired_width(310.0),
                    );
                    if ui.button(if ru { "Обновить" } else { "Refresh" }).clicked() {
                        self.entries = list_running_processes();
                    }
                    if ui.button("×").clicked() {
                        close = true;
                    }
                });
                ui.add_space(8.0);
                let q = self.search.trim().to_ascii_lowercase();
                egui::ScrollArea::vertical().max_height(330.0).show(ui, |ui| {
                    for proc in &self.entries {
                        if !q.is_empty()
                            && !proc.exe_name.to_ascii_lowercase().contains(&q)
                            && !proc.path.to_ascii_lowercase().contains(&q)
                        {
                            continue;
                        }
                        let already = s.connection.process_list.iter().any(|x| x.eq_ignore_ascii_case(&proc.exe_name));
                        let cache_key = proc.path.clone();
                        let tex_opt = self.icon_cache.entry(cache_key.clone()).or_insert_with(|| {
                            if cache_key.is_empty() {
                                return None;
                            }
                            extract_exe_icon_rgba(Path::new(&cache_key)).map(|(w, h, rgba)| {
                                let img = ColorImage::from_rgba_unmultiplied([w as usize, h as usize], &rgba);
                                ctx.load_texture(format!("proc_ico_{}", proc.exe_name), img, TextureOptions::LINEAR)
                            })
                        });
                        let resp = egui::Frame::new()
                            .fill(if already { p.selected_row } else { p.surface_high })
                            .corner_radius(CornerRadius::same(12))
                            .stroke(Stroke::NONE)
                            .inner_margin(egui::Margin::symmetric(10, 7))
                            .show(ui, |ui| {
                                ui.set_width(ui.available_width());
                                ui.horizontal(|ui| {
                                    if let Some(tex) = tex_opt {
                                        let (ir, _) = ui.allocate_exact_size(Vec2::splat(18.0), Sense::hover());
                                        ui.painter().image(
                                            tex.id(),
                                            ir,
                                            Rect::from_min_max(egui::pos2(0.0, 0.0), egui::pos2(1.0, 1.0)),
                                            Color32::WHITE,
                                        );
                                    }
                                    ui.vertical(|ui| {
                                        ui.label(RichText::new(&proc.exe_name).size(13.0).strong().color(p.on_surface));
                                        if !proc.path.is_empty() {
                                            ui.label(RichText::new(&proc.path).size(10.5).color(p.on_surface_muted));
                                        }
                                    });
                                });
                            })
                            .response
                            .interact(Sense::click());
                        if resp.clicked() && !already {
                            s.connection.process_list.push(proc.exe_name.clone());
                            *changed = true;
                            close = true;
                        }
                        ui.add_space(4.0);
                    }
                });
            });
        if close {
            self.open = false;
        }
    }
}

#[derive(Default)]
pub struct QrModalState {
    pub open: bool,
    pub title: String,
    pub link: String,
    tex: Option<TextureHandle>,
    rendered_for: String,
}

impl QrModalState {
    pub fn show(&mut self, title: String, link: String) {
        self.title = title;
        self.link = link;
        self.open = true;
    }

    pub fn draw(&mut self, ctx: &egui::Context, p: &M3Palette, ru: bool) {
        if !self.open {
            return;
        }
        if self.rendered_for != self.link {
            self.rendered_for = self.link.clone();
            self.tex = render_qr_rgba(&self.link, 5).ok().map(|(side, rgba)| {
                let ci = ColorImage::from_rgba_unmultiplied([side, side], &rgba);
                ctx.load_texture("profile_qr_code", ci, TextureOptions::NEAREST)
            });
        }
        let mut close = false;
        egui::Window::new(if ru { "QR-код профиля" } else { "Profile QR code" })
            .collapsible(false)
            .resizable(false)
            .anchor(Align2::CENTER_CENTER, Vec2::ZERO)
            .frame(p.tonal_card(p.surface, 24, 20))
            .show(ctx, |ui| {
                ui.vertical_centered(|ui| {
                    ui.label(RichText::new(&self.title).size(14.0).strong().color(p.on_surface));
                    ui.add_space(10.0);
                    if let Some(tex) = &self.tex {
                        let (r, _) = ui.allocate_exact_size(Vec2::splat(220.0), Sense::hover());
                        ui.painter().rect_filled(r.expand(6.0), CornerRadius::same(16), Color32::WHITE);
                        ui.painter().image(
                            tex.id(),
                            r,
                            Rect::from_min_max(egui::pos2(0.0, 0.0), egui::pos2(1.0, 1.0)),
                            Color32::WHITE,
                        );
                    } else {
                        ui.label(RichText::new(if ru { "Не удалось построить QR-код" } else { "Failed to encode QR" }).color(p.ping_bad));
                    }
                    ui.add_space(10.0);
                    ui.horizontal(|ui| {
                        if ui
                            .add(
                                egui::Button::new(RichText::new(if ru { "Скопировать ссылку" } else { "Copy link" }).color(p.on_primary))
                                    .fill(p.primary)
                                    .stroke(Stroke::NONE)
                                    .corner_radius(CornerRadius::same(14)),
                            )
                            .clicked()
                        {
                            if let Ok(mut cb) = arboard::Clipboard::new() {
                                let _ = cb.set_text(self.link.clone());
                            }
                        }
                        if ui.button(if ru { "Закрыть" } else { "Close" }).clicked() {
                            close = true;
                        }
                    });
                });
            });
        if close {
            self.open = false;
        }
    }
}

#[derive(Default)]
pub struct BackupModalState {
    pub open: bool,
    pub is_import: bool,
    pub password: String,
    pub error: Option<String>,
}

impl BackupModalState {
    pub fn draw(&mut self, ctx: &egui::Context, p: &M3Palette, backend: &crate::controller::BackendHandle, ru: bool) {
        if !self.open {
            return;
        }
        let mut close = false;
        let title = if self.is_import {
            if ru { "Импорт зашифрованного бэкапа" } else { "Import encrypted backup" }
        } else if ru {
            "Экспорт зашифрованного бэкапа"
        } else {
            "Export encrypted backup"
        };
        egui::Window::new(title)
            .collapsible(false)
            .resizable(false)
            .anchor(Align2::CENTER_CENTER, Vec2::ZERO)
            .frame(p.tonal_card(p.surface, 24, 20))
            .show(ctx, |ui| {
                ui.label(
                    RichText::new(if ru {
                        "Шифрование: scrypt + XChaCha20-Poly1305 (случайные salt/nonce). Пароль минимум 6 символов."
                    } else {
                        "Encrypted with scrypt + XChaCha20-Poly1305 (random salt/nonce). Minimum 6 chars."
                    })
                    .size(11.5)
                    .color(p.on_surface_muted),
                );
                ui.add_space(8.0);
                ui.add(egui::TextEdit::singleline(&mut self.password).password(true).desired_width(300.0).hint_text(if ru { "Пароль бэкапа" } else { "Backup password" }));
                if let Some(err) = &self.error {
                    ui.add_space(4.0);
                    ui.label(RichText::new(err).size(11.5).color(p.ping_bad));
                }
                ui.add_space(10.0);
                ui.horizontal(|ui| {
                    let act_lbl = if self.is_import {
                        if ru { "Выбрать файл и импортировать…" } else { "Pick file & import…" }
                    } else if ru {
                        "Сохранить файл бэкапа…"
                    } else {
                        "Save backup file…"
                    };
                    if ui
                        .add(
                            egui::Button::new(RichText::new(act_lbl).color(p.on_primary))
                                .fill(p.primary)
                                .stroke(Stroke::NONE)
                                .corner_radius(CornerRadius::same(14)),
                        )
                        .clicked()
                    {
                        if self.password.chars().count() < 6 {
                            self.error = Some(if ru { "Минимум 6 символов".to_string() } else { "Minimum 6 characters".to_string() });
                        } else if self.is_import {
                            if let Some(path) = rfd::FileDialog::new().add_filter("Champy Backup", &["chmpbkp"]).pick_file() {
                                backend.send(BackendCmd::ImportBackup { path, password: self.password.clone() });
                                self.password.clear();
                                self.error = None;
                                close = true;
                            }
                        } else if let Some(path) = rfd::FileDialog::new()
                            .add_filter("Champy Backup", &["chmpbkp"])
                            .set_file_name("champy-backup.chmpbkp")
                            .save_file()
                        {
                            backend.send(BackendCmd::ExportBackup { path, password: self.password.clone() });
                            self.password.clear();
                            self.error = None;
                            close = true;
                        }
                    }
                    if ui.button(if ru { "Отмена" } else { "Cancel" }).clicked() {
                        self.password.clear();
                        self.error = None;
                        close = true;
                    }
                });
            });
        if close {
            self.open = false;
        }
    }
}

pub fn draw_update_modal(
    ctx: &egui::Context,
    p: &M3Palette,
    st: &SharedState,
    backend: &crate::controller::BackendHandle,
    show: &mut bool,
) {
    if !*show {
        return;
    }
    let Some(info) = st.available_update.clone() else {
        *show = false;
        return;
    };
    let ru = st.settings.ui.language == UiLanguage::Ru;
    egui::Window::new(format!("{} {}", if ru { "Доступно обновление" } else { "Update available" }, info.tag_name))
        .collapsible(false)
        .resizable(false)
        .anchor(Align2::CENTER_CENTER, Vec2::ZERO)
        .frame(p.tonal_card(p.surface, 24, 20))
        .show(ctx, |ui| {
            ui.set_max_width(440.0);
            egui::ScrollArea::vertical().max_height(240.0).show(ui, |ui| {
                ui.label(RichText::new(&info.changelog).size(12.0).color(p.on_surface_muted));
            });
            ui.add_space(10.0);
            if let Some(status) = &st.update_status {
                ui.label(RichText::new(status).size(11.5).color(p.primary));
                ui.add_space(6.0);
            }
            ui.horizontal(|ui| {
                if !st.update_downloading {
                    if ui
                        .add(
                            egui::Button::new(RichText::new(if ru { "Скачать и установить" } else { "Download & install" }).color(p.on_primary))
                                .fill(p.primary)
                                .stroke(Stroke::NONE)
                                .corner_radius(CornerRadius::same(14)),
                        )
                        .clicked()
                    {
                        backend.send(BackendCmd::DownloadAppUpdate(info.clone()));
                    }
                }
                if ui.button(if ru { "Страница релиза" } else { "Release page" }).clicked() {
                    ctx.open_url(egui::OpenUrl::new_tab(&info.html_url));
                }
                if ui.button(if ru { "Закрыть" } else { "Close" }).clicked() {
                    *show = false;
                }
            });
        });
}
