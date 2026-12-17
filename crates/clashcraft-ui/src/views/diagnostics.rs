//! Full-page **Network** view:
//! - Idle state displays live local snapshot + pending network checks without auto-probing.
//! - Running state streams individual check completions live with a 3-hop progress header.
//! - Finished state highlights root-cause layer, equal-height causes/suggestions, and grouped rows.

use clashcraft_core::{
    CheckStatus, CoreState, DiagnosisCategory, DiagnosisCheck, DiagnosisReport, ProxyMode,
    RepairAction,
};
use egui::{
    Color32, CornerRadius, Frame, Margin, Painter, Pos2, Rect, RichText, ScrollArea, Sense, Stroke,
    StrokeKind, Ui, Vec2,
};

use crate::fonts::{
    layout_ellipsis, mono_font, paint_centered_galley, sanitize_display_name, ui_font, ui_font_bold,
};
use crate::i18n::{tr, tr_dyn, tr_fmt};
use crate::icons::{SfIcon, paint_sf_icon};
use crate::session::ClashPanelHost;
use crate::swift_kit::{
    SwiftButtonStyle, grouped_row_corners, paint_swift_progress_bar, paint_swift_spinner,
    swift_button, swift_grouped_card,
};
use crate::xcode_theme::XcodeTheme;

const MAX_CONTENT_W: f32 = 860.0;
const ROW_H: f32 = 36.0;
const HOP_H: f32 = 56.0;
const HOP_GAP: f32 = 26.0;
const BASE_CHECK_COUNT: usize = 9;

#[derive(Clone, Copy, PartialEq, Eq)]
enum ItemVisualState {
    Idle,
    Running,
    Pass,
    Warn,
    Fail,
    Skipped,
}

impl From<CheckStatus> for ItemVisualState {
    fn from(st: CheckStatus) -> Self {
        match st {
            CheckStatus::Pass => Self::Pass,
            CheckStatus::Warn => Self::Warn,
            CheckStatus::Fail => Self::Fail,
            CheckStatus::Skipped => Self::Skipped,
        }
    }
}

struct RowDisplay {
    state: ItemVisualState,
    title: String,
    detail: String,
    detail_muted: bool,
    metric: String,
    metric_mono: bool,
    metric_color: Color32,
}

struct GroupDisplay {
    heading: String,
    summary: String,
    summary_color: Color32,
    rows: Vec<RowDisplay>,
}

struct HopDisplay {
    icon: SfIcon,
    title: String,
    state: ItemVisualState,
    badge: String,
    subtitle: String,
}

/// Filters repair actions shown in the Network page hero card to genuine local-environment fixes.
#[must_use]
pub fn visible_repairs(rep: &DiagnosisReport) -> Vec<RepairAction> {
    rep.repairs
        .iter()
        .filter(|a| {
            matches!(
                a,
                RepairAction::StartCore
                    | RepairAction::RepairSystemProxy
                    | RepairAction::SwitchModeRule
                    | RepairAction::DisableProxyTemporarily
            )
        })
        .cloned()
        .collect()
}

/// Renders the standalone **Network** page.
pub fn show_diagnostics_view(ui: &mut Ui, host: &mut ClashPanelHost, theme: &XcodeTheme) {
    let running = host.diagnosis_running;
    let report = if running {
        None
    } else {
        host.diagnosis_report.clone()
    };
    let live_checks = if running {
        host.diagnosis_live_checks.clone()
    } else {
        Vec::new()
    };

    let avail = ui.available_size();
    let card_w = (avail.x - 48.0).clamp(360.0, MAX_CONTENT_W);
    let side_pad = ((avail.x - card_w) * 0.5).max(24.0);

    let checks_ref: &[DiagnosisCheck] = if running {
        &live_checks
    } else if let Some(ref rep) = report {
        &rep.checks
    } else {
        &[]
    };

    let groups = build_groups(host, running, report.is_some(), checks_ref, theme);
    let hops = build_hops(host, running, report.is_some(), checks_ref);

    let mut pending_repair: Option<RepairAction> = None;

    ScrollArea::vertical()
        .id_salt("cc_network_scroll")
        .auto_shrink([false, false])
        .show(ui, |ui| {
            ui.add_space(18.0);
            ui.horizontal(|ui| {
                ui.spacing_mut().item_spacing.x = 0.0;
                ui.add_space(side_pad);
                ui.vertical(|ui| {
                    ui.set_width(card_w);
                    ui.spacing_mut().item_spacing.y = 0.0;

                    pending_repair = render_hero_card(
                        ui,
                        card_w,
                        running,
                        report.as_ref(),
                        &live_checks,
                        &hops,
                        theme,
                    );

                    if let Some(ref rep) = report
                        && (!rep.hypotheses.is_empty() || !rep.suggestions.is_empty())
                    {
                        ui.add_space(14.0);
                        render_analysis_split_card(ui, card_w, rep, theme);
                    }

                    for (g_idx, grp) in groups.iter().enumerate() {
                        ui.add_space(if g_idx == 0 { 14.0 } else { 12.0 });
                        render_group_block(ui, card_w, grp, theme);
                    }

                    ui.add_space(20.0);
                });
            });
        });

    if let Some(action) = pending_repair {
        host.apply_repair_action(action);
    }
}

fn find_check<'a>(checks: &'a [DiagnosisCheck], id: &str) -> Option<&'a DiagnosisCheck> {
    checks.iter().find(|c| c.id == id)
}

fn build_groups(
    host: &ClashPanelHost,
    running: bool,
    has_report: bool,
    checks: &[DiagnosisCheck],
    theme: &XcodeTheme,
) -> Vec<GroupDisplay> {
    let mut local_rows = vec![
        row_for_slot(host, "core", "Core & Local Port", running, has_report, checks, theme),
        row_for_slot(
            host,
            "system_proxy",
            "System Proxy & Route",
            running,
            has_report,
            checks,
            theme,
        ),
        row_for_slot(host, "clock_skew", "System Clock", running, has_report, checks, theme),
    ];

    let mut net_rows = vec![
        row_for_slot(host, "dns", "DNS Resolution", running, has_report, checks, theme),
        row_for_slot(
            host,
            "captive_portal",
            "Captive Portal",
            running,
            has_report,
            checks,
            theme,
        ),
        row_for_slot(
            host,
            "direct_https",
            "Direct Internet",
            running,
            has_report,
            checks,
            theme,
        ),
    ];
    if let Some(tcp) = find_check(checks, "port_contrast") {
        net_rows.push(row_from_check(tcp, theme));
    }

    let mut sub_rows = vec![
        row_for_slot(
            host,
            "subscription",
            "Active Subscription",
            running,
            has_report,
            checks,
            theme,
        ),
        row_for_slot(host, "current_node", "Current Node", running, has_report, checks, theme),
        row_for_slot(
            host,
            "sample_nodes",
            "Other Nodes (Sample)",
            running,
            has_report,
            checks,
            theme,
        ),
    ];

    // If current_node was flagged as REJECT under "local" layer, keep it visible under Subscription & Nodes
    // (already matched by id "current_node" above). Keep local_rows stable at 3 rows.
    let _ = (&mut local_rows, &mut sub_rows);

    vec![
        make_group_display(tr("Local Settings"), local_rows, running, has_report, theme),
        make_group_display(tr("Current Network"), net_rows, running, has_report, theme),
        make_group_display(tr("Subscription & Nodes"), sub_rows, running, has_report, theme),
    ]
}

fn make_group_display(
    heading: &str,
    rows: Vec<RowDisplay>,
    running: bool,
    has_report: bool,
    theme: &XcodeTheme,
) -> GroupDisplay {
    let total = rows.len();
    let (summary, summary_color) = if !running && !has_report {
        (
            tr_fmt("{n} checks", &[("n", &total.to_string())]),
            theme.tertiary_label,
        )
    } else if running {
        let done = rows
            .iter()
            .filter(|r| !matches!(r.state, ItemVisualState::Running | ItemVisualState::Idle))
            .count();
        if done < total {
            (
                tr_fmt(
                    "Checking {done}/{total}",
                    &[("done", &done.to_string()), ("total", &total.to_string())],
                ),
                theme.accent,
            )
        } else {
            summarize_completed_rows(&rows, theme)
        }
    } else {
        summarize_completed_rows(&rows, theme)
    };
    GroupDisplay {
        heading: heading.to_owned(),
        summary,
        summary_color,
        rows,
    }
}

fn summarize_completed_rows(rows: &[RowDisplay], theme: &XcodeTheme) -> (String, Color32) {
    let fails = rows
        .iter()
        .filter(|r| r.state == ItemVisualState::Fail)
        .count();
    if fails > 0 {
        return (
            tr_fmt("{n} issues", &[("n", &fails.to_string())]),
            theme.danger_text,
        );
    }
    let warns = rows
        .iter()
        .filter(|r| r.state == ItemVisualState::Warn)
        .count();
    if warns > 0 {
        return (
            tr_fmt("{n} issues", &[("n", &warns.to_string())]),
            theme.warn_text,
        );
    }
    let passed = rows
        .iter()
        .filter(|r| r.state == ItemVisualState::Pass)
        .count();
    let active = rows
        .iter()
        .filter(|r| r.state != ItemVisualState::Skipped)
        .count();
    if active == 0 {
        (tr("Skipped").to_owned(), theme.tertiary_label)
    } else {
        (
            tr_fmt(
                "{ok}/{total} passed",
                &[("ok", &passed.to_string()), ("total", &active.to_string())],
            ),
            theme.ok_text,
        )
    }
}

fn row_for_slot(
    host: &ClashPanelHost,
    id: &str,
    title_key: &'static str,
    running: bool,
    has_report: bool,
    checks: &[DiagnosisCheck],
    theme: &XcodeTheme,
) -> RowDisplay {
    if let Some(chk) = find_check(checks, id) {
        return row_from_check(chk, theme);
    }
    if running {
        let detail = match id {
            "subscription" => tr("Checking status...").to_owned(),
            "current_node" => host
                .active_primary_node()
                .map_or_else(|| tr("Probing...").to_owned(), |(n, _)| sanitize_display_name(&n)),
            "sample_nodes" => tr("Sampling nodes...").to_owned(),
            _ => tr("Probing...").to_owned(),
        };
        return RowDisplay {
            state: ItemVisualState::Running,
            title: tr(title_key).to_owned(),
            detail,
            detail_muted: id != "current_node",
            metric: String::new(),
            metric_mono: false,
            metric_color: theme.tertiary_label,
        };
    }
    if has_report {
        return RowDisplay {
            state: ItemVisualState::Skipped,
            title: tr(title_key).to_owned(),
            detail: tr("Skipped").to_owned(),
            detail_muted: true,
            metric: tr("Skipped").to_owned(),
            metric_mono: false,
            metric_color: theme.tertiary_label,
        };
    }
    idle_row(host, id, title_key, theme)
}

fn idle_row(
    host: &ClashPanelHost,
    id: &str,
    title_key: &'static str,
    theme: &XcodeTheme,
) -> RowDisplay {
    let title = tr(title_key).to_owned();
    let dash = "—".to_owned();
    match id {
        "core" => {
            let detail = match &host.core_state {
                CoreState::Running { .. } => {
                    format!("{} · 127.0.0.1:{}", tr("Running"), host.settings.mixed_port)
                }
                CoreState::Starting => tr("Starting").to_owned(),
                _ => tr("Stopped").to_owned(),
            };
            RowDisplay {
                state: ItemVisualState::Idle,
                title,
                detail,
                detail_muted: false,
                metric: dash,
                metric_mono: true,
                metric_color: theme.tertiary_label,
            }
        }
        "system_proxy" => {
            let mode = mode_label(host.settings.mode);
            let route = route_status_label(host);
            RowDisplay {
                state: ItemVisualState::Idle,
                title,
                detail: format!("{mode} · {route}"),
                detail_muted: false,
                metric: dash,
                metric_mono: true,
                metric_color: theme.tertiary_label,
            }
        }
        "subscription" => {
            let detail = active_profile_entry(host).map_or_else(
                || tr("No active subscription").to_owned(),
                |p| {
                    let nodes = tr_fmt("{n} nodes", &[("n", &p.node_count.to_string())]);
                    format!("{} · {nodes}", sanitize_display_name(&p.name))
                },
            );
            RowDisplay {
                state: ItemVisualState::Idle,
                title,
                detail,
                detail_muted: active_profile_entry(host).is_none(),
                metric: dash,
                metric_mono: true,
                metric_color: theme.tertiary_label,
            }
        }
        "current_node" => {
            let (detail, metric, muted) = match host.active_primary_node() {
                Some((name, delay)) => {
                    let m = delay.map_or_else(|| "—".to_owned(), |ms| format!("{ms} ms"));
                    (sanitize_display_name(&name), m, false)
                }
                None => (tr("No active node").to_owned(), dash, true),
            };
            RowDisplay {
                state: ItemVisualState::Idle,
                title,
                detail,
                detail_muted: muted,
                metric,
                metric_mono: true,
                metric_color: theme.tertiary_label,
            }
        }
        "sample_nodes" => {
            let count = host
                .primary_group()
                .map_or(6, |g| g.all.len().saturating_sub(1).clamp(1, 6));
            RowDisplay {
                state: ItemVisualState::Idle,
                title,
                detail: tr_fmt("Will sample {n} nodes", &[("n", &count.to_string())]),
                detail_muted: false,
                metric: dash,
                metric_mono: true,
                metric_color: theme.tertiary_label,
            }
        }
        _ => RowDisplay {
            state: ItemVisualState::Idle,
            title,
            detail: tr("Pending").to_owned(),
            detail_muted: true,
            metric: String::new(),
            metric_mono: false,
            metric_color: theme.tertiary_label,
        },
    }
}

fn row_from_check(chk: &DiagnosisCheck, theme: &XcodeTheme) -> RowDisplay {
    let state = ItemVisualState::from(chk.status);
    let (metric, metric_mono, metric_color) = if let Some(ms) = chk.latency_ms {
        let col = match chk.status {
            CheckStatus::Fail => theme.danger_text,
            CheckStatus::Warn => theme.warn_text,
            CheckStatus::Skipped => theme.tertiary_label,
            CheckStatus::Pass => theme.latency_text_color(Some(ms), false),
        };
        (format!("{ms} ms"), true, col)
    } else {
        match chk.status {
            CheckStatus::Pass => (tr("OK").to_owned(), false, theme.ok_text),
            CheckStatus::Warn => (tr("Warn").to_owned(), false, theme.warn_text),
            CheckStatus::Fail => {
                let lbl = if chk.detail.contains("Timeout") {
                    tr("Timeout")
                } else {
                    tr("Failed")
                };
                (lbl.to_owned(), false, theme.danger_text)
            }
            CheckStatus::Skipped => (tr("Skipped").to_owned(), false, theme.tertiary_label),
        }
    };

    RowDisplay {
        state,
        title: tr_dyn(&chk.title_key).to_owned(),
        detail: localize_check_detail(&chk.detail),
        detail_muted: chk.status == CheckStatus::Skipped,
        metric,
        metric_mono,
        metric_color,
    }
}

fn localize_check_detail(raw: &str) -> String {
    match raw {
        "None" => tr("None").to_owned(),
        "Off" => tr("System Proxy Off").to_owned(),
        "Stopped" | "Core stopped" => tr("Stopped").to_owned(),
        "Skipped" => tr("Skipped").to_owned(),
        other => sanitize_display_name(other),
    }
}

fn build_hops(
    host: &ClashPanelHost,
    running: bool,
    has_report: bool,
    checks: &[DiagnosisCheck],
) -> [HopDisplay; 3] {
    let local_ids = ["core", "system_proxy", "clock_skew"];
    let net_ids = ["dns", "captive_portal", "direct_https"];
    let sub_ids = ["subscription", "current_node", "sample_nodes"];

    let local_sub = format!(
        ":{} · {} · {}",
        host.settings.mixed_port,
        mode_label(host.settings.mode),
        route_short_label(host),
    );
    let net_sub = if running && find_check(checks, "direct_https").is_none() {
        tr("Probing direct internet...").to_owned()
    } else if let Some(cap) = find_check(checks, "captive_portal")
        && cap.status == CheckStatus::Fail
    {
        sanitize_display_name(&cap.detail)
    } else if let Some(d) = find_check(checks, "direct_https") {
        match d.latency_ms {
            Some(ms) => format!("{} · {ms} ms", d.detail),
            None => localize_check_detail(&d.detail),
        }
    } else {
        tr("DNS · Portal · Direct").to_owned()
    };
    let sub_sub = if running && find_check(checks, "sample_nodes").is_none() {
        tr("Sampling nodes...").to_owned()
    } else if let Some(cur) = find_check(checks, "current_node") {
        match cur.latency_ms {
            Some(ms) => format!("{} · {ms} ms", sanitize_display_name(&cur.detail)),
            None => localize_check_detail(&cur.detail),
        }
    } else {
        host.active_primary_node().map_or_else(
            || tr("No active node").to_owned(),
            |(n, _)| sanitize_display_name(&n),
        )
    };

    [
        build_one_hop(
            SfIcon::Gear,
            tr("Local Settings"),
            &local_ids,
            local_sub,
            running,
            has_report,
            checks,
        ),
        build_one_hop(
            SfIcon::Network,
            tr("Current Network"),
            &net_ids,
            net_sub,
            running,
            has_report,
            checks,
        ),
        build_one_hop(
            SfIcon::Layers,
            tr("Subscription & Nodes"),
            &sub_ids,
            sub_sub,
            running,
            has_report,
            checks,
        ),
    ]
}

fn build_one_hop(
    icon: SfIcon,
    title: &str,
    ids: &[&str],
    subtitle: String,
    running: bool,
    has_report: bool,
    checks: &[DiagnosisCheck],
) -> HopDisplay {
    let found: Vec<&DiagnosisCheck> = ids.iter().filter_map(|id| find_check(checks, id)).collect();
    if !running && !has_report {
        return HopDisplay {
            icon,
            title: title.to_owned(),
            state: ItemVisualState::Idle,
            badge: tr_fmt("{n} checks", &[("n", &ids.len().to_string())]),
            subtitle,
        };
    }

    let fails = found.iter().filter(|c| c.status == CheckStatus::Fail).count();
    let warns = found.iter().filter(|c| c.status == CheckStatus::Warn).count();
    let passed = found.iter().filter(|c| c.status == CheckStatus::Pass).count();
    let non_skip = found
        .iter()
        .filter(|c| c.status != CheckStatus::Skipped)
        .count();

    let (state, badge) = if running && found.len() < ids.len() {
        let st = if fails > 0 {
            ItemVisualState::Fail
        } else {
            ItemVisualState::Running
        };
        (st, format!("{}/{}", found.len(), ids.len()))
    } else if fails > 0 {
        (
            ItemVisualState::Fail,
            tr_fmt("{n} issues", &[("n", &fails.to_string())]),
        )
    } else if warns > 0 {
        (
            ItemVisualState::Warn,
            tr_fmt("{n} issues", &[("n", &warns.to_string())]),
        )
    } else if non_skip == 0 {
        (ItemVisualState::Skipped, tr("Skipped").to_owned())
    } else {
        (ItemVisualState::Pass, format!("{passed}/{non_skip}"))
    };

    HopDisplay {
        icon,
        title: title.to_owned(),
        state,
        badge,
        subtitle,
    }
}

fn render_hero_card(
    ui: &mut Ui,
    w: f32,
    running: bool,
    report: Option<&DiagnosisReport>,
    live_checks: &[DiagnosisCheck],
    hops: &[HopDisplay; 3],
    theme: &XcodeTheme,
) -> Option<RepairAction> {
    let mut chosen_repair = None;
    let repairs = report.map(visible_repairs).unwrap_or_default();

    Frame::NONE
        .fill(theme.card_bg)
        .corner_radius(CornerRadius::same(10))
        .stroke(Stroke::new(1.0, theme.card_border))
        .inner_margin(Margin::symmetric(18, 14))
        .show(ui, |ui| {
            let iw = (w - 36.0).max(200.0);
            ui.set_width(iw);
            ui.spacing_mut().item_spacing.y = 0.0;

            render_hero_header_row(ui, iw, running, report, live_checks, theme);
            ui.add_space(12.0);
            render_hop_chain(ui, iw, hops, theme);

            if !repairs.is_empty() {
                ui.add_space(14.0);
                let (div_r, _) = ui.allocate_exact_size(Vec2::new(iw, 1.0), Sense::hover());
                ui.painter().line_segment(
                    [
                        Pos2::new(div_r.min.x, div_r.center().y),
                        Pos2::new(div_r.max.x, div_r.center().y),
                    ],
                    Stroke::new(1.0, theme.hairline),
                );
                ui.add_space(12.0);
                ui.horizontal_wrapped(|ui| {
                    ui.spacing_mut().item_spacing = Vec2::new(8.0, 6.0);
                    for (idx, action) in repairs.iter().enumerate() {
                        let style = if idx == 0 {
                            SwiftButtonStyle::Prominent
                        } else {
                            SwiftButtonStyle::Bordered
                        };
                        let lbl = repair_button_label(action);
                        if swift_button(ui, &lbl, style, None, 86.0, true, theme) {
                            chosen_repair = Some(action.clone());
                        }
                    }
                });
            }
        });

    chosen_repair
}

fn render_hero_header_row(
    ui: &mut Ui,
    iw: f32,
    running: bool,
    report: Option<&DiagnosisReport>,
    live_checks: &[DiagnosisCheck],
    theme: &XcodeTheme,
) {
    let (row, _) = ui.allocate_exact_size(Vec2::new(iw, 24.0), Sense::hover());
    let cy = row.center().y;
    let p = ui.painter();

    let (status_vis, title, pill_text, pill_bg, pill_fg, pill_dot, conf_txt) = if running {
        let done = live_checks.len().min(BASE_CHECK_COUNT);
        (
            ItemVisualState::Running,
            tr("Checking network path").to_owned(),
            format!("{done} / {BASE_CHECK_COUNT}"),
            theme.accent_soft,
            theme.accent,
            None,
            None,
        )
    } else if let Some(rep) = report {
        let (dot, fg, bg) = category_colors(rep.category, theme);
        let vis = match rep.category {
            DiagnosisCategory::Healthy => ItemVisualState::Pass,
            DiagnosisCategory::HighLatency | DiagnosisCategory::Inconclusive => {
                ItemVisualState::Warn
            }
            DiagnosisCategory::LocalConfig
            | DiagnosisCategory::LocalNetwork
            | DiagnosisCategory::SubscriptionService => ItemVisualState::Fail,
        };
        (
            vis,
            tr_dyn(&rep.summary_key).to_owned(),
            tr(rep.category.label_key()).to_owned(),
            bg,
            fg,
            Some(dot),
            Some(tr(rep.confidence.label_key()).to_owned()),
        )
    } else {
        (
            ItemVisualState::Idle,
            tr("Link Ready").to_owned(),
            tr_fmt("{n} pending", &[("n", &BASE_CHECK_COUNT.to_string())]),
            theme.subtle_bg,
            theme.secondary_label,
            None,
            None,
        )
    };

    paint_status_glyph(ui, p, Pos2::new(row.min.x + 8.0, cy), status_vis, 8.0, theme);

    // Reserve right slot first so long titles truncate cleanly with ellipsis
    let mut right_edge = row.max.x;
    if running {
        let bar_w = 112.0;
        let bar_r = Rect::from_min_size(Pos2::new(right_edge - bar_w, cy - 2.0), Vec2::new(bar_w, 4.0));
        let frac = (live_checks.len() as f32 / BASE_CHECK_COUNT as f32).clamp(0.08, 0.96);
        paint_swift_progress_bar(ui, p, bar_r, Some(frac), theme);
        right_edge = bar_r.min.x - 14.0;
    } else if let Some(rep) = report {
        let elapsed = if rep.elapsed_ms >= 1000 {
            format!("{:.1} s", rep.elapsed_ms as f32 / 1000.0)
        } else {
            format!("{} ms", rep.elapsed_ms)
        };
        let eg = p.layout_no_wrap(elapsed, mono_font(12.0), theme.tertiary_label);
        right_edge -= eg.size().x;
        paint_centered_galley(p, right_edge, cy, eg, theme.tertiary_label);
        right_edge -= 14.0;
    } else {
        let ng = p.layout_no_wrap(tr("Not tested").to_owned(), ui_font(12.0), theme.tertiary_label);
        right_edge -= ng.size().x;
        paint_centered_galley(p, right_edge, cy, ng, theme.tertiary_label);
        right_edge -= 14.0;
    }

    // Measure pill & optional confidence label to compute remaining title budget
    let pill_g = p.layout_no_wrap(pill_text, ui_font_bold(11.5), pill_fg);
    let pill_pad_l = if pill_dot.is_some() { 16.0 } else { 9.0 };
    let pill_w = pill_g.size().x + pill_pad_l + 9.0;
    let conf_g = conf_txt.map(|c| p.layout_no_wrap(c, ui_font(12.0), theme.tertiary_label));
    let trailing_w = 10.0 + pill_w + conf_g.as_ref().map_or(0.0, |g| 10.0 + g.size().x);

    let title_x = row.min.x + 24.0;
    let title_max_w = (right_edge - title_x - trailing_w).max(80.0);
    let title_g = layout_ellipsis(p, title, ui_font_bold(14.5), theme.label, title_max_w);
    let title_end = title_x + title_g.size().x;
    paint_centered_galley(p, title_x, cy, title_g, theme.label);

    let pill_r = Rect::from_min_size(Pos2::new(title_end + 10.0, cy - 10.0), Vec2::new(pill_w, 20.0));
    p.rect_filled(pill_r, CornerRadius::same(10), pill_bg);
    if let Some(dot) = pill_dot {
        p.circle_filled(Pos2::new(pill_r.min.x + 8.5, cy), 2.75, dot);
    }
    paint_centered_galley(p, pill_r.min.x + pill_pad_l, cy, pill_g, pill_fg);

    if let Some(cg) = conf_g {
        paint_centered_galley(p, pill_r.max.x + 10.0, cy, cg, theme.tertiary_label);
    }
}

fn render_hop_chain(ui: &mut Ui, iw: f32, hops: &[HopDisplay; 3], theme: &XcodeTheme) {
    let (chain_r, _) = ui.allocate_exact_size(Vec2::new(iw, HOP_H), Sense::hover());
    let hop_w = ((iw - HOP_GAP * 2.0) / 3.0).max(96.0);
    let p = ui.painter();

    for (idx, hop) in hops.iter().enumerate() {
        let x0 = chain_r.min.x + idx as f32 * (hop_w + HOP_GAP);
        let tile = Rect::from_min_size(Pos2::new(x0, chain_r.min.y), Vec2::new(hop_w, HOP_H));
        paint_hop_tile(p, tile, hop, theme);

        if idx < 2 {
            let next_st = hops[idx + 1].state;
            let conn_st = connector_state(hop.state, next_st);
            let ax0 = tile.max.x + 4.0;
            let ax1 = tile.max.x + HOP_GAP - 4.0;
            paint_hop_connector(p, ax0, ax1, tile.center().y, conn_st, theme);
        }
    }
}

fn connector_state(left: ItemVisualState, right: ItemVisualState) -> ItemVisualState {
    if left == ItemVisualState::Fail || right == ItemVisualState::Fail {
        ItemVisualState::Fail
    } else if left == ItemVisualState::Warn || right == ItemVisualState::Warn {
        ItemVisualState::Warn
    } else if left == ItemVisualState::Pass && right == ItemVisualState::Pass {
        ItemVisualState::Pass
    } else if left == ItemVisualState::Running || right == ItemVisualState::Running {
        ItemVisualState::Running
    } else {
        ItemVisualState::Idle
    }
}

fn paint_hop_tile(p: &Painter, tile: Rect, hop: &HopDisplay, theme: &XcodeTheme) {
    let (bg, bd, badge_col, icon_col) = match hop.state {
        ItemVisualState::Fail => (
            danger_row_bg(theme),
            theme.red.gamma_multiply(0.45),
            theme.danger_text,
            theme.danger_text,
        ),
        ItemVisualState::Warn => (
            theme.orange.gamma_multiply(if theme.is_dark { 0.12 } else { 0.08 }),
            theme.orange.gamma_multiply(0.45),
            theme.warn_text,
            theme.warn_text,
        ),
        ItemVisualState::Pass => (
            theme.well_bg,
            theme.hairline,
            theme.ok_text,
            theme.secondary_label,
        ),
        ItemVisualState::Running => (
            theme.well_bg,
            theme.accent.gamma_multiply(0.55),
            theme.accent,
            theme.secondary_label,
        ),
        ItemVisualState::Idle | ItemVisualState::Skipped => (
            theme.well_bg,
            theme.hairline,
            theme.tertiary_label,
            theme.secondary_label,
        ),
    };

    p.rect(
        tile,
        CornerRadius::same(8),
        bg,
        Stroke::new(1.0, bd),
        StrokeKind::Inside,
    );

    let top_y = tile.min.y + 18.0;
    paint_sf_icon(
        p,
        Rect::from_center_size(Pos2::new(tile.min.x + 18.0, top_y), Vec2::splat(13.5)),
        hop.icon,
        icon_col,
    );

    let badge_font = if hop.badge.is_ascii() {
        mono_font(11.5)
    } else {
        ui_font_bold(11.5)
    };
    let bg_gal = p.layout_no_wrap(hop.badge.clone(), badge_font, badge_col);
    let badge_x = tile.max.x - 12.0 - bg_gal.size().x;
    paint_centered_galley(p, badge_x, top_y, bg_gal, badge_col);

    let title_x = tile.min.x + 30.0;
    let title_max = (badge_x - title_x - 8.0).max(36.0);
    let tg = layout_ellipsis(p, hop.title.clone(), ui_font_bold(12.5), theme.label, title_max);
    paint_centered_galley(p, title_x, top_y, tg, theme.label);

    let sub_col = if hop.state == ItemVisualState::Skipped {
        theme.tertiary_label
    } else {
        theme.secondary_label
    };
    let sub_max = (tile.width() - 24.0).max(40.0);
    let sg = layout_ellipsis(p, hop.subtitle.clone(), ui_font(11.5), sub_col, sub_max);
    paint_centered_galley(p, tile.min.x + 12.0, tile.min.y + 39.0, sg, sub_col);
}

fn paint_hop_connector(
    p: &Painter,
    x0: f32,
    x1: f32,
    cy: f32,
    st: ItemVisualState,
    theme: &XcodeTheme,
) {
    let (col, dashed) = match st {
        ItemVisualState::Pass => (theme.green, false),
        ItemVisualState::Fail => (theme.red, false),
        ItemVisualState::Warn => (theme.orange, false),
        ItemVisualState::Running => (theme.accent, true),
        ItemVisualState::Idle | ItemVisualState::Skipped => (theme.hairline, true),
    };
    let stroke = Stroke::new(1.6, col);
    let end_x = x1 - 2.0;
    if dashed {
        let mut cx = x0;
        while cx < end_x - 2.0 {
            let seg_end = (cx + 3.2).min(end_x);
            p.line_segment([Pos2::new(cx, cy), Pos2::new(seg_end, cy)], stroke);
            cx += 5.8;
        }
    } else {
        p.line_segment([Pos2::new(x0, cy), Pos2::new(end_x, cy)], stroke);
    }
    p.line_segment([Pos2::new(x1 - 5.2, cy - 3.2), Pos2::new(x1 - 1.5, cy)], stroke);
    p.line_segment([Pos2::new(x1 - 5.2, cy + 3.2), Pos2::new(x1 - 1.5, cy)], stroke);
}

fn render_analysis_split_card(
    ui: &mut Ui,
    w: f32,
    rep: &DiagnosisReport,
    theme: &XcodeTheme,
) {
    let has_hyp = !rep.hypotheses.is_empty();
    let has_sug = !rep.suggestions.is_empty();

    Frame::NONE
        .fill(theme.card_bg)
        .corner_radius(CornerRadius::same(10))
        .stroke(Stroke::new(1.0, theme.card_border))
        .inner_margin(Margin::symmetric(18, 13))
        .show(ui, |ui| {
            let iw = (w - 36.0).max(200.0);
            ui.set_width(iw);
            if has_hyp && has_sug && iw >= 500.0 {
                let col_w = (iw - 29.0) * 0.5;
                let top_y = ui.cursor().top();
                let resp = ui.horizontal_top(|ui| {
                    ui.spacing_mut().item_spacing.x = 0.0;
                    ui.vertical(|ui| {
                        ui.set_width(col_w);
                        render_bullet_col(
                            ui,
                            tr("Possible Causes"),
                            &rep.hypotheses,
                            theme.orange,
                            theme.secondary_label,
                            theme,
                        );
                    });
                    ui.add_space(29.0);
                    ui.vertical(|ui| {
                        ui.set_width(col_w);
                        render_bullet_col(
                            ui,
                            tr("Suggestions"),
                            &rep.suggestions,
                            theme.accent,
                            theme.label,
                            theme,
                        );
                    });
                });
                let mid_x = resp.response.rect.min.x + col_w + 14.5;
                ui.painter().line_segment(
                    [
                        Pos2::new(mid_x, top_y + 2.0),
                        Pos2::new(mid_x, resp.response.rect.max.y - 2.0),
                    ],
                    Stroke::new(1.0, theme.hairline),
                );
            } else {
                if has_hyp {
                    render_bullet_col(
                        ui,
                        tr("Possible Causes"),
                        &rep.hypotheses,
                        theme.orange,
                        theme.secondary_label,
                        theme,
                    );
                }
                if has_hyp && has_sug {
                    ui.add_space(10.0);
                }
                if has_sug {
                    render_bullet_col(
                        ui,
                        tr("Suggestions"),
                        &rep.suggestions,
                        theme.accent,
                        theme.label,
                        theme,
                    );
                }
            }
        });
}

fn render_bullet_col(
    ui: &mut Ui,
    heading: &str,
    items: &[String],
    dot_col: Color32,
    text_col: Color32,
    theme: &XcodeTheme,
) {
    ui.label(
        RichText::new(heading)
            .font(ui_font_bold(12.0))
            .color(theme.secondary_label),
    );
    ui.add_space(6.0);
    for (idx, item) in items.iter().enumerate() {
        if idx > 0 {
            ui.add_space(5.0);
        }
        ui.horizontal_top(|ui| {
            ui.spacing_mut().item_spacing.x = 7.0;
            let (dr, _) = ui.allocate_exact_size(Vec2::new(6.0, 16.0), Sense::hover());
            ui.painter()
                .circle_filled(Pos2::new(dr.center().x, dr.min.y + 8.5), 2.2, dot_col);
            ui.label(RichText::new(tr_dyn(item)).font(ui_font(12.2)).color(text_col));
        });
    }
}

fn render_group_block(ui: &mut Ui, w: f32, grp: &GroupDisplay, theme: &XcodeTheme) {
    // Section header with left title and right group status summary
    let (hdr, _) = ui.allocate_exact_size(Vec2::new(w, 20.0), Sense::hover());
    let p = ui.painter();
    let hg = p.layout_no_wrap(grp.heading.clone(), ui_font_bold(12.0), theme.secondary_label);
    paint_centered_galley(p, hdr.min.x + 4.0, hdr.center().y - 1.0, hg, theme.secondary_label);

    let sg = p.layout_no_wrap(grp.summary.clone(), ui_font(11.5), grp.summary_color);
    paint_centered_galley(
        p,
        hdr.max.x - 4.0 - sg.size().x,
        hdr.center().y - 1.0,
        sg,
        grp.summary_color,
    );

    let total = grp.rows.len();
    swift_grouped_card(ui, w, theme, |ui, cw| {
        for (idx, row) in grp.rows.iter().enumerate() {
            render_check_row(ui, cw, row, idx, total, theme);
        }
    });
}

fn render_check_row(
    ui: &mut Ui,
    w: f32,
    row: &RowDisplay,
    idx: usize,
    total: usize,
    theme: &XcodeTheme,
) {
    let (r, _) = ui.allocate_exact_size(Vec2::new(w, ROW_H), Sense::hover());
    let p = ui.painter();

    if row.state == ItemVisualState::Fail {
        p.rect_filled(
            r.shrink2(Vec2::new(1.0, 0.5)),
            grouped_row_corners(idx, total),
            danger_row_bg(theme),
        );
    }

    paint_status_glyph(ui, p, Pos2::new(r.min.x + 22.0, r.center().y), row.state, 7.0, theme);

    let title_g = p.layout_no_wrap(row.title.clone(), ui_font(13.0), theme.label);
    let title_end = r.min.x + 38.0 + title_g.size().x;
    paint_centered_galley(p, r.min.x + 38.0, r.center().y, title_g, theme.label);

    let mut detail_right = r.max.x - 16.0;
    if !row.metric.is_empty() {
        let mf = if row.metric_mono {
            mono_font(12.0)
        } else {
            ui_font(12.0)
        };
        let mg = p.layout_no_wrap(row.metric.clone(), mf, row.metric_color);
        paint_centered_galley(p, r.max.x - 16.0 - mg.size().x, r.center().y, mg, row.metric_color);
        detail_right = r.max.x - 78.0;
    }

    if !row.detail.is_empty() {
        let dcol = if row.detail_muted {
            theme.tertiary_label
        } else {
            theme.secondary_label
        };
        let avail = (detail_right - (title_end + 14.0)).max(48.0);
        let dg = layout_ellipsis(p, row.detail.clone(), ui_font(12.0), dcol, avail);
        paint_centered_galley(p, detail_right - dg.size().x, r.center().y, dg, dcol);
    }

    if idx + 1 < total {
        p.line_segment(
            [
                Pos2::new(r.min.x + 38.0, r.max.y - 0.5),
                Pos2::new(r.max.x - 1.0, r.max.y - 0.5),
            ],
            Stroke::new(1.0, theme.hairline),
        );
    }
}

fn paint_status_glyph(
    ui: &Ui,
    p: &Painter,
    center: Pos2,
    state: ItemVisualState,
    r_outer: f32,
    theme: &XcodeTheme,
) {
    match state {
        ItemVisualState::Idle => {
            p.circle_stroke(
                center,
                4.6,
                Stroke::new(1.5, theme.tertiary_label.gamma_multiply(0.75)),
            );
        }
        ItemVisualState::Running => {
            paint_swift_spinner(ui, p, center, 5.2, theme.accent);
        }
        ItemVisualState::Pass => {
            p.circle_filled(center, r_outer, theme.green.gamma_multiply(0.15));
            let s = Stroke::new(1.75, theme.green);
            p.line_segment(
                [
                    Pos2::new(center.x - 3.1, center.y + 0.2),
                    Pos2::new(center.x - 0.8, center.y + 2.5),
                ],
                s,
            );
            p.line_segment(
                [
                    Pos2::new(center.x - 0.8, center.y + 2.5),
                    Pos2::new(center.x + 3.4, center.y - 2.2),
                ],
                s,
            );
        }
        ItemVisualState::Warn => {
            p.circle_filled(center, r_outer, theme.orange.gamma_multiply(0.16));
            p.line_segment(
                [
                    Pos2::new(center.x, center.y - 3.0),
                    Pos2::new(center.x, center.y + 0.6),
                ],
                Stroke::new(1.75, theme.orange),
            );
            p.circle_filled(Pos2::new(center.x, center.y + 3.0), 1.0, theme.orange);
        }
        ItemVisualState::Fail => {
            p.circle_filled(center, r_outer, theme.red.gamma_multiply(0.16));
            let s = Stroke::new(1.75, theme.red);
            p.line_segment(
                [
                    Pos2::new(center.x - 2.6, center.y - 2.6),
                    Pos2::new(center.x + 2.6, center.y + 2.6),
                ],
                s,
            );
            p.line_segment(
                [
                    Pos2::new(center.x + 2.6, center.y - 2.6),
                    Pos2::new(center.x - 2.6, center.y + 2.6),
                ],
                s,
            );
        }
        ItemVisualState::Skipped => {
            p.circle_stroke(
                center,
                4.6,
                Stroke::new(1.3, theme.tertiary_label.gamma_multiply(0.48)),
            );
            p.line_segment(
                [
                    Pos2::new(center.x - 2.3, center.y),
                    Pos2::new(center.x + 2.3, center.y),
                ],
                Stroke::new(1.3, theme.tertiary_label.gamma_multiply(0.75)),
            );
        }
    }
}

fn danger_row_bg(theme: &XcodeTheme) -> Color32 {
    if theme.is_dark {
        Color32::from_rgb(0x28, 0x1C, 0x1E)
    } else {
        Color32::from_rgb(0xFF, 0xF7, 0xF7)
    }
}

fn mode_label(mode: ProxyMode) -> &'static str {
    match mode {
        ProxyMode::Rule => tr("Rule"),
        ProxyMode::Global => tr("Global"),
        ProxyMode::Direct => tr("Direct"),
    }
}

fn route_status_label(host: &ClashPanelHost) -> &'static str {
    let sys = host.is_system_proxy_active();
    let tun = host
        .live_tun_verified
        .unwrap_or(host.settings.tun_enabled)
        && (host.is_core_running() || host.is_isolated());
    match (sys, tun) {
        (true, true) => tr("System Proxy + TUN"),
        (true, false) => tr("System Proxy On"),
        (false, true) => tr("TUN Mode"),
        (false, false) => tr("System Proxy Off"),
    }
}

fn route_short_label(host: &ClashPanelHost) -> &'static str {
    let sys = host.is_system_proxy_active();
    let tun = host
        .live_tun_verified
        .unwrap_or(host.settings.tun_enabled)
        && (host.is_core_running() || host.is_isolated());
    match (sys, tun) {
        (true, true) => tr("System Proxy + TUN"),
        (true, false) => tr("System Proxy"),
        (false, true) => "TUN",
        (false, false) => tr("System Proxy Off"),
    }
}

fn active_profile_entry(host: &ClashPanelHost) -> Option<&clashcraft_core::ProfileEntry> {
    host.settings
        .active_profile_id
        .as_deref()
        .and_then(|id| host.profiles.iter().find(|p| p.id == id))
        .or_else(|| host.profiles.first())
}

fn category_colors(cat: DiagnosisCategory, theme: &XcodeTheme) -> (Color32, Color32, Color32) {
    match cat {
        DiagnosisCategory::Healthy => (theme.green, theme.ok_text, theme.green.gamma_multiply(0.14)),
        DiagnosisCategory::HighLatency | DiagnosisCategory::Inconclusive => {
            (theme.orange, theme.warn_text, theme.orange.gamma_multiply(0.14))
        }
        DiagnosisCategory::LocalConfig => (theme.accent, theme.accent, theme.accent_soft),
        DiagnosisCategory::LocalNetwork | DiagnosisCategory::SubscriptionService => {
            (theme.red, theme.danger_text, theme.red.gamma_multiply(0.14))
        }
    }
}

fn repair_button_label(action: &RepairAction) -> String {
    match action {
        RepairAction::StartCore => tr("Start Kernel").to_owned(),
        RepairAction::RepairSystemProxy => tr("Repair System Proxy").to_owned(),
        RepairAction::SwitchModeRule => tr("Switch to Rule Mode").to_owned(),
        RepairAction::SwitchFastestNode { delay_ms, .. } => {
            format!("{} ({delay_ms} ms)", tr("Switch Fastest"))
        }
        RepairAction::UpdateActiveSubscription { .. } => tr("Update Subscription").to_owned(),
        RepairAction::DisableProxyTemporarily => tr("Turn Off Proxy").to_owned(),
    }
}

/// Formats a [`DiagnosisReport`] as concise plain text for clipboard sharing.
#[must_use]
pub fn format_report_plain(rep: &DiagnosisReport) -> String {
    let mut out = format!(
        "[{} / {}] {} ({} ms)\n",
        tr(rep.category.label_key()),
        tr(rep.confidence.label_key()),
        tr_dyn(&rep.summary_key),
        rep.elapsed_ms,
    );
    if !rep.summary_detail.is_empty() {
        out.push_str(&format!("{}\n", rep.summary_detail));
    }
    for chk in &rep.checks {
        let tag = match chk.status {
            CheckStatus::Pass => "OK",
            CheckStatus::Warn => "WARN",
            CheckStatus::Fail => "FAIL",
            CheckStatus::Skipped => "SKIP",
        };
        let ms = chk
            .latency_ms
            .map_or_else(String::new, |m| format!(" ({m} ms)"));
        out.push_str(&format!(
            "- [{tag}] {}: {}{ms}\n",
            tr_dyn(&chk.title_key),
            chk.detail
        ));
    }
    if !rep.hypotheses.is_empty() {
        out.push_str(&format!("{}:\n", tr("Possible Causes")));
        for h in &rep.hypotheses {
            out.push_str(&format!("  * {}\n", tr_dyn(h)));
        }
    }
    if !rep.suggestions.is_empty() {
        out.push_str(&format!("{}:\n", tr("Suggestions")));
        for s in &rep.suggestions {
            out.push_str(&format!("  * {}\n", tr_dyn(s)));
        }
    }
    out
}
