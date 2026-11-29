//! OrionXn GPUI Desktop HUD Client.
//!
//! Root application crate assembling the full Pilar 3 architecture:
//! - GPUI native DirectX 12 hardware-accelerated presentation layer
//! - Dual audio engine (16kHz mic capture + 24kHz speaker playback with <10ms instant barge-in flush)
//! - Non-blocking asynchronous bridge between UI and background Tokio runtime
//! - Real-time telemetry, mood, tools/transcript, and UI automation drawers

pub mod app;
pub mod bridge;
pub mod cli;
pub mod controls;
pub mod events;
pub mod footer;
pub mod hotkeys;
pub mod layout;
pub mod os_approval;
pub mod settings_panel;
pub mod toast_manager;
pub mod topbar_model;
pub mod tray;
mod voice_trace;

#[cfg(test)]
mod qa4_regressions;
#[cfg(test)]
mod tests;

use orion_config::config::DesktopConfig;
use orion_config::i18n::MicModeKind;
use orion_protocol::voice::ListeningMode;
use orion_state::store::OrionHudStore;

/// Maps the configured microphone mode to the protocol listening mode.
pub fn listening_mode_from_config(kind: MicModeKind) -> ListeningMode {
    match kind {
        MicModeKind::Continuous => ListeningMode::Continuous,
        MicModeKind::PushToTalk => ListeningMode::PushToTalk,
        MicModeKind::Muted => ListeningMode::Muted,
    }
}

/// Builds the store the app starts with, applying `--mic-mode` / `--voice` (QA-4 Q4-01).
///
/// The bridge reads the initial microphone mode from this store, so `muted` here means
/// the capture starts muted: nothing is sent to the gateway until the user unmutes.
pub fn build_initial_store(config: &DesktopConfig) -> OrionHudStore {
    let store = OrionHudStore::new();
    store.set_listening_mode(listening_mode_from_config(config.mic_mode));
    store.set_voice(config.voice_name.clone());
    store
}
