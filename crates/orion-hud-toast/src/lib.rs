//! # Orion HUD Toast — Pure Model
//!
//! Pure data model, FIFO queue, TTL expiration (fail-closed), cooldowns,
//! and stack layout calculations for native desktop toast notifications.

use std::sync::atomic::{AtomicU64, Ordering};
use std::time::{Duration, Instant};

static NEXT_TOAST_ID: AtomicU64 = AtomicU64::new(1);

/// Unique identifier for a toast notification.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, PartialOrd, Ord)]
pub struct ToastId(pub u64);

impl ToastId {
    /// Generates a fresh unique ToastId.
    pub fn next() -> Self {
        Self(NEXT_TOAST_ID.fetch_add(1, Ordering::Relaxed))
    }
}

/// Category / Kind of Toast Notification.
#[derive(Debug, Clone, PartialEq)]
pub enum ToastKind {
    /// OS human approval required. Holds only the non-reusable fingerprint, never the raw token.
    OsApproval {
        token_fingerprint: String,
        action_summary: String,
        process: String,
        ttl: Duration,
    },
    /// GPU power telemetry spike alert.
    PowerSpike {
        watts: f32,
        cap_w: f32,
        gpu_name: Option<String>,
    },
    /// General system or bridge information notification.
    Info { title: String, body: String },
}

impl ToastKind {
    /// Computes the deduplication key for this toast.
    pub fn dedupe_key(&self) -> String {
        match self {
            Self::OsApproval {
                token_fingerprint, ..
            } => format!("approval:{token_fingerprint}"),
            Self::PowerSpike { .. } => "power_spike".to_string(),
            Self::Info { title, body } => format!("info:{title}:{body}"),
        }
    }

    /// Default time-to-live for this toast kind.
    pub fn default_ttl(&self) -> Duration {
        match self {
            Self::OsApproval { ttl, .. } => *ttl,
            Self::PowerSpike { .. } => Duration::from_secs(12),
            Self::Info { .. } => Duration::from_secs(8),
        }
    }
}

impl std::fmt::Display for ToastKind {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        match self {
            Self::OsApproval {
                token_fingerprint,
                action_summary,
                process,
                ..
            } => {
                write!(
                    f,
                    "OsApproval[{process}: {action_summary} ({token_fingerprint})]"
                )
            }
            Self::PowerSpike { watts, cap_w, .. } => {
                write!(f, "PowerSpike[{watts:.1}W / {cap_w:.1}W]")
            }
            Self::Info { title, body } => {
                write!(f, "Info[{title}: {body}]")
            }
        }
    }
}

/// Decision outcome for approval toasts.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Decision {
    Approve,
    Deny,
}

/// Events emitted during queue lifecycle transitions (e.g. tick expiration).
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum ToastEvent {
    Expired {
        id: ToastId,
        decision: Option<Decision>,
    },
    Dismissed {
        id: ToastId,
    },
}

/// An individual toast notification item.
#[derive(Debug, Clone, PartialEq)]
pub struct Toast {
    pub id: ToastId,
    pub kind: ToastKind,
    pub created_at: Instant,
}

impl Toast {
    /// Creates a new Toast with a unique ID and current timestamp.
    pub fn new(kind: ToastKind) -> Self {
        Self {
            id: ToastId::next(),
            kind,
            created_at: Instant::now(),
        }
    }

    /// Creates a new Toast with an explicit creation timestamp.
    pub fn new_at(kind: ToastKind, created_at: Instant) -> Self {
        Self {
            id: ToastId::next(),
            kind,
            created_at,
        }
    }

    /// `true` once the toast TTL elapsed at `now` (same rule as [`ToastQueue::tick_at`]).
    pub fn is_expired_at(&self, now: Instant) -> bool {
        now >= self.created_at + self.kind.default_ttl()
    }
}

impl std::fmt::Display for Toast {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        write!(f, "Toast #{}: {}", self.id.0, self.kind)
    }
}

/// 2D Rectangle geometry for toast positioning.
#[derive(Debug, Clone, Copy, PartialEq, Default)]
pub struct Rect {
    pub x: f32,
    pub y: f32,
    pub width: f32,
    pub height: f32,
}

/// 2D Size geometry.
#[derive(Debug, Clone, Copy, PartialEq, Default)]
pub struct Size {
    pub width: f32,
    pub height: f32,
}

pub const MAX_VISIBLE_TOASTS: usize = 3;
pub const POWER_SPIKE_COOLDOWN: Duration = Duration::from_secs(300);

/// Manages active visible toasts and queued waiting notifications.
#[derive(Debug)]
pub struct ToastQueue {
    visible: Vec<Toast>,
    waiting: Vec<Toast>,
    pending_events: Vec<ToastEvent>,
    max_visible: usize,
    last_power_spike: Option<Instant>,
}

impl Default for ToastQueue {
    fn default() -> Self {
        Self {
            visible: Vec::new(),
            waiting: Vec::new(),
            pending_events: Vec::new(),
            max_visible: MAX_VISIBLE_TOASTS,
            last_power_spike: None,
        }
    }
}

impl ToastQueue {
    pub fn new() -> Self {
        Self::default()
    }

    pub fn new_at(_now: Instant) -> Self {
        Self::new()
    }

    pub fn visible(&self) -> &[Toast] {
        &self.visible
    }

    pub fn waiting(&self) -> &[Toast] {
        &self.waiting
    }

    pub fn waiting_count(&self) -> usize {
        self.waiting.len()
    }

    /// Limits visible capacity to what physically fits inside the current work area (R11-6).
    /// Overflowing visible toasts are returned to the front of `waiting` in FIFO order so no
    /// toast expires invisibly without a window.
    pub fn clamp_visible_to(&mut self, max_visible: usize) {
        self.max_visible = max_visible.min(MAX_VISIBLE_TOASTS);
        if self.visible.len() > self.max_visible {
            let overflow: Vec<Toast> = self.visible.drain(self.max_visible..).collect();
            self.waiting.splice(0..0, overflow);
        }
    }

    /// Pushes a toast notification into the queue.
    /// Returns `true` if accepted, `false` if rejected (e.g. cooldown or duplicate).
    pub fn push(&mut self, toast: Toast, now: Instant) -> bool {
        // Enforce 5 min cooldown for PowerSpike alerts
        if matches!(toast.kind, ToastKind::PowerSpike { .. })
            && let Some(last) = self.last_power_spike
            && now < last + POWER_SPIKE_COOLDOWN
        {
            return false;
        }

        // Clean up expired toasts before checking deduplication and capacity.
        // R11-5: Preserve emitted expiration events so the next tick_at() resolves them fail-closed.
        let expired = self.tick_at(now);
        self.pending_events.extend(expired);

        // Deduplication by key: ignore if identical key is already active in visible or waiting
        let key = toast.kind.dedupe_key();
        if self.visible.iter().any(|t| t.kind.dedupe_key() == key)
            || self.waiting.iter().any(|t| t.kind.dedupe_key() == key)
        {
            return false;
        }

        if matches!(toast.kind, ToastKind::PowerSpike { .. }) {
            self.last_power_spike = Some(now);
        }

        if self.visible.len() < self.max_visible {
            self.visible.push(toast);
        } else {
            self.waiting.push(toast);
        }
        true
    }

    /// Dismisses a toast by ID. If there are waiting toasts, promotes the oldest to visible.
    pub fn dismiss(&mut self, id: ToastId, now: Instant) -> Option<Toast> {
        let removed = if let Some(pos) = self.visible.iter().position(|t| t.id == id) {
            Some(self.visible.remove(pos))
        } else if let Some(pos) = self.waiting.iter().position(|t| t.id == id) {
            Some(self.waiting.remove(pos))
        } else {
            None
        };

        self.refill_visible(now);
        removed
    }

    /// Ticks the clock, checks TTL expirations, and promotes waiting toasts.
    /// Expired OS approvals emit `Decision::Deny` (fail-closed).
    pub fn tick_at(&mut self, now: Instant) -> Vec<ToastEvent> {
        let mut events = std::mem::take(&mut self.pending_events);
        let mut expired_indices = Vec::new();

        for (idx, toast) in self.visible.iter().enumerate() {
            let ttl = toast.kind.default_ttl();
            if now >= toast.created_at + ttl {
                let decision = match &toast.kind {
                    ToastKind::OsApproval { .. } => Some(Decision::Deny),
                    _ => None,
                };
                events.push(ToastEvent::Expired {
                    id: toast.id,
                    decision,
                });
                expired_indices.push(idx);
            }
        }

        for &idx in expired_indices.iter().rev() {
            self.visible.remove(idx);
        }

        // T-7: Also expire toasts waiting in queue whose TTL elapsed
        let mut expired_waiting = Vec::new();
        for (idx, toast) in self.waiting.iter().enumerate() {
            let ttl = toast.kind.default_ttl();
            if now >= toast.created_at + ttl {
                let decision = match &toast.kind {
                    ToastKind::OsApproval { .. } => Some(Decision::Deny),
                    _ => None,
                };
                events.push(ToastEvent::Expired {
                    id: toast.id,
                    decision,
                });
                expired_waiting.push(idx);
            }
        }

        for &idx in expired_waiting.iter().rev() {
            self.waiting.remove(idx);
        }

        if !expired_indices.is_empty() {
            self.refill_visible(now);
        }

        events
    }

    fn refill_visible(&mut self, _now: Instant) {
        while self.visible.len() < self.max_visible && !self.waiting.is_empty() {
            let next = self.waiting.remove(0);
            self.visible.push(next);
        }
    }
}

/// Computes bottom-right stacked layout positions inside the work area.
/// Toasts are stacked vertically upwards starting from the bottom-right corner.
/// If not all fit in the work area, the overflow (oldest) are discarded.
pub fn stack_layout(
    work_area: Rect,
    toast_size: Size,
    margin: f32,
    gap: f32,
    count: usize,
) -> Vec<Rect> {
    if count == 0 {
        return Vec::new();
    }

    let available_height = work_area.height - 2.0 * margin;
    let mut fitting_count = 0;
    for k in 1..=count {
        let needed = k as f32 * toast_size.height + (k as f32 - 1.0) * gap;
        if needed <= available_height {
            fitting_count = k;
        } else {
            break;
        }
    }

    if fitting_count == 0 {
        return Vec::new();
    }

    let x = work_area.x + work_area.width - margin - toast_size.width;
    let mut rects = Vec::with_capacity(fitting_count);
    let mut current_y = work_area.y + work_area.height - margin - toast_size.height;

    for _ in 0..fitting_count {
        rects.push(Rect {
            x,
            y: current_y,
            width: toast_size.width,
            height: toast_size.height,
        });
        current_y -= toast_size.height + gap;
    }

    rects
}

/// Gate preventing early/accidental clicks on toast action buttons.
/// Enforces a minimum delay (default 600 ms) after being shown before clicks are armed.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct ArmGate {
    shown_at: Instant,
    delay: Duration,
}

impl ArmGate {
    pub const DEFAULT_DELAY: Duration = Duration::from_millis(600);

    pub fn new(shown_at: Instant, delay: Duration) -> Self {
        Self { shown_at, delay }
    }

    pub fn default_at(shown_at: Instant) -> Self {
        Self::new(shown_at, Self::DEFAULT_DELAY)
    }

    pub fn is_armed_at(&self, now: Instant) -> bool {
        now >= self.shown_at + self.delay
    }
}

/// Executes `on_action` if and only if the shared `ArmGate` is armed at `now` (F11-3 / M6)
/// and, for `Approve`, the toast TTL has not elapsed (FIX-15 M-2, fail-closed).
///
/// Used directly by the GPUI click handler in `view.rs` and by `ToastManager` so the
/// click-guard path has a single source of truth.
pub fn dispatch_guarded_toast_action<F>(
    gate: &std::cell::Cell<ArmGate>,
    now: Instant,
    toast: &Toast,
    action: ToastAction,
    on_action: F,
) -> bool
where
    F: FnOnce(ToastId, ToastAction),
{
    if !gate.get().is_armed_at(now) {
        return false;
    }
    if action == ToastAction::Approve && toast.is_expired_at(now) {
        return false;
    }
    on_action(toast.id, action);
    true
}

/// User action triggered from a toast notification button.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum ToastAction {
    Approve,
    Deny,
    ViewInHud,
    Dismiss,
}

/// Declarative specification for one interactive toast button (T-12 / M6).
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ToastButtonSpec {
    pub label: String,
    pub action: ToastAction,
    pub tooltip: Option<String>,
}

/// Complete button specification for a rendered toast: close (`✕`), optional secondary,
/// and primary action buttons derived from a single source of truth (M6 / T-12).
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ToastButtonSpecs {
    pub close: ToastButtonSpec,
    pub secondary: Option<ToastButtonSpec>,
    pub primary: ToastButtonSpec,
}

impl ToastButtonSpecs {
    /// Derives all button labels, actions, and tooltips from the toast and its derived view data.
    pub fn from_toast_and_view(toast: &Toast, view_data: &ToastViewData) -> Self {
        let close = ToastButtonSpec {
            label: "✕".to_string(),
            action: ToastAction::Dismiss,
            tooltip: Some(view_data.close_tooltip.clone()),
        };

        let secondary = view_data.secondary_button.as_ref().map(|label| {
            let action = match toast.kind {
                ToastKind::OsApproval { .. } => ToastAction::Deny,
                _ => ToastAction::Dismiss,
            };
            ToastButtonSpec {
                label: label.clone(),
                action,
                tooltip: None,
            }
        });

        let primary_action = match toast.kind {
            ToastKind::OsApproval { .. } => ToastAction::Approve,
            ToastKind::PowerSpike { .. } => ToastAction::ViewInHud,
            ToastKind::Info { .. } => ToastAction::Dismiss,
        };
        let primary = ToastButtonSpec {
            label: view_data.primary_button.clone(),
            action: primary_action,
            tooltip: None,
        };

        Self {
            close,
            secondary,
            primary,
        }
    }
}

/// Dispatches a click on `spec` through [`dispatch_guarded_toast_action`].
pub fn resolve_toast_action_dispatch<F>(
    spec: &ToastButtonSpec,
    gate: &std::cell::Cell<ArmGate>,
    now: Instant,
    toast: &Toast,
    on_action: F,
) -> bool
where
    F: FnOnce(ToastId, ToastAction),
{
    dispatch_guarded_toast_action(gate, now, toast, spec.action, on_action)
}

use orion_config::i18n::I18n;
use orion_theme::brand::BrandTokens;
use orion_theme::color::Color;

/// Canonical logical width of a native toast popup window (px).
pub const TOAST_WIDTH: f32 = 350.0;

/// Canonical logical height of a native toast popup window (px).
/// Sized above `ToastLayoutBudget::DEFAULT.worst_case_height()` so the action row
/// and bottom border are never clipped even with multi-word real approval messages (F11-1).
pub const TOAST_HEIGHT: f32 = 220.0;

/// Fixed vertical layout budget for a toast notification (px).
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct ToastLayoutBudget {
    pub border_total: f32,
    pub topbar_height: f32,
    pub body_pad_y: f32,
    pub body_gap: f32,
    pub title_max_lines: usize,
    pub title_line_height: f32,
    pub description_max_lines: usize,
    pub description_line_height: f32,
    pub context_max_lines: usize,
    pub context_height: f32,
    pub ttl_height: f32,
    pub actions_height: f32,
}

impl ToastLayoutBudget {
    pub const DEFAULT: Self = Self {
        border_total: 0.0,
        topbar_height: 36.0,
        body_pad_y: 10.0,
        body_gap: 6.0,
        title_max_lines: 1,
        title_line_height: 20.0,
        description_max_lines: 2,
        description_line_height: 16.0,
        context_max_lines: 1,
        context_height: 28.0,
        ttl_height: 2.0,
        actions_height: 48.0,
    };

    /// Maximum height of the description block (`description_max_lines * description_line_height`).
    pub const fn description_max_height(&self) -> f32 {
        self.description_max_lines as f32 * self.description_line_height
    }

    /// Exact worst-case stacked height (px) when title, 2-line description, context pill,
    /// TTL bar and action row are all present simultaneously.
    pub const fn worst_case_height(&self) -> f32 {
        let body = self.body_pad_y * 2.0
            + (self.title_max_lines as f32 * self.title_line_height)
            + self.body_gap
            + self.description_max_height()
            + self.body_gap
            + (self.context_max_lines as f32 * self.context_height);
        self.border_total + self.topbar_height + body + self.ttl_height + self.actions_height
    }
}

/// Resolves `(background, foreground)` for toast category chips and primary buttons.
/// Both pairs meet WCAG AA normal-text contrast (>= 4.5:1):
/// - Violet (`#8C4AF0`) with white (`#FFFFFF`): ~4.83:1
/// - Danger (`#F04E5E` Dark / `#C81E3A` Light) with `brand.canvas`: >= 5.15:1 (F11-6 / S15)
pub const fn toast_accent_colors(brand: &BrandTokens, is_danger: bool) -> (Color, Color) {
    if is_danger {
        (brand.bad, brand.canvas)
    } else {
        (brand.violet, Color::from_hex(0xFFFFFF))
    }
}

/// Complete resolved surface, border, text, and accent palette for a toast window (S15).
///
/// Guarantees that every toast container, divider, and text element derives 100 % from
/// [`BrandTokens`] with zero hardcoded dark hex literals when rendering in Light mode.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct ToastPalette {
    pub cell_bg: Color,
    pub topbar_bg: Color,
    pub context_bg: Color,
    pub actions_bg: Color,
    pub track_bg: Color,
    pub line_border: Color,
    pub context_border: Color,
    pub fg: Color,
    pub muted: Color,
    pub context_fg: Color,
    pub violet: Color,
    pub accent_bg: Color,
    pub accent_fg: Color,
    pub primary_hover_bg: Color,
}

/// Resolves all toast surfaces, borders, text, and accent colors from [`BrandTokens`] (S15).
pub const fn resolve_toast_palette(brand: &BrandTokens, is_danger: bool) -> ToastPalette {
    let (accent_bg, accent_fg) = toast_accent_colors(brand, is_danger);
    let (context_border, context_fg, primary_hover_bg) = if is_danger {
        (brand.bad, brand.bad, brand.bad)
    } else {
        (brand.line, brand.muted, brand.violet_deep)
    };
    ToastPalette {
        cell_bg: brand.cell,
        topbar_bg: brand.elevated,
        context_bg: brand.canvas,
        actions_bg: brand.elevated,
        track_bg: brand.track,
        line_border: brand.line,
        context_border,
        fg: brand.fg,
        muted: brand.muted,
        context_fg,
        violet: brand.violet,
        accent_bg,
        accent_fg,
        primary_hover_bg,
    }
}

/// Pure view data extracted from a Toast for rendering.
#[derive(Debug, Clone, PartialEq)]
pub struct ToastViewData {
    pub category: String,
    pub title: String,
    pub description: String,
    pub context_line: String,
    pub primary_button: String,
    pub secondary_button: Option<String>,
    pub close_tooltip: String,
    pub ttl_fraction: f32,
    pub is_danger: bool,
}

fn normalize_inline(s: &str) -> String {
    s.split_whitespace().collect::<Vec<_>>().join(" ")
}

fn truncate_str(s: &str, max_chars: usize) -> String {
    let normalized = normalize_inline(s);
    let chars = normalized.chars();
    let count = chars.clone().count();
    if count <= max_chars {
        normalized
    } else {
        let truncated: String = chars.take(max_chars).collect();
        format!("{truncated}…")
    }
}

impl ToastViewData {
    pub fn from_toast(toast: &Toast, i18n: &I18n, now: Instant) -> Self {
        let ttl = toast.kind.default_ttl();
        let elapsed = now.saturating_duration_since(toast.created_at);
        let remaining = ttl.saturating_sub(elapsed);
        let ttl_fraction = if ttl.is_zero() {
            0.0
        } else {
            (remaining.as_secs_f32() / ttl.as_secs_f32()).clamp(0.0, 1.0)
        };
        let close_tooltip = i18n.toast_close_tooltip().to_string();

        match &toast.kind {
            ToastKind::OsApproval {
                token_fingerprint,
                action_summary,
                process,
                ..
            } => {
                let title = truncate_str(action_summary, 44);
                let raw_desc = i18n.toast_approval_description(process);
                let description = truncate_str(&raw_desc, 88);
                let raw_ctx = format!(
                    "{} {} ({})",
                    i18n.toast_context_target(),
                    process,
                    token_fingerprint
                );
                let context_line = truncate_str(&raw_ctx, 48);

                Self {
                    category: i18n.toast_category_approval().to_string(),
                    title,
                    description,
                    context_line,
                    primary_button: i18n.toast_action_approve().to_string(),
                    secondary_button: Some(i18n.toast_action_deny().to_string()),
                    close_tooltip,
                    ttl_fraction,
                    is_danger: false,
                }
            }
            ToastKind::PowerSpike {
                watts,
                cap_w,
                gpu_name,
            } => {
                let is_danger = *watts > *cap_w;
                let context_line = if is_danger {
                    format!("{:.0} W {}", watts - cap_w, i18n.toast_context_over_cap())
                } else {
                    format!("{:.0} W {}", cap_w - watts, i18n.toast_context_remaining())
                };
                let raw_title = format!(
                    "{}: {:.0} W / {:.0} W",
                    i18n.toast_power_spike_title(),
                    watts,
                    cap_w
                );
                let title = truncate_str(&raw_title, 44);
                let description = match gpu_name {
                    Some(name) if !name.trim().is_empty() => truncate_str(name, 88),
                    _ => String::new(),
                };
                Self {
                    category: i18n.toast_category_power_spike().to_string(),
                    title,
                    description,
                    context_line,
                    primary_button: i18n.toast_action_view_in_hud().to_string(),
                    secondary_button: Some(i18n.toast_action_dismiss().to_string()),
                    close_tooltip,
                    ttl_fraction,
                    is_danger,
                }
            }
            ToastKind::Info { title, body } => Self {
                category: i18n.toast_category_info().to_string(),
                title: truncate_str(title, 44),
                description: truncate_str(body, 88),
                context_line: "OrionXn".to_string(),
                primary_button: i18n.toast_action_dismiss().to_string(),
                secondary_button: None,
                close_tooltip,
                ttl_fraction,
                is_danger: false,
            },
        }
    }
}

#[cfg(feature = "gpui")]
pub mod view;

#[cfg(feature = "gpui")]
pub use view::{ORIONXN_SYMBOL_SMALL_SVG, ToastActionCallback, ToastCloseTooltip, render_toast};
