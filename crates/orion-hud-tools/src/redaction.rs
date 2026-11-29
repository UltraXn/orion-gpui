//! Sensitive value redaction for tool call arguments and event payloads.
//!
//! Enforces zero-leak security for authentication credentials, API keys, tokens,
//! and passwords before they are rendered in the UI or stored in event previews.

use std::sync::LazyLock;

use regex::Regex;
use serde_json::{Map, Value};

/// Default placeholder used for redacted sensitive values.
pub const REDACTED_PLACEHOLDER: &str = "[REDACTED]";

/// Standard sensitive key keywords (checked case-insensitively).
pub const SENSITIVE_KEY_PATTERNS: &[&str] = &[
    "token",
    "password",
    "passwd",
    "secret",
    "api_key",
    "apikey",
    "access_token",
    "refresh_token",
    "auth",
    "authorization",
    "credential",
    "credentials",
    "private_key",
    "privkey",
    "session_id",
    "bearer",
    "pwd",
    "passphrase",
    "cookie",
    "set_cookie",
    // Spanish (FIX-15 M-4).
    "contraseña",
    "contrasena",
    "clave",
];

/// Free-text secrets: `Bearer <tok>`, `sk-…` keys and `token=…` / `password: …` pairs.
static FREE_TEXT_SECRET: LazyLock<Regex> = LazyLock::new(|| {
    Regex::new(
        r#"(?i)(?P<bearer>\bbearer\s+)\S+|(?P<sk>\bsk-)[A-Za-z0-9_-]{16,}|(?P<kv>(?:token|secret|password|passwd|pwd|api[_-]?key|contrase(?:ñ|n)a|clave)\s*[=:]\s*)[^\s,;&'"]+"#,
    )
    .expect("static secret pattern compiles")
});

/// Normalizes a key: `camelCase` → `camel_case`, `-` → `_`, lowercase.
fn normalize_key(key: &str) -> String {
    let mut out = String::with_capacity(key.len() + 4);
    let mut prev_lower = false;
    for ch in key.chars() {
        if ch.is_ascii_uppercase() && prev_lower {
            out.push('_');
        }
        prev_lower = ch.is_ascii_lowercase() || ch.is_ascii_digit();
        out.push(if ch == '-' {
            '_'
        } else {
            ch.to_ascii_lowercase()
        });
    }
    out
}

/// Checks whether a JSON key represents a sensitive field.
///
/// Avoids false positives on harmless metrics such as `token_count` or `tokens_used`.
pub fn is_sensitive_key(key: &str) -> bool {
    // `PassWord` must still match `password`, `apiKey` must match `api_key`: check the
    // plain lowercase form and the camelCase-split form.
    let plain = key.to_ascii_lowercase().replace('-', "_");
    let camel = normalize_key(key);
    is_sensitive_normalized(&plain) || (camel != plain && is_sensitive_normalized(&camel))
}

fn is_sensitive_normalized(normalized: &str) -> bool {
    // Exact matches
    for pattern in SENSITIVE_KEY_PATTERNS {
        if normalized == *pattern {
            return true;
        }
    }

    // Ignore known non-sensitive metric names that include the word 'token'
    if normalized.contains("token_count")
        || normalized.contains("tokens_count")
        || normalized.contains("max_token")
        || normalized.contains("token_len")
        || normalized.contains("tokens_used")
        || normalized.contains("max_tokens")
        || normalized.contains("prompt_tokens")
        || normalized.contains("completion_tokens")
        || normalized.contains("total_tokens")
    {
        return false;
    }

    // Suffix checks: e.g. `client_secret`, `db_password`, `user_token`, `admin_api_key`
    if normalized.ends_with("_token")
        || normalized.ends_with("_secret")
        || normalized.ends_with("_password")
        || normalized.ends_with("_passwd")
        || normalized.ends_with("_api_key")
        || normalized.ends_with("_apikey")
        || (normalized.ends_with("_key")
            && (normalized.contains("api")
                || normalized.contains("secret")
                || normalized.contains("auth")
                || normalized.contains("priv")))
        || (normalized.starts_with("auth_") && !normalized.contains("method"))
        || normalized.starts_with("secret_")
    {
        return true;
    }

    false
}

/// Recursively traverses a JSON value and redacts any value associated with a sensitive key.
///
/// If a sensitive key holds a nested container (object or array), traversal descends
/// into children so internal structure is preserved while sensitive leaves are replaced.
pub fn redact_sensitive_json(value: &Value) -> Value {
    match value {
        Value::Object(map) => {
            let mut redacted_map = Map::with_capacity(map.len());
            for (k, v) in map {
                if is_sensitive_key(k) {
                    // Everything under a sensitive key is secret (e.g. `credentials.pw`):
                    // keep the structure, replace every scalar leaf.
                    redacted_map.insert(k.clone(), redact_all_leaves(v));
                } else {
                    redacted_map.insert(k.clone(), redact_sensitive_json(v));
                }
            }
            Value::Object(redacted_map)
        }
        Value::Array(arr) => {
            let redacted_arr = arr.iter().map(redact_sensitive_json).collect();
            Value::Array(redacted_arr)
        }
        other => other.clone(),
    }
}

/// Replaces every scalar leaf with [`REDACTED_PLACEHOLDER`], preserving containers.
fn redact_all_leaves(value: &Value) -> Value {
    match value {
        Value::Object(map) => Value::Object(
            map.iter()
                .map(|(k, v)| (k.clone(), redact_all_leaves(v)))
                .collect(),
        ),
        Value::Array(arr) => Value::Array(arr.iter().map(redact_all_leaves).collect()),
        _ => Value::String(REDACTED_PLACEHOLDER.to_string()),
    }
}

/// Masks secrets inside free text (`Bearer …`, `sk-…`, `token=…`, `password: …`).
pub fn redact_sensitive_text(text: &str) -> String {
    FREE_TEXT_SECRET
        .replace_all(text, |caps: &regex::Captures<'_>| {
            let prefix = caps
                .name("bearer")
                .or_else(|| caps.name("sk"))
                .or_else(|| caps.name("kv"))
                .map_or("", |m| m.as_str());
            format!("{prefix}{REDACTED_PLACEHOLDER}")
        })
        .into_owned()
}

/// Redacts sensitive values in any JSON value, parsing embedded stringified JSON if present.
pub fn redact_sensitive_value(value: &Value) -> Value {
    match value {
        Value::String(s) => {
            let trimmed = s.trim();
            let is_json = (trimmed.starts_with('{') && trimmed.ends_with('}'))
                || (trimmed.starts_with('[') && trimmed.ends_with(']'));
            if is_json
                && let Ok(parsed) = serde_json::from_str::<Value>(trimmed)
                && (parsed.is_object() || parsed.is_array())
            {
                let redacted = redact_sensitive_json(&redact_strings(&parsed));
                return Value::String(
                    serde_json::to_string(&redacted)
                        .unwrap_or_else(|_| REDACTED_PLACEHOLDER.to_string()),
                );
            }
            Value::String(redact_sensitive_text(s))
        }
        other => redact_sensitive_json(&redact_strings(other)),
    }
}

/// Applies [`redact_sensitive_text`] (and embedded JSON redaction) to every string leaf.
fn redact_strings(value: &Value) -> Value {
    match value {
        Value::String(_) => redact_sensitive_value(value),
        Value::Array(arr) => Value::Array(arr.iter().map(redact_strings).collect()),
        Value::Object(map) => Value::Object(
            map.iter()
                .map(|(k, v)| (k.clone(), redact_strings(v)))
                .collect(),
        ),
        other => other.clone(),
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;

    #[test]
    fn test_is_sensitive_key_matches() {
        assert!(is_sensitive_key("token"));
        assert!(is_sensitive_key("TOKEN"));
        assert!(is_sensitive_key("password"));
        assert!(is_sensitive_key("PassWord"));
        assert!(is_sensitive_key("api_key"));
        assert!(is_sensitive_key("apiKey"));
        assert!(is_sensitive_key("api-key"));
        assert!(is_sensitive_key("secret"));
        assert!(is_sensitive_key("client_secret"));
        assert!(is_sensitive_key("access_token"));
        assert!(is_sensitive_key("refresh-token"));
        assert!(is_sensitive_key("db_password"));
        assert!(is_sensitive_key("private_key"));

        // Harmless metric names should NOT be flagged
        assert!(!is_sensitive_key("token_count"));
        assert!(!is_sensitive_key("prompt_tokens"));
        assert!(!is_sensitive_key("max_tokens"));
        assert!(!is_sensitive_key("username"));
        assert!(!is_sensitive_key("endpoint"));
    }

    #[test]
    fn test_redact_sensitive_json_nested() {
        let input = json!({
            "service": "openai",
            "auth": {
                "api_key": "fake-sk-1234567890abcdef",
                "nested_profile": {
                    "password": "super_secret_pw",
                    "safe_field": 42
                }
            },
            "tokens": [
                { "token": "tok_1", "role": "admin" },
                { "token": "tok_2", "role": "user" }
            ],
            "metrics": {
                "token_count": 1500
            }
        });

        let redacted = redact_sensitive_json(&input);

        assert_eq!(redacted["service"], "openai");
        assert_eq!(redacted["auth"]["api_key"], REDACTED_PLACEHOLDER);
        assert_eq!(
            redacted["auth"]["nested_profile"]["password"],
            REDACTED_PLACEHOLDER
        );
        // Q4-16: every leaf under a sensitive key (`auth`) is redacted.
        assert_eq!(
            redacted["auth"]["nested_profile"]["safe_field"],
            REDACTED_PLACEHOLDER
        );
        assert_eq!(redacted["tokens"][0]["token"], REDACTED_PLACEHOLDER);
        assert_eq!(redacted["tokens"][0]["role"], "admin");
        assert_eq!(redacted["tokens"][1]["token"], REDACTED_PLACEHOLDER);
        assert_eq!(redacted["metrics"]["token_count"], 1500);
    }

    #[test]
    fn test_redact_embedded_json_string() {
        let inner = r#"{"password":"secret123","user":"orion"}"#;
        let val = Value::String(inner.to_string());
        let redacted = redact_sensitive_value(&val);

        if let Value::String(s) = redacted {
            assert!(s.contains(REDACTED_PLACEHOLDER));
            assert!(!s.contains("secret123"));
            assert!(s.contains("orion"));
        } else {
            panic!("Expected Value::String");
        }
    }
}
