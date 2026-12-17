//! Crisp MIT-licensed Phosphor vector icons (embedded `.svg` assets under `assets/icons/`,
//! rasterized at HiDPI via `resvg`), authentic macOS Sonoma System Settings colorful gradient
//! squircle badges, and the embedded `ClashCraft` squircle application icon loader.
//!
//! Icon attribution: Phosphor Icons v2.1.1 (MIT License, see `assets/icons/LICENSE-PHOSPHOR.txt`).

use std::sync::Arc;

use egui::{
    Color32, ColorImage, Id, IconData, Painter, Pos2, Rect, TextureHandle, TextureOptions, Vec2,
};
use parking_lot::Mutex;
use resvg::usvg;
use rustc_hash::FxHashMap;
use tiny_skia::{Pixmap, Transform};

const SF_ICON_CACHE_KEY: &str = "clashcraft_sf_icon_svg_cache";
const BADGE_ICON_CACHE_KEY: &str = "clashcraft_macos_badge_svg_cache";
const APP_LOGO_CACHE_KEY: &str = "clashcraft_app_logo_tex";
const APP_ICON_256_PNG: &[u8] = include_bytes!("../../../assets/app-icon/clashcraft_256.png");

/// Monochrome vector glyphs for Xcode Toolbar, menus, buttons, and SwiftUI forms.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum SfIcon {
    SidebarLeft,
    PlayFill,
    StopFill,
    Gauge,
    Network,
    DocBadge,
    Connections,
    Branch,
    Terminal,
    Gear,
    Bolt,
    Refresh,
    Plus,
    Trash,
    Folder,
    Link,
    Search,
    Xmark,
    Checkmark,
    ChevronRight,
    ChevronDown,
    PopUpChevrons,
    Sun,
    Moon,
    Shield,
    Copy,
    Layers,
    MoreHorizontal,
    Pause,
    GripVertical,
    LayoutGrid,
    List,
}

impl SfIcon {
    #[cfg(test)]
    pub const ALL: &'static [Self] = &[
        Self::SidebarLeft,
        Self::PlayFill,
        Self::StopFill,
        Self::Gauge,
        Self::Network,
        Self::DocBadge,
        Self::Connections,
        Self::Branch,
        Self::Terminal,
        Self::Gear,
        Self::Bolt,
        Self::Refresh,
        Self::Plus,
        Self::Trash,
        Self::Folder,
        Self::Link,
        Self::Search,
        Self::Xmark,
        Self::Checkmark,
        Self::ChevronRight,
        Self::ChevronDown,
        Self::PopUpChevrons,
        Self::Sun,
        Self::Moon,
        Self::Shield,
        Self::Copy,
        Self::Layers,
        Self::MoreHorizontal,
        Self::Pause,
        Self::GripVertical,
        Self::LayoutGrid,
        Self::List,
    ];

    /// Primary outline/bold SVG (white `#FFFFFF` fill for GPU tinting).
    #[must_use]
    pub const fn svg(self) -> &'static str {
        match self {
            Self::SidebarLeft => include_str!("../../../assets/icons/regular/sidebar-simple.svg"),
            Self::PlayFill => include_str!("../../../assets/icons/fill/play.svg"),
            Self::StopFill => include_str!("../../../assets/icons/fill/stop.svg"),
            Self::Gauge => include_str!("../../../assets/icons/regular/gauge.svg"),
            Self::Network => include_str!("../../../assets/icons/regular/globe.svg"),
            Self::DocBadge => include_str!("../../../assets/icons/regular/file-text.svg"),
            Self::Connections => include_str!("../../../assets/icons/regular/arrows-down-up.svg"),
            Self::Branch => include_str!("../../../assets/icons/regular/git-branch.svg"),
            Self::Terminal => include_str!("../../../assets/icons/regular/terminal-window.svg"),
            Self::Gear => include_str!("../../../assets/icons/regular/gear-six.svg"),
            Self::Bolt => include_str!("../../../assets/icons/regular/lightning.svg"),
            Self::Refresh => include_str!("../../../assets/icons/regular/arrows-clockwise.svg"),
            Self::Plus => include_str!("../../../assets/icons/bold/plus.svg"),
            Self::Trash => include_str!("../../../assets/icons/regular/trash.svg"),
            Self::Folder => include_str!("../../../assets/icons/regular/folder.svg"),
            Self::Link => include_str!("../../../assets/icons/regular/link.svg"),
            Self::Search => include_str!("../../../assets/icons/regular/magnifying-glass.svg"),
            Self::Xmark => include_str!("../../../assets/icons/bold/x.svg"),
            Self::Checkmark => include_str!("../../../assets/icons/bold/check.svg"),
            Self::ChevronRight => include_str!("../../../assets/icons/bold/caret-right.svg"),
            Self::ChevronDown => include_str!("../../../assets/icons/bold/caret-down.svg"),
            Self::PopUpChevrons => include_str!("../../../assets/icons/bold/caret-up-down.svg"),
            Self::Sun => include_str!("../../../assets/icons/regular/sun.svg"),
            Self::Moon => include_str!("../../../assets/icons/regular/moon.svg"),
            Self::Shield => include_str!("../../../assets/icons/regular/shield-check.svg"),
            Self::Copy => include_str!("../../../assets/icons/regular/copy.svg"),
            Self::Layers => include_str!("../../../assets/icons/regular/stack.svg"),
            Self::MoreHorizontal => include_str!("../../../assets/icons/bold/dots-three.svg"),
            Self::Pause => include_str!("../../../assets/icons/fill/pause.svg"),
            Self::GripVertical => include_str!("../../../assets/icons/bold/dots-six-vertical.svg"),
            Self::LayoutGrid => include_str!("../../../assets/icons/regular/squares-four.svg"),
            Self::List => include_str!("../../../assets/icons/regular/list-bullets.svg"),
        }
    }

    /// Solid filled glyph variant paired with macOS System Settings colorful squircle badges.
    #[must_use]
    pub const fn fill_svg(self) -> &'static str {
        match self {
            Self::Gauge => include_str!("../../../assets/icons/fill/gauge.svg"),
            Self::Network => include_str!("../../../assets/icons/fill/globe-hemisphere-east.svg"),
            Self::Layers => include_str!("../../../assets/icons/fill/stack.svg"),
            Self::Connections => include_str!("../../../assets/icons/bold/arrows-down-up.svg"),
            Self::Branch => include_str!("../../../assets/icons/fill/git-branch.svg"),
            Self::Terminal => include_str!("../../../assets/icons/fill/terminal-window.svg"),
            Self::Gear => include_str!("../../../assets/icons/fill/gear-six.svg"),
            Self::Shield => include_str!("../../../assets/icons/fill/shield-check.svg"),
            Self::Bolt => include_str!("../../../assets/icons/fill/lightning.svg"),
            Self::Folder => include_str!("../../../assets/icons/fill/folder.svg"),
            Self::DocBadge => include_str!("../../../assets/icons/fill/file-text.svg"),
            Self::Link => include_str!("../../../assets/icons/fill/link.svg"),
            Self::Search => include_str!("../../../assets/icons/fill/magnifying-glass.svg"),
            _ => self.svg(),
        }
    }
}

/// Apple macOS Sonoma / Sequoia System Settings semantic squircle badge palettes.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum MacBadgeTone {
    Blue,
    Cyan,
    Indigo,
    Green,
    Orange,
    Slate,
    Gray,
}

impl MacBadgeTone {
    /// `(top_hex, bottom_hex)` vertical linear gradient stops tuned for macOS Light/Dark.
    #[must_use]
    pub const fn gradient_stops(self, is_dark: bool) -> (&'static str, &'static str) {
        match (self, is_dark) {
            (Self::Blue, false) => ("#2997FF", "#006EE6"),
            (Self::Blue, true) => ("#38A3FF", "#0A7CFF"),
            (Self::Cyan, false) => ("#38B6F0", "#0088CC"),
            (Self::Cyan, true) => ("#54C7FC", "#0B98DB"),
            (Self::Indigo, false) => ("#7B79F2", "#504EC8"),
            (Self::Indigo, true) => ("#8886FA", "#5B59DC"),
            (Self::Green, false) => ("#38DA5C", "#1FB43E"),
            (Self::Green, true) => ("#42E266", "#27BE48"),
            (Self::Orange, false) => ("#FFA426", "#EB7A00"),
            (Self::Orange, true) => ("#FFB340", "#F58600"),
            (Self::Slate, false) => ("#575C66", "#32363D"),
            (Self::Slate, true) => ("#686D78", "#41454E"),
            (Self::Gray, false) => ("#9C9DA6", "#73747D"),
            (Self::Gray, true) => ("#8F9099", "#65666F"),
        }
    }
}

#[derive(Clone, Default)]
struct SfIconCache {
    entries: Arc<Mutex<FxHashMap<(SfIcon, u32), TextureHandle>>>,
}

type BadgeCacheKey = (SfIcon, MacBadgeTone, bool, bool, u32);

#[derive(Clone, Default)]
struct BadgeIconCache {
    entries: Arc<Mutex<FxHashMap<BadgeCacheKey, TextureHandle>>>,
}

fn snap_rect(rect: Rect, size_pt: f32, ppp: f32) -> (Rect, u32) {
    let ppp = ppp.clamp(1.0, 4.0);
    let px = (size_pt * ppp).round().clamp(12.0, 192.0) as u32;
    let snapped_w = px as f32 / ppp;
    let min_x = ((rect.center().x - snapped_w * 0.5) * ppp).round() / ppp;
    let min_y = ((rect.center().y - snapped_w * 0.5) * ppp).round() / ppp;
    (
        Rect::from_min_size(Pos2::new(min_x, min_y), Vec2::splat(snapped_w)),
        px,
    )
}

fn extract_svg_inner(svg: &str) -> &str {
    let after_open = svg
        .find('>')
        .and_then(|i| svg.get(i + 1..))
        .unwrap_or(svg);
    after_open
        .rfind("</svg>")
        .and_then(|i| after_open.get(..i))
        .unwrap_or(after_open)
}

fn compose_macos_badge_svg(
    icon: SfIcon,
    tone: MacBadgeTone,
    is_dark: bool,
    selected_ring: bool,
) -> String {
    let (top, bottom) = tone.gradient_stops(is_dark);
    let (ring_col, ring_op) = if selected_ring {
        ("#FFFFFF", "0.52")
    } else if is_dark {
        ("#FFFFFF", "0.14")
    } else {
        ("#000000", "0.10")
    };
    let inner = extract_svg_inner(icon.fill_svg());
    // 38 / 256 = 0.1484375; (64 - 38) / 2 = 13 -> matches macOS System Settings 59% glyph ratio.
    format!(
        r##"<svg width="64" height="64" viewBox="0 0 64 64" xmlns="http://www.w3.org/2000/svg"><defs><linearGradient id="bg" x1="0" y1="0" x2="0" y2="1"><stop offset="0%" stop-color="{top}"/><stop offset="100%" stop-color="{bottom}"/></linearGradient><linearGradient id="gloss" x1="0" y1="0" x2="0" y2="1"><stop offset="0%" stop-color="#FFFFFF" stop-opacity="0.22"/><stop offset="48%" stop-color="#FFFFFF" stop-opacity="0"/></linearGradient></defs><rect x="1" y="1" width="62" height="62" rx="15" ry="15" fill="url(#bg)"/><rect x="1" y="1" width="62" height="62" rx="15" ry="15" fill="url(#gloss)"/><rect x="1.6" y="1.6" width="60.8" height="60.8" rx="14.4" ry="14.4" fill="none" stroke="{ring_col}" stroke-opacity="{ring_op}" stroke-width="1.2"/><g transform="translate(13,14.1) scale(0.1484375)" fill="#000000" fill-opacity="0.16">{inner}</g><g transform="translate(13,13) scale(0.1484375)" fill="#FFFFFF">{inner}</g></svg>"##
    )
}

pub(crate) fn rasterize_svg(svg_str: &str, px: u32) -> Option<ColorImage> {
    let tree = usvg::Tree::from_str(svg_str, &usvg::Options::default()).ok()?;
    let size = tree.size();
    if size.width() <= 0.0 || size.height() <= 0.0 {
        return None;
    }
    let mut pixmap = Pixmap::new(px, px)?;
    let scale = (px as f32 / size.width()).min(px as f32 / size.height());
    let tx = (px as f32 - size.width() * scale) * 0.5;
    let ty = (px as f32 - size.height() * scale) * 0.5;
    resvg::render(
        &tree,
        Transform::from_scale(scale, scale).post_translate(tx, ty),
        &mut pixmap.as_mut(),
    );

    let mut straight = vec![0_u8; pixmap.data().len()];
    for (dst, src) in straight
        .as_chunks_mut::<4>()
        .0
        .iter_mut()
        .zip(pixmap.data().as_chunks::<4>().0.iter())
    {
        let a = src[3];
        if a == 0 {
            dst.copy_from_slice(&[0, 0, 0, 0]);
        } else if a == 255 {
            dst.copy_from_slice(src);
        } else {
            let af = f32::from(a) / 255.0;
            dst[0] = (f32::from(src[0]) / af).round().clamp(0.0, 255.0) as u8;
            dst[1] = (f32::from(src[1]) / af).round().clamp(0.0, 255.0) as u8;
            dst[2] = (f32::from(src[2]) / af).round().clamp(0.0, 255.0) as u8;
            dst[3] = a;
        }
    }
    Some(ColorImage::from_rgba_unmultiplied(
        [px as usize, px as usize],
        &straight,
    ))
}

/// Paints a monochrome vector glyph inside `rect` hardware-tinted to `color`.
pub fn paint_sf_icon(painter: &Painter, rect: Rect, icon: SfIcon, color: Color32) {
    let ctx = painter.ctx();
    let size_pt = rect.width().min(rect.height()).max(8.0);
    let (draw_rect, px) = snap_rect(rect, size_pt, ctx.pixels_per_point());
    let cache_id = Id::NULL.with(SF_ICON_CACHE_KEY);
    let cache = ctx.data_mut(|d| d.get_temp_mut_or_default::<SfIconCache>(cache_id).clone());
    let tex_id = if let Some(h) = cache.entries.lock().get(&(icon, px)) {
        Some(h.id())
    } else if let Some(img) = rasterize_svg(icon.svg(), px) {
        let h = ctx.load_texture(
            format!("clashcraft_sf_{icon:?}_{px}"),
            img,
            TextureOptions::LINEAR,
        );
        let id = h.id();
        cache.entries.lock().insert((icon, px), h);
        Some(id)
    } else {
        None
    };
    if let Some(id) = tex_id {
        painter.image(
            id,
            draw_rect,
            Rect::from_min_max(Pos2::ZERO, Pos2::new(1.0, 1.0)),
            color,
        );
    }
}

/// Paints a macOS Sonoma System Settings-style gradient squircle icon badge with a crisp white
/// solid glyph, subtle top specular rim, and inset hairline border (cached at HiDPI).
pub fn paint_macos_nav_badge(
    painter: &Painter,
    rect: Rect,
    icon: SfIcon,
    tone: MacBadgeTone,
    is_dark: bool,
    selected_ring: bool,
) {
    let ctx = painter.ctx();
    let size_pt = rect.width().min(rect.height()).max(12.0);
    let (draw_rect, px) = snap_rect(rect, size_pt, ctx.pixels_per_point());
    let cache_id = Id::NULL.with(BADGE_ICON_CACHE_KEY);
    let cache = ctx.data_mut(|d| d.get_temp_mut_or_default::<BadgeIconCache>(cache_id).clone());
    let key = (icon, tone, is_dark, selected_ring, px);
    let tex_id = if let Some(h) = cache.entries.lock().get(&key) {
        Some(h.id())
    } else {
        let svg = compose_macos_badge_svg(icon, tone, is_dark, selected_ring);
        if let Some(img) = rasterize_svg(&svg, px) {
            let h = ctx.load_texture(
                format!("clashcraft_badge_{icon:?}_{tone:?}_{is_dark}_{selected_ring}_{px}"),
                img,
                TextureOptions::LINEAR,
            );
            let id = h.id();
            cache.entries.lock().insert(key, h);
            Some(id)
        } else {
            None
        }
    };
    if let Some(id) = tex_id {
        painter.image(
            id,
            draw_rect,
            Rect::from_min_max(Pos2::ZERO, Pos2::new(1.0, 1.0)),
            Color32::WHITE,
        );
    }
}

/// Decodes the embedded 256×256 ClashCraft PNG icon for `eframe` window icon (`IconData`).
#[must_use]
pub fn decode_embedded_app_icon() -> Option<IconData> {
    let decoder = png::Decoder::new(std::io::Cursor::new(APP_ICON_256_PNG));
    let mut reader = decoder.read_info().ok()?;
    let buf_len = reader.output_buffer_size()?;
    let mut buf = vec![0_u8; buf_len];
    let info = reader.next_frame(&mut buf).ok()?;
    buf.truncate(info.buffer_size());
    Some(IconData {
        rgba: buf,
        width: info.width,
        height: info.height,
    })
}

/// Paints the embedded ClashCraft squircle emblem inside `rect`.
pub fn paint_app_logo(painter: &Painter, rect: Rect) {
    let ctx = painter.ctx();
    let key = Id::NULL.with(APP_LOGO_CACHE_KEY);
    let existing = ctx.data_mut(|d| d.get_temp::<TextureHandle>(key));
    let handle = if let Some(h) = existing {
        h
    } else {
        let Some(icon) = decode_embedded_app_icon() else {
            return;
        };
        let img = ColorImage::from_rgba_unmultiplied(
            [icon.width as usize, icon.height as usize],
            &icon.rgba,
        );
        let h = ctx.load_texture("clashcraft_app_logo_256", img, TextureOptions::LINEAR);
        ctx.data_mut(|d| d.insert_temp(key, h.clone()));
        h
    };
    painter.image(
        handle.id(),
        rect,
        Rect::from_min_max(Pos2::ZERO, Pos2::new(1.0, 1.0)),
        Color32::WHITE,
    );
}

#[cfg(test)]
mod tests {
    use super::{
        MacBadgeTone, SfIcon, compose_macos_badge_svg, decode_embedded_app_icon, rasterize_svg,
    };

    #[test]
    fn all_sf_icons_and_embedded_logo_decode_cleanly() {
        assert!(decode_embedded_app_icon().is_some());
        for &ic in SfIcon::ALL {
            let img = rasterize_svg(ic.svg(), 32);
            assert!(img.is_some(), "failed rasterizing {ic:?}");
        }
        let nav_pairs = [
            (SfIcon::Gauge, MacBadgeTone::Blue),
            (SfIcon::Network, MacBadgeTone::Cyan),
            (SfIcon::Layers, MacBadgeTone::Indigo),
            (SfIcon::Connections, MacBadgeTone::Green),
            (SfIcon::Branch, MacBadgeTone::Orange),
            (SfIcon::Terminal, MacBadgeTone::Slate),
            (SfIcon::Gear, MacBadgeTone::Gray),
        ];
        for (ic, tone) in nav_pairs {
            for is_dark in [false, true] {
                for ring in [false, true] {
                    let svg = compose_macos_badge_svg(ic, tone, is_dark, ring);
                    assert!(
                        rasterize_svg(&svg, 40).is_some(),
                        "failed rasterizing badge {ic:?}/{tone:?}"
                    );
                }
            }
        }
    }
}
