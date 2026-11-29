//! End-to-end integration tests for Orion GPUI desktop client.
//!
//! The mocks emit the literal JSON that `voice_gateway.py` / `desktop_hud.py` produce
//! (Python key names, `json.dumps` format), never the Rust `Serialize` of the client types.
//!
//! Scenarios:
//! 1. Conversación completa: status inicial, transcripciones, tool_call.
//! 2. Barge-in: el `interrupted` vacía la cola de audio de salida y las barras del store.
//! 3. Token inválido: error claro sin bucle de reconexión.
//! 4. Gateway reconnect: el gateway cae y vuelve -> el cliente reconecta.
//! 5. Telemetría PSU: >= 270 W genera la alerta en el store (derivada, no copiada).
//! 6. Mood desconocido: se trata sin panic.
//!
//! Los escenarios 7 a 15 cubren el contrato Python (QA-1 Q1-01..Q1-04, Q1-13) y la
//! fidelidad del mock (Q1-03).

use std::time::{Duration, Instant};

use futures_util::{SinkExt, StreamExt};
use tokio::time::{sleep, timeout};
use tokio_tungstenite::tungstenite::Message;
use tokio_tungstenite::tungstenite::client::IntoClientRequest;

use orion_audio_out::AudioOutputEngine;
use orion_e2e::mock_http_server::default_test_hud_payload;
use orion_e2e::{
    MockHttpConfig, MockHttpServer, MockVoiceGateway, MockVoiceGatewayConfig,
    PYTHON_HUD_FIXTURE_HEARTBEAT_ALIASES, PYTHON_HUD_FIXTURE_NULL_SPAN,
};
use orion_net_http::{HttpGatewayClient, HudPoller};
use orion_net_ws::{ConnectionStatus, OrionWsClient, OrionWsConfig, VoiceServerEvent};
use orion_protocol::mood::{MoodSnapshot, MoodType};
use orion_protocol::tools::ToolExecutionStatus;
use orion_state::OrionHudStore;

const TEST_TIMEOUT: Duration = Duration::from_secs(10);

/// Helper: wait until client connection status satisfies a predicate.
async fn wait_for_status<F>(client: &OrionWsClient, predicate: F, max_wait: Duration) -> bool
where
    F: Fn(&ConnectionStatus) -> bool,
{
    let mut status_rx = client.handle().subscribe_status();
    let start = Instant::now();

    if predicate(&client.handle().status()) {
        return true;
    }

    while start.elapsed() < max_wait {
        if let Ok(Ok(())) = timeout(Duration::from_millis(50), status_rx.changed()).await
            && predicate(&status_rx.borrow())
        {
            return true;
        }
    }
    predicate(&client.handle().status())
}

/// Helper: poll a condition until it holds or `max_wait` elapses (no fixed sleeps).
async fn wait_until<F: Fn() -> bool>(cond: F, max_wait: Duration) -> bool {
    let start = Instant::now();
    while start.elapsed() < max_wait {
        if cond() {
            return true;
        }
        sleep(Duration::from_millis(10)).await;
    }
    cond()
}

/// Starts a WS client and a bridge into a store. The event subscription is taken right
/// after `start()` and before any `.await`, so on the current-thread test runtime the
/// worker cannot have connected yet and the initial `status` frame is never lost (Q1-19).
fn start_client_with_store(
    gateway: &MockVoiceGateway,
    token: &str,
) -> (OrionWsClient, OrionHudStore, tokio::task::JoinHandle<()>) {
    let client = OrionWsClient::start(OrionWsConfig {
        url: gateway.ws_url(),
        auth_token: Some(token.to_string()),
        use_query_token_fallback: true,
        initial_backoff: Duration::from_millis(100),
        max_backoff: Duration::from_secs(1),
        ..Default::default()
    });
    let mut event_rx = client.handle().subscribe_events();
    let store = OrionHudStore::new();
    let store_clone = store.clone();
    let bridge = tokio::spawn(async move {
        while let Ok(event) = event_rx.recv().await {
            store_clone.apply_voice_event(event);
        }
    });
    (client, store, bridge)
}

fn gateway_config(token: &str) -> MockVoiceGatewayConfig {
    MockVoiceGatewayConfig {
        auth_token: Some(token.to_string()),
        ..Default::default()
    }
}

// -----------------------------------------------------------------------------
// Scenario 1: Conversación completa con transcripciones y tool_call
// -----------------------------------------------------------------------------
#[tokio::test]
async fn test_scenario_1_full_conversation_and_tool_call() {
    let _ = tracing_subscriber::fmt().with_test_writer().try_init();

    let fake_token = "valid-fake-session-token-scenario-1";
    let gateway = MockVoiceGateway::start(gateway_config(fake_token))
        .await
        .expect("gateway started");
    let (client, store, bridge_handle) = start_client_with_store(&gateway, fake_token);

    // The initial `status: connected` frame reaches the store (it used to be lost).
    assert!(
        wait_until(|| store.snapshot().is_connected(), TEST_TIMEOUT).await,
        "store must receive the initial status frame"
    );
    assert_eq!(store.snapshot().model, "gemini-3.8-live");

    // 1. Client sends 16kHz PCM audio chunk to simulate user mic input
    client
        .handle()
        .send_audio(vec![0x10u8; 320])
        .await
        .expect("mic audio sent");
    let metrics = gateway.metrics().clone();
    assert!(
        wait_until(
            || metrics
                .audio_bytes_received
                .load(std::sync::atomic::Ordering::SeqCst)
                >= 320,
            TEST_TIMEOUT
        )
        .await,
        "Gateway must receive client mic audio"
    );

    // 2-5. Transcriptions, tool_call and turn_complete in Python format.
    gateway
        .send_transcription(
            "User",
            "Hola Orion, ¿puedes verificar el estado del sistema?",
        )
        .expect("user transcription sent");
    gateway
        .send_transcription(
            "Orion",
            "Claro, ejecutando diagnóstico de hardware y telemetría...",
        )
        .expect("orion transcription sent");
    gateway
        .send_tool_call(
            "system_hardware_probe",
            serde_json::json!({"target": "gpu_rtx_3080_ti", "mode": "quick"}),
            serde_json::json!({"status": "nominal", "temperature_c": 54, "power_w": 215.5}),
        )
        .expect("tool call sent");
    gateway.send_turn_complete().expect("turn complete sent");

    assert!(
        wait_until(
            || {
                let s = store.snapshot();
                s.transcript_entries.len() == 2 && s.tool_entries.len() == 1
            },
            TEST_TIMEOUT
        )
        .await,
        "events must reach the store"
    );

    let snap = store.snapshot();
    assert_eq!(snap.transcript_entries[0].speaker, "User");
    assert_eq!(
        snap.transcript_entries[0].text,
        "Hola Orion, ¿puedes verificar el estado del sistema?"
    );
    assert_eq!(snap.transcript_entries[1].speaker, "Orion");
    assert_eq!(
        snap.transcript_entries[1].text,
        "Claro, ejecutando diagnóstico de hardware y telemetría..."
    );

    let tool = &snap.tool_entries[0];
    assert_eq!(tool.name, "system_hardware_probe");
    assert_eq!(tool.status, ToolExecutionStatus::Success);
    assert_eq!(tool.args["target"], "gpu_rtx_3080_ti");
    assert_eq!(tool.result.as_ref().unwrap()["status"], "nominal");

    bridge_handle.abort();
    let _ = client.shutdown().await;
}

// -----------------------------------------------------------------------------
// Scenario 2: Barge-in vacía la cola de audio de salida
// -----------------------------------------------------------------------------
#[tokio::test]
async fn test_scenario_2_barge_in_flushes_audio_output() {
    let _ = tracing_subscriber::fmt().with_test_writer().try_init();

    let fake_token = "valid-fake-token-barge-in";
    let gateway = MockVoiceGateway::start(gateway_config(fake_token))
        .await
        .expect("gateway started");

    let client = OrionWsClient::start(OrionWsConfig {
        url: gateway.ws_url(),
        auth_token: Some(fake_token.to_string()),
        use_query_token_fallback: true,
        initial_backoff: Duration::from_millis(100),
        ..Default::default()
    });
    let mut event_rx = client.handle().subscribe_events();

    let connected = wait_for_status(&client, |s| s.is_connected(), TEST_TIMEOUT).await;
    assert!(connected, "Client should be connected");

    let store = OrionHudStore::new();
    let audio_engine = AudioOutputEngine::new_mock(48000, 2);

    let mut pcm24k_chunk = Vec::with_capacity(960);
    for _ in 0..480 {
        pcm24k_chunk.push(0x20);
        pcm24k_chunk.push(0x10);
    }
    audio_engine
        .push_pcm24k(&pcm24k_chunk)
        .expect("audio queued");
    assert!(audio_engine.is_playing(), "Audio engine should be playing");
    assert!(audio_engine.ring_buffer().available_samples() > 0);

    store.push_output_bars(&[0.7, 0.8, 0.9, 0.6]);
    assert!(store.snapshot().output_active);

    gateway.send_interrupted().expect("interrupted sent");

    let event = timeout(Duration::from_secs(2), async {
        loop {
            let ev = event_rx.recv().await.expect("channel valid");
            if matches!(ev, VoiceServerEvent::Interrupted { .. }) {
                return ev;
            }
        }
    })
    .await
    .expect("interrupted event received within timeout");

    // NOTE (Q1-19): this measures `store.apply_voice_event` + `AudioOutputEngine::flush`
    // called by hand, not the production path (`orion_app::bridge::process_server_event`).
    // It bounds the cost of those two calls only.
    let t0 = Instant::now();
    store.apply_voice_event(event);
    audio_engine.flush();
    let store_and_flush = t0.elapsed();
    assert!(
        store_and_flush < Duration::from_millis(10),
        "store reducer + audio-out flush took {store_and_flush:?}, expected < 10ms"
    );

    assert_eq!(
        audio_engine.ring_buffer().available_samples(),
        0,
        "Audio output queue must be completely flushed"
    );
    assert!(!audio_engine.is_playing(), "Audio engine must stop playing");

    let snap = store.snapshot();
    assert!(snap.output_bars.iter().all(|&b| b == 0.0));
    assert_eq!(snap.output_rms, 0.0);
    assert!(snap.is_interrupted);

    let _ = client.shutdown().await;
}

// -----------------------------------------------------------------------------
// Scenario 3: Token inválido: error claro sin bucle de reconexión
// -----------------------------------------------------------------------------
#[tokio::test]
async fn test_scenario_3_invalid_token_rejects_without_reconnect_loop() {
    let _ = tracing_subscriber::fmt().with_test_writer().try_init();

    let valid_token = "valid-fake-creator-key-777";
    let invalid_token = "invalid-fake-attacker-key-000";

    let gateway = MockVoiceGateway::start(gateway_config(valid_token))
        .await
        .expect("gateway started");

    let client = OrionWsClient::start(OrionWsConfig {
        url: gateway.ws_url(),
        auth_token: Some(invalid_token.to_string()),
        use_query_token_fallback: true,
        initial_backoff: Duration::from_millis(80),
        max_backoff: Duration::from_millis(200),
        ..Default::default()
    });

    let reached_failed = wait_for_status(
        &client,
        |s| matches!(s, ConnectionStatus::Failed { .. }),
        TEST_TIMEOUT,
    )
    .await;
    assert!(reached_failed, "Client must enter ConnectionStatus::Failed");

    if let ConnectionStatus::Failed { error } = client.handle().status() {
        assert!(
            error.contains("4001") || error.contains("Unauthorized"),
            "Error message must specify 4001 Unauthorized, got: {error}"
        );
    } else {
        panic!("Status was not Failed");
    }

    // Negative check: wait longer than initial_backoff + max_backoff on purpose.
    sleep(Duration::from_millis(350)).await;
    let current_status = client.handle().status();
    assert!(
        matches!(current_status, ConnectionStatus::Failed { .. }),
        "Client must remain in Failed state without reconnecting, got: {current_status:?}"
    );

    let m = gateway.metrics();
    // FIX-15 H-1: one anonymous probe (101 + 4001, never carries the token) plus exactly one
    // credentialed attempt; no reconnect loop.
    assert_eq!(
        m.connections_rejected
            .load(std::sync::atomic::Ordering::SeqCst),
        2
    );
    assert_eq!(
        m.connections_accepted
            .load(std::sync::atomic::Ordering::SeqCst),
        0
    );

    let _ = client.shutdown().await;
}

// -----------------------------------------------------------------------------
// Scenario 4: El gateway cae y vuelve: reconexión
// -----------------------------------------------------------------------------
#[tokio::test]
async fn test_scenario_4_gateway_crash_and_reconnect() {
    let _ = tracing_subscriber::fmt().with_test_writer().try_init();

    let fake_token = "valid-fake-reconnect-token-123";
    let mut gateway = MockVoiceGateway::start(gateway_config(fake_token))
        .await
        .expect("gateway started");
    let bound_addr = gateway.local_addr();

    let client = OrionWsClient::start(OrionWsConfig {
        url: gateway.ws_url(),
        auth_token: Some(fake_token.to_string()),
        use_query_token_fallback: true,
        initial_backoff: Duration::from_millis(100),
        max_backoff: Duration::from_millis(500),
        ..Default::default()
    });

    assert!(wait_for_status(&client, |s| s.is_connected(), TEST_TIMEOUT).await);

    gateway.stop().await;

    let reconnecting = wait_for_status(
        &client,
        |s| {
            matches!(
                s,
                ConnectionStatus::Reconnecting | ConnectionStatus::Connecting
            )
        },
        TEST_TIMEOUT,
    )
    .await;
    assert!(reconnecting, "Client should detect gateway drop");

    let _restarted_gateway = MockVoiceGateway::start_at(bound_addr, gateway_config(fake_token))
        .await
        .expect("gateway restarted on same port");

    let reconnected = wait_for_status(&client, |s| s.is_connected(), TEST_TIMEOUT).await;
    assert!(reconnected, "Client must automatically reconnect");

    let _ = client.shutdown().await;
}

// -----------------------------------------------------------------------------
// Scenario 5: Telemetría por encima de 270W genera alerta en el state
// -----------------------------------------------------------------------------
#[tokio::test]
async fn test_scenario_5_power_draw_above_270w_triggers_alert() {
    let _ = tracing_subscriber::fmt().with_test_writer().try_init();

    let fake_token = "valid-fake-token-telemetry-hud";
    let mut high_power_payload = default_test_hud_payload();

    // 282.5 W with the flag deliberately OFF: the store must derive the alert itself (Q1-19).
    if let Some(hw) = &mut high_power_payload.hardware {
        hw.power_draw_w = 282.5;
        hw.psu_safe_cap_w = 270.0;
        hw.power_cap_alert = false;
    }

    let server = MockHttpServer::start(
        MockHttpConfig {
            auth_token: Some(fake_token.to_string()),
            ..Default::default()
        }
        .with_payload(&high_power_payload),
    )
    .await
    .expect("mock HTTP server started");

    let http_client = HttpGatewayClient::new(server.base_url(), Some(fake_token.to_string()))
        .expect("valid http client");

    let poller = HudPoller::new(http_client.clone()).with_interval(Duration::from_millis(50));
    let poll_state = poller.poll_once().await;
    assert!(poll_state.is_online());
    let payload = poll_state.payload().expect("payload available");

    let hw = payload.hardware.as_ref().expect("hardware telemetry");
    assert!(hw.power_draw_w >= 270.0);
    assert!(!hw.power_cap_alert, "the served flag is off on purpose");
    assert!(hw.is_over_psu_cap());

    let store = OrionHudStore::new();
    store.update_telemetry(hw.clone());

    let snap = store.snapshot();
    assert!(snap.is_over_psu_cap());
    assert!(
        snap.telemetry.power_cap_alert,
        "Store must derive power_cap_alert from power_draw_w >= cap"
    );
    assert!(snap.telemetry_history.last().unwrap().power_cap_alert);
}

// -----------------------------------------------------------------------------
// Scenario 6: Mood desconocido se trata sin panic
// -----------------------------------------------------------------------------
#[tokio::test]
async fn test_scenario_6_unknown_mood_handled_gracefully_without_panic() {
    let _ = tracing_subscriber::fmt().with_test_writer().try_init();

    let fake_token = "valid-fake-token-unknown-mood";
    let mut custom_payload = default_test_hud_payload();
    custom_payload.mood = MoodSnapshot {
        current_mood: MoodType::Unknown("HYPER_SENTINEL_NEO".to_string()),
        emoji: "🛡️".to_string(),
        energy: 0.95,
        patience: 0.15,
        sarcasm: 0.88,
        manual_override: true,
        updated_ts: 1_700_000_123.0,
    };

    let server = MockHttpServer::start(
        MockHttpConfig {
            auth_token: Some(fake_token.to_string()),
            ..Default::default()
        }
        .with_payload(&custom_payload),
    )
    .await
    .expect("mock HTTP server started");

    let http_client = HttpGatewayClient::new(server.base_url(), Some(fake_token.to_string()))
        .expect("http client");
    let fetched_payload = http_client
        .fetch_desktop_hud()
        .await
        .expect("Payload with unknown mood must deserialize cleanly");

    match &fetched_payload.mood.current_mood {
        MoodType::Unknown(custom_name) => assert_eq!(custom_name, "HYPER_SENTINEL_NEO"),
        other => panic!("Expected MoodType::Unknown, got: {other:?}"),
    }
    assert!(!fetched_payload.mood.current_mood.is_canonical());

    let store = OrionHudStore::new();
    store.update_mood(fetched_payload.mood);
    let snap = store.snapshot();
    assert_eq!(snap.mood.current_mood.as_str(), "HYPER_SENTINEL_NEO");
    assert_eq!(snap.mood.current_mood.default_emoji(), "✨");
}

// -----------------------------------------------------------------------------
// Scenario 7: payload HTTP con la forma exacta de Python (Q1-03)
// -----------------------------------------------------------------------------
#[tokio::test]
async fn test_scenario_7_python_shaped_hud_payload_reaches_store() {
    let fake_token = "valid-fake-token-python-shape";
    let server = MockHttpServer::start(MockHttpConfig {
        auth_token: Some(fake_token.to_string()),
        ..Default::default() // PYTHON_HUD_FIXTURE
    })
    .await
    .expect("server");
    let http = HttpGatewayClient::new(server.base_url(), Some(fake_token.to_string())).unwrap();

    let payload = http.fetch_desktop_hud().await.expect("Python shape");
    assert_eq!(
        payload.mood.updated_ts, 1_700_000_000.0,
        "last_interaction_ts"
    );
    assert!(!payload.voice_gateway_connected, "Python never sends it");
    let hw = payload.hardware.clone().expect("hardware");
    assert_eq!(hw.gpu_name, "NVIDIA GeForce RTX 3080 Ti", "`gpu` key");
    assert_eq!(hw.timestamp, 0.0, "Python sends no hardware timestamp");
    assert_eq!(payload.recent_tools.len(), 2);
    assert_eq!(payload.recent_tools[0].id, "span_2");
    assert_eq!(
        payload.recent_tools[1].status,
        ToolExecutionStatus::Success,
        "`fallback` is a successful outcome"
    );
    assert_eq!(
        payload.recent_tools[1].args["url"],
        "https://example.invalid"
    );

    // The store stamps the receipt time (Q1-07) and merges spans oldest first (Q4-27).
    let store = OrionHudStore::new();
    store.update_telemetry(hw);
    assert!(store.snapshot().telemetry.timestamp > 0.0);
    assert_eq!(store.merge_tool_entries(payload.recent_tools), 2);
    let names: Vec<String> = store
        .snapshot()
        .tool_entries
        .iter()
        .map(|e| e.name.clone())
        .collect();
    assert_eq!(names, vec!["sirius_extract_page", "desktop_hud"]);
}

// -----------------------------------------------------------------------------
// Scenario 8: HUD con alias y claves canónicas a la vez (Q1-01)
// -----------------------------------------------------------------------------
#[tokio::test]
async fn test_scenario_8_hud_with_duplicated_heartbeat_aliases() {
    let fake_token = "valid-fake-token-aliases";
    let server = MockHttpServer::start(
        MockHttpConfig {
            auth_token: Some(fake_token.to_string()),
            ..Default::default()
        }
        .with_payload_json(PYTHON_HUD_FIXTURE_HEARTBEAT_ALIASES),
    )
    .await
    .expect("server");
    let http = HttpGatewayClient::new(server.base_url(), Some(fake_token.to_string())).unwrap();

    let payload = http
        .fetch_desktop_hud()
        .await
        .expect("alias + canonical keys must not break the HUD");
    assert_eq!(payload.mood.current_mood, MoodType::Focus);
    let hw = payload.hardware.expect("hardware");
    assert_eq!(hw.temperature_c, 66);
    assert_eq!(hw.power_draw_w, 250.0);
    assert_eq!(hw.vram_used_mb, 4000);
    assert_eq!(
        hw.source,
        orion_protocol::TelemetrySource::Local,
        "unknown `source: nvml` is tolerated (Q1-15)"
    );
}

// -----------------------------------------------------------------------------
// Scenario 9: span con `status`/`name` null (Q1-04)
// -----------------------------------------------------------------------------
#[tokio::test]
async fn test_scenario_9_null_span_columns_do_not_break_payload() {
    let fake_token = "valid-fake-token-null-span";
    let server = MockHttpServer::start(
        MockHttpConfig {
            auth_token: Some(fake_token.to_string()),
            ..Default::default()
        }
        .with_payload_json(PYTHON_HUD_FIXTURE_NULL_SPAN),
    )
    .await
    .expect("server");
    let http = HttpGatewayClient::new(server.base_url(), Some(fake_token.to_string())).unwrap();

    let payload = http
        .fetch_desktop_hud()
        .await
        .expect("null span columns must not break the HUD");
    assert_eq!(payload.recent_tools.len(), 2);
    assert_eq!(payload.recent_tools[0].name, "");
    assert_eq!(payload.recent_tools[0].status, ToolExecutionStatus::Pending);
    assert_eq!(payload.recent_tools[1].status, ToolExecutionStatus::Failed);
    assert!(payload.hardware.is_some());
}

// -----------------------------------------------------------------------------
// Scenario 10: solo `GET /api/desktop/hud` sirve el HUD (Q1-03)
// -----------------------------------------------------------------------------
#[tokio::test]
async fn test_scenario_10_other_routes_return_404() {
    let fake_token = "valid-fake-token-routes";
    let server = MockHttpServer::start(MockHttpConfig {
        auth_token: Some(fake_token.to_string()),
        ..Default::default()
    })
    .await
    .expect("server");
    let http = HttpGatewayClient::new(server.base_url(), Some(fake_token.to_string())).unwrap();

    // The client fallback tolerates 404s and synthesizes a degraded payload; what matters
    // is that `/api/status` and `/api/health` no longer receive the HUD body.
    let fallback = http.fetch_fallback_status_and_health().await;
    assert_eq!(
        server.not_found_count(),
        2,
        "/api/status and /api/health must answer 404"
    );
    if let Ok(degraded) = fallback {
        assert!(
            degraded.hardware.is_none(),
            "fallback must not see HUD data"
        );
    }
    assert!(http.fetch_desktop_hud().await.is_ok());
    assert_eq!(server.not_found_count(), 2);
}

// -----------------------------------------------------------------------------
// Scenario 11: cambio de voz mantiene la conexión (Q1-02)
// -----------------------------------------------------------------------------
#[tokio::test]
async fn test_scenario_11_voice_change_keeps_store_connected() {
    let fake_token = "valid-fake-token-voice-change";
    let gateway = MockVoiceGateway::start(gateway_config(fake_token))
        .await
        .expect("gateway");
    let (client, store, bridge) = start_client_with_store(&gateway, fake_token);

    assert!(wait_until(|| store.snapshot().is_connected(), TEST_TIMEOUT).await);

    client
        .handle()
        .change_voice("Puck")
        .await
        .expect("config sent");
    assert!(
        wait_until(|| store.snapshot().voice == "Puck", TEST_TIMEOUT).await,
        "voice_updated must reach the store"
    );
    assert_eq!(
        store.snapshot().connection,
        ConnectionStatus::Connected,
        "`voice_updated` is informational, not a disconnection"
    );

    bridge.abort();
    let _ = client.shutdown().await;
}

// -----------------------------------------------------------------------------
// Scenario 12: ping/pong con RTT
// -----------------------------------------------------------------------------
#[tokio::test]
async fn test_scenario_12_ping_pong_measures_latency() {
    let fake_token = "valid-fake-token-ping";
    let gateway = MockVoiceGateway::start(gateway_config(fake_token))
        .await
        .expect("gateway");
    let (client, _store, bridge) = start_client_with_store(&gateway, fake_token);
    assert!(wait_for_status(&client, |s| s.is_connected(), TEST_TIMEOUT).await);

    client.handle().send_ping().await.expect("ping sent");
    let handle = client.handle();
    assert!(
        wait_until(|| handle.latest_latency().is_some(), TEST_TIMEOUT).await,
        "the Python-format pong must produce an RTT sample"
    );
    assert!(
        gateway
            .metrics()
            .pings_received
            .load(std::sync::atomic::Ordering::SeqCst)
            >= 1
    );

    bridge.abort();
    let _ = client.shutdown().await;
}

async fn raw_ws_connect(
    url: &str,
    bearer: Option<&str>,
) -> tokio_tungstenite::WebSocketStream<tokio_tungstenite::MaybeTlsStream<tokio::net::TcpStream>> {
    let mut req = url.into_client_request().expect("request");
    if let Some(b) = bearer {
        req.headers_mut().insert(
            "Authorization",
            format!("Bearer {b}").parse().expect("header"),
        );
    }
    let (ws, _) = tokio_tungstenite::connect_async(req)
        .await
        .expect("handshake");
    ws
}

/// Reads frames until a text frame with `type` arrives; returns its JSON.
async fn next_text_of_type(
    ws: &mut tokio_tungstenite::WebSocketStream<
        tokio_tungstenite::MaybeTlsStream<tokio::net::TcpStream>,
    >,
    wanted: &str,
) -> serde_json::Value {
    timeout(TEST_TIMEOUT, async {
        loop {
            match ws.next().await {
                Some(Ok(Message::Text(t))) => {
                    let v: serde_json::Value = serde_json::from_str(&t).expect("json");
                    if v["type"] == wanted {
                        return v;
                    }
                }
                Some(Ok(_)) => {}
                other => panic!("socket ended before `{wanted}`: {other:?}"),
            }
        }
    })
    .await
    .expect("frame within timeout")
}

// -----------------------------------------------------------------------------
// Scenario 13: auth con query erróneo y header válido se acepta (Q1-03)
// -----------------------------------------------------------------------------
#[tokio::test]
async fn test_scenario_13_wrong_query_token_falls_back_to_bearer_header() {
    let fake_token = "valid-fake-token-header";
    let gateway = MockVoiceGateway::start(gateway_config(fake_token))
        .await
        .expect("gateway");

    let url = format!("{}?token=wrong-fake-token", gateway.ws_url());
    let mut ws = raw_ws_connect(&url, Some(fake_token)).await;
    let status = next_text_of_type(&mut ws, "status").await;
    assert_eq!(status["state"], "connected");
    assert_eq!(
        gateway
            .metrics()
            .connections_accepted
            .load(std::sync::atomic::Ordering::SeqCst),
        1
    );
}

// -----------------------------------------------------------------------------
// Scenario 14: tras el `interrupt` del cliente el audio queda bloqueado (Q1-03)
// -----------------------------------------------------------------------------
#[tokio::test]
async fn test_scenario_14_client_interrupt_gates_audio_until_turn_complete() {
    let fake_token = "valid-fake-token-gating";
    let gateway = MockVoiceGateway::start(gateway_config(fake_token))
        .await
        .expect("gateway");
    let mut ws = raw_ws_connect(&gateway.ws_url(), Some(fake_token)).await;
    next_text_of_type(&mut ws, "status").await;

    ws.send(Message::Text(r#"{"type": "interrupt"}"#.into()))
        .await
        .expect("interrupt sent");
    next_text_of_type(&mut ws, "interrupted").await;

    // Audio of the interrupted turn is dropped by the gateway.
    gateway.send_audio_24k(vec![1, 2, 3, 4]).expect("audio");
    let metrics = gateway.metrics().clone();
    assert!(
        wait_until(
            || metrics
                .audio_frames_gated
                .load(std::sync::atomic::Ordering::SeqCst)
                == 1,
            TEST_TIMEOUT
        )
        .await
    );

    // `turn_complete` re-opens the gate: the next chunk is delivered.
    gateway.send_turn_complete().expect("turn_complete");
    next_text_of_type(&mut ws, "turn_complete").await;
    gateway.send_audio_24k(vec![9, 9]).expect("audio");
    let got = timeout(TEST_TIMEOUT, async {
        loop {
            if let Some(Ok(Message::Binary(b))) = ws.next().await {
                return b;
            }
        }
    })
    .await
    .expect("audio after turn_complete");
    assert_eq!(&got[..], &[9, 9]);
}

// -----------------------------------------------------------------------------
// Scenario 15: evento desconocido del gateway se ignora (Q1-13)
// -----------------------------------------------------------------------------
#[tokio::test]
async fn test_scenario_15_unknown_gateway_event_is_ignored() {
    let fake_token = "valid-fake-token-unknown-event";
    let gateway = MockVoiceGateway::start(gateway_config(fake_token))
        .await
        .expect("gateway");
    let (client, store, bridge) = start_client_with_store(&gateway, fake_token);
    assert!(wait_until(|| store.snapshot().is_connected(), TEST_TIMEOUT).await);

    gateway
        .send_raw_text(r#"{"type": "usage_metadata", "total_tokens": 42}"#)
        .expect("unknown event");
    gateway
        .send_transcription("Orion", "sigo aquí")
        .expect("transcription");

    assert!(
        wait_until(
            || store.snapshot().transcript_entries.len() == 1,
            TEST_TIMEOUT
        )
        .await,
        "events after an unknown type keep flowing"
    );
    assert!(store.snapshot().is_connected());

    bridge.abort();
    let _ = client.shutdown().await;
}
