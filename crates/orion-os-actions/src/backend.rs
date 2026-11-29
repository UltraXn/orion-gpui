use crate::error::ActionError;
use crate::types::{ElementTarget, MouseButton, WindowTarget};
use orion_os_uia::WindowIdentity;
use std::collections::{HashMap, HashSet};
use std::sync::{Mutex, MutexGuard};

fn lock<T>(m: &Mutex<T>) -> MutexGuard<'_, T> {
    match m.lock() {
        Ok(g) => g,
        Err(p) => p.into_inner(),
    }
}

fn unsupported(what: &str) -> ActionError {
    ActionError::BackendError {
        message: format!("{what} is not supported by this backend"),
    }
}

/// Trait abstracting OS desktop manipulation backends.
///
/// Besides the actions, a backend must answer the *security probes* the executor runs
/// before the policy: which window is really affected and whether the element is an
/// `IsPassword` field. Defaults of the probes are fail-closed.
pub trait OsActionBackend: Send + Sync {
    /// Restore and bring target window to the foreground.
    fn focus_window(&self, target: &WindowTarget) -> Result<String, ActionError>;

    /// Invoke a UI Automation element via InvokePattern (zero mouse guessing).
    fn invoke_element(
        &self,
        target: &ElementTarget,
        window: Option<&WindowTarget>,
    ) -> Result<String, ActionError>;

    /// Toggle a UI Automation element via TogglePattern (checkbox, switch).
    fn toggle_element(
        &self,
        target: &ElementTarget,
        window: Option<&WindowTarget>,
    ) -> Result<String, ActionError> {
        self.invoke_element(target, window)
    }

    /// Set element value via ValuePattern.
    fn set_element_value(
        &self,
        target: &ElementTarget,
        value: &str,
        window: Option<&WindowTarget>,
    ) -> Result<String, ActionError>;

    /// Send hotkey chord via SendInput.
    fn send_hotkey(&self, keys: &[String]) -> Result<String, ActionError>;

    /// Type text into desktop or targeted window via SendInput.
    fn type_text(
        &self,
        _text: &str,
        _window: Option<&WindowTarget>,
    ) -> Result<String, ActionError> {
        Err(unsupported("type_text"))
    }

    /// Click coordinate on the screen as a fallback last resort.
    fn click_coordinates(
        &self,
        _x: f64,
        _y: f64,
        _button: MouseButton,
        _window: Option<&WindowTarget>,
    ) -> Result<String, ActionError> {
        Err(unsupported("click_coordinates"))
    }

    /// Resolve the real top-level window: `Some(target)` → that window,
    /// `None` → the current foreground window (`Ok(None)` if there is none).
    fn resolve_window(
        &self,
        _target: Option<&WindowTarget>,
    ) -> Result<Option<WindowIdentity>, ActionError> {
        Err(unsupported("resolve_window"))
    }

    /// `IsPassword` of the element inside `window`. Default: `true` (fail-closed).
    fn element_is_password(
        &self,
        _target: &ElementTarget,
        _window: &WindowTarget,
    ) -> Result<bool, ActionError> {
        Ok(true)
    }

    /// `IsPassword` of the element with keyboard focus. Default: `true` (fail-closed).
    fn focused_element_is_password(&self) -> Result<bool, ActionError> {
        Ok(true)
    }

    /// Top-level window under a screen point.
    fn window_at_point(&self, _x: f64, _y: f64) -> Result<Option<WindowIdentity>, ActionError> {
        Err(unsupported("window_at_point"))
    }

    /// `IsPassword` of the element under a screen point. Default: `true` (fail-closed).
    fn element_at_point_is_password(&self, _x: f64, _y: f64) -> Result<bool, ActionError> {
        Ok(true)
    }

    /// Resolve owner windows along the `GW_OWNER` chain for a top-level window.
    fn window_owners(&self, _hwnd: u64) -> Result<Vec<WindowIdentity>, ActionError> {
        Ok(Vec::new())
    }
}

pub type MockInvokeRecord = (ElementTarget, Option<WindowTarget>);
pub type MockSetValueRecord = (ElementTarget, String, Option<WindowTarget>);
pub type MockTypeTextRecord = (String, Option<WindowTarget>);
pub type MockClickRecord = (f64, f64, MouseButton, Option<WindowTarget>);

/// In-memory mock backend recording all attempted actions for safe unit testing.
#[derive(Debug, Default)]
pub struct MockOsActionBackend {
    pub focus_calls: Mutex<Vec<WindowTarget>>,
    pub invoke_calls: Mutex<Vec<MockInvokeRecord>>,
    pub toggle_calls: Mutex<Vec<MockInvokeRecord>>,
    pub set_value_calls: Mutex<Vec<MockSetValueRecord>>,
    pub send_hotkey_calls: Mutex<Vec<Vec<String>>>,
    pub type_text_calls: Mutex<Vec<MockTypeTextRecord>>,
    pub click_calls: Mutex<Vec<MockClickRecord>>,
    /// Simulated identities for specific window targets.
    pub simulated_windows: Mutex<HashMap<WindowTarget, WindowIdentity>>,
    /// Simulated child -> root HWND ancestor mapping (for E-1 testing).
    pub child_to_root: Mutex<HashMap<isize, isize>>,
    /// Simulated owned_hwnd -> owner WindowIdentity mapping (for N3-3 GW_OWNER testing).
    pub window_owners_map: Mutex<HashMap<u64, WindowIdentity>>,
    /// Simulated foreground window (target of keyboard input).
    pub foreground_window: Mutex<Option<WindowIdentity>>,
    /// Elements whose UIA `IsPassword` is true.
    pub password_elements: Mutex<HashSet<ElementTarget>>,
    pub focused_is_password: Mutex<bool>,
    pub point_window: Mutex<Option<WindowIdentity>>,
    pub point_is_password: Mutex<bool>,
    /// When set, every security probe fails with this message.
    pub fail_probes: Mutex<Option<String>>,
    pub fail_focus: Mutex<bool>,
    pub fail_invoke: Mutex<bool>,
    pub fail_toggle: Mutex<bool>,
    pub fail_set_value: Mutex<bool>,
    pub fail_send_hotkey: Mutex<bool>,
    pub fail_type_text: Mutex<bool>,
    pub fail_click: Mutex<bool>,
}

impl MockOsActionBackend {
    pub fn new() -> Self {
        Self::default()
    }

    /// Simulate the title of the window behind `target`.
    pub fn set_simulated_window_title(&self, target: WindowTarget, title: impl Into<String>) {
        let identity = WindowIdentity {
            title: title.into(),
            ..WindowIdentity::default()
        };
        lock(&self.simulated_windows).insert(target, identity);
    }

    /// Simulate the full identity (title, class, process) of the window behind `target`.
    pub fn set_simulated_window(&self, target: WindowTarget, identity: WindowIdentity) {
        lock(&self.simulated_windows).insert(target, identity);
    }

    /// Simulate `GetAncestor(child, GA_ROOT) == root` for E-1 mock tests.
    pub fn set_window_ancestor(&self, child: isize, root: isize) {
        lock(&self.child_to_root).insert(child, root);
    }

    /// Simulate `GetWindow(owned_hwnd, GW_OWNER) == owner` for N3-3 mock tests.
    pub fn set_window_owner(&self, owned_hwnd: u64, owner: WindowIdentity) {
        lock(&self.window_owners_map).insert(owned_hwnd, owner);
    }

    pub fn set_foreground_window(&self, identity: Option<WindowIdentity>) {
        *lock(&self.foreground_window) = identity;
    }

    /// Mark an element as an `IsPassword` field (what UIA would report).
    pub fn set_password_element(&self, target: ElementTarget) {
        lock(&self.password_elements).insert(target);
    }

    pub fn set_focused_is_password(&self, is_password: bool) {
        *lock(&self.focused_is_password) = is_password;
    }

    pub fn set_point_target(&self, window: Option<WindowIdentity>, is_password: bool) {
        *lock(&self.point_window) = window;
        *lock(&self.point_is_password) = is_password;
    }

    pub fn set_fail_probes(&self, message: Option<String>) {
        *lock(&self.fail_probes) = message;
    }

    pub fn set_fail_next_invoke(&self, fail: bool) {
        *lock(&self.fail_invoke) = fail;
    }

    fn probe_guard(&self) -> Result<(), ActionError> {
        match lock(&self.fail_probes).clone() {
            Some(message) => Err(ActionError::BackendError { message }),
            None => Ok(()),
        }
    }

    fn fail(flag: &Mutex<bool>, action: &str) -> Result<(), ActionError> {
        if *lock(flag) {
            return Err(ActionError::ExecutionFailed {
                action: action.to_string(),
                details: format!("Simulated {action} failure in mock backend"),
            });
        }
        Ok(())
    }
}

impl OsActionBackend for MockOsActionBackend {
    fn focus_window(&self, target: &WindowTarget) -> Result<String, ActionError> {
        Self::fail(&self.fail_focus, "focus_window")?;
        lock(&self.focus_calls).push(target.clone());
        Ok(format!("Mock: focused window {}", target))
    }

    fn invoke_element(
        &self,
        target: &ElementTarget,
        window: Option<&WindowTarget>,
    ) -> Result<String, ActionError> {
        Self::fail(&self.fail_invoke, "invoke_element")?;
        lock(&self.invoke_calls).push((target.clone(), window.cloned()));
        Ok(format!("Mock: invoked element {}", target))
    }

    fn toggle_element(
        &self,
        target: &ElementTarget,
        window: Option<&WindowTarget>,
    ) -> Result<String, ActionError> {
        Self::fail(&self.fail_toggle, "toggle_element")?;
        lock(&self.toggle_calls).push((target.clone(), window.cloned()));
        Ok(format!("Mock: toggled element {}", target))
    }

    fn set_element_value(
        &self,
        target: &ElementTarget,
        value: &str,
        window: Option<&WindowTarget>,
    ) -> Result<String, ActionError> {
        Self::fail(&self.fail_set_value, "set_element_value")?;
        // Mirrors the native backend: the IsPassword guard is re-checked at execution.
        if lock(&self.password_elements).contains(target) {
            return Err(ActionError::PolicyBlocked {
                reason: "IsPassword target".to_string(),
                requires_confirmation: false,
                pending_token_id: None,
            });
        }
        lock(&self.set_value_calls).push((target.clone(), value.to_string(), window.cloned()));
        Ok(format!("Mock: set value on element {}", target))
    }

    fn send_hotkey(&self, keys: &[String]) -> Result<String, ActionError> {
        Self::fail(&self.fail_send_hotkey, "send_hotkey")?;
        lock(&self.send_hotkey_calls).push(keys.to_vec());
        Ok(format!("Mock: sent hotkey chord [{}]", keys.join("+")))
    }

    fn type_text(&self, text: &str, window: Option<&WindowTarget>) -> Result<String, ActionError> {
        Self::fail(&self.fail_type_text, "type_text")?;
        lock(&self.type_text_calls).push((text.to_string(), window.cloned()));
        Ok(format!("Mock: typed {} characters", text.chars().count()))
    }

    fn click_coordinates(
        &self,
        x: f64,
        y: f64,
        button: MouseButton,
        window: Option<&WindowTarget>,
    ) -> Result<String, ActionError> {
        Self::fail(&self.fail_click, "click_coordinates")?;
        if let Some(win) = window {
            let expected = self.resolve_window(Some(win))?;
            let actual = self.window_at_point(x, y)?;
            if expected.is_none() || actual != expected {
                return Err(ActionError::PolicyBlocked {
                    reason: format!(
                        "Point ({x:.1}, {y:.1}) is not inside explicit target window for click_coordinates"
                    ),
                    requires_confirmation: false,
                    pending_token_id: None,
                });
            }
        }
        lock(&self.click_calls).push((x, y, button, window.cloned()));
        Ok(format!(
            "Mock: clicked {:?} at ({:.1}, {:.1})",
            button, x, y
        ))
    }

    fn resolve_window(
        &self,
        target: Option<&WindowTarget>,
    ) -> Result<Option<WindowIdentity>, ActionError> {
        self.probe_guard()?;
        let Some(target) = target else {
            return Ok(lock(&self.foreground_window).clone());
        };
        if let WindowTarget::Hwnd(h) = target {
            if *h <= 0 {
                return Err(ActionError::PolicyBlocked {
                    reason: "Invalid window handle (hwnd <= 0) is not permitted".to_string(),
                    requires_confirmation: false,
                    pending_token_id: None,
                });
            }
            let effective = lock(&self.child_to_root).get(h).copied().unwrap_or(*h);
            let effective_target = WindowTarget::Hwnd(effective);
            let sim = lock(&self.simulated_windows);
            if let Some(w) = sim
                .get(&effective_target)
                .or_else(|| sim.values().find(|w| w.hwnd == effective as u64))
            {
                return Ok(Some(w.clone()));
            }
            return Ok(Some(WindowIdentity::default()));
        }
        if let Some(w) = lock(&self.simulated_windows).get(target) {
            return Ok(Some(w.clone()));
        }
        // Unconfigured target: a window that exists with the requested title (hwnd 0 =
        // simulated, so no process identity is required).
        let title = match target {
            WindowTarget::Title(t) | WindowTarget::TitleContains(t) => t.clone(),
            WindowTarget::Hwnd(_) => String::new(),
        };
        Ok(Some(WindowIdentity {
            title,
            ..WindowIdentity::default()
        }))
    }

    fn element_is_password(
        &self,
        target: &ElementTarget,
        _window: &WindowTarget,
    ) -> Result<bool, ActionError> {
        self.probe_guard()?;
        Ok(lock(&self.password_elements).contains(target))
    }

    fn focused_element_is_password(&self) -> Result<bool, ActionError> {
        self.probe_guard()?;
        Ok(*lock(&self.focused_is_password))
    }

    fn window_at_point(&self, _x: f64, _y: f64) -> Result<Option<WindowIdentity>, ActionError> {
        self.probe_guard()?;
        Ok(lock(&self.point_window).clone())
    }

    fn element_at_point_is_password(&self, _x: f64, _y: f64) -> Result<bool, ActionError> {
        self.probe_guard()?;
        Ok(*lock(&self.point_is_password))
    }

    fn window_owners(&self, hwnd: u64) -> Result<Vec<WindowIdentity>, ActionError> {
        self.probe_guard()?;
        let map = lock(&self.window_owners_map);
        let mut owners = Vec::new();
        let mut seen = HashSet::from([hwnd]);
        let mut cur = hwnd;
        for _ in 0..8 {
            let Some(owner) = map.get(&cur) else {
                break;
            };
            owners.push(owner.clone());
            if owner.hwnd == 0 || !seen.insert(owner.hwnd) {
                break;
            }
            cur = owner.hwnd;
        }
        Ok(owners)
    }
}

/// Real Windows backend.
///
/// Every UI Automation (COM) call is sent to the dedicated STA thread of `orion-os-uia`
/// (ledger decision); this type itself only performs COM-free Win32 calls (`SendInput`,
/// `SetForegroundWindow`, `ShowWindow`, `EnumWindows`).
#[cfg(windows)]
#[derive(Clone)]
pub struct Win32UiaActionBackend {
    uia: orion_os_uia::StaUiAutomationBackend,
}

#[cfg(windows)]
impl std::fmt::Debug for Win32UiaActionBackend {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("Win32UiaActionBackend").finish()
    }
}

#[cfg(windows)]
pub(crate) mod win_input {
    use crate::keys::{KeySide, ParsedKey};
    use windows::Win32::UI::Input::KeyboardAndMouse::*;

    /// Virtual key for a parsed key. Total over `keys::canonical_keys()`.
    pub fn vk_for(key: ParsedKey) -> Option<VIRTUAL_KEY> {
        let right = key.side == KeySide::Right;
        let vk = match key.canonical {
            "CTRL" if right => VK_RCONTROL,
            "CTRL" => VK_LCONTROL,
            "ALT" if right => VK_RMENU,
            "ALT" => VK_LMENU,
            "SHIFT" if right => VK_RSHIFT,
            "SHIFT" => VK_LSHIFT,
            "WIN" if right => VK_RWIN,
            "WIN" => VK_LWIN,
            "MENUKEY" => VK_APPS,
            "ENTER" => VK_RETURN,
            "TAB" => VK_TAB,
            "ESCAPE" => VK_ESCAPE,
            "SPACE" => VK_SPACE,
            "BACKSPACE" => VK_BACK,
            "DELETE" => VK_DELETE,
            "INSERT" => VK_INSERT,
            "HOME" => VK_HOME,
            "END" => VK_END,
            "PAGEUP" => VK_PRIOR,
            "PAGEDOWN" => VK_NEXT,
            "UP" => VK_UP,
            "DOWN" => VK_DOWN,
            "LEFT" => VK_LEFT,
            "RIGHT" => VK_RIGHT,
            "CAPSLOCK" => VK_CAPITAL,
            "PAUSE" => VK_PAUSE,
            "PRINTSCREEN" => VK_SNAPSHOT,
            f if f.len() >= 2 && f.starts_with('F') => {
                let n: u16 = f[1..].parse().ok()?;
                if !(1..=12).contains(&n) {
                    return None;
                }
                VIRTUAL_KEY(VK_F1.0 + n - 1)
            }
            s if s.len() == 1 && s.as_bytes()[0].is_ascii_alphanumeric() => {
                VIRTUAL_KEY(s.as_bytes()[0] as u16)
            }
            _ => return None,
        };
        Some(vk)
    }

    /// Keys that need `KEYEVENTF_EXTENDEDKEY` (E0 prefix).
    pub fn is_extended(vk: VIRTUAL_KEY) -> bool {
        [
            VK_INSERT,
            VK_DELETE,
            VK_HOME,
            VK_END,
            VK_PRIOR,
            VK_NEXT,
            VK_UP,
            VK_DOWN,
            VK_LEFT,
            VK_RIGHT,
            VK_RCONTROL,
            VK_RMENU,
            VK_LWIN,
            VK_RWIN,
            VK_APPS,
            VK_SNAPSHOT,
        ]
        .contains(&vk)
    }

    pub fn key_input(vk: VIRTUAL_KEY, up: bool) -> INPUT {
        let mut flags = KEYBD_EVENT_FLAGS(0);
        if up {
            flags |= KEYEVENTF_KEYUP;
        }
        if is_extended(vk) {
            flags |= KEYEVENTF_EXTENDEDKEY;
        }
        INPUT {
            r#type: INPUT_KEYBOARD,
            Anonymous: INPUT_0 {
                ki: KEYBDINPUT {
                    wVk: vk,
                    wScan: 0,
                    dwFlags: flags,
                    time: 0,
                    dwExtraInfo: 0,
                },
            },
        }
    }

    /// Key-down for every vk (in order) followed by key-up in reverse order.
    pub fn chord_inputs(vks: &[VIRTUAL_KEY]) -> Vec<INPUT> {
        let mut inputs: Vec<INPUT> = vks.iter().map(|&vk| key_input(vk, false)).collect();
        inputs.extend(release_inputs(vks));
        inputs
    }

    /// Key-up for every vk in reverse order (used to recover from a partial SendInput).
    pub fn release_inputs(vks: &[VIRTUAL_KEY]) -> Vec<INPUT> {
        vks.iter().rev().map(|&vk| key_input(vk, true)).collect()
    }

    /// Modifiers first, then the rest in request order; duplicates removed.
    pub fn ordered_vks(keys: &[String]) -> Result<Vec<VIRTUAL_KEY>, String> {
        let mut parsed: Vec<ParsedKey> = Vec::new();
        for k in keys.iter().filter(|k| !k.trim().is_empty()) {
            let p =
                crate::keys::parse_key(k).ok_or_else(|| format!("Unrecognized key name '{k}'"))?;
            if !parsed.iter().any(|q| q.canonical == p.canonical) {
                parsed.push(p);
            }
        }
        let is_mod = |p: &ParsedKey| matches!(p.canonical, "CTRL" | "ALT" | "SHIFT" | "WIN");
        let (mods, rest): (Vec<_>, Vec<_>) = parsed.into_iter().partition(is_mod);
        mods.into_iter()
            .chain(rest)
            .map(|p| vk_for(p).ok_or_else(|| format!("No virtual key for '{}'", p.canonical)))
            .collect()
    }
}

#[cfg(windows)]
fn normalize_root_hwnd(hwnd: u64) -> Option<u64> {
    use orion_os_uia::win32::is_window;
    use windows::Win32::Foundation::HWND;
    use windows::Win32::UI::WindowsAndMessaging::{GA_ROOT, GetAncestor, GetDesktopWindow};

    if !is_window(hwnd) {
        return None;
    }
    let raw = HWND(hwnd as usize as *mut _);
    // SAFETY: `raw` passed `IsWindow`; `GetDesktopWindow` and `GetAncestor` are read-only Win32 queries.
    let desktop = unsafe { GetDesktopWindow() };
    if raw == desktop {
        return None;
    }
    let root = unsafe { GetAncestor(raw, GA_ROOT) };
    if root.0.is_null() || root == desktop {
        return None;
    }
    let root_u64 = root.0 as usize as u64;
    is_window(root_u64).then_some(root_u64)
}

#[cfg(windows)]
fn verify_foreground_is(expected_hwnd: u64, context: &str) -> Result<(), ActionError> {
    let actual_root = normalize_root_hwnd(orion_os_uia::win32::foreground_window());
    if actual_root != Some(expected_hwnd) {
        return Err(ActionError::PolicyBlocked {
            reason: format!(
                "Foreground window mismatch {context}: expected hwnd 0x{expected_hwnd:X}, got {:?}",
                actual_root.map(|h| format!("0x{h:X}"))
            ),
            requires_confirmation: false,
            pending_token_id: None,
        });
    }
    Ok(())
}

#[cfg(windows)]
fn verify_point_belongs_to(
    x: f64,
    y: f64,
    expected_hwnd: u64,
    context: &str,
) -> Result<(), ActionError> {
    use orion_os_uia::win32::root_window_from_point;
    let actual_root =
        root_window_from_point(x.round() as i32, y.round() as i32).and_then(normalize_root_hwnd);
    if actual_root != Some(expected_hwnd) {
        return Err(ActionError::PolicyBlocked {
            reason: format!(
                "Point ({x:.1}, {y:.1}) is not inside target window 0x{expected_hwnd:X} {context} (got {:?})",
                actual_root.map(|h| format!("0x{h:X}"))
            ),
            requires_confirmation: false,
            pending_token_id: None,
        });
    }
    Ok(())
}

fn walk_owner_chain(
    hwnd: u64,
    desktop: u64,
    mut is_window: impl FnMut(u64) -> bool,
    mut get_owner: impl FnMut(u64) -> u64,
    mut identity: impl FnMut(u64) -> Option<WindowIdentity>,
) -> Result<Vec<WindowIdentity>, ActionError> {
    let mut owners = Vec::new();
    let mut seen = HashSet::from([hwnd]);
    let mut cur = hwnd;
    for _ in 0..8 {
        if !is_window(cur) {
            break;
        }
        let owner_u64 = get_owner(cur);
        if owner_u64 == 0 || owner_u64 == desktop {
            break;
        }
        if !seen.insert(owner_u64) {
            break;
        }
        let id = identity(owner_u64).ok_or_else(|| ActionError::WindowNotFound {
            target: format!("owner hwnd(0x{owner_u64:X})"),
        })?;
        owners.push(id);
        cur = owner_u64;
    }
    Ok(owners)
}

#[cfg(windows)]
fn resolve_window_owners(hwnd: u64) -> Result<Vec<WindowIdentity>, ActionError> {
    use orion_os_uia::win32::{is_window, window_identity};
    use windows::Win32::Foundation::HWND;
    use windows::Win32::UI::WindowsAndMessaging::{GW_OWNER, GetDesktopWindow, GetWindow};

    // SAFETY: `GetDesktopWindow` and `GetWindow(..., GW_OWNER)` are read-only Win32 queries
    // bounded to 8 hops with cycle detection and `is_window` validation.
    let desktop = unsafe { GetDesktopWindow() }.0 as usize as u64;
    walk_owner_chain(
        hwnd,
        desktop,
        is_window,
        |cur| {
            unsafe { GetWindow(HWND(cur as usize as *mut _), GW_OWNER) }
                .map(|h| h.0 as usize as u64)
                .unwrap_or(0)
        },
        window_identity,
    )
}

#[cfg(windows)]
impl Win32UiaActionBackend {
    /// Spawns its own UIA STA worker.
    pub fn new() -> Result<Self, ActionError> {
        let uia = orion_os_uia::StaUiAutomationBackend::new().map_err(map_uia_err)?;
        Ok(Self { uia })
    }

    /// Shares an existing UIA STA worker (e.g. the one used for read tools).
    pub fn with_uia(uia: orion_os_uia::StaUiAutomationBackend) -> Self {
        Self { uia }
    }

    fn find_hwnd(&self, target: &WindowTarget) -> Result<u64, ActionError> {
        use orion_os_uia::win32::{TitleMatch, find_window_by_title};
        let found = match target {
            WindowTarget::Hwnd(h) => {
                if *h <= 0 {
                    return Err(ActionError::PolicyBlocked {
                        reason: "Invalid window handle (hwnd <= 0) is not permitted".to_string(),
                        requires_confirmation: false,
                        pending_token_id: None,
                    });
                }
                normalize_root_hwnd(*h as usize as u64)
            }
            WindowTarget::Title(t) => {
                if t.trim().is_empty() {
                    return Err(ActionError::PolicyBlocked {
                        reason: "Empty window target title is not permitted".to_string(),
                        requires_confirmation: false,
                        pending_token_id: None,
                    });
                }
                find_window_by_title(TitleMatch::Exact(t)).and_then(normalize_root_hwnd)
            }
            WindowTarget::TitleContains(sub) => {
                if sub.trim().is_empty() {
                    return Err(ActionError::PolicyBlocked {
                        reason: "Empty window target substring is not permitted".to_string(),
                        requires_confirmation: false,
                        pending_token_id: None,
                    });
                }
                find_window_by_title(TitleMatch::Contains(sub)).and_then(normalize_root_hwnd)
            }
        };
        found.ok_or_else(|| ActionError::WindowNotFound {
            target: target.to_string(),
        })
    }

    fn require_window(&self, window: Option<&WindowTarget>) -> Result<u64, ActionError> {
        let w = window.ok_or_else(|| ActionError::PolicyBlocked {
            reason: "An explicit window is required".to_string(),
            requires_confirmation: false,
            pending_token_id: None,
        })?;
        self.find_hwnd(w)
    }
}

#[cfg(windows)]
fn selector_of(target: &ElementTarget) -> orion_os_uia::ElementSelector {
    match target {
        ElementTarget::AutomationId(id) => orion_os_uia::ElementSelector::by_automation_id(id),
        ElementTarget::Name(n) => orion_os_uia::ElementSelector::by_name(n),
        ElementTarget::Selector {
            automation_id,
            name,
            control_type,
        } => orion_os_uia::ElementSelector {
            automation_id: automation_id.clone(),
            name: name.clone(),
            control_type: control_type.clone(),
        },
    }
}

#[cfg(windows)]
fn map_uia_err(e: orion_os_uia::UiaError) -> ActionError {
    use orion_os_uia::UiaError;
    match e {
        UiaError::ElementNotFound(t) => ActionError::ElementNotFound { target: t },
        UiaError::InvalidHandle(h) => ActionError::WindowNotFound {
            target: format!("hwnd(0x{h:X})"),
        },
        UiaError::PolicyRefused(reason) => ActionError::PolicyBlocked {
            reason,
            requires_confirmation: false,
            pending_token_id: None,
        },
        UiaError::OperationTimeout(d) => ActionError::ExecutionFailed {
            action: "uia".to_string(),
            details: d,
        },
        other => ActionError::BackendError {
            message: other.to_string(),
        },
    }
}

#[cfg(windows)]
fn send_inputs(inputs: &[windows::Win32::UI::Input::KeyboardAndMouse::INPUT]) -> u32 {
    use windows::Win32::UI::Input::KeyboardAndMouse::{INPUT, SendInput};
    // SAFETY: `inputs` is a valid slice of fully initialized INPUT structures.
    unsafe { SendInput(inputs, std::mem::size_of::<INPUT>() as i32) }
}

#[cfg(windows)]
impl OsActionBackend for Win32UiaActionBackend {
    fn focus_window(&self, target: &WindowTarget) -> Result<String, ActionError> {
        use windows::Win32::UI::WindowsAndMessaging::{
            SW_RESTORE, SetForegroundWindow, ShowWindow,
        };

        let hwnd_u64 = self.find_hwnd(target)?;
        let hwnd = windows::Win32::Foundation::HWND(hwnd_u64 as usize as *mut _);
        // SAFETY: plain Win32 calls on a handle validated by IsWindow/EnumWindows.
        unsafe {
            let _ = ShowWindow(hwnd, SW_RESTORE);
            if !SetForegroundWindow(hwnd).as_bool() {
                tracing::warn!("SetForegroundWindow returned false for hwnd 0x{hwnd_u64:X}");
            }
        }
        Ok(format!("Focused window 0x{:X}", hwnd_u64))
    }

    fn invoke_element(
        &self,
        target: &ElementTarget,
        window: Option<&WindowTarget>,
    ) -> Result<String, ActionError> {
        let hwnd = self.require_window(window)?;
        self.uia
            .invoke_element(hwnd, &selector_of(target), None)
            .map_err(map_uia_err)
    }

    fn toggle_element(
        &self,
        target: &ElementTarget,
        window: Option<&WindowTarget>,
    ) -> Result<String, ActionError> {
        let hwnd = self.require_window(window)?;
        self.uia
            .toggle_element(hwnd, &selector_of(target), None)
            .map_err(map_uia_err)
    }

    fn set_element_value(
        &self,
        target: &ElementTarget,
        value: &str,
        window: Option<&WindowTarget>,
    ) -> Result<String, ActionError> {
        let hwnd = self.require_window(window)?;
        // The STA refuses IsPassword targets at execution time (fail-closed).
        self.uia
            .set_element_value(hwnd, &selector_of(target), value, None)
            .map_err(map_uia_err)
    }

    fn send_hotkey(&self, keys: &[String]) -> Result<String, ActionError> {
        let vks = win_input::ordered_vks(keys).map_err(|details| ActionError::ExecutionFailed {
            action: "send_hotkey".to_string(),
            details,
        })?;
        if vks.is_empty() {
            return Err(ActionError::ExecutionFailed {
                action: "send_hotkey".to_string(),
                details: "No valid keys to send".to_string(),
            });
        }
        if crate::policy::is_paste_or_write_keys(keys) {
            // Re-check right before SendInput: focus may have moved onto a password field.
            let focused_pwd = self
                .uia
                .focused_element_probe()
                .map(|p| p.is_password)
                .unwrap_or(true);
            if focused_pwd {
                return Err(ActionError::PolicyBlocked {
                    reason: "Focused element is (or may be) an IsPassword field".to_string(),
                    requires_confirmation: false,
                    pending_token_id: None,
                });
            }
        }

        let inputs = win_input::chord_inputs(&vks);
        let sent = send_inputs(&inputs);
        if sent != inputs.len() as u32 {
            // Never leave Win/Ctrl/Alt stuck: release everything that may be down.
            let _ = send_inputs(&win_input::release_inputs(&vks));
            return Err(ActionError::ExecutionFailed {
                action: "send_hotkey".to_string(),
                details: format!("SendInput sent {} of {} key events", sent, inputs.len()),
            });
        }

        Ok(format!(
            "Sent hotkey chord [{}] via SendInput",
            keys.join("+")
        ))
    }

    fn type_text(&self, text: &str, window: Option<&WindowTarget>) -> Result<String, ActionError> {
        use windows::Win32::UI::Input::KeyboardAndMouse::{
            INPUT, INPUT_0, INPUT_KEYBOARD, KEYBDINPUT, KEYEVENTF_KEYUP, KEYEVENTF_UNICODE,
            VIRTUAL_KEY,
        };

        let target_hwnd = if let Some(win) = window {
            let hwnd = self.find_hwnd(win)?;
            self.focus_window(&WindowTarget::Hwnd(hwnd as isize))?;
            verify_foreground_is(hwnd, "after focus_window for type_text")?;
            Some(hwnd)
        } else {
            None
        };
        // Re-check right before typing: the focus may have moved since the policy ran.
        let focused_pwd = self
            .uia
            .focused_element_probe()
            .map(|p| p.is_password)
            .unwrap_or(true);
        if focused_pwd {
            return Err(ActionError::PolicyBlocked {
                reason: "Focused element is (or may be) an IsPassword field".to_string(),
                requires_confirmation: false,
                pending_token_id: None,
            });
        }

        let unicode = |unit: u16, up: bool| INPUT {
            r#type: INPUT_KEYBOARD,
            Anonymous: INPUT_0 {
                ki: KEYBDINPUT {
                    wVk: VIRTUAL_KEY(0),
                    wScan: unit,
                    dwFlags: if up {
                        KEYEVENTF_UNICODE | KEYEVENTF_KEYUP
                    } else {
                        KEYEVENTF_UNICODE
                    },
                    time: 0,
                    dwExtraInfo: 0,
                },
            },
        };

        let mut inputs = Vec::new();
        for ch in text.chars() {
            let mut utf16_buf = [0u16; 2];
            for &unit in ch.encode_utf16(&mut utf16_buf).iter() {
                inputs.push(unicode(unit, false));
                inputs.push(unicode(unit, true));
            }
        }

        if !inputs.is_empty() {
            if let Some(hwnd) = target_hwnd {
                verify_foreground_is(hwnd, "immediately before SendInput for type_text")?;
            }
            let sent = send_inputs(&inputs) as usize;
            if sent != inputs.len() {
                // Inputs alternate down/up: an odd count leaves one key down.
                if sent % 2 == 1 {
                    let _ = send_inputs(&inputs[sent..sent + 1]);
                }
                return Err(ActionError::ExecutionFailed {
                    action: "type_text".to_string(),
                    details: format!("SendInput sent {} of {} keystrokes", sent, inputs.len()),
                });
            }
        }

        Ok(format!(
            "Typed {} unicode characters via SendInput",
            text.chars().count()
        ))
    }

    fn click_coordinates(
        &self,
        x: f64,
        y: f64,
        button: MouseButton,
        window: Option<&WindowTarget>,
    ) -> Result<String, ActionError> {
        use windows::Win32::UI::Input::KeyboardAndMouse::{
            INPUT, INPUT_0, INPUT_MOUSE, MOUSE_EVENT_FLAGS, MOUSEEVENTF_ABSOLUTE,
            MOUSEEVENTF_LEFTDOWN, MOUSEEVENTF_LEFTUP, MOUSEEVENTF_MIDDLEDOWN, MOUSEEVENTF_MIDDLEUP,
            MOUSEEVENTF_MOVE, MOUSEEVENTF_RIGHTDOWN, MOUSEEVENTF_RIGHTUP, MOUSEEVENTF_VIRTUALDESK,
            MOUSEINPUT,
        };
        use windows::Win32::UI::WindowsAndMessaging::{
            GetSystemMetrics, SM_CXVIRTUALSCREEN, SM_CYVIRTUALSCREEN, SM_XVIRTUALSCREEN,
            SM_YVIRTUALSCREEN,
        };

        let (x, y) = (x.round(), y.round());

        let target_hwnd = if let Some(win) = window {
            let hwnd = self.find_hwnd(win)?;
            verify_point_belongs_to(x, y, hwnd, "before focus_window for click_coordinates")?;
            self.focus_window(&WindowTarget::Hwnd(hwnd as isize))?;
            Some(hwnd)
        } else {
            None
        };

        // Normalize against the whole virtual desktop (all monitors, negative origins).
        let (vx, vy, vw, vh) = unsafe {
            (
                GetSystemMetrics(SM_XVIRTUALSCREEN) as f64,
                GetSystemMetrics(SM_YVIRTUALSCREEN) as f64,
                GetSystemMetrics(SM_CXVIRTUALSCREEN) as f64,
                GetSystemMetrics(SM_CYVIRTUALSCREEN) as f64,
            )
        };
        if vw <= 1.0 || vh <= 1.0 || x < vx || y < vy || x >= vx + vw || y >= vy + vh {
            return Err(ActionError::ExecutionFailed {
                action: "click_coordinates".to_string(),
                details: format!("({x}, {y}) is outside the virtual desktop"),
            });
        }
        let norm_x = (((x - vx) * 65535.0) / (vw - 1.0)).round() as i32;
        let norm_y = (((y - vy) * 65535.0) / (vh - 1.0)).round() as i32;

        let (down_flag, up_flag) = match button {
            MouseButton::Left | MouseButton::DoubleLeft => {
                (MOUSEEVENTF_LEFTDOWN, MOUSEEVENTF_LEFTUP)
            }
            MouseButton::Right => (MOUSEEVENTF_RIGHTDOWN, MOUSEEVENTF_RIGHTUP),
            MouseButton::Middle => (MOUSEEVENTF_MIDDLEDOWN, MOUSEEVENTF_MIDDLEUP),
        };
        let abs = MOUSEEVENTF_ABSOLUTE | MOUSEEVENTF_VIRTUALDESK;

        let make_mouse_input = |flags: MOUSE_EVENT_FLAGS| INPUT {
            r#type: INPUT_MOUSE,
            Anonymous: INPUT_0 {
                mi: MOUSEINPUT {
                    dx: norm_x,
                    dy: norm_y,
                    mouseData: 0,
                    dwFlags: flags,
                    time: 0,
                    dwExtraInfo: 0,
                },
            },
        };

        let mut inputs = vec![
            make_mouse_input(MOUSEEVENTF_MOVE | abs),
            make_mouse_input(down_flag | abs),
            make_mouse_input(up_flag | abs),
        ];
        if button == MouseButton::DoubleLeft {
            inputs.push(make_mouse_input(down_flag | abs));
            inputs.push(make_mouse_input(up_flag | abs));
        }

        if let Some(hwnd) = target_hwnd {
            verify_point_belongs_to(x, y, hwnd, "immediately before SendInput")?;
        }
        let sent = send_inputs(&inputs);
        if sent != inputs.len() as u32 {
            // Release the button if the down event went out without its up.
            let _ = send_inputs(&[make_mouse_input(up_flag | abs)]);
            return Err(ActionError::ExecutionFailed {
                action: "click_coordinates".to_string(),
                details: format!("SendInput sent {} of {} mouse events", sent, inputs.len()),
            });
        }

        Ok(format!(
            "Clicked {:?} at ({:.1}, {:.1}) via SendInput",
            button, x, y
        ))
    }

    fn resolve_window(
        &self,
        target: Option<&WindowTarget>,
    ) -> Result<Option<WindowIdentity>, ActionError> {
        use orion_os_uia::win32::{foreground_window, window_identity};
        let hwnd = match target {
            Some(t) => self.find_hwnd(t)?,
            None => {
                let fg = foreground_window();
                let Some(root_fg) = normalize_root_hwnd(fg) else {
                    return Ok(None);
                };
                root_fg
            }
        };
        window_identity(hwnd)
            .map(Some)
            .ok_or_else(|| ActionError::WindowNotFound {
                target: format!("hwnd(0x{hwnd:X})"),
            })
    }

    fn element_is_password(
        &self,
        target: &ElementTarget,
        window: &WindowTarget,
    ) -> Result<bool, ActionError> {
        let hwnd = self.find_hwnd(window)?;
        self.uia
            .element_is_password(hwnd, &selector_of(target), None)
            .map_err(map_uia_err)
    }

    fn focused_element_is_password(&self) -> Result<bool, ActionError> {
        self.uia
            .focused_element_probe()
            .map(|p| p.is_password)
            .map_err(map_uia_err)
    }

    fn window_at_point(&self, x: f64, y: f64) -> Result<Option<WindowIdentity>, ActionError> {
        use orion_os_uia::win32::{root_window_from_point, window_identity};
        Ok(root_window_from_point(x.round() as i32, y.round() as i32)
            .and_then(normalize_root_hwnd)
            .and_then(window_identity))
    }

    fn element_at_point_is_password(&self, x: f64, y: f64) -> Result<bool, ActionError> {
        self.uia
            .element_probe_at(x.round() as i32, y.round() as i32)
            .map(|p| p.is_password)
            .map_err(map_uia_err)
    }

    fn window_owners(&self, hwnd: u64) -> Result<Vec<WindowIdentity>, ActionError> {
        resolve_window_owners(hwnd)
    }
}

/// Fallback stub backend for non-Windows platforms (Linux, macOS).
#[cfg(not(windows))]
#[derive(Debug, Default)]
pub struct StubActionBackend;

#[cfg(not(windows))]
impl StubActionBackend {
    pub fn new() -> Self {
        Self
    }
}

#[cfg(not(windows))]
impl OsActionBackend for StubActionBackend {
    fn focus_window(&self, target: &WindowTarget) -> Result<String, ActionError> {
        Err(ActionError::BackendError {
            message: format!(
                "Native OS actions are only supported on Windows: {}",
                target
            ),
        })
    }

    fn invoke_element(
        &self,
        target: &ElementTarget,
        _window: Option<&WindowTarget>,
    ) -> Result<String, ActionError> {
        Err(ActionError::BackendError {
            message: format!(
                "Native UIA actions are only supported on Windows: {}",
                target
            ),
        })
    }

    fn set_element_value(
        &self,
        target: &ElementTarget,
        _value: &str,
        _window: Option<&WindowTarget>,
    ) -> Result<String, ActionError> {
        Err(ActionError::BackendError {
            message: format!(
                "Native UIA actions are only supported on Windows: {}",
                target
            ),
        })
    }

    fn send_hotkey(&self, keys: &[String]) -> Result<String, ActionError> {
        Err(ActionError::BackendError {
            message: format!(
                "SendInput is only supported on Windows: [{}]",
                keys.join("+")
            ),
        })
    }
}

#[cfg(all(test, windows))]
mod win_tests {
    use super::OsActionBackend;
    use super::win_input::*;
    use crate::keys::{KeySide, ParsedKey, canonical_keys};
    use windows::Win32::UI::Input::KeyboardAndMouse::*;

    /// The policy vocabulary and the backend vocabulary are identical: every canonical
    /// key (and every side variant) maps to a virtual key. No input is sent.
    #[test]
    fn every_canonical_key_has_a_virtual_key() {
        for k in canonical_keys() {
            for side in [KeySide::Neutral, KeySide::Left, KeySide::Right] {
                let p = ParsedKey { canonical: k, side };
                assert!(vk_for(p).is_some(), "no VK for {k} {side:?}");
            }
        }
        assert!(ordered_vks(&["Foo".into()]).is_err());
        assert!(ordered_vks(&["ñ".into()]).is_err());
    }

    #[test]
    fn modifiers_go_first_and_duplicates_are_removed() {
        let vks = ordered_vks(&["r".into(), "Win".into(), "LWin".into()]).unwrap();
        assert_eq!(vks, vec![VK_LWIN, VIRTUAL_KEY(b'R' as u16)]);
        let vks = ordered_vks(&["RWin".into(), "L".into()]).unwrap();
        assert_eq!(vks[0], VK_RWIN);
    }

    #[test]
    fn extended_keys_carry_the_extended_flag_and_release_is_reversed() {
        let vks = [VK_RCONTROL, VK_DELETE, VIRTUAL_KEY(b'A' as u16)];
        let inputs = chord_inputs(&vks);
        assert_eq!(inputs.len(), 6);
        let flags = |i: &INPUT| unsafe { i.Anonymous.ki.dwFlags };
        assert!(flags(&inputs[0]).contains(KEYEVENTF_EXTENDEDKEY));
        assert!(flags(&inputs[1]).contains(KEYEVENTF_EXTENDEDKEY));
        assert!(!flags(&inputs[2]).contains(KEYEVENTF_EXTENDEDKEY));
        let release = release_inputs(&vks);
        assert_eq!(
            unsafe { release[0].Anonymous.ki.wVk },
            VIRTUAL_KEY(b'A' as u16)
        );
        assert!(release.iter().all(|i| flags(i).contains(KEYEVENTF_KEYUP)));
    }

    #[test]
    fn e1_child_hwnd_normalizes_to_root_window() {
        use std::ffi::c_void;
        use windows::Win32::Foundation::{HWND, LPARAM};
        use windows::Win32::UI::WindowsAndMessaging::{
            CreateWindowExW, DestroyWindow, EnumWindows, GA_ROOT, GW_CHILD, GetAncestor,
            GetDesktopWindow, GetWindow, WINDOW_EX_STYLE, WINDOW_STYLE, WS_CHILD,
        };
        use windows::core::{BOOL, w};

        struct OwnedHwnd(HWND);
        impl Drop for OwnedHwnd {
            fn drop(&mut self) {
                if !self.0.0.is_null() {
                    // SAFETY: destroys only the hidden test window created by this test.
                    unsafe {
                        let _ = DestroyWindow(self.0);
                    }
                }
            }
        }

        unsafe extern "system" fn find_parent_child(hwnd: HWND, lparam: LPARAM) -> BOOL {
            unsafe {
                if let Ok(child) = GetWindow(hwnd, GW_CHILD)
                    && !child.0.is_null()
                    && GetAncestor(child, GA_ROOT) == hwnd
                {
                    let slot = &mut *(lparam.0 as *mut Option<(u64, u64)>);
                    *slot = Some((hwnd.0 as usize as u64, child.0 as usize as u64));
                    return BOOL(0);
                }
                BOOL(1)
            }
        }

        let mut pair: Option<(u64, u64)> = None;
        unsafe {
            let _ = EnumWindows(
                Some(find_parent_child),
                LPARAM(&mut pair as *mut _ as *mut c_void as isize),
            );
        }

        let mut _owned_parent: Option<OwnedHwnd> = None;
        let (parent, child) = if let Some(p) = pair {
            p
        } else {
            // Headless / restricted window stations may have no existing visible children;
            // create a hidden in-process STATIC parent + WS_CHILD pair for this check only.
            let p_hwnd = unsafe {
                CreateWindowExW(
                    WINDOW_EX_STYLE(0),
                    w!("STATIC"),
                    w!("orion-e1-root"),
                    WINDOW_STYLE(0),
                    0,
                    0,
                    1,
                    1,
                    None,
                    None,
                    None,
                    None,
                )
            }
            .expect("hidden root window");
            let guard = OwnedHwnd(p_hwnd);
            let c_hwnd = unsafe {
                CreateWindowExW(
                    WINDOW_EX_STYLE(0),
                    w!("STATIC"),
                    w!("orion-e1-child"),
                    WS_CHILD,
                    0,
                    0,
                    1,
                    1,
                    Some(p_hwnd),
                    None,
                    None,
                    None,
                )
            }
            .expect("hidden child window");
            _owned_parent = Some(guard);
            (p_hwnd.0 as usize as u64, c_hwnd.0 as usize as u64)
        };

        let backend = super::Win32UiaActionBackend::new().expect("STA backend");
        assert_ne!(parent, child);
        let resolved = backend
            .resolve_window(Some(&crate::types::WindowTarget::Hwnd(child as isize)))
            .expect("child hwnd must resolve to its root window")
            .expect("root window identity");
        assert_eq!(
            resolved.hwnd, parent,
            "E-1: child hwnd 0x{child:X} must normalize to root hwnd 0x{parent:X}"
        );

        let desktop = unsafe { GetDesktopWindow() }.0 as usize as u64;
        assert!(
            backend
                .resolve_window(Some(&crate::types::WindowTarget::Hwnd(desktop as isize)))
                .is_err(),
            "E-1: desktop window handle must not be accepted as a target window"
        );
    }

    #[test]
    fn n3_1_verify_helpers_block_target_mismatch() {
        use windows::Win32::Foundation::HWND;
        use windows::Win32::UI::WindowsAndMessaging::{
            CreateWindowExW, DestroyWindow, WINDOW_EX_STYLE, WINDOW_STYLE,
        };
        use windows::core::w;

        struct OwnedHwnd(HWND);
        impl Drop for OwnedHwnd {
            fn drop(&mut self) {
                if !self.0.0.is_null() {
                    // SAFETY: destroys only the hidden test window created by this test.
                    unsafe {
                        let _ = DestroyWindow(self.0);
                    }
                }
            }
        }

        let hidden = unsafe {
            CreateWindowExW(
                WINDOW_EX_STYLE(0),
                w!("STATIC"),
                w!("orion-n31-hidden"),
                WINDOW_STYLE(0),
                0,
                0,
                1,
                1,
                None,
                None,
                None,
                None,
            )
        }
        .expect("hidden window");
        let _guard = OwnedHwnd(hidden);
        let hidden_u64 = hidden.0 as usize as u64;

        let err_pt = super::verify_point_belongs_to(0.0, 0.0, hidden_u64, "test");
        assert!(
            matches!(err_pt, Err(crate::error::ActionError::PolicyBlocked { .. })),
            "N3-1: mismatched point window must return PolicyBlocked, got {err_pt:?}"
        );

        let err_fg = super::verify_foreground_is(hidden_u64, "test");
        assert!(
            matches!(err_fg, Err(crate::error::ActionError::PolicyBlocked { .. })),
            "N3-1: mismatched foreground window must return PolicyBlocked, got {err_fg:?}"
        );

        if let Some(pt_root) =
            orion_os_uia::win32::root_window_from_point(0, 0).and_then(super::normalize_root_hwnd)
        {
            assert!(super::verify_point_belongs_to(0.0, 0.0, pt_root, "test").is_ok());
        }
    }

    #[test]
    fn n3_3_win32_owned_dialog_resolves_gw_owner() {
        use windows::Win32::Foundation::HWND;
        use windows::Win32::UI::WindowsAndMessaging::{
            CreateWindowExW, DestroyWindow, WINDOW_EX_STYLE, WINDOW_STYLE, WS_POPUP,
        };
        use windows::core::w;

        struct OwnedHwnd(HWND);
        impl Drop for OwnedHwnd {
            fn drop(&mut self) {
                if !self.0.0.is_null() {
                    // SAFETY: destroys only the hidden test window created by this test.
                    unsafe {
                        let _ = DestroyWindow(self.0);
                    }
                }
            }
        }

        let owner = unsafe {
            CreateWindowExW(
                WINDOW_EX_STYLE(0),
                w!("STATIC"),
                w!("Credential Manager"),
                WINDOW_STYLE(0),
                0,
                0,
                1,
                1,
                None,
                None,
                None,
                None,
            )
        }
        .expect("hidden owner");
        let _g_owner = OwnedHwnd(owner);

        // Non-WS_CHILD window with hwndParent sets Win32 GW_OWNER.
        let owned = unsafe {
            CreateWindowExW(
                WINDOW_EX_STYLE(0),
                w!("STATIC"),
                w!("orion-n33-dialog"),
                WS_POPUP,
                0,
                0,
                1,
                1,
                Some(owner),
                None,
                None,
                None,
            )
        }
        .expect("hidden owned popup");
        let _g_owned = OwnedHwnd(owned);

        let owners =
            super::resolve_window_owners(owned.0 as usize as u64).expect("resolve_window_owners");
        assert_eq!(owners.len(), 1, "expected 1 GW_OWNER, got {owners:?}");
        assert_eq!(owners[0].hwnd, owner.0 as usize as u64);
        assert_eq!(owners[0].title, "Credential Manager");
    }
}

#[cfg(test)]
mod tests {
    use super::walk_owner_chain;
    use orion_os_uia::WindowIdentity;

    #[test]
    fn r8_3_owner_chain_errors_when_owner_identity_vanishes() {
        let res = walk_owner_chain(
            0x200,
            0x1,
            |h| h == 0x200,
            |h| if h == 0x200 { 0x100 } else { 0 },
            |_| None,
        );
        assert!(
            res.is_err(),
            "R8-3: vanishing owner HWND identity must return Err rather than skipping silently"
        );

        let ok = walk_owner_chain(
            0x200,
            0x1,
            |h| h == 0x200 || h == 0x100,
            |h| if h == 0x200 { 0x100 } else { 0 },
            |h| {
                (h == 0x100).then(|| WindowIdentity {
                    hwnd: 0x100,
                    title: "Owner".into(),
                    ..WindowIdentity::default()
                })
            },
        )
        .expect("valid owner chain must succeed");
        assert_eq!(ok.len(), 1);
        assert_eq!(ok[0].hwnd, 0x100);
    }
}
