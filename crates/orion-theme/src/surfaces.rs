//! Brand-derived dark-mode surfaces and hairline borders for OrionXn GPUI HUD.

use crate::color::Color;
use gpui::Hsla;

/// Strict obsidian background surfaces and borders.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct SurfaceTokens {
    /// Deep void background for the application canvas (`#05070A`).
    pub bg_void: Color,
    /// Matte obsidian background for main panels and sections (`#0D1117`).
    pub bg_panel: Color,
    /// Elevated obsidian background for cards, modals, and drawers (`#161B22`).
    pub bg_elevated: Color,
    /// Subtle divider border (`rgba(255, 255, 255, 0.08)`).
    pub border_subtle: Color,
    /// Active interactive / hover border (`rgba(0, 229, 255, 0.40)`).
    pub border_active: Color,
    /// High-intensity focused neon border (`#00E5FF`).
    pub border_focus: Color,
    /// Elevated card surface (`#1B222D`).
    pub bg_card: Color,
    /// Input field background (`#080B10`).
    pub bg_input: Color,
    /// Ultra-thin frosted glass surface overlay (`rgba(255, 255, 255, 0.024)`).
    pub bg_glass: Color,
}

use crate::brand::BrandTokens;

impl Default for SurfaceTokens {
    fn default() -> Self {
        Self::from_brand(&BrandTokens::new())
    }
}

impl SurfaceTokens {
    /// Derives surface tokens from the active [`BrandTokens`] palette (Dark or Light).
    pub const fn from_brand(b: &BrandTokens) -> Self {
        Self {
            bg_void: b.canvas,
            bg_panel: b.cell,
            bg_elevated: b.elevated,
            border_subtle: b.line,
            border_active: b.violet,
            border_focus: b.violet,
            bg_card: b.elevated,
            bg_input: b.cell,
            bg_glass: b.elevated,
        }
    }
    /// Returns `bg_void` as GPUI `Hsla`.
    pub fn bg_void_hsla(&self) -> Hsla {
        self.bg_void.to_gpui_hsla()
    }

    /// Returns `bg_panel` as GPUI `Hsla`.
    pub fn bg_panel_hsla(&self) -> Hsla {
        self.bg_panel.to_gpui_hsla()
    }

    /// Returns `bg_elevated` as GPUI `Hsla`.
    pub fn bg_elevated_hsla(&self) -> Hsla {
        self.bg_elevated.to_gpui_hsla()
    }

    /// Returns `border_subtle` as GPUI `Hsla`.
    pub fn border_subtle_hsla(&self) -> Hsla {
        self.border_subtle.to_gpui_hsla()
    }

    /// Returns `border_active` as GPUI `Hsla`.
    pub fn border_active_hsla(&self) -> Hsla {
        self.border_active.to_gpui_hsla()
    }

    /// Returns `border_focus` as GPUI `Hsla`.
    pub fn border_focus_hsla(&self) -> Hsla {
        self.border_focus.to_gpui_hsla()
    }

    /// Returns `bg_card` as GPUI `Hsla`.
    pub fn bg_card_hsla(&self) -> Hsla {
        self.bg_card.to_gpui_hsla()
    }

    /// Returns `bg_input` as GPUI `Hsla`.
    pub fn bg_input_hsla(&self) -> Hsla {
        self.bg_input.to_gpui_hsla()
    }

    /// Returns `bg_glass` as GPUI `Hsla`.
    pub fn bg_glass_hsla(&self) -> Hsla {
        self.bg_glass.to_gpui_hsla()
    }
}
