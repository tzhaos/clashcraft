//! Minimalist `Nodes` (Proxies) view (`02A/B`):
//! - Left `188px` policy group list (group name + active node + latency, no `[Selector]` badges).
//! - Right region text filter bar + 3-column double-line node cards (name, latency, protocol).

use egui::{CornerRadius, CursorIcon, Frame, Margin, Pos2, Rect, ScrollArea, Sense, Stroke, StrokeKind, Ui, UiBuilder, Vec2};

use crate::fonts::{layout_ellipsis, mono_font, paint_centered_galley, sanitize_display_name, ui_font};
use crate::i18n::tr;
use crate::session::{ActiveContextMenu, ClashPanelHost, ProxySortMode};
use crate::swift_kit::paint_swift_spinner;
use crate::views::PROXY_GROUP_LIST_WIDTH;
use crate::xcode_theme::XcodeTheme;

const REGION_DEFS: &[(&str, &str, &[&str])] = &[
    ("hk", "Hong Kong", &["hong kong", "hk", "香港", "🇭🇰"]),
    ("jp", "Japan", &["japan", "tokyo", "osaka", "jp", "日本", "东京", "大阪", "🇯🇵"]),
    ("sg", "Singapore", &["singapore", "sg", "新加坡", "狮城", "🇸🇬"]),
    ("tw", "Taiwan", &["taiwan", "taipei", "tw", "台湾", "台北", "🇹🇼"]),
    ("us", "United States", &["united states", "america", "silicon", "seattle", "los angeles", "san jose", "us", "美国", "🇺🇸"]),
    ("kr", "Korea", &["korea", "seoul", "kr", "韩国", "首尔", "🇰🇷"]),
    ("eu", "Europe", &["frankfurt", "london", "amsterdam", "paris", "germany", "uk", "de", "nl", "fr", "德国", "英国", "荷兰", "欧洲", "🇩🇪", "🇬🇧", "🇳🇱"]),
];

fn classify_region(name: &str) -> &'static str {
    let lower = name.to_ascii_lowercase();
    for &(code, _, keys) in REGION_DEFS {
        for &k in keys {
            if k.is_ascii() {
                if lower.contains(k) {
                    return code;
                }
            } else if name.contains(k) {
                return code;
            }
        }
    }
    ""
}

pub fn show_proxies_view(ui: &mut Ui, host: &mut ClashPanelHost, theme: &XcodeTheme) {
    let full = ui.max_rect();
    let visible_groups: Vec<_> = host
        .proxies
        .groups
        .iter()
        .filter(|g| !g.hidden)
        .cloned()
        .collect();

    if visible_groups.is_empty() {
        let g = ui.painter().layout_no_wrap(
            tr("No proxy nodes").to_owned(),
            ui_font(13.0),
            theme.tertiary_label,
        );
        paint_centered_galley(
            ui.painter(),
            full.center().x - g.size().x * 0.5,
            full.center().y,
            g,
            theme.tertiary_label,
        );
        return;
    }

    // Ensure selected_group is valid
    let active_group_name = host
        .selected_group
        .as_deref()
        .filter(|sel| visible_groups.iter().any(|g| g.name == *sel))
        .map_or_else(|| visible_groups[0].name.clone(), ToOwned::to_owned);
    if host.selected_group.as_deref() != Some(active_group_name.as_str()) {
        host.selected_group = Some(active_group_name.clone());
    }

    // 1. Left 188px policy group list
    let list_r = Rect::from_min_size(full.min, Vec2::new(PROXY_GROUP_LIST_WIDTH, full.height()));
    ui.painter()
        .rect_filled(list_r, CornerRadius::ZERO, theme.well_bg);
    ui.painter().line_segment(
        [
            Pos2::new(list_r.max.x - 0.5, list_r.min.y),
            Pos2::new(list_r.max.x - 0.5, list_r.max.y),
        ],
        Stroke::new(1.0, theme.hairline),
    );

    let mut picked_group = None;
    ui.scope_builder(UiBuilder::new().max_rect(list_r), |ui| {
        ScrollArea::vertical()
            .id_salt("cc_proxy_groups")
            .auto_shrink([false, false])
            .show(ui, |ui| {
                Frame::NONE.inner_margin(Margin::same(8)).show(ui, |ui| {
                    let row_w = PROXY_GROUP_LIST_WIDTH - 16.0;
                    ui.spacing_mut().item_spacing.y = 4.0;
                    for grp in &visible_groups {
                        let is_sel = grp.name == active_group_name;
                        let (rr, resp) =
                            ui.allocate_exact_size(Vec2::new(row_w, 48.0), Sense::click());
                        let resp = resp.on_hover_cursor(CursorIcon::PointingHand);
                        let p = ui.painter();
                        if is_sel {
                            p.rect(
                                rr,
                                CornerRadius::same(8),
                                theme.card_bg,
                                Stroke::new(1.0, theme.card_border),
                                StrokeKind::Inside,
                            );
                        } else if resp.hovered() {
                            p.rect_filled(rr, CornerRadius::same(8), theme.hover_bg);
                        }

                        // Latency of currently active node in group
                        let now_delay = host.proxies.nodes.get(&grp.now).and_then(|n| n.delay_ms);
                        let mut delay_w = 0.0;
                        if let Some(ms) = now_delay {
                            let dcol = theme.latency_text_color(Some(ms), false);
                            let dg = p.layout_no_wrap(format!("{ms} ms"), mono_font(11.0), dcol);
                            delay_w = dg.size().x + 6.0;
                            paint_centered_galley(
                                p,
                                rr.max.x - 10.0 - dg.size().x,
                                rr.min.y + 33.0,
                                dg,
                                dcol,
                            );
                        }

                        let top_max_w = (rr.width() - 20.0).max(40.0);
                        let ng = layout_ellipsis(
                            p,
                            sanitize_display_name(&grp.name),
                            ui_font(12.5),
                            theme.label,
                            top_max_w,
                        );
                        paint_centered_galley(p, rr.min.x + 10.0, rr.min.y + 15.0, ng, theme.label);

                        let bot_max_w = (rr.width() - 20.0 - delay_w).max(30.0);
                        let now_txt = if grp.now.is_empty() {
                            "—".to_owned()
                        } else {
                            sanitize_display_name(&grp.now)
                        };
                        let ag = layout_ellipsis(
                            p,
                            now_txt,
                            ui_font(11.0),
                            theme.secondary_label,
                            bot_max_w,
                        );
                        paint_centered_galley(
                            p,
                            rr.min.x + 10.0,
                            rr.min.y + 33.0,
                            ag,
                            theme.secondary_label,
                        );

                        if resp.clicked() && !is_sel {
                            picked_group = Some(grp.name.clone());
                        }
                    }
                });
            });
    });

    if let Some(gname) = picked_group {
        host.selected_group = Some(gname.clone());
        host.proxy_region_filter.clear();
        host.active_menu = None;
    }

    // 2. Right node grid area
    let node_r = Rect::from_min_max(Pos2::new(list_r.max.x, full.min.y), full.max);
    let Some(group) = visible_groups
        .iter()
        .find(|g| Some(g.name.as_str()) == host.selected_group.as_deref())
    else {
        return;
    };

    // Determine which regions actually appear in this group
    let present_regions: Vec<(&str, &str)> = REGION_DEFS
        .iter()
        .filter(|&&(code, _, _)| group.all.iter().any(|n| classify_region(n) == code))
        .map(|&(code, key, _)| (code, key))
        .collect();
    if !host.proxy_region_filter.is_empty()
        && !present_regions
            .iter()
            .any(|&(c, _)| c == host.proxy_region_filter.as_str())
    {
        host.proxy_region_filter.clear();
    }

    // Filter & sort nodes
    let q = host.node_search_query.trim().to_ascii_lowercase();
    let reg = host.proxy_region_filter.clone();
    let mut nodes: Vec<String> = group
        .all
        .iter()
        .filter(|name| {
            if !reg.is_empty() && classify_region(name) != reg.as_str() {
                return false;
            }
            if !q.is_empty() && !name.to_ascii_lowercase().contains(&q) {
                return false;
            }
            if host.settings.hide_unavailable_nodes && host.failed_delay_nodes.contains(*name) {
                return false;
            }
            true
        })
        .cloned()
        .collect();

    match host.proxy_sort_mode {
        ProxySortMode::Default => {}
        ProxySortMode::Latency => {
            nodes.sort_by_key(|name| {
                if host.failed_delay_nodes.contains(name) {
                    (2_u8, u32::MAX, name.clone())
                } else if let Some(ms) = host.proxies.nodes.get(name).and_then(|n| n.delay_ms) {
                    (0_u8, ms, name.clone())
                } else {
                    (1_u8, u32::MAX, name.clone())
                }
            });
        }
        ProxySortMode::Name => {
            nodes.sort_by_key(|a| a.to_ascii_lowercase());
        }
    }

    let selectable = group.group_type.is_selectable();
    let group_name = group.name.clone();
    let group_now = group.now.clone();

    let mut select_node: Option<String> = None;
    let mut ctx_menu: Option<(Pos2, String)> = None;

    ui.scope_builder(UiBuilder::new().max_rect(node_r), |ui| {
        ScrollArea::vertical()
            .id_salt("cc_proxy_nodes")
            .auto_shrink([false, false])
            .show(ui, |ui| {
                Frame::NONE
                    .inner_margin(Margin::symmetric(16, 12))
                    .show(ui, |ui| {
                        let avail_w = (node_r.width() - 32.0).max(200.0);

                        // Region text filter strip (shown only when 2+ regions exist)
                        if present_regions.len() >= 2 {
                            ui.horizontal_wrapped(|ui| {
                                ui.spacing_mut().item_spacing = Vec2::new(4.0, 4.0);
                                if region_tab(ui, tr("All"), host.proxy_region_filter.is_empty(), theme) {
                                    host.proxy_region_filter.clear();
                                }
                                for &(code, key) in &present_regions {
                                    if region_tab(ui, tr(key), host.proxy_region_filter == code, theme) {
                                        host.proxy_region_filter = code.to_owned();
                                    }
                                }
                            });
                            ui.add_space(10.0);
                        }

                        // Responsive 3-column grid (2 columns on narrow window)
                        let gap = 10.0;
                        let cols = if avail_w >= 540.0 {
                            3
                        } else if avail_w >= 340.0 {
                            2
                        } else {
                            1
                        };
                        let card_w = (avail_w - gap * (cols - 1) as f32) / cols as f32;
                        let card_h = 52.0;

                        ui.spacing_mut().item_spacing.y = gap;
                        for chunk in nodes.chunks(cols) {
                            ui.horizontal(|ui| {
                                ui.spacing_mut().item_spacing.x = gap;
                                for name in chunk {
                                    let is_active = name == &group_now;
                                    let info = host.proxies.nodes.get(name);
                                    let delay = info.and_then(|n| n.delay_ms);
                                    let proto = info.map_or("", |n| n.node_type.as_str());
                                    let failed = host.failed_delay_nodes.contains(name);
                                    let testing = host.testing_nodes.contains(name)
                                        || host.testing_group.as_deref()
                                            == Some(group_name.as_str());

                                    let (cr, resp) = ui.allocate_exact_size(
                                        Vec2::new(card_w, card_h),
                                        Sense::click(),
                                    );
                                    let resp = if selectable {
                                        resp.on_hover_cursor(CursorIcon::PointingHand)
                                    } else {
                                        resp
                                    };
                                    let p = ui.painter();
                                    let (bg, stroke) = if is_active {
                                        (theme.accent_soft, Stroke::new(1.5, theme.accent))
                                    } else if resp.hovered() {
                                        (theme.subtle_bg, Stroke::new(1.0, theme.button_border))
                                    } else {
                                        (theme.card_bg, Stroke::new(1.0, theme.card_border))
                                    };
                                    p.rect(cr, CornerRadius::same(8), bg, stroke, StrokeKind::Inside);

                                    // Latency text or animated spinner (top-right)
                                    let mut dw = 0.0;
                                    if testing {
                                        let sc = Pos2::new(cr.max.x - 18.0, cr.min.y + 18.0);
                                        paint_swift_spinner(ui, p, sc, 5.2, theme.accent);
                                        dw = 20.0;
                                    } else {
                                        let (d_txt, d_col) = if failed {
                                            (tr("Timeout").to_owned(), theme.tertiary_label)
                                        } else if let Some(ms) = delay {
                                            (format!("{ms} ms"), theme.latency_text_color(Some(ms), false))
                                        } else {
                                            (String::new(), theme.tertiary_label)
                                        };
                                        if !d_txt.is_empty() {
                                            let dg = p.layout_no_wrap(d_txt, mono_font(11.0), d_col);
                                            dw = dg.size().x + 8.0;
                                            paint_centered_galley(
                                                p,
                                                cr.max.x - 12.0 - dg.size().x,
                                                cr.min.y + 18.0,
                                                dg,
                                                d_col,
                                            );
                                        }
                                    }

                                    // Node name (top-left, sanitized & ellipsis-truncated)
                                    let name_max_w = (cr.width() - 24.0 - dw).max(40.0);
                                    let ng = layout_ellipsis(
                                        p,
                                        sanitize_display_name(name),
                                        ui_font(12.5),
                                        theme.label,
                                        name_max_w,
                                    );
                                    paint_centered_galley(
                                        p,
                                        cr.min.x + 12.0,
                                        cr.min.y + 18.0,
                                        ng,
                                        theme.label,
                                    );

                                    // Protocol (bottom-left)
                                    let pg = p.layout_no_wrap(
                                        proto.to_owned(),
                                        ui_font(11.0),
                                        theme.tertiary_label,
                                    );
                                    paint_centered_galley(
                                        p,
                                        cr.min.x + 12.0,
                                        cr.min.y + 36.0,
                                        pg,
                                        theme.tertiary_label,
                                    );

                                    if selectable && resp.clicked() && !is_active {
                                        select_node = Some(name.clone());
                                    }
                                    if resp.secondary_clicked() {
                                        let pos = resp.interact_pointer_pos().unwrap_or(cr.center());
                                        ctx_menu = Some((pos, name.clone()));
                                    }
                                }
                            });
                        }
                    });
            });
    });

    if let Some(node) = select_node {
        host.select_node(group_name.clone(), node);
    }
    if let Some((pos, node)) = ctx_menu {
        host.active_menu = Some(ActiveContextMenu::ProxyNode {
            anchor: pos,
            group: group_name,
            node,
        });
    }
}

fn region_tab(ui: &mut Ui, label: &str, active: bool, theme: &XcodeTheme) -> bool {
    let fg = if active {
        theme.label
    } else {
        theme.secondary_label
    };
    let g = ui.painter().layout_no_wrap(label.to_owned(), ui_font(12.0), fg);
    let w = g.size().x + 18.0;
    let (r, resp) = ui.allocate_exact_size(Vec2::new(w, 24.0), Sense::click());
    let resp = resp.on_hover_cursor(CursorIcon::PointingHand);
    if active {
        ui.painter()
            .rect_filled(r, CornerRadius::same(6), theme.subtle_bg);
    } else if resp.hovered() {
        ui.painter()
            .rect_filled(r, CornerRadius::same(6), theme.hover_bg);
    }
    paint_centered_galley(
        ui.painter(),
        r.center().x - g.size().x * 0.5,
        r.center().y,
        g,
        fg,
    );
    resp.clicked() && !active
}
