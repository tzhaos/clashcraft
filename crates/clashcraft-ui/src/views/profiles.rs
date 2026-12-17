//! `Subscriptions` (Profiles) view with List & Grid modes and drag-and-drop reordering.

use clashcraft_core::ProfileEntry;
use egui::{
    Align, CornerRadius, CursorIcon, Id, Layout, Pos2, Rect, Sense, Stroke, StrokeKind, Ui,
    UiBuilder, Vec2,
};

use crate::fonts::{layout_ellipsis, mono_font, paint_centered_galley, ui_font};
use crate::i18n::{format_quota, format_relative_time, tr, tr_fmt};
use crate::icons::{SfIcon, paint_sf_icon};
use crate::session::{ActiveContextMenu, AddSubscriptionDialogState, ClashPanelHost};
use crate::swift_kit::{
    SwiftButtonStyle, grouped_row_corners, paint_swift_progress_bar, swift_button,
    swift_grouped_card, swift_icon_btn,
};
use crate::views::swift_detail_scroll;
use crate::xcode_theme::XcodeTheme;

const ROW_H: f32 = 62.0;
const DRAG_KEY_SALT: &str = "cc_profile_drag_idx";

#[derive(Default)]
struct ProfileListOut {
    activate_id: Option<String>,
    update_id: Option<String>,
    reload_id: Option<String>,
    open_menu: Option<(Pos2, String)>,
    drag_swap: Option<(usize, usize)>,
}

pub fn show_profiles_view(ui: &mut Ui, host: &mut ClashPanelHost, theme: &XcodeTheme) {
    if host.profiles.is_empty() {
        let full = ui.max_rect();
        let box_r = Rect::from_center_size(full.center(), Vec2::new(220.0, 80.0));
        ui.scope_builder(UiBuilder::new().max_rect(box_r), |ui| {
            ui.vertical_centered(|ui| {
                ui.label(
                    egui::RichText::new(tr("No subscriptions"))
                        .font(ui_font(13.0))
                        .color(theme.tertiary_label),
                );
                ui.add_space(12.0);
                if swift_button(
                    ui,
                    tr("Import"),
                    SwiftButtonStyle::Prominent,
                    Some(SfIcon::Plus),
                    88.0,
                    true,
                    theme,
                ) {
                    host.add_sub_dialog = Some(AddSubscriptionDialogState::default());
                }
            });
        });
        return;
    }

    let profiles = host.profiles.clone();
    let active_id = host.settings.active_profile_id.clone();
    let grid_mode = host.settings.profiles_grid_view;
    let open_menu_id = match &host.active_menu {
        Some(ActiveContextMenu::Profile { profile_id, .. }) => Some(profile_id.clone()),
        _ => None,
    };

    let drag_key = Id::NULL.with(DRAG_KEY_SALT);
    let dragging_from: Option<usize> = ui.ctx().data_mut(|d| d.get_temp(drag_key));
    let mut out = ProfileListOut::default();

    let rctx = RenderCtx {
        active_id: active_id.as_deref(),
        open_menu_id: open_menu_id.as_deref(),
        dragging_from,
        drag_key,
    };
    swift_detail_scroll(ui, "cc_profiles_scroll", 24.0, |ui, width| {
        if grid_mode {
            render_profiles_grid(ui, width, &profiles, &rctx, theme, &mut out);
        } else {
            render_profiles_list(ui, width, &profiles, &rctx, theme, &mut out);
        }
    });

    if ui.input(|i| i.pointer.any_released()) && dragging_from.is_some() {
        ui.ctx().data_mut(|d| d.remove::<usize>(drag_key));
    }
    if let Some((from, to)) = out.drag_swap {
        host.reorder_profile(from, to);
    }
    if let Some(id) = out.activate_id {
        host.activate_profile(id);
    }
    if let Some(id) = out.update_id {
        host.update_profile(id);
    }
    if let Some(id) = out.reload_id {
        host.reload_local_profile(&id);
    }
    if let Some((pos, id)) = out.open_menu {
        host.active_menu = Some(ActiveContextMenu::Profile {
            anchor: pos,
            profile_id: id,
        });
    }
}

struct RenderCtx<'a> {
    active_id: Option<&'a str>,
    open_menu_id: Option<&'a str>,
    dragging_from: Option<usize>,
    drag_key: Id,
}

fn render_profiles_list(
    ui: &mut Ui,
    width: f32,
    profiles: &[ProfileEntry],
    rctx: &RenderCtx<'_>,
    theme: &XcodeTheme,
    out: &mut ProfileListOut,
) {
    swift_grouped_card(ui, width, theme, |ui, w| {
        let total = profiles.len();
        for (idx, prof) in profiles.iter().enumerate() {
            let is_active = rctx.active_id == Some(prof.id.as_str());
            let is_remote = prof.url.is_some();
            let has_div = idx + 1 < total;
            let menu_open = rctx.open_menu_id == Some(prof.id.as_str());
            let is_drag_src = rctx.dragging_from == Some(idx);

            let (rr, row_resp) = ui.allocate_exact_size(Vec2::new(w, ROW_H), Sense::click());
            let row_resp = row_resp.on_hover_cursor(CursorIcon::PointingHand);
            let is_drop_target = rctx.dragging_from.is_some_and(|f| f != idx)
                && ui.input(|i| i.pointer.hover_pos().is_some_and(|p| rr.contains(p)));
            if is_drag_src || is_drop_target {
                ui.painter().rect_filled(
                    rr.shrink2(Vec2::new(1.0, if idx == 0 || !has_div { 1.0 } else { 0.0 })),
                    grouped_row_corners(idx, total),
                    theme.accent_soft,
                );
            } else if row_resp.hovered() || menu_open {
                ui.painter().rect_filled(
                    rr.shrink2(Vec2::new(1.0, if idx == 0 || !has_div { 1.0 } else { 0.0 })),
                    grouped_row_corners(idx, total),
                    theme.table_alt_row,
                );
            }

            // Drag handle (left edge)
            let grip_r = Rect::from_min_size(rr.min, Vec2::new(28.0, ROW_H));
            let grip = ui
                .interact(grip_r, ui.scope_id().with(("prof_grip", &prof.id)), Sense::drag())
                .on_hover_cursor(CursorIcon::Grab);
            if grip.drag_started() {
                ui.ctx().data_mut(|d| d.insert_temp(rctx.drag_key, idx));
            }
            if is_drop_target
                && ui.input(|i| i.pointer.any_released())
                && let Some(from) = rctx.dragging_from
            {
                out.drag_swap = Some((from, idx));
            }
            if row_resp.hovered() || is_drag_src {
                paint_sf_icon(
                    ui.painter(),
                    Rect::from_center_size(Pos2::new(rr.min.x + 14.0, rr.center().y), Vec2::splat(13.0)),
                    SfIcon::GripVertical,
                    theme.tertiary_label,
                );
            }

            // Right-side controls FIRST
            let ctrl_r = Rect::from_min_max(
                Pos2::new(rr.min.x + 220.0, rr.min.y),
                Pos2::new(rr.max.x - 14.0, rr.max.y),
            );
            let mut ctrl_left = rr.max.x - 14.0;
            let mut child = ui.new_child(UiBuilder::new().max_rect(ctrl_r));
            let inner = child.with_layout(Layout::right_to_left(Align::Center), |ui| {
                ui.spacing_mut().item_spacing.x = 6.0;
                let more_pos = Pos2::new(ctrl_r.max.x - 150.0, rr.min.y + 46.0);
                if swift_icon_btn(
                    ui,
                    &format!("prof_more_{}", prof.id),
                    SfIcon::MoreHorizontal,
                    false,
                    false,
                    true,
                    theme,
                ) {
                    out.open_menu = Some((more_pos, prof.id.clone()));
                }
                if swift_icon_btn(
                    ui,
                    &format!("prof_upd_{}", prof.id),
                    SfIcon::Refresh,
                    false,
                    false,
                    true,
                    theme,
                ) {
                    if is_remote {
                        out.update_id = Some(prof.id.clone());
                    } else {
                        out.reload_id = Some(prof.id.clone());
                    }
                }
                if let Some(uinfo) = prof.userinfo
                    && uinfo.total > 0
                {
                    ui.add_space(6.0);
                    let qtxt = format_quota(uinfo.used_bytes(), uinfo.total);
                    ui.label(
                        egui::RichText::new(qtxt)
                            .font(mono_font(12.0))
                            .color(theme.secondary_label),
                    );
                    ui.add_space(4.0);
                    let (br, _) = ui.allocate_exact_size(Vec2::new(76.0, 12.0), Sense::hover());
                    paint_swift_progress_bar(
                        ui,
                        ui.painter(),
                        Rect::from_center_size(br.center(), Vec2::new(76.0, 4.0)),
                        Some(uinfo.used_fraction()),
                        theme,
                    );
                }
            });
            let used = inner.response.rect;
            if used.width() > 1.0 {
                ctrl_left = used.min.x;
            }

            // Active dot + Name + subtitle
            if is_active {
                ui.painter().circle_filled(
                    Pos2::new(rr.min.x + 32.0, rr.center().y),
                    3.8,
                    theme.accent,
                );
            }
            let text_x = rr.min.x + 48.0;
            let text_max_w = (ctrl_left - 16.0 - text_x).max(60.0);
            let ng = layout_ellipsis(ui.painter(), prof.name.clone(), ui_font(13.0), theme.label, text_max_w);
            paint_centered_galley(ui.painter(), text_x, rr.min.y + 22.0, ng, theme.label);

            let sub_s = profile_subtitle(prof);
            let sg = layout_ellipsis(ui.painter(), sub_s, ui_font(11.5), theme.tertiary_label, text_max_w);
            paint_centered_galley(ui.painter(), text_x, rr.min.y + 42.0, sg, theme.tertiary_label);

            if has_div {
                ui.painter().line_segment(
                    [
                        Pos2::new(rr.min.x + 16.0, rr.max.y - 0.5),
                        Pos2::new(rr.max.x, rr.max.y - 0.5),
                    ],
                    Stroke::new(1.0, theme.hairline),
                );
            }

            if row_resp.clicked() && !is_active {
                out.activate_id = Some(prof.id.clone());
            }
            if row_resp.secondary_clicked() {
                let pos = row_resp.interact_pointer_pos().unwrap_or(rr.center());
                out.open_menu = Some((pos, prof.id.clone()));
            }
        }
    });
}

fn render_profiles_grid(
    ui: &mut Ui,
    width: f32,
    profiles: &[ProfileEntry],
    rctx: &RenderCtx<'_>,
    theme: &XcodeTheme,
    out: &mut ProfileListOut,
) {
    let gap = 12.0;
    let cols = if width >= 660.0 {
        3
    } else if width >= 400.0 {
        2
    } else {
        1
    };
    let card_w = (width - gap * (cols - 1) as f32) / cols as f32;
    let card_h = 108.0;

    ui.spacing_mut().item_spacing.y = gap;
    for (row_i, chunk) in profiles.chunks(cols).enumerate() {
        ui.horizontal(|ui| {
            ui.spacing_mut().item_spacing.x = gap;
            for (col_i, prof) in chunk.iter().enumerate() {
                let idx = row_i * cols + col_i;
                let is_active = rctx.active_id == Some(prof.id.as_str());
                let is_remote = prof.url.is_some();
                let is_drag_src = rctx.dragging_from == Some(idx);

                let (cr, resp) = ui.allocate_exact_size(
                    Vec2::new(card_w, card_h),
                    Sense::click_and_drag(),
                );
                let resp = resp.on_hover_cursor(CursorIcon::PointingHand);
                if resp.drag_started() {
                    ui.ctx().data_mut(|d| d.insert_temp(rctx.drag_key, idx));
                }
                let is_drop_target = rctx.dragging_from.is_some_and(|f| f != idx)
                    && ui.input(|i| i.pointer.hover_pos().is_some_and(|p| cr.contains(p)));
                if is_drop_target
                    && ui.input(|i| i.pointer.any_released())
                    && let Some(from) = rctx.dragging_from
                {
                    out.drag_swap = Some((from, idx));
                }

                let (bg, stroke) = if is_drop_target || is_active {
                    (theme.accent_soft, Stroke::new(1.5, theme.accent))
                } else if is_drag_src || resp.hovered() {
                    (theme.subtle_bg, Stroke::new(1.0, theme.button_border))
                } else {
                    (theme.card_bg, Stroke::new(1.0, theme.card_border))
                };
                ui.painter()
                    .rect(cr, CornerRadius::same(10), bg, stroke, StrokeKind::Inside);

                // Top-right action icons
                let act_r = Rect::from_min_max(
                    Pos2::new(cr.max.x - 66.0, cr.min.y + 8.0),
                    Pos2::new(cr.max.x - 8.0, cr.min.y + 36.0),
                );
                let mut child = ui.new_child(UiBuilder::new().max_rect(act_r));
                child.with_layout(Layout::right_to_left(Align::Center), |ui| {
                    ui.spacing_mut().item_spacing.x = 2.0;
                    if swift_icon_btn(
                        ui,
                        &format!("pg_more_{}", prof.id),
                        SfIcon::MoreHorizontal,
                        false,
                        false,
                        true,
                        theme,
                    ) {
                        out.open_menu = Some((Pos2::new(cr.max.x - 150.0, cr.min.y + 38.0), prof.id.clone()));
                    }
                    if swift_icon_btn(
                        ui,
                        &format!("pg_upd_{}", prof.id),
                        SfIcon::Refresh,
                        false,
                        false,
                        true,
                        theme,
                    ) {
                        if is_remote {
                            out.update_id = Some(prof.id.clone());
                        } else {
                            out.reload_id = Some(prof.id.clone());
                        }
                    }
                });

                // Top-left active dot + name
                let mut nx = cr.min.x + 14.0;
                if is_active {
                    ui.painter().circle_filled(Pos2::new(nx + 3.0, cr.min.y + 22.0), 3.6, theme.accent);
                    nx += 13.0;
                }
                let name_w = (act_r.min.x - nx - 6.0).max(40.0);
                let ng = layout_ellipsis(ui.painter(), prof.name.clone(), ui_font(13.0), theme.label, name_w);
                paint_centered_galley(ui.painter(), nx, cr.min.y + 22.0, ng, theme.label);

                // Middle subtitle
                let sub_s = profile_subtitle(prof);
                let sg = layout_ellipsis(
                    ui.painter(),
                    sub_s,
                    ui_font(11.5),
                    theme.tertiary_label,
                    cr.width() - 28.0,
                );
                paint_centered_galley(ui.painter(), cr.min.x + 14.0, cr.min.y + 48.0, sg, theme.tertiary_label);

                // Bottom quota bar & text (or local file marker)
                if let Some(uinfo) = prof.userinfo
                    && uinfo.total > 0
                {
                    let qtxt = format_quota(uinfo.used_bytes(), uinfo.total);
                    let qg = ui.painter().layout_no_wrap(qtxt, mono_font(11.0), theme.secondary_label);
                    paint_centered_galley(ui.painter(), cr.min.x + 14.0, cr.max.y - 28.0, qg, theme.secondary_label);
                    let bar_r = Rect::from_min_size(
                        Pos2::new(cr.min.x + 14.0, cr.max.y - 16.0),
                        Vec2::new(cr.width() - 28.0, 4.0),
                    );
                    paint_swift_progress_bar(ui, ui.painter(), bar_r, Some(uinfo.used_fraction()), theme);
                } else {
                    let lg = ui.painter().layout_no_wrap(
                        tr("Local file").to_owned(),
                        ui_font(11.0),
                        theme.tertiary_label,
                    );
                    paint_centered_galley(ui.painter(), cr.min.x + 14.0, cr.max.y - 20.0, lg, theme.tertiary_label);
                }

                if resp.clicked() && !is_active {
                    out.activate_id = Some(prof.id.clone());
                }
                if resp.secondary_clicked() {
                    let pos = resp.interact_pointer_pos().unwrap_or(cr.center());
                    out.open_menu = Some((pos, prof.id.clone()));
                }
            }
        });
    }
}

fn profile_subtitle(prof: &ProfileEntry) -> String {
    let nodes_s = tr_fmt("{count} nodes", &[("count", &prof.node_count)]);
    let origin_s = if prof.url.is_some() {
        format_relative_time(prof.updated_at_unix)
    } else {
        tr("Local file").to_owned()
    };
    format!("{nodes_s} · {origin_s}")
}
