use crate::client::HttpGatewayClient;
use orion_protocol::{DesktopHudPayload, GpuTelemetry};
use std::fmt;
use std::sync::Arc;
use std::sync::atomic::{AtomicU32, Ordering};
use std::time::Duration;
use tokio::sync::watch;

pub const DEFAULT_POLL_INTERVAL: Duration = Duration::from_secs(2);
pub const DEFAULT_MAX_BACKOFF: Duration = Duration::from_secs(15);
pub const DEFAULT_BACKOFF_FACTOR: f64 = 1.5;

/// Represents the current polling state of the desktop HUD.
#[derive(Debug, Clone, PartialEq)]
pub enum PollState {
    /// Initial state prior to the first poll.
    Initial,

    /// Successfully polled and received fresh data from the Orion gateway.
    Online(Box<DesktopHudPayload>),

    /// Connection to gateway failed, but a previous payload is retained in degraded mode.
    Degraded {
        last_known: Box<DesktopHudPayload>,
        error: String,
    },

    /// Gateway is unreachable and no previous payload is available.
    Offline { error: String },
}

impl PollState {
    /// Returns the currently available payload if any (fresh or degraded).
    pub fn payload(&self) -> Option<&DesktopHudPayload> {
        match self {
            Self::Online(p) => Some(p),
            Self::Degraded { last_known, .. } => Some(last_known),
            Self::Initial | Self::Offline { .. } => None,
        }
    }

    /// Returns `true` if currently connected and online.
    pub fn is_online(&self) -> bool {
        matches!(self, Self::Online(_))
    }
}

/// Closure or provider trait for fetching current local hardware telemetry (e.g. from `orion-hw-probe`).
pub type LocalTelemetryProvider = Arc<dyn Fn() -> Option<GpuTelemetry> + Send + Sync>;

/// Callback invoked on polling state updates.
pub type PollCallback = Arc<dyn Fn(&PollState) + Send + Sync>;

/// Background async poller for the desktop HUD.
pub struct HudPoller {
    client: HttpGatewayClient,
    poll_interval: Duration,
    max_backoff: Duration,
    backoff_factor: f64,
    local_telemetry_provider: Option<LocalTelemetryProvider>,
    callback: Option<PollCallback>,
    consecutive_errors: Arc<AtomicU32>,
    state_tx: watch::Sender<PollState>,
    state_rx: watch::Receiver<PollState>,
}

impl fmt::Debug for HudPoller {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.debug_struct("HudPoller")
            .field("client", &self.client)
            .field("poll_interval", &self.poll_interval)
            .field("max_backoff", &self.max_backoff)
            .field("backoff_factor", &self.backoff_factor)
            .field("consecutive_errors", &self.consecutive_errors())
            .field("current_state", &self.current_state())
            .finish()
    }
}

impl HudPoller {
    /// Creates a new `HudPoller` with the given client.
    pub fn new(client: HttpGatewayClient) -> Self {
        let (state_tx, state_rx) = watch::channel(PollState::Initial);
        Self {
            client,
            poll_interval: DEFAULT_POLL_INTERVAL,
            max_backoff: DEFAULT_MAX_BACKOFF,
            backoff_factor: DEFAULT_BACKOFF_FACTOR,
            local_telemetry_provider: None,
            callback: None,
            consecutive_errors: Arc::new(AtomicU32::new(0)),
            state_tx,
            state_rx,
        }
    }

    /// Configures the base polling interval (raising `max_backoff` if needed, so the
    /// error backoff can never shorten the interval).
    pub fn with_interval(mut self, interval: Duration) -> Self {
        self.poll_interval = interval;
        self.max_backoff = self.max_backoff.max(interval);
        self
    }

    /// Configures error backoff parameters (max backoff interval and growth factor).
    pub fn with_backoff(mut self, max_backoff: Duration, factor: f64) -> Self {
        self.max_backoff = max_backoff.max(self.poll_interval);
        self.backoff_factor = factor.max(1.0);
        self
    }

    /// Configures the maximum backoff interval.
    pub fn with_max_backoff(mut self, max_backoff: Duration) -> Self {
        self.max_backoff = max_backoff.max(self.poll_interval);
        self
    }

    /// Registers a state change callback invoked on every poll completion.
    pub fn with_callback(mut self, callback: impl Fn(&PollState) + Send + Sync + 'static) -> Self {
        self.callback = Some(Arc::new(callback));
        self
    }

    /// Attaches a local hardware telemetry provider closure.
    pub fn with_local_telemetry_provider(
        mut self,
        provider: impl Fn() -> Option<GpuTelemetry> + Send + Sync + 'static,
    ) -> Self {
        self.local_telemetry_provider = Some(Arc::new(provider));
        self
    }

    /// Subscribes to polling state changes via a `tokio::sync::watch` channel receiver.
    pub fn subscribe(&self) -> watch::Receiver<PollState> {
        self.state_rx.clone()
    }

    /// Returns the current polling state.
    pub fn current_state(&self) -> PollState {
        self.state_rx.borrow().clone()
    }

    /// Returns the configured base polling interval.
    pub fn poll_interval(&self) -> Duration {
        self.poll_interval
    }

    /// Returns the configured maximum backoff interval.
    pub fn max_backoff(&self) -> Duration {
        self.max_backoff
    }

    /// Returns the configured backoff multiplication factor.
    pub fn backoff_factor(&self) -> f64 {
        self.backoff_factor
    }

    /// Returns the number of consecutive polling errors encountered.
    pub fn consecutive_errors(&self) -> u32 {
        self.consecutive_errors.load(Ordering::SeqCst)
    }

    /// Calculates the current interval taking active error backoff into account.
    pub fn current_interval(&self) -> Duration {
        let errors = self.consecutive_errors();
        if errors == 0 {
            self.poll_interval
        } else {
            let factor = self.backoff_factor.powi(errors.min(10) as i32);
            let cap = self.max_backoff.max(self.poll_interval).as_secs_f64();
            let secs = (self.poll_interval.as_secs_f64() * factor).min(cap);
            Duration::from_secs_f64(secs)
        }
    }

    /// Performs a single poll cycle synchronously or asynchronously, updating internal state
    /// and resetting or incrementing error backoff.
    pub async fn poll_once(&self) -> PollState {
        let local_telemetry = self
            .local_telemetry_provider
            .as_ref()
            .and_then(|prov| prov());

        let result = self
            .client
            .poll_hud_and_merge(local_telemetry.as_ref())
            .await;

        let prev = self.state_rx.borrow().clone();
        let new_state = match result {
            Ok(payload) => {
                // Successful poll -> reset error backoff
                self.consecutive_errors.store(0, Ordering::SeqCst);
                PollState::Online(Box::new(payload))
            }
            Err(err) => {
                // Failed poll -> increment error counter for exponential backoff
                self.consecutive_errors.fetch_add(1, Ordering::SeqCst);
                let err_msg = err.to_string();
                if let Some(last_known) = prev.payload().cloned() {
                    PollState::Degraded {
                        last_known: Box::new(last_known),
                        error: err_msg,
                    }
                } else {
                    PollState::Offline { error: err_msg }
                }
            }
        };

        let _ = self.state_tx.send(new_state.clone());
        if let Some(cb) = &self.callback {
            cb(&new_state);
        }
        new_state
    }

    /// Spawns the background polling loop on the active Tokio runtime.
    /// Employs exponential backoff on consecutive failures and resets to `poll_interval` on recovery.
    /// Polling stops cleanly when `shutdown_rx` changes to `true`, also in the middle of
    /// a poll (an in-flight request is dropped instead of awaited).
    pub fn spawn_loop(self, mut shutdown_rx: watch::Receiver<bool>) -> tokio::task::JoinHandle<()> {
        tokio::spawn(async move {
            let mut delay = Duration::ZERO; // immediate initial poll
            loop {
                if !delay.is_zero() {
                    tokio::select! {
                        _ = tokio::time::sleep(delay) => {}
                        changed = shutdown_rx.changed() => {
                            if Self::is_shutdown(changed, &shutdown_rx) {
                                break;
                            }
                            continue;
                        }
                    }
                }

                tokio::select! {
                    _ = self.poll_once() => {}
                    changed = shutdown_rx.changed() => {
                        if Self::is_shutdown(changed, &shutdown_rx) {
                            break;
                        }
                    }
                }
                delay = self.current_interval();
            }
            tracing::info!("HUD poller received shutdown signal; stopping gracefully");
        })
    }

    fn is_shutdown(
        changed: Result<(), watch::error::RecvError>,
        shutdown_rx: &watch::Receiver<bool>,
    ) -> bool {
        changed.is_err() || *shutdown_rx.borrow()
    }

    /// Spawns the HUD poller in a dedicated background OS thread with its own isolated
    /// Tokio runtime, ideal for UI frameworks (such as GPUI) where the main UI thread
    /// does not host an ambient Tokio runtime.
    pub fn spawn_in_background_thread(
        self,
        shutdown_rx: watch::Receiver<bool>,
    ) -> std::io::Result<std::thread::JoinHandle<()>> {
        std::thread::Builder::new()
            .name("orion-hud-poller".into())
            .spawn(move || {
                let rt = match tokio::runtime::Builder::new_current_thread()
                    .enable_all()
                    .build()
                {
                    Ok(rt) => rt,
                    Err(err) => {
                        tracing::error!(
                            "Failed to create background Tokio runtime for HUD poller: {}",
                            err
                        );
                        return;
                    }
                };

                rt.block_on(async move {
                    let handle = self.spawn_loop(shutdown_rx);
                    let _ = handle.await;
                });
            })
    }
}
