pub mod approval;
pub mod audit;
pub mod backend;
pub mod error;
pub mod executor;
pub mod keys;
pub mod policy;
pub mod types;

pub use approval::{ApprovalDecision, ApprovalProvider, ApprovalRequest, DenyAllApprovals};
pub use audit::{
    AuditCallback, AuditOutcome, AuditRecord, AuditRingLog, default_audit_path, jsonl_file_sink,
};
pub use backend::{MockOsActionBackend, OsActionBackend};
pub use error::ActionError;
pub use executor::OsActionExecutor;
pub use keys::{Chord, canonical_key, parse_chord, parse_chord_spec};
pub use orion_os_uia::WindowIdentity;
pub use policy::{
    ActionSafetyPolicy, Assessment, ConfirmationManager, PendingConfirmation, PolicyDecision,
    ProcessWriteLease, RateLimiter, token_fingerprint,
};
pub use types::{
    ActionOutcome, ActionPlan, ActionResult, ElementTarget, MouseButton, OsAction, ResolvedTarget,
    WindowTarget, action_target_summary, format_window_identity,
};

#[cfg(windows)]
pub use backend::Win32UiaActionBackend;

#[cfg(not(windows))]
pub use backend::StubActionBackend;

#[cfg(test)]
mod tests {
    use super::*;
    use chrono::{Duration, Utc};
    use std::sync::Arc;
    use std::sync::atomic::{AtomicUsize, Ordering};

    fn keys(v: &[&str]) -> Vec<String> {
        v.iter().map(|s| s.to_string()).collect()
    }

    /// Live (non dry-run) default policy without rate limit, for deterministic tests.
    fn live() -> ActionSafetyPolicy {
        ActionSafetyPolicy::with_dry_run(false).without_rate_limit()
    }

    fn calc() -> Option<WindowTarget> {
        Some(WindowTarget::Title("Calculator".to_string()))
    }

    fn notepad() -> WindowIdentity {
        WindowIdentity {
            hwnd: 0x1100,
            title: "notes.txt - Notepad".into(),
            class_name: "Notepad".into(),
            process_id: 101,
            process_name: "notepad.exe".into(),
        }
    }

    #[test]
    fn test_dry_run_default_behavior() {
        let (executor, mock) = OsActionExecutor::mock();
        assert!(
            executor.policy().dry_run,
            "Default executor must have dry_run = true"
        );

        let action = OsAction::FocusWindow {
            target: WindowTarget::Title("Notepad".to_string()),
        };

        let result = executor
            .execute(action, None)
            .expect("DryRun execution must succeed");
        assert_eq!(result.outcome, ActionOutcome::SimulatedDryRun);
        assert!(result.details.contains("DryRun: would execute"));
        assert!(mock.focus_calls.lock().unwrap().is_empty());

        let records = executor.audit_records();
        assert_eq!(records.len(), 2);
        assert_eq!(records[0].outcome, AuditOutcome::Attempted);
        assert_eq!(records[1].outcome, AuditOutcome::DryRunSimulated);
    }

    /// Q3-01: the token alone is useless; only a human approval makes it valid.
    #[test]
    fn test_denylist_alt_f4_requires_human_approval() {
        let (executor, mock) = OsActionExecutor::mock_with_policy(live());
        mock.set_foreground_window(Some(notepad()));
        let action = OsAction::SendHotkey {
            keys: keys(&["Alt", "F4"]),
        };

        let result = executor.execute(action.clone(), None).unwrap();
        assert_eq!(result.outcome, ActionOutcome::RequiresConfirmation);
        let token = result.confirmation_token.expect("Token must be issued");

        // Re-sending the token without approval: rejected, not consumed.
        let err = executor
            .execute(action.clone(), Some(token.clone()))
            .unwrap_err();
        assert!(
            matches!(&err, ActionError::InvalidConfirmationToken { reason, .. } if reason.contains("pending human approval")),
            "{err:?}"
        );
        assert!(mock.send_hotkey_calls.lock().unwrap().is_empty());

        // Invalid token
        assert!(matches!(
            executor.execute(action.clone(), Some("CONFIRM-INVALID-999".into())),
            Err(ActionError::InvalidConfirmationToken { .. })
        ));

        // Human approves out-of-band, then the exact action executes once.
        executor.approve_confirmation(&token).unwrap();
        let ok = executor
            .execute(action.clone(), Some(token.clone()))
            .unwrap();
        assert_eq!(ok.outcome, ActionOutcome::Executed);
        assert_eq!(mock.send_hotkey_calls.lock().unwrap().len(), 1);

        // Single use
        assert!(matches!(
            executor.execute(action, Some(token)),
            Err(ActionError::InvalidConfirmationToken { .. })
        ));
    }

    /// Q3-01: execute_with_approval keeps the token in-process and uses the provider.
    #[test]
    fn test_execute_with_approval_provider() {
        struct Approve;
        impl ApprovalProvider for Approve {
            fn request_approval(&self, r: &ApprovalRequest) -> ApprovalDecision {
                assert!(r.summary.contains("Alt+F4"));
                ApprovalDecision::Approved
            }
        }
        let (executor, mock) = OsActionExecutor::mock_with_policy(live());
        mock.set_foreground_window(Some(notepad()));
        let action = OsAction::SendHotkey {
            keys: keys(&["Alt", "F4"]),
        };

        let denied = executor
            .execute_with_approval(action.clone(), &DenyAllApprovals)
            .unwrap();
        assert_eq!(denied.outcome, ActionOutcome::Blocked);
        assert!(denied.confirmation_token.is_none());
        assert!(mock.send_hotkey_calls.lock().unwrap().is_empty());
        assert!(
            executor.pending_confirmations().is_empty(),
            "denied token must be discarded"
        );

        let approved = executor.execute_with_approval(action, &Approve).unwrap();
        assert_eq!(approved.outcome, ActionOutcome::Executed);
        assert!(approved.confirmation_token.is_none());
        assert_eq!(mock.send_hotkey_calls.lock().unwrap().len(), 1);
    }

    #[test]
    fn test_deny_confirmation_discards_token() {
        let (executor, mock) = OsActionExecutor::mock_with_policy(live());
        mock.set_foreground_window(Some(notepad()));
        let action = OsAction::SendHotkey {
            keys: keys(&["Win", "R"]),
        };
        let token = executor
            .execute(action.clone(), None)
            .unwrap()
            .confirmation_token
            .unwrap();
        executor.deny_confirmation(&token).unwrap();
        assert!(executor.approve_confirmation(&token).is_err());
        assert!(executor.execute(action, Some(token)).is_err());
        assert!(mock.send_hotkey_calls.lock().unwrap().is_empty());
    }

    #[test]
    fn test_denylist_blocking_ctrl_alt_delete() {
        let (executor, mock) = OsActionExecutor::mock_with_policy(live());
        mock.set_foreground_window(Some(notepad()));
        let result = executor
            .send_hotkey(keys(&["Ctrl", "Alt", "Delete"]), None)
            .unwrap();
        assert_eq!(result.outcome, ActionOutcome::RequiresConfirmation);
        assert!(result.details.contains("Dangerous hotkey chord"));
    }

    /// Q3-05: hard block is the default; even a human-approved token cannot unlock it.
    #[test]
    fn test_password_fields_hard_blocked_by_default() {
        let (executor, mock) = OsActionExecutor::mock_with_policy(live());
        assert!(executor.policy().hard_block_passwords);

        let action = OsAction::SetElementValue {
            target: ElementTarget::AutomationId("password_input".to_string()),
            value: "SuperSecret123!".to_string(),
            is_password: true,
            window: calc(),
        };
        let result = executor.execute(action.clone(), None).unwrap();
        assert_eq!(result.outcome, ActionOutcome::Blocked);
        assert!(result.confirmation_token.is_none());
        assert!(
            result
                .details
                .contains("Total block on password/credential fields")
        );

        let with_tok = executor
            .execute(action, Some("CONFIRM-FAKE-TOKEN".to_string()))
            .unwrap();
        assert_eq!(with_tok.outcome, ActionOutcome::Blocked);
        assert!(mock.set_value_calls.lock().unwrap().is_empty());
    }

    /// Q3-05: the caller lies (`is_password: false`) but UIA says IsPassword → Blocked.
    #[test]
    fn test_is_password_is_checked_against_uia_not_the_caller_flag() {
        let (executor, mock) = OsActionExecutor::mock_with_policy(live());
        let pwd = ElementTarget::AutomationId("txt_pwd".to_string());
        mock.set_password_element(pwd.clone());

        let res = executor
            .set_element_value(pwd, "hunter2".into(), false, calc(), None)
            .unwrap();
        assert_eq!(res.outcome, ActionOutcome::Blocked);
        assert!(mock.set_value_calls.lock().unwrap().is_empty());

        // Soft mode: confirmation (human) instead of a hard block.
        let soft = live().with_hard_block_passwords(false);
        let (executor, mock) = OsActionExecutor::mock_with_policy(soft);
        let pwd = ElementTarget::AutomationId("txt_pwd".to_string());
        mock.set_password_element(pwd.clone());
        let res = executor
            .set_element_value(pwd, "hunter2".into(), false, calc(), None)
            .unwrap();
        assert_eq!(res.outcome, ActionOutcome::RequiresConfirmation);

        // Default destination (unknown process) now requires confirmation under N-1.
        let non_allowlisted = executor
            .set_element_value(
                ElementTarget::AutomationId("txt_user".into()),
                "nero".into(),
                false,
                calc(),
                None,
            )
            .unwrap();
        assert_eq!(non_allowlisted.outcome, ActionOutcome::RequiresConfirmation);

        // Normal field on an explicitly allowlisted destination executes.
        let allowlisted_soft = live()
            .with_hard_block_passwords(false)
            .with_allowed_write_processes(&["calc.exe"]);
        let (executor2, mock2) = OsActionExecutor::mock_with_policy(allowlisted_soft);
        let calc_target = WindowTarget::Title("Calculator".to_string());
        mock2.set_simulated_window(
            calc_target.clone(),
            WindowIdentity {
                hwnd: 0xC1,
                title: "Calculator".into(),
                class_name: "ApplicationFrameWindow".into(),
                process_id: 77,
                process_name: "calc.exe".into(),
            },
        );
        let ok = executor2
            .set_element_value(
                ElementTarget::AutomationId("txt_user".into()),
                "nero".into(),
                false,
                Some(calc_target),
                None,
            )
            .unwrap();
        assert_eq!(ok.outcome, ActionOutcome::Executed);
    }

    /// Q3-05: if IsPassword cannot be read the policy fails closed.
    #[test]
    fn test_probe_failure_blocks() {
        let (executor, mock) = OsActionExecutor::mock_with_policy(live());
        mock.set_fail_probes(Some("UIA unavailable".into()));
        let res = executor
            .set_element_value(
                ElementTarget::AutomationId("txt_user".into()),
                "x".into(),
                false,
                calc(),
                None,
            )
            .unwrap();
        assert_eq!(res.outcome, ActionOutcome::Blocked);
        assert!(res.details.contains("could not be verified"));
    }

    #[test]
    fn test_denylist_blocking_uac_and_privileged_windows() {
        let (executor, _) = OsActionExecutor::mock_with_policy(live());
        let result = executor
            .focus_window(
                WindowTarget::Title("User Account Control".to_string()),
                None,
            )
            .unwrap();
        assert_eq!(result.outcome, ActionOutcome::RequiresConfirmation);
        assert!(result.details.contains("privileged / UAC denylist"));
    }

    /// Q3-06: privileged windows are recognised by process and class, not only by title.
    #[test]
    fn test_privileged_window_by_process_and_class() {
        let (executor, mock) = OsActionExecutor::mock_with_policy(live());
        let disguised = WindowTarget::Title("Harmless".to_string());
        mock.set_simulated_window(
            disguised.clone(),
            WindowIdentity {
                hwnd: 0x10,
                title: "Harmless".into(),
                class_name: "TaskManagerWindow".into(),
                process_id: 42,
                process_name: "Taskmgr.exe".into(),
            },
        );
        let res = executor.focus_window(disguised, None).unwrap();
        assert_eq!(res.outcome, ActionOutcome::RequiresConfirmation);
        assert!(res.details.contains("taskmgr.exe"));

        let console = WindowTarget::Title("dev".to_string());
        mock.set_simulated_window(
            console.clone(),
            WindowIdentity {
                hwnd: 0x11,
                title: "dev".into(),
                class_name: "ConsoleWindowClass".into(),
                process_id: 43,
                process_name: "something.exe".into(),
            },
        );
        let res = executor.focus_window(console, None).unwrap();
        assert_eq!(res.outcome, ActionOutcome::RequiresConfirmation);

        // A real hwnd whose process identity cannot be read is blocked fail-closed (F-5).
        let unknown = WindowTarget::Hwnd(0x12);
        mock.set_simulated_window(
            unknown.clone(),
            WindowIdentity {
                hwnd: 0x12,
                title: "elevated".into(),
                ..WindowIdentity::default()
            },
        );
        let res = executor.focus_window(unknown, None).unwrap();
        assert_eq!(res.outcome, ActionOutcome::Blocked);
        assert!(mock.focus_calls.lock().unwrap().is_empty());
    }

    /// Q3-02: tokens are random and bound to the exact action.
    #[test]
    fn test_token_bound_to_exact_action() {
        let (executor, mock) = OsActionExecutor::mock_with_policy(live());
        mock.set_foreground_window(Some(notepad()));
        let alt_f4 = OsAction::SendHotkey {
            keys: keys(&["Alt", "F4"]),
        };
        let token = executor.request_confirmation(&alt_f4).unwrap();
        executor.approve_confirmation(&token).unwrap();

        let win_r = OsAction::SendHotkey {
            keys: keys(&["LWin", "R"]),
        };
        let err = executor.execute(win_r, Some(token.clone())).unwrap_err();
        assert!(
            matches!(&err, ActionError::InvalidConfirmationToken { reason, .. } if reason.contains("was issued for")),
            "{err:?}"
        );
        // Burnt after a mismatched attempt.
        assert!(executor.execute(alt_f4, Some(token)).is_err());
        assert!(mock.send_hotkey_calls.lock().unwrap().is_empty());

        let focus_action = OsAction::FocusWindow {
            target: WindowTarget::Title("Windows Security".to_string()),
        };
        let t2 = executor.request_confirmation(&focus_action).unwrap();
        let t3 = executor.request_confirmation(&focus_action).unwrap();
        assert!(t2.starts_with("CONFIRM-") && t2.len() == "CONFIRM-".len() + 32);
        let common = t2
            .chars()
            .zip(t3.chars())
            .take_while(|(a, b)| a == b)
            .count();
        assert!(common < "CONFIRM-".len() + 8, "{t2} / {t3}");
    }

    #[test]
    fn test_token_expiration() {
        let mut policy = live();
        policy.confirmation_ttl = Duration::milliseconds(-10); // Expired immediately
        let (executor, mock) = OsActionExecutor::mock_with_policy(policy);
        mock.set_foreground_window(Some(notepad()));

        let action = OsAction::SendHotkey {
            keys: keys(&["Alt", "F4"]),
        };
        let token = executor.request_confirmation(&action).unwrap();
        assert!(executor.approve_confirmation(&token).is_err());
        let err = executor.execute(action, Some(token)).unwrap_err();
        assert!(matches!(err, ActionError::InvalidConfirmationToken { .. }));
    }

    /// Q3-02: the pending map is purged and bounded.
    #[test]
    fn test_pending_confirmations_are_bounded() {
        let mgr = ConfirmationManager::new();
        let action = OsAction::SendHotkey {
            keys: keys(&["Alt", "F4"]),
        };
        for _ in 0..policy::MAX_PENDING_CONFIRMATIONS {
            mgr.issue_token(&action, "r", Duration::seconds(60))
                .unwrap();
        }
        assert!(
            mgr.issue_token(&action, "r", Duration::seconds(60))
                .is_err()
        );

        let expiring = ConfirmationManager::new();
        for _ in 0..policy::MAX_PENDING_CONFIRMATIONS {
            expiring
                .issue_token(&action, "r", Duration::milliseconds(-1))
                .unwrap();
        }
        // Expired entries are purged on the next issue.
        expiring
            .issue_token(&action, "r", Duration::seconds(60))
            .unwrap();
        assert_eq!(expiring.len(), 1);
    }

    #[test]
    fn test_mock_window_focus_and_invoke() {
        let (executor, mock) = OsActionExecutor::mock_with_policy(live());
        let focus_res = executor
            .focus_window(WindowTarget::Title("Calculator".to_string()), None)
            .unwrap();
        assert_eq!(focus_res.outcome, ActionOutcome::Executed);
        assert_eq!(mock.focus_calls.lock().unwrap().len(), 1);

        // Under F-2, invoking an element outside the destination allowlist requires confirmation.
        let invoke_res = executor
            .invoke_element(
                ElementTarget::AutomationId("btn_equals".into()),
                calc(),
                None,
            )
            .unwrap();
        assert_eq!(invoke_res.outcome, ActionOutcome::RequiresConfirmation);
        assert!(mock.invoke_calls.lock().unwrap().is_empty());

        // With calc.exe explicitly allowlisted, invoke executes directly.
        let (exec_allow, mock_allow) =
            OsActionExecutor::mock_with_policy(live().with_allowed_write_processes(&["calc.exe"]));
        mock_allow.set_simulated_window(
            WindowTarget::Title("Calculator".to_string()),
            WindowIdentity {
                hwnd: 0xC2,
                title: "Calculator".into(),
                class_name: "ApplicationFrameWindow".into(),
                process_id: 78,
                process_name: "calc.exe".into(),
            },
        );
        let ok_res = exec_allow
            .invoke_element(
                ElementTarget::AutomationId("btn_equals".into()),
                calc(),
                None,
            )
            .unwrap();
        assert_eq!(ok_res.outcome, ActionOutcome::Executed);
        assert_eq!(mock_allow.invoke_calls.lock().unwrap().len(), 1);
    }

    /// Q3-14: the backend acts on the hwnd that was evaluated, not on a fresh title lookup.
    #[test]
    fn test_backend_receives_the_resolved_hwnd() {
        let (executor, mock) = OsActionExecutor::mock_with_policy(
            live().with_allowed_write_processes(&["ApplicationFrameHost.exe"]),
        );
        let target = WindowTarget::TitleContains("Calc".to_string());
        mock.set_simulated_window(
            target.clone(),
            WindowIdentity {
                hwnd: 0xABC,
                title: "Calculator".into(),
                class_name: "ApplicationFrameWindow".into(),
                process_id: 7,
                process_name: "ApplicationFrameHost.exe".into(),
            },
        );
        let res = executor
            .invoke_element(ElementTarget::Name("Equals".into()), Some(target), None)
            .unwrap();
        assert_eq!(res.outcome, ActionOutcome::Executed);
        assert_eq!(
            mock.invoke_calls.lock().unwrap()[0].1,
            Some(WindowTarget::Hwnd(0xABC))
        );
    }

    #[test]
    fn test_audit_ring_log_bounded_fifo_eviction() {
        let ring = AuditRingLog::new(16);
        for i in 1..=25 {
            ring.record(
                "action",
                format!("target-{}", i),
                AuditOutcome::Executed,
                format!("details-{}", i),
                None,
            );
        }
        assert_eq!(ring.len(), 16);
        let entries = ring.entries();
        assert_eq!(entries[0].target_description, "target-10");
        assert_eq!(entries.last().unwrap().target_description, "target-25");
    }

    #[test]
    fn test_audit_callback_invocations() {
        let (executor, _) = OsActionExecutor::mock();
        let counter = Arc::new(AtomicUsize::new(0));
        let counter_clone = counter.clone();
        executor
            .audit_log()
            .register_callback(Arc::new(move |_rec| {
                counter_clone.fetch_add(1, Ordering::SeqCst);
            }));
        executor
            .focus_window(WindowTarget::Title("Editor".to_string()), None)
            .unwrap();
        assert_eq!(counter.load(Ordering::SeqCst), 2);
    }

    /// Q3-12: tokens are never stored in clear in the audit log.
    #[test]
    fn test_audit_stores_token_fingerprint_only() {
        let (executor, mock) = OsActionExecutor::mock_with_policy(live());
        mock.set_foreground_window(Some(notepad()));
        let token = executor
            .send_hotkey(keys(&["Alt", "F4"]), None)
            .unwrap()
            .confirmation_token
            .unwrap();
        for r in executor.audit_records() {
            if let Some(t) = &r.confirmation_token {
                assert_ne!(t, &token);
                assert!(t.ends_with("..."));
            }
            assert!(!r.details.contains(&token));
        }
    }

    /// Q3-12: persistent JSONL sink.
    #[test]
    fn test_jsonl_sink_appends_records() {
        let dir = std::env::temp_dir().join(format!("orion-audit-test-{}", std::process::id()));
        let path = dir.join("os-actions.jsonl");
        let _ = std::fs::remove_file(&path);
        let ring = AuditRingLog::new(16);
        ring.register_callback(jsonl_file_sink(&path).unwrap());
        ring.record("a", "b", AuditOutcome::Attempted, "one", None);
        ring.record("a", "b", AuditOutcome::Executed, "two", None);
        let content = std::fs::read_to_string(&path).unwrap();
        let lines: Vec<&str> = content.lines().collect();
        assert_eq!(lines.len(), 2);
        let rec: AuditRecord = serde_json::from_str(lines[1]).unwrap();
        assert_eq!(rec.details, "two");
        let _ = std::fs::remove_dir_all(&dir);
    }

    /// Q3-17: plan and evaluate share `assess`.
    #[test]
    fn test_plan_generation_matches_evaluate() {
        let (executor, mock) = OsActionExecutor::mock_with_policy(live());
        mock.set_foreground_window(Some(notepad()));

        let safe_plan = executor.plan(&OsAction::FocusWindow {
            target: WindowTarget::Title("Code".to_string()),
        });
        assert!(!safe_plan.is_dangerous);

        let dangerous_plan = executor.plan(&OsAction::SendHotkey {
            keys: keys(&["Alt", "F4"]),
        });
        assert!(dangerous_plan.is_dangerous && dangerous_plan.requires_confirmation);
        assert!(!dangerous_plan.blocked);

        let blocked_plan = executor.plan(&OsAction::SendHotkey {
            keys: keys(&["Ctrl", "K"]),
        });
        assert!(blocked_plan.blocked && !blocked_plan.requires_confirmation);
        let res = executor.send_hotkey(keys(&["Ctrl", "K"]), None).unwrap();
        assert_eq!(res.outcome, ActionOutcome::Blocked);

        let elevate = OsAction::InvokeElement {
            target: ElementTarget::AutomationId("btn_elevate".into()),
            window: Some(WindowTarget::Title("Setup".into())),
        };
        assert!(executor.plan(&elevate).requires_confirmation);
        let res = executor.execute(elevate, None).unwrap();
        assert_eq!(res.outcome, ActionOutcome::RequiresConfirmation);
    }

    #[test]
    fn test_protocol_request_integration() {
        let (executor, mock) = OsActionExecutor::mock();
        mock.set_foreground_window(Some(notepad()));

        let req = orion_protocol::os::OsActionRequest::FocusWindow {
            hwnd: None,
            title: Some("Terminal".to_string()),
        };
        let proto_res = executor.execute_protocol_request(req, None);
        assert!(proto_res.success);
        assert!(proto_res.message.contains("[DRY RUN]"));

        executor.set_dry_run(false);
        let dangerous_req = orion_protocol::os::OsActionRequest::SendHotkey {
            keys: keys(&["Alt", "F4"]),
        };
        let confirmation_res = executor.execute_protocol_request(dangerous_req.clone(), None);
        assert!(confirmation_res.requires_confirmation);
        let token = confirmation_res.confirmation_token.unwrap();

        // Re-sending without human approval does not execute.
        let res = executor.execute_protocol_request(dangerous_req.clone(), Some(token.clone()));
        assert!(!res.success);
        assert!(mock.send_hotkey_calls.lock().unwrap().is_empty());

        executor.approve_confirmation(&token).unwrap();
        let approved_res = executor.execute_protocol_request(dangerous_req, Some(token));
        assert!(approved_res.success);
        assert_eq!(mock.send_hotkey_calls.lock().unwrap().len(), 1);

        // The protocol SetElementValue has no window: always blocked.
        let set_req = orion_protocol::os::OsActionRequest::SetElementValue {
            automation_id_or_name: "txt".into(),
            value: "v".into(),
        };
        assert!(!executor.execute_protocol_request(set_req, None).success);
    }

    #[test]
    fn test_all_denylisted_chords_comprehensive() {
        let policy = ActionSafetyPolicy::default();
        for chord in [
            &["Alt", "F4"][..],
            &["Win", "R"],
            &["Ctrl", "Alt", "Delete"],
            &["Ctrl", "Alt", "Del"],
            &["Win", "L"],
            &["Ctrl", "Shift", "Escape"],
            &["Ctrl", "Shift", "Esc"],
            &["Win", "D"],
            &["Win", "X"],
            &["Win", "E"],
            &["Win", "I"],
            &["Alt", "Tab"],
            &["Ctrl", "Escape"],
            &["Ctrl", "W"],
            &["Ctrl", "Q"],
            &["Alt", "Space"],
            &["Ctrl", "Alt", "End"],
            &["Win", "Tab"],
            &["Win", "Pause"],
            // Q3-04 additions
            &["Win"],
            &["Win", "V"],
            &["Win", "Shift", "S"],
            &["Win", "PrintScreen"],
            &["Win", "G"],
            &["Win", "Alt", "R"],
            &["Win", "Ctrl", "D"],
            &["Win", "Ctrl", "Left"],
            &["Win", "1"],
            &["Win", "9"],
            &["Win", "Shift", "N"],
            &["Win", "S"],
            &["Win", "Q"],
            &["Win", "P"],
            &["Win", "U"],
            &["Win", "Ctrl", "Enter"],
            &["Win", "M"],
            &["Win", "Home"],
            &["Ctrl", "Shift", "Enter"],
        ] {
            assert!(
                policy.is_dangerous_hotkey(&keys(chord)).is_some(),
                "Chord {chord:?} must be flagged as dangerous"
            );
        }
    }

    /// Q3-03: aliases, repeats and supersets cannot evade the denylist.
    #[test]
    fn test_chord_evasions_require_confirmation() {
        let (executor, mock) = OsActionExecutor::mock_with_policy(live());
        mock.set_foreground_window(Some(notepad()));
        for chord in [
            &["LWin", "R"][..],
            &["RWin", "L"],
            &["Menu", "F4"],
            &["LCtrl", "Shift", "Esc"],
            &["RCtrl", "LShift", "Escape"],
            &["Win", "Win", "R"],
            &["Win", "R", "CapsLock"],
            &["Alt", "F4", "Shift"],
            &["RAlt", "F4"],
            &["Super", "r"],
            &["cmd", "r"],
            &["  lwin ", "R"],
        ] {
            let res = executor.send_hotkey(keys(chord), None).unwrap();
            assert_eq!(
                res.outcome,
                ActionOutcome::RequiresConfirmation,
                "evasion {chord:?}"
            );
        }
        for chord in [
            &["Foo", "R"][..],
            &["Alt", "ñ"],
            &["Ctrl", "🚀"],
            &["0x5B", "R"],
            &["wın", "R"],
        ] {
            let res = executor.send_hotkey(keys(chord), None).unwrap();
            assert_eq!(res.outcome, ActionOutcome::Blocked, "unknown key {chord:?}");
        }
        assert!(mock.send_hotkey_calls.lock().unwrap().is_empty());
    }

    /// Q3-04 + N-1 + R2-2 + E-2: allowlist semantics.
    #[test]
    fn test_default_hotkey_allowlist() {
        let (executor, mock) = OsActionExecutor::mock_with_policy(live());
        // E-2: without a resolved foreground window, every SendHotkey is Blocked.
        for no_fg in [&["Ctrl", "C"][..], &["Shift", "Tab"], &["Esc"]] {
            let res = executor.send_hotkey(keys(no_fg), None).unwrap();
            assert_eq!(res.outcome, ActionOutcome::Blocked, "E-2 {no_fg:?}");
        }
        assert!(mock.send_hotkey_calls.lock().unwrap().is_empty());

        mock.set_foreground_window(Some(notepad()));
        for ok in [&["Ctrl", "C"][..], &["c", "control"], &["Esc"]] {
            let res = executor.send_hotkey(keys(ok), None).unwrap();
            assert_eq!(res.outcome, ActionOutcome::Executed, "{ok:?}");
        }
        // Enter and navigation/state chords (Shift+Tab) require human confirmation
        // unless the foreground destination is explicitly allowlisted (N-1 / R2-2).
        for confirm in [&["Shift", "Tab"][..], &["Enter"]] {
            let res = executor.send_hotkey(keys(confirm), None).unwrap();
            assert_eq!(
                res.outcome,
                ActionOutcome::RequiresConfirmation,
                "{confirm:?}"
            );
        }

        for blocked in [
            &["Ctrl", "K"][..],
            &["Ctrl", "C", "K"],
            &["Ctrl", "Z"],
            &["Ctrl", "Y"],
            &["Ctrl", "S"],
            &["F5"],
            &["Alt", "D"],
        ] {
            let res = executor.send_hotkey(keys(blocked), None).unwrap();
            assert_eq!(res.outcome, ActionOutcome::Blocked, "{blocked:?}");
        }
        assert_eq!(mock.send_hotkey_calls.lock().unwrap().len(), 3);

        let (executor_allow, _mock_allow) = OsActionExecutor::mock_with_policy(
            live().with_allowed_write_processes(&["notepad.exe"]),
        );
        _mock_allow.set_foreground_window(Some(notepad()));
        let ok_enter = executor_allow.send_hotkey(keys(&["Enter"]), None).unwrap();
        assert_eq!(ok_enter.outcome, ActionOutcome::Executed);
        let ok_tab = executor_allow
            .send_hotkey(keys(&["Shift", "Tab"]), None)
            .unwrap();
        assert_eq!(ok_tab.outcome, ActionOutcome::Executed);

        // Strict allowlist with an empty hotkey list blocks everything non-dangerous.
        let empty = live().with_allowed_hotkeys(&[]);
        let (executor, mock_empty) = OsActionExecutor::mock_with_policy(empty);
        mock_empty.set_foreground_window(Some(notepad()));
        let res = executor.send_hotkey(keys(&["Ctrl", "C"]), None).unwrap();
        assert_eq!(res.outcome, ActionOutcome::Blocked);
    }

    /// Q3-06: keyboard input into a privileged foreground window needs confirmation.
    #[test]
    fn test_hotkey_into_privileged_foreground_window() {
        let (executor, mock) = OsActionExecutor::mock_with_policy(live());
        mock.set_foreground_window(Some(WindowIdentity {
            hwnd: 0x99,
            title: "C:\\Windows\\system32\\cmd.exe".into(),
            class_name: "ConsoleWindowClass".into(),
            process_id: 5,
            process_name: "cmd.exe".into(),
        }));
        let res = executor.send_hotkey(keys(&["Enter"]), None).unwrap();
        assert_eq!(res.outcome, ActionOutcome::RequiresConfirmation);
        assert!(mock.send_hotkey_calls.lock().unwrap().is_empty());
    }

    #[test]
    fn test_fail_closed_empty_and_whitespace_inputs() {
        let all = &[
            "focus_window",
            "invoke_element",
            "toggle_element",
            "set_element_value",
            "send_hotkey",
            "type_text",
        ];
        let (executor, _) = OsActionExecutor::mock_with_policy(
            ActionSafetyPolicy::default()
                .without_rate_limit()
                .with_strict_allowlist(all),
        );

        let res = executor
            .execute(OsAction::SendHotkey { keys: vec![] }, None)
            .unwrap();
        assert_eq!(res.outcome, ActionOutcome::Blocked);
        assert!(res.details.contains("Empty or whitespace-only hotkey"));

        let res = executor
            .execute(
                OsAction::SendHotkey {
                    keys: keys(&["   ", ""]),
                },
                None,
            )
            .unwrap();
        assert_eq!(res.outcome, ActionOutcome::Blocked);

        let res = executor
            .focus_window(WindowTarget::Title("   ".into()), None)
            .unwrap();
        assert_eq!(res.outcome, ActionOutcome::Blocked);

        let res = executor
            .invoke_element(ElementTarget::AutomationId("   ".into()), calc(), None)
            .unwrap();
        assert_eq!(res.outcome, ActionOutcome::Blocked);

        let res = executor.type_text(String::new(), None, None).unwrap();
        assert_eq!(res.outcome, ActionOutcome::Blocked);
        assert!(res.details.contains("Typing empty text is not permitted"));
    }

    /// Q3-06: element actions require an explicit window; type_text/click are not allowed
    /// by default; control characters and focused password fields are refused.
    #[test]
    fn test_window_required_and_text_input_guards() {
        let (executor, mock) = OsActionExecutor::mock_with_policy(live());
        for res in [
            executor.invoke_element(ElementTarget::Name("End task".into()), None, None),
            executor.toggle_element(ElementTarget::Name("Enable".into()), None, None),
            executor.set_element_value(
                ElementTarget::Name("Box".into()),
                "v".into(),
                false,
                None,
                None,
            ),
        ] {
            let res = res.unwrap();
            assert_eq!(res.outcome, ActionOutcome::Blocked);
            assert!(res.details.contains("explicit window is required"));
        }
        let res = executor.type_text("hello".into(), None, None).unwrap();
        assert_eq!(
            res.outcome,
            ActionOutcome::Blocked,
            "type_text not allowlisted"
        );
        let res = executor
            .click_coordinates(10.0, 10.0, MouseButton::Left, None, None)
            .unwrap();
        assert_eq!(res.outcome, ActionOutcome::Blocked, "click not allowlisted");

        let permissive = live().with_strict_allowlist(&["type_text", "click_coordinates"]);
        let (executor, mock2) = OsActionExecutor::mock_with_policy(permissive);
        for bad in ["calc\r", "a\nb", "\u{1b}[2J", "x\u{7f}"] {
            let res = executor.type_text(bad.into(), None, None).unwrap();
            assert_eq!(res.outcome, ActionOutcome::Blocked, "{bad:?}");
        }
        let res = executor.type_text("x".repeat(5000), None, None).unwrap();
        assert_eq!(res.outcome, ActionOutcome::Blocked);

        mock2.set_focused_is_password(true);
        let res = executor.type_text("fake-pwd".into(), None, None).unwrap();
        assert_eq!(res.outcome, ActionOutcome::Blocked);
        mock2.set_focused_is_password(false);
        // Without an allowlisted write destination, TypeText requires confirmation (N-1).
        let res = executor
            .type_text("hola\tmundo".into(), None, None)
            .unwrap();
        assert_eq!(res.outcome, ActionOutcome::RequiresConfirmation);

        // With notepad.exe explicitly allowlisted as a safe destination, TypeText executes.
        let allow_notepad = live()
            .with_strict_allowlist(&["type_text", "click_coordinates"])
            .with_allowed_write_processes(&["notepad.exe"]);
        let (executor_allow, mock_allow) = OsActionExecutor::mock_with_policy(allow_notepad);
        mock_allow.set_foreground_window(Some(WindowIdentity {
            hwnd: 0x4,
            title: "notes.txt - Notepad".into(),
            class_name: "Notepad".into(),
            process_id: 8,
            process_name: "notepad.exe".into(),
        }));
        let res = executor_allow
            .type_text("hola\tmundo".into(), None, None)
            .unwrap();
        assert_eq!(res.outcome, ActionOutcome::Executed);
        assert_eq!(mock_allow.type_text_calls.lock().unwrap().len(), 1);

        mock2.set_point_target(None, true);
        let res = executor
            .click_coordinates(10.0, 10.0, MouseButton::Left, None, None)
            .unwrap();
        assert_eq!(
            res.outcome,
            ActionOutcome::Blocked,
            "click on a password field"
        );
        mock2.set_point_target(
            Some(WindowIdentity {
                hwnd: 0x5,
                title: "Administrador de tareas".into(),
                class_name: "TaskManagerWindow".into(),
                process_id: 9,
                process_name: "Taskmgr.exe".into(),
            }),
            false,
        );
        let res = executor
            .click_coordinates(10.0, 10.0, MouseButton::Left, None, None)
            .unwrap();
        assert_eq!(
            res.outcome,
            ActionOutcome::RequiresConfirmation,
            "click on Task Manager"
        );

        assert!(mock.invoke_calls.lock().unwrap().is_empty());
        assert!(mock2.type_text_calls.lock().unwrap().is_empty());
        assert!(mock2.click_calls.lock().unwrap().is_empty());
    }

    #[test]
    fn test_unicode_text_is_typed_unchanged() {
        let permissive = live()
            .with_strict_allowlist(&["type_text"])
            .with_allowed_write_processes(&["notepad.exe"]);
        let (executor, mock) = OsActionExecutor::mock_with_policy(permissive);
        mock.set_foreground_window(Some(WindowIdentity {
            hwnd: 0x100,
            title: "notes.txt - Notepad".into(),
            class_name: "Notepad".into(),
            process_id: 100,
            process_name: "notepad.exe".into(),
        }));
        let sample_text = "Orion HUD: ¡Acción ejecutada con éxito! 🚀 🦀 (á, é, í, ó, ú, ñ) 日本語";
        let res = executor
            .type_text(sample_text.to_string(), None, None)
            .unwrap();
        assert_eq!(res.outcome, ActionOutcome::Executed);
        assert_eq!(mock.type_text_calls.lock().unwrap()[0].0, sample_text);
        // The audit never stores the typed text.
        assert!(
            executor
                .audit_records()
                .iter()
                .all(|r| !r.target_description.contains("Acción") && !r.details.contains("Acción"))
        );
    }

    #[test]
    fn test_rate_limiter_sliding_window() {
        let policy = ActionSafetyPolicy::with_dry_run(false).with_rate_limit(3);
        let (executor, mock) = OsActionExecutor::mock_with_policy(policy);
        let action = OsAction::FocusWindow {
            target: WindowTarget::Title("Window 1".to_string()),
        };
        for _ in 0..3 {
            let res = executor.execute(action.clone(), None).unwrap();
            assert_eq!(res.outcome, ActionOutcome::Executed);
        }
        let err = executor.execute(action.clone(), None).unwrap_err();
        assert!(matches!(
            err,
            ActionError::RateLimitExceeded {
                limit: 3,
                window_seconds: 1
            }
        ));
        executor.policy().rate_limiter.reset();
        let ok_res = executor.execute(action, None).unwrap();
        assert_eq!(ok_res.outcome, ActionOutcome::Executed);
        assert_eq!(mock.focus_calls.lock().unwrap().len(), 4);
        assert_eq!(ActionSafetyPolicy::default().rate_limit_per_second, Some(5));
    }

    #[test]
    fn test_fail_closed_strict_allowlist() {
        let policy = live().with_strict_allowlist(&["focus_window"]);
        let (executor, mock) = OsActionExecutor::mock_with_policy(policy);
        let focus_res = executor
            .focus_window(WindowTarget::Title("Allowed Window".to_string()), None)
            .unwrap();
        assert_eq!(focus_res.outcome, ActionOutcome::Executed);
        assert_eq!(mock.focus_calls.lock().unwrap().len(), 1);

        let hotkey_res = executor.send_hotkey(keys(&["Ctrl", "C"]), None).unwrap();
        assert_eq!(hotkey_res.outcome, ActionOutcome::Blocked);
        assert!(
            hotkey_res
                .details
                .contains("not explicitly permitted under fail-closed allowlist policy")
        );
        assert!(mock.send_hotkey_calls.lock().unwrap().is_empty());
    }

    #[test]
    fn test_coordinate_clicking_fallback_and_validation() {
        let policy = ActionSafetyPolicy::default()
            .without_rate_limit()
            .with_strict_allowlist(&["click_coordinates"]);
        let (dry_executor, mock_dry) = OsActionExecutor::mock_with_policy(policy.clone());

        for (x, y) in [
            (f64::NAN, 50.0),
            (100.0, f64::INFINITY),
            (-40000.0, 1.0),
            (1.0, 70000.0),
        ] {
            let res = dry_executor
                .click_coordinates(x, y, MouseButton::Left, None, None)
                .unwrap();
            assert_eq!(res.outcome, ActionOutcome::Blocked);
            assert!(res.details.contains("Invalid or out-of-bounds"));
        }

        // Under R2-1, clicking without an allowlisted destination requires confirmation.
        let confirm_res = dry_executor
            .click_coordinates(-640.0, 480.0, MouseButton::Right, None, None)
            .unwrap();
        assert_eq!(confirm_res.outcome, ActionOutcome::RequiresConfirmation);
        assert!(mock_dry.click_calls.lock().unwrap().is_empty());

        // Negative coordinates are valid on a multi-monitor virtual desktop (allowlisted dest).
        let allow_policy = policy
            .clone()
            .with_allowed_write_processes(&["notepad.exe"]);
        let (dry_allow, mock_dry_allow) = OsActionExecutor::mock_with_policy(allow_policy.clone());
        mock_dry_allow.set_point_target(Some(notepad()), false);
        let dry_res = dry_allow
            .click_coordinates(-640.0, 480.0, MouseButton::Right, None, None)
            .unwrap();
        assert_eq!(dry_res.outcome, ActionOutcome::SimulatedDryRun);
        assert!(mock_dry_allow.click_calls.lock().unwrap().is_empty());

        let mut live_policy = allow_policy;
        live_policy.dry_run = false;
        let (live_executor, mock_live) = OsActionExecutor::mock_with_policy(live_policy);
        mock_live.set_point_target(Some(notepad()), false);
        let live_res = live_executor
            .click_coordinates(1920.0, 1080.0, MouseButton::DoubleLeft, None, None)
            .unwrap();
        assert_eq!(live_res.outcome, ActionOutcome::Executed);
        let click_calls = mock_live.click_calls.lock().unwrap();
        assert_eq!(click_calls.len(), 1);
        assert_eq!(click_calls[0].2, MouseButton::DoubleLeft);
    }

    #[test]
    fn test_toggle_element_execution_and_dry_run() {
        let toggle_act = OsAction::ToggleElement {
            target: ElementTarget::AutomationId("chk_auto_update".to_string()),
            window: calc(),
        };
        let (default_dry, _) = OsActionExecutor::mock();
        assert_eq!(
            default_dry
                .execute(toggle_act.clone(), None)
                .unwrap()
                .outcome,
            ActionOutcome::RequiresConfirmation
        );

        let calc_ident = WindowIdentity {
            hwnd: 0xC3,
            title: "Calculator".into(),
            class_name: "ApplicationFrameWindow".into(),
            process_id: 79,
            process_name: "calc.exe".into(),
        };
        let dry_policy = ActionSafetyPolicy::default().with_allowed_write_processes(&["calc.exe"]);
        let (dry_executor, mock_dry) = OsActionExecutor::mock_with_policy(dry_policy);
        mock_dry.set_simulated_window(calc().unwrap(), calc_ident.clone());
        let dry_res = dry_executor.execute(toggle_act, None).unwrap();
        assert_eq!(dry_res.outcome, ActionOutcome::SimulatedDryRun);
        assert!(mock_dry.toggle_calls.lock().unwrap().is_empty());

        let (live_executor, mock_live) =
            OsActionExecutor::mock_with_policy(live().with_allowed_write_processes(&["calc.exe"]));
        mock_live.set_simulated_window(calc().unwrap(), calc_ident);
        let live_res = live_executor
            .toggle_element(
                ElementTarget::Name("Enable Dark Mode".to_string()),
                calc(),
                None,
            )
            .unwrap();
        assert_eq!(live_res.outcome, ActionOutcome::Executed);
        assert_eq!(
            mock_live.toggle_calls.lock().unwrap()[0].0,
            ElementTarget::Name("Enable Dark Mode".to_string())
        );
    }

    #[test]
    fn test_audit_records_have_timestamps_and_outcomes() {
        let (executor, _) = OsActionExecutor::mock();
        let _ = executor.focus_window(WindowTarget::Title("Terminal".to_string()), None);
        let _ = executor.type_text("hello".to_string(), None, None);

        let records = executor.audit_records();
        assert!(!records.is_empty());
        let now = Utc::now();
        for r in &records {
            assert!(r.id > 0);
            assert!(!r.action_type.is_empty());
            assert!(!r.target_description.is_empty());
            assert!(now.signed_duration_since(r.timestamp).num_seconds().abs() < 10);
        }
    }

    /// Q3-08: read authorization blocks privileged and clipboard-history windows.
    #[test]
    fn test_authorize_read_policy() {
        let (executor, mock) = OsActionExecutor::mock_with_policy(live());
        assert_eq!(
            executor
                .authorize_read("os_list_windows", None, false)
                .unwrap(),
            0
        );

        mock.set_foreground_window(Some(WindowIdentity {
            hwnd: 0x77,
            title: "Administrador de credenciales".into(),
            class_name: "CabinetWClass".into(),
            process_id: 3,
            process_name: "explorer.exe".into(),
        }));
        assert!(matches!(
            executor.authorize_read("os_inspect_ui_tree", None, true),
            Err(ActionError::PolicyBlocked { .. })
        ));

        mock.set_foreground_window(Some(WindowIdentity {
            hwnd: 0x78,
            title: "".into(),
            class_name: "Windows.UI.Core.CoreWindow".into(),
            process_id: 4,
            process_name: "TextInputHost.exe".into(),
        }));
        assert!(
            executor
                .authorize_read("os_inspect_ui_tree", None, true)
                .is_err()
        );

        mock.set_foreground_window(Some(WindowIdentity {
            hwnd: 0x79,
            title: "Notepad".into(),
            class_name: "Notepad".into(),
            process_id: 5,
            process_name: "notepad.exe".into(),
        }));
        assert_eq!(
            executor
                .authorize_read("os_inspect_ui_tree", None, true)
                .unwrap(),
            0x79
        );
        let outcomes: Vec<AuditOutcome> =
            executor.audit_records().iter().map(|r| r.outcome).collect();
        assert_eq!(
            outcomes
                .iter()
                .filter(|o| **o == AuditOutcome::Blocked)
                .count(),
            2
        );
        assert_eq!(
            outcomes
                .iter()
                .filter(|o| **o == AuditOutcome::ReadAuthorized)
                .count(),
            2
        );
    }

    #[test]
    fn policy_lists_are_lowercase() {
        for list in [
            policy::DEFAULT_HARD_BLOCKED_PROCESSES,
            policy::DENYLISTED_TERMINAL_PROCESSES,
            policy::INTERACTIVE_TERMINAL_PROCESSES,
            policy::TERMINAL_WINDOW_CLASSES,
            policy::PASSWORD_MANAGER_PROCESSES,
        ] {
            for &entry in list {
                assert_eq!(
                    entry,
                    entry.to_lowercase(),
                    "policy list entry '{entry}' must be lowercase"
                );
            }
        }
    }
}
