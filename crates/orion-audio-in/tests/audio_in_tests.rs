//! Integration and unit tests for PC audio input capture engine.

use std::time::Duration;

use orion_audio_in::{
    DEFAULT_CHUNK_SAMPLES, DEFAULT_WAVEFORM_BARS, ListeningMode, MockAudioFeed, audio_channel,
    get_default_input_device, list_input_devices,
};

#[test]
fn test_48k_stereo_to_16k_mono_chunk_sizing() {
    let mut feed = MockAudioFeed::new_48k_stereo(ListeningMode::Continuous, false)
        .expect("failed to create 48k mock feed");

    // Feed 100ms of 440Hz sine wave audio at 48kHz stereo
    // 100ms @ 48kHz stereo = 4800 frames * 2 channels = 9600 interleaved samples
    // Resampled to 16kHz mono = 1600 samples
    // 1600 samples / 320 samples per 20ms chunk = exactly 5 chunks
    feed.feed_sine(100, 440.0, 0.8);

    let chunks = feed.drain_chunks();
    assert_eq!(
        chunks.len(),
        5,
        "expected exactly 5 20ms chunks for 100ms of audio"
    );

    for (i, (pcm, bars)) in chunks.iter().enumerate() {
        assert_eq!(
            pcm.len(),
            DEFAULT_CHUNK_SAMPLES * 2, // 320 samples * 2 bytes = 640 bytes
            "chunk {i} PCM length must be exact 640 bytes"
        );
        assert_eq!(
            bars.len(),
            DEFAULT_WAVEFORM_BARS,
            "chunk {i} bars must match configured bar count (32)"
        );

        // Sine wave has energy, so waveform bars must not be all zero
        let max_bar = bars.iter().copied().fold(0.0f32, f32::max);
        assert!(
            max_bar > 0.05,
            "chunk {i} must show active waveform energy, got max {max_bar}"
        );
    }
}

#[test]
fn test_44k1_stereo_to_16k_mono_chunk_sizing() {
    let mut feed = MockAudioFeed::new(
        44_100,
        2,
        DEFAULT_CHUNK_SAMPLES,
        DEFAULT_WAVEFORM_BARS,
        ListeningMode::Continuous,
        false,
    )
    .expect("failed to create 44.1k mock feed");

    // Feed 200ms of audio
    feed.feed_sine(200, 500.0, 0.7);

    let chunks = feed.drain_chunks();
    // 200ms at 16kHz is ~3200 samples = ~10 chunks (9 or 10 depending on fractional phase boundary)
    assert!(
        chunks.len() >= 9 && chunks.len() <= 10,
        "expected ~10 chunks for 200ms, got {}",
        chunks.len()
    );

    for (pcm, bars) in &chunks {
        assert_eq!(pcm.len(), 640, "each chunk must be exactly 640 bytes");
        assert_eq!(bars.len(), 32);
    }
}

#[test]
fn test_ptt_gating_and_local_telemetry_preservation() {
    // Start in PushToTalk mode with PTT released (false)
    let mut feed = MockAudioFeed::new_48k_stereo(ListeningMode::PushToTalk, false)
        .expect("failed to create mock feed");

    // 1. When PTT is released:
    // Outgoing WS frames MUST be suppressed (empty PCM bytes)
    // BUT local mic bar telemetry MUST be preserved!
    feed.feed_sine(60, 440.0, 0.9);
    let chunks_ptt_off = feed.drain_chunks();
    assert_eq!(chunks_ptt_off.len(), 3);

    for (i, (pcm, bars)) in chunks_ptt_off.iter().enumerate() {
        assert!(
            pcm.is_empty(),
            "chunk {i}: outgoing PCM must be suppressed when PTT is released"
        );
        let max_bar = bars.iter().copied().fold(0.0f32, f32::max);
        assert!(
            max_bar > 0.05,
            "chunk {i}: local mic bar telemetry must be preserved when PTT is released, got {max_bar}"
        );
    }

    // 2. Now press PTT (true)
    feed.set_ptt_active(true);
    assert!(feed.is_ptt_active());

    feed.feed_sine(60, 440.0, 0.9);
    let chunks_ptt_on = feed.drain_chunks();
    assert_eq!(chunks_ptt_on.len(), 3);

    for (i, (pcm, bars)) in chunks_ptt_on.iter().enumerate() {
        assert_eq!(
            pcm.len(),
            640,
            "chunk {i}: outgoing PCM must be emitted when PTT is active"
        );
        let max_bar = bars.iter().copied().fold(0.0f32, f32::max);
        assert!(max_bar > 0.05);
    }

    // 3. Release PTT again (false)
    feed.set_ptt_active(false);
    assert!(!feed.is_ptt_active());

    feed.feed_sine(40, 440.0, 0.9);
    let chunks_ptt_off2 = feed.drain_chunks();
    assert_eq!(chunks_ptt_off2.len(), 2);
    for (pcm, bars) in &chunks_ptt_off2 {
        assert!(pcm.is_empty(), "PCM must be suppressed on PTT release");
        let max_bar = bars.iter().copied().fold(0.0f32, f32::max);
        assert!(max_bar > 0.05, "local telemetry must remain preserved");
    }
}

#[test]
fn test_muted_mode_complete_suppression() {
    let mut feed = MockAudioFeed::new_48k_stereo(ListeningMode::Muted, true)
        .expect("failed to create mock feed");

    // Feed loud sine wave
    feed.feed_sine(80, 1000.0, 1.0);
    let chunks = feed.drain_chunks();
    assert_eq!(chunks.len(), 4);

    for (i, (pcm, bars)) in chunks.iter().enumerate() {
        assert!(
            pcm.is_empty(),
            "chunk {i}: PCM must be suppressed when muted"
        );
        assert_eq!(bars.len(), 32);
        // In Muted mode, waveform bars MUST be all 0.0 flatline!
        for (b_idx, &bar) in bars.iter().enumerate() {
            assert_eq!(bar, 0.0, "chunk {i} bar {b_idx} must be 0.0 in Muted mode");
        }
    }
}

#[test]
fn test_live_listening_mode_switching() {
    let mut feed = MockAudioFeed::new_48k_stereo(ListeningMode::Continuous, false)
        .expect("failed to create mock feed");

    // Phase 1: Continuous
    feed.feed_sine(40, 440.0, 0.8);
    let p1 = feed.drain_chunks();
    assert_eq!(p1.len(), 2);
    assert_eq!(p1[0].0.len(), 640);

    // Phase 2: Switch live to Muted
    feed.set_listening_mode(ListeningMode::Muted);
    assert_eq!(feed.listening_mode(), ListeningMode::Muted);

    feed.feed_sine(40, 440.0, 0.8);
    let p2 = feed.drain_chunks();
    assert_eq!(p2.len(), 2);
    assert!(p2[0].0.is_empty());
    assert_eq!(p2[0].1, vec![0.0f32; 32]);

    // Phase 3: Switch live to PushToTalk (with PTT = true)
    feed.set_listening_mode(ListeningMode::PushToTalk);
    feed.set_ptt_active(true);
    assert_eq!(feed.listening_mode(), ListeningMode::PushToTalk);

    feed.feed_sine(40, 440.0, 0.8);
    let p3 = feed.drain_chunks();
    assert_eq!(p3.len(), 2);
    assert_eq!(p3[0].0.len(), 640);
}

#[test]
fn test_backpressure_drop_oldest() {
    let (tx, mut rx) = audio_channel(4); // capacity 4

    // Push 10 distinct chunks without receiving
    for i in 0..10u8 {
        let pcm = vec![i; 640];
        let bars = vec![i as f32; 32];
        let delivered = tx.send((pcm, bars));
        assert!(delivered);
    }

    // Queue must be capped at 4
    assert_eq!(rx.len(), 4);

    // Oldest items (0..6) should have been dropped, leaving [6, 7, 8, 9]
    for expected in 6..10u8 {
        let (pcm, bars) = rx.try_recv().expect("chunk should be available");
        assert_eq!(pcm[0], expected);
        assert_eq!(bars[0], expected as f32);
    }

    assert!(rx.is_empty());
}

#[tokio::test]
async fn test_async_receiver_notification() {
    let (tx, mut rx) = audio_channel(16);

    let handle = tokio::spawn(async move {
        tokio::time::timeout(Duration::from_millis(500), rx.recv())
            .await
            .expect("timed out waiting for chunk")
            .expect("channel closed prematurely")
    });

    // Send a frame from another thread/context
    tokio::time::sleep(Duration::from_millis(20)).await;
    let pcm = vec![42u8; 640];
    let bars = vec![0.5f32; 32];
    tx.send((pcm.clone(), bars.clone()));

    let (recv_pcm, recv_bars) = handle.await.expect("task panicked");
    assert_eq!(recv_pcm, pcm);
    assert_eq!(recv_bars, bars);
}

#[test]
fn test_device_enumeration_clean_handling() {
    // Must never panic even if no audio devices are available
    let result = list_input_devices();
    match result {
        Ok(devs) => {
            println!("Found {} input audio device(s)", devs.len());
            for dev in devs {
                println!(
                    " - [{}] '{}' (default={}, rate={:?}, ch={:?})",
                    dev.id, dev.name, dev.is_default, dev.default_sample_rate, dev.default_channels
                );
            }
        }
        Err(e) => {
            println!("Graceful error querying audio devices: {e}");
        }
    }

    // Checking default device must return typed error instead of panicking
    let default_result = get_default_input_device();
    if let Err(e) = default_result {
        println!("No default device error handled gracefully: {e}");
    }
}

#[test]
fn test_backpressure_dropped_chunks_counter() {
    let (tx, mut rx) = audio_channel(4);
    assert_eq!(tx.dropped_chunks(), 0);
    assert_eq!(rx.dropped_chunks(), 0);

    // Push 14 chunks: first 4 fit, next 10 cause drops
    for i in 0..14u8 {
        let pcm = vec![i; 640];
        let bars = vec![i as f32; 32];
        let delivered = tx.send((pcm, bars));
        assert!(delivered);
    }

    assert_eq!(rx.len(), 4);
    assert_eq!(tx.dropped_chunks(), 10);
    assert_eq!(rx.dropped_chunks(), 10);

    // Drain the remaining 4 chunks
    for expected in 10..14u8 {
        let (pcm, _) = rx.try_recv().expect("chunk should be available");
        assert_eq!(pcm[0], expected);
    }
    assert!(rx.is_empty());
    assert_eq!(rx.dropped_chunks(), 10);

    // Reset counter
    let prev = rx.reset_dropped_chunks();
    assert_eq!(prev, 10);
    assert_eq!(rx.dropped_chunks(), 0);
    assert_eq!(tx.dropped_chunks(), 0);
}

#[test]
fn test_rms_metering_with_waveform() {
    let mut feed = MockAudioFeed::new_48k_stereo(ListeningMode::Continuous, false)
        .expect("failed to create 48k mock feed");

    // Initially silence, RMS should be 0.0 and dB at noise floor
    assert_eq!(feed.current_rms(), 0.0);
    assert!(feed.current_rms_db() <= -90.0);

    // Feed sine wave at amplitude 0.8
    feed.feed_sine(100, 440.0, 0.8);
    let chunks = feed.drain_chunks();
    assert_eq!(chunks.len(), 5);

    // Theoretical RMS of sine with amplitude A is A / sqrt(2) = 0.8 / 1.414 ~ 0.565
    let current_rms = feed.current_rms();
    assert!(
        current_rms > 0.45 && current_rms < 0.65,
        "expected RMS near 0.565, got {current_rms}"
    );

    let current_rms_db = feed.current_rms_db();
    assert!(
        current_rms_db > -8.0 && current_rms_db < -3.0,
        "expected RMS dB around -5 dBFS, got {current_rms_db}"
    );

    // When switched to Muted mode, RMS must instantly zero out
    feed.set_listening_mode(ListeningMode::Muted);
    feed.feed_sine(60, 440.0, 0.8);
    let _ = feed.drain_chunks();
    assert_eq!(feed.current_rms(), 0.0);
    assert!(feed.current_rms_db() <= -90.0);
}

#[test]
fn test_40ms_chunk_duration_sizing() {
    // 40ms @ 16kHz = 640 samples = 1280 bytes PCM16 LE
    let mut feed = MockAudioFeed::new(
        48_000,
        2,
        640, // 40ms chunk size
        48,  // 48 waveform bars
        ListeningMode::Continuous,
        false,
    )
    .expect("failed to create 40ms mock feed");

    feed.feed_sine(120, 300.0, 0.7);
    let chunks = feed.drain_chunks();
    assert_eq!(chunks.len(), 3, "expected 3 40ms chunks for 120ms");

    for (pcm, bars) in &chunks {
        assert_eq!(pcm.len(), 1280, "40ms PCM must be exact 1280 bytes");
        assert_eq!(bars.len(), 48, "waveform bars must match configured 48");
    }
}

#[test]
fn test_chunk_rms_helper_functions() {
    use orion_audio_in::{compute_chunk_rms, compute_chunk_rms_db};

    // Silence
    let silence_pcm = vec![0u8; 640];
    assert_eq!(compute_chunk_rms(&silence_pcm), 0.0);
    assert!(compute_chunk_rms_db(&silence_pcm) <= -90.0);

    // DC or full-scale square wave
    let mut loud_pcm = Vec::with_capacity(640);
    for _ in 0..320 {
        // i16 max = 32767
        loud_pcm.extend_from_slice(&32767i16.to_le_bytes());
    }
    let rms = compute_chunk_rms(&loud_pcm);
    assert!(rms > 0.99, "expected near 1.0, got {rms}");
    let db = compute_chunk_rms_db(&loud_pcm);
    assert!(db >= -0.1, "expected near 0 dBFS, got {db}");
}

#[test]
fn test_mic_capture_config_builders_and_ptt() {
    use orion_audio_in::{MicCaptureConfig, PttState};

    let ptt = PttState::new(true);
    let cfg = MicCaptureConfig::default()
        .with_device_name("TestMic")
        .with_chunk_duration_ms(30)
        .with_waveform_bars(64)
        .with_channel_capacity(128)
        .with_listening_mode(ListeningMode::PushToTalk)
        .with_ptt_state(ptt.clone());

    assert_eq!(cfg.device_name.as_deref(), Some("TestMic"));
    assert_eq!(cfg.chunk_duration_ms, 30);
    assert_eq!(cfg.num_waveform_bars, 64);
    assert_eq!(cfg.channel_capacity, 128);
    assert_eq!(cfg.initial_mode, ListeningMode::PushToTalk);
    assert!(cfg.initial_ptt_active);
    assert!(cfg.ptt_state.is_some());
}

#[test]
fn test_device_selection_clean_failure() {
    use orion_audio_in::{AudioInError, find_device_info, select_input_device};

    let result = select_input_device("non_existent_device_query_xyz_9999");
    match result {
        Err(AudioInError::DeviceNotFound(_)) => {}
        Err(e) => println!("Other clean audio error: {e}"),
        Ok(_) => panic!("Should not find fictional device"),
    }

    let info_result = find_device_info(Some("non_existent_device_query_xyz_9999"));
    assert!(info_result.is_err());
}

#[test]
#[ignore = "requires physical microphone hardware"]
fn test_live_hardware_capture_ignored() {
    use orion_audio_in::{MicCaptureConfig, start_mic_capture};

    let handle = start_mic_capture(MicCaptureConfig::default());
    if let Ok(mut h) = handle {
        let rx = h.take_receiver();
        assert!(rx.is_some());
    }
}

#[test]
fn s16_processor_applies_gain_echo_ducking_and_counts_clipping() {
    use orion_audio_in::{
        AtomicListeningMode, AudioCaptureProcessor, ECHO_DUCKING_MULTIPLIER, MicCaptureHandle,
        compute_chunk_rms,
    };
    use std::sync::Arc;
    use std::sync::atomic::AtomicBool;

    assert!((ECHO_DUCKING_MULTIPLIER - 0.25).abs() < f32::EPSILON);

    let (tx, mut rx) = audio_channel(64);
    let mode = Arc::new(AtomicListeningMode::new(ListeningMode::Continuous));
    let ptt = Arc::new(AtomicBool::new(false));
    let mut proc = AudioCaptureProcessor::new(
        16_000,
        1,
        DEFAULT_CHUNK_SAMPLES,
        DEFAULT_WAVEFORM_BARS,
        mode,
        ptt,
        tx,
    )
    .expect("processor init");

    assert_eq!(proc.gain(), 1.0);
    assert!(!proc.is_echo_ducking_active());
    assert_eq!(proc.clipping_samples(), 0);

    // Build 40ms (640 samples) of 440Hz sine at amplitude 0.25 (clean, no clipping at 1.0x or 2.0x)
    let sine_025: Vec<f32> = (0..640)
        .map(|i| (2.0 * std::f32::consts::PI * 440.0 * (i as f32) / 16_000.0).sin() * 0.25)
        .collect();

    // 1. Baseline 1.0x gain
    proc.process_interleaved(&sine_025);
    let mut baseline_rms = 0.0f32;
    while let Ok((pcm, _)) = rx.try_recv() {
        baseline_rms = compute_chunk_rms(&pcm);
    }
    assert!(baseline_rms > 0.14 && baseline_rms < 0.21);

    // 2. 2.0x gain (and clamp check for >2.0 and <0.0)
    proc.set_gain(5.0);
    assert_eq!(proc.gain(), 2.0);
    proc.set_gain(-1.0);
    assert_eq!(proc.gain(), 0.0);
    proc.set_gain(2.0);
    assert_eq!(proc.gain(), 2.0);

    proc.process_interleaved(&sine_025);
    let mut doubled_rms = 0.0f32;
    while let Ok((pcm, _)) = rx.try_recv() {
        doubled_rms = compute_chunk_rms(&pcm);
    }
    assert!(
        (doubled_rms - baseline_rms * 2.0).abs() < 0.03,
        "expected ~2x RMS ({:.3}), got {doubled_rms:.3}",
        baseline_rms * 2.0
    );

    // 3. Echo ducking active (-12 dB = 0.25x)
    proc.set_gain(1.0);
    proc.set_echo_ducking_active(true);
    assert!(proc.is_echo_ducking_active());
    proc.process_interleaved(&sine_025);
    let mut ducked_rms = 0.0f32;
    while let Ok((pcm, _)) = rx.try_recv() {
        ducked_rms = compute_chunk_rms(&pcm);
    }
    assert!(
        (ducked_rms - baseline_rms * 0.25).abs() < 0.02,
        "expected ~0.25x RMS ({:.3}), got {ducked_rms:.3}",
        baseline_rms * 0.25
    );

    // 4. Clipping detection (|s| >= 0.99) + clamping before resampling/RMS
    proc.set_echo_ducking_active(false);
    proc.set_gain(2.0);
    let hot_samples = vec![0.6f32; 640]; // 0.6 * 2.0 = 1.2 >= 0.99 -> clips & clamps to 1.0
    proc.process_interleaved(&hot_samples);
    while let Ok((pcm, _)) = rx.try_recv() {
        assert!(!pcm.is_empty());
    }
    assert_eq!(proc.clipping_samples(), 640);

    // 5. MicCaptureHandle lock-free controls + AudioHealthSnapshot
    let (handle, mut handle_proc) = MicCaptureHandle::new_mock(48_000, 2);
    handle.set_gain(1.5);
    assert_eq!(handle.gain(), 1.5);
    assert_eq!(handle_proc.gain(), 1.5);
    handle.set_echo_ducking_active(true);
    assert!(handle.is_echo_ducking_active());
    assert!(handle_proc.is_echo_ducking_active());

    // With echo ducking active (0.25x), 0.9 * 1.5 * 0.25 = 0.3375 does not clip
    handle_proc.process_interleaved(&[0.9f32; 1920]);
    assert_eq!(handle.clipping_samples(), 0);

    // Disable ducking: 0.9 * 1.5 = 1.35 >= 0.99 -> all 960 mono samples clip
    handle.set_echo_ducking_active(false);
    handle_proc.process_interleaved(&[0.9f32; 1920]);
    let snap = handle.health_snapshot();
    assert_eq!(snap.sample_rate, 48_000);
    assert_eq!(snap.channels, 2);
    assert!(!snap.has_error);
    assert_eq!(snap.clipping_samples, 960);
    assert_eq!(snap.clipping_samples, handle.clipping_samples());
}
