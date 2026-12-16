//! Overview dashboard: 1-screen smart control hub (zero-friction quick import, proxy takeover,
//! inline profile update, quick node switch, and compact Xcode Instruments throughput chart).

use clashcraft_core::ProxyGroup;
use egui::{
    Align, Color32, CornerRadius, CursorIcon, Frame, Layout, Margin, Pos2, Rect, Sense, Shape,
    Stroke, StrokeKind, Ui, Vec2,
};

use crate::fonts::{mono_font, paint_centered_galley, paint_galley_in_rect, ui_font};
use crate::i18n::{format_bytes, format_unix_time, tr, tr_fmt};
use crate::icons::SfIcon;
use crate::session::{ClashPanelHost, ClashViewTab};
use crate::swift_kit::{
    SwiftButtonStyle, paint_swift_progress_bar, paint_swift_spinner, swift_button, swift_form_row,
    swift_grouped_card, swift_section_header, swift_text_field, swift_toggle,
};
use crate::views::{
    FilePickTarget, active_profile_title, swift_detail_scroll, trigger_async_file_pick,
};
use crate::xcode_theme::{XcodeTheme, alpha_tint};

pub fn show_overview_view(ui: &mut Ui, host: &mut ClashPanelHost, theme: &XcodeTheme) {
    swift_detail_scroll(ui, "cc_overview_scroll", |ui, width| {
        // 0. Zero-friction first-run hero when no subscription has been imported yet
        if host.profiles.is_empty() {
            swift_section_header(ui, tr("Quick Import Subscription"), theme);
            render_quick_import_card(ui, width, host, theme);
            ui.add_space(16.0);
        }

        // 1. Top 2-column grid: Network Takeover + Active Profile (with inline Update)
        if width >= 620.0 {
            let gap = 14.0;
            let left_w = ((width - gap) * 0.54).round();
            let right_w = (width - gap - left_w).max(220.0);
            ui.horizontal(|ui| {
                ui.spacing_mut().item_spacing.x = gap;
                ui.vertical(|ui| {
                    ui.set_width(left_w);
                    swift_section_header(ui, tr("Network"), theme);
                    render_proxy_takeover_card(ui, left_w, host, theme);
                });
                ui.vertical(|ui| {
                    ui.set_width(right_w);
                    swift_section_header(ui, tr("Active Profile"), theme);
                    render_active_profile_card(ui, right_w, host, theme);
                });
            });
        } else {
            swift_section_header(ui, tr("Network"), theme);
            render_proxy_takeover_card(ui, width, host, theme);
            ui.add_space(14.0);
            swift_section_header(ui, tr("Active Profile"), theme);
            render_active_profile_card(ui, width, host, theme);
        }

        // 2. Pinned Primary Proxy Group quick-switch grid (zero extra navigation for 90% daily use)
        if let Some(primary) = host.primary_group().cloned() {
            ui.add_space(16.0);
            render_quick_node_switch_section(ui, width, host, &primary, theme);
        }

        // 3. Compact Xcode Instruments Throughput Card + inline Exit IP Probe
        ui.add_space(16.0);
        ui.horizontal(|ui| {
            ui.set_width(width);
            ui.label(
                egui::RichText::new(tr("Traffic & Throughput"))
                    .font(ui_font(12.0))
                    .strong()
                    .color(theme.secondary_label),
            );
            ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                ui.spacing_mut().item_spacing.x = 8.0;
                let probing = host.exit_ip_probing;
                if swift_button(
                    ui,
                    if probing {
                        tr("Probing...")
                    } else {
                        tr("Check Exit IP")
                    },
                    SwiftButtonStyle::Bordered,
                    Some(SfIcon::Network),
                    92.0,
                    !probing,
                    theme,
                ) {
                    host.probe_exit_ip_now();
                }
                if let Some(ref info) = host.exit_ip_info {
                    let badge_txt = info.compact_label();
                    let g = ui
                        .painter()
                        .layout_no_wrap(badge_txt, mono_font(10.5), theme.green);
                    let bw = g.size().x + 14.0;
                    let (br, _) = ui.allocate_exact_size(Vec2::new(bw, 22.0), Sense::hover());
                    ui.painter()
                        .rect_filled(br, CornerRadius::same(6), alpha_tint(theme.green, 24));
                    paint_galley_in_rect(ui.painter(), br, g, theme.green);
                }
            });
        });
        ui.add_space(6.0);
        render_instruments_traffic_card(ui, width, host, theme);
    });
}

fn render_quick_import_card(
    ui: &mut Ui,
    width: f32,
    host: &mut ClashPanelHost,
    theme: &XcodeTheme,
) {
    Frame::NONE
        .fill(theme.card_bg)
        .stroke(Stroke::new(1.0, theme.card_border))
        .corner_radius(CornerRadius::same(10))
        .inner_margin(Margin::symmetric(16, 14))
        .show(ui, |ui| {
            let inner_w = (width - 32.0).max(200.0);
            ui.set_width(inner_w);

            ui.label(
                egui::RichText::new(tr(
                    "Paste a Clash / Mihomo subscription link to start immediately",
                ))
                .font(ui_font(12.0))
                .color(theme.secondary_label),
            );
            ui.add_space(8.0);

            let btn_import_w = 104.0;
            let btn_yaml_w = 122.0;
            let gap = 8.0;
            let field_w = (inner_w - btn_import_w - btn_yaml_w - gap * 2.0).max(120.0);
            let mut submit = false;

            ui.horizontal(|ui| {
                ui.spacing_mut().item_spacing.x = gap;
                let out = swift_text_field(
                    ui,
                    "ov_quick_sub_url",
                    &mut host.quick_sub_url,
                    "https://example.com/api/v1/client/subscribe?token=...",
                    field_w,
                    host.quick_sub_error.is_some(),
                    theme,
                );
                if out.changed {
                    host.quick_sub_error = None;
                }
                if out.submitted {
                    submit = true;
                }
                if swift_button(
                    ui,
                    tr("Import & Enable"),
                    SwiftButtonStyle::Prominent,
                    Some(SfIcon::Plus),
                    btn_import_w,
                    host.busy_label.is_none(),
                    theme,
                ) {
                    submit = true;
                }
                if swift_button(
                    ui,
                    tr("Import YAML..."),
                    SwiftButtonStyle::Bordered,
                    Some(SfIcon::DocBadge),
                    btn_yaml_w,
                    host.busy_label.is_none(),
                    theme,
                ) {
                    trigger_async_file_pick(ui.ctx(), FilePickTarget::LocalYaml);
                }
            });

            if let Some(ref err) = host.quick_sub_error {
                ui.add_space(6.0);
                ui.label(egui::RichText::new(err).font(ui_font(11.5)).color(theme.red));
            }

            if submit {
                let url = host.quick_sub_url.trim().to_owned();
                if url.starts_with("http://") || url.starts_with("https://") {
                    host.quick_sub_url.clear();
                    host.quick_sub_error = None;
                    host.import_remote_profile(None, url);
                    if !host.is_system_proxy_active() && !host.settings.tun_enabled {
                        host.toggle_system_proxy(true);
                    }
                } else {
                    host.quick_sub_error =
                        Some(tr("Subscription URL must start with http:// or https://").to_owned());
                }
            }
        });
}

fn render_proxy_takeover_card(
    ui: &mut Ui,
    width: f32,
    host: &mut ClashPanelHost,
    theme: &XcodeTheme,
) {
    swift_grouped_card(ui, width, theme, |ui, w| {
        let sys_on = host.is_system_proxy_active()
            || (host.is_isolated() && host.settings.system_proxy_enabled);
        swift_form_row(
            ui,
            w,
            tr("System Proxy"),
            Some(tr(
                "Route Windows WinINet / browser traffic through local mixed port",
            )),
            true,
            theme,
            |ui| {
                if swift_toggle(ui, "ov_sys_proxy_sw", sys_on, true, theme) {
                    host.toggle_system_proxy(!sys_on);
                }
            },
        );

        let tun_on = host
            .live_tun_verified
            .unwrap_or(host.settings.tun_enabled);
        let can_tun = host.can_use_tun();
        let tun_sub = if can_tun {
            if tun_on && host.is_core_running() {
                tr("Virtual NIC active")
            } else {
                tr("Capture all TCP/UDP system traffic at L3")
            }
        } else {
            tr("Requires Administrator privileges")
        };

        swift_form_row(
            ui,
            w,
            tr("TUN Virtual NIC"),
            Some(tun_sub),
            false,
            theme,
            |ui| {
                if can_tun {
                    if swift_toggle(ui, "ov_tun_sw", tun_on, true, theme) {
                        host.toggle_tun(!tun_on);
                    }
                } else if swift_button(
                    ui,
                    tr("Relaunch as Admin"),
                    SwiftButtonStyle::Bordered,
                    Some(SfIcon::Shield),
                    118.0,
                    true,
                    theme,
                ) {
                    host.relaunch_elevated_for_tun();
                }
            },
        );
    });
}

fn render_active_profile_card(
    ui: &mut Ui,
    width: f32,
    host: &mut ClashPanelHost,
    theme: &XcodeTheme,
) {
    let active_prof = host
        .settings
        .active_profile_id
        .as_deref()
        .and_then(|id| host.profiles.iter().find(|p| p.id == id))
        .or_else(|| host.profiles.first())
        .cloned();

    Frame::NONE
        .fill(theme.card_bg)
        .stroke(Stroke::new(1.0, theme.card_border))
        .corner_radius(CornerRadius::same(10))
        .inner_margin(Margin::symmetric(16, 13))
        .show(ui, |ui| {
            ui.set_width((width - 32.0).max(120.0));
            ui.set_min_height(82.0);

            ui.horizontal(|ui| {
                let title = active_profile_title(host);
                ui.label(
                    egui::RichText::new(title)
                        .font(ui_font(13.5))
                        .strong()
                        .color(theme.label),
                );
                ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                    ui.spacing_mut().item_spacing.x = 6.0;
                    if swift_button(
                        ui,
                        tr("Manage"),
                        SwiftButtonStyle::Bordered,
                        None,
                        60.0,
                        true,
                        theme,
                    ) {
                        host.active_view = ClashViewTab::Profiles;
                    }
                    if let Some(ref prof) = active_prof
                        && prof.url.is_some()
                        && swift_button(
                            ui,
                            tr("Update"),
                            SwiftButtonStyle::Bordered,
                            Some(SfIcon::Refresh),
                            72.0,
                            host.busy_label.is_none(),
                            theme,
                        )
                    {
                        host.update_profile(prof.id.clone());
                    }
                });
            });

            ui.add_space(6.0);
            if let Some(prof) = active_prof {
                let n_str = prof.node_count.to_string();
                let nodes_lbl = tr_fmt("{0} nodes", &[("0", &n_str)]);
                let kind_lbl = if prof.url.is_some() {
                    tr("Subscription")
                } else {
                    tr("Local YAML")
                };
                ui.label(
                    egui::RichText::new(format!("{kind_lbl} · {nodes_lbl}"))
                        .font(ui_font(11.5))
                        .color(theme.secondary_label),
                );

                if let Some(info) = prof.userinfo
                    && info.total > 0
                {
                    ui.add_space(8.0);
                    let (bar_r, _) = ui.allocate_exact_size(
                        Vec2::new(ui.available_width(), 6.0),
                        Sense::hover(),
                    );
                    paint_swift_progress_bar(
                        ui,
                        ui.painter(),
                        bar_r,
                        Some(info.used_fraction()),
                        theme,
                    );
                    ui.add_space(4.0);
                    let quota_line = if let Some(exp) = info.expire_unix {
                        let d = format_unix_time(exp);
                        let exp_s = tr_fmt("Expires {0}", &[("0", &d)]);
                        format!(
                            "{} / {} · {exp_s}",
                            format_bytes(info.used_bytes()),
                            format_bytes(info.total)
                        )
                    } else {
                        format!(
                            "{} / {}",
                            format_bytes(info.used_bytes()),
                            format_bytes(info.total)
                        )
                    };
                    ui.label(
                        egui::RichText::new(quota_line)
                            .font(mono_font(10.5))
                            .color(theme.secondary_label),
                    );
                }
            } else {
                ui.label(
                    egui::RichText::new(tr(
                        "Import a remote Clash / Mihomo subscription link or a local YAML file to begin routing.",
                    ))
                    .font(ui_font(11.5))
                    .color(theme.secondary_label),
                );
            }
        });
}

fn render_quick_node_switch_section(
    ui: &mut Ui,
    width: f32,
    host: &mut ClashPanelHost,
    group: &ProxyGroup,
    theme: &XcodeTheme,
) {
    // Section header with inline Test Latency & All Nodes shortcut
    ui.horizontal(|ui| {
        ui.set_width(width);
        ui.label(
            egui::RichText::new(format!("{} · {}", tr("Quick Node Switch"), group.name))
                .font(ui_font(12.0))
                .strong()
                .color(theme.secondary_label),
        );
        ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
            ui.spacing_mut().item_spacing.x = 6.0;
            if swift_button(
                ui,
                tr("All Nodes"),
                SwiftButtonStyle::Subtle,
                Some(SfIcon::ChevronRight),
                74.0,
                true,
                theme,
            ) {
                host.active_view = ClashViewTab::Proxies;
            }
            let testing = host.testing_group.as_deref() == Some(group.name.as_str());
            if swift_button(
                ui,
                if testing {
                    tr("Testing...")
                } else {
                    tr("Test Latency")
                },
                SwiftButtonStyle::Bordered,
                Some(SfIcon::Bolt),
                76.0,
                !testing,
                theme,
            ) {
                host.test_group_delay(group.name.clone());
            }
        });
    });
    ui.add_space(6.0);

    // Pick up to 8 representative nodes (always including the active node `group.now`)
    let mut picked: Vec<String> = Vec::with_capacity(8);
    if !group.now.is_empty() && group.all.iter().any(|n| n == &group.now) {
        picked.push(group.now.clone());
    }
    for name in &group.all {
        if picked.len() >= 8 {
            break;
        }
        if !picked.iter().any(|p| p == name) {
            picked.push(name.clone());
        }
    }

    let selectable = group.group_type.is_selectable();

    Frame::NONE
        .fill(theme.card_bg)
        .stroke(Stroke::new(1.0, theme.card_border))
        .corner_radius(CornerRadius::same(10))
        .inner_margin(Margin::same(12))
        .show(ui, |ui| {
            let grid_w = (width - 24.0).max(200.0);
            ui.set_width(grid_w);

            let gap = 8.0;
            let cols = if grid_w >= 680.0 {
                4
            } else if grid_w >= 460.0 {
                3
            } else {
                2
            };
            let card_w = ((grid_w - gap * (cols - 1) as f32) / cols as f32)
                .floor()
                .max(112.0);

            ui.spacing_mut().item_spacing.y = gap;
            for chunk in picked.chunks(cols) {
                ui.horizontal(|ui| {
                    ui.spacing_mut().item_spacing.x = gap;
                    for node_name in chunk {
                        render_quick_node_chip(ui, card_w, host, group, node_name, selectable, theme);
                    }
                });
            }
        });
}

fn render_quick_node_chip(
    ui: &mut Ui,
    card_w: f32,
    host: &mut ClashPanelHost,
    group: &ProxyGroup,
    node_name: &str,
    selectable: bool,
    theme: &XcodeTheme,
) {
    let is_selected = group.now == node_name;
    let is_testing = host.testing_nodes.contains(node_name);
    let delay_ms = host.proxies.nodes.get(node_name).and_then(|n| n.delay_ms);

    let (rect, _) = ui.allocate_exact_size(Vec2::new(card_w, 36.0), Sense::hover());

    let pill_w = 48.0;
    let pill_r = Rect::from_min_size(
        Pos2::new(rect.max.x - pill_w - 7.0, rect.center().y - 9.5),
        Vec2::new(pill_w, 19.0),
    );
    let pill_resp = ui
        .interact(
            pill_r,
            ui.scope_id().with(("ov_qnode_lat", &group.name, node_name)),
            Sense::click(),
        )
        .on_hover_cursor(CursorIcon::PointingHand)
        .on_hover_text(tr("Test Latency"));

    let card_resp = ui.interact(
        rect,
        ui.scope_id().with(("ov_qnode_card", &group.name, node_name)),
        if selectable {
            Sense::click()
        } else {
            Sense::hover()
        },
    );
    let card_resp = if selectable {
        card_resp.on_hover_cursor(CursorIcon::PointingHand)
    } else {
        card_resp
    };

    let p = ui.painter();
    let fill = if is_selected {
        theme.accent_soft
    } else if selectable && card_resp.hovered() && !pill_resp.hovered() {
        theme.hover_bg
    } else if theme.is_dark {
        Color32::from_rgb(0x1D, 0x1E, 0x23)
    } else {
        Color32::from_rgb(0xFA, 0xFA, 0xFC)
    };
    let stroke = if is_selected {
        Stroke::new(1.4, theme.accent)
    } else {
        Stroke::new(1.0, theme.hairline)
    };
    p.rect(rect, CornerRadius::same(7), fill, stroke, StrokeKind::Inside);

    let (lat_fg, lat_bg) = theme.latency_colors(delay_ms, false);
    p.rect_filled(pill_r, CornerRadius::same(5), lat_bg);
    if is_testing {
        paint_swift_spinner(ui, p, pill_r.center(), 4.6, theme.accent);
    } else {
        let txt = match delay_ms {
            Some(ms) => format!("{ms}ms"),
            None => "—".to_owned(),
        };
        let lg = p.layout_no_wrap(txt, mono_font(10.0), lat_fg);
        paint_galley_in_rect(p, pill_r, lg, lat_fg);
    }

    let text_left = if is_selected {
        p.circle_filled(Pos2::new(rect.min.x + 11.0, rect.center().y), 3.1, theme.accent);
        rect.min.x + 19.0
    } else {
        rect.min.x + 10.0
    };
    let clip = Rect::from_min_max(
        Pos2::new(text_left, rect.min.y),
        Pos2::new((pill_r.min.x - 5.0).max(text_left + 12.0), rect.max.y),
    );
    let tp = ui.painter_at(clip);
    let fg = if is_selected {
        theme.accent
    } else {
        theme.label
    };
    let ng = tp.layout_no_wrap(node_name.to_owned(), ui_font(12.0), fg);
    paint_centered_galley(&tp, text_left, rect.center().y, ng, fg);

    if pill_resp.clicked() {
        host.test_node_delay(node_name.to_owned());
    } else if selectable && card_resp.clicked() && !is_selected {
        host.selected_group = Some(group.name.clone());
        host.select_node(group.name.clone(), node_name.to_owned());
    }
}

fn render_instruments_traffic_card(
    ui: &mut Ui,
    width: f32,
    host: &ClashPanelHost,
    theme: &XcodeTheme,
) {
    let latest = host.traffic_history.back().copied().unwrap_or_default();
    let up_rate = format!("{}/s", format_bytes(latest.up_bytes_per_sec));
    let down_rate = format!("{}/s", format_bytes(latest.down_bytes_per_sec));
    let total_up = format_bytes(host.connections.upload_total);
    let total_down = format_bytes(host.connections.download_total);
    let sockets = host.connections.connections.len().to_string();

    Frame::NONE
        .fill(theme.card_bg)
        .stroke(Stroke::new(1.0, theme.card_border))
        .corner_radius(CornerRadius::same(10))
        .inner_margin(Margin::symmetric(16, 14))
        .show(ui, |ui| {
            let inner_w = (width - 32.0).max(200.0);
            ui.set_width(inner_w);

            let metrics: [(&str, String, Color32); 5] = [
                (tr("Download"), down_rate, theme.accent),
                (tr("Upload"), up_rate, theme.indigo),
                (tr("Total Download"), total_down, theme.label),
                (tr("Total Upload"), total_up, theme.label),
                (tr("Active Sockets"), sockets, theme.label),
            ];
            let col_w = inner_w / metrics.len() as f32;
            let (hdr_r, _) = ui.allocate_exact_size(Vec2::new(inner_w, 38.0), Sense::hover());
            for (idx, (lbl, val, col)) in metrics.iter().enumerate() {
                let x = hdr_r.min.x + idx as f32 * col_w;
                if idx > 0 {
                    ui.painter().line_segment(
                        [
                            Pos2::new(x - 8.0, hdr_r.min.y + 4.0),
                            Pos2::new(x - 8.0, hdr_r.max.y - 4.0),
                        ],
                        Stroke::new(1.0, theme.hairline),
                    );
                }
                let lg = ui
                    .painter()
                    .layout_no_wrap((*lbl).to_owned(), ui_font(11.0), theme.secondary_label);
                paint_centered_galley(
                    ui.painter(),
                    x,
                    hdr_r.min.y + 8.5,
                    lg,
                    theme.secondary_label,
                );
                let vg = ui
                    .painter()
                    .layout_no_wrap(val.clone(), mono_font(13.5), *col);
                paint_centered_galley(ui.painter(), x, hdr_r.min.y + 27.5, vg, *col);
            }

            ui.add_space(10.0);
            let (plot_r, _) = ui.allocate_exact_size(Vec2::new(inner_w, 96.0), Sense::hover());
            paint_instruments_chart(ui.painter(), plot_r, host, theme);
        });
}

fn paint_instruments_chart(
    painter: &egui::Painter,
    rect: Rect,
    host: &ClashPanelHost,
    theme: &XcodeTheme,
) {
    let chart_bg = if theme.is_dark {
        Color32::from_rgb(0x1B, 0x1C, 0x21)
    } else {
        Color32::from_rgb(0xF8, 0xF9, 0xFC)
    };
    painter.rect(
        rect,
        CornerRadius::same(7),
        chart_bg,
        Stroke::new(1.0, theme.hairline),
        StrokeKind::Inside,
    );

    let pad = rect.shrink2(Vec2::new(10.0, 10.0));
    if pad.width() < 20.0 || pad.height() < 20.0 {
        return;
    }

    for i in 1..4 {
        let y = pad.min.y + pad.height() * (i as f32 / 4.0);
        painter.line_segment(
            [Pos2::new(pad.min.x, y), Pos2::new(pad.max.x, y)],
            Stroke::new(1.0, alpha_tint(theme.hairline, 160)),
        );
    }

    let max_bps = host
        .traffic_history
        .iter()
        .map(|s| s.down_bytes_per_sec.max(s.up_bytes_per_sec))
        .max()
        .unwrap_or(0)
        .max(16 * 1024);

    let cap = 60usize;
    let len = host.traffic_history.len();
    let offset = cap.saturating_sub(len);

    let mut down_pts = Vec::with_capacity(cap);
    let mut up_pts = Vec::with_capacity(cap);

    for slot in 0..cap {
        let x = pad.min.x + (slot as f32 / (cap - 1) as f32) * pad.width();
        let sample = if slot < offset {
            clashcraft_core::TrafficSample::default()
        } else {
            host.traffic_history
                .get(slot - offset)
                .copied()
                .unwrap_or_default()
        };
        let dy = pad.max.y
            - ((sample.down_bytes_per_sec as f32 / max_bps as f32).clamp(0.0, 1.0) * pad.height());
        let uy = pad.max.y
            - ((sample.up_bytes_per_sec as f32 / max_bps as f32).clamp(0.0, 1.0) * pad.height());
        down_pts.push(Pos2::new(x, dy));
        up_pts.push(Pos2::new(x, uy));
    }

    let fill_col = alpha_tint(theme.accent, if theme.is_dark { 38 } else { 26 });
    for pair in down_pts.windows(2) {
        let p0 = pair[0];
        let p1 = pair[1];
        if p0.y < pad.max.y - 0.5 || p1.y < pad.max.y - 0.5 {
            painter.add(Shape::convex_polygon(
                vec![
                    p0,
                    p1,
                    Pos2::new(p1.x, pad.max.y),
                    Pos2::new(p0.x, pad.max.y),
                ],
                fill_col,
                Stroke::NONE,
            ));
        }
    }

    painter.add(Shape::line(down_pts, Stroke::new(1.8, theme.accent)));
    painter.add(Shape::line(up_pts, Stroke::new(1.5, theme.indigo)));

    let scale_lbl = format!("max {}/s", format_bytes(max_bps));
    let sg = painter.layout_no_wrap(scale_lbl, mono_font(10.0), theme.tertiary_label);
    paint_centered_galley(
        painter,
        pad.max.x - sg.size().x,
        pad.min.y + 5.0,
        sg,
        theme.tertiary_label,
    );
}
