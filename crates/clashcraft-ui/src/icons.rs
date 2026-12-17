//! Crisp Apple SF-Symbols-inspired vector icons (`20×20` viewBox SVGs rasterized at HiDPI via `resvg`)
//! plus embedded `ClashCraft` squircle application icon loader.

use std::sync::Arc;

use egui::{
    Color32, ColorImage, CornerRadius, Id, IconData, Painter, Pos2, Rect, TextureHandle,
    TextureOptions, Vec2,
};
use parking_lot::Mutex;
use resvg::usvg;
use rustc_hash::FxHashMap;
use tiny_skia::{Pixmap, Transform};

const SF_ICON_CACHE_KEY: &str = "clashcraft_sf_icon_svg_cache";
const APP_LOGO_CACHE_KEY: &str = "clashcraft_app_logo_tex";
const APP_ICON_256_PNG: &[u8] = include_bytes!("../../../assets/app-icon/clashcraft_256.png");

/// SF-Symbols-inspired monochrome vector glyphs for Xcode Toolbar, Navigator, and SwiftUI Forms.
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

    #[must_use]
    pub const fn svg(self) -> &'static str {
        match self {
            Self::SidebarLeft => r##"<svg width="20" height="20" viewBox="0 0 20 20" xmlns="http://www.w3.org/2000/svg"><rect x="2.4" y="3.6" width="15.2" height="12.8" rx="2.3" fill="none" stroke="#FFFFFF" stroke-width="1.45"/><line x1="7.5" y1="3.8" x2="7.5" y2="16.2" stroke="#FFFFFF" stroke-width="1.35"/><line x1="4.3" y1="6.8" x2="5.9" y2="6.8" stroke="#FFFFFF" stroke-width="1.3" stroke-linecap="round"/><line x1="4.3" y1="9.3" x2="5.9" y2="9.3" stroke="#FFFFFF" stroke-width="1.3" stroke-linecap="round"/></svg>"##,
            Self::PlayFill => r##"<svg width="20" height="20" viewBox="0 0 20 20" xmlns="http://www.w3.org/2000/svg"><path d="M5.6 4.1c0-.8.88-1.28 1.56-.85l8.6 5.4c.63.4.63 1.3 0 1.7l-8.6 5.4c-.68.43-1.56-.05-1.56-.85V4.1z" fill="#FFFFFF"/></svg>"##,
            Self::StopFill => r##"<svg width="20" height="20" viewBox="0 0 20 20" xmlns="http://www.w3.org/2000/svg"><rect x="4.5" y="4.5" width="11" height="11" rx="2.1" fill="#FFFFFF"/></svg>"##,
            Self::Gauge => r##"<svg width="20" height="20" viewBox="0 0 20 20" xmlns="http://www.w3.org/2000/svg"><path d="M4.0 14.3a7.3 7.3 0 1 1 12.0 0" fill="none" stroke="#FFFFFF" stroke-width="1.55" stroke-linecap="round"/><path d="M10 11.2l3.4-3.6" fill="none" stroke="#FFFFFF" stroke-width="1.6" stroke-linecap="round"/><circle cx="10" cy="11.4" r="1.4" fill="#FFFFFF"/></svg>"##,
            Self::Network => r##"<svg width="20" height="20" viewBox="0 0 20 20" xmlns="http://www.w3.org/2000/svg"><circle cx="10" cy="10" r="7.1" fill="none" stroke="#FFFFFF" stroke-width="1.45"/><ellipse cx="10" cy="10" rx="3.3" ry="7.1" fill="none" stroke="#FFFFFF" stroke-width="1.3"/><line x1="3.1" y1="10" x2="16.9" y2="10" stroke="#FFFFFF" stroke-width="1.3"/></svg>"##,
            Self::DocBadge => r##"<svg width="20" height="20" viewBox="0 0 20 20" xmlns="http://www.w3.org/2000/svg"><path d="M5.2 2.8h6.2l3.6 3.6v9.4c0 .8-.65 1.4-1.45 1.4H5.2c-.8 0-1.45-.6-1.45-1.4V4.2c0-.8.65-1.4 1.45-1.4z" fill="none" stroke="#FFFFFF" stroke-width="1.45" stroke-linejoin="round"/><path d="M11.3 2.9v3.6h3.6" fill="none" stroke="#FFFFFF" stroke-width="1.35" stroke-linejoin="round"/><line x1="6.5" y1="10.0" x2="12.3" y2="10.0" stroke="#FFFFFF" stroke-width="1.35" stroke-linecap="round"/><line x1="6.5" y1="13.0" x2="10.6" y2="13.0" stroke="#FFFFFF" stroke-width="1.35" stroke-linecap="round"/></svg>"##,
            Self::Connections => r##"<svg width="20" height="20" viewBox="0 0 20 20" xmlns="http://www.w3.org/2000/svg"><path d="M6.8 15.2V5.0M4.2 7.6L6.8 4.8l2.6 2.8M13.2 4.8v10.2M10.6 12.4l2.6 2.8 2.6-2.8" fill="none" stroke="#FFFFFF" stroke-width="1.5" stroke-linecap="round" stroke-linejoin="round"/></svg>"##,
            Self::Branch => r##"<svg width="20" height="20" viewBox="0 0 20 20" xmlns="http://www.w3.org/2000/svg"><circle cx="5.2" cy="10" r="1.8" fill="none" stroke="#FFFFFF" stroke-width="1.45"/><circle cx="14.8" cy="5.5" r="1.8" fill="none" stroke="#FFFFFF" stroke-width="1.45"/><circle cx="14.8" cy="14.5" r="1.8" fill="none" stroke="#FFFFFF" stroke-width="1.45"/><path d="M7.0 10h2.4l3.6-3.7M9.4 10l3.6 3.7" fill="none" stroke="#FFFFFF" stroke-width="1.45" stroke-linecap="round" stroke-linejoin="round"/></svg>"##,
            Self::Terminal => r##"<svg width="20" height="20" viewBox="0 0 20 20" xmlns="http://www.w3.org/2000/svg"><rect x="2.5" y="3.6" width="15" height="12.8" rx="2.2" fill="none" stroke="#FFFFFF" stroke-width="1.45"/><path d="M5.6 7.8l2.7 2.2-2.7 2.2M10.0 12.4h3.8" fill="none" stroke="#FFFFFF" stroke-width="1.45" stroke-linecap="round" stroke-linejoin="round"/></svg>"##,
            Self::Gear => r##"<svg width="20" height="20" viewBox="0 0 20 20" xmlns="http://www.w3.org/2000/svg"><circle cx="10" cy="10" r="2.5" fill="none" stroke="#FFFFFF" stroke-width="1.45"/><path d="M9.1 2.4h1.8l.35 1.75c.46.13.9.32 1.3.56l1.55-.92 1.28 1.28-.92 1.55c.24.4.43.84.56 1.3l1.75.35v1.8l-1.75.35c-.13.46-.32.9-.56 1.3l.92 1.55-1.28 1.28-1.55-.92c-.4.24-.84.43-1.3.56L10.9 17.6H9.1l-.35-1.75a5.6 5.6 0 0 1-1.3-.56l-1.55.92-1.28-1.28.92-1.55a5.6 5.6 0 0 1-.56-1.3L3.23 10.9V9.1l1.75-.35c.13-.46.32-.9.56-1.3l-.92-1.55 1.28-1.28 1.55.92c.4-.24.84-.43 1.3-.56L9.1 2.4z" fill="none" stroke="#FFFFFF" stroke-width="1.35" stroke-linejoin="round"/></svg>"##,
            Self::Bolt => r##"<svg width="20" height="20" viewBox="0 0 20 20" xmlns="http://www.w3.org/2000/svg"><path d="M11.2 2.6L5.0 10.7h4.5l-.7 6.7 6.2-8.1h-4.5l.7-6.7z" fill="none" stroke="#FFFFFF" stroke-width="1.45" stroke-linejoin="round"/></svg>"##,
            Self::Refresh => r##"<svg width="20" height="20" viewBox="0 0 20 20" xmlns="http://www.w3.org/2000/svg"><path d="M15.6 9.8a5.6 5.6 0 1 1-1.5-3.8" fill="none" stroke="#FFFFFF" stroke-width="1.5" stroke-linecap="round"/><path d="M15.6 3.5v3.1h-3.1" fill="none" stroke="#FFFFFF" stroke-width="1.5" stroke-linecap="round" stroke-linejoin="round"/></svg>"##,
            Self::Plus => r##"<svg width="20" height="20" viewBox="0 0 20 20" xmlns="http://www.w3.org/2000/svg"><path d="M10 4.3v11.4M4.3 10h11.4" fill="none" stroke="#FFFFFF" stroke-width="1.6" stroke-linecap="round"/></svg>"##,
            Self::Trash => r##"<svg width="20" height="20" viewBox="0 0 20 20" xmlns="http://www.w3.org/2000/svg"><path d="M4.2 5.6h11.6M7.6 5.6V4.2c0-.5.4-.9.9-.9h3.0c.5 0 .9.4.9.9v1.4M5.6 5.8l.7 9.5c.05.75.65 1.3 1.4 1.3h4.6c.75 0 1.35-.55 1.4-1.3l.7-9.5" fill="none" stroke="#FFFFFF" stroke-width="1.4" stroke-linecap="round" stroke-linejoin="round"/></svg>"##,
            Self::Folder => r##"<svg width="20" height="20" viewBox="0 0 20 20" xmlns="http://www.w3.org/2000/svg"><path d="M2.6 5.5c0-.9.7-1.6 1.6-1.6h3.5l1.6 1.7h6.5c.9 0 1.6.7 1.6 1.6v7.1c0 .9-.7 1.6-1.6 1.6H4.2c-.9 0-1.6-.7-1.6-1.6V5.5z" fill="none" stroke="#FFFFFF" stroke-width="1.45" stroke-linejoin="round"/></svg>"##,
            Self::Link => r##"<svg width="20" height="20" viewBox="0 0 20 20" xmlns="http://www.w3.org/2000/svg"><path d="M8.4 11.6l3.2-3.2M7.2 13.8l-1.3 1.3a2.7 2.7 0 0 1-3.8-3.8l2.1-2.1a2.7 2.7 0 0 1 3.8 0M12.8 6.2l1.3-1.3a2.7 2.7 0 0 1 3.8 3.8l-2.1 2.1a2.7 2.7 0 0 1-3.8 0" fill="none" stroke="#FFFFFF" stroke-width="1.5" stroke-linecap="round"/></svg>"##,
            Self::Search => r##"<svg width="20" height="20" viewBox="0 0 20 20" xmlns="http://www.w3.org/2000/svg"><circle cx="8.8" cy="8.8" r="5.1" fill="none" stroke="#FFFFFF" stroke-width="1.5"/><line x1="12.6" y1="12.6" x2="16.4" y2="16.4" stroke="#FFFFFF" stroke-width="1.6" stroke-linecap="round"/></svg>"##,
            Self::Xmark => r##"<svg width="20" height="20" viewBox="0 0 20 20" xmlns="http://www.w3.org/2000/svg"><path d="M5.4 5.4l9.2 9.2M14.6 5.4l-9.2 9.2" fill="none" stroke="#FFFFFF" stroke-width="1.55" stroke-linecap="round"/></svg>"##,
            Self::Checkmark => r##"<svg width="20" height="20" viewBox="0 0 20 20" xmlns="http://www.w3.org/2000/svg"><path d="M4.2 10.5l3.8 3.8 7.8-8.2" fill="none" stroke="#FFFFFF" stroke-width="1.75" stroke-linecap="round" stroke-linejoin="round"/></svg>"##,
            Self::ChevronRight => r##"<svg width="20" height="20" viewBox="0 0 20 20" xmlns="http://www.w3.org/2000/svg"><path d="M7.5 4.8L12.7 10l-5.2 5.2" fill="none" stroke="#FFFFFF" stroke-width="1.6" stroke-linecap="round" stroke-linejoin="round"/></svg>"##,
            Self::ChevronDown => r##"<svg width="20" height="20" viewBox="0 0 20 20" xmlns="http://www.w3.org/2000/svg"><path d="M4.8 7.5L10 12.7l5.2-5.2" fill="none" stroke="#FFFFFF" stroke-width="1.6" stroke-linecap="round" stroke-linejoin="round"/></svg>"##,
            Self::PopUpChevrons => r##"<svg width="20" height="20" viewBox="0 0 20 20" xmlns="http://www.w3.org/2000/svg"><path d="M6.8 7.6L10 4.4l3.2 3.2M6.8 12.4L10 15.6l3.2-3.2" fill="none" stroke="#FFFFFF" stroke-width="1.55" stroke-linecap="round" stroke-linejoin="round"/></svg>"##,
            Self::Sun => r##"<svg width="20" height="20" viewBox="0 0 20 20" xmlns="http://www.w3.org/2000/svg"><circle cx="10" cy="10" r="3.4" fill="none" stroke="#FFFFFF" stroke-width="1.45"/><path d="M10 2.5v1.9M10 15.6v1.9M2.5 10h1.9M15.6 10h1.9M4.7 4.7l1.3 1.3M14.0 14.0l1.3 1.3M15.3 4.7l-1.3 1.3M6.0 14.0l-1.3 1.3" stroke="#FFFFFF" stroke-width="1.45" stroke-linecap="round"/></svg>"##,
            Self::Moon => r##"<svg width="20" height="20" viewBox="0 0 20 20" xmlns="http://www.w3.org/2000/svg"><path d="M14.9 12.8A6.2 6.2 0 0 1 7.2 5.1a6.2 6.2 0 1 0 7.7 7.7z" fill="none" stroke="#FFFFFF" stroke-width="1.45" stroke-linejoin="round"/></svg>"##,
            Self::Shield => r##"<svg width="20" height="20" viewBox="0 0 20 20" xmlns="http://www.w3.org/2000/svg"><path d="M10 2.6l6.1 2.4v4.6c0 4.0-2.6 6.8-6.1 8.0-3.5-1.2-6.1-4.0-6.1-8.0V5.0L10 2.6z" fill="none" stroke="#FFFFFF" stroke-width="1.45" stroke-linejoin="round"/></svg>"##,
            Self::Copy => r##"<svg width="20" height="20" viewBox="0 0 20 20" xmlns="http://www.w3.org/2000/svg"><rect x="7.2" y="6.8" width="8.6" height="9.6" rx="1.6" fill="none" stroke="#FFFFFF" stroke-width="1.4"/><path d="M5.6 13.4H4.8c-.8 0-1.4-.6-1.4-1.4V4.8c0-.8.6-1.4 1.4-1.4h6.4c.8 0 1.4.6 1.4 1.4v.8" fill="none" stroke="#FFFFFF" stroke-width="1.4" stroke-linecap="round"/></svg>"##,
            Self::Layers => r##"<svg width="20" height="20" viewBox="0 0 20 20" xmlns="http://www.w3.org/2000/svg"><path d="M10 3.2L17.2 7.0 10 10.8 2.8 7.0 10 3.2z" fill="none" stroke="#FFFFFF" stroke-width="1.4" stroke-linejoin="round"/><path d="M3.2 10.4L10 14.0l6.8-3.6M3.2 13.6L10 17.2l6.8-3.6" fill="none" stroke="#FFFFFF" stroke-width="1.4" stroke-linecap="round" stroke-linejoin="round"/></svg>"##,
            Self::MoreHorizontal => r##"<svg width="20" height="20" viewBox="0 0 20 20" xmlns="http://www.w3.org/2000/svg"><circle cx="4.8" cy="10" r="1.45" fill="#FFFFFF"/><circle cx="10" cy="10" r="1.45" fill="#FFFFFF"/><circle cx="15.2" cy="10" r="1.45" fill="#FFFFFF"/></svg>"##,
            Self::Pause => r##"<svg width="20" height="20" viewBox="0 0 20 20" xmlns="http://www.w3.org/2000/svg"><rect x="5.4" y="4.2" width="3.0" height="11.6" rx="1.0" fill="#FFFFFF"/><rect x="11.6" y="4.2" width="3.0" height="11.6" rx="1.0" fill="#FFFFFF"/></svg>"##,
            Self::GripVertical => r##"<svg width="20" height="20" viewBox="0 0 20 20" xmlns="http://www.w3.org/2000/svg"><circle cx="7.6" cy="5.6" r="1.15" fill="#FFFFFF"/><circle cx="12.4" cy="5.6" r="1.15" fill="#FFFFFF"/><circle cx="7.6" cy="10" r="1.15" fill="#FFFFFF"/><circle cx="12.4" cy="10" r="1.15" fill="#FFFFFF"/><circle cx="7.6" cy="14.4" r="1.15" fill="#FFFFFF"/><circle cx="12.4" cy="14.4" r="1.15" fill="#FFFFFF"/></svg>"##,
            Self::LayoutGrid => r##"<svg width="20" height="20" viewBox="0 0 20 20" xmlns="http://www.w3.org/2000/svg"><rect x="3.2" y="3.2" width="5.6" height="5.6" rx="1.4" fill="none" stroke="#FFFFFF" stroke-width="1.45"/><rect x="11.2" y="3.2" width="5.6" height="5.6" rx="1.4" fill="none" stroke="#FFFFFF" stroke-width="1.45"/><rect x="3.2" y="11.2" width="5.6" height="5.6" rx="1.4" fill="none" stroke="#FFFFFF" stroke-width="1.45"/><rect x="11.2" y="11.2" width="5.6" height="5.6" rx="1.4" fill="none" stroke="#FFFFFF" stroke-width="1.45"/></svg>"##,
            Self::List => r##"<svg width="20" height="20" viewBox="0 0 20 20" xmlns="http://www.w3.org/2000/svg"><circle cx="4.2" cy="5.5" r="1.1" fill="#FFFFFF"/><line x1="7.5" y1="5.5" x2="16.8" y2="5.5" stroke="#FFFFFF" stroke-width="1.5" stroke-linecap="round"/><circle cx="4.2" cy="10" r="1.1" fill="#FFFFFF"/><line x1="7.5" y1="10" x2="16.8" y2="10" stroke="#FFFFFF" stroke-width="1.5" stroke-linecap="round"/><circle cx="4.2" cy="14.5" r="1.1" fill="#FFFFFF"/><line x1="7.5" y1="14.5" x2="16.8" y2="14.5" stroke="#FFFFFF" stroke-width="1.5" stroke-linecap="round"/></svg>"##,
        }
    }
}

#[derive(Clone, Default)]
struct SfIconCache {
    entries: Arc<Mutex<FxHashMap<(SfIcon, u32), TextureHandle>>>,
}

fn snap_rect(rect: Rect, size_pt: f32, ppp: f32) -> (Rect, u32) {
    let ppp = ppp.clamp(1.0, 4.0);
    let px = (size_pt * ppp).round().clamp(12.0, 128.0) as u32;
    let snapped_w = px as f32 / ppp;
    let min_x = ((rect.center().x - snapped_w * 0.5) * ppp).round() / ppp;
    let min_y = ((rect.center().y - snapped_w * 0.5) * ppp).round() / ppp;
    (
        Rect::from_min_size(Pos2::new(min_x, min_y), Vec2::splat(snapped_w)),
        px,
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

/// Paints an SF-Symbols-style glyph inside `rect` hardware-tinted to `color`.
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

/// Paints a macOS Sonoma System Settings-style rounded icon badge (`20×20` squircle in `badge_bg`
/// with crisp white SF symbol inside).
pub fn paint_macos_nav_badge(
    painter: &Painter,
    rect: Rect,
    badge_bg: Color32,
    glyph_color: Color32,
    icon: SfIcon,
) {
    let r = (rect.width().min(rect.height()) * 0.24).round().clamp(4.0, 8.0) as u8;
    painter.rect_filled(rect, CornerRadius::same(r), badge_bg);
    paint_sf_icon(painter, rect.shrink(rect.width() * 0.19), icon, glyph_color);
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
    use super::{SfIcon, decode_embedded_app_icon, rasterize_svg};

    #[test]
    fn all_sf_icons_and_embedded_logo_decode_cleanly() {
        assert!(decode_embedded_app_icon().is_some());
        for &ic in SfIcon::ALL {
            let img = rasterize_svg(ic.svg(), 32);
            assert!(img.is_some(), "failed rasterizing {ic:?}");
        }
    }
}
