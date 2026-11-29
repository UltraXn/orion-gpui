use std::sync::{Arc, RwLock, RwLockReadGuard};

use crate::approval::{ApprovalDecision, ApprovalProvider, ApprovalRequest};
use crate::audit::{AuditOutcome, AuditRecord, AuditRingLog};
use crate::backend::{MockOsActionBackend, OsActionBackend};
use crate::error::ActionError;
use crate::policy::{ActionSafetyPolicy, PendingConfirmation, PolicyDecision};
use crate::types::{
    ActionOutcome, ActionPlan, ActionResult, ElementTarget, MouseButton, OsAction, ResolvedTarget,
    WindowTarget, action_target_summary, format_window_identity,
};

/// Microsoft UFO-inspired Windows OS Action Executor with fail-closed safety guardrails.
pub struct OsActionExecutor {
    backend: Arc<dyn OsActionBackend>,
    policy: Arc<RwLock<ActionSafetyPolicy>>,
    audit: Arc<AuditRingLog>,
}

impl OsActionExecutor {
    /// Create a new executor with the given backend, policy, and audit ring.
    pub fn new(
        backend: Arc<dyn OsActionBackend>,
        policy: ActionSafetyPolicy,
        audit: Arc<AuditRingLog>,
    ) -> Self {
        Self {
            backend,
            policy: Arc::new(RwLock::new(policy)),
            audit,
        }
    }

    /// Construct a Mock executor for safe unit testing and headless validation.
    /// Default policy has `dry_run: true`.
    pub fn mock() -> (Self, Arc<MockOsActionBackend>) {
        Self::mock_with_policy(ActionSafetyPolicy::default())
    }

    /// Construct a Mock executor with custom policy.
    pub fn mock_with_policy(policy: ActionSafetyPolicy) -> (Self, Arc<MockOsActionBackend>) {
        let mock_backend = Arc::new(MockOsActionBackend::new());
        let audit = Arc::new(AuditRingLog::new(256));
        let executor = Self::new(mock_backend.clone(), policy, audit);
        (executor, mock_backend)
    }

    fn persistent_audit() -> Arc<AuditRingLog> {
        let audit = Arc::new(AuditRingLog::new(256));
        if let Some(path) = crate::audit::default_audit_path() {
            match crate::audit::jsonl_file_sink(&path) {
                Ok(sink) => audit.register_callback(sink),
                Err(e) => tracing::warn!("Persistent OS-action audit unavailable at {path:?}: {e}"),
            }
        }
        audit
    }

    /// Native Windows executor (own UIA STA worker) with a persistent JSONL audit sink.
    #[cfg(windows)]
    pub fn native(policy: ActionSafetyPolicy) -> Result<Self, ActionError> {
        let backend = Arc::new(crate::backend::Win32UiaActionBackend::new()?);
        Ok(Self::new(backend, policy, Self::persistent_audit()))
    }

    /// Native Windows executor sharing an existing UIA STA worker.
    #[cfg(windows)]
    pub fn native_with_uia(
        policy: ActionSafetyPolicy,
        uia: orion_os_uia::StaUiAutomationBackend,
    ) -> Self {
        let backend = Arc::new(crate::backend::Win32UiaActionBackend::with_uia(uia));
        Self::new(backend, policy, Self::persistent_audit())
    }

    /// Stub executor on non-Windows platforms.
    #[cfg(not(windows))]
    pub fn native(policy: ActionSafetyPolicy) -> Result<Self, ActionError> {
        let backend = Arc::new(crate::backend::StubActionBackend::new());
        Ok(Self::new(backend, policy, Self::persistent_audit()))
    }

    fn read_policy(&self) -> RwLockReadGuard<'_, ActionSafetyPolicy> {
        match self.policy.read() {
            Ok(g) => g,
            Err(p) => p.into_inner(),
        }
    }

    /// Access the underlying audit ring buffer.
    pub fn audit_log(&self) -> Arc<AuditRingLog> {
        self.audit.clone()
    }

    /// Get all records currently in the audit ring log.
    pub fn audit_records(&self) -> Vec<AuditRecord> {
        self.audit.entries()
    }

    /// Snapshot of the safety policy.
    pub fn policy(&self) -> ActionSafetyPolicy {
        self.read_policy().clone()
    }

    /// Set DryRun mode dynamically.
    pub fn set_dry_run(&self, dry_run: bool) {
        match self.policy.write() {
            Ok(mut g) => g.dry_run = dry_run,
            Err(p) => p.into_inner().dry_run = dry_run,
        }
    }

    /// Replaces the static write-destination allowlist in place (normalized lowercase, non-empty).
    pub fn set_allowed_write_processes(&self, processes: impl IntoIterator<Item = String>) {
        match self.policy.write() {
            Ok(mut g) => g.set_allowed_write_processes(processes),
            Err(p) => p.into_inner().set_allowed_write_processes(processes),
        }
    }

    /// Register a known child or companion process PID as permanently hard-blocked (self-protection).
    pub fn register_hard_blocked_pid(&self, pid: u32) {
        if pid == 0 {
            return;
        }
        match self.policy.write() {
            Ok(mut g) => {
                g.hard_blocked_pids.insert(pid);
            }
            Err(p) => {
                p.into_inner().hard_blocked_pids.insert(pid);
            }
        }
    }

    /// Resolve the security facts of an action (window identity, IsPassword) through the
    /// backend. Failures are recorded in `probe_error`, which makes the policy block.
    pub fn resolve(&self, action: &OsAction) -> ResolvedTarget {
        let mut r = ResolvedTarget::default();
        let outcome: Result<(), ActionError> = (|| {
            match action {
                OsAction::FocusWindow { target } => {
                    r.window = self.backend.resolve_window(Some(target))?;
                }
                OsAction::InvokeElement { window, .. } | OsAction::ToggleElement { window, .. } => {
                    if let Some(w) = window {
                        r.window = self.backend.resolve_window(Some(w))?;
                    }
                }
                OsAction::SetElementValue { target, window, .. } => {
                    if let Some(w) = window {
                        r.window = self.backend.resolve_window(Some(w))?;
                        let effective = r
                            .window
                            .as_ref()
                            .filter(|id| id.hwnd != 0)
                            .map(|id| WindowTarget::Hwnd(id.hwnd as usize as isize));
                        r.element_is_password = Some(
                            self.backend
                                .element_is_password(target, effective.as_ref().unwrap_or(w))?,
                        );
                    }
                }
                OsAction::SendHotkey { keys } => {
                    r.window = self.backend.resolve_window(None)?;
                    if crate::policy::is_paste_or_write_keys(keys) {
                        r.element_is_password = Some(self.backend.focused_element_is_password()?);
                    }
                }
                OsAction::TypeText { window, .. } => {
                    r.window = self.backend.resolve_window(window.as_ref())?;
                    if window.is_some() && r.window.is_none() {
                        return Err(ActionError::PolicyBlocked {
                            reason: "Target window for TypeText could not be resolved".to_string(),
                            requires_confirmation: false,
                            pending_token_id: None,
                        });
                    }
                    r.element_is_password = Some(self.backend.focused_element_is_password()?);
                }
                OsAction::ClickCoordinates { x, y, window, .. } => {
                    let point_win = self.backend.window_at_point(*x, *y)?;
                    r.window = match window {
                        Some(w) => {
                            let named = self.backend.resolve_window(Some(w))?;
                            if named.is_none() || point_win != named {
                                let named_desc = named
                                    .as_ref()
                                    .map(format_window_identity)
                                    .unwrap_or_else(|| "none".to_string());
                                let point_desc = point_win
                                    .as_ref()
                                    .map(format_window_identity)
                                    .unwrap_or_else(|| "none".to_string());
                                return Err(ActionError::PolicyBlocked {
                                    reason: format!(
                                        "Click coordinates ({x:.1}, {y:.1}) resolved to {point_desc}, which does not match named window {named_desc}"
                                    ),
                                    requires_confirmation: false,
                                    pending_token_id: None,
                                });
                            }
                            named
                        }
                        None => point_win,
                    };
                    r.element_is_password =
                        Some(self.backend.element_at_point_is_password(*x, *y)?);
                }
            }
            if let Some(w) = &r.window
                && w.hwnd != 0
            {
                r.owner_windows = self.backend.window_owners(w.hwnd)?;
            }
            Ok(())
        })();
        if let Err(e) = outcome {
            r.probe_error = Some(e.to_string());
        }
        r
    }

    /// Inspect and generate a preview plan for an action without executing it.
    /// Uses the same assessment as `execute`, so preview and enforcement agree.
    pub fn plan(&self, action: &OsAction) -> ActionPlan {
        let resolved = self.resolve(action);
        self.read_policy().plan(action, &resolved)
    }

    /// Issue a confirmation token for an action in advance. The token still needs a human
    /// approval (`approve_confirmation`) before it can be used.
    pub fn request_confirmation(&self, action: &OsAction) -> Result<String, ActionError> {
        let resolved = self.resolve(action);
        let policy = self.read_policy();
        let reason = policy
            .plan(action, &resolved)
            .safety_reason
            .unwrap_or_else(|| "User confirmation required".to_string());
        let target_summary = action_target_summary(action, resolved.window.as_ref());
        policy.confirmations.issue_token_with_target(
            action,
            Some(target_summary),
            resolved.window,
            reason,
            policy.confirmation_ttl,
        )
    }

    /// HUMAN CHANNEL ONLY (HUD button / voice of Nero): approve a pending confirmation.
    /// Never expose this to the agent (MCP tools, LLM tool calls).
    pub fn approve_confirmation(&self, token: &str) -> Result<PendingConfirmation, ActionError> {
        let confirmations = self.read_policy().confirmations.clone();
        let res = confirmations.approve(token);
        match &res {
            Ok(p) => self.audit.record(
                &p.action_type,
                &p.target_summary,
                AuditOutcome::Confirmed,
                "Approved by human out-of-band",
                Some(token.to_string()),
            ),
            Err(e) => self.audit.record(
                "confirmation",
                "approve",
                AuditOutcome::Failed,
                format!("Approval failed: {e}"),
                Some(token.to_string()),
            ),
        };
        res
    }

    /// HUMAN CHANNEL ONLY: deny (discard) a pending confirmation.
    pub fn deny_confirmation(&self, token: &str) -> Result<PendingConfirmation, ActionError> {
        let confirmations = self.read_policy().confirmations.clone();
        let res = confirmations.deny(token);
        if let Ok(p) = &res {
            self.audit.record(
                &p.action_type,
                &p.target_summary,
                AuditOutcome::Blocked,
                "Denied by human out-of-band",
                Some(token.to_string()),
            );
        }
        res
    }

    /// Pending confirmations to show to the human (HUD).
    pub fn pending_confirmations(&self) -> Vec<PendingConfirmation> {
        self.read_policy().confirmations.list_active()
    }

    /// Authorize a read tool. `hwnd = Some(h)` reads that window, `None` the foreground
    /// window; `needs_window = false` (window listing) only applies rate limit and audit.
    /// Returns the window handle that was authorized (0 = none / foreground unknown).
    pub fn authorize_read(
        &self,
        kind: &str,
        hwnd: Option<u64>,
        needs_window: bool,
    ) -> Result<u64, ActionError> {
        let mut resolved = ResolvedTarget::default();
        if needs_window {
            if let Some(h) = hwnd
                && (h == 0 || h > isize::MAX as u64)
            {
                resolved.probe_error = Some(
                    "Invalid window handle (hwnd <= 0 or out of range) is not permitted"
                        .to_string(),
                );
            } else {
                let target = hwnd.map(|h| WindowTarget::Hwnd(h as usize as isize));
                match self.backend.resolve_window(target.as_ref()) {
                    Ok(w) => resolved.window = w,
                    Err(e) => resolved.probe_error = Some(e.to_string()),
                }
                if resolved.probe_error.is_none() {
                    match &resolved.window {
                        None => {
                            resolved.probe_error = Some(
                                "No target or foreground window available to read".to_string(),
                            );
                        }
                        Some(w) if w.hwnd == 0 => {
                            resolved.probe_error = Some(
                                "Target window handle could not be resolved (hwnd 0)".to_string(),
                            );
                        }
                        _ => {}
                    }
                }
                if resolved.probe_error.is_none()
                    && let Some(w) = &resolved.window
                    && w.hwnd != 0
                {
                    match self.backend.window_owners(w.hwnd) {
                        Ok(owners) => resolved.owner_windows = owners,
                        Err(e) => resolved.probe_error = Some(e.to_string()),
                    }
                }
            }
        }
        let target_desc = match &resolved.window {
            Some(w) => format!("Window 0x{:X} '{}' ({})", w.hwnd, w.title, w.process_name),
            None => hwnd.map_or("foreground".to_string(), |h| format!("hwnd(0x{h:X})")),
        };

        let decision = self.read_policy().evaluate_read(kind, &resolved);
        match decision {
            Ok(PolicyDecision::Blocked { reason }) => {
                self.audit
                    .record(kind, &target_desc, AuditOutcome::Blocked, &reason, None);
                Err(ActionError::PolicyBlocked {
                    reason,
                    requires_confirmation: false,
                    pending_token_id: None,
                })
            }
            Ok(_) => {
                self.audit.record(
                    kind,
                    &target_desc,
                    AuditOutcome::ReadAuthorized,
                    "Read authorized by policy",
                    None,
                );
                Ok(resolved.window.map(|w| w.hwnd).or(hwnd).unwrap_or_default())
            }
            Err(e) => {
                self.audit.record(
                    kind,
                    &target_desc,
                    AuditOutcome::Blocked,
                    format!("Read policy error: {e}"),
                    None,
                );
                Err(e)
            }
        }
    }

    /// Execute an action and, if it needs confirmation, ask the human through `approvals`.
    /// The token stays in-process: it is never part of the returned result.
    pub fn execute_with_approval(
        &self,
        action: OsAction,
        approvals: &dyn ApprovalProvider,
    ) -> Result<ActionResult, ActionError> {
        let first = self.execute(action.clone(), None)?;
        if first.outcome != ActionOutcome::RequiresConfirmation {
            return Ok(ActionResult {
                confirmation_token: None,
                ..first
            });
        }
        let Some(token) = first.confirmation_token.clone() else {
            return Err(ActionError::BackendError {
                message: "confirmation required but no token issued".to_string(),
            });
        };

        let request = ApprovalRequest {
            token_id: token.clone(),
            action_type: first.action_type.clone(),
            summary: first.summary.clone(),
            reason: first.details.clone(),
        };
        match approvals.request_approval(&request) {
            ApprovalDecision::Approved => {
                self.approve_confirmation(&token)?;
                let res = self.execute(action, Some(token))?;
                Ok(ActionResult {
                    confirmation_token: None,
                    ..res
                })
            }
            ApprovalDecision::Denied { reason } => {
                let _ = self.deny_confirmation(&token);
                Ok(ActionResult::new(
                    ActionOutcome::Blocked,
                    first.action_type,
                    first.summary,
                    format!(
                        "Human approval required and not granted ({reason}). {}",
                        first.details
                    ),
                    None,
                ))
            }
        }
    }

    /// Execute an OS action honoring DryRun, Denylist, Confirmation gates, and Audit logging.
    pub fn execute(
        &self,
        action: OsAction,
        confirmation_token: Option<String>,
    ) -> Result<ActionResult, ActionError> {
        let action_type = action.action_type();

        // 1. Resolve the real target once (window identity + IsPassword from UIA)
        let resolved = self.resolve(&action);
        let target_summary = action_target_summary(&action, resolved.window.as_ref());

        // 2. Audit log: Attempted
        self.audit.record(
            action_type,
            &target_summary,
            AuditOutcome::Attempted,
            format!("Evaluating policy for {}", target_summary),
            confirmation_token.clone(),
        );

        // 3. Evaluate safety policy
        let decision =
            self.read_policy()
                .evaluate(&action, &resolved, confirmation_token.as_deref());

        let decision = match decision {
            Ok(d) => d,
            Err(e) => {
                self.audit.record(
                    action_type,
                    &target_summary,
                    AuditOutcome::Blocked,
                    format!("Policy evaluation error: {}", e),
                    confirmation_token,
                );
                return Err(e);
            }
        };

        match decision {
            PolicyDecision::RequiresConfirmation {
                reason,
                pending_token_id,
            } => {
                self.audit.record(
                    action_type,
                    &target_summary,
                    AuditOutcome::RequiresConfirmation,
                    format!("Pending human approval: {}", reason),
                    Some(pending_token_id.clone()),
                );

                Ok(ActionResult::new(
                    ActionOutcome::RequiresConfirmation,
                    action_type,
                    target_summary,
                    format!("Confirmation required: {}", reason),
                    Some(pending_token_id),
                ))
            }
            PolicyDecision::Blocked { reason } => {
                self.audit.record(
                    action_type,
                    &target_summary,
                    AuditOutcome::Blocked,
                    format!("Permanently blocked by policy: {}", reason),
                    confirmation_token,
                );

                Ok(ActionResult::new(
                    ActionOutcome::Blocked,
                    action_type,
                    target_summary,
                    format!("Blocked: {}", reason),
                    None,
                ))
            }
            PolicyDecision::DryRunSimulated { summary } => {
                self.audit.record(
                    action_type,
                    &target_summary,
                    AuditOutcome::DryRunSimulated,
                    &summary,
                    confirmation_token,
                );

                Ok(ActionResult::new(
                    ActionOutcome::SimulatedDryRun,
                    action_type,
                    target_summary,
                    summary,
                    None,
                ))
            }
            PolicyDecision::Allowed => {
                // Immediate re-validation right before global input (SendHotkey, TypeText, ClickCoordinates).
                // If the target changed or cannot be verified, block.
                if let Err(reason) = self.revalidate_global_input(&action, &resolved) {
                    self.audit.record(
                        action_type,
                        &target_summary,
                        AuditOutcome::Blocked,
                        format!("Blocked immediately before execution: {reason}"),
                        confirmation_token,
                    );
                    return Ok(ActionResult::new(
                        ActionOutcome::Blocked,
                        action_type,
                        target_summary,
                        format!("Blocked: {reason}"),
                        None,
                    ));
                }

                // Act on the window that was evaluated (no second title lookup: no TOCTOU).
                let pinned = resolved
                    .window
                    .as_ref()
                    .filter(|w| w.hwnd != 0)
                    .map(|w| WindowTarget::Hwnd(w.hwnd as usize as isize));
                let win = |requested: &Option<WindowTarget>| -> Option<WindowTarget> {
                    match requested {
                        Some(_) => pinned.clone().or_else(|| requested.clone()),
                        None => None,
                    }
                };

                let exec_result = match &action {
                    OsAction::FocusWindow { target } => {
                        let t = pinned.clone().unwrap_or_else(|| target.clone());
                        self.backend.focus_window(&t)
                    }
                    OsAction::InvokeElement { target, window } => {
                        self.backend.invoke_element(target, win(window).as_ref())
                    }
                    OsAction::ToggleElement { target, window } => {
                        self.backend.toggle_element(target, win(window).as_ref())
                    }
                    OsAction::SetElementValue {
                        target,
                        value,
                        window,
                        ..
                    } => self
                        .backend
                        .set_element_value(target, value, win(window).as_ref()),
                    OsAction::SendHotkey { keys } => self.backend.send_hotkey(keys),
                    OsAction::TypeText { text, window } => {
                        self.backend.type_text(text, win(window).as_ref())
                    }
                    OsAction::ClickCoordinates {
                        x,
                        y,
                        button,
                        window,
                    } => self
                        .backend
                        .click_coordinates(*x, *y, *button, win(window).as_ref()),
                };

                match exec_result {
                    Ok(details) => {
                        self.audit.record(
                            action_type,
                            &target_summary,
                            AuditOutcome::Executed,
                            &details,
                            confirmation_token,
                        );

                        Ok(ActionResult::new(
                            ActionOutcome::Executed,
                            action_type,
                            target_summary,
                            details,
                            None,
                        ))
                    }
                    Err(ActionError::PolicyBlocked { reason, .. }) => {
                        self.audit.record(
                            action_type,
                            &target_summary,
                            AuditOutcome::Blocked,
                            format!("Blocked at execution: {reason}"),
                            confirmation_token,
                        );

                        Ok(ActionResult::new(
                            ActionOutcome::Blocked,
                            action_type,
                            target_summary,
                            format!("Blocked: {reason}"),
                            None,
                        ))
                    }
                    Err(e) => {
                        self.audit.record(
                            action_type,
                            &target_summary,
                            AuditOutcome::Failed,
                            format!("Execution failed: {}", e),
                            confirmation_token,
                        );
                        Err(e)
                    }
                }
            }
        }
    }

    /// Focus a window by HWND or title.
    pub fn focus_window(
        &self,
        target: WindowTarget,
        token: Option<String>,
    ) -> Result<ActionResult, ActionError> {
        self.execute(OsAction::FocusWindow { target }, token)
    }

    /// Invoke an element using UIA InvokePattern (zero mouse coordinate guessing).
    pub fn invoke_element(
        &self,
        target: ElementTarget,
        window: Option<WindowTarget>,
        token: Option<String>,
    ) -> Result<ActionResult, ActionError> {
        self.execute(OsAction::InvokeElement { target, window }, token)
    }

    /// Toggle an element using UIA TogglePattern (checkbox, switch).
    pub fn toggle_element(
        &self,
        target: ElementTarget,
        window: Option<WindowTarget>,
        token: Option<String>,
    ) -> Result<ActionResult, ActionError> {
        self.execute(OsAction::ToggleElement { target, window }, token)
    }

    /// Set element text value using UIA ValuePattern. `is_password` is OR-ed with the
    /// `IsPassword` property read from UIA; it can only make the policy stricter.
    pub fn set_element_value(
        &self,
        target: ElementTarget,
        value: String,
        is_password: bool,
        window: Option<WindowTarget>,
        token: Option<String>,
    ) -> Result<ActionResult, ActionError> {
        self.execute(
            OsAction::SetElementValue {
                target,
                value,
                is_password,
                window,
            },
            token,
        )
    }

    /// Send hotkey chord.
    pub fn send_hotkey(
        &self,
        keys: Vec<String>,
        token: Option<String>,
    ) -> Result<ActionResult, ActionError> {
        self.execute(OsAction::SendHotkey { keys }, token)
    }

    /// Type text into desktop or targeted window.
    pub fn type_text(
        &self,
        text: String,
        window: Option<WindowTarget>,
        token: Option<String>,
    ) -> Result<ActionResult, ActionError> {
        self.execute(OsAction::TypeText { text, window }, token)
    }

    /// Click at coordinates (fallback last resort).
    pub fn click_coordinates(
        &self,
        x: f64,
        y: f64,
        button: MouseButton,
        window: Option<WindowTarget>,
        token: Option<String>,
    ) -> Result<ActionResult, ActionError> {
        self.execute(
            OsAction::ClickCoordinates {
                x,
                y,
                button,
                window,
            },
            token,
        )
    }

    /// Execute a unified protocol `OsActionRequest` returning `OsActionResult`.
    pub fn execute_protocol_request(
        &self,
        request: orion_protocol::os::OsActionRequest,
        confirmation_token: Option<String>,
    ) -> orion_protocol::os::OsActionResult {
        match OsAction::try_from(request) {
            Ok(action) => match self.execute(action, confirmation_token) {
                Ok(result) => result.to_protocol_result(),
                Err(err) => orion_protocol::os::OsActionResult::err(err.to_string()),
            },
            Err(err) => orion_protocol::os::OsActionResult::err(err.to_string()),
        }
    }

    fn verify_foreground_and_password(
        &self,
        resolved: &ResolvedTarget,
        check_password: bool,
    ) -> Result<(), String> {
        let current_fg = self
            .backend
            .resolve_window(None)
            .map_err(|e| format!("Failed to verify foreground window before input: {e}"))?;
        if current_fg != resolved.window {
            let expected = resolved
                .window
                .as_ref()
                .map(format_window_identity)
                .unwrap_or_else(|| "none".to_string());
            let actual = current_fg
                .as_ref()
                .map(format_window_identity)
                .unwrap_or_else(|| "none".to_string());
            return Err(format!(
                "Foreground window changed immediately before global input (expected {expected}, got {actual})"
            ));
        }
        if check_password {
            let (hard_block, check_pwd) = {
                let p = self.read_policy();
                (
                    p.hard_block_passwords,
                    p.hard_block_passwords || p.block_password_fields,
                )
            };
            if check_pwd {
                let focused_pwd = self.backend.focused_element_is_password().map_err(|e| {
                    format!("Failed to verify focused element IsPassword before input: {e}")
                })?;
                if focused_pwd && (hard_block || resolved.element_is_password != Some(true)) {
                    return Err(
                        "Focused element became an IsPassword field immediately before global input"
                            .to_string(),
                    );
                }
            }
        }
        Ok(())
    }

    fn revalidate_global_input(
        &self,
        action: &OsAction,
        resolved: &ResolvedTarget,
    ) -> Result<(), String> {
        match action {
            OsAction::SendHotkey { keys } => self.verify_foreground_and_password(
                resolved,
                crate::policy::is_paste_or_write_keys(keys),
            ),
            OsAction::TypeText { window, .. } => {
                if let Some(requested) = window {
                    let focus_target = resolved
                        .window
                        .as_ref()
                        .filter(|w| w.hwnd != 0)
                        .map(|w| WindowTarget::Hwnd(w.hwnd as usize as isize))
                        .unwrap_or_else(|| requested.clone());
                    self.backend.focus_window(&focus_target).map_err(|e| {
                        format!("Failed to focus target window before TypeText: {e}")
                    })?;
                }
                self.verify_foreground_and_password(resolved, true)
            }
            OsAction::ClickCoordinates { x, y, window, .. } => {
                let current_point = self.backend.window_at_point(*x, *y).map_err(|e| {
                    format!("Failed to verify window at point ({x}, {y}) before input: {e}")
                })?;
                if current_point != resolved.window || (window.is_some() && current_point.is_none())
                {
                    let expected = resolved
                        .window
                        .as_ref()
                        .map(format_window_identity)
                        .unwrap_or_else(|| "none".to_string());
                    let actual = current_point
                        .as_ref()
                        .map(format_window_identity)
                        .unwrap_or_else(|| "none".to_string());
                    return Err(format!(
                        "Window at point ({x}, {y}) changed or does not match target immediately before global input (expected {expected}, got {actual})"
                    ));
                }
                Ok(())
            }
            _ => Ok(()),
        }
    }
}
