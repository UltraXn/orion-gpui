use chrono::{DateTime, Duration, Utc};
use std::collections::{HashMap, HashSet, VecDeque};
use std::sync::{Arc, Mutex, MutexGuard};
use std::time::Instant;

use crate::error::ActionError;
use crate::keys::{Chord, chord_to_string, parse_chord, parse_chord_spec};
use crate::types::{
    ActionPlan, ElementTarget, OsAction, ResolvedTarget, WindowTarget, action_target_summary,
    format_window_identity,
};
use orion_os_uia::WindowIdentity;

/// Maximum number of pending (unexpired) confirmation tokens.
pub const MAX_PENDING_CONFIRMATIONS: usize = 64;
/// Maximum characters accepted by `TypeText` and `SetElementValue`.
pub const MAX_TEXT_CHARS: usize = 4096;

fn lock<T>(m: &Mutex<T>) -> MutexGuard<'_, T> {
    match m.lock() {
        Ok(g) => g,
        Err(p) => p.into_inner(),
    }
}

/// Decision returned by policy validation.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum PolicyDecision {
    Allowed,
    RequiresConfirmation {
        reason: String,
        pending_token_id: String,
    },
    Blocked {
        reason: String,
    },
    DryRunSimulated {
        summary: String,
    },
}

/// Pending confirmation for one dangerous action.
///
/// The token is bound to an exact copy of the action and is only usable after a human
/// approved it out-of-band (`ConfirmationManager::approve`, wired to the HUD / voice).
#[derive(Debug, Clone)]
pub struct PendingConfirmation {
    pub token_id: String,
    pub action: OsAction,
    pub action_type: String,
    pub target_summary: String,
    pub reason: String,
    pub created_at: DateTime<Utc>,
    pub expires_at: DateTime<Utc>,
    pub approved: bool,
    expires_instant: Instant,
    pub target_window: Option<WindowIdentity>,
}

impl PendingConfirmation {
    fn is_expired(&self, now: Instant) -> bool {
        now >= self.expires_instant
    }
}

/// In-memory manager for single-use, human-approved confirmation tokens.
#[derive(Debug, Default)]
pub struct ConfirmationManager {
    tokens: Mutex<HashMap<String, PendingConfirmation>>,
}

fn random_token_id() -> Result<String, ActionError> {
    let mut bytes = [0u8; 16];
    getrandom::fill(&mut bytes).map_err(|e| ActionError::BackendError {
        message: format!("OS random generator unavailable: {e}"),
    })?;
    let hex: String = bytes.iter().map(|b| format!("{b:02x}")).collect();
    Ok(format!("CONFIRM-{hex}"))
}

/// Short, non-reusable fingerprint of a token for logs (never the full secret).
pub fn token_fingerprint(token: &str) -> String {
    let head: String = token.chars().take(14).collect();
    format!("{head}...")
}

impl ConfirmationManager {
    pub fn new() -> Self {
        Self::default()
    }

    /// Issue a new single-use token (128 random bits) bound to `action`.
    /// Expired entries are purged first; when `MAX_PENDING_CONFIRMATIONS` are pending,
    /// new tokens are refused (fail-closed).
    pub fn issue_token(
        &self,
        action: &OsAction,
        reason: impl Into<String>,
        ttl: Duration,
    ) -> Result<String, ActionError> {
        self.issue_token_with_target(action, None, None, reason, ttl)
    }

    /// Issue a new token bound to `action`, target summary, and target window identity.
    pub fn issue_token_with_target(
        &self,
        action: &OsAction,
        target_summary: Option<String>,
        target_window: Option<WindowIdentity>,
        reason: impl Into<String>,
        ttl: Duration,
    ) -> Result<String, ActionError> {
        let now_i = Instant::now();
        let mut tokens = lock(&self.tokens);
        tokens.retain(|_, p| !p.is_expired(now_i));
        if tokens.len() >= MAX_PENDING_CONFIRMATIONS {
            return Err(ActionError::PolicyBlocked {
                reason: format!(
                    "Too many pending confirmations ({MAX_PENDING_CONFIRMATIONS}); refusing to issue more"
                ),
                requires_confirmation: false,
                pending_token_id: None,
            });
        }

        let token_id = random_token_id()?;
        let ttl_std = ttl.to_std().unwrap_or_default();
        let now = Utc::now();
        let summary = target_summary.unwrap_or_else(|| action.target_summary());
        tokens.insert(
            token_id.clone(),
            PendingConfirmation {
                token_id: token_id.clone(),
                action: action.clone(),
                action_type: action.action_type().to_string(),
                target_summary: summary,
                reason: reason.into(),
                created_at: now,
                expires_at: now + ttl,
                approved: false,
                expires_instant: now_i + ttl_std,
                target_window,
            },
        );
        Ok(token_id)
    }

    fn not_found(token_id: &str) -> ActionError {
        ActionError::InvalidConfirmationToken {
            token: token_fingerprint(token_id),
            reason: "Token not found or already consumed".to_string(),
        }
    }

    /// Human approval (HUD / voice of Nero). Never expose this to the agent channel.
    pub fn approve(&self, token_id: &str) -> Result<PendingConfirmation, ActionError> {
        let mut tokens = lock(&self.tokens);
        let pending = tokens
            .get_mut(token_id)
            .ok_or_else(|| Self::not_found(token_id))?;
        if pending.is_expired(Instant::now()) {
            tokens.remove(token_id);
            return Err(ActionError::InvalidConfirmationToken {
                token: token_fingerprint(token_id),
                reason: "Token has expired".to_string(),
            });
        }
        pending.approved = true;
        Ok(pending.clone())
    }

    /// Human denial: the token is discarded.
    pub fn deny(&self, token_id: &str) -> Result<PendingConfirmation, ActionError> {
        lock(&self.tokens)
            .remove(token_id)
            .ok_or_else(|| Self::not_found(token_id))
    }

    /// Validate and consume a token for exactly `action`.
    /// Fails (without consuming) while the token is still waiting for human approval.
    pub fn validate_and_consume(
        &self,
        token_id: &str,
        action: &OsAction,
    ) -> Result<PendingConfirmation, ActionError> {
        let mut tokens = lock(&self.tokens);
        let pending = tokens
            .get(token_id)
            .ok_or_else(|| Self::not_found(token_id))?;

        if pending.is_expired(Instant::now()) {
            tokens.remove(token_id);
            return Err(ActionError::InvalidConfirmationToken {
                token: token_fingerprint(token_id),
                reason: "Token has expired".to_string(),
            });
        }

        if pending.action != *action {
            // Single attempt: a token presented for another action is burnt.
            let issued_for = pending.target_summary.clone();
            tokens.remove(token_id);
            return Err(ActionError::InvalidConfirmationToken {
                token: token_fingerprint(token_id),
                reason: format!(
                    "Token was issued for '{issued_for}', but attempted on '{}'",
                    action.target_summary()
                ),
            });
        }

        if !pending.approved {
            return Err(ActionError::InvalidConfirmationToken {
                token: token_fingerprint(token_id),
                reason: "pending human approval".to_string(),
            });
        }

        Ok(tokens.remove(token_id).expect("checked above"))
    }

    /// All currently active (unexpired) tokens.
    pub fn list_active(&self) -> Vec<PendingConfirmation> {
        let now = Instant::now();
        lock(&self.tokens)
            .values()
            .filter(|t| !t.is_expired(now))
            .cloned()
            .collect()
    }

    /// Number of stored entries (including expired ones not yet purged).
    pub fn len(&self) -> usize {
        lock(&self.tokens).len()
    }

    pub fn is_empty(&self) -> bool {
        self.len() == 0
    }

    /// Clear all tokens.
    pub fn clear(&self) {
        lock(&self.tokens).clear();
    }
}

/// Thread-safe sliding window rate limiter (monotonic clock: immune to wall-clock jumps).
#[derive(Debug)]
pub struct RateLimiter {
    pub max_per_second: u32,
    pub window_duration: std::time::Duration,
    timestamps: Mutex<VecDeque<Instant>>,
}

impl RateLimiter {
    pub fn new(max_per_second: u32) -> Self {
        Self {
            max_per_second,
            window_duration: std::time::Duration::from_secs(1),
            timestamps: Mutex::new(VecDeque::new()),
        }
    }

    /// Check if an action is allowed under rate limits and record its timestamp.
    pub fn check_and_record(&self) -> Result<(), ActionError> {
        if self.max_per_second == 0 {
            return Ok(());
        }

        let now = Instant::now();
        let mut ts = lock(&self.timestamps);
        while let Some(&t) = ts.front() {
            if now.duration_since(t) >= self.window_duration {
                ts.pop_front();
            } else {
                break;
            }
        }

        if ts.len() >= self.max_per_second as usize {
            return Err(ActionError::RateLimitExceeded {
                limit: self.max_per_second,
                window_seconds: 1,
            });
        }

        ts.push_back(now);
        Ok(())
    }

    pub fn reset(&self) {
        lock(&self.timestamps).clear();
    }
}

/// Result of the side-effect-free policy assessment shared by `evaluate` and `plan`.
#[derive(Debug, Clone, PartialEq, Eq, Default)]
pub struct Assessment {
    pub blocked: Option<String>,
    pub dangerous: Option<String>,
}

fn chords(specs: &[&str]) -> Vec<Chord> {
    specs
        .iter()
        .map(|s| parse_chord_spec(s).unwrap_or_else(|| panic!("invalid built-in chord {s}")))
        .collect()
}

fn lower_vec(items: &[&str]) -> Vec<String> {
    items.iter().map(|s| s.to_lowercase()).collect()
}

/// Extracts the trimmed executable basename (stripping Windows/POSIX path prefixes)
/// so path/whitespace obfuscation cannot bypass fail-closed denylist or self-protection checks.
fn normalize_process_basename(raw: &str) -> &str {
    raw.trim()
        .rsplit(['\\', '/'])
        .next()
        .map(str::trim)
        .unwrap_or("")
}

/// Scoped, temporary write-destination authorization for a single process executable.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ProcessWriteLease {
    pub process_name: String,
    pub expires_at: Option<Instant>,
    pub remaining_uses: Option<u32>,
}

impl ProcessWriteLease {
    /// Returns `true` while the process name is non-empty, `now < expires_at` (if bounded),
    /// and `remaining_uses > 0` (if bounded).
    pub fn is_active_at(&self, now: Instant) -> bool {
        !self.process_name.trim().is_empty()
            && self.expires_at.is_none_or(|exp| now < exp)
            && self.remaining_uses.is_none_or(|uses| uses > 0)
    }
}

/// Security policy and fail-closed safety guardrails for Windows manipulation.
#[derive(Debug, Clone)]
pub struct ActionSafetyPolicy {
    /// When true, actions are simulated without performing real desktop mutations.
    pub dry_run: bool,
    /// Chords that need human confirmation. A request is dangerous when it *contains*
    /// any of them (superset match), so extra or repeated keys cannot evade the list.
    pub denylisted_chords: Vec<Chord>,
    /// Lower-case window title substrings (complement to the process/class lists).
    pub denylisted_windows: Vec<String>,
    /// Lower-case executable names whose windows are privileged.
    pub denylisted_processes: Vec<String>,
    /// Lower-case window class names whose windows are privileged.
    pub denylisted_window_classes: Vec<String>,
    /// Extra lower-case title substrings / processes refused for *read* tools.
    pub read_denylisted_windows: Vec<String>,
    pub read_denylisted_processes: Vec<String>,
    /// Lower-case executable names explicitly allowed as destinations for write/submit/paste
    /// and element invoke/toggle actions without human confirmation. Empty by default (fail-closed).
    pub allowed_write_processes: Vec<String>,
    /// Temporary, scoped write-destination leases (bounded by expiry and/or remaining uses).
    write_leases: Arc<Mutex<Vec<ProcessWriteLease>>>,
    /// Lower-case executable names that are always hard-blocked (self-protection).
    pub hard_blocked_processes: Vec<String>,
    /// Process IDs that are always hard-blocked (current process + known child PIDs).
    /// Note: independent renamed copies of Orion in external processes remain out of scope
    /// unless their PID is registered here or their process identity cannot be read.
    pub hard_blocked_pids: HashSet<u32>,
    /// Whether input on password/credential fields needs confirmation.
    pub block_password_fields: bool,
    /// Hard block password fields (never allowed, not even with a confirmation).
    pub hard_block_passwords: bool,
    /// When true, everything not explicitly permitted is blocked.
    pub strict_allowlist: bool,
    /// Explicitly allowed action types (e.g. "focus_window", "invoke_element").
    pub allowed_action_types: HashSet<String>,
    /// Explicitly allowed hotkey chords (exact set match).
    pub allowed_hotkeys: Vec<Chord>,
    /// Confirmation token TTL.
    pub confirmation_ttl: Duration,
    /// Shared confirmation manager.
    pub confirmations: Arc<ConfirmationManager>,
    /// Rate limit per second (optional).
    pub rate_limit_per_second: Option<u32>,
    /// Shared rate limiter.
    pub rate_limiter: Arc<RateLimiter>,
}

/// Safe write/submit/paste/invoke/toggle destination processes allowed without human
/// confirmation. Empty by default (fail-closed): mutating or invoking in any other process
/// requires approval.
pub const DEFAULT_ALLOWED_WRITE_PROCESSES: &[&str] = &[];

/// Orion's own processes that must always be blocked outright (never targetable).
pub const DEFAULT_HARD_BLOCKED_PROCESSES: &[&str] = &["orion-app.exe", "orion-mcp-host.exe"];

/// Action types permitted by default. `type_text` and `click_coordinates` stay out.
pub const DEFAULT_ALLOWED_ACTION_TYPES: &[&str] = &[
    "focus_window",
    "invoke_element",
    "toggle_element",
    "set_element_value",
    "send_hotkey",
];

/// Minimal hotkey allowlist.
pub const DEFAULT_ALLOWED_HOTKEYS: &[&str] = &[
    "Ctrl+C",
    "Ctrl+V",
    "Ctrl+X",
    "Ctrl+A",
    "Ctrl+F",
    "Tab",
    "Shift+Tab",
    "Enter",
    "Escape",
    "Up",
    "Down",
    "Left",
    "Right",
    "Home",
    "End",
    "PageUp",
    "PageDown",
];

/// Terminal processes already vetoed on reads and privileged actions.
pub const DENYLISTED_TERMINAL_PROCESSES: &[&str] = &[
    "cmd.exe",
    "powershell.exe",
    "pwsh.exe",
    "windowsterminal.exe",
    "conhost.exe",
    "openconsole.exe",
];

/// Interactive terminal/IDE hosts where `Ctrl+C` sends SIGINT and must require confirmation.
pub const INTERACTIVE_TERMINAL_PROCESSES: &[&str] = &[
    "code.exe",
    "code - insiders.exe",
    "antigravity.exe",
    "cursor.exe",
    "windsurf.exe",
    "codium.exe",
    "vscodium.exe",
    "mintty.exe",
    "alacritty.exe",
    "wezterm-gui.exe",
    "wezterm.exe",
    "wt.exe",
    "tabby.exe",
    "hyper.exe",
    "kitty.exe",
    "rio.exe",
    "warp.exe",
    "conemu.exe",
    "conemu64.exe",
    "git-bash.exe",
    "bash.exe",
    "wsl.exe",
    "putty.exe",
    "mobaxterm.exe",
    "idea64.exe",
    "pycharm64.exe",
    "webstorm64.exe",
    "clion64.exe",
    "rustrover64.exe",
    "goland64.exe",
    "rider64.exe",
];

/// Window classes belonging to terminal hosts.
pub const TERMINAL_WINDOW_CLASSES: &[&str] = &[
    "consolewindowclass",
    "cascadia_hosting_window_class",
    "mintty",
    "org.wezfurlong.wezterm",
];

/// Password manager executables blocked on both reads/copies and privileged actions.
pub const PASSWORD_MANAGER_PROCESSES: &[&str] = &[
    "keepass.exe",
    "keepassxc.exe",
    "passwordsafe.exe",
    "pwsafe.exe",
    "1password.exe",
    "bitwarden.exe",
    "dashlane.exe",
    "enpass.exe",
    "protonpass.exe",
    "proton pass.exe",
    "nordpass.exe",
    "keeperpasswordmanager.exe",
    "lastapp.exe",
    "lastpass.exe",
    "roboform.exe",
    "keeweb.exe",
];

/// Chords that require a human confirmation. `Win` alone covers every Win+X chord.
pub const DEFAULT_DENYLISTED_CHORDS: &[&str] = &[
    "Win",
    "Alt+F4",
    "Ctrl+Alt+Delete",
    "Ctrl+Shift+Escape",
    "Ctrl+Escape",
    "Alt+Tab",
    "Alt+Escape",
    "Ctrl+W",
    "Ctrl+Q",
    "Alt+Space",
    "Ctrl+Alt+End",
    "Ctrl+Shift+Enter",
    "PrintScreen",
];

impl Default for ActionSafetyPolicy {
    fn default() -> Self {
        let rate_limit = 5;
        let mut deny_procs = vec![
            "taskmgr.exe",
            "regedit.exe",
            "consent.exe",
            "credentialuibroker.exe",
            "mmc.exe",
        ];
        deny_procs.extend_from_slice(DENYLISTED_TERMINAL_PROCESSES);
        deny_procs.extend_from_slice(PASSWORD_MANAGER_PROCESSES);
        Self {
            dry_run: true, // Default to safe DryRun mode!
            denylisted_chords: chords(DEFAULT_DENYLISTED_CHORDS),
            denylisted_windows: lower_vec(&[
                "user account control",
                "control de cuentas de usuario",
                "windows security",
                "seguridad de windows",
                "credential manager",
                "administrador de credenciales",
                "task manager",
                "administrador de tareas",
                "registry editor",
                "editor del registro",
                "command prompt",
                "símbolo del sistema",
                "powershell",
                "windows terminal",
                "services",
                "servicios",
            ]),
            denylisted_processes: lower_vec(&deny_procs),
            denylisted_window_classes: lower_vec(&[
                "consolewindowclass",
                "cascadia_hosting_window_class",
                "credential dialog xaml host",
            ]),
            read_denylisted_windows: lower_vec(&[
                "historial del portapapeles",
                "clipboard history",
            ]),
            read_denylisted_processes: lower_vec(&["textinputhost.exe", "keepass.exe"]),
            allowed_write_processes: lower_vec(DEFAULT_ALLOWED_WRITE_PROCESSES),
            write_leases: Arc::new(Mutex::new(Vec::new())),
            hard_blocked_processes: lower_vec(DEFAULT_HARD_BLOCKED_PROCESSES),
            hard_blocked_pids: HashSet::from([std::process::id()]),
            block_password_fields: true,
            hard_block_passwords: true,
            strict_allowlist: true,
            allowed_action_types: DEFAULT_ALLOWED_ACTION_TYPES
                .iter()
                .map(|s| s.to_string())
                .collect(),
            allowed_hotkeys: chords(DEFAULT_ALLOWED_HOTKEYS),
            confirmation_ttl: Duration::seconds(60),
            confirmations: Arc::new(ConfirmationManager::new()),
            rate_limit_per_second: Some(rate_limit),
            rate_limiter: Arc::new(RateLimiter::new(rate_limit)),
        }
    }
}

impl ActionSafetyPolicy {
    /// Construct a policy with explicit dry_run setting.
    pub fn with_dry_run(dry_run: bool) -> Self {
        Self {
            dry_run,
            ..Default::default()
        }
    }

    /// Builder: hard blocking on password fields (no confirmation bypass).
    pub fn with_hard_block_passwords(mut self, hard_block: bool) -> Self {
        self.hard_block_passwords = hard_block;
        self
    }

    /// Builder: strict allowlist of action types (everything else is denied).
    pub fn with_strict_allowlist(mut self, allowed_types: &[&str]) -> Self {
        self.strict_allowlist = true;
        self.allowed_action_types = allowed_types.iter().map(|s| s.to_string()).collect();
        self
    }

    /// Builder: replace the hotkey allowlist (`"Ctrl+C"` style specs; invalid ones ignored).
    pub fn with_allowed_hotkeys(mut self, specs: &[&str]) -> Self {
        self.allowed_hotkeys = specs.iter().filter_map(|s| parse_chord_spec(s)).collect();
        self
    }

    /// Builder: set explicit safe destination processes for write/submit/paste/invoke/toggle actions.
    pub fn with_allowed_write_processes(mut self, processes: &[&str]) -> Self {
        self.allowed_write_processes = lower_vec(processes);
        self
    }

    /// Replaces the static write-destination allowlist in place (normalized lowercase, non-empty).
    pub fn set_allowed_write_processes(&mut self, processes: impl IntoIterator<Item = String>) {
        self.allowed_write_processes = processes
            .into_iter()
            .map(|s| s.trim().to_lowercase())
            .filter(|s| !s.is_empty())
            .collect();
    }

    /// Grants a temporary write-destination lease for one process executable.
    pub fn grant_lease(&self, mut lease: ProcessWriteLease) {
        let normalized = lease.process_name.trim().to_lowercase();
        if normalized.is_empty() || lease.remaining_uses == Some(0) {
            return;
        }
        lease.process_name = normalized;
        lock(&self.write_leases).push(lease);
    }

    /// Immediately revokes all active write-destination leases (e.g. emergency lockdown).
    pub fn revoke_all_leases(&self) {
        lock(&self.write_leases).clear();
    }

    /// Prunes expired or exhausted leases relative to `now`.
    pub fn prune_expired_leases(&self, now: Instant) {
        lock(&self.write_leases).retain(|l| l.is_active_at(now));
    }

    /// Prunes expired/exhausted leases at `now` and returns a snapshot of active leases.
    pub fn active_leases_at(&self, now: Instant) -> Vec<ProcessWriteLease> {
        let mut leases = lock(&self.write_leases);
        leases.retain(|l| l.is_active_at(now));
        leases.clone()
    }

    fn has_active_lease_at(&self, proc_lower: &str, now: Instant) -> bool {
        let mut leases = lock(&self.write_leases);
        leases.retain(|l| l.is_active_at(now));
        leases
            .iter()
            .any(|l| l.process_name.eq_ignore_ascii_case(proc_lower))
    }

    fn consume_lease_at(&self, proc_lower: &str, now: Instant) -> bool {
        let mut leases = lock(&self.write_leases);
        leases.retain(|l| l.is_active_at(now));
        let Some(idx) = leases
            .iter()
            .position(|l| l.process_name.eq_ignore_ascii_case(proc_lower))
        else {
            return false;
        };
        if let Some(uses) = leases[idx].remaining_uses.as_mut() {
            *uses = uses.saturating_sub(1);
            if *uses == 0 {
                leases.remove(idx);
            }
        }
        true
    }

    /// Builder: register additional hard-blocked PIDs (e.g. known child processes of Orion).
    pub fn with_hard_blocked_pids(mut self, pids: &[u32]) -> Self {
        self.hard_blocked_pids
            .extend(pids.iter().copied().filter(|&pid| pid != 0));
        self
    }

    /// Builder: rate limiting per second.
    pub fn with_rate_limit(mut self, max_per_second: u32) -> Self {
        self.rate_limit_per_second = Some(max_per_second);
        self.rate_limiter = Arc::new(RateLimiter::new(max_per_second));
        self
    }

    /// Builder: disable rate limiting.
    pub fn without_rate_limit(mut self) -> Self {
        self.rate_limit_per_second = None;
        self.rate_limiter = Arc::new(RateLimiter::new(0));
        self
    }

    /// Canonical key name of a raw alias (see `crate::keys`).
    pub fn normalize_key(k: &str) -> Option<&'static str> {
        crate::keys::canonical_key(k)
    }

    /// Normalize a chord into its canonical set (`Err` for unknown keys).
    pub fn normalize_chord(keys: &[String]) -> Result<Chord, String> {
        parse_chord(keys)
    }

    /// Dangerous when the requested chord contains any denylisted chord (superset match).
    /// Unknown keys are reported as dangerous too (the policy blocks them anyway).
    pub fn is_dangerous_hotkey(&self, keys: &[String]) -> Option<String> {
        match parse_chord(keys) {
            Err(e) => Some(e),
            Ok(chord) => self.dangerous_chord(&chord),
        }
    }

    fn dangerous_chord(&self, chord: &Chord) -> Option<String> {
        self.denylisted_chords
            .iter()
            .find(|deny| deny.is_subset(chord))
            .map(|deny| {
                format!(
                    "Dangerous hotkey chord [{}] contains denylisted [{}]",
                    chord_to_string(chord),
                    chord_to_string(deny)
                )
            })
    }

    fn title_denied(&self, title: &str, extra: &[String]) -> Option<String> {
        let lower = title.to_lowercase();
        if lower.trim().is_empty() {
            return None;
        }
        self.denylisted_windows
            .iter()
            .chain(extra.iter())
            .find(|d| lower.contains(d.as_str()))
            .map(|d| {
                format!("Window title '{lower}' matches privileged / UAC denylist substring '{d}'")
            })
    }

    fn identity_danger(
        &self,
        w: &WindowIdentity,
        extra_titles: &[String],
        read: bool,
    ) -> Option<String> {
        let proc_trimmed = normalize_process_basename(&w.process_name);
        let deny_process = self.denylisted_processes.iter().chain(if read {
            self.read_denylisted_processes.iter()
        } else {
            [].iter()
        });
        for p in deny_process {
            if !proc_trimmed.is_empty() && proc_trimmed.eq_ignore_ascii_case(p) {
                let process = proc_trimmed.to_lowercase();
                return Some(format!("Window process '{process}' is privileged"));
            }
        }
        let class_trimmed = w.class_name.trim();
        if !class_trimmed.is_empty()
            && self
                .denylisted_window_classes
                .iter()
                .any(|c| class_trimmed.eq_ignore_ascii_case(c))
        {
            let class = class_trimmed.to_lowercase();
            return Some(format!("Window class '{class}' is privileged"));
        }
        let title = w.title.trim().to_lowercase();
        if class_trimmed.eq_ignore_ascii_case("#32770") && (title == "run" || title == "ejecutar") {
            return Some("Run dialog is privileged".to_string());
        }
        if let Some(r) = self.title_denied(&w.title, extra_titles) {
            return Some(r);
        }
        if w.hwnd != 0 && proc_trimmed.is_empty() {
            return Some(format!(
                "Process identity of window 0x{:X} is unavailable",
                w.hwnd
            ));
        }
        None
    }

    fn identity_is_terminal(w: &WindowIdentity) -> bool {
        let proc_trimmed = normalize_process_basename(&w.process_name);
        if !proc_trimmed.is_empty()
            && (DENYLISTED_TERMINAL_PROCESSES
                .iter()
                .any(|p| proc_trimmed.eq_ignore_ascii_case(p))
                || INTERACTIVE_TERMINAL_PROCESSES
                    .iter()
                    .any(|p| proc_trimmed.eq_ignore_ascii_case(p)))
        {
            return true;
        }
        let class_trimmed = w.class_name.trim();
        !class_trimmed.is_empty()
            && TERMINAL_WINDOW_CLASSES
                .iter()
                .any(|c| class_trimmed.eq_ignore_ascii_case(c))
    }

    fn is_terminal_window(&self, resolved: &ResolvedTarget) -> bool {
        resolved
            .window
            .as_ref()
            .is_some_and(Self::identity_is_terminal)
            || resolved
                .owner_windows
                .iter()
                .any(Self::identity_is_terminal)
    }

    /// Privileged-window check on the resolved identity (process, class, title) and its
    /// `GW_OWNER` chain, with the requested title as a complement when nothing resolved.
    fn window_danger(
        &self,
        target: Option<&WindowTarget>,
        resolved: &ResolvedTarget,
        read: bool,
    ) -> Option<String> {
        let extra_titles: &[String] = if read {
            &self.read_denylisted_windows
        } else {
            &[]
        };
        if let Some(w) = &resolved.window {
            if let Some(r) = self.identity_danger(w, extra_titles, read) {
                return Some(r);
            }
            for owner in &resolved.owner_windows {
                if let Some(r) = self.identity_danger(owner, extra_titles, read) {
                    return Some(format!("Owner window of 0x{:X}: {r}", w.hwnd));
                }
            }
            return None;
        }
        match target {
            Some(WindowTarget::Title(t)) | Some(WindowTarget::TitleContains(t)) => {
                self.title_denied(t, extra_titles)
            }
            _ => None,
        }
    }

    fn unreadable_title_denied(&self, title: &str) -> Option<String> {
        let lower = title.to_lowercase();
        if lower.trim().is_empty() {
            return None;
        }
        self.read_denylisted_windows
            .iter()
            .find(|d| lower.contains(d.as_str()))
            .map(|d| {
                format!(
                    "Unreadable window title '{lower}' matches read-denylist substring '{d}' (non-actionable)"
                )
            })
    }

    fn unreadable_identity_danger(&self, w: &WindowIdentity) -> Option<String> {
        let proc_trimmed = normalize_process_basename(&w.process_name);
        if !proc_trimmed.is_empty()
            && (PASSWORD_MANAGER_PROCESSES
                .iter()
                .any(|p| proc_trimmed.eq_ignore_ascii_case(p))
                || self
                    .read_denylisted_processes
                    .iter()
                    .any(|p| proc_trimmed.eq_ignore_ascii_case(p)))
        {
            let process = proc_trimmed.to_lowercase();
            return Some(format!(
                "Unreadable window process '{process}' is non-actionable"
            ));
        }
        self.unreadable_title_denied(&w.title)
    }

    /// Narrow check for password managers and read-denylisted windows/processes:
    /// unreadable targets are non-actionable (except `FocusWindow`).
    fn unreadable_danger(
        &self,
        target: Option<&WindowTarget>,
        resolved: &ResolvedTarget,
    ) -> Option<String> {
        if let Some(w) = &resolved.window {
            if let Some(r) = self.unreadable_identity_danger(w) {
                return Some(r);
            }
            for owner in &resolved.owner_windows {
                if let Some(r) = self.unreadable_identity_danger(owner) {
                    return Some(format!("Owner window of 0x{:X}: {r}", w.hwnd));
                }
            }
            return None;
        }
        match target {
            Some(WindowTarget::Title(t)) | Some(WindowTarget::TitleContains(t)) => {
                self.unreadable_title_denied(t)
            }
            _ => None,
        }
    }

    /// Check if a requested window title matches the privileged title denylist.
    pub fn is_dangerous_window(
        &self,
        window: Option<&WindowTarget>,
        detected_title: Option<&str>,
    ) -> Option<String> {
        if let Some(t) = detected_title {
            return self.title_denied(t, &[]);
        }
        self.window_danger(window, &ResolvedTarget::default(), false)
    }

    fn element_empty(target: &ElementTarget) -> bool {
        match target {
            ElementTarget::AutomationId(id) => id.trim().is_empty(),
            ElementTarget::Name(name) => name.trim().is_empty(),
            ElementTarget::Selector {
                automation_id,
                name,
                ..
            } => {
                automation_id.as_deref().is_none_or(|s| s.trim().is_empty())
                    && name.as_deref().is_none_or(|s| s.trim().is_empty())
            }
        }
    }

    fn validate_window_target(target: &WindowTarget) -> Option<String> {
        match target {
            WindowTarget::Title(t) if t.trim().is_empty() => {
                Some("Empty window target title is not permitted".into())
            }
            WindowTarget::TitleContains(sub) if sub.trim().is_empty() => {
                Some("Empty window target substring is not permitted".into())
            }
            WindowTarget::Hwnd(h) if *h <= 0 => {
                Some("Invalid window handle (hwnd <= 0) is not permitted".into())
            }
            _ => None,
        }
    }

    fn hard_blocked_window(&self, resolved: &ResolvedTarget) -> Option<String> {
        let w = resolved.window.as_ref()?;
        if w.process_id != 0
            && (w.process_id == std::process::id()
                || self.hard_blocked_pids.contains(&w.process_id))
        {
            return Some(format!(
                "Self-protection: targeting Orion or protected child process (pid {}) is permanently blocked",
                w.process_id
            ));
        }
        let proc_trimmed = normalize_process_basename(&w.process_name);
        if (w.hwnd != 0 || w.process_id != 0) && proc_trimmed.is_empty() {
            return Some(format!(
                "Process identity of window 0x{:X} is unavailable (fail-closed block)",
                w.hwnd
            ));
        }
        let proc_lower = proc_trimmed.to_lowercase();
        if !proc_lower.is_empty()
            && self
                .hard_blocked_processes
                .iter()
                .any(|p| p.eq_ignore_ascii_case(&proc_lower))
        {
            return Some(format!(
                "Self-protection: Orion process '{proc_lower}' is permanently blocked"
            ));
        }
        None
    }

    fn write_destination_danger_at(
        &self,
        resolved: &ResolvedTarget,
        what: &str,
        now: Instant,
    ) -> (Option<String>, Option<String>) {
        let Some(w) = &resolved.window else {
            return (
                Some(format!(
                    "{what} requires human confirmation: target window/process is unknown"
                )),
                None,
            );
        };
        let proc_lower = w.process_name.trim().to_lowercase();
        if proc_lower.is_empty() {
            return (
                Some(format!(
                    "{what} requires human confirmation: target process identity is unknown"
                )),
                None,
            );
        }
        if self
            .allowed_write_processes
            .iter()
            .any(|p| p.eq_ignore_ascii_case(&proc_lower))
        {
            return (None, None);
        }
        if self.has_active_lease_at(&proc_lower, now) {
            return (None, Some(proc_lower));
        }
        (
            Some(format!(
                "{what} to non-allowlisted process '{proc_lower}' requires human confirmation"
            )),
            None,
        )
    }

    fn password_rule(&self, what: &str) -> Assessment {
        if self.hard_block_passwords {
            Assessment {
                blocked: Some(format!(
                    "Total block on password/credential fields (IsPassword) is enforced: {what}"
                )),
                dangerous: None,
            }
        } else if self.block_password_fields {
            Assessment {
                blocked: None,
                dangerous: Some(format!("{what} is a password/credential field")),
            }
        } else {
            Assessment::default()
        }
    }

    /// Side-effect-free assessment shared by `evaluate` and `plan`
    /// (consumes neither rate limit nor tokens nor leases).
    pub fn assess(&self, action: &OsAction, resolved: &ResolvedTarget) -> Assessment {
        self.assess_internal(action, resolved, Instant::now()).0
    }

    fn assess_internal(
        &self,
        action: &OsAction,
        resolved: &ResolvedTarget,
        now: Instant,
    ) -> (Assessment, Option<String>) {
        let blocked = |r: String| {
            (
                Assessment {
                    blocked: Some(r),
                    dangerous: None,
                },
                None,
            )
        };

        if self.strict_allowlist && !self.allowed_action_types.contains(action.action_type()) {
            return blocked(format!(
                "Action '{}' is not explicitly permitted under fail-closed allowlist policy",
                action.action_type()
            ));
        }
        if let Some(e) = &resolved.probe_error {
            return blocked(format!("Target security facts could not be verified: {e}"));
        }
        if let Some(reason) = self.hard_blocked_window(resolved) {
            return blocked(reason);
        }
        let unreadable_target = match action {
            OsAction::FocusWindow { .. } => None,
            OsAction::InvokeElement { window, .. }
            | OsAction::ToggleElement { window, .. }
            | OsAction::SetElementValue { window, .. }
            | OsAction::TypeText { window, .. }
            | OsAction::ClickCoordinates { window, .. } => Some(window.as_ref()),
            OsAction::SendHotkey { .. } => Some(None),
        };
        if let Some(target) = unreadable_target
            && let Some(reason) = self.unreadable_danger(target, resolved)
        {
            return blocked(reason);
        }

        let mut dangerous: Option<String> = None;
        let mut lease_proc: Option<String> = None;
        let mut flag = |r: Option<String>| {
            if dangerous.is_none() {
                dangerous = r;
            }
        };
        let mut check_write_dest = |what: &str| {
            let (danger, used_lease) = self.write_destination_danger_at(resolved, what, now);
            if used_lease.is_some() {
                lease_proc = used_lease;
            }
            danger
        };

        match action {
            OsAction::SendHotkey { keys } => {
                let chord = match parse_chord(keys) {
                    Ok(c) => c,
                    Err(e) => return blocked(e),
                };
                if resolved.window.is_none() {
                    return blocked(
                        "No foreground window resolved for SendHotkey (fail-closed block)"
                            .to_string(),
                    );
                }
                if let Some(r) = self.dangerous_chord(&chord) {
                    flag(Some(r));
                } else if self.strict_allowlist && !self.allowed_hotkeys.contains(&chord) {
                    return blocked(format!(
                        "Hotkey chord [{}] is not in the explicit allowlist",
                        chord_to_string(&chord)
                    ));
                }
                if is_copy_chord(&chord)
                    && let Some(r) = self.window_danger(None, resolved, true)
                {
                    return blocked(r);
                }
                let is_sigint = chord.len() == 2
                    && chord.contains("CTRL")
                    && chord.contains("C")
                    && self.is_terminal_window(resolved);
                if is_paste_or_write_chord(&chord) {
                    if resolved.element_is_password.unwrap_or(true) {
                        let rule = self.password_rule("Focused element");
                        if rule.blocked.is_some() {
                            return (rule, None);
                        }
                        flag(rule.dangerous);
                    }
                    flag(check_write_dest(&format!(
                        "Hotkey [{}]",
                        chord_to_string(&chord)
                    )));
                } else if is_sigint || !is_innocuous_chord(&chord) {
                    // Fail-closed: Ctrl+C in terminals sends SIGINT; navigation/state chords
                    // and any other non-innocuous chord mutate state and require destination
                    // confirmation.
                    flag(check_write_dest(&format!(
                        "Hotkey [{}]",
                        chord_to_string(&chord)
                    )));
                }
                // Keyboard input lands in the foreground window.
                flag(self.window_danger(None, resolved, false));
            }
            OsAction::FocusWindow { target } => {
                if let Some(reason) = Self::validate_window_target(target) {
                    return blocked(reason);
                }
                flag(self.window_danger(Some(target), resolved, false));
            }
            OsAction::InvokeElement { target, window }
            | OsAction::ToggleElement { target, window } => {
                if Self::element_empty(target) {
                    return blocked("Empty element automation_id/name is not permitted".into());
                }
                let Some(window) = window else {
                    return blocked(
                        "An explicit window is required (desktop-wide element search is refused)"
                            .into(),
                    );
                };
                if let Some(reason) = Self::validate_window_target(window) {
                    return blocked(reason);
                }
                flag(self.window_danger(Some(window), resolved, false));
                let target_str = target.to_string().to_lowercase();
                if ["uac", "elevate", "runas", "administrator", "administrador"]
                    .iter()
                    .any(|w| target_str.contains(w))
                {
                    flag(Some(format!(
                        "Target element '{target}' appears to invoke privilege escalation"
                    )));
                }
                flag(check_write_dest(action.action_type()));
            }
            OsAction::SetElementValue {
                target,
                value,
                is_password,
                window,
            } => {
                if Self::element_empty(target) {
                    return blocked("Empty element automation_id/name is not permitted".into());
                }
                let Some(window) = window else {
                    return blocked(
                        "An explicit window is required (desktop-wide element search is refused)"
                            .into(),
                    );
                };
                if let Some(reason) = Self::validate_window_target(window) {
                    return blocked(reason);
                }
                if value.chars().count() > MAX_TEXT_CHARS {
                    return blocked(format!("Value exceeds {MAX_TEXT_CHARS} characters"));
                }
                // Caller flag OR the IsPassword read from UIA; unknown = password.
                if *is_password || resolved.element_is_password.unwrap_or(true) {
                    let rule = self.password_rule(&format!("Element target '{target}'"));
                    if rule.blocked.is_some() {
                        return (rule, None);
                    }
                    flag(rule.dangerous);
                }
                flag(self.window_danger(Some(window), resolved, false));
                flag(check_write_dest("SetElementValue"));
            }
            OsAction::TypeText { text, window } => {
                if text.is_empty() {
                    return blocked("Typing empty text is not permitted".into());
                }
                if text.chars().count() > MAX_TEXT_CHARS {
                    return blocked(format!("Text exceeds {MAX_TEXT_CHARS} characters"));
                }
                if text.chars().any(|c| c.is_control() && c != '\t') {
                    return blocked("Control characters (other than tab) are not permitted".into());
                }
                if let Some(w) = window
                    && let Some(reason) = Self::validate_window_target(w)
                {
                    return blocked(reason);
                }
                if resolved.element_is_password.unwrap_or(true) {
                    let rule = self.password_rule("Focused element");
                    if rule.blocked.is_some() {
                        return (rule, None);
                    }
                    flag(rule.dangerous);
                }
                flag(self.window_danger(window.as_ref(), resolved, false));
                flag(check_write_dest("TypeText"));
            }
            OsAction::ClickCoordinates { x, y, window, .. } => {
                let valid =
                    |v: f64| v.is_finite() && v.fract() == 0.0 && (-32768.0..=65535.0).contains(&v);
                if !valid(*x) || !valid(*y) {
                    return blocked(format!(
                        "Invalid or out-of-bounds click coordinates (integer pixels required): ({x}, {y})"
                    ));
                }
                if let Some(w) = window
                    && let Some(reason) = Self::validate_window_target(w)
                {
                    return blocked(reason);
                }
                if resolved.element_is_password.unwrap_or(true) {
                    let rule = self.password_rule("Element under the click point");
                    if rule.blocked.is_some() {
                        return (rule, None);
                    }
                    flag(rule.dangerous);
                }
                flag(self.window_danger(window.as_ref(), resolved, false));
                flag(check_write_dest("ClickCoordinates"));
            }
        }

        (
            Assessment {
                blocked: None,
                dangerous,
            },
            lease_proc,
        )
    }

    /// Evaluate an action. Dangerous actions need a token that a human approved out-of-band.
    pub fn evaluate(
        &self,
        action: &OsAction,
        resolved: &ResolvedTarget,
        confirmation_token: Option<&str>,
    ) -> Result<PolicyDecision, ActionError> {
        self.evaluate_at(action, resolved, confirmation_token, Instant::now())
    }

    /// Evaluate an action at an explicit monotonic timestamp `now` (consuming bounded write leases
    /// only when permitted for execution).
    pub fn evaluate_at(
        &self,
        action: &OsAction,
        resolved: &ResolvedTarget,
        confirmation_token: Option<&str>,
        now: Instant,
    ) -> Result<PolicyDecision, ActionError> {
        // 1. Rate limiter (fail-closed against flooding)
        self.rate_limiter.check_and_record()?;

        // 2. Shared assessment
        let (assessment, lease_proc) = self.assess_internal(action, resolved, now);
        if let Some(reason) = assessment.blocked {
            return Ok(PolicyDecision::Blocked { reason });
        }

        // 3. Dangerous: a human-approved token bound to this exact action is required
        let needs_token = assessment.dangerous.is_some();
        if needs_token || confirmation_token.is_some() {
            match confirmation_token {
                Some(token) => {
                    let pending = self.confirmations.validate_and_consume(token, action)?;
                    // Compare the Options: a token approved with no window (`None`) must
                    // not act on a window that appeared afterwards.
                    if pending.target_window != resolved.window {
                        let describe = |w: Option<&WindowIdentity>| {
                            w.map(format_window_identity)
                                .unwrap_or_else(|| "none".to_string())
                        };
                        let curr_desc = describe(resolved.window.as_ref());
                        let exp_desc = describe(pending.target_window.as_ref());
                        return Ok(PolicyDecision::Blocked {
                            reason: format!(
                                "Target window changed from approved window (foreground drift detected: expected {exp_desc}, got {curr_desc})"
                            ),
                        });
                    }
                }
                None => {
                    let reason = assessment
                        .dangerous
                        .expect("needs_token is true when confirmation_token is None");
                    let target_summary = action_target_summary(action, resolved.window.as_ref());
                    let token_id = match self.confirmations.issue_token_with_target(
                        action,
                        Some(target_summary),
                        resolved.window.clone(),
                        reason.clone(),
                        self.confirmation_ttl,
                    ) {
                        Ok(t) => t,
                        Err(ActionError::PolicyBlocked { reason, .. }) => {
                            return Ok(PolicyDecision::Blocked { reason });
                        }
                        Err(e) => return Err(e),
                    };
                    return Ok(PolicyDecision::RequiresConfirmation {
                        reason,
                        pending_token_id: token_id,
                    });
                }
            }
        }

        // 4. DryRun
        if self.dry_run {
            return Ok(PolicyDecision::DryRunSimulated {
                summary: format!("DryRun: would execute {}", action.target_summary()),
            });
        }

        // 5. Consume active write lease if execution relied on one (fail-closed if it vanished)
        if let Some(proc_lower) = lease_proc
            && !self.consume_lease_at(&proc_lower, now)
        {
            return Ok(PolicyDecision::Blocked {
                reason: format!(
                    "Scoped write lease for '{proc_lower}' expired or was exhausted before execution"
                ),
            });
        }

        Ok(PolicyDecision::Allowed)
    }

    /// Evaluates an action and consumes an active `ProcessWriteLease` if permitted at `now`.
    pub fn evaluate_and_consume(
        &self,
        action: &OsAction,
        resolved: &ResolvedTarget,
        confirmation_token: Option<&str>,
        now: Instant,
    ) -> Result<PolicyDecision, ActionError> {
        self.evaluate_at(action, resolved, confirmation_token, now)
    }

    /// Policy for read tools (`os_list_windows`, `os_inspect_ui_tree`, `os_find_elements`):
    /// rate limit plus privileged / clipboard-history windows. Reads are never confirmable.
    pub fn evaluate_read(
        &self,
        kind: &str,
        resolved: &ResolvedTarget,
    ) -> Result<PolicyDecision, ActionError> {
        self.rate_limiter.check_and_record()?;
        if let Some(e) = &resolved.probe_error {
            return Ok(PolicyDecision::Blocked {
                reason: format!("{kind}: target window could not be verified: {e}"),
            });
        }
        if let Some(reason) = self.hard_blocked_window(resolved) {
            return Ok(PolicyDecision::Blocked {
                reason: format!("{kind} refused: {reason}"),
            });
        }
        if let Some(reason) = self.window_danger(None, resolved, true) {
            return Ok(PolicyDecision::Blocked {
                reason: format!("{kind} refused: {reason}"),
            });
        }
        Ok(PolicyDecision::Allowed)
    }

    /// Preview plan built from the same `assess` as `evaluate`.
    pub fn plan(&self, action: &OsAction, resolved: &ResolvedTarget) -> ActionPlan {
        let a = self.assess(action, resolved);
        let blocked = a.blocked.is_some();
        let requires_confirmation = !blocked && a.dangerous.is_some();
        let target_summary = action_target_summary(action, resolved.window.as_ref());
        ActionPlan {
            action_type: action.action_type().to_string(),
            summary: format!("{}: {}", action.action_type(), target_summary),
            target_description: target_summary,
            is_dangerous: blocked || requires_confirmation,
            requires_confirmation,
            blocked,
            safety_reason: a.blocked.or(a.dangerous),
        }
    }
}

/// Clipboard-copy chords (`Ctrl+C`, `Ctrl+Insert`, and the cuts `Ctrl+X`, `Shift+Delete`),
/// governed as reads.
pub(crate) fn is_copy_chord(chord: &Chord) -> bool {
    chord.len() == 2
        && ((chord.contains("CTRL")
            && (chord.contains("C") || chord.contains("INSERT") || chord.contains("X")))
            || (chord.contains("SHIFT") && chord.contains("DELETE")))
}

/// Chords that are purely non-mutating (read-only clipboard copy, select-all, find, cancel).
/// Any chord outside this catalog mutates focus/selection/controls/state and goes through
/// `write_destination_danger`.
pub(crate) fn is_innocuous_chord(chord: &Chord) -> bool {
    matches!(chord.len(), 1 | 2)
        && ((chord.len() == 2
            && chord.contains("CTRL")
            && (chord.contains("C")
                || chord.contains("INSERT")
                || chord.contains("A")
                || chord.contains("F")))
            || (chord.len() == 1 && chord.contains("ESCAPE")))
}

/// Chords that paste, write, edit, or submit/execute in the target window.
pub(crate) fn is_paste_or_write_chord(chord: &Chord) -> bool {
    if chord.contains("ENTER")
        || chord.contains("F5")
        || (chord.contains("CTRL")
            && (chord.contains("V")
                || chord.contains("X")
                || chord.contains("Z")
                || chord.contains("Y")))
        || (chord.contains("SHIFT") && chord.contains("INSERT"))
        // Ctrl+M (CR) and Ctrl+J (LF) submit in terminals; Ctrl+H deletes; Ctrl+K/Ctrl+D/Ctrl+U kill/EOF/line-kill.
        || (chord.contains("CTRL")
            && (chord.contains("M")
                || chord.contains("J")
                || chord.contains("H")
                || chord.contains("K")
                || chord.contains("D")
                || chord.contains("U")))
        || chord.contains("BACKSPACE")
        || chord.contains("DELETE")
        || chord.contains("SPACE")
        // Alt+letter / Alt+digit triggers menu mnemonics / command execution.
        || (chord.contains("ALT")
            && chord
                .iter()
                .any(|k| k.len() == 1 && k.as_bytes()[0].is_ascii_alphanumeric()))
    {
        return true;
    }
    let has_cmd_mod = chord.contains("CTRL") || chord.contains("ALT") || chord.contains("WIN");
    !has_cmd_mod
        && chord
            .iter()
            .any(|k| k.len() == 1 && k.as_bytes()[0].is_ascii_alphanumeric())
}

/// Convenience helper for raw key slices (`SendHotkey`).
pub(crate) fn is_paste_or_write_keys(keys: &[String]) -> bool {
    parse_chord(keys).is_ok_and(|c| is_paste_or_write_chord(&c))
}
