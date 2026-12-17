//! Minimalist macOS modal sheet for on-demand layered **Network Analysis**.

use clashcraft_core::{
    CheckStatus, DiagnosisCategory, DiagnosisCheck, DiagnosisReport, RepairAction,
};
use egui::{
    Align, Color32, Context, CornerRadius, Frame, Layout, Margin, Pos2, Rect, RichText,
    ScrollArea, Sense, Stroke, Ui, Vec2,
};

use crate::fonts::{layout_ellipsis, mono_font, paint_centered_galley, ui_font, ui_font_bold};
use crate::i18n::{tr, tr_dyn};
use crate::icons::SfIcon;
use crate::session::{ClashPanelHost, ToastTone};
use crate::swift_kit::{
    SwiftButtonStyle, paint_swift_spinner, show_macos_modal_sheet, swift_button,
    swift_grouped_card,
};
use crate::xcode_theme::XcodeTheme;

const MODAL_WIDTH: f32 = 520.0;
const CHECK_ROW_H: f32 = 34.0;

/// Renders the Network Analysis modal sheet centered in `bounds`.
pub fn render_diagnosis_modal(
    ctx: &Context,
    bounds: Rect,
    host: &mut ClashPanelHost,
    theme: &XcodeTheme,
) {
    let running = host.diagnosis_running;
    let report = host.diagnosis_report.clone();
    let mut close = false;
    let mut rerun = false;
    let mut copy_report = false;
    let mut pending_repair: Option<RepairAction> = None;

    let dismissed = show_macos_modal_sheet(
        ctx,
        bounds,
        MODAL_WIDTH,
        tr("Network Analysis"),
        theme,
        |ui, w| {
            if running {
                render_loading_state(ui, w, theme);
            } else if let Some(ref rep) = report {
                pending_repair = render_report_body(ui, w, rep, theme);
            }
        },
        |ui| {
            if swift_button(ui, tr("Close"), SwiftButtonStyle::Bordered, None, 64.0, true, theme) {
                close = true;
            }
            if swift_button(
                ui,
                tr("Re-run"),
                SwiftButtonStyle::Prominent,
                Some(SfIcon::Refresh),
                76.0,
                !running,
                theme,
            ) {
                rerun = true;
            }
            if report.is_some() && !running {
                ui.with_layout(Layout::left_to_right(Align::Center), |ui| {
                    if swift_button(
                        ui,
                        tr("Copy Report"),
                        SwiftButtonStyle::Subtle,
                        Some(SfIcon::Copy),
                        86.0,
                        true,
                        theme,
                    ) {
                        copy_report = true;
                    }
                });
            }
        },
    );

    if let Some(action) = pending_repair {
        host.apply_repair_action(action);
    }
    if copy_report && let Some(ref rep) = report {
        ctx.copy_text(format_report_plain(rep));
        host.push_toast(ToastTone::Success, Some("copy"), tr("Copied").to_owned());
    }
    if rerun {
        host.run_network_diagnosis();
    } else if close || dismissed {
        host.show_diagnosis_modal = false;
    }
}

fn render_loading_state(ui: &mut Ui, w: f32, theme: &XcodeTheme) {
    let (rect, _) = ui.allocate_exact_size(Vec2::new(w, 148.0), Sense::hover());
    let center = rect.center();
    paint_swift_spinner(
        ui,
        ui.painter(),
        Pos2::new(center.x, center.y - 14.0),
        10.0,
        theme.accent,
    );
    let g = ui.painter().layout_no_wrap(
        tr("Analyzing network...").to_owned(),
        ui_font(13.0),
        theme.secondary_label,
    );
    paint_centered_galley(
        ui.painter(),
        center.x - g.size().x * 0.5,
        center.y + 18.0,
        g,
        theme.secondary_label,
    );
}

fn render_report_body(
    ui: &mut Ui,
    w: f32,
    rep: &DiagnosisReport,
    theme: &XcodeTheme,
) -> Option<RepairAction> {
    let mut chosen_repair = None;

    // 1. Verdict banner
    let (dot_col, txt_col, pill_bg) = category_colors(rep.category, theme);
    Frame::NONE
        .fill(theme.well_bg)
        .corner_radius(CornerRadius::same(10))
        .stroke(Stroke::new(1.0, theme.card_border))
        .inner_margin(Margin::symmetric(14, 12))
        .show(ui, |ui| {
            ui.set_width((w - 28.0).max(180.0));
            ui.horizontal(|ui| {
                Frame::NONE
                    .fill(pill_bg)
                    .corner_radius(CornerRadius::same(10))
                    .inner_margin(Margin::symmetric(8, 2))
                    .show(ui, |ui| {
                        ui.horizontal(|ui| {
                            ui.spacing_mut().item_spacing.x = 5.0;
                            let (dr, _) = ui.allocate_exact_size(Vec2::splat(6.0), Sense::hover());
                            ui.painter().circle_filled(dr.center(), 3.0, dot_col);
                            ui.label(
                                RichText::new(tr(rep.category.label_key()))
                                    .font(ui_font_bold(11.5))
                                    .color(txt_col),
                            );
                        });
                    });
                ui.label(
                    RichText::new(tr(rep.confidence.label_key()))
                        .font(ui_font(11.5))
                        .color(theme.tertiary_label),
                );
                ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                    ui.label(
                        RichText::new(format!("{} ms", rep.elapsed_ms))
                            .font(mono_font(11.0))
                            .color(theme.tertiary_label),
                    );
                });
            });
            ui.add_space(6.0);
            ui.label(
                RichText::new(tr_dyn(&rep.summary_key))
                    .font(ui_font_bold(14.0))
                    .color(theme.label),
            );
            if !rep.summary_detail.is_empty() {
                ui.add_space(2.0);
                ui.label(
                    RichText::new(&rep.summary_detail)
                        .font(mono_font(12.0))
                        .color(theme.secondary_label),
                );
            }
            if !rep.repairs.is_empty() {
                ui.add_space(10.0);
                ui.horizontal_wrapped(|ui| {
                    ui.spacing_mut().item_spacing = Vec2::new(8.0, 6.0);
                    for (idx, action) in rep.repairs.iter().enumerate() {
                        let style = if idx == 0 {
                            SwiftButtonStyle::Prominent
                        } else {
                            SwiftButtonStyle::Bordered
                        };
                        let lbl = repair_button_label(action);
                        if swift_button(ui, &lbl, style, None, 72.0, true, theme) {
                            chosen_repair = Some(action.clone());
                        }
                    }
                });
            }
        });

    ui.add_space(12.0);

    // 2. Scrollable checks + hypotheses + suggestions
    ScrollArea::vertical()
        .id_salt("cc_diag_scroll")
        .max_height(310.0)
        .auto_shrink([false, true])
        .show(ui, |ui| {
            ui.set_width(w);
            ui.spacing_mut().item_spacing.y = 0.0;

            swift_grouped_card(ui, w, theme, |ui, cw| {
                let last = rep.checks.len().saturating_sub(1);
                for (i, chk) in rep.checks.iter().enumerate() {
                    render_check_row(ui, cw, chk, i < last, theme);
                }
            });

            if !rep.hypotheses.is_empty() {
                ui.add_space(12.0);
                render_bullet_section(ui, tr("Possible Causes"), &rep.hypotheses, true, theme);
            }
            if !rep.suggestions.is_empty() {
                ui.add_space(10.0);
                render_bullet_section(ui, tr("Suggestions"), &rep.suggestions, false, theme);
            }
        });

    chosen_repair
}

fn render_check_row(
    ui: &mut Ui,
    w: f32,
    chk: &DiagnosisCheck,
    divider: bool,
    theme: &XcodeTheme,
) {
    let (r, _) = ui.allocate_exact_size(Vec2::new(w, CHECK_ROW_H), Sense::hover());
    let dot_col = match chk.status {
        CheckStatus::Pass => theme.green,
        CheckStatus::Warn => theme.orange,
        CheckStatus::Fail => theme.red,
        CheckStatus::Skipped => theme.tertiary_label,
    };
    ui.painter()
        .circle_filled(Pos2::new(r.min.x + 16.0, r.center().y), 3.5, dot_col);

    let title_g = ui.painter().layout_no_wrap(
        tr_dyn(&chk.title_key).to_owned(),
        ui_font(12.5),
        theme.label,
    );
    let title_end = r.min.x + 28.0 + title_g.size().x;
    paint_centered_galley(ui.painter(), r.min.x + 28.0, r.center().y, title_g, theme.label);

    let mut right_x = r.max.x - 14.0;
    if let Some(ms) = chk.latency_ms {
        let mcol = theme.latency_text_color(Some(ms), false);
        let mg = ui
            .painter()
            .layout_no_wrap(format!("{ms} ms"), mono_font(11.5), mcol);
        right_x -= mg.size().x;
        paint_centered_galley(ui.painter(), right_x, r.center().y, mg, mcol);
        right_x -= 8.0;
    }
    if !chk.detail.is_empty() {
        let avail = (right_x - (title_end + 12.0)).max(36.0);
        let dg = layout_ellipsis(
            ui.painter(),
            chk.detail.clone(),
            mono_font(11.5),
            theme.secondary_label,
            avail,
        );
        paint_centered_galley(
            ui.painter(),
            right_x - dg.size().x,
            r.center().y,
            dg,
            theme.secondary_label,
        );
    }

    if divider {
        ui.painter().line_segment(
            [
                Pos2::new(r.min.x + 28.0, r.max.y - 0.5),
                Pos2::new(r.max.x - 1.0, r.max.y - 0.5),
            ],
            Stroke::new(1.0, theme.hairline),
        );
    }
}

fn render_bullet_section(
    ui: &mut Ui,
    heading: &str,
    items: &[String],
    muted: bool,
    theme: &XcodeTheme,
) {
    ui.label(
        RichText::new(heading)
            .font(ui_font_bold(12.0))
            .color(theme.secondary_label),
    );
    ui.add_space(4.0);
    let col = if muted {
        theme.secondary_label
    } else {
        theme.label
    };
    for item in items {
        let text = tr_dyn(item);
        ui.label(RichText::new(format!("• {text}")).font(ui_font(12.5)).color(col));
        ui.add_space(2.0);
    }
}

fn category_colors(cat: DiagnosisCategory, theme: &XcodeTheme) -> (Color32, Color32, Color32) {
    match cat {
        DiagnosisCategory::Healthy => (
            theme.green,
            theme.ok_text,
            theme.green.gamma_multiply(0.14),
        ),
        DiagnosisCategory::HighLatency | DiagnosisCategory::Inconclusive => (
            theme.orange,
            theme.warn_text,
            theme.orange.gamma_multiply(0.14),
        ),
        DiagnosisCategory::LocalConfig => (
            theme.accent,
            theme.accent,
            theme.accent_soft,
        ),
        DiagnosisCategory::LocalNetwork | DiagnosisCategory::SubscriptionService => (
            theme.red,
            theme.danger_text,
            theme.red.gamma_multiply(0.14),
        ),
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

fn format_report_plain(rep: &DiagnosisReport) -> String {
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
        out.push_str(&format!("- [{tag}] {}: {}{ms}\n", tr_dyn(&chk.title_key), chk.detail));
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
