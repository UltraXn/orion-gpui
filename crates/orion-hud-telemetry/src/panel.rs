//! Hardware Telemetry HUD Panel (`TelemetryPanel`) for OrionXn (canon-violet-v2).
//!
//! Layout (`196 px` height, `#0A0A0A` cell):
//! - 40 px header (`.ch`): Lucide CPU icon + short GPU name (`RTX 3080 Ti`), right cap status chip
//!   (`Dentro del tope` / `Cerca del tope` / `Sobre el tope`) + mono age (`hace 2 s`).
//! - 96 px 4-cell KPI row (`1.25 : 1 : 1 : 1` via `cells::render_kpi_row`): Potencia, Temperatura, Uso, VRAM.
//! - Flex-1 power-only sparkline (`spark::render_power_sparkline`) with vertical violet gradient
//!   and dashed PSU cap line.

use std::time::{SystemTime, UNIX_EPOCH};

use gpui::{Context, FontWeight, IntoElement, Render, Window, div, prelude::*, px, svg};
use orion_config::i18n::{I18n, I18nKey};
use orion_protocol::telemetry::{GpuTelemetry, TelemetrySource};
use orion_state::snapshot::HudSnapshot;
use orion_state::telemetry::{GpuTelemetryHistory, TelemetrySample};
use orion_theme::{HudIcon, OrionTheme};

use crate::cells::render_kpi_row;
use crate::math::{
    CapChipTone, DEFAULT_PSU_SAFE_CAP_W, DEFAULT_STALE_THRESHOLD_SECS, PowerAlertLevel,
    TelemetryDataState, TempAlertLevel, cap_chip_tone_and_label, classify_power,
    classify_telemetry_freshness, classify_temperature, has_critical_alert, short_gpu_name,
    telemetry_age_label,
};
use crate::spark::render_power_sparkline;

/// Lower bound of the wattage sparkline Y axis (the axis is `0..max(cap, this)`).
pub const SPARKLINE_MIN_Y_MAX_W: f32 = 300.0;

/// Valid PSU cap or the 270 W default (fail-closed, same rule as `classify_power`).
fn effective_cap(cap_w: f32) -> f32 {
    if cap_w.is_finite() && cap_w > 0.0 {
        cap_w
    } else {
        DEFAULT_PSU_SAFE_CAP_W
    }
}

pub(crate) fn telemetry_root_container(theme: &OrionTheme) -> gpui::Div {
    div()
        .flex()
        .flex_col()
        .size_full()
        .overflow_hidden()
        .bg(theme.cell())
}

/// Y coordinate of the PSU cap line inside a sparkline of `height` starting at `origin_y`,
/// on the same `0..max(cap, 300 W)` scale used for the wattage series (Q4-20).
pub fn sparkline_cap_line_y(origin_y: f32, height: f32, psu_safe_cap_w: f32) -> f32 {
    let cap = effective_cap(psu_safe_cap_w);
    let y_max = cap.max(SPARKLINE_MIN_Y_MAX_W);
    origin_y + height * (1.0 - cap / y_max)
}

/// Power readout when there is no data, with the real cap (Q4-20).
pub fn power_placeholder_text(psu_safe_cap_w: f32) -> String {
    format!("--.- W / {:5.1} W", effective_cap(psu_safe_cap_w))
}

fn now_secs() -> f64 {
    SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .map(|d| d.as_secs_f64())
        .unwrap_or(0.0)
}

/// Hardware Telemetry HUD Panel component for GPUI.
pub struct TelemetryPanel {
    pub telemetry: GpuTelemetry,
    pub history: Vec<TelemetrySample>,
    pub theme: OrionTheme,
    pub i18n: I18n,
    pub current_timestamp: Option<f64>,
    pub stale_threshold_secs: f64,
}

impl TelemetryPanel {
    /// Creates a new `TelemetryPanel` with default values and provided theme and i18n.
    pub fn new(theme: OrionTheme, i18n: I18n) -> Self {
        Self {
            telemetry: GpuTelemetry::default(),
            history: Vec::new(),
            theme,
            i18n,
            current_timestamp: None,
            stale_threshold_secs: DEFAULT_STALE_THRESHOLD_SECS,
        }
    }

    /// Creates a new `TelemetryPanel` with initialized telemetry data.
    pub fn with_data(
        telemetry: GpuTelemetry,
        history: Vec<TelemetrySample>,
        theme: OrionTheme,
        i18n: I18n,
    ) -> Self {
        Self {
            telemetry,
            history,
            theme,
            i18n,
            current_timestamp: None,
            stale_threshold_secs: DEFAULT_STALE_THRESHOLD_SECS,
        }
    }

    /// Sets an explicit reference timestamp for deterministic stale calculations and testing.
    pub fn with_current_timestamp(mut self, ts: f64) -> Self {
        self.current_timestamp = Some(ts);
        self
    }

    /// Updates the reference timestamp.
    pub fn set_current_timestamp(&mut self, ts: Option<f64>) {
        self.current_timestamp = ts;
    }

    /// Configures the staleness threshold in seconds.
    pub fn set_stale_threshold_secs(&mut self, secs: f64) {
        self.stale_threshold_secs = secs;
    }

    /// Updates telemetry state from an incoming probe or snapshot.
    pub fn update_telemetry(&mut self, telemetry: GpuTelemetry) {
        self.telemetry = telemetry;
    }

    /// Syncs historical telemetry samples from `GpuTelemetryHistory`.
    pub fn sync_history(&mut self, history_tracker: &GpuTelemetryHistory) {
        self.telemetry = history_tracker.current().clone();
        self.history = history_tracker.samples();
    }

    /// Syncs state directly from an immutable `HudSnapshot` produced by `orion-state`.
    pub fn sync_from_snapshot(&mut self, snapshot: &HudSnapshot) {
        self.telemetry = snapshot.telemetry.clone();
        self.history = snapshot.telemetry_history.clone();
        if self.telemetry.timestamp <= 0.0 && snapshot.timestamp > 0.0 {
            self.telemetry.timestamp = snapshot.timestamp;
        }
    }

    /// Replaces the historical telemetry samples ring buffer.
    pub fn set_history_samples(&mut self, samples: Vec<TelemetrySample>) {
        self.history = samples;
    }

    /// Updates the active theme.
    pub fn set_theme(&mut self, theme: OrionTheme) {
        self.theme = theme;
    }

    /// Updates the active i18n localization coordinator.
    pub fn set_i18n(&mut self, i18n: I18n) {
        self.i18n = i18n;
    }

    /// Evaluates the data freshness of the current telemetry reading.
    pub fn freshness(&self) -> TelemetryDataState {
        let current_ts = self.current_timestamp.unwrap_or_else(now_secs);
        classify_telemetry_freshness(
            self.telemetry.timestamp,
            current_ts,
            self.stale_threshold_secs,
        )
    }

    /// Resolves data freshness copy, icon, and accent color.
    pub fn freshness_badge_info(&self) -> (&'static str, &'static str, gpui::Hsla) {
        let state = self.freshness();
        match state {
            TelemetryDataState::NoData => (self.i18n.gpu_unavailable(), "⏸️", self.theme.muted()),
            TelemetryDataState::Stale => (self.i18n.t(state.i18n_key()), "⏳", self.theme.warn()),
            TelemetryDataState::Live => (self.i18n.t(state.i18n_key()), "🟢", self.theme.ok()),
        }
    }

    /// Resolves source label and badge from `i18n`.
    pub fn source_badge_info(&self) -> (&'static str, &'static str, gpui::Hsla) {
        match self.telemetry.source {
            TelemetrySource::Local => (self.i18n.gpu_source_local(), "🖥️", self.theme.accent()),
            TelemetrySource::Remote => (self.i18n.gpu_source_remote(), "☁️", self.theme.muted()),
        }
    }

    /// Resolves power status copy (with the real PSU cap) and semantic accent color.
    pub fn power_badge_info(&self) -> (String, &'static str, gpui::Hsla) {
        let level = classify_power(self.telemetry.power_draw_w, self.telemetry.psu_safe_cap_w);
        let color = match level {
            PowerAlertLevel::AlarmCrimson => self.theme.bad(),
            PowerAlertLevel::WarningAmber => self.theme.warn(),
            PowerAlertLevel::Nominal => self.theme.ok(),
        };
        (
            self.with_cap(self.i18n.t(level.i18n_key())),
            level.badge_symbol(),
            color,
        )
    }

    /// `"<label> (<cap> W)"` with the effective PSU cap of the current reading.
    fn with_cap(&self, label: &str) -> String {
        format!(
            "{label} ({:.0} W)",
            effective_cap(self.telemetry.psu_safe_cap_w)
        )
    }

    /// Resolves thermal status copy and semantic accent color.
    pub fn temp_badge_info(&self) -> (&'static str, &'static str, gpui::Hsla) {
        let level = classify_temperature(self.telemetry.temperature_c);
        let color = match level {
            TempAlertLevel::Critical => self.theme.bad(),
            TempAlertLevel::Warning => self.theme.warn(),
            TempAlertLevel::Nominal => self.theme.ok(),
        };
        (self.i18n.t(level.i18n_key()), level.badge_symbol(), color)
    }

    /// Resolves critical banner information if power cap is breached (>= 270W)
    /// or temperature exceeds critical threshold (>= 85°C).
    pub fn alert_banner_info(&self) -> Option<(String, &'static str, gpui::Hsla)> {
        let is_critical = has_critical_alert(
            self.telemetry.power_draw_w,
            self.telemetry.psu_safe_cap_w,
            self.telemetry.temperature_c,
        );

        if !is_critical {
            return None;
        }

        let power = classify_power(self.telemetry.power_draw_w, self.telemetry.psu_safe_cap_w);
        if power == PowerAlertLevel::AlarmCrimson {
            Some((
                self.with_cap(self.i18n.gpu_psu_cap_alert()),
                "🚨",
                self.theme.bad(),
            ))
        } else {
            Some((
                self.i18n.t(TempAlertLevel::Critical.i18n_key()).to_string(),
                "🔥",
                self.theme.bad(),
            ))
        }
    }
}

impl Render for TelemetryPanel {
    fn render(&mut self, _window: &mut Window, _cx: &mut Context<Self>) -> impl IntoElement {
        let theme = self.theme;
        let i18n = self.i18n;
        let font_ui = theme.typography.font_ui;
        let font_mono = theme.typography.font_mono;

        let now = self.current_timestamp.unwrap_or_else(now_secs);
        let freshness = self.freshness();
        let is_no_data = freshness.is_no_data();

        let gpu_label = short_gpu_name(&self.telemetry.gpu_name);
        let power_level =
            classify_power(self.telemetry.power_draw_w, self.telemetry.psu_safe_cap_w);
        let (chip_text, chip_tone) = cap_chip_tone_and_label(power_level, &i18n);
        let chip_color = match chip_tone {
            CapChipTone::Ok => theme.ok(),
            CapChipTone::Warn => theme.warn(),
            CapChipTone::Bad => theme.bad(),
        };

        let age_text = telemetry_age_label(self.telemetry.timestamp, now, &i18n)
            .unwrap_or_else(|| i18n.gpu_unavailable().to_string());

        telemetry_root_container(&theme)
            // Header (.ch): 40 px height, Lucide CPU icon + short GPU name, cap chip + mono age
            .child(
                div()
                    .w_full()
                    .h(px(40.0))
                    .flex_shrink_0()
                    .px(px(16.0))
                    .border_b_1()
                    .border_color(theme.line_soft())
                    .flex()
                    .flex_row()
                    .items_center()
                    .gap(px(8.0))
                    .child(
                        svg()
                            .path(HudIcon::Cpu.path())
                            .w(px(15.0))
                            .h(px(15.0))
                            .flex_none()
                            .text_color(theme.muted()),
                    )
                    .child(
                        div()
                            .font_family(font_ui)
                            .font_weight(FontWeight::MEDIUM)
                            .text_size(px(12.5))
                            .text_color(theme.fg())
                            .child(gpu_label),
                    )
                    .child(div().flex_1())
                    .child(
                        div()
                            .flex()
                            .flex_row()
                            .items_center()
                            .gap(px(10.0))
                            .child(
                                div()
                                    .h(px(19.0))
                                    .px(px(6.0))
                                    .rounded(px(5.0))
                                    .border_1()
                                    .border_color(if is_no_data {
                                        theme.line()
                                    } else {
                                        chip_color.alpha(0.30)
                                    })
                                    .flex()
                                    .items_center()
                                    .font_family(font_ui)
                                    .text_size(px(11.0))
                                    .text_color(if is_no_data {
                                        theme.muted()
                                    } else {
                                        chip_color
                                    })
                                    .child(if is_no_data {
                                        i18n.t(I18nKey::GpuDataNone)
                                    } else {
                                        chip_text
                                    }),
                            )
                            .child(
                                div()
                                    .font_family(font_mono)
                                    .text_size(px(11.5))
                                    .text_color(theme.muted())
                                    .child(age_text),
                            ),
                    ),
            )
            // 96 px 4-cell KPI row (Potencia / Temperatura / Uso / VRAM)
            .child(render_kpi_row(&self.telemetry, is_no_data, &i18n, &theme))
            // Power-only sparkline strip
            .child(render_power_sparkline(
                &self.history,
                self.telemetry.psu_safe_cap_w,
                power_level,
                &i18n,
                &theme,
            ))
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::math::SparklineBounds;
    use orion_config::i18n::Locale;

    #[test]
    fn test_telemetry_panel_creation_and_sync() {
        let theme = OrionTheme::default();
        let i18n = I18n::new(Locale::Es);

        let mut panel = TelemetryPanel::new(theme, i18n);
        assert_eq!(panel.telemetry.gpu_name, "NVIDIA GeForce RTX 3080 Ti");
        assert_eq!(panel.history.len(), 0);

        let mut history_tracker = GpuTelemetryHistory::new();
        let sample_telemetry = GpuTelemetry {
            power_draw_w: 210.5,
            temperature_c: 64,
            timestamp: 100.0,
            ..GpuTelemetry::default()
        };
        history_tracker.update(sample_telemetry);

        panel.sync_history(&history_tracker);
        assert_eq!(panel.telemetry.power_draw_w, 210.5);
        assert_eq!(panel.telemetry.temperature_c, 64);
        assert_eq!(panel.history.len(), 1);
    }

    #[test]
    fn test_telemetry_panel_sync_from_hud_snapshot() {
        let theme = OrionTheme::default();
        let i18n = I18n::new(Locale::Es);
        let mut panel = TelemetryPanel::new(theme, i18n);

        let mut snapshot = HudSnapshot {
            timestamp: 500.0,
            ..HudSnapshot::default()
        };
        snapshot.telemetry.power_draw_w = 195.0;
        snapshot.telemetry.temperature_c = 62;
        snapshot.telemetry.utilization_pct = 75;
        snapshot.telemetry.timestamp = 500.0;

        panel.sync_from_snapshot(&snapshot);
        assert_eq!(panel.telemetry.power_draw_w, 195.0);
        assert_eq!(panel.telemetry.temperature_c, 62);
        assert_eq!(panel.telemetry.utilization_pct, 75);
        assert_eq!(panel.telemetry.timestamp, 500.0);
    }

    #[test]
    fn test_telemetry_panel_badge_info_es_and_en() {
        let theme = OrionTheme::default();

        // Spanish Locale
        let i18n_es = I18n::new(Locale::Es);
        let mut panel_es = TelemetryPanel::new(theme, i18n_es);
        panel_es.telemetry.power_draw_w = 275.0; // PSU cap breached!
        panel_es.telemetry.temperature_c = 88; // Critical overheat!

        let (power_text_es, power_symbol_es, power_color_es) = panel_es.power_badge_info();
        assert_eq!(
            power_text_es,
            format!("{} (270 W)", i18n_es.t(I18nKey::GpuPsuCapAlert))
        );
        assert_eq!(power_symbol_es, "🚨");
        assert_eq!(power_color_es, theme.bad());

        let (temp_text_es, temp_symbol_es, temp_color_es) = panel_es.temp_badge_info();
        assert_eq!(temp_text_es, i18n_es.t(I18nKey::GpuTempCriticalAlert));
        assert_eq!(temp_symbol_es, "🔥");
        assert_eq!(temp_color_es, theme.bad());

        // Alert banner
        let banner_es = panel_es.alert_banner_info().unwrap();
        assert_eq!(banner_es.1, "🚨");
        assert_eq!(banner_es.2, theme.bad());

        // English Locale
        let i18n_en = I18n::new(Locale::En);
        let mut panel_en = TelemetryPanel::new(theme, i18n_en);
        panel_en.telemetry.power_draw_w = 275.0;
        let (power_text_en, _, _) = panel_en.power_badge_info();
        assert_eq!(
            power_text_en,
            format!("{} (270 W)", i18n_en.t(I18nKey::GpuPsuCapAlert))
        );

        // Nominal power
        panel_en.telemetry.power_draw_w = 150.0;
        panel_en.telemetry.temperature_c = 65;
        let (power_nominal_text, power_nominal_symbol, power_nominal_color) =
            panel_en.power_badge_info();
        assert_eq!(power_nominal_symbol, "✓");
        assert_eq!(power_nominal_color, theme.ok());
        assert_eq!(
            power_nominal_text,
            format!("{} (270 W)", i18n_en.t(I18nKey::GpuPsuCapNominal))
        );

        assert!(panel_en.alert_banner_info().is_none());
    }

    #[test]
    fn test_telemetry_panel_freshness_states() {
        let theme = OrionTheme::default();
        let i18n = I18n::new(Locale::Es);

        // 1. NoData state (timestamp is 0.0)
        let mut panel = TelemetryPanel::new(theme, i18n).with_current_timestamp(100.0);
        panel.telemetry.timestamp = 0.0;
        assert_eq!(panel.freshness(), TelemetryDataState::NoData);
        let (no_data_text, no_data_icon, _) = panel.freshness_badge_info();
        assert_eq!(no_data_icon, "⏸️");
        assert_eq!(no_data_text, i18n.gpu_unavailable());

        // 2. Live state (elapsed = 2.0 <= 5.0)
        panel.telemetry.timestamp = 98.0;
        assert_eq!(panel.freshness(), TelemetryDataState::Live);
        let (live_text, live_icon, _) = panel.freshness_badge_info();
        assert_eq!(live_icon, "🟢");
        assert_eq!(live_text, "En Vivo");

        // 3. Stale state (elapsed = 7.0 > 5.0)
        panel.telemetry.timestamp = 93.0;
        assert_eq!(panel.freshness(), TelemetryDataState::Stale);
        let (stale_text, stale_icon, _) = panel.freshness_badge_info();
        assert_eq!(stale_icon, "⏳");
        assert_eq!(stale_text, "Datos Obsoletos");

        // English localization for freshness
        let mut panel_en =
            TelemetryPanel::new(theme, I18n::new(Locale::En)).with_current_timestamp(100.0);
        panel_en.telemetry.timestamp = 93.0;
        let (stale_text_en, _, _) = panel_en.freshness_badge_info();
        assert_eq!(stale_text_en, "Stale Data");
    }

    #[test]
    fn test_source_badge_switching() {
        let theme = OrionTheme::default();
        let i18n = I18n::new(Locale::Es);
        let mut panel = TelemetryPanel::new(theme, i18n);

        panel.telemetry.source = TelemetrySource::Local;
        let (local_text, local_icon, _) = panel.source_badge_info();
        assert_eq!(local_icon, "🖥️");
        assert_eq!(local_text, i18n.t(I18nKey::GpuSourceLocal));

        panel.telemetry.source = TelemetrySource::Remote;
        let (remote_text, remote_icon, _) = panel.source_badge_info();
        assert_eq!(remote_icon, "☁️");
        assert_eq!(remote_text, i18n.t(I18nKey::GpuSourceRemote));
    }

    // Q4-20 / FIX-1: the HUD shows the real cap, the cap line sits on the series scale.
    #[test]
    fn q4_20_real_cap_in_badge_placeholder_and_cap_line() {
        let theme = OrionTheme::default();
        let i18n = I18n::new(Locale::En);
        let mut panel = TelemetryPanel::new(theme, i18n);
        panel.telemetry.psu_safe_cap_w = 200.0;
        panel.telemetry.power_draw_w = 180.0; // >= cap - 25 W: warning
        let (text, _, color) = panel.power_badge_info();
        assert_eq!(
            text,
            format!("{} (200 W)", i18n.t(I18nKey::GpuPsuCapWarning))
        );
        assert_eq!(color, theme.warn());

        assert_eq!(power_placeholder_text(200.0), "--.- W / 200.0 W");
        assert_eq!(power_placeholder_text(f32::NAN), "--.- W / 270.0 W");

        // Cap 270 on a 0..300 W axis: 10 % below the top. Cap 200: one third.
        assert!((sparkline_cap_line_y(0.0, 100.0, 270.0) - 10.0).abs() < 1e-3);
        assert!((sparkline_cap_line_y(0.0, 300.0, 200.0) - 100.0).abs() < 1e-3);
        // Cap above 300 W sits on the top edge.
        assert!((sparkline_cap_line_y(5.0, 64.0, 400.0) - 5.0).abs() < 1e-3);
    }

    #[test]
    fn spark_points_scale_to_cap() {
        let bounds = SparklineBounds::new(0.0, 0.0, 200.0, 100.0);
        let pts = crate::spark::compute_power_spark_points(&[0.0, 150.0, 270.0], bounds, 270.0);
        assert_eq!(pts.len(), 3);
        assert!((pts[0].y - 100.0).abs() < 1e-3);
        assert!((pts[1].y - 50.0).abs() < 1e-3);
        assert!((pts[2].y - 10.0).abs() < 1e-3);
    }

    #[test]
    fn over_cap_uses_bad_tone() {
        let theme = OrionTheme::new();
        assert_eq!(
            crate::cells::power_figure_color(PowerAlertLevel::Nominal, &theme),
            theme.accent_text()
        );
        assert_eq!(
            crate::cells::power_figure_color(PowerAlertLevel::WarningAmber, &theme),
            theme.warn()
        );
        assert_eq!(
            crate::cells::power_figure_color(PowerAlertLevel::AlarmCrimson, &theme),
            theme.bad()
        );
    }

    #[test]
    fn telemetry_root_container_clips_vertical_overflow() {
        let mut root = telemetry_root_container(&OrionTheme::new());
        assert_eq!(root.style().overflow.y, Some(gpui::Overflow::Hidden));
    }

    #[test]
    fn s15_telemetry_panel_set_theme_updates_theme() {
        use orion_theme::Color;

        let mut panel = TelemetryPanel::new(OrionTheme::new(), I18n::es());
        let mut custom = OrionTheme::new();
        custom.brand.cell = Color::from_hex(0xFFFFFF);
        panel.set_theme(custom);
        assert_eq!(panel.theme.cell(), Color::from_hex(0xFFFFFF).to_gpui_hsla());
    }
}
