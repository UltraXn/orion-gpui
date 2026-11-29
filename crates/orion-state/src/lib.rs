pub mod audio;
pub mod os;
pub mod ring;
pub mod snapshot;
pub mod store;
pub mod telemetry;

// Re-exports of core reactive state types
pub use audio::{
    AudioLevelSample, DEFAULT_AUDIO_HISTORY_CAPACITY, DEFAULT_BAR_COUNT, MAX_BAR_COUNT,
    MIN_BAR_COUNT, WaveformState,
};
pub use os::{
    APPROVAL_ARM_MS, APPROVAL_TTL_SECS, ApprovalArmGate, ApprovalOrigin, ApprovalTtl,
    MAX_PENDING_ACTIONS, OsStateManager, PendingOsAction, UiaSnapshot, remaining_ttl,
};
pub use ring::BoundedRingBuffer;
pub use snapshot::HudSnapshot;
pub use store::{
    HudAction, HudInnerState, HudStatusSummary, HudStoreConfig, MAX_RECENT_BLOCKED_PROCESSES,
    MAX_TOOL_ENTRIES, MAX_TRANSCRIPT_ENTRIES, OrionHudStore, TriSystemHealth,
    gateway_state_to_connection, parse_connection_status,
};
pub use telemetry::{GpuTelemetryHistory, TELEMETRY_HISTORY_CAPACITY, TelemetrySample};
