use serde::{Deserialize, Serialize};
use std::fmt;

use crate::i18n::{Locale, MicModeKind};

pub const DEFAULT_VOICE_GATEWAY_URL: &str = "ws://127.0.0.1:8765/ws/voice";
pub const DEFAULT_ORION_API_URL: &str = "http://127.0.0.1:5050";
pub const DEFAULT_GPU_PSU_CAP_W: f32 = 270.0;
pub const DEFAULT_VOICE_NAME: &str = "Fenrir";
pub const DEFAULT_PTT_KEY: &str = "Space";
pub const DEFAULT_HUD_POLL_INTERVAL_MS: u64 = 2500;
pub const DEFAULT_MIC_MODE: MicModeKind = MicModeKind::Continuous;
pub const DEFAULT_TOASTS_ENABLED: bool = true;
pub const DEFAULT_RUN_IN_BACKGROUND: bool = true;
pub const DEFAULT_MIC_GAIN: f32 = 1.0;
pub const MAX_MIC_GAIN: f32 = 2.0;
pub const DEFAULT_SPEAKER_VOLUME: f32 = 1.0;
pub const MAX_SPEAKER_VOLUME: f32 = 1.0;
pub const DEFAULT_ECHO_DUCKING: bool = false;
pub const ENV_ALLOWED_WRITE_PROCESSES: &str = "ORION_ALLOWED_WRITE_PROCESSES";
pub const ENV_ORION_TOASTS: &str = "ORION_TOASTS";
pub const ENV_ORION_RUN_IN_BACKGROUND: &str = "ORION_RUN_IN_BACKGROUND";
pub const ENV_ORION_THEME: &str = "ORION_THEME";
pub const ENV_ORION_THEME_MODE: &str = "ORION_THEME_MODE";
pub const ENV_ORION_MIC_GAIN: &str = "ORION_MIC_GAIN";
pub const ENV_ORION_SPEAKER_VOLUME: &str = "ORION_SPEAKER_VOLUME";
pub const ENV_ORION_ECHO_DUCKING: &str = "ORION_ECHO_DUCKING";

/// Visual color theme mode for OrionXn HUD and floating toast notifications.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Default, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum ThemeMode {
    #[default]
    Dark,
    Light,
}

impl ThemeMode {
    pub const fn as_str(&self) -> &'static str {
        match self {
            Self::Dark => "dark",
            Self::Light => "light",
        }
    }

    pub fn from_str_loose(s: &str) -> Self {
        match s.trim().to_ascii_lowercase().as_str() {
            "light" | "claro" => Self::Light,
            _ => Self::Dark,
        }
    }

    pub const fn toggle(&self) -> Self {
        match self {
            Self::Dark => Self::Light,
            Self::Light => Self::Dark,
        }
    }
}

/// Preconfigured 1-click operator station profiles (`S22`).
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum OperatorLoadout {
    Coding,
    Gaming,
    NightOps,
}

impl OperatorLoadout {
    pub const fn as_str(&self) -> &'static str {
        match self {
            Self::Coding => "coding",
            Self::Gaming => "gaming",
            Self::NightOps => "night_ops",
        }
    }

    /// Applies the loadout's theme, mic mode, PSU cap, and toast policy onto `cfg`.
    pub fn apply_to(&self, cfg: &mut DesktopConfig) {
        match self {
            Self::Coding => {
                cfg.theme_mode = ThemeMode::Light;
                cfg.mic_mode = MicModeKind::Continuous;
                cfg.gpu_psu_cap_w = 270.0;
                cfg.toasts_enabled = true;
            }
            Self::Gaming => {
                cfg.theme_mode = ThemeMode::Dark;
                cfg.mic_mode = MicModeKind::PushToTalk;
                cfg.gpu_psu_cap_w = 250.0;
                cfg.toasts_enabled = false;
            }
            Self::NightOps => {
                cfg.theme_mode = ThemeMode::Dark;
                cfg.mic_mode = MicModeKind::Continuous;
                cfg.gpu_psu_cap_w = 220.0;
                cfg.toasts_enabled = true;
            }
        }
    }
}

pub const MIN_SAFE_GPU_PSU_CAP_W: f32 = 50.0;
pub const MAX_SAFE_GPU_PSU_CAP_W: f32 = 1200.0;
pub const MIN_HUD_POLL_INTERVAL_MS: u64 = 50;
pub const MAX_HUD_POLL_INTERVAL_MS: u64 = 60_000;

/// Parses a comma-separated executable list into normalized lowercase unique names.
pub fn parse_process_list(raw: &str) -> Vec<String> {
    let mut out = Vec::new();
    for part in raw.split(',') {
        let normalized = part.trim().to_lowercase();
        if !normalized.is_empty() && !out.contains(&normalized) {
            out.push(normalized);
        }
    }
    out
}

pub const fn default_hud_poll_interval_ms() -> u64 {
    DEFAULT_HUD_POLL_INTERVAL_MS
}

pub const fn default_mic_mode() -> MicModeKind {
    DEFAULT_MIC_MODE
}

pub const fn default_toasts_enabled() -> bool {
    DEFAULT_TOASTS_ENABLED
}

pub const fn default_run_in_background() -> bool {
    DEFAULT_RUN_IN_BACKGROUND
}

pub const fn default_mic_gain() -> f32 {
    DEFAULT_MIC_GAIN
}

pub const fn default_speaker_volume() -> f32 {
    DEFAULT_SPEAKER_VOLUME
}

/// Validation errors that can occur during URL or range checks on `DesktopConfig`.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum ConfigValidationError {
    InvalidVoiceGatewayUrl(String),
    InvalidApiUrl(String),
    InvalidGpuPsuCap(String),
    InvalidHudPollInterval(String),
    InvalidProcessName(String),
    InvalidAudioLevel(String),
    InvalidPttKey(String),
    InvalidSettingsToml(String),
}

impl fmt::Display for ConfigValidationError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::InvalidVoiceGatewayUrl(msg) => write!(f, "Invalid voice gateway URL: {msg}"),
            Self::InvalidApiUrl(msg) => write!(f, "Invalid Orion API URL: {msg}"),
            Self::InvalidGpuPsuCap(msg) => write!(f, "Invalid GPU PSU wattage cap: {msg}"),
            Self::InvalidHudPollInterval(msg) => write!(f, "Invalid HUD poll interval: {msg}"),
            Self::InvalidProcessName(msg) => write!(f, "Invalid executable process name: {msg}"),
            Self::InvalidAudioLevel(msg) => write!(f, "Invalid audio level: {msg}"),
            Self::InvalidPttKey(msg) => write!(f, "Invalid Push-to-Talk key: {msg}"),
            Self::InvalidSettingsToml(msg) => write!(f, "Invalid settings.toml: {msg}"),
        }
    }
}

impl std::error::Error for ConfigValidationError {}

/// Validates that a voice gateway URL starts with `ws://` or `wss://` and has a valid host authority.
pub fn validate_voice_gateway_url(url: &str) -> Result<(), ConfigValidationError> {
    validate_url_scheme_and_host(url, &["ws://", "wss://"])
        .map_err(ConfigValidationError::InvalidVoiceGatewayUrl)
}

/// Validates that an Orion API URL starts with `http://` or `https://` and has a valid host authority.
pub fn validate_api_url(url: &str) -> Result<(), ConfigValidationError> {
    validate_url_scheme_and_host(url, &["http://", "https://"])
        .map_err(ConfigValidationError::InvalidApiUrl)
}

/// Validates that the GPU PSU wattage cap is finite and within a realistic safe operating range.
pub fn validate_gpu_psu_cap(cap_w: f32) -> Result<(), ConfigValidationError> {
    if !cap_w.is_finite() {
        return Err(ConfigValidationError::InvalidGpuPsuCap(
            "PSU wattage cap must be a finite number".to_string(),
        ));
    }
    if !(MIN_SAFE_GPU_PSU_CAP_W..=MAX_SAFE_GPU_PSU_CAP_W).contains(&cap_w) {
        return Err(ConfigValidationError::InvalidGpuPsuCap(format!(
            "PSU wattage cap {cap_w:.1}W is outside safe bounds ({MIN_SAFE_GPU_PSU_CAP_W:.1}W - {MAX_SAFE_GPU_PSU_CAP_W:.1}W)"
        )));
    }
    Ok(())
}

/// Validates that the HUD telemetry/mood polling interval is within a reasonable frequency bound.
pub fn validate_hud_poll_interval(interval_ms: u64) -> Result<(), ConfigValidationError> {
    if !(MIN_HUD_POLL_INTERVAL_MS..=MAX_HUD_POLL_INTERVAL_MS).contains(&interval_ms) {
        return Err(ConfigValidationError::InvalidHudPollInterval(format!(
            "HUD poll interval {interval_ms}ms outside allowed range ({MIN_HUD_POLL_INTERVAL_MS}ms - {MAX_HUD_POLL_INTERVAL_MS}ms)"
        )));
    }
    Ok(())
}

/// Validates and normalizes an executable name (`[a-z0-9._-]+\.exe`), rejecting paths and wildcards.
pub fn validate_process_name(raw: &str) -> Result<String, ConfigValidationError> {
    let normalized = raw.trim().to_ascii_lowercase();
    if normalized.is_empty() {
        return Err(ConfigValidationError::InvalidProcessName(
            "Process name cannot be empty".to_string(),
        ));
    }
    if !normalized
        .chars()
        .all(|c| matches!(c, 'a'..='z' | '0'..='9' | '.' | '_' | '-'))
    {
        return Err(ConfigValidationError::InvalidProcessName(format!(
            "Process '{normalized}' contains disallowed path, space, or wildcard characters"
        )));
    }
    let Some(stem) = normalized.strip_suffix(".exe") else {
        return Err(ConfigValidationError::InvalidProcessName(format!(
            "Process '{normalized}' must end with .exe"
        )));
    };
    if stem.is_empty() || !stem.chars().any(|c| c.is_ascii_alphanumeric()) {
        return Err(ConfigValidationError::InvalidProcessName(format!(
            "Process '{normalized}' has no valid executable name"
        )));
    }
    Ok(normalized)
}

/// Validates that an audio gain/volume scalar is finite and within `[0.0, max]`.
pub fn validate_audio_level(val: f32, max: f32) -> Result<f32, ConfigValidationError> {
    if !val.is_finite() || !max.is_finite() || max <= 0.0 || val < 0.0 || val > max {
        return Err(ConfigValidationError::InvalidAudioLevel(format!(
            "Audio level {val} outside [0.0, {max}]"
        )));
    }
    Ok(val)
}

/// Validates a Push-to-Talk key binding, rejecting empty strings and reserved HUD hotkeys.
pub fn validate_ptt_key(raw: &str) -> Result<String, ConfigValidationError> {
    let trimmed = raw.trim();
    if trimmed.is_empty() || trimmed.chars().any(char::is_whitespace) {
        return Err(ConfigValidationError::InvalidPttKey(
            "PTT key cannot be empty or contain whitespace".to_string(),
        ));
    }
    if matches!(
        trimmed.to_ascii_lowercase().as_str(),
        "escape" | "esc" | "enter" | "return" | "m" | "c" | "p" | "i" | "l" | "d" | "s"
    ) {
        return Err(ConfigValidationError::InvalidPttKey(format!(
            "PTT key '{trimmed}' collides with a reserved HUD hotkey (Esc, Enter, M, C, P, I, L, D, S)"
        )));
    }
    Ok(trimmed.to_string())
}

fn validate_url_scheme_and_host(url: &str, allowed_schemes: &[&str]) -> Result<(), String> {
    let trimmed = url.trim();
    if trimmed.is_empty() {
        return Err("URL cannot be empty".to_string());
    }

    let mut matched_scheme = None;
    for &scheme in allowed_schemes {
        if trimmed.starts_with(scheme) {
            matched_scheme = Some(scheme);
            break;
        }
    }

    let scheme = matched_scheme.ok_or_else(|| {
        // Only echo the part before `?`/`#`: a query string may carry a token (Q1-16).
        let shown = trimmed.split(['?', '#']).next().unwrap_or("");
        format!(
            "URL '{shown}' must start with one of: {}",
            allowed_schemes.join(", ")
        )
    })?;

    let rest = &trimmed[scheme.len()..];
    let authority = rest.split(['/', '?', '#']).next().unwrap_or("");
    if authority.is_empty() {
        return Err("URL missing host authority".to_string());
    }

    if let Some((host, port_str)) = authority.split_once(':') {
        if host.is_empty() {
            return Err("URL host cannot be empty".to_string());
        }
        let port: u16 = port_str
            .parse()
            .map_err(|_| format!("Invalid port '{port_str}' in URL"))?;
        if port == 0 {
            return Err("Port number cannot be 0".to_string());
        }
    }

    Ok(())
}

/// Trims a looked-up value and treats empty/whitespace-only values as missing, so a
/// blank primary variable never masks a valid fallback variable (Q1-16).
fn non_empty(v: Option<String>) -> Option<String> {
    v.map(|s| s.trim().to_string()).filter(|s| !s.is_empty())
}

/// Secure wrapper for sensitive authentication tokens that redacts contents
/// in `Debug` and `Display` implementations so secrets never leak to logs.
#[derive(Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(transparent)]
pub struct SecretToken(String);

impl SecretToken {
    /// Creates a new `SecretToken`.
    pub fn new(token: impl Into<String>) -> Self {
        Self(token.into())
    }

    /// Explicitly exposes the underlying secret string for authenticated HTTP/WS headers.
    pub fn expose_secret(&self) -> &str {
        &self.0
    }

    /// Consumes the wrapper and returns the raw secret string.
    pub fn into_inner(self) -> String {
        self.0
    }
}

impl fmt::Debug for SecretToken {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        write!(f, "\"[REDACTED]\"")
    }
}

impl fmt::Display for SecretToken {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        write!(f, "[REDACTED]")
    }
}

impl From<String> for SecretToken {
    fn from(s: String) -> Self {
        Self::new(s)
    }
}

impl From<&str> for SecretToken {
    fn from(s: &str) -> Self {
        Self::new(s)
    }
}

/// Runtime desktop application configuration for the Orion GPUI HUD.
///
/// Implements safe redaction in its `Debug` implementation so `auth_token`
/// is always masked as `Some("[REDACTED]")` when logged.
#[derive(Clone, PartialEq, Serialize, Deserialize)]
pub struct DesktopConfig {
    /// WebSocket URL for voice gateway (e.g. `ws://127.0.0.1:8765/ws/voice`).
    pub voice_gateway_url: String,

    /// Base HTTP URL for Orion backend API (e.g. `http://127.0.0.1:5050`).
    pub api_url: String,

    /// Authentication token (loaded from `DEADMAN_SECRET_KEY` or `ORION_SECRET_KEY`).
    /// Never commit default real tokens! Never serialized, so persisting the config
    /// cannot leak it (Q1-16).
    #[serde(default, skip_serializing)]
    pub auth_token: Option<String>,

    /// Hardware PSU wattage safe threshold (default 270.0W for RTX 3080 Ti).
    pub gpu_psu_cap_w: f32,

    /// Polling interval for backend HUD telemetry and mood in milliseconds (default 2500ms).
    #[serde(default = "default_hud_poll_interval_ms")]
    pub hud_poll_interval_ms: u64,

    /// Active / default microphone capture mode (Continuous, PushToTalk, Muted).
    #[serde(default = "default_mic_mode")]
    pub mic_mode: MicModeKind,

    /// Optional audio input capture device name (None = default system capture device).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub audio_device: Option<String>,

    /// Optional audio output playback device name (None = default system playback device).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub audio_output_device: Option<String>,

    /// Default voice preset name for Gemini Live (default "Fenrir").
    pub voice_name: String,

    /// Active UI and voice prompt locale (Spanish or English).
    pub locale: Locale,

    /// Push-to-Talk hotkey identifier (default "Space").
    pub ptt_key: String,

    /// Executable names explicitly permitted as OS-action write destinations (fail-closed empty default).
    #[serde(default)]
    pub allowed_write_processes: Vec<String>,

    /// Whether native desktop toast notifications are enabled (default true).
    #[serde(default = "default_toasts_enabled")]
    pub toasts_enabled: bool,

    /// Whether closing the main HUD minimizes OrionXn to the system tray instead of quitting (default true).
    #[serde(default = "default_run_in_background")]
    pub run_in_background: bool,

    /// Visual theme mode (`dark` or `light`, default `dark`).
    #[serde(default)]
    pub theme_mode: ThemeMode,

    /// Microphone input gain multiplier (`0.0..=2.0`, default `1.0`).
    #[serde(default = "default_mic_gain")]
    pub mic_gain: f32,

    /// Speaker output volume multiplier (`0.0..=1.0`, default `1.0`).
    #[serde(default = "default_speaker_volume")]
    pub speaker_volume: f32,

    /// Automatic `-12 dB` microphone attenuation while OrionXn speaks (`default false`).
    #[serde(default)]
    pub echo_ducking: bool,

    /// Field names overridden by process environment variables at load time.
    #[serde(default, skip_serializing)]
    pub env_overrides: Vec<String>,
}

impl fmt::Debug for DesktopConfig {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.debug_struct("DesktopConfig")
            .field("voice_gateway_url", &self.voice_gateway_url)
            .field("api_url", &self.api_url)
            .field(
                "auth_token",
                &self.auth_token.as_ref().map(|_| "[REDACTED]"),
            )
            .field("gpu_psu_cap_w", &self.gpu_psu_cap_w)
            .field("hud_poll_interval_ms", &self.hud_poll_interval_ms)
            .field("mic_mode", &self.mic_mode)
            .field("audio_device", &self.audio_device)
            .field("audio_output_device", &self.audio_output_device)
            .field("voice_name", &self.voice_name)
            .field("locale", &self.locale)
            .field("ptt_key", &self.ptt_key)
            .field("allowed_write_processes", &self.allowed_write_processes)
            .field("toasts_enabled", &self.toasts_enabled)
            .field("run_in_background", &self.run_in_background)
            .field("theme_mode", &self.theme_mode)
            .field("mic_gain", &self.mic_gain)
            .field("speaker_volume", &self.speaker_volume)
            .field("echo_ducking", &self.echo_ducking)
            .field("env_overrides", &self.env_overrides)
            .finish()
    }
}

impl Default for DesktopConfig {
    fn default() -> Self {
        Self {
            voice_gateway_url: DEFAULT_VOICE_GATEWAY_URL.to_string(),
            api_url: DEFAULT_ORION_API_URL.to_string(),
            auth_token: None,
            gpu_psu_cap_w: DEFAULT_GPU_PSU_CAP_W,
            hud_poll_interval_ms: DEFAULT_HUD_POLL_INTERVAL_MS,
            mic_mode: DEFAULT_MIC_MODE,
            audio_device: None,
            audio_output_device: None,
            voice_name: DEFAULT_VOICE_NAME.to_string(),
            locale: Locale::Es,
            ptt_key: DEFAULT_PTT_KEY.to_string(),
            allowed_write_processes: Vec::new(),
            toasts_enabled: DEFAULT_TOASTS_ENABLED,
            run_in_background: DEFAULT_RUN_IN_BACKGROUND,
            theme_mode: ThemeMode::Dark,
            mic_gain: DEFAULT_MIC_GAIN,
            speaker_volume: DEFAULT_SPEAKER_VOLUME,
            echo_ducking: DEFAULT_ECHO_DUCKING,
            env_overrides: Vec::new(),
        }
    }
}

impl DesktopConfig {
    /// Loads runtime configuration from environment variables.
    ///
    /// Evaluates:
    /// - `VOICE_GATEWAY_URL` -> default `ws://127.0.0.1:8765/ws/voice`
    /// - `ORION_API_URL` -> default `http://127.0.0.1:5050`
    /// - `DEADMAN_SECRET_KEY` / `ORION_SECRET_KEY` -> default `None` (empty treated as `None`)
    /// - `ORION_GPU_PSU_CAP_W` -> default `270.0`
    /// - `ORION_HUD_POLL_INTERVAL_MS` (or `HUD_POLL_INTERVAL_MS`) -> default `2500`
    /// - `ORION_MIC_MODE` (or `MIC_MODE`) -> default `continuous`
    /// - `ORION_AUDIO_DEVICE` (or `ORION_AUDIO_INPUT_DEVICE`) -> default `None`
    /// - `ORION_AUDIO_OUTPUT_DEVICE` -> default `None`
    /// - `ORION_VOICE_NAME` (or fallback `GEMINI_LIVE_VOICE`) -> default `Fenrir`
    /// - `ORION_LOCALE` -> default `es`
    /// - `ORION_PTT_KEY` -> default `Space`
    /// - `ORION_ALLOWED_WRITE_PROCESSES` -> default `[]` (fail-closed)
    /// - `ORION_TOASTS` -> default `true` ("0", "false", "no", "off" disables)
    pub fn from_env() -> Self {
        Self::from_lookup(|key| std::env::var(key).ok())
    }

    /// Pure configuration resolver accepting any lookup function.
    ///
    /// Ideal for deterministic, isolated unit testing without mutating
    /// process-global environment variables.
    pub fn from_lookup<F>(lookup: F) -> Self
    where
        F: Fn(&str) -> Option<String>,
    {
        Self::default().apply_env_lookup(lookup)
    }

    fn apply_env_lookup<F>(mut self, lookup: F) -> Self
    where
        F: Fn(&str) -> Option<String>,
    {
        let get = |key: &str| non_empty(lookup(key));
        let mut overrides = Vec::new();
        let mut mark = |field: &str| {
            if !overrides.iter().any(|f| f == field) {
                overrides.push(field.to_string());
            }
        };

        if let Some(v) = get("VOICE_GATEWAY_URL") {
            self.voice_gateway_url = v;
            mark("voice_gateway_url");
        }
        if let Some(v) = get("ORION_API_URL") {
            self.api_url = v;
            mark("api_url");
        }
        if let Some(v) = get("DEADMAN_SECRET_KEY").or_else(|| get("ORION_SECRET_KEY")) {
            self.auth_token = Some(v);
            mark("auth_token");
        }
        // Fail-closed (Q1-08): `inf`, `NaN` or out-of-range caps do not overwrite valid config.
        if let Some(w) = get("ORION_GPU_PSU_CAP_W")
            .and_then(|s| s.parse::<f32>().ok())
            .filter(|&w| validate_gpu_psu_cap(w).is_ok())
        {
            self.gpu_psu_cap_w = w;
            mark("gpu_psu_cap_w");
        }
        if let Some(ms) = get("ORION_HUD_POLL_INTERVAL_MS")
            .or_else(|| get("HUD_POLL_INTERVAL_MS"))
            .and_then(|s| s.parse::<u64>().ok())
            .filter(|&ms| (MIN_HUD_POLL_INTERVAL_MS..=MAX_HUD_POLL_INTERVAL_MS).contains(&ms))
        {
            self.hud_poll_interval_ms = ms;
            mark("hud_poll_interval_ms");
        }
        if let Some(s) = get("ORION_MIC_MODE").or_else(|| get("MIC_MODE")) {
            self.mic_mode = MicModeKind::from_str_loose(&s);
            mark("mic_mode");
        }
        if let Some(v) = get("ORION_AUDIO_DEVICE").or_else(|| get("ORION_AUDIO_INPUT_DEVICE")) {
            self.audio_device = Some(v);
            mark("audio_device");
        }
        if let Some(v) = get("ORION_AUDIO_OUTPUT_DEVICE") {
            self.audio_output_device = Some(v);
            mark("audio_output_device");
        }
        if let Some(v) = get("ORION_VOICE_NAME").or_else(|| get("GEMINI_LIVE_VOICE")) {
            self.voice_name = v;
            mark("voice_name");
        }
        if let Some(s) = get("ORION_LOCALE") {
            self.locale = Locale::from_str_loose(&s);
            mark("locale");
        }
        if let Some(v) = get("ORION_PTT_KEY") {
            self.ptt_key = v;
            mark("ptt_key");
        }
        if let Some(s) = get(ENV_ALLOWED_WRITE_PROCESSES) {
            self.allowed_write_processes = parse_process_list(&s);
            mark("allowed_write_processes");
        }
        if let Some(s) = get(ENV_ORION_TOASTS) {
            self.toasts_enabled = parse_bool_loose(&s, true);
            mark("toasts_enabled");
        }
        if let Some(s) = get(ENV_ORION_RUN_IN_BACKGROUND) {
            self.run_in_background = parse_bool_loose(&s, true);
            mark("run_in_background");
        }
        if let Some(s) = get(ENV_ORION_THEME).or_else(|| get(ENV_ORION_THEME_MODE)) {
            self.theme_mode = ThemeMode::from_str_loose(&s);
            mark("theme_mode");
        }
        if let Some(g) = get(ENV_ORION_MIC_GAIN)
            .and_then(|s| s.parse::<f32>().ok())
            .filter(|&g| validate_audio_level(g, MAX_MIC_GAIN).is_ok())
        {
            self.mic_gain = g;
            mark("mic_gain");
        }
        if let Some(v) = get(ENV_ORION_SPEAKER_VOLUME)
            .and_then(|s| s.parse::<f32>().ok())
            .filter(|&v| validate_audio_level(v, MAX_SPEAKER_VOLUME).is_ok())
        {
            self.speaker_volume = v;
            mark("speaker_volume");
        }
        if let Some(s) = get(ENV_ORION_ECHO_DUCKING) {
            self.echo_ducking = parse_bool_loose(&s, false);
            mark("echo_ducking");
        }

        self.env_overrides = overrides;
        self
    }

    /// Returns `true` if `field` was overridden by an environment variable when loaded.
    pub fn is_env_overridden(&self, field: &str) -> bool {
        self.env_overrides.iter().any(|f| f == field)
    }

    /// Validates URL schemes, authorities, and numeric ranges.
    pub fn validate(&self) -> Result<(), ConfigValidationError> {
        validate_voice_gateway_url(&self.voice_gateway_url)?;
        validate_api_url(&self.api_url)?;
        validate_gpu_psu_cap(self.gpu_psu_cap_w)?;
        validate_hud_poll_interval(self.hud_poll_interval_ms)?;
        validate_audio_level(self.mic_gain, MAX_MIC_GAIN)?;
        validate_audio_level(self.speaker_volume, MAX_SPEAKER_VOLUME)?;
        validate_ptt_key(&self.ptt_key)?;
        for proc_name in &self.allowed_write_processes {
            validate_process_name(proc_name)?;
        }
        Ok(())
    }

    /// Returns `true` if all URLs and range constraints are valid.
    pub fn is_valid(&self) -> bool {
        self.validate().is_ok()
    }

    /// Formats the `Authorization: Bearer <token>` header string if an auth token is present.
    pub fn bearer_auth_header(&self) -> Option<String> {
        self.auth_token.as_ref().map(|t| format!("Bearer {t}"))
    }

    /// Returns `true` if an authentication token is configured.
    pub fn has_auth_token(&self) -> bool {
        self.auth_token.is_some()
    }

    /// Returns a reference to the raw secret authentication token, if any.
    pub fn raw_auth_token(&self) -> Option<&str> {
        self.auth_token.as_deref()
    }

    /// Returns a safe wrapped `SecretToken` if an auth token is set.
    pub fn secret_token(&self) -> Option<SecretToken> {
        self.auth_token.clone().map(SecretToken::new)
    }

    /// Builder method to override the voice gateway URL.
    pub fn with_voice_gateway_url(mut self, url: impl Into<String>) -> Self {
        self.voice_gateway_url = url.into();
        self
    }

    /// Builder method to override the API URL.
    pub fn with_api_url(mut self, url: impl Into<String>) -> Self {
        self.api_url = url.into();
        self
    }

    /// Builder method to set or update the authentication token.
    pub fn with_auth_token(mut self, token: impl Into<String>) -> Self {
        let t = token.into().trim().to_string();
        self.auth_token = if t.is_empty() { None } else { Some(t) };
        self
    }

    /// Builder method to clear the authentication token.
    pub fn without_auth_token(mut self) -> Self {
        self.auth_token = None;
        self
    }

    /// Builder method to override the GPU PSU cap in watts.
    ///
    /// Values rejected by [`validate_gpu_psu_cap`] (non-finite or outside
    /// `MIN_SAFE_GPU_PSU_CAP_W..=MAX_SAFE_GPU_PSU_CAP_W`) are ignored (Q1-08).
    pub fn with_gpu_psu_cap_w(mut self, cap: f32) -> Self {
        if validate_gpu_psu_cap(cap).is_ok() {
            self.gpu_psu_cap_w = cap;
        }
        self
    }

    /// Builder method to override HUD polling interval in milliseconds.
    pub fn with_hud_poll_interval_ms(mut self, interval_ms: u64) -> Self {
        self.hud_poll_interval_ms = interval_ms;
        self
    }

    /// Builder method to override default microphone mode.
    pub fn with_mic_mode(mut self, mode: MicModeKind) -> Self {
        self.mic_mode = mode;
        self
    }

    /// Builder method to override audio input device name.
    pub fn with_audio_device(mut self, device: impl Into<String>) -> Self {
        let d = device.into().trim().to_string();
        self.audio_device = if d.is_empty() { None } else { Some(d) };
        self
    }

    /// Builder method to clear audio input device name (reverting to system default).
    pub fn without_audio_device(mut self) -> Self {
        self.audio_device = None;
        self
    }

    /// Builder method to override audio output playback device name.
    pub fn with_audio_output_device(mut self, device: impl Into<String>) -> Self {
        let d = device.into().trim().to_string();
        self.audio_output_device = if d.is_empty() { None } else { Some(d) };
        self
    }

    /// Builder method to clear audio output device name (reverting to system default).
    pub fn without_audio_output_device(mut self) -> Self {
        self.audio_output_device = None;
        self
    }

    /// Builder method to override the default voice name.
    pub fn with_voice_name(mut self, name: impl Into<String>) -> Self {
        self.voice_name = name.into();
        self
    }

    /// Builder method to override the active locale.
    pub fn with_locale(mut self, locale: Locale) -> Self {
        self.locale = locale;
        self
    }

    /// Builder method to override the Push-to-Talk hotkey.
    pub fn with_ptt_key(mut self, key: impl Into<String>) -> Self {
        self.ptt_key = key.into();
        self
    }

    /// Builder method to override the visual theme mode.
    pub fn with_theme_mode(mut self, mode: ThemeMode) -> Self {
        self.theme_mode = mode;
        self
    }

    /// Builder method to override microphone input gain (clamped/validated).
    pub fn with_mic_gain(mut self, gain: f32) -> Self {
        if validate_audio_level(gain, MAX_MIC_GAIN).is_ok() {
            self.mic_gain = gain;
        }
        self
    }

    /// Builder method to override speaker output volume (clamped/validated).
    pub fn with_speaker_volume(mut self, volume: f32) -> Self {
        if validate_audio_level(volume, MAX_SPEAKER_VOLUME).is_ok() {
            self.speaker_volume = volume;
        }
        self
    }

    /// Builder method to toggle acoustic echo ducking.
    pub fn with_echo_ducking(mut self, enabled: bool) -> Self {
        self.echo_ducking = enabled;
        self
    }

    /// Builder method to toggle background / system-tray mode on window close.
    pub fn with_run_in_background(mut self, enabled: bool) -> Self {
        self.run_in_background = enabled;
        self
    }

    /// Serializes non-secret settings to pure-Rust flat TOML (LF line endings).
    ///
    /// Never writes `auth_token` and strips any URL `userinfo@`, `?query`, or `#fragment`.
    pub fn to_settings_toml(&self) -> String {
        let mut out = String::new();
        out.push_str("# OrionXn GPUI Desktop Settings (secrets are never persisted)\n");
        out.push_str(&format!("theme_mode = \"{}\"\n", self.theme_mode.as_str()));
        out.push_str(&format!("locale = \"{}\"\n", self.locale.as_str()));
        out.push_str(&format!(
            "voice_name = \"{}\"\n",
            escape_toml_string(&self.voice_name)
        ));
        out.push_str(&format!("mic_mode = \"{}\"\n", self.mic_mode.as_str()));
        out.push_str(&format!("mic_gain = {:.3}\n", self.mic_gain));
        out.push_str(&format!("speaker_volume = {:.3}\n", self.speaker_volume));
        out.push_str(&format!("echo_ducking = {}\n", self.echo_ducking));
        out.push_str(&format!(
            "ptt_key = \"{}\"\n",
            escape_toml_string(&self.ptt_key)
        ));
        out.push_str(&format!("gpu_psu_cap_w = {:.1}\n", self.gpu_psu_cap_w));
        out.push_str(&format!(
            "hud_poll_interval_ms = {}\n",
            self.hud_poll_interval_ms
        ));
        out.push_str(&format!("toasts_enabled = {}\n", self.toasts_enabled));
        out.push_str(&format!("run_in_background = {}\n", self.run_in_background));
        out.push_str(&format!(
            "voice_gateway_url = \"{}\"\n",
            escape_toml_string(&strip_url_secrets(&self.voice_gateway_url))
        ));
        out.push_str(&format!(
            "api_url = \"{}\"\n",
            escape_toml_string(&strip_url_secrets(&self.api_url))
        ));
        if let Some(dev) = &self.audio_device {
            out.push_str(&format!("audio_device = \"{}\"\n", escape_toml_string(dev)));
        }
        if let Some(dev) = &self.audio_output_device {
            out.push_str(&format!(
                "audio_output_device = \"{}\"\n",
                escape_toml_string(dev)
            ));
        }
        let procs: Vec<String> = self
            .allowed_write_processes
            .iter()
            .map(|p| format!("\"{}\"", escape_toml_string(p)))
            .collect();
        out.push_str(&format!(
            "allowed_write_processes = [{}]\n",
            procs.join(", ")
        ));
        out
    }

    /// Parses flat `settings.toml` content into a validated `DesktopConfig` (never loads secrets).
    pub fn from_settings_toml(raw: &str) -> Result<Self, ConfigValidationError> {
        let mut cfg = Self::default();
        for (key, val) in parse_flat_toml_entries(raw)? {
            match key.as_str() {
                "auth_token" => {} // Never load secrets from disk.
                "theme_mode" => {
                    cfg.theme_mode = ThemeMode::from_str_loose(&parse_toml_string(&val)?)
                }
                "locale" => cfg.locale = Locale::from_str_loose(&parse_toml_string(&val)?),
                "voice_name" => cfg.voice_name = parse_toml_string(&val)?,
                "mic_mode" => cfg.mic_mode = MicModeKind::from_str_loose(&parse_toml_string(&val)?),
                "mic_gain" => cfg.mic_gain = parse_toml_f32(&val, &key)?,
                "speaker_volume" => cfg.speaker_volume = parse_toml_f32(&val, &key)?,
                "echo_ducking" => cfg.echo_ducking = parse_toml_bool(&val, &key)?,
                "ptt_key" => cfg.ptt_key = parse_toml_string(&val)?,
                "gpu_psu_cap_w" => cfg.gpu_psu_cap_w = parse_toml_f32(&val, &key)?,
                "hud_poll_interval_ms" => cfg.hud_poll_interval_ms = parse_toml_u64(&val, &key)?,
                "toasts_enabled" => cfg.toasts_enabled = parse_toml_bool(&val, &key)?,
                "run_in_background" => cfg.run_in_background = parse_toml_bool(&val, &key)?,
                "voice_gateway_url" => {
                    cfg.voice_gateway_url = strip_url_secrets(&parse_toml_string(&val)?)
                }
                "api_url" => cfg.api_url = strip_url_secrets(&parse_toml_string(&val)?),
                "audio_device" => {
                    let s = parse_toml_string(&val)?;
                    cfg.audio_device = (!s.trim().is_empty()).then_some(s);
                }
                "audio_output_device" => {
                    let s = parse_toml_string(&val)?;
                    cfg.audio_output_device = (!s.trim().is_empty()).then_some(s);
                }
                "allowed_write_processes" => {
                    let items = parse_toml_string_array(&val)?;
                    let mut normalized = Vec::with_capacity(items.len());
                    for item in items {
                        let valid = validate_process_name(&item)?;
                        if !normalized.contains(&valid) {
                            normalized.push(valid);
                        }
                    }
                    cfg.allowed_write_processes = normalized;
                }
                _ => {} // Forward-compatible: ignore unknown keys.
            }
        }
        cfg.validate()?;
        Ok(cfg)
    }

    /// Loads `settings.toml` from `path` (if present) and applies environment variable overrides.
    pub fn load_from_path_with_env(path: &std::path::Path) -> Result<Self, ConfigValidationError> {
        Self::load_from_path_with_lookup(path, |k| std::env::var(k).ok())
    }

    /// Deterministic loader reading `settings.toml` from `path` and applying `lookup` overrides.
    pub fn load_from_path_with_lookup<F>(
        path: &std::path::Path,
        lookup: F,
    ) -> Result<Self, ConfigValidationError>
    where
        F: Fn(&str) -> Option<String>,
    {
        let base = match std::fs::read_to_string(path) {
            Ok(raw) => Self::from_settings_toml(&raw)?,
            Err(e) if e.kind() == std::io::ErrorKind::NotFound => Self::default(),
            Err(e) => {
                return Err(ConfigValidationError::InvalidSettingsToml(format!(
                    "Failed to read {}: {e}",
                    path.display()
                )));
            }
        };
        Ok(base.apply_env_lookup(lookup))
    }

    /// Atomically writes `settings.toml` via `<path>.tmp` + `rename` without persisting secrets.
    pub fn save_atomic(&self, path: &std::path::Path) -> std::io::Result<()> {
        if let Some(parent) = path.parent()
            && !parent.as_os_str().is_empty()
        {
            std::fs::create_dir_all(parent)?;
        }
        let mut tmp_os = path.as_os_str().to_os_string();
        tmp_os.push(".tmp");
        let tmp_path = std::path::PathBuf::from(tmp_os);

        let content = self.to_settings_toml();
        std::fs::write(&tmp_path, content.as_bytes())?;
        if let Err(e) = std::fs::rename(&tmp_path, path) {
            let _ = std::fs::remove_file(&tmp_path);
            return Err(e);
        }
        Ok(())
    }
}

fn parse_bool_loose(raw: &str, default_true: bool) -> bool {
    let lower = raw.trim().to_ascii_lowercase();
    if default_true {
        !matches!(lower.as_str(), "0" | "false" | "no" | "off")
    } else {
        matches!(lower.as_str(), "1" | "true" | "yes" | "on")
    }
}

fn strip_url_secrets(url: &str) -> String {
    let trimmed = url.trim();
    let Some((scheme, rest)) = trimmed.split_once("://") else {
        return trimmed.split(['?', '#']).next().unwrap_or("").to_string();
    };
    let without_query = rest.split(['?', '#']).next().unwrap_or("");
    let (authority, path_tail) = match without_query.find('/') {
        Some(idx) => (&without_query[..idx], &without_query[idx..]),
        None => (without_query, ""),
    };
    let clean_authority = match authority.rsplit_once('@') {
        Some((_, host_port)) => host_port,
        None => authority,
    };
    format!("{scheme}://{clean_authority}{path_tail}")
}

fn escape_toml_string(s: &str) -> String {
    let mut out = String::with_capacity(s.len());
    for ch in s.chars() {
        match ch {
            '\\' => out.push_str("\\\\"),
            '"' => out.push_str("\\\""),
            '\n' => out.push_str("\\n"),
            '\r' => out.push_str("\\r"),
            '\t' => out.push_str("\\t"),
            c if c.is_control() => {}
            c => out.push(c),
        }
    }
    out
}

fn strip_toml_comment(line: &str) -> &str {
    let mut in_double = false;
    let mut in_single = false;
    let mut escaped = false;
    for (idx, ch) in line.char_indices() {
        if escaped {
            escaped = false;
            continue;
        }
        if in_double {
            if ch == '\\' {
                escaped = true;
            } else if ch == '"' {
                in_double = false;
            }
        } else if in_single {
            if ch == '\'' {
                in_single = false;
            }
        } else {
            match ch {
                '"' => in_double = true,
                '\'' => in_single = true,
                '#' => return &line[..idx],
                _ => {}
            }
        }
    }
    line
}

fn bracket_balance_delta(s: &str) -> isize {
    let mut delta: isize = 0;
    let mut in_double = false;
    let mut in_single = false;
    let mut escaped = false;
    for ch in s.chars() {
        if escaped {
            escaped = false;
            continue;
        }
        if in_double {
            if ch == '\\' {
                escaped = true;
            } else if ch == '"' {
                in_double = false;
            }
        } else if in_single {
            if ch == '\'' {
                in_single = false;
            }
        } else {
            match ch {
                '"' => in_double = true,
                '\'' => in_single = true,
                '[' => delta += 1,
                ']' => delta -= 1,
                _ => {}
            }
        }
    }
    delta
}

fn parse_flat_toml_entries(raw: &str) -> Result<Vec<(String, String)>, ConfigValidationError> {
    let mut entries = Vec::new();
    let mut pending_key: Option<String> = None;
    let mut pending_val = String::new();
    let mut bracket_depth: isize = 0;

    for (line_idx, raw_line) in raw.lines().enumerate() {
        let clean = strip_toml_comment(raw_line).trim();
        if clean.is_empty() {
            continue;
        }
        if let Some(key) = pending_key.take() {
            pending_val.push(' ');
            pending_val.push_str(clean);
            bracket_depth += bracket_balance_delta(clean);
            if bracket_depth <= 0 {
                entries.push((key, pending_val.trim().to_string()));
                pending_val.clear();
                bracket_depth = 0;
            } else {
                pending_key = Some(key);
            }
            continue;
        }
        if clean.starts_with('[') && clean.ends_with(']') {
            continue;
        }
        let Some((k, v)) = clean.split_once('=') else {
            return Err(ConfigValidationError::InvalidSettingsToml(format!(
                "Line {}: expected key = value",
                line_idx + 1
            )));
        };
        let key = k.trim().to_string();
        let val = v.trim();
        let delta = bracket_balance_delta(val);
        if val.starts_with('[') && delta > 0 {
            pending_key = Some(key);
            pending_val = val.to_string();
            bracket_depth = delta;
        } else {
            entries.push((key, val.to_string()));
        }
    }

    if pending_key.is_some() {
        return Err(ConfigValidationError::InvalidSettingsToml(
            "Unterminated array in settings.toml".to_string(),
        ));
    }
    Ok(entries)
}

fn parse_toml_string(val: &str) -> Result<String, ConfigValidationError> {
    let t = val.trim();
    if let Some(inner) = t.strip_prefix('"').and_then(|s| s.strip_suffix('"')) {
        let mut out = String::with_capacity(inner.len());
        let mut chars = inner.chars();
        while let Some(c) = chars.next() {
            if c != '\\' {
                out.push(c);
                continue;
            }
            match chars.next() {
                Some('\\') => out.push('\\'),
                Some('"') => out.push('"'),
                Some('n') => out.push('\n'),
                Some('r') => out.push('\r'),
                Some('t') => out.push('\t'),
                Some(other) => {
                    return Err(ConfigValidationError::InvalidSettingsToml(format!(
                        "Unsupported escape \\{other}"
                    )));
                }
                None => {
                    return Err(ConfigValidationError::InvalidSettingsToml(
                        "Trailing backslash in string".to_string(),
                    ));
                }
            }
        }
        return Ok(out);
    }
    if let Some(inner) = t.strip_prefix('\'').and_then(|s| s.strip_suffix('\'')) {
        return Ok(inner.to_string());
    }
    Err(ConfigValidationError::InvalidSettingsToml(format!(
        "Expected string value, got {t}"
    )))
}

fn parse_toml_f32(val: &str, key: &str) -> Result<f32, ConfigValidationError> {
    val.trim().parse::<f32>().map_err(|_| {
        ConfigValidationError::InvalidSettingsToml(format!("Invalid float for '{key}': {val}"))
    })
}

fn parse_toml_u64(val: &str, key: &str) -> Result<u64, ConfigValidationError> {
    val.trim().parse::<u64>().map_err(|_| {
        ConfigValidationError::InvalidSettingsToml(format!("Invalid integer for '{key}': {val}"))
    })
}

fn parse_toml_bool(val: &str, key: &str) -> Result<bool, ConfigValidationError> {
    match val.trim() {
        "true" => Ok(true),
        "false" => Ok(false),
        _ => Err(ConfigValidationError::InvalidSettingsToml(format!(
            "Invalid boolean for '{key}': {val}"
        ))),
    }
}

fn parse_toml_string_array(val: &str) -> Result<Vec<String>, ConfigValidationError> {
    let t = val.trim();
    let Some(inner) = t.strip_prefix('[').and_then(|s| s.strip_suffix(']')) else {
        return Err(ConfigValidationError::InvalidSettingsToml(format!(
            "Expected array, got {t}"
        )));
    };
    let mut items = Vec::new();
    let mut start = 0usize;
    let mut in_double = false;
    let mut in_single = false;
    let mut escaped = false;
    for (idx, ch) in inner.char_indices() {
        if escaped {
            escaped = false;
            continue;
        }
        if in_double {
            if ch == '\\' {
                escaped = true;
            } else if ch == '"' {
                in_double = false;
            }
        } else if in_single {
            if ch == '\'' {
                in_single = false;
            }
        } else {
            match ch {
                '"' => in_double = true,
                '\'' => in_single = true,
                ',' => {
                    let elem = inner[start..idx].trim();
                    if !elem.is_empty() {
                        items.push(parse_toml_string(elem)?);
                    }
                    start = idx + 1;
                }
                _ => {}
            }
        }
    }
    let tail = inner[start..].trim();
    if !tail.is_empty() {
        items.push(parse_toml_string(tail)?);
    }
    Ok(items)
}
