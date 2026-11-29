pub mod error;
pub mod hud;
pub mod mood;
pub mod os;
pub mod telemetry;
pub mod tools;
pub mod voice;

// Public re-exports
pub use error::{ProtocolError, Result};
pub use hud::{ApprovalDecisionOutcome, CodingJobSummary, DesktopHudPayload, RemoteApprovalItem};
pub use mood::{MOOD_EMOJIS, MoodSnapshot, MoodType};
pub use os::{OsActionRequest, OsActionResult, RedactedToken, UiElementNode, UiRect, WindowInfo};
pub use serde_json;
pub use telemetry::{DEFAULT_PSU_SAFE_CAP_W, GpuTelemetry, TelemetrySource};
pub use tools::{ToolEventEntry, ToolExecutionStatus};
pub use voice::{
    ConnectionStatus, ListeningMode, TranscriptEntry, VOICE_GATEWAY_SAMPLE_RATE_IN,
    VOICE_GATEWAY_SAMPLE_RATE_OUT, VoiceClientCommand, VoiceServerEvent,
};
