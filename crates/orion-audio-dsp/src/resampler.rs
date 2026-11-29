//! Streaming audio resampler supporting arbitrary sample rate ratios.
//!
//! Features:
//! - Pure Rust with zero external dependencies.
//! - Streaming state preservation across buffer boundaries (phase and sample history).
//! - Zero allocation options (`process_slice`, `process_into`) for real-time audio threads.
//! - Linear and high-fidelity Cubic (Catmull-Rom spline) interpolation modes.
//! - Fast pass-through path for identity resampling (`input_rate == output_rate`).
//! - Saturation clamping `[-1.0, 1.0]` preventing audio wraparound or overdrive artifacts.
//! - Anti-aliasing low-pass FIR before decimation (`output_rate < input_rate`), so energy
//!   above the output Nyquist (sibilants, fan/GPU noise) does not fold into the voice band.

use crate::{DspError, GEMINI_INPUT_SAMPLE_RATE, GEMINI_OUTPUT_SAMPLE_RATE, sanitize_sample};

/// Resampling interpolation mode.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub enum InterpolationMode {
    /// Linear interpolation (fast, low CPU overhead).
    Linear,
    /// Hermite / Catmull-Rom cubic spline interpolation (high fidelity, smooth C1 continuity).
    #[default]
    Cubic,
}

/// Taps of the anti-aliasing FIR (odd, linear phase). Blackman window: transition band
/// ~5.5/N of the input rate (~4 kHz at 48 kHz) and > 70 dB stop-band attenuation.
const ANTI_ALIAS_TAPS: usize = 63;

/// Anti-aliasing cut-off as a fraction of the output rate (0.45 => 7.2 kHz for 16 kHz).
const ANTI_ALIAS_CUTOFF: f64 = 0.45;

/// Windowed-sinc (Blackman) low-pass with cut-off `cutoff` in cycles/sample, unity DC gain.
fn design_low_pass(cutoff: f64, taps: usize) -> Vec<f32> {
    let m = (taps - 1) as f64;
    let mut h: Vec<f64> = (0..taps)
        .map(|n| {
            let x = n as f64 - m / 2.0;
            let sinc = if x == 0.0 {
                2.0 * cutoff
            } else {
                (2.0 * std::f64::consts::PI * cutoff * x).sin() / (std::f64::consts::PI * x)
            };
            let phase = 2.0 * std::f64::consts::PI * n as f64 / m;
            let window = 0.42 - 0.5 * phase.cos() + 0.08 * (2.0 * phase).cos();
            sinc * window
        })
        .collect();
    let sum: f64 = h.iter().sum();
    h.iter_mut().for_each(|c| *c /= sum);
    h.into_iter().map(|c| c as f32).collect()
}

/// Streaming audio resampler.
///
/// Maintains fractional phase and boundary sample history across successive chunks,
/// preventing pops, clicks, or phase discontinuities. When downsampling, input first
/// goes through a streaming anti-aliasing FIR (coefficients and delay line are allocated
/// once in `new`, never in the processing path).
#[derive(Debug, Clone)]
pub struct Resampler {
    input_rate: u32,
    output_rate: u32,
    mode: InterpolationMode,
    step: f64,
    pos: f64,
    history: Vec<f32>,
    scratch: Vec<f32>,
    initialized: bool,
    /// Anti-aliasing FIR coefficients; empty when not downsampling.
    fir_taps: Vec<f32>,
    /// Circular delay line of the FIR (same length as `fir_taps`).
    fir_state: Vec<f32>,
    fir_pos: usize,
}

impl Resampler {
    /// Creates a new streaming resampler with the given sample rates and interpolation mode.
    ///
    /// # Errors
    /// Returns `DspError::InvalidSampleRate` if either `input_rate` or `output_rate` is 0.
    pub fn new(
        input_rate: u32,
        output_rate: u32,
        mode: InterpolationMode,
    ) -> Result<Self, DspError> {
        if input_rate == 0 || output_rate == 0 {
            return Err(DspError::InvalidSampleRate {
                input_rate,
                output_rate,
            });
        }

        let step = input_rate as f64 / output_rate as f64;
        let fir_taps = if output_rate < input_rate {
            let cutoff = ANTI_ALIAS_CUTOFF * output_rate as f64 / input_rate as f64;
            design_low_pass(cutoff, ANTI_ALIAS_TAPS)
        } else {
            Vec::new()
        };
        let fir_state = vec![0.0; fir_taps.len()];
        Ok(Self {
            input_rate,
            output_rate,
            mode,
            step,
            pos: 0.0,
            history: Vec::with_capacity(128),
            scratch: Vec::with_capacity(256),
            initialized: false,
            fir_taps,
            fir_state,
            fir_pos: 0,
        })
    }

    /// Runs one (already sanitized) input sample through the anti-aliasing FIR.
    #[inline]
    fn anti_alias(&mut self, x: f32) -> f32 {
        let n = self.fir_taps.len();
        if n == 0 {
            return x;
        }
        self.fir_state[self.fir_pos] = x;
        // y[i] = sum_k h[k] * x[i - k]: newest sample (at `fir_pos`) first, walking the
        // circular delay line backwards and wrapping to its end.
        let (head, tail) = self.fir_state.split_at(self.fir_pos + 1);
        let acc: f32 = head
            .iter()
            .rev()
            .chain(tail.iter().rev())
            .zip(&self.fir_taps)
            .map(|(s, h)| s * h)
            .sum();
        self.fir_pos = (self.fir_pos + 1) % n;
        acc
    }

    /// Convenience constructor for cubic resampler (default recommended mode).
    pub fn cubic(input_rate: u32, output_rate: u32) -> Result<Self, DspError> {
        Self::new(input_rate, output_rate, InterpolationMode::Cubic)
    }

    /// Convenience constructor for linear resampler.
    pub fn linear(input_rate: u32, output_rate: u32) -> Result<Self, DspError> {
        Self::new(input_rate, output_rate, InterpolationMode::Linear)
    }

    /// Convenience constructor for microphone capture: resamples device rate (e.g. 44.1k/48k)
    /// to standard 16 kHz Gemini voice uplink using Cubic interpolation.
    pub fn capture(device_sample_rate: u32) -> Result<Self, DspError> {
        Self::capture_with_mode(device_sample_rate, InterpolationMode::Cubic)
    }

    /// Microphone capture constructor with explicit interpolation mode.
    pub fn capture_with_mode(
        device_sample_rate: u32,
        mode: InterpolationMode,
    ) -> Result<Self, DspError> {
        Self::new(device_sample_rate, GEMINI_INPUT_SAMPLE_RATE, mode)
    }

    /// Convenience constructor for speaker playback: resamples 24 kHz Gemini voice downlink
    /// to native device sample rate (e.g. 44.1k/48k) using Cubic interpolation.
    pub fn playback(device_sample_rate: u32) -> Result<Self, DspError> {
        Self::playback_with_mode(device_sample_rate, InterpolationMode::Cubic)
    }

    /// Speaker playback constructor with explicit interpolation mode.
    pub fn playback_with_mode(
        device_sample_rate: u32,
        mode: InterpolationMode,
    ) -> Result<Self, DspError> {
        Self::new(GEMINI_OUTPUT_SAMPLE_RATE, device_sample_rate, mode)
    }

    /// Returns the input sample rate in Hz.
    #[inline]
    pub fn input_rate(&self) -> u32 {
        self.input_rate
    }

    /// Returns the output sample rate in Hz.
    #[inline]
    pub fn output_rate(&self) -> u32 {
        self.output_rate
    }

    /// Returns the interpolation mode.
    #[inline]
    pub fn mode(&self) -> InterpolationMode {
        self.mode
    }

    /// Returns the input-to-output step ratio (`input_rate / output_rate`).
    #[inline]
    pub fn step(&self) -> f64 {
        self.step
    }

    /// Returns true if this is an identity pass-through resampler (`input_rate == output_rate`).
    #[inline]
    pub fn is_identity(&self) -> bool {
        self.input_rate == self.output_rate
    }

    /// Calculates an upper bound on output sample count for an input buffer of length `input_len`.
    #[inline]
    pub fn max_output_samples(&self, input_len: usize) -> usize {
        if self.is_identity() {
            input_len
        } else {
            ((input_len as f64 + self.history.len() as f64) / self.step).ceil() as usize + 8
        }
    }

    /// Calculates the expected theoretical number of resampled output samples for an input chunk.
    #[inline]
    pub fn expected_output_samples(&self, input_len: usize) -> usize {
        expected_output_len(input_len, self.input_rate, self.output_rate)
    }

    /// Resets streaming history and phase. Useful when starting a new stream or on barge-in.
    pub fn reset(&mut self) {
        self.history.clear();
        self.scratch.clear();
        self.pos = 0.0;
        self.initialized = false;
        self.fir_state.fill(0.0);
        self.fir_pos = 0;
    }

    /// Processes an input chunk of `f32` samples and appends resampled samples into `out`.
    pub fn process_into(&mut self, input: &[f32], out: &mut Vec<f32>) {
        if input.is_empty() {
            return;
        }

        if self.is_identity() {
            out.reserve(input.len());
            for &sample in input {
                out.push(sanitize_sample(sample).clamp(-1.0, 1.0));
            }
            return;
        }

        // Sanitize incoming samples and append to history buffer
        self.history.reserve(input.len() + 8);
        if !self.initialized {
            let first = sanitize_sample(input[0]).clamp(-1.0, 1.0);
            // Prime the FIR with the first sample: no start-up ramp from silence.
            self.fir_state.fill(first);
            match self.mode {
                InterpolationMode::Cubic => {
                    // Prepend boundary padding
                    self.history.push(first);
                    self.history.push(first);
                    self.pos = 2.0;
                }
                InterpolationMode::Linear => {
                    self.history.push(first);
                    self.pos = 1.0;
                }
            }
            self.initialized = true;
        }

        for &s in input {
            let filtered = self.anti_alias(sanitize_sample(s).clamp(-1.0, 1.0));
            self.history.push(filtered.clamp(-1.0, 1.0));
        }

        match self.mode {
            InterpolationMode::Linear => self.process_linear(out),
            InterpolationMode::Cubic => self.process_cubic(out),
        }
    }

    /// Processes an input chunk of `f32` samples into a newly allocated `Vec<f32>`.
    pub fn process(&mut self, input: &[f32]) -> Vec<f32> {
        let mut out = Vec::with_capacity(self.max_output_samples(input.len()));
        self.process_into(input, &mut out);
        out
    }

    /// Processes an input chunk of `f32` samples into pre-allocated slice `out`.
    ///
    /// Returns the number of resampled samples written to `out`.
    /// Zero heap allocations during steady-state streaming using the internal scratch buffer.
    ///
    /// Output that does not fit in `out` is **discarded** (the resampler phase has already
    /// advanced past it). Size `out` with at least
    /// [`max_output_samples(input.len())`](Self::max_output_samples) to never lose audio.
    pub fn process_slice(&mut self, input: &[f32], out: &mut [f32]) -> usize {
        if input.is_empty() || out.is_empty() {
            return 0;
        }

        if self.is_identity() {
            let count = input.len().min(out.len());
            for i in 0..count {
                out[i] = sanitize_sample(input[i]).clamp(-1.0, 1.0);
            }
            return count;
        }

        let mut scratch = core::mem::take(&mut self.scratch);
        scratch.clear();
        self.process_into(input, &mut scratch);
        let count = scratch.len().min(out.len());
        out[..count].copy_from_slice(&scratch[..count]);
        self.scratch = scratch;
        count
    }

    fn process_linear(&mut self, out: &mut Vec<f32>) {
        let max_pos = (self.history.len().saturating_sub(1)) as f64;
        while self.pos < max_pos {
            let idx = self.pos.floor() as usize;
            let t = (self.pos - idx as f64) as f32;
            let y0 = self.history[idx];
            let y1 = self.history[idx + 1];
            let sample = y0 + t * (y1 - y0);
            out.push(sample.clamp(-1.0, 1.0));
            self.pos += self.step;
        }

        let keep_from = (self.pos.floor() as usize).saturating_sub(1);
        if keep_from > 0 && keep_from < self.history.len() {
            self.history.drain(0..keep_from);
            self.pos -= keep_from as f64;
        }
    }

    fn process_cubic(&mut self, out: &mut Vec<f32>) {
        let max_pos = (self.history.len().saturating_sub(2)) as f64;
        while self.pos < max_pos {
            let idx = self.pos.floor() as usize;
            let t = (self.pos - idx as f64) as f32;
            let p0 = self.history[idx - 1];
            let p1 = self.history[idx];
            let p2 = self.history[idx + 1];
            let p3 = self.history[idx + 2];
            let sample = catmull_rom(p0, p1, p2, p3, t);
            out.push(sample.clamp(-1.0, 1.0));
            self.pos += self.step;
        }

        let keep_from = (self.pos.floor() as usize).saturating_sub(2);
        if keep_from > 0 && keep_from < self.history.len() {
            self.history.drain(0..keep_from);
            self.pos -= keep_from as f64;
        }
    }
}

/// Computes the exact expected number of output samples for a given input length and sample rate ratio.
#[inline]
pub fn expected_output_len(input_len: usize, input_rate: u32, output_rate: u32) -> usize {
    if input_rate == 0 || output_rate == 0 || input_len == 0 {
        return 0;
    }
    if input_rate == output_rate {
        return input_len;
    }
    // Round to nearest: (input_len * output_rate + input_rate / 2) / input_rate
    let numer = (input_len as u128)
        .saturating_mul(output_rate as u128)
        .saturating_add((input_rate as u128) / 2);
    let out = numer / (input_rate as u128);
    out.min(usize::MAX as u128) as usize
}

/// Catmull-Rom cubic spline interpolation across 4 sample points.
#[inline]
pub fn catmull_rom(p0: f32, p1: f32, p2: f32, p3: f32, t: f32) -> f32 {
    let t2 = t * t;
    let t3 = t2 * t;
    0.5 * ((2.0 * p1)
        + (-p0 + p2) * t
        + (2.0 * p0 - 5.0 * p1 + 4.0 * p2 - p3) * t2
        + (-p0 + 3.0 * p1 - 3.0 * p2 + p3) * t3)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn test_invalid_sample_rates() {
        assert!(Resampler::cubic(0, 16000).is_err());
        assert!(Resampler::cubic(48000, 0).is_err());
    }

    #[test]
    fn test_identity_resampling() {
        let mut resampler = Resampler::cubic(16000, 16000).unwrap();
        assert!(resampler.is_identity());

        let input = vec![0.0, 0.5, -0.5, 0.9, -0.9];
        let output = resampler.process(&input);
        assert_eq!(output, input);
    }

    #[test]
    fn test_sine_wave_frequency_preservation_downsample_48k_to_16k() {
        let in_rate = 48000;
        let out_rate = 16000;
        let mut resampler = Resampler::cubic(in_rate, out_rate).unwrap();

        // 400 Hz test tone, 0.1 seconds = 4800 input samples
        let freq = 400.0f32;
        let duration = 0.1f32;
        let in_count = (in_rate as f32 * duration) as usize;
        let input: Vec<f32> = (0..in_count)
            .map(|i| {
                let t = i as f32 / in_rate as f32;
                (2.0 * std::f32::consts::PI * freq * t).sin()
            })
            .collect();

        let output = resampler.process(&input);
        // Expected ~1600 samples at 16000 Hz
        let expected_count = (out_rate as f32 * duration) as usize;
        assert!(
            (output.len() as isize - expected_count as isize).abs() <= 4,
            "output len: {}, expected: {}",
            output.len(),
            expected_count
        );

        // Verify frequency by checking zero crossings (positive-going)
        let mut in_crossings = 0;
        for i in 1..input.len() {
            if input[i - 1] <= 0.0 && input[i] > 0.0 {
                in_crossings += 1;
            }
        }

        // The anti-aliasing FIR (linear phase) pre-rings with ~1e-3 amplitude around the
        // abrupt onset of the tone; ignore sub-threshold ripple when counting crossings.
        let mut out_crossings = 0;
        for i in 1..output.len() {
            if output[i - 1] <= 0.0 && output[i] > 1e-2 {
                out_crossings += 1;
            }
        }

        // In 0.1s, 400Hz has 40 cycles
        assert!(
            (in_crossings - 40i32).abs() <= 1,
            "in crossings: {in_crossings}"
        );
        assert!(
            (out_crossings - 40i32).abs() <= 1,
            "out crossings: {out_crossings}"
        );
    }

    #[test]
    fn test_sine_wave_frequency_preservation_upsample_24k_to_48k() {
        let in_rate = 24000;
        let out_rate = 48000;
        let mut resampler = Resampler::cubic(in_rate, out_rate).unwrap();

        // 1000 Hz tone, 0.05 seconds = 1200 samples
        let freq = 1000.0f32;
        let duration = 0.05f32;
        let in_count = (in_rate as f32 * duration) as usize;
        let input: Vec<f32> = (0..in_count)
            .map(|i| {
                let t = i as f32 / in_rate as f32;
                (2.0 * std::f32::consts::PI * freq * t).sin()
            })
            .collect();

        let output = resampler.process(&input);
        let expected_count = (out_rate as f32 * duration) as usize;
        assert!(
            (output.len() as isize - expected_count as isize).abs() <= 4,
            "output len: {}, expected: {}",
            output.len(),
            expected_count
        );

        let mut out_crossings = 0;
        for i in 1..output.len() {
            if output[i - 1] <= 0.0 && output[i] > 0.0 {
                out_crossings += 1;
            }
        }
        // In 0.05s, 1000Hz has 50 cycles
        assert!(
            (out_crossings - 50i32).abs() <= 1,
            "out crossings: {out_crossings}"
        );
    }

    #[test]
    fn test_streaming_chunk_continuity() {
        let in_rate = 44100;
        let out_rate = 16000;
        let mut resampler_stream = Resampler::cubic(in_rate, out_rate).unwrap();
        let mut resampler_batch = Resampler::cubic(in_rate, out_rate).unwrap();

        let total_samples = 4410; // 0.1s
        let input: Vec<f32> = (0..total_samples)
            .map(|i| (i as f32 * 0.05).sin())
            .collect();

        // Single batch run
        let batch_out = resampler_batch.process(&input);

        // Chunked stream run (128-sample chunks)
        let mut stream_out = Vec::new();
        for chunk in input.chunks(128) {
            resampler_stream.process_into(chunk, &mut stream_out);
        }

        // Compare lengths and values
        assert_eq!(batch_out.len(), stream_out.len());
        for (i, (&b, &s)) in batch_out.iter().zip(stream_out.iter()).enumerate() {
            assert!(
                (b - s).abs() < 1e-4,
                "mismatch at index {i}: batch={b}, stream={s}"
            );
        }
    }

    #[test]
    fn test_overdrive_clamping_on_resampling() {
        let mut resampler = Resampler::cubic(48000, 16000).unwrap();
        let overdriven = vec![2.0, 5.0, -10.0, 50.0];
        let output = resampler.process(&overdriven);
        for &s in &output {
            assert!((-1.0..=1.0).contains(&s), "sample out of bounds: {s}");
        }
    }

    #[test]
    fn test_capture_and_playback_constructors() {
        let cap48 = Resampler::capture(48000).unwrap();
        assert_eq!(cap48.input_rate(), 48000);
        assert_eq!(cap48.output_rate(), 16000);
        assert_eq!(cap48.mode(), InterpolationMode::Cubic);

        let cap44 = Resampler::capture(44100).unwrap();
        assert_eq!(cap44.input_rate(), 44100);
        assert_eq!(cap44.output_rate(), 16000);

        let play48 = Resampler::playback(48000).unwrap();
        assert_eq!(play48.input_rate(), 24000);
        assert_eq!(play48.output_rate(), 48000);

        let play44 = Resampler::playback(44100).unwrap();
        assert_eq!(play44.input_rate(), 24000);
        assert_eq!(play44.output_rate(), 44100);

        // Process slice test
        let mut res = Resampler::capture(48000).unwrap();
        let in_samples = vec![0.5f32; 480];
        let mut out_slice = [0.0f32; 200];
        let written = res.process_slice(&in_samples, &mut out_slice);
        assert!(written > 0 && written <= 165);
    }

    #[test]
    fn test_deterministic_resampler_output_lengths() {
        // 1. Integer ratio downsampling: 48000 -> 16000 (step = 3.0)
        let mut res48_to_16 = Resampler::cubic(48000, 16000).unwrap();
        assert_eq!(expected_output_len(480, 48000, 16000), 160);
        assert_eq!(expected_output_len(4800, 48000, 16000), 1600);

        // Process 10 chunks of 480 samples each (total 4800 samples = 0.1s)
        let mut total_48_to_16 = 0;
        let chunk48 = vec![0.1f32; 480];
        for _ in 0..10 {
            let out = res48_to_16.process(&chunk48);
            total_48_to_16 += out.len();
        }
        // Total output must equal 1600 samples (within ±1 sample boundary rounding)
        assert!(
            (total_48_to_16 as isize - 1600).abs() <= 1,
            "48k->16k total samples: {total_48_to_16}"
        );

        // 2. Integer ratio upsampling: 24000 -> 48000 (step = 0.5)
        let mut res24_to_48 = Resampler::cubic(24000, 48000).unwrap();
        assert_eq!(expected_output_len(240, 24000, 48000), 480);
        assert_eq!(expected_output_len(2400, 24000, 48000), 4800);

        let mut total_24_to_48 = 0;
        let chunk24 = vec![0.2f32; 240];
        for _ in 0..10 {
            let out = res24_to_48.process(&chunk24);
            total_24_to_48 += out.len();
        }
        // Total output accounts for cubic 4-point initial boundary padding latency (2 input frames = 4 output frames)
        assert!(
            (total_24_to_48 as isize - 4800).abs() <= 5,
            "24k->48k total samples: {total_24_to_48}"
        );

        // 3. Fractional ratio downsampling: 44100 -> 16000
        let mut res44_to_16 = Resampler::cubic(44100, 16000).unwrap();
        assert_eq!(expected_output_len(4410, 44100, 16000), 1600);

        let input44: Vec<f32> = (0..4410).map(|i| (i as f32 * 0.1).sin()).collect();
        let out44_to_16 = res44_to_16.process(&input44);
        assert!(
            (out44_to_16.len() as isize - 1600).abs() <= 5,
            "44.1k->16k length: {}",
            out44_to_16.len()
        );

        // 4. Fractional ratio upsampling: 24000 -> 44100
        let mut res24_to_44 = Resampler::cubic(24000, 44100).unwrap();
        assert_eq!(expected_output_len(2400, 24000, 44100), 4410);

        let input24: Vec<f32> = (0..2400).map(|i| (i as f32 * 0.1).sin()).collect();
        let out24_to_44 = res24_to_44.process(&input24);
        assert!(
            (out24_to_44.len() as isize - 4410).abs() <= 5,
            "24k->44.1k length: {}",
            out24_to_44.len()
        );

        // 5. Identity: 16000 -> 16000
        let mut res_id = Resampler::cubic(16000, 16000).unwrap();
        assert_eq!(expected_output_len(320, 16000, 16000), 320);
        let in_id = vec![0.5f32; 320];
        let out_id = res_id.process(&in_id);
        assert_eq!(out_id.len(), 320);
    }

    fn tone(freq: f32, rate: u32, amp: f32, n: usize) -> Vec<f32> {
        (0..n)
            .map(|i| amp * (2.0 * std::f32::consts::PI * freq * i as f32 / rate as f32).sin())
            .collect()
    }

    fn rms_after_warmup(out: &[f32]) -> f32 {
        let tail = &out[out.len() / 4..];
        (tail.iter().map(|s| s * s).sum::<f32>() / tail.len() as f32).sqrt()
    }

    /// Q2-07: al diezmar 48 kHz -> 16 kHz, un tono de 12 kHz (por encima del Nyquist
    /// de salida, 8 kHz) no debe plegarse como alias de 4 kHz dentro de la banda de voz.
    #[test]
    fn test_downsample_rejects_aliasing() {
        for mode in [InterpolationMode::Cubic, InterpolationMode::Linear] {
            let mut r = Resampler::new(48000, 16000, mode).unwrap();
            let mut out = Vec::new();
            for chunk in tone(12_000.0, 48000, 0.5, 48_000).chunks(960) {
                r.process_into(chunk, &mut out);
            }
            let rms = rms_after_warmup(&out);
            assert!(rms < 0.05, "{mode:?}: alias de 12 kHz con RMS {rms}");
        }
        // 44.1 kHz -> 16 kHz (paso fraccionario), tono de 11 kHz.
        let mut r = Resampler::capture(44100).unwrap();
        let out = r.process(&tone(11_000.0, 44100, 0.5, 44_100));
        let rms = rms_after_warmup(&out);
        assert!(rms < 0.05, "44.1k: alias de 11 kHz con RMS {rms}");
    }

    /// El filtro no puede comerse la banda de voz.
    #[test]
    fn test_downsample_keeps_voice_band() {
        let mut r = Resampler::capture(48000).unwrap();
        let out = r.process(&tone(1_000.0, 48000, 0.5, 48_000));
        let rms = rms_after_warmup(&out);
        let expected = 0.5 / std::f32::consts::SQRT_2;
        assert!((rms - expected).abs() < 0.02, "1 kHz atenuado: RMS {rms}");

        // DC constante: sin rampa inicial (estado del filtro precargado).
        let mut r = Resampler::capture(48000).unwrap();
        let out = r.process(&[0.25f32; 960]);
        assert!(out.iter().all(|&s| (s - 0.25).abs() < 1e-4), "{out:?}");
    }
}
