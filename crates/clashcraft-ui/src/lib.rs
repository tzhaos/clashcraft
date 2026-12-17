//! **ClashCraft UI**: Authentic Apple SwiftUI / Xcode 15–16 (macOS Sonoma) native desktop client
//! for Mihomo (Clash Meta), complete with in-process system tray (`ClashTrayHost`) and Setup wizard.

#![forbid(unsafe_code)]

pub mod fonts;
pub mod i18n;
pub mod icons;
pub mod installer;
pub mod reorder;
pub mod session;
pub mod swift_kit;
pub mod views;
pub mod xcode_theme;

use std::sync::Arc;

use clashcraft_core::ProxyMode;
use clashcraft_tray::{
    ClashTrayHost, TrayAction, TrayVisualState, discover_and_register_current_process_window,
    hide_main_window, register_main_window_hwnd, show_and_focus_main_window,
};
use egui::{
    Context, CursorIcon, Pos2, Rect, ResizeDirection, Sense, Vec2, ViewportBuilder,
    ViewportCommand,
};

use fonts::{apply_crisp_text_options, ensure_fonts_installed};
use i18n::is_zh;
use icons::decode_embedded_app_icon;
use session::{ClashPanelHost, ToastNotice};
use views::show_clashcraft_workbench;
use xcode_theme::XcodeTheme;

/// Startup configuration passed from `apps/clashcraft/src/main.rs` into [`run_clashcraft_app`].
#[derive(Clone, Debug, Default)]
pub struct ClashLaunchOptions {
    pub isolated: bool,
    pub start_minimized: bool,
    pub enable_tun: bool,
    pub deep_link_url: Option<String>,
}

struct ClashCraftEframeApp {
    host: ClashPanelHost,
    toasts: Vec<ToastNotice>,
    tray: Option<ClashTrayHost>,
    single_instance: Option<craft_app_kit::SingleInstanceServer>,
    isolated: bool,
    pending_hide_on_start: bool,
    window_hidden: bool,
    quit_requested: bool,
    hwnd_registered: bool,
    waker_installed: bool,
    frames_rendered: u8,
}

impl ClashCraftEframeApp {
    fn new(opts: ClashLaunchOptions) -> Self {
        let mut host = ClashPanelHost::new(opts.isolated);
        host.ensure_initialized();
        if opts.enable_tun {
            host.request_enable_tun_on_startup();
        }
        if let Some(ref link) = opts.deep_link_url {
            host.handle_clash_deep_link(link);
        }
        let single_instance = (!opts.isolated)
            .then(|| craft_app_kit::SingleInstanceServer::start("clashcraft"))
            .flatten();
        let start_min = opts.start_minimized;
        Self {
            host,
            toasts: Vec::new(),
            tray: None,
            single_instance,
            isolated: opts.isolated,
            pending_hide_on_start: start_min,
            window_hidden: false,
            quit_requested: false,
            hwnd_registered: false,
            waker_installed: false,
            frames_rendered: 0,
        }
    }

    fn ensure_hwnd_registered(&mut self, frame: &eframe::Frame) {
        if self.hwnd_registered || self.isolated {
            return;
        }
        if register_hwnd_from_window_handle(frame)
            || discover_and_register_current_process_window().is_some()
        {
            self.hwnd_registered = true;
        }
    }

    fn ensure_runtime_hooks(&mut self, ctx: &Context, frame: &eframe::Frame) {
        if !self.waker_installed {
            self.waker_installed = true;
            let ctx_cl = ctx.clone();
            let wake_fn: Arc<dyn Fn() + Send + Sync> = Arc::new(move || {
                ctx_cl.request_repaint();
            });
            self.host.set_waker(Arc::clone(&wake_fn));

            if !self.isolated {
                let initial = self.build_tray_visual_state();
                self.tray = Some(ClashTrayHost::spawn(initial, wake_fn));
            }
        }

        self.ensure_hwnd_registered(frame);
        // Wait until after the first painted frame so `eframe::post_rendering`'s initial
        // `window.set_visible(true)` does not immediately unhide a silent start.
        if !self.isolated && self.pending_hide_on_start {
            if self.frames_rendered >= 1 {
                self.pending_hide_on_start = false;
                self.window_hidden = true;
                let _ = hide_main_window();
                ctx.send_viewport_cmd(ViewportCommand::Visible(false));
            } else {
                ctx.request_repaint();
            }
        }
    }

    fn build_tray_visual_state(&self) -> TrayVisualState {
        let mode_u8 = match self.host.settings.mode {
            ProxyMode::Rule => 0,
            ProxyMode::Global => 1,
            ProxyMode::Direct => 2,
        };
        let tun_on = self
            .host
            .live_tun_verified
            .unwrap_or(self.host.settings.tun_enabled)
            && (self.host.is_core_running() || self.host.is_isolated());
        let tip = format!("ClashCraft · {}", self.host.status_summary());
        let (primary_group, active_node, quick_nodes) = self.host.primary_group().map_or_else(
            || (String::new(), String::new(), Vec::new()),
            |g| {
                let nodes: Vec<String> = g.all.iter().take(16).cloned().collect();
                (g.name.clone(), g.now.clone(), nodes)
            },
        );
        TrayVisualState {
            system_proxy: self.host.is_system_proxy_active(),
            tun_enabled: tun_on,
            proxy_mode: mode_u8,
            is_zh: is_zh(),
            tooltip: tip,
            primary_group,
            active_node,
            quick_nodes,
        }
    }

    fn poll_ipc_and_tray(&mut self, ctx: &Context) {
        if let Some(batches) = self
            .single_instance
            .as_ref()
            .map(craft_app_kit::SingleInstanceServer::drain_requests)
            && !batches.is_empty()
        {
            // Handle graceful shutdown IPC from installer/CLI first — bypasses `close_to_tray`
            // without flashing the window so WinINet system proxy is always restored cleanly.
            let has_quit = batches.iter().any(|batch| {
                batch
                    .iter()
                    .any(|p| p.to_string_lossy() == "__CLASHCRAFT_QUIT__")
            });
            if has_quit {
                self.quit_requested = true;
                self.host.shutdown_and_restore();
                self.single_instance = None;
                let _ = show_and_focus_main_window();
                ctx.send_viewport_cmd(ViewportCommand::Close);
                return;
            }
            let _ = show_and_focus_main_window();
            self.window_hidden = false;
            ctx.send_viewport_cmd(ViewportCommand::Visible(true));
            ctx.send_viewport_cmd(ViewportCommand::Minimized(false));
            ctx.send_viewport_cmd(ViewportCommand::Focus);
            for batch in batches {
                for p in batch {
                    let s = p.to_string_lossy();
                    if s == "__CLASHCRAFT_ENABLE_TUN__" || s == "--enable-tun" {
                        self.host.reload_external_state();
                        self.host.request_enable_tun_on_startup();
                    } else if s.to_ascii_lowercase().starts_with("clash://")
                        || s.to_ascii_lowercase().starts_with("mihomo://")
                    {
                        self.host.handle_clash_deep_link(&s);
                    }
                }
            }
        }

        let actions = self
            .tray
            .as_ref()
            .map_or_else(Vec::new, ClashTrayHost::drain_actions);
        for act in actions {
            match act {
                TrayAction::ShowMainWindow => {
                    let _ = show_and_focus_main_window();
                    self.window_hidden = false;
                    ctx.send_viewport_cmd(ViewportCommand::Visible(true));
                    ctx.send_viewport_cmd(ViewportCommand::Minimized(false));
                    ctx.send_viewport_cmd(ViewportCommand::Focus);
                }
                TrayAction::ToggleSystemProxy => {
                    let next = !self.host.is_system_proxy_active();
                    self.host.toggle_system_proxy(next);
                }
                TrayAction::ToggleTun => {
                    let cur = self
                        .host
                        .live_tun_verified
                        .unwrap_or(self.host.settings.tun_enabled);
                    if !cur && !self.host.can_use_tun() {
                        let _ = show_and_focus_main_window();
                        self.window_hidden = false;
                        ctx.send_viewport_cmd(ViewportCommand::Visible(true));
                    }
                    self.host.toggle_tun(!cur);
                }
                TrayAction::SetProxyMode(m) => {
                    let mode = match m {
                        1 => ProxyMode::Global,
                        2 => ProxyMode::Direct,
                        _ => ProxyMode::Rule,
                    };
                    self.host.switch_mode(mode);
                }
                TrayAction::SelectNode(group, node) => {
                    self.host.select_node(group, node);
                }
                TrayAction::QuitApp => {
                    self.quit_requested = true;
                    self.host.shutdown_and_restore();
                    let _ = show_and_focus_main_window();
                    ctx.send_viewport_cmd(ViewportCommand::Close);
                }
            }
        }
    }

    fn resolve_is_dark(&self, ctx: &Context) -> bool {
        match self
            .host
            .settings
            .appearance_mode
            .trim()
            .to_ascii_lowercase()
            .as_str()
        {
            "dark" => true,
            "light" => false,
            _ => ctx
                .input(|i| i.raw.system_theme)
                .map_or_else(|| ctx.theme() == egui::Theme::Dark, |t| t == egui::Theme::Dark),
        }
    }

    fn handle_close_or_hide(
        &mut self,
        ctx: &Context,
        frame: &eframe::Frame,
        custom_close_clicked: bool,
    ) {
        let os_close = ctx.input(|i| i.viewport().close_requested());
        if !os_close && !custom_close_clicked {
            return;
        }

        if !self.quit_requested && self.host.settings.close_to_tray && !self.isolated {
            if os_close {
                ctx.send_viewport_cmd(ViewportCommand::CancelClose);
            }
            self.ensure_hwnd_registered(frame);
            self.window_hidden = true;
            let _ = hide_main_window();
            ctx.send_viewport_cmd(ViewportCommand::Visible(false));
        } else {
            self.quit_requested = true;
            self.host.shutdown_and_restore();
            if !os_close {
                ctx.send_viewport_cmd(ViewportCommand::Close);
            }
        }
    }
}

impl eframe::App for ClashCraftEframeApp {
    fn logic(&mut self, ctx: &Context, frame: &mut eframe::Frame) {
        self.ensure_runtime_hooks(ctx, frame);
        self.poll_ipc_and_tray(ctx);

        let is_minimized = ctx.input(|i| i.viewport().minimized.unwrap_or(false));
        let visible = !self.window_hidden && !is_minimized;
        self.host.poll(visible);

        if self.host.quit_for_elevation {
            self.host.quit_for_elevation = false;
            self.quit_requested = true;
            self.host.shutdown_and_restore();
            self.single_instance = None;
            let _ = show_and_focus_main_window();
            ctx.send_viewport_cmd(ViewportCommand::Close);
            return;
        }

        if let Some(ref tray) = self.tray {
            tray.update_state(self.build_tray_visual_state());
        }
        if self.single_instance.is_some() || self.window_hidden {
            ctx.request_repaint_after(std::time::Duration::from_millis(350));
        }
        self.handle_close_or_hide(ctx, frame, false);
    }

    fn ui(&mut self, ui: &mut egui::Ui, frame: &mut eframe::Frame) {
        if self.quit_requested {
            return;
        }
        let ctx = ui.ctx().clone();
        ensure_fonts_installed(&ctx);

        let is_dark = self.resolve_is_dark(&ctx);
        let want_theme = if is_dark {
            egui::Theme::Dark
        } else {
            egui::Theme::Light
        };
        if ctx.theme() != want_theme {
            ctx.set_theme(want_theme);
        }
        apply_crisp_text_options(&ctx, is_dark);
        let theme = XcodeTheme::new(is_dark);

        let mut shell_out = views::WorkbenchShellOut::default();
        egui::CentralPanel::default()
            .frame(egui::Frame::NONE.fill(theme.window_bg))
            .show(ui, |ui| {
                shell_out = show_clashcraft_workbench(
                    &ctx,
                    ui,
                    &mut self.host,
                    &mut self.toasts,
                    true,
                    &theme,
                );
                handle_frameless_resize_borders(&ctx, ui);
            });

        if shell_out.request_close_window {
            self.handle_close_or_hide(&ctx, frame, true);
        }
        self.frames_rendered = self.frames_rendered.saturating_add(1);
    }
}

fn register_hwnd_from_window_handle(source: &impl raw_window_handle::HasWindowHandle) -> bool {
    #[cfg(target_os = "windows")]
    {
        if let Ok(handle) = source.window_handle()
            && let raw_window_handle::RawWindowHandle::Win32(win32) = handle.as_raw()
        {
            register_main_window_hwnd(win32.hwnd.get());
            return true;
        }
    }
    #[cfg(not(target_os = "windows"))]
    let _ = source;
    false
}

fn handle_frameless_resize_borders(ctx: &Context, ui: &mut egui::Ui) {
    if ctx.input(|i| i.viewport().maximized.unwrap_or(false)) {
        return;
    }
    let r = ui.max_rect();
    let b = 4.0;
    let c = 6.0;
    let zones: [(&str, Rect, ResizeDirection, CursorIcon); 8] = [
        (
            "rz_nw",
            Rect::from_min_size(r.min, Vec2::splat(c)),
            ResizeDirection::NorthWest,
            CursorIcon::ResizeNwSe,
        ),
        (
            "rz_ne",
            Rect::from_min_size(Pos2::new(r.max.x - c, r.min.y), Vec2::splat(c)),
            ResizeDirection::NorthEast,
            CursorIcon::ResizeNeSw,
        ),
        (
            "rz_sw",
            Rect::from_min_size(Pos2::new(r.min.x, r.max.y - c), Vec2::splat(c)),
            ResizeDirection::SouthWest,
            CursorIcon::ResizeNeSw,
        ),
        (
            "rz_se",
            Rect::from_min_size(Pos2::new(r.max.x - c, r.max.y - c), Vec2::splat(c)),
            ResizeDirection::SouthEast,
            CursorIcon::ResizeNwSe,
        ),
        (
            "rz_n",
            Rect::from_min_max(Pos2::new(r.min.x + c, r.min.y), Pos2::new(r.max.x - c, r.min.y + b)),
            ResizeDirection::North,
            CursorIcon::ResizeVertical,
        ),
        (
            "rz_s",
            Rect::from_min_max(Pos2::new(r.min.x + c, r.max.y - b), Pos2::new(r.max.x - c, r.max.y)),
            ResizeDirection::South,
            CursorIcon::ResizeVertical,
        ),
        (
            "rz_w",
            Rect::from_min_max(Pos2::new(r.min.x, r.min.y + c), Pos2::new(r.min.x + b, r.max.y - c)),
            ResizeDirection::West,
            CursorIcon::ResizeHorizontal,
        ),
        (
            "rz_e",
            Rect::from_min_max(Pos2::new(r.max.x - b, r.min.y + c), Pos2::new(r.max.x, r.max.y - c)),
            ResizeDirection::East,
            CursorIcon::ResizeHorizontal,
        ),
    ];

    for (salt, zone, dir, cursor) in zones {
        if zone.width() <= 0.0 || zone.height() <= 0.0 {
            continue;
        }
        let resp = ui
            .interact(zone, ui.scope_id().with(salt), Sense::drag())
            .on_hover_cursor(cursor);
        if resp.drag_started() {
            ctx.send_viewport_cmd(ViewportCommand::BeginResize(dir));
        }
    }
}

pub(crate) fn clamp_wgpu_setup_device_limits(wgpu_setup: &mut eframe::egui_wgpu::WgpuSetup) {
    if let eframe::egui_wgpu::WgpuSetup::CreateNew(create_new) = wgpu_setup {
        let base_descriptor = Arc::clone(&create_new.device_descriptor);
        create_new.device_descriptor = Arc::new(move |adapter| {
            let mut desc = base_descriptor(adapter);
            let supported = adapter.limits();
            desc.required_limits = desc.required_limits.or_worse_values_from(&supported);
            desc
        });
    }
}

/// Launches the standalone Apple SwiftUI / Xcode-styled **ClashCraft** desktop application.
pub fn run_clashcraft_app(opts: ClashLaunchOptions) -> eframe::Result {
    let mut viewport = ViewportBuilder::default()
        .with_title("ClashCraft")
        .with_inner_size([1040.0, 680.0])
        .with_min_inner_size([780.0, 520.0])
        .with_decorations(false);
    if let Some(icon) = decode_embedded_app_icon() {
        viewport = viewport.with_icon(Arc::new(icon));
    }
    let mut native_opts = eframe::NativeOptions {
        viewport,
        centered: true,
        ..eframe::NativeOptions::default()
    };
    clamp_wgpu_setup_device_limits(&mut native_opts.wgpu_options.wgpu_setup);
    let mut app = ClashCraftEframeApp::new(opts);
    eframe::run_native(
        "ClashCraft",
        native_opts,
        Box::new(move |cc| {
            if !app.isolated && register_hwnd_from_window_handle(cc) {
                app.hwnd_registered = true;
            }
            Ok(Box::new(app))
        }),
    )
}

#[cfg(test)]
mod tests {
    #[test]
    fn zh_catalog_parses_cleanly_with_zero_empty_rows() {
        let raw = include_str!("../i18n/zh.tsv");
        let mut count = 0usize;
        for (idx, line) in raw.lines().enumerate() {
            if line.is_empty() || line.starts_with('#') {
                continue;
            }
            let trimmed = line.strip_prefix('\t').unwrap_or(line);
            let parts = trimmed.split_once('\t');
            assert!(
                parts.is_some_and(|(en, zh)| !en.trim().is_empty() && !zh.trim().is_empty()),
                "malformed zh.tsv line {}: {line}",
                idx + 1
            );
            count += 1;
        }
        assert!(count >= 150);
    }
}
