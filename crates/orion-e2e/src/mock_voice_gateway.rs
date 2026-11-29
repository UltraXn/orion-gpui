use std::net::SocketAddr;
use std::sync::Arc;
use std::sync::atomic::{AtomicBool, AtomicUsize, Ordering};

use futures_util::{SinkExt, StreamExt};
use parking_lot::Mutex;
use serde_json::{Value, json};
use tokio::net::TcpListener;
use tokio::sync::{broadcast, mpsc};
use tokio_tungstenite::tungstenite::handshake::server::{Request, Response};
use tokio_tungstenite::tungstenite::protocol::frame::coding::CloseCode;
use tokio_tungstenite::tungstenite::protocol::{CloseFrame, Message};
use tokio_util::sync::CancellationToken;

use orion_protocol::{VoiceClientCommand, VoiceServerEvent};

use crate::py_json::dumps_object;

/// Configuration options for the Mock Voice Gateway.
#[derive(Debug, Clone)]
pub struct MockVoiceGatewayConfig {
    /// Expected authentication token (e.g. "valid-fake-token").
    pub auth_token: Option<String>,
    /// Model name sent in initial status event. Default "gemini-3.8-live".
    pub model: String,
    /// Active voice name sent in initial status event. Default "Fenrir".
    pub voice: String,
    /// Whether to automatically send the connected status frame on client connect.
    pub auto_send_status: bool,
}

impl Default for MockVoiceGatewayConfig {
    fn default() -> Self {
        Self {
            auth_token: Some("valid-fake-token-secret-123".to_string()),
            model: "gemini-3.8-live".to_string(),
            voice: "Fenrir".to_string(),
            auto_send_status: true,
        }
    }
}

/// Outgoing control messages injected by tests towards connected clients.
#[derive(Debug, Clone)]
pub enum MockServerMessage {
    Text(String),
    Binary(Vec<u8>),
    Close(u16, String),
}

/// Thread-safe in-memory recorder of events received from clients.
#[derive(Debug, Default)]
pub struct MockGatewayMetrics {
    pub connections_accepted: AtomicUsize,
    pub connections_rejected: AtomicUsize,
    pub pings_received: AtomicUsize,
    pub interrupts_received: AtomicUsize,
    pub audio_bytes_received: AtomicUsize,
    /// Audio frames dropped because the client interrupted (`audio_gated`).
    pub audio_frames_gated: AtomicUsize,
    pub client_commands: Mutex<Vec<VoiceClientCommand>>,
}

// --- Frames with the exact text `voice_gateway.py` sends (`json.dumps`, key order kept) ---

/// `{"type": "status", "state": "connected", ...}` sent right after auth.
pub fn py_status_connected(model: &str, voice: &str) -> String {
    dumps_object(&[
        ("type", json!("status")),
        ("state", json!("connected")),
        ("model", json!(model)),
        ("voice", json!(voice)),
        ("sample_rate_in", json!(16000)),
        ("sample_rate_out", json!(24000)),
    ])
}

/// `{"type": "status", "state": "voice_updated", "voice": ...}` after a client `config`.
pub fn py_status_voice_updated(voice: &str) -> String {
    dumps_object(&[
        ("type", json!("status")),
        ("state", json!("voice_updated")),
        ("voice", json!(voice)),
    ])
}

pub fn py_transcription(speaker: &str, text: &str) -> String {
    dumps_object(&[
        ("type", json!("transcription")),
        ("speaker", json!(speaker)),
        ("text", json!(text)),
    ])
}

pub fn py_tool_call(name: &str, args: &Value, result: &Value) -> String {
    dumps_object(&[
        ("type", json!("tool_call")),
        ("name", json!(name)),
        ("args", args.clone()),
        ("result", result.clone()),
    ])
}

pub fn py_interrupted() -> String {
    dumps_object(&[("type", json!("interrupted"))])
}

pub fn py_turn_complete() -> String {
    dumps_object(&[("type", json!("turn_complete"))])
}

pub fn py_pong(timestamp: f64) -> String {
    dumps_object(&[("type", json!("pong")), ("timestamp", json!(timestamp))])
}

/// Python text for a [`VoiceServerEvent`]. `Unknown` has no Python counterpart and
/// maps to an event type the client does not know.
pub fn py_event(event: &VoiceServerEvent) -> String {
    match event {
        VoiceServerEvent::Status {
            state,
            model,
            voice,
            sample_rate_in,
            sample_rate_out,
        } => {
            let mut pairs: Vec<(&str, Value)> =
                vec![("type", json!("status")), ("state", json!(state))];
            if let Some(m) = model {
                pairs.push(("model", json!(m)));
            }
            if let Some(v) = voice {
                pairs.push(("voice", json!(v)));
            }
            if let Some(r) = sample_rate_in {
                pairs.push(("sample_rate_in", json!(r)));
            }
            if let Some(r) = sample_rate_out {
                pairs.push(("sample_rate_out", json!(r)));
            }
            dumps_object(&pairs)
        }
        VoiceServerEvent::Transcription { speaker, text } => py_transcription(speaker, text),
        VoiceServerEvent::Interrupted { .. } => py_interrupted(),
        VoiceServerEvent::ToolCall { name, args, result } => py_tool_call(name, args, result),
        VoiceServerEvent::TurnComplete => py_turn_complete(),
        VoiceServerEvent::Pong { timestamp } => py_pong(*timestamp),
        VoiceServerEvent::Unknown => dumps_object(&[("type", json!("usage_metadata"))]),
    }
}

/// Faithful in-memory Rust implementation of `voice_gateway.py`.
/// Runs on `127.0.0.1:0` with WebSocket support via `tokio-tungstenite`.
///
/// Not simulated: the 1008 "Client too slow" close (back-pressure of `_ClientSender`).
pub struct MockVoiceGateway {
    addr: SocketAddr,
    cancel_token: CancellationToken,
    server_task: Option<tokio::task::JoinHandle<()>>,
    msg_tx: broadcast::Sender<MockServerMessage>,
    metrics: Arc<MockGatewayMetrics>,
    is_running: Arc<AtomicBool>,
}

impl MockVoiceGateway {
    /// Spawns a new mock gateway listening on an OS-assigned ephemeral loopback port (`127.0.0.1:0`).
    pub async fn start(config: MockVoiceGatewayConfig) -> std::io::Result<Self> {
        let addr: SocketAddr = "127.0.0.1:0".parse().unwrap();
        Self::start_at(addr, config).await
    }

    /// Spawns a mock gateway bound to a specific socket address (useful for reconnection testing).
    pub async fn start_at(
        addr: SocketAddr,
        config: MockVoiceGatewayConfig,
    ) -> std::io::Result<Self> {
        let listener = TcpListener::bind(addr).await?;
        let bound_addr = listener.local_addr()?;

        let cancel_token = CancellationToken::new();
        let (msg_tx, _) = broadcast::channel(128);
        let metrics = Arc::new(MockGatewayMetrics::default());
        let is_running = Arc::new(AtomicBool::new(true));

        let server_task = tokio::spawn(run_server_loop(
            listener,
            config,
            msg_tx.clone(),
            metrics.clone(),
            cancel_token.clone(),
            is_running.clone(),
        ));

        Ok(Self {
            addr: bound_addr,
            cancel_token,
            server_task: Some(server_task),
            msg_tx,
            metrics,
            is_running,
        })
    }

    /// Bound IP socket address.
    pub fn local_addr(&self) -> SocketAddr {
        self.addr
    }

    /// Bound port number.
    pub fn port(&self) -> u16 {
        self.addr.port()
    }

    /// WebSocket URL formatted as `ws://127.0.0.1:{port}/ws/voice`.
    pub fn ws_url(&self) -> String {
        format!("ws://127.0.0.1:{}/ws/voice", self.addr.port())
    }

    /// Broadcast a raw text frame (e.g. a literal Python payload or an unknown event type).
    pub fn send_raw_text(&self, text: impl Into<String>) -> Result<(), String> {
        self.msg_tx
            .send(MockServerMessage::Text(text.into()))
            .map(|_| ())
            .map_err(|e| e.to_string())
    }

    /// Broadcast a VoiceServerEvent, encoded like Python's `json.dumps` (not with the
    /// Rust `Serialize`, to avoid a tautological round trip).
    pub fn send_event(&self, event: &VoiceServerEvent) -> Result<(), String> {
        self.send_raw_text(py_event(event))
    }

    /// Broadcast a transcription event (Speaker: User | Orion).
    pub fn send_transcription(
        &self,
        speaker: impl Into<String>,
        text: impl Into<String>,
    ) -> Result<(), String> {
        self.send_raw_text(py_transcription(&speaker.into(), &text.into()))
    }

    /// Broadcast a tool_call event.
    pub fn send_tool_call(
        &self,
        name: impl Into<String>,
        args: serde_json::Value,
        result: serde_json::Value,
    ) -> Result<(), String> {
        self.send_raw_text(py_tool_call(&name.into(), &args, &result))
    }

    /// Broadcast a server-side interrupted (Gemini barge-in) notification. Like
    /// `on_interrupted` in Python, it re-opens the audio gate.
    pub fn send_interrupted(&self) -> Result<(), String> {
        self.send_raw_text(py_interrupted())
    }

    /// Broadcast turn_complete notification (re-opens the audio gate).
    pub fn send_turn_complete(&self) -> Result<(), String> {
        self.send_raw_text(py_turn_complete())
    }

    /// Broadcast 24kHz PCM binary audio chunk to client.
    pub fn send_audio_24k(&self, pcm_bytes: Vec<u8>) -> Result<(), String> {
        self.msg_tx
            .send(MockServerMessage::Binary(pcm_bytes))
            .map(|_| ())
            .map_err(|e| e.to_string())
    }

    /// Forcibly disconnect connected clients with a close frame.
    pub fn force_close(&self, code: u16, reason: impl Into<String>) -> Result<(), String> {
        self.msg_tx
            .send(MockServerMessage::Close(code, reason.into()))
            .map(|_| ())
            .map_err(|e| e.to_string())
    }

    /// Access metrics recorder.
    pub fn metrics(&self) -> &Arc<MockGatewayMetrics> {
        &self.metrics
    }

    /// Stop the mock server and abort background worker.
    pub async fn stop(&mut self) {
        self.is_running.store(false, Ordering::Release);
        self.cancel_token.cancel();
        if let Some(task) = self.server_task.take() {
            let _ = task.await;
        }
    }
}

impl Drop for MockVoiceGateway {
    fn drop(&mut self) {
        self.is_running.store(false, Ordering::Release);
        self.cancel_token.cancel();
    }
}

async fn run_server_loop(
    listener: TcpListener,
    config: MockVoiceGatewayConfig,
    msg_tx: broadcast::Sender<MockServerMessage>,
    metrics: Arc<MockGatewayMetrics>,
    cancel_token: CancellationToken,
    is_running: Arc<AtomicBool>,
) {
    while !cancel_token.is_cancelled() {
        tokio::select! {
            _ = cancel_token.cancelled() => break,
            res = listener.accept() => {
                match res {
                    Ok((stream, _peer_addr)) => {
                        tokio::spawn(handle_connection(
                            stream,
                            config.clone(),
                            msg_tx.subscribe(),
                            metrics.clone(),
                            cancel_token.clone(),
                        ));
                    }
                    Err(_) => {
                        if !is_running.load(Ordering::Acquire) {
                            break;
                        }
                    }
                }
            }
        }
    }
}

/// `voice_gateway.py::_is_authorized`: a valid `?token=` wins; otherwise a valid
/// `Authorization: Bearer` header is still accepted.
fn is_authorized(expected: Option<&str>, query: Option<&str>, header: Option<&str>) -> bool {
    match expected {
        None => true,
        Some(exp) => query == Some(exp) || header == Some(exp),
    }
}

/// Returns the `type` of a server text frame, if it is JSON.
fn frame_type(text: &str) -> Option<String> {
    serde_json::from_str::<Value>(text)
        .ok()?
        .get("type")?
        .as_str()
        .map(str::to_string)
}

async fn handle_connection(
    stream: tokio::net::TcpStream,
    config: MockVoiceGatewayConfig,
    msg_rx: broadcast::Receiver<MockServerMessage>,
    metrics: Arc<MockGatewayMetrics>,
    cancel_token: CancellationToken,
) {
    let mut query_token: Option<String> = None;
    let mut header_token: Option<String> = None;

    #[allow(clippy::result_large_err)]
    let callback = |req: &Request, resp: Response| {
        query_token = req.uri().query().and_then(|q| {
            url::form_urlencoded::parse(q.as_bytes())
                .find(|(k, _)| k == "token")
                .map(|(_, v)| v.into_owned())
        });
        header_token = req.headers().get("authorization").and_then(|h| {
            h.to_str()
                .ok()
                .and_then(|s| s.strip_prefix("Bearer ").map(|t| t.trim().to_string()))
        });
        Ok(resp)
    };

    let ws_stream = match tokio_tungstenite::accept_hdr_async(stream, callback).await {
        Ok(ws) => ws,
        Err(_) => return,
    };

    let (mut ws_write, mut ws_read) = ws_stream.split();

    if !is_authorized(
        config.auth_token.as_deref(),
        query_token.as_deref(),
        header_token.as_deref(),
    ) {
        metrics.connections_rejected.fetch_add(1, Ordering::SeqCst);
        let close_msg = Message::Close(Some(CloseFrame {
            code: CloseCode::from(4001),
            reason: "Unauthorized".into(),
        }));
        let _ = ws_write.send(close_msg).await;
        let _ = ws_write.close().await;
        return;
    }

    metrics.connections_accepted.fetch_add(1, Ordering::SeqCst);

    if config.auto_send_status {
        let status = py_status_connected(&config.model, &config.voice);
        if ws_write.send(Message::Text(status.into())).await.is_err() {
            return;
        }
    }

    let (out_tx, mut out_rx) = mpsc::channel::<Message>(64);
    // `_ClientSender.audio_gated`: true after a client `interrupt`, until the session's
    // next `interrupted` or `turn_complete`.
    let audio_gated = Arc::new(AtomicBool::new(false));

    let mut bridge_rx = msg_rx;
    let out_tx_clone = out_tx.clone();
    let gated_bridge = audio_gated.clone();
    let metrics_bridge = metrics.clone();
    let bridge_task = tokio::spawn(async move {
        while let Ok(msg) = bridge_rx.recv().await {
            let m = match msg {
                MockServerMessage::Text(t) => {
                    if matches!(
                        frame_type(&t).as_deref(),
                        Some("interrupted" | "turn_complete")
                    ) {
                        gated_bridge.store(false, Ordering::SeqCst);
                    }
                    Message::Text(t.into())
                }
                MockServerMessage::Binary(b) => {
                    if gated_bridge.load(Ordering::SeqCst) {
                        metrics_bridge
                            .audio_frames_gated
                            .fetch_add(1, Ordering::SeqCst);
                        continue;
                    }
                    Message::Binary(b.into())
                }
                MockServerMessage::Close(code, reason) => Message::Close(Some(CloseFrame {
                    code: CloseCode::from(code),
                    reason: reason.into(),
                })),
            };
            if out_tx_clone.send(m).await.is_err() {
                break;
            }
        }
    });

    loop {
        tokio::select! {
            _ = cancel_token.cancelled() => {
                break;
            }

            Some(out_msg) = out_rx.recv() => {
                let is_close = matches!(out_msg, Message::Close(_));
                if ws_write.send(out_msg).await.is_err() {
                    break;
                }
                if is_close {
                    break;
                }
            }

            in_msg_opt = ws_read.next() => {
                match in_msg_opt {
                    Some(Ok(Message::Binary(pcm))) => {
                        metrics.audio_bytes_received.fetch_add(pcm.len(), Ordering::Relaxed);
                    }
                    Some(Ok(Message::Text(text))) => {
                        if let Ok(cmd) = serde_json::from_str::<VoiceClientCommand>(&text) {
                            metrics.client_commands.lock().push(cmd.clone());
                            let reply = match cmd {
                                VoiceClientCommand::Ping => {
                                    metrics.pings_received.fetch_add(1, Ordering::SeqCst);
                                    let now_ts = std::time::SystemTime::now()
                                        .duration_since(std::time::UNIX_EPOCH)
                                        .map(|d| d.as_secs_f64())
                                        .unwrap_or(0.0);
                                    Some(py_pong(now_ts))
                                }
                                VoiceClientCommand::Interrupt => {
                                    // on_client_interrupt: gate the rest of the turn.
                                    metrics.interrupts_received.fetch_add(1, Ordering::SeqCst);
                                    audio_gated.store(true, Ordering::SeqCst);
                                    Some(py_interrupted())
                                }
                                VoiceClientCommand::Config { voice } => {
                                    Some(py_status_voice_updated(&voice))
                                }
                                VoiceClientCommand::Unknown => None,
                            };
                            if let Some(reply) = reply {
                                let _ = out_tx.send(Message::Text(reply.into())).await;
                            }
                        }
                    }
                    Some(Ok(Message::Ping(payload))) => {
                        let _ = out_tx.send(Message::Pong(payload)).await;
                    }
                    Some(Ok(Message::Pong(_))) => {}
                    Some(Ok(Message::Close(_))) => {
                        break;
                    }
                    _ => break,
                }
            }
        }
    }

    bridge_task.abort();
    let _ = ws_write.close().await;
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn auth_accepts_header_when_query_is_wrong() {
        let exp = Some("fake_expected");
        assert!(is_authorized(
            exp,
            Some("fake_wrong"),
            Some("fake_expected")
        ));
        assert!(is_authorized(exp, Some("fake_expected"), None));
        assert!(!is_authorized(exp, Some("fake_wrong"), Some("fake_wrong")));
        assert!(!is_authorized(exp, None, None));
        assert!(is_authorized(None, None, None));
    }

    #[test]
    fn python_frames_parse_into_client_events() {
        let frames = [
            py_status_connected("gemini-3.8-live", "Fenrir"),
            py_status_voice_updated("Puck"),
            py_transcription("User", "¿hola?"),
            py_tool_call("t", &json!({"a": 1}), &json!(null)),
            py_interrupted(),
            py_turn_complete(),
            py_pong(1.5),
        ];
        for f in frames {
            let ev: VoiceServerEvent =
                serde_json::from_str(&f).unwrap_or_else(|e| panic!("{f}: {e}"));
            assert_ne!(ev, VoiceServerEvent::Unknown, "{f}");
        }
        assert_eq!(
            py_status_voice_updated("Puck"),
            r#"{"type": "status", "state": "voice_updated", "voice": "Puck"}"#
        );
    }
}
