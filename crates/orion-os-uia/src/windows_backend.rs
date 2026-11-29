use std::time::{Duration, Instant};
use uiautomation::types::{Handle, Point, UIProperty};
use uiautomation::variants::Value;
use uiautomation::{UIAutomation, UIElement, UITreeWalker};
use windows::Win32::UI::Accessibility::{IUIAutomation, IUIAutomation2};
use windows::core::Interface;

use crate::error::{Result, UiaError};
use crate::listing::{MAX_TOTAL_WINDOWS, MAX_VISIBLE_WINDOWS, cap_windows};
use crate::traits::{
    ElementProbe, ElementSelector, MAX_SAFE_DEPTH, MAX_SAFE_NODES, PASSWORD_FIELD_PLACEHOLDER,
    UiaNode, UiaWindow,
};
use crate::win32;
use orion_protocol::{UiElementNode, UiRect, WindowInfo};

/// Cross-process UIA connection/transaction timeout (ms). Bounds a single hung COM call.
pub const UIA_COM_TIMEOUT_MS: u32 = 2000;
/// Maximum depth and nodes visited when locating an element for an action.
const ACTUATOR_MAX_DEPTH: usize = 32;
const ACTUATOR_MAX_NODES: usize = 5000;

/// Windows UI Automation core worker executed inside the dedicated COM STA thread.
pub struct WindowsUiaWorker {
    uia: UIAutomation,
}

impl WindowsUiaWorker {
    /// Initializes UI Automation against the pre-initialized COM STA context and bounds
    /// cross-process calls with `IUIAutomation2` connection/transaction timeouts.
    pub fn new() -> Result<Self> {
        let uia = UIAutomation::new_direct()
            .map_err(|e| UiaError::ComInitFailed(format!("Failed to create UIAutomation: {e}")))?;
        let raw: &IUIAutomation = uia.as_ref();
        if let Ok(uia2) = raw.cast::<IUIAutomation2>() {
            // SAFETY: plain COM setters on a live interface owned by this STA thread.
            unsafe {
                let _ = uia2.SetConnectionTimeout(UIA_COM_TIMEOUT_MS);
                let _ = uia2.SetTransactionTimeout(UIA_COM_TIMEOUT_MS);
            }
        }
        Ok(Self { uia })
    }

    /// Enumerate top-level desktop windows with detailed visibility metadata (Win32 only).
    pub fn list_windows_detailed(&self) -> Result<Vec<UiaWindow>> {
        Ok(list_windows_win32())
    }

    /// Enumerate top-level visible desktop windows.
    pub fn list_top_level_windows(&self) -> Result<Vec<WindowInfo>> {
        let detailed = self.list_windows_detailed()?;
        Ok(detailed
            .into_iter()
            .filter(|w| w.is_visible)
            .map(|w| w.to_window_info())
            .collect())
    }

    fn element_for_hwnd_or_foreground(&self, hwnd: u64) -> Result<UIElement> {
        if hwnd != 0 {
            return self
                .uia
                .element_from_handle(Handle::from(win32::hwnd_from_u64(hwnd)))
                .map_err(|e| {
                    UiaError::ElementNotFound(format!("Window handle {hwnd} not found: {e}"))
                });
        }
        let fg = win32::foreground_window();
        if fg != 0 {
            self.uia
                .element_from_handle(Handle::from(win32::hwnd_from_u64(fg)))
                .or_else(|_| self.uia.get_focused_element())
        } else {
            self.uia.get_focused_element()
        }
        .map_err(|e| UiaError::ElementNotFound(format!("No foreground window/element found: {e}")))
    }

    /// Inspect a specific window accessibility tree by HWND with strict bounds.
    pub fn inspect_window(
        &self,
        hwnd: u64,
        max_depth: usize,
        max_nodes: usize,
        timeout: Duration,
    ) -> Result<UiaNode> {
        let target = self.element_for_hwnd_or_foreground(hwnd)?;
        let walker = self.walker()?;

        let bounded_depth = max_depth.clamp(1, MAX_SAFE_DEPTH);
        let bounded_nodes = max_nodes.clamp(1, MAX_SAFE_NODES);
        let deadline = Instant::now() + timeout;

        let mut visited = 0;
        let mut node = self.walk_uia_node(
            &walker,
            &target,
            1,
            bounded_depth,
            bounded_nodes,
            &mut visited,
            deadline,
        );

        node.truncate_bounds(bounded_depth, bounded_nodes);
        node.sanitize_passwords();
        Ok(node)
    }

    /// Inspect the foreground window accessibility tree with strict bounds.
    pub fn inspect_foreground(
        &self,
        max_depth: usize,
        max_nodes: usize,
        timeout: Duration,
    ) -> Result<UiaNode> {
        self.inspect_window(0, max_depth, max_nodes, timeout)
    }

    /// Inspect the foreground window accessibility tree returning protocol UiElementNode.
    pub fn inspect_foreground_tree(
        &self,
        max_depth: usize,
        max_nodes: usize,
        timeout: Duration,
    ) -> Result<UiElementNode> {
        let node = self.inspect_foreground(max_depth, max_nodes, timeout)?;
        Ok(node.into())
    }

    /// Structured search for elements matching query / control type within target window or foreground.
    pub fn find_nodes(
        &self,
        query: &str,
        control_type_filter: Option<&str>,
        window_hwnd_opt: Option<u64>,
        timeout: Duration,
    ) -> Result<Vec<UiaNode>> {
        let target = self.element_for_hwnd_or_foreground(window_hwnd_opt.unwrap_or(0))?;
        let walker = self.walker()?;

        let deadline = Instant::now() + timeout;
        let query_lower = query.trim().to_lowercase();
        let filter_lower = control_type_filter.map(|f| f.trim().to_lowercase());

        let mut results = Vec::new();
        let mut visited = 0;

        self.search_uia_node(
            &walker,
            &target,
            1,
            MAX_SAFE_DEPTH,
            MAX_SAFE_NODES * 2,
            &query_lower,
            filter_lower.as_deref(),
            &mut results,
            &mut visited,
            deadline,
        );

        Ok(results)
    }

    /// Structured search returning protocol elements.
    pub fn find_elements(
        &self,
        query: &str,
        control_type_filter: Option<&str>,
        window_hwnd_opt: Option<u64>,
        timeout: Duration,
    ) -> Result<Vec<UiElementNode>> {
        let nodes = self.find_nodes(query, control_type_filter, window_hwnd_opt, timeout)?;
        Ok(nodes.into_iter().map(Into::into).collect())
    }

    // ---- Actuator (all COM work stays on this STA thread) -------------------------------

    /// Reads `IsPassword` of the element located by `selector` inside window `hwnd`.
    /// Fail-closed: an unreadable property is reported as `true`.
    pub fn element_is_password(
        &self,
        hwnd: u64,
        selector: &ElementSelector,
        timeout: Duration,
    ) -> Result<bool> {
        let element = self.locate(hwnd, selector, timeout)?;
        Ok(element.is_password().unwrap_or(true))
    }

    /// Invokes the element (InvokePattern, falling back to TogglePattern).
    pub fn invoke_element(
        &self,
        hwnd: u64,
        selector: &ElementSelector,
        timeout: Duration,
    ) -> Result<String> {
        let element = self.locate(hwnd, selector, timeout)?;
        if let Ok(p) = element.get_pattern::<uiautomation::patterns::UIInvokePattern>() {
            p.invoke()
                .map_err(|e| UiaError::UiaAutomationError(format!("Invoke failed: {e}")))?;
            return Ok("Invoked element via InvokePattern".to_string());
        }
        if let Ok(p) = element.get_pattern::<uiautomation::patterns::UITogglePattern>() {
            p.toggle()
                .map_err(|e| UiaError::UiaAutomationError(format!("Toggle failed: {e}")))?;
            return Ok("Invoked element via TogglePattern".to_string());
        }
        Err(UiaError::UiaAutomationError(
            "InvokePattern / TogglePattern not supported by target element".to_string(),
        ))
    }

    /// Toggles the element via TogglePattern.
    pub fn toggle_element(
        &self,
        hwnd: u64,
        selector: &ElementSelector,
        timeout: Duration,
    ) -> Result<String> {
        let element = self.locate(hwnd, selector, timeout)?;
        let p = element
            .get_pattern::<uiautomation::patterns::UITogglePattern>()
            .map_err(|_| UiaError::UiaAutomationError("TogglePattern not supported".into()))?;
        p.toggle()
            .map_err(|e| UiaError::UiaAutomationError(format!("Toggle failed: {e}")))?;
        Ok("Toggled element via TogglePattern".to_string())
    }

    /// Sets the element value via ValuePattern. Refuses (fail-closed) when the target is
    /// an `IsPassword` field or when that property cannot be read.
    pub fn set_element_value(
        &self,
        hwnd: u64,
        selector: &ElementSelector,
        value: &str,
        timeout: Duration,
    ) -> Result<String> {
        let element = self.locate(hwnd, selector, timeout)?;
        if !matches!(element.is_password(), Ok(false)) {
            return Err(UiaError::PolicyRefused(
                "IsPassword target (or unreadable IsPassword)".to_string(),
            ));
        }
        let p = element
            .get_pattern::<uiautomation::patterns::UIValuePattern>()
            .map_err(|_| UiaError::UiaAutomationError("ValuePattern not supported".into()))?;
        p.set_value(value)
            .map_err(|e| UiaError::UiaAutomationError(format!("SetValue failed: {e}")))?;
        Ok("Set value via ValuePattern".to_string())
    }

    /// Security facts about the element with keyboard focus (fail-closed on errors).
    pub fn focused_element_probe(&self) -> Result<ElementProbe> {
        let element = self
            .uia
            .get_focused_element()
            .map_err(|e| UiaError::ElementNotFound(format!("No focused element: {e}")))?;
        Ok(probe(&element))
    }

    /// Security facts about the element under a physical screen point (fail-closed on errors).
    pub fn element_probe_at(&self, x: i32, y: i32) -> Result<ElementProbe> {
        let element = self
            .uia
            .element_from_point(Point::new(x, y))
            .map_err(|e| UiaError::ElementNotFound(format!("No element at ({x}, {y}): {e}")))?;
        Ok(probe(&element))
    }

    fn walker(&self) -> Result<UITreeWalker> {
        self.uia
            .create_tree_walker()
            .map_err(|e| UiaError::UiaAutomationError(format!("Failed to create tree walker: {e}")))
    }

    /// Bounded, deadline-guarded DFS for an exact selector match inside window `hwnd`.
    /// Actions always require an explicit window: searching from the desktop root is refused.
    fn locate(
        &self,
        hwnd: u64,
        selector: &ElementSelector,
        timeout: Duration,
    ) -> Result<UIElement> {
        if hwnd == 0 || !win32::is_window(hwnd) {
            return Err(UiaError::InvalidHandle(hwnd));
        }
        if selector.is_empty() {
            return Err(UiaError::ElementNotFound("Empty selector".to_string()));
        }
        let root = self
            .uia
            .element_from_handle(Handle::from(win32::hwnd_from_u64(hwnd)))
            .map_err(|e| UiaError::ElementNotFound(format!("Window handle {hwnd}: {e}")))?;
        let walker = self.walker()?;
        let deadline = Instant::now() + timeout;

        let mut stack: Vec<(UIElement, usize)> = vec![(root, 1)];
        let mut visited = 0usize;
        while let Some((elem, depth)) = stack.pop() {
            if Instant::now() >= deadline {
                return Err(UiaError::OperationTimeout(
                    "element search exceeded its deadline".to_string(),
                ));
            }
            visited += 1;
            if visited > ACTUATOR_MAX_NODES {
                break;
            }
            if selector_matches(&elem, selector) {
                return Ok(elem);
            }
            if depth < ACTUATOR_MAX_DEPTH {
                let mut children = Vec::new();
                let mut next = walker.get_first_child(&elem);
                while let Ok(child) = next {
                    next = walker.get_next_sibling(&child);
                    children.push(child);
                }
                // Reverse so the DFS visits children in document order.
                for child in children.into_iter().rev() {
                    stack.push((child, depth + 1));
                }
            }
        }
        Err(UiaError::ElementNotFound(format!("{selector:?}")))
    }

    #[allow(clippy::too_many_arguments)]
    fn walk_uia_node(
        &self,
        walker: &UITreeWalker,
        elem: &UIElement,
        current_depth: usize,
        max_depth: usize,
        max_nodes: usize,
        visited_count: &mut usize,
        deadline: Instant,
    ) -> UiaNode {
        *visited_count += 1;

        let automation_id = elem.get_automation_id().unwrap_or_default();
        // Fail-closed: if IsPassword cannot be read, treat the node as a password field.
        let is_password = elem.is_password().unwrap_or(true);
        let name = redacted_name(elem, is_password);

        let control_type = elem
            .get_control_type()
            .map(|c| format!("{:?}", c))
            .unwrap_or_else(|_| "Unknown".to_string());
        let bounding_rect = bounding_rect(elem);
        let is_enabled = elem.is_enabled().unwrap_or(true);
        let is_focused = has_focus(elem);
        let supported_patterns = extract_supported_patterns(elem);

        let mut children = Vec::new();

        if current_depth < max_depth && *visited_count < max_nodes && Instant::now() < deadline {
            let mut next_child = walker.get_first_child(elem);
            while let Ok(child) = next_child {
                if *visited_count >= max_nodes || Instant::now() >= deadline {
                    break;
                }
                let child_node = self.walk_uia_node(
                    walker,
                    &child,
                    current_depth + 1,
                    max_depth,
                    max_nodes,
                    visited_count,
                    deadline,
                );
                children.push(child_node);
                next_child = walker.get_next_sibling(&child);
            }
        }

        UiaNode {
            automation_id,
            name,
            control_type,
            bounding_rect,
            is_enabled,
            is_focused,
            is_password,
            supported_patterns,
            children,
        }
    }

    #[allow(clippy::too_many_arguments)]
    fn search_uia_node(
        &self,
        walker: &UITreeWalker,
        elem: &UIElement,
        current_depth: usize,
        max_depth: usize,
        max_nodes: usize,
        query_lower: &str,
        filter_lower: Option<&str>,
        results: &mut Vec<UiaNode>,
        visited_count: &mut usize,
        deadline: Instant,
    ) {
        if *visited_count >= max_nodes || Instant::now() >= deadline || results.len() >= 50 {
            return;
        }

        *visited_count += 1;

        let automation_id = elem.get_automation_id().unwrap_or_default();
        let is_password = elem.is_password().unwrap_or(true);
        let name = redacted_name(elem, is_password);

        let control_type = elem
            .get_control_type()
            .map(|c| format!("{:?}", c))
            .unwrap_or_else(|_| "Unknown".to_string());

        let mut matches = true;

        if filter_lower.is_some_and(|filter| !control_type.to_lowercase().contains(filter)) {
            matches = false;
        }

        if !query_lower.is_empty() {
            let name_match = name.to_lowercase().contains(query_lower);
            let id_match = automation_id.to_lowercase().contains(query_lower);
            let type_match = control_type.to_lowercase().contains(query_lower);
            if !name_match && !id_match && !type_match {
                matches = false;
            }
        }

        if matches && (!query_lower.is_empty() || filter_lower.is_some()) {
            results.push(UiaNode {
                automation_id,
                name,
                control_type,
                bounding_rect: bounding_rect(elem),
                is_enabled: elem.is_enabled().unwrap_or(true),
                is_focused: has_focus(elem),
                is_password,
                supported_patterns: extract_supported_patterns(elem),
                children: Vec::new(),
            });
        }

        if current_depth < max_depth && *visited_count < max_nodes && Instant::now() < deadline {
            let mut next_child = walker.get_first_child(elem);
            while let Ok(child) = next_child {
                if *visited_count >= max_nodes || Instant::now() >= deadline || results.len() >= 50
                {
                    break;
                }
                self.search_uia_node(
                    walker,
                    &child,
                    current_depth + 1,
                    max_depth,
                    max_nodes,
                    query_lower,
                    filter_lower,
                    results,
                    visited_count,
                    deadline,
                );
                next_child = walker.get_next_sibling(&child);
            }
        }
    }
}

/// Win32-only listing: no per-window COM round-trip, so a hung window cannot stall it.
/// Hidden windows never consume the visible cap; cloaked windows are reported as hidden.
pub(crate) fn list_windows_win32() -> Vec<UiaWindow> {
    let fg_u64 = win32::foreground_window();
    let mut raw = Vec::new();
    for hwnd in win32::enum_top_level_hwnds() {
        let hwnd_u64 = win32::hwnd_to_u64(hwnd);
        if hwnd_u64 == 0 {
            continue;
        }
        let is_visible = win32::is_really_visible(hwnd);
        let title = win32::title_of(hwnd);
        let rect = win32::rect_of(hwnd);
        let has_area = rect
            .as_ref()
            .map(|r| r.width > 0.0 && r.height > 0.0)
            .unwrap_or(false);
        // Filter out 0x0 helper windows with empty title
        if title.trim().is_empty() && !has_area {
            continue;
        }
        let mut process_id = 0u32;
        unsafe {
            windows::Win32::UI::WindowsAndMessaging::GetWindowThreadProcessId(
                hwnd,
                Some(&mut process_id),
            )
        };
        raw.push(UiaWindow {
            hwnd: hwnd_u64,
            title,
            process_id,
            class_name: win32::class_of(hwnd),
            is_visible,
            is_foreground: hwnd_u64 == fg_u64,
            rect,
        });
    }
    cap_windows(raw, MAX_VISIBLE_WINDOWS, MAX_TOTAL_WINDOWS)
}

fn redacted_name(elem: &UIElement, is_password: bool) -> String {
    // Security rule: password fields never expose anything but the fixed placeholder.
    if is_password {
        PASSWORD_FIELD_PLACEHOLDER.to_string()
    } else {
        elem.get_name().unwrap_or_default()
    }
}

fn bounding_rect(elem: &UIElement) -> Option<UiRect> {
    elem.get_bounding_rectangle()
        .map(|r| {
            UiRect::new(
                r.get_left() as f64,
                r.get_top() as f64,
                r.get_width().max(0) as f64,
                r.get_height().max(0) as f64,
            )
        })
        .ok()
}

fn has_focus(elem: &UIElement) -> bool {
    elem.has_keyboard_focus()
        .or_else(|_| {
            elem.get_property_value(UIProperty::HasKeyboardFocus)
                .map(|v| match v.get_value() {
                    Ok(Value::BOOL(b)) => b,
                    _ => false,
                })
        })
        .unwrap_or(false)
}

fn probe(element: &UIElement) -> ElementProbe {
    ElementProbe {
        is_password: element.is_password().unwrap_or(true),
        control_type: element
            .get_control_type()
            .map(|c| format!("{:?}", c))
            .unwrap_or_else(|_| "Unknown".to_string()),
    }
}

fn selector_matches(elem: &UIElement, selector: &ElementSelector) -> bool {
    if let Some(id) = selector.automation_id.as_deref()
        && elem.get_automation_id().ok().as_deref() != Some(id)
    {
        return false;
    }
    if let Some(name) = selector.name.as_deref()
        && elem.get_name().ok().as_deref() != Some(name)
    {
        return false;
    }
    if let Some(ct) = selector.control_type.as_deref() {
        let actual = elem
            .get_control_type()
            .map(|c| format!("{:?}", c))
            .unwrap_or_default();
        if !actual.eq_ignore_ascii_case(ct) {
            return false;
        }
    }
    true
}

fn extract_supported_patterns(elem: &UIElement) -> Vec<String> {
    let mut patterns = Vec::new();
    let checks = [
        (UIProperty::IsInvokePatternAvailable, "Invoke"),
        (UIProperty::IsValuePatternAvailable, "Value"),
        (UIProperty::IsTogglePatternAvailable, "Toggle"),
        (UIProperty::IsSelectionItemPatternAvailable, "SelectionItem"),
        (UIProperty::IsSelectionPatternAvailable, "Selection"),
        (
            UIProperty::IsExpandCollapsePatternAvailable,
            "ExpandCollapse",
        ),
        (UIProperty::IsScrollPatternAvailable, "Scroll"),
        (UIProperty::IsTextPatternAvailable, "Text"),
        (UIProperty::IsWindowPatternAvailable, "Window"),
    ];

    for (prop, name) in checks {
        if let Ok(Value::BOOL(true)) = elem
            .get_property_value(prop)
            .and_then(|val| val.get_value())
        {
            patterns.push(name.to_string());
        }
    }

    patterns
}
