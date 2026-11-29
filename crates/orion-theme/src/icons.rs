//! Embedded Lucide SVG icons (ISC license, 1.75 px stroke) and GPUI `AssetSource`.

use std::borrow::Cow;

use gpui::{AssetSource, Result, SharedString};

/// Typed catalog of every Lucide icon rendered in the OrionXn HUD.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum HudIcon {
    Mic,
    MicOff,
    Square,
    AudioLines,
    Globe,
    Cpu,
    Target,
    Coffee,
    Flame,
    BatteryLow,
    ShieldAlert,
    Sparkles,
    HeartHandshake,
    CircleHelp,
    Shield,
    Monitor,
    Keyboard,
    AppWindow,
    Compass,
    Ban,
    Activity,
    Terminal,
}

impl HudIcon {
    /// Asset path passed to `gpui::svg().path(...)`.
    pub const fn path(self) -> &'static str {
        match self {
            Self::Mic => "icons/mic.svg",
            Self::MicOff => "icons/mic-off.svg",
            Self::Square => "icons/square.svg",
            Self::AudioLines => "icons/audio-lines.svg",
            Self::Globe => "icons/globe.svg",
            Self::Cpu => "icons/cpu.svg",
            Self::Target => "icons/target.svg",
            Self::Coffee => "icons/coffee.svg",
            Self::Flame => "icons/flame.svg",
            Self::BatteryLow => "icons/battery-low.svg",
            Self::ShieldAlert => "icons/shield-alert.svg",
            Self::Sparkles => "icons/sparkles.svg",
            Self::HeartHandshake => "icons/heart-handshake.svg",
            Self::CircleHelp => "icons/circle-help.svg",
            Self::Shield => "icons/shield.svg",
            Self::Monitor => "icons/monitor.svg",
            Self::Keyboard => "icons/keyboard.svg",
            Self::AppWindow => "icons/app-window.svg",
            Self::Compass => "icons/compass.svg",
            Self::Ban => "icons/ban.svg",
            Self::Activity => "icons/activity.svg",
            Self::Terminal => "icons/terminal.svg",
        }
    }

    /// Embedded SVG bytes for this icon.
    pub const fn bytes(self) -> &'static [u8] {
        match self {
            Self::Mic => include_bytes!("../assets/icons/mic.svg"),
            Self::MicOff => include_bytes!("../assets/icons/mic-off.svg"),
            Self::Square => include_bytes!("../assets/icons/square.svg"),
            Self::AudioLines => include_bytes!("../assets/icons/audio-lines.svg"),
            Self::Globe => include_bytes!("../assets/icons/globe.svg"),
            Self::Cpu => include_bytes!("../assets/icons/cpu.svg"),
            Self::Target => include_bytes!("../assets/icons/target.svg"),
            Self::Coffee => include_bytes!("../assets/icons/coffee.svg"),
            Self::Flame => include_bytes!("../assets/icons/flame.svg"),
            Self::BatteryLow => include_bytes!("../assets/icons/battery-low.svg"),
            Self::ShieldAlert => include_bytes!("../assets/icons/shield-alert.svg"),
            Self::Sparkles => include_bytes!("../assets/icons/sparkles.svg"),
            Self::HeartHandshake => include_bytes!("../assets/icons/heart-handshake.svg"),
            Self::CircleHelp => include_bytes!("../assets/icons/circle-help.svg"),
            Self::Shield => include_bytes!("../assets/icons/shield.svg"),
            Self::Monitor => include_bytes!("../assets/icons/monitor.svg"),
            Self::Keyboard => include_bytes!("../assets/icons/keyboard.svg"),
            Self::AppWindow => include_bytes!("../assets/icons/app-window.svg"),
            Self::Compass => include_bytes!("../assets/icons/compass.svg"),
            Self::Ban => include_bytes!("../assets/icons/ban.svg"),
            Self::Activity => include_bytes!("../assets/icons/activity.svg"),
            Self::Terminal => include_bytes!("../assets/icons/terminal.svg"),
        }
    }

    /// Complete catalog for automated asset integrity tests.
    pub const fn all() -> &'static [Self] {
        &[
            Self::Mic,
            Self::MicOff,
            Self::Square,
            Self::AudioLines,
            Self::Globe,
            Self::Cpu,
            Self::Target,
            Self::Coffee,
            Self::Flame,
            Self::BatteryLow,
            Self::ShieldAlert,
            Self::Sparkles,
            Self::HeartHandshake,
            Self::CircleHelp,
            Self::Shield,
            Self::Monitor,
            Self::Keyboard,
            Self::AppWindow,
            Self::Compass,
            Self::Ban,
            Self::Activity,
            Self::Terminal,
        ]
    }
}

/// Zero-IO in-memory `AssetSource` serving embedded Lucide SVGs to GPUI `svg()`.
#[derive(Debug, Clone, Copy, Default)]
pub struct OrionAssets;

impl AssetSource for OrionAssets {
    fn load(&self, path: &str) -> Result<Option<Cow<'static, [u8]>>> {
        let found = HudIcon::all()
            .iter()
            .find(|icon| icon.path() == path)
            .map(|icon| Cow::Borrowed(icon.bytes()));
        Ok(found)
    }

    fn list(&self, path: &str) -> Result<Vec<SharedString>> {
        let prefix = path.trim_end_matches('/');
        let items = HudIcon::all()
            .iter()
            .filter(|icon| prefix.is_empty() || icon.path().starts_with(prefix))
            .map(|icon| SharedString::from(icon.path()))
            .collect();
        Ok(items)
    }
}
