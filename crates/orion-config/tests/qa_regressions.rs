//! Regresiones del QA-1 (Q1-08, Q1-11, Q1-16) y claves I18n pedidas por QA-4.

use orion_config::{DEFAULT_GPU_PSU_CAP_W, DesktopConfig, I18n, I18nKey, Locale, validate_api_url};
use std::collections::HashMap;

fn cfg(pairs: &[(&str, &str)]) -> DesktopConfig {
    let map: HashMap<String, String> = pairs
        .iter()
        .map(|(k, v)| (k.to_string(), v.to_string()))
        .collect();
    DesktopConfig::from_lookup(|k| map.get(k).cloned())
}

// --- Q1-08 ---

#[test]
fn q1_08_non_finite_or_absurd_psu_cap_from_env_falls_back_to_default() {
    for raw in ["inf", "infinity", "NaN", "1e9", "10", "-5"] {
        let c = cfg(&[("ORION_GPU_PSU_CAP_W", raw)]);
        assert_eq!(
            c.gpu_psu_cap_w, DEFAULT_GPU_PSU_CAP_W,
            "ORION_GPU_PSU_CAP_W={raw}"
        );
        assert!(c.is_valid());
    }
    assert_eq!(cfg(&[("ORION_GPU_PSU_CAP_W", "290")]).gpu_psu_cap_w, 290.0);
}

#[test]
fn q1_08_builder_rejects_invalid_psu_cap() {
    for bad in [f32::INFINITY, f32::NAN, 20.0, 5000.0, -1.0] {
        let c = DesktopConfig::default().with_gpu_psu_cap_w(bad);
        assert_eq!(c.gpu_psu_cap_w, DEFAULT_GPU_PSU_CAP_W, "cap {bad}");
    }
    assert_eq!(
        DesktopConfig::default()
            .with_gpu_psu_cap_w(250.0)
            .gpu_psu_cap_w,
        250.0
    );
}

// --- Q1-16 ---

#[test]
fn q1_16_auth_token_is_never_serialized() {
    let token = "fake_serialized_token_abc";
    let c = DesktopConfig::default().with_auth_token(token);
    let json = serde_json::to_string(&c).unwrap();
    assert!(!json.contains(token), "el token salió en el JSON: {json}");
    let back: DesktopConfig = serde_json::from_str(&json).unwrap();
    assert_eq!(back.auth_token, None);
}

#[test]
fn q1_16_blank_primary_env_var_does_not_mask_fallback() {
    let c = cfg(&[
        ("DEADMAN_SECRET_KEY", "   "),
        ("ORION_SECRET_KEY", "fake_fallback_key_42"),
        ("ORION_HUD_POLL_INTERVAL_MS", " "),
        ("HUD_POLL_INTERVAL_MS", "3000"),
        ("ORION_MIC_MODE", ""),
        ("MIC_MODE", "muted"),
        ("ORION_AUDIO_DEVICE", " "),
        ("ORION_AUDIO_INPUT_DEVICE", "Mic B"),
        ("ORION_VOICE_NAME", ""),
        ("GEMINI_LIVE_VOICE", "Puck"),
    ]);
    assert_eq!(c.auth_token.as_deref(), Some("fake_fallback_key_42"));
    assert_eq!(c.hud_poll_interval_ms, 3000);
    assert_eq!(c.mic_mode, orion_config::MicModeKind::Muted);
    assert_eq!(c.audio_device.as_deref(), Some("Mic B"));
    assert_eq!(c.voice_name, "Puck");
}

#[test]
fn q1_16_url_error_does_not_echo_query_secret() {
    let err = validate_api_url("ftp://host:5050/api?token=fake_url_secret#frag")
        .unwrap_err()
        .to_string();
    assert!(
        !err.contains("fake_url_secret"),
        "la URL con token salió en el error: {err}"
    );
    assert!(err.contains("ftp://host:5050/api"));
}

// --- Q1-11 / Q4-12 / Q4-22: claves nuevas, simétricas ES/EN ---

const NEW_KEYS: &[I18nKey] = &[
    // Q1-11 (hud-telemetry, hud-tools)
    I18nKey::GpuTempCriticalAlert,
    I18nKey::GpuTempWarningAlert,
    I18nKey::GpuTempNominal,
    I18nKey::GpuDataStale,
    I18nKey::GpuDataLive,
    I18nKey::GpuDataNone,
    I18nKey::GpuCapShort,
    I18nKey::ConsoleStatusFailed,
    // Q4-12 app
    I18nKey::PttTransmitting,
    I18nKey::PttHoldSpace,
    I18nKey::MicMutedHint,
    I18nKey::VoxActive,
    I18nKey::HudBrand,
    I18nKey::ModeLabel,
    I18nKey::DrawerOpen,
    I18nKey::DrawerClosed,
    // Q4-12 waveform
    I18nKey::WaveformMicShort,
    I18nKey::WaveformOrionShort,
    // Q4-12 mood (afinidad)
    I18nKey::AffinityTrust,
    I18nKey::AffinityPatience,
    I18nKey::AffinitySarcasm,
    I18nKey::AffinityLoyalty,
    // Q4-12 tools
    I18nKey::ConsolePendingCount,
    I18nKey::ConsoleArgs,
    I18nKey::ConsoleResult,
    I18nKey::ConsoleArgsFormatted,
    I18nKey::ConsoleResultFormatted,
    I18nKey::ConsoleNode,
    I18nKey::ConsoleCaller,
    I18nKey::ConsoleTrace,
    I18nKey::OsActionKindHotkey,
    I18nKey::OsActionKindFocusWindow,
    I18nKey::OsActionKindInvokeElement,
    I18nKey::OsActionKindSetValue,
    I18nKey::OsActionKindInspectTree,
    I18nKey::OsActionKindListWindows,
    I18nKey::OsNoWindows,
    I18nKey::OsActive,
    I18nKey::OsNoTree,
    // Q4-22
    I18nKey::MoodUnknownName,
    I18nKey::MoodUnknownSubtitle,
    I18nKey::MoodUnknownDescription,
];

#[test]
fn new_keys_are_registered_and_symmetric() {
    let all = I18nKey::all();
    for key in NEW_KEYS {
        assert!(all.contains(key), "{key:?} falta en I18nKey::all()");
        let es = key.lookup(Locale::Es);
        let en = key.lookup(Locale::En);
        assert!(
            !es.trim().is_empty() && !en.trim().is_empty(),
            "{key:?} vacía"
        );
        if key == &I18nKey::HudBrand {
            assert_eq!(es, "OrionXn");
            assert_eq!(en, "OrionXn");
            continue;
        }
        assert_ne!(es, en, "{key:?} idéntica en ES y EN");
    }
}

#[test]
fn all_keys_are_unique() {
    let all = I18nKey::all();
    for (i, a) in all.iter().enumerate() {
        assert!(!all[i + 1..].contains(a), "{a:?} repetida en all()");
    }
}

#[test]
fn q1_11_psu_cap_strings_do_not_hardcode_watts() {
    for key in [
        I18nKey::GpuPsuCapAlert,
        I18nKey::GpuPsuCapWarning,
        I18nKey::GpuPsuCapNominal,
        I18nKey::GpuPsuCapThrottleNotice,
    ] {
        for locale in [Locale::Es, Locale::En] {
            let text = key.lookup(locale);
            assert!(
                !text.contains("270W") && !text.contains("245W"),
                "{key:?}/{locale:?} lleva el tope fijo: {text}"
            );
        }
    }
    // HUD v2 copy: short status chip wording, without hardcoded wattage.
    assert_eq!(I18n::es().gpu_psu_cap_alert(), "Sobre el tope");
    assert_eq!(I18n::en().gpu_psu_cap_alert(), "Over cap");
}

#[test]
fn q1_11_temperature_alerts_keep_hud_wording() {
    // hud-telemetry (math.rs) comprueba estas palabras; las claves deben conservarlas.
    assert!(
        I18n::es()
            .t(I18nKey::GpuTempCriticalAlert)
            .contains("Sobrecalentamiento")
    );
    assert!(
        I18n::en()
            .t(I18nKey::GpuTempCriticalAlert)
            .contains("Overheat")
    );
}

#[test]
fn r2_4_allowed_write_processes_env_parsing() {
    let empty = DesktopConfig::default();
    assert!(
        empty.allowed_write_processes.is_empty(),
        "default allowed_write_processes must be fail-closed empty"
    );

    let unset = cfg(&[]);
    assert!(
        unset.allowed_write_processes.is_empty(),
        "unset ORION_ALLOWED_WRITE_PROCESSES must stay empty"
    );

    let parsed = cfg(&[(
        orion_config::ENV_ALLOWED_WRITE_PROCESSES,
        " Notepad.exe, ,CODE.exe,notepad.exe",
    )]);
    assert_eq!(
        parsed.allowed_write_processes,
        vec!["notepad.exe".to_string(), "code.exe".to_string()]
    );
    assert_eq!(
        orion_config::parse_process_list(" Notepad.exe, ,CODE.exe,notepad.exe"),
        vec!["notepad.exe".to_string(), "code.exe".to_string()]
    );
}
