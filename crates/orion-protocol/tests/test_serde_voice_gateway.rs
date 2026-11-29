use orion_protocol::{
    ConnectionStatus, DEFAULT_PSU_SAFE_CAP_W, DesktopHudPayload, GpuTelemetry, ListeningMode,
    MOOD_EMOJIS, MoodSnapshot, MoodType, OsActionRequest, OsActionResult, RedactedToken,
    TelemetrySource, ToolEventEntry, ToolExecutionStatus, TranscriptEntry, UiElementNode, UiRect,
    VOICE_GATEWAY_SAMPLE_RATE_IN, VOICE_GATEWAY_SAMPLE_RATE_OUT, VoiceClientCommand,
    VoiceServerEvent, WindowInfo,
};
use serde_json::json;

#[test]
fn test_voice_gateway_status_event_roundtrip() {
    let raw_json = r#"{
        "type": "status",
        "state": "connected",
        "model": "gemini-3.8-live",
        "voice": "Fenrir",
        "sample_rate_in": 16000,
        "sample_rate_out": 24000
    }"#;

    let event: VoiceServerEvent = serde_json::from_str(raw_json).expect("deserialize status");
    match &event {
        VoiceServerEvent::Status {
            state,
            model,
            voice,
            sample_rate_in,
            sample_rate_out,
        } => {
            assert_eq!(state, "connected");
            assert_eq!(model.as_deref(), Some("gemini-3.8-live"));
            assert_eq!(voice.as_deref(), Some("Fenrir"));
            assert_eq!(*sample_rate_in, Some(16000));
            assert_eq!(*sample_rate_out, Some(24000));
        }
        _ => panic!("Expected Status event"),
    }

    let serialized = serde_json::to_string(&event).expect("serialize status");
    let back: VoiceServerEvent = serde_json::from_str(&serialized).expect("roundtrip status");
    assert_eq!(event, back);
}

#[test]
fn test_voice_gateway_voice_updated_status() {
    let raw_json = r#"{
        "type": "status",
        "state": "voice_updated",
        "voice": "Puck"
    }"#;

    let event: VoiceServerEvent = serde_json::from_str(raw_json).expect("deserialize status");
    match &event {
        VoiceServerEvent::Status { state, voice, .. } => {
            assert_eq!(state, "voice_updated");
            assert_eq!(voice.as_deref(), Some("Puck"));
        }
        _ => panic!("Expected Status event"),
    }
}

#[test]
fn test_voice_gateway_transcription_event() {
    let raw_json = r#"{
        "type": "transcription",
        "speaker": "Orion",
        "text": "Hola Nero, probando el gateway."
    }"#;

    let event: VoiceServerEvent =
        serde_json::from_str(raw_json).expect("deserialize transcription");
    match &event {
        VoiceServerEvent::Transcription { speaker, text } => {
            assert_eq!(speaker, "Orion");
            assert_eq!(text, "Hola Nero, probando el gateway.");
        }
        _ => panic!("Expected Transcription event"),
    }

    let serialized = serde_json::to_string(&event).expect("serialize");
    let back: VoiceServerEvent = serde_json::from_str(&serialized).expect("roundtrip");
    assert_eq!(event, back);
}

#[test]
fn test_voice_gateway_interrupted_event() {
    let raw_json = r#"{"type": "interrupted"}"#;
    let event: VoiceServerEvent = serde_json::from_str(raw_json).expect("deserialize interrupted");
    assert_eq!(event, VoiceServerEvent::Interrupted { reason: None });

    let serialized = serde_json::to_string(&event).expect("serialize interrupted");
    assert_eq!(serialized, r#"{"type":"interrupted"}"#);
}

#[test]
fn test_voice_gateway_tool_call_event() {
    let raw_json = r#"{
        "type": "tool_call",
        "name": "get_hardware_status",
        "args": {"detailed": true},
        "result": {"temperature_c": 65, "power_draw_w": 180.5}
    }"#;

    let event: VoiceServerEvent = serde_json::from_str(raw_json).expect("deserialize tool_call");
    match &event {
        VoiceServerEvent::ToolCall { name, args, result } => {
            assert_eq!(name, "get_hardware_status");
            assert_eq!(args["detailed"], true);
            assert_eq!(result["temperature_c"], 65);
        }
        _ => panic!("Expected ToolCall"),
    }

    let serialized = serde_json::to_string(&event).expect("serialize tool_call");
    let back: VoiceServerEvent = serde_json::from_str(&serialized).expect("roundtrip tool_call");
    assert_eq!(event, back);
}

#[test]
fn test_voice_gateway_turn_complete_event() {
    let raw_json = r#"{"type": "turn_complete"}"#;
    let event: VoiceServerEvent =
        serde_json::from_str(raw_json).expect("deserialize turn_complete");
    assert_eq!(event, VoiceServerEvent::TurnComplete);

    let serialized = serde_json::to_string(&event).expect("serialize turn_complete");
    assert_eq!(serialized, r#"{"type":"turn_complete"}"#);
}

#[test]
fn test_voice_gateway_pong_event() {
    let raw_json = r#"{"type": "pong", "timestamp": 1731456789.5}"#;
    let event: VoiceServerEvent = serde_json::from_str(raw_json).expect("deserialize pong");
    assert_eq!(
        event,
        VoiceServerEvent::Pong {
            timestamp: 1731456789.5
        }
    );

    let serialized = serde_json::to_string(&event).expect("serialize pong");
    let back: VoiceServerEvent = serde_json::from_str(&serialized).expect("roundtrip pong");
    assert_eq!(event, back);
}

#[test]
fn test_voice_client_commands() {
    let ping = VoiceClientCommand::Ping;
    assert_eq!(serde_json::to_string(&ping).unwrap(), r#"{"type":"ping"}"#);

    let interrupt = VoiceClientCommand::Interrupt;
    assert_eq!(
        serde_json::to_string(&interrupt).unwrap(),
        r#"{"type":"interrupt"}"#
    );

    let config = VoiceClientCommand::Config {
        voice: "Fenrir".to_string(),
    };
    assert_eq!(
        serde_json::to_string(&config).unwrap(),
        r#"{"type":"config","voice":"Fenrir"}"#
    );

    let from_json: VoiceClientCommand =
        serde_json::from_str(r#"{"type":"config","voice":"Puck"}"#).unwrap();
    assert_eq!(
        from_json,
        VoiceClientCommand::Config {
            voice: "Puck".into()
        }
    );
}

#[test]
fn test_mood_types_and_unknown_fallback() {
    let test_cases = [
        ("FOCUS", MoodType::Focus, "🧠"),
        ("CHILL", MoodType::Chill, "☕"),
        ("SARCASTIC", MoodType::Sarcastic, "🃏"),
        ("EXHAUSTED", MoodType::Exhausted, "🔋"),
        ("SENTINEL", MoodType::Sentinel, "🛡️"),
        ("CREATIVE", MoodType::Creative, "💡"),
        ("SUPPORT", MoodType::Support, "🧭"),
    ];

    for (raw_str, expected_variant, expected_emoji) in test_cases {
        let json_str = format!("\"{}\"", raw_str);
        let parsed: MoodType = serde_json::from_str(&json_str).expect("deserialize canonical mood");
        assert_eq!(parsed, expected_variant);
        assert_eq!(parsed.as_str(), raw_str);
        assert_eq!(parsed.default_emoji(), expected_emoji);
        assert!(parsed.is_canonical());

        let re_serialized = serde_json::to_string(&parsed).expect("serialize canonical mood");
        assert_eq!(re_serialized, json_str);
    }

    // Fallback unknown mood
    let unknown_json = "\"PHILOSOPHICAL\"";
    let parsed_unknown: MoodType = serde_json::from_str(unknown_json).expect("deserialize unknown");
    assert_eq!(
        parsed_unknown,
        MoodType::Unknown("PHILOSOPHICAL".to_string())
    );
    assert_eq!(parsed_unknown.as_str(), "PHILOSOPHICAL");
    assert_eq!(parsed_unknown.default_emoji(), "✨");
    assert!(!parsed_unknown.is_canonical());

    let re_serialized_unknown = serde_json::to_string(&parsed_unknown).unwrap();
    assert_eq!(re_serialized_unknown, unknown_json);

    // Verify MOOD_EMOJIS slice has all 7 entries
    assert_eq!(MOOD_EMOJIS.len(), 7);
}

#[test]
fn test_mood_snapshot_deserialization_with_aliases() {
    let python_style_json = r#"{
        "current_mood": "SARCASTIC",
        "emoji": "🃏",
        "energy": 0.75,
        "patience": 0.85,
        "sarcasm": 0.95,
        "manual_override": true,
        "last_interaction_ts": 1731456789.123
    }"#;

    let snapshot: MoodSnapshot =
        serde_json::from_str(python_style_json).expect("deserialize snapshot");
    assert_eq!(snapshot.current_mood, MoodType::Sarcastic);
    assert_eq!(snapshot.emoji, "🃏");
    assert_eq!(snapshot.energy, 0.75);
    assert_eq!(snapshot.patience, 0.85);
    assert_eq!(snapshot.sarcasm, 0.95);
    assert!(snapshot.manual_override);
    assert_eq!(snapshot.updated_ts, 1731456789.123);
}

#[test]
fn test_gpu_telemetry_psu_alert_and_aliases() {
    let raw_telemetry = r#"{
        "gpu": "NVIDIA GeForce RTX 3080 Ti",
        "temperature_c": 68,
        "power_draw_w": 285.5,
        "power_limit_w": 350.0,
        "utilization_pct": 98,
        "vram_used_mb": 11200,
        "vram_total_mb": 12288,
        "power_cap_alert": true,
        "source": "local",
        "timestamp": 1731456789.0
    }"#;

    let mut telem: GpuTelemetry =
        serde_json::from_str(raw_telemetry).expect("deserialize telemetry");
    assert_eq!(telem.gpu_name, "NVIDIA GeForce RTX 3080 Ti");
    assert_eq!(telem.temperature_c, 68);
    assert_eq!(telem.power_draw_w, 285.5);
    assert_eq!(telem.psu_safe_cap_w, DEFAULT_PSU_SAFE_CAP_W);
    assert!(telem.is_over_psu_cap());
    assert!(telem.power_cap_alert);
    assert_eq!(telem.source, TelemetrySource::Local);

    let vram_pct = telem.vram_utilization_pct();
    assert!((vram_pct - 91.14).abs() < 0.1);

    // If power draw drops below 270W
    telem.power_draw_w = 210.0;
    telem.update_power_cap_alert();
    assert!(!telem.is_over_psu_cap());
    assert!(!telem.power_cap_alert);
}

#[test]
fn test_desktop_hud_payload_full_cycle() {
    let payload = DesktopHudPayload {
        mood: MoodSnapshot::new(MoodType::Focus, 1731456700.0),
        hardware: Some(GpuTelemetry {
            gpu_name: "NVIDIA GeForce RTX 3080 Ti".to_string(),
            temperature_c: 62,
            power_draw_w: 195.0,
            power_limit_w: 350.0,
            psu_safe_cap_w: 270.0,
            utilization_pct: 65,
            vram_used_mb: 8192,
            vram_total_mb: 12288,
            power_cap_alert: false,
            status: Some("nominal".to_string()),
            source: TelemetrySource::Local,
            timestamp: 1731456700.0,
        }),
        recent_tools: vec![
            ToolEventEntry::new("os_list_windows", json!({}), 1731456690.0).with_result(
                json!([{"title": "Visual Studio Code"}]),
                ToolExecutionStatus::Success,
            ),
        ],
        voice_gateway_connected: true,
        timestamp: 1731456700.0,
        ..DesktopHudPayload::default()
    };

    let serialized = serde_json::to_string_pretty(&payload).expect("serialize hud payload");
    let back: DesktopHudPayload =
        serde_json::from_str(&serialized).expect("deserialize hud payload");
    assert_eq!(payload, back);
    assert!(back.voice_gateway_connected);
    assert_eq!(back.recent_tools.len(), 1);
    assert_eq!(back.recent_tools[0].name, "os_list_windows");
    assert_eq!(back.recent_tools[0].status, ToolExecutionStatus::Success);
}

#[test]
fn test_os_computer_use_types_and_bounded_tree() {
    let rect = UiRect::new(100.0, 100.0, 800.0, 600.0);
    assert_eq!(rect.area(), 480000.0);
    assert!(rect.contains_point(150.0, 200.0));
    assert!(!rect.contains_point(50.0, 50.0));

    let window = WindowInfo {
        hwnd: 131244,
        title: "Terminal".to_string(),
        process_id: 4200,
        class_name: "ConsoleWindowClass".to_string(),
        is_foreground: true,
        rect: Some(rect),
    };
    let win_json = serde_json::to_string(&window).unwrap();
    let win_back: WindowInfo = serde_json::from_str(&win_json).unwrap();
    assert_eq!(window, win_back);

    // Deep element tree to test bounded truncation
    let mut root = UiElementNode::new("app_root", "Main Window", "Window");
    for i in 0..10 {
        let mut child = UiElementNode::new(format!("child_{i}"), format!("Panel {i}"), "Pane");
        for j in 0..5 {
            let grandchild =
                UiElementNode::new(format!("btn_{i}_{j}"), format!("Button {i}.{j}"), "Button");
            child.children.push(grandchild);
        }
        root.children.push(child);
    }

    assert_eq!(root.node_count(), 1 + 10 + 50); // 61 nodes
    assert_eq!(root.max_depth(), 3);

    // Find operations
    assert!(root.find_by_automation_id("btn_3_2").is_some());
    assert!(root.find_by_name("button 3.2").is_some());
    assert!(root.find_by_automation_id("non_existent").is_none());

    // Truncate to max_depth = 2, max_nodes = 5
    root.truncate_bounds(2, 5);
    assert!(root.node_count() <= 5);
    assert!(root.max_depth() <= 2);

    // OS Action Requests
    let requests = vec![
        OsActionRequest::ListWindows,
        OsActionRequest::FocusWindow {
            hwnd: Some(131244),
            title: Some("Terminal".into()),
        },
        OsActionRequest::InspectUiTree {
            max_depth: Some(4),
            max_nodes: Some(100),
        },
        OsActionRequest::InvokeElement {
            automation_id_or_name: "btn_save".into(),
            window: Some("Notepad".into()),
        },
        OsActionRequest::SetElementValue {
            automation_id_or_name: "edit_search".into(),
            value: "test search".into(),
        },
        OsActionRequest::SendHotkey {
            keys: vec!["Ctrl".into(), "S".into()],
        },
    ];

    for req in requests {
        let json_str = serde_json::to_string(&req).expect("serialize action request");
        let back: OsActionRequest =
            serde_json::from_str(&json_str).expect("deserialize action request");
        assert_eq!(req, back);
    }

    // OS Action Result outcomes
    let res_ok = OsActionResult::ok("Window focused", Some(json!({"hwnd": 131244})));
    assert!(res_ok.success);
    assert!(!res_ok.requires_confirmation);

    let res_gate =
        OsActionResult::confirmation_required("fake_token_abc123", "Alt+F4 requires confirmation");
    assert!(!res_gate.success);
    assert!(res_gate.requires_confirmation);
    assert_eq!(
        res_gate.confirmation_token.as_deref(),
        Some("fake_token_abc123")
    );
}

#[test]
fn test_listening_mode_and_connection_status() {
    assert_eq!(ListeningMode::default(), ListeningMode::Continuous);
    assert_eq!(ListeningMode::PushToTalk.as_str(), "push_to_talk");
    assert_eq!(ListeningMode::Muted.as_str(), "muted");

    let modes = [
        ListeningMode::Continuous,
        ListeningMode::PushToTalk,
        ListeningMode::Muted,
    ];
    for m in modes {
        let s = serde_json::to_string(&m).unwrap();
        let back: ListeningMode = serde_json::from_str(&s).unwrap();
        assert_eq!(m, back);
    }

    assert_eq!(ConnectionStatus::default(), ConnectionStatus::Disconnected);
    assert!(!ConnectionStatus::Disconnected.is_connected());
    assert!(ConnectionStatus::Connected.is_connected());
    assert!(ConnectionStatus::Connecting.is_active());
    assert!(ConnectionStatus::Reconnecting.is_active());

    let failed = ConnectionStatus::Failed {
        error: "Connection refused".into(),
    };
    let failed_json = serde_json::to_string(&failed).unwrap();
    let failed_back: ConnectionStatus = serde_json::from_str(&failed_json).unwrap();
    assert_eq!(failed, failed_back);

    let transcript = TranscriptEntry::new("User", "Hello Orion", 1731456789.0).with_id("t_1");
    let tr_json = serde_json::to_string(&transcript).unwrap();
    let tr_back: TranscriptEntry = serde_json::from_str(&tr_json).unwrap();
    assert_eq!(transcript, tr_back);
}

#[test]
fn test_exact_py_hud_bridge_payload() {
    let raw = r#"{
      "mood": {
        "current_mood": "CHILL",
        "emoji": "☕",
        "energy": 0.85,
        "patience": 0.90,
        "sarcasm": 0.70,
        "last_interaction_ts": 1731460000.0,
        "manual_override": false
      },
      "hardware": {
        "gpu": "NVIDIA GeForce RTX 3080 Ti",
        "temperature_c": 64,
        "power_draw_w": 210.5,
        "psu_safe_cap_w": 270.0,
        "power_cap_alert": false,
        "vram_used_mb": 6144,
        "vram_total_mb": 12288,
        "utilization_pct": 72,
        "status": "nominal"
      },
      "recent_tools": [
        {
          "span_id": "span_38",
          "trace_id": "trace_1",
          "parent_id": null,
          "node": "AGY-IDE",
          "caller": "discord",
          "kind": "tool",
          "name": "tool_38",
          "status": "ok",
          "ts": "2026-11-13T00:00:38.000Z",
          "duration_ms": 12.5,
          "error_type": null,
          "error_msg": null,
          "attrs": {}
        }
      ],
      "timestamp": 1731460000.123
    }"#;

    let payload: DesktopHudPayload =
        serde_json::from_str(raw).expect("deserialize exact py_hud_bridge payload");
    assert_eq!(payload.mood.current_mood, MoodType::Chill);
    assert_eq!(payload.mood.emoji, "☕");
    assert_eq!(payload.mood.updated_ts, 1731460000.0);
    let hw = payload.hardware.expect("hardware telemetry");
    assert_eq!(hw.gpu_name, "NVIDIA GeForce RTX 3080 Ti");
    assert_eq!(hw.temperature_c, 64);
    assert_eq!(hw.power_draw_w, 210.5);
    assert_eq!(hw.psu_safe_cap_w, 270.0);
    assert!(!hw.power_cap_alert);
    assert_eq!(hw.status.as_deref(), Some("nominal"));
    assert_eq!(payload.recent_tools.len(), 1);
    let tool = &payload.recent_tools[0];
    assert_eq!(tool.id, "span_38");
    assert_eq!(tool.name, "tool_38");
    assert_eq!(tool.status, ToolExecutionStatus::Success);
    assert_eq!(tool.duration_ms, Some(12.5));
    assert_eq!(
        tool.timestamp_str.as_deref(),
        Some("2026-11-13T00:00:38.000Z")
    );
    assert_eq!(tool.trace_id.as_deref(), Some("trace_1"));
    assert_eq!(tool.node.as_deref(), Some("AGY-IDE"));
    assert_eq!(tool.caller.as_deref(), Some("discord"));
    assert_eq!(tool.kind.as_deref(), Some("tool"));
}

#[test]
fn test_token_redaction_in_debug() {
    let fake_token = "fake_auth_secret_777";
    let action_res = OsActionResult::confirmation_required(fake_token, "Reboot system");
    let debug_out = format!("{action_res:?}");
    assert!(
        debug_out.contains("[REDACTED]"),
        "Expected debug output to mask confirmation token: {debug_out}"
    );
    assert!(
        !debug_out.contains(fake_token),
        "Debug output leaked sensitive token: {debug_out}"
    );

    let redacted_token = RedactedToken::new(fake_token);
    assert_eq!(format!("{redacted_token:?}"), "[REDACTED]");
    assert_eq!(format!("{redacted_token}"), "[REDACTED]");
    assert_eq!(redacted_token.expose_secret(), fake_token);
}

#[test]
fn test_voice_client_command_unknown_fallback() {
    let raw = r#"{"type":"experimental_custom_command","param":"value"}"#;
    let parsed: VoiceClientCommand =
        serde_json::from_str(raw).expect("deserialize unknown voice client command");
    assert_eq!(parsed, VoiceClientCommand::Unknown);
}

#[test]
fn test_gpu_telemetry_alternate_raw_aliases() {
    let raw = r#"{
        "gpu": "NVIDIA GeForce RTX 3080 Ti",
        "temperature": 71,
        "power_w": 268.4,
        "utilization": 88,
        "memory_used": 10240,
        "memory_total": 12288
    }"#;

    let telem: GpuTelemetry =
        serde_json::from_str(raw).expect("deserialize raw telemetry with alternate aliases");
    assert_eq!(telem.gpu_name, "NVIDIA GeForce RTX 3080 Ti");
    assert_eq!(telem.temperature_c, 71);
    assert_eq!(telem.power_draw_w, 268.4);
    assert_eq!(telem.utilization_pct, 88);
    assert_eq!(telem.vram_used_mb, 10240);
    assert_eq!(telem.vram_total_mb, 12288);
    assert_eq!(telem.psu_safe_cap_w, DEFAULT_PSU_SAFE_CAP_W);
    assert!(!telem.is_over_psu_cap());
}

#[test]
fn test_desktop_hud_payload_with_extended_tool_spans() {
    let mut entry = ToolEventEntry::new("search_vault", json!({"query": "gpui"}), 1731456800.0);
    entry.id = "span_99".to_string();
    entry.trace_id = Some("trace_abc".to_string());
    entry.parent_id = Some("span_parent".to_string());
    entry.node = Some("AGY-IDE".to_string());
    entry.caller = Some("voice".to_string());
    entry.kind = Some("tool".to_string());
    entry.error_type = None;
    entry.duration_ms = Some(45.2);
    entry.status = ToolExecutionStatus::Success;

    let payload = DesktopHudPayload {
        mood: MoodSnapshot::new(MoodType::Creative, 1731456800.0),
        hardware: None,
        recent_tools: vec![entry],
        voice_gateway_connected: true,
        timestamp: 1731456800.0,
        ..DesktopHudPayload::default()
    };

    let serialized = serde_json::to_string(&payload).expect("serialize hud payload");
    let back: DesktopHudPayload = serde_json::from_str(&serialized).expect("roundtrip hud payload");
    assert_eq!(payload, back);
    assert_eq!(back.recent_tools[0].trace_id.as_deref(), Some("trace_abc"));
    assert_eq!(back.recent_tools[0].kind.as_deref(), Some("tool"));
}

#[test]
fn test_voice_gateway_sample_rate_constants() {
    assert_eq!(VOICE_GATEWAY_SAMPLE_RATE_IN, 16_000);
    assert_eq!(VOICE_GATEWAY_SAMPLE_RATE_OUT, 24_000);
}
