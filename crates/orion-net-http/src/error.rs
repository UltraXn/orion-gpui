use thiserror::Error;

/// Specific error types encountered by the HTTP telemetry and polling client.
#[derive(Debug, Error)]
pub enum HttpError {
    #[error("HTTP request failed: {0}")]
    Request(String),

    #[error("Authentication failed: 401 Unauthorized (check DEADMAN_SECRET_KEY/ORION_SECRET_KEY)")]
    Unauthorized,

    #[error("Access forbidden: 403 Forbidden (check credentials/permissions)")]
    Forbidden,

    #[error("Request timed out: {0}")]
    Timeout(String),

    #[error("Gateway is offline or unreachable: {0}")]
    Offline(String),

    #[error("Gateway returned unexpected HTTP status {status}: {message}")]
    Status { status: u16, message: String },

    #[error("Failed to parse response payload: {0}")]
    Parse(String),

    #[error("Telemetry ingestion failed: {0}")]
    IngestFailed(String),
}

impl HttpError {
    /// Returns true if this error represents an authentication or authorization failure (401 or 403).
    pub fn is_auth_error(&self) -> bool {
        matches!(self, Self::Unauthorized | Self::Forbidden)
    }

    /// Returns true if this error represents a network, connectivity, or timeout failure.
    pub fn is_network_error(&self) -> bool {
        matches!(self, Self::Offline(_) | Self::Timeout(_) | Self::Request(_))
    }

    /// Returns true if this error is caused by invalid or broken JSON parsing.
    pub fn is_parse_error(&self) -> bool {
        matches!(self, Self::Parse(_))
    }

    /// Returns true if this error represents a request timeout.
    pub fn is_timeout(&self) -> bool {
        matches!(self, Self::Timeout(_))
    }

    /// Helper to sanitize error text and error messages from possible sensitive tokens.
    ///
    /// Redacts the value after every occurrence (case-insensitive) of `Bearer `,
    /// `token=`, `x-orion-key:` and `x-deadman-secret:`. Only that value range is
    /// replaced, never other text equal to it. Never panics on non-ASCII input.
    pub fn sanitize(msg: &str) -> String {
        const REDACTED: &str = "***REDACTED***";
        const PREFIXES: [&str; 4] = ["bearer ", "token=", "x-orion-key:", "x-deadman-secret:"];
        let is_value_end =
            |c: char| c.is_whitespace() || c == '"' || c == '\'' || c == ',' || c == '&';

        let mut result = msg.to_string();
        for prefix in PREFIXES {
            let mut from = 0;
            // `to_ascii_lowercase` keeps byte offsets aligned with `result`.
            while let Some(rel) = result[from..].to_ascii_lowercase().find(prefix) {
                let after_prefix = from + rel + prefix.len();
                // Header style "key: value".
                let start = after_prefix
                    + (result[after_prefix..].len()
                        - result[after_prefix..].trim_start_matches(' ').len());
                let end = result[start..]
                    .find(is_value_end)
                    .map_or(result.len(), |offset| start + offset);
                let value = &result[start..end];
                if value.is_empty() || value == REDACTED || value == "***" {
                    from = after_prefix;
                    continue;
                }
                result.replace_range(start..end, REDACTED);
                from = start + REDACTED.len();
            }
        }

        result
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// Q2-06: `to_lowercase()` cambia la longitud en bytes de 'İ'; no debe hacer panic.
    #[test]
    fn test_sanitize_unicode_does_not_panic_and_redacts() {
        // 10 × 'İ' = 20 bytes, que en minúsculas son 30: el índice cae fuera del texto.
        let out = HttpError::sanitize("İİİİİİİİİİ bearer fake");
        assert!(!out.contains("fake"), "{out}");
        let out = HttpError::sanitize("İİİİ token=fake_xyz");
        assert!(!out.contains("fake_xyz"), "{out}");
    }

    #[test]
    fn test_sanitize_redacts_every_occurrence() {
        let out = HttpError::sanitize("a?token=fake_one&b=1 then token=fake_two end");
        assert!(!out.contains("fake_one"), "{out}");
        assert!(!out.contains("fake_two"), "{out}");
        let out = HttpError::sanitize("Bearer fake_t1, retry with bearer fake_t2");
        assert!(
            !out.contains("fake_t1") && !out.contains("fake_t2"),
            "{out}"
        );
    }

    /// Un secreto corto no puede borrar ese texto en el resto del mensaje.
    #[test]
    fn test_sanitize_short_secret_only_replaces_value() {
        let out = HttpError::sanitize("Bearer a failed: bad gateway at area");
        assert_eq!(out, "Bearer ***REDACTED*** failed: bad gateway at area");
    }

    #[test]
    fn test_sanitize_header_style_value_with_space() {
        let out = HttpError::sanitize("x-orion-key: fake_header_secret rejected");
        assert!(!out.contains("fake_header_secret"), "{out}");
    }
}
