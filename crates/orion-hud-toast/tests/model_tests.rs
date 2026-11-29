use orion_hud_toast::{
    ArmGate, Decision, Rect, Size, Toast, ToastEvent, ToastKind, ToastQueue, stack_layout,
};
use std::time::{Duration, Instant};

#[test]
fn toast_queue_caps_visible_and_dedupes() {
    let now = Instant::now();
    let mut queue = ToastQueue::new_at(now);

    let t1 = Toast::new(ToastKind::Info {
        title: "T1".into(),
        body: "B1".into(),
    });
    let t2 = Toast::new(ToastKind::Info {
        title: "T2".into(),
        body: "B2".into(),
    });
    let t3 = Toast::new(ToastKind::Info {
        title: "T3".into(),
        body: "B3".into(),
    });
    let t4 = Toast::new(ToastKind::Info {
        title: "T4".into(),
        body: "B4".into(),
    });

    queue.push(t1.clone(), now);
    queue.push(t2.clone(), now);
    queue.push(t3.clone(), now);
    queue.push(t4.clone(), now);

    assert_eq!(queue.visible().len(), 3);
    assert_eq!(queue.waiting_count(), 1);

    queue.push(t1.clone(), now);
    assert_eq!(queue.visible().len(), 3);
    assert_eq!(queue.waiting_count(), 1);

    queue.dismiss(t1.id, now);
    assert_eq!(queue.visible().len(), 3);
    assert_eq!(queue.waiting_count(), 0);
}

#[test]
fn approval_toast_expiry_emits_deny() {
    let now = Instant::now();
    let mut queue = ToastQueue::new_at(now);

    let toast = Toast::new(ToastKind::OsApproval {
        token_fingerprint: "CONFIRM-fake-fingerprint...".into(),
        action_summary: "Write File".into(),
        process: "notepad.exe".into(),
        ttl: Duration::from_secs(60),
    });
    let id = toast.id;
    queue.push(toast, now);

    let events = queue.tick_at(now + Duration::from_secs(30));
    assert!(events.is_empty());
    assert_eq!(queue.visible().len(), 1);

    let events = queue.tick_at(now + Duration::from_secs(61));
    assert_eq!(events.len(), 1);
    match &events[0] {
        ToastEvent::Expired {
            id: expired_id,
            decision,
        } => {
            assert_eq!(*expired_id, id);
            assert_eq!(*decision, Some(Decision::Deny));
        }
        _ => panic!("Expected ToastEvent::Expired with Decision::Deny"),
    }
    assert_eq!(queue.visible().len(), 0);
}

#[test]
fn power_spike_cooldown() {
    let now = Instant::now();
    let mut queue = ToastQueue::new_at(now);

    let spike1 = Toast::new(ToastKind::PowerSpike {
        watts: 275.0,
        cap_w: 270.0,
        gpu_name: None,
    });
    let spike2 = Toast::new(ToastKind::PowerSpike {
        watts: 280.0,
        cap_w: 270.0,
        gpu_name: None,
    });

    assert!(queue.push(spike1, now));
    assert!(!queue.push(spike2.clone(), now + Duration::from_secs(60)));
    assert!(!queue.push(spike2.clone(), now + Duration::from_secs(299)));
    assert!(queue.push(spike2, now + Duration::from_secs(301)));
}

#[test]
fn stack_layout_bottom_right_inside_work_area() {
    let work_area = Rect {
        x: 0.0,
        y: 0.0,
        width: 1920.0,
        height: 1040.0,
    };
    let toast_size = Size {
        width: 350.0,
        height: 120.0,
    };
    let margin = 16.0;
    let gap = 8.0;

    let rects = stack_layout(work_area, toast_size, margin, gap, 3);
    assert_eq!(rects.len(), 3);

    assert_eq!(rects[0].x, 1554.0);
    assert_eq!(rects[0].y, 904.0);
    assert_eq!(rects[0].width, 350.0);
    assert_eq!(rects[0].height, 120.0);

    assert_eq!(rects[1].x, 1554.0);
    assert_eq!(rects[1].y, 776.0);

    assert_eq!(rects[2].x, 1554.0);
    assert_eq!(rects[2].y, 648.0);

    for r in &rects {
        assert!(r.x >= work_area.x + margin);
        assert!(r.y >= work_area.y + margin);
        assert!(r.x + r.width <= work_area.x + work_area.width - margin);
        assert!(r.y + r.height <= work_area.y + work_area.height - margin);
    }

    let dpi_work_area = Rect {
        x: 0.0,
        y: 0.0,
        width: 2880.0,
        height: 1560.0,
    };
    let dpi_toast_size = Size {
        width: 350.0 * 1.5,
        height: 120.0 * 1.5,
    };
    let dpi_margin = 16.0 * 1.5;
    let dpi_gap = 8.0 * 1.5;

    let dpi_rects = stack_layout(dpi_work_area, dpi_toast_size, dpi_margin, dpi_gap, 3);
    assert_eq!(dpi_rects.len(), 3);
    for r in &dpi_rects {
        assert!(r.x >= dpi_work_area.x + dpi_margin);
        assert!(r.y >= dpi_work_area.y + dpi_margin);
        assert!(r.x + r.width <= dpi_work_area.x + dpi_work_area.width - dpi_margin);
        assert!(r.y + r.height <= dpi_work_area.y + dpi_work_area.height - dpi_margin);
    }

    let tiny_work_area = Rect {
        x: 0.0,
        y: 0.0,
        width: 1920.0,
        height: 300.0,
    };
    let fit_rects = stack_layout(tiny_work_area, toast_size, margin, gap, 5);
    assert_eq!(fit_rects.len(), 2);
    for r in &fit_rects {
        assert!(r.y >= tiny_work_area.y + margin);
    }
}

#[test]
fn arm_gate_blocks_early_clicks() {
    let now = Instant::now();
    let gate = ArmGate::new(now, Duration::from_millis(600));

    assert!(!gate.is_armed_at(now));
    assert!(!gate.is_armed_at(now + Duration::from_millis(100)));
    assert!(!gate.is_armed_at(now + Duration::from_millis(599)));

    assert!(gate.is_armed_at(now + Duration::from_millis(600)));
    assert!(gate.is_armed_at(now + Duration::from_millis(1000)));
}

#[test]
fn approval_toast_never_contains_token() {
    let fake_token = format!("{}-e8f01b2a93c4d5e6f7a8b9c0d1e2f3a4", "CONFIRM");
    let fake_fingerprint = "fp-e8f01b...";

    let toast = Toast::new(ToastKind::OsApproval {
        token_fingerprint: fake_fingerprint.to_string(),
        action_summary: "Launch Process".into(),
        process: "cmd.exe".into(),
        ttl: Duration::from_secs(60),
    });

    let debug_str = format!("{toast:?}");
    let kind_debug = format!("{:?}", toast.kind);

    assert!(!debug_str.contains(&fake_token));
    assert!(!kind_debug.contains(&fake_token));
    assert!(debug_str.contains(fake_fingerprint));
    assert!(kind_debug.contains(fake_fingerprint));
}

#[test]
fn test_toast_view_data_derived_texts_and_redaction() {
    use orion_config::i18n::I18n;
    use orion_hud_toast::ToastViewData;

    let i18n_es = I18n::es();
    let now = Instant::now();
    let fingerprint = "fake-CONFIRM-9999...";

    let approval = Toast::new_at(
        ToastKind::OsApproval {
            token_fingerprint: fingerprint.to_string(),
            action_summary: "Paste in Notepad".into(),
            process: "notepad.exe".into(),
            ttl: Duration::from_secs(60),
        },
        now,
    );

    let view_es = ToastViewData::from_toast(&approval, &i18n_es, now + Duration::from_secs(15));
    let i18n_en = I18n::en();
    let view_en = ToastViewData::from_toast(&approval, &i18n_en, now + Duration::from_secs(15));
    assert_eq!(view_es.category, "AUTORIZACIÓN REQUERIDA");
    assert_eq!(view_es.title, "Paste in Notepad");
    assert_eq!(
        view_es.description,
        "OrionXn solicita confirmación para notepad.exe."
    );
    assert_eq!(
        view_en.description,
        "OrionXn requests confirmation for notepad.exe."
    );
    assert!(view_es.context_line.contains("notepad.exe"));
    assert!(view_es.context_line.contains(fingerprint));
    // TTL fraction at 15s of 60s: 45s left -> 0.75
    assert!((view_es.ttl_fraction - 0.75).abs() < 1e-3);
    assert_eq!(view_es.primary_button, "Aprobar");
    assert_eq!(view_es.secondary_button, Some("Denegar".to_string()));

    // Power spike over cap (285 W of 270 W) with GPU name
    let spike = Toast::new_at(
        ToastKind::PowerSpike {
            watts: 285.0,
            cap_w: 270.0,
            gpu_name: Some("RTX 4090".into()),
        },
        now,
    );
    let spike_view_es = ToastViewData::from_toast(&spike, &i18n_es, now + Duration::from_secs(6));
    let spike_view_en = ToastViewData::from_toast(&spike, &i18n_en, now + Duration::from_secs(6));
    assert_eq!(spike_view_es.category, "TELEMETRÍA GPU");
    assert!(spike_view_es.title.contains("Pico de Potencia"));
    assert!(spike_view_es.title.contains("285"));
    assert_eq!(spike_view_es.description, "RTX 4090");
    // V3: 285W over 270W is 15W over cap, without .abs()
    assert_eq!(spike_view_es.context_line, "15 W sobre el tope");
    assert_eq!(spike_view_en.context_line, "15 W over cap");
    assert_eq!(spike_view_es.primary_button, "Ver en el HUD");
    assert_eq!(spike_view_es.secondary_button, Some("Ignorar".to_string()));
    // Assert NO "Limitar a 220 W"
    assert_ne!(spike_view_es.primary_button, "Limitar a 220 W");
    assert_ne!(
        spike_view_es.secondary_button.as_deref(),
        Some("Limitar a 220 W")
    );
    // TTL fraction at 6s of 12s -> 0.5
    assert!((spike_view_es.ttl_fraction - 0.5).abs() < 1e-3);

    // Power spike under cap without GPU name (omitted)
    let spike_under = Toast::new_at(
        ToastKind::PowerSpike {
            watts: 250.0,
            cap_w: 270.0,
            gpu_name: None,
        },
        now,
    );
    let under_view_es = ToastViewData::from_toast(&spike_under, &i18n_es, now);
    let under_view_en = ToastViewData::from_toast(&spike_under, &i18n_en, now);
    assert_eq!(under_view_es.description, "");
    assert_eq!(under_view_es.context_line, "20 W restante");
    assert_eq!(under_view_en.context_line, "20 W remaining");
}

#[test]
fn test_waiting_toast_ttl_is_not_reset_on_promotion() {
    let now = Instant::now();
    let mut queue = ToastQueue::new_at(now);

    let t1 = Toast::new_at(
        ToastKind::OsApproval {
            token_fingerprint: "tok1...".into(),
            action_summary: "A1".into(),
            process: "p1".into(),
            ttl: Duration::from_secs(60),
        },
        now,
    );
    let t2 = Toast::new_at(
        ToastKind::OsApproval {
            token_fingerprint: "tok2...".into(),
            action_summary: "A2".into(),
            process: "p2".into(),
            ttl: Duration::from_secs(60),
        },
        now,
    );
    let t3 = Toast::new_at(
        ToastKind::OsApproval {
            token_fingerprint: "tok3...".into(),
            action_summary: "A3".into(),
            process: "p3".into(),
            ttl: Duration::from_secs(60),
        },
        now,
    );
    let t4 = Toast::new_at(
        ToastKind::OsApproval {
            token_fingerprint: "tok4...".into(),
            action_summary: "A4".into(),
            process: "p4".into(),
            ttl: Duration::from_secs(60),
        },
        now,
    );

    queue.push(t1.clone(), now);
    queue.push(t2.clone(), now);
    queue.push(t3.clone(), now);
    queue.push(t4.clone(), now);

    assert_eq!(queue.visible().len(), 3);
    assert_eq!(queue.waiting_count(), 1);

    // 40 seconds pass.
    let t_40 = now + Duration::from_secs(40);
    // Dismiss t1 -> t4 is promoted to visible
    queue.dismiss(t1.id, t_40);
    assert_eq!(queue.visible().len(), 3);
    assert_eq!(queue.waiting_count(), 0);

    // Advance to 65s since original creation. t4 had 60s TTL from creation.
    // T-7: If t4 was promoted, its TTL should NOT have been reset to a fresh 60s!
    let t_65 = now + Duration::from_secs(65);
    let events = queue.tick_at(t_65);
    let expired_ids: Vec<orion_hud_toast::ToastId> = events
        .iter()
        .filter_map(|e| match e {
            ToastEvent::Expired { id, .. } => Some(*id),
            _ => None,
        })
        .collect();

    assert!(
        expired_ids.contains(&t4.id),
        "Promoted toast t4 must expire after its original 60s TTL, not reset"
    );
}

#[test]
fn test_waiting_toast_expires_while_in_waiting_queue() {
    let now = Instant::now();
    let mut queue = ToastQueue::new_at(now);

    let t1 = Toast::new_at(
        ToastKind::OsApproval {
            token_fingerprint: "tok1...".into(),
            action_summary: "A1".into(),
            process: "p1".into(),
            ttl: Duration::from_secs(60),
        },
        now,
    );
    let t2 = Toast::new_at(
        ToastKind::OsApproval {
            token_fingerprint: "tok2...".into(),
            action_summary: "A2".into(),
            process: "p2".into(),
            ttl: Duration::from_secs(60),
        },
        now,
    );
    let t3 = Toast::new_at(
        ToastKind::OsApproval {
            token_fingerprint: "tok3...".into(),
            action_summary: "A3".into(),
            process: "p3".into(),
            ttl: Duration::from_secs(60),
        },
        now,
    );
    let t4 = Toast::new_at(
        ToastKind::OsApproval {
            token_fingerprint: "tok4...".into(),
            action_summary: "A4".into(),
            process: "p4".into(),
            ttl: Duration::from_secs(60),
        },
        now,
    );

    queue.push(t1.clone(), now);
    queue.push(t2.clone(), now);
    queue.push(t3.clone(), now);
    queue.push(t4.clone(), now);

    // Advance 65s without dismissing anything
    let t_65 = now + Duration::from_secs(65);
    let events = queue.tick_at(t_65);
    let expired_ids: Vec<orion_hud_toast::ToastId> = events
        .iter()
        .filter_map(|e| match e {
            ToastEvent::Expired {
                id,
                decision: Some(Decision::Deny),
            } => Some(*id),
            _ => None,
        })
        .collect();

    assert_eq!(
        expired_ids.len(),
        4,
        "All 4 toasts (visible and waiting) must expire and emit Deny"
    );
    assert!(expired_ids.contains(&t4.id));
    assert_eq!(queue.waiting_count(), 0);
}

#[test]
fn test_toast_view_data_truncates_long_texts_to_preserve_action_row() {
    use orion_config::i18n::I18n;
    use orion_hud_toast::ToastViewData;

    let i18n = I18n::es();
    let now = Instant::now();
    let long_summary = "A".repeat(500);
    let long_process = "B".repeat(500);

    let toast = Toast::new(ToastKind::OsApproval {
        token_fingerprint: "fp-test...".into(),
        action_summary: long_summary,
        process: long_process,
        ttl: Duration::from_secs(60),
    });

    let view_data = ToastViewData::from_toast(&toast, &i18n, now);

    // V1: Must truncate title and description so action row is never pushed out
    assert!(
        view_data.title.chars().count() <= 60,
        "Title must be bounded to <= 60 chars, got {}",
        view_data.title.chars().count()
    );
    assert!(
        view_data.title.ends_with('…'),
        "Truncated title must end with ellipsis"
    );
    assert!(
        view_data.description.chars().count() <= 100,
        "Description must be bounded to <= 100 chars, got {}",
        view_data.description.chars().count()
    );
    assert!(
        view_data.description.ends_with('…'),
        "Truncated description must end with ellipsis"
    );
}

#[test]
fn test_power_spike_over_cap_sets_danger_flag() {
    use orion_config::i18n::I18n;
    use orion_hud_toast::ToastViewData;

    let i18n = I18n::es();
    let now = Instant::now();

    // Over cap: 285 W of 270 W
    let toast_over = Toast::new(ToastKind::PowerSpike {
        watts: 285.0,
        cap_w: 270.0,
        gpu_name: Some("RTX 3080 Ti".into()),
    });
    let data_over = ToastViewData::from_toast(&toast_over, &i18n, now);
    assert!(
        data_over.is_danger,
        "Power spike over cap must flag is_danger = true"
    );

    // Under cap: 250 W of 270 W
    let toast_under = Toast::new(ToastKind::PowerSpike {
        watts: 250.0,
        cap_w: 270.0,
        gpu_name: Some("RTX 3080 Ti".into()),
    });
    let data_under = ToastViewData::from_toast(&toast_under, &i18n, now);
    assert!(
        !data_under.is_danger,
        "Power spike under cap must have is_danger = false"
    );
}

#[test]
fn toast_layout_budget_fits_worst_case_within_window_height() {
    use orion_hud_toast::{TOAST_HEIGHT, TOAST_WIDTH, ToastLayoutBudget};

    let budget = ToastLayoutBudget::DEFAULT;
    assert_eq!(TOAST_WIDTH, 350.0);
    assert_eq!(budget.title_max_lines, 1);
    assert_eq!(budget.description_max_lines, 2);
    assert_eq!(budget.context_max_lines, 1);
    assert!(
        budget.worst_case_height() <= TOAST_HEIGHT,
        "Worst-case stacked content ({} px) must fit inside TOAST_HEIGHT ({} px) so action buttons never clip (F11-1)",
        budget.worst_case_height(),
        TOAST_HEIGHT
    );
}

#[test]
fn toast_view_data_normalizes_newlines_and_populates_close_tooltip() {
    use orion_config::i18n::I18n;
    use orion_hud_toast::ToastViewData;

    let i18n_es = I18n::es();
    let i18n_en = I18n::en();
    let now = Instant::now();

    let real_message = "invoke_element btn_save in 'toast_manager.rs - orionXn - Visual Studio Code' — Pending human approval: target outside allowlist\nsecond line";
    let toast = Toast::new_at(
        ToastKind::OsApproval {
            token_fingerprint: "fp-sample-a1b2...".into(),
            action_summary: real_message.into(),
            process: "Invocar elemento: btn_save\nen VS Code".into(),
            ttl: Duration::from_secs(60),
        },
        now,
    );

    let view_es = ToastViewData::from_toast(&toast, &i18n_es, now);
    let view_en = ToastViewData::from_toast(&toast, &i18n_en, now);

    assert!(
        !view_es.title.contains('\n') && !view_es.title.contains('\r'),
        "Single-line title must not contain newlines"
    );
    assert!(
        !view_es.context_line.contains('\n') && !view_es.context_line.contains('\r'),
        "Single-line context pill must not contain newlines"
    );
    assert_eq!(view_es.close_tooltip, i18n_es.toast_close_tooltip());
    assert_eq!(view_en.close_tooltip, i18n_en.toast_close_tooltip());
    assert!(!view_es.close_tooltip.is_empty());
}

#[test]
fn toast_accent_fg_satisfies_wcag_aa_for_both_violet_and_danger() {
    use orion_hud_toast::toast_accent_colors;
    use orion_theme::brand::BrandTokens;

    let brand = BrandTokens::default();
    let (violet_bg, violet_fg) = toast_accent_colors(&brand, false);
    let violet_ratio = violet_fg.contrast_ratio(&violet_bg);
    assert!(
        violet_fg.satisfies_wcag_aa(&violet_bg),
        "Violet chip/button contrast must be >= 4.5:1, got {violet_ratio:.2}:1"
    );

    let (danger_bg, danger_fg) = toast_accent_colors(&brand, true);
    let danger_ratio = danger_fg.contrast_ratio(&danger_bg);
    assert!(
        danger_fg.satisfies_wcag_aa(&danger_bg),
        "Danger chip/button contrast must be >= 4.5:1 (F11-6), got {danger_ratio:.2}:1"
    );
}

#[test]
fn dispatch_guarded_toast_action_enforces_shared_arm_gate_and_rearm() {
    use orion_hud_toast::{ToastAction, dispatch_guarded_toast_action};
    use std::cell::Cell;

    let t0 = Instant::now();
    let gate = Cell::new(ArmGate::default_at(t0));
    let toast = Toast::new_at(
        ToastKind::OsApproval {
            token_fingerprint: "fp-gate".into(),
            action_summary: "Click Save".into(),
            process: "notepad.exe".into(),
            ttl: Duration::from_secs(60),
        },
        t0,
    );
    let mut fired = Vec::new();

    // Before 600 ms -> blocked (kills M6)
    let early = dispatch_guarded_toast_action(
        &gate,
        t0 + Duration::from_millis(599),
        &toast,
        ToastAction::Approve,
        |id, act| fired.push((id, act)),
    );
    assert!(!early);
    assert!(fired.is_empty());

    // At 600 ms -> allowed
    let armed = dispatch_guarded_toast_action(
        &gate,
        t0 + Duration::from_millis(600),
        &toast,
        ToastAction::Approve,
        |id, act| fired.push((id, act)),
    );
    assert!(armed);
    assert_eq!(fired, vec![(toast.id, ToastAction::Approve)]);

    // After slot move rearm -> blocked again
    let t_move = t0 + Duration::from_secs(2);
    gate.set(ArmGate::default_at(t_move));
    let after_move = dispatch_guarded_toast_action(
        &gate,
        t_move + Duration::from_millis(100),
        &toast,
        ToastAction::Approve,
        |id, act| fired.push((id, act)),
    );
    assert!(!after_move);
    assert_eq!(fired.len(), 1);
}

#[test]
fn push_preserves_expired_approval_events_for_next_tick() {
    let t0 = Instant::now();
    let mut queue = ToastQueue::new_at(t0);

    let approval = Toast::new_at(
        ToastKind::OsApproval {
            token_fingerprint: "fp-r11-5...".into(),
            action_summary: "Click Save".into(),
            process: "notepad.exe".into(),
            ttl: Duration::from_secs(10),
        },
        t0,
    );
    let approval_id = approval.id;
    assert!(queue.push(approval, t0));

    // At t0 + 15s, pushing another toast internally expires the approval.
    // R11-5: That Expired(Deny) event MUST NOT be dropped.
    let t15 = t0 + Duration::from_secs(15);
    let spike = Toast::new_at(
        ToastKind::PowerSpike {
            watts: 285.0,
            cap_w: 270.0,
            gpu_name: None,
        },
        t15,
    );
    assert!(queue.push(spike, t15));

    let events = queue.tick_at(t15);
    assert!(
        events.iter().any(|e| matches!(
            e,
            ToastEvent::Expired {
                id,
                decision: Some(Decision::Deny)
            } if *id == approval_id
        )),
        "Approval expired during push() must still surface as Expired(Deny) on tick_at (R11-5)"
    );
}

#[test]
fn clamp_visible_moves_overflow_back_to_waiting_in_fifo_order() {
    let t0 = Instant::now();
    let mut queue = ToastQueue::new_at(t0);

    let t1 = Toast::new_at(
        ToastKind::Info {
            title: "1".into(),
            body: "b1".into(),
        },
        t0,
    );
    let t2 = Toast::new_at(
        ToastKind::Info {
            title: "2".into(),
            body: "b2".into(),
        },
        t0,
    );
    let t3 = Toast::new_at(
        ToastKind::Info {
            title: "3".into(),
            body: "b3".into(),
        },
        t0,
    );
    let t4 = Toast::new_at(
        ToastKind::Info {
            title: "4".into(),
            body: "b4".into(),
        },
        t0,
    );
    let (id1, id2, id3, id4) = (t1.id, t2.id, t3.id, t4.id);

    assert!(queue.push(t1, t0));
    assert!(queue.push(t2, t0));
    assert!(queue.push(t3, t0));
    assert!(queue.push(t4, t0));
    assert_eq!(queue.visible().len(), 3);
    assert_eq!(queue.waiting_count(), 1);

    // R11-6: Small screen only fits 2 slots
    queue.clamp_visible_to(2);
    assert_eq!(
        queue.visible().iter().map(|t| t.id).collect::<Vec<_>>(),
        vec![id1, id2]
    );
    assert_eq!(
        queue.waiting().iter().map(|t| t.id).collect::<Vec<_>>(),
        vec![id3, id4]
    );
}

#[test]
fn toast_button_specs_and_resolve_dispatch_cover_all_kinds_and_gate() {
    use orion_config::i18n::I18n;
    use orion_hud_toast::{
        ToastAction, ToastButtonSpecs, ToastViewData, resolve_toast_action_dispatch,
    };
    use std::cell::Cell;

    let i18n_es = I18n::es();
    let i18n_en = I18n::en();
    let t0 = Instant::now();

    let approval = Toast::new_at(
        ToastKind::OsApproval {
            token_fingerprint: "fp-m6...".into(),
            action_summary: "Click Save".into(),
            process: "notepad.exe".into(),
            ttl: Duration::from_secs(60),
        },
        t0,
    );
    let approval_view = ToastViewData::from_toast(&approval, &i18n_es, t0);
    let approval_btns = ToastButtonSpecs::from_toast_and_view(&approval, &approval_view);
    assert_eq!(approval_btns.close.action, ToastAction::Dismiss);
    assert_eq!(
        approval_btns.close.tooltip.as_deref(),
        Some(i18n_es.toast_close_tooltip())
    );
    assert_eq!(
        approval_btns.secondary.as_ref().map(|b| b.action),
        Some(ToastAction::Deny)
    );
    assert_eq!(
        approval_btns.secondary.as_ref().map(|b| b.label.as_str()),
        Some(i18n_es.toast_action_deny())
    );
    assert_eq!(approval_btns.primary.action, ToastAction::Approve);
    assert_eq!(approval_btns.primary.label, i18n_es.toast_action_approve());

    let spike = Toast::new_at(
        ToastKind::PowerSpike {
            watts: 285.0,
            cap_w: 270.0,
            gpu_name: None,
        },
        t0,
    );
    let spike_view = ToastViewData::from_toast(&spike, &i18n_en, t0);
    let spike_btns = ToastButtonSpecs::from_toast_and_view(&spike, &spike_view);
    assert_eq!(spike_btns.close.action, ToastAction::Dismiss);
    assert_eq!(
        spike_btns.close.tooltip.as_deref(),
        Some(i18n_en.toast_close_tooltip())
    );
    assert_eq!(
        spike_btns.secondary.as_ref().map(|b| b.action),
        Some(ToastAction::Dismiss)
    );
    assert_eq!(spike_btns.primary.action, ToastAction::ViewInHud);

    let info = Toast::new_at(
        ToastKind::Info {
            title: "Info".into(),
            body: "Body".into(),
        },
        t0,
    );
    let info_view = ToastViewData::from_toast(&info, &i18n_es, t0);
    let info_btns = ToastButtonSpecs::from_toast_and_view(&info, &info_view);
    assert!(info_btns.secondary.is_none());
    assert_eq!(info_btns.primary.action, ToastAction::Dismiss);

    // Gate enforcement through resolve_toast_action_dispatch
    let gate = Cell::new(ArmGate::default_at(t0));
    let mut fired = Vec::new();
    assert!(!resolve_toast_action_dispatch(
        &approval_btns.primary,
        &gate,
        t0 + Duration::from_millis(599),
        &approval,
        |id, act| fired.push((id, act)),
    ));
    assert!(fired.is_empty());

    assert!(resolve_toast_action_dispatch(
        &approval_btns.primary,
        &gate,
        t0 + Duration::from_millis(600),
        &approval,
        |id, act| fired.push((id, act)),
    ));
    assert!(resolve_toast_action_dispatch(
        &approval_btns.close,
        &gate,
        t0 + Duration::from_millis(600),
        &approval,
        |id, act| fired.push((id, act)),
    ));
    assert_eq!(
        fired,
        vec![
            (approval.id, ToastAction::Approve),
            (approval.id, ToastAction::Dismiss),
        ]
    );
}

#[test]
fn toast_renders_light_palette_tokens() {
    use orion_hud_toast::{resolve_toast_palette, toast_accent_colors};
    use orion_theme::brand_tokens_light;

    let light_brand = brand_tokens_light();

    for is_danger in [false, true] {
        let palette = resolve_toast_palette(&light_brand, is_danger);
        let (accent_bg, accent_fg) = toast_accent_colors(&light_brand, is_danger);
        assert_eq!(palette.accent_bg, accent_bg);
        assert_eq!(palette.accent_fg, accent_fg);

        // Zero dark surface patches on any toast container in Light mode
        for (surf_name, surf_color) in [
            ("cell_bg", palette.cell_bg),
            ("topbar_bg", palette.topbar_bg),
            ("context_bg", palette.context_bg),
            ("actions_bg", palette.actions_bg),
            ("track_bg", palette.track_bg),
            ("line_border", palette.line_border),
        ] {
            let lum = surf_color.relative_luminance();
            assert!(
                lum > 0.60,
                "Light toast surface '{surf_name}' ({surf_color}) has dark luminance {lum:.3}"
            );
        }

        // WCAG AA text contrast on light toast surfaces and accent chips/buttons
        assert!(palette.fg.satisfies_wcag_aa(&palette.cell_bg));
        assert!(palette.fg.satisfies_wcag_aa(&palette.topbar_bg));
        assert!(palette.muted.satisfies_wcag_aa(&palette.cell_bg));
        assert!(palette.muted.satisfies_wcag_aa(&palette.context_bg));
        assert!(palette.accent_fg.satisfies_wcag_aa(&palette.accent_bg));
    }
}

#[cfg(feature = "gpui")]
mod gpui_tests {
    use super::*;
    use orion_config::i18n::I18n;
    use orion_hud_toast::{
        ToastAction, ToastActionCallback, ToastCloseTooltip, ToastViewData, render_toast,
    };
    use orion_theme::brand::BrandTokens;
    use std::cell::Cell;
    use std::rc::Rc;

    #[test]
    fn gpui_render_toast_builds_all_kinds_and_close_tooltip_struct() {
        let now = Instant::now();
        let brand = BrandTokens::default();
        let gate = Rc::new(Cell::new(ArmGate::default_at(now)));
        let cb: ToastActionCallback = Rc::new(|_id, _act, _w, _cx| {});

        for i18n in [I18n::es(), I18n::en()] {
            let toasts = [
                Toast::new_at(
                    ToastKind::OsApproval {
                        token_fingerprint: "fp-gpui...".into(),
                        action_summary: "Click Save".into(),
                        process: "notepad.exe".into(),
                        ttl: Duration::from_secs(60),
                    },
                    now,
                ),
                Toast::new_at(
                    ToastKind::PowerSpike {
                        watts: 285.0,
                        cap_w: 270.0,
                        gpu_name: Some("RTX 3080 Ti".into()),
                    },
                    now,
                ),
                Toast::new_at(
                    ToastKind::Info {
                        title: "Info".into(),
                        body: "Body".into(),
                    },
                    now,
                ),
            ];

            for toast in &toasts {
                let view_data = ToastViewData::from_toast(toast, &i18n, now);
                let tooltip = ToastCloseTooltip {
                    text: view_data.close_tooltip.clone(),
                    brand,
                };
                assert_eq!(tooltip.text, i18n.toast_close_tooltip());

                let _with_cb = render_toast(toast, &i18n, &brand, &gate, now, Some(&cb));
                let _without_cb = render_toast(toast, &i18n, &brand, &gate, now, None);
            }
        }
        let _keep_action_type = ToastAction::Approve;
    }

    #[test]
    fn s23b_toast_root_is_borderless_with_10px_radius_and_overflow_hidden_in_dark_and_light() {
        use gpui::{AbsoluteLength, Overflow, Styled, px};
        use orion_hud_toast::{TOAST_HEIGHT, ToastLayoutBudget, resolve_toast_palette};
        use orion_theme::{ThemeMode, brand_tokens_for_mode};

        let budget = ToastLayoutBudget::DEFAULT;
        assert_eq!(budget.border_total, 0.0);
        assert!(budget.worst_case_height() <= TOAST_HEIGHT);
        assert_eq!(TOAST_HEIGHT, 220.0);

        let now = Instant::now();
        let i18n = I18n::es();
        let gate = Rc::new(Cell::new(ArmGate::default_at(now)));
        let cb: ToastActionCallback = Rc::new(|_id, _act, _w, _cx| {});

        let toasts = [
            Toast::new_at(
                ToastKind::OsApproval {
                    token_fingerprint: "fp-s23b...".into(),
                    action_summary: "Click Save".into(),
                    process: "notepad.exe".into(),
                    ttl: Duration::from_secs(60),
                },
                now,
            ),
            Toast::new_at(
                ToastKind::PowerSpike {
                    watts: 285.0,
                    cap_w: 270.0,
                    gpu_name: Some("RTX 3080 Ti".into()),
                },
                now,
            ),
            Toast::new_at(
                ToastKind::Info {
                    title: "OrionXn sigue en segundo plano".into(),
                    body: "Voz y alertas activas.".into(),
                },
                now,
            ),
        ];

        for mode in [ThemeMode::Dark, ThemeMode::Light] {
            let brand = brand_tokens_for_mode(mode);
            for is_danger in [false, true] {
                let palette = resolve_toast_palette(&brand, is_danger);
                assert!(palette.fg.satisfies_wcag_aa(&palette.cell_bg));
                assert!(palette.fg.satisfies_wcag_aa(&palette.topbar_bg));
                assert!(palette.muted.satisfies_wcag_aa(&palette.cell_bg));
                assert!(palette.accent_fg.satisfies_wcag_aa(&palette.accent_bg));
            }

            for toast in &toasts {
                let mut root = render_toast(toast, &i18n, &brand, &gate, now, Some(&cb));
                let style = root.style();

                // S23b: No outer frame border (clean floating card without violet frame)
                assert!(
                    style.border_widths.top.is_none()
                        && style.border_widths.right.is_none()
                        && style.border_widths.bottom.is_none()
                        && style.border_widths.left.is_none(),
                    "Toast root must not set outer border_widths in {mode:?}: {:?}",
                    style.border_widths
                );
                assert!(
                    style.border_color.is_none(),
                    "Toast root must not set outer border_color in {mode:?}"
                );

                // S23b: 10 px rounded corners + overflow_hidden
                let expected_radius = Some(AbsoluteLength::Pixels(px(10.0)));
                assert_eq!(style.corner_radii.top_left, expected_radius);
                assert_eq!(style.corner_radii.top_right, expected_radius);
                assert_eq!(style.corner_radii.bottom_right, expected_radius);
                assert_eq!(style.corner_radii.bottom_left, expected_radius);
                assert_eq!(style.overflow.x, Some(Overflow::Hidden));
                assert_eq!(style.overflow.y, Some(Overflow::Hidden));
            }
        }
    }

    #[test]
    fn s23d_toast_topbar_and_actions_round_outer_corners_to_10px() {
        use gpui::{AbsoluteLength, Styled, px};
        use orion_hud_toast::view::{toast_actions_container, toast_topbar_container};
        use orion_hud_toast::{ToastLayoutBudget, resolve_toast_palette};
        use orion_theme::{ThemeMode, brand_tokens_for_mode};

        let budget = ToastLayoutBudget::DEFAULT;
        let expected_radius = Some(AbsoluteLength::Pixels(px(10.0)));

        for mode in [ThemeMode::Dark, ThemeMode::Light] {
            let brand = brand_tokens_for_mode(mode);
            let palette = resolve_toast_palette(&brand, false);

            let mut topbar = toast_topbar_container(&budget, &palette);
            let topbar_radii = &topbar.style().corner_radii;
            assert_eq!(
                topbar_radii.top_left, expected_radius,
                "topbar top_left must be 10px in {mode:?}"
            );
            assert_eq!(
                topbar_radii.top_right, expected_radius,
                "topbar top_right must be 10px in {mode:?}"
            );
            assert!(topbar_radii.bottom_left.is_none());
            assert!(topbar_radii.bottom_right.is_none());

            let mut actions = toast_actions_container(&budget, &palette);
            let actions_radii = &actions.style().corner_radii;
            assert!(actions_radii.top_left.is_none());
            assert!(actions_radii.top_right.is_none());
            assert_eq!(
                actions_radii.bottom_left, expected_radius,
                "actions bottom_left must be 10px in {mode:?}"
            );
            assert_eq!(
                actions_radii.bottom_right, expected_radius,
                "actions bottom_right must be 10px in {mode:?}"
            );
        }
    }
}
