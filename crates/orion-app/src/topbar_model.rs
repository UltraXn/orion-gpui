//! Pure view-model helpers for the OrionXn HUD top control bar (canon-violet-v2).

use orion_config::i18n::{I18n, I18nKey};
use orion_protocol::voice::{ConnectionStatus, ListeningMode};
use orion_theme::{Color, OrionTheme};

/// Descriptor for one option in the 3-way microphone segmented control.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct MicSegment {
    pub mode: ListeningMode,
    pub active: bool,
}

/// Returns the 3 microphone segments in canonical order with exactly one marked active.
pub fn mic_segments(active_mode: ListeningMode) -> [MicSegment; 3] {
    [
        MicSegment {
            mode: ListeningMode::Continuous,
            active: active_mode == ListeningMode::Continuous,
        },
        MicSegment {
            mode: ListeningMode::PushToTalk,
            active: active_mode == ListeningMode::PushToTalk,
        },
        MicSegment {
            mode: ListeningMode::Muted,
            active: active_mode == ListeningMode::Muted,
        },
    ]
}

/// Resolves the brand state color for a given connection status.
pub fn connection_tone(status: &ConnectionStatus, theme: &OrionTheme) -> Color {
    match status {
        ConnectionStatus::Connected => theme.brand.ok,
        ConnectionStatus::Connecting | ConnectionStatus::Reconnecting => theme.brand.warn,
        ConnectionStatus::Failed { .. } => theme.brand.bad,
        ConnectionStatus::Disconnected => theme.brand.muted,
    }
}

/// Formats `DesktopConfig.voice_gateway_url` for the top bar badge, strictly stripping
/// credentials (`user:pass@`), path (`/ws/voice`), query (`?token=...`), and fragments.
///
/// Returns `None` if the input is not a valid `ws://` or `wss://` URL with a non-empty host.
pub fn format_gateway_badge(raw_url: &str) -> Option<String> {
    let trimmed = raw_url.trim();
    let (scheme, rest) = if let Some(r) = trimmed.strip_prefix("wss://") {
        ("wss", r)
    } else {
        let r = trimmed.strip_prefix("ws://")?;
        ("ws", r)
    };

    // Cut off path, query, and fragment first.
    let authority_end = rest.find(['/', '?', '#']).unwrap_or(rest.len());
    let authority = &rest[..authority_end];

    // Strip any embedded userinfo (`user:pass@`).
    let host_port = match authority.rfind('@') {
        Some(idx) => &authority[idx + 1..],
        None => authority,
    };

    if host_port.is_empty() {
        return None;
    }

    Some(format!("{scheme}://{host_port}"))
}

/// Formats the configured push-to-talk key for the `<kbd>` pill.
pub fn format_ptt_kbd_label(ptt_key: &str, i18n: &I18n) -> String {
    let trimmed = ptt_key.trim();
    if trimmed.is_empty() || trimmed.eq_ignore_ascii_case("space") {
        i18n.t(I18nKey::KbdSpace).to_string()
    } else {
        trimmed.to_string()
    }
}
