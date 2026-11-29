use crate::error::{HwProbeError, Result};
use orion_protocol::{DEFAULT_PSU_SAFE_CAP_W, GpuTelemetry, TelemetrySource};
use std::time::{SystemTime, UNIX_EPOCH};

pub const DEFAULT_GPU_NAME: &str = "NVIDIA GeForce RTX 3080 Ti";
pub const DEFAULT_POWER_LIMIT_W: f32 = 350.0;
pub const DEFAULT_VRAM_TOTAL_MB: u32 = 12288;

/// Checks if a string represents an N/A or unsupported sensor value from nvidia-smi.
#[inline]
pub fn is_na(s: &str) -> bool {
    let s = s.trim();
    s == "[N/A]" || s.eq_ignore_ascii_case("[not supported]") || s.eq_ignore_ascii_case("[unknown]")
}

fn parse_u32_field(val: &str, field_name: &'static str, default_if_na: u32) -> Result<u32> {
    let trimmed = val.trim();
    if is_na(trimmed) {
        return Ok(default_if_na);
    }
    trimmed.parse::<u32>().map_err(|e| HwProbeError::ParseInt {
        field: field_name,
        value: trimmed.to_string(),
        source: e,
    })
}

fn parse_f32_field(val: &str, field_name: &'static str, default_if_na: f32) -> Result<f32> {
    let trimmed = val.trim();
    if is_na(trimmed) {
        return Ok(default_if_na);
    }
    trimmed
        .parse::<f32>()
        .map_err(|e| HwProbeError::ParseFloat {
            field: field_name,
            value: trimmed.to_string(),
            source: e,
        })
}

/// PSU cap actually enforced: `psu_cap_w` if finite and positive, otherwise the 270 W
/// default. Fail-closed: an invalid cap must never disable the alarm.
fn sanitize_psu_cap(psu_cap_w: f32) -> f32 {
    if psu_cap_w.is_finite() && psu_cap_w > 0.0 {
        psu_cap_w
    } else {
        DEFAULT_PSU_SAFE_CAP_W
    }
}

/// Parse a single CSV line from `nvidia-smi` into a structured `GpuTelemetry`.
///
/// Supports both:
/// - 6-column query: `temperature.gpu,power.draw,power.limit,memory.used,memory.total,utilization.gpu`
/// - 7-column query: `name,temperature.gpu,power.draw,power.limit,memory.used,memory.total,utilization.gpu`
///
/// Handles `[N/A]` and `[Not Supported]` sensor output gracefully by applying safe fallbacks.
pub fn parse_single_gpu_line(line: &str, psu_cap_w: f32) -> Result<GpuTelemetry> {
    let cols: Vec<&str> = line.split(',').map(str::trim).collect();
    if cols.len() != 6 && cols.len() != 7 {
        let expected = if cols
            .first()
            .is_some_and(|c| c.starts_with(|ch: char| ch.is_ascii_digit()))
        {
            6
        } else {
            7
        };
        return Err(HwProbeError::InvalidColumnCount {
            expected,
            actual: cols.len(),
            line: line.to_string(),
        });
    }

    let (gpu_name, temp_col, pwr_draw_col, pwr_limit_col, vram_used_col, vram_total_col, util_col) =
        if cols.len() == 6 {
            (
                DEFAULT_GPU_NAME.to_string(),
                cols[0],
                cols[1],
                cols[2],
                cols[3],
                cols[4],
                cols[5],
            )
        } else {
            let name = if is_na(cols[0]) || cols[0].is_empty() {
                DEFAULT_GPU_NAME.to_string()
            } else {
                cols[0].to_string()
            };
            (name, cols[1], cols[2], cols[3], cols[4], cols[5], cols[6])
        };

    let temperature_c = parse_u32_field(temp_col, "temperature_c", 0)?;
    let power_draw_w = parse_f32_field(pwr_draw_col, "power_draw_w", 0.0)?;
    let power_draw_w = if power_draw_w.is_finite() {
        power_draw_w
    } else {
        0.0
    };
    let power_limit_w = parse_f32_field(pwr_limit_col, "power_limit_w", DEFAULT_POWER_LIMIT_W)?;
    let vram_used_mb = parse_u32_field(vram_used_col, "vram_used_mb", 0)?;
    let vram_total_mb = parse_u32_field(vram_total_col, "vram_total_mb", DEFAULT_VRAM_TOTAL_MB)?;
    let utilization_pct = parse_u32_field(util_col, "utilization_pct", 0)?;

    let timestamp = SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .map(|d| d.as_secs_f64())
        .unwrap_or(0.0);

    let mut telemetry = GpuTelemetry {
        gpu_name,
        temperature_c,
        power_draw_w,
        power_limit_w,
        psu_safe_cap_w: sanitize_psu_cap(psu_cap_w),
        utilization_pct,
        vram_used_mb,
        vram_total_mb,
        power_cap_alert: false,
        status: None,
        source: TelemetrySource::Local,
        timestamp,
    };
    // Single source of truth for the `>=` alarm rule: `orion-protocol`.
    telemetry.update_power_cap_alert();
    telemetry.status = Some(if telemetry.power_cap_alert {
        "power_cap_alert".to_string()
    } else {
        "nominal".to_string()
    });
    Ok(telemetry)
}

/// Parse raw CSV output from `nvidia-smi` containing one or more GPUs.
/// If multiple GPUs are present, returns all of them as a `Vec<GpuTelemetry>`.
pub fn parse_all_nvidia_smi_csv(csv: &str, psu_cap_w: f32) -> Result<Vec<GpuTelemetry>> {
    let trimmed = csv.trim();
    if trimmed.is_empty() {
        return Err(HwProbeError::EmptyOutput);
    }

    let mut gpus = Vec::new();
    for line in trimmed.lines() {
        let line_trimmed = line.trim();
        if line_trimmed.is_empty() {
            continue;
        }
        gpus.push(parse_single_gpu_line(line_trimmed, psu_cap_w)?);
    }

    if gpus.is_empty() {
        return Err(HwProbeError::EmptyOutput);
    }

    Ok(gpus)
}

/// Parse raw CSV output from `nvidia-smi` into a single structured `GpuTelemetry`.
///
/// If multiple GPUs are present in the output, it prioritizes Nero's RTX 3080 Ti
/// (matching "3080" in the name), falling back to the first available GPU.
pub fn parse_nvidia_smi_csv(csv: &str, psu_cap_w: f32) -> Result<GpuTelemetry> {
    let mut gpus = parse_all_nvidia_smi_csv(csv, psu_cap_w)?;
    if let Some(pos) = gpus.iter().position(|g| g.gpu_name.contains("3080")) {
        Ok(gpus.remove(pos))
    } else {
        Ok(gpus.remove(0))
    }
}

/// Fallback telemetry snapshot when `nvidia-smi` or GPU is unavailable.
pub fn fallback_telemetry(psu_cap_w: f32) -> GpuTelemetry {
    let timestamp = SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .map(|d| d.as_secs_f64())
        .unwrap_or(0.0);

    GpuTelemetry {
        gpu_name: "Unavailable".to_string(),
        temperature_c: 0,
        power_draw_w: 0.0,
        power_limit_w: DEFAULT_POWER_LIMIT_W,
        psu_safe_cap_w: sanitize_psu_cap(psu_cap_w),
        utilization_pct: 0,
        vram_used_mb: 0,
        vram_total_mb: DEFAULT_VRAM_TOTAL_MB,
        power_cap_alert: false,
        status: Some("unavailable".to_string()),
        source: TelemetrySource::Local,
        timestamp,
    }
}
