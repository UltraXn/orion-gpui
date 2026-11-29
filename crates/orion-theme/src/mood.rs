//! Mood color & accent resolver for all 7 `MoodType` variants.

use crate::color::Color;
use gpui::Hsla;
use orion_protocol::MoodType;

/// Visual palette associated with an Orion mood.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct MoodPalette {
    /// Primary accent color.
    pub accent: Color,
    /// Translucent ambient glow for box-shadows and canvas halos.
    pub glow: Color,
    /// Border stroke color tuned for cards or badges.
    pub border: Color,
    /// Subtle background tint (e.g. 8% opacity).
    pub bg_tint: Color,
    /// Default emoji symbol associated with the mood.
    pub emoji: &'static str,
    /// Canonical name string.
    pub name: &'static str,
}

impl MoodPalette {
    /// Returns `accent` as GPUI `Hsla`.
    pub fn accent_hsla(&self) -> Hsla {
        self.accent.to_gpui_hsla()
    }

    /// Returns `glow` as GPUI `Hsla`.
    pub fn glow_hsla(&self) -> Hsla {
        self.glow.to_gpui_hsla()
    }

    /// Returns `border` as GPUI `Hsla`.
    pub fn border_hsla(&self) -> Hsla {
        self.border.to_gpui_hsla()
    }

    /// Returns `bg_tint` as GPUI `Hsla`.
    pub fn bg_tint_hsla(&self) -> Hsla {
        self.bg_tint.to_gpui_hsla()
    }
}

/// Resolves the `MoodPalette` for any given canonical or custom mood string.
///
/// Guaranteed non-panicking on any arbitrary input (case-insensitive, whitespace-trimmed).
use crate::brand::BrandTokens;

pub fn resolve_mood_palette_str(mood_str: &str) -> MoodPalette {
    let clean = mood_str.trim().to_ascii_uppercase();
    let b = BrandTokens::new();
    let (name, emoji) = match clean.as_str() {
        "FOCUS" => ("FOCUS", "🧠"),
        "CHILL" => ("CHILL", "☕"),
        "SARCASTIC" => ("SARCASTIC", "🃏"),
        "EXHAUSTED" => ("EXHAUSTED", "🔋"),
        "SENTINEL" => ("SENTINEL", "🛡️"),
        "CREATIVE" => ("CREATIVE", "💡"),
        "SUPPORT" => ("SUPPORT", "🧭"),
        _ => ("UNKNOWN", "✨"),
    };

    MoodPalette {
        accent: b.violet,
        glow: Color::from_hex_alpha(0x8C4AF0, 0.0),
        border: b.line,
        bg_tint: b.elevated,
        emoji,
        name,
    }
}

/// Resolves the `MoodPalette` directly from an `orion_protocol::MoodType`.
pub fn resolve_mood_palette(mood: &MoodType) -> MoodPalette {
    resolve_mood_palette_str(mood.as_str())
}
