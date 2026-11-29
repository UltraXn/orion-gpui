//! Main GPUI Application View (`OrionHudApp`) combining all HUD panels.
//!
//! Layout:
//! - Top: Control bar with connection pill, Continuous/PTT/Mute toggle, Interrupt button,
//!   voice preset, ES/EN locale toggle, and Drawer toggle.
//! - Center:
//!   - Dynamic dual waveform panel (`WaveformPanel` from `orion-hud-waveform`).
//!   - RTX 3080 Ti hardware telemetry panel (`TelemetryPanel` from `orion-hud-telemetry`).
//!   - Emotional mood badge & personality telemetry (`MoodBadgePanel` from `orion-hud-mood`).
//! - Right: Sliding Drawer with Tools execution log, live transcription, and Windows UIA tree
//!   (`ToolsAndOsConsole` from `orion-hud-tools`).
//!
//! UI thread rules (QA-4 Q4-09, Q4-13): bridge events are coalesced (Ã¢â€°Â¤ ~60 syncs/s), the
//! store is only snapshotted when its version changed, `render` reads a cached status
//! summary, and the waveform animation runs on its own ~30 FPS ticker.

use std::path::PathBuf;
use std::rc::Rc;
use std::sync::Arc;
use std::time::{Duration, Instant};

use gpui::{
    AnyWindowHandle, App, Context, Div, Entity, FocusHandle, IntoElement, KeyDownEvent, KeyUpEvent,
    Render, ScrollHandle, Subscription, Window, div, prelude::*, px,
};
use orion_config::config::{
    DesktopConfig, MAX_MIC_GAIN, MAX_SPEAKER_VOLUME, OperatorLoadout, ThemeMode,
    validate_audio_level, validate_gpu_psu_cap, validate_ptt_key,
};
use orion_config::i18n::{I18n, I18nKey, Locale};
use orion_hud_mood::MoodBadgePanel;
use orion_hud_telemetry::TelemetryPanel;
use orion_hud_tools::{
    CodingJobAbortHandler, OsActionDecision, OsDecisionHandler, ToolsAndOsConsole,
    TranscriptConfig, render_approval_card, render_transcript_feed_with_id,
};
use orion_hud_waveform::WaveformPanel;
use orion_protocol::voice::{ListeningMode, TranscriptEntry};
use orion_state::store::{HudStatusSummary, OrionHudStore};
use orion_state::{ApprovalArmGate, HudSnapshot, PendingOsAction, TriSystemHealth};
use orion_theme::brand::BrandTokens;
use orion_theme::{OrionTheme, brand_tokens_for_mode};

use crate::bridge::AppBridge;
use crate::controls::{ControlBarProps, render_control_bar};
use crate::events::coalesce_events;
use crate::footer::{FooterProps, render_footer};
use crate::hotkeys::{HotkeyAction, map_key_down_full, releases_ptt_on_key_up_for};
use crate::layout::hud_layout_v2;
use crate::listening_mode_from_config;
use crate::settings_panel::{
    EscapeWithSettings, SettingsPanelProps, SettingsPanelState, default_settings_path,
    render_settings_panel, resolve_escape_action_with_settings,
};
use crate::toast_manager::ToastManager;
use crate::tray::{
    CloseBehavior, TrayAction, TrayController, TrayLabels, hide_main_window_by_title,
    resolve_window_close_behavior, show_main_window_by_title,
};

/// Minimum spacing between two store syncs driven by bridge events (~60 Hz).
pub const UI_SYNC_INTERVAL: Duration = Duration::from_millis(16);

/// Waveform animation period while active (~60 Hz).
pub const WAVEFORM_TICK: Duration = Duration::from_micros(16_667);

/// Returns `true` only when the right drawer is open and holds a visible approval card,
/// preventing `Esc` from silently denying a hidden approval when the drawer is collapsed.
pub fn has_visible_pending_approval(is_drawer_open: bool, console_has_pending: bool) -> bool {
    is_drawer_open && console_has_pending
}

/// Immediately removes a resolved confirmation token from the local settings-view approval queue
/// and rearms a fresh 600 ms [`ApprovalArmGate`] for the promoted next card (preventing double-click
/// or stale-card flashes before the async `StateUpdated` round-trip, `W4-2`).
pub fn dismiss_settings_pending_approval(
    pending_actions: &mut Vec<PendingOsAction>,
    arm_gate: &mut Option<(String, ApprovalArmGate)>,
    token: &str,
    now: Instant,
) {
    pending_actions.retain(|a| a.confirmation_token != token);
    match pending_actions.first() {
        Some(front) => {
            let same = arm_gate
                .as_ref()
                .is_some_and(|(tok, _)| tok == &front.confirmation_token);
            if !same {
                *arm_gate = Some((front.confirmation_token.clone(), ApprovalArmGate::new(now)));
            }
        }
        None => *arm_gate = None,
    }
}

/// Clears the hidden-to-tray flag and reports whether the HUD was previously hidden.
pub fn apply_tray_restore_state(is_hidden_to_tray: &mut bool) -> bool {
    let was_hidden = *is_hidden_to_tray;
    *is_hidden_to_tray = false;
    was_hidden
}

/// Resolution produced while Settings Bind-on-Press PTT capture is listening (`S24c`).
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum PttCaptureDecision {
    Ignore,
    Cancel,
    QuitRequested,
    Bind(String),
    Invalid(String),
}

/// Pure resolver for Bind-on-Press PTT key capture (`S24c`):
/// ignores auto-repeats and modified shortcuts except `Ctrl+Q`/`Cmd+Q`, cancels on `Esc`,
/// and validates bare keystrokes against `validate_ptt_key`.
pub fn resolve_ptt_capture_key(
    key: &str,
    ctrl_or_platform: bool,
    any_modifier: bool,
    is_held: bool,
) -> PttCaptureDecision {
    if is_held {
        return PttCaptureDecision::Ignore;
    }
    if ctrl_or_platform && key.eq_ignore_ascii_case("q") {
        return PttCaptureDecision::QuitRequested;
    }
    if any_modifier {
        return PttCaptureDecision::Ignore;
    }
    if key.eq_ignore_ascii_case("escape") || key.eq_ignore_ascii_case("esc") {
        return PttCaptureDecision::Cancel;
    }
    match validate_ptt_key(key) {
        Ok(valid) => PttCaptureDecision::Bind(valid),
        Err(err) => PttCaptureDecision::Invalid(err.to_string()),
    }
}

struct VoiceRule {
    trace: crate::voice_trace::VoiceTrace,
    theme: OrionTheme,
}

impl Render for VoiceRule {
    fn render(&mut self, window: &mut Window, _cx: &mut Context<Self>) -> impl IntoElement {
        let fraction = self.trace.fraction(Instant::now());
        if self.trace.active && fraction < 1.0 {
            window.request_animation_frame();
        }
        div().w_full().h(px(2.0)).bg(self.theme.line_soft()).child(
            div()
                .h_full()
                .w(gpui::relative(fraction))
                .bg(self.theme.accent()),
        )
    }
}

/// Root GPUI View representing the OrionXn Desktop HUD client.
pub struct OrionHudApp {
    pub theme: OrionTheme,
    pub brand_tokens: BrandTokens,
    pub fonts_loaded: bool,
    pub i18n: I18n,
    pub config: DesktopConfig,
    pub settings_path: PathBuf,
    pub store: OrionHudStore,
    pub bridge: Arc<AppBridge>,
    pub waveform_panel: Entity<WaveformPanel>,
    voice_rule: Entity<VoiceRule>,
    pub telemetry_panel: Entity<TelemetryPanel>,
    pub mood_panel: Entity<MoodBadgePanel>,
    pub tools_console: Entity<ToolsAndOsConsole>,
    pub toast_manager: ToastManager,
    pub is_drawer_open: bool,
    pub is_settings_open: bool,
    pub settings_state: SettingsPanelState,
    pub ptt_active: bool,
    pub focus_handle: FocusHandle,
    /// Cheap header view of the store used by `render` and the shortcuts.
    status: HudStatusSummary,
    /// Cached transcript entries rendered in the always-visible bottom-left bento cell.
    transcript_entries: Vec<TranscriptEntry>,
    bottom_transcript_scroll: ScrollHandle,
    settings_scroll: ScrollHandle,
    mic_rms: f32,
    peak_power_watts_session: f32,
    recent_blocked_processes: Vec<String>,
    tri_system_health: TriSystemHealth,
    pending_actions: Vec<PendingOsAction>,
    settings_approval_arm_gate: Option<(String, ApprovalArmGate)>,
    /// Session start instant and monotonic session tool counters for the 30 px footer.
    session_started_at: Instant,
    tools_total_session: u64,
    tools_blocked_session: u64,
    /// Store version of the last panel sync.
    synced_version: u64,
    pub main_window: Option<AnyWindowHandle>,
    window_title: String,
    tray: Option<TrayController>,
    pub is_hidden_to_tray: bool,
    quit_requested: bool,
    minimized_toast_shown: bool,
    _subscriptions: Vec<Subscription>,
}

impl OrionHudApp {
    /// Constructs a new `OrionHudApp` instance, initializes child HUD panels, focuses the
    /// root (so shortcuts work before the first click, Q4-06) and starts the UI loops.
    pub fn new(
        bridge: Arc<AppBridge>,
        store: OrionHudStore,
        i18n: I18n,
        theme: OrionTheme,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> Self {
        let snapshot = store.snapshot();
        let focus_handle = cx.focus_handle();
        window.focus(&focus_handle);

        let voice_rule = cx.new(|_| {
            let mut trace = crate::voice_trace::VoiceTrace::new();
            trace.set_active(
                snapshot.is_connected()
                    && !snapshot.is_interrupted
                    && snapshot.listening_mode == ListeningMode::Continuous,
                Instant::now(),
                false,
            );
            VoiceRule { trace, theme }
        });
        let waveform_panel = cx.new(|_| {
            let mut p = WaveformPanel::new(i18n, theme);
            p.update_from_snapshot(&snapshot, None);
            p
        });

        let telemetry_panel = cx.new(|_| {
            let mut p = TelemetryPanel::new(theme, i18n);
            p.update_telemetry(snapshot.telemetry.clone());
            p.set_history_samples(snapshot.telemetry_history.clone());
            p
        });

        let mood_panel = cx.new(|_| {
            let mut p = MoodBadgePanel::new(i18n, theme);
            p.update_from_snapshot(&snapshot, None);
            p
        });

        let tools_console = cx.new(|_| {
            let mut p = ToolsAndOsConsole::new(i18n, theme);
            p.update_from_snapshot(&snapshot, None);
            p
        });

        let bridge_abort = Arc::clone(&bridge);
        let on_abort: CodingJobAbortHandler =
            Rc::new(move |job_id: &str, _window: &mut Window, _app: &mut App| {
                bridge_abort.abort_coding_job(job_id.to_string());
            });
        tools_console.update(cx, |console, _cx| {
            console.set_on_abort(on_abort);
        });

        Self::spawn_event_loop(&bridge, cx);
        Self::spawn_waveform_ticker(cx);
        Self::spawn_toast_ticker(cx);

        // S23: Start native Windows System Tray controller (disabled during unit tests).
        let tray = if cfg!(test) {
            None
        } else {
            match TrayController::start(TrayLabels::from_i18n(&i18n)) {
                Ok(controller) => {
                    Self::spawn_tray_loop(controller.receiver(), cx);
                    Some(controller)
                }
                Err(err) => {
                    tracing::warn!("System tray unavailable ({err}); close button will quit");
                    None
                }
            }
        };

        // NEW-2 + S23: Route window close through fail-safe `resolve_window_close_behavior`
        // (hide to tray when enabled & tray active; otherwise close all toast popups and quit).
        let weak_close = cx.weak_entity();
        window.on_window_should_close(cx, move |_window, cx| {
            weak_close
                .update(cx, |app, cx| app.handle_window_should_close(cx))
                .unwrap_or(true)
        });

        let subscriptions = vec![
            // HUD Approve / Deny Ã¢â€ â€™ bridge Ã¢â€ â€™ OS action executor (Q4-15).
            cx.subscribe(
                &tools_console,
                |app, _console, decision: &OsActionDecision, _cx| {
                    app.bridge
                        .confirm_os_action(decision.token.clone(), decision.approve);
                },
            ),
            // Losing focus with PTT held would leave PTT transmitting (Q4-14), and leaving
            // Bind-on-Press PTT capture armed across alt-tab would hijack the next keypress.
            // Regaining focus re-arms every visible approval surface: the click that activates
            // the window must never land on an already armed Approve (FIX-15 M-3).
            cx.observe_window_activation(window, |app, window, cx| {
                if !window.is_window_active() {
                    if app.ptt_active {
                        app.handle_ptt_press(false, cx);
                    }
                    if app.settings_state.is_capturing_ptt {
                        app.settings_state.is_capturing_ptt = false;
                        app.settings_state.ptt_error = None;
                        cx.notify();
                    }
                } else {
                    app.tools_console.update(cx, |console, cx| {
                        console.rearm_visible_approval();
                        cx.notify();
                    });
                    if let Some(front) = app.pending_actions.first() {
                        app.settings_approval_arm_gate = Some((
                            front.confirmation_token.clone(),
                            ApprovalArmGate::new(Instant::now()),
                        ));
                    }
                    cx.notify();
                }
            }),
        ];

        let config = bridge.config.clone();
        let fonts_loaded = theme.typography.font_ui.eq_ignore_ascii_case("Geist");
        let toast_manager =
            ToastManager::new(config.toasts_enabled).with_approval_ttl(bridge.approval_timeout());
        let brand_tokens = brand_tokens_for_mode(theme.mode());
        let settings_approval_arm_gate = snapshot.pending_actions.first().map(|p| {
            (
                p.confirmation_token.clone(),
                ApprovalArmGate::new(Instant::now()),
            )
        });

        let window_title = i18n.t(I18nKey::WindowTitle).to_string();

        Self {
            theme,
            brand_tokens,
            fonts_loaded,
            i18n,
            config,
            settings_path: default_settings_path(),
            status: store.status_summary(),
            transcript_entries: snapshot.transcript_entries,
            bottom_transcript_scroll: ScrollHandle::new(),
            settings_scroll: ScrollHandle::new(),
            mic_rms: snapshot.mic_rms,
            peak_power_watts_session: snapshot.peak_power_watts_session,
            recent_blocked_processes: snapshot.recent_blocked_processes,
            tri_system_health: snapshot.tri_system_health,
            pending_actions: snapshot.pending_actions,
            settings_approval_arm_gate,
            session_started_at: Instant::now(),
            tools_total_session: snapshot.tools_total_session,
            tools_blocked_session: snapshot.tools_blocked_session,
            synced_version: snapshot.version,
            store,
            bridge,
            waveform_panel,
            voice_rule,
            telemetry_panel,
            mood_panel,
            tools_console,
            toast_manager,
            is_drawer_open: true,
            is_settings_open: false,
            settings_state: SettingsPanelState::default(),
            ptt_active: false,
            focus_handle,
            main_window: None,
            window_title,
            tray,
            is_hidden_to_tray: false,
            quit_requested: false,
            minimized_toast_shown: false,
            _subscriptions: subscriptions,
        }
    }

    /// Returns `true` when the native system tray icon is registered and active.
    pub fn has_tray(&self) -> bool {
        self.tray.is_some()
    }

    fn spawn_tray_loop(rx: async_channel::Receiver<TrayAction>, cx: &mut Context<Self>) {
        cx.spawn(async move |this, cx| {
            while let Ok(action) = rx.recv().await {
                let alive = this
                    .update(&mut *cx, |app, cx| match action {
                        TrayAction::ShowHud => app.show_from_tray(cx),
                        TrayAction::HideHud => app.hide_to_tray(cx),
                        TrayAction::ToggleMute => app.toggle_mute(cx),
                        TrayAction::Quit => app.request_full_quit(cx),
                    })
                    .is_ok();
                if !alive {
                    break;
                }
            }
        })
        .detach();
    }

    fn hide_to_tray(&mut self, cx: &mut Context<Self>) {
        if self.ptt_active {
            self.handle_ptt_press(false, cx);
        }
        let _ = hide_main_window_by_title(&self.window_title);
        self.is_hidden_to_tray = true;
        if !self.minimized_toast_shown && self.config.toasts_enabled {
            self.minimized_toast_shown = true;
            let now = Instant::now();
            if self
                .toast_manager
                .push_info_toast(
                    self.i18n.t(I18nKey::BackgroundMinimizedToastTitle),
                    self.i18n.t(I18nKey::BackgroundMinimizedToastBody),
                    now,
                )
                .is_some()
            {
                let i18n = self.i18n;
                let brand = self.brand_tokens;
                let bridge = Arc::clone(&self.bridge);
                let main_window = self.main_window;
                self.toast_manager
                    .sync_windows(cx, &i18n, &brand, &bridge, main_window, now);
            }
        }
        cx.notify();
    }

    /// Restores and activates the HUD window synchronously inside a `Window` update context
    /// (for example when clicking `ViewInHud` on a floating toast while minimized to tray).
    pub fn restore_from_tray(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        apply_tray_restore_state(&mut self.is_hidden_to_tray);
        let _ = show_main_window_by_title(&self.window_title);
        window.activate_window();
        cx.notify();
    }

    fn show_from_tray(&mut self, cx: &mut Context<Self>) {
        apply_tray_restore_state(&mut self.is_hidden_to_tray);
        let _ = show_main_window_by_title(&self.window_title);
        if let Some(main) = self.main_window {
            let _ = main.update(cx, |_, win, _| {
                win.activate_window();
            });
        }
        cx.notify();
    }

    /// Evaluates fail-safe close behavior (`S23` + `NEW-2`): returns `false` to keep the app
    /// running in the background tray, or `true` after tearing down toasts and tray icon.
    pub fn handle_window_should_close(&mut self, cx: &mut Context<Self>) -> bool {
        match resolve_window_close_behavior(
            self.config.run_in_background,
            self.quit_requested,
            self.tray.is_some(),
        ) {
            CloseBehavior::HideToBackground => {
                self.hide_to_tray(cx);
                false
            }
            CloseBehavior::QuitApplication => {
                self.toast_manager.close_all_windows(cx);
                if let Some(tray) = &self.tray {
                    tray.shutdown();
                }
                true
            }
        }
    }

    /// Triggered by the custom integrated `Ãƒâ€”` window button (`S23`).
    pub fn handle_window_close_request(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        if self.handle_window_should_close(cx) {
            window.remove_window();
            cx.quit();
        }
    }

    /// Explicitly quits OrionXn completely (`Ctrl+Q`, tray menu Quit, or Settings Quit button).
    pub fn request_full_quit(&mut self, cx: &mut Context<Self>) {
        self.quit_requested = true;
        self.toast_manager.close_all_windows(cx);
        if let Some(tray) = &self.tray {
            tray.shutdown();
        }
        cx.quit();
    }

    /// Toggles `run_in_background` mode and persists atomically (`S23`).
    pub fn toggle_run_in_background(&mut self, cx: &mut Context<Self>) {
        self.config.run_in_background = !self.config.run_in_background;
        self.persist_config();
        cx.notify();
    }

    /// Drains bridge events in batches and syncs at most every [`UI_SYNC_INTERVAL`].
    /// Stops when the view is dropped.
    fn spawn_event_loop(bridge: &AppBridge, cx: &mut Context<Self>) {
        let event_rx = bridge.event_rx.clone();
        cx.spawn(async move |this, cx| {
            while let Ok(first) = event_rx.recv().await {
                let batch = coalesce_events(first, &event_rx);
                for msg in &batch.errors {
                    tracing::warn!("Bridge error: {msg}");
                }
                let alive = this
                    .update(&mut *cx, |app, cx| {
                        if batch.interrupted {
                            app.waveform_panel
                                .update(cx, |panel, cx| panel.trigger_interrupted(Some(cx)));
                        }
                        if batch.dirty {
                            app.sync_from_store(cx);
                        } else {
                            let now = Instant::now();
                            app.toast_manager.tick_and_resolve_expired(&app.bridge, now);
                            let i18n = app.i18n;
                            let brand = app.brand_tokens;
                            let bridge = Arc::clone(&app.bridge);
                            let main_window = app.main_window;
                            app.toast_manager.sync_windows(
                                cx,
                                &i18n,
                                &brand,
                                &bridge,
                                main_window,
                                now,
                            );
                        }
                    })
                    .is_ok();
                if !alive {
                    break;
                }
                cx.background_executor().timer(UI_SYNC_INTERVAL).await;
            }
        })
        .detach();
    }

    /// Smooth active audio at display cadence and keep interruption deadlines alive in the tray.
    fn spawn_waveform_ticker(cx: &mut Context<Self>) {
        cx.spawn(async move |this, cx| {
            let mut previous = Instant::now();
            let mut delay = WAVEFORM_TICK;
            loop {
                cx.background_executor().timer(delay).await;
                let now = Instant::now();
                let elapsed = now.saturating_duration_since(previous);
                previous = now;
                let Ok(moving) = this.update(&mut *cx, |app, cx| {
                    let hidden = app.is_hidden_to_tray;
                    let (moving, expired) = app.waveform_panel.update(cx, |panel, cx| {
                        let was_interrupted = panel.is_interrupted;
                        let moving = if hidden {
                            panel.expire_interrupted(now);
                            false
                        } else {
                            panel.tick_elapsed(elapsed, Some(cx))
                        };
                        (moving, was_interrupted && !panel.is_interrupted)
                    });
                    if expired {
                        app.store.clear_interrupted();
                    }
                    moving
                }) else {
                    break;
                };
                delay = if moving {
                    WAVEFORM_TICK
                } else {
                    Duration::from_millis(33)
                };
            }
        })
        .detach();
    }

    /// Advances toast expiration every 1 second independently of bridge events (T-8).
    fn spawn_toast_ticker(cx: &mut Context<Self>) {
        cx.spawn(async move |this, cx| {
            loop {
                cx.background_executor().timer(Duration::from_secs(1)).await;
                let alive = this
                    .update(&mut *cx, |app, cx| {
                        // Refresh live approval TTL countdown even when toasts are disabled.
                        if app.tools_console.read(cx).has_pending_approval() {
                            app.tools_console.update(cx, |_, cx| cx.notify());
                        }
                        // Refresh relative telemetry age ("hace N s") and footer session uptime ("SesiÃƒÂ³n X min")
                        // even when `--no-toasts` is active or telemetry samples pause.
                        app.telemetry_panel.update(cx, |_, cx| cx.notify());
                        cx.notify();
                        if !app.toast_manager.is_enabled() {
                            return;
                        }
                        let now = Instant::now();
                        app.toast_manager.tick_and_resolve_expired(&app.bridge, now);
                        let i18n = app.i18n;
                        let brand = app.brand_tokens;
                        let bridge = Arc::clone(&app.bridge);
                        let main_window = app.main_window;
                        app.toast_manager.sync_windows(
                            cx,
                            &i18n,
                            &brand,
                            &bridge,
                            main_window,
                            now,
                        );
                    })
                    .is_ok();
                if !alive {
                    break;
                }
            }
        })
        .detach();
    }

    /// Synchronizes all panels from the store, only if it changed since the last sync.
    pub fn sync_from_store(&mut self, cx: &mut Context<Self>) {
        let Some(snapshot) = self.store.snapshot_if_newer(self.synced_version) else {
            return;
        };
        self.apply_snapshot(&snapshot, cx);
    }

    fn sync_voice_rule(&mut self, cx: &mut Context<Self>) {
        let active = self.status.connection.is_connected()
            && !self.status.is_interrupted
            && match self.status.listening_mode {
                ListeningMode::Continuous => true,
                ListeningMode::PushToTalk => self.ptt_active,
                ListeningMode::Muted => false,
            };
        if self.voice_rule.read(cx).trace.active != active {
            self.voice_rule.update(cx, |rule, cx| {
                rule.trace.set_active(
                    active,
                    Instant::now(),
                    active && crate::voice_trace::animations_enabled(),
                );
                cx.notify();
            });
        }
    }

    fn apply_snapshot(&mut self, snapshot: &HudSnapshot, cx: &mut Context<Self>) {
        self.synced_version = snapshot.version;
        self.tools_total_session = snapshot.tools_total_session;
        self.tools_blocked_session = snapshot.tools_blocked_session;
        self.mic_rms = snapshot.mic_rms;
        self.peak_power_watts_session = snapshot.peak_power_watts_session;
        self.recent_blocked_processes = snapshot.recent_blocked_processes.clone();
        self.tri_system_health = snapshot.tri_system_health.clone();
        self.pending_actions = snapshot.pending_actions.clone();
        self.sync_settings_approval_arm_gate(Instant::now());
        if self.transcript_entries != snapshot.transcript_entries {
            self.transcript_entries = snapshot.transcript_entries.clone();
            self.bottom_transcript_scroll.scroll_to_bottom();
        }
        self.status = HudStatusSummary {
            version: snapshot.version,
            connection: snapshot.connection.clone(),
            listening_mode: snapshot.listening_mode,
            model: snapshot.model.clone(),
            voice: snapshot.voice.clone(),
            is_interrupted: snapshot.is_interrupted,
        };

        self.sync_voice_rule(cx);
        self.waveform_panel.update(cx, |panel, cx| {
            panel.update_from_snapshot(snapshot, Some(cx));
        });
        self.telemetry_panel.update(cx, |panel, cx| {
            panel.update_telemetry(snapshot.telemetry.clone());
            panel.set_history_samples(snapshot.telemetry_history.clone());
            cx.notify();
        });
        self.mood_panel.update(cx, |panel, cx| {
            panel.update_from_snapshot(snapshot, Some(cx));
        });
        self.tools_console.update(cx, |panel, cx| {
            panel.update_from_snapshot(snapshot, Some(cx));
        });

        // Synchronize desktop toasts + drain background fallback notices
        let now = Instant::now();
        for notice in self.bridge.drain_info_notices() {
            let _ = self.toast_manager.push_info_toast(
                self.i18n.t(I18nKey::SettingsSectionAudio),
                notice,
                now,
            );
        }
        self.toast_manager
            .sync_pending_actions(&self.store, &self.i18n, now);
        self.toast_manager
            .sync_power_spike(&snapshot.telemetry, now);
        self.toast_manager
            .tick_and_resolve_expired(&self.bridge, now);
        let i18n = self.i18n;
        let brand = self.brand_tokens;
        let bridge = Arc::clone(&self.bridge);
        let main_window = self.main_window;
        self.toast_manager
            .sync_windows(cx, &i18n, &brand, &bridge, main_window, now);

        cx.notify();
    }

    fn sync_settings_approval_arm_gate(&mut self, now: Instant) {
        match self.pending_actions.first() {
            Some(front) => {
                let same = self
                    .settings_approval_arm_gate
                    .as_ref()
                    .is_some_and(|(tok, _)| tok == &front.confirmation_token);
                if !same {
                    self.settings_approval_arm_gate =
                        Some((front.confirmation_token.clone(), ApprovalArmGate::new(now)));
                }
            }
            None => self.settings_approval_arm_gate = None,
        }
    }

    fn dismiss_settings_pending_token(&mut self, token: &str) {
        dismiss_settings_pending_approval(
            &mut self.pending_actions,
            &mut self.settings_approval_arm_gate,
            token,
            Instant::now(),
        );
    }

    fn persist_config(&mut self) {
        match self.config.save_atomic(&self.settings_path) {
            Ok(()) => self.settings_state.save_error = None,
            Err(err) => {
                tracing::warn!("Failed to save {}: {err}", self.settings_path.display());
                self.settings_state.save_error = Some(err.to_string());
            }
        }
    }

    /// Triggers instantaneous barge-in interrupt: flushes audio and updates visuals.
    pub fn trigger_interrupt(&mut self, cx: &mut Context<Self>) {
        self.bridge.trigger_interrupt();
        self.waveform_panel.update(cx, |panel, cx| {
            panel.trigger_interrupted(Some(cx));
        });
        self.sync_from_store(cx);
    }

    /// Sets explicit language (`Locale::Es` or `Locale::En`) across all child components and persists.
    pub fn set_locale(&mut self, new_locale: Locale, cx: &mut Context<Self>) {
        self.config.locale = new_locale;
        self.i18n = I18n::new(new_locale);
        let i18n = self.i18n;
        self.waveform_panel
            .update(cx, |p, cx| p.set_i18n(i18n, Some(cx)));
        self.telemetry_panel.update(cx, |p, cx| {
            p.set_i18n(i18n);
            cx.notify();
        });
        self.mood_panel
            .update(cx, |p, cx| p.set_i18n(i18n, Some(cx)));
        self.tools_console.update(cx, |p, cx| {
            p.i18n = i18n;
            cx.notify();
        });
        self.toast_manager.update_locale(cx, &self.store, i18n);
        if let Some(tray) = &self.tray {
            tray.update_labels(TrayLabels::from_i18n(&self.i18n));
        }
        self.persist_config();
        cx.notify();
    }

    /// Toggles language between EspaÃƒÂ±ol and English across all child components.
    pub fn toggle_locale(&mut self, cx: &mut Context<Self>) {
        let new_locale = self.i18n.locale().toggle();
        self.set_locale(new_locale, cx);
    }

    /// Switches `ThemeMode` (`Dark` / `Light`) in 1 frame across all panels and live toast popups (`S18`).
    pub fn set_theme_mode(&mut self, mode: ThemeMode, cx: &mut Context<Self>) {
        self.config.theme_mode = mode;
        self.theme = OrionTheme::for_mode(mode, self.fonts_loaded);
        self.brand_tokens = brand_tokens_for_mode(mode);
        let theme = self.theme;
        self.voice_rule.update(cx, |rule, cx| {
            rule.theme = theme;
            cx.notify();
        });
        self.waveform_panel.update(cx, |p, cx| {
            p.set_theme(theme);
            cx.notify();
        });
        self.telemetry_panel.update(cx, |p, cx| {
            p.set_theme(theme);
            cx.notify();
        });
        self.mood_panel.update(cx, |p, cx| {
            p.set_theme(theme);
            cx.notify();
        });
        self.tools_console.update(cx, |p, cx| {
            p.set_theme(theme);
            cx.notify();
        });
        self.toast_manager
            .update_brand_tokens(self.brand_tokens, cx);
        self.persist_config();
        cx.notify();
    }

    fn close_settings_and_rearm(&mut self, cx: &mut Context<Self>) {
        self.is_settings_open = false;
        self.settings_state.is_capturing_ptt = false;
        self.settings_state.ptt_error = None;
        if self.is_drawer_open {
            self.tools_console
                .update(cx, |console, _| console.rearm_visible_approval());
        }
        cx.notify();
    }

    /// Toggles the right-column `SettingsPanel` (`s` / `Ctrl+,` / `#topbar_settings_btn`).
    pub fn toggle_settings(&mut self, cx: &mut Context<Self>) {
        if self.is_settings_open {
            self.close_settings_and_rearm(cx);
            return;
        }
        self.is_settings_open = true;
        self.settings_state.is_capturing_ptt = false;
        self.settings_state.ptt_error = None;
        if let Some(front) = self.pending_actions.first() {
            self.settings_approval_arm_gate = Some((
                front.confirmation_token.clone(),
                ApprovalArmGate::new(Instant::now()),
            ));
        }
        self.bridge.run_tri_system_probe();
        // Enumerate CPAL audio backends off the UI thread so WMI/WASAPI stalls cannot freeze frames.
        cx.spawn(async move |this, cx| {
            let (inputs, outputs) = cx
                .background_executor()
                .spawn(async move {
                    let inputs = orion_audio_in::list_input_devices().unwrap_or_default();
                    let outputs = orion_audio_out::list_output_devices().unwrap_or_default();
                    (inputs, outputs)
                })
                .await;
            let _ = this.update(&mut *cx, |app, cx| {
                app.settings_state.input_devices = inputs;
                app.settings_state.output_devices = outputs;
                cx.notify();
            });
        })
        .detach();
        cx.notify();
    }

    /// Applies a 1-click operator station loadout (`Coding`, `Gaming`, `NightOps`) (`S22`).
    pub fn apply_operator_loadout(&mut self, loadout: OperatorLoadout, cx: &mut Context<Self>) {
        loadout.apply_to(&mut self.config);
        let mode = listening_mode_from_config(self.config.mic_mode);
        self.set_listening_mode(mode, cx);
        self.set_theme_mode(self.config.theme_mode, cx);
        self.toast_manager
            .set_enabled(self.config.toasts_enabled, Some(cx));
        self.bridge.apply_operator_loadout(loadout);
        self.persist_config();
        cx.notify();
    }

    /// Hot-swaps the active CPAL microphone input device without dropping `/ws/voice` (`S17`).
    pub fn select_audio_input(&mut self, device: Option<String>, cx: &mut Context<Self>) {
        self.config.audio_device = device.clone();
        self.bridge.select_audio_input(device);
        self.persist_config();
        cx.notify();
    }

    /// Hot-swaps the active CPAL speaker output device without dropping `/ws/voice` (`S17`).
    pub fn select_audio_output(&mut self, device: Option<String>, cx: &mut Context<Self>) {
        self.config.audio_output_device = device.clone();
        self.bridge.select_audio_output(device);
        self.persist_config();
        cx.notify();
    }

    /// Steps microphone input gain within `[0.0, MAX_MIC_GAIN]` (`S17`).
    pub fn adjust_mic_gain(&mut self, delta: f32, cx: &mut Context<Self>) {
        let next = ((self.config.mic_gain + delta) * 100.0).round() / 100.0;
        let clamped = next.clamp(0.0, MAX_MIC_GAIN);
        if validate_audio_level(clamped, MAX_MIC_GAIN).is_ok() {
            self.config.mic_gain = clamped;
            self.bridge.set_mic_gain(clamped);
            self.persist_config();
            cx.notify();
        }
    }

    /// Steps speaker playback volume within `[0.0, MAX_SPEAKER_VOLUME]` (`S17`).
    pub fn adjust_speaker_volume(&mut self, delta: f32, cx: &mut Context<Self>) {
        let next = ((self.config.speaker_volume + delta) * 100.0).round() / 100.0;
        let clamped = next.clamp(0.0, MAX_SPEAKER_VOLUME);
        if validate_audio_level(clamped, MAX_SPEAKER_VOLUME).is_ok() {
            self.config.speaker_volume = clamped;
            self.bridge.set_speaker_volume(clamped);
            self.persist_config();
            cx.notify();
        }
    }

    /// Toggles automatic `-12 dB` acoustic echo ducking (`S21`).
    pub fn toggle_echo_ducking(&mut self, cx: &mut Context<Self>) {
        self.config.echo_ducking = !self.config.echo_ducking;
        self.bridge.set_echo_ducking(self.config.echo_ducking);
        self.persist_config();
        cx.notify();
    }

    /// Selects a voice preset and persists to `settings.toml`.
    pub fn change_voice_preset(&mut self, voice: String, cx: &mut Context<Self>) {
        self.config.voice_name = voice.clone();
        self.status.voice = voice.clone();
        self.bridge.change_voice(voice);
        self.persist_config();
        cx.notify();
    }

    /// Enters or exits `Bind-on-Press` Push-to-Talk key capture mode (`S18`).
    pub fn toggle_ptt_capture(&mut self, cx: &mut Context<Self>) {
        self.settings_state.is_capturing_ptt = !self.settings_state.is_capturing_ptt;
        self.settings_state.ptt_error = None;
        cx.notify();
    }

    /// Updates the GPU PSU safe wattage cap (`S17`).
    pub fn set_gpu_psu_cap(&mut self, cap_w: f32, cx: &mut Context<Self>) {
        if validate_gpu_psu_cap(cap_w).is_ok() {
            self.config.gpu_psu_cap_w = cap_w;
            self.bridge.update_gpu_psu_cap(cap_w);
            self.persist_config();
            cx.notify();
        }
    }

    /// Resets session peak GPU wattage (`S21`).
    pub fn reset_peak_power(&mut self, cx: &mut Context<Self>) {
        self.peak_power_watts_session = 0.0;
        self.bridge.reset_peak_power_session();
        cx.notify();
    }

    /// Toggles desktop toast notifications live and persists (`S18`).
    pub fn toggle_toasts_enabled(&mut self, cx: &mut Context<Self>) {
        self.config.toasts_enabled = !self.config.toasts_enabled;
        self.toast_manager
            .set_enabled(self.config.toasts_enabled, Some(cx));
        self.persist_config();
        cx.notify();
    }

    /// Triggers a synthetic canary toast if toasts are enabled (`S18`).
    pub fn trigger_canary_toast(&mut self, cx: &mut Context<Self>) {
        let now = Instant::now();
        if self
            .toast_manager
            .push_canary_toast(&self.i18n, now)
            .is_some()
        {
            let i18n = self.i18n;
            let brand = self.brand_tokens;
            let bridge = Arc::clone(&self.bridge);
            let main_window = self.main_window;
            self.toast_manager
                .sync_windows(cx, &i18n, &brand, &bridge, main_window, now);
        }
        cx.notify();
    }

    /// Grants a scoped temporary write lease for one executable (`S20`).
    pub fn grant_process_lease(
        &mut self,
        process: String,
        duration_secs: Option<u64>,
        uses: Option<u32>,
        cx: &mut Context<Self>,
    ) {
        self.bridge
            .grant_process_lease(process, duration_secs, uses);
        cx.notify();
    }

    /// Triggers immediate emergency OS lockdown (`S20`).
    pub fn trigger_emergency_lockdown(&mut self, cx: &mut Context<Self>) {
        self.config.allowed_write_processes.clear();
        self.bridge.emergency_os_lockdown();
        self.persist_config();
        cx.notify();
    }

    /// Launches a non-blocking tri-system health probe (`S21`).
    pub fn run_tri_system_probe(&mut self, cx: &mut Context<Self>) {
        self.bridge.run_tri_system_probe();
        cx.notify();
    }

    /// Sets active microphone listening mode (releases an active PTT outside PTT mode).
    pub fn set_listening_mode(&mut self, mode: ListeningMode, cx: &mut Context<Self>) {
        if mode != ListeningMode::PushToTalk && self.ptt_active {
            self.handle_ptt_press(false, cx);
        }
        self.bridge.set_listening_mode(mode);
        self.status.listening_mode = mode;
        self.sync_voice_rule(cx);
        self.waveform_panel.update(cx, |panel, cx| {
            panel.set_listening_mode(mode, Some(cx));
        });
        cx.notify();
    }

    /// Cycles listening mode: Continuous -> PushToTalk -> Muted -> Continuous.
    pub fn cycle_listening_mode(&mut self, cx: &mut Context<Self>) {
        let new_mode = match self.status.listening_mode {
            ListeningMode::Continuous => ListeningMode::PushToTalk,
            ListeningMode::PushToTalk => ListeningMode::Muted,
            ListeningMode::Muted => ListeningMode::Continuous,
        };
        self.set_listening_mode(new_mode, cx);
    }

    /// Toggles microphone mute on or off.
    pub fn toggle_mute(&mut self, cx: &mut Context<Self>) {
        let new_mode = match self.status.listening_mode {
            ListeningMode::Muted => ListeningMode::Continuous,
            _ => ListeningMode::Muted,
        };
        self.set_listening_mode(new_mode, cx);
    }

    /// Toggles tools & OS drawer visibility.
    pub fn toggle_drawer(&mut self, cx: &mut Context<Self>) {
        self.is_drawer_open = !self.is_drawer_open;
        if self.is_drawer_open {
            self.tools_console
                .update(cx, |console, _| console.rearm_visible_approval());
        }
        cx.notify();
    }

    /// Handles hold-PTT action.
    pub fn handle_ptt_press(&mut self, pressed: bool, cx: &mut Context<Self>) {
        self.ptt_active = pressed;
        self.sync_voice_rule(cx);
        self.bridge.set_ptt_active(pressed);
        self.waveform_panel.update(cx, |panel, cx| {
            panel.set_ptt_active(pressed, Some(cx));
        });
        cx.notify();
    }

    /// Handles window key down events for HUD hotkeys (see [`crate::hotkeys`]).
    pub fn handle_key_down(
        &mut self,
        event: &KeyDownEvent,
        _window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        // Bind-on-Press PTT capture takes priority over all HUD hotkeys (S18/S22/S24c).
        if self.settings_state.is_capturing_ptt {
            let m = &event.keystroke.modifiers;
            let ctrl_or_platform = (m.control || m.platform) && !m.alt && !m.shift && !m.function;
            match resolve_ptt_capture_key(
                event.keystroke.key.as_str(),
                ctrl_or_platform,
                m.modified(),
                event.is_held,
            ) {
                PttCaptureDecision::Ignore => {}
                PttCaptureDecision::Cancel => {
                    self.settings_state.is_capturing_ptt = false;
                    self.settings_state.ptt_error = None;
                    cx.notify();
                }
                PttCaptureDecision::QuitRequested => {
                    self.settings_state.is_capturing_ptt = false;
                    self.settings_state.ptt_error = None;
                    self.request_full_quit(cx);
                }
                PttCaptureDecision::Bind(valid) => {
                    if self.ptt_active {
                        self.handle_ptt_press(false, cx);
                    }
                    self.config.ptt_key = valid;
                    self.settings_state.is_capturing_ptt = false;
                    self.settings_state.ptt_error = None;
                    self.persist_config();
                    cx.notify();
                }
                PttCaptureDecision::Invalid(err) => {
                    self.settings_state.ptt_error = Some(err);
                    cx.notify();
                }
            }
            return;
        }

        let has_pending = has_visible_pending_approval(
            self.is_drawer_open || self.is_settings_open,
            self.tools_console.read(cx).has_pending_approval(),
        );
        if event.keystroke.key.eq_ignore_ascii_case("escape")
            && !event.keystroke.modifiers.modified()
            && !event.is_held
        {
            match resolve_escape_action_with_settings(has_pending, self.is_settings_open) {
                EscapeWithSettings::DenyPendingApproval => {
                    if let Some(decision) = self
                        .tools_console
                        .update(cx, |console, cx| console.deny_first_pending(Some(cx)))
                    {
                        self.dismiss_settings_pending_token(&decision.token);
                        self.bridge
                            .confirm_os_action(decision.token, decision.approve);
                        cx.notify();
                    }
                }
                EscapeWithSettings::CloseSettings => {
                    self.close_settings_and_rearm(cx);
                }
                EscapeWithSettings::Interrupt => self.trigger_interrupt(cx),
            }
            return;
        }

        let action = map_key_down_full(
            &event.keystroke.key,
            &event.keystroke.modifiers,
            event.is_held,
            self.status.listening_mode,
            has_pending,
            &self.config.ptt_key,
        );
        match action {
            Some(HotkeyAction::PttPress) => self.handle_ptt_press(true, cx),
            Some(HotkeyAction::ToggleMute) => self.toggle_mute(cx),
            Some(HotkeyAction::SetMode(mode)) => self.set_listening_mode(mode, cx),
            Some(HotkeyAction::DenyPendingApproval) => {
                if let Some(decision) = self
                    .tools_console
                    .update(cx, |console, cx| console.deny_first_pending(Some(cx)))
                {
                    self.dismiss_settings_pending_token(&decision.token);
                    self.bridge
                        .confirm_os_action(decision.token, decision.approve);
                    cx.notify();
                }
            }
            Some(HotkeyAction::Interrupt) => self.trigger_interrupt(cx),
            Some(HotkeyAction::ToggleDrawer) => self.toggle_drawer(cx),
            Some(HotkeyAction::ToggleLocale) => self.toggle_locale(cx),
            Some(HotkeyAction::ToggleSettings) => self.toggle_settings(cx),
            Some(HotkeyAction::QuitApp) => self.request_full_quit(cx),
            None => {}
        }
    }

    /// Handles window key up events for tactical hotkeys (PTT release).
    pub fn handle_key_up(
        &mut self,
        event: &KeyUpEvent,
        _window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        if releases_ptt_on_key_up_for(&event.keystroke.key, self.ptt_active, &self.config.ptt_key) {
            self.handle_ptt_press(false, cx);
        }
    }
}

/// Decorative 5Ãƒâ€”5 px corner ticks (`::before` top-left, `::after` bottom-right) per `canon-violet-v2.html`.
fn with_corner_ticks(cell: Div, theme: &OrionTheme) -> Div {
    let dim = theme.dim_decor();
    cell.relative()
        .child(
            div()
                .absolute()
                .top_0()
                .left_0()
                .w(px(5.0))
                .h(px(5.0))
                .border_t_1()
                .border_l_1()
                .border_color(dim),
        )
        .child(
            div()
                .absolute()
                .bottom_0()
                .right_0()
                .w(px(5.0))
                .h(px(5.0))
                .border_b_1()
                .border_r_1()
                .border_color(dim),
        )
}

impl Render for OrionHudApp {
    fn render(&mut self, window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let theme = self.theme;
        let status = self.status.clone();
        let viewport = window.viewport_size();
        let layout = hud_layout_v2(f32::from(viewport.width), f32::from(viewport.height));

        let control_props = ControlBarProps {
            connection_status: &status.connection,
            voice_gateway_url: &self.config.voice_gateway_url,
            listening_mode: status.listening_mode,
            ptt_active: self.ptt_active,
            ptt_key: &self.config.ptt_key,
            voice_name: &status.voice,
            is_settings_open: self.is_settings_open,
            i18n: &self.i18n,
            theme: &self.theme,
        };

        let transcript_cell = render_transcript_feed_with_id(
            &self.transcript_entries,
            &TranscriptConfig::default(),
            &self.i18n,
            &self.theme,
            Some(&self.bottom_transcript_scroll),
            "hud_bottom_transcript_scroll",
        );

        let voice_cell = with_corner_ticks(
            div()
                .w_full()
                .h(px(layout.voice_h))
                .flex_shrink_0()
                .overflow_hidden()
                .bg(theme.cell())
                .border_b_1()
                .border_color(theme.line())
                .child(self.waveform_panel.clone())
                .child(
                    div()
                        .absolute()
                        .left_0()
                        .right_0()
                        .top_0()
                        .child(self.voice_rule.clone()),
                ),
            &theme,
        );

        let telemetry_cell = with_corner_ticks(
            div()
                .w_full()
                .h(px(layout.telemetry_h))
                .flex_shrink_0()
                .overflow_hidden()
                .bg(theme.cell())
                .border_b_1()
                .border_color(theme.line())
                .child(self.telemetry_panel.clone()),
            &theme,
        );

        let bottom_left_cell = with_corner_ticks(
            div()
                .flex_1()
                .w_full()
                .min_h(px(0.0))
                .bg(theme.cell())
                .flex()
                .flex_row()
                .overflow_hidden()
                // Always-visible live transcript (left `1fr`)
                .child(
                    div()
                        .flex_1()
                        .h_full()
                        .min_w(px(0.0))
                        .border_r_1()
                        .border_color(theme.line_soft())
                        .flex()
                        .flex_col()
                        .overflow_hidden()
                        .child(transcript_cell),
                )
                // Emotional mood cell (right `300 px`)
                .child(
                    div()
                        .w(px(layout.mood_w))
                        .h_full()
                        .flex_shrink_0()
                        .bg(theme.cell())
                        .child(self.mood_panel.clone()),
                ),
            &theme,
        );

        div()
            .id("orion-app-root")
            .track_focus(&self.focus_handle)
            .on_key_down(cx.listener(Self::handle_key_down))
            .on_key_up(cx.listener(Self::handle_key_up))
            .size_full()
            .font_family(theme.typography.font_ui)
            .bg(theme.canvas())
            .flex()
            .flex_col()
            // Top bar (52 px)
            .child(render_control_bar(control_props, window, cx))
            // Main bento work area (`1fr 440px`)
            .child(
                div()
                    .flex_1()
                    .w_full()
                    .min_h(px(0.0))
                    .flex()
                    .flex_row()
                    .overflow_hidden()
                    // Left column (`1fr`: 268 / 196 / 1fr)
                    .child(
                        div()
                            .flex_1()
                            .h_full()
                            .min_w(px(0.0))
                            .border_r_1()
                            .border_color(theme.line())
                            .flex()
                            .flex_col()
                            .overflow_hidden()
                            .child(voice_cell)
                            .child(telemetry_cell)
                            .child(bottom_left_cell),
                    )
                    // Right column (`440 px`: Approval card always pinned on top, then SettingsPanel or Tools/OS Console)
                    .child(if self.is_settings_open {
                        let mut col = div()
                            .w(px(layout.right_w))
                            .h_full()
                            .flex_shrink_0()
                            .bg(theme.cell())
                            .overflow_hidden()
                            .flex()
                            .flex_col();

                        if let Some(pending) = self.pending_actions.first() {
                            let arm_gate = self
                                .settings_approval_arm_gate
                                .as_ref()
                                .filter(|(tok, _)| tok == &pending.confirmation_token)
                                .map(|(_, gate)| *gate)
                                .unwrap_or_else(|| ApprovalArmGate::new(Instant::now()));
                            let weak = cx.weak_entity();
                            let on_decision: OsDecisionHandler =
                                Rc::new(move |token, approve, _window, app| {
                                    let _ = weak.update(app, |this, cx| {
                                        let _ = this.tools_console.update(cx, |console, cx| {
                                            console.decide_action(token, approve, Some(cx))
                                        });
                                        this.dismiss_settings_pending_token(token);
                                        this.bridge.confirm_os_action(token.to_string(), approve);
                                        cx.notify();
                                    });
                                });
                            let now_secs =
                                chrono::Utc::now().timestamp_millis() as f64 / 1000.0;
                            col = col.child(render_approval_card(
                                pending,
                                1,
                                self.pending_actions.len(),
                                arm_gate,
                                now_secs,
                                &self.i18n,
                                &self.theme,
                                Some(&on_decision),
                            ));
                        }

                        let active_in = self.bridge.active_input_device_name();
                        let active_out = self.bridge.active_output_device_name();
                        let mic_health = self.bridge.mic_health_snapshot();
                        let allowed_procs = self.bridge.allowed_write_processes();
                        let active_leases = self.bridge.active_leases();
                        let loopback_active = self.bridge.loopback_active();

                        col.child(render_settings_panel(
                            SettingsPanelProps {
                                config: &self.config,
                                state: &self.settings_state,
                                active_voice: &status.voice,
                                active_input_device: active_in.as_deref(),
                                active_output_device: active_out.as_deref(),
                                mic_rms: self.mic_rms,
                                mic_health: mic_health.as_ref(),
                                loopback_active,
                                peak_power_watts_session: self.peak_power_watts_session,
                                allowed_write_processes: &allowed_procs,
                                active_leases: &active_leases,
                                recent_blocked_processes: &self.recent_blocked_processes,
                                tri_system_health: &self.tri_system_health,
                                scroll: &self.settings_scroll,
                                i18n: &self.i18n,
                                theme: &self.theme,
                            },
                            cx,
                        ))
                    } else if self.is_drawer_open {
                        div()
                            .w(px(layout.right_w))
                            .h_full()
                            .flex_shrink_0()
                            .bg(theme.cell())
                            .overflow_hidden()
                            .child(self.tools_console.clone())
                    } else {
                        div()
                    }),
            )
            // Footer bar (30 px: session counters + fail-closed dry-run status + version)
            .child(render_footer(FooterProps {
                session_elapsed: self.session_started_at.elapsed(),
                tools_total: self.tools_total_session,
                tools_blocked: self.tools_blocked_session,
                os_mode: self.bridge.os_control_mode(),
                height_px: layout.footer_h,
                i18n: &self.i18n,
                theme: &self.theme,
            }))
    }
}
