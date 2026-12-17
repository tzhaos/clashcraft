//! Authentic Apple SwiftUI / Xcode 15–16 (macOS Sonoma) widget primitives.
//!
//! Zero Win11 Fluent artifacts, zero macOS 26 "Liquid Glass" shiny glass bubbles:
//! - `swift_toggle`: `38×22` macOS pill switch with `18×18` circular white thumb
//! - `swift_segmented`: recessed macOS segmented `Picker(.segmented)`
//! - `swift_button`: `.borderedProminent`, `.bordered`, `.subtle`, `.destructive`
//! - `swift_popup_picker`: macOS `Picker(.menu)` (`NSPopUpButton`) with double-chevron `⌃⌄`
//! - `swift_text_field` & `swift_search_field`: `.roundedBorder` with Apple `2.5px` soft outer Focus Ring
//! - `SwiftFormCard` & `swift_form_row`: SwiftUI `Form(.grouped)` inset card with `16px`-inset `1px` hairlines

use egui::{
    Align, Color32, CornerRadius, CursorIcon, Frame, Id, Key, Layout, Margin, Order, Pos2, Rect,
    Sense, Stroke, StrokeKind, TextEdit, Ui, UiBuilder, Vec2,
};

use crate::fonts::{paint_centered_galley, paint_galley_in_rect, ui_font};
use crate::icons::{MacBadgeTone, SfIcon, paint_macos_nav_badge, paint_sf_icon};
use crate::xcode_theme::{XcodeTheme, alpha_tint};

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum SwiftButtonStyle {
    Prominent,
    Bordered,
    Subtle,
    Destructive,
}

pub struct SwiftButtonSpec<'a> {
    pub label: &'a str,
    pub style: SwiftButtonStyle,
    pub icon: Option<SfIcon>,
    pub min_width: f32,
    pub height: f32,
    pub enabled: bool,
}

/// Renders a crisp macOS SwiftUI button (`28px` standard height, `6px` corner radius).
pub fn swift_button(
    ui: &mut Ui,
    label: &str,
    style: SwiftButtonStyle,
    icon: Option<SfIcon>,
    min_width: f32,
    enabled: bool,
    theme: &XcodeTheme,
) -> bool {
    swift_button_spec(
        ui,
        SwiftButtonSpec {
            label,
            style,
            icon,
            min_width,
            height: 28.0,
            enabled,
        },
        theme,
    )
}

/// Renders a macOS SwiftUI button with custom height (e.g. `32px` for Setup CTA buttons).
pub fn swift_button_spec(ui: &mut Ui, spec: SwiftButtonSpec<'_>, theme: &XcodeTheme) -> bool {
    let SwiftButtonSpec {
        label,
        style,
        icon,
        min_width,
        height,
        enabled,
    } = spec;
    let fg_probe = match (style, enabled) {
        (SwiftButtonStyle::Prominent | SwiftButtonStyle::Destructive, false) => {
            Color32::from_white_alpha(205)
        }
        (_, false) => theme.tertiary_label,
        (SwiftButtonStyle::Prominent | SwiftButtonStyle::Destructive, true) => Color32::WHITE,
        (SwiftButtonStyle::Bordered | SwiftButtonStyle::Subtle, true) => theme.label,
    };
    let galley = ui
        .painter()
        .layout_no_wrap(label.to_owned(), ui_font(12.5), fg_probe);
    let icon_w = if icon.is_some() { 18.0 } else { 0.0 };
    let content_w = icon_w + galley.size().x;
    let w = (content_w + 22.0).max(min_width);

    let sense = if enabled {
        Sense::click()
    } else {
        Sense::hover()
    };
    let (rect, mut resp) = ui.allocate_exact_size(Vec2::new(w, height), sense);
    if enabled && resp.hovered() {
        resp = resp.on_hover_cursor(CursorIcon::PointingHand);
    }

    let hovered = enabled && resp.hovered();
    let pressed = enabled && resp.is_pointer_button_down_on();
    let p = ui.painter();
    let cr = CornerRadius::same(6);

    match style {
        SwiftButtonStyle::Prominent => {
            let fill = if !enabled {
                lerp_color(theme.card_bg, theme.accent, 0.45)
            } else if pressed {
                Color32::from_rgb(0x00, 0x58, 0xCC)
            } else if hovered {
                theme.accent_hover
            } else {
                theme.accent
            };
            p.rect_filled(rect, cr, fill);
        }
        SwiftButtonStyle::Destructive => {
            let fill = if !enabled {
                lerp_color(theme.card_bg, theme.red, 0.45)
            } else if hovered || pressed {
                Color32::from_rgb(0xE0, 0x2E, 0x24)
            } else {
                theme.red
            };
            p.rect_filled(rect, cr, fill);
        }
        SwiftButtonStyle::Bordered => {
            let fill = if !enabled {
                alpha_tint(theme.button_bg, 140)
            } else if pressed {
                theme.segmented_track
            } else if hovered {
                if theme.is_dark {
                    Color32::from_rgb(0x38, 0x3A, 0x42)
                } else {
                    Color32::from_rgb(0xF6, 0xF7, 0xF9)
                }
            } else {
                theme.button_bg
            };
            p.rect(
                rect,
                cr,
                fill,
                Stroke::new(1.0, if enabled { theme.button_border } else { theme.hairline }),
                StrokeKind::Inside,
            );
        }
        SwiftButtonStyle::Subtle => {
            let fill = if hovered || pressed {
                theme.hover_bg
            } else {
                theme.subtle_bg
            };
            p.rect_filled(rect, cr, fill);
        }
    }

    let start_x = rect.center().x - content_w * 0.5;
    if let Some(ic) = icon {
        let ic_r = Rect::from_center_size(Pos2::new(start_x + 7.0, rect.center().y), Vec2::splat(13.5));
        paint_sf_icon(p, ic_r, ic, fg_probe);
        paint_centered_galley(p, start_x + 18.0, rect.center().y, galley, fg_probe);
    } else {
        paint_galley_in_rect(p, rect, galley, fg_probe);
    }

    enabled && resp.clicked()
}

/// Compact `28×28` square icon button (bordered for toolbar or quiet hover-only for rows).
pub fn swift_icon_btn(
    ui: &mut Ui,
    id_salt: &str,
    icon: SfIcon,
    bordered: bool,
    active: bool,
    enabled: bool,
    theme: &XcodeTheme,
) -> bool {
    let size = if bordered { 28.0 } else { 26.0 };
    let (rect, _) = ui.allocate_exact_size(Vec2::splat(size), Sense::hover());
    let mut resp = ui.interact(
        rect,
        ui.scope_id().with(id_salt),
        if enabled { Sense::click() } else { Sense::hover() },
    );
    if enabled && resp.hovered() {
        resp = resp.on_hover_cursor(CursorIcon::PointingHand);
    }
    let p = ui.painter();
    let fill = if active {
        theme.accent_soft
    } else if enabled && resp.hovered() {
        theme.hover_bg
    } else if bordered {
        theme.button_bg
    } else {
        Color32::TRANSPARENT
    };
    if fill != Color32::TRANSPARENT {
        p.rect_filled(rect, CornerRadius::same(6), fill);
    }
    if bordered {
        p.rect_stroke(
            rect,
            CornerRadius::same(6),
            Stroke::new(1.0, if active { theme.accent } else { theme.button_border }),
            StrokeKind::Inside,
        );
    }
    let col = if !enabled {
        theme.tertiary_label
    } else if active {
        theme.accent
    } else {
        theme.secondary_label
    };
    paint_sf_icon(
        p,
        Rect::from_center_size(rect.center(), Vec2::splat((size * 0.52).clamp(12.0, 16.0))),
        icon,
        col,
    );
    enabled && resp.clicked()
}

/// Standard calm macOS drop shadow for context menus, popovers, and modal sheets.
#[must_use]
pub const fn macos_popover_shadow(is_dark: bool) -> egui::Shadow {
    egui::Shadow {
        offset: [0, 6],
        blur: 18,
        spread: 0,
        color: Color32::from_black_alpha(if is_dark { 96 } else { 28 }),
    }
}

/// One entry inside a pure minimalist macOS context menu (no header title, no redundant icons).
pub enum MacMenuEntry<'a> {
    Item {
        id: usize,
        label: &'a str,
        trailing: Option<&'a str>,
        danger: bool,
        enabled: bool,
    },
    Separator,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum MacMenuOutcome {
    Open,
    Closed,
    Clicked(usize),
}

fn pointer_inside_response(ctx: &egui::Context, resp: &egui::Response) -> bool {
    let rect = resp.rect;
    resp.contains_pointer()
        || ctx.input(|i| {
            i.pointer.interact_pos().is_some_and(|p| rect.contains(p))
                || i.pointer.latest_pos().is_some_and(|p| rect.contains(p))
        })
}

/// Renders a clean macOS-style floating context menu (`26px` rows, `8px` separators, full-row accent hover).
/// Pass a negative `min_width` to open upward anchored above `anchor.y`.
pub fn show_macos_context_menu(
    ctx: &egui::Context,
    id: Id,
    anchor: Pos2,
    bounds: Rect,
    min_width: f32,
    entries: &[MacMenuEntry<'_>],
    theme: &XcodeTheme,
) -> MacMenuOutcome {
    let open_upward = min_width < 0.0;
    let min_width = min_width.abs();
    let content_h: f32 = entries
        .iter()
        .map(|e| match e {
            MacMenuEntry::Item { .. } => 26.0,
            MacMenuEntry::Separator => 8.0,
        })
        .sum();
    let total_h = content_h + 10.0;
    let total_w = min_width.max(120.0);

    let mut x = anchor.x;
    if x + total_w > bounds.max.x - 8.0 {
        x = (bounds.max.x - 8.0 - total_w).max(bounds.min.x + 8.0);
    }
    let mut y = if open_upward {
        anchor.y - total_h
    } else {
        anchor.y
    };
    if y + total_h > bounds.max.y - 8.0 {
        y = (anchor.y - total_h).max(bounds.min.y + 8.0);
    }
    if y < bounds.min.y + 8.0 {
        y = bounds.min.y + 8.0;
    }

    let mut clicked = None;
    let area_resp = egui::Area::new(id)
        .order(Order::Foreground)
        .movable(false)
        .fade_in(false)
        .fixed_pos(Pos2::new(x, y))
        .show(ctx, |ui| {
            Frame::NONE
                .fill(theme.popover_bg)
                .stroke(Stroke::new(1.0, theme.popover_border))
                .shadow(macos_popover_shadow(theme.is_dark))
                .corner_radius(CornerRadius::same(8))
                .inner_margin(Margin::same(5))
                .show(ui, |ui| {
                    let row_w = total_w - 10.0;
                    ui.set_width(row_w);
                    ui.spacing_mut().item_spacing.y = 0.0;
                    for entry in entries {
                        match *entry {
                            MacMenuEntry::Separator => {
                                let (sr, _) =
                                    ui.allocate_exact_size(Vec2::new(row_w, 8.0), Sense::hover());
                                ui.painter().line_segment(
                                    [
                                        Pos2::new(sr.min.x + 6.0, sr.center().y),
                                        Pos2::new(sr.max.x - 6.0, sr.center().y),
                                    ],
                                    Stroke::new(1.0, theme.hairline),
                                );
                            }
                            MacMenuEntry::Item {
                                id: item_id,
                                label,
                                trailing,
                                danger,
                                enabled,
                            } => {
                                let (rr, raw_resp) = ui.allocate_exact_size(
                                    Vec2::new(row_w, 26.0),
                                    if enabled { Sense::click() } else { Sense::hover() },
                                );
                                let rresp = if enabled {
                                    raw_resp.on_hover_cursor(CursorIcon::PointingHand)
                                } else {
                                    raw_resp
                                };
                                let hovered = enabled && rresp.hovered();
                                if hovered {
                                    ui.painter().rect_filled(
                                        rr,
                                        CornerRadius::same(5),
                                        if danger { theme.red } else { theme.accent },
                                    );
                                }
                                let fg = if !enabled {
                                    theme.tertiary_label
                                } else if hovered {
                                    Color32::WHITE
                                } else if danger {
                                    theme.danger_text
                                } else {
                                    theme.label
                                };
                                let lg = ui.painter().layout_no_wrap(label.to_owned(), ui_font(12.5), fg);
                                paint_centered_galley(ui.painter(), rr.min.x + 10.0, rr.center().y, lg, fg);
                                if let Some(tr_txt) = trailing {
                                    let tfg = if hovered {
                                        Color32::from_white_alpha(230)
                                    } else {
                                        theme.tertiary_label
                                    };
                                    let tg = ui.painter().layout_no_wrap(
                                        tr_txt.to_owned(),
                                        ui_font(11.5),
                                        tfg,
                                    );
                                    let tx = (rr.max.x - 10.0 - tg.size().x).max(rr.min.x + 70.0);
                                    paint_centered_galley(ui.painter(), tx, rr.center().y, tg, tfg);
                                }
                                if enabled && rresp.clicked() {
                                    clicked = Some(item_id);
                                }
                            }
                        }
                    }
                });
        });

    if let Some(cid) = clicked {
        return MacMenuOutcome::Clicked(cid);
    }
    let esc = ctx.input(|i| i.key_pressed(Key::Escape));
    let any_press = ctx.input(|i| i.pointer.any_pressed());
    if esc || (any_press && !pointer_inside_response(ctx, &area_resp.response)) {
        MacMenuOutcome::Closed
    } else {
        MacMenuOutcome::Open
    }
}

/// Renders a centered macOS modal sheet with subtle dimming scrim, title, body, and bottom action row.
/// Returns `true` when dismissed via Escape or clicking outside the sheet.
pub fn show_macos_modal_sheet(
    ctx: &egui::Context,
    bounds: Rect,
    width: f32,
    title: &str,
    theme: &XcodeTheme,
    body: impl FnOnce(&mut Ui, f32),
    footer: impl FnOnce(&mut Ui),
) -> bool {
    let id = Id::NULL.with(("clashcraft_modal_sheet", title));
    let mut dismissed = ctx.input(|i| i.key_pressed(Key::Escape));

    // Scrim backdrop
    egui::Area::new(id.with("scrim"))
        .order(Order::Middle)
        .fade_in(false)
        .fixed_pos(bounds.min)
        .show(ctx, |ui| {
            let (sr, resp) = ui.allocate_exact_size(bounds.size(), Sense::click());
            ui.painter().rect_filled(
                sr,
                CornerRadius::ZERO,
                Color32::from_black_alpha(if theme.is_dark { 130 } else { 56 }),
            );
            if resp.clicked() {
                dismissed = true;
            }
        });

    let inner_w = width - 40.0;
    egui::Area::new(id.with("sheet"))
        .order(Order::Foreground)
        .movable(false)
        .fade_in(false)
        .pivot(egui::Align2::CENTER_CENTER)
        .fixed_pos(bounds.center())
        .show(ctx, |ui| {
            Frame::NONE
                .fill(theme.popover_bg)
                .stroke(Stroke::new(1.0, theme.popover_border))
                .shadow(egui::Shadow {
                    offset: [0, 12],
                    blur: 32,
                    spread: 0,
                    color: Color32::from_black_alpha(if theme.is_dark { 130 } else { 40 }),
                })
                .corner_radius(CornerRadius::same(12))
                .inner_margin(Margin::ZERO)
                .show(ui, |ui| {
                    ui.set_width(width);
                    ui.spacing_mut().item_spacing.y = 0.0;
                    // Title + body
                    Frame::NONE
                        .inner_margin(Margin::symmetric(20, 18))
                        .show(ui, |ui| {
                            ui.set_width(inner_w);
                            ui.label(
                                egui::RichText::new(title)
                                    .font(crate::fonts::ui_font_bold(15.0))
                                    .color(theme.label),
                            );
                            ui.add_space(14.0);
                            body(ui, inner_w);
                        });
                    // Hairline + footer buttons
                    let (hr, _) = ui.allocate_exact_size(Vec2::new(width, 1.0), Sense::hover());
                    ui.painter().line_segment(
                        [Pos2::new(hr.min.x, hr.min.y), Pos2::new(hr.max.x, hr.min.y)],
                        Stroke::new(1.0, theme.hairline),
                    );
                    Frame::NONE
                        .inner_margin(Margin::symmetric(20, 12))
                        .show(ui, |ui| {
                            ui.set_width(inner_w);
                            ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                                ui.spacing_mut().item_spacing.x = 8.0;
                                footer(ui);
                            });
                        });
                });
        });

    dismissed
}

/// Compact `28×28` Xcode toolbar icon button.
pub fn xcode_toolbar_icon_btn(
    ui: &mut Ui,
    id_salt: &str,
    icon: SfIcon,
    tooltip: &str,
    active: bool,
    enabled: bool,
    theme: &XcodeTheme,
) -> bool {
    let (rect, _) = ui.allocate_exact_size(Vec2::splat(28.0), Sense::hover());
    let mut resp = ui.interact(
        rect,
        ui.scope_id().with(id_salt),
        if enabled {
            Sense::click()
        } else {
            Sense::hover()
        },
    );
    if enabled && resp.hovered() {
        resp = resp.on_hover_cursor(CursorIcon::PointingHand);
    }
    let p = ui.painter();
    if active {
        p.rect_filled(rect, CornerRadius::same(6), theme.accent_soft);
    } else if enabled && resp.hovered() {
        p.rect_filled(rect, CornerRadius::same(6), theme.hover_bg);
    }
    let col = if !enabled {
        theme.tertiary_label
    } else if active {
        theme.accent
    } else {
        theme.secondary_label
    };
    paint_sf_icon(
        p,
        Rect::from_center_size(rect.center(), Vec2::splat(15.0)),
        icon,
        col,
    );
    if !tooltip.is_empty() {
        resp = resp.on_hover_text(tooltip);
    }
    enabled && resp.clicked()
}

/// Authentic macOS SwiftUI `Toggle` pill switch (`38×22`, `#007AFF`/`#0A84FF` active track,
/// crisp `18×18` white circular thumb, zero text clutter).
pub fn swift_toggle(ui: &mut Ui, id_salt: &str, on: bool, enabled: bool, theme: &XcodeTheme) -> bool {
    let (rect, _) = ui.allocate_exact_size(Vec2::new(38.0, 22.0), Sense::hover());
    let mut resp = ui.interact(
        rect,
        ui.scope_id().with(id_salt),
        if enabled {
            Sense::click()
        } else {
            Sense::hover()
        },
    );
    if enabled && resp.hovered() {
        resp = resp.on_hover_cursor(CursorIcon::PointingHand);
    }
    let anim = ui
        .ctx()
        .animate_bool_with_time(ui.scope_id().with((id_salt, "anim")), on, 0.14);

    let off_bg = theme.switch_off;
    let on_bg = if enabled {
        theme.accent
    } else {
        lerp_color(theme.card_bg, theme.accent, 0.48)
    };
    let track_col = lerp_color(off_bg, on_bg, anim);
    let p = ui.painter();
    p.rect_filled(rect, CornerRadius::same(11), track_col);

    let thumb_x = rect.min.x + 11.0 + anim * 16.0;
    let thumb_c = Pos2::new(thumb_x, rect.center().y);
    p.circle_filled(
        Pos2::new(thumb_c.x, thumb_c.y + 0.8),
        9.0,
        Color32::from_black_alpha(32),
    );
    p.circle_filled(
        thumb_c,
        9.0,
        if enabled {
            Color32::WHITE
        } else {
            Color32::from_gray(225)
        },
    );

    enabled && resp.clicked()
}

/// Authentic macOS SwiftUI `Picker(.segmented)` control (`28px` tall, recessed track, floating white/dark thumb).
pub fn swift_segmented(
    ui: &mut Ui,
    id_salt: &str,
    labels: &[&str],
    active_idx: usize,
    seg_min_w: f32,
    theme: &XcodeTheme,
) -> Option<usize> {
    if labels.is_empty() {
        return None;
    }
    let galleys: Vec<_> = labels
        .iter()
        .map(|&l| ui.painter().layout_no_wrap(l.to_owned(), ui_font(12.0), theme.label))
        .collect();
    let max_label_w = galleys
        .iter()
        .map(|g| g.size().x)
        .fold(0.0_f32, f32::max);
    let seg_w = (max_label_w + 16.0).max(seg_min_w);
    let total_w = seg_w * labels.len() as f32 + 4.0;
    let (track_r, _) = ui.allocate_exact_size(Vec2::new(total_w, 28.0), Sense::hover());

    ui.painter()
        .rect_filled(track_r, CornerRadius::same(7), theme.segmented_track);
    ui.painter().rect_stroke(
        track_r,
        CornerRadius::same(7),
        Stroke::new(1.0, theme.hairline),
        StrokeKind::Inside,
    );

    let mut clicked = None;
    for (idx, _g) in galleys.into_iter().enumerate() {
        let sr = Rect::from_min_size(
            Pos2::new(track_r.min.x + 2.0 + idx as f32 * seg_w, track_r.min.y + 2.0),
            Vec2::new(seg_w, 24.0),
        );
        let resp = ui
            .interact(sr, ui.scope_id().with((id_salt, idx)), Sense::click())
            .on_hover_cursor(CursorIcon::PointingHand);
        let is_active = idx == active_idx;

        if idx > 0 && idx != active_idx && idx != active_idx + 1 {
            ui.painter().line_segment(
                [
                    Pos2::new(sr.min.x, sr.min.y + 5.0),
                    Pos2::new(sr.min.x, sr.max.y - 5.0),
                ],
                Stroke::new(1.0, theme.hairline),
            );
        }

        if is_active {
            ui.painter().rect_filled(
                sr.translate(Vec2::new(0.0, 0.5)),
                CornerRadius::same(5),
                Color32::from_black_alpha(18),
            );
            ui.painter()
                .rect_filled(sr, CornerRadius::same(5), theme.segmented_thumb);
            ui.painter().rect_stroke(
                sr,
                CornerRadius::same(5),
                Stroke::new(1.0, theme.button_border),
                StrokeKind::Inside,
            );
        } else if resp.hovered() {
            ui.painter()
                .rect_filled(sr, CornerRadius::same(5), theme.hover_bg);
        }

        let col = if is_active {
            theme.label
        } else {
            theme.secondary_label
        };
        let g_col = ui
            .painter()
            .layout_no_wrap(labels[idx].to_owned(), ui_font(12.0), col);
        paint_galley_in_rect(ui.painter(), sr, g_col, col);

        if resp.clicked() && !is_active {
            clicked = Some(idx);
        }
    }
    clicked
}

/// Authentic macOS `Picker(.menu)` (`NSPopUpButton`) with signature right-side blue/tinted `⌃⌄` badge
/// and rounded macOS popover menu.
pub fn swift_popup_picker(
    ui: &mut Ui,
    id_salt: &str,
    width: f32,
    options: &[&str],
    selected_idx: usize,
    theme: &XcodeTheme,
) -> Option<usize> {
    if options.is_empty() {
        return None;
    }
    let cur_label = options.get(selected_idx).copied().unwrap_or(options[0]);
    let pop_id = Id::NULL.with(("clashcraft_swift_popup", id_salt));
    let mut is_open = ui
        .ctx()
        .data_mut(|d| d.get_temp::<bool>(pop_id).unwrap_or(false));

    let (rect, _) = ui.allocate_exact_size(Vec2::new(width, 28.0), Sense::hover());
    let resp = ui
        .interact(rect, ui.scope_id().with(id_salt), Sense::click())
        .on_hover_cursor(CursorIcon::PointingHand);

    let p = ui.painter();
    let fill = if resp.hovered() || is_open {
        if theme.is_dark {
            Color32::from_rgb(0x36, 0x38, 0x41)
        } else {
            Color32::from_rgb(0xF7, 0xF7, 0xFA)
        }
    } else {
        theme.button_bg
    };
    p.rect(
        rect,
        CornerRadius::same(6),
        fill,
        Stroke::new(1.0, theme.button_border),
        StrokeKind::Inside,
    );

    // Subtle neutral macOS NSPopUpButton double-chevron pill on the right
    let chev_box = Rect::from_min_size(
        Pos2::new(rect.max.x - 21.0, rect.min.y + 4.0),
        Vec2::new(17.0, 20.0),
    );
    p.rect_filled(chev_box, CornerRadius::same(4), theme.subtle_bg);
    paint_sf_icon(
        p,
        Rect::from_center_size(chev_box.center(), Vec2::splat(11.5)),
        SfIcon::PopUpChevrons,
        theme.secondary_label,
    );

    let text_clip = Rect::from_min_max(
        Pos2::new(rect.min.x + 10.0, rect.min.y),
        Pos2::new((chev_box.min.x - 6.0).max(rect.min.x + 24.0), rect.max.y),
    );
    let tp = ui.painter_at(text_clip);
    let g = tp.layout_no_wrap(cur_label.to_owned(), ui_font(12.5), theme.label);
    paint_centered_galley(&tp, rect.min.x + 10.0, rect.center().y, g, theme.label);

    if resp.clicked() {
        is_open = !is_open;
        ui.ctx().data_mut(|d| d.insert_temp(pop_id, is_open));
    }

    let mut picked = None;
    if is_open {
        let screen = ui.ctx().content_rect();
        let est_h = (options.len() as f32) * 28.0 + 10.0;
        let menu_y = if rect.max.y + 4.0 + est_h > screen.max.y - 8.0 {
            (rect.min.y - 4.0 - est_h).max(screen.min.y + 8.0)
        } else {
            rect.max.y + 4.0
        };
        let menu_pos = Pos2::new(rect.min.x, menu_y);
        let area_resp = egui::Area::new(pop_id.with("area"))
            .order(Order::Tooltip)
            .movable(false)
            .fade_in(false)
            .fixed_pos(menu_pos)
            .show(ui.ctx(), |ui| {
                Frame::NONE
                    .fill(theme.popover_bg)
                    .stroke(Stroke::new(1.0, theme.popover_border))
                    .shadow(macos_popover_shadow(theme.is_dark))
                    .corner_radius(CornerRadius::same(8))
                    .inner_margin(Margin::same(5))
                    .show(ui, |ui| {
                        ui.set_min_width((width - 10.0).max(120.0));
                        ui.spacing_mut().item_spacing.y = 2.0;
                        for (idx, &opt) in options.iter().enumerate() {
                            let is_sel = idx == selected_idx;
                            let g = ui
                                .painter()
                                .layout_no_wrap(opt.to_owned(), ui_font(12.5), theme.label);
                            let row_w = (g.size().x + 36.0).max(width - 10.0);
                            let (rr, rresp) =
                                ui.allocate_exact_size(Vec2::new(row_w, 26.0), Sense::click());
                            let rresp = rresp.on_hover_cursor(CursorIcon::PointingHand);
                            let hovered = rresp.hovered();
                            if hovered {
                                ui.painter()
                                    .rect_filled(rr, CornerRadius::same(5), theme.accent);
                            }
                            let fg = if hovered {
                                Color32::WHITE
                            } else {
                                theme.label
                            };
                            if is_sel {
                                paint_sf_icon(
                                    ui.painter(),
                                    Rect::from_center_size(
                                        Pos2::new(rr.min.x + 12.0, rr.center().y),
                                        Vec2::splat(11.5),
                                    ),
                                    SfIcon::Checkmark,
                                    if hovered { Color32::WHITE } else { theme.accent },
                                );
                            }
                            let rg = ui.painter().layout_no_wrap(opt.to_owned(), ui_font(12.5), fg);
                            paint_centered_galley(
                                ui.painter(),
                                rr.min.x + 24.0,
                                rr.center().y,
                                rg,
                                fg,
                            );
                            if rresp.clicked() {
                                picked = Some(idx);
                            }
                        }
                    });
            });

        let esc = ui.ctx().input(|i| i.key_pressed(Key::Escape));
        let outside = ui.ctx().input(|i| i.pointer.any_pressed())
            && !pointer_inside_response(ui.ctx(), &resp)
            && !pointer_inside_response(ui.ctx(), &area_resp.response);
        if picked.is_some() || esc || outside {
            ui.ctx().data_mut(|d| d.insert_temp(pop_id, false));
        }
    }

    picked
}

pub struct SwiftTextFieldOut {
    pub changed: bool,
    pub submitted: bool,
    pub lost_focus: bool,
}

/// Authentic macOS SwiftUI `TextField(.roundedBorder)` (`28px` tall, `6px` radius, uniform `1px`
/// border, and `2.5px` Apple outer focus ring halo when focused).
pub fn swift_text_field(
    ui: &mut Ui,
    id_salt: &str,
    value: &mut String,
    hint: &str,
    width: f32,
    error: bool,
    theme: &XcodeTheme,
) -> SwiftTextFieldOut {
    let (rect, _) = ui.allocate_exact_size(Vec2::new(width, 28.0), Sense::hover());
    let edit_id = ui.scope_id().with(id_salt);
    let focused_prev = ui.ctx().memory(|m| m.has_focus(edit_id));

    let p = ui.painter();
    if error {
        p.rect_stroke(
            rect.expand(1.5),
            CornerRadius::same(7),
            Stroke::new(2.0, alpha_tint(theme.red, 95)),
            StrokeKind::Outside,
        );
    } else if focused_prev {
        p.rect_stroke(
            rect.expand(1.5),
            CornerRadius::same(7),
            Stroke::new(2.5, theme.focus_ring),
            StrokeKind::Outside,
        );
    }
    p.rect_filled(rect, CornerRadius::same(6), theme.input_bg);
    let border_col = if error {
        theme.red
    } else if focused_prev {
        theme.accent
    } else {
        theme.input_border
    };
    p.rect_stroke(
        rect,
        CornerRadius::same(6),
        Stroke::new(1.0, border_col),
        StrokeKind::Inside,
    );

    let inner = rect.shrink2(Vec2::new(9.0, 0.0));
    // Use `new_child` + vertically centered layout so TextEdit aligns dead-center in `28px` box
    // and never disturbs the parent horizontal layout cursor.
    let mut child = ui.new_child(
        UiBuilder::new()
            .max_rect(inner)
            .layout(Layout::left_to_right(Align::Center)),
    );
    let out = TextEdit::singleline(value)
        .id(edit_id)
        .frame(Frame::NONE)
        .font(ui_font(12.5))
        .text_color(theme.label)
        .align(egui::Align2::LEFT_CENTER)
        .hint_text(egui::RichText::new(hint).font(ui_font(12.5)).color(theme.tertiary_label))
        .desired_width(inner.width())
        .show(&mut child);
    let changed = out.response.changed();
    let lost_focus = out.response.lost_focus();
    let submitted = lost_focus && ui.input(|i| i.key_pressed(Key::Enter));

    SwiftTextFieldOut {
        changed,
        submitted,
        lost_focus,
    }
}

/// Xcode / macOS Toolbar rounded search field (`magnifyingglass` + live query + `×` clear button).
pub fn swift_search_field(
    ui: &mut Ui,
    id_salt: &str,
    query: &mut String,
    hint: &str,
    width: f32,
    theme: &XcodeTheme,
) -> bool {
    let (rect, _) = ui.allocate_exact_size(Vec2::new(width, 28.0), Sense::hover());
    let edit_id = ui.scope_id().with(id_salt);
    let focused = ui.ctx().memory(|m| m.has_focus(edit_id));

    let p = ui.painter();
    if focused {
        p.rect_stroke(
            rect.expand(1.5),
            CornerRadius::same(7),
            Stroke::new(2.5, theme.focus_ring),
            StrokeKind::Outside,
        );
    }
    p.rect_filled(rect, CornerRadius::same(6), theme.input_bg);
    p.rect_stroke(
        rect,
        CornerRadius::same(6),
        Stroke::new(1.0, if focused { theme.accent } else { theme.input_border }),
        StrokeKind::Inside,
    );

    paint_sf_icon(
        p,
        Rect::from_center_size(Pos2::new(rect.min.x + 13.0, rect.center().y), Vec2::splat(13.0)),
        SfIcon::Search,
        theme.tertiary_label,
    );

    let has_text = !query.is_empty();
    let right_pad = if has_text { 24.0 } else { 8.0 };
    let inner = Rect::from_min_max(
        Pos2::new(rect.min.x + 26.0, rect.min.y),
        Pos2::new((rect.max.x - right_pad).max(rect.min.x + 40.0), rect.max.y),
    );
    let mut child = ui.new_child(
        UiBuilder::new()
            .max_rect(inner)
            .layout(Layout::left_to_right(Align::Center)),
    );
    let out = TextEdit::singleline(query)
        .id(edit_id)
        .frame(Frame::NONE)
        .font(ui_font(12.0))
        .text_color(theme.label)
        .align(egui::Align2::LEFT_CENTER)
        .hint_text(egui::RichText::new(hint).font(ui_font(12.0)).color(theme.tertiary_label))
        .desired_width(inner.width())
        .show(&mut child);
    let mut changed = out.response.changed();

    if has_text {
        let clr_r = Rect::from_center_size(
            Pos2::new(rect.max.x - 13.0, rect.center().y),
            Vec2::splat(16.0),
        );
        let resp = ui
            .interact(clr_r, edit_id.with("clr"), Sense::click())
            .on_hover_cursor(CursorIcon::PointingHand);
        paint_sf_icon(
            ui.painter(),
            clr_r.shrink(3.0),
            SfIcon::Xmark,
            if resp.hovered() {
                theme.label
            } else {
                theme.tertiary_label
            },
        );
        if resp.clicked() {
            query.clear();
            changed = true;
        }
    }

    changed
}

/// Returns rounded corners matching a row inside a `10px`-rounded [`swift_grouped_card`]
/// so hover/selection fills never bleed square corners over the outer card border.
#[must_use]
pub const fn grouped_row_corners(idx: usize, total: usize) -> CornerRadius {
    let top = if idx == 0 { 9 } else { 0 };
    let bot = if idx + 1 == total { 9 } else { 0 };
    CornerRadius {
        nw: top,
        ne: top,
        sw: bot,
        se: bot,
    }
}

/// SwiftUI `Section` header above a grouped form card.
pub fn swift_section_header(ui: &mut Ui, title: &str, theme: &XcodeTheme) {
    ui.add_space(2.0);
    ui.horizontal(|ui| {
        ui.add_space(4.0);
        ui.label(
            egui::RichText::new(title)
                .font(ui_font(12.5))
                .strong()
                .color(theme.secondary_label),
        );
    });
    ui.add_space(5.0);
}

/// SwiftUI `Form(.grouped)` inset rounded card container (`10px` radius, `1px` border).
pub fn swift_grouped_card(
    ui: &mut Ui,
    width: f32,
    theme: &XcodeTheme,
    content: impl FnOnce(&mut Ui, f32),
) {
    Frame::NONE
        .fill(theme.card_bg)
        .stroke(Stroke::new(1.0, theme.card_border))
        .corner_radius(CornerRadius::same(10))
        .inner_margin(Margin::ZERO)
        .show(ui, |ui| {
            ui.set_width(width);
            ui.spacing_mut().item_spacing.y = 0.0;
            content(ui, width);
        });
}

/// One row inside a [`swift_grouped_card`] with right-control-first layout (zero overlap) and
/// optional `16px`-left-inset hairline divider below (`has_divider`).
pub fn swift_form_row(
    ui: &mut Ui,
    width: f32,
    title: &str,
    subtitle: Option<&str>,
    has_divider: bool,
    theme: &XcodeTheme,
    control: impl FnOnce(&mut Ui),
) {
    let est_wrap_w = (width - 32.0 - 236.0).max(110.0);
    let row_h = if let Some(sub) = subtitle {
        let sg = ui.painter().layout(
            sub.to_owned(),
            ui_font(11.5),
            theme.secondary_label,
            est_wrap_w,
        );
        if sg.rows.len() > 1 {
            (36.0 + sg.size().y + 14.0).max(56.0)
        } else {
            54.0
        }
    } else {
        42.0
    };

    let (rect, _) = ui.allocate_exact_size(Vec2::new(width, row_h), Sense::hover());

    // Render right control widgets FIRST via `new_child` (without disturbing parent layout cursor).
    let max_ctrl_span = (width * 0.68).max(340.0);
    let ctrl_r = Rect::from_min_max(
        Pos2::new((rect.max.x - max_ctrl_span).max(rect.min.x + 104.0), rect.min.y),
        Pos2::new(rect.max.x - 16.0, rect.max.y),
    );
    let mut ctrl_left = rect.max.x - 16.0;
    let mut child = ui.new_child(UiBuilder::new().max_rect(ctrl_r));
    let inner = child.with_layout(Layout::right_to_left(Align::Center), |ui| {
        ui.spacing_mut().item_spacing.x = 8.0;
        control(ui);
    });
    let used = inner.response.rect;
    if used.width() > 1.0 && used.min.x < ctrl_left {
        ctrl_left = used.min.x;
    }

    let text_x = rect.min.x + 16.0;
    let text_right = (ctrl_left - 16.0).max(text_x + 48.0);
    let text_max_w = (text_right - text_x).max(48.0);
    let tp = ui.painter_at(Rect::from_min_max(
        Pos2::new(text_x, rect.min.y + 4.0),
        Pos2::new(text_right, rect.max.y - 4.0),
    ));

    let tg = tp.layout_no_wrap(title.to_owned(), ui_font(13.0), theme.label);
    if let Some(sub) = subtitle {
        let sg = tp.layout(
            sub.to_owned(),
            ui_font(11.5),
            theme.secondary_label,
            text_max_w,
        );
        if sg.rows.len() <= 1 {
            paint_centered_galley(&tp, text_x, rect.min.y + 19.0, tg, theme.label);
            paint_centered_galley(&tp, text_x, rect.min.y + 37.5, sg, theme.secondary_label);
        } else {
            let tg_h = tg.size().y;
            let block_h = tg_h + 3.0 + sg.size().y;
            let top = (rect.center().y - block_h * 0.5).max(rect.min.y + 7.0);
            paint_centered_galley(&tp, text_x, top + tg_h * 0.5, tg, theme.label);
            tp.galley(
                Pos2::new(text_x, top + tg_h + 3.0),
                sg,
                theme.secondary_label,
            );
        }
    } else {
        paint_centered_galley(&tp, text_x, rect.center().y, tg, theme.label);
    }

    if has_divider {
        ui.painter().line_segment(
            [
                Pos2::new(rect.min.x + 16.0, rect.max.y - 0.5),
                Pos2::new(rect.max.x, rect.max.y - 0.5),
            ],
            Stroke::new(1.0, theme.hairline),
        );
    }
}

/// Classic 8-spoke Apple macOS `NSProgressIndicator` gear spinner.
pub fn paint_swift_spinner(
    ui: &Ui,
    painter: &egui::Painter,
    center: Pos2,
    radius: f32,
    color: Color32,
) {
    let t = ui.ctx().input(|i| i.time) as f32;
    let step = (t * 10.0).floor() as usize;
    let inner_r = radius * 0.48;
    for i in 0..8usize {
        let angle = (i as f32) * std::f32::consts::TAU / 8.0 - std::f32::consts::FRAC_PI_2;
        let age = (8 + i - (step % 8)) % 8;
        let alpha = (48 + age * 28).min(245) as u8;
        let col = Color32::from_rgba_unmultiplied(color.r(), color.g(), color.b(), alpha);
        let p0 = Pos2::new(
            center.x + inner_r * angle.cos(),
            center.y + inner_r * angle.sin(),
        );
        let p1 = Pos2::new(
            center.x + radius * angle.cos(),
            center.y + radius * angle.sin(),
        );
        painter.line_segment([p0, p1], Stroke::new((radius * 0.24).max(1.5), col));
    }
    ui.ctx()
        .request_repaint_after(std::time::Duration::from_millis(45));
}

/// Smooth SwiftUI horizontal `ProgressView` bar (`fraction: None` = indeterminate glide).
pub fn paint_swift_progress_bar(
    ui: &Ui,
    painter: &egui::Painter,
    rect: Rect,
    fraction: Option<f32>,
    theme: &XcodeTheme,
) {
    let r = (rect.height() * 0.5).round().clamp(2.0, 6.0) as u8;
    painter.rect_filled(rect, CornerRadius::same(r), theme.segmented_track);
    if let Some(f) = fraction {
        let w = (rect.width() * f.clamp(0.0, 1.0)).max(if f > 0.01 { rect.height() } else { 0.0 });
        if w > 0.5 {
            painter.rect_filled(
                Rect::from_min_size(rect.min, Vec2::new(w, rect.height())),
                CornerRadius::same(r),
                theme.accent,
            );
        }
    } else {
        let t = (ui.ctx().input(|i| i.time) * 0.85).fract() as f32;
        let seg_w = rect.width() * 0.32;
        let x0 = rect.min.x - seg_w + t * (rect.width() + seg_w * 2.0);
        let pill = Rect::from_min_max(
            Pos2::new(x0.max(rect.min.x), rect.min.y),
            Pos2::new((x0 + seg_w).min(rect.max.x), rect.max.y),
        );
        if pill.width() > 1.0 {
            painter.rect_filled(pill, CornerRadius::same(r), theme.accent);
        }
        ui.ctx()
            .request_repaint_after(std::time::Duration::from_millis(16));
    }
}

/// Clean macOS SwiftUI `ContentUnavailableView` empty state with colorful gradient squircle badge
/// and optional CTA button.
pub fn paint_swift_empty_state(
    ui: &mut Ui,
    rect: Rect,
    icon: SfIcon,
    badge_tone: MacBadgeTone,
    title: &str,
    cta_label: Option<&str>,
    theme: &XcodeTheme,
) -> bool {
    let p = ui.painter();
    let cy = rect.center().y - if cta_label.is_some() { 18.0 } else { 4.0 };
    let badge_r = Rect::from_center_size(Pos2::new(rect.center().x, cy - 26.0), Vec2::splat(48.0));
    paint_macos_nav_badge(p, badge_r, icon, badge_tone, theme.is_dark, false);

    let tg = p.layout_no_wrap(title.to_owned(), ui_font(13.5), theme.secondary_label);
    paint_centered_galley(
        p,
        rect.center().x - tg.size().x * 0.5,
        cy + 16.0,
        tg,
        theme.secondary_label,
    );

    let mut clicked = false;
    if let Some(cta) = cta_label {
        let btn_area = Rect::from_center_size(
            Pos2::new(rect.center().x, cy + 52.0),
            Vec2::new(220.0, 32.0),
        );
        ui.scope_builder(UiBuilder::new().max_rect(btn_area), |ui| {
            ui.with_layout(Layout::top_down(Align::Center), |ui| {
                if swift_button(
                    ui,
                    cta,
                    SwiftButtonStyle::Prominent,
                    Some(SfIcon::Plus),
                    96.0,
                    true,
                    theme,
                ) {
                    clicked = true;
                }
            });
        });
    }
    clicked
}

fn lerp_color(a: Color32, b: Color32, t: f32) -> Color32 {
    let t = t.clamp(0.0, 1.0);
    let inv = 1.0 - t;
    Color32::from_rgba_unmultiplied(
        (f32::from(a.r()) * inv + f32::from(b.r()) * t).round() as u8,
        (f32::from(a.g()) * inv + f32::from(b.g()) * t).round() as u8,
        (f32::from(a.b()) * inv + f32::from(b.b()) * t).round() as u8,
        255,
    )
}
