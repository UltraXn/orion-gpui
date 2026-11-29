//! Pure geometry calculations for waveform spectrum and amplitude bars.
//!
//! Provides `WaveformGeometry::compute_bar_rects` and dual-track layout helpers,
//! animation decay smoothing, peak-hold mechanics, and envelope point generation,
//! strictly decoupled from GPUI rendering contexts for fast, deterministic unit testing.

/// 2D rectangular bounds for layout calculation.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct LayoutBounds {
    pub x: f32,
    pub y: f32,
    pub width: f32,
    pub height: f32,
}

impl LayoutBounds {
    #[inline]
    pub const fn new(x: f32, y: f32, width: f32, height: f32) -> Self {
        Self {
            x,
            y,
            width,
            height,
        }
    }

    #[inline]
    pub fn is_valid(&self) -> bool {
        self.width > 0.0 && self.height > 0.0 && self.width.is_finite() && self.height.is_finite()
    }
}

/// A computed bar rectangle ready for painting with rounded corners.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct BarRect {
    pub x: f32,
    pub y: f32,
    pub width: f32,
    pub height: f32,
    pub corner_radius: f32,
    /// Clamped normalized amplitude [0.0, 1.0] represented by this bar.
    pub amplitude: f32,
}

/// A floating peak marker cap indicating the highest held amplitude.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct PeakMarker {
    pub x: f32,
    pub y: f32,
    pub width: f32,
    pub thickness: f32,
    pub amplitude: f32,
}

/// A point along the continuous waveform envelope curve.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct EnvelopePoint {
    pub x: f32,
    pub y: f32,
}

/// Discrete audio-visual operational states of the HUD waveform.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub enum AudioVisualState {
    /// Silence / Idle: flatline or ambient breathing indicator.
    #[default]
    Silence,
    /// User speaking: user mic spectrum active (Electric Cyan).
    UserSpeaking,
    /// Orion speaking: Orion voice spectrum active (Violet / Amber).
    OrionSpeaking,
    /// Barge-in: user interrupted Orion while speaking (Crimson flash).
    BargeIn,
}

impl AudioVisualState {
    /// Determines the active state from operational flags.
    #[inline]
    pub fn determine(is_interrupted: bool, is_speaking: bool, mic_active: bool) -> Self {
        if is_interrupted {
            Self::BargeIn
        } else if is_speaking {
            Self::OrionSpeaking
        } else if mic_active {
            Self::UserSpeaking
        } else {
            Self::Silence
        }
    }

    /// Whether any party is actively generating speech audio.
    #[inline]
    pub fn is_voice_active(&self) -> bool {
        matches!(
            self,
            Self::UserSpeaking | Self::OrionSpeaking | Self::BargeIn
        )
    }

    /// Whether the barge-in interruption state is currently triggered.
    #[inline]
    pub fn is_barge_in(&self) -> bool {
        matches!(self, Self::BargeIn)
    }
}

/// Alignment style for individual waveform bars.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub enum BarAlignment {
    /// Bars expand symmetrically upwards and downwards from the vertical center baseline.
    #[default]
    CenterMirrored,
    /// Bars expand upwards from the baseline (bottom of the given bounds or split-half).
    Upward,
    /// Bars expand downwards from the baseline (top of the given bounds or split-half).
    Downward,
}

/// Configuration for smooth attack, release decay, and peak-hold animation.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct WaveformDecayConfig {
    /// Fast attack factor [0.0, 1.0] when signal rises.
    pub attack_factor: f32,
    /// Smooth decay factor [0.0, 1.0] when signal drops.
    pub decay_factor: f32,
    /// Number of consecutive frames/ticks a peak is held before decaying.
    pub peak_hold_frames: u32,
    /// Linear decay amount per frame/tick after peak hold expires.
    pub peak_decay_rate: f32,
}

impl Default for WaveformDecayConfig {
    fn default() -> Self {
        Self {
            attack_factor: 0.80,
            decay_factor: 0.25,
            peak_hold_frames: 18,
            peak_decay_rate: 0.02,
        }
    }
}

/// Buffer managing smooth exponential decay and peak-hold tracking across animation frames.
#[derive(Debug, Clone, PartialEq)]
pub struct PeakHoldBuffer {
    pub smoothed: Vec<f32>,
    pub peaks: Vec<f32>,
    pub hold_timers: Vec<u32>,
}

impl PeakHoldBuffer {
    /// Creates a buffer for `size` bars initialized to zero.
    pub fn new(size: usize) -> Self {
        Self {
            smoothed: vec![0.0; size],
            peaks: vec![0.0; size],
            hold_timers: vec![0; size],
        }
    }

    /// Number of bars tracked by this buffer.
    #[inline]
    pub fn len(&self) -> usize {
        self.smoothed.len()
    }

    /// Whether the buffer is empty.
    #[inline]
    pub fn is_empty(&self) -> bool {
        self.smoothed.is_empty()
    }

    /// Resizes the buffer to match a new bar count, preserving existing smoothed values where possible.
    pub fn resize(&mut self, new_size: usize) {
        self.smoothed.resize(new_size, 0.0);
        self.peaks.resize(new_size, 0.0);
        self.hold_timers.resize(new_size, 0);
    }

    /// Flushes all smoothed amplitudes, peaks, and hold timers to zero.
    pub fn reset(&mut self) {
        self.smoothed.fill(0.0);
        self.peaks.fill(0.0);
        self.hold_timers.fill(0);
    }

    /// Advances the smoothing and peak-hold tracking with target amplitudes.
    pub fn update(&mut self, target_amplitudes: &[f32], config: &WaveformDecayConfig) {
        self.update_elapsed(target_amplitudes, config, 1.0, 1);
    }

    pub(crate) fn update_elapsed(
        &mut self,
        target_amplitudes: &[f32],
        config: &WaveformDecayConfig,
        frames: f32,
        hold_ticks: u32,
    ) {
        let count = self.smoothed.len();
        if count == 0 {
            return;
        }

        let attack = 1.0 - (1.0 - config.attack_factor.clamp(0.0, 1.0)).powf(frames);
        let decay = 1.0 - (1.0 - config.decay_factor.clamp(0.0, 1.0)).powf(frames);
        let peak_decay = config.peak_decay_rate.max(0.0);

        for i in 0..count {
            let target = if i < target_amplitudes.len() {
                WaveformGeometry::clamp_amplitude(target_amplitudes[i])
            } else {
                0.0
            };

            let cur_smoothed = self.smoothed[i];
            let new_smoothed = if target > cur_smoothed {
                cur_smoothed + attack * (target - cur_smoothed)
            } else {
                cur_smoothed - decay * (cur_smoothed - target)
            };
            let clamped_smoothed = WaveformGeometry::clamp_amplitude(new_smoothed);
            self.smoothed[i] = clamped_smoothed;

            // Peak-hold logic
            let cur_peak = self.peaks[i];
            if clamped_smoothed >= cur_peak {
                self.peaks[i] = clamped_smoothed;
                self.hold_timers[i] = config.peak_hold_frames;
            } else {
                let held = self.hold_timers[i].min(hold_ticks);
                self.hold_timers[i] -= held;
                self.peaks[i] =
                    (cur_peak - peak_decay * (hold_ticks - held) as f32).max(clamped_smoothed);
            }
        }
    }
}

/// Layout options for bar geometry generation.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct BarLayoutConfig {
    /// Desired width of each bar in pixels. If `auto_fit` is true, width is dynamically scaled.
    pub bar_width: f32,
    /// Spacing between adjacent bars in pixels.
    pub bar_gap: f32,
    /// Minimum height of a bar in pixels (e.g. flatline / idle indicator).
    pub min_bar_height: f32,
    /// Corner radius for pill-shaped bars.
    pub corner_radius: f32,
    /// Direction/alignment of bar expansion.
    pub alignment: BarAlignment,
    /// If true, scales bar width and gap to fill the available width evenly.
    pub auto_fit: bool,
}

impl Default for BarLayoutConfig {
    fn default() -> Self {
        Self {
            bar_width: 4.0,
            bar_gap: 2.0,
            min_bar_height: 2.0,
            corner_radius: 2.0,
            alignment: BarAlignment::CenterMirrored,
            auto_fit: true,
        }
    }
}

/// Layout configuration for dual-track waveforms (Microphone Input + Orion Voice Output).
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct DualWaveformConfig {
    pub input_config: BarLayoutConfig,
    pub output_config: BarLayoutConfig,
    /// Gap between the top (input) track and bottom (output) track in split mode.
    pub track_gap: f32,
    /// When true, tracks share a single center horizon (Input grows upward, Output grows downward).
    pub shared_horizon: bool,
}

impl Default for DualWaveformConfig {
    fn default() -> Self {
        Self {
            input_config: BarLayoutConfig {
                alignment: BarAlignment::Upward,
                ..Default::default()
            },
            output_config: BarLayoutConfig {
                alignment: BarAlignment::Downward,
                ..Default::default()
            },
            track_gap: 4.0,
            shared_horizon: true,
        }
    }
}

/// Pure geometric layout engine for audio waveforms.
pub struct WaveformGeometry;

impl WaveformGeometry {
    /// Clamps an amplitude sample to a valid [0.0, 1.0] range, treating NaN and Inf as 0.0.
    #[inline]
    pub fn clamp_amplitude(val: f32) -> f32 {
        if val.is_nan() || val.is_infinite() || val <= 0.0 {
            0.0
        } else if val >= 1.0 {
            1.0
        } else {
            val
        }
    }

    /// Primary pure layout function: computes bar rectangles into a pre-allocated output buffer.
    ///
    /// Re-uses existing `out` vector capacity to guarantee zero allocation per frame.
    pub fn compute_bar_rects_into(
        bounds: LayoutBounds,
        amplitudes: &[f32],
        config: &BarLayoutConfig,
        out: &mut Vec<BarRect>,
    ) {
        out.clear();

        if amplitudes.is_empty() || !bounds.is_valid() {
            return;
        }

        let num_bars = amplitudes.len();
        let total_gap_count = (num_bars.saturating_sub(1)) as f32;

        let (bar_width, bar_gap, total_width) = if config.auto_fit {
            let nominal_gap = config.bar_gap.max(0.5);
            let available_width = bounds.width.max(1.0);
            let total_gap_width = total_gap_count * nominal_gap;

            if total_gap_width >= available_width {
                let step = available_width / (num_bars as f32);
                let w = (step * 0.7).max(0.5);
                let g = (step * 0.3).max(0.0);
                (w, g, available_width)
            } else {
                let remaining_width = available_width - total_gap_width;
                let w = (remaining_width / (num_bars as f32)).max(1.0);
                let total = (w * (num_bars as f32)) + total_gap_width;
                (w, nominal_gap, total)
            }
        } else {
            let total = (config.bar_width * (num_bars as f32)) + (config.bar_gap * total_gap_count);
            (config.bar_width, config.bar_gap, total)
        };

        let start_x = bounds.x + ((bounds.width - total_width) * 0.5).max(0.0);
        let max_height = bounds.height;
        let min_height = config.min_bar_height.min(max_height);
        let effective_range = (max_height - min_height).max(0.0);

        out.reserve(num_bars);

        for (i, &raw_amp) in amplitudes.iter().enumerate() {
            let amp = Self::clamp_amplitude(raw_amp);
            let bar_h = (min_height + (amp * effective_range)).min(max_height);

            let bar_x = start_x + (i as f32) * (bar_width + bar_gap);
            let bar_y = match config.alignment {
                BarAlignment::CenterMirrored => bounds.y + ((max_height - bar_h) * 0.5),
                BarAlignment::Upward => bounds.y + (max_height - bar_h),
                BarAlignment::Downward => bounds.y,
            };

            let radius = (config.corner_radius).min(bar_width * 0.5).min(bar_h * 0.5);

            out.push(BarRect {
                x: bar_x,
                y: bar_y,
                width: bar_width,
                height: bar_h,
                corner_radius: radius.max(0.0),
                amplitude: amp,
            });
        }
    }

    /// Allocating convenience wrapper around `compute_bar_rects_into`.
    pub fn compute_bar_rects(
        bounds: LayoutBounds,
        amplitudes: &[f32],
        config: &BarLayoutConfig,
    ) -> Vec<BarRect> {
        let mut rects = Vec::with_capacity(amplitudes.len());
        Self::compute_bar_rects_into(bounds, amplitudes, config, &mut rects);
        rects
    }

    /// Computes a single center-mirrored bar strip matching the `canon-violet-v2` voice cell.
    ///
    /// Bars expand symmetrically above and below the vertical horizon `bounds.y + bounds.height / 2`.
    pub fn compute_mirrored_strip_rects_into(
        bounds: LayoutBounds,
        amplitudes: &[f32],
        bar_gap: f32,
        corner_radius: f32,
        out: &mut Vec<BarRect>,
    ) {
        let min_h = (bounds.height * 0.035).clamp(3.0, 6.0);
        let cfg = BarLayoutConfig {
            bar_width: 4.0,
            bar_gap: bar_gap.max(1.0),
            min_bar_height: min_h,
            corner_radius: corner_radius.max(0.0),
            alignment: BarAlignment::CenterMirrored,
            auto_fit: true,
        };
        Self::compute_bar_rects_into(bounds, amplitudes, &cfg, out);
    }

    /// Allocating convenience wrapper around `compute_mirrored_strip_rects_into`.
    pub fn compute_mirrored_strip_rects(
        bounds: LayoutBounds,
        amplitudes: &[f32],
        bar_gap: f32,
        corner_radius: f32,
    ) -> Vec<BarRect> {
        let mut rects = Vec::with_capacity(amplitudes.len());
        Self::compute_mirrored_strip_rects_into(
            bounds,
            amplitudes,
            bar_gap,
            corner_radius,
            &mut rects,
        );
        rects
    }

    /// Linearly resamples a slice of amplitudes into `target_count` bars without reallocating `out`.
    pub fn resample_bars_into(source: &[f32], target_count: usize, out: &mut Vec<f32>) {
        out.clear();
        if target_count == 0 {
            return;
        }
        if source.is_empty() {
            out.resize(target_count, 0.0);
            return;
        }
        if source.len() == 1 {
            out.resize(target_count, Self::clamp_amplitude(source[0]));
            return;
        }
        out.reserve(target_count);
        let max_src = (source.len() - 1) as f32;
        let denom = (target_count.saturating_sub(1)).max(1) as f32;
        for i in 0..target_count {
            let pos = (i as f32 / denom) * max_src;
            let idx = (pos.floor() as usize).min(source.len() - 1);
            let next = (idx + 1).min(source.len() - 1);
            let frac = pos - idx as f32;
            let a = Self::clamp_amplitude(source[idx]);
            let b = Self::clamp_amplitude(source[next]);
            out.push(a + (b - a) * frac);
        }
    }

    /// Computes dual waveforms into pre-allocated vectors, avoiding per-frame allocations.
    pub fn compute_dual_bar_rects_into(
        bounds: LayoutBounds,
        input_amplitudes: &[f32],
        output_amplitudes: &[f32],
        config: &DualWaveformConfig,
        input_out: &mut Vec<BarRect>,
        output_out: &mut Vec<BarRect>,
    ) {
        input_out.clear();
        output_out.clear();

        if !bounds.is_valid() {
            return;
        }

        if config.shared_horizon {
            let half_height = (bounds.height * 0.5).max(1.0);

            let upper_bounds = LayoutBounds::new(bounds.x, bounds.y, bounds.width, half_height);
            let mut input_cfg = config.input_config;
            input_cfg.alignment = BarAlignment::Upward;
            Self::compute_bar_rects_into(upper_bounds, input_amplitudes, &input_cfg, input_out);

            let lower_bounds =
                LayoutBounds::new(bounds.x, bounds.y + half_height, bounds.width, half_height);
            let mut output_cfg = config.output_config;
            output_cfg.alignment = BarAlignment::Downward;
            Self::compute_bar_rects_into(lower_bounds, output_amplitudes, &output_cfg, output_out);
        } else {
            let available_height = (bounds.height - config.track_gap).max(2.0);
            let track_height = available_height * 0.5;

            let upper_bounds = LayoutBounds::new(bounds.x, bounds.y, bounds.width, track_height);
            let lower_bounds = LayoutBounds::new(
                bounds.x,
                bounds.y + track_height + config.track_gap,
                bounds.width,
                track_height,
            );

            Self::compute_bar_rects_into(
                upper_bounds,
                input_amplitudes,
                &config.input_config,
                input_out,
            );
            Self::compute_bar_rects_into(
                lower_bounds,
                output_amplitudes,
                &config.output_config,
                output_out,
            );
        }
    }

    /// Computes dual waveforms (Microphone Input + Orion Voice Output).
    pub fn compute_dual_bar_rects(
        bounds: LayoutBounds,
        input_amplitudes: &[f32],
        output_amplitudes: &[f32],
        config: &DualWaveformConfig,
    ) -> (Vec<BarRect>, Vec<BarRect>) {
        let mut input_rects = Vec::with_capacity(input_amplitudes.len());
        let mut output_rects = Vec::with_capacity(output_amplitudes.len());
        Self::compute_dual_bar_rects_into(
            bounds,
            input_amplitudes,
            output_amplitudes,
            config,
            &mut input_rects,
            &mut output_rects,
        );
        (input_rects, output_rects)
    }

    /// Computes floating peak-marker caps from bars and their tracked peak amplitudes into `out`.
    pub fn compute_peak_markers_into(
        bounds: LayoutBounds,
        bar_rects: &[BarRect],
        peaks: &[f32],
        config: &BarLayoutConfig,
        thickness: f32,
        out: &mut Vec<PeakMarker>,
    ) {
        out.clear();
        if bar_rects.is_empty() || !bounds.is_valid() {
            return;
        }

        let cap_thickness = thickness.max(1.0);
        let max_height = bounds.height;
        let min_height = config.min_bar_height.min(max_height);
        let effective_range = (max_height - min_height).max(0.0);

        out.reserve(bar_rects.len());

        for (i, bar) in bar_rects.iter().enumerate() {
            let raw_peak = if i < peaks.len() {
                peaks[i]
            } else {
                bar.amplitude
            };
            let peak_amp = Self::clamp_amplitude(raw_peak);
            let peak_h = (min_height + (peak_amp * effective_range)).min(max_height);

            let marker_y = match config.alignment {
                BarAlignment::Upward => {
                    let top_y = bounds.y + (max_height - peak_h);
                    (top_y - cap_thickness).max(bounds.y)
                }
                BarAlignment::Downward => bounds.y + peak_h,
                BarAlignment::CenterMirrored => {
                    let half_h = peak_h * 0.5;
                    let center_y = bounds.y + max_height * 0.5;
                    (center_y - half_h - cap_thickness).max(bounds.y)
                }
            };

            out.push(PeakMarker {
                x: bar.x,
                y: marker_y,
                width: bar.width,
                thickness: cap_thickness,
                amplitude: peak_amp,
            });
        }
    }

    /// Allocating convenience wrapper for `compute_peak_markers_into`.
    pub fn compute_peak_markers(
        bounds: LayoutBounds,
        bar_rects: &[BarRect],
        peaks: &[f32],
        config: &BarLayoutConfig,
        thickness: f32,
    ) -> Vec<PeakMarker> {
        let mut out = Vec::with_capacity(bar_rects.len());
        Self::compute_peak_markers_into(bounds, bar_rects, peaks, config, thickness, &mut out);
        out
    }

    /// Computes continuous points along the tips of the bars for smooth waveform envelope paths.
    pub fn compute_envelope_points_into(
        bar_rects: &[BarRect],
        alignment: BarAlignment,
        out: &mut Vec<EnvelopePoint>,
    ) {
        out.clear();
        if bar_rects.is_empty() {
            return;
        }

        out.reserve(bar_rects.len() + 2);

        // Leading baseline point
        let first = &bar_rects[0];
        let leading_y = match alignment {
            BarAlignment::Upward => first.y + first.height,
            BarAlignment::Downward => first.y,
            BarAlignment::CenterMirrored => first.y + first.height * 0.5,
        };
        out.push(EnvelopePoint {
            x: (first.x - first.width * 0.5).max(0.0),
            y: leading_y,
        });

        // Bar tip center points
        for bar in bar_rects {
            let cx = bar.x + bar.width * 0.5;
            let cy = match alignment {
                BarAlignment::Upward => bar.y,
                BarAlignment::Downward => bar.y + bar.height,
                BarAlignment::CenterMirrored => bar.y,
            };
            out.push(EnvelopePoint { x: cx, y: cy });
        }

        // Trailing baseline point
        let last = &bar_rects[bar_rects.len() - 1];
        let trailing_y = match alignment {
            BarAlignment::Upward => last.y + last.height,
            BarAlignment::Downward => last.y,
            BarAlignment::CenterMirrored => last.y + last.height * 0.5,
        };
        out.push(EnvelopePoint {
            x: last.x + last.width * 1.5,
            y: trailing_y,
        });
    }

    /// Allocating convenience wrapper for `compute_envelope_points_into`.
    pub fn compute_envelope_points(
        bar_rects: &[BarRect],
        alignment: BarAlignment,
    ) -> Vec<EnvelopePoint> {
        let mut out = Vec::with_capacity(bar_rects.len() + 2);
        Self::compute_envelope_points_into(bar_rects, alignment, &mut out);
        out
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn test_clamp_amplitude_boundaries() {
        assert_eq!(WaveformGeometry::clamp_amplitude(0.0), 0.0);
        assert_eq!(WaveformGeometry::clamp_amplitude(1.0), 1.0);
        assert_eq!(WaveformGeometry::clamp_amplitude(0.5), 0.5);
        assert_eq!(WaveformGeometry::clamp_amplitude(-0.5), 0.0);
        assert_eq!(WaveformGeometry::clamp_amplitude(1.5), 1.0);
        assert_eq!(WaveformGeometry::clamp_amplitude(f32::NAN), 0.0);
        assert_eq!(WaveformGeometry::clamp_amplitude(f32::INFINITY), 0.0);
        assert_eq!(WaveformGeometry::clamp_amplitude(f32::NEG_INFINITY), 0.0);
    }

    #[test]
    fn test_empty_buffer_returns_empty_vec() {
        let bounds = LayoutBounds::new(0.0, 0.0, 300.0, 100.0);
        let config = BarLayoutConfig::default();
        let rects = WaveformGeometry::compute_bar_rects(bounds, &[], &config);
        assert!(rects.is_empty());
    }

    #[test]
    fn test_zero_or_negative_bounds_returns_empty_vec() {
        let config = BarLayoutConfig::default();
        let amps = [0.2, 0.5, 0.8];

        assert!(
            WaveformGeometry::compute_bar_rects(
                LayoutBounds::new(0.0, 0.0, 0.0, 100.0),
                &amps,
                &config
            )
            .is_empty()
        );
        assert!(
            WaveformGeometry::compute_bar_rects(
                LayoutBounds::new(0.0, 0.0, 300.0, 0.0),
                &amps,
                &config
            )
            .is_empty()
        );
        assert!(
            WaveformGeometry::compute_bar_rects(
                LayoutBounds::new(0.0, 0.0, -50.0, 100.0),
                &amps,
                &config
            )
            .is_empty()
        );
        assert!(
            WaveformGeometry::compute_bar_rects(
                LayoutBounds::new(0.0, 0.0, 300.0, -20.0),
                &amps,
                &config
            )
            .is_empty()
        );
    }

    #[test]
    fn test_layout_bounds_clamping_and_heights() {
        let bounds = LayoutBounds::new(10.0, 20.0, 100.0, 50.0);
        let config = BarLayoutConfig {
            min_bar_height: 4.0,
            bar_width: 8.0,
            bar_gap: 2.0,
            corner_radius: 3.0,
            alignment: BarAlignment::CenterMirrored,
            auto_fit: false,
        };

        let amps = [0.0, 0.5, 1.0, 2.0];
        let rects = WaveformGeometry::compute_bar_rects(bounds, &amps, &config);

        assert_eq!(rects.len(), 4);

        // 1st bar (0.0): min_bar_height = 4.0
        assert_eq!(rects[0].height, 4.0);
        assert_eq!(rects[0].amplitude, 0.0);
        // Center mirrored: y = 20.0 + (50.0 - 4.0) * 0.5 = 43.0
        assert_eq!(rects[0].y, 43.0);

        // 3rd bar (1.0): max height = bounds.height = 50.0
        assert_eq!(rects[2].height, 50.0);
        assert_eq!(rects[2].amplitude, 1.0);
        // Center mirrored: y = 20.0 + (50.0 - 50.0) * 0.5 = 20.0
        assert_eq!(rects[2].y, 20.0);

        // 4th bar (2.0): clamped to 1.0 -> 50.0 height
        assert_eq!(rects[3].height, 50.0);
        assert_eq!(rects[3].amplitude, 1.0);

        for r in &rects {
            assert!(r.corner_radius <= r.width * 0.5);
            assert!(r.corner_radius <= r.height * 0.5);
            assert!(r.x >= bounds.x);
            assert!(r.x + r.width <= bounds.x + bounds.width + 0.01);
        }
    }

    #[test]
    fn test_alignment_upward_and_downward() {
        let bounds = LayoutBounds::new(0.0, 0.0, 100.0, 40.0);
        let amps = [0.5];

        let config_up = BarLayoutConfig {
            alignment: BarAlignment::Upward,
            ..Default::default()
        };
        let rects_up = WaveformGeometry::compute_bar_rects(bounds, &amps, &config_up);
        assert_eq!(rects_up.len(), 1);
        assert!((rects_up[0].y + rects_up[0].height - 40.0).abs() < 1e-4);

        let config_down = BarLayoutConfig {
            alignment: BarAlignment::Downward,
            ..Default::default()
        };
        let rects_down = WaveformGeometry::compute_bar_rects(bounds, &amps, &config_down);
        assert_eq!(rects_down.len(), 1);
        assert_eq!(rects_down[0].y, 0.0);
    }

    #[test]
    fn test_dual_waveform_shared_horizon() {
        let bounds = LayoutBounds::new(0.0, 0.0, 200.0, 100.0);
        let mic_amps = [0.2, 0.8];
        let orion_amps = [0.4, 0.9];
        let config = DualWaveformConfig::default();

        let (input_bars, output_bars) =
            WaveformGeometry::compute_dual_bar_rects(bounds, &mic_amps, &orion_amps, &config);

        assert_eq!(input_bars.len(), 2);
        assert_eq!(output_bars.len(), 2);

        for b in &input_bars {
            assert!(b.y >= 0.0);
            assert!((b.y + b.height - 50.0).abs() < 1e-4);
        }

        for b in &output_bars {
            assert_eq!(b.y, 50.0);
            assert!(b.y + b.height <= 100.0);
        }
    }

    #[test]
    fn test_audio_visual_state_determination() {
        // 1. Silence
        let s = AudioVisualState::determine(false, false, false);
        assert_eq!(s, AudioVisualState::Silence);
        assert!(!s.is_voice_active());
        assert!(!s.is_barge_in());

        // 2. User Speaking
        let s = AudioVisualState::determine(false, false, true);
        assert_eq!(s, AudioVisualState::UserSpeaking);
        assert!(s.is_voice_active());

        // 3. Orion Speaking
        let s = AudioVisualState::determine(false, true, false);
        assert_eq!(s, AudioVisualState::OrionSpeaking);
        assert!(s.is_voice_active());

        // 4. Barge-in (Priority over others)
        let s = AudioVisualState::determine(true, true, true);
        assert_eq!(s, AudioVisualState::BargeIn);
        assert!(s.is_voice_active());
        assert!(s.is_barge_in());
    }

    #[test]
    fn test_peak_hold_buffer_attack_decay_and_peaks() {
        let mut buffer = PeakHoldBuffer::new(2);
        assert_eq!(buffer.len(), 2);
        assert!(!buffer.is_empty());

        let config = WaveformDecayConfig {
            attack_factor: 0.8,
            decay_factor: 0.5,
            peak_hold_frames: 2,
            peak_decay_rate: 0.1,
        };

        // Frame 1: sudden rise to [1.0, 0.5]
        buffer.update(&[1.0, 0.5], &config);
        // Attack: 0.0 + 0.8 * 1.0 = 0.8
        assert!((buffer.smoothed[0] - 0.8).abs() < 1e-4);
        assert_eq!(buffer.peaks[0], 0.8);
        assert_eq!(buffer.hold_timers[0], 2);

        // Frame 2: input stays at 1.0
        buffer.update(&[1.0, 0.5], &config);
        // Attack: 0.8 + 0.8 * 0.2 = 0.96
        assert!((buffer.smoothed[0] - 0.96).abs() < 1e-4);
        assert!((buffer.peaks[0] - 0.96).abs() < 1e-4);
        assert_eq!(buffer.hold_timers[0], 2);

        // Frame 3: input drops to 0.0 -> Decay begins, peak holds
        buffer.update(&[0.0, 0.0], &config);
        // Decay: 0.96 - 0.5 * 0.96 = 0.48
        assert!((buffer.smoothed[0] - 0.48).abs() < 1e-4);
        // Peak holds at 0.96, timer decrements 2 -> 1
        assert!((buffer.peaks[0] - 0.96).abs() < 1e-4);
        assert_eq!(buffer.hold_timers[0], 1);

        // Frame 4: input still 0.0
        buffer.update(&[0.0, 0.0], &config);
        assert_eq!(buffer.hold_timers[0], 0);
        assert!((buffer.peaks[0] - 0.96).abs() < 1e-4);

        // Frame 5: timer expired -> peak decays by 0.1
        buffer.update(&[0.0, 0.0], &config);
        assert!((buffer.peaks[0] - 0.86).abs() < 1e-4);

        // Reset
        buffer.reset();
        assert_eq!(buffer.smoothed[0], 0.0);
        assert_eq!(buffer.peaks[0], 0.0);
        assert_eq!(buffer.hold_timers[0], 0);
    }

    #[test]
    fn test_peak_markers_and_envelope_points() {
        let bounds = LayoutBounds::new(0.0, 0.0, 100.0, 50.0);
        let config = BarLayoutConfig {
            min_bar_height: 2.0,
            bar_width: 10.0,
            bar_gap: 2.0,
            corner_radius: 1.0,
            alignment: BarAlignment::Upward,
            auto_fit: false,
        };

        let amps = [0.2, 0.8];
        let rects = WaveformGeometry::compute_bar_rects(bounds, &amps, &config);
        let peaks = [0.5, 1.0];

        let markers = WaveformGeometry::compute_peak_markers(bounds, &rects, &peaks, &config, 2.0);
        assert_eq!(markers.len(), 2);
        assert_eq!(markers[0].width, 10.0);
        assert_eq!(markers[0].thickness, 2.0);
        assert_eq!(markers[0].amplitude, 0.5);
        assert!(markers[0].y >= 0.0);

        let env_points = WaveformGeometry::compute_envelope_points(&rects, BarAlignment::Upward);
        // Leading baseline + 2 bar tips + trailing baseline = 4 points
        assert_eq!(env_points.len(), 4);
        assert!(env_points[0].x <= env_points[1].x);
        assert!(env_points[1].x <= env_points[2].x);
        assert!(env_points[2].x <= env_points[3].x);
    }
}
