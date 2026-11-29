//! GPU-accelerated Dynamic Dual Waveform HUD component for Orion GPUI.
//!
//! Renders real-time mirrored spectrum/amplitude bars for both Microphone Input
//! (electric cyan) and Orion Voice Output (violet/amber/active glow) inside GPUI,
//! supporting Listening, Speaking, Interrupted (barge-in flash), and Muted states.
//!
//! Features smooth attack/decay animation, peak-hold caps and continuous wave contours.
//! Bar geometry is computed into reusable buffers (no allocations in that step); the
//! `PathBuilder` strokes still allocate per paint.
//!
//! Animation is driven by the host: call [`WaveformPanel::tick_decay`] at 30-60 FPS.
//! `update_from_snapshot` only sets the target levels.

use std::cell::RefCell;
use std::rc::Rc;
use std::sync::Arc;
use std::time::{Duration, Instant};

/// How long the barge-in (interrupted) flash stays visible.
pub const BARGE_IN_FLASH: Duration = Duration::from_millis(600);

use gpui::{
    Bounds, Context, Div, FontWeight, IntoElement, Render, Window, canvas, div, linear_color_stop,
    linear_gradient, point, prelude::*, px, quad, size,
};
use orion_config::i18n::{I18n, I18nKey, Locale};
use orion_protocol::voice::{ConnectionStatus, ListeningMode};
use orion_state::HudSnapshot;
use orion_theme::OrionTheme;

use crate::geometry::{
    AudioVisualState, BarRect, DualWaveformConfig, LayoutBounds, PeakHoldBuffer,
    WaveformDecayConfig, WaveformGeometry,
};

/// Real Gemini Live output sample rate in kHz (`orion_audio_out::GEMINI_OUTPUT_SAMPLE_RATE`).
pub const GEMINI_OUTPUT_SAMPLE_RATE_KHZ: u32 = 24;

/// Formats the optional voice gateway latency readout (`Latencia 380 ms` / `Latency 380 ms`).
///
/// Returns `None` when no real latency measurement is available so the UI never fabricates data.
pub fn format_latency_readout(latency_ms: Option<u32>, i18n: &I18n) -> Option<String> {
    latency_ms.map(|ms| format!("{} {} ms", i18n.latency_label(), ms))
}

/// Number of visual mirrored bars painted across the voice strip (canon-violet-v2).
const STRIP_BAR_COUNT: usize = 96;

/// Semantic tone of an individual bar in the mirrored waveform strip.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum WaveformBarTone {
    /// Active OrionXn voice output (violet -> violet_deep vertical gradient).
    ActiveViolet,
    /// Active user microphone speech (muted silver/grey so violet stays single-focus).
    UserMuted,
    /// Quiet / idle / low-energy tail bar (deep muted violet over cell).
    QuietMuted,
    /// Barge-in interruption flash (`brand.bad`).
    InterruptedBad,
}

/// Pure bar tone classifier using only brand palette states.
pub fn waveform_bar_tone(state: AudioVisualState, amplitude: f32) -> WaveformBarTone {
    let amp = WaveformGeometry::clamp_amplitude(amplitude);
    match state {
        AudioVisualState::BargeIn => WaveformBarTone::InterruptedBad,
        AudioVisualState::OrionSpeaking => {
            if amp > 0.04 {
                WaveformBarTone::ActiveViolet
            } else {
                WaveformBarTone::QuietMuted
            }
        }
        AudioVisualState::UserSpeaking => {
            if amp > 0.04 {
                WaveformBarTone::UserMuted
            } else {
                WaveformBarTone::QuietMuted
            }
        }
        AudioVisualState::Silence => WaveformBarTone::QuietMuted,
    }
}

/// Below this level a bar, smoothed value or peak counts as at rest.
const REST_EPSILON: f32 = 0.001;

/// Pre-allocated reusable geometry buffers for zero-allocation canvas render passes.
#[derive(Default)]
struct WaveformRenderBuffers {
    resampled: Vec<f32>,
    strip_rects: Vec<BarRect>,
}

/// Immutable snapshot of waveform amplitudes passed to the canvas paint closure.
#[derive(Debug, Clone, PartialEq)]
struct WaveformPaintSnapshot {
    mic_smoothed: Vec<f32>,
    mic_peaks: Vec<f32>,
    output_smoothed: Vec<f32>,
    output_peaks: Vec<f32>,
}

/// Dynamic Dual Waveform Panel rendering real-time spectrum and amplitude bars.
pub struct WaveformPanel {
    pub mic_bars: Vec<f32>,
    pub output_bars: Vec<f32>,
    pub mic_rms: f32,
    pub output_rms: f32,
    pub listening_mode: ListeningMode,
    pub connection_status: ConnectionStatus,
    pub is_speaking: bool,
    pub is_interrupted: bool,
    pub ptt_active: bool,
    pub latency_ms: Option<u32>,
    pub i18n: I18n,
    pub theme: OrionTheme,
    pub dual_config: DualWaveformConfig,
    pub decay_config: WaveformDecayConfig,
    pub mic_smoother: PeakHoldBuffer,
    pub output_smoother: PeakHoldBuffer,
    pub show_peaks: bool,
    pub show_envelope: bool,
    pub(crate) interrupted_at: Option<Instant>,
    render_buffers: Rc<RefCell<WaveformRenderBuffers>>,
    hold_remainder: Duration,
    paint_snapshot: Arc<WaveformPaintSnapshot>,
}

impl WaveformPanel {
    /// Creates a new waveform panel initialized with default bar count and theme tokens.
    pub fn new(i18n: I18n, theme: OrionTheme) -> Self {
        let bar_count = orion_state::DEFAULT_BAR_COUNT;
        let mic_smoother = PeakHoldBuffer::new(bar_count);
        let output_smoother = PeakHoldBuffer::new(bar_count);
        let paint_snapshot = Arc::new(WaveformPaintSnapshot {
            mic_smoothed: vec![0.0; bar_count],
            mic_peaks: vec![0.0; bar_count],
            output_smoothed: vec![0.0; bar_count],
            output_peaks: vec![0.0; bar_count],
        });

        Self {
            mic_bars: vec![0.0; bar_count],
            output_bars: vec![0.0; bar_count],
            mic_rms: 0.0,
            output_rms: 0.0,
            listening_mode: ListeningMode::Continuous,
            connection_status: ConnectionStatus::Disconnected,
            is_speaking: false,
            is_interrupted: false,
            ptt_active: false,
            latency_ms: None,
            i18n,
            theme,
            dual_config: DualWaveformConfig::default(),
            decay_config: WaveformDecayConfig::default(),
            mic_smoother,
            output_smoother,
            show_peaks: true,
            show_envelope: true,
            interrupted_at: None,
            render_buffers: Rc::new(RefCell::new(WaveformRenderBuffers::default())),
            hold_remainder: Duration::ZERO,
            paint_snapshot,
        }
    }

    /// Evaluates the current 4-state audio-visual operating condition.
    #[inline]
    pub fn audio_visual_state(&self) -> AudioVisualState {
        let is_muted = self.listening_mode == ListeningMode::Muted;
        let is_offline = !self.connection_status.is_connected();
        let mic_active = !is_muted
            && !is_offline
            && match self.listening_mode {
                ListeningMode::Continuous => self.mic_rms > 0.005,
                ListeningMode::PushToTalk => self.ptt_active || self.mic_rms > 0.015,
                ListeningMode::Muted => false,
            };
        let speaking = self.is_speaking || self.output_rms > 0.02;

        AudioVisualState::determine(self.is_interrupted, speaking, mic_active)
    }

    /// Synchronizes panel state from a reactive `HudSnapshot`.
    pub fn update_from_snapshot(&mut self, snapshot: &HudSnapshot, cx: Option<&mut Context<Self>>) {
        self.mic_bars = snapshot.mic_bars.clone();
        self.output_bars = snapshot.output_bars.clone();
        self.mic_rms = snapshot.mic_rms;
        self.output_rms = snapshot.output_rms;
        self.listening_mode = snapshot.listening_mode;
        self.connection_status = snapshot.connection.clone();
        self.is_speaking = snapshot.output_active || snapshot.output_rms > 0.02;
        self.latency_ms = snapshot.latency_ms;

        // Smoothing is advanced by `tick_decay` at a fixed rate, not per event.
        if let Some(cx) = cx {
            cx.notify();
        }
    }

    /// Advances smoothing and peak-hold tracking one frame and expires the barge-in flash.
    ///
    /// Returns `true` while something is still moving (bars, peaks or the flash), so the
    /// host can skip repaints once the panel is at rest. Only notifies when it returns
    /// `true` or the flash just expired.
    pub fn tick_decay(&mut self, cx: Option<&mut Context<Self>>) -> bool {
        self.tick_elapsed(Duration::from_millis(33), cx)
    }

    /// Advance by wall time so late frames preserve the duration of the envelope.
    pub fn tick_elapsed(&mut self, elapsed: Duration, cx: Option<&mut Context<Self>>) -> bool {
        let flash_expired = self.expire_interrupted(Instant::now());
        let moving = self.bars_are_changing();
        if moving {
            const STEP_NS: u128 = 33_000_000;
            let total = elapsed.saturating_add(self.hold_remainder).as_nanos();
            self.hold_remainder = Duration::from_nanos((total % STEP_NS) as u64);
            self.smooth_elapsed(
                elapsed.as_secs_f32() / 0.033,
                (total / STEP_NS).min(u32::MAX as u128) as u32,
            );
        } else {
            self.hold_remainder = Duration::ZERO;
        }
        let animating = self.is_interrupted || self.bars_are_changing();
        if (moving || flash_expired)
            && let Some(cx) = cx
        {
            cx.notify();
        }
        animating
    }

    /// Clears the barge-in flash once [`BARGE_IN_FLASH`] has elapsed since it started.
    /// Returns `true` if the state changed.
    pub fn expire_interrupted(&mut self, now: Instant) -> bool {
        match self.interrupted_at {
            Some(t) if now.saturating_duration_since(t) >= BARGE_IN_FLASH => {
                self.is_interrupted = false;
                self.interrupted_at = None;
                true
            }
            _ => false,
        }
    }

    fn bars_are_changing(&self) -> bool {
        fn unsettled(targets: &[f32], buffer: &PeakHoldBuffer) -> bool {
            targets.len() != buffer.len()
                || targets.iter().zip(&buffer.smoothed).zip(&buffer.peaks).any(
                    |((&target, &level), &peak)| {
                        let target = WaveformGeometry::clamp_amplitude(target);
                        (target - level).abs() > REST_EPSILON
                            || (target - peak).abs() > REST_EPSILON
                    },
                )
        }
        unsettled(&self.mic_bars, &self.mic_smoother)
            || unsettled(&self.output_bars, &self.output_smoother)
    }

    /// Ingests raw microphone PCM bytes (16kHz 16-bit LE mono) using `orion-audio-dsp`.
    pub fn process_raw_mic_pcm(&mut self, pcm_bytes: &[u8], cx: Option<&mut Context<Self>>) {
        let samples = orion_audio_dsp::pcm::bytes_le_to_f32(pcm_bytes);
        orion_audio_dsp::metering::compute_waveform_bars_slice(&samples, &mut self.mic_bars);
        self.mic_rms = orion_audio_dsp::metering::compute_rms(&samples);
        self.apply_smoothing_step();
        if let Some(cx) = cx {
            cx.notify();
        }
    }

    /// Ingests raw Orion voice output PCM bytes (24kHz 16-bit LE mono) using `orion-audio-dsp`.
    pub fn process_raw_output_pcm(&mut self, pcm_bytes: &[u8], cx: Option<&mut Context<Self>>) {
        let samples = orion_audio_dsp::pcm::bytes_le_to_f32(pcm_bytes);
        orion_audio_dsp::metering::compute_waveform_bars_slice(&samples, &mut self.output_bars);
        self.output_rms = orion_audio_dsp::metering::compute_rms(&samples);
        self.is_speaking = self.output_rms > 0.02;
        self.apply_smoothing_step();
        if let Some(cx) = cx {
            cx.notify();
        }
    }

    /// Ingests raw float audio samples for microphone input.
    pub fn process_raw_mic_samples(&mut self, samples: &[f32], cx: Option<&mut Context<Self>>) {
        orion_audio_dsp::metering::compute_waveform_bars_slice(samples, &mut self.mic_bars);
        self.mic_rms = orion_audio_dsp::metering::compute_rms(samples);
        self.apply_smoothing_step();
        if let Some(cx) = cx {
            cx.notify();
        }
    }

    /// Ingests raw float audio samples for Orion voice output.
    pub fn process_raw_output_samples(&mut self, samples: &[f32], cx: Option<&mut Context<Self>>) {
        orion_audio_dsp::metering::compute_waveform_bars_slice(samples, &mut self.output_bars);
        self.output_rms = orion_audio_dsp::metering::compute_rms(samples);
        self.is_speaking = self.output_rms > 0.02;
        self.apply_smoothing_step();
        if let Some(cx) = cx {
            cx.notify();
        }
    }

    /// Internal smoothing and peak-hold advance, keeping the paint snapshot refreshed.
    fn apply_smoothing_step(&mut self) {
        self.smooth_elapsed(1.0, 1);
    }

    fn smooth_elapsed(&mut self, frames: f32, hold_ticks: u32) {
        if self.mic_smoother.len() != self.mic_bars.len() {
            self.mic_smoother.resize(self.mic_bars.len());
        }
        if self.output_smoother.len() != self.output_bars.len() {
            self.output_smoother.resize(self.output_bars.len());
        }

        self.mic_smoother
            .update_elapsed(&self.mic_bars, &self.decay_config, frames, hold_ticks);
        self.output_smoother.update_elapsed(
            &self.output_bars,
            &self.decay_config,
            frames,
            hold_ticks,
        );

        // Reuse the snapshot buffers when the last paint closure already dropped its clone.
        let snap = Arc::make_mut(&mut self.paint_snapshot);
        snap.mic_smoothed.clone_from(&self.mic_smoother.smoothed);
        snap.mic_peaks.clone_from(&self.mic_smoother.peaks);
        snap.output_smoothed
            .clone_from(&self.output_smoother.smoothed);
        snap.output_peaks.clone_from(&self.output_smoother.peaks);
    }

    /// Sets raw microphone input bars and RMS.
    pub fn set_mic_data(&mut self, bars: &[f32], rms: f32, cx: Option<&mut Context<Self>>) {
        self.mic_bars = bars.to_vec();
        self.mic_rms = rms.clamp(0.0, 1.0);
        self.apply_smoothing_step();
        if let Some(cx) = cx {
            cx.notify();
        }
    }

    /// Sets raw Orion voice output bars and RMS.
    pub fn set_output_data(&mut self, bars: &[f32], rms: f32, cx: Option<&mut Context<Self>>) {
        self.output_bars = bars.to_vec();
        self.output_rms = rms.clamp(0.0, 1.0);
        self.is_speaking = self.output_rms > 0.02;
        self.apply_smoothing_step();
        if let Some(cx) = cx {
            cx.notify();
        }
    }

    /// Triggers the Barge-in Interrupted visual flash (crimson indicator).
    pub fn trigger_interrupted(&mut self, cx: Option<&mut Context<Self>>) {
        self.is_interrupted = true;
        self.interrupted_at = Some(Instant::now());
        self.output_bars.fill(0.0);
        self.output_rms = 0.0;
        self.is_speaking = false;
        self.output_smoother.reset();
        self.apply_smoothing_step();
        if let Some(cx) = cx {
            cx.notify();
        }
    }

    /// Clears the Barge-in Interrupted visual flash.
    pub fn clear_interrupted(&mut self, cx: Option<&mut Context<Self>>) {
        self.is_interrupted = false;
        self.interrupted_at = None;
        if let Some(cx) = cx {
            cx.notify();
        }
    }

    /// Updates listening mode (Continuous, PushToTalk, Muted).
    pub fn set_listening_mode(&mut self, mode: ListeningMode, cx: Option<&mut Context<Self>>) {
        self.listening_mode = mode;
        if let Some(cx) = cx {
            cx.notify();
        }
    }

    /// Updates PTT active state.
    pub fn set_ptt_active(&mut self, active: bool, cx: Option<&mut Context<Self>>) {
        self.ptt_active = active;
        if let Some(cx) = cx {
            cx.notify();
        }
    }

    /// Updates connection status.
    pub fn set_connection_status(
        &mut self,
        status: ConnectionStatus,
        cx: Option<&mut Context<Self>>,
    ) {
        self.connection_status = status;
        if let Some(cx) = cx {
            cx.notify();
        }
    }

    /// Updates the active i18n coordinator.
    pub fn set_i18n(&mut self, i18n: I18n, cx: Option<&mut Context<Self>>) {
        self.i18n = i18n;
        if let Some(cx) = cx {
            cx.notify();
        }
    }

    /// Updates the active UI theme tokens.
    pub fn set_theme(&mut self, theme: OrionTheme) {
        self.theme = theme;
    }

    /// Evaluates the localized status label based on current visual state.
    pub fn status_label(&self) -> &'static str {
        if self.is_interrupted {
            self.i18n.t(I18nKey::WaveformBargeInNotice)
        } else if self.is_speaking {
            self.i18n.t(I18nKey::MicSpeaking)
        } else if self.listening_mode == ListeningMode::Muted {
            self.i18n.t(I18nKey::MicMuted)
        } else if !self.connection_status.is_connected() {
            self.i18n.t(I18nKey::ConnectionOffline)
        } else if self.listening_mode == ListeningMode::PushToTalk && !self.ptt_active {
            self.i18n.t(I18nKey::MicPushToTalk)
        } else {
            self.i18n.t(I18nKey::MicListening)
        }
    }

    /// Localized barge-in notice banner text.
    pub fn barge_in_notice(&self) -> &'static str {
        self.i18n.t(I18nKey::WaveformBargeInNotice)
    }

    /// Derives the active turn speaker label from real audio activity.
    pub fn turn_speaker_label(&self) -> &'static str {
        match self.audio_visual_state() {
            AudioVisualState::OrionSpeaking => self.i18n.t(I18nKey::ConsoleOrionLabel),
            AudioVisualState::UserSpeaking => self.i18n.t(I18nKey::ConsoleUserLabel),
            AudioVisualState::BargeIn | AudioVisualState::Silence => "—",
        }
    }

    /// Formats the v2 header mono readout segments (`micro 0 %`, `voz 62 %`, `24 kHz`).
    pub fn rms_readout_parts(&self) -> (String, String, String) {
        let mic_pct = (self.mic_rms * 100.0).clamp(0.0, 100.0).round() as u32;
        let out_pct = (self.output_rms * 100.0).clamp(0.0, 100.0).round() as u32;
        let mic_lbl = self.i18n.t(I18nKey::WaveformMicShort);
        let out_lbl = self.i18n.t(I18nKey::WaveformOrionShort);
        let (mic_str, out_str) = match self.i18n.locale() {
            Locale::Es => (
                format!("{mic_lbl} {mic_pct} %"),
                format!("{out_lbl} {out_pct} %"),
            ),
            Locale::En => (
                format!("{mic_lbl} {mic_pct}%"),
                format!("{out_lbl} {out_pct}%"),
            ),
        };
        (
            mic_str,
            out_str,
            format!("{GEMINI_OUTPUT_SAMPLE_RATE_KHZ} kHz"),
        )
    }

    /// Formats the RMS readout using tabular numbers.
    pub fn rms_readout(&self) -> String {
        let mic_pct = (self.mic_rms * 100.0).clamp(0.0, 100.0) as u32;
        let out_pct = (self.output_rms * 100.0).clamp(0.0, 100.0) as u32;
        format!(
            "{} {:3}%  |  {} {:3}%",
            self.i18n.t(I18nKey::WaveformMicShort),
            mic_pct,
            self.i18n.t(I18nKey::WaveformOrionShort),
            out_pct
        )
    }
}

/// Renders the signature 3×3 OrionXn violet pixel-checker glyph (Manual de Marca §6).
fn render_pixel_checker(theme: &OrionTheme, active: bool) -> Div {
    let base = if active {
        theme.accent()
    } else {
        theme.muted()
    };
    let mut rows = div().flex().flex_col().gap(px(1.0)).flex_none();
    for row in 0..3 {
        let mut r = div().flex().flex_row().gap(px(1.0));
        for col in 0..3 {
            let idx = row * 3 + col;
            let color = if idx % 2 == 1 { base.alpha(0.18) } else { base };
            r = r.child(div().w(px(3.0)).h(px(3.0)).bg(color));
        }
        rows = rows.child(r);
    }
    rows
}

impl Render for WaveformPanel {
    fn render(&mut self, _window: &mut Window, _cx: &mut Context<Self>) -> impl IntoElement {
        let state = self.audio_visual_state();
        let theme = self.theme;
        let font_ui = theme.typography.font_ui;
        let font_mono = theme.typography.font_mono;

        let violet = theme.accent();
        let violet_deep = theme.violet_deep();
        let bad = theme.bad();
        let muted_bar = theme.muted().alpha(0.55);
        let quiet_bar = violet_deep.alpha(0.32);
        let line_soft = theme.line_soft();

        let status_text = self.status_label();
        let (mic_readout, voice_readout, rate_readout) = self.rms_readout_parts();
        let turn_label = self.i18n.t(I18nKey::TurnLabel);
        let turn_speaker = self.turn_speaker_label();
        let latency_readout = format_latency_readout(self.latency_ms, &self.i18n);
        let interrupt_label = self.i18n.t(I18nKey::InterruptButton);

        let snapshot = Arc::clone(&self.paint_snapshot);
        let render_buffers = Rc::clone(&self.render_buffers);

        div()
            .flex()
            .flex_col()
            .size_full()
            .bg(theme.cell())
            // Header (.ch): 40 px height, 16 px padding, 1 px line_soft bottom border
            .child(
                div()
                    .w_full()
                    .h(px(40.0))
                    .flex_shrink_0()
                    .px(px(16.0))
                    .border_b_1()
                    .border_color(line_soft)
                    .flex()
                    .flex_row()
                    .items_center()
                    .gap(px(8.0))
                    .child(render_pixel_checker(&theme, state.is_voice_active()))
                    .child(
                        div()
                            .font_family(font_ui)
                            .font_weight(FontWeight::MEDIUM)
                            .text_size(px(12.5))
                            .text_color(theme.fg())
                            .child(status_text),
                    )
                    .child(div().flex_1())
                    .child(
                        div()
                            .flex()
                            .flex_row()
                            .items_center()
                            .gap(px(10.0))
                            .font_family(font_mono)
                            .text_size(px(11.5))
                            .text_color(theme.muted())
                            .child(mic_readout)
                            .child(voice_readout)
                            .child(rate_readout),
                    ),
            )
            // Mirrored waveform strip canvas (.wave)
            .child(
                div()
                    .flex_1()
                    .w_full()
                    .px(px(16.0))
                    .py(px(10.0))
                    .child(
                        canvas(
                            |_bounds, _window, _cx| {},
                            move |bounds, _, window, _cx| {
                                let layout_bounds = LayoutBounds::new(
                                    f32::from(bounds.origin.x),
                                    f32::from(bounds.origin.y),
                                    f32::from(bounds.size.width),
                                    f32::from(bounds.size.height),
                                );
                                if !layout_bounds.is_valid() {
                                    return;
                                }

                                let mut bufs = render_buffers.borrow_mut();
                                let WaveformRenderBuffers {
                                    ref mut resampled,
                                    ref mut strip_rects,
                                } = *bufs;

                                let source: &[f32] = match state {
                                    AudioVisualState::OrionSpeaking => &snapshot.output_smoothed,
                                    AudioVisualState::UserSpeaking => &snapshot.mic_smoothed,
                                    AudioVisualState::BargeIn | AudioVisualState::Silence => {
                                        &snapshot.output_smoothed
                                    }
                                };

                                WaveformGeometry::resample_bars_into(
                                    source,
                                    STRIP_BAR_COUNT,
                                    resampled,
                                );

                                WaveformGeometry::compute_mirrored_strip_rects_into(
                                    layout_bounds,
                                    resampled,
                                    3.0,
                                    2.0,
                                    strip_rects,
                                );

                                let active_gradient = linear_gradient(
                                    180.0,
                                    linear_color_stop(violet, 0.0),
                                    linear_color_stop(violet_deep, 1.0),
                                );

                                for bar in strip_rects.iter() {
                                    let bar_bounds = Bounds {
                                        origin: point(px(bar.x), px(bar.y)),
                                        size: size(px(bar.width), px(bar.height)),
                                    };

                                    let bg: gpui::Background =
                                        match waveform_bar_tone(state, bar.amplitude) {
                                            WaveformBarTone::ActiveViolet => active_gradient,
                                            WaveformBarTone::UserMuted => muted_bar.into(),
                                            WaveformBarTone::QuietMuted => quiet_bar.into(),
                                            WaveformBarTone::InterruptedBad => bad.into(),
                                        };

                                    window.paint_quad(quad(
                                        bar_bounds,
                                        px(bar.corner_radius),
                                        bg,
                                        px(0.0),
                                        line_soft,
                                        Default::default(),
                                    ));
                                }
                            },
                        )
                        .size_full(),
                    ),
            )
            // Bottom voice status bar (.vstate): Turno + optional Latency + Interrumpir [Esc]
            .child(
                div()
                    .w_full()
                    .h(px(34.0))
                    .flex_shrink_0()
                    .px(px(16.0))
                    .flex()
                    .flex_row()
                    .items_center()
                    .gap(px(16.0))
                    .font_family(font_ui)
                    .text_size(px(11.5))
                    .text_color(theme.muted())
                    .child(
                        div()
                            .flex()
                            .flex_row()
                            .items_center()
                            .gap(px(5.0))
                            .child(turn_label)
                            .child(
                                div()
                                    .font_weight(FontWeight::MEDIUM)
                                    .text_color(theme.fg())
                                    .child(turn_speaker),
                            ),
                    )
                    .when_some(latency_readout, |el, readout| {
                        el.child(
                            div()
                                .font_family(font_mono)
                                .text_size(px(11.5))
                                .text_color(theme.muted())
                                .child(readout),
                        )
                    })
                    .child(
                        div()
                            .flex()
                            .flex_row()
                            .items_center()
                            .gap(px(5.0))
                            .child(interrupt_label)
                            .child(
                                div()
                                    .px(px(4.0))
                                    .h(px(17.0))
                                    .flex()
                                    .items_center()
                                    .rounded(px(4.0))
                                    .border_1()
                                    .border_b_2()
                                    .border_color(theme.line())
                                    .font_family(font_mono)
                                    .font_weight(FontWeight::MEDIUM)
                                    .text_size(px(10.5))
                                    .text_color(theme.muted())
                                    .child("Esc"),
                            ),
                    ),
            )
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::time::Duration;

    #[test]
    fn test_waveform_panel_initial_state() {
        let i18n = I18n::es();
        let theme = OrionTheme::new();
        let panel = WaveformPanel::new(i18n, theme);

        assert_eq!(panel.mic_bars.len(), orion_state::DEFAULT_BAR_COUNT);
        assert_eq!(panel.output_bars.len(), orion_state::DEFAULT_BAR_COUNT);
        assert_eq!(panel.mic_rms, 0.0);
        assert_eq!(panel.output_rms, 0.0);
        assert!(!panel.is_speaking);
        assert!(!panel.is_interrupted);
        assert_eq!(panel.status_label(), "Modo Desconectado");
        assert_eq!(panel.audio_visual_state(), AudioVisualState::Silence);
    }

    #[test]
    fn test_waveform_panel_status_transitions_es_and_en() {
        let mut panel = WaveformPanel::new(I18n::es(), OrionTheme::new());
        panel.set_connection_status(ConnectionStatus::Connected, None);

        // 1. Listening Continuous (idle silence vs incoming voice)
        assert_eq!(panel.status_label(), "Escuchando...");
        assert_eq!(panel.audio_visual_state(), AudioVisualState::Silence);
        panel.set_mic_data(&[0.2; 48], 0.2, None);
        assert_eq!(panel.audio_visual_state(), AudioVisualState::UserSpeaking);

        // Parity EN
        panel.set_i18n(I18n::en(), None);
        assert_eq!(panel.status_label(), "Listening...");

        // 2. Push-To-Talk
        panel.set_mic_data(&[], 0.0, None);
        panel.set_listening_mode(ListeningMode::PushToTalk, None);
        assert_eq!(panel.status_label(), "Push to talk");
        assert_eq!(panel.audio_visual_state(), AudioVisualState::Silence);
        panel.set_ptt_active(true, None);
        assert_eq!(panel.status_label(), "Listening...");
        assert_eq!(panel.audio_visual_state(), AudioVisualState::UserSpeaking);

        // 3. Speaking
        panel.set_output_data(&[0.5; 48], 0.45, None);
        assert!(panel.is_speaking);
        assert_eq!(panel.status_label(), "OrionXn is speaking");
        assert_eq!(panel.audio_visual_state(), AudioVisualState::OrionSpeaking);
        panel.set_i18n(I18n::es(), None);
        assert_eq!(panel.status_label(), "OrionXn está hablando");

        // 4. Interrupted (Barge-in)
        panel.trigger_interrupted(None);
        assert!(panel.is_interrupted);
        assert_eq!(panel.status_label(), "Interrupción Inmediata Activa");
        assert_eq!(panel.output_rms, 0.0);
        assert_eq!(panel.audio_visual_state(), AudioVisualState::BargeIn);
        assert_eq!(panel.barge_in_notice(), "Interrupción Inmediata Activa");

        // 5. Muted
        panel.clear_interrupted(None);
        panel.set_listening_mode(ListeningMode::Muted, None);
        assert_eq!(panel.status_label(), "Silenciado");
        assert_eq!(panel.audio_visual_state(), AudioVisualState::Silence);
    }

    #[test]
    fn test_rms_readout_formatting() {
        let mut panel = WaveformPanel::new(I18n::es(), OrionTheme::new());
        panel.set_mic_data(&[], 0.42, None);
        panel.set_output_data(&[], 0.88, None);

        let readout = panel.rms_readout();
        assert_eq!(readout, "micro  42%  |  voz  88%");

        panel.set_i18n(I18n::en(), None);
        assert_eq!(panel.rms_readout(), "mic  42%  |  voice  88%");
    }

    // QA-4 Q4-04: the barge-in flash must expire instead of sticking forever.
    #[test]
    fn q4_04_barge_in_flash_expires() {
        let mut panel = WaveformPanel::new(I18n::es(), OrionTheme::new());
        panel.set_connection_status(ConnectionStatus::Connected, None);
        let t0 = Instant::now();
        panel.trigger_interrupted(None);
        assert_eq!(panel.audio_visual_state(), AudioVisualState::BargeIn);
        assert_eq!(panel.status_label(), "Interrupción Inmediata Activa");

        // Still flashing before BARGE_IN_FLASH elapses.
        assert!(!panel.expire_interrupted(t0 + Duration::from_millis(100)));
        assert_eq!(panel.audio_visual_state(), AudioVisualState::BargeIn);

        // Expired afterwards: back to the live state.
        assert!(panel.expire_interrupted(t0 + BARGE_IN_FLASH + Duration::from_millis(100)));
        assert!(!panel.is_interrupted);
        assert_ne!(panel.audio_visual_state(), AudioVisualState::BargeIn);
        assert_eq!(panel.status_label(), "Escuchando...");

        // Idempotent: a second expiry reports no change.
        assert!(!panel.expire_interrupted(t0 + Duration::from_secs(5)));
    }

    #[test]
    fn time_based_attack_is_independent_of_tick_rate() {
        let make = || WaveformPanel::new(I18n::es(), OrionTheme::new());
        let (mut full, mut half) = (make(), make());
        for panel in [&mut full, &mut half] {
            panel.mic_bars.fill(1.0);
        }
        full.tick_elapsed(Duration::from_millis(33), None);
        for _ in 0..2 {
            half.tick_elapsed(Duration::from_micros(16_500), None);
        }
        assert!((full.mic_smoother.smoothed[0] - half.mic_smoother.smoothed[0]).abs() < 0.0001);
        half.tick_elapsed(Duration::from_millis(500), None);
        assert!(half.mic_smoother.smoothed[0] >= full.mic_smoother.smoothed[0]);
    }

    #[test]
    fn sustained_level_settles_without_continuous_paints() {
        let mut panel = WaveformPanel::new(I18n::en(), OrionTheme::new());
        panel.set_output_data(&[0.6; 48], 0.6, None);
        for _ in 0..100 {
            panel.tick_decay(None);
        }
        let snapshot = Arc::clone(&panel.paint_snapshot);
        assert!(!panel.tick_decay(None));
        assert!(Arc::ptr_eq(&snapshot, &panel.paint_snapshot));
        panel.output_bars.fill(0.2);
        assert!(panel.tick_decay(None));
    }

    #[test]
    fn idle_tick_keeps_paint_buffers_shared() {
        let mut panel = WaveformPanel::new(I18n::es(), OrionTheme::new());
        let previous = Arc::clone(&panel.paint_snapshot);
        assert!(!panel.tick_decay(None));
        assert!(Arc::ptr_eq(&previous, &panel.paint_snapshot));
    }

    // QA-4 Q4-13: the ticker reports whether the animation is still moving and
    // `tick_decay` also expires the barge-in flash.
    #[test]
    fn q4_13_tick_decay_settles_and_expires_flash() {
        let mut panel = WaveformPanel::new(I18n::es(), OrionTheme::new());
        panel.set_connection_status(ConnectionStatus::Connected, None);
        panel.set_output_data(&[0.9; 48], 0.9, None);
        panel.set_output_data(&[0.0; 48], 0.0, None);
        assert!(panel.tick_decay(None), "bars are still decaying");

        let mut settled = false;
        for _ in 0..400 {
            if !panel.tick_decay(None) {
                settled = true;
                break;
            }
        }
        assert!(
            settled,
            "decay must settle so the ticker can stop repainting"
        );

        panel.trigger_interrupted(None);
        panel.interrupted_at = Some(Instant::now() - BARGE_IN_FLASH - Duration::from_millis(1));
        panel.tick_decay(None);
        assert!(!panel.is_interrupted, "tick_decay must expire an old flash");
    }

    #[test]
    fn test_snapshot_sync() {
        let mut panel = WaveformPanel::new(I18n::es(), OrionTheme::new());
        let snapshot = HudSnapshot {
            connection: ConnectionStatus::Connected,
            mic_rms: 0.35,
            output_rms: 0.60,
            output_active: true,
            ..Default::default()
        };

        panel.update_from_snapshot(&snapshot, None);
        assert_eq!(panel.mic_rms, 0.35);
        assert_eq!(panel.output_rms, 0.60);
        assert!(panel.is_speaking);
        assert_eq!(panel.status_label(), "OrionXn está hablando");
        assert_eq!(panel.audio_visual_state(), AudioVisualState::OrionSpeaking);
    }

    #[test]
    fn test_process_raw_dsp_audio() {
        let mut panel = WaveformPanel::new(I18n::es(), OrionTheme::new());
        panel.set_connection_status(ConnectionStatus::Connected, None);

        // Feed sine wave-like float samples
        let samples: Vec<f32> = (0..480).map(|i| (i as f32 * 0.1).sin() * 0.5).collect();
        panel.process_raw_mic_samples(&samples, None);
        assert!(panel.mic_rms > 0.1);
        assert!(panel.mic_bars.iter().any(|&b| b > 0.1));

        // Output voice
        let out_samples: Vec<f32> = (0..480).map(|i| (i as f32 * 0.2).cos() * 0.8).collect();
        panel.process_raw_output_samples(&out_samples, None);
        assert!(panel.output_rms > 0.1);
        assert!(panel.is_speaking);
        assert_eq!(panel.audio_visual_state(), AudioVisualState::OrionSpeaking);

        // Advance decay ticks: signal should decay smoothly
        let initial_mic_peak = panel.mic_smoother.peaks[0];
        panel.tick_decay(None);
        assert!(panel.mic_smoother.smoothed[0] <= initial_mic_peak + 0.01);
    }

    #[test]
    fn test_process_raw_pcm16_bytes() {
        let mut panel = WaveformPanel::new(I18n::es(), OrionTheme::new());
        panel.set_connection_status(ConnectionStatus::Connected, None);

        // 320 bytes = 160 i16 samples (10ms @ 16kHz)
        let pcm_bytes = [0x7F, 0x3F].repeat(160);
        panel.process_raw_mic_pcm(&pcm_bytes, None);
        assert!(panel.mic_rms > 0.0);
        assert!(panel.mic_bars.iter().any(|&b| b > 0.0));

        // 480 bytes = 240 i16 samples (10ms @ 24kHz)
        let out_pcm_bytes = [0x00, 0x40].repeat(240);
        panel.process_raw_output_pcm(&out_pcm_bytes, None);
        assert!(panel.output_rms > 0.0);
        assert!(panel.is_speaking);
    }

    #[test]
    fn turn_label_follows_audio_activity() {
        let mut panel = WaveformPanel::new(I18n::es(), OrionTheme::new());
        panel.set_connection_status(ConnectionStatus::Connected, None);

        // User listening / active mic
        panel.set_mic_data(&[0.4; 48], 0.4, None);
        assert_eq!(panel.turn_speaker_label(), "Tú");

        // OrionXn speaking takes priority
        panel.set_output_data(&[0.6; 48], 0.62, None);
        assert_eq!(panel.turn_speaker_label(), "OrionXn");

        // English parity
        panel.set_i18n(I18n::en(), None);
        assert_eq!(panel.turn_speaker_label(), "OrionXn");

        panel.set_output_data(&[0.0; 48], 0.0, None);
        assert_eq!(panel.turn_speaker_label(), "You");

        // Silence / muted
        panel.set_listening_mode(ListeningMode::Muted, None);
        assert_eq!(panel.turn_speaker_label(), "—");
    }

    #[test]
    fn rms_readout_v2_locale() {
        let mut panel = WaveformPanel::new(I18n::es(), OrionTheme::new());
        panel.set_mic_data(&[], 0.0, None);
        panel.set_output_data(&[], 0.62, None);
        assert_eq!(
            panel.rms_readout_parts(),
            (
                "micro 0 %".to_string(),
                "voz 62 %".to_string(),
                "24 kHz".to_string()
            )
        );

        panel.set_i18n(I18n::en(), None);
        assert_eq!(
            panel.rms_readout_parts(),
            (
                "mic 0%".to_string(),
                "voice 62%".to_string(),
                "24 kHz".to_string()
            )
        );
    }

    #[test]
    fn mirrored_bars_symmetric_about_horizon() {
        let bounds = LayoutBounds::new(0.0, 0.0, 960.0, 180.0);
        let amps = [0.05, 0.4, 0.85, 0.2];
        let rects = WaveformGeometry::compute_mirrored_strip_rects(bounds, &amps, 3.0, 2.0);
        assert_eq!(rects.len(), 4);
        let horizon = bounds.y + bounds.height * 0.5;
        for r in &rects {
            let center = r.y + r.height * 0.5;
            assert!(
                (center - horizon).abs() < 1e-3,
                "bar center {center} must match horizon {horizon}"
            );
        }
    }

    #[test]
    fn bar_tone_uses_palette_only() {
        assert_eq!(
            waveform_bar_tone(AudioVisualState::OrionSpeaking, 0.5),
            WaveformBarTone::ActiveViolet
        );
        assert_eq!(
            waveform_bar_tone(AudioVisualState::OrionSpeaking, 0.01),
            WaveformBarTone::QuietMuted
        );
        assert_eq!(
            waveform_bar_tone(AudioVisualState::BargeIn, 0.5),
            WaveformBarTone::InterruptedBad
        );
        assert_eq!(
            waveform_bar_tone(AudioVisualState::Silence, 0.5),
            WaveformBarTone::QuietMuted
        );
    }

    #[test]
    fn latency_none_hides_label_and_some_formats_bilingual() {
        assert_eq!(format_latency_readout(None, &I18n::es()), None);
        assert_eq!(format_latency_readout(None, &I18n::en()), None);
        assert_eq!(
            format_latency_readout(Some(380), &I18n::es()),
            Some("Latencia 380 ms".to_string())
        );
        assert_eq!(
            format_latency_readout(Some(380), &I18n::en()),
            Some("Latency 380 ms".to_string())
        );
    }

    #[test]
    fn update_from_snapshot_wires_latency_ms() {
        let mut panel = WaveformPanel::new(I18n::es(), OrionTheme::new());
        assert_eq!(panel.latency_ms, None);

        let snap = HudSnapshot {
            latency_ms: Some(380),
            ..Default::default()
        };
        panel.update_from_snapshot(&snap, None);
        assert_eq!(panel.latency_ms, Some(380));

        panel.update_from_snapshot(&HudSnapshot::default(), None);
        assert_eq!(panel.latency_ms, None);
    }

    #[test]
    fn continuous_connected_silence_stays_idle_and_voice_activates() {
        let mut panel = WaveformPanel::new(I18n::es(), OrionTheme::new());
        panel.set_connection_status(ConnectionStatus::Connected, None);
        panel.set_listening_mode(ListeningMode::Continuous, None);

        // Absolute silence (0.0) and noise floor <= 0.005 must remain Silence
        assert_eq!(panel.audio_visual_state(), AudioVisualState::Silence);
        assert!(!panel.audio_visual_state().is_voice_active());
        assert_eq!(panel.turn_speaker_label(), "—");

        panel.set_mic_data(&[0.005; 48], 0.005, None);
        assert_eq!(panel.audio_visual_state(), AudioVisualState::Silence);
        assert!(!panel.audio_visual_state().is_voice_active());
        assert_eq!(panel.turn_speaker_label(), "—");

        // Incoming user speech > 0.005 activates UserSpeaking
        panel.set_mic_data(&[0.02; 48], 0.02, None);
        assert_eq!(panel.audio_visual_state(), AudioVisualState::UserSpeaking);
        assert!(panel.audio_visual_state().is_voice_active());
        assert_eq!(panel.turn_speaker_label(), "Tú");
        panel.set_i18n(I18n::en(), None);
        assert_eq!(panel.turn_speaker_label(), "You");

        // OrionXn speaking takes priority over active mic
        panel.set_output_data(&[0.5; 48], 0.5, None);
        assert_eq!(panel.audio_visual_state(), AudioVisualState::OrionSpeaking);
        assert_eq!(panel.turn_speaker_label(), "OrionXn");
    }

    #[test]
    fn s15_waveform_panel_set_theme_updates_theme() {
        use orion_theme::Color;

        let mut panel = WaveformPanel::new(I18n::es(), OrionTheme::new());
        let mut custom = OrionTheme::new();
        custom.brand.cell = Color::from_hex(0xFFFFFF);
        panel.set_theme(custom);
        assert_eq!(panel.theme.cell(), Color::from_hex(0xFFFFFF).to_gpui_hsla());
    }
}
