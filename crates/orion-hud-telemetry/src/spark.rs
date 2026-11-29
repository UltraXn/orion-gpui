//! Power-only sparkline strip with vertical violet gradient fill and dashed PSU cap line.

use gpui::{
    Div, PathBuilder, canvas, div, linear_color_stop, linear_gradient, point, prelude::*, px,
};
use orion_config::i18n::I18n;
use orion_state::telemetry::TelemetrySample;
use orion_theme::OrionTheme;

use crate::math::{
    DEFAULT_PSU_SAFE_CAP_W, PowerAlertLevel, SparklineBounds, SparklinePoint,
    compute_sparkline_points, history_window_label_from_timestamps,
};
use crate::panel::{SPARKLINE_MIN_Y_MAX_W, sparkline_cap_line_y};

/// Computes 2D sparkline points for a wattage series scaled against `0..max(cap, 300 W)`.
pub fn compute_power_spark_points(
    samples: &[f32],
    bounds: SparklineBounds,
    psu_safe_cap_w: f32,
) -> Vec<SparklinePoint> {
    let cap = if psu_safe_cap_w.is_finite() && psu_safe_cap_w > 0.0 {
        psu_safe_cap_w
    } else {
        DEFAULT_PSU_SAFE_CAP_W
    };
    let y_max = cap.max(SPARKLINE_MIN_Y_MAX_W);
    compute_sparkline_points(samples, bounds, Some(0.0), Some(y_max))
}

/// Renders the bottom sparkline area (`.spark`) of the GPU telemetry cell.
pub fn render_power_sparkline(
    history: &[TelemetrySample],
    psu_safe_cap_w: f32,
    power_level: PowerAlertLevel,
    i18n: &I18n,
    theme: &OrionTheme,
) -> Div {
    let cap = if psu_safe_cap_w.is_finite() && psu_safe_cap_w > 0.0 {
        psu_safe_cap_w
    } else {
        DEFAULT_PSU_SAFE_CAP_W
    };

    let timestamps: Vec<f64> = history.iter().map(|s| s.timestamp).collect();
    let window_label = history_window_label_from_timestamps(&timestamps, i18n);
    let cap_label = i18n.gpu_spark_cap_label(cap.round() as u32);

    let wattage_series: Vec<f32> = history.iter().map(|s| s.power_draw_w).collect();
    let stroke_color = match power_level {
        PowerAlertLevel::AlarmCrimson => theme.bad(),
        PowerAlertLevel::WarningAmber => theme.warn(),
        PowerAlertLevel::Nominal => theme.accent(),
    };
    let dash_color = theme.dim_decor();
    let font_ui = theme.typography.font_ui;
    let font_mono = theme.typography.font_mono;

    div()
        .flex_1()
        .w_full()
        .min_h(px(58.0))
        .flex()
        .flex_col()
        .px(px(16.0))
        .pt(px(3.0))
        .pb(px(4.0))
        // Legend row: UI font on left (NOT mono!), mono cap label on right
        .child(
            div()
                .w_full()
                .flex()
                .flex_row()
                .items_center()
                .justify_between()
                .child(
                    div()
                        .font_family(font_ui)
                        .text_size(px(10.5))
                        .text_color(theme.muted())
                        .child(window_label),
                )
                .child(
                    div()
                        .font_family(font_mono)
                        .text_size(px(10.5))
                        .text_color(theme.muted())
                        .child(cap_label),
                ),
        )
        // GPU-accelerated power sparkline canvas
        .child(
            div().flex_1().w_full().pt(px(2.0)).child(
                canvas(
                    |_bounds, _window, _cx| {},
                    move |bounds, _, window, _cx| {
                        let ox = f32::from(bounds.origin.x);
                        let oy = f32::from(bounds.origin.y);
                        let bw = f32::from(bounds.size.width);
                        let bh = f32::from(bounds.size.height);
                        if bw <= 2.0 || bh <= 4.0 {
                            return;
                        }

                        // 1. Dashed horizontal PSU cap line
                        let cap_y = sparkline_cap_line_y(oy, bh, cap);
                        let mut cap_line = PathBuilder::stroke(px(1.0))
                            .dash_array(&[px(2.0), px(4.0)]);
                        cap_line.move_to(point(px(ox), px(cap_y)));
                        cap_line.line_to(point(px(ox + bw), px(cap_y)));
                        if let Ok(path) = cap_line.build() {
                            window.paint_path(path, dash_color);
                        }

                        // 2. Power area fill + polyline stroke
                        if wattage_series.len() >= 2 {
                            let s_bounds = SparklineBounds::new(ox, oy, bw, bh);
                            let pts = compute_power_spark_points(&wattage_series, s_bounds, cap);
                            if pts.len() >= 2 {
                                // Filled area under curve with vertical gradient
                                let mut area = PathBuilder::fill();
                                area.move_to(point(px(pts[0].x), px(oy + bh)));
                                for pt in &pts {
                                    area.line_to(point(px(pt.x), px(pt.y)));
                                }
                                area.line_to(point(px(pts[pts.len() - 1].x), px(oy + bh)));
                                area.close();
                                if let Ok(fill_path) = area.build() {
                                    let grad = linear_gradient(
                                        180.0,
                                        linear_color_stop(stroke_color.alpha(0.35), 0.0),
                                        linear_color_stop(stroke_color.alpha(0.0), 1.0),
                                    );
                                    window.paint_path(fill_path, grad);
                                }

                                // Crisp 1.5 px top stroke
                                let mut line = PathBuilder::stroke(px(1.5));
                                line.move_to(point(px(pts[0].x), px(pts[0].y)));
                                for pt in &pts[1..] {
                                    line.line_to(point(px(pt.x), px(pt.y)));
                                }
                                if let Ok(stroke_path) = line.build() {
                                    window.paint_path(stroke_path, stroke_color);
                                }
                            }
                        }
                    },
                )
                .size_full(),
            ),
        )
}
