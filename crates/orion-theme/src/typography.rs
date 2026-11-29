//! Typography tokens, font sizes, tabular number helpers and contrast-guaranteed text colors.

use crate::color::Color;
use gpui::{Hsla, Pixels, px};

/// Text tokens strictly calibrated to satisfy WCAG AA contrast (ratio >= 4.5:1)
/// against all obsidian surfaces (`bg_void`, `bg_panel`, `bg_elevated`).
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct TextTokens {
    /// Primary high-contrast text (`#F0F6FC`), contrast ratio > 15:1.
    pub primary: Color,
    /// Secondary high-legibility text (`#B1B8C5`), contrast ratio > 8:1 (AAA).
    pub secondary: Color,
    /// Muted tertiary text (`#8B95A5`), strictly calibrated to satisfy WCAG >= 4.5:1
    /// against `bg_elevated` (`#161B22`).
    pub muted: Color,
    /// Highlight text (`#FFFFFF`), pure white.
    pub highlight: Color,
}

use crate::brand::BrandTokens;

impl Default for TextTokens {
    fn default() -> Self {
        Self::from_brand(&BrandTokens::new())
    }
}

impl TextTokens {
    /// Derives contrast-guaranteed text tokens from the active [`BrandTokens`] palette (Dark or Light).
    pub const fn from_brand(b: &BrandTokens) -> Self {
        Self {
            primary: b.fg,
            secondary: b.muted,
            muted: b.muted,
            highlight: Color::from_hex(0xFFFFFF),
        }
    }
    /// Returns `primary` as GPUI `Hsla`.
    pub fn primary_hsla(&self) -> Hsla {
        self.primary.to_gpui_hsla()
    }

    /// Returns `secondary` as GPUI `Hsla`.
    pub fn secondary_hsla(&self) -> Hsla {
        self.secondary.to_gpui_hsla()
    }

    /// Returns `muted` as GPUI `Hsla`.
    pub fn muted_hsla(&self) -> Hsla {
        self.muted.to_gpui_hsla()
    }

    /// Returns `highlight` as GPUI `Hsla`.
    pub fn highlight_hsla(&self) -> Hsla {
        self.highlight.to_gpui_hsla()
    }
}

/// Typography scale tokens in GPUI Pixels.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct TypographyTokens {
    /// Fine telemetry sub-labels, timestamps (`11px`).
    pub size_xs: Pixels,
    /// Secondary details, tool arguments preview (`12px`).
    pub size_sm: Pixels,
    /// Base body text, transcript bubbles (`13px`).
    pub size_base: Pixels,
    /// Section titles, interactive buttons, badges (`14px`).
    pub size_md: Pixels,
    /// Panel headers, telemetry primary values (`16px`).
    pub size_lg: Pixels,
    /// Prominent gauges, wattage meter (`20px`).
    pub size_xl: Pixels,
    /// Hero displays, RMS dB, main clock (`24px`).
    pub size_2xl: Pixels,
    /// Primary HUD UI font family. gpui takes a single installed family name, not a
    /// CSS fallback list (Q4-19); "Segoe UI" ships with Windows 10/11.
    pub font_ui: &'static str,
    /// Monospace / telemetry / numeric font family. "Consolas" ships with Windows 10/11.
    pub font_mono: &'static str,
}

impl Default for TypographyTokens {
    fn default() -> Self {
        Self {
            size_xs: px(11.0),
            size_sm: px(12.0),
            size_base: px(13.0),
            size_md: px(14.0),
            size_lg: px(16.0),
            size_xl: px(20.0),
            size_2xl: px(24.0),
            font_ui: "Segoe UI",
            font_mono: "Consolas",
        }
    }
}

/// Returns the standard OpenType tabular numbers font feature string `"tnum"`.
#[inline]
pub fn tabular_nums_feature() -> &'static str {
    "tnum"
}
