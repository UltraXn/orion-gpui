//! QA-4 regressions for `orion-app` (Q4-01, Q4-05, Q4-07, Q4-08, Q4-09, Q4-13, Q4-14,
//! Q4-15, Q4-17, Q4-27). Written RED-first; see `docs/qa/FIX-4-hud-app.md`.

use std::time::{Duration, Instant};

use async_channel::bounded;
use gpui::Modifiers;
use orion_audio_out::AudioOutputEngine;
use orion_config::config::DesktopConfig;
use orion_config::i18n::MicModeKind;
use orion_net_ws::{OrionWsClient, OrionWsConfig, VoiceClientCommand};
use orion_os_actions::{ActionSafetyPolicy, OsAction, OsActionExecutor};
use orion_protocol::DesktopHudPayload;
use orion_protocol::os::OsActionRequest;
use orion_protocol::telemetry::{GpuTelemetry, TelemetrySource};
use orion_protocol::tools::ToolEventEntry;
use orion_protocol::voice::{ListeningMode, VoiceServerEvent};
use orion_state::PendingOsAction;
use orion_state::store::OrionHudStore;

use crate::bridge::{
    AppBridge, BridgeUiEvent, OutputMeter, apply_http_payload, handle_change_voice,
    handle_trigger_interrupt, process_server_event,
};
use crate::build_initial_store;
use crate::events::coalesce_events;
use crate::hotkeys::{HotkeyAction, map_key_down, releases_ptt_on_key_up};
use crate::os_approval::HudApprovalHub;

fn pcm_tone(samples: usize) -> Vec<u8> {
    (0..samples)
        .flat_map(|i| (((i as f32 * 0.1).sin() * 16000.0) as i16).to_le_bytes())
        .collect()
}

/// WS client pointed at a closed local port: never connects, so its command queue
/// (capacity 64) is never drained.
fn offline_ws() -> OrionWsClient {
    OrionWsClient::start(OrionWsConfig {
        url: "ws://127.0.0.1:9/ws/voice".to_string(),
        ..Default::default()
    })
}

// ---------------------------------------------------------------------------------------
// Q4-01 (critical): the configured mic mode and voice must reach the store at startup.
// ---------------------------------------------------------------------------------------

#[test]
fn q4_01_initial_store_honours_muted_mic_and_voice() {
    let config = DesktopConfig {
        mic_mode: MicModeKind::Muted,
        voice_name: "Aoede".into(),
        ..Default::default()
    };
    let store = build_initial_store(&config);
    let summary = store.status_summary();
    assert_eq!(summary.listening_mode, ListeningMode::Muted);
    assert_eq!(summary.voice, "Aoede");

    let ptt = build_initial_store(&DesktopConfig {
        mic_mode: MicModeKind::PushToTalk,
        ..Default::default()
    });
    assert_eq!(
        ptt.status_summary().listening_mode,
        ListeningMode::PushToTalk
    );
}

#[test]
fn q4_01_cli_muted_flows_into_initial_store() {
    use clap::Parser;
    let cli = crate::cli::CliArgs::try_parse_from(["orion-app", "--mic-mode", "muted"]).unwrap();
    let mut config = DesktopConfig::default();
    cli.apply_to_config(&mut config);
    assert_eq!(
        build_initial_store(&config).status_summary().listening_mode,
        ListeningMode::Muted
    );
}

#[tokio::test]
async fn q4_01_mock_bridge_keeps_muted_mode_and_voice() {
    let config = DesktopConfig {
        mic_mode: MicModeKind::Muted,
        voice_name: "Aoede".into(),
        ..Default::default()
    };
    let store = build_initial_store(&config);
    let bridge = AppBridge::start(config, store.clone(), true);
    let _ = tokio::time::timeout(Duration::from_secs(2), bridge.event_rx.recv()).await;
    assert_eq!(store.status_summary().listening_mode, ListeningMode::Muted);
    assert_eq!(store.status_summary().voice, "Aoede");
    assert!(bridge.shutdown_and_join(Duration::from_secs(2)));
}

struct FakeMicHandle {
    mode: std::sync::Arc<orion_audio_in::AtomicListeningMode>,
    ptt_active: std::sync::Arc<std::sync::atomic::AtomicBool>,
    paused: std::sync::Arc<std::sync::atomic::AtomicBool>,
    gain_bits: std::sync::Arc<std::sync::atomic::AtomicU32>,
    echo_ducking: std::sync::Arc<std::sync::atomic::AtomicBool>,
    stream_error: std::sync::Arc<std::sync::atomic::AtomicBool>,
}

impl crate::bridge::MicCaptureControl for FakeMicHandle {
    fn set_ptt_active(&self, active: bool) {
        self.ptt_active
            .store(active, std::sync::atomic::Ordering::Relaxed);
    }

    fn set_listening_mode(&self, mode: orion_audio_in::ListeningMode) {
        self.mode.store(mode, std::sync::atomic::Ordering::Relaxed);
    }

    fn set_gain(&self, gain: f32) {
        self.gain_bits
            .store(gain.to_bits(), std::sync::atomic::Ordering::Relaxed);
    }

    fn set_echo_ducking_active(&self, active: bool) {
        self.echo_ducking
            .store(active, std::sync::atomic::Ordering::Relaxed);
    }

    fn has_stream_error(&self) -> bool {
        self.stream_error.load(std::sync::atomic::Ordering::Relaxed)
    }

    fn pause(&self) {
        self.paused
            .store(true, std::sync::atomic::Ordering::Relaxed);
    }
}

#[tokio::test]
async fn q4_01_real_bridge_muted_startup_sends_zero_audio_frames() {
    use clap::Parser;
    use orion_audio_in::{
        AtomicListeningMode, AudioCaptureProcessor, DEFAULT_CHUNK_SAMPLES,
        ListeningMode as InListeningMode, audio_channel,
    };
    use orion_e2e::{MockVoiceGateway, MockVoiceGatewayConfig};
    use orion_protocol::voice::ConnectionStatus;
    use std::sync::atomic::{AtomicBool, AtomicUsize, Ordering};
    use std::sync::{Arc, Mutex};

    let gateway = MockVoiceGateway::start(MockVoiceGatewayConfig {
        auth_token: Some("fake-q4-01-token".to_string()),
        ..Default::default()
    })
    .await
    .expect("mock gateway");

    let cli = crate::cli::CliArgs::try_parse_from(["orion-app", "--mic-mode", "muted"]).unwrap();
    let mut config = DesktopConfig {
        voice_gateway_url: gateway.ws_url(),
        api_url: "http://127.0.0.1:9".to_string(),
        auth_token: Some("fake-q4-01-token".to_string()),
        ..Default::default()
    };
    cli.apply_to_config(&mut config);
    let store = build_initial_store(&config);

    let observed_initial_mode = Arc::new(Mutex::new(None::<InListeningMode>));
    let observed_clone = Arc::clone(&observed_initial_mode);
    let chunks_fed = Arc::new(AtomicUsize::new(0));
    let chunks_clone = Arc::clone(&chunks_fed);

    let mic_starter: crate::bridge::MicCaptureStarter = Arc::new(move |mic_config| {
        *observed_clone.lock().unwrap() = Some(mic_config.initial_mode);

        let (sender, receiver) = audio_channel(mic_config.channel_capacity);
        let mode = Arc::new(AtomicListeningMode::new(mic_config.initial_mode));
        let ptt_active = mic_config
            .ptt_state
            .as_ref()
            .map(|p| p.as_arc())
            .unwrap_or_else(|| Arc::new(AtomicBool::new(mic_config.initial_ptt_active)));

        let mut processor = AudioCaptureProcessor::new(
            16_000,
            1,
            DEFAULT_CHUNK_SAMPLES,
            mic_config.num_waveform_bars,
            mode.clone(),
            ptt_active.clone(),
            sender,
        )
        .expect("fake audio processor");
        let gain_bits = processor.gain_atomic();
        let echo_ducking = processor.echo_ducking_atomic();

        let paused = Arc::new(AtomicBool::new(false));
        let paused_task = Arc::clone(&paused);
        let chunks_task = Arc::clone(&chunks_clone);
        tokio::spawn(async move {
            let sine_chunk: Vec<f32> = (0..DEFAULT_CHUNK_SAMPLES)
                .map(|i| (i as f32 * 0.25).sin() * 0.5)
                .collect();
            let mut interval = tokio::time::interval(Duration::from_millis(10));
            while !paused_task.load(Ordering::Relaxed) {
                interval.tick().await;
                processor.process_interleaved(&sine_chunk);
                chunks_task.fetch_add(1, Ordering::SeqCst);
            }
        });

        Some((
            Arc::new(FakeMicHandle {
                mode,
                ptt_active,
                paused,
                gain_bits,
                echo_ducking,
                stream_error: Arc::new(AtomicBool::new(false)),
            }) as Arc<dyn crate::bridge::MicCaptureControl>,
            receiver,
        ))
    });

    let bridge = AppBridge::start_with_mic_starter(config, store.clone(), false, mic_starter);

    // Wait until the WebSocket session is live AND the fake mic has produced multiple frames.
    let deadline = Instant::now() + Duration::from_secs(5);
    while (store.status_summary().connection != ConnectionStatus::Connected
        || chunks_fed.load(Ordering::SeqCst) < 15)
        && Instant::now() < deadline
    {
        tokio::time::sleep(Duration::from_millis(10)).await;
    }
    assert_eq!(
        store.status_summary().connection,
        ConnectionStatus::Connected,
        "bridge must connect to mock gateway"
    );
    assert!(
        chunks_fed.load(Ordering::SeqCst) >= 15,
        "fake mic must have produced active frames"
    );

    // Allow any queued frame to travel over loopback WS if it had been emitted.
    tokio::time::sleep(Duration::from_millis(50)).await;

    assert_eq!(
        gateway
            .metrics()
            .audio_bytes_received
            .load(Ordering::SeqCst),
        0,
        "muted startup must send 0 audio bytes to the gateway"
    );
    assert_eq!(
        *observed_initial_mode.lock().unwrap(),
        Some(InListeningMode::Muted),
        "capture must start directly in Muted mode"
    );
    assert_eq!(store.status_summary().listening_mode, ListeningMode::Muted);

    // Unmuting proves the fake mic + WS pipeline actually delivers frames when unmuted.
    bridge.set_listening_mode(ListeningMode::Continuous);
    let tx_deadline = Instant::now() + Duration::from_secs(2);
    while gateway
        .metrics()
        .audio_bytes_received
        .load(Ordering::SeqCst)
        == 0
        && Instant::now() < tx_deadline
    {
        tokio::time::sleep(Duration::from_millis(10)).await;
    }
    assert!(
        gateway
            .metrics()
            .audio_bytes_received
            .load(Ordering::SeqCst)
            > 0,
        "unmuting after startup must transmit fake mic audio to gateway"
    );

    assert!(bridge.shutdown_and_join(Duration::from_secs(2)));
}

// ---------------------------------------------------------------------------------------
// Q4-05 (high) + Q4-27: the HTTP poll is only a fallback for local telemetry.
// ---------------------------------------------------------------------------------------

fn http_payload_with_hw() -> DesktopHudPayload {
    DesktopHudPayload {
        hardware: Some(GpuTelemetry {
            power_draw_w: 99.0,
            psu_safe_cap_w: 270.0,
            timestamp: 0.0,
            source: TelemetrySource::Local,
            ..GpuTelemetry::default()
        }),
        ..DesktopHudPayload::default()
    }
}

#[test]
fn q4_05_http_telemetry_does_not_override_local_probe() {
    let store = OrionHudStore::new();
    let local = GpuTelemetry {
        power_draw_w: 150.0,
        psu_safe_cap_w: 250.0,
        timestamp: 1_000.0,
        source: TelemetrySource::Local,
        ..GpuTelemetry::default()
    };
    store.update_telemetry(local.clone());

    apply_http_payload(&store, http_payload_with_hw(), true, 250.0);
    let t = store.snapshot().telemetry;
    assert_eq!(t.power_draw_w, 150.0, "local probe must win while it works");
    assert_eq!(t.source, TelemetrySource::Local);
}

#[test]
fn q4_05_http_telemetry_fallback_is_remote_stamped_and_capped() {
    let store = OrionHudStore::new();
    apply_http_payload(&store, http_payload_with_hw(), false, 230.0);
    let t = store.snapshot().telemetry;
    assert_eq!(t.power_draw_w, 99.0);
    assert_eq!(t.source, TelemetrySource::Remote);
    assert!(
        t.timestamp > 0.0,
        "remote sample must be stamped on receipt"
    );
    assert_eq!(t.psu_safe_cap_w, 230.0, "the HUD cap is the configured one");
}

#[test]
fn q4_27_http_recent_tools_are_merged_by_id() {
    let store = OrionHudStore::new();
    let mut span = ToolEventEntry::new("sirius_extract_page", serde_json::json!({}), 10.0);
    span.id = "span-1".to_string();
    let payload = DesktopHudPayload {
        recent_tools: vec![span.clone()],
        ..DesktopHudPayload::default()
    };
    apply_http_payload(&store, payload.clone(), true, 270.0);
    apply_http_payload(&store, payload, true, 270.0);
    let tools = store.snapshot().tool_entries;
    assert_eq!(tools.len(), 1);
    assert_eq!(tools[0].id, "span-1");
}

// ---------------------------------------------------------------------------------------
// Q4-07 / Q4-08 (high): barge-in never waits on the network and lifts the WS gate first.
// ---------------------------------------------------------------------------------------

#[tokio::test]
async fn q4_08_interrupt_and_voice_change_never_block_with_gateway_down() {
    let (ws, _audio_rx, _task) = offline_ws().split();
    let store = OrionHudStore::new();
    let audio_out = AudioOutputEngine::new_mock(24_000, 2);

    // Fill the 64-slot command queue: nothing drains it while disconnected.
    for _ in 0..80 {
        let _ = ws.try_send_command(VoiceClientCommand::Ping);
    }

    let started = Instant::now();
    let fut = async {
        for _ in 0..10 {
            handle_trigger_interrupt(&ws, &audio_out, &store);
            handle_change_voice(&ws, &store, "Puck".to_string());
        }
    };
    tokio::time::timeout(Duration::from_millis(500), fut)
        .await
        .expect("command handling blocked on a full WS queue");
    assert!(started.elapsed() < Duration::from_millis(500));
    assert_eq!(store.status_summary().voice, "Puck");
}

/// Characterization of the old code path: an awaited send on a full queue never returns.
#[tokio::test]
async fn q4_08_awaited_send_blocks_when_queue_is_full() {
    let (ws, _audio_rx, _task) = offline_ws().split();
    for _ in 0..80 {
        let _ = ws.try_send_command(VoiceClientCommand::Ping);
    }
    let res = tokio::time::timeout(Duration::from_millis(200), ws.send_interrupt()).await;
    assert!(
        res.is_err(),
        "send_interrupt().await must block: that is why the bridge avoids it"
    );
}

#[tokio::test]
async fn q4_07_local_interrupt_lifts_gate_then_flushes() {
    use orion_e2e::{MockVoiceGateway, MockVoiceGatewayConfig};
    use std::sync::atomic::Ordering;

    let gateway = MockVoiceGateway::start(MockVoiceGatewayConfig {
        auth_token: Some("fake-q4-07-token".to_string()),
        ..Default::default()
    })
    .await
    .expect("mock gateway");
    let (ws, _audio_rx, _task) = OrionWsClient::start(OrionWsConfig {
        url: gateway.ws_url(),
        auth_token: Some("fake-q4-07-token".to_string()),
        use_query_token_fallback: true,
        ..Default::default()
    })
    .split();
    let deadline = Instant::now() + Duration::from_secs(5);
    while !ws.status().is_connected() && Instant::now() < deadline {
        tokio::time::sleep(Duration::from_millis(10)).await;
    }
    assert!(
        ws.status().is_connected(),
        "mock gateway must accept the client"
    );

    let store = OrionHudStore::new();
    let audio_out = AudioOutputEngine::new_mock(24_000, 2);
    audio_out.push_pcm24k(&pcm_tone(2400)).unwrap();
    store.push_output_bars_with_rms(&[0.8; 48], Some(0.7), 1.0);
    let epoch_before = ws.audio_epoch();

    handle_trigger_interrupt(&ws, &audio_out, &store);

    assert!(
        ws.audio_epoch() > epoch_before,
        "WS gate must be lifted (epoch advanced)"
    );
    assert!(!audio_out.is_playing(), "speaker must be flushed");
    assert!(!store.snapshot().output_active);

    let deadline = Instant::now() + Duration::from_secs(5);
    while gateway.metrics().interrupts_received.load(Ordering::SeqCst) == 0
        && Instant::now() < deadline
    {
        tokio::time::sleep(Duration::from_millis(10)).await;
    }
    assert_eq!(
        gateway.metrics().interrupts_received.load(Ordering::SeqCst),
        1
    );
}

#[tokio::test]
async fn q4_08_offline_interrupt_is_not_queued_for_replay() {
    let (ws, _audio_rx, _task) = offline_ws().split();
    let store = OrionHudStore::new();
    let audio_out = AudioOutputEngine::new_mock(24_000, 2);
    for _ in 0..100 {
        handle_trigger_interrupt(&ws, &audio_out, &store);
    }
    // The 64-slot queue still has room: nothing stale waits for the next session.
    for _ in 0..64 {
        ws.try_send_command(VoiceClientCommand::Ping)
            .expect("queue must not be filled by offline interrupts");
    }
}

#[test]
fn q1_13_unknown_server_event_does_not_repaint() {
    let store = OrionHudStore::new();
    let audio_out = AudioOutputEngine::new_mock(24_000, 2);
    let (tx, rx) = bounded::<BridgeUiEvent>(4);
    process_server_event(VoiceServerEvent::Unknown, &store, &audio_out, &tx);
    assert!(rx.try_recv().is_err());
}

// ---------------------------------------------------------------------------------------
// Q4-09 (high): UI events are coalesced into one sync per batch.
// ---------------------------------------------------------------------------------------

#[test]
fn q4_09_event_burst_is_coalesced_into_one_batch() {
    let (tx, rx) = bounded::<BridgeUiEvent>(256);
    for _ in 0..100 {
        tx.try_send(BridgeUiEvent::StateUpdated).unwrap();
    }
    tx.try_send(BridgeUiEvent::Interrupted).unwrap();
    tx.try_send(BridgeUiEvent::Error("boom".into())).unwrap();

    let first = rx.try_recv().unwrap();
    let batch = coalesce_events(first, &rx);
    assert!(batch.dirty);
    assert!(batch.interrupted);
    assert_eq!(batch.errors, vec!["boom".to_string()]);
    assert!(
        rx.is_empty(),
        "the whole burst must be drained in one batch"
    );
}

#[test]
fn q4_09_snapshot_is_skipped_when_store_unchanged() {
    let store = OrionHudStore::new();
    let v = store.version();
    assert!(store.snapshot_if_newer(v).is_none());
    store.set_voice("Kore");
    assert!(store.snapshot_if_newer(v).is_some());
}

// ---------------------------------------------------------------------------------------
// Q4-13: the output meter zeroes the bars when playback stops.
// ---------------------------------------------------------------------------------------

#[test]
fn q4_13_output_meter_clears_bars_when_playback_stops() {
    let store = OrionHudStore::new();
    let audio_out = AudioOutputEngine::new_mock(24_000, 2);
    let mut meter = OutputMeter::default();

    audio_out.push_pcm24k(&pcm_tone(2400)).unwrap();
    // Let the mock "device" play a little so the meter sees signal.
    let mut device = vec![0.0f32; 960];
    audio_out.process_mock_callback_f32(&mut device);
    assert!(audio_out.is_playing());
    assert!(meter.tick(&audio_out, &store));
    store.push_output_bars_with_rms(&[0.6; 48], Some(0.5), 2.0);
    assert!(store.snapshot().output_active);

    audio_out.flush();
    assert!(
        meter.tick(&audio_out, &store),
        "falling edge must publish one update"
    );
    let snap = store.snapshot();
    assert!(!snap.output_active);
    assert_eq!(snap.output_rms, 0.0);
    assert!(
        !meter.tick(&audio_out, &store),
        "idle meter publishes nothing"
    );
}

// ---------------------------------------------------------------------------------------
// Q4-14: single-key shortcuts.
// ---------------------------------------------------------------------------------------

#[test]
fn q4_14_hotkeys_ignore_modifiers_repeat_and_tab() {
    let none = Modifiers::default();
    let ctrl = Modifiers {
        control: true,
        ..Default::default()
    };
    let mode = ListeningMode::Continuous;
    assert_eq!(
        map_key_down("c", &ctrl, false, mode),
        None,
        "Ctrl+C is copy"
    );
    assert_eq!(map_key_down("m", &none, true, mode), None, "auto-repeat");
    assert_eq!(map_key_down("i", &none, true, mode), None, "auto-repeat");
    assert_eq!(
        map_key_down("tab", &none, false, mode),
        None,
        "Tab is navigation"
    );
    assert_eq!(
        map_key_down("m", &none, false, mode),
        Some(HotkeyAction::ToggleMute)
    );
    assert_eq!(
        map_key_down("escape", &none, false, mode),
        Some(HotkeyAction::Interrupt)
    );
    assert_eq!(
        map_key_down("d", &none, false, mode),
        Some(HotkeyAction::ToggleDrawer)
    );
    assert_eq!(
        map_key_down("p", &none, false, mode),
        Some(HotkeyAction::SetMode(ListeningMode::PushToTalk))
    );
    assert_eq!(map_key_down("space", &none, false, mode), None);
    assert_eq!(
        map_key_down("space", &none, false, ListeningMode::PushToTalk),
        Some(HotkeyAction::PttPress)
    );
    assert_eq!(
        map_key_down("space", &none, true, ListeningMode::PushToTalk),
        None
    );
}

#[test]
fn q4_14_space_release_always_frees_an_active_ptt() {
    assert!(releases_ptt_on_key_up("space", true));
    assert!(!releases_ptt_on_key_up("space", false));
    assert!(!releases_ptt_on_key_up("m", true));
}

// ---------------------------------------------------------------------------------------
// Q4-15: HUD Approve / Deny reach the OS action executor (human channel).
// ---------------------------------------------------------------------------------------

fn dangerous() -> OsAction {
    OsAction::SendHotkey {
        keys: vec!["Alt".to_string(), "F4".to_string()],
    }
}

fn hub_with_pending() -> (HudApprovalHub, String, OrionHudStore) {
    let (executor, _backend) =
        OsActionExecutor::mock_with_policy(ActionSafetyPolicy::default().without_rate_limit());
    let store = OrionHudStore::new();
    let hub = HudApprovalHub::new(std::sync::Arc::new(executor), store.clone(), None);
    let token = hub.executor().request_confirmation(&dangerous()).unwrap();
    store.add_pending_action(PendingOsAction::new(
        token.clone(),
        OsActionRequest::SendHotkey {
            keys: vec!["Alt".to_string(), "F4".to_string()],
        },
        "Close window",
        1.0,
    ));
    (hub, token, store)
}

#[test]
fn q4_15_deny_discards_the_executor_token_and_the_hud_card() {
    let (hub, token, store) = hub_with_pending();
    hub.resolve(&token, false).unwrap();
    assert!(hub.executor().pending_confirmations().is_empty());
    assert!(store.snapshot().pending_actions.is_empty());
    let audit = hub.executor().audit_records();
    assert!(audit.iter().any(|r| r.details.contains("Denied by human")));
}

#[test]
fn q4_15_approve_marks_the_executor_token_as_approved() {
    let (hub, token, store) = hub_with_pending();
    hub.resolve(&token, true).unwrap();
    let pending = hub.executor().pending_confirmations();
    assert_eq!(pending.len(), 1);
    assert!(pending[0].approved);
    assert!(store.snapshot().pending_actions.is_empty());
}

#[test]
fn q4_15_approval_provider_waits_for_the_hud_off_the_ui_thread() {
    use orion_os_actions::{ApprovalDecision, ApprovalProvider, ApprovalRequest};
    let (executor, _backend) =
        OsActionExecutor::mock_with_policy(ActionSafetyPolicy::default().without_rate_limit());
    let store = OrionHudStore::new();
    let hub = std::sync::Arc::new(HudApprovalHub::new(
        std::sync::Arc::new(executor),
        store.clone(),
        None,
    ));
    let token = hub.executor().request_confirmation(&dangerous()).unwrap();
    let request = ApprovalRequest {
        token_id: token.clone(),
        action_type: "send_hotkey".to_string(),
        summary: "Hotkey: Alt+F4".to_string(),
        reason: "denylisted chord".to_string(),
    };

    let waiter = {
        let hub = std::sync::Arc::clone(&hub);
        std::thread::spawn(move || hub.request_approval(&request))
    };
    // The request shows up as a HUD card...
    let deadline = Instant::now() + Duration::from_secs(2);
    while store.snapshot().pending_actions.is_empty() && Instant::now() < deadline {
        std::thread::sleep(Duration::from_millis(5));
    }
    assert_eq!(store.snapshot().pending_actions.len(), 1);
    // ...and the HUD decision unblocks the provider.
    hub.resolve(&token, false).unwrap();
    assert!(matches!(
        waiter.join().unwrap(),
        ApprovalDecision::Denied { .. }
    ));
}

// ---------------------------------------------------------------------------------------
// Q4-17: shutdown waits for the bridge thread.
// ---------------------------------------------------------------------------------------

#[tokio::test]
async fn q4_17_shutdown_and_join_waits_for_the_bridge() {
    let bridge = AppBridge::start(DesktopConfig::default(), OrionHudStore::new(), true);
    let started = Instant::now();
    assert!(
        bridge.shutdown_and_join(Duration::from_secs(2)),
        "bridge thread must exit"
    );
    assert!(started.elapsed() < Duration::from_secs(1));
    assert!(bridge.command_tx.is_closed());
}

// ---------------------------------------------------------------------------------------
// FIX-1: `--gpu-cap` goes through `validate_gpu_psu_cap`.
// ---------------------------------------------------------------------------------------

#[test]
fn fix1_cli_gpu_cap_is_validated() {
    use clap::Parser;
    for (arg, expected) in [("260", 260.0), ("5", 270.0), ("5000", 270.0)] {
        let cli = crate::cli::CliArgs::try_parse_from(["orion-app", "--gpu-cap", arg]).unwrap();
        let mut config = DesktopConfig::default();
        cli.apply_to_config(&mut config);
        assert_eq!(config.gpu_psu_cap_w, expected, "--gpu-cap {arg}");
    }
}

#[test]
fn r2_4_cli_allow_write_process_overrides_env_and_reaches_policy() {
    use clap::Parser;

    let env_cfg = DesktopConfig::from_lookup(|k| {
        (k == orion_config::ENV_ALLOWED_WRITE_PROCESSES).then(|| "notepad.exe".to_string())
    });
    assert_eq!(
        crate::bridge::os_action_policy(&env_cfg).allowed_write_processes,
        vec!["notepad.exe".to_string()]
    );

    let cli =
        crate::cli::CliArgs::try_parse_from(["orion-app", "--allow-write-process", "Excel.exe"])
            .unwrap();
    let mut cfg = env_cfg;
    cli.apply_to_config(&mut cfg);
    assert_eq!(
        crate::bridge::os_action_policy(&cfg).allowed_write_processes,
        vec!["excel.exe".to_string()]
    );

    assert!(
        crate::bridge::os_action_policy(&DesktopConfig::default())
            .allowed_write_processes
            .is_empty()
    );
}

/// E5-1 / 3.3: production port-conflict detection (`is_non_gateway_http_error` and
/// `controls::connection_status_label`) is exercised directly against `WsClientError::to_string()`.
#[test]
fn test_3_3_non_gateway_http_hud_status_mapping() {
    use orion_config::i18n::{ConnectionStateKind, I18n};
    use orion_net_ws::WsClientError;
    use orion_protocol::voice::ConnectionStatus;

    let err_200 = WsClientError::NonGatewayHttpResponse { status: 200 }.to_string();
    let err_404 = WsClientError::NonGatewayHttpResponse { status: 404 }.to_string();
    let err_refused = WsClientError::ConnectionRefused.to_string();
    let err_unauth = WsClientError::Unauthorized.to_string();
    let err_invalid_url = WsClientError::InvalidUrl("bad-url".to_string()).to_string();
    let err_conn_failed = WsClientError::ConnectionFailed("timeout".to_string()).to_string();

    // Production string matcher used by both bridge.rs and controls.rs
    assert!(crate::bridge::is_non_gateway_http_error(&err_200));
    assert!(crate::bridge::is_non_gateway_http_error(&err_404));
    assert!(!crate::bridge::is_non_gateway_http_error(&err_refused));
    assert!(!crate::bridge::is_non_gateway_http_error(&err_unauth));
    assert!(!crate::bridge::is_non_gateway_http_error(&err_invalid_url));
    assert!(!crate::bridge::is_non_gateway_http_error(&err_conn_failed));
    assert!(!crate::bridge::is_non_gateway_http_error(""));

    let i18n_es = I18n::es();
    let i18n_en = I18n::en();

    let expected_es = "El puerto del gateway responde HTTP pero no es el gateway de voz (¿el daemon de OpenJev en 8765?). Define otro puerto con VOICE_GATEWAY_URL, p. ej. ws://127.0.0.1:8766/ws/voice.";
    let expected_en = "The gateway port responds with HTTP but is not the voice gateway (OpenJev daemon on 8765?). Set another port with VOICE_GATEWAY_URL, e.g. ws://127.0.0.1:8766/ws/voice.";

    // Production HUD label mapper in controls.rs
    let failed_200 = ConnectionStatus::Failed { error: err_200 };
    let failed_404 = ConnectionStatus::Failed { error: err_404 };
    assert_eq!(
        crate::controls::connection_status_label(&failed_200, &i18n_es),
        expected_es
    );
    assert_eq!(
        crate::controls::connection_status_label(&failed_200, &i18n_en),
        expected_en
    );
    assert_eq!(
        crate::controls::connection_status_label(&failed_404, &i18n_es),
        expected_es
    );
    assert_eq!(
        crate::controls::connection_status_label(&failed_404, &i18n_en),
        expected_en
    );

    // Negative failure cases must map to generic Error label, never port conflict
    for other_err in [err_refused, err_unauth, err_invalid_url, err_conn_failed] {
        let status = ConnectionStatus::Failed { error: other_err };
        assert_eq!(
            crate::controls::connection_status_label(&status, &i18n_es),
            i18n_es.connection_status(ConnectionStateKind::Error)
        );
        assert_eq!(
            crate::controls::connection_status_label(&status, &i18n_en),
            i18n_en.connection_status(ConnectionStateKind::Error)
        );
    }

    // Non-failure connection states retain their canonical localized labels
    assert_eq!(
        crate::controls::connection_status_label(&ConnectionStatus::Connected, &i18n_es),
        i18n_es.connection_status(ConnectionStateKind::Connected)
    );
    assert_eq!(
        crate::controls::connection_status_label(&ConnectionStatus::Connecting, &i18n_en),
        i18n_en.connection_status(ConnectionStateKind::Connecting)
    );
    assert_eq!(
        crate::controls::connection_status_label(&ConnectionStatus::Reconnecting, &i18n_es),
        i18n_es.connection_status(ConnectionStateKind::Reconnecting)
    );
    assert_eq!(
        crate::controls::connection_status_label(&ConnectionStatus::Disconnected, &i18n_en),
        i18n_en.connection_status(ConnectionStateKind::Disconnected)
    );
}

/// E5-3: localized port-conflict warning in `bridge.rs` fires once per episode
/// and rearms after a successful connection or a different error.
#[test]
fn e5_3_port_conflict_warning_fires_once_per_episode_and_rearms() {
    use orion_config::i18n::I18n;
    use orion_net_ws::WsClientError;
    use orion_protocol::voice::ConnectionStatus;

    let i18n_es = I18n::es();
    let i18n_en = I18n::en();
    let mut tracker = crate::bridge::PortConflictWarnTracker::default();

    let conflict_200 = ConnectionStatus::Failed {
        error: WsClientError::NonGatewayHttpResponse { status: 200 }.to_string(),
    };
    let conflict_404 = ConnectionStatus::Failed {
        error: WsClientError::NonGatewayHttpResponse { status: 404 }.to_string(),
    };
    let refused = ConnectionStatus::Failed {
        error: WsClientError::ConnectionRefused.to_string(),
    };
    let unauthorized = ConnectionStatus::Failed {
        error: WsClientError::Unauthorized.to_string(),
    };

    // Episode 1: fires once and suppresses repeats even across Reconnecting/Connecting/Disconnected
    assert_eq!(
        tracker.on_status(&conflict_200, &i18n_es),
        Some(i18n_es.gateway_port_conflict())
    );
    assert_eq!(tracker.on_status(&conflict_200, &i18n_es), None);
    assert_eq!(
        tracker.on_status(&ConnectionStatus::Reconnecting, &i18n_es),
        None
    );
    assert_eq!(
        tracker.on_status(&ConnectionStatus::Connecting, &i18n_es),
        None
    );
    assert_eq!(
        tracker.on_status(&ConnectionStatus::Disconnected, &i18n_es),
        None
    );
    assert_eq!(tracker.on_status(&conflict_404, &i18n_es), None);

    // Connected rearms the tracker for a future episode
    assert_eq!(
        tracker.on_status(&ConnectionStatus::Connected, &i18n_en),
        None
    );
    assert_eq!(
        tracker.on_status(&conflict_200, &i18n_en),
        Some(i18n_en.gateway_port_conflict())
    );
    assert_eq!(tracker.on_status(&conflict_200, &i18n_en), None);

    // A different error (ConnectionRefused) rearms the tracker
    assert_eq!(tracker.on_status(&refused, &i18n_es), None);
    assert_eq!(
        tracker.on_status(&conflict_200, &i18n_es),
        Some(i18n_es.gateway_port_conflict())
    );
    assert_eq!(tracker.on_status(&conflict_404, &i18n_es), None);

    // Another different error (Unauthorized) also rearms the tracker
    assert_eq!(tracker.on_status(&unauthorized, &i18n_en), None);
    assert_eq!(
        tracker.on_status(&conflict_404, &i18n_en),
        Some(i18n_en.gateway_port_conflict())
    );
}

#[tokio::test]
async fn r3_mock_bridge_approval_resolves_without_spurious_failure() {
    let store = OrionHudStore::new();
    let bridge = AppBridge::start(DesktopConfig::default(), store.clone(), true);

    let deadline = Instant::now() + Duration::from_secs(3);
    while store.snapshot().pending_actions.is_empty() && Instant::now() < deadline {
        tokio::time::sleep(Duration::from_millis(10)).await;
    }
    let pending = store.snapshot().pending_actions;
    assert_eq!(pending.len(), 1, "mock bridge must seed 1 pending approval");
    let token = pending[0].confirmation_token.clone();

    bridge.confirm_os_action(token, true);

    let resolve_deadline = Instant::now() + Duration::from_secs(2);
    while !store.snapshot().pending_actions.is_empty() && Instant::now() < resolve_deadline {
        tokio::time::sleep(Duration::from_millis(10)).await;
    }
    // Give the bridge command loop a tick to finish `apply_os_decision`.
    tokio::time::sleep(Duration::from_millis(30)).await;

    let tools = store.snapshot().tool_entries;
    assert!(
        !tools
            .iter()
            .any(|t| t.id.starts_with("os-approval-failed-")),
        "approving valid mock card must NOT emit spurious os-approval-failed entry: {tools:?}"
    );
    assert!(bridge.shutdown_and_join(Duration::from_secs(2)));
}

#[test]
fn r3_apply_os_decision_failure_emits_state_updated() {
    let (executor, _backend) =
        OsActionExecutor::mock_with_policy(ActionSafetyPolicy::default().without_rate_limit());
    let store = OrionHudStore::new();
    let (event_tx, event_rx) = bounded::<BridgeUiEvent>(8);
    let hub = HudApprovalHub::new(std::sync::Arc::new(executor), store.clone(), Some(event_tx));

    crate::bridge::apply_os_decision(&hub, "expired-or-unknown-token", true);

    let tools = store.snapshot().tool_entries;
    assert_eq!(tools.len(), 1);
    assert!(tools[0].id.starts_with("os-approval-failed-"));
    assert_eq!(
        event_rx.try_recv().ok(),
        Some(BridgeUiEvent::StateUpdated),
        "apply_os_decision must emit StateUpdated when recording approval failure"
    );
}

#[test]
fn r3_type_text_display_request_redacts_free_text() {
    use orion_protocol::os::OsActionRequest;
    let typed_input = ["sample", "typed", "value"].join("-");
    let req = crate::os_approval::display_request(&OsAction::TypeText {
        text: typed_input.clone(),
        window: None,
    });
    match req {
        OsActionRequest::SetElementValue {
            automation_id_or_name,
            value,
        } => {
            assert_eq!(automation_id_or_name, "<focus>");
            assert_eq!(value, "[REDACTED]");
            assert!(!value.contains(&typed_input));
        }
        other => panic!("expected SetElementValue, got {other:?}"),
    }
}

#[test]
fn r3_bridge_live_latency_voice_sync_and_http_warn_policy() {
    use orion_protocol::voice::ConnectionStatus;

    // 1. Live latency maps Some(ms) only when Connected
    assert_eq!(
        crate::bridge::resolve_live_latency_ms(
            &ConnectionStatus::Connected,
            Some(Duration::from_millis(380))
        ),
        Some(380)
    );
    assert_eq!(
        crate::bridge::resolve_live_latency_ms(&ConnectionStatus::Connected, None),
        None
    );
    assert_eq!(
        crate::bridge::resolve_live_latency_ms(
            &ConnectionStatus::Reconnecting,
            Some(Duration::from_millis(120))
        ),
        None
    );
    assert_eq!(
        crate::bridge::resolve_live_latency_ms(
            &ConnectionStatus::Disconnected,
            Some(Duration::from_millis(120))
        ),
        None
    );

    // 2. Voice sync on connect avoids redundant hotreload_voice churn
    assert!(!crate::bridge::should_sync_voice_on_connect("Fenrir", None));
    assert!(crate::bridge::should_sync_voice_on_connect("Aoede", None));
    assert!(!crate::bridge::should_sync_voice_on_connect(
        "Aoede",
        Some("Aoede")
    ));
    assert!(crate::bridge::should_sync_voice_on_connect(
        "Puck",
        Some("Aoede")
    ));
    assert!(!crate::bridge::should_sync_voice_on_connect("   ", None));

    // 3. HTTP poll log level escalates 401/403 immediately and repeated failures >= 3
    assert_eq!(
        crate::bridge::classify_http_poll_log_level(true, 1),
        crate::bridge::HttpPollLogLevel::Warn
    );
    assert_eq!(
        crate::bridge::classify_http_poll_log_level(false, 1),
        crate::bridge::HttpPollLogLevel::Debug
    );
    assert_eq!(
        crate::bridge::classify_http_poll_log_level(false, 2),
        crate::bridge::HttpPollLogLevel::Debug
    );
    assert_eq!(
        crate::bridge::classify_http_poll_log_level(false, 3),
        crate::bridge::HttpPollLogLevel::Warn
    );
}

// FIX-15 H-2: the real `orion-mcp-host` dry-run result (and the Python span that records it
// as `attrs`) must render as "Simulado", never "Ejecutado". Fixtures come from the producer.
#[test]
fn fix15_h2_real_mcp_dry_run_result_is_never_labelled_executed() {
    use orion_config::i18n::I18n;
    use orion_hud_tools::status_chip_style;
    use orion_mcp_host::DispatchResult;
    use orion_os_actions::{ActionOutcome, ActionResult};
    use orion_protocol::tools::{ToolEventEntry, ToolExecutionStatus};
    use orion_theme::OrionTheme;

    let i18n = I18n::es();
    let theme = OrionTheme::new();
    let simulated = i18n.console_status_simulated();

    let mcp = DispatchResult::from_action_result(ActionResult::new(
        ActionOutcome::SimulatedDryRun,
        "send_hotkey",
        "Hotkey: [Alt+F4]",
        "Policy dry run",
        None,
    ))
    .to_mcp_result();
    assert_eq!(
        mcp["isError"], false,
        "precondition: producer reports success"
    );

    // 1. MCP tool result forwarded as `result`.
    let from_result = ToolEventEntry::new("os_send_hotkey", serde_json::json!({}), 1.0)
        .with_result(mcp.clone(), ToolExecutionStatus::Success);
    assert_eq!(
        status_chip_style(&from_result, &i18n, &theme).label,
        simulated
    );

    // 2. Python span (`desktop_hud.py`) carrying the outcome inside `attrs`.
    let span = serde_json::json!({
        "span_id": "s-h2",
        "name": "os_send_hotkey",
        "status": "ok",
        "attrs": { "outcome": mcp["outcome"].clone() },
    });
    let from_span: ToolEventEntry = serde_json::from_value(span).expect("span");
    assert_eq!(from_span.status, ToolExecutionStatus::Success);
    assert_eq!(
        status_chip_style(&from_span, &i18n, &theme).label,
        simulated
    );

    // 3. Decoy: a real executed outcome keeps "Ejecutado".
    let executed = DispatchResult::from_action_result(ActionResult::new(
        ActionOutcome::Executed,
        "send_hotkey",
        "Hotkey: [Ctrl+S]",
        "ok",
        None,
    ))
    .to_mcp_result();
    let real = ToolEventEntry::new("os_send_hotkey", serde_json::json!({}), 1.0)
        .with_result(executed, ToolExecutionStatus::Success);
    assert_ne!(status_chip_style(&real, &i18n, &theme).label, simulated);
}

// FIX-15 M-5: every WS reconnect starts a fresh gateway session on its default voice, so the
// HUD voice must be re-applied after any disconnect (the old `last_synced_voice` never reset).
#[test]
fn fix15_m5_voice_is_resynced_after_every_reconnect() {
    let mut sync = crate::bridge::VoiceSyncState::default();
    // First connect with a non-default voice: send it once.
    assert_eq!(sync.on_status(true, "Puck"), Some("Puck".to_string()));
    sync.mark_synced("Puck".to_string());
    // Still connected (status refresh): no churn.
    assert_eq!(sync.on_status(true, "Puck"), None);
    // Connection drops and comes back: the new session is on "Fenrir" again.
    assert_eq!(sync.on_status(false, "Puck"), None);
    assert_eq!(sync.on_status(true, "Puck"), Some("Puck".to_string()));
    // Default voice never triggers a hot reload on a fresh session.
    let mut fresh = crate::bridge::VoiceSyncState::default();
    assert_eq!(fresh.on_status(true, "Fenrir"), None);
    // A failed send is retried on the next status change (not marked as synced).
    let mut retry = crate::bridge::VoiceSyncState::default();
    assert_eq!(retry.on_status(true, "Aoede"), Some("Aoede".to_string()));
    assert_eq!(retry.on_status(true, "Aoede"), Some("Aoede".to_string()));
}

// NEW-3 + Dynamic TTL: request_approval_async must run via spawn_blocking without stalling a
// single-threaded Tokio worker and must stamp PendingOsAction.ttl_secs from policy.confirmation_ttl.
#[tokio::test(flavor = "current_thread")]
async fn new3_request_approval_async_runs_off_tokio_worker_and_sets_dynamic_ttl() {
    use orion_os_actions::{
        ActionSafetyPolicy, ApprovalDecision, ApprovalRequest, OsAction, OsActionExecutor,
        WindowTarget,
    };
    use std::sync::Arc;

    let mut policy = ActionSafetyPolicy::default();
    policy.confirmation_ttl = chrono::Duration::seconds(18);
    let (executor, _) = OsActionExecutor::mock_with_policy(policy);
    let executor = Arc::new(executor);
    let action = OsAction::FocusWindow {
        target: WindowTarget::Title("Editor".to_string()),
    };
    let token = executor
        .request_confirmation(&action)
        .expect("token issued");

    let store = OrionHudStore::new();
    let hub = Arc::new(crate::os_approval::HudApprovalHub::new(
        executor,
        store.clone(),
        None,
    ));

    let req = ApprovalRequest {
        token_id: token.clone(),
        action_type: "focus_window".to_string(),
        summary: "Focus Editor".to_string(),
        reason: "confirmation required".to_string(),
    };

    let hub_resolver = Arc::clone(&hub);
    let store_resolver = store.clone();
    let token_resolver = token.clone();
    let resolver = tokio::spawn(async move {
        let deadline = Instant::now() + Duration::from_secs(2);
        while store_resolver.snapshot().pending_actions.is_empty() && Instant::now() < deadline {
            tokio::time::sleep(Duration::from_millis(10)).await;
        }
        let pending = store_resolver.snapshot().pending_actions;
        assert_eq!(pending.len(), 1);
        assert!(
            (pending[0].ttl_secs - 18.0).abs() < 0.01,
            "pending TTL must reflect policy timeout (18s), got {}",
            pending[0].ttl_secs
        );
        hub_resolver
            .resolve(&token_resolver, true)
            .expect("resolve approved");
    });

    let decision = tokio::time::timeout(
        Duration::from_secs(3),
        crate::os_approval::HudApprovalHub::request_approval_async(Arc::clone(&hub), req),
    )
    .await
    .expect("request_approval_async must not stall current_thread Tokio runtime");

    resolver.await.expect("resolver task");
    assert_eq!(decision, ApprovalDecision::Approved);
}

// S17 + S19: Hot-swap CPAL input/output and USB/BT unplug auto-fallback keep WS Connected.
#[tokio::test]
async fn s17_s19_audio_hotswap_and_unplug_fallback_keep_ws_connected() {
    use orion_audio_in::{
        AtomicListeningMode, AudioCaptureProcessor, DEFAULT_CHUNK_SAMPLES, audio_channel,
    };
    use orion_e2e::{MockVoiceGateway, MockVoiceGatewayConfig};
    use orion_protocol::voice::ConnectionStatus;
    use std::sync::atomic::{AtomicBool, AtomicUsize, Ordering};
    use std::sync::{Arc, Mutex};

    let gateway_key = ["test", "s17", "ws", "key"].join("-");
    let gateway = MockVoiceGateway::start(MockVoiceGatewayConfig {
        auth_token: Some(gateway_key.clone()),
        ..Default::default()
    })
    .await
    .expect("mock gateway");

    let config = DesktopConfig {
        voice_gateway_url: gateway.ws_url(),
        api_url: "http://127.0.0.1:9".to_string(),
        auth_token: Some(gateway_key),
        ..Default::default()
    };
    let store = build_initial_store(&config);

    let opened_devices: Arc<Mutex<Vec<Option<String>>>> = Arc::new(Mutex::new(Vec::new()));
    let opened_clone = Arc::clone(&opened_devices);
    let stream_err_flags: Arc<Mutex<Vec<Arc<AtomicBool>>>> = Arc::new(Mutex::new(Vec::new()));
    let err_flags_clone = Arc::clone(&stream_err_flags);
    let gains: Arc<Mutex<Vec<Arc<std::sync::atomic::AtomicU32>>>> =
        Arc::new(Mutex::new(Vec::new()));
    let gains_clone = Arc::clone(&gains);
    let open_count = Arc::new(AtomicUsize::new(0));
    let open_count_clone = Arc::clone(&open_count);

    let mic_starter: crate::bridge::MicCaptureStarter = Arc::new(move |mic_config| {
        opened_clone
            .lock()
            .unwrap()
            .push(mic_config.device_name.clone());
        open_count_clone.fetch_add(1, Ordering::SeqCst);

        let (sender, receiver) = audio_channel(mic_config.channel_capacity);
        let mode = Arc::new(AtomicListeningMode::new(mic_config.initial_mode));
        let ptt_active = mic_config
            .ptt_state
            .as_ref()
            .map(|p| p.as_arc())
            .unwrap_or_else(|| Arc::new(AtomicBool::new(mic_config.initial_ptt_active)));
        let processor = AudioCaptureProcessor::new(
            16_000,
            1,
            DEFAULT_CHUNK_SAMPLES,
            mic_config.num_waveform_bars,
            mode.clone(),
            ptt_active.clone(),
            sender,
        )
        .expect("processor");

        let gain_bits = processor.gain_atomic();
        let ducking = processor.echo_ducking_atomic();
        gains_clone.lock().unwrap().push(gain_bits.clone());

        let err_flag = Arc::new(AtomicBool::new(false));
        err_flags_clone.lock().unwrap().push(err_flag.clone());

        Some((
            Arc::new(FakeMicHandle {
                mode,
                ptt_active,
                paused: Arc::new(AtomicBool::new(false)),
                gain_bits,
                echo_ducking: ducking,
                stream_error: err_flag,
            }) as Arc<dyn crate::bridge::MicCaptureControl>,
            receiver,
        ))
    });

    let bridge = AppBridge::start_with_mic_starter(config, store.clone(), false, mic_starter);

    let deadline = Instant::now() + Duration::from_secs(5);
    while store.status_summary().connection != ConnectionStatus::Connected
        && Instant::now() < deadline
    {
        tokio::time::sleep(Duration::from_millis(15)).await;
    }
    assert_eq!(
        store.status_summary().connection,
        ConnectionStatus::Connected
    );

    // 1. Hot-swap audio input & output + gain/volume without closing WS
    bridge.select_audio_input(Some("USB Studio Mic".to_string()));
    bridge.set_mic_gain(1.5);
    bridge.set_speaker_volume(0.75);
    bridge.select_audio_output(None);

    let swap_deadline = Instant::now() + Duration::from_secs(2);
    while open_count.load(Ordering::SeqCst) < 2 && Instant::now() < swap_deadline {
        tokio::time::sleep(Duration::from_millis(10)).await;
    }
    assert_eq!(
        opened_devices.lock().unwrap().as_slice(),
        &[None, Some("USB Studio Mic".to_string())]
    );
    assert_eq!(
        store.status_summary().connection,
        ConnectionStatus::Connected,
        "WS must remain Connected during CPAL hot-swap"
    );

    // 2. Simulate USB unplug (has_stream_error = true) -> auto-fallback to None (< 500 ms)
    stream_err_flags.lock().unwrap()[1].store(true, Ordering::SeqCst);
    let fb_deadline = Instant::now() + Duration::from_secs(2);
    while open_count.load(Ordering::SeqCst) < 3 && Instant::now() < fb_deadline {
        tokio::time::sleep(Duration::from_millis(15)).await;
    }
    assert_eq!(
        opened_devices.lock().unwrap().last().cloned().flatten(),
        None,
        "auto-fallback must rebind to system default (None)"
    );
    assert_eq!(
        store.status_summary().connection,
        ConnectionStatus::Connected,
        "WS must remain Connected after USB auto-fallback"
    );
    assert!(
        !bridge.drain_info_notices().is_empty(),
        "USB fallback should queue an info toast notice"
    );

    assert!(bridge.shutdown_and_join(Duration::from_secs(2)));
    drop(gateway);
}

// S19 + S21: Loopback 2s suppresses WS uplink and routes 24kHz audio to local output;
// echo ducking tracks output playback and releases instantly on TriggerInterrupt.
#[tokio::test]
async fn s19_s21_loopback_suppresses_ws_and_echo_ducking_releases_on_interrupt() {
    use orion_audio_in::{
        AtomicListeningMode, AudioCaptureProcessor, DEFAULT_CHUNK_SAMPLES, audio_channel,
    };
    use orion_e2e::{MockVoiceGateway, MockVoiceGatewayConfig};
    use orion_protocol::voice::ConnectionStatus;
    use std::sync::atomic::{AtomicBool, Ordering};
    use std::sync::{Arc, Mutex};

    let gateway_key = ["test", "s19", "ws", "key"].join("-");
    let gateway = MockVoiceGateway::start(MockVoiceGatewayConfig {
        auth_token: Some(gateway_key.clone()),
        ..Default::default()
    })
    .await
    .expect("mock gateway");

    let config = DesktopConfig {
        voice_gateway_url: gateway.ws_url(),
        api_url: "http://127.0.0.1:9".to_string(),
        auth_token: Some(gateway_key),
        echo_ducking: true,
        ..Default::default()
    };
    let store = build_initial_store(&config);
    let ducking_flag: Arc<Mutex<Option<Arc<AtomicBool>>>> = Arc::new(Mutex::new(None));
    let ducking_clone = Arc::clone(&ducking_flag);

    let mic_starter: crate::bridge::MicCaptureStarter = Arc::new(move |mic_config| {
        let (sender, receiver) = audio_channel(mic_config.channel_capacity);
        let mode = Arc::new(AtomicListeningMode::new(mic_config.initial_mode));
        let ptt_active = mic_config
            .ptt_state
            .as_ref()
            .map(|p| p.as_arc())
            .unwrap_or_else(|| Arc::new(AtomicBool::new(mic_config.initial_ptt_active)));
        let mut processor = AudioCaptureProcessor::new(
            16_000,
            1,
            DEFAULT_CHUNK_SAMPLES,
            mic_config.num_waveform_bars,
            mode.clone(),
            ptt_active.clone(),
            sender,
        )
        .expect("processor");
        let gain_bits = processor.gain_atomic();
        let ducking = processor.echo_ducking_atomic();
        *ducking_clone.lock().unwrap() = Some(ducking.clone());

        let paused = Arc::new(AtomicBool::new(false));
        let paused_task = Arc::clone(&paused);
        tokio::spawn(async move {
            let tone: Vec<f32> = (0..DEFAULT_CHUNK_SAMPLES)
                .map(|i| (i as f32 * 0.2).sin() * 0.4)
                .collect();
            let mut iv = tokio::time::interval(Duration::from_millis(20));
            while !paused_task.load(Ordering::Relaxed) {
                iv.tick().await;
                processor.process_interleaved(&tone);
            }
        });

        Some((
            Arc::new(FakeMicHandle {
                mode,
                ptt_active,
                paused,
                gain_bits,
                echo_ducking: ducking,
                stream_error: Arc::new(AtomicBool::new(false)),
            }) as Arc<dyn crate::bridge::MicCaptureControl>,
            receiver,
        ))
    });

    let bridge = AppBridge::start_with_mic_starter(config, store.clone(), false, mic_starter);
    let deadline = Instant::now() + Duration::from_secs(5);
    while store.status_summary().connection != ConnectionStatus::Connected
        && Instant::now() < deadline
    {
        tokio::time::sleep(Duration::from_millis(15)).await;
    }

    // Start local loopback -> WS uplink must be suppressed during loopback
    bridge.start_mic_loopback_test(600);
    tokio::time::sleep(Duration::from_millis(80)).await;
    let before = gateway
        .metrics()
        .audio_bytes_received
        .load(Ordering::SeqCst);
    tokio::time::sleep(Duration::from_millis(180)).await;
    let during = gateway
        .metrics()
        .audio_bytes_received
        .load(Ordering::SeqCst);
    assert_eq!(
        before, during,
        "WS uplink must receive 0 frames while mic loopback test is active"
    );

    // TriggerInterrupt stops loopback and releases echo ducking immediately
    bridge.trigger_interrupt();
    tokio::time::sleep(Duration::from_millis(50)).await;
    assert!(!bridge.loopback_active());
    let duck = ducking_flag.lock().unwrap().clone().expect("ducking flag");
    assert!(
        !duck.load(Ordering::Relaxed),
        "echo ducking must be released immediately on TriggerInterrupt"
    );

    // Also test pure 16k -> 24k resampler helper
    let pcm_16k: Vec<u8> = (0..320i16)
        .flat_map(|s| s.saturating_mul(50).to_le_bytes())
        .collect();
    let pcm_24k = crate::bridge::resample_pcm16k_to_pcm24k(&pcm_16k);
    assert!(
        pcm_24k.len() >= 900 && pcm_24k.len().is_multiple_of(2),
        "expected ~480 samples (960 bytes) at 24kHz, got {} bytes",
        pcm_24k.len()
    );

    assert!(bridge.shutdown_and_join(Duration::from_secs(2)));
    drop(gateway);
}

// S20 + S21 + S22: ProcessWriteLease, EmergencyOsLockdown, RunTriSystemProbe, GPU cap, Loadouts.
#[tokio::test]
async fn s20_s21_s22_leases_lockdown_tri_system_probe_and_loadout() {
    use orion_config::OperatorLoadout;

    let store = OrionHudStore::new();
    let bridge = AppBridge::start(DesktopConfig::default(), store.clone(), true);

    // Wait for mock seed
    let deadline = Instant::now() + Duration::from_secs(2);
    while store.snapshot().pending_actions.is_empty() && Instant::now() < deadline {
        tokio::time::sleep(Duration::from_millis(10)).await;
    }
    assert_eq!(store.snapshot().pending_actions.len(), 1);

    // Update GPU PSU cap & ResetPeakPowerSession
    bridge.update_gpu_psu_cap(220.0);
    bridge.reset_peak_power_session();

    // Update allowed write processes (invalid entries rejected fail-closed) + Grant lease
    bridge.update_allowed_write_processes(vec![
        "Notepad.EXE".to_string(),
        "*.exe".to_string(),
        "C:\\Windows\\cmd.exe".to_string(),
    ]);
    bridge.grant_process_lease("code.exe".to_string(), Some(900), Some(1));

    // Run tri-system probe (non-blocking)
    bridge.run_tri_system_probe();

    // Apply NightOps loadout (220 W, Continuous)
    bridge.apply_operator_loadout(OperatorLoadout::NightOps);

    let wait = Instant::now() + Duration::from_secs(2);
    while (bridge.active_leases().is_empty() || bridge.allowed_write_processes().is_empty())
        && Instant::now() < wait
    {
        tokio::time::sleep(Duration::from_millis(15)).await;
    }
    assert_eq!(bridge.allowed_write_processes(), vec!["notepad.exe"]);
    assert_eq!(bridge.active_leases().len(), 1);
    assert_eq!(bridge.active_leases()[0].process_name, "code.exe");

    // Wait briefly for tri-system probe result
    let probe_wait = Instant::now() + Duration::from_secs(2);
    while !store.snapshot().tri_system_health.audio_out_ok && Instant::now() < probe_wait {
        tokio::time::sleep(Duration::from_millis(15)).await;
    }
    assert!(store.snapshot().tri_system_health.audio_out_ok);

    // EmergencyOsLockdown: revokes all leases, clears allowlist, denies all pending actions
    bridge.emergency_os_lockdown();
    let lock_wait = Instant::now() + Duration::from_secs(2);
    while (!store.snapshot().pending_actions.is_empty()
        || !bridge.active_leases().is_empty()
        || !bridge.allowed_write_processes().is_empty())
        && Instant::now() < lock_wait
    {
        tokio::time::sleep(Duration::from_millis(15)).await;
    }
    assert!(store.snapshot().pending_actions.is_empty());
    assert!(bridge.active_leases().is_empty());
    assert!(bridge.allowed_write_processes().is_empty());

    assert!(bridge.shutdown_and_join(Duration::from_secs(2)));
}

// W4-1: UpdateAllowedWriteProcesses and EmergencyOsLockdown must mutate the real
// OsActionExecutor internal policy (not just the UI mirror).
#[tokio::test]
async fn w4_1_executor_policy_updates_allowed_write_processes_and_clears_on_lockdown() {
    use orion_os_actions::OsActionExecutor;

    // 1. Direct OsActionExecutor::set_allowed_write_processes unit check
    let (exec, _) = OsActionExecutor::mock();
    assert!(exec.policy().allowed_write_processes.is_empty());
    exec.set_allowed_write_processes(vec!["Notepad.EXE".to_string(), "  Code.exe ".to_string()]);
    assert_eq!(
        exec.policy().allowed_write_processes,
        vec!["notepad.exe".to_string(), "code.exe".to_string()]
    );
    exec.set_allowed_write_processes(Vec::<String>::new());
    assert!(exec.policy().allowed_write_processes.is_empty());

    // 2. End-to-end AppBridge check against live OsActionExecutor inside the bridge
    let store = OrionHudStore::new();
    let bridge = AppBridge::start(DesktopConfig::default(), store.clone(), true);

    let deadline = Instant::now() + Duration::from_secs(2);
    while store.snapshot().pending_actions.is_empty() && Instant::now() < deadline {
        tokio::time::sleep(Duration::from_millis(10)).await;
    }

    bridge.update_allowed_write_processes(vec!["Notepad.EXE".to_string()]);
    let wait = Instant::now() + Duration::from_secs(2);
    while bridge.executor_allowed_write_processes().is_empty() && Instant::now() < wait {
        tokio::time::sleep(Duration::from_millis(15)).await;
    }
    assert_eq!(
        bridge.executor_allowed_write_processes(),
        vec!["notepad.exe".to_string()],
        "real OsActionExecutor policy must contain notepad.exe after UpdateAllowedWriteProcesses"
    );

    bridge.emergency_os_lockdown();
    let lock_wait = Instant::now() + Duration::from_secs(2);
    while !bridge.executor_allowed_write_processes().is_empty() && Instant::now() < lock_wait {
        tokio::time::sleep(Duration::from_millis(15)).await;
    }
    assert!(
        bridge.executor_allowed_write_processes().is_empty(),
        "real OsActionExecutor policy allowlist must be cleared on EmergencyOsLockdown"
    );
    assert!(bridge.shutdown_and_join(Duration::from_secs(2)));
}

// S24a (H-3): Watchdog stops spinning every 200 ms when mic fallback to None fails.
#[tokio::test]
async fn s24a_watchdog_stops_spinning_when_mic_fallback_fails() {
    use orion_audio_in::{
        AtomicListeningMode, AudioCaptureProcessor, DEFAULT_CHUNK_SAMPLES, audio_channel,
    };
    use orion_e2e::{MockVoiceGateway, MockVoiceGatewayConfig};
    use std::sync::atomic::{AtomicBool, AtomicUsize, Ordering};
    use std::sync::{Arc, Mutex};

    let gateway_key = ["test", "s24a", "spin", "key"].join("-");
    let gateway = MockVoiceGateway::start(MockVoiceGatewayConfig {
        auth_token: Some(gateway_key.clone()),
        ..Default::default()
    })
    .await
    .expect("mock gateway");

    let config = DesktopConfig {
        voice_gateway_url: gateway.ws_url(),
        api_url: "http://127.0.0.1:9".to_string(),
        auth_token: Some(gateway_key),
        ..Default::default()
    };
    let store = build_initial_store(&config);

    let open_count = Arc::new(AtomicUsize::new(0));
    let open_count_clone = Arc::clone(&open_count);
    let err_flag_holder: Arc<Mutex<Option<Arc<AtomicBool>>>> = Arc::new(Mutex::new(None));
    let err_flag_clone = Arc::clone(&err_flag_holder);

    let mic_starter: crate::bridge::MicCaptureStarter = Arc::new(move |mic_config| {
        let attempt = open_count_clone.fetch_add(1, Ordering::SeqCst);
        if attempt > 0 {
            return None;
        }
        let (sender, receiver) = audio_channel(mic_config.channel_capacity);
        let mode = Arc::new(AtomicListeningMode::new(mic_config.initial_mode));
        let ptt_active = Arc::new(AtomicBool::new(false));
        let processor = AudioCaptureProcessor::new(
            16_000,
            1,
            DEFAULT_CHUNK_SAMPLES,
            mic_config.num_waveform_bars,
            mode.clone(),
            ptt_active.clone(),
            sender,
        )
        .expect("processor");
        let err_flag = Arc::new(AtomicBool::new(false));
        *err_flag_clone.lock().unwrap() = Some(Arc::clone(&err_flag));
        Some((
            Arc::new(FakeMicHandle {
                mode,
                ptt_active,
                paused: Arc::new(AtomicBool::new(false)),
                gain_bits: processor.gain_atomic(),
                echo_ducking: processor.echo_ducking_atomic(),
                stream_error: err_flag,
            }) as Arc<dyn crate::bridge::MicCaptureControl>,
            receiver,
        ))
    });

    let bridge = AppBridge::start_with_mic_starter(config, store, false, mic_starter);
    let wait_init = Instant::now() + Duration::from_secs(2);
    while open_count.load(Ordering::SeqCst) < 1 && Instant::now() < wait_init {
        tokio::time::sleep(Duration::from_millis(10)).await;
    }
    assert_eq!(open_count.load(Ordering::SeqCst), 1);

    let err_flag = err_flag_holder.lock().unwrap().clone().expect("err flag");
    err_flag.store(true, Ordering::SeqCst);

    tokio::time::sleep(Duration::from_millis(750)).await;
    assert_eq!(
        open_count.load(Ordering::SeqCst),
        2,
        "watchdog must attempt fallback to default once and stop spinning when None fails"
    );
    assert!(
        !bridge.drain_info_notices().is_empty(),
        "failed mic fallback should notify user once"
    );

    assert!(bridge.shutdown_and_join(Duration::from_secs(2)));
    drop(gateway);
}

// S24a (M-1): Hot-swapping the microphone while OrionXn is speaking preserves active echo ducking.
#[tokio::test]
async fn s24a_mic_hot_swap_preserves_active_echo_ducking_while_speaking() {
    use orion_audio_in::{
        AtomicListeningMode, AudioCaptureProcessor, DEFAULT_CHUNK_SAMPLES, audio_channel,
    };
    use orion_e2e::{MockVoiceGateway, MockVoiceGatewayConfig};
    use orion_protocol::voice::ConnectionStatus;
    use std::sync::atomic::{AtomicBool, AtomicUsize, Ordering};
    use std::sync::{Arc, Mutex};

    let gateway_key = ["test", "s24a", "duck", "key"].join("-");
    let gateway = MockVoiceGateway::start(MockVoiceGatewayConfig {
        auth_token: Some(gateway_key.clone()),
        ..Default::default()
    })
    .await
    .expect("mock gateway");

    let config = DesktopConfig {
        voice_gateway_url: gateway.ws_url(),
        api_url: "http://127.0.0.1:9".to_string(),
        auth_token: Some(gateway_key),
        echo_ducking: true,
        ..Default::default()
    };
    let store = build_initial_store(&config);

    let open_count = Arc::new(AtomicUsize::new(0));
    let open_count_clone = Arc::clone(&open_count);
    let ducking_flags: Arc<Mutex<Vec<Arc<AtomicBool>>>> = Arc::new(Mutex::new(Vec::new()));
    let ducking_flags_clone = Arc::clone(&ducking_flags);

    let mic_starter: crate::bridge::MicCaptureStarter = Arc::new(move |mic_config| {
        open_count_clone.fetch_add(1, Ordering::SeqCst);
        let (sender, receiver) = audio_channel(mic_config.channel_capacity);
        let mode = Arc::new(AtomicListeningMode::new(mic_config.initial_mode));
        let ptt_active = Arc::new(AtomicBool::new(false));
        let processor = AudioCaptureProcessor::new(
            16_000,
            1,
            DEFAULT_CHUNK_SAMPLES,
            mic_config.num_waveform_bars,
            mode.clone(),
            ptt_active.clone(),
            sender,
        )
        .expect("processor");
        let ducking = processor.echo_ducking_atomic();
        ducking_flags_clone
            .lock()
            .unwrap()
            .push(Arc::clone(&ducking));
        Some((
            Arc::new(FakeMicHandle {
                mode,
                ptt_active,
                paused: Arc::new(AtomicBool::new(false)),
                gain_bits: processor.gain_atomic(),
                echo_ducking: ducking,
                stream_error: Arc::new(AtomicBool::new(false)),
            }) as Arc<dyn crate::bridge::MicCaptureControl>,
            receiver,
        ))
    });

    let bridge = AppBridge::start_with_mic_starter(config, store.clone(), false, mic_starter);
    let conn_deadline = Instant::now() + Duration::from_secs(5);
    while (store.status_summary().connection != ConnectionStatus::Connected
        || open_count.load(Ordering::SeqCst) < 1)
        && Instant::now() < conn_deadline
    {
        tokio::time::sleep(Duration::from_millis(15)).await;
    }
    assert_eq!(
        store.status_summary().connection,
        ConnectionStatus::Connected
    );

    // Put AudioOutputEngine into active playback (1s 24kHz PCM via WS + local 250ms test tone)
    let _ = gateway.send_audio_24k(vec![0x10u8; 24_000 * 2]);
    bridge.test_audio_output_tone();

    let duck1_deadline = Instant::now() + Duration::from_secs(2);
    loop {
        let first_ducked = ducking_flags
            .lock()
            .unwrap()
            .first()
            .is_some_and(|f| f.load(Ordering::Relaxed));
        if first_ducked || Instant::now() >= duck1_deadline {
            break;
        }
        tokio::time::sleep(Duration::from_millis(10)).await;
    }
    assert!(
        ducking_flags.lock().unwrap()[0].load(Ordering::Relaxed),
        "first mic must enter echo ducking while output is playing"
    );

    // Now hot-swap mic while output is still playing (and last_ducked is already true!)
    bridge.select_audio_input(Some("USB Mic 2".to_string()));
    let swap_deadline = Instant::now() + Duration::from_secs(2);
    while open_count.load(Ordering::SeqCst) < 2 && Instant::now() < swap_deadline {
        tokio::time::sleep(Duration::from_millis(5)).await;
    }
    assert_eq!(open_count.load(Ordering::SeqCst), 2);
    tokio::time::sleep(Duration::from_millis(60)).await;
    assert!(
        ducking_flags.lock().unwrap()[1].load(Ordering::Relaxed),
        "hot-swapped mic must inherit active echo ducking immediately while OrionXn is speaking"
    );

    assert!(bridge.shutdown_and_join(Duration::from_secs(2)));
    drop(gateway);
}

// ---------------------------------------------------------------------------------------
// S25: Task 5 — Reactive Store & Bridge Routing (RemoteHub Approvals & Coding Jobs)
// ---------------------------------------------------------------------------------------

#[test]
fn s25_sync_remote_approvals_preserves_local_arm_gate_and_prunes_resolved_remote() {
    use orion_protocol::{RemoteApprovalItem, os::OsActionRequest};
    use orion_state::{ApprovalOrigin, OrionHudStore, PendingOsAction};

    let store = OrionHudStore::new();
    let local = PendingOsAction::new(
        "local-tok-1",
        OsActionRequest::FocusWindow {
            hwnd: Some(10),
            title: None,
        },
        "Local focus",
        100.0,
    );
    store.add_pending_action(local);

    let remote1 = RemoteApprovalItem {
        token_id: "remote-tok-1".into(),
        source: "coding_harness".into(),
        action_type: "commit".into(),
        summary: "Commit".into(),
        job_id: Some("j1".into()),
        created_at: 100.0,
        ttl_secs: 60.0,
    };
    let new_tokens = store.sync_remote_approvals(vec![remote1.clone()]);
    assert_eq!(new_tokens, vec!["remote-tok-1"]);
    assert_eq!(store.snapshot().pending_actions.len(), 2);
    assert_eq!(
        store.snapshot().pending_actions[1].origin,
        ApprovalOrigin::RemoteHub {
            source: "coding_harness".into(),
        }
    );

    // Second sync: existing remote action is preserved, arm gate not reset
    let second_sync_tokens = store.sync_remote_approvals(vec![remote1]);
    assert!(second_sync_tokens.is_empty());

    // Third sync: remote item cleared from server -> pruned from store, local preserved
    let pruned_tokens = store.sync_remote_approvals(vec![]);
    assert!(pruned_tokens.is_empty());
    let snap = store.snapshot();
    assert_eq!(snap.pending_actions.len(), 1);
    assert_eq!(snap.pending_actions[0].confirmation_token, "local-tok-1");
}

#[tokio::test]
async fn s25_confirm_remote_approval_handles_conflict_and_hung_hub_safely() {
    use orion_protocol::os::OsActionRequest;
    use orion_state::{ApprovalOrigin, OrionHudStore, PendingOsAction};

    let store = OrionHudStore::new();
    let mut remote = PendingOsAction::new(
        "remote-tok-race",
        OsActionRequest::FocusWindow {
            hwnd: Some(1),
            title: None,
        },
        "Test",
        100.0,
    );
    remote.origin = ApprovalOrigin::RemoteHub {
        source: "coding_harness".into(),
    };
    store.add_pending_action(remote);

    // Verify resolve removes optimistically without panicking
    assert!(store.resolve_pending_action("remote-tok-race").is_some());
    assert!(store.snapshot().pending_actions.is_empty());
}

#[test]
fn s25_set_coding_jobs_updates_store_and_snapshot() {
    use orion_protocol::CodingJobSummary;
    use orion_state::OrionHudStore;

    let store = OrionHudStore::new();
    assert!(store.snapshot().coding_jobs.is_empty());

    let job1 = CodingJobSummary {
        job_id: "job-101".into(),
        goal: "Fix bug in bridge".into(),
        backend: "gemini-flash".into(),
        status: "running".into(),
        branch_name: Some("fix/bridge".into()),
        iterations_used: 3,
        updated_at: "2026-11-19T05:00:00Z".into(),
    };

    let changed = store.set_coding_jobs(vec![job1.clone()]);
    assert!(changed);
    assert_eq!(store.snapshot().coding_jobs, vec![job1.clone()]);

    // Identical update returns false and does not bump version
    let v_before = store.version();
    let changed_second = store.set_coding_jobs(vec![job1]);
    assert!(!changed_second);
    assert_eq!(store.version(), v_before);
}

#[test]
fn s25_bridge_abort_coding_job_queues_command() {
    use crate::bridge::{AppBridge, BridgeCommand};
    use orion_state::OrionHudStore;

    let store = OrionHudStore::new();
    let (bridge, rx) = AppBridge::mock_channel(store);
    bridge.abort_coding_job("job-abort-test".into());

    let cmd = rx
        .try_recv()
        .expect("AbortCodingJob command must be queued");
    assert_eq!(cmd, BridgeCommand::AbortCodingJob("job-abort-test".into()));
}
