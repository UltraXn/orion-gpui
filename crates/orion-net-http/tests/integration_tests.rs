use orion_net_http::{
    HttpError, HttpGatewayClient, HudPoller, PollState, merge_hardware_telemetry,
};
use orion_protocol::{
    DesktopHudPayload, GpuTelemetry, MoodType, TelemetrySource, ToolExecutionStatus,
};
use std::net::SocketAddr;
use std::sync::Arc;
use std::sync::atomic::{AtomicUsize, Ordering};
use std::time::Duration;
use tokio::io::{AsyncReadExt, AsyncWriteExt};
use tokio::net::TcpListener;

/// Spawns a lightweight in-process HTTP mock server on an ephemeral port.
/// Returns (SocketAddr, shutdown_sender).
async fn spawn_mock_server<F>(handler: F) -> (SocketAddr, tokio::sync::oneshot::Sender<()>)
where
    F: Fn(String, String) -> (u16, String, String) + Send + Sync + 'static,
{
    let listener = TcpListener::bind("127.0.0.1:0").await.unwrap();
    let addr = listener.local_addr().unwrap();
    let (shutdown_tx, mut shutdown_rx) = tokio::sync::oneshot::channel::<()>();
    let handler = Arc::new(handler);

    tokio::spawn(async move {
        loop {
            tokio::select! {
                _ = &mut shutdown_rx => {
                    break;
                }
                accept_res = listener.accept() => {
                    let Ok((mut socket, _)) = accept_res else {
                        break;
                    };
                    let handler_clone = Arc::clone(&handler);

                    tokio::spawn(async move {
                        let mut buf = [0u8; 4096];
                        let n = match socket.read(&mut buf).await {
                            Ok(n) if n > 0 => n,
                            _ => return,
                        };
                        let request_str = String::from_utf8_lossy(&buf[..n]).to_string();

                        let mut lines = request_str.lines();
                        let req_line = lines.next().unwrap_or("");
                        let mut parts = req_line.split_whitespace();
                        let method = parts.next().unwrap_or("GET");
                        let path = parts.next().unwrap_or("/");

                        let (status_code, content_type, resp_body) = handler_clone(format!("{method} {path}"), request_str.clone());

                        let status_text = match status_code {
                            200 => "OK",
                            204 => "No Content",
                            401 => "Unauthorized",
                            403 => "Forbidden",
                            404 => "Not Found",
                            500 => "Internal Server Error",
                            _ => "Custom",
                        };

                        let response = format!(
                            "HTTP/1.1 {} {}\r\nContent-Type: {}\r\nContent-Length: {}\r\nConnection: close\r\n\r\n{}",
                            status_code,
                            status_text,
                            content_type,
                            resp_body.len(),
                            resp_body
                        );

                        let _ = socket.write_all(response.as_bytes()).await;
                        let _ = socket.flush().await;
                    });
                }
            }
        }
    });

    (addr, shutdown_tx)
}

/// Spawns a mock server that delays response to test client timeout handling.
async fn spawn_delayed_mock_server(
    delay: Duration,
) -> (SocketAddr, tokio::sync::oneshot::Sender<()>) {
    let listener = TcpListener::bind("127.0.0.1:0").await.unwrap();
    let addr = listener.local_addr().unwrap();
    let (shutdown_tx, mut shutdown_rx) = tokio::sync::oneshot::channel::<()>();

    tokio::spawn(async move {
        loop {
            tokio::select! {
                _ = &mut shutdown_rx => {
                    break;
                }
                accept_res = listener.accept() => {
                    let Ok((mut socket, _)) = accept_res else {
                        break;
                    };

                    tokio::spawn(async move {
                        let mut buf = [0u8; 1024];
                        let _ = socket.read(&mut buf).await;
                        tokio::time::sleep(delay).await;
                        let response = "HTTP/1.1 200 OK\r\nContent-Length: 0\r\nConnection: close\r\n\r\n";
                        let _ = socket.write_all(response.as_bytes()).await;
                        let _ = socket.flush().await;
                    });
                }
            }
        }
    });

    (addr, shutdown_tx)
}

#[test]
fn test_client_debug_redacts_auth_token() {
    let secret_token = "FAKE_ORION_KEY_12345";
    let client = HttpGatewayClient::new("http://127.0.0.1:5050", Some(secret_token.to_string()))
        .expect("Client creation");

    let debug_output = format!("{:?}", client);
    assert!(
        !debug_output.contains(secret_token),
        "Debug output MUST NOT leak raw secret tokens!"
    );
    assert!(
        debug_output.contains("***REDACTED***"),
        "Debug output must explicitly indicate redacted token"
    );
}

#[test]
fn test_poller_debug_redacts_auth_token() {
    let secret_token = "fake_poller_token_super_secret";
    let client = HttpGatewayClient::new("http://127.0.0.1:5050", Some(secret_token.to_string()))
        .expect("Client creation");
    let poller = HudPoller::new(client);

    let debug_output = format!("{:?}", poller);
    assert!(
        !debug_output.contains(secret_token),
        "Poller debug output MUST NOT leak raw secret tokens!"
    );
    assert!(debug_output.contains("***REDACTED***"));
}

#[tokio::test]
async fn test_fetch_desktop_hud_200_ok() {
    let (addr, _shutdown) = spawn_mock_server(|req_line, full_req| {
        if req_line.starts_with("GET /api/desktop/hud") {
            let req_lower = full_req.to_lowercase();
            if !req_lower.contains("authorization: bearer fake_secret_token_123") {
                return (
                    401,
                    "application/json".into(),
                    r#"{"error":"Unauthorized"}"#.into(),
                );
            }

            let json = serde_json::json!({
                "mood": {
                    "current_mood": "FOCUS",
                    "emoji": "⚡",
                    "energy": 0.95,
                    "patience": 0.88,
                    "sarcasm": 0.50,
                    "manual_override": false,
                    "last_interaction_ts": 1731456789.0
                },
                "hardware": {
                    "gpu": "NVIDIA GeForce RTX 3080 Ti",
                    "temperature_c": 64,
                    "power_draw_w": 185.5,
                    "power_limit_w": 350.0,
                    "psu_safe_cap_w": 270.0,
                    "utilization_pct": 42,
                    "vram_used_mb": 4096,
                    "vram_total_mb": 12288,
                    "power_cap_alert": false,
                    "timestamp": 1731456789.0
                },
                "recent_tools": [
                    {
                        "span_id": "sp-1",
                        "trace_id": "tr-1",
                        "parent_id": null,
                        "node": "Rigel",
                        "caller": "api",
                        "kind": "tool",
                        "name": "sirius_extract_page",
                        "status": "success",
                        "ts": "1731456780.0",
                        "duration_ms": 120.0,
                        "error_type": null,
                        "error_msg": null,
                        "attrs": {"url": "https://example.com"}
                    }
                ],
                "voice_gateway_connected": true,
                "timestamp": 1731456789.0
            });
            (200, "application/json".into(), json.to_string())
        } else {
            (404, "text/plain".into(), "Not found".into())
        }
    })
    .await;

    let client = HttpGatewayClient::new(
        format!("http://{}", addr),
        Some("fake_secret_token_123".into()),
    )
    .unwrap();

    let payload = client
        .fetch_desktop_hud()
        .await
        .expect("Fetch desktop HUD failed");

    assert_eq!(payload.mood.current_mood, MoodType::Focus);
    assert_eq!(payload.mood.emoji, "⚡");
    assert_eq!(payload.mood.energy, 0.95);
    assert!(payload.voice_gateway_connected);

    let hw = payload.hardware.expect("Hardware should be present");
    assert_eq!(hw.gpu_name, "NVIDIA GeForce RTX 3080 Ti");
    assert_eq!(hw.temperature_c, 64);
    assert!((hw.power_draw_w - 185.5).abs() < f32::EPSILON);
    assert_eq!(hw.psu_safe_cap_w, 270.0);
    assert!(!hw.power_cap_alert);

    assert_eq!(payload.recent_tools.len(), 1);
    assert_eq!(payload.recent_tools[0].name, "sirius_extract_page");
    assert_eq!(payload.recent_tools[0].id, "sp-1");
    assert_eq!(payload.recent_tools[0].status, ToolExecutionStatus::Success);
}

#[tokio::test]
async fn test_401_unauthorized_clean_error() {
    let (addr, _shutdown) = spawn_mock_server(|_req_line, _full_req| {
        (
            401,
            "application/json".into(),
            r#"{"error":"Unauthorized"}"#.into(),
        )
    })
    .await;

    let client =
        HttpGatewayClient::new(format!("http://{}", addr), Some("fake_wrong_token".into()))
            .unwrap();

    let err = client
        .fetch_desktop_hud()
        .await
        .expect_err("Should return 401 error");
    assert!(
        err.is_auth_error(),
        "401 must be recognized as an auth error"
    );
    match err {
        HttpError::Unauthorized => {}
        other => panic!("Expected HttpError::Unauthorized, got: {:?}", other),
    }
}

#[tokio::test]
async fn test_403_forbidden_clean_error() {
    let (addr, _shutdown) = spawn_mock_server(|_req_line, _full_req| {
        (
            403,
            "application/json".into(),
            r#"{"error":"Forbidden: insufficient permissions"}"#.into(),
        )
    })
    .await;

    let client = HttpGatewayClient::new(
        format!("http://{}", addr),
        Some("fake_forbidden_token".into()),
    )
    .unwrap();

    let err = client
        .fetch_desktop_hud()
        .await
        .expect_err("Should return 403 error");
    assert!(
        err.is_auth_error(),
        "403 must be recognized as an auth error"
    );
    match err {
        HttpError::Forbidden => {}
        other => panic!("Expected HttpError::Forbidden, got: {:?}", other),
    }
}

#[tokio::test]
async fn test_request_timeout() {
    let (addr, _shutdown) = spawn_delayed_mock_server(Duration::from_millis(300)).await;

    let client = HttpGatewayClient::new(
        format!("http://{}", addr),
        Some("fake_timeout_token".into()),
    )
    .unwrap()
    .with_timeout(Duration::from_millis(50));

    let err = client
        .fetch_desktop_hud()
        .await
        .expect_err("Should timeout");
    assert!(err.is_timeout(), "Error should be classified as timeout");
    assert!(
        err.is_network_error(),
        "Timeout must be classified as a network error"
    );
    match err {
        HttpError::Timeout(_) => {}
        other => panic!("Expected HttpError::Timeout, got: {:?}", other),
    }
}

#[tokio::test]
async fn test_broken_json_response() {
    let (addr, _shutdown) = spawn_mock_server(|_req_line, _full_req| {
        (
            200,
            "application/json".into(),
            r#"{"mood": {BROKEN_JSON_MALFORMED"#.into(),
        )
    })
    .await;

    let client =
        HttpGatewayClient::new(format!("http://{}", addr), Some("fake_json_token".into())).unwrap();

    let err = client
        .fetch_desktop_hud()
        .await
        .expect_err("Should fail to parse broken JSON");
    assert!(err.is_parse_error(), "Should be classified as parse error");
    match err {
        HttpError::Parse(_) => {}
        other => panic!("Expected HttpError::Parse, got: {:?}", other),
    }
}

#[tokio::test]
async fn test_fallback_to_status_and_health_on_404() {
    let (addr, _shutdown) = spawn_mock_server(|req_line, _full_req| {
        if req_line.starts_with("GET /api/desktop/hud") {
            (404, "text/plain".into(), "Not found".into())
        } else if req_line.starts_with("GET /api/status") {
            let json = serde_json::json!({
                "status": "ok",
                "bot_user": "Orion#0001",
                "connected_agents_ws": 2,
                "latest_agy_telemetry": {
                    "gpu": "NVIDIA GeForce RTX 3080 Ti",
                    "temperature_c": 58,
                    "power_draw_w": 95.0,
                    "psu_safe_cap_w": 270.0,
                    "utilization_pct": 12,
                    "vram_used_mb": 2048,
                    "vram_total_mb": 12288,
                    "power_cap_alert": false
                },
                "timestamp": 1731456900.0
            });
            (200, "application/json".into(), json.to_string())
        } else if req_line.starts_with("GET /api/health") {
            let json = serde_json::json!({
                "status": "ok",
                "bot_ready": true,
                "connected_agents_ws": 2,
                "timestamp": 1731456900.0
            });
            (200, "application/json".into(), json.to_string())
        } else {
            (404, "text/plain".into(), "Not found".into())
        }
    })
    .await;

    let client = HttpGatewayClient::new(
        format!("http://{}", addr),
        Some("fake_fallback_token".into()),
    )
    .unwrap();

    let payload = client
        .fetch_hud_with_fallback()
        .await
        .expect("Fallback should succeed");
    assert!(payload.voice_gateway_connected);
    let hw = payload
        .hardware
        .expect("Hardware should be synthesized from status");
    assert_eq!(hw.gpu_name, "NVIDIA GeForce RTX 3080 Ti");
    assert_eq!(hw.temperature_c, 58);
}

#[tokio::test]
async fn test_offline_fallback_resilience() {
    let client =
        HttpGatewayClient::new("http://127.0.0.1:59999", Some("fake_offline_token".into()))
            .unwrap();

    let err = client
        .fetch_desktop_hud()
        .await
        .expect_err("Should fail offline");
    assert!(
        err.is_network_error(),
        "Unreachable gateway must be recognized as network error"
    );
    match err {
        HttpError::Offline(_) | HttpError::Request(_) => {}
        other => panic!("Expected Offline or Request error, got: {:?}", other),
    }
}

#[test]
fn test_merge_hardware_telemetry_when_remote_lacks_gpu() {
    let mut payload = DesktopHudPayload::default();
    assert!(payload.hardware.is_none());

    let local_rtx = GpuTelemetry {
        gpu_name: "NVIDIA GeForce RTX 3080 Ti".to_string(),
        temperature_c: 67,
        power_draw_w: 220.0,
        power_limit_w: 350.0,
        psu_safe_cap_w: 270.0,
        utilization_pct: 75,
        vram_used_mb: 8192,
        vram_total_mb: 12288,
        power_cap_alert: false,
        status: Some("nominal".to_string()),
        source: TelemetrySource::Local,
        timestamp: 1731457000.0,
    };

    let merged = merge_hardware_telemetry(&mut payload, Some(&local_rtx));
    assert!(merged, "Should merge local GPU telemetry");

    let hw = payload.hardware.as_ref().unwrap();
    assert_eq!(hw.gpu_name, "NVIDIA GeForce RTX 3080 Ti");
    assert_eq!(hw.temperature_c, 67);
    assert_eq!(hw.source, TelemetrySource::Local);
}

#[test]
fn test_merge_hardware_telemetry_preserves_valid_remote() {
    let mut payload = DesktopHudPayload {
        hardware: Some(GpuTelemetry {
            gpu_name: "NVIDIA GeForce RTX 3080 Ti".to_string(),
            temperature_c: 72,
            power_draw_w: 265.0,
            power_limit_w: 350.0,
            psu_safe_cap_w: 270.0,
            utilization_pct: 88,
            vram_used_mb: 9500,
            vram_total_mb: 12288,
            power_cap_alert: false,
            status: Some("nominal".to_string()),
            source: TelemetrySource::Remote,
            timestamp: 1731457000.0,
        }),
        ..Default::default()
    };

    let local_rtx = GpuTelemetry {
        gpu_name: "Local RTX 3080 Ti".to_string(),
        temperature_c: 50,
        power_draw_w: 50.0,
        power_limit_w: 350.0,
        psu_safe_cap_w: 270.0,
        utilization_pct: 10,
        vram_used_mb: 1000,
        vram_total_mb: 12288,
        power_cap_alert: false,
        status: Some("nominal".to_string()),
        source: TelemetrySource::Local,
        timestamp: 1731457000.0,
    };

    let merged = merge_hardware_telemetry(&mut payload, Some(&local_rtx));
    assert!(!merged, "Should NOT overwrite valid remote GPU telemetry");

    let hw = payload.hardware.as_ref().unwrap();
    assert_eq!(hw.temperature_c, 72);
    assert_eq!(hw.source, TelemetrySource::Remote);
}

#[tokio::test]
async fn test_hud_poller_online_then_degraded() {
    let call_count = Arc::new(AtomicUsize::new(0));
    let count_clone = Arc::clone(&call_count);

    let (addr, _shutdown) = spawn_mock_server(move |_req_line, _full_req| {
        let count = count_clone.fetch_add(1, Ordering::SeqCst);
        if count == 0 {
            let json = serde_json::json!({
                "mood": {
                    "current_mood": "SARCASTIC",
                    "emoji": "😏",
                    "energy": 0.8,
                    "patience": 0.7,
                    "sarcasm": 0.9,
                    "manual_override": false,
                    "last_interaction_ts": 1731457100.0
                },
                "hardware": null,
                "recent_tools": [],
                "voice_gateway_connected": false,
                "timestamp": 1731457100.0
            });
            (200, "application/json".into(), json.to_string())
        } else {
            (500, "text/plain".into(), "Internal error".into())
        }
    })
    .await;

    let client =
        HttpGatewayClient::new(format!("http://{}", addr), Some("fake_poller_token".into()))
            .unwrap();
    let poller = HudPoller::new(client);

    // First poll -> Online
    let state1 = poller.poll_once().await;
    assert!(state1.is_online());
    assert_eq!(
        state1.payload().unwrap().mood.current_mood,
        MoodType::Sarcastic
    );

    // Second poll -> Degraded (retains previous state)
    let state2 = poller.poll_once().await;
    match state2 {
        PollState::Degraded { last_known, error } => {
            assert_eq!(last_known.mood.current_mood, MoodType::Sarcastic);
            assert!(error.contains("500"));
        }
        other => panic!("Expected Degraded state, got: {:?}", other),
    }
}

#[tokio::test]
async fn test_hud_poller_recovery_after_error_and_backoff() {
    let call_count = Arc::new(AtomicUsize::new(0));
    let count_clone = Arc::clone(&call_count);

    let (addr, _shutdown) = spawn_mock_server(move |_req_line, _full_req| {
        let count = count_clone.fetch_add(1, Ordering::SeqCst);
        if count < 2 {
            // First 2 calls fail
            (
                500,
                "text/plain".into(),
                "Server temporarily unavailable".into(),
            )
        } else {
            // Third call recovers with 200 OK
            let json = serde_json::json!({
                "mood": {
                    "current_mood": "CHILL",
                    "emoji": "☕",
                    "energy": 0.85,
                    "patience": 0.90,
                    "sarcasm": 0.70,
                    "manual_override": false,
                    "last_interaction_ts": 1731457200.0
                },
                "hardware": null,
                "recent_tools": [],
                "voice_gateway_connected": false,
                "timestamp": 1731457200.0
            });
            (200, "application/json".into(), json.to_string())
        }
    })
    .await;

    let base_interval = Duration::from_millis(100);
    let max_backoff = Duration::from_millis(1000);
    let client = HttpGatewayClient::new(
        format!("http://{}", addr),
        Some("fake_recovery_token".into()),
    )
    .unwrap();
    let poller = HudPoller::new(client)
        .with_interval(base_interval)
        .with_backoff(max_backoff, 2.0);

    assert_eq!(poller.consecutive_errors(), 0);
    assert_eq!(poller.current_interval(), base_interval);

    // Poll 1: Fails (first error)
    let state1 = poller.poll_once().await;
    assert!(!state1.is_online());
    assert_eq!(poller.consecutive_errors(), 1);
    assert!(
        poller.current_interval() > base_interval,
        "Interval must increase after error"
    );

    // Poll 2: Fails (second error -> backoff increases further)
    let state2 = poller.poll_once().await;
    assert!(!state2.is_online());
    assert_eq!(poller.consecutive_errors(), 2);
    assert!(poller.current_interval() >= Duration::from_millis(400));

    // Poll 3: Recovers to Online -> backoff resets!
    let state3 = poller.poll_once().await;
    assert!(state3.is_online(), "Poller must recover to Online");
    assert_eq!(
        poller.consecutive_errors(),
        0,
        "Errors counter must reset to 0 on recovery"
    );
    assert_eq!(
        poller.current_interval(),
        base_interval,
        "Interval must reset to base_interval on recovery"
    );
    assert_eq!(state3.payload().unwrap().mood.current_mood, MoodType::Chill);
}

#[tokio::test]
async fn test_hud_poller_callback_delivery() {
    let (addr, _shutdown) = spawn_mock_server(|_req_line, _full_req| {
        let json = serde_json::json!({
            "mood": {
                "current_mood": "CREATIVE",
                "emoji": "💡",
                "energy": 0.90,
                "patience": 0.92,
                "sarcasm": 0.60,
                "manual_override": false,
                "last_interaction_ts": 1731457300.0
            },
            "hardware": null,
            "recent_tools": [],
            "voice_gateway_connected": false,
            "timestamp": 1731457300.0
        });
        (200, "application/json".into(), json.to_string())
    })
    .await;

    let callback_received = Arc::new(tokio::sync::Mutex::new(None));
    let cb_clone = Arc::clone(&callback_received);

    let client = HttpGatewayClient::new(
        format!("http://{}", addr),
        Some("fake_callback_token".into()),
    )
    .unwrap();
    let poller = HudPoller::new(client).with_callback(move |state| {
        let mut guard = cb_clone.try_lock().expect("Lock callback state");
        *guard = Some(state.clone());
    });

    let state = poller.poll_once().await;
    assert!(state.is_online());

    let received = callback_received
        .lock()
        .await
        .take()
        .expect("Callback must be called");
    assert_eq!(
        received.payload().unwrap().mood.current_mood,
        MoodType::Creative
    );
}

#[tokio::test]
async fn test_hud_poller_spawn_in_background_thread() {
    let (addr, _shutdown) = spawn_mock_server(|_req_line, _full_req| {
        let json = serde_json::json!({
            "mood": {
                "current_mood": "SUPPORT",
                "emoji": "🧭",
                "energy": 0.88,
                "patience": 0.95,
                "sarcasm": 0.40,
                "manual_override": false,
                "last_interaction_ts": 1731457400.0
            },
            "hardware": null,
            "recent_tools": [],
            "voice_gateway_connected": false,
            "timestamp": 1731457400.0
        });
        (200, "application/json".into(), json.to_string())
    })
    .await;

    let client =
        HttpGatewayClient::new(format!("http://{}", addr), Some("fake_thread_token".into()))
            .unwrap();
    let poller = HudPoller::new(client).with_interval(Duration::from_millis(50));
    let rx = poller.subscribe();

    let (shutdown_tx, shutdown_rx) = tokio::sync::watch::channel(false);
    let thread_handle = poller
        .spawn_in_background_thread(shutdown_rx)
        .expect("Spawn background thread");

    // Wait until background poller pushes Online state (hasta 5 s: hilo con runtime propio)
    let mut got_online = false;
    for _ in 0..200 {
        if rx.borrow().is_online() {
            got_online = true;
            break;
        }
        tokio::time::sleep(Duration::from_millis(25)).await;
    }
    assert!(got_online, "Background poller should publish Online state");

    // Shutdown gracefully
    let _ = shutdown_tx.send(true);
    let join_res = thread_handle.join();
    assert!(
        join_res.is_ok(),
        "Background thread should terminate cleanly"
    );
}

#[tokio::test]
async fn test_telemetry_ingest() {
    let (addr, _shutdown) = spawn_mock_server(|req_line, full_req| {
        if req_line.starts_with("POST /api/telemetry/ingest") {
            assert!(full_req.contains("\"spans\""));
            (
                200,
                "application/json".into(),
                r#"{"received": 2, "inserted": 2}"#.into(),
            )
        } else {
            (404, "text/plain".into(), "Not found".into())
        }
    })
    .await;

    let client =
        HttpGatewayClient::new(format!("http://{}", addr), Some("fake_ingest_token".into()))
            .unwrap();

    let spans = vec![
        serde_json::json!({"span_id": "s1", "name": "tool_1"}),
        serde_json::json!({"span_id": "s2", "name": "tool_2"}),
    ];

    let resp = client
        .ingest_telemetry(&spans, Some("Rigel"))
        .await
        .expect("Ingest should succeed");
    assert_eq!(resp.received, 2);
    assert_eq!(resp.inserted, 2);
}

#[tokio::test]
async fn test_manual_mood_override() {
    let (addr, _shutdown) = spawn_mock_server(|req_line, full_req| {
        if req_line.starts_with("POST /api/desktop/mood") {
            assert!(full_req.contains("\"mood\":\"SENTINEL\""));
            (200, "application/json".into(), r#"{"status":"ok"}"#.into())
        } else {
            (404, "text/plain".into(), "Not found".into())
        }
    })
    .await;

    let client =
        HttpGatewayClient::new(format!("http://{}", addr), Some("fake_mood_token".into())).unwrap();

    let success = client
        .set_manual_mood_override(MoodType::Sentinel, Some(0.99), Some(0.95))
        .await
        .expect("Manual mood override call");

    assert!(success);
}

// ---------------------------------------------------------------------------
// FIX-2 (QA-2): cancelación del poller, backoff y Debug sin secretos.
// ---------------------------------------------------------------------------

/// Q2-19: el shutdown debe interrumpir un poll en curso (aquí el servidor acepta y
/// nunca responde, así que el poll tardaría el timeout HTTP completo de 3 s).
#[tokio::test]
async fn test_poller_shutdown_interrupts_in_flight_poll() {
    let listener = TcpListener::bind("127.0.0.1:0").await.unwrap();
    let addr = listener.local_addr().unwrap();
    tokio::spawn(async move {
        let mut held = Vec::new();
        while let Ok((socket, _)) = listener.accept().await {
            held.push(socket); // nunca responde
        }
    });

    let client =
        HttpGatewayClient::new(format!("http://{addr}"), Some("fake_hang_token".into())).unwrap();
    let poller = HudPoller::new(client);
    let (shutdown_tx, shutdown_rx) = tokio::sync::watch::channel(false);
    let task = poller.spawn_loop(shutdown_rx);

    tokio::time::sleep(Duration::from_millis(100)).await;
    let t0 = tokio::time::Instant::now();
    let _ = shutdown_tx.send(true);
    tokio::time::timeout(Duration::from_secs(2), task)
        .await
        .expect("el shutdown esperó al poll en curso")
        .unwrap();
    assert!(t0.elapsed() < Duration::from_secs(1), "{:?}", t0.elapsed());
}

/// Q2-19: `with_interval` después de `with_backoff` no puede hacer que el backoff
/// acorte el intervalo base.
#[test]
fn test_backoff_never_shortens_poll_interval() {
    let client = HttpGatewayClient::new("http://127.0.0.1:9", None).unwrap();
    let poller = HudPoller::new(client)
        .with_backoff(Duration::from_secs(1), 2.0)
        .with_interval(Duration::from_secs(5));
    // Sin errores: intervalo base. Con errores el backoff solo puede alargarlo.
    assert_eq!(poller.current_interval(), Duration::from_secs(5));
    assert!(poller.max_backoff() >= poller.poll_interval());
}

/// Q2-23: `Debug` no debe filtrar credenciales embebidas en `base_url`.
#[test]
fn test_client_debug_redacts_base_url_credentials() {
    let client = HttpGatewayClient::new(
        "http://user:fake_url_password@127.0.0.1:9/?token=fake_url_token",
        None,
    )
    .unwrap();
    let debug = format!("{client:?}");
    assert!(!debug.contains("fake_url_token"), "{debug}");
    assert!(!debug.contains("fake_url_password"), "{debug}");
}
