//! Apple SwiftUI / Xcode 15–16 (`NavigationSplitView` + Unified Toolbar + LCD Activity Pill) views.

pub mod overview;
pub mod profiles;
pub mod proxies;
pub mod settings;
pub mod tables;

use std::path::PathBuf;
use std::sync::Arc;

use clashcraft_core::{CoreState, ProxyMode};
use egui::{
    Align, Color32, Context, CornerRadius, CursorIcon, Frame, Id, Key, Layout, Margin, Order,
    Pos2, Rect, ScrollArea, Sense, Stroke, StrokeKind, Ui, UiBuilder, Vec2, ViewportCommand,
};
use parking_lot::Mutex;

use crate::fonts::{mono_font, paint_centered_galley, paint_galley_in_rect, ui_font};
use crate::i18n::{format_bytes, tr};
use crate::icons::{SfIcon, paint_app_logo, paint_macos_nav_badge, paint_sf_icon};
use crate::session::{
    AddSubscriptionDialogState, ClashPanelHost, ClashViewTab, InspectorSubTab, ToastNotice,
    ToastTone,
};
use crate::swift_kit::{
    SwiftButtonStyle, paint_swift_spinner, swift_button, swift_search_field, swift_segmented,
    swift_text_field, swift_toggle, xcode_toolbar_icon_btn,
};
use crate::xcode_theme::{XcodeTheme, alpha_tint};

const SIDEBAR_WIDTH: f32 = 216.0;
const TOOLBAR_HEIGHT: f32 = 46.0;
const PICKER_STATE_KEY: &str = "clashcraft_async_file_picker";

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum FilePickTarget {
    CoreExe,
    LocalYaml,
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
        let picked = match target {
            FilePickTarget::CoreExe => rfd::FileDialog::new()
                .add_filter("Mihomo Executable", &["exe"])
                .pick_file(),
            FilePickTarget::LocalYaml => rfd::FileDialog::new()
                .add_filter("Clash YAML Profile", &["yaml", "yml"])
                .pick_file(),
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
            FilePickTarget::CoreExe => host.import_core_binary(path),
            FilePickTarget::LocalYaml => host.import_local_profile(path),
            FilePickTarget::ExportBackup => host.export_backup_zip(path),
            FilePickTarget::ImportBackup => host.import_backup_zip(path),
        }
    }
}

/// Shell chrome actions returned from the unified Xcode window view to the outer `eframe` host.
#[derive(Clone, Copy, Debug, Default)]
pub struct WorkbenchShellOut {
    pub request_close_window: bool,
    pub theme_changed: bool,
}

/// Renders the complete Xcode 15–16 `NavigationSplitView` + Unified Toolbar + Detail Canvas.
pub fn show_clashcraft_workbench(
    ctx: &Context,
    ui: &mut Ui,
    host: &mut ClashPanelHost,
    toasts: &mut Vec<ToastNotice>,
    frameless: bool,
    theme: &XcodeTheme,
) -> WorkbenchShellOut {
    poll_async_file_pick(ctx, host);
    toasts.extend(host.take_notifications());
    toasts.retain(|t| t.created_at.elapsed().as_secs_f32() < 3.6);
    if !toasts.is_empty() {
        ctx.request_repaint_after(std::time::Duration::from_millis(120));
    }

    let mut out = WorkbenchShellOut::default();
    let full = ui.max_rect();
    ui.painter().rect_filled(full, CornerRadius::ZERO, theme.window_bg);

    let show_sidebar = !host.settings.sidebar_collapsed && full.width() >= 680.0;
    let sidebar_w = if show_sidebar { SIDEBAR_WIDTH } else { 0.0 };

    if show_sidebar {
        let sb_rect = Rect::from_min_size(full.min, Vec2::new(sidebar_w, full.height()));
        render_navigator_sidebar(ui, sb_rect, host, frameless, theme);
        ui.painter().line_segment(
            [
                Pos2::new(sb_rect.max.x - 0.5, sb_rect.min.y),
                Pos2::new(sb_rect.max.x - 0.5, sb_rect.max.y),
            ],
            Stroke::new(1.0, theme.hairline),
        );
    }

    let detail_rect = Rect::from_min_max(Pos2::new(full.min.x + sidebar_w, full.min.y), full.max);
    let tb_rect = Rect::from_min_size(detail_rect.min, Vec2::new(detail_rect.width(), TOOLBAR_HEIGHT));
    let lcd_anchor = render_xcode_unified_toolbar(ctx, ui, tb_rect, host, frameless, theme, &mut out);

    let canvas_rect = Rect::from_min_max(
        Pos2::new(detail_rect.min.x, tb_rect.max.y),
        detail_rect.max,
    );
    ui.scope_builder(UiBuilder::new().max_rect(canvas_rect), |ui| {
        match host.active_view {
            ClashViewTab::Overview => overview::show_overview_view(ui, host, theme),
            ClashViewTab::Proxies => proxies::show_proxies_view(ui, host, theme),
            ClashViewTab::Profiles => profiles::show_profiles_view(ui, host, theme),
            ClashViewTab::Inspector => tables::show_inspector_view(ui, host, theme),
            ClashViewTab::Settings => {
                if settings::show_settings_view(ui, host, theme) {
                    out.theme_changed = true;
                }
            }
        }
    });

    if host.show_lcd_popover
        && let Some(anchor) = lcd_anchor
    {
        render_lcd_quick_popover(ctx, anchor, full, host, theme);
    }

    if host.add_sub_dialog.is_some() {
        render_add_subscription_sheet(ctx, host, theme);
    }

    if !toasts.is_empty() {
        render_macos_toast_banners(ctx, full, toasts, theme);
    }

    if frameless {
        paint_frameless_window_border(ui, full, theme);
    }

    out
}

fn render_navigator_sidebar(
    ui: &mut Ui,
    rect: Rect,
    host: &mut ClashPanelHost,
    frameless: bool,
    theme: &XcodeTheme,
) {
    ui.painter()
        .rect_filled(rect, CornerRadius::ZERO, theme.sidebar_bg);

    // Top brand header (aligned cleanly with 46px unified toolbar; supports window drag in frameless mode)
    let hdr_rect = Rect::from_min_size(rect.min, Vec2::new(rect.width(), TOOLBAR_HEIGHT));
    if frameless {
        let drag_resp = ui.interact(
            hdr_rect,
            ui.scope_id().with("cc_sidebar_hdr_drag"),
            Sense::click_and_drag(),
        );
        if drag_resp.drag_started() {
            ui.ctx().send_viewport_cmd(ViewportCommand::StartDrag);
        }
        if drag_resp.double_clicked() {
            let max = ui.ctx().input(|i| i.viewport().maximized.unwrap_or(false));
            ui.ctx()
                .send_viewport_cmd(ViewportCommand::Maximized(!max));
        }
    }

    let logo_r = Rect::from_center_size(
        Pos2::new(hdr_rect.min.x + 26.0, hdr_rect.center().y),
        Vec2::splat(24.0),
    );
    paint_app_logo(ui.painter(), logo_r);

    let title_g = ui.painter().layout_no_wrap(
        "ClashCraft".to_owned(),
        ui_font(14.0),
        theme.label,
    );
    paint_centered_galley(
        ui.painter(),
        logo_r.max.x + 9.0,
        hdr_rect.center().y,
        title_g,
        theme.label,
    );

    // Version pill on right of sidebar header
    let ver_g = ui.painter().layout_no_wrap(
        format!("v{}", env!("CARGO_PKG_VERSION")),
        mono_font(10.0),
        theme.secondary_label,
    );
    let pill_w = ver_g.size().x + 10.0;
    let pill_r = Rect::from_center_size(
        Pos2::new(hdr_rect.max.x - 14.0 - pill_w * 0.5, hdr_rect.center().y),
        Vec2::new(pill_w, 18.0),
    );
    ui.painter()
        .rect_filled(pill_r, CornerRadius::same(5), theme.segmented_track);
    paint_galley_in_rect(ui.painter(), pill_r, ver_g, theme.secondary_label);

    // Main Navigator items
    let footer_h = 84.0;
    let nav_rect = Rect::from_min_max(
        Pos2::new(rect.min.x + 10.0, hdr_rect.max.y + 8.0),
        Pos2::new(rect.max.x - 10.0, (rect.max.y - footer_h).max(hdr_rect.max.y + 40.0)),
    );

    let group_cnt = host.proxies.groups.iter().filter(|g| !g.hidden).count();
    let prof_cnt = host.profiles.len();
    let conn_cnt = host.connections.connections.len();

    ui.scope_builder(UiBuilder::new().max_rect(nav_rect), |ui| {
        ui.spacing_mut().item_spacing.y = 4.0;

        nav_sidebar_item(
            ui,
            host,
            ClashViewTab::Overview,
            SfIcon::Gauge,
            theme.accent,
            None,
            theme,
        );
        nav_sidebar_item(
            ui,
            host,
            ClashViewTab::Proxies,
            SfIcon::Network,
            theme.indigo,
            (group_cnt > 0).then(|| group_cnt.to_string()),
            theme,
        );
        nav_sidebar_item(
            ui,
            host,
            ClashViewTab::Profiles,
            SfIcon::DocBadge,
            theme.orange,
            (prof_cnt > 0).then(|| prof_cnt.to_string()),
            theme,
        );
        nav_sidebar_item(
            ui,
            host,
            ClashViewTab::Inspector,
            SfIcon::Connections,
            theme.teal,
            (conn_cnt > 0).then(|| conn_cnt.to_string()),
            theme,
        );
    });

    // Bottom Settings & clickable proxy endpoint bar
    let foot_top = (rect.max.y - footer_h).max(hdr_rect.max.y + 40.0);
    ui.painter().line_segment(
        [
            Pos2::new(rect.min.x + 12.0, foot_top),
            Pos2::new(rect.max.x - 12.0, foot_top),
        ],
        Stroke::new(1.0, theme.hairline),
    );

    let set_area = Rect::from_min_size(
        Pos2::new(rect.min.x + 10.0, foot_top + 8.0),
        Vec2::new(rect.width() - 20.0, 32.0),
    );
    ui.scope_builder(UiBuilder::new().max_rect(set_area), |ui| {
        nav_sidebar_item(
            ui,
            host,
            ClashViewTab::Settings,
            SfIcon::Gear,
            Color32::from_rgb(0x7A, 0x7D, 0x87),
            None,
            theme,
        );
    });

    // Bottom clickable live status strip (`● 127.0.0.1:7897` + `SYS` / `TUN` pills) — click to copy proxy env
    let strip_outer = Rect::from_min_max(
        Pos2::new(rect.min.x + 10.0, foot_top + 44.0),
        Pos2::new(rect.max.x - 10.0, rect.max.y - 8.0),
    );
    let strip_resp = ui
        .interact(
            strip_outer,
            ui.scope_id().with("cc_sidebar_copy_proxy"),
            Sense::click(),
        )
        .on_hover_cursor(CursorIcon::PointingHand)
        .on_hover_text(tr("Click to copy terminal proxy command"));
    if strip_resp.hovered() {
        ui.painter()
            .rect_filled(strip_outer, CornerRadius::same(6), theme.hover_bg);
    }

    let strip_r = strip_outer.shrink2(Vec2::new(6.0, 0.0));
    let sys_on =
        host.is_system_proxy_active() || (host.is_isolated() && host.settings.system_proxy_enabled);
    let tun_on = host.live_tun_verified.unwrap_or(host.settings.tun_enabled)
        && (host.is_core_running() || host.is_isolated());
    let dot_col = match &host.core_state {
        CoreState::Error(_) => theme.red,
        CoreState::Starting => theme.orange,
        CoreState::Running { .. } | CoreState::Stopped => match (sys_on, tun_on) {
            (true, true) => theme.purple,
            (false, true) => theme.green,
            (true, false) => theme.accent,
            (false, false) => theme.tertiary_label,
        },
    };
    let p = ui.painter();
    p.circle_filled(Pos2::new(strip_r.min.x + 4.0, strip_r.center().y), 4.0, dot_col);
    let port_txt = format!("127.0.0.1:{}", host.settings.mixed_port);
    let pg = p.layout_no_wrap(port_txt, mono_font(11.0), theme.secondary_label);
    paint_centered_galley(
        p,
        strip_r.min.x + 14.0,
        strip_r.center().y,
        pg,
        theme.secondary_label,
    );

    let mut tag_right = strip_r.max.x;
    if tun_on {
        tag_right = paint_mini_sidebar_tag(p, tag_right, strip_r.center().y, "TUN", theme.green);
    }
    if sys_on {
        let _ = paint_mini_sidebar_tag(p, tag_right, strip_r.center().y, "SYS", theme.accent);
    }

    if strip_resp.clicked() {
        host.copy_terminal_proxy_command(ui.ctx());
    }
}

fn paint_mini_sidebar_tag(
    painter: &egui::Painter,
    right_x: f32,
    cy: f32,
    text: &str,
    tint: Color32,
) -> f32 {
    let g = painter.layout_no_wrap(text.to_owned(), mono_font(9.5), tint);
    let w = g.size().x + 10.0;
    let r = Rect::from_min_size(Pos2::new(right_x - w, cy - 8.5), Vec2::new(w, 17.0));
    painter.rect_filled(r, CornerRadius::same(4), alpha_tint(tint, 32));
    paint_galley_in_rect(painter, r, g, tint);
    r.min.x - 5.0
}

fn nav_sidebar_item(
    ui: &mut Ui,
    host: &mut ClashPanelHost,
    tab: ClashViewTab,
    icon: SfIcon,
    badge_color: Color32,
    count_badge: Option<String>,
    theme: &XcodeTheme,
) {
    let w = ui.available_width();
    let (rect, _) = ui.allocate_exact_size(Vec2::new(w, 30.0), Sense::hover());
    let resp = ui
        .interact(rect, ui.scope_id().with(("cc_nav_tab", tab)), Sense::click())
        .on_hover_cursor(CursorIcon::PointingHand);
    let is_active = host.active_view == tab;
    let p = ui.painter();

    if is_active {
        p.rect_filled(rect, CornerRadius::same(6), theme.accent);
    } else if resp.hovered() {
        p.rect_filled(rect, CornerRadius::same(6), theme.hover_bg);
    }

    let badge_r = Rect::from_center_size(
        Pos2::new(rect.min.x + 17.0, rect.center().y),
        Vec2::splat(20.0),
    );
    if is_active {
        paint_macos_nav_badge(
            p,
            badge_r,
            Color32::from_white_alpha(46),
            Color32::WHITE,
            icon,
        );
    } else {
        paint_macos_nav_badge(p, badge_r, badge_color, Color32::WHITE, icon);
    }

    let fg = if is_active {
        Color32::WHITE
    } else {
        theme.label
    };

    let mut right_limit = rect.max.x - 8.0;
    if let Some(cnt) = count_badge {
        let cg = p.layout_no_wrap(
            cnt,
            mono_font(10.5),
            if is_active {
                Color32::WHITE
            } else {
                theme.secondary_label
            },
        );
        let pw = (cg.size().x + 10.0).max(20.0);
        let pr = Rect::from_center_size(
            Pos2::new(rect.max.x - 8.0 - pw * 0.5, rect.center().y),
            Vec2::new(pw, 18.0),
        );
        p.rect_filled(
            pr,
            CornerRadius::same(9),
            if is_active {
                Color32::from_white_alpha(46)
            } else {
                theme.segmented_track
            },
        );
        paint_galley_in_rect(
            p,
            pr,
            cg,
            if is_active {
                Color32::WHITE
            } else {
                theme.secondary_label
            },
        );
        right_limit = pr.min.x - 6.0;
    }

    let clip = Rect::from_min_max(
        Pos2::new(badge_r.max.x + 9.0, rect.min.y),
        Pos2::new(right_limit.max(badge_r.max.x + 24.0), rect.max.y),
    );
    let tp = ui.painter_at(clip);
    let lg = tp.layout_no_wrap(tr(tab.label_key()).to_owned(), ui_font(13.0), fg);
    paint_centered_galley(&tp, badge_r.max.x + 9.0, rect.center().y, lg, fg);

    if resp.clicked() && !is_active {
        host.active_view = tab;
        match tab {
            ClashViewTab::Proxies if host.is_core_running() && host.proxies.groups.is_empty() => {
                host.refresh_proxies();
            }
            ClashViewTab::Inspector
                if host.inspector_tab == InspectorSubTab::Rules
                    && host.is_core_running()
                    && host.rules.is_empty() =>
            {
                host.refresh_rules();
            }
            _ => {}
        }
    }
}

fn render_xcode_unified_toolbar(
    ctx: &Context,
    ui: &mut Ui,
    rect: Rect,
    host: &mut ClashPanelHost,
    frameless: bool,
    theme: &XcodeTheme,
    out: &mut WorkbenchShellOut,
) -> Option<Rect> {
    ui.painter()
        .rect_filled(rect, CornerRadius::ZERO, theme.toolbar_bg);
    ui.painter().line_segment(
        [
            Pos2::new(rect.min.x, rect.max.y - 0.5),
            Pos2::new(rect.max.x, rect.max.y - 0.5),
        ],
        Stroke::new(1.0, theme.hairline),
    );

    // 1. Left Xcode controls cluster: [Sidebar] [Rule|Global|Direct] [↻]
    let left_area = Rect::from_min_max(
        Pos2::new(rect.min.x + 10.0, rect.min.y),
        Pos2::new((rect.max.x - 160.0).max(rect.min.x + 220.0), rect.max.y),
    );
    let mut left_used_max_x = rect.min.x + 10.0;
    ui.scope_builder(UiBuilder::new().max_rect(left_area), |ui| {
        let inner = ui.with_layout(Layout::left_to_right(Align::Center), |ui| {
            ui.spacing_mut().item_spacing.x = 8.0;
            if xcode_toolbar_icon_btn(
                ui,
                "tb_sidebar_toggle",
                SfIcon::SidebarLeft,
                tr("Toggle Sidebar"),
                !host.settings.sidebar_collapsed,
                true,
                theme,
            ) {
                host.settings.sidebar_collapsed = !host.settings.sidebar_collapsed;
                host.save_settings();
            }

            let modes = [tr("Rule"), tr("Global"), tr("Direct")];
            let active_mode_idx = match host.settings.mode {
                ProxyMode::Rule => 0,
                ProxyMode::Global => 1,
                ProxyMode::Direct => 2,
            };
            if let Some(next_idx) =
                swift_segmented(ui, "tb_proxy_mode", &modes, active_mode_idx, 52.0, theme)
            {
                let mode = match next_idx {
                    1 => ProxyMode::Global,
                    2 => ProxyMode::Direct,
                    _ => ProxyMode::Rule,
                };
                host.switch_mode(mode);
            }

            if xcode_toolbar_icon_btn(
                ui,
                "tb_refresh",
                SfIcon::Refresh,
                tr("Refresh"),
                false,
                true,
                theme,
            ) {
                host.refresh_current_view();
            }
        });
        left_used_max_x = inner.response.rect.max.x;
    });

    // 2. Right cluster (right-to-left): [×] [□] [—] [Theme] [Search]
    let right_area = Rect::from_min_max(
        Pos2::new((left_used_max_x + 12.0).min(rect.max.x - 40.0), rect.min.y),
        Pos2::new(rect.max.x - 8.0, rect.max.y),
    );
    let mut right_used_min_x = rect.max.x - 8.0;
    ui.scope_builder(UiBuilder::new().max_rect(right_area), |ui| {
        let inner = ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
            ui.spacing_mut().item_spacing.x = 6.0;
            if frameless {
                if render_caption_btn(ui, "cap_close", CaptionKind::Close, tr("Close Window"), theme)
                {
                    out.request_close_window = true;
                }
                let is_max = ctx.input(|i| i.viewport().maximized.unwrap_or(false));
                if render_caption_btn(
                    ui,
                    "cap_max",
                    CaptionKind::Maximize(is_max),
                    if is_max { tr("Restore") } else { tr("Maximize") },
                    theme,
                ) {
                    ctx.send_viewport_cmd(ViewportCommand::Maximized(!is_max));
                }
                if render_caption_btn(ui, "cap_min", CaptionKind::Minimize, tr("Minimize"), theme) {
                    ctx.send_viewport_cmd(ViewportCommand::Minimized(true));
                }
                ui.add_space(4.0);
            }

            let theme_icon = if theme.is_dark {
                SfIcon::Sun
            } else {
                SfIcon::Moon
            };
            if xcode_toolbar_icon_btn(
                ui,
                "tb_theme_toggle",
                theme_icon,
                tr("Switch Theme"),
                false,
                true,
                theme,
            ) {
                host.settings.appearance_mode = if theme.is_dark {
                    "light".to_owned()
                } else {
                    "dark".to_owned()
                };
                host.save_settings();
                out.theme_changed = true;
            }

            let avail_for_search = (ui.available_width() - 8.0).max(0.0);
            if avail_for_search >= 124.0 {
                let search_w = avail_for_search.min(154.0);
                match host.active_view {
                    ClashViewTab::Proxies => {
                        let _ = swift_search_field(
                            ui,
                            "tb_search_nodes",
                            &mut host.node_search_query,
                            tr("Filter nodes..."),
                            search_w,
                            theme,
                        );
                    }
                    ClashViewTab::Profiles => {
                        let _ = swift_search_field(
                            ui,
                            "tb_search_profiles",
                            &mut host.profile_search_query,
                            tr("Filter profiles..."),
                            search_w,
                            theme,
                        );
                    }
                    ClashViewTab::Inspector => match host.inspector_tab {
                        InspectorSubTab::Connections => {
                            let _ = swift_search_field(
                                ui,
                                "tb_search_conns",
                                &mut host.connection_search_query,
                                tr("Filter connections..."),
                                search_w,
                                theme,
                            );
                        }
                        InspectorSubTab::Rules => {
                            let _ = swift_search_field(
                                ui,
                                "tb_search_rules",
                                &mut host.rule_search_query,
                                tr("Filter rules..."),
                                search_w,
                                theme,
                            );
                        }
                        InspectorSubTab::Logs => {
                            let _ = swift_search_field(
                                ui,
                                "tb_search_logs",
                                &mut host.log_search_query,
                                tr("Filter console logs..."),
                                search_w,
                                theme,
                            );
                        }
                    },
                    ClashViewTab::Overview | ClashViewTab::Settings => {}
                }
            }
        });
        right_used_min_x = inner.response.rect.min.x;
    });

    // 3. Center clickable Xcode LCD Activity Pill (opens Quick Control Popover on click)
    let free_left = left_used_max_x + 10.0;
    let free_right = right_used_min_x - 10.0;
    let free_w = free_right - free_left;
    let mut lcd_rect_opt = None;
    if free_w >= 132.0 {
        let desired_w = free_w.min(410.0);
        let ideal_center = rect.center().x;
        let min_x = (ideal_center - desired_w * 0.5).clamp(free_left, free_right - desired_w);
        let lcd_r = Rect::from_min_size(
            Pos2::new(min_x, rect.center().y - 14.0),
            Vec2::new(desired_w, 28.0),
        );
        render_xcode_lcd_activity_pill(ui, lcd_r, host, theme);
        lcd_rect_opt = Some(lcd_r);
    }

    // 4. Frameless drag handlers in the unoccupied toolbar gaps around controls & LCD pill
    if frameless && free_right > free_left {
        if let Some(lcd_r) = lcd_rect_opt {
            handle_toolbar_drag_zone(
                ctx,
                ui,
                "tb_drag_l",
                Rect::from_min_max(Pos2::new(free_left, rect.min.y), Pos2::new(lcd_r.min.x, rect.max.y)),
            );
            handle_toolbar_drag_zone(
                ctx,
                ui,
                "tb_drag_r",
                Rect::from_min_max(Pos2::new(lcd_r.max.x, rect.min.y), Pos2::new(free_right, rect.max.y)),
            );
        } else {
            handle_toolbar_drag_zone(
                ctx,
                ui,
                "tb_drag_all",
                Rect::from_min_max(Pos2::new(free_left, rect.min.y), Pos2::new(free_right, rect.max.y)),
            );
        }
    }

    lcd_rect_opt
}

fn handle_toolbar_drag_zone(ctx: &Context, ui: &mut Ui, id_salt: &str, zone: Rect) {
    if zone.width() < 4.0 {
        return;
    }
    let resp = ui.interact(zone, ui.scope_id().with(id_salt), Sense::click_and_drag());
    if resp.drag_started() {
        ctx.send_viewport_cmd(ViewportCommand::StartDrag);
    }
    if resp.double_clicked() {
        let max = ctx.input(|i| i.viewport().maximized.unwrap_or(false));
        ctx.send_viewport_cmd(ViewportCommand::Maximized(!max));
    }
}

fn render_xcode_lcd_activity_pill(
    ui: &mut Ui,
    rect: Rect,
    host: &mut ClashPanelHost,
    theme: &XcodeTheme,
) {
    let resp = ui
        .interact(rect, ui.scope_id().with("cc_lcd_popover_trigger"), Sense::click())
        .on_hover_cursor(CursorIcon::PointingHand)
        .on_hover_text(tr("Quick Control"));

    let bg = if host.show_lcd_popover || resp.hovered() {
        if theme.is_dark {
            Color32::from_rgb(0x28, 0x2A, 0x31)
        } else {
            Color32::from_rgb(0xEC, 0xEE, 0xF3)
        }
    } else {
        theme.lcd_bg
    };
    let border = if host.show_lcd_popover {
        theme.accent
    } else {
        theme.lcd_border
    };

    let p = ui.painter();
    p.rect(
        rect,
        CornerRadius::same(7),
        bg,
        Stroke::new(1.0, border),
        StrokeKind::Inside,
    );

    let sys_on =
        host.is_system_proxy_active() || (host.is_isolated() && host.settings.system_proxy_enabled);
    let tun_on = host.live_tun_verified.unwrap_or(host.settings.tun_enabled)
        && (host.is_core_running() || host.is_isolated());

    let dot_x = rect.min.x + 13.0;
    let is_busy = host.busy_label.is_some() || matches!(host.core_state, CoreState::Starting);
    if is_busy {
        paint_swift_spinner(ui, p, Pos2::new(dot_x, rect.center().y), 5.6, theme.accent);
    } else {
        let dot_col = match &host.core_state {
            CoreState::Error(_) => theme.red,
            CoreState::Starting => theme.orange,
            CoreState::Running { .. } | CoreState::Stopped => match (sys_on, tun_on) {
                (true, true) => theme.purple,
                (false, true) => theme.green,
                (true, false) => theme.accent,
                (false, false) => theme.tertiary_label,
            },
        };
        p.circle_filled(Pos2::new(dot_x, rect.center().y), 3.8, dot_col);
    }

    // Small chevron indicator on far right signaling interactive Xcode scheme switcher
    let chev_r = Rect::from_center_size(
        Pos2::new(rect.max.x - 12.0, rect.center().y),
        Vec2::splat(10.5),
    );
    paint_sf_icon(p, chev_r, SfIcon::ChevronDown, theme.tertiary_label);

    // Right live speed meter left of chevron
    let mut text_right = chev_r.min.x - 6.0;
    let mut compact_speed_only = false;
    if !is_busy && (host.is_core_running() || host.is_isolated()) {
        let latest = host.traffic_history.back().copied().unwrap_or_default();
        let speed_txt = format!(
            "↑ {}/s  ↓ {}/s",
            format_bytes(latest.up_bytes_per_sec),
            format_bytes(latest.down_bytes_per_sec)
        );
        let sg = p.layout_no_wrap(speed_txt, mono_font(10.5), theme.secondary_label);
        if rect.width() >= 264.0 && sg.size().x + 112.0 < rect.width() {
            let sx = text_right - sg.size().x;
            paint_centered_galley(p, sx, rect.center().y, sg, theme.secondary_label);
            text_right = sx - 10.0;
            p.line_segment(
                [
                    Pos2::new(sx - 5.0, rect.min.y + 7.0),
                    Pos2::new(sx - 5.0, rect.max.y - 7.0),
                ],
                Stroke::new(1.0, theme.hairline),
            );
        } else if sg.size().x + 42.0 <= rect.width() {
            paint_centered_galley(p, rect.min.x + 24.0, rect.center().y, sg, theme.secondary_label);
            compact_speed_only = true;
        }
    }

    if !compact_speed_only {
        let status_txt = if let Some(ref busy) = host.busy_label {
            busy.clone()
        } else {
            match &host.core_state {
                CoreState::Starting => tr("Starting proxy core...").to_owned(),
                CoreState::Error(e) => e.clone(),
                CoreState::Running { .. } | CoreState::Stopped => {
                    if let Some((node, delay)) = host.active_primary_node() {
                        match delay {
                            Some(ms) => format!("{node} · {ms}ms"),
                            None => node,
                        }
                    } else {
                        let mode_tag = match (sys_on, tun_on) {
                            (true, true) => tr("System Proxy + TUN"),
                            (false, true) => "TUN",
                            (true, false) => tr("System Proxy"),
                            (false, false) => tr("Standby"),
                        };
                        format!("{} · {mode_tag}", active_profile_title(host))
                    }
                }
            }
        };

        let avail_text_w = (text_right - (rect.min.x + 24.0)).max(24.0);
        let fitted = ellipsize_to_width(p, &status_txt, ui_font(11.5), avail_text_w);
        let tg = p.layout_no_wrap(fitted, ui_font(11.5), theme.label);
        paint_centered_galley(p, rect.min.x + 24.0, rect.center().y, tg, theme.label);
    }

    if resp.clicked() {
        host.show_lcd_popover = !host.show_lcd_popover;
    }
}

fn render_lcd_quick_popover(
    ctx: &Context,
    anchor: Rect,
    window_rect: Rect,
    host: &mut ClashPanelHost,
    theme: &XcodeTheme,
) {
    let pop_w = 292.0_f32.min((window_rect.width() - 24.0).max(220.0));
    let pop_x = (anchor.center().x - pop_w * 0.5)
        .clamp(window_rect.min.x + 12.0, window_rect.max.x - pop_w - 12.0);
    let pop_y = anchor.max.y + 6.0;

    let mut close = ctx.input(|i| i.key_pressed(Key::Escape));

    let area_resp = egui::Area::new(Id::NULL.with("cc_lcd_quick_popover"))
        .order(Order::Foreground)
        .fade_in(false)
        .fixed_pos(Pos2::new(pop_x, pop_y))
        .show(ctx, |ui| {
            Frame::NONE
                .fill(theme.popover_bg)
                .stroke(Stroke::new(1.0, theme.card_border))
                .corner_radius(CornerRadius::same(10))
                .shadow(egui::Shadow {
                    offset: [0, 6],
                    blur: 18,
                    spread: 0,
                    color: Color32::from_black_alpha(if theme.is_dark { 110 } else { 36 }),
                })
                .inner_margin(Margin::same(12))
                .show(ui, |ui| {
                    ui.set_width(pop_w - 24.0);
                    let inner_w = pop_w - 24.0;

                    // 1. Quick Takeover Toggles
                    let sys_on = host.is_system_proxy_active()
                        || (host.is_isolated() && host.settings.system_proxy_enabled);
                    ui.horizontal(|ui| {
                        ui.label(
                            egui::RichText::new(tr("System Proxy"))
                                .font(ui_font(12.5))
                                .color(theme.label),
                        );
                        ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                            if swift_toggle(ui, "pop_sys_proxy", sys_on, true, theme) {
                                host.toggle_system_proxy(!sys_on);
                            }
                        });
                    });
                    ui.add_space(6.0);

                    let tun_on = host.live_tun_verified.unwrap_or(host.settings.tun_enabled);
                    let can_tun = host.can_use_tun();
                    ui.horizontal(|ui| {
                        ui.label(
                            egui::RichText::new(tr("TUN Virtual NIC"))
                                .font(ui_font(12.5))
                                .color(theme.label),
                        );
                        ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                            if can_tun {
                                if swift_toggle(ui, "pop_tun_sw", tun_on, true, theme) {
                                    host.toggle_tun(!tun_on);
                                }
                            } else if swift_button(
                                ui,
                                tr("Relaunch as Admin"),
                                SwiftButtonStyle::Bordered,
                                Some(SfIcon::Shield),
                                102.0,
                                true,
                                theme,
                            ) {
                                host.relaunch_elevated_for_tun();
                                close = true;
                            }
                        });
                    });

                    // 2. Quick Profile Switcher
                    if !host.profiles.is_empty() {
                        ui.add_space(8.0);
                        let (sep_r, _) = ui.allocate_exact_size(Vec2::new(inner_w, 1.0), Sense::hover());
                        ui.painter().line_segment(
                            [sep_r.left_center(), sep_r.right_center()],
                            Stroke::new(1.0, theme.hairline),
                        );
                        ui.add_space(7.0);
                        ui.label(
                            egui::RichText::new(tr("Switch Profile"))
                                .font(ui_font(11.0))
                                .color(theme.tertiary_label),
                        );
                        ui.add_space(4.0);

                        let active_id = host
                            .settings
                            .active_profile_id
                            .clone()
                            .or_else(|| host.profiles.first().map(|p| p.id.clone()));
                        let prof_list: Vec<(String, String, bool)> = host
                            .profiles
                            .iter()
                            .map(|p| (p.id.clone(), p.name.clone(), p.url.is_some()))
                            .collect();

                        for (id, name, _is_remote) in &prof_list {
                            let is_cur = active_id.as_deref() == Some(id.as_str());
                            let (rr, _) =
                                ui.allocate_exact_size(Vec2::new(inner_w, 26.0), Sense::hover());
                            let rresp = ui
                                .interact(rr, ui.scope_id().with(("pop_prof", id)), Sense::click())
                                .on_hover_cursor(CursorIcon::PointingHand);
                            if rresp.hovered() {
                                ui.painter()
                                    .rect_filled(rr, CornerRadius::same(6), theme.hover_bg);
                            }
                            if is_cur {
                                paint_sf_icon(
                                    ui.painter(),
                                    Rect::from_center_size(
                                        Pos2::new(rr.min.x + 12.0, rr.center().y),
                                        Vec2::splat(12.0),
                                    ),
                                    SfIcon::Checkmark,
                                    theme.accent,
                                );
                            }
                            let clip = Rect::from_min_max(
                                Pos2::new(rr.min.x + 24.0, rr.min.y),
                                Pos2::new(rr.max.x - 6.0, rr.max.y),
                            );
                            let tp = ui.painter_at(clip);
                            let fg = if is_cur { theme.accent } else { theme.label };
                            let ng = tp.layout_no_wrap(name.clone(), ui_font(12.5), fg);
                            paint_centered_galley(&tp, rr.min.x + 24.0, rr.center().y, ng, fg);
                            if rresp.clicked() && !is_cur {
                                host.activate_profile(id.clone());
                                close = true;
                            }
                        }

                        if let Some(cur_id) = active_id
                            && host
                                .profiles
                                .iter()
                                .any(|p| p.id == cur_id && p.url.is_some())
                        {
                            ui.add_space(6.0);
                            if swift_button(
                                ui,
                                tr("Update Active Profile"),
                                SwiftButtonStyle::Bordered,
                                Some(SfIcon::Refresh),
                                inner_w,
                                host.busy_label.is_none(),
                                theme,
                            ) {
                                host.update_profile(cur_id);
                                close = true;
                            }
                        }
                    }

                    // 3. One-click copy terminal proxy command
                    ui.add_space(8.0);
                    let (sep2_r, _) = ui.allocate_exact_size(Vec2::new(inner_w, 1.0), Sense::hover());
                    ui.painter().line_segment(
                        [sep2_r.left_center(), sep2_r.right_center()],
                        Stroke::new(1.0, theme.hairline),
                    );
                    ui.add_space(8.0);
                    if swift_button(
                        ui,
                        tr("Copy Terminal Proxy Command"),
                        SwiftButtonStyle::Bordered,
                        Some(SfIcon::Copy),
                        inner_w,
                        true,
                        theme,
                    ) {
                        host.copy_terminal_proxy_command(ctx);
                        close = true;
                    }
                });
        });

    if !close
        && ctx.input(|i| i.pointer.any_pressed())
        && let Some(pos) = ctx.input(|i| i.pointer.interact_pos())
        && !area_resp.response.rect.contains(pos)
        && !anchor.contains(pos)
    {
        close = true;
    }

    if close {
        host.show_lcd_popover = false;
    }
}

fn ellipsize_to_width(
    painter: &egui::Painter,
    text: &str,
    font: egui::FontId,
    max_w: f32,
) -> String {
    let full = painter.layout_no_wrap(text.to_owned(), font.clone(), Color32::WHITE);
    if full.size().x <= max_w {
        return text.to_owned();
    }
    let chars: Vec<char> = text.chars().collect();
    let mut lo = 0usize;
    let mut hi = chars.len();
    while lo < hi {
        let mid = (lo + hi).div_ceil(2);
        let cand: String = chars[..mid].iter().collect::<String>() + "…";
        let g = painter.layout_no_wrap(cand, font.clone(), Color32::WHITE);
        if g.size().x <= max_w {
            lo = mid;
        } else {
            hi = mid - 1;
        }
    }
    if lo == 0 {
        "…".to_owned()
    } else {
        chars[..lo].iter().collect::<String>() + "…"
    }
}

pub(crate) fn active_profile_title(host: &ClashPanelHost) -> String {
    if let Some(id) = host.settings.active_profile_id.as_deref()
        && let Some(p) = host.profiles.iter().find(|p| p.id == id)
    {
        return p.name.clone();
    }
    if let Some(first) = host.profiles.first() {
        return first.name.clone();
    }
    tr("Builtin Direct Fallback").to_owned()
}

#[derive(Clone, Copy)]
enum CaptionKind {
    Minimize,
    Maximize(bool),
    Close,
}

fn render_caption_btn(
    ui: &mut Ui,
    id_salt: &str,
    kind: CaptionKind,
    tooltip: &str,
    theme: &XcodeTheme,
) -> bool {
    let (rect, _) = ui.allocate_exact_size(Vec2::new(32.0, 28.0), Sense::hover());
    let resp = ui
        .interact(rect, ui.scope_id().with(id_salt), Sense::click())
        .on_hover_cursor(CursorIcon::PointingHand)
        .on_hover_text(tooltip);

    let hovered = resp.hovered();
    let p = ui.painter();
    if hovered {
        let bg = match kind {
            CaptionKind::Close => theme.red,
            CaptionKind::Minimize | CaptionKind::Maximize(_) => theme.hover_bg,
        };
        p.rect_filled(rect, CornerRadius::same(6), bg);
    }

    let fg = match (kind, hovered) {
        (CaptionKind::Close, true) => Color32::WHITE,
        (_, true) => theme.label,
        (_, false) => theme.secondary_label,
    };
    let c = rect.center();
    let stroke = Stroke::new(1.25, fg);
    match kind {
        CaptionKind::Minimize => {
            p.line_segment([Pos2::new(c.x - 5.0, c.y), Pos2::new(c.x + 5.0, c.y)], stroke);
        }
        CaptionKind::Maximize(false) => {
            p.rect_stroke(
                Rect::from_center_size(c, Vec2::splat(9.0)),
                CornerRadius::same(1),
                stroke,
                StrokeKind::Inside,
            );
        }
        CaptionKind::Maximize(true) => {
            let front = Rect::from_center_size(Pos2::new(c.x - 1.0, c.y + 1.0), Vec2::splat(7.5));
            let back = Rect::from_center_size(Pos2::new(c.x + 1.5, c.y - 1.5), Vec2::splat(7.5));
            p.rect_stroke(back, CornerRadius::same(1), stroke, StrokeKind::Inside);
            p.rect_filled(front, CornerRadius::same(1), theme.toolbar_bg);
            p.rect_stroke(front, CornerRadius::same(1), stroke, StrokeKind::Inside);
        }
        CaptionKind::Close => {
            p.line_segment(
                [Pos2::new(c.x - 4.5, c.y - 4.5), Pos2::new(c.x + 4.5, c.y + 4.5)],
                stroke,
            );
            p.line_segment(
                [Pos2::new(c.x + 4.5, c.y - 4.5), Pos2::new(c.x - 4.5, c.y + 4.5)],
                stroke,
            );
        }
    }

    resp.clicked()
}

fn render_add_subscription_sheet(ctx: &Context, host: &mut ClashPanelHost, theme: &XcodeTheme) {
    let screen = ctx.content_rect();
    let mut close_sheet = false;
    let mut submit_payload: Option<(Option<String>, String)> = None;

    egui::Area::new(Id::NULL.with("cc_add_sub_backdrop"))
        .order(Order::Middle)
        .fixed_pos(screen.min)
        .show(ctx, |ui| {
            let (r, resp) = ui.allocate_exact_size(screen.size(), Sense::click());
            ui.painter()
                .rect_filled(r, CornerRadius::ZERO, Color32::from_black_alpha(72));
            if resp.clicked() {
                close_sheet = true;
            }
        });

    let sheet_w = 440.0_f32.min((screen.width() - 32.0).max(280.0));
    egui::Area::new(Id::NULL.with("cc_add_sub_sheet"))
        .order(Order::Foreground)
        .fade_in(false)
        .anchor(egui::Align2::CENTER_CENTER, Vec2::ZERO)
        .show(ctx, |ui| {
            Frame::NONE
                .fill(theme.popover_bg)
                .stroke(Stroke::new(1.0, theme.card_border))
                .corner_radius(CornerRadius::same(12))
                .inner_margin(Margin::same(20))
                .show(ui, |ui| {
                    ui.set_width(sheet_w);
                    let Some(dlg) = host.add_sub_dialog.as_mut() else {
                        return;
                    };
                    show_subscription_sheet_body(
                        ui,
                        dlg,
                        sheet_w,
                        theme,
                        &mut close_sheet,
                        &mut submit_payload,
                    );
                });
        });

    if ctx.input(|i| i.key_pressed(Key::Escape)) {
        close_sheet = true;
    }
    if let Some((name, url)) = submit_payload {
        host.add_sub_dialog = None;
        host.import_remote_profile(name, url);
    } else if close_sheet {
        host.add_sub_dialog = None;
    }
}

fn show_subscription_sheet_body(
    ui: &mut Ui,
    dlg: &mut AddSubscriptionDialogState,
    sheet_w: f32,
    theme: &XcodeTheme,
    close_sheet: &mut bool,
    submit_payload: &mut Option<(Option<String>, String)>,
) {
    ui.label(
        egui::RichText::new(tr("Add Subscription"))
            .font(ui_font(15.5))
            .strong()
            .color(theme.label),
    );
    ui.add_space(14.0);

    ui.label(
        egui::RichText::new(tr("Subscription URL"))
            .font(ui_font(12.0))
            .color(theme.secondary_label),
    );
    ui.add_space(4.0);
    let url_out = swift_text_field(
        ui,
        "sheet_sub_url",
        &mut dlg.url,
        "https://example.com/api/v1/client/subscribe?token=...",
        sheet_w,
        dlg.error.is_some(),
        theme,
    );
    if url_out.changed {
        dlg.error = None;
    }

    ui.add_space(10.0);
    let col_gap = 12.0;
    let name_w = ((sheet_w - col_gap) * 0.64).round();
    let hrs_w = (sheet_w - col_gap - name_w).max(80.0);
    ui.horizontal(|ui| {
        ui.spacing_mut().item_spacing.x = col_gap;
        ui.vertical(|ui| {
            ui.label(
                egui::RichText::new(tr("Profile Name"))
                    .font(ui_font(12.0))
                    .color(theme.secondary_label),
            );
            ui.add_space(4.0);
            let _ = swift_text_field(
                ui,
                "sheet_sub_name",
                &mut dlg.name,
                tr("Optional (auto-detected)"),
                name_w,
                false,
                theme,
            );
        });
        ui.vertical(|ui| {
            ui.label(
                egui::RichText::new(tr("Auto-update (hours)"))
                    .font(ui_font(12.0))
                    .color(theme.secondary_label),
            );
            ui.add_space(4.0);
            let _ = swift_text_field(
                ui,
                "sheet_sub_hrs",
                &mut dlg.interval_hours,
                "24",
                hrs_w,
                false,
                theme,
            );
        });
    });

    if let Some(ref err) = dlg.error {
        ui.add_space(8.0);
        ui.label(
            egui::RichText::new(err)
                .font(ui_font(11.5))
                .color(theme.red),
        );
    }

    ui.add_space(18.0);
    let mut try_submit = url_out.submitted;
    ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
        ui.spacing_mut().item_spacing.x = 8.0;
        if swift_button(
            ui,
            tr("Import"),
            SwiftButtonStyle::Prominent,
            None,
            84.0,
            true,
            theme,
        ) {
            try_submit = true;
        }
        if swift_button(
            ui,
            tr("Cancel"),
            SwiftButtonStyle::Bordered,
            None,
            78.0,
            true,
            theme,
        ) {
            *close_sheet = true;
        }
    });

    if try_submit {
        let trimmed = dlg.url.trim().to_owned();
        if trimmed.starts_with("http://") || trimmed.starts_with("https://") {
            let name = (!dlg.name.trim().is_empty()).then(|| dlg.name.trim().to_owned());
            *submit_payload = Some((name, trimmed));
        } else {
            dlg.error = Some(tr("Subscription URL must start with http:// or https://").to_owned());
        }
    }
}

fn render_macos_toast_banners(
    ctx: &Context,
    window_rect: Rect,
    toasts: &[ToastNotice],
    theme: &XcodeTheme,
) {
    let mut y = window_rect.min.y + TOOLBAR_HEIGHT + 10.0;
    for (idx, toast) in toasts.iter().rev().take(3).enumerate() {
        let accent = match toast.tone {
            ToastTone::Info => theme.accent,
            ToastTone::Success => theme.green,
            ToastTone::Error => theme.red,
        };
        let area_resp = egui::Area::new(Id::NULL.with(("cc_macos_toast", idx)))
            .order(Order::Foreground)
            .fixed_pos(Pos2::new((window_rect.max.x - 324.0).max(16.0), y))
            .interactable(false)
            .show(ctx, |ui| {
                Frame::NONE
                    .fill(theme.popover_bg)
                    .stroke(Stroke::new(1.0, theme.card_border))
                    .corner_radius(CornerRadius::same(10))
                    .inner_margin(Margin::symmetric(14, 10))
                    .show(ui, |ui| {
                        ui.set_width(304.0);
                        ui.horizontal(|ui| {
                            let (dot_r, _) =
                                ui.allocate_exact_size(Vec2::splat(10.0), Sense::hover());
                            ui.painter().circle_filled(dot_r.center(), 4.2, accent);
                            ui.label(
                                egui::RichText::new(&toast.message)
                                    .font(ui_font(12.0))
                                    .color(theme.label),
                            );
                        });
                    });
            });
        y += area_resp.response.rect.height() + 8.0;
    }
}

fn paint_frameless_window_border(ui: &mut Ui, full: Rect, theme: &XcodeTheme) {
    let is_max = ui
        .ctx()
        .input(|i| i.viewport().maximized.unwrap_or(false));
    if !is_max {
        ui.painter().rect_stroke(
            full,
            CornerRadius::ZERO,
            Stroke::new(1.0, theme.hairline),
            StrokeKind::Inside,
        );
    }
}

/// Standard SwiftUI detail page wrapper with `24px` horizontal margin and smooth vertical scroll.
pub(crate) fn swift_detail_scroll(
    ui: &mut Ui,
    id_salt: &str,
    content: impl FnOnce(&mut Ui, f32),
) {
    ScrollArea::vertical()
        .id_salt(id_salt)
        .auto_shrink([false, false])
        .show(ui, |ui| {
            let avail = ui.available_width();
            let pad_x = if avail >= 860.0 { 28.0 } else { 18.0 };
            let content_w = (avail - pad_x * 2.0).clamp(260.0, 940.0);
            let left_margin = ((avail - content_w) * 0.5).max(pad_x);
            ui.add_space(18.0);
            ui.horizontal(|ui| {
                ui.add_space(left_margin);
                ui.vertical(|ui| {
                    ui.set_width(content_w);
                    content(ui, content_w);
                });
            });
            ui.add_space(24.0);
        });
}
