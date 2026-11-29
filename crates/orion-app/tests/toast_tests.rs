//! Integration tests for ToastManager, CLI flags, env vars, and HUD approval unification.

use std::sync::Arc;
use std::time::{Duration, Instant};

use clap::Parser;
use orion_app::cli::CliArgs;
use orion_app::os_approval::HudApprovalHub;
use orion_app::toast_manager::ToastManager;
use orion_config::config::DesktopConfig;
use orion_config::i18n::I18n;
use orion_hud_toast::ToastAction;
use orion_os_actions::{
    ActionOutcome, ActionSafetyPolicy, ElementTarget, OsActionExecutor, WindowIdentity,
    WindowTarget, token_fingerprint,
};
use orion_protocol::os::OsActionRequest;
use orion_state::PendingOsAction;
use orion_state::store::OrionHudStore;

/// Wall-clock "now" for `PendingOsAction::timestamp`, so approval toasts start inside their TTL.
fn now_epoch_secs() -> f64 {
    std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .unwrap()
        .as_secs_f64()
}

#[test]
fn no_toasts_flag_and_env() {
    // 1. Default: enabled
    let cfg_default = DesktopConfig::from_lookup(|_| None);
    assert!(cfg_default.toasts_enabled);
    let cli_default = CliArgs::parse_from(["orion-app"]);
    assert!(!cli_default.no_toasts);
    let mut cfg = cfg_default.clone();
    cli_default.apply_to_config(&mut cfg);
    assert!(cfg.toasts_enabled);

    // 2. CLI flag --no-toasts overrides to disabled
    let cli_flag = CliArgs::parse_from(["orion-app", "--no-toasts"]);
    assert!(cli_flag.no_toasts);
    let mut cfg = cfg_default.clone();
    cli_flag.apply_to_config(&mut cfg);
    assert!(!cfg.toasts_enabled);

    // 3. Env ORION_TOASTS=0 disables
    let cfg_env_zero = DesktopConfig::from_lookup(|k| {
        if k == "ORION_TOASTS" {
            Some("0".into())
        } else {
            None
        }
    });
    assert!(!cfg_env_zero.toasts_enabled);

    // 4. Env ORION_TOASTS=false disables
    let cfg_env_false = DesktopConfig::from_lookup(|k| {
        if k == "ORION_TOASTS" {
            Some("false".into())
        } else {
            None
        }
    });
    assert!(!cfg_env_false.toasts_enabled);

    // 5. Env ORION_TOASTS=1 keeps enabled
    let cfg_env_one = DesktopConfig::from_lookup(|k| {
        if k == "ORION_TOASTS" {
            Some("1".into())
        } else {
            None
        }
    });
    assert!(cfg_env_one.toasts_enabled);
}

#[test]
fn toast_approval_uses_same_hub_path_as_hud_card() {
    let policy = ActionSafetyPolicy::with_dry_run(false).without_rate_limit();
    let (executor, mock) = OsActionExecutor::mock_with_policy(policy);
    let calc_target = WindowTarget::Title("Calculator".into());
    mock.set_simulated_window(
        calc_target.clone(),
        WindowIdentity {
            hwnd: 0xC1,
            title: "Calculator".into(),
            class_name: "CalcFrame".into(),
            process_id: 42,
            process_name: "calc.exe".into(),
        },
    );

    let invoke_res = executor
        .invoke_element(
            ElementTarget::Name("Equals".into()),
            Some(calc_target),
            None,
        )
        .unwrap();
    assert_eq!(invoke_res.outcome, ActionOutcome::RequiresConfirmation);
    let token = invoke_res
        .confirmation_token
        .expect("Confirmation token expected");

    let store = OrionHudStore::new();
    let hub = Arc::new(HudApprovalHub::new(Arc::new(executor), store.clone(), None));

    // Create AppBridge connected to store using test mock channel
    let (bridge, command_rx) = orion_app::bridge::AppBridge::mock_channel(store.clone());

    // Register pending action in store as request_approval would do
    store.add_pending_action(PendingOsAction::new(
        token.clone(),
        OsActionRequest::InvokeElement {
            automation_id_or_name: "Equals".into(),
            window: Some("Calculator".into()),
        },
        "Invoke Equals in Calculator",
        now_epoch_secs(),
    ));

    let mut manager = ToastManager::new(true);
    let now = Instant::now();
    let ids = manager.sync_pending_actions(&store, &I18n::es(), now);
    assert_eq!(ids.len(), 1);
    let toast_id = ids[0];

    // Assign slot and initialize ArmGate
    let work_area = orion_hud_toast::Rect {
        x: 0.0,
        y: 0.0,
        width: 1920.0,
        height: 1040.0,
    };
    manager.sync_slots(work_area, now);

    // 1. ArmGate check: click before 600 ms is rejected (closure does not dispatch confirm_os_action)
    let early_click = now + Duration::from_millis(500);
    let executed_early =
        manager.invoke_real_window_action(toast_id, ToastAction::Approve, early_click, &bridge);
    assert!(
        executed_early.is_none(),
        "Click before 600 ms must be rejected by ArmGate"
    );
    assert!(
        command_rx.try_recv().is_err(),
        "No command sent on early click"
    );
    assert_eq!(
        store.snapshot().pending_actions.len(),
        1,
        "Store pending action must remain untouched on early click"
    );

    // 2. Click at 700 ms is accepted by ArmGate and executes the real confirm_os_action path
    let ok_click = now + Duration::from_millis(700);
    let outcome = manager
        .invoke_real_window_action(toast_id, ToastAction::Approve, ok_click, &bridge)
        .expect("Click after 600 ms must be accepted by ArmGate");
    assert!(outcome.close_toast_window);
    assert!(!outcome.activate_main_window);

    // confirm_os_action removed pending action from store synchronously
    assert!(
        store.snapshot().pending_actions.is_empty(),
        "Store pending action must be removed by confirm_os_action"
    );

    // confirm_os_action queued BridgeCommand::ConfirmOsAction
    let cmd = command_rx
        .try_recv()
        .expect("BridgeCommand::ConfirmOsAction must be emitted");
    match cmd {
        orion_app::bridge::BridgeCommand::ConfirmOsAction {
            token: cmd_tok,
            approve,
        } => {
            assert_eq!(cmd_tok, token);
            assert!(approve);
            // Apply decision in hub as bridge worker does
            hub.resolve(&cmd_tok, approve).unwrap();
        }
        _ => panic!("Expected BridgeCommand::ConfirmOsAction"),
    }

    // Draining pending dismissals cleans manager queue
    manager.drain_pending_dismissals(ok_click);
    assert!(
        manager.queue().visible().is_empty(),
        "Toast must be dismissed from queue"
    );

    let pending_after = hub
        .executor()
        .pending_confirmations()
        .into_iter()
        .find(|p| p.token_id == token)
        .expect("token should still exist in executor before action execution");
    assert!(
        pending_after.approved,
        "Token must be marked approved by toast approval"
    );

    // Executing with the approved token now succeeds
    let exec_res = hub
        .executor()
        .invoke_element(
            ElementTarget::Name("Equals".into()),
            Some(WindowTarget::Title("Calculator".into())),
            Some(token.clone()),
        )
        .unwrap();
    assert_eq!(exec_res.outcome, ActionOutcome::Executed);

    // Executing again with the same token fails because it was consumed
    let second_res = hub.executor().invoke_element(
        ElementTarget::Name("Equals".into()),
        Some(WindowTarget::Title("Calculator".into())),
        Some(token),
    );
    assert!(second_res.is_err(), "Consumed token cannot be reused");
}

#[test]
fn approval_toast_never_contains_token() {
    let raw_token = format!("{}-secret-e8f01b2a93c4d5e6f7a8b9c0d1e2f3a4", "CONFIRM");
    let fp = token_fingerprint(&raw_token);

    // 1. Verify token_fingerprint(token) != token and does not leak the secret token
    assert_ne!(fp, raw_token, "Fingerprint must not equal raw token");
    assert!(
        !fp.contains(&raw_token),
        "Fingerprint must not contain raw token"
    );

    // 2. Register in store and sync into manager
    let store = OrionHudStore::new();
    store.add_pending_action(PendingOsAction::new(
        raw_token.clone(),
        OsActionRequest::InvokeElement {
            automation_id_or_name: "btn_ok".into(),
            window: Some("App".into()),
        },
        "Test action",
        1000.0,
    ));

    let mut manager = ToastManager::new(true);
    let now = Instant::now();
    let ids = manager.sync_pending_actions(&store, &I18n::es(), now);
    assert_eq!(ids.len(), 1);

    // 3. Debug and Display redaction: neither Debug nor Display may leak the token
    let debug_repr = format!("{manager:?}");
    let display_repr = format!("{manager}");

    assert!(
        !debug_repr.contains(&raw_token),
        "Manager Debug output must never contain raw token"
    );
    assert!(
        !display_repr.contains(&raw_token),
        "Manager Display output must never contain raw token"
    );
    assert!(
        debug_repr.contains("[REDACTED]"),
        "Manager Debug must indicate [REDACTED]"
    );
    assert!(
        display_repr.contains("[REDACTED]"),
        "Manager Display must indicate [REDACTED]"
    );

    // 4. Verify toast kind holds only a safe opaque tag (never raw token or CONFIRM- prefix, S23)
    let visible = manager.queue().visible();
    assert_eq!(visible.len(), 1);
    let toast_debug = format!("{:?}", visible[0].kind);
    assert!(!toast_debug.contains(&raw_token));
    assert!(!toast_debug.contains("CONFIRM-"));
    assert!(toast_debug.contains("#secret"));
}

#[test]
fn toast_and_hud_card_dismiss_together() {
    let policy = ActionSafetyPolicy::default().without_rate_limit();
    let (executor, mock) = OsActionExecutor::mock_with_policy(policy);
    let calc_target = WindowTarget::Title("Calculator".into());
    mock.set_simulated_window(
        calc_target.clone(),
        WindowIdentity {
            hwnd: 0xC1,
            title: "Calculator".into(),
            class_name: "CalcFrame".into(),
            process_id: 42,
            process_name: "calc.exe".into(),
        },
    );

    let invoke_res = executor
        .invoke_element(
            ElementTarget::Name("Equals".into()),
            Some(calc_target),
            None,
        )
        .unwrap();
    let token = invoke_res
        .confirmation_token
        .expect("Confirmation token expected");

    let store = OrionHudStore::new();
    let hub = Arc::new(HudApprovalHub::new(Arc::new(executor), store.clone(), None));

    store.add_pending_action(PendingOsAction::new(
        token.clone(),
        OsActionRequest::InvokeElement {
            automation_id_or_name: "Equals".into(),
            window: Some("Calculator".into()),
        },
        "Invoke Equals in Calculator",
        1000.0,
    ));

    let mut manager = ToastManager::new(true);
    let now = Instant::now();
    let ids = manager.sync_pending_actions(&store, &I18n::es(), now);
    assert_eq!(ids.len(), 1);

    // Dismissal from HUD card side: hub.resolve denies or approves
    hub.resolve(&token, false).unwrap();
    assert!(store.snapshot().pending_actions.is_empty());

    // Next sync with store reflects HUD card dismissal in toast manager
    manager.sync_pending_actions(&store, &I18n::es(), now);
    assert!(
        manager.queue().visible().is_empty(),
        "Toast must be dismissed when HUD card is resolved"
    );
}

#[test]
fn test_toast_layout_height_accommodates_actions() {
    use orion_app::toast_manager::TOAST_HEIGHT;
    // F11-1: Action buttons require topbar (36px) + body (114px) + ttl (2px) + action row (48px) = 200px <= 220px
    const {
        assert!(TOAST_HEIGHT >= 220.0);
    }
}

#[test]
fn test_toast_window_options_has_transparent_titlebar_and_unique_title() {
    use orion_app::toast_manager::make_toast_window_options;
    use orion_hud_toast::{Rect as ToastRect, ToastId};

    let geo = ToastRect {
        x: 100.0,
        y: 100.0,
        width: 350.0,
        height: 210.0,
    };
    let options = make_toast_window_options(&geo, ToastId(42));
    let titlebar = options.titlebar.expect("titlebar options must be present");
    assert!(
        titlebar.appears_transparent,
        "Native titlebar must appear transparent to avoid drawing title strip over toast (V2)"
    );
    assert_eq!(
        titlebar.title.as_ref().map(|s| s.as_ref()),
        Some("OrionXn toast 42"),
        "Window title must be preserved for Win32 topmost/noactivate shim"
    );
}

#[test]
fn test_toast_window_view_repaints_while_animating_or_ttl_active() {
    use orion_app::toast_manager::ToastWindowView;
    use orion_config::i18n::I18n;
    use orion_hud_toast::{ArmGate, Toast, ToastKind};
    use orion_theme::brand::BrandTokens;

    let now = Instant::now();
    let toast = Toast::new_at(
        ToastKind::PowerSpike {
            watts: 285.0,
            cap_w: 270.0,
            gpu_name: Some("NVIDIA RTX 3080 Ti".into()),
        },
        now,
    );
    let view = ToastWindowView {
        toast,
        i18n: I18n::es(),
        brand: BrandTokens::default(),
        arm_gate: std::rc::Rc::new(std::cell::Cell::new(ArmGate::new(
            now,
            Duration::from_millis(600),
        ))),
        on_action: None,
        first_frame_rendered: false,
    };

    // T-3: Repaints during entrance animation (< 220 ms)
    assert!(view.should_repaint(now + Duration::from_millis(100)));
    // T-3: Repaints while unconfirmed by arm gate (< 600 ms)
    assert!(view.should_repaint(now + Duration::from_millis(400)));
    // T-3: Repaints while TTL progress bar is counting down (12s total)
    assert!(view.should_repaint(now + Duration::from_secs(2)));
    // T-3: Stops repainting once animation, arm gate, and TTL have elapsed
    assert!(!view.should_repaint(now + Duration::from_secs(15)));
}

#[test]
fn promoted_toast_from_queue_is_not_armed_on_open() {
    use orion_hud_toast::{Rect as ToastRect, Toast, ToastKind};

    let mut manager = ToastManager::new(true);
    let t0 = Instant::now();
    let work_area = ToastRect {
        x: 0.0,
        y: 0.0,
        width: 1920.0,
        height: 1080.0,
    };

    // Push 3 visible toasts to fill visible capacity
    let t1 = Toast::new_at(
        ToastKind::Info {
            title: "T1".into(),
            body: "B1".into(),
        },
        t0,
    );
    let t2 = Toast::new_at(
        ToastKind::Info {
            title: "T2".into(),
            body: "B2".into(),
        },
        t0,
    );
    let t3 = Toast::new_at(
        ToastKind::Info {
            title: "T3".into(),
            body: "B3".into(),
        },
        t0,
    );
    let id1 = t1.id;
    let _id2 = t2.id;
    let _id3 = t3.id;

    assert!(manager.queue_mut().push(t1, t0));
    assert!(manager.queue_mut().push(t2, t0));
    assert!(manager.queue_mut().push(t3, t0));

    // Push 4th toast at t0 (enters waiting queue)
    let t4 = Toast::new_at(
        ToastKind::Info {
            title: "T4".into(),
            body: "B4".into(),
        },
        t0,
    );
    let id4 = t4.id;
    assert!(manager.queue_mut().push(t4, t0));

    // Sync slots at t0: 3 visible toasts are assigned slots
    manager.sync_slots(work_area, t0);

    // 5 seconds pass: T4 has been in the waiting queue for 5 seconds
    let t_promote = t0 + Duration::from_secs(5);

    // Dismiss T1 (slot 0)
    manager.queue_mut().dismiss(id1, t_promote);
    manager.queue_mut().tick_at(t_promote);

    // Sync slots at t_promote: T4 is promoted to visible and opens now
    manager.sync_slots(work_area, t_promote);

    // T-1: T4 was promoted from queue; it must NOT be armed 100 ms after opening!
    let gate4 = manager
        .arm_gate(id4)
        .expect("T4 must have an ArmGate once opened");
    assert!(
        !gate4.is_armed_at(t_promote + Duration::from_millis(100)),
        "Promoted toast must NOT be armed immediately or within 100 ms of opening"
    );
    assert!(
        gate4.is_armed_at(t_promote + Duration::from_millis(700)),
        "Promoted toast must be armed after 600 ms from opening"
    );
}

#[test]
fn no_windows_overlap_after_slot_zero_resolved() {
    use orion_hud_toast::{Rect as ToastRect, Toast, ToastKind};

    let mut manager = ToastManager::new(true);
    let t0 = Instant::now();
    let work_area = ToastRect {
        x: 0.0,
        y: 0.0,
        width: 1920.0,
        height: 1080.0,
    };

    let t1 = Toast::new_at(
        ToastKind::Info {
            title: "T1".into(),
            body: "B1".into(),
        },
        t0,
    );
    let t2 = Toast::new_at(
        ToastKind::Info {
            title: "T2".into(),
            body: "B2".into(),
        },
        t0,
    );
    let t3 = Toast::new_at(
        ToastKind::Info {
            title: "T3".into(),
            body: "B3".into(),
        },
        t0,
    );
    let t4 = Toast::new_at(
        ToastKind::Info {
            title: "T4".into(),
            body: "B4".into(),
        },
        t0,
    );
    let id1 = t1.id;
    let id2 = t2.id;
    let id3 = t3.id;
    let id4 = t4.id;

    manager.queue_mut().push(t1, t0);
    manager.queue_mut().push(t2, t0);
    manager.queue_mut().push(t3, t0);
    manager.queue_mut().push(t4, t0);

    // Initial slot assignment
    manager.sync_slots(work_area, t0);
    let g1_initial = *manager.window_geometry(id1).expect("id1 geom");
    let g2_initial = *manager.window_geometry(id2).expect("id2 geom");
    let g3_initial = *manager.window_geometry(id3).expect("id3 geom");

    // Slot 0 resolved (T1 dismissed)
    let t1_time = t0 + Duration::from_secs(2);
    manager.queue_mut().dismiss(id1, t1_time);
    manager.queue_mut().tick_at(t1_time);

    // Sync slots after T1 is gone
    manager.sync_slots(work_area, t1_time);

    // T2 moved into slot 0 (where T1 was)
    let g2_after = *manager.window_geometry(id2).expect("id2 geom after");
    assert_eq!(g2_after, g1_initial, "T2 must move down into slot 0");

    // T3 moved into slot 1 (where T2 was)
    let g3_after = *manager.window_geometry(id3).expect("id3 geom after");
    assert_eq!(g3_after, g2_initial, "T3 must move down into slot 1");

    // T4 promoted into slot 2 (where T3 was)
    let g4_after = *manager.window_geometry(id4).expect("id4 geom after");
    assert_eq!(g4_after, g3_initial, "T4 must take slot 2");

    // T-2: Verify NO pairwise window overlap across all active slots
    let geoms = [g2_after, g3_after, g4_after];
    for i in 0..geoms.len() {
        for j in (i + 1)..geoms.len() {
            let a = &geoms[i];
            let b = &geoms[j];
            let overlaps = a.x < b.x + b.width
                && a.x + a.width > b.x
                && a.y < b.y + b.height
                && a.y + a.height > b.y;
            assert!(!overlaps, "Windows {i} and {j} must not overlap");
        }
    }

    // T-2: Moving windows must be rearmed at t1_time
    assert!(
        !manager
            .arm_gate(id2)
            .unwrap()
            .is_armed_at(t1_time + Duration::from_millis(100)),
        "T2 moved to a new slot and must be rearmed"
    );
    assert!(
        !manager
            .arm_gate(id3)
            .unwrap()
            .is_armed_at(t1_time + Duration::from_millis(100)),
        "T3 moved to a new slot and must be rearmed"
    );
}

#[test]
fn test_toast_approval_uses_confirmation_action_desc() {
    use orion_config::i18n::I18n;
    use orion_hud_toast::ToastKind;

    let store = OrionHudStore::new();
    let i18n = I18n::es();
    let now = Instant::now();
    let mut manager = ToastManager::new(true);

    // Add hotkey pending action
    store.add_pending_action(PendingOsAction::new(
        String::from("token-hotkey-123"),
        OsActionRequest::SendHotkey {
            keys: vec!["Alt".into(), "F4".into()],
        },
        "Close window",
        1000.0,
    ));

    let ids = manager.sync_pending_actions(&store, &i18n, now);
    assert_eq!(ids.len(), 1);
    let toast = manager
        .queue()
        .visible()
        .iter()
        .find(|t| t.id == ids[0])
        .unwrap();
    match &toast.kind {
        ToastKind::OsApproval { process, .. } => {
            // T-6: Must contain localized action desc ("Atajo: Alt+F4"), not "system"
            assert_eq!(process, "Atajo: Alt+F4");
        }
        _ => panic!("Expected OsApproval toast"),
    }
}

#[test]
fn test_toast_dismiss_via_close_button_cleans_maps_without_deny() {
    let policy = ActionSafetyPolicy::with_dry_run(false).without_rate_limit();
    let (executor, mock) = OsActionExecutor::mock_with_policy(policy);
    let calc_target = WindowTarget::Title("Calculator".into());
    mock.set_simulated_window(
        calc_target.clone(),
        WindowIdentity {
            hwnd: 0xC1,
            title: "Calculator".into(),
            class_name: "CalcFrame".into(),
            process_id: 42,
            process_name: "calc.exe".into(),
        },
    );

    let invoke_res = executor
        .invoke_element(
            ElementTarget::Name("Equals".into()),
            Some(calc_target),
            None,
        )
        .unwrap();
    let token = invoke_res.confirmation_token.unwrap();

    let store = OrionHudStore::new();
    let (bridge, command_rx) = orion_app::bridge::AppBridge::mock_channel(store.clone());

    store.add_pending_action(PendingOsAction::new(
        token.clone(),
        OsActionRequest::InvokeElement {
            automation_id_or_name: "Equals".into(),
            window: Some("Calculator".into()),
        },
        "Invoke Equals in Calculator",
        1000.0,
    ));

    let mut manager = ToastManager::new(true);
    let now = Instant::now();
    let ids = manager.sync_pending_actions(&store, &I18n::es(), now);
    assert_eq!(ids.len(), 1);
    let toast_id = ids[0];
    let work_area = orion_hud_toast::Rect {
        x: 0.0,
        y: 0.0,
        width: 1920.0,
        height: 1040.0,
    };
    manager.sync_slots(work_area, now);

    // Dismiss via real close-button (✕) dispatch path (kills M12)
    let click_time = now + Duration::from_millis(700);
    let outcome = manager
        .invoke_real_window_action(toast_id, ToastAction::Dismiss, click_time, &bridge)
        .expect("Dismiss after 600ms must run");
    assert!(outcome.close_toast_window);
    assert!(!outcome.activate_main_window);
    assert!(
        command_rx.try_recv().is_err(),
        "Close button ✕ must NEVER send ConfirmOsAction(Deny) (M12)"
    );

    manager.drain_pending_dismissals(click_time);

    // T-4: Dismiss cleans manager queue and maps
    assert!(
        manager.queue().visible().is_empty(),
        "Toast must be removed from queue on Dismiss"
    );
    assert!(
        manager.arm_gate(toast_id).is_none(),
        "ArmGate must be removed on Dismiss"
    );
    assert!(
        manager.window_geometry(toast_id).is_none(),
        "Window geometry must be removed on Dismiss"
    );

    // T-4: Pending action in store must NOT be resolved/denied!
    assert_eq!(
        store.snapshot().pending_actions.len(),
        1,
        "Dismissing a toast must not send a fake Deny to the store/hub"
    );

    // Advance 70 seconds and tick via the real production expiration method
    let events = manager.tick_and_resolve_expired(&bridge, now + Duration::from_secs(70));
    assert!(
        events.is_empty(),
        "No expiration event should fire for dismissed toast"
    );
    assert!(
        command_rx.try_recv().is_err(),
        "No Deny should ever be emitted for dismissed toast"
    );
    assert_eq!(
        store.snapshot().pending_actions.len(),
        1,
        "Pending action remains available in the HUD card"
    );
}

#[test]
fn test_toast_pending_action_ttl_uses_pending_timestamp() {
    use orion_hud_toast::ToastKind;

    let store = OrionHudStore::new();
    let i18n = I18n::es();
    let now = Instant::now();
    let mut manager = ToastManager::new(true);

    // Action created 45 seconds ago (epoch time)
    let now_epoch_secs = std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .unwrap()
        .as_secs_f64();
    let created_45s_ago = now_epoch_secs - 45.0;

    store.add_pending_action(PendingOsAction::new(
        String::from("token-ttl-test-45"),
        OsActionRequest::SendHotkey {
            keys: vec!["Ctrl".into(), "S".into()],
        },
        "Save file",
        created_45s_ago,
    ));

    let ids = manager.sync_pending_actions(&store, &i18n, now);
    assert_eq!(ids.len(), 1);
    let toast = manager
        .queue()
        .visible()
        .iter()
        .find(|t| t.id == ids[0])
        .unwrap();
    match &toast.kind {
        ToastKind::OsApproval { ttl, .. } => {
            // T-7: TTL should be ~15 seconds remaining (60s policy TTL - 45s elapsed), not 60s!
            assert!(
                *ttl <= Duration::from_secs(16) && *ttl >= Duration::from_secs(14),
                "Expected remaining TTL around 15s, got {:?}",
                ttl
            );
        }
        _ => panic!("Expected OsApproval toast"),
    }
}

#[test]
fn test_late_approval_records_failed_tool_entry() {
    let policy = ActionSafetyPolicy::with_dry_run(false).without_rate_limit();
    let (executor, mock) = OsActionExecutor::mock_with_policy(policy);
    let calc_target = WindowTarget::Title("Calculator".into());
    mock.set_simulated_window(
        calc_target.clone(),
        WindowIdentity {
            hwnd: 0xC1,
            title: "Calculator".into(),
            class_name: "CalcFrame".into(),
            process_id: 42,
            process_name: "calc.exe".into(),
        },
    );

    let invoke_res = executor
        .invoke_element(
            ElementTarget::Name("Equals".into()),
            Some(calc_target),
            None,
        )
        .unwrap();
    let token = invoke_res.confirmation_token.unwrap();
    let fp = token_fingerprint(&token);

    let store = OrionHudStore::new();
    let hub = HudApprovalHub::new(Arc::new(executor), store.clone(), None);
    let (bridge, command_rx) = orion_app::bridge::AppBridge::mock_channel(store.clone());

    store.add_pending_action(PendingOsAction::new(
        token.clone(),
        OsActionRequest::InvokeElement {
            automation_id_or_name: "Equals".into(),
            window: Some("Calculator".into()),
        },
        "Invoke Equals in Calculator",
        now_epoch_secs(),
    ));

    let mut manager = ToastManager::new(true);
    let now = Instant::now();
    let ids = manager.sync_pending_actions(&store, &I18n::es(), now);
    assert_eq!(ids.len(), 1);
    let toast_id = ids[0];
    manager.sync_slots(
        orion_hud_toast::Rect {
            x: 0.0,
            y: 0.0,
            width: 1920.0,
            height: 1040.0,
        },
        now,
    );

    // Simulate token already resolved/expired on hub side:
    hub.resolve(&token, false).unwrap();
    assert!(store.snapshot().tool_entries.is_empty());

    // User attempts to approve on toast via real dispatch -> bridge command -> real apply_os_decision (kills M7 & M8)
    let outcome = manager
        .invoke_real_window_action(
            toast_id,
            ToastAction::Approve,
            now + Duration::from_millis(700),
            &bridge,
        )
        .expect("Approve after 600ms must run");
    assert!(outcome.close_toast_window);

    let cmd = command_rx
        .try_recv()
        .expect("Approve must send ConfirmOsAction");
    match cmd {
        orion_app::bridge::BridgeCommand::ConfirmOsAction {
            token: cmd_tok,
            approve,
        } => {
            assert_eq!(cmd_tok, token);
            assert!(approve);
            orion_app::bridge::apply_os_decision(&hub, &cmd_tok, approve);
        }
        _ => panic!("Expected ConfirmOsAction"),
    }

    // T-7 / M7: Real apply_os_decision must record a redacted Failed entry in tool_entries
    let tools = store.snapshot().tool_entries;
    assert_eq!(
        tools.len(),
        1,
        "Late approval failure must be recorded in tool_entries by apply_os_decision (M7)"
    );
    assert_eq!(tools[0].status, orion_protocol::ToolExecutionStatus::Failed);
    assert!(tools[0].id.contains(&fp));
    assert!(!tools[0].id.contains(&token));
    assert!(
        !tools[0].error_msg.as_deref().unwrap_or("").contains(&token),
        "Error message must never leak raw token"
    );
}

#[test]
fn test_tick_and_resolve_expired_emits_deny_on_bridge() {
    let store = OrionHudStore::new();
    let (bridge, command_rx) = orion_app::bridge::AppBridge::mock_channel(store.clone());

    let fake_tok = format!("{}-expire-real-path-9999", "CONFIRM");
    let now_epoch_secs = std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .unwrap()
        .as_secs_f64();

    store.add_pending_action(PendingOsAction::new(
        fake_tok.clone(),
        OsActionRequest::SendHotkey {
            keys: vec!["Ctrl".into(), "V".into()],
        },
        "Paste clipboard",
        now_epoch_secs - 55.0,
    ));

    let mut manager = ToastManager::new(true);
    let t0 = Instant::now();
    let ids = manager.sync_pending_actions(&store, &I18n::es(), t0);
    assert_eq!(ids.len(), 1);

    // After 10 s the remaining ~5 s TTL has expired; real production method must send Deny (kills M11)
    let events = manager.tick_and_resolve_expired(&bridge, t0 + Duration::from_secs(10));
    assert_eq!(events.len(), 1);
    let cmd = command_rx
        .try_recv()
        .expect("tick_and_resolve_expired must emit ConfirmOsAction(Deny) on expiry (M11)");
    match cmd {
        orion_app::bridge::BridgeCommand::ConfirmOsAction { token, approve } => {
            assert_eq!(token, fake_tok);
            assert!(!approve, "Expired approval must fail-closed with Deny");
        }
        _ => panic!("Expected ConfirmOsAction"),
    }
    assert!(manager.queue().visible().is_empty());
}

#[test]
fn test_deny_and_view_in_hud_real_dispatch_paths() {
    let store = OrionHudStore::new();
    let (bridge, command_rx) = orion_app::bridge::AppBridge::mock_channel(store.clone());

    let fake_tok = format!("{}-deny-real-path-8888", "CONFIRM");
    store.add_pending_action(PendingOsAction::new(
        fake_tok.clone(),
        OsActionRequest::SendHotkey {
            keys: vec!["Alt".into(), "F4".into()],
        },
        "Close active window",
        1000.0,
    ));

    let mut manager = ToastManager::new(true);
    let t0 = Instant::now();
    let ids = manager.sync_pending_actions(&store, &I18n::es(), t0);
    let approval_id = ids[0];

    let spike_toast = orion_hud_toast::Toast::new_at(
        orion_hud_toast::ToastKind::PowerSpike {
            watts: 285.0,
            cap_w: 270.0,
            gpu_name: Some("RTX 3080 Ti".into()),
        },
        t0,
    );
    let spike_id = spike_toast.id;
    assert!(manager.queue_mut().push(spike_toast, t0));

    manager.sync_slots(
        orion_hud_toast::Rect {
            x: 0.0,
            y: 0.0,
            width: 1920.0,
            height: 1040.0,
        },
        t0,
    );

    let click_t = t0 + Duration::from_millis(700);

    // 1. Deny sends ConfirmOsAction { approve: false }
    let deny_outcome = manager
        .invoke_real_window_action(approval_id, ToastAction::Deny, click_t, &bridge)
        .expect("Deny must execute after 600ms");
    assert!(deny_outcome.close_toast_window);
    assert!(!deny_outcome.activate_main_window);
    match command_rx.try_recv().expect("Deny must send command") {
        orion_app::bridge::BridgeCommand::ConfirmOsAction { token, approve } => {
            assert_eq!(token, fake_tok);
            assert!(!approve);
        }
        _ => panic!("Expected ConfirmOsAction"),
    }

    // 2. ViewInHud activates main window and sends no OS decision
    let view_outcome = manager
        .invoke_real_window_action(spike_id, ToastAction::ViewInHud, click_t, &bridge)
        .expect("ViewInHud must execute after 600ms");
    assert!(view_outcome.activate_main_window);
    assert!(view_outcome.close_toast_window);
    assert!(command_rx.try_recv().is_err());
}

#[test]
fn test_dismiss_via_close_button_suppresses_resurrection_on_store_sync() {
    let store = OrionHudStore::new();
    let token = format!("{}-close-dismiss-test-token", "CONFIRM");

    store.add_pending_action(PendingOsAction::new(
        token.clone(),
        OsActionRequest::InvokeElement {
            automation_id_or_name: "btn_test".into(),
            window: Some("App".into()),
        },
        "Test dismiss suppression",
        1000.0,
    ));

    let mut manager = ToastManager::new(true);
    let now = Instant::now();
    let ids = manager.sync_pending_actions(&store, &I18n::es(), now);
    assert_eq!(ids.len(), 1);
    let toast_id = ids[0];
    assert_eq!(manager.queue().visible().len(), 1);

    // User closes via ✕
    manager.dismiss_toast(toast_id, now);
    assert!(manager.queue().visible().is_empty());

    // Next sync while the pending action is still present in store
    let next_sync_ids =
        manager.sync_pending_actions(&store, &I18n::es(), now + Duration::from_secs(1));

    // R11-2: The dismissed toast must NOT resurrect on next sync
    assert!(
        next_sync_ids.is_empty(),
        "Dismissed toast must not be re-created on next sync while card remains in store"
    );
    assert!(
        manager.queue().visible().is_empty(),
        "Queue visible must remain empty after re-sync of dismissed action"
    );
    assert_eq!(manager.queue().waiting_count(), 0);
}

#[test]
fn test_repositioned_living_toast_rearms_view_gate_on_slot_change() {
    let mut manager = ToastManager::new(true);
    let now = Instant::now();

    let t1 = orion_hud_toast::Toast::new_at(
        orion_hud_toast::ToastKind::Info {
            title: "T1".into(),
            body: "B1".into(),
        },
        now,
    );
    let t2 = orion_hud_toast::Toast::new_at(
        orion_hud_toast::ToastKind::Info {
            title: "T2".into(),
            body: "B2".into(),
        },
        now,
    );
    let id1 = t1.id;
    let id2 = t2.id;

    manager.queue_mut().push(t1, now);
    manager.queue_mut().push(t2, now);

    let work_area = orion_hud_toast::Rect {
        x: 0.0,
        y: 0.0,
        width: 1920.0,
        height: 1040.0,
    };
    manager.sync_slots(work_area, now);

    // Retrieve shared gate handle for T2 (as held by the living view)
    let view_gate_t2 = manager
        .shared_arm_gate(id2)
        .expect("T2 must have shared arm gate");

    // Advance 2s: both would be armed if unmoved
    let t_armed = now + Duration::from_secs(2);
    assert!(
        view_gate_t2.get().is_armed_at(t_armed),
        "T2 view gate is armed at 2s"
    );

    // Dismiss T1 at 2s, causing T2 to drop from slot 1 to slot 0
    manager.dismiss_toast(id1, t_armed);
    let updates = manager.sync_slots(work_area, t_armed);

    let t2_update = updates
        .iter()
        .find(|(id, _, _)| *id == id2)
        .expect("T2 must be updated");
    assert!(t2_update.2, "T2 must be marked moved");

    // R11-1: The gate held by the VIEW must be rearmed!
    // 100 ms after slot movement, the view's gate MUST reject clicks
    assert!(
        !view_gate_t2
            .get()
            .is_armed_at(t_armed + Duration::from_millis(100)),
        "T2 view gate must NOT accept clicks 100 ms after moving slots"
    );

    // 700 ms after slot movement, the view's gate is armed again
    assert!(
        view_gate_t2
            .get()
            .is_armed_at(t_armed + Duration::from_millis(700)),
        "T2 view gate must accept clicks 700 ms after moving slots"
    );
}

#[test]
fn test_win32_reposition_scales_logical_to_physical_pixels() {
    let geo = orion_hud_toast::Rect {
        x: 1554.0,
        y: 776.0,
        width: 350.0,
        height: 210.0,
    };

    // Scale 1.5 (150% DPI, typical on 1080p laptops)
    let (phys_x, phys_y, phys_w, phys_h) =
        orion_app::toast_manager::win32_toast::logical_to_physical_rect(&geo, 1.5);

    assert_eq!(phys_x, 2331);
    assert_eq!(phys_y, 1164);
    assert_eq!(phys_w, 525);
    assert_eq!(phys_h, 315);
}

#[test]
fn test_toast_window_options_starts_hidden_so_shim_prevents_focus_steal() {
    use orion_app::toast_manager::make_toast_window_options;
    use orion_hud_toast::{Rect as ToastRect, ToastId};

    let geo = ToastRect {
        x: 1554.0,
        y: 804.0,
        width: 350.0,
        height: 220.0,
    };
    let options = make_toast_window_options(&geo, ToastId(7));
    assert!(
        !options.show,
        "Toast window must open hidden (show: false) so Win32 shim sets WS_EX_NOACTIVATE before SW_SHOWNOACTIVATE (F11-4)"
    );
    assert!(!options.focus, "Toast window must never request focus");
}

#[test]
fn test_reposition_outer_origin_preserves_dwm_frame_and_applies_dpi_scale() {
    use orion_app::toast_manager::win32_toast::compute_reposition_outer_origin;

    // Target slot 0 in logical client coordinates (1920x1040 work area, 350x220 toast, 16px margin)
    let target_geo = orion_hud_toast::Rect {
        x: 1554.0,
        y: 804.0,
        width: 350.0,
        height: 220.0,
    };

    // Living window currently in slot 1: invisible 8px DWM left/right/bottom frame
    // outer rect = (1546, 576, 1912, 804), client origin on screen = (1554, 576) -> frame_dx = -8, frame_dy = 0
    let (x100, y100) =
        compute_reposition_outer_origin(&target_geo, 1.0, (1546, 576, 1912, 804), (1554, 576));
    assert_eq!(
        (x100, y100),
        (1546, 804),
        "100% DPI reposition must preserve -8px DWM outer frame offset (F11-2)"
    );

    // At 150% DPI, logical (1554, 804) -> physical (2331, 1206), with -12px DWM frame -> (2319, 1206)
    let (x150, y150) =
        compute_reposition_outer_origin(&target_geo, 1.5, (2319, 864, 2868, 1206), (2331, 864));
    assert_eq!(
        (x150, y150),
        (2319, 1206),
        "150% DPI reposition must multiply logical target by scale before applying frame offset (M9/R11-3)"
    );
}

#[cfg(windows)]
#[test]
fn test_reposition_swp_flags_preserve_size_and_avoid_activation() {
    use orion_app::toast_manager::win32_toast::reposition_swp_flags_preserve_size;
    assert!(
        reposition_swp_flags_preserve_size(),
        "Reposition SetWindowPos flags must include SWP_NOSIZE and SWP_NOACTIVATE (F11-2)"
    );
}

#[test]
fn test_initial_outer_rect_computes_exact_client_bounds_with_dwm_frame() {
    use orion_app::toast_manager::win32_toast::compute_outer_rect_for_client;

    let geo = orion_hud_toast::Rect {
        x: 1554.0,
        y: 804.0,
        width: 350.0,
        height: 220.0,
    };
    // Hidden window created by GPUI with CW_USEDEFAULT had 16px horizontal and 8px vertical DWM frame:
    // outer = (104, 104, 1544, 863) -> 1440x759; client = 1424x751 at screen (112, 104)
    let (ox, oy, ow, oh) =
        compute_outer_rect_for_client(&geo, 1.0, (104, 104, 1544, 863), (112, 104), (1424, 751));
    assert_eq!(
        (ox, oy, ow, oh),
        (1546, 804, 366, 228),
        "Hidden toast window must be sized so its client rect is exact 350x220 at (1554, 804)"
    );
}

#[test]
fn test_toast_repaint_cadence_drops_to_5fps_after_arm_and_stops_on_expiry() {
    use orion_app::toast_manager::ToastWindowView;
    use orion_hud_toast::{ArmGate, Toast, ToastKind};
    use orion_theme::brand::BrandTokens;

    let now = Instant::now();
    let toast = Toast::new_at(
        ToastKind::PowerSpike {
            watts: 285.0,
            cap_w: 270.0,
            gpu_name: Some("RTX 3080 Ti".into()),
        },
        now,
    );
    let view = ToastWindowView {
        toast,
        i18n: I18n::es(),
        brand: BrandTokens::default(),
        arm_gate: std::rc::Rc::new(std::cell::Cell::new(ArmGate::new(
            now,
            Duration::from_millis(600),
        ))),
        on_action: None,
        first_frame_rendered: false,
    };

    assert_eq!(
        view.next_repaint_delay(now + Duration::from_millis(100)),
        Some(Duration::from_millis(16)),
        "Entrance animation runs at ~60fps"
    );
    assert_eq!(
        view.next_repaint_delay(now + Duration::from_millis(400)),
        Some(Duration::from_millis(16)),
        "Arm gate window runs at ~60fps"
    );
    assert_eq!(
        view.next_repaint_delay(now + Duration::from_secs(2)),
        Some(Duration::from_millis(200)),
        "Steady TTL bar drops to ~5fps to cut idle GPU/CPU usage (F11-5 / R11-4)"
    );
    assert_eq!(
        view.next_repaint_delay(now + Duration::from_secs(15)),
        None,
        "Repaint loop exits cleanly once TTL finishes (F11-5 / R11-4)"
    );
}

#[test]
fn test_small_work_area_clamps_visible_toasts_to_fitting_slots() {
    use orion_hud_toast::{Rect as ToastRect, Toast, ToastKind};

    let mut manager = ToastManager::new(true);
    let t0 = Instant::now();
    for i in 1..=3 {
        assert!(manager.queue_mut().push(
            Toast::new_at(
                ToastKind::Info {
                    title: format!("T{i}"),
                    body: format!("B{i}"),
                },
                t0,
            ),
            t0,
        ));
    }
    assert_eq!(manager.queue().visible().len(), 3);

    // 1080p at 175% DPI (~617 logical px height): fits 2 toasts of 220px, not 3 (R11-6)
    let small_work_area = ToastRect {
        x: 0.0,
        y: 0.0,
        width: 1097.0,
        height: 617.0,
    };
    let updates = manager.sync_slots(small_work_area, t0);
    assert_eq!(updates.len(), 2);
    assert_eq!(
        manager.queue().visible().len(),
        2,
        "Third toast must return to waiting queue rather than staying visible without a window (R11-6)"
    );
    assert_eq!(manager.queue().waiting_count(), 1);
}

#[test]
fn test_toast_manager_respects_custom_hub_approval_ttl() {
    use orion_hud_toast::ToastKind;

    let store = OrionHudStore::new();
    let now = Instant::now();
    let now_epoch_secs = std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .unwrap()
        .as_secs_f64();

    // Action created 15s ago with a 20s policy/hub TTL -> ~5s remaining (R11-7)
    store.add_pending_action(PendingOsAction::new(
        String::from("tok-r11-7-custom-ttl"),
        OsActionRequest::SendHotkey {
            keys: vec!["Ctrl".into(), "S".into()],
        },
        "Save document",
        now_epoch_secs - 15.0,
    ));

    let mut manager = ToastManager::new(true).with_approval_ttl(Duration::from_secs(20));
    let ids = manager.sync_pending_actions(&store, &I18n::es(), now);
    assert_eq!(ids.len(), 1);
    let toast = manager
        .queue()
        .visible()
        .iter()
        .find(|t| t.id == ids[0])
        .unwrap();
    match &toast.kind {
        ToastKind::OsApproval { ttl, .. } => {
            assert!(
                *ttl <= Duration::from_secs(6) && *ttl >= Duration::from_secs(4),
                "Toast TTL must match hub timeout (20s - 15s = ~5s, R11-7), got {:?}",
                ttl
            );
        }
        _ => panic!("Expected OsApproval toast"),
    }
}

#[test]
fn r3_toast_window_view_apply_locale_updates_i18n_and_os_approval_process() {
    use orion_app::toast_manager::ToastWindowView;
    use orion_config::i18n::Locale;
    use orion_hud_toast::{ArmGate, Toast, ToastKind};
    use orion_theme::brand::BrandTokens;

    let action = OsActionRequest::SendHotkey {
        keys: vec!["Ctrl".into(), "V".into()],
    };
    let now = Instant::now();
    let toast = Toast::new_at(
        ToastKind::OsApproval {
            token_fingerprint: "tok-locale".into(),
            action_summary: "Paste".into(),
            process: orion_hud_tools::confirmation_action_desc(&action, &I18n::es()),
            ttl: Duration::from_secs(60),
        },
        now,
    );
    let mut view = ToastWindowView {
        toast,
        i18n: I18n::es(),
        brand: BrandTokens::default(),
        arm_gate: std::rc::Rc::new(std::cell::Cell::new(ArmGate::default_at(now))),
        on_action: None,
        first_frame_rendered: false,
    };

    let en_desc = orion_hud_tools::confirmation_action_desc(&action, &I18n::en());
    view.apply_locale(I18n::en(), Some(en_desc.clone()));
    assert_eq!(view.i18n.locale(), Locale::En);
    match &view.toast.kind {
        ToastKind::OsApproval { process, .. } => assert_eq!(process, &en_desc),
        other => panic!("expected OsApproval, got {other:?}"),
    }
}

#[test]
fn r3_win32_window_plan_applies_scale_and_kills_m9() {
    use orion_app::toast_manager::win32_toast::{
        Win32WindowBounds, plan_initial_window_bounds, plan_reposition_window,
    };
    use orion_hud_toast::Rect as ToastRect;

    let geo = ToastRect {
        x: 1554.0,
        y: 804.0,
        width: 350.0,
        height: 220.0,
    };

    // Initial placement with DWM frame at 150% DPI (1.5x)
    let init_with_frame = plan_initial_window_bounds(
        &geo,
        1.5,
        Some(((2319, 864, 2868, 1206), (2331, 864), (525, 330))),
    );
    assert_eq!(
        init_with_frame.bounds,
        Win32WindowBounds {
            x: 2319,
            y: 1206,
            width: 549,
            height: 342,
        }
    );
    assert!(!init_with_frame.preserve_size);

    // Initial placement fallback (without DWM metrics) still applies scale 1.5 (kills M9)
    let init_fallback = plan_initial_window_bounds(&geo, 1.5, None);
    assert_eq!(
        init_fallback.bounds,
        Win32WindowBounds {
            x: 2331,
            y: 1206,
            width: 525,
            height: 330,
        }
    );

    // Reposition with DWM frame at 150% DPI
    let repo_with_frame =
        plan_reposition_window(&geo, 1.5, Some(((2319, 864, 2868, 1206), (2331, 864))));
    assert_eq!(
        repo_with_frame.bounds,
        Win32WindowBounds {
            x: 2319,
            y: 1206,
            width: 0,
            height: 0,
        }
    );
    assert!(repo_with_frame.preserve_size);

    // Reposition fallback (without metrics) still applies scale 1.5 (kills M9)
    let repo_fallback = plan_reposition_window(&geo, 1.5, None);
    assert_eq!(
        repo_fallback.bounds,
        Win32WindowBounds {
            x: 2331,
            y: 1206,
            width: 0,
            height: 0,
        }
    );
    assert!(repo_fallback.preserve_size);

    #[cfg(windows)]
    {
        use orion_app::toast_manager::win32_toast::{
            ShimOutcome, Win32ToastHost, WindowMetrics, apply_toast_shim_with,
            reposition_toast_window_with,
        };
        use std::cell::RefCell;

        struct RecordedCall {
            bounds: Win32WindowBounds,
            is_initial: bool,
        }

        struct FakeHost {
            metrics: Option<WindowMetrics>,
            calls: RefCell<Vec<RecordedCall>>,
        }

        impl Win32ToastHost for FakeHost {
            fn find_window(&self, _title: &str) -> Result<usize, String> {
                Ok(1)
            }
            fn get_window_metrics(&self, _hwnd: usize) -> Option<WindowMetrics> {
                self.metrics
            }
            fn apply_initial_pos(
                &self,
                _hwnd: usize,
                bounds: Win32WindowBounds,
                _swp_flags: u32,
            ) -> Result<(), String> {
                self.calls.borrow_mut().push(RecordedCall {
                    bounds,
                    is_initial: true,
                });
                Ok(())
            }
            fn apply_reposition_pos(
                &self,
                _hwnd: usize,
                bounds: Win32WindowBounds,
                _swp_flags: u32,
            ) -> Result<(), String> {
                self.calls.borrow_mut().push(RecordedCall {
                    bounds,
                    is_initial: false,
                });
                Ok(())
            }
            fn show_noactivate(&self, _hwnd: usize) -> Result<(), String> {
                Ok(())
            }
        }

        let host = FakeHost {
            metrics: Some(((2319, 864, 2868, 1206), (2331, 864), (525, 330))),
            calls: RefCell::new(Vec::new()),
        };
        assert_eq!(
            apply_toast_shim_with("OrionXn toast 1", &geo, 1.5, &host),
            ShimOutcome::Shown
        );
        reposition_toast_window_with("OrionXn toast 1", &geo, 1.5, &host).unwrap();
        let calls = host.calls.borrow();
        assert_eq!(calls.len(), 2);
        assert_eq!(
            calls[0].bounds,
            Win32WindowBounds {
                x: 2319,
                y: 1206,
                width: 549,
                height: 342,
            }
        );
        assert!(calls[0].is_initial);
        assert_eq!((calls[1].bounds.x, calls[1].bounds.y), (2319, 1206));
        assert!(!calls[1].is_initial);

        // Also test fallback path (no DWM metrics) still applies scale 1.5
        let fallback_host = FakeHost {
            metrics: None,
            calls: RefCell::new(Vec::new()),
        };
        assert_eq!(
            apply_toast_shim_with("OrionXn toast 2", &geo, 1.5, &fallback_host),
            ShimOutcome::Shown
        );
        reposition_toast_window_with("OrionXn toast 2", &geo, 1.5, &fallback_host).unwrap();
        let fb_calls = fallback_host.calls.borrow();
        assert_eq!(
            fb_calls[0].bounds,
            Win32WindowBounds {
                x: 2331,
                y: 1206,
                width: 525,
                height: 330,
            }
        );
        assert_eq!((fb_calls[1].bounds.x, fb_calls[1].bounds.y), (2331, 1206));
    }
}

#[test]
fn r3_toast_sync_pending_actions_redacts_secrets_and_token_from_summary() {
    use orion_hud_toast::ToastKind;

    let token = format!("{}-new1-99887766", "CONFIRM");
    let store = OrionHudStore::new();
    store.add_pending_action(PendingOsAction::new(
        token.clone(),
        OsActionRequest::InvokeElement {
            automation_id_or_name: "Save".into(),
            window: Some("Editor".into()),
        },
        format!("Send Bearer top-secret-jwt with {token}"),
        1000.0,
    ));

    let mut manager = ToastManager::new(true);
    let ids = manager.sync_pending_actions(&store, &I18n::es(), Instant::now());
    assert_eq!(ids.len(), 1);
    let toast = &manager.queue().visible()[0];
    match &toast.kind {
        ToastKind::OsApproval { action_summary, .. } => {
            assert!(
                !action_summary.contains(&token),
                "action_summary must scrub confirmation_token: {action_summary}"
            );
            assert!(
                !action_summary.contains("top-secret-jwt"),
                "action_summary must redact Bearer secret: {action_summary}"
            );
            assert!(action_summary.contains("[REDACTED]"));
        }
        other => panic!("expected OsApproval, got {other:?}"),
    }
}

#[test]
fn new2_close_all_windows_clears_toast_queues_and_tracking() {
    let store = OrionHudStore::new();
    let token = format!("{}-new2-close-1234", "CONFIRM");
    store.add_pending_action(PendingOsAction::new(
        token,
        OsActionRequest::InvokeElement {
            automation_id_or_name: "Run".into(),
            window: Some("Terminal".into()),
        },
        "Confirm run",
        1000.0,
    ));

    let mut manager = ToastManager::new(true);
    let ids = manager.sync_pending_actions(&store, &I18n::es(), Instant::now());
    assert_eq!(ids.len(), 1);
    assert_eq!(manager.queue().visible().len(), 1);

    manager.clear_queues_and_state();
    assert!(manager.queue().visible().is_empty());
    assert!(manager.queue().waiting().is_empty());
    assert!(manager.window_geometries().is_empty());
}

#[test]
fn s18_toast_brand_update_and_canary_respects_enabled() {
    use orion_app::toast_manager::ToastWindowView;
    use orion_hud_toast::{ArmGate, Toast, ToastKind};
    use orion_theme::{BrandTokens, brand_tokens_light};
    use std::cell::Cell;
    use std::rc::Rc;

    let now = Instant::now();
    // Disabled manager never enqueues canary toast
    let mut disabled = ToastManager::new(false);
    assert!(disabled.push_canary_toast(&I18n::es(), now).is_none());
    assert!(disabled.queue().visible().is_empty());

    // Enabled manager enqueues canary toast
    let mut enabled = ToastManager::new(true);
    let canary_id = enabled.push_canary_toast(&I18n::es(), now);
    assert!(canary_id.is_some());
    assert_eq!(enabled.queue().visible().len(), 1);

    // ToastWindowView::apply_brand updates palette in place for 1-frame theme switch
    let mut view = ToastWindowView {
        toast: Toast::new_at(
            ToastKind::Info {
                title: "Canary".into(),
                body: "Body".into(),
            },
            now,
        ),
        i18n: I18n::es(),
        brand: BrandTokens::new(),
        arm_gate: Rc::new(Cell::new(ArmGate::default_at(now))),
        on_action: None,
        first_frame_rendered: false,
    };
    let light = brand_tokens_light();
    view.apply_brand(light);
    assert_eq!(view.brand, light);
}

#[test]
fn s23_toast_window_options_uses_transparent_background() {
    use gpui::WindowBackgroundAppearance;
    use orion_app::toast_manager::make_toast_window_options;
    use orion_hud_toast::{Rect as ToastRect, ToastId};

    let geo = ToastRect {
        x: 1500.0,
        y: 800.0,
        width: 350.0,
        height: 220.0,
    };
    let opts = make_toast_window_options(&geo, ToastId(77));
    assert_eq!(
        opts.window_background,
        WindowBackgroundAppearance::Transparent,
        "toast popup window must use Transparent background to eliminate black rounded corners"
    );
}

#[test]
fn s23_toast_scrubs_confirm_prefix_from_process_summary_and_context_line() {
    use orion_hud_toast::ToastViewData;

    let raw_token = format!("{}-deadbeef1234567890abcdef", "CONFIRM");
    let extra_token = format!("{}-99887766aabbccdd", "CONFIRM");
    let store = OrionHudStore::new();
    store.add_pending_action(PendingOsAction::new(
        raw_token.clone(),
        OsActionRequest::InvokeElement {
            automation_id_or_name: format!("Pegar (Ctrl+V) {extra_token}"),
            window: Some("Sin título: Bloc de notas".into()),
        },
        format!("Pegar en el Bloc de notas ({extra_token})"),
        1000.0,
    ));

    let mut manager = ToastManager::new(true);
    let now = Instant::now();
    let ids = manager.sync_pending_actions(&store, &I18n::es(), now);
    assert_eq!(ids.len(), 1);
    let toast = &manager.queue().visible()[0];
    let view_data = ToastViewData::from_toast(toast, &I18n::es(), now);

    for (field, text) in [
        ("title", &view_data.title),
        ("description", &view_data.description),
        ("context_line", &view_data.context_line),
    ] {
        assert!(
            !text.to_ascii_uppercase().contains("CONFIRM-")
                && !text.to_ascii_uppercase().contains("(CONFI"),
            "ToastViewData.{field} must never leak CONFIRM- prefix or '(CONFI...': {text}"
        );
    }
}

#[cfg(windows)]
#[test]
fn s23d_borderless_rounded_style_preserves_ws_border_and_strips_caption_frame() {
    use orion_app::toast_manager::win32_toast::compute_borderless_rounded_style;
    use windows::Win32::UI::WindowsAndMessaging::{
        WS_BORDER, WS_CAPTION, WS_DLGFRAME, WS_POPUP, WS_THICKFRAME, WS_VISIBLE,
    };

    // Case 1: full captioned resizable window -> strips caption/thickframe/dlgframe, keeps WS_BORDER + WS_POPUP/WS_VISIBLE
    // Note: in Win32, WS_CAPTION == (WS_BORDER | WS_DLGFRAME), so clearing WS_DLGFRAME while keeping WS_BORDER
    // disables WS_CAPTION without stripping the WS_BORDER bit DWM needs for DWMWCP_ROUND.
    let raw = (WS_POPUP.0 | WS_VISIBLE.0 | WS_CAPTION.0 | WS_THICKFRAME.0 | WS_DLGFRAME.0) as isize;
    let next = compute_borderless_rounded_style(raw);
    assert_ne!(
        next & (WS_CAPTION.0 as isize),
        WS_CAPTION.0 as isize,
        "WS_CAPTION combination must not remain active"
    );
    assert_eq!(
        next & (WS_THICKFRAME.0 as isize),
        0,
        "WS_THICKFRAME must be stripped"
    );
    assert_eq!(
        next & (WS_DLGFRAME.0 as isize),
        0,
        "WS_DLGFRAME must be stripped"
    );
    assert_ne!(
        next & (WS_BORDER.0 as isize),
        0,
        "WS_BORDER MUST remain active so Windows 11 DWM applies DWMWCP_ROUND"
    );
    assert_ne!(next & (WS_POPUP.0 as isize), 0, "WS_POPUP preserved");
    assert_ne!(next & (WS_VISIBLE.0 as isize), 0, "WS_VISIBLE preserved");

    // Case 2: plain popup without WS_BORDER -> enables WS_BORDER for DWM rounded corners
    let plain = WS_POPUP.0 as isize;
    let rounded = compute_borderless_rounded_style(plain);
    assert_ne!(rounded & (WS_BORDER.0 as isize), 0);
    assert_eq!(rounded & (WS_DLGFRAME.0 as isize), 0);
    assert_ne!(rounded & (WS_CAPTION.0 as isize), WS_CAPTION.0 as isize);
}

#[cfg(windows)]
#[test]
fn s24b_apply_toast_window_styles_strips_frame_before_measuring_metrics() {
    use orion_app::toast_manager::win32_toast::{
        ShimOutcome, Win32ToastHost, Win32WindowBounds, WindowMetrics, apply_toast_shim_with,
    };
    use orion_hud_toast::Rect as ToastRect;
    use std::cell::{Cell, RefCell};

    struct OrderCheckingHost {
        style_applied: Cell<bool>,
        recorded_bounds: RefCell<Option<Win32WindowBounds>>,
    }

    impl Win32ToastHost for OrderCheckingHost {
        fn find_window(&self, _title: &str) -> Result<usize, String> {
            Ok(42)
        }

        fn apply_borderless_style(&self, _hwnd: usize) -> Result<(), String> {
            self.style_applied.set(true);
            Ok(())
        }

        fn get_window_metrics(&self, _hwnd: usize) -> Option<WindowMetrics> {
            if self.style_applied.get() {
                // 1px WS_BORDER on all 4 sides -> 352x222
                Some(((100, 100, 452, 322), (101, 101), (350, 220)))
            } else {
                // Unstripped captioned window -> thick frame + titlebar -> 366x260
                Some(((100, 100, 466, 360), (108, 131), (350, 220)))
            }
        }

        fn apply_initial_pos(
            &self,
            _hwnd: usize,
            bounds: Win32WindowBounds,
            _swp_flags: u32,
        ) -> Result<(), String> {
            *self.recorded_bounds.borrow_mut() = Some(bounds);
            Ok(())
        }

        fn apply_reposition_pos(
            &self,
            _hwnd: usize,
            _bounds: Win32WindowBounds,
            _swp_flags: u32,
        ) -> Result<(), String> {
            Ok(())
        }
        fn show_noactivate(&self, _hwnd: usize) -> Result<(), String> {
            Ok(())
        }
    }

    let host = OrderCheckingHost {
        style_applied: Cell::new(false),
        recorded_bounds: RefCell::new(None),
    };
    let geo = ToastRect {
        x: 1500.0,
        y: 800.0,
        width: 350.0,
        height: 220.0,
    };
    assert_eq!(
        apply_toast_shim_with("OrionXn toast order", &geo, 1.0, &host),
        ShimOutcome::Shown
    );
    assert!(
        host.style_applied.get(),
        "apply_borderless_style must run before get_window_metrics"
    );
    let bounds = host
        .recorded_bounds
        .borrow()
        .expect("initial pos must be applied");
    assert_eq!(bounds.width, 352);
    assert_eq!(bounds.height, 222);
}

// FIX-15 M-2: an armed approval toast whose TTL already elapsed must reject Approve
// (fail-closed in the UI, not only in the executor). Deny stays allowed.
#[test]
fn fix15_m2_expired_approval_toast_rejects_approve_but_allows_deny() {
    let store = OrionHudStore::new();
    let (bridge, command_rx) = orion_app::bridge::AppBridge::mock_channel(store.clone());
    let now_epoch = std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .unwrap()
        .as_secs_f64();
    store.add_pending_action(PendingOsAction::new(
        "fix15-m2-token",
        OsActionRequest::ListWindows,
        "List windows",
        now_epoch,
    ));

    let mut manager = ToastManager::new(true).with_approval_ttl(Duration::from_secs(1));
    let now = Instant::now();
    let toast_id = manager.sync_pending_actions(&store, &I18n::es(), now)[0];
    let work_area = orion_hud_toast::Rect {
        x: 0.0,
        y: 0.0,
        width: 1920.0,
        height: 1040.0,
    };
    manager.sync_slots(work_area, now);

    // Armed (>= 600 ms) but past the 1 s TTL, before the 1 s ticker removed it.
    let late = now + Duration::from_millis(1_500);
    assert!(
        manager
            .invoke_real_window_action(toast_id, ToastAction::Approve, late, &bridge)
            .is_none(),
        "Approve after TTL must be rejected"
    );
    assert!(command_rx.try_recv().is_err(), "no ConfirmOsAction sent");
    assert_eq!(store.snapshot().pending_actions.len(), 1);

    // Deny is still honoured (fail-closed direction).
    assert!(
        manager
            .invoke_real_window_action(toast_id, ToastAction::Deny, late, &bridge)
            .is_some()
    );
    match command_rx.try_recv().expect("deny command") {
        orion_app::bridge::BridgeCommand::ConfirmOsAction { approve, .. } => assert!(!approve),
        other => panic!("unexpected command {other:?}"),
    }
}

// FIX-15 M-1: toasts open hidden on Windows; if placement fails the window must still be
// revealed, and a window that cannot be found is reported so the caller can retry.
#[cfg(windows)]
#[test]
fn fix15_m1_shim_always_reveals_toast_and_reports_missing_window() {
    use orion_app::toast_manager::win32_toast::{
        ShimOutcome, Win32ToastHost, Win32WindowBounds, WindowMetrics, apply_toast_shim_with,
    };
    use std::cell::RefCell;

    struct FlakyHost {
        found: bool,
        place_ok: bool,
        style_ok: bool,
        log: RefCell<Vec<&'static str>>,
    }
    impl Win32ToastHost for FlakyHost {
        fn find_window(&self, _title: &str) -> Result<usize, String> {
            if self.found {
                Ok(7)
            } else {
                Err("not found".into())
            }
        }
        fn apply_borderless_style(&self, _hwnd: usize) -> Result<(), String> {
            if self.style_ok {
                Ok(())
            } else {
                Err("SetWindowLongPtrW failed".into())
            }
        }
        fn get_window_metrics(&self, _hwnd: usize) -> Option<WindowMetrics> {
            None
        }
        fn apply_initial_pos(
            &self,
            _h: usize,
            _b: Win32WindowBounds,
            _f: u32,
        ) -> Result<(), String> {
            self.log.borrow_mut().push("place");
            if self.place_ok {
                Ok(())
            } else {
                Err("SetWindowPos failed".into())
            }
        }
        fn apply_reposition_pos(
            &self,
            _h: usize,
            _b: Win32WindowBounds,
            _f: u32,
        ) -> Result<(), String> {
            Ok(())
        }
        fn show_noactivate(&self, _hwnd: usize) -> Result<(), String> {
            self.log.borrow_mut().push("show");
            Ok(())
        }
    }
    let geo = orion_hud_toast::Rect {
        x: 10.0,
        y: 10.0,
        width: 350.0,
        height: 220.0,
    };

    let ok = FlakyHost {
        found: true,
        place_ok: true,
        style_ok: true,
        log: RefCell::new(vec![]),
    };
    assert_eq!(
        apply_toast_shim_with("t", &geo, 1.0, &ok),
        ShimOutcome::Shown
    );
    assert_eq!(*ok.log.borrow(), vec!["place", "show"]);

    let bad_place = FlakyHost {
        found: true,
        place_ok: false,
        style_ok: true,
        log: RefCell::new(vec![]),
    };
    assert_eq!(
        apply_toast_shim_with("t", &geo, 1.0, &bad_place),
        ShimOutcome::ShownUnplaced
    );
    assert_eq!(
        *bad_place.log.borrow(),
        vec!["place", "show"],
        "must reveal even if placement fails"
    );

    let missing = FlakyHost {
        found: false,
        place_ok: true,
        style_ok: true,
        log: RefCell::new(vec![]),
    };
    assert_eq!(
        apply_toast_shim_with("t", &geo, 1.0, &missing),
        ShimOutcome::NotFound
    );
    assert!(missing.log.borrow().is_empty());

    let bad_style = FlakyHost {
        found: true,
        place_ok: true,
        style_ok: false,
        log: RefCell::new(vec![]),
    };
    assert_eq!(
        apply_toast_shim_with("t", &geo, 1.0, &bad_style),
        ShimOutcome::ShownUnplaced
    );
    assert_eq!(
        *bad_style.log.borrow(),
        vec!["place", "show"],
        "a failed borderless style must never keep the toast hidden"
    );
}
