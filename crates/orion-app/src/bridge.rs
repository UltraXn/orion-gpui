//! Background dedicated Tokio runtime bridge and event dispatcher for Orion GPUI.
//!
//! Spawns:
//! 1. Full-duplex WebSocket client (`ws://127.0.0.1:8765/ws/voice`) for voice streaming.
//! 2. PC Microphone capture -> 16kHz PCM chunks -> WS output.
//! 3. PC Speaker playback -> 24kHz PCM from WS -> CPAL output with instant barge-in flush.
//! 4. Local RTX 3080 Ti hardware telemetry ticker (2-second interval, configured PSU cap).
//! 5. HTTP HUD poller (`GET /api/desktop/hud`): mood, recent tools and, only when the
//!    local probe fails, remote telemetry.
//! 6. Non-blocking async channel bridge communicating with the GPUI UI thread.
//! 7. Optional mock simulator for headless, gateway-free testing and demonstrations.
//!
//! The command loop never awaits the network: WS commands use `try_send_command`
//! (QA-4 Q4-08), so Mute and Shutdown are applied even with the gateway down.

use std::sync::Arc;
use std::sync::atomic::{AtomicBool, AtomicU32, Ordering};
use std::time::{Duration, Instant};

use async_channel::{Receiver, Sender};
use orion_audio_dsp::{InterpolationMode, Resampler, bytes_le_to_f32, f32_to_pcm16_le_bytes};
use orion_audio_in::{
    AudioHealthSnapshot, AudioInReceiver, ListeningMode as InListeningMode, MicCaptureConfig,
    MicCaptureHandle, PttState, start_mic_capture,
};
use orion_audio_out::{AudioOutError, AudioOutputConfig, AudioOutputEngine};
use orion_config::config::{
    DesktopConfig, MAX_MIC_GAIN, MAX_SPEAKER_VOLUME, OperatorLoadout, validate_audio_level,
    validate_gpu_psu_cap, validate_process_name,
};
use orion_config::i18n::I18n;
use orion_hw_probe::collector::collect_gpu_telemetry;
use orion_net_http::client::HttpGatewayClient;
use orion_net_ws::client::OrionWsClient;
use orion_net_ws::{OrionWsClientHandle, OrionWsConfig, VoiceClientCommand};
use orion_os_actions::{
    ActionSafetyPolicy, ElementTarget, OsAction, OsActionExecutor, ProcessWriteLease, WindowTarget,
    token_fingerprint,
};
use orion_protocol::telemetry::TelemetrySource;
use orion_protocol::voice::{ConnectionStatus, ListeningMode, VoiceServerEvent};
use orion_protocol::{DesktopHudPayload, ToolEventEntry, ToolExecutionStatus};
use orion_state::TriSystemHealth;
use orion_state::store::OrionHudStore;
use parking_lot::{Mutex, RwLock};
use tokio::sync::{broadcast, watch};
use tracing::{debug, error, info, warn};

use crate::footer::{OsControlMode, resolve_os_control_mode};
use crate::listening_mode_from_config;
use crate::os_approval::HudApprovalHub;

/// Minimum spacing between repeated warnings of the same kind (playback overflow, HTTP).
pub const WARN_INTERVAL: Duration = Duration::from_secs(5);

/// Commands sent from the GPUI UI thread to the background bridge runtime.
#[derive(Clone, PartialEq)]
pub enum BridgeCommand {
    /// Toggles active PTT state (e.g. while Spacebar is held).
    TogglePtt(bool),
    /// Updates listening mode (Continuous, PushToTalk, Muted).
    SetListeningMode(ListeningMode),
    /// Instantly triggers Gemini Live interrupt / barge-in.
    TriggerInterrupt,
    /// Requests a voice preset change (e.g. Fenrir, Puck, Charon).
    ChangeVoice(String),
    /// Confirms or denies an OS Action request (HUD human channel).
    ConfirmOsAction { token: String, approve: bool },
    /// Hot-swaps the active CPAL microphone input device without closing the WebSocket (`S17`).
    SelectAudioInput(Option<String>),
    /// Hot-swaps the active CPAL speaker output device without closing the WebSocket (`S17`).
    SelectAudioOutput(Option<String>),
    /// Adjusts microphone input gain (`0.0..=2.0`) lock-free (`S17`).
    SetMicGain(f32),
    /// Adjusts speaker playback volume (`0.0..=1.0`) lock-free (`S17`).
    SetSpeakerVolume(f32),
    /// Enables or disables automatic `-12 dB` acoustic echo ducking (`S21`).
    SetEchoDucking(bool),
    /// Plays a local 440 Hz Hann-windowed calibration tone (`S17`).
    TestAudioOutputTone,
    /// Routes local microphone capture to speaker output for `duration_ms` while suppressing WS uplink (`S19`).
    StartMicLoopbackTest { duration_ms: u64 },
    /// Updates the GPU PSU safe wattage cap dynamically (`S17`).
    UpdateGpuPsuCap(f32),
    /// Resets the recorded session peak GPU wattage (`S21`).
    ResetPeakPowerSession,
    /// Replaces the static OS-action allowed write-process list fail-closed (`S17`).
    UpdateAllowedWriteProcesses(Vec<String>),
    /// Grants a scoped temporary write-destination lease for one executable (`S20`).
    GrantProcessLease {
        process: String,
        duration_secs: Option<u64>,
        uses: Option<u32>,
    },
    /// Emergency panic lockdown: revokes leases, clears allowlist, forces dry-run, denies all pending (`S20`).
    EmergencyOsLockdown,
    /// Runs a non-blocking tri-system health probe (CPAL audio, Voice WS, Orion API HTTP) (`S21`).
    RunTriSystemProbe,
    /// Applies a 1-click operator station loadout (`Coding`, `Gaming`, `NightOps`) (`S22`).
    ApplyOperatorLoadout(OperatorLoadout),
    /// Requests aborting an active coding harness job (`S25`).
    AbortCodingJob(String),
    /// Requests a graceful shutdown of all background tasks.
    Shutdown,
}

impl std::fmt::Debug for BridgeCommand {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        match self {
            Self::TogglePtt(a) => f.debug_tuple("TogglePtt").field(a).finish(),
            Self::SetListeningMode(m) => f.debug_tuple("SetListeningMode").field(m).finish(),
            Self::TriggerInterrupt => f.write_str("TriggerInterrupt"),
            Self::ChangeVoice(v) => f.debug_tuple("ChangeVoice").field(v).finish(),
            Self::ConfirmOsAction { approve, .. } => f
                .debug_struct("ConfirmOsAction")
                .field("token", &"[REDACTED]")
                .field("approve", approve)
                .finish(),
            Self::SelectAudioInput(d) => f.debug_tuple("SelectAudioInput").field(d).finish(),
            Self::SelectAudioOutput(d) => f.debug_tuple("SelectAudioOutput").field(d).finish(),
            Self::SetMicGain(g) => f.debug_tuple("SetMicGain").field(g).finish(),
            Self::SetSpeakerVolume(v) => f.debug_tuple("SetSpeakerVolume").field(v).finish(),
            Self::SetEchoDucking(e) => f.debug_tuple("SetEchoDucking").field(e).finish(),
            Self::TestAudioOutputTone => f.write_str("TestAudioOutputTone"),
            Self::StartMicLoopbackTest { duration_ms } => f
                .debug_struct("StartMicLoopbackTest")
                .field("duration_ms", duration_ms)
                .finish(),
            Self::UpdateGpuPsuCap(w) => f.debug_tuple("UpdateGpuPsuCap").field(w).finish(),
            Self::ResetPeakPowerSession => f.write_str("ResetPeakPowerSession"),
            Self::UpdateAllowedWriteProcesses(p) => f
                .debug_tuple("UpdateAllowedWriteProcesses")
                .field(p)
                .finish(),
            Self::GrantProcessLease {
                process,
                duration_secs,
                uses,
            } => f
                .debug_struct("GrantProcessLease")
                .field("process", process)
                .field("duration_secs", duration_secs)
                .field("uses", uses)
                .finish(),
            Self::EmergencyOsLockdown => f.write_str("EmergencyOsLockdown"),
            Self::RunTriSystemProbe => f.write_str("RunTriSystemProbe"),
            Self::ApplyOperatorLoadout(l) => {
                f.debug_tuple("ApplyOperatorLoadout").field(l).finish()
            }
            Self::AbortCodingJob(j) => f.debug_tuple("AbortCodingJob").field(j).finish(),
            Self::Shutdown => f.write_str("Shutdown"),
        }
    }
}

/// UI events dispatched from the background runtime to the GPUI thread.
#[derive(Debug, Clone, PartialEq)]
pub enum BridgeUiEvent {
    /// Reactive state store was updated; UI should re-render.
    StateUpdated,
    /// Model speech was interrupted; UI should flash barge-in indicator.
    Interrupted,
    /// A background communication error occurred.
    Error(String),
}

/// Minimal control surface over an active microphone capture source (allows fake mic injection in tests).
pub(crate) trait MicCaptureControl: Send + Sync {
    fn set_ptt_active(&self, active: bool);
    fn set_listening_mode(&self, mode: InListeningMode);
    fn set_gain(&self, _gain: f32) {}
    fn set_echo_ducking_active(&self, _active: bool) {}
    fn has_stream_error(&self) -> bool {
        false
    }
    fn health_snapshot(&self) -> Option<AudioHealthSnapshot> {
        None
    }
    fn pause(&self);
}

impl MicCaptureControl for MicCaptureHandle {
    fn set_ptt_active(&self, active: bool) {
        MicCaptureHandle::set_ptt_active(self, active);
    }

    fn set_listening_mode(&self, mode: InListeningMode) {
        MicCaptureHandle::set_listening_mode(self, mode);
    }

    fn set_gain(&self, gain: f32) {
        MicCaptureHandle::set_gain(self, gain);
    }

    fn set_echo_ducking_active(&self, active: bool) {
        MicCaptureHandle::set_echo_ducking_active(self, active);
    }

    fn has_stream_error(&self) -> bool {
        MicCaptureHandle::has_stream_error(self)
    }

    fn health_snapshot(&self) -> Option<AudioHealthSnapshot> {
        Some(MicCaptureHandle::health_snapshot(self))
    }

    fn pause(&self) {
        let _ = MicCaptureHandle::pause(self);
    }
}

pub(crate) type MicCaptureStarter = Arc<
    dyn Fn(MicCaptureConfig) -> Option<(Arc<dyn MicCaptureControl>, AudioInReceiver)> + Send + Sync,
>;

/// Resamples a 16 kHz signed 16-bit LE mono PCM chunk to 24 kHz signed 16-bit LE mono PCM
/// for local microphone loopback calibration (`S19`).
pub fn resample_pcm16k_to_pcm24k(pcm_16k: &[u8]) -> Vec<u8> {
    if pcm_16k.len() < 2 {
        return Vec::new();
    }
    let mono_16k = bytes_le_to_f32(pcm_16k);
    let Ok(mut resampler) = Resampler::new(16_000, 24_000, InterpolationMode::Linear) else {
        return Vec::new();
    };
    let mono_24k = resampler.process(&mono_16k);
    f32_to_pcm16_le_bytes(&mono_24k)
}

fn start_real_mic_capture(
    mic_config: MicCaptureConfig,
) -> Option<(Arc<dyn MicCaptureControl>, AudioInReceiver)> {
    match start_mic_capture(mic_config) {
        Ok(mut handle) => {
            let rx = handle.take_receiver()?;
            Some((Arc::new(handle), rx))
        }
        Err(e) => {
            warn!(
                "Microphone capture initialization failed: {e}. Running without local mic input."
            );
            None
        }
    }
}

/// Thread-safe 5-second suppression cache for in-flight remote approval decisions.
/// Prevents card flicker when poll returns before the server reconciles the token.
#[derive(Debug, Default)]
pub struct InFlightSuppressionCache {
    tokens: Mutex<std::collections::HashMap<String, Instant>>,
}

impl InFlightSuppressionCache {
    pub fn new() -> Self {
        Self::default()
    }

    pub fn insert(&self, token: String) {
        let mut map = self.tokens.lock();
        map.insert(token, Instant::now());
    }

    pub fn prune_and_filter(
        &self,
        remote: Vec<orion_protocol::RemoteApprovalItem>,
    ) -> Vec<orion_protocol::RemoteApprovalItem> {
        let now = Instant::now();
        let mut map = self.tokens.lock();
        map.retain(|_, inserted_at| now.duration_since(*inserted_at) < Duration::from_secs(5));
        remote
            .into_iter()
            .filter(|item| !map.contains_key(&item.token_id))
            .collect()
    }

    pub fn is_suppressed(&self, token: &str) -> bool {
        let now = Instant::now();
        let mut map = self.tokens.lock();
        map.retain(|_, inserted_at| now.duration_since(*inserted_at) < Duration::from_secs(5));
        map.contains_key(token)
    }
}

/// Shared lock-free / mutex runtime telemetry inspected by `SettingsPanel` and tests.
struct BridgeSharedState {
    allowed_write_processes: Mutex<Vec<String>>,
    active_executor: Mutex<Option<Arc<OsActionExecutor>>>,
    active_mic: Mutex<Option<Arc<dyn MicCaptureControl>>>,
    active_input_device: Mutex<Option<String>>,
    active_output_device: Mutex<Option<String>>,
    loopback_active: AtomicBool,
    info_notices: Mutex<Vec<String>>,
    suppression_cache: InFlightSuppressionCache,
    known_remote_tokens: Mutex<std::collections::HashSet<String>>,
}

impl BridgeSharedState {
    fn new(config: &DesktopConfig) -> Self {
        Self {
            allowed_write_processes: Mutex::new(config.allowed_write_processes.clone()),
            active_executor: Mutex::new(None),
            active_mic: Mutex::new(None),
            active_input_device: Mutex::new(config.audio_device.clone()),
            active_output_device: Mutex::new(config.audio_output_device.clone()),
            loopback_active: AtomicBool::new(false),
            info_notices: Mutex::new(Vec::new()),
            suppression_cache: InFlightSuppressionCache::new(),
            known_remote_tokens: Mutex::new(std::collections::HashSet::new()),
        }
    }

    fn record_remote_token(&self, token: String) {
        self.known_remote_tokens.lock().insert(token);
    }

    fn is_known_remote(&self, token: &str) -> bool {
        self.known_remote_tokens.lock().contains(token)
    }

    fn push_info_notice(&self, msg: String) {
        let mut notices = self.info_notices.lock();
        if notices.len() >= 16 {
            notices.remove(0);
        }
        notices.push(msg);
    }
}

/// Handle held by the GPUI application to control background tasks.
pub struct AppBridge {
    pub command_tx: Sender<BridgeCommand>,
    pub event_rx: Receiver<BridgeUiEvent>,
    pub store: OrionHudStore,
    pub config: DesktopConfig,
    pub is_mock: bool,
    approval_timeout: Duration,
    os_control_live: Arc<AtomicBool>,
    ptt_state: PttState,
    shared: Arc<BridgeSharedState>,
    thread: Mutex<Option<std::thread::JoinHandle<()>>>,
}

impl AppBridge {
    /// Launches the background Tokio runtime on a dedicated OS worker thread.
    pub fn start(config: DesktopConfig, store: OrionHudStore, is_mock: bool) -> Self {
        Self::start_with_mic_starter(config, store, is_mock, Arc::new(start_real_mic_capture))
    }

    pub(crate) fn start_with_mic_starter(
        config: DesktopConfig,
        store: OrionHudStore,
        is_mock: bool,
        mic_starter: MicCaptureStarter,
    ) -> Self {
        let (command_tx, command_rx) = async_channel::bounded::<BridgeCommand>(128);
        let (event_tx, event_rx) = async_channel::bounded::<BridgeUiEvent>(256);

        let ptt_state = PttState::new(false);
        let ptt_clone = ptt_state.clone();
        let os_control_live = Arc::new(AtomicBool::new(false));
        let os_control_live_clone = Arc::clone(&os_control_live);
        let shared = Arc::new(BridgeSharedState::new(&config));
        let shared_clone = Arc::clone(&shared);
        let store_clone = store.clone();
        let config_clone = config.clone();

        let thread = std::thread::Builder::new()
            .name("orion-bridge-tokio".to_string())
            .spawn(move || {
                let rt = match tokio::runtime::Builder::new_multi_thread()
                    .worker_threads(4)
                    .enable_all()
                    .thread_name("orion-tokio-worker")
                    .build()
                {
                    Ok(rt) => rt,
                    Err(e) => {
                        error!("Failed to initialize Tokio runtime for Orion HUD: {e}");
                        return;
                    }
                };

                rt.block_on(async move {
                    if is_mock {
                        run_mock_bridge_runtime(
                            config_clone,
                            store_clone,
                            ptt_clone,
                            command_rx,
                            event_tx,
                            os_control_live_clone,
                            shared_clone,
                        )
                        .await;
                    } else {
                        run_bridge_runtime(
                            config_clone,
                            store_clone,
                            ptt_clone,
                            command_rx,
                            event_tx,
                            mic_starter,
                            os_control_live_clone,
                            shared_clone,
                        )
                        .await;
                    }
                });
                // Bounded wait for in-flight blocking probes (`nvidia-smi`, up to 2 s).
                rt.shutdown_timeout(Duration::from_millis(500));
            })
            .expect("Failed to spawn Orion Tokio bridge worker thread");

        let approval_timeout = os_action_policy(&config)
            .confirmation_ttl
            .to_std()
            .unwrap_or(crate::os_approval::MAX_APPROVAL_WAIT)
            .min(crate::os_approval::MAX_APPROVAL_WAIT);

        Self {
            command_tx,
            event_rx,
            store,
            config,
            is_mock,
            approval_timeout,
            os_control_live,
            ptt_state,
            shared,
            thread: Mutex::new(Some(thread)),
        }
    }

    /// Returns the effective OS approval confirmation timeout (`min(policy.confirmation_ttl, 60 s)`).
    pub fn approval_timeout(&self) -> Duration {
        self.approval_timeout
    }

    /// Returns the fail-closed OS control execution mode (`DryRun` unless proven `Live`).
    pub fn os_control_mode(&self) -> OsControlMode {
        if self.os_control_live.load(Ordering::Relaxed) {
            OsControlMode::Live
        } else {
            OsControlMode::DryRun
        }
    }

    /// Triggers instantaneous barge-in / interrupt.
    pub fn trigger_interrupt(&self) {
        let _ = self.command_tx.try_send(BridgeCommand::TriggerInterrupt);
    }

    /// Sets PTT active or inactive.
    pub fn set_ptt_active(&self, active: bool) {
        self.ptt_state.set_active(active);
        let _ = self.command_tx.try_send(BridgeCommand::TogglePtt(active));
    }

    /// Sets listening mode.
    pub fn set_listening_mode(&self, mode: ListeningMode) {
        self.store.set_listening_mode(mode);
        let _ = self
            .command_tx
            .try_send(BridgeCommand::SetListeningMode(mode));
    }

    /// Changes active voice preset.
    pub fn change_voice(&self, voice: String) {
        let _ = self.command_tx.try_send(BridgeCommand::ChangeVoice(voice));
    }

    /// Confirms or denies a pending OS action (HUD Approve / Deny).
    ///
    /// The card leaves the store right away so the UI does not show it again before the
    /// bridge applies the decision to the executor.
    pub fn confirm_os_action(&self, token: String, approve: bool) {
        let removed = self.store.resolve_pending_action(&token);
        if matches!(
            removed.as_ref().map(|a| &a.origin),
            Some(orion_state::ApprovalOrigin::RemoteHub { .. })
        ) {
            self.shared.suppression_cache.insert(token.clone());
        }
        let _ = self
            .command_tx
            .try_send(BridgeCommand::ConfirmOsAction { token, approve });
    }

    /// Requests aborting an active coding harness job by ID (`S25`).
    pub fn abort_coding_job(&self, job_id: String) {
        let _ = self
            .command_tx
            .try_send(BridgeCommand::AbortCodingJob(job_id));
    }

    /// Requests a live CPAL microphone device hot-swap without closing the WebSocket (`S17`).
    pub fn select_audio_input(&self, device: Option<String>) {
        let _ = self
            .command_tx
            .try_send(BridgeCommand::SelectAudioInput(device));
    }

    /// Requests a live CPAL speaker output device hot-swap without closing the WebSocket (`S17`).
    pub fn select_audio_output(&self, device: Option<String>) {
        let _ = self
            .command_tx
            .try_send(BridgeCommand::SelectAudioOutput(device));
    }

    /// Updates microphone input gain (`0.0..=2.0`) (`S17`).
    pub fn set_mic_gain(&self, gain: f32) {
        let _ = self.command_tx.try_send(BridgeCommand::SetMicGain(gain));
    }

    /// Updates speaker output volume (`0.0..=1.0`) (`S17`).
    pub fn set_speaker_volume(&self, volume: f32) {
        let _ = self
            .command_tx
            .try_send(BridgeCommand::SetSpeakerVolume(volume));
    }

    /// Enables or disables automatic `-12 dB` acoustic echo ducking (`S21`).
    pub fn set_echo_ducking(&self, enabled: bool) {
        let _ = self
            .command_tx
            .try_send(BridgeCommand::SetEchoDucking(enabled));
    }

    /// Triggers a local 440 Hz Hann-windowed test tone on `AudioOutputEngine` (`S17`).
    pub fn test_audio_output_tone(&self) {
        let _ = self.command_tx.try_send(BridgeCommand::TestAudioOutputTone);
    }

    /// Starts a local microphone loopback calibration test for `duration_ms` (`S19`).
    pub fn start_mic_loopback_test(&self, duration_ms: u64) {
        let _ = self
            .command_tx
            .try_send(BridgeCommand::StartMicLoopbackTest { duration_ms });
    }

    /// Updates the active GPU PSU wattage cap (`S17`).
    pub fn update_gpu_psu_cap(&self, cap_w: f32) {
        let _ = self
            .command_tx
            .try_send(BridgeCommand::UpdateGpuPsuCap(cap_w));
    }

    /// Resets the recorded session peak GPU wattage (`S21`).
    pub fn reset_peak_power_session(&self) {
        let _ = self
            .command_tx
            .try_send(BridgeCommand::ResetPeakPowerSession);
    }

    /// Replaces the allowed OS-action write-destination executables (`S17`).
    pub fn update_allowed_write_processes(&self, processes: Vec<String>) {
        let _ = self
            .command_tx
            .try_send(BridgeCommand::UpdateAllowedWriteProcesses(processes));
    }

    /// Grants a temporary scoped write lease for one executable (`S20`).
    pub fn grant_process_lease(
        &self,
        process: String,
        duration_secs: Option<u64>,
        uses: Option<u32>,
    ) {
        let _ = self.command_tx.try_send(BridgeCommand::GrantProcessLease {
            process,
            duration_secs,
            uses,
        });
    }

    /// Triggers immediate emergency lockdown (revokes leases, clears allowlist, denies pending) (`S20`).
    pub fn emergency_os_lockdown(&self) {
        let _ = self.command_tx.try_send(BridgeCommand::EmergencyOsLockdown);
    }

    /// Launches a non-blocking tri-system health probe (`S21`).
    pub fn run_tri_system_probe(&self) {
        let _ = self.command_tx.try_send(BridgeCommand::RunTriSystemProbe);
    }

    /// Applies an operator loadout preset (`Coding`, `Gaming`, `NightOps`) (`S22`).
    pub fn apply_operator_loadout(&self, loadout: OperatorLoadout) {
        let _ = self
            .command_tx
            .try_send(BridgeCommand::ApplyOperatorLoadout(loadout));
    }

    /// Returns currently active non-expired OS write leases (`S20`).
    pub fn active_leases(&self) -> Vec<ProcessWriteLease> {
        let guard = self.shared.active_executor.lock();
        match guard.as_ref() {
            Some(exec) => exec.policy().active_leases_at(Instant::now()),
            None => Vec::new(),
        }
    }

    /// Returns the currently active allowed write-process list.
    pub fn allowed_write_processes(&self) -> Vec<String> {
        self.shared.allowed_write_processes.lock().clone()
    }

    /// Returns the static write-destination allowlist currently enforced by the live `OsActionExecutor`.
    pub fn executor_allowed_write_processes(&self) -> Vec<String> {
        let guard = self.shared.active_executor.lock();
        match guard.as_ref() {
            Some(exec) => exec.policy().allowed_write_processes,
            None => Vec::new(),
        }
    }

    /// Returns the latest microphone hardware health snapshot, if capture is active.
    pub fn mic_health_snapshot(&self) -> Option<AudioHealthSnapshot> {
        let guard = self.shared.active_mic.lock();
        guard.as_ref().and_then(|mic| mic.health_snapshot())
    }

    /// Returns the active input device override (`None` = system default).
    pub fn active_input_device_name(&self) -> Option<String> {
        self.shared.active_input_device.lock().clone()
    }

    /// Returns the active output device override (`None` = system default).
    pub fn active_output_device_name(&self) -> Option<String> {
        self.shared.active_output_device.lock().clone()
    }

    /// Returns whether the local microphone loopback test is currently active.
    pub fn loopback_active(&self) -> bool {
        self.shared.loopback_active.load(Ordering::Acquire)
    }

    /// Drains informational notices queued by background watchdogs (e.g. USB/BT auto-fallback).
    pub fn drain_info_notices(&self) -> Vec<String> {
        let mut guard = self.shared.info_notices.lock();
        std::mem::take(&mut *guard)
    }

    /// Requests clean shutdown of background bridge (non-blocking, best effort).
    pub fn shutdown(&self) {
        let _ = self.command_tx.try_send(BridgeCommand::Shutdown);
    }

    /// Requests shutdown and waits up to `timeout` for the bridge thread (WS close frame,
    /// microphone pause, runtime shutdown). Returns `true` if the thread finished.
    ///
    /// Call it from a plain thread (e.g. `main` after the GPUI loop), not from the UI.
    pub fn shutdown_and_join(&self, timeout: Duration) -> bool {
        if self.command_tx.try_send(BridgeCommand::Shutdown).is_err()
            && !self.command_tx.is_closed()
        {
            // Queue full: wait for room instead of dropping the shutdown request.
            let _ = self.command_tx.send_blocking(BridgeCommand::Shutdown);
        }
        let Some(handle) = self.thread.lock().take() else {
            return true;
        };
        let (tx, rx) = std::sync::mpsc::channel();
        std::thread::spawn(move || {
            let _ = handle.join();
            let _ = tx.send(());
        });
        rx.recv_timeout(timeout).is_ok()
    }

    /// Returns whether this bridge is running in mock mode.
    pub fn is_mock(&self) -> bool {
        self.is_mock
    }

    /// Creates an AppBridge for unit/integration testing without spawning a background worker thread.
    pub fn mock_channel(store: OrionHudStore) -> (Arc<Self>, Receiver<BridgeCommand>) {
        let (command_tx, command_rx) = async_channel::bounded(128);
        let (_event_tx, event_rx) = async_channel::bounded(128);
        let config = DesktopConfig::default();
        let shared = Arc::new(BridgeSharedState::new(&config));
        let bridge = Arc::new(Self {
            command_tx,
            event_rx,
            store,
            config,
            is_mock: true,
            approval_timeout: crate::os_approval::MAX_APPROVAL_WAIT,
            os_control_live: Arc::new(AtomicBool::new(false)),
            ptt_state: PttState::new(false),
            shared,
            thread: Mutex::new(None),
        });
        (bridge, command_rx)
    }
}

/// Applies incoming server events to store, triggers audio-out flush on interrupt,
/// and dispatches notifications to GPUI.
pub fn process_server_event(
    event: VoiceServerEvent,
    store: &OrionHudStore,
    audio_out: &AudioOutputEngine,
    event_tx: &Sender<BridgeUiEvent>,
) {
    match event {
        VoiceServerEvent::Interrupted { .. } => {
            // Instantaneous barge-in: flush speaker and clear HUD visuals
            audio_out.flush();
            store.clear_output_audio_visuals();
            let _ = event_tx.try_send(BridgeUiEvent::Interrupted);
            let _ = event_tx.try_send(BridgeUiEvent::StateUpdated);
        }
        // Unknown gateway messages are ignored by the store: no repaint (Q1-13).
        VoiceServerEvent::Unknown => {}
        other => {
            store.apply_voice_event(other);
            let _ = event_tx.try_send(BridgeUiEvent::StateUpdated);
        }
    }
}

/// Local barge-in (Space / I / Esc / button). Never blocks (Q4-07, Q4-08).
///
/// With a live session the `Interrupt` is queued with `try_send_command` *before* the
/// flush: that lifts the `orion-net-ws` audio gate, so frames still in flight during the
/// RTT are discarded instead of being pushed after the flush. With the gateway down
/// nothing is queued, so stale interrupts are not replayed on reconnect.
pub fn handle_trigger_interrupt(
    ws: &OrionWsClientHandle,
    audio_out: &AudioOutputEngine,
    store: &OrionHudStore,
) {
    if ws.status().is_connected()
        && let Err(e) = ws.try_send_command(VoiceClientCommand::Interrupt)
    {
        debug!("Interrupt not queued ({e}); the local audio gate is lifted anyway");
    }
    audio_out.flush();
    store.clear_output_audio_visuals();
}

/// Voice preset change. Never blocks: the store is updated at once and the gateway is told
/// only with a live session (the status task re-applies the store voice on every connect).
pub fn handle_change_voice(ws: &OrionWsClientHandle, store: &OrionHudStore, voice: String) {
    store.set_voice(voice.clone());
    if ws.status().is_connected()
        && let Err(e) = ws.try_send_command(VoiceClientCommand::Config { voice })
    {
        debug!("Voice change not queued ({e}); it is re-applied on the next connect");
    }
}

/// Applies a `/api/desktop/hud` payload (Q4-05, Q4-27).
///
/// - Mood always comes from HTTP.
/// - `recent_tools` are merged by span id.
/// - Telemetry is only a fallback: it is ignored while the local probe works. When used,
///   it is marked `Remote`, gets the configured PSU cap, and the store stamps the
///   reception time if the backend sent no timestamp.
///
/// Returns `true` if something visible may have changed.
pub fn apply_http_payload(
    store: &OrionHudStore,
    payload: DesktopHudPayload,
    local_probe_ok: bool,
    psu_cap_w: f32,
) -> bool {
    store.update_mood(payload.mood);
    let _ = store.merge_tool_entries(payload.recent_tools);
    let _ = store.set_coding_jobs(payload.coding_jobs);
    if !local_probe_ok && let Some(mut hw) = payload.hardware {
        hw.source = TelemetrySource::Remote;
        hw.psu_safe_cap_w = psu_cap_w;
        hw.update_power_cap_alert();
        store.update_telemetry(hw);
    }
    true
}

/// Returns `true` if the error string corresponds to a non-gateway HTTP response on the gateway port.
pub fn is_non_gateway_http_error(error: &str) -> bool {
    error.contains("non-gateway HTTP response") || error.contains("NonGatewayHttpResponse")
}

/// Tracks gateway port-conflict warnings so the localized notice is emitted once per episode
/// and rearmed after a successful connection or a different failure.
#[derive(Debug, Default)]
pub struct PortConflictWarnTracker {
    warned: bool,
}

impl PortConflictWarnTracker {
    /// Evaluates a connection status update and returns the localized warning message
    /// when a new port-conflict episode begins.
    pub fn on_status<'a>(&mut self, status: &ConnectionStatus, i18n: &'a I18n) -> Option<&'a str> {
        match status {
            ConnectionStatus::Failed { error } => {
                if is_non_gateway_http_error(error) {
                    if !self.warned {
                        self.warned = true;
                        Some(i18n.gateway_port_conflict())
                    } else {
                        None
                    }
                } else {
                    self.warned = false;
                    None
                }
            }
            status if status.is_connected() => {
                self.warned = false;
                None
            }
            _ => None,
        }
    }
}

/// Maps current WS connection status and measured RTT into `HudSnapshot.latency_ms`.
/// Returns `None` when disconnected/reconnecting/failed so the HUD never fabricates latency.
pub fn resolve_live_latency_ms(
    status: &ConnectionStatus,
    latest_latency: Option<Duration>,
) -> Option<u32> {
    if !status.is_connected() {
        return None;
    }
    latest_latency.map(|d| d.as_millis().min(u32::MAX as u128) as u32)
}

/// Determines whether `VoiceClientCommand::Config { voice }` must be sent on WS connect.
///
/// `voice_gateway.py` (`voice_gateway.py:284-290`) unconditionally invokes `hotreload_voice`
/// whenever it receives `type == "config"`, tearing down and rebuilding the Gemini Live
/// session. Skipping the command when the voice matches the gateway default
/// (`DEFAULT_VOICE_NAME`) or the previously synced voice avoids unnecessary session churn.
pub fn should_sync_voice_on_connect(desired_voice: &str, last_synced_voice: Option<&str>) -> bool {
    let trimmed = desired_voice.trim();
    if trimmed.is_empty() {
        return false;
    }
    match last_synced_voice {
        Some(prev) => prev != trimmed,
        None => trimmed != orion_config::config::DEFAULT_VOICE_NAME,
    }
}

/// Tracks which voice the current gateway session already has (FIX-15 M-5).
///
/// Every WS reconnect opens a fresh gateway session on its default voice, so the synced
/// voice is forgotten whenever the connection leaves `Connected`.
#[derive(Debug, Default)]
pub struct VoiceSyncState {
    last_synced: Option<String>,
}

impl VoiceSyncState {
    /// Returns the voice to send for this status change, if any.
    pub fn on_status(&mut self, connected: bool, desired_voice: &str) -> Option<String> {
        if !connected {
            self.last_synced = None;
            return None;
        }
        should_sync_voice_on_connect(desired_voice, self.last_synced.as_deref())
            .then(|| desired_voice.trim().to_string())
    }

    /// Records that `voice` was queued to the current session.
    pub fn mark_synced(&mut self, voice: String) {
        self.last_synced = Some(voice);
    }
}

/// Log severity for HTTP HUD polling failures.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum HttpPollLogLevel {
    Debug,
    Warn,
}

/// Escalates HTTP HUD poll failures to `Warn` immediately on 401/403 auth errors
/// or after repeated consecutive failures (`>= 3`), keeping single transient blips at `Debug`.
pub fn classify_http_poll_log_level(
    is_auth_error: bool,
    consecutive_failures: u32,
) -> HttpPollLogLevel {
    if is_auth_error || consecutive_failures >= 3 {
        HttpPollLogLevel::Warn
    } else {
        HttpPollLogLevel::Debug
    }
}

/// Output waveform meter: publishes bars while playing and one zeroed frame on the
/// playing → idle edge, so the HUD does not stay on "Orion speaking" (Q4-13).
#[derive(Debug, Default)]
pub struct OutputMeter {
    was_playing: bool,
}

impl OutputMeter {
    /// One meter tick. Returns `true` if the store changed.
    pub fn tick(&mut self, audio_out: &AudioOutputEngine, store: &OrionHudStore) -> bool {
        let now = chrono::Utc::now().timestamp_millis() as f64 / 1000.0;
        let playing = audio_out.is_playing();
        let changed = if playing {
            let bars = audio_out.waveform_bars(48);
            store.push_output_bars_with_rms(&bars, Some(audio_out.current_rms()), now);
            true
        } else if self.was_playing {
            // Empty slice → `flush_visuals` in the store: bars and RMS back to zero.
            store.push_output_bars_with_rms(&[], Some(0.0), now);
            true
        } else {
            false
        };
        self.was_playing = playing;
        changed
    }
}

/// Logs at most one warning per [`WARN_INTERVAL`] and counts what it skipped.
#[derive(Debug, Default)]
struct RateLimitedWarn {
    last: Option<Instant>,
    suppressed: u64,
}

impl RateLimitedWarn {
    fn should_log(&mut self) -> Option<u64> {
        let now = Instant::now();
        match self.last {
            Some(t) if now.duration_since(t) < WARN_INTERVAL => {
                self.suppressed += 1;
                None
            }
            _ => {
                self.last = Some(now);
                Some(std::mem::take(&mut self.suppressed))
            }
        }
    }
}

/// Builds the OS action safety policy from desktop configuration (fail-closed by default).
pub fn os_action_policy(config: &DesktopConfig) -> ActionSafetyPolicy {
    let refs: Vec<&str> = config
        .allowed_write_processes
        .iter()
        .map(String::as_str)
        .collect();
    ActionSafetyPolicy::default().with_allowed_write_processes(&refs)
}

/// Builds the OS-action approval hub: dry-run by default, fail-closed policy.
/// Returns `(hub, is_live)` where `is_live` is true ONLY if non-mock, policy dry_run=false,
/// and the native OS executor initialized cleanly.
fn build_approval_hub(
    config: &DesktopConfig,
    store: &OrionHudStore,
    event_tx: &Sender<BridgeUiEvent>,
    is_mock: bool,
) -> (Arc<HudApprovalHub>, bool) {
    let policy = os_action_policy(config);
    let policy_dry_run = policy.dry_run;
    let (executor, native_active) = if is_mock {
        (OsActionExecutor::mock_with_policy(policy).0, false)
    } else {
        match OsActionExecutor::native(policy.clone()) {
            Ok(executor) => (executor, true),
            Err(e) => {
                warn!("Native OS action executor unavailable ({e}); HUD approvals use a mock");
                (OsActionExecutor::mock_with_policy(policy).0, false)
            }
        }
    };
    let mode = resolve_os_control_mode(policy_dry_run, is_mock, native_active);
    let hub = Arc::new(HudApprovalHub::new(
        Arc::new(executor),
        store.clone(),
        Some(event_tx.clone()),
    ));
    (hub, mode == OsControlMode::Live)
}

pub fn apply_os_decision(hub: &HudApprovalHub, token: &str, approve: bool) {
    if let Err(e) = hub.resolve(token, approve) {
        warn!("OS action decision not applied: {e}");
        if approve {
            let mut entry = ToolEventEntry::new(
                "os_action_approval",
                orion_protocol::serde_json::Value::Null,
                chrono::Utc::now().timestamp_millis() as f64 / 1000.0,
            );
            entry.id = format!("os-approval-failed-{}", token_fingerprint(token));
            entry.status = ToolExecutionStatus::Failed;
            entry.error_msg = Some(format!("Action confirmation expired or invalid: {e}"));
            let _ = hub.store().merge_tool_entries(vec![entry]);
            hub.notify();
        }
    }
}

fn to_input_mode(mode: ListeningMode) -> InListeningMode {
    match mode {
        ListeningMode::Continuous => InListeningMode::Continuous,
        ListeningMode::PushToTalk => InListeningMode::PushToTalk,
        ListeningMode::Muted => InListeningMode::Muted,
    }
}

fn now_unix_secs() -> f64 {
    chrono::Utc::now().timestamp_millis() as f64 / 1000.0
}

fn push_policy_audit_entry(
    store: &OrionHudStore,
    tool_name: &str,
    args: orion_protocol::serde_json::Value,
    status: ToolExecutionStatus,
    note: Option<String>,
) {
    let mut entry = ToolEventEntry::new(tool_name, args, now_unix_secs());
    entry.id = format!(
        "policy-{}-{}",
        tool_name,
        chrono::Utc::now().timestamp_micros()
    );
    entry.status = status;
    entry.error_msg = note;
    let _ = store.merge_tool_entries(vec![entry]);
}

fn apply_gpu_cap_update(
    cap_w: f32,
    gpu_cap_atomic: &AtomicU32,
    store: &OrionHudStore,
    event_tx: &Sender<BridgeUiEvent>,
) {
    if validate_gpu_psu_cap(cap_w).is_err() {
        return;
    }
    gpu_cap_atomic.store(cap_w.to_bits(), Ordering::Relaxed);
    let mut current = store.snapshot().telemetry;
    current.psu_safe_cap_w = cap_w;
    current.update_power_cap_alert();
    store.update_telemetry(current);
    let _ = event_tx.try_send(BridgeUiEvent::StateUpdated);
}

fn apply_allowed_processes_update(
    approvals: &HudApprovalHub,
    processes: Vec<String>,
    shared: &BridgeSharedState,
    store: &OrionHudStore,
    event_tx: &Sender<BridgeUiEvent>,
) {
    let mut normalized = Vec::new();
    for raw in processes {
        if let Ok(valid) = validate_process_name(&raw)
            && !normalized.contains(&valid)
        {
            normalized.push(valid);
        }
    }
    approvals
        .executor()
        .set_allowed_write_processes(normalized.clone());
    *shared.allowed_write_processes.lock() = normalized.clone();
    push_policy_audit_entry(
        store,
        "os_policy_allowlist",
        orion_protocol::serde_json::json!({ "allowed_write_processes": normalized }),
        ToolExecutionStatus::Success,
        None,
    );
    let _ = event_tx.try_send(BridgeUiEvent::StateUpdated);
}

fn apply_grant_process_lease(
    approvals: &HudApprovalHub,
    process: String,
    duration_secs: Option<u64>,
    uses: Option<u32>,
    store: &OrionHudStore,
    event_tx: &Sender<BridgeUiEvent>,
) {
    let Ok(valid) = validate_process_name(&process) else {
        warn!("Rejected invalid process name for lease: {process}");
        return;
    };
    let expires_at = duration_secs.map(|s| Instant::now() + Duration::from_secs(s));
    approvals
        .executor()
        .policy()
        .grant_lease(ProcessWriteLease {
            process_name: valid.clone(),
            expires_at,
            remaining_uses: uses,
        });
    push_policy_audit_entry(
        store,
        "os_policy_lease",
        orion_protocol::serde_json::json!({
            "process": valid,
            "duration_secs": duration_secs,
            "uses": uses,
        }),
        ToolExecutionStatus::Success,
        None,
    );
    let _ = event_tx.try_send(BridgeUiEvent::StateUpdated);
}

fn apply_emergency_os_lockdown(
    approvals: &HudApprovalHub,
    os_control_live: &AtomicBool,
    shared: &BridgeSharedState,
    store: &OrionHudStore,
    event_tx: &Sender<BridgeUiEvent>,
) {
    approvals.executor().policy().revoke_all_leases();
    approvals.executor().set_allowed_write_processes(Vec::new());
    approvals.executor().set_dry_run(true);
    os_control_live.store(false, Ordering::Relaxed);
    shared.allowed_write_processes.lock().clear();

    let mut tokens: Vec<String> = approvals
        .executor()
        .pending_confirmations()
        .into_iter()
        .map(|p| p.token_id)
        .collect();
    for p in store.snapshot().pending_actions {
        if !tokens.contains(&p.confirmation_token) {
            tokens.push(p.confirmation_token);
        }
    }
    for token in tokens {
        let _ = approvals.resolve(&token, false);
    }
    store.clear_pending_actions();
    push_policy_audit_entry(
        store,
        "os_emergency_lockdown",
        orion_protocol::serde_json::json!({ "dry_run": true, "leases_revoked": true }),
        ToolExecutionStatus::Blocked,
        Some("Emergency OS lockdown activated by operator".to_string()),
    );
    let _ = event_tx.try_send(BridgeUiEvent::StateUpdated);
}

struct TriProbeInput {
    store: OrionHudStore,
    event_tx: Sender<BridgeUiEvent>,
    api_url: String,
    auth_token: Option<String>,
    audio_in_ok: bool,
    audio_out_ok: bool,
    ws_rtt_ms: Option<u32>,
    is_mock: bool,
}

fn spawn_tri_system_probe(input: TriProbeInput) {
    tokio::spawn(async move {
        let (http_ok, http_rtt_ms) = if input.is_mock {
            (true, Some(12))
        } else {
            match HttpGatewayClient::new(&input.api_url, input.auth_token) {
                Ok(client) => {
                    let started = Instant::now();
                    match tokio::time::timeout(Duration::from_secs(2), client.fetch_desktop_hud())
                        .await
                    {
                        Ok(Ok(_)) => (true, Some(started.elapsed().as_millis() as u32)),
                        _ => (false, None),
                    }
                }
                Err(_) => (false, None),
            }
        };
        input.store.set_tri_system_health(TriSystemHealth {
            audio_in_ok: input.audio_in_ok,
            audio_out_ok: input.audio_out_ok,
            ws_rtt_ms: input.ws_rtt_ms,
            http_rtt_ms,
            http_ok,
        });
        let _ = input.event_tx.try_send(BridgeUiEvent::StateUpdated);
    });
}

#[allow(clippy::too_many_arguments)]
fn spawn_mic_forwarder(
    mut rx: AudioInReceiver,
    ws_send_handle: OrionWsClientHandle,
    audio_out: Arc<RwLock<AudioOutputEngine>>,
    speaker_available: Arc<AtomicBool>,
    store_mic: OrionHudStore,
    event_tx_mic: Sender<BridgeUiEvent>,
    loopback_until: Arc<Mutex<Option<Instant>>>,
    shared: Arc<BridgeSharedState>,
    mut cancel_mic: watch::Receiver<bool>,
) -> tokio::task::JoinHandle<()> {
    tokio::spawn(async move {
        let mut loopback_resampler = Resampler::new(16_000, 24_000, InterpolationMode::Linear).ok();
        loop {
            tokio::select! {
                _ = cancel_mic.changed() => {
                    break;
                }
                chunk = rx.recv() => {
                    match chunk {
                        Some((pcm_16k, bars)) => {
                            store_mic.push_mic_bars(&bars);
                            let in_loopback = {
                                let mut guard = loopback_until.lock();
                                match *guard {
                                    Some(until) if Instant::now() < until => true,
                                    Some(_) => {
                                        *guard = None;
                                        shared.loopback_active.store(false, Ordering::Release);
                                        false
                                    }
                                    None => false,
                                }
                            };
                            if !pcm_16k.is_empty() {
                                if in_loopback {
                                    // Suppress WS uplink during local loopback test and route to speaker.
                                    if speaker_available.load(Ordering::Relaxed)
                                        && let Some(resampler) = loopback_resampler.as_mut()
                                    {
                                        let mono_16k = bytes_le_to_f32(&pcm_16k);
                                        let mono_24k = resampler.process(&mono_16k);
                                        let pcm_24k = f32_to_pcm16_le_bytes(&mono_24k);
                                        let _ = audio_out.read().push_pcm24k(&pcm_24k);
                                    }
                                } else {
                                    let _ = ws_send_handle.try_send_audio(pcm_16k);
                                }
                            }
                            let _ = event_tx_mic.try_send(BridgeUiEvent::StateUpdated);
                        }
                        None => break,
                    }
                }
            }
        }
    })
}

/// Core asynchronous orchestrator executing all background loops with real hardware & network.
#[allow(clippy::too_many_arguments)]
async fn run_bridge_runtime(
    config: DesktopConfig,
    store: OrionHudStore,
    ptt_state: PttState,
    command_rx: Receiver<BridgeCommand>,
    event_tx: Sender<BridgeUiEvent>,
    mic_starter: MicCaptureStarter,
    os_control_live: Arc<AtomicBool>,
    shared: Arc<BridgeSharedState>,
) {
    info!("Starting OrionXn background bridge tasks...");

    let (shutdown_tx, shutdown_rx) = watch::channel(false);
    let (approvals, is_live) = build_approval_hub(&config, &store, &event_tx, false);
    os_control_live.store(is_live, Ordering::Relaxed);
    *shared.active_executor.lock() = Some(Arc::clone(approvals.executor()));

    let mic_gain_atomic = Arc::new(AtomicU32::new(
        config.mic_gain.clamp(0.0, MAX_MIC_GAIN).to_bits(),
    ));
    let echo_ducking_enabled = Arc::new(AtomicBool::new(config.echo_ducking));
    let gpu_cap_atomic = Arc::new(AtomicU32::new(config.gpu_psu_cap_w.to_bits()));
    let loopback_until: Arc<Mutex<Option<Instant>>> = Arc::new(Mutex::new(None));

    // 1. Initialize audio output engine
    let (audio_out_engine, speaker_ok_init) = match AudioOutputEngine::try_new(AudioOutputConfig {
        device_name: config.audio_output_device.clone(),
        initial_volume: config.speaker_volume.clamp(0.0, MAX_SPEAKER_VOLUME),
        ..Default::default()
    }) {
        Ok(engine) => (engine, true),
        Err(e) => {
            warn!("Audio output device unavailable ({e}); incoming speech will not be played");
            let unattached = AudioOutputEngine::new_unattached(24_000, 2);
            unattached.set_volume(config.speaker_volume.clamp(0.0, MAX_SPEAKER_VOLUME));
            (unattached, false)
        }
    };
    let audio_out = Arc::new(RwLock::new(audio_out_engine));
    let speaker_available = Arc::new(AtomicBool::new(speaker_ok_init));

    // 2. Initialize WebSocket client with enable_jitter: true
    let ws_config = OrionWsConfig {
        url: config.voice_gateway_url.clone(),
        auth_token: config.auth_token.clone(),
        enable_jitter: true,
        ..Default::default()
    };

    let ws_client = OrionWsClient::start(ws_config);
    // Subscribe before anything else so the first events are not lost (Q4-27).
    let mut ws_events_rx = ws_client.handle().subscribe_events();
    // `ws_handle` lives until this function returns: dropping the last handle cancels
    // the WS worker (FIX-2).
    let (ws_handle, mut ws_audio_rx, _ws_task) = ws_client.split();

    // 3. Initialize swappable microphone input capture (initial mode from the store, i.e. config)
    let mic_task: Arc<Mutex<Option<tokio::task::JoinHandle<()>>>> = Arc::new(Mutex::new(None));
    let open_and_swap_mic = {
        let mic_starter = Arc::clone(&mic_starter);
        let ptt_state = ptt_state.clone();
        let ws_handle = ws_handle.clone();
        let audio_out = Arc::clone(&audio_out);
        let speaker_available = Arc::clone(&speaker_available);
        let store = store.clone();
        let event_tx = event_tx.clone();
        let loopback_until = Arc::clone(&loopback_until);
        let shared = Arc::clone(&shared);
        let shutdown_rx = shutdown_rx.clone();
        let mic_gain_atomic = Arc::clone(&mic_gain_atomic);
        let echo_ducking_swap = Arc::clone(&echo_ducking_enabled);
        let mic_task = Arc::clone(&mic_task);

        Arc::new(move |device_name: Option<String>| -> bool {
            let initial_mode = to_input_mode(store.status_summary().listening_mode);
            let mic_config = MicCaptureConfig {
                device_name: device_name.clone(),
                chunk_duration_ms: 20,
                num_waveform_bars: 32,
                channel_capacity: 64,
                initial_mode,
                initial_ptt_active: ptt_state.is_active(),
                ptt_state: Some(ptt_state.clone()),
            };
            let starter = Arc::clone(&mic_starter);
            let opened = tokio::task::block_in_place(move || starter(mic_config));
            let Some((new_handle, rx)) = opened else {
                return false;
            };
            new_handle.set_gain(f32::from_bits(mic_gain_atomic.load(Ordering::Relaxed)));
            new_handle.set_listening_mode(initial_mode);
            new_handle.set_ptt_active(ptt_state.is_active());
            let duck_now = echo_ducking_swap.load(Ordering::Relaxed)
                && audio_out.read().is_playing()
                && !shared.loopback_active.load(Ordering::Acquire);
            new_handle.set_echo_ducking_active(duck_now);

            if let Some(old_task) = mic_task.lock().take() {
                old_task.abort();
            }
            let old_mic = shared.active_mic.lock().replace(new_handle);
            if let Some(old_mic) = old_mic {
                old_mic.pause();
            }
            *shared.active_input_device.lock() = device_name;

            let task = spawn_mic_forwarder(
                rx,
                ws_handle.clone(),
                Arc::clone(&audio_out),
                Arc::clone(&speaker_available),
                store.clone(),
                event_tx.clone(),
                Arc::clone(&loopback_until),
                Arc::clone(&shared),
                shutdown_rx.clone(),
            );
            *mic_task.lock() = Some(task);
            true
        })
    };

    let _ = open_and_swap_mic(config.audio_device.clone());

    // 4. Spawn WS incoming audio -> speaker playback loop
    let audio_out_clone = Arc::clone(&audio_out);
    let speaker_avail_audio = Arc::clone(&speaker_available);
    let event_tx_audio = event_tx.clone();
    let mut cancel_audio = shutdown_rx.clone();
    tokio::spawn(async move {
        let mut overflow_warn = RateLimitedWarn::default();
        loop {
            tokio::select! {
                _ = cancel_audio.changed() => {
                    break;
                }
                item = ws_audio_rx.recv() => {
                    match item {
                        // Without a speaker nothing consumes the ring: drop the frames
                        // instead of overflowing it forever (FIX-2).
                        Some(_) if !speaker_avail_audio.load(Ordering::Relaxed) => {}
                        Some(pcm_24k) => {
                            if let Err(e) = audio_out_clone.read().push_pcm24k(&pcm_24k)
                                && let Some(skipped) = overflow_warn.should_log()
                            {
                                match e {
                                    AudioOutError::BufferOverflow { written, dropped } => warn!(
                                        "Playback buffer overflow: {dropped} samples dropped, \
                                         {written} written ({skipped} similar warnings suppressed)"
                                    ),
                                    other => warn!(
                                        "Playback buffer error: {other} ({skipped} suppressed)"
                                    ),
                                }
                            }
                            let _ = event_tx_audio.try_send(BridgeUiEvent::StateUpdated);
                        }
                        None => break,
                    }
                }
            }
        }
    });

    // 5. Spawn WS incoming control events handler
    let audio_out_flush = Arc::clone(&audio_out);
    let store_events = store.clone();
    let event_tx_events = event_tx.clone();
    let mut cancel_events = shutdown_rx.clone();
    tokio::spawn(async move {
        loop {
            tokio::select! {
                _ = cancel_events.changed() => {
                    break;
                }
                res = ws_events_rx.recv() => {
                    match res {
                        Ok(event) => {
                            let guard = audio_out_flush.read();
                            process_server_event(event, &store_events, &guard, &event_tx_events);
                        }
                        Err(broadcast::error::RecvError::Lagged(skipped)) => {
                            warn!("WS control events lagged by {skipped} frames");
                        }
                        Err(broadcast::error::RecvError::Closed) => {
                            break;
                        }
                    }
                }
            }
        }
    });

    // 6. Spawn WS connection status & latency watcher (avoids redundant voice hot-reload on reconnect)
    let mut status_rx = ws_handle.subscribe_status();
    let ws_status = ws_handle.clone();
    let store_status = store.clone();
    let event_tx_status = event_tx.clone();
    let mut cancel_status = shutdown_rx.clone();
    let bridge_locale = config.locale;
    tokio::spawn(async move {
        let mut port_conflict_warn = PortConflictWarnTracker::default();
        let i18n = I18n::new(bridge_locale);
        let mut current_status = status_rx.borrow().clone();
        let mut voice_sync = VoiceSyncState::default();
        let mut last_latency_ms: Option<u32> = None;
        let mut latency_tick = tokio::time::interval(Duration::from_secs(2));
        latency_tick.set_missed_tick_behavior(tokio::time::MissedTickBehavior::Skip);
        loop {
            tokio::select! {
                _ = cancel_status.changed() => {
                    break;
                }
                _ = latency_tick.tick() => {
                    let next_latency =
                        resolve_live_latency_ms(&current_status, ws_status.latest_latency());
                    if next_latency != last_latency_ms {
                        store_status.set_latency_ms(next_latency);
                        last_latency_ms = next_latency;
                        let _ = event_tx_status.try_send(BridgeUiEvent::StateUpdated);
                    }
                }
                changed = status_rx.changed() => {
                    if changed.is_ok() {
                        let status = status_rx.borrow().clone();
                        let connected = status.is_connected();
                        if let Some(msg) = port_conflict_warn.on_status(&status, &i18n) {
                            warn!("{msg}");
                        }
                        current_status = status.clone();
                        store_status.set_connection(status);
                        let next_latency =
                            resolve_live_latency_ms(&current_status, ws_status.latest_latency());
                        if next_latency != last_latency_ms {
                            store_status.set_latency_ms(next_latency);
                            last_latency_ms = next_latency;
                        }
                        let desired_voice = store_status.status_summary().voice;
                        if let Some(voice) = voice_sync.on_status(connected, &desired_voice) {
                            if let Err(e) = ws_status
                                .try_send_command(VoiceClientCommand::Config { voice: voice.clone() })
                            {
                                debug!("Voice not re-applied on connect: {e}");
                            } else {
                                voice_sync.mark_synced(voice);
                            }
                        }
                        let _ = event_tx_status.try_send(BridgeUiEvent::StateUpdated);
                    } else {
                        break;
                    }
                }
            }
        }
    });

    // 7. Spawn USB/Bluetooth Audio Watchdog (200 ms cadence, auto-fallback to system default `None`, S19)
    let shared_watchdog = Arc::clone(&shared);
    let swap_mic_watchdog = Arc::clone(&open_and_swap_mic);
    let mic_task_watchdog = Arc::clone(&mic_task);
    let audio_out_watchdog = Arc::clone(&audio_out);
    let speaker_avail_watchdog = Arc::clone(&speaker_available);
    let event_tx_watchdog = event_tx.clone();
    let mut cancel_watchdog = shutdown_rx.clone();
    tokio::spawn(async move {
        let mut interval = tokio::time::interval(Duration::from_millis(200));
        interval.set_missed_tick_behavior(tokio::time::MissedTickBehavior::Skip);
        loop {
            tokio::select! {
                _ = cancel_watchdog.changed() => {
                    break;
                }
                _ = interval.tick() => {
                    let mic_errored = shared_watchdog
                        .active_mic
                        .lock()
                        .as_ref()
                        .is_some_and(|m| m.has_stream_error());
                    if mic_errored {
                        warn!("Microphone CPAL stream error detected; falling back to system default input");
                        if swap_mic_watchdog(None) {
                            shared_watchdog.push_info_notice(
                                "Audio input disconnected — switched to system default".to_string(),
                            );
                            let _ = event_tx_watchdog.try_send(BridgeUiEvent::StateUpdated);
                        } else {
                            if let Some(old_task) = mic_task_watchdog.lock().take() {
                                old_task.abort();
                            }
                            let broken_mic = shared_watchdog.active_mic.lock().take();
                            if let Some(mic) = broken_mic {
                                mic.pause();
                            }
                            *shared_watchdog.active_input_device.lock() = None;
                            shared_watchdog.push_info_notice(
                                "Audio input disconnected — no default microphone available"
                                    .to_string(),
                            );
                            let _ = event_tx_watchdog.try_send(BridgeUiEvent::StateUpdated);
                        }
                    }

                    let out_errored = audio_out_watchdog.read().has_stream_error();
                    if out_errored {
                        warn!("Audio output CPAL stream error detected; falling back to system default output");
                        let handles = audio_out_watchdog.read().rebind_handles();
                        let prepared_res = tokio::task::block_in_place(move || {
                            AudioOutputEngine::prepare_rebind(&handles, None)
                        });
                        let commit_res = match prepared_res {
                            Ok(prepared) => audio_out_watchdog.write().commit_rebind(prepared),
                            Err(e) => Err(e),
                        };
                        match commit_res {
                            Ok(_) => {
                                speaker_avail_watchdog.store(true, Ordering::Relaxed);
                                *shared_watchdog.active_output_device.lock() = None;
                                shared_watchdog.push_info_notice(
                                    "Audio output disconnected — switched to system default"
                                        .to_string(),
                                );
                                let _ = event_tx_watchdog.try_send(BridgeUiEvent::StateUpdated);
                            }
                            Err(e) => {
                                audio_out_watchdog.write().detach_errored_stream();
                                speaker_avail_watchdog.store(false, Ordering::Relaxed);
                                *shared_watchdog.active_output_device.lock() = None;
                                shared_watchdog.push_info_notice(
                                    "Audio output disconnected — no default output device available"
                                        .to_string(),
                                );
                                let _ = event_tx_watchdog.try_send(BridgeUiEvent::StateUpdated);
                                warn!("Audio output fallback failed: {e}");
                            }
                        }
                    }
                }
            }
        }
    });

    // 8. Spawn Output Waveform Telemetry Ticker (30 FPS) + Acoustic Echo Ducking sync (S21)
    let audio_out_meter = Arc::clone(&audio_out);
    let store_out = store.clone();
    let event_tx_meter = event_tx.clone();
    let shared_meter = Arc::clone(&shared);
    let echo_ducking_meter = Arc::clone(&echo_ducking_enabled);
    let mut cancel_meter = shutdown_rx.clone();
    tokio::spawn(async move {
        let mut interval = tokio::time::interval(Duration::from_millis(33));
        let mut meter = OutputMeter::default();
        let mut last_ducked = false;
        loop {
            tokio::select! {
                _ = cancel_meter.changed() => {
                    break;
                }
                _ = interval.tick() => {
                    let (changed, is_playing) = {
                        let guard = audio_out_meter.read();
                        (meter.tick(&guard, &store_out), guard.is_playing())
                    };
                    let should_duck = echo_ducking_meter.load(Ordering::Relaxed)
                        && is_playing
                        && !shared_meter.loopback_active.load(Ordering::Acquire);
                    if should_duck != last_ducked {
                        if let Some(mic) = shared_meter.active_mic.lock().as_ref() {
                            mic.set_echo_ducking_active(should_duck);
                        }
                        last_ducked = should_duck;
                    }
                    if changed {
                        let _ = event_tx_meter.try_send(BridgeUiEvent::StateUpdated);
                    }
                }
            }
        }
    });

    // 9. Spawn Local RTX 3080 Ti Telemetry Ticker (every 2s, dynamic configured safe cap).
    //    The local probe is authoritative; `local_ok` tells the HTTP poller to stay out.
    let local_ok = Arc::new(AtomicBool::new(false));
    let local_ok_hw = Arc::clone(&local_ok);
    let store_hw = store.clone();
    let event_tx_hw = event_tx.clone();
    let gpu_cap_hw = Arc::clone(&gpu_cap_atomic);
    let mut cancel_hw = shutdown_rx.clone();
    tokio::spawn(async move {
        let mut interval = tokio::time::interval(Duration::from_secs(2));
        loop {
            tokio::select! {
                _ = cancel_hw.changed() => {
                    break;
                }
                _ = interval.tick() => {
                    let cap_w = f32::from_bits(gpu_cap_hw.load(Ordering::Relaxed));
                    let res = tokio::task::spawn_blocking(move || {
                        collect_gpu_telemetry(Duration::from_millis(2000), cap_w)
                    })
                    .await;
                    match res {
                        Ok(Ok(telemetry)) => {
                            local_ok_hw.store(true, Ordering::Relaxed);
                            store_hw.update_telemetry(telemetry);
                            let _ = event_tx_hw.try_send(BridgeUiEvent::StateUpdated);
                        }
                        // Do not write a zeroed fallback: the HTTP sample (if any) stays.
                        _ => local_ok_hw.store(false, Ordering::Relaxed),
                    }
                }
            }
        }
    });

    // 10. Spawn HTTP HUD poller (`GET /api/desktop/hud`)
    let store_http = store.clone();
    let config_http = config.clone();
    let event_tx_http = event_tx.clone();
    let local_ok_http = Arc::clone(&local_ok);
    let gpu_cap_http = Arc::clone(&gpu_cap_atomic);
    let shared_http = Arc::clone(&shared);
    let mut cancel_http = shutdown_rx.clone();
    let http_client =
        match HttpGatewayClient::new(&config_http.api_url, config_http.auth_token.clone()) {
            Ok(c) => Some(Arc::new(c)),
            Err(e) => {
                warn!("HTTP Gateway client initialization error: {e}");
                None
            }
        };
    let http_client_poller = http_client.clone();
    tokio::spawn(async move {
        let Some(client) = http_client_poller else {
            return;
        };

        let poll_interval =
            Duration::from_millis(config_http.hud_poll_interval_ms.clamp(200, 10000));
        let mut interval = tokio::time::interval(poll_interval);
        let mut poll_warn = RateLimitedWarn::default();
        let mut auth_warn = RateLimitedWarn::default();
        let mut consecutive_failures: u32 = 0;
        loop {
            tokio::select! {
                _ = cancel_http.changed() => {
                    break;
                }
                _ = interval.tick() => {
                    match client.fetch_desktop_hud().await {
                        Ok(payload) => {
                            consecutive_failures = 0;
                            let local = local_ok_http.load(Ordering::Relaxed);
                            let cap_w = f32::from_bits(gpu_cap_http.load(Ordering::Relaxed));
                            for item in &payload.pending_approvals {
                                shared_http.record_remote_token(item.token_id.clone());
                            }
                            let filtered = shared_http
                                .suppression_cache
                                .prune_and_filter(payload.pending_approvals.clone());
                            let _new_tokens = store_http.sync_remote_approvals(filtered);
                            if apply_http_payload(&store_http, payload, local, cap_w) {
                                let _ = event_tx_http.try_send(BridgeUiEvent::StateUpdated);
                            }
                        }
                        Err(e) => {
                            consecutive_failures = consecutive_failures.saturating_add(1);
                            let is_auth = e.is_auth_error();
                            match classify_http_poll_log_level(is_auth, consecutive_failures) {
                                HttpPollLogLevel::Warn if is_auth => {
                                    if let Some(skipped) = auth_warn.should_log() {
                                        warn!("HUD poll authentication failed: {e} ({skipped} similar failures suppressed)");
                                    }
                                }
                                HttpPollLogLevel::Warn => {
                                    if let Some(skipped) = poll_warn.should_log() {
                                        warn!("HUD poll failed ({consecutive_failures} consecutive): {e} ({skipped} similar failures suppressed)");
                                    }
                                }
                                HttpPollLogLevel::Debug => {
                                    if let Some(skipped) = poll_warn.should_log() {
                                        debug!("HUD poll failed: {e} ({skipped} similar failures suppressed)");
                                    }
                                }
                            }
                        }
                    }
                }
            }
        }
    });

    // 11. Command Processing Loop (never awaits the network)
    let audio_out_cmd = Arc::clone(&audio_out);
    let store_cmd = store.clone();
    let event_tx_cmd = event_tx.clone();
    let http_client_cmd = http_client.clone();

    while let Ok(cmd) = command_rx.recv().await {
        match cmd {
            BridgeCommand::TogglePtt(active) => {
                ptt_state.set_active(active);
                if let Some(mic) = shared.active_mic.lock().as_ref() {
                    mic.set_ptt_active(active);
                }
                let _ = event_tx_cmd.try_send(BridgeUiEvent::StateUpdated);
            }
            BridgeCommand::SetListeningMode(mode) => {
                store_cmd.set_listening_mode(mode);
                if let Some(mic) = shared.active_mic.lock().as_ref() {
                    mic.set_listening_mode(to_input_mode(mode));
                }
                let _ = event_tx_cmd.try_send(BridgeUiEvent::StateUpdated);
            }
            BridgeCommand::TriggerInterrupt => {
                *loopback_until.lock() = None;
                shared.loopback_active.store(false, Ordering::Release);
                if let Some(mic) = shared.active_mic.lock().as_ref() {
                    mic.set_echo_ducking_active(false);
                }
                handle_trigger_interrupt(&ws_handle, &audio_out_cmd.read(), &store_cmd);
                let _ = event_tx_cmd.try_send(BridgeUiEvent::Interrupted);
                let _ = event_tx_cmd.try_send(BridgeUiEvent::StateUpdated);
            }
            BridgeCommand::ChangeVoice(voice) => {
                handle_change_voice(&ws_handle, &store_cmd, voice);
                let _ = event_tx_cmd.try_send(BridgeUiEvent::StateUpdated);
            }
            BridgeCommand::ConfirmOsAction { token, approve } => {
                let is_remote = if let Some(action) = store_cmd.resolve_pending_action(&token) {
                    matches!(action.origin, orion_state::ApprovalOrigin::RemoteHub { .. })
                } else {
                    shared.suppression_cache.is_suppressed(&token) || shared.is_known_remote(&token)
                };
                if is_remote {
                    shared.suppression_cache.insert(token.clone());
                    let store_bg = store_cmd.clone();
                    let event_tx_bg = event_tx_cmd.clone();
                    let token_bg = token.clone();
                    if let Some(client) = http_client_cmd.clone() {
                        tokio::spawn(async move {
                            match client.post_approval_decision(&token_bg, approve).await {
                                Ok(orion_protocol::ApprovalDecisionOutcome::Applied)
                                | Ok(orion_protocol::ApprovalDecisionOutcome::Conflict)
                                | Ok(orion_protocol::ApprovalDecisionOutcome::Expired)
                                | Ok(orion_protocol::ApprovalDecisionOutcome::NotFound) => {
                                    debug!(
                                        "Remote approval decision reconciled silently for token: {}",
                                        token_fingerprint(&token_bg)
                                    );
                                }
                                Err(e) => {
                                    warn!("Remote approval decision network/timeout failure: {e}");
                                    let mut entry = ToolEventEntry::new(
                                        "remote_approval_decision",
                                        orion_protocol::serde_json::Value::Null,
                                        chrono::Utc::now().timestamp_millis() as f64 / 1000.0,
                                    );
                                    entry.id = format!(
                                        "remote-approval-failed-{}",
                                        token_fingerprint(&token_bg)
                                    );
                                    entry.status = ToolExecutionStatus::Failed;
                                    entry.error_msg = Some(format!("Remote approval failed: {e}"));
                                    let _ = store_bg.merge_tool_entries(vec![entry]);
                                    let _ = event_tx_bg.try_send(BridgeUiEvent::StateUpdated);
                                }
                            }
                        });
                    }
                } else {
                    apply_os_decision(&approvals, &token, approve);
                }
            }
            BridgeCommand::AbortCodingJob(job_id) => {
                if let Some(client) = http_client_cmd.clone() {
                    tokio::spawn(async move {
                        match client.abort_coding_job(&job_id).await {
                            Ok(true) => {
                                info!("Coding job {job_id} abort requested successfully");
                            }
                            Ok(false) => {
                                debug!("Coding job {job_id} abort: job not found or completed");
                            }
                            Err(e) => {
                                warn!("Coding job {job_id} abort failed: {e}");
                            }
                        }
                    });
                }
            }
            BridgeCommand::SelectAudioInput(device_name) => {
                if !open_and_swap_mic(device_name) {
                    let _ = event_tx_cmd.try_send(BridgeUiEvent::Error(
                        "Failed to open selected microphone".into(),
                    ));
                }
                let _ = event_tx_cmd.try_send(BridgeUiEvent::StateUpdated);
            }
            BridgeCommand::SelectAudioOutput(device_name) => {
                let target = device_name.clone();
                let handles = audio_out_cmd.read().rebind_handles();
                let prepared_res = tokio::task::block_in_place(move || {
                    AudioOutputEngine::prepare_rebind(&handles, target)
                });
                let res = match prepared_res {
                    Ok(prepared) => audio_out_cmd.write().commit_rebind(prepared),
                    Err(e) => Err(e),
                };
                match res {
                    Ok(_) => {
                        speaker_available.store(true, Ordering::Relaxed);
                        *shared.active_output_device.lock() = device_name;
                    }
                    Err(e) => {
                        warn!("Audio output hot-swap failed: {e}");
                        let _ = event_tx_cmd.try_send(BridgeUiEvent::Error(format!(
                            "Audio output hot-swap failed: {e}"
                        )));
                    }
                }
                let _ = event_tx_cmd.try_send(BridgeUiEvent::StateUpdated);
            }
            BridgeCommand::SetMicGain(gain) => {
                if let Ok(clean) = validate_audio_level(gain, MAX_MIC_GAIN) {
                    mic_gain_atomic.store(clean.to_bits(), Ordering::Relaxed);
                    if let Some(mic) = shared.active_mic.lock().as_ref() {
                        mic.set_gain(clean);
                    }
                }
            }
            BridgeCommand::SetSpeakerVolume(volume) => {
                if let Ok(clean) = validate_audio_level(volume, MAX_SPEAKER_VOLUME) {
                    audio_out_cmd.read().set_volume(clean);
                }
            }
            BridgeCommand::SetEchoDucking(enabled) => {
                echo_ducking_enabled.store(enabled, Ordering::Relaxed);
                if !enabled && let Some(mic) = shared.active_mic.lock().as_ref() {
                    mic.set_echo_ducking_active(false);
                }
            }
            BridgeCommand::TestAudioOutputTone => {
                if let Err(e) = audio_out_cmd.read().play_test_tone() {
                    warn!("Test tone playback failed: {e}");
                }
                let _ = event_tx_cmd.try_send(BridgeUiEvent::StateUpdated);
            }
            BridgeCommand::StartMicLoopbackTest { duration_ms } => {
                let clamped = duration_ms.clamp(100, 5_000);
                *loopback_until.lock() = Some(Instant::now() + Duration::from_millis(clamped));
                shared.loopback_active.store(true, Ordering::Release);
                let _ = event_tx_cmd.try_send(BridgeUiEvent::StateUpdated);
            }
            BridgeCommand::UpdateGpuPsuCap(cap_w) => {
                apply_gpu_cap_update(cap_w, &gpu_cap_atomic, &store_cmd, &event_tx_cmd);
            }
            BridgeCommand::ResetPeakPowerSession => {
                store_cmd.reset_peak_power_session();
                let _ = event_tx_cmd.try_send(BridgeUiEvent::StateUpdated);
            }
            BridgeCommand::UpdateAllowedWriteProcesses(processes) => {
                apply_allowed_processes_update(
                    &approvals,
                    processes,
                    &shared,
                    &store_cmd,
                    &event_tx_cmd,
                );
            }
            BridgeCommand::GrantProcessLease {
                process,
                duration_secs,
                uses,
            } => {
                apply_grant_process_lease(
                    &approvals,
                    process,
                    duration_secs,
                    uses,
                    &store_cmd,
                    &event_tx_cmd,
                );
            }
            BridgeCommand::EmergencyOsLockdown => {
                apply_emergency_os_lockdown(
                    &approvals,
                    &os_control_live,
                    &shared,
                    &store_cmd,
                    &event_tx_cmd,
                );
            }
            BridgeCommand::RunTriSystemProbe => {
                let audio_in_ok = shared
                    .active_mic
                    .lock()
                    .as_ref()
                    .is_some_and(|m| !m.has_stream_error());
                let audio_out_ok = speaker_available.load(Ordering::Relaxed)
                    && !audio_out_cmd.read().has_stream_error();
                let ws_rtt_ms =
                    resolve_live_latency_ms(&ws_handle.status(), ws_handle.latest_latency());
                spawn_tri_system_probe(TriProbeInput {
                    store: store_cmd.clone(),
                    event_tx: event_tx_cmd.clone(),
                    api_url: config.api_url.clone(),
                    auth_token: config.auth_token.clone(),
                    audio_in_ok,
                    audio_out_ok,
                    ws_rtt_ms,
                    is_mock: false,
                });
            }
            BridgeCommand::ApplyOperatorLoadout(loadout) => {
                let mut temp = config.clone();
                loadout.apply_to(&mut temp);
                let mode = listening_mode_from_config(temp.mic_mode);
                store_cmd.set_listening_mode(mode);
                if let Some(mic) = shared.active_mic.lock().as_ref() {
                    mic.set_listening_mode(to_input_mode(mode));
                }
                apply_gpu_cap_update(
                    temp.gpu_psu_cap_w,
                    &gpu_cap_atomic,
                    &store_cmd,
                    &event_tx_cmd,
                );
            }
            BridgeCommand::Shutdown => {
                info!("Bridge received shutdown command.");
                let _ = shutdown_tx.send(true);
                ws_handle.shutdown();
                if let Some(task) = mic_task.lock().take() {
                    task.abort();
                }
                if let Some(mic) = shared.active_mic.lock().take() {
                    mic.pause();
                }
                break;
            }
        }
    }

    info!("Orion background bridge loop exited.");
}

/// Simulated bridge runtime for `--mock` mode, running without gateway or physical sensors.
async fn run_mock_bridge_runtime(
    config: DesktopConfig,
    store: OrionHudStore,
    ptt_state: PttState,
    command_rx: Receiver<BridgeCommand>,
    event_tx: Sender<BridgeUiEvent>,
    os_control_live: Arc<AtomicBool>,
    shared: Arc<BridgeSharedState>,
) {
    info!("Starting OrionXn MOCK bridge simulator...");

    let (shutdown_tx, shutdown_rx) = watch::channel(false);
    let mock_engine = AudioOutputEngine::new_mock(24_000, 2);
    mock_engine.set_volume(config.speaker_volume.clamp(0.0, MAX_SPEAKER_VOLUME));
    let audio_out = Arc::new(RwLock::new(mock_engine));
    let (approvals, _) = build_approval_hub(&config, &store, &event_tx, true);
    *shared.active_executor.lock() = Some(Arc::clone(approvals.executor()));
    let gpu_cap_atomic = Arc::new(AtomicU32::new(config.gpu_psu_cap_w.to_bits()));

    // Mark as Connected in mock mode (never fabricate latency in --mock)
    store.set_connection(ConnectionStatus::Connected);
    store.set_latency_ms(None);

    // Seed 5-minute simulated GPU history so sparkline and `Potencia · últimos 5 min` are visible immediately.
    let now_s = now_unix_secs();
    let mock_watts = [
        132.0f32, 145.0, 128.0, 158.0, 140.0, 178.0, 165.0, 198.0, 170.0, 186.0, 159.0, 181.0,
        204.0, 174.0, 189.0, 171.0,
    ];
    for (idx, &watts) in mock_watts.iter().enumerate() {
        let offset = (mock_watts.len() - 1 - idx) as f64 * 20.0;
        let sample = orion_protocol::GpuTelemetry {
            gpu_name: "NVIDIA GeForce RTX 3080 Ti (Simulated)".to_string(),
            temperature_c: 67,
            power_draw_w: watts,
            power_limit_w: 350.0,
            vram_used_mb: 4915,
            vram_total_mb: 12288,
            utilization_pct: 41,
            power_cap_alert: false,
            status: Some("nominal".to_string()),
            psu_safe_cap_w: config.gpu_psu_cap_w,
            source: orion_protocol::TelemetrySource::Local,
            timestamp: now_s - offset,
        };
        store.update_telemetry(sample);
    }

    // Initial mock mood (Focus / Modo ingeniero)
    store.update_mood(orion_protocol::MoodSnapshot {
        current_mood: orion_protocol::MoodType::Focus,
        emoji: "🧠".to_string(),
        energy: 0.85,
        patience: 0.90,
        sarcasm: 0.35,
        manual_override: false,
        updated_ts: now_s,
    });

    // Seed mock transcript lines for visual verification in `--mock` mode.
    store.push_transcription(
        "user",
        "OrionXn, copia el resumen del build y pégalo en el Bloc de notas.",
    );
    store.push_transcription(
        "orion",
        "Listo, tengo el resumen. Para pegarlo necesito tu aprobación: el Bloc de notas no está en la lista de escritura.",
    );
    store.push_transcription("user", "¿Cuánto está consumiendo la GPU?");
    store.push_transcription("orion", "171 W de 270. Estás holgado.");

    // Seed mock tool execution rows (newest-first display) for visual verification in `--mock`.
    let mock_tools = vec![
        {
            let mut e = ToolEventEntry::new(
                "os_send_hotkey",
                orion_protocol::serde_json::json!({"keys": "Ctrl+V", "target": "notepad.exe"}),
                now_s,
            );
            e.id = "mock_tool_5".to_string();
            e.status = ToolExecutionStatus::Pending;
            e
        },
        {
            let mut e = ToolEventEntry::new(
                "os_focus_window",
                orion_protocol::serde_json::json!({"title": "Sin título: Bloc de notas"}),
                now_s - 60.0,
            );
            e.id = "mock_tool_4".to_string();
            e.status = ToolExecutionStatus::Success;
            e.duration_ms = Some(41.0);
            e.result = Some(orion_protocol::serde_json::json!({"focused": true}));
            e
        },
        {
            let mut e = ToolEventEntry::new(
                "sirius_extract_page",
                orion_protocol::serde_json::json!({"url": "docs.rs/gpui/0.2.2"}),
                now_s - 120.0,
            );
            e.id = "mock_tool_3".to_string();
            e.status = ToolExecutionStatus::Success;
            e.duration_ms = Some(1200.0);
            e.result = Some(orion_protocol::serde_json::json!({"ok": true}));
            e
        },
        {
            let mut e = ToolEventEntry::new(
                "os_send_hotkey",
                orion_protocol::serde_json::json!({"keys": "Ctrl+C", "app": "KeePass.exe"}),
                now_s - 180.0,
            );
            e.id = "mock_tool_2".to_string();
            e.status = ToolExecutionStatus::Blocked;
            e.error_msg = Some("Blocked by fail-closed policy".to_string());
            e
        },
        {
            let mut e = ToolEventEntry::new(
                "gpu_telemetry_probe",
                orion_protocol::serde_json::json!({"cap_w": 270}),
                now_s - 240.0,
            );
            e.id = "mock_tool_1".to_string();
            e.status = ToolExecutionStatus::Success;
            e.duration_ms = Some(88.0);
            e.result = Some(orion_protocol::serde_json::json!({"power_w": 171}));
            e
        },
    ];
    store.merge_tool_entries(mock_tools);
    store.record_blocked_process("notepad.exe");

    // Seed an active mock pending approval card backed by a real HudApprovalHub token
    // so Approve / Deny in `--mock` resolves cleanly through the executor (real window title, zero fake PID).
    let mock_action = OsAction::InvokeElement {
        target: ElementTarget::Name("Pegar (Ctrl+V)".to_string()),
        window: Some(WindowTarget::Title("Sin título: Bloc de notas".to_string())),
    };
    let mock_token = approvals
        .executor()
        .request_confirmation(&mock_action)
        .unwrap_or_else(|_| {
            format!(
                "fake-mock-approval-{:x}",
                chrono::Utc::now().timestamp_millis()
            )
        });
    store.add_pending_action(
        orion_state::PendingOsAction::new(
            mock_token,
            orion_protocol::os::OsActionRequest::InvokeElement {
                automation_id_or_name: "Pegar (Ctrl+V)".to_string(),
                window: Some("Sin título: Bloc de notas".to_string()),
            },
            "Pegar en el Bloc de notas",
            now_s - 18.0,
        )
        .with_ttl_secs(approvals.timeout().as_secs_f64()),
    );

    // Seed initial expressive mirrored voice waveform bars:
    // quiet lead-in (left), active violet speech burst (center), quiet trailing dots (right).
    let init_bars: Vec<f32> = (0..48).map(|i| mock_speech_bar_level(i, 0.0)).collect();
    store.push_output_bars_with_rms(&init_bars, Some(0.62), now_s);
    let _ = event_tx.try_send(BridgeUiEvent::StateUpdated);

    // Mock ticker loop: updates telemetry, simulated waveform fluctuations
    let store_mock = store.clone();
    let event_tx_mock = event_tx.clone();
    let mut cancel_sim = shutdown_rx.clone();
    let gpu_cap_sim = Arc::clone(&gpu_cap_atomic);
    tokio::spawn(async move {
        let mut interval = tokio::time::interval(Duration::from_millis(500));
        let mut tick_counter: u64 = 0;
        loop {
            tokio::select! {
                _ = cancel_sim.changed() => {
                    break;
                }
                _ = interval.tick() => {
                    tick_counter = tick_counter.wrapping_add(1);
                    let gpu_cap = f32::from_bits(gpu_cap_sim.load(Ordering::Relaxed));

                    // Simulated subtle telemetry jitter around 171 W / 67 °C
                    let temp_offset = ((tick_counter % 3) as u32).saturating_sub(1);
                    let power_offset = ((tick_counter % 5) as f32) * 1.5;

                    let telemetry = orion_protocol::GpuTelemetry {
                        gpu_name: "NVIDIA GeForce RTX 3080 Ti (Simulated)".to_string(),
                        temperature_c: 67 + temp_offset,
                        power_draw_w: 168.0 + power_offset,
                        power_limit_w: 350.0,
                        vram_used_mb: 4915,
                        vram_total_mb: 12288,
                        utilization_pct: 40 + ((tick_counter % 6) as u32),
                        power_cap_alert: (168.0 + power_offset) >= gpu_cap,
                        status: Some("nominal".to_string()),
                        psu_safe_cap_w: gpu_cap,
                        source: orion_protocol::TelemetrySource::Local,
                        timestamp: now_unix_secs(),
                    };
                    store_mock.update_telemetry(telemetry);

                    // Simulated expressive speech waveform envelope
                    let phase = tick_counter as f32 * 0.45;
                    let bars: Vec<f32> = (0..48)
                        .map(|i| mock_speech_bar_level(i, phase))
                        .collect();
                    store_mock.push_output_bars_with_rms(&bars, Some(0.62), now_unix_secs());

                    let _ = event_tx_mock.try_send(BridgeUiEvent::StateUpdated);
                }
            }
        }
    });

    // Mock command processing loop
    let audio_out_mock = Arc::clone(&audio_out);
    let store_cmd = store.clone();
    let event_tx_cmd = event_tx.clone();

    while let Ok(cmd) = command_rx.recv().await {
        match cmd {
            BridgeCommand::TogglePtt(active) => {
                ptt_state.set_active(active);
                let _ = event_tx_cmd.try_send(BridgeUiEvent::StateUpdated);
            }
            BridgeCommand::SetListeningMode(mode) => {
                store_cmd.set_listening_mode(mode);
                let _ = event_tx_cmd.try_send(BridgeUiEvent::StateUpdated);
            }
            BridgeCommand::TriggerInterrupt => {
                shared.loopback_active.store(false, Ordering::Release);
                audio_out_mock.read().flush();
                store_cmd.clear_output_audio_visuals();
                let _ = event_tx_cmd.try_send(BridgeUiEvent::Interrupted);
                let _ = event_tx_cmd.try_send(BridgeUiEvent::StateUpdated);
            }
            BridgeCommand::ChangeVoice(voice) => {
                store_cmd.set_voice(voice);
                let _ = event_tx_cmd.try_send(BridgeUiEvent::StateUpdated);
            }
            BridgeCommand::ConfirmOsAction { token, approve } => {
                let is_remote = if let Some(action) = store_cmd.resolve_pending_action(&token) {
                    matches!(action.origin, orion_state::ApprovalOrigin::RemoteHub { .. })
                } else {
                    shared.suppression_cache.is_suppressed(&token) || shared.is_known_remote(&token)
                };
                if is_remote {
                    shared.suppression_cache.insert(token.clone());
                    debug!(
                        "Mock remote approval decision applied: token={}, approve={}",
                        token_fingerprint(&token),
                        approve
                    );
                } else {
                    apply_os_decision(&approvals, &token, approve);
                }
            }
            BridgeCommand::AbortCodingJob(job_id) => {
                debug!("Mock coding job abort: {job_id}");
            }
            BridgeCommand::SelectAudioInput(device) => {
                *shared.active_input_device.lock() = device;
                let _ = event_tx_cmd.try_send(BridgeUiEvent::StateUpdated);
            }
            BridgeCommand::SelectAudioOutput(device) => {
                let _ = audio_out_mock.write().rebind_device(device.clone());
                *shared.active_output_device.lock() = device;
                let _ = event_tx_cmd.try_send(BridgeUiEvent::StateUpdated);
            }
            BridgeCommand::SetMicGain(_) | BridgeCommand::SetEchoDucking(_) => {
                let _ = event_tx_cmd.try_send(BridgeUiEvent::StateUpdated);
            }
            BridgeCommand::SetSpeakerVolume(vol) => {
                if let Ok(clean) = validate_audio_level(vol, MAX_SPEAKER_VOLUME) {
                    audio_out_mock.read().set_volume(clean);
                }
            }
            BridgeCommand::TestAudioOutputTone => {
                let _ = audio_out_mock.read().play_test_tone();
                let _ = event_tx_cmd.try_send(BridgeUiEvent::StateUpdated);
            }
            BridgeCommand::StartMicLoopbackTest { duration_ms } => {
                let clamped = duration_ms.clamp(100, 5_000);
                shared.loopback_active.store(true, Ordering::Release);
                let shared_lb = Arc::clone(&shared);
                let event_tx_lb = event_tx_cmd.clone();
                tokio::spawn(async move {
                    tokio::time::sleep(Duration::from_millis(clamped)).await;
                    shared_lb.loopback_active.store(false, Ordering::Release);
                    let _ = event_tx_lb.try_send(BridgeUiEvent::StateUpdated);
                });
                let _ = event_tx_cmd.try_send(BridgeUiEvent::StateUpdated);
            }
            BridgeCommand::UpdateGpuPsuCap(cap_w) => {
                apply_gpu_cap_update(cap_w, &gpu_cap_atomic, &store_cmd, &event_tx_cmd);
            }
            BridgeCommand::ResetPeakPowerSession => {
                store_cmd.reset_peak_power_session();
                let _ = event_tx_cmd.try_send(BridgeUiEvent::StateUpdated);
            }
            BridgeCommand::UpdateAllowedWriteProcesses(processes) => {
                apply_allowed_processes_update(
                    &approvals,
                    processes,
                    &shared,
                    &store_cmd,
                    &event_tx_cmd,
                );
            }
            BridgeCommand::GrantProcessLease {
                process,
                duration_secs,
                uses,
            } => {
                apply_grant_process_lease(
                    &approvals,
                    process,
                    duration_secs,
                    uses,
                    &store_cmd,
                    &event_tx_cmd,
                );
            }
            BridgeCommand::EmergencyOsLockdown => {
                apply_emergency_os_lockdown(
                    &approvals,
                    &os_control_live,
                    &shared,
                    &store_cmd,
                    &event_tx_cmd,
                );
            }
            BridgeCommand::RunTriSystemProbe => {
                let audio_out_ok = !audio_out_mock.read().has_stream_error();
                spawn_tri_system_probe(TriProbeInput {
                    store: store_cmd.clone(),
                    event_tx: event_tx_cmd.clone(),
                    api_url: config.api_url.clone(),
                    auth_token: config.auth_token.clone(),
                    audio_in_ok: true,
                    audio_out_ok,
                    ws_rtt_ms: Some(8),
                    is_mock: true,
                });
            }
            BridgeCommand::ApplyOperatorLoadout(loadout) => {
                let mut temp = config.clone();
                loadout.apply_to(&mut temp);
                store_cmd.set_listening_mode(listening_mode_from_config(temp.mic_mode));
                apply_gpu_cap_update(
                    temp.gpu_psu_cap_w,
                    &gpu_cap_atomic,
                    &store_cmd,
                    &event_tx_cmd,
                );
            }
            BridgeCommand::Shutdown => {
                info!("Mock bridge received shutdown command.");
                let _ = shutdown_tx.send(true);
                break;
            }
        }
    }

    info!("OrionXn mock bridge loop exited.");
}

/// Computes a simulated speech bar amplitude in `[0.0, 1.0]` for `--mock` mode:
/// quiet lead-in (bars 0..10), expressive violet speech burst (10..42), quiet trailing dots (42..48).
fn mock_speech_bar_level(index: usize, phase: f32) -> f32 {
    if index < 10 {
        let ripple = ((index as f32 * 1.1 + phase * 0.4).sin().abs()) * 0.025;
        (0.012 + ripple).clamp(0.01, 0.038)
    } else if index >= 42 {
        0.015
    } else {
        let norm = (index as f32 - 26.0) / 11.5;
        let env = (-norm * norm).exp();
        let modl = 0.50 + 0.50 * ((index as f32 * 1.45 + phase).sin().abs());
        let secondary = 0.80 + 0.20 * ((index as f32 * 0.7 - phase * 0.6).cos());
        (env * modl * secondary * 0.96).clamp(0.05, 0.94)
    }
}
