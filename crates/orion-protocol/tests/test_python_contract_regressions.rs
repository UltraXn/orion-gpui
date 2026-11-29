//! Regresiones del QA-1 contra el JSON real que emiten `desktop_hud.py`,
//! `telemetry/__init__.py` y `voice_gateway.py`.

use orion_protocol::{
    DEFAULT_PSU_SAFE_CAP_W, DesktopHudPayload, GpuTelemetry, OsActionRequest, TelemetrySource,
    ToolEventEntry, ToolExecutionStatus, VoiceServerEvent,
};

// --- Q1-01: alias + clave canónica a la vez (`normalized = dict(data)` en Python) ---

#[test]
fn q1_01_normalized_hardware_with_alias_and_canonical_keys_deserializes() {
    // [scratch A] de QA-1: heartbeat AGY con `power_w`/`temperature` + claves normalizadas.
    let raw = r#"{
        "power_w": 250.0,
        "temperature": 66,
        "temperature_c": 66,
        "power_draw_w": 250.0,
        "gpu": "NVIDIA GeForce RTX 3080 Ti",
        "psu_safe_cap_w": 270.0,
        "power_cap_alert": false,
        "vram_used_mb": 4000,
        "vram_total_mb": 12288,
        "utilization_pct": 40,
        "status": "nominal"
    }"#;
    let hw: GpuTelemetry = serde_json::from_str(raw).expect("alias + canónica debe deserializar");
    assert_eq!(hw.temperature_c, 66);
    assert_eq!(hw.power_draw_w, 250.0);
    assert_eq!(hw.gpu_name, "NVIDIA GeForce RTX 3080 Ti");
}

#[test]
fn q1_01_memory_alias_and_canonical_vram_deserializes() {
    // [scratch A2]
    let raw = r#"{"memory_used": 4000, "vram_used_mb": 4000, "memory_total": 12288, "vram_total_mb": 12288}"#;
    let hw: GpuTelemetry = serde_json::from_str(raw).expect("memory_* + vram_* debe deserializar");
    assert_eq!(hw.vram_used_mb, 4000);
    assert_eq!(hw.vram_total_mb, 12288);
}

#[test]
fn q1_01_canonical_key_wins_over_alias_and_gpu_name_over_gpu() {
    let raw = r#"{
        "gpu_name": "Canonical GPU",
        "gpu": "Alias GPU",
        "temperature_c": 70,
        "temperature": 10,
        "power_draw_w": 200.0,
        "power_w": 1.0,
        "power": 2.0,
        "utilization_pct": 90,
        "utilization": 5
    }"#;
    let hw: GpuTelemetry = serde_json::from_str(raw).expect("deserializa");
    assert_eq!(hw.gpu_name, "Canonical GPU");
    assert_eq!(hw.temperature_c, 70);
    assert_eq!(hw.power_draw_w, 200.0);
    assert_eq!(hw.utilization_pct, 90);
}

#[test]
fn q1_01_fractional_and_string_alias_values_are_tolerated() {
    // Los heartbeats crudos pueden traer `65.5` o cadenas numéricas; Python hace int(round(float(x))).
    let raw = r#"{"temperature": 65.5, "power": "251.5", "memory_used": "bogus"}"#;
    let hw: GpuTelemetry =
        serde_json::from_str(raw).expect("valores laxos no deben tumbar el payload");
    assert_eq!(hw.temperature_c, 66);
    assert_eq!(hw.power_draw_w, 251.5);
    assert_eq!(hw.vram_used_mb, 0);
    assert_eq!(hw.psu_safe_cap_w, DEFAULT_PSU_SAFE_CAP_W);
}

#[test]
fn q1_01_full_hud_payload_with_duplicated_aliases_keeps_mood_and_hardware() {
    let raw = r#"{
        "mood": {"current_mood": "FOCUS", "emoji": "🧠", "last_interaction_ts": 1731460000.0},
        "hardware": {
            "temperature": 71, "temperature_c": 71,
            "power_w": 268.0, "power_draw_w": 268.0,
            "gpu": "NVIDIA GeForce RTX 3080 Ti",
            "psu_safe_cap_w": 270.0, "power_cap_alert": false,
            "vram_used_mb": 0, "vram_total_mb": 12288, "utilization_pct": 0,
            "status": "nominal"
        },
        "recent_tools": [],
        "timestamp": 1731460000.5
    }"#;
    let payload: DesktopHudPayload = serde_json::from_str(raw).expect("payload real de Python");
    assert_eq!(payload.mood.current_mood.as_str(), "FOCUS");
    let hw = payload.hardware.expect("hardware");
    assert_eq!(hw.temperature_c, 71);
    assert_eq!(hw.power_draw_w, 268.0);
}

#[test]
fn q1_01_serialize_roundtrip_keeps_public_shape() {
    let hw = GpuTelemetry {
        power_draw_w: 199.5,
        temperature_c: 61,
        timestamp: 42.0,
        source: TelemetrySource::Remote,
        ..GpuTelemetry::default()
    };
    let json = serde_json::to_string(&hw).expect("serializa");
    let back: GpuTelemetry = serde_json::from_str(&json).expect("roundtrip");
    assert_eq!(hw, back);
}

// --- Q1-04: nulls en spans y estados terminales ---

fn span_json(name: &str, status: &str) -> String {
    format!(
        r#"{{"span_id":"s1","trace_id":"t1","parent_id":null,"node":null,"caller":null,"kind":"tool",
            "name":{name},"status":{status},"ts":"2026-11-13T00:00:00.000Z","duration_ms":null,
            "error_type":null,"error_msg":null,"attrs":{{}}}}"#
    )
}

#[test]
fn q1_04_null_status_is_pending_not_error() {
    let entry: ToolEventEntry =
        serde_json::from_str(&span_json("\"tool_a\"", "null")).expect("status null");
    assert_eq!(entry.status, ToolExecutionStatus::Pending);
}

#[test]
fn q1_04_null_name_becomes_empty_string() {
    let entry: ToolEventEntry =
        serde_json::from_str(&span_json("null", "\"ok\"")).expect("name null");
    assert_eq!(entry.name, "");
    assert_eq!(entry.status, ToolExecutionStatus::Success);
}

#[test]
fn q1_04_cancelled_is_failed_and_fallback_is_success() {
    for (raw, expected) in [
        ("\"cancelled\"", ToolExecutionStatus::Failed),
        ("\"canceled\"", ToolExecutionStatus::Failed),
        ("\"timeout\"", ToolExecutionStatus::Failed),
        ("\"fallback\"", ToolExecutionStatus::Success),
        ("\"ok\"", ToolExecutionStatus::Success),
    ] {
        let entry: ToolEventEntry =
            serde_json::from_str(&span_json("\"t\"", raw)).expect("estado válido");
        assert_eq!(entry.status, expected, "status {raw}");
        assert!(entry.status.is_terminal(), "status {raw} debe ser terminal");
    }
}

#[test]
fn q1_04_one_corrupt_span_does_not_drop_the_whole_payload() {
    let raw = format!(
        r#"{{"mood": {{"current_mood": "CHILL"}},
             "hardware": null,
             "recent_tools": [{good}, {{"span_id": 7, "name": ["no", "es", "texto"]}}, {good}],
             "timestamp": 1.0}}"#,
        good = span_json("\"tool_ok\"", "\"ok\"")
    );
    let payload: DesktopHudPayload =
        serde_json::from_str(&raw).expect("un span corrupto no debe tumbar mood ni hardware");
    assert_eq!(payload.recent_tools.len(), 2);
    assert!(payload.hardware.is_none());
}

#[test]
fn q1_04_null_recent_tools_is_empty() {
    let raw = r#"{"mood": {"current_mood": "CHILL"}, "recent_tools": null}"#;
    let payload: DesktopHudPayload = serde_json::from_str(raw).expect("recent_tools null");
    assert!(payload.recent_tools.is_empty());
}

// --- Q1-05: el valor tecleado no sale en Debug ---

#[test]
fn q1_05_set_element_value_is_redacted_in_debug() {
    let req = OsActionRequest::SetElementValue {
        automation_id_or_name: "password_box".into(),
        value: "fake_typed_secret_value".into(),
    };
    let dbg = format!("{req:?}");
    assert!(
        !dbg.contains("fake_typed_secret_value"),
        "Debug filtró el valor: {dbg}"
    );
    assert!(dbg.contains("[REDACTED]"));
    assert!(dbg.contains("password_box"));

    // El resto de variantes siguen mostrando sus campos.
    let hotkey = OsActionRequest::SendHotkey {
        keys: vec!["Ctrl".into(), "S".into()],
    };
    assert!(format!("{hotkey:?}").contains("Ctrl"));
}

// --- Q1-08: tope PSU no finito → fail-closed al valor por defecto ---

#[test]
fn q1_08_nan_or_non_positive_cap_falls_back_to_default() {
    for bad_cap in [f32::NAN, f32::INFINITY, 0.0, -10.0] {
        let hw = GpuTelemetry {
            power_draw_w: 300.0,
            psu_safe_cap_w: bad_cap,
            ..GpuTelemetry::default()
        };
        assert_eq!(hw.effective_psu_cap_w(), DEFAULT_PSU_SAFE_CAP_W);
        assert!(hw.is_over_psu_cap(), "cap {bad_cap} con 300 W debe alertar");
    }
    let ok = GpuTelemetry {
        power_draw_w: 250.0,
        psu_safe_cap_w: 240.0,
        ..GpuTelemetry::default()
    };
    assert_eq!(ok.effective_psu_cap_w(), 240.0);
    assert!(ok.is_over_psu_cap());
}

// --- Q1-13: evento desconocido del gateway ---

#[test]
fn q1_13_unknown_server_event_deserializes_to_unknown() {
    let ev: VoiceServerEvent =
        serde_json::from_str(r#"{"type":"usage_metadata","x":1}"#).expect("tipo desconocido");
    assert_eq!(ev, VoiceServerEvent::Unknown);
}

// --- Q1-15: `source` tolerante ---

#[test]
fn q1_15_unknown_source_does_not_break_payload() {
    let hw: GpuTelemetry =
        serde_json::from_str(r#"{"source":"nvml"}"#).expect("source desconocido");
    assert_eq!(hw.source, TelemetrySource::Local);
    let hw: GpuTelemetry = serde_json::from_str(r#"{"source":"OCI"}"#).expect("oci");
    assert_eq!(hw.source, TelemetrySource::Remote);
    let hw: GpuTelemetry = serde_json::from_str(r#"{"source":"remote"}"#).expect("remote");
    assert_eq!(hw.source, TelemetrySource::Remote);
    let src: TelemetrySource = serde_json::from_str("null").expect("null");
    assert_eq!(src, TelemetrySource::Local);
}
