//! Compact single-screen macOS Installer (`564×328`) & Uninstaller (`564×248`) (`08A/B`).

pub mod driver;
pub mod payload;

use egui::{
    Align, Color32, CornerRadius, CursorIcon, Frame, Layout, Margin, Pos2, Rect, Sense, Stroke,
    StrokeKind, Ui, UiBuilder, Vec2, ViewportCommand,
};

use crate::fonts::{paint_centered_galley, ui_font, ui_font_bold};
use crate::i18n::{tr, tr_fmt};
use crate::icons::paint_app_logo;
use crate::swift_kit::{
    SwiftButtonStyle, paint_swift_progress_bar, swift_button, swift_form_row, swift_grouped_card,
    swift_text_field, swift_toggle,
};
use crate::xcode_theme::XcodeTheme;
use driver::{InstallerSession, InstallerStage};

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum InstallerAction {
    None,
    BrowseInstallDir,
    StartInstall,
    StartUninstall,
    Retry,
    Finish { launch_app: bool },
    CloseWindow,
}

/// Renders the compact single-screen Setup / Uninstaller window.
pub fn show_installer_view(
    ui: &mut Ui,
    session: &mut InstallerSession,
    frameless: bool,
    theme: &XcodeTheme,
) -> InstallerAction {
    let mut action = InstallerAction::None;
    let full = ui.max_rect();
    ui.painter()
        .rect_filled(full, CornerRadius::ZERO, theme.window_bg);

    let is_uninstall = matches!(
        session.stage,
        InstallerStage::UninstallConfirm
            | InstallerStage::Executing {
                is_uninstall: true,
                ..
            }
            | InstallerStage::Completed {
                is_uninstall: true,
                ..
            }
            | InstallerStage::Failed {
                is_uninstall: true,
                ..
            }
    );
    let is_executing = matches!(session.stage, InstallerStage::Executing { .. });

    // 1. Top 42px frameless title bar
    let top_r = Rect::from_min_size(full.min, Vec2::new(full.width(), 42.0));
    ui.painter()
        .rect_filled(top_r, CornerRadius::ZERO, theme.toolbar_bg);
    ui.painter().line_segment(
        [
            Pos2::new(top_r.min.x, top_r.max.y - 0.5),
            Pos2::new(top_r.max.x, top_r.max.y - 0.5),
        ],
        Stroke::new(1.0, theme.hairline),
    );
    if frameless {
        let drag_r = Rect::from_min_max(top_r.min, Pos2::new(top_r.max.x - 42.0, top_r.max.y));
        let d = ui.interact(drag_r, ui.scope_id().with("setup_drag"), Sense::drag());
        if d.drag_started() {
            ui.ctx().send_viewport_cmd(ViewportCommand::StartDrag);
        }
    }

    let logo_r = Rect::from_center_size(Pos2::new(top_r.min.x + 28.0, top_r.center().y), Vec2::splat(20.0));
    paint_app_logo(ui.painter(), logo_r);
    let title = if is_uninstall {
        tr("Uninstall ClashCraft")
    } else {
        tr("Install ClashCraft")
    };
    let tg = ui
        .painter()
        .layout_no_wrap(title.to_owned(), ui_font_bold(13.5), theme.label);
    paint_centered_galley(ui.painter(), logo_r.max.x + 8.0, top_r.center().y, tg, theme.label);

    if frameless && !is_executing {
        let cls_r = Rect::from_min_size(Pos2::new(top_r.max.x - 40.0, top_r.min.y), Vec2::new(40.0, 42.0));
        let r_cls = ui
            .interact(cls_r, ui.scope_id().with("setup_cls"), Sense::click())
            .on_hover_cursor(CursorIcon::PointingHand);
        if r_cls.hovered() {
            ui.painter().rect_filled(cls_r, CornerRadius::ZERO, theme.red);
        }
        let fg = if r_cls.hovered() {
            Color32::WHITE
        } else {
            theme.secondary_label
        };
        let c = cls_r.center();
        ui.painter().line_segment(
            [Pos2::new(c.x - 4.0, c.y - 4.0), Pos2::new(c.x + 4.0, c.y + 4.0)],
            Stroke::new(1.15, fg),
        );
        ui.painter().line_segment(
            [Pos2::new(c.x + 4.0, c.y - 4.0), Pos2::new(c.x - 4.0, c.y + 4.0)],
            Stroke::new(1.15, fg),
        );
        if r_cls.clicked() {
            action = InstallerAction::CloseWindow;
        }
    }

    // 2. Body
    let body_r = Rect::from_min_max(Pos2::new(full.min.x, top_r.max.y), full.max);
    let inner_w = (body_r.width() - 48.0).max(240.0);
    let stage = session.stage.clone();

    ui.scope_builder(UiBuilder::new().max_rect(body_r), |ui| {
        Frame::NONE.inner_margin(Margin::symmetric(24, 20)).show(ui, |ui| {
            ui.set_width(inner_w);
            ui.spacing_mut().item_spacing.y = 0.0;

            match stage {
                InstallerStage::Ready => {
                    // Path row
                    ui.horizontal(|ui| {
                        ui.spacing_mut().item_spacing.x = 8.0;
                        let btn_w = 72.0;
                        let fw = (inner_w - btn_w - 8.0).max(160.0);
                        swift_text_field(
                            ui,
                            "setup_dir",
                            &mut session.install_dir_input,
                            "",
                            fw,
                            session.payload_source.is_err(),
                            theme,
                        );
                        if swift_button(
                            ui,
                            tr("Browse..."),
                            SwiftButtonStyle::Bordered,
                            None,
                            btn_w,
                            !session.browse_pending,
                            theme,
                        ) {
                            action = InstallerAction::BrowseInstallDir;
                        }
                    });

                    ui.add_space(16.0);

                    // 3-row grouped options card
                    swift_grouped_card(ui, inner_w, theme, |ui, w| {
                        let auto = session.launch_at_signin;
                        swift_form_row(ui, w, tr("Launch at Login"), None, true, theme, |ui| {
                            if swift_toggle(ui, "st_auto", auto, true, theme) {
                                session.launch_at_signin = !auto;
                            }
                        });
                        let svc = session.install_tun_service;
                        swift_form_row(ui, w, tr("TUN Service"), None, true, theme, |ui| {
                            if swift_toggle(ui, "st_svc", svc, true, theme) {
                                session.install_tun_service = !svc;
                            }
                        });
                        let sch = session.register_clash_scheme;
                        swift_form_row(ui, w, tr("Associate clash:// links"), None, false, theme, |ui| {
                            if swift_toggle(ui, "st_sch", sch, true, theme) {
                                session.register_clash_scheme = !sch;
                            }
                        });
                    });

                    if let Err(ref err) = session.payload_source {
                        ui.add_space(10.0);
                        ui.label(egui::RichText::new(err).font(ui_font(11.5)).color(theme.danger_text));
                    }
                }
                InstallerStage::UninstallConfirm => {
                    ui.label(
                        egui::RichText::new(tr("ClashCraft and its system service will be removed."))
                            .font(ui_font(13.0))
                            .color(theme.label),
                    );
                    ui.add_space(16.0);
                    let keep_data = !session.remove_user_data;
                    swift_grouped_card(ui, inner_w, theme, |ui, w| {
                        swift_form_row(
                            ui,
                            w,
                            tr("Keep subscriptions and settings"),
                            None,
                            false,
                            theme,
                            |ui| {
                                if swift_toggle(ui, "un_keep", keep_data, true, theme) {
                                    session.remove_user_data = keep_data;
                                }
                            },
                        );
                    });
                }
                InstallerStage::Executing {
                    phase_key,
                    progress,
                    ..
                } => {
                    ui.add_space(36.0);
                    ui.label(
                        egui::RichText::new(tr(phase_key))
                            .font(ui_font(13.0))
                            .color(theme.label),
                    );
                    ui.add_space(14.0);
                    let (br, _) = ui.allocate_exact_size(Vec2::new(inner_w, 6.0), Sense::hover());
                    paint_swift_progress_bar(ui, ui.painter(), br, Some(progress), theme);
                }
                InstallerStage::Completed { is_uninstall, .. } => {
                    ui.add_space(36.0);
                    let msg = if is_uninstall {
                        tr("ClashCraft has been uninstalled.")
                    } else {
                        tr("ClashCraft is ready to use.")
                    };
                    ui.label(egui::RichText::new(msg).font(ui_font(14.0)).color(theme.label));
                }
                InstallerStage::Failed { ref message, .. } => {
                    ui.add_space(24.0);
                    ui.label(
                        egui::RichText::new(message)
                            .font(ui_font(12.5))
                            .color(theme.danger_text),
                    );
                }
            }
        });
    });

    // 3. Bottom action bar
    let foot_r = Rect::from_min_max(
        Pos2::new(full.min.x + 24.0, full.max.y - 52.0),
        Pos2::new(full.max.x - 24.0, full.max.y - 16.0),
    );
    ui.scope_builder(UiBuilder::new().max_rect(foot_r), |ui| {
        ui.horizontal_centered(|ui| {
            if matches!(session.stage, InstallerStage::Ready) {
                let mb = 58_u64;
                ui.label(
                    egui::RichText::new(tr_fmt("About {mb} MB", &[("mb", &mb)]))
                        .font(ui_font(12.0))
                        .color(theme.tertiary_label),
                );
            }
            ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                ui.spacing_mut().item_spacing.x = 8.0;
                match session.stage {
                    InstallerStage::Ready => {
                        let ok = session.payload_source.is_ok();
                        if swift_button(ui, tr("Install"), SwiftButtonStyle::Prominent, None, 68.0, ok, theme) {
                            action = InstallerAction::StartInstall;
                        }
                        if swift_button(ui, tr("Cancel"), SwiftButtonStyle::Bordered, None, 64.0, true, theme) {
                            action = InstallerAction::CloseWindow;
                        }
                    }
                    InstallerStage::UninstallConfirm => {
                        if swift_button(ui, tr("Uninstall"), SwiftButtonStyle::Destructive, None, 68.0, true, theme) {
                            action = InstallerAction::StartUninstall;
                        }
                        if swift_button(ui, tr("Cancel"), SwiftButtonStyle::Bordered, None, 64.0, true, theme) {
                            action = InstallerAction::CloseWindow;
                        }
                    }
                    InstallerStage::Executing { .. } => {}
                    InstallerStage::Completed { is_uninstall, .. } => {
                        if is_uninstall {
                            if swift_button(ui, tr("Done"), SwiftButtonStyle::Prominent, None, 68.0, true, theme) {
                                action = InstallerAction::Finish { launch_app: false };
                            }
                        } else {
                            if swift_button(ui, tr("Launch"), SwiftButtonStyle::Prominent, None, 72.0, true, theme) {
                                action = InstallerAction::Finish { launch_app: true };
                            }
                            if swift_button(ui, tr("Close"), SwiftButtonStyle::Bordered, None, 64.0, true, theme) {
                                action = InstallerAction::Finish { launch_app: false };
                            }
                        }
                    }
                    InstallerStage::Failed { .. } => {
                        if swift_button(ui, tr("Retry"), SwiftButtonStyle::Prominent, None, 68.0, true, theme) {
                            action = InstallerAction::Retry;
                        }
                        if swift_button(ui, tr("Close"), SwiftButtonStyle::Bordered, None, 64.0, true, theme) {
                            action = InstallerAction::CloseWindow;
                        }
                    }
                }
            });
        });
    });

    if frameless {
        ui.painter().rect_stroke(
            full,
            CornerRadius::ZERO,
            Stroke::new(1.0, theme.hairline),
            StrokeKind::Inside,
        );
    }

    action
}
