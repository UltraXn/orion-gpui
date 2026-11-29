use orion_audio_dsp::{
    DEFAULT_DB_FLOOR, InterpolationMode, Resampler, WaveformSmoother, bytes_le_to_f32,
    bytes_le_to_f32_slice, compute_peak, compute_rms, compute_rms_and_peak, compute_spectrum_bars,
    compute_waveform_bars, compute_waveform_bars_slice, downmix_to_mono, downmix_to_mono_slice,
    estimate_energy, expand_mono_to_channels, expand_mono_to_channels_slice, expected_output_len,
    f32_to_pcm16, f32_to_pcm16_le_bytes, pcm16_to_f32, rms_to_db, smooth_bars_attack_release,
    smooth_bars_ema,
};
use proptest::prelude::*;

fn adversarial_f32() -> impl Strategy<Value = f32> {
    prop_oneof![
        Just(0.0f32),
        Just(-0.0f32),
        Just(1.0f32),
        Just(-1.0f32),
        Just(f32::NAN),
        Just(f32::INFINITY),
        Just(f32::NEG_INFINITY),
        Just(1e-40f32),
        Just(-1e-40f32),
        Just(1e30f32),
        Just(-1e30f32),
        -2.0f32..=2.0f32,
        prop::num::f32::ANY,
    ]
}

fn clean_sample() -> impl Strategy<Value = f32> {
    -1.0f32..=1.0f32
}

proptest! {
    #[test]
    fn prop_metering_arbitrary_samples_finite_and_bounded(
        samples in prop::collection::vec(adversarial_f32(), 0..256),
        num_bars in 0usize..64,
    ) {
        let rms = compute_rms(&samples);
        let peak = compute_peak(&samples);
        let (rms2, peak2) = compute_rms_and_peak(&samples);

        prop_assert!(rms.is_finite() && (0.0..=1.0).contains(&rms));
        prop_assert!(peak.is_finite() && (0.0..=1.0).contains(&peak));
        prop_assert!((rms - rms2).abs() <= 1e-6);
        prop_assert!((peak - peak2).abs() <= 1e-6);
        prop_assert!(rms <= peak + 1e-5);

        let wf = compute_waveform_bars(&samples, num_bars);
        prop_assert_eq!(wf.len(), num_bars);
        let mut wf_slice = vec![0.0f32; num_bars];
        compute_waveform_bars_slice(&samples, &mut wf_slice);
        prop_assert_eq!(&wf, &wf_slice);
        for &b in &wf {
            prop_assert!(b.is_finite() && (0.0..=1.0).contains(&b));
        }

        let spec = compute_spectrum_bars(&samples, 16_000, num_bars);
        prop_assert_eq!(spec.len(), num_bars);
        for &b in &spec {
            prop_assert!(b.is_finite() && (0.0..=1.0).contains(&b));
        }
    }

    #[test]
    fn prop_rms_to_db_and_estimate_energy_always_finite(
        samples in prop::collection::vec(adversarial_f32(), 0..128),
        rms in adversarial_f32(),
        db_floor in prop_oneof![
            -160.0f32..=-1.0f32,
            Just(f32::NAN),
            Just(f32::INFINITY),
            Just(f32::NEG_INFINITY),
            prop::num::f32::ANY,
        ],
        vad_threshold in adversarial_f32(),
    ) {
        let db = rms_to_db(rms, db_floor);
        prop_assert!(db.is_finite(), "rms_to_db returned non-finite {db} for rms={rms}, floor={db_floor}");
        let effective_floor = if db_floor.is_finite() { db_floor } else { DEFAULT_DB_FLOOR };
        prop_assert!(db >= effective_floor - 1e-5);
        if effective_floor <= 0.0 {
            prop_assert!(db <= 1e-4, "db exceeded 0 dBFS: {db}");
        }

        let est = estimate_energy(&samples, vad_threshold, db_floor);
        prop_assert!(est.rms.is_finite() && (0.0..=1.0).contains(&est.rms));
        prop_assert!(est.peak.is_finite() && (0.0..=1.0).contains(&est.peak));
        prop_assert!(est.rms_db.is_finite(), "estimate_energy rms_db non-finite: {}", est.rms_db);
        prop_assert!(est.rms_db >= effective_floor - 1e-5);
    }

    #[test]
    fn prop_pcm16_roundtrip_and_bytes_parity(
        pcm_val in any::<i16>(),
        raw_bytes in prop::collection::vec(any::<u8>(), 0..257),
        samples in prop::collection::vec(adversarial_f32(), 0..128),
    ) {
        // Exact i16 -> f32 -> i16 roundtrip.
        let normalized = pcm16_to_f32(pcm_val);
        prop_assert!(normalized.is_finite() && (-1.0..=1.0).contains(&normalized));
        prop_assert_eq!(f32_to_pcm16(normalized), pcm_val);

        // Odd/even byte slice handling never panics and stays finite in [-1.0, 1.0].
        let decoded = bytes_le_to_f32(&raw_bytes);
        prop_assert_eq!(decoded.len(), raw_bytes.len() / 2);
        let mut slice_buf = vec![0.0f32; decoded.len()];
        let written = bytes_le_to_f32_slice(&raw_bytes, &mut slice_buf);
        prop_assert_eq!(written, decoded.len());
        prop_assert_eq!(&decoded, &slice_buf);
        for &s in &decoded {
            prop_assert!(s.is_finite() && (-1.0..=1.0).contains(&s));
        }

        // f32 -> bytes -> f32 preserves length and stays finite in [-1.0, 1.0].
        let packed = f32_to_pcm16_le_bytes(&samples);
        prop_assert_eq!(packed.len(), samples.len() * 2);
        let unpacked = bytes_le_to_f32(&packed);
        prop_assert_eq!(unpacked.len(), samples.len());
        for &s in &unpacked {
            prop_assert!(s.is_finite() && (-1.0..=1.0).contains(&s));
        }
    }

    #[test]
    fn prop_downmix_and_expand_channels_parity(
        samples in prop::collection::vec(adversarial_f32(), 0..128),
        channels in 0usize..=8,
    ) {
        let mono = downmix_to_mono(&samples, channels);
        let expected_frames = samples.len().checked_div(channels).unwrap_or(0);
        prop_assert_eq!(mono.len(), expected_frames);
        let mut mono_slice = vec![0.0f32; expected_frames];
        let written = downmix_to_mono_slice(&samples, channels, &mut mono_slice);
        prop_assert_eq!(written, expected_frames);
        prop_assert_eq!(&mono, &mono_slice);
        for &s in &mono {
            prop_assert!(s.is_finite() && (-1.0..=1.0).contains(&s));
        }

        let expanded = expand_mono_to_channels(&samples, channels);
        prop_assert_eq!(expanded.len(), samples.len() * channels);
        let mut expanded_slice = vec![0.0f32; samples.len() * channels];
        let exp_written = expand_mono_to_channels_slice(&samples, channels, &mut expanded_slice);
        prop_assert_eq!(exp_written, expanded.len());
        prop_assert_eq!(&expanded, &expanded_slice);
        for &s in &expanded {
            prop_assert!(s.is_finite());
        }
    }

    #[test]
    fn prop_smoothers_resist_nan_and_inf_params(
        cur in prop::collection::vec(adversarial_f32(), 0..32),
        prev in prop::collection::vec(adversarial_f32(), 0..32),
        alpha in adversarial_f32(),
        attack in adversarial_f32(),
        release in adversarial_f32(),
        samples in prop::collection::vec(adversarial_f32(), 0..64),
    ) {
        let len = cur.len().min(prev.len());
        let mut out_ema = vec![0.0f32; len];
        smooth_bars_ema(&cur, &prev, alpha, &mut out_ema);
        for &v in &out_ema {
            prop_assert!(v.is_finite() && (0.0..=1.0).contains(&v), "ema non-finite/oob: {v}");
        }

        let mut out_ar = vec![0.0f32; len];
        smooth_bars_attack_release(&cur, &prev, attack, release, &mut out_ar);
        for &v in &out_ar {
            prop_assert!(v.is_finite() && (0.0..=1.0).contains(&v), "ar non-finite/oob: {v}");
        }

        let mut smoother = WaveformSmoother::new(16, attack, release);
        let bars = smoother.update(&samples);
        prop_assert_eq!(bars.len(), 16);
        for &v in bars {
            prop_assert!(v.is_finite() && (0.0..=1.0).contains(&v), "smoother non-finite/oob: {v}");
        }
    }

    #[test]
    fn prop_resampler_streaming_and_adversarial_bounds(
        clean in prop::collection::vec(clean_sample(), 0..512),
        dirty in prop::collection::vec(adversarial_f32(), 0..256),
        chunk_size in 1usize..64,
        rate_pair in prop_oneof![
            Just((16_000u32, 16_000u32)),
            Just((48_000u32, 16_000u32)),
            Just((16_000u32, 48_000u32)),
            Just((44_100u32, 16_000u32)),
            Just((24_000u32, 44_100u32)),
        ],
        use_cubic in any::<bool>(),
    ) {
        let mode = if use_cubic { InterpolationMode::Cubic } else { InterpolationMode::Linear };
        let (in_rate, out_rate) = rate_pair;

        let mut batch_res = Resampler::new(in_rate, out_rate, mode).unwrap();
        let mut stream_res = Resampler::new(in_rate, out_rate, mode).unwrap();
        let batch_out = batch_res.process(&clean);
        let mut stream_out = Vec::new();
        for chunk in clean.chunks(chunk_size) {
            stream_res.process_into(chunk, &mut stream_out);
        }
        let len_diff = (batch_out.len() as isize - stream_out.len() as isize).abs();
        prop_assert!(
            len_diff <= 1,
            "batch len {} vs stream len {}",
            batch_out.len(),
            stream_out.len()
        );
        for (&b, &s) in batch_out.iter().zip(stream_out.iter()) {
            prop_assert!(b.is_finite() && (-1.0..=1.0).contains(&b));
            prop_assert!(s.is_finite() && (-1.0..=1.0).contains(&s));
            prop_assert!((b - s).abs() < 1e-4, "batch {b} vs stream {s}");
        }

        let mut dirty_res = Resampler::new(in_rate, out_rate, mode).unwrap();
        let dirty_out = dirty_res.process(&dirty);
        for &s in &dirty_out {
            prop_assert!(s.is_finite() && (-1.0..=1.0).contains(&s));
        }
    }

    #[test]
    fn prop_expected_output_len_no_u64_overflow(
        input_len in prop_oneof![
            0usize..1_000_000,
            (usize::MAX / 4)..=usize::MAX,
        ],
        in_rate in 1u32..=192_000,
        out_rate in 1u32..=192_000,
    ) {
        let out = expected_output_len(input_len, in_rate, out_rate);
        let expected_u128 = ((input_len as u128) * (out_rate as u128) + (in_rate as u128) / 2)
            / (in_rate as u128);
        let expected_clamped = expected_u128.min(usize::MAX as u128) as usize;
        prop_assert_eq!(out, expected_clamped);
    }
}
