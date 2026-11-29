//! Strict UTF-8 character-safe truncation, formatting, and ring bounding helpers.

use serde_json::Value;

use crate::redaction::{redact_sensitive_text, redact_sensitive_value};

/// Default ellipsis marker for truncated text.
pub const DEFAULT_ELLIPSIS: &str = "…";

/// Truncates a string to at most `max_chars` Unicode scalar values without splitting multi-byte characters.
/// If truncated, appends `ellipsis`.
pub fn truncate_chars(s: &str, max_chars: usize, ellipsis: &str) -> String {
    let char_count = s.chars().count();
    if char_count <= max_chars {
        return s.to_string();
    }

    let truncated: String = s.chars().take(max_chars).collect();
    format!("{truncated}{ellipsis}")
}

/// Truncates a tool call argument JSON value to a single-line compact preview string,
/// with sensitive values redacted.
pub fn truncate_tool_args_preview(args: &Value, max_chars: usize) -> String {
    let redacted = redact_sensitive_value(args);
    match &redacted {
        Value::Null => "{}".to_string(),
        Value::Object(map) if map.is_empty() => "{}".to_string(),
        Value::String(s) => truncate_chars(s.trim(), max_chars, DEFAULT_ELLIPSIS),
        _ => {
            let compact = serde_json::to_string(&redacted).unwrap_or_else(|_| "{}".to_string());
            truncate_chars(&compact, max_chars, DEFAULT_ELLIPSIS)
        }
    }
}

/// Truncates an optional tool call result JSON value to a single-line compact preview string,
/// with sensitive values redacted.
pub fn truncate_tool_result_preview(result: Option<&Value>, max_chars: usize) -> String {
    let redacted = result.map(redact_sensitive_value);
    match redacted.as_ref() {
        None | Some(Value::Null) => "null".to_string(),
        Some(Value::String(s)) => truncate_chars(s.trim(), max_chars, DEFAULT_ELLIPSIS),
        Some(Value::Object(map)) if map.is_empty() => "{}".to_string(),
        Some(Value::Array(arr)) if arr.is_empty() => "[]".to_string(),
        Some(val) => {
            let compact = serde_json::to_string(val).unwrap_or_else(|_| "{}".to_string());
            truncate_chars(&compact, max_chars, DEFAULT_ELLIPSIS)
        }
    }
}

/// Formats a tool call argument JSON value to pretty-printed multiline JSON with sensitive values redacted,
/// bounded safely by `max_chars` UTF-8 characters.
pub fn format_tool_args_pretty(args: &Value, max_chars: usize) -> String {
    let redacted = redact_sensitive_value(args);
    match &redacted {
        Value::Null => "{}".to_string(),
        Value::Object(map) if map.is_empty() => "{}".to_string(),
        Value::String(s) => {
            if let Ok(parsed) = serde_json::from_str::<Value>(s.trim())
                && (parsed.is_object() || parsed.is_array())
                && let Ok(pretty) = serde_json::to_string_pretty(&parsed)
            {
                return truncate_chars(&pretty, max_chars, DEFAULT_ELLIPSIS);
            }
            truncate_chars(s, max_chars, DEFAULT_ELLIPSIS)
        }
        _ => match serde_json::to_string_pretty(&redacted) {
            Ok(pretty) => truncate_chars(&pretty, max_chars, DEFAULT_ELLIPSIS),
            Err(_) => "{}".to_string(),
        },
    }
}

/// Formats an optional tool call result JSON value to pretty-printed multiline string or JSON,
/// with sensitive values redacted, bounded safely by `max_chars` UTF-8 characters.
pub fn format_tool_result_pretty(result: Option<&Value>, max_chars: usize) -> String {
    let redacted = result.map(redact_sensitive_value);
    match redacted.as_ref() {
        None | Some(Value::Null) => "null".to_string(),
        Some(Value::String(s)) => {
            let trimmed = s.trim();
            let is_json = (trimmed.starts_with('{') && trimmed.ends_with('}'))
                || (trimmed.starts_with('[') && trimmed.ends_with(']'));
            if is_json
                && let Ok(val) = serde_json::from_str::<Value>(trimmed)
                && (val.is_object() || val.is_array())
                && let Ok(pretty) = serde_json::to_string_pretty(&val)
            {
                return truncate_chars(&pretty, max_chars, DEFAULT_ELLIPSIS);
            }
            truncate_chars(s, max_chars, DEFAULT_ELLIPSIS)
        }
        Some(Value::Object(map)) if map.is_empty() => "{}".to_string(),
        Some(Value::Array(arr)) if arr.is_empty() => "[]".to_string(),
        Some(val) => match serde_json::to_string_pretty(val) {
            Ok(pretty) => truncate_chars(&pretty, max_chars, DEFAULT_ELLIPSIS),
            Err(_) => "{}".to_string(),
        },
    }
}

/// Single-line preview of a tool error message: secrets masked, bounded by `max_chars`.
pub fn tool_error_preview(error: &str, max_chars: usize) -> String {
    truncate_chars(
        &redact_sensitive_text(error.trim()),
        max_chars,
        DEFAULT_ELLIPSIS,
    )
}

/// Keeps at most `max_items` elements from the end (newest) of a slice.
pub fn truncate_ring_items<T: Clone>(items: &[T], max_items: usize) -> Vec<T> {
    if items.len() <= max_items {
        items.to_vec()
    } else {
        items[items.len() - max_items..].to_vec()
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;

    #[test]
    fn test_truncate_chars_multibyte_safe() {
        let text = "Orion ☕ ⚠️ 🚀 Assistant";
        assert_eq!(truncate_chars(text, 10, "…"), "Orion ☕ ⚠️…");
        assert_eq!(truncate_chars(text, 50, "…"), text);
        assert_eq!(truncate_chars(text, 0, "…"), "…");
    }

    #[test]
    fn test_truncate_chars_cjk_and_emojis() {
        // CJK characters (3 bytes each) and emojis (4 bytes each)
        let cjk = "こんにちは世界！你好世界！안녕하세요!";
        assert_eq!(truncate_chars(cjk, 5, "…"), "こんにちは…");
        assert_eq!(truncate_chars(cjk, 0, "…"), "…");

        let emojis = "🔥🦀⚡🎮🛰️";
        let truncated_emojis = truncate_chars(emojis, 3, "…");
        assert!(truncated_emojis.ends_with('…'));
        assert_eq!(truncated_emojis.chars().count(), 4); // 3 chars + ellipsis
    }

    #[test]
    fn test_truncate_chars_empty_string() {
        assert_eq!(truncate_chars("", 0, "…"), "");
        assert_eq!(truncate_chars("", 10, "…"), "");
    }

    #[test]
    fn test_truncate_tool_args_preview_redacts_sensitive() {
        let args = json!({
            "token": "fake_session_token_12345",
            "normal_param": "hello"
        });
        let preview = truncate_tool_args_preview(&args, 100);
        assert!(!preview.contains("fake_session_token_12345"));
        assert!(preview.contains("[REDACTED]"));
        assert!(preview.contains("normal_param"));
    }

    #[test]
    fn test_format_tool_args_pretty_and_truncate() {
        let args = json!({
            "service": "aws",
            "api_key": "AKIAIOSFODNN7EXAMPLE",
            "region": "us-east-1"
        });
        let pretty = format_tool_args_pretty(&args, 1000);
        assert!(pretty.contains("[REDACTED]"));
        assert!(!pretty.contains("AKIAIOSFODNN7EXAMPLE"));
        assert!(pretty.contains("\"region\": \"us-east-1\""));

        // Truncation limit on pretty json
        let short = format_tool_args_pretty(&args, 20);
        assert!(short.ends_with(DEFAULT_ELLIPSIS));
    }

    #[test]
    fn test_format_tool_result_pretty_json_and_string() {
        let res_obj = json!({ "status": 200, "data": { "id": "abc-123" } });
        let pretty = format_tool_result_pretty(Some(&res_obj), 500);
        assert!(pretty.contains("\"status\": 200"));
        assert!(pretty.contains("\"id\": \"abc-123\""));

        let res_str = json!("Simple single line string result");
        assert_eq!(
            format_tool_result_pretty(Some(&res_str), 100),
            "Simple single line string result"
        );

        assert_eq!(format_tool_result_pretty(None, 100), "null");
    }

    #[test]
    fn test_truncate_ring_items() {
        let items = vec![1, 2, 3, 4, 5, 6, 7];
        assert_eq!(truncate_ring_items(&items, 3), vec![5, 6, 7]);
        assert_eq!(truncate_ring_items(&items, 10), items);
    }
}
