//! Minimalist `Connections` (`04A/B`), `Rules` (`05A/B`), and `Logs` (`06A/B`) views.

use clashcraft_core::LogLevel;
use egui::{
    Align, Color32, CornerRadius, CursorIcon, Layout, Pos2, Rect, ScrollArea, Sense, Stroke, Ui,
    UiBuilder, Vec2,
};

use crate::fonts::{layout_ellipsis, mono_font, paint_centered_galley, ui_font};
use crate::i18n::{format_bytes, tr};
use crate::icons::{MacBadgeTone, SfIcon, paint_sf_icon};
use crate::reorder::{paint_drop_placeholder, show_floating_drag_card, step_reorder};
use crate::session::{ActiveContextMenu, ClashPanelHost, RulesSubTab};
use crate::swift_kit::{
    SwiftButtonStyle, grouped_row_corners, paint_swift_empty_state, swift_button,
    swift_grouped_card, swift_toggle,
};
use crate::views::swift_detail_scroll;
use crate::xcode_theme::XcodeTheme;

const HDR_H: f32 = 32.0;
const ROW_H: f32 = 36.0;
const DETAIL_BAR_H: f32 = 38.0;

// ─────────────────────────────────────────────────────────────────────────────
// 04 · Connections
// ─────────────────────────────────────────────────────────────────────────────

pub fn show_connections_view(ui: &mut Ui, host: &mut ClashPanelHost, theme: &XcodeTheme) {
    let full = ui.max_rect();
    let q = host.connection_search_query.trim().to_ascii_lowercase();
    let rows: Vec<_> = host
        .connections
        .connections
        .iter()
        .filter(|c| {
            if q.is_empty() {
                return true;
            }
            c.process.to_ascii_lowercase().contains(&q)
                || c.host.to_ascii_lowercase().contains(&q)
                || c.destination_ip.to_ascii_lowercase().contains(&q)
                || c.rule.to_ascii_lowercase().contains(&q)
                || c.rule_payload.to_ascii_lowercase().contains(&q)
                || c.chains.iter().any(|ch| ch.to_ascii_lowercase().contains(&q))
        })
        .cloned()
        .collect();

    let selected_conn = host
        .selected_connection_id
        .as_deref()
        .and_then(|id| rows.iter().find(|c| c.id == id))
        .cloned();
    if host.selected_connection_id.is_some() && selected_conn.is_none() {
        host.selected_connection_id = None;
    }

    let bar_h = if selected_conn.is_some() {
        DETAIL_BAR_H
    } else {
        0.0
    };
    let table_bottom = (full.max.y - bar_h).max(full.min.y + HDR_H);

    // 5-column proportional widths
    let w = full.width().max(400.0);
    let pad_l = 20.0;
    let pad_r = 20.0;
    let usable = w - pad_l - pad_r;
    let c_proc = (usable * 0.16).clamp(84.0, 150.0);
    let c_rule = (usable * 0.22).clamp(110.0, 210.0);
    let c_node = (usable * 0.16).clamp(90.0, 160.0);
    let c_traf = (usable * 0.11).clamp(72.0, 110.0);
    let c_target = (usable - c_proc - c_rule - c_node - c_traf).max(120.0);

    let x_proc = full.min.x + pad_l;
    let x_target = x_proc + c_proc;
    let x_rule = x_target + c_target;
    let x_node = x_rule + c_rule;
    let x_traf_end = full.max.x - pad_r;

    // Header row
    let hdr_r = Rect::from_min_size(full.min, Vec2::new(w, HDR_H));
    ui.painter()
        .rect_filled(hdr_r, CornerRadius::ZERO, theme.window_bg);
    ui.painter().line_segment(
        [
            Pos2::new(hdr_r.min.x, hdr_r.max.y - 0.5),
            Pos2::new(hdr_r.max.x, hdr_r.max.y - 0.5),
        ],
        Stroke::new(1.0, theme.hairline),
    );
    paint_col_text(ui, x_proc, c_proc - 8.0, hdr_r.center().y, tr("Process"), false, theme.tertiary_label);
    paint_col_text(ui, x_target, c_target - 8.0, hdr_r.center().y, tr("Target"), false, theme.tertiary_label);
    paint_col_text(ui, x_rule, c_rule - 8.0, hdr_r.center().y, tr("Rule"), false, theme.tertiary_label);
    paint_col_text(ui, x_node, c_node - 8.0, hdr_r.center().y, tr("Node"), false, theme.tertiary_label);
    paint_col_text_right(ui, x_traf_end, hdr_r.center().y, tr("Traffic"), false, theme.tertiary_label);

    // Body rows
    let body_r = Rect::from_min_max(Pos2::new(full.min.x, hdr_r.max.y), Pos2::new(full.max.x, table_bottom));
    let mut new_sel: Option<String> = None;
    let mut open_menu: Option<ActiveContextMenu> = None;

    ui.scope_builder(UiBuilder::new().max_rect(body_r), |ui| {
        if rows.is_empty() {
            paint_swift_empty_state(
                ui,
                body_r,
                SfIcon::Connections,
                MacBadgeTone::Green,
                tr("No active connections"),
                None,
                theme,
            );
            return;
        }
        ScrollArea::vertical()
            .id_salt("cc_conn_rows")
            .auto_shrink([false, false])
            .show_rows(ui, ROW_H, rows.len(), |ui, range| {
                ui.spacing_mut().item_spacing.y = 0.0;
                for idx in range {
                    let c = &rows[idx];
                    let is_sel = host.selected_connection_id.as_deref() == Some(c.id.as_str());
                    let (rr, resp) = ui.allocate_exact_size(Vec2::new(w, ROW_H), Sense::click());
                    let bg = if is_sel {
                        theme.accent_soft
                    } else if resp.hovered() {
                        theme.hover_bg
                    } else if idx % 2 == 1 {
                        theme.table_alt_row
                    } else {
                        Color32::TRANSPARENT
                    };
                    if bg != Color32::TRANSPARENT {
                        ui.painter().rect_filled(rr, CornerRadius::ZERO, bg);
                    }

                    let proc_s = if c.process.is_empty() { "—" } else { &c.process };
                    let target_host = if !c.host.is_empty() {
                        &c.host
                    } else {
                        &c.destination_ip
                    };
                    let target_s = if c.destination_port.is_empty() {
                        target_host.to_owned()
                    } else {
                        format!("{target_host}:{}", c.destination_port)
                    };
                    let rule_s = if c.rule_payload.is_empty() {
                        c.rule.clone()
                    } else {
                        format!("{}, {}", c.rule, c.rule_payload)
                    };
                    let node_s = c.chains.first().map_or("—", String::as_str);
                    let is_direct = node_s.eq_ignore_ascii_case("DIRECT")
                        || node_s.eq_ignore_ascii_case("REJECT");
                    let node_col = if is_direct {
                        theme.tertiary_label
                    } else if is_sel {
                        theme.accent
                    } else {
                        theme.label
                    };
                    let traf_s = format_bytes(c.upload.saturating_add(c.download));

                    let cy = rr.center().y;
                    paint_col_text(ui, x_proc, c_proc - 10.0, cy, proc_s, true, theme.label);
                    paint_col_text(ui, x_target, c_target - 12.0, cy, &target_s, true, theme.label);
                    paint_col_text(ui, x_rule, c_rule - 12.0, cy, &rule_s, true, theme.secondary_label);
                    paint_col_text(ui, x_node, c_node - 10.0, cy, node_s, false, node_col);
                    paint_col_text_right(ui, x_traf_end, cy, &traf_s, true, theme.secondary_label);

                    if resp.clicked() {
                        new_sel = Some(c.id.clone());
                    }
                    if resp.secondary_clicked() {
                        new_sel = Some(c.id.clone());
                        let pos = resp.interact_pointer_pos().unwrap_or(rr.center());
                        open_menu = Some(ActiveContextMenu::Connection {
                            anchor: pos,
                            conn_id: c.id.clone(),
                            host: target_host.to_owned(),
                            process: c.process.clone(),
                        });
                    }
                }
            });
    });

    if let Some(id) = new_sel {
        host.selected_connection_id = Some(id);
    }
    if let Some(menu) = open_menu {
        host.active_menu = Some(menu);
    }

    // Bottom single-line detail bar for selected connection (`38px`)
    if let Some(sel) = selected_conn {
        let bar_r = Rect::from_min_max(Pos2::new(full.min.x, table_bottom), full.max);
        ui.painter()
            .rect_filled(bar_r, CornerRadius::ZERO, theme.toolbar_bg);
        ui.painter().line_segment(
            [
                Pos2::new(bar_r.min.x, bar_r.min.y + 0.5),
                Pos2::new(bar_r.max.x, bar_r.min.y + 0.5),
            ],
            Stroke::new(1.0, theme.hairline),
        );

        let proc_s = if sel.process.is_empty() { "—" } else { &sel.process };
        let ip_s = if sel.destination_ip.is_empty() {
            &sel.host
        } else {
            &sel.destination_ip
        };
        let net_s = sel.network.to_ascii_uppercase();
        let info_s = format!(
            "{proc_s} · {ip_s}:{} ({net_s}) · ↑ {} ↓ {}",
            sel.destination_port,
            format_bytes(sel.upload),
            format_bytes(sel.download),
        );
        paint_col_text(
            ui,
            bar_r.min.x + 20.0,
            (bar_r.width() - 120.0).max(120.0),
            bar_r.center().y,
            &info_s,
            true,
            theme.secondary_label,
        );

        let btn_r = Rect::from_min_max(
            Pos2::new(bar_r.max.x - 100.0, bar_r.min.y),
            Pos2::new(bar_r.max.x - 16.0, bar_r.max.y),
        );
        ui.scope_builder(UiBuilder::new().max_rect(btn_r), |ui| {
            ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                if swift_button(ui, tr("Disconnect"), SwiftButtonStyle::Bordered, None, 56.0, true, theme) {
                    host.close_connection(sel.id.clone());
                    host.selected_connection_id = None;
                }
            });
        });
    }
}

// ─────────────────────────────────────────────────────────────────────────────
// 05 · Rules (`Priority Rules` | `All Rules`)
// ─────────────────────────────────────────────────────────────────────────────

pub fn show_rules_view(ui: &mut Ui, host: &mut ClashPanelHost, theme: &XcodeTheme) {
    match host.rules_tab {
        RulesSubTab::Priority => show_priority_rules(ui, host, theme),
        RulesSubTab::All => show_all_rules(ui, host, theme),
    }
}

fn show_priority_rules(ui: &mut Ui, host: &mut ClashPanelHost, theme: &XcodeTheme) {
    let rules = host.settings.custom_rules.clone();
    if rules.is_empty() {
        let full = ui.max_rect();
        paint_swift_empty_state(
            ui,
            full,
            SfIcon::Branch,
            MacBadgeTone::Orange,
            tr("No custom rules"),
            None,
            theme,
        );
        return;
    }

    let mut toggle_idx: Option<usize> = None;
    let mut open_menu: Option<(Pos2, usize)> = None;
    let mut drag_move: Option<(usize, usize)> = None;
    let keys: Vec<String> = rules
        .iter()
        .map(|r| format!("{}:{}", r.rule_type, r.payload))
        .collect();
    let press_origin = ui.input(|i| i.pointer.press_origin());
    let hover_pos = ui.input(|i| i.pointer.hover_pos());

    swift_detail_scroll(ui, "cc_priority_rules", 24.0, |ui, width| {
        swift_grouped_card(ui, width, theme, |ui, w| {
            let total = rules.len();
            let row_h = 48.0;
            let mut slot_rects = Vec::with_capacity(total);
            let mut resps = Vec::with_capacity(total);
            let mut started = None;

            for (idx, key) in keys.iter().enumerate() {
                let (sr, _) = ui.allocate_exact_size(Vec2::new(w, row_h), Sense::hover());
                let resp = ui.interact(
                    sr,
                    ui.scope_id().with(("rule_row_slot", key)),
                    Sense::click_and_drag(),
                );
                let toggle_zone =
                    Rect::from_min_max(Pos2::new(sr.max.x - 68.0, sr.min.y), sr.max);
                if resp.drag_started() && press_origin.is_none_or(|p| !toggle_zone.contains(p)) {
                    let grab = press_origin
                        .or_else(|| resp.interact_pointer_pos())
                        .unwrap_or(sr.center());
                    started = Some((idx, grab));
                }
                slot_rects.push(sr);
                resps.push(resp);
            }

            let frame = step_reorder(
                ui.ctx(),
                egui::Id::NULL.with("cc_rule_flip_reorder"),
                &keys,
                &slot_rects,
                started,
                false,
            );
            drag_move = frame.committed_move;

            if let Some(target) = frame.target_slot {
                paint_drop_placeholder(ui.painter(), slot_rects[target], false, theme);
            }

            for (idx, rule) in rules.iter().enumerate() {
                if frame.active_from == Some(idx) {
                    continue;
                }
                let rr = frame.item_rects[idx];
                let resp = &resps[idx];
                let has_div = idx + 1 < total;
                let displaced = (rr.min.y - slot_rects[idx].min.y).abs() > 0.6;
                let hovered = frame.active_from.is_none() && resp.hovered();
                let is_menu = matches!(
                    host.active_menu,
                    Some(ActiveContextMenu::PriorityRule { idx: mi, .. }) if mi == idx
                );

                if frame.active_from.is_none()
                    && let Some(hp) = hover_pos
                    && rr.contains(hp)
                {
                    let grip_zone = Rect::from_min_size(rr.min, Vec2::new(36.0, row_h));
                    let toggle_zone =
                        Rect::from_min_max(Pos2::new(rr.max.x - 68.0, rr.min.y), rr.max);
                    if grip_zone.contains(hp) {
                        ui.ctx().set_cursor_icon(CursorIcon::Grab);
                    } else if !toggle_zone.contains(hp) {
                        ui.ctx().set_cursor_icon(CursorIcon::PointingHand);
                    }
                }

                if displaced {
                    ui.painter().rect_filled(
                        rr.shrink2(Vec2::new(1.0, 0.5)),
                        CornerRadius::same(8),
                        theme.card_bg,
                    );
                } else if is_menu {
                    ui.painter().rect_filled(
                        rr.shrink2(Vec2::new(1.0, if idx == 0 || !has_div { 1.0 } else { 0.0 })),
                        grouped_row_corners(idx, total),
                        theme.accent_soft,
                    );
                } else if hovered {
                    ui.painter().rect_filled(
                        rr.shrink2(Vec2::new(1.0, if idx == 0 || !has_div { 1.0 } else { 0.0 })),
                        grouped_row_corners(idx, total),
                        theme.table_alt_row,
                    );
                }

                if paint_priority_rule_row_contents(
                    ui,
                    rr,
                    idx,
                    rule,
                    hovered,
                    false,
                    theme,
                ) && frame.active_from.is_none()
                {
                    toggle_idx = Some(idx);
                }

                if has_div && frame.active_from.is_none() && !displaced {
                    ui.painter().line_segment(
                        [
                            Pos2::new(rr.min.x + 16.0, rr.max.y - 0.5),
                            Pos2::new(rr.max.x, rr.max.y - 0.5),
                        ],
                        Stroke::new(1.0, theme.hairline),
                    );
                }

                if frame.active_from.is_none() && resp.secondary_clicked() {
                    let pos = resp.interact_pointer_pos().unwrap_or(rr.center());
                    open_menu = Some((pos, idx));
                }
            }

            if let (Some(from), Some(frect)) = (frame.active_from, frame.floating_rect)
                && let Some(rule) = rules.get(from)
            {
                show_floating_drag_card(
                    ui.ctx(),
                    egui::Id::NULL.with("cc_rule_list_float"),
                    frect,
                    frame.lift,
                    8,
                    theme,
                    |fui, inner_r| {
                        let _ = paint_priority_rule_row_contents(
                            fui, inner_r, from, rule, true, true, theme,
                        );
                    },
                );
            }
        });
    });

    if let Some((from, to)) = drag_move {
        host.reorder_custom_rule(from, to);
    }
    if let Some(idx) = toggle_idx {
        host.toggle_custom_rule(idx);
    }
    if let Some((pos, idx)) = open_menu {
        host.active_menu = Some(ActiveContextMenu::PriorityRule { anchor: pos, idx });
    }
}

fn paint_priority_rule_row_contents(
    ui: &mut Ui,
    rr: Rect,
    idx: usize,
    rule: &clashcraft_core::CustomRule,
    hovered: bool,
    is_floating: bool,
    theme: &XcodeTheme,
) -> bool {
    let grip_col = if is_floating {
        theme.accent
    } else if hovered {
        theme.secondary_label
    } else {
        theme.tertiary_label.gamma_multiply(0.55)
    };
    paint_sf_icon(
        ui.painter(),
        Rect::from_center_size(Pos2::new(rr.min.x + 18.0, rr.center().y), Vec2::splat(13.5)),
        SfIcon::GripVertical,
        grip_col,
    );

    let mut toggled = false;
    let right_r = Rect::from_min_max(
        Pos2::new(rr.max.x - 190.0, rr.min.y),
        Pos2::new(rr.max.x - 16.0, rr.max.y),
    );
    let salt = if is_floating { "flt" } else { "row" };
    ui.scope_builder(UiBuilder::new().max_rect(right_r), |ui| {
        ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
            ui.spacing_mut().item_spacing.x = 14.0;
            if swift_toggle(
                ui,
                &format!("prule_tog_{salt}_{idx}"),
                rule.enabled,
                !is_floating,
                theme,
            ) {
                toggled = true;
            }
            let pol_col = if !rule.enabled {
                theme.tertiary_label
            } else if rule.policy.eq_ignore_ascii_case("DIRECT") {
                theme.secondary_label
            } else if rule.policy.eq_ignore_ascii_case("REJECT") {
                theme.tertiary_label
            } else {
                theme.accent
            };
            ui.label(
                egui::RichText::new(&rule.policy)
                    .font(ui_font(12.5))
                    .color(pol_col),
            );
        });
    });

    let type_x = rr.min.x + 36.0;
    let type_w = 132.0;
    let pay_x = type_x + type_w;
    let pay_w = (right_r.min.x - pay_x - 12.0).max(80.0);
    let type_col = if rule.enabled {
        theme.secondary_label
    } else {
        theme.tertiary_label
    };
    let pay_col = if rule.enabled {
        theme.label
    } else {
        theme.tertiary_label
    };
    paint_col_text(ui, type_x, type_w - 8.0, rr.center().y, &rule.rule_type, true, type_col);
    paint_col_text(ui, pay_x, pay_w, rr.center().y, &rule.payload, true, pay_col);
    toggled
}

fn show_all_rules(ui: &mut Ui, host: &ClashPanelHost, theme: &XcodeTheme) {
    let full = ui.max_rect();
    let q = host.rule_search_query.trim().to_ascii_lowercase();
    let enabled_custom = host
        .settings
        .custom_rules
        .iter()
        .filter(|r| r.enabled)
        .count();

    let rows: Vec<(usize, &_)> = host
        .rules
        .iter()
        .enumerate()
        .filter(|(_, r)| {
            if q.is_empty() {
                return true;
            }
            r.rule_type.to_ascii_lowercase().contains(&q)
                || r.payload.to_ascii_lowercase().contains(&q)
                || r.proxy.to_ascii_lowercase().contains(&q)
        })
        .collect();

    let w = full.width().max(360.0);
    let pad_l = 20.0;
    let pad_r = 20.0;
    let usable = w - pad_l - pad_r;
    let c_idx = 48.0;
    let c_type = 160.0;
    let c_pol = (usable * 0.20).clamp(96.0, 180.0);
    let c_pay = (usable - c_idx - c_type - c_pol).max(120.0);

    let x_idx = full.min.x + pad_l;
    let x_type = x_idx + c_idx;
    let x_pay = x_type + c_type;
    let x_pol = x_pay + c_pay;

    let hdr_r = Rect::from_min_size(full.min, Vec2::new(w, HDR_H));
    ui.painter()
        .rect_filled(hdr_r, CornerRadius::ZERO, theme.window_bg);
    ui.painter().line_segment(
        [
            Pos2::new(hdr_r.min.x, hdr_r.max.y - 0.5),
            Pos2::new(hdr_r.max.x, hdr_r.max.y - 0.5),
        ],
        Stroke::new(1.0, theme.hairline),
    );
    paint_col_text(ui, x_idx, c_idx - 4.0, hdr_r.center().y, "#", true, theme.tertiary_label);
    paint_col_text(ui, x_type, c_type - 8.0, hdr_r.center().y, tr("Type"), false, theme.tertiary_label);
    paint_col_text(ui, x_pay, c_pay - 8.0, hdr_r.center().y, tr("Match"), false, theme.tertiary_label);
    paint_col_text(ui, x_pol, c_pol - 8.0, hdr_r.center().y, tr("Policy"), false, theme.tertiary_label);

    let body_r = Rect::from_min_max(Pos2::new(full.min.x, hdr_r.max.y), full.max);
    ui.scope_builder(UiBuilder::new().max_rect(body_r), |ui| {
        if rows.is_empty() {
            paint_swift_empty_state(
                ui,
                body_r,
                SfIcon::Branch,
                MacBadgeTone::Orange,
                tr("No rules"),
                None,
                theme,
            );
            return;
        }
        ScrollArea::vertical()
            .id_salt("cc_all_rules")
            .auto_shrink([false, false])
            .show_rows(ui, ROW_H, rows.len(), |ui, range| {
                ui.spacing_mut().item_spacing.y = 0.0;
                for pos in range {
                    let (orig_idx, r) = rows[pos];
                    let is_custom = orig_idx < enabled_custom;
                    let (rr, _) = ui.allocate_exact_size(Vec2::new(w, ROW_H), Sense::hover());
                    if pos % 2 == 1 {
                        ui.painter()
                            .rect_filled(rr, CornerRadius::ZERO, theme.table_alt_row);
                    }
                    let num_s = (orig_idx + 1).to_string();
                    let num_col = if is_custom {
                        theme.accent
                    } else {
                        theme.tertiary_label
                    };
                    let is_direct = r.proxy.eq_ignore_ascii_case("DIRECT")
                        || r.proxy.eq_ignore_ascii_case("REJECT");
                    let pol_col = if is_direct {
                        theme.tertiary_label
                    } else if is_custom {
                        theme.accent
                    } else {
                        theme.label
                    };
                    let pay_s = if r.payload.is_empty() { "*" } else { &r.payload };
                    let cy = rr.center().y;
                    paint_col_text(ui, x_idx, c_idx - 4.0, cy, &num_s, true, num_col);
                    paint_col_text(ui, x_type, c_type - 10.0, cy, &r.rule_type, true, theme.secondary_label);
                    paint_col_text(ui, x_pay, c_pay - 12.0, cy, pay_s, true, theme.label);
                    paint_col_text(ui, x_pol, c_pol - 8.0, cy, &r.proxy, false, pol_col);
                }
            });
    });
}

// ─────────────────────────────────────────────────────────────────────────────
// 06 · Logs (plain monospace colored stream, zero pill badges)
// ─────────────────────────────────────────────────────────────────────────────

pub fn show_logs_view(ui: &mut Ui, host: &mut ClashPanelHost, theme: &XcodeTheme) {
    let full = ui.max_rect();
    let q = host.log_search_query.trim().to_ascii_lowercase();
    let filter = host.log_filter_level;

    let rows: Vec<(usize, &_)> = host
        .logs
        .iter()
        .enumerate()
        .filter(|(_, e)| {
            if let Some(lvl) = filter
                && e.level != lvl
            {
                return false;
            }
            q.is_empty() || e.payload.to_ascii_lowercase().contains(&q)
        })
        .collect();

    if rows.is_empty() {
        paint_swift_empty_state(
            ui,
            full,
            SfIcon::Terminal,
            MacBadgeTone::Slate,
            tr("No logs"),
            None,
            theme,
        );
        return;
    }

    let w = full.width().max(320.0);
    let log_h = 28.0;
    let x_time = full.min.x + 20.0;
    let x_lvl = x_time + 72.0;
    let x_msg = x_lvl + 52.0;
    let msg_w = (full.max.x - 20.0 - x_msg).max(120.0);

    let mut new_sel: Option<usize> = None;
    let mut open_menu: Option<(Pos2, String)> = None;

    let log_area = Rect::from_min_max(
        Pos2::new(full.min.x, full.min.y + 6.0),
        Pos2::new(full.max.x, (full.max.y - 6.0).max(full.min.y + log_h)),
    );
    ui.scope_builder(UiBuilder::new().max_rect(log_area), |ui| {
        ScrollArea::vertical()
            .id_salt("cc_logs_stream")
            .auto_shrink([false, false])
            .stick_to_bottom(!host.log_paused)
            .show_rows(ui, log_h, rows.len(), |ui, range| {
                ui.spacing_mut().item_spacing.y = 0.0;
                for pos in range {
                    let (orig_idx, entry) = rows[pos];
                    let is_sel = host.selected_log_idx == Some(orig_idx);
                    let (rr, resp) =
                        ui.allocate_exact_size(Vec2::new(w, log_h), Sense::click());
                    if is_sel {
                        ui.painter()
                            .rect_filled(rr, CornerRadius::ZERO, theme.accent_soft);
                    } else if resp.hovered() {
                        ui.painter()
                            .rect_filled(rr, CornerRadius::ZERO, theme.table_alt_row);
                    }

                    let time_s = format_hms(entry.timestamp_secs);
                    let (lvl_s, lvl_col, msg_col) = match entry.level {
                        LogLevel::Debug => ("DBG", theme.tertiary_label, theme.secondary_label),
                        LogLevel::Info => ("INFO", theme.tertiary_label, theme.label),
                        LogLevel::Warning => ("WARN", theme.warn_text, theme.label),
                        LogLevel::Error => ("ERR", theme.danger_text, theme.danger_text),
                    };
                    let cy = rr.center().y;
                    paint_col_text(ui, x_time, 66.0, cy, &time_s, true, theme.tertiary_label);
                    paint_col_text(ui, x_lvl, 44.0, cy, lvl_s, true, lvl_col);
                    paint_col_text(ui, x_msg, msg_w, cy, &entry.payload, true, msg_col);

                    if resp.clicked() {
                        new_sel = Some(orig_idx);
                    }
                    if resp.secondary_clicked() {
                        new_sel = Some(orig_idx);
                        let pos = resp.interact_pointer_pos().unwrap_or(rr.center());
                        let line = format!("{time_s} {lvl_s} {}", entry.payload);
                        open_menu = Some((pos, line));
                    }
                }
            });
    });

    if let Some(i) = new_sel {
        host.selected_log_idx = Some(i);
    }
    if let Some((pos, line)) = open_menu {
        host.active_menu = Some(ActiveContextMenu::LogRow {
            anchor: pos,
            line_text: line,
        });
    }
}

fn format_hms(unix_secs: i64) -> String {
    if unix_secs <= 0 {
        return "--:--:--".to_owned();
    }
    let s = (unix_secs % 60).abs();
    if let Some((_, _, _, hh, mm)) = craft_win_shell::native_local_time_from_unix(unix_secs) {
        format!("{hh:02}:{mm:02}:{s:02}")
    } else {
        let day_secs = unix_secs.rem_euclid(86_400);
        format!(
            "{:02}:{:02}:{:02}",
            day_secs / 3600,
            (day_secs % 3600) / 60,
            day_secs % 60
        )
    }
}

fn paint_col_text(
    ui: &Ui,
    x: f32,
    max_w: f32,
    cy: f32,
    text: &str,
    mono: bool,
    color: Color32,
) {
    let font = if mono { mono_font(12.0) } else { ui_font(12.5) };
    let g = layout_ellipsis(ui.painter(), text, font, color, max_w.max(12.0));
    paint_centered_galley(ui.painter(), x, cy, g, color);
}

fn paint_col_text_right(
    ui: &Ui,
    right_x: f32,
    cy: f32,
    text: &str,
    mono: bool,
    color: Color32,
) {
    let font = if mono { mono_font(12.0) } else { ui_font(12.5) };
    let g = ui.painter().layout_no_wrap(text.to_owned(), font, color);
    paint_centered_galley(ui.painter(), right_x - g.size().x, cy, g, color);
}
