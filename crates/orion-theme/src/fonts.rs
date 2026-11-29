//! Embedded Geist & Geist Mono OFL 1.1 fonts (Vercel release v1.9.2).
//!
//! Static TTF binaries are embedded with `include_bytes!` and registered via
//! `TextSystem::add_fonts` on startup before opening the main HUD window.

use std::borrow::Cow;

use crate::typography::TypographyTokens;

pub const GEIST_REGULAR_TTF: &[u8] = include_bytes!("../assets/fonts/Geist-Regular.ttf");
pub const GEIST_MEDIUM_TTF: &[u8] = include_bytes!("../assets/fonts/Geist-Medium.ttf");
pub const GEIST_SEMIBOLD_TTF: &[u8] = include_bytes!("../assets/fonts/Geist-SemiBold.ttf");
pub const GEIST_BOLD_TTF: &[u8] = include_bytes!("../assets/fonts/Geist-Bold.ttf");
pub const GEIST_MONO_REGULAR_TTF: &[u8] = include_bytes!("../assets/fonts/GeistMono-Regular.ttf");
pub const GEIST_MONO_MEDIUM_TTF: &[u8] = include_bytes!("../assets/fonts/GeistMono-Medium.ttf");

/// All 6 static TTF font binaries embedded in the HUD.
pub const EMBEDDED_FONTS: &[(&str, &[u8])] = &[
    ("Geist-Regular.ttf", GEIST_REGULAR_TTF),
    ("Geist-Medium.ttf", GEIST_MEDIUM_TTF),
    ("Geist-SemiBold.ttf", GEIST_SEMIBOLD_TTF),
    ("Geist-Bold.ttf", GEIST_BOLD_TTF),
    ("GeistMono-Regular.ttf", GEIST_MONO_REGULAR_TTF),
    ("GeistMono-Medium.ttf", GEIST_MONO_MEDIUM_TTF),
];

/// Returns owned `Cow::Borrowed` font slices suitable for `TextSystem::add_fonts`.
pub fn embedded_font_cows() -> Vec<Cow<'static, [u8]>> {
    EMBEDDED_FONTS
        .iter()
        .map(|(_, bytes)| Cow::Borrowed(*bytes))
        .collect()
}

/// Resolves HUD typography tokens depending on whether Geist registered cleanly.
///
/// - `true`: `"Geist"` and `"Geist Mono"`.
/// - `false` (Plan B): `"Segoe UI"` and `"Consolas"`.
pub fn resolve_typography(fonts_loaded: bool) -> TypographyTokens {
    let mut tokens = TypographyTokens::default();
    if fonts_loaded {
        tokens.font_ui = "Geist";
        tokens.font_mono = "Geist Mono";
    } else {
        tokens.font_ui = "Segoe UI";
        tokens.font_mono = "Consolas";
    }
    tokens
}

/// Validates TrueType (`00 01 00 00`) or OpenType CFF (`OTTO`) SFNT header magic.
pub fn is_valid_sfnt(bytes: &[u8]) -> bool {
    if bytes.len() < 12 {
        return false;
    }
    matches!(
        &bytes[0..4],
        [0x00, 0x01, 0x00, 0x00] | b"OTTO" | b"true" | b"typ1"
    )
}

/// Checks whether the SFNT `name` table contains the expected ASCII family name
/// (encoded either as ASCII/MacRoman or UTF-16BE).
pub fn sfnt_contains_family_name(bytes: &[u8], expected: &str) -> bool {
    if !is_valid_sfnt(bytes) || expected.is_empty() {
        return false;
    }
    let num_tables = u16::from_be_bytes([bytes[4], bytes[5]]) as usize;
    let table_dir_end = 12 + num_tables * 16;
    if bytes.len() < table_dir_end {
        return false;
    }

    let mut name_table: Option<&[u8]> = None;
    for i in 0..num_tables {
        let base = 12 + i * 16;
        if &bytes[base..base + 4] == b"name" {
            let offset = u32::from_be_bytes([
                bytes[base + 8],
                bytes[base + 9],
                bytes[base + 10],
                bytes[base + 11],
            ]) as usize;
            let length = u32::from_be_bytes([
                bytes[base + 12],
                bytes[base + 13],
                bytes[base + 14],
                bytes[base + 15],
            ]) as usize;
            if offset
                .checked_add(length)
                .is_some_and(|end| end <= bytes.len())
            {
                name_table = Some(&bytes[offset..offset + length]);
            }
            break;
        }
    }

    let Some(table) = name_table else {
        return false;
    };

    // Match raw ASCII bytes
    let ascii = expected.as_bytes();
    if table.windows(ascii.len()).any(|w| w == ascii) {
        return true;
    }

    // Match UTF-16BE bytes (Windows platform ID 3 / Unicode platform ID 0)
    let utf16be: Vec<u8> = expected
        .encode_utf16()
        .flat_map(|unit| unit.to_be_bytes())
        .collect();
    table
        .windows(utf16be.len())
        .any(|w| w == utf16be.as_slice())
}
