use serde::{Deserialize, Serialize};
use std::time::Duration;

use crate::error::Result;
use orion_protocol::{UiElementNode, UiRect, WindowInfo};

/// Default and maximum safe limits for tree inspection.
pub const DEFAULT_MAX_DEPTH: usize = 4;
pub const MAX_SAFE_DEPTH: usize = 6;
pub const DEFAULT_MAX_NODES: usize = 100;
pub const MAX_SAFE_NODES: usize = 250;
pub const DEFAULT_TIMEOUT_MS: u64 = 3000;

/// Top-level desktop window information including explicit visibility status.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct UiaWindow {
    pub hwnd: u64,
    pub title: String,
    pub process_id: u32,
    pub class_name: String,
    pub is_visible: bool,
    pub is_foreground: bool,
    pub rect: Option<UiRect>,
}

impl UiaWindow {
    pub fn new(hwnd: u64, title: impl Into<String>) -> Self {
        Self {
            hwnd,
            title: title.into(),
            process_id: 0,
            class_name: String::new(),
            is_visible: true,
            is_foreground: false,
            rect: None,
        }
    }

    pub fn to_window_info(&self) -> WindowInfo {
        WindowInfo {
            hwnd: self.hwnd,
            title: self.title.clone(),
            process_id: self.process_id,
            class_name: self.class_name.clone(),
            is_foreground: self.is_foreground,
            rect: self.rect,
        }
    }
}

impl From<UiaWindow> for WindowInfo {
    fn from(w: UiaWindow) -> Self {
        w.to_window_info()
    }
}

impl From<WindowInfo> for UiaWindow {
    fn from(w: WindowInfo) -> Self {
        Self {
            hwnd: w.hwnd,
            title: w.title,
            process_id: w.process_id,
            class_name: w.class_name,
            is_visible: true,
            is_foreground: w.is_foreground,
            rect: w.rect,
        }
    }
}

/// Fixed placeholder that replaces the `name` of every `IsPassword` node.
pub const PASSWORD_FIELD_PLACEHOLDER: &str = "[PASSWORD FIELD]";

/// Rich UI Automation accessibility element node with focus and security redaction.
///
/// SECURITY: this type must never gain a value/text field (ValuePattern, TextPattern,
/// LegacyIAccessible.Value). Nodes with `is_password == true` only ever expose
/// `PASSWORD_FIELD_PLACEHOLDER` as their name.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize, Default)]
pub struct UiaNode {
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
    pub is_focused: bool,
    #[serde(default)]
    pub is_password: bool,
    #[serde(default)]
    pub supported_patterns: Vec<String>,
    #[serde(default)]
    pub children: Vec<UiaNode>,
}

impl UiaNode {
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
            is_focused: false,
            is_password: false,
            supported_patterns: Vec::new(),
            children: Vec::new(),
        }
    }

    /// Redacts the name of this node and of every descendant marked `is_password`.
    /// No heuristics: any password node is always replaced by the fixed placeholder.
    pub fn sanitize_passwords(&mut self) {
        if self.is_password {
            self.name = PASSWORD_FIELD_PLACEHOLDER.to_string();
        }
        for child in &mut self.children {
            child.sanitize_passwords();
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

    /// In-place bounding truncation to enforce `max_depth` and `max_nodes`.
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

    /// Convert to orion-protocol `UiElementNode`.
    pub fn to_protocol_node(&self) -> UiElementNode {
        UiElementNode {
            automation_id: self.automation_id.clone(),
            name: self.name.clone(),
            control_type: self.control_type.clone(),
            bounding_rect: self.bounding_rect,
            is_enabled: self.is_enabled,
            is_password: self.is_password,
            supported_patterns: self.supported_patterns.clone(),
            children: self.children.iter().map(Self::to_protocol_node).collect(),
        }
    }
}

impl From<UiaNode> for UiElementNode {
    fn from(node: UiaNode) -> Self {
        node.to_protocol_node()
    }
}

impl From<UiElementNode> for UiaNode {
    fn from(node: UiElementNode) -> Self {
        Self {
            automation_id: node.automation_id,
            name: node.name,
            control_type: node.control_type,
            bounding_rect: node.bounding_rect,
            is_enabled: node.is_enabled,
            is_focused: false,
            is_password: node.is_password,
            supported_patterns: node.supported_patterns,
            children: node.children.into_iter().map(Into::into).collect(),
        }
    }
}

/// Identity of a top-level window resolved through Win32 only (no COM).
/// Consumed by the fail-closed action policy (title, class and process denylists).
#[derive(Debug, Clone, PartialEq, Eq, Default, Serialize, Deserialize)]
pub struct WindowIdentity {
    pub hwnd: u64,
    pub title: String,
    pub class_name: String,
    pub process_id: u32,
    /// Executable file name (e.g. `Taskmgr.exe`). Empty when it cannot be read.
    pub process_name: String,
}

/// Exact-match UI Automation element locator used by the STA actuator.
#[derive(Debug, Clone, PartialEq, Eq, Default)]
pub struct ElementSelector {
    pub automation_id: Option<String>,
    pub name: Option<String>,
    pub control_type: Option<String>,
}

impl ElementSelector {
    pub fn by_automation_id(id: impl Into<String>) -> Self {
        Self {
            automation_id: Some(id.into()),
            ..Self::default()
        }
    }

    pub fn by_name(name: impl Into<String>) -> Self {
        Self {
            name: Some(name.into()),
            ..Self::default()
        }
    }

    /// A selector without automation id and without name matches nothing useful.
    pub fn is_empty(&self) -> bool {
        self.automation_id
            .as_deref()
            .is_none_or(|s| s.trim().is_empty())
            && self.name.as_deref().is_none_or(|s| s.trim().is_empty())
    }
}

/// Security-relevant facts about one element (the focused one or the one under a point).
#[derive(Debug, Clone, PartialEq, Eq, Default)]
pub struct ElementProbe {
    pub is_password: bool,
    pub control_type: String,
}

/// Portable trait defining Windows UI Automation capabilities.
/// Can be implemented by real COM STA backends or deterministic mocks.
pub trait UiAutomationBackend: Send + Sync {
    /// Lists active and visible desktop top-level windows.
    fn list_top_level_windows(&self) -> Result<Vec<WindowInfo>>;

    /// Lists top-level windows with explicit visibility status.
    fn list_windows_detailed(&self) -> Result<Vec<UiaWindow>> {
        self.list_top_level_windows()
            .map(|wins| wins.into_iter().map(Into::into).collect())
    }

    /// Bounded walk of the foreground window's UI Automation tree.
    /// Traversal is strictly capped by `max_depth` (<= 6) and `max_nodes` (<= 250)
    /// with an internal timeout guard to prevent UI freezes on massive DOM trees.
    fn inspect_foreground_tree(&self, max_depth: usize, max_nodes: usize) -> Result<UiElementNode>;

    /// Bounded walk of a specific target window by HWND.
    fn inspect_window_tree(
        &self,
        hwnd: u64,
        max_depth: usize,
        max_nodes: usize,
    ) -> Result<UiElementNode> {
        self.inspect_window(hwnd, max_depth, max_nodes, None)
            .map(Into::into)
    }

    /// Detailed bounded walk of a specific window returning `UiaNode` with focus/visibility info.
    /// Default: `Unsupported`, so external implementers are not broken by this method.
    fn inspect_window(
        &self,
        hwnd: u64,
        max_depth: usize,
        max_nodes: usize,
        timeout: Option<Duration>,
    ) -> Result<UiaNode> {
        let _ = (hwnd, max_depth, max_nodes, timeout);
        Err(crate::error::UiaError::Unsupported(
            "inspect_window".to_string(),
        ))
    }

    /// Detailed bounded walk of the foreground window returning `UiaNode`.
    /// Default: `Unsupported`, so external implementers are not broken by this method.
    fn inspect_foreground(
        &self,
        max_depth: usize,
        max_nodes: usize,
        timeout: Option<Duration>,
    ) -> Result<UiaNode> {
        let _ = (max_depth, max_nodes, timeout);
        Err(crate::error::UiaError::Unsupported(
            "inspect_foreground".to_string(),
        ))
    }

    /// Structured semantic search for UI elements by name/id substring and optional control type.
    fn find_elements(
        &self,
        query: &str,
        control_type_filter: Option<&str>,
        window_hwnd_opt: Option<u64>,
    ) -> Result<Vec<UiElementNode>>;

    /// Structured search returning rich `UiaNode` elements.
    fn find_nodes(
        &self,
        query: &str,
        control_type_filter: Option<&str>,
        window_hwnd_opt: Option<u64>,
    ) -> Result<Vec<UiaNode>> {
        self.find_elements(query, control_type_filter, window_hwnd_opt)
            .map(|elems| elems.into_iter().map(Into::into).collect())
    }
}
