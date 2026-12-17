//! Minimalist Apple macOS (`macOS Light` / `macOS Dark`) color tokens matching
//! `ClashCraft_UI_Redesign.figcraft`.

use egui::Color32;

#[derive(Clone, Copy, Debug)]
pub struct XcodeTheme {
    pub is_dark: bool,
    /// `surface/sidebar`: `#EEEEF2` Light / `#1E1F23` Dark.
    pub sidebar_bg: Color32,
    /// `surface/canvas`: `#FFFFFF` Light / `#18191C` Dark.
    pub window_bg: Color32,
    /// `surface/toolbar`: `#F6F6F9` Light / `#232429` Dark.
    pub toolbar_bg: Color32,
    /// `surface/well`: `#F6F7FA` Light / `#151619` Dark.
    pub well_bg: Color32,
    /// `surface/card`: `#FFFFFF` Light / `#202126` Dark.
    pub card_bg: Color32,
    /// `surface/table-alt`: `#FAFAFC` Light / `#1C1D22` Dark.
    pub table_alt_row: Color32,
    /// `surface/popover`: `#FFFFFF` (99%) Light / `#292A30` (99%) Dark.
    pub popover_bg: Color32,
    /// `fill/subtle`: `rgba(0,0,0,0.048)` Light / `rgba(255,255,255,0.068)` Dark.
    pub subtle_bg: Color32,
    /// `fill/hover`: `rgba(0,0,0,0.078)` Light / `rgba(255,255,255,0.105)` Dark.
    pub hover_bg: Color32,
    /// `fill/seg-track`: `#E6E7EC` Light / `#15161A` Dark.
    pub segmented_track: Color32,
    /// `fill/seg-thumb`: `#FFFFFF` Light / `#363840` Dark.
    pub segmented_thumb: Color32,
    /// `fill/switch-off`: `#DCDDE3` Light / `#393B43` Dark.
    pub switch_off: Color32,
    /// Standard bordered button fill.
    pub button_bg: Color32,
    /// `border/control`: `#D2D4DC` Light / `#3C3E47` Dark.
    pub button_border: Color32,
    /// TextField fill.
    pub input_bg: Color32,
    /// TextField resting `1px` border (`border/control`).
    pub input_border: Color32,
    /// `border/hairline`: `rgba(0,0,0,0.088)` Light / `rgba(255,255,255,0.085)` Dark.
    pub hairline: Color32,
    /// `border/card`: `#E3E4EA` Light / `#2D2F37` Dark.
    pub card_border: Color32,
    /// `border/popover`: `#D6D8E0` Light / `#3E404A` Dark.
    pub popover_border: Color32,
    /// `text/primary`: `#1D1D1F` Light / `#F2F2F7` Dark.
    pub label: Color32,
    /// `text/secondary`: `#5E5E66` Light / `#9E9EA8` Dark.
    pub secondary_label: Color32,
    /// `text/tertiary`: `#8E8E96` Light / `#696973` Dark.
    pub tertiary_label: Color32,
    /// `accent/blue`: `#007AFF` Light / `#0A84FF` Dark.
    pub accent: Color32,
    pub accent_hover: Color32,
    /// `accent/soft`: `rgba(0,122,255,0.10)` Light / `rgba(10,132,255,0.17)` Dark.
    pub accent_soft: Color32,
    /// Focus ring halo around active inputs.
    pub focus_ring: Color32,
    /// `status/ok`: `#28CD41` Light / `#30D158` Dark.
    pub green: Color32,
    /// `status/ok-text`: `#187938` Light / `#30D158` Dark.
    pub ok_text: Color32,
    /// `status/warn`: `#F08A00` Light / `#FF9F0A` Dark.
    pub orange: Color32,
    /// `status/warn-text`: `#B25900` Light / `#FF9F0A` Dark.
    pub warn_text: Color32,
    /// `status/danger`: `#E0281E` Light / `#FF453A` Dark.
    pub red: Color32,
    /// `status/danger-text`: `#C81E17` Light / `#FF5449` Dark.
    pub danger_text: Color32,
    /// `accent/indigo`: `#5856D6` Light / `#6E6CE8` Dark.
    pub indigo: Color32,
    /// `status/purple`: `#8E38C2` Light / `#BF5AF2` Dark.
    pub purple: Color32,
}

impl XcodeTheme {
    #[must_use]
    pub const fn new(is_dark: bool) -> Self {
        if is_dark {
            Self::dark()
        } else {
            Self::light()
        }
    }

    #[must_use]
    pub const fn light() -> Self {
        Self {
            is_dark: false,
            sidebar_bg: Color32::from_rgb(0xEE, 0xEE, 0xF2),
            window_bg: Color32::from_rgb(0xFF, 0xFF, 0xFF),
            toolbar_bg: Color32::from_rgb(0xF6, 0xF6, 0xF9),
            well_bg: Color32::from_rgb(0xF6, 0xF7, 0xFA),
            card_bg: Color32::from_rgb(0xFF, 0xFF, 0xFF),
            table_alt_row: Color32::from_rgb(0xFA, 0xFA, 0xFC),
            popover_bg: Color32::from_rgba_premultiplied(0xFC, 0xFC, 0xFC, 0xFC),
            subtle_bg: Color32::from_rgba_premultiplied(0x00, 0x00, 0x00, 0x0C),
            hover_bg: Color32::from_rgba_premultiplied(0x00, 0x00, 0x00, 0x14),
            segmented_track: Color32::from_rgb(0xE6, 0xE7, 0xEC),
            segmented_thumb: Color32::from_rgb(0xFF, 0xFF, 0xFF),
            switch_off: Color32::from_rgb(0xDC, 0xDD, 0xE3),
            button_bg: Color32::from_rgb(0xFF, 0xFF, 0xFF),
            button_border: Color32::from_rgb(0xD2, 0xD4, 0xDC),
            input_bg: Color32::from_rgb(0xFF, 0xFF, 0xFF),
            input_border: Color32::from_rgb(0xD2, 0xD4, 0xDC),
            hairline: Color32::from_rgba_premultiplied(0x00, 0x00, 0x00, 0x16),
            card_border: Color32::from_rgb(0xE3, 0xE4, 0xEA),
            popover_border: Color32::from_rgb(0xD6, 0xD8, 0xE0),
            label: Color32::from_rgb(0x1D, 0x1D, 0x1F),
            secondary_label: Color32::from_rgb(0x5E, 0x5E, 0x66),
            tertiary_label: Color32::from_rgb(0x8E, 0x8E, 0x96),
            accent: Color32::from_rgb(0x00, 0x7A, 0xFF),
            accent_hover: Color32::from_rgb(0x00, 0x69, 0xDB),
            accent_soft: Color32::from_rgba_premultiplied(0x00, 0x0C, 0x1A, 0x1A),
            focus_ring: Color32::from_rgba_premultiplied(0x00, 0x2B, 0x59, 0x59),
            green: Color32::from_rgb(0x28, 0xCD, 0x41),
            ok_text: Color32::from_rgb(0x18, 0x79, 0x38),
            orange: Color32::from_rgb(0xF0, 0x8A, 0x00),
            warn_text: Color32::from_rgb(0xB2, 0x59, 0x00),
            red: Color32::from_rgb(0xE0, 0x28, 0x1E),
            danger_text: Color32::from_rgb(0xC8, 0x1E, 0x17),
            indigo: Color32::from_rgb(0x58, 0x56, 0xD6),
            purple: Color32::from_rgb(0x8E, 0x38, 0xC2),
        }
    }

    #[must_use]
    pub const fn dark() -> Self {
        Self {
            is_dark: true,
            sidebar_bg: Color32::from_rgb(0x1E, 0x1F, 0x23),
            window_bg: Color32::from_rgb(0x18, 0x19, 0x1C),
            toolbar_bg: Color32::from_rgb(0x23, 0x24, 0x29),
            well_bg: Color32::from_rgb(0x15, 0x16, 0x19),
            card_bg: Color32::from_rgb(0x20, 0x21, 0x26),
            table_alt_row: Color32::from_rgb(0x1C, 0x1D, 0x22),
            popover_bg: Color32::from_rgba_premultiplied(0x29, 0x2A, 0x30, 0xFC),
            subtle_bg: Color32::from_rgba_premultiplied(0x11, 0x11, 0x11, 0x11),
            hover_bg: Color32::from_rgba_premultiplied(0x1B, 0x1B, 0x1B, 0x1B),
            segmented_track: Color32::from_rgb(0x15, 0x16, 0x1A),
            segmented_thumb: Color32::from_rgb(0x36, 0x38, 0x40),
            switch_off: Color32::from_rgb(0x39, 0x3B, 0x43),
            button_bg: Color32::from_rgb(0x28, 0x29, 0x30),
            button_border: Color32::from_rgb(0x3C, 0x3E, 0x47),
            input_bg: Color32::from_rgb(0x1A, 0x1B, 0x20),
            input_border: Color32::from_rgb(0x3C, 0x3E, 0x47),
            hairline: Color32::from_rgba_premultiplied(0x16, 0x16, 0x16, 0x16),
            card_border: Color32::from_rgb(0x2D, 0x2F, 0x37),
            popover_border: Color32::from_rgb(0x3E, 0x40, 0x4A),
            label: Color32::from_rgb(0xF2, 0xF2, 0xF7),
            secondary_label: Color32::from_rgb(0x9E, 0x9E, 0xA8),
            tertiary_label: Color32::from_rgb(0x69, 0x69, 0x73),
            accent: Color32::from_rgb(0x0A, 0x84, 0xFF),
            accent_hover: Color32::from_rgb(0x2E, 0x96, 0xFF),
            accent_soft: Color32::from_rgba_premultiplied(0x02, 0x16, 0x2B, 0x2B),
            focus_ring: Color32::from_rgba_premultiplied(0x04, 0x32, 0x60, 0x60),
            green: Color32::from_rgb(0x30, 0xD1, 0x58),
            ok_text: Color32::from_rgb(0x30, 0xD1, 0x58),
            orange: Color32::from_rgb(0xFF, 0x9F, 0x0A),
            warn_text: Color32::from_rgb(0xFF, 0x9F, 0x0A),
            red: Color32::from_rgb(0xFF, 0x45, 0x3A),
            danger_text: Color32::from_rgb(0xFF, 0x54, 0x49),
            indigo: Color32::from_rgb(0x6E, 0x6C, 0xE8),
            purple: Color32::from_rgb(0xBF, 0x5A, 0xF2),
        }
    }

    /// Returns the semantic text color for a proxy node latency in milliseconds.
    #[must_use]
    pub const fn latency_text_color(&self, delay_ms: Option<u32>, failed: bool) -> Color32 {
        if failed {
            return self.tertiary_label;
        }
        match delay_ms {
            Some(ms) if ms < 100 => self.ok_text,
            Some(ms) if ms < 350 => self.warn_text,
            Some(_) => self.danger_text,
            None => self.tertiary_label,
        }
    }
}

#[must_use]
pub fn alpha_tint(c: Color32, alpha: u8) -> Color32 {
    Color32::from_rgba_unmultiplied(c.r(), c.g(), c.b(), alpha)
}
