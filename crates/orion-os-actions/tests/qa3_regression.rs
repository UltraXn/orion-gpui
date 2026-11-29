//! Regresión QA-3: estos tests fallaban (RED) con el código previo al arreglo.
//! Se adaptaron solo las llamadas cuya firma cambió (`request_confirmation`, `plan`).
use orion_os_actions::*;

fn keys(v: &[&str]) -> Vec<String> {
    v.iter().map(|s| s.to_string()).collect()
}

#[test]
fn red_q3_03_alias_repeat_superset_evasions() {
    let policy = ActionSafetyPolicy::default();
    for chord in [
        &["LWin", "R"][..],
        &["RWin", "L"],
        &["Menu", "F4"],
        &["LCtrl", "Shift", "Esc"],
        &["Win", "Win", "R"],
        &["Win", "R", "CapsLock"],
        &["Alt", "F4", "Shift"],
    ] {
        assert!(
            policy.is_dangerous_hotkey(&keys(chord)).is_some(),
            "evasion {:?} not flagged",
            chord
        );
    }
}

#[test]
fn red_q3_04_default_is_not_allowlist() {
    let (ex, mock) = OsActionExecutor::mock_with_policy(ActionSafetyPolicy::with_dry_run(false));
    let fg = WindowIdentity {
        hwnd: 0x1,
        title: "Untitled - Notepad".into(),
        class_name: "Notepad".into(),
        process_id: 1,
        process_name: "notepad.exe".into(),
    };
    mock.set_foreground_window(Some(fg));
    let r = ex.send_hotkey(keys(&["Ctrl", "K"]), None).unwrap();
    assert_eq!(r.outcome, ActionOutcome::Blocked, "Ctrl+K must be blocked");
    let r = ex.send_hotkey(keys(&["Win", "V"]), None).unwrap();
    assert_eq!(r.outcome, ActionOutcome::RequiresConfirmation);
}

#[test]
fn red_q3_01_token_self_approval() {
    let (ex, mock) = OsActionExecutor::mock_with_policy(ActionSafetyPolicy::with_dry_run(false));
    mock.set_foreground_window(Some(WindowIdentity {
        hwnd: 0x1,
        title: "Untitled - Notepad".into(),
        class_name: "Notepad".into(),
        process_id: 1,
        process_name: "notepad.exe".into(),
    }));
    let a = OsAction::SendHotkey {
        keys: keys(&["Alt", "F4"]),
    };
    let r = ex.execute(a.clone(), None).unwrap();
    let tok = r.confirmation_token.unwrap();
    let res = ex.execute(a, Some(tok));
    assert!(
        res.is_err(),
        "token re-sent by the same caller must not execute: {res:?}"
    );
    assert!(mock.send_hotkey_calls.lock().unwrap().is_empty());
}

#[test]
fn red_q3_02_token_not_bound_and_predictable() {
    let (ex, mock) = OsActionExecutor::mock_with_policy(ActionSafetyPolicy::with_dry_run(false));
    let approved = OsAction::FocusWindow {
        target: WindowTarget::Title("User Account Control".into()),
    };
    let other = OsAction::FocusWindow {
        target: WindowTarget::Title("Windows Security".into()),
    };
    let t1 = ex.request_confirmation(&approved).unwrap();
    let t2 = ex.request_confirmation(&approved).unwrap();
    ex.approve_confirmation(&t1).unwrap();
    let common = t1
        .chars()
        .zip(t2.chars())
        .take_while(|(a, b)| a == b)
        .count();
    assert!(
        common < 16,
        "tokens share a predictable prefix: {t1} / {t2}"
    );
    let res = ex.execute(other, Some(t1));
    assert!(
        matches!(res, Err(ActionError::InvalidConfirmationToken { .. })),
        "{res:?}"
    );
    assert!(mock.focus_calls.lock().unwrap().is_empty());
}

#[test]
fn red_q3_05_hard_block_passwords_default() {
    assert!(ActionSafetyPolicy::default().hard_block_passwords);
}

#[test]
fn red_q3_06_invoke_without_window_and_control_chars() {
    let (ex, mock) = OsActionExecutor::mock_with_policy(ActionSafetyPolicy::with_dry_run(false));
    let r = ex
        .invoke_element(ElementTarget::Name("End task".into()), None, None)
        .unwrap();
    assert_eq!(
        r.outcome,
        ActionOutcome::Blocked,
        "invoke without window must be blocked"
    );
    let r = ex.type_text("calc\r".into(), None, None).unwrap();
    assert_eq!(r.outcome, ActionOutcome::Blocked);
    assert!(mock.invoke_calls.lock().unwrap().is_empty());
}

#[test]
fn red_q3_12_type_text_summary_leaks_text() {
    let a = OsAction::TypeText {
        text: "hunter2-secret".into(),
        window: None,
    };
    assert!(
        !a.target_summary().contains("hunter2"),
        "{}",
        a.target_summary()
    );
}

#[test]
fn red_q3_12_callback_reentrancy_deadlock() {
    use std::sync::{Arc, mpsc};
    let (tx, rx) = mpsc::channel();
    std::thread::spawn(move || {
        let log = Arc::new(AuditRingLog::new(16));
        let inner = log.clone();
        let once = std::sync::atomic::AtomicBool::new(false);
        log.register_callback(Arc::new(move |_r| {
            if !once.swap(true, std::sync::atomic::Ordering::SeqCst) {
                inner.record("x", "y", AuditOutcome::Attempted, "nested", None);
            }
        }));
        log.record("a", "b", AuditOutcome::Attempted, "outer", None);
        let _ = tx.send(log.len());
    });
    let n = rx
        .recv_timeout(std::time::Duration::from_secs(3))
        .expect("deadlock in record()");
    assert_eq!(n, 2);
}

#[test]
fn red_q3_17_plan_matches_evaluate() {
    let policy = ActionSafetyPolicy::with_dry_run(false);
    let a = OsAction::InvokeElement {
        target: ElementTarget::AutomationId("btn_elevate".into()),
        window: Some(WindowTarget::Title("Setup".into())),
    };
    assert!(
        policy.plan(&a, &ResolvedTarget::default()).is_dangerous,
        "plan diverges from evaluate"
    );
}
