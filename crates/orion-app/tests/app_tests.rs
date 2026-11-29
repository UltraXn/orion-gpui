//! Integration and unit tests for Orion GPUI Desktop Application (`orion-app`).

use clap::Parser;
use orion_config::i18n::{I18n, Locale};
use orion_hud_mood::MoodBadgePanel;
use orion_hud_telemetry::TelemetryPanel;
use orion_hud_tools::ToolsAndOsConsole;
use orion_hud_waveform::WaveformPanel;
use orion_protocol::mood::{MoodSnapshot, MoodType};
use orion_protocol::telemetry::GpuTelemetry;
use orion_protocol::voice::{ConnectionStatus, ListeningMode};
use orion_state::store::OrionHudStore;
use orion_theme::OrionTheme;

// Re-declare CLI args struct matching main.rs for testing
#[derive(Parser, Debug)]
struct TestCliArgs {
    #[arg(long, default_value_t = false)]
    pub mcp_stdio: bool,

    #[arg(long)]
    pub voice_gateway_url: Option<String>,

    #[arg(long)]
    pub api_url: Option<String>,

    #[arg(long)]
    pub locale: Option<String>,

    #[arg(long)]
    pub voice: Option<String>,
}

#[test]
fn test_cli_parsing_defaults() {
    let args = TestCliArgs::parse_from(["orion-gpui"]);
    assert!(!args.mcp_stdio);
    assert!(args.voice_gateway_url.is_none());
    assert!(args.api_url.is_none());
    assert!(args.locale.is_none());
    assert!(args.voice.is_none());
}

#[test]
fn test_cli_parsing_mcp_flag() {
    let args = TestCliArgs::parse_from(["orion-gpui", "--mcp-stdio"]);
    assert!(args.mcp_stdio);
}

#[test]
fn test_cli_parsing_overrides() {
    let args = TestCliArgs::parse_from([
        "orion-gpui",
        "--voice-gateway-url",
        "ws://192.168.1.50:8765/ws/voice",
        "--api-url",
        "http://192.168.1.50:8000",
        "--locale",
        "en",
        "--voice",
        "Charon",
    ]);

    assert_eq!(
        args.voice_gateway_url.as_deref(),
        Some("ws://192.168.1.50:8765/ws/voice")
    );
    assert_eq!(args.api_url.as_deref(), Some("http://192.168.1.50:8000"));
    assert_eq!(args.locale.as_deref(), Some("en"));
    assert_eq!(args.voice.as_deref(), Some("Charon"));
}

#[test]
fn test_hud_subpanels_initialization_and_snapshot_sync() {
    let store = OrionHudStore::new();
    let theme = OrionTheme::new();
    let i18n = I18n::new(Locale::Es);

    // Seed test state in store
    store.set_connection(ConnectionStatus::Connected);
    store.set_listening_mode(ListeningMode::Continuous);

    let telemetry = GpuTelemetry {
        temperature_c: 68,
        power_draw_w: 210.0,
        vram_used_mb: 6144,
        vram_total_mb: 12288,
        ..Default::default()
    };
    store.update_telemetry(telemetry);

    let mood = MoodSnapshot {
        current_mood: MoodType::Focus,
        energy: 0.95,
        ..Default::default()
    };
    store.update_mood(mood);

    let snapshot = store.snapshot();
    assert_eq!(snapshot.connection, ConnectionStatus::Connected);
    assert_eq!(snapshot.listening_mode, ListeningMode::Continuous);
    assert_eq!(snapshot.telemetry.temperature_c, 68);
    assert_eq!(snapshot.mood.current_mood, MoodType::Focus);

    // Initialize all child HUD panels
    let mut waveform = WaveformPanel::new(i18n, theme);
    waveform.update_from_snapshot(&snapshot, None);
    assert_eq!(waveform.connection_status, ConnectionStatus::Connected);

    let mut tel_panel = TelemetryPanel::new(theme, i18n);
    tel_panel.update_telemetry(snapshot.telemetry.clone());
    assert_eq!(tel_panel.telemetry.power_draw_w, 210.0);

    let mut mood_panel = MoodBadgePanel::new(i18n, theme);
    mood_panel.update_from_snapshot(&snapshot, None);
    assert_eq!(mood_panel.mood.current_mood, MoodType::Focus);

    let mut tools_console = ToolsAndOsConsole::new(i18n, theme);
    tools_console.update_from_snapshot(&snapshot, None);
    assert!(tools_console.is_expanded);
}

#[test]
fn test_instantaneous_barge_in_and_flush_state() {
    let store = OrionHudStore::new();

    // Push output bars
    let active_bars = vec![0.8; 48];
    store.push_output_bars(&active_bars);
    assert!(store.snapshot().output_active);

    // Call barge-in clear
    store.clear_output_audio_visuals();
    let snapshot = store.snapshot();
    assert!(!snapshot.output_active);
    assert_eq!(snapshot.output_rms, 0.0);
}
