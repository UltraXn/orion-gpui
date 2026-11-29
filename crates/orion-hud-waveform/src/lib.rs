//! GPU-accelerated Dynamic Dual Waveform HUD component for Orion GPUI.
//!
//! Provides real-time mirrored spectrum/amplitude bars for both Microphone Input
//! (electric cyan) and Orion Voice Output (violet/amber/active glow) inside GPUI,
//! supporting Listening, Speaking, Interrupted (barge-in flash), and Muted states.

pub mod geometry;
pub mod panel;

pub use geometry::{
    AudioVisualState, BarAlignment, BarLayoutConfig, BarRect, DualWaveformConfig, EnvelopePoint,
    LayoutBounds, PeakHoldBuffer, PeakMarker, WaveformDecayConfig, WaveformGeometry,
};
pub use panel::WaveformPanel;
