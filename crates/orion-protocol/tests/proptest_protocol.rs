use orion_protocol::{
    ApprovalDecisionOutcome, CodingJobSummary, ConnectionStatus, DesktopHudPayload, GpuTelemetry,
    ListeningMode, MoodSnapshot, MoodType, OsActionRequest, OsActionResult, RedactedToken,
    RemoteApprovalItem, TelemetrySource, ToolEventEntry, ToolExecutionStatus, TranscriptEntry,
    UiElementNode, UiRect, VoiceClientCommand, VoiceServerEvent, WindowInfo,
};
use proptest::prelude::*;
use serde_json::json;

fn finite_f64() -> impl Strategy<Value = f64> {
    (-1_000_000_000i64..=1_000_000_000i64).prop_map(|v| v as f64 * 0.125)
}

fn finite_f32() -> impl Strategy<Value = f32> {
    (-1_000_000i32..=1_000_000i32).prop_map(|v| v as f32 * 0.125)
}

fn mood_type_strategy() -> impl Strategy<Value = MoodType> {
    prop_oneof![
        Just(MoodType::Focus),
        Just(MoodType::Chill),
        Just(MoodType::Sarcastic),
        Just(MoodType::Exhausted),
        Just(MoodType::Sentinel),
        Just(MoodType::Creative),
        Just(MoodType::Support),
    ]
}

fn mood_snapshot_strategy() -> impl Strategy<Value = MoodSnapshot> {
    (
        mood_type_strategy(),
        ".{0,8}",
        0u8..=8,
        0u8..=8,
        0u8..=8,
        any::<bool>(),
        finite_f64(),
    )
        .prop_map(
            |(current_mood, emoji, energy, patience, sarcasm, manual_override, updated_ts)| {
                MoodSnapshot {
                    current_mood,
                    emoji,
                    energy: energy as f32 * 0.125,
                    patience: patience as f32 * 0.125,
                    sarcasm: sarcasm as f32 * 0.125,
                    manual_override,
                    updated_ts,
                }
            },
        )
}

fn telemetry_source_strategy() -> impl Strategy<Value = TelemetrySource> {
    prop_oneof![Just(TelemetrySource::Local), Just(TelemetrySource::Remote)]
}

fn gpu_telemetry_strategy() -> impl Strategy<Value = GpuTelemetry> {
    (
        "[A-Za-z0-9 _-]{0,32}",
        0u32..150,
        0u32..8000,
        0u32..8000,
        400u32..9600,
        0u32..=100,
        0u32..=49152,
        0u32..=49152,
        any::<bool>(),
        proptest::option::of("[a-z_]{1,16}"),
        telemetry_source_strategy(),
        finite_f64(),
    )
        .prop_map(
            |(
                gpu_name,
                temperature_c,
                power_draw_w,
                power_limit_w,
                psu_safe_cap_w,
                utilization_pct,
                vram_used_mb,
                vram_total_mb,
                power_cap_alert,
                status,
                source,
                timestamp,
            )| GpuTelemetry {
                gpu_name,
                temperature_c,
                power_draw_w: power_draw_w as f32 * 0.125,
                power_limit_w: power_limit_w as f32 * 0.125,
                psu_safe_cap_w: psu_safe_cap_w as f32 * 0.125,
                utilization_pct,
                vram_used_mb,
                vram_total_mb,
                power_cap_alert,
                status,
                source,
                timestamp,
            },
        )
}

fn tool_status_strategy() -> impl Strategy<Value = ToolExecutionStatus> {
    prop_oneof![
        Just(ToolExecutionStatus::Pending),
        Just(ToolExecutionStatus::Running),
        Just(ToolExecutionStatus::Success),
        Just(ToolExecutionStatus::Failed),
        Just(ToolExecutionStatus::Blocked),
    ]
}

fn tool_event_strategy() -> impl Strategy<Value = ToolEventEntry> {
    (
        "[a-z0-9_-]{0,16}",
        "[a-z0-9_-]{1,24}",
        any::<bool>(),
        tool_status_strategy(),
        proptest::option::of((0u64..1_000_000).prop_map(|v| v as f64 * 0.125)),
        finite_f64(),
    )
        .prop_map(
            |(id, name, flag, status, duration_ms, timestamp)| ToolEventEntry {
                id,
                name,
                args: json!({ "flag": flag }),
                result: Some(json!({ "ok": true })),
                status,
                duration_ms,
                timestamp_str: None,
                error_msg: None,
                timestamp,
                trace_id: None,
                parent_id: None,
                node: None,
                caller: None,
                kind: None,
                error_type: None,
            },
        )
}

fn voice_client_command_strategy() -> impl Strategy<Value = VoiceClientCommand> {
    prop_oneof![
        Just(VoiceClientCommand::Ping),
        Just(VoiceClientCommand::Interrupt),
        "[A-Za-z0-9_-]{1,24}".prop_map(|voice| VoiceClientCommand::Config { voice }),
    ]
}

fn voice_server_event_strategy() -> impl Strategy<Value = VoiceServerEvent> {
    prop_oneof![
        (
            "[a-z_]{1,16}",
            proptest::option::of("[a-z0-9.-]{1,16}"),
            proptest::option::of("[A-Za-z]{1,16}"),
            proptest::option::of(8_000u32..=48_000),
            proptest::option::of(8_000u32..=48_000),
        )
            .prop_map(|(state, model, voice, sample_rate_in, sample_rate_out)| {
                VoiceServerEvent::Status {
                    state,
                    model,
                    voice,
                    sample_rate_in,
                    sample_rate_out,
                }
            }),
        ("[A-Za-z]{1,12}", ".{0,64}")
            .prop_map(|(speaker, text)| VoiceServerEvent::Transcription { speaker, text }),
        proptest::option::of(".{0,32}").prop_map(|reason| VoiceServerEvent::Interrupted { reason }),
        ("[a-z_]{1,20}", any::<i64>()).prop_map(|(name, v)| VoiceServerEvent::ToolCall {
            name,
            args: json!({ "v": v }),
            result: json!({ "ok": true }),
        }),
        Just(VoiceServerEvent::TurnComplete),
        finite_f64().prop_map(|timestamp| VoiceServerEvent::Pong { timestamp }),
    ]
}

fn os_action_request_strategy() -> impl Strategy<Value = OsActionRequest> {
    prop_oneof![
        Just(OsActionRequest::ListWindows),
        (
            proptest::option::of(any::<u64>()),
            proptest::option::of(".{0,24}")
        )
            .prop_map(|(hwnd, title)| OsActionRequest::FocusWindow { hwnd, title }),
        (
            proptest::option::of(1usize..16),
            proptest::option::of(1usize..256)
        )
            .prop_map(|(max_depth, max_nodes)| OsActionRequest::InspectUiTree {
                max_depth,
                max_nodes,
            }),
        ("[A-Za-z0-9_]{1,16}", proptest::option::of(".{0,16}")).prop_map(
            |(automation_id_or_name, window)| OsActionRequest::InvokeElement {
                automation_id_or_name,
                window,
            }
        ),
        ("[A-Za-z0-9_]{1,16}", ".{0,32}").prop_map(|(automation_id_or_name, value)| {
            OsActionRequest::SetElementValue {
                automation_id_or_name,
                value,
            }
        }),
        prop::collection::vec("[A-Za-z0-9]{1,8}", 1..6)
            .prop_map(|keys| OsActionRequest::SendHotkey { keys }),
    ]
}

fn ui_element_tree_strategy() -> impl Strategy<Value = UiElementNode> {
    let leaf = (
        "[a-z0-9_]{0,12}",
        ".{0,16}",
        "[A-Za-z]{1,12}",
        any::<bool>(),
        any::<bool>(),
    )
        .prop_map(
            |(automation_id, name, control_type, is_enabled, is_password)| UiElementNode {
                automation_id,
                name,
                control_type,
                bounding_rect: Some(UiRect::new(0.0, 0.0, 100.0, 24.0)),
                is_enabled,
                is_password,
                supported_patterns: vec!["Invoke".to_string()],
                children: Vec::new(),
            },
        );
    leaf.prop_recursive(4, 24, 3, |inner| {
        (
            "[a-z0-9_]{0,12}",
            ".{0,16}",
            "[A-Za-z]{1,12}",
            prop::collection::vec(inner, 0..3),
        )
            .prop_map(
                |(automation_id, name, control_type, children)| UiElementNode {
                    automation_id,
                    name,
                    control_type,
                    bounding_rect: None,
                    is_enabled: true,
                    is_password: false,
                    supported_patterns: Vec::new(),
                    children,
                },
            )
    })
}

proptest! {
    #[test]
    fn prop_protocol_json_roundtrips(
        mood in mood_snapshot_strategy(),
        telemetry in gpu_telemetry_strategy(),
        tool in tool_event_strategy(),
        cmd in voice_client_command_strategy(),
        ev in voice_server_event_strategy(),
        os_req in os_action_request_strategy(),
        rect_vals in (finite_f64(), finite_f64(), finite_f64(), finite_f64()),
        secret in "[A-Za-z0-9_-]{8,32}",
    ) {
        let hud = DesktopHudPayload {
            mood: mood.clone(),
            hardware: Some(telemetry.clone()),
            recent_tools: vec![tool.clone()],
            voice_gateway_connected: true,
            timestamp: 1234.5,
            coding_jobs: vec![CodingJobSummary {
                job_id: "job-1".into(),
                goal: "Test".into(),
                backend: "local".into(),
                status: "running".into(),
                branch_name: Some("feat/pbt".into()),
                iterations_used: 2,
                updated_at: "2026-11-22T00:00:00Z".into(),
            }],
            pending_approvals: vec![RemoteApprovalItem {
                token_id: secret.clone(),
                source: "harness".into(),
                action_type: "bash".into(),
                summary: "run".into(),
                job_id: None,
                created_at: 100.0,
                ttl_secs: 60.0,
            }],
        };

        let hud_json = serde_json::to_string(&hud).unwrap();
        let hud_back: DesktopHudPayload = serde_json::from_str(&hud_json).unwrap();
        prop_assert_eq!(hud_back.mood, mood);
        prop_assert_eq!(hud_back.recent_tools, vec![tool]);
        prop_assert_eq!(hud_back.coding_jobs, hud.coding_jobs);
        prop_assert_eq!(hud_back.pending_approvals, hud.pending_approvals);

        let tel_json = serde_json::to_string(&telemetry).unwrap();
        let tel_back: GpuTelemetry = serde_json::from_str(&tel_json).unwrap();
        prop_assert_eq!(tel_back.gpu_name, telemetry.gpu_name);
        prop_assert_eq!(tel_back.temperature_c, telemetry.temperature_c);
        prop_assert_eq!(tel_back.source, telemetry.source);

        let cmd_json = serde_json::to_string(&cmd).unwrap();
        let cmd_back: VoiceClientCommand = serde_json::from_str(&cmd_json).unwrap();
        prop_assert_eq!(cmd_back, cmd);

        let ev_json = serde_json::to_string(&ev).unwrap();
        let ev_back: VoiceServerEvent = serde_json::from_str(&ev_json).unwrap();
        prop_assert_eq!(ev_back, ev);

        let req_json = serde_json::to_string(&os_req).unwrap();
        let req_back: OsActionRequest = serde_json::from_str(&req_json).unwrap();
        prop_assert_eq!(req_back, os_req);

        let res = OsActionResult::confirmation_required(secret.clone(), "approve");
        let res_dbg = format!("{res:?}");
        prop_assert!(!res_dbg.contains(&secret));
        let res_back: OsActionResult = serde_json::from_str(&serde_json::to_string(&res).unwrap()).unwrap();
        prop_assert_eq!(res_back, res);

        let tok = RedactedToken::new(secret.clone());
        let tok_dbg = format!("{tok:?}");
        let tok_disp = format!("{tok}");
        prop_assert!(!tok_dbg.contains(&secret));
        prop_assert!(!tok_disp.contains(&secret));

        let rect = UiRect::new(rect_vals.0, rect_vals.1, rect_vals.2, rect_vals.3);
        let rect_back: UiRect = serde_json::from_str(&serde_json::to_string(&rect).unwrap()).unwrap();
        prop_assert_eq!(rect_back, rect);
    }

    #[test]
    fn prop_protocol_enum_and_transcript_roundtrips(
        mode in prop_oneof![
            Just(ListeningMode::Continuous),
            Just(ListeningMode::PushToTalk),
            Just(ListeningMode::Muted),
        ],
        conn in prop_oneof![
            Just(ConnectionStatus::Disconnected),
            Just(ConnectionStatus::Connecting),
            Just(ConnectionStatus::Connected),
            Just(ConnectionStatus::Reconnecting),
            ".{0,24}".prop_map(|error| ConnectionStatus::Failed { error }),
        ],
        outcome in prop_oneof![
            Just(ApprovalDecisionOutcome::Applied),
            Just(ApprovalDecisionOutcome::Conflict),
            Just(ApprovalDecisionOutcome::Expired),
            Just(ApprovalDecisionOutcome::NotFound),
        ],
        speaker in ".{0,16}",
        text in ".{0,64}",
        ts in finite_f64(),
        hwnd in any::<u64>(),
    ) {
        let mode_back: ListeningMode = serde_json::from_str(&serde_json::to_string(&mode).unwrap()).unwrap();
        prop_assert_eq!(mode_back, mode);

        let conn_back: ConnectionStatus = serde_json::from_str(&serde_json::to_string(&conn).unwrap()).unwrap();
        prop_assert_eq!(conn_back, conn);

        let out_back: ApprovalDecisionOutcome = serde_json::from_str(&serde_json::to_string(&outcome).unwrap()).unwrap();
        prop_assert_eq!(out_back, outcome);

        let tr = TranscriptEntry::new(speaker, text, ts).with_id("t1");
        let tr_back: TranscriptEntry = serde_json::from_str(&serde_json::to_string(&tr).unwrap()).unwrap();
        prop_assert_eq!(tr_back, tr);

        let win = WindowInfo::new(hwnd, "Title");
        let win_back: WindowInfo = serde_json::from_str(&serde_json::to_string(&win).unwrap()).unwrap();
        prop_assert_eq!(win_back, win);
    }

    #[test]
    fn prop_adversarial_malformed_and_truncated_json_never_panics(
        raw in ".*",
        extra_key in "[a-z_]{1,16}",
        extreme_raw in prop_oneof![
            Just("1e308"),
            Just("-1e308"),
            Just("1e999"),
            Just("999999999999999999999999999999"),
            Just("null"),
            Just("\"not_a_number\""),
            Just("[1, 2, 3]"),
        ],
        prefix_len in 0usize..200,
    ) {
        let _ = serde_json::from_str::<DesktopHudPayload>(&raw);
        let _ = serde_json::from_str::<GpuTelemetry>(&raw);
        let _ = serde_json::from_str::<VoiceServerEvent>(&raw);
        let _ = serde_json::from_str::<VoiceClientCommand>(&raw);
        let _ = serde_json::from_str::<OsActionRequest>(&raw);
        let _ = serde_json::from_str::<MoodSnapshot>(&raw);
        let _ = serde_json::from_str::<ToolEventEntry>(&raw);
        let _ = raw.parse::<MoodType>();

        // Truncated valid payload never panics.
        let sample = serde_json::to_string(&DesktopHudPayload::default()).unwrap();
        let cut = sample
            .char_indices()
            .nth(prefix_len)
            .map_or(sample.len(), |(idx, _)| idx);
        let _ = serde_json::from_str::<DesktopHudPayload>(&sample[..cut]);

        // Lenient GpuTelemetry with unknown fields & extreme values never panics and enforces safe PSU cap.
        let weird_gpu = format!(
            concat!(
                "{{\"temperature\":{v},\"power_w\":{v},\"psu_safe_cap_w\":{v},",
                "\"utilization\":{v},\"memory_used\":{v},\"memory_total\":{v},",
                "\"power_cap_alert\":{v},\"source\":{v},\"{k}\":{v}}}"
            ),
            v = extreme_raw,
            k = extra_key,
        );
        if let Ok(parsed) = serde_json::from_str::<GpuTelemetry>(&weird_gpu) {
            prop_assert!(parsed.effective_psu_cap_w().is_finite() && parsed.effective_psu_cap_w() > 0.0);
        }
    }

    #[test]
    fn prop_ui_element_tree_truncate_bounds(
        mut tree in ui_element_tree_strategy(),
        max_depth in 1usize..=6,
        max_nodes in 1usize..=32,
        bad_f32 in finite_f32(),
    ) {
        let _ = bad_f32;
        tree.truncate_bounds(max_depth, max_nodes);
        prop_assert!(tree.max_depth() <= max_depth);
        prop_assert!(tree.node_count() <= max_nodes);
    }
}
