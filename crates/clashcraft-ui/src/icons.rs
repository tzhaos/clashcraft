//! Vector icon engine for **ClashCraft** (mastered in
//! `design/ClashCraft_Icon_System.figcraft`, rasterized at HiDPI via `resvg`).
//!
//! - **Colorful G2 Squircle Badges** (`assets/icons/badges/*.svg`): continuous-curvature `0.60`-smoothed
//!   superellipse tiles, 3-stop Light/Dark vertical gradients, top specular sheen, subtle inner
//!   rim, soft ambient drop shadow, and multi-layer translucent foreground glyphs.
//! - **Monochrome Glyphs** (`assets/icons/sf/*.svg`): uniform `1.55px` optical stroke on a
//!   `20×20` grid with round caps/joins, hardware-tinted via GPU vertex color.

use std::sync::{Arc, OnceLock};

use egui::{
    Color32, ColorImage, Id, IconData, Painter, Pos2, Rect, TextureHandle, TextureOptions, Vec2,
};
use parking_lot::Mutex;
use resvg::usvg;
use rustc_hash::FxHashMap;
use tiny_skia::{Pixmap, Transform};

const SF_ICON_CACHE_KEY: &str = "clashcraft_sf_icon_svg_cache_v2";
const BADGE_ICON_CACHE_KEY: &str = "clashcraft_badge_svg_cache_v2";
const APP_LOGO_CACHE_KEY: &str = "clashcraft_app_logo_tex_v2";
const APP_ICON_256_PNG: &[u8] = include_bytes!("../../../assets/app-icon/clashcraft_256.png");

/// Continuous-curvature (`smoothing = 0.60`) rounded-square path for `[4..60] × [4..60]` (`56×56`, `r = 13.4`).
/// Flat straight middle edges (`23.0..41.0`) with smooth cubic-Bezier G2 corner transitions.
const SQUIRCLE_TILE_PATH: &str = "M 23.0 4.0 H 41.0 C 51.8 4.0 60.0 12.2 60.0 23.0 V 41.0 C 60.0 51.8 51.8 60.0 41.0 60.0 H 23.0 C 12.2 60.0 4.0 51.8 4.0 41.0 V 23.0 C 4.0 12.2 12.2 4.0 23.0 4.0 Z";
/// Soft ambient shadow silhouette shifted `+1.4px` down (`[4..60] × [5.4..61.4]`).
const SQUIRCLE_SHADOW_PATH: &str = "M 23.0 5.4 H 41.0 C 51.8 5.4 60.0 13.6 60.0 24.4 V 42.4 C 60.0 53.2 51.8 61.4 41.0 61.4 H 23.0 C 12.2 61.4 4.0 53.2 4.0 42.4 V 24.4 C 4.0 13.6 12.2 5.4 23.0 5.4 Z";
/// Inset `0.6px` inner rim path (`[4.6..59.4] × [4.6..59.4]`).
const SQUIRCLE_RIM_PATH: &str = "M 23.2 4.6 H 40.8 C 51.3 4.6 59.4 12.7 59.4 23.2 V 40.8 C 59.4 51.3 51.3 59.4 40.8 59.4 H 23.2 C 12.7 59.4 4.6 51.3 4.6 40.8 V 23.2 C 4.6 12.7 12.7 4.6 23.2 4.6 Z";

/// Monochrome vector glyphs for toolbars, menus, buttons, and forms.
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
    Activity,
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
        Self::Activity,
    ];

    /// Bespoke `20×20` monochrome SF-style SVG (`#FFFFFF` stroke/fill for GPU tinting).
    #[must_use]
    pub const fn svg(self) -> &'static str {
        match self {
            Self::SidebarLeft => include_str!("../../../assets/icons/sf/sidebar-left.svg"),
            Self::PlayFill => include_str!("../../../assets/icons/sf/play-fill.svg"),
            Self::StopFill => include_str!("../../../assets/icons/sf/stop-fill.svg"),
            Self::Gauge => include_str!("../../../assets/icons/sf/gauge.svg"),
            Self::Network => include_str!("../../../assets/icons/sf/network.svg"),
            Self::DocBadge => include_str!("../../../assets/icons/sf/doc-badge.svg"),
            Self::Connections => include_str!("../../../assets/icons/sf/connections.svg"),
            Self::Branch => include_str!("../../../assets/icons/sf/branch.svg"),
            Self::Terminal => include_str!("../../../assets/icons/sf/terminal.svg"),
            Self::Gear => include_str!("../../../assets/icons/sf/gear.svg"),
            Self::Bolt => include_str!("../../../assets/icons/sf/bolt.svg"),
            Self::Refresh => include_str!("../../../assets/icons/sf/refresh.svg"),
            Self::Plus => include_str!("../../../assets/icons/sf/plus.svg"),
            Self::Trash => include_str!("../../../assets/icons/sf/trash.svg"),
            Self::Folder => include_str!("../../../assets/icons/sf/folder.svg"),
            Self::Link => include_str!("../../../assets/icons/sf/link.svg"),
            Self::Search => include_str!("../../../assets/icons/sf/search.svg"),
            Self::Xmark => include_str!("../../../assets/icons/sf/xmark.svg"),
            Self::Checkmark => include_str!("../../../assets/icons/sf/checkmark.svg"),
            Self::ChevronRight => include_str!("../../../assets/icons/sf/chevron-right.svg"),
            Self::ChevronDown => include_str!("../../../assets/icons/sf/chevron-down.svg"),
            Self::PopUpChevrons => include_str!("../../../assets/icons/sf/popup-chevrons.svg"),
            Self::Sun => include_str!("../../../assets/icons/sf/sun.svg"),
            Self::Moon => include_str!("../../../assets/icons/sf/moon.svg"),
            Self::Shield => include_str!("../../../assets/icons/sf/shield.svg"),
            Self::Copy => include_str!("../../../assets/icons/sf/copy.svg"),
            Self::Layers => include_str!("../../../assets/icons/sf/layers.svg"),
            Self::MoreHorizontal => include_str!("../../../assets/icons/sf/more-horizontal.svg"),
            Self::Pause => include_str!("../../../assets/icons/sf/pause.svg"),
            Self::GripVertical => include_str!("../../../assets/icons/sf/grip-vertical.svg"),
            Self::LayoutGrid => include_str!("../../../assets/icons/sf/layout-grid.svg"),
            Self::List => include_str!("../../../assets/icons/sf/list.svg"),
            Self::Activity => include_str!("../../../assets/icons/sf/activity.svg"),
        }
    }

    /// Bespoke multi-layer `64×64` foreground SVG designed specifically for squircle badges.
    #[must_use]
    pub const fn badge_artwork_svg(self) -> &'static str {
        match self {
            Self::Gauge => include_str!("../../../assets/icons/badges/overview.svg"),
            Self::Network => include_str!("../../../assets/icons/badges/nodes.svg"),
            Self::Layers => include_str!("../../../assets/icons/badges/subscriptions.svg"),
            Self::Connections => include_str!("../../../assets/icons/badges/connections.svg"),
            Self::Branch => include_str!("../../../assets/icons/badges/rules.svg"),
            Self::Terminal => include_str!("../../../assets/icons/badges/logs.svg"),
            Self::Gear => include_str!("../../../assets/icons/badges/settings.svg"),
            Self::Shield => include_str!("../../../assets/icons/badges/tun_shield.svg"),
            Self::Bolt => include_str!("../../../assets/icons/badges/speed_bolt.svg"),
            Self::Link => include_str!("../../../assets/icons/badges/sys_proxy.svg"),
            Self::Folder => include_str!("../../../assets/icons/badges/backup.svg"),
            Self::DocBadge => include_str!("../../../assets/icons/badges/geodata.svg"),
            Self::Activity => include_str!("../../../assets/icons/badges/network_pulse.svg"),
            _ => include_str!("../../../assets/icons/badges/overview.svg"),
        }
    }
}

/// Semantic 3-stop squircle badge palettes.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum MacBadgeTone {
    Blue,
    Cyan,
    Indigo,
    Green,
    Orange,
    Slate,
    Gray,
    Purple,
}

impl MacBadgeTone {
    /// `(top_hex, mid_hex, bottom_hex)` 3-stop vertical linear gradient tuned for Light/Dark.
    #[must_use]
    pub const fn gradient_stops(self, is_dark: bool) -> (&'static str, &'static str, &'static str) {
        match (self, is_dark) {
            (Self::Blue, false) => ("#3BB3FF", "#0A82FF", "#005BE6"),
            (Self::Blue, true) => ("#47BAFF", "#1288FF", "#0062EE"),
            (Self::Cyan, false) => ("#32DCE0", "#09ACC9", "#007EA3"),
            (Self::Cyan, true) => ("#42E4E8", "#12B6D4", "#0088AE"),
            (Self::Indigo, false) => ("#8A88FF", "#605EE8", "#4340BA"),
            (Self::Indigo, true) => ("#9492FF", "#6967F2", "#4B48C8"),
            (Self::Green, false) => ("#3EE670", "#1FC44E", "#109836"),
            (Self::Green, true) => ("#48EE7A", "#26CE56", "#14A43C"),
            (Self::Orange, false) => ("#FFC13B", "#F7890A", "#D95D00"),
            (Self::Orange, true) => ("#FFC94D", "#FF9314", "#E36600"),
            (Self::Slate, false) => ("#5D6372", "#3B3F4A", "#23262E"),
            (Self::Slate, true) => ("#686F80", "#444956", "#2A2E37"),
            (Self::Gray, false) => ("#A8ACB8", "#7E828E", "#5A5E6A"),
            (Self::Gray, true) => ("#B2B6C2", "#868A96", "#626673"),
            (Self::Purple, false) => ("#CE73FF", "#9E3CE3", "#731DB5"),
            (Self::Purple, true) => ("#D682FF", "#A948EE", "#7E24C2"),
        }
    }
}

#[derive(Clone, Default)]
struct SfIconCache {
    entries: Arc<Mutex<FxHashMap<(SfIcon, u32), TextureHandle>>>,
}

type BadgeCacheKey = (SfIcon, MacBadgeTone, bool, u32);

#[derive(Clone, Default)]
struct BadgeIconCache {
    entries: Arc<Mutex<FxHashMap<BadgeCacheKey, TextureHandle>>>,
}

#[derive(Clone, Default)]
struct AppLogoCache {
    entries: Arc<Mutex<FxHashMap<u32, TextureHandle>>>,
}

fn snap_rect(rect: Rect, size_pt: f32, ppp: f32) -> (Rect, u32) {
    let ppp = ppp.clamp(1.0, 4.0);
    let px = (size_pt * ppp).round().clamp(12.0, 224.0) as u32;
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

fn compose_macos_badge_svg(icon: SfIcon, tone: MacBadgeTone, is_dark: bool) -> String {
    let (c0, c1, c2) = tone.gradient_stops(is_dark);
    let sheen_op = if is_dark { "0.22" } else { "0.27" };
    let shadow_op = if is_dark { "0.30" } else { "0.14" };
    let inner = extract_svg_inner(icon.badge_artwork_svg());
    format!(
        r##"<svg width="64" height="64" viewBox="0 0 64 64" xmlns="http://www.w3.org/2000/svg"><defs><linearGradient id="bg" x1="0" y1="0" x2="0" y2="1"><stop offset="0%" stop-color="{c0}"/><stop offset="52%" stop-color="{c1}"/><stop offset="100%" stop-color="{c2}"/></linearGradient><linearGradient id="sheen" x1="0" y1="0" x2="0" y2="1"><stop offset="0%" stop-color="#FFFFFF" stop-opacity="{sheen_op}"/><stop offset="46%" stop-color="#FFFFFF" stop-opacity="0"/></linearGradient></defs><path d="{SQUIRCLE_SHADOW_PATH}" fill="#000000" fill-opacity="{shadow_op}"/><path d="{SQUIRCLE_TILE_PATH}" fill="url(#bg)"/><path d="{SQUIRCLE_TILE_PATH}" fill="url(#sheen)"/><path d="{SQUIRCLE_RIM_PATH}" fill="none" stroke="#FFFFFF" stroke-opacity="0.24" stroke-width="1.0"/>{inner}</svg>"##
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
            format!("clashcraft_sf2_{icon:?}_{px}"),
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

/// Paints a continuous-curvature gradient squircle badge (cached at HiDPI).
pub fn paint_macos_nav_badge(
    painter: &Painter,
    rect: Rect,
    icon: SfIcon,
    tone: MacBadgeTone,
    is_dark: bool,
) {
    let ctx = painter.ctx();
    let size_pt = rect.width().min(rect.height()).max(12.0);
    let (draw_rect, px) = snap_rect(rect, size_pt, ctx.pixels_per_point());
    let cache_id = Id::NULL.with(BADGE_ICON_CACHE_KEY);
    let cache = ctx.data_mut(|d| d.get_temp_mut_or_default::<BadgeIconCache>(cache_id).clone());
    let key = (icon, tone, is_dark, px);
    let tex_id = if let Some(h) = cache.entries.lock().get(&key) {
        Some(h.id())
    } else {
        let svg = compose_macos_badge_svg(icon, tone, is_dark);
        if let Some(img) = rasterize_svg(&svg, px) {
            let h = ctx.load_texture(
                format!("clashcraft_badge2_{icon:?}_{tone:?}_{is_dark}_{px}"),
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

fn embedded_app_icon() -> Option<&'static IconData> {
    static BASE: OnceLock<Option<IconData>> = OnceLock::new();
    BASE.get_or_init(decode_embedded_app_icon).as_ref()
}

/// Downsamples a straight-RGBA image to `dst_px × dst_px` via premultiplied-alpha area averaging
/// so small 96 DPI logos stay sharp without GPU bilinear decimation aliasing.
fn downsample_rgba_area(src: &[u8], src_w: u32, src_h: u32, dst_px: u32) -> ColorImage {
    let dst = dst_px.max(1) as usize;
    let sw = src_w.max(1) as usize;
    let sh = src_h.max(1) as usize;
    if sw == dst && sh == dst && src.len() >= sw * sh * 4 {
        return ColorImage::from_rgba_unmultiplied([dst, dst], &src[..sw * sh * 4]);
    }
    let scale_x = sw as f32 / dst as f32;
    let scale_y = sh as f32 / dst as f32;
    let mut out = vec![0_u8; dst * dst * 4];
    for dy in 0..dst {
        let y0 = dy as f32 * scale_y;
        let y1 = ((dy + 1) as f32 * scale_y).min(sh as f32);
        let sy_start = y0.floor() as usize;
        let sy_end = (y1.ceil() as usize).min(sh);
        for dx in 0..dst {
            let x0 = dx as f32 * scale_x;
            let x1 = ((dx + 1) as f32 * scale_x).min(sw as f32);
            let sx_start = x0.floor() as usize;
            let sx_end = (x1.ceil() as usize).min(sw);
            let (mut pr, mut pg, mut pb, mut pa, mut wsum) = (0.0_f32, 0.0_f32, 0.0_f32, 0.0_f32, 0.0_f32);
            for sy in sy_start..sy_end {
                let wy = (y1.min((sy + 1) as f32) - y0.max(sy as f32)).max(0.0);
                for sx in sx_start..sx_end {
                    let wx = (x1.min((sx + 1) as f32) - x0.max(sx as f32)).max(0.0);
                    let w = wx * wy;
                    let idx = (sy * sw + sx) * 4;
                    if let Some(px) = src.get(idx..idx + 4) {
                        let a = f32::from(px[3]) / 255.0;
                        let wa = w * a;
                        pr += f32::from(px[0]) * wa;
                        pg += f32::from(px[1]) * wa;
                        pb += f32::from(px[2]) * wa;
                        pa += f32::from(px[3]) * w;
                        wsum += w;
                    }
                }
            }
            let oidx = (dy * dst + dx) * 4;
            if wsum > 0.0
                && let Some(dst_px_bytes) = out.get_mut(oidx..oidx + 4)
            {
                let a_f = (pa / wsum).clamp(0.0, 255.0);
                let a_u8 = a_f.round() as u8;
                if a_u8 == 0 {
                    dst_px_bytes.copy_from_slice(&[0, 0, 0, 0]);
                } else {
                    let norm = a_f / 255.0 * wsum;
                    dst_px_bytes[0] = (pr / norm).round().clamp(0.0, 255.0) as u8;
                    dst_px_bytes[1] = (pg / norm).round().clamp(0.0, 255.0) as u8;
                    dst_px_bytes[2] = (pb / norm).round().clamp(0.0, 255.0) as u8;
                    dst_px_bytes[3] = a_u8;
                }
            }
        }
    }
    ColorImage::from_rgba_unmultiplied([dst, dst], &out)
}

/// Paints the embedded ClashCraft squircle emblem inside `rect`, pre-downsampled to exact physical pixels.
pub fn paint_app_logo(painter: &Painter, rect: Rect) {
    let ctx = painter.ctx();
    let size_pt = rect.width().min(rect.height()).max(12.0);
    let (draw_rect, px) = snap_rect(rect, size_pt, ctx.pixels_per_point());
    let cache_id = Id::NULL.with(APP_LOGO_CACHE_KEY);
    let cache = ctx.data_mut(|d| d.get_temp_mut_or_default::<AppLogoCache>(cache_id).clone());
    let tex_id = if let Some(h) = cache.entries.lock().get(&px) {
        Some(h.id())
    } else if let Some(icon) = embedded_app_icon() {
        let img = downsample_rgba_area(&icon.rgba, icon.width, icon.height, px);
        let h = ctx.load_texture(
            format!("clashcraft_app_logo_{px}"),
            img,
            TextureOptions::LINEAR,
        );
        let id = h.id();
        cache.entries.lock().insert(px, h);
        Some(id)
    } else {
        None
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
            (SfIcon::Shield, MacBadgeTone::Indigo),
            (SfIcon::Bolt, MacBadgeTone::Orange),
            (SfIcon::Link, MacBadgeTone::Blue),
            (SfIcon::Folder, MacBadgeTone::Gray),
            (SfIcon::DocBadge, MacBadgeTone::Cyan),
            (SfIcon::Activity, MacBadgeTone::Purple),
        ];
        for (ic, tone) in nav_pairs {
            for is_dark in [false, true] {
                let svg = compose_macos_badge_svg(ic, tone, is_dark);
                assert!(
                    rasterize_svg(&svg, 48).is_some(),
                    "failed rasterizing badge {ic:?}/{tone:?}"
                );
            }
        }
    }
}
