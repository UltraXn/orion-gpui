//! `orion-config`
//!
//! Runtime configuration and 100% key-symmetric internationalization (i18n)
//! for OrionXn's GPUI Desktop HUD.

pub mod config;
pub mod i18n;

pub use config::{
    ConfigValidationError, DEFAULT_ECHO_DUCKING, DEFAULT_GPU_PSU_CAP_W,
    DEFAULT_HUD_POLL_INTERVAL_MS, DEFAULT_MIC_GAIN, DEFAULT_MIC_MODE, DEFAULT_ORION_API_URL,
    DEFAULT_PTT_KEY, DEFAULT_RUN_IN_BACKGROUND, DEFAULT_SPEAKER_VOLUME, DEFAULT_TOASTS_ENABLED,
    DEFAULT_VOICE_GATEWAY_URL, DEFAULT_VOICE_NAME, DesktopConfig, ENV_ALLOWED_WRITE_PROCESSES,
    ENV_ORION_ECHO_DUCKING, ENV_ORION_MIC_GAIN, ENV_ORION_RUN_IN_BACKGROUND,
    ENV_ORION_SPEAKER_VOLUME, ENV_ORION_THEME, ENV_ORION_THEME_MODE, ENV_ORION_TOASTS,
    MAX_HUD_POLL_INTERVAL_MS, MAX_MIC_GAIN, MAX_SAFE_GPU_PSU_CAP_W, MAX_SPEAKER_VOLUME,
    MIN_HUD_POLL_INTERVAL_MS, MIN_SAFE_GPU_PSU_CAP_W, OperatorLoadout, SecretToken, ThemeMode,
    default_hud_poll_interval_ms, default_mic_gain, default_mic_mode, default_run_in_background,
    default_speaker_volume, default_toasts_enabled, parse_process_list, validate_api_url,
    validate_audio_level, validate_gpu_psu_cap, validate_hud_poll_interval, validate_process_name,
    validate_ptt_key, validate_voice_gateway_url,
};
pub use i18n::{ConnectionStateKind, I18n, I18nKey, Locale, MicModeKind, MoodKind};
