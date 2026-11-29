use orion_protocol::mood::{MoodSnapshot, MoodType};
use orion_protocol::os::OsActionRequest;
use orion_protocol::telemetry::GpuTelemetry;
use orion_protocol::tools::ToolEventEntry;
use orion_protocol::voice::{ConnectionStatus, ListeningMode, VoiceServerEvent};
use orion_state::{
    BoundedRingBuffer, HudAction, HudStoreConfig, MAX_RECENT_BLOCKED_PROCESSES, OrionHudStore,
    PendingOsAction,
};
use proptest::prelude::*;
use serde_json::json;
use std::collections::VecDeque;

#[derive(Debug, Clone)]
enum RingOp {
    Push(i32),
    Clear,
    SetCapacity(usize),
    ReplaceAt(usize, i32),
    RetainMod(i32),
}

fn ring_op_strategy() -> impl Strategy<Value = RingOp> {
    prop_oneof![
        any::<i32>().prop_map(RingOp::Push),
        Just(RingOp::Clear),
        (0usize..=32).prop_map(RingOp::SetCapacity),
        (0usize..=40, any::<i32>()).prop_map(|(i, v)| RingOp::ReplaceAt(i, v)),
        (1i32..=5).prop_map(RingOp::RetainMod),
    ]
}

#[derive(Debug, Clone)]
enum StoreOp {
    Connect(bool),
    ListeningMode(u8),
    MicBars(Vec<f32>, Option<f32>),
    OutputBars(Vec<f32>, Option<f32>),
    ClearOutput,
    Telemetry(f32, f32),
    Mood(bool),
    Transcription(String, String),
    ToolCall(String, bool),
    MergeTools(Vec<String>),
    Latency(Option<u32>),
    BlockedProc(String),
    AddPending(String),
    ResolvePending(String),
    ClearPending,
    ResetPeakPower,
}

fn adv_f32() -> impl Strategy<Value = f32> {
    prop_oneof![
        Just(0.0f32),
        Just(0.5f32),
        Just(1.0f32),
        Just(-1.0f32),
        Just(5.0f32),
        Just(f32::NAN),
        Just(f32::INFINITY),
        Just(f32::NEG_INFINITY),
        0.0f32..=2.0f32,
    ]
}

fn store_op_strategy() -> impl Strategy<Value = StoreOp> {
    prop_oneof![
        any::<bool>().prop_map(StoreOp::Connect),
        (0u8..3).prop_map(StoreOp::ListeningMode),
        (
            prop::collection::vec(adv_f32(), 0..20),
            proptest::option::of(adv_f32())
        )
            .prop_map(|(b, r)| StoreOp::MicBars(b, r)),
        (
            prop::collection::vec(adv_f32(), 0..20),
            proptest::option::of(adv_f32())
        )
            .prop_map(|(b, r)| StoreOp::OutputBars(b, r)),
        Just(StoreOp::ClearOutput),
        (adv_f32(), 0.0f32..=500.0f32).prop_map(|(p, cap)| StoreOp::Telemetry(p, cap)),
        any::<bool>().prop_map(StoreOp::Mood),
        ("[A-Za-z]{1,8}", ".{0,24}").prop_map(|(s, t)| StoreOp::Transcription(s, t)),
        ("[a-z_]{1,12}", any::<bool>()).prop_map(|(n, ok)| StoreOp::ToolCall(n, ok)),
        prop::collection::vec("[a-z0-9_]{0,6}", 0..5).prop_map(StoreOp::MergeTools),
        proptest::option::of(0u32..5000).prop_map(StoreOp::Latency),
        "[A-Za-z0-9_. ]{0,16}".prop_map(StoreOp::BlockedProc),
        "[a-z0-9]{1,8}".prop_map(StoreOp::AddPending),
        "[a-z0-9]{1,8}".prop_map(StoreOp::ResolvePending),
        Just(StoreOp::ClearPending),
        Just(StoreOp::ResetPeakPower),
    ]
}

fn apply_store_op(store: &OrionHudStore, op: StoreOp) {
    match op {
        StoreOp::Connect(c) => store.dispatch(HudAction::SetConnection(if c {
            ConnectionStatus::Connected
        } else {
            ConnectionStatus::Disconnected
        })),
        StoreOp::ListeningMode(m) => {
            let mode = match m % 3 {
                0 => ListeningMode::Continuous,
                1 => ListeningMode::PushToTalk,
                _ => ListeningMode::Muted,
            };
            store.dispatch(HudAction::SetListeningMode(mode));
        }
        StoreOp::MicBars(bars, rms) => store.dispatch(HudAction::PushMicBars { bars, rms }),
        StoreOp::OutputBars(bars, rms) => store.dispatch(HudAction::PushOutputBars { bars, rms }),
        StoreOp::ClearOutput => store.dispatch(HudAction::ClearOutputAudioVisuals),
        StoreOp::Telemetry(power_draw_w, psu_safe_cap_w) => {
            store.dispatch(HudAction::UpdateTelemetry(GpuTelemetry {
                power_draw_w,
                psu_safe_cap_w,
                ..Default::default()
            }));
        }
        StoreOp::Mood(over) => {
            let mut m = MoodSnapshot::new(MoodType::Focus, 100.0);
            m.manual_override = over;
            store.dispatch(HudAction::UpdateMood(m));
        }
        StoreOp::Transcription(speaker, text) => {
            store.dispatch(HudAction::VoiceEvent(VoiceServerEvent::Transcription {
                speaker,
                text,
            }));
        }
        StoreOp::ToolCall(name, ok) => {
            store.dispatch(HudAction::VoiceEvent(VoiceServerEvent::ToolCall {
                name,
                args: json!({}),
                result: if ok {
                    json!({ "ok": true })
                } else {
                    json!({ "error": "boom" })
                },
            }));
        }
        StoreOp::MergeTools(ids) => {
            let entries = ids
                .into_iter()
                .map(|id| {
                    let mut e = ToolEventEntry::new("t", json!({}), 1.0);
                    e.id = id;
                    e
                })
                .collect();
            store.dispatch(HudAction::MergeToolEntries(entries));
        }
        StoreOp::Latency(ms) => store.dispatch(HudAction::SetLatencyMs(ms)),
        StoreOp::BlockedProc(p) => store.dispatch(HudAction::RecordBlockedProcess(p)),
        StoreOp::AddPending(tok) => {
            store.dispatch(HudAction::AddPendingAction(PendingOsAction::new(
                tok,
                OsActionRequest::ListWindows,
                "pending",
                1.0,
            )));
        }
        StoreOp::ResolvePending(tok) => store.dispatch(HudAction::ResolvePendingAction(tok)),
        StoreOp::ClearPending => store.dispatch(HudAction::ClearPendingActions),
        StoreOp::ResetPeakPower => store.dispatch(HudAction::ResetPeakPowerSession),
    }
}

proptest! {
    #[test]
    fn prop_bounded_ring_buffer_matches_reference_model(
        init_cap in 0usize..=32,
        ops in prop::collection::vec(ring_op_strategy(), 0..120),
    ) {
        let mut ring = BoundedRingBuffer::new(init_cap);
        let mut model_cap = init_cap.max(1);
        let mut model: VecDeque<i32> = VecDeque::new();

        for op in ops {
            match op {
                RingOp::Push(v) => {
                    let expected_evicted = if model.len() >= model_cap {
                        model.pop_front()
                    } else {
                        None
                    };
                    model.push_back(v);
                    prop_assert_eq!(ring.push(v), expected_evicted);
                }
                RingOp::Clear => {
                    model.clear();
                    ring.clear();
                }
                RingOp::SetCapacity(c) => {
                    model_cap = c.max(1);
                    while model.len() > model_cap {
                        model.pop_front();
                    }
                    ring.set_capacity(c);
                }
                RingOp::ReplaceAt(idx, v) => {
                    let expected = if let Some(slot) = model.get_mut(idx) {
                        Ok(std::mem::replace(slot, v))
                    } else {
                        Err(v)
                    };
                    prop_assert_eq!(ring.replace_at(idx, v), expected);
                }
                RingOp::RetainMod(m) => {
                    model.retain(|&x| x.rem_euclid(m) != 0);
                    ring.retain(|&x| x.rem_euclid(m) != 0);
                }
            }

            prop_assert!(ring.capacity() >= 1);
            prop_assert_eq!(ring.capacity(), model_cap);
            prop_assert!(ring.len() <= ring.capacity());
            prop_assert_eq!(ring.len(), model.len());
            prop_assert_eq!(ring.is_empty(), model.is_empty());
            prop_assert_eq!(ring.is_full(), model.len() >= model_cap);
            prop_assert_eq!(ring.oldest(), model.front());
            prop_assert_eq!(ring.newest(), model.back());

            let model_vec: Vec<i32> = model.iter().copied().collect();
            let rev_vec: Vec<i32> = model.iter().rev().copied().collect();
            prop_assert_eq!(ring.to_vec(), model_vec);
            prop_assert_eq!(ring.to_vec_newest_first(), rev_vec);
            let fwd: Vec<i32> = ring.iter().copied().collect();
            let mut bwd: Vec<i32> = ring.iter_rev().copied().collect();
            bwd.reverse();
            prop_assert_eq!(fwd, bwd);
        }
    }

    #[test]
    fn prop_ring_buffer_adversarial_json_deserialization(
        items in prop::collection::vec(any::<i32>(), 0..40),
        cap in prop_oneof![Just(0usize), 1usize..=20],
    ) {
        let raw = json!({ "items": items, "capacity": cap }).to_string();
        let ring: BoundedRingBuffer<i32> = serde_json::from_str(&raw).unwrap();
        let expected_cap = cap.max(1);
        prop_assert!(ring.capacity() >= 1);
        prop_assert_eq!(ring.capacity(), expected_cap);
        prop_assert!(ring.len() <= ring.capacity());
        let expected_tail: Vec<i32> = items
            .iter()
            .rev()
            .take(expected_cap)
            .copied()
            .collect::<Vec<_>>()
            .into_iter()
            .rev()
            .collect();
        prop_assert_eq!(ring.to_vec(), expected_tail);
    }

    #[test]
    fn prop_hud_store_transition_invariants(
        ops in prop::collection::vec(store_op_strategy(), 1..80),
    ) {
        let cfg = HudStoreConfig {
            max_tool_entries: 8,
            max_transcript_entries: 8,
            telemetry_history_capacity: 8,
            audio_history_capacity: 8,
            bar_count: 32,
        };
        let store = OrionHudStore::with_config(cfg.clone());
        let mut prev_version = store.version();

        for op in ops {
            apply_store_op(&store, op);
            let snap = store.snapshot();
            prop_assert!(snap.version >= prev_version);
            prev_version = snap.version;

            prop_assert!(snap.tool_entries.len() <= cfg.max_tool_entries);
            prop_assert!(snap.transcript_entries.len() <= cfg.max_transcript_entries);
            prop_assert!(snap.telemetry_history.len() <= cfg.telemetry_history_capacity);
            prop_assert!(snap.recent_blocked_processes.len() <= MAX_RECENT_BLOCKED_PROCESSES);
            prop_assert!(snap.tools_total_session >= snap.tools_blocked_session);
            prop_assert!(snap.peak_power_watts_session.is_finite() && snap.peak_power_watts_session >= 0.0);
            prop_assert!(snap.mic_rms.is_finite() && (0.0..=1.0).contains(&snap.mic_rms));
            prop_assert!(snap.output_rms.is_finite() && (0.0..=1.0).contains(&snap.output_rms));
            for &b in snap.mic_bars.iter().chain(snap.output_bars.iter()) {
                prop_assert!(b.is_finite() && (0.0..=1.0).contains(&b));
            }
        }
    }
}
