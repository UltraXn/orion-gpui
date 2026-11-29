use orion_protocol::{DesktopHudPayload, GpuTelemetry, TelemetrySource};

/// Determines if a `GpuTelemetry` instance contains active, valid GPU metrics.
pub fn is_valid_gpu_metrics(telemetry: &GpuTelemetry) -> bool {
    let name_lower = telemetry.gpu_name.to_lowercase();
    if name_lower.contains("cloud cluster")
        || name_lower.contains("arm64")
        || name_lower.trim().is_empty()
    {
        return false;
    }

    // Has actual temperature, wattage, or VRAM consumption
    telemetry.temperature_c > 0 || telemetry.power_draw_w > 0.0 || telemetry.vram_used_mb > 0
}

/// Smoothly merges local hardware telemetry (e.g. from `orion-hw-probe` for RTX 3080 Ti)
/// into a `DesktopHudPayload` when the remote Orion backend does not report valid GPU metrics.
///
/// If the remote backend already has valid GPU data, it is preserved without being overwritten.
/// Returns `true` if local telemetry was merged, `false` if remote data was kept or local was None.
pub fn merge_hardware_telemetry(
    payload: &mut DesktopHudPayload,
    local_telemetry: Option<&GpuTelemetry>,
) -> bool {
    let Some(local) = local_telemetry else {
        return false;
    };

    let needs_merge = match &payload.hardware {
        None => true,
        Some(remote) => !is_valid_gpu_metrics(remote),
    };

    if needs_merge {
        let mut merged = local.clone();
        merged.source = TelemetrySource::Local;
        payload.hardware = Some(merged);
        true
    } else {
        // Remote data is already valid, preserve it
        false
    }
}
