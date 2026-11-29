use orion_config::{
    DesktopConfig, MAX_HUD_POLL_INTERVAL_MS, MAX_MIC_GAIN, MAX_SAFE_GPU_PSU_CAP_W,
    MAX_SPEAKER_VOLUME, MIN_HUD_POLL_INTERVAL_MS, MIN_SAFE_GPU_PSU_CAP_W, SecretToken,
    validate_api_url, validate_audio_level, validate_gpu_psu_cap, validate_hud_poll_interval,
    validate_process_name, validate_ptt_key, validate_voice_gateway_url,
};
use proptest::prelude::*;

fn non_empty_secret() -> impl Strategy<Value = String> {
    "[A-Za-z0-9_.-]{8,48}".prop_map(|s| format!("tok_{s}"))
}

proptest! {
    #[test]
    fn prop_secret_token_and_config_never_leak_in_debug_display_or_json(
        secret in non_empty_secret(),
    ) {
        let tok = SecretToken::new(secret.clone());
        let tok_dbg = format!("{tok:?}");
        let tok_disp = format!("{tok}");
        prop_assert!(!tok_dbg.contains(&secret));
        prop_assert!(!tok_disp.contains(&secret));
        prop_assert_eq!(tok_dbg, "\"[REDACTED]\"");
        prop_assert_eq!(tok_disp, "[REDACTED]");
        prop_assert_eq!(tok.expose_secret(), secret.as_str());

        let cfg = DesktopConfig::default().with_auth_token(secret.clone());
        let cfg_dbg = format!("{cfg:?}");
        prop_assert!(!cfg_dbg.contains(&secret));
        prop_assert!(cfg_dbg.contains("[REDACTED]"));

        // auth_token is #[serde(skip_serializing)] so persisting config never leaks it.
        let cfg_json = serde_json::to_string(&cfg).unwrap();
        prop_assert!(!cfg_json.contains(&secret));
    }

    #[test]
    fn prop_psu_cap_validation_bounds(cap in prop::num::f32::ANY) {
        let res = validate_gpu_psu_cap(cap);
        let should_be_ok =
            cap.is_finite() && (MIN_SAFE_GPU_PSU_CAP_W..=MAX_SAFE_GPU_PSU_CAP_W).contains(&cap);
        prop_assert_eq!(res.is_ok(), should_be_ok);
    }

    #[test]
    fn prop_hud_poll_interval_bounds(ms in any::<u64>()) {
        let res = validate_hud_poll_interval(ms);
        let should_be_ok = (MIN_HUD_POLL_INTERVAL_MS..=MAX_HUD_POLL_INTERVAL_MS).contains(&ms);
        prop_assert_eq!(res.is_ok(), should_be_ok);
    }

    #[test]
    fn prop_audio_level_bounds(
        val in prop::num::f32::ANY,
        is_mic in any::<bool>(),
    ) {
        let max = if is_mic { MAX_MIC_GAIN } else { MAX_SPEAKER_VOLUME };
        let res = validate_audio_level(val, max);
        let should_be_ok = val.is_finite() && (0.0..=max).contains(&val);
        prop_assert_eq!(res.is_ok(), should_be_ok);
    }

    #[test]
    fn prop_process_name_ptt_and_url_validators_never_panic(
        raw in ".*",
        stem in "[a-z0-9._-]{1,16}",
    ) {
        let _ = validate_process_name(&raw);
        let _ = validate_ptt_key(&raw);
        let _ = validate_voice_gateway_url(&raw);
        let _ = validate_api_url(&raw);

        if stem.chars().any(|c| c.is_ascii_alphanumeric()) {
            let valid_exe = format!("{stem}.exe");
            prop_assert_eq!(validate_process_name(&valid_exe), Ok(valid_exe));
        }
    }
}
