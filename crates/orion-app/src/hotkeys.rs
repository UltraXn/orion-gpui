//! Pure mapping of single-key HUD shortcuts (QA-4 Q4-14).
//!
//! - Any modifier (Ctrl, Alt, Shift, Win, Fn) disables the shortcut: Ctrl+C stays "copy".
//! - Auto-repeat (`is_held`) is ignored, so holding M or I does not toggle 30 times/s.
//! - Tab is left to keyboard navigation (drawer is `D`).
//! - Space is push-to-talk only in PTT mode; releasing Space always frees an active PTT.

use gpui::Modifiers;
use orion_protocol::voice::ListeningMode;

/// Action triggered by a HUD shortcut.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum HotkeyAction {
    PttPress,
    ToggleMute,
    SetMode(ListeningMode),
    Interrupt,
    DenyPendingApproval,
    ToggleDrawer,
    ToggleLocale,
    ToggleSettings,
    QuitApp,
}

/// Maps a key-down (gpui `keystroke.key`, any case) to a HUD action with explicit PTT binding,
/// routing `Esc` to `DenyPendingApproval` when an OS approval card is visible (Nero decision #2).
///
/// Supports `Ctrl+,` and `s` for [`HotkeyAction::ToggleSettings`], and `Ctrl+Q` for [`HotkeyAction::QuitApp`].
/// `Enter` / `Return` NEVER approves an OS action.
pub fn map_key_down_full(
    key: &str,
    modifiers: &Modifiers,
    is_held: bool,
    mode: ListeningMode,
    has_pending_approval: bool,
    ptt_key: &str,
) -> Option<HotkeyAction> {
    if is_held {
        return None;
    }
    if modifiers.control
        && !modifiers.alt
        && !modifiers.shift
        && !modifiers.platform
        && !modifiers.function
    {
        if key == "," {
            return Some(HotkeyAction::ToggleSettings);
        }
        if key.eq_ignore_ascii_case("q") {
            return Some(HotkeyAction::QuitApp);
        }
    }
    if modifiers.modified() {
        return None;
    }
    let trimmed_ptt = ptt_key.trim();
    if mode == ListeningMode::PushToTalk
        && !trimmed_ptt.is_empty()
        && key.eq_ignore_ascii_case(trimmed_ptt)
    {
        return Some(HotkeyAction::PttPress);
    }
    match key.to_ascii_lowercase().as_str() {
        "m" => Some(HotkeyAction::ToggleMute),
        "c" => Some(HotkeyAction::SetMode(ListeningMode::Continuous)),
        "p" => Some(HotkeyAction::SetMode(ListeningMode::PushToTalk)),
        "escape" if has_pending_approval => Some(HotkeyAction::DenyPendingApproval),
        "i" | "escape" => Some(HotkeyAction::Interrupt),
        "d" => Some(HotkeyAction::ToggleDrawer),
        "l" => Some(HotkeyAction::ToggleLocale),
        "s" => Some(HotkeyAction::ToggleSettings),
        _ => None,
    }
}

/// Maps a key-down (gpui `keystroke.key`, any case) to a HUD action, routing `Esc`
/// to `DenyPendingApproval` when an OS approval card is visible (Nero decision #2).
///
/// `Enter` / `Return` NEVER approves an OS action.
pub fn map_key_down_with_approval(
    key: &str,
    modifiers: &Modifiers,
    is_held: bool,
    mode: ListeningMode,
    has_pending_approval: bool,
) -> Option<HotkeyAction> {
    map_key_down_full(key, modifiers, is_held, mode, has_pending_approval, "space")
}

/// Maps a key-down (gpui `keystroke.key`, any case) to a HUD action when no approval is visible.
pub fn map_key_down(
    key: &str,
    modifiers: &Modifiers,
    is_held: bool,
    mode: ListeningMode,
) -> Option<HotkeyAction> {
    map_key_down_with_approval(key, modifiers, is_held, mode, false)
}

/// Whether a key-up must release push-to-talk for the configured `ptt_key`.
pub fn releases_ptt_on_key_up_for(key: &str, ptt_active: bool, ptt_key: &str) -> bool {
    let trimmed = ptt_key.trim();
    ptt_active && !trimmed.is_empty() && key.eq_ignore_ascii_case(trimmed)
}

/// Whether a key-up must release push-to-talk: Space releases an active PTT whatever the
/// current mode is (the mode may have changed while Space was held).
pub fn releases_ptt_on_key_up(key: &str, ptt_active: bool) -> bool {
    releases_ptt_on_key_up_for(key, ptt_active, "space")
}
