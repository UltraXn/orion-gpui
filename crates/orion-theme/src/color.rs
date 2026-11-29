//! Precision Color primitives, WCAG 2.1 relative luminance, and contrast ratio calculations.

use gpui::{Hsla, Rgba};
use std::fmt;

/// A precision 32-bit floating-point RGBA color with components in range `0.0..=1.0`.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct Color {
    pub r: f32,
    pub g: f32,
    pub b: f32,
    pub a: f32,
}

impl Color {
    /// Creates a color from 8-bit unsigned RGB components with full opacity (`alpha = 1.0`).
    pub const fn from_rgb_u8(r: u8, g: u8, b: u8) -> Self {
        Self::from_rgba_u8(r, g, b, 255)
    }

    /// Creates a color from 8-bit unsigned RGBA components.
    pub const fn from_rgba_u8(r: u8, g: u8, b: u8, a: u8) -> Self {
        Self {
            r: r as f32 / 255.0,
            g: g as f32 / 255.0,
            b: b as f32 / 255.0,
            a: a as f32 / 255.0,
        }
    }

    /// Creates a color from a 24-bit RGB hexadecimal integer (`0xRRGGBB`) with `alpha = 1.0`.
    pub const fn from_hex(hex: u32) -> Self {
        let r = ((hex >> 16) & 0xFF) as u8;
        let g = ((hex >> 8) & 0xFF) as u8;
        let b = (hex & 0xFF) as u8;
        Self::from_rgb_u8(r, g, b)
    }

    /// Creates a color from a 24-bit RGB hexadecimal integer and an explicit alpha float (`0.0..=1.0`).
    pub const fn from_hex_alpha(hex: u32, alpha: f32) -> Self {
        let r = ((hex >> 16) & 0xFF) as f32 / 255.0;
        let g = ((hex >> 8) & 0xFF) as f32 / 255.0;
        let b = (hex & 0xFF) as f32 / 255.0;
        Self { r, g, b, a: alpha }
    }

    /// Parses a color from a hex string (e.g. `"#00E5FF"`, `"00E5FF"`, `"#00E5FF80"`).
    pub fn from_hex_str(hex_str: &str) -> Option<Self> {
        let s = hex_str.trim().trim_start_matches('#');
        match s.len() {
            6 => {
                let val = u32::from_str_radix(s, 16).ok()?;
                Some(Self::from_hex(val))
            }
            8 => {
                let val = u32::from_str_radix(s, 16).ok()?;
                let r = ((val >> 24) & 0xFF) as u8;
                let g = ((val >> 16) & 0xFF) as u8;
                let b = ((val >> 8) & 0xFF) as u8;
                let a = (val & 0xFF) as u8;
                Some(Self::from_rgba_u8(r, g, b, a))
            }
            _ => None,
        }
    }

    /// Returns a copy of the color with a modified alpha value clamped to `0.0..=1.0`.
    pub fn with_alpha(&self, alpha: f32) -> Self {
        Self {
            r: self.r,
            g: self.g,
            b: self.b,
            a: alpha.clamp(0.0, 1.0),
        }
    }

    /// Converts to GPUI's native `Rgba` structure.
    pub fn to_gpui_rgba(&self) -> Rgba {
        Rgba {
            r: self.r,
            g: self.g,
            b: self.b,
            a: self.a,
        }
    }

    /// Converts to GPUI's native `Hsla` structure.
    pub fn to_gpui_hsla(&self) -> Hsla {
        self.to_gpui_rgba().into()
    }

    /// Computes WCAG 2.1 relative luminance for the sRGB color space.
    ///
    /// Formula per W3C specification:
    /// https://www.w3.org/TR/WCAG21/#dfn-relative-luminance
    pub fn relative_luminance(&self) -> f32 {
        let to_linear = |val: f32| -> f32 {
            let clamped = val.clamp(0.0, 1.0);
            if clamped <= 0.04045 {
                clamped / 12.92
            } else {
                ((clamped + 0.055) / 1.055).powf(2.4)
            }
        };

        let r_lin = to_linear(self.r);
        let g_lin = to_linear(self.g);
        let b_lin = to_linear(self.b);

        0.2126 * r_lin + 0.7152 * g_lin + 0.0722 * b_lin
    }

    /// Computes the WCAG 2.1 contrast ratio between this color and another color.
    ///
    /// Range: `1.0` (identical luminance) to `21.0` (absolute black vs white).
    /// Formula: `(L1 + 0.05) / (L2 + 0.05)` where `L1 >= L2`.
    pub fn contrast_ratio(&self, other: &Color) -> f32 {
        let l1 = self.relative_luminance();
        let l2 = other.relative_luminance();

        let lighter = l1.max(l2);
        let darker = l1.min(l2);

        (lighter + 0.05) / (darker + 0.05)
    }

    /// Whether this foreground color satisfies WCAG AA normal text contrast (ratio >= 4.5:1)
    /// against the given background.
    pub fn satisfies_wcag_aa(&self, background: &Color) -> bool {
        self.contrast_ratio(background) >= 4.5
    }

    /// Whether this foreground color satisfies WCAG AAA normal text contrast (ratio >= 7.0:1)
    /// against the given background.
    pub fn satisfies_wcag_aaa(&self, background: &Color) -> bool {
        self.contrast_ratio(background) >= 7.0
    }

    /// Whether this color satisfies WCAG AA large text / UI component contrast (ratio >= 3.0:1)
    /// against the given background.
    pub fn satisfies_wcag_ui_components(&self, background: &Color) -> bool {
        self.contrast_ratio(background) >= 3.0
    }
}

impl From<Color> for Hsla {
    fn from(c: Color) -> Self {
        c.to_gpui_hsla()
    }
}

impl From<Color> for Rgba {
    fn from(c: Color) -> Self {
        c.to_gpui_rgba()
    }
}

impl fmt::Display for Color {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        let r = (self.r * 255.0).round().clamp(0.0, 255.0) as u8;
        let g = (self.g * 255.0).round().clamp(0.0, 255.0) as u8;
        let b = (self.b * 255.0).round().clamp(0.0, 255.0) as u8;
        let a = (self.a * 255.0).round().clamp(0.0, 255.0) as u8;
        if a == 255 {
            write!(f, "#{:02X}{:02X}{:02X}", r, g, b)
        } else {
            write!(f, "#{:02X}{:02X}{:02X}{:02X}", r, g, b, a)
        }
    }
}
