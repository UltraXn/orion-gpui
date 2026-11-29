//! Audio metering, RMS/dB calculation, VAD energy estimation, and waveform bar extraction.
//!
//! Designed for real-time UI visualization (GPUI waveform widgets) and Voice Activity Detection (VAD).

use crate::sanitize_sample;

/// Default noise floor in decibels (dBFS) for silence.
pub const DEFAULT_DB_FLOOR: f32 = -96.0;

/// Default VAD threshold in dBFS to classify speech activity.
pub const DEFAULT_VAD_FLOOR_DB: f32 = -45.0;

/// Energy estimation snapshot for a frame of audio.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct EnergyEstimate {
    /// Root-mean-square amplitude in `[0.0, 1.0]`.
    pub rms: f32,
    /// RMS in decibels full scale (dBFS), clamped at `db_floor`.
    pub rms_db: f32,
    /// Absolute peak sample value in `[0.0, 1.0]`.
    pub peak: f32,
    /// Whether the frame is classified as voice/speech active against the threshold.
    pub is_active: bool,
}

/// Computes the Root-Mean-Square (RMS) amplitude of a slice of `f32` audio samples.
///
/// Returns 0.0 if `samples` is empty.
#[inline]
pub fn compute_rms(samples: &[f32]) -> f32 {
    if samples.is_empty() {
        return 0.0;
    }
    let mut sum_sq = 0.0f32;
    for &sample in samples {
        let s = sanitize_sample(sample);
        sum_sq += s * s;
    }
    (sum_sq / (samples.len() as f32)).sqrt().clamp(0.0, 1.0)
}

/// Converts a linear RMS amplitude value to decibels full scale (dBFS).
///
/// Values below `10^(db_floor / 20)` are clamped to `db_floor`.
#[inline]
pub fn rms_to_db(rms: f32, db_floor: f32) -> f32 {
    let floor = if db_floor.is_finite() {
        db_floor
    } else {
        DEFAULT_DB_FLOOR
    };
    let safe_rms = sanitize_sample(rms).clamp(0.0, 1.0);
    if safe_rms <= 1e-9 {
        return floor;
    }
    let db = 20.0 * safe_rms.log10();
    db.max(floor)
}

/// Computes the RMS amplitude in dBFS for a slice of `f32` audio samples.
#[inline]
pub fn compute_rms_db(samples: &[f32], db_floor: f32) -> f32 {
    let rms = compute_rms(samples);
    rms_to_db(rms, db_floor)
}

/// Computes the absolute peak sample value of a slice of `f32` audio samples in `[0.0, 1.0]`.
///
/// Overdriven samples are clamped to 1.0. Returns 0.0 if `samples` is empty.
#[inline]
pub fn compute_peak(samples: &[f32]) -> f32 {
    let mut peak = 0.0f32;
    for &sample in samples {
        let s = sanitize_sample(sample).abs();
        if s > peak {
            peak = s;
        }
    }
    peak.clamp(0.0, 1.0)
}

/// Converts a linear peak amplitude value to decibels full scale (dBFS).
///
/// Values below `1e-9` are clamped to `db_floor`.
#[inline]
pub fn peak_to_db(peak: f32, db_floor: f32) -> f32 {
    rms_to_db(peak, db_floor)
}

/// Computes the peak sample amplitude in dBFS for a slice of `f32` audio samples.
#[inline]
pub fn compute_peak_db(samples: &[f32], db_floor: f32) -> f32 {
    let peak = compute_peak(samples);
    peak_to_db(peak, db_floor)
}

/// Computes both RMS and absolute peak linear amplitudes in a single pass.
///
/// Returns `(rms, peak)`, both bounded in `[0.0, 1.0]`.
#[inline]
pub fn compute_rms_and_peak(samples: &[f32]) -> (f32, f32) {
    if samples.is_empty() {
        return (0.0, 0.0);
    }
    let mut sum_sq = 0.0f32;
    let mut peak = 0.0f32;
    for &sample in samples {
        let s = sanitize_sample(sample).abs();
        if s > peak {
            peak = s;
        }
        sum_sq += s * s;
    }
    let rms = (sum_sq / (samples.len() as f32)).sqrt().clamp(0.0, 1.0);
    (rms, peak.clamp(0.0, 1.0))
}

/// Computes both RMS and absolute peak in decibels full scale (dBFS) in a single pass.
///
/// Returns `(rms_db, peak_db)`.
#[inline]
pub fn compute_rms_and_peak_db(samples: &[f32], db_floor: f32) -> (f32, f32) {
    let (rms, peak) = compute_rms_and_peak(samples);
    (rms_to_db(rms, db_floor), peak_to_db(peak, db_floor))
}

/// Estimates energy, peak, RMS, and VAD voice activity for a slice of `f32` samples.
pub fn estimate_energy(samples: &[f32], vad_threshold_db: f32, db_floor: f32) -> EnergyEstimate {
    let floor = if db_floor.is_finite() {
        db_floor
    } else {
        DEFAULT_DB_FLOOR
    };
    if samples.is_empty() {
        return EnergyEstimate {
            rms: 0.0,
            rms_db: floor,
            peak: 0.0,
            is_active: false,
        };
    }

    let mut sum_sq = 0.0f32;
    let mut peak = 0.0f32;

    for &sample in samples {
        let s = sanitize_sample(sample).abs();
        if s > peak {
            peak = s;
        }
        sum_sq += s * s;
    }

    let rms = (sum_sq / (samples.len() as f32)).sqrt().clamp(0.0, 1.0);
    let rms_db = rms_to_db(rms, floor);
    let is_active = rms_db >= vad_threshold_db;

    EnergyEstimate {
        rms,
        rms_db,
        peak: peak.clamp(0.0, 1.0),
        is_active,
    }
}

/// Simple VAD energy decision check: returns true if the frame RMS dB meets or exceeds `vad_threshold_db`.
#[inline]
pub fn compute_vad_energy(samples: &[f32], vad_threshold_db: f32) -> bool {
    compute_rms_db(samples, DEFAULT_DB_FLOOR) >= vad_threshold_db
}

/// Extracts real-time normalized waveform visualization bars into pre-allocated `out` slice.
///
/// Each bar is normalized to `[0.0, 1.0]`. If `samples` is empty, zeroes the `out` slice.
/// Zero-allocation for audio render loops.
pub fn compute_waveform_bars_slice(samples: &[f32], out: &mut [f32]) {
    let num_bars = out.len();
    if num_bars == 0 {
        return;
    }
    if samples.is_empty() {
        out.fill(0.0);
        return;
    }

    let sample_count = samples.len();
    if sample_count <= num_bars {
        for i in 0..num_bars {
            if i < sample_count {
                out[i] = sanitize_sample(samples[i]).abs().clamp(0.0, 1.0);
            } else {
                out[i] = 0.0;
            }
        }
        return;
    }

    for (b, bar) in out.iter_mut().enumerate().take(num_bars) {
        let start = (b * sample_count) / num_bars;
        let end = ((b + 1) * sample_count) / num_bars;
        let slice = &samples[start..end];

        let mut sum_sq = 0.0f32;
        let mut peak = 0.0f32;
        for &sample in slice {
            let s = sanitize_sample(sample).abs();
            if s > peak {
                peak = s;
            }
            sum_sq += s * s;
        }

        let rms = if !slice.is_empty() {
            (sum_sq / (slice.len() as f32)).sqrt()
        } else {
            0.0
        };

        // Combine RMS and peak (70% RMS, 30% Peak) for dynamic visual punch
        let bar_val = (0.7 * rms + 0.3 * peak).clamp(0.0, 1.0);
        *bar = bar_val;
    }
}

/// Extracts normalized waveform visualization bars into `out`: resizes `out` to
/// `num_bars` and overwrites it (it does not append).
pub fn compute_waveform_bars_into(samples: &[f32], num_bars: usize, out: &mut Vec<f32>) {
    out.resize(num_bars, 0.0);
    compute_waveform_bars_slice(samples, out);
}

/// Extracts real-time normalized waveform visualization bars (`[0.0, 1.0]`).
///
/// Useful for drawing HUD spectrum bars (32, 48, or 64 bars).
pub fn compute_waveform_bars(samples: &[f32], num_bars: usize) -> Vec<f32> {
    let mut bars = vec![0.0f32; num_bars];
    compute_waveform_bars_slice(samples, &mut bars);
    bars
}

/// Extracts normalized waveform visualization bars directly from raw little-endian signed 16-bit PCM bytes.
pub fn compute_waveform_bars_pcm16_le_into(bytes: &[u8], num_bars: usize, out: &mut Vec<f32>) {
    let samples = crate::pcm::bytes_le_to_f32(bytes);
    compute_waveform_bars_into(&samples, num_bars, out);
}

/// Extracts normalized waveform visualization bars directly from raw little-endian signed 16-bit PCM bytes.
pub fn compute_waveform_bars_pcm16_le(bytes: &[u8], num_bars: usize) -> Vec<f32> {
    let mut bars = vec![0.0f32; num_bars];
    let samples = crate::pcm::bytes_le_to_f32(bytes);
    compute_waveform_bars_slice(&samples, &mut bars);
    bars
}

/// Extracts temporal envelope visualization bars into pre-allocated `out` slice.
///
/// Computes peak and RMS envelope across uniform time windows. Zero allocation.
#[inline]
pub fn compute_envelope_bars_slice(samples: &[f32], out: &mut [f32]) {
    compute_waveform_bars_slice(samples, out);
}

/// Extracts temporal envelope visualization bars into a newly allocated `Vec<f32>`.
#[inline]
pub fn compute_envelope_bars(samples: &[f32], num_bars: usize) -> Vec<f32> {
    compute_waveform_bars(samples, num_bars)
}

/// Extracts frequency spectrum visualization bars using a pure-Rust bandpass filter bank.
///
/// Distributes `out.len()` frequency bins logarithmically from ~80 Hz up to Nyquist (or 8 kHz).
/// Returns normalized magnitude values in `[0.0, 1.0]`. Zero external dependencies.
pub fn compute_spectrum_bars_slice(samples: &[f32], sample_rate: u32, out: &mut [f32]) {
    let num_bars = out.len();
    if num_bars == 0 {
        return;
    }
    if samples.is_empty() || sample_rate == 0 {
        out.fill(0.0);
        return;
    }

    let min_freq = 80.0f32;
    let nyquist = (sample_rate as f32 * 0.5).max(min_freq * 2.0);
    let max_freq = nyquist.min(8000.0);
    let two_pi = 2.0 * std::f32::consts::PI;
    let sr = sample_rate as f32;

    for (i, bar) in out.iter_mut().enumerate().take(num_bars) {
        let t = if num_bars > 1 {
            i as f32 / (num_bars - 1) as f32
        } else {
            0.5
        };
        let freq = min_freq * (max_freq / min_freq).powf(t);
        let omega = two_pi * (freq / sr).clamp(0.001, 0.499);
        let q = 1.8f32; // Standard graphic equalizer Q
        let alpha = omega.sin() / (2.0 * q);

        let b0 = alpha;
        let a0 = 1.0 + alpha;
        let a1 = -2.0 * omega.cos();
        let a2 = 1.0 - alpha;

        let b0_norm = b0 / a0;
        let a1_norm = a1 / a0;
        let a2_norm = a2 / a0;

        let mut x1 = 0.0f32;
        let mut x2 = 0.0f32;
        let mut y1 = 0.0f32;
        let mut y2 = 0.0f32;
        let mut sum_sq = 0.0f32;

        for &sample in samples {
            let x0 = sanitize_sample(sample);
            let y0 = b0_norm * (x0 - x2) - a1_norm * y1 - a2_norm * y2;
            x2 = x1;
            x1 = x0;
            y2 = y1;
            y1 = y0;
            sum_sq += y0 * y0;
        }

        let rms = (sum_sq / (samples.len() as f32)).sqrt();
        let mag = (rms * std::f32::consts::SQRT_2).clamp(0.0, 1.0);
        *bar = mag;
    }
}

/// Extracts frequency spectrum visualization bars into a newly allocated `Vec<f32>`.
pub fn compute_spectrum_bars(samples: &[f32], sample_rate: u32, num_bars: usize) -> Vec<f32> {
    let mut bars = vec![0.0f32; num_bars];
    compute_spectrum_bars_slice(samples, sample_rate, &mut bars);
    bars
}

/// Exponential Moving Average (EMA) smoother for waveform visualization bars.
///
/// `alpha` in `[0.0, 1.0]`: higher values react faster, lower values are smoother.
pub fn smooth_bars_ema(current: &[f32], previous: &[f32], alpha: f32, out: &mut [f32]) {
    let len = current.len().min(previous.len()).min(out.len());
    let a = sanitize_sample(alpha).clamp(0.0, 1.0);
    let inv_a = 1.0 - a;
    for i in 0..len {
        let cur = sanitize_sample(current[i]).clamp(0.0, 1.0);
        let prev = sanitize_sample(previous[i]).clamp(0.0, 1.0);
        out[i] = (a * cur + inv_a * prev).clamp(0.0, 1.0);
    }
}

/// Asymmetric attack/release smoother for audio waveform bars.
///
/// Uses `attack` when signal rises (fast reaction) and `release` when signal falls (smooth decay).
pub fn smooth_bars_attack_release(
    current: &[f32],
    previous: &[f32],
    attack: f32,
    release: f32,
    out: &mut [f32],
) {
    let len = current.len().min(previous.len()).min(out.len());
    let att = sanitize_sample(attack).clamp(0.0, 1.0);
    let rel = sanitize_sample(release).clamp(0.0, 1.0);

    for i in 0..len {
        let cur = sanitize_sample(current[i]).clamp(0.0, 1.0);
        let prev = sanitize_sample(previous[i]).clamp(0.0, 1.0);
        let factor = if cur > prev { att } else { rel };
        out[i] = (prev + factor * (cur - prev)).clamp(0.0, 1.0);
    }
}

/// Stateful waveform smoother for real-time GUI bars.
#[derive(Debug, Clone)]
pub struct WaveformSmoother {
    bars: Vec<f32>,
    /// Preallocated work buffers: `update` runs at UI frame rate and must not allocate.
    raw: Vec<f32>,
    smoothed: Vec<f32>,
    attack: f32,
    release: f32,
}

impl WaveformSmoother {
    /// Creates a new waveform smoother with the given bar count, attack, and release coefficients.
    pub fn new(num_bars: usize, attack: f32, release: f32) -> Self {
        Self {
            bars: vec![0.0f32; num_bars],
            raw: vec![0.0f32; num_bars],
            smoothed: vec![0.0f32; num_bars],
            attack: sanitize_sample(attack).clamp(0.0, 1.0),
            release: sanitize_sample(release).clamp(0.0, 1.0),
        }
    }

    /// Default HUD smoother: fast attack (0.75) and smooth release decay (0.25).
    pub fn default_hud(num_bars: usize) -> Self {
        Self::new(num_bars, 0.75, 0.25)
    }

    /// Resets all bars to zero.
    pub fn reset(&mut self) {
        self.bars.fill(0.0);
    }

    /// Updates smoothed bars with raw input samples and returns a slice to smoothed bars.
    pub fn update(&mut self, samples: &[f32]) -> &[f32] {
        compute_waveform_bars_slice(samples, &mut self.raw);
        smooth_bars_attack_release(
            &self.raw,
            &self.bars,
            self.attack,
            self.release,
            &mut self.smoothed,
        );
        std::mem::swap(&mut self.bars, &mut self.smoothed);
        &self.bars
    }

    /// Returns the current smoothed bar values.
    #[inline]
    pub fn bars(&self) -> &[f32] {
        &self.bars
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn test_compute_rms_and_db() {
        assert_eq!(compute_rms(&[]), 0.0);
        assert_eq!(compute_rms_db(&[], -96.0), -96.0);

        // Constant DC signal of 1.0
        let dc = vec![1.0; 100];
        let rms = compute_rms(&dc);
        assert!((rms - 1.0).abs() < 1e-5);
        let db = rms_to_db(rms, -96.0);
        assert!((db - 0.0).abs() < 1e-4); // 0 dBFS

        // Sine wave of amplitude 1.0 -> theoretical RMS = 1 / sqrt(2) ≈ 0.7071
        let sine: Vec<f32> = (0..1000).map(|i| (i as f32 * 0.1).sin()).collect();
        let sine_rms = compute_rms(&sine);
        assert!(
            (sine_rms - std::f32::consts::FRAC_1_SQRT_2).abs() < 0.05,
            "sine rms: {sine_rms}"
        );
        let sine_db = rms_to_db(sine_rms, -96.0);
        assert!((sine_db - (-3.01)).abs() < 0.5);
    }

    #[test]
    fn test_vad_energy_estimation() {
        let silence = vec![0.0f32; 160];
        let est_silence = estimate_energy(&silence, -45.0, -96.0);
        assert!(!est_silence.is_active);
        assert_eq!(est_silence.rms, 0.0);
        assert_eq!(est_silence.rms_db, -96.0);

        let active_signal = vec![0.5f32; 160];
        let est_active = estimate_energy(&active_signal, -45.0, -96.0);
        assert!(est_active.is_active);
        assert!(est_active.rms_db > -45.0);
    }

    #[test]
    fn test_compute_waveform_bars_normalization_and_bounds() {
        let empty_bars = compute_waveform_bars(&[], 16);
        assert_eq!(empty_bars.len(), 16);
        assert!(empty_bars.iter().all(|&b| b == 0.0));

        let samples = vec![0.1, -0.5, 0.8, -0.9, 0.3, -0.2, 0.7, -0.4];
        let bars = compute_waveform_bars(&samples, 4);
        assert_eq!(bars.len(), 4);
        for &b in &bars {
            assert!((0.0..=1.0).contains(&b), "bar out of range: {b}");
        }

        // Test overdriven samples
        let overdriven = vec![2.0, -5.0, 10.0, -100.0];
        let over_bars = compute_waveform_bars(&overdriven, 2);
        for &b in &over_bars {
            assert!((0.0..=1.0).contains(&b), "overdriven bar out of range: {b}");
        }
    }

    #[test]
    fn test_waveform_smoother_attack_release() {
        let mut smoother = WaveformSmoother::new(4, 0.8, 0.2);
        assert_eq!(smoother.bars(), &[0.0, 0.0, 0.0, 0.0]);

        // Loud signal triggers attack
        let loud = vec![1.0; 40];
        let step1 = smoother.update(&loud).to_vec();
        for &b in &step1 {
            assert!(b > 0.5, "attack did not rise: {b}");
        }

        // Silence triggers slow release decay
        let silence = vec![0.0; 40];
        let step2 = smoother.update(&silence).to_vec();
        for i in 0..4 {
            assert!(
                step2[i] < step1[i],
                "release did not decay: {} vs {}",
                step2[i],
                step1[i]
            );
            assert!(step2[i] > 0.0, "decayed too fast: {}", step2[i]);
        }
    }

    #[test]
    fn test_deterministic_known_sine_wave_rms_and_peak_dbfs() {
        // Known pure sine wave: 1000 Hz tone at 16000 Hz sample rate (16 samples per cycle)
        // 100 complete cycles = exactly 1600 samples
        let sample_rate = 16000.0f32;
        let freq = 1000.0f32;
        let num_samples = 1600; // 100 integer cycles
        let two_pi = 2.0 * std::f32::consts::PI;

        // 1. Full-scale sine wave: amplitude A = 1.0 (Peak = 0.0 dBFS)
        // Theoretical RMS = 1.0 / sqrt(2) ≈ 0.70710678
        // Theoretical RMS dBFS = 20 * log10(1 / sqrt(2)) ≈ -3.01029995 dBFS
        let full_sine: Vec<f32> = (0..num_samples)
            .map(|i| (two_pi * freq * (i as f32) / sample_rate).sin())
            .collect();

        let rms_full = compute_rms(&full_sine);
        assert!(
            (rms_full - (1.0 / std::f32::consts::SQRT_2)).abs() < 1e-4,
            "RMS full-scale mismatch: {rms_full}"
        );
        let rms_db_full = compute_rms_db(&full_sine, -96.0);
        assert!(
            (rms_db_full - (-3.0103)).abs() < 1e-3,
            "RMS dBFS full-scale mismatch: {rms_db_full}"
        );

        let peak_full = compute_peak(&full_sine);
        assert!(
            (peak_full - 1.0).abs() < 1e-4,
            "Peak full mismatch: {peak_full}"
        );
        let peak_db_full = compute_peak_db(&full_sine, -96.0);
        assert!(
            (peak_db_full - 0.0).abs() < 1e-3,
            "Peak dBFS full mismatch: {peak_db_full}"
        );

        // Single pass RMS and Peak verification
        let (r, p) = compute_rms_and_peak(&full_sine);
        assert_eq!(r, rms_full);
        assert_eq!(p, peak_full);

        let (r_db, p_db) = compute_rms_and_peak_db(&full_sine, -96.0);
        assert_eq!(r_db, rms_db_full);
        assert_eq!(p_db, peak_db_full);

        // 2. Half-scale sine wave: amplitude A = 0.5 (Peak = -6.02 dBFS)
        // Theoretical RMS = 0.5 / sqrt(2) ≈ 0.35355339
        // Theoretical RMS dBFS = 20 * log10(0.5 / sqrt(2)) ≈ -9.03089987 dBFS
        let half_sine: Vec<f32> = full_sine.iter().map(|&s| s * 0.5).collect();
        let rms_half = compute_rms(&half_sine);
        assert!(
            (rms_half - (0.5 / std::f32::consts::SQRT_2)).abs() < 1e-4,
            "RMS half-scale mismatch: {rms_half}"
        );
        let rms_db_half = compute_rms_db(&half_sine, -96.0);
        assert!(
            (rms_db_half - (-9.0309)).abs() < 1e-3,
            "RMS dBFS half-scale mismatch: {rms_db_half}"
        );

        let peak_half = compute_peak(&half_sine);
        assert!((peak_half - 0.5).abs() < 1e-4);
        let peak_db_half = compute_peak_db(&half_sine, -96.0);
        assert!((peak_db_half - (-6.0206)).abs() < 1e-3);

        // 3. Perfect digital silence
        let silence = vec![0.0f32; 320];
        assert_eq!(compute_rms(&silence), 0.0);
        assert_eq!(compute_rms_db(&silence, -96.0), -96.0);
        assert_eq!(compute_peak(&silence), 0.0);
        assert_eq!(compute_peak_db(&silence, -96.0), -96.0);

        // 4. Square wave of amplitude 1.0 (RMS = 1.0, dBFS = 0.0)
        let square: Vec<f32> = (0..320)
            .map(|i| if i % 2 == 0 { 1.0 } else { -1.0 })
            .collect();
        assert!((compute_rms(&square) - 1.0).abs() < 1e-5);
        assert!((compute_rms_db(&square, -96.0) - 0.0).abs() < 1e-4);
        assert!((compute_peak(&square) - 1.0).abs() < 1e-5);
        assert!((compute_peak_db(&square, -96.0) - 0.0).abs() < 1e-4);
    }

    #[test]
    fn test_spectrum_bars_and_envelope() {
        let sample_rate = 16000;
        let num_bars = 16;

        // Silence gives all zero bars
        let silence_bars = compute_spectrum_bars(&[], sample_rate, num_bars);
        assert_eq!(silence_bars.len(), num_bars);
        assert!(silence_bars.iter().all(|&b| b == 0.0));

        // 1000 Hz tone should peak in the mid-frequency bins
        let two_pi = 2.0 * std::f32::consts::PI;
        let tone: Vec<f32> = (0..1600)
            .map(|i| (two_pi * 1000.0 * (i as f32) / (sample_rate as f32)).sin())
            .collect();

        let bars = compute_spectrum_bars(&tone, sample_rate, num_bars);
        assert_eq!(bars.len(), num_bars);

        // Find max bar index
        let (max_idx, &max_val) = bars
            .iter()
            .enumerate()
            .max_by(|a, b| a.1.partial_cmp(b.1).unwrap())
            .unwrap();

        assert!(max_val > 0.5, "peak magnitude too low: {max_val}");
        // 1000 Hz in range 80Hz..8000Hz logarithmically should fall in middle bins (around 6..11)
        assert!(
            (4..=12).contains(&max_idx),
            "1000 Hz peak was at unexpected bin {max_idx}"
        );

        // Envelope bars verification
        let env_bars = compute_envelope_bars(&tone, 8);
        assert_eq!(env_bars.len(), 8);
        for &b in &env_bars {
            assert!(b > 0.5 && b <= 1.0, "envelope out of expected range: {b}");
        }
    }
}
