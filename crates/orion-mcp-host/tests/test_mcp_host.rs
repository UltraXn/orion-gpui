use serde_json::json;
use std::sync::Arc;
use tokio::io::{AsyncBufReadExt, AsyncWriteExt, BufReader};

use orion_mcp_host::{
    ActionOutcome, ActionSafetyPolicy, ApprovalDecision, ApprovalProvider, ApprovalRequest,
    ComputerUseRouter, JsonRpcResponse, UiElementNode, WindowInfo, serve_stdio,
};
use orion_os_actions::MockOsActionBackend;

struct ApproveAll;
impl ApprovalProvider for ApproveAll {
    fn request_approval(&self, _r: &ApprovalRequest) -> ApprovalDecision {
        ApprovalDecision::Approved
    }
}

/// Helper to spin up a mock server communicating over a memory duplex pair.
fn setup_mock_server(
    policy: Option<ActionSafetyPolicy>,
) -> (
    tokio::io::DuplexStream, // client write / server read
    tokio::io::DuplexStream, // server write / client read
    Arc<ComputerUseRouter>,
) {
    let (w, r, router, _) = setup_mock_server_full(policy, None);
    (w, r, router)
}

fn setup_mock_server_full(
    policy: Option<ActionSafetyPolicy>,
    approvals: Option<Arc<dyn ApprovalProvider>>,
) -> (
    tokio::io::DuplexStream,
    tokio::io::DuplexStream,
    Arc<ComputerUseRouter>,
    Arc<MockOsActionBackend>,
) {
    let policy = policy.unwrap_or_else(|| ActionSafetyPolicy::default().without_rate_limit());
    let (router, mock_uia, mock_act) = ComputerUseRouter::mock_with_policy(policy);
    let router = match approvals {
        Some(a) => router.with_approval_provider(a),
        None => router,
    };

    // Populate mock windows and tree
    mock_uia.set_windows(vec![
        WindowInfo {
            hwnd: 0x1234,
            title: "Notepad - TestDocument.txt".to_string(),
            process_id: 4321,
            class_name: "Notepad".to_string(),
            is_foreground: true,
            rect: None,
        },
        WindowInfo {
            hwnd: 0x5678,
            title: "Calculator".to_string(),
            process_id: 8765,
            class_name: "ApplicationFrameWindow".to_string(),
            is_foreground: false,
            rect: None,
        },
    ]);

    let mut root = UiElementNode::new("root_win", "Calculator", "Window");
    root.children
        .push(UiElementNode::new("btn_one", "One", "Button"));
    root.children
        .push(UiElementNode::new("btn_two", "Two", "Button"));
    mock_uia.set_foreground_tree(Some(root));
    mock_act.set_foreground_window(Some(orion_mcp_host::WindowIdentity {
        hwnd: 0x1234,
        title: "Notepad - TestDocument.txt".to_string(),
        class_name: "Notepad".to_string(),
        process_id: 4321,
        process_name: "notepad.exe".to_string(),
    }));

    let router_arc = Arc::new(router);
    let (client_write, server_read) = tokio::io::duplex(8192);
    let (server_write, client_read) = tokio::io::duplex(8192);

    let r_clone = router_arc.clone();
    tokio::spawn(async move {
        let reader = BufReader::new(server_read);
        let _ = serve_stdio(r_clone, reader, server_write).await;
    });

    (client_write, client_read, router_arc, mock_act)
}

/// Send request and read single response line.
async fn send_request(
    client_write: &mut tokio::io::DuplexStream,
    client_read_buf: &mut BufReader<tokio::io::DuplexStream>,
    req_json: serde_json::Value,
) -> JsonRpcResponse {
    let req_str = serde_json::to_string(&req_json).unwrap();
    client_write
        .write_all(format!("{}\n", req_str).as_bytes())
        .await
        .unwrap();
    client_write.flush().await.unwrap();

    let mut line = String::new();
    client_read_buf.read_line(&mut line).await.unwrap();
    serde_json::from_str(&line).unwrap()
}

#[tokio::test]
async fn test_mcp_initialize_and_ping() {
    let (mut client_write, client_read, _) = setup_mock_server(None);
    let mut reader = BufReader::new(client_read);

    // 1. initialize
    let init_req = json!({
        "jsonrpc": "2.0",
        "id": 1,
        "method": "initialize",
        "params": {
            "protocolVersion": "2024-11-05",
            "capabilities": {},
            "clientInfo": {
                "name": "test-client",
                "version": "1.0.0"
            }
        }
    });

    let resp = send_request(&mut client_write, &mut reader, init_req).await;
    assert_eq!(resp.jsonrpc, "2.0");
    assert!(resp.error.is_none());
    let res = resp.result.unwrap();
    assert_eq!(res["protocolVersion"], "2024-11-05");
    assert_eq!(res["serverInfo"]["name"], "orion-mcp-host");

    // 2. notifications/initialized (no response expected)
    let notif = json!({
        "jsonrpc": "2.0",
        "method": "notifications/initialized"
    });
    let notif_str = serde_json::to_string(&notif).unwrap();
    client_write
        .write_all(format!("{}\n", notif_str).as_bytes())
        .await
        .unwrap();
    client_write.flush().await.unwrap();

    // 3. ping
    let ping_req = json!({
        "jsonrpc": "2.0",
        "id": 2,
        "method": "ping"
    });
    let ping_resp = send_request(&mut client_write, &mut reader, ping_req).await;
    assert!(ping_resp.error.is_none());
    assert_eq!(ping_resp.result.unwrap(), json!({}));
}

#[tokio::test]
async fn test_mcp_tools_list_schema_completeness() {
    let (mut client_write, client_read, _) = setup_mock_server(None);
    let mut reader = BufReader::new(client_read);

    let req = json!({
        "jsonrpc": "2.0",
        "id": 10,
        "method": "tools/list"
    });

    let resp = send_request(&mut client_write, &mut reader, req).await;
    assert!(resp.error.is_none());
    let result = resp.result.unwrap();
    let tools = result["tools"].as_array().expect("tools must be array");
    assert_eq!(tools.len(), 7, "Must declare all 7 computer-use tools");

    let tool_names: Vec<&str> = tools.iter().map(|t| t["name"].as_str().unwrap()).collect();
    assert!(tool_names.contains(&"os_list_windows"));
    assert!(tool_names.contains(&"os_inspect_ui_tree"));
    assert!(tool_names.contains(&"os_find_elements"));
    assert!(tool_names.contains(&"os_focus_window"));
    assert!(tool_names.contains(&"os_invoke_element"));
    assert!(tool_names.contains(&"os_set_element_value"));
    assert!(tool_names.contains(&"os_send_hotkey"));

    // Verify properties of os_find_elements schema
    let find_tool = tools
        .iter()
        .find(|t| t["name"] == "os_find_elements")
        .expect("os_find_elements tool must exist");
    assert_eq!(find_tool["inputSchema"]["type"], "object");
    assert!(
        find_tool["inputSchema"]["required"]
            .as_array()
            .unwrap()
            .contains(&json!("query"))
    );

    // Verify properties of os_send_hotkey schema
    let hotkey_tool = tools
        .iter()
        .find(|t| t["name"] == "os_send_hotkey")
        .expect("os_send_hotkey tool must exist");
    assert_eq!(hotkey_tool["inputSchema"]["type"], "object");
    assert!(
        hotkey_tool["inputSchema"]["required"]
            .as_array()
            .unwrap()
            .contains(&json!("keys"))
    );
}

#[tokio::test]
async fn test_mcp_tools_call_routing_dry_run() {
    let (mut client_write, client_read, _) = setup_mock_server(None);
    let mut reader = BufReader::new(client_read);

    // 1. Call os_list_windows
    let list_req = json!({
        "jsonrpc": "2.0",
        "id": 20,
        "method": "tools/call",
        "params": {
            "name": "os_list_windows",
            "arguments": {}
        }
    });
    let list_resp = send_request(&mut client_write, &mut reader, list_req).await;
    assert!(list_resp.error.is_none());
    let list_res = list_resp.result.unwrap();
    assert_eq!(list_res["isError"], false);
    assert_eq!(
        list_res["content"][0]["text"],
        "Retrieved 2 top-level windows"
    );
    assert!(list_res["data"].as_array().unwrap().len() == 2);

    // 2. Call os_inspect_ui_tree
    let tree_req = json!({
        "jsonrpc": "2.0",
        "id": 21,
        "method": "tools/call",
        "params": {
            "name": "os_inspect_ui_tree",
            "arguments": {
                "max_depth": 3,
                "max_nodes": 50
            }
        }
    });
    let tree_resp = send_request(&mut client_write, &mut reader, tree_req).await;
    assert!(tree_resp.error.is_none());
    let tree_res = tree_resp.result.unwrap();
    assert_eq!(tree_res["isError"], false);
    assert!(
        tree_res["content"][0]["text"]
            .as_str()
            .unwrap()
            .contains("Inspected UI tree: 3 nodes")
    );

    // 3. Call os_focus_window (default policy has dry_run = true)
    let focus_req = json!({
        "jsonrpc": "2.0",
        "id": 22,
        "method": "tools/call",
        "params": {
            "name": "os_focus_window",
            "arguments": {
                "title": "Calculator"
            }
        }
    });
    let focus_resp = send_request(&mut client_write, &mut reader, focus_req).await;
    assert!(focus_resp.error.is_none());
    let focus_res = focus_resp.result.unwrap();
    assert_eq!(focus_res["outcome"], "simulated_dry_run");
    assert!(
        focus_res["content"][0]["text"]
            .as_str()
            .unwrap()
            .contains("DryRun: would execute")
    );
}

/// Q3-01: the MCP client (the LLM) can never approve its own dangerous action.
/// Before the fix this test re-sent the returned token and got `outcome: "executed"`.
#[tokio::test]
async fn test_mcp_tools_call_blocked_hotkey_safety() {
    let policy = ActionSafetyPolicy::with_dry_run(false).without_rate_limit();
    let (mut client_write, client_read, router, mock_act) =
        setup_mock_server_full(Some(policy), None);
    let mut reader = BufReader::new(client_read);

    // 1. Dangerous Alt+F4: denied (no human approval channel), and no token is leaked.
    let blocked_req = json!({
        "jsonrpc": "2.0",
        "id": 30,
        "method": "tools/call",
        "params": {
            "name": "os_send_hotkey",
            "arguments": { "keys": ["Alt", "F4"] }
        }
    });
    let resp = send_request(&mut client_write, &mut reader, blocked_req).await;
    assert!(
        resp.error.is_none(),
        "policy denials are tool results, not protocol errors"
    );
    let res = resp.result.unwrap();
    assert_eq!(res["isError"], true);
    assert_eq!(res["outcome"], "blocked");
    assert!(
        res.get("confirmation_token").is_none(),
        "token leaked: {res}"
    );
    assert!(!res.to_string().contains("CONFIRM-"), "token leaked: {res}");
    assert!(
        res["content"][0]["text"]
            .as_str()
            .unwrap()
            .contains("Human approval required")
    );

    // 2. Any client-supplied token is rejected as an invalid parameter.
    let pending = router.executor().pending_confirmations();
    assert!(pending.is_empty(), "denied confirmations must be discarded");
    for forged in [
        "CONFIRM-send_hotkey-00000001",
        "CONFIRM-00000000000000000000000000000000",
    ] {
        let confirmed_req = json!({
            "jsonrpc": "2.0",
            "id": 31,
            "method": "tools/call",
            "params": {
                "name": "os_send_hotkey",
                "arguments": { "keys": ["Alt", "F4"], "confirmation_token": forged }
            }
        });
        let conf_resp = send_request(&mut client_write, &mut reader, confirmed_req).await;
        assert_eq!(conf_resp.error.expect("must be rejected").code, -32602);
    }
    assert!(mock_act.send_hotkey_calls.lock().unwrap().is_empty());
    assert!(
        router
            .executor()
            .audit_records()
            .iter()
            .all(|r| r.outcome != orion_os_actions::AuditOutcome::Executed)
    );
}

/// Q3-01: with a human approval channel the same action executes, still without a token.
#[tokio::test]
async fn test_mcp_dangerous_action_with_human_approval() {
    let policy = ActionSafetyPolicy::with_dry_run(false).without_rate_limit();
    let (mut client_write, client_read, _, mock_act) =
        setup_mock_server_full(Some(policy), Some(Arc::new(ApproveAll)));
    let mut reader = BufReader::new(client_read);
    let req = json!({
        "jsonrpc": "2.0",
        "id": 32,
        "method": "tools/call",
        "params": { "name": "os_send_hotkey", "arguments": { "keys": ["Alt", "F4"] } }
    });
    let res = send_request(&mut client_write, &mut reader, req)
        .await
        .result
        .unwrap();
    assert_eq!(res["outcome"], "executed");
    assert_eq!(res["isError"], false);
    assert!(!res.to_string().contains("CONFIRM-"));
    assert_eq!(mock_act.send_hotkey_calls.lock().unwrap().len(), 1);
}

#[tokio::test]
async fn test_mcp_tools_call_unknown_tool_and_invalid_params() {
    let (mut client_write, client_read, _) = setup_mock_server(None);
    let mut reader = BufReader::new(client_read);

    // 1. Unknown tool -> JSON-RPC -32601
    let unknown_tool_req = json!({
        "jsonrpc": "2.0",
        "id": 40,
        "method": "tools/call",
        "params": {
            "name": "os_delete_production_db",
            "arguments": {}
        }
    });

    let resp = send_request(&mut client_write, &mut reader, unknown_tool_req).await;
    assert!(resp.result.is_none());
    let err = resp.error.expect("Unknown tool must return an error");
    assert_eq!(
        err.code, -32601,
        "Unknown tool must return JSON-RPC error code -32601"
    );
    assert!(err.message.contains("os_delete_production_db"));

    // 2. Invalid params for os_set_element_value (missing 'value') -> JSON-RPC -32602
    let invalid_param_req = json!({
        "jsonrpc": "2.0",
        "id": 41,
        "method": "tools/call",
        "params": {
            "name": "os_set_element_value",
            "arguments": {
                "name": "InputBox"
                // missing "value"
            }
        }
    });

    let resp2 = send_request(&mut client_write, &mut reader, invalid_param_req).await;
    assert!(resp2.result.is_none());
    let err2 = resp2.error.expect("Missing param must return error");
    assert_eq!(
        err2.code, -32602,
        "Invalid params must return JSON-RPC error code -32602"
    );

    // 3. Invalid params for os_send_hotkey (empty keys array) -> JSON-RPC -32602
    let empty_keys_req = json!({
        "jsonrpc": "2.0",
        "id": 42,
        "method": "tools/call",
        "params": {
            "name": "os_send_hotkey",
            "arguments": {
                "keys": []
            }
        }
    });

    let resp3 = send_request(&mut client_write, &mut reader, empty_keys_req).await;
    assert_eq!(resp3.error.unwrap().code, -32602);

    // 4. Unknown JSON-RPC method -> -32601
    let unknown_method_req = json!({
        "jsonrpc": "2.0",
        "id": 43,
        "method": "unsupported_method",
        "params": {}
    });
    let resp4 = send_request(&mut client_write, &mut reader, unknown_method_req).await;
    assert_eq!(resp4.error.unwrap().code, -32601);

    // 5. Malformed JSON -> -32700
    client_write
        .write_all(b"{ invalid json string\n")
        .await
        .unwrap();
    client_write.flush().await.unwrap();
    let mut line = String::new();
    reader.read_line(&mut line).await.unwrap();
    let resp5: JsonRpcResponse = serde_json::from_str(&line).unwrap();
    assert_eq!(resp5.error.unwrap().code, -32700);

    // 6. Invalid Request (non-object) -> -32600
    client_write.write_all(b"[1, 2, 3]\n").await.unwrap();
    client_write.flush().await.unwrap();
    let mut line2 = String::new();
    reader.read_line(&mut line2).await.unwrap();
    let resp6: JsonRpcResponse = serde_json::from_str(&line2).unwrap();
    assert_eq!(resp6.error.unwrap().code, -32600);

    // 7. Invalid Request (unsupported JSON-RPC version) -> -32600
    let invalid_version_req = json!({
        "jsonrpc": "1.0",
        "id": 44,
        "method": "ping"
    });
    let resp7 = send_request(&mut client_write, &mut reader, invalid_version_req).await;
    let err7 = resp7.error.expect("Version 1.0 must return -32600");
    assert_eq!(err7.code, -32600);
    assert_eq!(resp7.id, Some(orion_mcp_host::RpcId::Number(44)));
}

#[tokio::test]
async fn test_mcp_find_elements_tool() {
    let (mut client_write, client_read, _) = setup_mock_server(None);
    let mut reader = BufReader::new(client_read);

    // 1. Successful find by query
    let find_req = json!({
        "jsonrpc": "2.0",
        "id": 50,
        "method": "tools/call",
        "params": {
            "name": "os_find_elements",
            "arguments": {
                "query": "One"
            }
        }
    });

    let resp = send_request(&mut client_write, &mut reader, find_req).await;
    assert!(resp.error.is_none());
    let res = resp.result.unwrap();
    assert_eq!(res["isError"], false);
    assert!(
        res["content"][0]["text"]
            .as_str()
            .unwrap()
            .contains("Found 1 matching")
    );
    let data = res["data"].as_array().expect("data must be array");
    assert_eq!(data.len(), 1);
    assert_eq!(data[0]["name"], "One");
    assert_eq!(data[0]["control_type"], "Button");

    // 2. Filtered find by control type
    let find_btn_req = json!({
        "jsonrpc": "2.0",
        "id": 51,
        "method": "tools/call",
        "params": {
            "name": "os_find_elements",
            "arguments": {
                "query": "Two",
                "control_type": "Button"
            }
        }
    });
    let resp_btn = send_request(&mut client_write, &mut reader, find_btn_req).await;
    assert!(resp_btn.error.is_none());
    let res_btn = resp_btn.result.unwrap();
    assert_eq!(res_btn["data"].as_array().unwrap().len(), 1);

    // 3. Missing 'query' -> -32602
    let missing_query_req = json!({
        "jsonrpc": "2.0",
        "id": 52,
        "method": "tools/call",
        "params": {
            "name": "os_find_elements",
            "arguments": {
                "control_type": "Button"
            }
        }
    });
    let resp_err = send_request(&mut client_write, &mut reader, missing_query_req).await;
    assert_eq!(resp_err.error.unwrap().code, -32602);
}

#[tokio::test]
async fn test_in_process_router_dispatch() {
    let (router, mock_uia, mock_act) = ComputerUseRouter::mock();
    mock_uia.set_windows(vec![WindowInfo {
        hwnd: 999,
        title: "Editor".to_string(),
        process_id: 111,
        class_name: "EditorClass".to_string(),
        is_foreground: true,
        rect: None,
    }]);
    mock_act.set_foreground_window(Some(orion_mcp_host::WindowIdentity {
        hwnd: 999,
        title: "Editor".to_string(),
        class_name: "EditorClass".to_string(),
        process_id: 111,
        process_name: "editor.exe".to_string(),
    }));

    // Dispatch directly as voice_gateway / HUD would:
    let res = router.dispatch("os_list_windows", json!({})).unwrap();
    assert!(res.success);
    assert_eq!(res.outcome, Some(ActionOutcome::Executed));
    assert!(res.data.is_some());

    // Dispatch dangerous chord with dry_run = false
    router.executor().set_dry_run(false);
    let blocked = router
        .dispatch(
            "os_send_hotkey",
            json!({
                "keys": ["Win", "R"]
            }),
        )
        .unwrap();

    assert!(!blocked.success);
    assert_eq!(blocked.outcome, Some(ActionOutcome::Blocked));
    assert!(
        !serde_json::to_string(&blocked)
            .unwrap()
            .contains("CONFIRM-")
    );

    // Dispatch find elements in-process
    let mut tree = UiElementNode::new("editor_win", "Editor", "Window");
    tree.children
        .push(UiElementNode::new("save_btn", "Save File", "Button"));
    mock_uia.set_foreground_tree(Some(tree));

    let find_res = router
        .dispatch("os_find_elements", json!({ "query": "Save" }))
        .unwrap();
    assert!(find_res.success);
    assert_eq!(find_res.outcome, Some(ActionOutcome::Executed));
    assert!(find_res.message.contains("Found 1 matching"));
}

#[test]
fn r2_4_mcp_host_allow_write_process_args() {
    let parsed_space = orion_mcp_host::parse_mcp_host_args(["--allow-write-process", "X"]).unwrap();
    assert_eq!(parsed_space.allow_write_processes, vec!["x".to_string()]);

    let parsed_eq = orion_mcp_host::parse_mcp_host_args(["--allow-write-process=X"]).unwrap();
    assert_eq!(parsed_eq.allow_write_processes, vec!["x".to_string()]);

    let parsed_multi = orion_mcp_host::parse_mcp_host_args([
        "--mock",
        "--allow-write-process",
        "Notepad.exe",
        "--allow-write-process=Code.exe,notepad.exe",
    ])
    .unwrap();
    assert!(parsed_multi.mock);
    assert_eq!(
        parsed_multi.allow_write_processes,
        vec!["notepad.exe".to_string(), "code.exe".to_string()]
    );

    assert!(orion_mcp_host::parse_mcp_host_args(["--allow-write-process"]).is_err());
    assert!(orion_mcp_host::parse_mcp_host_args(["--allow-write-process="]).is_err());
    assert!(orion_mcp_host::parse_mcp_host_args(["--allow-write-process", "--mock"]).is_err());
}

#[test]
fn c5_8_mcp_host_args_fail_closed_and_dedup() {
    let empty = orion_mcp_host::parse_mcp_host_args::<[&str; 0], &str>([]).unwrap();
    assert!(!empty.mock);
    assert!(!empty.allow_write_processes_set);
    assert!(empty.allow_write_processes.is_empty());

    let merged = orion_mcp_host::parse_mcp_host_args([
        "--allow-write-process=Foo.exe,BAR.exe",
        "--allow-write-process",
        "bar.exe, baz.exe",
    ])
    .unwrap();
    assert!(merged.allow_write_processes_set);
    assert_eq!(
        merged.allow_write_processes,
        vec![
            "foo.exe".to_string(),
            "bar.exe".to_string(),
            "baz.exe".to_string()
        ]
    );

    assert!(orion_mcp_host::parse_mcp_host_args(["--allow-write-process", " , "]).is_err());
    assert!(orion_mcp_host::parse_mcp_host_args(["--allow-write-process= , "]).is_err());
    assert!(orion_mcp_host::parse_mcp_host_args(["--unknown-flag"]).is_err());
    assert!(orion_mcp_host::parse_mcp_host_args(["positional"]).is_err());
}
