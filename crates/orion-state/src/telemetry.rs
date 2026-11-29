use crate::ring::BoundedRingBuffer;
use orion_protocol::telemetry::GpuTelemetry;
use serde::{Deserialize, Serialize};

/// Covers 5 minutes of GPU telemetry at 2-second sampling intervals (150 samples).
pub const TELEMETRY_HISTORY_CAPACITY: usize = 150;

/// Compact historical snapshot of GPU hardware telemetry for HUD sparklines/meters.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct TelemetrySample {
    pub timestamp: f64,
    pub temperature_c: u32,
    pub power_draw_w: f32,
    pub utilization_pct: u32,
    pub vram_utilization_pct: f32,
    pub vram_used_mb: u32,
    pub vram_total_mb: u32,
    pub power_cap_alert: bool,
}

impl TelemetrySample {
    pub fn from_gpu_telemetry(gpu: &GpuTelemetry) -> Self {
        Self {
            timestamp: gpu.timestamp,
            temperature_c: gpu.temperature_c,
            power_draw_w: gpu.power_draw_w,
            utilization_pct: gpu.utilization_pct,
            vram_utilization_pct: gpu.vram_utilization_pct(),
            vram_used_mb: gpu.vram_used_mb,
            vram_total_mb: gpu.vram_total_mb,
            power_cap_alert: gpu.power_cap_alert || gpu.is_over_psu_cap(),
        }
    }
}

/// Managed historical tracker for GPU telemetry, capped at 60 samples.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct GpuTelemetryHistory {
    current: GpuTelemetry,
    history: BoundedRingBuffer<TelemetrySample>,
}

impl Default for GpuTelemetryHistory {
    fn default() -> Self {
        Self {
            current: GpuTelemetry::default(),
            history: BoundedRingBuffer::new(TELEMETRY_HISTORY_CAPACITY),
        }
    }
}

impl GpuTelemetryHistory {
    pub fn new() -> Self {
        Self::default()
    }

    /// Creates telemetry tracker with explicit ring buffer history capacity.
    pub fn with_capacity(capacity: usize) -> Self {
        Self {
            current: GpuTelemetry::default(),
            history: BoundedRingBuffer::new(capacity),
        }
    }

    /// Dynamically resizes the telemetry history capacity.
    pub fn set_capacity(&mut self, capacity: usize) {
        self.history.set_capacity(capacity);
    }

    /// Access the latest telemetry reading.
    pub fn current(&self) -> &GpuTelemetry {
        &self.current
    }

    /// Access the historical telemetry ring buffer.
    pub fn history(&self) -> &BoundedRingBuffer<TelemetrySample> {
        &self.history
    }

    /// Updates telemetry, enforcing the 270W safe PSU threshold check,
    /// updating `power_cap_alert`, and recording into the 60-sample ring buffer.
    pub fn update(&mut self, mut telemetry: GpuTelemetry) {
        // Enforce safe PSU cap (270W default) alert flag propagation. A non-finite or
        // non-positive cap falls back to the default: fail-closed (Q1-08).
        let cap = telemetry.effective_psu_cap_w();
        telemetry.psu_safe_cap_w = cap;

        if telemetry.power_draw_w >= cap {
            telemetry.power_cap_alert = true;
        }

        let sample = TelemetrySample::from_gpu_telemetry(&telemetry);
        self.history.push(sample);
        self.current = telemetry;
    }

    /// Like [`update`](Self::update), but stamps `received_ts` when the reading has no
    /// valid timestamp of its own. `/api/desktop/hud` never sends one, so without this
    /// every HTTP sample would have `timestamp == 0` and freshness could not be judged (Q1-07).
    pub fn update_at(&mut self, mut telemetry: GpuTelemetry, received_ts: f64) {
        if !(telemetry.timestamp.is_finite() && telemetry.timestamp > 0.0) {
            telemetry.timestamp = received_ts;
        }
        self.update(telemetry);
    }

    /// Returns all historical samples from oldest to newest as a Vec.
    pub fn samples(&self) -> Vec<TelemetrySample> {
        self.history.to_vec()
    }

    /// Number of historical samples currently recorded.
    pub fn count(&self) -> usize {
        self.history.len()
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn test_psu_270w_alert_flag_propagation() {
        let mut tracker = GpuTelemetryHistory::new();
        let tel = GpuTelemetry {
            power_draw_w: 269.5,
            psu_safe_cap_w: 270.0,
            power_cap_alert: false,
            ..Default::default()
        };
        tracker.update(tel);
        assert!(!tracker.current().power_cap_alert);

        let tel2 = GpuTelemetry {
            power_draw_w: 270.1,
            psu_safe_cap_w: 270.0,
            power_cap_alert: false, // Intentionally false from input
            ..Default::default()
        };
        tracker.update(tel2);
        // Must be automatically set to true due to cap enforcement!
        assert!(tracker.current().power_cap_alert);
        assert!(tracker.history().newest().unwrap().power_cap_alert);
    }

    #[test]
    fn test_telemetry_history_eviction_cap_150() {
        let mut tracker = GpuTelemetryHistory::new();
        for i in 0..175 {
            let tel = GpuTelemetry {
                temperature_c: i,
                ..Default::default()
            };
            tracker.update(tel);
        }
        assert_eq!(tracker.history().len(), 150);
        assert_eq!(tracker.history().capacity(), 150);
        assert_eq!(tracker.history().oldest().unwrap().temperature_c, 25);
        assert_eq!(tracker.history().newest().unwrap().temperature_c, 174);
    }
}
