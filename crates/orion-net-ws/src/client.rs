use futures_util::{Sink, SinkExt, StreamExt};
use std::sync::Arc;
use std::sync::atomic::{AtomicU64, Ordering};
use std::time::Duration;
use tokio::sync::{broadcast, mpsc, watch};
use tokio_tungstenite::tungstenite::protocol::CloseFrame;
use tokio_tungstenite::tungstenite::protocol::Message;
use tokio_tungstenite::tungstenite::protocol::frame::coding::CloseCode;
use tokio_util::sync::{CancellationToken, DropGuard};
use url::Url;

use orion_protocol::{ConnectionStatus, VoiceClientCommand, VoiceServerEvent};

use crate::config::{OrionWsConfig, sanitize_url_for_logging};
use crate::error::{Result, WsClientError};

/// Upper bound for writing the close frame on shutdown.
const CLOSE_SEND_TIMEOUT: Duration = Duration::from_millis(250);

/// Safety net for a local interrupt whose `interrupted` acknowledgement never arrives
/// (older gateway, lost frame): stop discarding audio this long after the first frame
/// dropped by the gate.
const AUDIO_GATE_SAFETY: Duration = Duration::from_millis(1500);

/// Bit 0 of [`AudioGate::state`]: incoming audio is being discarded.
const AUDIO_GATED: u64 = 1;

/// Shared barge-in state for the incoming (speaker) audio stream.
///
/// `state = epoch << 1 | gated`. A single atomic so the worker never sees a new epoch
/// with a stale gate bit (or vice versa).
/// - The **epoch** advances on every barge-in (`interrupted` from the gateway or a local
///   `Interrupt` command). Every frame is tagged with the epoch at the moment the socket
///   reader received it; [`OrionWsAudioReceiver`] drops frames from an older epoch, which
///   is how audio already queued before the barge-in is discarded.
/// - The **gate** is raised by a local `Interrupt`: until the gateway acknowledges with
///   `interrupted` (it always does, `voice_gateway.py::on_client_interrupt`), anything it
///   sends belongs to the interrupted turn and is dropped before being queued. Also
///   cleared by `turn_complete`, a new session, or [`AUDIO_GATE_SAFETY`].
#[derive(Debug, Default)]
struct AudioGate {
    state: AtomicU64,
    dropped_frames: AtomicU64,
}

impl AudioGate {
    fn epoch(&self) -> u64 {
        self.state.load(Ordering::Acquire) >> 1
    }

    /// Starts a new epoch, optionally gating incoming audio.
    fn advance(&self, gated: bool) {
        let gate_bit = if gated { AUDIO_GATED } else { 0 };
        let _ = self
            .state
            .try_update(Ordering::AcqRel, Ordering::Acquire, |s| {
                Some((((s >> 1) + 1) << 1) | gate_bit)
            });
    }

    fn ungate(&self) {
        self.state.fetch_and(!AUDIO_GATED, Ordering::AcqRel);
    }

    /// Epoch to tag an incoming frame with, or `None` if the gate discards it.
    fn admit(&self) -> Option<u64> {
        let s = self.state.load(Ordering::Acquire);
        (s & AUDIO_GATED == 0).then_some(s >> 1)
    }
}

/// One incoming speaker frame tagged with the barge-in epoch it belongs to.
#[derive(Debug)]
struct AudioFrame {
    epoch: u64,
    pcm: Vec<u8>,
}

/// Receiver of incoming 24 kHz PCM mono frames from the gateway.
///
/// Frames received before the latest barge-in (`interrupted` from the gateway or a local
/// `Interrupt`) are discarded transparently, so a consumer that flushes its playback on
/// `interrupted` never replays audio that was still queued here.
#[derive(Debug)]
pub struct OrionWsAudioReceiver {
    rx: mpsc::Receiver<AudioFrame>,
    gate: Arc<AudioGate>,
}

impl OrionWsAudioReceiver {
    /// Receives the next current (post-barge-in) frame. `None` once the worker stopped.
    ///
    /// Cancel-safe: the only await point is `mpsc::Receiver::recv`.
    pub async fn recv(&mut self) -> Option<Vec<u8>> {
        loop {
            let frame = self.rx.recv().await?;
            if frame.epoch >= self.gate.epoch() {
                return Some(frame.pcm);
            }
        }
    }
}

/// Cloneable handle for sending commands, audio, and subscribing to gateway events.
///
/// When the last handle (including the one inside [`OrionWsClient`]) is dropped, the
/// background worker is cancelled.
#[derive(Clone)]
pub struct OrionWsClientHandle {
    audio_in_tx: mpsc::Sender<Vec<u8>>,
    command_tx: mpsc::Sender<VoiceClientCommand>,
    event_tx: broadcast::Sender<VoiceServerEvent>,
    status_rx: watch::Receiver<ConnectionStatus>,
    latency_rx: watch::Receiver<Option<Duration>>,
    cancel_token: CancellationToken,
    audio_gate: Arc<AudioGate>,
    _drop_guard: Arc<DropGuard>,
}

impl OrionWsClientHandle {
    /// Send a chunk of 16kHz PCM mono audio from local mic capture to Voice Gateway.
    pub async fn send_audio(&self, pcm_chunk: Vec<u8>) -> Result<()> {
        self.audio_in_tx
            .send(pcm_chunk)
            .await
            .map_err(|_| WsClientError::ChannelClosed("audio_in channel closed".to_string()))
    }

    /// Try to send an audio chunk non-blockingly (suitable inside real-time audio threads).
    pub fn try_send_audio(&self, pcm_chunk: Vec<u8>) -> Result<()> {
        self.audio_in_tx.try_send(pcm_chunk).map_err(|e| match e {
            mpsc::error::TrySendError::Full(_) => {
                WsClientError::ChannelFull("audio_in buffer full".to_string())
            }
            mpsc::error::TrySendError::Closed(_) => {
                WsClientError::ChannelClosed("audio_in channel closed".to_string())
            }
        })
    }

    /// Send a command to Voice Gateway (Ping, Interrupt, Config).
    ///
    /// Waits while the command queue is full (it only drains with a live session); use
    /// [`Self::try_send_command`] from loops that must not block on the network.
    pub async fn send_command(&self, cmd: VoiceClientCommand) -> Result<()> {
        self.before_command(&cmd);
        self.command_tx
            .send(cmd)
            .await
            .map_err(|_| WsClientError::ChannelClosed("command channel closed".to_string()))
    }

    /// Non-blocking variant of [`Self::send_command`]: fails with `ChannelFull` instead of
    /// waiting when the command queue is full (e.g. gateway down).
    pub fn try_send_command(&self, cmd: VoiceClientCommand) -> Result<()> {
        self.before_command(&cmd);
        self.command_tx.try_send(cmd).map_err(|e| match e {
            mpsc::error::TrySendError::Full(_) => {
                WsClientError::ChannelFull("command buffer full".to_string())
            }
            mpsc::error::TrySendError::Closed(_) => {
                WsClientError::ChannelClosed("command channel closed".to_string())
            }
        })
    }

    /// A local `Interrupt` makes every frame received so far (queued or still in flight
    /// before the gateway's `interrupted` acknowledgement) stale.
    fn before_command(&self, cmd: &VoiceClientCommand) {
        if matches!(cmd, VoiceClientCommand::Interrupt) {
            self.audio_gate.advance(true);
        }
    }

    /// Barge-in / Interrupt: tell Orion to discard current voice generation immediately.
    ///
    /// Also discards, client-side, all speaker audio of the interrupted turn: frames
    /// already queued in [`OrionWsAudioReceiver`] and frames arriving until the gateway
    /// acknowledges with `interrupted`.
    pub async fn send_interrupt(&self) -> Result<()> {
        self.send_command(VoiceClientCommand::Interrupt).await
    }

    /// Send keepalive ping command.
    pub async fn send_ping(&self) -> Result<()> {
        self.send_command(VoiceClientCommand::Ping).await
    }

    /// Change Orion's active voice model (e.g. "Fenrir", "Puck", "Aoede").
    pub async fn change_voice(&self, voice: impl Into<String>) -> Result<()> {
        self.send_command(VoiceClientCommand::Config {
            voice: voice.into(),
        })
        .await
    }

    /// Subscribe to real-time events broadcast from Voice Gateway.
    pub fn subscribe_events(&self) -> broadcast::Receiver<VoiceServerEvent> {
        self.event_tx.subscribe()
    }

    /// Current gateway connection status.
    pub fn status(&self) -> ConnectionStatus {
        self.status_rx.borrow().clone()
    }

    /// Subscribe to connection status changes.
    pub fn subscribe_status(&self) -> watch::Receiver<ConnectionStatus> {
        self.status_rx.clone()
    }

    /// Latest measured round-trip ping/pong latency.
    pub fn latest_latency(&self) -> Option<Duration> {
        *self.latency_rx.borrow()
    }

    /// Subscribe to latency updates.
    pub fn subscribe_latency(&self) -> watch::Receiver<Option<Duration>> {
        self.latency_rx.clone()
    }

    /// Current barge-in epoch of the incoming audio stream (advances on every
    /// `interrupted` from the gateway and every local `Interrupt`).
    pub fn audio_epoch(&self) -> u64 {
        self.audio_gate.epoch()
    }

    /// Incoming speaker frames dropped because the audio output channel was full
    /// (the newest frame is the one dropped).
    pub fn dropped_audio_frames(&self) -> u64 {
        self.audio_gate.dropped_frames.load(Ordering::Relaxed)
    }

    /// Request clean client shutdown.
    pub fn shutdown(&self) {
        self.cancel_token.cancel();
    }

    /// Check if client is cancelled.
    pub fn is_cancelled(&self) -> bool {
        self.cancel_token.is_cancelled()
    }
}

impl std::fmt::Debug for OrionWsClientHandle {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("OrionWsClientHandle")
            .field("status", &self.status())
            .field("latest_latency", &self.latest_latency())
            .field("is_cancelled", &self.is_cancelled())
            .finish()
    }
}

/// Full-duplex WebSocket client manager for Orion Voice Gateway.
pub struct OrionWsClient {
    handle: OrionWsClientHandle,
    audio_out_rx: OrionWsAudioReceiver,
    worker_handle: Option<tokio::task::JoinHandle<()>>,
}

impl std::fmt::Debug for OrionWsClient {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("OrionWsClient")
            .field("handle", &self.handle)
            .finish()
    }
}

impl OrionWsClient {
    /// Start the background WebSocket worker task with the given configuration.
    pub fn start(config: OrionWsConfig) -> Self {
        let (audio_in_tx, audio_in_rx) = mpsc::channel(config.audio_in_capacity);
        let (audio_out_tx, audio_out_rx) = mpsc::channel(config.audio_out_capacity);
        let (command_tx, command_rx) = mpsc::channel(config.command_capacity);
        let (event_tx, _) = broadcast::channel(config.event_capacity);
        let (status_tx, status_rx) = watch::channel(ConnectionStatus::Disconnected);
        let (latency_tx, latency_rx) = watch::channel(None);
        let cancel_token = CancellationToken::new();
        let audio_gate = Arc::new(AudioGate::default());

        let handle = OrionWsClientHandle {
            audio_in_tx,
            command_tx,
            event_tx: event_tx.clone(),
            status_rx,
            latency_rx,
            cancel_token: cancel_token.clone(),
            audio_gate: Arc::clone(&audio_gate),
            _drop_guard: Arc::new(cancel_token.clone().drop_guard()),
        };

        let worker = tokio::spawn(client_worker(
            config,
            WorkerChannels {
                audio_in_rx,
                command_rx,
                audio_out_tx,
                event_tx,
                status_tx,
                latency_tx,
            },
            Arc::clone(&audio_gate),
            cancel_token,
        ));

        Self {
            handle,
            audio_out_rx: OrionWsAudioReceiver {
                rx: audio_out_rx,
                gate: audio_gate,
            },
            worker_handle: Some(worker),
        }
    }

    /// Returns a lightweight cloneable client handle.
    pub fn handle(&self) -> OrionWsClientHandle {
        self.handle.clone()
    }

    /// Receive the next incoming 24kHz PCM mono audio frame from the model
    /// (frames from before the latest barge-in are skipped).
    pub async fn recv_audio(&mut self) -> Option<Vec<u8>> {
        self.audio_out_rx.recv().await
    }

    /// Split into client handle and audio receiver (useful for passing receiver to audio output engine).
    pub fn split(
        mut self,
    ) -> (
        OrionWsClientHandle,
        OrionWsAudioReceiver,
        Option<tokio::task::JoinHandle<()>>,
    ) {
        (self.handle, self.audio_out_rx, self.worker_handle.take())
    }

    /// Request shutdown and await background worker termination.
    pub async fn shutdown(mut self) -> Result<()> {
        self.handle.shutdown();
        if let Some(task) = self.worker_handle.take() {
            let _ = task.await;
        }
        Ok(())
    }

    /// Connects directly using the provided configuration, returning the WebSocket stream
    /// and response or a classified `WsClientError`.
    pub async fn connect(
        config: &OrionWsConfig,
    ) -> Result<(
        tokio_tungstenite::WebSocketStream<
            tokio_tungstenite::MaybeTlsStream<tokio::net::TcpStream>,
        >,
        tokio_tungstenite::tungstenite::handshake::client::Response,
    )> {
        connect(config).await
    }
}

fn build_ws_request(
    config: &OrionWsConfig,
) -> Result<tokio_tungstenite::tungstenite::handshake::client::Request> {
    use tokio_tungstenite::tungstenite::client::IntoClientRequest;
    use tokio_tungstenite::tungstenite::http::HeaderValue;
    use tokio_tungstenite::tungstenite::http::header::AUTHORIZATION;

    if config.auth_token.is_some() {
        ensure_credentials_not_cleartext_remote(&config.url)?;
    }

    let target_url = if config.use_query_token_fallback {
        if let Some(token) = &config.auth_token {
            let mut parsed = Url::parse(&config.url)
                .map_err(|e| WsClientError::InvalidUrl(sanitize_url_for_logging(&e.to_string())))?;
            parsed.query_pairs_mut().append_pair("token", token);
            parsed.to_string()
        } else {
            config.url.clone()
        }
    } else {
        config.url.clone()
    };

    let mut request = target_url
        .into_client_request()
        .map_err(|e| WsClientError::InvalidUrl(sanitize_url_for_logging(&e.to_string())))?;

    if let (false, Some(token)) = (config.use_query_token_fallback, &config.auth_token) {
        let header_str = format!("Bearer {token}");
        let header_val = HeaderValue::from_str(&header_str)
            .map_err(|e| WsClientError::HttpRequest(sanitize_url_for_logging(&e.to_string())))?;
        request.headers_mut().insert(AUTHORIZATION, header_val);
    }

    Ok(request)
}

/// FIX-15 H-1: a credential may only travel over `wss://` or to a loopback host.
fn ensure_credentials_not_cleartext_remote(raw_url: &str) -> Result<()> {
    let parsed = Url::parse(raw_url)
        .map_err(|e| WsClientError::InvalidUrl(sanitize_url_for_logging(&e.to_string())))?;
    if parsed.scheme() != "ws" {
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
        Err(WsClientError::InvalidUrl(
            "refusing to send the gateway credential over clear-text ws:// to a non-loopback host; use wss://"
                .to_string(),
        ))
    }
}

/// FIX-15 H-1: anonymous handshake proving a WebSocket gateway (101) listens on the URL
/// before the Bearer is ever sent. A foreign HTTP service on the port (e.g. OpenJev on
/// `:8765`) answers non-101 and never sees the credential. `voice_gateway.py` completes the
/// handshake and closes anonymous sessions with 4001, so the probe is just dropped.
async fn probe_gateway(config: &OrionWsConfig) -> Result<()> {
    let anonymous = OrionWsConfig {
        auth_token: None,
        ..config.clone()
    };
    let (probe_stream, _response) = connect(&anonymous).await?;
    drop(probe_stream);
    Ok(())
}

/// Connects with credentials only after [`probe_gateway`] proved a gateway is listening.
async fn connect_authenticated(
    config: &OrionWsConfig,
) -> Result<(
    tokio_tungstenite::WebSocketStream<tokio_tungstenite::MaybeTlsStream<tokio::net::TcpStream>>,
    tokio_tungstenite::tungstenite::handshake::client::Response,
)> {
    if config.auth_token.is_some() {
        // Validate the URL (scheme/host) before any I/O, then probe anonymously.
        build_ws_request(config)?;
        probe_gateway(config).await?;
    }
    connect(config).await
}

/// Connect to a WebSocket endpoint directly, classifying handshake failures:
/// - HTTP 401/403 -> `WsClientError::Unauthorized`
/// - HTTP 502/503/504 -> `WsClientError::ConnectionFailed` (transient gateway/proxy unavailability)
/// - Other HTTP response without 101 -> `WsClientError::NonGatewayHttpResponse { status }`
/// - Port closed -> `WsClientError::ConnectionRefused`
pub async fn connect(
    config: &OrionWsConfig,
) -> Result<(
    tokio_tungstenite::WebSocketStream<tokio_tungstenite::MaybeTlsStream<tokio::net::TcpStream>>,
    tokio_tungstenite::tungstenite::handshake::client::Response,
)> {
    let request = build_ws_request(config)?;
    let connect_fut = tokio_tungstenite::connect_async(request);
    match tokio::time::timeout(config.connect_timeout, connect_fut).await {
        Ok(Ok(pair)) => Ok(pair),
        Ok(Err(err)) => Err(WsClientError::from(err)),
        Err(_) => Err(WsClientError::ConnectionFailed(format!(
            "WebSocket connect timed out after {:?}",
            config.connect_timeout
        ))),
    }
}

/// Channel ends owned by the background worker.
struct WorkerChannels {
    audio_in_rx: mpsc::Receiver<Vec<u8>>,
    command_rx: mpsc::Receiver<VoiceClientCommand>,
    audio_out_tx: mpsc::Sender<AudioFrame>,
    event_tx: broadcast::Sender<VoiceServerEvent>,
    status_tx: watch::Sender<ConnectionStatus>,
    latency_tx: watch::Sender<Option<Duration>>,
}

async fn client_worker(
    config: OrionWsConfig,
    mut ch: WorkerChannels,
    audio_gate: Arc<AudioGate>,
    cancel_token: CancellationToken,
) {
    let mut backoff = config.initial_backoff;

    while !cancel_token.is_cancelled() {
        ch.status_tx.send_replace(ConnectionStatus::Connecting);
        let sanitized = sanitize_url_for_logging(&config.url);
        tracing::info!(url = %sanitized, "Connecting to Orion Voice Gateway...");

        let connect_fut = connect_authenticated(&config);
        let connect_res = tokio::select! {
            _ = cancel_token.cancelled() => break,
            res = connect_fut => res,
        };

        match connect_res {
            Ok((ws_stream, response)) => {
                tracing::info!(
                    status = %response.status(),
                    "Connected to Orion Voice Gateway"
                );
                // Mic audio captured while there was no session is stale: drop it before
                // announcing the connection, so the gateway only gets live audio.
                while ch.audio_in_rx.try_recv().is_ok() {}
                // A new session starts a fresh turn: never stay gated across sessions.
                audio_gate.ungate();
                ch.status_tx.send_replace(ConnectionStatus::Connected);
                backoff = config.initial_backoff;

                let session_res =
                    run_session(ws_stream, &config, &mut ch, &audio_gate, &cancel_token).await;

                if cancel_token.is_cancelled() {
                    break;
                }

                if let Err(err) = session_res {
                    if let WsClientError::Unauthorized = err {
                        tracing::error!(
                            "Voice Gateway rejected authentication (4001 Unauthorized)"
                        );
                        ch.status_tx.send_replace(ConnectionStatus::Failed {
                            error: "4001 Unauthorized".to_string(),
                        });
                        return;
                    }
                    tracing::warn!(
                        error = %crate::config::mask_raw_token(&err.to_string()),
                        "Voice Gateway session ended"
                    );
                }

                ch.status_tx.send_replace(ConnectionStatus::Reconnecting);
            }
            Err(err @ (WsClientError::InvalidUrl(_) | WsClientError::HttpRequest(_))) => {
                let sanitized_err = crate::config::mask_raw_token(&err.to_string());
                tracing::error!(error = %sanitized_err, "Invalid WebSocket request configuration");
                ch.status_tx.send_replace(ConnectionStatus::Failed {
                    error: sanitized_err,
                });
                return;
            }
            Err(WsClientError::Unauthorized) => {
                tracing::error!("Voice Gateway rejected authentication (HTTP 401/403)");
                ch.status_tx.send_replace(ConnectionStatus::Failed {
                    error: "4001 Unauthorized".to_string(),
                });
                return;
            }
            Err(err @ WsClientError::NonGatewayHttpResponse { status }) => {
                tracing::error!(
                    status,
                    "Gateway port returned HTTP {status} without 101 Switching Protocols; stopping client"
                );
                ch.status_tx.send_replace(ConnectionStatus::Failed {
                    error: err.to_string(),
                });
                return;
            }
            Err(err) => {
                tracing::warn!(
                    error = %crate::config::mask_raw_token(&err.to_string()),
                    backoff_ms = backoff.as_millis(),
                    "Failed to connect to Voice Gateway, reconnecting after backoff..."
                );
                ch.status_tx.send_replace(ConnectionStatus::Reconnecting);
            }
        }

        let sleep_duration = config.reconnect_delay(backoff);

        tokio::select! {
            _ = cancel_token.cancelled() => {
                break;
            }
            _ = tokio::time::sleep(sleep_duration) => {
                backoff = (backoff.mul_f64(config.backoff_multiplier)).min(config.max_backoff);
            }
        }
    }

    ch.status_tx.send_replace(ConnectionStatus::Disconnected);
    tracing::info!("Orion Voice Gateway client worker stopped");
}

/// Writes one frame, bounded by `limit` and abortable by cancellation, so a stalled
/// socket can neither block shutdown nor keep a dead session "Connected".
async fn send_bounded<W>(
    ws_write: &mut W,
    msg: Message,
    limit: Duration,
    cancel_token: &CancellationToken,
) -> Result<()>
where
    W: Sink<Message, Error = tokio_tungstenite::tungstenite::Error> + Unpin,
{
    tokio::select! {
        _ = cancel_token.cancelled() => Err(WsClientError::Shutdown),
        res = tokio::time::timeout(limit, ws_write.send(msg)) => match res {
            Ok(sent) => sent.map_err(Into::into),
            Err(_) => Err(WsClientError::ConnectionFailed(format!(
                "WebSocket send timed out after {limit:?}"
            ))),
        },
    }
}

async fn run_session<S>(
    ws_stream: tokio_tungstenite::WebSocketStream<S>,
    config: &OrionWsConfig,
    ch: &mut WorkerChannels,
    audio_gate: &AudioGate,
    cancel_token: &CancellationToken,
) -> Result<()>
where
    S: tokio::io::AsyncRead + tokio::io::AsyncWrite + Unpin,
{
    let (mut ws_write, mut ws_read) = ws_stream.split();
    let mut ping_interval = tokio::time::interval(config.ping_interval);
    ping_interval.set_missed_tick_behavior(tokio::time::MissedTickBehavior::Delay);
    ping_interval.tick().await;

    let send_limit = config.ping_interval;
    let liveness_limit = config.ping_interval * 2;
    // Oldest unanswered ping (cleared by `pong`).
    let mut last_ping_sent: Option<tokio::time::Instant> = None;
    // Any inbound frame proves the peer is alive (pongs can queue behind audio).
    let mut last_inbound = tokio::time::Instant::now();
    // First frame discarded by the local-interrupt gate (for the safety net).
    let mut gated_since: Option<tokio::time::Instant> = None;

    loop {
        tokio::select! {
            _ = cancel_token.cancelled() => {
                tracing::debug!("Cancellation received, closing WebSocket cleanly...");
                let close_frame = Message::Close(Some(CloseFrame {
                    code: CloseCode::Normal,
                    reason: "Client shutdown".into(),
                }));
                let _ = tokio::time::timeout(CLOSE_SEND_TIMEOUT, ws_write.send(close_frame)).await;
                return Ok(());
            }

            _ = ping_interval.tick() => {
                if last_ping_sent.is_some() && last_inbound.elapsed() >= liveness_limit {
                    tracing::warn!(
                        silent_ms = last_inbound.elapsed().as_millis(),
                        "No pong or traffic from Voice Gateway, reconnecting"
                    );
                    return Err(WsClientError::ConnectionFailed("pong timeout".to_string()));
                }
                match serde_json::to_string(&VoiceClientCommand::Ping) {
                    Ok(payload) => {
                        last_ping_sent.get_or_insert_with(tokio::time::Instant::now);
                        if let Err(err) = send_bounded(&mut ws_write, Message::Text(payload.into()), send_limit, cancel_token).await {
                            tracing::warn!(error = %err, "Failed to send keepalive ping");
                            return Err(err);
                        }
                    }
                    Err(err) => {
                        tracing::error!(error = %err, "Failed to serialize Ping command");
                    }
                }
            }

            Some(cmd) = ch.command_rx.recv() => {
                match serde_json::to_string(&cmd) {
                    Ok(payload) => {
                        if let VoiceClientCommand::Ping = &cmd {
                            last_ping_sent.get_or_insert_with(tokio::time::Instant::now);
                        }
                        if let Err(err) = send_bounded(&mut ws_write, Message::Text(payload.into()), send_limit, cancel_token).await {
                            tracing::warn!(error = %err, "Failed to send command to WebSocket");
                            return Err(err);
                        }
                    }
                    Err(err) => {
                        tracing::error!(error = %err, "Failed to serialize client command");
                    }
                }
            }

            Some(mic_chunk) = ch.audio_in_rx.recv() => {
                if let Err(err) = send_bounded(&mut ws_write, Message::Binary(mic_chunk.into()), send_limit, cancel_token).await {
                    tracing::warn!(error = %err, "Failed to send mic audio frame to WebSocket");
                    return Err(err);
                }
            }

            msg_opt = ws_read.next() => {
                if matches!(msg_opt, Some(Ok(_))) {
                    last_inbound = tokio::time::Instant::now();
                }
                match msg_opt {
                    Some(Ok(Message::Binary(bytes))) => {
                        // 24kHz PCM from Orion Voice Gateway
                        match audio_gate.admit() {
                            Some(epoch) => {
                                gated_since = None;
                                let frame = AudioFrame { epoch, pcm: bytes.to_vec() };
                                if let Err(mpsc::error::TrySendError::Full(_)) = ch.audio_out_tx.try_send(frame) {
                                    audio_gate.dropped_frames.fetch_add(1, Ordering::Relaxed);
                                    tracing::warn!("Audio output channel full, dropping newest frame");
                                }
                            }
                            None => {
                                // Audio of a locally interrupted turn: discard.
                                let since = *gated_since.get_or_insert_with(tokio::time::Instant::now);
                                if since.elapsed() >= AUDIO_GATE_SAFETY {
                                    tracing::warn!("No `interrupted` acknowledgement from Voice Gateway, resuming audio");
                                    audio_gate.ungate();
                                    gated_since = None;
                                }
                            }
                        }
                    }
                    Some(Ok(Message::Text(text))) => {
                        match serde_json::from_str::<VoiceServerEvent>(&text) {
                            Ok(event) => {
                                match &event {
                                    VoiceServerEvent::Pong { .. } => {
                                        if let Some(sent) = last_ping_sent.take() {
                                            let rtt = sent.elapsed();
                                            ch.latency_tx.send_replace(Some(rtt));
                                            tracing::debug!(rtt_ms = rtt.as_millis(), "Voice Gateway pong received");
                                        }
                                    }
                                    // Must happen before the event is broadcast, so a consumer
                                    // that flushes on `interrupted` never sees older frames.
                                    VoiceServerEvent::Interrupted { .. } => audio_gate.advance(false),
                                    VoiceServerEvent::TurnComplete => audio_gate.ungate(),
                                    _ => {}
                                }
                                let _ = ch.event_tx.send(event);
                            }
                            Err(err) => {
                                tracing::warn!(
                                    error = %err,
                                    text_len = text.len(),
                                    "Ignored malformed text frame from Voice Gateway"
                                );
                            }
                        }
                    }
                    Some(Ok(Message::Ping(payload))) => {
                        send_bounded(&mut ws_write, Message::Pong(payload), send_limit, cancel_token).await?;
                    }
                    Some(Ok(Message::Pong(_))) => {
                        // Protocol level pong
                    }
                    Some(Ok(Message::Close(frame))) => {
                        tracing::info!(
                            code = ?frame.as_ref().map(|f| f.code),
                            reason = ?frame.as_ref().map(|f| f.reason.as_str()),
                            "Server closed WebSocket connection"
                        );
                        let is_auth_failure = if let Some(ref f) = frame {
                            let code = u16::from(f.code);
                            code == 4001
                                || code == 4003
                                || f.reason.to_ascii_lowercase().contains("unauthorized")
                        } else {
                            false
                        };
                        if is_auth_failure {
                            return Err(WsClientError::Unauthorized);
                        }
                        return Err(WsClientError::ConnectionFailed("Server closed connection".to_string()));
                    }
                    Some(Ok(Message::Frame(_))) => {}
                    Some(Err(err)) => {
                        tracing::warn!(error = %err, "WebSocket read error");
                        return Err(err.into());
                    }
                    None => {
                        tracing::info!("WebSocket stream reached EOF");
                        return Err(WsClientError::ConnectionFailed("WebSocket EOF".to_string()));
                    }
                }
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn test_audio_gate_epoch_and_gate_bit() {
        let gate = AudioGate::default();
        assert_eq!(gate.admit(), Some(0));

        gate.advance(true); // interrupt local
        assert_eq!(gate.epoch(), 1);
        assert_eq!(gate.admit(), None);

        gate.advance(false); // `interrupted` del gateway
        assert_eq!(gate.epoch(), 2);
        assert_eq!(gate.admit(), Some(2));

        gate.advance(true);
        gate.ungate(); // `turn_complete` o nueva sesión
        assert_eq!(gate.admit(), Some(3));
    }
}
