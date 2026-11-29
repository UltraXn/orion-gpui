use crate::audio::AudioLevelSample;
use crate::os::{PendingOsAction, UiaSnapshot};
use crate::store::TriSystemHealth;
use crate::telemetry::TelemetrySample;
use orion_protocol::CodingJobSummary;
use orion_protocol::mood::MoodSnapshot;
use orion_protocol::os::{UiElementNode, WindowInfo};
use orion_protocol::telemetry::GpuTelemetry;
use orion_protocol::tools::ToolEventEntry;
use orion_protocol::voice::{ConnectionStatus, ListeningMode, TranscriptEntry};
use serde::{Deserialize, Serialize};

/// An immutable, serializable point-in-time snapshot of the entire Orion HUD state.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct HudSnapshot {
    pub version: u64,
    pub timestamp: f64,
    pub connection: ConnectionStatus,
    pub listening_mode: ListeningMode,
    pub model: String,
    pub voice: String,
    pub mic_bars: Vec<f32>,
    pub mic_rms: f32,
    pub mic_active: bool,
    pub output_bars: Vec<f32>,
    pub output_rms: f32,
    pub output_active: bool,
    pub mood: MoodSnapshot,
    pub telemetry: GpuTelemetry,
    pub telemetry_history: Vec<TelemetrySample>,
    pub tool_entries: Vec<ToolEventEntry>,
    pub transcript_entries: Vec<TranscriptEntry>,
    pub uia: UiaSnapshot,
    pub pending_actions: Vec<PendingOsAction>,
    pub mic_level_history: Vec<AudioLevelSample>,
    pub output_level_history: Vec<AudioLevelSample>,
    pub is_interrupted: bool,
    /// Monotonic count of all tool calls observed in this session (survives ring eviction).
    #[serde(default)]
    pub tools_total_session: u64,
    /// Monotonic count of blocked tool calls observed in this session (survives ring eviction).
    #[serde(default)]
    pub tools_blocked_session: u64,
    /// Measured voice gateway round-trip latency in milliseconds (`None` when unmeasured).
    #[serde(default)]
    pub latency_ms: Option<u32>,
    /// Maximum finite positive GPU power reading observed in this session (`0.0` before any sample).
    #[serde(default)]
    pub peak_power_watts_session: f32,
    /// Up to 5 unique lowercase executable names recently blocked on write actions.
    #[serde(default)]
    pub recent_blocked_processes: Vec<String>,
    /// Local tri-system diagnostic probe snapshot (Audio CPAL / Voice WS / HTTP API).
    #[serde(default)]
    pub tri_system_health: TriSystemHealth,
    /// Active or recent coding harness jobs polled from the HTTP hub.
    #[serde(default)]
    pub coding_jobs: Vec<CodingJobSummary>,
}

impl Default for HudSnapshot {
    fn default() -> Self {
        Self {
            version: 0,
            timestamp: 0.0,
            connection: ConnectionStatus::Disconnected,
            listening_mode: ListeningMode::Continuous,
            model: "gemini-3.8-live".to_string(),
            voice: "Fenrir".to_string(),
            mic_bars: vec![0.0; crate::audio::DEFAULT_BAR_COUNT],
            mic_rms: 0.0,
            mic_active: false,
            output_bars: vec![0.0; crate::audio::DEFAULT_BAR_COUNT],
            output_rms: 0.0,
            output_active: false,
            mood: MoodSnapshot::default(),
            telemetry: GpuTelemetry::default(),
            telemetry_history: Vec::new(),
            tool_entries: Vec::new(),
            transcript_entries: Vec::new(),
            uia: UiaSnapshot::default(),
            pending_actions: Vec::new(),
            mic_level_history: Vec::new(),
            output_level_history: Vec::new(),
            is_interrupted: false,
            tools_total_session: 0,
            tools_blocked_session: 0,
            latency_ms: None,
            peak_power_watts_session: 0.0,
            recent_blocked_processes: Vec::new(),
            tri_system_health: TriSystemHealth::default(),
            coding_jobs: Vec::new(),
        }
    }
}

impl HudSnapshot {
    /// True if currently connected to the voice gateway.
    pub fn is_connected(&self) -> bool {
        self.connection.is_connected()
    }

    /// True if connection is in connecting state.
    pub fn is_connecting(&self) -> bool {
        matches!(self.connection, ConnectionStatus::Connecting)
    }

    /// True if connection is actively reconnecting.
    pub fn is_reconnecting(&self) -> bool {
        matches!(self.connection, ConnectionStatus::Reconnecting)
    }

    /// True if connection is offline / disconnected or failed.
    pub fn is_offline(&self) -> bool {
        matches!(
            self.connection,
            ConnectionStatus::Disconnected | ConnectionStatus::Failed { .. }
        )
    }

    /// True if model output speech was interrupted (barge-in).
    pub fn is_interrupted(&self) -> bool {
        self.is_interrupted
    }

    /// True if GPU power reaches or exceeds the safe 270W PSU threshold.
    pub fn is_over_psu_cap(&self) -> bool {
        self.telemetry.power_cap_alert || self.telemetry.is_over_psu_cap()
    }

    /// Access the newest transcript entry.
    pub fn latest_transcript(&self) -> Option<&TranscriptEntry> {
        self.transcript_entries.last()
    }

    /// Access the newest tool execution entry.
    pub fn latest_tool_call(&self) -> Option<&ToolEventEntry> {
        self.tool_entries.last()
    }

    /// Access list of top-level desktop windows.
    pub fn windows(&self) -> &[WindowInfo] {
        &self.uia.top_level_windows
    }

    /// Access foreground UI tree node if available.
    pub fn foreground_tree(&self) -> Option<&UiElementNode> {
        self.uia.foreground_tree.as_ref()
    }

    /// Access microphone audio level history.
    pub fn mic_levels(&self) -> &[AudioLevelSample] {
        &self.mic_level_history
    }

    /// Access model output voice audio level history.
    pub fn output_levels(&self) -> &[AudioLevelSample] {
        &self.output_level_history
    }
}
