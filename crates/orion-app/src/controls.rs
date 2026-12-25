//! Top header and voice control bar for OrionXn GPUI HUD (canon-violet-v2).
//!
//! Layout (`52 px` height, `#020202` canvas, `1 px` `#2A2A2A` bottom hairline):
//! - Left: official horizontal dark lockup (`orionxn-lockup-horizontal-dark.svg`),
//!   1×20 px divider, connection badge (status dot + halo), sanitized gateway badge.
//! - Right: 3-way segmented mic control (`Escucha continua` / `Pulsar para hablar [Espacio]`
//!   / `Silenciado`), destructive `Interrumpir` button, ghost voice pill, ghost locale button.

use std::sync::{Arc, OnceLock};

use gpui::{
    ClickEvent, Context, Div, FontWeight, Image, ImageFormat, Window, WindowControlArea, div, img,
    prelude::*, px, svg,
};
use orion_config::ThemeMode;
use orion_config::i18n::{ConnectionStateKind, I18n, I18nKey, Locale, MicModeKind};
use orion_protocol::voice::{ConnectionStatus, ListeningMode};
use orion_theme::{
    HudIcon, ORIONXN_LOCKUP_HORIZONTAL_DARK_SVG as KIT_LOCKUP_SVG, OrionTheme,
    lockup_horizontal_svg_for_mode,
};

use crate::app::OrionHudApp;
pub use crate::topbar_model::connection_tone;
use crate::topbar_model::{format_gateway_badge, format_ptt_kbd_label, mic_segments};

/// Re-exported embedded SVG bytes for the canonical horizontal dark lockup from the brand kit.
pub const ORIONXN_LOCKUP_HORIZONTAL_DARK_SVG: &[u8] = KIT_LOCKUP_SVG;

/// Returns a process-wide cached `Arc<Image>` of the horizontal lockup SVG for the given
/// [`ThemeMode`] (`Dark` or `Light`) using separate `OnceLock` caches per mode (`S18`).
pub fn cached_lockup_image_for_mode(mode: ThemeMode) -> Arc<Image> {
    static DARK_LOCKUP: OnceLock<Arc<Image>> = OnceLock::new();
    static LIGHT_LOCKUP: OnceLock<Arc<Image>> = OnceLock::new();
    let slot = match mode {
        ThemeMode::Dark => &DARK_LOCKUP,
        ThemeMode::Light => &LIGHT_LOCKUP,
    };
    Arc::clone(slot.get_or_init(|| {
        Arc::new(Image::from_bytes(
            ImageFormat::Svg,
            lockup_horizontal_svg_for_mode(mode).to_vec(),
        ))
    }))
}

/// Returns a process-wide cached `Arc<Image>` of the horizontal dark lockup SVG
/// so `render_control_bar` avoids cloning `Vec<u8>` on every frame.
pub fn cached_lockup_image() -> Arc<Image> {
    cached_lockup_image_for_mode(ThemeMode::Dark)
}

/// Properties needed to render the top control bar.
pub struct ControlBarProps<'a> {
    pub connection_status: &'a ConnectionStatus,
    pub voice_gateway_url: &'a str,
    pub listening_mode: ListeningMode,
    pub ptt_active: bool,
    pub ptt_key: &'a str,
    pub voice_name: &'a str,
    pub is_settings_open: bool,
    pub i18n: &'a I18n,
    pub theme: &'a OrionTheme,
}

fn render_icon(icon: HudIcon, size_px: f32, color: gpui::Hsla) -> gpui::Svg {
    svg()
        .path(icon.path())
        .w(px(size_px))
        .h(px(size_px))
        .flex_none()
        .text_color(color)
}

/// Resolves the localized connection status label displayed in the top control bar.
pub fn connection_status_label(status: &ConnectionStatus, i18n: &I18n) -> &'static str {
    match status {
        ConnectionStatus::Connected => i18n.connection_status(ConnectionStateKind::Connected),
        ConnectionStatus::Connecting => i18n.connection_status(ConnectionStateKind::Connecting),
        ConnectionStatus::Reconnecting => i18n.connection_status(ConnectionStateKind::Reconnecting),
        ConnectionStatus::Failed { error } => {
            if crate::bridge::is_non_gateway_http_error(error) {
                i18n.gateway_port_conflict()
            } else {
                i18n.connection_status(ConnectionStateKind::Error)
            }
        }
        ConnectionStatus::Disconnected => i18n.connection_status(ConnectionStateKind::Disconnected),
    }
}

/// Renders the top header and control bar inside a GPUI container.
pub fn render_control_bar(
    props: ControlBarProps<'_>,
    window: &mut Window,
    cx: &mut Context<OrionHudApp>,
) -> Div {
    let compact = window.viewport_size().width < px(1320.0);
    let theme = props.theme;
    let i18n = props.i18n;
    let font_ui = theme.typography.font_ui;
    let font_mono = theme.typography.font_mono;

    let conn_color = connection_tone(props.connection_status, theme).to_gpui_hsla();
    let conn_label = connection_status_label(props.connection_status, i18n);

    let gateway_badge = format_gateway_badge(props.voice_gateway_url);
    let ptt_kbd_label = format_ptt_kbd_label(props.ptt_key, i18n);
    let segments = mic_segments(props.listening_mode);

    // Horizontal lockup from kit (viewBox 994×256): 120×30.91 px meets
    // Manual de Marca §3.4 minimum width (120 px) with clean vertical breathing room in 52 px bar.
    let lockup_image = cached_lockup_image_for_mode(theme.mode());

    let mut left_group = div()
        .flex()
        .flex_row()
        .items_center()
        .gap(px(if compact { 4.0 } else { 12.0 }))
        // Brand Horizontal Lockup (Kit SVG)
        .child(
            div()
                .flex()
                .items_center()
                .h(px(33.0))
                .child(img(lockup_image).w(px(120.0)).h(px(120.0 * 256.0 / 994.0))),
        )
        // Divider hairline separator (1×20 px)
        .child(div().w(px(1.0)).h(px(20.0)).bg(theme.line()))
        // Connection status badge with 6px dot + subtle halo
        .child(
            div()
                .flex()
                .flex_row()
                .items_center()
                .gap(px(6.0))
                .h(px(22.0))
                .px(px(8.0))
                .rounded(px(6.0))
                .border_1()
                .border_color(theme.line())
                .child(
                    div()
                        .w(px(12.0))
                        .h(px(12.0))
                        .rounded_full()
                        .bg(conn_color.alpha(0.15))
                        .flex()
                        .items_center()
                        .justify_center()
                        .child(div().w(px(6.0)).h(px(6.0)).rounded_full().bg(conn_color)),
                )
                .child(
                    div()
                        .font_family(font_ui)
                        .text_size(px(12.0))
                        .text_color(theme.muted())
                        .child(conn_label),
                ),
        );

    if let Some(gw) = gateway_badge.filter(|_| !compact) {
        left_group = left_group.child(
            div()
                .flex()
                .flex_row()
                .items_center()
                .h(px(22.0))
                .px(px(8.0))
                .rounded(px(6.0))
                .border_1()
                .border_color(theme.line())
                .font_family(font_mono)
                .text_size(px(12.0))
                .text_color(theme.muted())
                .child(gw),
        );
    }

    // 3-way segmented mic control
    let mut seg_container = div()
        .flex()
        .flex_row()
        .items_center()
        .p(px(3.0))
        .gap(px(2.0))
        .rounded(px(8.0))
        .border_1()
        .border_color(theme.line())
        .bg(theme.cell());

    for seg in segments {
        let mode = seg.mode;
        let is_on = seg.active;
        let is_tx = mode == ListeningMode::PushToTalk && props.ptt_active;

        let (id, label, icon_opt) = match mode {
            ListeningMode::Continuous => (
                "seg-mic-continuous",
                i18n.mic_mode(MicModeKind::Continuous),
                Some(HudIcon::Mic),
            ),
            ListeningMode::PushToTalk => {
                ("seg-mic-ptt", i18n.mic_mode(MicModeKind::PushToTalk), None)
            }
            ListeningMode::Muted => (
                "seg-mic-muted",
                i18n.mic_mode(MicModeKind::Muted),
                Some(HudIcon::MicOff),
            ),
        };

        let text_col = if is_tx {
            theme.accent_text()
        } else if is_on {
            theme.fg()
        } else {
            theme.muted()
        };

        let mut seg_el = div()
            .id(id)
            .cursor_pointer()
            .on_click(cx.listener(
                move |app: &mut OrionHudApp, _event: &ClickEvent, _window, cx| {
                    app.set_listening_mode(mode, cx);
                },
            ))
            .flex()
            .flex_row()
            .items_center()
            .gap(px(6.0))
            .h(px(26.0))
            .px(px(10.0))
            .rounded(px(5.0))
            .font_family(font_ui)
            .text_size(px(12.5))
            .text_color(text_col);

        if is_on {
            seg_el = seg_el
                .bg(theme.elevated())
                .border_1()
                .border_color(if is_tx { theme.accent() } else { theme.track() });
        }

        if let Some(icon) = icon_opt {
            seg_el = seg_el.child(render_icon(icon, 14.0, text_col));
        }

        seg_el = seg_el.child(label);

        if mode == ListeningMode::PushToTalk && !compact {
            seg_el = seg_el.child(
                div()
                    .px(px(4.0))
                    .h(px(17.0))
                    .flex()
                    .items_center()
                    .rounded(px(4.0))
                    .border_1()
                    .border_b_2()
                    .border_color(theme.line())
                    .font_family(font_mono)
                    .font_weight(FontWeight::MEDIUM)
                    .text_size(px(10.5))
                    .text_color(theme.muted())
                    .child(ptt_kbd_label.clone()),
            );
        }

        seg_container = seg_container.child(seg_el);
    }

    let voice_display = if props.voice_name.trim().is_empty() {
        "—"
    } else {
        props.voice_name.trim()
    };

    let locale_code = match i18n.locale() {
        Locale::Es => "ES",
        Locale::En => "EN",
    };

    div()
        .w_full()
        .h(px(52.0))
        .flex_shrink_0()
        .bg(theme.canvas())
        .border_b_1()
        .border_color(theme.line())
        .px(px(16.0))
        .flex()
        .flex_row()
        .items_center()
        .gap(px(if compact { 4.0 } else { 12.0 }))
        .child(left_group)
        // Draggable window titlebar region (drag to move, double-click to maximize, S23)
        .child(
            div()
                .flex_1()
                .h_full()
                .window_control_area(WindowControlArea::Drag),
        )
        .child(seg_container)
        // Destructive Interrumpir button
        .child(
            div()
                .id("btn-interrupt")
                .cursor_pointer()
                .on_click(
                    cx.listener(|app: &mut OrionHudApp, _event: &ClickEvent, _window, cx| {
                        app.trigger_interrupt(cx);
                    }),
                )
                .flex()
                .flex_row()
                .items_center()
                .gap(px(7.0))
                .h(px(30.0))
                .px(px(11.0))
                .rounded(px(7.0))
                .bg(theme.bad().alpha(0.06))
                .border_1()
                .border_color(theme.bad().alpha(0.35))
                .font_family(font_ui)
                .font_weight(FontWeight::MEDIUM)
                .text_size(px(12.5))
                .text_color(theme.bad())
                .child(render_icon(HudIcon::Square, 14.0, theme.bad()))
                .child(i18n.t(I18nKey::InterruptButton)),
        )
        // Ghost voice pill (voice name only)
        .when(!compact, |bar| {
            bar.child(
                div()
                    .flex()
                    .flex_row()
                    .items_center()
                    .gap(px(7.0))
                    .h(px(30.0))
                    .px(px(11.0))
                    .rounded(px(7.0))
                    .border_1()
                    .border_color(theme.line())
                    .font_family(font_ui)
                    .font_weight(FontWeight::MEDIUM)
                    .text_size(px(12.5))
                    .text_color(theme.muted())
                    .child(render_icon(HudIcon::AudioLines, 14.0, theme.muted()))
                    .child(voice_display.to_string()),
            )
        })
        // Ghost locale toggle button
        .child(
            div()
                .id("btn-locale")
                .cursor_pointer()
                .on_click(
                    cx.listener(|app: &mut OrionHudApp, _event: &ClickEvent, _window, cx| {
                        app.toggle_locale(cx);
                    }),
                )
                .flex()
                .flex_row()
                .items_center()
                .gap(px(7.0))
                .h(px(30.0))
                .px(px(11.0))
                .rounded(px(7.0))
                .border_1()
                .border_color(theme.line())
                .font_family(font_ui)
                .font_weight(FontWeight::MEDIUM)
                .text_size(px(12.5))
                .text_color(theme.muted())
                .child(render_icon(HudIcon::Globe, 14.0, theme.muted()))
                .child(locale_code),
        )
        // SettingsPanel toggle button (`#topbar_settings_btn`, S18)
        .child({
            let settings_fg = if props.is_settings_open {
                theme.accent_text()
            } else {
                theme.muted()
            };
            let mut btn = div()
                .id("topbar_settings_btn")
                .cursor_pointer()
                .on_click(
                    cx.listener(|app: &mut OrionHudApp, _event: &ClickEvent, _window, cx| {
                        app.toggle_settings(cx);
                    }),
                )
                .flex()
                .flex_row()
                .items_center()
                .gap(px(6.0))
                .h(px(30.0))
                .px(px(10.0))
                .rounded(px(7.0))
                .border_1()
                .border_color(if props.is_settings_open {
                    theme.accent()
                } else {
                    theme.line()
                })
                .font_family(font_ui)
                .font_weight(FontWeight::MEDIUM)
                .text_size(px(12.5))
                .text_color(settings_fg)
                .child(render_icon(HudIcon::Compass, 14.0, settings_fg))
                .child(i18n.t(I18nKey::Settings));
            if props.is_settings_open {
                btn = btn.bg(theme.elevated());
            }
            btn
        })
        // 1 px divider before integrated frameless window controls (`S23`)
        .child(div().w(px(1.0)).h(px(20.0)).bg(theme.line()))
        // Integrated HUD window controls: Minimize (`—`), Maximize/Restore (`□`), Close/Tray (`×`)
        .child(
            div()
                .flex()
                .flex_row()
                .items_center()
                .gap(px(4.0))
                .child({
                    let el = div()
                        .id("topbar_win_min")
                        .window_control_area(WindowControlArea::Min)
                        .cursor_pointer()
                        .w(px(28.0))
                        .h(px(28.0))
                        .rounded(px(6.0))
                        .flex()
                        .items_center()
                        .justify_center()
                        .font_family(font_mono)
                        .text_size(px(12.0))
                        .text_color(theme.muted())
                        .hover(|s| s.bg(theme.elevated()).text_color(theme.fg()))
                        .child("—");
                    #[cfg(not(windows))]
                    {
                        el.on_click(|_event: &ClickEvent, window: &mut Window, _cx| {
                            window.minimize_window();
                        })
                    }
                    #[cfg(windows)]
                    {
                        el
                    }
                })
                .child({
                    let el = div()
                        .id("topbar_win_max")
                        .window_control_area(WindowControlArea::Max)
                        .cursor_pointer()
                        .w(px(28.0))
                        .h(px(28.0))
                        .rounded(px(6.0))
                        .flex()
                        .items_center()
                        .justify_center()
                        .font_family(font_mono)
                        .text_size(px(12.0))
                        .text_color(theme.muted())
                        .hover(|s| s.bg(theme.elevated()).text_color(theme.fg()))
                        .child("□");
                    #[cfg(not(windows))]
                    {
                        el.on_click(|_event: &ClickEvent, window: &mut Window, _cx| {
                            window.zoom_window();
                        })
                    }
                    #[cfg(windows)]
                    {
                        el
                    }
                })
                .child(
                    div()
                        .id("topbar_win_close")
                        .cursor_pointer()
                        .on_click(cx.listener(
                            |app: &mut OrionHudApp, _event: &ClickEvent, window, cx| {
                                app.handle_window_close_request(window, cx);
                            },
                        ))
                        .w(px(28.0))
                        .h(px(28.0))
                        .rounded(px(6.0))
                        .flex()
                        .items_center()
                        .justify_center()
                        .font_family(font_mono)
                        .text_size(px(13.0))
                        .text_color(theme.muted())
                        .hover(|s| s.bg(theme.bad().alpha(0.18)).text_color(theme.bad()))
                        .child("×"),
                ),
        )
}
