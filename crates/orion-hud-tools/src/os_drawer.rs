//! Compact Windows UI Automation Drawer component for Orion GPUI HUD.
//!
//! Provides inspection of top-level active windows, browsing of inspected UIA
//! accessibility tree nodes with indentation, and fail-closed confirmation prompt cards
//! for pending computer-use actions with interactive Approve / Deny buttons.

use std::rc::Rc;

use gpui::{App, Div, ScrollHandle, Stateful, Window, div, prelude::*, px};
use orion_config::i18n::{I18n, I18nKey};
use orion_protocol::os::{OsActionRequest, UiElementNode, WindowInfo};
use orion_state::PendingOsAction;
use orion_theme::OrionTheme;

use crate::format::format_ui_rect;
use crate::redaction::{REDACTED_PLACEHOLDER, is_sensitive_key, redact_sensitive_text};
use crate::truncation::{DEFAULT_ELLIPSIS, truncate_chars};

/// Click handler for the Approve / Deny buttons: `(confirmation_token, approve)`.
pub type OsDecisionHandler = Rc<dyn Fn(&str, bool, &mut Window, &mut App)>;

/// Maximum characters shown of a value that an OS action would type.
pub const MAX_SET_VALUE_PREVIEW_CHARS: usize = 40;

/// Element names that look like secret inputs (`passwordBox`, `txtApiToken`, ...).
fn is_sensitive_target(name: &str) -> bool {
    const HINTS: &[&str] = &[
        "password",
        "passwd",
        "pwd",
        "passphrase",
        "secret",
        "token",
        "credential",
        "apikey",
        "api_key",
        // Spanish UI (FIX-15 M-4).
        "contraseña",
        "contrasena",
        "clave",
    ];
    // Unicode lowercase so `CONTRASEÑA` matches `contraseña`.
    let lower = name.to_lowercase();
    let is_pin_word = lower
        .split(|c: char| !c.is_alphanumeric())
        .any(|word| word == "pin");
    is_sensitive_key(name) || is_pin_word || HINTS.iter().any(|h| lower.contains(h))
}

/// Localized, redacted one-line description of a pending OS action.
pub fn confirmation_action_desc(action: &OsActionRequest, i18n: &I18n) -> String {
    match action {
        OsActionRequest::SendHotkey { keys } => {
            format!(
                "{}: {}",
                i18n.t(I18nKey::OsActionKindHotkey),
                keys.join("+")
            )
        }
        OsActionRequest::FocusWindow { title, hwnd } => {
            let kind = i18n.t(I18nKey::OsActionKindFocusWindow);
            let clean_title = title
                .as_deref()
                .map(str::trim)
                .filter(|t| !t.is_empty())
                .map(redact_sensitive_text);
            let valid_hwnd = hwnd.filter(|&h| h != 0);
            match (clean_title, valid_hwnd) {
                (Some(t), Some(h)) => format!("{kind}: {t} (hwnd: {h})"),
                (Some(t), None) => format!("{kind}: {t}"),
                (None, Some(h)) => format!("{kind}: hwnd {h}"),
                (None, None) => kind.to_string(),
            }
        }
        OsActionRequest::InvokeElement {
            automation_id_or_name,
            ..
        } => format!(
            "{}: {}",
            i18n.t(I18nKey::OsActionKindInvokeElement),
            redact_sensitive_text(automation_id_or_name)
        ),
        OsActionRequest::SetElementValue {
            automation_id_or_name,
            value,
        } => {
            // The value is what would be typed: never show it in clear for a sensitive
            // target, and bound it otherwise (Q4-16).
            let shown = if is_sensitive_target(automation_id_or_name) {
                REDACTED_PLACEHOLDER.to_string()
            } else {
                truncate_chars(
                    &redact_sensitive_text(value),
                    MAX_SET_VALUE_PREVIEW_CHARS,
                    DEFAULT_ELLIPSIS,
                )
            };
            format!(
                "{}: {} = \"{shown}\"",
                i18n.t(I18nKey::OsActionKindSetValue),
                redact_sensitive_text(automation_id_or_name)
            )
        }
        OsActionRequest::InspectUiTree { .. } => {
            i18n.t(I18nKey::OsActionKindInspectTree).to_string()
        }
        OsActionRequest::ListWindows => i18n.t(I18nKey::OsActionKindListWindows).to_string(),
    }
}

/// Flattened representation of a tree node with indentation depth for list rendering.
#[derive(Debug, Clone, PartialEq)]
pub struct FlattenedTreeNode {
    pub depth: usize,
    pub name: String,
    pub control_type: String,
    pub automation_id: String,
    pub is_enabled: bool,
    pub is_password: bool,
    pub supported_patterns: Vec<String>,
    pub has_children: bool,
}

/// Flattens a recursive `UiElementNode` tree into a bounded linear list with depth markers.
pub fn flatten_ui_tree(
    root: &UiElementNode,
    max_depth: usize,
    max_nodes: usize,
) -> Vec<FlattenedTreeNode> {
    let mut result = Vec::new();
    let mut stack = vec![(root, 0)];

    while let Some((node, depth)) = stack.pop() {
        if result.len() >= max_nodes {
            break;
        }

        result.push(FlattenedTreeNode {
            depth,
            name: if node.name.is_empty() {
                "<unnamed>".to_string()
            } else {
                truncate_chars(&node.name, 40, "…")
            },
            control_type: node.control_type.clone(),
            automation_id: truncate_chars(&node.automation_id, 30, "…"),
            is_enabled: node.is_enabled,
            is_password: node.is_password,
            supported_patterns: node.supported_patterns.clone(),
            has_children: !node.children.is_empty(),
        });

        if depth < max_depth {
            // Push children in reverse order so first child is popped first
            for child in node.children.iter().rev() {
                stack.push((child, depth + 1));
            }
        }
    }

    result
}

/// Renders the OS Automation Drawer: Active Windows + UIA Accessibility Tree Inspector.
///
/// Pending confirmations are rendered exclusively by the elevated v2 approval card
/// (`crate::approval_card::render_approval_card`) outside the console tabs.
pub fn render_os_drawer(
    windows: &[WindowInfo],
    tree: Option<&UiElementNode>,
    _pending_actions: &[PendingOsAction],
    i18n: &I18n,
    theme: &OrionTheme,
) -> Stateful<Div> {
    render_os_drawer_inspector(windows, tree, i18n, theme, None)
}

/// Same as [`render_os_drawer`], with an optional scroll handle.
///
/// `_pending_actions` and `_on_decision` are ignored so the tab body never mounts
/// legacy un-gated Approve/Deny buttons.
pub fn render_os_drawer_with_handlers(
    windows: &[WindowInfo],
    tree: Option<&UiElementNode>,
    _pending_actions: &[PendingOsAction],
    i18n: &I18n,
    theme: &OrionTheme,
    _on_decision: Option<&OsDecisionHandler>,
    scroll: Option<&ScrollHandle>,
) -> Stateful<Div> {
    render_os_drawer_inspector(windows, tree, i18n, theme, scroll)
}

fn render_os_drawer_inspector(
    windows: &[WindowInfo],
    tree: Option<&UiElementNode>,
    i18n: &I18n,
    theme: &OrionTheme,
    scroll: Option<&ScrollHandle>,
) -> Stateful<Div> {
    let mut container = div()
        .id("os_drawer_scroll")
        .overflow_y_scroll()
        .flex()
        .flex_col()
        .gap_3()
        .w_full()
        .flex_1()
        .min_h(px(0.0));
    if let Some(handle) = scroll {
        container = container.track_scroll(handle);
    }

    // 1. Active Windows Section
    container = container.child(
        div()
            .flex()
            .flex_col()
            .gap_1()
            .child(
                div()
                    .text_xs()
                    .text_color(theme.muted())
                    .child(i18n.t(I18nKey::OsActiveWindows)),
            )
            .child(render_windows_list(windows, i18n, theme)),
    );

    // 2. Accessibility Tree Inspector Section
    container = container.child(
        div()
            .flex()
            .flex_col()
            .gap_1()
            .child(
                div()
                    .text_xs()
                    .text_color(theme.muted())
                    .child(i18n.t(I18nKey::OsUiTreeInspector)),
            )
            .child(render_tree_browser(tree, i18n, theme)),
    );

    container
}

/// Renders the list of active top-level windows.
pub fn render_windows_list(windows: &[WindowInfo], i18n: &I18n, theme: &OrionTheme) -> Div {
    let mut list = div().flex().flex_col().gap_1();

    if windows.is_empty() {
        return list.child(
            div()
                .text_xs()
                .text_color(theme.muted())
                .child(i18n.t(I18nKey::OsNoWindows)),
        );
    }

    for win in windows {
        let is_fg = win.is_foreground;
        let border = if is_fg { theme.accent() } else { theme.line() };

        list = list.child(
            div()
                .flex()
                .flex_row()
                .items_center()
                .justify_between()
                .p_1p5()
                .bg(theme.elevated())
                .border_1()
                .border_color(border)
                .rounded(theme.radii.sm)
                .child(
                    div()
                        .flex()
                        .flex_col()
                        .gap_0p5()
                        .child(
                            div()
                                .flex()
                                .flex_row()
                                .items_center()
                                .gap_1p5()
                                .child(
                                    div()
                                        .text_xs()
                                        .text_color(if is_fg {
                                            theme.accent_text()
                                        } else {
                                            theme.fg()
                                        })
                                        .child(truncate_chars(&win.title, 35, "…")),
                                )
                                .child(if is_fg {
                                    div()
                                        .px_1()
                                        .bg(theme.accent())
                                        .rounded(theme.radii.sm)
                                        .text_xs()
                                        .text_color(theme.on_violet())
                                        .child(i18n.t(I18nKey::OsActive))
                                } else {
                                    div()
                                }),
                        )
                        .child(div().text_xs().text_color(theme.muted()).child(format!(
                            "pid: {} | hwnd: {} | {}",
                            win.process_id,
                            win.hwnd,
                            format_ui_rect(win.rect.as_ref())
                        ))),
                ),
        );
    }

    list
}

/// Renders the accessibility tree browser.
pub fn render_tree_browser(tree: Option<&UiElementNode>, i18n: &I18n, theme: &OrionTheme) -> Div {
    let mut list = div().flex().flex_col().gap_1();

    let root = match tree {
        Some(t) => t,
        None => {
            return list.child(
                div()
                    .text_xs()
                    .text_color(theme.muted())
                    .child(i18n.t(I18nKey::OsNoTree)),
            );
        }
    };

    let flat_nodes = flatten_ui_tree(root, 6, 100);

    for node in flat_nodes {
        let indent_px = px((node.depth * 12) as f32);

        list = list.child(
            div()
                .flex()
                .flex_row()
                .items_center()
                .gap_1p5()
                .p_1()
                .pl(indent_px)
                .bg(theme.cell())
                .border_1()
                .border_color(theme.line())
                .rounded(theme.radii.sm)
                .child(
                    div()
                        .text_xs()
                        .text_color(theme.accent_text())
                        .child(node.control_type),
                )
                .child(div().text_xs().text_color(theme.fg()).child(node.name))
                .child(if !node.automation_id.is_empty() {
                    div()
                        .text_xs()
                        .text_color(theme.muted())
                        .child(format!("#{}", node.automation_id))
                } else {
                    div()
                }),
        );
    }

    list
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn test_flatten_ui_tree() {
        let mut root = UiElementNode::new("root_id", "Main Window", "Window");
        let mut child1 = UiElementNode::new("btn_ok", "OK Button", "Button");
        child1.is_enabled = true;
        let child2 = UiElementNode::new("txt_field", "Search Input", "Edit");
        root.children.push(child1);
        root.children.push(child2);

        let flat = flatten_ui_tree(&root, 4, 50);
        assert_eq!(flat.len(), 3);
        assert_eq!(flat[0].name, "Main Window");
        assert_eq!(flat[0].depth, 0);
        assert_eq!(flat[1].name, "OK Button");
        assert_eq!(flat[1].depth, 1);
        assert_eq!(flat[2].name, "Search Input");
        assert_eq!(flat[2].depth, 1);
    }

    // Q4-12 / Q4-16: localized description; the value to type is redacted or bounded.
    #[test]
    fn q4_16_set_value_description_is_redacted_and_localized() {
        let es = I18n::es();
        let hotkey = OsActionRequest::SendHotkey {
            keys: vec!["Alt".to_string(), "F4".to_string()],
        };
        assert_eq!(confirmation_action_desc(&hotkey, &es), "Atajo: Alt+F4");
        assert_eq!(
            confirmation_action_desc(&OsActionRequest::ListWindows, &I18n::en()),
            "List Windows"
        );

        let secret = OsActionRequest::SetElementValue {
            automation_id_or_name: "passwordBox".to_string(),
            value: "fake-pw-1234567890".to_string(),
        };
        let desc = confirmation_action_desc(&secret, &es);
        assert!(!desc.contains("fake-pw-1234567890"), "{desc}");
        assert!(desc.contains(REDACTED_PLACEHOLDER));
        assert!(desc.starts_with("Asignar valor: passwordBox"));

        let long = OsActionRequest::SetElementValue {
            automation_id_or_name: "searchBox".to_string(),
            value: "y".repeat(500),
        };
        let desc = confirmation_action_desc(&long, &es);
        assert!(desc.chars().count() < 100, "{desc}");
        assert!(desc.contains(DEFAULT_ELLIPSIS));
    }
}
