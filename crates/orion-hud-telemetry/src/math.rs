//! Pure mathematical, geometric, and threshold helpers for RTX 3080 Ti Hardware Telemetry HUD.
//!
//! Enforces:
//! - Orion Hardware Rule: 270W Safe Cap on Nero's RTX 3080 Ti.
//! - Power classification: Nominal (<245W), Amber Warning (>=245W, <270W), Crimson Alarm (>=270W PSU cap breach).
//! - Temperature classification: Nominal (<75°C), Warning (75..=84°C), Critical (>=85°C).
//! - Zero-division safe VRAM metrics (`total_mb == 0` guard).
//! - Sparkline normalization and 2D canvas point projection.
//! - WCAG non-color-only indicators (symbol + localized `I18nKey` text).
//! - Data freshness classification: NoData, Stale, Live based on snapshot timestamp.

use orion_config::i18n::{I18n, I18nKey, Locale};

/// Safe power cap for Nero's RTX 3080 Ti PSU (Watts).
pub const DEFAULT_PSU_SAFE_CAP_W: f32 = 270.0;

/// Amber warning threshold: 25 Watts below the 270W safe cap.
pub const POWER_AMBER_ALERT_THRESHOLD_W: f32 = 245.0;

/// Nominal temperature ceiling (°C).
pub const TEMP_NOMINAL_MAX_C: u32 = 75;

/// Warning temperature ceiling (°C) before critical alarm.
pub const TEMP_WARNING_MAX_C: u32 = 85;

/// Nero's physical RTX 3080 Ti VRAM capacity in MB (12 GB).
pub const RTX_3080_TI_VRAM_TOTAL_MB: u32 = 12288;

/// Default staleness threshold in seconds for telemetry snapshots.
pub const DEFAULT_STALE_THRESHOLD_SECS: f64 = 5.0;

/// Power draw severity classification.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum PowerAlertLevel {
    /// Power draw is safely within normal operating limits (< 245W).
    Nominal,
    /// Amber alert: near safe PSU limit (>= 245W, < 270W).
    WarningAmber,
    /// Crimson alarm: safe PSU cap breached (>= 270W).
    AlarmCrimson,
}

impl PowerAlertLevel {
    /// Returns true if power is in safe nominal operating limits.
    #[inline]
    pub fn is_nominal(&self) -> bool {
        matches!(self, Self::Nominal)
    }

    /// Returns true if power is in the amber warning zone.
    #[inline]
    pub fn is_warning(&self) -> bool {
        matches!(self, Self::WarningAmber)
    }

    /// Returns true if the PSU safe cap has been reached or breached.
    #[inline]
    pub fn is_alarm(&self) -> bool {
        matches!(self, Self::AlarmCrimson)
    }

    /// Localized text of the badge (render with `I18n::t`). The cap value is not part
    /// of the text: the HUD appends the real `psu_safe_cap_w`.
    #[inline]
    pub fn i18n_key(&self) -> I18nKey {
        match self {
            Self::Nominal => I18nKey::GpuPsuCapNominal,
            Self::WarningAmber => I18nKey::GpuPsuCapWarning,
            Self::AlarmCrimson => I18nKey::GpuPsuCapAlert,
        }
    }

    /// WCAG-compliant status icon/symbol.
    #[inline]
    pub fn badge_symbol(&self) -> &'static str {
        match self {
            Self::Nominal => "✓",
            Self::WarningAmber => "▲",
            Self::AlarmCrimson => "🚨",
        }
    }
}

/// Classifies GPU power draw relative to the configured PSU safe cap.
#[inline]
pub fn classify_power(power_draw_w: f32, psu_safe_cap_w: f32) -> PowerAlertLevel {
    if !power_draw_w.is_finite() || power_draw_w <= 0.0 {
        return PowerAlertLevel::Nominal;
    }

    let effective_cap = if psu_safe_cap_w.is_finite() && psu_safe_cap_w > 0.0 {
        psu_safe_cap_w
    } else {
        DEFAULT_PSU_SAFE_CAP_W
    };

    let amber_threshold = (effective_cap - 25.0).max(0.0);

    if power_draw_w >= effective_cap {
        PowerAlertLevel::AlarmCrimson
    } else if power_draw_w >= amber_threshold {
        PowerAlertLevel::WarningAmber
    } else {
        PowerAlertLevel::Nominal
    }
}

/// Computes power ratio in `[0.0, 1.0]` relative to PSU safe cap.
///
/// Pure, zero-division safe: falls back to `DEFAULT_PSU_SAFE_CAP_W` if cap is <= 0 or non-finite.
#[inline]
pub fn compute_power_ratio(power_w: f32, psu_cap_w: f32) -> f32 {
    if !power_w.is_finite() || power_w <= 0.0 {
        return 0.0;
    }
    let effective_cap = if psu_cap_w.is_finite() && psu_cap_w > 0.0 {
        psu_cap_w
    } else {
        DEFAULT_PSU_SAFE_CAP_W
    };
    (power_w / effective_cap).clamp(0.0, 1.0)
}

/// Computes power percentage in `[0.0, 100.0]` relative to PSU safe cap.
#[inline]
pub fn compute_power_pct(power_w: f32, psu_cap_w: f32) -> f32 {
    compute_power_ratio(power_w, psu_cap_w) * 100.0
}

/// GPU core temperature severity classification.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum TempAlertLevel {
    /// Safe thermal range (< 75°C).
    Nominal,
    /// Warm thermal range (75°C ..= 84°C).
    Warning,
    /// Critical thermal range (>= 85°C).
    Critical,
}

impl TempAlertLevel {
    #[inline]
    pub fn is_nominal(&self) -> bool {
        matches!(self, Self::Nominal)
    }

    #[inline]
    pub fn is_warning(&self) -> bool {
        matches!(self, Self::Warning)
    }

    #[inline]
    pub fn is_critical(&self) -> bool {
        matches!(self, Self::Critical)
    }

    /// Localized text of the thermal badge (render with `I18n::t`).
    #[inline]
    pub fn i18n_key(&self) -> I18nKey {
        match self {
            Self::Nominal => I18nKey::GpuTempNominal,
            Self::Warning => I18nKey::GpuTempWarningAlert,
            Self::Critical => I18nKey::GpuTempCriticalAlert,
        }
    }

    /// WCAG-compliant status icon/symbol.
    #[inline]
    pub fn badge_symbol(&self) -> &'static str {
        match self {
            Self::Nominal => "✓",
            Self::Warning => "▲",
            Self::Critical => "🔥",
        }
    }
}

/// Classifies GPU temperature into thermal brackets.
#[inline]
pub fn classify_temperature(temp_c: u32) -> TempAlertLevel {
    if temp_c >= TEMP_WARNING_MAX_C {
        TempAlertLevel::Critical
    } else if temp_c >= TEMP_NOMINAL_MAX_C {
        TempAlertLevel::Warning
    } else {
        TempAlertLevel::Nominal
    }
}

/// Computes temperature ratio relative to a maximum scale (e.g. 100°C).
///
/// Guaranteed zero-division safe: returns `0.0` if `max_temp_c == 0`.
#[inline]
pub fn compute_temp_ratio(temp_c: u32, max_temp_c: u32) -> f32 {
    if max_temp_c == 0 {
        return 0.0;
    }
    ((temp_c as f32) / (max_temp_c as f32)).clamp(0.0, 1.0)
}

/// Computes temperature percentage in `[0.0, 100.0]`.
#[inline]
pub fn compute_temp_pct(temp_c: u32, max_temp_c: u32) -> f32 {
    compute_temp_ratio(temp_c, max_temp_c) * 100.0
}

/// Computes the normalized VRAM ratio in `[0.0, 1.0]`.
///
/// Guaranteed zero-division safe: returns `0.0` if `total_mb == 0`.
#[inline]
pub fn compute_vram_ratio(used_mb: u32, total_mb: u32) -> f32 {
    if total_mb == 0 {
        return 0.0;
    }
    let ratio = used_mb as f32 / total_mb as f32;
    if !ratio.is_finite() {
        return 0.0;
    }
    ratio.clamp(0.0, 1.0)
}

/// Computes the VRAM utilization percentage in `[0.0, 100.0]`.
///
/// Guaranteed zero-division safe: returns `0.0` if `total_mb == 0`.
#[inline]
pub fn compute_vram_pct(used_mb: u32, total_mb: u32) -> f32 {
    compute_vram_ratio(used_mb, total_mb) * 100.0
}

/// Computes GPU utilization ratio in `[0.0, 1.0]`.
#[inline]
pub fn compute_utilization_ratio(util_pct: u32) -> f32 {
    ((util_pct as f32) / 100.0).clamp(0.0, 1.0)
}

/// Computes GPU utilization percentage in `[0.0, 100.0]`.
#[inline]
pub fn compute_utilization_pct(util_pct: u32) -> f32 {
    compute_utilization_ratio(util_pct) * 100.0
}

/// Telemetry snapshot freshness and presence state.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum TelemetryDataState {
    /// No telemetry data has been received (timestamp <= 0.0 or invalid).
    NoData,
    /// Telemetry data is stale (time elapsed since last update exceeds threshold).
    Stale,
    /// Telemetry data is fresh and actively updating.
    Live,
}

impl TelemetryDataState {
    #[inline]
    pub fn is_no_data(&self) -> bool {
        matches!(self, Self::NoData)
    }

    #[inline]
    pub fn is_stale(&self) -> bool {
        matches!(self, Self::Stale)
    }

    #[inline]
    pub fn is_live(&self) -> bool {
        matches!(self, Self::Live)
    }

    /// Localized text of the freshness badge (render with `I18n::t`).
    #[inline]
    pub fn i18n_key(&self) -> I18nKey {
        match self {
            Self::NoData => I18nKey::GpuDataNone,
            Self::Stale => I18nKey::GpuDataStale,
            Self::Live => I18nKey::GpuDataLive,
        }
    }

    /// WCAG-compliant icon for data freshness state.
    #[inline]
    pub fn badge_symbol(&self) -> &'static str {
        match self {
            Self::NoData => "⏸️",
            Self::Stale => "⏳",
            Self::Live => "🟢",
        }
    }
}

/// Pure classifier for telemetry snapshot freshness.
///
/// Handles all edge cases:
/// - `snapshot_timestamp <= 0.0` or non-finite -> `NoData`
/// - `current_timestamp` non-finite -> `NoData` if snapshot invalid, else `Stale`
/// - Clock drift / negative elapsed time (`current < snapshot`) -> `Live` if snapshot is valid
/// - Elapsed > `effective_threshold` -> `Stale`
/// - Otherwise -> `Live`
pub fn classify_telemetry_freshness(
    snapshot_timestamp: f64,
    current_timestamp: f64,
    stale_threshold_secs: f64,
) -> TelemetryDataState {
    if !snapshot_timestamp.is_finite() || snapshot_timestamp <= 0.0 {
        return TelemetryDataState::NoData;
    }

    if !current_timestamp.is_finite() {
        return TelemetryDataState::Stale;
    }

    let threshold = if stale_threshold_secs.is_finite() && stale_threshold_secs > 0.0 {
        stale_threshold_secs
    } else {
        DEFAULT_STALE_THRESHOLD_SECS
    };

    let elapsed = current_timestamp - snapshot_timestamp;
    if elapsed < 0.0 {
        // Forward clock or minor system drift: snapshot is recent
        TelemetryDataState::Live
    } else if elapsed > threshold {
        TelemetryDataState::Stale
    } else {
        TelemetryDataState::Live
    }
}

/// Returns true if telemetry data is stale.
#[inline]
pub fn is_telemetry_stale(
    snapshot_timestamp: f64,
    current_timestamp: f64,
    stale_threshold_secs: f64,
) -> bool {
    classify_telemetry_freshness(snapshot_timestamp, current_timestamp, stale_threshold_secs)
        .is_stale()
}

/// Returns true if telemetry data is available (non-zero finite timestamp).
#[inline]
pub fn is_telemetry_available(snapshot_timestamp: f64) -> bool {
    snapshot_timestamp.is_finite() && snapshot_timestamp > 0.0
}

/// Evaluates if an active critical alert condition exists (power >= cap or temp >= 85°C).
#[inline]
pub fn has_critical_alert(power_draw_w: f32, psu_cap_w: f32, temp_c: u32) -> bool {
    classify_power(power_draw_w, psu_cap_w).is_alarm() || classify_temperature(temp_c).is_critical()
}

/// Evaluates if an active warning condition exists (power >= 245W or temp >= 75°C).
#[inline]
pub fn has_warning_alert(power_draw_w: f32, psu_cap_w: f32, temp_c: u32) -> bool {
    classify_power(power_draw_w, psu_cap_w).is_warning()
        || classify_temperature(temp_c).is_warning()
}

/// Bounding rectangle for 2D sparkline layout.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct SparklineBounds {
    pub x: f32,
    pub y: f32,
    pub width: f32,
    pub height: f32,
}

impl SparklineBounds {
    pub const fn new(x: f32, y: f32, width: f32, height: f32) -> Self {
        Self {
            x,
            y,
            width,
            height,
        }
    }
}

/// Single 2D point inside canvas coordinates.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct SparklinePoint {
    pub x: f32,
    pub y: f32,
}

/// Normalizes arbitrary float samples to `[0.0, 1.0]`.
///
/// Safely filters NaN / Inf values to `0.0`.
/// If all values are identical or input is empty, centers them at `0.5`.
pub fn normalize_sparkline_samples(
    samples: &[f32],
    custom_min: Option<f32>,
    custom_max: Option<f32>,
) -> Vec<f32> {
    if samples.is_empty() {
        return Vec::new();
    }

    let sanitized: Vec<f32> = samples
        .iter()
        .map(|&v| if v.is_finite() { v } else { 0.0 })
        .collect();

    let computed_min = sanitized.iter().copied().fold(f32::INFINITY, f32::min);
    let computed_max = sanitized.iter().copied().fold(f32::NEG_INFINITY, f32::max);

    let min_val = custom_min.unwrap_or(computed_min);
    let max_val = custom_max.unwrap_or(computed_max);

    if (max_val - min_val).abs() < 1e-6 {
        // Flatline: return center 0.5 for each sample
        return vec![0.5; sanitized.len()];
    }

    let range = max_val - min_val;
    sanitized
        .into_iter()
        .map(|v| ((v - min_val) / range).clamp(0.0, 1.0))
        .collect()
}

/// Computes canvas 2D sparkline points for drawing via GPUI `canvas` / `PathBuilder`.
///
/// Note on coordinates: in 2D UI canvases, `y = bounds.y` is the top (maximum value)
/// and `y = bounds.y + bounds.height` is the bottom (minimum value).
pub fn compute_sparkline_points(
    samples: &[f32],
    bounds: SparklineBounds,
    custom_min: Option<f32>,
    custom_max: Option<f32>,
) -> Vec<SparklinePoint> {
    if samples.is_empty() || bounds.width <= 0.0 || bounds.height <= 0.0 {
        return Vec::new();
    }

    let normalized = normalize_sparkline_samples(samples, custom_min, custom_max);
    let count = normalized.len();

    if count == 1 {
        let center_x = bounds.x + bounds.width * 0.5;
        let y = bounds.y + bounds.height * (1.0 - normalized[0]);
        return vec![SparklinePoint { x: center_x, y }];
    }

    let step_x = bounds.width / ((count - 1) as f32);

    normalized
        .iter()
        .enumerate()
        .map(|(i, &norm_val)| {
            let x = bounds.x + (i as f32) * step_x;
            let y = bounds.y + bounds.height * (1.0 - norm_val);
            SparklinePoint { x, y }
        })
        .collect()
}

/// Telemetry origin badge.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum TelemetrySource {
    /// Local machine (Rigel / RTX 3080 Ti).
    LocalRigel,
    /// Remote Oracle Cloud Infrastructure server (OCI ARM64).
    RemoteOci,
}

impl TelemetrySource {
    /// Localized text of the origin badge (render with `I18n::t`).
    #[inline]
    pub fn i18n_key(&self) -> I18nKey {
        match self {
            Self::LocalRigel => I18nKey::GpuSourceLocal,
            Self::RemoteOci => I18nKey::GpuSourceRemote,
        }
    }

    #[inline]
    pub fn badge_symbol(&self) -> &'static str {
        match self {
            Self::LocalRigel => "🖥️",
            Self::RemoteOci => "☁️",
        }
    }
}

/// Helper to format wattage for `tabular-nums` aligned monospace HUD metrics.
#[inline]
pub fn format_power_tabular(power_w: f32, psu_cap_w: f32) -> String {
    format!("{:5.1} W / {:5.1} W", power_w.max(0.0), psu_cap_w.max(0.0))
}

/// Helper to format temperature for `tabular-nums` aligned monospace HUD metrics.
#[inline]
pub fn format_temp_tabular(temp_c: u32) -> String {
    format!("{:3} °C", temp_c)
}

/// Helper to format VRAM for `tabular-nums` aligned monospace HUD metrics.
#[inline]
pub fn format_vram_tabular(used_mb: u32, total_mb: u32) -> String {
    let pct = compute_vram_pct(used_mb, total_mb);
    format!("{:5} / {:5} MB ({:5.1}%)", used_mb, total_mb, pct)
}

/// Helper to format GPU utilization percentage for `tabular-nums` aligned monospace HUD metrics.
#[inline]
pub fn format_utilization_tabular(util_pct: u32) -> String {
    format!("{:3}%", util_pct.min(100))
}

/// Semantic tone for the GPU cap status chip in the v2 header.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum CapChipTone {
    Ok,
    Warn,
    Bad,
}

/// Strips vendor prefixes and mock markers from GPU model strings.
pub fn short_gpu_name(raw: &str) -> String {
    let mut name = raw.trim();
    if let Some(stripped) = name.strip_suffix("(Simulated)") {
        name = stripped.trim();
    }
    for prefix in ["NVIDIA GeForce ", "NVIDIA ", "GeForce ", "AMD Radeon "] {
        if let Some(stripped) = name.strip_prefix(prefix) {
            name = stripped.trim();
            break;
        }
    }
    if name.is_empty() {
        "GPU".to_string()
    } else {
        name.to_string()
    }
}

/// Formats a floating-point value with locale-aware decimal separator (`,` for ES, `.` for EN).
pub fn format_decimal_locale(val: f32, decimals: usize, locale: Locale) -> String {
    let safe = if val.is_finite() { val } else { 0.0 };
    let formatted = format!("{safe:.decimals$}");
    match locale {
        Locale::Es => formatted.replace('.', ","),
        Locale::En => formatted,
    }
}

/// Returns `(fill_fraction, cap_tick_fraction)` both in `[0.0, 1.0]`, safe for zero/NaN/over-cap.
pub fn power_fraction_and_cap_tick(power_w: f32, psu_cap_w: f32) -> (f32, f32) {
    let cap = if psu_cap_w.is_finite() && psu_cap_w > 0.0 {
        psu_cap_w
    } else {
        DEFAULT_PSU_SAFE_CAP_W
    };
    if !power_w.is_finite() || power_w <= 0.0 {
        return (0.0, 1.0);
    }
    if power_w <= cap {
        ((power_w / cap).clamp(0.0, 1.0), 1.0)
    } else {
        (1.0, (cap / power_w).clamp(0.0, 1.0))
    }
}

/// Derives the localized sparkline history window label from real sample timestamps.
pub fn history_window_label_from_timestamps(timestamps: &[f64], i18n: &I18n) -> String {
    let valid: Vec<f64> = timestamps
        .iter()
        .copied()
        .filter(|t| t.is_finite() && *t > 0.0)
        .collect();
    let minutes = if valid.len() >= 2 {
        let span_secs = (valid[valid.len() - 1] - valid[0]).max(0.0);
        ((span_secs / 60.0).round() as u64).max(1)
    } else {
        1
    };
    let label = i18n.history_window(minutes);
    if minutes == 1 && i18n.locale() == Locale::Es {
        label.replacen("últimos 1", "último 1", 1)
    } else {
        label
    }
}

/// Maps `PowerAlertLevel` to the v2 cap chip text and semantic tone.
pub fn cap_chip_tone_and_label(level: PowerAlertLevel, i18n: &I18n) -> (&'static str, CapChipTone) {
    match level {
        PowerAlertLevel::Nominal => (i18n.t(I18nKey::GpuPsuCapNominal), CapChipTone::Ok),
        PowerAlertLevel::WarningAmber => (i18n.t(I18nKey::GpuPsuCapWarning), CapChipTone::Warn),
        PowerAlertLevel::AlarmCrimson => (i18n.t(I18nKey::GpuPsuCapAlert), CapChipTone::Bad),
    }
}

/// Computes localized telemetry age label (`hace N s` / `N s ago`) from real timestamps.
pub fn telemetry_age_label(sample_ts: f64, now_ts: f64, i18n: &I18n) -> Option<String> {
    if !sample_ts.is_finite() || sample_ts <= 0.0 || !now_ts.is_finite() {
        return None;
    }
    let elapsed = (now_ts - sample_ts).max(0.0).floor() as u64;
    Some(i18n.ago_seconds(elapsed))
}

/// Splits the telemetry KPI row width in the exact `1.25 : 1 : 1 : 1` ratio of `canon-violet-v2`.
pub fn telemetry_cell_widths(total_width: f32) -> [f32; 4] {
    let w = if total_width.is_finite() && total_width > 0.0 {
        total_width
    } else {
        0.0
    };
    let unit = w / 4.25;
    let first = unit * 1.25;
    [first, unit, unit, (w - first - unit * 2.0).max(0.0)]
}

#[cfg(test)]
mod tests {
    use super::*;
    use orion_config::i18n::I18n;

    #[test]
    fn test_classify_power_nominal() {
        let level = classify_power(116.6, 270.0);
        assert_eq!(level, PowerAlertLevel::Nominal);
        assert!(level.is_nominal());
        assert_eq!(level.badge_symbol(), "✓");
        assert_eq!(level.i18n_key(), I18nKey::GpuPsuCapNominal);
    }

    #[test]
    fn test_classify_power_amber_warning() {
        // Threshold: 245W
        let level = classify_power(245.0, 270.0);
        assert_eq!(level, PowerAlertLevel::WarningAmber);
        assert!(level.is_warning());
        assert_eq!(level.badge_symbol(), "▲");
        assert_eq!(level.i18n_key(), I18nKey::GpuPsuCapWarning);

        let level_269 = classify_power(269.9, 270.0);
        assert_eq!(level_269, PowerAlertLevel::WarningAmber);
    }

    #[test]
    fn test_classify_power_crimson_alarm_at_or_above_270w() {
        // Critical hardware rule: >= 270W is crimson alarm!
        let level_270 = classify_power(270.0, 270.0);
        assert_eq!(level_270, PowerAlertLevel::AlarmCrimson);
        assert!(level_270.is_alarm());
        assert_eq!(level_270.badge_symbol(), "🚨");
        assert_eq!(level_270.i18n_key(), I18nKey::GpuPsuCapAlert);

        let level_300 = classify_power(300.0, 270.0);
        assert_eq!(level_300, PowerAlertLevel::AlarmCrimson);
    }

    #[test]
    fn test_classify_power_handles_invalid_and_negative() {
        assert_eq!(classify_power(0.0, 270.0), PowerAlertLevel::Nominal);
        assert_eq!(classify_power(-10.0, 270.0), PowerAlertLevel::Nominal);
        assert_eq!(classify_power(f32::NAN, 270.0), PowerAlertLevel::Nominal);
        assert_eq!(
            classify_power(f32::INFINITY, 270.0),
            PowerAlertLevel::Nominal
        );
        assert_eq!(classify_power(250.0, 0.0), PowerAlertLevel::WarningAmber); // defaults to 270.0
        assert_eq!(
            classify_power(250.0, f32::NAN),
            PowerAlertLevel::WarningAmber
        );
    }

    #[test]
    fn test_power_ratio_and_pct_edge_cases() {
        // 0 Watts
        assert_eq!(compute_power_ratio(0.0, 270.0), 0.0);
        assert_eq!(compute_power_pct(0.0, 270.0), 0.0);

        // Negative values
        assert_eq!(compute_power_ratio(-50.0, 270.0), 0.0);
        assert_eq!(compute_power_pct(-50.0, 270.0), 0.0);

        // NaN and Inf
        assert_eq!(compute_power_ratio(f32::NAN, 270.0), 0.0);
        assert_eq!(compute_power_pct(f32::NAN, 270.0), 0.0);
        assert_eq!(compute_power_ratio(f32::INFINITY, 270.0), 0.0);

        // Exactly 270W
        assert_eq!(compute_power_ratio(270.0, 270.0), 1.0);
        assert_eq!(compute_power_pct(270.0, 270.0), 100.0);

        // Over 270W clamped to 1.0 / 100%
        assert_eq!(compute_power_ratio(320.0, 270.0), 1.0);
        assert_eq!(compute_power_pct(320.0, 270.0), 100.0);

        // PSU cap zero or NaN fallback
        assert_eq!(compute_power_ratio(135.0, 0.0), 0.5);
        assert_eq!(compute_power_ratio(135.0, f32::NAN), 0.5);
    }

    #[test]
    fn test_classify_temperature_brackets() {
        assert_eq!(classify_temperature(0), TempAlertLevel::Nominal);
        assert_eq!(classify_temperature(68), TempAlertLevel::Nominal);
        assert_eq!(classify_temperature(74), TempAlertLevel::Nominal);
        assert_eq!(classify_temperature(75), TempAlertLevel::Warning);
        assert_eq!(classify_temperature(84), TempAlertLevel::Warning);
        assert_eq!(classify_temperature(85), TempAlertLevel::Critical);
        assert_eq!(classify_temperature(92), TempAlertLevel::Critical);

        assert_eq!(TempAlertLevel::Nominal.badge_symbol(), "✓");
        assert_eq!(TempAlertLevel::Warning.badge_symbol(), "▲");
        assert_eq!(TempAlertLevel::Critical.badge_symbol(), "🔥");
    }

    #[test]
    fn test_temp_ratio_and_pct_edge_cases() {
        assert_eq!(compute_temp_ratio(0, 100), 0.0);
        assert_eq!(compute_temp_pct(0, 100), 0.0);

        assert_eq!(compute_temp_ratio(75, 100), 0.75);
        assert_eq!(compute_temp_pct(75, 100), 75.0);

        assert_eq!(compute_temp_ratio(100, 100), 1.0);
        assert_eq!(compute_temp_pct(100, 100), 100.0);

        // Clamping above max
        assert_eq!(compute_temp_ratio(120, 100), 1.0);

        // Zero division guard (max_temp_c == 0)
        assert_eq!(compute_temp_ratio(75, 0), 0.0);
        assert_eq!(compute_temp_pct(75, 0), 0.0);
    }

    #[test]
    fn test_vram_metrics_zero_division_guard() {
        // Critical: total_mb == 0 must not panic or return NaN
        let ratio = compute_vram_ratio(0, 0);
        assert_eq!(ratio, 0.0);
        assert!(!ratio.is_nan());

        let pct = compute_vram_pct(500, 0);
        assert_eq!(pct, 0.0);
        assert!(!pct.is_nan());
    }

    #[test]
    fn test_vram_metrics_nominal_and_clamped() {
        // Normal RTX 3080 Ti: 1234 MB used out of 12288 MB
        let ratio = compute_vram_ratio(1234, 12288);
        assert!((ratio - (1234.0 / 12288.0)).abs() < 1e-5);

        let pct = compute_vram_pct(1234, 12288);
        assert!((pct - (1234.0 / 12288.0 * 100.0)).abs() < 1e-4);

        // Clamping check: used > total
        let clamped = compute_vram_ratio(15000, 12288);
        assert_eq!(clamped, 1.0);
        let clamped_pct = compute_vram_pct(15000, 12288);
        assert_eq!(clamped_pct, 100.0);
    }

    #[test]
    fn test_utilization_ratio_and_pct_edge_cases() {
        assert_eq!(compute_utilization_ratio(0), 0.0);
        assert_eq!(compute_utilization_pct(0), 0.0);

        assert_eq!(compute_utilization_ratio(50), 0.5);
        assert_eq!(compute_utilization_pct(50), 50.0);

        assert_eq!(compute_utilization_ratio(100), 1.0);
        assert_eq!(compute_utilization_pct(100), 100.0);

        // Clamped if > 100
        assert_eq!(compute_utilization_ratio(150), 1.0);
        assert_eq!(compute_utilization_pct(150), 100.0);
    }

    #[test]
    fn test_telemetry_freshness_classification() {
        // 1. NoData cases (0.0, negative, NaN)
        assert_eq!(
            classify_telemetry_freshness(0.0, 100.0, 5.0),
            TelemetryDataState::NoData
        );
        assert_eq!(
            classify_telemetry_freshness(-1.0, 100.0, 5.0),
            TelemetryDataState::NoData
        );
        assert_eq!(
            classify_telemetry_freshness(f64::NAN, 100.0, 5.0),
            TelemetryDataState::NoData
        );
        assert_eq!(
            classify_telemetry_freshness(f64::INFINITY, 100.0, 5.0),
            TelemetryDataState::NoData
        );

        // 2. Live cases
        assert_eq!(
            classify_telemetry_freshness(100.0, 102.5, 5.0),
            TelemetryDataState::Live
        );
        assert_eq!(
            classify_telemetry_freshness(270.0, 270.0, 5.0), // 270 exact timestamp
            TelemetryDataState::Live
        );
        // Minor clock drift
        assert_eq!(
            classify_telemetry_freshness(105.0, 100.0, 5.0),
            TelemetryDataState::Live
        );

        // 3. Stale cases
        assert_eq!(
            classify_telemetry_freshness(100.0, 105.1, 5.0),
            TelemetryDataState::Stale
        );
        assert_eq!(
            classify_telemetry_freshness(100.0, 200.0, 5.0),
            TelemetryDataState::Stale
        );

        // Current timestamp NaN -> Stale (since snapshot is valid)
        assert_eq!(
            classify_telemetry_freshness(100.0, f64::NAN, 5.0),
            TelemetryDataState::Stale
        );

        // Stale threshold 0 / negative / NaN uses default 5.0s
        assert_eq!(
            classify_telemetry_freshness(100.0, 104.0, 0.0),
            TelemetryDataState::Live
        );
        assert_eq!(
            classify_telemetry_freshness(100.0, 106.0, 0.0),
            TelemetryDataState::Stale
        );

        // Helpers
        assert!(is_telemetry_stale(100.0, 106.0, 5.0));
        assert!(!is_telemetry_stale(100.0, 102.0, 5.0));
        assert!(is_telemetry_available(100.0));
        assert!(!is_telemetry_available(0.0));
        assert!(!is_telemetry_available(-5.0));

        // Badges
        assert_eq!(TelemetryDataState::NoData.badge_symbol(), "⏸️");
        assert_eq!(TelemetryDataState::Stale.badge_symbol(), "⏳");
        assert_eq!(TelemetryDataState::Live.badge_symbol(), "🟢");
    }

    #[test]
    fn test_critical_and_warning_alerts() {
        // Neither
        assert!(!has_critical_alert(200.0, 270.0, 60));
        assert!(!has_warning_alert(200.0, 270.0, 60));

        // Power warning only (>= 245W)
        assert!(!has_critical_alert(250.0, 270.0, 60));
        assert!(has_warning_alert(250.0, 270.0, 60));

        // Power critical (>= 270W exact)
        assert!(has_critical_alert(270.0, 270.0, 60));
        assert!(!has_warning_alert(270.0, 270.0, 60));

        // Thermal warning only (75°C)
        assert!(!has_critical_alert(200.0, 270.0, 75));
        assert!(has_warning_alert(200.0, 270.0, 75));

        // Thermal critical only (85°C)
        assert!(has_critical_alert(200.0, 270.0, 85));

        // Both critical
        assert!(has_critical_alert(275.0, 270.0, 90));
    }

    // Q4-12: labels come from I18n (symmetric ES/EN), not from hand-written matches.
    #[test]
    fn test_localized_labels() {
        let (es, en) = (I18n::es(), I18n::en());
        assert_eq!(
            es.t(TelemetryDataState::Stale.i18n_key()),
            "Datos Obsoletos"
        );
        assert_eq!(en.t(TelemetryDataState::Stale.i18n_key()), "Stale Data");
        assert_eq!(es.t(TelemetryDataState::Live.i18n_key()), "En Vivo");
        assert_eq!(en.t(TelemetryDataState::Live.i18n_key()), "Live");
        assert_eq!(en.t(TelemetryDataState::NoData.i18n_key()), "No Data");
        assert!(
            es.t(TempAlertLevel::Critical.i18n_key())
                .contains("Sobrecalentamiento")
        );
        assert!(
            en.t(TempAlertLevel::Critical.i18n_key())
                .contains("Overheat")
        );
        assert_eq!(
            es.t(TempAlertLevel::Nominal.i18n_key()),
            "Temperatura nominal"
        );
    }

    #[test]
    fn test_normalize_sparkline_samples_empty_and_flatline() {
        assert_eq!(
            normalize_sparkline_samples(&[], None, None),
            Vec::<f32>::new()
        );

        // Flatline test: all equal samples must not divide by zero!
        let flat = vec![100.0, 100.0, 100.0];
        let normalized = normalize_sparkline_samples(&flat, None, None);
        assert_eq!(normalized, vec![0.5, 0.5, 0.5]);
    }

    #[test]
    fn test_normalize_sparkline_samples_dynamic_range() {
        let samples = vec![10.0, 20.0, 30.0];
        let normalized = normalize_sparkline_samples(&samples, None, None);
        assert_eq!(normalized.len(), 3);
        assert!((normalized[0] - 0.0).abs() < 1e-5);
        assert!((normalized[1] - 0.5).abs() < 1e-5);
        assert!((normalized[2] - 1.0).abs() < 1e-5);
    }

    #[test]
    fn test_compute_sparkline_points_coordinates() {
        let bounds = SparklineBounds::new(10.0, 20.0, 100.0, 50.0);
        let samples = vec![0.0, 50.0, 100.0];

        let points = compute_sparkline_points(&samples, bounds, None, None);
        assert_eq!(points.len(), 3);

        // Point 0 (min value 0.0): normalized 0.0 -> Y at bottom (bounds.y + height = 20 + 50 = 70)
        assert!((points[0].x - 10.0).abs() < 1e-5);
        assert!((points[0].y - 70.0).abs() < 1e-5);

        // Point 1 (mid value 50.0): normalized 0.5 -> Y at center (20 + 25 = 45)
        assert!((points[1].x - 60.0).abs() < 1e-5);
        assert!((points[1].y - 45.0).abs() < 1e-5);

        // Point 2 (max value 100.0): normalized 1.0 -> Y at top (bounds.y = 20)
        assert!((points[2].x - 110.0).abs() < 1e-5);
        assert!((points[2].y - 20.0).abs() < 1e-5);
    }

    #[test]
    fn test_sparkline_empty_or_zero_bounds() {
        let zero_bounds = SparklineBounds::new(0.0, 0.0, 0.0, 50.0);
        assert!(compute_sparkline_points(&[1.0, 2.0], zero_bounds, None, None).is_empty());
        assert!(
            compute_sparkline_points(&[], SparklineBounds::new(0.0, 0.0, 100.0, 50.0), None, None)
                .is_empty()
        );
    }

    #[test]
    fn test_source_badge_wcag() {
        let rigel = TelemetrySource::LocalRigel;
        assert_eq!(rigel.badge_symbol(), "🖥️");
        assert_eq!(rigel.i18n_key(), I18nKey::GpuSourceLocal);

        let oci = TelemetrySource::RemoteOci;
        assert_eq!(oci.badge_symbol(), "☁️");
        assert_eq!(oci.i18n_key(), I18nKey::GpuSourceRemote);
    }

    #[test]
    fn test_tabular_formatting_alignment() {
        let pwr = format_power_tabular(116.62, 270.0);
        assert!(pwr.contains("116.6 W / 270.0 W"));

        let tmp = format_temp_tabular(68);
        assert_eq!(tmp, " 68 °C");

        let vrm = format_vram_tabular(1234, 12288);
        assert!(vrm.contains("1234 / 12288 MB"));
        assert!(vrm.contains("10.0%"));

        let utl = format_utilization_tabular(8);
        assert_eq!(utl, "  8%");
    }

    #[test]
    fn short_gpu_name_strips_vendor_and_simulated() {
        assert_eq!(
            short_gpu_name("NVIDIA GeForce RTX 3080 Ti (Simulated)"),
            "RTX 3080 Ti"
        );
        assert_eq!(short_gpu_name("NVIDIA GeForce RTX 3080 Ti"), "RTX 3080 Ti");
        assert_eq!(short_gpu_name("NVIDIA RTX 4090"), "RTX 4090");
        assert_eq!(short_gpu_name("   "), "GPU");
    }

    #[test]
    fn format_decimal_locale_respects_es_and_en() {
        assert_eq!(format_decimal_locale(4.8, 1, Locale::Es), "4,8");
        assert_eq!(format_decimal_locale(4.8, 1, Locale::En), "4.8");
        assert_eq!(format_decimal_locale(f32::NAN, 1, Locale::Es), "0,0");
    }

    #[test]
    fn power_fraction_and_cap_tick_handles_edge_cases() {
        let (fill, tick) = power_fraction_and_cap_tick(171.0, 270.0);
        assert!((fill - (171.0 / 270.0)).abs() < 1e-3);
        assert!((tick - 1.0).abs() < 1e-3);

        let (fill_over, tick_over) = power_fraction_and_cap_tick(300.0, 270.0);
        assert_eq!(fill_over, 1.0);
        assert!((tick_over - (270.0 / 300.0)).abs() < 1e-3);

        let (fill_nan, tick_nan) = power_fraction_and_cap_tick(f32::NAN, 0.0);
        assert_eq!(fill_nan, 0.0);
        assert!(tick_nan.is_finite());
    }

    #[test]
    fn history_window_label_from_timestamps_computes_real_span() {
        let es = I18n::es();
        let en = I18n::en();

        assert_eq!(
            history_window_label_from_timestamps(&[1000.0, 1300.0], &es),
            "Potencia · últimos 5 min"
        );
        assert_eq!(
            history_window_label_from_timestamps(&[1000.0, 1300.0], &en),
            "Power · last 5 min"
        );
        assert_eq!(
            history_window_label_from_timestamps(&[1000.0, 1304.0], &es),
            "Potencia · últimos 5 min"
        );
        assert_eq!(
            history_window_label_from_timestamps(&[1000.0, 1090.0], &es),
            "Potencia · últimos 2 min"
        );
        assert_eq!(
            history_window_label_from_timestamps(&[1000.0, 1089.0], &es),
            "Potencia · último 1 min"
        );
        assert_eq!(
            history_window_label_from_timestamps(&[1000.0, 1089.0], &en),
            "Power · last 1 min"
        );
        assert_eq!(
            history_window_label_from_timestamps(&[], &es),
            "Potencia · último 1 min"
        );
        assert_eq!(
            history_window_label_from_timestamps(&[], &en),
            "Power · last 1 min"
        );
    }

    #[test]
    fn history_capacity_covers_5_min_at_2s() {
        const {
            assert!(orion_state::TELEMETRY_HISTORY_CAPACITY >= 150);
        }
    }

    #[test]
    fn cap_chip_tone_and_label_matches_v2() {
        let es = I18n::es();
        assert_eq!(
            cap_chip_tone_and_label(PowerAlertLevel::Nominal, &es),
            ("Dentro del tope", CapChipTone::Ok)
        );
        assert_eq!(
            cap_chip_tone_and_label(PowerAlertLevel::WarningAmber, &es),
            ("Cerca del tope", CapChipTone::Warn)
        );
        assert_eq!(
            cap_chip_tone_and_label(PowerAlertLevel::AlarmCrimson, &es),
            ("Sobre el tope", CapChipTone::Bad)
        );
    }

    #[test]
    fn telemetry_cell_widths_ratio_125_1_1_1() {
        let w = telemetry_cell_widths(1000.0);
        assert!((w.iter().sum::<f32>() - 1000.0).abs() < 1e-2);
        assert!((w[0] - 294.12).abs() < 0.2);
        assert!((w[1] - 235.29).abs() < 0.2);
        assert!((w[0] / w[1] - 1.25).abs() < 1e-3);
    }
}
