use std::time::Duration;
use url::Url;

/// Configuration for the Orion Voice Gateway WebSocket client.
#[derive(Clone)]
pub struct OrionWsConfig {
    /// WebSocket server URL (e.g. `ws://127.0.0.1:8765/ws/voice`).
    pub url: String,
    /// Optional Bearer authentication token.
    pub auth_token: Option<String>,
    /// Fallback to `?token=` query parameter instead of Authorization header.
    /// Only used if explicitly enabled; default is false.
    pub use_query_token_fallback: bool,
    /// Initial backoff delay before reconnecting. Default 500ms.
    pub initial_backoff: Duration,
    /// Maximum backoff delay cap. Default 10s.
    pub max_backoff: Duration,
    /// Exponential backoff multiplier. Default 2.0.
    pub backoff_multiplier: f64,
    /// Whether to apply random jitter (+/- 20%) to backoff delays. Default true.
    /// The jittered delay is still capped at `max_backoff`.
    pub enable_jitter: bool,
    /// Periodic keepalive ping interval. Default 15s. A session with a pending ping and
    /// no inbound frame for twice this interval is considered dead and reconnects; each
    /// outgoing frame must also be written within this interval.
    pub ping_interval: Duration,
    /// Maximum time for TCP connect + WebSocket handshake. Default 5s. Timing out is a
    /// retryable failure (backoff and reconnect).
    pub connect_timeout: Duration,
    /// Bounded channel capacity for outgoing mic PCM frames (16kHz). Default 128 chunks (~2.5s-5s of audio).
    pub audio_in_capacity: usize,
    /// Bounded channel capacity for incoming speaker PCM frames (24kHz). Default 256 chunks.
    pub audio_out_capacity: usize,
    /// Bounded channel capacity for outgoing commands. Default 64.
    pub command_capacity: usize,
    /// Broadcast channel capacity for incoming VoiceServerEvents. Default 256.
    pub event_capacity: usize,
}

impl Default for OrionWsConfig {
    fn default() -> Self {
        Self {
            url: "ws://127.0.0.1:8765/ws/voice".to_string(),
            auth_token: None,
            use_query_token_fallback: false,
            initial_backoff: Duration::from_millis(500),
            max_backoff: Duration::from_secs(10),
            backoff_multiplier: 2.0,
            enable_jitter: true,
            ping_interval: Duration::from_secs(15),
            connect_timeout: Duration::from_secs(5),
            audio_in_capacity: 128,
            audio_out_capacity: 256,
            command_capacity: 64,
            event_capacity: 256,
        }
    }
}

impl std::fmt::Debug for OrionWsConfig {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("OrionWsConfig")
            .field("url", &sanitize_url_for_logging(&self.url))
            .field(
                "auth_token",
                &self.auth_token.as_ref().map(|_| "[REDACTED]"),
            )
            .field("use_query_token_fallback", &self.use_query_token_fallback)
            .field("initial_backoff", &self.initial_backoff)
            .field("max_backoff", &self.max_backoff)
            .field("backoff_multiplier", &self.backoff_multiplier)
            .field("enable_jitter", &self.enable_jitter)
            .field("ping_interval", &self.ping_interval)
            .field("connect_timeout", &self.connect_timeout)
            .field("audio_in_capacity", &self.audio_in_capacity)
            .field("audio_out_capacity", &self.audio_out_capacity)
            .field("command_capacity", &self.command_capacity)
            .field("event_capacity", &self.event_capacity)
            .finish()
    }
}

impl OrionWsConfig {
    /// Delay before the next reconnect attempt: `backoff`, jittered if enabled, and
    /// never above `max_backoff`.
    pub fn reconnect_delay(&self, backoff: Duration) -> Duration {
        let delay = if self.enable_jitter {
            apply_jitter(backoff)
        } else {
            backoff
        };
        delay.min(self.max_backoff)
    }
}

/// Sanitizes URL strings to prevent leaking secret tokens in logs and traces.
pub fn sanitize_url_for_logging(raw_url: &str) -> String {
    if let Ok(mut parsed) = Url::parse(raw_url) {
        if parsed.password().is_some() {
            let _ = parsed.set_password(Some("[REDACTED]"));
        }
        let has_sensitive_query = parsed.query_pairs().any(|(k, _)| is_sensitive_key(&k));
        if has_sensitive_query {
            let pairs: Vec<(String, String)> = parsed
                .query_pairs()
                .map(|(k, v)| {
                    if is_sensitive_key(&k) {
                        (k.into_owned(), "[REDACTED]".to_string())
                    } else {
                        (k.into_owned(), v.into_owned())
                    }
                })
                .collect();

            parsed.set_query(None);
            let mut query_builder = parsed.query_pairs_mut();
            for (k, v) in pairs {
                query_builder.append_pair(&k, &v);
            }
        }
        parsed.to_string()
    } else {
        mask_raw_token(raw_url)
    }
}

/// Case-insensitive check for sensitive credentials in query keys.
pub fn is_sensitive_key(k: &str) -> bool {
    k.eq_ignore_ascii_case("token")
        || k.eq_ignore_ascii_case("auth")
        || k.eq_ignore_ascii_case("key")
        || k.eq_ignore_ascii_case("secret")
        || k.eq_ignore_ascii_case("api_key")
        || k.eq_ignore_ascii_case("apikey")
}

/// Masks raw token or credential strings if URL parsing is not possible or for raw logs.
pub fn mask_raw_token(s: &str) -> String {
    let mut result = s.to_string();
    let sensitive_keys = ["token=", "auth=", "key=", "secret=", "bearer "];
    for key in sensitive_keys {
        let mut search_idx = 0;
        while let Some(rel_pos) = result[search_idx..].to_ascii_lowercase().find(key) {
            let pos = search_idx + rel_pos;
            let val_start = pos + key.len();
            let val_end = result[val_start..]
                .find(['&', ' ', ';', '"', '\''])
                .map(|offset| val_start + offset)
                .unwrap_or(result.len());

            let current_slice = &result[val_start..val_end];
            if current_slice == "[REDACTED]" || current_slice == "%5BREDACTED%5D" {
                search_idx = val_end;
                continue;
            }
            result.replace_range(val_start..val_end, "[REDACTED]");
            search_idx = val_start + "[REDACTED]".len();
        }
    }
    result
}

/// Applies pseudo-random jitter (+/- 20%) to a reconnection delay.
/// This prevents synchronized reconnect storms (thundering herd) against Orion Voice Gateway.
pub fn apply_jitter(duration: Duration) -> Duration {
    let nanos = duration.as_nanos();
    if nanos == 0 {
        return duration;
    }
    let factor = random_jitter_factor();
    let jittered_nanos = (nanos as f64 * factor) as u128;
    let secs = jittered_nanos / 1_000_000_000;
    if secs > u64::MAX as u128 {
        return Duration::MAX;
    }
    let subsec_nanos = (jittered_nanos % 1_000_000_000) as u32;
    Duration::new(secs as u64, subsec_nanos)
}

/// Pseudo-random factor in `[0.8, 1.2]`. Not cryptographic and not clock-based: each
/// `RandomState` carries fresh random SipHash keys (seeded per thread by the OS and
/// advanced on every call), so consecutive calls and separate processes decorrelate.
fn random_jitter_factor() -> f64 {
    use std::hash::{BuildHasher, Hasher};
    let bits = std::collections::hash_map::RandomState::new()
        .build_hasher()
        .finish();
    let unit = (bits >> 11) as f64 / (1u64 << 53) as f64;
    0.8 + 0.4 * unit
}

#[cfg(test)]
mod tests {
    use super::*;

    /// Q2-10: el jitter nunca lleva la espera por encima de `max_backoff`.
    #[test]
    fn test_reconnect_delay_never_exceeds_max_backoff() {
        let config = OrionWsConfig {
            max_backoff: Duration::from_secs(10),
            enable_jitter: true,
            ..Default::default()
        };
        for _ in 0..1000 {
            let d = config.reconnect_delay(Duration::from_secs(10));
            assert!(d <= Duration::from_secs(10), "espera {d:?} > max_backoff");
            assert!(d >= Duration::from_secs(8));
        }
    }

    #[test]
    fn test_jitter_factor_is_not_constant() {
        let first = random_jitter_factor();
        assert!((0.8..=1.2).contains(&first));
        assert!(
            (0..50).any(|_| random_jitter_factor() != first),
            "el factor de jitter no varía entre llamadas"
        );
    }

    #[test]
    fn test_debug_includes_connect_timeout() {
        let debug = format!("{:?}", OrionWsConfig::default());
        assert!(debug.contains("connect_timeout"));
    }
}
