use serde::{Deserialize, Deserializer, Serialize};

/// Safe PSU power cap for Nero's NVIDIA GeForce RTX 3080 Ti (270W).
pub const DEFAULT_PSU_SAFE_CAP_W: f32 = 270.0;

/// Origin of hardware telemetry metrics.
///
/// Deserialization is lenient (Q1-15): `"remote"` / `"oci"` (any case) map to `Remote`,
/// and any other value, `null` included, maps to `Local`, so an unexpected `source`
/// forwarded raw from a heartbeat never breaks the whole HUD payload.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Serialize, Default)]
#[serde(rename_all = "snake_case")]
pub enum TelemetrySource {
    #[default]
    Local,
    Remote,
}

impl TelemetrySource {
    pub fn as_str(&self) -> &'static str {
        match self {
            Self::Local => "local",
            Self::Remote => "remote",
        }
    }

    fn from_str_lenient(s: &str) -> Self {
        match s.trim().to_ascii_lowercase().as_str() {
            "remote" | "oci" => Self::Remote,
            _ => Self::Local,
        }
    }
}

impl<'de> Deserialize<'de> for TelemetrySource {
    fn deserialize<D>(deserializer: D) -> std::result::Result<Self, D::Error>
    where
        D: Deserializer<'de>,
    {
        let value = serde_json::Value::deserialize(deserializer)?;
        Ok(value
            .as_str()
            .map(Self::from_str_lenient)
            .unwrap_or_default())
    }
}

/// GPU hardware metrics telemetry snapshot.
///
/// Deserialization goes through [`RawGpuTelemetry`] (Q1-01): `desktop_hud.py` keeps the
/// raw heartbeat keys (`temperature`, `power_w`, `memory_used`, …) **and** adds the
/// canonical ones, so both can arrive at once. Canonical keys win, aliases are the
/// fallback, exactly like `normalize_hardware_telemetry`. Numeric values are lenient
/// (numbers or numeric strings; anything else counts as missing).
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(from = "RawGpuTelemetry")]
pub struct GpuTelemetry {
    pub gpu_name: String,
    pub temperature_c: u32,
    pub power_draw_w: f32,
    pub power_limit_w: f32,
    pub psu_safe_cap_w: f32,
    pub utilization_pct: u32,
    pub vram_used_mb: u32,
    pub vram_total_mb: u32,
    pub power_cap_alert: bool,
    pub status: Option<String>,
    pub source: TelemetrySource,
    pub timestamp: f64,
}

/// Wire shape accepted for [`GpuTelemetry`]: every canonical key plus its Python aliases.
#[derive(Deserialize, Default)]
#[serde(default)]
struct RawGpuTelemetry {
    #[serde(deserialize_with = "lenient_string")]
    gpu_name: Option<String>,
    #[serde(deserialize_with = "lenient_string")]
    gpu: Option<String>,
    #[serde(deserialize_with = "lenient_f64")]
    temperature_c: Option<f64>,
    #[serde(deserialize_with = "lenient_f64")]
    temperature: Option<f64>,
    #[serde(deserialize_with = "lenient_f64")]
    power_draw_w: Option<f64>,
    #[serde(deserialize_with = "lenient_f64")]
    power_w: Option<f64>,
    #[serde(deserialize_with = "lenient_f64")]
    power: Option<f64>,
    #[serde(deserialize_with = "lenient_f64")]
    power_limit_w: Option<f64>,
    #[serde(deserialize_with = "lenient_f64")]
    psu_safe_cap_w: Option<f64>,
    #[serde(deserialize_with = "lenient_f64")]
    utilization_pct: Option<f64>,
    #[serde(deserialize_with = "lenient_f64")]
    utilization: Option<f64>,
    #[serde(deserialize_with = "lenient_f64")]
    vram_used_mb: Option<f64>,
    #[serde(deserialize_with = "lenient_f64")]
    memory_used: Option<f64>,
    #[serde(deserialize_with = "lenient_f64")]
    vram_total_mb: Option<f64>,
    #[serde(deserialize_with = "lenient_f64")]
    memory_total: Option<f64>,
    #[serde(deserialize_with = "lenient_bool")]
    power_cap_alert: bool,
    #[serde(deserialize_with = "lenient_string")]
    status: Option<String>,
    source: TelemetrySource,
    #[serde(deserialize_with = "lenient_f64")]
    timestamp: Option<f64>,
}

fn lenient_f64<'de, D: Deserializer<'de>>(d: D) -> std::result::Result<Option<f64>, D::Error> {
    let value = serde_json::Value::deserialize(d)?;
    Ok(match value {
        serde_json::Value::Number(n) => n.as_f64(),
        serde_json::Value::String(s) => s.trim().parse::<f64>().ok(),
        _ => None,
    }
    .filter(|v| v.is_finite()))
}

fn lenient_string<'de, D: Deserializer<'de>>(
    d: D,
) -> std::result::Result<Option<String>, D::Error> {
    let value = serde_json::Value::deserialize(d)?;
    Ok(match value {
        serde_json::Value::String(s) => Some(s),
        serde_json::Value::Number(n) => Some(n.to_string()),
        _ => None,
    })
}

fn lenient_bool<'de, D: Deserializer<'de>>(d: D) -> std::result::Result<bool, D::Error> {
    let value = serde_json::Value::deserialize(d)?;
    Ok(matches!(value, serde_json::Value::Bool(true)))
}

/// Saturating conversion to `u32` for counters that can never be negative.
fn to_u32(v: f64) -> u32 {
    if v <= 0.0 {
        0
    } else if v >= u32::MAX as f64 {
        u32::MAX
    } else {
        v as u32
    }
}

impl From<RawGpuTelemetry> for GpuTelemetry {
    fn from(raw: RawGpuTelemetry) -> Self {
        Self {
            gpu_name: raw.gpu_name.or(raw.gpu).unwrap_or_default(),
            // Python: int(round(float(x)))
            temperature_c: raw
                .temperature_c
                .or(raw.temperature)
                .map(|t| to_u32(t.round()))
                .unwrap_or(0),
            power_draw_w: raw
                .power_draw_w
                .or(raw.power_w)
                .or(raw.power)
                .unwrap_or(0.0) as f32,
            power_limit_w: raw.power_limit_w.unwrap_or(0.0) as f32,
            psu_safe_cap_w: raw
                .psu_safe_cap_w
                .map(|c| c as f32)
                .unwrap_or(DEFAULT_PSU_SAFE_CAP_W),
            utilization_pct: raw
                .utilization_pct
                .or(raw.utilization)
                .map(to_u32)
                .unwrap_or(0),
            vram_used_mb: raw
                .vram_used_mb
                .or(raw.memory_used)
                .map(to_u32)
                .unwrap_or(0),
            vram_total_mb: raw
                .vram_total_mb
                .or(raw.memory_total)
                .map(to_u32)
                .unwrap_or(0),
            power_cap_alert: raw.power_cap_alert,
            status: raw.status,
            source: raw.source,
            timestamp: raw.timestamp.unwrap_or(0.0),
        }
    }
}

impl Default for GpuTelemetry {
    fn default() -> Self {
        Self {
            gpu_name: "NVIDIA GeForce RTX 3080 Ti".to_string(),
            temperature_c: 0,
            power_draw_w: 0.0,
            power_limit_w: 350.0,
            psu_safe_cap_w: DEFAULT_PSU_SAFE_CAP_W,
            utilization_pct: 0,
            vram_used_mb: 0,
            vram_total_mb: 12288,
            power_cap_alert: false,
            status: Some("nominal".to_string()),
            source: TelemetrySource::Local,
            timestamp: 0.0,
        }
    }
}

impl GpuTelemetry {
    /// PSU cap actually enforced: `psu_safe_cap_w` if finite and positive, otherwise the
    /// 270 W default (fail-closed: a `NaN`/`inf`/`0` cap must never disable the alarm).
    pub fn effective_psu_cap_w(&self) -> f32 {
        if self.psu_safe_cap_w.is_finite() && self.psu_safe_cap_w > 0.0 {
            self.psu_safe_cap_w
        } else {
            DEFAULT_PSU_SAFE_CAP_W
        }
    }

    /// Calculate whether the current power draw reaches or breaches the PSU safe threshold (>= cap).
    pub fn is_over_psu_cap(&self) -> bool {
        self.power_draw_w >= self.effective_psu_cap_w()
    }

    /// Calculate VRAM usage as percentage [0.0, 100.0].
    pub fn vram_utilization_pct(&self) -> f32 {
        if self.vram_total_mb == 0 {
            0.0
        } else {
            (self.vram_used_mb as f32 / self.vram_total_mb as f32) * 100.0
        }
    }

    /// Recalculate power_cap_alert from current power_draw_w and psu_safe_cap_w.
    pub fn update_power_cap_alert(&mut self) {
        self.power_cap_alert = self.is_over_psu_cap();
    }
}
