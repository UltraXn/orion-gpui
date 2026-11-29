use crate::error::{HwProbeError, Result};
use crate::parser::{fallback_telemetry, parse_all_nvidia_smi_csv, parse_nvidia_smi_csv};
use crate::path::find_nvidia_smi;
use orion_protocol::{DEFAULT_PSU_SAFE_CAP_W, GpuTelemetry};
use std::io::Read;
use std::path::Path;
use std::process::{Command, Stdio};
use std::time::{Duration, Instant};

pub const DEFAULT_TIMEOUT: Duration = Duration::from_millis(2000);

/// Query arguments as specified by the Orion local telemetry probe specification:
/// `nvidia-smi --query-gpu=temperature.gpu,power.draw,power.limit,memory.used,memory.total,utilization.gpu --format=csv,noheader,nounits`
pub const NVIDIA_SMI_QUERY_ARGS: &[&str] = &[
    "--query-gpu=temperature.gpu,power.draw,power.limit,memory.used,memory.total,utilization.gpu",
    "--format=csv,noheader,nounits",
];

/// Legacy/alternative query arguments including GPU name:
pub const NVIDIA_SMI_QUERY_ARGS_WITH_NAME: &[&str] = &[
    "--query-gpu=name,temperature.gpu,power.draw,power.limit,memory.used,memory.total,utilization.gpu",
    "--format=csv,noheader,nounits",
];

#[cfg(windows)]
const CREATE_NO_WINDOW: u32 = 0x08000000;

/// Read-only allowlist for `nvidia-smi` arguments: queries, output format, GPU
/// selection and listing. Everything else (`-pl`, `-r`, `-pm`, `-ac`, `-lgc`, `-c`,
/// `-e`, `-dm`, `-mig`, ...) can modify the hardware and is refused.
fn is_read_only_arg(arg: &str) -> bool {
    arg.starts_with("--query-gpu=")
        || arg.starts_with("--format=")
        || arg.starts_with("--id=")
        || arg == "-L"
        || arg == "--list-gpus"
}

/// Spawns a thread that drains a child pipe, so the child never blocks on a full pipe.
fn spawn_pipe_reader<R: Read + Send + 'static>(
    mut pipe: R,
) -> Result<std::thread::JoinHandle<String>> {
    std::thread::Builder::new()
        .name("orion-hw-probe-pipe".to_string())
        .spawn(move || {
            let mut buf = String::new();
            let _ = pipe.read_to_string(&mut buf);
            buf
        })
        .map_err(HwProbeError::Io)
}

fn join_pipe_reader(reader: Option<std::thread::JoinHandle<String>>) -> String {
    reader.and_then(|r| r.join().ok()).unwrap_or_default()
}

/// Execute `nvidia-smi` with custom arguments, bounded timeout, and `CREATE_NO_WINDOW`.
///
/// Strictly read-only: every argument must be in the allowlist (`--query-gpu=`,
/// `--format=`, `--id=`, `-L`, `--list-gpus`); anything else, or no arguments at all, is
/// refused before spawning. The PSU cap (270 W) must never be touchable from here.
pub fn execute_nvidia_smi_with_args(
    binary_path: &Path,
    args: &[&str],
    timeout: Duration,
) -> Result<String> {
    if args.is_empty() || !args.iter().all(|a| is_read_only_arg(a)) {
        return Err(HwProbeError::ExecutionFailed(format!(
            "Refusing to execute nvidia-smi with non-allowlisted arguments {args:?}; probe is read-only"
        )));
    }

    let mut cmd = Command::new(binary_path);
    cmd.args(args).stdout(Stdio::piped()).stderr(Stdio::piped());

    #[cfg(windows)]
    {
        use std::os::windows::process::CommandExt;
        cmd.creation_flags(CREATE_NO_WINDOW);
    }

    let mut child = cmd.spawn().map_err(HwProbeError::Io)?;

    // Drain stdout/stderr while waiting: reading only after exit deadlocks as soon as
    // the output exceeds the pipe buffer.
    let stdout = child.stdout.take();
    let stderr = child.stderr.take();
    let readers = (|| -> Result<_> {
        let out = stdout.map(spawn_pipe_reader).transpose()?;
        let err = stderr.map(spawn_pipe_reader).transpose()?;
        Ok((out, err))
    })();
    let (stdout_reader, stderr_reader) = match readers {
        Ok(r) => r,
        Err(e) => {
            let _ = child.kill();
            let _ = child.wait();
            return Err(e);
        }
    };

    let start = Instant::now();
    let poll_interval = Duration::from_millis(15);

    let status = loop {
        match child.try_wait() {
            Ok(Some(status)) => break status,
            Ok(None) => {
                if start.elapsed() >= timeout {
                    let _ = child.kill();
                    let _ = child.wait();
                    // Pipes close with the child; readers finish on their own (detached).
                    return Err(HwProbeError::Timeout(timeout));
                }
                std::thread::sleep(poll_interval);
            }
            Err(e) => {
                let _ = child.kill();
                let _ = child.wait();
                return Err(HwProbeError::Io(e));
            }
        }
    };

    let stdout_str = join_pipe_reader(stdout_reader);
    let stderr_str = join_pipe_reader(stderr_reader);

    if !status.success() {
        return Err(HwProbeError::ProcessExit {
            code: status.code(),
            stderr: stderr_str.trim().to_string(),
        });
    }

    Ok(stdout_str)
}

/// Execute `nvidia-smi` at the specified binary path, with the probe query args (including
/// the GPU `name`, so multi-GPU hosts can pick the RTX 3080 Ti) and bounded timeout.
pub fn execute_nvidia_smi(binary_path: &Path, timeout: Duration) -> Result<String> {
    execute_nvidia_smi_with_args(binary_path, NVIDIA_SMI_QUERY_ARGS_WITH_NAME, timeout)
}

/// Collect telemetry from local GPU using cached `find_nvidia_smi()`.
pub fn collect_gpu_telemetry(timeout: Duration, psu_cap_w: f32) -> Result<GpuTelemetry> {
    let smi_path = find_nvidia_smi().ok_or(HwProbeError::NvidiaSmiNotFound)?;
    let raw_csv = execute_nvidia_smi(&smi_path, timeout)?;
    parse_nvidia_smi_csv(&raw_csv, psu_cap_w)
}

/// Collect telemetry for all local GPUs using cached `find_nvidia_smi()`.
pub fn collect_all_gpu_telemetry(timeout: Duration, psu_cap_w: f32) -> Result<Vec<GpuTelemetry>> {
    let smi_path = find_nvidia_smi().ok_or(HwProbeError::NvidiaSmiNotFound)?;
    let raw_csv = execute_nvidia_smi(&smi_path, timeout)?;
    parse_all_nvidia_smi_csv(&raw_csv, psu_cap_w)
}

/// Collect telemetry with graceful fallback to `fallback_telemetry()` if any step fails.
pub fn collect_gpu_telemetry_or_fallback(timeout: Duration, psu_cap_w: f32) -> GpuTelemetry {
    match collect_gpu_telemetry(timeout, psu_cap_w) {
        Ok(telemetry) => telemetry,
        Err(err) => {
            tracing::warn!("Hardware probe failed, using fallback: {err}");
            fallback_telemetry(psu_cap_w)
        }
    }
}

/// Default entrypoint collecting hardware telemetry for Nero's RTX 3080 Ti with default safe cap and timeout.
pub fn collect_local_telemetry() -> GpuTelemetry {
    collect_gpu_telemetry_or_fallback(DEFAULT_TIMEOUT, DEFAULT_PSU_SAFE_CAP_W)
}

/// Spawn a dedicated worker thread to collect GPU telemetry outside the UI thread.
///
/// # Errors
/// Returns the OS error if the thread cannot be created (no panic).
pub fn spawn_gpu_telemetry(
    timeout: Duration,
    psu_cap_w: f32,
) -> std::io::Result<std::thread::JoinHandle<Result<GpuTelemetry>>> {
    std::thread::Builder::new()
        .name("orion-hw-probe-worker".to_string())
        .spawn(move || collect_gpu_telemetry(timeout, psu_cap_w))
}

/// Spawn a dedicated worker thread to collect telemetry with fallback outside the UI thread.
///
/// # Errors
/// Returns the OS error if the thread cannot be created (no panic).
pub fn spawn_local_telemetry() -> std::io::Result<std::thread::JoinHandle<GpuTelemetry>> {
    std::thread::Builder::new()
        .name("orion-hw-probe-worker".to_string())
        .spawn(collect_local_telemetry)
}
