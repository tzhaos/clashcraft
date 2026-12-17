//! Main workbench shell (`1040×680` = `36px` title bar + collapsible sidebar + `44px` page toolbar + detail canvas).

pub mod diagnostics;
pub mod overview;
pub mod profiles;
pub mod proxies;
pub mod settings;
pub mod tables;

use std::path::PathBuf;
use std::sync::Arc;

use clashcraft_core::{LogLevel, ProfileStore, ProxyMode};
use egui::{
    Align, Align2, Color32, Context, CornerRadius, CursorIcon, Frame, Id, Layout, Margin, Order,
    Pos2, Rect, ScrollArea, Sense, Stroke, StrokeKind, Ui, UiBuilder, Vec2, ViewportCommand,
};
use parking_lot::Mutex;

use crate::fonts::{layout_ellipsis, mono_font, paint_centered_galley, sanitize_display_name, ui_font, ui_font_bold};
use crate::i18n::tr;
use crate::icons::{MacBadgeTone, SfIcon, paint_app_logo, paint_macos_nav_badge, paint_sf_icon};
use crate::session::{
    ActiveContextMenu, AddSubscriptionDialogState, ClashPanelHost, ClashViewTab,
    EditProfileDialogState, EditRuleDialogState, ProxyEnvShell, ProxySortMode, RULE_TYPE_OPTIONS,
    RulesSubTab, ToastNotice, ToastTone, UPDATE_INTERVAL_HOURS, UPDATE_INTERVAL_KEYS,
};
use crate::swift_kit::{
    MacMenuEntry, MacMenuOutcome, SwiftButtonStyle, macos_popover_shadow, paint_swift_spinner,
    show_macos_context_menu, show_macos_modal_sheet, swift_button, swift_icon_btn,
    swift_popup_picker, swift_search_field, swift_segmented, swift_text_field,
};
use crate::xcode_theme::XcodeTheme;

pub const SIDEBAR_EXPANDED_W: f32 = 196.0;
pub const SIDEBAR_RAIL_W: f32 = 64.0;
pub const SIDEBAR_WIDTH: f32 = SIDEBAR_EXPANDED_W;
pub const TITLEBAR_HEIGHT: f32 = 36.0;
pub const TOOLBAR_HEIGHT: f32 = 44.0;
pub const PROXY_GROUP_LIST_WIDTH: f32 = 188.0;
const WIN_CTRLS_WIDTH: f32 = 114.0;
const PICKER_STATE_KEY: &str = "clashcraft_async_file_picker";
const SIDEBAR_ANIM_KEY: &str = "clashcraft_sidebar_anim_w";

#[derive(Clone, Debug, PartialEq, Eq)]
pub enum FilePickTarget {
    LocalYaml,
    ExportProfileYaml { profile_id: String, suggested: String },
    ExportBackup,
    ImportBackup,
}

type PickedFileResult = Option<(FilePickTarget, Option<PathBuf>)>;

#[derive(Clone, Default)]
struct AsyncFilePickerSlot {
    pending: Arc<Mutex<PickedFileResult>>,
    busy: Arc<Mutex<bool>>,
}

/// Spawns a native Windows file dialog on a background thread so the UI thread never blocks.
pub fn trigger_async_file_pick(ctx: &Context, target: FilePickTarget) {
    let id = Id::NULL.with(PICKER_STATE_KEY);
    let slot = ctx.data_mut(|d| d.get_temp_mut_or_default::<AsyncFilePickerSlot>(id).clone());
    {
        let mut busy = slot.busy.lock();
        if *busy {
            return;
        }
        *busy = true;
    }
    let ctx_cl = ctx.clone();
    std::thread::spawn(move || {
        let picked = match &target {
            FilePickTarget::LocalYaml => rfd::FileDialog::new()
                .add_filter("Clash YAML", &["yaml", "yml"])
                .pick_file(),
            FilePickTarget::ExportProfileYaml { suggested, .. } => rfd::FileDialog::new()
                .add_filter("Clash YAML", &["yaml", "yml"])
                .set_file_name(suggested)
                .save_file(),
            FilePickTarget::ExportBackup => rfd::FileDialog::new()
                .add_filter("ClashCraft Backup", &["zip"])
                .set_file_name("ClashCraft-Backup.zip")
                .save_file(),
            FilePickTarget::ImportBackup => rfd::FileDialog::new()
                .add_filter("ClashCraft Backup", &["zip"])
                .pick_file(),
        };
        *slot.pending.lock() = Some((target, picked));
        *slot.busy.lock() = false;
        ctx_cl.request_repaint();
    });
}

fn poll_async_file_pick(ctx: &Context, host: &mut ClashPanelHost) {
    let id = Id::NULL.with(PICKER_STATE_KEY);
    let ready = ctx.data_mut(|d| {
        let slot = d.get_temp_mut_or_default::<AsyncFilePickerSlot>(id);
        slot.pending.lock().take()
    });
    if let Some((target, Some(path))) = ready {
        match target {
            FilePickTarget::LocalYaml => host.import_local_profile(path),
            FilePickTarget::ExportProfileYaml { profile_id, .. } => {
                host.export_profile_yaml(&profile_id, &path);
            }
            FilePickTarget::ExportBackup => host.export_backup_zip(path),
            FilePickTarget::ImportBackup => host.import_backup_zip(path),
        }
    }
}

/// Shell chrome actions returned from the workbench view to the outer `eframe` host.
#[derive(Clone, Copy, Debug, Default)]
pub struct WorkbenchShellOut {
    pub request_close_window: bool,
    pub theme_changed: bool,
}

/// Shared scrollable padded detail canvas helper.
pub fn swift_detail_scroll(
    ui: &mut Ui,
    id_salt: &str,
    pad: f32,
    content: impl FnOnce(&mut Ui, f32),
) {
    let avail = ui.available_size();
    let inner_w = (avail.x - pad * 2.0).max(240.0);
    ScrollArea::vertical()
        .id_salt(id_salt)
        .auto_shrink([false, false])
        .show(ui, |ui| {
            Frame::NONE
                .inner_margin(Margin::same(pad as i8))
                .show(ui, |ui| {
                    ui.set_width(inner_w);
                    ui.spacing_mut().item_spacing.y = 0.0;
                    content(ui, inner_w);
                });
        });
}

/// Opens a directory in Windows Explorer without blocking.
pub fn open_folder_in_explorer(path: &std::path::Path) {
    let _ = craft_win_shell::native_shell_execute("open", &path.to_string_lossy(), None, None);
}

/// Extracts a concise root domain (`anthropic.com` from `api.anthropic.com`) for quick rule menus.
#[must_use]
pub fn extract_root_domain(host: &str) -> String {
    let h = host.trim().trim_end_matches('.');
    if h.is_empty() || h.parse::<std::net::IpAddr>().is_ok() {
        return h.to_owned();
    }
    let parts: Vec<&str> = h.split('.').collect();
    if parts.len() >= 2 {
        format!("{}.{}", parts[parts.len() - 2], parts[parts.len() - 1])
    } else {
        h.to_owned()
    }
}

/// Renders the complete minimalist **ClashCraft** workbench.
pub fn show_clashcraft_workbench(
    ctx: &Context,
    ui: &mut Ui,
    host: &mut ClashPanelHost,
    toasts: &mut Vec<ToastNotice>,
    frameless: bool,
    theme: &XcodeTheme,
) -> WorkbenchShellOut {
    poll_async_file_pick(ctx, host);
    merge_toasts(toasts, host.take_notifications());

    // Ctrl+B cycles sidebar: 0 (Expanded 196px) -> 1 (Icon Rail 64px) -> 2 (Hidden 0px)
    if !ctx.egui_wants_keyboard_input()
        && ctx.input(|i| i.modifiers.command && i.key_pressed(egui::Key::B))
    {
        cycle_sidebar_mode(host);
    }

    let mut out = WorkbenchShellOut::default();
    let full = ui.max_rect();
    ui.painter()
        .rect_filled(full, CornerRadius::ZERO, theme.window_bg);

    // 1. Standalone full-width top window title bar (drag zone + centered view title + window controls)
    let body_rect = if frameless {
        let tb_rect = Rect::from_min_size(full.min, Vec2::new(full.width(), TITLEBAR_HEIGHT));
        render_title_bar(ctx, ui, tb_rect, host, theme, &mut out);
        ui.painter().line_segment(
            [
                Pos2::new(tb_rect.min.x, tb_rect.max.y - 0.5),
                Pos2::new(tb_rect.max.x, tb_rect.max.y - 0.5),
            ],
            Stroke::new(1.0, theme.hairline),
        );
        Rect::from_min_max(Pos2::new(full.min.x, tb_rect.max.y), full.max)
    } else {
        full
    };

    // 2. Animated 3-state Left Sidebar (Expanded 196px / Icon Rail 64px / Hidden 0px)
    let sb_mode = host.settings.sidebar_mode % 3;
    let target_sb_w = match sb_mode {
        1 => SIDEBAR_RAIL_W,
        2 => 0.0,
        _ => SIDEBAR_EXPANDED_W,
    };
    let anim_id = Id::NULL.with(SIDEBAR_ANIM_KEY);
    let cur_sb_w = animate_sidebar_width(ctx, anim_id, target_sb_w);
    let sb_rect = Rect::from_min_size(body_rect.min, Vec2::new(cur_sb_w, body_rect.height()));
    if cur_sb_w > 1.5 {
        render_sidebar(ui, sb_rect, host, theme);
        ui.painter().line_segment(
            [
                Pos2::new(sb_rect.max.x - 0.5, sb_rect.min.y),
                Pos2::new(sb_rect.max.x - 0.5, sb_rect.max.y),
            ],
            Stroke::new(1.0, theme.hairline),
        );
    }

    // 3. Right column: optional 44px Page Toolbar (only on views with toolbar controls) + Detail Canvas
    let detail_rect = Rect::from_min_max(Pos2::new(sb_rect.max.x, body_rect.min.y), body_rect.max);
    let canvas_rect = if tab_has_toolbar(host.active_view) {
        let hdr_rect = Rect::from_min_size(
            detail_rect.min,
            Vec2::new(detail_rect.width(), TOOLBAR_HEIGHT),
        );
        render_page_header(ctx, ui, hdr_rect, host, theme);
        ui.painter().line_segment(
            [
                Pos2::new(hdr_rect.min.x, hdr_rect.max.y - 0.5),
                Pos2::new(hdr_rect.max.x, hdr_rect.max.y - 0.5),
            ],
            Stroke::new(1.0, theme.hairline),
        );
        Rect::from_min_max(
            Pos2::new(detail_rect.min.x, hdr_rect.max.y),
            detail_rect.max,
        )
    } else {
        detail_rect
    };
    ui.scope_builder(UiBuilder::new().max_rect(canvas_rect), |ui| {
        match host.active_view {
            ClashViewTab::Overview => overview::show_overview_view(ui, host, theme),
            ClashViewTab::Proxies => proxies::show_proxies_view(ui, host, theme),
            ClashViewTab::Profiles => profiles::show_profiles_view(ui, host, theme),
            ClashViewTab::Connections => tables::show_connections_view(ui, host, theme),
            ClashViewTab::Rules => tables::show_rules_view(ui, host, theme),
            ClashViewTab::Logs => tables::show_logs_view(ui, host, theme),
            ClashViewTab::Diagnostics => diagnostics::show_diagnostics_view(ui, host, theme),
            ClashViewTab::Settings => {
                if settings::show_settings_view(ui, host, theme) {
                    out.theme_changed = true;
                }
            }
        }
    });

    // 3. Active single minimalist context menu (if open)
    if let Some(menu) = host.active_menu.clone() {
        render_active_context_menu(ctx, full, &menu, host, theme);
    }

    // 4. Modal sheets (Import / Edit Subscription / Add-Edit Rule) centered in canvas_rect
    if host.add_sub_dialog.is_some() {
        render_import_subscription_modal(ctx, canvas_rect, host, theme);
    } else if host.edit_profile_dialog.is_some() {
        render_edit_profile_modal(ctx, canvas_rect, host, theme);
    } else if host.edit_rule_dialog.is_some() {
        render_edit_rule_modal(ctx, canvas_rect, host, theme);
    }

    // 5. Unified centered bottom-pill toast notifications
    if !toasts.is_empty() {
        let bottom_inset = if host.active_view == ClashViewTab::Connections
            && host.selected_connection_id.is_some()
        {
            54.0
        } else {
            20.0
        };
        render_toasts(ctx, canvas_rect, bottom_inset, toasts, theme);
    }

    if frameless {
        ui.painter().rect_stroke(
            full,
            CornerRadius::ZERO,
            Stroke::new(1.0, theme.hairline),
            StrokeKind::Inside,
        );
    }

    out
}

fn nav_badge_spec(tab: ClashViewTab) -> (SfIcon, MacBadgeTone) {
    match tab {
        ClashViewTab::Overview => (SfIcon::Gauge, MacBadgeTone::Blue),
        ClashViewTab::Proxies => (SfIcon::Network, MacBadgeTone::Cyan),
        ClashViewTab::Profiles => (SfIcon::Layers, MacBadgeTone::Indigo),
        ClashViewTab::Connections => (SfIcon::Connections, MacBadgeTone::Green),
        ClashViewTab::Rules => (SfIcon::Branch, MacBadgeTone::Orange),
        ClashViewTab::Logs => (SfIcon::Terminal, MacBadgeTone::Slate),
        ClashViewTab::Diagnostics => (SfIcon::Activity, MacBadgeTone::Purple),
        ClashViewTab::Settings => (SfIcon::Gear, MacBadgeTone::Gray),
    }
}

fn cycle_sidebar_mode(host: &mut ClashPanelHost) {
    host.settings.sidebar_mode = (host.settings.sidebar_mode + 1) % 3;
    host.settings.sidebar_collapsed = host.settings.sidebar_mode != 0;
    host.save_settings();
}

fn animate_sidebar_width(ctx: &Context, id: Id, target: f32) -> f32 {
    let dt = ctx.input(|i| i.unstable_dt).clamp(0.001, 0.05);
    let prev = ctx.data_mut(|d| d.get_temp::<f32>(id)).unwrap_or(target);
    let alpha = 1.0 - (-22.0 * dt).exp();
    let next = if (prev - target).abs() < 0.35 {
        target
    } else {
        ctx.request_repaint_after(std::time::Duration::from_millis(16));
        prev + (target - prev) * alpha
    };
    ctx.data_mut(|d| d.insert_temp(id, next));
    next
}

const fn tab_has_toolbar(tab: ClashViewTab) -> bool {
    !matches!(tab, ClashViewTab::Overview | ClashViewTab::Settings)
}

fn render_title_bar(
    ctx: &Context,
    ui: &mut Ui,
    rect: Rect,
    host: &mut ClashPanelHost,
    theme: &XcodeTheme,
    out: &mut WorkbenchShellOut,
) {
    ui.painter()
        .rect_filled(rect, CornerRadius::ZERO, theme.sidebar_bg);

    // Drag & double-click-to-maximize zone excluding left sidebar toggle and right window controls
    let drag_r = Rect::from_min_max(
        Pos2::new(rect.min.x + 38.0, rect.min.y),
        Pos2::new((rect.max.x - WIN_CTRLS_WIDTH).max(rect.min.x + 38.0), rect.max.y),
    );
    let drag = ui.interact(
        drag_r,
        ui.scope_id().with("cc_titlebar_drag"),
        Sense::click_and_drag(),
    );
    if drag.drag_started() {
        ctx.send_viewport_cmd(ViewportCommand::StartDrag);
    }
    if drag.double_clicked() {
        let max = ctx.input(|i| i.viewport().maximized.unwrap_or(false));
        ctx.send_viewport_cmd(ViewportCommand::Maximized(!max));
    }

    // Top-left: pinned sidebar toggle button (always accessible regardless of active view or sidebar state)
    let btn_r = Rect::from_center_size(
        Pos2::new(rect.min.x + 22.0, rect.center().y),
        Vec2::splat(26.0),
    );
    let mut child = ui.new_child(UiBuilder::new().max_rect(btn_r));
    if swift_icon_btn(
        &mut child,
        "tb_sb_toggle",
        SfIcon::SidebarLeft,
        false,
        false,
        true,
        theme,
    ) {
        cycle_sidebar_mode(host);
    }

    // Center: active view title
    let title_g = ui.painter().layout_no_wrap(
        tr(host.active_view.label_key()).to_owned(),
        ui_font_bold(13.5),
        theme.label,
    );
    paint_centered_galley(
        ui.painter(),
        rect.center().x - title_g.size().x * 0.5,
        rect.center().y,
        title_g,
        theme.label,
    );

    // Right: Minimize / Maximize / Close
    render_window_controls(ctx, ui, rect, theme, out);
}

fn render_sidebar(
    ui: &mut Ui,
    rect: Rect,
    host: &mut ClashPanelHost,
    theme: &XcodeTheme,
) {
    let w = rect.width();
    let is_rail = w < 120.0;
    let label_alpha = ((w - 108.0) / 56.0).clamp(0.0, 1.0);

    ui.scope_builder(UiBuilder::new().max_rect(rect), |ui| {
        ui.set_clip_rect(rect);
        ui.painter()
            .rect_filled(rect, CornerRadius::ZERO, theme.sidebar_bg);

        // Top brand header: enlarged Logo + ClashCraft title
        let brand_h = 54.0;
        let brand_cy = rect.min.y + brand_h * 0.5 + 2.0;
        let logo_cx = if is_rail {
            rect.center().x
        } else {
            rect.min.x + 32.0
        };
        let logo_r = Rect::from_center_size(Pos2::new(logo_cx, brand_cy), Vec2::splat(32.0));
        paint_app_logo(ui.painter(), logo_r);
        if !is_rail && label_alpha > 0.05 {
            let tcol = theme.label.gamma_multiply(label_alpha);
            let brand_g = ui
                .painter()
                .layout_no_wrap("ClashCraft".to_owned(), ui_font_bold(16.0), tcol);
            paint_centered_galley(ui.painter(), rect.min.x + 56.0, brand_cy, brand_g, tcol);
        }

        // 7 primary navigation rows
        let nav_pad_x = if is_rail { 0.0 } else { 10.0 };
        let nav_r = Rect::from_min_max(
            Pos2::new(rect.min.x + nav_pad_x, rect.min.y + brand_h + 6.0),
            Pos2::new(
                rect.max.x - nav_pad_x,
                (rect.max.y - 92.0).max(rect.min.y + brand_h + 44.0),
            ),
        );
        ui.scope_builder(UiBuilder::new().max_rect(nav_r), |ui| {
            ui.spacing_mut().item_spacing.y = if is_rail { 4.0 } else { 3.0 };
            for tab in ClashViewTab::PRIMARY {
                let clicked = if is_rail {
                    render_sidebar_rail_row(ui, w, tab, host.active_view == tab, theme)
                } else {
                    render_sidebar_row(
                        ui,
                        nav_r.width(),
                        tab,
                        host.active_view == tab,
                        label_alpha,
                        theme,
                    )
                };
                if clicked {
                    switch_view(host, tab);
                }
            }
        });

        // Bottom footer: Settings + clickable 127.0.0.1:port endpoint
        let port_h = 28.0;
        let port_r = if is_rail {
            Rect::from_center_size(
                Pos2::new(rect.center().x, rect.max.y - 22.0),
                Vec2::splat(30.0),
            )
        } else {
            Rect::from_min_max(
                Pos2::new(rect.min.x + 12.0, rect.max.y - 10.0 - port_h),
                Pos2::new(rect.max.x - 12.0, rect.max.y - 10.0),
            )
        };
        let set_h = if is_rail { 42.0 } else { 40.0 };
        let settings_r = Rect::from_min_max(
            Pos2::new(rect.min.x + nav_pad_x, port_r.min.y - set_h - 6.0),
            Pos2::new(rect.max.x - nav_pad_x, port_r.min.y - 6.0),
        );
        ui.scope_builder(UiBuilder::new().max_rect(settings_r), |ui| {
            let clicked = if is_rail {
                render_sidebar_rail_row(
                    ui,
                    w,
                    ClashViewTab::Settings,
                    host.active_view == ClashViewTab::Settings,
                    theme,
                )
            } else {
                render_sidebar_row(
                    ui,
                    settings_r.width(),
                    ClashViewTab::Settings,
                    host.active_view == ClashViewTab::Settings,
                    label_alpha,
                    theme,
                )
            };
            if clicked {
                switch_view(host, ClashViewTab::Settings);
            }
        });

        render_sidebar_port_button(ui, port_r, host, is_rail, label_alpha, theme);
    });
}

fn render_sidebar_port_button(
    ui: &mut Ui,
    port_r: Rect,
    host: &mut ClashPanelHost,
    is_rail: bool,
    label_alpha: f32,
    theme: &XcodeTheme,
) {
    let ep_txt = format!("127.0.0.1:{}", host.settings.mixed_port);
    let mut port_resp = ui
        .interact(port_r, ui.scope_id().with("cc_port_btn"), Sense::click())
        .on_hover_cursor(CursorIcon::PointingHand);
    if is_rail {
        port_resp = port_resp.on_hover_text(&ep_txt);
    }
    let port_menu_open = matches!(host.active_menu, Some(ActiveContextMenu::PortMenu { .. }));
    if port_resp.hovered() || port_menu_open {
        ui.painter()
            .rect_filled(port_r, CornerRadius::same(7), theme.hover_bg);
    }
    let sys_on = host.is_system_proxy_active();
    let tun_on = host
        .live_tun_verified
        .unwrap_or(host.settings.tun_enabled)
        && (host.is_core_running() || host.is_isolated());
    let dot_col = match (sys_on, tun_on) {
        (true, true) => theme.purple,
        (true, false) => theme.accent,
        (false, true) => theme.green,
        (false, false) => theme.tertiary_label,
    };
    if is_rail {
        ui.painter().circle_filled(port_r.center(), 4.2, dot_col);
    } else {
        ui.painter().circle_filled(
            Pos2::new(port_r.min.x + 12.0, port_r.center().y),
            3.5,
            dot_col,
        );
        if label_alpha > 0.05 {
            let tcol = theme.tertiary_label.gamma_multiply(label_alpha);
            let ep_g = ui.painter().layout_no_wrap(ep_txt, mono_font(11.5), tcol);
            paint_centered_galley(ui.painter(), port_r.min.x + 22.0, port_r.center().y, ep_g, tcol);
        }
    }
    if port_resp.clicked() {
        if port_menu_open {
            host.active_menu = None;
        } else {
            host.active_menu = Some(ActiveContextMenu::PortMenu {
                anchor: Pos2::new(port_r.min.x - 2.0, port_r.min.y - 6.0),
            });
        }
    }
}

fn sidebar_selection_pill(is_dark: bool) -> Color32 {
    if is_dark {
        Color32::from_rgb(0x32, 0x34, 0x3D)
    } else {
        Color32::from_rgb(0xDC, 0xDD, 0xE5)
    }
}

fn render_sidebar_row(
    ui: &mut Ui,
    width: f32,
    tab: ClashViewTab,
    active: bool,
    label_alpha: f32,
    theme: &XcodeTheme,
) -> bool {
    let (r, resp) = ui.allocate_exact_size(Vec2::new(width.max(24.0), 40.0), Sense::click());
    let resp = resp.on_hover_cursor(CursorIcon::PointingHand);
    if active {
        ui.painter()
            .rect_filled(r, CornerRadius::same(8), sidebar_selection_pill(theme.is_dark));
    } else if resp.hovered() {
        ui.painter()
            .rect_filled(r, CornerRadius::same(8), theme.hover_bg);
    }
    let (icon, tone) = nav_badge_spec(tab);
    // 30.0 * (56 / 64) = 26.25px crisp visual squircle tile (+72% area vs 20px)
    paint_macos_nav_badge(
        ui.painter(),
        Rect::from_center_size(Pos2::new(r.min.x + 22.0, r.center().y), Vec2::splat(30.0)),
        icon,
        tone,
        theme.is_dark,
    );
    if label_alpha > 0.05 {
        let tcol = theme.label.gamma_multiply(label_alpha);
        let g = ui
            .painter()
            .layout_no_wrap(tr(tab.label_key()).to_owned(), ui_font(13.5), tcol);
        paint_centered_galley(ui.painter(), r.min.x + 46.0, r.center().y, g, tcol);
    }
    resp.clicked()
}

fn render_sidebar_rail_row(
    ui: &mut Ui,
    rail_width: f32,
    tab: ClashViewTab,
    active: bool,
    theme: &XcodeTheme,
) -> bool {
    let (band, _) = ui.allocate_exact_size(Vec2::new(rail_width.max(12.0), 42.0), Sense::hover());
    let pill = Rect::from_center_size(band.center(), Vec2::splat(42.0));
    let resp = ui
        .interact(pill, ui.scope_id().with(("sb_rail", tab)), Sense::click())
        .on_hover_cursor(CursorIcon::PointingHand)
        .on_hover_text(tr(tab.label_key()));
    if active {
        ui.painter()
            .rect_filled(pill, CornerRadius::same(10), sidebar_selection_pill(theme.is_dark));
    } else if resp.hovered() {
        ui.painter()
            .rect_filled(pill, CornerRadius::same(10), theme.hover_bg);
    }
    let (icon, tone) = nav_badge_spec(tab);
    // 32.0 * (56 / 64) = 28.0px crisp visual squircle tile in icon-rail mode
    paint_macos_nav_badge(
        ui.painter(),
        Rect::from_center_size(pill.center(), Vec2::splat(32.0)),
        icon,
        tone,
        theme.is_dark,
    );
    resp.clicked()
}

fn switch_view(host: &mut ClashPanelHost, tab: ClashViewTab) {
    host.active_menu = None;
    host.active_view = tab;
    match tab {
        ClashViewTab::Proxies if host.is_core_running() && host.proxies.groups.is_empty() => {
            host.refresh_proxies();
        }
        ClashViewTab::Rules if host.is_core_running() && host.rules.is_empty() => {
            host.refresh_rules();
        }
        _ => {}
    }
}

fn render_page_header(
    ctx: &Context,
    ui: &mut Ui,
    rect: Rect,
    host: &mut ClashPanelHost,
    theme: &XcodeTheme,
) {
    ui.painter()
        .rect_filled(rect, CornerRadius::ZERO, theme.toolbar_bg);

    let right_limit = rect.max.x - 16.0;

    match host.active_view {
        ClashViewTab::Overview
        | ClashViewTab::Profiles
        | ClashViewTab::Connections
        | ClashViewTab::Diagnostics
        | ClashViewTab::Settings => {}
        ClashViewTab::Proxies => {
            // [规则 | 全局 | 直连] segmented control aligned above group list
            let mode_r = Rect::from_min_size(
                Pos2::new(rect.min.x + 12.0, rect.min.y),
                Vec2::new(PROXY_GROUP_LIST_WIDTH - 24.0, rect.height()),
            );
            let mut mode_end_x = rect.min.x + PROXY_GROUP_LIST_WIDTH;
            ui.scope_builder(UiBuilder::new().max_rect(mode_r), |ui| {
                let inner = ui.with_layout(Layout::left_to_right(Align::Center), |ui| {
                    let labels = [tr("Rule"), tr("Global"), tr("Direct")];
                    let idx = match host.settings.mode {
                        ProxyMode::Rule => 0,
                        ProxyMode::Global => 1,
                        ProxyMode::Direct => 2,
                    };
                    if let Some(next) = swift_segmented(ui, "hdr_proxy_mode", &labels, idx, 48.0, theme) {
                        let m = match next {
                            1 => ProxyMode::Global,
                            2 => ProxyMode::Direct,
                            _ => ProxyMode::Rule,
                        };
                        host.switch_mode(m);
                    }
                });
                if inner.response.rect.max.x > mode_end_x {
                    mode_end_x = inner.response.rect.max.x;
                }
            });
            // Selected group title aligned with node grid
            let title_x = (mode_end_x + 16.0).max(rect.min.x + PROXY_GROUP_LIST_WIDTH + 16.0);
            let title_max_w = (right_limit - 312.0 - title_x).max(60.0);
            let gname = host
                .primary_group()
                .map_or_else(|| tr("Nodes").to_owned(), |g| sanitize_display_name(&g.name));
            let tg = layout_ellipsis(ui.painter(), gname, ui_font_bold(14.0), theme.label, title_max_w);
            paint_centered_galley(ui.painter(), title_x, rect.center().y, tg, theme.label);
        }
        ClashViewTab::Rules => {
            let seg_r = Rect::from_min_size(
                Pos2::new(rect.min.x + 18.0, rect.min.y),
                Vec2::new(220.0, rect.height()),
            );
            ui.scope_builder(UiBuilder::new().max_rect(seg_r), |ui| {
                ui.with_layout(Layout::left_to_right(Align::Center), |ui| {
                    let labels = [tr("Priority Rules"), tr("All Rules")];
                    let idx = usize::from(host.rules_tab == RulesSubTab::All);
                    if let Some(next) = swift_segmented(ui, "hdr_rules_sub", &labels, idx, 72.0, theme) {
                        host.rules_tab = if next == 1 {
                            RulesSubTab::All
                        } else {
                            RulesSubTab::Priority
                        };
                        if host.rules_tab == RulesSubTab::All
                            && host.is_core_running()
                            && host.rules.is_empty()
                        {
                            host.refresh_rules();
                        }
                    }
                });
            });
        }
        ClashViewTab::Logs => {
            let seg_r = Rect::from_min_size(
                Pos2::new(rect.min.x + 18.0, rect.min.y),
                Vec2::new(240.0, rect.height()),
            );
            ui.scope_builder(UiBuilder::new().max_rect(seg_r), |ui| {
                ui.with_layout(Layout::left_to_right(Align::Center), |ui| {
                    let labels = [tr("All"), "Info", "Warn", "Error"];
                    let idx = match host.log_filter_level {
                        None | Some(LogLevel::Debug) => 0,
                        Some(LogLevel::Info) => 1,
                        Some(LogLevel::Warning) => 2,
                        Some(LogLevel::Error) => 3,
                    };
                    if let Some(next) = swift_segmented(ui, "hdr_log_lvl", &labels, idx, 48.0, theme) {
                        host.log_filter_level = match next {
                            1 => Some(LogLevel::Info),
                            2 => Some(LogLevel::Warning),
                            3 => Some(LogLevel::Error),
                            _ => None,
                        };
                    }
                });
            });
        }
    }

    // Right action slot (right-to-left)
    let act_min_x = match host.active_view {
        ClashViewTab::Proxies | ClashViewTab::Rules | ClashViewTab::Logs => rect.min.x + 240.0,
        _ => rect.min.x + 16.0,
    };
    let act_r = Rect::from_min_max(
        Pos2::new(act_min_x, rect.min.y),
        Pos2::new(right_limit, rect.max.y),
    );
    ui.scope_builder(UiBuilder::new().max_rect(act_r), |ui| {
        ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
            ui.spacing_mut().item_spacing.x = 8.0;
            match host.active_view {
                ClashViewTab::Proxies => {
                    let testing = host.testing_group.is_some();
                    if testing {
                        let (sr, _) = ui.allocate_exact_size(Vec2::splat(28.0), Sense::hover());
                        ui.painter().rect(
                            sr,
                            CornerRadius::same(6),
                            theme.accent_soft,
                            Stroke::new(1.0, theme.accent),
                            StrokeKind::Inside,
                        );
                        paint_swift_spinner(ui, ui.painter(), sr.center(), 6.5, theme.accent);
                    } else if swift_icon_btn(
                        ui,
                        "hdr_test_grp",
                        SfIcon::Bolt,
                        true,
                        false,
                        host.is_core_running(),
                        theme,
                    ) && let Some(g) = host.primary_group()
                    {
                        let name = g.name.clone();
                        host.test_group_delay(name);
                    }
                    let sort_opts = [tr("Default"), tr("By Latency"), tr("By Name")];
                    let sort_idx = match host.proxy_sort_mode {
                        ProxySortMode::Default => 0,
                        ProxySortMode::Latency => 1,
                        ProxySortMode::Name => 2,
                    };
                    if let Some(picked) = swift_popup_picker(
                        ui,
                        "hdr_proxy_sort",
                        100.0,
                        &sort_opts,
                        sort_idx,
                        theme,
                    ) {
                        host.proxy_sort_mode = ProxySortMode::ALL
                            .get(picked)
                            .copied()
                            .unwrap_or(ProxySortMode::Latency);
                    }
                    swift_search_field(
                        ui,
                        "hdr_proxy_search",
                        &mut host.node_search_query,
                        tr("Search"),
                        160.0,
                        theme,
                    );
                }
                ClashViewTab::Profiles => {
                    if swift_button(
                        ui,
                        tr("Import"),
                        SwiftButtonStyle::Prominent,
                        Some(SfIcon::Plus),
                        76.0,
                        true,
                        theme,
                    ) {
                        host.add_sub_dialog = Some(AddSubscriptionDialogState::default());
                    }
                    let has_remote = host.profiles.iter().any(|p| p.url.is_some());
                    if swift_icon_btn(
                        ui,
                        "hdr_sub_refresh",
                        SfIcon::Refresh,
                        true,
                        false,
                        has_remote,
                        theme,
                    ) {
                        host.update_all_remote_profiles();
                    }
                    let grid_on = host.settings.profiles_grid_view;
                    let view_icon = if grid_on {
                        SfIcon::List
                    } else {
                        SfIcon::LayoutGrid
                    };
                    if swift_icon_btn(
                        ui,
                        "hdr_sub_view",
                        view_icon,
                        true,
                        false,
                        true,
                        theme,
                    ) {
                        host.settings.profiles_grid_view = !grid_on;
                        host.save_settings();
                    }
                }
                ClashViewTab::Connections => {
                    if swift_button(
                        ui,
                        tr("Clear"),
                        SwiftButtonStyle::Bordered,
                        None,
                        56.0,
                        !host.connections.connections.is_empty(),
                        theme,
                    ) {
                        host.close_all_connections();
                        host.selected_connection_id = None;
                    }
                    let icon = if host.connections_paused {
                        SfIcon::PlayFill
                    } else {
                        SfIcon::Pause
                    };
                    if swift_icon_btn(
                        ui,
                        "hdr_conn_pause",
                        icon,
                        true,
                        host.connections_paused,
                        true,
                        theme,
                    ) {
                        host.connections_paused = !host.connections_paused;
                    }
                    swift_search_field(
                        ui,
                        "hdr_conn_search",
                        &mut host.connection_search_query,
                        tr("Search"),
                        176.0,
                        theme,
                    );
                }
                ClashViewTab::Rules => {
                    if host.rules_tab == RulesSubTab::Priority {
                        if swift_button(
                            ui,
                            tr("Add"),
                            SwiftButtonStyle::Prominent,
                            Some(SfIcon::Plus),
                            72.0,
                            true,
                            theme,
                        ) {
                            let default_pol = host
                                .primary_group()
                                .map_or_else(|| "PROXY".to_owned(), |g| g.name.clone());
                            host.edit_rule_dialog = Some(EditRuleDialogState {
                                edit_idx: None,
                                type_idx: 0,
                                payload: String::new(),
                                policy: default_pol,
                                error: None,
                            });
                        }
                    } else {
                        swift_search_field(
                            ui,
                            "hdr_rule_search",
                            &mut host.rule_search_query,
                            tr("Search"),
                            184.0,
                            theme,
                        );
                    }
                }
                ClashViewTab::Logs => {
                    if swift_button(
                        ui,
                        tr("Clear"),
                        SwiftButtonStyle::Bordered,
                        None,
                        56.0,
                        !host.logs.is_empty(),
                        theme,
                    ) {
                        host.logs.clear();
                        host.selected_log_idx = None;
                    }
                    let icon = if host.log_paused {
                        SfIcon::PlayFill
                    } else {
                        SfIcon::Pause
                    };
                    if swift_icon_btn(
                        ui,
                        "hdr_log_pause",
                        icon,
                        true,
                        host.log_paused,
                        true,
                        theme,
                    ) {
                        host.log_paused = !host.log_paused;
                    }
                    swift_search_field(
                        ui,
                        "hdr_log_search",
                        &mut host.log_search_query,
                        tr("Search"),
                        176.0,
                        theme,
                    );
                }
                ClashViewTab::Diagnostics => {
                    if host.diagnosis_running {
                        let lbl = tr("Checking...");
                        let g = ui
                            .painter()
                            .layout_no_wrap(lbl.to_owned(), ui_font(12.5), theme.accent);
                        let content_w = 18.0 + g.size().x;
                        let bw = (content_w + 22.0).max(92.0);
                        let (sr, _) = ui.allocate_exact_size(Vec2::new(bw, 28.0), Sense::hover());
                        ui.painter().rect(
                            sr,
                            CornerRadius::same(6),
                            theme.accent_soft,
                            Stroke::new(1.0, theme.accent.gamma_multiply(0.35)),
                            StrokeKind::Inside,
                        );
                        let sx = sr.center().x - content_w * 0.5;
                        paint_swift_spinner(
                            ui,
                            ui.painter(),
                            Pos2::new(sx + 6.5, sr.center().y),
                            5.5,
                            theme.accent,
                        );
                        paint_centered_galley(
                            ui.painter(),
                            sx + 18.0,
                            sr.center().y,
                            g,
                            theme.accent,
                        );
                    } else if let Some(ref rep) = host.diagnosis_report.clone() {
                        let has_repair = !diagnostics::visible_repairs(rep).is_empty();
                        let style = if has_repair {
                            SwiftButtonStyle::Bordered
                        } else {
                            SwiftButtonStyle::Prominent
                        };
                        if swift_button(
                            ui,
                            tr("Re-run"),
                            style,
                            Some(SfIcon::Refresh),
                            90.0,
                            true,
                            theme,
                        ) {
                            host.run_network_diagnosis();
                        }
                        if swift_button(
                            ui,
                            tr("Copy Report"),
                            SwiftButtonStyle::Bordered,
                            Some(SfIcon::Copy),
                            86.0,
                            true,
                            theme,
                        ) {
                            ctx.copy_text(diagnostics::format_report_plain(rep));
                            host.push_toast(
                                ToastTone::Success,
                                Some("copy"),
                                tr("Copied").to_owned(),
                            );
                        }
                    } else if swift_button(
                        ui,
                        tr("Run Check"),
                        SwiftButtonStyle::Prominent,
                        Some(SfIcon::PlayFill),
                        92.0,
                        true,
                        theme,
                    ) {
                        host.run_network_diagnosis();
                    }
                }
                ClashViewTab::Overview | ClashViewTab::Settings => {}
            }
        });
    });
}

fn render_window_controls(
    ctx: &Context,
    ui: &mut Ui,
    hdr: Rect,
    theme: &XcodeTheme,
    out: &mut WorkbenchShellOut,
) {
    let bw = 38.0;
    let is_max = ctx.input(|i| i.viewport().maximized.unwrap_or(false));
    let x0 = hdr.max.x - bw * 3.0;
    let min_r = Rect::from_min_size(Pos2::new(x0, hdr.min.y), Vec2::new(bw, hdr.height()));
    let max_r = Rect::from_min_size(Pos2::new(x0 + bw, hdr.min.y), Vec2::new(bw, hdr.height()));
    let cls_r = Rect::from_min_size(
        Pos2::new(x0 + bw * 2.0, hdr.min.y),
        Vec2::new(bw, hdr.height()),
    );

    let p = ui.painter();
    let r_min = ui
        .interact(min_r, ui.scope_id().with("wc_min"), Sense::click())
        .on_hover_cursor(CursorIcon::PointingHand);
    if r_min.hovered() {
        p.rect_filled(min_r, CornerRadius::ZERO, theme.hover_bg);
    }
    let mc = min_r.center();
    p.line_segment(
        [Pos2::new(mc.x - 4.5, mc.y), Pos2::new(mc.x + 4.5, mc.y)],
        Stroke::new(1.1, theme.secondary_label),
    );
    if r_min.clicked() {
        ctx.send_viewport_cmd(ViewportCommand::Minimized(true));
    }

    let r_max = ui
        .interact(max_r, ui.scope_id().with("wc_max"), Sense::click())
        .on_hover_cursor(CursorIcon::PointingHand);
    if r_max.hovered() {
        p.rect_filled(max_r, CornerRadius::ZERO, theme.hover_bg);
    }
    let xc = max_r.center();
    p.rect_stroke(
        Rect::from_center_size(xc, Vec2::splat(if is_max { 7.5 } else { 8.5 })),
        CornerRadius::same(1),
        Stroke::new(1.1, theme.secondary_label),
        StrokeKind::Inside,
    );
    if r_max.clicked() {
        ctx.send_viewport_cmd(ViewportCommand::Maximized(!is_max));
    }

    let r_cls = ui
        .interact(cls_r, ui.scope_id().with("wc_cls"), Sense::click())
        .on_hover_cursor(CursorIcon::PointingHand);
    if r_cls.hovered() {
        p.rect_filled(cls_r, CornerRadius::ZERO, theme.red);
    }
    let cc = cls_r.center();
    let fg = if r_cls.hovered() {
        Color32::WHITE
    } else {
        theme.secondary_label
    };
    p.line_segment(
        [Pos2::new(cc.x - 4.0, cc.y - 4.0), Pos2::new(cc.x + 4.0, cc.y + 4.0)],
        Stroke::new(1.15, fg),
    );
    p.line_segment(
        [Pos2::new(cc.x + 4.0, cc.y - 4.0), Pos2::new(cc.x - 4.0, cc.y + 4.0)],
        Stroke::new(1.15, fg),
    );
    if r_cls.clicked() {
        out.request_close_window = true;
    }
}

fn render_active_context_menu(
    ctx: &Context,
    bounds: Rect,
    menu: &ActiveContextMenu,
    host: &mut ClashPanelHost,
    theme: &XcodeTheme,
) {
    let menu_id = Id::NULL.with("cc_active_ctx_menu");
    match menu {
        ActiveContextMenu::PortMenu { anchor } => {
            let entries = [
                MacMenuEntry::Item {
                    id: 0,
                    label: tr("Copy PowerShell"),
                    trailing: None,
                    danger: false,
                    enabled: true,
                },
                MacMenuEntry::Item {
                    id: 1,
                    label: tr("Copy Bash"),
                    trailing: None,
                    danger: false,
                    enabled: true,
                },
                MacMenuEntry::Item {
                    id: 2,
                    label: tr("Copy CMD"),
                    trailing: None,
                    danger: false,
                    enabled: true,
                },
                MacMenuEntry::Separator,
                MacMenuEntry::Item {
                    id: 3,
                    label: tr("Copy Address"),
                    trailing: None,
                    danger: false,
                    enabled: true,
                },
            ];
            match show_macos_context_menu(ctx, menu_id, *anchor, bounds, -156.0, &entries, theme) {
                MacMenuOutcome::Clicked(0) => {
                    host.copy_proxy_env(ctx, ProxyEnvShell::PowerShell);
                    host.active_menu = None;
                }
                MacMenuOutcome::Clicked(1) => {
                    host.copy_proxy_env(ctx, ProxyEnvShell::Bash);
                    host.active_menu = None;
                }
                MacMenuOutcome::Clicked(2) => {
                    host.copy_proxy_env(ctx, ProxyEnvShell::Cmd);
                    host.active_menu = None;
                }
                MacMenuOutcome::Clicked(3) => {
                    host.copy_proxy_env(ctx, ProxyEnvShell::Address);
                    host.active_menu = None;
                }
                MacMenuOutcome::Closed => host.active_menu = None,
                _ => {}
            }
        }
        ActiveContextMenu::ProxyNode { anchor, node, .. } => {
            let entries = [
                MacMenuEntry::Item {
                    id: 0,
                    label: tr("Test Latency"),
                    trailing: None,
                    danger: false,
                    enabled: host.is_core_running(),
                },
                MacMenuEntry::Item {
                    id: 1,
                    label: tr("Copy Name"),
                    trailing: None,
                    danger: false,
                    enabled: true,
                },
                MacMenuEntry::Item {
                    id: 2,
                    label: tr("View Connections"),
                    trailing: None,
                    danger: false,
                    enabled: true,
                },
            ];
            match show_macos_context_menu(ctx, menu_id, *anchor, bounds, 132.0, &entries, theme) {
                MacMenuOutcome::Clicked(0) => {
                    host.test_node_delay(node.clone());
                    host.active_menu = None;
                }
                MacMenuOutcome::Clicked(1) => {
                    ctx.copy_text(node.clone());
                    host.push_toast(ToastTone::Success, Some("copy"), tr("Copied"));
                    host.active_menu = None;
                }
                MacMenuOutcome::Clicked(2) => {
                    host.connection_search_query = node.clone();
                    host.active_view = ClashViewTab::Connections;
                    host.active_menu = None;
                }
                MacMenuOutcome::Closed => host.active_menu = None,
                _ => {}
            }
        }
        ActiveContextMenu::Profile { anchor, profile_id } => {
            let prof = host.profiles.iter().find(|p| &p.id == profile_id).cloned();
            let Some(prof) = prof else {
                host.active_menu = None;
                return;
            };
            let is_remote = prof.url.is_some();
            let entries: Vec<MacMenuEntry<'_>> = if is_remote {
                vec![
                    MacMenuEntry::Item { id: 0, label: tr("Update"), trailing: None, danger: false, enabled: true },
                    MacMenuEntry::Item { id: 1, label: tr("Edit..."), trailing: None, danger: false, enabled: true },
                    MacMenuEntry::Item { id: 2, label: tr("Copy Link"), trailing: None, danger: false, enabled: true },
                    MacMenuEntry::Item { id: 6, label: tr("Edit File..."), trailing: None, danger: false, enabled: true },
                    MacMenuEntry::Item { id: 3, label: tr("Export Config..."), trailing: None, danger: false, enabled: true },
                    MacMenuEntry::Item { id: 4, label: tr("Open Folder"), trailing: None, danger: false, enabled: true },
                    MacMenuEntry::Separator,
                    MacMenuEntry::Item { id: 5, label: tr("Delete"), trailing: None, danger: true, enabled: true },
                ]
            } else {
                vec![
                    MacMenuEntry::Item { id: 1, label: tr("Edit..."), trailing: None, danger: false, enabled: true },
                    MacMenuEntry::Item { id: 6, label: tr("Edit File..."), trailing: None, danger: false, enabled: true },
                    MacMenuEntry::Item { id: 7, label: tr("Reload"), trailing: None, danger: false, enabled: true },
                    MacMenuEntry::Item { id: 3, label: tr("Export Config..."), trailing: None, danger: false, enabled: true },
                    MacMenuEntry::Item { id: 4, label: tr("Open Folder"), trailing: None, danger: false, enabled: true },
                    MacMenuEntry::Separator,
                    MacMenuEntry::Item { id: 5, label: tr("Delete"), trailing: None, danger: true, enabled: true },
                ]
            };
            match show_macos_context_menu(ctx, menu_id, *anchor, bounds, 152.0, &entries, theme) {
                MacMenuOutcome::Clicked(0) => {
                    host.update_profile(prof.id);
                    host.active_menu = None;
                }
                MacMenuOutcome::Clicked(1) => {
                    let interval_idx = UPDATE_INTERVAL_HOURS
                        .iter()
                        .position(|&h| h == prof.update_interval_hours)
                        .unwrap_or(3);
                    host.edit_profile_dialog = Some(EditProfileDialogState {
                        profile_id: prof.id,
                        name: prof.name,
                        url: prof.url.clone().unwrap_or_default(),
                        is_remote,
                        interval_idx,
                        error: None,
                    });
                    host.active_menu = None;
                }
                MacMenuOutcome::Clicked(2) => {
                    if let Some(u) = prof.url {
                        ctx.copy_text(u);
                        host.push_toast(ToastTone::Success, Some("copy"), tr("Copied"));
                    }
                    host.active_menu = None;
                }
                MacMenuOutcome::Clicked(3) => {
                    trigger_async_file_pick(
                        ctx,
                        FilePickTarget::ExportProfileYaml {
                            profile_id: prof.id,
                            suggested: format!("{}.yaml", prof.name),
                        },
                    );
                    host.active_menu = None;
                }
                MacMenuOutcome::Clicked(4) => {
                    let store = ProfileStore::new(host.data_dir().to_path_buf());
                    open_folder_in_explorer(&store.profiles_dir());
                    host.active_menu = None;
                }
                MacMenuOutcome::Clicked(5) => {
                    host.delete_profile(&prof.id);
                    host.active_menu = None;
                }
                MacMenuOutcome::Clicked(6) => {
                    let store = ProfileStore::new(host.data_dir().to_path_buf());
                    let yaml_path = store.profile_yaml_path(&prof.file_name);
                    open_folder_in_explorer(&yaml_path);
                    host.active_menu = None;
                }
                MacMenuOutcome::Clicked(7) => {
                    host.reload_local_profile(&prof.id);
                    host.active_menu = None;
                }
                MacMenuOutcome::Closed => host.active_menu = None,
                _ => {}
            }
        }
        ActiveContextMenu::Connection {
            anchor,
            conn_id,
            host: target_host,
            process,
        } => {
            let root = extract_root_domain(target_host);
            let has_host = !root.is_empty();
            let has_proc = !process.is_empty();
            let entries = [
                MacMenuEntry::Item {
                    id: 0,
                    label: tr("Set as Proxy"),
                    trailing: has_host.then_some(root.as_str()),
                    danger: false,
                    enabled: has_host,
                },
                MacMenuEntry::Item {
                    id: 1,
                    label: tr("Set as Direct"),
                    trailing: None,
                    danger: false,
                    enabled: has_host,
                },
                MacMenuEntry::Item {
                    id: 2,
                    label: tr("Route by Process"),
                    trailing: has_proc.then_some(process.as_str()),
                    danger: false,
                    enabled: has_proc,
                },
                MacMenuEntry::Separator,
                MacMenuEntry::Item {
                    id: 3,
                    label: tr("Copy Domain"),
                    trailing: None,
                    danger: false,
                    enabled: !target_host.is_empty(),
                },
                MacMenuEntry::Item {
                    id: 4,
                    label: tr("Disconnect"),
                    trailing: None,
                    danger: true,
                    enabled: true,
                },
            ];
            let proxy_pol = host
                .primary_group()
                .map_or_else(|| "PROXY".to_owned(), |g| g.name.clone());
            match show_macos_context_menu(ctx, menu_id, *anchor, bounds, 224.0, &entries, theme) {
                MacMenuOutcome::Clicked(0) => {
                    let rt = if root.parse::<std::net::IpAddr>().is_ok() {
                        "IP-CIDR"
                    } else {
                        "DOMAIN-SUFFIX"
                    };
                    let pay = if rt == "IP-CIDR" {
                        format!("{root}/32")
                    } else {
                        root
                    };
                    host.add_custom_rule(rt.to_owned(), pay, proxy_pol);
                    host.active_menu = None;
                }
                MacMenuOutcome::Clicked(1) => {
                    let rt = if root.parse::<std::net::IpAddr>().is_ok() {
                        "IP-CIDR"
                    } else {
                        "DOMAIN-SUFFIX"
                    };
                    let pay = if rt == "IP-CIDR" {
                        format!("{root}/32")
                    } else {
                        root
                    };
                    host.add_custom_rule(rt.to_owned(), pay, "DIRECT".to_owned());
                    host.active_menu = None;
                }
                MacMenuOutcome::Clicked(2) => {
                    host.add_custom_rule("PROCESS-NAME".to_owned(), process.clone(), proxy_pol);
                    host.active_menu = None;
                }
                MacMenuOutcome::Clicked(3) => {
                    ctx.copy_text(target_host.clone());
                    host.push_toast(ToastTone::Success, Some("copy"), tr("Copied"));
                    host.active_menu = None;
                }
                MacMenuOutcome::Clicked(4) => {
                    host.close_connection(conn_id.clone());
                    if host.selected_connection_id.as_deref() == Some(conn_id.as_str()) {
                        host.selected_connection_id = None;
                    }
                    host.active_menu = None;
                }
                MacMenuOutcome::Closed => host.active_menu = None,
                _ => {}
            }
        }
        ActiveContextMenu::PriorityRule { anchor, idx } => {
            let entries = [
                MacMenuEntry::Item {
                    id: 0,
                    label: tr("Edit..."),
                    trailing: None,
                    danger: false,
                    enabled: true,
                },
                MacMenuEntry::Item {
                    id: 1,
                    label: tr("Move to Top"),
                    trailing: None,
                    danger: false,
                    enabled: *idx > 0,
                },
                MacMenuEntry::Separator,
                MacMenuEntry::Item {
                    id: 2,
                    label: tr("Delete"),
                    trailing: None,
                    danger: true,
                    enabled: true,
                },
            ];
            match show_macos_context_menu(ctx, menu_id, *anchor, bounds, 128.0, &entries, theme) {
                MacMenuOutcome::Clicked(0) => {
                    if let Some(r) = host.settings.custom_rules.get(*idx).cloned() {
                        let type_idx = RULE_TYPE_OPTIONS
                            .iter()
                            .position(|t| t.eq_ignore_ascii_case(&r.rule_type))
                            .unwrap_or(0);
                        host.edit_rule_dialog = Some(EditRuleDialogState {
                            edit_idx: Some(*idx),
                            type_idx,
                            payload: r.payload,
                            policy: r.policy,
                            error: None,
                        });
                    }
                    host.active_menu = None;
                }
                MacMenuOutcome::Clicked(1) => {
                    host.move_custom_rule_to_top(*idx);
                    host.active_menu = None;
                }
                MacMenuOutcome::Clicked(2) => {
                    host.delete_custom_rule(*idx);
                    host.active_menu = None;
                }
                MacMenuOutcome::Closed => host.active_menu = None,
                _ => {}
            }
        }
        ActiveContextMenu::LogRow { anchor, line_text } => {
            let entries = [
                MacMenuEntry::Item {
                    id: 0,
                    label: tr("Copy"),
                    trailing: None,
                    danger: false,
                    enabled: !line_text.is_empty(),
                },
                MacMenuEntry::Item {
                    id: 1,
                    label: tr("Open Log Folder"),
                    trailing: None,
                    danger: false,
                    enabled: true,
                },
                MacMenuEntry::Separator,
                MacMenuEntry::Item {
                    id: 2,
                    label: tr("Clear"),
                    trailing: None,
                    danger: true,
                    enabled: !host.logs.is_empty(),
                },
            ];
            match show_macos_context_menu(ctx, menu_id, *anchor, bounds, 144.0, &entries, theme) {
                MacMenuOutcome::Clicked(0) => {
                    ctx.copy_text(line_text.clone());
                    host.push_toast(ToastTone::Success, Some("copy"), tr("Copied"));
                    host.active_menu = None;
                }
                MacMenuOutcome::Clicked(1) => {
                    open_folder_in_explorer(host.data_dir());
                    host.active_menu = None;
                }
                MacMenuOutcome::Clicked(2) => {
                    host.logs.clear();
                    host.selected_log_idx = None;
                    host.active_menu = None;
                }
                MacMenuOutcome::Closed => host.active_menu = None,
                _ => {}
            }
        }
    }
}

fn render_modal_field_row(
    ui: &mut Ui,
    width: f32,
    label: &str,
    theme: &XcodeTheme,
    control: impl FnOnce(&mut Ui, f32),
) {
    let label_w = 82.0;
    let field_w = (width - label_w).max(140.0);
    let (r, _) = ui.allocate_exact_size(Vec2::new(width, 32.0), Sense::hover());
    let lg = ui
        .painter()
        .layout_no_wrap(label.to_owned(), ui_font(12.5), theme.secondary_label);
    paint_centered_galley(ui.painter(), r.min.x, r.center().y, lg, theme.secondary_label);
    let fr = Rect::from_min_size(Pos2::new(r.min.x + label_w, r.min.y), Vec2::new(field_w, 32.0));
    ui.scope_builder(UiBuilder::new().max_rect(fr), |ui| {
        ui.with_layout(Layout::left_to_right(Align::Center), |ui| {
            control(ui, field_w);
        });
    });
}

fn render_import_subscription_modal(
    ctx: &Context,
    bounds: Rect,
    host: &mut ClashPanelHost,
    theme: &XcodeTheme,
) {
    let Some(mut draft) = host.add_sub_dialog.clone() else {
        return;
    };
    let can_submit = !draft.url.trim().is_empty();
    let mut enter_submit = false;
    let mut btn_submit = false;
    let mut pick_local = false;
    let mut cancel = false;

    let dismissed = show_macos_modal_sheet(
        ctx,
        bounds,
        400.0,
        tr("Import Subscription"),
        theme,
        |ui, w| {
            render_modal_field_row(ui, w, tr("Link"), theme, |ui, fw| {
                let out = swift_text_field(ui, "imp_sub_url", &mut draft.url, "https://...", fw, false, theme);
                if out.submitted {
                    enter_submit = true;
                }
            });
            ui.add_space(10.0);
            render_modal_field_row(ui, w, tr("Name"), theme, |ui, fw| {
                swift_text_field(ui, "imp_sub_name", &mut draft.name, tr("Optional"), fw, false, theme);
            });
            if let Some(ref err) = draft.error {
                ui.add_space(8.0);
                ui.label(egui::RichText::new(err).font(ui_font(11.5)).color(theme.danger_text));
            }
        },
        |ui| {
            if swift_button(ui, tr("Import"), SwiftButtonStyle::Prominent, None, 68.0, can_submit, theme) {
                btn_submit = true;
            }
            if swift_button(ui, tr("Cancel"), SwiftButtonStyle::Bordered, None, 64.0, true, theme) {
                cancel = true;
            }
            ui.with_layout(Layout::left_to_right(Align::Center), |ui| {
                if swift_button(ui, tr("Choose Local File..."), SwiftButtonStyle::Subtle, None, 108.0, true, theme) {
                    pick_local = true;
                }
            });
        },
    );
    let submit = enter_submit || btn_submit;

    if pick_local {
        host.add_sub_dialog = None;
        trigger_async_file_pick(ctx, FilePickTarget::LocalYaml);
    } else if submit {
        let url = draft.url.trim().to_owned();
        if url.is_empty() {
            draft.error = Some(tr("URL cannot be empty").to_owned());
            host.add_sub_dialog = Some(draft);
        } else {
            let name = (!draft.name.trim().is_empty()).then(|| draft.name.trim().to_owned());
            host.add_sub_dialog = None;
            host.import_remote_profile(name, url);
        }
    } else if cancel || dismissed {
        host.add_sub_dialog = None;
    } else {
        host.add_sub_dialog = Some(draft);
    }
}

fn render_edit_profile_modal(
    ctx: &Context,
    bounds: Rect,
    host: &mut ClashPanelHost,
    theme: &XcodeTheme,
) {
    let Some(mut draft) = host.edit_profile_dialog.clone() else {
        return;
    };
    let can_save = !draft.name.trim().is_empty();
    let is_remote = draft.is_remote;
    let mut enter_submit = false;
    let mut btn_submit = false;
    let mut open_yaml = false;
    let mut cancel = false;

    let dismissed = show_macos_modal_sheet(
        ctx,
        bounds,
        380.0,
        tr("Edit Subscription"),
        theme,
        |ui, w| {
            render_modal_field_row(ui, w, tr("Name"), theme, |ui, fw| {
                let out = swift_text_field(ui, "ed_prof_name", &mut draft.name, "", fw, false, theme);
                if out.submitted {
                    enter_submit = true;
                }
            });
            if draft.is_remote {
                ui.add_space(10.0);
                render_modal_field_row(ui, w, tr("Link"), theme, |ui, fw| {
                    let out = swift_text_field(ui, "ed_prof_url", &mut draft.url, "https://...", fw, false, theme);
                    if out.submitted {
                        enter_submit = true;
                    }
                });
                ui.add_space(10.0);
                render_modal_field_row(ui, w, tr("Update Interval"), theme, |ui, fw| {
                    let labels: Vec<&str> = UPDATE_INTERVAL_KEYS.iter().map(|k| tr(k)).collect();
                    if let Some(p) = swift_popup_picker(ui, "ed_prof_int", fw, &labels, draft.interval_idx, theme) {
                        draft.interval_idx = p;
                    }
                });
            }
            if let Some(ref err) = draft.error {
                ui.add_space(8.0);
                ui.label(egui::RichText::new(err).font(ui_font(11.5)).color(theme.danger_text));
            }
        },
        |ui| {
            if swift_button(ui, tr("Save"), SwiftButtonStyle::Prominent, None, 64.0, can_save, theme) {
                btn_submit = true;
            }
            if swift_button(ui, tr("Cancel"), SwiftButtonStyle::Bordered, None, 64.0, true, theme) {
                cancel = true;
            }
            if !is_remote {
                ui.with_layout(Layout::left_to_right(Align::Center), |ui| {
                    if swift_button(ui, tr("Edit YAML File"), SwiftButtonStyle::Subtle, None, 96.0, true, theme) {
                        open_yaml = true;
                    }
                });
            }
        },
    );
    let submit = enter_submit || btn_submit;

    if open_yaml {
        if let Some(prof) = host.profiles.iter().find(|p| p.id == draft.profile_id) {
            let store = ProfileStore::new(host.data_dir().to_path_buf());
            open_folder_in_explorer(&store.profile_yaml_path(&prof.file_name));
        }
        host.edit_profile_dialog = None;
    } else if submit {
        let hours = UPDATE_INTERVAL_HOURS
            .get(draft.interval_idx)
            .copied()
            .unwrap_or(24);
        let url_opt = draft.is_remote.then(|| draft.url.clone());
        match host.update_profile_meta(&draft.profile_id, draft.name.clone(), url_opt, hours) {
            Ok(()) => host.edit_profile_dialog = None,
            Err(err) => {
                draft.error = Some(err);
                host.edit_profile_dialog = Some(draft);
            }
        }
    } else if cancel || dismissed {
        host.edit_profile_dialog = None;
    } else {
        host.edit_profile_dialog = Some(draft);
    }
}

fn render_edit_rule_modal(
    ctx: &Context,
    bounds: Rect,
    host: &mut ClashPanelHost,
    theme: &XcodeTheme,
) {
    let Some(mut draft) = host.edit_rule_dialog.clone() else {
        return;
    };
    let can_save = !draft.payload.trim().is_empty();
    let mut enter_submit = false;
    let mut btn_submit = false;
    let mut cancel = false;
    let title = if draft.edit_idx.is_some() {
        tr("Edit Rule")
    } else {
        tr("Add Rule")
    };

    let mut policies: Vec<String> = host
        .proxies
        .groups
        .iter()
        .filter(|g| !g.hidden)
        .map(|g| g.name.clone())
        .collect();
    for builtin in ["DIRECT", "REJECT"] {
        if !policies.iter().any(|p| p == builtin) {
            policies.push(builtin.to_owned());
        }
    }
    if policies.is_empty() {
        policies.push("PROXY".to_owned());
    }
    let pol_refs: Vec<&str> = policies.iter().map(String::as_str).collect();
    let pol_idx = policies
        .iter()
        .position(|p| p == &draft.policy)
        .unwrap_or(0);

    let dismissed = show_macos_modal_sheet(
        ctx,
        bounds,
        380.0,
        title,
        theme,
        |ui, w| {
            render_modal_field_row(ui, w, tr("Type"), theme, |ui, fw| {
                if let Some(p) = swift_popup_picker(ui, "ed_rule_type", fw, RULE_TYPE_OPTIONS, draft.type_idx, theme) {
                    draft.type_idx = p;
                }
            });
            ui.add_space(10.0);
            render_modal_field_row(ui, w, tr("Match"), theme, |ui, fw| {
                let out = swift_text_field(ui, "ed_rule_pay", &mut draft.payload, "example.com", fw, false, theme);
                if out.submitted {
                    enter_submit = true;
                }
            });
            ui.add_space(10.0);
            render_modal_field_row(ui, w, tr("Policy"), theme, |ui, fw| {
                if let Some(p) = swift_popup_picker(ui, "ed_rule_pol", fw, &pol_refs, pol_idx, theme)
                    && let Some(chosen) = policies.get(p)
                {
                    draft.policy = chosen.clone();
                }
            });
            if let Some(ref err) = draft.error {
                ui.add_space(8.0);
                ui.label(egui::RichText::new(err).font(ui_font(11.5)).color(theme.danger_text));
            }
        },
        |ui| {
            if swift_button(ui, tr("Save"), SwiftButtonStyle::Prominent, None, 64.0, can_save, theme) {
                btn_submit = true;
            }
            if swift_button(ui, tr("Cancel"), SwiftButtonStyle::Bordered, None, 64.0, true, theme) {
                cancel = true;
            }
        },
    );
    let submit = enter_submit || btn_submit;

    if submit {
        let rt = RULE_TYPE_OPTIONS
            .get(draft.type_idx)
            .copied()
            .unwrap_or("DOMAIN-SUFFIX")
            .to_owned();
        let pol = if draft.policy.trim().is_empty() {
            policies[0].clone()
        } else {
            draft.policy.clone()
        };
        if let Some(idx) = draft.edit_idx {
            host.update_custom_rule(idx, rt, draft.payload, pol);
        } else {
            host.add_custom_rule(rt, draft.payload, pol);
        }
        host.edit_rule_dialog = None;
    } else if cancel || dismissed {
        host.edit_rule_dialog = None;
    } else {
        host.edit_rule_dialog = Some(draft);
    }
}

const TOAST_FADE_IN_SECS: f32 = 0.14;
const TOAST_FADE_OUT_SECS: f32 = 0.22;
const TOAST_MAX_VISIBLE: usize = 2;
const TOAST_MAX_WIDTH: f32 = 360.0;

fn merge_toasts(toasts: &mut Vec<ToastNotice>, incoming: Vec<ToastNotice>) {
    for item in incoming {
        if let Some(k) = item.key {
            toasts.retain(|t| t.key != Some(k));
        } else {
            toasts.retain(|t| t.key.is_some() || t.message != item.message);
        }
        toasts.push(item);
    }
    toasts.retain(|t| t.created_at.elapsed().as_secs_f32() < t.duration_secs);
}

fn render_toasts(
    ctx: &Context,
    canvas_rect: Rect,
    bottom_inset: f32,
    toasts: &mut Vec<ToastNotice>,
    theme: &XcodeTheme,
) {
    let visible_indices: Vec<usize> = (0..toasts.len()).rev().take(TOAST_MAX_VISIBLE).collect();
    let mut y = canvas_rect.max.y - bottom_inset;
    let mut dismiss_idx: Option<usize> = None;
    let mut animating = false;

    for (slot, &orig_idx) in visible_indices.iter().enumerate() {
        let toast = &toasts[orig_idx];
        let elapsed = toast.created_at.elapsed().as_secs_f32();
        let remaining = (toast.duration_secs - elapsed).max(0.0);
        let fade_in = (elapsed / TOAST_FADE_IN_SECS).clamp(0.0, 1.0);
        let fade_out = (remaining / TOAST_FADE_OUT_SECS).clamp(0.0, 1.0);
        let alpha = fade_in.min(fade_out);
        if elapsed < TOAST_FADE_IN_SECS + 0.02 || remaining < TOAST_FADE_OUT_SECS + 0.02 {
            animating = true;
        }
        let slide_y = 4.0 * (1.0 - fade_in);
        let anchor = Pos2::new(canvas_rect.center().x, y + slide_y);
        let (height, clicked) = render_single_toast(ctx, slot, anchor, toast, alpha, theme);
        if clicked {
            dismiss_idx = Some(orig_idx);
        }
        y -= height + 8.0;
    }

    if let Some(idx) = dismiss_idx
        && idx < toasts.len()
    {
        toasts.remove(idx);
        ctx.request_repaint();
    } else if !toasts.is_empty() {
        let delay_ms = if animating { 16 } else { 100 };
        ctx.request_repaint_after(std::time::Duration::from_millis(delay_ms));
    }
}

fn render_single_toast(
    ctx: &Context,
    slot: usize,
    anchor: Pos2,
    toast: &ToastNotice,
    alpha: f32,
    theme: &XcodeTheme,
) -> (f32, bool) {
    let is_error = toast.tone == ToastTone::Error;
    let id = Id::NULL.with(("cc_toast_v2", slot));
    let mut shadow = macos_popover_shadow(theme.is_dark);
    shadow.color = shadow.color.gamma_multiply(alpha);
    let mut clicked = false;

    let resp = egui::Area::new(id)
        .order(Order::Tooltip)
        .fade_in(false)
        .pivot(Align2::CENTER_BOTTOM)
        .fixed_pos(anchor)
        .show(ctx, |ui| {
            let frame_out = Frame::NONE
                .fill(theme.popover_bg.gamma_multiply(alpha))
                .stroke(Stroke::new(1.0, theme.popover_border.gamma_multiply(alpha)))
                .corner_radius(CornerRadius::same(10))
                .shadow(shadow)
                .inner_margin(Margin::symmetric(12, 8))
                .show(ui, |ui| {
                    let close_slot = if is_error { 20.0 } else { 0.0 };
                    let text_max_w = (TOAST_MAX_WIDTH - 24.0 - 14.0 - 8.0 - close_slot).max(80.0);
                    let text_col = theme.label.gamma_multiply(alpha);
                    let galley = ui.painter().layout(
                        toast.message.clone(),
                        ui_font(12.0),
                        text_col,
                        text_max_w,
                    );
                    let g_size = galley.size();
                    let row_h = g_size.y.max(16.0);
                    let total_w = 14.0 + 8.0 + g_size.x + close_slot;
                    let (r, inner_resp) = ui.allocate_exact_size(
                        Vec2::new(total_w, row_h),
                        Sense::click(),
                    );
                    let inner_resp = inner_resp.on_hover_cursor(CursorIcon::PointingHand);
                    paint_toast_leading_icon(ui, Pos2::new(r.min.x + 7.0, r.center().y), toast.tone, alpha, theme);
                    let text_x = r.min.x + 22.0;
                    if galley.rows.len() <= 1 {
                        paint_centered_galley(ui.painter(), text_x, r.center().y, galley, text_col);
                    } else {
                        ui.painter().galley(
                            Pos2::new(text_x, r.center().y - g_size.y * 0.5),
                            galley,
                            text_col,
                        );
                    }
                    if is_error {
                        let x_col = if inner_resp.hovered() {
                            theme.label
                        } else {
                            theme.tertiary_label
                        }
                        .gamma_multiply(alpha);
                        let xr = Rect::from_center_size(
                            Pos2::new(r.max.x - 6.0, r.center().y),
                            Vec2::splat(11.0),
                        );
                        paint_sf_icon(ui.painter(), xr, SfIcon::Xmark, x_col);
                    }
                    inner_resp.clicked()
                });
            let hit = ui
                .interact(frame_out.response.rect, id.with("hit"), Sense::click())
                .on_hover_cursor(CursorIcon::PointingHand);
            if frame_out.inner || hit.clicked() {
                clicked = true;
            }
        });

    (resp.response.rect.height(), clicked)
}

fn paint_toast_leading_icon(
    ui: &Ui,
    center: Pos2,
    tone: ToastTone,
    alpha: f32,
    theme: &XcodeTheme,
) {
    let icon_rect = Rect::from_center_size(center, Vec2::splat(12.0));
    match tone {
        ToastTone::Success => {
            paint_sf_icon(ui.painter(), icon_rect, SfIcon::Checkmark, theme.green.gamma_multiply(alpha));
        }
        ToastTone::Error => {
            paint_sf_icon(ui.painter(), icon_rect, SfIcon::Xmark, theme.red.gamma_multiply(alpha));
        }
        ToastTone::Info => {
            ui.painter()
                .circle_filled(center, 3.0, theme.accent.gamma_multiply(alpha));
        }
    }
}
