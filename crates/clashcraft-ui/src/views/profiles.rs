//! Profiles & Subscriptions view: SwiftUI cards with quota bars, live import/update, and zero overlap.

use clashcraft_core::ProfileEntry;
use egui::{
    Align, Color32, CornerRadius, Frame, Layout, Margin, Pos2, Rect, Sense, Stroke, Ui, UiBuilder,
    Vec2,
};

use crate::fonts::{mono_font, paint_centered_galley, paint_galley_in_rect, ui_font};
use crate::i18n::{format_bytes, format_unix_time, tr, tr_fmt};
use crate::icons::{SfIcon, paint_macos_nav_badge};
use crate::session::{AddSubscriptionDialogState, ClashPanelHost};
use crate::swift_kit::{
    SwiftButtonStyle, paint_swift_empty_state, paint_swift_progress_bar, swift_button,
    xcode_toolbar_icon_btn,
};
use crate::views::{FilePickTarget, swift_detail_scroll, trigger_async_file_pick};
use crate::xcode_theme::{XcodeTheme, alpha_tint};

pub fn show_profiles_view(ui: &mut Ui, host: &mut ClashPanelHost, theme: &XcodeTheme) {
    swift_detail_scroll(ui, "cc_profiles_scroll", |ui, width| {
        // Top action bar
        ui.horizontal(|ui| {
            ui.spacing_mut().item_spacing.x = 8.0;
            if swift_button(
                ui,
                tr("Import URL..."),
                SwiftButtonStyle::Prominent,
                Some(SfIcon::Plus),
                126.0,
                true,
                theme,
            ) {
                host.add_sub_dialog = Some(AddSubscriptionDialogState::default());
            }
            if swift_button(
                ui,
                tr("Import YAML..."),
                SwiftButtonStyle::Bordered,
                Some(SfIcon::DocBadge),
                126.0,
                true,
                theme,
            ) {
                trigger_async_file_pick(ui.ctx(), FilePickTarget::LocalYaml);
            }

            ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                ui.spacing_mut().item_spacing.x = 8.0;
                if swift_button(
                    ui,
                    tr("Open Folder"),
                    SwiftButtonStyle::Bordered,
                    Some(SfIcon::Folder),
                    112.0,
                    true,
                    theme,
                ) {
                    let dir = host.data_dir().join("profiles");
                    let _ = std::fs::create_dir_all(&dir);
                    let dir_s = dir.to_string_lossy().into_owned();
                    let _ = craft_win_shell::native_shell_execute("open", &dir_s, None, None);
                }

                let has_remote = host.profiles.iter().any(|p| p.url.is_some());
                if swift_button(
                    ui,
                    tr("Update All"),
                    SwiftButtonStyle::Bordered,
                    Some(SfIcon::Refresh),
                    104.0,
                    has_remote && host.busy_label.is_none(),
                    theme,
                ) {
                    host.update_all_remote_profiles();
                }
            });
        });

        ui.add_space(14.0);

        let query = host.profile_search_query.trim().to_ascii_lowercase();
        let filtered: Vec<ProfileEntry> = host
            .profiles
            .iter()
            .filter(|p| {
                query.is_empty()
                    || p.name.to_ascii_lowercase().contains(&query)
                    || p.url
                        .as_deref()
                        .is_some_and(|u| u.to_ascii_lowercase().contains(&query))
            })
            .cloned()
            .collect();

        if filtered.is_empty() {
            let (empty_r, _) = ui.allocate_exact_size(Vec2::new(width, 280.0), Sense::hover());
            let cta = host.profiles.is_empty().then(|| tr("Import URL..."));
            if paint_swift_empty_state(
                ui,
                empty_r,
                SfIcon::DocBadge,
                tr("No Subscription Profiles"),
                tr("Import a remote Clash / Mihomo subscription link or a local YAML file to begin routing."),
                cta,
                theme,
            ) {
                host.add_sub_dialog = Some(AddSubscriptionDialogState::default());
            }
            return;
        }

        let active_id = host
            .settings
            .active_profile_id
            .clone()
            .or_else(|| host.profiles.first().map(|p| p.id.clone()));

        for prof in &filtered {
            let is_active = active_id.as_deref() == Some(prof.id.as_str());
            render_profile_card(ui, width, host, prof, is_active, theme);
            ui.add_space(10.0);
        }
    });
}

fn render_profile_card(
    ui: &mut Ui,
    width: f32,
    host: &mut ClashPanelHost,
    prof: &ProfileEntry,
    is_active: bool,
    theme: &XcodeTheme,
) {
    let border = if is_active {
        Stroke::new(1.5, theme.accent)
    } else {
        Stroke::new(1.0, theme.card_border)
    };
    let has_quota = prof.userinfo.is_some_and(|u| u.total > 0);
    let card_h = if has_quota { 96.0 } else { 68.0 };

    Frame::NONE
        .fill(theme.card_bg)
        .stroke(border)
        .corner_radius(CornerRadius::same(10))
        .inner_margin(Margin::ZERO)
        .show(ui, |ui| {
            let (rect, _) = ui.allocate_exact_size(Vec2::new(width, card_h), Sense::hover());

            // 1. Right action cluster rendered FIRST to guarantee zero overlap
            let act_r = Rect::from_min_max(
                Pos2::new((rect.max.x - 240.0).max(rect.min.x + 140.0), rect.min.y),
                Pos2::new(rect.max.x - 14.0, rect.min.y + 68.0),
            );
            let mut ctrl_left = rect.max.x - 14.0;
            let mut do_activate = false;
            let mut do_update = false;
            let mut do_delete = false;

            ui.scope_builder(UiBuilder::new().max_rect(act_r), |ui| {
                let inner = ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                    ui.spacing_mut().item_spacing.x = 6.0;
                    if xcode_toolbar_icon_btn(
                        ui,
                        &format!("prof_del_{}", prof.id),
                        SfIcon::Trash,
                        tr("Delete"),
                        false,
                        true,
                        theme,
                    ) {
                        do_delete = true;
                    }
                    if prof.url.is_some()
                        && swift_button(
                            ui,
                            tr("Update"),
                            SwiftButtonStyle::Bordered,
                            None,
                            68.0,
                            host.busy_label.is_none(),
                            theme,
                        )
                    {
                        do_update = true;
                    }
                    if !is_active
                        && swift_button(
                            ui,
                            tr("Use"),
                            SwiftButtonStyle::Prominent,
                            None,
                            64.0,
                            true,
                            theme,
                        )
                    {
                        do_activate = true;
                    }
                });
                let used = inner.response.rect;
                if used.width() > 1.0 && used.min.x < ctrl_left {
                    ctrl_left = used.min.x;
                }
            });

            // 2. Left icon badge + title + active pill + subtitle
            let p = ui.painter();
            let badge_r = Rect::from_center_size(
                Pos2::new(rect.min.x + 28.0, rect.min.y + 34.0),
                Vec2::splat(30.0),
            );
            let (badge_col, badge_ic) = if prof.url.is_some() {
                (if is_active { theme.accent } else { theme.orange }, SfIcon::Link)
            } else {
                (if is_active { theme.accent } else { theme.indigo }, SfIcon::DocBadge)
            };
            paint_macos_nav_badge(p, badge_r, badge_col, Color32::WHITE, badge_ic);

            let text_left = badge_r.max.x + 12.0;
            let text_right = (ctrl_left - 14.0).max(text_left + 48.0);

            let clip_top = Rect::from_min_max(
                Pos2::new(text_left, rect.min.y + 8.0),
                Pos2::new(text_right, rect.min.y + 34.0),
            );
            let tp = ui.painter_at(clip_top);
            let ng = tp.layout_no_wrap(prof.name.clone(), ui_font(13.5), theme.label);
            let name_w = ng.size().x;
            paint_centered_galley(&tp, text_left, rect.min.y + 23.0, ng, theme.label);

            if is_active {
                let ag = p.layout_no_wrap(tr("Active").to_owned(), ui_font(10.5), theme.green);
                let aw = ag.size().x + 12.0;
                let ar = Rect::from_min_size(
                    Pos2::new(text_left + name_w + 8.0, rect.min.y + 14.0),
                    Vec2::new(aw, 18.0),
                );
                if ar.max.x <= text_right {
                    p.rect_filled(ar, CornerRadius::same(5), alpha_tint(theme.green, 30));
                    paint_galley_in_rect(p, ar, ag, theme.green);
                }
            }

            let kind = if prof.url.is_some() {
                tr("Subscription")
            } else {
                tr("Local YAML")
            };
            let nodes_s = tr_fmt("{0} nodes", &[("0", &prof.node_count.to_string())]);
            let upd_s = tr_fmt(
                "Updated {0}",
                &[("0", &format_unix_time(prof.updated_at_unix))],
            );
            let meta_line = format!("{kind} · {nodes_s} · {upd_s}");
            let clip_sub = Rect::from_min_max(
                Pos2::new(text_left, rect.min.y + 34.0),
                Pos2::new(text_right, rect.min.y + 56.0),
            );
            let sp = ui.painter_at(clip_sub);
            let mg = sp.layout_no_wrap(meta_line, ui_font(11.5), theme.secondary_label);
            paint_centered_galley(&sp, text_left, rect.min.y + 44.0, mg, theme.secondary_label);

            // 3. Subscription quota progress bar row
            if let Some(info) = prof.userinfo
                && info.total > 0
            {
                let bar_r = Rect::from_min_max(
                    Pos2::new(text_left, rect.min.y + 64.0),
                    Pos2::new(rect.max.x - 16.0, rect.min.y + 70.0),
                );
                paint_swift_progress_bar(ui, ui.painter(), bar_r, Some(info.used_fraction()), theme);

                let quota_txt = if let Some(exp) = info.expire_unix {
                    let exp_s = tr_fmt("Expires {0}", &[("0", &format_unix_time(exp))]);
                    format!(
                        "{}: {} / {} · {exp_s}",
                        tr("Quota Used"),
                        format_bytes(info.used_bytes()),
                        format_bytes(info.total)
                    )
                } else {
                    format!(
                        "{}: {} / {}",
                        tr("Quota Used"),
                        format_bytes(info.used_bytes()),
                        format_bytes(info.total)
                    )
                };
                let qg = ui.painter().layout_no_wrap(
                    quota_txt,
                    mono_font(10.5),
                    theme.secondary_label,
                );
                paint_centered_galley(
                    ui.painter(),
                    text_left,
                    rect.min.y + 82.0,
                    qg,
                    theme.secondary_label,
                );
            }

            if do_activate {
                host.activate_profile(prof.id.clone());
            } else if do_update {
                host.update_profile(prof.id.clone());
            } else if do_delete {
                host.delete_profile(&prof.id);
            }
        });
}
