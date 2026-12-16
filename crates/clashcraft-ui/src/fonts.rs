//! Crisp UI & Monospace font setup and cached optical baseline centering (`"\u{4E2D}H"`).

use egui::epaint::text::{FontInsert, FontPriority, InsertFontFamily};
use egui::{Color32, Context, FontData, FontFamily, FontId, Galley, Id, Painter, Pos2, Rect};
use std::sync::Arc;

const FONTS_INSTALLED_KEY: &str = "clashcraft_fonts_installed_v1";

/// Installs Windows 11 `Segoe UI Variable` + `Microsoft YaHei UI` (`msyh.ttc` face 1) and
/// `Cascadia Mono` / `Consolas` once per `egui::Context`.
pub fn ensure_fonts_installed(ctx: &Context) {
    let key = Id::NULL.with(FONTS_INSTALLED_KEY);
    if ctx.data_mut(|d| d.get_temp::<bool>(key).unwrap_or(false)) {
        return;
    }
    ctx.data_mut(|d| d.insert_temp(key, true));

    let win_fonts = std::env::var_os("WINDIR")
        .map(std::path::PathBuf::from)
        .unwrap_or_else(|| std::path::PathBuf::from(r"C:\Windows"))
        .join("Fonts");

    // 1. Primary Latin UI font (`SegUIVar.ttf` or `segoeui.ttf`)
    for latin in ["SegUIVar.ttf", "segoeui.ttf"] {
        if let Ok(bytes) = std::fs::read(win_fonts.join(latin)) {
            ctx.add_font(FontInsert::new(
                "clashcraft_ui_latin",
                FontData::from_owned(bytes),
                vec![InsertFontFamily {
                    family: FontFamily::Proportional,
                    priority: FontPriority::Highest,
                }],
            ));
            break;
        }
    }

    // 2. Crisp CJK UI fallback (`msyh.ttc` index 1 = Microsoft YaHei UI)
    if let Ok(bytes) = std::fs::read(win_fonts.join("msyh.ttc")) {
        let mut data = FontData::from_owned(bytes);
        data.index = 1;
        ctx.add_font(FontInsert::new(
            "clashcraft_ui_cjk",
            data,
            vec![
                InsertFontFamily {
                    family: FontFamily::Proportional,
                    priority: FontPriority::Lowest,
                },
                InsertFontFamily {
                    family: FontFamily::Monospace,
                    priority: FontPriority::Lowest,
                },
            ],
        ));
    }

    // 3. Xcode Console-grade monospace (`CascadiaMono.ttf` or `consola.ttf`)
    for mono in ["CascadiaMono.ttf", "consola.ttf"] {
        if let Ok(bytes) = std::fs::read(win_fonts.join(mono)) {
            ctx.add_font(FontInsert::new(
                "clashcraft_mono",
                FontData::from_owned(bytes),
                vec![InsertFontFamily {
                    family: FontFamily::Monospace,
                    priority: FontPriority::Highest,
                }],
            ));
            break;
        }
    }
}

/// Computes a font-level optical center Y offset using a canonical CJK + cap-height probe (`"中H"`)
/// so words with descenders (`Proxy`, `Global`) and words without (`Rule`, `概览`) share one exact baseline.
#[must_use]
pub fn font_optical_center_y(painter: &Painter, galley: &Arc<Galley>) -> f32 {
    if let Some(sec) = galley.job.sections.first() {
        let probe = painter.layout_no_wrap(
            "\u{4E2D}H".to_owned(),
            sec.format.font_id.clone(),
            Color32::WHITE,
        );
        let mb = probe.mesh_bounds;
        let single_mid = if mb.is_finite() && mb.height() > 0.5 {
            mb.center().y
        } else {
            probe.size().y * 0.5
        };
        let extra_h = (galley.size().y - probe.size().y).max(0.0);
        return single_mid + extra_h * 0.5;
    }
    let mb = galley.mesh_bounds;
    if mb.is_finite() && mb.height() > 1.0 {
        mb.center().y
    } else {
        galley.size().y * 0.5
    }
}

/// Paints `galley` left-aligned at `left_x` and optically centered on `center_y`.
pub fn paint_centered_galley(
    painter: &Painter,
    left_x: f32,
    center_y: f32,
    galley: Arc<Galley>,
    fallback_color: Color32,
) {
    let cy = font_optical_center_y(painter, &galley);
    let pos = Pos2::new(left_x.round(), (center_y - cy).round());
    painter.galley(pos, galley, fallback_color);
}

/// Paints `galley` horizontally & optically centered inside `rect`.
pub fn paint_galley_in_rect(
    painter: &Painter,
    rect: Rect,
    galley: Arc<Galley>,
    fallback_color: Color32,
) {
    let cy = font_optical_center_y(painter, &galley);
    let x = (rect.center().x - galley.size().x * 0.5).round();
    let y = (rect.center().y - cy).round();
    painter.galley(Pos2::new(x, y), galley, fallback_color);
}

#[must_use]
pub fn ui_font(size: f32) -> FontId {
    FontId::proportional(size)
}

#[must_use]
pub fn mono_font(size: f32) -> FontId {
    FontId::monospace(size)
}
