use crate::mood::MoodSnapshot;
use crate::telemetry::GpuTelemetry;
use crate::tools::ToolEventEntry;
use serde::{Deserialize, Serialize};
use std::fmt;

/// Summary of an active or recent coding harness job.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct CodingJobSummary {
    pub job_id: String,
    pub goal: String,
    pub backend: String,
    pub status: String,
    #[serde(default)]
    pub branch_name: Option<String>,
    #[serde(default)]
    pub iterations_used: u32,
    pub updated_at: String,
}

/// Remote action approval item pending user decision.
///
/// Custom `fmt::Debug` redacts `token_id` to prevent credential/token leakage in logs.
#[derive(Clone, PartialEq, Serialize, Deserialize)]
pub struct RemoteApprovalItem {
    pub token_id: String,
    pub source: String,
    pub action_type: String,
    pub summary: String,
    #[serde(default)]
    pub job_id: Option<String>,
    pub created_at: f64,
    pub ttl_secs: f64,
}

impl fmt::Debug for RemoteApprovalItem {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.debug_struct("RemoteApprovalItem")
            .field("token_id", &"[REDACTED]")
            .field("source", &self.source)
            .field("action_type", &self.action_type)
            .field("summary", &self.summary)
            .field("job_id", &self.job_id)
            .field("created_at", &self.created_at)
            .field("ttl_secs", &self.ttl_secs)
            .finish()
    }
}

/// Outcome of a remote approval decision request.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
pub enum ApprovalDecisionOutcome {
    Applied,
    Conflict,
    Expired,
    NotFound,
}

/// Aggregated desktop HUD payload polled from `GET /api/desktop/hud`.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct DesktopHudPayload {
    pub mood: MoodSnapshot,
    #[serde(default)]
    pub hardware: Option<GpuTelemetry>,
    #[serde(default, deserialize_with = "crate::tools::lenient_tool_entries")]
    pub recent_tools: Vec<ToolEventEntry>,
    #[serde(default)]
    pub voice_gateway_connected: bool,
    #[serde(default)]
    pub timestamp: f64,
    #[serde(default)]
    pub coding_jobs: Vec<CodingJobSummary>,
    #[serde(default)]
    pub pending_approvals: Vec<RemoteApprovalItem>,
}

impl Default for DesktopHudPayload {
    fn default() -> Self {
        Self {
            mood: MoodSnapshot::default(),
            hardware: None,
            recent_tools: Vec::new(),
            voice_gateway_connected: false,
            timestamp: 0.0,
            coding_jobs: Vec::new(),
            pending_approvals: Vec::new(),
        }
    }
}
