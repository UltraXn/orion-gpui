//! Q3-06 regression: foreground window drift during human approval.
//!
//! Simulates the scenario where the foreground changes from window A to window B
//! between the moment the approval request is created and when it is consumed.
//! The approved action (e.g. Alt+F4 targeting A) must NOT execute against B.

use orion_os_actions::*;

fn keys(v: &[&str]) -> Vec<String> {
    v.iter().map(|s| s.to_string()).collect()
}

fn live() -> ActionSafetyPolicy {
    ActionSafetyPolicy::with_dry_run(false).without_rate_limit()
}

fn window_a() -> WindowIdentity {
    WindowIdentity {
        hwnd: 0xAAAA,
        title: "Notepad - draft.txt".into(),
        class_name: "Notepad".into(),
        process_id: 100,
        process_name: "notepad.exe".into(),
    }
}

fn window_b() -> WindowIdentity {
    WindowIdentity {
        hwnd: 0xBBBB,
        title: "Visual Studio Code".into(),
        class_name: "Chrome_WidgetWin_1".into(),
        process_id: 200,
        process_name: "Code.exe".into(),
    }
}

/// Core regression: SendHotkey approved for window A must not fire against window B.
#[test]
fn red_q3_06_send_hotkey_foreground_drift_blocks() {
    let (executor, mock) = OsActionExecutor::mock_with_policy(live());

    // Phase 1: foreground is window A when the confirmation is requested.
    mock.set_foreground_window(Some(window_a()));

    let action = OsAction::SendHotkey {
        keys: keys(&["Alt", "F4"]),
    };
    let result = executor.execute(action.clone(), None).unwrap();
    assert_eq!(result.outcome, ActionOutcome::RequiresConfirmation);
    let token = result.confirmation_token.clone().unwrap();

    // Human approves (they saw "Notepad - draft.txt" in the summary).
    executor.approve_confirmation(&token).unwrap();

    // Phase 2: foreground drifts to window B before the token is consumed.
    mock.set_foreground_window(Some(window_b()));

    // Execute with the approved token: must NOT call send_hotkey because
    // the foreground is no longer the window that was approved.
    let result = executor.execute(action, Some(token));

    // The execution must be blocked or error — never ActionOutcome::Executed.
    match &result {
        Ok(r) => {
            assert_ne!(
                r.outcome,
                ActionOutcome::Executed,
                "send_hotkey fired against a different window than the one approved"
            );
        }
        Err(_) => { /* error is also acceptable (token invalidation, etc.) */ }
    }

    // The critical invariant: send_hotkey was never called on the backend.
    assert!(
        mock.send_hotkey_calls.lock().unwrap().is_empty(),
        "send_hotkey must NOT have been called when foreground drifted"
    );
}

/// execute_with_approval must also block when foreground drifts.
#[test]
fn red_q3_06_execute_with_approval_foreground_drift() {
    struct DriftApprover {
        mock: std::sync::Arc<MockOsActionBackend>,
    }
    impl ApprovalProvider for DriftApprover {
        fn request_approval(&self, request: &ApprovalRequest) -> ApprovalDecision {
            // The summary must mention the window that the hotkey targets.
            assert!(
                request.summary.contains("Notepad") || request.reason.contains("Notepad"),
                "approval summary must include the target window; got: {} / {}",
                request.summary,
                request.reason
            );
            // Simulate the foreground changing DURING the human's decision time.
            self.mock.set_foreground_window(Some(WindowIdentity {
                hwnd: 0xBBBB,
                title: "Visual Studio Code".into(),
                class_name: "Chrome_WidgetWin_1".into(),
                process_id: 200,
                process_name: "Code.exe".into(),
            }));
            ApprovalDecision::Approved
        }
    }

    let (executor, mock) = OsActionExecutor::mock_with_policy(live());
    mock.set_foreground_window(Some(window_a()));

    let action = OsAction::SendHotkey {
        keys: keys(&["Alt", "F4"]),
    };
    let approver = DriftApprover { mock: mock.clone() };
    let result = executor.execute_with_approval(action, &approver).unwrap();

    // Must be blocked, not executed.
    assert_ne!(
        result.outcome,
        ActionOutcome::Executed,
        "execute_with_approval must block when foreground drifted"
    );
    assert!(
        mock.send_hotkey_calls.lock().unwrap().is_empty(),
        "send_hotkey must not fire against a different window"
    );
}

/// The approval summary for SendHotkey must include the foreground window identity.
#[test]
fn red_q3_06_approval_summary_includes_window() {
    let (executor, mock) = OsActionExecutor::mock_with_policy(live());
    mock.set_foreground_window(Some(window_a()));

    let action = OsAction::SendHotkey {
        keys: keys(&["Alt", "F4"]),
    };
    let result = executor.execute(action, None).unwrap();
    assert_eq!(result.outcome, ActionOutcome::RequiresConfirmation);

    // The summary shown to the human must mention the target window.
    let has_window_info = result.summary.contains("notepad.exe")
        || result.summary.contains("Notepad")
        || result.summary.contains("0xAAAA")
        || result.details.contains("notepad.exe")
        || result.details.contains("Notepad")
        || result.details.contains("0xAAAA");
    assert!(
        has_window_info,
        "confirmation summary/details must include window identity; got summary='{}' details='{}'",
        result.summary, result.details
    );
}

/// PendingConfirmation must store the resolved window identity.
#[test]
fn red_q3_06_pending_confirmation_stores_window() {
    let (executor, mock) = OsActionExecutor::mock_with_policy(live());
    mock.set_foreground_window(Some(window_a()));

    let action = OsAction::SendHotkey {
        keys: keys(&["Alt", "F4"]),
    };
    let _ = executor.execute(action, None).unwrap();

    let pending = executor.pending_confirmations();
    assert_eq!(pending.len(), 1);

    // The pending confirmation must record the window it was evaluated against.
    let p = &pending[0];
    assert!(
        p.target_summary.contains("notepad.exe")
            || p.target_summary.contains("Notepad")
            || p.target_summary.contains("0xAAAA"),
        "PendingConfirmation.target_summary must include window identity; got: '{}'",
        p.target_summary
    );
}

/// Review (Opus): a token approved while there was NO foreground window must not fire
/// once some window (ordinary or privileged) comes to the foreground.
#[test]
fn review_q3_06_token_approved_without_foreground_does_not_fire_on_new_window() {
    let cmd = WindowIdentity {
        hwnd: 0xCCCC,
        title: r"C:\Windows\system32\cmd.exe".into(),
        class_name: "ConsoleWindowClass".into(),
        process_id: 300,
        process_name: "cmd.exe".into(),
    };
    for later in [window_b(), cmd] {
        let (executor, mock) = OsActionExecutor::mock_with_policy(live());
        mock.set_foreground_window(None);

        let action = OsAction::SendHotkey {
            keys: keys(&["Alt", "F4"]),
        };
        let result = executor.execute(action.clone(), None).unwrap();
        assert_eq!(result.outcome, ActionOutcome::Blocked);
        let token = executor.request_confirmation(&action).unwrap();
        executor.approve_confirmation(&token).unwrap();

        mock.set_foreground_window(Some(later.clone()));
        let result = executor.execute(action, Some(token));
        if let Ok(r) = &result {
            assert_ne!(
                r.outcome,
                ActionOutcome::Executed,
                "approved with no foreground, fired on {}",
                later.process_name
            );
        }
        assert!(
            mock.send_hotkey_calls.lock().unwrap().is_empty(),
            "send_hotkey reached {} although the human approved it with no foreground window",
            later.process_name
        );
    }
}
