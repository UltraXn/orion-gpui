//! Exhaustive test suite for Orion HUD Tools & OS Console crate.

use orion_config::i18n::I18n;
use orion_protocol::os::{OsActionRequest, UiElementNode, UiRect, WindowInfo};
use orion_protocol::tools::{ToolEventEntry, ToolExecutionStatus};
use orion_protocol::voice::TranscriptEntry;
use orion_state::{HudSnapshot, PendingOsAction};
use orion_theme::OrionTheme;
use serde_json::json;

use crate::console::ToolsAndOsConsole;
use crate::format::{
    format_timestamp_tabular, format_timestamp_tabular_precise, format_ui_rect, status_color,
    status_label, status_symbol,
};
use crate::os_drawer::flatten_ui_tree;
use crate::redaction::{
    REDACTED_PLACEHOLDER, is_sensitive_key, redact_sensitive_json, redact_sensitive_value,
};
use crate::tools_feed::{
    ToolFeedConfig, render_tool_entry_card, render_tool_entry_card_interactive, render_tool_feed,
    render_tool_feed_interactive, tool_card_texts, tool_entry_key,
};
use crate::transcript::{TranscriptConfig, render_transcript_bubble, render_transcript_feed};
use crate::truncation::{
    DEFAULT_ELLIPSIS, format_tool_args_pretty, format_tool_result_pretty, truncate_chars,
    truncate_ring_items, truncate_tool_args_preview, truncate_tool_result_preview,
};

#[test]
fn test_utf8_truncation_edge_cases() {
    assert_eq!(truncate_chars("", 5, DEFAULT_ELLIPSIS), "");
    assert_eq!(truncate_chars("abc", 5, DEFAULT_ELLIPSIS), "abc");
    assert_eq!(truncate_chars("hello world", 5, DEFAULT_ELLIPSIS), "hello…");

    // Multibyte emojis and accents
    let mixed = "Árbol 🌲 con 🍎 manzanas";
    assert_eq!(truncate_chars(mixed, 7, DEFAULT_ELLIPSIS), "Árbol 🌲…");
}

#[test]
fn test_edge_cases_emoji_and_multibyte() {
    // 4-byte emojis and regional indicators
    let emojis = "🛰️🚀🪐✨🎮";
    assert_eq!(truncate_chars(emojis, 3, "…"), "🛰️🚀…");

    // Zero-width joiner sequences (e.g. family or technologist emoji)
    let zwj_family = "👨‍👩‍👧‍👦 Orion";
    let truncated_zwj = truncate_chars(zwj_family, 4, "…");
    assert!(truncated_zwj.ends_with('…'));

    // Accented Spanish and special characters
    let es_text = "¡Atención! Configuración de red: éxito del 100% en cañón.";
    assert_eq!(truncate_chars(es_text, 10, "…"), "¡Atención!…");
}

#[test]
fn test_edge_cases_cjk() {
    // Japanese (Hiragana + Katakana + Kanji)
    let ja = "オリオンAIデスクトップクライアント";
    assert_eq!(truncate_chars(ja, 4, "…"), "オリオン…");

    // Chinese (Simplified and Traditional)
    let zh = "猎户座人工智能操作系统桌面客户端";
    assert_eq!(truncate_chars(zh, 3, "…"), "猎户座…");

    // Korean (Hangul)
    let ko = "오리온 인공지능 데스크톱 클라이언트";
    assert_eq!(truncate_chars(ko, 3, "…"), "오리온…");

    // Mixed CJK with ASCII and full-width punctuation
    let mixed_cjk = "Orion（オリオン）— 2026年最新バージョン";
    let truncated_mixed = truncate_chars(mixed_cjk, 12, "…");
    assert_eq!(truncated_mixed, "Orion（オリオン）—…");
}

#[test]
fn test_edge_cases_empty_strings() {
    assert_eq!(truncate_chars("", 0, "…"), "");
    assert_eq!(truncate_chars("", 10, "…"), "");
    assert_eq!(truncate_chars("a", 0, "…"), "…");
    assert_eq!(truncate_chars("a", 1, "…"), "a");

    let empty_json = json!("");
    assert_eq!(truncate_tool_args_preview(&empty_json, 10), "");
    assert_eq!(truncate_tool_result_preview(Some(&empty_json), 10), "");
}

#[test]
fn test_edge_cases_huge_json() {
    // Huge JSON with 500 fields and long values
    let mut huge_map = serde_json::Map::new();
    for i in 0..500 {
        huge_map.insert(
            format!("field_{i:04}"),
            serde_json::Value::String(
                "very_long_repeated_string_value_for_testing_limits".repeat(5),
            ),
        );
    }
    let huge_val = serde_json::Value::Object(huge_map);

    // Preview must safely truncate without panic or excessive allocation
    let preview = truncate_tool_args_preview(&huge_val, 80);
    assert!(preview.len() <= 90);
    assert!(preview.ends_with(DEFAULT_ELLIPSIS));

    // Pretty format must safely truncate at max_chars
    let pretty = format_tool_args_pretty(&huge_val, 200);
    assert!(pretty.ends_with(DEFAULT_ELLIPSIS));
    assert!(pretty.chars().count() <= 205);
}

#[test]
fn test_edge_cases_nested_sensitive_keys() {
    let complex_payload = json!({
        "status": "active",
        "nested_level_1": {
            "token": "tok_secret_111",
            "safe_metric": {
                "token_count": 4200,
                "prompt_tokens": 120
            },
            "nested_level_2": {
                "passwords": [
                    { "type": "root", "password": "pass_xyz_root" },
                    { "type": "db", "db_password": "pass_xyz_db" }
                ],
                "auth_details": {
                    "API_KEY": "fake-ak-production-9999",
                    "client_secret": "fake-cs-secret-key-333",
                    "access_token": "fake-bearer-jwt-token-val"
                }
            }
        }
    });

    let redacted = redact_sensitive_json(&complex_payload);

    // Verify non-sensitive metrics are strictly preserved
    assert_eq!(
        redacted["nested_level_1"]["safe_metric"]["token_count"],
        4200
    );
    assert_eq!(
        redacted["nested_level_1"]["safe_metric"]["prompt_tokens"],
        120
    );

    // Verify all sensitive keys are replaced with [REDACTED]
    assert_eq!(redacted["nested_level_1"]["token"], REDACTED_PLACEHOLDER);
    assert_eq!(
        redacted["nested_level_1"]["nested_level_2"]["passwords"][0]["password"],
        REDACTED_PLACEHOLDER
    );
    assert_eq!(
        redacted["nested_level_1"]["nested_level_2"]["passwords"][1]["db_password"],
        REDACTED_PLACEHOLDER
    );
    assert_eq!(
        redacted["nested_level_1"]["nested_level_2"]["auth_details"]["API_KEY"],
        REDACTED_PLACEHOLDER
    );
    assert_eq!(
        redacted["nested_level_1"]["nested_level_2"]["auth_details"]["client_secret"],
        REDACTED_PLACEHOLDER
    );
    assert_eq!(
        redacted["nested_level_1"]["nested_level_2"]["auth_details"]["access_token"],
        REDACTED_PLACEHOLDER
    );

    // Verify args preview redacts them
    let preview = truncate_tool_args_preview(&complex_payload, 500);
    assert!(!preview.contains("tok_secret_111"));
    assert!(!preview.contains("pass_xyz_root"));
    assert!(!preview.contains("fake-ak-production-9999"));
    assert!(preview.contains(REDACTED_PLACEHOLDER));
}

#[test]
fn test_is_sensitive_key_heuristics() {
    assert!(is_sensitive_key("token"));
    assert!(is_sensitive_key("TOKEN"));
    assert!(is_sensitive_key("auth_token"));
    assert!(is_sensitive_key("bearer_token"));
    assert!(is_sensitive_key("api-key"));
    assert!(is_sensitive_key("API_KEY"));
    assert!(is_sensitive_key("client_secret"));
    assert!(is_sensitive_key("db_password"));
    assert!(is_sensitive_key("private_key"));
    assert!(is_sensitive_key("credentials"));

    // Metric and counter fields must NOT be sensitive
    assert!(!is_sensitive_key("token_count"));
    assert!(!is_sensitive_key("tokens_used"));
    assert!(!is_sensitive_key("max_tokens"));
    assert!(!is_sensitive_key("total_tokens"));
    assert!(!is_sensitive_key("username"));
    assert!(!is_sensitive_key("window_title"));
}

#[test]
fn test_tool_previews_formatting() {
    // Empty object
    assert_eq!(truncate_tool_args_preview(&json!({}), 30), "{}");
    // Null
    assert_eq!(truncate_tool_args_preview(&json!(null), 30), "{}");
    // Normal JSON
    let val = json!({ "key": "very long text that should be truncated cleanly" });
    let truncated = truncate_tool_args_preview(&val, 15);
    assert!(truncated.ends_with(DEFAULT_ELLIPSIS));

    // Results
    assert_eq!(truncate_tool_result_preview(None, 30), "null");
    assert_eq!(truncate_tool_result_preview(Some(&json!([])), 30), "[]");
    assert_eq!(
        truncate_tool_result_preview(Some(&json!("Simple string result")), 10),
        "Simple str…"
    );
}

#[test]
fn test_format_tool_args_and_result_pretty() {
    let args = json!({
        "tool": "os_exec",
        "api_key": "secret_key_123",
        "args": ["calc.exe"]
    });
    let formatted_args = format_tool_args_pretty(&args, 1000);
    assert!(formatted_args.contains(REDACTED_PLACEHOLDER));
    assert!(!formatted_args.contains("secret_key_123"));

    let result = json!({
        "status": "ok",
        "pid": 4567
    });
    let formatted_res = format_tool_result_pretty(Some(&result), 500);
    assert!(formatted_res.contains("\"status\": \"ok\""));
    assert!(formatted_res.contains("\"pid\": 4567"));
}

#[test]
fn test_ring_truncation_limits() {
    let list = vec!["a", "b", "c", "d", "e"];
    assert_eq!(truncate_ring_items(&list, 2), vec!["d", "e"]);
    assert_eq!(truncate_ring_items(&list, 5), list);
    assert_eq!(truncate_ring_items(&list, 10), list);
    let empty: Vec<i32> = vec![];
    assert_eq!(truncate_ring_items(&empty, 5), empty);
}

#[test]
fn test_timestamp_tabular_formatting() {
    assert_eq!(format_timestamp_tabular(0.0), "--:--:--");
    // 01:02:03 = 3600 + 120 + 3 = 3723
    assert_eq!(format_timestamp_tabular(3723.0), "01:02:03");
    assert_eq!(format_timestamp_tabular_precise(3723.890), "01:02:03.890");
}

#[test]
fn test_format_ui_rect_cases() {
    assert_eq!(format_ui_rect(None), "[-,-,-×-]");
    let rect = UiRect::new(100.2, 200.7, 1920.0, 1080.0);
    assert_eq!(format_ui_rect(Some(&rect)), "[100, 201, 1920×1080]");
}

#[test]
fn test_status_badges_all_variants() {
    let theme = OrionTheme::new();
    let i18n_es = I18n::es();
    let i18n_en = I18n::en();

    let statuses = [
        ToolExecutionStatus::Success,
        ToolExecutionStatus::Blocked,
        ToolExecutionStatus::Failed,
        ToolExecutionStatus::Running,
        ToolExecutionStatus::Pending,
    ];

    for s in &statuses {
        let _color = status_color(s, &theme);
        let sym = status_symbol(s);
        assert!(!sym.is_empty());

        let label_es = status_label(s, &i18n_es);
        let label_en = status_label(s, &i18n_en);
        assert!(!label_es.is_empty());
        assert!(!label_en.is_empty());
    }
}

#[test]
fn test_flatten_ui_tree_deep_structure() {
    let mut root = UiElementNode::new("root", "Root Window", "Window");
    let mut child = UiElementNode::new("pane", "Content Pane", "Pane");
    let leaf = UiElementNode::new("btn", "Submit", "Button");
    child.children.push(leaf);
    root.children.push(child);

    let flat = flatten_ui_tree(&root, 10, 100);
    assert_eq!(flat.len(), 3);
    assert_eq!(flat[0].depth, 0);
    assert_eq!(flat[0].name, "Root Window");
    assert_eq!(flat[1].depth, 1);
    assert_eq!(flat[1].name, "Content Pane");
    assert_eq!(flat[2].depth, 2);
    assert_eq!(flat[2].name, "Submit");
}

#[test]
fn test_flatten_ui_tree_bounds_enforcement() {
    let mut root = UiElementNode::new("r", "Root", "Window");
    for i in 0..20 {
        root.children.push(UiElementNode::new(
            format!("c_{i}"),
            format!("Child {i}"),
            "Button",
        ));
    }

    let flat_limited = flatten_ui_tree(&root, 5, 5);
    assert_eq!(flat_limited.len(), 5);
}

#[test]
fn test_tools_and_os_console_snapshot_sync() {
    let i18n = I18n::es();
    let theme = OrionTheme::new();
    let mut console = ToolsAndOsConsole::new(i18n, theme);

    let mut snapshot = HudSnapshot::default();
    snapshot.tool_entries.push(
        ToolEventEntry::new("os_list_windows", json!({}), 100.0)
            .with_result(json!(["Window 1"]), ToolExecutionStatus::Success),
    );
    snapshot.transcript_entries.push(TranscriptEntry {
        id: "tr_1".to_string(),
        speaker: "Orion".to_string(),
        text: "Sistemas operativos listados.".to_string(),
        timestamp: 101.0,
    });
    snapshot.uia.top_level_windows.push(WindowInfo {
        hwnd: 5555,
        title: "Test Window".to_string(),
        process_id: 111,
        class_name: "TestClass".to_string(),
        is_foreground: true,
        rect: Some(UiRect::new(0.0, 0.0, 800.0, 600.0)),
    });
    snapshot.pending_actions.push(PendingOsAction::new(
        "tok_123",
        OsActionRequest::ListWindows,
        "List all top-level windows",
        102.0,
    ));

    console.update_from_snapshot(&snapshot, None);

    assert_eq!(console.tool_entries.len(), 1);
    assert_eq!(console.transcript_entries.len(), 1);
    assert_eq!(console.active_windows.len(), 1);
    assert_eq!(console.pending_actions.len(), 1);

    // Test approve action
    console.approve_action("tok_123", None);
    assert!(console.pending_actions.is_empty());

    // Test clear tool logs
    console.clear_tool_logs(None);
    assert!(console.tool_entries.is_empty());
}

#[test]
fn test_interactive_expand_and_auto_scroll() {
    let i18n = I18n::es();
    let theme = OrionTheme::new();
    let mut console = ToolsAndOsConsole::new(i18n, theme);

    let entry1 = ToolEventEntry::new("tool_alpha", json!({ "key": "val1" }), 100.0);
    let entry2 = ToolEventEntry::new("tool_beta", json!({ "key": "val2" }), 101.0);
    console.tool_entries.push(entry1);
    console.tool_entries.push(entry2);

    assert!(!console.is_tool_entry_expanded(0));
    assert!(!console.is_tool_entry_expanded(1));

    // Toggle expansion
    console.toggle_tool_entry_expanded(0, None);
    assert!(console.is_tool_entry_expanded(0));
    assert!(!console.is_tool_entry_expanded(1));

    // Expand all
    console.expand_all_tool_entries(None);
    assert!(console.is_tool_entry_expanded(0));
    assert!(console.is_tool_entry_expanded(1));

    // Collapse all
    console.collapse_all_tool_entries(None);
    assert!(!console.is_tool_entry_expanded(0));
    assert!(!console.is_tool_entry_expanded(1));

    // Auto-scroll toggle and pausing
    assert!(console.is_auto_scroll_enabled());
    console.set_auto_scroll(false, None); // User scrolls up -> paused
    assert!(!console.is_auto_scroll_enabled());
    console.set_auto_scroll(true, None); // User resumes or toggles back
    assert!(console.is_auto_scroll_enabled());
}

#[test]
fn test_render_all_components_smoke() {
    let i18n = I18n::es();
    let theme = OrionTheme::new();
    let config = ToolFeedConfig::default();
    let trans_config = TranscriptConfig::default();

    let entry = ToolEventEntry::new(
        "voice_tool_call",
        json!({ "token": "secret_abc", "action": "navigate" }),
        200.0,
    )
    .with_result(json!({ "ok": true }), ToolExecutionStatus::Success);

    let _card_collapsed = render_tool_entry_card(&entry, &config, &i18n, &theme);
    let _card_interactive =
        render_tool_entry_card_interactive(&entry, 0, true, &config, &i18n, &theme);

    let _feed_simple = render_tool_feed(std::slice::from_ref(&entry), &config, &i18n, &theme);
    let mut exp = std::collections::HashSet::new();
    exp.insert(tool_entry_key(&entry, 0));
    // Q4-23: check the derived (rendered) texts, not only the absence of a panic.
    let collapsed = tool_card_texts(&entry, false, &config, &i18n);
    let expanded = tool_card_texts(&entry, true, &config, &i18n);
    for text in [&collapsed.args, &expanded.args] {
        assert!(!text.contains("secret_abc"), "{text}");
        assert!(text.contains(REDACTED_PLACEHOLDER));
        assert!(text.contains("navigate"));
    }
    let _feed_interactive =
        render_tool_feed_interactive(&[entry], Some(&exp), &config, &i18n, &theme);

    let raw_val = serde_json::Value::String(r#"{"token":"top_secret"}"#.to_string());
    let redacted = redact_sensitive_value(&raw_val);
    assert!(!redacted.to_string().contains("top_secret"));

    let trans_entry = TranscriptEntry {
        id: "tr_sample".to_string(),
        speaker: "Orion".to_string(),
        text: "Mensaje de prueba".to_string(),
        timestamp: 201.0,
    };
    let _bubble = render_transcript_bubble(&trans_entry, &i18n, &theme);
    let _feed = render_transcript_feed(&[trans_entry], &trans_config, &i18n, &theme);
}

#[test]
fn expired_card_cannot_approve_and_arm_gate_blocks_early_approve() {
    use crate::approval_card::resolve_approval_click;

    // Expired: Approve blocked, Deny still allowed
    assert_eq!(resolve_approval_click(true, true, true), None);
    assert_eq!(resolve_approval_click(true, false, true), None);
    assert_eq!(resolve_approval_click(true, true, false), Some(false));
    assert_eq!(resolve_approval_click(true, false, false), Some(false));

    // Unarmed (< 600 ms): Approve blocked, Deny allowed
    assert_eq!(resolve_approval_click(false, false, true), None);
    assert_eq!(resolve_approval_click(false, false, false), Some(false));

    // Armed & fresh: both Approve and Deny allowed
    assert_eq!(resolve_approval_click(false, true, true), Some(true));
    assert_eq!(resolve_approval_click(false, true, false), Some(false));
}

#[test]
fn approval_target_line_omits_invented_fields() {
    use crate::approval_card::approval_target_line;
    use orion_protocol::os::OsActionRequest;

    assert_eq!(
        approval_target_line(&OsActionRequest::FocusWindow {
            title: Some("Sin título: Bloc de notas".into()),
            hwnd: Some(1234),
        }),
        Some("Sin título: Bloc de notas".to_string())
    );
    assert_eq!(
        approval_target_line(&OsActionRequest::InvokeElement {
            automation_id_or_name: "btn_save".into(),
            window: Some("VSCode".into()),
        }),
        Some("VSCode".to_string())
    );
    // Actions without window title must return None (never invent process/PID)
    assert_eq!(
        approval_target_line(&OsActionRequest::SendHotkey {
            keys: vec!["Ctrl".into(), "V".into()],
        }),
        None
    );
    assert_eq!(
        approval_target_line(&OsActionRequest::FocusWindow {
            title: Some("   ".into()),
            hwnd: None,
        }),
        None
    );
}

#[test]
fn approval_card_never_shows_token() {
    use crate::approval_card::ApprovalCardModel;
    use orion_protocol::os::OsActionRequest;
    use orion_state::PendingOsAction;

    let fake_confirm_id = "fake_confirm_id_99999";
    let pending = PendingOsAction::new(
        fake_confirm_id,
        OsActionRequest::SendHotkey {
            keys: vec!["Ctrl".into(), "V".into()],
        },
        format!("Run with token={fake_confirm_id}"),
        100.0,
    );
    let model = ApprovalCardModel::from_pending(&pending, 1, 2, 118.0, &I18n::es());
    let dbg = format!("{model:?}");
    assert!(!dbg.contains(fake_confirm_id));
    assert!(!model.title.contains(fake_confirm_id));
    assert!(!model.reason.contains(fake_confirm_id));
    assert!(model.title.contains(REDACTED_PLACEHOLDER));
    assert_eq!(model.counter_text, "1 de 2");
    assert_eq!(model.ttl_secs_text, "42 s");
}

#[test]
fn r1_high1_os_drawer_never_attaches_legacy_approval_handlers() {
    use std::rc::Rc;

    let i18n = I18n::es();
    let theme = OrionTheme::new();
    let pending = PendingOsAction::new(
        "tok_legacy_1",
        OsActionRequest::ListWindows,
        "List windows",
        100.0,
    );
    let on_decision: crate::os_drawer::OsDecisionHandler = Rc::new(|_, _, _, _| {});
    let _drawer = crate::os_drawer::render_os_drawer_with_handlers(
        &[],
        None,
        &[pending],
        &i18n,
        &theme,
        Some(&on_decision),
        None,
    );
    assert_eq!(
        Rc::strong_count(&on_decision),
        1,
        "os_drawer must not attach legacy Approve/Deny click handlers"
    );
}

#[test]
fn r1_high2_console_arms_only_visible_front_and_rearms_on_promotion_and_reopen() {
    use std::time::{Duration, Instant};

    let mut console = ToolsAndOsConsole::new(I18n::es(), OrionTheme::new());
    let t0 = Instant::now();
    let snap = HudSnapshot {
        pending_actions: vec![
            PendingOsAction::new("tok_1", OsActionRequest::ListWindows, "First", 100.0),
            PendingOsAction::new("tok_2", OsActionRequest::ListWindows, "Second", 100.0),
        ],
        ..Default::default()
    };

    // 1. Only front card ("tok_1") is armed at t0.
    console.update_from_snapshot_at(&snap, t0, None);
    let (tok1, gate1) = console
        .visible_approval_arm_gate()
        .expect("front approval must have arm gate");
    assert_eq!(tok1, "tok_1");
    assert!(!gate1.is_armed_at(t0 + Duration::from_millis(599)));
    assert!(gate1.is_armed_at(t0 + Duration::from_millis(600)));

    // Steady-state poll with the same front token must NOT reset tok_1's gate.
    let t_poll = t0 + Duration::from_millis(700);
    console.update_from_snapshot_at(&snap, t_poll, None);
    let (_, gate1_after_poll) = console.visible_approval_arm_gate().unwrap();
    assert!(gate1_after_poll.is_armed_at(t_poll));

    // 2. Resolving tok_1 promotes tok_2 to front with a fresh 600 ms gate starting at t_decide.
    let t_decide = t0 + Duration::from_millis(800);
    let decision = console.decide_action_at("tok_1", true, t_decide, None);
    assert!(decision.is_some());
    let (tok2, gate2) = console
        .visible_approval_arm_gate()
        .expect("promoted tok_2 must have a fresh arm gate");
    assert_eq!(tok2, "tok_2");
    assert!(!gate2.is_armed_at(t_decide));
    assert!(!gate2.is_armed_at(t_decide + Duration::from_millis(599)));
    assert!(gate2.is_armed_at(t_decide + Duration::from_millis(600)));

    // 3. Reopening the drawer rearms the visible card even if it was already armed.
    let t_reopen = t_decide + Duration::from_millis(900);
    assert!(
        console
            .visible_approval_arm_gate()
            .unwrap()
            .1
            .is_armed_at(t_reopen)
    );
    console.rearm_visible_approval_at(t_reopen);
    let (tok_rearmed, gate_rearmed) = console.visible_approval_arm_gate().unwrap();
    assert_eq!(tok_rearmed, "tok_2");
    assert!(!gate_rearmed.is_armed_at(t_reopen + Duration::from_millis(599)));
    assert!(gate_rearmed.is_armed_at(t_reopen + Duration::from_millis(600)));

    // 4. Snapshot removing front token also promotes next token with a fresh gate.
    let t_snap_promote = t_reopen + Duration::from_millis(700);
    let snap2 = HudSnapshot {
        pending_actions: vec![PendingOsAction::new(
            "tok_3",
            OsActionRequest::ListWindows,
            "Third",
            101.0,
        )],
        ..Default::default()
    };
    console.update_from_snapshot_at(&snap2, t_snap_promote, None);
    let (tok3, gate3) = console.visible_approval_arm_gate().unwrap();
    assert_eq!(tok3, "tok_3");
    assert!(!gate3.is_armed_at(t_snap_promote + Duration::from_millis(599)));
    assert!(gate3.is_armed_at(t_snap_promote + Duration::from_millis(600)));

    // Public rearm_visible_approval() exists and compiles.
    console.rearm_visible_approval();
}

#[test]
fn r1_med6_confirmation_action_desc_redacts_focus_invoke_and_never_invents_hwnd_zero() {
    use crate::os_drawer::confirmation_action_desc;

    let es = I18n::es();
    let focus_secret = OsActionRequest::FocusWindow {
        title: Some("Portal https://x?token=fake_focus_secret_123".into()),
        hwnd: None,
    };
    let desc_secret = confirmation_action_desc(&focus_secret, &es);
    assert!(
        !desc_secret.contains("fake_focus_secret_123"),
        "{desc_secret}"
    );
    assert!(desc_secret.contains(REDACTED_PLACEHOLDER), "{desc_secret}");
    assert!(!desc_secret.contains("hwnd: 0"), "{desc_secret}");

    let focus_zero_hwnd = OsActionRequest::FocusWindow {
        title: Some("Bloc de notas".into()),
        hwnd: Some(0),
    };
    let desc_zero = confirmation_action_desc(&focus_zero_hwnd, &es);
    assert_eq!(desc_zero, "Enfocar ventana: Bloc de notas");

    let focus_empty = OsActionRequest::FocusWindow {
        title: None,
        hwnd: None,
    };
    let desc_empty = confirmation_action_desc(&focus_empty, &es);
    assert!(!desc_empty.contains('?'), "{desc_empty}");
    assert!(!desc_empty.contains("hwnd"), "{desc_empty}");
    assert_eq!(desc_empty, "Enfocar ventana");

    let focus_real = OsActionRequest::FocusWindow {
        title: Some("Editor".into()),
        hwnd: Some(4242),
    };
    assert_eq!(
        confirmation_action_desc(&focus_real, &es),
        "Enfocar ventana: Editor (hwnd: 4242)"
    );

    let invoke_secret = OsActionRequest::InvokeElement {
        automation_id_or_name: "Bearer fake_invoke_bearer_xyz".into(),
        window: Some("App".into()),
    };
    let desc_invoke = confirmation_action_desc(&invoke_secret, &es);
    assert!(
        !desc_invoke.contains("fake_invoke_bearer_xyz"),
        "{desc_invoke}"
    );
    assert!(desc_invoke.contains(REDACTED_PLACEHOLDER), "{desc_invoke}");
}

#[test]
fn r1_med8_timestamp_str_fallback_formats_utc_hm_for_tool_rows() {
    use crate::format::format_entry_time_hm;
    use crate::tools_feed::format_tool_meta_subline;

    assert_eq!(
        format_entry_time_hm(0.0, Some("2026-11-17T04:31:15Z")),
        Some("04:31".to_string())
    );
    assert_eq!(
        format_entry_time_hm(0.0, Some("2026-11-17T01:31:15-03:00")),
        Some("04:31".to_string())
    );
    assert_eq!(
        format_entry_time_hm(0.0, Some("2026-11-17T23:30:00-03:00")),
        Some("02:30".to_string())
    );
    assert_eq!(
        format_entry_time_hm(0.0, Some("2026-11-17T01:15:00+03:00")),
        Some("22:15".to_string())
    );
    assert_eq!(
        format_entry_time_hm(0.0, Some("2026-11-17T14:05:09.123456+00:00")),
        Some("14:05".to_string())
    );
    assert_eq!(format_entry_time_hm(0.0, Some("invalid-ts")), None);

    let mut entry = ToolEventEntry::new("node_status", json!({}), 0.0)
        .with_result(json!({"ok": true}), ToolExecutionStatus::Success);
    entry.timestamp_str = Some("2026-11-17T04:31:15Z".to_string());
    entry.duration_ms = Some(41.0);
    let subline = format_tool_meta_subline(&entry, &I18n::es());
    assert_eq!(subline.as_deref(), Some("04:31 · 41 ms"));

    entry.duration_ms = None;
    assert_eq!(
        format_tool_meta_subline(&entry, &I18n::es()).as_deref(),
        Some("04:31")
    );
}

#[test]
fn r1_low_tools_feed_wires_on_auto_scroll_handler() {
    use crate::tools_feed::{
        AutoScrollToggleHandler, ToolFeedRenderOptions, render_tool_feed_cached,
    };
    use std::rc::Rc;

    let i18n = I18n::es();
    let theme = OrionTheme::new();
    let config = ToolFeedConfig::default();
    let entries = vec![ToolEventEntry::new("os_list_windows", json!({}), 100.0)];
    let handler: AutoScrollToggleHandler = Rc::new(|_, _| {});

    let _feed = render_tool_feed_cached(
        &entries,
        None,
        &config,
        &i18n,
        &theme,
        ToolFeedRenderOptions {
            on_toggle: None,
            on_auto_scroll: Some(&handler),
            scroll: None,
            precomputed_texts: None,
            coding_jobs: None,
            on_abort: None,
        },
    );

    assert_eq!(
        Rc::strong_count(&handler),
        2,
        "render_tool_feed_cached must wire on_auto_scroll into a clickable toggle control"
    );
}

#[test]
fn s15_approval_card_uses_dynamic_pending_ttl_secs_and_console_set_theme() {
    use crate::approval_card::ApprovalCardModel;
    use orion_theme::Color;

    // 1. Dynamic 15.0 s TTL: at +5 s -> 10 s remaining (ratio ~0.6667); at +15 s -> expired.
    let pending_15s = PendingOsAction::new(
        "tok_dyn_15",
        OsActionRequest::ListWindows,
        "Inspect windows",
        100.0,
    )
    .with_ttl_secs(15.0);

    let model_live = ApprovalCardModel::from_pending(&pending_15s, 1, 1, 105.0, &I18n::es());
    assert_eq!(model_live.ttl_secs_text, "10 s");
    assert!(!model_live.expired);
    assert!((model_live.ttl_ratio - (10.0 / 15.0)).abs() < 1e-3);

    let model_exp = ApprovalCardModel::from_pending(&pending_15s, 1, 1, 115.0, &I18n::es());
    assert_eq!(model_exp.ttl_secs_text, "0 s");
    assert!(model_exp.expired);

    // Non-positive or NaN ttl_secs falls back to APPROVAL_TTL_SECS (60.0 s).
    let pending_invalid_ttl = PendingOsAction::new(
        "tok_dyn_fallback",
        OsActionRequest::ListWindows,
        "Inspect windows",
        100.0,
    )
    .with_ttl_secs(0.0);
    let model_fallback =
        ApprovalCardModel::from_pending(&pending_invalid_ttl, 1, 1, 118.0, &I18n::es());
    assert_eq!(model_fallback.ttl_secs_text, "42 s");
    assert!(!model_fallback.expired);

    // 2. ToolsAndOsConsole::set_theme updates theme tokens cleanly.
    let mut console = ToolsAndOsConsole::new(I18n::es(), OrionTheme::new());
    let mut custom_theme = OrionTheme::new();
    custom_theme.brand.cell = Color::from_hex(0xFFFFFF);
    console.set_theme(custom_theme);
    assert_eq!(
        console.theme.cell(),
        Color::from_hex(0xFFFFFF).to_gpui_hsla()
    );
}

// FIX-15 M-4: Spanish secret field names / free text are redacted like their English twins
// in the HUD approval card and the toast (both use `confirmation_action_desc`).
#[test]
fn fix15_m4_spanish_secret_targets_and_text_are_redacted() {
    let i18n = I18n::es();
    for field in [
        "Contraseña",
        "CONTRASEÑA",
        "txtContrasena",
        "Clave de acceso",
        "PIN",
    ] {
        let desc = crate::os_drawer::confirmation_action_desc(
            &OsActionRequest::SetElementValue {
                automation_id_or_name: field.to_string(),
                value: "hunter2-super".to_string(),
            },
            &i18n,
        );
        assert!(
            !desc.contains("hunter2"),
            "{field}: value leaked in {desc:?}"
        );
    }
    for text in [
        "contraseña: hunter2-super",
        "Clave=hunter2-super",
        "CONTRASEÑA = hunter2-super",
    ] {
        let out = crate::redaction::redact_sensitive_text(text);
        assert!(!out.contains("hunter2"), "{text:?} -> {out:?}");
    }
    let json = crate::redaction::redact_sensitive_json(&serde_json::json!({
        "contraseña": "hunter2-super",
        "clave": "hunter2-super",
    }));
    assert!(!json.to_string().contains("hunter2"), "{json}");

    // Decoys stay visible: not every word containing "pin" is a PIN field.
    let decoy = crate::os_drawer::confirmation_action_desc(
        &OsActionRequest::SetElementValue {
            automation_id_or_name: "Shipping notes".to_string(),
            value: "dejar en portería".to_string(),
        },
        &i18n,
    );
    assert!(decoy.contains("portería"), "{decoy:?}");
}

#[test]
fn s25_approval_card_displays_localized_source_badge() {
    use crate::approval_card::ApprovalCardModel;
    use orion_config::i18n::{I18n, Locale};
    use orion_protocol::os::OsActionRequest;
    use orion_state::{ApprovalOrigin, PendingOsAction};

    let i18n_es = I18n::new(Locale::Es);
    let i18n_en = I18n::new(Locale::En);

    // 1. Coding Harness
    let mut pending_harness = PendingOsAction::new(
        "tok-harness",
        OsActionRequest::FocusWindow {
            hwnd: Some(1),
            title: None,
        },
        "Test",
        100.0,
    );
    pending_harness.origin = ApprovalOrigin::RemoteHub {
        source: "coding_harness".into(),
    };
    let card_es = ApprovalCardModel::from_pending(&pending_harness, 1, 1, 100.0, &i18n_es);
    assert_eq!(card_es.source_badge, "HARNESS CÓDIGO");
    let card_en = ApprovalCardModel::from_pending(&pending_harness, 1, 1, 100.0, &i18n_en);
    assert_eq!(card_en.source_badge, "CODING HARNESS");

    // 2. Local OS
    let mut pending_local = PendingOsAction::new(
        "tok-local",
        OsActionRequest::FocusWindow {
            hwnd: Some(1),
            title: None,
        },
        "Test Local",
        100.0,
    );
    pending_local.origin = ApprovalOrigin::LocalOs;
    let card_local_es = ApprovalCardModel::from_pending(&pending_local, 1, 1, 100.0, &i18n_es);
    assert_eq!(card_local_es.source_badge, "SISTEMA LOCAL");
    let card_local_en = ApprovalCardModel::from_pending(&pending_local, 1, 1, 100.0, &i18n_en);
    assert_eq!(card_local_en.source_badge, "LOCAL OS");

    // 3. Discord
    let mut pending_discord = PendingOsAction::new(
        "tok-discord",
        OsActionRequest::FocusWindow {
            hwnd: Some(1),
            title: None,
        },
        "Test Discord",
        100.0,
    );
    pending_discord.origin = ApprovalOrigin::RemoteHub {
        source: "discord".into(),
    };
    let card_discord_es = ApprovalCardModel::from_pending(&pending_discord, 1, 1, 100.0, &i18n_es);
    assert_eq!(card_discord_es.source_badge, "DISCORD");
    let card_discord_en = ApprovalCardModel::from_pending(&pending_discord, 1, 1, 100.0, &i18n_en);
    assert_eq!(card_discord_en.source_badge, "DISCORD");

    // 4. Remote Unknown
    let mut pending_unknown = PendingOsAction::new(
        "tok-unknown",
        OsActionRequest::FocusWindow {
            hwnd: Some(1),
            title: None,
        },
        "Test Unknown",
        100.0,
    );
    pending_unknown.origin = ApprovalOrigin::RemoteHub {
        source: "unknown_proxy".into(),
    };
    let card_unknown_es = ApprovalCardModel::from_pending(&pending_unknown, 1, 1, 100.0, &i18n_es);
    assert_eq!(card_unknown_es.source_badge, "REMOTO");
    let card_unknown_en = ApprovalCardModel::from_pending(&pending_unknown, 1, 1, 100.0, &i18n_en);
    assert_eq!(card_unknown_en.source_badge, "REMOTE");
}

#[test]
fn s25_render_coding_jobs_strip_elements_and_i18n() {
    use crate::tools_feed::render_coding_jobs_strip;
    use orion_config::i18n::{I18n, Locale};
    use orion_protocol::CodingJobSummary;
    use orion_theme::OrionTheme;

    let i18n_es = I18n::new(Locale::Es);
    let i18n_en = I18n::new(Locale::En);
    let theme = OrionTheme::new();

    let jobs = vec![
        CodingJobSummary {
            job_id: "job-active-1".to_string(),
            goal: "Add unit tests".to_string(),
            backend: "claude-3-7-sonnet".to_string(),
            status: "running".to_string(),
            branch_name: Some("feat/hud-strip".to_string()),
            iterations_used: 3,
            updated_at: "2026-11-19T05:00:00Z".to_string(),
        },
        CodingJobSummary {
            job_id: "job-done-2".to_string(),
            goal: "Clean up dead code".to_string(),
            backend: "gemini-2.5-flash".to_string(),
            status: "succeeded".to_string(),
            branch_name: None,
            iterations_used: 1,
            updated_at: "2026-11-19T04:55:00Z".to_string(),
        },
    ];

    let _strip_es = render_coding_jobs_strip(&jobs, &i18n_es, &theme, None);
    let _strip_en = render_coding_jobs_strip(&jobs, &i18n_en, &theme, None);
}

#[test]
fn s25_tools_console_syncs_coding_jobs_from_snapshot() {
    use crate::console::ToolsAndOsConsole;
    use orion_config::i18n::I18n;
    use orion_protocol::CodingJobSummary;
    use orion_state::HudSnapshot;
    use orion_theme::OrionTheme;

    let i18n = I18n::es();
    let theme = OrionTheme::new();
    let mut console = ToolsAndOsConsole::new(i18n, theme);

    let snapshot = HudSnapshot {
        coding_jobs: vec![CodingJobSummary {
            job_id: "job-sync-1".to_string(),
            goal: "Refactor bridge".to_string(),
            backend: "gemini".to_string(),
            status: "queued".to_string(),
            branch_name: Some("fix/bridge".to_string()),
            iterations_used: 0,
            updated_at: "2026-11-19T05:00:00Z".to_string(),
        }],
        ..Default::default()
    };

    console.update_from_snapshot(&snapshot, None);
    assert_eq!(console.coding_jobs.len(), 1);
    assert_eq!(console.coding_jobs[0].job_id, "job-sync-1");
    assert_eq!(console.coding_jobs[0].backend, "gemini");
    assert_eq!(console.coding_jobs[0].status, "queued");
    assert_eq!(
        console.coding_jobs[0].branch_name.as_deref(),
        Some("fix/bridge")
    );
}

#[test]
fn s25_coding_jobs_strip_abort_handler_can_be_invoked() {
    use crate::tools_feed::{CodingJobAbortHandler, render_coding_jobs_strip};
    use orion_config::i18n::I18n;
    use orion_protocol::CodingJobSummary;
    use orion_theme::OrionTheme;
    use std::cell::RefCell;
    use std::rc::Rc;

    let i18n = I18n::es();
    let theme = OrionTheme::new();
    let aborted_job = Rc::new(RefCell::new(None));
    let aborted_clone = Rc::clone(&aborted_job);

    let on_abort: CodingJobAbortHandler = Rc::new(move |job_id, _window, _app| {
        *aborted_clone.borrow_mut() = Some(job_id.to_string());
    });

    let jobs = vec![CodingJobSummary {
        job_id: "job-queued-1".to_string(),
        goal: "Fix bug".to_string(),
        backend: "gemini".to_string(),
        status: "queued".to_string(),
        branch_name: Some("fix/bug".to_string()),
        iterations_used: 0,
        updated_at: "2026-11-19T05:00:00Z".to_string(),
    }];

    let _strip = render_coding_jobs_strip(&jobs, &i18n, &theme, Some(&on_abort));
    // Test handler execution directly
    let handler = on_abort.clone();
    let mut win = std::mem::MaybeUninit::<gpui::Window>::uninit();
    let mut app = std::mem::MaybeUninit::<gpui::App>::uninit();
    handler("job-queued-1", unsafe { win.assume_init_mut() }, unsafe {
        app.assume_init_mut()
    });
    assert_eq!(*aborted_job.borrow(), Some("job-queued-1".to_string()));
}
