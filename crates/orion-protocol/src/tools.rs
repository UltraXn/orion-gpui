use serde::{Deserialize, Deserializer, Serialize, Serializer};

/// Status of a tool invocation observed in Orion.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Default)]
pub enum ToolExecutionStatus {
    #[default]
    Pending,
    Running,
    Success,
    Failed,
    Blocked,
}

impl ToolExecutionStatus {
    pub fn as_str(&self) -> &'static str {
        match self {
            Self::Pending => "pending",
            Self::Running => "running",
            Self::Success => "success",
            Self::Failed => "failed",
            Self::Blocked => "blocked",
        }
    }

    pub fn is_terminal(&self) -> bool {
        matches!(self, Self::Success | Self::Failed | Self::Blocked)
    }
}

impl Serialize for ToolExecutionStatus {
    fn serialize<S>(&self, serializer: S) -> std::result::Result<S::Ok, S::Error>
    where
        S: Serializer,
    {
        serializer.serialize_str(self.as_str())
    }
}

impl<'de> Deserialize<'de> for ToolExecutionStatus {
    fn deserialize<D>(deserializer: D) -> std::result::Result<Self, D::Error>
    where
        D: Deserializer<'de>,
    {
        // `status` is a nullable TEXT column in `spans` (Q1-04): null counts as pending.
        let s = Option::<String>::deserialize(deserializer)?.unwrap_or_default();
        let lower = s.trim().to_ascii_lowercase();
        match lower.as_str() {
            // `fallback` is a valid successful outcome in `telemetry/__init__.py`.
            "ok" | "success" | "fallback" => Ok(Self::Success),
            "running" => Ok(Self::Running),
            "failed" | "error" | "timeout" | "cancelled" | "canceled" => Ok(Self::Failed),
            "blocked" => Ok(Self::Blocked),
            _ => Ok(Self::Pending),
        }
    }
}

/// Deserializes `null` as `T::default()` (nullable SQLite columns forwarded raw by Python).
fn null_as_default<'de, D, T>(deserializer: D) -> std::result::Result<T, D::Error>
where
    D: Deserializer<'de>,
    T: Default + Deserialize<'de>,
{
    Ok(Option::<T>::deserialize(deserializer)?.unwrap_or_default())
}

/// Lenient list deserializer: `null` becomes an empty list and entries that fail to
/// deserialize are skipped, so one corrupt span never drops the whole HUD payload.
pub(crate) fn lenient_tool_entries<'de, D>(
    deserializer: D,
) -> std::result::Result<Vec<ToolEventEntry>, D::Error>
where
    D: Deserializer<'de>,
{
    let values = Option::<Vec<serde_json::Value>>::deserialize(deserializer)?.unwrap_or_default();
    Ok(values
        .into_iter()
        .filter_map(|v| serde_json::from_value(v).ok())
        .collect())
}

/// A recorded tool execution event for the HUD sliding tools console.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct ToolEventEntry {
    #[serde(alias = "span_id", default, deserialize_with = "null_as_default")]
    pub id: String,
    #[serde(default, deserialize_with = "null_as_default")]
    pub name: String,
    #[serde(alias = "attrs", default)]
    pub args: serde_json::Value,
    #[serde(default)]
    pub result: Option<serde_json::Value>,
    #[serde(default)]
    pub status: ToolExecutionStatus,
    #[serde(default)]
    pub duration_ms: Option<f64>,
    #[serde(alias = "ts", default)]
    pub timestamp_str: Option<String>,
    #[serde(default)]
    pub error_msg: Option<String>,
    #[serde(default)]
    pub timestamp: f64,
    #[serde(default)]
    pub trace_id: Option<String>,
    #[serde(default)]
    pub parent_id: Option<String>,
    #[serde(default)]
    pub node: Option<String>,
    #[serde(default)]
    pub caller: Option<String>,
    #[serde(default)]
    pub kind: Option<String>,
    #[serde(default)]
    pub error_type: Option<String>,
}

impl ToolEventEntry {
    pub fn new(name: impl Into<String>, args: serde_json::Value, timestamp: f64) -> Self {
        Self {
            id: String::new(),
            name: name.into(),
            args,
            result: None,
            status: ToolExecutionStatus::Pending,
            duration_ms: None,
            timestamp_str: None,
            error_msg: None,
            timestamp,
            trace_id: None,
            parent_id: None,
            node: None,
            caller: None,
            kind: None,
            error_type: None,
        }
    }

    pub fn with_result(mut self, result: serde_json::Value, status: ToolExecutionStatus) -> Self {
        self.result = Some(result);
        self.status = status;
        self
    }
}
