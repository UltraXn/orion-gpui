#![allow(clippy::result_large_err)]

use std::sync::Arc;
use std::sync::atomic::{AtomicUsize, Ordering};
use std::time::Duration;

use futures_util::{SinkExt, StreamExt};
use serde_json::json;
use tokio::net::TcpListener;
use tokio_tungstenite::tungstenite::protocol::CloseFrame;
use tokio_tungstenite::tungstenite::protocol::Message;
use tokio_tungstenite::tungstenite::protocol::frame::coding::CloseCode;

use orion_net_ws::{
    ConnectionStatus, OrionWsClient, OrionWsConfig, VoiceServerEvent, WsClientError, apply_jitter,
    mask_raw_token, sanitize_url_for_logging,
};

#[tokio::test]
async fn test_config_redaction_and_url_sanitization() {
    let config = OrionWsConfig {
        url: "ws://127.0.0.1:8765/ws/voice?token=fake_super_secret_token_123".to_string(),
        auth_token: Some("fake_super_secret_token_123".to_string()),
        ..Default::default()
    };

    let debug_str = format!("{config:?}");
    assert!(debug_str.contains("[REDACTED]"));
    assert!(!debug_str.contains("fake_super_secret_token_123"));

    let sanitized =
        sanitize_url_for_logging("ws://127.0.0.1:8765/ws/voice?token=fake_abc123xyz&foo=bar");
    assert!(!sanitized.contains("fake_abc123xyz"));
    assert!(sanitized.contains("token=%5BREDACTED%5D") || sanitized.contains("token=[REDACTED]"));
    assert!(sanitized.contains("foo=bar"));

    // Raw string masking
    let raw_log =
        "Error connecting to ws://host/ws?token=fake_raw_123&other=456 with Bearer fake_bearer_raw";
    let masked = mask_raw_token(raw_log);
    assert!(!masked.contains("fake_raw_123"));
    assert!(!masked.contains("fake_bearer_raw"));
    assert!(masked.contains("[REDACTED]"));

    // Jitter function range verification (+/- 20%)
    let base = Duration::from_millis(100);
    for _ in 0..20 {
        let jittered = apply_jitter(base);
        assert!(jittered >= Duration::from_millis(80));
        assert!(jittered <= Duration::from_millis(121));
    }
}

#[tokio::test]
async fn test_bearer_auth_rejection_and_acceptance() {
    let listener = TcpListener::bind("127.0.0.1:0").await.unwrap();
    let port = listener.local_addr().unwrap().port();
    let valid_token = "fake_bearer_valid_2026";

    // Background mock gateway
    tokio::spawn(async move {
        while let Ok((stream, _)) = listener.accept().await {
            let mut captured_auth: Option<String> = None;
            let ws_res = tokio_tungstenite::accept_hdr_async(
                stream,
                |req: &tokio_tungstenite::tungstenite::handshake::server::Request, resp| {
                    if let Some(s) = req
                        .headers()
                        .get("Authorization")
                        .and_then(|h| h.to_str().ok())
                    {
                        captured_auth = Some(s.to_string());
                    }
                    Ok(resp)
                },
            )
            .await;

            if let Ok(mut ws) = ws_res {
                let expected = format!("Bearer {valid_token}");
                if captured_auth.as_deref() == Some(&expected) {
                    let status = json!({
                        "type": "status",
                        "state": "connected",
                        "model": "gemini-3.8-live",
                        "voice": "Fenrir",
                        "sample_rate_in": 16000,
                        "sample_rate_out": 24000
                    });
                    let _ = ws.send(Message::Text(status.to_string().into())).await;
                } else {
                    // Reject unauthorized with 4001 exactly like voice_gateway.py
                    let _ = ws
                        .send(Message::Close(Some(CloseFrame {
                            code: CloseCode::from(4001),
                            reason: "Unauthorized".into(),
                        })))
                        .await;
                }
            }
        }
    });

    // 1. Test failure with invalid token
    let bad_config = OrionWsConfig {
        url: format!("ws://127.0.0.1:{port}/ws/voice"),
        auth_token: Some("fake_bearer_invalid_token".to_string()),
        initial_backoff: Duration::from_millis(50),
        max_backoff: Duration::from_millis(100),
        ..Default::default()
    };

    let bad_client = OrionWsClient::start(bad_config);
    let handle = bad_client.handle();
    let mut status_rx = handle.subscribe_status();

    let mut failed = false;
    for _ in 0..50 {
        if matches!(handle.status(), ConnectionStatus::Failed { .. }) {
            failed = true;
            break;
        }
        tokio::select! {
            _ = status_rx.changed() => {},
            _ = tokio::time::sleep(Duration::from_millis(20)) => {},
        }
    }
    assert!(failed, "Expected bad auth client to enter Failed status");
    bad_client.shutdown().await.unwrap();

    // 2. Test success with correct token
    let good_config = OrionWsConfig {
        url: format!("ws://127.0.0.1:{port}/ws/voice"),
        auth_token: Some(valid_token.to_string()),
        initial_backoff: Duration::from_millis(50),
        max_backoff: Duration::from_millis(100),
        ..Default::default()
    };

    let good_client = OrionWsClient::start(good_config);
    let good_handle = good_client.handle();
    let mut good_status_rx = good_handle.subscribe_status();

    let mut connected = false;
    for _ in 0..50 {
        if good_handle.status().is_connected() {
            connected = true;
            break;
        }
        tokio::select! {
            _ = good_status_rx.changed() => {},
            _ = tokio::time::sleep(Duration::from_millis(20)) => {},
        }
    }
    assert!(
        connected,
        "Expected valid auth client to connect successfully"
    );
    good_client.shutdown().await.unwrap();
}

#[tokio::test]
async fn test_query_param_token_auth() {
    let listener = TcpListener::bind("127.0.0.1:0").await.unwrap();
    let port = listener.local_addr().unwrap().port();
    let valid_token = "fake_query_valid_token";

    tokio::spawn(async move {
        while let Ok((stream, _)) = listener.accept().await {
            let mut captured_uri: Option<String> = None;
            let ws_res = tokio_tungstenite::accept_hdr_async(
                stream,
                |req: &tokio_tungstenite::tungstenite::handshake::server::Request, resp| {
                    captured_uri = Some(req.uri().to_string());
                    Ok(resp)
                },
            )
            .await;

            if let Ok(mut ws) = ws_res {
                let uri_str = captured_uri.unwrap_or_default();
                if uri_str.contains(&format!("token={valid_token}")) {
                    let status = json!({
                        "type": "status",
                        "state": "connected",
                        "sample_rate_in": 16000,
                        "sample_rate_out": 24000
                    });
                    let _ = ws.send(Message::Text(status.to_string().into())).await;
                } else {
                    let _ = ws
                        .send(Message::Close(Some(CloseFrame {
                            code: CloseCode::from(4001),
                            reason: "Unauthorized query token".into(),
                        })))
                        .await;
                }
            }
        }
    });

    // 1. Invalid query token
    let bad_config = OrionWsConfig {
        url: format!("ws://127.0.0.1:{port}/ws/voice"),
        auth_token: Some("fake_query_invalid_token".to_string()),
        use_query_token_fallback: true,
        initial_backoff: Duration::from_millis(50),
        max_backoff: Duration::from_millis(100),
        ..Default::default()
    };
    let bad_client = OrionWsClient::start(bad_config);
    let bad_handle = bad_client.handle();
    let mut bad_status = bad_handle.subscribe_status();

    let mut failed = false;
    for _ in 0..50 {
        if matches!(bad_handle.status(), ConnectionStatus::Failed { .. }) {
            failed = true;
            break;
        }
        tokio::select! {
            _ = bad_status.changed() => {},
            _ = tokio::time::sleep(Duration::from_millis(20)) => {},
        }
    }
    assert!(failed, "Expected invalid query token to fail");
    bad_client.shutdown().await.unwrap();

    // 2. Valid query token
    let good_config = OrionWsConfig {
        url: format!("ws://127.0.0.1:{port}/ws/voice"),
        auth_token: Some(valid_token.to_string()),
        use_query_token_fallback: true,
        initial_backoff: Duration::from_millis(50),
        ..Default::default()
    };
    let good_client = OrionWsClient::start(good_config);
    let good_handle = good_client.handle();
    let mut good_status = good_handle.subscribe_status();

    let mut connected = false;
    for _ in 0..50 {
        if good_handle.status().is_connected() {
            connected = true;
            break;
        }
        tokio::select! {
            _ = good_status.changed() => {},
            _ = tokio::time::sleep(Duration::from_millis(20)) => {},
        }
    }
    assert!(connected, "Expected valid query token to connect");
    good_client.shutdown().await.unwrap();
}

#[tokio::test]
async fn test_binary_audio_bidirectional_roundtrip() {
    let listener = TcpListener::bind("127.0.0.1:0").await.unwrap();
    let port = listener.local_addr().unwrap().port();

    let server_received_bytes = Arc::new(tokio::sync::Mutex::new(Vec::new()));
    let server_received_clone = server_received_bytes.clone();

    tokio::spawn(async move {
        if let Ok((stream, _)) = listener.accept().await {
            let ws_res = tokio_tungstenite::accept_async(stream).await;
            if let Ok(mut ws) = ws_res {
                // Read 16kHz mic chunk from client
                while let Some(Ok(msg)) = ws.next().await {
                    if let Message::Binary(bytes) = msg {
                        server_received_clone.lock().await.extend_from_slice(&bytes);
                        // Echo back 24kHz speaker chunk
                        let speaker_pcm = vec![0xAB, 0xCD, 0xEF, 0x01];
                        let _ = ws.send(Message::Binary(speaker_pcm.into())).await;
                        break;
                    }
                }
            }
        }
    });

    let config = OrionWsConfig {
        url: format!("ws://127.0.0.1:{port}/ws/voice?token=fake_audio_token"),
        initial_backoff: Duration::from_millis(50),
        ..Default::default()
    };

    let mut client = OrionWsClient::start(config);
    let handle = client.handle();

    // Wait for connection
    for _ in 0..50 {
        if handle.status().is_connected() {
            break;
        }
        tokio::time::sleep(Duration::from_millis(20)).await;
    }

    // Send 16kHz mic frame
    let mic_frame = vec![0x11, 0x22, 0x33, 0x44];
    handle.send_audio(mic_frame.clone()).await.unwrap();

    // Receive 24kHz speaker frame
    let speaker_chunk = tokio::time::timeout(Duration::from_secs(2), client.recv_audio())
        .await
        .expect("Timeout waiting for audio")
        .expect("Missing audio frame");

    assert_eq!(speaker_chunk, vec![0xAB, 0xCD, 0xEF, 0x01]);

    let received_by_server = server_received_bytes.lock().await.clone();
    assert_eq!(received_by_server, mic_frame);

    client.shutdown().await.unwrap();
}

#[tokio::test]
async fn test_interrupted_barge_in_and_json_events() {
    let listener = TcpListener::bind("127.0.0.1:0").await.unwrap();
    let port = listener.local_addr().unwrap().port();

    let server_commands = Arc::new(tokio::sync::Mutex::new(Vec::new()));
    let server_commands_clone = server_commands.clone();

    tokio::spawn(async move {
        if let Ok((stream, _)) = listener.accept().await {
            let ws_res = tokio_tungstenite::accept_async(stream).await;
            if let Ok(mut ws) = ws_res {
                // Send events to client
                let status_event = json!({
                    "type": "status",
                    "state": "connected",
                    "model": "gemini-3.8-live",
                    "voice": "Fenrir",
                    "sample_rate_in": 16000,
                    "sample_rate_out": 24000
                });
                let transcription = json!({
                    "type": "transcription",
                    "speaker": "Orion",
                    "text": "Sistemas operativos, Nero."
                });
                let tool_call = json!({
                    "type": "tool_call",
                    "name": "get_hardware_status",
                    "args": {},
                    "result": {"temp": 68, "power": 116.6}
                });
                let interrupted = json!({
                    "type": "interrupted",
                    "reason": "user_barge_in"
                });
                let turn_complete = json!({
                    "type": "turn_complete"
                });

                let _ = ws
                    .send(Message::Text(status_event.to_string().into()))
                    .await;
                let _ = ws
                    .send(Message::Text(transcription.to_string().into()))
                    .await;
                let _ = ws.send(Message::Text(tool_call.to_string().into())).await;
                let _ = ws.send(Message::Text(interrupted.to_string().into())).await;
                let _ = ws
                    .send(Message::Text(turn_complete.to_string().into()))
                    .await;

                // Read commands from client
                while let Some(Ok(msg)) = ws.next().await {
                    if let Message::Text(txt) = msg {
                        let parsed: serde_json::Value = serde_json::from_str(&txt).unwrap();
                        let mtype = parsed
                            .get("type")
                            .and_then(|v| v.as_str())
                            .unwrap_or("")
                            .to_string();
                        server_commands_clone.lock().await.push(mtype);
                        if server_commands_clone.lock().await.len() >= 3 {
                            break;
                        }
                    }
                }
            }
        }
    });

    let config = OrionWsConfig {
        url: format!("ws://127.0.0.1:{port}/ws/voice?token=fake_events_token"),
        initial_backoff: Duration::from_millis(50),
        ..Default::default()
    };

    let client = OrionWsClient::start(config);
    let handle = client.handle();
    let mut event_rx = handle.subscribe_events();

    let mut received_status = false;
    let mut received_transcription = false;
    let mut received_tool_call = false;
    let mut received_interrupted = false;
    let mut received_turn_complete = false;

    for _ in 0..5 {
        let ev = tokio::time::timeout(Duration::from_secs(2), event_rx.recv())
            .await
            .expect("Timeout waiting for event")
            .expect("Event channel closed");

        match ev {
            VoiceServerEvent::Status { state, voice, .. } => {
                assert_eq!(state, "connected");
                assert_eq!(voice.as_deref(), Some("Fenrir"));
                received_status = true;
            }
            VoiceServerEvent::Transcription { speaker, text } => {
                assert_eq!(speaker, "Orion");
                assert_eq!(text, "Sistemas operativos, Nero.");
                received_transcription = true;
            }
            VoiceServerEvent::ToolCall { name, .. } => {
                assert_eq!(name, "get_hardware_status");
                received_tool_call = true;
            }
            VoiceServerEvent::Interrupted { reason } => {
                assert_eq!(reason.as_deref(), Some("user_barge_in"));
                received_interrupted = true;
            }
            VoiceServerEvent::TurnComplete => {
                received_turn_complete = true;
            }
            _ => {}
        }
    }

    assert!(received_status);
    assert!(received_transcription);
    assert!(received_tool_call);
    assert!(received_interrupted);
    assert!(received_turn_complete);

    // Send client commands: interrupt, config, and ping
    handle.send_interrupt().await.unwrap();
    handle.change_voice("Fenrir").await.unwrap();
    handle.send_ping().await.unwrap();

    // Wait for server to receive commands
    for _ in 0..50 {
        if server_commands.lock().await.len() >= 3 {
            break;
        }
        tokio::time::sleep(Duration::from_millis(20)).await;
    }

    let cmds = server_commands.lock().await.clone();
    assert_eq!(cmds, vec!["interrupt", "config", "ping"]);

    client.shutdown().await.unwrap();
}

#[tokio::test]
async fn test_reconnect_on_server_drop() {
    let listener = TcpListener::bind("127.0.0.1:0").await.unwrap();
    let port = listener.local_addr().unwrap().port();

    let connections_count = Arc::new(AtomicUsize::new(0));
    let conn_clone = connections_count.clone();

    tokio::spawn(async move {
        while let Ok((stream, _)) = listener.accept().await {
            let count = conn_clone.fetch_add(1, Ordering::SeqCst);
            if let Ok(mut ws) = tokio_tungstenite::accept_async(stream).await {
                let status = json!({"type": "status", "state": "connected"});
                let _ = ws.send(Message::Text(status.to_string().into())).await;

                if count == 0 {
                    // Abruptly drop first connection
                    tokio::time::sleep(Duration::from_millis(50)).await;
                    let _ = ws.close(None).await;
                } else {
                    // Keep second connection alive
                    while let Some(Ok(_)) = ws.next().await {}
                }
            }
        }
    });

    let config = OrionWsConfig {
        url: format!("ws://127.0.0.1:{port}/ws/voice?token=fake_reconnect_token"),
        initial_backoff: Duration::from_millis(50),
        max_backoff: Duration::from_millis(200),
        backoff_multiplier: 1.5,
        enable_jitter: true,
        ..Default::default()
    };

    let client = OrionWsClient::start(config);
    let handle = client.handle();

    // Wait until reconnect has happened and connection is restored
    let mut reconnected = false;
    for _ in 0..100 {
        if connections_count.load(Ordering::SeqCst) >= 2 && handle.status().is_connected() {
            reconnected = true;
            break;
        }
        tokio::time::sleep(Duration::from_millis(30)).await;
    }

    assert!(reconnected, "Client failed to reconnect after server drop");
    client.shutdown().await.unwrap();
}

#[tokio::test]
async fn test_backpressure_and_bounded_channels() {
    let listener = TcpListener::bind("127.0.0.1:0").await.unwrap();
    let port = listener.local_addr().unwrap().port();

    // Server that accepts but does NOT read from socket immediately (simulating network stall/backpressure)
    let stall_gate = Arc::new(tokio::sync::Notify::new());
    let stall_clone = stall_gate.clone();

    tokio::spawn(async move {
        if let Ok((stream, _)) = listener.accept().await
            && let Ok(mut ws) = tokio_tungstenite::accept_async(stream).await
        {
            // Wait for notification before reading
            stall_clone.notified().await;
            while let Some(Ok(_)) = ws.next().await {}
        }
    });

    let config = OrionWsConfig {
        url: format!("ws://127.0.0.1:{port}/ws/voice?token=fake_backpressure_token"),
        audio_in_capacity: 4,  // Small bounded buffer to test backpressure
        audio_out_capacity: 4, // Small bounded speaker buffer
        initial_backoff: Duration::from_millis(50),
        ..Default::default()
    };

    let client = OrionWsClient::start(config);
    let handle = client.handle();

    // Fill audio_in buffer
    for i in 0..4 {
        let res = handle.try_send_audio(vec![i as u8; 64]);
        assert!(res.is_ok(), "Expected chunk {i} to fit in bounded buffer");
    }

    // 5th chunk must fail with ChannelFull (backpressure detected)
    let overflow_res = handle.try_send_audio(vec![99; 64]);
    assert!(
        matches!(overflow_res, Err(WsClientError::ChannelFull(_))),
        "Expected ChannelFull backpressure error on 5th chunk, got {overflow_res:?}"
    );

    // Release stall and shutdown
    stall_gate.notify_one();
    client.shutdown().await.unwrap();
}

#[tokio::test]
async fn test_clean_shutdown_with_cancellation_token() {
    let config = OrionWsConfig {
        url: "ws://127.0.0.1:1/ws/voice?token=fake_shutdown_token".to_string(), // Unreachable port
        initial_backoff: Duration::from_secs(5),
        ..Default::default()
    };

    let client = OrionWsClient::start(config);
    let handle = client.handle();

    // Verify handle is not cancelled initially
    assert!(!handle.is_cancelled());

    // Give it a moment to enter connecting/reconnecting state
    tokio::time::sleep(Duration::from_millis(50)).await;

    // Shutdown client cleanly
    let start_shutdown = tokio::time::Instant::now();
    client.shutdown().await.unwrap();

    assert!(handle.is_cancelled());
    assert!(
        start_shutdown.elapsed() < Duration::from_millis(500),
        "Shutdown took too long, cancel token did not abort sleep promptly"
    );
}

// ---------------------------------------------------------------------------
// FIX-2 (QA-2 / QA-4): regresiones de cancelación, barge-in y keepalive.
// ---------------------------------------------------------------------------

/// Mock of `voice_gateway.py` admission: anonymous handshakes (the FIX-15 H-1 probe) are
/// closed with 4001 and the first handshake that carries `Authorization` is returned.
async fn accept_authenticated_session(
    listener: &TcpListener,
) -> Option<tokio_tungstenite::WebSocketStream<tokio::net::TcpStream>> {
    loop {
        let (stream, _) = listener.accept().await.ok()?;
        let mut has_auth = false;
        let ws = tokio_tungstenite::accept_hdr_async(
            stream,
            |req: &tokio_tungstenite::tungstenite::handshake::server::Request, resp| {
                has_auth = req.headers().contains_key("Authorization");
                Ok(resp)
            },
        )
        .await;
        let Ok(mut ws) = ws else { continue };
        if has_auth {
            return Some(ws);
        }
        let _ = ws
            .send(Message::Close(Some(CloseFrame {
                code: CloseCode::from(4001),
                reason: "Unauthorized".into(),
            })))
            .await;
    }
}

async fn wait_connected(handle: &orion_net_ws::OrionWsClientHandle, max: Duration) -> bool {
    let mut rx = handle.subscribe_status();
    let _ = tokio::time::timeout(max, async {
        while !handle.status().is_connected() {
            if rx.changed().await.is_err() {
                return;
            }
        }
    })
    .await;
    handle.status().is_connected()
}

async fn wait_event<F>(
    rx: &mut tokio::sync::broadcast::Receiver<VoiceServerEvent>,
    pred: F,
) -> VoiceServerEvent
where
    F: Fn(&VoiceServerEvent) -> bool,
{
    tokio::time::timeout(Duration::from_secs(5), async {
        loop {
            let ev = rx.recv().await.expect("event channel closed");
            if pred(&ev) {
                return ev;
            }
        }
    })
    .await
    .expect("timed out waiting for event")
}

/// Q2-03(b): los frames que el gateway envió ANTES de `interrupted` y siguen en la cola
/// de audio no deben llegar al consumidor después del `interrupted`.
#[tokio::test]
async fn test_audio_queued_before_server_interrupted_is_discarded() {
    let listener = TcpListener::bind("127.0.0.1:0").await.unwrap();
    let port = listener.local_addr().unwrap().port();

    tokio::spawn(async move {
        if let Some(mut ws) = accept_authenticated_session(&listener).await {
            for _ in 0..3 {
                let _ = ws.send(Message::Binary(vec![1u8; 4].into())).await;
            }
            let interrupted = json!({"type": "interrupted"});
            let _ = ws.send(Message::Text(interrupted.to_string().into())).await;
            let _ = ws.send(Message::Binary(vec![2u8; 4].into())).await;
            while let Some(Ok(_)) = ws.next().await {}
        }
    });

    let mut client = OrionWsClient::start(OrionWsConfig {
        url: format!("ws://127.0.0.1:{port}/ws/voice"),
        auth_token: Some("fake_epoch_token".to_string()),
        ..Default::default()
    });
    let mut events = client.handle().subscribe_events();

    wait_event(&mut events, |e| {
        matches!(e, VoiceServerEvent::Interrupted { .. })
    })
    .await;

    let frame = tokio::time::timeout(Duration::from_secs(5), client.recv_audio())
        .await
        .expect("timed out waiting for audio")
        .expect("audio channel closed");
    assert_eq!(frame, vec![2u8; 4], "sonó audio anterior al interrupted");

    client.shutdown().await.unwrap();
}

/// Q4-07(b): tras un interrupt LOCAL, ni el audio ya encolado ni el que sigue llegando
/// durante el RTT (antes del `interrupted` del gateway) deben reproducirse.
#[tokio::test]
async fn test_local_interrupt_discards_queued_and_in_flight_audio() {
    let listener = TcpListener::bind("127.0.0.1:0").await.unwrap();
    let port = listener.local_addr().unwrap().port();

    tokio::spawn(async move {
        if let Some(mut ws) = accept_authenticated_session(&listener).await {
            for _ in 0..3 {
                let _ = ws.send(Message::Binary(vec![1u8; 4].into())).await;
            }
            let marker = json!({"type": "transcription", "speaker": "Orion", "text": "marker"});
            let _ = ws.send(Message::Text(marker.to_string().into())).await;

            // Espera el interrupt del cliente.
            while let Some(Ok(msg)) = ws.next().await {
                if let Message::Text(t) = msg
                    && t.contains("\"interrupt\"")
                {
                    break;
                }
            }
            // Audio que ya estaba en vuelo cuando llegó el interrupt (anterior a él).
            for _ in 0..3 {
                let _ = ws.send(Message::Binary(vec![3u8; 4].into())).await;
            }
            let interrupted = json!({"type": "interrupted"});
            let _ = ws.send(Message::Text(interrupted.to_string().into())).await;
            let _ = ws.send(Message::Binary(vec![2u8; 4].into())).await;
            while let Some(Ok(_)) = ws.next().await {}
        }
    });

    let mut client = OrionWsClient::start(OrionWsConfig {
        url: format!("ws://127.0.0.1:{port}/ws/voice"),
        auth_token: Some("fake_local_interrupt_token".to_string()),
        ..Default::default()
    });
    let handle = client.handle();
    let mut events = handle.subscribe_events();

    wait_event(&mut events, |e| {
        matches!(e, VoiceServerEvent::Transcription { .. })
    })
    .await;

    handle.send_interrupt().await.unwrap();

    let frame = tokio::time::timeout(Duration::from_secs(5), client.recv_audio())
        .await
        .expect("timed out waiting for audio")
        .expect("audio channel closed");
    assert_eq!(
        frame,
        vec![2u8; 4],
        "sonó audio anterior al interrupt local"
    );

    client.shutdown().await.unwrap();
}

/// Q2-04: el connect a un host que descarta paquetes debe ser cancelable.
#[tokio::test]
async fn test_shutdown_during_blackholed_connect_is_prompt() {
    let client = OrionWsClient::start(OrionWsConfig {
        // IP no enrutable: el SYN se descarta y el connect cuelga ~21 s en Windows.
        url: "ws://10.255.255.1:9/ws/voice?token=fake_blackhole_token".to_string(),
        ..Default::default()
    });
    tokio::time::sleep(Duration::from_millis(50)).await;

    let t0 = tokio::time::Instant::now();
    client.shutdown().await.unwrap();
    assert!(
        t0.elapsed() < Duration::from_millis(500),
        "shutdown bloqueado por el connect: {:?}",
        t0.elapsed()
    );
}

/// Q2-05: si se sueltan todos los handles, el worker debe terminar.
#[tokio::test]
async fn test_worker_stops_when_all_handles_dropped() {
    let listener = TcpListener::bind("127.0.0.1:0").await.unwrap();
    let port = listener.local_addr().unwrap().port();
    tokio::spawn(async move {
        while let Ok((stream, _)) = listener.accept().await {
            tokio::spawn(async move {
                if let Ok(mut ws) = tokio_tungstenite::accept_async(stream).await {
                    while let Some(Ok(_)) = ws.next().await {}
                }
            });
        }
    });

    let client = OrionWsClient::start(OrionWsConfig {
        url: format!("ws://127.0.0.1:{port}/ws/voice"),
        auth_token: Some("fake_orphan_token".to_string()),
        ..Default::default()
    });
    let (handle, audio_rx, task) = client.split();
    assert!(wait_connected(&handle, Duration::from_secs(5)).await);

    drop(handle);
    drop(audio_rx);

    let task = task.expect("worker join handle");
    assert!(
        tokio::time::timeout(Duration::from_secs(5), task)
            .await
            .is_ok(),
        "el worker sigue vivo sin handles"
    );
}

/// Q2-09: un servidor que acepta y nunca responde al ping no puede dejar el cliente
/// en `Connected` indefinidamente.
#[tokio::test]
async fn test_missing_pong_triggers_reconnect() {
    let listener = TcpListener::bind("127.0.0.1:0").await.unwrap();
    let port = listener.local_addr().unwrap().port();
    tokio::spawn(async move {
        while let Ok((stream, _)) = listener.accept().await {
            tokio::spawn(async move {
                if let Ok(mut ws) = tokio_tungstenite::accept_async(stream).await {
                    // Lee todo y nunca contesta.
                    while let Some(Ok(_)) = ws.next().await {}
                }
            });
        }
    });

    let client = OrionWsClient::start(OrionWsConfig {
        url: format!("ws://127.0.0.1:{port}/ws/voice"),
        auth_token: Some("fake_pong_token".to_string()),
        ping_interval: Duration::from_millis(100),
        initial_backoff: Duration::from_secs(2),
        enable_jitter: false,
        ..Default::default()
    });
    let handle = client.handle();
    assert!(wait_connected(&handle, Duration::from_secs(5)).await);

    // Esperado: ~200 ms. Margen amplio para máquinas cargadas.
    let mut left_connected = false;
    for _ in 0..150 {
        if !handle.status().is_connected() {
            left_connected = true;
            break;
        }
        tokio::time::sleep(Duration::from_millis(20)).await;
    }
    assert!(left_connected, "sigue Connected sin recibir pong");
    client.shutdown().await.unwrap();
}

/// Q2-12(b): el audio de micrófono acumulado mientras no hay sesión no se envía
/// al conectar.
#[tokio::test]
async fn test_stale_mic_audio_not_sent_after_connect() {
    let listener = TcpListener::bind("127.0.0.1:0").await.unwrap();
    let port = listener.local_addr().unwrap().port();
    let gate = Arc::new(tokio::sync::Notify::new());
    let gate_srv = gate.clone();
    let (first_tx, first_rx) = tokio::sync::oneshot::channel::<Vec<u8>>();

    tokio::spawn(async move {
        gate_srv.notified().await;
        if let Some(mut ws) = accept_authenticated_session(&listener).await {
            let mut first_tx = Some(first_tx);
            while let Some(Ok(msg)) = ws.next().await {
                if let Message::Binary(b) = msg
                    && let Some(tx) = first_tx.take()
                {
                    let _ = tx.send(b.to_vec());
                }
            }
        }
    });

    let client = OrionWsClient::start(OrionWsConfig {
        url: format!("ws://127.0.0.1:{port}/ws/voice"),
        auth_token: Some("fake_stale_mic_token".to_string()),
        ..Default::default()
    });
    let handle = client.handle();

    // Audio "viejo", capturado antes de que exista la sesión.
    handle.try_send_audio(vec![7u8; 8]).unwrap();
    tokio::time::sleep(Duration::from_millis(100)).await;
    gate.notify_one();

    assert!(wait_connected(&handle, Duration::from_secs(5)).await);
    handle.send_audio(vec![9u8; 8]).await.unwrap();

    let first = tokio::time::timeout(Duration::from_secs(5), first_rx)
        .await
        .expect("timed out")
        .expect("server task ended");
    assert_eq!(first, vec![9u8; 8], "se envió audio de micrófono viejo");
    client.shutdown().await.unwrap();
}

/// Q2-12(a): con el canal de salida lleno se descarta el frame más nuevo y se cuenta.
#[tokio::test]
async fn test_full_audio_output_channel_counts_dropped_frames() {
    let listener = TcpListener::bind("127.0.0.1:0").await.unwrap();
    let port = listener.local_addr().unwrap().port();
    tokio::spawn(async move {
        if let Some(mut ws) = accept_authenticated_session(&listener).await {
            for i in 0..5u8 {
                let _ = ws.send(Message::Binary(vec![i; 4].into())).await;
            }
            let marker = json!({"type": "turn_complete"});
            let _ = ws.send(Message::Text(marker.to_string().into())).await;
            while let Some(Ok(_)) = ws.next().await {}
        }
    });

    let mut client = OrionWsClient::start(OrionWsConfig {
        url: format!("ws://127.0.0.1:{port}/ws/voice"),
        auth_token: Some("fake_dropped_token".to_string()),
        audio_out_capacity: 1,
        ..Default::default()
    });
    let handle = client.handle();
    let mut events = handle.subscribe_events();
    wait_event(&mut events, |e| matches!(e, VoiceServerEvent::TurnComplete)).await;

    assert_eq!(handle.dropped_audio_frames(), 4);
    // Se conserva el más viejo: se descartó el más nuevo.
    let first = client.recv_audio().await.expect("audio frame");
    assert_eq!(first, vec![0u8; 4]);
    client.shutdown().await.unwrap();
}

/// Q2-04: un connect que no termina dentro de `connect_timeout` es un fallo reintentable.
#[tokio::test]
async fn test_connect_timeout_moves_to_reconnecting() {
    // Acepta TCP (backlog) pero nunca completa el handshake WebSocket.
    let listener = TcpListener::bind("127.0.0.1:0").await.unwrap();
    let port = listener.local_addr().unwrap().port();

    let client = OrionWsClient::start(OrionWsConfig {
        url: format!("ws://127.0.0.1:{port}/ws/voice"),
        auth_token: Some("fake_connect_timeout_token".to_string()),
        connect_timeout: Duration::from_millis(200),
        initial_backoff: Duration::from_secs(5),
        enable_jitter: false,
        ..Default::default()
    });
    let handle = client.handle();

    let mut reconnecting = false;
    for _ in 0..150 {
        if matches!(handle.status(), ConnectionStatus::Reconnecting) {
            reconnecting = true;
            break;
        }
        tokio::time::sleep(Duration::from_millis(20)).await;
    }
    assert!(reconnecting, "el connect colgado no expiró");
    client.shutdown().await.unwrap();
    drop(listener);
}

/// Q4-08 (parte net-ws): `try_send_command` nunca espera; con el gateway caído y la
/// cola llena devuelve `ChannelFull`.
#[tokio::test]
async fn test_try_send_command_does_not_block_when_queue_full() {
    let client = OrionWsClient::start(OrionWsConfig {
        url: "ws://127.0.0.1:1/ws/voice?token=fake_try_cmd_token".to_string(),
        command_capacity: 2,
        initial_backoff: Duration::from_secs(5),
        ..Default::default()
    });
    let handle = client.handle();
    use orion_net_ws::VoiceClientCommand;
    assert!(handle.try_send_command(VoiceClientCommand::Ping).is_ok());
    assert!(handle.try_send_command(VoiceClientCommand::Ping).is_ok());
    assert!(matches!(
        handle.try_send_command(VoiceClientCommand::Ping),
        Err(WsClientError::ChannelFull(_))
    ));
    client.shutdown().await.unwrap();
}

/// 3.3 Clasificación de fallo de handshake: HTTP ajeno (p. ej. OpenJev en 8765 respondiendo 200)
/// debe producir `WsClientError::NonGatewayHttpResponse { status: 200 }`, y puerto cerrado
/// debe producir `WsClientError::ConnectionRefused`.
#[tokio::test]
async fn test_handshake_classification_non_gateway_http_and_refused() {
    use tokio::io::{AsyncReadExt, AsyncWriteExt};

    // 1. Servidor HTTP falso que responde 200 OK en vez de 101 Switching Protocols
    let listener = TcpListener::bind("127.0.0.1:0").await.unwrap();
    let port = listener.local_addr().unwrap().port();

    let server_task = tokio::spawn(async move {
        if let Ok((mut stream, _)) = listener.accept().await {
            let mut buf = [0u8; 1024];
            let _ = stream.read(&mut buf).await;
            let response = "HTTP/1.1 200 OK\r\nContent-Type: application/json\r\nContent-Length: 15\r\nConnection: close\r\n\r\n{\"status\":\"ok\"}";
            let _ = stream.write_all(response.as_bytes()).await;
            let _ = stream.flush().await;
        }
    });

    let config = OrionWsConfig {
        url: format!("ws://127.0.0.1:{port}/ws/voice"),
        auth_token: Some("fake_test_token".to_string()),
        connect_timeout: Duration::from_secs(2),
        ..Default::default()
    };

    let res = orion_net_ws::connect(&config).await;
    match res {
        Err(WsClientError::NonGatewayHttpResponse { status }) => {
            assert_eq!(status, 200);
        }
        other => panic!(
            "Expected WsClientError::NonGatewayHttpResponse {{ status: 200 }}, got: {other:?}"
        ),
    }
    let _ = server_task.await;

    // 2. Puerto cerrado -> ConnectionRefused
    let closed_listener = TcpListener::bind("127.0.0.1:0").await.unwrap();
    let closed_port = closed_listener.local_addr().unwrap().port();
    drop(closed_listener);

    let config_closed = OrionWsConfig {
        url: format!("ws://127.0.0.1:{closed_port}/ws/voice"),
        connect_timeout: Duration::from_secs(5),
        ..Default::default()
    };

    let res_closed = orion_net_ws::connect(&config_closed).await;
    match res_closed {
        Err(WsClientError::ConnectionRefused) => {
            // Correcto: clasificado como conexión rechazada
        }
        other => panic!("Expected WsClientError::ConnectionRefused, got: {other:?}"),
    }
}

/// E5-2: Invalid WebSocket configuration (InvalidUrl / HttpRequest from invalid header)
/// must fail terminally with `ConnectionStatus::Failed` and stop the worker instead of
/// retrying forever in `Reconnecting`.
#[tokio::test]
async fn test_invalid_ws_config_fails_terminally() {
    // 1. Invalid URL (contains secret query param to verify redaction)
    let bad_url_client = OrionWsClient::start(OrionWsConfig {
        url: "not a valid url?token=fake_secret_url_tok".to_string(),
        initial_backoff: Duration::from_millis(20),
        max_backoff: Duration::from_millis(40),
        enable_jitter: false,
        ..Default::default()
    });
    let (handle, _audio_rx, worker) = bad_url_client.split();
    let worker = worker.expect("worker join handle");
    let joined = tokio::time::timeout(Duration::from_millis(500), worker).await;
    assert!(
        joined.is_ok(),
        "Expected worker to exit terminally on InvalidUrl, current status: {:?}",
        handle.status()
    );
    match handle.status() {
        ConnectionStatus::Failed { ref error } => {
            assert!(
                !error.contains("fake_secret_url_tok"),
                "Secret leaked in error status: {error}"
            );
        }
        other => panic!("Expected ConnectionStatus::Failed for InvalidUrl, got: {other:?}"),
    }

    // 2. Invalid Authorization header value (newline inside auth_token)
    let bad_header_client = OrionWsClient::start(OrionWsConfig {
        url: "ws://127.0.0.1:1/ws/voice".to_string(),
        auth_token: Some("bad\nheader_secret_tok".to_string()),
        use_query_token_fallback: false,
        initial_backoff: Duration::from_millis(20),
        max_backoff: Duration::from_millis(40),
        enable_jitter: false,
        ..Default::default()
    });
    let (handle, _audio_rx, worker) = bad_header_client.split();
    let worker = worker.expect("worker join handle");
    let joined = tokio::time::timeout(Duration::from_millis(500), worker).await;
    assert!(
        joined.is_ok(),
        "Expected worker to exit terminally on invalid header token, current status: {:?}",
        handle.status()
    );
    match handle.status() {
        ConnectionStatus::Failed { ref error } => {
            assert!(
                !error.contains("header_secret_tok"),
                "Secret leaked in error status: {error}"
            );
        }
        other => panic!("Expected ConnectionStatus::Failed for HttpRequest, got: {other:?}"),
    }
}

/// E5-3: 502/503/504 (gateway/proxy unavailable) must NOT be misclassified as
/// `NonGatewayHttpResponse`, while 401/403 stay `Unauthorized` and 404 stays `NonGatewayHttpResponse`.
/// Also verifies that a transient 503 retries and recovers once the gateway upgrades.
#[tokio::test]
async fn test_http_status_classification_5xx_retryable_vs_non_gateway() {
    use tokio::io::{AsyncReadExt, AsyncWriteExt};

    for status_code in [502u16, 503, 504] {
        let listener = TcpListener::bind("127.0.0.1:0").await.unwrap();
        let port = listener.local_addr().unwrap().port();
        let srv = tokio::spawn(async move {
            if let Ok((mut stream, _)) = listener.accept().await {
                let mut buf = [0u8; 1024];
                let _ = stream.read(&mut buf).await;
                let resp = format!(
                    "HTTP/1.1 {status_code} Unavailable\r\nContent-Length: 0\r\nConnection: close\r\n\r\n"
                );
                let _ = stream.write_all(resp.as_bytes()).await;
                let _ = stream.flush().await;
            }
        });

        let config = OrionWsConfig {
            url: format!("ws://127.0.0.1:{port}/ws/voice"),
            connect_timeout: Duration::from_secs(2),
            ..Default::default()
        };
        let res = orion_net_ws::connect(&config).await;
        assert!(
            matches!(res, Err(WsClientError::ConnectionFailed(_))),
            "Expected HTTP {status_code} to classify as ConnectionFailed (retryable), got: {res:?}"
        );
        let _ = srv.await;
    }

    for status_code in [401u16, 403] {
        let listener = TcpListener::bind("127.0.0.1:0").await.unwrap();
        let port = listener.local_addr().unwrap().port();
        let srv = tokio::spawn(async move {
            if let Ok((mut stream, _)) = listener.accept().await {
                let mut buf = [0u8; 1024];
                let _ = stream.read(&mut buf).await;
                let resp = format!(
                    "HTTP/1.1 {status_code} Unauthorized\r\nContent-Length: 0\r\nConnection: close\r\n\r\n"
                );
                let _ = stream.write_all(resp.as_bytes()).await;
                let _ = stream.flush().await;
            }
        });

        let config = OrionWsConfig {
            url: format!("ws://127.0.0.1:{port}/ws/voice"),
            connect_timeout: Duration::from_secs(2),
            ..Default::default()
        };
        let res = orion_net_ws::connect(&config).await;
        assert!(
            matches!(res, Err(WsClientError::Unauthorized)),
            "Expected HTTP {status_code} to classify as Unauthorized, got: {res:?}"
        );
        let _ = srv.await;
    }

    // 404 stays NonGatewayHttpResponse
    {
        let listener = TcpListener::bind("127.0.0.1:0").await.unwrap();
        let port = listener.local_addr().unwrap().port();
        let srv = tokio::spawn(async move {
            if let Ok((mut stream, _)) = listener.accept().await {
                let mut buf = [0u8; 1024];
                let _ = stream.read(&mut buf).await;
                let resp =
                    "HTTP/1.1 404 Not Found\r\nContent-Length: 0\r\nConnection: close\r\n\r\n";
                let _ = stream.write_all(resp.as_bytes()).await;
                let _ = stream.flush().await;
            }
        });
        let config = OrionWsConfig {
            url: format!("ws://127.0.0.1:{port}/ws/voice"),
            connect_timeout: Duration::from_secs(2),
            ..Default::default()
        };
        let res = orion_net_ws::connect(&config).await;
        assert!(
            matches!(
                res,
                Err(WsClientError::NonGatewayHttpResponse { status: 404 })
            ),
            "Expected HTTP 404 to classify as NonGatewayHttpResponse {{ status: 404 }}, got: {res:?}"
        );
        let _ = srv.await;
    }

    // End-to-end: 503 on 1st attempt transitions to Reconnecting and succeeds on 2nd attempt
    let listener = TcpListener::bind("127.0.0.1:0").await.unwrap();
    let port = listener.local_addr().unwrap().port();
    let attempts = Arc::new(AtomicUsize::new(0));
    let attempts_srv = attempts.clone();
    tokio::spawn(async move {
        while let Ok((mut stream, _)) = listener.accept().await {
            let n = attempts_srv.fetch_add(1, Ordering::SeqCst);
            if n == 0 {
                let mut buf = [0u8; 1024];
                let _ = stream.read(&mut buf).await;
                let resp = "HTTP/1.1 503 Service Unavailable\r\nContent-Length: 0\r\nConnection: close\r\n\r\n";
                let _ = stream.write_all(resp.as_bytes()).await;
                let _ = stream.flush().await;
            } else if let Ok(mut ws) = tokio_tungstenite::accept_async(stream).await {
                while let Some(Ok(_)) = ws.next().await {}
            }
        }
    });

    let client = OrionWsClient::start(OrionWsConfig {
        url: format!("ws://127.0.0.1:{port}/ws/voice"),
        auth_token: Some("fake_503_retry_token".to_string()),
        initial_backoff: Duration::from_millis(30),
        max_backoff: Duration::from_millis(60),
        enable_jitter: false,
        ..Default::default()
    });
    let handle = client.handle();
    assert!(
        wait_connected(&handle, Duration::from_secs(3)).await,
        "Expected client to retry after 503 and connect on 2nd attempt"
    );
    assert!(attempts.load(Ordering::SeqCst) >= 2);
    client.shutdown().await.unwrap();
}

/// E5-4: After detecting `NonGatewayHttpResponse`, the client must stop resending the Bearer
/// token on repeated retries.
#[tokio::test]
async fn test_non_gateway_http_does_not_resend_bearer_token_on_retries() {
    use tokio::io::{AsyncReadExt, AsyncWriteExt};

    let listener = TcpListener::bind("127.0.0.1:0").await.unwrap();
    let port = listener.local_addr().unwrap().port();
    let request_count = Arc::new(AtomicUsize::new(0));
    let bearer_count = Arc::new(AtomicUsize::new(0));
    let req_srv = request_count.clone();
    let bearer_srv = bearer_count.clone();

    let server_task = tokio::spawn(async move {
        while let Ok((mut stream, _)) = listener.accept().await {
            let mut buf = [0u8; 2048];
            let n = stream.read(&mut buf).await.unwrap_or(0);
            let raw_req = String::from_utf8_lossy(&buf[..n]);
            req_srv.fetch_add(1, Ordering::SeqCst);
            if raw_req.contains("fake_bearer_e5_4_secret") {
                bearer_srv.fetch_add(1, Ordering::SeqCst);
            }
            let response = "HTTP/1.1 200 OK\r\nContent-Length: 2\r\nConnection: close\r\n\r\nok";
            let _ = stream.write_all(response.as_bytes()).await;
            let _ = stream.flush().await;
        }
    });

    let client = OrionWsClient::start(OrionWsConfig {
        url: format!("ws://127.0.0.1:{port}/ws/voice"),
        auth_token: Some("fake_bearer_e5_4_secret".to_string()),
        initial_backoff: Duration::from_millis(20),
        max_backoff: Duration::from_millis(40),
        enable_jitter: false,
        ..Default::default()
    });
    let (handle, _audio_rx, worker) = client.split();
    let worker = worker.expect("worker join handle");

    // Allow enough time for several retry cycles if the worker were looping
    let joined = tokio::time::timeout(Duration::from_millis(500), worker).await;
    tokio::time::sleep(Duration::from_millis(120)).await;

    assert!(
        joined.is_ok(),
        "Expected worker to stop terminally on NonGatewayHttpResponse"
    );
    assert_eq!(
        request_count.load(Ordering::SeqCst),
        1,
        "Expected only 1 request without retrying against non-gateway HTTP service"
    );
    assert_eq!(
        bearer_count.load(Ordering::SeqCst),
        0,
        "FIX-15 H-1: the Bearer must never reach a non-gateway HTTP service"
    );
    match handle.status() {
        ConnectionStatus::Failed { ref error } => {
            assert!(
                error.contains("non-gateway HTTP response"),
                "Unexpected error text: {error}"
            );
            assert!(
                !error.contains("fake_bearer_e5_4_secret"),
                "Secret leaked in error status: {error}"
            );
        }
        other => panic!("Expected ConnectionStatus::Failed, got: {other:?}"),
    }

    server_task.abort();
}
