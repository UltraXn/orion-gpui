//! Minimal emulation of Python's `json.dumps(obj)` output (default arguments):
//! `", "` / `": "` separators and `ensure_ascii=True` escaping.
//!
//! The mocks use it so the bytes on the wire look like `voice_gateway.py`, instead of
//! re-serializing the Rust types the client deserializes (a tautological round trip).

use serde_json::Value;

/// Serializes an object with its keys in the given order (Python dicts keep insertion order).
pub fn dumps_object(pairs: &[(&str, Value)]) -> String {
    let mut out = String::from("{");
    for (i, (key, value)) in pairs.iter().enumerate() {
        if i > 0 {
            out.push_str(", ");
        }
        push_string(&mut out, key);
        out.push_str(": ");
        push_value(&mut out, value);
    }
    out.push('}');
    out
}

/// Serializes any JSON value like `json.dumps` (nested object keys in map order).
pub fn dumps(value: &Value) -> String {
    let mut out = String::new();
    push_value(&mut out, value);
    out
}

fn push_value(out: &mut String, value: &Value) {
    match value {
        Value::Null => out.push_str("null"),
        Value::Bool(b) => out.push_str(if *b { "true" } else { "false" }),
        Value::Number(n) => out.push_str(&n.to_string()),
        Value::String(s) => push_string(out, s),
        Value::Array(items) => {
            out.push('[');
            for (i, item) in items.iter().enumerate() {
                if i > 0 {
                    out.push_str(", ");
                }
                push_value(out, item);
            }
            out.push(']');
        }
        Value::Object(map) => {
            out.push('{');
            for (i, (k, v)) in map.iter().enumerate() {
                if i > 0 {
                    out.push_str(", ");
                }
                push_string(out, k);
                out.push_str(": ");
                push_value(out, v);
            }
            out.push('}');
        }
    }
}

fn push_string(out: &mut String, s: &str) {
    out.push('"');
    for c in s.chars() {
        match c {
            '"' => out.push_str("\\\""),
            '\\' => out.push_str("\\\\"),
            '\n' => out.push_str("\\n"),
            '\r' => out.push_str("\\r"),
            '\t' => out.push_str("\\t"),
            '\u{08}' => out.push_str("\\b"),
            '\u{0C}' => out.push_str("\\f"),
            c if c.is_ascii() && !c.is_ascii_control() => out.push(c),
            c => {
                let mut units = [0u16; 2];
                for unit in c.encode_utf16(&mut units) {
                    out.push_str(&format!("\\u{unit:04x}"));
                }
            }
        }
    }
    out.push('"');
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;

    #[test]
    fn matches_python_json_dumps_format() {
        // python -c 'import json; print(json.dumps({"type": "transcription", "speaker": "User", "text": "¿Hola? 🚀\n"}))'
        assert_eq!(
            dumps_object(&[
                ("type", json!("transcription")),
                ("speaker", json!("User")),
                ("text", json!("¿Hola? 🚀\n")),
            ]),
            r#"{"type": "transcription", "speaker": "User", "text": "\u00bfHola? \ud83d\ude80\n"}"#
        );
        assert_eq!(dumps(&json!([1, null, true])), "[1, null, true]");
        assert_eq!(dumps(&json!({"a": {"b": "c"}})), r#"{"a": {"b": "c"}}"#);
    }
}
