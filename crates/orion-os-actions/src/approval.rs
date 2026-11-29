//! Out-of-band human approval for dangerous actions.
//!
//! The confirmation token never travels back to the agent (LLM / MCP client). Instead the
//! component that owns the human channel (HUD, voice) implements `ApprovalProvider` and is
//! asked synchronously. The default provider denies everything (fail-closed).

/// What the human is asked to approve.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ApprovalRequest {
    /// Opaque in-process reference (never forwarded to the agent).
    pub token_id: String,
    pub action_type: String,
    /// Human readable description of the exact action (bound to the token).
    pub summary: String,
    /// Why the policy considers it dangerous.
    pub reason: String,
}

/// Human decision.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum ApprovalDecision {
    Approved,
    Denied { reason: String },
}

/// Human approval channel. Implementations may block (with their own timeout) while the
/// human decides; callers run them off the UI thread.
pub trait ApprovalProvider: Send + Sync {
    fn request_approval(&self, request: &ApprovalRequest) -> ApprovalDecision;
}

/// Default provider: no human channel configured, every dangerous action is denied.
#[derive(Debug, Default, Clone, Copy)]
pub struct DenyAllApprovals;

impl ApprovalProvider for DenyAllApprovals {
    fn request_approval(&self, _request: &ApprovalRequest) -> ApprovalDecision {
        ApprovalDecision::Denied {
            reason: "no human approval channel is configured (fail-closed)".to_string(),
        }
    }
}
