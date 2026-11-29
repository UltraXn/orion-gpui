//! Regresiones del QA-1 (y APIs pedidas por QA-4) sobre `orion-state`.

use orion_protocol::os::OsActionRequest;
use orion_protocol::telemetry::{DEFAULT_PSU_SAFE_CAP_W, GpuTelemetry};
use orion_protocol::tools::{ToolEventEntry, ToolExecutionStatus};
use orion_protocol::voice::{ConnectionStatus, ListeningMode, VoiceServerEvent};
use orion_state::{
    AudioLevelSample, BoundedRingBuffer, HudAction, HudInnerState, OrionHudStore, PendingOsAction,
    WaveformState,
};
use serde_json::json;

fn status(state: &str, voice: Option<&str>) -> VoiceServerEvent {
    VoiceServerEvent::Status {
        state: state.to_string(),
        model: None,
        voice: voice.map(str::to_string),
        sample_rate_in: None,
        sample_rate_out: None,
    }
}

// --- Q1-02 ---

#[test]
fn q1_02_voice_updated_keeps_connection_connected() {
    let store = OrionHudStore::new();
    store.apply_voice_event(status("connected", Some("Fenrir")));
    assert_eq!(store.snapshot().connection, ConnectionStatus::Connected);

    store.apply_voice_event(status("voice_updated", Some("Puck")));
    let snap = store.snapshot();
    assert_eq!(snap.connection, ConnectionStatus::Connected);
    assert_eq!(snap.voice, "Puck");
}

#[test]
fn q1_02_known_gateway_states_still_update_connection() {
    let store = OrionHudStore::new();
    store.apply_voice_event(status("connected", None));
    store.apply_voice_event(status("reconnecting", None));
    assert_eq!(store.snapshot().connection, ConnectionStatus::Reconnecting);
    store.apply_voice_event(status("error: boom", None));
    assert!(matches!(
        store.snapshot().connection,
        ConnectionStatus::Failed { .. }
    ));
}

// --- Q1-05 ---

#[test]
fn q1_05_confirmation_token_is_redacted_in_debug() {
    let token = "fake_confirmation_token_6789";
    let store = OrionHudStore::new();
    store.add_pending_action(PendingOsAction::new(
        token,
        OsActionRequest::SendHotkey {
            keys: vec!["Alt".into(), "F4".into()],
        },
        "Cerrar ventana",
        1.0,
    ));

    let snap_dbg = format!("{:?}", store.snapshot());
    assert!(!snap_dbg.contains(token), "snapshot Debug filtró el token");
    assert!(snap_dbg.contains("[REDACTED]"));

    let inner_dbg = format!("{:?}", *store.read());
    assert!(
        !inner_dbg.contains(token),
        "HudInnerState Debug filtró el token"
    );

    let action_dbg = format!("{:?}", HudAction::ResolvePendingAction(token.to_string()));
    assert!(
        !action_dbg.contains(token),
        "HudAction Debug filtró el token"
    );

    // La comparación sigue funcionando.
    assert!(store.resolve_pending_action(token).is_some());
}

// --- Q1-06 ---

#[test]
fn q1_06_tool_call_status_is_derived_from_result() {
    let mut state = HudInnerState::default();
    let cases = [
        (json!(null), ToolExecutionStatus::Success),
        (json!({"error": "boom"}), ToolExecutionStatus::Failed),
        (json!({"ok": false}), ToolExecutionStatus::Failed),
        (
            json!({"error": null, "data": 1}),
            ToolExecutionStatus::Success,
        ),
        (json!({"health": 100}), ToolExecutionStatus::Success),
    ];
    for (i, (result, expected)) in cases.into_iter().enumerate() {
        state.reduce_tool_call(format!("t_{i}"), json!({}), result.clone(), i as f64);
        let entry = state.tool_entries.newest().unwrap();
        assert_eq!(entry.status, expected, "result {result}");
        assert!(entry.status.is_terminal());
    }
}

// --- Q1-07 ---

#[test]
fn q1_07_telemetry_without_timestamp_is_stamped_on_receipt() {
    let mut state = HudInnerState::default();
    let hw = GpuTelemetry {
        timestamp: 0.0,
        power_draw_w: 100.0,
        ..GpuTelemetry::default()
    };
    state.reduce_telemetry(hw, 1234.5);
    assert_eq!(state.telemetry.current().timestamp, 1234.5);
    assert_eq!(
        state.telemetry.history().newest().unwrap().timestamp,
        1234.5
    );

    // Un timestamp válido del emisor se respeta.
    let hw = GpuTelemetry {
        timestamp: 99.0,
        ..GpuTelemetry::default()
    };
    state.reduce_telemetry(hw, 2000.0);
    assert_eq!(state.telemetry.current().timestamp, 99.0);
}

// --- Q1-08 ---

#[test]
fn q1_08_nan_cap_does_not_disable_alert() {
    let store = OrionHudStore::new();
    store.update_telemetry(GpuTelemetry {
        power_draw_w: 300.0,
        psu_safe_cap_w: f32::NAN,
        power_cap_alert: false,
        ..GpuTelemetry::default()
    });
    let snap = store.snapshot();
    assert!(snap.telemetry.power_cap_alert);
    assert_eq!(snap.telemetry.psu_safe_cap_w, DEFAULT_PSU_SAFE_CAP_W);
    assert!(snap.is_over_psu_cap());
    assert!(snap.telemetry_history.last().unwrap().power_cap_alert);
}

// --- Q1-13 ---

#[test]
fn q1_13_unknown_event_does_not_bump_version() {
    let store = OrionHudStore::new();
    let before = store.version();
    let ev: VoiceServerEvent = serde_json::from_str(r#"{"type":"usage_metadata","x":1}"#).unwrap();
    store.apply_voice_event(ev);
    assert_eq!(store.version(), before);
}

// --- Q1-17 ---

#[test]
fn q1_17_deserialized_ring_enforces_capacity() {
    let ring: BoundedRingBuffer<i32> =
        serde_json::from_str(r#"{"items":[1,2,3,4],"capacity":2}"#).unwrap();
    assert_eq!(ring.len(), 2);
    assert_eq!(ring.to_vec(), vec![3, 4]);

    let mut zero: BoundedRingBuffer<i32> =
        serde_json::from_str(r#"{"items":[1,2],"capacity":0}"#).unwrap();
    assert_eq!(zero.capacity(), 1);
    assert_eq!(zero.to_vec(), vec![2]);
    zero.push(9);
    assert_eq!(zero.to_vec(), vec![9]);
}

// --- Q1-18 ---

#[test]
fn q1_18_nan_audio_values_are_zeroed() {
    let mut wf = WaveformState::with_bar_count(32);
    wf.update(&[f32::NAN; 32], None, 1.0);
    assert_eq!(wf.rms, 0.0);
    assert!(wf.bars.iter().all(|&b| b == 0.0));

    wf.update(&[0.5; 32], Some(f32::NAN), 2.0);
    assert_eq!(wf.rms, 0.0);

    wf.update(&[f32::INFINITY; 32], Some(f32::INFINITY), 3.0);
    assert!(wf.bars.iter().all(|b| b.is_finite()));
    assert!(wf.rms.is_finite());

    let s = AudioLevelSample::new(1.0, f32::NAN, f32::NAN);
    assert_eq!(s.rms, 0.0);
    assert_eq!(s.peak, 0.0);
}

// --- APIs nuevas para la app (QA-4) ---

#[test]
fn q4_set_voice_bumps_version_and_updates_voice() {
    let store = OrionHudStore::new();
    let v = store.version();
    store.set_voice("Aoede");
    assert_eq!(store.snapshot().voice, "Aoede");
    assert!(store.version() > v);
}

#[test]
fn q4_clear_interrupted_resets_flag() {
    let store = OrionHudStore::new();
    store.trigger_interrupted(None);
    assert!(store.snapshot().is_interrupted);
    store.clear_interrupted();
    assert!(!store.snapshot().is_interrupted);
}

#[test]
fn q4_status_summary_and_snapshot_if_newer() {
    let store = OrionHudStore::new();
    store.set_listening_mode(ListeningMode::Muted);
    store.set_connection(ConnectionStatus::Connected);
    let summary = store.status_summary();
    assert_eq!(summary.version, store.version());
    assert_eq!(summary.connection, ConnectionStatus::Connected);
    assert_eq!(summary.listening_mode, ListeningMode::Muted);
    assert_eq!(summary.voice, "Fenrir");
    assert!(!summary.is_interrupted);

    let v = store.version();
    assert!(store.snapshot_if_newer(v).is_none());
    assert!(store.snapshot_if_newer(v - 1).is_some());
}

fn http_span(id: &str, name: &str, status: ToolExecutionStatus) -> ToolEventEntry {
    let mut e = ToolEventEntry::new(name, json!({}), 0.0);
    e.id = id.to_string();
    e.status = status;
    e
}

#[test]
fn q4_27_merge_tool_entries_by_id_in_chronological_order() {
    let store = OrionHudStore::new();
    store.push_tool_call("ws_tool", json!({}), json!({"ok": true}));

    // Python devuelve `ts DESC`: lo más nuevo primero.
    let added = store.merge_tool_entries(vec![
        http_span("s2", "newer", ToolExecutionStatus::Running),
        http_span("s1", "older", ToolExecutionStatus::Success),
    ]);
    assert_eq!(added, 2);
    let names: Vec<_> = store
        .snapshot()
        .tool_entries
        .iter()
        .map(|e| e.name.clone())
        .collect();
    assert_eq!(names, vec!["ws_tool", "older", "newer"]);

    // Repetir el mismo poll no duplica; una actualización de estado se aplica en sitio.
    let v = store.version();
    let changed = store.merge_tool_entries(vec![
        http_span("s2", "newer", ToolExecutionStatus::Success),
        http_span("s1", "older", ToolExecutionStatus::Success),
    ]);
    assert_eq!(changed, 1);
    let snap = store.snapshot();
    assert_eq!(snap.tool_entries.len(), 3);
    assert_eq!(snap.tool_entries[2].status, ToolExecutionStatus::Success);
    assert!(store.version() > v);

    // Sin cambios: no sube la versión. Las entradas sin id se ignoran.
    let v = store.version();
    assert_eq!(
        store.merge_tool_entries(vec![
            http_span("s1", "older", ToolExecutionStatus::Success),
            http_span("", "anon", ToolExecutionStatus::Success),
        ]),
        0
    );
    assert_eq!(store.version(), v);
}
