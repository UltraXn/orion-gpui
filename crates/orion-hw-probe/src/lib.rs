pub mod collector;
pub mod error;
pub mod parser;
pub mod path;

// Public re-exports
pub use collector::{
    DEFAULT_TIMEOUT, NVIDIA_SMI_QUERY_ARGS, NVIDIA_SMI_QUERY_ARGS_WITH_NAME,
    collect_all_gpu_telemetry, collect_gpu_telemetry, collect_gpu_telemetry_or_fallback,
    collect_local_telemetry, execute_nvidia_smi, execute_nvidia_smi_with_args, spawn_gpu_telemetry,
    spawn_local_telemetry,
};
pub use error::{HwProbeError, Result};
pub use parser::{
    DEFAULT_GPU_NAME, DEFAULT_POWER_LIMIT_W, DEFAULT_VRAM_TOTAL_MB, fallback_telemetry, is_na,
    parse_all_nvidia_smi_csv, parse_nvidia_smi_csv, parse_single_gpu_line,
};
pub use path::{find_nvidia_smi, find_nvidia_smi_uncached};

#[cfg(test)]
mod tests {
    use super::*;
    use orion_protocol::{DEFAULT_PSU_SAFE_CAP_W, TelemetrySource};
    use std::path::Path;
    use std::time::Duration;

    #[test]
    fn test_parse_real_rtx_3080_ti_output() {
        let sample = "NVIDIA GeForce RTX 3080 Ti, 68, 116.62, 350.00, 1234, 12288, 8\n";
        let res =
            parse_nvidia_smi_csv(sample, DEFAULT_PSU_SAFE_CAP_W).expect("Failed to parse sample");

        assert_eq!(res.gpu_name, "NVIDIA GeForce RTX 3080 Ti");
        assert_eq!(res.temperature_c, 68);
        assert!((res.power_draw_w - 116.62).abs() < 1e-2);
        assert!((res.power_limit_w - 350.00).abs() < 1e-2);
        assert_eq!(res.vram_used_mb, 1234);
        assert_eq!(res.vram_total_mb, 12288);
        assert_eq!(res.utilization_pct, 8);
        assert!(
            !res.power_cap_alert,
            "116.62W should not trigger alert on 270W cap"
        );
        assert_eq!(res.status, Some("nominal".to_string()));
        assert_eq!(res.psu_safe_cap_w, 270.0);
        assert_eq!(res.source, TelemetrySource::Local);
        assert!(res.timestamp > 0.0);
        assert!((res.vram_utilization_pct() - 10.04).abs() < 0.1);
    }

    #[test]
    fn test_parse_6_column_query() {
        // Query format: temperature.gpu,power.draw,power.limit,memory.used,memory.total,utilization.gpu
        let sample_6col = "67, 114.74, 350.00, 1019, 12288, 13\n";
        let res = parse_nvidia_smi_csv(sample_6col, DEFAULT_PSU_SAFE_CAP_W)
            .expect("Should parse 6-column CSV");

        assert_eq!(res.gpu_name, DEFAULT_GPU_NAME);
        assert_eq!(res.temperature_c, 67);
        assert!((res.power_draw_w - 114.74).abs() < 1e-2);
        assert!((res.power_limit_w - 350.00).abs() < 1e-2);
        assert_eq!(res.vram_used_mb, 1019);
        assert_eq!(res.vram_total_mb, 12288);
        assert_eq!(res.utilization_pct, 13);
        assert!(!res.power_cap_alert);
        assert_eq!(res.status, Some("nominal".to_string()));
    }

    #[test]
    fn test_psu_cap_alert_triggers_at_270w() {
        // Below cap
        let below = "NVIDIA GeForce RTX 3080 Ti, 65, 269.90, 350.00, 2000, 12288, 50";
        let res_below = parse_nvidia_smi_csv(below, 270.0).unwrap();
        assert!(
            !res_below.power_cap_alert,
            "269.9W must not trigger >= 270W alert"
        );
        assert_eq!(res_below.status, Some("nominal".to_string()));

        // Exactly at cap (270.0W)
        let exact = "NVIDIA GeForce RTX 3080 Ti, 72, 270.00, 350.00, 4000, 12288, 70";
        let res_exact = parse_nvidia_smi_csv(exact, 270.0).unwrap();
        assert!(
            res_exact.power_cap_alert,
            "270.00W must trigger >= 270W alert"
        );
        assert_eq!(res_exact.status, Some("power_cap_alert".to_string()));

        // Well above cap (overclocked/spike 310.5W)
        let above = "NVIDIA GeForce RTX 3080 Ti, 81, 310.50, 350.00, 8000, 12288, 95";
        let res_above = parse_nvidia_smi_csv(above, 270.0).unwrap();
        assert!(
            res_above.power_cap_alert,
            "310.50W must trigger >= 270W alert"
        );
        assert_eq!(res_above.status, Some("power_cap_alert".to_string()));

        // Custom cap (e.g. 240W)
        let custom = "NVIDIA GeForce RTX 3080 Ti, 69, 245.00, 350.00, 3000, 12288, 60";
        let res_custom = parse_nvidia_smi_csv(custom, 240.0).unwrap();
        assert!(
            res_custom.power_cap_alert,
            "245.00W must trigger >= 240W alert"
        );
        assert_eq!(res_custom.status, Some("power_cap_alert".to_string()));
    }

    #[test]
    fn test_malformed_csv_edge_cases() {
        // Empty output
        assert!(matches!(
            parse_nvidia_smi_csv("", 270.0),
            Err(HwProbeError::EmptyOutput)
        ));

        // Whitespace only
        assert!(matches!(
            parse_nvidia_smi_csv("   \r\n  \t  ", 270.0),
            Err(HwProbeError::EmptyOutput)
        ));

        // Too few columns (5 columns instead of 7)
        let short = "NVIDIA GeForce RTX 3080 Ti, 68, 116.62, 350.00, 1234";
        match parse_nvidia_smi_csv(short, 270.0) {
            Err(HwProbeError::InvalidColumnCount {
                expected, actual, ..
            }) => {
                assert_eq!(expected, 7);
                assert_eq!(actual, 5);
            }
            other => panic!("Expected InvalidColumnCount, got {:?}", other),
        }

        // Too few columns in numeric 6-col mode (4 columns)
        let short_num = "68, 116.62, 350.00, 1234";
        match parse_nvidia_smi_csv(short_num, 270.0) {
            Err(HwProbeError::InvalidColumnCount {
                expected, actual, ..
            }) => {
                assert_eq!(expected, 6);
                assert_eq!(actual, 4);
            }
            other => panic!("Expected InvalidColumnCount, got {:?}", other),
        }

        // Too many columns (8 columns)
        let long = "NVIDIA GeForce RTX 3080 Ti, 68, 116.62, 350.00, 1234, 12288, 8, extra";
        match parse_nvidia_smi_csv(long, 270.0) {
            Err(HwProbeError::InvalidColumnCount {
                expected, actual, ..
            }) => {
                assert_eq!(expected, 7);
                assert_eq!(actual, 8);
            }
            other => panic!("Expected InvalidColumnCount, got {:?}", other),
        }

        // Non-numeric temperature without brackets (e.g. invalid syntax)
        let bad_temp = "NVIDIA GeForce RTX 3080 Ti, N/A, 116.62, 350.00, 1234, 12288, 8";
        match parse_nvidia_smi_csv(bad_temp, 270.0) {
            Err(HwProbeError::ParseInt { field, value, .. }) => {
                assert_eq!(field, "temperature_c");
                assert_eq!(value, "N/A");
            }
            other => panic!("Expected ParseInt for temperature_c, got {:?}", other),
        }

        // Non-numeric wattage
        let bad_power = "NVIDIA GeForce RTX 3080 Ti, 68, [ERR], 350.00, 1234, 12288, 8";
        match parse_nvidia_smi_csv(bad_power, 270.0) {
            Err(HwProbeError::ParseFloat { field, value, .. }) => {
                assert_eq!(field, "power_draw_w");
                assert_eq!(value, "[ERR]");
            }
            other => panic!("Expected ParseFloat for power_draw_w, got {:?}", other),
        }

        // Non-numeric VRAM total
        let bad_vram = "NVIDIA GeForce RTX 3080 Ti, 68, 116.62, 350.00, 1234, invalid, 8";
        match parse_nvidia_smi_csv(bad_vram, 270.0) {
            Err(HwProbeError::ParseInt { field, value, .. }) => {
                assert_eq!(field, "vram_total_mb");
                assert_eq!(value, "invalid");
            }
            other => panic!("Expected ParseInt for vram_total_mb, got {:?}", other),
        }
    }

    #[test]
    fn test_parse_na_values_in_csv() {
        // Full [N/A] line (all sensors returning [N/A])
        let all_na_7col = "[N/A], [N/A], [N/A], [N/A], [N/A], [N/A], [N/A]";
        let res_7col =
            parse_nvidia_smi_csv(all_na_7col, 270.0).expect("Should parse [N/A] line gracefully");
        assert_eq!(res_7col.gpu_name, DEFAULT_GPU_NAME);
        assert_eq!(res_7col.temperature_c, 0);
        assert_eq!(res_7col.power_draw_w, 0.0);
        assert_eq!(res_7col.power_limit_w, DEFAULT_POWER_LIMIT_W);
        assert_eq!(res_7col.vram_used_mb, 0);
        assert_eq!(res_7col.vram_total_mb, DEFAULT_VRAM_TOTAL_MB);
        assert_eq!(res_7col.utilization_pct, 0);

        // 6-col query with [N/A] and [Not Supported]
        let partial_na = "[Not Supported], [N/A], 350.00, [N/A], 12288, [N/A]";
        let res_partial =
            parse_nvidia_smi_csv(partial_na, 270.0).expect("Should parse partial [N/A]");
        assert_eq!(res_partial.temperature_c, 0);
        assert_eq!(res_partial.power_draw_w, 0.0);
        assert_eq!(res_partial.power_limit_w, 350.0);
        assert_eq!(res_partial.vram_used_mb, 0);
        assert_eq!(res_partial.vram_total_mb, 12288);
        assert_eq!(res_partial.utilization_pct, 0);
    }

    #[test]
    fn test_parse_multi_gpu_csv() {
        // CSV with two GPUs: RTX 3060 (secondary) and RTX 3080 Ti (primary/target)
        let multi_csv = "\
NVIDIA GeForce RTX 3060, 42, 55.00, 170.00, 1024, 12288, 10\r\n\
NVIDIA GeForce RTX 3080 Ti, 69, 145.50, 350.00, 4096, 12288, 45\r\n";

        // Test parsing all GPUs
        let all = parse_all_nvidia_smi_csv(multi_csv, 270.0).expect("Should parse all GPUs");
        assert_eq!(all.len(), 2);
        assert_eq!(all[0].gpu_name, "NVIDIA GeForce RTX 3060");
        assert_eq!(all[0].temperature_c, 42);
        assert_eq!(all[1].gpu_name, "NVIDIA GeForce RTX 3080 Ti");
        assert_eq!(all[1].temperature_c, 69);

        // Test parse_nvidia_smi_csv prioritizes RTX 3080 Ti even when not first
        let primary = parse_nvidia_smi_csv(multi_csv, 270.0).expect("Should pick RTX 3080 Ti");
        assert_eq!(primary.gpu_name, "NVIDIA GeForce RTX 3080 Ti");
        assert_eq!(primary.temperature_c, 69);
        assert!((primary.power_draw_w - 145.50).abs() < 1e-2);
    }

    #[test]
    fn test_multiline_and_padded_spaces() {
        let raw = "\r\n\r\n   NVIDIA GeForce RTX 3080 Ti , 70 , 150.25 , 350.00 , 2048 , 12288 , 12   \r\n\r\n";
        let res = parse_nvidia_smi_csv(raw, 270.0).expect("Should parse padded multiline string");
        assert_eq!(res.gpu_name, "NVIDIA GeForce RTX 3080 Ti");
        assert_eq!(res.temperature_c, 70);
        assert!((res.power_draw_w - 150.25).abs() < 1e-2);
        assert_eq!(res.vram_used_mb, 2048);
        assert_eq!(res.utilization_pct, 12);
        assert!(!res.power_cap_alert);
    }

    #[test]
    fn test_fallback_telemetry_defaults() {
        let fb = fallback_telemetry(270.0);
        assert_eq!(fb.gpu_name, "Unavailable");
        assert_eq!(fb.temperature_c, 0);
        assert_eq!(fb.power_draw_w, 0.0);
        assert_eq!(fb.psu_safe_cap_w, 270.0);
        assert!(!fb.power_cap_alert);
        assert_eq!(fb.status, Some("unavailable".to_string()));
        assert_eq!(fb.source, TelemetrySource::Local);
        assert!(fb.timestamp > 0.0);
    }

    #[test]
    fn test_cached_find_nvidia_smi() {
        let p1 = find_nvidia_smi();
        let p2 = find_nvidia_smi();
        assert_eq!(p1, p2, "Subsequent calls must return cached result");

        #[cfg(windows)]
        if let Some(path) = p1 {
            assert!(path.is_file(), "Discovered nvidia-smi must be a valid file");
            assert!(
                path.to_string_lossy()
                    .to_ascii_lowercase()
                    .contains("nvidia-smi"),
                "File name must contain nvidia-smi"
            );
        }
    }

    #[test]
    fn test_read_only_safety_guard_rejects_power_limit_flags() {
        let dummy_path = Path::new("nvidia-smi-dummy");
        let result =
            execute_nvidia_smi_with_args(dummy_path, &["-pl", "280"], Duration::from_millis(50));
        match result {
            Err(HwProbeError::ExecutionFailed(msg)) => {
                assert!(msg.contains("read-only"));
            }
            other => panic!("Expected ExecutionFailed for -pl, got {:?}", other),
        }

        let result_long = execute_nvidia_smi_with_args(
            dummy_path,
            &["--power-limit=250"],
            Duration::from_millis(50),
        );
        assert!(matches!(result_long, Err(HwProbeError::ExecutionFailed(_))));
    }

    /// Q2-08: lista blanca. Cualquier flag que modifique el hardware se rechaza antes
    /// de lanzar el proceso (con una ruta ficticia, un `Io` delataría que se intentó).
    #[test]
    fn test_read_only_guard_rejects_any_mutating_flag() {
        let dummy_path = Path::new("nvidia-smi-dummy");
        let mutating: &[&[&str]] = &[
            &["-r"],
            &["--gpu-reset"],
            &["-pm", "1"],
            &["-ac", "5001,1800"],
            &["-lgc", "300,1500"],
            &["--lock-gpu-clocks=300,1500"],
            &["-lmc", "5001"],
            &["-rgc"],
            &["-c", "3"],
            &["-e", "0"],
            &["-dm", "1"],
            &["-mig", "1"],
            &["-PL", "280"],
            &[],
            &["--query-gpu=power.draw", "-pl", "280"],
        ];
        for args in mutating {
            let res = execute_nvidia_smi_with_args(dummy_path, args, Duration::from_millis(50));
            assert!(
                matches!(res, Err(HwProbeError::ExecutionFailed(ref m)) if m.contains("read-only")),
                "args {args:?} no se rechazaron: {res:?}"
            );
        }
    }

    #[test]
    fn test_read_only_guard_allows_query_args() {
        let dummy_path = Path::new("nvidia-smi-dummy");
        for args in [
            NVIDIA_SMI_QUERY_ARGS,
            NVIDIA_SMI_QUERY_ARGS_WITH_NAME,
            &["-L"],
        ] {
            let res = execute_nvidia_smi_with_args(dummy_path, args, Duration::from_millis(50));
            // Pasa la guarda y falla al lanzar el binario ficticio.
            assert!(matches!(res, Err(HwProbeError::Io(_))), "{args:?}: {res:?}");
        }
    }

    /// Q2-17: un tope inválido (NaN, 0, inf) no puede desactivar la alarma (fail-closed).
    #[test]
    fn test_invalid_psu_cap_falls_back_to_default() {
        let line = "NVIDIA GeForce RTX 3080 Ti, 70, 300.0, 350.00, 1000, 12288, 90";
        for cap in [f32::NAN, 0.0, -5.0, f32::INFINITY] {
            let t = parse_single_gpu_line(line, cap).expect("parse");
            assert!(t.power_cap_alert, "cap {cap}: 300 W no alertó");
            assert_eq!(t.psu_safe_cap_w, DEFAULT_PSU_SAFE_CAP_W);
        }
        let below = "NVIDIA GeForce RTX 3080 Ti, 70, 200.0, 350.00, 1000, 12288, 90";
        assert!(
            !parse_single_gpu_line(below, f32::NAN)
                .unwrap()
                .power_cap_alert
        );
        assert_eq!(
            fallback_telemetry(f32::NAN).psu_safe_cap_w,
            DEFAULT_PSU_SAFE_CAP_W
        );
    }

    #[test]
    fn test_non_finite_power_draw_is_zero() {
        let line = "NVIDIA GeForce RTX 3080 Ti, 70, nan, 350.00, 1000, 12288, 90";
        let t = parse_single_gpu_line(line, DEFAULT_PSU_SAFE_CAP_W).expect("parse");
        assert_eq!(t.power_draw_w, 0.0);
    }

    /// Q2-18(a): una salida mayor que el buffer de la tubería no puede bloquear al hijo
    /// hasta el timeout (antes se leía stdout solo después de que terminara).
    #[cfg(windows)]
    #[test]
    fn test_large_output_does_not_deadlock_until_timeout() {
        use std::time::Instant;
        let script = std::env::temp_dir().join("orion_hw_probe_big_output.cmd");
        // ~1,2 MB por stdout, muy por encima del buffer de una tubería anónima (4-64 KB).
        std::fs::write(
            &script,
            "@echo off\r\nfor /L %%i in (1,1,20000) do echo 0123456789012345678901234567890123456789012345678901234567890\r\n",
        )
        .unwrap();
        let t0 = Instant::now();
        let res = execute_nvidia_smi_with_args(
            &script,
            &["--query-gpu=power.draw"],
            Duration::from_secs(20),
        );
        let out = res.expect("no debe expirar");
        assert!(out.len() > 1_000_000, "salida truncada: {}", out.len());
        assert!(t0.elapsed() < Duration::from_secs(20));
        let _ = std::fs::remove_file(&script);
    }

    #[test]
    fn test_spawn_telemetry_threads() {
        // Verify background threads can be spawned and joined cleanly without blocking UI
        let handle = spawn_local_telemetry().expect("spawn worker thread");
        let telem = handle.join().expect("Thread should join without panic");
        assert!(telem.timestamp > 0.0);
    }

    #[test]
    #[ignore = "requires real NVIDIA GPU and nvidia-smi executable"]
    fn test_live_gpu_probe_on_windows_host() {
        #[cfg(windows)]
        if find_nvidia_smi().is_some() {
            let res = collect_gpu_telemetry(Duration::from_millis(3000), 270.0);
            assert!(res.is_ok(), "Live telemetry collection failed: {:?}", res);
            let telem = res.unwrap();
            assert!(telem.gpu_name.contains("RTX 3080 Ti") || !telem.gpu_name.is_empty());
            assert!(telem.temperature_c > 0);
            assert!(telem.vram_total_mb > 0);
        }
    }
}
