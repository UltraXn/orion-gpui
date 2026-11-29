use crate::ring::BoundedRingBuffer;
use serde::{Deserialize, Serialize};

pub const DEFAULT_BAR_COUNT: usize = 48;
pub const MIN_BAR_COUNT: usize = 32;
pub const MAX_BAR_COUNT: usize = 64;
pub const DEFAULT_AUDIO_HISTORY_CAPACITY: usize = 60;

/// Clamps a level to `[0.0, 1.0]`, mapping `NaN`/`inf` to `0.0` so they never reach GPUI (Q1-18).
#[inline]
fn sane_level(v: f32) -> f32 {
    if v.is_finite() {
        v.clamp(0.0, 1.0)
    } else {
        0.0
    }
}

/// Historical audio energy/amplitude level sample.
#[derive(Debug, Clone, Copy, PartialEq, Serialize, Deserialize)]
pub struct AudioLevelSample {
    pub timestamp: f64,
    pub rms: f32,
    pub peak: f32,
}

impl AudioLevelSample {
    pub fn new(timestamp: f64, rms: f32, peak: f32) -> Self {
        Self {
            timestamp,
            rms: sane_level(rms),
            peak: sane_level(peak),
        }
    }
}

/// Visual representation of real-time audio waveform energy and frequency distribution.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct WaveformState {
    pub bars: Vec<f32>,
    pub rms: f32,
    pub is_active: bool,
    pub last_update_ts: f64,
    pub history: BoundedRingBuffer<AudioLevelSample>,
}

impl Default for WaveformState {
    fn default() -> Self {
        Self::with_bar_count(DEFAULT_BAR_COUNT)
    }
}

impl WaveformState {
    pub fn with_bar_count(count: usize) -> Self {
        Self::with_bar_count_and_capacity(count, DEFAULT_AUDIO_HISTORY_CAPACITY)
    }

    pub fn with_bar_count_and_capacity(count: usize, history_capacity: usize) -> Self {
        let clamped = count.clamp(MIN_BAR_COUNT, MAX_BAR_COUNT);
        Self {
            bars: vec![0.0; clamped],
            rms: 0.0,
            is_active: false,
            last_update_ts: 0.0,
            history: BoundedRingBuffer::new(history_capacity),
        }
    }

    /// Number of bars in this waveform.
    pub fn bar_count(&self) -> usize {
        self.bars.len()
    }

    /// Returns the most recent audio level peak across all bars.
    pub fn peak(&self) -> f32 {
        self.bars.iter().copied().fold(0.0f32, f32::max)
    }

    /// Access the historical audio levels ring buffer.
    pub fn level_history(&self) -> &BoundedRingBuffer<AudioLevelSample> {
        &self.history
    }

    /// Mutable access to the historical audio levels ring buffer.
    pub fn level_history_mut(&mut self) -> &mut BoundedRingBuffer<AudioLevelSample> {
        &mut self.history
    }

    /// Sets the maximum capacity of the audio history ring buffer.
    pub fn set_history_capacity(&mut self, capacity: usize) {
        self.history.set_capacity(capacity);
    }

    /// Clears the audio level history buffer.
    pub fn clear_history(&mut self) {
        self.history.clear();
    }

    /// Converts the historical levels to a Vec in chronological order (oldest to newest).
    pub fn levels(&self) -> Vec<AudioLevelSample> {
        self.history.to_vec()
    }

    /// Resets all visual bars and RMS to absolute zero and marks inactive.
    pub fn flush_visuals(&mut self) {
        self.bars.fill(0.0);
        self.rms = 0.0;
        self.is_active = false;
    }

    /// Updates bars and optional RMS. Clamps values to [0.0, 1.0].
    /// Automatically resamples/fits incoming slices into the target bar count.
    /// Also records an `AudioLevelSample` into the bounded history ring buffer.
    pub fn update(&mut self, incoming_bars: &[f32], rms: Option<f32>, timestamp: f64) {
        if incoming_bars.is_empty() {
            self.flush_visuals();
            self.last_update_ts = timestamp;
            let sample = AudioLevelSample::new(timestamp, 0.0, 0.0);
            self.history.push(sample);
            return;
        }

        let target_len = self.bars.len();
        if incoming_bars.len() == target_len {
            for (dest, &src) in self.bars.iter_mut().zip(incoming_bars.iter()) {
                *dest = sane_level(src);
            }
        } else {
            // Nearest-neighbor / linear mapping to target bar count
            for (i, bar) in self.bars.iter_mut().enumerate() {
                let src_idx = (i * incoming_bars.len()) / target_len;
                *bar = sane_level(incoming_bars[src_idx.min(incoming_bars.len() - 1)]);
            }
        }

        let effective_rms = rms.unwrap_or_else(|| {
            if self.bars.is_empty() {
                0.0
            } else {
                let sum_sq: f32 = self.bars.iter().map(|b| b * b).sum();
                (sum_sq / self.bars.len() as f32).sqrt()
            }
        });

        self.rms = sane_level(effective_rms);
        self.is_active = self.rms > 0.01 || self.bars.iter().any(|&b| b > 0.02);
        self.last_update_ts = timestamp;

        let peak = self.peak();
        let sample = AudioLevelSample::new(timestamp, self.rms, peak);
        self.history.push(sample);
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn test_waveform_flush_visuals() {
        let mut wf = WaveformState::with_bar_count(48);
        wf.update(&[0.5; 48], Some(0.5), 100.0);
        assert!(wf.is_active);
        assert_eq!(wf.rms, 0.5);

        wf.flush_visuals();
        assert!(!wf.is_active);
        assert_eq!(wf.rms, 0.0);
        assert!(wf.bars.iter().all(|&b| b == 0.0));
    }

    #[test]
    fn test_waveform_resample_incoming() {
        let mut wf = WaveformState::with_bar_count(32);
        let input_bars = vec![0.8; 64];
        wf.update(&input_bars, Some(0.8), 123.0);
        assert_eq!(wf.bar_count(), 32);
        assert_eq!(wf.rms, 0.8);
        assert!(wf.bars.iter().all(|&b| (b - 0.8).abs() < 1e-4));
    }

    #[test]
    fn test_waveform_audio_level_history_eviction() {
        let mut wf = WaveformState::with_bar_count_and_capacity(48, 5);
        assert_eq!(wf.level_history().capacity(), 5);
        assert_eq!(wf.level_history().len(), 0);

        for i in 1..=8 {
            let bars = vec![i as f32 * 0.1; 48];
            wf.update(&bars, Some(i as f32 * 0.1), i as f64);
        }

        // Bounded capacity 5: kept samples 4..=8
        assert_eq!(wf.level_history().len(), 5);
        let oldest = wf.level_history().oldest().unwrap();
        assert_eq!(oldest.timestamp, 4.0);
        let newest = wf.level_history().newest().unwrap();
        assert_eq!(newest.timestamp, 8.0);
        assert!((newest.rms - 0.8).abs() < 1e-4);
    }

    #[test]
    fn test_waveform_history_capacity_resize() {
        let mut wf = WaveformState::with_bar_count_and_capacity(48, 10);
        for i in 1..=10 {
            wf.update(&[0.1; 48], Some(0.1), i as f64);
        }
        assert_eq!(wf.level_history().len(), 10);

        wf.set_history_capacity(3);
        assert_eq!(wf.level_history().len(), 3);
        assert_eq!(wf.level_history().oldest().unwrap().timestamp, 8.0);
        assert_eq!(wf.level_history().newest().unwrap().timestamp, 10.0);
    }
}
