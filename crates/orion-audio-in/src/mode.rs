//! Listening mode and PTT state management.

use std::sync::Arc;
use std::sync::atomic::{AtomicBool, AtomicU8, Ordering};

pub use orion_protocol::voice::ListeningMode;

/// Thread-safe atomic wrapper around `ListeningMode`.
#[derive(Debug)]
pub struct AtomicListeningMode {
    raw: AtomicU8,
}

impl AtomicListeningMode {
    pub const CONTINUOUS: u8 = 0;
    pub const PUSH_TO_TALK: u8 = 1;
    pub const MUTED: u8 = 2;

    pub fn new(mode: ListeningMode) -> Self {
        Self {
            raw: AtomicU8::new(Self::to_raw(mode)),
        }
    }

    #[inline]
    pub fn load(&self, order: Ordering) -> ListeningMode {
        match self.raw.load(order) {
            Self::PUSH_TO_TALK => ListeningMode::PushToTalk,
            Self::MUTED => ListeningMode::Muted,
            _ => ListeningMode::Continuous,
        }
    }

    #[inline]
    pub fn store(&self, mode: ListeningMode, order: Ordering) {
        self.raw.store(Self::to_raw(mode), order);
    }

    #[inline]
    pub fn swap(&self, mode: ListeningMode, order: Ordering) -> ListeningMode {
        let old = self.raw.swap(Self::to_raw(mode), order);
        match old {
            Self::PUSH_TO_TALK => ListeningMode::PushToTalk,
            Self::MUTED => ListeningMode::Muted,
            _ => ListeningMode::Continuous,
        }
    }

    #[inline]
    fn to_raw(mode: ListeningMode) -> u8 {
        match mode {
            ListeningMode::Continuous => Self::CONTINUOUS,
            ListeningMode::PushToTalk => Self::PUSH_TO_TALK,
            ListeningMode::Muted => Self::MUTED,
        }
    }
}

impl Default for AtomicListeningMode {
    fn default() -> Self {
        Self::new(ListeningMode::Continuous)
    }
}

/// Push-to-talk state holder.
#[derive(Debug, Clone)]
pub struct PttState {
    active: Arc<AtomicBool>,
}

impl PttState {
    pub fn new(initial: bool) -> Self {
        Self {
            active: Arc::new(AtomicBool::new(initial)),
        }
    }

    pub fn from_arc(active: Arc<AtomicBool>) -> Self {
        Self { active }
    }

    pub fn as_arc(&self) -> Arc<AtomicBool> {
        self.active.clone()
    }

    #[inline]
    pub fn is_active(&self) -> bool {
        self.active.load(Ordering::Relaxed)
    }

    #[inline]
    pub fn set_active(&self, active: bool) {
        self.active.store(active, Ordering::Relaxed);
    }
}

impl Default for PttState {
    fn default() -> Self {
        Self::new(false)
    }
}

impl From<Arc<AtomicBool>> for PttState {
    fn from(active: Arc<AtomicBool>) -> Self {
        Self { active }
    }
}

impl From<bool> for PttState {
    fn from(initial: bool) -> Self {
        Self::new(initial)
    }
}
