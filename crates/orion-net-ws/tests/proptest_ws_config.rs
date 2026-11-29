use orion_net_ws::{OrionWsConfig, apply_jitter, mask_raw_token, sanitize_url_for_logging};
use proptest::prelude::*;
use std::time::Duration;

fn secret_strategy() -> impl Strategy<Value = String> {
    "[A-Za-z0-9_-]{10,28}".prop_map(|s| format!("wssec_{s}"))
}

fn sensitive_param_strategy() -> impl Strategy<Value = &'static str> {
    prop_oneof![
        Just("token"),
        Just("TOKEN"),
        Just("auth"),
        Just("key"),
        Just("secret"),
        Just("api_key"),
        Just("apikey"),
        Just("Api_Key"),
    ]
}

proptest! {
    #[test]
    fn prop_ws_sanitization_never_panics_and_is_idempotent(raw in ".*") {
        let s1 = sanitize_url_for_logging(&raw);
        let s2 = sanitize_url_for_logging(&s1);
        prop_assert_eq!(s2, s1);

        let m1 = mask_raw_token(&raw);
        let m2 = mask_raw_token(&m1);
        prop_assert_eq!(m2, m1);
    }

    #[test]
    fn prop_ws_sanitization_never_leaks_passwords_or_sensitive_params(
        password in secret_strategy(),
        param_key in sensitive_param_strategy(),
        param_val in secret_strategy(),
        bearer in secret_strategy(),
    ) {
        let url = format!(
            "wss://orion:{password}@127.0.0.1:8765/ws/voice?{param_key}={param_val}&safe=yes"
        );
        let sanitized = sanitize_url_for_logging(&url);
        prop_assert!(!sanitized.contains(&password), "leaked URL password: {sanitized}");
        prop_assert!(!sanitized.contains(&param_val), "leaked query secret: {sanitized}");
        prop_assert!(sanitized.contains("safe=yes"));
        prop_assert_eq!(sanitize_url_for_logging(&sanitized), sanitized);

        let raw_log = format!("Authorization: Bearer {bearer} {param_key}={param_val}");
        let masked = mask_raw_token(&raw_log);
        prop_assert!(!masked.contains(&bearer), "leaked bearer in mask_raw_token: {masked}");
        prop_assert!(!masked.contains(&param_val), "leaked param in mask_raw_token: {masked}");
        prop_assert_eq!(mask_raw_token(&masked), masked);
    }

    #[test]
    fn prop_reconnect_delay_never_exceeds_max_backoff_even_for_extreme_durations(
        max_secs in 0u64..=10_000_000_000,
        backoff_secs in prop_oneof![
            0u64..=1_000_000,
            (u64::MAX / 2)..=u64::MAX,
        ],
        backoff_nanos in 0u32..1_000_000_000,
        jitter_enabled in any::<bool>(),
    ) {
        let max_backoff = Duration::from_secs(max_secs);
        let cfg = OrionWsConfig {
            max_backoff,
            enable_jitter: jitter_enabled,
            ..Default::default()
        };
        let backoff = Duration::new(backoff_secs, backoff_nanos);
        let delay = cfg.reconnect_delay(backoff);
        prop_assert!(
            delay <= max_backoff,
            "reconnect_delay {delay:?} exceeded max_backoff {max_backoff:?}"
        );

        // apply_jitter on huge durations (> u64::MAX nanos) must not truncate down to small durations.
        if backoff >= Duration::from_secs(1_000_000_000_000) {
            let jittered = apply_jitter(backoff);
            prop_assert!(
                jittered >= Duration::from_secs(500_000_000_000),
                "apply_jitter truncated huge duration {backoff:?} to {jittered:?}"
            );
        }
    }
}
