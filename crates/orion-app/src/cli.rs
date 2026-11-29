//! Command-line argument parser for OrionXn GPUI Desktop HUD.

use clap::Parser;
use orion_config::config::{DesktopConfig, validate_gpu_psu_cap};
use orion_config::i18n::{Locale, MicModeKind};

/// Command-line arguments for launching the OrionXn GPUI HUD client.
#[derive(Parser, Debug, Clone, PartialEq)]
#[command(name = "orion-app", about = "OrionXn — HUD de escritorio", version)]
pub struct CliArgs {
    /// Run with simulated data without connecting to external voice gateway or HTTP API
    #[arg(long, default_value_t = false)]
    pub mock: bool,

    /// WebSocket URL for voice gateway (e.g. ws://127.0.0.1:8765/ws/voice)
    #[arg(long)]
    pub gateway_url: Option<String>,

    /// Base HTTP URL for Orion backend API (e.g. http://127.0.0.1:5050)
    #[arg(long)]
    pub api_url: Option<String>,

    /// Voice preset name (e.g. Fenrir, Puck, Charon, Aoede)
    #[arg(long)]
    pub voice: Option<String>,

    /// UI and prompt locale ("es" or "en")
    #[arg(long)]
    pub locale: Option<String>,

    /// Initial microphone listening mode ("continuous", "ptt", or "muted")
    #[arg(long)]
    pub mic_mode: Option<String>,

    /// GPU PSU wattage safety cap threshold (default 270.0W for RTX 3080 Ti)
    #[arg(long)]
    pub gpu_cap: Option<f32>,

    /// Explicit executable names allowed as write destinations (replaces env if passed)
    #[arg(long = "allow-write-process", value_name = "EXE")]
    pub allow_write_processes: Vec<String>,

    /// Disable native desktop toast notifications
    #[arg(long, default_value_t = false)]
    pub no_toasts: bool,

    /// Start minimized to the Windows system tray when background mode is enabled
    #[arg(long, default_value_t = false)]
    pub start_minimized: bool,

    /// Disable background/system-tray mode so closing the HUD exits the application
    #[arg(long, default_value_t = false)]
    pub no_background: bool,
}

impl CliArgs {
    /// Overrides fields in the given `DesktopConfig` using provided CLI arguments.
    pub fn apply_to_config(&self, config: &mut DesktopConfig) {
        if let Some(gw) = &self.gateway_url {
            let trimmed = gw.trim();
            if !trimmed.is_empty() {
                config.voice_gateway_url = trimmed.to_string();
            }
        }

        if let Some(api) = &self.api_url {
            let trimmed = api.trim();
            if !trimmed.is_empty() {
                config.api_url = trimmed.to_string();
            }
        }

        if let Some(voice) = &self.voice {
            let trimmed = voice.trim();
            if !trimmed.is_empty() {
                config.voice_name = trimmed.to_string();
            }
        }

        if let Some(loc) = &self.locale {
            let trimmed = loc.trim().to_ascii_lowercase();
            if trimmed == "es" || trimmed == "es-es" || trimmed == "spanish" {
                config.locale = Locale::Es;
            } else if trimmed == "en" || trimmed == "en-us" || trimmed == "english" {
                config.locale = Locale::En;
            }
        }

        if let Some(mode) = &self.mic_mode {
            let trimmed = mode.trim().to_ascii_lowercase();
            if trimmed == "continuous" {
                config.mic_mode = MicModeKind::Continuous;
            } else if trimmed == "ptt" || trimmed == "push-to-talk" || trimmed == "pushtotalk" {
                config.mic_mode = MicModeKind::PushToTalk;
            } else if trimmed == "muted" || trimmed == "mute" {
                config.mic_mode = MicModeKind::Muted;
            }
        }

        // Out-of-range or non-finite caps are ignored (`validate_gpu_psu_cap`, FIX-1).
        if let Some(cap) = self.gpu_cap
            && validate_gpu_psu_cap(cap).is_ok()
        {
            config.gpu_psu_cap_w = cap;
        }

        if !self.allow_write_processes.is_empty() {
            let mut merged = Vec::new();
            for raw in &self.allow_write_processes {
                for item in orion_config::parse_process_list(raw) {
                    if !merged.contains(&item) {
                        merged.push(item);
                    }
                }
            }
            config.allowed_write_processes = merged;
        }

        if self.no_toasts {
            config.toasts_enabled = false;
        }

        if self.no_background {
            config.run_in_background = false;
        }
    }
}
