//! Regresión QA-3 del host MCP. Los cuatro primeros tests fallaban (RED) antes del arreglo
//! (`qa3_red.rs`); solo se adaptó la comprobación del token, cuyo campo ya no existe.
use orion_mcp_host::{
    ActionOutcome, ActionSafetyPolicy, ComputerUseRouter, ElementTarget, McpServer, WindowIdentity,
    WindowTarget,
};
use orion_os_actions::AuditOutcome;
use serde_json::json;
use std::sync::Arc;
use tokio::io::{AsyncBufReadExt, AsyncWriteExt};

fn live() -> ActionSafetyPolicy {
    ActionSafetyPolicy::with_dry_run(false).without_rate_limit()
}

#[test]
fn red_q3_01_router_returns_token_and_self_approves() {
    let (router, _, mock) = ComputerUseRouter::mock_with_policy(live());
    // E-2 blocks SendHotkey without a foreground window before any token exists; a
    // foreground keeps this test on the token / approval path.
    mock.set_foreground_window(Some(WindowIdentity {
        hwnd: 0x1,
        title: "Untitled - Notepad".into(),
        class_name: "Notepad".into(),
        process_id: 1,
        process_name: "notepad.exe".into(),
    }));
    let r = router
        .dispatch("os_send_hotkey", json!({"keys": ["Alt", "F4"]}))
        .unwrap();
    assert!(
        r.message.contains("Human approval required"),
        "token path not reached: {}",
        r.message
    );
    let mcp = r.to_mcp_result();
    assert!(
        mcp.get("confirmation_token").is_none(),
        "token leaked: {mcp}"
    );
    assert!(!mcp.to_string().contains("CONFIRM-"), "token leaked: {mcp}");
    assert!(
        router
            .dispatch(
                "os_send_hotkey",
                json!({"keys": ["Alt", "F4"], "confirmation_token": "CONFIRM-x"})
            )
            .is_err()
    );
    assert!(
        mock.send_hotkey_calls.lock().unwrap().is_empty(),
        "self-approved Alt+F4 executed"
    );
}

#[test]
fn red_q3_08_reads_are_not_audited() {
    let (router, _, _) = ComputerUseRouter::mock();
    let _ = router.dispatch("os_list_windows", json!({}));
    assert!(
        !router.executor().audit_records().is_empty(),
        "read left no audit trail"
    );
}

#[test]
fn red_q3_10_aliases_and_unknown_fields() {
    let (router, _, _) = ComputerUseRouter::mock_with_policy(live());
    assert!(
        router
            .dispatch("os_find_element", json!({"query": "x"}))
            .is_err(),
        "undeclared alias tool accepted"
    );
    assert!(
        router
            .dispatch("os_find_elements", json!({"name": "x"}))
            .is_err(),
        "'name' alias accepted"
    );
    assert!(
        router
            .dispatch("os_send_hotkey", json!({"keys": ["Ctrl","C"], "evil": 1}))
            .is_err(),
        "unknown field accepted"
    );
    assert!(
        router
            .dispatch("os_focus_window", json!({"hwnd": "123", "title": "x"}))
            .is_err(),
        "wrong type silently ignored"
    );
}

async fn roundtrip(server: McpServer, payload: Vec<u8>) -> Vec<serde_json::Value> {
    let (mut cw, sr) = tokio::io::duplex(1 << 16);
    let (sw, cr) = tokio::io::duplex(1 << 16);
    tokio::spawn(async move {
        let _ = server.serve(tokio::io::BufReader::new(sr), sw).await;
    });
    tokio::spawn(async move {
        cw.write_all(&payload).await.unwrap();
        cw.shutdown().await.unwrap();
    });
    let mut lines = tokio::io::BufReader::new(cr).lines();
    let mut out = Vec::new();
    while let Some(l) = lines.next_line().await.unwrap() {
        out.push(serde_json::from_str(&l).unwrap());
    }
    out
}

#[tokio::test]
async fn red_q3_10_oversized_line() {
    let (router, _, _) = ComputerUseRouter::mock();
    let server = McpServer::new(Arc::new(router));
    let pad = " ".repeat(2 * 1024 * 1024);
    let mut payload =
        format!("{{\"jsonrpc\":\"2.0\",\"id\":1,\"method\":\"ping\"{pad}}}\n").into_bytes();
    // The server must recover and answer the next normal line.
    payload.extend_from_slice(b"{\"jsonrpc\":\"2.0\",\"id\":2,\"method\":\"ping\"}\n");
    let out = roundtrip(server, payload).await;
    assert_eq!(out.len(), 2, "{out:?}");
    assert_eq!(out[0]["error"]["code"], -32600, "oversized line accepted");
    assert_eq!(out[1]["id"], 2);
    assert!(out[1]["error"].is_null());
}

#[tokio::test]
async fn test_args_alias_is_ignored_and_invalid_utf8_rejected() {
    let (router, _, mock) = ComputerUseRouter::mock_with_policy(live());
    let server = McpServer::new(Arc::new(router));
    let mut payload = br#"{"jsonrpc":"2.0","id":1,"method":"tools/call","params":{"name":"os_send_hotkey","args":{"keys":["Ctrl","C"]}}}"#.to_vec();
    payload.push(b'\n');
    payload.extend_from_slice(&[0xff, 0xfe, b'\n']);
    let out = roundtrip(server, payload).await;
    assert_eq!(out[0]["error"]["code"], -32602, "'args' alias accepted");
    assert_eq!(out[1]["error"]["code"], -32700);
    assert!(mock.send_hotkey_calls.lock().unwrap().is_empty());
}

#[test]
fn test_argument_limits() {
    let (router, _, _) = ComputerUseRouter::mock_with_policy(live());
    let too_many: Vec<String> = (0..7).map(|_| "A".to_string()).collect();
    for (tool, args) in [
        ("os_send_hotkey", json!({"keys": too_many})),
        ("os_send_hotkey", json!({"keys": ["Ctrl", "X".repeat(17)]})),
        ("os_send_hotkey", json!({"keys": [1, 2]})),
        (
            "os_set_element_value",
            json!({"name": "Box", "window": "W", "value": "v".repeat(4097)}),
        ),
        (
            "os_set_element_value",
            json!({"name": "Box", "window": "W", "value": "v", "is_password": false}),
        ),
        ("os_set_element_value", json!({"name": "Box", "value": "v"})),
        ("os_invoke_element", json!({"name": "OK"})),
        ("os_find_elements", json!({"query": "q".repeat(257)})),
        ("os_inspect_ui_tree", json!({"max_depth": 7})),
        ("os_inspect_ui_tree", json!({"max_nodes": 0})),
        ("os_inspect_ui_tree", json!({"max_nodes": 251})),
        (
            "os_focus_window",
            json!({"title": "a", "title_contains": "b"}),
        ),
        ("os_focus_window", json!({"hwnd": 0})),
        ("os_focus_window", json!({"hwnd": -5})),
        ("os_list_windows", json!({"x": 1})),
    ] {
        let err = router.dispatch(tool, args.clone());
        assert!(
            matches!(err, Err(orion_mcp_host::McpError::InvalidParams(_))),
            "{tool} {args} -> {err:?}"
        );
    }
}

/// Q3-08: reading a privileged foreground window is refused and audited.
#[test]
fn test_inspect_privileged_foreground_is_blocked_and_audited() {
    let (router, mock_uia, mock_act) = ComputerUseRouter::mock();
    mock_uia.set_foreground_tree(Some(orion_mcp_host::UiElementNode::new(
        "root", "Vault", "Window",
    )));
    mock_act.set_foreground_window(Some(WindowIdentity {
        hwnd: 0x42,
        title: "Administrador de credenciales".into(),
        class_name: "CabinetWClass".into(),
        process_id: 1,
        process_name: "explorer.exe".into(),
    }));
    let res = router.dispatch("os_inspect_ui_tree", json!({})).unwrap();
    assert!(!res.success);
    assert_eq!(res.to_mcp_result()["isError"], true);
    assert!(res.data.is_none(), "no tree data may leak");
    assert!(
        router
            .executor()
            .audit_records()
            .iter()
            .any(|r| r.outcome == AuditOutcome::Blocked && r.action_type == "os_inspect_ui_tree")
    );

    // Clipboard history (Win+V panel) is refused for find too.
    mock_act.set_foreground_window(Some(WindowIdentity {
        hwnd: 0x43,
        title: String::new(),
        class_name: "Windows.UI.Core.CoreWindow".into(),
        process_id: 2,
        process_name: "TextInputHost.exe".into(),
    }));
    let res = router
        .dispatch("os_find_elements", json!({"query": "pass"}))
        .unwrap();
    assert!(!res.success);
}

/// Q3-05 through MCP: the client cannot declare `is_password`, UIA decides.
#[test]
fn test_set_value_on_uia_password_field_is_blocked() {
    let (router, _, mock_act) = ComputerUseRouter::mock_with_policy(live());
    mock_act.set_password_element(ElementTarget::AutomationId("txt_pwd".into()));
    let res = router
        .dispatch(
            "os_set_element_value",
            json!({"automation_id": "txt_pwd", "value": "fake-pwd", "window": "Login"}),
        )
        .unwrap();
    assert_eq!(res.outcome, Some(ActionOutcome::Blocked));
    assert!(mock_act.set_value_calls.lock().unwrap().is_empty());

    // Under N-1 default empty write allowlist, non-allowlisted destinations require confirmation
    // (which DenyAllApprovals turns into Blocked).
    let denied_default = router
        .dispatch(
            "os_set_element_value",
            json!({"automation_id": "txt_user", "value": "nero", "window": "Login"}),
        )
        .unwrap();
    assert_eq!(denied_default.outcome, Some(ActionOutcome::Blocked));

    // When the destination process is explicitly allowlisted, normal fields execute while
    // UIA IsPassword fields remain hard-blocked.
    let (router, _, mock_act) =
        ComputerUseRouter::mock_with_policy(live().with_allowed_write_processes(&["login.exe"]));
    mock_act.set_simulated_window(
        WindowTarget::Title("Login".into()),
        orion_mcp_host::WindowIdentity {
            hwnd: 0x3333,
            title: "Login".into(),
            class_name: "LoginDialog".into(),
            process_id: 333,
            process_name: "login.exe".into(),
        },
    );
    mock_act.set_password_element(ElementTarget::AutomationId("txt_pwd".into()));

    let res = router
        .dispatch(
            "os_set_element_value",
            json!({"automation_id": "txt_pwd", "value": "fake-pwd", "window": "Login"}),
        )
        .unwrap();
    assert_eq!(res.outcome, Some(ActionOutcome::Blocked));

    let ok = router
        .dispatch(
            "os_set_element_value",
            json!({"automation_id": "txt_user", "value": "nero", "window": "Login"}),
        )
        .unwrap();
    assert_eq!(ok.outcome, Some(ActionOutcome::Executed));
    assert_eq!(
        mock_act.set_value_calls.lock().unwrap()[0].2,
        Some(WindowTarget::Hwnd(0x3333))
    );
}

/// Q3-10: policy errors (rate limit) are `isError` results, not -32603.
#[test]
fn test_rate_limit_is_a_tool_error() {
    let policy = ActionSafetyPolicy::with_dry_run(false).with_rate_limit(1);
    let (router, _, _) = ComputerUseRouter::mock_with_policy(policy);
    let _ = router.dispatch("os_list_windows", json!({})).unwrap();
    let res = router.dispatch("os_list_windows", json!({})).unwrap();
    assert!(!res.success);
    assert_eq!(res.outcome, Some(ActionOutcome::Blocked));
    assert!(res.message.contains("rate limit"));
}
