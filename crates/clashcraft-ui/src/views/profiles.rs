//! Minimalist `Subscriptions` (Profiles) view (`03A/B`):
//! Single grouped card listing all profiles; click row to activate, quiet `↻ / ⋯` actions on right.

use egui::{Align, CursorIcon, Layout, Pos2, Rect, Sense, Stroke, Ui, UiBuilder, Vec2};

use crate::fonts::{layout_ellipsis, mono_font, paint_centered_galley, ui_font, ui_font_bold};
use crate::i18n::{format_quota, format_relative_time, tr, tr_fmt};
use crate::icons::SfIcon;
use crate::session::{ActiveContextMenu, AddSubscriptionDialogState, ClashPanelHost};
use crate::swift_kit::{
    SwiftButtonStyle, grouped_row_corners, paint_swift_progress_bar, swift_button,
    swift_grouped_card, swift_icon_btn,
};
use crate::views::swift_detail_scroll;
use crate::xcode_theme::XcodeTheme;

const ROW_H: f32 = 62.0;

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

    let mut activate_id: Option<String> = None;
    let mut update_id: Option<String> = None;
    let mut open_menu: Option<(Pos2, String)> = None;

    swift_detail_scroll(ui, "cc_profiles_scroll", 24.0, |ui, width| {
        swift_grouped_card(ui, width, theme, |ui, w| {
            let total = profiles.len();
            for (idx, prof) in profiles.iter().enumerate() {
                let is_active = active_id.as_deref() == Some(prof.id.as_str());
                let is_remote = prof.url.is_some();
                let has_div = idx + 1 < total;

                let (rr, row_resp) = ui.allocate_exact_size(Vec2::new(w, ROW_H), Sense::click());
                let row_resp = row_resp.on_hover_cursor(CursorIcon::PointingHand);
                let menu_open = matches!(
                    host.active_menu,
                    Some(ActiveContextMenu::Profile { ref profile_id, .. }) if profile_id == &prof.id
                );
                if row_resp.hovered() || menu_open {
                    ui.painter().rect_filled(
                        rr.shrink2(Vec2::new(1.0, if idx == 0 || !has_div { 1.0 } else { 0.0 })),
                        grouped_row_corners(idx, total),
                        theme.table_alt_row,
                    );
                }

                // Right-side controls FIRST (more `⋯`, refresh `↻`, quota text + thin bar)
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
                        open_menu = Some((more_pos, prof.id.clone()));
                    }
                    if is_remote
                        && swift_icon_btn(
                            ui,
                            &format!("prof_upd_{}", prof.id),
                            SfIcon::Refresh,
                            false,
                            false,
                            true,
                            theme,
                        )
                    {
                        update_id = Some(prof.id.clone());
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
                        let (br, _) =
                            ui.allocate_exact_size(Vec2::new(76.0, 12.0), Sense::hover());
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

                // Left active dot + Name + concise metadata (`48 节点 · 12 分钟前`)
                if is_active {
                    ui.painter().circle_filled(
                        Pos2::new(rr.min.x + 20.0, rr.center().y),
                        3.8,
                        theme.accent,
                    );
                }
                let text_x = rr.min.x + 36.0;
                let text_max_w = (ctrl_left - 16.0 - text_x).max(60.0);
                let ng = layout_ellipsis(
                    ui.painter(),
                    prof.name.clone(),
                    if is_active { ui_font_bold(13.5) } else { ui_font(13.5) },
                    theme.label,
                    text_max_w,
                );
                paint_centered_galley(ui.painter(), text_x, rr.min.y + 22.0, ng, theme.label);

                let nodes_s = tr_fmt("{count} nodes", &[("count", &prof.node_count)]);
                let origin_s = if is_remote {
                    format_relative_time(prof.updated_at_unix)
                } else {
                    tr("Local file").to_owned()
                };
                let sub_s = format!("{nodes_s} · {origin_s}");
                let sg = layout_ellipsis(
                    ui.painter(),
                    sub_s,
                    ui_font(11.5),
                    theme.tertiary_label,
                    text_max_w,
                );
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
                    activate_id = Some(prof.id.clone());
                }
                if row_resp.secondary_clicked() {
                    let pos = row_resp.interact_pointer_pos().unwrap_or(rr.center());
                    open_menu = Some((pos, prof.id.clone()));
                }
            }
        });
    });

    if let Some(id) = activate_id {
        host.activate_profile(id);
    }
    if let Some(id) = update_id {
        host.update_profile(id);
    }
    if let Some((pos, id)) = open_menu {
        host.active_menu = Some(ActiveContextMenu::Profile {
            anchor: pos,
            profile_id: id,
        });
    }
}
