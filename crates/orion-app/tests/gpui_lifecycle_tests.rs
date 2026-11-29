//! GPUI lifecycle tests on `TestAppContext` (FIX-15): they drive the real `OrionHudApp`,
//! `ToastManager::sync_windows` and window events instead of pure copies.

use std::cell::RefCell;
use std::rc::Rc;
use std::time::Duration;

use gpui::{Entity, Modifiers, TestAppContext, VisualTestContext};
use orion_app::app::OrionHudApp;
use orion_app::bridge::{AppBridge, BridgeCommand};
use orion_app::toast_manager::{ShimOutcome, ToastManager, ToastPlatformHooks};
use orion_config::i18n::I18n;
use orion_protocol::os::OsActionRequest;
use orion_state::PendingOsAction;
use orion_state::store::OrionHudStore;
use orion_theme::OrionTheme;

fn now_epoch_secs() -> f64 {
    std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .unwrap()
        .as_secs_f64()
}

/// Win32-free platform hooks: fixed 1920×1040 work area at `scale`, recording every reveal.
fn recording_hooks(scale: f32, reveals: Rc<RefCell<Vec<(String, f32)>>>) -> ToastPlatformHooks {
    ToastPlatformHooks {
        work_area_and_scale: Rc::new(move || {
            Some((
                orion_hud_toast::Rect {
                    x: 0.0,
                    y: 0.0,
                    width: 1920.0,
                    height: 1040.0,
                },
                scale,
            ))
        }),
        reveal: Rc::new(move |title, _geo, s| {
            reveals.borrow_mut().push((title.to_string(), s));
            ShimOutcome::Shown
        }),
        reposition: Rc::new(|_, _, _| {}),
    }
}

fn pending(token: &str) -> PendingOsAction {
    PendingOsAction::new(
        token,
        OsActionRequest::ListWindows,
        "List windows",
        now_epoch_secs(),
    )
}

struct Hud<'a> {
    app: Entity<OrionHudApp>,
    cx: &'a mut VisualTestContext,
    store: OrionHudStore,
    reveals: Rc<RefCell<Vec<(String, f32)>>>,
    bridge_rx: async_channel::Receiver<BridgeCommand>,
}

fn open_hud(cx: &mut TestAppContext, scale: f32) -> Hud<'_> {
    let store = OrionHudStore::new();
    let (bridge, bridge_rx) = AppBridge::mock_channel(store.clone());
    let reveals = Rc::new(RefCell::new(Vec::new()));
    let hooks = recording_hooks(scale, Rc::clone(&reveals));
    let store_view = store.clone();
    let (app, vcx) = cx.add_window_view(move |window, cx| {
        let mut app = OrionHudApp::new(
            bridge,
            store_view,
            I18n::es(),
            OrionTheme::new(),
            window,
            cx,
        );
        app.toast_manager = ToastManager::new(true).with_platform(hooks);
        app
    });
    Hud {
        app,
        cx: vcx,
        store,
        reveals,
        bridge_rx,
    }
}

// FIX-15 H-3 / NEW-2 (regression on the real `handle_window_should_close`): closing the main
// HUD window must close every toast popup, otherwise GPUI keeps the process, microphone and
// WS alive, and closing must never approve or deny anything by itself.
#[test]
fn fix15_h3_closing_main_window_closes_toast_popups() {
    let mut cx = TestAppContext::single();
    let hud = open_hud(&mut cx, 1.0);

    hud.store.add_pending_action(pending("tok-h3-a"));
    hud.app.update(hud.cx, |app, cx| app.sync_from_store(cx));
    hud.cx.run_until_parked();
    assert_eq!(hud.cx.windows().len(), 2, "HUD + 1 toast popup");
    assert_eq!(
        hud.reveals.borrow().len(),
        1,
        "toast revealed through the platform hook"
    );

    // Quit path (S23 tray mode intentionally hides the HUD instead of closing it).
    hud.app
        .update(hud.cx, |app, _| app.config.run_in_background = false);
    assert!(
        hud.cx.simulate_close(),
        "the main window must be allowed to close"
    );
    hud.cx.run_until_parked();
    assert_eq!(
        hud.cx.windows().len(),
        1,
        "toast popup closed together with the HUD"
    );

    assert!(
        hud.bridge_rx.try_recv().is_err(),
        "closing the HUD must never approve or deny anything by itself"
    );
}

/// Opens the HUD with one pending approval rendered in the drawer card.
fn hud_with_card<'a>(cx: &'a mut TestAppContext, token: &str) -> Hud<'a> {
    let hud = open_hud(cx, 1.0);
    hud.store.add_pending_action(pending(token));
    hud.app.update(hud.cx, |app, cx| app.sync_from_store(cx));
    hud.cx.run_until_parked();
    hud
}

fn click_selector(cx: &mut VisualTestContext, selector: &'static str) {
    let bounds = cx
        .debug_bounds(selector)
        .unwrap_or_else(|| panic!("{selector} not rendered"));
    cx.simulate_click(bounds.center(), Modifiers::none());
}

fn decided(hud: &Hud<'_>) -> Option<bool> {
    match hud.bridge_rx.try_recv() {
        Ok(BridgeCommand::ConfirmOsAction { approve, .. }) => Some(approve),
        Ok(other) => panic!("unexpected bridge command {other:?}"),
        Err(_) => None,
    }
}

// FIX-15 M-6 (HUD card): a real GPUI click inside the 600 ms arming window is ignored.
// Kills the "drop the ArmGate check inside the Approve on_click closure" mutant.
#[test]
fn fix15_m6_card_click_before_arming_is_ignored() {
    let mut cx = TestAppContext::single();
    let hud = hud_with_card(&mut cx, "tok-m6-early");
    click_selector(hud.cx, "approval-btn-approve");
    assert_eq!(decided(&hud), None, "early click must not approve");
    assert_eq!(hud.store.snapshot().pending_actions.len(), 1);
}

// FIX-15 M-6 (HUD card): once armed, the same click approves through the real subscription.
#[test]
fn fix15_m6_card_click_after_arming_approves() {
    let mut cx = TestAppContext::single();
    let hud = hud_with_card(&mut cx, "tok-m6-armed");
    std::thread::sleep(Duration::from_millis(700));
    click_selector(hud.cx, "approval-btn-approve");
    assert_eq!(decided(&hud), Some(true));
    assert!(hud.store.snapshot().pending_actions.is_empty());
}

// FIX-15 M-3: re-activating the HUD window (alt-tab, restore) re-arms the visible card, so
// the click that focuses the window can never land on an already armed Approve.
#[test]
fn fix15_m3_reactivating_hud_window_rearms_visible_approval() {
    let mut cx = TestAppContext::single();
    let hud = hud_with_card(&mut cx, "tok-m3");
    std::thread::sleep(Duration::from_millis(700));
    hud.cx.deactivate_window();
    hud.cx.update(|window, _| window.activate_window());
    hud.cx.run_until_parked();
    click_selector(hud.cx, "approval-btn-approve");
    assert_eq!(
        decided(&hud),
        None,
        "first click after re-activation must be swallowed"
    );
    assert_eq!(hud.store.snapshot().pending_actions.len(), 1);
}

// FIX-15 M-3 (toast): the 600 ms gate must count from the first painted frame, not from
// `open_window` (a cold DX swapchain can take longer than 600 ms to show the popup).
#[test]
fn fix15_m3_toast_gate_arms_on_first_paint() {
    use gpui::AppContext as _;
    use orion_app::toast_manager::ToastWindowView;
    use orion_hud_toast::{ArmGate, Toast, ToastKind};
    use orion_theme::brand::BrandTokens;
    use std::cell::Cell;
    use std::time::Instant;

    let mut cx = TestAppContext::single();
    // Gate armed long ago (as if the window took seconds to appear).
    let gate = Rc::new(Cell::new(ArmGate::default_at(
        Instant::now() - Duration::from_secs(5),
    )));
    let toast = Toast::new_at(
        ToastKind::OsApproval {
            token_fingerprint: "fp-m3".into(),
            action_summary: "List windows".into(),
            process: "explorer.exe".into(),
            ttl: Duration::from_secs(60),
        },
        Instant::now(),
    );
    let gate_view = Rc::clone(&gate);
    let before_open = Instant::now();
    let window = cx.add_window(move |_, cx| {
        ToastWindowView::new(
            toast,
            I18n::es(),
            BrandTokens::default(),
            gate_view,
            None,
            cx,
        )
    });
    cx.update_window(window.into(), |_, window, cx| {
        let _ = window.draw(cx);
    })
    .unwrap();
    assert!(
        !gate
            .get()
            .is_armed_at(before_open + Duration::from_millis(599)),
        "the toast gate must restart when the first frame is painted"
    );
}

/// Returns a `VisualTestContext` for the single toast popup opened next to the HUD.
fn toast_window_cx(hud: &mut Hud<'_>) -> VisualTestContext {
    let main = hud.cx.update(|window, _| window.window_handle());
    let toast = hud
        .cx
        .windows()
        .into_iter()
        .find(|w| *w != main)
        .expect("toast popup window");
    VisualTestContext::from_window(toast, hud.cx)
}

// FIX-15 M9 (call site): `sync_windows` must pass the monitor DPI scale to the reveal shim.
// Kills the "pass 1.0 instead of `scale`" mutant in the production call, not only in helpers.
#[test]
fn fix15_m9_sync_windows_reveals_with_monitor_scale() {
    let mut cx = TestAppContext::single();
    let hud = open_hud(&mut cx, 1.5);
    hud.store.add_pending_action(pending("tok-m9"));
    hud.app.update(hud.cx, |app, cx| app.sync_from_store(cx));
    hud.cx.run_until_parked();
    let reveals = hud.reveals.borrow();
    assert_eq!(reveals.len(), 1);
    assert!(
        reveals[0].0.starts_with("OrionXn toast "),
        "{:?}",
        reveals[0].0
    );
    assert_eq!(reveals[0].1, 1.5);
}

// FIX-15 M-6 (toast view): a real click on the toast Approve inside 600 ms is ignored.
// Kills the "call the action callback without the ArmGate" mutant in `view.rs`.
#[test]
fn fix15_m6_toast_click_before_arming_is_ignored() {
    let mut cx = TestAppContext::single();
    let mut hud = open_hud(&mut cx, 1.0);
    hud.store.add_pending_action(pending("tok-m6-toast-early"));
    hud.app.update(hud.cx, |app, cx| app.sync_from_store(cx));
    hud.cx.run_until_parked();
    let mut toast_cx = toast_window_cx(&mut hud);
    click_selector(&mut toast_cx, "toast-primary");
    assert_eq!(decided(&hud), None, "early toast click must not approve");
    assert_eq!(hud.store.snapshot().pending_actions.len(), 1);
}

// FIX-15 M-6 (toast view): once armed, the toast Approve reaches the bridge.
#[test]
fn fix15_m6_toast_click_after_arming_approves() {
    let mut cx = TestAppContext::single();
    let mut hud = open_hud(&mut cx, 1.0);
    hud.store.add_pending_action(pending("tok-m6-toast-armed"));
    hud.app.update(hud.cx, |app, cx| app.sync_from_store(cx));
    hud.cx.run_until_parked();
    std::thread::sleep(Duration::from_millis(700));
    let mut toast_cx = toast_window_cx(&mut hud);
    click_selector(&mut toast_cx, "toast-primary");
    assert_eq!(decided(&hud), Some(true));
    assert!(hud.store.snapshot().pending_actions.is_empty());
}
