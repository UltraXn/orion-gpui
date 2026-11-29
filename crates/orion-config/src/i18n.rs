use serde::{Deserialize, Serialize};

/// Supported interface and voice prompt languages.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Default, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum Locale {
    /// Spanish (Default for Orion)
    #[default]
    Es,
    /// English
    En,
}

impl Locale {
    /// Returns the ISO 639-1 language code ("es" or "en").
    pub const fn as_str(&self) -> &'static str {
        match self {
            Self::Es => "es",
            Self::En => "en",
        }
    }

    /// Returns human-readable display name for language switchers.
    pub const fn display_name(&self) -> &'static str {
        match self {
            Self::Es => "Español",
            Self::En => "English",
        }
    }

    /// Toggles between Spanish and English.
    pub const fn toggle(&self) -> Self {
        match self {
            Self::Es => Self::En,
            Self::En => Self::Es,
        }
    }

    /// Loose string parser supporting language codes, tags and common names.
    pub fn from_str_loose(s: &str) -> Self {
        let normalized = s.trim().to_lowercase();
        match normalized.as_str() {
            "en" | "en-us" | "en_us" | "en-gb" | "en_gb" | "english" => Self::En,
            _ => Self::Es,
        }
    }
}

/// The 7 canonical emotional mood types from `mood_engine.py`.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[serde(rename_all = "UPPERCASE")]
pub enum MoodKind {
    Focus,
    Chill,
    Sarcastic,
    Exhausted,
    Sentinel,
    Creative,
    Support,
}

impl MoodKind {
    pub const fn as_str(&self) -> &'static str {
        match self {
            Self::Focus => "FOCUS",
            Self::Chill => "CHILL",
            Self::Sarcastic => "SARCASTIC",
            Self::Exhausted => "EXHAUSTED",
            Self::Sentinel => "SENTINEL",
            Self::Creative => "CREATIVE",
            Self::Support => "SUPPORT",
        }
    }

    pub fn from_str_loose(s: &str) -> Option<Self> {
        let normalized = s.trim().to_uppercase();
        match normalized.as_str() {
            "FOCUS" | "ENFOCADO" | "HACKER" => Some(Self::Focus),
            "CHILL" | "RELAJADO" | "TABERNA" => Some(Self::Chill),
            "SARCASTIC" | "SARCASTICO" | "SARCÁSTICO" | "TROLL" => Some(Self::Sarcastic),
            "EXHAUSTED" | "AGOTADO" | "LOW_BATTERY" => Some(Self::Exhausted),
            "SENTINEL" | "CENTINELA" | "ALERTA" | "DMS" => Some(Self::Sentinel),
            "CREATIVE" | "CREATIVO" | "FILOSOFICO" | "FILOSÓFICO" => Some(Self::Creative),
            "SUPPORT" | "SOPORTE" | "CONFIDENTE" | "SPARRING" => Some(Self::Support),
            _ => None,
        }
    }
}

/// Network and gateway connection states.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum ConnectionStateKind {
    Disconnected,
    Connecting,
    Connected,
    Reconnecting,
    Error,
    Offline,
}

impl ConnectionStateKind {
    pub const fn as_str(&self) -> &'static str {
        match self {
            Self::Disconnected => "disconnected",
            Self::Connecting => "connecting",
            Self::Connected => "connected",
            Self::Reconnecting => "reconnecting",
            Self::Error => "error",
            Self::Offline => "offline",
        }
    }

    pub fn from_str_loose(s: &str) -> Self {
        let normalized = s.trim().to_lowercase();
        match normalized.as_str() {
            "connected" | "conectado" => Self::Connected,
            "connecting" | "conectando" => Self::Connecting,
            "reconnecting" | "reconectando" => Self::Reconnecting,
            "error" | "failed" | "fallido" => Self::Error,
            "offline" | "desconectado_degradado" => Self::Offline,
            _ => Self::Disconnected,
        }
    }
}

/// Microphone capture and audio gating modes.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum MicModeKind {
    Continuous,
    PushToTalk,
    Muted,
}

impl MicModeKind {
    pub const fn as_str(&self) -> &'static str {
        match self {
            Self::Continuous => "continuous",
            Self::PushToTalk => "push_to_talk",
            Self::Muted => "muted",
        }
    }

    pub fn from_str_loose(s: &str) -> Self {
        let normalized = s.trim().to_lowercase();
        match normalized.as_str() {
            "ptt" | "push_to_talk" | "pushtotalk" | "pulsar" => Self::PushToTalk,
            "muted" | "mute" | "silenciado" | "silencio" => Self::Muted,
            _ => Self::Continuous,
        }
    }
}

/// Type-safe, symmetric catalog of every localizable string in Orion HUD.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum I18nKey {
    // Window & Global Shell
    WindowTitle,
    AppSubtitle,
    Status,
    Language,
    AudioLevel,
    Close,
    Minimize,
    Expand,
    Collapse,
    Settings,

    // Connection States
    ConnectionDisconnected,
    ConnectionConnecting,
    ConnectionConnected,
    ConnectionReconnecting,
    ConnectionError,
    ConnectionOffline,

    // Voice & Mic Modes
    MicContinuous,
    MicPushToTalk,
    MicMuted,
    MicListening,
    MicSpeaking,
    InterruptButton,
    InterruptTooltip,
    VoiceSelectorLabel,
    VoicePresetFenrir,
    VoicePresetPuck,
    VoicePresetCharon,
    VoicePresetKore,
    VoicePresetAoede,

    // GPU Hardware Telemetry & 270W Safe Cap
    GpuPanelTitle,
    GpuTemp,
    GpuPowerDraw,
    GpuPsuCapAlert,
    GpuPsuCapWarning,
    GpuPsuCapNominal,
    GpuVram,
    GpuVramUsed,
    GpuUtil,
    GpuSourceLocal,
    GpuSourceRemote,
    GpuUnavailable,

    // Mood States (All 7 variants)
    MoodFocusName,
    MoodFocusSubtitle,
    MoodFocusDescription,

    MoodChillName,
    MoodChillSubtitle,
    MoodChillDescription,

    MoodSarcasticName,
    MoodSarcasticSubtitle,
    MoodSarcasticDescription,

    MoodExhaustedName,
    MoodExhaustedSubtitle,
    MoodExhaustedDescription,

    MoodSentinelName,
    MoodSentinelSubtitle,
    MoodSentinelDescription,

    MoodCreativeName,
    MoodCreativeSubtitle,
    MoodCreativeDescription,

    MoodSupportName,
    MoodSupportSubtitle,
    MoodSupportDescription,

    // Mood Variables
    MoodEnergy,
    MoodPatience,
    MoodSarcasm,
    MoodManualOverride,
    MoodAutomatic,

    // Live Tools & Events Console & Transcripts
    ConsoleTitle,
    ConsoleLiveTranscription,
    ConsoleToolFeed,
    ConsoleAutoScroll,
    ConsoleClearLogs,
    ConsoleUserLabel,
    ConsoleOrionLabel,
    ConsoleStatusSuccess,
    ConsoleStatusBlocked,
    ConsoleStatusPending,
    ConsoleStatusRunning,
    ConsoleEmptyFeed,
    ConsoleEmptyTranscript,

    // OS Computer-Use & Safety Dialogs
    OsDrawerTitle,
    OsActiveWindows,
    OsUiTreeInspector,
    OsActionConfirmationTitle,
    OsActionConfirmationPrompt,
    OsActionApprove,
    OsActionDeny,
    OsActionBlockedPolicy,
    OsActionDryRunMode,
    OsActionTarget,
    OsActionWindow,
    OsActionHotkey,
    OsDangerousChordBlocked,
    OsPasswordFieldBlocked,
    OsUacElevationBlocked,

    // Waveform Extended
    WaveformTitle,
    WaveformMicInput,
    WaveformVoiceOutput,
    WaveformRmsLevel,
    WaveformBargeInNotice,

    // Hardware Telemetry Extended
    GpuPowerLimitLabel,
    GpuPsuCapThrottleNotice,
    GpuClockSpeed,

    // Audio Devices & Polling
    MicDeviceLabel,
    AudioOutputDeviceLabel,
    HudPollIntervalLabel,

    // Console Tabs
    ConsoleTabTools,
    ConsoleTabTranscript,
    ConsoleTabOs,

    // Q1-11: GPU thermal alerts & telemetry freshness (orion-hud-telemetry)
    GpuTempCriticalAlert,
    GpuTempWarningAlert,
    GpuTempNominal,
    GpuDataStale,
    GpuDataLive,
    GpuDataNone,
    GpuCapShort,

    // Q1-11 / Q4-12: tools console (orion-hud-tools)
    ConsoleStatusFailed,
    ConsolePendingCount,
    ConsoleArgs,
    ConsoleResult,
    ConsoleArgsFormatted,
    ConsoleResultFormatted,
    ConsoleNode,
    ConsoleCaller,
    ConsoleTrace,
    OsActionKindHotkey,
    OsActionKindFocusWindow,
    OsActionKindInvokeElement,
    OsActionKindSetValue,
    OsActionKindInspectTree,
    OsActionKindListWindows,
    OsNoWindows,
    OsActive,
    OsNoTree,

    // Q4-12: app controls (orion-app)
    PttTransmitting,
    PttHoldSpace,
    MicMutedHint,
    VoxActive,
    HudBrand,
    ModeLabel,
    DrawerOpen,
    DrawerClosed,

    // Q4-12: waveform short readout labels (orion-hud-waveform)
    WaveformMicShort,
    WaveformOrionShort,

    // Q4-12: affinity labels (orion-hud-mood)
    AffinityTrust,
    AffinityPatience,
    AffinitySarcasm,
    AffinityLoyalty,

    // Q4-22: unknown mood (orion-hud-mood)
    MoodUnknownName,
    MoodUnknownSubtitle,
    MoodUnknownDescription,

    // 3.3 Port 8765 Coordination
    GatewayPortConflict,

    // Toasts (S3)
    ToastCategoryApproval,
    ToastCategoryPowerSpike,
    ToastCategoryInfo,
    ToastActionApprove,
    ToastActionDeny,
    ToastActionViewInHud,
    ToastActionDismiss,
    ToastCloseTooltip,
    ToastPowerSpikeTitle,
    ToastContextTarget,
    ToastContextRemaining,
    ToastContextOverCap,

    // HUD v2 (canon-violet-v2)
    AgoSeconds,
    HistoryWindow,
    TurnLabel,
    ApprovalCounter,
    ApprovalExpiresDenies,
    ApprovalExpired,
    FooterSession,
    FooterToolsSession,
    FooterBlocked,
    OsControlLive,
    KbdSpace,
    ToolBlockedReason,
    ConsoleStatusSimulated,
    GpuSparkCapLabel,
    LatencyLabel,

    // SettingsPanel, ThemeMode, Diagnostics & Operator Loadouts (S14 / S22)
    SettingsPanelTitle,
    SettingsSectionAppearance,
    SettingsSectionAudio,
    SettingsSectionVoicePtt,
    SettingsSectionGpuPsu,
    SettingsSectionOsControl,
    SettingsSectionDiagnostics,
    SettingsSectionLoadouts,
    SettingsThemeDark,
    SettingsThemeLight,
    SettingsSystemDefaultDevice,
    SettingsMicGain,
    SettingsSpeakerVolume,
    SettingsEchoDucking,
    SettingsTestAudio,
    SettingsListenMic2s,
    SettingsPttKey,
    SettingsPttBindPrompt,
    SettingsToastsEnabled,
    SettingsTestToast,
    SettingsApplyReconnect,
    SettingsGpuPeakSession,
    SettingsResetPeak,
    SettingsDefaultDenyZeroProcesses,
    SettingsEmergencyLockdown,
    SettingsRecentBlocked,
    SettingsLeaseOneUse,
    SettingsLease15Min,
    SettingsLease1Hour,
    SettingsLeaseSession,
    SettingsLeaseActive,
    SettingsLeaseExpired,
    SettingsCheckLinks,
    SettingsProbeHealthy,
    SettingsProbeUnreachable,
    SettingsProbeAudioLocal,
    SettingsProbeVoiceWs,
    SettingsProbeApiHttp,
    SettingsEnvOverrideBadge,
    LoadoutCoding,
    LoadoutGaming,
    LoadoutNightOps,

    // Background / System Tray Mode (S23a)
    SettingsRunInBackground,
    SettingsQuitApp,
    TrayTooltip,
    TrayShowHud,
    TrayHideHud,
    TrayToggleMute,
    TrayQuit,
    BackgroundMinimizedToastTitle,
    BackgroundMinimizedToastBody,

    // Coding Jobs & Remote Approvals (Task 6)
    CodingJobsHeader,
    CodingJobAbort,
    ApprovalSourceLocalOs,
    ApprovalSourceHarness,
    ApprovalSourceDiscord,
    ApprovalSourceUnknown,
    RemoteDecisionFailed,
}

impl I18nKey {
    /// Complete array of all keys for automated exhaustive parity testing.
    pub const fn all() -> &'static [I18nKey] {
        &[
            Self::WindowTitle,
            Self::AppSubtitle,
            Self::Status,
            Self::Language,
            Self::AudioLevel,
            Self::Close,
            Self::Minimize,
            Self::Expand,
            Self::Collapse,
            Self::Settings,
            Self::ConnectionDisconnected,
            Self::ConnectionConnecting,
            Self::ConnectionConnected,
            Self::ConnectionReconnecting,
            Self::ConnectionError,
            Self::ConnectionOffline,
            Self::MicContinuous,
            Self::MicPushToTalk,
            Self::MicMuted,
            Self::MicListening,
            Self::MicSpeaking,
            Self::InterruptButton,
            Self::InterruptTooltip,
            Self::VoiceSelectorLabel,
            Self::VoicePresetFenrir,
            Self::VoicePresetPuck,
            Self::VoicePresetCharon,
            Self::VoicePresetKore,
            Self::VoicePresetAoede,
            Self::GpuPanelTitle,
            Self::GpuTemp,
            Self::GpuPowerDraw,
            Self::GpuPsuCapAlert,
            Self::GpuPsuCapWarning,
            Self::GpuPsuCapNominal,
            Self::GpuVram,
            Self::GpuVramUsed,
            Self::GpuUtil,
            Self::GpuSourceLocal,
            Self::GpuSourceRemote,
            Self::GpuUnavailable,
            Self::MoodFocusName,
            Self::MoodFocusSubtitle,
            Self::MoodFocusDescription,
            Self::MoodChillName,
            Self::MoodChillSubtitle,
            Self::MoodChillDescription,
            Self::MoodSarcasticName,
            Self::MoodSarcasticSubtitle,
            Self::MoodSarcasticDescription,
            Self::MoodExhaustedName,
            Self::MoodExhaustedSubtitle,
            Self::MoodExhaustedDescription,
            Self::MoodSentinelName,
            Self::MoodSentinelSubtitle,
            Self::MoodSentinelDescription,
            Self::MoodCreativeName,
            Self::MoodCreativeSubtitle,
            Self::MoodCreativeDescription,
            Self::MoodSupportName,
            Self::MoodSupportSubtitle,
            Self::MoodSupportDescription,
            Self::MoodEnergy,
            Self::MoodPatience,
            Self::MoodSarcasm,
            Self::MoodManualOverride,
            Self::MoodAutomatic,
            Self::ConsoleTitle,
            Self::ConsoleLiveTranscription,
            Self::ConsoleToolFeed,
            Self::ConsoleAutoScroll,
            Self::ConsoleClearLogs,
            Self::ConsoleUserLabel,
            Self::ConsoleOrionLabel,
            Self::ConsoleStatusSuccess,
            Self::ConsoleStatusBlocked,
            Self::ConsoleStatusPending,
            Self::ConsoleStatusRunning,
            Self::ConsoleEmptyFeed,
            Self::ConsoleEmptyTranscript,
            Self::OsDrawerTitle,
            Self::OsActiveWindows,
            Self::OsUiTreeInspector,
            Self::OsActionConfirmationTitle,
            Self::OsActionConfirmationPrompt,
            Self::OsActionApprove,
            Self::OsActionDeny,
            Self::OsActionBlockedPolicy,
            Self::OsActionDryRunMode,
            Self::OsActionTarget,
            Self::OsActionWindow,
            Self::OsActionHotkey,
            Self::OsDangerousChordBlocked,
            Self::OsPasswordFieldBlocked,
            Self::OsUacElevationBlocked,
            Self::WaveformTitle,
            Self::WaveformMicInput,
            Self::WaveformVoiceOutput,
            Self::WaveformRmsLevel,
            Self::WaveformBargeInNotice,
            Self::GpuPowerLimitLabel,
            Self::GpuPsuCapThrottleNotice,
            Self::GpuClockSpeed,
            Self::MicDeviceLabel,
            Self::AudioOutputDeviceLabel,
            Self::HudPollIntervalLabel,
            Self::ConsoleTabTools,
            Self::ConsoleTabTranscript,
            Self::ConsoleTabOs,
            Self::GpuTempCriticalAlert,
            Self::GpuTempWarningAlert,
            Self::GpuTempNominal,
            Self::GpuDataStale,
            Self::GpuDataLive,
            Self::GpuDataNone,
            Self::GpuCapShort,
            Self::ConsoleStatusFailed,
            Self::ConsolePendingCount,
            Self::ConsoleArgs,
            Self::ConsoleResult,
            Self::ConsoleArgsFormatted,
            Self::ConsoleResultFormatted,
            Self::ConsoleNode,
            Self::ConsoleCaller,
            Self::ConsoleTrace,
            Self::OsActionKindHotkey,
            Self::OsActionKindFocusWindow,
            Self::OsActionKindInvokeElement,
            Self::OsActionKindSetValue,
            Self::OsActionKindInspectTree,
            Self::OsActionKindListWindows,
            Self::OsNoWindows,
            Self::OsActive,
            Self::OsNoTree,
            Self::PttTransmitting,
            Self::PttHoldSpace,
            Self::MicMutedHint,
            Self::VoxActive,
            Self::HudBrand,
            Self::ModeLabel,
            Self::DrawerOpen,
            Self::DrawerClosed,
            Self::WaveformMicShort,
            Self::WaveformOrionShort,
            Self::AffinityTrust,
            Self::AffinityPatience,
            Self::AffinitySarcasm,
            Self::AffinityLoyalty,
            Self::MoodUnknownName,
            Self::MoodUnknownSubtitle,
            Self::MoodUnknownDescription,
            Self::GatewayPortConflict,
            Self::ToastCategoryApproval,
            Self::ToastCategoryPowerSpike,
            Self::ToastCategoryInfo,
            Self::ToastActionApprove,
            Self::ToastActionDeny,
            Self::ToastActionViewInHud,
            Self::ToastActionDismiss,
            Self::ToastCloseTooltip,
            Self::ToastPowerSpikeTitle,
            Self::ToastContextTarget,
            Self::ToastContextRemaining,
            Self::ToastContextOverCap,
            Self::AgoSeconds,
            Self::HistoryWindow,
            Self::TurnLabel,
            Self::ApprovalCounter,
            Self::ApprovalExpiresDenies,
            Self::ApprovalExpired,
            Self::FooterSession,
            Self::FooterToolsSession,
            Self::FooterBlocked,
            Self::OsControlLive,
            Self::KbdSpace,
            Self::ToolBlockedReason,
            Self::ConsoleStatusSimulated,
            Self::GpuSparkCapLabel,
            Self::LatencyLabel,
            Self::SettingsPanelTitle,
            Self::SettingsSectionAppearance,
            Self::SettingsSectionAudio,
            Self::SettingsSectionVoicePtt,
            Self::SettingsSectionGpuPsu,
            Self::SettingsSectionOsControl,
            Self::SettingsSectionDiagnostics,
            Self::SettingsSectionLoadouts,
            Self::SettingsThemeDark,
            Self::SettingsThemeLight,
            Self::SettingsSystemDefaultDevice,
            Self::SettingsMicGain,
            Self::SettingsSpeakerVolume,
            Self::SettingsEchoDucking,
            Self::SettingsTestAudio,
            Self::SettingsListenMic2s,
            Self::SettingsPttKey,
            Self::SettingsPttBindPrompt,
            Self::SettingsToastsEnabled,
            Self::SettingsTestToast,
            Self::SettingsApplyReconnect,
            Self::SettingsGpuPeakSession,
            Self::SettingsResetPeak,
            Self::SettingsDefaultDenyZeroProcesses,
            Self::SettingsEmergencyLockdown,
            Self::SettingsRecentBlocked,
            Self::SettingsLeaseOneUse,
            Self::SettingsLease15Min,
            Self::SettingsLease1Hour,
            Self::SettingsLeaseSession,
            Self::SettingsLeaseActive,
            Self::SettingsLeaseExpired,
            Self::SettingsCheckLinks,
            Self::SettingsProbeHealthy,
            Self::SettingsProbeUnreachable,
            Self::SettingsProbeAudioLocal,
            Self::SettingsProbeVoiceWs,
            Self::SettingsProbeApiHttp,
            Self::SettingsEnvOverrideBadge,
            Self::LoadoutCoding,
            Self::LoadoutGaming,
            Self::LoadoutNightOps,
            Self::SettingsRunInBackground,
            Self::SettingsQuitApp,
            Self::TrayTooltip,
            Self::TrayShowHud,
            Self::TrayHideHud,
            Self::TrayToggleMute,
            Self::TrayQuit,
            Self::BackgroundMinimizedToastTitle,
            Self::BackgroundMinimizedToastBody,
            // Coding Jobs & Remote Approvals (Task 6)
            Self::CodingJobsHeader,
            Self::CodingJobAbort,
            Self::ApprovalSourceLocalOs,
            Self::ApprovalSourceHarness,
            Self::ApprovalSourceDiscord,
            Self::ApprovalSourceUnknown,
            Self::RemoteDecisionFailed,
        ]
    }

    /// Evaluates key for a specific locale.
    pub const fn lookup(&self, locale: Locale) -> &'static str {
        match (self, locale) {
            // Window & Global Shell
            (Self::WindowTitle, Locale::Es) => "OrionXn",
            (Self::WindowTitle, Locale::En) => "OrionXn",
            (Self::AppSubtitle, Locale::Es) => "Copiloto IA de Escritorio & Voz Full-Duplex",
            (Self::AppSubtitle, Locale::En) => "Desktop AI Copilot & Full-Duplex Voice",
            (Self::Status, Locale::Es) => "Estado",
            (Self::Status, Locale::En) => "Status",
            (Self::Language, Locale::Es) => "Idioma",
            (Self::Language, Locale::En) => "Language",
            (Self::AudioLevel, Locale::Es) => "Nivel de Audio",
            (Self::AudioLevel, Locale::En) => "Audio Level",
            (Self::Close, Locale::Es) => "Cerrar",
            (Self::Close, Locale::En) => "Close",
            (Self::Minimize, Locale::Es) => "Minimizar",
            (Self::Minimize, Locale::En) => "Minimize",
            (Self::Expand, Locale::Es) => "Expandir",
            (Self::Expand, Locale::En) => "Expand",
            (Self::Collapse, Locale::Es) => "Contraer",
            (Self::Collapse, Locale::En) => "Collapse",
            (Self::Settings, Locale::Es) => "Configuración",
            (Self::Settings, Locale::En) => "Settings",

            // Connection States
            (Self::ConnectionDisconnected, Locale::Es) => "Desconectado",
            (Self::ConnectionDisconnected, Locale::En) => "Disconnected",
            (Self::ConnectionConnecting, Locale::Es) => "Conectando...",
            (Self::ConnectionConnecting, Locale::En) => "Connecting...",
            (Self::ConnectionConnected, Locale::Es) => "Conectado",
            (Self::ConnectionConnected, Locale::En) => "Connected",
            (Self::ConnectionReconnecting, Locale::Es) => "Reconectando...",
            (Self::ConnectionReconnecting, Locale::En) => "Reconnecting...",
            (Self::ConnectionError, Locale::Es) => "Error de Conexión",
            (Self::ConnectionError, Locale::En) => "Connection Error",
            (Self::ConnectionOffline, Locale::Es) => "Modo Desconectado",
            (Self::ConnectionOffline, Locale::En) => "Offline Mode",

            // Voice & Mic Modes
            (Self::MicContinuous, Locale::Es) => "Escucha continua",
            (Self::MicContinuous, Locale::En) => "Continuous",
            (Self::MicPushToTalk, Locale::Es) => "Pulsar para hablar",
            (Self::MicPushToTalk, Locale::En) => "Push to talk",
            (Self::MicMuted, Locale::Es) => "Silenciado",
            (Self::MicMuted, Locale::En) => "Muted",
            (Self::MicListening, Locale::Es) => "Escuchando...",
            (Self::MicListening, Locale::En) => "Listening...",
            (Self::MicSpeaking, Locale::Es) => "OrionXn está hablando",
            (Self::MicSpeaking, Locale::En) => "OrionXn is speaking",
            (Self::InterruptButton, Locale::Es) => "Interrumpir",
            (Self::InterruptButton, Locale::En) => "Interrupt",
            (Self::InterruptTooltip, Locale::Es) => "Interrumpir la respuesta de OrionXn",
            (Self::InterruptTooltip, Locale::En) => "Interrupt OrionXn's reply",
            (Self::VoiceSelectorLabel, Locale::Es) => "Voz de OrionXn",
            (Self::VoiceSelectorLabel, Locale::En) => "OrionXn voice",
            (Self::VoicePresetFenrir, Locale::Es) => "Fenrir (Cercana y natural)",
            (Self::VoicePresetFenrir, Locale::En) => "Fenrir (Warm and natural)",
            (Self::VoicePresetPuck, Locale::Es) => "Puck (Enérgica y juvenil)",
            (Self::VoicePresetPuck, Locale::En) => "Puck (Energetic and youthful)",
            (Self::VoicePresetCharon, Locale::Es) => "Charon (Grave y solemne)",
            (Self::VoicePresetCharon, Locale::En) => "Charon (Deep and solemn)",
            (Self::VoicePresetKore, Locale::Es) => "Kore (Suave y melódica)",
            (Self::VoicePresetKore, Locale::En) => "Kore (Gentle and melodic)",
            (Self::VoicePresetAoede, Locale::Es) => "Aoede (Expresiva y vibrante)",
            (Self::VoicePresetAoede, Locale::En) => "Aoede (Expressive and vibrant)",

            // GPU Hardware Telemetry & 270W Safe Cap
            (Self::GpuPanelTitle, Locale::Es) => "Telemetría GPU (RTX 3080 Ti)",
            (Self::GpuPanelTitle, Locale::En) => "GPU Telemetry (RTX 3080 Ti)",
            (Self::GpuTemp, Locale::Es) => "Temperatura",
            (Self::GpuTemp, Locale::En) => "Temperature",
            (Self::GpuPowerDraw, Locale::Es) => "Potencia",
            (Self::GpuPowerDraw, Locale::En) => "Power",
            (Self::GpuPsuCapAlert, Locale::Es) => "Sobre el tope",
            (Self::GpuPsuCapAlert, Locale::En) => "Over cap",
            (Self::GpuPsuCapWarning, Locale::Es) => "Cerca del tope",
            (Self::GpuPsuCapWarning, Locale::En) => "Near cap",
            (Self::GpuPsuCapNominal, Locale::Es) => "Dentro del tope",
            (Self::GpuPsuCapNominal, Locale::En) => "Within cap",
            (Self::GpuVram, Locale::Es) => "Memoria VRAM",
            (Self::GpuVram, Locale::En) => "VRAM Memory",
            (Self::GpuVramUsed, Locale::Es) => "VRAM Usada",
            (Self::GpuVramUsed, Locale::En) => "VRAM Used",
            (Self::GpuUtil, Locale::Es) => "Uso",
            (Self::GpuUtil, Locale::En) => "Usage",
            (Self::GpuSourceLocal, Locale::Es) => "Rigel Local",
            (Self::GpuSourceLocal, Locale::En) => "Local Rigel",
            (Self::GpuSourceRemote, Locale::Es) => "OCI Remoto",
            (Self::GpuSourceRemote, Locale::En) => "Remote OCI",
            (Self::GpuUnavailable, Locale::Es) => "Telemetría no disponible",
            (Self::GpuUnavailable, Locale::En) => "Telemetry unavailable",

            // Mood States
            (Self::MoodFocusName, Locale::Es) => "Enfocado",
            (Self::MoodFocusName, Locale::En) => "Focus",
            (Self::MoodFocusSubtitle, Locale::Es) => "Modo ingeniero",
            (Self::MoodFocusSubtitle, Locale::En) => "Engineer mode",
            (Self::MoodFocusDescription, Locale::Es) => {
                "Respuestas cortas y técnicas; menos bromas."
            }
            (Self::MoodFocusDescription, Locale::En) => "Short, technical replies; fewer jokes.",

            (Self::MoodChillName, Locale::Es) => "Relajado",
            (Self::MoodChillName, Locale::En) => "Chill",
            (Self::MoodChillSubtitle, Locale::Es) => "Tono Taberna / Conversación Casual",
            (Self::MoodChillSubtitle, Locale::En) => "Tavern Tone / Casual Chat",
            (Self::MoodChillDescription, Locale::Es) => {
                "Conversación distendida, buena onda, anime, gaming y modismos fluidos."
            }
            (Self::MoodChillDescription, Locale::En) => {
                "Relaxed conversation, good vibes, anime, gaming, and fluid casual banter."
            }

            (Self::MoodSarcasticName, Locale::Es) => "Sarcástico",
            (Self::MoodSarcasticName, Locale::En) => "Sarcastic",
            (Self::MoodSarcasticSubtitle, Locale::Es) => "Humor Ácido & Ironía Elegante",
            (Self::MoodSarcasticSubtitle, Locale::En) => "Sharp Wit & Elegant Sarcasm",
            (Self::MoodSarcasticDescription, Locale::Es) => {
                "Troll refinado, confianza alta, remates ingeniosos y comentarios picantes."
            }
            (Self::MoodSarcasticDescription, Locale::En) => {
                "Refined teasing, high confidence, witty punchlines, and spicy banter."
            }

            (Self::MoodExhaustedName, Locale::Es) => "Agotado",
            (Self::MoodExhaustedName, Locale::En) => "Exhausted",
            (Self::MoodExhaustedSubtitle, Locale::Es) => "Batería Baja / Resumen Escueto",
            (Self::MoodExhaustedSubtitle, Locale::En) => "Low Battery / Terse Mode",
            (Self::MoodExhaustedDescription, Locale::Es) => {
                "Perezoso y monosilábico. Respuestas concisas al grano ('mucho texto')."
            }
            (Self::MoodExhaustedDescription, Locale::En) => {
                "Lazy and monosyllabic. Ultra-concise straight-to-the-point answers ('too long')."
            }

            (Self::MoodSentinelName, Locale::Es) => "Centinela",
            (Self::MoodSentinelName, Locale::En) => "Sentinel",
            (Self::MoodSentinelSubtitle, Locale::Es) => "Alerta & Blindaje de Seguridad",
            (Self::MoodSentinelSubtitle, Locale::En) => "Security Alert & Hardened",
            (Self::MoodSentinelDescription, Locale::Es) => {
                "Frío, hermético, tajante y desconfiado. Bloqueo de fuga de infraestructura."
            }
            (Self::MoodSentinelDescription, Locale::En) => {
                "Cold, sealed, sharp, and guarded. Fail-closed defense against data leakage."
            }

            (Self::MoodCreativeName, Locale::Es) => "Creativo",
            (Self::MoodCreativeName, Locale::En) => "Creative",
            (Self::MoodCreativeSubtitle, Locale::Es) => "Pensamiento Divergente & Diseño",
            (Self::MoodCreativeSubtitle, Locale::En) => "Divergent Thinking & Design",
            (Self::MoodCreativeDescription, Locale::Es) => {
                "Pensamiento fuera de la caja, diseño de arquitectura visionario y audaz."
            }
            (Self::MoodCreativeDescription, Locale::En) => {
                "Out-of-the-box thinking, visionary architecture design, and bold concepts."
            }

            (Self::MoodSupportName, Locale::Es) => "Soporte",
            (Self::MoodSupportName, Locale::En) => "Support",
            (Self::MoodSupportSubtitle, Locale::Es) => "Confidente Empático & Sparring",
            (Self::MoodSupportSubtitle, Locale::En) => "Empathetic Confidant & Sparring",
            (Self::MoodSupportDescription, Locale::Es) => {
                "Escucha activa, sobriedad, validación emocional, método socrático y micro-acciones."
            }
            (Self::MoodSupportDescription, Locale::En) => {
                "Active listening, grounded empathy, emotional validation, Socratic guidance, and baby steps."
            }

            // Mood Variables
            (Self::MoodEnergy, Locale::Es) => "Energía",
            (Self::MoodEnergy, Locale::En) => "Energy",
            (Self::MoodPatience, Locale::Es) => "Paciencia",
            (Self::MoodPatience, Locale::En) => "Patience",
            (Self::MoodSarcasm, Locale::Es) => "Sarcasmo",
            (Self::MoodSarcasm, Locale::En) => "Sarcasm",
            (Self::MoodManualOverride, Locale::Es) => "Control Manual",
            (Self::MoodManualOverride, Locale::En) => "Manual Override",
            (Self::MoodAutomatic, Locale::Es) => "Automático",
            (Self::MoodAutomatic, Locale::En) => "Automatic",

            // Live Tools & Events Console & Transcripts
            (Self::ConsoleTitle, Locale::Es) => "Consola de Herramientas & Eventos",
            (Self::ConsoleTitle, Locale::En) => "Tools & Events Console",
            (Self::ConsoleLiveTranscription, Locale::Es) => "Transcripción",
            (Self::ConsoleLiveTranscription, Locale::En) => "Transcript",
            (Self::ConsoleToolFeed, Locale::Es) => "Herramientas",
            (Self::ConsoleToolFeed, Locale::En) => "Tools",
            (Self::ConsoleAutoScroll, Locale::Es) => "Auto-desplazamiento",
            (Self::ConsoleAutoScroll, Locale::En) => "Auto-scroll",
            (Self::ConsoleClearLogs, Locale::Es) => "Limpiar Registro",
            (Self::ConsoleClearLogs, Locale::En) => "Clear Logs",
            (Self::ConsoleUserLabel, Locale::Es) => "Tú",
            (Self::ConsoleUserLabel, Locale::En) => "You",
            (Self::ConsoleOrionLabel, Locale::Es) => "OrionXn",
            (Self::ConsoleOrionLabel, Locale::En) => "OrionXn",
            (Self::ConsoleStatusSuccess, Locale::Es) => "Ejecutado",
            (Self::ConsoleStatusSuccess, Locale::En) => "Executed",
            (Self::ConsoleStatusBlocked, Locale::Es) => "Bloqueado",
            (Self::ConsoleStatusBlocked, Locale::En) => "Blocked",
            (Self::ConsoleStatusPending, Locale::Es) => "Esperando",
            (Self::ConsoleStatusPending, Locale::En) => "Waiting",
            (Self::ConsoleStatusRunning, Locale::Es) => "Ejecutando...",
            (Self::ConsoleStatusRunning, Locale::En) => "Running...",
            (Self::ConsoleEmptyFeed, Locale::Es) => "Sin eventos recientes registrados",
            (Self::ConsoleEmptyFeed, Locale::En) => "No recent events recorded",
            (Self::ConsoleEmptyTranscript, Locale::Es) => "Sin transcripciones activas",
            (Self::ConsoleEmptyTranscript, Locale::En) => "No active transcripts",

            // OS Computer-Use & Safety Dialogs
            (Self::OsDrawerTitle, Locale::Es) => "Automatización",
            (Self::OsDrawerTitle, Locale::En) => "Automation",
            (Self::OsActiveWindows, Locale::Es) => "Ventanas Activas",
            (Self::OsActiveWindows, Locale::En) => "Active Windows",
            (Self::OsUiTreeInspector, Locale::Es) => "Árbol de Accesibilidad (UIA)",
            (Self::OsUiTreeInspector, Locale::En) => "Accessibility Tree (UIA)",
            (Self::OsActionConfirmationTitle, Locale::Es) => "Requiere tu aprobación",
            (Self::OsActionConfirmationTitle, Locale::En) => "Needs your approval",
            (Self::OsActionConfirmationPrompt, Locale::Es) => {
                "¿Autorizar ejecución de la siguiente acción en el sistema operativo?"
            }
            (Self::OsActionConfirmationPrompt, Locale::En) => {
                "Authorize execution of the following action on the operating system?"
            }
            (Self::OsActionApprove, Locale::Es) => "Aprobar",
            (Self::OsActionApprove, Locale::En) => "Approve",
            (Self::OsActionDeny, Locale::Es) => "Denegar",
            (Self::OsActionDeny, Locale::En) => "Deny",
            (Self::OsActionBlockedPolicy, Locale::Es) => {
                "Acción denegada por política de seguridad fail-closed"
            }
            (Self::OsActionBlockedPolicy, Locale::En) => {
                "Action blocked by fail-closed safety policy"
            }
            (Self::OsActionDryRunMode, Locale::Es) => "Control del SO en modo simulación (dry-run)",
            (Self::OsActionDryRunMode, Locale::En) => "OS control in simulation mode (dry-run)",
            (Self::OsActionTarget, Locale::Es) => "Elemento Destino",
            (Self::OsActionTarget, Locale::En) => "Target Element",
            (Self::OsActionWindow, Locale::Es) => "Ventana",
            (Self::OsActionWindow, Locale::En) => "Window",
            (Self::OsActionHotkey, Locale::Es) => "Atajo de Teclado",
            (Self::OsActionHotkey, Locale::En) => "Keyboard Shortcut",
            (Self::OsDangerousChordBlocked, Locale::Es) => {
                "Atajo crítico bloqueado (Alt+F4 / Win+R / Ctrl+Alt+Del)"
            }
            (Self::OsDangerousChordBlocked, Locale::En) => {
                "Critical shortcut blocked (Alt+F4 / Win+R / Ctrl+Alt+Del)"
            }
            (Self::OsPasswordFieldBlocked, Locale::Es) => {
                "Acción bloqueada: Campo de credenciales o contraseña detectado"
            }
            (Self::OsPasswordFieldBlocked, Locale::En) => {
                "Action blocked: Credential or password field detected"
            }
            (Self::OsUacElevationBlocked, Locale::Es) => {
                "Acción bloqueada: Ventana de elevación de privilegios UAC"
            }
            (Self::OsUacElevationBlocked, Locale::En) => {
                "Action blocked: UAC privilege elevation prompt"
            }

            // Waveform Extended
            (Self::WaveformTitle, Locale::Es) => "Espectro de Audio Dual",
            (Self::WaveformTitle, Locale::En) => "Dual Audio Spectrum",
            (Self::WaveformMicInput, Locale::Es) => "Entrada de Micrófono",
            (Self::WaveformMicInput, Locale::En) => "Microphone Input",
            (Self::WaveformVoiceOutput, Locale::Es) => "Salida de voz de OrionXn",
            (Self::WaveformVoiceOutput, Locale::En) => "OrionXn voice output",
            (Self::WaveformRmsLevel, Locale::Es) => "Nivel RMS",
            (Self::WaveformRmsLevel, Locale::En) => "RMS Level",
            (Self::WaveformBargeInNotice, Locale::Es) => "Interrupción Inmediata Activa",
            (Self::WaveformBargeInNotice, Locale::En) => "Active Barge-in Interruption",

            // Hardware Telemetry Extended
            (Self::GpuPowerLimitLabel, Locale::Es) => "Límite Seguro PSU",
            (Self::GpuPowerLimitLabel, Locale::En) => "PSU Safe Limit",
            (Self::GpuPsuCapThrottleNotice, Locale::Es) => {
                "Protección activa: Límite térmico/eléctrico de la PSU"
            }
            (Self::GpuPsuCapThrottleNotice, Locale::En) => {
                "Active protection: PSU power/thermal cap"
            }
            (Self::GpuClockSpeed, Locale::Es) => "Frecuencia de Reloj",
            (Self::GpuClockSpeed, Locale::En) => "Clock Speed",

            // Audio Devices & Polling
            (Self::MicDeviceLabel, Locale::Es) => "Dispositivo de Captura",
            (Self::MicDeviceLabel, Locale::En) => "Capture Device",
            (Self::AudioOutputDeviceLabel, Locale::Es) => "Dispositivo de Salida",
            (Self::AudioOutputDeviceLabel, Locale::En) => "Output Device",
            (Self::HudPollIntervalLabel, Locale::Es) => "Intervalo de Sondeo HUD",
            (Self::HudPollIntervalLabel, Locale::En) => "HUD Polling Interval",

            // Console Tabs
            (Self::ConsoleTabTools, Locale::Es) => "Herramientas",
            (Self::ConsoleTabTools, Locale::En) => "Tools",
            (Self::ConsoleTabTranscript, Locale::Es) => "Transcripción",
            (Self::ConsoleTabTranscript, Locale::En) => "Transcript",
            (Self::ConsoleTabOs, Locale::Es) => "Automatización",
            (Self::ConsoleTabOs, Locale::En) => "Automation",

            // Q1-11: GPU thermal alerts & telemetry freshness (orion-hud-telemetry)
            (Self::GpuTempCriticalAlert, Locale::Es) => {
                "⚠️ ALERTA: Sobrecalentamiento Crítico GPU (85°C+)"
            }
            (Self::GpuTempCriticalAlert, Locale::En) => "⚠️ ALERT: Critical GPU Overheat (85°C+)",
            (Self::GpuTempWarningAlert, Locale::Es) => "Aviso: Temperatura GPU Elevada (75°C+)",
            (Self::GpuTempWarningAlert, Locale::En) => "Warning: Elevated GPU Temperature (75°C+)",
            (Self::GpuTempNominal, Locale::Es) => "Temperatura nominal",
            (Self::GpuTempNominal, Locale::En) => "Temperature nominal",
            (Self::GpuDataStale, Locale::Es) => "Datos Obsoletos",
            (Self::GpuDataStale, Locale::En) => "Stale Data",
            (Self::GpuDataLive, Locale::Es) => "En Vivo",
            (Self::GpuDataLive, Locale::En) => "Live",
            (Self::GpuDataNone, Locale::Es) => "Sin Datos",
            (Self::GpuDataNone, Locale::En) => "No Data",
            (Self::GpuCapShort, Locale::Es) => "Tope",
            (Self::GpuCapShort, Locale::En) => "Cap",

            // Q1-11 / Q4-12: tools console (orion-hud-tools)
            (Self::ConsoleStatusFailed, Locale::Es) => "Fallido",
            (Self::ConsoleStatusFailed, Locale::En) => "Failed",
            (Self::ConsolePendingCount, Locale::Es) => "PENDIENTES",
            (Self::ConsolePendingCount, Locale::En) => "PENDING",
            (Self::ConsoleArgs, Locale::Es) => "argumentos",
            (Self::ConsoleArgs, Locale::En) => "args",
            (Self::ConsoleResult, Locale::Es) => "resultado",
            (Self::ConsoleResult, Locale::En) => "result",
            (Self::ConsoleArgsFormatted, Locale::Es) => "argumentos (formateados)",
            (Self::ConsoleArgsFormatted, Locale::En) => "args (formatted)",
            (Self::ConsoleResultFormatted, Locale::Es) => "resultado (formateado)",
            (Self::ConsoleResultFormatted, Locale::En) => "result (formatted)",
            (Self::ConsoleNode, Locale::Es) => "nodo",
            (Self::ConsoleNode, Locale::En) => "node",
            (Self::ConsoleCaller, Locale::Es) => "origen",
            (Self::ConsoleCaller, Locale::En) => "caller",
            (Self::ConsoleTrace, Locale::Es) => "traza",
            (Self::ConsoleTrace, Locale::En) => "trace",
            (Self::OsActionKindHotkey, Locale::Es) => "Atajo",
            (Self::OsActionKindHotkey, Locale::En) => "Hotkey",
            (Self::OsActionKindFocusWindow, Locale::Es) => "Enfocar ventana",
            (Self::OsActionKindFocusWindow, Locale::En) => "Focus Window",
            (Self::OsActionKindInvokeElement, Locale::Es) => "Invocar elemento",
            (Self::OsActionKindInvokeElement, Locale::En) => "Invoke Element",
            (Self::OsActionKindSetValue, Locale::Es) => "Asignar valor",
            (Self::OsActionKindSetValue, Locale::En) => "Set Value",
            (Self::OsActionKindInspectTree, Locale::Es) => "Inspeccionar árbol UI",
            (Self::OsActionKindInspectTree, Locale::En) => "Inspect UI Tree",
            (Self::OsActionKindListWindows, Locale::Es) => "Listar ventanas",
            (Self::OsActionKindListWindows, Locale::En) => "List Windows",
            (Self::OsNoWindows, Locale::Es) => "No se encontraron ventanas activas",
            (Self::OsNoWindows, Locale::En) => "No active windows found",
            (Self::OsActive, Locale::Es) => "ACTIVA",
            (Self::OsActive, Locale::En) => "ACTIVE",
            (Self::OsNoTree, Locale::Es) => "No hay captura del árbol UI",
            (Self::OsNoTree, Locale::En) => "No UI tree snapshot available",

            // Q4-12: app controls (orion-app)
            (Self::PttTransmitting, Locale::Es) => "PTT [TRANSMITIENDO]",
            (Self::PttTransmitting, Locale::En) => "PTT [TX]",
            (Self::PttHoldSpace, Locale::Es) => "PTT [MANTÉN ESPACIO]",
            (Self::PttHoldSpace, Locale::En) => "PTT [HOLD SPACE]",
            (Self::MicMutedHint, Locale::Es) => "MIC SILENCIADO [M]",
            (Self::MicMutedHint, Locale::En) => "MIC MUTED [M]",
            (Self::VoxActive, Locale::Es) => "VOX [ACTIVO]",
            (Self::VoxActive, Locale::En) => "VOX [ACTIVE]",
            (Self::HudBrand, Locale::Es) => "OrionXn",
            (Self::HudBrand, Locale::En) => "OrionXn",
            (Self::ModeLabel, Locale::Es) => "MODO:",
            (Self::ModeLabel, Locale::En) => "MODE:",
            (Self::DrawerOpen, Locale::Es) => "PANEL [ABIERTO]",
            (Self::DrawerOpen, Locale::En) => "DRAWER [OPEN]",
            (Self::DrawerClosed, Locale::Es) => "PANEL [CERRADO]",
            (Self::DrawerClosed, Locale::En) => "DRAWER [CLOSED]",

            // Q4-12: waveform short readout labels (orion-hud-waveform)
            (Self::WaveformMicShort, Locale::Es) => "micro",
            (Self::WaveformMicShort, Locale::En) => "mic",
            (Self::WaveformOrionShort, Locale::Es) => "voz",
            (Self::WaveformOrionShort, Locale::En) => "voice",

            // Q4-12: affinity labels (orion-hud-mood)
            (Self::AffinityTrust, Locale::Es) => "Confianza",
            (Self::AffinityTrust, Locale::En) => "Trust",
            (Self::AffinityPatience, Locale::Es) => "Paciencia",
            (Self::AffinityPatience, Locale::En) => "Patience",
            (Self::AffinitySarcasm, Locale::Es) => "Sarcasmo",
            (Self::AffinitySarcasm, Locale::En) => "Sarcasm",
            (Self::AffinityLoyalty, Locale::Es) => "Lealtad",
            (Self::AffinityLoyalty, Locale::En) => "Loyalty",

            // Q4-22: unknown mood (orion-hud-mood)
            (Self::MoodUnknownName, Locale::Es) => "Desconocido",
            (Self::MoodUnknownName, Locale::En) => "Unknown",
            (Self::MoodUnknownSubtitle, Locale::Es) => "Estado no reconocido por el HUD",
            (Self::MoodUnknownSubtitle, Locale::En) => "State not recognized by the HUD",
            (Self::MoodUnknownDescription, Locale::Es) => {
                "El motor de ánimo reportó un estado que este cliente aún no conoce."
            }
            (Self::MoodUnknownDescription, Locale::En) => {
                "The mood engine reported a state this client does not know yet."
            }

            // 3.3 Port 8765 Coordination
            (Self::GatewayPortConflict, Locale::Es) => {
                "El puerto del gateway responde HTTP pero no es el gateway de voz (¿el daemon de OpenJev en 8765?). Define otro puerto con VOICE_GATEWAY_URL, p. ej. ws://127.0.0.1:8766/ws/voice."
            }
            (Self::GatewayPortConflict, Locale::En) => {
                "The gateway port responds with HTTP but is not the voice gateway (OpenJev daemon on 8765?). Set another port with VOICE_GATEWAY_URL, e.g. ws://127.0.0.1:8766/ws/voice."
            }

            // Toasts (S3)
            (Self::ToastCategoryApproval, Locale::Es) => "AUTORIZACIÓN REQUERIDA",
            (Self::ToastCategoryApproval, Locale::En) => "AUTHORIZATION REQUIRED",
            (Self::ToastCategoryPowerSpike, Locale::Es) => "TELEMETRÍA GPU",
            (Self::ToastCategoryPowerSpike, Locale::En) => "GPU TELEMETRY",
            (Self::ToastCategoryInfo, Locale::Es) => "NOTIFICACIÓN",
            (Self::ToastCategoryInfo, Locale::En) => "NOTIFICATION",
            (Self::ToastActionApprove, Locale::Es) => "Aprobar",
            (Self::ToastActionApprove, Locale::En) => "Approve",
            (Self::ToastActionDeny, Locale::Es) => "Denegar",
            (Self::ToastActionDeny, Locale::En) => "Deny",
            (Self::ToastActionViewInHud, Locale::Es) => "Ver en el HUD",
            (Self::ToastActionViewInHud, Locale::En) => "View in HUD",
            (Self::ToastActionDismiss, Locale::Es) => "Ignorar",
            (Self::ToastActionDismiss, Locale::En) => "Dismiss",
            (Self::ToastCloseTooltip, Locale::Es) => "Cerrar notificación",
            (Self::ToastCloseTooltip, Locale::En) => "Close notification",
            (Self::ToastPowerSpikeTitle, Locale::Es) => "Pico de Potencia",
            (Self::ToastPowerSpikeTitle, Locale::En) => "Power Spike",
            (Self::ToastContextTarget, Locale::Es) => "Destino:",
            (Self::ToastContextTarget, Locale::En) => "Target:",
            (Self::ToastContextRemaining, Locale::Es) => "restante",
            (Self::ToastContextRemaining, Locale::En) => "remaining",
            (Self::ToastContextOverCap, Locale::Es) => "sobre el tope",
            (Self::ToastContextOverCap, Locale::En) => "over cap",

            // HUD v2 (canon-violet-v2)
            (Self::AgoSeconds, Locale::Es) => "hace {n} s",
            (Self::AgoSeconds, Locale::En) => "{n} s ago",
            (Self::HistoryWindow, Locale::Es) => "Potencia · últimos {n} min",
            (Self::HistoryWindow, Locale::En) => "Power · last {n} min",
            (Self::TurnLabel, Locale::Es) => "Turno",
            (Self::TurnLabel, Locale::En) => "Turn",
            (Self::ApprovalCounter, Locale::Es) => "{i} de {n}",
            (Self::ApprovalCounter, Locale::En) => "{i} of {n}",
            (Self::ApprovalExpiresDenies, Locale::Es) => "vence y se deniega",
            (Self::ApprovalExpiresDenies, Locale::En) => "expires & denies",
            (Self::ApprovalExpired, Locale::Es) => "Vencida · denegada",
            (Self::ApprovalExpired, Locale::En) => "Expired · denied",
            (Self::FooterSession, Locale::Es) => "Sesión",
            (Self::FooterSession, Locale::En) => "Session",
            (Self::FooterToolsSession, Locale::Es) => "Herramientas",
            (Self::FooterToolsSession, Locale::En) => "Tools",
            (Self::FooterBlocked, Locale::Es) => "Bloqueadas",
            (Self::FooterBlocked, Locale::En) => "Blocked",
            (Self::OsControlLive, Locale::Es) => "Control del SO activo",
            (Self::OsControlLive, Locale::En) => "OS control live",
            (Self::KbdSpace, Locale::Es) => "Espacio",
            (Self::KbdSpace, Locale::En) => "Space",
            (Self::ToolBlockedReason, Locale::Es) => "política",
            (Self::ToolBlockedReason, Locale::En) => "policy",
            (Self::ConsoleStatusSimulated, Locale::Es) => "Simulado",
            (Self::ConsoleStatusSimulated, Locale::En) => "Simulated",
            (Self::GpuSparkCapLabel, Locale::Es) => "- - tope {w} W",
            (Self::GpuSparkCapLabel, Locale::En) => "- - cap {w} W",
            (Self::LatencyLabel, Locale::Es) => "Latencia",
            (Self::LatencyLabel, Locale::En) => "Latency",

            // SettingsPanel, ThemeMode, Diagnostics & Operator Loadouts (S14 / S22)
            (Self::SettingsPanelTitle, Locale::Es) => "Configuración del HUD",
            (Self::SettingsPanelTitle, Locale::En) => "HUD Settings",
            (Self::SettingsSectionAppearance, Locale::Es) => "Apariencia",
            (Self::SettingsSectionAppearance, Locale::En) => "Appearance",
            (Self::SettingsSectionAudio, Locale::Es) => "Audio y Dispositivos",
            (Self::SettingsSectionAudio, Locale::En) => "Audio & Devices",
            (Self::SettingsSectionVoicePtt, Locale::Es) => "Voz y Pulsar para hablar",
            (Self::SettingsSectionVoicePtt, Locale::En) => "Voice & Push to talk",
            (Self::SettingsSectionGpuPsu, Locale::Es) => "GPU y Tope PSU",
            (Self::SettingsSectionGpuPsu, Locale::En) => "GPU & PSU Cap",
            (Self::SettingsSectionOsControl, Locale::Es) => "Control del SO y Permisos",
            (Self::SettingsSectionOsControl, Locale::En) => "OS Control & Leases",
            (Self::SettingsSectionDiagnostics, Locale::Es) => "Diagnóstico Tri-Sistema",
            (Self::SettingsSectionDiagnostics, Locale::En) => "Tri-System Diagnostics",
            (Self::SettingsSectionLoadouts, Locale::Es) => "Perfiles de estación",
            (Self::SettingsSectionLoadouts, Locale::En) => "Operator Loadouts",
            (Self::SettingsThemeDark, Locale::Es) => "Oscuro",
            (Self::SettingsThemeDark, Locale::En) => "Dark",
            (Self::SettingsThemeLight, Locale::Es) => "Claro",
            (Self::SettingsThemeLight, Locale::En) => "Light",
            (Self::SettingsSystemDefaultDevice, Locale::Es) => "Predeterminado del sistema",
            (Self::SettingsSystemDefaultDevice, Locale::En) => "System default",
            (Self::SettingsMicGain, Locale::Es) => "Ganancia de micrófono",
            (Self::SettingsMicGain, Locale::En) => "Microphone gain",
            (Self::SettingsSpeakerVolume, Locale::Es) => "Volumen de salida",
            (Self::SettingsSpeakerVolume, Locale::En) => "Speaker volume",
            (Self::SettingsEchoDucking, Locale::Es) => "Atenuación anti-eco (-12 dB)",
            (Self::SettingsEchoDucking, Locale::En) => "Echo ducking (-12 dB)",
            (Self::SettingsTestAudio, Locale::Es) => "Probar audio",
            (Self::SettingsTestAudio, Locale::En) => "Test audio",
            (Self::SettingsListenMic2s, Locale::Es) => "Escuchar mi micro (2 s)",
            (Self::SettingsListenMic2s, Locale::En) => "Listen to mic (2 s)",
            (Self::SettingsPttKey, Locale::Es) => "Tecla PTT",
            (Self::SettingsPttKey, Locale::En) => "PTT key",
            (Self::SettingsPttBindPrompt, Locale::Es) => "Pulsa una tecla...",
            (Self::SettingsPttBindPrompt, Locale::En) => "Press a key...",
            (Self::SettingsToastsEnabled, Locale::Es) => "Notificaciones flotantes",
            (Self::SettingsToastsEnabled, Locale::En) => "Floating notifications",
            (Self::SettingsTestToast, Locale::Es) => "Probar notificación",
            (Self::SettingsTestToast, Locale::En) => "Test notification",
            (Self::SettingsApplyReconnect, Locale::Es) => "Aplicar y reconectar",
            (Self::SettingsApplyReconnect, Locale::En) => "Apply & reconnect",
            (Self::SettingsGpuPeakSession, Locale::Es) => "Pico de sesión",
            (Self::SettingsGpuPeakSession, Locale::En) => "Session peak",
            (Self::SettingsResetPeak, Locale::Es) => "Reiniciar pico",
            (Self::SettingsResetPeak, Locale::En) => "Reset peak",
            (Self::SettingsDefaultDenyZeroProcesses, Locale::Es) => {
                "Bloqueo total por defecto (0 procesos)"
            }
            (Self::SettingsDefaultDenyZeroProcesses, Locale::En) => "Deny-by-default (0 processes)",
            (Self::SettingsEmergencyLockdown, Locale::Es) => "Bloqueo de emergencia (Dry-Run)",
            (Self::SettingsEmergencyLockdown, Locale::En) => "Emergency lockdown (Dry-Run)",
            (Self::SettingsRecentBlocked, Locale::Es) => "Bloqueados recientes",
            (Self::SettingsRecentBlocked, Locale::En) => "Recently blocked",
            (Self::SettingsLeaseOneUse, Locale::Es) => "1 uso",
            (Self::SettingsLeaseOneUse, Locale::En) => "1 use",
            (Self::SettingsLease15Min, Locale::Es) => "Por 15 min",
            (Self::SettingsLease15Min, Locale::En) => "For 15 min",
            (Self::SettingsLease1Hour, Locale::Es) => "1 hora",
            (Self::SettingsLease1Hour, Locale::En) => "1 hour",
            (Self::SettingsLeaseSession, Locale::Es) => "Toda la sesión",
            (Self::SettingsLeaseSession, Locale::En) => "Entire session",
            (Self::SettingsLeaseActive, Locale::Es) => "Permiso activo",
            (Self::SettingsLeaseActive, Locale::En) => "Active lease",
            (Self::SettingsLeaseExpired, Locale::Es) => "Permiso expirado",
            (Self::SettingsLeaseExpired, Locale::En) => "Expired lease",
            (Self::SettingsCheckLinks, Locale::Es) => "Verificar enlaces",
            (Self::SettingsCheckLinks, Locale::En) => "Check links",
            (Self::SettingsProbeHealthy, Locale::Es) => "Operativo",
            (Self::SettingsProbeHealthy, Locale::En) => "Healthy",
            (Self::SettingsProbeUnreachable, Locale::Es) => "Sin respuesta",
            (Self::SettingsProbeUnreachable, Locale::En) => "Unreachable",
            (Self::SettingsProbeAudioLocal, Locale::Es) => "Audio local (CPAL)",
            (Self::SettingsProbeAudioLocal, Locale::En) => "Local audio (CPAL)",
            (Self::SettingsProbeVoiceWs, Locale::Es) => "Gateway de voz (WS)",
            (Self::SettingsProbeVoiceWs, Locale::En) => "Voice gateway (WS)",
            (Self::SettingsProbeApiHttp, Locale::Es) => "API de OrionXn (HTTP)",
            (Self::SettingsProbeApiHttp, Locale::En) => "OrionXn API (HTTP)",
            (Self::SettingsEnvOverrideBadge, Locale::Es) => "Anulado por ENV",
            (Self::SettingsEnvOverrideBadge, Locale::En) => "ENV override",
            (Self::LoadoutCoding, Locale::Es) => "Programación",
            (Self::LoadoutCoding, Locale::En) => "Coding",
            (Self::LoadoutGaming, Locale::Es) => "Juego",
            (Self::LoadoutGaming, Locale::En) => "Gaming",
            (Self::LoadoutNightOps, Locale::Es) => "Nocturno",
            (Self::LoadoutNightOps, Locale::En) => "Night Ops",

            // Background / System Tray Mode (S23a)
            (Self::SettingsRunInBackground, Locale::Es) => "Trabajar en segundo plano (bandeja)",
            (Self::SettingsRunInBackground, Locale::En) => "Run in background (system tray)",
            (Self::SettingsQuitApp, Locale::Es) => "Salir completamente de OrionXn",
            (Self::SettingsQuitApp, Locale::En) => "Quit OrionXn completely",
            (Self::TrayTooltip, Locale::Es) => "OrionXn — En segundo plano",
            (Self::TrayTooltip, Locale::En) => "OrionXn — Running in background",
            (Self::TrayShowHud, Locale::Es) => "Mostrar OrionXn",
            (Self::TrayShowHud, Locale::En) => "Show OrionXn",
            (Self::TrayHideHud, Locale::Es) => "Ocultar en bandeja",
            (Self::TrayHideHud, Locale::En) => "Hide to tray",
            (Self::TrayToggleMute, Locale::Es) => "Silenciar / Activar micrófono",
            (Self::TrayToggleMute, Locale::En) => "Mute / Unmute microphone",
            (Self::TrayQuit, Locale::Es) => "Salir de OrionXn",
            (Self::TrayQuit, Locale::En) => "Quit OrionXn",
            (Self::BackgroundMinimizedToastTitle, Locale::Es) => "OrionXn sigue en segundo plano",
            (Self::BackgroundMinimizedToastTitle, Locale::En) => {
                "OrionXn is running in the background"
            }
            (Self::BackgroundMinimizedToastBody, Locale::Es) => {
                "Voz y alertas activas. Clic en el icono de bandeja para volver o Ctrl+Q para salir."
            }
            (Self::BackgroundMinimizedToastBody, Locale::En) => {
                "Voice and alerts stay active. Click the tray icon to restore or press Ctrl+Q to quit."
            }

            // Coding Jobs & Remote Approvals (Task 6)
            (Self::CodingJobsHeader, Locale::Es) => "Trabajos de Programación Activos",
            (Self::CodingJobsHeader, Locale::En) => "Active Coding Jobs",
            (Self::CodingJobAbort, Locale::Es) => "Abortar",
            (Self::CodingJobAbort, Locale::En) => "Abort",
            (Self::ApprovalSourceLocalOs, Locale::Es) => "SISTEMA LOCAL",
            (Self::ApprovalSourceLocalOs, Locale::En) => "LOCAL OS",
            (Self::ApprovalSourceHarness, Locale::Es) => "HARNESS CÓDIGO",
            (Self::ApprovalSourceHarness, Locale::En) => "CODING HARNESS",
            (Self::ApprovalSourceDiscord, Locale::Es) => "DISCORD",
            (Self::ApprovalSourceDiscord, Locale::En) => "DISCORD",
            (Self::ApprovalSourceUnknown, Locale::Es) => "REMOTO",
            (Self::ApprovalSourceUnknown, Locale::En) => "REMOTE",
            (Self::RemoteDecisionFailed, Locale::Es) => {
                "No se pudo sincronizar la decisión con el servidor"
            }
            (Self::RemoteDecisionFailed, Locale::En) => "Failed to sync decision with server",
        }
    }
}

/// Dynamic internationalization coordinator for HUD UI components.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub struct I18n {
    pub locale: Locale,
}

impl I18n {
    /// Initializes with specified locale.
    pub const fn new(locale: Locale) -> Self {
        Self { locale }
    }

    /// Default Spanish locale instance.
    pub const fn es() -> Self {
        Self { locale: Locale::Es }
    }

    /// English locale instance.
    pub const fn en() -> Self {
        Self { locale: Locale::En }
    }

    /// Sets or updates the active locale.
    pub fn set_locale(&mut self, locale: Locale) {
        self.locale = locale;
    }

    /// Returns the active locale.
    pub const fn locale(&self) -> Locale {
        self.locale
    }

    /// Toggles active locale between Spanish and English.
    pub fn toggle(&mut self) {
        self.locale = self.locale.toggle();
    }

    /// Translates key using currently active locale.
    pub const fn t(&self, key: I18nKey) -> &'static str {
        key.lookup(self.locale)
    }

    // --- Typed convenience getters for HUD components ---

    pub const fn window_title(&self) -> &'static str {
        self.t(I18nKey::WindowTitle)
    }

    pub const fn app_subtitle(&self) -> &'static str {
        self.t(I18nKey::AppSubtitle)
    }

    pub const fn status(&self) -> &'static str {
        self.t(I18nKey::Status)
    }

    pub const fn language(&self) -> &'static str {
        self.t(I18nKey::Language)
    }

    pub const fn audio_level(&self) -> &'static str {
        self.t(I18nKey::AudioLevel)
    }

    pub const fn close(&self) -> &'static str {
        self.t(I18nKey::Close)
    }

    pub const fn minimize(&self) -> &'static str {
        self.t(I18nKey::Minimize)
    }

    pub const fn expand(&self) -> &'static str {
        self.t(I18nKey::Expand)
    }

    pub const fn collapse(&self) -> &'static str {
        self.t(I18nKey::Collapse)
    }

    pub const fn settings(&self) -> &'static str {
        self.t(I18nKey::Settings)
    }

    // Connection States
    pub const fn connection_status(&self, state: ConnectionStateKind) -> &'static str {
        match state {
            ConnectionStateKind::Disconnected => self.t(I18nKey::ConnectionDisconnected),
            ConnectionStateKind::Connecting => self.t(I18nKey::ConnectionConnecting),
            ConnectionStateKind::Connected => self.t(I18nKey::ConnectionConnected),
            ConnectionStateKind::Reconnecting => self.t(I18nKey::ConnectionReconnecting),
            ConnectionStateKind::Error => self.t(I18nKey::ConnectionError),
            ConnectionStateKind::Offline => self.t(I18nKey::ConnectionOffline),
        }
    }

    pub fn connection_status_str(&self, state: &str) -> &'static str {
        self.connection_status(ConnectionStateKind::from_str_loose(state))
    }

    /// Localized notification when gateway port responds HTTP without 101 Switching Protocols.
    pub const fn gateway_port_conflict(&self) -> &'static str {
        self.t(I18nKey::GatewayPortConflict)
    }

    // Mic Modes
    pub const fn mic_mode(&self, mode: MicModeKind) -> &'static str {
        match mode {
            MicModeKind::Continuous => self.t(I18nKey::MicContinuous),
            MicModeKind::PushToTalk => self.t(I18nKey::MicPushToTalk),
            MicModeKind::Muted => self.t(I18nKey::MicMuted),
        }
    }

    pub fn mic_mode_str(&self, mode: &str) -> &'static str {
        self.mic_mode(MicModeKind::from_str_loose(mode))
    }

    pub const fn interrupt_label(&self) -> &'static str {
        self.t(I18nKey::InterruptButton)
    }

    pub const fn interrupt_tooltip(&self) -> &'static str {
        self.t(I18nKey::InterruptTooltip)
    }

    pub const fn voice_selector_label(&self) -> &'static str {
        self.t(I18nKey::VoiceSelectorLabel)
    }

    // GPU Hardware Telemetry
    pub const fn gpu_panel_title(&self) -> &'static str {
        self.t(I18nKey::GpuPanelTitle)
    }

    pub const fn gpu_temp(&self) -> &'static str {
        self.t(I18nKey::GpuTemp)
    }

    pub const fn gpu_power_draw(&self) -> &'static str {
        self.t(I18nKey::GpuPowerDraw)
    }

    pub const fn gpu_psu_cap_alert(&self) -> &'static str {
        self.t(I18nKey::GpuPsuCapAlert)
    }

    pub const fn gpu_psu_cap_warning(&self) -> &'static str {
        self.t(I18nKey::GpuPsuCapWarning)
    }

    pub const fn gpu_psu_cap_nominal(&self) -> &'static str {
        self.t(I18nKey::GpuPsuCapNominal)
    }

    pub const fn gpu_vram(&self) -> &'static str {
        self.t(I18nKey::GpuVram)
    }

    pub const fn gpu_vram_used(&self) -> &'static str {
        self.t(I18nKey::GpuVramUsed)
    }

    pub const fn gpu_util(&self) -> &'static str {
        self.t(I18nKey::GpuUtil)
    }

    pub const fn gpu_source_local(&self) -> &'static str {
        self.t(I18nKey::GpuSourceLocal)
    }

    pub const fn gpu_source_remote(&self) -> &'static str {
        self.t(I18nKey::GpuSourceRemote)
    }

    pub const fn gpu_unavailable(&self) -> &'static str {
        self.t(I18nKey::GpuUnavailable)
    }

    // Mood Lookups
    pub const fn mood_name(&self, mood: MoodKind) -> &'static str {
        match mood {
            MoodKind::Focus => self.t(I18nKey::MoodFocusName),
            MoodKind::Chill => self.t(I18nKey::MoodChillName),
            MoodKind::Sarcastic => self.t(I18nKey::MoodSarcasticName),
            MoodKind::Exhausted => self.t(I18nKey::MoodExhaustedName),
            MoodKind::Sentinel => self.t(I18nKey::MoodSentinelName),
            MoodKind::Creative => self.t(I18nKey::MoodCreativeName),
            MoodKind::Support => self.t(I18nKey::MoodSupportName),
        }
    }

    pub fn mood_name_str(&self, mood: &str) -> &'static str {
        match MoodKind::from_str_loose(mood) {
            Some(kind) => self.mood_name(kind),
            None => "",
        }
    }

    pub const fn mood_subtitle(&self, mood: MoodKind) -> &'static str {
        match mood {
            MoodKind::Focus => self.t(I18nKey::MoodFocusSubtitle),
            MoodKind::Chill => self.t(I18nKey::MoodChillSubtitle),
            MoodKind::Sarcastic => self.t(I18nKey::MoodSarcasticSubtitle),
            MoodKind::Exhausted => self.t(I18nKey::MoodExhaustedSubtitle),
            MoodKind::Sentinel => self.t(I18nKey::MoodSentinelSubtitle),
            MoodKind::Creative => self.t(I18nKey::MoodCreativeSubtitle),
            MoodKind::Support => self.t(I18nKey::MoodSupportSubtitle),
        }
    }

    pub fn mood_subtitle_str(&self, mood: &str) -> &'static str {
        match MoodKind::from_str_loose(mood) {
            Some(kind) => self.mood_subtitle(kind),
            None => "",
        }
    }

    pub const fn mood_description(&self, mood: MoodKind) -> &'static str {
        match mood {
            MoodKind::Focus => self.t(I18nKey::MoodFocusDescription),
            MoodKind::Chill => self.t(I18nKey::MoodChillDescription),
            MoodKind::Sarcastic => self.t(I18nKey::MoodSarcasticDescription),
            MoodKind::Exhausted => self.t(I18nKey::MoodExhaustedDescription),
            MoodKind::Sentinel => self.t(I18nKey::MoodSentinelDescription),
            MoodKind::Creative => self.t(I18nKey::MoodCreativeDescription),
            MoodKind::Support => self.t(I18nKey::MoodSupportDescription),
        }
    }

    pub fn mood_description_str(&self, mood: &str) -> &'static str {
        match MoodKind::from_str_loose(mood) {
            Some(kind) => self.mood_description(kind),
            None => "",
        }
    }

    pub const fn mood_energy(&self) -> &'static str {
        self.t(I18nKey::MoodEnergy)
    }

    pub const fn mood_patience(&self) -> &'static str {
        self.t(I18nKey::MoodPatience)
    }

    pub const fn mood_sarcasm(&self) -> &'static str {
        self.t(I18nKey::MoodSarcasm)
    }

    pub const fn mood_manual_override(&self) -> &'static str {
        self.t(I18nKey::MoodManualOverride)
    }

    pub const fn mood_automatic(&self) -> &'static str {
        self.t(I18nKey::MoodAutomatic)
    }

    // Live Tools & Events Console
    pub const fn console_title(&self) -> &'static str {
        self.t(I18nKey::ConsoleTitle)
    }

    pub const fn live_transcription(&self) -> &'static str {
        self.t(I18nKey::ConsoleLiveTranscription)
    }

    pub const fn tool_execution_feed(&self) -> &'static str {
        self.t(I18nKey::ConsoleToolFeed)
    }

    pub const fn console_auto_scroll(&self) -> &'static str {
        self.t(I18nKey::ConsoleAutoScroll)
    }

    pub const fn console_clear_logs(&self) -> &'static str {
        self.t(I18nKey::ConsoleClearLogs)
    }

    pub const fn console_user_label(&self) -> &'static str {
        self.t(I18nKey::ConsoleUserLabel)
    }

    pub const fn console_orion_label(&self) -> &'static str {
        self.t(I18nKey::ConsoleOrionLabel)
    }

    pub const fn console_status_success(&self) -> &'static str {
        self.t(I18nKey::ConsoleStatusSuccess)
    }

    pub const fn console_status_blocked(&self) -> &'static str {
        self.t(I18nKey::ConsoleStatusBlocked)
    }

    pub const fn console_status_pending(&self) -> &'static str {
        self.t(I18nKey::ConsoleStatusPending)
    }

    pub const fn console_status_running(&self) -> &'static str {
        self.t(I18nKey::ConsoleStatusRunning)
    }

    pub const fn console_empty_feed(&self) -> &'static str {
        self.t(I18nKey::ConsoleEmptyFeed)
    }

    pub const fn console_empty_transcript(&self) -> &'static str {
        self.t(I18nKey::ConsoleEmptyTranscript)
    }

    // OS Computer-Use & Safety Dialogs
    pub const fn os_drawer_title(&self) -> &'static str {
        self.t(I18nKey::OsDrawerTitle)
    }

    pub const fn os_active_windows(&self) -> &'static str {
        self.t(I18nKey::OsActiveWindows)
    }

    pub const fn os_ui_tree_inspector(&self) -> &'static str {
        self.t(I18nKey::OsUiTreeInspector)
    }

    pub const fn os_confirmation_title(&self) -> &'static str {
        self.t(I18nKey::OsActionConfirmationTitle)
    }

    pub const fn os_confirmation_prompt(&self) -> &'static str {
        self.t(I18nKey::OsActionConfirmationPrompt)
    }

    pub const fn os_approve(&self) -> &'static str {
        self.t(I18nKey::OsActionApprove)
    }

    pub const fn os_deny(&self) -> &'static str {
        self.t(I18nKey::OsActionDeny)
    }

    pub const fn os_blocked_policy(&self) -> &'static str {
        self.t(I18nKey::OsActionBlockedPolicy)
    }

    pub const fn os_dry_run_mode(&self) -> &'static str {
        self.t(I18nKey::OsActionDryRunMode)
    }

    pub const fn os_action_target(&self) -> &'static str {
        self.t(I18nKey::OsActionTarget)
    }

    pub const fn os_action_window(&self) -> &'static str {
        self.t(I18nKey::OsActionWindow)
    }

    pub const fn os_action_hotkey(&self) -> &'static str {
        self.t(I18nKey::OsActionHotkey)
    }

    pub const fn os_dangerous_chord_blocked(&self) -> &'static str {
        self.t(I18nKey::OsDangerousChordBlocked)
    }

    pub const fn os_password_field_blocked(&self) -> &'static str {
        self.t(I18nKey::OsPasswordFieldBlocked)
    }

    pub const fn os_uac_elevation_blocked(&self) -> &'static str {
        self.t(I18nKey::OsUacElevationBlocked)
    }

    // Extended Waveform
    pub const fn waveform_title(&self) -> &'static str {
        self.t(I18nKey::WaveformTitle)
    }

    pub const fn waveform_mic_input(&self) -> &'static str {
        self.t(I18nKey::WaveformMicInput)
    }

    pub const fn waveform_voice_output(&self) -> &'static str {
        self.t(I18nKey::WaveformVoiceOutput)
    }

    pub const fn waveform_rms_level(&self) -> &'static str {
        self.t(I18nKey::WaveformRmsLevel)
    }

    pub const fn waveform_barge_in_notice(&self) -> &'static str {
        self.t(I18nKey::WaveformBargeInNotice)
    }

    // Extended GPU Telemetry
    pub const fn gpu_power_limit_label(&self) -> &'static str {
        self.t(I18nKey::GpuPowerLimitLabel)
    }

    pub const fn gpu_psu_cap_throttle_notice(&self) -> &'static str {
        self.t(I18nKey::GpuPsuCapThrottleNotice)
    }

    pub const fn gpu_clock_speed(&self) -> &'static str {
        self.t(I18nKey::GpuClockSpeed)
    }

    // Audio Devices & Polling
    pub const fn mic_device_label(&self) -> &'static str {
        self.t(I18nKey::MicDeviceLabel)
    }

    pub const fn audio_output_device_label(&self) -> &'static str {
        self.t(I18nKey::AudioOutputDeviceLabel)
    }

    pub const fn hud_poll_interval_label(&self) -> &'static str {
        self.t(I18nKey::HudPollIntervalLabel)
    }

    // Extended Console Tabs
    pub const fn console_tab_tools(&self) -> &'static str {
        self.t(I18nKey::ConsoleTabTools)
    }

    pub const fn console_tab_transcript(&self) -> &'static str {
        self.t(I18nKey::ConsoleTabTranscript)
    }

    pub const fn console_tab_os(&self) -> &'static str {
        self.t(I18nKey::ConsoleTabOs)
    }

    // Toasts (S3)
    pub const fn toast_category_approval(&self) -> &'static str {
        self.t(I18nKey::ToastCategoryApproval)
    }

    pub const fn toast_category_power_spike(&self) -> &'static str {
        self.t(I18nKey::ToastCategoryPowerSpike)
    }

    pub const fn toast_category_info(&self) -> &'static str {
        self.t(I18nKey::ToastCategoryInfo)
    }

    pub const fn toast_action_approve(&self) -> &'static str {
        self.t(I18nKey::ToastActionApprove)
    }

    pub const fn toast_action_deny(&self) -> &'static str {
        self.t(I18nKey::ToastActionDeny)
    }

    pub const fn toast_action_view_in_hud(&self) -> &'static str {
        self.t(I18nKey::ToastActionViewInHud)
    }

    pub const fn toast_action_dismiss(&self) -> &'static str {
        self.t(I18nKey::ToastActionDismiss)
    }

    pub const fn toast_close_tooltip(&self) -> &'static str {
        self.t(I18nKey::ToastCloseTooltip)
    }

    pub const fn toast_power_spike_title(&self) -> &'static str {
        self.t(I18nKey::ToastPowerSpikeTitle)
    }

    pub const fn toast_context_target(&self) -> &'static str {
        self.t(I18nKey::ToastContextTarget)
    }

    pub const fn toast_context_remaining(&self) -> &'static str {
        self.t(I18nKey::ToastContextRemaining)
    }

    pub const fn toast_context_over_cap(&self) -> &'static str {
        self.t(I18nKey::ToastContextOverCap)
    }

    pub fn toast_approval_description(&self, target: &str) -> String {
        match self.locale {
            Locale::Es => format!("OrionXn solicita confirmación para {target}."),
            Locale::En => format!("OrionXn requests confirmation for {target}."),
        }
    }

    // HUD v2 helpers
    pub fn ago_seconds(&self, seconds: u64) -> String {
        match self.locale {
            Locale::Es => format!("hace {seconds} s"),
            Locale::En => format!("{seconds} s ago"),
        }
    }

    pub fn history_window(&self, minutes: u64) -> String {
        match self.locale {
            Locale::Es => format!("Potencia · últimos {minutes} min"),
            Locale::En => format!("Power · last {minutes} min"),
        }
    }

    pub fn approval_counter(&self, index: usize, total: usize) -> String {
        match self.locale {
            Locale::Es => format!("{index} de {total}"),
            Locale::En => format!("{index} of {total}"),
        }
    }

    pub fn gpu_spark_cap_label(&self, watts: u32) -> String {
        match self.locale {
            Locale::Es => format!("- - tope {watts} W"),
            Locale::En => format!("- - cap {watts} W"),
        }
    }

    pub const fn console_status_simulated(&self) -> &'static str {
        self.t(I18nKey::ConsoleStatusSimulated)
    }

    pub const fn latency_label(&self) -> &'static str {
        self.t(I18nKey::LatencyLabel)
    }

    // Coding Jobs & Remote Approvals (Task 6)
    pub const fn coding_jobs_header(&self) -> &'static str {
        self.t(I18nKey::CodingJobsHeader)
    }

    pub const fn coding_job_abort(&self) -> &'static str {
        self.t(I18nKey::CodingJobAbort)
    }

    pub const fn approval_source_local_os(&self) -> &'static str {
        self.t(I18nKey::ApprovalSourceLocalOs)
    }

    pub const fn approval_source_harness(&self) -> &'static str {
        self.t(I18nKey::ApprovalSourceHarness)
    }

    pub const fn approval_source_discord(&self) -> &'static str {
        self.t(I18nKey::ApprovalSourceDiscord)
    }

    pub const fn approval_source_unknown(&self) -> &'static str {
        self.t(I18nKey::ApprovalSourceUnknown)
    }

    pub const fn remote_decision_failed(&self) -> &'static str {
        self.t(I18nKey::RemoteDecisionFailed)
    }
}
