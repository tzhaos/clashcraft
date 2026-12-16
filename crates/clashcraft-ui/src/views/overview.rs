//! Overview dashboard: SwiftUI `Form(.grouped)` cards + Xcode Instruments dual-series throughput chart.

use egui::{
    Align, Color32, CornerRadius, Frame, Layout, Margin, Pos2, Rect, Sense, Shape, Stroke,
    StrokeKind, Ui, Vec2,
};

use crate::fonts::{mono_font, paint_centered_galley, ui_font};
use crate::i18n::{format_bytes, format_unix_time, tr, tr_fmt};
use crate::icons::{SfIcon, paint_macos_nav_badge};
use crate::session::{ClashPanelHost, ClashViewTab};
use crate::swift_kit::{
    SwiftButtonStyle, paint_swift_progress_bar, swift_button, swift_form_row, swift_grouped_card,
    swift_section_header, swift_text_field, swift_toggle,
};
use crate::views::{FilePickTarget, active_profile_title, swift_detail_scroll, trigger_async_file_pick};
use crate::xcode_theme::{XcodeTheme, alpha_tint};

pub fn show_overview_view(ui: &mut Ui, host: &mut ClashPanelHost, theme: &XcodeTheme) {
    swift_detail_scroll(ui, "cc_overview_scroll", |ui, width| {
        if host.core_probe.is_none() {
            render_kernel_onboarding_card(ui, width, host, theme);
            ui.add_space(16.0);
        }

        // Top 2-column grid when width >= 620px, stacked otherwise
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

        ui.add_space(18.0);
        swift_section_header(ui, tr("Traffic & Throughput"), theme);
        render_instruments_traffic_card(ui, width, host, theme);

        ui.add_space(18.0);
        swift_section_header(ui, tr("Kernel & Gateway"), theme);
        render_gateway_card(ui, width, host, theme);
    });
}

fn render_kernel_onboarding_card(
    ui: &mut Ui,
    width: f32,
    host: &mut ClashPanelHost,
    theme: &XcodeTheme,
) {
    Frame::NONE
        .fill(theme.card_bg)
        .stroke(Stroke::new(1.0, alpha_tint(theme.accent, 90)))
        .corner_radius(CornerRadius::same(10))
        .inner_margin(Margin::same(16))
        .show(ui, |ui| {
            ui.set_width(width - 32.0);
            ui.horizontal(|ui| {
                let (br, _) = ui.allocate_exact_size(Vec2::splat(36.0), Sense::hover());
                paint_macos_nav_badge(ui.painter(), br, theme.accent, Color32::WHITE, SfIcon::Download);
                ui.add_space(6.0);
                ui.vertical(|ui| {
                    ui.label(
                        egui::RichText::new(tr("Mihomo Kernel Required"))
                            .font(ui_font(14.0))
                            .strong()
                            .color(theme.label),
                    );
                    ui.add_space(2.0);
                    ui.label(
                        egui::RichText::new(tr(
                            "Download the official Mihomo (Clash Meta) core automatically, or select an existing local mihomo.exe binary.",
                        ))
                        .font(ui_font(12.0))
                        .color(theme.secondary_label),
                    );
                });
            });

            if host.core_downloading {
                ui.add_space(12.0);
                let (bar_r, _) =
                    ui.allocate_exact_size(Vec2::new(ui.available_width(), 6.0), Sense::hover());
                paint_swift_progress_bar(ui, ui.painter(), bar_r, None, theme);
            }

            ui.add_space(12.0);
            ui.horizontal(|ui| {
                ui.spacing_mut().item_spacing.x = 8.0;
                let dl_lbl = if host.core_downloading {
                    tr("Downloading...")
                } else {
                    tr("Download Official Mihomo")
                };
                if swift_button(
                    ui,
                    dl_lbl,
                    SwiftButtonStyle::Prominent,
                    Some(SfIcon::Download),
                    178.0,
                    !host.core_downloading,
                    theme,
                ) {
                    host.download_official_core();
                }
                if swift_button(
                    ui,
                    tr("Import Local mihomo.exe..."),
                    SwiftButtonStyle::Bordered,
                    Some(SfIcon::Folder),
                    168.0,
                    !host.core_downloading,
                    theme,
                ) {
                    trigger_async_file_pick(ui.ctx(), FilePickTarget::CoreExe);
                }
            });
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
        let can_tun = host.is_elevated || host.is_isolated();
        let tun_sub = if can_tun {
            if tun_on && host.is_core_running() {
                tr("Virtual NIC active (Administrator)")
            } else {
                tr("Capture all TCP/UDP system traffic at L3 (requires Administrator)")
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
                    if swift_button(
                        ui,
                        tr("Manage Profiles"),
                        SwiftButtonStyle::Bordered,
                        None,
                        92.0,
                        true,
                        theme,
                    ) {
                        host.active_view = ClashViewTab::Profiles;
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
        .inner_margin(Margin::same(16))
        .show(ui, |ui| {
            let inner_w = (width - 32.0).max(200.0);
            ui.set_width(inner_w);

            // 5-column Xcode Instruments metric header
            let metrics: [(&str, String, Color32); 5] = [
                (tr("Download"), down_rate, theme.accent),
                (tr("Upload"), up_rate, theme.indigo),
                (tr("Total Download"), total_down, theme.label),
                (tr("Total Upload"), total_up, theme.label),
                (tr("Active Sockets"), sockets, theme.label),
            ];
            let col_w = inner_w / metrics.len() as f32;
            let (hdr_r, _) = ui.allocate_exact_size(Vec2::new(inner_w, 40.0), Sense::hover());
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
                    hdr_r.min.y + 9.0,
                    lg,
                    theme.secondary_label,
                );
                let vg = ui
                    .painter()
                    .layout_no_wrap(val.clone(), mono_font(13.5), *col);
                paint_centered_galley(ui.painter(), x, hdr_r.min.y + 28.5, vg, *col);
            }

            ui.add_space(10.0);
            let (plot_r, _) = ui.allocate_exact_size(Vec2::new(inner_w, 120.0), Sense::hover());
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

    // Horizontal reference hairlines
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

    // Soft area fill under Download curve (built from convex vertical strips so epaint draws cleanly)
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

    // Top-right peak scale caption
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

fn render_gateway_card(
    ui: &mut Ui,
    width: f32,
    host: &mut ClashPanelHost,
    theme: &XcodeTheme,
) {
    swift_grouped_card(ui, width, theme, |ui, w| {
        let port_sub = format!("127.0.0.1:{}", host.settings.mixed_port);
        swift_form_row(
            ui,
            w,
            tr("Mixed Port"),
            Some(&port_sub),
            true,
            theme,
            |ui| {
                let dirty = host.port_draft.trim() != host.settings.mixed_port.to_string();
                if dirty
                    && swift_button(
                        ui,
                        tr("Save & Apply"),
                        SwiftButtonStyle::Prominent,
                        None,
                        96.0,
                        true,
                        theme,
                    )
                {
                    host.apply_quick_settings();
                }
                let out = swift_text_field(
                    ui,
                    "ov_mixed_port",
                    &mut host.port_draft,
                    "7897",
                    84.0,
                    false,
                    theme,
                );
                if out.submitted {
                    host.apply_quick_settings();
                }
            },
        );

        let allow_lan = host.settings.allow_lan;
        swift_form_row(
            ui,
            w,
            tr("Allow LAN Connections"),
            Some(tr(
                "Share local mixed proxy port with phones and other LAN devices",
            )),
            true,
            theme,
            |ui| {
                if swift_toggle(ui, "ov_allow_lan", allow_lan, true, theme) {
                    host.settings.allow_lan = !allow_lan;
                    host.save_settings();
                    if host.is_core_running() {
                        host.apply_quick_settings();
                    }
                }
            },
        );

        let auto_core = host.settings.auto_start_core;
        swift_form_row(
            ui,
            w,
            tr("Auto-start Kernel on Launch"),
            Some(tr(
                "Start Mihomo proxy core automatically when ClashCraft opens",
            )),
            false,
            theme,
            |ui| {
                if swift_toggle(ui, "ov_auto_core", auto_core, true, theme) {
                    host.settings.auto_start_core = !auto_core;
                    host.save_settings();
                }
            },
        );
    });
}
