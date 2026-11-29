//! Strict TDD (RED -> GREEN) tests for N-1, N-2, N-3, N-4 and R-02.
use orion_os_actions::*;
use std::sync::atomic::{AtomicUsize, Ordering};
use std::sync::{Arc, Mutex};

fn keys(v: &[&str]) -> Vec<String> {
    v.iter().map(|s| s.to_string()).collect()
}

fn live() -> ActionSafetyPolicy {
    ActionSafetyPolicy::with_dry_run(false).without_rate_limit()
}

fn win(
    hwnd: u64,
    title: &str,
    class_name: &str,
    process_id: u32,
    process_name: &str,
) -> WindowIdentity {
    WindowIdentity {
        hwnd,
        title: title.into(),
        class_name: class_name.into(),
        process_id,
        process_name: process_name.into(),
    }
}

fn notepad_win() -> WindowIdentity {
    win(0x1100, "notes.txt - Notepad", "Notepad", 101, "notepad.exe")
}

struct ApproveAll;
impl ApprovalProvider for ApproveAll {
    fn request_approval(&self, _r: &ApprovalRequest) -> ApprovalDecision {
        ApprovalDecision::Approved
    }
}

#[test]
fn n1_write_and_submit_require_approval_unless_destination_allowlisted() {
    let destinations = [
        (
            "Explorer address bar",
            win(0x2001, "C:\\Users", "CabinetWClass", 201, "explorer.exe"),
        ),
        (
            "VS Code integrated terminal",
            win(
                0x2002,
                "Visual Studio Code",
                "Chrome_WidgetWin_1",
                202,
                "Code.exe",
            ),
        ),
        (
            "mintty",
            win(0x2003, "MINGW64:/", "mintty", 203, "mintty.exe"),
        ),
        (
            "alacritty",
            win(0x2004, "Alacritty", "Window Class", 204, "alacritty.exe"),
        ),
    ];

    for (label, ident) in destinations {
        let (executor, mock) = OsActionExecutor::mock_with_policy(live());
        let w = WindowTarget::Title(ident.title.clone());
        mock.set_simulated_window(w.clone(), ident.clone());
        mock.set_foreground_window(Some(ident.clone()));

        let res = executor
            .set_element_value(
                ElementTarget::AutomationId("AddressBar".into()),
                "cmd /c calc".into(),
                false,
                Some(w),
                None,
            )
            .unwrap();
        assert_eq!(
            res.outcome,
            ActionOutcome::RequiresConfirmation,
            "N-1 SetElementValue on {label} must require confirmation"
        );

        for chord in [&["Enter"][..], &["Ctrl", "V"][..]] {
            let res = executor.send_hotkey(keys(chord), None).unwrap();
            assert_eq!(
                res.outcome,
                ActionOutcome::RequiresConfirmation,
                "N-1 hotkey {chord:?} on {label} must require confirmation"
            );
        }

        // Non-mutating Ctrl+C still executes on non-terminal windows, while in terminals
        // Ctrl+C sends SIGINT and requires human confirmation like any write.
        let is_terminal = matches!(
            ident.process_name.as_str(),
            "Code.exe" | "mintty.exe" | "alacritty.exe"
        );
        let copy = executor.send_hotkey(keys(&["Ctrl", "C"]), None).unwrap();
        if is_terminal {
            assert_eq!(
                copy.outcome,
                ActionOutcome::RequiresConfirmation,
                "{label} Ctrl+C (SIGINT)"
            );
            assert!(mock.send_hotkey_calls.lock().unwrap().is_empty());
        } else {
            assert_eq!(copy.outcome, ActionOutcome::Executed, "{label} Ctrl+C");
            assert_eq!(mock.send_hotkey_calls.lock().unwrap().len(), 1);
        }
        assert!(mock.set_value_calls.lock().unwrap().is_empty());
    }

    // Shift+Insert if explicitly added to allowed_hotkeys must also require destination allowlist.
    let mut policy = live().with_allowed_hotkeys(&["Shift+Insert", "Ctrl+V", "Enter"]);
    policy.allowed_action_types.insert("type_text".into());
    let (executor, mock) = OsActionExecutor::mock_with_policy(policy);
    mock.set_foreground_window(Some(win(0x2005, "bash", "mintty", 205, "mintty.exe")));
    let res = executor
        .send_hotkey(keys(&["Shift", "Insert"]), None)
        .unwrap();
    assert_eq!(res.outcome, ActionOutcome::RequiresConfirmation);
    let res = executor.type_text("echo pwned".into(), None, None).unwrap();
    assert_eq!(res.outcome, ActionOutcome::RequiresConfirmation);
    assert!(mock.send_hotkey_calls.lock().unwrap().is_empty());
    assert!(mock.type_text_calls.lock().unwrap().is_empty());

    // With human approval, mintty executes.
    let approved = executor
        .execute_with_approval(
            OsAction::SendHotkey {
                keys: keys(&["Enter"]),
            },
            &ApproveAll,
        )
        .unwrap();
    assert_eq!(approved.outcome, ActionOutcome::Executed);

    // Explicit safe destination allowlist allows writes/paste/Enter on notepad.exe without
    // confirmation, while non-allowlisted mintty.exe still requires confirmation.
    let mut allow_policy = live()
        .with_allowed_hotkeys(&["Shift+Insert", "Ctrl+V", "Enter", "Ctrl+C"])
        .with_allowed_write_processes(&["notepad.exe"]);
    allow_policy.allowed_action_types.insert("type_text".into());
    let (exec_allow, mock_allow) = OsActionExecutor::mock_with_policy(allow_policy);
    let np = notepad_win();
    let np_target = WindowTarget::Title(np.title.clone());
    mock_allow.set_simulated_window(np_target.clone(), np.clone());
    mock_allow.set_foreground_window(Some(np));

    assert_eq!(
        exec_allow
            .set_element_value(
                ElementTarget::Name("Editor".into()),
                "hola".into(),
                false,
                Some(np_target),
                None,
            )
            .unwrap()
            .outcome,
        ActionOutcome::Executed
    );
    assert_eq!(
        exec_allow
            .type_text("texto".into(), None, None)
            .unwrap()
            .outcome,
        ActionOutcome::Executed
    );
    for chord in [&["Enter"][..], &["Ctrl", "V"][..], &["Shift", "Insert"][..]] {
        assert_eq!(
            exec_allow.send_hotkey(keys(chord), None).unwrap().outcome,
            ActionOutcome::Executed,
            "allowlisted notepad {chord:?}"
        );
    }

    mock_allow.set_foreground_window(Some(win(0x2006, "mintty", "mintty", 206, "mintty.exe")));
    assert_eq!(
        exec_allow
            .send_hotkey(keys(&["Enter"]), None)
            .unwrap()
            .outcome,
        ActionOutcome::RequiresConfirmation
    );
}

#[test]
fn n1_empty_and_whitespace_window_selectors_are_blocked() {
    let policy = live().with_strict_allowlist(&[
        "focus_window",
        "invoke_element",
        "toggle_element",
        "set_element_value",
        "type_text",
        "click_coordinates",
    ]);
    let (executor, mock) = OsActionExecutor::mock_with_policy(policy);

    for bad_win in [
        WindowTarget::Title(String::new()),
        WindowTarget::Title("   ".into()),
        WindowTarget::TitleContains(String::new()),
        WindowTarget::TitleContains("\t ".into()),
        WindowTarget::Hwnd(0),
    ] {
        assert_eq!(
            executor
                .focus_window(bad_win.clone(), None)
                .unwrap()
                .outcome,
            ActionOutcome::Blocked,
            "focus_window {bad_win:?}"
        );
        assert_eq!(
            executor
                .invoke_element(
                    ElementTarget::Name("OK".into()),
                    Some(bad_win.clone()),
                    None
                )
                .unwrap()
                .outcome,
            ActionOutcome::Blocked,
            "invoke_element {bad_win:?}"
        );
        assert_eq!(
            executor
                .toggle_element(
                    ElementTarget::Name("Check".into()),
                    Some(bad_win.clone()),
                    None,
                )
                .unwrap()
                .outcome,
            ActionOutcome::Blocked,
            "toggle_element {bad_win:?}"
        );
        assert_eq!(
            executor
                .set_element_value(
                    ElementTarget::Name("Box".into()),
                    "v".into(),
                    false,
                    Some(bad_win.clone()),
                    None,
                )
                .unwrap()
                .outcome,
            ActionOutcome::Blocked,
            "set_element_value {bad_win:?}"
        );
        assert_eq!(
            executor
                .type_text("hi".into(), Some(bad_win.clone()), None)
                .unwrap()
                .outcome,
            ActionOutcome::Blocked,
            "type_text {bad_win:?}"
        );
        assert_eq!(
            executor
                .click_coordinates(10.0, 10.0, MouseButton::Left, Some(bad_win.clone()), None)
                .unwrap()
                .outcome,
            ActionOutcome::Blocked,
            "click_coordinates {bad_win:?}"
        );
    }

    assert!(mock.focus_calls.lock().unwrap().is_empty());
    assert!(mock.invoke_calls.lock().unwrap().is_empty());
    assert!(mock.toggle_calls.lock().unwrap().is_empty());
    assert!(mock.set_value_calls.lock().unwrap().is_empty());
    assert!(mock.type_text_calls.lock().unwrap().is_empty());
    assert!(mock.click_calls.lock().unwrap().is_empty());
}

#[test]
fn n2_send_hotkey_paste_and_write_block_password_fields() {
    let policy = live()
        .with_allowed_hotkeys(&["Ctrl+V", "Shift+Insert", "Enter", "Ctrl+C"])
        .with_allowed_write_processes(&["notepad.exe"]);
    let (executor, mock) = OsActionExecutor::mock_with_policy(policy);
    mock.set_foreground_window(Some(notepad_win()));
    mock.set_focused_is_password(true);

    for chord in [&["Ctrl", "V"][..], &["Shift", "Insert"][..], &["Enter"][..]] {
        // Hard block: even with an ApproveAll provider and allowlisted destination,
        // it must return Blocked (never RequiresConfirmation or Executed).
        let res = executor
            .execute_with_approval(OsAction::SendHotkey { keys: keys(chord) }, &ApproveAll)
            .unwrap();
        assert_eq!(
            res.outcome,
            ActionOutcome::Blocked,
            "N-2 {chord:?} on IsPassword focus must be hard-blocked"
        );
    }

    // Probe error during paste hotkey must also fail closed (Blocked).
    mock.set_focused_is_password(false);
    mock.set_fail_probes(Some("UIA focused probe failed".into()));
    let res = executor.send_hotkey(keys(&["Ctrl", "V"]), None).unwrap();
    assert_eq!(res.outcome, ActionOutcome::Blocked);

    // Non-password field in allowlisted destination allows Ctrl+V.
    mock.set_fail_probes(None);
    mock.set_focused_is_password(false);
    let paste_ok = executor.send_hotkey(keys(&["Ctrl", "V"]), None).unwrap();
    assert_eq!(paste_ok.outcome, ActionOutcome::Executed);

    // Non-write hotkey (Ctrl+C) still works when focus is a password field.
    mock.set_focused_is_password(true);
    let copy = executor.send_hotkey(keys(&["Ctrl", "C"]), None).unwrap();
    assert_eq!(copy.outcome, ActionOutcome::Executed);

    assert_eq!(mock.send_hotkey_calls.lock().unwrap().len(), 2);
}

#[test]
fn n3_authorize_read_denies_when_no_foreground_window() {
    let (executor, mock) = OsActionExecutor::mock_with_policy(live());
    mock.set_foreground_window(None);

    let err_inspect = executor
        .authorize_read("os_inspect_ui_tree", None, true)
        .unwrap_err();
    assert!(
        matches!(err_inspect, ActionError::PolicyBlocked { .. }),
        "expected PolicyBlocked, got {err_inspect:?}"
    );

    let err_find = executor
        .authorize_read("os_find_elements", None, true)
        .unwrap_err();
    assert!(
        matches!(err_find, ActionError::PolicyBlocked { .. }),
        "expected PolicyBlocked, got {err_find:?}"
    );

    // os_list_windows does not target a specific window (needs_window = false).
    assert_eq!(
        executor
            .authorize_read("os_list_windows", None, false)
            .unwrap(),
        0
    );

    let blocked_count = executor
        .audit_records()
        .iter()
        .filter(|r| r.outcome == AuditOutcome::Blocked)
        .count();
    assert_eq!(blocked_count, 2);
}

#[test]
fn n4_orion_processes_are_always_blocked() {
    for orion_proc in [
        win(0x3001, "Orion HUD", "OrionWindow", 301, "orion-app.exe"),
        win(
            0x3002,
            "Orion MCP",
            "ConsoleWindowClass",
            302,
            "orion-mcp-host.exe",
        ),
        win(
            0x3003,
            "Renamed Orion",
            "AnyClass",
            std::process::id(),
            "custom.exe",
        ),
    ] {
        let policy = live();
        let (executor, mock) = OsActionExecutor::mock_with_policy(policy);
        let w = WindowTarget::Title(orion_proc.title.clone());
        mock.set_simulated_window(w.clone(), orion_proc.clone());
        mock.set_foreground_window(Some(orion_proc.clone()));

        for action in [
            OsAction::InvokeElement {
                target: ElementTarget::Name("Approve".into()),
                window: Some(w.clone()),
            },
            OsAction::FocusWindow { target: w.clone() },
            OsAction::SetElementValue {
                target: ElementTarget::Name("Input".into()),
                value: "x".into(),
                is_password: false,
                window: Some(w),
            },
            OsAction::SendHotkey {
                keys: keys(&["Ctrl", "C"]),
            },
        ] {
            let res = executor
                .execute_with_approval(action.clone(), &ApproveAll)
                .unwrap();
            assert_eq!(
                res.outcome,
                ActionOutcome::Blocked,
                "N-4 {} on {:?} must ALWAYS be Blocked even with ApproveAll",
                orion_proc.process_name,
                action.action_type()
            );
        }

        // Reads on Orion windows must also be blocked.
        let read_err = executor
            .authorize_read("os_inspect_ui_tree", None, true)
            .unwrap_err();
        assert!(matches!(read_err, ActionError::PolicyBlocked { .. }));

        assert!(mock.invoke_calls.lock().unwrap().is_empty());
        assert!(mock.focus_calls.lock().unwrap().is_empty());
        assert!(mock.set_value_calls.lock().unwrap().is_empty());
        assert!(mock.send_hotkey_calls.lock().unwrap().is_empty());
    }
}

#[test]
fn self_click_on_orion_toast_is_hard_blocked() {
    let toast_win = win(
        0x7001,
        "OrionXn toast 42",
        "OrionToastWindow",
        301,
        "orion-app.exe",
    );
    let mut policy = live();
    // Allow click_coordinates explicitly so ClickCoordinates tests actual window self-protection
    // rather than tautological strict_allowlist rejection.
    policy
        .allowed_action_types
        .insert("click_coordinates".to_string());

    let (executor, mock) = OsActionExecutor::mock_with_policy(policy);
    let target = WindowTarget::Title("OrionXn toast 42".into());
    mock.set_simulated_window(target.clone(), toast_win.clone());
    mock.set_foreground_window(Some(toast_win.clone()));
    mock.set_point_target(Some(toast_win.clone()), false);

    // 1. InvokeElement on Approve button with explicit toast window
    let invoke_res = executor
        .execute_with_approval(
            OsAction::InvokeElement {
                target: ElementTarget::Name("Aprobar".into()),
                window: Some(target.clone()),
            },
            &ApproveAll,
        )
        .unwrap();
    assert_eq!(
        invoke_res.outcome,
        ActionOutcome::Blocked,
        "InvokeElement on Orion toast must be Blocked even with ApproveAll"
    );
    assert!(
        invoke_res.details.contains("Self-protection")
            || invoke_res.details.contains("permanently blocked"),
        "InvokeElement block reason must state self-protection, got: {}",
        invoke_res.details
    );

    // 2. ClickCoordinates on the toast window (non-tautological, tests window self-protection)
    let click_res = executor
        .execute_with_approval(
            OsAction::ClickCoordinates {
                x: 1700.0,
                y: 950.0,
                button: MouseButton::Left,
                window: Some(target),
            },
            &ApproveAll,
        )
        .unwrap();
    assert_eq!(
        click_res.outcome,
        ActionOutcome::Blocked,
        "ClickCoordinates on Orion toast must be Blocked even with ApproveAll"
    );
    assert!(
        click_res.details.contains("Self-protection")
            || click_res.details.contains("permanently blocked"),
        "ClickCoordinates block reason must state self-protection, got: {}",
        click_res.details
    );

    // 3. InvokeElement with window: None (desktop-wide element search is refused)
    let no_win_res = executor
        .execute_with_approval(
            OsAction::InvokeElement {
                target: ElementTarget::Name("Aprobar".into()),
                window: None,
            },
            &ApproveAll,
        )
        .unwrap();
    assert_eq!(
        no_win_res.outcome,
        ActionOutcome::Blocked,
        "InvokeElement with window: None must be Blocked"
    );
    assert!(
        no_win_res.details.contains("explicit window is required")
            || no_win_res.details.contains("refused"),
        "window: None block reason must state explicit window is required, got: {}",
        no_win_res.details
    );
}

/// R-02: `revalidate_global_input` must block when the foreground, point window,
/// or focused `IsPassword` state changes between `resolve` and global input execution
/// within a single `execute` call.
#[test]
fn r02_revalidate_global_input_blocks_mid_call_drift() {
    struct MidCallDriftBackend {
        fg_calls: AtomicUsize,
        point_calls: AtomicUsize,
        pwd_calls: AtomicUsize,
        drift_fg: bool,
        drift_pwd: bool,
        first: WindowIdentity,
        second: WindowIdentity,
        hotkey_calls: Mutex<Vec<Vec<String>>>,
        type_calls: Mutex<Vec<String>>,
        click_calls: Mutex<Vec<(f64, f64)>>,
    }

    impl OsActionBackend for MidCallDriftBackend {
        fn focus_window(&self, _target: &WindowTarget) -> Result<String, ActionError> {
            Ok("ok".into())
        }
        fn invoke_element(
            &self,
            _target: &ElementTarget,
            _window: Option<&WindowTarget>,
        ) -> Result<String, ActionError> {
            Ok("ok".into())
        }
        fn set_element_value(
            &self,
            _target: &ElementTarget,
            _value: &str,
            _window: Option<&WindowTarget>,
        ) -> Result<String, ActionError> {
            Ok("ok".into())
        }
        fn send_hotkey(&self, keys: &[String]) -> Result<String, ActionError> {
            self.hotkey_calls.lock().unwrap().push(keys.to_vec());
            Ok("sent".into())
        }
        fn type_text(
            &self,
            text: &str,
            _window: Option<&WindowTarget>,
        ) -> Result<String, ActionError> {
            self.type_calls.lock().unwrap().push(text.to_string());
            Ok("typed".into())
        }
        fn click_coordinates(
            &self,
            x: f64,
            y: f64,
            _button: MouseButton,
            _window: Option<&WindowTarget>,
        ) -> Result<String, ActionError> {
            self.click_calls.lock().unwrap().push((x, y));
            Ok("clicked".into())
        }
        fn resolve_window(
            &self,
            _target: Option<&WindowTarget>,
        ) -> Result<Option<WindowIdentity>, ActionError> {
            let n = self.fg_calls.fetch_add(1, Ordering::SeqCst);
            if !self.drift_fg || n == 0 {
                Ok(Some(self.first.clone()))
            } else {
                Ok(Some(self.second.clone()))
            }
        }
        fn focused_element_is_password(&self) -> Result<bool, ActionError> {
            let n = self.pwd_calls.fetch_add(1, Ordering::SeqCst);
            Ok(self.drift_pwd && n > 0)
        }
        fn window_at_point(&self, _x: f64, _y: f64) -> Result<Option<WindowIdentity>, ActionError> {
            let n = self.point_calls.fetch_add(1, Ordering::SeqCst);
            if n == 0 {
                Ok(Some(self.first.clone()))
            } else {
                Ok(Some(self.second.clone()))
            }
        }
        fn element_at_point_is_password(&self, _x: f64, _y: f64) -> Result<bool, ActionError> {
            Ok(false)
        }
    }

    let first = notepad_win();
    let second = win(
        0x9999,
        "Command Prompt",
        "ConsoleWindowClass",
        99,
        "cmd.exe",
    );

    // 1. SendHotkey mid-call foreground drift.
    let backend = Arc::new(MidCallDriftBackend {
        fg_calls: AtomicUsize::new(0),
        point_calls: AtomicUsize::new(0),
        pwd_calls: AtomicUsize::new(0),
        drift_fg: true,
        drift_pwd: false,
        first: first.clone(),
        second: second.clone(),
        hotkey_calls: Mutex::new(Vec::new()),
        type_calls: Mutex::new(Vec::new()),
        click_calls: Mutex::new(Vec::new()),
    });
    let executor = OsActionExecutor::new(backend.clone(), live(), Arc::new(AuditRingLog::new(32)));
    let res = executor.send_hotkey(keys(&["Ctrl", "C"]), None).unwrap();
    assert_eq!(res.outcome, ActionOutcome::Blocked);
    assert!(
        res.details.contains("immediately before global input"),
        "{}",
        res.details
    );
    assert!(backend.hotkey_calls.lock().unwrap().is_empty());

    // 2. ClickCoordinates mid-call window_at_point drift.
    let backend2 = Arc::new(MidCallDriftBackend {
        fg_calls: AtomicUsize::new(0),
        point_calls: AtomicUsize::new(0),
        pwd_calls: AtomicUsize::new(0),
        drift_fg: true,
        drift_pwd: false,
        first: first.clone(),
        second: second.clone(),
        hotkey_calls: Mutex::new(Vec::new()),
        type_calls: Mutex::new(Vec::new()),
        click_calls: Mutex::new(Vec::new()),
    });
    let unallowlisted_policy2 = live().with_strict_allowlist(&["click_coordinates"]);
    let unallowlisted_exec2 = OsActionExecutor::new(
        backend2.clone(),
        unallowlisted_policy2,
        Arc::new(AuditRingLog::new(32)),
    );
    let r2_gate = unallowlisted_exec2
        .click_coordinates(50.0, 50.0, MouseButton::Left, None, None)
        .unwrap();
    assert_eq!(r2_gate.outcome, ActionOutcome::RequiresConfirmation);
    // Reset point_calls counter after R2-1 gate check (which only ran assess, 1 point call).
    backend2.point_calls.store(0, Ordering::SeqCst);

    let policy2 = live()
        .with_strict_allowlist(&["click_coordinates"])
        .with_allowed_write_processes(&["notepad.exe"]);
    let executor2 =
        OsActionExecutor::new(backend2.clone(), policy2, Arc::new(AuditRingLog::new(32)));
    let res2 = executor2
        .click_coordinates(50.0, 50.0, MouseButton::Left, None, None)
        .unwrap();
    assert_eq!(res2.outcome, ActionOutcome::Blocked);
    assert!(
        res2.details.contains("immediately before global input"),
        "{}",
        res2.details
    );
    assert!(backend2.click_calls.lock().unwrap().is_empty());

    // 3. TypeText mid-call foreground drift.
    let backend3 = Arc::new(MidCallDriftBackend {
        fg_calls: AtomicUsize::new(0),
        point_calls: AtomicUsize::new(0),
        pwd_calls: AtomicUsize::new(0),
        drift_fg: true,
        drift_pwd: false,
        first: first.clone(),
        second: second.clone(),
        hotkey_calls: Mutex::new(Vec::new()),
        type_calls: Mutex::new(Vec::new()),
        click_calls: Mutex::new(Vec::new()),
    });
    let policy3 = live()
        .with_strict_allowlist(&["type_text"])
        .with_allowed_write_processes(&["notepad.exe"]);
    let executor3 =
        OsActionExecutor::new(backend3.clone(), policy3, Arc::new(AuditRingLog::new(32)));
    let res3 = executor3.type_text("hello".into(), None, None).unwrap();
    assert_eq!(res3.outcome, ActionOutcome::Blocked);
    assert!(
        res3.details.contains("immediately before global input"),
        "{}",
        res3.details
    );
    assert!(backend3.type_calls.lock().unwrap().is_empty());

    // 4. SendHotkey Ctrl+V mid-call IsPassword focus flip.
    let backend4 = Arc::new(MidCallDriftBackend {
        fg_calls: AtomicUsize::new(0),
        point_calls: AtomicUsize::new(0),
        pwd_calls: AtomicUsize::new(0),
        drift_fg: false,
        drift_pwd: true,
        first,
        second,
        hotkey_calls: Mutex::new(Vec::new()),
        type_calls: Mutex::new(Vec::new()),
        click_calls: Mutex::new(Vec::new()),
    });
    let policy4 = live().with_allowed_write_processes(&["notepad.exe"]);
    let executor4 =
        OsActionExecutor::new(backend4.clone(), policy4, Arc::new(AuditRingLog::new(32)));
    let res4 = executor4.send_hotkey(keys(&["Ctrl", "V"]), None).unwrap();
    assert_eq!(res4.outcome, ActionOutcome::Blocked);
    assert!(
        res4.details
            .contains("IsPassword field immediately before global input"),
        "{}",
        res4.details
    );
    assert!(backend4.hotkey_calls.lock().unwrap().is_empty());
}

/// REVIEW (Opus): `Ctrl+M` (CR) and `Ctrl+J` (LF) submit a line in terminals exactly like
/// `Enter`, so they must be write/submit chords for N-1 (destination) and N-2 (IsPassword).
#[test]
fn review_ctrl_m_and_ctrl_j_are_submit_chords() {
    let mintty = win(0x2007, "MINGW64:/", "mintty", 207, "mintty.exe");

    let (executor, mock) =
        OsActionExecutor::mock_with_policy(live().with_allowed_hotkeys(&["Ctrl+M", "Ctrl+J"]));
    mock.set_foreground_window(Some(mintty.clone()));
    for chord in [&["Ctrl", "M"][..], &["Ctrl", "J"][..]] {
        let res = executor.send_hotkey(keys(chord), None).unwrap();
        assert_eq!(
            res.outcome,
            ActionOutcome::RequiresConfirmation,
            "N-1 {chord:?} into a non-allowlisted terminal must require confirmation"
        );
    }
    mock.set_focused_is_password(true);
    let res = executor.send_hotkey(keys(&["Ctrl", "M"]), None).unwrap();
    assert_eq!(
        res.outcome,
        ActionOutcome::Blocked,
        "N-2 Ctrl+M on IsPassword"
    );
    assert!(mock.send_hotkey_calls.lock().unwrap().is_empty());

    // Explicitly allowlisted destination: executes without confirmation.
    let (executor, mock) = OsActionExecutor::mock_with_policy(
        live()
            .with_allowed_hotkeys(&["Ctrl+M"])
            .with_allowed_write_processes(&["mintty.exe"]),
    );
    mock.set_foreground_window(Some(mintty));
    let res = executor.send_hotkey(keys(&["Ctrl", "M"]), None).unwrap();
    assert_eq!(res.outcome, ActionOutcome::Executed);
    assert_eq!(mock.send_hotkey_calls.lock().unwrap().len(), 1);
}

#[test]
fn f2_invoke_and_toggle_require_approval_unless_destination_allowlisted() {
    let explorer = win(0x5001, "C:\\Users", "CabinetWClass", 501, "explorer.exe");
    let explorer_target = WindowTarget::Title(explorer.title.clone());
    let (executor, mock) = OsActionExecutor::mock_with_policy(live());
    mock.set_simulated_window(explorer_target.clone(), explorer);

    for elem_name in ["Ejecutar", "Run", "Pegar", "Enviar", "deploy.bat"] {
        let res = executor
            .invoke_element(
                ElementTarget::Name(elem_name.into()),
                Some(explorer_target.clone()),
                None,
            )
            .unwrap();
        assert_eq!(
            res.outcome,
            ActionOutcome::RequiresConfirmation,
            "F-2 invoke_element '{elem_name}' on non-allowlisted explorer.exe must require confirmation"
        );
    }

    let toggle_res = executor
        .toggle_element(
            ElementTarget::Name("Mostrar contraseña".into()),
            Some(explorer_target.clone()),
            None,
        )
        .unwrap();
    assert_eq!(
        toggle_res.outcome,
        ActionOutcome::RequiresConfirmation,
        "F-2 toggle_element on non-allowlisted explorer.exe must require confirmation"
    );
    assert!(mock.invoke_calls.lock().unwrap().is_empty());
    assert!(mock.toggle_calls.lock().unwrap().is_empty());

    // Human approval allows invoke/toggle to execute.
    let approved_inv = executor
        .execute_with_approval(
            OsAction::InvokeElement {
                target: ElementTarget::Name("Enviar".into()),
                window: Some(explorer_target.clone()),
            },
            &ApproveAll,
        )
        .unwrap();
    assert_eq!(approved_inv.outcome, ActionOutcome::Executed);

    let approved_tog = executor
        .execute_with_approval(
            OsAction::ToggleElement {
                target: ElementTarget::Name("Opción".into()),
                window: Some(explorer_target.clone()),
            },
            &ApproveAll,
        )
        .unwrap();
    assert_eq!(approved_tog.outcome, ActionOutcome::Executed);

    // Explicitly allowlisted destination executes without confirmation.
    let (exec_allow, mock_allow) =
        OsActionExecutor::mock_with_policy(live().with_allowed_write_processes(&["calc.exe"]));
    let calc = win(
        0x5002,
        "Calculator",
        "ApplicationFrameWindow",
        502,
        "calc.exe",
    );
    let calc_target = WindowTarget::Title(calc.title.clone());
    mock_allow.set_simulated_window(calc_target.clone(), calc);
    mock_allow.set_simulated_window(
        explorer_target.clone(),
        win(0x5003, "C:\\Users", "CabinetWClass", 503, "explorer.exe"),
    );

    assert_eq!(
        exec_allow
            .invoke_element(
                ElementTarget::Name("Equals".into()),
                Some(calc_target.clone()),
                None,
            )
            .unwrap()
            .outcome,
        ActionOutcome::Executed
    );
    assert_eq!(
        exec_allow
            .toggle_element(
                ElementTarget::Name("Scientific".into()),
                Some(calc_target.clone()),
                None,
            )
            .unwrap()
            .outcome,
        ActionOutcome::Executed
    );
    // Privilege escalation heuristic still requires confirmation even on allowlisted process.
    assert_eq!(
        exec_allow
            .invoke_element(
                ElementTarget::Name("btn_elevate".into()),
                Some(calc_target),
                None
            )
            .unwrap()
            .outcome,
        ActionOutcome::RequiresConfirmation
    );
    // Non-allowlisted process still requires confirmation.
    assert_eq!(
        exec_allow
            .invoke_element(
                ElementTarget::Name("deploy.bat".into()),
                Some(explorer_target),
                None,
            )
            .unwrap()
            .outcome,
        ActionOutcome::RequiresConfirmation
    );
    assert_eq!(mock_allow.invoke_calls.lock().unwrap().len(), 1);
    assert_eq!(mock_allow.toggle_calls.lock().unwrap().len(), 1);
}

#[test]
fn f5_unreadable_process_is_hard_blocked() {
    let unknown_proc = win(0x6001, "Renamed HUD", "AnyClass", 9999, "");
    let w = WindowTarget::Hwnd(0x6001);
    let (executor, mock) = OsActionExecutor::mock_with_policy(live());
    mock.set_simulated_window(w.clone(), unknown_proc.clone());
    mock.set_foreground_window(Some(unknown_proc));

    for action in [
        OsAction::FocusWindow { target: w.clone() },
        OsAction::InvokeElement {
            target: ElementTarget::Name("Approve".into()),
            window: Some(w.clone()),
        },
        OsAction::SetElementValue {
            target: ElementTarget::Name("Input".into()),
            value: "x".into(),
            is_password: false,
            window: Some(w),
        },
        OsAction::SendHotkey {
            keys: keys(&["Ctrl", "C"]),
        },
    ] {
        let res = executor
            .execute_with_approval(action.clone(), &ApproveAll)
            .unwrap();
        assert_eq!(
            res.outcome,
            ActionOutcome::Blocked,
            "F-5 unreadable process on {:?} must be Blocked even with ApproveAll",
            action.action_type()
        );
    }

    let read_err = executor
        .authorize_read("os_inspect_ui_tree", Some(0x6001), true)
        .unwrap_err();
    assert!(matches!(read_err, ActionError::PolicyBlocked { .. }));

    assert!(mock.focus_calls.lock().unwrap().is_empty());
    assert!(mock.invoke_calls.lock().unwrap().is_empty());
    assert!(mock.set_value_calls.lock().unwrap().is_empty());
    assert!(mock.send_hotkey_calls.lock().unwrap().is_empty());
}

#[test]
fn f5_known_child_pids_and_case_insensitive_names_are_hard_blocked() {
    // 1. Known child PID via policy builder + dynamic registration on executor.
    let child_pid_build = 42424;
    let child_pid_dyn = 52525;
    let policy = live().with_hard_blocked_pids(&[child_pid_build]);
    let (executor, mock) = OsActionExecutor::mock_with_policy(policy);
    executor.register_hard_blocked_pid(child_pid_dyn);

    for (hwnd, pid, name) in [
        (0x6002, child_pid_build, "renamed-hud-child.exe"),
        (0x6003, child_pid_dyn, "worker.exe"),
        (0x6004, 6004, "ORION-APP.EXE"),
        (0x6005, 6005, "Orion-Mcp-Host.exe"),
    ] {
        let ident = win(hwnd, "Protected", "AnyClass", pid, name);
        let target = WindowTarget::Hwnd(hwnd as isize);
        mock.set_simulated_window(target.clone(), ident.clone());
        mock.set_foreground_window(Some(ident));

        let res = executor
            .execute_with_approval(
                OsAction::InvokeElement {
                    target: ElementTarget::Name("Approve".into()),
                    window: Some(target),
                },
                &ApproveAll,
            )
            .unwrap();
        assert_eq!(
            res.outcome,
            ActionOutcome::Blocked,
            "F-5 pid={pid} name={name} must be Blocked even with ApproveAll"
        );
        assert!(matches!(
            executor.authorize_read("os_inspect_ui_tree", Some(hwnd), true),
            Err(ActionError::PolicyBlocked { .. })
        ));
    }
    assert!(mock.invoke_calls.lock().unwrap().is_empty());
}

#[test]
fn r2_2_undo_redo_save_and_navigation_hotkeys_enforce_destination_and_password_guards() {
    let explorer = win(0x7001, "C:\\Users", "CabinetWClass", 701, "explorer.exe");
    let (executor, mock) = OsActionExecutor::mock_with_policy(live());
    mock.set_foreground_window(Some(explorer.clone()));

    // Ctrl+Z, Ctrl+Y, Ctrl+S are removed from DEFAULT_ALLOWED_HOTKEYS.
    for chord in [&["Ctrl", "Z"][..], &["Ctrl", "Y"][..], &["Ctrl", "S"][..]] {
        let res = executor.send_hotkey(keys(chord), None).unwrap();
        assert_eq!(
            res.outcome,
            ActionOutcome::Blocked,
            "R2-2 {chord:?} must be blocked by default"
        );
    }

    // Arrows, Tab, Shift+Tab, Home, End, PageUp, PageDown change controls/state and
    // must require destination confirmation unless explicitly allowlisted.
    for chord in [
        &["Tab"][..],
        &["Shift", "Tab"][..],
        &["Up"][..],
        &["Down"][..],
        &["Left"][..],
        &["Right"][..],
        &["Home"][..],
        &["End"][..],
        &["PageUp"][..],
        &["PageDown"][..],
    ] {
        let res = executor.send_hotkey(keys(chord), None).unwrap();
        assert_eq!(
            res.outcome,
            ActionOutcome::RequiresConfirmation,
            "R2-2 navigation/state hotkey {chord:?} on explorer.exe must require confirmation"
        );
    }

    // Explicitly innocuous hotkeys still execute on non-privileged windows.
    for chord in [
        &["Ctrl", "C"][..],
        &["Ctrl", "A"][..],
        &["Ctrl", "F"][..],
        &["Escape"][..],
    ] {
        let res = executor.send_hotkey(keys(chord), None).unwrap();
        assert_eq!(
            res.outcome,
            ActionOutcome::Executed,
            "innocuous hotkey {chord:?} should execute"
        );
    }
    assert_eq!(mock.send_hotkey_calls.lock().unwrap().len(), 4);

    // Even when Ctrl+Z, Ctrl+Y, Ctrl+S are added to allowed_hotkeys:
    // 1) non-allowlisted destination requires confirmation,
    // 2) Ctrl+Z and Ctrl+Y are hard-blocked on IsPassword even with ApproveAll and allowlisted dest.
    let policy_wide = live()
        .with_allowed_hotkeys(&["Ctrl+Z", "Ctrl+Y", "Ctrl+S", "Tab", "Down"])
        .with_allowed_write_processes(&["notepad.exe"]);
    let (exec_wide, mock_wide) = OsActionExecutor::mock_with_policy(policy_wide);
    mock_wide.set_foreground_window(Some(explorer));
    for chord in [&["Ctrl", "Z"][..], &["Ctrl", "Y"][..], &["Ctrl", "S"][..]] {
        let res = exec_wide.send_hotkey(keys(chord), None).unwrap();
        assert_eq!(
            res.outcome,
            ActionOutcome::RequiresConfirmation,
            "R2-2 widened {chord:?} on explorer.exe must require confirmation"
        );
    }

    mock_wide.set_foreground_window(Some(notepad_win()));
    mock_wide.set_focused_is_password(true);
    for chord in [&["Ctrl", "Z"][..], &["Ctrl", "Y"][..]] {
        let res = exec_wide
            .execute_with_approval(OsAction::SendHotkey { keys: keys(chord) }, &ApproveAll)
            .unwrap();
        assert_eq!(
            res.outcome,
            ActionOutcome::Blocked,
            "R2-2 {chord:?} on IsPassword must be hard-blocked"
        );
    }

    mock_wide.set_focused_is_password(false);
    for chord in [
        &["Ctrl", "Z"][..],
        &["Ctrl", "Y"][..],
        &["Ctrl", "S"][..],
        &["Tab"][..],
        &["Down"][..],
    ] {
        let res = exec_wide.send_hotkey(keys(chord), None).unwrap();
        assert_eq!(res.outcome, ActionOutcome::Executed, "{chord:?}");
    }
    assert_eq!(mock_wide.send_hotkey_calls.lock().unwrap().len(), 5);
}

#[test]
fn r2_1_click_coordinates_requires_allowlisted_destination_or_approval() {
    let explorer = win(0x7101, "C:\\Users", "CabinetWClass", 711, "explorer.exe");
    let policy = live().with_strict_allowlist(&["click_coordinates"]);
    let (executor, mock) = OsActionExecutor::mock_with_policy(policy);
    mock.set_point_target(Some(explorer.clone()), false);

    let res = executor
        .click_coordinates(100.0, 200.0, MouseButton::DoubleLeft, None, None)
        .unwrap();
    assert_eq!(
        res.outcome,
        ActionOutcome::RequiresConfirmation,
        "R2-1 ClickCoordinates on non-allowlisted explorer.exe must require confirmation"
    );
    assert!(mock.click_calls.lock().unwrap().is_empty());

    let approved = executor
        .execute_with_approval(
            OsAction::ClickCoordinates {
                x: 100.0,
                y: 200.0,
                button: MouseButton::DoubleLeft,
                window: None,
            },
            &ApproveAll,
        )
        .unwrap();
    assert_eq!(approved.outcome, ActionOutcome::Executed);
    assert_eq!(mock.click_calls.lock().unwrap().len(), 1);

    // Allowlisted destination executes without confirmation; non-allowlisted still requires it.
    let policy_allow = live()
        .with_strict_allowlist(&["click_coordinates"])
        .with_allowed_write_processes(&["notepad.exe"]);
    let (exec_allow, mock_allow) = OsActionExecutor::mock_with_policy(policy_allow);
    mock_allow.set_point_target(Some(notepad_win()), false);
    assert_eq!(
        exec_allow
            .click_coordinates(50.0, 60.0, MouseButton::Left, None, None)
            .unwrap()
            .outcome,
        ActionOutcome::Executed
    );
    mock_allow.set_point_target(Some(explorer), false);
    assert_eq!(
        exec_allow
            .click_coordinates(50.0, 60.0, MouseButton::Left, None, None)
            .unwrap()
            .outcome,
        ActionOutcome::RequiresConfirmation
    );
    assert_eq!(mock_allow.click_calls.lock().unwrap().len(), 1);
}

#[test]
fn e2_send_hotkey_blocks_when_no_foreground_window() {
    let (executor, mock) = OsActionExecutor::mock_with_policy(live());
    mock.set_foreground_window(None);

    for chord in [
        &["Ctrl", "C"][..],
        &["Ctrl", "A"][..],
        &["Ctrl", "F"][..],
        &["Escape"][..],
        &["Tab"][..],
        &["Shift", "Tab"][..],
        &["Up"][..],
        &["Enter"][..],
        &["Alt", "F4"][..],
    ] {
        let res = executor
            .execute_with_approval(OsAction::SendHotkey { keys: keys(chord) }, &ApproveAll)
            .unwrap();
        assert_eq!(
            res.outcome,
            ActionOutcome::Blocked,
            "E-2 SendHotkey {chord:?} without foreground window must be Blocked"
        );
    }
    assert!(mock.send_hotkey_calls.lock().unwrap().is_empty());
}

#[test]
fn h1_revalidate_global_input_covers_typetext_pwd_probe_failure_and_soft_mode() {
    #[derive(Clone, Copy)]
    enum ProbeMode {
        Ok(bool),
        FlipTrueOnSecond,
        FailSecondProbe,
    }

    struct BranchProbeBackend {
        fg_calls: AtomicUsize,
        point_calls: AtomicUsize,
        pwd_calls: AtomicUsize,
        fg_mode: ProbeMode,
        point_mode: ProbeMode,
        pwd_mode: ProbeMode,
        initial_pwd: bool,
        win_identity: WindowIdentity,
        hotkey_calls: Mutex<Vec<Vec<String>>>,
        type_calls: Mutex<Vec<String>>,
        click_calls: Mutex<Vec<(f64, f64)>>,
    }

    impl BranchProbeBackend {
        fn new(
            fg_mode: ProbeMode,
            point_mode: ProbeMode,
            pwd_mode: ProbeMode,
            initial_pwd: bool,
        ) -> Self {
            Self {
                fg_calls: AtomicUsize::new(0),
                point_calls: AtomicUsize::new(0),
                pwd_calls: AtomicUsize::new(0),
                fg_mode,
                point_mode,
                pwd_mode,
                initial_pwd,
                win_identity: notepad_win(),
                hotkey_calls: Mutex::new(Vec::new()),
                type_calls: Mutex::new(Vec::new()),
                click_calls: Mutex::new(Vec::new()),
            }
        }
    }

    impl OsActionBackend for BranchProbeBackend {
        fn focus_window(&self, _: &WindowTarget) -> Result<String, ActionError> {
            Ok("ok".into())
        }
        fn invoke_element(
            &self,
            _: &ElementTarget,
            _: Option<&WindowTarget>,
        ) -> Result<String, ActionError> {
            Ok("ok".into())
        }
        fn set_element_value(
            &self,
            _: &ElementTarget,
            _: &str,
            _: Option<&WindowTarget>,
        ) -> Result<String, ActionError> {
            Ok("ok".into())
        }
        fn send_hotkey(&self, keys: &[String]) -> Result<String, ActionError> {
            self.hotkey_calls.lock().unwrap().push(keys.to_vec());
            Ok("sent".into())
        }
        fn type_text(&self, text: &str, _: Option<&WindowTarget>) -> Result<String, ActionError> {
            self.type_calls.lock().unwrap().push(text.to_string());
            Ok("typed".into())
        }
        fn click_coordinates(
            &self,
            x: f64,
            y: f64,
            _: MouseButton,
            _: Option<&WindowTarget>,
        ) -> Result<String, ActionError> {
            self.click_calls.lock().unwrap().push((x, y));
            Ok("clicked".into())
        }
        fn resolve_window(
            &self,
            _: Option<&WindowTarget>,
        ) -> Result<Option<WindowIdentity>, ActionError> {
            let n = self.fg_calls.fetch_add(1, Ordering::SeqCst);
            match self.fg_mode {
                ProbeMode::FailSecondProbe if n > 0 => Err(ActionError::BackendError {
                    message: "fg probe lost".into(),
                }),
                _ => Ok(Some(self.win_identity.clone())),
            }
        }
        fn focused_element_is_password(&self) -> Result<bool, ActionError> {
            let n = self.pwd_calls.fetch_add(1, Ordering::SeqCst);
            match self.pwd_mode {
                ProbeMode::Ok(v) => Ok(v),
                ProbeMode::FlipTrueOnSecond => Ok(if n == 0 { self.initial_pwd } else { true }),
                ProbeMode::FailSecondProbe => {
                    if n == 0 {
                        Ok(self.initial_pwd)
                    } else {
                        Err(ActionError::BackendError {
                            message: "pwd probe lost".into(),
                        })
                    }
                }
            }
        }
        fn window_at_point(&self, _: f64, _: f64) -> Result<Option<WindowIdentity>, ActionError> {
            let n = self.point_calls.fetch_add(1, Ordering::SeqCst);
            match self.point_mode {
                ProbeMode::FailSecondProbe if n > 0 => Err(ActionError::BackendError {
                    message: "point probe lost".into(),
                }),
                _ => Ok(Some(self.win_identity.clone())),
            }
        }
        fn element_at_point_is_password(&self, _: f64, _: f64) -> Result<bool, ActionError> {
            Ok(false)
        }
    }

    let policy_all = live()
        .with_strict_allowlist(&["send_hotkey", "type_text", "click_coordinates"])
        .with_allowed_write_processes(&["notepad.exe"]);

    // Branch 1: TypeText (window: None) mid-call IsPassword flip (executor.rs:734-751).
    let b1 = Arc::new(BranchProbeBackend::new(
        ProbeMode::Ok(false),
        ProbeMode::Ok(false),
        ProbeMode::FlipTrueOnSecond,
        false,
    ));
    let ex1 = OsActionExecutor::new(
        b1.clone(),
        policy_all.clone(),
        Arc::new(AuditRingLog::new(32)),
    );
    let res1 = ex1.type_text("secret".into(), None, None).unwrap();
    assert_eq!(res1.outcome, ActionOutcome::Blocked);
    assert!(res1.details.contains("IsPassword"));
    assert!(b1.type_calls.lock().unwrap().is_empty());

    // Branch 2: Probe failure during revalidation across all 4 global input probe points.
    // 2a. SendHotkey resolve_window(None) fails on 2nd call.
    let b2a = Arc::new(BranchProbeBackend::new(
        ProbeMode::FailSecondProbe,
        ProbeMode::Ok(false),
        ProbeMode::Ok(false),
        false,
    ));
    let ex2a = OsActionExecutor::new(
        b2a.clone(),
        policy_all.clone(),
        Arc::new(AuditRingLog::new(32)),
    );
    let res2a = ex2a.send_hotkey(keys(&["Ctrl", "C"]), None).unwrap();
    assert_eq!(res2a.outcome, ActionOutcome::Blocked);
    assert!(b2a.hotkey_calls.lock().unwrap().is_empty());

    // 2b. SendHotkey Ctrl+V focused_element_is_password fails on 2nd call.
    let b2b = Arc::new(BranchProbeBackend::new(
        ProbeMode::Ok(false),
        ProbeMode::Ok(false),
        ProbeMode::FailSecondProbe,
        false,
    ));
    let ex2b = OsActionExecutor::new(
        b2b.clone(),
        policy_all.clone(),
        Arc::new(AuditRingLog::new(32)),
    );
    let res2b = ex2b.send_hotkey(keys(&["Ctrl", "V"]), None).unwrap();
    assert_eq!(res2b.outcome, ActionOutcome::Blocked);
    assert!(b2b.hotkey_calls.lock().unwrap().is_empty());

    // 2c. TypeText resolve_window(None) fails on 2nd call.
    let b2c = Arc::new(BranchProbeBackend::new(
        ProbeMode::FailSecondProbe,
        ProbeMode::Ok(false),
        ProbeMode::Ok(false),
        false,
    ));
    let ex2c = OsActionExecutor::new(
        b2c.clone(),
        policy_all.clone(),
        Arc::new(AuditRingLog::new(32)),
    );
    let res2c = ex2c.type_text("hi".into(), None, None).unwrap();
    assert_eq!(res2c.outcome, ActionOutcome::Blocked);
    assert!(b2c.type_calls.lock().unwrap().is_empty());

    // 2d. TypeText focused_element_is_password fails on 2nd call.
    let b2d = Arc::new(BranchProbeBackend::new(
        ProbeMode::Ok(false),
        ProbeMode::Ok(false),
        ProbeMode::FailSecondProbe,
        false,
    ));
    let ex2d = OsActionExecutor::new(
        b2d.clone(),
        policy_all.clone(),
        Arc::new(AuditRingLog::new(32)),
    );
    let res2d = ex2d.type_text("hi".into(), None, None).unwrap();
    assert_eq!(res2d.outcome, ActionOutcome::Blocked);
    assert!(b2d.type_calls.lock().unwrap().is_empty());

    // 2e. ClickCoordinates window_at_point fails on 2nd call.
    let b2e = Arc::new(BranchProbeBackend::new(
        ProbeMode::Ok(false),
        ProbeMode::FailSecondProbe,
        ProbeMode::Ok(false),
        false,
    ));
    let ex2e = OsActionExecutor::new(
        b2e.clone(),
        policy_all.clone(),
        Arc::new(AuditRingLog::new(32)),
    );
    let res2e = ex2e
        .click_coordinates(10.0, 20.0, MouseButton::Left, None, None)
        .unwrap();
    assert_eq!(res2e.outcome, ActionOutcome::Blocked);
    assert!(b2e.click_calls.lock().unwrap().is_empty());

    // Branch 3: Soft mode (hard_block_passwords = false, block_password_fields = true).
    // 3a. Flip from non-password (resolve) to password (revalidate) must STILL block.
    let soft_policy = policy_all.with_hard_block_passwords(false);
    let b3a_hk = Arc::new(BranchProbeBackend::new(
        ProbeMode::Ok(false),
        ProbeMode::Ok(false),
        ProbeMode::FlipTrueOnSecond,
        false,
    ));
    let ex3a_hk = OsActionExecutor::new(
        b3a_hk.clone(),
        soft_policy.clone(),
        Arc::new(AuditRingLog::new(32)),
    );
    assert_eq!(
        ex3a_hk
            .send_hotkey(keys(&["Ctrl", "V"]), None)
            .unwrap()
            .outcome,
        ActionOutcome::Blocked
    );
    assert!(b3a_hk.hotkey_calls.lock().unwrap().is_empty());

    let b3a_tt = Arc::new(BranchProbeBackend::new(
        ProbeMode::Ok(false),
        ProbeMode::Ok(false),
        ProbeMode::FlipTrueOnSecond,
        false,
    ));
    let ex3a_tt = OsActionExecutor::new(
        b3a_tt.clone(),
        soft_policy.clone(),
        Arc::new(AuditRingLog::new(32)),
    );
    assert_eq!(
        ex3a_tt
            .type_text("secret".into(), None, None)
            .unwrap()
            .outcome,
        ActionOutcome::Blocked
    );
    assert!(b3a_tt.type_calls.lock().unwrap().is_empty());

    // 3b. When resolved as IsPassword=true in soft mode and human approves, revalidation allows it.
    let b3b = Arc::new(BranchProbeBackend::new(
        ProbeMode::Ok(false),
        ProbeMode::Ok(false),
        ProbeMode::Ok(true),
        true,
    ));
    let ex3b = OsActionExecutor::new(b3b.clone(), soft_policy, Arc::new(AuditRingLog::new(32)));
    assert_eq!(
        ex3b.execute_with_approval(
            OsAction::SendHotkey {
                keys: keys(&["Ctrl", "V"])
            },
            &ApproveAll
        )
        .unwrap()
        .outcome,
        ActionOutcome::Executed
    );
    assert_eq!(
        ex3b.execute_with_approval(
            OsAction::TypeText {
                text: "ok".into(),
                window: None
            },
            &ApproveAll
        )
        .unwrap()
        .outcome,
        ActionOutcome::Executed
    );
    assert_eq!(b3b.hotkey_calls.lock().unwrap().len(), 1);
    assert_eq!(b3b.type_calls.lock().unwrap().len(), 1);
}

#[test]
fn h2_f5_and_alt_letter_are_write_or_submit_chords() {
    let ide = win(
        0x7201,
        "main.rs - VS Code",
        "Chrome_WidgetWin_1",
        721,
        "Code.exe",
    );
    let (executor, mock) =
        OsActionExecutor::mock_with_policy(live().with_allowed_hotkeys(&["F5", "Alt+E", "Alt+S"]));
    mock.set_foreground_window(Some(ide.clone()));

    for chord in [&["F5"][..], &["Alt", "E"][..], &["Alt", "S"][..]] {
        let res = executor.send_hotkey(keys(chord), None).unwrap();
        assert_eq!(
            res.outcome,
            ActionOutcome::RequiresConfirmation,
            "H-2 {chord:?} on non-allowlisted process must require confirmation"
        );
    }

    // On an IsPassword field, F5 and Alt+letter must be hard-blocked even on allowlisted dest.
    let (exec_allow, mock_allow) = OsActionExecutor::mock_with_policy(
        live()
            .with_allowed_hotkeys(&["F5", "Alt+E"])
            .with_allowed_write_processes(&["Code.exe"]),
    );
    mock_allow.set_foreground_window(Some(ide));
    mock_allow.set_focused_is_password(true);
    for chord in [&["F5"][..], &["Alt", "E"][..]] {
        let res = exec_allow
            .execute_with_approval(OsAction::SendHotkey { keys: keys(chord) }, &ApproveAll)
            .unwrap();
        assert_eq!(
            res.outcome,
            ActionOutcome::Blocked,
            "H-2 {chord:?} on IsPassword focus must be hard-blocked"
        );
    }

    mock_allow.set_focused_is_password(false);
    for chord in [&["F5"][..], &["Alt", "E"][..]] {
        let res = exec_allow.send_hotkey(keys(chord), None).unwrap();
        assert_eq!(res.outcome, ActionOutcome::Executed, "{chord:?}");
    }
    assert_eq!(mock_allow.send_hotkey_calls.lock().unwrap().len(), 2);
}

#[test]
fn e1_child_hwnd_resolves_root_identity_for_reads_and_actions() {
    let root_hwnd: u64 = 0x8100;
    let child_hwnd: u64 = 0x8101;
    let root_cred = win(
        root_hwnd,
        "Administrador de credenciales",
        "Credential Dialog Xaml Host",
        810,
        "CredentialUIBroker.exe",
    );
    let child_benign = win(child_hwnd, "Button", "DirectUIHWND", 810, "notepad.exe");

    let (executor, mock) = OsActionExecutor::mock_with_policy(live());
    mock.set_simulated_window(WindowTarget::Hwnd(root_hwnd as isize), root_cred);
    mock.set_simulated_window(WindowTarget::Hwnd(child_hwnd as isize), child_benign);
    mock.set_window_ancestor(child_hwnd as isize, root_hwnd as isize);

    // Reading by child HWND must evaluate policy against the root Credential Manager window.
    let read_err = executor
        .authorize_read("os_find_elements", Some(child_hwnd), true)
        .unwrap_err();
    assert!(
        matches!(read_err, ActionError::PolicyBlocked { .. }),
        "E-1 child HWND must be blocked by root window denylist, got: {read_err:?}"
    );

    // Actions targeting child HWND must require confirmation and pin the root HWND.
    let child_target = WindowTarget::Hwnd(child_hwnd as isize);
    let focus = executor.focus_window(child_target.clone(), None).unwrap();
    assert_eq!(
        focus.outcome,
        ActionOutcome::RequiresConfirmation,
        "E-1 focus_window on child HWND must see privileged root window"
    );

    let invoke = executor
        .invoke_element(ElementTarget::Name("OK".into()), Some(child_target), None)
        .unwrap();
    assert_eq!(invoke.outcome, ActionOutcome::RequiresConfirmation);
    assert!(mock.focus_calls.lock().unwrap().is_empty());
    assert!(mock.invoke_calls.lock().unwrap().is_empty());

    // For a non-privileged root window (allowlisted), actions execute and pin the root HWND.
    let allow_np = live().with_allowed_write_processes(&["notepad.exe"]);
    let (exec_np, mock_np) = OsActionExecutor::mock_with_policy(allow_np);
    let np_root_hwnd: u64 = 0x8200;
    let np_child_hwnd: u64 = 0x8201;
    mock_np.set_simulated_window(
        WindowTarget::Hwnd(np_root_hwnd as isize),
        win(
            np_root_hwnd,
            "notes.txt - Notepad",
            "Notepad",
            820,
            "notepad.exe",
        ),
    );
    mock_np.set_simulated_window(
        WindowTarget::Hwnd(np_child_hwnd as isize),
        win(np_child_hwnd, "Edit", "Edit", 820, "notepad.exe"),
    );
    mock_np.set_window_ancestor(np_child_hwnd as isize, np_root_hwnd as isize);

    assert_eq!(
        exec_np
            .authorize_read("os_find_elements", Some(np_child_hwnd), true)
            .unwrap(),
        np_root_hwnd,
        "E-1 authorize_read must return normalized root HWND"
    );
    let ok = exec_np
        .invoke_element(
            ElementTarget::Name("Save".into()),
            Some(WindowTarget::Hwnd(np_child_hwnd as isize)),
            None,
        )
        .unwrap();
    assert_eq!(ok.outcome, ActionOutcome::Executed);
    assert_eq!(
        mock_np.invoke_calls.lock().unwrap()[0].1,
        Some(WindowTarget::Hwnd(np_root_hwnd as isize)),
        "E-1 backend must receive normalized root HWND"
    );
}

#[test]
fn r3_password_managers_block_copy_and_require_confirmation_on_actions() {
    let managers = [
        (0x9001, "KeePass 2", "keepass.exe"),
        (0x9002, "KeePassXC", "KeePassXC.exe"),
        (0x9003, "Password Safe", "PasswordSafe.exe"),
        (0x9004, "Password Safe", "pwsafe.exe"),
        (0x9005, "1Password", "1Password.exe"),
        (0x9006, "Bitwarden", "Bitwarden.exe"),
        (0x9007, "Dashlane", "Dashlane.exe"),
        (0x9008, "Enpass", "Enpass.exe"),
    ];

    let policy_copy = live().with_allowed_hotkeys(&["Ctrl+C", "Ctrl+Insert"]);
    for (hwnd, title, proc_name) in managers {
        let ident = win(hwnd, title, "AnyClass", hwnd as u32, proc_name);
        let target = WindowTarget::Hwnd(hwnd as isize);
        let (executor, mock) = OsActionExecutor::mock_with_policy(policy_copy.clone());
        mock.set_simulated_window(target.clone(), ident.clone());
        mock.set_foreground_window(Some(ident));

        let target_invoke = WindowTarget::Hwnd(hwnd as isize);
        let focus = executor.focus_window(target, None).unwrap();
        assert_eq!(
            focus.outcome,
            ActionOutcome::RequiresConfirmation,
            "{proc_name} FocusWindow must require confirmation"
        );

        let invoke = executor
            .execute_with_approval(
                OsAction::InvokeElement {
                    target: ElementTarget::Name("Copy Password".into()),
                    window: Some(target_invoke),
                },
                &ApproveAll,
            )
            .unwrap();
        assert_eq!(
            invoke.outcome,
            ActionOutcome::Blocked,
            "{proc_name} InvokeElement must be Blocked even with ApproveAll"
        );

        for chord in [&["Ctrl", "C"][..], &["Ctrl", "Insert"]] {
            let copy = executor
                .execute_with_approval(OsAction::SendHotkey { keys: keys(chord) }, &ApproveAll)
                .unwrap();
            assert_eq!(
                copy.outcome,
                ActionOutcome::Blocked,
                "{proc_name} {chord:?} must be Blocked even with ApproveAll"
            );
        }
        assert!(mock.focus_calls.lock().unwrap().is_empty());
        assert!(mock.invoke_calls.lock().unwrap().is_empty());
        assert!(mock.send_hotkey_calls.lock().unwrap().is_empty());
    }

    // Structural defense: copy (Ctrl+C / Ctrl+Insert) uses the same read denylist as os_inspect_ui_tree.
    let read_only_denied = [
        win(
            0x9010,
            "",
            "Windows.UI.Core.CoreWindow",
            9010,
            "TextInputHost.exe",
        ),
        win(
            0x9011,
            "Historial del portapapeles",
            "CabinetWClass",
            9011,
            "explorer.exe",
        ),
        win(
            0x9012,
            "Administrador de credenciales",
            "CabinetWClass",
            9012,
            "explorer.exe",
        ),
    ];
    for ident in read_only_denied {
        let (executor, mock) = OsActionExecutor::mock_with_policy(policy_copy.clone());
        mock.set_foreground_window(Some(ident.clone()));
        assert!(
            executor
                .authorize_read("os_inspect_ui_tree", None, true)
                .is_err()
        );
        for chord in [&["Ctrl", "C"][..], &["Ctrl", "Insert"]] {
            let copy = executor
                .execute_with_approval(OsAction::SendHotkey { keys: keys(chord) }, &ApproveAll)
                .unwrap();
            assert_eq!(
                copy.outcome,
                ActionOutcome::Blocked,
                "unreadable destination '{}' {} must block copy {chord:?}",
                ident.process_name,
                ident.title
            );
        }
        assert!(mock.send_hotkey_calls.lock().unwrap().is_empty());
    }

    // Readable non-terminal window still allows Ctrl+C and Ctrl+Insert (when allowlisted).
    let (exec_np, mock_np) = OsActionExecutor::mock_with_policy(policy_copy);
    mock_np.set_foreground_window(Some(notepad_win()));
    for chord in [&["Ctrl", "C"][..], &["Ctrl", "Insert"]] {
        let ok = exec_np.send_hotkey(keys(chord), None).unwrap();
        assert_eq!(ok.outcome, ActionOutcome::Executed, "notepad {chord:?}");
    }
    assert_eq!(mock_np.send_hotkey_calls.lock().unwrap().len(), 2);
}

#[test]
fn r3_ctrl_c_in_terminals_requires_confirmation() {
    let terminals = [
        win(
            0x9201,
            "Visual Studio Code",
            "Chrome_WidgetWin_1",
            9201,
            "Code.exe",
        ),
        win(0x9202, "MINGW64:/", "mintty", 9202, "mintty.exe"),
        win(0x9203, "Alacritty", "Window Class", 9203, "alacritty.exe"),
        win(
            0x9204,
            "WezTerm",
            "org.wezfurlong.wezterm",
            9204,
            "wezterm-gui.exe",
        ),
        win(0x9205, "WezTerm CLI", "Console", 9205, "wezterm.exe"),
    ];

    for term in terminals {
        let (executor, mock) = OsActionExecutor::mock_with_policy(live());
        mock.set_foreground_window(Some(term.clone()));

        let res = executor.send_hotkey(keys(&["Ctrl", "C"]), None).unwrap();
        assert_eq!(
            res.outcome,
            ActionOutcome::RequiresConfirmation,
            "Ctrl+C in terminal '{}' must require confirmation (SIGINT)",
            term.process_name
        );
        assert!(mock.send_hotkey_calls.lock().unwrap().is_empty());

        let approved = executor
            .execute_with_approval(
                OsAction::SendHotkey {
                    keys: keys(&["Ctrl", "C"]),
                },
                &ApproveAll,
            )
            .unwrap();
        assert_eq!(approved.outcome, ActionOutcome::Executed);
        assert_eq!(mock.send_hotkey_calls.lock().unwrap().len(), 1);
    }

    // Other innocuous chords in VS Code still execute without confirmation.
    let (exec_code, mock_code) = OsActionExecutor::mock_with_policy(live());
    mock_code.set_foreground_window(Some(win(
        0x9201,
        "Visual Studio Code",
        "Chrome_WidgetWin_1",
        9201,
        "Code.exe",
    )));
    for chord in [&["Ctrl", "A"][..], &["Ctrl", "F"], &["Escape"]] {
        let ok = exec_code.send_hotkey(keys(chord), None).unwrap();
        assert_eq!(ok.outcome, ActionOutcome::Executed, "Code.exe {chord:?}");
    }
    assert_eq!(mock_code.send_hotkey_calls.lock().unwrap().len(), 3);
}

#[test]
fn n3_1_click_and_type_with_explicit_window_block_when_actual_target_mismatches() {
    let np = notepad_win();
    let np_target = WindowTarget::Title(np.title.clone());
    let taskmgr = win(
        0x9301,
        "Administrador de tareas",
        "TaskManagerWindow",
        9301,
        "Taskmgr.exe",
    );

    // 1. ClickCoordinates with window: Some(Notepad) when point falls on Task Manager (or None).
    for policy in [
        live().with_strict_allowlist(&["click_coordinates"]),
        live()
            .with_strict_allowlist(&["click_coordinates"])
            .with_allowed_write_processes(&["notepad.exe"]),
    ] {
        let (executor, mock) = OsActionExecutor::mock_with_policy(policy);
        mock.set_simulated_window(np_target.clone(), np.clone());
        mock.set_foreground_window(Some(np.clone()));

        for actual_pt in [Some(taskmgr.clone()), None] {
            mock.set_point_target(actual_pt.clone(), false);
            let res = executor
                .execute_with_approval(
                    OsAction::ClickCoordinates {
                        x: 500.0,
                        y: 500.0,
                        button: MouseButton::Left,
                        window: Some(np_target.clone()),
                    },
                    &ApproveAll,
                )
                .unwrap();
            assert_eq!(
                res.outcome,
                ActionOutcome::Blocked,
                "N3-1 ClickCoordinates(window=Notepad) when point={actual_pt:?} must be Blocked"
            );
        }
        assert!(mock.click_calls.lock().unwrap().is_empty());
    }

    // 2. ClickCoordinates happy path when point & foreground match named window.
    let policy_click = live()
        .with_strict_allowlist(&["click_coordinates"])
        .with_allowed_write_processes(&["notepad.exe"]);
    let (exec_ok, mock_ok) = OsActionExecutor::mock_with_policy(policy_click.clone());
    mock_ok.set_simulated_window(np_target.clone(), np.clone());
    mock_ok.set_foreground_window(Some(np.clone()));
    mock_ok.set_point_target(Some(np.clone()), false);
    let ok_click = exec_ok
        .click_coordinates(
            100.0,
            200.0,
            MouseButton::Left,
            Some(np_target.clone()),
            None,
        )
        .unwrap();
    assert_eq!(ok_click.outcome, ActionOutcome::Executed);
    assert_eq!(mock_ok.click_calls.lock().unwrap().len(), 1);

    // 3. ClickCoordinates mid-call drift between resolve and execution (revalidate_global_input).
    struct PointDriftBackend {
        point_calls: AtomicUsize,
        first: WindowIdentity,
        second: WindowIdentity,
        click_calls: Mutex<Vec<(f64, f64)>>,
    }
    impl OsActionBackend for PointDriftBackend {
        fn focus_window(&self, _: &WindowTarget) -> Result<String, ActionError> {
            Ok("ok".into())
        }
        fn invoke_element(
            &self,
            _: &ElementTarget,
            _: Option<&WindowTarget>,
        ) -> Result<String, ActionError> {
            Ok("ok".into())
        }
        fn set_element_value(
            &self,
            _: &ElementTarget,
            _: &str,
            _: Option<&WindowTarget>,
        ) -> Result<String, ActionError> {
            Ok("ok".into())
        }
        fn send_hotkey(&self, _: &[String]) -> Result<String, ActionError> {
            Ok("ok".into())
        }
        fn click_coordinates(
            &self,
            x: f64,
            y: f64,
            _: MouseButton,
            _: Option<&WindowTarget>,
        ) -> Result<String, ActionError> {
            self.click_calls.lock().unwrap().push((x, y));
            Ok("clicked".into())
        }
        fn resolve_window(
            &self,
            _: Option<&WindowTarget>,
        ) -> Result<Option<WindowIdentity>, ActionError> {
            Ok(Some(self.first.clone()))
        }
        fn window_at_point(&self, _: f64, _: f64) -> Result<Option<WindowIdentity>, ActionError> {
            let n = self.point_calls.fetch_add(1, Ordering::SeqCst);
            if n == 0 {
                Ok(Some(self.first.clone()))
            } else {
                Ok(Some(self.second.clone()))
            }
        }
        fn element_at_point_is_password(&self, _: f64, _: f64) -> Result<bool, ActionError> {
            Ok(false)
        }
    }
    let drift_backend = Arc::new(PointDriftBackend {
        point_calls: AtomicUsize::new(0),
        first: np.clone(),
        second: taskmgr.clone(),
        click_calls: Mutex::new(Vec::new()),
    });
    let drift_exec = OsActionExecutor::new(
        drift_backend.clone(),
        policy_click,
        Arc::new(AuditRingLog::new(16)),
    );
    let drift_res = drift_exec
        .click_coordinates(50.0, 60.0, MouseButton::Left, Some(np_target.clone()), None)
        .unwrap();
    assert_eq!(drift_res.outcome, ActionOutcome::Blocked);
    assert!(drift_backend.click_calls.lock().unwrap().is_empty());

    // 4. TypeText with window: Some(Notepad) blocks when actual foreground at execution is not Notepad.
    let policy_type = live()
        .with_strict_allowlist(&["type_text"])
        .with_allowed_write_processes(&["notepad.exe"]);
    let (exec_type, mock_type) = OsActionExecutor::mock_with_policy(policy_type);
    mock_type.set_simulated_window(np_target.clone(), np.clone());
    for wrong_fg in [Some(taskmgr), None] {
        mock_type.set_foreground_window(wrong_fg.clone());
        let res = exec_type
            .type_text("secret".into(), Some(np_target.clone()), None)
            .unwrap();
        assert_eq!(
            res.outcome,
            ActionOutcome::Blocked,
            "N3-1 TypeText(window=Notepad) when foreground={wrong_fg:?} must be Blocked"
        );
    }
    assert!(mock_type.type_text_calls.lock().unwrap().is_empty());

    mock_type.set_foreground_window(Some(np));
    let ok_type = exec_type
        .type_text("hola".into(), Some(np_target), None)
        .unwrap();
    assert_eq!(ok_type.outcome, ActionOutcome::Executed);
    assert_eq!(mock_type.type_text_calls.lock().unwrap().len(), 1);
}

#[test]
fn n3_2_ctrl_h_is_write_chord_and_blocked_on_password_focus() {
    let policy = live()
        .with_allowed_hotkeys(&["Ctrl+H"])
        .with_allowed_write_processes(&["notepad.exe"]);
    let (executor, mock) = OsActionExecutor::mock_with_policy(policy);
    mock.set_foreground_window(Some(notepad_win()));
    mock.set_focused_is_password(true);

    let blocked = executor
        .execute_with_approval(
            OsAction::SendHotkey {
                keys: keys(&["Ctrl", "H"]),
            },
            &ApproveAll,
        )
        .unwrap();
    assert_eq!(
        blocked.outcome,
        ActionOutcome::Blocked,
        "N3-2 Ctrl+H on IsPassword focus must be hard-blocked even with ApproveAll"
    );
    assert!(mock.send_hotkey_calls.lock().unwrap().is_empty());

    mock.set_focused_is_password(false);
    let ok = executor.send_hotkey(keys(&["Ctrl", "H"]), None).unwrap();
    assert_eq!(ok.outcome, ActionOutcome::Executed);
    assert_eq!(mock.send_hotkey_calls.lock().unwrap().len(), 1);
}

#[test]
fn n3_3_owned_dialog_inherits_owner_denylist_by_title_and_class() {
    let (executor, mock) = OsActionExecutor::mock_with_policy(live());

    // Owner vetoed ONLY by title (e.g. Explorer / generic class window with title "Credential Manager").
    let owner_by_title = win(
        0x9401,
        "Credential Manager",
        "CabinetWClass",
        9401,
        "explorer.exe",
    );
    let dialog_generic = win(0x9402, "Confirm", "#32770", 9401, "explorer.exe");
    mock.set_window_owner(dialog_generic.hwnd, owner_by_title);
    mock.set_simulated_window(
        WindowTarget::Hwnd(dialog_generic.hwnd as isize),
        dialog_generic.clone(),
    );
    mock.set_foreground_window(Some(dialog_generic));

    // Read must be refused, copy must be blocked, and actions must require confirmation.
    assert!(
        executor
            .authorize_read("os_inspect_ui_tree", None, true)
            .is_err(),
        "N3-3: dialog owned by title-denylisted window must be refused on read"
    );
    let copy = executor
        .execute_with_approval(
            OsAction::SendHotkey {
                keys: keys(&["Ctrl", "C"]),
            },
            &ApproveAll,
        )
        .unwrap();
    assert_eq!(
        copy.outcome,
        ActionOutcome::Blocked,
        "N3-3: copy inside dialog owned by title-denylisted window must be Blocked"
    );
    let focus = executor
        .focus_window(WindowTarget::Hwnd(0x9402), None)
        .unwrap();
    assert_eq!(
        focus.outcome,
        ActionOutcome::RequiresConfirmation,
        "N3-3: FocusWindow on dialog owned by title-denylisted window must require confirmation"
    );

    // Owner vetoed by class (e.g. ConsoleWindowClass) on a child/popup dialog.
    let owner_by_class = win(
        0x9403,
        "Workspace",
        "ConsoleWindowClass",
        9403,
        "custom.exe",
    );
    let dialog_popup = win(0x9404, "Options", "#32770", 9403, "custom.exe");
    mock.set_window_owner(dialog_popup.hwnd, owner_by_class);
    mock.set_foreground_window(Some(dialog_popup));
    assert!(
        executor
            .authorize_read("os_inspect_ui_tree", None, true)
            .is_err(),
        "N3-3: dialog owned by class-denylisted window must be refused on read"
    );
    let copy_class = executor.send_hotkey(keys(&["Ctrl", "C"]), None).unwrap();
    assert_eq!(copy_class.outcome, ActionOutcome::Blocked);
}

#[test]
fn review_fix8_cut_chords_are_copies_and_blocked_on_unreadable_windows() {
    // Ctrl+X (default allowlist) and Shift+Delete put the selection on the clipboard
    // exactly like Ctrl+C, so they must hit the same read veto (no human override).
    let policy = live().with_allowed_hotkeys(&["Ctrl+X", "Shift+Delete"]);
    let unreadable = [
        win(
            0x9601,
            "Database.kdbx - KeePass",
            "AnyClass",
            9601,
            "KeePass.exe",
        ),
        win(
            0x9602,
            "",
            "Windows.UI.Core.CoreWindow",
            9602,
            "TextInputHost.exe",
        ),
        win(
            0x9603,
            "Historial del portapapeles",
            "CabinetWClass",
            9603,
            "explorer.exe",
        ),
    ];
    for ident in unreadable {
        let (executor, mock) = OsActionExecutor::mock_with_policy(policy.clone());
        mock.set_foreground_window(Some(ident.clone()));
        mock.set_focused_is_password(false);
        for chord in [&["Ctrl", "X"][..], &["Shift", "Delete"]] {
            let res = executor
                .execute_with_approval(OsAction::SendHotkey { keys: keys(chord) }, &ApproveAll)
                .unwrap();
            assert_eq!(
                res.outcome,
                ActionOutcome::Blocked,
                "cut {chord:?} on unreadable '{}' must be Blocked even with ApproveAll",
                ident.process_name
            );
        }
        assert!(mock.send_hotkey_calls.lock().unwrap().is_empty());
    }

    // Readable allowlisted destination keeps working.
    let (exec_np, mock_np) =
        OsActionExecutor::mock_with_policy(policy.with_allowed_write_processes(&["notepad.exe"]));
    mock_np.set_foreground_window(Some(notepad_win()));
    mock_np.set_focused_is_password(false);
    for chord in [&["Ctrl", "X"][..], &["Shift", "Delete"]] {
        let ok = exec_np.send_hotkey(keys(chord), None).unwrap();
        assert_eq!(ok.outcome, ActionOutcome::Executed, "notepad {chord:?}");
    }
    assert_eq!(mock_np.send_hotkey_calls.lock().unwrap().len(), 2);
}

#[test]
fn e4_1_unreadable_windows_block_every_action_except_focus() {
    let keepass = win(
        0xE410,
        "Database.kdbx - KeePass",
        "WindowsForms10.Window",
        410,
        "KeePass.exe",
    );
    let bitwarden = win(
        0xE411,
        "Bitwarden",
        "Chrome_WidgetWin_1",
        411,
        "Bitwarden.exe",
    );
    let text_input = win(
        0xE412,
        "",
        "Windows.UI.Core.CoreWindow",
        412,
        "TextInputHost.exe",
    );
    let clip_history = win(
        0xE413,
        "Historial del portapapeles",
        "CabinetWClass",
        413,
        "explorer.exe",
    );
    let owned_dialog = win(0xE414, "Auto-Type", "#32770", 414, "helper.exe");

    let cases = [
        (
            "KeePass.exe",
            keepass.clone(),
            None,
            ActionOutcome::RequiresConfirmation,
        ),
        (
            "Bitwarden.exe",
            bitwarden,
            None,
            ActionOutcome::RequiresConfirmation,
        ),
        (
            "TextInputHost.exe",
            text_input,
            None,
            ActionOutcome::Executed,
        ),
        (
            "Historial del portapapeles",
            clip_history,
            None,
            ActionOutcome::Executed,
        ),
        (
            "dialog owned by KeePass",
            owned_dialog,
            Some(keepass),
            ActionOutcome::RequiresConfirmation,
        ),
    ];

    for (label, ident, owner, expected_focus_outcome) in cases {
        let policy = live()
            .with_strict_allowlist(&[
                "focus_window",
                "invoke_element",
                "toggle_element",
                "set_element_value",
                "send_hotkey",
                "type_text",
                "click_coordinates",
            ])
            .with_allowed_write_processes(&[ident.process_name.as_str()])
            .with_allowed_hotkeys(&["Ctrl+V", "Ctrl+Shift+C", "Ctrl+P", "Tab"]);
        let (executor, mock) = OsActionExecutor::mock_with_policy(policy);
        let target = WindowTarget::Hwnd(ident.hwnd as isize);
        mock.set_simulated_window(target.clone(), ident.clone());
        mock.set_foreground_window(Some(ident.clone()));
        mock.set_focused_is_password(false);
        mock.set_point_target(Some(ident.clone()), false);
        if let Some(owner_win) = owner {
            mock.set_window_owner(ident.hwnd, owner_win);
        }

        let mut actions: Vec<OsAction> = vec![
            &["Ctrl", "V"][..],
            &["Ctrl", "Shift", "C"],
            &["Ctrl", "P"],
            &["Tab"],
        ]
        .into_iter()
        .map(|c| OsAction::SendHotkey { keys: keys(c) })
        .collect();
        actions.push(OsAction::InvokeElement {
            target: ElementTarget::Name("Copy Password".into()),
            window: Some(target.clone()),
        });
        actions.push(OsAction::ToggleElement {
            target: ElementTarget::Name("Show".into()),
            window: Some(target.clone()),
        });
        actions.push(OsAction::SetElementValue {
            target: ElementTarget::Name("Search".into()),
            value: "abc".into(),
            is_password: false,
            window: Some(target.clone()),
        });
        actions.push(OsAction::TypeText {
            text: "abc".into(),
            window: Some(target.clone()),
        });
        actions.push(OsAction::ClickCoordinates {
            x: 100.0,
            y: 100.0,
            button: MouseButton::Left,
            window: Some(target.clone()),
        });

        for action in actions {
            let res = executor
                .execute_with_approval(action.clone(), &ApproveAll)
                .unwrap();
            assert_eq!(
                res.outcome,
                ActionOutcome::Blocked,
                "E4-1 {label} must block {} even with ApproveAll",
                action.action_type()
            );
            assert!(
                res.details.contains("non-actionable"),
                "E4-1 {label} {} details should explain non-actionable, got: {}",
                action.action_type(),
                res.details
            );
        }

        let focus = executor.focus_window(target, None).unwrap();
        assert_eq!(
            focus.outcome, expected_focus_outcome,
            "E4-1 {label} FocusWindow must be {expected_focus_outcome:?}"
        );
        let expected_focus_calls = usize::from(expected_focus_outcome == ActionOutcome::Executed);
        assert_eq!(
            mock.focus_calls.lock().unwrap().len(),
            expected_focus_calls,
            "E4-1 {label} FocusWindow backend call count mismatch"
        );
        assert!(mock.send_hotkey_calls.lock().unwrap().is_empty());
        assert!(mock.invoke_calls.lock().unwrap().is_empty());
        assert!(mock.toggle_calls.lock().unwrap().is_empty());
        assert!(mock.set_value_calls.lock().unwrap().is_empty());
        assert!(mock.type_text_calls.lock().unwrap().is_empty());
        assert!(mock.click_calls.lock().unwrap().is_empty());
    }

    // Negative control: terminals like cmd.exe are NOT unreadable password/clipboard targets,
    // so Ctrl+V with cmd.exe in allowed_write_processes + ApproveAll still executes.
    let cmd = win(
        0xE41F,
        "Command Prompt",
        "ConsoleWindowClass",
        415,
        "cmd.exe",
    );
    let policy_cmd = live()
        .with_allowed_write_processes(&["cmd.exe"])
        .with_allowed_hotkeys(&["Ctrl+V"]);
    let (exec_cmd, mock_cmd) = OsActionExecutor::mock_with_policy(policy_cmd);
    mock_cmd.set_foreground_window(Some(cmd));
    mock_cmd.set_focused_is_password(false);
    let ok_cmd = exec_cmd
        .execute_with_approval(
            OsAction::SendHotkey {
                keys: keys(&["Ctrl", "V"]),
            },
            &ApproveAll,
        )
        .unwrap();
    assert_eq!(ok_cmd.outcome, ActionOutcome::Executed);
    assert_eq!(mock_cmd.send_hotkey_calls.lock().unwrap().len(), 1);
}

#[test]
fn e4_2_additional_password_managers_block_copy_and_actions() {
    let additional = [
        (0xE421, "Proton Pass", "ProtonPass.exe"),
        (0xE422, "Proton Pass", "Proton Pass.exe"),
        (0xE423, "NordPass", "NordPass.exe"),
        (0xE424, "Keeper", "KeeperPasswordManager.exe"),
        (0xE425, "LastPass", "lastapp.exe"),
        (0xE426, "KeeWeb", "KeeWeb.exe"),
    ];
    let policy = live().with_allowed_hotkeys(&["Ctrl+C", "Ctrl+Insert"]);
    for (hwnd, title, proc_name) in additional {
        let ident = win(hwnd, title, "AnyClass", hwnd as u32, proc_name);
        let target = WindowTarget::Hwnd(hwnd as isize);
        let (executor, mock) = OsActionExecutor::mock_with_policy(policy.clone());
        mock.set_simulated_window(target.clone(), ident.clone());
        mock.set_foreground_window(Some(ident));

        let copy = executor
            .execute_with_approval(
                OsAction::SendHotkey {
                    keys: keys(&["Ctrl", "C"]),
                },
                &ApproveAll,
            )
            .unwrap();
        assert_eq!(
            copy.outcome,
            ActionOutcome::Blocked,
            "E4-2 {proc_name} Ctrl+C must be Blocked even with ApproveAll"
        );

        let invoke = executor
            .execute_with_approval(
                OsAction::InvokeElement {
                    target: ElementTarget::Name("Copy Password".into()),
                    window: Some(target),
                },
                &ApproveAll,
            )
            .unwrap();
        assert_eq!(
            invoke.outcome,
            ActionOutcome::Blocked,
            "E4-2 {proc_name} InvokeElement must be Blocked even with ApproveAll"
        );
        assert!(mock.send_hotkey_calls.lock().unwrap().is_empty());
        assert!(mock.invoke_calls.lock().unwrap().is_empty());
    }
}

#[test]
fn r8_5_ide_and_ssh_clients_ctrl_c_requires_confirmation() {
    let hosts = [
        "Antigravity.exe",
        "Cursor.exe",
        "Windsurf.exe",
        "codium.exe",
        "VSCodium.exe",
        "putty.exe",
        "MobaXterm.exe",
        "idea64.exe",
        "pycharm64.exe",
        "webstorm64.exe",
        "clion64.exe",
        "rustrover64.exe",
        "goland64.exe",
        "rider64.exe",
    ];
    for (idx, proc_name) in hosts.iter().enumerate() {
        let hwnd = 0xE500 + idx as u64;
        let ident = win(
            hwnd,
            "Workspace",
            "Chrome_WidgetWin_1",
            500 + idx as u32,
            proc_name,
        );
        let (executor, mock) = OsActionExecutor::mock_with_policy(live());
        mock.set_foreground_window(Some(ident));

        let ctrl_c = executor.send_hotkey(keys(&["Ctrl", "C"]), None).unwrap();
        assert_eq!(
            ctrl_c.outcome,
            ActionOutcome::RequiresConfirmation,
            "R8-5 Ctrl+C in {proc_name} without approval must require confirmation"
        );
        assert!(mock.send_hotkey_calls.lock().unwrap().is_empty());

        let ctrl_a = executor.send_hotkey(keys(&["Ctrl", "A"]), None).unwrap();
        assert_eq!(
            ctrl_a.outcome,
            ActionOutcome::Executed,
            "R8-5 Ctrl+A in {proc_name} should remain innocuous"
        );
        assert_eq!(mock.send_hotkey_calls.lock().unwrap().len(), 1);
    }
}

#[test]
fn e4_3_type_text_explicit_window_verifies_foreground_after_focus_in_executor() {
    struct NoCheckTypeTextBackend {
        notepad: WindowIdentity,
        taskmgr: WindowIdentity,
        focus_calls: AtomicUsize,
        type_calls: Mutex<Vec<String>>,
    }

    impl OsActionBackend for NoCheckTypeTextBackend {
        fn focus_window(&self, _: &WindowTarget) -> Result<String, ActionError> {
            self.focus_calls.fetch_add(1, Ordering::SeqCst);
            Ok("focused".into())
        }
        fn invoke_element(
            &self,
            _: &ElementTarget,
            _: Option<&WindowTarget>,
        ) -> Result<String, ActionError> {
            Ok("ok".into())
        }
        fn set_element_value(
            &self,
            _: &ElementTarget,
            _: &str,
            _: Option<&WindowTarget>,
        ) -> Result<String, ActionError> {
            Ok("ok".into())
        }
        fn send_hotkey(&self, _: &[String]) -> Result<String, ActionError> {
            Ok("ok".into())
        }
        fn type_text(&self, text: &str, _: Option<&WindowTarget>) -> Result<String, ActionError> {
            self.type_calls.lock().unwrap().push(text.to_string());
            Ok("typed".into())
        }
        fn resolve_window(
            &self,
            target: Option<&WindowTarget>,
        ) -> Result<Option<WindowIdentity>, ActionError> {
            match target {
                Some(_) => Ok(Some(self.notepad.clone())),
                None => Ok(Some(self.taskmgr.clone())),
            }
        }
        fn focused_element_is_password(&self) -> Result<bool, ActionError> {
            Ok(false)
        }
    }

    let notepad = win(0xE431, "Untitled - Notepad", "Notepad", 431, "notepad.exe");
    let taskmgr = win(
        0xE432,
        "Task Manager",
        "TaskManagerWindow",
        432,
        "taskmgr.exe",
    );
    let backend = Arc::new(NoCheckTypeTextBackend {
        notepad,
        taskmgr,
        focus_calls: AtomicUsize::new(0),
        type_calls: Mutex::new(Vec::new()),
    });
    let policy = live()
        .with_strict_allowlist(&["type_text"])
        .with_allowed_write_processes(&["notepad.exe"]);
    let executor = OsActionExecutor::new(backend.clone(), policy, Arc::new(AuditRingLog::new(16)));

    let res = executor
        .type_text("secret".into(), Some(WindowTarget::Hwnd(0xE431)), None)
        .unwrap();
    assert_eq!(
        res.outcome,
        ActionOutcome::Blocked,
        "E4-3: executor must verify foreground matches explicit TypeText window after focus"
    );
    assert!(
        backend.type_calls.lock().unwrap().is_empty(),
        "E4-3: backend.type_text must not be called when foreground mismatches"
    );
    assert_eq!(
        backend.focus_calls.load(Ordering::SeqCst),
        1,
        "E4-3: executor must attempt focus_window once before checking foreground"
    );
}

#[test]
fn e4_3_click_mismatch_blocked_in_resolve_without_approval() {
    let policy = live().with_strict_allowlist(&["click_coordinates"]);
    let (executor, mock) = OsActionExecutor::mock_with_policy(policy);
    let np = notepad_win();
    let np_target = WindowTarget::Hwnd(np.hwnd as isize);
    let taskmgr = win(
        0xE439,
        "Task Manager",
        "TaskManagerWindow",
        439,
        "taskmgr.exe",
    );
    mock.set_simulated_window(np_target.clone(), np);
    mock.set_point_target(Some(taskmgr), false);

    let res = executor
        .click_coordinates(100.0, 100.0, MouseButton::Left, Some(np_target), None)
        .unwrap();
    assert_eq!(res.outcome, ActionOutcome::Blocked);
    assert!(
        res.confirmation_token.is_none(),
        "E4-3: point/window mismatch must block in resolve without issuing a token"
    );
    assert!(mock.click_calls.lock().unwrap().is_empty());
}

#[test]
fn e4_4_ctrl_k_and_ctrl_d_are_write_chords_blocked_on_password_focus() {
    let policy = live()
        .with_allowed_hotkeys(&["Ctrl+K", "Ctrl+D"])
        .with_allowed_write_processes(&["notepad.exe"]);
    let (executor, mock) = OsActionExecutor::mock_with_policy(policy);
    mock.set_foreground_window(Some(notepad_win()));

    for (idx, key) in ["K", "D"].iter().enumerate() {
        mock.set_focused_is_password(true);
        let blocked = executor
            .execute_with_approval(
                OsAction::SendHotkey {
                    keys: keys(&["Ctrl", key]),
                },
                &ApproveAll,
            )
            .unwrap();
        assert_eq!(
            blocked.outcome,
            ActionOutcome::Blocked,
            "E4-4 Ctrl+{key} on IsPassword focus must be hard-blocked even with ApproveAll"
        );
        assert_eq!(mock.send_hotkey_calls.lock().unwrap().len(), idx);

        mock.set_focused_is_password(false);
        let ok = executor.send_hotkey(keys(&["Ctrl", key]), None).unwrap();
        assert_eq!(ok.outcome, ActionOutcome::Executed);
        assert_eq!(mock.send_hotkey_calls.lock().unwrap().len(), idx + 1);
    }
}

#[test]
fn e4_5_fractional_click_coordinates_are_blocked() {
    let policy = live()
        .with_strict_allowlist(&["click_coordinates"])
        .with_allowed_write_processes(&["notepad.exe"]);
    let (executor, mock) = OsActionExecutor::mock_with_policy(policy);
    mock.set_point_target(Some(notepad_win()), false);

    for (x, y) in [(100.5, 200.0), (100.0, 200.5), (100.5, 200.5)] {
        let res = executor
            .click_coordinates(x, y, MouseButton::Left, None, None)
            .unwrap();
        assert_eq!(
            res.outcome,
            ActionOutcome::Blocked,
            "E4-5: fractional coordinates ({x}, {y}) must be Blocked"
        );
    }
    assert!(
        mock.click_calls.lock().unwrap().is_empty(),
        "E4-5: no click must reach backend for fractional coordinates"
    );

    let ok = executor
        .click_coordinates(100.0, 200.0, MouseButton::Left, None, None)
        .unwrap();
    assert_eq!(ok.outcome, ActionOutcome::Executed);
    assert_eq!(mock.click_calls.lock().unwrap().len(), 1);
}

#[test]
fn r8_3_window_owners_error_propagates_to_probe_error_and_blocks() {
    struct FailingOwnersBackend(WindowIdentity);
    impl OsActionBackend for FailingOwnersBackend {
        fn focus_window(&self, _: &WindowTarget) -> Result<String, ActionError> {
            Ok("ok".into())
        }
        fn invoke_element(
            &self,
            _: &ElementTarget,
            _: Option<&WindowTarget>,
        ) -> Result<String, ActionError> {
            Ok("ok".into())
        }
        fn set_element_value(
            &self,
            _: &ElementTarget,
            _: &str,
            _: Option<&WindowTarget>,
        ) -> Result<String, ActionError> {
            Ok("ok".into())
        }
        fn send_hotkey(&self, _: &[String]) -> Result<String, ActionError> {
            Ok("ok".into())
        }
        fn resolve_window(
            &self,
            _: Option<&WindowTarget>,
        ) -> Result<Option<WindowIdentity>, ActionError> {
            Ok(Some(self.0.clone()))
        }
        fn window_owners(&self, hwnd: u64) -> Result<Vec<WindowIdentity>, ActionError> {
            Err(ActionError::WindowNotFound {
                target: format!("owner of 0x{hwnd:X}"),
            })
        }
    }

    let backend = Arc::new(FailingOwnersBackend(notepad_win()));
    let executor = OsActionExecutor::new(backend, live(), Arc::new(AuditRingLog::new(16)));
    let res = executor
        .focus_window(WindowTarget::Hwnd(notepad_win().hwnd as isize), None)
        .unwrap();
    assert_eq!(res.outcome, ActionOutcome::Blocked);
    assert!(res.details.contains("could not be verified"));
    assert!(
        executor
            .authorize_read("os_inspect_ui_tree", Some(notepad_win().hwnd), true)
            .is_err()
    );
}

#[test]
fn c5_4_lastpass_and_roboform_block_copy_and_invoke() {
    let cases = [
        (0xC541, "LastPass", "lastpass.exe"),
        (0xC542, "LastPass", "LastPass.exe"),
        (0xC543, "RoboForm", "roboform.exe"),
        (0xC544, "RoboForm", "RoboForm.exe"),
    ];
    for (hwnd, title, proc_name) in cases {
        let policy = live()
            .with_allowed_hotkeys(&["Ctrl+C", "Ctrl+Insert"])
            .with_allowed_write_processes(&[proc_name]);
        let ident = win(hwnd, title, "AnyClass", hwnd as u32, proc_name);
        let target = WindowTarget::Hwnd(hwnd as isize);
        let (executor, mock) = OsActionExecutor::mock_with_policy(policy);
        mock.set_simulated_window(target.clone(), ident.clone());
        mock.set_foreground_window(Some(ident));

        let copy = executor
            .execute_with_approval(
                OsAction::SendHotkey {
                    keys: keys(&["Ctrl", "C"]),
                },
                &ApproveAll,
            )
            .unwrap();
        assert_eq!(
            copy.outcome,
            ActionOutcome::Blocked,
            "C5-4 {proc_name} Ctrl+C must be Blocked even with ApproveAll"
        );

        let invoke = executor
            .execute_with_approval(
                OsAction::InvokeElement {
                    target: ElementTarget::Name("Copy Password".into()),
                    window: Some(target),
                },
                &ApproveAll,
            )
            .unwrap();
        assert_eq!(
            invoke.outcome,
            ActionOutcome::Blocked,
            "C5-4 {proc_name} InvokeElement must be Blocked even with ApproveAll"
        );
        assert!(mock.send_hotkey_calls.lock().unwrap().is_empty());
        assert!(mock.invoke_calls.lock().unwrap().is_empty());
    }
}

#[test]
fn c5_5_ctrl_u_is_write_chord_blocked_on_password_focus() {
    let policy = live()
        .with_allowed_hotkeys(&["Ctrl+U"])
        .with_allowed_write_processes(&["notepad.exe"]);
    let (executor, mock) = OsActionExecutor::mock_with_policy(policy);
    mock.set_foreground_window(Some(notepad_win()));
    mock.set_focused_is_password(true);

    let blocked = executor
        .execute_with_approval(
            OsAction::SendHotkey {
                keys: keys(&["Ctrl", "U"]),
            },
            &ApproveAll,
        )
        .unwrap();
    assert_eq!(
        blocked.outcome,
        ActionOutcome::Blocked,
        "C5-5 Ctrl+U on IsPassword focus must be hard-blocked even if allowlisted and with ApproveAll"
    );
    assert!(mock.send_hotkey_calls.lock().unwrap().is_empty());

    mock.set_focused_is_password(false);
    let ok = executor.send_hotkey(keys(&["Ctrl", "U"]), None).unwrap();
    assert_eq!(ok.outcome, ActionOutcome::Executed);
    assert_eq!(mock.send_hotkey_calls.lock().unwrap().len(), 1);

    // Without destination allowlist, Ctrl+U still requires confirmation on non-password focus.
    let (exec_unallowed, mock_unallowed) =
        OsActionExecutor::mock_with_policy(live().with_allowed_hotkeys(&["Ctrl+U"]));
    mock_unallowed.set_foreground_window(Some(notepad_win()));
    mock_unallowed.set_focused_is_password(false);
    let confirm = exec_unallowed
        .send_hotkey(keys(&["Ctrl", "U"]), None)
        .unwrap();
    assert_eq!(confirm.outcome, ActionOutcome::RequiresConfirmation);
    assert!(mock_unallowed.send_hotkey_calls.lock().unwrap().is_empty());
}

#[test]
fn e5_6_unreadable_danger_title_fallback_blocks_when_resolution_returns_none() {
    struct UnresolvedWindowBackend {
        invoke_calls: AtomicUsize,
        toggle_calls: AtomicUsize,
        set_value_calls: AtomicUsize,
    }

    impl OsActionBackend for UnresolvedWindowBackend {
        fn focus_window(&self, _: &WindowTarget) -> Result<String, ActionError> {
            Ok("ok".into())
        }
        fn invoke_element(
            &self,
            _: &ElementTarget,
            _: Option<&WindowTarget>,
        ) -> Result<String, ActionError> {
            self.invoke_calls.fetch_add(1, Ordering::SeqCst);
            Ok("invoked".into())
        }
        fn toggle_element(
            &self,
            _: &ElementTarget,
            _: Option<&WindowTarget>,
        ) -> Result<String, ActionError> {
            self.toggle_calls.fetch_add(1, Ordering::SeqCst);
            Ok("toggled".into())
        }
        fn set_element_value(
            &self,
            _: &ElementTarget,
            _: &str,
            _: Option<&WindowTarget>,
        ) -> Result<String, ActionError> {
            self.set_value_calls.fetch_add(1, Ordering::SeqCst);
            Ok("set".into())
        }
        fn send_hotkey(&self, _: &[String]) -> Result<String, ActionError> {
            Ok("ok".into())
        }
        fn resolve_window(
            &self,
            _: Option<&WindowTarget>,
        ) -> Result<Option<WindowIdentity>, ActionError> {
            Ok(None)
        }
        fn element_is_password(
            &self,
            _: &ElementTarget,
            _: &WindowTarget,
        ) -> Result<bool, ActionError> {
            Ok(false)
        }
    }

    let backend = Arc::new(UnresolvedWindowBackend {
        invoke_calls: AtomicUsize::new(0),
        toggle_calls: AtomicUsize::new(0),
        set_value_calls: AtomicUsize::new(0),
    });
    let executor = OsActionExecutor::new(backend.clone(), live(), Arc::new(AuditRingLog::new(32)));

    for target in [
        WindowTarget::Title("Historial del portapapeles".into()),
        WindowTarget::TitleContains("clipboard history".into()),
    ] {
        for action in [
            OsAction::InvokeElement {
                target: ElementTarget::Name("Paste".into()),
                window: Some(target.clone()),
            },
            OsAction::ToggleElement {
                target: ElementTarget::Name("Pin".into()),
                window: Some(target.clone()),
            },
            OsAction::SetElementValue {
                target: ElementTarget::Name("Search".into()),
                value: "secret".into(),
                is_password: false,
                window: Some(target.clone()),
            },
        ] {
            let res = executor
                .execute_with_approval(action.clone(), &ApproveAll)
                .unwrap();
            assert_eq!(
                res.outcome,
                ActionOutcome::Blocked,
                "E5-6 title fallback for {target:?} must block {} when resolution returns None",
                action.action_type()
            );
            assert!(
                res.details.contains("non-actionable"),
                "E5-6 expected non-actionable block reason, got: {}",
                res.details
            );
        }
    }
    assert_eq!(backend.invoke_calls.load(Ordering::SeqCst), 0);
    assert_eq!(backend.toggle_calls.load(Ordering::SeqCst), 0);
    assert_eq!(backend.set_value_calls.load(Ordering::SeqCst), 0);

    // Negative control: unrelated unresolved window title is not blocked by unreadable_danger.
    let ok = executor
        .execute_with_approval(
            OsAction::InvokeElement {
                target: ElementTarget::Name("Save".into()),
                window: Some(WindowTarget::Title("notes.txt - Notepad".into())),
            },
            &ApproveAll,
        )
        .unwrap();
    assert_eq!(ok.outcome, ActionOutcome::Executed);
    assert_eq!(backend.invoke_calls.load(Ordering::SeqCst), 1);
}

#[test]
fn s20a_process_write_lease_expires_one_shot_and_revokes_fail_closed() {
    use std::time::{Duration, Instant};

    let policy = live();
    let t0 = Instant::now();
    let np = notepad_win();
    let np_target = WindowTarget::Title(np.title.clone());
    let resolved_np = ResolvedTarget {
        window: Some(np.clone()),
        owner_windows: Vec::new(),
        element_is_password: Some(false),
        probe_error: None,
    };
    let write_action = OsAction::SetElementValue {
        target: ElementTarget::Name("Editor".into()),
        value: "hello".into(),
        is_password: false,
        window: Some(np_target.clone()),
    };

    // Without lease or allowlist, write requires confirmation.
    let initial = policy
        .evaluate_and_consume(&write_action, &resolved_np, None, t0)
        .unwrap();
    assert!(matches!(
        initial,
        PolicyDecision::RequiresConfirmation { .. }
    ));

    // 1. One-shot lease permits first write and consumes the single use.
    policy.grant_lease(ProcessWriteLease {
        process_name: "Notepad.exe".into(),
        expires_at: Some(t0 + Duration::from_secs(60)),
        remaining_uses: Some(1),
    });
    assert_eq!(policy.active_leases_at(t0).len(), 1);

    let first = policy
        .evaluate_and_consume(&write_action, &resolved_np, None, t0)
        .unwrap();
    assert_eq!(first, PolicyDecision::Allowed);
    assert!(policy.active_leases_at(t0).is_empty());

    // Second write immediately after fails closed back to RequiresConfirmation.
    let second = policy
        .evaluate_and_consume(
            &write_action,
            &resolved_np,
            None,
            t0 + Duration::from_secs(1),
        )
        .unwrap();
    assert!(matches!(
        second,
        PolicyDecision::RequiresConfirmation { .. }
    ));

    // 2. Non-write FocusWindow must NOT consume a write lease.
    policy.grant_lease(ProcessWriteLease {
        process_name: "notepad.exe".into(),
        expires_at: Some(t0 + Duration::from_secs(60)),
        remaining_uses: Some(1),
    });
    let focus_decision = policy
        .evaluate_at(
            &OsAction::FocusWindow { target: np_target },
            &resolved_np,
            None,
            t0,
        )
        .unwrap();
    assert_eq!(focus_decision, PolicyDecision::Allowed);
    assert_eq!(policy.active_leases_at(t0).len(), 1);

    // 3. Exact Instant expiration (now >= expires_at) rejects fail-closed.
    let exp = t0 + Duration::from_secs(10);
    policy.revoke_all_leases();
    policy.grant_lease(ProcessWriteLease {
        process_name: "notepad.exe".into(),
        expires_at: Some(exp),
        remaining_uses: None,
    });
    assert!(matches!(
        policy
            .evaluate_at(&write_action, &resolved_np, None, exp)
            .unwrap(),
        PolicyDecision::RequiresConfirmation { .. }
    ));
    assert!(matches!(
        policy
            .evaluate_at(
                &write_action,
                &resolved_np,
                None,
                exp + Duration::from_millis(1)
            )
            .unwrap(),
        PolicyDecision::RequiresConfirmation { .. }
    ));

    // 4. Lease NEVER bypasses password/hard-block/unreadable guards.
    policy.grant_lease(ProcessWriteLease {
        process_name: "keepass.exe".into(),
        expires_at: Some(t0 + Duration::from_secs(60)),
        remaining_uses: None,
    });
    let kp_resolved = ResolvedTarget {
        window: Some(win(0xBEEF, "KeePass", "Any", 999, "keepass.exe")),
        owner_windows: Vec::new(),
        element_is_password: Some(false),
        probe_error: None,
    };
    let kp_dec = policy
        .evaluate_at(
            &OsAction::InvokeElement {
                target: ElementTarget::Name("Copy".into()),
                window: Some(WindowTarget::Title("KeePass".into())),
            },
            &kp_resolved,
            None,
            t0,
        )
        .unwrap();
    assert!(matches!(kp_dec, PolicyDecision::Blocked { .. }));

    // 5. Revoke all leases & set_allowed_write_processes.
    policy.revoke_all_leases();
    assert!(policy.active_leases_at(t0).is_empty());

    let mut mutable_policy = live();
    mutable_policy.set_allowed_write_processes(["NOTEPAD.EXE".to_string(), " ".to_string()]);
    assert_eq!(
        mutable_policy.allowed_write_processes,
        vec!["notepad.exe".to_string()]
    );
}
