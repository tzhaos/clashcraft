//! Profiles & Rules center: progressive disclosure via `[ Subscriptions | Custom Rules | YAML Override ]`.

use clashcraft_core::ProfileEntry;
use egui::{
    Align, Color32, CornerRadius, Frame, Layout, Margin, Pos2, Rect, Sense, Stroke, TextEdit, Ui,
    UiBuilder, Vec2,
};

use crate::fonts::{mono_font, paint_centered_galley, paint_galley_in_rect, ui_font};
use crate::i18n::{format_bytes, format_unix_time, tr, tr_fmt};
use crate::icons::{SfIcon, paint_macos_nav_badge};
use crate::session::{AddSubscriptionDialogState, ClashPanelHost, ProfilesSubTab};
use crate::swift_kit::{
    SwiftButtonStyle, paint_swift_empty_state, paint_swift_progress_bar, swift_button,
    swift_grouped_card, swift_popup_picker, swift_section_header, swift_segmented,
    swift_text_field, swift_toggle, xcode_toolbar_icon_btn,
};
use crate::views::{FilePickTarget, swift_detail_scroll, trigger_async_file_pick};
use crate::xcode_theme::{XcodeTheme, alpha_tint};

const RULE_TYPE_OPTIONS: &[&str] = &[
    "DOMAIN-SUFFIX",
    "DOMAIN",
    "DOMAIN-KEYWORD",
    "IP-CIDR",
    "PROCESS-NAME",
];

pub fn show_profiles_view(ui: &mut Ui, host: &mut ClashPanelHost, theme: &XcodeTheme) {
    swift_detail_scroll(ui, "cc_profiles_scroll", |ui, width| {
        // Top progressive-disclosure subtab switcher + contextual actions
        ui.horizontal(|ui| {
            let tabs = [tr("Subscriptions"), tr("Custom Rules"), tr("YAML Override")];
            let cur_idx = match host.profiles_tab {
                ProfilesSubTab::Subscriptions => 0,
                ProfilesSubTab::CustomRules => 1,
                ProfilesSubTab::YamlOverride => 2,
            };
            if let Some(next_idx) =
                swift_segmented(ui, "profiles_subtab_seg", &tabs, cur_idx, 78.0, theme)
            {
                host.profiles_tab = ProfilesSubTab::ALL
                    .get(next_idx)
                    .copied()
                    .unwrap_or(ProfilesSubTab::Subscriptions);
            }

            ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                ui.spacing_mut().item_spacing.x = 8.0;
                if host.profiles_tab == ProfilesSubTab::Subscriptions {
                    if swift_button(
                        ui,
                        tr("Open Folder"),
                        SwiftButtonStyle::Bordered,
                        Some(SfIcon::Folder),
                        102.0,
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
                        94.0,
                        has_remote && host.busy_label.is_none(),
                        theme,
                    ) {
                        host.update_all_remote_profiles();
                    }
                }
            });
        });

        ui.add_space(14.0);

        match host.profiles_tab {
            ProfilesSubTab::Subscriptions => show_subscriptions_subtab(ui, width, host, theme),
            ProfilesSubTab::CustomRules => show_custom_rules_subtab(ui, width, host, theme),
            ProfilesSubTab::YamlOverride => show_yaml_override_subtab(ui, width, host, theme),
        }
    });
}

fn show_subscriptions_subtab(
    ui: &mut Ui,
    width: f32,
    host: &mut ClashPanelHost,
    theme: &XcodeTheme,
) {
    ui.horizontal(|ui| {
        ui.spacing_mut().item_spacing.x = 8.0;
        if swift_button(
            ui,
            tr("Import URL..."),
            SwiftButtonStyle::Prominent,
            Some(SfIcon::Plus),
            124.0,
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
            124.0,
            true,
            theme,
        ) {
            trigger_async_file_pick(ui.ctx(), FilePickTarget::LocalYaml);
        }
    });

    ui.add_space(12.0);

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
        let (empty_r, _) = ui.allocate_exact_size(Vec2::new(width, 260.0), Sense::hover());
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
}

fn show_custom_rules_subtab(
    ui: &mut Ui,
    width: f32,
    host: &mut ClashPanelHost,
    theme: &XcodeTheme,
) {
    swift_section_header(ui, tr("Add Rule"), theme);

    let mut policy_opts: Vec<String> = vec!["DIRECT".to_owned(), "REJECT".to_owned()];
    for g in &host.proxies.groups {
        if !g.hidden && !policy_opts.iter().any(|p| p == &g.name) {
            policy_opts.push(g.name.clone());
        }
    }
    if !policy_opts.iter().any(|p| p == "PROXY") {
        policy_opts.push("PROXY".to_owned());
    }
    let cur_pol_idx = policy_opts
        .iter()
        .position(|p| p == &host.rule_draft_policy)
        .unwrap_or(0);
    let policy_refs: Vec<&str> = policy_opts.iter().map(String::as_str).collect();

    Frame::NONE
        .fill(theme.card_bg)
        .stroke(Stroke::new(1.0, theme.card_border))
        .corner_radius(CornerRadius::same(10))
        .inner_margin(Margin::symmetric(14, 12))
        .show(ui, |ui| {
            let inner_w = (width - 28.0).max(240.0);
            ui.set_width(inner_w);
            let gap = 8.0;
            let type_w = 142.0;
            let pol_w = 118.0;
            let btn_w = 92.0;
            let pay_w = (inner_w - type_w - pol_w - btn_w - gap * 3.0).max(120.0);
            let mut submit = false;

            ui.horizontal(|ui| {
                ui.spacing_mut().item_spacing.x = gap;
                let cur_rt = host.rule_draft_type_idx.min(RULE_TYPE_OPTIONS.len() - 1);
                if let Some(next_rt) = swift_popup_picker(
                    ui,
                    "custom_rule_type_picker",
                    type_w,
                    RULE_TYPE_OPTIONS,
                    cur_rt,
                    theme,
                ) {
                    host.rule_draft_type_idx = next_rt;
                }

                let out = swift_text_field(
                    ui,
                    "custom_rule_payload",
                    &mut host.rule_draft_payload,
                    tr("Match Target"),
                    pay_w,
                    false,
                    theme,
                );
                if out.submitted {
                    submit = true;
                }

                if let Some(next_pol) = swift_popup_picker(
                    ui,
                    "custom_rule_policy_picker",
                    pol_w,
                    &policy_refs,
                    cur_pol_idx,
                    theme,
                ) && let Some(chosen) = policy_opts.get(next_pol)
                {
                    host.rule_draft_policy = chosen.clone();
                }

                let can_add = !host.rule_draft_payload.trim().is_empty();
                if swift_button(
                    ui,
                    tr("Add Rule"),
                    SwiftButtonStyle::Prominent,
                    Some(SfIcon::Plus),
                    btn_w,
                    can_add,
                    theme,
                ) {
                    submit = true;
                }
            });

            if submit && !host.rule_draft_payload.trim().is_empty() {
                let rt = RULE_TYPE_OPTIONS
                    .get(host.rule_draft_type_idx)
                    .copied()
                    .unwrap_or("DOMAIN-SUFFIX")
                    .to_owned();
                let payload = std::mem::take(&mut host.rule_draft_payload);
                let policy = host.rule_draft_policy.clone();
                host.add_custom_rule(rt, payload, policy);
            }
        });

    ui.add_space(16.0);
    swift_section_header(ui, tr("Custom Rules"), theme);

    if host.settings.custom_rules.is_empty() {
        let (er, _) = ui.allocate_exact_size(Vec2::new(width, 220.0), Sense::hover());
        let _ = paint_swift_empty_state(
            ui,
            er,
            SfIcon::Branch,
            tr("No custom rules yet"),
            tr("Custom rules always take priority over subscription rules and survive updates"),
            None,
            theme,
        );
        return;
    }

    let mut toggle_idx: Option<usize> = None;
    let mut delete_idx: Option<usize> = None;
    let rules_snapshot = host.settings.custom_rules.clone();

    swift_grouped_card(ui, width, theme, |ui, w| {
        for (idx, rule) in rules_snapshot.iter().enumerate() {
            let is_last = idx + 1 == rules_snapshot.len();
            let (rr, _) = ui.allocate_exact_size(Vec2::new(w, 42.0), Sense::hover());

            // Right controls first (delete + enable switch)
            let act_r = Rect::from_min_max(
                Pos2::new((rr.max.x - 108.0).max(rr.min.x + 120.0), rr.min.y),
                Pos2::new(rr.max.x - 14.0, rr.max.y),
            );
            ui.scope_builder(UiBuilder::new().max_rect(act_r), |ui| {
                ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                    ui.spacing_mut().item_spacing.x = 8.0;
                    if xcode_toolbar_icon_btn(
                        ui,
                        &format!("crule_del_{idx}"),
                        SfIcon::Trash,
                        tr("Delete"),
                        false,
                        true,
                        theme,
                    ) {
                        delete_idx = Some(idx);
                    }
                    if swift_toggle(ui, &format!("crule_en_{idx}"), rule.enabled, true, theme) {
                        toggle_idx = Some(idx);
                    }
                });
            });

            let p = ui.painter();
            let rt_g = p.layout_no_wrap(rule.rule_type.clone(), mono_font(10.5), theme.indigo);
            let rt_w = (rt_g.size().x + 12.0).max(74.0);
            let rt_r = Rect::from_min_size(
                Pos2::new(rr.min.x + 14.0, rr.center().y - 10.0),
                Vec2::new(rt_w, 20.0),
            );
            p.rect_filled(rt_r, CornerRadius::same(5), alpha_tint(theme.indigo, 28));
            paint_galley_in_rect(p, rt_r, rt_g, theme.indigo);

            let pol_col = if rule.policy.eq_ignore_ascii_case("DIRECT") {
                theme.green
            } else if rule.policy.eq_ignore_ascii_case("REJECT") {
                theme.red
            } else {
                theme.accent
            };
            let pol_g = p.layout_no_wrap(rule.policy.clone(), ui_font(11.0), pol_col);
            let pol_w = (pol_g.size().x + 14.0).max(52.0);
            let pol_r = Rect::from_min_size(
                Pos2::new(act_r.min.x - pol_w - 10.0, rr.center().y - 10.0),
                Vec2::new(pol_w, 20.0),
            );
            if pol_r.min.x > rt_r.max.x + 24.0 {
                p.rect_filled(pol_r, CornerRadius::same(5), alpha_tint(pol_col, 26));
                paint_galley_in_rect(p, pol_r, pol_g, pol_col);
            }

            let pay_clip = Rect::from_min_max(
                Pos2::new(rt_r.max.x + 10.0, rr.min.y),
                Pos2::new((pol_r.min.x - 10.0).max(rt_r.max.x + 24.0), rr.max.y),
            );
            let tp = ui.painter_at(pay_clip);
            let pay_col = if rule.enabled {
                theme.label
            } else {
                theme.tertiary_label
            };
            let pg = tp.layout_no_wrap(rule.payload.clone(), mono_font(12.0), pay_col);
            paint_centered_galley(&tp, rt_r.max.x + 10.0, rr.center().y, pg, pay_col);

            if !is_last {
                ui.painter().line_segment(
                    [
                        Pos2::new(rr.min.x + 14.0, rr.max.y - 0.5),
                        Pos2::new(rr.max.x, rr.max.y - 0.5),
                    ],
                    Stroke::new(1.0, theme.hairline),
                );
            }
        }
    });

    if let Some(i) = toggle_idx {
        host.toggle_custom_rule(i);
    } else if let Some(i) = delete_idx {
        host.delete_custom_rule(i);
    }
}

fn show_yaml_override_subtab(
    ui: &mut Ui,
    width: f32,
    host: &mut ClashPanelHost,
    theme: &XcodeTheme,
) {
    swift_section_header(ui, tr("Global YAML Override"), theme);

    Frame::NONE
        .fill(theme.card_bg)
        .stroke(Stroke::new(1.0, theme.card_border))
        .corner_radius(CornerRadius::same(10))
        .inner_margin(Margin::same(16))
        .show(ui, |ui| {
            let inner_w = (width - 32.0).max(220.0);
            ui.set_width(inner_w);

            ui.label(
                egui::RichText::new(tr(
                    "Top-level keys declared here (e.g. dns, sniffer, hosts) merge into runtime config and survive updates",
                ))
                .font(ui_font(12.0))
                .color(theme.secondary_label),
            );
            ui.add_space(10.0);

            let editor_bg = if theme.is_dark {
                Color32::from_rgb(0x14, 0x15, 0x18)
            } else {
                Color32::from_rgb(0xFA, 0xFA, 0xFC)
            };
            Frame::NONE
                .fill(editor_bg)
                .stroke(Stroke::new(1.0, theme.input_border))
                .corner_radius(CornerRadius::same(7))
                .inner_margin(Margin::same(10))
                .show(ui, |ui| {
                    ui.set_width((inner_w - 20.0).max(180.0));
                    ui.add(
                        TextEdit::multiline(&mut host.yaml_override_draft)
                            .id_salt("cc_yaml_override_editor")
                            .frame(Frame::NONE)
                            .font(mono_font(12.0))
                            .text_color(theme.label)
                            .desired_width(f32::INFINITY)
                            .desired_rows(12)
                            .hint_text(
                                "# Example:\n# dns:\n#   enable: true\n#   enhanced-mode: fake-ip\n#   nameserver:\n#     - 223.5.5.5\n#     - 119.29.29.29",
                            ),
                    );
                });

            ui.add_space(12.0);
            let dirty = host.yaml_override_draft != host.settings.yaml_override;
            ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                ui.spacing_mut().item_spacing.x = 8.0;
                if swift_button(
                    ui,
                    tr("Apply & Reload"),
                    SwiftButtonStyle::Prominent,
                    Some(SfIcon::Checkmark),
                    118.0,
                    dirty,
                    theme,
                ) {
                    host.apply_yaml_override();
                }
                if swift_button(
                    ui,
                    tr("Clear"),
                    SwiftButtonStyle::Bordered,
                    Some(SfIcon::Trash),
                    78.0,
                    !host.yaml_override_draft.is_empty(),
                    theme,
                ) {
                    host.yaml_override_draft.clear();
                    host.apply_yaml_override();
                }
            });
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
