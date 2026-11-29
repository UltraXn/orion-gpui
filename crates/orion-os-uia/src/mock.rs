use std::collections::HashMap;
use std::sync::{Arc, RwLock};
use std::time::Duration;

use crate::error::{Result, UiaError};
use crate::traits::{MAX_SAFE_DEPTH, MAX_SAFE_NODES, UiAutomationBackend, UiaNode, UiaWindow};
use orion_protocol::{UiElementNode, WindowInfo};

/// Deterministic mock implementation of `UiAutomationBackend` for tests.
#[derive(Debug, Clone, Default)]
pub struct MockUiAutomationBackend {
    windows: Arc<RwLock<Vec<UiaWindow>>>,
    foreground_tree: Arc<RwLock<Option<UiaNode>>>,
    window_trees: Arc<RwLock<HashMap<u64, UiaNode>>>,
    fail_next: Arc<RwLock<Option<UiaError>>>,
}

impl MockUiAutomationBackend {
    /// Creates a new empty mock backend.
    pub fn new() -> Self {
        Self::default()
    }

    /// Builder method attaching top-level windows from WindowInfo list.
    pub fn with_windows(self, windows: Vec<WindowInfo>) -> Self {
        let uia_wins: Vec<UiaWindow> = windows.into_iter().map(Into::into).collect();
        *self.windows.write().unwrap() = uia_wins;
        self
    }

    /// Builder method attaching top-level windows with explicit visibility.
    pub fn with_uia_windows(self, windows: Vec<UiaWindow>) -> Self {
        *self.windows.write().unwrap() = windows;
        self
    }

    /// Builder method attaching a foreground UI tree.
    pub fn with_tree(self, tree: UiElementNode) -> Self {
        *self.foreground_tree.write().unwrap() = Some(tree.into());
        self
    }

    /// Builder method attaching a foreground UiaNode tree.
    pub fn with_uia_tree(self, tree: UiaNode) -> Self {
        *self.foreground_tree.write().unwrap() = Some(tree);
        self
    }

    /// Builder method attaching a specific window's UI tree by HWND.
    pub fn with_window_tree(self, hwnd: u64, tree: UiaNode) -> Self {
        self.window_trees.write().unwrap().insert(hwnd, tree);
        self
    }

    /// Sets the list of simulated top-level windows.
    pub fn set_windows(&self, windows: Vec<WindowInfo>) {
        let uia_wins: Vec<UiaWindow> = windows.into_iter().map(Into::into).collect();
        *self.windows.write().unwrap() = uia_wins;
    }

    /// Sets the list of simulated top-level windows with explicit visibility.
    pub fn set_uia_windows(&self, windows: Vec<UiaWindow>) {
        *self.windows.write().unwrap() = windows;
    }

    /// Sets the simulated foreground UI tree.
    pub fn set_foreground_tree(&self, tree: Option<UiElementNode>) {
        *self.foreground_tree.write().unwrap() = tree.map(Into::into);
    }

    /// Sets the simulated foreground UiaNode tree.
    pub fn set_foreground_uia_tree(&self, tree: Option<UiaNode>) {
        *self.foreground_tree.write().unwrap() = tree;
    }

    /// Sets a simulated tree for a specific window HWND.
    pub fn set_window_tree(&self, hwnd: u64, tree: Option<UiaNode>) {
        let mut map = self.window_trees.write().unwrap();
        if let Some(t) = tree {
            map.insert(hwnd, t);
        } else {
            map.remove(&hwnd);
        }
    }

    /// Injects an error that will be returned on the next operation.
    pub fn set_fail_next(&self, error: Option<UiaError>) {
        *self.fail_next.write().unwrap() = error;
    }

    fn check_injected_error(&self) -> Result<()> {
        let mut guard = self.fail_next.write().unwrap();
        if let Some(err) = guard.take() {
            Err(err)
        } else {
            Ok(())
        }
    }
}

impl UiAutomationBackend for MockUiAutomationBackend {
    fn list_top_level_windows(&self) -> Result<Vec<WindowInfo>> {
        self.check_injected_error()?;
        let wins = self.windows.read().unwrap();
        // Return visible windows or all windows converted to WindowInfo
        Ok(wins
            .iter()
            .filter(|w| w.is_visible)
            .map(|w| w.to_window_info())
            .collect())
    }

    fn list_windows_detailed(&self) -> Result<Vec<UiaWindow>> {
        self.check_injected_error()?;
        Ok(self.windows.read().unwrap().clone())
    }

    fn inspect_foreground_tree(&self, max_depth: usize, max_nodes: usize) -> Result<UiElementNode> {
        let node = self.inspect_foreground(max_depth, max_nodes, None)?;
        Ok(node.into())
    }

    fn inspect_foreground(
        &self,
        max_depth: usize,
        max_nodes: usize,
        _timeout: Option<Duration>,
    ) -> Result<UiaNode> {
        self.check_injected_error()?;

        let guard = self.foreground_tree.read().unwrap();
        let tree_opt = guard.as_ref();

        match tree_opt {
            Some(node) => {
                let bounded_depth = max_depth.clamp(1, MAX_SAFE_DEPTH);
                let bounded_nodes = max_nodes.clamp(1, MAX_SAFE_NODES);
                let mut cloned = node.clone();
                cloned.sanitize_passwords();
                cloned.truncate_bounds(bounded_depth, bounded_nodes);
                Ok(cloned)
            }
            None => Err(UiaError::ElementNotFound(
                "No active window on desktop".to_string(),
            )),
        }
    }

    fn inspect_window(
        &self,
        hwnd: u64,
        max_depth: usize,
        max_nodes: usize,
        _timeout: Option<Duration>,
    ) -> Result<UiaNode> {
        self.check_injected_error()?;

        let map = self.window_trees.read().unwrap();
        if let Some(tree) = map.get(&hwnd) {
            let bounded_depth = max_depth.clamp(1, MAX_SAFE_DEPTH);
            let bounded_nodes = max_nodes.clamp(1, MAX_SAFE_NODES);
            let mut cloned = tree.clone();
            cloned.sanitize_passwords();
            cloned.truncate_bounds(bounded_depth, bounded_nodes);
            return Ok(cloned);
        }

        // Fall back to foreground tree if hwnd matches foreground window or no explicit tree
        let guard = self.foreground_tree.read().unwrap();
        match guard.as_ref() {
            Some(node) => {
                let bounded_depth = max_depth.clamp(1, MAX_SAFE_DEPTH);
                let bounded_nodes = max_nodes.clamp(1, MAX_SAFE_NODES);
                let mut cloned = node.clone();
                cloned.sanitize_passwords();
                cloned.truncate_bounds(bounded_depth, bounded_nodes);
                Ok(cloned)
            }
            None => Err(UiaError::ElementNotFound(format!(
                "Window handle {hwnd} not found"
            ))),
        }
    }

    fn find_elements(
        &self,
        query: &str,
        control_type_filter: Option<&str>,
        window_hwnd_opt: Option<u64>,
    ) -> Result<Vec<UiElementNode>> {
        let nodes = self.find_nodes(query, control_type_filter, window_hwnd_opt)?;
        Ok(nodes.into_iter().map(Into::into).collect())
    }

    fn find_nodes(
        &self,
        query: &str,
        control_type_filter: Option<&str>,
        window_hwnd_opt: Option<u64>,
    ) -> Result<Vec<UiaNode>> {
        self.check_injected_error()?;

        let mut results = Vec::new();
        let query_lower = query.trim().to_lowercase();
        let filter_lower = control_type_filter.map(|f| f.trim().to_lowercase());

        if let Some(hwnd) = window_hwnd_opt {
            let map = self.window_trees.read().unwrap();
            if let Some(tree) = map.get(&hwnd) {
                collect_matching_uia_nodes(
                    tree,
                    &query_lower,
                    filter_lower.as_deref(),
                    &mut results,
                );
                return Ok(results);
            }
        }

        let guard = self.foreground_tree.read().unwrap();
        if let Some(root) = guard.as_ref() {
            collect_matching_uia_nodes(root, &query_lower, filter_lower.as_deref(), &mut results);
        }

        Ok(results)
    }
}

fn collect_matching_uia_nodes(
    node: &UiaNode,
    query_lower: &str,
    filter_lower: Option<&str>,
    results: &mut Vec<UiaNode>,
) {
    let mut matches = true;

    if filter_lower.is_some_and(|filter| !node.control_type.to_lowercase().contains(filter)) {
        matches = false;
    }

    if !query_lower.is_empty() {
        let name_match = node.name.to_lowercase().contains(query_lower);
        let id_match = node.automation_id.to_lowercase().contains(query_lower);
        let type_match = node.control_type.to_lowercase().contains(query_lower);
        if !name_match && !id_match && !type_match {
            matches = false;
        }
    }

    if matches && (!query_lower.is_empty() || filter_lower.is_some()) {
        let mut leaf = node.clone();
        leaf.sanitize_passwords();
        leaf.children.clear();
        results.push(leaf);
    }

    for child in &node.children {
        collect_matching_uia_nodes(child, query_lower, filter_lower, results);
    }
}
