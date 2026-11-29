use serde_json::json;
use std::sync::Arc;
use tokio::io::{AsyncBufRead, AsyncBufReadExt, AsyncReadExt, AsyncWrite, AsyncWriteExt};
use tracing::{debug, error};

use crate::error::{McpError, Result};
use crate::jsonrpc::{
    INTERNAL_ERROR, INVALID_PARAMS, INVALID_REQUEST, JsonRpcRequest, JsonRpcResponse,
    METHOD_NOT_FOUND, PARSE_ERROR,
};
use crate::registry::get_mcp_tools_registry;
use crate::router::ComputerUseRouter;

pub const MCP_PROTOCOL_VERSION: &str = "2024-11-05";
pub const SERVER_NAME: &str = "orion-mcp-host";
pub const SERVER_VERSION: &str = "0.1.0";
/// Maximum size of one JSON-RPC line read from stdin (1 MiB).
pub const MAX_LINE_BYTES: usize = 1024 * 1024;

/// Goose-inspired MCP Server handling JSON-RPC 2.0 messages over asynchronous streams.
pub struct McpServer {
    router: Arc<ComputerUseRouter>,
}

impl McpServer {
    pub fn new(router: Arc<ComputerUseRouter>) -> Self {
        Self { router }
    }

    /// Process a single incoming raw JSON-RPC text line.
    /// Returns `Some(response_string)` for requests/errors, or `None` for notifications.
    pub async fn handle_line(&self, line: &str) -> Option<String> {
        let trimmed = line.trim();
        if trimmed.is_empty() {
            return None;
        }

        let parsed: serde_json::Value = match serde_json::from_str(trimmed) {
            Ok(val) => val,
            Err(e) => {
                let err_resp = JsonRpcResponse::error(
                    None,
                    PARSE_ERROR,
                    format!("JSON parse error: {}", e),
                    None,
                );
                return serde_json::to_string(&err_resp).ok();
            }
        };

        if !parsed.is_object() {
            let err_resp = JsonRpcResponse::error(
                None,
                INVALID_REQUEST,
                "JSON-RPC 2.0 request must be an object",
                None,
            );
            return serde_json::to_string(&err_resp).ok();
        }

        let id_opt = parsed
            .get("id")
            .and_then(|v| serde_json::from_value::<crate::jsonrpc::RpcId>(v.clone()).ok());

        let req: JsonRpcRequest = match serde_json::from_value(parsed) {
            Ok(r) => r,
            Err(e) => {
                let err_resp = JsonRpcResponse::error(
                    id_opt,
                    INVALID_REQUEST,
                    format!("Invalid JSON-RPC request envelope: {}", e),
                    None,
                );
                return serde_json::to_string(&err_resp).ok();
            }
        };

        if req.jsonrpc != "2.0" {
            let err_resp = JsonRpcResponse::error(
                req.id,
                INVALID_REQUEST,
                format!(
                    "Unsupported JSON-RPC version '{}', expected '2.0'",
                    req.jsonrpc
                ),
                None,
            );
            return serde_json::to_string(&err_resp).ok();
        }

        let resp = self.dispatch_request(&req).await;
        if req.is_notification() {
            None
        } else {
            resp.and_then(|r| serde_json::to_string(&r).ok())
        }
    }

    async fn dispatch_request(&self, req: &JsonRpcRequest) -> Option<JsonRpcResponse> {
        match req.method.as_str() {
            "initialize" => Some(self.handle_initialize(req)),
            "notifications/initialized" | "initialized" => {
                debug!("Received client initialized notification");
                None
            }
            "ping" => Some(JsonRpcResponse::success(req.id.clone(), json!({}))),
            "tools/list" => Some(self.handle_tools_list(req)),
            "tools/call" => Some(self.handle_tools_call(req).await),
            unknown => Some(JsonRpcResponse::error(
                req.id.clone(),
                METHOD_NOT_FOUND,
                format!("Method '{}' not found", unknown),
                None,
            )),
        }
    }

    fn handle_initialize(&self, req: &JsonRpcRequest) -> JsonRpcResponse {
        let result = json!({
            "protocolVersion": MCP_PROTOCOL_VERSION,
            "capabilities": {
                "tools": {
                    "listChanged": false
                }
            },
            "serverInfo": {
                "name": SERVER_NAME,
                "version": SERVER_VERSION
            }
        });
        JsonRpcResponse::success(req.id.clone(), result)
    }

    fn handle_tools_list(&self, req: &JsonRpcRequest) -> JsonRpcResponse {
        let tools = get_mcp_tools_registry();
        let result = json!({
            "tools": tools
        });
        JsonRpcResponse::success(req.id.clone(), result)
    }

    async fn handle_tools_call(&self, req: &JsonRpcRequest) -> JsonRpcResponse {
        let params = match &req.params {
            Some(p) if p.is_object() => p,
            _ => {
                return JsonRpcResponse::error(
                    req.id.clone(),
                    INVALID_PARAMS,
                    "Missing or invalid 'params' object in tools/call",
                    None,
                );
            }
        };

        let tool_name = match params.get("name").and_then(|v| v.as_str()) {
            Some(n) => n.to_string(),
            None => {
                return JsonRpcResponse::error(
                    req.id.clone(),
                    INVALID_PARAMS,
                    "tools/call requires a string property 'name'",
                    None,
                );
            }
        };

        // MCP spec: "arguments" only (no undeclared aliases).
        let arguments = params
            .get("arguments")
            .cloned()
            .unwrap_or_else(|| json!({}));

        if !arguments.is_object() {
            return JsonRpcResponse::error(
                req.id.clone(),
                INVALID_PARAMS,
                "Tool 'arguments' must be a JSON object",
                None,
            );
        }

        // UIA / SendInput calls block: keep them off the async executor threads.
        let router = self.router.clone();
        let joined =
            tokio::task::spawn_blocking(move || router.dispatch(&tool_name, arguments)).await;
        let dispatched = match joined {
            Ok(r) => r,
            Err(e) => Err(McpError::Internal(format!("tool task failed: {e}"))),
        };

        match dispatched {
            Ok(dispatch_res) => {
                let mcp_res = dispatch_res.to_mcp_result();
                JsonRpcResponse::success(req.id.clone(), mcp_res)
            }
            Err(McpError::ToolNotFound(msg)) => {
                JsonRpcResponse::error(req.id.clone(), METHOD_NOT_FOUND, msg, None)
            }
            Err(McpError::InvalidParams(msg)) => {
                JsonRpcResponse::error(req.id.clone(), INVALID_PARAMS, msg, None)
            }
            Err(e) => {
                error!("Internal tool execution error: {}", e);
                JsonRpcResponse::error(
                    req.id.clone(),
                    INTERNAL_ERROR,
                    format!("Internal tool error: {}", e),
                    None,
                )
            }
        }
    }

    /// Run the server loop reading line-delimited JSON-RPC from an async reader and writing to an async writer.
    /// Lines longer than `MAX_LINE_BYTES` are rejected with `-32600` and discarded up to
    /// the next newline, so a huge line cannot exhaust memory.
    pub async fn serve<R, W>(&self, mut reader: R, mut writer: W) -> Result<()>
    where
        R: AsyncBufRead + Unpin,
        W: AsyncWrite + Unpin,
    {
        let mut buf: Vec<u8> = Vec::new();
        loop {
            buf.clear();
            let bytes_read = (&mut reader)
                .take(MAX_LINE_BYTES as u64 + 1)
                .read_until(b'\n', &mut buf)
                .await?;
            if bytes_read == 0 {
                // EOF reached
                break;
            }

            let response = if buf.len() > MAX_LINE_BYTES {
                if !buf.ends_with(b"\n") {
                    discard_until_newline(&mut reader).await?;
                }
                let err = JsonRpcResponse::error(
                    None,
                    INVALID_REQUEST,
                    format!("Request line exceeds {MAX_LINE_BYTES} bytes"),
                    None,
                );
                serde_json::to_string(&err).ok()
            } else {
                match std::str::from_utf8(&buf) {
                    Ok(line) => self.handle_line(line).await,
                    Err(e) => serde_json::to_string(&JsonRpcResponse::error(
                        None,
                        PARSE_ERROR,
                        format!("Request is not valid UTF-8: {e}"),
                        None,
                    ))
                    .ok(),
                }
            };

            if let Some(resp_str) = response {
                writer.write_all(resp_str.as_bytes()).await?;
                writer.write_all(b"\n").await?;
                writer.flush().await?;
            }
        }
        Ok(())
    }
}

async fn discard_until_newline<R: AsyncBufRead + Unpin>(reader: &mut R) -> Result<()> {
    let mut sink = Vec::new();
    loop {
        sink.clear();
        let n = (&mut *reader)
            .take(64 * 1024)
            .read_until(b'\n', &mut sink)
            .await?;
        if n == 0 || sink.ends_with(b"\n") {
            return Ok(());
        }
    }
}

/// Serve JSON-RPC 2.0 loop reading from `AsyncBufRead` and writing to `AsyncWrite`.
/// Abstracted over `tokio::io` traits so tests can run cleanly in-memory without blocking stdin/stdout!
pub async fn serve_stdio<R, W>(router: Arc<ComputerUseRouter>, reader: R, writer: W) -> Result<()>
where
    R: AsyncBufRead + Unpin,
    W: AsyncWrite + Unpin,
{
    let server = McpServer::new(router);
    server.serve(reader, writer).await
}

/// Run the MCP server over standard input and standard output.
/// Standard input is read line-by-line, standard output receives line-delimited JSON-RPC 2.0 messages.
/// All diagnostic messages and errors are written to stderr, never stdout.
pub async fn run_stdio_server(router: Arc<ComputerUseRouter>) -> Result<()> {
    eprintln!(
        "[{}] Starting MCP stdio server (v{})...",
        SERVER_NAME, SERVER_VERSION
    );
    let stdin = tokio::io::BufReader::new(tokio::io::stdin());
    let stdout = tokio::io::stdout();
    let res = serve_stdio(router, stdin, stdout).await;
    if let Err(ref e) = res {
        eprintln!("[{}] Server error: {}", SERVER_NAME, e);
    } else {
        eprintln!("[{}] Server terminated gracefully.", SERVER_NAME);
    }
    res
}
