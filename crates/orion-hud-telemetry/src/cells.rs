//! 4-cell GPU KPI row renderer (`1.25 : 1 : 1 : 1` ratio) for `canon-violet-v2`.

use gpui::{Div, FontWeight, Hsla, div, prelude::*, px, relative};
use orion_config::i18n::{I18n, I18nKey};
use orion_protocol::telemetry::GpuTelemetry;
use orion_theme::OrionTheme;

use crate::math::{
    DEFAULT_PSU_SAFE_CAP_W, PowerAlertLevel, TempAlertLevel, classify_power, classify_temperature,
    compute_temp_ratio, compute_utilization_ratio, compute_vram_ratio, format_decimal_locale,
    power_fraction_and_cap_tick,
};

/// Resolves the headline power figure color: lavender in nominal, warn/bad under stress.
pub fn power_figure_color(level: PowerAlertLevel, theme: &OrionTheme) -> Hsla {
    match level {
        PowerAlertLevel::Nominal => theme.accent_text(),
        PowerAlertLevel::WarningAmber => theme.warn(),
        PowerAlertLevel::AlarmCrimson => theme.bad(),
    }
}

/// Resolves the power progress bar fill color: brand violet in nominal, warn/bad under stress.
pub fn power_bar_color(level: PowerAlertLevel, theme: &OrionTheme) -> Hsla {
    match level {
        PowerAlertLevel::Nominal => theme.accent(),
        PowerAlertLevel::WarningAmber => theme.warn(),
        PowerAlertLevel::AlarmCrimson => theme.bad(),
    }
}

fn temp_figure_color(level: TempAlertLevel, theme: &OrionTheme) -> Hsla {
    match level {
        TempAlertLevel::Nominal => theme.fg(),
        TempAlertLevel::Warning => theme.warn(),
        TempAlertLevel::Critical => theme.bad(),
    }
}

struct KpiCellSpec<'a> {
    width_ratio: f32,
    has_right_border: bool,
    label: &'a str,
    value_str: String,
    unit_str: String,
    value_color: Hsla,
    bar_fill: f32,
    bar_color: Hsla,
    cap_tick: Option<f32>,
}

fn render_kpi_cell(spec: KpiCellSpec<'_>, theme: &OrionTheme) -> Div {
    let font_ui = theme.typography.font_ui;
    let font_mono = theme.typography.font_mono;

    let mut bar = div()
        .w_full()
        .h(px(3.0))
        .rounded(px(2.0))
        .bg(theme.track())
        .mt(px(8.0))
        .relative()
        .child(
            div()
                .absolute()
                .top_0()
                .bottom_0()
                .left_0()
                .w(relative(spec.bar_fill.clamp(0.0, 1.0)))
                .rounded(px(2.0))
                .bg(spec.bar_color),
        );

    if let Some(tick_frac) = spec.cap_tick {
        let clamped = tick_frac.clamp(0.0, 1.0);
        let mut tick = div()
            .absolute()
            .top(px(-3.0))
            .w(px(1.0))
            .h(px(9.0))
            .bg(theme.fg());
        tick = if clamped >= 0.995 {
            tick.right_0()
        } else {
            tick.left(relative(clamped))
        };
        bar = bar.child(tick);
    }

    let mut cell = div()
        .w(relative(spec.width_ratio))
        .h_full()
        .px(px(16.0))
        .py(px(12.0))
        .flex()
        .flex_col()
        .justify_between()
        .child(
            div()
                .font_family(font_ui)
                .text_size(px(11.5))
                .text_color(theme.muted())
                .child(spec.label.to_string()),
        )
        .child(
            div()
                .mt(px(4.0))
                .flex()
                .flex_row()
                .items_baseline()
                .gap(px(3.0))
                .child(
                    div()
                        .font_family(font_mono)
                        .font_weight(FontWeight::SEMIBOLD)
                        .text_size(px(24.0))
                        .line_height(px(26.0))
                        .text_color(spec.value_color)
                        .child(spec.value_str),
                )
                .child(
                    div()
                        .font_family(font_ui)
                        .text_size(px(12.0))
                        .text_color(theme.muted())
                        .child(spec.unit_str),
                ),
        )
        .child(bar);

    if spec.has_right_border {
        cell = cell.border_r_1().border_color(theme.line_soft());
    }
    cell
}

/// Renders the 96 px 4-cell GPU KPI row (`Potencia`, `Temperatura`, `Uso`, `VRAM`).
pub fn render_kpi_row(
    telemetry: &GpuTelemetry,
    is_no_data: bool,
    i18n: &I18n,
    theme: &OrionTheme,
) -> Div {
    let cap_w = if telemetry.psu_safe_cap_w.is_finite() && telemetry.psu_safe_cap_w > 0.0 {
        telemetry.psu_safe_cap_w
    } else {
        DEFAULT_PSU_SAFE_CAP_W
    };

    let power_level = classify_power(telemetry.power_draw_w, cap_w);
    let temp_level = classify_temperature(telemetry.temperature_c);

    let (power_fill, cap_tick) = if is_no_data {
        (0.0, 1.0)
    } else {
        power_fraction_and_cap_tick(telemetry.power_draw_w, cap_w)
    };
    let power_val = if is_no_data {
        "—".to_string()
    } else {
        format!("{:.0}", telemetry.power_draw_w.max(0.0))
    };
    let power_unit = format!("/ {:.0} W", cap_w);

    let temp_val = if is_no_data {
        "—".to_string()
    } else {
        telemetry.temperature_c.to_string()
    };
    let temp_fill = if is_no_data {
        0.0
    } else {
        compute_temp_ratio(telemetry.temperature_c, 100)
    };

    let util_val = if is_no_data {
        "—".to_string()
    } else {
        telemetry.utilization_pct.min(100).to_string()
    };
    let util_fill = if is_no_data {
        0.0
    } else {
        compute_utilization_ratio(telemetry.utilization_pct)
    };

    let vram_used_gb = telemetry.vram_used_mb as f32 / 1024.0;
    let vram_total_gb = (telemetry.vram_total_mb as f32 / 1024.0).round();
    let vram_val = if is_no_data {
        "—".to_string()
    } else {
        format_decimal_locale(vram_used_gb, 1, i18n.locale())
    };
    let vram_unit = if vram_total_gb > 0.0 {
        format!("/ {vram_total_gb:.0} GB")
    } else {
        "GB".to_string()
    };
    let vram_fill = if is_no_data {
        0.0
    } else {
        compute_vram_ratio(telemetry.vram_used_mb, telemetry.vram_total_mb)
    };

    let r_power = 1.25 / 4.25;
    let r_std = 1.0 / 4.25;

    div()
        .w_full()
        .h(px(96.0))
        .flex_shrink_0()
        .border_b_1()
        .border_color(theme.line_soft())
        .flex()
        .flex_row()
        .child(render_kpi_cell(
            KpiCellSpec {
                width_ratio: r_power,
                has_right_border: true,
                label: i18n.t(I18nKey::GpuPowerDraw),
                value_str: power_val,
                unit_str: power_unit,
                value_color: power_figure_color(power_level, theme),
                bar_fill: power_fill,
                bar_color: power_bar_color(power_level, theme),
                cap_tick: Some(cap_tick),
            },
            theme,
        ))
        .child(render_kpi_cell(
            KpiCellSpec {
                width_ratio: r_std,
                has_right_border: true,
                label: i18n.t(I18nKey::GpuTemp),
                value_str: temp_val,
                unit_str: "°C".to_string(),
                value_color: temp_figure_color(temp_level, theme),
                bar_fill: temp_fill,
                bar_color: if temp_level.is_critical() {
                    theme.bad()
                } else if temp_level.is_warning() {
                    theme.warn()
                } else {
                    theme.accent()
                },
                cap_tick: None,
            },
            theme,
        ))
        .child(render_kpi_cell(
            KpiCellSpec {
                width_ratio: r_std,
                has_right_border: true,
                label: i18n.t(I18nKey::GpuUtil),
                value_str: util_val,
                unit_str: "%".to_string(),
                value_color: theme.fg(),
                bar_fill: util_fill,
                bar_color: theme.accent(),
                cap_tick: None,
            },
            theme,
        ))
        .child(render_kpi_cell(
            KpiCellSpec {
                width_ratio: r_std,
                has_right_border: false,
                label: "VRAM",
                value_str: vram_val,
                unit_str: vram_unit,
                value_color: theme.fg(),
                bar_fill: vram_fill,
                bar_color: theme.accent(),
                cap_tick: None,
            },
            theme,
        ))
}
