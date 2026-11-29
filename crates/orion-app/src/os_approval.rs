//! Human approval channel between the HUD and the OS action executor (QA-4 Q4-15, FIX-3).
//!
//! - [`HudApprovalHub::resolve`] is what the HUD Approve / Deny buttons end up calling.
//!   It is a HUMAN CHANNEL ONLY entry point: never expose it as an agent tool.
//! - [`HudApprovalHub`] also implements [`ApprovalProvider`], so an in-process
//!   `ComputerUseRouter::with_approval_provider` can ask the HUD. `request_approval`
//!   blocks the calling (worker) thread until the HUD decides or the timeout expires;
//!   it must never run on the GPUI thread.

use std::collections::HashMap;
use std::sync::Arc;
use std::sync::mpsc::{SyncSender, sync_channel};
use std::time::Duration;

use async_channel::Sender;
use orion_os_actions::{
    ActionError, ApprovalDecision, ApprovalProvider, ApprovalRequest, ElementTarget, OsAction,
    OsActionExecutor, WindowTarget, token_fingerprint,
};
use orion_protocol::os::OsActionRequest;
use orion_state::PendingOsAction;
use orion_state::store::OrionHudStore;
use parking_lot::Mutex;
use tracing::info;

use crate::bridge::BridgeUiEvent;

/// Upper bound for a HUD approval wait (the executor TTL is 60 s by default).
pub const MAX_APPROVAL_WAIT: Duration = Duration::from_secs(60);

/// Placeholder shown instead of a password value in the HUD card.
const HIDDEN_VALUE: &str = "[REDACTED]";

/// Connects HUD decisions with the executor's confirmation tokens.
pub struct HudApprovalHub {
    executor: Arc<OsActionExecutor>,
    store: OrionHudStore,
    ui: Option<Sender<BridgeUiEvent>>,
    waiters: Mutex<HashMap<String, SyncSender<bool>>>,
    timeout: Duration,
}

impl HudApprovalHub {
    /// `ui` (optional) receives a `StateUpdated` whenever a card is added or removed.
    pub fn new(
        executor: Arc<OsActionExecutor>,
        store: OrionHudStore,
        ui: Option<Sender<BridgeUiEvent>>,
    ) -> Self {
        let ttl = executor
            .policy()
            .confirmation_ttl
            .to_std()
            .unwrap_or(MAX_APPROVAL_WAIT);
        Self {
            executor,
            store,
            ui,
            waiters: Mutex::new(HashMap::new()),
            timeout: ttl.min(MAX_APPROVAL_WAIT),
        }
    }

    /// The executor whose confirmation tokens this hub resolves.
    pub fn executor(&self) -> &Arc<OsActionExecutor> {
        &self.executor
    }

    /// The reactive store containing HUD state.
    pub fn store(&self) -> &OrionHudStore {
        &self.store
    }

    /// Effective approval timeout (`min(policy.confirmation_ttl, MAX_APPROVAL_WAIT)`).
    pub fn timeout(&self) -> Duration {
        self.timeout
    }

    /// HUMAN CHANNEL ONLY: applies the HUD decision for `token`.
    ///
    /// The HUD card is removed in every case. If an [`ApprovalProvider`] request is
    /// waiting on this token, the decision is handed to it (the executor then approves or
    /// denies inside `execute_with_approval`). Otherwise the executor token is approved
    /// or discarded here.
    pub fn resolve(&self, token: &str, approve: bool) -> Result<(), ActionError> {
        let _ = self.store.resolve_pending_action(token);
        if !approve {
            info!(
                "OS action denied by the user ({})",
                token_fingerprint(token)
            );
        }
        let waiter = self.waiters.lock().remove(token);
        let res = match waiter {
            Some(tx) => {
                let _ = tx.try_send(approve);
                Ok(())
            }
            None if approve => self.executor.approve_confirmation(token).map(drop),
            None => self.executor.deny_confirmation(token).map(drop),
        };
        self.notify();
        res
    }

    pub fn notify(&self) {
        if let Some(tx) = &self.ui {
            let _ = tx.try_send(BridgeUiEvent::StateUpdated);
        }
    }

    /// Awaits human approval via `tokio::task::spawn_blocking` so async callers never stall
    /// a Tokio worker thread (`NEW-3`).
    pub async fn request_approval_async(
        hub: Arc<Self>,
        request: ApprovalRequest,
    ) -> ApprovalDecision {
        tokio::task::spawn_blocking(move || hub.request_approval(&request))
            .await
            .unwrap_or_else(|_| ApprovalDecision::Denied {
                reason: "approval wait task panicked or was cancelled".to_string(),
            })
    }
}

impl ApprovalProvider for HudApprovalHub {
    fn request_approval(&self, request: &ApprovalRequest) -> ApprovalDecision {
        let Some(pending) = self
            .executor
            .pending_confirmations()
            .into_iter()
            .find(|p| p.token_id == request.token_id)
        else {
            return ApprovalDecision::Denied {
                reason: "confirmation token is not pending".to_string(),
            };
        };

        let (tx, rx) = sync_channel(1);
        self.waiters.lock().insert(request.token_id.clone(), tx);
        self.store.add_pending_action(
            PendingOsAction::new(
                request.token_id.clone(),
                display_request(&pending.action),
                format!("{} — {}", request.summary, request.reason),
                chrono::Utc::now().timestamp_millis() as f64 / 1000.0,
            )
            .with_ttl_secs(self.timeout.as_secs_f64()),
        );
        self.notify();

        match rx.recv_timeout(self.timeout) {
            Ok(true) => ApprovalDecision::Approved,
            Ok(false) => ApprovalDecision::Denied {
                reason: "denied by the user in the HUD".to_string(),
            },
            Err(_) => {
                self.waiters.lock().remove(&request.token_id);
                let _ = self.store.resolve_pending_action(&request.token_id);
                self.notify();
                ApprovalDecision::Denied {
                    reason: "no HUD decision before the timeout".to_string(),
                }
            }
        }
    }
}

fn element_label(target: &ElementTarget) -> String {
    match target {
        ElementTarget::AutomationId(id) => id.clone(),
        ElementTarget::Name(name) => name.clone(),
        ElementTarget::Selector {
            automation_id,
            name,
            ..
        } => automation_id
            .clone()
            .or_else(|| name.clone())
            .unwrap_or_default(),
    }
}

/// Best-effort mapping of an executor action to the protocol type the HUD card renders.
pub fn display_request(action: &OsAction) -> OsActionRequest {
    match action {
        OsAction::FocusWindow { target } => match target {
            WindowTarget::Hwnd(h) => OsActionRequest::FocusWindow {
                hwnd: Some(*h as u64),
                title: None,
            },
            WindowTarget::Title(t) | WindowTarget::TitleContains(t) => {
                OsActionRequest::FocusWindow {
                    hwnd: None,
                    title: Some(t.clone()),
                }
            }
        },
        OsAction::InvokeElement { target, window } | OsAction::ToggleElement { target, window } => {
            OsActionRequest::InvokeElement {
                automation_id_or_name: element_label(target),
                window: window.as_ref().map(ToString::to_string),
            }
        }
        OsAction::SetElementValue {
            target,
            value,
            is_password,
            ..
        } => OsActionRequest::SetElementValue {
            automation_id_or_name: element_label(target),
            value: if *is_password {
                HIDDEN_VALUE.to_string()
            } else {
                value.clone()
            },
        },
        OsAction::SendHotkey { keys } => OsActionRequest::SendHotkey { keys: keys.clone() },
        OsAction::TypeText { .. } => OsActionRequest::SetElementValue {
            automation_id_or_name: "<focus>".to_string(),
            value: HIDDEN_VALUE.to_string(),
        },
        OsAction::ClickCoordinates { x, y, .. } => OsActionRequest::InvokeElement {
            automation_id_or_name: format!("({x:.0}, {y:.0})"),
            window: None,
        },
    }
}
