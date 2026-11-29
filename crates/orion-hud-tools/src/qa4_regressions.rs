//! QA-4 regressions for `orion-hud-tools` (Q4-03, Q4-16). Written RED-first.

use serde_json::json;

use crate::redaction::{REDACTED_PLACEHOLDER, is_sensitive_key, redact_sensitive_json};
use crate::truncation::{
    format_tool_args_pretty, format_tool_result_pretty, truncate_tool_args_preview,
    truncate_tool_result_preview,
};

// Q4-03: tool results must be redacted like the args are.
#[test]
fn q4_03_tool_result_preview_and_pretty_are_redacted() {
    let result = json!({ "session": { "refresh_token": "fake_x_refresh_value" }, "ok": true });
    let preview = truncate_tool_result_preview(Some(&result), 500);
    let pretty = format_tool_result_pretty(Some(&result), 2000);
    assert!(
        !preview.contains("fake_x_refresh_value"),
        "preview leaked: {preview}"
    );
    assert!(
        !pretty.contains("fake_x_refresh_value"),
        "pretty leaked: {pretty}"
    );
    assert!(preview.contains(REDACTED_PLACEHOLDER));

    // Stringified JSON results too.
    let as_text = json!(r#"{"access_token":"fake_y_access_value"}"#);
    assert!(!truncate_tool_result_preview(Some(&as_text), 500).contains("fake_y_access_value"));
    assert!(!format_tool_result_pretty(Some(&as_text), 2000).contains("fake_y_access_value"));
}

// Q4-16: camelCase keys, extra patterns and objects under a sensitive key.
#[test]
fn q4_16_camel_case_and_extra_patterns_are_sensitive() {
    for key in [
        "accessToken",
        "clientSecret",
        "refreshToken",
        "authToken",
        "privateKey",
        "sessionToken",
        "apiToken",
        "pwd",
        "passphrase",
        "cookie",
        "set-cookie",
    ] {
        assert!(is_sensitive_key(key), "{key} must be sensitive");
    }
    for key in ["tokenCount", "maxTokens", "username", "windowTitle"] {
        assert!(!is_sensitive_key(key), "{key} must not be sensitive");
    }
}

#[test]
fn q4_16_every_leaf_under_a_sensitive_key_is_redacted() {
    let input = json!({
        "credentials": { "username": "nero", "pw": "fake-hunter2-value", "nested": [1, "fake-n"] },
        "safe": { "pw": "visible" }
    });
    let out = redact_sensitive_json(&input);
    let text = out.to_string();
    assert!(!text.contains("fake-hunter2-value"), "{text}");
    assert!(!text.contains("fake-n"), "{text}");
    assert!(!text.contains("nero"), "{text}");
    assert_eq!(out["safe"]["pw"], "visible");
}

#[test]
fn q4_16_free_text_bearer_tokens_are_redacted() {
    let args = json!("curl -H 'Authorization: Bearer fake_abcdefghijklmnopqrstuvwxyz' https://x");
    let preview = truncate_tool_args_preview(&args, 500);
    let pretty = format_tool_args_pretty(&args, 500);
    assert!(
        !preview.contains("fake_abcdefghijklmnopqrstuvwxyz"),
        "{preview}"
    );
    assert!(
        !pretty.contains("fake_abcdefghijklmnopqrstuvwxyz"),
        "{pretty}"
    );
    assert!(preview.contains("https://x"));
}
