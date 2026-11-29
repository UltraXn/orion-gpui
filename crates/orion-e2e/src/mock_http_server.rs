use std::net::SocketAddr;
use std::sync::Arc;
use std::sync::atomic::{AtomicBool, AtomicUsize, Ordering};

use parking_lot::Mutex;
use tokio::io::{AsyncReadExt, AsyncWriteExt};
use tokio::net::TcpListener;
use tokio_util::sync::CancellationToken;

use orion_protocol::DesktopHudPayload;
use orion_protocol::mood::{MoodSnapshot, MoodType};
use orion_protocol::telemetry::{DEFAULT_PSU_SAFE_CAP_W, GpuTelemetry};
use orion_protocol::tools::{ToolEventEntry, ToolExecutionStatus};

/// Only route served by the mock, like `cogs/api.py`.
pub const DESKTOP_HUD_PATH: &str = "/api/desktop/hud";

/// JSON literal with the exact shape of `desktop_hud.build_desktop_hud_payload()`:
/// `gpu` (not `gpu_name`), `last_interaction_ts`, spans with `span_id`/`attrs`/`ts` (ISO),
/// no `source`, no hardware `timestamp`, no `voice_gateway_connected`.
pub const PYTHON_HUD_FIXTURE: &str = r#"{"mood": {"current_mood": "CHILL", "emoji": "☕", "energy": 0.85, "patience": 0.9, "sarcasm": 0.7, "last_interaction_ts": 1700000000.0, "manual_override": false}, "hardware": {"gpu": "NVIDIA GeForce RTX 3080 Ti", "temperature_c": 55, "power_draw_w": 220.0, "psu_safe_cap_w": 270.0, "power_cap_alert": false, "vram_used_mb": 4096, "vram_total_mb": 12288, "utilization_pct": 45, "status": "nominal"}, "recent_tools": [{"span_id": "span_2", "trace_id": "trace_1", "parent_id": null, "node": "AGY-IDE", "caller": "voice", "kind": "tool", "name": "desktop_hud", "status": "ok", "ts": "2026-11-13T00:00:02.000Z", "duration_ms": 12.5, "error_type": null, "error_msg": null, "attrs": {}}, {"span_id": "span_1", "trace_id": "trace_1", "parent_id": null, "node": "AGY-IDE", "caller": "voice", "kind": "sirius", "name": "sirius_extract_page", "status": "fallback", "ts": "2026-11-13T00:00:01.000Z", "duration_ms": 80.0, "error_type": null, "error_msg": null, "attrs": {"url": "https://example.invalid"}}], "timestamp": 1700000000.5}"#;

/// Hardware as forwarded from a raw AGY heartbeat: `normalize_hardware_telemetry` keeps
/// the alias keys (`temperature`, `power_w`, `memory_used`) next to the canonical ones (Q1-01).
pub const PYTHON_HUD_FIXTURE_HEARTBEAT_ALIASES: &str = r#"{"mood": {"current_mood": "FOCUS", "emoji": "🧠", "energy": 0.8, "patience": 0.7, "sarcasm": 0.6, "last_interaction_ts": 1700000100.0, "manual_override": false}, "hardware": {"temperature": 66, "power_w": 250.0, "memory_used": 4000, "source": "nvml", "temperature_c": 66, "power_draw_w": 250.0, "gpu": "NVIDIA GeForce RTX 3080 Ti", "psu_safe_cap_w": 270.0, "power_cap_alert": false, "vram_used_mb": 4000, "vram_total_mb": 12288, "utilization_pct": 0, "status": "nominal"}, "recent_tools": [], "timestamp": 1700000100.5}"#;

/// Span rows with nullable `status`/`name` columns, as stored in `telemetry.db` (Q1-04).
pub const PYTHON_HUD_FIXTURE_NULL_SPAN: &str = r#"{"mood": {"current_mood": "CHILL", "emoji": "☕", "energy": 0.85, "patience": 0.9, "sarcasm": 0.7, "last_interaction_ts": 1700000200.0, "manual_override": false}, "hardware": {"gpu": "NVIDIA GeForce RTX 3080 Ti", "temperature_c": 50, "power_draw_w": 100.0, "psu_safe_cap_w": 270.0, "power_cap_alert": false, "vram_used_mb": 0, "vram_total_mb": 12288, "utilization_pct": 0, "status": "nominal"}, "recent_tools": [{"span_id": "span_9", "trace_id": "trace_9", "parent_id": null, "node": null, "caller": null, "kind": "tool", "name": null, "status": null, "ts": "2026-11-13T00:00:09.000Z", "duration_ms": null, "error_type": null, "error_msg": null, "attrs": {}}, {"span_id": "span_8", "trace_id": "trace_9", "parent_id": null, "node": null, "caller": null, "kind": "tool", "name": "cancelled_tool", "status": "cancelled", "ts": "2026-11-13T00:00:08.000Z", "duration_ms": 3.0, "error_type": "CancelledError", "error_msg": "cancelled", "attrs": {}}], "timestamp": 1700000200.5}"#;

/// Configuration options for the Mock Desktop HUD HTTP server.
#[derive(Debug, Clone)]
pub struct MockHttpConfig {
    /// Expected Bearer token for `/api/desktop/hud` auth.
    pub auth_token: Option<String>,
    /// Raw JSON body served by `GET /api/desktop/hud` (defaults to [`PYTHON_HUD_FIXTURE`]).
    pub payload_json: String,
}

impl Default for MockHttpConfig {
    fn default() -> Self {
        Self {
            auth_token: Some("valid-fake-token-secret-123".to_string()),
            payload_json: PYTHON_HUD_FIXTURE.to_string(),
        }
    }
}

impl MockHttpConfig {
    /// Serves a typed payload (serialized with the Rust `Serialize`). Prefer the raw
    /// Python fixtures for contract tests: a typed round trip cannot catch drift.
    pub fn with_payload(mut self, payload: &DesktopHudPayload) -> Self {
        self.payload_json = serde_json::to_string(payload).unwrap_or_else(|_| "{}".to_string());
        self
    }

    /// Serves a raw JSON body.
    pub fn with_payload_json(mut self, json: impl Into<String>) -> Self {
        self.payload_json = json.into();
        self
    }
}

/// Typed payload helper for tests that need to tweak values before serving them.
pub fn default_test_hud_payload() -> DesktopHudPayload {
    DesktopHudPayload {
        mood: MoodSnapshot {
            current_mood: MoodType::Chill,
            emoji: "☕".to_string(),
            energy: 0.85,
            patience: 0.90,
            sarcasm: 0.70,
            manual_override: false,
            updated_ts: 1_700_000_000.0,
        },
        hardware: Some(GpuTelemetry {
            gpu_name: "NVIDIA GeForce RTX 3080 Ti".to_string(),
            temperature_c: 55,
            power_draw_w: 220.0,
            power_limit_w: 350.0,
            psu_safe_cap_w: DEFAULT_PSU_SAFE_CAP_W,
            utilization_pct: 45,
            vram_used_mb: 4096,
            vram_total_mb: 12288,
            power_cap_alert: false,
            status: Some("nominal".to_string()),
            source: orion_protocol::telemetry::TelemetrySource::Local,
            timestamp: 1_700_000_000.0,
        }),
        recent_tools: vec![
            ToolEventEntry::new("desktop_hud", serde_json::json!({}), 1_700_000_000.0).with_result(
                serde_json::json!({"status": "ok"}),
                ToolExecutionStatus::Success,
            ),
        ],
        voice_gateway_connected: false,
        timestamp: 1_700_000_000.0,
        coding_jobs: Vec::new(),
        pending_approvals: Vec::new(),
    }
}

/// Lightweight mock HTTP server providing `/api/desktop/hud` for integration tests.
pub struct MockHttpServer {
    addr: SocketAddr,
    cancel_token: CancellationToken,
    server_task: Option<tokio::task::JoinHandle<()>>,
    payload: Arc<Mutex<String>>,
    requests_received: Arc<AtomicUsize>,
    unauthorized_received: Arc<AtomicUsize>,
    not_found_received: Arc<AtomicUsize>,
    is_running: Arc<AtomicBool>,
}

#[derive(Clone)]
struct HttpCounters {
    requests: Arc<AtomicUsize>,
    unauthorized: Arc<AtomicUsize>,
    not_found: Arc<AtomicUsize>,
}

impl MockHttpServer {
    /// Starts the mock HTTP server on `127.0.0.1:0`.
    pub async fn start(config: MockHttpConfig) -> std::io::Result<Self> {
        let listener = TcpListener::bind("127.0.0.1:0").await?;
        let addr = listener.local_addr()?;

        let cancel_token = CancellationToken::new();
        let payload = Arc::new(Mutex::new(config.payload_json));
        let counters = HttpCounters {
            requests: Arc::new(AtomicUsize::new(0)),
            unauthorized: Arc::new(AtomicUsize::new(0)),
            not_found: Arc::new(AtomicUsize::new(0)),
        };
        let is_running = Arc::new(AtomicBool::new(true));

        let server_task = tokio::spawn(run_http_listener(
            listener,
            config.auth_token,
            payload.clone(),
            counters.clone(),
            cancel_token.clone(),
            is_running.clone(),
        ));

        Ok(Self {
            addr,
            cancel_token,
            server_task: Some(server_task),
            payload,
            requests_received: counters.requests,
            unauthorized_received: counters.unauthorized,
            not_found_received: counters.not_found,
            is_running,
        })
    }

    /// Bound port number.
    pub fn port(&self) -> u16 {
        self.addr.port()
    }

    /// Base URL formatted as `http://127.0.0.1:{port}`.
    pub fn base_url(&self) -> String {
        format!("http://127.0.0.1:{}", self.addr.port())
    }

    /// Replaces the served body with a typed payload (Rust `Serialize`).
    pub fn set_payload(&self, new_payload: DesktopHudPayload) {
        *self.payload.lock() =
            serde_json::to_string(&new_payload).unwrap_or_else(|_| "{}".to_string());
    }

    /// Replaces the served body with raw JSON (e.g. a Python-shaped fixture).
    pub fn set_payload_json(&self, json: impl Into<String>) {
        *self.payload.lock() = json.into();
    }

    /// Total requests received.
    pub fn requests_count(&self) -> usize {
        self.requests_received.load(Ordering::SeqCst)
    }

    /// Total unauthorized 401 requests served.
    pub fn unauthorized_count(&self) -> usize {
        self.unauthorized_received.load(Ordering::SeqCst)
    }

    /// Total 404 responses (any route other than `GET /api/desktop/hud`).
    pub fn not_found_count(&self) -> usize {
        self.not_found_received.load(Ordering::SeqCst)
    }

    /// Stop the server.
    pub async fn stop(&mut self) {
        self.is_running.store(false, Ordering::Release);
        self.cancel_token.cancel();
        if let Some(task) = self.server_task.take() {
            let _ = task.await;
        }
    }
}

impl Drop for MockHttpServer {
    fn drop(&mut self) {
        self.is_running.store(false, Ordering::Release);
        self.cancel_token.cancel();
    }
}

async fn run_http_listener(
    listener: TcpListener,
    expected_token: Option<String>,
    payload: Arc<Mutex<String>>,
    counters: HttpCounters,
    cancel_token: CancellationToken,
    is_running: Arc<AtomicBool>,
) {
    while !cancel_token.is_cancelled() {
        tokio::select! {
            _ = cancel_token.cancelled() => break,
            res = listener.accept() => {
                match res {
                    Ok((stream, _)) => {
                        let expected_token = expected_token.clone();
                        let payload = payload.clone();
                        let counters = counters.clone();
                        tokio::spawn(async move {
                            handle_http_client(stream, expected_token, payload, counters).await;
                        });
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

async fn write_response(stream: &mut tokio::net::TcpStream, status: &str, body: &str) {
    let response = format!(
        "HTTP/1.1 {status}\r\nContent-Type: application/json\r\nContent-Length: {}\r\nConnection: close\r\n\r\n{body}",
        body.len()
    );
    let _ = stream.write_all(response.as_bytes()).await;
}

async fn handle_http_client(
    mut stream: tokio::net::TcpStream,
    expected_token: Option<String>,
    payload: Arc<Mutex<String>>,
    counters: HttpCounters,
) {
    let mut buf = [0u8; 4096];
    let n = match stream.read(&mut buf).await {
        Ok(n) if n > 0 => n,
        _ => return,
    };

    let req_str = String::from_utf8_lossy(&buf[..n]);
    counters.requests.fetch_add(1, Ordering::SeqCst);

    // Route: only `GET /api/desktop/hud` (query string ignored). Anything else is 404,
    // so the client's `/api/status` + `/api/health` fallback never receives the HUD.
    let mut request_line = req_str.lines().next().unwrap_or("").split_whitespace();
    let method = request_line.next().unwrap_or("");
    let path = request_line
        .next()
        .unwrap_or("")
        .split('?')
        .next()
        .unwrap_or("");
    if method != "GET" || path != DESKTOP_HUD_PATH {
        counters.not_found.fetch_add(1, Ordering::SeqCst);
        write_response(&mut stream, "404 Not Found", r#"{"error": "Not Found"}"#).await;
        return;
    }

    let token = req_str
        .lines()
        .find(|line| line.to_ascii_lowercase().starts_with("authorization:"))
        .and_then(|line| line.split_once(':'))
        .and_then(|(_, val)| {
            val.trim()
                .strip_prefix("Bearer ")
                .map(|t| t.trim().to_string())
        });

    let is_authorized = match &expected_token {
        Some(exp) => token.as_ref() == Some(exp),
        None => true,
    };

    if !is_authorized {
        counters.unauthorized.fetch_add(1, Ordering::SeqCst);
        write_response(
            &mut stream,
            "401 Unauthorized",
            r#"{"error": "Unauthorized"}"#,
        )
        .await;
        return;
    }

    let body = payload.lock().clone();
    write_response(&mut stream, "200 OK", &body).await;
}
