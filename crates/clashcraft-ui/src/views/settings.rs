//! macOS Sonoma / SwiftUI `Form(.grouped)` Preferences view (`Settings`).

use clashcraft_core::is_portable_mode;
use clashcraft_tray::TunServiceStatus;
use egui::{CornerRadius, Pos2, Rect, Sense, Ui, Vec2};

use crate::fonts::{mono_font, paint_centered_galley, paint_galley_in_rect, ui_font};
use crate::i18n::{set_language_code, tr};
use crate::icons::{SfIcon, paint_app_logo};
use crate::session::ClashPanelHost;
use crate::swift_kit::{
    SwiftButtonStyle, swift_button, swift_form_row, swift_grouped_card, swift_popup_picker,
    swift_section_header, swift_segmented, swift_text_field, swift_toggle,
};
use crate::views::{FilePickTarget, swift_detail_scroll, trigger_async_file_pick};
use crate::xcode_theme::XcodeTheme;

/// Renders the SwiftUI `Settings` page. Returns `true` when the appearance theme changed.
pub fn show_settings_view(ui: &mut Ui, host: &mut ClashPanelHost, theme: &XcodeTheme) -> bool {
    let mut theme_changed = false;

    swift_detail_scroll(ui, "cc_settings_scroll", |ui, width| {
        // 1. General & Appearance
        swift_section_header(ui, tr("General & Appearance"), theme);
        swift_grouped_card(ui, width, theme, |ui, w| {
            let lang_opts = [tr("System Default"), "简体中文", "English"];
            let cur_lang_idx = match host.settings.language.trim().to_ascii_lowercase().as_str() {
                "zh" | "zh-cn" | "zh-hans" => 1,
                "en" | "en-us" => 2,
                _ => 0,
            };
            swift_form_row(
                ui,
                w,
                tr("Display Language"),
                None,
                true,
                theme,
                |ui| {
                    if let Some(picked) = swift_popup_picker(
                        ui,
                        "set_lang_picker",
                        152.0,
                        &lang_opts,
                        cur_lang_idx,
                        theme,
                    ) {
                        let code = match picked {
                            1 => "zh",
                            2 => "en",
                            _ => "system",
                        };
                        host.settings.language = code.to_owned();
                        set_language_code(code);
                        host.save_settings();
                    }
                },
            );

            let app_modes = [tr("System Default"), tr("Light"), tr("Dark")];
            let cur_app_idx = match host
                .settings
                .appearance_mode
                .trim()
                .to_ascii_lowercase()
                .as_str()
            {
                "light" => 1,
                "dark" => 2,
                _ => 0,
            };
            swift_form_row(
                ui,
                w,
                tr("Appearance"),
                None,
                false,
                theme,
                |ui| {
                    if let Some(picked) = swift_segmented(
                        ui,
                        "set_appearance_seg",
                        &app_modes,
                        cur_app_idx,
                        72.0,
                        theme,
                    ) {
                        host.settings.appearance_mode = match picked {
                            1 => "light".to_owned(),
                            2 => "dark".to_owned(),
                            _ => "system".to_owned(),
                        };
                        host.save_settings();
                        theme_changed = true;
                    }
                },
            );
        });

        ui.add_space(18.0);

        // 2. System Tray & Startup
        swift_section_header(ui, tr("System Tray & Startup"), theme);
        swift_grouped_card(ui, width, theme, |ui, w| {
            let close_tray = host.settings.close_to_tray;
            swift_form_row(
                ui,
                w,
                tr("Close Window to System Tray"),
                Some(tr(
                    "Keep Mihomo proxy connections running seamlessly in background",
                )),
                true,
                theme,
                |ui| {
                    if swift_toggle(ui, "set_close_tray", close_tray, true, theme) {
                        host.settings.close_to_tray = !close_tray;
                        host.save_settings();
                    }
                },
            );

            let autostart = host.settings.autostart;
            swift_form_row(
                ui,
                w,
                tr("Launch at Windows Sign-in"),
                Some(tr(
                    "Register ClashCraft under current-user startup items (no UAC)",
                )),
                true,
                theme,
                |ui| {
                    if swift_toggle(ui, "set_autostart", autostart, true, theme) {
                        let next = !autostart;
                        if let Ok(exe) = std::env::current_exe() {
                            match clashcraft_tray::set_autostart_enabled(
                                &exe,
                                next,
                                host.settings.silent_start,
                            ) {
                                Ok(()) => {
                                    host.settings.autostart = next;
                                    host.save_settings();
                                }
                                Err(err) => host.push_error(err),
                            }
                        }
                    }
                },
            );

            let silent = host.settings.silent_start;
            swift_form_row(
                ui,
                w,
                tr("Start Minimized in Tray"),
                Some(tr(
                    "Do not pop up main window during automatic sign-in startup",
                )),
                true,
                theme,
                |ui| {
                    if swift_toggle(ui, "set_silent_start", silent, true, theme) {
                        let next = !silent;
                        host.settings.silent_start = next;
                        host.save_settings();
                        if host.settings.autostart
                            && let Ok(exe) = std::env::current_exe()
                        {
                            let _ = clashcraft_tray::set_autostart_enabled(&exe, true, next);
                        }
                    }
                },
            );

            let reg_scheme = host.settings.register_clash_scheme;
            swift_form_row(
                ui,
                w,
                tr("Register clash:// Protocol"),
                Some(tr(
                    "Allow websites to open ClashCraft directly via clash:// and mihomo:// one-click import links",
                )),
                false,
                theme,
                |ui| {
                    if swift_toggle(ui, "set_clash_scheme", reg_scheme, true, theme) {
                        let next = !reg_scheme;
                        if host.is_isolated() {
                            host.settings.register_clash_scheme = next;
                        } else if let Ok(exe) = std::env::current_exe() {
                            match clashcraft_tray::set_clash_scheme_registered(&exe, next) {
                                Ok(()) => {
                                    host.settings.register_clash_scheme = next;
                                    host.save_settings();
                                }
                                Err(err) => host.push_error(err),
                            }
                        }
                    }
                },
            );
        });

        ui.add_space(18.0);

        // 3. Proxy Engine & Network
        swift_section_header(ui, tr("Proxy Engine & Network"), theme);
        swift_grouped_card(ui, width, theme, |ui, w| {
            let port_sub = format!("127.0.0.1:{}", host.settings.mixed_port);
            swift_form_row(ui, w, tr("Mixed Port"), Some(&port_sub), true, theme, |ui| {
                let dirty = host.port_draft.trim() != host.settings.mixed_port.to_string();
                if dirty
                    && swift_button(
                        ui,
                        tr("Save & Apply"),
                        SwiftButtonStyle::Prominent,
                        None,
                        96.0,
                        true,
                        theme,
                    )
                {
                    host.apply_quick_settings();
                }
                let out = swift_text_field(
                    ui,
                    "set_mixed_port",
                    &mut host.port_draft,
                    "7897",
                    86.0,
                    false,
                    theme,
                );
                if out.submitted {
                    host.apply_quick_settings();
                }
            });

            let allow_lan = host.settings.allow_lan;
            swift_form_row(
                ui,
                w,
                tr("Allow LAN Connections"),
                Some(tr(
                    "Share local mixed proxy port with phones and other LAN devices",
                )),
                true,
                theme,
                |ui| {
                    if swift_toggle(ui, "set_allow_lan", allow_lan, true, theme) {
                        host.settings.allow_lan = !allow_lan;
                        host.save_settings();
                        if host.is_core_running() {
                            host.apply_quick_settings();
                        }
                    }
                },
            );

            let auto_close = host.settings.auto_close_old_connections;
            swift_form_row(
                ui,
                w,
                tr("Auto-close Old Connections on Switch"),
                Some(tr(
                    "Close existing sockets in the group immediately when selecting a new node",
                )),
                true,
                theme,
                |ui| {
                    if swift_toggle(ui, "set_auto_close_conn", auto_close, true, theme) {
                        host.settings.auto_close_old_connections = !auto_close;
                        host.save_settings();
                    }
                },
            );

            swift_form_row(
                ui,
                w,
                tr("System Proxy Bypass List"),
                Some(tr(
                    "Semicolon-separated domains and subnets that bypass system proxy directly",
                )),
                true,
                theme,
                |ui| {
                    let dirty = host.bypass_draft.trim() != host.settings.system_proxy_bypass.trim();
                    if dirty
                        && swift_button(
                            ui,
                            tr("Save & Apply"),
                            SwiftButtonStyle::Prominent,
                            None,
                            92.0,
                            true,
                            theme,
                        )
                    {
                        host.apply_bypass_settings();
                    }
                    if swift_button(
                        ui,
                        tr("Restore Default"),
                        SwiftButtonStyle::Bordered,
                        None,
                        82.0,
                        true,
                        theme,
                    ) {
                        host.reset_bypass_settings();
                    }
                    let field_w = if dirty { 166.0 } else { 224.0 };
                    let out = swift_text_field(
                        ui,
                        "set_bypass_list",
                        &mut host.bypass_draft,
                        "localhost;127.*;192.168.*;<local>",
                        field_w,
                        false,
                        theme,
                    );
                    if out.submitted {
                        host.apply_bypass_settings();
                    }
                },
            );

            swift_form_row(
                ui,
                w,
                tr("Latency Test URL"),
                None,
                true,
                theme,
                |ui| {
                    let dirty =
                        host.latency_url_draft.trim() != host.settings.latency_test_url.trim();
                    if dirty
                        && swift_button(
                            ui,
                            tr("Save & Apply"),
                            SwiftButtonStyle::Prominent,
                            None,
                            96.0,
                            true,
                            theme,
                        )
                    {
                        host.apply_quick_settings();
                    }
                    let field_w = if dirty { 188.0 } else { 256.0 };
                    let out = swift_text_field(
                        ui,
                        "set_lat_url",
                        &mut host.latency_url_draft,
                        "https://www.gstatic.com/generate_204",
                        field_w,
                        false,
                        theme,
                    );
                    if out.submitted {
                        host.apply_quick_settings();
                    }
                },
            );

            let core_sub = match &host.core_probe {
                Some(probe) if probe.is_bundled => {
                    format!("{} · {}", probe.version, tr("Built-in Kernel"))
                }
                Some(probe) => format!("{} · {}", probe.version, probe.path.display()),
                None => tr("Built-in Kernel").to_owned(),
            };
            let has_custom_override = host.settings.core_path.is_some();
            swift_form_row(
                ui,
                w,
                tr("Kernel Binary"),
                Some(&core_sub),
                true,
                theme,
                |ui| {
                    if swift_button(
                        ui,
                        tr("Replace mihomo.exe..."),
                        SwiftButtonStyle::Bordered,
                        Some(SfIcon::Folder),
                        144.0,
                        true,
                        theme,
                    ) {
                        trigger_async_file_pick(ui.ctx(), FilePickTarget::CoreExe);
                    }
                    if has_custom_override
                        && swift_button(
                            ui,
                            tr("Restore Built-in"),
                            SwiftButtonStyle::Bordered,
                            None,
                            108.0,
                            true,
                            theme,
                        )
                    {
                        host.reset_to_bundled_core();
                    }
                },
            );

            let svc_running =
                host.service_mode_active || host.tun_service_status == TunServiceStatus::Running;
            let svc_installed = svc_running || host.tun_service_status == TunServiceStatus::Stopped;
            let svc_sub = if svc_running {
                tr("Service running · Toggle TUN seamlessly without UAC prompts")
            } else {
                tr("Install background Windows Service to toggle TUN without UAC prompts")
            };
            swift_form_row(
                ui,
                w,
                tr("TUN Service Mode"),
                Some(svc_sub),
                true,
                theme,
                |ui| {
                    if svc_installed {
                        if swift_button(
                            ui,
                            tr("Uninstall Service"),
                            SwiftButtonStyle::Bordered,
                            None,
                            96.0,
                            true,
                            theme,
                        ) {
                            host.uninstall_tun_service_action();
                        }
                    } else if swift_button(
                        ui,
                        tr("Install Service"),
                        SwiftButtonStyle::Prominent,
                        Some(SfIcon::Shield),
                        102.0,
                        true,
                        theme,
                    ) {
                        host.install_tun_service_action();
                    }
                },
            );

            swift_form_row(
                ui,
                w,
                tr("GeoIP / GeoSite Databases"),
                Some(tr("Offline routing databases bundled for instant startup")),
                true,
                theme,
                |ui| {
                    if swift_button(
                        ui,
                        tr("Update GeoData"),
                        SwiftButtonStyle::Bordered,
                        Some(SfIcon::Refresh),
                        116.0,
                        host.busy_label.is_none(),
                        theme,
                    ) {
                        host.update_geodata_now();
                    }
                },
            );

            swift_form_row(
                ui,
                w,
                tr("Backup & Restore"),
                Some(tr(
                    "Export or restore settings, custom rules, overrides, and profiles (.zip)",
                )),
                true,
                theme,
                |ui| {
                    if swift_button(
                        ui,
                        tr("Restore Backup..."),
                        SwiftButtonStyle::Bordered,
                        None,
                        98.0,
                        true,
                        theme,
                    ) {
                        trigger_async_file_pick(ui.ctx(), FilePickTarget::ImportBackup);
                    }
                    if swift_button(
                        ui,
                        tr("Export Backup..."),
                        SwiftButtonStyle::Bordered,
                        Some(SfIcon::DocBadge),
                        108.0,
                        true,
                        theme,
                    ) {
                        trigger_async_file_pick(ui.ctx(), FilePickTarget::ExportBackup);
                    }
                },
            );

            let data_sub = if is_portable_mode() {
                format!("{} ({})", host.data_dir().display(), tr("Portable Mode"))
            } else {
                host.data_dir().display().to_string()
            };
            swift_form_row(
                ui,
                w,
                tr("Data Directory"),
                Some(&data_sub),
                false,
                theme,
                |ui| {
                    if swift_button(
                        ui,
                        tr("Open Data Folder"),
                        SwiftButtonStyle::Bordered,
                        Some(SfIcon::Folder),
                        136.0,
                        true,
                        theme,
                    ) {
                        let dir = host.data_dir().to_path_buf();
                        let _ = std::fs::create_dir_all(&dir);
                        let dir_s = dir.to_string_lossy().into_owned();
                        let _ = craft_win_shell::native_shell_execute("open", &dir_s, None, None);
                    }
                },
            );
        });

        ui.add_space(18.0);

        // 4. About ClashCraft
        swift_section_header(ui, tr("About ClashCraft"), theme);
        swift_grouped_card(ui, width, theme, |ui, w| {
            let (rect, _) = ui.allocate_exact_size(Vec2::new(w, 64.0), Sense::hover());
            let logo_r = Rect::from_center_size(
                Pos2::new(rect.min.x + 34.0, rect.center().y),
                Vec2::splat(36.0),
            );
            paint_app_logo(ui.painter(), logo_r);

            let tg = ui.painter().layout_no_wrap(
                "ClashCraft".to_owned(),
                ui_font(14.0),
                theme.label,
            );
            paint_centered_galley(
                ui.painter(),
                logo_r.max.x + 12.0,
                rect.min.y + 23.0,
                tg,
                theme.label,
            );

            let sg = ui.painter().layout_no_wrap(
                tr("Pure-Rust Mihomo Desktop Client").to_owned(),
                ui_font(11.5),
                theme.secondary_label,
            );
            paint_centered_galley(
                ui.painter(),
                logo_r.max.x + 12.0,
                rect.min.y + 42.5,
                sg,
                theme.secondary_label,
            );

            let ver_s = format!("v{}", env!("CARGO_PKG_VERSION"));
            let vg = ui
                .painter()
                .layout_no_wrap(ver_s, mono_font(12.0), theme.secondary_label);
            let pw = vg.size().x + 16.0;
            let pr = Rect::from_center_size(
                Pos2::new(rect.max.x - 16.0 - pw * 0.5, rect.center().y),
                Vec2::new(pw, 24.0),
            );
            ui.painter()
                .rect_filled(pr, CornerRadius::same(6), theme.segmented_track);
            paint_galley_in_rect(ui.painter(), pr, vg, theme.secondary_label);
        });
    });

    theme_changed
}
