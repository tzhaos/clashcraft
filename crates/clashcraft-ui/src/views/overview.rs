//! Minimalist `Overview` view (`01A/B/C`):
//! - First-run empty state: centered `460px` import subscription card.
//! - Active state: two 3-row grouped cards on top + spacious live throughput curve card below.

use clashcraft_core::ProxyMode;
use egui::{
    Align, CornerRadius, CursorIcon, Frame, Layout, Margin, Pos2, Rect, Sense, Shape, Stroke,
    StrokeKind, Ui, UiBuilder, Vec2,
};

use crate::fonts::{mono_font, paint_centered_galley, ui_font};
use crate::i18n::{format_bytes, tr, tr_fmt};
use crate::icons::SfIcon;
use crate::session::{ClashPanelHost, ClashViewTab};
use crate::swift_kit::{
    SwiftButtonStyle, paint_swift_progress_bar, swift_button, swift_grouped_card, swift_icon_btn,
    swift_segmented, swift_text_field, swift_toggle,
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
            overview_kv_row(ui, w, tr("System Proxy"), false, true, theme, |ui| {
                if swift_toggle(ui, "ov_sys_proxy", sys_on, can_sys, theme) {
                    host.toggle_system_proxy(!sys_on);
                }
            });

            let tun_on = host
                .live_tun_verified
                .unwrap_or(host.settings.tun_enabled)
                && (host.is_core_running() || host.is_isolated());
            overview_kv_row(ui, w, tr("TUN Mode"), false, true, theme, |ui| {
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
            overview_kv_row(ui, w, tr("Routing Mode"), false, false, theme, |ui| {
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
            let active_node = host.active_primary_node();
            let node_clicked = overview_kv_row(ui, w, tr("Current Node"), true, true, theme, |ui| {
                if let Some((ref name, delay)) = active_node {
                    if let Some(ms) = delay {
                        let dcol = theme.latency_text_color(Some(ms), false);
                        ui.label(
                            egui::RichText::new(format!("{ms} ms"))
                                .font(mono_font(12.0))
                                .color(dcol),
                        );
                    }
                    ui.label(
                        egui::RichText::new(name)
                            .font(ui_font(13.0))
                            .color(theme.label),
                    );
                } else {
                    ui.label(
                        egui::RichText::new("—")
                            .font(ui_font(13.0))
                            .color(theme.tertiary_label),
                    );
                }
            });
            if node_clicked {
                host.active_view = ClashViewTab::Proxies;
                if host.is_core_running() && host.proxies.groups.is_empty() {
                    host.refresh_proxies();
                }
            }

            let exit_info = host.exit_ip_info.clone();
            let probing = host.exit_ip_probing;
            overview_kv_row(ui, w, tr("Exit IP"), true, true, theme, |ui| {
                if swift_icon_btn(
                    ui,
                    "ov_probe_ip",
                    SfIcon::Refresh,
                    false,
                    probing,
                    !probing && host.is_core_running(),
                    theme,
                ) {
                    host.probe_exit_ip_now();
                }
                let text = if let Some(ref info) = exit_info {
                    let loc = if !info.city.is_empty() {
                        &info.city
                    } else {
                        &info.country_code
                    };
                    if loc.is_empty() {
                        info.ip.clone()
                    } else {
                        format!("{}  ·  {loc}", info.ip)
                    }
                } else {
                    "—".to_owned()
                };
                let col = if exit_info.is_some() {
                    theme.label
                } else {
                    theme.tertiary_label
                };
                ui.label(egui::RichText::new(text).font(mono_font(12.0)).color(col));
            });

            let active_prof = host
                .settings
                .active_profile_id
                .as_deref()
                .and_then(|id| host.profiles.iter().find(|p| p.id == id))
                .or_else(|| host.profiles.first())
                .cloned();
            let prof_label = active_prof
                .as_ref()
                .map_or_else(|| tr("Subscriptions").to_owned(), |p| p.name.clone());
            overview_kv_row(ui, w, &prof_label, true, false, theme, |ui| {
                if let Some(ref prof) = active_prof
                    && let Some(ui_info) = prof.userinfo
                    && ui_info.total > 0
                {
                    let quota_txt = format!(
                        "{} / {}",
                        format_bytes(ui_info.used_bytes()),
                        format_bytes(ui_info.total)
                    );
                    ui.label(
                        egui::RichText::new(quota_txt)
                            .font(mono_font(12.0))
                            .color(theme.label),
                    );
                    ui.add_space(4.0);
                    let (bar_r, _) = ui.allocate_exact_size(Vec2::new(68.0, 12.0), Sense::hover());
                    paint_swift_progress_bar(
                        ui,
                        ui.painter(),
                        Rect::from_center_size(bar_r.center(), Vec2::new(68.0, 4.0)),
                        Some(ui_info.used_fraction()),
                        theme,
                    );
                } else {
                    ui.label(
                        egui::RichText::new(tr("Local file"))
                            .font(ui_font(12.0))
                            .color(theme.tertiary_label),
                    );
                }
            });
        });
    });

    // Bottom spacious live throughput chart card
    let chart_top = left_r.max.y + CARD_GAP;
    let chart_h = (inner.max.y - chart_top).max(160.0);
    let chart_card_r = Rect::from_min_size(Pos2::new(inner.min.x, chart_top), Vec2::new(inner.width(), chart_h));
    render_traffic_chart_card(ui, chart_card_r, host, theme);
}

fn overview_kv_row(
    ui: &mut Ui,
    width: f32,
    label: &str,
    muted_label: bool,
    has_divider: bool,
    theme: &XcodeTheme,
    control: impl FnOnce(&mut Ui),
) -> bool {
    let (rect, resp) = ui.allocate_exact_size(Vec2::new(width, TOP_ROW_H), Sense::click());

    let ctrl_r = Rect::from_min_max(
        Pos2::new(rect.min.x + 116.0, rect.min.y),
        Pos2::new(rect.max.x - 16.0, rect.max.y),
    );
    ui.scope_builder(UiBuilder::new().max_rect(ctrl_r), |ui| {
        ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
            ui.spacing_mut().item_spacing.x = 6.0;
            control(ui);
        });
    });

    let fg = if muted_label {
        theme.secondary_label
    } else {
        theme.label
    };
    let g = ui
        .painter()
        .layout_no_wrap(label.to_owned(), ui_font(13.0), fg);
    let clip = Rect::from_min_max(
        Pos2::new(rect.min.x + 16.0, rect.min.y),
        Pos2::new(rect.min.x + 124.0, rect.max.y),
    );
    let tp = ui.painter_at(clip);
    paint_centered_galley(&tp, rect.min.x + 16.0, rect.center().y, g, fg);

    if has_divider {
        ui.painter().line_segment(
            [
                Pos2::new(rect.min.x + 16.0, rect.max.y - 0.5),
                Pos2::new(rect.max.x, rect.max.y - 0.5),
            ],
            Stroke::new(1.0, theme.hairline),
        );
    }

    resp.clicked()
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

    // Top metadata line inside card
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
    let right_txt = format!("{conn_s}  ·  {tot_s}");
    let rg = p.layout_no_wrap(right_txt, mono_font(11.5), theme.tertiary_label);
    paint_centered_galley(
        p,
        rect.max.x - 20.0 - rg.size().x,
        meta_y,
        rg,
        theme.tertiary_label,
    );

    // Plot region
    let label_w = 64.0;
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

    // 3 horizontal gridlines (top / mid / 0) with right-aligned mono labels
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
                        .font(ui_font(15.0))
                        .strong()
                        .color(theme.label),
                );
                ui.add_space(16.0);

                let mut submit = false;
                ui.horizontal(|ui| {
                    ui.spacing_mut().item_spacing.x = 8.0;
                    let field_w = (inner_w - 72.0).max(120.0);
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
                        64.0,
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

                // Consume Paste event if user clicked "Paste from Clipboard"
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

    let _ = CursorIcon::Default;
}
