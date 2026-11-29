use chrono::Duration;
use orion_os_actions::keys::{MAX_CHORD_KEYS, MAX_KEY_NAME_LEN, canonical_keys};
use orion_os_actions::policy::{DEFAULT_ALLOWED_WRITE_PROCESSES, PASSWORD_MANAGER_PROCESSES};
use orion_os_actions::{
    ActionError, ActionSafetyPolicy, ConfirmationManager, ElementTarget, OsAction, PolicyDecision,
    ResolvedTarget, WindowIdentity, WindowTarget, canonical_key, parse_chord, parse_chord_spec,
    token_fingerprint,
};
use proptest::prelude::*;

fn valid_key_strategy() -> impl Strategy<Value = &'static str> {
    let all: Vec<&'static str> = canonical_keys().collect();
    prop::sample::select(all)
}

fn password_manager_strategy() -> impl Strategy<Value = &'static str> {
    prop::sample::select(PASSWORD_MANAGER_PROCESSES)
}

fn obfuscated_proc_name(
    base: &str,
    upper: bool,
    path_style: u8,
    lead_ws: &str,
    trail_ws: &str,
) -> String {
    let cased = if upper {
        base.to_ascii_uppercase()
    } else {
        base.to_string()
    };
    let with_path = match path_style % 3 {
        0 => cased,
        1 => format!("C:\\Program Files\\Vault\\{cased}"),
        _ => format!("/usr/local/bin/{cased}"),
    };
    format!("{lead_ws}{with_path}{trail_ws}")
}

proptest! {
    #[test]
    fn prop_keys_arbitrary_utf8_never_panics_and_rejects_invalid(
        raw in ".*",
    ) {
        let parsed = canonical_key(&raw);
        let trimmed = raw.trim();
        if !trimmed.is_ascii() || trimmed.len() > MAX_KEY_NAME_LEN || trimmed.is_empty() {
            prop_assert_eq!(parsed, None);
        }
        if let Some(canon) = parsed {
            // Idempotence: canonical_key(canon) == Some(canon)
            prop_assert_eq!(canonical_key(canon), Some(canon));
        }
        let _ = parse_chord(std::slice::from_ref(&raw));
        let _ = parse_chord_spec(&raw);
    }

    #[test]
    fn prop_canonical_keys_are_idempotent(key in valid_key_strategy()) {
        prop_assert_eq!(canonical_key(key), Some(key));
    }

    #[test]
    fn prop_parse_chord_permutation_and_dedup_invariance(
        base_keys in prop::collection::vec(valid_key_strategy(), 1..=MAX_CHORD_KEYS),
        shuffle_seed in any::<u64>(),
    ) {
        let mut a: Vec<String> = base_keys.iter().map(|s| (*s).to_string()).collect();
        let mut b: Vec<String> = a.clone();
        // Deterministic rotation/reversal permutation
        let n = b.len();
        let rot = (shuffle_seed as usize) % n;
        b.rotate_left(rot);
        if shuffle_seed % 2 == 1 {
            b.reverse();
        }
        let chord_a = parse_chord(&a).unwrap();
        let chord_b = parse_chord(&b).unwrap();
        prop_assert_eq!(&chord_a, &chord_b);

        // Duplicating an existing key within MAX_CHORD_KEYS keeps the chord identical.
        if a.len() < MAX_CHORD_KEYS {
            a.push(a[0].clone());
            let chord_dup = parse_chord(&a).unwrap();
            prop_assert_eq!(chord_dup, chord_a);
        }
    }

    #[test]
    fn prop_parse_chord_rejects_empty_and_overlong(
        extra in 1usize..=8,
        ws in prop::collection::vec("[ \t\n]{0,4}", 0..=MAX_CHORD_KEYS),
    ) {
        prop_assert!(parse_chord(&ws).is_err());

        let overlong: Vec<String> = std::iter::repeat_n("A".to_string(), MAX_CHORD_KEYS + extra).collect();
        prop_assert!(parse_chord(&overlong).is_err());
    }

    #[test]
    fn prop_password_managers_fail_closed_under_obfuscations(
        pm in password_manager_strategy(),
        upper in any::<bool>(),
        path_style in 0u8..3,
        lead_ws in "[ \t]{0,3}",
        trail_ws in "[ \t]{0,3}",
    ) {
        let policy = ActionSafetyPolicy::with_dry_run(false).without_rate_limit();
        prop_assert!(DEFAULT_ALLOWED_WRITE_PROCESSES.is_empty());
        prop_assert!(policy.allowed_write_processes.is_empty());

        let obfuscated = obfuscated_proc_name(pm, upper, path_style, &lead_ws, &trail_ws);
        let resolved = ResolvedTarget {
            window: Some(WindowIdentity {
                hwnd: 0xDEAD,
                title: "Vault".into(),
                class_name: "Window".into(),
                process_id: 4242,
                process_name: obfuscated,
            }),
            owner_windows: Vec::new(),
            element_is_password: Some(false),
            probe_error: None,
        };

        let write_actions = [
            OsAction::InvokeElement {
                target: ElementTarget::Name("Copy".into()),
                window: Some(WindowTarget::Title("Vault".into())),
            },
            OsAction::SetElementValue {
                target: ElementTarget::Name("Search".into()),
                value: "test".into(),
                is_password: false,
                window: Some(WindowTarget::Title("Vault".into())),
            },
            OsAction::SendHotkey {
                keys: vec!["Ctrl".into(), "C".into()],
            },
        ];

        for action in &write_actions {
            let decision = policy.evaluate(action, &resolved, None).unwrap();
            prop_assert!(
                matches!(decision, PolicyDecision::Blocked { .. }),
                "expected Blocked for obfuscated password manager '{pm}', got {decision:?}"
            );
        }

        let read_decision = policy.evaluate_read("os_inspect_ui_tree", &resolved).unwrap();
        prop_assert!(
            matches!(read_decision, PolicyDecision::Blocked { .. }),
            "expected read Blocked for obfuscated password manager '{pm}', got {read_decision:?}"
        );
    }

    #[test]
    fn prop_confirmation_manager_single_use_and_fingerprint_redaction(
        reason in "[A-Za-z0-9 ]{1,32}",
        elem in "[A-Za-z0-9_]{1,16}",
    ) {
        let mgr = ConfirmationManager::new();
        let action = OsAction::FocusWindow {
            target: WindowTarget::Title(elem.clone()),
        };
        let other_action = OsAction::FocusWindow {
            target: WindowTarget::Title(format!("{elem}_other")),
        };

        let token = mgr.issue_token(&action, reason.clone(), Duration::seconds(60)).unwrap();
        let fp = token_fingerprint(&token);
        prop_assert!(!fp.contains(&token), "fingerprint leaked full token: {fp}");
        prop_assert!(fp.len() < token.len());

        // Cannot consume before approval
        let pre_approve = mgr.validate_and_consume(&token, &action);
        let is_invalid_pre = matches!(
            pre_approve,
            Err(ActionError::InvalidConfirmationToken { .. })
        );
        prop_assert!(is_invalid_pre);

        mgr.approve(&token).unwrap();
        // First consumption succeeds
        prop_assert!(mgr.validate_and_consume(&token, &action).is_ok());
        // Replay is rejected
        let replay = mgr.validate_and_consume(&token, &action);
        let is_invalid_replay = matches!(
            replay,
            Err(ActionError::InvalidConfirmationToken { .. })
        );
        prop_assert!(is_invalid_replay);

        // Wrong action burns token
        let token2 = mgr.issue_token(&action, reason, Duration::seconds(60)).unwrap();
        mgr.approve(&token2).unwrap();
        prop_assert!(mgr.validate_and_consume(&token2, &other_action).is_err());
        prop_assert!(mgr.validate_and_consume(&token2, &action).is_err());
    }
}
