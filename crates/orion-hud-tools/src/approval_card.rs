//! Elevated Pending OS Action Approval Card (`canon-violet-v2`, outside console tabs).
//!
//! Security & interaction invariants (Nero's decisions):
//! - Only raised `#161616` surface with violet border (`#8C4AF0` @ 55%) on screen.
//! - `Esc` denies when visible (wired in `orion-app` hotkeys).
//! - Approve is click-only, requires 600 ms arming (`ApprovalArmGate`), and NEVER binds `Enter`.
//! - Expired cards disable Approve fail-closed (`resolve_approval_click` returns `None`).
//! - Confirmation tokens are never displayed and redacted from `Debug` / reason text.
//! - Window target box appears ONLY when the `OsActionRequest` carries a real window title
//!   (never fabricates process names or PIDs).

use std::time::{Instant, SystemTime, UNIX_EPOCH};

use gpui::{ClickEvent, Div, FontWeight, div, prelude::*, px, relative, svg};
use orion_config::i18n::{I18n, I18nKey};
use orion_protocol::os::OsActionRequest;
use orion_state::{APPROVAL_TTL_SECS, ApprovalArmGate, PendingOsAction, remaining_ttl};
use orion_theme::{HudIcon, OrionTheme};

use crate::os_drawer::{OsDecisionHandler, confirmation_action_desc};
use crate::redaction::{REDACTED_PLACEHOLDER, redact_sensitive_text};

/// Pure decision resolver enforcing fail-closed expiry and 600 ms click-arming on Approve.
///
/// - `wants_approve == false` (Deny): always permitted (`Some(false)`).
/// - `wants_approve == true` (Approve): returns `Some(true)` only if `!expired && armed`.
pub fn resolve_approval_click(expired: bool, armed: bool, wants_approve: bool) -> Option<bool> {
    if !wants_approve {
        return Some(false);
    }
    if expired || !armed {
        return None;
    }
    Some(true)
}

/// Extracts the real window title from an `OsActionRequest`, or `None` if not present.
///
/// Never invents process names or PIDs.
pub fn approval_target_line(action: &OsActionRequest) -> Option<String> {
    let raw = match action {
        OsActionRequest::FocusWindow { title, .. } => title.as_deref(),
        OsActionRequest::InvokeElement { window, .. } => window.as_deref(),
        _ => None,
    }?;
    let trimmed = raw.trim();
    if trimmed.is_empty() {
        None
    } else {
        Some(redact_sensitive_text(trimmed))
    }
}

/// Pure view model for the approval card. Never stores the raw confirmation token.
#[derive(Debug, Clone, PartialEq)]
pub struct ApprovalCardModel {
    pub badge_text: String,
    pub source_badge: String,
    pub counter_text: String,
    pub title: String,
    pub reason: String,
    pub target_window: Option<String>,
    pub ttl_secs_text: String,
    pub ttl_ratio: f32,
    pub expired: bool,
    pub ttl_footer_text: String,
}

impl ApprovalCardModel {
    /// Derives a safe, redacted view model from a `PendingOsAction`.
    pub fn from_pending(
        pending: &PendingOsAction,
        index_one_based: usize,
        total_pending: usize,
        now_ts: f64,
        i18n: &I18n,
    ) -> Self {
        let effective_ttl = if pending.ttl_secs.is_finite() && pending.ttl_secs > 0.0 {
            pending.ttl_secs
        } else {
            APPROVAL_TTL_SECS
        };
        let ttl = remaining_ttl(pending.timestamp, now_ts, effective_ttl);
        let raw_desc = confirmation_action_desc(&pending.action, i18n);
        let desc = if !pending.confirmation_token.is_empty() {
            raw_desc.replace(&pending.confirmation_token, REDACTED_PLACEHOLDER)
        } else {
            raw_desc
        };
        let raw_msg = pending.message.trim();
        let scrubbed_msg = if !pending.confirmation_token.is_empty() {
            raw_msg.replace(&pending.confirmation_token, REDACTED_PLACEHOLDER)
        } else {
            raw_msg.to_string()
        };
        let sanitized_msg = redact_sensitive_text(&scrubbed_msg);

        let (title, reason) = if sanitized_msg.is_empty() {
            (desc, i18n.os_confirmation_prompt().to_string())
        } else {
            (sanitized_msg, desc)
        };

        let ttl_footer_text = if ttl.expired {
            i18n.t(I18nKey::ApprovalExpired).to_string()
        } else {
            i18n.t(I18nKey::ApprovalExpiresDenies).to_string()
        };

        let source_badge = match &pending.origin {
            orion_state::ApprovalOrigin::LocalOs => {
                i18n.t(I18nKey::ApprovalSourceLocalOs).to_string()
            }
            orion_state::ApprovalOrigin::RemoteHub { source } => {
                let s = source.trim().to_lowercase();
                if s == "coding_harness" || s == "harness" {
                    i18n.t(I18nKey::ApprovalSourceHarness).to_string()
                } else if s == "discord" {
                    i18n.t(I18nKey::ApprovalSourceDiscord).to_string()
                } else {
                    i18n.t(I18nKey::ApprovalSourceUnknown).to_string()
                }
            }
        };

        Self {
            badge_text: i18n.os_confirmation_title().to_string(),
            source_badge,
            counter_text: i18n.approval_counter(index_one_based.max(1), total_pending.max(1)),
            title,
            reason,
            target_window: approval_target_line(&pending.action),
            ttl_secs_text: format!("{} s", ttl.remaining_secs),
            ttl_ratio: ttl.ratio,
            expired: ttl.expired,
            ttl_footer_text,
        }
    }
}

pub(crate) fn current_unix_secs() -> f64 {
    SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .map(|d| d.as_secs_f64())
        .unwrap_or(0.0)
}

/// Renders the elevated pending-approval card above the console tabs (`.ap`).
#[allow(clippy::too_many_arguments)]
pub fn render_approval_card(
    pending: &PendingOsAction,
    index_one_based: usize,
    total_pending: usize,
    arm_gate: ApprovalArmGate,
    now_ts: f64,
    i18n: &I18n,
    theme: &OrionTheme,
    on_decision: Option<&OsDecisionHandler>,
) -> Div {
    let model =
        ApprovalCardModel::from_pending(pending, index_one_based, total_pending, now_ts, i18n);
    let font_ui = theme.typography.font_ui;
    let font_mono = theme.typography.font_mono;

    let token_deny = pending.confirmation_token.clone();
    let token_approve = pending.confirmation_token.clone();
    let expired = model.expired;

    let mut deny_btn = div()
        .id("approval-btn-deny")
        .debug_selector(|| "approval-btn-deny".to_string())
        .cursor_pointer()
        .flex()
        .flex_row()
        .items_center()
        .gap(px(7.0))
        .h(px(30.0))
        .px(px(11.0))
        .rounded(px(7.0))
        .border_1()
        .border_color(theme.line())
        .bg(theme.cell())
        .font_family(font_ui)
        .font_weight(FontWeight::MEDIUM)
        .text_size(px(12.5))
        .text_color(theme.fg())
        .child(i18n.os_deny())
        .child(
            div()
                .px(px(4.0))
                .h(px(17.0))
                .flex()
                .items_center()
                .rounded(px(4.0))
                .border_1()
                .border_b_2()
                .border_color(theme.line())
                .font_family(font_mono)
                .font_weight(FontWeight::MEDIUM)
                .text_size(px(10.5))
                .text_color(theme.muted())
                .child("Esc"),
        );

    if let Some(handler) = on_decision {
        let handler = handler.clone();
        deny_btn = deny_btn.on_click(move |_ev: &ClickEvent, window, app| {
            if let Some(approve) = resolve_approval_click(expired, true, false) {
                handler(&token_deny, approve, window, app);
            }
        });
    }

    // Approve button: NO Enter kbd! Click only, 600 ms arming gate, disabled on expiry.
    let approve_bg = if expired {
        theme.track()
    } else {
        theme.accent()
    };
    let approve_fg = if expired {
        theme.muted()
    } else {
        theme.on_violet()
    };

    let mut approve_btn = div()
        .id("approval-btn-approve")
        .debug_selector(|| "approval-btn-approve".to_string())
        .flex()
        .flex_row()
        .items_center()
        .gap(px(7.0))
        .h(px(30.0))
        .px(px(14.0))
        .rounded(px(7.0))
        .border_1()
        .border_color(approve_bg)
        .bg(approve_bg)
        .font_family(font_ui)
        .font_weight(FontWeight::MEDIUM)
        .text_size(px(12.5))
        .text_color(approve_fg)
        .child(i18n.os_approve());

    if !expired {
        approve_btn = approve_btn.cursor_pointer();
        if let Some(handler) = on_decision {
            let handler = handler.clone();
            approve_btn = approve_btn.on_click(move |_ev: &ClickEvent, window, app| {
                let armed = arm_gate.is_armed_at(Instant::now());
                if let Some(approve) = resolve_approval_click(expired, armed, true) {
                    handler(&token_approve, approve, window, app);
                }
            });
        }
    }

    let mut card = div()
        .mx(px(14.0))
        .my(px(14.0))
        .flex_shrink_0()
        .rounded(px(7.0))
        .overflow_hidden()
        .bg(theme.elevated())
        .border_1()
        .border_color(if expired {
            theme.bad().alpha(0.45)
        } else {
            theme.accent().alpha(0.55)
        })
        .flex()
        .flex_col()
        // The same registration line as the voice plate, with stronger contrast for decisions.
        .child(div().w_full().h(px(3.0)).flex_shrink_0().bg(if expired {
            theme.bad()
        } else {
            theme.accent()
        }))
        // Top row: lavender shield badge + right mono counter (`1 de 1`)
        .child(
            div()
                .px(px(14.0))
                .pt(px(12.0))
                .flex()
                .flex_row()
                .items_center()
                .gap(px(8.0))
                .child(
                    div()
                        .h(px(22.0))
                        .px(px(8.0))
                        .rounded(px(6.0))
                        .border_1()
                        .border_color(theme.accent().alpha(0.45))
                        .bg(theme.accent().alpha(0.10))
                        .flex()
                        .flex_row()
                        .items_center()
                        .gap(px(6.0))
                        .child(
                            svg()
                                .path(HudIcon::Shield.path())
                                .w(px(13.0))
                                .h(px(13.0))
                                .flex_none()
                                .text_color(theme.accent_text()),
                        )
                        .child(
                            div()
                                .font_family(font_ui)
                                .text_size(px(12.0))
                                .text_color(theme.accent_text())
                                .child(model.badge_text),
                        ),
                )
                .child(
                    div()
                        .id("approval-source-badge")
                        .h(px(20.0))
                        .px(px(6.0))
                        .rounded(px(5.0))
                        .border_1()
                        .border_color(theme.line())
                        .bg(theme.cell())
                        .flex()
                        .items_center()
                        .font_family(font_mono)
                        .font_weight(FontWeight::MEDIUM)
                        .text_size(px(10.5))
                        .text_color(theme.muted())
                        .child(model.source_badge),
                )
                .child(div().flex_1())
                .child(
                    div()
                        .font_family(font_mono)
                        .text_size(px(11.0))
                        .text_color(theme.muted())
                        .child(model.counter_text),
                ),
        )
        // Action headline
        .child(
            div()
                .px(px(14.0))
                .pt(px(8.0))
                .font_family(font_ui)
                .font_weight(FontWeight::SEMIBOLD)
                .text_size(px(14.5))
                .text_color(theme.fg())
                .child(model.title),
        )
        // Reason / description
        .child(
            div()
                .px(px(14.0))
                .pt(px(4.0))
                .font_family(font_ui)
                .text_size(px(12.5))
                .text_color(theme.muted())
                .child(model.reason),
        );

    // Optional target window box (ONLY when real window title exists; never fake PID/process)
    if let Some(window_title) = model.target_window {
        card = card.child(
            div()
                .mx(px(14.0))
                .mt(px(12.0))
                .px(px(10.0))
                .py(px(8.0))
                .rounded(px(7.0))
                .bg(theme.cell())
                .border_1()
                .border_color(theme.line_soft())
                .flex()
                .flex_row()
                .items_center()
                .gap(px(8.0))
                .child(
                    svg()
                        .path(HudIcon::Monitor.path())
                        .w(px(15.0))
                        .h(px(15.0))
                        .flex_none()
                        .text_color(theme.muted()),
                )
                .child(
                    div()
                        .font_family(font_ui)
                        .font_weight(FontWeight::MEDIUM)
                        .text_size(px(12.0))
                        .text_color(theme.fg())
                        .child(window_title),
                ),
        );
    }

    // TTL countdown bar row
    card = card
        .child(
            div()
                .mx(px(14.0))
                .mt(px(12.0))
                .flex()
                .flex_row()
                .items_center()
                .gap(px(10.0))
                .child(
                    div()
                        .font_family(font_mono)
                        .text_size(px(11.5))
                        .text_color(if expired { theme.bad() } else { theme.muted() })
                        .child(model.ttl_secs_text),
                )
                .child(
                    div()
                        .flex_1()
                        .h(px(3.0))
                        .rounded(px(2.0))
                        .bg(theme.track())
                        .relative()
                        .child(
                            div()
                                .absolute()
                                .top_0()
                                .bottom_0()
                                .left_0()
                                .w(relative(model.ttl_ratio))
                                .rounded(px(2.0))
                                .bg(if expired {
                                    theme.bad()
                                } else {
                                    theme.accent()
                                }),
                        ),
                )
                .child(
                    div()
                        .font_family(font_ui)
                        .text_size(px(11.5))
                        .text_color(if expired { theme.bad() } else { theme.muted() })
                        .child(model.ttl_footer_text),
                ),
        )
        // Actions row
        .child(
            div()
                .px(px(14.0))
                .pt(px(12.0))
                .pb(px(14.0))
                .flex()
                .flex_row()
                .items_center()
                .justify_end()
                .gap(px(8.0))
                .child(deny_btn)
                .child(approve_btn),
        );

    card
}
