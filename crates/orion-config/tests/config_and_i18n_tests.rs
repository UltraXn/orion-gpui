use orion_config::{
    ConfigValidationError, ConnectionStateKind, DEFAULT_GPU_PSU_CAP_W,
    DEFAULT_HUD_POLL_INTERVAL_MS, DEFAULT_MIC_MODE, DEFAULT_ORION_API_URL, DEFAULT_PTT_KEY,
    DEFAULT_VOICE_GATEWAY_URL, DEFAULT_VOICE_NAME, DesktopConfig, I18n, I18nKey, Locale,
    MAX_HUD_POLL_INTERVAL_MS, MAX_SAFE_GPU_PSU_CAP_W, MIN_HUD_POLL_INTERVAL_MS,
    MIN_SAFE_GPU_PSU_CAP_W, MicModeKind, MoodKind, SecretToken, validate_api_url,
    validate_gpu_psu_cap, validate_hud_poll_interval, validate_voice_gateway_url,
};
use std::collections::HashMap;

#[test]
fn test_default_config_values() {
    let config = DesktopConfig::default();
    assert_eq!(config.voice_gateway_url, DEFAULT_VOICE_GATEWAY_URL);
    assert_eq!(config.api_url, DEFAULT_ORION_API_URL);
    assert_eq!(config.api_url, "http://127.0.0.1:5050");
    assert_eq!(config.auth_token, None);
    assert_eq!(config.gpu_psu_cap_w, DEFAULT_GPU_PSU_CAP_W);
    assert_eq!(config.hud_poll_interval_ms, DEFAULT_HUD_POLL_INTERVAL_MS);
    assert_eq!(config.hud_poll_interval_ms, 2500);
    assert_eq!(config.mic_mode, DEFAULT_MIC_MODE);
    assert_eq!(config.mic_mode, MicModeKind::Continuous);
    assert_eq!(config.audio_device, None);
    assert_eq!(config.audio_output_device, None);
    assert_eq!(config.voice_name, DEFAULT_VOICE_NAME);
    assert_eq!(config.locale, Locale::Es);
    assert_eq!(config.ptt_key, DEFAULT_PTT_KEY);
    assert!(!config.has_auth_token());
    assert_eq!(config.raw_auth_token(), None);
    assert_eq!(config.bearer_auth_header(), None);
    assert!(config.is_valid());
    assert!(config.validate().is_ok());
}

#[test]
fn test_secret_redaction_in_debug() {
    let secret = "fake_deadman_token_xyz_98765";
    let config = DesktopConfig::default().with_auth_token(secret);

    // 1. Verify DesktopConfig Debug output
    let debug_output = format!("{:?}", config);
    assert!(
        !debug_output.contains(secret),
        "Secret token leaked in DesktopConfig Debug format!"
    );
    assert!(
        debug_output.contains("[REDACTED]"),
        "DesktopConfig Debug did not contain [REDACTED] placeholder"
    );

    // 2. Verify SecretToken wrapper Debug and Display
    let secret_wrapper = SecretToken::new(secret);
    let secret_debug = format!("{:?}", secret_wrapper);
    let secret_display = format!("{}", secret_wrapper);

    assert!(
        !secret_debug.contains(secret),
        "Secret leaked in SecretToken Debug format!"
    );
    assert!(
        !secret_display.contains(secret),
        "Secret leaked in SecretToken Display format!"
    );
    assert_eq!(secret_debug, "\"[REDACTED]\"");
    assert_eq!(secret_display, "[REDACTED]");

    // 3. Explicit exposure works only when deliberately requested
    assert_eq!(secret_wrapper.expose_secret(), secret);
    assert_eq!(config.raw_auth_token(), Some(secret));
    assert_eq!(
        config.bearer_auth_header(),
        Some(format!("Bearer {}", secret))
    );
}

#[test]
fn test_debug_with_no_token() {
    let config = DesktopConfig::default();
    let debug_output = format!("{:?}", config);
    assert!(debug_output.contains("auth_token: None"));
}

#[test]
fn test_env_lookup_override_all_fields() {
    let mut map = HashMap::new();
    map.insert(
        "VOICE_GATEWAY_URL".to_string(),
        "ws://192.168.1.100:9999/custom_voice".to_string(),
    );
    map.insert(
        "ORION_API_URL".to_string(),
        "https://api.orionxn.com:5050".to_string(),
    );
    map.insert(
        "DEADMAN_SECRET_KEY".to_string(),
        "fake_active_secret_key_123".to_string(),
    );
    map.insert("ORION_GPU_PSU_CAP_W".to_string(), "290.0".to_string());
    map.insert("ORION_HUD_POLL_INTERVAL_MS".to_string(), "1500".to_string());
    map.insert("ORION_MIC_MODE".to_string(), "push_to_talk".to_string());
    map.insert(
        "ORION_AUDIO_DEVICE".to_string(),
        "Studio Mic USB".to_string(),
    );
    map.insert(
        "ORION_AUDIO_OUTPUT_DEVICE".to_string(),
        "DAC Headphones".to_string(),
    );
    map.insert("ORION_VOICE_NAME".to_string(), "Puck".to_string());
    map.insert("ORION_LOCALE".to_string(), "en".to_string());
    map.insert("ORION_PTT_KEY".to_string(), "KeyV".to_string());

    let config = DesktopConfig::from_lookup(|k| map.get(k).cloned());

    assert_eq!(
        config.voice_gateway_url,
        "ws://192.168.1.100:9999/custom_voice"
    );
    assert_eq!(config.api_url, "https://api.orionxn.com:5050");
    assert_eq!(
        config.auth_token,
        Some("fake_active_secret_key_123".to_string())
    );
    assert_eq!(config.gpu_psu_cap_w, 290.0);
    assert_eq!(config.hud_poll_interval_ms, 1500);
    assert_eq!(config.mic_mode, MicModeKind::PushToTalk);
    assert_eq!(config.audio_device, Some("Studio Mic USB".to_string()));
    assert_eq!(
        config.audio_output_device,
        Some("DAC Headphones".to_string())
    );
    assert_eq!(config.voice_name, "Puck");
    assert_eq!(config.locale, Locale::En);
    assert_eq!(config.ptt_key, "KeyV");
    assert!(config.is_valid());
}

#[test]
fn test_env_fallback_keys() {
    // 1. Fallback from DEADMAN_SECRET_KEY to ORION_SECRET_KEY
    let mut map = HashMap::new();
    map.insert(
        "ORION_SECRET_KEY".to_string(),
        "fake_fallback_secret_456".to_string(),
    );
    map.insert("GEMINI_LIVE_VOICE".to_string(), "Aoede".to_string());
    map.insert("HUD_POLL_INTERVAL_MS".to_string(), "3000".to_string());
    map.insert("MIC_MODE".to_string(), "muted".to_string());
    map.insert(
        "ORION_AUDIO_INPUT_DEVICE".to_string(),
        "Secondary Mic".to_string(),
    );

    let config = DesktopConfig::from_lookup(|k| map.get(k).cloned());
    assert_eq!(
        config.auth_token,
        Some("fake_fallback_secret_456".to_string())
    );
    assert_eq!(config.voice_name, "Aoede");
    assert_eq!(config.hud_poll_interval_ms, 3000);
    assert_eq!(config.mic_mode, MicModeKind::Muted);
    assert_eq!(config.audio_device, Some("Secondary Mic".to_string()));

    // 2. Whitespace-only secret is treated as None
    let mut blank_map = HashMap::new();
    blank_map.insert("DEADMAN_SECRET_KEY".to_string(), "   ".to_string());
    let blank_config = DesktopConfig::from_lookup(|k| blank_map.get(k).cloned());
    assert_eq!(blank_config.auth_token, None);

    // 3. Invalid wattage falls back to DEFAULT_GPU_PSU_CAP_W
    let mut invalid_psu = HashMap::new();
    invalid_psu.insert("ORION_GPU_PSU_CAP_W".to_string(), "-50.0".to_string());
    let psu_config = DesktopConfig::from_lookup(|k| invalid_psu.get(k).cloned());
    assert_eq!(psu_config.gpu_psu_cap_w, DEFAULT_GPU_PSU_CAP_W);

    // 4. Out of bounds poll interval falls back to default
    let mut invalid_interval = HashMap::new();
    invalid_interval.insert("ORION_HUD_POLL_INTERVAL_MS".to_string(), "10".to_string());
    let interval_config = DesktopConfig::from_lookup(|k| invalid_interval.get(k).cloned());
    assert_eq!(
        interval_config.hud_poll_interval_ms,
        DEFAULT_HUD_POLL_INTERVAL_MS
    );
}

#[test]
fn test_builder_pattern() {
    let config = DesktopConfig::default()
        .with_voice_gateway_url("ws://test:8765/ws")
        .with_api_url("http://test:5050")
        .with_auth_token("fake_my_token")
        .with_gpu_psu_cap_w(260.0)
        .with_hud_poll_interval_ms(1200)
        .with_mic_mode(MicModeKind::Muted)
        .with_audio_device("USB Mic")
        .with_audio_output_device("USB Headset")
        .with_voice_name("Charon")
        .with_locale(Locale::En)
        .with_ptt_key("F12");

    assert_eq!(config.voice_gateway_url, "ws://test:8765/ws");
    assert_eq!(config.api_url, "http://test:5050");
    assert_eq!(config.auth_token, Some("fake_my_token".to_string()));
    assert_eq!(config.gpu_psu_cap_w, 260.0);
    assert_eq!(config.hud_poll_interval_ms, 1200);
    assert_eq!(config.mic_mode, MicModeKind::Muted);
    assert_eq!(config.audio_device, Some("USB Mic".to_string()));
    assert_eq!(config.audio_output_device, Some("USB Headset".to_string()));
    assert_eq!(config.voice_name, "Charon");
    assert_eq!(config.locale, Locale::En);
    assert_eq!(config.ptt_key, "F12");
    assert!(config.is_valid());

    let cleared = config
        .without_auth_token()
        .without_audio_device()
        .without_audio_output_device();
    assert_eq!(cleared.auth_token, None);
    assert_eq!(cleared.audio_device, None);
    assert_eq!(cleared.audio_output_device, None);
}

#[test]
fn test_url_and_range_validation() {
    // 1. Valid URLs
    assert!(validate_voice_gateway_url("ws://127.0.0.1:8765/ws/voice").is_ok());
    assert!(validate_voice_gateway_url("wss://gateway.orionxn.com/ws").is_ok());
    assert!(validate_api_url("http://127.0.0.1:5050").is_ok());
    assert!(validate_api_url("https://api.orionxn.com:5050/api").is_ok());

    // 2. Invalid voice gateway URLs
    assert!(matches!(
        validate_voice_gateway_url("http://127.0.0.1:8765"),
        Err(ConfigValidationError::InvalidVoiceGatewayUrl(_))
    ));
    assert!(matches!(
        validate_voice_gateway_url("ws://"),
        Err(ConfigValidationError::InvalidVoiceGatewayUrl(_))
    ));
    assert!(matches!(
        validate_voice_gateway_url("   "),
        Err(ConfigValidationError::InvalidVoiceGatewayUrl(_))
    ));
    assert!(matches!(
        validate_voice_gateway_url("ws://127.0.0.1:99999"),
        Err(ConfigValidationError::InvalidVoiceGatewayUrl(_))
    ));

    // 3. Invalid API URLs
    assert!(matches!(
        validate_api_url("ws://127.0.0.1:5050"),
        Err(ConfigValidationError::InvalidApiUrl(_))
    ));
    assert!(matches!(
        validate_api_url("http://"),
        Err(ConfigValidationError::InvalidApiUrl(_))
    ));
    assert!(matches!(
        validate_api_url(""),
        Err(ConfigValidationError::InvalidApiUrl(_))
    ));

    // 4. GPU PSU range validation
    assert!(validate_gpu_psu_cap(DEFAULT_GPU_PSU_CAP_W).is_ok());
    assert!(validate_gpu_psu_cap(MIN_SAFE_GPU_PSU_CAP_W).is_ok());
    assert!(validate_gpu_psu_cap(MAX_SAFE_GPU_PSU_CAP_W).is_ok());
    assert!(matches!(
        validate_gpu_psu_cap(20.0),
        Err(ConfigValidationError::InvalidGpuPsuCap(_))
    ));
    assert!(matches!(
        validate_gpu_psu_cap(1500.0),
        Err(ConfigValidationError::InvalidGpuPsuCap(_))
    ));
    assert!(matches!(
        validate_gpu_psu_cap(f32::NAN),
        Err(ConfigValidationError::InvalidGpuPsuCap(_))
    ));

    // 5. HUD poll interval validation
    assert!(validate_hud_poll_interval(DEFAULT_HUD_POLL_INTERVAL_MS).is_ok());
    assert!(validate_hud_poll_interval(MIN_HUD_POLL_INTERVAL_MS).is_ok());
    assert!(validate_hud_poll_interval(MAX_HUD_POLL_INTERVAL_MS).is_ok());
    assert!(matches!(
        validate_hud_poll_interval(10),
        Err(ConfigValidationError::InvalidHudPollInterval(_))
    ));
    assert!(matches!(
        validate_hud_poll_interval(100_000),
        Err(ConfigValidationError::InvalidHudPollInterval(_))
    ));

    // 6. Comprehensive DesktopConfig::validate
    let valid_config = DesktopConfig::default();
    assert!(valid_config.validate().is_ok());

    let invalid_config = DesktopConfig::default().with_voice_gateway_url("ftp://invalid");
    assert!(matches!(
        invalid_config.validate(),
        Err(ConfigValidationError::InvalidVoiceGatewayUrl(_))
    ));
}

#[test]
fn test_locale_operations() {
    assert_eq!(Locale::Es.as_str(), "es");
    assert_eq!(Locale::En.as_str(), "en");
    assert_eq!(Locale::Es.display_name(), "Español");
    assert_eq!(Locale::En.display_name(), "English");

    assert_eq!(Locale::Es.toggle(), Locale::En);
    assert_eq!(Locale::En.toggle(), Locale::Es);

    assert_eq!(Locale::from_str_loose("es"), Locale::Es);
    assert_eq!(Locale::from_str_loose("ES"), Locale::Es);
    assert_eq!(Locale::from_str_loose("es-CL"), Locale::Es);
    assert_eq!(Locale::from_str_loose("spanish"), Locale::Es);

    assert_eq!(Locale::from_str_loose("en"), Locale::En);
    assert_eq!(Locale::from_str_loose("EN"), Locale::En);
    assert_eq!(Locale::from_str_loose("en-US"), Locale::En);
    assert_eq!(Locale::from_str_loose("en_GB"), Locale::En);
    assert_eq!(Locale::from_str_loose("english"), Locale::En);

    assert_eq!(Locale::from_str_loose("other"), Locale::Es);
}

#[test]
fn test_exhaustive_i18n_symmetric_parity() {
    let all_keys = I18nKey::all();
    assert!(!all_keys.is_empty(), "I18nKey catalog must not be empty");

    for key in all_keys {
        let es = key.lookup(Locale::Es);
        let en = key.lookup(Locale::En);

        // 1. Both translations must be non-empty (fails if key missing in one language)
        assert!(
            !es.trim().is_empty(),
            "Empty Spanish translation for key {:?}",
            key
        );
        assert!(
            !en.trim().is_empty(),
            "Empty English translation for key {:?}",
            key
        );

        // 2. Translations must NOT be identical (proves genuine translation, zero Spanglish rule)
        // Except for universal brand name tokens: WindowTitle, HudBrand, ConsoleOrionLabel, ApprovalSourceDiscord
        if matches!(
            key,
            I18nKey::WindowTitle | I18nKey::HudBrand | I18nKey::ConsoleOrionLabel
        ) {
            assert_eq!(es, "OrionXn");
            assert_eq!(en, "OrionXn");
            continue;
        }

        if matches!(key, I18nKey::ApprovalSourceDiscord) {
            assert_eq!(es, "DISCORD");
            assert_eq!(en, "DISCORD");
            continue;
        }

        assert_ne!(
            es, en,
            "Key {:?} has identical ES and EN strings ('{}'). Zero Spanglish rule requires distinct translations!",
            key, es
        );
    }
}

#[test]
fn test_asymmetric_parity_fails_if_key_missing_in_one_language() {
    // Verifies that a hypothetical missing or empty translation triggers an explicit assertion error.
    let check_pair = |es: &str, en: &str| -> Result<(), &'static str> {
        if es.trim().is_empty() {
            return Err("Missing Spanish translation");
        }
        if en.trim().is_empty() {
            return Err("Missing English translation");
        }
        if es == en {
            return Err("Spanglish identical strings detected");
        }
        Ok(())
    };

    assert!(check_pair("Conectado", "Connected").is_ok());
    assert_eq!(
        check_pair("", "Connected"),
        Err("Missing Spanish translation")
    );
    assert_eq!(
        check_pair("Conectado", ""),
        Err("Missing English translation")
    );
    assert_eq!(
        check_pair("Same", "Same"),
        Err("Spanglish identical strings detected")
    );
}

#[test]
fn test_i18n_convenience_getters_parity() {
    let i18n_es = I18n::es();
    let i18n_en = I18n::en();

    // Window & Shell (Brand name is OrionXn in both languages)
    assert_eq!(i18n_es.window_title(), "OrionXn");
    assert_eq!(i18n_en.window_title(), "OrionXn");
    assert_ne!(i18n_es.app_subtitle(), i18n_en.app_subtitle());
    assert_ne!(i18n_es.status(), i18n_en.status());
    assert_ne!(i18n_es.language(), i18n_en.language());
    assert_ne!(i18n_es.audio_level(), i18n_en.audio_level());
    assert_ne!(i18n_es.close(), i18n_en.close());
    assert_ne!(i18n_es.minimize(), i18n_en.minimize());
    assert_ne!(i18n_es.expand(), i18n_en.expand());
    assert_ne!(i18n_es.collapse(), i18n_en.collapse());
    assert_ne!(i18n_es.settings(), i18n_en.settings());

    // Connection States
    for state in [
        ConnectionStateKind::Disconnected,
        ConnectionStateKind::Connecting,
        ConnectionStateKind::Connected,
        ConnectionStateKind::Reconnecting,
        ConnectionStateKind::Error,
        ConnectionStateKind::Offline,
    ] {
        let es = i18n_es.connection_status(state);
        let en = i18n_en.connection_status(state);
        assert!(!es.is_empty());
        assert!(!en.is_empty());
        assert_ne!(es, en, "Connection state {:?} must differ", state);
    }

    // Gateway Port Conflict (3.3)
    assert_ne!(
        i18n_es.gateway_port_conflict(),
        i18n_en.gateway_port_conflict()
    );
    assert!(!i18n_es.gateway_port_conflict().is_empty());
    assert!(!i18n_en.gateway_port_conflict().is_empty());

    // Mic Modes
    for mode in [
        MicModeKind::Continuous,
        MicModeKind::PushToTalk,
        MicModeKind::Muted,
    ] {
        let es = i18n_es.mic_mode(mode);
        let en = i18n_en.mic_mode(mode);
        assert!(!es.is_empty());
        assert!(!en.is_empty());
        assert_ne!(es, en, "Mic mode {:?} must differ", mode);
    }

    // Interrupt
    assert_ne!(i18n_es.interrupt_label(), i18n_en.interrupt_label());
    assert_ne!(i18n_es.interrupt_tooltip(), i18n_en.interrupt_tooltip());
    assert_ne!(
        i18n_es.voice_selector_label(),
        i18n_en.voice_selector_label()
    );

    // Waveform Extended
    assert_ne!(i18n_es.waveform_title(), i18n_en.waveform_title());
    assert_ne!(i18n_es.waveform_mic_input(), i18n_en.waveform_mic_input());
    assert_ne!(
        i18n_es.waveform_voice_output(),
        i18n_en.waveform_voice_output()
    );
    assert_ne!(i18n_es.waveform_rms_level(), i18n_en.waveform_rms_level());
    assert_ne!(
        i18n_es.waveform_barge_in_notice(),
        i18n_en.waveform_barge_in_notice()
    );

    // GPU Telemetry & 270W Cap
    assert_ne!(i18n_es.gpu_panel_title(), i18n_en.gpu_panel_title());
    assert_ne!(i18n_es.gpu_temp(), i18n_en.gpu_temp());
    assert_ne!(i18n_es.gpu_power_draw(), i18n_en.gpu_power_draw());
    assert_ne!(i18n_es.gpu_psu_cap_alert(), i18n_en.gpu_psu_cap_alert());
    assert_ne!(i18n_es.gpu_psu_cap_warning(), i18n_en.gpu_psu_cap_warning());
    assert_ne!(i18n_es.gpu_psu_cap_nominal(), i18n_en.gpu_psu_cap_nominal());
    assert_ne!(
        i18n_es.gpu_power_limit_label(),
        i18n_en.gpu_power_limit_label()
    );
    assert_ne!(
        i18n_es.gpu_psu_cap_throttle_notice(),
        i18n_en.gpu_psu_cap_throttle_notice()
    );
    assert_ne!(i18n_es.gpu_clock_speed(), i18n_en.gpu_clock_speed());
    assert_ne!(i18n_es.gpu_vram(), i18n_en.gpu_vram());
    assert_ne!(i18n_es.gpu_vram_used(), i18n_en.gpu_vram_used());
    assert_ne!(i18n_es.gpu_util(), i18n_en.gpu_util());
    assert_ne!(i18n_es.gpu_source_local(), i18n_en.gpu_source_local());
    assert_ne!(i18n_es.gpu_source_remote(), i18n_en.gpu_source_remote());
    assert_ne!(i18n_es.gpu_unavailable(), i18n_en.gpu_unavailable());

    // Audio Devices & Polling
    assert_ne!(i18n_es.mic_device_label(), i18n_en.mic_device_label());
    assert_ne!(
        i18n_es.audio_output_device_label(),
        i18n_en.audio_output_device_label()
    );
    assert_ne!(
        i18n_es.hud_poll_interval_label(),
        i18n_en.hud_poll_interval_label()
    );

    // All 7 Moods
    for mood in [
        MoodKind::Focus,
        MoodKind::Chill,
        MoodKind::Sarcastic,
        MoodKind::Exhausted,
        MoodKind::Sentinel,
        MoodKind::Creative,
        MoodKind::Support,
    ] {
        let name_es = i18n_es.mood_name(mood);
        let name_en = i18n_en.mood_name(mood);
        assert!(!name_es.is_empty());
        assert!(!name_en.is_empty());
        assert_ne!(name_es, name_en, "Mood {:?} name must differ", mood);

        let sub_es = i18n_es.mood_subtitle(mood);
        let sub_en = i18n_en.mood_subtitle(mood);
        assert!(!sub_es.is_empty());
        assert!(!sub_en.is_empty());
        assert_ne!(sub_es, sub_en, "Mood {:?} subtitle must differ", mood);

        let desc_es = i18n_es.mood_description(mood);
        let desc_en = i18n_en.mood_description(mood);
        assert!(!desc_es.is_empty());
        assert!(!desc_en.is_empty());
        assert_ne!(desc_es, desc_en, "Mood {:?} description must differ", mood);
    }

    // Mood metrics
    assert_ne!(i18n_es.mood_energy(), i18n_en.mood_energy());
    assert_ne!(i18n_es.mood_patience(), i18n_en.mood_patience());
    assert_ne!(i18n_es.mood_sarcasm(), i18n_en.mood_sarcasm());
    assert_ne!(
        i18n_es.mood_manual_override(),
        i18n_en.mood_manual_override()
    );
    assert_ne!(i18n_es.mood_automatic(), i18n_en.mood_automatic());

    // Console
    assert_ne!(i18n_es.console_title(), i18n_en.console_title());
    assert_ne!(i18n_es.live_transcription(), i18n_en.live_transcription());
    assert_ne!(i18n_es.tool_execution_feed(), i18n_en.tool_execution_feed());
    assert_ne!(i18n_es.console_auto_scroll(), i18n_en.console_auto_scroll());
    assert_ne!(i18n_es.console_clear_logs(), i18n_en.console_clear_logs());
    assert_ne!(i18n_es.console_user_label(), i18n_en.console_user_label());
    assert_eq!(i18n_es.console_orion_label(), "OrionXn");
    assert_eq!(i18n_en.console_orion_label(), "OrionXn");
    assert_ne!(
        i18n_es.console_status_success(),
        i18n_en.console_status_success()
    );
    assert_ne!(
        i18n_es.console_status_blocked(),
        i18n_en.console_status_blocked()
    );
    assert_ne!(
        i18n_es.console_status_pending(),
        i18n_en.console_status_pending()
    );
    assert_ne!(
        i18n_es.console_status_running(),
        i18n_en.console_status_running()
    );
    assert_ne!(i18n_es.console_empty_feed(), i18n_en.console_empty_feed());
    assert_ne!(
        i18n_es.console_empty_transcript(),
        i18n_en.console_empty_transcript()
    );
    assert_ne!(i18n_es.console_tab_tools(), i18n_en.console_tab_tools());
    assert_ne!(
        i18n_es.console_tab_transcript(),
        i18n_en.console_tab_transcript()
    );
    assert_ne!(i18n_es.console_tab_os(), i18n_en.console_tab_os());

    // OS Automation & Safety
    assert_ne!(i18n_es.os_drawer_title(), i18n_en.os_drawer_title());
    assert_ne!(i18n_es.os_active_windows(), i18n_en.os_active_windows());
    assert_ne!(
        i18n_es.os_ui_tree_inspector(),
        i18n_en.os_ui_tree_inspector()
    );
    assert_ne!(
        i18n_es.os_confirmation_title(),
        i18n_en.os_confirmation_title()
    );
    assert_ne!(
        i18n_es.os_confirmation_prompt(),
        i18n_en.os_confirmation_prompt()
    );
    assert_ne!(i18n_es.os_approve(), i18n_en.os_approve());
    assert_ne!(i18n_es.os_deny(), i18n_en.os_deny());
    assert_ne!(i18n_es.os_blocked_policy(), i18n_en.os_blocked_policy());
    assert_ne!(i18n_es.os_dry_run_mode(), i18n_en.os_dry_run_mode());
    assert_ne!(i18n_es.os_action_target(), i18n_en.os_action_target());
    assert_ne!(i18n_es.os_action_window(), i18n_en.os_action_window());
    assert_ne!(i18n_es.os_action_hotkey(), i18n_en.os_action_hotkey());
    assert_ne!(
        i18n_es.os_dangerous_chord_blocked(),
        i18n_en.os_dangerous_chord_blocked()
    );
    assert_ne!(
        i18n_es.os_password_field_blocked(),
        i18n_en.os_password_field_blocked()
    );
    assert_ne!(
        i18n_es.os_uac_elevation_blocked(),
        i18n_en.os_uac_elevation_blocked()
    );

    // Toasts (S3)
    assert_ne!(
        i18n_es.toast_category_approval(),
        i18n_en.toast_category_approval()
    );
    assert_ne!(
        i18n_es.toast_category_power_spike(),
        i18n_en.toast_category_power_spike()
    );
    assert_ne!(i18n_es.toast_category_info(), i18n_en.toast_category_info());
    assert_ne!(
        i18n_es.toast_action_approve(),
        i18n_en.toast_action_approve()
    );
    assert_ne!(i18n_es.toast_action_deny(), i18n_en.toast_action_deny());
    assert_ne!(
        i18n_es.toast_action_view_in_hud(),
        i18n_en.toast_action_view_in_hud()
    );
    assert_ne!(
        i18n_es.toast_action_dismiss(),
        i18n_en.toast_action_dismiss()
    );
    assert_ne!(i18n_es.toast_close_tooltip(), i18n_en.toast_close_tooltip());
    assert_ne!(
        i18n_es.toast_power_spike_title(),
        i18n_en.toast_power_spike_title()
    );
    assert_ne!(
        i18n_es.toast_context_target(),
        i18n_en.toast_context_target()
    );
    assert_ne!(
        i18n_es.toast_context_remaining(),
        i18n_en.toast_context_remaining()
    );
    assert_ne!(
        i18n_es.toast_context_over_cap(),
        i18n_en.toast_context_over_cap()
    );
    assert_ne!(
        i18n_es.toast_approval_description("calc.exe"),
        i18n_en.toast_approval_description("calc.exe")
    );
}

#[test]
fn test_serde_roundtrip() {
    let config = DesktopConfig::default()
        .with_auth_token("fake_secret_token")
        .with_hud_poll_interval_ms(1800)
        .with_mic_mode(MicModeKind::PushToTalk)
        .with_audio_device("HyperX SoloCast")
        .with_locale(Locale::En);

    let json = serde_json::to_string(&config).expect("Must serialize to JSON");
    let deserialized: DesktopConfig = serde_json::from_str(&json).expect("Must deserialize");

    assert_eq!(config.voice_gateway_url, deserialized.voice_gateway_url);
    assert_eq!(config.api_url, deserialized.api_url);
    // Q1-16: the auth token is never serialized, so it cannot round-trip.
    assert!(!json.contains("fake_secret_token"));
    assert_eq!(deserialized.auth_token, None);
    assert_eq!(config.gpu_psu_cap_w, deserialized.gpu_psu_cap_w);
    assert_eq!(
        config.hud_poll_interval_ms,
        deserialized.hud_poll_interval_ms
    );
    assert_eq!(config.mic_mode, deserialized.mic_mode);
    assert_eq!(config.audio_device, deserialized.audio_device);
    assert_eq!(config.audio_output_device, deserialized.audio_output_device);
    assert_eq!(config.locale, deserialized.locale);
    assert_eq!(config.ptt_key, deserialized.ptt_key);

    // Backwards compatibility test: JSON without new fields deserializes with defaults
    let legacy_json = r#"{
        "voice_gateway_url": "ws://127.0.0.1:8765/ws/voice",
        "api_url": "http://127.0.0.1:5050",
        "gpu_psu_cap_w": 270.0,
        "voice_name": "Fenrir",
        "locale": "es",
        "ptt_key": "Space"
    }"#;
    let legacy_deserialized: DesktopConfig =
        serde_json::from_str(legacy_json).expect("Must deserialize legacy JSON");
    assert_eq!(
        legacy_deserialized.hud_poll_interval_ms,
        DEFAULT_HUD_POLL_INTERVAL_MS
    );
    assert_eq!(legacy_deserialized.mic_mode, DEFAULT_MIC_MODE);
    assert_eq!(legacy_deserialized.audio_device, None);
    assert_eq!(legacy_deserialized.audio_output_device, None);
}

#[test]
fn no_visible_string_says_plain_orion() {
    let all_keys = I18nKey::all();
    for key in all_keys {
        for locale in [Locale::Es, Locale::En] {
            let text = key.lookup(locale);

            // 1. Every mention of "Orion" must be part of "OrionXn" exact.
            let stripped = text.replace("OrionXn", "").replace("ORIONXN", "");
            assert!(
                !stripped.to_lowercase().contains("orion"),
                "Key {:?} ({:?}) contains plain 'Orion' without 'Xn': '{}'",
                key,
                locale,
                text
            );

            // 2. No tactical or cyberpunk jargon in visible UI strings
            let lower = text.to_lowercase();
            assert!(
                !lower.contains("táctico")
                    && !lower.contains("tactico")
                    && !lower.contains("tactical")
                    && !lower.contains("cyberpunk")
                    && !text.contains(" // "),
                "Key {:?} ({:?}) contains legacy tactical/cyberpunk text: '{}'",
                key,
                locale,
                text
            );
        }
    }
}

#[test]
fn window_title_is_orionxn() {
    assert_eq!(I18n::es().window_title(), "OrionXn");
    assert_eq!(I18n::en().window_title(), "OrionXn");
}

#[test]
fn test_hud_v2_copy_and_new_keys() {
    let es = I18n::es();
    let en = I18n::en();

    // Updated v2 copy
    assert_eq!(es.console_user_label(), "Tú");
    assert_eq!(en.console_user_label(), "You");
    assert_eq!(es.mic_mode(MicModeKind::Continuous), "Escucha continua");
    assert_eq!(en.mic_mode(MicModeKind::Continuous), "Continuous");
    assert_eq!(es.mic_mode(MicModeKind::PushToTalk), "Pulsar para hablar");
    assert_eq!(en.mic_mode(MicModeKind::PushToTalk), "Push to talk");
    assert_eq!(es.tool_execution_feed(), "Herramientas");
    assert_eq!(en.tool_execution_feed(), "Tools");
    assert_eq!(es.live_transcription(), "Transcripción");
    assert_eq!(en.live_transcription(), "Transcript");
    assert_eq!(es.os_drawer_title(), "Automatización");
    assert_eq!(en.os_drawer_title(), "Automation");
    assert_eq!(es.console_tab_os(), "Automatización");
    assert_eq!(en.console_tab_os(), "Automation");
    assert_eq!(es.os_confirmation_title(), "Requiere tu aprobación");
    assert_eq!(en.os_confirmation_title(), "Needs your approval");
    assert_eq!(es.os_approve(), "Aprobar");
    assert_eq!(en.os_approve(), "Approve");
    assert_eq!(es.os_deny(), "Denegar");
    assert_eq!(en.os_deny(), "Deny");
    assert_eq!(es.gpu_psu_cap_nominal(), "Dentro del tope");
    assert_eq!(en.gpu_psu_cap_nominal(), "Within cap");
    assert_eq!(es.gpu_psu_cap_warning(), "Cerca del tope");
    assert_eq!(en.gpu_psu_cap_warning(), "Near cap");
    assert_eq!(es.gpu_psu_cap_alert(), "Sobre el tope");
    assert_eq!(en.gpu_psu_cap_alert(), "Over cap");
    assert_eq!(
        es.os_dry_run_mode(),
        "Control del SO en modo simulación (dry-run)"
    );
    assert_eq!(
        en.os_dry_run_mode(),
        "OS control in simulation mode (dry-run)"
    );
    assert_eq!(es.console_status_success(), "Ejecutado");
    assert_eq!(en.console_status_success(), "Executed");
    assert_eq!(es.console_status_pending(), "Esperando");
    assert_eq!(en.console_status_pending(), "Waiting");
    assert_eq!(es.t(I18nKey::WaveformMicShort), "micro");
    assert_eq!(en.t(I18nKey::WaveformMicShort), "mic");
    assert_eq!(es.t(I18nKey::WaveformOrionShort), "voz");
    assert_eq!(en.t(I18nKey::WaveformOrionShort), "voice");

    // New v2 keys and formatters
    assert_eq!(es.ago_seconds(2), "hace 2 s");
    assert_eq!(en.ago_seconds(2), "2 s ago");
    assert_eq!(es.history_window(5), "Potencia · últimos 5 min");
    assert_eq!(en.history_window(5), "Power · last 5 min");
    assert_eq!(es.t(I18nKey::TurnLabel), "Turno");
    assert_eq!(en.t(I18nKey::TurnLabel), "Turn");
    assert_eq!(es.approval_counter(1, 3), "1 de 3");
    assert_eq!(en.approval_counter(1, 3), "1 of 3");
    assert_eq!(es.t(I18nKey::ApprovalExpiresDenies), "vence y se deniega");
    assert_eq!(en.t(I18nKey::ApprovalExpiresDenies), "expires & denies");
    assert_eq!(es.t(I18nKey::ApprovalExpired), "Vencida · denegada");
    assert_eq!(en.t(I18nKey::ApprovalExpired), "Expired · denied");
    assert_eq!(es.t(I18nKey::FooterSession), "Sesión");
    assert_eq!(en.t(I18nKey::FooterSession), "Session");
    assert_eq!(es.t(I18nKey::FooterToolsSession), "Herramientas");
    assert_eq!(en.t(I18nKey::FooterToolsSession), "Tools");
    assert_eq!(es.t(I18nKey::FooterBlocked), "Bloqueadas");
    assert_eq!(en.t(I18nKey::FooterBlocked), "Blocked");
    assert_eq!(es.t(I18nKey::OsControlLive), "Control del SO activo");
    assert_eq!(en.t(I18nKey::OsControlLive), "OS control live");
    assert_eq!(es.t(I18nKey::KbdSpace), "Espacio");
    assert_eq!(en.t(I18nKey::KbdSpace), "Space");
    assert_eq!(es.t(I18nKey::ToolBlockedReason), "política");
    assert_eq!(en.t(I18nKey::ToolBlockedReason), "policy");
    assert_eq!(es.t(I18nKey::ConsoleStatusSimulated), "Simulado");
    assert_eq!(en.t(I18nKey::ConsoleStatusSimulated), "Simulated");
    assert_eq!(es.gpu_spark_cap_label(270), "- - tope 270 W");
    assert_eq!(en.gpu_spark_cap_label(270), "- - cap 270 W");
    assert_eq!(es.t(I18nKey::LatencyLabel), "Latencia");
    assert_eq!(en.t(I18nKey::LatencyLabel), "Latency");
    assert_eq!(es.latency_label(), "Latencia");
    assert_eq!(en.latency_label(), "Latency");
}

#[test]
fn theme_mode_and_operator_loadouts_apply_presets() {
    use orion_config::{OperatorLoadout, ThemeMode};

    assert_eq!(ThemeMode::default(), ThemeMode::Dark);
    assert_eq!(ThemeMode::Dark.as_str(), "dark");
    assert_eq!(ThemeMode::Light.as_str(), "light");
    assert_eq!(ThemeMode::from_str_loose("LIGHT"), ThemeMode::Light);
    assert_eq!(ThemeMode::from_str_loose("claro"), ThemeMode::Light);
    assert_eq!(ThemeMode::from_str_loose("unknown"), ThemeMode::Dark);

    let mut cfg = DesktopConfig::default();
    OperatorLoadout::Coding.apply_to(&mut cfg);
    assert_eq!(cfg.theme_mode, ThemeMode::Light);
    assert_eq!(cfg.mic_mode, MicModeKind::Continuous);
    assert_eq!(cfg.gpu_psu_cap_w, 270.0);
    assert!(cfg.toasts_enabled);

    OperatorLoadout::Gaming.apply_to(&mut cfg);
    assert_eq!(cfg.theme_mode, ThemeMode::Dark);
    assert_eq!(cfg.mic_mode, MicModeKind::PushToTalk);
    assert_eq!(cfg.gpu_psu_cap_w, 250.0);
    assert!(!cfg.toasts_enabled);

    OperatorLoadout::NightOps.apply_to(&mut cfg);
    assert_eq!(cfg.theme_mode, ThemeMode::Dark);
    assert_eq!(cfg.mic_mode, MicModeKind::Continuous);
    assert_eq!(cfg.gpu_psu_cap_w, 220.0);
    assert!(cfg.toasts_enabled);
}

#[test]
fn validate_process_name_audio_level_and_ptt_key_fail_closed() {
    use orion_config::{validate_audio_level, validate_process_name, validate_ptt_key};

    // Process names
    assert_eq!(
        validate_process_name(" Notepad.EXE ").unwrap(),
        "notepad.exe"
    );
    assert_eq!(
        validate_process_name("code-insiders_1.exe").unwrap(),
        "code-insiders_1.exe"
    );
    for bad in [
        "",
        "   ",
        ".exe",
        "notepad",
        "*.exe",
        "app?.exe",
        "C:\\Windows\\System32\\cmd.exe",
        "dir/notepad.exe",
        "my app.exe",
    ] {
        assert!(
            matches!(
                validate_process_name(bad),
                Err(ConfigValidationError::InvalidProcessName(_))
            ),
            "expected InvalidProcessName for {bad:?}"
        );
    }

    // Audio levels
    assert_eq!(validate_audio_level(0.0, 2.0).unwrap(), 0.0);
    assert_eq!(validate_audio_level(1.5, 2.0).unwrap(), 1.5);
    assert_eq!(validate_audio_level(1.0, 1.0).unwrap(), 1.0);
    for bad in [-0.01, 2.01, f32::NAN, f32::INFINITY, f32::NEG_INFINITY] {
        assert!(
            matches!(
                validate_audio_level(bad, 2.0),
                Err(ConfigValidationError::InvalidAudioLevel(_))
            ),
            "expected InvalidAudioLevel for {bad}"
        );
    }

    // PTT key collision / empty validation
    assert_eq!(validate_ptt_key(" Space ").unwrap(), "Space");
    assert_eq!(validate_ptt_key("F12").unwrap(), "F12");
    for reserved in [
        "", "   ", "Esc", "esc", "Escape", "ESCAPE", "l", "L", "d", "D", "s", "S",
    ] {
        assert!(
            matches!(
                validate_ptt_key(reserved),
                Err(ConfigValidationError::InvalidPttKey(_))
            ),
            "expected InvalidPttKey for {reserved:?}"
        );
    }
}

#[test]
fn settings_toml_roundtrip_and_atomic_save_never_persists_secrets() {
    use orion_config::ThemeMode;

    let cfg = DesktopConfig::default()
        .with_auth_token("super-secret-deadman-key")
        .with_voice_gateway_url("ws://user:pass@127.0.0.1:8765/ws/voice?token=abc")
        .with_api_url("http://127.0.0.1:5050/api?secret=xyz#frag")
        .with_theme_mode(ThemeMode::Light)
        .with_mic_gain(1.45)
        .with_speaker_volume(0.80)
        .with_echo_ducking(true)
        .with_gpu_psu_cap_w(250.0)
        .with_audio_device("Blue Yeti")
        .with_locale(Locale::En);

    let toml_text = cfg.to_settings_toml();
    assert!(!toml_text.contains("super-secret-deadman-key"));
    assert!(!toml_text.contains("auth_token"));
    assert!(!toml_text.contains("token=abc"));
    assert!(!toml_text.contains("secret=xyz"));
    assert!(!toml_text.contains("user:pass@"));
    assert!(toml_text.contains("theme_mode = \"light\""));
    assert!(toml_text.contains("echo_ducking = true"));

    let parsed = DesktopConfig::from_settings_toml(&toml_text).expect("valid TOML");
    assert_eq!(parsed.auth_token, None);
    assert_eq!(parsed.theme_mode, ThemeMode::Light);
    assert!((parsed.mic_gain - 1.45).abs() < 0.01);
    assert!((parsed.speaker_volume - 0.80).abs() < 0.01);
    assert!(parsed.echo_ducking);
    assert_eq!(parsed.gpu_psu_cap_w, 250.0);
    assert_eq!(parsed.audio_device.as_deref(), Some("Blue Yeti"));
    assert_eq!(parsed.locale, Locale::En);
    assert_eq!(parsed.voice_gateway_url, "ws://127.0.0.1:8765/ws/voice");
    assert_eq!(parsed.api_url, "http://127.0.0.1:5050/api");

    // Atomic write to disk + load_from_path_with_env precedence
    let dir = std::env::temp_dir().join(format!("orion_config_atomic_test_{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&dir);
    let path = dir.join("settings.toml");
    cfg.save_atomic(&path).expect("atomic save succeeds");

    let mut env_map = HashMap::new();
    env_map.insert("ORION_THEME".to_string(), "dark".to_string());
    env_map.insert("ORION_GPU_PSU_CAP_W".to_string(), "260.0".to_string());
    let loaded = DesktopConfig::load_from_path_with_lookup(&path, |k| env_map.get(k).cloned())
        .expect("load_from_path_with_lookup succeeds");
    assert_eq!(loaded.theme_mode, ThemeMode::Dark);
    assert_eq!(loaded.gpu_psu_cap_w, 260.0);
    assert!(loaded.is_env_overridden("theme_mode"));
    assert!(loaded.is_env_overridden("gpu_psu_cap_w"));
    assert!(!loaded.is_env_overridden("speaker_volume"));
    assert!(!dir.join("settings.toml.tmp").exists());

    let _ = std::fs::remove_dir_all(&dir);
}

#[test]
fn settings_i18n_keys_exhaustive_parity() {
    let es = I18n::es();
    let en = I18n::en();

    let keys = [
        I18nKey::SettingsPanelTitle,
        I18nKey::SettingsSectionAppearance,
        I18nKey::SettingsSectionAudio,
        I18nKey::SettingsSectionVoicePtt,
        I18nKey::SettingsSectionGpuPsu,
        I18nKey::SettingsSectionOsControl,
        I18nKey::SettingsSectionDiagnostics,
        I18nKey::SettingsSectionLoadouts,
        I18nKey::SettingsThemeDark,
        I18nKey::SettingsThemeLight,
        I18nKey::SettingsSystemDefaultDevice,
        I18nKey::SettingsMicGain,
        I18nKey::SettingsSpeakerVolume,
        I18nKey::SettingsEchoDucking,
        I18nKey::SettingsTestAudio,
        I18nKey::SettingsListenMic2s,
        I18nKey::SettingsPttKey,
        I18nKey::SettingsPttBindPrompt,
        I18nKey::SettingsToastsEnabled,
        I18nKey::SettingsTestToast,
        I18nKey::SettingsApplyReconnect,
        I18nKey::SettingsGpuPeakSession,
        I18nKey::SettingsResetPeak,
        I18nKey::SettingsDefaultDenyZeroProcesses,
        I18nKey::SettingsEmergencyLockdown,
        I18nKey::SettingsRecentBlocked,
        I18nKey::SettingsLeaseOneUse,
        I18nKey::SettingsLease15Min,
        I18nKey::SettingsLease1Hour,
        I18nKey::SettingsLeaseSession,
        I18nKey::SettingsLeaseActive,
        I18nKey::SettingsLeaseExpired,
        I18nKey::SettingsCheckLinks,
        I18nKey::SettingsProbeHealthy,
        I18nKey::SettingsProbeUnreachable,
        I18nKey::SettingsProbeAudioLocal,
        I18nKey::SettingsProbeVoiceWs,
        I18nKey::SettingsProbeApiHttp,
        I18nKey::SettingsEnvOverrideBadge,
        I18nKey::LoadoutCoding,
        I18nKey::LoadoutGaming,
        I18nKey::LoadoutNightOps,
    ];

    for key in keys {
        assert!(I18nKey::all().contains(&key), "{key:?} missing from all()");
        assert_ne!(es.t(key), en.t(key), "{key:?} must differ ES vs EN");
    }
}

#[test]
fn run_in_background_default_env_overrides_and_toml_roundtrip() {
    use orion_config::{
        DEFAULT_RUN_IN_BACKGROUND, ENV_ORION_RUN_IN_BACKGROUND, default_run_in_background,
    };

    const {
        assert!(DEFAULT_RUN_IN_BACKGROUND);
    }
    assert!(default_run_in_background());
    assert_eq!(ENV_ORION_RUN_IN_BACKGROUND, "ORION_RUN_IN_BACKGROUND");

    // Default is true and not env-overridden
    let default_cfg = DesktopConfig::default();
    assert!(default_cfg.run_in_background);
    assert!(!default_cfg.is_env_overridden("run_in_background"));
    assert!(format!("{default_cfg:?}").contains("run_in_background: true"));

    // Blank / unset env stays default true without override badge
    let blank_cfg = DesktopConfig::from_lookup(|k| {
        if k == ENV_ORION_RUN_IN_BACKGROUND {
            Some("   ".to_string())
        } else {
            None
        }
    });
    assert!(blank_cfg.run_in_background);
    assert!(!blank_cfg.is_env_overridden("run_in_background"));

    // Falsey env values disable run_in_background and mark env_overrides
    for raw in ["0", "false", "FALSE", "no", "off"] {
        let cfg = DesktopConfig::from_lookup(|k| {
            if k == ENV_ORION_RUN_IN_BACKGROUND {
                Some(raw.to_string())
            } else {
                None
            }
        });
        assert!(
            !cfg.run_in_background,
            "expected false for ORION_RUN_IN_BACKGROUND={raw}"
        );
        assert!(cfg.is_env_overridden("run_in_background"));
    }

    // Truthy env values keep true and still record env_overrides
    for raw in ["1", "true", "yes", "on"] {
        let cfg = DesktopConfig::from_lookup(|k| {
            if k == ENV_ORION_RUN_IN_BACKGROUND {
                Some(raw.to_string())
            } else {
                None
            }
        });
        assert!(
            cfg.run_in_background,
            "expected true for ORION_RUN_IN_BACKGROUND={raw}"
        );
        assert!(cfg.is_env_overridden("run_in_background"));
    }

    // Builder + TOML roundtrip
    let disabled = DesktopConfig::default().with_run_in_background(false);
    assert!(!disabled.run_in_background);
    let toml_text = disabled.to_settings_toml();
    assert!(toml_text.contains("run_in_background = false"));
    let parsed = DesktopConfig::from_settings_toml(&toml_text).expect("valid TOML");
    assert!(!parsed.run_in_background);

    // Backwards-compatible TOML without run_in_background defaults to true
    let minimal_toml = "theme_mode = \"dark\"\n";
    let parsed_legacy = DesktopConfig::from_settings_toml(minimal_toml).expect("valid legacy TOML");
    assert!(parsed_legacy.run_in_background);

    // Serde JSON backwards-compatibility defaults to true
    let legacy_json = r#"{
        "voice_gateway_url": "ws://127.0.0.1:8765/ws/voice",
        "api_url": "http://127.0.0.1:5050",
        "gpu_psu_cap_w": 270.0,
        "voice_name": "Fenrir",
        "locale": "es",
        "ptt_key": "Space"
    }"#;
    let legacy_json_cfg: DesktopConfig =
        serde_json::from_str(legacy_json).expect("legacy JSON deserializes");
    assert!(legacy_json_cfg.run_in_background);

    // File + env override precedence
    let dir = std::env::temp_dir().join(format!("orion_config_bg_test_{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&dir);
    let path = dir.join("settings.toml");
    disabled.save_atomic(&path).expect("save atomic");

    let mut env_map = HashMap::new();
    env_map.insert(ENV_ORION_RUN_IN_BACKGROUND.to_string(), "1".to_string());
    let loaded = DesktopConfig::load_from_path_with_lookup(&path, |k| env_map.get(k).cloned())
        .expect("load_from_path_with_lookup");
    assert!(loaded.run_in_background);
    assert!(loaded.is_env_overridden("run_in_background"));

    let _ = std::fs::remove_dir_all(&dir);
}

#[test]
fn background_and_tray_i18n_keys_exact_es_en_parity() {
    let es = I18n::es();
    let en = I18n::en();

    let expected = [
        (
            I18nKey::SettingsRunInBackground,
            "Trabajar en segundo plano (bandeja)",
            "Run in background (system tray)",
        ),
        (
            I18nKey::SettingsQuitApp,
            "Salir completamente de OrionXn",
            "Quit OrionXn completely",
        ),
        (
            I18nKey::TrayTooltip,
            "OrionXn — En segundo plano",
            "OrionXn — Running in background",
        ),
        (I18nKey::TrayShowHud, "Mostrar OrionXn", "Show OrionXn"),
        (I18nKey::TrayHideHud, "Ocultar en bandeja", "Hide to tray"),
        (
            I18nKey::TrayToggleMute,
            "Silenciar / Activar micrófono",
            "Mute / Unmute microphone",
        ),
        (I18nKey::TrayQuit, "Salir de OrionXn", "Quit OrionXn"),
        (
            I18nKey::BackgroundMinimizedToastTitle,
            "OrionXn sigue en segundo plano",
            "OrionXn is running in the background",
        ),
        (
            I18nKey::BackgroundMinimizedToastBody,
            "Voz y alertas activas. Clic en el icono de bandeja para volver o Ctrl+Q para salir.",
            "Voice and alerts stay active. Click the tray icon to restore or press Ctrl+Q to quit.",
        ),
    ];

    for (key, exp_es, exp_en) in expected {
        assert!(I18nKey::all().contains(&key), "{key:?} missing from all()");
        assert_eq!(es.t(key), exp_es);
        assert_eq!(en.t(key), exp_en);
    }
}

#[test]
fn s24c_validate_ptt_key_rejects_all_reserved_hud_hotkeys_and_enter() {
    use orion_config::{ConfigValidationError, validate_ptt_key};

    for accepted in ["Space", "F12", "v"] {
        assert_eq!(
            validate_ptt_key(accepted).unwrap(),
            accepted,
            "valid PTT key {accepted:?} must be accepted"
        );
    }

    for reserved in [
        "enter", "Enter", "return", "Return", "m", "M", "c", "C", "p", "P", "i", "I", "l", "L",
        "d", "D", "s", "S", "escape", "esc",
    ] {
        assert!(
            matches!(
                validate_ptt_key(reserved),
                Err(ConfigValidationError::InvalidPttKey(_))
            ),
            "expected InvalidPttKey for reserved HUD hotkey {reserved:?}"
        );
    }
}

#[test]
fn test_task6_hud_automation_and_approvals_i18n_keys() {
    let es = I18n::es();
    let en = I18n::en();

    let expected = [
        (
            I18nKey::CodingJobsHeader,
            "Trabajos de Programación Activos",
            "Active Coding Jobs",
        ),
        (I18nKey::CodingJobAbort, "Abortar", "Abort"),
        (I18nKey::ApprovalSourceLocalOs, "SISTEMA LOCAL", "LOCAL OS"),
        (
            I18nKey::ApprovalSourceHarness,
            "HARNESS CÓDIGO",
            "CODING HARNESS",
        ),
        (I18nKey::ApprovalSourceDiscord, "DISCORD", "DISCORD"),
        (I18nKey::ApprovalSourceUnknown, "REMOTO", "REMOTE"),
        (
            I18nKey::RemoteDecisionFailed,
            "No se pudo sincronizar la decisión con el servidor",
            "Failed to sync decision with server",
        ),
    ];

    for (key, exp_es, exp_en) in expected {
        assert!(I18nKey::all().contains(&key), "{key:?} missing from all()");
        assert_eq!(es.t(key), exp_es, "Mismatch in ES for {key:?}");
        assert_eq!(en.t(key), exp_en, "Mismatch in EN for {key:?}");
    }

    // Verify convenience getters
    assert_eq!(es.coding_jobs_header(), "Trabajos de Programación Activos");
    assert_eq!(en.coding_jobs_header(), "Active Coding Jobs");
    assert_eq!(es.coding_job_abort(), "Abortar");
    assert_eq!(en.coding_job_abort(), "Abort");
    assert_eq!(es.approval_source_local_os(), "SISTEMA LOCAL");
    assert_eq!(en.approval_source_local_os(), "LOCAL OS");
    assert_eq!(es.approval_source_harness(), "HARNESS CÓDIGO");
    assert_eq!(en.approval_source_harness(), "CODING HARNESS");
    assert_eq!(es.approval_source_discord(), "DISCORD");
    assert_eq!(en.approval_source_discord(), "DISCORD");
    assert_eq!(es.approval_source_unknown(), "REMOTO");
    assert_eq!(en.approval_source_unknown(), "REMOTE");
    assert_eq!(
        es.remote_decision_failed(),
        "No se pudo sincronizar la decisión con el servidor"
    );
    assert_eq!(
        en.remote_decision_failed(),
        "Failed to sync decision with server"
    );
}
