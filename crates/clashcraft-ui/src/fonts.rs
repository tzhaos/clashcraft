//! Crisp UI, SemiBold, & Monospace font setup (with `Segoe UI Symbol` fallback),
//! optical baseline centering, ellipsis truncation, and emoji-tofu sanitization.

use std::sync::Arc;

use egui::epaint::text::{
    FontInsert, FontPriority, HintingTarget, InsertFontFamily, LayoutJob, SmoothHinting,
    TextWrapping,
};
use egui::epaint::FontColorTransferFunction;
use egui::{
    Color32, Context, FontData, FontFamily, FontId, Galley, Id, Painter, Pos2, Rect, TextFormat,
};

const FONTS_INSTALLED_KEY: &str = "clashcraft_fonts_installed_v4";
const SEMIBOLD_FAMILY: &str = "semibold";

const fn sharp_hinting_target() -> HintingTarget {
    // Disables `symmetric_rendering` (which widens TrueType stems in `msyh.ttc`/`msyhbd.ttc`) and
    // `preserve_linear_metrics` (which disables horizontal grid-fitting on low-DPI 96 DPI screens).
    HintingTarget::Smooth(SmoothHinting {
        light: false,
        symmetric_rendering: false,
        preserve_linear_metrics: false,
    })
}

/// Configures `epaint::TextOptions` for razor-sharp text on both low-DPI (96 DPI / 1.0×) and HiDPI
/// monitors. Only mutates the style when a field actually changes to avoid rebuilding the atlas.
pub fn apply_crisp_text_options(ctx: &Context, is_dark: bool) {
    let ppp = ctx.pixels_per_point().clamp(1.0, 4.0);
    let low_dpi = ppp <= 1.25;
    let want_subpixel = !low_dpi;
    let want_transfer = if is_dark {
        FontColorTransferFunction::DARK_MODE_DEFAULT
    } else if low_dpi {
        FontColorTransferFunction::Gamma(1.32)
    } else {
        FontColorTransferFunction::LIGHT_MODE_DEFAULT
    };
    let egui_theme = if is_dark {
        egui::Theme::Dark
    } else {
        egui::Theme::Light
    };
    let cur = ctx.style_of(egui_theme);
    let needs_update = !cur.visuals.text_options.font_hinting
        || cur.visuals.text_options.subpixel_binning != want_subpixel
        || cur.visuals.text_options.color_transfer_function != want_transfer;
    if needs_update {
        ctx.style_mut_of(egui_theme, |s| {
            s.visuals.text_options.font_hinting = true;
            s.visuals.text_options.subpixel_binning = want_subpixel;
            s.visuals.text_options.color_transfer_function = want_transfer;
        });
    }
}

/// Installs Windows 11 `Segoe UI Variable` + `Microsoft YaHei UI` (`msyh.ttc` face 1),
/// a true `semibold` family (`seguisb.ttf` + `msyhbd.ttc` face 1), `Cascadia Mono`,
/// and `Segoe UI Symbol` (`seguisym.ttf`) monochrome fallback once per `egui::Context`.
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
    let sb_fam = FontFamily::Name(Arc::from(SEMIBOLD_FAMILY));

    // 1. Primary static Latin UI font (`segoeui.ttf`) — avoids un-instanced variable `SegUIVar.ttf`
    for latin in ["segoeui.ttf", "SegUIVar.ttf"] {
        if let Ok(bytes) = std::fs::read(win_fonts.join(latin)) {
            let mut data = FontData::from_owned(bytes);
            data.tweak.hinting = Some(true);
            data.tweak.hinting_target = sharp_hinting_target();
            ctx.add_font(FontInsert::new(
                "clashcraft_ui_latin",
                data,
                vec![InsertFontFamily {
                    family: FontFamily::Proportional,
                    priority: FontPriority::Highest,
                }],
            ));
            break;
        }
    }

    // 2. SemiBold Latin UI font (`seguisb.ttf` or `segoeuib.ttf`)
    for latin_sb in ["seguisb.ttf", "segoeuib.ttf", "segoeui.ttf"] {
        if let Ok(bytes) = std::fs::read(win_fonts.join(latin_sb)) {
            let mut data = FontData::from_owned(bytes);
            data.tweak.hinting = Some(true);
            data.tweak.hinting_target = sharp_hinting_target();
            ctx.add_font(FontInsert::new(
                "clashcraft_ui_latin_sb",
                data,
                vec![InsertFontFamily {
                    family: sb_fam.clone(),
                    priority: FontPriority::Highest,
                }],
            ));
            break;
        }
    }

    // 3. Bold CJK UI fallback (`msyhbd.ttc` index 1 = Microsoft YaHei UI Bold)
    // Native scale 1.0 + hinting + baseline alignment keeps CJK crisp and aligned with Latin.
    if let Ok(bytes) = std::fs::read(win_fonts.join("msyhbd.ttc")) {
        let mut data = FontData::from_owned(bytes);
        data.index = 1;
        data.tweak = egui::FontTweak {
            scale: 1.0,
            hinting: Some(true),
            hinting_target: sharp_hinting_target(),
            ..Default::default()
        };
        data.tweak.set_baseline_fallback(true);
        ctx.add_font(FontInsert::new(
            "clashcraft_ui_cjk_sb",
            data,
            vec![InsertFontFamily {
                family: sb_fam.clone(),
                priority: FontPriority::Lowest,
            }],
        ));
    }

    // 4. Crisp CJK UI fallback (`msyh.ttc` index 1 = Microsoft YaHei UI)
    if let Ok(bytes) = std::fs::read(win_fonts.join("msyh.ttc")) {
        let mut data = FontData::from_owned(bytes);
        data.index = 1;
        data.tweak = egui::FontTweak {
            scale: 1.0,
            hinting: Some(true),
            hinting_target: sharp_hinting_target(),
            ..Default::default()
        };
        data.tweak.set_baseline_fallback(true);
        ctx.add_font(FontInsert::new(
            "clashcraft_ui_cjk",
            data,
            vec![
                InsertFontFamily {
                    family: FontFamily::Proportional,
                    priority: FontPriority::Lowest,
                },
                InsertFontFamily {
                    family: sb_fam.clone(),
                    priority: FontPriority::Lowest,
                },
                InsertFontFamily {
                    family: FontFamily::Monospace,
                    priority: FontPriority::Lowest,
                },
            ],
        ));
    }

    // 5. Monospace (`CascadiaMono.ttf` or `consola.ttf`)
    for mono in ["CascadiaMono.ttf", "consola.ttf"] {
        if let Ok(bytes) = std::fs::read(win_fonts.join(mono)) {
            let mut data = FontData::from_owned(bytes);
            data.tweak.hinting = Some(true);
            data.tweak.hinting_target = sharp_hinting_target();
            ctx.add_font(FontInsert::new(
                "clashcraft_mono",
                data,
                vec![InsertFontFamily {
                    family: FontFamily::Monospace,
                    priority: FontPriority::Highest,
                }],
            ));
            break;
        }
    }

    // 6. Monochrome Unicode symbol fallback (`seguisym.ttf`) so standard symbols never render as `□`
    if let Ok(bytes) = std::fs::read(win_fonts.join("seguisym.ttf")) {
        ctx.add_font(FontInsert::new(
            "clashcraft_ui_sym",
            FontData::from_owned(bytes),
            vec![
                InsertFontFamily {
                    family: FontFamily::Proportional,
                    priority: FontPriority::Lowest,
                },
                InsertFontFamily {
                    family: sb_fam,
                    priority: FontPriority::Lowest,
                },
                InsertFontFamily {
                    family: FontFamily::Monospace,
                    priority: FontPriority::Lowest,
                },
            ],
        ));
    }
}

/// Strips color-emoji / regional-indicator flag codepoints (`U+1F000..=U+1FFFF`), variation
/// selectors (`U+FE0E`/`U+FE0F`), and ZWJ (`U+200D`) that `ab_glyph` would otherwise draw as `□`
/// tofu boxes in proxy node/group names, collapsing any leftover duplicate spaces.
#[must_use]
pub fn sanitize_display_name(raw: &str) -> String {
    let mut out = String::with_capacity(raw.len());
    let mut prev_space = true;
    for ch in raw.chars() {
        let cp = ch as u32;
        let is_unrenderable_emoji = (0x1F000..=0x1FFFF).contains(&cp)
            || (0x2300..=0x23FF).contains(&cp)
            || (0x24C2..=0x25FF).contains(&cp)
            || (0x2600..=0x27BF).contains(&cp)
            || (0x2900..=0x2BFF).contains(&cp)
            || (0xFE00..=0xFE0F).contains(&cp)
            || matches!(cp, 0x200B..=0x200F | 0x20E3 | 0x3030 | 0x303D | 0x3297 | 0x3299)
            || (0xE0020..=0xE007F).contains(&cp);
        if is_unrenderable_emoji {
            if !prev_space {
                out.push(' ');
                prev_space = true;
            }
            continue;
        }
        if ch.is_whitespace() {
            if !prev_space {
                out.push(' ');
                prev_space = true;
            }
        } else {
            out.push(ch);
            prev_space = false;
        }
    }
    let trimmed = out.trim();
    if trimmed.is_empty() {
        raw.trim().to_owned()
    } else {
        trimmed.to_owned()
    }
}

/// Computes a font-level optical center Y offset using `"0H"` for monospace fonts and `"\u{4E2D}H"`
/// for proportional/semibold fonts so adjacent `ui_font` and `mono_font` labels share one crisp line.
#[must_use]
pub fn font_optical_center_y(painter: &Painter, galley: &Arc<Galley>) -> f32 {
    if let Some(sec) = galley.job.sections.first() {
        let probe_txt = match sec.format.font_id.family {
            FontFamily::Monospace => "0H",
            _ => "\u{4E2D}H",
        };
        let probe = painter.layout_no_wrap(
            probe_txt.to_owned(),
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

/// Layouts a single-line string truncated cleanly with `…` when wider than `max_width`.
#[must_use]
pub fn layout_ellipsis(
    painter: &Painter,
    text: impl Into<String>,
    font_id: FontId,
    color: Color32,
    max_width: f32,
) -> Arc<Galley> {
    let mut job = LayoutJob::single_section(
        text.into(),
        TextFormat {
            font_id,
            color,
            ..Default::default()
        },
    );
    job.wrap = TextWrapping {
        max_width: max_width.max(8.0),
        max_rows: 1,
        break_anywhere: true,
        overflow_character: Some('…'),
    };
    painter.layout_job(job)
}

fn snap_px(v: f32, ppp: f32) -> f32 {
    let ppp = ppp.clamp(1.0, 4.0);
    (v * ppp).round() / ppp
}

/// Paints `galley` left-aligned at `left_x` and optically centered on `center_y`, snapped to
/// exact physical pixels at every DPI scale.
pub fn paint_centered_galley(
    painter: &Painter,
    left_x: f32,
    center_y: f32,
    galley: Arc<Galley>,
    fallback_color: Color32,
) {
    let ppp = painter.ctx().pixels_per_point();
    let cy = font_optical_center_y(painter, &galley);
    let pos = Pos2::new(snap_px(left_x, ppp), snap_px(center_y - cy, ppp));
    painter.galley(pos, galley, fallback_color);
}

/// Paints `galley` horizontally & optically centered inside `rect`, snapped to physical pixels.
pub fn paint_galley_in_rect(
    painter: &Painter,
    rect: Rect,
    galley: Arc<Galley>,
    fallback_color: Color32,
) {
    let ppp = painter.ctx().pixels_per_point();
    let cy = font_optical_center_y(painter, &galley);
    let x = snap_px(rect.center().x - galley.size().x * 0.5, ppp);
    let y = snap_px(rect.center().y - cy, ppp);
    painter.galley(Pos2::new(x, y), galley, fallback_color);
}

#[must_use]
pub fn ui_font(size: f32) -> FontId {
    FontId::proportional((size + 0.5).round())
}

#[must_use]
pub fn ui_font_bold(size: f32) -> FontId {
    FontId::new((size + 0.5).round(), FontFamily::Name(Arc::from(SEMIBOLD_FAMILY)))
}

#[must_use]
pub fn mono_font(size: f32) -> FontId {
    FontId::monospace((size + 0.5).round())
}
