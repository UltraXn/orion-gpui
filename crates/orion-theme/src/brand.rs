//! OrionXn Brand Design Tokens (Manual de Marca v1.0).
//!
//! Canonical color tokens for the OrionXn brand identity.
//! These tokens represent the strict dark palette:
//! - Canvas: `#020202`
//! - Cell: `#0A0A0A`
//! - Elevated: `#161616`
//! - Track: `#262626`
//! - Line: `#2A2A2A`
//! - Foreground: `#E6E6E6`
//! - Muted: `#8A8A8E`
//! - Violet (Accent): `#8C4AF0`
//! - Violet Deep: `#6136A1`
//! - Lavender: `#B993FF`
//! - Status Ok: `#3DD68C`
//! - Status Warn: `#F5A524`
//! - Status Bad: `#F04E5E`

use crate::color::Color;
use gpui::Hsla;

/// OrionXn Brand Design Tokens.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct BrandTokens {
    pub canvas: Color,
    pub cell: Color,
    pub elevated: Color,
    pub track: Color,
    pub line: Color,
    pub fg: Color,
    pub muted: Color,
    pub violet: Color,
    pub violet_deep: Color,
    pub lavender: Color,
    pub ok: Color,
    pub warn: Color,
    pub bad: Color,
}

impl Default for BrandTokens {
    fn default() -> Self {
        Self {
            canvas: Color::from_hex(0x020202),
            cell: Color::from_hex(0x0A0A0A),
            elevated: Color::from_hex(0x161616),
            track: Color::from_hex(0x262626),
            line: Color::from_hex(0x2A2A2A),
            fg: Color::from_hex(0xE6E6E6),
            muted: Color::from_hex(0x8A8A8E),
            violet: Color::from_hex(0x8C4AF0),
            violet_deep: Color::from_hex(0x6136A1),
            lavender: Color::from_hex(0xB993FF),
            ok: Color::from_hex(0x3DD68C),
            warn: Color::from_hex(0xF5A524),
            bad: Color::from_hex(0xF04E5E),
        }
    }
}

impl BrandTokens {
    pub const fn new() -> Self {
        Self {
            canvas: Color::from_hex(0x020202),
            cell: Color::from_hex(0x0A0A0A),
            elevated: Color::from_hex(0x161616),
            track: Color::from_hex(0x262626),
            line: Color::from_hex(0x2A2A2A),
            fg: Color::from_hex(0xE6E6E6),
            muted: Color::from_hex(0x8A8A8E),
            violet: Color::from_hex(0x8C4AF0),
            violet_deep: Color::from_hex(0x6136A1),
            lavender: Color::from_hex(0xB993FF),
            ok: Color::from_hex(0x3DD68C),
            warn: Color::from_hex(0xF5A524),
            bad: Color::from_hex(0xF04E5E),
        }
    }

    pub fn canvas_hsla(&self) -> Hsla {
        self.canvas.to_gpui_hsla()
    }

    pub fn cell_hsla(&self) -> Hsla {
        self.cell.to_gpui_hsla()
    }

    pub fn elevated_hsla(&self) -> Hsla {
        self.elevated.to_gpui_hsla()
    }

    pub fn track_hsla(&self) -> Hsla {
        self.track.to_gpui_hsla()
    }

    pub fn line_hsla(&self) -> Hsla {
        self.line.to_gpui_hsla()
    }

    pub fn fg_hsla(&self) -> Hsla {
        self.fg.to_gpui_hsla()
    }

    pub fn muted_hsla(&self) -> Hsla {
        self.muted.to_gpui_hsla()
    }

    pub fn violet_hsla(&self) -> Hsla {
        self.violet.to_gpui_hsla()
    }

    pub fn violet_deep_hsla(&self) -> Hsla {
        self.violet_deep.to_gpui_hsla()
    }

    pub fn lavender_hsla(&self) -> Hsla {
        self.lavender.to_gpui_hsla()
    }

    pub fn ok_hsla(&self) -> Hsla {
        self.ok.to_gpui_hsla()
    }

    pub fn warn_hsla(&self) -> Hsla {
        self.warn.to_gpui_hsla()
    }

    pub fn bad_hsla(&self) -> Hsla {
        self.bad.to_gpui_hsla()
    }
}
