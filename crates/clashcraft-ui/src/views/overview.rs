//! Minimalist `Overview` view (`01A/B/C`):
//! - First-run empty state: centered `460px` import subscription card.
//! - Active state: two 3-row grouped cards on top + spacious live throughput curve card below.

use clashcraft_core::ProxyMode;
use egui::{
    Align, Color32, CornerRadius, CursorIcon, Frame, Layout, Margin, Pos2, Rect, Sense, Shape,
    Stroke, StrokeKind, Ui, UiBuilder, Vec2,
};

use crate::fonts::{
    layout_ellipsis, mono_font, paint_centered_galley, sanitize_display_name, ui_font, ui_font_bold,
};
use crate::i18n::{format_bytes, format_quota, tr, tr_fmt};
use crate::icons::SfIcon;
use crate::session::{ClashPanelHost, ClashViewTab};
use crate::swift_kit::{
    SwiftButtonStyle, grouped_row_corners, paint_swift_progress_bar, swift_button,
    swift_grouped_card, swift_icon_btn, swift_segmented, swift_text_field, swift_toggle,
};
use crate::views::{FilePickTarget, trigger_async_file_pick};
use crate::xcode_theme::XcodeTheme;

const PAD: f32 = 24.0;
const CARD_GAP: f32 = 16.0;
const TOP_ROW_H: f32 = 45.0;

pub fn show_overview_view(ui: &mut Ui, host: &mut ClashPanelHost, theme: &XcodeTheme) {
    if host.profiles.is_empty() {
        show_onboarding_card(ui, host, theme);
        return;
    }

    let full = ui.max_rect();
    let inner = full.shrink(PAD);
    if inner.width() < 200.0 || inner.height() < 160.0 {
        return;
    }

    let top_h = TOP_ROW_H * 3.0;
    let col_w = ((inner.width() - CARD_GAP) * 0.5).max(200.0);

    // Left 3-row grouped card: System Proxy / TUN Mode / Routing Mode
    let left_r = Rect::from_min_size(inner.min, Vec2::new(col_w, top_h));
    ui.scope_builder(UiBuilder::new().max_rect(left_r), |ui| {
        swift_grouped_card(ui, col_w, theme, |ui, w| {
            let sys_on = host.is_system_proxy_active();
            let can_sys = host.is_core_running() || host.is_isolated();
            overview_control_row(ui, w, tr("System Proxy"), true, theme, |ui| {
                if swift_toggle(ui, "ov_sys_proxy", sys_on, can_sys, theme) {
                    host.toggle_system_proxy(!sys_on);
                }
            });

            let tun_on = host
                .live_tun_verified
                .unwrap_or(host.settings.tun_enabled)
                && (host.is_core_running() || host.is_isolated());
            overview_control_row(ui, w, tr("TUN Mode"), true, theme, |ui| {
                if swift_toggle(ui, "ov_tun_mode", tun_on, true, theme) {
                    host.toggle_tun(!tun_on);
                }
            });

            let modes = [tr("Rule"), tr("Global"), tr("Direct")];
            let cur_mode = match host.settings.mode {
                ProxyMode::Rule => 0,
                ProxyMode::Global => 1,
                ProxyMode::Direct => 2,
            };
            overview_control_row(ui, w, tr("Routing Mode"), false, theme, |ui| {
                if let Some(next) = swift_segmented(ui, "ov_mode_seg", &modes, cur_mode, 48.0, theme)
                {
                    let m = match next {
                        1 => ProxyMode::Global,
                        2 => ProxyMode::Direct,
                        _ => ProxyMode::Rule,
                    };
                    host.switch_mode(m);
                }
            });
        });
    });

    // Right 3-row grouped card: Current Node / Exit IP / Active Subscription Quota
    let right_r = Rect::from_min_size(
        Pos2::new(left_r.max.x + CARD_GAP, inner.min.y),
        Vec2::new(col_w, top_h),
    );
    ui.scope_builder(UiBuilder::new().max_rect(right_r), |ui| {
        swift_grouped_card(ui, col_w, theme, |ui, w| {
            // Row 1: Current Node (clickable -> Proxies; exact shared optical baseline + ellipsis truncation)
            let active_node = host.active_primary_node();
            let (r1, resp1) = ui.allocate_exact_size(Vec2::new(w, TOP_ROW_H), Sense::click());
            let resp1 = resp1.on_hover_cursor(CursorIcon::PointingHand);
            if resp1.hovered() {
                ui.painter().rect_filled(
                    r1.shrink(1.0),
                    grouped_row_corners(0, 3),
                    theme.table_alt_row,
                );
            }
            let lbl1 = ui.painter().layout_no_wrap(
                tr("Current Node").to_owned(),
                ui_font(13.0),
                theme.secondary_label,
            );
            let lbl1_end = r1.min.x + 16.0 + lbl1.size().x;
            paint_centered_galley(ui.painter(), r1.min.x + 16.0, r1.center().y, lbl1, theme.secondary_label);

            let mut right_edge = r1.max.x - 16.0;
            if let Some((ref raw_name, delay)) = active_node {
                if let Some(ms) = delay {
                    let dcol = theme.latency_text_color(Some(ms), false);
                    let dg = ui
                        .painter()
                        .layout_no_wrap(format!("{ms} ms"), mono_font(12.0), dcol);
                    right_edge -= dg.size().x;
                    paint_centered_galley(ui.painter(), right_edge, r1.center().y, dg, dcol);
                    right_edge -= 8.0;
                }
                let avail_name_w = (right_edge - (lbl1_end + 16.0)).max(40.0);
                let clean = sanitize_display_name(raw_name);
                let ng = layout_ellipsis(ui.painter(), clean, ui_font(13.0), theme.label, avail_name_w);
                paint_centered_galley(
                    ui.painter(),
                    right_edge - ng.size().x,
                    r1.center().y,
                    ng,
                    theme.label,
                );
            } else {
                let dg = ui
                    .painter()
                    .layout_no_wrap("—".to_owned(), ui_font(13.0), theme.tertiary_label);
                paint_centered_galley(
                    ui.painter(),
                    right_edge - dg.size().x,
                    r1.center().y,
                    dg,
                    theme.tertiary_label,
                );
            }
            paint_row_divider(ui, r1, theme);
            if resp1.clicked() {
                host.active_view = ClashViewTab::Proxies;
                if host.is_core_running() && host.proxies.groups.is_empty() {
                    host.refresh_proxies();
                }
            }

            // Row 2: Exit IP + refresh icon button aligned cleanly
            let (r2, _) = ui.allocate_exact_size(Vec2::new(w, TOP_ROW_H), Sense::hover());
            let lbl2 = ui.painter().layout_no_wrap(
                tr("Exit IP").to_owned(),
                ui_font(13.0),
                theme.secondary_label,
            );
            let lbl2_end = r2.min.x + 16.0 + lbl2.size().x;
            paint_centered_galley(ui.painter(), r2.min.x + 16.0, r2.center().y, lbl2, theme.secondary_label);

            let btn_rect = Rect::from_center_size(
                Pos2::new(r2.max.x - 16.0 - 11.0, r2.center().y),
                Vec2::splat(26.0),
            );
            let probing = host.exit_ip_probing;
            let mut btn_child = ui.new_child(UiBuilder::new().max_rect(btn_rect));
            if swift_icon_btn(
                &mut btn_child,
                "ov_probe_ip",
                SfIcon::Refresh,
                false,
                probing,
                !probing && host.is_core_running(),
                theme,
            ) {
                host.probe_exit_ip_now();
            }
            let ip_right = btn_rect.min.x - 4.0;
            let ip_max_w = (ip_right - (lbl2_end + 14.0)).max(40.0);
            let (ip_txt, ip_col) = if let Some(ref info) = host.exit_ip_info {
                let loc = if !info.city.is_empty() {
                    &info.city
                } else {
                    &info.country_code
                };
                if loc.is_empty() {
                    (info.ip.clone(), theme.label)
                } else {
                    (format!("{} · {loc}", info.ip), theme.label)
                }
            } else {
                ("—".to_owned(), theme.tertiary_label)
            };
            let ig = layout_ellipsis(ui.painter(), ip_txt, mono_font(12.0), ip_col, ip_max_w);
            paint_centered_galley(ui.painter(), ip_right - ig.size().x, r2.center().y, ig, ip_col);
            paint_row_divider(ui, r2, theme);

            // Row 3: Active subscription name + thin progress bar + compact quota
            let active_prof = host
                .settings
                .active_profile_id
                .as_deref()
                .and_then(|id| host.profiles.iter().find(|p| p.id == id))
                .or_else(|| host.profiles.first())
                .cloned();
            let (r3, _) = ui.allocate_exact_size(Vec2::new(w, TOP_ROW_H), Sense::hover());
            let mut q_left = r3.max.x - 16.0;
            if let Some(ref prof) = active_prof
                && let Some(ui_info) = prof.userinfo
                && ui_info.total > 0
            {
                let qtxt = format_quota(ui_info.used_bytes(), ui_info.total);
                let qg = ui.painter().layout_no_wrap(qtxt, mono_font(12.0), theme.label);
                q_left -= qg.size().x;
                paint_centered_galley(ui.painter(), q_left, r3.center().y, qg, theme.label);
                q_left -= 10.0;
                let bar_w = 60.0;
                let bar_r = Rect::from_min_size(
                    Pos2::new(q_left - bar_w, r3.center().y - 2.0),
                    Vec2::new(bar_w, 4.0),
                );
                paint_swift_progress_bar(ui, ui.painter(), bar_r, Some(ui_info.used_fraction()), theme);
                q_left = bar_r.min.x;
            } else {
                let lg = ui.painter().layout_no_wrap(
                    tr("Local file").to_owned(),
                    ui_font(12.0),
                    theme.tertiary_label,
                );
                q_left -= lg.size().x;
                paint_centered_galley(ui.painter(), q_left, r3.center().y, lg, theme.tertiary_label);
            }
            let prof_label = active_prof
                .as_ref()
                .map_or_else(|| tr("Subscriptions").to_owned(), |p| sanitize_display_name(&p.name));
            let name_max_w = (q_left - (r3.min.x + 16.0) - 12.0).max(40.0);
            let pg = layout_ellipsis(
                ui.painter(),
                prof_label,
                ui_font(13.0),
                theme.secondary_label,
                name_max_w,
            );
            paint_centered_galley(
                ui.painter(),
                r3.min.x + 16.0,
                r3.center().y,
                pg,
                theme.secondary_label,
            );
        });
    });

    // Bottom spacious live throughput chart card
    let chart_top = left_r.max.y + CARD_GAP;
    let chart_h = (inner.max.y - chart_top).max(160.0);
    let chart_card_r =
        Rect::from_min_size(Pos2::new(inner.min.x, chart_top), Vec2::new(inner.width(), chart_h));
    render_traffic_chart_card(ui, chart_card_r, host, theme);
}

fn paint_row_divider(ui: &Ui, rect: Rect, theme: &XcodeTheme) {
    ui.painter().line_segment(
        [
            Pos2::new(rect.min.x + 16.0, rect.max.y - 0.5),
            Pos2::new(rect.max.x, rect.max.y - 0.5),
        ],
        Stroke::new(1.0, theme.hairline),
    );
}

fn overview_control_row(
    ui: &mut Ui,
    width: f32,
    label: &str,
    has_divider: bool,
    theme: &XcodeTheme,
    control: impl FnOnce(&mut Ui),
) {
    let (rect, _) = ui.allocate_exact_size(Vec2::new(width, TOP_ROW_H), Sense::hover());

    let ctrl_r = Rect::from_min_max(
        Pos2::new(rect.min.x + 100.0, rect.min.y),
        Pos2::new(rect.max.x - 16.0, rect.max.y),
    );
    let mut child = ui.new_child(UiBuilder::new().max_rect(ctrl_r));
    child.with_layout(Layout::right_to_left(Align::Center), |ui| {
        ui.spacing_mut().item_spacing.x = 6.0;
        control(ui);
    });

    let g = ui
        .painter()
        .layout_no_wrap(label.to_owned(), ui_font(13.0), theme.label);
    paint_centered_galley(ui.painter(), rect.min.x + 16.0, rect.center().y, g, theme.label);

    if has_divider {
        paint_row_divider(ui, rect, theme);
    }
}

fn render_traffic_chart_card(
    ui: &mut Ui,
    rect: Rect,
    host: &ClashPanelHost,
    theme: &XcodeTheme,
) {
    let p = ui.painter();
    p.rect(
        rect,
        CornerRadius::same(10),
        theme.card_bg,
        Stroke::new(1.0, theme.card_border),
        StrokeKind::Inside,
    );

    let latest = host.traffic_history.back().copied().unwrap_or_default();
    let down_txt = format!("↓ {}/s", format_bytes(latest.down_bytes_per_sec));
    let up_txt = format!("↑ {}/s", format_bytes(latest.up_bytes_per_sec));

    // Top metadata line inside card (exact shared optical center Y)
    let meta_y = rect.min.y + 28.0;
    let mut x = rect.min.x + 20.0;
    p.circle_filled(Pos2::new(x + 4.0, meta_y), 3.6, theme.accent);
    x += 13.0;
    let dg = p.layout_no_wrap(down_txt, mono_font(14.5), theme.label);
    let dw = dg.size().x;
    paint_centered_galley(p, x, meta_y, dg, theme.label);
    x += dw + 22.0;

    p.circle_filled(Pos2::new(x + 4.0, meta_y), 3.6, theme.indigo);
    x += 13.0;
    let ug = p.layout_no_wrap(up_txt, mono_font(12.5), theme.secondary_label);
    paint_centered_galley(p, x, meta_y, ug, theme.secondary_label);

    // Right metadata: connections count & total traffic
    let total_bytes = host
        .connections
        .download_total
        .saturating_add(host.connections.upload_total);
    let conn_s = tr_fmt("{count} conns", &[("count", &host.connections.connections.len())]);
    let tot_s = tr_fmt("Total {size}", &[("size", &format_bytes(total_bytes))]);
    let right_txt = format!("{conn_s} · {tot_s}");
    let rg = p.layout_no_wrap(right_txt, mono_font(11.5), theme.tertiary_label);
    paint_centered_galley(
        p,
        rect.max.x - 20.0 - rg.size().x,
        meta_y,
        rg,
        theme.tertiary_label,
    );

    // Plot region
    let label_w = 60.0;
    let plot = Rect::from_min_max(
        Pos2::new(rect.min.x + 20.0, rect.min.y + 72.0),
        Pos2::new((rect.max.x - 20.0 - label_w).max(rect.min.x + 80.0), rect.max.y - 36.0),
    );
    if plot.height() < 40.0 || plot.width() < 60.0 {
        return;
    }

    let raw_peak = host
        .traffic_history
        .iter()
        .map(|s| s.down_bytes_per_sec.max(s.up_bytes_per_sec))
        .max()
        .unwrap_or(0);
    let nice_max = nice_bandwidth_ceil(raw_peak);

    let ticks = [
        (0.0, format!("{}/s", format_bytes(nice_max))),
        (0.5, format!("{}/s", format_bytes(nice_max / 2))),
        (1.0, "0".to_owned()),
    ];
    for (frac, lbl) in ticks {
        let y = plot.min.y + plot.height() * frac;
        p.line_segment(
            [Pos2::new(plot.min.x, y), Pos2::new(plot.max.x, y)],
            Stroke::new(1.0, theme.hairline),
        );
        let lg = p.layout_no_wrap(lbl, mono_font(10.5), theme.tertiary_label);
        paint_centered_galley(p, rect.max.x - 20.0 - lg.size().x, y, lg, theme.tertiary_label);
    }

    let n = host.traffic_history.len();
    if n < 2 {
        return;
    }

    let max_f = nice_max.max(1) as f32;
    let map_pt = |idx: usize, val: u64| -> Pos2 {
        let tx = idx as f32 / (n - 1) as f32;
        let ty = (val as f32 / max_f).clamp(0.0, 1.0);
        Pos2::new(plot.min.x + tx * plot.width(), plot.max.y - ty * plot.height())
    };

    let down_pts: Vec<Pos2> = host
        .traffic_history
        .iter()
        .enumerate()
        .map(|(i, s)| map_pt(i, s.down_bytes_per_sec))
        .collect();
    let up_pts: Vec<Pos2> = host
        .traffic_history
        .iter()
        .enumerate()
        .map(|(i, s)| map_pt(i, s.up_bytes_per_sec))
        .collect();

    let clip_p = ui.painter_at(plot.expand(2.0));
    clip_p.add(Shape::line(
        smooth_catmull_rom(&up_pts, plot.min.y, plot.max.y),
        Stroke::new(1.4, theme.indigo),
    ));
    clip_p.add(Shape::line(
        smooth_catmull_rom(&down_pts, plot.min.y, plot.max.y),
        Stroke::new(1.9, theme.accent),
    ));
}

fn nice_bandwidth_ceil(peak: u64) -> u64 {
    const KB: u64 = 1024;
    const MB: u64 = 1024 * 1024;
    let steps = [
        64 * KB,
        128 * KB,
        256 * KB,
        512 * KB,
        MB,
        2 * MB,
        5 * MB,
        10 * MB,
        20 * MB,
        30 * MB,
        50 * MB,
        100 * MB,
        200 * MB,
        500 * MB,
        1024 * MB,
    ];
    for s in steps {
        if peak <= (s * 4) / 5 {
            return s;
        }
    }
    peak.saturating_mul(5) / 4
}

fn smooth_catmull_rom(pts: &[Pos2], min_y: f32, max_y: f32) -> Vec<Pos2> {
    if pts.len() < 3 {
        return pts.to_vec();
    }
    let mut out = Vec::with_capacity(pts.len() * 4);
    for i in 0..pts.len() - 1 {
        let p0 = if i == 0 { pts[0] } else { pts[i - 1] };
        let p1 = pts[i];
        let p2 = pts[i + 1];
        let p3 = if i + 2 < pts.len() {
            pts[i + 2]
        } else {
            pts[pts.len() - 1]
        };
        for step in 0..4 {
            let t = step as f32 * 0.25;
            let t2 = t * t;
            let t3 = t2 * t;
            let x = 0.5
                * ((2.0 * p1.x)
                    + (-p0.x + p2.x) * t
                    + (2.0 * p0.x - 5.0 * p1.x + 4.0 * p2.x - p3.x) * t2
                    + (-p0.x + 3.0 * p1.x - 3.0 * p2.x + p3.x) * t3);
            let y = 0.5
                * ((2.0 * p1.y)
                    + (-p0.y + p2.y) * t
                    + (2.0 * p0.y - 5.0 * p1.y + 4.0 * p2.y - p3.y) * t2
                    + (-p0.y + 3.0 * p1.y - 3.0 * p2.y + p3.y) * t3);
            out.push(Pos2::new(x, y.clamp(min_y, max_y)));
        }
    }
    if let Some(&last) = pts.last() {
        out.push(last);
    }
    out
}

fn show_onboarding_card(ui: &mut Ui, host: &mut ClashPanelHost, theme: &XcodeTheme) {
    let full = ui.max_rect();
    let card_w = 460.0_f32.min(full.width() - 48.0).max(280.0);
    let card_h = 172.0;
    let card_r = Rect::from_center_size(full.center(), Vec2::new(card_w, card_h));

    ui.scope_builder(UiBuilder::new().max_rect(card_r), |ui| {
        Frame::NONE
            .fill(theme.card_bg)
            .stroke(Stroke::new(1.0, theme.card_border))
            .corner_radius(CornerRadius::same(12))
            .inner_margin(Margin::same(24))
            .show(ui, |ui| {
                let inner_w = card_w - 48.0;
                ui.set_width(inner_w);
                ui.label(
                    egui::RichText::new(tr("Import Subscription"))
                        .font(ui_font_bold(15.0))
                        .color(theme.label),
                );
                ui.add_space(16.0);

                let mut submit = false;
                ui.horizontal(|ui| {
                    ui.spacing_mut().item_spacing.x = 8.0;
                    let btn_w = 64.0;
                    let field_w = (inner_w - btn_w - 8.0).max(120.0);
                    let has_err = host.quick_sub_error.is_some();
                    let out = swift_text_field(
                        ui,
                        "onb_sub_url",
                        &mut host.quick_sub_url,
                        "https://...",
                        field_w,
                        has_err,
                        theme,
                    );
                    if out.changed {
                        host.quick_sub_error = None;
                    }
                    if out.submitted {
                        submit = true;
                    }
                    let can_go = !host.quick_sub_url.trim().is_empty();
                    if swift_button(
                        ui,
                        tr("Import"),
                        SwiftButtonStyle::Prominent,
                        None,
                        btn_w,
                        can_go,
                        theme,
                    ) {
                        submit = true;
                    }
                });
                if submit {
                    let url = host.quick_sub_url.trim().to_owned();
                    if !url.is_empty() {
                        host.quick_sub_error = None;
                        host.import_remote_profile(None, url);
                        host.quick_sub_url.clear();
                    }
                }

                ui.add_space(14.0);
                ui.horizontal(|ui| {
                    ui.spacing_mut().item_spacing.x = 8.0;
                    if swift_button(
                        ui,
                        tr("Paste from Clipboard"),
                        SwiftButtonStyle::Subtle,
                        None,
                        98.0,
                        true,
                        theme,
                    ) {
                        ui.ctx().send_viewport_cmd(egui::ViewportCommand::RequestPaste);
                    }
                    if swift_button(
                        ui,
                        tr("Choose Local File..."),
                        SwiftButtonStyle::Subtle,
                        None,
                        108.0,
                        true,
                        theme,
                    ) {
                        trigger_async_file_pick(ui.ctx(), FilePickTarget::LocalYaml);
                    }
                });

                let pasted = ui.input(|i| {
                    i.events.iter().find_map(|e| match e {
                        egui::Event::Paste(s) => Some(s.clone()),
                        _ => None,
                    })
                });
                if let Some(txt) = pasted {
                    let trimmed = txt.trim();
                    if !trimmed.is_empty() && host.quick_sub_url.trim().is_empty() {
                        host.quick_sub_url = trimmed.to_owned();
                    }
                }
            });
    });

    let _ = Color32::TRANSPARENT;
}
