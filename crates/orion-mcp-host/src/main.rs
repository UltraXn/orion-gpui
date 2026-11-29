use orion_mcp_host::{ActionSafetyPolicy, ComputerUseRouter, run_stdio_server};
use std::sync::Arc;

/// Per-monitor DPI awareness so Win32 window rects, UIA rects and click coordinates all use
/// the same physical pixels.
#[cfg(windows)]
fn enable_dpi_awareness() {
    use windows::Win32::UI::HiDpi::{
        DPI_AWARENESS_CONTEXT_PER_MONITOR_AWARE_V2, SetProcessDpiAwarenessContext,
    };
    // SAFETY: process-wide setting applied once at startup, before any window exists.
    if let Err(e) =
        unsafe { SetProcessDpiAwarenessContext(DPI_AWARENESS_CONTEXT_PER_MONITOR_AWARE_V2) }
    {
        eprintln!("[orion-mcp-host] Warning: could not enable per-monitor DPI awareness: {e}");
    }
}

#[tokio::main]
async fn main() -> Result<(), Box<dyn std::error::Error>> {
    // stdout is reserved for JSON-RPC; diagnostics go to stderr.
    eprintln!("Starting Orion MCP Computer-Use Server...");

    let args = match orion_mcp_host::parse_mcp_host_args(std::env::args().skip(1)) {
        Ok(args) => args,
        Err(e) => {
            eprintln!("[orion-mcp-host] Invalid arguments: {e}");
            std::process::exit(2);
        }
    };
    let use_mock = args.mock;
    let allowed = if args.allow_write_processes_set {
        args.allow_write_processes
    } else {
        orion_config::DesktopConfig::from_env().allowed_write_processes
    };
    let allowed_refs: Vec<&str> = allowed.iter().map(String::as_str).collect();
    let policy = ActionSafetyPolicy::default().with_allowed_write_processes(&allowed_refs);

    let router = if use_mock {
        eprintln!("[orion-mcp-host] Explicit --mock mode: mock backends, real policy.");
        let (router, _, _) = ComputerUseRouter::mock_with_policy(policy);
        router
    } else {
        #[cfg(windows)]
        {
            enable_dpi_awareness();
            match ComputerUseRouter::native(policy) {
                Ok(router) => router,
                Err(e) => {
                    // Never fall back silently to a fake backend.
                    eprintln!(
                        "[orion-mcp-host] Fatal: native Windows UIA backend failed to initialize: {e}. Use --mock for an explicit mock server."
                    );
                    std::process::exit(1);
                }
            }
        }
        #[cfg(not(windows))]
        {
            eprintln!("[orion-mcp-host] Fatal: native backend is Windows-only. Use --mock.");
            std::process::exit(1);
        }
    };

    run_stdio_server(Arc::new(router)).await?;
    Ok(())
}
