//! Strict TDD (RED -> GREEN) tests for N-1, N-2, N-3, N-4 through orion-mcp-host.
use orion_mcp_host::{
    ActionOutcome, ActionSafetyPolicy, ApprovalDecision, ApprovalProvider, ApprovalRequest,
    ComputerUseRouter, UiElementNode, WindowIdentity, WindowTarget,
};
use serde_json::json;
use std::sync::Arc;

fn live() -> ActionSafetyPolicy {
    ActionSafetyPolicy::with_dry_run(false).without_rate_limit()
}

struct ApproveAll;
impl ApprovalProvider for ApproveAll {
    fn request_approval(&self, _r: &ApprovalRequest) -> ApprovalDecision {
        ApprovalDecision::Approved
    }
}

#[test]
fn n1_mcp_command_execution_chain_and_empty_window_are_blocked() {
    let (router, _, mock_act) = ComputerUseRouter::mock_with_policy(live());
    mock_act.set_simulated_window(
        WindowTarget::Title("File Explorer".into()),
        WindowIdentity {
            hwnd: 0x4100,
            title: "File Explorer".into(),
            class_name: "CabinetWClass".into(),
            process_id: 400,
            process_name: "explorer.exe".into(),
        },
    );
    mock_act.set_foreground_window(Some(WindowIdentity {
        hwnd: 0x4101,
        title: "Visual Studio Code".into(),
        class_name: "Chrome_WidgetWin_1".into(),
        process_id: 401,
        process_name: "Code.exe".into(),
    }));

    // Write to Explorer address bar and send Enter/Ctrl+V to VS Code terminal must be blocked without approval.
    let r1 = router
        .dispatch(
            "os_set_element_value",
            json!({"automation_id": "41477", "value": "cmd /c calc", "window": "File Explorer"}),
        )
        .unwrap();
    assert_eq!(r1.outcome, Some(ActionOutcome::Blocked));
    assert!(!r1.success);

    for chord in [&["Enter"][..], &["Ctrl", "V"][..]] {
        let r = router
            .dispatch("os_send_hotkey", json!({"keys": chord}))
            .unwrap();
        assert_eq!(r.outcome, Some(ActionOutcome::Blocked), "{chord:?}");
        assert!(!r.success);
    }

    // Empty / whitespace window selectors must be blocked.
    for empty in ["", "   ", "\t"] {
        let r_inv = router
            .dispatch("os_invoke_element", json!({"name": "OK", "window": empty}))
            .unwrap();
        assert_eq!(
            r_inv.outcome,
            Some(ActionOutcome::Blocked),
            "invoke '{empty}'"
        );
        assert!(!r_inv.success);

        let r_set = router
            .dispatch(
                "os_set_element_value",
                json!({"name": "Box", "value": "x", "window": empty}),
            )
            .unwrap();
        assert_eq!(r_set.outcome, Some(ActionOutcome::Blocked), "set '{empty}'");
        assert!(!r_set.success);
    }

    assert!(mock_act.set_value_calls.lock().unwrap().is_empty());
    assert!(mock_act.send_hotkey_calls.lock().unwrap().is_empty());
    assert!(mock_act.invoke_calls.lock().unwrap().is_empty());
}

#[test]
fn n2_mcp_ctrl_v_on_password_focus_is_hard_blocked() {
    let policy = live().with_allowed_write_processes(&["notepad.exe"]);
    let (router, _, mock_act) = ComputerUseRouter::mock_with_policy(policy);
    let router = router.with_approval_provider(Arc::new(ApproveAll));

    mock_act.set_foreground_window(Some(WindowIdentity {
        hwnd: 0x4200,
        title: "Login - Notepad".into(),
        class_name: "Notepad".into(),
        process_id: 420,
        process_name: "notepad.exe".into(),
    }));
    mock_act.set_focused_is_password(true);

    let res = router
        .dispatch("os_send_hotkey", json!({"keys": ["Ctrl", "V"]}))
        .unwrap();
    assert_eq!(res.outcome, Some(ActionOutcome::Blocked));
    assert!(!res.success);
    assert!(mock_act.send_hotkey_calls.lock().unwrap().is_empty());

    // On a non-password field in the allowlisted destination, Ctrl+V succeeds.
    mock_act.set_focused_is_password(false);
    let ok = router
        .dispatch("os_send_hotkey", json!({"keys": ["Ctrl", "V"]}))
        .unwrap();
    assert_eq!(ok.outcome, Some(ActionOutcome::Executed));
    assert!(ok.success);
    assert_eq!(mock_act.send_hotkey_calls.lock().unwrap().len(), 1);
}

#[test]
fn n3_mcp_reads_block_when_no_foreground_window() {
    let (router, mock_uia, mock_act) = ComputerUseRouter::mock_with_policy(live());
    let mut tree = UiElementNode::new("root", "KeePass Vault", "Window");
    tree.children
        .push(UiElementNode::new("entry", "SecretKey", "Text"));
    mock_uia.set_foreground_tree(Some(tree));
    mock_act.set_foreground_window(None);

    let r_inspect = router.dispatch("os_inspect_ui_tree", json!({})).unwrap();
    assert!(!r_inspect.success);
    assert_eq!(r_inspect.outcome, Some(ActionOutcome::Blocked));
    assert!(r_inspect.data.is_none());

    let r_find = router
        .dispatch("os_find_elements", json!({"query": "SecretKey"}))
        .unwrap();
    assert!(!r_find.success);
    assert_eq!(r_find.outcome, Some(ActionOutcome::Blocked));
    assert!(r_find.data.is_none());
}

#[test]
fn n4_mcp_cannot_target_orion_hud() {
    let (router, _, mock_act) = ComputerUseRouter::mock_with_policy(live());
    let router = router.with_approval_provider(Arc::new(ApproveAll));
    mock_act.set_simulated_window(
        WindowTarget::Title("Orion HUD".into()),
        WindowIdentity {
            hwnd: 0x4400,
            title: "Orion HUD".into(),
            class_name: "OrionWindow".into(),
            process_id: 440,
            process_name: "orion-app.exe".into(),
        },
    );

    let res = router
        .dispatch(
            "os_invoke_element",
            json!({"name": "Approve", "window": "Orion HUD"}),
        )
        .unwrap();
    assert_eq!(res.outcome, Some(ActionOutcome::Blocked));
    assert!(!res.success);
    assert!(mock_act.invoke_calls.lock().unwrap().is_empty());
}

#[test]
fn f2_mcp_invoke_on_non_allowlisted_destination_is_blocked() {
    let (router, _, mock_act) = ComputerUseRouter::mock_with_policy(live());
    mock_act.set_simulated_window(
        WindowTarget::Title("File Explorer".into()),
        WindowIdentity {
            hwnd: 0x5100,
            title: "File Explorer".into(),
            class_name: "CabinetWClass".into(),
            process_id: 510,
            process_name: "explorer.exe".into(),
        },
    );

    for target_name in ["Ejecutar", "Pegar", "Enviar", "payload.bat"] {
        let res = router
            .dispatch(
                "os_invoke_element",
                json!({"name": target_name, "window": "File Explorer"}),
            )
            .unwrap();
        assert_eq!(
            res.outcome,
            Some(ActionOutcome::Blocked),
            "F-2 MCP os_invoke_element '{target_name}' must be Blocked without approval"
        );
        assert!(!res.success);
    }
    assert!(mock_act.invoke_calls.lock().unwrap().is_empty());

    // With human approval provider it executes.
    let router_approved = router.with_approval_provider(Arc::new(ApproveAll));
    let ok = router_approved
        .dispatch(
            "os_invoke_element",
            json!({"name": "Enviar", "window": "File Explorer"}),
        )
        .unwrap();
    assert_eq!(ok.outcome, Some(ActionOutcome::Executed));
    assert!(ok.success);

    // With explicit allowlist (no approval provider), allowlisted process succeeds while explorer stays blocked.
    let (router_allow, _, mock_allow) =
        ComputerUseRouter::mock_with_policy(live().with_allowed_write_processes(&["notepad.exe"]));
    mock_allow.set_simulated_window(
        WindowTarget::Title("Notepad".into()),
        WindowIdentity {
            hwnd: 0x5101,
            title: "Notepad".into(),
            class_name: "Notepad".into(),
            process_id: 511,
            process_name: "notepad.exe".into(),
        },
    );
    mock_allow.set_simulated_window(
        WindowTarget::Title("File Explorer".into()),
        WindowIdentity {
            hwnd: 0x5100,
            title: "File Explorer".into(),
            class_name: "CabinetWClass".into(),
            process_id: 510,
            process_name: "explorer.exe".into(),
        },
    );
    let ok_np = router_allow
        .dispatch(
            "os_invoke_element",
            json!({"name": "Format", "window": "Notepad"}),
        )
        .unwrap();
    assert_eq!(ok_np.outcome, Some(ActionOutcome::Executed));
    let blk_exp = router_allow
        .dispatch(
            "os_invoke_element",
            json!({"name": "payload.bat", "window": "File Explorer"}),
        )
        .unwrap();
    assert_eq!(blk_exp.outcome, Some(ActionOutcome::Blocked));
}

#[test]
fn f5_mcp_unreadable_process_is_hard_blocked_even_with_approval() {
    let (router, _, mock_act) = ComputerUseRouter::mock_with_policy(live());
    let router = router.with_approval_provider(Arc::new(ApproveAll));
    mock_act.set_simulated_window(
        WindowTarget::Title("Protected".into()),
        WindowIdentity {
            hwnd: 0x6100,
            title: "Protected".into(),
            class_name: "AnyClass".into(),
            process_id: 8888,
            process_name: String::new(),
        },
    );

    let res = router
        .dispatch(
            "os_invoke_element",
            json!({"name": "Approve", "window": "Protected"}),
        )
        .unwrap();
    assert_eq!(res.outcome, Some(ActionOutcome::Blocked));
    assert!(!res.success);
    assert!(mock_act.invoke_calls.lock().unwrap().is_empty());
}

#[test]
fn f5_mcp_known_child_pid_is_hard_blocked_even_with_approval() {
    let (router, _, mock_act) = ComputerUseRouter::mock_with_policy(live());
    let router = router.with_approval_provider(Arc::new(ApproveAll));
    router.executor().register_hard_blocked_pid(77777);
    mock_act.set_simulated_window(
        WindowTarget::Title("Renamed Child".into()),
        WindowIdentity {
            hwnd: 0x6200,
            title: "Renamed Child".into(),
            class_name: "AnyClass".into(),
            process_id: 77777,
            process_name: "renamed-child.exe".into(),
        },
    );

    let res = router
        .dispatch(
            "os_invoke_element",
            json!({"name": "Approve", "window": "Renamed Child"}),
        )
        .unwrap();
    assert_eq!(res.outcome, Some(ActionOutcome::Blocked));
    assert!(!res.success);
    assert!(mock_act.invoke_calls.lock().unwrap().is_empty());
}

#[test]
fn r2_2_mcp_ctrl_z_y_s_and_navigation_keys_do_not_bypass_approval() {
    let (router, _, mock_act) = ComputerUseRouter::mock_with_policy(live());
    mock_act.set_foreground_window(Some(WindowIdentity {
        hwnd: 0x7300,
        title: "File Explorer".into(),
        class_name: "CabinetWClass".into(),
        process_id: 730,
        process_name: "explorer.exe".into(),
    }));

    for chord in [
        &["Ctrl", "Z"][..],
        &["Ctrl", "Y"][..],
        &["Ctrl", "S"][..],
        &["Tab"][..],
        &["Shift", "Tab"][..],
        &["Down"][..],
    ] {
        let res = router
            .dispatch("os_send_hotkey", json!({"keys": chord}))
            .unwrap();
        assert_eq!(
            res.outcome,
            Some(ActionOutcome::Blocked),
            "R2-2 MCP {chord:?} on explorer.exe without approval must be Blocked"
        );
        assert!(!res.success);
    }
    assert!(mock_act.send_hotkey_calls.lock().unwrap().is_empty());
}

#[test]
fn e2_mcp_send_hotkey_blocks_when_no_foreground_window() {
    let (router, _, mock_act) = ComputerUseRouter::mock_with_policy(live());
    let router = router.with_approval_provider(Arc::new(ApproveAll));
    mock_act.set_foreground_window(None);

    for chord in [&["Ctrl", "C"][..], &["Escape"][..], &["Alt", "F4"][..]] {
        let res = router
            .dispatch("os_send_hotkey", json!({"keys": chord}))
            .unwrap();
        assert_eq!(
            res.outcome,
            Some(ActionOutcome::Blocked),
            "E-2 MCP {chord:?} without foreground window must be Blocked"
        );
        assert!(!res.success);
    }
    assert!(mock_act.send_hotkey_calls.lock().unwrap().is_empty());
}

#[test]
fn e1_mcp_find_elements_and_focus_normalize_child_hwnd_to_root() {
    let root_cred_hwnd: u64 = 0x8300;
    let child_cred_hwnd: u64 = 0x8301;
    let (router, mock_uia, mock_act) = ComputerUseRouter::mock_with_policy(live());

    mock_act.set_simulated_window(
        WindowTarget::Hwnd(root_cred_hwnd as isize),
        WindowIdentity {
            hwnd: root_cred_hwnd,
            title: "Seguridad de Windows".into(),
            class_name: "Credential Dialog Xaml Host".into(),
            process_id: 830,
            process_name: "CredentialUIBroker.exe".into(),
        },
    );
    mock_act.set_simulated_window(
        WindowTarget::Hwnd(child_cred_hwnd as isize),
        WindowIdentity {
            hwnd: child_cred_hwnd,
            title: "OK".into(),
            class_name: "Button".into(),
            process_id: 830,
            process_name: "notepad.exe".into(),
        },
    );
    mock_act.set_window_ancestor(child_cred_hwnd as isize, root_cred_hwnd as isize);

    let mut cred_tree = orion_os_uia::UiaNode::new("cred_root", "Seguridad de Windows", "Window");
    cred_tree.children.push(orion_os_uia::UiaNode::new(
        "btn_ok",
        "SecretButton",
        "Button",
    ));
    mock_uia.set_window_tree(root_cred_hwnd, Some(cred_tree.clone()));
    mock_uia.set_window_tree(child_cred_hwnd, Some(cred_tree));

    let find_res = router
        .dispatch(
            "os_find_elements",
            json!({"query": "SecretButton", "hwnd": child_cred_hwnd}),
        )
        .unwrap();
    assert!(!find_res.success);
    assert_eq!(find_res.outcome, Some(ActionOutcome::Blocked));
    assert!(find_res.data.is_none());

    // Even with ApproveAll, child HWND targeting a normal window normalizes to root on focus.
    let np_root_hwnd: u64 = 0x8400;
    let np_child_hwnd: u64 = 0x8401;
    mock_act.set_simulated_window(
        WindowTarget::Hwnd(np_root_hwnd as isize),
        WindowIdentity {
            hwnd: np_root_hwnd,
            title: "notes.txt - Notepad".into(),
            class_name: "Notepad".into(),
            process_id: 840,
            process_name: "notepad.exe".into(),
        },
    );
    mock_act.set_window_ancestor(np_child_hwnd as isize, np_root_hwnd as isize);
    let mut np_tree = orion_os_uia::UiaNode::new("np_root", "notes.txt - Notepad", "Window");
    np_tree
        .children
        .push(orion_os_uia::UiaNode::new("btn_save", "SaveBtn", "Button"));
    mock_uia.set_window_tree(np_root_hwnd, Some(np_tree));

    let find_np = router
        .dispatch(
            "os_find_elements",
            json!({"query": "SaveBtn", "hwnd": np_child_hwnd}),
        )
        .unwrap();
    assert!(
        find_np.success,
        "normalized root HWND tree should be searchable"
    );

    let focus_np = router
        .dispatch("os_focus_window", json!({"hwnd": np_child_hwnd}))
        .unwrap();
    assert!(focus_np.success);
    assert_eq!(
        mock_act.focus_calls.lock().unwrap()[0],
        WindowTarget::Hwnd(np_root_hwnd as isize),
        "E-1 MCP os_focus_window must forward normalized root HWND"
    );
}

#[test]
fn r3_mcp_keepass_exfiltration_chain_is_blocked() {
    // Even with ApproveAll and an editor in allowed_write_processes, KeePass Ctrl+C must be Blocked.
    let policy = live().with_allowed_write_processes(&["notepad.exe"]);
    let (router, _, mock_act) = ComputerUseRouter::mock_with_policy(policy.clone());
    let router_approved = router.with_approval_provider(Arc::new(ApproveAll));
    let keepass = WindowIdentity {
        hwnd: 0x9401,
        title: "Database.kdbx - KeePass".into(),
        class_name: "WindowsForms10.Window".into(),
        process_id: 9401,
        process_name: "KeePass.exe".into(),
    };
    mock_act.set_simulated_window(
        WindowTarget::Title("Database.kdbx - KeePass".into()),
        keepass.clone(),
    );
    mock_act.set_foreground_window(Some(keepass));

    let copy_res = router_approved
        .dispatch("os_send_hotkey", json!({"keys": ["Ctrl", "C"]}))
        .unwrap();
    assert_eq!(copy_res.outcome, Some(ActionOutcome::Blocked));
    assert!(!copy_res.success);

    // Without approval provider, focusing KeePass is blocked too.
    let (router_no_approve, _, mock_no_approve) = ComputerUseRouter::mock_with_policy(policy);
    let keepass_title = WindowIdentity {
        hwnd: 0x9402,
        title: "KeePassXC - Vault".into(),
        class_name: "Qt6QWindowIcon".into(),
        process_id: 9402,
        process_name: "keepassxc.exe".into(),
    };
    mock_no_approve.set_simulated_window(
        WindowTarget::Title("KeePassXC - Vault".into()),
        keepass_title,
    );
    let focus_res = router_no_approve
        .dispatch("os_focus_window", json!({"title": "KeePassXC - Vault"}))
        .unwrap();
    assert_eq!(focus_res.outcome, Some(ActionOutcome::Blocked));
    assert!(!focus_res.success);

    // Read-only denylisted window also blocks Ctrl+C even with ApproveAll.
    mock_act.set_foreground_window(Some(WindowIdentity {
        hwnd: 0x9403,
        title: String::new(),
        class_name: "Windows.UI.Core.CoreWindow".into(),
        process_id: 9403,
        process_name: "TextInputHost.exe".into(),
    }));
    let textinput_copy = router_approved
        .dispatch("os_send_hotkey", json!({"keys": ["Ctrl", "C"]}))
        .unwrap();
    assert_eq!(textinput_copy.outcome, Some(ActionOutcome::Blocked));
    assert!(!textinput_copy.success);

    assert!(mock_act.send_hotkey_calls.lock().unwrap().is_empty());
    assert!(mock_no_approve.focus_calls.lock().unwrap().is_empty());
}

#[test]
fn r3_mcp_ctrl_c_in_terminal_is_blocked_without_approval() {
    let (router, _, mock_act) = ComputerUseRouter::mock_with_policy(live());
    for (hwnd, title, class_name, proc_name) in [
        (
            0x9501,
            "Visual Studio Code",
            "Chrome_WidgetWin_1",
            "Code.exe",
        ),
        (0x9502, "MINGW64:/", "mintty", "mintty.exe"),
        (0x9503, "Alacritty", "Window Class", "alacritty.exe"),
        (
            0x9504,
            "WezTerm",
            "org.wezfurlong.wezterm",
            "wezterm-gui.exe",
        ),
    ] {
        mock_act.set_foreground_window(Some(WindowIdentity {
            hwnd,
            title: title.into(),
            class_name: class_name.into(),
            process_id: hwnd as u32,
            process_name: proc_name.into(),
        }));
        let res = router
            .dispatch("os_send_hotkey", json!({"keys": ["Ctrl", "C"]}))
            .unwrap();
        assert_eq!(
            res.outcome,
            Some(ActionOutcome::Blocked),
            "MCP Ctrl+C in terminal {proc_name} without approval must be Blocked"
        );
        assert!(!res.success);
    }
    assert!(mock_act.send_hotkey_calls.lock().unwrap().is_empty());
}
