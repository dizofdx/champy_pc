use crate::controller::SharedState;
use crate::ui::icons::{self, Icon};
use crate::ui::theme::M3Palette;
use crate::ui::{draw_frosted_panel, icon_square_btn, paint_scroll_edge_fade, FadeBackdrop, FrostedBg};
use champy_core::link_utils::now_millis;
use champy_core::model::{format_bytes_binary, format_rate_bps, TunnelState, UiLanguage};
use chrono::{Datelike, Local, NaiveDate, Weekday};
use egui::{pos2, vec2, Align, Align2, Color32, CornerRadius, FontId, Layout, Rect, RichText, Sense, Shape, Stroke, Vec2};

const WINDOW_MS: i64 = 15 * 60_000;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum LogLevelFilter {
    All,
    Info,
    Warn,
    Error,
}

impl Default for LogLevelFilter {
    fn default() -> Self {
        Self::All
    }
}

#[allow(clippy::too_many_arguments)]
pub fn render_stats_tab(
    ui: &mut egui::Ui,
    ctx: &egui::Context,
    p: &M3Palette,
    st: &SharedState,
    frosted: Option<&FrostedBg>,
    fade_bg: &FadeBackdrop,
    logs_expanded: &mut bool,
    show_config_json: &mut bool,
    log_search: &mut String,
    log_level: &mut LogLevelFilter,
    motion_scale: f32,
    extra_bottom_pad: f32,
) {
    let ru = st.settings.ui.language == UiLanguage::Ru;
    let card_fill = if frosted.is_some() { p.card_glass } else { p.surface };

    let scroll_out = egui::ScrollArea::vertical().auto_shrink([false, false]).show(ui, |ui| {
        ui.add_space(6.0);
        ui.spacing_mut().item_spacing.y = 14.0;
        let wide = ui.available_width() >= 760.0;

        let draw_week_card = |ui: &mut egui::Ui| {
            // 1. "Эта неделя" — 7-day rolling stacked bar chart
            draw_frosted_panel(ui, card_fill, 24, 18, frosted, |ui| {
                ui.set_width(ui.available_width());
                ui.set_min_height(228.0);
                let today_days = Local::now().date_naive().num_days_from_ce() as i64 - 719_163;
                let mut total_bytes: u64 = 0;
                let mut bars: Vec<(String, u64, u64)> = Vec::with_capacity(7);
                for offset in (0..7).rev() {
                    let d = today_days - offset;
                    let (rx, tx) = st
                        .daily_traffic
                        .iter()
                        .find(|b| b.epoch_day == d)
                        .map(|b| (b.rx_bytes, b.tx_bytes))
                        .unwrap_or((0, 0));
                    total_bytes = total_bytes.saturating_add(rx).saturating_add(tx);
                    let label = weekday_label(d, ru).to_string();
                    bars.push((label, rx, tx));
                }
                let max_total = bars
                    .iter()
                    .map(|(_, rx, tx)| rx.saturating_add(*tx))
                    .max()
                    .unwrap_or(0)
                    .max(1);

                ui.horizontal(|ui| {
                    let (ir, _) = ui.allocate_exact_size(Vec2::splat(16.0), Sense::hover());
                    icons::paint(ui.painter(), ir, Icon::Stats, p.on_surface_muted);
                    ui.label(
                        RichText::new(if ru { "Эта неделя" } else { "This week" })
                            .size(15.0)
                            .strong()
                            .color(p.on_surface),
                    );
                    ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                        let tot_str = format_bytes_binary(total_bytes.min(i64::MAX as u64) as i64);
                        ui.label(
                            RichText::new(format!("{} {tot_str}", if ru { "Всего" } else { "Total" }))
                                .size(13.0)
                                .color(p.on_surface_muted),
                        );
                    });
                });

                ui.add_space(12.0);
                let chart_h = 192.0;
                let (rect, _) = ui.allocate_exact_size(Vec2::new(ui.available_width(), chart_h), Sense::hover());
                let painter = ui.painter();
                let col_w = rect.width() / 7.0;
                let bar_w = (col_w * 0.44).clamp(16.0, 36.0);
                let bar_area_h = chart_h - 26.0;
                let base_y = rect.top() + bar_area_h;

                for (idx, (lbl, rx, tx)) in bars.iter().enumerate() {
                    let cx = rect.left() + col_w * (idx as f32 + 0.5);
                    let tot = rx.saturating_add(*tx);
                    if tot > 0 {
                        let tot_h = ((tot as f32 / max_total as f32) * (bar_area_h - 8.0)).max(10.0);
                        let rx_frac = *rx as f32 / tot as f32;
                        let rx_h = (tot_h * rx_frac).clamp(if *rx > 0 { 4.0 } else { 0.0 }, tot_h);
                        let tx_h = (tot_h - rx_h).max(0.0);

                        if rx_h > 0.5 {
                            let rx_rect = Rect::from_min_max(
                                pos2(cx - bar_w * 0.5, base_y - rx_h),
                                pos2(cx + bar_w * 0.5, base_y),
                            );
                            painter.rect_filled(
                                rx_rect,
                                CornerRadius {
                                    nw: if tx_h > 1.0 { 2 } else { 6 },
                                    ne: if tx_h > 1.0 { 2 } else { 6 },
                                    sw: 6,
                                    se: 6,
                                },
                                p.primary,
                            );
                        }
                        if tx_h > 0.5 {
                            let tx_rect = Rect::from_min_max(
                                pos2(cx - bar_w * 0.5, base_y - rx_h - tx_h - if rx_h > 0.5 { 1.5 } else { 0.0 }),
                                pos2(cx + bar_w * 0.5, base_y - rx_h - if rx_h > 0.5 { 1.5 } else { 0.0 }),
                            );
                            painter.rect_filled(
                                tx_rect,
                                CornerRadius {
                                    nw: 6,
                                    ne: 6,
                                    sw: if rx_h > 1.0 { 2 } else { 6 },
                                    se: if rx_h > 1.0 { 2 } else { 6 },
                                },
                                p.tx_warm,
                            );
                        }
                    }
                    painter.text(
                        pos2(cx, rect.bottom() - 8.0),
                        Align2::CENTER_CENTER,
                        lbl,
                        FontId::proportional(12.0),
                        p.on_surface_muted,
                    );
                }
            });
        };

        let draw_traffic_card = |ui: &mut egui::Ui| {
            // 2. "Трафик" — live 15-minute chart (In / Out + Peak)
            draw_frosted_panel(ui, card_fill, 24, 18, frosted, |ui| {
                ui.set_width(ui.available_width());
                ui.set_min_height(228.0);
                let up = st.tunnel_state == TunnelState::Up;
                let down_now = if up { st.telemetry.down_bps } else { 0 };
                let up_now = if up { st.telemetry.up_bps } else { 0 };
                let peak = st
                    .traffic_history
                    .iter()
                    .map(|s| s.down_bps.max(s.up_bps))
                    .max()
                    .unwrap_or(0);

                ui.horizontal(|ui| {
                    let (ir, _) = ui.allocate_exact_size(Vec2::splat(16.0), Sense::hover());
                    icons::paint(ui.painter(), ir, Icon::Download, p.on_surface_muted);
                    ui.label(
                        RichText::new(if ru { "Трафик" } else { "Traffic" })
                            .size(15.0)
                            .strong()
                            .color(p.on_surface),
                    );
                });
                ui.add_space(6.0);
                ui.horizontal_wrapped(|ui| {
                    ui.spacing_mut().item_spacing.x = 10.0;
                    draw_legend_pill(ui, p.primary, if ru { "Входящий" } else { "Download" }, &format_rate_bps(down_now), p);
                    draw_legend_pill(ui, p.tx_warm, if ru { "Исходящий" } else { "Upload" }, &format_rate_bps(up_now), p);
                });

                ui.add_space(8.0);
                let chart_h = 126.0;
                let (rect, _) = ui.allocate_exact_size(Vec2::new(ui.available_width(), chart_h), Sense::hover());
                let painter = ui.painter();
                let grid_col = p.on_surface.linear_multiply(0.06);
                for i in 0..=4 {
                    let x = rect.left() + rect.width() * (i as f32 / 4.0);
                    painter.line_segment([pos2(x, rect.top()), pos2(x, rect.bottom())], Stroke::new(1.0, grid_col));
                }
                for j in 0..=2 {
                    let y = rect.top() + rect.height() * (j as f32 / 2.0);
                    painter.line_segment([pos2(rect.left(), y), pos2(rect.right(), y)], Stroke::new(1.0, grid_col));
                }

                let now = now_millis();
                let start = now - WINDOW_MS;
                let y_max = (peak.max(1024) as f32) * 1.12;
                if st.traffic_history.len() >= 2 {
                    let mut down_pts = Vec::with_capacity(st.traffic_history.len());
                    let mut up_pts = Vec::with_capacity(st.traffic_history.len());
                    for s in &st.traffic_history {
                        let tx = ((s.ts_ms - start) as f32 / WINDOW_MS as f32).clamp(0.0, 1.0);
                        let x = rect.left() + tx * rect.width();
                        let yd = rect.bottom() - (s.down_bps as f32 / y_max).clamp(0.0, 1.0) * (rect.height() - 6.0) - 2.0;
                        let yu = rect.bottom() - (s.up_bps as f32 / y_max).clamp(0.0, 1.0) * (rect.height() - 6.0) - 2.0;
                        down_pts.push(pos2(x, yd));
                        up_pts.push(pos2(x, yu));
                    }
                    painter.add(Shape::line(down_pts, Stroke::new(2.2, p.primary)));
                    painter.add(Shape::line(up_pts, Stroke::new(2.0, p.tx_warm)));
                }

                ui.add_space(6.0);
                ui.horizontal(|ui| {
                    ui.label(
                        RichText::new(if ru { "Последние 15 мин" } else { "Last 15 min" })
                            .size(11.5)
                            .color(p.on_surface_muted),
                    );
                    ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                        ui.label(
                            RichText::new(format!(
                                "{} {}",
                                if ru { "Пик" } else { "Peak" },
                                format_rate_bps(peak)
                            ))
                            .size(11.5)
                            .color(p.on_surface_muted),
                        );
                    });
                });
            });
        };

        if wide {
            let total_w = ui.available_width();
            let col_w = ((total_w - 14.0) * 0.5).floor();
            ui.horizontal_top(|ui| {
                ui.allocate_ui_with_layout(Vec2::new(col_w, 0.0), Layout::top_down(Align::LEFT), draw_week_card);
                ui.add_space(6.0);
                ui.allocate_ui_with_layout(Vec2::new(total_w - col_w - 14.0, 0.0), Layout::top_down(Align::LEFT), draw_traffic_card);
            });
        } else {
            draw_week_card(ui);
            draw_traffic_card(ui);
        }

        // 3. "Потери пакетов" — probe every 15s
        draw_frosted_panel(ui, card_fill, 24, 18, frosted, |ui| {
            ui.set_width(ui.available_width());
            let total_probes = st.loss_history.len();
            let lost_count = st.loss_history.iter().filter(|s| s.lost).count();
            let loss_pct = if total_probes == 0 {
                0
            } else {
                ((lost_count as f32 / total_probes as f32) * 100.0).round() as u32
            };

            ui.horizontal(|ui| {
                let (ir, _) = ui.allocate_exact_size(Vec2::splat(16.0), Sense::hover());
                icons::paint(ui.painter(), ir, Icon::Loss, p.on_surface_muted);
                ui.label(
                    RichText::new(if ru { "Потери пакетов" } else { "Packet loss" })
                        .size(15.0)
                        .strong()
                        .color(p.on_surface),
                );
                ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                    let col = if loss_pct >= 10 {
                        p.ping_bad
                    } else if loss_pct > 0 {
                        p.ping_mid
                    } else {
                        p.on_surface_muted
                    };
                    ui.label(RichText::new(format!("{loss_pct}%")).size(13.5).strong().color(col));
                });
            });

            ui.add_space(10.0);
            let h = 68.0;
            let (rect, _) = ui.allocate_exact_size(Vec2::new(ui.available_width(), h), Sense::hover());
            let painter = ui.painter();
            let base_y = rect.bottom() - 10.0;
            painter.line_segment(
                [pos2(rect.left(), base_y), pos2(rect.right(), base_y)],
                Stroke::new(1.0, p.on_surface.linear_multiply(0.10)),
            );
            let now = now_millis();
            let start = now - WINDOW_MS;
            for s in &st.loss_history {
                let tx = ((s.ts_ms - start) as f32 / WINDOW_MS as f32).clamp(0.0, 1.0);
                let x = rect.left() + tx * rect.width();
                if s.lost {
                    painter.rect_filled(
                        Rect::from_min_max(pos2(x - 2.5, rect.top() + 8.0), pos2(x + 2.5, base_y)),
                        2.0,
                        p.ping_bad,
                    );
                } else {
                    painter.circle_filled(pos2(x, base_y - 3.0), 2.8, p.on_surface_subtle);
                }
            }
            ui.add_space(4.0);
            ui.label(
                RichText::new(if ru { "Замер каждые 15 с" } else { "Sampled every 15s" })
                    .size(11.5)
                    .color(p.on_surface_muted),
            );
        });

        // 4. Collapsible "Логи ядра"
        draw_frosted_panel(ui, card_fill, 24, 18, frosted, |ui| {
            ui.set_width(ui.available_width());
            let toggle_resp = ui.horizontal(|ui| {
                ui.vertical(|ui| {
                    ui.label(
                        RichText::new(if ru { "Логи ядра" } else { "Core logs" })
                            .size(15.0)
                            .strong()
                            .color(p.on_surface),
                    );
                    if !*logs_expanded {
                        let preview = st
                            .logs
                            .last()
                            .map(|l| l.as_str())
                            .unwrap_or(if ru {
                                "Пока ничего — подключи VPN или обнови подписку"
                            } else {
                                "Nothing yet — connect VPN or refresh a subscription"
                            });
                        ui.label(
                            RichText::new(preview)
                                .size(11.5)
                                .color(p.on_surface_muted),
                        );
                    }
                });
                ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                    ui.spacing_mut().item_spacing.x = 6.0;
                    let chev_t = ctx.animate_bool_with_time_and_easing(
                        egui::Id::unique("logs_chevron_rot"),
                        *logs_expanded,
                        0.20 * motion_scale,
                        crate::ui::theme::ease_m3_standard,
                    );
                    let (cr, cresp) = ui.allocate_exact_size(Vec2::splat(34.0), Sense::click());
                    let cbg = if cresp.hovered() { p.surface_highest } else { p.surface_high };
                    ui.painter().rect_filled(cr, CornerRadius::same(12), cbg);
                    icons::paint_rotated(
                        ui.painter(),
                        Rect::from_center_size(cr.center(), Vec2::splat(16.0)),
                        Icon::ChevronRight,
                        p.on_surface_muted,
                        chev_t * std::f32::consts::FRAC_PI_2,
                    );
                    if cresp
                        .on_hover_text(if ru { "Свернуть / развернуть" } else { "Toggle logs" })
                        .clicked()
                    {
                        *logs_expanded = !*logs_expanded;
                    }
                    if icon_square_btn(
                        ui,
                        Icon::DownloadFile,
                        p.surface_high,
                        p.surface_highest,
                        p.on_surface,
                        34.0,
                        if ru { "Сохранить санитизированные логи в .txt" } else { "Save sanitized logs to .txt" },
                    )
                    .clicked()
                    {
                        if let Some(path) = rfd::FileDialog::new()
                            .add_filter("Text Log", &["txt"])
                            .set_file_name("champy-logs-sanitized.txt")
                            .save_file()
                        {
                            let body = filter_logs(&st.logs, log_search, *log_level)
                                .into_iter()
                                .map(|l| champy_core::security::sanitize_log_line(l))
                                .collect::<Vec<_>>()
                                .join("\n");
                            let _ = std::fs::write(path, body);
                        }
                    }
                    if icon_square_btn(
                        ui,
                        Icon::Copy,
                        p.surface_high,
                        p.surface_highest,
                        p.on_surface,
                        34.0,
                        if ru { "Копировать логи (очищенные)" } else { "Copy sanitized logs" },
                    )
                    .clicked()
                    {
                        let body = filter_logs(&st.logs, log_search, *log_level)
                            .into_iter()
                            .map(|l| champy_core::security::sanitize_log_line(l))
                            .collect::<Vec<_>>()
                            .join("\n");
                        if let Ok(mut cb) = arboard::Clipboard::new() {
                            let _ = cb.set_text(body);
                        }
                    }
                });
            });
            if toggle_resp.response.interact(Sense::click()).clicked() {
                *logs_expanded = !*logs_expanded;
            }

            let open_t = ctx.animate_bool_with_time_and_easing(
                egui::Id::unique("logs_drawer_fade"),
                *logs_expanded,
                0.20 * motion_scale,
                crate::ui::theme::ease_m3_standard,
            );
            if open_t > 0.02 {
                ui.add_space(10.0 * open_t);
                ui.scope(|ui| {
                    ui.set_opacity(open_t);
                    ui.horizontal_wrapped(|ui| {
                        ui.spacing_mut().item_spacing = vec2(6.0, 6.0);
                        ui.add(
                            egui::TextEdit::singleline(log_search)
                                .hint_text(if ru { "Поиск по логам…" } else { "Filter logs…" })
                                .desired_width(210.0),
                        );
                        for (lvl, lbl) in [
                            (LogLevelFilter::All, "All"),
                            (LogLevelFilter::Info, "Info"),
                            (LogLevelFilter::Warn, "Warning"),
                            (LogLevelFilter::Error, "Error"),
                        ] {
                            let sel = *log_level == lvl;
                            if ui
                                .add(
                                    egui::Button::new(
                                        RichText::new(lbl)
                                            .size(11.5)
                                            .strong()
                                            .color(if sel { p.on_primary } else { p.on_surface_muted }),
                                    )
                                    .fill(if sel { p.primary } else { p.surface_high })
                                    .stroke(Stroke::NONE)
                                    .corner_radius(CornerRadius::same(12)),
                                )
                                .clicked()
                            {
                                *log_level = lvl;
                            }
                        }
                    });
                    ui.add_space(6.0);
                    let filtered = filter_logs(&st.logs, log_search, *log_level);
                egui::ScrollArea::vertical()
                    .id_salt("core_logs_scroll")
                    .max_height(260.0)
                    .stick_to_bottom(true)
                    .show(ui, |ui| {
                        if filtered.is_empty() {
                            ui.label(
                                RichText::new(if ru { "Записей не найдено" } else { "No matching log entries" })
                                    .size(11.5)
                                    .color(p.on_surface_subtle),
                            );
                        }
                        for line in filtered {
                            ui.add(
                                egui::Label::new(
                                    RichText::new(line)
                                        .monospace()
                                        .size(11.0)
                                        .color(p.on_surface_muted),
                                )
                                .selectable(true),
                            );
                        }
                    });
                if !st.last_config_redacted.is_empty() {
                    ui.add_space(8.0);
                    ui.horizontal_wrapped(|ui| {
                        if ui
                            .button(if *show_config_json {
                                if ru { "Скрыть Xray JSON" } else { "Hide Xray JSON" }
                            } else if ru {
                                "Показать Xray JSON (redacted)"
                            } else {
                                "Show Xray JSON (redacted)"
                            })
                            .clicked()
                        {
                            *show_config_json = !*show_config_json;
                        }
                        if ui
                            .button(if ru { "Копировать конфиг" } else { "Copy config" })
                            .clicked()
                        {
                            if let Ok(mut cb) = arboard::Clipboard::new() {
                                let _ = cb.set_text(st.last_config_redacted.clone());
                            }
                        }
                    });
                    if *show_config_json {
                        ui.add_space(6.0);
                        egui::ScrollArea::vertical()
                            .id_salt("cfg_json_inner")
                            .max_height(220.0)
                            .show(ui, |ui| {
                                ui.add(
                                    egui::Label::new(
                                        RichText::new(&st.last_config_redacted)
                                            .monospace()
                                            .size(10.5)
                                            .color(p.on_surface_muted),
                                    )
                                    .selectable(true),
                                );
                            });
                    }
                }
                });
            }
        });

        ui.add_space(28.0 + extra_bottom_pad);
    });
    paint_scroll_edge_fade(ui.painter(), &scroll_out, fade_bg);
}

fn filter_logs<'a>(logs: &'a [String], search: &str, level: LogLevelFilter) -> Vec<&'a String> {
    let q = search.trim().to_ascii_lowercase();
    logs.iter()
        .filter(|line| {
            let low = line.to_ascii_lowercase();
            let lvl_ok = match level {
                LogLevelFilter::All => true,
                LogLevelFilter::Info => !low.contains("warn") && !low.contains("err") && !low.contains("fail"),
                LogLevelFilter::Warn => low.contains("warn"),
                LogLevelFilter::Error => low.contains("err") || low.contains("fail"),
            };
            lvl_ok && (q.is_empty() || low.contains(&q))
        })
        .collect()
}

fn draw_legend_pill(ui: &mut egui::Ui, color: Color32, name: &str, value: &str, p: &M3Palette) {
    ui.horizontal(|ui| {
        ui.spacing_mut().item_spacing.x = 5.0;
        let (r, _) = ui.allocate_exact_size(vec2(12.0, 4.0), Sense::hover());
        ui.painter().rect_filled(r, CornerRadius::same(2), color);
        ui.label(RichText::new(name).size(12.0).color(p.on_surface_muted));
        ui.label(RichText::new(value).size(12.0).strong().color(p.on_surface));
    });
}

fn weekday_label(epoch_day: i64, ru: bool) -> &'static str {
    let ce = (epoch_day + 719_163) as i32;
    let wd = NaiveDate::from_num_days_from_ce_opt(ce)
        .map(|d| d.weekday())
        .unwrap_or(Weekday::Mon);
    if ru {
        match wd {
            Weekday::Mon => "Пн",
            Weekday::Tue => "Вт",
            Weekday::Wed => "Ср",
            Weekday::Thu => "Чт",
            Weekday::Fri => "Пт",
            Weekday::Sat => "Сб",
            Weekday::Sun => "Вс",
        }
    } else {
        match wd {
            Weekday::Mon => "Mo",
            Weekday::Tue => "Tu",
            Weekday::Wed => "We",
            Weekday::Thu => "Th",
            Weekday::Fri => "Fr",
            Weekday::Sat => "Sa",
            Weekday::Sun => "Su",
        }
    }
}
