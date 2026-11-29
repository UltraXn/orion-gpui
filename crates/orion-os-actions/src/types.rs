use chrono::{DateTime, Utc};
use orion_os_uia::WindowIdentity;
use serde::{Deserialize, Serialize};

/// Target window identifier.
#[derive(Debug, Clone, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[serde(tag = "type", content = "value", rename_all = "snake_case")]
pub enum WindowTarget {
    Hwnd(isize),
    Title(String),
    TitleContains(String),
}

impl std::fmt::Display for WindowTarget {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        match self {
            Self::Hwnd(h) => write!(f, "hwnd(0x{:X})", h),
            Self::Title(t) => write!(f, "title(\"{}\")", t),
            Self::TitleContains(sub) => write!(f, "title_contains(\"{}\")", sub),
        }
    }
}

/// Target UI element locator.
#[derive(Debug, Clone, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[serde(tag = "type", content = "value", rename_all = "snake_case")]
pub enum ElementTarget {
    AutomationId(String),
    Name(String),
    Selector {
        automation_id: Option<String>,
        name: Option<String>,
        control_type: Option<String>,
    },
}

impl std::fmt::Display for ElementTarget {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        match self {
            Self::AutomationId(id) => write!(f, "automation_id(\"{}\")", id),
            Self::Name(name) => write!(f, "name(\"{}\")", name),
            Self::Selector {
                automation_id,
                name,
                control_type,
            } => {
                write!(
                    f,
                    "selector(id={:?}, name={:?}, type={:?})",
                    automation_id, name, control_type
                )
            }
        }
    }
}

/// Mouse button for coordinate-based click actions.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Serialize, Deserialize, Default)]
#[serde(rename_all = "snake_case")]
pub enum MouseButton {
    #[default]
    Left,
    Right,
    Middle,
    DoubleLeft,
}

impl std::fmt::Display for MouseButton {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        match self {
            Self::Left => write!(f, "left"),
            Self::Right => write!(f, "right"),
            Self::Middle => write!(f, "middle"),
            Self::DoubleLeft => write!(f, "double_left"),
        }
    }
}

/// OS manipulation action requested by voice, MCP, or autonomous planner.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(tag = "action", rename_all = "snake_case")]
pub enum OsAction {
    FocusWindow {
        target: WindowTarget,
    },
    InvokeElement {
        target: ElementTarget,
        window: Option<WindowTarget>,
    },
    ToggleElement {
        target: ElementTarget,
        window: Option<WindowTarget>,
    },
    SetElementValue {
        target: ElementTarget,
        value: String,
        #[serde(default)]
        is_password: bool,
        window: Option<WindowTarget>,
    },
    SendHotkey {
        keys: Vec<String>,
    },
    TypeText {
        text: String,
        window: Option<WindowTarget>,
    },
    ClickCoordinates {
        x: f64,
        y: f64,
        #[serde(default)]
        button: MouseButton,
        window: Option<WindowTarget>,
    },
}

impl Eq for OsAction {}

impl OsAction {
    pub fn action_type(&self) -> &'static str {
        match self {
            Self::FocusWindow { .. } => "focus_window",
            Self::InvokeElement { .. } => "invoke_element",
            Self::ToggleElement { .. } => "toggle_element",
            Self::SetElementValue { .. } => "set_element_value",
            Self::SendHotkey { .. } => "send_hotkey",
            Self::TypeText { .. } => "type_text",
            Self::ClickCoordinates { .. } => "click_coordinates",
        }
    }

    pub fn target_summary(&self) -> String {
        match self {
            Self::FocusWindow { target } => format!("Window: {}", target),
            Self::InvokeElement { target, window } => {
                if let Some(w) = window {
                    format!("Element (Invoke): {} in Window: {}", target, w)
                } else {
                    format!("Element (Invoke): {}", target)
                }
            }
            Self::ToggleElement { target, window } => {
                if let Some(w) = window {
                    format!("Element (Toggle): {} in Window: {}", target, w)
                } else {
                    format!("Element (Toggle): {}", target)
                }
            }
            Self::SetElementValue {
                target,
                is_password,
                window,
                ..
            } => {
                let pwd_badge = if *is_password {
                    " [PASSWORD FIELD]"
                } else {
                    ""
                };
                if let Some(w) = window {
                    format!("Element: {}{} in Window: {}", target, pwd_badge, w)
                } else {
                    format!("Element: {}{}", target, pwd_badge)
                }
            }
            Self::SendHotkey { keys } => format!("Hotkey: [{}]", keys.join("+")),
            Self::TypeText { text, window } => {
                // Never echo typed text: it may be a secret. Only its length is recorded.
                let len = text.chars().count();
                if let Some(w) = window {
                    format!("Type: <{len} chars> in Window: {w}")
                } else {
                    format!("Type: <{len} chars>")
                }
            }
            Self::ClickCoordinates {
                x,
                y,
                button,
                window,
            } => {
                if let Some(w) = window {
                    format!("Click: {} at ({:.1}, {:.1}) in Window: {}", button, x, y, w)
                } else {
                    format!(
                        "Click: {} at ({:.1}, {:.1}) [last-resort fallback]",
                        button, x, y
                    )
                }
            }
        }
    }
}

/// Format a human-readable identity string for a window (HWND, title, process).
pub fn format_window_identity(w: &WindowIdentity) -> String {
    let mut parts = Vec::new();
    if w.hwnd != 0 {
        parts.push(format!("0x{:X}", w.hwnd));
    }
    if !w.title.is_empty() {
        parts.push(format!("'{}'", w.title));
    }
    if !w.process_name.is_empty() {
        parts.push(format!("({})", w.process_name));
    }
    if parts.is_empty() {
        "unknown".to_string()
    } else {
        parts.join(" ")
    }
}

/// Returns a human-facing target summary enriched with the resolved target window identity
/// for global or contextual actions (e.g. SendHotkey, TypeText, ClickCoordinates).
pub fn action_target_summary(
    action: &OsAction,
    resolved_window: Option<&WindowIdentity>,
) -> String {
    let base = action.target_summary();
    let Some(w) = resolved_window else {
        return base;
    };
    match action {
        OsAction::SendHotkey { .. } => {
            format!("{base} in Window {}", format_window_identity(w))
        }
        OsAction::TypeText { window: None, .. } => {
            format!("{base} in Window {}", format_window_identity(w))
        }
        OsAction::ClickCoordinates { window: None, .. } => {
            format!("{base} in Window {}", format_window_identity(w))
        }
        _ => base,
    }
}

/// Simulated plan description returned in DryRun mode.
/// Produced by the same `assess` routine as `evaluate`, so preview and enforcement agree.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct ActionPlan {
    pub action_type: String,
    pub summary: String,
    pub target_description: String,
    pub is_dangerous: bool,
    pub requires_confirmation: bool,
    /// The policy would block the action outright (no confirmation path).
    #[serde(default)]
    pub blocked: bool,
    pub safety_reason: Option<String>,
}

/// Security facts resolved by the backend *before* the policy is evaluated.
/// The policy never trusts caller-supplied flags alone (e.g. `is_password`).
#[derive(Debug, Clone, PartialEq, Eq, Default)]
pub struct ResolvedTarget {
    /// Top-level window the action affects (target window, foreground window for
    /// keyboard input, or the window under the cursor for clicks).
    pub window: Option<orion_os_uia::WindowIdentity>,
    /// Owner windows of `window` along the `GW_OWNER` chain (if any).
    /// Checked so owned dialogs inherit title/class/process denylists from their owner.
    pub owner_windows: Vec<orion_os_uia::WindowIdentity>,
    /// `IsPassword` of the element the action writes to / types into / clicks on.
    /// `None` = not probed (treated as a password field where it matters: fail-closed).
    pub element_is_password: Option<bool>,
    /// Set when resolving the security facts failed; the policy then blocks.
    pub probe_error: Option<String>,
}

/// Result outcome status of an attempted OS action.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum ActionOutcome {
    Executed,
    SimulatedDryRun,
    Blocked,
    RequiresConfirmation,
    Failed,
}

impl std::fmt::Display for ActionOutcome {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        match self {
            Self::Executed => write!(f, "EXECUTED"),
            Self::SimulatedDryRun => write!(f, "SIMULATED_DRY_RUN"),
            Self::Blocked => write!(f, "BLOCKED"),
            Self::RequiresConfirmation => write!(f, "REQUIRES_CONFIRMATION"),
            Self::Failed => write!(f, "FAILED"),
        }
    }
}

/// Complete result of an OS action invocation.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct ActionResult {
    pub outcome: ActionOutcome,
    pub action_type: String,
    pub summary: String,
    pub details: String,
    pub confirmation_token: Option<String>,
    pub timestamp: DateTime<Utc>,
}

impl ActionResult {
    pub fn new(
        outcome: ActionOutcome,
        action_type: impl Into<String>,
        summary: impl Into<String>,
        details: impl Into<String>,
        confirmation_token: Option<String>,
    ) -> Self {
        Self {
            outcome,
            action_type: action_type.into(),
            summary: summary.into(),
            details: details.into(),
            confirmation_token,
            timestamp: Utc::now(),
        }
    }

    /// Convert to unified protocol OsActionResult for wire communication / MCP host.
    pub fn to_protocol_result(&self) -> orion_protocol::os::OsActionResult {
        match self.outcome {
            ActionOutcome::Executed => {
                orion_protocol::os::OsActionResult::ok(self.details.clone(), None)
            }
            ActionOutcome::SimulatedDryRun => {
                orion_protocol::os::OsActionResult::ok(format!("[DRY RUN] {}", self.details), None)
            }
            ActionOutcome::RequiresConfirmation => {
                let token = self.confirmation_token.clone().unwrap_or_default();
                orion_protocol::os::OsActionResult::confirmation_required(
                    token,
                    self.details.clone(),
                )
            }
            ActionOutcome::Blocked | ActionOutcome::Failed => {
                orion_protocol::os::OsActionResult::err(self.details.clone())
            }
        }
    }
}

impl From<&ActionResult> for orion_protocol::os::OsActionResult {
    fn from(res: &ActionResult) -> Self {
        res.to_protocol_result()
    }
}

impl TryFrom<orion_protocol::os::OsActionRequest> for OsAction {
    type Error = crate::error::ActionError;

    fn try_from(req: orion_protocol::os::OsActionRequest) -> Result<Self, Self::Error> {
        match req {
            orion_protocol::os::OsActionRequest::FocusWindow { hwnd, title } => {
                let target = if let Some(h) = hwnd {
                    WindowTarget::Hwnd(h as isize)
                } else if let Some(t) = title {
                    WindowTarget::Title(t)
                } else {
                    return Err(crate::error::ActionError::BackendError {
                        message: "FocusWindow request must specify either hwnd or title".to_string(),
                    });
                };
                Ok(OsAction::FocusWindow { target })
            }
            orion_protocol::os::OsActionRequest::InvokeElement {
                automation_id_or_name,
                window,
            } => {
                let target = ElementTarget::AutomationId(automation_id_or_name);
                let win = window.map(WindowTarget::Title);
                Ok(OsAction::InvokeElement { target, window: win })
            }
            orion_protocol::os::OsActionRequest::SetElementValue {
                automation_id_or_name,
                value,
            } => {
                let target = ElementTarget::AutomationId(automation_id_or_name);
                Ok(OsAction::SetElementValue {
                    target,
                    value,
                    is_password: false,
                    window: None,
                })
            }
            orion_protocol::os::OsActionRequest::SendHotkey { keys } => {
                Ok(OsAction::SendHotkey { keys })
            }
            orion_protocol::os::OsActionRequest::ListWindows
            | orion_protocol::os::OsActionRequest::InspectUiTree { .. } => {
                Err(crate::error::ActionError::BackendError {
                    message: "Query actions (ListWindows/InspectUiTree) are inspected via UIA reader, not executed via OsAction".to_string(),
                })
            }
        }
    }
}
