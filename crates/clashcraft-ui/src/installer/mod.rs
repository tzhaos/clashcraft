//! macOS Setup Assistant / SwiftUI-styled installer & uninstaller view for `ClashCraft-Setup.exe`.

pub mod driver;
pub mod payload;

use egui::{
    Align, Color32, CornerRadius, CursorIcon, Frame, Layout, Margin, Pos2, Rect, Sense, Stroke,
    StrokeKind, Ui, UiBuilder, Vec2, ViewportCommand,
};

use crate::fonts::{mono_font, paint_centered_galley, paint_galley_in_rect, ui_font};
use crate::i18n::{tr, tr_fmt};
use crate::icons::{SfIcon, paint_app_logo, paint_sf_icon};
use crate::swift_kit::{
    SwiftButtonSpec, SwiftButtonStyle, paint_swift_progress_bar, swift_button, swift_button_spec,
    swift_form_row, swift_grouped_card, swift_text_field, swift_toggle,
};
use crate::xcode_theme::{XcodeTheme, alpha_tint};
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

/// Renders the `780×490` SwiftUI Setup Assistant surface inside `ui`.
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

    let is_executing = matches!(session.stage, InstallerStage::Executing { .. });

    // 1. Top frameless Setup Assistant bar (`42px`)
    let top_r = Rect::from_min_size(full.min, Vec2::new(full.width(), 42.0));
    if frameless {
        let drag_zone = Rect::from_min_max(
            top_r.min,
            Pos2::new((top_r.max.x - 84.0).max(top_r.min.x + 100.0), top_r.max.y),
        );
        let dresp = ui.interact(
            drag_zone,
            ui.scope_id().with("setup_top_drag"),
            Sense::click_and_drag(),
        );
        if dresp.drag_started() {
            ui.ctx().send_viewport_cmd(ViewportCommand::StartDrag);
        }

        let min_r = Rect::from_center_size(
            Pos2::new(top_r.max.x - 54.0, top_r.center().y),
            Vec2::new(30.0, 26.0),
        );
        let mresp = ui
            .interact(min_r, ui.scope_id().with("setup_min_btn"), Sense::click())
            .on_hover_cursor(CursorIcon::PointingHand);
        if mresp.hovered() {
            ui.painter()
                .rect_filled(min_r, CornerRadius::same(6), theme.hover_bg);
        }
        ui.painter().line_segment(
            [
                Pos2::new(min_r.center().x - 5.0, min_r.center().y),
                Pos2::new(min_r.center().x + 5.0, min_r.center().y),
            ],
            Stroke::new(1.3, theme.secondary_label),
        );
        if mresp.clicked() {
            ui.ctx().send_viewport_cmd(ViewportCommand::Minimized(true));
        }

        let cls_r = Rect::from_center_size(
            Pos2::new(top_r.max.x - 22.0, top_r.center().y),
            Vec2::new(30.0, 26.0),
        );
        let cresp = ui.interact(
            cls_r,
            ui.scope_id().with("setup_cls_btn"),
            if is_executing {
                Sense::hover()
            } else {
                Sense::click()
            },
        );
        if !is_executing && cresp.hovered() {
            ui.painter()
                .rect_filled(cls_r, CornerRadius::same(6), theme.red);
        }
        let xcol = if !is_executing && cresp.hovered() {
            Color32::WHITE
        } else if is_executing {
            theme.tertiary_label
        } else {
            theme.secondary_label
        };
        let c = cls_r.center();
        ui.painter().line_segment(
            [Pos2::new(c.x - 4.2, c.y - 4.2), Pos2::new(c.x + 4.2, c.y + 4.2)],
            Stroke::new(1.3, xcol),
        );
        ui.painter().line_segment(
            [Pos2::new(c.x + 4.2, c.y - 4.2), Pos2::new(c.x - 4.2, c.y + 4.2)],
            Stroke::new(1.3, xcol),
        );
        if !is_executing && cresp.clicked() {
            action = InstallerAction::CloseWindow;
        }
    }

    // 2. Hero emblem + Title + Subtitle
    let hero_cy = top_r.max.y + 46.0;
    let logo_r = Rect::from_center_size(Pos2::new(full.center().x, hero_cy - 12.0), Vec2::splat(56.0));
    paint_app_logo(ui.painter(), logo_r);

    let is_update = session.detected.is_some() && matches!(session.stage, InstallerStage::Ready);
    let title_str = match &session.stage {
        InstallerStage::Ready => {
            if is_update {
                tr("Update ClashCraft")
            } else {
                tr("Install ClashCraft")
            }
        }
        InstallerStage::UninstallConfirm => tr("Uninstall ClashCraft"),
        InstallerStage::Executing { is_uninstall, .. } => {
            if *is_uninstall {
                tr("Uninstalling ClashCraft...")
            } else {
                tr("Installing ClashCraft...")
            }
        }
        InstallerStage::Completed { is_uninstall, .. } => {
            if *is_uninstall {
                tr("Uninstallation Complete")
            } else {
                tr("Installation Complete")
            }
        }
        InstallerStage::Failed { is_uninstall, .. } => {
            if *is_uninstall {
                tr("Uninstallation Failed")
            } else {
                tr("Installation Failed")
            }
        }
    };
    let tg = ui
        .painter()
        .layout_no_wrap(title_str.to_owned(), ui_font(19.0), theme.label);
    paint_centered_galley(
        ui.painter(),
        full.center().x - tg.size().x * 0.5,
        logo_r.max.y + 20.0,
        tg,
        theme.label,
    );

    let sub_str = if let Some(ref det) = session.detected
        && matches!(
            session.stage,
            InstallerStage::Ready | InstallerStage::UninstallConfirm
        ) {
        tr_fmt("Detected installed version {ver}", &[("ver", &det.display_version)])
    } else {
        format!(
            "{} · v{}",
            tr("Pure-Rust Mihomo Desktop Client"),
            env!("CARGO_PKG_VERSION")
        )
    };
    let sg = ui
        .painter()
        .layout_no_wrap(sub_str, ui_font(12.0), theme.secondary_label);
    paint_centered_galley(
        ui.painter(),
        full.center().x - sg.size().x * 0.5,
        logo_r.max.y + 42.0,
        sg,
        theme.secondary_label,
    );

    // 3. Center SwiftUI Grouped Form Body
    let card_w = (full.width() - 96.0).clamp(360.0, 660.0);
    let body_top = logo_r.max.y + 68.0;
    let footer_h = 64.0;
    let body_rect = Rect::from_min_max(
        Pos2::new(full.center().x - card_w * 0.5, body_top),
        Pos2::new(full.center().x + card_w * 0.5, full.max.y - footer_h - 10.0),
    );

    ui.scope_builder(UiBuilder::new().max_rect(body_rect), |ui| {
        match session.stage.clone() {
            InstallerStage::Ready => {
                swift_grouped_card(ui, card_w, theme, |ui, w| {
                    swift_form_row(ui, w, tr("Install Location"), None, true, theme, |ui| {
                        if swift_button(
                            ui,
                            tr("Browse..."),
                            SwiftButtonStyle::Bordered,
                            Some(SfIcon::Folder),
                            88.0,
                            !session.browse_pending,
                            theme,
                        ) {
                            action = InstallerAction::BrowseInstallDir;
                        }
                        let _ = swift_text_field(
                            ui,
                            "setup_dir_input",
                            &mut session.install_dir_input,
                            r"C:\Users\...\AppData\Local\Programs\ClashCraft",
                            356.0,
                            false,
                            theme,
                        );
                    });

                    let desk = session.create_desktop_shortcut;
                    swift_form_row(
                        ui,
                        w,
                        tr("Create Desktop Shortcut"),
                        None,
                        true,
                        theme,
                        |ui| {
                            if swift_toggle(ui, "setup_desk_sw", desk, true, theme) {
                                session.create_desktop_shortcut = !desk;
                            }
                        },
                    );

                    let signin = session.launch_at_signin;
                    swift_form_row(
                        ui,
                        w,
                        tr("Launch ClashCraft at Sign-in"),
                        None,
                        false,
                        theme,
                        |ui| {
                            if swift_toggle(ui, "setup_signin_sw", signin, true, theme) {
                                session.launch_at_signin = !signin;
                            }
                        },
                    );
                });
            }
            InstallerStage::UninstallConfirm => {
                swift_grouped_card(ui, card_w, theme, |ui, w| {
                    let rm_data = session.remove_user_data;
                    swift_form_row(
                        ui,
                        w,
                        tr("Remove saved profiles, Mihomo core, and local settings"),
                        None,
                        false,
                        theme,
                        |ui| {
                            if swift_toggle(ui, "setup_rm_data_sw", rm_data, true, theme) {
                                session.remove_user_data = !rm_data;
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
                Frame::NONE
                    .fill(theme.card_bg)
                    .stroke(Stroke::new(1.0, theme.card_border))
                    .corner_radius(CornerRadius::same(10))
                    .inner_margin(Margin::symmetric(24, 28))
                    .show(ui, |ui| {
                        let iw = card_w - 48.0;
                        ui.set_width(iw);
                        ui.horizontal(|ui| {
                            ui.label(
                                egui::RichText::new(tr(phase_key))
                                    .font(ui_font(13.0))
                                    .color(theme.label),
                            );
                            ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                                let pct = format!("{:.0}%", (progress * 100.0).clamp(0.0, 100.0));
                                ui.label(
                                    egui::RichText::new(pct)
                                        .font(mono_font(12.0))
                                        .color(theme.secondary_label),
                                );
                            });
                        });
                        ui.add_space(12.0);
                        let (bar_r, _) =
                            ui.allocate_exact_size(Vec2::new(iw, 8.0), Sense::hover());
                        paint_swift_progress_bar(ui, ui.painter(), bar_r, Some(progress), theme);
                    });
            }
            InstallerStage::Completed { is_uninstall, .. } => {
                swift_grouped_card(ui, card_w, theme, |ui, w| {
                    let (r, _) = ui.allocate_exact_size(Vec2::new(w, 64.0), Sense::hover());
                    let badge = Rect::from_center_size(
                        Pos2::new(r.min.x + 32.0, r.center().y),
                        Vec2::splat(30.0),
                    );
                    ui.painter().rect_filled(
                        badge,
                        CornerRadius::same(15),
                        alpha_tint(theme.green, 34),
                    );
                    paint_sf_icon(ui.painter(), badge.shrink(7.0), SfIcon::Checkmark, theme.green);

                    let msg = if is_uninstall {
                        tr("ClashCraft has been removed from your computer.")
                    } else {
                        tr("ClashCraft is ready to use.")
                    };
                    let mg = ui
                        .painter()
                        .layout_no_wrap(msg.to_owned(), ui_font(13.5), theme.label);
                    paint_centered_galley(
                        ui.painter(),
                        badge.max.x + 12.0,
                        r.center().y,
                        mg,
                        theme.label,
                    );

                    if !is_uninstall {
                        ui.painter().line_segment(
                            [
                                Pos2::new(r.min.x + 16.0, r.max.y - 0.5),
                                Pos2::new(r.max.x, r.max.y - 0.5),
                            ],
                            Stroke::new(1.0, theme.hairline),
                        );
                        let launch = session.launch_on_finish;
                        swift_form_row(
                            ui,
                            w,
                            tr("Launch ClashCraft"),
                            None,
                            false,
                            theme,
                            |ui| {
                                if swift_toggle(ui, "setup_launch_fin", launch, true, theme) {
                                    session.launch_on_finish = !launch;
                                }
                            },
                        );
                    }
                });
            }
            InstallerStage::Failed { message, .. } => {
                Frame::NONE
                    .fill(theme.card_bg)
                    .stroke(Stroke::new(1.0, alpha_tint(theme.red, 110)))
                    .corner_radius(CornerRadius::same(10))
                    .inner_margin(Margin::same(18))
                    .show(ui, |ui| {
                        ui.set_width(card_w - 36.0);
                        ui.label(
                            egui::RichText::new(message)
                                .font(ui_font(12.5))
                                .color(theme.red),
                        );
                    });
            }
        }
    });

    // 4. Bottom Setup Assistant footer bar (`64px`)
    let foot_top = full.max.y - footer_h;
    ui.painter().line_segment(
        [
            Pos2::new(full.min.x, foot_top),
            Pos2::new(full.max.x, foot_top),
        ],
        Stroke::new(1.0, theme.hairline),
    );
    let foot_inner = Rect::from_min_max(
        Pos2::new(full.center().x - card_w * 0.5, foot_top),
        Pos2::new(full.center().x + card_w * 0.5, full.max.y),
    );
    ui.scope_builder(UiBuilder::new().max_rect(foot_inner), |ui| {
        ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
            ui.spacing_mut().item_spacing.x = 10.0;
            match &session.stage {
                InstallerStage::Ready => {
                    let cta = if is_update {
                        tr("Update Now")
                    } else {
                        tr("Install Now")
                    };
                    if swift_button_spec(
                        ui,
                        SwiftButtonSpec {
                            label: cta,
                            style: SwiftButtonStyle::Prominent,
                            icon: None,
                            min_width: 118.0,
                            height: 32.0,
                            enabled: session.payload_source.is_ok(),
                        },
                        theme,
                    ) {
                        action = InstallerAction::StartInstall;
                    }
                    if swift_button_spec(
                        ui,
                        SwiftButtonSpec {
                            label: tr("Cancel"),
                            style: SwiftButtonStyle::Bordered,
                            icon: None,
                            min_width: 86.0,
                            height: 32.0,
                            enabled: true,
                        },
                        theme,
                    ) {
                        action = InstallerAction::CloseWindow;
                    }
                }
                InstallerStage::UninstallConfirm => {
                    if swift_button_spec(
                        ui,
                        SwiftButtonSpec {
                            label: tr("Uninstall"),
                            style: SwiftButtonStyle::Destructive,
                            icon: None,
                            min_width: 108.0,
                            height: 32.0,
                            enabled: true,
                        },
                        theme,
                    ) {
                        action = InstallerAction::StartUninstall;
                    }
                    if swift_button_spec(
                        ui,
                        SwiftButtonSpec {
                            label: tr("Cancel"),
                            style: SwiftButtonStyle::Bordered,
                            icon: None,
                            min_width: 86.0,
                            height: 32.0,
                            enabled: true,
                        },
                        theme,
                    ) {
                        action = InstallerAction::CloseWindow;
                    }
                }
                InstallerStage::Executing { .. } => {
                    let _ = swift_button_spec(
                        ui,
                        SwiftButtonSpec {
                            label: tr("Cancel"),
                            style: SwiftButtonStyle::Bordered,
                            icon: None,
                            min_width: 86.0,
                            height: 32.0,
                            enabled: false,
                        },
                        theme,
                    );
                }
                InstallerStage::Completed { is_uninstall, .. } => {
                    if swift_button_spec(
                        ui,
                        SwiftButtonSpec {
                            label: tr("Finish"),
                            style: SwiftButtonStyle::Prominent,
                            icon: None,
                            min_width: 112.0,
                            height: 32.0,
                            enabled: true,
                        },
                        theme,
                    ) {
                        action = InstallerAction::Finish {
                            launch_app: !*is_uninstall && session.launch_on_finish,
                        };
                    }
                }
                InstallerStage::Failed { .. } => {
                    if swift_button_spec(
                        ui,
                        SwiftButtonSpec {
                            label: tr("Retry"),
                            style: SwiftButtonStyle::Prominent,
                            icon: None,
                            min_width: 96.0,
                            height: 32.0,
                            enabled: true,
                        },
                        theme,
                    ) {
                        action = InstallerAction::Retry;
                    }
                    if swift_button_spec(
                        ui,
                        SwiftButtonSpec {
                            label: tr("Cancel"),
                            style: SwiftButtonStyle::Bordered,
                            icon: None,
                            min_width: 86.0,
                            height: 32.0,
                            enabled: true,
                        },
                        theme,
                    ) {
                        action = InstallerAction::CloseWindow;
                    }
                }
            }
        });
    });

    if frameless {
        let g_r = Rect::from_min_size(
            Pos2::new(foot_inner.min.x, foot_top + 22.0),
            Vec2::new(140.0, 20.0),
        );
        let pg = ui.painter().layout_no_wrap(
            "ClashCraft Setup".to_owned(),
            ui_font(11.0),
            theme.tertiary_label,
        );
        paint_galley_in_rect(
            ui.painter(),
            Rect::from_min_size(g_r.min, pg.size()),
            pg,
            theme.tertiary_label,
        );
        ui.painter().rect_stroke(
            full,
            CornerRadius::ZERO,
            Stroke::new(1.0, theme.hairline),
            StrokeKind::Inside,
        );
    }

    action
}
