//! Proxies view: SwiftUI `DisclosureGroup` policy cards & responsive latency-coded node grid.

use clashcraft_core::{CoreState, ProxyGroup};
use egui::{
    Align, Color32, CornerRadius, CursorIcon, Frame, Layout, Margin, Pos2, Rect, Sense, Stroke,
    StrokeKind, Ui, UiBuilder, Vec2,
};

use crate::fonts::{mono_font, paint_centered_galley, paint_galley_in_rect, ui_font};
use crate::i18n::{tr, tr_fmt};
use crate::icons::{SfIcon, paint_sf_icon};
use crate::session::{ClashPanelHost, ProxySortMode};
use crate::swift_kit::{
    SwiftButtonStyle, paint_swift_empty_state, paint_swift_spinner, swift_button,
    swift_popup_picker, xcode_toolbar_icon_btn,
};
use crate::views::swift_detail_scroll;
use crate::xcode_theme::XcodeTheme;

pub fn show_proxies_view(ui: &mut Ui, host: &mut ClashPanelHost, theme: &XcodeTheme) {
    if let CoreState::Error(ref err) = host.core_state
        && host.proxies.groups.is_empty()
    {
        let rect = ui.max_rect();
        if paint_swift_empty_state(
            ui,
            rect,
            SfIcon::Network,
            tr("Proxy Engine Error"),
            err,
            Some(tr("Retry")),
            theme,
        ) {
            host.start_core();
        }
        return;
    }

    if matches!(host.core_state, CoreState::Starting) && host.proxies.groups.is_empty() {
        let rect = ui.max_rect();
        let _ = paint_swift_empty_state(
            ui,
            rect,
            SfIcon::Network,
            tr("Loading proxy groups..."),
            "",
            None,
            theme,
        );
        return;
    }

    let visible_groups: Vec<ProxyGroup> = host
        .proxies
        .groups
        .iter()
        .filter(|g| !g.hidden)
        .cloned()
        .collect();

    if visible_groups.is_empty() {
        let rect = ui.max_rect();
        let _ = paint_swift_empty_state(
            ui,
            rect,
            SfIcon::Network,
            tr("No proxy groups in active profile"),
            tr("Import a remote Clash / Mihomo subscription link or a local YAML file to begin routing."),
            None,
            theme,
        );
        return;
    }

    swift_detail_scroll(ui, "cc_proxies_scroll", |ui, width| {
        // Top SwiftUI filter & sort bar
        ui.horizontal(|ui| {
            let count_s = visible_groups.len().to_string();
            ui.label(
                egui::RichText::new(format!("{} ({count_s})", tr("Proxies")))
                    .font(ui_font(15.0))
                    .strong()
                    .color(theme.label),
            );

            ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                ui.spacing_mut().item_spacing.x = 8.0;
                let first_group = host
                    .selected_group
                    .clone()
                    .or_else(|| visible_groups.first().map(|g| g.name.clone()));
                let busy = host.testing_group.is_some();
                let test_lbl = if busy {
                    tr("Testing...")
                } else {
                    tr("Test All")
                };
                if swift_button(
                    ui,
                    test_lbl,
                    SwiftButtonStyle::Bordered,
                    Some(SfIcon::Bolt),
                    96.0,
                    !busy && first_group.is_some(),
                    theme,
                ) && let Some(g) = first_group
                {
                    host.test_group_delay(g);
                }

                let sort_opts = [
                    tr("Sort: Default"),
                    tr("Sort: Latency"),
                    tr("Sort: Name"),
                ];
                let cur_idx = match host.proxy_sort_mode {
                    ProxySortMode::Default => 0,
                    ProxySortMode::Latency => 1,
                    ProxySortMode::Name => 2,
                };
                if let Some(picked) =
                    swift_popup_picker(ui, "proxies_sort_picker", 142.0, &sort_opts, cur_idx, theme)
                {
                    host.proxy_sort_mode = ProxySortMode::ALL
                        .get(picked)
                        .copied()
                        .unwrap_or(ProxySortMode::Default);
                }

                let hide_bad = host.settings.hide_unavailable_nodes;
                if swift_button(
                    ui,
                    tr("Hide Unavailable"),
                    if hide_bad {
                        SwiftButtonStyle::Prominent
                    } else {
                        SwiftButtonStyle::Bordered
                    },
                    None,
                    86.0,
                    true,
                    theme,
                ) {
                    host.settings.hide_unavailable_nodes = !hide_bad;
                    host.save_settings();
                }
            });
        });

        ui.add_space(12.0);
        let query = host.node_search_query.trim().to_ascii_lowercase();
        let hide_unavailable = host.settings.hide_unavailable_nodes;
        let mut rendered_any = false;

        for group in &visible_groups {
            let mut node_names: Vec<String> = group
                .all
                .iter()
                .filter(|n| {
                    let matches_query = query.is_empty()
                        || n.to_ascii_lowercase().contains(&query)
                        || group.name.to_ascii_lowercase().contains(&query);
                    let keep_avail = !hide_unavailable
                        || **n == group.now
                        || !host.failed_delay_nodes.contains(*n);
                    matches_query && keep_avail
                })
                .cloned()
                .collect();

            if node_names.is_empty() && !query.is_empty() {
                continue;
            }
            rendered_any = true;

            match host.proxy_sort_mode {
                ProxySortMode::Default => {}
                ProxySortMode::Name => node_names.sort(),
                ProxySortMode::Latency => node_names.sort_by_key(|n| {
                    host.proxies
                        .nodes
                        .get(n)
                        .and_then(|item| item.delay_ms)
                        .unwrap_or(u32::MAX)
                }),
            }

            render_proxy_group_card(ui, width, host, group, &node_names, theme);
            ui.add_space(12.0);
        }

        if !rendered_any {
            let (empty_r, _) = ui.allocate_exact_size(Vec2::new(width, 220.0), Sense::hover());
            let _ = paint_swift_empty_state(
                ui,
                empty_r,
                SfIcon::Search,
                tr("No matching proxy nodes"),
                "",
                None,
                theme,
            );
        }
    });
}

fn render_proxy_group_card(
    ui: &mut Ui,
    width: f32,
    host: &mut ClashPanelHost,
    group: &ProxyGroup,
    node_names: &[String],
    theme: &XcodeTheme,
) {
    let is_collapsed = host.collapsed_groups.contains(&group.name);
    let is_testing_grp = host.testing_group.as_deref() == Some(group.name.as_str());

    Frame::NONE
        .fill(theme.card_bg)
        .stroke(Stroke::new(1.0, theme.card_border))
        .corner_radius(CornerRadius::same(10))
        .inner_margin(Margin::ZERO)
        .show(ui, |ui| {
            ui.set_width(width);
            ui.spacing_mut().item_spacing.y = 0.0;

            // Group Disclosure Header (`44px`)
            let (hdr_r, _) = ui.allocate_exact_size(Vec2::new(width, 44.0), Sense::hover());

            // Right test button first
            let btn_rect = Rect::from_center_size(
                Pos2::new(hdr_r.max.x - 24.0, hdr_r.center().y),
                Vec2::splat(28.0),
            );
            let mut test_clicked = false;
            ui.scope_builder(UiBuilder::new().max_rect(btn_rect), |ui| {
                if is_testing_grp {
                    let (sr, _) = ui.allocate_exact_size(Vec2::splat(28.0), Sense::hover());
                    paint_swift_spinner(ui, ui.painter(), sr.center(), 6.5, theme.accent);
                } else if xcode_toolbar_icon_btn(
                    ui,
                    &format!("grp_bolt_{}", group.name),
                    SfIcon::Bolt,
                    tr("Test Latency"),
                    false,
                    true,
                    theme,
                ) {
                    test_clicked = true;
                }
            });

            // Clickable header left zone for collapse/expand
            let toggle_zone = Rect::from_min_max(
                hdr_r.min,
                Pos2::new((btn_rect.min.x - 6.0).max(hdr_r.min.x + 80.0), hdr_r.max.y),
            );
            let hdr_resp = ui
                .interact(
                    toggle_zone,
                    ui.scope_id().with(("cc_grp_hdr", &group.name)),
                    Sense::click(),
                )
                .on_hover_cursor(CursorIcon::PointingHand);
            if hdr_resp.hovered() {
                ui.painter()
                    .rect_filled(toggle_zone, CornerRadius::same(10), theme.hover_bg);
            }

            let p = ui.painter();
            let chev_ic = if is_collapsed {
                SfIcon::ChevronRight
            } else {
                SfIcon::ChevronDown
            };
            paint_sf_icon(
                p,
                Rect::from_center_size(
                    Pos2::new(hdr_r.min.x + 18.0, hdr_r.center().y),
                    Vec2::splat(12.5),
                ),
                chev_ic,
                theme.secondary_label,
            );

            let name_g = p.layout_no_wrap(group.name.clone(), ui_font(13.5), theme.label);
            let name_x = hdr_r.min.x + 32.0;
            let name_end_x = name_x + name_g.size().x;
            paint_centered_galley(p, name_x, hdr_r.center().y, name_g, theme.label);

            // Group type pill (`Selector`, `URLTest`, ...)
            let kind_s = format!(
                "{} · {}",
                group.group_type.as_display_str(),
                tr_fmt("{0} nodes", &[("0", &group.all.len().to_string())])
            );
            let kg = p.layout_no_wrap(kind_s, ui_font(11.0), theme.secondary_label);
            let kp_w = kg.size().x + 12.0;
            let kp_r = Rect::from_min_size(
                Pos2::new(name_end_x + 10.0, hdr_r.center().y - 9.5),
                Vec2::new(kp_w, 19.0),
            );
            if kp_r.max.x < toggle_zone.max.x - 20.0 {
                p.rect_filled(kp_r, CornerRadius::same(5), theme.segmented_track);
                paint_galley_in_rect(p, kp_r, kg, theme.secondary_label);
            }

            // Active node pill on right of header
            if !group.now.is_empty() {
                let ng = p.layout_no_wrap(group.now.clone(), ui_font(11.5), theme.accent);
                let max_pw = (toggle_zone.max.x - kp_r.max.x - 18.0).clamp(0.0, 210.0);
                if max_pw >= 64.0 {
                    let pw = (ng.size().x + 22.0).min(max_pw);
                    let pr = Rect::from_min_size(
                        Pos2::new(toggle_zone.max.x - pw - 6.0, hdr_r.center().y - 10.5),
                        Vec2::new(pw, 21.0),
                    );
                    p.rect_filled(pr, CornerRadius::same(6), theme.accent_soft);
                    p.circle_filled(Pos2::new(pr.min.x + 9.0, pr.center().y), 3.2, theme.accent);
                    let clip = Rect::from_min_max(
                        Pos2::new(pr.min.x + 16.0, pr.min.y),
                        Pos2::new(pr.max.x - 6.0, pr.max.y),
                    );
                    let tp = ui.painter_at(clip);
                    let ng2 = tp.layout_no_wrap(group.now.clone(), ui_font(11.5), theme.accent);
                    paint_centered_galley(&tp, pr.min.x + 16.0, pr.center().y, ng2, theme.accent);
                }
            }

            if hdr_resp.clicked() {
                if is_collapsed {
                    host.collapsed_groups.remove(&group.name);
                } else {
                    host.collapsed_groups.insert(group.name.clone());
                }
                host.selected_group = Some(group.name.clone());
            }
            if test_clicked {
                host.selected_group = Some(group.name.clone());
                host.test_group_delay(group.name.clone());
            }

            if !is_collapsed {
                ui.painter().line_segment(
                    [
                        Pos2::new(hdr_r.min.x, hdr_r.max.y - 0.5),
                        Pos2::new(hdr_r.max.x, hdr_r.max.y - 0.5),
                    ],
                    Stroke::new(1.0, theme.hairline),
                );
                Frame::NONE
                    .inner_margin(Margin::same(12))
                    .show(ui, |ui| {
                        let grid_w = (width - 24.0).max(160.0);
                        ui.set_width(grid_w);
                        render_node_cards_grid(ui, grid_w, host, group, node_names, theme);
                    });
            }
        });
}

fn render_node_cards_grid(
    ui: &mut Ui,
    grid_w: f32,
    host: &mut ClashPanelHost,
    group: &ProxyGroup,
    node_names: &[String],
    theme: &XcodeTheme,
) {
    let gap = 10.0;
    let cols = if grid_w >= 760.0 {
        4
    } else if grid_w >= 540.0 {
        3
    } else if grid_w >= 340.0 {
        2
    } else {
        1
    };
    let card_w = ((grid_w - gap * (cols - 1) as f32) / cols as f32)
        .floor()
        .max(120.0);
    let selectable = group.group_type.is_selectable();

    ui.spacing_mut().item_spacing.y = gap;
    for chunk in node_names.chunks(cols) {
        ui.horizontal(|ui| {
            ui.spacing_mut().item_spacing.x = gap;
            for node_name in chunk {
                render_single_node_card(ui, card_w, host, group, node_name, selectable, theme);
            }
        });
    }
}

fn render_single_node_card(
    ui: &mut Ui,
    card_w: f32,
    host: &mut ClashPanelHost,
    group: &ProxyGroup,
    node_name: &str,
    selectable: bool,
    theme: &XcodeTheme,
) {
    let is_selected = group.now == node_name;
    let is_testing = host.testing_nodes.contains(node_name);
    let (node_type, udp, delay_ms) = host
        .proxies
        .nodes
        .get(node_name)
        .map(|n| (n.node_type.clone(), n.udp, n.delay_ms))
        .unwrap_or_else(|| ("Proxy".to_owned(), false, None));

    let (rect, _) = ui.allocate_exact_size(Vec2::new(card_w, 52.0), Sense::hover());

    // Right latency pill hitbox first so clicking it tests single-node latency cleanly
    let pill_w = 54.0;
    let pill_r = Rect::from_min_size(
        Pos2::new(rect.max.x - pill_w - 8.0, rect.min.y + 8.0),
        Vec2::new(pill_w, 19.0),
    );
    let pill_resp = ui
        .interact(
            pill_r,
            ui.scope_id().with(("cc_node_lat", &group.name, node_name)),
            Sense::click(),
        )
        .on_hover_cursor(CursorIcon::PointingHand)
        .on_hover_text(tr("Test Latency"));

    let card_resp = ui.interact(
        rect,
        ui.scope_id().with(("cc_node_card", &group.name, node_name)),
        if selectable {
            Sense::click()
        } else {
            Sense::hover()
        },
    );
    let card_resp = if selectable {
        card_resp.on_hover_cursor(CursorIcon::PointingHand)
    } else {
        card_resp
    };

    let p = ui.painter();
    let fill = if is_selected {
        theme.accent_soft
    } else if selectable && card_resp.hovered() && !pill_resp.hovered() {
        theme.hover_bg
    } else if theme.is_dark {
        Color32::from_rgb(0x1D, 0x1E, 0x23)
    } else {
        Color32::from_rgb(0xFA, 0xFA, 0xFC)
    };
    let stroke = if is_selected {
        Stroke::new(1.5, theme.accent)
    } else {
        Stroke::new(1.0, theme.hairline)
    };
    p.rect(rect, CornerRadius::same(8), fill, stroke, StrokeKind::Inside);

    // Latency badge
    let (lat_fg, lat_bg) = theme.latency_colors(delay_ms, false);
    p.rect_filled(pill_r, CornerRadius::same(5), lat_bg);
    if is_testing {
        paint_swift_spinner(ui, p, pill_r.center(), 5.0, theme.accent);
    } else {
        let txt = match delay_ms {
            Some(ms) => format!("{ms} ms"),
            None => "—".to_owned(),
        };
        let lg = p.layout_no_wrap(txt, mono_font(10.5), lat_fg);
        paint_galley_in_rect(p, pill_r, lg, lat_fg);
    }

    // Node title (strictly clipped left of `pill_r`)
    let title_left = if is_selected {
        p.circle_filled(Pos2::new(rect.min.x + 12.0, rect.min.y + 17.5), 3.3, theme.accent);
        rect.min.x + 20.0
    } else {
        rect.min.x + 10.0
    };
    let title_clip = Rect::from_min_max(
        Pos2::new(title_left, rect.min.y + 4.0),
        Pos2::new((pill_r.min.x - 6.0).max(title_left + 16.0), rect.min.y + 30.0),
    );
    let tp = ui.painter_at(title_clip);
    let title_col = if is_selected {
        theme.accent
    } else {
        theme.label
    };
    let ng = tp.layout_no_wrap(node_name.to_owned(), ui_font(12.5), title_col);
    paint_centered_galley(&tp, title_left, rect.min.y + 17.5, ng, title_col);

    // Protocol & UDP footer
    let meta = if udp {
        format!("{node_type} · UDP")
    } else {
        node_type
    };
    let mg = p.layout_no_wrap(meta, ui_font(10.5), theme.secondary_label);
    paint_centered_galley(
        p,
        rect.min.x + 10.0,
        rect.min.y + 38.0,
        mg,
        theme.secondary_label,
    );

    if pill_resp.clicked() {
        host.test_node_delay(node_name.to_owned());
    } else if selectable && card_resp.clicked() && !is_selected {
        host.selected_group = Some(group.name.clone());
        host.select_node(group.name.clone(), node_name.to_owned());
    }
}
