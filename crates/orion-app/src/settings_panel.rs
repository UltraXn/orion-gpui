//! Live cockpit SettingsPanel rendered inside the right column (`440 px`) below any active
//! OS approval card (`S18`–`S22`).
//!
//! Design invariants:
//! - 100% `OrionTheme` semantic tokens (zero hardcoded dark hex colors in Light mode).
//! - All visible copy comes from `orion_config::i18n::I18nKey` (ES/EN symmetric parity).
//! - Never hides or obstructs an active OS approval card; `Esc` denies approval before closing.
//! - Atomic persistence via `DesktopConfig::save_atomic` (zero secret serialization).

use std::path::PathBuf;

use gpui::{
    ClickEvent, Context, Div, FontWeight, Hsla, ScrollHandle, div, prelude::*, px, relative, svg,
};
use orion_audio_in::{AudioDeviceInfo, AudioHealthSnapshot, list_input_devices};
use orion_audio_out::{AudioOutputDeviceInfo, list_output_devices};
use orion_config::config::{
    DesktopConfig, MAX_MIC_GAIN, MAX_SPEAKER_VOLUME, OperatorLoadout, ThemeMode,
    validate_process_name,
};
use orion_config::i18n::{I18n, I18nKey, Locale};
use orion_os_actions::ProcessWriteLease;
use orion_state::TriSystemHealth;
use orion_theme::{HudIcon, OrionTheme};

use crate::app::OrionHudApp;

/// Action resolved when `Esc` is pressed while `SettingsPanel` may be open (`S18`).
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum EscapeWithSettings {
    DenyPendingApproval,
    CloseSettings,
    Interrupt,
}

/// Returns `true` when an active approval card coexists above an open `SettingsPanel` (`S18`).
pub const fn approval_coexists_with_settings(
    is_settings_open: bool,
    has_pending_approval: bool,
) -> bool {
    is_settings_open && has_pending_approval
}

/// Resolves `Esc` priority: pending approval ALWAYS wins over closing `SettingsPanel`.
pub const fn resolve_escape_action_with_settings(
    has_visible_approval: bool,
    is_settings_open: bool,
) -> EscapeWithSettings {
    if has_visible_approval {
        EscapeWithSettings::DenyPendingApproval
    } else if is_settings_open {
        EscapeWithSettings::CloseSettings
    } else {
        EscapeWithSettings::Interrupt
    }
}

/// Resolves the default user-scoped `settings.toml` path (never inside the repository).
pub fn default_settings_path() -> PathBuf {
    if let Some(appdata) = std::env::var_os("APPDATA")
        && !appdata.is_empty()
    {
        return PathBuf::from(appdata).join("OrionXn").join("settings.toml");
    }
    if let Some(home) = std::env::var_os("HOME").or_else(|| std::env::var_os("USERPROFILE"))
        && !home.is_empty()
    {
        return PathBuf::from(home)
            .join(".config")
            .join("orionxn")
            .join("settings.toml");
    }
    std::env::temp_dir().join("orionxn-settings.toml")
}

/// Ephemeral UI state owned by `OrionHudApp` for interactive `SettingsPanel` controls.
#[derive(Debug, Default, Clone)]
pub struct SettingsPanelState {
    pub is_capturing_ptt: bool,
    pub ptt_error: Option<String>,
    pub process_error: Option<String>,
    pub save_error: Option<String>,
    pub input_devices: Vec<AudioDeviceInfo>,
    pub output_devices: Vec<AudioOutputDeviceInfo>,
}

impl SettingsPanelState {
    /// Refreshes enumerated CPAL input and output devices without panicking on headless hosts.
    pub fn refresh_audio_devices(&mut self) {
        self.input_devices = list_input_devices().unwrap_or_default();
        self.output_devices = list_output_devices().unwrap_or_default();
    }

    /// Validates and appends a process executable to `cfg.allowed_write_processes` fail-closed.
    pub fn add_process_checked(
        &mut self,
        cfg: &mut DesktopConfig,
        raw: &str,
    ) -> Result<String, String> {
        match validate_process_name(raw) {
            Ok(valid) => {
                if !cfg.allowed_write_processes.contains(&valid) {
                    cfg.allowed_write_processes.push(valid.clone());
                }
                self.process_error = None;
                Ok(valid)
            }
            Err(err) => {
                let msg = err.to_string();
                self.process_error = Some(msg.clone());
                Err(msg)
            }
        }
    }
}

/// Borrowed data needed to render `SettingsPanel` in the right column (`440 px`).
pub struct SettingsPanelProps<'a> {
    pub config: &'a DesktopConfig,
    pub state: &'a SettingsPanelState,
    pub active_voice: &'a str,
    pub active_input_device: Option<&'a str>,
    pub active_output_device: Option<&'a str>,
    pub mic_rms: f32,
    pub mic_health: Option<&'a AudioHealthSnapshot>,
    pub loopback_active: bool,
    pub peak_power_watts_session: f32,
    pub allowed_write_processes: &'a [String],
    pub active_leases: &'a [ProcessWriteLease],
    pub recent_blocked_processes: &'a [String],
    pub tri_system_health: &'a TriSystemHealth,
    pub scroll: &'a ScrollHandle,
    pub i18n: &'a I18n,
    pub theme: &'a OrionTheme,
}

fn section_header(title: &'static str, theme: &OrionTheme) -> Div {
    div()
        .w_full()
        .pt(px(8.0))
        .pb(px(4.0))
        .border_b_1()
        .border_color(theme.line_soft())
        .font_family(theme.typography.font_ui)
        .font_weight(FontWeight::SEMIBOLD)
        .text_size(px(11.0))
        .text_color(theme.muted())
        .child(title.to_uppercase())
}

fn env_badge(visible: bool, i18n: &I18n, theme: &OrionTheme) -> Div {
    if !visible {
        return div();
    }
    div()
        .px(px(5.0))
        .py(px(1.0))
        .rounded(px(4.0))
        .border_1()
        .border_color(theme.warn().alpha(0.5))
        .bg(theme.warn().alpha(0.12))
        .font_family(theme.typography.font_mono)
        .text_size(px(10.0))
        .text_color(theme.warn())
        .child(i18n.t(I18nKey::SettingsEnvOverrideBadge))
}

fn pill_button(
    id: impl Into<gpui::ElementId>,
    label: impl Into<gpui::SharedString>,
    active: bool,
    theme: &OrionTheme,
) -> gpui::Stateful<Div> {
    let mut el = div()
        .id(id)
        .cursor_pointer()
        .h(px(26.0))
        .px(px(9.0))
        .rounded(px(6.0))
        .border_1()
        .flex()
        .items_center()
        .justify_center()
        .font_family(theme.typography.font_ui)
        .font_weight(FontWeight::MEDIUM)
        .text_size(px(11.5))
        .child(label.into());

    if active {
        el = el
            .bg(theme.accent())
            .border_color(theme.accent())
            .text_color(theme.on_violet());
    } else {
        el = el
            .bg(theme.elevated())
            .border_color(theme.line())
            .text_color(theme.fg());
    }
    el
}

fn render_icon(icon: HudIcon, size_px: f32, color: Hsla) -> gpui::Svg {
    svg()
        .path(icon.path())
        .w(px(size_px))
        .h(px(size_px))
        .flex_none()
        .text_color(color)
}

fn render_vu_bar(mic_rms: f32, i18n: &I18n, theme: &OrionTheme) -> Div {
    let clamped = mic_rms.clamp(0.0, 1.0);
    let fill_color = if clamped >= 0.85 {
        theme.bad()
    } else if clamped >= 0.15 {
        theme.ok()
    } else {
        theme.muted()
    };
    let pct = (clamped * 100.0).round() as u32;
    div()
        .flex()
        .flex_col()
        .gap(px(4.0))
        .child(
            div()
                .flex()
                .flex_row()
                .justify_between()
                .text_size(px(11.0))
                .text_color(theme.muted())
                .child(i18n.t(I18nKey::AudioLevel))
                .child(
                    div()
                        .font_family(theme.typography.font_mono)
                        .text_color(fill_color)
                        .child(format!("{pct}%")),
                ),
        )
        .child(
            div()
                .w_full()
                .h(px(8.0))
                .rounded(px(4.0))
                .bg(theme.track())
                .overflow_hidden()
                .child(
                    div()
                        .h_full()
                        .w(relative(clamped))
                        .rounded(px(4.0))
                        .bg(fill_color),
                ),
        )
}

fn render_section_loadouts_and_appearance(
    props: &SettingsPanelProps<'_>,
    cx: &mut Context<OrionHudApp>,
) -> Div {
    let theme = props.theme;
    let i18n = props.i18n;
    let cfg = props.config;

    div()
        .flex()
        .flex_col()
        .gap(px(8.0))
        .child(section_header(
            i18n.t(I18nKey::SettingsSectionLoadouts),
            theme,
        ))
        .child(
            div()
                .flex()
                .flex_row()
                .flex_wrap()
                .gap(px(6.0))
                .child(
                    pill_button(
                        "settings-loadout-coding",
                        i18n.t(I18nKey::LoadoutCoding),
                        false,
                        theme,
                    )
                    .on_click(cx.listener(|app, _: &ClickEvent, _, cx| {
                        app.apply_operator_loadout(OperatorLoadout::Coding, cx);
                    })),
                )
                .child(
                    pill_button(
                        "settings-loadout-gaming",
                        i18n.t(I18nKey::LoadoutGaming),
                        false,
                        theme,
                    )
                    .on_click(cx.listener(|app, _: &ClickEvent, _, cx| {
                        app.apply_operator_loadout(OperatorLoadout::Gaming, cx);
                    })),
                )
                .child(
                    pill_button(
                        "settings-loadout-nightops",
                        i18n.t(I18nKey::LoadoutNightOps),
                        false,
                        theme,
                    )
                    .on_click(cx.listener(|app, _: &ClickEvent, _, cx| {
                        app.apply_operator_loadout(OperatorLoadout::NightOps, cx);
                    })),
                ),
        )
        .child(section_header(
            i18n.t(I18nKey::SettingsSectionAppearance),
            theme,
        ))
        .child(
            div()
                .flex()
                .flex_row()
                .items_center()
                .justify_between()
                .gap(px(8.0))
                .child(
                    div()
                        .flex()
                        .flex_row()
                        .items_center()
                        .gap(px(6.0))
                        .child(
                            pill_button(
                                "settings-theme-dark",
                                i18n.t(I18nKey::SettingsThemeDark),
                                cfg.theme_mode == ThemeMode::Dark,
                                theme,
                            )
                            .on_click(cx.listener(
                                |app, _: &ClickEvent, _, cx| {
                                    app.set_theme_mode(ThemeMode::Dark, cx);
                                },
                            )),
                        )
                        .child(
                            pill_button(
                                "settings-theme-light",
                                i18n.t(I18nKey::SettingsThemeLight),
                                cfg.theme_mode == ThemeMode::Light,
                                theme,
                            )
                            .on_click(cx.listener(
                                |app, _: &ClickEvent, _, cx| {
                                    app.set_theme_mode(ThemeMode::Light, cx);
                                },
                            )),
                        )
                        .child(env_badge(cfg.is_env_overridden("theme_mode"), i18n, theme)),
                )
                .child(
                    div()
                        .flex()
                        .flex_row()
                        .items_center()
                        .gap(px(4.0))
                        .child(
                            pill_button(
                                "settings-locale-es",
                                "ES",
                                i18n.locale() == Locale::Es,
                                theme,
                            )
                            .on_click(cx.listener(
                                |app, _: &ClickEvent, _, cx| app.set_locale(Locale::Es, cx),
                            )),
                        )
                        .child(
                            pill_button(
                                "settings-locale-en",
                                "EN",
                                i18n.locale() == Locale::En,
                                theme,
                            )
                            .on_click(cx.listener(
                                |app, _: &ClickEvent, _, cx| app.set_locale(Locale::En, cx),
                            )),
                        )
                        .child(env_badge(cfg.is_env_overridden("locale"), i18n, theme)),
                ),
        )
}

/// Returns `true` when a persisted non-empty device name is absent from current CPAL enumeration.
pub fn is_selected_device_disconnected(active: Option<&str>, enumerated_names: &[&str]) -> bool {
    active
        .map(str::trim)
        .filter(|name| !name.is_empty())
        .is_some_and(|name| !enumerated_names.contains(&name))
}

/// Maps session GPU peak wattage vs configured PSU cap to a severity color token.
pub fn peak_power_tone(peak_w: f32, cap_w: f32, theme: &OrionTheme) -> Hsla {
    if peak_w > cap_w {
        theme.bad()
    } else if peak_w > 0.0 {
        theme.ok()
    } else {
        theme.muted()
    }
}

fn disconnected_device_pill(
    id: impl Into<gpui::ElementId>,
    device_name: &str,
    i18n: &I18n,
    theme: &OrionTheme,
) -> gpui::Stateful<Div> {
    div()
        .id(id)
        .h(px(26.0))
        .px(px(9.0))
        .rounded(px(6.0))
        .border_1()
        .border_color(theme.warn().alpha(0.5))
        .bg(theme.warn().alpha(0.12))
        .text_color(theme.warn())
        .flex()
        .items_center()
        .justify_center()
        .font_family(theme.typography.font_ui)
        .font_weight(FontWeight::MEDIUM)
        .text_size(px(11.5))
        .child(format!(
            "{} · {}",
            device_name.trim(),
            i18n.t(I18nKey::ConnectionDisconnected)
        ))
}

fn render_section_audio(props: &SettingsPanelProps<'_>, cx: &mut Context<OrionHudApp>) -> Div {
    let theme = props.theme;
    let i18n = props.i18n;
    let cfg = props.config;

    let mut in_row = div().flex().flex_row().flex_wrap().gap(px(4.0)).child(
        pill_button(
            "settings-in-default",
            i18n.t(I18nKey::SettingsSystemDefaultDevice),
            props.active_input_device.is_none(),
            theme,
        )
        .on_click(cx.listener(|app, _: &ClickEvent, _, cx| {
            app.select_audio_input(None, cx);
        })),
    );
    let in_names: Vec<&str> = props
        .state
        .input_devices
        .iter()
        .map(|d| d.name.as_str())
        .collect();
    for (idx, dev) in props.state.input_devices.iter().enumerate() {
        let dev_name = dev.name.clone();
        let active = props.active_input_device == Some(dev.name.as_str());
        in_row = in_row.child(
            pill_button(("settings-in-dev", idx), dev.name.clone(), active, theme).on_click(
                cx.listener(move |app, _: &ClickEvent, _, cx| {
                    app.select_audio_input(Some(dev_name.clone()), cx);
                }),
            ),
        );
    }
    if is_selected_device_disconnected(props.active_input_device, &in_names)
        && let Some(active_name) = props.active_input_device
    {
        in_row = in_row.child(disconnected_device_pill(
            "settings-in-disconnected",
            active_name,
            i18n,
            theme,
        ));
    }

    let mut out_row = div().flex().flex_row().flex_wrap().gap(px(4.0)).child(
        pill_button(
            "settings-out-default",
            i18n.t(I18nKey::SettingsSystemDefaultDevice),
            props.active_output_device.is_none(),
            theme,
        )
        .on_click(cx.listener(|app, _: &ClickEvent, _, cx| {
            app.select_audio_output(None, cx);
        })),
    );
    let out_names: Vec<&str> = props
        .state
        .output_devices
        .iter()
        .map(|d| d.name.as_str())
        .collect();
    for (idx, dev) in props.state.output_devices.iter().enumerate() {
        let dev_name = dev.name.clone();
        let active = props.active_output_device == Some(dev.name.as_str());
        out_row = out_row.child(
            pill_button(("settings-out-dev", idx), dev.name.clone(), active, theme).on_click(
                cx.listener(move |app, _: &ClickEvent, _, cx| {
                    app.select_audio_output(Some(dev_name.clone()), cx);
                }),
            ),
        );
    }
    if is_selected_device_disconnected(props.active_output_device, &out_names)
        && let Some(active_name) = props.active_output_device
    {
        out_row = out_row.child(disconnected_device_pill(
            "settings-out-disconnected",
            active_name,
            i18n,
            theme,
        ));
    }

    let gain_pct = (cfg.mic_gain * 100.0).round() as u32;
    let vol_pct = (cfg.speaker_volume * 100.0).round() as u32;
    let health_line = props.mic_health.map(|h| {
        format!(
            "{} · {} Hz · {} ch · clip {}",
            h.device_name, h.sample_rate, h.channels, h.clipping_samples
        )
    });

    let mut sec = div()
        .flex()
        .flex_col()
        .gap(px(8.0))
        .child(section_header(i18n.t(I18nKey::SettingsSectionAudio), theme))
        .child(
            div()
                .flex()
                .flex_row()
                .items_center()
                .gap(px(6.0))
                .text_size(px(11.5))
                .text_color(theme.muted())
                .child(i18n.t(I18nKey::MicDeviceLabel))
                .child(env_badge(
                    cfg.is_env_overridden("audio_device"),
                    i18n,
                    theme,
                )),
        )
        .child(in_row)
        .child(
            div()
                .flex()
                .flex_row()
                .items_center()
                .gap(px(6.0))
                .text_size(px(11.5))
                .text_color(theme.muted())
                .child(i18n.t(I18nKey::AudioOutputDeviceLabel))
                .child(env_badge(
                    cfg.is_env_overridden("audio_output_device"),
                    i18n,
                    theme,
                )),
        )
        .child(out_row)
        // Mic Gain stepper
        .child(
            div()
                .flex()
                .flex_row()
                .items_center()
                .justify_between()
                .child(
                    div()
                        .flex()
                        .flex_row()
                        .items_center()
                        .gap(px(6.0))
                        .text_size(px(12.0))
                        .text_color(theme.fg())
                        .child(i18n.t(I18nKey::SettingsMicGain))
                        .child(env_badge(cfg.is_env_overridden("mic_gain"), i18n, theme)),
                )
                .child(
                    div()
                        .flex()
                        .flex_row()
                        .items_center()
                        .gap(px(6.0))
                        .child(
                            pill_button("settings-gain-down", "−", false, theme).on_click(
                                cx.listener(|app, _: &ClickEvent, _, cx| {
                                    app.adjust_mic_gain(-0.10, cx);
                                }),
                            ),
                        )
                        .child(
                            div()
                                .w(px(46.0))
                                .font_family(theme.typography.font_mono)
                                .text_size(px(12.0))
                                .text_color(theme.fg())
                                .child(format!("{gain_pct}%")),
                        )
                        .child(pill_button("settings-gain-up", "+", false, theme).on_click(
                            cx.listener(|app, _: &ClickEvent, _, cx| {
                                app.adjust_mic_gain(0.10, cx);
                            }),
                        )),
                ),
        )
        // Speaker Volume stepper
        .child(
            div()
                .flex()
                .flex_row()
                .items_center()
                .justify_between()
                .child(
                    div()
                        .flex()
                        .flex_row()
                        .items_center()
                        .gap(px(6.0))
                        .text_size(px(12.0))
                        .text_color(theme.fg())
                        .child(i18n.t(I18nKey::SettingsSpeakerVolume))
                        .child(env_badge(
                            cfg.is_env_overridden("speaker_volume"),
                            i18n,
                            theme,
                        )),
                )
                .child(
                    div()
                        .flex()
                        .flex_row()
                        .items_center()
                        .gap(px(6.0))
                        .child(
                            pill_button("settings-vol-down", "−", false, theme).on_click(
                                cx.listener(|app, _: &ClickEvent, _, cx| {
                                    app.adjust_speaker_volume(-0.10, cx);
                                }),
                            ),
                        )
                        .child(
                            div()
                                .w(px(46.0))
                                .font_family(theme.typography.font_mono)
                                .text_size(px(12.0))
                                .text_color(theme.fg())
                                .child(format!("{vol_pct}%")),
                        )
                        .child(pill_button("settings-vol-up", "+", false, theme).on_click(
                            cx.listener(|app, _: &ClickEvent, _, cx| {
                                app.adjust_speaker_volume(0.10, cx);
                            }),
                        )),
                ),
        )
        // Echo ducking toggle
        .child(
            div()
                .flex()
                .flex_row()
                .items_center()
                .justify_between()
                .child(
                    div()
                        .flex()
                        .flex_row()
                        .items_center()
                        .gap(px(6.0))
                        .text_size(px(12.0))
                        .text_color(theme.fg())
                        .child(i18n.t(I18nKey::SettingsEchoDucking))
                        .child(env_badge(
                            cfg.is_env_overridden("echo_ducking"),
                            i18n,
                            theme,
                        )),
                )
                .child(
                    pill_button(
                        "settings-echo-ducking",
                        if cfg.echo_ducking { "ON" } else { "OFF" },
                        cfg.echo_ducking,
                        theme,
                    )
                    .on_click(cx.listener(|app, _: &ClickEvent, _, cx| {
                        app.toggle_echo_ducking(cx);
                    })),
                ),
        )
        .child(render_vu_bar(props.mic_rms, i18n, theme))
        // Calibration buttons: Probar audio (440 Hz) + Escuchar mi micro (2 s)
        .child(
            div()
                .flex()
                .flex_row()
                .flex_wrap()
                .gap(px(6.0))
                .child(
                    pill_button(
                        "settings-test-audio",
                        i18n.t(I18nKey::SettingsTestAudio),
                        false,
                        theme,
                    )
                    .on_click(cx.listener(|app, _: &ClickEvent, _, _| {
                        app.bridge.test_audio_output_tone();
                    })),
                )
                .child(
                    pill_button(
                        "settings-loopback-2s",
                        i18n.t(I18nKey::SettingsListenMic2s),
                        props.loopback_active,
                        theme,
                    )
                    .on_click(cx.listener(|app, _: &ClickEvent, _, _| {
                        app.bridge.start_mic_loopback_test(2_000);
                    })),
                ),
        );

    if let Some(line) = health_line {
        sec = sec.child(
            div()
                .font_family(theme.typography.font_mono)
                .text_size(px(10.5))
                .text_color(theme.muted())
                .child(line),
        );
    }
    sec
}

fn render_section_voice_and_ptt(
    props: &SettingsPanelProps<'_>,
    cx: &mut Context<OrionHudApp>,
) -> Div {
    let theme = props.theme;
    let i18n = props.i18n;
    let cfg = props.config;
    let voices = [
        ("Fenrir", I18nKey::VoicePresetFenrir),
        ("Puck", I18nKey::VoicePresetPuck),
        ("Charon", I18nKey::VoicePresetCharon),
        ("Kore", I18nKey::VoicePresetKore),
        ("Aoede", I18nKey::VoicePresetAoede),
    ];

    let mut voice_row = div().flex().flex_row().flex_wrap().gap(px(4.0));
    for (idx, (voice_name, key)) in voices.into_iter().enumerate() {
        let active = props.active_voice.eq_ignore_ascii_case(voice_name);
        voice_row = voice_row.child(
            pill_button(("settings-voice", idx), i18n.t(key), active, theme).on_click(cx.listener(
                move |app, _: &ClickEvent, _, cx| {
                    app.change_voice_preset(voice_name.to_string(), cx);
                },
            )),
        );
    }

    let mut sec = div()
        .flex()
        .flex_col()
        .gap(px(8.0))
        .child(section_header(
            i18n.t(I18nKey::SettingsSectionVoicePtt),
            theme,
        ))
        .child(
            div()
                .flex()
                .flex_row()
                .items_center()
                .gap(px(6.0))
                .text_size(px(11.5))
                .text_color(theme.muted())
                .child(i18n.t(I18nKey::VoiceSelectorLabel))
                .child(env_badge(cfg.is_env_overridden("voice_name"), i18n, theme)),
        )
        .child(voice_row)
        .child(
            div()
                .flex()
                .flex_row()
                .items_center()
                .justify_between()
                .gap(px(8.0))
                .child(
                    div()
                        .flex()
                        .flex_row()
                        .items_center()
                        .gap(px(6.0))
                        .text_size(px(12.0))
                        .text_color(theme.fg())
                        .child(i18n.t(I18nKey::SettingsPttKey))
                        .child(env_badge(cfg.is_env_overridden("ptt_key"), i18n, theme)),
                )
                .child(
                    pill_button(
                        "settings-ptt-capture",
                        if props.state.is_capturing_ptt {
                            i18n.t(I18nKey::SettingsPttBindPrompt).to_string()
                        } else {
                            cfg.ptt_key.clone()
                        },
                        props.state.is_capturing_ptt,
                        theme,
                    )
                    .on_click(cx.listener(|app, _: &ClickEvent, _, cx| {
                        app.toggle_ptt_capture(cx);
                    })),
                ),
        );

    if let Some(err) = &props.state.ptt_error {
        sec = sec.child(
            div()
                .text_size(px(11.0))
                .text_color(theme.bad())
                .child(err.clone()),
        );
    }
    sec
}

fn render_section_gpu_and_toasts(
    props: &SettingsPanelProps<'_>,
    cx: &mut Context<OrionHudApp>,
) -> Div {
    let theme = props.theme;
    let i18n = props.i18n;
    let cfg = props.config;
    let presets = [220.0f32, 250.0, 270.0, 300.0];

    let mut preset_row = div().flex().flex_row().flex_wrap().gap(px(4.0));
    for (idx, cap) in presets.into_iter().enumerate() {
        let active = (cfg.gpu_psu_cap_w - cap).abs() < 0.5;
        preset_row = preset_row.child(
            pill_button(
                ("settings-psu-cap", idx),
                format!("{cap:.0} W"),
                active,
                theme,
            )
            .on_click(cx.listener(move |app, _: &ClickEvent, _, cx| {
                app.set_gpu_psu_cap(cap, cx);
            })),
        );
    }

    div()
        .flex()
        .flex_col()
        .gap(px(8.0))
        .child(section_header(
            i18n.t(I18nKey::SettingsSectionGpuPsu),
            theme,
        ))
        .child(
            div()
                .flex()
                .flex_row()
                .items_center()
                .justify_between()
                .child(
                    div()
                        .flex()
                        .flex_row()
                        .items_center()
                        .gap(px(6.0))
                        .text_size(px(11.5))
                        .text_color(theme.muted())
                        .child(i18n.t(I18nKey::GpuPowerLimitLabel))
                        .child(env_badge(
                            cfg.is_env_overridden("gpu_psu_cap_w"),
                            i18n,
                            theme,
                        )),
                )
                .child(
                    div()
                        .font_family(theme.typography.font_mono)
                        .text_size(px(12.0))
                        .text_color(theme.accent_text())
                        .child(format!("{:.0} W", cfg.gpu_psu_cap_w)),
                ),
        )
        .child(preset_row)
        .child(
            div()
                .flex()
                .flex_row()
                .items_center()
                .justify_between()
                .child(
                    div()
                        .flex()
                        .flex_row()
                        .items_center()
                        .gap(px(6.0))
                        .text_size(px(11.5))
                        .text_color(theme.muted())
                        .child(i18n.t(I18nKey::SettingsGpuPeakSession))
                        .child(
                            div()
                                .font_family(theme.typography.font_mono)
                                .text_color(peak_power_tone(
                                    props.peak_power_watts_session,
                                    cfg.gpu_psu_cap_w,
                                    theme,
                                ))
                                .child(format!("{:.1} W", props.peak_power_watts_session)),
                        ),
                )
                .child(
                    pill_button(
                        "settings-reset-peak",
                        i18n.t(I18nKey::SettingsResetPeak),
                        false,
                        theme,
                    )
                    .on_click(cx.listener(|app, _: &ClickEvent, _, cx| {
                        app.reset_peak_power(cx);
                    })),
                ),
        )
        .child(
            div()
                .flex()
                .flex_row()
                .items_center()
                .justify_between()
                .gap(px(6.0))
                .child(
                    div()
                        .flex()
                        .flex_row()
                        .items_center()
                        .gap(px(6.0))
                        .text_size(px(12.0))
                        .text_color(theme.fg())
                        .child(i18n.t(I18nKey::SettingsToastsEnabled))
                        .child(env_badge(
                            cfg.is_env_overridden("toasts_enabled"),
                            i18n,
                            theme,
                        )),
                )
                .child(
                    div()
                        .flex()
                        .flex_row()
                        .gap(px(4.0))
                        .child(
                            pill_button(
                                "settings-toasts-toggle",
                                if cfg.toasts_enabled { "ON" } else { "OFF" },
                                cfg.toasts_enabled,
                                theme,
                            )
                            .on_click(cx.listener(
                                |app, _: &ClickEvent, _, cx| {
                                    app.toggle_toasts_enabled(cx);
                                },
                            )),
                        )
                        .child(
                            pill_button(
                                "settings-canary-toast",
                                i18n.t(I18nKey::SettingsTestToast),
                                false,
                                theme,
                            )
                            .on_click(cx.listener(
                                |app, _: &ClickEvent, _, cx| {
                                    app.trigger_canary_toast(cx);
                                },
                            )),
                        ),
                ),
        )
}

fn render_section_os_and_diagnostics(
    props: &SettingsPanelProps<'_>,
    cx: &mut Context<OrionHudApp>,
) -> Div {
    let theme = props.theme;
    let i18n = props.i18n;
    let health = props.tri_system_health;

    let mut sec = div().flex().flex_col().gap(px(8.0)).child(section_header(
        i18n.t(I18nKey::SettingsSectionOsControl),
        theme,
    ));

    if props.allowed_write_processes.is_empty() && props.active_leases.is_empty() {
        sec = sec.child(
            div()
                .px(px(8.0))
                .py(px(6.0))
                .rounded(px(6.0))
                .bg(theme.elevated())
                .border_1()
                .border_color(theme.line())
                .text_size(px(11.5))
                .text_color(theme.muted())
                .child(i18n.t(I18nKey::SettingsDefaultDenyZeroProcesses)),
        );
    } else {
        let mut chips = div().flex().flex_row().flex_wrap().gap(px(4.0));
        for proc_name in props.allowed_write_processes {
            chips = chips.child(
                div()
                    .px(px(7.0))
                    .py(px(2.0))
                    .rounded(px(4.0))
                    .bg(theme.elevated())
                    .border_1()
                    .border_color(theme.line())
                    .font_family(theme.typography.font_mono)
                    .text_size(px(11.0))
                    .text_color(theme.fg())
                    .child(proc_name.clone()),
            );
        }
        for lease in props.active_leases {
            chips = chips.child(
                div()
                    .px(px(7.0))
                    .py(px(2.0))
                    .rounded(px(4.0))
                    .bg(theme.accent().alpha(0.15))
                    .border_1()
                    .border_color(theme.accent().alpha(0.5))
                    .font_family(theme.typography.font_mono)
                    .text_size(px(11.0))
                    .text_color(theme.accent_text())
                    .child(format!(
                        "{} · {}",
                        lease.process_name,
                        i18n.t(I18nKey::SettingsLeaseActive)
                    )),
            );
        }
        sec = sec.child(chips);
    }

    // Recent blocked processes with 1-click scoped lease buttons
    if !props.recent_blocked_processes.is_empty() {
        sec = sec.child(
            div()
                .text_size(px(11.5))
                .text_color(theme.muted())
                .child(i18n.t(I18nKey::SettingsRecentBlocked)),
        );
        for (idx, proc_name) in props.recent_blocked_processes.iter().enumerate() {
            let p_once = proc_name.clone();
            let p_15 = proc_name.clone();
            let p_1h = proc_name.clone();
            let p_sess = proc_name.clone();
            sec = sec.child(
                div()
                    .p(px(6.0))
                    .rounded(px(6.0))
                    .bg(theme.elevated())
                    .border_1()
                    .border_color(theme.line())
                    .flex()
                    .flex_col()
                    .gap(px(4.0))
                    .child(
                        div()
                            .font_family(theme.typography.font_mono)
                            .text_size(px(11.5))
                            .text_color(theme.fg())
                            .child(proc_name.clone()),
                    )
                    .child(
                        div()
                            .flex()
                            .flex_row()
                            .flex_wrap()
                            .gap(px(4.0))
                            .child(
                                pill_button(
                                    ("lease-once", idx),
                                    i18n.t(I18nKey::SettingsLeaseOneUse),
                                    false,
                                    theme,
                                )
                                .on_click(cx.listener(
                                    move |app, _: &ClickEvent, _, cx| {
                                        app.grant_process_lease(p_once.clone(), None, Some(1), cx);
                                    },
                                )),
                            )
                            .child(
                                pill_button(
                                    ("lease-15m", idx),
                                    i18n.t(I18nKey::SettingsLease15Min),
                                    false,
                                    theme,
                                )
                                .on_click(cx.listener(
                                    move |app, _: &ClickEvent, _, cx| {
                                        app.grant_process_lease(p_15.clone(), Some(900), None, cx);
                                    },
                                )),
                            )
                            .child(
                                pill_button(
                                    ("lease-1h", idx),
                                    i18n.t(I18nKey::SettingsLease1Hour),
                                    false,
                                    theme,
                                )
                                .on_click(cx.listener(
                                    move |app, _: &ClickEvent, _, cx| {
                                        app.grant_process_lease(p_1h.clone(), Some(3600), None, cx);
                                    },
                                )),
                            )
                            .child(
                                pill_button(
                                    ("lease-session", idx),
                                    i18n.t(I18nKey::SettingsLeaseSession),
                                    false,
                                    theme,
                                )
                                .on_click(cx.listener(
                                    move |app, _: &ClickEvent, _, cx| {
                                        app.grant_process_lease(p_sess.clone(), None, None, cx);
                                    },
                                )),
                            ),
                    ),
            );
        }
    }

    // Emergency lockdown panic button
    sec = sec.child(
        div()
            .id("settings-emergency-lockdown")
            .cursor_pointer()
            .on_click(cx.listener(|app, _: &ClickEvent, _, cx| {
                app.trigger_emergency_lockdown(cx);
            }))
            .h(px(32.0))
            .px(px(10.0))
            .rounded(px(6.0))
            .bg(theme.bad().alpha(0.10))
            .border_1()
            .border_color(theme.bad().alpha(0.55))
            .flex()
            .flex_row()
            .items_center()
            .justify_center()
            .gap(px(6.0))
            .font_family(theme.typography.font_ui)
            .font_weight(FontWeight::SEMIBOLD)
            .text_size(px(12.0))
            .text_color(theme.bad())
            .child(render_icon(HudIcon::ShieldAlert, 14.0, theme.bad()))
            .child(i18n.t(I18nKey::SettingsEmergencyLockdown)),
    );

    // Tri-System Health Probe
    let audio_ok = health.audio_in_ok && health.audio_out_ok;
    let probe_row = |label: &'static str, ok: bool, detail: String| {
        let color = if ok { theme.ok() } else { theme.bad() };
        div()
            .flex()
            .flex_row()
            .items_center()
            .justify_between()
            .text_size(px(11.5))
            .child(div().text_color(theme.muted()).child(label))
            .child(
                div()
                    .font_family(theme.typography.font_mono)
                    .text_color(color)
                    .child(detail),
            )
    };

    sec.child(section_header(
        i18n.t(I18nKey::SettingsSectionDiagnostics),
        theme,
    ))
    .child(
        pill_button(
            "settings-tri-probe",
            i18n.t(I18nKey::SettingsCheckLinks),
            false,
            theme,
        )
        .on_click(cx.listener(|app, _: &ClickEvent, _, cx| {
            app.run_tri_system_probe(cx);
        })),
    )
    .child(
        div()
            .p(px(8.0))
            .rounded(px(6.0))
            .bg(theme.elevated())
            .border_1()
            .border_color(theme.line())
            .flex()
            .flex_col()
            .gap(px(4.0))
            .child(probe_row(
                i18n.t(I18nKey::SettingsProbeAudioLocal),
                audio_ok,
                if audio_ok {
                    i18n.t(I18nKey::SettingsProbeHealthy).to_string()
                } else {
                    i18n.t(I18nKey::SettingsProbeUnreachable).to_string()
                },
            ))
            .child(probe_row(
                i18n.t(I18nKey::SettingsProbeVoiceWs),
                health.ws_rtt_ms.is_some(),
                match health.ws_rtt_ms {
                    Some(ms) => format!("{ms} ms"),
                    None => i18n.t(I18nKey::SettingsProbeUnreachable).to_string(),
                },
            ))
            .child(probe_row(
                i18n.t(I18nKey::SettingsProbeApiHttp),
                health.http_ok,
                match (health.http_ok, health.http_rtt_ms) {
                    (true, Some(ms)) => format!("{ms} ms"),
                    (true, None) => i18n.t(I18nKey::SettingsProbeHealthy).to_string(),
                    _ => i18n.t(I18nKey::SettingsProbeUnreachable).to_string(),
                },
            )),
    )
}

/// Renders the complete 5-section `SettingsPanel` in the right column (`440 px`).
pub fn render_settings_panel(props: SettingsPanelProps<'_>, cx: &mut Context<OrionHudApp>) -> Div {
    let theme = props.theme;
    let i18n = props.i18n;

    let header = div()
        .w_full()
        .h(px(38.0))
        .px(px(14.0))
        .border_b_1()
        .border_color(theme.line())
        .bg(theme.cell())
        .flex()
        .flex_row()
        .items_center()
        .justify_between()
        .child(
            div()
                .flex()
                .flex_row()
                .items_center()
                .gap(px(8.0))
                .font_family(theme.typography.font_ui)
                .font_weight(FontWeight::SEMIBOLD)
                .text_size(px(13.0))
                .text_color(theme.fg())
                .child(render_icon(HudIcon::Compass, 14.0, theme.accent_text()))
                .child(i18n.t(I18nKey::SettingsPanelTitle)),
        )
        .child(
            div()
                .id("settings-close-btn")
                .cursor_pointer()
                .on_click(cx.listener(|app, _: &ClickEvent, _, cx| {
                    app.toggle_settings(cx);
                }))
                .px(px(8.0))
                .py(px(3.0))
                .rounded(px(5.0))
                .border_1()
                .border_color(theme.line())
                .bg(theme.elevated())
                .text_size(px(11.5))
                .text_color(theme.muted())
                .child(i18n.t(I18nKey::Close)),
        );

    let mut body = div()
        .id("settings-panel-scroll")
        .flex_1()
        .min_h(px(0.0))
        .overflow_y_scroll()
        .track_scroll(props.scroll)
        .p(px(14.0))
        .flex()
        .flex_col()
        .gap(px(12.0))
        .child(render_section_loadouts_and_appearance(&props, cx))
        .child(render_section_audio(&props, cx))
        .child(render_section_voice_and_ptt(&props, cx))
        .child(render_section_gpu_and_toasts(&props, cx))
        .child(render_section_os_and_diagnostics(&props, cx))
        // Background tray mode & full exit (`S23`)
        .child(
            div()
                .pt(px(8.0))
                .border_t_1()
                .border_color(theme.line_soft())
                .flex()
                .flex_col()
                .gap(px(8.0))
                .child(
                    div()
                        .flex()
                        .flex_row()
                        .items_center()
                        .justify_between()
                        .gap(px(8.0))
                        .child(
                            div()
                                .flex()
                                .flex_row()
                                .items_center()
                                .gap(px(6.0))
                                .text_size(px(12.0))
                                .text_color(theme.fg())
                                .child(i18n.t(I18nKey::SettingsRunInBackground))
                                .child(env_badge(
                                    props.config.is_env_overridden("run_in_background"),
                                    i18n,
                                    theme,
                                )),
                        )
                        .child(
                            pill_button(
                                "settings-run-in-background",
                                if props.config.run_in_background {
                                    "ON"
                                } else {
                                    "OFF"
                                },
                                props.config.run_in_background,
                                theme,
                            )
                            .on_click(cx.listener(
                                |app, _: &ClickEvent, _, cx| {
                                    app.toggle_run_in_background(cx);
                                },
                            )),
                        ),
                )
                .child(
                    div()
                        .id("settings-quit-app")
                        .cursor_pointer()
                        .on_click(cx.listener(|app, _: &ClickEvent, _, cx| {
                            app.request_full_quit(cx);
                        }))
                        .h(px(30.0))
                        .px(px(10.0))
                        .rounded(px(6.0))
                        .bg(theme.elevated())
                        .border_1()
                        .border_color(theme.line())
                        .hover(|s| {
                            s.bg(theme.bad().alpha(0.12))
                                .border_color(theme.bad().alpha(0.5))
                                .text_color(theme.bad())
                        })
                        .flex()
                        .flex_row()
                        .items_center()
                        .justify_between()
                        .font_family(theme.typography.font_ui)
                        .font_weight(FontWeight::MEDIUM)
                        .text_size(px(12.0))
                        .text_color(theme.fg())
                        .child(i18n.t(I18nKey::SettingsQuitApp))
                        .child(
                            div()
                                .font_family(theme.typography.font_mono)
                                .text_size(px(10.5))
                                .text_color(theme.muted())
                                .child("Ctrl+Q"),
                        ),
                ),
        );

    if let Some(err) = &props.state.save_error {
        body = body.child(
            div()
                .text_size(px(11.0))
                .text_color(theme.bad())
                .child(err.clone()),
        );
    }

    let _ = (MAX_MIC_GAIN, MAX_SPEAKER_VOLUME);

    div()
        .flex_1()
        .min_h(px(0.0))
        .w_full()
        .bg(theme.cell())
        .flex()
        .flex_col()
        .overflow_hidden()
        .child(header)
        .child(body)
}
