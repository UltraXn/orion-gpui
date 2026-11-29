use crate::audio::{DEFAULT_AUDIO_HISTORY_CAPACITY, DEFAULT_BAR_COUNT, WaveformState};
use crate::os::{OsStateManager, PendingOsAction};
use crate::ring::BoundedRingBuffer;
use crate::snapshot::HudSnapshot;
use crate::telemetry::{GpuTelemetryHistory, TELEMETRY_HISTORY_CAPACITY};
use orion_protocol::mood::MoodSnapshot;
use orion_protocol::os::{UiElementNode, WindowInfo};
use orion_protocol::telemetry::GpuTelemetry;
use orion_protocol::tools::{ToolEventEntry, ToolExecutionStatus};
use orion_protocol::voice::{ConnectionStatus, ListeningMode, TranscriptEntry, VoiceServerEvent};
use orion_protocol::{CodingJobSummary, RemoteApprovalItem};
use parking_lot::RwLock;
use serde::{Deserialize, Serialize};
use std::sync::Arc;
use std::time::{SystemTime, UNIX_EPOCH};

pub const MAX_TOOL_ENTRIES: usize = 200;
pub const MAX_TRANSCRIPT_ENTRIES: usize = 200;
pub const MAX_RECENT_BLOCKED_PROCESSES: usize = 5;

/// Diagnostic health snapshot across Audio (CPAL), Voice Gateway (WS), and Orion API (HTTP).
#[derive(Debug, Clone, PartialEq, Eq, Default, Serialize, Deserialize)]
pub struct TriSystemHealth {
    pub audio_in_ok: bool,
    pub audio_out_ok: bool,
    pub ws_rtt_ms: Option<u32>,
    pub http_rtt_ms: Option<u32>,
    pub http_ok: bool,
}

fn now_secs() -> f64 {
    SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .map(|d| d.as_secs_f64())
        .unwrap_or(0.0)
}

/// Parses a string representation of connection state into `ConnectionStatus`.
pub fn parse_connection_status(s: &str) -> ConnectionStatus {
    match s.trim().to_ascii_lowercase().as_str() {
        "connected" => ConnectionStatus::Connected,
        "connecting" => ConnectionStatus::Connecting,
        "reconnecting" => ConnectionStatus::Reconnecting,
        "disconnected" | "offline" => ConnectionStatus::Disconnected,
        other if other.starts_with("fail") || other.starts_with("err") => {
            ConnectionStatus::Failed {
                error: other.to_string(),
            }
        }
        _ => ConnectionStatus::Disconnected,
    }
}

/// Maps a `status.state` sent by `voice_gateway.py` to a connection change.
///
/// Returns `None` for informational states such as `voice_updated`, which must not
/// touch the connection (Q1-02). Unknown future states are informational as well.
pub fn gateway_state_to_connection(s: &str) -> Option<ConnectionStatus> {
    match s.trim().to_ascii_lowercase().as_str() {
        "connected" => Some(ConnectionStatus::Connected),
        "connecting" => Some(ConnectionStatus::Connecting),
        "reconnecting" => Some(ConnectionStatus::Reconnecting),
        "disconnected" | "offline" => Some(ConnectionStatus::Disconnected),
        other if other.starts_with("fail") || other.starts_with("err") => {
            Some(ConnectionStatus::Failed {
                error: other.to_string(),
            })
        }
        _ => None,
    }
}

/// Lightweight view of the store header, cheap to read on every render (QA-4 Q4-09).
#[derive(Debug, Clone, PartialEq)]
pub struct HudStatusSummary {
    pub version: u64,
    pub connection: ConnectionStatus,
    pub listening_mode: ListeningMode,
    pub model: String,
    pub voice: String,
    pub is_interrupted: bool,
}

/// Configuration settings for the reactive HUD store capacities and geometry.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct HudStoreConfig {
    pub max_tool_entries: usize,
    pub max_transcript_entries: usize,
    pub telemetry_history_capacity: usize,
    pub audio_history_capacity: usize,
    pub bar_count: usize,
}

impl Default for HudStoreConfig {
    fn default() -> Self {
        Self {
            max_tool_entries: MAX_TOOL_ENTRIES,
            max_transcript_entries: MAX_TRANSCRIPT_ENTRIES,
            telemetry_history_capacity: TELEMETRY_HISTORY_CAPACITY,
            audio_history_capacity: DEFAULT_AUDIO_HISTORY_CAPACITY,
            bar_count: DEFAULT_BAR_COUNT,
        }
    }
}

/// Unified reactive actions dispatched to pure reducers.
///
/// `Debug` is implemented by hand so `ResolvePendingAction` never prints the
/// confirmation token (Q1-05).
#[derive(Clone, PartialEq)]
pub enum HudAction {
    VoiceEvent(VoiceServerEvent),
    SetConnection(ConnectionStatus),
    SetListeningMode(ListeningMode),
    PushMicBars {
        bars: Vec<f32>,
        rms: Option<f32>,
    },
    PushOutputBars {
        bars: Vec<f32>,
        rms: Option<f32>,
    },
    ClearOutputAudioVisuals,
    UpdateTelemetry(GpuTelemetry),
    UpdateMood(MoodSnapshot),
    SetUiaSnapshot {
        windows: Vec<WindowInfo>,
        tree: Option<UiElementNode>,
    },
    AddPendingAction(PendingOsAction),
    ResolvePendingAction(String),
    ClearPendingActions,
    SetVoice(String),
    ClearInterrupted,
    MergeToolEntries(Vec<ToolEventEntry>),
    SetLatencyMs(Option<u32>),
    ResetPeakPowerSession,
    RecordBlockedProcess(String),
    SetTriSystemHealth(TriSystemHealth),
    SetCodingJobs(Vec<CodingJobSummary>),
    SyncRemoteApprovals(Vec<RemoteApprovalItem>),
}

impl std::fmt::Debug for HudAction {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        match self {
            Self::VoiceEvent(ev) => f.debug_tuple("VoiceEvent").field(ev).finish(),
            Self::SetConnection(s) => f.debug_tuple("SetConnection").field(s).finish(),
            Self::SetListeningMode(m) => f.debug_tuple("SetListeningMode").field(m).finish(),
            Self::PushMicBars { bars, rms } => f
                .debug_struct("PushMicBars")
                .field("bars", bars)
                .field("rms", rms)
                .finish(),
            Self::PushOutputBars { bars, rms } => f
                .debug_struct("PushOutputBars")
                .field("bars", bars)
                .field("rms", rms)
                .finish(),
            Self::ClearOutputAudioVisuals => f.write_str("ClearOutputAudioVisuals"),
            Self::UpdateTelemetry(t) => f.debug_tuple("UpdateTelemetry").field(t).finish(),
            Self::UpdateMood(m) => f.debug_tuple("UpdateMood").field(m).finish(),
            Self::SetUiaSnapshot { windows, tree } => f
                .debug_struct("SetUiaSnapshot")
                .field("windows", windows)
                .field("tree", tree)
                .finish(),
            Self::AddPendingAction(a) => f.debug_tuple("AddPendingAction").field(a).finish(),
            Self::ResolvePendingAction(_) => f
                .debug_tuple("ResolvePendingAction")
                .field(&"[REDACTED]")
                .finish(),
            Self::ClearPendingActions => f.write_str("ClearPendingActions"),
            Self::SetVoice(v) => f.debug_tuple("SetVoice").field(v).finish(),
            Self::ClearInterrupted => f.write_str("ClearInterrupted"),
            Self::MergeToolEntries(e) => f.debug_tuple("MergeToolEntries").field(e).finish(),
            Self::SetLatencyMs(ms) => f.debug_tuple("SetLatencyMs").field(ms).finish(),
            Self::ResetPeakPowerSession => f.write_str("ResetPeakPowerSession"),
            Self::RecordBlockedProcess(p) => {
                f.debug_tuple("RecordBlockedProcess").field(p).finish()
            }
            Self::SetTriSystemHealth(h) => f.debug_tuple("SetTriSystemHealth").field(h).finish(),
            Self::SetCodingJobs(jobs) => f.debug_tuple("SetCodingJobs").field(jobs).finish(),
            Self::SyncRemoteApprovals(_) => f
                .debug_tuple("SyncRemoteApprovals")
                .field(&"[REDACTED]")
                .finish(),
        }
    }
}

/// Inner state held inside the thread-safe `OrionHudStore`.
#[derive(Debug)]
pub struct HudInnerState {
    pub version: u64,
    pub connection: ConnectionStatus,
    pub listening_mode: ListeningMode,
    pub model: String,
    pub voice: String,
    pub mic: WaveformState,
    pub output: WaveformState,
    pub mood: MoodSnapshot,
    pub telemetry: GpuTelemetryHistory,
    pub tool_entries: BoundedRingBuffer<ToolEventEntry>,
    pub transcript_entries: BoundedRingBuffer<TranscriptEntry>,
    pub os_state: OsStateManager,
    pub last_event_ts: f64,
    pub is_interrupted: bool,
    pub tools_total_session: u64,
    pub tools_blocked_session: u64,
    pub latency_ms: Option<u32>,
    pub peak_power_watts_session: f32,
    pub recent_blocked_processes: Vec<String>,
    pub tri_system_health: TriSystemHealth,
    pub coding_jobs: Vec<CodingJobSummary>,
}

impl Default for HudInnerState {
    fn default() -> Self {
        Self::with_config(HudStoreConfig::default())
    }
}

impl HudInnerState {
    /// Creates inner state with explicit capacity configurations.
    pub fn with_config(config: HudStoreConfig) -> Self {
        Self {
            version: 1,
            connection: ConnectionStatus::Disconnected,
            listening_mode: ListeningMode::Continuous,
            model: "gemini-3.8-live".to_string(),
            voice: "Fenrir".to_string(),
            mic: WaveformState::with_bar_count_and_capacity(
                config.bar_count,
                config.audio_history_capacity,
            ),
            output: WaveformState::with_bar_count_and_capacity(
                config.bar_count,
                config.audio_history_capacity,
            ),
            mood: MoodSnapshot::default(),
            telemetry: GpuTelemetryHistory::with_capacity(config.telemetry_history_capacity),
            tool_entries: BoundedRingBuffer::new(config.max_tool_entries),
            transcript_entries: BoundedRingBuffer::new(config.max_transcript_entries),
            os_state: OsStateManager::new(),
            last_event_ts: now_secs(),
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

    /// Sets the ring buffer capacity for tool entries.
    pub fn set_tool_capacity(&mut self, cap: usize) {
        self.tool_entries.set_capacity(cap);
    }

    /// Sets the ring buffer capacity for transcript entries.
    pub fn set_transcript_capacity(&mut self, cap: usize) {
        self.transcript_entries.set_capacity(cap);
    }

    /// Sets the ring buffer capacity for telemetry samples.
    pub fn set_telemetry_capacity(&mut self, cap: usize) {
        self.telemetry.set_capacity(cap);
    }

    /// Sets the ring buffer capacity for audio level histories.
    pub fn set_audio_history_capacity(&mut self, cap: usize) {
        self.mic.set_history_capacity(cap);
        self.output.set_history_capacity(cap);
    }

    /// Produces a cloned snapshot of the current state.
    pub fn snapshot(&self) -> HudSnapshot {
        HudSnapshot {
            version: self.version,
            timestamp: self.last_event_ts,
            connection: self.connection.clone(),
            listening_mode: self.listening_mode,
            model: self.model.clone(),
            voice: self.voice.clone(),
            mic_bars: self.mic.bars.clone(),
            mic_rms: self.mic.rms,
            mic_active: self.mic.is_active,
            output_bars: self.output.bars.clone(),
            output_rms: self.output.rms,
            output_active: self.output.is_active,
            mood: self.mood.clone(),
            telemetry: self.telemetry.current().clone(),
            telemetry_history: self.telemetry.samples(),
            tool_entries: self.tool_entries.to_vec(),
            transcript_entries: self.transcript_entries.to_vec(),
            uia: self.os_state.snapshot().clone(),
            pending_actions: self.os_state.pending_actions().to_vec(),
            mic_level_history: self.mic.history.to_vec(),
            output_level_history: self.output.history.to_vec(),
            is_interrupted: self.is_interrupted,
            tools_total_session: self.tools_total_session,
            tools_blocked_session: self.tools_blocked_session,
            latency_ms: self.latency_ms,
            peak_power_watts_session: self.peak_power_watts_session,
            recent_blocked_processes: self.recent_blocked_processes.clone(),
            tri_system_health: self.tri_system_health.clone(),
            coding_jobs: self.coding_jobs.clone(),
        }
    }

    // --- PURE REDUCERS ---

    /// Pure reducer: applies connection status.
    pub fn reduce_connection(&mut self, status: ConnectionStatus, ts: f64) {
        self.version = self.version.wrapping_add(1);
        self.last_event_ts = ts;
        self.connection = status;
    }

    /// Pure reducer: parses connection state string and updates status.
    pub fn reduce_connection_str(&mut self, state_str: &str, ts: f64) {
        self.reduce_connection(parse_connection_status(state_str), ts);
    }

    /// Pure reducer: updates microphone listening mode.
    pub fn reduce_listening_mode(&mut self, mode: ListeningMode, ts: f64) {
        self.version = self.version.wrapping_add(1);
        self.last_event_ts = ts;
        self.listening_mode = mode;
    }

    /// Pure reducer: adds a conversation transcription entry into bounded ring buffer.
    pub fn reduce_transcription(
        &mut self,
        speaker: impl Into<String>,
        text: impl Into<String>,
        ts: f64,
    ) {
        self.version = self.version.wrapping_add(1);
        self.last_event_ts = ts;
        let entry_id = format!("tr_{}", self.version);
        let entry = TranscriptEntry::new(speaker, text, ts).with_id(entry_id);
        self.transcript_entries.push(entry);
    }

    /// Pure reducer: adds or updates a tool execution entry into bounded ring buffer.
    pub fn reduce_tool_call(
        &mut self,
        name: impl Into<String>,
        args: serde_json::Value,
        result: serde_json::Value,
        ts: f64,
    ) {
        self.version = self.version.wrapping_add(1);
        self.last_event_ts = ts;
        // `voice_gateway.py` emits one `tool_call` after the tool ran, with the final
        // result (Q1-06): `null` is a completed tool that returned `None`, and an
        // `{"error": ...}` / `{"ok": false}` result is a failure.
        let failed = result.get("error").is_some_and(|e| !e.is_null())
            || result.get("ok") == Some(&serde_json::Value::Bool(false));
        let status = if failed {
            ToolExecutionStatus::Failed
        } else {
            ToolExecutionStatus::Success
        };
        let mut entry = ToolEventEntry::new(name, args, ts).with_result(result, status);
        entry.id = format!("tool_{}", self.version);
        self.tools_total_session = self.tools_total_session.saturating_add(1);
        if matches!(entry.status, ToolExecutionStatus::Blocked) {
            self.tools_blocked_session = self.tools_blocked_session.saturating_add(1);
        }
        self.tool_entries.push(entry);
    }

    /// Pure reducer: handles barge-in / speech interrupt by clearing voice output visuals.
    pub fn reduce_interrupted(&mut self, _reason: Option<String>, ts: f64) {
        self.version = self.version.wrapping_add(1);
        self.last_event_ts = ts;
        self.output.flush_visuals();
        self.output.is_active = false;
        self.is_interrupted = true;
    }

    /// Pure reducer: marks voice turn complete, clearing speaking state.
    pub fn reduce_turn_complete(&mut self, ts: f64) {
        self.version = self.version.wrapping_add(1);
        self.last_event_ts = ts;
        self.output.is_active = false;
        self.is_interrupted = false;
    }

    /// Pure reducer: applies a voice server event from `voice_gateway.py`.
    pub fn reduce_voice_event(&mut self, event: VoiceServerEvent, ts: f64) {
        match event {
            VoiceServerEvent::Status {
                state,
                model,
                voice,
                sample_rate_in: _,
                sample_rate_out: _,
            } => {
                self.version = self.version.wrapping_add(1);
                self.last_event_ts = ts;
                if let Some(m) = model {
                    self.model = m;
                }
                if let Some(v) = voice {
                    self.voice = v;
                }
                if let Some(connection) = gateway_state_to_connection(&state) {
                    self.connection = connection;
                }
            }
            VoiceServerEvent::Transcription { speaker, text } => {
                self.reduce_transcription(speaker, text, ts);
            }
            VoiceServerEvent::Interrupted { reason } => {
                self.reduce_interrupted(reason, ts);
            }
            VoiceServerEvent::ToolCall { name, args, result } => {
                self.reduce_tool_call(name, args, result, ts);
            }
            VoiceServerEvent::TurnComplete => {
                self.reduce_turn_complete(ts);
            }
            VoiceServerEvent::Pong { timestamp: _ } => {
                self.version = self.version.wrapping_add(1);
                self.last_event_ts = ts;
            }
            // Forward-compatible: unknown gateway events change nothing (Q1-13).
            VoiceServerEvent::Unknown => {}
        }
    }

    /// Pure reducer: updates microphone audio waveform bars and energy level.
    pub fn reduce_mic_audio(&mut self, bars: &[f32], rms: Option<f32>, ts: f64) {
        self.version = self.version.wrapping_add(1);
        self.last_event_ts = ts;
        self.mic.update(bars, rms, ts);
    }

    /// Pure reducer: updates model voice output waveform bars and energy level.
    pub fn reduce_output_audio(&mut self, bars: &[f32], rms: Option<f32>, ts: f64) {
        self.version = self.version.wrapping_add(1);
        self.last_event_ts = ts;
        self.output.update(bars, rms, ts);
    }

    /// Pure reducer: clears voice output audio waveform visuals.
    pub fn reduce_clear_output_audio(&mut self, ts: f64) {
        self.version = self.version.wrapping_add(1);
        self.last_event_ts = ts;
        self.output.flush_visuals();
        self.is_interrupted = true;
    }

    /// Pure reducer: updates GPU hardware telemetry with 270W safe PSU threshold check.
    pub fn reduce_telemetry(&mut self, telemetry: GpuTelemetry, ts: f64) {
        self.version = self.version.wrapping_add(1);
        self.last_event_ts = ts;
        if telemetry.power_draw_w.is_finite()
            && telemetry.power_draw_w > 0.0
            && telemetry.power_draw_w > self.peak_power_watts_session
        {
            self.peak_power_watts_session = telemetry.power_draw_w;
        }
        self.telemetry.update_at(telemetry, ts);
    }

    /// Pure reducer: updates emotional mood state from `mood_engine.py`.
    pub fn reduce_mood(&mut self, mood: MoodSnapshot, ts: f64) {
        self.version = self.version.wrapping_add(1);
        self.last_event_ts = ts;
        self.mood = mood;
    }

    /// Pure reducer: updates desktop UIA tree and top-level windows snapshot.
    pub fn reduce_uia_snapshot(
        &mut self,
        windows: Vec<WindowInfo>,
        tree: Option<UiElementNode>,
        ts: f64,
    ) {
        self.version = self.version.wrapping_add(1);
        self.last_event_ts = ts;
        self.os_state.set_snapshot(windows, tree, ts);
    }

    /// Pure reducer: enqueues a pending OS confirmation action.
    pub fn reduce_add_pending_action(&mut self, action: PendingOsAction, ts: f64) {
        self.version = self.version.wrapping_add(1);
        self.last_event_ts = ts;
        self.os_state.add_pending_action(action);
    }

    /// Pure reducer: resolves a pending OS action by token.
    pub fn reduce_resolve_pending_action(
        &mut self,
        token: &str,
        ts: f64,
    ) -> Option<PendingOsAction> {
        self.version = self.version.wrapping_add(1);
        self.last_event_ts = ts;
        self.os_state.resolve_pending_action(token)
    }

    /// Pure reducer: clears all pending confirmation actions.
    pub fn reduce_clear_pending_actions(&mut self, ts: f64) {
        self.version = self.version.wrapping_add(1);
        self.last_event_ts = ts;
        self.os_state.clear_pending_actions();
    }

    /// Pure reducer: sets the active voice preset name.
    pub fn reduce_voice(&mut self, voice: impl Into<String>, ts: f64) {
        self.version = self.version.wrapping_add(1);
        self.last_event_ts = ts;
        self.voice = voice.into();
    }

    /// Pure reducer: clears the barge-in flag without waiting for `turn_complete`.
    pub fn reduce_clear_interrupted(&mut self, ts: f64) {
        self.version = self.version.wrapping_add(1);
        self.last_event_ts = ts;
        self.is_interrupted = false;
    }

    /// Pure reducer: updates measured voice gateway latency in milliseconds.
    ///
    /// Bumps `version` and `last_event_ts` only when the value actually changes.
    pub fn reduce_latency_ms(&mut self, latency_ms: Option<u32>, ts: f64) {
        if self.latency_ms == latency_ms {
            return;
        }
        self.version = self.version.wrapping_add(1);
        self.last_event_ts = ts;
        self.latency_ms = latency_ms;
    }

    /// Pure reducer: resets session peak power to the current reading (if valid > 0.0) or `0.0`.
    pub fn reduce_reset_peak_power_session(&mut self, ts: f64) {
        let current = self.telemetry.current().power_draw_w;
        self.peak_power_watts_session = if current.is_finite() && current > 0.0 {
            current
        } else {
            0.0
        };
        self.version = self.version.wrapping_add(1);
        self.last_event_ts = ts;
    }

    /// Pure reducer: records a recently blocked process executable (max 5 unique, lowercase).
    pub fn reduce_record_blocked_process(&mut self, proc_name: impl Into<String>, ts: f64) {
        let normalized = proc_name.into().trim().to_ascii_lowercase();
        if normalized.is_empty() {
            return;
        }
        self.recent_blocked_processes.retain(|p| p != &normalized);
        if self.recent_blocked_processes.len() >= MAX_RECENT_BLOCKED_PROCESSES {
            self.recent_blocked_processes.remove(0);
        }
        self.recent_blocked_processes.push(normalized);
        self.version = self.version.wrapping_add(1);
        self.last_event_ts = ts;
    }

    /// Pure reducer: updates local tri-system health probes (bumps `version` only on change).
    pub fn reduce_set_tri_system_health(&mut self, health: TriSystemHealth, ts: f64) {
        if self.tri_system_health == health {
            return;
        }
        self.version = self.version.wrapping_add(1);
        self.last_event_ts = ts;
        self.tri_system_health = health;
    }

    /// Pure reducer: sets active coding jobs, bumping `version` only on change.
    pub fn reduce_set_coding_jobs(&mut self, jobs: Vec<CodingJobSummary>, ts: f64) -> bool {
        if self.coding_jobs == jobs {
            return false;
        }
        self.version = self.version.wrapping_add(1);
        self.last_event_ts = ts;
        self.coding_jobs = jobs;
        true
    }

    /// Pure reducer: synchronizes remote approval items into pending actions.
    pub fn reduce_sync_remote_approvals(
        &mut self,
        remote: Vec<RemoteApprovalItem>,
        ts: f64,
    ) -> Vec<String> {
        let (new_tokens, changed) = self.os_state.sync_remote_approvals(remote);
        if changed {
            self.version = self.version.wrapping_add(1);
            self.last_event_ts = ts;
        }
        new_tokens
    }

    /// Pure reducer: merges tool spans polled over HTTP (`recent_tools`) by `id`.
    ///
    /// `desktop_hud.py` returns spans newest first, so they are applied oldest first to
    /// keep the ring chronological. Entries without `id` are ignored; an existing id is
    /// updated in place only if it changed. Returns how many entries were added or
    /// updated; the version only moves when that number is > 0.
    pub fn reduce_merge_tool_entries(&mut self, entries: Vec<ToolEventEntry>, ts: f64) -> usize {
        let mut changed = 0;
        for entry in entries.into_iter().rev() {
            if entry.id.is_empty() {
                continue;
            }
            let existing = self.tool_entries.iter().position(|e| e.id == entry.id);
            match existing {
                Some(pos) => {
                    let prev_blocked = self
                        .tool_entries
                        .get(pos)
                        .is_some_and(|e| matches!(e.status, ToolExecutionStatus::Blocked));
                    let now_blocked = matches!(entry.status, ToolExecutionStatus::Blocked);
                    if self.tool_entries.get(pos) != Some(&entry) {
                        if !prev_blocked && now_blocked {
                            self.tools_blocked_session =
                                self.tools_blocked_session.saturating_add(1);
                        }
                        let _ = self.tool_entries.replace_at(pos, entry);
                        changed += 1;
                    }
                }
                None => {
                    self.tools_total_session = self.tools_total_session.saturating_add(1);
                    if matches!(entry.status, ToolExecutionStatus::Blocked) {
                        self.tools_blocked_session = self.tools_blocked_session.saturating_add(1);
                    }
                    self.tool_entries.push(entry);
                    changed += 1;
                }
            }
        }
        if changed > 0 {
            self.version = self.version.wrapping_add(1);
            self.last_event_ts = ts;
        }
        changed
    }

    /// Cheap header view of the state (no deep clones of rings or trees).
    pub fn status_summary(&self) -> HudStatusSummary {
        HudStatusSummary {
            version: self.version,
            connection: self.connection.clone(),
            listening_mode: self.listening_mode,
            model: self.model.clone(),
            voice: self.voice.clone(),
            is_interrupted: self.is_interrupted,
        }
    }

    /// Pure reducer: dispatches any `HudAction` against the current inner state.
    pub fn reduce(&mut self, action: HudAction, ts: f64) {
        match action {
            HudAction::VoiceEvent(ev) => self.reduce_voice_event(ev, ts),
            HudAction::SetConnection(status) => self.reduce_connection(status, ts),
            HudAction::SetListeningMode(mode) => self.reduce_listening_mode(mode, ts),
            HudAction::PushMicBars { bars, rms } => self.reduce_mic_audio(&bars, rms, ts),
            HudAction::PushOutputBars { bars, rms } => self.reduce_output_audio(&bars, rms, ts),
            HudAction::ClearOutputAudioVisuals => self.reduce_clear_output_audio(ts),
            HudAction::UpdateTelemetry(t) => self.reduce_telemetry(t, ts),
            HudAction::UpdateMood(m) => self.reduce_mood(m, ts),
            HudAction::SetUiaSnapshot { windows, tree } => {
                self.reduce_uia_snapshot(windows, tree, ts)
            }
            HudAction::AddPendingAction(act) => self.reduce_add_pending_action(act, ts),
            HudAction::ResolvePendingAction(tok) => {
                self.reduce_resolve_pending_action(&tok, ts);
            }
            HudAction::ClearPendingActions => self.reduce_clear_pending_actions(ts),
            HudAction::SetVoice(voice) => self.reduce_voice(voice, ts),
            HudAction::ClearInterrupted => self.reduce_clear_interrupted(ts),
            HudAction::MergeToolEntries(entries) => {
                self.reduce_merge_tool_entries(entries, ts);
            }
            HudAction::SetLatencyMs(latency_ms) => self.reduce_latency_ms(latency_ms, ts),
            HudAction::ResetPeakPowerSession => self.reduce_reset_peak_power_session(ts),
            HudAction::RecordBlockedProcess(proc_name) => {
                self.reduce_record_blocked_process(proc_name, ts)
            }
            HudAction::SetTriSystemHealth(health) => self.reduce_set_tri_system_health(health, ts),
            HudAction::SetCodingJobs(jobs) => {
                self.reduce_set_coding_jobs(jobs, ts);
            }
            HudAction::SyncRemoteApprovals(remote) => {
                self.reduce_sync_remote_approvals(remote, ts);
            }
        }
    }
}

/// Reactive, thread-safe HUD state store for Orion GPUI desktop client.
/// Cheaply cloneable via internal `Arc<RwLock<...>>`.
#[derive(Debug, Clone)]
pub struct OrionHudStore {
    inner: Arc<RwLock<HudInnerState>>,
}

impl Default for OrionHudStore {
    fn default() -> Self {
        Self {
            inner: Arc::new(RwLock::new(HudInnerState::default())),
        }
    }
}

impl OrionHudStore {
    /// Creates a new, initialized reactive store with default configuration.
    pub fn new() -> Self {
        Self::default()
    }

    /// Creates a new reactive store with explicit capacity configurations.
    pub fn with_config(config: HudStoreConfig) -> Self {
        Self {
            inner: Arc::new(RwLock::new(HudInnerState::with_config(config))),
        }
    }

    /// Access read lock to inner state.
    pub fn read(&self) -> parking_lot::RwLockReadGuard<'_, HudInnerState> {
        self.inner.read()
    }

    /// Access write lock to inner state.
    pub fn write(&self) -> parking_lot::RwLockWriteGuard<'_, HudInnerState> {
        self.inner.write()
    }

    /// Current monotonic version revision of the store.
    pub fn version(&self) -> u64 {
        self.inner.read().version
    }

    /// Creates an immutable point-in-time snapshot of the state.
    pub fn snapshot(&self) -> HudSnapshot {
        self.inner.read().snapshot()
    }

    /// Dispatches a `HudAction` through the pure reducer.
    pub fn dispatch(&self, action: HudAction) {
        let ts = now_secs();
        let mut state = self.inner.write();
        state.reduce(action, ts);
    }

    /// Applies a voice server event from `voice_gateway.py` to the store.
    pub fn apply_voice_event(&self, event: VoiceServerEvent) {
        let ts = now_secs();
        let mut state = self.inner.write();
        state.reduce_voice_event(event, ts);
    }

    /// Appends a transcript entry from User or Orion into the ring buffer.
    pub fn push_transcription(&self, speaker: impl Into<String>, text: impl Into<String>) {
        let ts = now_secs();
        let mut state = self.inner.write();
        state.reduce_transcription(speaker, text, ts);
    }

    /// Appends a tool execution entry into the ring buffer.
    pub fn push_tool_call(
        &self,
        name: impl Into<String>,
        args: serde_json::Value,
        result: serde_json::Value,
    ) {
        let ts = now_secs();
        let mut state = self.inner.write();
        state.reduce_tool_call(name, args, result, ts);
    }

    /// Triggers speech interruption / barge-in and zeroes output audio visuals.
    pub fn trigger_interrupted(&self, reason: Option<String>) {
        let ts = now_secs();
        let mut state = self.inner.write();
        state.reduce_interrupted(reason, ts);
    }

    /// Marks the active voice turn complete.
    pub fn turn_complete(&self) {
        let ts = now_secs();
        let mut state = self.inner.write();
        state.reduce_turn_complete(ts);
    }

    /// Pushes microphone waveform bars into the store (normalized [0.0, 1.0]).
    pub fn push_mic_bars(&self, bars: &[f32]) {
        self.push_mic_bars_with_rms(bars, None, now_secs());
    }

    /// Pushes microphone waveform bars with explicit RMS and timestamp.
    pub fn push_mic_bars_with_rms(&self, bars: &[f32], rms: Option<f32>, timestamp: f64) {
        let mut state = self.inner.write();
        state.reduce_mic_audio(bars, rms, timestamp);
    }

    /// Pushes model voice output waveform bars into the store (normalized [0.0, 1.0]).
    pub fn push_output_bars(&self, bars: &[f32]) {
        self.push_output_bars_with_rms(bars, None, now_secs());
    }

    /// Pushes model voice output waveform bars with explicit RMS and timestamp.
    pub fn push_output_bars_with_rms(&self, bars: &[f32], rms: Option<f32>, timestamp: f64) {
        let mut state = self.inner.write();
        state.reduce_output_audio(bars, rms, timestamp);
    }

    /// Instantly zeroes out the voice output waveform visuals and RMS (used on barge-in / interrupt).
    pub fn clear_output_audio_visuals(&self) {
        let ts = now_secs();
        let mut state = self.inner.write();
        state.reduce_clear_output_audio(ts);
    }

    /// Updates GPU hardware telemetry, enforcing safe PSU 270W cap checks and recording history.
    pub fn update_telemetry(&self, telemetry: GpuTelemetry) {
        let ts = now_secs();
        let mut state = self.inner.write();
        state.reduce_telemetry(telemetry, ts);
    }

    /// Updates emotional and personality snapshot from `mood_engine.py`.
    pub fn update_mood(&self, mood: MoodSnapshot) {
        let ts = now_secs();
        let mut state = self.inner.write();
        state.reduce_mood(mood, ts);
    }

    /// Updates network connection status to the voice gateway.
    pub fn set_connection(&self, status: ConnectionStatus) {
        let ts = now_secs();
        let mut state = self.inner.write();
        state.reduce_connection(status, ts);
    }

    /// Updates network connection status from a string identifier.
    pub fn set_connection_str(&self, state_str: &str) {
        let ts = now_secs();
        let mut state = self.inner.write();
        state.reduce_connection_str(state_str, ts);
    }

    /// Updates active microphone listening mode (Continuous, PushToTalk, Muted).
    pub fn set_listening_mode(&self, mode: ListeningMode) {
        let ts = now_secs();
        let mut state = self.inner.write();
        state.reduce_listening_mode(mode, ts);
    }

    /// Updates desktop UI automation tree and active top-level windows.
    pub fn set_uia_snapshot(
        &self,
        windows: Vec<WindowInfo>,
        tree: Option<UiElementNode>,
        timestamp: f64,
    ) {
        let mut state = self.inner.write();
        state.reduce_uia_snapshot(windows, tree, timestamp);
    }

    /// Enqueues a pending OS action requiring user confirmation.
    pub fn add_pending_action(&self, action: PendingOsAction) {
        let ts = now_secs();
        let mut state = self.inner.write();
        state.reduce_add_pending_action(action, ts);
    }

    /// Resolves (approves or denies) a pending confirmation action by its token.
    pub fn resolve_pending_action(&self, token: &str) -> Option<PendingOsAction> {
        let ts = now_secs();
        let mut state = self.inner.write();
        state.reduce_resolve_pending_action(token, ts)
    }

    /// Clears all pending confirmation actions.
    pub fn clear_pending_actions(&self) {
        let ts = now_secs();
        let mut state = self.inner.write();
        state.reduce_clear_pending_actions(ts);
    }

    /// Sets the active voice preset name (bumps `version`, unlike writing the field).
    pub fn set_voice(&self, voice: impl Into<String>) {
        let ts = now_secs();
        let mut state = self.inner.write();
        state.reduce_voice(voice, ts);
    }

    /// Clears the barge-in flag (`is_interrupted`) without waiting for `turn_complete`.
    pub fn clear_interrupted(&self) {
        let ts = now_secs();
        let mut state = self.inner.write();
        state.reduce_clear_interrupted(ts);
    }

    /// Updates measured voice gateway latency in milliseconds (bumps `version` only on change).
    pub fn set_latency_ms(&self, latency_ms: Option<u32>) {
        let ts = now_secs();
        let mut state = self.inner.write();
        state.reduce_latency_ms(latency_ms, ts);
    }

    /// Resets the session peak GPU power reading to the current valid reading (or `0.0`).
    pub fn reset_peak_power_session(&self) {
        let ts = now_secs();
        let mut state = self.inner.write();
        state.reduce_reset_peak_power_session(ts);
    }

    /// Records a blocked write process candidate (max 5 unique, normalized lowercase).
    pub fn record_blocked_process(&self, proc_name: impl Into<String>) {
        let ts = now_secs();
        let mut state = self.inner.write();
        state.reduce_record_blocked_process(proc_name, ts);
    }

    /// Updates the local tri-system health probe snapshot.
    pub fn set_tri_system_health(&self, health: TriSystemHealth) {
        let ts = now_secs();
        let mut state = self.inner.write();
        state.reduce_set_tri_system_health(health, ts);
    }

    /// Merges tool spans polled from `/api/desktop/hud` (`recent_tools`) by `id`.
    /// Returns how many entries were added or updated.
    pub fn merge_tool_entries(&self, entries: Vec<ToolEventEntry>) -> usize {
        let ts = now_secs();
        let mut state = self.inner.write();
        state.reduce_merge_tool_entries(entries, ts)
    }

    /// Sets the active coding jobs, returning `true` if the list changed.
    pub fn set_coding_jobs(&self, jobs: Vec<CodingJobSummary>) -> bool {
        let ts = now_secs();
        let mut state = self.inner.write();
        state.reduce_set_coding_jobs(jobs, ts)
    }

    /// Syncs remote approval items from the HTTP hub, preserving existing arm gates
    /// and returning newly inserted token IDs.
    pub fn sync_remote_approvals(&self, remote: Vec<RemoteApprovalItem>) -> Vec<String> {
        let ts = now_secs();
        let mut state = self.inner.write();
        state.reduce_sync_remote_approvals(remote, ts)
    }

    /// Cheap header view (version, connection, mode, model, voice, barge-in flag).
    pub fn status_summary(&self) -> HudStatusSummary {
        self.inner.read().status_summary()
    }

    /// Full snapshot only if the store changed after `since_version`.
    pub fn snapshot_if_newer(&self, since_version: u64) -> Option<HudSnapshot> {
        let state = self.inner.read();
        (state.version != since_version).then(|| state.snapshot())
    }

    /// Configures the maximum capacity of the tool events ring buffer.
    pub fn set_tool_capacity(&self, cap: usize) {
        let mut state = self.inner.write();
        state.version = state.version.wrapping_add(1);
        state.set_tool_capacity(cap);
    }

    /// Configures the maximum capacity of the transcript entries ring buffer.
    pub fn set_transcript_capacity(&self, cap: usize) {
        let mut state = self.inner.write();
        state.version = state.version.wrapping_add(1);
        state.set_transcript_capacity(cap);
    }

    /// Configures the maximum capacity of the GPU telemetry history ring buffer.
    pub fn set_telemetry_capacity(&self, cap: usize) {
        let mut state = self.inner.write();
        state.version = state.version.wrapping_add(1);
        state.set_telemetry_capacity(cap);
    }

    /// Configures the maximum capacity of the audio history ring buffers.
    pub fn set_audio_history_capacity(&self, cap: usize) {
        let mut state = self.inner.write();
        state.version = state.version.wrapping_add(1);
        state.set_audio_history_capacity(cap);
    }
}
