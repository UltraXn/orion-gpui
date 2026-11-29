//! Pure-Rust, zero-allocation-friendly audio DSP primitives for Orion GPUI.
//!
//! Designed for full-duplex Gemini Live voice transport:
//! - Microphone uplink: `16000 Hz` signed `i16` little-endian mono PCM.
//! - Speaker downlink: `24000 Hz` signed `i16` little-endian mono PCM.

pub mod metering;
pub mod pcm;
pub mod resampler;

pub use metering::{
    DEFAULT_DB_FLOOR, DEFAULT_VAD_FLOOR_DB, EnergyEstimate, WaveformSmoother,
    compute_envelope_bars, compute_envelope_bars_slice, compute_peak, compute_peak_db, compute_rms,
    compute_rms_and_peak, compute_rms_and_peak_db, compute_rms_db, compute_spectrum_bars,
    compute_spectrum_bars_slice, compute_vad_energy, compute_waveform_bars,
    compute_waveform_bars_into, compute_waveform_bars_pcm16_le,
    compute_waveform_bars_pcm16_le_into, compute_waveform_bars_slice, estimate_energy, peak_to_db,
    rms_to_db, smooth_bars_attack_release, smooth_bars_ema,
};
pub use pcm::{
    PCM16_TO_F32_FACTOR, bytes_le_to_f32, bytes_le_to_f32_into, bytes_le_to_f32_slice,
    downmix_stereo_to_mono, downmix_stereo_to_mono_into, downmix_stereo_to_mono_slice,
    downmix_to_mono, downmix_to_mono_into, downmix_to_mono_slice, expand_mono_to_channels,
    expand_mono_to_channels_into, expand_mono_to_channels_slice, f32_to_pcm16, f32_to_pcm16_into,
    f32_to_pcm16_le_bytes, f32_to_pcm16_le_bytes_into, f32_to_pcm16_le_bytes_slice,
    f32_to_pcm16_slice, f32_to_pcm16_vec, pcm16_to_f32, pcm16_to_f32_into, pcm16_to_f32_slice,
    pcm16_to_f32_vec,
};
pub use resampler::{InterpolationMode, Resampler, catmull_rom, expected_output_len};

/// Gemini Live voice uplink sample rate (microphone -> gateway).
pub const GEMINI_INPUT_SAMPLE_RATE: u32 = 16_000;
/// Gemini Live voice downlink sample rate (gateway -> speaker).
pub const GEMINI_OUTPUT_SAMPLE_RATE: u32 = 24_000;
/// Gemini Live channel count (mono).
pub const GEMINI_CHANNELS: u16 = 1;

/// Errors returned by validated DSP constructors.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum DspError {
    /// Sample rate must be non-zero.
    InvalidSampleRate { input_rate: u32, output_rate: u32 },
}

impl core::fmt::Display for DspError {
    fn fmt(&self, f: &mut core::fmt::Formatter<'_>) -> core::fmt::Result {
        match self {
            Self::InvalidSampleRate {
                input_rate,
                output_rate,
            } => write!(
                f,
                "invalid sample rate configuration: input={input_rate} Hz, output={output_rate} Hz"
            ),
        }
    }
}

impl std::error::Error for DspError {}

#[inline]
pub(crate) fn sanitize_sample(sample: f32) -> f32 {
    if sample.is_finite() { sample } else { 0.0 }
}

/// Default minimum inter-pulse gap (ms) to reject single-clap bounce.
pub const DEFAULT_PULSE_MIN_GAP_MS: u64 = 120;
/// Default maximum inter-pulse gap (ms) for a valid double pulse.
pub const DEFAULT_PULSE_MAX_GAP_MS: u64 = 450;
/// Default post-trigger refractory cooldown (ms) preventing repeated triggers.
pub const DEFAULT_PULSE_REFRACTORY_MS: u64 = 800;
/// Default normalized amplitude threshold for rising-edge pulse detection.
pub const DEFAULT_PULSE_THRESHOLD: f32 = 0.25;

/// Deterministic 100%-offline acoustic/input double-pulse detector (`120..=450 ms`, `800 ms` refractory).
#[derive(Debug, Clone, PartialEq)]
pub struct DoublePulseDetector {
    threshold: f32,
    release_threshold: f32,
    min_gap_ms: u64,
    max_gap_ms: u64,
    refractory_ms: u64,
    in_pulse: bool,
    first_pulse_ms: Option<u64>,
    last_trigger_ms: Option<u64>,
}

impl Default for DoublePulseDetector {
    fn default() -> Self {
        Self::new(DEFAULT_PULSE_THRESHOLD)
    }
}

impl DoublePulseDetector {
    pub const DEFAULT_MIN_GAP_MS: u64 = DEFAULT_PULSE_MIN_GAP_MS;
    pub const DEFAULT_MAX_GAP_MS: u64 = DEFAULT_PULSE_MAX_GAP_MS;
    pub const DEFAULT_COOLDOWN_MS: u64 = DEFAULT_PULSE_REFRACTORY_MS;

    /// Creates a detector with the given rising-edge threshold and standard `120..=450 ms` / `800 ms` timings.
    pub fn new(threshold: f32) -> Self {
        Self::with_timings(
            threshold,
            DEFAULT_PULSE_MIN_GAP_MS,
            DEFAULT_PULSE_MAX_GAP_MS,
            DEFAULT_PULSE_REFRACTORY_MS,
        )
    }

    /// Creates a detector with explicit threshold and timing bounds in milliseconds.
    pub fn with_timings(
        threshold: f32,
        min_gap_ms: u64,
        max_gap_ms: u64,
        refractory_ms: u64,
    ) -> Self {
        let safe_thresh = if threshold.is_finite() && threshold > 0.0 {
            threshold.clamp(0.01, 1.0)
        } else {
            DEFAULT_PULSE_THRESHOLD
        };
        Self {
            threshold: safe_thresh,
            release_threshold: safe_thresh * 0.4,
            min_gap_ms,
            max_gap_ms: max_gap_ms.max(min_gap_ms),
            refractory_ms,
            in_pulse: false,
            first_pulse_ms: None,
            last_trigger_ms: None,
        }
    }

    /// Clears internal pulse state.
    pub fn reset(&mut self) {
        self.in_pulse = false;
        self.first_pulse_ms = None;
        self.last_trigger_ms = None;
    }

    /// Processes a normalized level sample `[0.0, 1.0]` at monotonic `now_ms`.
    /// Returns `true` on the rising edge of the second pulse within `min_gap_ms..=max_gap_ms`.
    pub fn process_level(&mut self, level: f32, now_ms: u64) -> bool {
        let safe_level = sanitize_sample(level).max(0.0);

        if self.in_pulse {
            if safe_level <= self.release_threshold {
                self.in_pulse = false;
            }
            return false;
        }

        if safe_level < self.threshold {
            if let Some(t1) = self.first_pulse_ms
                && now_ms.saturating_sub(t1) > self.max_gap_ms
            {
                self.first_pulse_ms = None;
            }
            return false;
        }

        // Rising edge above threshold.
        self.in_pulse = true;
        self.record_pulse(now_ms)
    }

    /// Evaluates a normalized level sample `[0.0, 1.0]` at monotonic `timestamp_ms` (alias for `process_level`).
    pub fn observe_level(&mut self, level: f32, timestamp_ms: u64) -> bool {
        self.process_level(level, timestamp_ms)
    }

    /// Records a discrete pulse event (e.g. double key press) at monotonic `timestamp_ms`.
    pub fn record_pulse(&mut self, timestamp_ms: u64) -> bool {
        if let Some(last) = self.last_trigger_ms
            && timestamp_ms.saturating_sub(last) < self.refractory_ms
        {
            self.first_pulse_ms = None;
            return false;
        }

        match self.first_pulse_ms {
            None => {
                self.first_pulse_ms = Some(timestamp_ms);
                false
            }
            Some(t1) => {
                let dt = timestamp_ms.saturating_sub(t1);
                if dt < self.min_gap_ms {
                    false
                } else if dt <= self.max_gap_ms {
                    self.first_pulse_ms = None;
                    self.last_trigger_ms = Some(timestamp_ms);
                    true
                } else {
                    self.first_pulse_ms = Some(timestamp_ms);
                    false
                }
            }
        }
    }

    /// Processes a raw slice of audio samples at monotonic `now_ms` using peak amplitude.
    pub fn process_samples(&mut self, samples: &[f32], now_ms: u64) -> bool {
        let peak = crate::metering::compute_peak(samples);
        self.process_level(peak, now_ms)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn double_pulse_detector_gap_window_hysteresis_and_refractory() {
        let mut det = DoublePulseDetector::default();

        // Single pulse must not trigger
        assert!(!det.process_level(0.5, 100));
        assert!(!det.process_level(0.5, 130)); // sustained pulse stays false
        assert!(!det.process_level(0.02, 160)); // release

        // Pulse too soon (< 120 ms from t=100) must not trigger
        assert!(!det.process_level(0.5, 190));
        assert!(!det.process_level(0.02, 200));

        // Second valid pulse at 260 ms (160 ms after first) triggers
        assert!(det.process_level(0.5, 260));
        assert!(!det.process_level(0.02, 280));

        // Inside 800 ms refractory window (< 1060 ms) must not trigger
        assert!(!det.process_level(0.5, 500));
        assert!(!det.process_level(0.02, 520));
        assert!(!det.process_level(0.5, 750));
        assert!(!det.process_level(0.02, 770));

        // After refractory (>= 1060 ms): pulses > 450 ms apart do not trigger,
        // and the second pulse becomes the new anchor.
        assert!(!det.process_level(0.5, 1100));
        assert!(!det.process_level(0.02, 1120));
        assert!(!det.process_level(0.5, 1600)); // 500 ms gap > 450 ms
        assert!(!det.process_level(0.02, 1620));
        // 450 ms exact upper boundary from 1600 ms -> triggers!
        assert!(det.process_level(0.5, 2050));

        // Discrete record_pulse & observe_level compatibility
        det.reset();
        assert!(!det.record_pulse(100));
        assert!(!det.record_pulse(150)); // < 120 ms
        assert!(det.record_pulse(220)); // exact 120 ms lower boundary
        assert!(!det.observe_level(0.5, 500)); // inside 800 ms refractory
    }
}
