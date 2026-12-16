//! Classic Apple SwiftUI / Xcode 15–16 (macOS Sonoma / Sequoia) color system.
//!
//! Explicitly avoids macOS 26 "Liquid Glass" effects (zero glossy refraction bubbles or floating
//! translucent pills) in favor of crisp hairlines, calm matte Xcode Navigator & Inspector surfaces,
//! inset grouped `Form(.grouped)` cards, and Apple HIG semantic system colors.

use egui::Color32;

#[derive(Clone, Copy, Debug)]
pub struct XcodeTheme {
    pub is_dark: bool,
    /// Left `NavigationSplitView` sidebar background (`#F2F3F6` Light / `#1E1F23` Dark).
    pub sidebar_bg: Color32,
    /// Main detail canvas background (`windowBackgroundColor`: `#F5F5F7` Light / `#18191C` Dark).
    pub window_bg: Color32,
    /// Unified Xcode top toolbar background (`#FAFAFC` Light / `#222327` Dark).
    pub toolbar_bg: Color32,
    /// Xcode iconic center LCD Activity Viewer capsule background.
    pub lcd_bg: Color32,
    /// Xcode center LCD Activity Viewer `1px` border.
    pub lcd_border: Color32,
    /// Inset grouped card / table surface (`controlBackgroundColor`: `#FFFFFF` Light / `#232429` Dark).
    pub card_bg: Color32,
    /// Alternate subtle row stripe for Xcode tables.
    pub table_alt_row: Color32,
    /// Elevated popover / modal sheet background.
    pub popover_bg: Color32,
    /// Subtle hover wash on rows and borderless buttons.
    pub hover_bg: Color32,
    /// Recessed track background for SwiftUI `Picker(.segmented)`.
    pub segmented_track: Color32,
    /// Active thumb card inside SwiftUI `Picker(.segmented)`.
    pub segmented_thumb: Color32,
    /// `.bordered` standard macOS push button surface.
    pub button_bg: Color32,
    /// `.bordered` standard macOS push button border.
    pub button_border: Color32,
    /// TextField `.roundedBorder` fill.
    pub input_bg: Color32,
    /// TextField `.roundedBorder` resting `1px` border.
    pub input_border: Color32,
    /// `1px` structural hairline divider (`separatorColor`).
    pub hairline: Color32,
    /// `1px` grouped card border.
    pub card_border: Color32,
    /// Primary text (`labelColor`).
    pub label: Color32,
    /// Secondary metadata text (`secondaryLabelColor`).
    pub secondary_label: Color32,
    /// Muted / placeholder text (`tertiaryLabelColor`).
    pub tertiary_label: Color32,
    /// Apple System Blue (`#007AFF` Light / `#0A84FF` Dark).
    pub accent: Color32,
    pub accent_hover: Color32,
    /// Soft `12%` accent tint wash.
    pub accent_soft: Color32,
    /// Apple `2.5px` focus ring halo (`rgba(0, 122, 255, 0.34)`).
    pub focus_ring: Color32,
    /// Apple System Green (`#34C759` / `#30D158`).
    pub green: Color32,
    /// Apple System Orange (`#FF9500` / `#FF9F0A`).
    pub orange: Color32,
    /// Apple System Red (`#FF3B30` / `#FF453A`).
    pub red: Color32,
    /// Apple System Indigo (`#5856D6` / `#5E5CE6`).
    pub indigo: Color32,
    /// Apple System Teal (`#30B0C7` / `#40C8E0`).
    pub teal: Color32,
    /// Apple System Purple (`#AF52DE` / `#BF5AF2`).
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
            sidebar_bg: Color32::from_rgb(0xF1, 0xF2, 0xF6),
            window_bg: Color32::from_rgb(0xF5, 0xF5, 0xF7),
            toolbar_bg: Color32::from_rgb(0xFA, 0xFA, 0xFC),
            lcd_bg: Color32::from_rgb(0xEC, 0xEE, 0xF3),
            lcd_border: Color32::from_rgb(0xD8, 0xDC, 0xE3),
            card_bg: Color32::from_rgb(0xFF, 0xFF, 0xFF),
            table_alt_row: Color32::from_rgb(0xF9, 0xF9, 0xFB),
            popover_bg: Color32::from_rgb(0xFF, 0xFF, 0xFF),
            hover_bg: Color32::from_rgba_premultiplied(0x00, 0x00, 0x00, 0x0B),
            segmented_track: Color32::from_rgb(0xE4, 0xE5, 0xEA),
            segmented_thumb: Color32::from_rgb(0xFF, 0xFF, 0xFF),
            button_bg: Color32::from_rgb(0xFF, 0xFF, 0xFF),
            button_border: Color32::from_rgb(0xD1, 0xD1, 0xD7),
            input_bg: Color32::from_rgb(0xFF, 0xFF, 0xFF),
            input_border: Color32::from_rgb(0xCE, 0xCE, 0xD4),
            hairline: Color32::from_rgb(0xDF, 0xDF, 0xE4),
            card_border: Color32::from_rgb(0xE1, 0xE1, 0xE6),
            label: Color32::from_rgb(0x1D, 0x1D, 0x1F),
            secondary_label: Color32::from_rgb(0x6E, 0x6E, 0x73),
            tertiary_label: Color32::from_rgb(0xA1, 0xA1, 0xA6),
            accent: Color32::from_rgb(0x00, 0x7A, 0xFF),
            accent_hover: Color32::from_rgb(0x00, 0x69, 0xDB),
            accent_soft: Color32::from_rgba_premultiplied(0x00, 0x12, 0x26, 0x1E),
            focus_ring: Color32::from_rgba_premultiplied(0x00, 0x2B, 0x59, 0x59),
            green: Color32::from_rgb(0x28, 0xB8, 0x4C),
            orange: Color32::from_rgb(0xF0, 0x8A, 0x00),
            red: Color32::from_rgb(0xFF, 0x3B, 0x30),
            indigo: Color32::from_rgb(0x58, 0x56, 0xD6),
            teal: Color32::from_rgb(0x00, 0x99, 0xB8),
            purple: Color32::from_rgb(0xAF, 0x52, 0xDE),
        }
    }

    #[must_use]
    pub const fn dark() -> Self {
        Self {
            is_dark: true,
            sidebar_bg: Color32::from_rgb(0x1E, 0x1F, 0x23),
            window_bg: Color32::from_rgb(0x17, 0x18, 0x1B),
            toolbar_bg: Color32::from_rgb(0x22, 0x23, 0x27),
            lcd_bg: Color32::from_rgb(0x17, 0x18, 0x1B),
            lcd_border: Color32::from_rgb(0x32, 0x34, 0x3B),
            card_bg: Color32::from_rgb(0x23, 0x24, 0x29),
            table_alt_row: Color32::from_rgb(0x20, 0x21, 0x26),
            popover_bg: Color32::from_rgb(0x2A, 0x2B, 0x31),
            hover_bg: Color32::from_rgba_premultiplied(0x14, 0x14, 0x16, 0x14),
            segmented_track: Color32::from_rgb(0x16, 0x17, 0x1A),
            segmented_thumb: Color32::from_rgb(0x37, 0x39, 0x41),
            button_bg: Color32::from_rgb(0x30, 0x32, 0x39),
            button_border: Color32::from_rgb(0x43, 0x45, 0x4E),
            input_bg: Color32::from_rgb(0x1A, 0x1B, 0x1F),
            input_border: Color32::from_rgb(0x3A, 0x3C, 0x44),
            hairline: Color32::from_rgb(0x2E, 0x30, 0x36),
            card_border: Color32::from_rgb(0x31, 0x33, 0x3A),
            label: Color32::from_rgb(0xF5, 0xF5, 0xF7),
            secondary_label: Color32::from_rgb(0x98, 0x98, 0xA0),
            tertiary_label: Color32::from_rgb(0x63, 0x63, 0x6A),
            accent: Color32::from_rgb(0x0A, 0x84, 0xFF),
            accent_hover: Color32::from_rgb(0x2E, 0x96, 0xFF),
            accent_soft: Color32::from_rgba_premultiplied(0x02, 0x19, 0x33, 0x33),
            focus_ring: Color32::from_rgba_premultiplied(0x04, 0x32, 0x60, 0x60),
            green: Color32::from_rgb(0x30, 0xD1, 0x58),
            orange: Color32::from_rgb(0xFF, 0x9F, 0x0A),
            red: Color32::from_rgb(0xFF, 0x45, 0x3A),
            indigo: Color32::from_rgb(0x5E, 0x5C, 0xE6),
            teal: Color32::from_rgb(0x40, 0xC8, 0xE0),
            purple: Color32::from_rgb(0xBF, 0x5A, 0xF2),
        }
    }

    /// Returns `(text_color, subtle_pill_bg)` for a proxy node latency in milliseconds.
    #[must_use]
    pub fn latency_colors(&self, delay_ms: Option<u32>, failed: bool) -> (Color32, Color32) {
        if failed {
            return (self.red, alpha_tint(self.red, if self.is_dark { 38 } else { 24 }));
        }
        match delay_ms {
            Some(ms) if ms < 150 => {
                (self.green, alpha_tint(self.green, if self.is_dark { 36 } else { 24 }))
            }
            Some(ms) if ms < 400 => {
                (self.orange, alpha_tint(self.orange, if self.is_dark { 38 } else { 24 }))
            }
            Some(_) => (self.red, alpha_tint(self.red, if self.is_dark { 38 } else { 24 })),
            None => (self.tertiary_label, self.hover_bg),
        }
    }
}

#[must_use]
pub fn alpha_tint(c: Color32, alpha: u8) -> Color32 {
    Color32::from_rgba_unmultiplied(c.r(), c.g(), c.b(), alpha)
}
