use crate::error::HttpError;
use crate::merge::merge_hardware_telemetry;
use orion_protocol::{
    ApprovalDecisionOutcome, DesktopHudPayload, GpuTelemetry, MoodSnapshot, MoodType,
};
use reqwest::header::{AUTHORIZATION, HeaderMap, HeaderValue};
use serde::{Deserialize, Serialize};
use std::fmt;
use std::time::Duration;

pub const DEFAULT_HTTP_TIMEOUT: Duration = Duration::from_secs(3);

/// Telemetry ingest response returned by `POST /api/telemetry/ingest`.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct IngestResponse {
    pub received: usize,
    pub inserted: usize,
}

/// HTTP telemetry and mood polling client for Orion's HTTP gateway.
#[derive(Clone)]
pub struct HttpGatewayClient {
    base_url: String,
    auth_token: Option<String>,
    client: reqwest::Client,
    timeout: Duration,
}

impl fmt::Debug for HttpGatewayClient {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.debug_struct("HttpGatewayClient")
            .field("base_url", &redact_url_for_debug(&self.base_url))
            .field(
                "auth_token",
                &self.auth_token.as_ref().map(|_| "***REDACTED***"),
            )
            .field("timeout", &self.timeout)
            .finish()
    }
}

/// Redacts `user:password@` userinfo and token-like query values from a URL for logs.
fn redact_url_for_debug(url: &str) -> String {
    let mut out = HttpError::sanitize(url);
    if let Some(scheme_end) = out.find("://") {
        let authority_start = scheme_end + 3;
        let authority_end = out[authority_start..]
            .find(['/', '?', '#'])
            .map_or(out.len(), |offset| authority_start + offset);
        if let Some(at) = out[authority_start..authority_end].rfind('@') {
            out.replace_range(authority_start..authority_start + at, "***REDACTED***");
        }
    }
    out
}

/// A credential may only travel over `https://` or to a loopback host (FIX-15 H-1).
fn ensure_credentials_not_cleartext_remote(base_url: &str) -> Result<(), HttpError> {
    let parsed = reqwest::Url::parse(base_url)
        .map_err(|e| HttpError::Request(format!("invalid API URL: {e}")))?;
    if parsed.scheme() != "http" {
        return Ok(());
    }
    let loopback = match parsed.host() {
        Some(url::Host::Domain(d)) => d.eq_ignore_ascii_case("localhost"),
        Some(url::Host::Ipv4(ip)) => ip.is_loopback(),
        Some(url::Host::Ipv6(ip)) => ip.is_loopback(),
        None => false,
    };
    if loopback {
        Ok(())
    } else {
        Err(HttpError::Request(
            "refusing to send the API credential over clear-text http:// to a non-loopback host; use https://"
                .to_string(),
        ))
    }
}

impl HttpGatewayClient {
    /// Creates a new `HttpGatewayClient` with bounded <= 3s timeout.
    ///
    /// Fails closed (FIX-15 H-1) when a token is set and `base_url` is clear-text `http://`
    /// to a non-loopback host: every poll would carry the master Bearer in the clear.
    pub fn new(base_url: impl Into<String>, auth_token: Option<String>) -> Result<Self, HttpError> {
        let base_url = base_url.into().trim_end_matches('/').to_string();
        if auth_token.is_some() {
            ensure_credentials_not_cleartext_remote(&base_url)?;
        }
        let timeout = DEFAULT_HTTP_TIMEOUT;

        let client = reqwest::Client::builder()
            .timeout(timeout)
            .connect_timeout(timeout)
            .build()
            .map_err(|e| HttpError::Request(e.to_string()))?;

        Ok(Self {
            base_url,
            auth_token,
            client,
            timeout,
        })
    }

    /// Sets a custom timeout (strictly clamped to <= 3s to guarantee responsiveness).
    pub fn with_timeout(mut self, timeout: Duration) -> Self {
        // Enforce <= 3s bound per brief requirement
        self.timeout = timeout.min(DEFAULT_HTTP_TIMEOUT);
        self
    }

    /// Returns the configured base URL.
    pub fn base_url(&self) -> &str {
        &self.base_url
    }

    /// Builds authorization headers without leaking tokens in logs.
    fn auth_headers(&self) -> HeaderMap {
        let mut headers = HeaderMap::new();
        if let Some(token) = &self.auth_token {
            let val = format!("Bearer {}", token.trim());
            if let Ok(mut header_val) = HeaderValue::from_str(&val) {
                header_val.set_sensitive(true);
                headers.insert(AUTHORIZATION, header_val);
            }
        }
        headers
    }

    /// Fetches the primary aggregated desktop HUD payload from `GET /api/desktop/hud`.
    pub async fn fetch_desktop_hud(&self) -> Result<DesktopHudPayload, HttpError> {
        let url = format!("{}/api/desktop/hud", self.base_url);
        let resp = self
            .client
            .get(&url)
            .headers(self.auth_headers())
            .timeout(self.timeout)
            .send()
            .await
            .map_err(|e| self.map_reqwest_error(e))?;

        let status = resp.status();
        if status == reqwest::StatusCode::UNAUTHORIZED {
            return Err(HttpError::Unauthorized);
        }
        if status == reqwest::StatusCode::FORBIDDEN {
            return Err(HttpError::Forbidden);
        }

        if !status.is_success() {
            let msg = resp.text().await.unwrap_or_default();
            return Err(HttpError::Status {
                status: status.as_u16(),
                message: HttpError::sanitize(&msg),
            });
        }

        resp.json::<DesktopHudPayload>()
            .await
            .map_err(|e| HttpError::Parse(HttpError::sanitize(&e.to_string())))
    }

    /// Fallback fetch for older Orion backends without `/api/desktop/hud`.
    /// Queries `GET /api/status` and `GET /api/health` and synthesizes a `DesktopHudPayload`.
    pub async fn fetch_fallback_status_and_health(&self) -> Result<DesktopHudPayload, HttpError> {
        let status_url = format!("{}/api/status", self.base_url);
        let health_url = format!("{}/api/health", self.base_url);

        // 1. GET /api/status (requires auth)
        let status_resp = self
            .client
            .get(&status_url)
            .headers(self.auth_headers())
            .timeout(self.timeout)
            .send()
            .await
            .map_err(|e| self.map_reqwest_error(e))?;

        if status_resp.status() == reqwest::StatusCode::UNAUTHORIZED {
            return Err(HttpError::Unauthorized);
        }
        if status_resp.status() == reqwest::StatusCode::FORBIDDEN {
            return Err(HttpError::Forbidden);
        }

        let status_json: serde_json::Value = if status_resp.status().is_success() {
            status_resp.json().await.unwrap_or_default()
        } else {
            serde_json::Value::Null
        };

        // 2. GET /api/health (public)
        let health_resp = self
            .client
            .get(&health_url)
            .timeout(self.timeout)
            .send()
            .await;

        let health_json: serde_json::Value = match health_resp {
            Ok(r) if r.status().is_success() => r.json().await.unwrap_or_default(),
            _ => serde_json::Value::Null,
        };

        // Synthesize DesktopHudPayload
        let hardware = status_json
            .get("latest_agy_telemetry")
            .filter(|v| v.is_object())
            .and_then(|v| serde_json::from_value::<GpuTelemetry>(v.clone()).ok());

        let connected_agents_ws = status_json
            .get("connected_agents_ws")
            .and_then(|v| v.as_u64())
            .or_else(|| {
                health_json
                    .get("connected_agents_ws")
                    .and_then(|v| v.as_u64())
            })
            .unwrap_or(0);

        let bot_ready = health_json
            .get("bot_ready")
            .and_then(|v| v.as_bool())
            .unwrap_or(false);

        let timestamp = status_json
            .get("timestamp")
            .and_then(|v| v.as_f64())
            .or_else(|| health_json.get("timestamp").and_then(|v| v.as_f64()))
            .unwrap_or(0.0);

        Ok(DesktopHudPayload {
            mood: MoodSnapshot::default(),
            hardware,
            recent_tools: Vec::new(),
            voice_gateway_connected: connected_agents_ws > 0 || bot_ready,
            timestamp,
            coding_jobs: Vec::new(),
            pending_approvals: Vec::new(),
        })
    }

    /// Fetches the desktop HUD payload, trying `/api/desktop/hud` first, and falling back
    /// to `/api/status` + `/api/health` if the primary endpoint is unavailable (e.g. 404).
    pub async fn fetch_hud_with_fallback(&self) -> Result<DesktopHudPayload, HttpError> {
        match self.fetch_desktop_hud().await {
            Ok(payload) => Ok(payload),
            Err(HttpError::Status { status: 404, .. }) => {
                tracing::info!(
                    "Endpoint /api/desktop/hud returned 404; falling back to /api/status + /api/health"
                );
                self.fetch_fallback_status_and_health().await
            }
            Err(err) => Err(err),
        }
    }

    /// Polls HUD payload and applies local hardware fallback merge:
    /// If the Orion backend runs on OCI ARM64 without RTX 3080 Ti data,
    /// merges the provided local `orion-hw-probe` RTX 3080 Ti telemetry without overwriting
    /// valid remote telemetry when present.
    pub async fn poll_hud_and_merge(
        &self,
        local_telemetry: Option<&GpuTelemetry>,
    ) -> Result<DesktopHudPayload, HttpError> {
        let mut payload = self.fetch_hud_with_fallback().await?;
        merge_hardware_telemetry(&mut payload, local_telemetry);
        Ok(payload)
    }

    /// Sends telemetry spans to `POST /api/telemetry/ingest`.
    pub async fn ingest_telemetry(
        &self,
        spans: &[serde_json::Value],
        origin_node: Option<&str>,
    ) -> Result<IngestResponse, HttpError> {
        let url = format!("{}/api/telemetry/ingest", self.base_url);
        let node_name = origin_node.unwrap_or("Rigel");

        let body = serde_json::json!({
            "spans": spans,
            "origin_node": node_name,
        });

        let resp = self
            .client
            .post(&url)
            .headers(self.auth_headers())
            .timeout(self.timeout)
            .json(&body)
            .send()
            .await
            .map_err(|e| self.map_reqwest_error(e))?;

        if resp.status() == reqwest::StatusCode::UNAUTHORIZED {
            return Err(HttpError::Unauthorized);
        }
        if resp.status() == reqwest::StatusCode::FORBIDDEN {
            return Err(HttpError::Forbidden);
        }

        if !resp.status().is_success() {
            let status = resp.status();
            let msg = resp.text().await.unwrap_or_default();
            return Err(HttpError::IngestFailed(format!(
                "HTTP {}: {}",
                status,
                HttpError::sanitize(&msg)
            )));
        }

        resp.json::<IngestResponse>()
            .await
            .map_err(|e| HttpError::Parse(HttpError::sanitize(&e.to_string())))
    }

    /// Toggles or updates manual mood override on the backend (`POST /api/desktop/mood`).
    /// If the backend endpoint is not yet implemented (e.g. 404), returns `Ok(false)`
    /// without crashing.
    pub async fn set_manual_mood_override(
        &self,
        mood: MoodType,
        energy: Option<f32>,
        patience: Option<f32>,
    ) -> Result<bool, HttpError> {
        let url = format!("{}/api/desktop/mood", self.base_url);

        let body = serde_json::json!({
            "mood": mood.as_str(),
            "energy": energy.unwrap_or(0.85),
            "patience": patience.unwrap_or(0.90),
            "manual_override": true,
        });

        let resp = self
            .client
            .post(&url)
            .headers(self.auth_headers())
            .timeout(self.timeout)
            .json(&body)
            .send()
            .await;

        match resp {
            Ok(r) if r.status() == reqwest::StatusCode::UNAUTHORIZED => {
                Err(HttpError::Unauthorized)
            }
            Ok(r) if r.status() == reqwest::StatusCode::FORBIDDEN => Err(HttpError::Forbidden),
            Ok(r) if r.status().is_success() => Ok(true),
            Ok(r) if r.status() == reqwest::StatusCode::NOT_FOUND => {
                // Endpoint not yet present on remote backend; return graceful false
                Ok(false)
            }
            Ok(r) => {
                let status = r.status().as_u16();
                let msg = r.text().await.unwrap_or_default();
                Err(HttpError::Status {
                    status,
                    message: HttpError::sanitize(&msg),
                })
            }
            Err(e) => Err(self.map_reqwest_error(e)),
        }
    }

    /// Submits a decision (approve or deny) for a remote approval item (`POST /api/desktop/hud/approvals/{token_id}/decision`).
    ///
    /// Validates `token_id` to prevent path traversal before formatting URL.
    /// Maps HTTP status codes:
    /// - 200 => `Ok(ApprovalDecisionOutcome::Applied)`
    /// - 404 => `Ok(ApprovalDecisionOutcome::NotFound)`
    /// - 409 => `Ok(ApprovalDecisionOutcome::Conflict)`
    /// - 410 => `Ok(ApprovalDecisionOutcome::Expired)`
    pub async fn post_approval_decision(
        &self,
        token_id: &str,
        approve: bool,
    ) -> Result<ApprovalDecisionOutcome, HttpError> {
        let trimmed_token = token_id.trim();
        if trimmed_token.is_empty()
            || !trimmed_token
                .chars()
                .all(|c| c.is_ascii_alphanumeric() || c == '-' || c == '_')
        {
            return Err(HttpError::Request("Invalid token_id format".into()));
        }

        let url = format!(
            "{}/api/desktop/hud/approvals/{}/decision",
            self.base_url, trimmed_token
        );

        let body = serde_json::json!({
            "approve": approve,
            "source": "gpui_hud",
        });

        let resp = self
            .client
            .post(&url)
            .headers(self.auth_headers())
            .timeout(self.timeout)
            .json(&body)
            .send()
            .await
            .map_err(|e| self.map_reqwest_error(e))?;

        match resp.status().as_u16() {
            200 => Ok(ApprovalDecisionOutcome::Applied),
            404 => Ok(ApprovalDecisionOutcome::NotFound),
            409 => Ok(ApprovalDecisionOutcome::Conflict),
            410 => Ok(ApprovalDecisionOutcome::Expired),
            401 => Err(HttpError::Unauthorized),
            403 => Err(HttpError::Forbidden),
            status => {
                let msg = resp.text().await.unwrap_or_default();
                Err(HttpError::Status {
                    status,
                    message: HttpError::sanitize(&msg),
                })
            }
        }
    }

    /// Requests abortion of an active coding job (`POST /api/coding/jobs/{job_id}/abort`).
    ///
    /// Validates `job_id` to prevent path traversal before formatting URL.
    /// Returns `Ok(true)` if aborted, `Ok(false)` if not found / already completed (404),
    /// or `Err(...)` on failure.
    pub async fn abort_coding_job(&self, job_id: &str) -> Result<bool, HttpError> {
        let trimmed_id = job_id.trim();
        if trimmed_id.is_empty()
            || !trimmed_id
                .chars()
                .all(|c| c.is_ascii_alphanumeric() || c == '-' || c == '_')
        {
            return Err(HttpError::Request("Invalid job_id format".into()));
        }

        let url = format!("{}/api/coding/jobs/{}/abort", self.base_url, trimmed_id);

        let resp = self
            .client
            .post(&url)
            .headers(self.auth_headers())
            .timeout(self.timeout)
            .send()
            .await
            .map_err(|e| self.map_reqwest_error(e))?;

        match resp.status() {
            reqwest::StatusCode::OK => Ok(true),
            reqwest::StatusCode::NOT_FOUND => Ok(false),
            reqwest::StatusCode::UNAUTHORIZED => Err(HttpError::Unauthorized),
            reqwest::StatusCode::FORBIDDEN => Err(HttpError::Forbidden),
            status => {
                let msg = resp.text().await.unwrap_or_default();
                Err(HttpError::Status {
                    status: status.as_u16(),
                    message: HttpError::sanitize(&msg),
                })
            }
        }
    }

    /// Returns true if an authentication token is configured for this client.
    pub fn is_authenticated(&self) -> bool {
        self.auth_token.is_some()
    }

    /// Returns the currently configured per-request timeout.
    pub fn timeout(&self) -> Duration {
        self.timeout
    }

    /// Maps `reqwest::Error` to typed `HttpError`, ensuring token privacy and timeout/offline classification.
    fn map_reqwest_error(&self, err: reqwest::Error) -> HttpError {
        let mut msg = HttpError::sanitize(&err.to_string());
        if let Some(token) = &self.auth_token {
            let trimmed = token.trim();
            if !trimmed.is_empty() {
                msg = msg.replace(trimmed, "***REDACTED***");
            }
        }
        if err.is_timeout() {
            HttpError::Timeout(msg)
        } else if err.is_connect() {
            HttpError::Offline(msg)
        } else {
            HttpError::Request(msg)
        }
    }
}
