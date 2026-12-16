//! Xcode Instruments tables (`Connections`, `Rules`) & Xcode Debug Console (`Logs`).

use clashcraft_core::{ActiveConnection, LogEntry, LogLevel, RuleItem};
use egui::{
    Align, Color32, CornerRadius, CursorIcon, Frame, Layout, Margin, Pos2, Rect, ScrollArea,
    Sense, Stroke, Ui, Vec2,
};

use crate::fonts::{mono_font, paint_centered_galley, paint_galley_in_rect, ui_font};
use crate::i18n::{format_bytes, tr, tr_fmt};
use crate::icons::{SfIcon, paint_sf_icon};
use crate::session::ClashPanelHost;
use crate::swift_kit::{
    SwiftButtonStyle, paint_swift_empty_state, swift_button, swift_segmented,
};
use crate::xcode_theme::{XcodeTheme, alpha_tint};

/// Renders the Xcode Instruments live network sockets view (`Connections`).
pub fn show_connections_view(ui: &mut Ui, host: &mut ClashPanelHost, theme: &XcodeTheme) {
    if !host.is_core_running() && host.connections.connections.is_empty() {
        let rect = ui.max_rect();
        let cta = host.core_probe.is_some().then(|| tr("Start Core"));
        if paint_swift_empty_state(
            ui,
            rect,
            SfIcon::Connections,
            tr("Core Stopped"),
            tr("Start the kernel to inspect live connections"),
            cta,
            theme,
        ) {
            host.start_core();
        }
        return;
    }

    let outer = ui.max_rect().shrink2(Vec2::new(20.0, 14.0));
    ui.scope_builder(egui::UiBuilder::new().max_rect(outer), |ui| {
        // Top summary strip
        ui.horizontal(|ui| {
            let summary = format!(
                "{}: {}   ·   ↑ {}   ·   ↓ {}",
                tr("Active Sockets"),
                host.connections.connections.len(),
                format_bytes(host.connections.upload_total),
                format_bytes(host.connections.download_total),
            );
            ui.label(
                egui::RichText::new(summary)
                    .font(ui_font(12.5))
                    .strong()
                    .color(theme.label),
            );

            ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                let has_any = !host.connections.connections.is_empty();
                if swift_button(
                    ui,
                    tr("Close All"),
                    SwiftButtonStyle::Bordered,
                    Some(SfIcon::Xmark),
                    98.0,
                    has_any,
                    theme,
                ) {
                    host.close_all_connections();
                }
            });
        });

        ui.add_space(10.0);

        let query = host.connection_search_query.trim().to_ascii_lowercase();
        let filtered: Vec<ActiveConnection> = host
            .connections
            .connections
            .iter()
            .filter(|c| {
                query.is_empty()
                    || c.host.to_ascii_lowercase().contains(&query)
                    || c.destination_ip.to_ascii_lowercase().contains(&query)
                    || c.rule.to_ascii_lowercase().contains(&query)
                    || c.chains
                        .iter()
                        .any(|ch| ch.to_ascii_lowercase().contains(&query))
            })
            .cloned()
            .collect();

        let table_h = ui.available_height().max(120.0);
        let table_w = ui.available_width().max(260.0);
        let mut to_close: Option<String> = None;

        Frame::NONE
            .fill(theme.card_bg)
            .stroke(Stroke::new(1.0, theme.card_border))
            .corner_radius(CornerRadius::same(10))
            .inner_margin(Margin::ZERO)
            .show(ui, |ui| {
                ui.set_width(table_w);
                ui.set_height(table_h);
                ui.spacing_mut().item_spacing.y = 0.0;

                // Column geometry
                let c_act = 38.0;
                let c_traf = 122.0;
                let c_net = 86.0;
                let rem = (table_w - c_act - c_traf - c_net).max(200.0);
                let c_host = (rem * 0.42).round();
                let c_rule = (rem * 0.28).round();
                let c_chain = (rem - c_host - c_rule).max(60.0);

                // Table header (`30px`)
                let (hr, _) = ui.allocate_exact_size(Vec2::new(table_w, 30.0), Sense::hover());
                let cols = [
                    (tr("Host / Destination"), c_host),
                    (tr("Network & Type"), c_net),
                    (tr("Rule Match"), c_rule),
                    (tr("Proxy Chain"), c_chain),
                    (tr("Traffic"), c_traf),
                ];
                let mut hx = hr.min.x + 14.0;
                for (lbl, cw) in cols {
                    paint_clipped_cell(
                        ui,
                        Rect::from_min_size(Pos2::new(hx, hr.min.y), Vec2::new(cw - 10.0, 30.0)),
                        lbl,
                        ui_font(11.0),
                        theme.secondary_label,
                    );
                    hx += cw;
                }
                ui.painter().line_segment(
                    [
                        Pos2::new(hr.min.x, hr.max.y - 0.5),
                        Pos2::new(hr.max.x, hr.max.y - 0.5),
                    ],
                    Stroke::new(1.0, theme.hairline),
                );

                if filtered.is_empty() {
                    let (er, _) = ui.allocate_exact_size(
                        Vec2::new(table_w, (table_h - 32.0).max(90.0)),
                        Sense::hover(),
                    );
                    let _ = paint_swift_empty_state(
                        ui,
                        er,
                        SfIcon::Connections,
                        tr("No active connections"),
                        "",
                        None,
                        theme,
                    );
                    return;
                }

                ScrollArea::vertical()
                    .id_salt("cc_conns_vscroll")
                    .auto_shrink([false, false])
                    .show_rows(ui, 34.0, filtered.len(), |ui, range| {
                        ui.spacing_mut().item_spacing.y = 0.0;
                        for idx in range {
                            let Some(conn) = filtered.get(idx) else {
                                continue;
                            };
                            let (rr, _) =
                                ui.allocate_exact_size(Vec2::new(table_w, 34.0), Sense::hover());
                            if idx % 2 == 1 {
                                ui.painter()
                                    .rect_filled(rr, CornerRadius::ZERO, theme.table_alt_row);
                            }

                            let host_base = if conn.host.is_empty() {
                                &conn.destination_ip
                            } else {
                                &conn.host
                            };
                            let dest = if conn.destination_port.is_empty() {
                                host_base.clone()
                            } else {
                                format!("{host_base}:{}", conn.destination_port)
                            };
                            let net_s = format!(
                                "{} · {}",
                                conn.network.to_ascii_uppercase(),
                                conn.conn_type
                            );
                            let rule_s = if conn.rule_payload.is_empty() {
                                conn.rule.clone()
                            } else {
                                format!("{} ({})", conn.rule, conn.rule_payload)
                            };
                            let chain_s = if conn.chains.is_empty() {
                                "DIRECT".to_owned()
                            } else {
                                conn.chains.iter().rev().cloned().collect::<Vec<_>>().join(" → ")
                            };
                            let traf_s = format!(
                                "↑{} ↓{}",
                                format_bytes(conn.upload),
                                format_bytes(conn.download)
                            );

                            let mut rx = rr.min.x + 14.0;
                            paint_clipped_cell(
                                ui,
                                Rect::from_min_size(Pos2::new(rx, rr.min.y), Vec2::new(c_host - 12.0, 34.0)),
                                &dest,
                                mono_font(11.5),
                                theme.label,
                            );
                            rx += c_host;

                            paint_clipped_cell(
                                ui,
                                Rect::from_min_size(Pos2::new(rx, rr.min.y), Vec2::new(c_net - 10.0, 34.0)),
                                &net_s,
                                ui_font(11.0),
                                theme.secondary_label,
                            );
                            rx += c_net;

                            paint_clipped_cell(
                                ui,
                                Rect::from_min_size(Pos2::new(rx, rr.min.y), Vec2::new(c_rule - 10.0, 34.0)),
                                &rule_s,
                                ui_font(11.5),
                                theme.secondary_label,
                            );
                            rx += c_rule;

                            paint_clipped_cell(
                                ui,
                                Rect::from_min_size(Pos2::new(rx, rr.min.y), Vec2::new(c_chain - 10.0, 34.0)),
                                &chain_s,
                                ui_font(11.5),
                                theme.accent,
                            );
                            rx += c_chain;

                            paint_clipped_cell(
                                ui,
                                Rect::from_min_size(Pos2::new(rx, rr.min.y), Vec2::new(c_traf - 10.0, 34.0)),
                                &traf_s,
                                mono_font(11.0),
                                theme.secondary_label,
                            );

                            // Close socket action button
                            let close_r = Rect::from_center_size(
                                Pos2::new(rr.max.x - 19.0, rr.center().y),
                                Vec2::splat(22.0),
                            );
                            let cresp = ui
                                .interact(
                                    close_r,
                                    ui.scope_id().with(("cc_close_conn", &conn.id)),
                                    Sense::click(),
                                )
                                .on_hover_cursor(CursorIcon::PointingHand)
                                .on_hover_text(tr("Close"));
                            if cresp.hovered() {
                                ui.painter().rect_filled(
                                    close_r,
                                    CornerRadius::same(5),
                                    alpha_tint(theme.red, 30),
                                );
                            }
                            paint_sf_icon(
                                ui.painter(),
                                close_r.shrink(5.0),
                                SfIcon::Xmark,
                                if cresp.hovered() {
                                    theme.red
                                } else {
                                    theme.tertiary_label
                                },
                            );
                            if cresp.clicked() {
                                to_close = Some(conn.id.clone());
                            }
                        }
                    });
            });

        if let Some(id) = to_close {
            host.close_connection(id);
        }
    });
}

/// Renders the virtualized 30px Xcode routing rules table (`Rules`).
pub fn show_rules_view(ui: &mut Ui, host: &mut ClashPanelHost, theme: &XcodeTheme) {
    if !host.is_core_running() && host.rules.is_empty() {
        let rect = ui.max_rect();
        let cta = host.core_probe.is_some().then(|| tr("Start Core"));
        if paint_swift_empty_state(
            ui,
            rect,
            SfIcon::Branch,
            tr("Core Stopped"),
            tr("Start the kernel to inspect routing rules"),
            cta,
            theme,
        ) {
            host.start_core();
        }
        return;
    }

    let outer = ui.max_rect().shrink2(Vec2::new(20.0, 14.0));
    ui.scope_builder(egui::UiBuilder::new().max_rect(outer), |ui| {
        let query = host.rule_search_query.trim().to_ascii_lowercase();
        let filtered: Vec<(usize, &RuleItem)> = host
            .rules
            .iter()
            .enumerate()
            .filter(|(_, r)| {
                query.is_empty()
                    || r.rule_type.to_ascii_lowercase().contains(&query)
                    || r.payload.to_ascii_lowercase().contains(&query)
                    || r.proxy.to_ascii_lowercase().contains(&query)
            })
            .collect();

        let total_s = tr_fmt(
            "Total {0} routing rules",
            &[("0", &filtered.len().to_string())],
        );
        ui.label(
            egui::RichText::new(total_s)
                .font(ui_font(12.5))
                .strong()
                .color(theme.label),
        );
        ui.add_space(10.0);

        let table_w = ui.available_width().max(260.0);
        let table_h = ui.available_height().max(120.0);

        Frame::NONE
            .fill(theme.card_bg)
            .stroke(Stroke::new(1.0, theme.card_border))
            .corner_radius(CornerRadius::same(10))
            .inner_margin(Margin::ZERO)
            .show(ui, |ui| {
                ui.set_width(table_w);
                ui.set_height(table_h);
                ui.spacing_mut().item_spacing.y = 0.0;

                let c_idx = 56.0;
                let c_type = 148.0;
                let c_pol = 160.0;
                let c_pay = (table_w - c_idx - c_type - c_pol).max(120.0);

                let (hr, _) = ui.allocate_exact_size(Vec2::new(table_w, 30.0), Sense::hover());
                let cols = [
                    ("#", c_idx),
                    (tr("Type"), c_type),
                    (tr("Payload"), c_pay),
                    (tr("Policy"), c_pol),
                ];
                let mut hx = hr.min.x + 14.0;
                for (lbl, cw) in cols {
                    paint_clipped_cell(
                        ui,
                        Rect::from_min_size(Pos2::new(hx, hr.min.y), Vec2::new(cw - 10.0, 30.0)),
                        lbl,
                        ui_font(11.0),
                        theme.secondary_label,
                    );
                    hx += cw;
                }
                ui.painter().line_segment(
                    [
                        Pos2::new(hr.min.x, hr.max.y - 0.5),
                        Pos2::new(hr.max.x, hr.max.y - 0.5),
                    ],
                    Stroke::new(1.0, theme.hairline),
                );

                if filtered.is_empty() {
                    let (er, _) = ui.allocate_exact_size(
                        Vec2::new(table_w, (table_h - 32.0).max(90.0)),
                        Sense::hover(),
                    );
                    let _ = paint_swift_empty_state(
                        ui,
                        er,
                        SfIcon::Search,
                        tr("No matching rules"),
                        "",
                        None,
                        theme,
                    );
                    return;
                }

                ScrollArea::vertical()
                    .id_salt("cc_rules_vscroll")
                    .auto_shrink([false, false])
                    .show_rows(ui, 30.0, filtered.len(), |ui, range| {
                        ui.spacing_mut().item_spacing.y = 0.0;
                        for row_i in range {
                            let Some(&(orig_idx, rule)) = filtered.get(row_i) else {
                                continue;
                            };
                            let (rr, _) =
                                ui.allocate_exact_size(Vec2::new(table_w, 30.0), Sense::hover());
                            if row_i % 2 == 1 {
                                ui.painter()
                                    .rect_filled(rr, CornerRadius::ZERO, theme.table_alt_row);
                            }

                            let mut rx = rr.min.x + 14.0;
                            let idx_s = (orig_idx + 1).to_string();
                            paint_clipped_cell(
                                ui,
                                Rect::from_min_size(Pos2::new(rx, rr.min.y), Vec2::new(c_idx - 10.0, 30.0)),
                                &idx_s,
                                mono_font(11.0),
                                theme.tertiary_label,
                            );
                            rx += c_idx;

                            paint_clipped_cell(
                                ui,
                                Rect::from_min_size(Pos2::new(rx, rr.min.y), Vec2::new(c_type - 12.0, 30.0)),
                                &rule.rule_type,
                                mono_font(11.0),
                                theme.indigo,
                            );
                            rx += c_type;

                            let payload_txt = if rule.payload.is_empty() {
                                "*"
                            } else {
                                rule.payload.as_str()
                            };
                            paint_clipped_cell(
                                ui,
                                Rect::from_min_size(Pos2::new(rx, rr.min.y), Vec2::new(c_pay - 12.0, 30.0)),
                                payload_txt,
                                mono_font(11.5),
                                theme.label,
                            );
                            rx += c_pay;

                            let pol_col = if rule.proxy.eq_ignore_ascii_case("DIRECT") {
                                theme.green
                            } else if rule.proxy.eq_ignore_ascii_case("REJECT") {
                                theme.red
                            } else {
                                theme.accent
                            };
                            paint_clipped_cell(
                                ui,
                                Rect::from_min_size(Pos2::new(rx, rr.min.y), Vec2::new(c_pol - 20.0, 30.0)),
                                &rule.proxy,
                                ui_font(11.5),
                                pol_col,
                            );
                        }
                    });
            });
    });
}

/// Renders the Xcode Debug Console view (`Logs`) with severity segmented filter & virtualized monospace stream.
pub fn show_logs_view(ui: &mut Ui, host: &mut ClashPanelHost, theme: &XcodeTheme) {
    let outer = ui.max_rect().shrink2(Vec2::new(20.0, 14.0));
    ui.scope_builder(egui::UiBuilder::new().max_rect(outer), |ui| {
        // Console control bar
        ui.horizontal(|ui| {
            let levels = [
                tr("All Levels"),
                tr("Info"),
                tr("Warning"),
                tr("Error"),
            ];
            let cur_idx = match host.log_filter_level {
                None => 0,
                Some(LogLevel::Info | LogLevel::Debug) => 1,
                Some(LogLevel::Warning) => 2,
                Some(LogLevel::Error) => 3,
            };
            if let Some(next) = swift_segmented(ui, "logs_lvl_seg", &levels, cur_idx, 56.0, theme)
            {
                host.log_filter_level = match next {
                    1 => Some(LogLevel::Info),
                    2 => Some(LogLevel::Warning),
                    3 => Some(LogLevel::Error),
                    _ => None,
                };
            }

            ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                ui.spacing_mut().item_spacing.x = 8.0;
                if swift_button(
                    ui,
                    tr("Clear"),
                    SwiftButtonStyle::Bordered,
                    Some(SfIcon::Trash),
                    74.0,
                    !host.logs.is_empty(),
                    theme,
                ) {
                    host.logs.clear();
                }

                if swift_button(
                    ui,
                    tr("Copy Logs"),
                    SwiftButtonStyle::Bordered,
                    Some(SfIcon::Copy),
                    92.0,
                    !host.logs.is_empty(),
                    theme,
                ) {
                    let mut buf = String::new();
                    for item in &host.logs {
                        buf.push_str(&format!(
                            "[{}] {}\n",
                            item.level.as_label(),
                            item.payload
                        ));
                    }
                    ui.ctx().copy_text(buf);
                    host.push_info(tr("Copied console logs to clipboard"));
                }

                let pause_lbl = if host.log_paused {
                    tr("Resume")
                } else {
                    tr("Pause")
                };
                let pause_ic = if host.log_paused {
                    SfIcon::PlayFill
                } else {
                    SfIcon::StopFill
                };
                if swift_button(
                    ui,
                    pause_lbl,
                    SwiftButtonStyle::Bordered,
                    Some(pause_ic),
                    82.0,
                    true,
                    theme,
                ) {
                    host.log_paused = !host.log_paused;
                }
            });
        });

        ui.add_space(10.0);

        let query = host.log_search_query.trim().to_ascii_lowercase();
        let min_lvl = host.log_filter_level;
        let filtered: Vec<&LogEntry> = host
            .logs
            .iter()
            .filter(|e| min_lvl.is_none_or(|m| e.level >= m))
            .filter(|e| query.is_empty() || e.payload.to_ascii_lowercase().contains(&query))
            .collect();

        let box_w = ui.available_width().max(260.0);
        let box_h = ui.available_height().max(120.0);
        let console_bg = if theme.is_dark {
            Color32::from_rgb(0x14, 0x15, 0x18)
        } else {
            Color32::from_rgb(0xFF, 0xFF, 0xFF)
        };

        Frame::NONE
            .fill(console_bg)
            .stroke(Stroke::new(1.0, theme.card_border))
            .corner_radius(CornerRadius::same(10))
            .inner_margin(Margin::symmetric(0, 6))
            .show(ui, |ui| {
                ui.set_width(box_w);
                ui.set_height(box_h - 12.0);

                if filtered.is_empty() {
                    let (er, _) = ui.allocate_exact_size(
                        Vec2::new(box_w, (box_h - 24.0).max(90.0)),
                        Sense::hover(),
                    );
                    let _ = paint_swift_empty_state(
                        ui,
                        er,
                        SfIcon::Terminal,
                        tr("No console output"),
                        "",
                        None,
                        theme,
                    );
                    return;
                }

                ScrollArea::vertical()
                    .id_salt("cc_console_vscroll")
                    .stick_to_bottom(!host.log_paused)
                    .auto_shrink([false, false])
                    .show_rows(ui, 24.0, filtered.len(), |ui, range| {
                        ui.spacing_mut().item_spacing.y = 0.0;
                        for row_i in range {
                            let Some(entry) = filtered.get(row_i) else {
                                continue;
                            };
                            let (rr, _) =
                                ui.allocate_exact_size(Vec2::new(box_w, 24.0), Sense::hover());

                            let ts = if let Some((_, _, _, hh, mm)) =
                                craft_win_shell::native_local_time_from_unix(entry.timestamp_secs)
                            {
                                let ss = (entry.timestamp_secs.rem_euclid(60)) as u16;
                                format!("{hh:02}:{mm:02}:{ss:02}")
                            } else {
                                "00:00:00".to_owned()
                            };
                            paint_clipped_cell(
                                ui,
                                Rect::from_min_size(Pos2::new(rr.min.x + 12.0, rr.min.y), Vec2::new(62.0, 24.0)),
                                &ts,
                                mono_font(11.0),
                                theme.tertiary_label,
                            );

                            let lvl_col = match entry.level {
                                LogLevel::Error => theme.red,
                                LogLevel::Warning => theme.orange,
                                LogLevel::Info => theme.accent,
                                LogLevel::Debug => theme.secondary_label,
                            };
                            let badge_r = Rect::from_min_size(
                                Pos2::new(rr.min.x + 78.0, rr.center().y - 8.5),
                                Vec2::new(46.0, 17.0),
                            );
                            ui.painter().rect_filled(
                                badge_r,
                                CornerRadius::same(4),
                                alpha_tint(lvl_col, if theme.is_dark { 36 } else { 24 }),
                            );
                            let lg = ui.painter().layout_no_wrap(
                                entry.level.as_label().to_owned(),
                                mono_font(10.0),
                                lvl_col,
                            );
                            paint_galley_in_rect(ui.painter(), badge_r, lg, lvl_col);

                            paint_clipped_cell(
                                ui,
                                Rect::from_min_max(
                                    Pos2::new(rr.min.x + 132.0, rr.min.y),
                                    Pos2::new(rr.max.x - 12.0, rr.max.y),
                                ),
                                &entry.payload,
                                mono_font(11.5),
                                theme.label,
                            );
                        }
                    });
            });
    });
}

fn paint_clipped_cell(
    ui: &Ui,
    cell: Rect,
    text: &str,
    font: egui::FontId,
    color: Color32,
) {
    if cell.width() <= 4.0 {
        return;
    }
    let p = ui.painter_at(cell);
    let g = p.layout_no_wrap(text.to_owned(), font, color);
    paint_centered_galley(&p, cell.min.x, cell.center().y, g, color);
}
