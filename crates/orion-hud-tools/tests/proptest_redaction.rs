use orion_hud_tools::{
    REDACTED_PLACEHOLDER, is_sensitive_key, redact_sensitive_text, redact_sensitive_value,
};
use proptest::prelude::*;
use serde_json::{Map, Value, json};

fn json_value_strategy() -> impl Strategy<Value = Value> {
    let leaf = prop_oneof![
        Just(Value::Null),
        any::<bool>().prop_map(Value::Bool),
        any::<i64>().prop_map(|n| Value::Number(n.into())),
        ".{0,40}".prop_map(Value::String),
    ];
    leaf.prop_recursive(4, 32, 6, |inner| {
        prop_oneof![
            prop::collection::vec(inner.clone(), 0..5).prop_map(Value::Array),
            prop::collection::vec(("[a-zA-Z0-9_-]{1,16}", inner), 0..5)
                .prop_map(|entries| Value::Object(entries.into_iter().collect::<Map<_, _>>())),
        ]
    })
}

fn secret_token_strategy() -> impl Strategy<Value = String> {
    "[A-Za-z0-9_]{20,32}".prop_map(|s| format!("sec_{s}"))
}

fn collect_leaves(val: &Value, out: &mut String) {
    match val {
        Value::String(s) => {
            out.push_str(s);
            out.push('\n');
        }
        Value::Array(arr) => {
            for item in arr {
                collect_leaves(item, out);
            }
        }
        Value::Object(map) => {
            for v in map.values() {
                collect_leaves(v, out);
            }
        }
        _ => {}
    }
}

proptest! {
    #[test]
    fn prop_redaction_never_panics_and_is_idempotent(
        text in ".*",
        val in json_value_strategy(),
    ) {
        let once_text = redact_sensitive_text(&text);
        let twice_text = redact_sensitive_text(&once_text);
        prop_assert_eq!(twice_text, once_text);

        let once_val = redact_sensitive_value(&val);
        let twice_val = redact_sensitive_value(&once_val);
        prop_assert_eq!(twice_val, once_val);
    }

    #[test]
    fn prop_zero_leak_across_text_nested_json_and_stringified_json(
        secret in secret_token_strategy(),
        sk_body in "[A-Za-z0-9_-]{20,32}",
    ) {
        let sk_secret = format!("sk-{sk_body}");
        let samples = [
            format!("Authorization: Bearer {secret}"),
            format!("using key {sk_secret} in header"),
            format!("password={secret}&ok=1"),
            format!("api_key:{secret} done"),
        ];

        for plain in &samples {
            let redacted = redact_sensitive_text(plain);
            prop_assert!(!redacted.contains(&secret), "leaked secret in text: {redacted}");
            prop_assert!(!redacted.contains(&sk_secret), "leaked sk in text: {redacted}");
            prop_assert!(redacted.contains(REDACTED_PLACEHOLDER));
        }

        let nested = json!({
            "note": format!("Bearer {secret}"),
            "items": [
                { "msg": format!("api_key:{secret}"), "extra": sk_secret.clone() },
                { "password": secret.clone(), "safe": 42 }
            ],
        });
        let redacted_nested = redact_sensitive_value(&nested);
        let mut leaves = String::new();
        collect_leaves(&redacted_nested, &mut leaves);
        prop_assert!(!leaves.contains(&secret), "leaked secret in nested JSON: {leaves}");
        prop_assert!(!leaves.contains(&sk_secret), "leaked sk in nested JSON: {leaves}");

        // Stringified JSON under non-sensitive key / top-level stringified JSON.
        let inner_json = json!({
            "details": format!("Bearer {secret} password={secret} {sk_secret}"),
            "apiKey": secret.clone(),
            "token_count": 128,
        })
        .to_string();
        let outer = json!({ "payload": inner_json.clone() });
        let redacted_outer = redact_sensitive_value(&outer);
        let outer_str = redacted_outer.to_string();
        prop_assert!(!outer_str.contains(&secret), "leaked secret in outer stringified JSON: {outer_str}");
        prop_assert!(!outer_str.contains(&sk_secret), "leaked sk in outer stringified JSON: {outer_str}");

        let redacted_top_str = redact_sensitive_value(&Value::String(inner_json));
        let top_str = redacted_top_str.to_string();
        prop_assert!(!top_str.contains(&secret), "leaked secret in top stringified JSON: {top_str}");
        prop_assert!(!top_str.contains(&sk_secret), "leaked sk in top stringified JSON: {top_str}");
    }

    #[test]
    fn prop_sensitive_key_case_and_separator_invariance(
        base in prop_oneof![
            Just(("api", "key")),
            Just(("client", "secret")),
            Just(("access", "token")),
            Just(("refresh", "token")),
            Just(("db", "password")),
            Just(("user", "passwd")),
        ],
        sep in prop_oneof![Just("_"), Just("-"), Just("")],
        upper_first in any::<bool>(),
        upper_second in any::<bool>(),
    ) {
        let p1 = if upper_first && !sep.is_empty() {
            base.0.to_ascii_uppercase()
        } else {
            base.0.to_string()
        };
        let mut p2 = base.1.to_string();
        if upper_second && !sep.is_empty() {
            p2 = p2.to_ascii_uppercase();
        } else if sep.is_empty() {
            // camelCase: capitalize first char of second segment
            let mut chars = p2.chars();
            if let Some(first) = chars.next() {
                p2 = format!("{}{}", first.to_ascii_uppercase(), chars.as_str());
            }
        }
        let candidate = format!("{p1}{sep}{p2}");
        prop_assert!(is_sensitive_key(&candidate), "missed sensitive key variant: {candidate}");
    }

    #[test]
    fn prop_harmless_metrics_preserved(
        metric in prop_oneof![
            Just("token_count"),
            Just("tokens_count"),
            Just("max_tokens"),
            Just("prompt_tokens"),
            Just("completion_tokens"),
            Just("total_tokens"),
            Just("tokens_used"),
            Just("token_len"),
        ],
        count in 0u64..100_000,
    ) {
        prop_assert!(!is_sensitive_key(metric));
        let val = json!({ metric: count });
        let redacted = redact_sensitive_value(&val);
        prop_assert_eq!(redacted[metric].as_u64(), Some(count));
    }
}
