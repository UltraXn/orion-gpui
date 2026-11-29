use orion_protocol::mood::{MoodSnapshot, MoodType};
use orion_protocol::os::{OsActionRequest, UiElementNode, WindowInfo};
use orion_protocol::telemetry::{DEFAULT_PSU_SAFE_CAP_W, GpuTelemetry};
use orion_protocol::voice::{ConnectionStatus, ListeningMode, VoiceServerEvent};
use orion_state::{
    MAX_PENDING_ACTIONS, MAX_TOOL_ENTRIES, MAX_TRANSCRIPT_ENTRIES, OrionHudStore,
    TELEMETRY_HISTORY_CAPACITY,
};
use serde_json::json;

#[test]
fn test_store_initialization_defaults() {
    let store = OrionHudStore::new();
    let snap = store.snapshot();

    assert_eq!(snap.version, 1);
    assert_eq!(snap.connection, ConnectionStatus::Disconnected);
    assert_eq!(snap.listening_mode, ListeningMode::Continuous);
    assert_eq!(snap.voice, "Fenrir");
    assert_eq!(snap.model, "gemini-3.8-live");
    assert_eq!(snap.mood.current_mood, MoodType::Chill);
    assert_eq!(snap.telemetry.gpu_name, "NVIDIA GeForce RTX 3080 Ti");
    assert_eq!(snap.telemetry.psu_safe_cap_w, DEFAULT_PSU_SAFE_CAP_W);
    assert!(!snap.is_connected());
    assert!(!snap.is_over_psu_cap());
    assert!(snap.tool_entries.is_empty());
    assert!(snap.transcript_entries.is_empty());
}

#[test]
fn test_ring_buffer_eviction_caps() {
    let store = OrionHudStore::new();

    // 1. Tool entries eviction cap (200)
    for i in 0..250 {
        store.apply_voice_event(VoiceServerEvent::ToolCall {
            name: format!("tool_{i}"),
            args: json!({ "index": i }),
            result: json!({ "status": "ok" }),
        });
    }
    let snap = store.snapshot();
    assert_eq!(snap.tool_entries.len(), MAX_TOOL_ENTRIES);
    assert_eq!(snap.tool_entries.first().unwrap().name, "tool_50");
    assert_eq!(snap.tool_entries.last().unwrap().name, "tool_249");

    // 2. Transcript entries eviction cap (200)
    for i in 0..230 {
        store.apply_voice_event(VoiceServerEvent::Transcription {
            speaker: if i % 2 == 0 {
                "User".to_string()
            } else {
                "Orion".to_string()
            },
            text: format!("Message {i}"),
        });
    }
    let snap = store.snapshot();
    assert_eq!(snap.transcript_entries.len(), MAX_TRANSCRIPT_ENTRIES);
    assert_eq!(snap.transcript_entries.first().unwrap().text, "Message 30");
    assert_eq!(snap.transcript_entries.last().unwrap().text, "Message 229");

    // 3. Telemetry history eviction cap (150)
    for i in 0..170 {
        let t = GpuTelemetry {
            temperature_c: i,
            ..Default::default()
        };
        store.update_telemetry(t);
    }
    let snap = store.snapshot();
    assert_eq!(snap.telemetry_history.len(), TELEMETRY_HISTORY_CAPACITY);
    assert_eq!(snap.telemetry_history.first().unwrap().temperature_c, 20);
    assert_eq!(snap.telemetry_history.last().unwrap().temperature_c, 169);

    // 4. Pending actions eviction cap (50)
    for i in 0..70 {
        store.add_pending_action(orion_state::PendingOsAction::new(
            format!("tok_{i}"),
            OsActionRequest::ListWindows,
            format!("Action {i}"),
            i as f64,
        ));
    }
    let snap = store.snapshot();
    assert_eq!(snap.pending_actions.len(), MAX_PENDING_ACTIONS);
    assert_eq!(
        snap.pending_actions.first().unwrap().confirmation_token,
        "tok_20"
    );
    assert_eq!(
        snap.pending_actions.last().unwrap().confirmation_token,
        "tok_69"
    );
}

#[test]
fn test_interrupted_visual_flush() {
    let store = OrionHudStore::new();

    // Push active model output audio waveform
    let bars = vec![0.75; 48];
    store.push_output_bars_with_rms(&bars, Some(0.75), 10.0);

    let snap = store.snapshot();
    assert!(snap.output_active);
    assert_eq!(snap.output_rms, 0.75);
    assert_eq!(snap.output_bars[0], 0.75);

    // 1. Direct clear_output_audio_visuals()
    store.clear_output_audio_visuals();
    let snap = store.snapshot();
    assert!(!snap.output_active);
    assert_eq!(snap.output_rms, 0.0);
    assert!(snap.output_bars.iter().all(|&b| b == 0.0));

    // 2. Incoming Interrupted VoiceServerEvent flushes audio output visuals automatically
    store.push_output_bars_with_rms(&bars, Some(0.85), 20.0);
    assert!(store.snapshot().output_active);

    store.apply_voice_event(VoiceServerEvent::Interrupted {
        reason: Some("barge_in".to_string()),
    });
    let snap = store.snapshot();
    assert!(!snap.output_active);
    assert_eq!(snap.output_rms, 0.0);
    assert!(snap.output_bars.iter().all(|&b| b == 0.0));
}

#[test]
fn test_psu_270w_alert_flag_propagation() {
    let store = OrionHudStore::new();

    // Nominal power draw (210W < 270W cap)
    let tel_nominal = GpuTelemetry {
        power_draw_w: 210.0,
        psu_safe_cap_w: 270.0,
        power_cap_alert: false,
        ..Default::default()
    };
    store.update_telemetry(tel_nominal);

    let snap = store.snapshot();
    assert!(!snap.telemetry.power_cap_alert);
    assert!(!snap.is_over_psu_cap());
    assert!(!snap.telemetry_history.last().unwrap().power_cap_alert);

    // Borderline power draw (270.0W >= 270W cap)
    let tel_cap = GpuTelemetry {
        power_draw_w: 270.0,
        psu_safe_cap_w: 270.0,
        power_cap_alert: false, // Intentionally false from input to test automatic enforcement
        ..Default::default()
    };
    store.update_telemetry(tel_cap);

    let snap = store.snapshot();
    assert!(snap.telemetry.power_cap_alert);
    assert!(snap.is_over_psu_cap());
    assert!(snap.telemetry_history.last().unwrap().power_cap_alert);

    // Extreme power draw (310W)
    let tel_high = GpuTelemetry {
        power_draw_w: 310.0,
        psu_safe_cap_w: 270.0,
        ..Default::default()
    };
    store.update_telemetry(tel_high);

    let snap = store.snapshot();
    assert!(snap.telemetry.power_cap_alert);
    assert!(snap.is_over_psu_cap());
}

#[test]
fn test_mood_transitions() {
    let store = OrionHudStore::new();

    assert_eq!(store.snapshot().mood.current_mood, MoodType::Chill);
    assert_eq!(store.snapshot().mood.emoji, "☕");

    // Transition to Focus (Hacker)
    let mut focus_mood = MoodSnapshot::new(MoodType::Focus, 100.0);
    focus_mood.energy = 0.95;
    focus_mood.patience = 0.70;
    focus_mood.sarcasm = 0.40;
    focus_mood.manual_override = true;
    store.update_mood(focus_mood);

    let snap = store.snapshot();
    assert_eq!(snap.mood.current_mood, MoodType::Focus);
    assert_eq!(snap.mood.emoji, "🧠");
    assert_eq!(snap.mood.energy, 0.95);
    assert!(snap.mood.manual_override);

    // Transition to Sentinel (Hermético)
    let sentinel_mood = MoodSnapshot::new(MoodType::Sentinel, 200.0);
    store.update_mood(sentinel_mood);
    assert_eq!(store.snapshot().mood.current_mood, MoodType::Sentinel);
    assert_eq!(store.snapshot().mood.emoji, "🛡️");
}

#[test]
fn test_connection_and_listening_mode_reducers() {
    let store = OrionHudStore::new();

    // Listening mode transitions
    store.set_listening_mode(ListeningMode::PushToTalk);
    assert_eq!(store.snapshot().listening_mode, ListeningMode::PushToTalk);

    store.set_listening_mode(ListeningMode::Muted);
    assert_eq!(store.snapshot().listening_mode, ListeningMode::Muted);

    // Connection transitions
    store.set_connection(ConnectionStatus::Connecting);
    assert_eq!(store.snapshot().connection, ConnectionStatus::Connecting);
    assert!(!store.snapshot().is_connected());

    store.apply_voice_event(VoiceServerEvent::Status {
        state: "connected".to_string(),
        model: Some("gemini-3.8-live-exp".to_string()),
        voice: Some("Fenrir".to_string()),
        sample_rate_in: Some(16000),
        sample_rate_out: Some(24000),
    });

    let snap = store.snapshot();
    assert_eq!(snap.connection, ConnectionStatus::Connected);
    assert!(snap.is_connected());
    assert_eq!(snap.model, "gemini-3.8-live-exp");
    assert_eq!(snap.voice, "Fenrir");
}

#[test]
fn test_uia_snapshot_and_pending_action_resolution() {
    let store = OrionHudStore::new();

    let windows = vec![
        WindowInfo::new(101, "Discord"),
        WindowInfo::new(202, "Visual Studio Code"),
    ];
    let tree = UiElementNode::new("root_1", "Desktop", "Pane");

    store.set_uia_snapshot(windows, Some(tree), 50.0);

    let snap = store.snapshot();
    assert_eq!(snap.windows().len(), 2);
    assert_eq!(snap.windows()[0].title, "Discord");
    assert!(snap.foreground_tree().is_some());
    assert_eq!(snap.foreground_tree().unwrap().automation_id, "root_1");

    // Add and resolve pending confirmation action
    let action = orion_state::PendingOsAction::new(
        "token_xyz",
        OsActionRequest::FocusWindow {
            hwnd: Some(101),
            title: Some("Discord".to_string()),
        },
        "Focus Discord window",
        60.0,
    );
    store.add_pending_action(action);

    assert_eq!(store.snapshot().pending_actions.len(), 1);
    let resolved = store.resolve_pending_action("token_xyz");
    assert!(resolved.is_some());
    assert_eq!(resolved.unwrap().confirmation_token, "token_xyz");
    assert_eq!(store.snapshot().pending_actions.len(), 0);
}

#[test]
fn test_ws_connection_state_parser_and_reducers() {
    let store = OrionHudStore::new();

    // 1. Initial offline state
    assert!(store.snapshot().is_offline());
    assert!(!store.snapshot().is_connected());

    // 2. Connecting state via string parser
    store.set_connection_str("connecting");
    let snap = store.snapshot();
    assert!(snap.is_connecting());
    assert!(!snap.is_connected());
    assert!(!snap.is_offline());

    // 3. Connected state via VoiceServerEvent::Status
    store.apply_voice_event(VoiceServerEvent::Status {
        state: "connected".to_string(),
        model: Some("gemini-3.8-live".to_string()),
        voice: Some("Fenrir".to_string()),
        sample_rate_in: Some(16000),
        sample_rate_out: Some(24000),
    });
    let snap = store.snapshot();
    assert!(snap.is_connected());
    assert!(!snap.is_connecting());
    assert!(!snap.is_reconnecting());
    assert!(!snap.is_offline());

    // 4. Reconnecting state
    store.set_connection_str("reconnecting");
    let snap = store.snapshot();
    assert!(snap.is_reconnecting());
    assert!(!snap.is_connected());

    // 5. Offline / Disconnected
    store.set_connection_str("offline");
    assert!(store.snapshot().is_offline());

    // 6. Failed state
    store.set_connection_str("failed: network timeout");
    let snap = store.snapshot();
    assert!(snap.is_offline());
    assert_eq!(
        snap.connection,
        ConnectionStatus::Failed {
            error: "failed: network timeout".to_string(),
        }
    );
}

#[test]
fn test_pure_reducers_direct_on_inner_state() {
    let mut state = orion_state::HudInnerState::default();
    assert_eq!(state.version, 1);

    // Pure reducer: connection
    state.reduce_connection(ConnectionStatus::Connecting, 10.0);
    assert_eq!(state.version, 2);
    assert_eq!(state.last_event_ts, 10.0);
    assert_eq!(state.connection, ConnectionStatus::Connecting);

    // Pure reducer: user transcription
    state.reduce_transcription("User", "Hola Orion", 11.0);
    assert_eq!(state.version, 3);
    assert_eq!(state.last_event_ts, 11.0);
    assert_eq!(state.transcript_entries.len(), 1);
    let entry = state.transcript_entries.newest().unwrap();
    assert_eq!(entry.speaker, "User");
    assert_eq!(entry.text, "Hola Orion");

    // Pure reducer: orion transcription
    state.reduce_transcription("Orion", "Sistemas en línea.", 12.0);
    assert_eq!(state.version, 4);
    assert_eq!(state.transcript_entries.len(), 2);
    let entry = state.transcript_entries.newest().unwrap();
    assert_eq!(entry.speaker, "Orion");
    assert_eq!(entry.text, "Sistemas en línea.");

    // Pure reducer: tool call
    state.reduce_tool_call(
        "run_diagnostics",
        json!({ "deep": true }),
        json!({ "health": 100 }),
        13.0,
    );
    assert_eq!(state.version, 5);
    assert_eq!(state.tool_entries.len(), 1);
    let tool = state.tool_entries.newest().unwrap();
    assert_eq!(tool.name, "run_diagnostics");
    assert_eq!(
        tool.status,
        orion_protocol::tools::ToolExecutionStatus::Success
    );

    // Pure reducer: audio output and interrupt
    state.reduce_output_audio(&[0.7; 48], Some(0.7), 14.0);
    assert!(state.output.is_active);
    assert_eq!(state.output.rms, 0.7);

    state.reduce_interrupted(Some("user_barge_in".to_string()), 15.0);
    assert!(!state.output.is_active);
    assert_eq!(state.output.rms, 0.0);
    assert!(state.is_interrupted);

    // Pure reducer: turn complete
    state.reduce_turn_complete(16.0);
    assert!(!state.is_interrupted);
    assert!(!state.output.is_active);
}

#[test]
fn test_audio_level_ring_buffer_history() {
    let store = OrionHudStore::new();

    // Push mic audio bars and verify level history
    for i in 1..=70 {
        let bars = vec![i as f32 * 0.01; 48];
        store.push_mic_bars_with_rms(&bars, Some(i as f32 * 0.01), i as f64);
    }

    let snap = store.snapshot();
    // Default capacity is 60
    assert_eq!(
        snap.mic_level_history.len(),
        orion_state::DEFAULT_AUDIO_HISTORY_CAPACITY
    );
    assert_eq!(
        snap.mic_levels().len(),
        orion_state::DEFAULT_AUDIO_HISTORY_CAPACITY
    );

    let oldest_mic = snap.mic_levels().first().unwrap();
    assert_eq!(oldest_mic.timestamp, 11.0);
    let newest_mic = snap.mic_levels().last().unwrap();
    assert_eq!(newest_mic.timestamp, 70.0);

    // Push output audio bars
    for i in 1..=40 {
        let bars = vec![0.5; 48];
        store.push_output_bars_with_rms(&bars, Some(0.5), i as f64);
    }
    let snap2 = store.snapshot();
    assert_eq!(snap2.output_levels().len(), 40);
    assert_eq!(snap2.output_levels().first().unwrap().timestamp, 1.0);
    assert_eq!(snap2.output_levels().last().unwrap().timestamp, 40.0);
}

#[test]
fn test_configurable_store_capacities() {
    let config = orion_state::HudStoreConfig {
        max_tool_entries: 5,
        max_transcript_entries: 5,
        telemetry_history_capacity: 5,
        audio_history_capacity: 5,
        bar_count: 32,
    };

    let store = OrionHudStore::with_config(config);

    // Push 10 tools
    for i in 0..10 {
        store.push_tool_call(format!("t_{i}"), json!({}), json!({ "status": "ok" }));
    }
    assert_eq!(store.snapshot().tool_entries.len(), 5);
    assert_eq!(store.snapshot().tool_entries.first().unwrap().name, "t_5");
    assert_eq!(store.snapshot().tool_entries.last().unwrap().name, "t_9");

    // Push 10 transcripts
    for i in 0..10 {
        store.push_transcription("User", format!("msg_{i}"));
    }
    assert_eq!(store.snapshot().transcript_entries.len(), 5);
    assert_eq!(
        store.snapshot().transcript_entries.first().unwrap().text,
        "msg_5"
    );
    assert_eq!(
        store.snapshot().transcript_entries.last().unwrap().text,
        "msg_9"
    );

    // Dynamic resize at runtime: shrink tool capacity from 5 to 2
    store.set_tool_capacity(2);
    assert_eq!(store.snapshot().tool_entries.len(), 2);
    assert_eq!(store.snapshot().tool_entries.first().unwrap().name, "t_8");
    assert_eq!(store.snapshot().tool_entries.last().unwrap().name, "t_9");

    // Dynamic resize at runtime: shrink transcript capacity to 3
    store.set_transcript_capacity(3);
    assert_eq!(store.snapshot().transcript_entries.len(), 3);
    assert_eq!(
        store.snapshot().transcript_entries.first().unwrap().text,
        "msg_7"
    );
}

#[test]
fn test_buffer_limits_capacity_zero_and_clamping() {
    let config = orion_state::HudStoreConfig {
        max_tool_entries: 0,           // Should be clamped to 1
        max_transcript_entries: 0,     // Clamped to 1
        telemetry_history_capacity: 0, // Clamped to 1
        audio_history_capacity: 0,     // Clamped to 1
        bar_count: 32,
    };

    let store = OrionHudStore::with_config(config);

    for i in 0..10 {
        store.push_transcription("User", format!("ping_{i}"));
    }
    let snap = store.snapshot();
    assert_eq!(snap.transcript_entries.len(), 1);
    assert_eq!(snap.transcript_entries[0].text, "ping_9");

    for i in 0..10 {
        store.push_mic_bars_with_rms(&[0.1; 32], Some(0.1), i as f64);
    }
    let snap = store.snapshot();
    assert_eq!(snap.mic_levels().len(), 1);
    assert_eq!(snap.mic_levels()[0].timestamp, 9.0);
}

#[test]
fn test_all_seven_mood_engine_moods() {
    let store = OrionHudStore::new();

    let moods = [
        (MoodType::Focus, "🧠"),
        (MoodType::Chill, "☕"),
        (MoodType::Sarcastic, "🃏"),
        (MoodType::Exhausted, "🔋"),
        (MoodType::Sentinel, "🛡️"),
        (MoodType::Creative, "💡"),
        (MoodType::Support, "🧭"),
    ];

    for (idx, (mood_type, expected_emoji)) in moods.iter().enumerate() {
        let snap_mood = MoodSnapshot::new(mood_type.clone(), (idx + 1) as f64);
        store.update_mood(snap_mood);

        let snap = store.snapshot();
        assert_eq!(&snap.mood.current_mood, mood_type);
        assert_eq!(&snap.mood.emoji, expected_emoji);
    }
}

#[test]
fn test_unified_hud_action_dispatch() {
    let store = OrionHudStore::new();

    store.dispatch(orion_state::HudAction::SetConnection(
        ConnectionStatus::Connecting,
    ));
    assert!(store.snapshot().is_connecting());

    store.dispatch(orion_state::HudAction::VoiceEvent(
        VoiceServerEvent::Transcription {
            speaker: "User".to_string(),
            text: "Action dispatch test".to_string(),
        },
    ));
    assert_eq!(store.snapshot().transcript_entries.len(), 1);
    assert_eq!(
        store.snapshot().latest_transcript().unwrap().text,
        "Action dispatch test"
    );

    store.dispatch(orion_state::HudAction::PushMicBars {
        bars: vec![0.4; 48],
        rms: Some(0.4),
    });
    assert_eq!(store.snapshot().mic_rms, 0.4);
}

#[test]
fn tool_counters_monotonic_across_ring_overflow() {
    use orion_protocol::tools::{ToolEventEntry, ToolExecutionStatus};
    use orion_state::HudStoreConfig;

    let cfg = HudStoreConfig {
        max_tool_entries: 10,
        ..Default::default()
    };
    let store = OrionHudStore::with_config(cfg);

    for i in 0..25 {
        let mut entry = ToolEventEntry::new(format!("tool_{i}"), serde_json::json!({}), i as f64);
        entry.id = format!("id_{i}");
        entry.status = if i % 5 == 0 {
            ToolExecutionStatus::Blocked
        } else {
            ToolExecutionStatus::Success
        };
        store.merge_tool_entries(vec![entry]);
    }

    let snap = store.snapshot();
    assert_eq!(snap.tool_entries.len(), 10, "ring stays bounded at 10");
    assert_eq!(
        snap.tools_total_session, 25,
        "monotonic total survives ring eviction"
    );
    assert_eq!(
        snap.tools_blocked_session, 5,
        "monotonic blocked count survives ring eviction"
    );
}

#[test]
fn latency_ms_defaults_to_none_and_bumps_version_only_on_change() {
    let default_snap = orion_state::HudSnapshot::default();
    assert_eq!(default_snap.latency_ms, None);

    let store = OrionHudStore::new();
    let v_init = store.version();
    assert_eq!(store.snapshot().latency_ms, None);

    // Setting None when already None must NOT bump version.
    store.set_latency_ms(None);
    assert_eq!(store.version(), v_init);

    // Setting Some(380) bumps version and updates snapshot.
    store.set_latency_ms(Some(380));
    assert_eq!(store.version(), v_init + 1);
    assert_eq!(store.snapshot().latency_ms, Some(380));

    // Setting the same value again must NOT bump version.
    store.set_latency_ms(Some(380));
    assert_eq!(store.version(), v_init + 1);

    // Changing to a new measurement bumps version.
    store.set_latency_ms(Some(412));
    assert_eq!(store.version(), v_init + 2);
    assert_eq!(store.snapshot().latency_ms, Some(412));

    // Clearing back to None (disconnect/unmeasured) bumps version and hides latency.
    store.set_latency_ms(None);
    assert_eq!(store.version(), v_init + 3);
    assert_eq!(store.snapshot().latency_ms, None);
}

#[test]
fn pending_action_ttl_secs_defaults_and_builder_overrides() {
    use orion_protocol::os::OsActionRequest;
    use orion_state::{APPROVAL_TTL_SECS, PendingOsAction};

    let default_action = PendingOsAction::new("tok_1", OsActionRequest::ListWindows, "List", 10.0);
    assert_eq!(default_action.ttl_secs, APPROVAL_TTL_SECS);

    let custom = default_action.with_ttl_secs(25.0);
    assert_eq!(custom.ttl_secs, 25.0);

    // Serde roundtrip and backwards-compatibility when `ttl_secs` is omitted.
    let mut legacy_json = serde_json::to_value(&custom).unwrap();
    legacy_json.as_object_mut().unwrap().remove("ttl_secs");
    let deserialized: PendingOsAction = serde_json::from_value(legacy_json).unwrap();
    assert_eq!(deserialized.ttl_secs, APPROVAL_TTL_SECS);
}

#[test]
fn peak_power_session_blocked_processes_and_tri_system_health() {
    use orion_protocol::telemetry::GpuTelemetry;
    use orion_state::TriSystemHealth;

    let store = OrionHudStore::new();
    let initial = store.snapshot();
    assert_eq!(initial.peak_power_watts_session, 0.0);
    assert!(initial.recent_blocked_processes.is_empty());
    assert_eq!(initial.tri_system_health, TriSystemHealth::default());

    // Peak power tracks finite > 0.0 values and ignores NaN, Infinity, 0.0, negative.
    store.update_telemetry(GpuTelemetry {
        power_draw_w: 165.0,
        ..Default::default()
    });
    store.update_telemetry(GpuTelemetry {
        power_draw_w: 284.0,
        ..Default::default()
    });
    store.update_telemetry(GpuTelemetry {
        power_draw_w: f32::NAN,
        ..Default::default()
    });
    store.update_telemetry(GpuTelemetry {
        power_draw_w: f32::INFINITY,
        ..Default::default()
    });
    store.update_telemetry(GpuTelemetry {
        power_draw_w: -50.0,
        ..Default::default()
    });
    store.update_telemetry(GpuTelemetry {
        power_draw_w: 172.0,
        ..Default::default()
    });
    assert_eq!(store.snapshot().peak_power_watts_session, 284.0);

    store.reset_peak_power_session();
    assert_eq!(store.snapshot().peak_power_watts_session, 172.0);

    // Recent blocked processes: max 5 unique, normalized lowercase, ignores empty.
    store.record_blocked_process("  ");
    for proc_name in [
        "Obsidian.exe",
        "code.exe",
        "notepad.exe",
        "obsidian.exe",
        "wt.exe",
        "powershell.exe",
        "cmd.exe",
    ] {
        store.record_blocked_process(proc_name);
    }
    let procs = store.snapshot().recent_blocked_processes;
    assert_eq!(
        procs,
        vec![
            "notepad.exe",
            "obsidian.exe",
            "wt.exe",
            "powershell.exe",
            "cmd.exe",
        ]
    );

    // TriSystemHealth updates cleanly.
    let health = TriSystemHealth {
        audio_in_ok: true,
        audio_out_ok: true,
        ws_rtt_ms: Some(4),
        http_rtt_ms: Some(12),
        http_ok: true,
    };
    store.set_tri_system_health(health.clone());
    assert_eq!(store.snapshot().tri_system_health, health);
}
