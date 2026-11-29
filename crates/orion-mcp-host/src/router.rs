use serde::de::DeserializeOwned;
use serde::{Deserialize, Serialize};
use serde_json::json;
use std::sync::Arc;

use orion_os_actions::{
    ActionError, ActionOutcome, ActionResult, ActionSafetyPolicy, ApprovalProvider,
    DenyAllApprovals, ElementTarget, MockOsActionBackend, OsAction, OsActionExecutor, WindowTarget,
};
use orion_os_uia::{MockUiAutomationBackend, UiAutomationBackend};

use crate::error::{McpError, Result};

/// Maximum characters for `value`.
pub const MAX_VALUE_CHARS: usize = 4096;
/// Maximum characters for `title`, `query`, `automation_id`, `name`, `window`.
pub const MAX_TEXT_ARG_CHARS: usize = 256;
/// Maximum keys per chord and characters per key.
pub const MAX_KEYS: usize = orion_os_actions::keys::MAX_CHORD_KEYS;
pub const MAX_KEY_CHARS: usize = orion_os_actions::keys::MAX_KEY_NAME_LEN;

/// Structured output from `ComputerUseRouter::dispatch`.
///
/// There is deliberately no confirmation token here: dangerous actions are approved by a
/// human through the router's `ApprovalProvider`, never by the MCP client.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct DispatchResult {
    pub success: bool,
    pub message: String,
    #[serde(default)]
    pub outcome: Option<ActionOutcome>,
    #[serde(default)]
    pub data: Option<serde_json::Value>,
}

impl DispatchResult {
    pub fn ok(message: impl Into<String>, data: Option<serde_json::Value>) -> Self {
        Self {
            success: true,
            message: message.into(),
            outcome: Some(ActionOutcome::Executed),
            data,
        }
    }

    /// Tool-level error (reported to the client as `isError: true`, not as a JSON-RPC error).
    pub fn error(message: impl Into<String>, outcome: ActionOutcome) -> Self {
        Self {
            success: false,
            message: message.into(),
            outcome: Some(outcome),
            data: None,
        }
    }

    pub fn from_action_result(res: ActionResult) -> Self {
        let success = matches!(
            res.outcome,
            ActionOutcome::Executed | ActionOutcome::SimulatedDryRun
        );
        Self {
            success,
            message: res.details,
            outcome: Some(res.outcome),
            data: Some(json!({
                "action_type": res.action_type,
                "summary": res.summary,
            })),
        }
    }

    /// Converts into a standard MCP Tool Call JSON representation.
    pub fn to_mcp_result(&self) -> serde_json::Value {
        json!({
            "content": [
                {
                    "type": "text",
                    "text": self.message
                }
            ],
            "isError": !self.success,
            "outcome": self.outcome,
            "data": self.data
        })
    }
}

fn check_len(field: &str, value: &str, max: usize) -> Result<()> {
    if value.chars().count() > max {
        return Err(McpError::InvalidParams(format!(
            "'{field}' exceeds {max} characters"
        )));
    }
    Ok(())
}

fn check_opt_len(field: &str, value: &Option<String>, max: usize) -> Result<()> {
    value
        .as_deref()
        .map_or(Ok(()), |v| check_len(field, v, max))
}

fn parse_args<T: DeserializeOwned>(tool: &str, args: serde_json::Value) -> Result<T> {
    serde_json::from_value(args)
        .map_err(|e| McpError::InvalidParams(format!("{tool}: invalid arguments: {e}")))
}

#[derive(Debug, Deserialize)]
#[serde(deny_unknown_fields)]
struct ListWindowsArgs {}

#[derive(Debug, Deserialize)]
#[serde(deny_unknown_fields)]
struct InspectArgs {
    max_depth: Option<u64>,
    max_nodes: Option<u64>,
}

#[derive(Debug, Deserialize)]
#[serde(deny_unknown_fields)]
struct FindArgs {
    query: String,
    control_type: Option<String>,
    hwnd: Option<u64>,
}

#[derive(Debug, Deserialize)]
#[serde(deny_unknown_fields)]
struct FocusArgs {
    hwnd: Option<u64>,
    title: Option<String>,
    title_contains: Option<String>,
}

#[derive(Debug, Deserialize)]
#[serde(deny_unknown_fields)]
struct InvokeArgs {
    automation_id: Option<String>,
    name: Option<String>,
    window: String,
}

#[derive(Debug, Deserialize)]
#[serde(deny_unknown_fields)]
struct SetValueArgs {
    automation_id: Option<String>,
    name: Option<String>,
    value: String,
    window: String,
}

#[derive(Debug, Deserialize)]
#[serde(deny_unknown_fields)]
struct HotkeyArgs {
    keys: Vec<String>,
}

fn element_target(
    tool: &str,
    automation_id: Option<String>,
    name: Option<String>,
) -> Result<ElementTarget> {
    check_opt_len("automation_id", &automation_id, MAX_TEXT_ARG_CHARS)?;
    check_opt_len("name", &name, MAX_TEXT_ARG_CHARS)?;
    match (automation_id, name) {
        (Some(id), None) => Ok(ElementTarget::AutomationId(id)),
        (None, Some(name)) => Ok(ElementTarget::Name(name)),
        (Some(id), Some(name)) => Ok(ElementTarget::Selector {
            automation_id: Some(id),
            name: Some(name),
            control_type: None,
        }),
        (None, None) => Err(McpError::InvalidParams(format!(
            "{tool} requires 'automation_id' or 'name'"
        ))),
    }
}

/// In-process Computer-Use Router connecting UIA inspection and OS action execution.
pub struct ComputerUseRouter {
    uia_backend: Arc<dyn UiAutomationBackend>,
    executor: Arc<OsActionExecutor>,
    approvals: Arc<dyn ApprovalProvider>,
}

impl ComputerUseRouter {
    /// New router. Dangerous actions are denied unless a human `ApprovalProvider` is set.
    pub fn new(uia_backend: Arc<dyn UiAutomationBackend>, executor: Arc<OsActionExecutor>) -> Self {
        Self {
            uia_backend,
            executor,
            approvals: Arc::new(DenyAllApprovals),
        }
    }

    /// Inject the out-of-band human approval channel (HUD / voice).
    pub fn with_approval_provider(mut self, approvals: Arc<dyn ApprovalProvider>) -> Self {
        self.approvals = approvals;
        self
    }

    /// Construct a Mock router with default policies (DryRun = true) for headless testing.
    pub fn mock() -> (Self, Arc<MockUiAutomationBackend>, Arc<MockOsActionBackend>) {
        Self::mock_with_policy(ActionSafetyPolicy::default())
    }

    /// Construct a Mock router with a custom safety policy.
    pub fn mock_with_policy(
        policy: ActionSafetyPolicy,
    ) -> (Self, Arc<MockUiAutomationBackend>, Arc<MockOsActionBackend>) {
        let mock_uia = Arc::new(MockUiAutomationBackend::new());
        let (executor, mock_act) = OsActionExecutor::mock_with_policy(policy);
        let router = Self::new(mock_uia.clone(), Arc::new(executor));
        (router, mock_uia, mock_act)
    }

    /// Native Windows router: one UIA STA worker shared by read tools and actions.
    #[cfg(windows)]
    pub fn native(policy: ActionSafetyPolicy) -> Result<Self> {
        let sta = orion_os_uia::StaUiAutomationBackend::new()?;
        let executor = Arc::new(OsActionExecutor::native_with_uia(policy, sta.clone()));
        Ok(Self::new(Arc::new(sta), executor))
    }

    pub fn uia_backend(&self) -> &Arc<dyn UiAutomationBackend> {
        &self.uia_backend
    }

    pub fn executor(&self) -> &Arc<OsActionExecutor> {
        &self.executor
    }

    /// Dispatch tool calls (blocking: run it off async executors and off the UI thread).
    pub fn dispatch(&self, name: &str, args: serde_json::Value) -> Result<DispatchResult> {
        let res = match name {
            "os_list_windows" => self.handle_list_windows(args),
            "os_inspect_ui_tree" => self.handle_inspect_ui_tree(args),
            "os_find_elements" => self.handle_find_elements(args),
            "os_focus_window" => self.handle_focus_window(args),
            "os_invoke_element" => self.handle_invoke_element(args),
            "os_set_element_value" => self.handle_set_element_value(args),
            "os_send_hotkey" => self.handle_send_hotkey(args),
            unknown => return Err(McpError::ToolNotFound(format!("Unknown tool: {}", unknown))),
        };
        // Policy / execution failures are tool results (`isError`), not protocol errors.
        match res {
            Err(McpError::Action(e)) => {
                let outcome = match e {
                    ActionError::PolicyBlocked { .. }
                    | ActionError::InvalidConfirmationToken { .. }
                    | ActionError::RateLimitExceeded { .. } => ActionOutcome::Blocked,
                    _ => ActionOutcome::Failed,
                };
                Ok(DispatchResult::error(e.to_string(), outcome))
            }
            Err(McpError::Uia(e)) => {
                Ok(DispatchResult::error(e.to_string(), ActionOutcome::Failed))
            }
            other => other,
        }
    }

    fn handle_list_windows(&self, args: serde_json::Value) -> Result<DispatchResult> {
        let _: ListWindowsArgs = parse_args("os_list_windows", args)?;
        self.executor
            .authorize_read("os_list_windows", None, false)?;
        let windows = self.uia_backend.list_top_level_windows()?;
        let msg = format!("Retrieved {} top-level windows", windows.len());
        let data = serde_json::to_value(&windows)?;
        Ok(DispatchResult::ok(msg, Some(data)))
    }

    fn handle_inspect_ui_tree(&self, args: serde_json::Value) -> Result<DispatchResult> {
        let a: InspectArgs = parse_args("os_inspect_ui_tree", args)?;
        let max_depth = match a.max_depth {
            None => orion_os_uia::DEFAULT_MAX_DEPTH,
            Some(d) if (1..=orion_os_uia::MAX_SAFE_DEPTH as u64).contains(&d) => d as usize,
            Some(d) => {
                return Err(McpError::InvalidParams(format!(
                    "max_depth {d} out of range 1..={}",
                    orion_os_uia::MAX_SAFE_DEPTH
                )));
            }
        };
        let max_nodes = match a.max_nodes {
            None => orion_os_uia::DEFAULT_MAX_NODES,
            Some(n) if (1..=orion_os_uia::MAX_SAFE_NODES as u64).contains(&n) => n as usize,
            Some(n) => {
                return Err(McpError::InvalidParams(format!(
                    "max_nodes {n} out of range 1..={}",
                    orion_os_uia::MAX_SAFE_NODES
                )));
            }
        };

        // Authorize the actual foreground window, then read exactly that window.
        let hwnd = self
            .executor
            .authorize_read("os_inspect_ui_tree", None, true)?;
        if hwnd == 0 {
            return Err(McpError::Action(ActionError::PolicyBlocked {
                reason: "os_inspect_ui_tree: no foreground window authorized".to_string(),
                requires_confirmation: false,
                pending_token_id: None,
            }));
        }
        let tree = self
            .uia_backend
            .inspect_window_tree(hwnd, max_depth, max_nodes)?;
        let msg = format!(
            "Inspected UI tree: {} nodes, max depth {}",
            tree.node_count(),
            tree.max_depth()
        );
        let data = serde_json::to_value(&tree)?;
        Ok(DispatchResult::ok(msg, Some(data)))
    }

    fn handle_find_elements(&self, args: serde_json::Value) -> Result<DispatchResult> {
        let a: FindArgs = parse_args("os_find_elements", args)?;
        check_len("query", &a.query, MAX_TEXT_ARG_CHARS)?;
        check_opt_len("control_type", &a.control_type, 64)?;
        if a.hwnd == Some(0) {
            return Err(McpError::InvalidParams("hwnd must be non-zero".into()));
        }
        if a.hwnd.is_some_and(|h| h > isize::MAX as u64) {
            return Err(McpError::InvalidParams("hwnd is out of range".into()));
        }

        let hwnd = self
            .executor
            .authorize_read("os_find_elements", a.hwnd, true)?;
        if hwnd == 0 {
            return Err(McpError::Action(ActionError::PolicyBlocked {
                reason: "os_find_elements: no target window authorized".to_string(),
                requires_confirmation: false,
                pending_token_id: None,
            }));
        }
        let elements =
            self.uia_backend
                .find_elements(&a.query, a.control_type.as_deref(), Some(hwnd))?;
        let msg = format!(
            "Found {} matching UI element(s) for query '{}'",
            elements.len(),
            a.query
        );
        let data = serde_json::to_value(&elements)?;
        Ok(DispatchResult::ok(msg, Some(data)))
    }

    fn run_action(&self, action: OsAction) -> Result<DispatchResult> {
        let result = self
            .executor
            .execute_with_approval(action, self.approvals.as_ref())?;
        Ok(DispatchResult::from_action_result(result))
    }

    fn handle_focus_window(&self, args: serde_json::Value) -> Result<DispatchResult> {
        let a: FocusArgs = parse_args("os_focus_window", args)?;
        check_opt_len("title", &a.title, MAX_TEXT_ARG_CHARS)?;
        check_opt_len("title_contains", &a.title_contains, MAX_TEXT_ARG_CHARS)?;
        let target = match (a.hwnd, a.title, a.title_contains) {
            (Some(h), None, None) if h != 0 && h <= isize::MAX as u64 => {
                WindowTarget::Hwnd(h as isize)
            }
            (None, Some(t), None) => WindowTarget::Title(t),
            (None, None, Some(sub)) => WindowTarget::TitleContains(sub),
            _ => {
                return Err(McpError::InvalidParams(
                    "os_focus_window requires exactly one of 'hwnd' (non-zero), 'title' or 'title_contains'"
                        .to_string(),
                ));
            }
        };
        self.run_action(OsAction::FocusWindow { target })
    }

    fn handle_invoke_element(&self, args: serde_json::Value) -> Result<DispatchResult> {
        let a: InvokeArgs = parse_args("os_invoke_element", args)?;
        check_len("window", &a.window, MAX_TEXT_ARG_CHARS)?;
        let target = element_target("os_invoke_element", a.automation_id, a.name)?;
        self.run_action(OsAction::InvokeElement {
            target,
            window: Some(WindowTarget::Title(a.window)),
        })
    }

    fn handle_set_element_value(&self, args: serde_json::Value) -> Result<DispatchResult> {
        let a: SetValueArgs = parse_args("os_set_element_value", args)?;
        check_len("value", &a.value, MAX_VALUE_CHARS)?;
        check_len("window", &a.window, MAX_TEXT_ARG_CHARS)?;
        let target = element_target("os_set_element_value", a.automation_id, a.name)?;
        // `is_password` is not accepted from the client: IsPassword is read from UIA.
        self.run_action(OsAction::SetElementValue {
            target,
            value: a.value,
            is_password: false,
            window: Some(WindowTarget::Title(a.window)),
        })
    }

    fn handle_send_hotkey(&self, args: serde_json::Value) -> Result<DispatchResult> {
        let a: HotkeyArgs = parse_args("os_send_hotkey", args)?;
        if a.keys.is_empty() {
            return Err(McpError::InvalidParams(
                "os_send_hotkey 'keys' array must not be empty".to_string(),
            ));
        }
        if a.keys.len() > MAX_KEYS {
            return Err(McpError::InvalidParams(format!(
                "os_send_hotkey accepts at most {MAX_KEYS} keys"
            )));
        }
        for k in &a.keys {
            check_len("keys[]", k, MAX_KEY_CHARS)?;
        }
        self.run_action(OsAction::SendHotkey { keys: a.keys })
    }
}
