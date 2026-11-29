//! Embedded official OrionXn brand kit SVG assets (read-only from `docs/brand/kit/pinwheel/`).

use orion_config::ThemeMode;

/// Horizontal dark lockup (`orionxn-horizontal-dark.svg`) for the HUD top bar.
pub const ORIONXN_LOCKUP_HORIZONTAL_DARK_SVG: &[u8] =
    include_bytes!("../../../docs/brand/kit/pinwheel/orionxn-horizontal-dark.svg");

/// Horizontal light lockup (`orionxn-horizontal.svg`) for the Light-mode HUD top bar.
pub const ORIONXN_LOCKUP_HORIZONTAL_LIGHT_SVG: &[u8] =
    include_bytes!("../../../docs/brand/kit/pinwheel/orionxn-horizontal.svg");

/// Full pinwheel symbol (`orionxn-symbol-dark.svg`) for heights >= 48 px.
pub const ORIONXN_SYMBOL_SVG: &[u8] =
    include_bytes!("../../../docs/brand/kit/pinwheel/orionxn-symbol-dark.svg");

/// Full pinwheel symbol on light background (`orionxn-symbol.svg`).
pub const ORIONXN_SYMBOL_LIGHT_BG_SVG: &[u8] =
    include_bytes!("../../../docs/brand/kit/pinwheel/orionxn-symbol.svg");

/// Simplified small-cut pinwheel symbol (`orionxn-symbol-small-dark.svg`) for heights < 48 px.
pub const ORIONXN_SYMBOL_SMALL_SVG: &[u8] =
    include_bytes!("../../../docs/brand/kit/pinwheel/orionxn-symbol-small-dark.svg");

/// Returns the canonical horizontal lockup SVG bytes for the requested [`ThemeMode`].
pub const fn lockup_horizontal_svg_for_mode(mode: ThemeMode) -> &'static [u8] {
    match mode {
        ThemeMode::Dark => ORIONXN_LOCKUP_HORIZONTAL_DARK_SVG,
        ThemeMode::Light => ORIONXN_LOCKUP_HORIZONTAL_LIGHT_SVG,
    }
}

/// Brand symbol variant selected according to pinwheel guide minimum size rules.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum LogoVariant {
    /// Full pinwheel symbol (`>= 48 px`).
    Symbol,
    /// Small simplified cut (`< 48 px`).
    SymbolSmall,
}

/// Selects the appropriate symbol variant for a given rendered height in pixels.
pub fn logo_variant_for_height(height_px: f32) -> LogoVariant {
    if height_px >= 48.0 {
        LogoVariant::Symbol
    } else {
        LogoVariant::SymbolSmall
    }
}
