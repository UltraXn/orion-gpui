//! Emotional Mood Badge & Personality Telemetry panel for Orion GPUI HUD.
//!
//! Synchronized with `mood_engine.py` to display active badges for all 7 MoodType variants:
//! FOCUS, CHILL, SARCASTIC, EXHAUSTED, SENTINEL, CREATIVE, SUPPORT.
//!
//! Features:
//! - Localized ES/EN label & short subtitle from `I18n`.
//! - Non-color-only state indicators (emoji symbol + text + theme-resolved accents).
//! - Mini progress meters with tabular numbers for energy (0..100%), patience (0..100%),
//!   and sarcasm (0..100%).
//! - Optional Affinity metrics matrix (confianza, paciencia, sarcasmo, lealtad) from `MoodEngine`.
//! - Animated transitions on emotional mood changes.
//! - Manual override pill indicator.

pub mod metrics;
pub mod panel;

pub use metrics::{
    AffinityMetrics, MoodMetric, MoodPresentation, MoodTelemetry, clamp_percentage,
    format_metric_tabular, format_percentage, format_percentage_tabular, mood_kind_to_i18n_keys,
    mood_str_to_emoji, mood_str_to_i18n_keys, mood_str_to_i18n_name_key, mood_str_to_palette,
    mood_type_to_emoji, mood_type_to_i18n_keys, mood_type_to_i18n_name_key, mood_type_to_kind,
    mood_type_to_palette, normalize_affinity_metric, normalize_metric_0_100,
    normalize_metric_ratio, percentage_u8,
};
pub use panel::MoodBadgePanel;
