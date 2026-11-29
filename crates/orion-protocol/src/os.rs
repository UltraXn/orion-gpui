use serde::{Deserialize, Serialize};

/// 2D bounding rectangle in screen space for windows and UI elements.
#[derive(Debug, Clone, Copy, PartialEq, Serialize, Deserialize, Default)]
pub struct UiRect {
    pub x: f64,
    pub y: f64,
    pub width: f64,
    pub height: f64,
}

impl UiRect {
    pub fn new(x: f64, y: f64, width: f64, height: f64) -> Self {
        Self {
            x,
            y,
            width,
            height,
        }
    }

    pub fn area(&self) -> f64 {
        self.width * self.height
    }

    pub fn contains_point(&self, px: f64, py: f64) -> bool {
        px >= self.x && px <= (self.x + self.width) && py >= self.y && py <= (self.y + self.height)
    }
}

/// Metadata and bounding geometry for a top-level desktop window.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct WindowInfo {
    pub hwnd: u64,
    pub title: String,
    #[serde(default)]
    pub process_id: u32,
    #[serde(default)]
    pub class_name: String,
    #[serde(default)]
    pub is_foreground: bool,
    #[serde(default)]
    pub rect: Option<UiRect>,
}

impl WindowInfo {
    pub fn new(hwnd: u64, title: impl Into<String>) -> Self {
        Self {
            hwnd,
            title: title.into(),
            process_id: 0,
            class_name: String::new(),
            is_foreground: false,
            rect: None,
        }
    }
}

/// A node in the Windows UI Automation accessibility tree.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize, Default)]
pub struct UiElementNode {
    #[serde(default)]
    pub automation_id: String,
    #[serde(default)]
    pub name: String,
    #[serde(default)]
    pub control_type: String,
    #[serde(default)]
    pub bounding_rect: Option<UiRect>,
    #[serde(default)]
    pub is_enabled: bool,
    #[serde(default)]
    pub is_password: bool,
    #[serde(default)]
    pub supported_patterns: Vec<String>,
    #[serde(default)]
    pub children: Vec<UiElementNode>,
}

impl UiElementNode {
    pub fn new(
        automation_id: impl Into<String>,
        name: impl Into<String>,
        control_type: impl Into<String>,
    ) -> Self {
        Self {
            automation_id: automation_id.into(),
            name: name.into(),
            control_type: control_type.into(),
            bounding_rect: None,
            is_enabled: true,
            is_password: false,
            supported_patterns: Vec::new(),
            children: Vec::new(),
        }
    }

    /// Total count of nodes in this subtree (including self).
    pub fn node_count(&self) -> usize {
        1 + self.children.iter().map(Self::node_count).sum::<usize>()
    }

    /// Maximum depth of this subtree (self alone has depth 1).
    pub fn max_depth(&self) -> usize {
        1 + self.children.iter().map(Self::max_depth).max().unwrap_or(0)
    }

    /// Find an element by its automation_id.
    pub fn find_by_automation_id(&self, id: &str) -> Option<&UiElementNode> {
        if self.automation_id == id {
            return Some(self);
        }
        for child in &self.children {
            if let Some(found) = child.find_by_automation_id(id) {
                return Some(found);
            }
        }
        None
    }

    /// Find an element by its accessible name.
    pub fn find_by_name(&self, name: &str) -> Option<&UiElementNode> {
        if self.name.eq_ignore_ascii_case(name) {
            return Some(self);
        }
        for child in &self.children {
            if let Some(found) = child.find_by_name(name) {
                return Some(found);
            }
        }
        None
    }

    /// In-place bounding truncation to enforce `max_depth` and `max_nodes` limits.
    pub fn truncate_bounds(&mut self, max_depth: usize, max_nodes: usize) {
        let mut budget = max_nodes.saturating_sub(1);
        self.truncate_internal(1, max_depth, &mut budget);
    }

    fn truncate_internal(&mut self, current_depth: usize, max_depth: usize, budget: &mut usize) {
        if current_depth >= max_depth || *budget == 0 {
            self.children.clear();
            return;
        }

        let mut kept = Vec::new();
        for mut child in std::mem::take(&mut self.children) {
            if *budget == 0 {
                break;
            }
            *budget -= 1;
            child.truncate_internal(current_depth + 1, max_depth, budget);
            kept.push(child);
        }
        self.children = kept;
    }
}

/// Structured request for OS Automation actions (Microsoft UFO / Goose style).
///
/// `Debug` is implemented by hand so the text typed by `SetElementValue` never
/// reaches logs (Q1-05).
#[derive(Clone, PartialEq, Serialize, Deserialize)]
#[serde(tag = "action", rename_all = "snake_case")]
pub enum OsActionRequest {
    ListWindows,
    FocusWindow {
        #[serde(default)]
        hwnd: Option<u64>,
        #[serde(default)]
        title: Option<String>,
    },
    InspectUiTree {
        #[serde(default)]
        max_depth: Option<usize>,
        #[serde(default)]
        max_nodes: Option<usize>,
    },
    InvokeElement {
        automation_id_or_name: String,
        #[serde(default)]
        window: Option<String>,
    },
    SetElementValue {
        automation_id_or_name: String,
        value: String,
    },
    SendHotkey {
        keys: Vec<String>,
    },
}

impl std::fmt::Debug for OsActionRequest {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        match self {
            Self::ListWindows => f.write_str("ListWindows"),
            Self::FocusWindow { hwnd, title } => f
                .debug_struct("FocusWindow")
                .field("hwnd", hwnd)
                .field("title", title)
                .finish(),
            Self::InspectUiTree {
                max_depth,
                max_nodes,
            } => f
                .debug_struct("InspectUiTree")
                .field("max_depth", max_depth)
                .field("max_nodes", max_nodes)
                .finish(),
            Self::InvokeElement {
                automation_id_or_name,
                window,
            } => f
                .debug_struct("InvokeElement")
                .field("automation_id_or_name", automation_id_or_name)
                .field("window", window)
                .finish(),
            Self::SetElementValue {
                automation_id_or_name,
                value: _,
            } => f
                .debug_struct("SetElementValue")
                .field("automation_id_or_name", automation_id_or_name)
                .field("value", &"[REDACTED]")
                .finish(),
            Self::SendHotkey { keys } => f.debug_struct("SendHotkey").field("keys", keys).finish(),
        }
    }
}

/// Wrapped security token redacted in Debug and Display outputs.
#[derive(Clone, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[serde(transparent)]
pub struct RedactedToken(pub String);

impl std::fmt::Debug for RedactedToken {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.write_str("[REDACTED]")
    }
}

impl std::fmt::Display for RedactedToken {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.write_str("[REDACTED]")
    }
}

impl RedactedToken {
    pub fn new(secret: impl Into<String>) -> Self {
        Self(secret.into())
    }

    pub fn expose_secret(&self) -> &str {
        &self.0
    }
}

/// Structured outcome of an OS Action execution or guardrail gate.
#[derive(Clone, PartialEq, Serialize, Deserialize)]
pub struct OsActionResult {
    pub success: bool,
    #[serde(default)]
    pub message: String,
    #[serde(default)]
    pub requires_confirmation: bool,
    #[serde(default)]
    pub confirmation_token: Option<String>,
    #[serde(default)]
    pub data: Option<serde_json::Value>,
}

impl std::fmt::Debug for OsActionResult {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("OsActionResult")
            .field("success", &self.success)
            .field("message", &self.message)
            .field("requires_confirmation", &self.requires_confirmation)
            .field(
                "confirmation_token",
                &self.confirmation_token.as_ref().map(|_| "[REDACTED]"),
            )
            .field("data", &self.data)
            .finish()
    }
}

impl OsActionResult {
    pub fn ok(message: impl Into<String>, data: Option<serde_json::Value>) -> Self {
        Self {
            success: true,
            message: message.into(),
            requires_confirmation: false,
            confirmation_token: None,
            data,
        }
    }

    pub fn err(message: impl Into<String>) -> Self {
        Self {
            success: false,
            message: message.into(),
            requires_confirmation: false,
            confirmation_token: None,
            data: None,
        }
    }

    pub fn confirmation_required(token: impl Into<String>, message: impl Into<String>) -> Self {
        Self {
            success: false,
            message: message.into(),
            requires_confirmation: true,
            confirmation_token: Some(token.into()),
            data: None,
        }
    }
}
