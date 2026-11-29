//! Main binary entry point for OrionXn GPUI Desktop HUD.

use std::sync::Arc;
use std::time::Duration;

use clap::Parser;
use gpui::{
    App, AppContext, Application, Bounds, TitlebarOptions, WindowBounds, WindowDecorations,
    WindowOptions, px, size,
};
use orion_app::app::OrionHudApp;
use orion_app::bridge::AppBridge;
use orion_app::build_initial_store;
use orion_app::cli::CliArgs;
use orion_app::settings_panel::default_settings_path;
use orion_app::tray::{
    apply_main_window_icon_by_title, resolve_initial_tray_hide, show_main_window_by_title,
};
use orion_config::config::DesktopConfig;
use orion_config::i18n::{I18n, I18nKey};
use orion_theme::{OrionAssets, OrionTheme, embedded_font_cows};
use tracing::{info, warn};

/// How long `main` waits for the bridge (WS close, mic pause) after the window closes.
const BRIDGE_SHUTDOWN_TIMEOUT: Duration = Duration::from_secs(2);

/// Per-monitor DPI awareness (QA-3 Q3-11), so UIA rectangles and gpui pixels agree on
/// mixed-DPI setups. Harmless if the embedded gpui manifest already set it.
#[cfg(windows)]
fn enable_dpi_awareness() {
    use windows::Win32::UI::HiDpi::{
        DPI_AWARENESS_CONTEXT_PER_MONITOR_AWARE_V2, SetProcessDpiAwarenessContext,
    };
    // SAFETY: process-wide setting applied once at startup, before any window exists.
    if let Err(e) =
        unsafe { SetProcessDpiAwarenessContext(DPI_AWARENESS_CONTEXT_PER_MONITOR_AWARE_V2) }
    {
        tracing::debug!("Per-monitor DPI awareness not changed (already set?): {e}");
    }
}

#[cfg(not(windows))]
fn enable_dpi_awareness() {}

fn main() {
    let args = CliArgs::parse();

    // Initialize tracing logger
    tracing_subscriber::fmt()
        .with_env_filter(
            tracing_subscriber::EnvFilter::try_from_default_env()
                .unwrap_or_else(|_| tracing_subscriber::EnvFilter::new("info")),
        )
        .init();

    info!("Launching OrionXn GPUI HUD Client (mock={})...", args.mock);
    enable_dpi_awareness();

    // Resolve configuration from settings.toml + environment variables + CLI overrides (S14/S18)
    let settings_path = default_settings_path();
    let mut config = match DesktopConfig::load_from_path_with_env(&settings_path) {
        Ok(cfg) => cfg,
        Err(err) => {
            warn!(
                "Failed to load {} ({err}); falling back to environment defaults",
                settings_path.display()
            );
            DesktopConfig::from_env()
        }
    };
    args.apply_to_config(&mut config);

    // Reactive store seeded with `--mic-mode` / `--voice` (a muted start stays muted).
    let store = build_initial_store(&config);

    // Start background Tokio bridge (with WebSocket, audio in/out, HTTP and hardware probe)
    let bridge = Arc::new(AppBridge::start(config.clone(), store.clone(), args.mock));
    let bridge_shutdown = Arc::clone(&bridge);

    let store_app = store.clone();
    let bridge_app = Arc::clone(&bridge);
    let locale = config.locale;
    let theme_mode = config.theme_mode;
    let start_minimized = args.start_minimized && config.run_in_background;

    // Launch native GPUI application event loop on main thread (DX12 hardware accelerated)
    Application::new()
        .with_assets(OrionAssets)
        .run(move |cx: &mut App| {
            let fonts_loaded = match cx.text_system().add_fonts(embedded_font_cows()) {
                Ok(()) => {
                    let names = cx.text_system().all_font_names();
                    let has_geist = names.iter().any(|n| n.eq_ignore_ascii_case("Geist"));
                    let has_mono = names.iter().any(|n| n.eq_ignore_ascii_case("Geist Mono"));
                    if has_geist && has_mono {
                        info!("fonts: Geist, Geist Mono registradas");
                        true
                    } else {
                        warn!(
                            has_geist,
                            has_mono,
                            "add_fonts succeeded but Geist families were not listed; using Plan B fallback"
                        );
                        false
                    }
                }
                Err(err) => {
                    warn!("Failed to register embedded Geist fonts ({err}); using Plan B fallback");
                    false
                }
            };

            let i18n = I18n::new(locale);
            let window_title = i18n.t(I18nKey::WindowTitle).to_string();
            let bounds = Bounds::centered(None, size(px(1440.0), px(900.0)), cx);
            let window_options = WindowOptions {
                window_bounds: Some(WindowBounds::Windowed(bounds)),
                titlebar: Some(TitlebarOptions {
                    title: Some(window_title.clone().into()),
                    appears_transparent: true,
                    traffic_light_position: None,
                }),
                window_decorations: Some(WindowDecorations::Client),
                show: !start_minimized,
                ..Default::default()
            };

            let bridge = Arc::clone(&bridge_app);
            let store = store_app.clone();
            let theme = OrionTheme::for_mode(theme_mode, fonts_loaded);

            let handle = cx.open_window(window_options, move |window, cx| {
                cx.new(|cx| OrionHudApp::new(bridge, store, i18n, theme, window, cx))
            });
            if let Ok(handle) = handle {
                let _ = apply_main_window_icon_by_title(&window_title);
                let _ = handle.update(cx, |app, window, _cx| {
                    app.main_window = Some(handle.into());
                    let hidden = resolve_initial_tray_hide(start_minimized, app.has_tray());
                    app.is_hidden_to_tray = hidden;
                    if start_minimized && !hidden {
                        let _ = show_main_window_by_title(&window_title);
                        window.activate_window();
                    }
                });
            }
        });

    // Clean graceful shutdown of background runtime after GPUI window closes
    info!("GPUI application closed. Initiating background runtime shutdown...");
    if !bridge_shutdown.shutdown_and_join(BRIDGE_SHUTDOWN_TIMEOUT) {
        warn!("Background bridge did not stop within {BRIDGE_SHUTDOWN_TIMEOUT:?}; exiting anyway");
    }
}
