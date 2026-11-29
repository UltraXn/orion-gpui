use std::time::{Duration, Instant};

use orion_protocol::RemoteApprovalItem;
use orion_protocol::os::{OsActionRequest, UiElementNode, WindowInfo};
use serde::{Deserialize, Serialize};

pub const MAX_PENDING_ACTIONS: usize = 50;

/// Canonical approval expiration window (seconds), shared between HUD card and toasts.
pub const APPROVAL_TTL_SECS: f64 = 60.0;

/// Mandatory click-arming delay (ms) before the Approve button accepts clicks.
pub const APPROVAL_ARM_MS: u64 = 600;

/// Derived remaining time-to-live state for a pending OS approval card.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct ApprovalTtl {
    pub remaining_secs: u64,
    pub ratio: f32,
    pub expired: bool,
}

/// Pure remaining TTL computation handling clock-backwards, zero, and non-finite inputs fail-closed.
pub fn remaining_ttl(created_ts: f64, now_ts: f64, ttl_secs: f64) -> ApprovalTtl {
    if !created_ts.is_finite() || !now_ts.is_finite() || !ttl_secs.is_finite() || ttl_secs <= 0.0 {
        return ApprovalTtl {
            remaining_secs: 0,
            ratio: 0.0,
            expired: true,
        };
    }
    let elapsed = (now_ts - created_ts).max(0.0);
    let rem = (ttl_secs - elapsed).max(0.0);
    if rem <= 0.0 {
        ApprovalTtl {
            remaining_secs: 0,
            ratio: 0.0,
            expired: true,
        }
    } else {
        ApprovalTtl {
            remaining_secs: rem.ceil() as u64,
            ratio: (rem / ttl_secs).clamp(0.0, 1.0) as f32,
            expired: false,
        }
    }
}

/// Click-arming gate preventing accidental Approve clicks during the first 600 ms.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct ApprovalArmGate {
    pub shown_at: Instant,
    pub delay: Duration,
}

impl ApprovalArmGate {
    pub fn new(shown_at: Instant) -> Self {
        Self {
            shown_at,
            delay: Duration::from_millis(APPROVAL_ARM_MS),
        }
    }

    pub fn is_armed_at(&self, now: Instant) -> bool {
        now.saturating_duration_since(self.shown_at) >= self.delay
    }
}

fn default_approval_ttl_secs() -> f64 {
    APPROVAL_TTL_SECS
}

/// Origin of an approval action: local OS action or remote hub decision item.
#[derive(Debug, Clone, PartialEq, Eq, Default, Serialize, Deserialize)]
pub enum ApprovalOrigin {
    #[default]
    LocalOs,
    RemoteHub {
        source: String,
    },
}

/// A pending OS action that requires explicit user confirmation before execution.
///
/// `Debug` is implemented by hand and redacts `confirmation_token` (Q1-05). The field
/// stays a `String` so existing comparisons (`a.confirmation_token == token`) keep working.
#[derive(Clone, PartialEq, Serialize, Deserialize)]
pub struct PendingOsAction {
    pub confirmation_token: String,
    pub action: OsActionRequest,
    pub message: String,
    pub timestamp: f64,
    #[serde(default = "default_approval_ttl_secs")]
    pub ttl_secs: f64,
    #[serde(default)]
    pub origin: ApprovalOrigin,
}

impl PendingOsAction {
    pub fn new(
        confirmation_token: impl Into<String>,
        action: OsActionRequest,
        message: impl Into<String>,
        timestamp: f64,
    ) -> Self {
        Self {
            confirmation_token: confirmation_token.into(),
            action,
            message: message.into(),
            timestamp,
            ttl_secs: APPROVAL_TTL_SECS,
            origin: ApprovalOrigin::LocalOs,
        }
    }

    /// Overrides the confirmation TTL (in seconds) for this pending action.
    pub fn with_ttl_secs(mut self, ttl_secs: f64) -> Self {
        self.ttl_secs = ttl_secs;
        self
    }

    /// Overrides the approval origin for this pending action.
    pub fn with_origin(mut self, origin: ApprovalOrigin) -> Self {
        self.origin = origin;
        self
    }
}

impl std::fmt::Debug for PendingOsAction {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("PendingOsAction")
            .field("confirmation_token", &"[REDACTED]")
            .field("action", &self.action)
            .field("message", &self.message)
            .field("timestamp", &self.timestamp)
            .field("ttl_secs", &self.ttl_secs)
            .field("origin", &self.origin)
            .finish()
    }
}

/// Snapshot of the desktop OS environment: active top-level windows and inspected accessibility tree.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize, Default)]
pub struct UiaSnapshot {
    pub top_level_windows: Vec<WindowInfo>,
    pub foreground_tree: Option<UiElementNode>,
    pub inspected_at: f64,
}

impl UiaSnapshot {
    pub fn new(windows: Vec<WindowInfo>, tree: Option<UiElementNode>, inspected_at: f64) -> Self {
        Self {
            top_level_windows: windows,
            foreground_tree: tree,
            inspected_at,
        }
    }
}

/// OS state manager tracking accessibility trees and pending fail-closed confirmation actions.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize, Default)]
pub struct OsStateManager {
    snapshot: UiaSnapshot,
    pending_actions: Vec<PendingOsAction>,
}

impl OsStateManager {
    pub fn new() -> Self {
        Self::default()
    }

    pub fn snapshot(&self) -> &UiaSnapshot {
        &self.snapshot
    }

    pub fn pending_actions(&self) -> &[PendingOsAction] {
        &self.pending_actions
    }

    pub fn set_snapshot(
        &mut self,
        windows: Vec<WindowInfo>,
        tree: Option<UiElementNode>,
        inspected_at: f64,
    ) {
        self.snapshot = UiaSnapshot::new(windows, tree, inspected_at);
    }

    /// Adds a pending confirmation action. Enforces a cap of 50 actions by evicting oldest if necessary.
    pub fn add_pending_action(&mut self, action: PendingOsAction) {
        if self.pending_actions.len() >= MAX_PENDING_ACTIONS {
            self.pending_actions.remove(0);
        }
        self.pending_actions.push(action);
    }

    /// Removes and returns the pending action matching `confirmation_token`.
    pub fn resolve_pending_action(&mut self, token: &str) -> Option<PendingOsAction> {
        if let Some(pos) = self
            .pending_actions
            .iter()
            .position(|a| a.confirmation_token == token)
        {
            Some(self.pending_actions.remove(pos))
        } else {
            None
        }
    }

    /// Clears all pending confirmation actions.
    pub fn clear_pending_actions(&mut self) {
        self.pending_actions.clear();
    }

    /// Synchronizes remote approval items with pending actions:
    /// - Preserves `LocalOs` actions unconditionally.
    /// - For `RemoteHub` items, retains existing `PendingOsAction` instances to preserve their 600 ms arm gate.
    /// - Maps new items to `PendingOsAction { origin: ApprovalOrigin::RemoteHub { source }, ... }`.
    /// - Prunes `RemoteHub` actions that are no longer in `remote`.
    ///
    /// Returns `(newly_inserted_token_ids, changed)`.
    pub fn sync_remote_approvals(
        &mut self,
        remote: Vec<RemoteApprovalItem>,
    ) -> (Vec<String>, bool) {
        let remote_tokens: std::collections::HashSet<&str> =
            remote.iter().map(|r| r.token_id.as_str()).collect();
        let mut retained_tokens = std::collections::HashSet::new();
        let mut changed = false;

        self.pending_actions.retain(|action| match &action.origin {
            ApprovalOrigin::LocalOs => true,
            ApprovalOrigin::RemoteHub { .. } => {
                let keep = remote_tokens.contains(action.confirmation_token.as_str());
                if keep {
                    retained_tokens.insert(action.confirmation_token.clone());
                } else {
                    changed = true;
                }
                keep
            }
        });

        let mut new_tokens = Vec::new();
        for item in remote {
            if !retained_tokens.contains(&item.token_id) {
                retained_tokens.insert(item.token_id.clone());
                let new_action = PendingOsAction {
                    confirmation_token: item.token_id.clone(),
                    action: OsActionRequest::ListWindows,
                    message: item.summary,
                    timestamp: item.created_at,
                    ttl_secs: item.ttl_secs,
                    origin: ApprovalOrigin::RemoteHub {
                        source: item.source,
                    },
                };
                self.add_pending_action(new_action);
                new_tokens.push(item.token_id);
                changed = true;
            }
        }

        (new_tokens, changed)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn test_os_pending_actions_cap_and_resolve() {
        let mut manager = OsStateManager::new();
        for i in 0..60 {
            manager.add_pending_action(PendingOsAction::new(
                format!("tok_{i}"),
                OsActionRequest::ListWindows,
                format!("Action {i}"),
                i as f64,
            ));
        }
        assert_eq!(manager.pending_actions().len(), MAX_PENDING_ACTIONS);
        assert_eq!(manager.pending_actions()[0].confirmation_token, "tok_10");

        let resolved = manager.resolve_pending_action("tok_15");
        assert!(resolved.is_some());
        assert_eq!(resolved.unwrap().confirmation_token, "tok_15");
        assert_eq!(manager.pending_actions().len(), MAX_PENDING_ACTIONS - 1);

        assert!(manager.resolve_pending_action("non_existent").is_none());
    }

    #[test]
    fn remaining_ttl_handles_0_42_expired_and_clock_backwards() {
        let mid = remaining_ttl(100.0, 118.0, 60.0);
        assert_eq!(mid.remaining_secs, 42);
        assert!(!mid.expired);
        assert!((mid.ratio - 0.7).abs() < 1e-3);

        let exact_zero = remaining_ttl(100.0, 160.0, 60.0);
        assert_eq!(exact_zero.remaining_secs, 0);
        assert!(exact_zero.expired);
        assert_eq!(exact_zero.ratio, 0.0);

        let overdue = remaining_ttl(100.0, 200.0, 60.0);
        assert!(overdue.expired);
        assert_eq!(overdue.remaining_secs, 0);

        let backwards = remaining_ttl(100.0, 90.0, 60.0);
        assert!(!backwards.expired);
        assert_eq!(backwards.remaining_secs, 60);
        assert_eq!(backwards.ratio, 1.0);
    }

    #[test]
    fn arm_gate_requires_600ms() {
        use std::time::{Duration, Instant};
        let t0 = Instant::now();
        let gate = ApprovalArmGate::new(t0);
        assert!(!gate.is_armed_at(t0));
        assert!(!gate.is_armed_at(t0 + Duration::from_millis(599)));
        assert!(gate.is_armed_at(t0 + Duration::from_millis(600)));
        assert!(gate.is_armed_at(t0 + Duration::from_secs(2)));
    }
}
