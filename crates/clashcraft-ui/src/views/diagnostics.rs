//! Full-page macOS Sonoma / Xcode-styled **Network Analysis** view.

use clashcraft_core::{
    CheckStatus, DiagnosisCategory, DiagnosisCheck, DiagnosisReport, RepairAction,
};
use egui::{
    Align, Color32, CornerRadius, Frame, Layout, Margin, Pos2, Rect, RichText, ScrollArea, Sense,
    Stroke, Ui, UiBuilder, Vec2,
};

use crate::fonts::{layout_ellipsis, mono_font, paint_centered_galley, ui_font, ui_font_bold};
use crate::i18n::{tr, tr_dyn};
use crate::icons::{MacBadgeTone, SfIcon, paint_macos_nav_badge};
use crate::session::ClashPanelHost;
use crate::swift_kit::{
    SwiftButtonStyle, paint_swift_spinner, swift_button, swift_grouped_card, swift_section_header,
};
use crate::xcode_theme::XcodeTheme;

const CONTENT_W: f32 = 680.0;
const CHECK_ROW_H: f32 = 38.0;

/// Renders the standalone **Network Analysis** page.
pub fn show_diagnostics_view(ui: &mut Ui, host: &mut ClashPanelHost, theme: &XcodeTheme) {
    let running = host.diagnosis_running;
    let report = host.diagnosis_report.clone();
    let avail = ui.available_size();
    let card_w = CONTENT_W.min((avail.x - 48.0).max(320.0));
    let side_pad = ((avail.x - card_w) * 0.5).max(24.0);

    let mut run_clicked = false;
    let mut pending_repair: Option<RepairAction> = None;

    ScrollArea::vertical()
        .id_salt("cc_diagnostics_scroll")
        .auto_shrink([false, false])
        .show(ui, |ui| {
            ui.add_space(20.0);
            ui.horizontal(|ui| {
                ui.spacing_mut().item_spacing.x = 0.0;
                ui.add_space(side_pad);
                ui.vertical(|ui| {
                    ui.set_width(card_w);
                    ui.spacing_mut().item_spacing.y = 0.0;

                    if running {
                        render_loading_card(ui, card_w, theme);
                    } else if let Some(ref rep) = report {
                        pending_repair = render_report_content(ui, card_w, rep, theme);
                    } else {
                        run_clicked = render_empty_card(ui, card_w, theme);
                    }

                    ui.add_space(24.0);
                });
            });
        });

    if let Some(action) = pending_repair {
        host.apply_repair_action(action);
    } else if run_clicked {
        host.run_network_diagnosis();
    }
}

fn render_loading_card(ui: &mut Ui, w: f32, theme: &XcodeTheme) {
    swift_grouped_card(ui, w, theme, |ui, cw| {
        let (rect, _) = ui.allocate_exact_size(Vec2::new(cw, 196.0), Sense::hover());
        let center = rect.center();
        paint_swift_spinner(
            ui,
            ui.painter(),
            Pos2::new(center.x, center.y - 16.0),
            11.0,
            theme.accent,
        );
        let g = ui.painter().layout_no_wrap(
            tr("Analyzing network...").to_owned(),
            ui_font(13.5),
            theme.secondary_label,
        );
        paint_centered_galley(
            ui.painter(),
            center.x - g.size().x * 0.5,
            center.y + 18.0,
            g,
            theme.secondary_label,
        );
    });
}

fn render_empty_card(ui: &mut Ui, w: f32, theme: &XcodeTheme) -> bool {
    let mut clicked = false;
    swift_grouped_card(ui, w, theme, |ui, cw| {
        let (rect, _) = ui.allocate_exact_size(Vec2::new(cw, 220.0), Sense::hover());
        let center = rect.center();
        paint_macos_nav_badge(
            ui.painter(),
            Rect::from_center_size(Pos2::new(center.x, center.y - 38.0), Vec2::splat(44.0)),
            SfIcon::Shield,
            MacBadgeTone::Cyan,
            theme.is_dark,
        );
        let g = ui.painter().layout_no_wrap(
            tr("No analysis run yet").to_owned(),
            ui_font(13.5),
            theme.secondary_label,
        );
        paint_centered_galley(
            ui.painter(),
            center.x - g.size().x * 0.5,
            center.y + 2.0,
            g,
            theme.secondary_label,
        );
        let btn_r = Rect::from_center_size(Pos2::new(center.x, center.y + 40.0), Vec2::new(112.0, 28.0));
        let mut child = ui.new_child(UiBuilder::new().max_rect(btn_r));
        if swift_button(
            &mut child,
            tr("Run Analysis"),
            SwiftButtonStyle::Prominent,
            Some(SfIcon::Refresh),
            112.0,
            true,
            theme,
        ) {
            clicked = true;
        }
    });
    clicked
}

fn render_report_content(
    ui: &mut Ui,
    w: f32,
    rep: &DiagnosisReport,
    theme: &XcodeTheme,
) -> Option<RepairAction> {
    let mut chosen_repair = None;

    // 1. Verdict summary card
    let (dot_col, txt_col, pill_bg) = category_colors(rep.category, theme);
    Frame::NONE
        .fill(theme.card_bg)
        .corner_radius(CornerRadius::same(10))
        .stroke(Stroke::new(1.0, theme.card_border))
        .inner_margin(Margin::symmetric(18, 16))
        .show(ui, |ui| {
            ui.set_width((w - 36.0).max(200.0));
            ui.horizontal(|ui| {
                Frame::NONE
                    .fill(pill_bg)
                    .corner_radius(CornerRadius::same(10))
                    .inner_margin(Margin::symmetric(9, 2))
                    .show(ui, |ui| {
                        ui.horizontal(|ui| {
                            ui.spacing_mut().item_spacing.x = 6.0;
                            let (dr, _) = ui.allocate_exact_size(Vec2::splat(6.0), Sense::hover());
                            ui.painter().circle_filled(dr.center(), 3.0, dot_col);
                            ui.label(
                                RichText::new(tr(rep.category.label_key()))
                                    .font(ui_font_bold(12.0))
                                    .color(txt_col),
                            );
                        });
                    });
                ui.label(
                    RichText::new(tr(rep.confidence.label_key()))
                        .font(ui_font(12.0))
                        .color(theme.tertiary_label),
                );
                ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                    ui.label(
                        RichText::new(format!("{} ms", rep.elapsed_ms))
                            .font(mono_font(11.5))
                            .color(theme.tertiary_label),
                    );
                });
            });
            ui.add_space(10.0);
            ui.label(
                RichText::new(tr_dyn(&rep.summary_key))
                    .font(ui_font_bold(15.5))
                    .color(theme.label),
            );
            if !rep.summary_detail.is_empty() {
                ui.add_space(4.0);
                ui.label(
                    RichText::new(&rep.summary_detail)
                        .font(mono_font(12.5))
                        .color(theme.secondary_label),
                );
            }
            if !rep.repairs.is_empty() {
                ui.add_space(12.0);
                ui.horizontal_wrapped(|ui| {
                    ui.spacing_mut().item_spacing = Vec2::new(8.0, 6.0);
                    for (idx, action) in rep.repairs.iter().enumerate() {
                        let style = if idx == 0 {
                            SwiftButtonStyle::Prominent
                        } else {
                            SwiftButtonStyle::Bordered
                        };
                        let lbl = repair_button_label(action);
                        if swift_button(ui, &lbl, style, None, 80.0, true, theme) {
                            chosen_repair = Some(action.clone());
                        }
                    }
                });
            }
        });

    // 2. Hypotheses & Suggestions (side-by-side when wide enough)
    let has_hyp = !rep.hypotheses.is_empty();
    let has_sug = !rep.suggestions.is_empty();
    if has_hyp || has_sug {
        ui.add_space(14.0);
        if has_hyp && has_sug && w >= 520.0 {
            let gap = 12.0;
            let col_w = (w - gap) * 0.5;
            ui.horizontal_top(|ui| {
                ui.spacing_mut().item_spacing.x = gap;
                render_bullet_card(ui, col_w, tr("Possible Causes"), &rep.hypotheses, true, theme);
                render_bullet_card(ui, col_w, tr("Suggestions"), &rep.suggestions, false, theme);
            });
        } else {
            if has_hyp {
                render_bullet_card(ui, w, tr("Possible Causes"), &rep.hypotheses, true, theme);
            }
            if has_sug {
                if has_hyp {
                    ui.add_space(10.0);
                }
                render_bullet_card(ui, w, tr("Suggestions"), &rep.suggestions, false, theme);
            }
        }
    }

    // 3. Layered checks grouped into Local / Network / Subscription
    let layers = [
        ("local", "Local Settings"),
        ("network", "Current Network"),
        ("subscription", "Subscription / Node"),
    ];
    for (layer_id, heading_key) in layers {
        let group: Vec<&DiagnosisCheck> = rep
            .checks
            .iter()
            .filter(|c| c.layer == layer_id)
            .collect();
        if group.is_empty() {
            continue;
        }
        ui.add_space(16.0);
        swift_section_header(ui, tr(heading_key), theme);
        swift_grouped_card(ui, w, theme, |ui, cw| {
            let last = group.len().saturating_sub(1);
            for (i, chk) in group.iter().enumerate() {
                render_check_row(ui, cw, chk, i < last, theme);
            }
        });
    }

    chosen_repair
}

fn render_bullet_card(
    ui: &mut Ui,
    w: f32,
    heading: &str,
    items: &[String],
    muted: bool,
    theme: &XcodeTheme,
) {
    Frame::NONE
        .fill(theme.card_bg)
        .corner_radius(CornerRadius::same(10))
        .stroke(Stroke::new(1.0, theme.card_border))
        .inner_margin(Margin::symmetric(16, 12))
        .show(ui, |ui| {
            ui.set_width((w - 32.0).max(120.0));
            ui.label(
                RichText::new(heading)
                    .font(ui_font_bold(12.0))
                    .color(theme.secondary_label),
            );
            ui.add_space(6.0);
            let col = if muted {
                theme.secondary_label
            } else {
                theme.label
            };
            for (idx, item) in items.iter().enumerate() {
                if idx > 0 {
                    ui.add_space(4.0);
                }
                ui.label(
                    RichText::new(format!("• {}", tr_dyn(item)))
                        .font(ui_font(12.5))
                        .color(col),
                );
            }
        });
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
        .circle_filled(Pos2::new(r.min.x + 16.0, r.center().y), 3.75, dot_col);

    let title_g = ui.painter().layout_no_wrap(
        tr_dyn(&chk.title_key).to_owned(),
        ui_font(13.0),
        theme.label,
    );
    let title_end = r.min.x + 30.0 + title_g.size().x;
    paint_centered_galley(ui.painter(), r.min.x + 30.0, r.center().y, title_g, theme.label);

    let mut right_x = r.max.x - 16.0;
    if let Some(ms) = chk.latency_ms {
        let mcol = theme.latency_text_color(Some(ms), false);
        let mg = ui
            .painter()
            .layout_no_wrap(format!("{ms} ms"), mono_font(12.0), mcol);
        right_x -= mg.size().x;
        paint_centered_galley(ui.painter(), right_x, r.center().y, mg, mcol);
        right_x -= 10.0;
    }
    if !chk.detail.is_empty() {
        let avail = (right_x - (title_end + 14.0)).max(48.0);
        let dg = layout_ellipsis(
            ui.painter(),
            chk.detail.clone(),
            mono_font(12.0),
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
                Pos2::new(r.min.x + 30.0, r.max.y - 0.5),
                Pos2::new(r.max.x - 1.0, r.max.y - 0.5),
            ],
            Stroke::new(1.0, theme.hairline),
        );
    }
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
