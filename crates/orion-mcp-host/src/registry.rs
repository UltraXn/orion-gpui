use serde::{Deserialize, Serialize};
use serde_json::json;

/// MCP Tool definition according to Model Context Protocol specification.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct ToolDefinition {
    pub name: String,
    pub description: String,
    pub input_schema: serde_json::Value,
}

impl ToolDefinition {
    pub fn new(
        name: impl Into<String>,
        description: impl Into<String>,
        input_schema: serde_json::Value,
    ) -> Self {
        Self {
            name: name.into(),
            description: description.into(),
            input_schema,
        }
    }
}

/// Returns the official registry of all 7 Computer-Use MCP tools.
pub fn get_mcp_tools_registry() -> Vec<ToolDefinition> {
    vec![
        ToolDefinition::new(
            "os_list_windows",
            "List active and visible desktop top-level windows with HWND, title, process ID, class name, and bounding geometry.",
            json!({
                "type": "object",
                "properties": {},
                "additionalProperties": false
            }),
        ),
        ToolDefinition::new(
            "os_inspect_ui_tree",
            "Inspect the Windows UI Automation accessibility tree of the foreground window (or desktop), bounded by max_depth and max_nodes limits.",
            json!({
                "type": "object",
                "properties": {
                    "max_depth": {
                        "type": "integer",
                        "minimum": 1,
                        "maximum": 6,
                        "description": "Maximum tree depth to traverse (default: 4, safe cap: 6)."
                    },
                    "max_nodes": {
                        "type": "integer",
                        "minimum": 1,
                        "maximum": 250,
                        "description": "Maximum total nodes to return (default: 100, safe cap: 250)."
                    }
                },
                "additionalProperties": false
            }),
        ),
        ToolDefinition::new(
            "os_find_elements",
            "Search for UI elements matching an accessible name or automation ID query, with optional control type and window handle filters. Privileged windows and the clipboard history are refused.",
            json!({
                "type": "object",
                "properties": {
                    "query": {
                        "type": "string",
                        "maxLength": 256,
                        "description": "Accessible name or automation ID substring to search for."
                    },
                    "control_type": {
                        "type": "string",
                        "maxLength": 64,
                        "description": "Optional control type filter (e.g., 'Button', 'Edit', 'MenuItem', 'Window')."
                    },
                    "hwnd": {
                        "type": "integer",
                        "minimum": 1,
                        "description": "Optional window handle (HWND) to scope the search to."
                    }
                },
                "required": ["query"],
                "additionalProperties": false
            }),
        ),
        ToolDefinition::new(
            "os_focus_window",
            "Bring a window to the foreground by exactly one of: HWND, exact title, or title substring. Privileged windows need out-of-band human approval (denied when no human channel is configured).",
            json!({
                "type": "object",
                "properties": {
                    "hwnd": {
                        "type": "integer",
                        "minimum": 1,
                        "description": "Window handle (HWND)."
                    },
                    "title": {
                        "type": "string",
                        "maxLength": 256,
                        "description": "Exact window title."
                    },
                    "title_contains": {
                        "type": "string",
                        "maxLength": 256,
                        "description": "Substring of window title."
                    }
                },
                "additionalProperties": false
            }),
        ),
        ToolDefinition::new(
            "os_invoke_element",
            "Invoke or click a UI control via Windows UI Automation InvokePattern inside an explicit window (zero fragile coordinate guessing).",
            json!({
                "type": "object",
                "properties": {
                    "automation_id": {
                        "type": "string",
                        "maxLength": 256,
                        "description": "UI Automation ID of the element to invoke."
                    },
                    "name": {
                        "type": "string",
                        "maxLength": 256,
                        "description": "Accessible name of the element to invoke."
                    },
                    "window": {
                        "type": "string",
                        "maxLength": 256,
                        "description": "Exact title of the window containing the element."
                    }
                },
                "required": ["window"],
                "additionalProperties": false
            }),
        ),
        ToolDefinition::new(
            "os_set_element_value",
            "Set text or value of an editable UI control via Windows UI Automation ValuePattern inside an explicit window. Password fields (IsPassword, read from UI Automation) are always refused.",
            json!({
                "type": "object",
                "properties": {
                    "automation_id": {
                        "type": "string",
                        "maxLength": 256,
                        "description": "UI Automation ID of the editable element."
                    },
                    "name": {
                        "type": "string",
                        "maxLength": 256,
                        "description": "Accessible name of the editable element."
                    },
                    "value": {
                        "type": "string",
                        "maxLength": 4096,
                        "description": "Text value to insert into the element."
                    },
                    "window": {
                        "type": "string",
                        "maxLength": 256,
                        "description": "Exact title of the window containing the element."
                    }
                },
                "required": ["value", "window"],
                "additionalProperties": false
            }),
        ),
        ToolDefinition::new(
            "os_send_hotkey",
            "Send an allowlisted keyboard chord to the foreground window (e.g. ['Ctrl', 'C'], ['Shift', 'Tab']). Non-allowlisted chords are blocked; dangerous ones (Win+*, Alt+F4, Ctrl+Alt+Del...) need out-of-band human approval.",
            json!({
                "type": "object",
                "properties": {
                    "keys": {
                        "type": "array",
                        "minItems": 1,
                        "maxItems": 6,
                        "items": { "type": "string", "maxLength": 16 },
                        "description": "List of key names comprising the chord (e.g. ['Ctrl', 'C'])."
                    }
                },
                "required": ["keys"],
                "additionalProperties": false
            }),
        ),
    ]
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn test_no_tool_accepts_client_supplied_security_flags() {
        for tool in get_mcp_tools_registry() {
            let props = &tool.input_schema["properties"];
            assert!(props.get("confirmation_token").is_none(), "{}", tool.name);
            assert!(props.get("is_password").is_none(), "{}", tool.name);
            assert_eq!(tool.input_schema["additionalProperties"], false);
        }
    }

    #[test]
    fn test_mcp_tools_registry_completeness() {
        let tools = get_mcp_tools_registry();
        assert_eq!(tools.len(), 7, "Must define exactly 7 computer-use tools");

        let names: Vec<&str> = tools.iter().map(|t| t.name.as_str()).collect();
        assert!(names.contains(&"os_list_windows"));
        assert!(names.contains(&"os_inspect_ui_tree"));
        assert!(names.contains(&"os_find_elements"));
        assert!(names.contains(&"os_focus_window"));
        assert!(names.contains(&"os_invoke_element"));
        assert!(names.contains(&"os_set_element_value"));
        assert!(names.contains(&"os_send_hotkey"));

        for tool in tools {
            assert!(
                !tool.description.is_empty(),
                "Description must not be empty for {}",
                tool.name
            );
            assert_eq!(
                tool.input_schema["type"], "object",
                "Input schema must be object type"
            );
        }
    }
}
