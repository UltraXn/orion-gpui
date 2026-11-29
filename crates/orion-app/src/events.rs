//! Coalescing of bridge → UI events (QA-4 Q4-09).
//!
//! The bridge emits up to ~100 `StateUpdated` per second (mic chunks, meter, audio frames).
//! The UI drains everything queued, then syncs from the store once per batch.

use async_channel::Receiver;

use crate::bridge::BridgeUiEvent;

/// Result of draining one burst of bridge events.
#[derive(Debug, Default, Clone, PartialEq)]
pub struct UiEventBatch {
    /// At least one event asks for a store sync.
    pub dirty: bool,
    /// A barge-in happened in this batch (flash the waveform).
    pub interrupted: bool,
    /// Error messages reported by the bridge, in order.
    pub errors: Vec<String>,
}

impl UiEventBatch {
    fn absorb(&mut self, event: BridgeUiEvent) {
        match event {
            BridgeUiEvent::StateUpdated => self.dirty = true,
            BridgeUiEvent::Interrupted => {
                self.dirty = true;
                self.interrupted = true;
            }
            BridgeUiEvent::Error(msg) => self.errors.push(msg),
        }
    }
}

/// Folds `first` and every event already queued in `rx` into one batch (never waits).
pub fn coalesce_events(first: BridgeUiEvent, rx: &Receiver<BridgeUiEvent>) -> UiEventBatch {
    let mut batch = UiEventBatch::default();
    batch.absorb(first);
    while let Ok(event) = rx.try_recv() {
        batch.absorb(event);
    }
    batch
}
