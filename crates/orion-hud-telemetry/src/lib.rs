//! GPUI Hardware Telemetry HUD Panel for Nero's RTX 3080 Ti.
//!
//! Provides real-time GPU thermal, power draw (with strict 270W PSU cap protection),
//! utilization, and VRAM monitoring alongside GPU-rendered sparkline charts and staleness detection.

pub mod cells;
pub mod math;
pub mod panel;
pub mod spark;

pub use cells::{power_bar_color, power_figure_color, render_kpi_row};
pub use math::{
    CapChipTone, DEFAULT_PSU_SAFE_CAP_W, DEFAULT_STALE_THRESHOLD_SECS,
    POWER_AMBER_ALERT_THRESHOLD_W, PowerAlertLevel, RTX_3080_TI_VRAM_TOTAL_MB, SparklineBounds,
    SparklinePoint, TEMP_NOMINAL_MAX_C, TEMP_WARNING_MAX_C, TelemetryDataState, TelemetrySource,
    TempAlertLevel, cap_chip_tone_and_label, classify_power, classify_telemetry_freshness,
    classify_temperature, compute_power_pct, compute_power_ratio, compute_sparkline_points,
    compute_temp_pct, compute_temp_ratio, compute_utilization_pct, compute_utilization_ratio,
    compute_vram_pct, compute_vram_ratio, format_decimal_locale, format_power_tabular,
    format_temp_tabular, format_utilization_tabular, format_vram_tabular, has_critical_alert,
    has_warning_alert, history_window_label_from_timestamps, is_telemetry_available,
    is_telemetry_stale, normalize_sparkline_samples, power_fraction_and_cap_tick, short_gpu_name,
    telemetry_age_label, telemetry_cell_widths,
};
pub use panel::TelemetryPanel;
pub use spark::{compute_power_spark_points, render_power_sparkline};
