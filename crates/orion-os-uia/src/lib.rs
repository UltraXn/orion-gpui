pub mod error;
pub mod listing;
pub mod mock;
pub mod sta;
pub mod traits;

#[cfg(windows)]
pub mod win32;
#[cfg(windows)]
pub mod windows_backend;

// Public re-exports
pub use error::{Result, UiaError};
pub use mock::MockUiAutomationBackend;
pub use sta::StaUiAutomationBackend;
pub use traits::{
    DEFAULT_MAX_DEPTH, DEFAULT_MAX_NODES, DEFAULT_TIMEOUT_MS, ElementProbe, ElementSelector,
    MAX_SAFE_DEPTH, MAX_SAFE_NODES, PASSWORD_FIELD_PLACEHOLDER, UiAutomationBackend, UiaNode,
    UiaWindow, WindowIdentity,
};

// Re-export domain types from orion_protocol
pub use orion_protocol::{UiElementNode, UiRect, WindowInfo};

#[cfg(test)]
mod tests {
    use super::*;
    use std::time::Duration;

    fn build_test_tree(depth: usize, branching: usize, prefix: &str) -> UiElementNode {
        let mut node = UiElementNode::new(
            format!("id_{prefix}"),
            format!("Name_{prefix}"),
            "CustomControl",
        );
        node.supported_patterns = vec!["Invoke".to_string(), "Value".to_string()];

        if depth > 1 {
            for i in 0..branching {
                let child = build_test_tree(depth - 1, branching, &format!("{prefix}_{i}"));
                node.children.push(child);
            }
        }
        node
    }

    #[test]
    fn test_mock_list_top_level_windows_empty_and_populated() {
        let mock = MockUiAutomationBackend::new();
        let windows = mock.list_top_level_windows().unwrap();
        assert!(windows.is_empty());

        let sample_windows = vec![
            WindowInfo {
                hwnd: 1001,
                title: "Code - Orion".to_string(),
                process_id: 1234,
                class_name: "Chrome_WidgetWin_1".to_string(),
                is_foreground: true,
                rect: Some(UiRect::new(0.0, 0.0, 1920.0, 1080.0)),
            },
            WindowInfo {
                hwnd: 1002,
                title: "Discord".to_string(),
                process_id: 5678,
                class_name: "Chrome_WidgetWin_1".to_string(),
                is_foreground: false,
                rect: Some(UiRect::new(100.0, 100.0, 1200.0, 800.0)),
            },
        ];

        mock.set_windows(sample_windows.clone());
        let fetched = mock.list_top_level_windows().unwrap();
        assert_eq!(fetched.len(), 2);
        assert_eq!(fetched[0].title, "Code - Orion");
        assert!(fetched[0].is_foreground);
        assert_eq!(fetched[1].title, "Discord");
        assert!(!fetched[1].is_foreground);
    }

    #[test]
    fn test_mock_list_windows_detailed_visibility() {
        let mock = MockUiAutomationBackend::new();

        let wins = vec![
            UiaWindow {
                hwnd: 2001,
                title: "Active App".to_string(),
                process_id: 111,
                class_name: "StandardClass".to_string(),
                is_visible: true,
                is_foreground: true,
                rect: Some(UiRect::new(0.0, 0.0, 800.0, 600.0)),
            },
            UiaWindow {
                hwnd: 2002,
                title: "Hidden Helper".to_string(),
                process_id: 112,
                class_name: "HelperClass".to_string(),
                is_visible: false,
                is_foreground: false,
                rect: None,
            },
        ];

        mock.set_uia_windows(wins);

        // detailed list returns both visible and invisible
        let detailed = mock.list_windows_detailed().unwrap();
        assert_eq!(detailed.len(), 2);
        assert!(detailed[0].is_visible);
        assert!(!detailed[1].is_visible);

        // list_top_level_windows only returns visible windows
        let top_level = mock.list_top_level_windows().unwrap();
        assert_eq!(top_level.len(), 1);
        assert_eq!(top_level[0].title, "Active App");
    }

    #[test]
    fn test_mock_inspect_foreground_tree_empty_desktop() {
        let mock = MockUiAutomationBackend::new();
        let result = mock.inspect_foreground_tree(DEFAULT_MAX_DEPTH, DEFAULT_MAX_NODES);
        assert!(matches!(result, Err(UiaError::ElementNotFound(_))));
    }

    #[test]
    fn test_mock_inspect_foreground_tree_bounding_truncation() {
        // Deep tree: depth 10, branching 2 => > 1000 nodes
        let deep_tree = build_test_tree(10, 2, "root");
        assert!(deep_tree.max_depth() >= 10);
        assert!(deep_tree.node_count() > 500);

        let mock = MockUiAutomationBackend::new().with_tree(deep_tree);

        // Test depth truncation <= 3
        let inspect_res = mock.inspect_foreground_tree(3, 100).unwrap();
        assert!(inspect_res.max_depth() <= 3);

        // Test node truncation <= 15
        let inspect_res_nodes = mock.inspect_foreground_tree(6, 15).unwrap();
        assert!(inspect_res_nodes.node_count() <= 15);

        // Test clamp to MAX_SAFE_DEPTH (6) and MAX_SAFE_NODES (250)
        let inspect_res_clamped = mock.inspect_foreground_tree(20, 500).unwrap();
        assert!(inspect_res_clamped.max_depth() <= MAX_SAFE_DEPTH);
        assert!(inspect_res_clamped.node_count() <= MAX_SAFE_NODES);
    }

    #[test]
    fn test_mock_inspect_window_by_hwnd() {
        let mut custom_window_tree = UiaNode::new("win_9999", "Special Tool Window", "Window");
        let btn = UiaNode::new("btn_execute", "Execute Action", "Button");
        custom_window_tree.children.push(btn);

        let mock = MockUiAutomationBackend::new().with_window_tree(9999, custom_window_tree);

        let inspected = mock
            .inspect_window(9999, 4, 50, Some(Duration::from_millis(500)))
            .unwrap();
        assert_eq!(inspected.name, "Special Tool Window");
        assert_eq!(inspected.children.len(), 1);
        assert_eq!(inspected.children[0].name, "Execute Action");

        // Inspect through protocol wrapper
        let proto = mock.inspect_window_tree(9999, 4, 50).unwrap();
        assert_eq!(proto.name, "Special Tool Window");
        assert_eq!(proto.children[0].name, "Execute Action");

        // Non-existent HWND returns ElementNotFound
        let err = mock.inspect_window(8888, 4, 50, None).unwrap_err();
        assert!(matches!(err, UiaError::ElementNotFound(_)));
    }

    #[test]
    fn test_password_field_redaction_never_exposes_value() {
        let mut root = UiaNode::new("dlg_login", "Login Dialog", "Window");

        // Realistic accessible name: no test-only marker such as "secret:".
        let mut pass_field = UiaNode::new("txt_pwd", "Contraseña", "Edit");
        pass_field.is_password = true;
        pass_field.supported_patterns = vec!["Value".to_string()];

        // Password field nested at depth > 1.
        let mut group = UiaNode::new("grp_creds", "Credenciales", "Group");
        let mut nested_pwd = UiaNode::new("txt_pin", "PIN del banco", "Edit");
        nested_pwd.is_password = true;
        group.children.push(nested_pwd);

        let username_field = UiaNode::new("txt_user", "alice@example.com", "Edit");

        root.children = vec![username_field, pass_field, group];

        let mock = MockUiAutomationBackend::new().with_uia_tree(root);

        let tree = mock.inspect_foreground(4, 50, None).unwrap();
        let pwd_node = tree
            .children
            .iter()
            .find(|c| c.automation_id == "txt_pwd")
            .expect("Password node must exist");

        assert!(pwd_node.is_password);
        assert_eq!(pwd_node.name, PASSWORD_FIELD_PLACEHOLDER);

        let nested = &tree
            .children
            .iter()
            .find(|c| c.automation_id == "grp_creds")
            .unwrap()
            .children[0];
        assert_eq!(nested.name, PASSWORD_FIELD_PLACEHOLDER);

        // Username must remain untouched
        let user_node = tree
            .children
            .iter()
            .find(|c| c.automation_id == "txt_user")
            .unwrap();
        assert_eq!(user_node.name, "alice@example.com");

        // Search results are redacted too.
        let found = mock.find_nodes("txt_pin", None, None).unwrap();
        assert_eq!(found[0].name, PASSWORD_FIELD_PLACEHOLDER);
    }

    #[test]
    fn test_trait_new_methods_have_default_impls() {
        struct Minimal;
        impl UiAutomationBackend for Minimal {
            fn list_top_level_windows(&self) -> Result<Vec<WindowInfo>> {
                Ok(vec![])
            }
            fn inspect_foreground_tree(&self, _: usize, _: usize) -> Result<UiElementNode> {
                Err(UiaError::Unsupported("x".into()))
            }
            fn find_elements(
                &self,
                _: &str,
                _: Option<&str>,
                _: Option<u64>,
            ) -> Result<Vec<UiElementNode>> {
                Ok(vec![])
            }
        }
        assert!(matches!(
            Minimal.inspect_window(1, 1, 1, None),
            Err(UiaError::Unsupported(_))
        ));
        assert!(matches!(
            Minimal.inspect_foreground(1, 1, None),
            Err(UiaError::Unsupported(_))
        ));
    }

    #[test]
    fn test_focus_and_pattern_inspection() {
        let mut root = UiaNode::new("main_win", "App Window", "Window");

        let mut focused_input = UiaNode::new("txt_search", "Search Box", "Edit");
        focused_input.is_focused = true;
        focused_input.supported_patterns = vec!["Value".to_string(), "Text".to_string()];

        let mut regular_btn = UiaNode::new("btn_ok", "OK", "Button");
        regular_btn.is_focused = false;
        regular_btn.supported_patterns = vec!["Invoke".to_string()];

        root.children = vec![focused_input, regular_btn];

        let mock = MockUiAutomationBackend::new().with_uia_tree(root);
        let inspected = mock.inspect_foreground(4, 50, None).unwrap();

        assert!(inspected.children[0].is_focused);
        assert_eq!(
            inspected.children[0].supported_patterns,
            vec!["Value", "Text"]
        );
        assert!(!inspected.children[1].is_focused);
        assert_eq!(inspected.children[1].supported_patterns, vec!["Invoke"]);
    }

    #[test]
    fn test_mock_find_elements_query_and_control_type() {
        let mut root = UiElementNode::new("root_win", "App Window", "Window");

        let mut submit_btn = UiElementNode::new("btn_submit", "Submit Order", "Button");
        submit_btn.supported_patterns = vec!["Invoke".to_string()];

        let mut cancel_btn = UiElementNode::new("btn_cancel", "Cancel", "Button");
        cancel_btn.supported_patterns = vec!["Invoke".to_string()];

        let mut user_input = UiElementNode::new("txt_username", "Username", "Edit");
        user_input.supported_patterns = vec!["Value".to_string()];

        root.children = vec![submit_btn, cancel_btn, user_input];

        let mock = MockUiAutomationBackend::new().with_tree(root);

        // Find by name substring
        let matches = mock.find_elements("submit", None, None).unwrap();
        assert_eq!(matches.len(), 1);
        assert_eq!(matches[0].name, "Submit Order");
        assert_eq!(matches[0].control_type, "Button");

        // Find by automation id substring
        let matches_id = mock.find_elements("txt_user", None, None).unwrap();
        assert_eq!(matches_id.len(), 1);
        assert_eq!(matches_id[0].automation_id, "txt_username");

        // Find by control type filter
        let buttons = mock.find_elements("", Some("Button"), None).unwrap();
        assert_eq!(buttons.len(), 2);

        // Filter and query combined
        let cancel_matches = mock.find_elements("cancel", Some("Button"), None).unwrap();
        assert_eq!(cancel_matches.len(), 1);
        assert_eq!(cancel_matches[0].name, "Cancel");

        // Non-matching query
        let none_matches = mock
            .find_elements("nonexistent_element", None, None)
            .unwrap();
        assert!(none_matches.is_empty());
    }

    #[test]
    fn test_mock_fail_next_injection() {
        let mock = MockUiAutomationBackend::new();
        mock.set_fail_next(Some(UiaError::OperationTimeout(
            "Forced test timeout".to_string(),
        )));

        let err = mock.list_top_level_windows().unwrap_err();
        assert!(matches!(err, UiaError::OperationTimeout(_)));

        // Subsequent call succeeds once error consumed
        let ok = mock.list_top_level_windows().unwrap();
        assert!(ok.is_empty());
    }

    #[test]
    fn test_uia_node_and_window_conversions() {
        let uia_win = UiaWindow {
            hwnd: 777,
            title: "Browser".to_string(),
            process_id: 12345,
            class_name: "Chrome_WidgetWin_1".to_string(),
            is_visible: true,
            is_foreground: true,
            rect: Some(UiRect::new(10.0, 10.0, 500.0, 400.0)),
        };

        let win_info: WindowInfo = uia_win.clone().into();
        assert_eq!(win_info.hwnd, 777);
        assert_eq!(win_info.title, "Browser");
        assert!(win_info.is_foreground);

        let roundtrip_win: UiaWindow = win_info.into();
        assert_eq!(roundtrip_win.hwnd, 777);
        assert!(roundtrip_win.is_visible);

        let mut node = UiaNode::new("btn_save", "Save Changes", "Button");
        node.is_focused = true;
        node.supported_patterns = vec!["Invoke".to_string()];

        let proto: UiElementNode = node.clone().into();
        assert_eq!(proto.automation_id, "btn_save");
        assert_eq!(proto.name, "Save Changes");

        // Test serialization roundtrip with serde_json
        let serialized = serde_json::to_string(&node).unwrap();
        let deserialized: UiaNode = serde_json::from_str(&serialized).unwrap();
        assert_eq!(deserialized, node);
    }

    #[test]
    #[cfg(windows)]
    fn test_windows_list_top_level_windows_smoke() {
        let backend =
            StaUiAutomationBackend::new().expect("STA backend must initialize on Windows");
        let windows = backend
            .list_top_level_windows()
            .expect("list_top_level_windows must succeed");
        // On an active Windows desktop, there is at least 1 window (shell/taskbar/IDE)
        println!("Smoke test enumerated {} top-level windows", windows.len());
        for win in &windows {
            if win.is_foreground {
                println!(
                    "Foreground window: title='{}', hwnd={}",
                    win.title, win.hwnd
                );
            }
        }
        assert!(
            !windows.is_empty(),
            "Must find at least one window on active desktop"
        );
    }

    #[test]
    #[cfg(windows)]
    fn test_windows_inspect_foreground_smoke() {
        let backend =
            StaUiAutomationBackend::new().expect("STA backend must initialize on Windows");
        // Inspect foreground window or fall back gracefully if no interactive foreground window is present
        match backend.inspect_foreground(2, 20, Some(Duration::from_millis(2000))) {
            Ok(node) => {
                println!(
                    "Inspected foreground tree root: name='{}', control_type='{}', nodes={}",
                    node.name,
                    node.control_type,
                    node.node_count()
                );
                assert!(node.node_count() > 0);
            }
            Err(e) => {
                assert!(
                    matches!(
                        e,
                        UiaError::ElementNotFound(_) | UiaError::OperationTimeout(_)
                    ),
                    "unexpected inspect_foreground error: {e:?}"
                );
            }
        }
    }
}
