//! 30 px HUD footer bar with real session counters, fail-closed OS dry-run mode, and version.
//!
//! Omits unbacked fields (`Nodos 5/7`, `Rigel`) per Nero's Decision #3.

use std::time::Duration;

use gpui::{Div, FontWeight, div, prelude::*, px};
use orion_config::i18n::{I18n, I18nKey};
use orion_theme::OrionTheme;

/// Fail-closed OS control execution mode shown in the footer.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum OsControlMode {
    /// Simulation / dry-run mode (default fail-closed; never hidden).
    DryRun,
    /// Native live OS control active (only when policy dry_run=false, non-mock, native executor ok).
    Live,
}

/// Fail-closed resolver: anything not proven live with a native executor stays `DryRun`.
pub fn resolve_os_control_mode(
    policy_dry_run: bool,
    is_mock: bool,
    native_executor_active: bool,
) -> OsControlMode {
    if !policy_dry_run && !is_mock && native_executor_active {
        OsControlMode::Live
    } else {
        OsControlMode::DryRun
    }
}

/// Localized status label for the OS control mode indicator.
pub fn os_control_status_label(mode: OsControlMode, i18n: &I18n) -> &'static str {
    match mode {
        OsControlMode::DryRun => i18n.os_dry_run_mode(),
        OsControlMode::Live => i18n.t(I18nKey::OsControlLive),
    }
}

/// Formats session uptime cleanly (`0 min`, `14 min`, `2 h 14 min`).
pub fn format_session_duration(elapsed: Duration) -> String {
    let total_mins = elapsed.as_secs() / 60;
    let hours = total_mins / 60;
    let mins = total_mins % 60;
    if hours > 0 {
        format!("{hours} h {mins:02} min")
    } else {
        format!("{mins} min")
    }
}

/// Properties needed to render the 30 px HUD footer.
pub struct FooterProps<'a> {
    pub session_elapsed: Duration,
    pub tools_total: u64,
    pub tools_blocked: u64,
    pub os_mode: OsControlMode,
    pub height_px: f32,
    pub i18n: &'a I18n,
    pub theme: &'a OrionTheme,
}

/// Renders the 30 px bottom status footer (`canon-violet-v2.html`).
pub fn render_footer(props: FooterProps<'_>) -> Div {
    let theme = props.theme;
    let i18n = props.i18n;
    let font_ui = theme.typography.font_ui;
    let font_mono = theme.typography.font_mono;

    let session_str = format_session_duration(props.session_elapsed);
    let mode_label = os_control_status_label(props.os_mode, i18n);
    let mode_color = match props.os_mode {
        OsControlMode::DryRun => theme.warn(),
        OsControlMode::Live => theme.ok(),
    };
    let version_str = format!("v{}", env!("CARGO_PKG_VERSION"));

    let metric = |label: &'static str, value: String| {
        div()
            .flex()
            .flex_row()
            .items_center()
            .gap(px(5.0))
            .child(
                div()
                    .font_family(font_ui)
                    .text_size(px(11.5))
                    .text_color(theme.muted())
                    .child(label),
            )
            .child(
                div()
                    .font_family(font_mono)
                    .font_weight(FontWeight::MEDIUM)
                    .text_size(px(11.5))
                    .text_color(theme.fg())
                    .child(value),
            )
    };

    div()
        .w_full()
        .h(px(props.height_px))
        .flex_shrink_0()
        .px(px(16.0))
        .bg(theme.canvas())
        .border_t_1()
        .border_color(theme.line())
        .flex()
        .flex_row()
        .items_center()
        .gap(px(18.0))
        .child(metric(i18n.t(I18nKey::FooterSession), session_str))
        .child(metric(
            i18n.t(I18nKey::FooterToolsSession),
            props.tools_total.to_string(),
        ))
        .child(metric(
            i18n.t(I18nKey::FooterBlocked),
            props.tools_blocked.to_string(),
        ))
        .child(div().flex_1())
        .child(
            div()
                .flex()
                .flex_row()
                .items_center()
                .gap(px(5.0))
                .font_family(font_ui)
                .text_size(px(11.5))
                .text_color(mode_color)
                .child(format!("● {mode_label}")),
        )
        .child(
            div()
                .font_family(font_mono)
                .text_size(px(11.5))
                .text_color(theme.muted())
                .child(version_str),
        )
}
