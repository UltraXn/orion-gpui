//! Semantic telemetry accents and hardware thresholds.

use crate::color::Color;
use gpui::Hsla;

/// Strict semantic telemetry accents matching Orion's hardware and safety rules.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct AccentTokens {
    /// Electric cyan (`#00E5FF`) - Primary HUD glow, continuous listening, active link.
    pub cyan: Color,
    /// Translucent cyan glow (`rgba(0, 229, 255, 0.25)`).
    pub cyan_glow: Color,
    /// Amber warning (`#FFB300`) - Near 270W cap (>= 245W), reconnecting, caution state.
    pub amber: Color,
    /// Translucent amber glow (`rgba(255, 179, 0, 0.25)`).
    pub amber_glow: Color,
    /// Crimson alert (`#FF3B5C`) - Critical >= 270W PSU cap violation, disconnect, barge-in / interrupted.
    pub crimson: Color,
    /// Translucent crimson glow (`rgba(255, 59, 92, 0.30)`).
    pub crimson_glow: Color,
    /// Emerald nominal (`#10B981`) - Healthy telemetry, stable connection, nominal PSU power.
    pub emerald: Color,
    /// Translucent emerald glow (`rgba(16, 185, 129, 0.25)`).
    pub emerald_glow: Color,
    /// Violet synth (`#A855F7`) - Orion speaking voice / synthetic waveform output.
    pub violet: Color,
    /// Sky blue (`#38BDF8`) - Data transfer, OS inspection node highlight.
    pub blue: Color,
}

use crate::brand::BrandTokens;

impl Default for AccentTokens {
    fn default() -> Self {
        Self::from_brand(&BrandTokens::new())
    }
}

impl AccentTokens {
    /// Derives semantic telemetry accents from the active [`BrandTokens`] palette (Dark or Light).
    pub const fn from_brand(b: &BrandTokens) -> Self {
        Self {
            cyan: b.violet,
            cyan_glow: Color::from_hex_alpha(0x8C4AF0, 0.0),
            amber: b.warn,
            amber_glow: Color::from_hex_alpha(0xF5A524, 0.0),
            crimson: b.bad,
            crimson_glow: Color::from_hex_alpha(0xF04E5E, 0.0),
            emerald: b.ok,
            emerald_glow: Color::from_hex_alpha(0x3DD68C, 0.0),
            violet: b.violet,
            blue: b.muted,
        }
    }
    pub fn cyan_hsla(&self) -> Hsla {
        self.cyan.to_gpui_hsla()
    }
    pub fn cyan_glow_hsla(&self) -> Hsla {
        self.cyan_glow.to_gpui_hsla()
    }
    pub fn amber_hsla(&self) -> Hsla {
        self.amber.to_gpui_hsla()
    }
    pub fn amber_glow_hsla(&self) -> Hsla {
        self.amber_glow.to_gpui_hsla()
    }
    pub fn crimson_hsla(&self) -> Hsla {
        self.crimson.to_gpui_hsla()
    }
    pub fn crimson_glow_hsla(&self) -> Hsla {
        self.crimson_glow.to_gpui_hsla()
    }
    pub fn emerald_hsla(&self) -> Hsla {
        self.emerald.to_gpui_hsla()
    }
    pub fn emerald_glow_hsla(&self) -> Hsla {
        self.emerald_glow.to_gpui_hsla()
    }
    pub fn violet_hsla(&self) -> Hsla {
        self.violet.to_gpui_hsla()
    }
    pub fn blue_hsla(&self) -> Hsla {
        self.blue.to_gpui_hsla()
    }

    // --- Semantic Status Accessors ---

    /// OK / Nominal status color (`emerald`).
    pub fn status_ok(&self) -> Color {
        self.emerald
    }

    /// OK / Nominal status GPUI Hsla (`emerald`).
    pub fn status_ok_hsla(&self) -> Hsla {
        self.emerald_hsla()
    }

    /// Warning status color (`amber`).
    pub fn status_warn(&self) -> Color {
        self.amber
    }

    /// Warning status GPUI Hsla (`amber`).
    pub fn status_warn_hsla(&self) -> Hsla {
        self.amber_hsla()
    }

    /// Critical status color (`crimson`).
    pub fn status_critical(&self) -> Color {
        self.crimson
    }

    /// Critical status GPUI Hsla (`crimson`).
    pub fn status_critical_hsla(&self) -> Hsla {
        self.crimson_hsla()
    }

    /// Information status color (`cyan`).
    pub fn status_info(&self) -> Color {
        self.cyan
    }

    /// Information status GPUI Hsla (`cyan`).
    pub fn status_info_hsla(&self) -> Hsla {
        self.cyan_hsla()
    }
}

/// Power consumption severity relative to the RTX 3080 Ti 270W PSU cap.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum PowerSeverity {
    /// Safe nominal power draw (< 245W).
    Nominal,
    /// Near safe cap warning (245W .. 270W).
    Warning,
    /// Safe cap exceeded alert (>= 270W). Critical Orion hardware safety violation!
    Alert,
}

impl PowerSeverity {
    /// Standard safe cap limit in Watts for Nero's RTX 3080 Ti PSU (270W).
    pub const DEFAULT_SAFE_CAP_W: f32 = 270.0;
    /// Standard amber warning threshold in Watts (245W).
    pub const DEFAULT_WARNING_THRESHOLD_W: f32 = 245.0;

    /// Resolves the power severity for a given wattage and safe cap limit.
    ///
    /// The warning band starts `DEFAULT_SAFE_CAP_W - DEFAULT_WARNING_THRESHOLD_W` (25 W)
    /// below the cap, matching `orion_hud_telemetry::math::classify_power` (Q1-10).
    /// Non-finite or non-positive watts are `Nominal`; a non-finite or non-positive cap
    /// falls back to `DEFAULT_SAFE_CAP_W` (fail-closed).
    pub fn from_watts(watts: f32, safe_cap_w: f32) -> Self {
        if !watts.is_finite() || watts <= 0.0 {
            return Self::Nominal;
        }
        let cap = if safe_cap_w.is_finite() && safe_cap_w > 0.0 {
            safe_cap_w
        } else {
            Self::DEFAULT_SAFE_CAP_W
        };
        let margin = Self::DEFAULT_SAFE_CAP_W - Self::DEFAULT_WARNING_THRESHOLD_W;
        let warning_threshold = (cap - margin).max(0.0);
        if watts >= cap {
            Self::Alert
        } else if watts >= warning_threshold {
            Self::Warning
        } else {
            Self::Nominal
        }
    }

    /// Color representing the power status.
    pub fn color(&self, accents: &AccentTokens) -> Color {
        match self {
            Self::Nominal => accents.emerald,
            Self::Warning => accents.amber,
            Self::Alert => accents.crimson,
        }
    }

    /// GPUI Hsla color representing the power status.
    pub fn color_hsla(&self, accents: &AccentTokens) -> Hsla {
        self.color(accents).to_gpui_hsla()
    }

    /// Glow color representing the power status.
    pub fn glow(&self, accents: &AccentTokens) -> Color {
        match self {
            Self::Nominal => accents.emerald_glow,
            Self::Warning => accents.amber_glow,
            Self::Alert => accents.crimson_glow,
        }
    }

    /// GPUI Hsla glow color representing the power status.
    pub fn glow_hsla(&self, accents: &AccentTokens) -> Hsla {
        self.glow(accents).to_gpui_hsla()
    }

    /// Status badge symbol for non-color-only WCAG compliance.
    pub fn badge_symbol(&self) -> &'static str {
        match self {
            Self::Nominal => "✓",
            Self::Warning => "▲",
            Self::Alert => "🚨",
        }
    }
}

/// GPU core temperature severity classification matching Orion hardware thresholds.
/// - Nominal: `< 75°C` (emerald)
/// - Warning: `75°C ..= 84°C` (amber)
/// - Critical: `>= 85°C` (crimson)
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum TemperatureSeverity {
    /// Safe nominal temperature (< 75°C).
    Nominal,
    /// Elevated temperature warning (75°C ..= 84°C).
    Warning,
    /// Critical overheat temperature (>= 85°C).
    Critical,
}

impl TemperatureSeverity {
    /// Nominal temperature ceiling (°C).
    pub const NOMINAL_MAX_C: u32 = 75;
    /// Warning temperature ceiling (°C) before critical overheat alarm.
    pub const WARNING_MAX_C: u32 = 85;

    /// Classifies GPU temperature into thermal severity brackets.
    pub fn from_celsius(celsius: u32) -> Self {
        if celsius >= Self::WARNING_MAX_C {
            Self::Critical
        } else if celsius >= Self::NOMINAL_MAX_C {
            Self::Warning
        } else {
            Self::Nominal
        }
    }

    /// Color representing the thermal status.
    pub fn color(&self, accents: &AccentTokens) -> Color {
        match self {
            Self::Nominal => accents.emerald,
            Self::Warning => accents.amber,
            Self::Critical => accents.crimson,
        }
    }

    /// GPUI Hsla color representing the thermal status.
    pub fn color_hsla(&self, accents: &AccentTokens) -> Hsla {
        self.color(accents).to_gpui_hsla()
    }

    /// Glow color representing the thermal status.
    pub fn glow(&self, accents: &AccentTokens) -> Color {
        match self {
            Self::Nominal => accents.emerald_glow,
            Self::Warning => accents.amber_glow,
            Self::Critical => accents.crimson_glow,
        }
    }

    /// GPUI Hsla glow color representing the thermal status.
    pub fn glow_hsla(&self, accents: &AccentTokens) -> Hsla {
        self.glow(accents).to_gpui_hsla()
    }

    /// Status badge symbol for non-color-only WCAG compliance.
    pub fn badge_symbol(&self) -> &'static str {
        match self {
            Self::Nominal => "✓",
            Self::Warning => "▲",
            Self::Critical => "🔥",
        }
    }
}

/// Generic status severity tokens for UI components (OK, Warn, Critical, Info).
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum StatusSeverity {
    /// Success / OK / Nominal state (`emerald`).
    Ok,
    /// Warning / Caution state (`amber`).
    Warn,
    /// Critical / Error / Alert state (`crimson`).
    Critical,
    /// Informational / Active state (`cyan`).
    Info,
}

impl StatusSeverity {
    /// Color representing this status state.
    pub fn color(&self, accents: &AccentTokens) -> Color {
        match self {
            Self::Ok => accents.emerald,
            Self::Warn => accents.amber,
            Self::Critical => accents.crimson,
            Self::Info => accents.cyan,
        }
    }

    /// GPUI Hsla color representing this status state.
    pub fn color_hsla(&self, accents: &AccentTokens) -> Hsla {
        self.color(accents).to_gpui_hsla()
    }

    /// Glow color representing this status state.
    pub fn glow(&self, accents: &AccentTokens) -> Color {
        match self {
            Self::Ok => accents.emerald_glow,
            Self::Warn => accents.amber_glow,
            Self::Critical => accents.crimson_glow,
            Self::Info => accents.cyan_glow,
        }
    }

    /// GPUI Hsla glow color representing this status state.
    pub fn glow_hsla(&self, accents: &AccentTokens) -> Hsla {
        self.glow(accents).to_gpui_hsla()
    }

    /// Status badge symbol for non-color-only WCAG compliance.
    pub fn badge_symbol(&self) -> &'static str {
        match self {
            Self::Ok => "✓",
            Self::Warn => "▲",
            Self::Critical => "🚨",
            Self::Info => "ℹ",
        }
    }
}
