//! Minimalist `Settings` view (`07A/B`):
//! Centered `560px` single-column stack of 3 grouped cards (`General / Network / Data`),
//! 11 single-line rows total, zero gray helper subtitles — fits cleanly on one screen.

use std::time::UNIX_EPOCH;

use clashcraft_core::validate_latency_test_url;
use clashcraft_tray::TunServiceStatus;
use egui::{Align, Frame, Layout, Margin, ScrollArea, Ui, Vec2};

use crate::fonts::{mono_font, ui_font};
use crate::i18n::{set_language_code, tr};
use crate::session::{AppUpdateState, ClashPanelHost};
use crate::swift_kit::{
    SwiftButtonStyle, paint_swift_progress_bar, paint_swift_spinner, swift_button, swift_form_row,
    swift_grouped_card, swift_popup_picker, swift_section_header, swift_segmented,
    swift_text_field, swift_toggle,
};
use crate::views::{FilePickTarget, open_folder_in_explorer, trigger_async_file_pick};
use crate::xcode_theme::XcodeTheme;

const CONTENT_W: f32 = 560.0;

/// Renders the minimalist `Settings` page. Returns `true` when the appearance theme changed.
pub fn show_settings_view(ui: &mut Ui, host: &mut ClashPanelHost, theme: &XcodeTheme) -> bool {
    let mut theme_changed = false;
    let avail = ui.available_size();
    let card_w = CONTENT_W.min((avail.x - 40.0).max(320.0));
    let side_pad = ((avail.x - card_w) * 0.5).max(20.0);

    ScrollArea::vertical()
        .id_salt("cc_settings_scroll")
        .auto_shrink([false, false])
        .show(ui, |ui| {
            ui.add_space(18.0);
            ui.horizontal(|ui| {
                ui.spacing_mut().item_spacing.x = 0.0;
                ui.add_space(side_pad);
                ui.vertical(|ui| {
                    ui.set_width(card_w);
                    ui.spacing_mut().item_spacing.y = 0.0;

                    // 1. General (4 rows)
                    swift_section_header(ui, tr("General"), theme);
                    swift_grouped_card(ui, card_w, theme, |ui, w| {
                        // Appearance
                        let app_modes = [tr("Follow System"), tr("Light"), tr("Dark")];
                        let cur_app = match host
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
                        swift_form_row(ui, w, tr("Appearance"), None, true, theme, |ui| {
                            if let Some(p) =
                                swift_segmented(ui, "set_app_seg", &app_modes, cur_app, 58.0, theme)
                            {
                                host.settings.appearance_mode = match p {
                                    1 => "light".to_owned(),
                                    2 => "dark".to_owned(),
                                    _ => "system".to_owned(),
                                };
                                host.save_settings();
                                theme_changed = true;
                            }
                        });

                        // Language
                        let lang_opts = [tr("Follow System"), "简体中文", "English"];
                        let cur_lang = match host
                            .settings
                            .language
                            .trim()
                            .to_ascii_lowercase()
                            .as_str()
                        {
                            "zh" | "zh-cn" | "zh-hans" => 1,
                            "en" | "en-us" => 2,
                            _ => 0,
                        };
                        swift_form_row(ui, w, tr("Language"), None, true, theme, |ui| {
                            if let Some(p) = swift_popup_picker(
                                ui,
                                "set_lang_pick",
                                136.0,
                                &lang_opts,
                                cur_lang,
                                theme,
                            ) {
                                let code = match p {
                                    1 => "zh",
                                    2 => "en",
                                    _ => "system",
                                };
                                host.settings.language = code.to_owned();
                                set_language_code(code);
                                host.save_settings();
                            }
                        });

                        // Launch at Login
                        let autostart = host.settings.autostart;
                        swift_form_row(ui, w, tr("Launch at Login"), None, true, theme, |ui| {
                            if swift_toggle(ui, "set_autostart", autostart, !host.is_isolated(), theme) {
                                let next = !autostart;
                                host.settings.autostart = next;
                                if let Ok(exe) = std::env::current_exe() {
                                    let _ = clashcraft_tray::set_autostart_enabled(
                                        &exe,
                                        next,
                                        host.settings.silent_start,
                                    );
                                }
                                host.save_settings();
                            }
                        });

                        // Close to Tray
                        let close_tray = host.settings.close_to_tray;
                        swift_form_row(ui, w, tr("Close to Tray"), None, false, theme, |ui| {
                            if swift_toggle(ui, "set_close_tray", close_tray, true, theme) {
                                host.settings.close_to_tray = !close_tray;
                                host.save_settings();
                            }
                        });
                    });

                    ui.add_space(16.0);

                    // 2. Network (4 rows)
                    swift_section_header(ui, tr("Network"), theme);
                    swift_grouped_card(ui, card_w, theme, |ui, w| {
                        // Mixed Port
                        let port_valid = host
                            .port_draft
                            .trim()
                            .parse::<u16>()
                            .is_ok_and(|p| p >= 1024);
                        swift_form_row(ui, w, tr("Mixed Port"), None, true, theme, |ui| {
                            let out = swift_text_field(
                                ui,
                                "set_mixed_port",
                                &mut host.port_draft,
                                "7897",
                                92.0,
                                !port_valid,
                                theme,
                            );
                            if (out.submitted || out.lost_focus)
                                && let Ok(p) = host.port_draft.trim().parse::<u16>()
                                && p >= 1024
                                && p != host.settings.mixed_port
                            {
                                host.apply_quick_settings();
                            }
                        });

                        // Allow LAN
                        let lan = host.settings.allow_lan;
                        swift_form_row(ui, w, tr("Allow LAN"), None, true, theme, |ui| {
                            if swift_toggle(ui, "set_allow_lan", lan, true, theme) {
                                host.settings.allow_lan = !lan;
                                host.apply_quick_settings();
                            }
                        });

                        // Unified Delay
                        let unified = host.settings.unified_delay;
                        swift_form_row(ui, w, tr("Unified Delay"), None, true, theme, |ui| {
                            if swift_toggle(ui, "set_unified_delay", unified, true, theme) {
                                host.settings.unified_delay = !unified;
                                host.apply_quick_settings();
                            }
                        });

                        // Latency Test URL
                        let url_valid = validate_latency_test_url(&host.latency_url_draft).is_ok();
                        swift_form_row(ui, w, tr("Latency Test URL"), None, true, theme, |ui| {
                            let out = swift_text_field(
                                ui,
                                "set_latency_url",
                                &mut host.latency_url_draft,
                                "https://www.gstatic.com/generate_204",
                                220.0,
                                !url_valid,
                                theme,
                            );
                            if (out.submitted || out.lost_focus)
                                && let Ok(valid) = validate_latency_test_url(&host.latency_url_draft)
                                && valid != host.settings.latency_test_url
                            {
                                host.apply_quick_settings();
                            }
                        });

                        // TUN Stack
                        let stacks = ["Mixed", "System", "gVisor"];
                        let cur_stack = match host
                            .settings
                            .tun_stack
                            .trim()
                            .to_ascii_lowercase()
                            .as_str()
                        {
                            "system" => 1,
                            "gvisor" => 2,
                            _ => 0,
                        };
                        swift_form_row(ui, w, tr("TUN Stack"), None, true, theme, |ui| {
                            if let Some(p) =
                                swift_segmented(ui, "set_tun_stack", &stacks, cur_stack, 58.0, theme)
                            {
                                host.settings.tun_stack = match p {
                                    1 => "system".to_owned(),
                                    2 => "gvisor".to_owned(),
                                    _ => "mixed".to_owned(),
                                };
                                host.save_settings();
                            }
                        });

                        // Service Mode
                        let installed = matches!(
                            host.tun_service_status,
                            TunServiceStatus::Running | TunServiceStatus::Stopped
                        );
                        swift_form_row(ui, w, tr("Service Mode"), None, false, theme, |ui| {
                            let btn_lbl = if installed {
                                tr("Uninstall")
                            } else {
                                tr("Install")
                            };
                            if swift_button(
                                ui,
                                btn_lbl,
                                SwiftButtonStyle::Bordered,
                                None,
                                52.0,
                                !host.is_isolated(),
                                theme,
                            ) {
                                if installed {
                                    host.uninstall_tun_service_action();
                                } else {
                                    host.install_tun_service_action();
                                }
                            }
                            let (st_txt, st_col) = if installed {
                                (tr("Installed"), theme.ok_text)
                            } else {
                                (tr("Not Installed"), theme.tertiary_label)
                            };
                            ui.label(egui::RichText::new(st_txt).font(ui_font(12.0)).color(st_col));
                        });
                    });

                    ui.add_space(16.0);

                    // 3. Data (3 rows)
                    swift_section_header(ui, tr("Data"), theme);
                    swift_grouped_card(ui, card_w, theme, |ui, w| {
                        // Geo Database
                        let geo_date = geo_database_month_label(host);
                        let busy = host.busy_label.is_some();
                        swift_form_row(ui, w, tr("Geo Database"), None, true, theme, |ui| {
                            if swift_button(
                                ui,
                                tr("Update"),
                                SwiftButtonStyle::Bordered,
                                None,
                                52.0,
                                !busy && !host.is_isolated(),
                                theme,
                            ) {
                                host.update_geodata_now();
                            }
                            if let Some(ref dt) = geo_date {
                                ui.label(
                                    egui::RichText::new(dt)
                                        .font(ui_font(12.0))
                                        .color(theme.tertiary_label),
                                );
                            }
                        });

                        // Config Folder
                        swift_form_row(ui, w, tr("Config Folder"), None, true, theme, |ui| {
                            if swift_button(
                                ui,
                                tr("Open"),
                                SwiftButtonStyle::Bordered,
                                None,
                                52.0,
                                true,
                                theme,
                            ) {
                                open_folder_in_explorer(host.data_dir());
                            }
                        });

                        // Backup & Restore
                        swift_form_row(ui, w, tr("Backup & Restore"), None, false, theme, |ui| {
                            if swift_button(
                                ui,
                                tr("Restore..."),
                                SwiftButtonStyle::Bordered,
                                None,
                                58.0,
                                !host.is_isolated(),
                                theme,
                            ) {
                                trigger_async_file_pick(ui.ctx(), FilePickTarget::ImportBackup);
                            }
                            if swift_button(
                                ui,
                                tr("Export..."),
                                SwiftButtonStyle::Bordered,
                                None,
                                58.0,
                                !host.is_isolated(),
                                theme,
                            ) {
                                trigger_async_file_pick(ui.ctx(), FilePickTarget::ExportBackup);
                            }
                        });
                    });

                    ui.add_space(16.0);

                    // 4. About & Software Update
                    swift_section_header(ui, tr("About"), theme);
                    swift_grouped_card(ui, card_w, theme, |ui, w| {
                        render_update_row(ui, w, host, theme);
                    });

                    let _ = (Align::Center, Layout::default(), Vec2::ZERO, Frame::NONE, Margin::ZERO);
                });
            });
            ui.add_space(20.0);
        });

    theme_changed
}

fn render_update_row(ui: &mut egui::Ui, w: f32, host: &mut ClashPanelHost, theme: &XcodeTheme) {
    let state = host.update_state.clone();
    let ver_label = format!("ClashCraft v{}", env!("CARGO_PKG_VERSION"));
    let mut do_check = false;
    let mut do_download = false;
    let mut do_cancel = false;
    let mut do_install = false;

    swift_form_row(ui, w, &ver_label, None, false, theme, |ui| match &state {
        AppUpdateState::Idle | AppUpdateState::UpToDate | AppUpdateState::Error(_) => {
            if swift_button(
                ui,
                tr("Check for Updates"),
                SwiftButtonStyle::Bordered,
                None,
                76.0,
                !host.is_isolated(),
                theme,
            ) {
                do_check = true;
            }
            if matches!(state, AppUpdateState::UpToDate) {
                ui.label(
                    egui::RichText::new(tr("Up to date"))
                        .font(ui_font(12.0))
                        .color(theme.ok_text),
                );
            } else if matches!(state, AppUpdateState::Error(_)) {
                ui.label(
                    egui::RichText::new(tr("Check failed"))
                        .font(ui_font(12.0))
                        .color(theme.danger_text),
                );
            }
        }
        AppUpdateState::Checking => {
            let (sr, _) = ui.allocate_exact_size(Vec2::splat(16.0), egui::Sense::hover());
            paint_swift_spinner(ui, ui.painter(), sr.center(), 5.5, theme.accent);
            ui.label(
                egui::RichText::new(tr("Checking updates..."))
                    .font(ui_font(12.0))
                    .color(theme.secondary_label),
            );
        }
        AppUpdateState::Available(info) => {
            if swift_button(
                ui,
                tr("Download Update"),
                SwiftButtonStyle::Prominent,
                None,
                82.0,
                !host.is_isolated(),
                theme,
            ) {
                do_download = true;
            }
            ui.label(
                egui::RichText::new(format!("v{}", info.version))
                    .font(mono_font(12.0))
                    .color(theme.accent),
            );
        }
        AppUpdateState::Downloading {
            downloaded, total, ..
        } => {
            if swift_button(
                ui,
                tr("Cancel"),
                SwiftButtonStyle::Bordered,
                None,
                54.0,
                true,
                theme,
            ) {
                do_cancel = true;
            }
            let frac = if *total > 0 {
                (*downloaded as f32 / *total as f32).clamp(0.0, 1.0)
            } else {
                0.0
            };
            let pct = (frac * 100.0).round() as u32;
            ui.label(
                egui::RichText::new(format!("{pct}%"))
                    .font(mono_font(12.0))
                    .color(theme.secondary_label),
            );
            let (bar_r, _) = ui.allocate_exact_size(Vec2::new(72.0, 4.0), egui::Sense::hover());
            paint_swift_progress_bar(ui, ui.painter(), bar_r, Some(frac), theme);
        }
        AppUpdateState::ReadyToInstall { info, .. } => {
            if swift_button(
                ui,
                tr("Install Now"),
                SwiftButtonStyle::Prominent,
                None,
                78.0,
                !host.is_isolated(),
                theme,
            ) {
                do_install = true;
            }
            ui.label(
                egui::RichText::new(format!("v{} · {}", info.version, tr("Update ready")))
                    .font(ui_font(12.0))
                    .color(theme.ok_text),
            );
        }
    });

    if do_check {
        host.check_for_updates(false);
    } else if do_download {
        host.download_available_update();
    } else if do_cancel {
        host.cancel_update_download();
    } else if do_install {
        host.install_downloaded_update();
    }
}

fn geo_database_month_label(host: &ClashPanelHost) -> Option<String> {
    let p = host.data_dir().join("geoip.metadb");
    let meta = std::fs::metadata(p).ok()?;
    let mtime = meta.modified().ok()?;
    let secs = mtime.duration_since(UNIX_EPOCH).ok()?.as_secs() as i64;
    let (y, m, _, _, _) = craft_win_shell::native_local_time_from_unix(secs)?;
    Some(format!("{y:04}-{m:02}"))
}
