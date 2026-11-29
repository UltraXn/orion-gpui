pub mod error;
pub mod jsonrpc;
pub mod registry;
pub mod router;
pub mod server;

pub use error::{McpError, Result};
pub use jsonrpc::{
    INTERNAL_ERROR, INVALID_PARAMS, INVALID_REQUEST, JsonRpcError, JsonRpcRequest, JsonRpcResponse,
    METHOD_NOT_FOUND, PARSE_ERROR, RpcId,
};
pub use registry::{ToolDefinition, get_mcp_tools_registry};
pub use router::{ComputerUseRouter, DispatchResult};
pub use server::{
    MAX_LINE_BYTES, MCP_PROTOCOL_VERSION, McpServer, SERVER_NAME, SERVER_VERSION, run_stdio_server,
    serve_stdio,
};

// Convenient re-exports from downstream OS crates
pub use orion_os_actions::{
    ActionOutcome, ActionPlan, ActionResult, ActionSafetyPolicy, ApprovalDecision,
    ApprovalProvider, ApprovalRequest, DenyAllApprovals, ElementTarget, OsAction, OsActionExecutor,
    WindowIdentity, WindowTarget,
};
pub use orion_os_uia::{UiAutomationBackend, UiElementNode, UiRect, WindowInfo};

/// Parsed command-line arguments for `orion-mcp-host`.
#[derive(Debug, Clone, PartialEq, Eq, Default)]
pub struct McpHostArgs {
    pub mock: bool,
    pub allow_write_processes: Vec<String>,
    pub allow_write_processes_set: bool,
}

fn append_allow_write_processes(
    out: &mut McpHostArgs,
    raw: &str,
) -> std::result::Result<(), String> {
    let parsed = orion_config::parse_process_list(raw);
    if parsed.is_empty() {
        return Err("--allow-write-process value cannot be empty".to_string());
    }
    out.allow_write_processes_set = true;
    for item in parsed {
        if !out.allow_write_processes.contains(&item) {
            out.allow_write_processes.push(item);
        }
    }
    Ok(())
}

/// Parses `orion-mcp-host` CLI arguments without extra dependencies.
pub fn parse_mcp_host_args<I, S>(args: I) -> std::result::Result<McpHostArgs, String>
where
    I: IntoIterator<Item = S>,
    S: AsRef<str>,
{
    let mut out = McpHostArgs::default();
    let mut iter = args.into_iter();
    while let Some(arg) = iter.next() {
        let arg = arg.as_ref();
        if arg == "--mock" {
            out.mock = true;
        } else if arg == "--allow-write-process" {
            let Some(next) = iter.next() else {
                return Err("--allow-write-process requires a process name".to_string());
            };
            let val = next.as_ref();
            if val.starts_with("--") {
                return Err(format!(
                    "--allow-write-process requires a process name, got flag '{val}'"
                ));
            }
            append_allow_write_processes(&mut out, val)?;
        } else if let Some(val) = arg.strip_prefix("--allow-write-process=") {
            append_allow_write_processes(&mut out, val)?;
        } else {
            return Err(format!("Unknown argument: {arg}"));
        }
    }
    Ok(out)
}
