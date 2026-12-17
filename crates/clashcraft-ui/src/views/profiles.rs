//! `Subscriptions` (Profiles) view with List & Grid modes and macOS FLIP spring drag-and-drop reordering.

use clashcraft_core::ProfileEntry;
use egui::{
    Align, CornerRadius, CursorIcon, Id, Layout, Pos2, Rect, Sense, Stroke, StrokeKind, Ui,
    UiBuilder, Vec2,
};

use crate::fonts::{layout_ellipsis, mono_font, paint_centered_galley, ui_font};
use crate::i18n::{format_quota, format_relative_time, tr, tr_fmt};
use crate::icons::{MacBadgeTone, SfIcon, paint_sf_icon};
use crate::reorder::{paint_drop_placeholder, show_floating_drag_card, step_reorder};
use crate::session::{ActiveContextMenu, AddSubscriptionDialogState, ClashPanelHost};
use crate::swift_kit::{
    grouped_row_corners, paint_swift_empty_state, paint_swift_progress_bar, swift_grouped_card,
    swift_icon_btn,
};
use crate::views::swift_detail_scroll;
use crate::xcode_theme::XcodeTheme;

const ROW_H: f32 = 62.0;
const LIST_REORDER_KEY: &str = "cc_profile_list_flip_reorder";
const GRID_REORDER_KEY: &str = "cc_profile_grid_flip_reorder";

#[derive(Default)]
struct ProfileListOut {
    activate_id: Option<String>,
    update_id: Option<String>,
    reload_id: Option<String>,
    open_menu: Option<(Pos2, String)>,
    drag_move: Option<(usize, usize)>,
}

pub fn show_profiles_view(ui: &mut Ui, host: &mut ClashPanelHost, theme: &XcodeTheme) {
    if host.profiles.is_empty() {
        let full = ui.max_rect();
        if paint_swift_empty_state(
            ui,
            full,
            SfIcon::Layers,
            MacBadgeTone::Indigo,
            tr("No subscriptions"),
            Some(tr("Import")),
            theme,
        ) {
            host.add_sub_dialog = Some(AddSubscriptionDialogState::default());
        }
        return;
    }

    let profiles = host.profiles.clone();
    let active_id = host.settings.active_profile_id.clone();
    let grid_mode = host.settings.profiles_grid_view;
    let open_menu_id = match &host.active_menu {
        Some(ActiveContextMenu::Profile { profile_id, .. }) => Some(profile_id.clone()),
        _ => None,
    };

    let mut out = ProfileListOut::default();
    let rctx = RenderCtx {
        active_id: active_id.as_deref(),
        open_menu_id: open_menu_id.as_deref(),
    };
    swift_detail_scroll(ui, "cc_profiles_scroll", 24.0, |ui, width| {
        if grid_mode {
            render_profiles_grid(ui, width, &profiles, &rctx, theme, &mut out);
        } else {
            render_profiles_list(ui, width, &profiles, &rctx, theme, &mut out);
        }
    });

    if let Some((from, to)) = out.drag_move {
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
}

fn render_profiles_list(
    ui: &mut Ui,
    width: f32,
    profiles: &[ProfileEntry],
    rctx: &RenderCtx<'_>,
    theme: &XcodeTheme,
    out: &mut ProfileListOut,
) {
    let keys: Vec<String> = profiles.iter().map(|p| p.id.clone()).collect();
    let press_origin = ui.input(|i| i.pointer.press_origin());
    let hover_pos = ui.input(|i| i.pointer.hover_pos());

    swift_grouped_card(ui, width, theme, |ui, w| {
        let total = profiles.len();
        let mut slot_rects = Vec::with_capacity(total);
        let mut resps = Vec::with_capacity(total);
        let mut started = None;

        for (idx, prof) in profiles.iter().enumerate() {
            let id = ui.scope_id().with(("prof_row_slot", &prof.id));
            let (sr, _) = ui.allocate_exact_size(Vec2::new(w, ROW_H), Sense::hover());
            let resp = ui.interact(sr, id, Sense::click_and_drag());
            // Exclude right-hand Refresh / More buttons (`68px`) from starting a row drag
            let btn_zone = Rect::from_min_max(Pos2::new(sr.max.x - 78.0, sr.min.y), sr.max);
            if resp.drag_started() && press_origin.is_none_or(|p| !btn_zone.contains(p)) {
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
            Id::NULL.with(LIST_REORDER_KEY),
            &keys,
            &slot_rects,
            started,
            false,
        );
        out.drag_move = frame.committed_move;

        if let Some(target) = frame.target_slot {
            paint_drop_placeholder(ui.painter(), slot_rects[target], false, theme);
        }

        for (idx, prof) in profiles.iter().enumerate() {
            if frame.active_from == Some(idx) {
                continue;
            }
            let rr = frame.item_rects[idx];
            let row_resp = &resps[idx];
            let is_active = rctx.active_id == Some(prof.id.as_str());
            let menu_open = rctx.open_menu_id == Some(prof.id.as_str());
            let displaced = (rr.min.y - slot_rects[idx].min.y).abs() > 0.6;
            let hovered = frame.active_from.is_none() && row_resp.hovered();

            if frame.active_from.is_none()
                && let Some(hp) = hover_pos
                && rr.contains(hp)
            {
                let grip_zone = Rect::from_min_size(rr.min, Vec2::new(30.0, ROW_H));
                let btn_zone = Rect::from_min_max(Pos2::new(rr.max.x - 78.0, rr.min.y), rr.max);
                if grip_zone.contains(hp) {
                    ui.ctx().set_cursor_icon(CursorIcon::Grab);
                } else if !btn_zone.contains(hp) {
                    ui.ctx().set_cursor_icon(CursorIcon::PointingHand);
                }
            }

            if displaced {
                ui.painter().rect_filled(
                    rr.shrink2(Vec2::new(1.0, 0.5)),
                    CornerRadius::same(8),
                    theme.card_bg,
                );
            } else if hovered || menu_open {
                let has_div = idx + 1 < total;
                ui.painter().rect_filled(
                    rr.shrink2(Vec2::new(1.0, if idx == 0 || !has_div { 1.0 } else { 0.0 })),
                    grouped_row_corners(idx, total),
                    theme.table_alt_row,
                );
            }

            paint_profile_list_row_contents(
                ui,
                rr,
                prof,
                CardVisualFlags {
                    is_active,
                    hovered,
                    is_floating: false,
                    interactive_buttons: frame.active_from.is_none(),
                },
                theme,
                out,
            );

            let has_div = idx + 1 < total;
            if has_div && frame.active_from.is_none() && !displaced {
                ui.painter().line_segment(
                    [
                        Pos2::new(rr.min.x + 16.0, rr.max.y - 0.5),
                        Pos2::new(rr.max.x, rr.max.y - 0.5),
                    ],
                    Stroke::new(1.0, theme.hairline),
                );
            }

            if frame.active_from.is_none() {
                if row_resp.clicked() && !is_active {
                    out.activate_id = Some(prof.id.clone());
                }
                if row_resp.secondary_clicked() {
                    let pos = row_resp.interact_pointer_pos().unwrap_or(rr.center());
                    out.open_menu = Some((pos, prof.id.clone()));
                }
            }
        }

        if let (Some(from), Some(frect)) = (frame.active_from, frame.floating_rect)
            && let Some(prof) = profiles.get(from)
        {
            let is_active = rctx.active_id == Some(prof.id.as_str());
            let mut dummy_out = ProfileListOut::default();
            show_floating_drag_card(
                ui.ctx(),
                Id::NULL.with("cc_prof_list_float"),
                frect,
                frame.lift,
                9,
                theme,
                |fui, inner_r| {
                    paint_profile_list_row_contents(
                        fui,
                        inner_r,
                        prof,
                        CardVisualFlags {
                            is_active,
                            hovered: true,
                            is_floating: true,
                            interactive_buttons: false,
                        },
                        theme,
                        &mut dummy_out,
                    );
                },
            );
        }
    });
}

fn paint_profile_list_row_contents(
    ui: &mut Ui,
    rr: Rect,
    prof: &ProfileEntry,
    flags: CardVisualFlags,
    theme: &XcodeTheme,
    out: &mut ProfileListOut,
) {
    let is_remote = prof.url.is_some();
    let grip_col = if flags.is_floating {
        theme.accent
    } else if flags.hovered {
        theme.secondary_label
    } else {
        theme.tertiary_label.gamma_multiply(0.55)
    };
    paint_sf_icon(
        ui.painter(),
        Rect::from_center_size(Pos2::new(rr.min.x + 15.0, rr.center().y), Vec2::splat(13.5)),
        SfIcon::GripVertical,
        grip_col,
    );

    let ctrl_r = Rect::from_min_max(
        Pos2::new(rr.min.x + 220.0, rr.min.y),
        Pos2::new(rr.max.x - 14.0, rr.max.y),
    );
    let mut ctrl_left = rr.max.x - 14.0;
    let salt_suffix = if flags.is_floating { "flt" } else { "row" };
    let mut child = ui.new_child(UiBuilder::new().max_rect(ctrl_r));
    let inner = child.with_layout(Layout::right_to_left(Align::Center), |ui| {
        ui.spacing_mut().item_spacing.x = 6.0;
        let more_pos = Pos2::new(ctrl_r.max.x - 150.0, rr.min.y + 46.0);
        if swift_icon_btn(
            ui,
            &format!("prof_more_{}_{}", salt_suffix, prof.id),
            SfIcon::MoreHorizontal,
            false,
            false,
            flags.interactive_buttons,
            theme,
        ) && flags.interactive_buttons
        {
            out.open_menu = Some((more_pos, prof.id.clone()));
        }
        if swift_icon_btn(
            ui,
            &format!("prof_upd_{}_{}", salt_suffix, prof.id),
            SfIcon::Refresh,
            false,
            false,
            flags.interactive_buttons,
            theme,
        ) && flags.interactive_buttons
        {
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

    if flags.is_active {
        ui.painter().circle_filled(
            Pos2::new(rr.min.x + 33.0, rr.center().y),
            3.8,
            theme.accent,
        );
    }
    let text_x = rr.min.x + 48.0;
    let text_max_w = (ctrl_left - 16.0 - text_x).max(60.0);
    let ng = layout_ellipsis(
        ui.painter(),
        prof.name.clone(),
        ui_font(13.0),
        theme.label,
        text_max_w,
    );
    paint_centered_galley(ui.painter(), text_x, rr.min.y + 22.0, ng, theme.label);

    let sub_s = profile_subtitle(prof);
    let sg = layout_ellipsis(
        ui.painter(),
        sub_s,
        ui_font(11.5),
        theme.tertiary_label,
        text_max_w,
    );
    paint_centered_galley(
        ui.painter(),
        text_x,
        rr.min.y + 42.0,
        sg,
        theme.tertiary_label,
    );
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
    let rows_count = profiles.len().div_ceil(cols);
    let total_h = rows_count as f32 * card_h + (rows_count.saturating_sub(1)) as f32 * gap;

    let (grid_rect, _) = ui.allocate_exact_size(Vec2::new(width, total_h), Sense::hover());
    let keys: Vec<String> = profiles.iter().map(|p| p.id.clone()).collect();
    let press_origin = ui.input(|i| i.pointer.press_origin());
    let hover_pos = ui.input(|i| i.pointer.hover_pos());

    let mut slot_rects = Vec::with_capacity(profiles.len());
    let mut resps = Vec::with_capacity(profiles.len());
    let mut started = None;

    for (idx, prof) in profiles.iter().enumerate() {
        let row_i = idx / cols;
        let col_i = idx % cols;
        let min_p = Pos2::new(
            grid_rect.min.x + col_i as f32 * (card_w + gap),
            grid_rect.min.y + row_i as f32 * (card_h + gap),
        );
        let sr = Rect::from_min_size(min_p, Vec2::new(card_w, card_h));
        let id = ui.scope_id().with(("pg_card_slot", &prof.id));
        let resp = ui.interact(sr, id, Sense::click_and_drag());
        let act_zone = Rect::from_min_max(
            Pos2::new(sr.max.x - 68.0, sr.min.y + 6.0),
            Pos2::new(sr.max.x - 6.0, sr.min.y + 38.0),
        );
        if resp.drag_started() && press_origin.is_none_or(|p| !act_zone.contains(p)) {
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
        Id::NULL.with(GRID_REORDER_KEY),
        &keys,
        &slot_rects,
        started,
        true,
    );
    out.drag_move = frame.committed_move;

    if let Some(target) = frame.target_slot {
        paint_drop_placeholder(ui.painter(), slot_rects[target], true, theme);
    }

    for (idx, prof) in profiles.iter().enumerate() {
        if frame.active_from == Some(idx) {
            continue;
        }
        let cr = frame.item_rects[idx];
        let resp = &resps[idx];
        let is_active = rctx.active_id == Some(prof.id.as_str());
        let hovered = frame.active_from.is_none() && resp.hovered();

        if frame.active_from.is_none()
            && let Some(hp) = hover_pos
            && cr.contains(hp)
        {
            let grip_zone = Rect::from_min_size(cr.min, Vec2::new(28.0, 38.0));
            let act_zone = Rect::from_min_max(
                Pos2::new(cr.max.x - 68.0, cr.min.y + 6.0),
                Pos2::new(cr.max.x - 6.0, cr.min.y + 38.0),
            );
            if grip_zone.contains(hp) {
                ui.ctx().set_cursor_icon(CursorIcon::Grab);
            } else if !act_zone.contains(hp) {
                ui.ctx().set_cursor_icon(CursorIcon::PointingHand);
            }
        }

        let (bg, stroke) = if is_active {
            (theme.accent_soft, Stroke::new(1.5, theme.accent))
        } else if hovered {
            (theme.subtle_bg, Stroke::new(1.0, theme.button_border))
        } else {
            (theme.card_bg, Stroke::new(1.0, theme.card_border))
        };
        ui.painter()
            .rect(cr, CornerRadius::same(10), bg, stroke, StrokeKind::Inside);

        paint_profile_grid_card_contents(
            ui,
            cr,
            prof,
            CardVisualFlags {
                is_active,
                hovered,
                is_floating: false,
                interactive_buttons: frame.active_from.is_none(),
            },
            theme,
            out,
        );

        if frame.active_from.is_none() {
            if resp.clicked() && !is_active {
                out.activate_id = Some(prof.id.clone());
            }
            if resp.secondary_clicked() {
                let pos = resp.interact_pointer_pos().unwrap_or(cr.center());
                out.open_menu = Some((pos, prof.id.clone()));
            }
        }
    }

    if let (Some(from), Some(frect)) = (frame.active_from, frame.floating_rect)
        && let Some(prof) = profiles.get(from)
    {
        let is_active = rctx.active_id == Some(prof.id.as_str());
        let mut dummy_out = ProfileListOut::default();
        show_floating_drag_card(
            ui.ctx(),
            Id::NULL.with("cc_prof_grid_float"),
            frect,
            frame.lift,
            10,
            theme,
            |fui, inner_r| {
                paint_profile_grid_card_contents(
                    fui,
                    inner_r,
                    prof,
                    CardVisualFlags {
                        is_active,
                        hovered: true,
                        is_floating: true,
                        interactive_buttons: false,
                    },
                    theme,
                    &mut dummy_out,
                );
            },
        );
    }
}

#[derive(Clone, Copy)]
struct CardVisualFlags {
    is_active: bool,
    hovered: bool,
    is_floating: bool,
    interactive_buttons: bool,
}

fn paint_profile_grid_card_contents(
    ui: &mut Ui,
    cr: Rect,
    prof: &ProfileEntry,
    flags: CardVisualFlags,
    theme: &XcodeTheme,
    out: &mut ProfileListOut,
) {
    let is_remote = prof.url.is_some();

    // Top-left GripVertical handle (always subtly visible so Grid drag-and-drop is discoverable)
    let grip_col = if flags.is_floating {
        theme.accent
    } else if flags.hovered {
        theme.secondary_label
    } else {
        theme.tertiary_label.gamma_multiply(0.58)
    };
    paint_sf_icon(
        ui.painter(),
        Rect::from_center_size(Pos2::new(cr.min.x + 13.5, cr.min.y + 22.0), Vec2::splat(13.0)),
        SfIcon::GripVertical,
        grip_col,
    );

    // Top-right action icons
    let act_r = Rect::from_min_max(
        Pos2::new(cr.max.x - 66.0, cr.min.y + 8.0),
        Pos2::new(cr.max.x - 8.0, cr.min.y + 36.0),
    );
    let salt_suffix = if flags.is_floating { "flt" } else { "grd" };
    let mut child = ui.new_child(UiBuilder::new().max_rect(act_r));
    child.with_layout(Layout::right_to_left(Align::Center), |ui| {
        ui.spacing_mut().item_spacing.x = 2.0;
        if swift_icon_btn(
            ui,
            &format!("pg_more_{}_{}", salt_suffix, prof.id),
            SfIcon::MoreHorizontal,
            false,
            false,
            flags.interactive_buttons,
            theme,
        ) && flags.interactive_buttons
        {
            out.open_menu = Some((Pos2::new(cr.max.x - 150.0, cr.min.y + 38.0), prof.id.clone()));
        }
        if swift_icon_btn(
            ui,
            &format!("pg_upd_{}_{}", salt_suffix, prof.id),
            SfIcon::Refresh,
            false,
            false,
            flags.interactive_buttons,
            theme,
        ) && flags.interactive_buttons
        {
            if is_remote {
                out.update_id = Some(prof.id.clone());
            } else {
                out.reload_id = Some(prof.id.clone());
            }
        }
    });

    // Active dot + title right after the grip icon
    let mut nx = cr.min.x + 25.5;
    if flags.is_active {
        ui.painter()
            .circle_filled(Pos2::new(nx + 3.0, cr.min.y + 22.0), 3.6, theme.accent);
        nx += 12.5;
    }
    let name_w = (act_r.min.x - nx - 6.0).max(40.0);
    let ng = layout_ellipsis(
        ui.painter(),
        prof.name.clone(),
        ui_font(13.0),
        theme.label,
        name_w,
    );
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
    paint_centered_galley(
        ui.painter(),
        cr.min.x + 14.0,
        cr.min.y + 50.0,
        sg,
        theme.tertiary_label,
    );

    // Bottom quota bar & text (or local file marker)
    if let Some(uinfo) = prof.userinfo
        && uinfo.total > 0
    {
        let qtxt = format_quota(uinfo.used_bytes(), uinfo.total);
        let qg = ui
            .painter()
            .layout_no_wrap(qtxt, mono_font(11.0), theme.secondary_label);
        paint_centered_galley(
            ui.painter(),
            cr.min.x + 14.0,
            cr.max.y - 28.0,
            qg,
            theme.secondary_label,
        );
        let bar_r = Rect::from_min_size(
            Pos2::new(cr.min.x + 14.0, cr.max.y - 16.0),
            Vec2::new(cr.width() - 28.0, 4.0),
        );
        paint_swift_progress_bar(
            ui,
            ui.painter(),
            bar_r,
            Some(uinfo.used_fraction()),
            theme,
        );
    } else {
        let lg = ui.painter().layout_no_wrap(
            tr("Local file").to_owned(),
            ui_font(11.0),
            theme.tertiary_label,
        );
        paint_centered_galley(
            ui.painter(),
            cr.min.x + 14.0,
            cr.max.y - 20.0,
            lg,
            theme.tertiary_label,
        );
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
