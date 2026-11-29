//! FIX-15 H-1: the gateway Bearer (`DEADMAN_SECRET_KEY`, Creator level) must never reach a
//! service that is not a WebSocket gateway, nor travel in clear text to a remote host.
#![allow(clippy::result_large_err)]

use std::sync::{Arc, Mutex};
use std::time::Duration;

use futures_util::SinkExt;
use tokio::io::{AsyncReadExt, AsyncWriteExt};
use tokio::net::TcpListener;
use tokio_tungstenite::tungstenite::protocol::CloseFrame;
use tokio_tungstenite::tungstenite::protocol::Message;
use tokio_tungstenite::tungstenite::protocol::frame::coding::CloseCode;

use orion_net_ws::{ConnectionStatus, OrionWsClient, OrionWsConfig, WsClientError, connect};

const SECRET: &str = "fake_bearer_fix15_h1_secret";

/// A foreign HTTP service on the gateway port (e.g. OpenJev on :8765) must receive the
/// handshake WITHOUT the Bearer: zero leaks, and the client stops terminally.
#[tokio::test]
async fn fix15_h1_foreign_http_service_never_receives_the_bearer() {
    let listener = TcpListener::bind("127.0.0.1:0").await.unwrap();
    let port = listener.local_addr().unwrap().port();
    let seen: Arc<Mutex<Vec<String>>> = Arc::new(Mutex::new(Vec::new()));
    let seen_srv = Arc::clone(&seen);
    let server = tokio::spawn(async move {
        while let Ok((mut stream, _)) = listener.accept().await {
            let mut buf = [0u8; 4096];
            let n = stream.read(&mut buf).await.unwrap_or(0);
            seen_srv
                .lock()
                .unwrap()
                .push(String::from_utf8_lossy(&buf[..n]).into_owned());
            let _ = stream
                .write_all(b"HTTP/1.1 200 OK\r\nContent-Length: 2\r\nConnection: close\r\n\r\nok")
                .await;
        }
    });

    let client = OrionWsClient::start(OrionWsConfig {
        url: format!("ws://127.0.0.1:{port}/ws/voice"),
        auth_token: Some(SECRET.to_string()),
        initial_backoff: Duration::from_millis(20),
        max_backoff: Duration::from_millis(40),
        enable_jitter: false,
        ..Default::default()
    });
    let (handle, _audio, worker) = client.split();
    let joined = tokio::time::timeout(Duration::from_secs(2), worker.expect("worker")).await;
    assert!(joined.is_ok(), "client must stop on a non-gateway service");

    let requests = seen.lock().unwrap().clone();
    assert!(!requests.is_empty(), "the probe reached the service");
    for raw in &requests {
        assert!(
            !raw.contains(SECRET) && !raw.to_ascii_lowercase().contains("authorization"),
            "credential leaked to a foreign service: {raw}"
        );
    }
    assert!(matches!(handle.status(), ConnectionStatus::Failed { .. }));
    server.abort();
}

/// Against a real gateway (101 then 4001 for anonymous, like `voice_gateway.py`) the first
/// handshake carries no credential and the Bearer is sent only after the 101 was observed.
#[tokio::test]
async fn fix15_h1_bearer_only_after_gateway_answered_101() {
    let listener = TcpListener::bind("127.0.0.1:0").await.unwrap();
    let port = listener.local_addr().unwrap().port();
    let auth_per_conn: Arc<Mutex<Vec<Option<String>>>> = Arc::new(Mutex::new(Vec::new()));
    let log = Arc::clone(&auth_per_conn);
    let server = tokio::spawn(async move {
        while let Ok((stream, _)) = listener.accept().await {
            let mut auth: Option<String> = None;
            let ws = tokio_tungstenite::accept_hdr_async(
                stream,
                |req: &tokio_tungstenite::tungstenite::handshake::server::Request, resp| {
                    auth = req
                        .headers()
                        .get("Authorization")
                        .and_then(|h| h.to_str().ok())
                        .map(str::to_string);
                    Ok(resp)
                },
            )
            .await;
            log.lock().unwrap().push(auth.clone());
            if let Ok(mut ws) = ws {
                if auth.as_deref() == Some(&format!("Bearer {SECRET}")) {
                    let status = serde_json::json!({"type": "status", "state": "connected"});
                    let _ = ws.send(Message::Text(status.to_string().into())).await;
                    tokio::time::sleep(Duration::from_secs(5)).await;
                } else {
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

    let client = OrionWsClient::start(OrionWsConfig {
        url: format!("ws://127.0.0.1:{port}/ws/voice"),
        auth_token: Some(SECRET.to_string()),
        initial_backoff: Duration::from_millis(20),
        max_backoff: Duration::from_millis(40),
        enable_jitter: false,
        ..Default::default()
    });
    let handle = client.handle();
    let mut connected = false;
    for _ in 0..100 {
        if handle.status().is_connected() {
            connected = true;
            break;
        }
        tokio::time::sleep(Duration::from_millis(20)).await;
    }
    assert!(connected, "client must connect after the anonymous probe");
    let log = auth_per_conn.lock().unwrap().clone();
    assert!(log.len() >= 2, "probe + authenticated connection: {log:?}");
    assert_eq!(log[0], None, "first handshake must not carry the Bearer");
    assert_eq!(log[1].as_deref(), Some(format!("Bearer {SECRET}").as_str()));
    client.shutdown().await.unwrap();
    server.abort();
}

/// A credential over clear-text `ws://` to a non-loopback host is refused before any I/O.
#[tokio::test]
async fn fix15_h1_refuses_bearer_over_cleartext_to_remote_host() {
    for url in [
        "ws://192.0.2.10:8765/ws/voice",
        "ws://gateway.example.com/ws/voice",
    ] {
        for query_fallback in [false, true] {
            let cfg = OrionWsConfig {
                url: url.to_string(),
                auth_token: Some(SECRET.to_string()),
                use_query_token_fallback: query_fallback,
                connect_timeout: Duration::from_millis(200),
                ..Default::default()
            };
            match connect(&cfg).await {
                Err(WsClientError::InvalidUrl(msg)) => {
                    assert!(!msg.contains(SECRET), "{msg}");
                }
                other => {
                    panic!("{url} (query={query_fallback}): expected InvalidUrl, got {other:?}")
                }
            }
        }
    }
}
