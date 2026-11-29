//! Pure mathematical helpers, clamping, mood presentation, and affinity mappings.
//!
//! Synchronizes with `mood_engine.py` (all 7 canonical mood variants) and provides
//! robust percentage formatting with tabular numbers.

use orion_config::i18n::{I18n, I18nKey, MoodKind};
use orion_protocol::mood::{MoodSnapshot, MoodType};
use orion_theme::HudIcon;
use orion_theme::mood::{MoodPalette, resolve_mood_palette, resolve_mood_palette_str};

/// Total segments in a v2 mood trait bar (`canon-violet-v2.html`: 20 segments).
pub const MOOD_BAR_SEGMENTS: usize = 20;

/// Converts a percentage (`0..=100`) into filled segment count (`0..=20`).
///
/// NaN and negative inputs return `0`; values above `100.0` clamp to `20`.
pub fn segments_filled(pct: f32) -> usize {
    if !pct.is_finite() || pct <= 0.0 {
        return 0;
    }
    let clamped = pct.clamp(0.0, 100.0);
    ((clamped / 100.0) * MOOD_BAR_SEGMENTS as f32)
        .round()
        .clamp(0.0, MOOD_BAR_SEGMENTS as f32) as usize
}

/// Maps a `MoodType` to its Lucide icon for the v2 mood cell (zero emojis).
pub fn mood_icon(mood: &MoodType) -> HudIcon {
    match mood {
        MoodType::Focus => HudIcon::Target,
        MoodType::Chill => HudIcon::Coffee,
        MoodType::Sarcastic => HudIcon::Flame,
        MoodType::Exhausted => HudIcon::BatteryLow,
        MoodType::Sentinel => HudIcon::ShieldAlert,
        MoodType::Creative => HudIcon::Sparkles,
        MoodType::Support => HudIcon::HeartHandshake,
        MoodType::Unknown(_) => HudIcon::CircleHelp,
    }
}

/// Clamps an arbitrary floating-point value to the valid percentage range `[0.0, 1.0]`.
///
/// NaN values are safely coerced to `0.0`. Positive and negative infinities are
/// clamped to `1.0` and `0.0` respectively.
pub fn clamp_percentage(val: f32) -> f32 {
    if val.is_nan() {
        0.0
    } else {
        val.clamp(0.0, 1.0)
    }
}

/// Converts a floating-point value `[0.0, 1.0]` into an integer percentage `0..=100`.
pub fn percentage_u8(val: f32) -> u8 {
    (clamp_percentage(val) * 100.0).round() as u8
}

/// Normalizes an arbitrary metric value into the range `0..=100`.
///
/// NaN and negative values coerce safely to `0`. Infinities and values exceeding `100.0`
/// are capped at `100`. Fractional values are rounded to the nearest integer.
pub fn normalize_metric_0_100(val: f32) -> u8 {
    if val.is_nan() || val <= 0.0 {
        0
    } else if val.is_infinite() || val >= 100.0 {
        100
    } else {
        val.round() as u8
    }
}

/// Normalizes an arbitrary metric value to a ratio `[0.0, 1.0]`.
pub fn normalize_metric_ratio(val: f32) -> f32 {
    clamp_percentage(val)
}

/// Normalizes an affinity metric that could arrive either as a `0.0..1.0` ratio or a `0..100` score.
pub fn normalize_affinity_metric(val: f32) -> u8 {
    if val.is_nan() || val <= 0.0 {
        0
    } else if val.is_infinite() {
        100
    } else if val <= 1.0 {
        (val * 100.0).round().clamp(0.0, 100.0) as u8
    } else {
        val.round().clamp(0.0, 100.0) as u8
    }
}

/// Formats a floating-point value into a standard percentage string (e.g. `"85%"`).
pub fn format_percentage(val: f32) -> String {
    format!("{}%", percentage_u8(val))
}

/// Formats a floating-point value into a fixed-width 4-character tabular string (e.g. `" 85%"`).
pub fn format_percentage_tabular(val: f32) -> String {
    format!("{:>3}%", percentage_u8(val))
}

/// Formats an integer metric `0..=100` into a fixed-width 4-character tabular string (e.g. `" 85%"`).
pub fn format_metric_tabular(val: u8) -> String {
    format!("{:>3}%", val.min(100))
}

/// Maps an `orion_protocol::MoodType` into an `orion_config::MoodKind`.
pub fn mood_type_to_kind(mood: &MoodType) -> MoodKind {
    match mood {
        MoodType::Focus => MoodKind::Focus,
        MoodType::Chill => MoodKind::Chill,
        MoodType::Sarcastic => MoodKind::Sarcastic,
        MoodType::Exhausted => MoodKind::Exhausted,
        MoodType::Sentinel => MoodKind::Sentinel,
        MoodType::Creative => MoodKind::Creative,
        MoodType::Support => MoodKind::Support,
        MoodType::Unknown(s) => MoodKind::from_str_loose(s).unwrap_or(MoodKind::Chill),
    }
}

/// Resolves the default emoji symbol directly from an arbitrary mood string.
///
/// Guaranteed non-panicking on lowercase, uppercase, mixed-case, whitespace, unknown or empty strings.
pub fn mood_str_to_emoji(mood: &str) -> &'static str {
    let clean = mood.trim().to_ascii_uppercase();
    match clean.as_str() {
        "FOCUS" => "🧠",
        "CHILL" => "☕",
        "SARCASTIC" => "🃏",
        "EXHAUSTED" => "🔋",
        "SENTINEL" => "🛡️",
        "CREATIVE" => "💡",
        "SUPPORT" => "🧭",
        _ => "✨",
    }
}

/// Resolves the default emoji symbol directly from a `MoodType`.
pub fn mood_type_to_emoji(mood: &MoodType) -> &'static str {
    if mood.is_canonical() {
        mood.default_emoji()
    } else {
        mood_str_to_emoji(mood.as_str())
    }
}

/// Resolves the visual theme `MoodPalette` directly from an arbitrary mood string.
///
/// Guaranteed non-panicking on lowercase, uppercase, mixed-case, whitespace, unknown or empty strings.
pub fn mood_str_to_palette(mood: &str) -> MoodPalette {
    resolve_mood_palette_str(mood)
}

/// Resolves the visual theme `MoodPalette` directly from a `MoodType`.
pub fn mood_type_to_palette(mood: &MoodType) -> MoodPalette {
    resolve_mood_palette(mood)
}

/// Returns the triplet of `(Name, Subtitle, Description)` `I18nKey`s for a `MoodKind`.
pub fn mood_kind_to_i18n_keys(kind: MoodKind) -> (I18nKey, I18nKey, I18nKey) {
    match kind {
        MoodKind::Focus => (
            I18nKey::MoodFocusName,
            I18nKey::MoodFocusSubtitle,
            I18nKey::MoodFocusDescription,
        ),
        MoodKind::Chill => (
            I18nKey::MoodChillName,
            I18nKey::MoodChillSubtitle,
            I18nKey::MoodChillDescription,
        ),
        MoodKind::Sarcastic => (
            I18nKey::MoodSarcasticName,
            I18nKey::MoodSarcasticSubtitle,
            I18nKey::MoodSarcasticDescription,
        ),
        MoodKind::Exhausted => (
            I18nKey::MoodExhaustedName,
            I18nKey::MoodExhaustedSubtitle,
            I18nKey::MoodExhaustedDescription,
        ),
        MoodKind::Sentinel => (
            I18nKey::MoodSentinelName,
            I18nKey::MoodSentinelSubtitle,
            I18nKey::MoodSentinelDescription,
        ),
        MoodKind::Creative => (
            I18nKey::MoodCreativeName,
            I18nKey::MoodCreativeSubtitle,
            I18nKey::MoodCreativeDescription,
        ),
        MoodKind::Support => (
            I18nKey::MoodSupportName,
            I18nKey::MoodSupportSubtitle,
            I18nKey::MoodSupportDescription,
        ),
    }
}

/// Returns the triplet of `(Name, Subtitle, Description)` `I18nKey`s for a `MoodType`.
pub fn mood_type_to_i18n_keys(mood: &MoodType) -> (I18nKey, I18nKey, I18nKey) {
    let kind = mood_type_to_kind(mood);
    mood_kind_to_i18n_keys(kind)
}

/// Returns the triplet of `(Name, Subtitle, Description)` `I18nKey`s for an arbitrary mood string.
pub fn mood_str_to_i18n_keys(mood: &str) -> (I18nKey, I18nKey, I18nKey) {
    let kind = MoodKind::from_str_loose(mood).unwrap_or(MoodKind::Chill);
    mood_kind_to_i18n_keys(kind)
}

/// Returns the localized name `I18nKey` for a `MoodType`.
pub fn mood_type_to_i18n_name_key(mood: &MoodType) -> I18nKey {
    mood_type_to_i18n_keys(mood).0
}

/// Returns the localized name `I18nKey` for an arbitrary mood string.
pub fn mood_str_to_i18n_name_key(mood: &str) -> I18nKey {
    mood_str_to_i18n_keys(mood).0
}

/// User affinity metrics matrix (confianza, paciencia, sarcasmo, lealtad).
///
/// Corresponds to `MoodEngine`, `RBAC_DEFAULT_AFFINITY`, and `orion_user_affinity`.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct AffinityMetrics {
    pub confianza: u8,
    pub paciencia: u8,
    pub sarcasmo: u8,
    pub lealtad: u8,
}

impl AffinityMetrics {
    /// Constructs normalized affinity metrics from floating-point or integer inputs.
    pub fn new(confianza: f32, paciencia: f32, sarcasmo: f32, lealtad: f32) -> Self {
        Self {
            confianza: normalize_affinity_metric(confianza),
            paciencia: normalize_affinity_metric(paciencia),
            sarcasmo: normalize_affinity_metric(sarcasmo),
            lealtad: normalize_affinity_metric(lealtad),
        }
    }

    /// Constructs affinity metrics matching `RBAC_DEFAULT_AFFINITY` in `mood_engine.py`.
    pub fn from_rbac_level(level: u8) -> Self {
        match level {
            0 => Self {
                confianza: 100,
                paciencia: 100,
                sarcasmo: 75,
                lealtad: 100,
            },
            1 => Self {
                confianza: 90,
                paciencia: 90,
                sarcasmo: 60,
                lealtad: 90,
            },
            2 => Self {
                confianza: 75,
                paciencia: 80,
                sarcasmo: 50,
                lealtad: 75,
            },
            3 => Self {
                confianza: 50,
                paciencia: 70,
                sarcasmo: 35,
                lealtad: 30,
            },
            _ => Self {
                confianza: 10,
                paciencia: 20,
                sarcasmo: 85,
                lealtad: 0,
            },
        }
    }

    /// Returns ratios in `[0.0, 1.0]` for rendering progress meters.
    pub fn confianza_ratio(&self) -> f32 {
        self.confianza as f32 / 100.0
    }

    pub fn paciencia_ratio(&self) -> f32 {
        self.paciencia as f32 / 100.0
    }

    pub fn sarcasmo_ratio(&self) -> f32 {
        self.sarcasmo as f32 / 100.0
    }

    pub fn lealtad_ratio(&self) -> f32 {
        self.lealtad as f32 / 100.0
    }

    /// Returns localized labels `(Confianza, Paciencia, Sarcasmo, Lealtad)` via `I18n`.
    pub fn localized_labels(
        i18n: &I18n,
    ) -> (&'static str, &'static str, &'static str, &'static str) {
        (
            i18n.t(I18nKey::AffinityTrust),
            i18n.t(I18nKey::AffinityPatience),
            i18n.t(I18nKey::AffinitySarcasm),
            i18n.t(I18nKey::AffinityLoyalty),
        )
    }
}

/// Single personality telemetry progress metric (energy, patience, sarcasm).
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct MoodMetric {
    pub key: I18nKey,
    pub raw: f32,
    pub clamped: f32,
    pub percentage: u8,
}

impl MoodMetric {
    pub fn new(key: I18nKey, raw: f32) -> Self {
        let clamped = clamp_percentage(raw);
        let percentage = percentage_u8(clamped);
        Self {
            key,
            raw,
            clamped,
            percentage,
        }
    }

    /// Returns the localized label using the provided `I18n` coordinator.
    pub fn label<'a>(&self, i18n: &'a I18n) -> &'a str {
        i18n.t(self.key)
    }

    /// Formats as standard `"85%"`.
    pub fn formatted(&self) -> String {
        format!("{}%", self.percentage)
    }

    /// Formats as tabular aligned `" 85%"`.
    pub fn formatted_tabular(&self) -> String {
        format!("{:>3}%", self.percentage)
    }
}

/// Visual presentation bundle for an active emotional mood.
#[derive(Debug, Clone, PartialEq)]
pub struct MoodPresentation {
    pub mood_type: MoodType,
    pub kind: MoodKind,
    /// Emoji sent by `mood_engine.py` when present, otherwise the palette default.
    pub emoji: String,
    /// Localized name; for an unrecognized mood, "Unknown (<raw name>)".
    pub name: String,
    /// `true` when the server sent a mood the HUD does not recognize (Q4-22).
    pub is_unknown: bool,
    pub subtitle: &'static str,
    pub description: &'static str,
    pub palette: MoodPalette,
}

/// Longest raw (unrecognized) mood name shown next to "Unknown".
pub const MAX_RAW_MOOD_CHARS: usize = 24;

impl MoodPresentation {
    /// Resolves full presentation from a `MoodType` and `I18n` instance.
    pub fn from_mood(mood: &MoodType, i18n: &I18n) -> Self {
        Self::from_mood_with_emoji(mood, "", i18n)
    }

    /// Like [`Self::from_mood`], preferring the server emoji when it is not empty.
    ///
    /// A mood that is neither canonical nor loosely recognizable is shown as
    /// "Unknown (<raw>)" instead of being disguised as Chill (Q4-22).
    pub fn from_mood_with_emoji(mood: &MoodType, server_emoji: &str, i18n: &I18n) -> Self {
        let kind = mood_type_to_kind(mood);
        let palette = resolve_mood_palette(mood);
        let default_emoji = if mood.is_canonical() {
            palette.emoji
        } else {
            mood_type_to_emoji(mood)
        };
        let emoji = match server_emoji.trim() {
            "" => default_emoji.to_string(),
            e => e.to_string(),
        };

        let is_unknown = match mood {
            MoodType::Unknown(raw) => MoodKind::from_str_loose(raw).is_none(),
            _ => false,
        };
        let (name, subtitle, description) = if is_unknown {
            let raw: String = mood
                .as_str()
                .trim()
                .chars()
                .take(MAX_RAW_MOOD_CHARS)
                .collect();
            let base = i18n.t(I18nKey::MoodUnknownName);
            let name = if raw.is_empty() {
                base.to_string()
            } else {
                format!("{base} ({raw})")
            };
            (
                name,
                i18n.t(I18nKey::MoodUnknownSubtitle),
                i18n.t(I18nKey::MoodUnknownDescription),
            )
        } else {
            (
                i18n.mood_name(kind).to_string(),
                i18n.mood_subtitle(kind),
                i18n.mood_description(kind),
            )
        };

        Self {
            mood_type: mood.clone(),
            kind,
            emoji,
            name,
            is_unknown,
            subtitle,
            description,
            palette,
        }
    }
}

/// High-level personality and emotional telemetry snapshot ready for HUD rendering.
#[derive(Debug, Clone, PartialEq)]
pub struct MoodTelemetry {
    pub presentation: MoodPresentation,
    pub energy: MoodMetric,
    pub patience: MoodMetric,
    pub sarcasm: MoodMetric,
    pub manual_override: bool,
    pub updated_ts: f64,
    pub affinity: Option<AffinityMetrics>,
}

impl MoodTelemetry {
    /// Constructs telemetry snapshot from `MoodSnapshot` and `I18n`.
    pub fn from_snapshot(snapshot: &MoodSnapshot, i18n: &I18n) -> Self {
        Self::from_snapshot_with_affinity(snapshot, None, i18n)
    }

    /// Constructs telemetry snapshot with optional affinity matrix.
    pub fn from_snapshot_with_affinity(
        snapshot: &MoodSnapshot,
        affinity: Option<AffinityMetrics>,
        i18n: &I18n,
    ) -> Self {
        let presentation =
            MoodPresentation::from_mood_with_emoji(&snapshot.current_mood, &snapshot.emoji, i18n);
        let energy = MoodMetric::new(I18nKey::MoodEnergy, snapshot.energy);
        let patience = MoodMetric::new(I18nKey::MoodPatience, snapshot.patience);
        let sarcasm = MoodMetric::new(I18nKey::MoodSarcasm, snapshot.sarcasm);

        Self {
            presentation,
            energy,
            patience,
            sarcasm,
            manual_override: snapshot.manual_override,
            updated_ts: snapshot.updated_ts,
            affinity,
        }
    }

    /// Localized status string for the manual override indicator.
    pub fn override_label<'a>(&self, i18n: &'a I18n) -> &'a str {
        if self.manual_override {
            i18n.t(I18nKey::MoodManualOverride)
        } else {
            i18n.t(I18nKey::MoodAutomatic)
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn test_percentage_clamping_and_formatting() {
        // Underflow / negative bounds
        assert_eq!(clamp_percentage(-10.0), 0.0);
        assert_eq!(clamp_percentage(-0.001), 0.0);
        assert_eq!(percentage_u8(-5.0), 0);
        assert_eq!(format_percentage(-1.0), "0%");
        assert_eq!(format_percentage_tabular(-1.0), "  0%");

        // Nominal values
        assert_eq!(clamp_percentage(0.0), 0.0);
        assert_eq!(percentage_u8(0.0), 0);
        assert_eq!(format_percentage(0.0), "0%");

        assert_eq!(clamp_percentage(0.5), 0.5);
        assert_eq!(percentage_u8(0.5), 50);
        assert_eq!(format_percentage(0.5), "50%");
        assert_eq!(format_percentage_tabular(0.5), " 50%");

        assert_eq!(clamp_percentage(0.85), 0.85);
        assert_eq!(percentage_u8(0.85), 85);
        assert_eq!(format_percentage(0.85), "85%");

        assert_eq!(clamp_percentage(0.999), 0.999);
        assert_eq!(percentage_u8(0.999), 100);

        assert_eq!(clamp_percentage(1.0), 1.0);
        assert_eq!(percentage_u8(1.0), 100);
        assert_eq!(format_percentage(1.0), "100%");
        assert_eq!(format_percentage_tabular(1.0), "100%");

        // Overflow bounds
        assert_eq!(clamp_percentage(1.01), 1.0);
        assert_eq!(clamp_percentage(150.0), 1.0);
        assert_eq!(percentage_u8(10.0), 100);
        assert_eq!(format_percentage(2.5), "100%");
        assert_eq!(format_percentage_tabular(2.5), "100%");

        // IEEE 754 specials: NaN and infinities
        assert_eq!(clamp_percentage(f32::NAN), 0.0);
        assert_eq!(percentage_u8(f32::NAN), 0);
        assert_eq!(clamp_percentage(f32::INFINITY), 1.0);
        assert_eq!(percentage_u8(f32::INFINITY), 100);
        assert_eq!(clamp_percentage(f32::NEG_INFINITY), 0.0);
        assert_eq!(percentage_u8(f32::NEG_INFINITY), 0);
    }

    #[test]
    fn test_normalize_metric_0_to_100_exhaustive() {
        // Underflow / negative bounds
        assert_eq!(normalize_metric_0_100(-100.0), 0);
        assert_eq!(normalize_metric_0_100(-0.5), 0);
        assert_eq!(normalize_metric_0_100(0.0), 0);

        // Nominal values
        assert_eq!(normalize_metric_0_100(1.0), 1);
        assert_eq!(normalize_metric_0_100(25.0), 25);
        assert_eq!(normalize_metric_0_100(50.0), 50);
        assert_eq!(normalize_metric_0_100(75.4), 75);
        assert_eq!(normalize_metric_0_100(75.6), 76);
        assert_eq!(normalize_metric_0_100(100.0), 100);

        // Overflow bounds
        assert_eq!(normalize_metric_0_100(100.1), 100);
        assert_eq!(normalize_metric_0_100(250.0), 100);

        // IEEE 754 specials
        assert_eq!(normalize_metric_0_100(f32::NAN), 0);
        assert_eq!(normalize_metric_0_100(f32::INFINITY), 100);
        assert_eq!(normalize_metric_0_100(f32::NEG_INFINITY), 0);

        // Ratio & tabular formatting
        assert_eq!(normalize_metric_ratio(0.85), 0.85);
        assert_eq!(format_metric_tabular(50), " 50%");
        assert_eq!(format_metric_tabular(100), "100%");
        assert_eq!(format_metric_tabular(5), "  5%");
        assert_eq!(format_metric_tabular(150), "100%");
    }

    #[test]
    fn test_normalize_affinity_metric_scales() {
        // 0..1 ratio scale
        assert_eq!(normalize_affinity_metric(0.0), 0);
        assert_eq!(normalize_affinity_metric(0.50), 50);
        assert_eq!(normalize_affinity_metric(0.85), 85);
        assert_eq!(normalize_affinity_metric(1.0), 100);

        // 0..100 integer/float scale
        assert_eq!(normalize_affinity_metric(10.0), 10);
        assert_eq!(normalize_affinity_metric(75.0), 75);
        assert_eq!(normalize_affinity_metric(90.0), 90);
        assert_eq!(normalize_affinity_metric(100.0), 100);

        // Bounds and specials
        assert_eq!(normalize_affinity_metric(-5.0), 0);
        assert_eq!(normalize_affinity_metric(150.0), 100);
        assert_eq!(normalize_affinity_metric(f32::NAN), 0);
        assert_eq!(normalize_affinity_metric(f32::INFINITY), 100);
    }

    #[test]
    fn test_all_7_mood_type_mappings_and_presentation() {
        let all_moods = [
            (
                MoodType::Focus,
                MoodKind::Focus,
                "🧠",
                "FOCUS",
                I18nKey::MoodFocusName,
                I18nKey::MoodFocusSubtitle,
                I18nKey::MoodFocusDescription,
            ),
            (
                MoodType::Chill,
                MoodKind::Chill,
                "☕",
                "CHILL",
                I18nKey::MoodChillName,
                I18nKey::MoodChillSubtitle,
                I18nKey::MoodChillDescription,
            ),
            (
                MoodType::Sarcastic,
                MoodKind::Sarcastic,
                "🃏",
                "SARCASTIC",
                I18nKey::MoodSarcasticName,
                I18nKey::MoodSarcasticSubtitle,
                I18nKey::MoodSarcasticDescription,
            ),
            (
                MoodType::Exhausted,
                MoodKind::Exhausted,
                "🔋",
                "EXHAUSTED",
                I18nKey::MoodExhaustedName,
                I18nKey::MoodExhaustedSubtitle,
                I18nKey::MoodExhaustedDescription,
            ),
            (
                MoodType::Sentinel,
                MoodKind::Sentinel,
                "🛡️",
                "SENTINEL",
                I18nKey::MoodSentinelName,
                I18nKey::MoodSentinelSubtitle,
                I18nKey::MoodSentinelDescription,
            ),
            (
                MoodType::Creative,
                MoodKind::Creative,
                "💡",
                "CREATIVE",
                I18nKey::MoodCreativeName,
                I18nKey::MoodCreativeSubtitle,
                I18nKey::MoodCreativeDescription,
            ),
            (
                MoodType::Support,
                MoodKind::Support,
                "🧭",
                "SUPPORT",
                I18nKey::MoodSupportName,
                I18nKey::MoodSupportSubtitle,
                I18nKey::MoodSupportDescription,
            ),
        ];

        let i18n_es = I18n::es();
        let i18n_en = I18n::en();

        for (
            mood_type,
            expected_kind,
            expected_emoji,
            expected_name,
            expected_name_key,
            expected_sub_key,
            expected_desc_key,
        ) in all_moods
        {
            // 1. Kind conversion
            assert_eq!(mood_type_to_kind(&mood_type), expected_kind);

            // 2. Protocol emoji & string
            assert_eq!(mood_type.default_emoji(), expected_emoji);
            assert_eq!(mood_type.as_str(), expected_name);
            assert!(mood_type.is_canonical());

            // 3. Pure mapping functions (string & MoodType)
            assert_eq!(mood_str_to_emoji(expected_name), expected_emoji);
            assert_eq!(mood_type_to_emoji(&mood_type), expected_emoji);

            assert_eq!(mood_str_to_palette(expected_name).name, expected_name);
            assert_eq!(mood_type_to_palette(&mood_type).name, expected_name);

            let keys_from_type = mood_type_to_i18n_keys(&mood_type);
            assert_eq!(
                keys_from_type,
                (expected_name_key, expected_sub_key, expected_desc_key)
            );
            assert_eq!(mood_type_to_i18n_name_key(&mood_type), expected_name_key);

            let keys_from_str = mood_str_to_i18n_keys(expected_name);
            assert_eq!(
                keys_from_str,
                (expected_name_key, expected_sub_key, expected_desc_key)
            );
            assert_eq!(mood_str_to_i18n_name_key(expected_name), expected_name_key);

            // 4. Spanish presentation
            let pres_es = MoodPresentation::from_mood(&mood_type, &i18n_es);
            assert_eq!(pres_es.kind, expected_kind);
            assert_eq!(pres_es.emoji, expected_emoji);
            assert_eq!(pres_es.palette.name, expected_name);
            assert!(!pres_es.name.trim().is_empty());
            assert!(!pres_es.subtitle.trim().is_empty());
            assert!(!pres_es.description.trim().is_empty());

            // 5. English presentation
            let pres_en = MoodPresentation::from_mood(&mood_type, &i18n_en);
            assert_eq!(pres_en.kind, expected_kind);
            assert_eq!(pres_en.emoji, expected_emoji);
            assert_eq!(pres_en.palette.name, expected_name);
            assert!(!pres_en.name.trim().is_empty());
            assert!(!pres_en.subtitle.trim().is_empty());
            assert!(!pres_en.description.trim().is_empty());

            // Verify symmetry (ES and EN names should not be identical for these moods)
            assert_ne!(
                pres_es.subtitle, pres_en.subtitle,
                "Subtitle for {:?} must be localized differently in ES and EN",
                mood_type
            );
        }
    }

    #[test]
    fn test_lowercase_mood_pure_mappings() {
        let lowercase_cases = [
            ("focus", "🧠", "FOCUS", I18nKey::MoodFocusName),
            ("chill", "☕", "CHILL", I18nKey::MoodChillName),
            ("sarcastic", "🃏", "SARCASTIC", I18nKey::MoodSarcasticName),
            ("exhausted", "🔋", "EXHAUSTED", I18nKey::MoodExhaustedName),
            ("sentinel", "🛡️", "SENTINEL", I18nKey::MoodSentinelName),
            ("creative", "💡", "CREATIVE", I18nKey::MoodCreativeName),
            ("support", "🧭", "SUPPORT", I18nKey::MoodSupportName),
        ];

        for (low_str, expected_emoji, expected_pal_name, expected_key) in lowercase_cases {
            assert_eq!(mood_str_to_emoji(low_str), expected_emoji);
            assert_eq!(mood_str_to_palette(low_str).name, expected_pal_name);
            assert_eq!(mood_str_to_i18n_name_key(low_str), expected_key);
        }
    }

    #[test]
    fn test_unknown_and_empty_mood_pure_mappings_no_panic() {
        let empty_cases = ["", "   ", "\t\n"];
        for empty_str in empty_cases {
            assert_eq!(mood_str_to_emoji(empty_str), "✨");
            assert_eq!(mood_str_to_palette(empty_str).name, "UNKNOWN");
            let (name_key, sub_key, desc_key) = mood_str_to_i18n_keys(empty_str);
            assert_eq!(name_key, I18nKey::MoodChillName);
            assert_eq!(sub_key, I18nKey::MoodChillSubtitle);
            assert_eq!(desc_key, I18nKey::MoodChillDescription);
            assert_eq!(mood_str_to_i18n_name_key(empty_str), I18nKey::MoodChillName);
        }

        let unknown_cases = ["UNKNOWN", "ALIEN_MOOD", "something_obscure", "1234"];
        for unknown_str in unknown_cases {
            assert_eq!(mood_str_to_emoji(unknown_str), "✨");
            assert_eq!(mood_str_to_palette(unknown_str).name, "UNKNOWN");
            assert_eq!(
                mood_str_to_i18n_name_key(unknown_str),
                I18nKey::MoodChillName
            );
        }

        // Test MoodType::Unknown variants
        let unknown_type_empty = MoodType::Unknown("".to_string());
        assert_eq!(mood_type_to_emoji(&unknown_type_empty), "✨");
        assert_eq!(mood_type_to_palette(&unknown_type_empty).name, "UNKNOWN");
        assert_eq!(
            mood_type_to_i18n_name_key(&unknown_type_empty),
            I18nKey::MoodChillName
        );

        let unknown_type_custom = MoodType::Unknown("XYZZY_TEST".to_string());
        assert_eq!(mood_type_to_emoji(&unknown_type_custom), "✨");
        assert_eq!(mood_type_to_palette(&unknown_type_custom).name, "UNKNOWN");
        assert_eq!(
            mood_type_to_i18n_name_key(&unknown_type_custom),
            I18nKey::MoodChillName
        );
    }

    #[test]
    fn test_unknown_mood_fallback_graceful_handling() {
        let unknown = MoodType::Unknown("HACKER".to_string());
        let i18n = I18n::es();
        let pres = MoodPresentation::from_mood(&unknown, &i18n);

        // "HACKER" matches Focus in loose mapping
        assert_eq!(pres.kind, MoodKind::Focus);
        assert_eq!(pres.name, "Enfocado");

        assert!(!pres.is_unknown);

        // Q4-22: an unrecognized mood is not disguised as "Relajado".
        let weird = MoodType::Unknown("XYZZY_NONEXISTENT".to_string());
        let pres_weird = MoodPresentation::from_mood(&weird, &i18n);
        assert!(pres_weird.is_unknown);
        assert_eq!(pres_weird.name, "Desconocido (XYZZY_NONEXISTENT)");
        assert_eq!(pres_weird.subtitle, i18n.t(I18nKey::MoodUnknownSubtitle));
        assert_eq!(
            pres_weird.description,
            i18n.t(I18nKey::MoodUnknownDescription)
        );
        assert_eq!(pres_weird.emoji, "✨");

        // The server emoji wins when present.
        let with_emoji = MoodPresentation::from_mood_with_emoji(&weird, "🦄", &I18n::en());
        assert_eq!(with_emoji.emoji, "🦄");
        assert_eq!(with_emoji.name, "Unknown (XYZZY_NONEXISTENT)");
        let blank = MoodPresentation::from_mood_with_emoji(&MoodType::Focus, "  ", &i18n);
        assert_eq!(blank.emoji, "🧠");
    }

    #[test]
    fn test_affinity_metrics_rbac_and_custom() {
        // RBAC 0: Creador / Nero (100, 100, 75, 100)
        let aff_0 = AffinityMetrics::from_rbac_level(0);
        assert_eq!(aff_0.confianza, 100);
        assert_eq!(aff_0.paciencia, 100);
        assert_eq!(aff_0.sarcasmo, 75);
        assert_eq!(aff_0.lealtad, 100);
        assert_eq!(aff_0.confianza_ratio(), 1.0);
        assert_eq!(aff_0.sarcasmo_ratio(), 0.75);

        // RBAC 1: Círculo Íntimo (90, 90, 60, 90)
        let aff_1 = AffinityMetrics::from_rbac_level(1);
        assert_eq!(aff_1.confianza, 90);
        assert_eq!(aff_1.paciencia, 90);
        assert_eq!(aff_1.sarcasmo, 60);
        assert_eq!(aff_1.lealtad, 90);

        // RBAC 2: Amigos (75, 80, 50, 75)
        let aff_2 = AffinityMetrics::from_rbac_level(2);
        assert_eq!(aff_2.confianza, 75);
        assert_eq!(aff_2.paciencia, 80);
        assert_eq!(aff_2.sarcasmo, 50);
        assert_eq!(aff_2.lealtad, 75);

        // RBAC 3: Comunidad (50, 70, 35, 30)
        let aff_3 = AffinityMetrics::from_rbac_level(3);
        assert_eq!(aff_3.confianza, 50);
        assert_eq!(aff_3.paciencia, 70);
        assert_eq!(aff_3.sarcasmo, 35);
        assert_eq!(aff_3.lealtad, 30);

        // RBAC 4: Restringido / Hostil (10, 20, 85, 0)
        let aff_4 = AffinityMetrics::from_rbac_level(4);
        assert_eq!(aff_4.confianza, 10);
        assert_eq!(aff_4.paciencia, 20);
        assert_eq!(aff_4.sarcasmo, 85);
        assert_eq!(aff_4.lealtad, 0);

        // Custom normalized metrics
        let custom = AffinityMetrics::new(88.4, 45.2, 70.9, 99.8);
        assert_eq!(custom.confianza, 88);
        assert_eq!(custom.paciencia, 45);
        assert_eq!(custom.sarcasmo, 71);
        assert_eq!(custom.lealtad, 100);

        // Localized labels
        let (es_c, es_p, es_s, es_l) = AffinityMetrics::localized_labels(&I18n::es());
        assert_eq!(es_c, "Confianza");
        assert_eq!(es_p, "Paciencia");
        assert_eq!(es_s, "Sarcasmo");
        assert_eq!(es_l, "Lealtad");

        let (en_c, en_p, en_s, en_l) = AffinityMetrics::localized_labels(&I18n::en());
        assert_eq!(en_c, "Trust");
        assert_eq!(en_p, "Patience");
        assert_eq!(en_s, "Sarcasm");
        assert_eq!(en_l, "Loyalty");
    }

    #[test]
    fn test_mood_telemetry_from_snapshot_with_affinity() {
        let i18n_es = I18n::es();
        let snapshot = MoodSnapshot {
            current_mood: MoodType::Sentinel,
            emoji: "🛡️".to_string(),
            energy: 0.72,
            patience: 0.20,
            sarcasm: 0.10,
            manual_override: true,
            updated_ts: 1731460000.0,
        };

        let aff = AffinityMetrics::from_rbac_level(0);
        let telemetry = MoodTelemetry::from_snapshot_with_affinity(&snapshot, Some(aff), &i18n_es);
        assert_eq!(telemetry.presentation.kind, MoodKind::Sentinel);
        assert_eq!(telemetry.energy.percentage, 72);
        assert_eq!(telemetry.patience.percentage, 20);
        assert_eq!(telemetry.sarcasm.percentage, 10);
        assert!(telemetry.manual_override);
        assert_eq!(telemetry.override_label(&i18n_es), "Control Manual");
        assert_eq!(telemetry.affinity, Some(aff));

        let i18n_en = I18n::en();
        assert_eq!(telemetry.override_label(&i18n_en), "Manual Override");

        let automatic_snapshot = MoodSnapshot {
            manual_override: false,
            ..snapshot
        };
        let auto_telemetry = MoodTelemetry::from_snapshot(&automatic_snapshot, &i18n_es);
        assert_eq!(auto_telemetry.override_label(&i18n_es), "Automático");
        assert_eq!(auto_telemetry.override_label(&i18n_en), "Automatic");
        assert_eq!(auto_telemetry.affinity, None);
    }
}
