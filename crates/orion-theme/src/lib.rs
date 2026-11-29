//! # OrionXn Theme
//!
//! Brand-derived dark-mode HUD design tokens (`#020202` canvas, `#0A0A0A` cells, `#161616` elevated,
//! `#2A2A2A` hairlines, `#8C4AF0` violet / `#B993FF` lavender), WCAG 2.1 contrast-guaranteed text,
//! concentric radii math, and personality mood palette resolvers for OrionXn GPUI.

pub mod accents;
pub mod brand;
pub mod brand_assets;
pub mod color;
pub mod fonts;
pub mod icons;
pub mod mood;
pub mod radii;
pub mod spacing;
pub mod surfaces;
pub mod typography;

#[cfg(test)]
mod tests;

pub use accents::{AccentTokens, PowerSeverity, StatusSeverity, TemperatureSeverity};
pub use brand::BrandTokens;
pub use brand_assets::{
    LogoVariant, ORIONXN_LOCKUP_HORIZONTAL_DARK_SVG, ORIONXN_LOCKUP_HORIZONTAL_LIGHT_SVG,
    ORIONXN_SYMBOL_LIGHT_BG_SVG, ORIONXN_SYMBOL_SMALL_SVG, ORIONXN_SYMBOL_SVG,
    lockup_horizontal_svg_for_mode, logo_variant_for_height,
};
pub use color::Color;
pub use fonts::{EMBEDDED_FONTS, embedded_font_cows, resolve_typography};
pub use icons::{HudIcon, OrionAssets};
pub use mood::{MoodPalette, resolve_mood_palette, resolve_mood_palette_str};
pub use orion_config::ThemeMode;
pub use radii::{
    RadiiTokens, concentric_inner_px, concentric_inner_radius, concentric_outer_px,
    concentric_outer_radius,
};
pub use spacing::SpacingTokens;
pub use surfaces::SurfaceTokens;
pub use typography::{TextTokens, TypographyTokens, tabular_nums_feature};

use gpui::{Hsla, Pixels};

/// Canonical WCAG AA light-mode brand palette (Manual de Marca §3.2 / §3.5 / S15).
pub const fn brand_tokens_light() -> BrandTokens {
    BrandTokens {
        canvas: Color::from_hex(0xF4F4F6),
        cell: Color::from_hex(0xFFFFFF),
        elevated: Color::from_hex(0xEAECEF),
        track: Color::from_hex(0xD4D4D8),
        line: Color::from_hex(0xD4D4D8),
        fg: Color::from_hex(0x161616),
        muted: Color::from_hex(0x55535A),
        violet: Color::from_hex(0x8C4AF0),
        violet_deep: Color::from_hex(0x6136A1),
        lavender: Color::from_hex(0x6136A1),
        ok: Color::from_hex(0x15803D),
        warn: Color::from_hex(0xB45309),
        bad: Color::from_hex(0xC81E3A),
    }
}

/// Resolves the [`BrandTokens`] palette for the requested [`ThemeMode`].
pub const fn brand_tokens_for_mode(mode: ThemeMode) -> BrandTokens {
    match mode {
        ThemeMode::Dark => BrandTokens::new(),
        ThemeMode::Light => brand_tokens_light(),
    }
}

/// Central OrionXn HUD theme holding brand tokens, surfaces, accents, radii, typography, and spacing.
#[derive(Debug, Clone, Copy, PartialEq, Default)]
pub struct OrionTheme {
    pub brand: BrandTokens,
    pub surfaces: SurfaceTokens,
    pub accents: AccentTokens,
    pub text: TextTokens,
    pub radii: RadiiTokens,
    pub typography: TypographyTokens,
    pub spacing: SpacingTokens,
}

impl OrionTheme {
    /// Creates a new default Orion HUD theme instance (Dark mode).
    pub fn new() -> Self {
        Self::default()
    }

    /// Creates a theme configured with embedded Geist fonts (`true`) or Windows Plan B (`false`).
    pub fn with_fonts_loaded(fonts_loaded: bool) -> Self {
        Self::for_mode(ThemeMode::Dark, fonts_loaded)
    }

    /// Creates a theme for the given [`ThemeMode`] (`Dark` or `Light`) and font availability.
    pub fn for_mode(mode: ThemeMode, fonts_loaded: bool) -> Self {
        let brand = brand_tokens_for_mode(mode);
        Self {
            brand,
            surfaces: SurfaceTokens::from_brand(&brand),
            accents: AccentTokens::from_brand(&brand),
            text: TextTokens::from_brand(&brand),
            radii: RadiiTokens::default(),
            typography: resolve_typography(fonts_loaded),
            spacing: SpacingTokens::default(),
        }
    }

    /// Returns the active [`ThemeMode`] (`Dark` or `Light`) derived from the brand canvas token.
    pub const fn mode(&self) -> ThemeMode {
        let light_canvas = brand_tokens_light().canvas;
        if self.brand.canvas.r == light_canvas.r
            && self.brand.canvas.g == light_canvas.g
            && self.brand.canvas.b == light_canvas.b
        {
            ThemeMode::Light
        } else {
            ThemeMode::Dark
        }
    }

    // --- Semantic Brand Accessors (Manual de Marca v1.0) ---

    /// Canvas background (`#020202` Dark / `#F4F4F6` Light).
    pub fn canvas(&self) -> Hsla {
        self.brand.canvas_hsla()
    }

    /// Cell background surface (`#0A0A0A` Dark / `#FFFFFF` Light).
    pub fn cell(&self) -> Hsla {
        self.brand.cell_hsla()
    }

    /// Elevated surface for active elements and cards (`#161616` Dark / `#EAECEF` Light).
    pub fn elevated(&self) -> Hsla {
        self.brand.elevated_hsla()
    }

    /// Progress bar track surface (`#262626` Dark / `#D4D4D8` Light).
    pub fn track(&self) -> Hsla {
        self.brand.track_hsla()
    }

    /// 1 px divider hairline line (`#2A2A2A` Dark / `#D4D4D8` Light).
    pub fn line(&self) -> Hsla {
        self.brand.line_hsla()
    }

    /// Soft internal cell divider (`#1C1A1F` Dark / `#E4E4E8` Light).
    pub fn line_soft(&self) -> Hsla {
        match self.mode() {
            ThemeMode::Dark => Color::from_hex(0x1C1A1F).to_gpui_hsla(),
            ThemeMode::Light => Color::from_hex(0xE4E4E8).to_gpui_hsla(),
        }
    }

    /// Decorative dim grey (`#55535A` Dark / `#8A8A8E` Light, only for corner marks and dashed cap line).
    pub fn dim_decor(&self) -> Hsla {
        match self.mode() {
            ThemeMode::Dark => Color::from_hex(0x55535A).to_gpui_hsla(),
            ThemeMode::Light => Color::from_hex(0x8A8A8E).to_gpui_hsla(),
        }
    }

    /// Pure white text reserved for contrast on `#8C4AF0` primary buttons (`#FFFFFF`).
    pub fn on_violet(&self) -> Hsla {
        Color::from_hex(0xFFFFFF).to_gpui_hsla()
    }

    /// Primary foreground text (`#E6E6E6`).
    pub fn fg(&self) -> Hsla {
        self.brand.fg_hsla()
    }

    /// Muted secondary text and metadata (`#8A8A8E`).
    pub fn muted(&self) -> Hsla {
        self.brand.muted_hsla()
    }

    /// Brand violet accent for graphics, primary button, focus (`#8C4AF0`).
    pub fn accent(&self) -> Hsla {
        self.brand.violet_hsla()
    }

    /// Brand deep violet accent for gradients and pressed states (`#6136A1`).
    pub fn violet_deep(&self) -> Hsla {
        self.brand.violet_deep_hsla()
    }

    /// Focus ring stroke (`#8C4AF0`).
    pub fn focus_ring(&self) -> Hsla {
        self.brand.violet_hsla()
    }

    /// Brand lavender accent for violet text on dark background (`#B993FF`).
    pub fn accent_text(&self) -> Hsla {
        self.brand.lavender_hsla()
    }

    /// Brand lavender accent (`#B993FF`).
    pub fn lavender(&self) -> Hsla {
        self.brand.lavender_hsla()
    }

    /// Status nominal / ok (`#3DD68C`).
    pub fn ok(&self) -> Hsla {
        self.brand.ok_hsla()
    }

    /// Status warning (`#F5A524`).
    pub fn warn(&self) -> Hsla {
        self.brand.warn_hsla()
    }

    /// Status critical / bad (`#F04E5E`).
    pub fn bad(&self) -> Hsla {
        self.brand.bad_hsla()
    }

    // --- Telemetry Severity Resolvers ---

    /// Classifies power draw relative to PSU safe cap (e.g. 270W).
    pub fn power_severity(&self, watts: f32, safe_cap_w: f32) -> PowerSeverity {
        PowerSeverity::from_watts(watts, safe_cap_w)
    }

    /// Resolves the power severity GPUI Hsla color.
    pub fn power_severity_color(&self, watts: f32, safe_cap_w: f32) -> Hsla {
        self.power_severity(watts, safe_cap_w)
            .color_hsla(&self.accents)
    }

    /// Classifies GPU temperature into thermal severity brackets (<75 nominal, 75..=84 warning, >=85 critical).
    pub fn temp_severity(&self, celsius: u32) -> TemperatureSeverity {
        TemperatureSeverity::from_celsius(celsius)
    }

    /// Resolves the temperature severity GPUI Hsla color.
    pub fn temp_severity_color(&self, celsius: u32) -> Hsla {
        self.temp_severity(celsius).color_hsla(&self.accents)
    }

    // --- Spacing Accessors (GPUI Pixels) ---

    /// Hairline / micro gap (`2px`).
    pub fn space_xxs(&self) -> Pixels {
        self.spacing.xxs
    }

    /// Tight gap / small badge padding (`4px`).
    pub fn space_xs(&self) -> Pixels {
        self.spacing.xs
    }

    /// Compact gap / standard inner padding (`8px`).
    pub fn space_sm(&self) -> Pixels {
        self.spacing.sm
    }

    /// Medium gap / standard panel padding (`12px`).
    pub fn space_md(&self) -> Pixels {
        self.spacing.md
    }

    /// Large gap / container margin (`16px`).
    pub fn space_lg(&self) -> Pixels {
        self.spacing.lg
    }

    /// Extra large gap / section spacing (`20px`).
    pub fn space_xl(&self) -> Pixels {
        self.spacing.xl
    }

    /// 2X Large gap / drawer and modal padding (`24px`).
    pub fn space_xxl(&self) -> Pixels {
        self.spacing.xxl
    }

    /// Major section boundary spacing (`32px`).
    pub fn space_section(&self) -> Pixels {
        self.spacing.section
    }

    // --- Radii Helpers ---

    /// Computes concentric outer radius for a nested container.
    pub fn concentric_outer_px(&self, inner: Pixels, padding: Pixels) -> Pixels {
        concentric_outer_px(inner, padding)
    }

    /// Computes concentric inner radius for a nested child.
    pub fn concentric_inner_px(&self, outer: Pixels, padding: Pixels) -> Pixels {
        concentric_inner_px(outer, padding)
    }
}
