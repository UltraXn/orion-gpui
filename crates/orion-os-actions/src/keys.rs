//! Single key vocabulary shared by the safety policy and the Win32 backend.
//!
//! Every alias (`LWin`, `RWin`, `Menu`, `LCtrl`, `Esc`...) is folded into one canonical
//! name. The policy evaluates chords as *sets* of canonical names, and the backend derives
//! its virtual keys from the very same parse, so what the policy approves is exactly what
//! `SendInput` presses. Unknown or non-ASCII names are rejected (fail-closed).

use std::collections::BTreeSet;

/// Maximum number of keys accepted in one chord.
pub const MAX_CHORD_KEYS: usize = 6;
/// Maximum length of a single key name.
pub const MAX_KEY_NAME_LEN: usize = 16;

/// Which physical key of a left/right pair should be pressed.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum KeySide {
    Neutral,
    Left,
    Right,
}

/// A key name resolved to its canonical form.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub struct ParsedKey {
    pub canonical: &'static str,
    pub side: KeySide,
}

/// A chord: the *set* of canonical keys pressed together (order and repeats are irrelevant).
pub type Chord = BTreeSet<&'static str>;

const ALNUM: [&str; 36] = [
    "A", "B", "C", "D", "E", "F", "G", "H", "I", "J", "K", "L", "M", "N", "O", "P", "Q", "R", "S",
    "T", "U", "V", "W", "X", "Y", "Z", "0", "1", "2", "3", "4", "5", "6", "7", "8", "9",
];
const FKEYS: [&str; 12] = [
    "F1", "F2", "F3", "F4", "F5", "F6", "F7", "F8", "F9", "F10", "F11", "F12",
];
const NAMED: [&str; 23] = [
    "CTRL",
    "ALT",
    "SHIFT",
    "WIN",
    "ENTER",
    "TAB",
    "ESCAPE",
    "SPACE",
    "BACKSPACE",
    "DELETE",
    "INSERT",
    "HOME",
    "END",
    "PAGEUP",
    "PAGEDOWN",
    "UP",
    "DOWN",
    "LEFT",
    "RIGHT",
    "CAPSLOCK",
    "PAUSE",
    "PRINTSCREEN",
    "MENUKEY",
];

/// Every canonical key name (the complete vocabulary of the policy and the backend).
pub fn canonical_keys() -> impl Iterator<Item = &'static str> {
    NAMED
        .iter()
        .chain(FKEYS.iter())
        .chain(ALNUM.iter())
        .copied()
}

/// Parses one raw key name. Returns `None` for unknown, empty, too long or non-ASCII names.
pub fn parse_key(raw: &str) -> Option<ParsedKey> {
    let trimmed = raw.trim();
    if trimmed.is_empty() || trimmed.len() > MAX_KEY_NAME_LEN || !trimmed.is_ascii() {
        return None;
    }
    let upper = trimmed.to_ascii_uppercase();
    let (canonical, side) = match upper.as_str() {
        "CTRL" | "CONTROL" => ("CTRL", KeySide::Neutral),
        "LCTRL" | "LCONTROL" => ("CTRL", KeySide::Left),
        "RCTRL" | "RCONTROL" => ("CTRL", KeySide::Right),
        "ALT" | "MENU" | "OPTION" => ("ALT", KeySide::Neutral),
        "LALT" | "LMENU" => ("ALT", KeySide::Left),
        "RALT" | "RMENU" | "ALTGR" => ("ALT", KeySide::Right),
        "SHIFT" => ("SHIFT", KeySide::Neutral),
        "LSHIFT" => ("SHIFT", KeySide::Left),
        "RSHIFT" => ("SHIFT", KeySide::Right),
        "WIN" | "WINDOWS" | "SUPER" | "META" | "CMD" | "COMMAND" => ("WIN", KeySide::Neutral),
        "LWIN" => ("WIN", KeySide::Left),
        "RWIN" => ("WIN", KeySide::Right),
        "APPS" | "CONTEXTMENU" | "MENUKEY" => ("MENUKEY", KeySide::Neutral),
        "ENTER" | "RETURN" => ("ENTER", KeySide::Neutral),
        "TAB" => ("TAB", KeySide::Neutral),
        "ESC" | "ESCAPE" => ("ESCAPE", KeySide::Neutral),
        "SPACE" => ("SPACE", KeySide::Neutral),
        "BACKSPACE" | "BACK" => ("BACKSPACE", KeySide::Neutral),
        "DELETE" | "DEL" => ("DELETE", KeySide::Neutral),
        "INSERT" | "INS" => ("INSERT", KeySide::Neutral),
        "HOME" => ("HOME", KeySide::Neutral),
        "END" => ("END", KeySide::Neutral),
        "PAGEUP" | "PGUP" | "PRIOR" => ("PAGEUP", KeySide::Neutral),
        "PAGEDOWN" | "PGDN" | "NEXT" => ("PAGEDOWN", KeySide::Neutral),
        "UP" => ("UP", KeySide::Neutral),
        "DOWN" => ("DOWN", KeySide::Neutral),
        "LEFT" => ("LEFT", KeySide::Neutral),
        "RIGHT" => ("RIGHT", KeySide::Neutral),
        "CAPSLOCK" | "CAPS" | "CAPITAL" => ("CAPSLOCK", KeySide::Neutral),
        "PAUSE" | "BREAK" => ("PAUSE", KeySide::Neutral),
        "PRINTSCREEN" | "PRTSC" | "PRTSCN" | "SNAPSHOT" => ("PRINTSCREEN", KeySide::Neutral),
        other => {
            let found = FKEYS
                .iter()
                .chain(ALNUM.iter())
                .find(|k| **k == other)
                .copied()?;
            (found, KeySide::Neutral)
        }
    };
    Some(ParsedKey { canonical, side })
}

/// Canonical name of a raw key (`None` if unknown).
pub fn canonical_key(raw: &str) -> Option<&'static str> {
    parse_key(raw).map(|p| p.canonical)
}

/// Parses the keys of a hotkey request into a deduplicated chord.
/// Empty/whitespace entries are ignored; any unknown key fails the whole chord.
pub fn parse_chord(keys: &[String]) -> Result<Chord, String> {
    if keys.len() > MAX_CHORD_KEYS {
        return Err(format!(
            "Hotkey has {} keys; at most {MAX_CHORD_KEYS} are allowed",
            keys.len()
        ));
    }
    let mut chord = Chord::new();
    for k in keys {
        if k.trim().is_empty() {
            continue;
        }
        let parsed = parse_key(k).ok_or_else(|| format!("Unknown or unsupported key '{k}'"))?;
        chord.insert(parsed.canonical);
    }
    if chord.is_empty() {
        return Err("Empty or whitespace-only hotkey keys are not permitted".to_string());
    }
    Ok(chord)
}

/// Parses a `"Ctrl+Shift+Esc"` style specification (used to build allow/deny lists).
pub fn parse_chord_spec(spec: &str) -> Option<Chord> {
    let parts: Vec<String> = spec.split('+').map(str::to_string).collect();
    if parts.iter().any(|p| p.trim().is_empty()) {
        return None;
    }
    parse_chord(&parts).ok()
}

/// Human readable form of a chord (`ALT+F4`).
pub fn chord_to_string(chord: &Chord) -> String {
    chord.iter().copied().collect::<Vec<_>>().join("+")
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn aliases_fold_to_one_canonical_name() {
        for (raw, canon) in [
            ("LWin", "WIN"),
            ("rwin", "WIN"),
            ("Super", "WIN"),
            ("Menu", "ALT"),
            ("RAlt", "ALT"),
            ("LCtrl", "CTRL"),
            ("control", "CTRL"),
            ("RShift", "SHIFT"),
            ("Esc", "ESCAPE"),
            ("Del", "DELETE"),
            ("Return", "ENTER"),
            ("f4", "F4"),
            (" r ", "R"),
        ] {
            assert_eq!(canonical_key(raw), Some(canon), "{raw}");
        }
    }

    #[test]
    fn unknown_non_ascii_and_numeric_codes_are_rejected() {
        for raw in ["Foo", "ñ", "🚀", "wın", "0x5B", "91", "Win+R", ""] {
            assert_eq!(canonical_key(raw), None, "{raw:?}");
        }
    }

    #[test]
    fn chord_is_a_deduplicated_set() {
        let a = parse_chord(&["Win".into(), "Win".into(), "r".into()]).unwrap();
        let b = parse_chord(&["R".into(), "LWin".into()]).unwrap();
        assert_eq!(a, b);
        assert_eq!(chord_to_string(&a), "R+WIN");
        assert!(parse_chord(&vec!["A".to_string(); 7]).is_err());
        assert!(parse_chord(&["  ".into()]).is_err());
        assert!(parse_chord(&["Ctrl".into(), "Foo".into()]).is_err());
    }

    #[test]
    fn every_canonical_name_parses_to_itself() {
        for k in canonical_keys() {
            assert_eq!(canonical_key(k), Some(k));
        }
    }
}
