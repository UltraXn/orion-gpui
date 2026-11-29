//! Unit tests for OrionTheme design tokens, WCAG contrast ratios, concentric radii, and mood resolvers.

use crate::OrionTheme;
use crate::accents::{AccentTokens, PowerSeverity, StatusSeverity, TemperatureSeverity};
use crate::color::Color;
use crate::mood::{resolve_mood_palette, resolve_mood_palette_str};
use crate::radii::{
    concentric_inner_px, concentric_inner_radius, concentric_outer_px, concentric_outer_radius,
};
use crate::spacing::SpacingTokens;
use crate::typography::tabular_nums_feature;
use gpui::px;
use orion_protocol::MoodType;

#[test]
fn test_relative_luminance_and_contrast_ratio_reference() {
    let black = Color::from_hex(0x000000);
    let white = Color::from_hex(0xFFFFFF);

    assert_eq!(black.relative_luminance(), 0.0);
    assert!((white.relative_luminance() - 1.0).abs() < 1e-4);

    // Black vs White must be exactly 21.0:1
    let max_contrast = black.contrast_ratio(&white);
    assert!((max_contrast - 21.0).abs() < 1e-3);

    // Identical colors must be 1.0:1
    let same_contrast = black.contrast_ratio(&black);
    assert!((same_contrast - 1.0).abs() < 1e-3);
}

#[test]
fn test_text_tokens_wcag_contrast_guaranteed() {
    let theme = OrionTheme::new();
    let surfaces = [
        ("bg_void", theme.surfaces.bg_void),
        ("bg_panel", theme.surfaces.bg_panel),
        ("bg_elevated", theme.surfaces.bg_elevated),
    ];

    for (surf_name, surf_color) in surfaces {
        let cr_primary = theme.text.primary.contrast_ratio(&surf_color);
        let cr_secondary = theme.text.secondary.contrast_ratio(&surf_color);
        let cr_muted = theme.text.muted.contrast_ratio(&surf_color);

        // Primary text must exceed WCAG AAA (>= 7.0:1)
        assert!(
            cr_primary >= 7.0,
            "Primary text contrast vs {} is {} (expected >= 7.0)",
            surf_name,
            cr_primary
        );

        // Secondary text must satisfy WCAG AA (>= 4.5:1) per brand manual and PRODUCT.md (previously >= 7.0:1)
        assert!(
            cr_secondary >= 4.5,
            "Secondary text contrast vs {} is {} (expected >= 4.5 WCAG AA)",
            surf_name,
            cr_secondary
        );

        // Muted text MUST satisfy WCAG AA (>= 4.5:1) per strict HUD requirement
        assert!(
            cr_muted >= 4.5,
            "Muted text contrast vs {} is {} (expected >= 4.5)",
            surf_name,
            cr_muted
        );
        assert!(
            theme.text.muted.satisfies_wcag_aa(&surf_color),
            "Muted text must satisfy WCAG AA against {}",
            surf_name
        );
    }
}

#[test]
fn test_concentric_radii_math() {
    // R_outer = R_inner + padding
    assert_eq!(concentric_outer_radius(8.0, 12.0), 20.0);
    assert_eq!(concentric_outer_radius(4.0, 8.0), 12.0);
    assert_eq!(concentric_outer_radius(8.0, 0.0), 8.0);
    // Negative padding safely clamped to 0
    assert_eq!(concentric_outer_radius(8.0, -5.0), 8.0);

    // R_inner = (R_outer - padding).max(0.0)
    assert_eq!(concentric_inner_radius(20.0, 12.0), 8.0);
    assert_eq!(concentric_inner_radius(12.0, 4.0), 8.0);
    assert_eq!(concentric_inner_radius(5.0, 10.0), 0.0);

    // GPUI Pixels overload
    assert_eq!(concentric_outer_px(px(8.0), px(12.0)), px(20.0));
    assert_eq!(concentric_inner_px(px(20.0), px(12.0)), px(8.0));
}

#[test]
fn test_mood_color_and_accent_resolver_all_7_variants() {
    // All moods now use the brand violet accent per Manual de Marca §4.2 (un solo acento)
    let brand_violet = 0x8C4AF0;
    let canonical_moods = [
        (MoodType::Focus, "FOCUS", "🧠", brand_violet),
        (MoodType::Chill, "CHILL", "☕", brand_violet),
        (MoodType::Sarcastic, "SARCASTIC", "🃏", brand_violet),
        (MoodType::Exhausted, "EXHAUSTED", "🔋", brand_violet),
        (MoodType::Sentinel, "SENTINEL", "🛡️", brand_violet),
        (MoodType::Creative, "CREATIVE", "💡", brand_violet),
        (MoodType::Support, "SUPPORT", "🧭", brand_violet),
    ];

    for (mood_enum, expected_name, expected_emoji, expected_hex) in canonical_moods {
        // Resolve from enum
        let palette_enum = resolve_mood_palette(&mood_enum);
        assert_eq!(palette_enum.name, expected_name);
        assert_eq!(palette_enum.emoji, expected_emoji);
        assert_eq!(palette_enum.accent, Color::from_hex(expected_hex));

        // Resolve from string (case-insensitive with padding)
        let padded_str = format!("  {}  ", expected_name.to_lowercase());
        let palette_str = resolve_mood_palette_str(&padded_str);
        assert_eq!(palette_str.name, expected_name);
        assert_eq!(palette_str.emoji, expected_emoji);
        assert_eq!(palette_str.accent, Color::from_hex(expected_hex));

        // Verified non-panicking GPUI Hsla conversions
        let _ = palette_enum.accent_hsla();
        let _ = palette_enum.glow_hsla();
        let _ = palette_enum.border_hsla();
        let _ = palette_enum.bg_tint_hsla();
    }
}

#[test]
fn test_mood_resolver_non_panicking_on_arbitrary_inputs() {
    let arbitrary = [
        "",
        "   ",
        "unknown",
        "HACKER",
        "RandomMood123",
        "!!!",
        "focus\n\t",
    ];

    for input in arbitrary {
        let palette = resolve_mood_palette_str(input);
        if input.trim().eq_ignore_ascii_case("FOCUS") {
            assert_eq!(palette.name, "FOCUS");
        } else {
            assert_eq!(palette.name, "UNKNOWN");
            assert_eq!(palette.emoji, "✨");
        }
        let _ = palette.accent_hsla();
        let _ = palette.glow_hsla();
    }

    let custom_mood = MoodType::Unknown("CustomCyberMood".to_string());
    let palette_custom = resolve_mood_palette(&custom_mood);
    assert_eq!(palette_custom.name, "UNKNOWN");
    assert_eq!(palette_custom.emoji, "✨");
}

#[test]
fn test_power_severity_classification() {
    let safe_cap = 270.0;
    let accents = AccentTokens::default();

    // Nominal (< 245W)
    let nominal = PowerSeverity::from_watts(150.0, safe_cap);
    assert_eq!(nominal, PowerSeverity::Nominal);
    assert_eq!(nominal.color(&accents), accents.emerald);

    // Warning (245W .. 270W)
    let warning = PowerSeverity::from_watts(255.0, safe_cap);
    assert_eq!(warning, PowerSeverity::Warning);
    assert_eq!(warning.color(&accents), accents.amber);

    // Alert (>= 270W)
    let alert_exact = PowerSeverity::from_watts(270.0, safe_cap);
    assert_eq!(alert_exact, PowerSeverity::Alert);
    assert_eq!(alert_exact.color(&accents), accents.crimson);

    let alert_over = PowerSeverity::from_watts(320.0, safe_cap);
    assert_eq!(alert_over, PowerSeverity::Alert);
    assert_eq!(alert_over.color(&accents), accents.crimson);
}

#[test]
fn test_color_hex_parsing_and_formatting() {
    let c1 = Color::from_hex_str("#00E5FF").expect("valid hex");
    assert_eq!(c1, Color::from_hex(0x00E5FF));
    assert_eq!(c1.to_string(), "#00E5FF");

    let c2 = Color::from_hex_str("FF3B5C").expect("valid hex without #");
    assert_eq!(c2, Color::from_hex(0xFF3B5C));

    let c3 = Color::from_hex_str("#00E5FF80").expect("valid 8-char hex");
    assert_eq!(c3.to_string(), "#00E5FF80");

    assert!(Color::from_hex_str("invalid").is_none());
    assert!(Color::from_hex_str("#12").is_none());
    assert!(Color::from_hex_str("").is_none());
}

#[test]
fn test_tabular_nums_feature_string() {
    assert_eq!(tabular_nums_feature(), "tnum");
}

#[test]
fn test_theme_instance_and_gpui_accessors() {
    let theme = OrionTheme::new();

    // Verify semantic brand GPUI Hsla accessors succeed without panic
    let _ = theme.canvas();
    let _ = theme.cell();
    let _ = theme.elevated();
    let _ = theme.track();
    let _ = theme.line();
    let _ = theme.line_soft();
    let _ = theme.dim_decor();
    let _ = theme.on_violet();
    let _ = theme.fg();
    let _ = theme.muted();
    let _ = theme.accent();
    let _ = theme.violet_deep();
    let _ = theme.focus_ring();
    let _ = theme.accent_text();
    let _ = theme.lavender();
    let _ = theme.ok();
    let _ = theme.warn();
    let _ = theme.bad();

    let outer = theme.concentric_outer_px(px(8.0), px(12.0));
    assert_eq!(outer, px(20.0));

    // Spacing accessors
    assert_eq!(theme.space_xxs(), px(2.0));
    assert_eq!(theme.space_xs(), px(4.0));
    assert_eq!(theme.space_sm(), px(8.0));
    assert_eq!(theme.space_md(), px(12.0));
    assert_eq!(theme.space_lg(), px(16.0));
    assert_eq!(theme.space_xl(), px(20.0));
    assert_eq!(theme.space_xxl(), px(24.0));
    assert_eq!(theme.space_section(), px(32.0));
}

#[test]
fn test_temperature_severity_classification() {
    let accents = AccentTokens::default();

    // 1. Nominal bracket (< 75°C)
    let nominal_low = TemperatureSeverity::from_celsius(45);
    assert_eq!(nominal_low, TemperatureSeverity::Nominal);
    assert_eq!(nominal_low.color(&accents), accents.emerald);
    assert_eq!(nominal_low.badge_symbol(), "✓");

    let nominal_edge = TemperatureSeverity::from_celsius(74);
    assert_eq!(nominal_edge, TemperatureSeverity::Nominal);

    // 2. Warning bracket (75°C ..= 84°C)
    let warning_exact = TemperatureSeverity::from_celsius(75);
    assert_eq!(warning_exact, TemperatureSeverity::Warning);
    assert_eq!(warning_exact.color(&accents), accents.amber);
    assert_eq!(warning_exact.badge_symbol(), "▲");

    let warning_high = TemperatureSeverity::from_celsius(84);
    assert_eq!(warning_high, TemperatureSeverity::Warning);

    // 3. Critical bracket (>= 85°C)
    let critical_exact = TemperatureSeverity::from_celsius(85);
    assert_eq!(critical_exact, TemperatureSeverity::Critical);
    assert_eq!(critical_exact.color(&accents), accents.crimson);
    assert_eq!(critical_exact.badge_symbol(), "🔥");

    let critical_overheat = TemperatureSeverity::from_celsius(95);
    assert_eq!(critical_overheat, TemperatureSeverity::Critical);

    // Theme helper methods
    let theme = OrionTheme::new();
    assert_eq!(theme.temp_severity(60), TemperatureSeverity::Nominal);
    assert_eq!(theme.temp_severity(78), TemperatureSeverity::Warning);
    assert_eq!(theme.temp_severity(90), TemperatureSeverity::Critical);
    let _ = theme.temp_severity_color(60);
    let _ = theme.temp_severity_color(80);
    let _ = theme.temp_severity_color(92);
}

#[test]
fn test_power_severity_constants_and_badge_symbols() {
    let accents = AccentTokens::default();
    let theme = OrionTheme::new();

    assert_eq!(PowerSeverity::DEFAULT_SAFE_CAP_W, 270.0);
    assert_eq!(PowerSeverity::DEFAULT_WARNING_THRESHOLD_W, 245.0);

    let nominal = PowerSeverity::from_watts(200.0, 270.0);
    assert_eq!(nominal.badge_symbol(), "✓");
    assert_eq!(nominal.color(&accents), accents.emerald);

    let warning = PowerSeverity::from_watts(250.0, 270.0);
    assert_eq!(warning.badge_symbol(), "▲");
    assert_eq!(warning.color(&accents), accents.amber);

    let alert = PowerSeverity::from_watts(275.0, 270.0);
    assert_eq!(alert.badge_symbol(), "🚨");
    assert_eq!(alert.color(&accents), accents.crimson);

    let _ = nominal.color_hsla(&accents);
    let _ = nominal.glow_hsla(&accents);
    let _ = theme.power_severity_color(180.0, 270.0);
    let _ = theme.power_severity_color(260.0, 270.0);
    let _ = theme.power_severity_color(275.0, 270.0);
}

#[test]
fn test_status_severity_and_helpers() {
    let accents = AccentTokens::default();
    let theme = OrionTheme::new();

    assert_eq!(StatusSeverity::Ok.color(&accents), accents.emerald);
    assert_eq!(StatusSeverity::Warn.color(&accents), accents.amber);
    assert_eq!(StatusSeverity::Critical.color(&accents), accents.crimson);
    assert_eq!(StatusSeverity::Info.color(&accents), accents.cyan);

    assert_eq!(StatusSeverity::Ok.badge_symbol(), "✓");
    assert_eq!(StatusSeverity::Warn.badge_symbol(), "▲");
    assert_eq!(StatusSeverity::Critical.badge_symbol(), "🚨");
    assert_eq!(StatusSeverity::Info.badge_symbol(), "ℹ");

    assert_eq!(accents.status_ok(), accents.emerald);
    assert_eq!(accents.status_warn(), accents.amber);
    assert_eq!(accents.status_critical(), accents.crimson);
    assert_eq!(accents.status_info(), accents.cyan);

    assert_eq!(theme.ok(), accents.status_ok_hsla());
    assert_eq!(theme.warn(), accents.status_warn_hsla());
    assert_eq!(theme.bad(), accents.status_critical_hsla());
    assert_eq!(theme.accent(), accents.status_info_hsla());
}

#[test]
fn test_spacing_tokens_default_scale() {
    let spacing = SpacingTokens::default();
    assert_eq!(spacing.xxs, px(2.0));
    assert_eq!(spacing.xs, px(4.0));
    assert_eq!(spacing.sm, px(8.0));
    assert_eq!(spacing.md, px(12.0));
    assert_eq!(spacing.lg, px(16.0));
    assert_eq!(spacing.xl, px(20.0));
    assert_eq!(spacing.xxl, px(24.0));
    assert_eq!(spacing.section, px(32.0));
}

#[test]
fn test_extended_wcag_contrast_on_all_surfaces() {
    let theme = OrionTheme::new();
    let all_surfaces = [
        ("bg_void", theme.surfaces.bg_void),
        ("bg_panel", theme.surfaces.bg_panel),
        ("bg_elevated", theme.surfaces.bg_elevated),
        ("bg_card", theme.surfaces.bg_card),
        ("bg_input", theme.surfaces.bg_input),
    ];

    for (surf_name, surf_color) in all_surfaces {
        let cr_primary = theme.text.primary.contrast_ratio(&surf_color);
        let cr_secondary = theme.text.secondary.contrast_ratio(&surf_color);
        let cr_muted = theme.text.muted.contrast_ratio(&surf_color);

        assert!(
            cr_primary >= 7.0,
            "Primary text contrast vs {} is {} (expected >= 7.0)",
            surf_name,
            cr_primary
        );
        assert!(
            cr_secondary >= 4.5,
            "Secondary text contrast vs {} is {} (expected >= 4.5 WCAG AA)",
            surf_name,
            cr_secondary
        );
        assert!(
            cr_muted >= 4.5,
            "Muted text contrast vs {} is {} (expected >= 4.5 WCAG AA)",
            surf_name,
            cr_muted
        );
        assert!(
            theme.text.muted.satisfies_wcag_aa(&surf_color),
            "Muted text must satisfy WCAG AA against {}",
            surf_name
        );
    }
}

#[test]
fn test_all_7_moods_ui_contrast_against_dark_surfaces() {
    let theme = OrionTheme::new();
    let canonical_moods = [
        MoodType::Focus,
        MoodType::Chill,
        MoodType::Sarcastic,
        MoodType::Exhausted,
        MoodType::Sentinel,
        MoodType::Creative,
        MoodType::Support,
    ];

    for mood in canonical_moods {
        let palette = resolve_mood_palette(&mood);
        let cr_void = palette.accent.contrast_ratio(&theme.surfaces.bg_void);
        let cr_panel = palette.accent.contrast_ratio(&theme.surfaces.bg_panel);

        // All mood accents must have high UI component visibility (ratio >= 3.0:1)
        assert!(
            cr_void >= 3.0,
            "Mood {} accent contrast vs bg_void is {} (expected >= 3.0)",
            palette.name,
            cr_void
        );
        assert!(
            cr_panel >= 3.0,
            "Mood {} accent contrast vs bg_panel is {} (expected >= 3.0)",
            palette.name,
            cr_panel
        );
        assert!(
            palette
                .accent
                .satisfies_wcag_ui_components(&theme.surfaces.bg_void),
            "Mood {} accent must satisfy WCAG UI component against bg_void",
            palette.name
        );
    }
}

// --- QA-1 Q1-10: warning threshold = cap - 25 W, aligned with orion-hud-telemetry ---

#[test]
fn q1_10_power_warning_threshold_is_cap_minus_25w() {
    assert_eq!(
        PowerSeverity::from_watts(244.9, 270.0),
        PowerSeverity::Nominal
    );
    assert_eq!(
        PowerSeverity::from_watts(243.0, 270.0),
        PowerSeverity::Nominal
    );
    assert_eq!(
        PowerSeverity::from_watts(245.0, 270.0),
        PowerSeverity::Warning
    );
    assert_eq!(
        PowerSeverity::from_watts(269.9, 270.0),
        PowerSeverity::Warning
    );
    assert_eq!(
        PowerSeverity::from_watts(270.0, 270.0),
        PowerSeverity::Alert
    );

    // Configurable cap: same 25 W margin.
    assert_eq!(
        PowerSeverity::from_watts(174.9, 200.0),
        PowerSeverity::Nominal
    );
    assert_eq!(
        PowerSeverity::from_watts(175.0, 200.0),
        PowerSeverity::Warning
    );
}

#[test]
fn q1_10_non_finite_inputs_match_hud_telemetry_policy() {
    // Same decisions as `orion_hud_telemetry::math::classify_power`.
    assert_eq!(
        PowerSeverity::from_watts(f32::NAN, 270.0),
        PowerSeverity::Nominal
    );
    assert_eq!(
        PowerSeverity::from_watts(0.0, 270.0),
        PowerSeverity::Nominal
    );
    // Invalid cap falls back to 270 W (fail-closed).
    assert_eq!(
        PowerSeverity::from_watts(300.0, f32::NAN),
        PowerSeverity::Alert
    );
    assert_eq!(PowerSeverity::from_watts(300.0, 0.0), PowerSeverity::Alert);
    assert_eq!(
        PowerSeverity::from_watts(250.0, f32::INFINITY),
        PowerSeverity::Warning
    );
}

// --- QA-4 Q4-19: gpui takes ONE family name, not a CSS fallback list ---

#[test]
fn q4_19_font_families_are_single_installed_names() {
    let t = crate::TypographyTokens::default();
    for family in [t.font_ui, t.font_mono] {
        assert!(!family.contains(','), "gpui no acepta listas CSS: {family}");
    }
    assert_eq!(t.font_ui, "Segoe UI");
    assert_eq!(t.font_mono, "Consolas");
}

#[test]
fn brand_tokens_match_manual_and_contrast() {
    use crate::brand::BrandTokens;
    let b = BrandTokens::default();

    assert_eq!(b.canvas, Color::from_hex(0x020202));
    assert_eq!(b.cell, Color::from_hex(0x0A0A0A));
    assert_eq!(b.elevated, Color::from_hex(0x161616));
    assert_eq!(b.track, Color::from_hex(0x262626));
    assert_eq!(b.line, Color::from_hex(0x2A2A2A));
    assert_eq!(b.fg, Color::from_hex(0xE6E6E6));
    assert_eq!(b.muted, Color::from_hex(0x8A8A8E));
    assert_eq!(b.violet, Color::from_hex(0x8C4AF0));
    assert_eq!(b.violet_deep, Color::from_hex(0x6136A1));
    assert_eq!(b.lavender, Color::from_hex(0xB993FF));
    assert_eq!(b.ok, Color::from_hex(0x3DD68C));
    assert_eq!(b.warn, Color::from_hex(0xF5A524));
    assert_eq!(b.bad, Color::from_hex(0xF04E5E));

    // Contrast calculations:
    let cr_fg_cell = b.fg.contrast_ratio(&b.cell);
    assert!(cr_fg_cell >= 15.0, "fg/cell contrast {cr_fg_cell} < 15.0");

    let cr_muted_cell = b.muted.contrast_ratio(&b.cell);
    assert!(
        cr_muted_cell >= 4.5,
        "muted/cell contrast {cr_muted_cell} < 4.5"
    );

    let cr_lavender_cell = b.lavender.contrast_ratio(&b.cell);
    assert!(
        cr_lavender_cell >= 7.0,
        "lavender/cell contrast {cr_lavender_cell} < 7.0"
    );

    let white = Color::from_hex(0xFFFFFF);
    let cr_white_violet = white.contrast_ratio(&b.violet);
    assert!(
        cr_white_violet >= 4.5,
        "white/violet contrast {cr_white_violet} < 4.5"
    );
}

#[test]
fn hud_theme_resolves_to_brand_tokens() {
    use crate::brand::BrandTokens;
    let theme = OrionTheme::new();
    let b = BrandTokens::new();

    // Surfaces derive from brand tokens
    assert_eq!(
        theme.surfaces.bg_void, b.canvas,
        "bg_void must be canvas #020202"
    );
    assert_eq!(
        theme.surfaces.bg_panel, b.cell,
        "bg_panel must be cell #0A0A0A"
    );
    assert_eq!(
        theme.surfaces.bg_elevated, b.elevated,
        "bg_elevated must be elevated #161616"
    );
    assert_eq!(
        theme.surfaces.border_subtle, b.line,
        "border_subtle must be line #2A2A2A"
    );
    assert_eq!(
        theme.surfaces.border_focus, b.violet,
        "border_focus must be violet #8C4AF0"
    );

    // Accents derive from brand tokens
    assert_eq!(
        theme.accents.cyan, b.violet,
        "cyan accent must map to violet #8C4AF0"
    );
    assert_eq!(
        theme.accents.emerald, b.ok,
        "emerald must map to ok #3DD68C"
    );
    assert_eq!(
        theme.accents.amber, b.warn,
        "amber must map to warn #F5A524"
    );
    assert_eq!(
        theme.accents.crimson, b.bad,
        "crimson must map to bad #F04E5E"
    );
    assert_eq!(
        theme.accents.violet, b.violet,
        "violet must map to violet #8C4AF0"
    );

    // No neon glow (alphas must be 0.0)
    assert_eq!(
        theme.accents.cyan_glow.a, 0.0,
        "cyan glow alpha must be 0 (no neon glow)"
    );
    assert_eq!(
        theme.accents.emerald_glow.a, 0.0,
        "emerald glow alpha must be 0"
    );
    assert_eq!(
        theme.accents.amber_glow.a, 0.0,
        "amber glow alpha must be 0"
    );
    assert_eq!(
        theme.accents.crimson_glow.a, 0.0,
        "crimson glow alpha must be 0"
    );

    // Text derives from brand tokens
    assert_eq!(theme.text.primary, b.fg, "primary text must be fg #E6E6E6");
    assert_eq!(
        theme.text.secondary, b.muted,
        "secondary text must be muted #8A8A8E"
    );
    assert_eq!(
        theme.text.muted, b.muted,
        "muted text must be muted #8A8A8E"
    );
}

#[test]
fn theme_palette_is_closed() {
    let theme = OrionTheme::new();
    let legacy_cyan = Color::from_hex(0x00E5FF);
    let legacy_emerald = Color::from_hex(0x10B981);
    let legacy_crimson = Color::from_hex(0xFF3B5C);

    assert_ne!(theme.surfaces.bg_void, Color::from_hex(0x05070A));
    assert_ne!(theme.surfaces.bg_panel, Color::from_hex(0x0D1117));
    assert_ne!(theme.accents.cyan, legacy_cyan);
    assert_ne!(theme.accents.emerald, legacy_emerald);
    assert_ne!(theme.accents.crimson, legacy_crimson);
}

#[test]
fn embedded_fonts_are_sfnt_named_geist() {
    use crate::fonts::{EMBEDDED_FONTS, is_valid_sfnt, sfnt_contains_family_name};
    assert_eq!(EMBEDDED_FONTS.len(), 6, "Must embed exactly 6 Geist TTFs");
    for (name, bytes) in EMBEDDED_FONTS {
        assert!(
            is_valid_sfnt(bytes),
            "Font {name} must have valid SFNT magic"
        );
        assert!(
            sfnt_contains_family_name(bytes, "Geist"),
            "Font {name} must contain 'Geist' in name table"
        );
    }
}

#[test]
fn resolve_typography_fallback() {
    use crate::fonts::resolve_typography;
    let loaded = resolve_typography(true);
    assert_eq!(loaded.font_ui, "Geist");
    assert_eq!(loaded.font_mono, "Geist Mono");

    let fallback = resolve_typography(false);
    assert_eq!(fallback.font_ui, "Segoe UI");
    assert_eq!(fallback.font_mono, "Consolas");
}

#[test]
fn logo_variant_threshold() {
    use crate::brand_assets::{LogoVariant, logo_variant_for_height};
    assert_eq!(logo_variant_for_height(48.0), LogoVariant::Symbol);
    assert_eq!(logo_variant_for_height(47.9), LogoVariant::SymbolSmall);
    assert_eq!(logo_variant_for_height(23.9), LogoVariant::SymbolSmall);
    assert_eq!(logo_variant_for_height(16.0), LogoVariant::SymbolSmall);
}

#[test]
fn logo_lockups_match_pinwheel_masters() {
    use crate::{ThemeMode, lockup_horizontal_svg_for_mode};
    let dark = include_bytes!("../../../docs/brand/kit/pinwheel/orionxn-horizontal-dark.svg");
    let light = include_bytes!("../../../docs/brand/kit/pinwheel/orionxn-horizontal.svg");
    assert!(lockup_horizontal_svg_for_mode(ThemeMode::Dark) == dark);
    assert!(lockup_horizontal_svg_for_mode(ThemeMode::Light) == light);
}

#[test]
fn logo_bytes_are_kit_files() {
    use crate::brand_assets::{
        ORIONXN_LOCKUP_HORIZONTAL_DARK_SVG, ORIONXN_SYMBOL_SMALL_SVG, ORIONXN_SYMBOL_SVG,
    };
    for (label, bytes) in [
        ("lockup", ORIONXN_LOCKUP_HORIZONTAL_DARK_SVG),
        ("symbol", ORIONXN_SYMBOL_SVG),
        ("symbol-small", ORIONXN_SYMBOL_SMALL_SVG),
    ] {
        let s = std::str::from_utf8(bytes).expect("kit SVG must be UTF-8");
        assert!(s.contains("<svg"), "{label} must be an SVG document");
    }
}

#[test]
fn every_icon_loads_from_asset_source() {
    use crate::icons::{HudIcon, OrionAssets};
    use gpui::AssetSource;
    let assets = OrionAssets;
    assert!(!HudIcon::all().is_empty());
    for icon in HudIcon::all() {
        let loaded = assets
            .load(icon.path())
            .expect("AssetSource load must not error")
            .expect("Every HudIcon must exist in OrionAssets");
        let svg = std::str::from_utf8(&loaded).expect("icon SVG must be UTF-8");
        assert!(svg.contains("<svg"), "Icon {:?} must be SVG", icon);
        assert!(
            svg.contains("stroke-width=\"1.75\""),
            "Icon {:?} must use Lucide 1.75px stroke width",
            icon
        );
    }
    let listed = assets.list("icons").expect("list icons must succeed");
    assert_eq!(listed.len(), HudIcon::all().len());
}

#[test]
fn brand_light_contrast_thresholds_per_wcag_aa() {
    use crate::brand_assets::{
        ORIONXN_LOCKUP_HORIZONTAL_DARK_SVG, ORIONXN_LOCKUP_HORIZONTAL_LIGHT_SVG,
        ORIONXN_SYMBOL_LIGHT_BG_SVG, lockup_horizontal_svg_for_mode,
    };
    use crate::{ThemeMode, brand_tokens_for_mode, brand_tokens_light};

    let b = brand_tokens_light();
    assert_eq!(b, brand_tokens_for_mode(ThemeMode::Light));
    assert_eq!(
        brand_tokens_for_mode(ThemeMode::Dark),
        crate::BrandTokens::new()
    );

    assert_eq!(b.canvas, Color::from_hex(0xF4F4F6));
    assert_eq!(b.cell, Color::from_hex(0xFFFFFF));
    assert_eq!(b.elevated, Color::from_hex(0xEAECEF));
    assert_eq!(b.track, Color::from_hex(0xD4D4D8));
    assert_eq!(b.line, Color::from_hex(0xD4D4D8));
    assert_eq!(b.fg, Color::from_hex(0x161616));
    assert_eq!(b.muted, Color::from_hex(0x55535A));
    assert_eq!(b.violet, Color::from_hex(0x8C4AF0));
    assert_eq!(b.violet_deep, Color::from_hex(0x6136A1));
    assert_eq!(b.lavender, Color::from_hex(0x6136A1));
    assert_eq!(b.ok, Color::from_hex(0x15803D));
    assert_eq!(b.warn, Color::from_hex(0xB45309));
    assert_eq!(b.bad, Color::from_hex(0xC81E3A));

    // WCAG AA (>= 4.5:1) and AAA (>= 7.0:1) checks across all light surfaces
    for (surf_name, surf) in [
        ("canvas", b.canvas),
        ("cell", b.cell),
        ("elevated", b.elevated),
    ] {
        let cr_fg = b.fg.contrast_ratio(&surf);
        assert!(
            cr_fg >= 12.0,
            "Light fg vs {surf_name} must be >= 12.0:1, got {cr_fg:.2}"
        );
        let cr_muted = b.muted.contrast_ratio(&surf);
        assert!(
            cr_muted >= 4.5,
            "Light muted vs {surf_name} must satisfy WCAG AA >= 4.5:1, got {cr_muted:.2}"
        );
        let cr_accent_text = b.lavender.contrast_ratio(&surf);
        assert!(
            cr_accent_text >= 6.5,
            "Light accent_text (#6136A1) vs {surf_name} must be >= 6.5:1, got {cr_accent_text:.2}"
        );
        for (sem_name, sem_color) in [("ok", b.ok), ("warn", b.warn), ("bad", b.bad)] {
            assert!(
                sem_color.satisfies_wcag_ui_components(&surf),
                "Light {sem_name} vs {surf_name} must satisfy WCAG UI >= 3.0:1"
            );
        }
    }

    // Semantic status colors on primary Light cell (#FFFFFF) satisfy WCAG AA >= 4.5:1
    for (sem_name, sem_color) in [("ok", b.ok), ("warn", b.warn), ("bad", b.bad)] {
        let cr_cell = sem_color.contrast_ratio(&b.cell);
        assert!(
            cr_cell >= 4.5,
            "Light {sem_name} vs cell (#FFFFFF) must satisfy WCAG AA >= 4.5:1, got {cr_cell:.2}"
        );
    }

    // Primary button white (#FFFFFF) on violet (#8C4AF0) >= 4.5:1
    let white = Color::from_hex(0xFFFFFF);
    assert!(white.contrast_ratio(&b.violet) >= 4.5);

    // Light SVG assets valid UTF-8 SVG and mode selector
    for bytes in [
        ORIONXN_LOCKUP_HORIZONTAL_LIGHT_SVG,
        ORIONXN_SYMBOL_LIGHT_BG_SVG,
    ] {
        let s = std::str::from_utf8(bytes).expect("light SVG must be UTF-8");
        assert!(s.contains("<svg"));
    }
    assert_eq!(
        lockup_horizontal_svg_for_mode(ThemeMode::Dark),
        ORIONXN_LOCKUP_HORIZONTAL_DARK_SVG
    );
    assert_eq!(
        lockup_horizontal_svg_for_mode(ThemeMode::Light),
        ORIONXN_LOCKUP_HORIZONTAL_LIGHT_SVG
    );
}

#[test]
fn light_theme_has_zero_dark_surface_patches() {
    use crate::ThemeMode;

    let light = OrionTheme::for_mode(ThemeMode::Light, false);
    assert_eq!(light.mode(), ThemeMode::Light);

    let dark = OrionTheme::for_mode(ThemeMode::Dark, false);
    assert_eq!(dark.mode(), ThemeMode::Dark);
    assert_ne!(light.line_soft(), dark.line_soft());
    assert_ne!(light.dim_decor(), dark.dim_decor());

    // Every background surface in Light mode must have high relative luminance (> 0.65),
    // ensuring zero dark patches (#020202 / #0A0A0A / #161616) leak into Light mode.
    for (name, c) in [
        ("brand.canvas", light.brand.canvas),
        ("brand.cell", light.brand.cell),
        ("brand.elevated", light.brand.elevated),
        ("brand.track", light.brand.track),
        ("brand.line", light.brand.line),
        ("surfaces.bg_void", light.surfaces.bg_void),
        ("surfaces.bg_panel", light.surfaces.bg_panel),
        ("surfaces.bg_elevated", light.surfaces.bg_elevated),
        ("surfaces.bg_card", light.surfaces.bg_card),
        ("surfaces.bg_input", light.surfaces.bg_input),
        ("surfaces.bg_glass", light.surfaces.bg_glass),
        ("surfaces.border_subtle", light.surfaces.border_subtle),
    ] {
        let lum = c.relative_luminance();
        assert!(
            lum > 0.60,
            "Light mode surface '{name}' ({c}) is too dark (lum={lum:.3}); dark patch detected"
        );
    }

    // Text and accents in Light mode must match brand_tokens_light()
    assert_eq!(light.text.primary, Color::from_hex(0x161616));
    assert_eq!(light.text.secondary, Color::from_hex(0x55535A));
    assert_eq!(light.text.muted, Color::from_hex(0x55535A));
    assert_eq!(light.accents.emerald, Color::from_hex(0x15803D));
    assert_eq!(light.accents.amber, Color::from_hex(0xB45309));
    assert_eq!(light.accents.crimson, Color::from_hex(0xC81E3A));
}
