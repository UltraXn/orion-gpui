use serde::{Deserialize, Deserializer, Serialize, Serializer, de};
use std::fmt;
use std::str::FromStr;

/// Orion mood state variants aligning 100% with `mood_engine.py` (MoodType).
#[derive(Debug, Clone, PartialEq, Eq, Hash, Default)]
pub enum MoodType {
    Focus,
    #[default]
    Chill,
    Sarcastic,
    Exhausted,
    Sentinel,
    Creative,
    Support,
    Unknown(String),
}

impl MoodType {
    pub const FOCUS_STR: &'static str = "FOCUS";
    pub const CHILL_STR: &'static str = "CHILL";
    pub const SARCASTIC_STR: &'static str = "SARCASTIC";
    pub const EXHAUSTED_STR: &'static str = "EXHAUSTED";
    pub const SENTINEL_STR: &'static str = "SENTINEL";
    pub const CREATIVE_STR: &'static str = "CREATIVE";
    pub const SUPPORT_STR: &'static str = "SUPPORT";

    pub fn as_str(&self) -> &str {
        match self {
            Self::Focus => Self::FOCUS_STR,
            Self::Chill => Self::CHILL_STR,
            Self::Sarcastic => Self::SARCASTIC_STR,
            Self::Exhausted => Self::EXHAUSTED_STR,
            Self::Sentinel => Self::SENTINEL_STR,
            Self::Creative => Self::CREATIVE_STR,
            Self::Support => Self::SUPPORT_STR,
            Self::Unknown(s) => s.as_str(),
        }
    }

    /// Default emoji for this mood matching `mood_engine.py` `MOOD_EMOJIS`.
    pub fn default_emoji(&self) -> &'static str {
        match self {
            Self::Focus => "🧠",
            Self::Chill => "☕",
            Self::Sarcastic => "🃏",
            Self::Exhausted => "🔋",
            Self::Sentinel => "🛡️",
            Self::Creative => "💡",
            Self::Support => "🧭",
            Self::Unknown(_) => "✨",
        }
    }

    /// Whether this is one of the 7 canonical moods defined in `mood_engine.py`.
    pub fn is_canonical(&self) -> bool {
        !matches!(self, Self::Unknown(_))
    }
}

impl fmt::Display for MoodType {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        write!(f, "{}", self.as_str())
    }
}

impl FromStr for MoodType {
    type Err = std::convert::Infallible;

    fn from_str(s: &str) -> std::result::Result<Self, Self::Err> {
        let trimmed = s.trim();
        let upper = trimmed.to_ascii_uppercase();
        let mood = match upper.as_str() {
            Self::FOCUS_STR => Self::Focus,
            Self::CHILL_STR => Self::Chill,
            Self::SARCASTIC_STR => Self::Sarcastic,
            Self::EXHAUSTED_STR => Self::Exhausted,
            Self::SENTINEL_STR => Self::Sentinel,
            Self::CREATIVE_STR => Self::Creative,
            Self::SUPPORT_STR => Self::Support,
            _ => Self::Unknown(trimmed.to_string()),
        };
        Ok(mood)
    }
}

impl Serialize for MoodType {
    fn serialize<S>(&self, serializer: S) -> std::result::Result<S::Ok, S::Error>
    where
        S: Serializer,
    {
        serializer.serialize_str(self.as_str())
    }
}

impl<'de> Deserialize<'de> for MoodType {
    fn deserialize<D>(deserializer: D) -> std::result::Result<Self, D::Error>
    where
        D: Deserializer<'de>,
    {
        let s = String::deserialize(deserializer)?;
        s.parse::<Self>().map_err(de::Error::custom)
    }
}

/// Constant emoji lookup table matching Python `MOOD_EMOJIS`.
pub const MOOD_EMOJIS: &[(&str, &str)] = &[
    (MoodType::FOCUS_STR, "🧠"),
    (MoodType::CHILL_STR, "☕"),
    (MoodType::SARCASTIC_STR, "🃏"),
    (MoodType::EXHAUSTED_STR, "🔋"),
    (MoodType::SENTINEL_STR, "🛡️"),
    (MoodType::CREATIVE_STR, "💡"),
    (MoodType::SUPPORT_STR, "🧭"),
];

/// Snapshot of the emotional and personality state of Orion from `mood_engine.py`.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct MoodSnapshot {
    pub current_mood: MoodType,
    #[serde(default)]
    pub emoji: String,
    #[serde(default = "default_energy")]
    pub energy: f32,
    #[serde(default = "default_patience")]
    pub patience: f32,
    #[serde(default = "default_sarcasm")]
    pub sarcasm: f32,
    #[serde(default)]
    pub manual_override: bool,
    #[serde(alias = "last_interaction_ts", default)]
    pub updated_ts: f64,
}

fn default_energy() -> f32 {
    0.85
}
fn default_patience() -> f32 {
    0.90
}
fn default_sarcasm() -> f32 {
    0.70
}

impl Default for MoodSnapshot {
    fn default() -> Self {
        Self {
            current_mood: MoodType::Chill,
            emoji: MoodType::Chill.default_emoji().to_string(),
            energy: 0.85,
            patience: 0.90,
            sarcasm: 0.70,
            manual_override: false,
            updated_ts: 0.0,
        }
    }
}

impl MoodSnapshot {
    pub fn new(current_mood: MoodType, updated_ts: f64) -> Self {
        let emoji = current_mood.default_emoji().to_string();
        Self {
            current_mood,
            emoji,
            energy: 0.85,
            patience: 0.90,
            sarcasm: 0.70,
            manual_override: false,
            updated_ts,
        }
    }
}
