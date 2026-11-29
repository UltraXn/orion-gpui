//! Unit tests for Orion GPUI Application and Bridge logic.

use std::time::Duration;

use async_channel::bounded;
use clap::Parser;
use orion_audio_out::AudioOutputEngine;
use orion_config::config::DesktopConfig;
use orion_config::i18n::{Locale, MicModeKind};
use orion_protocol::voice::{ConnectionStatus, ListeningMode, VoiceServerEvent};
use orion_state::store::OrionHudStore;

use crate::bridge::{AppBridge, BridgeUiEvent, process_server_event};
use crate::cli::CliArgs;

#[test]
fn test_server_event_interrupted_triggers_audio_out_flush_and_clears_visuals() {
    let store = OrionHudStore::new();
    let audio_out = AudioOutputEngine::new_mock(24_000, 2);
    let (event_tx, event_rx) = bounded::<BridgeUiEvent>(16);

    // 1. Synthesize 24kHz signed 16-bit PCM audio samples and push to audio engine
    let mut pcm_bytes = Vec::with_capacity(4800);
    for i in 0..2400 {
        let sample = ((i as f32 * 0.1).sin() * 16000.0) as i16;
        pcm_bytes.extend_from_slice(&sample.to_le_bytes());
    }

    let written = audio_out
        .push_pcm24k(&pcm_bytes)
        .expect("push pcm to mock engine");
    assert!(
        written > 0,
        "Samples should be enqueued in mock ring buffer"
    );
    assert!(
        audio_out.is_playing(),
        "Audio output should be actively playing"
    );

    // 2. Put non-zero visual levels in store
    let bars = vec![0.8f32; 48];
    store.push_output_bars_with_rms(&bars, Some(0.75), 100.0);
    let snap_before = store.snapshot();
    assert!(snap_before.output_active, "Output visuals should be active");
    assert!(snap_before.output_rms > 0.5);

    // 3. Process VoiceServerEvent::Interrupted (barge-in)
    process_server_event(
        VoiceServerEvent::Interrupted { reason: None },
        &store,
        &audio_out,
        &event_tx,
    );

    // 4. Verify instantaneous flush on audio engine
    assert!(
        !audio_out.is_playing(),
        "Audio output MUST NOT be playing after barge-in flush"
    );

    // 5. Verify visuals instantly cleared in reactive store
    let snap_after = store.snapshot();
    assert!(
        !snap_after.output_active,
        "Output visuals MUST be inactive after interrupt"
    );
    assert_eq!(
        snap_after.output_rms, 0.0,
        "Output RMS MUST be reset to 0.0"
    );
    for b in snap_after.output_bars {
        assert_eq!(b, 0.0, "All output bars MUST be zeroed");
    }

    // 6. Verify UI events dispatched to GPUI channel
    let event1 = event_rx.try_recv().expect("Event 1 should be present");
    assert_eq!(event1, BridgeUiEvent::Interrupted);

    let event2 = event_rx.try_recv().expect("Event 2 should be present");
    assert_eq!(event2, BridgeUiEvent::StateUpdated);
}

#[test]
fn test_process_server_event_status_updates_store() {
    let store = OrionHudStore::new();
    let audio_out = AudioOutputEngine::new_mock(24_000, 2);
    let (event_tx, event_rx) = bounded::<BridgeUiEvent>(16);

    process_server_event(
        VoiceServerEvent::Status {
            state: "connected".to_string(),
            model: Some("gemini-3.8-flash".to_string()),
            voice: Some("Puck".to_string()),
            sample_rate_in: Some(16_000),
            sample_rate_out: Some(24_000),
        },
        &store,
        &audio_out,
        &event_tx,
    );

    let snap = store.snapshot();
    assert_eq!(snap.connection, ConnectionStatus::Connected);
    assert_eq!(snap.model, "gemini-3.8-flash");
    assert_eq!(snap.voice, "Puck");

    let event = event_rx.try_recv().expect("Event should be dispatched");
    assert_eq!(event, BridgeUiEvent::StateUpdated);
}

#[test]
fn test_process_server_event_transcription_and_tool_call() {
    let store = OrionHudStore::new();
    let audio_out = AudioOutputEngine::new_mock(24_000, 2);
    let (event_tx, _event_rx) = bounded::<BridgeUiEvent>(16);

    process_server_event(
        VoiceServerEvent::Transcription {
            speaker: "user".to_string(),
            text: "Status report".to_string(),
        },
        &store,
        &audio_out,
        &event_tx,
    );

    process_server_event(
        VoiceServerEvent::ToolCall {
            name: "system_telemetry".to_string(),
            args: serde_json::json!({"gpu": true}),
            result: serde_json::json!({"status": "nominal"}),
        },
        &store,
        &audio_out,
        &event_tx,
    );

    let snap = store.snapshot();
    assert_eq!(snap.transcript_entries.len(), 1);
    assert_eq!(snap.transcript_entries[0].speaker, "user");
    assert_eq!(snap.transcript_entries[0].text, "Status report");

    assert_eq!(snap.tool_entries.len(), 1);
    assert_eq!(snap.tool_entries[0].name, "system_telemetry");
}

#[test]
fn test_cli_args_parsing_and_config_overrides() {
    let raw_args = vec![
        "orion-app",
        "--mock",
        "--gateway-url",
        "ws://127.0.0.1:9999/ws/voice",
        "--api-url",
        "http://127.0.0.1:9090",
        "--voice",
        "Aoede",
        "--locale",
        "en",
        "--mic-mode",
        "ptt",
        "--gpu-cap",
        "260.0",
    ];

    let cli = CliArgs::try_parse_from(raw_args).expect("valid CLI args");
    assert!(cli.mock);
    assert_eq!(
        cli.gateway_url.as_deref(),
        Some("ws://127.0.0.1:9999/ws/voice")
    );
    assert_eq!(cli.voice.as_deref(), Some("Aoede"));

    let mut config = DesktopConfig::default();
    cli.apply_to_config(&mut config);

    assert_eq!(config.voice_gateway_url, "ws://127.0.0.1:9999/ws/voice");
    assert_eq!(config.api_url, "http://127.0.0.1:9090");
    assert_eq!(config.voice_name, "Aoede");
    assert_eq!(config.locale, Locale::En);
    assert_eq!(config.mic_mode, MicModeKind::PushToTalk);
    assert_eq!(config.gpu_psu_cap_w, 260.0);
}

#[tokio::test]
async fn test_mock_bridge_lifecycle_and_shutdown() {
    let config = DesktopConfig::default();
    let store = OrionHudStore::new();

    let bridge = AppBridge::start(config, store.clone(), true);
    assert!(bridge.is_mock());

    // Wait for initial mock state
    let event = tokio::time::timeout(Duration::from_secs(2), bridge.event_rx.recv())
        .await
        .expect("Timeout waiting for mock bridge event")
        .expect("Event channel closed");

    assert_eq!(event, BridgeUiEvent::StateUpdated);
    assert_eq!(store.snapshot().connection, ConnectionStatus::Connected);

    // Test listening mode change via bridge
    bridge.set_listening_mode(ListeningMode::PushToTalk);
    let mode_event = tokio::time::timeout(Duration::from_secs(2), bridge.event_rx.recv())
        .await
        .expect("Timeout waiting for mode event")
        .expect("Event channel closed");
    assert_eq!(mode_event, BridgeUiEvent::StateUpdated);
    assert_eq!(store.snapshot().listening_mode, ListeningMode::PushToTalk);

    // Test barge-in interrupt command: drain ticker updates until `Interrupted` arrives
    // (the 500 ms mock ticker may interleave `StateUpdated` events, Q4-23).
    bridge.trigger_interrupt();
    let saw_interrupt = tokio::time::timeout(Duration::from_secs(2), async {
        while let Ok(ev) = bridge.event_rx.recv().await {
            if ev == BridgeUiEvent::Interrupted {
                return true;
            }
        }
        false
    })
    .await
    .expect("Timeout waiting for interrupt event");
    assert!(saw_interrupt);

    // Clean shutdown: the bridge thread exits and drops its command receiver.
    assert!(bridge.shutdown_and_join(Duration::from_secs(2)));
    assert!(bridge.command_tx.is_closed());
}

#[test]
fn test_topbar_lockup_asset_and_connection_tones() {
    use crate::controls::{ORIONXN_LOCKUP_HORIZONTAL_DARK_SVG, connection_tone};
    use orion_protocol::voice::ConnectionStatus;
    use orion_theme::OrionTheme;

    // 1. Verify lockup SVG is embedded from kit
    assert!(!ORIONXN_LOCKUP_HORIZONTAL_DARK_SVG.is_empty());
    let svg_str = std::str::from_utf8(ORIONXN_LOCKUP_HORIZONTAL_DARK_SVG).expect("valid utf8 svg");
    assert!(svg_str.contains("<title>OrionXn logo</title>"));

    // 2. Verify connection tone helper maps to brand status colors
    let theme = OrionTheme::new();
    assert_eq!(
        connection_tone(&ConnectionStatus::Connected, &theme),
        theme.brand.ok
    );
    assert_eq!(
        connection_tone(&ConnectionStatus::Connecting, &theme),
        theme.brand.warn
    );
    assert_eq!(
        connection_tone(&ConnectionStatus::Reconnecting, &theme),
        theme.brand.warn
    );
    assert_eq!(
        connection_tone(
            &ConnectionStatus::Failed {
                error: "err".into()
            },
            &theme
        ),
        theme.brand.bad
    );
    assert_eq!(
        connection_tone(&ConnectionStatus::Disconnected, &theme),
        theme.brand.muted
    );
}

#[test]
fn test_hud_root_has_no_gaps_and_uses_brand_palette() {
    use orion_theme::{Color, OrionTheme};

    let theme = OrionTheme::new();
    // 1. Verify exact brand colors for canvas, cell, and line
    assert_eq!(
        theme.canvas(),
        Color::from_hex(0x020202).to_gpui_hsla(),
        "Root canvas must be #020202"
    );
    assert_eq!(
        theme.cell(),
        Color::from_hex(0x0A0A0A).to_gpui_hsla(),
        "Panel cell must be #0A0A0A"
    );
    assert_eq!(
        theme.line(),
        Color::from_hex(0x2A2A2A).to_gpui_hsla(),
        "Divider line must be #2A2A2A"
    );

    // 2. Ensure no outer 16px padding or 16px gaps remain in the main HUD work area
    let app_source = include_str!("app.rs");
    assert!(
        !app_source.contains(".p(px(16.0))"),
        "Main work area must not have 16px padding gutters"
    );
    assert!(
        !app_source.contains(".gap(px(16.0))"),
        "Main work area must not have 16px panel gaps"
    );
    assert!(
        app_source.contains(".bg(theme.canvas())"),
        "Root container must use theme.canvas() (#020202)"
    );
    assert!(
        app_source.contains(".border_color(theme.line())"),
        "Dividers must use theme.line() (#2A2A2A)"
    );
}

#[test]
fn gateway_badge_strips_path_and_secrets() {
    use crate::topbar_model::format_gateway_badge;

    let sanitized = format_gateway_badge("ws://user:s3cr3t@127.0.0.1:8765/ws/voice?token=abc123")
        .expect("valid ws url");
    assert_eq!(sanitized, "ws://127.0.0.1:8765");
    assert!(!sanitized.contains("s3cr3t"));
    assert!(!sanitized.contains("abc123"));
    assert!(!sanitized.contains("/ws"));

    assert_eq!(
        format_gateway_badge("ws://127.0.0.1:8765/ws/voice").as_deref(),
        Some("ws://127.0.0.1:8765")
    );
    assert_eq!(
        format_gateway_badge("wss://gateway.orionxn.com:9443/voice?x=1").as_deref(),
        Some("wss://gateway.orionxn.com:9443")
    );
    assert_eq!(format_gateway_badge("   "), None);
    assert_eq!(format_gateway_badge("not-a-url"), None);
}

#[test]
fn mic_segment_active_for_each_mode() {
    use crate::topbar_model::mic_segments;

    for mode in [
        ListeningMode::Continuous,
        ListeningMode::PushToTalk,
        ListeningMode::Muted,
    ] {
        let segs = mic_segments(mode);
        assert_eq!(segs.len(), 3);
        let active: Vec<_> = segs.iter().filter(|s| s.active).collect();
        assert_eq!(active.len(), 1);
        assert_eq!(active[0].mode, mode);
    }
}

#[test]
fn topbar_ptt_kbd_label_localizes_space() {
    use crate::topbar_model::format_ptt_kbd_label;
    use orion_config::i18n::I18n;

    assert_eq!(format_ptt_kbd_label("Space", &I18n::es()), "Espacio");
    assert_eq!(format_ptt_kbd_label("space", &I18n::en()), "Space");
    assert_eq!(format_ptt_kbd_label("F12", &I18n::es()), "F12");
}

#[test]
fn hud_layout_v2_exact_dimensions_at_1440x900() {
    use crate::layout::hud_layout_v2;

    let l = hud_layout_v2(1440.0, 900.0);
    assert_eq!(l.topbar_h, 52.0);
    assert_eq!(l.footer_h, 30.0);
    assert_eq!(l.left_w, 1000.0);
    assert_eq!(l.right_w, 440.0);
    assert_eq!(l.voice_h, 268.0);
    assert_eq!(l.telemetry_h, 196.0);
    assert_eq!(l.bottom_h, 354.0);
    assert_eq!(l.transcript_w, 700.0);
    assert_eq!(l.mood_w, 300.0);
}

#[test]
fn layout_degrades_without_overlap_at_1100x700() {
    use crate::layout::hud_layout_v2;

    let l = hud_layout_v2(1100.0, 700.0);
    assert!(l.left_w > 0.0 && l.right_w > 0.0);
    assert!((l.left_w + l.right_w - 1100.0).abs() < 1e-2);
    assert!(l.voice_h > 0.0 && l.telemetry_h > 0.0 && l.bottom_h > 0.0);
    assert!(
        (l.topbar_h + l.voice_h + l.telemetry_h + l.bottom_h + l.footer_h - 700.0).abs() < 1e-2
    );
    assert!(l.transcript_w > 0.0 && l.mood_w > 0.0);
    assert!((l.transcript_w + l.mood_w - l.left_w).abs() < 1e-2);

    // Extreme tiny viewport still never produces negative dimensions
    let tiny = hud_layout_v2(320.0, 240.0);
    assert!(tiny.left_w >= 0.0 && tiny.right_w >= 0.0 && tiny.bottom_h >= 0.0);
}

#[test]
fn esc_denies_when_approval_visible_and_enter_never_approves() {
    use crate::hotkeys::{HotkeyAction, map_key_down_with_approval};
    use gpui::Modifiers;

    let mods = Modifiers::default();
    assert_eq!(
        map_key_down_with_approval("escape", &mods, false, ListeningMode::Continuous, true),
        Some(HotkeyAction::DenyPendingApproval)
    );
    assert_eq!(
        map_key_down_with_approval("escape", &mods, false, ListeningMode::Continuous, false),
        Some(HotkeyAction::Interrupt)
    );
    // Enter MUST NEVER approve or trigger any OS approval action
    assert_eq!(
        map_key_down_with_approval("enter", &mods, false, ListeningMode::Continuous, true),
        None
    );
    assert_eq!(
        map_key_down_with_approval("return", &mods, false, ListeningMode::Continuous, true),
        None
    );
}

#[test]
fn os_control_mode_fail_closed() {
    use crate::footer::{OsControlMode, resolve_os_control_mode};

    assert_eq!(
        resolve_os_control_mode(true, false, true),
        OsControlMode::DryRun
    );
    assert_eq!(
        resolve_os_control_mode(false, true, true),
        OsControlMode::DryRun
    );
    assert_eq!(
        resolve_os_control_mode(false, false, false),
        OsControlMode::DryRun
    );
    assert_eq!(
        resolve_os_control_mode(false, false, true),
        OsControlMode::Live
    );
}

#[test]
fn format_session_duration_formats_seconds_minutes_hours() {
    use crate::footer::format_session_duration;
    assert_eq!(format_session_duration(Duration::from_secs(0)), "0 min");
    assert_eq!(format_session_duration(Duration::from_secs(45)), "0 min");
    assert_eq!(
        format_session_duration(Duration::from_secs(60 * 14)),
        "14 min"
    );
    assert_eq!(
        format_session_duration(Duration::from_secs(2 * 3600 + 14 * 60)),
        "2 h 14 min"
    );
}

#[test]
fn footer_never_hides_dry_run() {
    use crate::footer::{OsControlMode, os_control_status_label};
    use orion_config::i18n::I18n;

    let es = os_control_status_label(OsControlMode::DryRun, &I18n::es());
    assert!(es.contains("dry-run") && es.contains("simulación"));

    let en = os_control_status_label(OsControlMode::DryRun, &I18n::en());
    assert!(en.contains("dry-run") && en.contains("simulation"));
}

#[test]
fn r3_esc_denies_only_when_drawer_open() {
    use crate::app::has_visible_pending_approval;
    use crate::hotkeys::{HotkeyAction, map_key_down_with_approval};
    use gpui::Modifiers;

    let mods = Modifiers::default();
    // Drawer closed with a queued pending action: Esc must interrupt, NOT deny hidden approval.
    let visible_closed = has_visible_pending_approval(false, true);
    assert!(!visible_closed);
    assert_eq!(
        map_key_down_with_approval(
            "escape",
            &mods,
            false,
            ListeningMode::Continuous,
            visible_closed
        ),
        Some(HotkeyAction::Interrupt)
    );

    // Drawer open with pending action: Esc routes to DenyPendingApproval.
    let visible_open = has_visible_pending_approval(true, true);
    assert!(visible_open);
    assert_eq!(
        map_key_down_with_approval(
            "escape",
            &mods,
            false,
            ListeningMode::Continuous,
            visible_open
        ),
        Some(HotkeyAction::DenyPendingApproval)
    );
}

#[test]
fn r3_controls_lockup_image_is_cached_and_props_clean() {
    use crate::controls::{ControlBarProps, cached_lockup_image};
    use orion_config::i18n::I18n;
    use orion_theme::OrionTheme;

    let a = cached_lockup_image();
    let b = cached_lockup_image();
    assert!(
        std::sync::Arc::ptr_eq(&a, &b),
        "Lockup SVG Image must be cached in OnceLock across frames"
    );

    let i18n = I18n::es();
    let theme = OrionTheme::new();
    let status = ConnectionStatus::Connected;
    let _props = ControlBarProps {
        connection_status: &status,
        voice_gateway_url: "ws://127.0.0.1:8765/ws/voice",
        listening_mode: ListeningMode::Continuous,
        ptt_active: false,
        ptt_key: "Space",
        voice_name: "Fenrir",
        is_settings_open: false,
        i18n: &i18n,
        theme: &theme,
    };
}

#[test]
fn s18_hotkeys_toggle_settings_and_custom_ptt_bind() {
    use crate::hotkeys::{
        HotkeyAction, map_key_down_full, map_key_down_with_approval, releases_ptt_on_key_up_for,
    };
    use gpui::Modifiers;

    let none = Modifiers::default();
    let ctrl = Modifiers {
        control: true,
        ..Default::default()
    };

    assert_eq!(
        map_key_down_with_approval("s", &none, false, ListeningMode::Continuous, false),
        Some(HotkeyAction::ToggleSettings)
    );
    assert_eq!(
        map_key_down_with_approval(",", &ctrl, false, ListeningMode::Continuous, false),
        Some(HotkeyAction::ToggleSettings)
    );
    // Auto-repeat ignored
    assert_eq!(
        map_key_down_with_approval(",", &ctrl, true, ListeningMode::Continuous, false),
        None
    );
    // Custom PTT key binding
    assert_eq!(
        map_key_down_full("f9", &none, false, ListeningMode::PushToTalk, false, "F9"),
        Some(HotkeyAction::PttPress)
    );
    assert!(releases_ptt_on_key_up_for("f9", true, "F9"));
    assert!(!releases_ptt_on_key_up_for("space", true, "F9"));
}

#[test]
fn s18_controls_lockup_image_cached_per_theme_mode() {
    use crate::controls::cached_lockup_image_for_mode;
    use orion_config::ThemeMode;

    let dark1 = cached_lockup_image_for_mode(ThemeMode::Dark);
    let dark2 = cached_lockup_image_for_mode(ThemeMode::Dark);
    let light1 = cached_lockup_image_for_mode(ThemeMode::Light);
    let light2 = cached_lockup_image_for_mode(ThemeMode::Light);

    assert_eq!(dark1.format, gpui::ImageFormat::Svg);
    assert_eq!(light1.format, gpui::ImageFormat::Svg);
    assert_eq!(
        dark1.bytes.as_slice(),
        orion_theme::lockup_horizontal_svg_for_mode(ThemeMode::Dark)
    );
    assert_eq!(
        light1.bytes.as_slice(),
        orion_theme::lockup_horizontal_svg_for_mode(ThemeMode::Light)
    );
    assert!(std::sync::Arc::ptr_eq(&dark1, &dark2));
    assert!(std::sync::Arc::ptr_eq(&light1, &light2));
    assert!(!std::sync::Arc::ptr_eq(&dark1, &light1));
}

#[test]
fn s18_settings_panel_state_loadout_validation_and_atomic_save() {
    use crate::settings_panel::{
        SettingsPanelState, approval_coexists_with_settings, resolve_escape_action_with_settings,
    };
    use orion_config::{OperatorLoadout, ThemeMode};

    // Approval card ALWAYS takes priority above SettingsPanel
    assert!(approval_coexists_with_settings(true, true));
    assert_eq!(
        resolve_escape_action_with_settings(true, true),
        crate::settings_panel::EscapeWithSettings::DenyPendingApproval
    );
    assert_eq!(
        resolve_escape_action_with_settings(false, true),
        crate::settings_panel::EscapeWithSettings::CloseSettings
    );

    let mut cfg = DesktopConfig {
        auth_token: Some(["secret", "never", "saved"].join("-")),
        ..Default::default()
    };
    let mut state = SettingsPanelState::default();
    assert!(state.add_process_checked(&mut cfg, "*.exe").is_err());
    assert!(
        state
            .add_process_checked(&mut cfg, "C:\\Windows\\cmd.exe")
            .is_err()
    );
    assert!(cfg.allowed_write_processes.is_empty());

    assert!(state.add_process_checked(&mut cfg, "Notepad.EXE").is_ok());
    assert_eq!(cfg.allowed_write_processes, vec!["notepad.exe"]);

    OperatorLoadout::Coding.apply_to(&mut cfg);
    assert_eq!(cfg.theme_mode, ThemeMode::Light);

    let tmp_path = std::env::temp_dir().join(format!(
        "orion_s18_settings_test_{}.toml",
        std::process::id()
    ));
    cfg.save_atomic(&tmp_path).expect("save atomic");
    let raw = std::fs::read_to_string(&tmp_path).expect("read saved settings");
    let _ = std::fs::remove_file(&tmp_path);
    assert!(raw.contains("theme_mode = \"light\""));
    assert!(!raw.contains("auth_token"));
    assert!(!raw.contains("secret-never-saved"));
}

#[test]
fn w4_2_settings_approval_dismissal_removes_token_and_rearms_next_gate() {
    use crate::app::dismiss_settings_pending_approval;
    use orion_protocol::os::OsActionRequest;
    use orion_state::{ApprovalArmGate, PendingOsAction};
    use std::time::Instant;

    let tok1 = format!("{}-w42-first", "CONFIRM");
    let tok2 = format!("{}-w42-second", "CONFIRM");

    let mut pending = vec![
        PendingOsAction::new(
            tok1.clone(),
            OsActionRequest::FocusWindow {
                hwnd: None,
                title: Some("First".into()),
            },
            "Focus first",
            1000.0,
        ),
        PendingOsAction::new(
            tok2.clone(),
            OsActionRequest::FocusWindow {
                hwnd: None,
                title: Some("Second".into()),
            },
            "Focus second",
            1001.0,
        ),
    ];

    let t0 = Instant::now();
    let mut gate = Some((tok1.clone(), ApprovalArmGate::new(t0)));
    let t_resolve = t0 + Duration::from_millis(1_000);
    assert!(gate.as_ref().unwrap().1.is_armed_at(t_resolve));

    // Resolving front card removes tok1 immediately and rearms fresh 600ms gate for tok2
    dismiss_settings_pending_approval(&mut pending, &mut gate, &tok1, t_resolve);
    assert_eq!(pending.len(), 1);
    assert_eq!(pending[0].confirmation_token, tok2);
    let (next_tok, next_gate) = gate.expect("promoted card must have fresh arm gate");
    assert_eq!(next_tok, tok2);
    assert!(
        !next_gate.is_armed_at(t_resolve + Duration::from_millis(100)),
        "promoted card must NOT be armed before 600ms elapse"
    );
    assert!(
        next_gate.is_armed_at(t_resolve + Duration::from_millis(650)),
        "promoted card must arm after 600ms"
    );

    // Resolving last card clears both list and gate
    let mut gate_opt = Some((next_tok, next_gate));
    dismiss_settings_pending_approval(
        &mut pending,
        &mut gate_opt,
        &tok2,
        t_resolve + Duration::from_millis(700),
    );
    assert!(pending.is_empty());
    assert!(gate_opt.is_none());
}

#[test]
fn s23_close_behavior_fail_safe_and_background_matrix() {
    use crate::tray::{CloseBehavior, resolve_window_close_behavior};

    // Only hides to background when run_in_background && !quit_requested && tray_available
    assert_eq!(
        resolve_window_close_behavior(true, false, true),
        CloseBehavior::HideToBackground
    );
    // Fail-safe: tray unavailable ALWAYS quits so user is never trapped with invisible window
    assert_eq!(
        resolve_window_close_behavior(true, false, false),
        CloseBehavior::QuitApplication
    );
    // Explicit quit ALWAYS quits
    assert_eq!(
        resolve_window_close_behavior(true, true, true),
        CloseBehavior::QuitApplication
    );
    // Background disabled ALWAYS quits
    assert_eq!(
        resolve_window_close_behavior(false, false, true),
        CloseBehavior::QuitApplication
    );
}

#[test]
fn s23_cli_start_minimized_and_no_background_flags() {
    let args = CliArgs::try_parse_from(["orion-app", "--start-minimized", "--no-background"])
        .expect("parse S23 CLI flags");
    assert!(args.start_minimized);
    assert!(args.no_background);

    let mut cfg = DesktopConfig::default();
    assert!(cfg.run_in_background);
    args.apply_to_config(&mut cfg);
    assert!(!cfg.run_in_background);
}

#[test]
fn s23_hotkey_ctrl_q_maps_to_quit_app() {
    use crate::hotkeys::{HotkeyAction, map_key_down_with_approval};
    use gpui::Modifiers;

    let ctrl = Modifiers {
        control: true,
        ..Default::default()
    };
    let ctrl_shift = Modifiers {
        control: true,
        shift: true,
        ..Default::default()
    };
    let none = Modifiers::default();

    assert_eq!(
        map_key_down_with_approval("q", &ctrl, false, ListeningMode::Continuous, false),
        Some(HotkeyAction::QuitApp)
    );
    assert_eq!(
        map_key_down_with_approval("q", &ctrl, true, ListeningMode::Continuous, false),
        None
    );
    assert_eq!(
        map_key_down_with_approval("q", &none, false, ListeningMode::Continuous, false),
        None
    );
    assert_eq!(
        map_key_down_with_approval("q", &ctrl_shift, false, ListeningMode::Continuous, false),
        None
    );
}

#[test]
fn s23_orion_icon_rgba_generator_produces_brand_pixels() {
    use crate::tray::generate_orion_icon_rgba;

    let px32 = generate_orion_icon_rgba(32);
    assert_eq!(px32.len(), 32 * 32 * 4);
    let px16 = generate_orion_icon_rgba(16);
    assert_eq!(px16.len(), 16 * 16 * 4);

    let master = image::load_from_memory(include_bytes!(
        "../../../docs/brand/kit/pinwheel/favicon-16.png"
    ))
    .unwrap()
    .into_rgba8();
    assert!(
        px16 == master.into_raw(),
        "tray must match the official small icon"
    );
}

#[test]
fn s24b_tray_message_loop_exits_on_zero_and_negative_error() {
    assert!(crate::tray::should_continue_message_loop(1));
    assert!(!crate::tray::should_continue_message_loop(0));
    assert!(!crate::tray::should_continue_message_loop(-1));
}

#[test]
fn s24b_initial_tray_hide_is_fail_safe_when_tray_unavailable() {
    assert!(!crate::tray::resolve_initial_tray_hide(true, false));
    assert!(crate::tray::resolve_initial_tray_hide(true, true));
    assert!(!crate::tray::resolve_initial_tray_hide(false, true));
    assert!(!crate::tray::resolve_initial_tray_hide(false, false));
}

#[test]
fn s24b_restore_from_tray_clears_hidden_flag() {
    let mut hidden = true;
    assert!(crate::app::apply_tray_restore_state(&mut hidden));
    assert!(!hidden);

    assert!(!crate::app::apply_tray_restore_state(&mut hidden));
    assert!(!hidden);
}

#[test]
fn s24c_peak_power_tone_reflects_psu_cap_severity() {
    use orion_theme::OrionTheme;

    let theme = OrionTheme::new();
    assert_eq!(
        crate::settings_panel::peak_power_tone(0.0, 270.0, &theme),
        theme.muted()
    );
    assert_eq!(
        crate::settings_panel::peak_power_tone(180.0, 270.0, &theme),
        theme.ok()
    );
    assert_eq!(
        crate::settings_panel::peak_power_tone(270.0, 270.0, &theme),
        theme.ok()
    );
    assert_eq!(
        crate::settings_panel::peak_power_tone(270.5, 270.0, &theme),
        theme.bad()
    );
}

#[test]
fn s24c_disconnected_audio_device_detection() {
    assert!(!crate::settings_panel::is_selected_device_disconnected(
        None,
        &["Mic A"]
    ));
    assert!(!crate::settings_panel::is_selected_device_disconnected(
        Some("Mic A"),
        &["Mic A", "Mic B"]
    ));
    assert!(crate::settings_panel::is_selected_device_disconnected(
        Some("USB Mic"),
        &["Mic A", "Mic B"]
    ));
    assert!(!crate::settings_panel::is_selected_device_disconnected(
        Some("   "),
        &["Mic A"]
    ));
}

#[test]
fn s24c_ptt_capture_handles_ctrl_q_modifiers_escape_and_reserved_keys() {
    use crate::app::{PttCaptureDecision, resolve_ptt_capture_key};

    assert_eq!(
        resolve_ptt_capture_key("v", false, false, true),
        PttCaptureDecision::Ignore
    );
    assert_eq!(
        resolve_ptt_capture_key("q", true, true, false),
        PttCaptureDecision::QuitRequested
    );
    assert_eq!(
        resolve_ptt_capture_key("v", true, true, false),
        PttCaptureDecision::Ignore
    );
    assert_eq!(
        resolve_ptt_capture_key("escape", false, false, false),
        PttCaptureDecision::Cancel
    );
    assert!(matches!(
        resolve_ptt_capture_key("m", false, false, false),
        PttCaptureDecision::Invalid(_)
    ));
    assert_eq!(
        resolve_ptt_capture_key("v", false, false, false),
        PttCaptureDecision::Bind("v".to_string())
    );
}
