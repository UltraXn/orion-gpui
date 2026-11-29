//! Live Tool Execution Feed component for Orion GPUI HUD.
//!
//! Renders live tool execution events with fixed-width tabular timestamps,
//! tool name badges, truncated arguments/result previews, collapsible/expandable
//! inspection views, and WCAG-compliant status badges.

use std::collections::HashSet;
use std::rc::Rc;

use gpui::{App, Div, FontWeight, ScrollHandle, Stateful, Window, div, prelude::*, px, svg};
use orion_config::i18n::{I18n, I18nKey};
use orion_protocol::CodingJobSummary;
use orion_protocol::tools::{ToolEventEntry, ToolExecutionStatus};
use orion_theme::OrionTheme;

use crate::format::{duration_label, format_entry_time_hm, status_chip_style, tool_icon_for};
use crate::truncation::{
    format_tool_args_pretty, format_tool_result_pretty, tool_error_preview,
    truncate_tool_args_preview, truncate_tool_result_preview,
};

/// Click handler receiving the expansion key of a tool card (see [`tool_entry_key`]).
pub type ToolToggleHandler = Rc<dyn Fn(&str, &mut Window, &mut App)>;

/// Click handler for toggling the tools feed auto-scroll state.
pub type AutoScrollToggleHandler = Rc<dyn Fn(&mut Window, &mut App)>;

/// Click handler receiving the job id of an aborted coding harness job.
pub type CodingJobAbortHandler = Rc<dyn Fn(&str, &mut Window, &mut App)>;

/// Stable expansion key of a tool card: the span `id`, or its position when it has none.
/// Keyed by id, an expanded card stays expanded when the ring drops older entries.
pub fn tool_entry_key(entry: &ToolEventEntry, index: usize) -> String {
    if entry.id.is_empty() {
        format!("#{index}")
    } else {
        entry.id.clone()
    }
}

/// Texts shown on a tool card, already redacted, truncated and localized.
#[derive(Debug, Clone, PartialEq)]
pub struct ToolCardTexts {
    /// Args preview (collapsed) or pretty-printed args (expanded).
    pub args: String,
    /// Result preview (collapsed) or pretty-printed result (expanded).
    pub result: String,
    /// Error banner, if the entry has an error message.
    pub error: Option<String>,
    /// `node | caller | trace` metadata line (expanded only).
    pub meta: Option<String>,
}

/// Computes the (redacted) texts of a tool card. Pure, so it can be tested and cached.
pub fn tool_card_texts(
    entry: &ToolEventEntry,
    is_expanded: bool,
    config: &ToolFeedConfig,
    i18n: &I18n,
) -> ToolCardTexts {
    let error = entry
        .error_msg
        .as_deref()
        .filter(|e| !e.trim().is_empty())
        .map(|e| tool_error_preview(e, config.max_result_preview_chars));
    if is_expanded {
        let meta = (entry.caller.is_some() || entry.node.is_some() || entry.trace_id.is_some())
            .then(|| {
                format!(
                    "{}: {} | {}: {} | {}: {}",
                    i18n.t(I18nKey::ConsoleNode),
                    entry.node.as_deref().unwrap_or("-"),
                    i18n.t(I18nKey::ConsoleCaller),
                    entry.caller.as_deref().unwrap_or("-"),
                    i18n.t(I18nKey::ConsoleTrace),
                    entry.trace_id.as_deref().unwrap_or("-"),
                )
            });
        ToolCardTexts {
            args: format_tool_args_pretty(&entry.args, config.max_expanded_chars),
            result: format_tool_result_pretty(entry.result.as_ref(), config.max_expanded_chars),
            error,
            meta,
        }
    } else {
        ToolCardTexts {
            args: truncate_tool_args_preview(&entry.args, config.max_args_preview_chars),
            result: truncate_tool_result_preview(
                entry.result.as_ref(),
                config.max_result_preview_chars,
            ),
            error,
            meta: None,
        }
    }
}

/// Configuration for tool feed rendering limits, preview thresholds, and auto-scroll behavior.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct ToolFeedConfig {
    pub max_display_items: usize,
    pub max_args_preview_chars: usize,
    pub max_result_preview_chars: usize,
    pub max_expanded_chars: usize,
    pub auto_scroll: bool,
}

impl Default for ToolFeedConfig {
    fn default() -> Self {
        Self {
            max_display_items: 50,
            max_args_preview_chars: 60,
            max_result_preview_chars: 80,
            max_expanded_chars: 2000,
            auto_scroll: true,
        }
    }
}

/// Renders the complete tool execution logs feed into a GPUI element tree (standard non-interactive view).
pub fn render_tool_feed(
    entries: &[ToolEventEntry],
    config: &ToolFeedConfig,
    i18n: &I18n,
    theme: &OrionTheme,
) -> Stateful<Div> {
    render_tool_feed_interactive(entries, None, config, i18n, theme)
}

/// Renders the tool feed with expandable entry details (keys from [`tool_entry_key`]),
/// without click handlers.
pub fn render_tool_feed_interactive(
    entries: &[ToolEventEntry],
    expanded_keys: Option<&HashSet<String>>,
    config: &ToolFeedConfig,
    i18n: &I18n,
    theme: &OrionTheme,
) -> Stateful<Div> {
    render_tool_feed_with_handlers(entries, expanded_keys, config, i18n, theme, None, None)
}

/// Optional interactive & caching attachments for [`render_tool_feed_cached`].
pub struct ToolFeedRenderOptions<'a> {
    pub on_toggle: Option<&'a ToolToggleHandler>,
    pub on_auto_scroll: Option<&'a AutoScrollToggleHandler>,
    pub scroll: Option<&'a ScrollHandle>,
    pub precomputed_texts: Option<&'a [ToolCardTexts]>,
    pub coding_jobs: Option<&'a [CodingJobSummary]>,
    pub on_abort: Option<&'a CodingJobAbortHandler>,
}

/// Renders the compact horizontal strip of active coding jobs at the top of the tools feed.
pub fn render_coding_jobs_strip(
    jobs: &[CodingJobSummary],
    i18n: &I18n,
    theme: &OrionTheme,
    on_abort: Option<&CodingJobAbortHandler>,
) -> Stateful<Div> {
    let font_mono = theme.typography.font_mono;
    let font_ui = theme.typography.font_ui;

    let mut strip = div()
        .id("coding_jobs_strip")
        .w_full()
        .px(px(16.0))
        .py(px(8.0))
        .flex()
        .flex_col()
        .gap(px(6.0))
        .border_b_1()
        .border_color(theme.line_soft())
        .bg(theme.elevated())
        .child(
            div()
                .flex()
                .flex_row()
                .items_center()
                .justify_between()
                .child(
                    div()
                        .font_family(font_ui)
                        .font_weight(FontWeight::SEMIBOLD)
                        .text_size(px(11.0))
                        .text_color(theme.muted())
                        .child(i18n.coding_jobs_header()),
                ),
        );

    for (job_idx, job) in jobs.iter().enumerate() {
        let is_active = matches!(job.status.to_lowercase().as_str(), "queued" | "running");

        let (status_color, status_dashed) = match job.status.to_lowercase().as_str() {
            "running" | "queued" => (theme.accent_text(), true),
            "succeeded" | "completed" => (theme.ok(), false),
            "failed" | "error" => (theme.bad(), false),
            _ => (theme.muted(), false),
        };

        let mut abort_btn = div()
            .id(("coding-job-abort", job_idx))
            .px(px(8.0))
            .py(px(2.0))
            .rounded(px(4.0))
            .font_family(font_ui)
            .font_weight(FontWeight::MEDIUM)
            .text_size(px(11.0));

        if is_active {
            abort_btn = abort_btn
                .cursor_pointer()
                .border_1()
                .border_color(theme.bad().alpha(0.50))
                .bg(theme.bad().alpha(0.12))
                .text_color(theme.bad())
                .hover(|s| s.bg(theme.bad().alpha(0.24)))
                .child(i18n.coding_job_abort());

            if let Some(handler) = on_abort {
                let handler = Rc::clone(handler);
                let job_id = job.job_id.clone();
                abort_btn = abort_btn.on_click(move |_ev, window, app| {
                    handler(&job_id, window, app);
                });
            }
        } else {
            abort_btn = abort_btn
                .cursor_default()
                .border_1()
                .border_color(theme.line())
                .bg(theme.cell())
                .text_color(theme.muted())
                .child(i18n.coding_job_abort());
        }

        let branch = job.branch_name.as_deref().unwrap_or("default");

        let job_row = div()
            .id(("coding-job", job_idx))
            .flex()
            .flex_row()
            .items_center()
            .gap(px(8.0))
            .font_family(font_mono)
            .text_size(px(11.5))
            .child(
                div()
                    .id(("coding-job-backend", job_idx))
                    .px(px(6.0))
                    .py(px(2.0))
                    .rounded(px(4.0))
                    .bg(theme.cell())
                    .border_1()
                    .border_color(theme.line())
                    .text_color(theme.fg())
                    .child(job.backend.clone()),
            )
            .child(
                div()
                    .id(("coding-job-status", job_idx))
                    .px(px(6.0))
                    .py(px(2.0))
                    .rounded(px(4.0))
                    .border_1()
                    .border_color(if status_dashed {
                        status_color.alpha(0.60)
                    } else {
                        status_color.alpha(0.40)
                    })
                    .bg(status_color.alpha(0.10))
                    .text_color(status_color)
                    .child(job.status.to_uppercase()),
            )
            .child(
                div()
                    .id(("coding-job-id", job_idx))
                    .text_color(theme.muted())
                    .child(job.job_id.clone()),
            )
            .child(
                div()
                    .id(("coding-job-branch", job_idx))
                    .text_color(theme.accent_text())
                    .child(format!("🌿 {branch}")),
            )
            .child(div().flex_1())
            .child(abort_btn);

        strip = strip.child(job_row);
    }

    strip
}

/// Renders the tool feed with click-to-expand cards and an optional tracked scroll handle.
pub fn render_tool_feed_with_handlers(
    entries: &[ToolEventEntry],
    expanded_keys: Option<&HashSet<String>>,
    config: &ToolFeedConfig,
    i18n: &I18n,
    theme: &OrionTheme,
    on_toggle: Option<&ToolToggleHandler>,
    scroll: Option<&ScrollHandle>,
) -> Stateful<Div> {
    render_tool_feed_cached(
        entries,
        expanded_keys,
        config,
        i18n,
        theme,
        ToolFeedRenderOptions {
            on_toggle,
            on_auto_scroll: None,
            scroll,
            precomputed_texts: None,
            coding_jobs: None,
            on_abort: None,
        },
    )
}

pub(crate) fn render_tool_feed_cached(
    entries: &[ToolEventEntry],
    expanded_keys: Option<&HashSet<String>>,
    config: &ToolFeedConfig,
    i18n: &I18n,
    theme: &OrionTheme,
    opts: ToolFeedRenderOptions<'_>,
) -> Stateful<Div> {
    let mut container = div()
        .id("tool_feed_scroll")
        .overflow_y_scroll()
        .flex()
        .flex_col()
        .w_full()
        .flex_1()
        .min_h(px(0.0));
    if let Some(handle) = opts.scroll {
        container = container.track_scroll(handle);
    }

    if let Some(jobs) = opts.coding_jobs
        && !jobs.is_empty()
    {
        container = container.child(render_coding_jobs_strip(jobs, i18n, theme, opts.on_abort));
    }

    if entries.is_empty() {
        return container.child(
            div()
                .flex()
                .items_center()
                .justify_center()
                .py_8()
                .font_family(theme.typography.font_ui)
                .text_color(theme.muted())
                .text_size(px(12.5))
                .child(i18n.t(I18nKey::ConsoleEmptyFeed)),
        );
    }

    if let Some(handler) = opts.on_auto_scroll {
        let handler = Rc::clone(handler);
        let active = config.auto_scroll;
        container = container.child(
            div()
                .w_full()
                .px(px(16.0))
                .pt(px(8.0))
                .pb(px(4.0))
                .flex()
                .flex_row()
                .justify_end()
                .child(
                    div()
                        .id("feed_auto_scroll_toggle")
                        .cursor_pointer()
                        .px(px(8.0))
                        .py(px(3.0))
                        .rounded(px(5.0))
                        .border_1()
                        .border_color(if active {
                            theme.accent().alpha(0.45)
                        } else {
                            theme.line()
                        })
                        .bg(if active {
                            theme.accent().alpha(0.10)
                        } else {
                            theme.elevated()
                        })
                        .font_family(theme.typography.font_ui)
                        .text_size(px(11.0))
                        .text_color(if active {
                            theme.accent_text()
                        } else {
                            theme.muted()
                        })
                        .child(i18n.console_auto_scroll())
                        .on_click(move |_, window, cx| handler(window, cx)),
                ),
        );
    }

    // Render newest entries first
    let start_idx = entries.len().saturating_sub(config.max_display_items);
    let visible_len = entries.len() - start_idx;
    let precomputed = opts
        .precomputed_texts
        .filter(|slice| slice.len() == visible_len);

    for idx in (start_idx..entries.len()).rev() {
        let entry = &entries[idx];
        let key = tool_entry_key(entry, idx);
        let is_expanded = expanded_keys.is_some_and(|set| set.contains(&key));
        let card = match precomputed.and_then(|slice| slice.get(idx - start_idx)) {
            Some(texts) => render_tool_entry_card_with_texts(
                entry,
                idx,
                is_expanded,
                texts.clone(),
                i18n,
                theme,
                opts.on_toggle,
            ),
            None => render_tool_entry_card_with_handler(
                entry,
                idx,
                is_expanded,
                config,
                i18n,
                theme,
                opts.on_toggle,
            ),
        };
        container = container.child(card);
    }

    container
}

/// Renders a single tool call card with timestamp, name, status badge, and compact previews.
pub fn render_tool_entry_card(
    entry: &ToolEventEntry,
    config: &ToolFeedConfig,
    i18n: &I18n,
    theme: &OrionTheme,
) -> Div {
    render_tool_entry_card_interactive(entry, 0, false, config, i18n, theme)
}

/// Renders a tool entry card in expanded or collapsed form (no click handler).
pub fn render_tool_entry_card_interactive(
    entry: &ToolEventEntry,
    index: usize,
    is_expanded: bool,
    config: &ToolFeedConfig,
    i18n: &I18n,
    theme: &OrionTheme,
) -> Div {
    render_tool_entry_card_with_handler(entry, index, is_expanded, config, i18n, theme, None)
}

/// Renders a tool entry card whose chevron and collapse button call `on_toggle`.
pub fn render_tool_entry_card_with_handler(
    entry: &ToolEventEntry,
    index: usize,
    is_expanded: bool,
    config: &ToolFeedConfig,
    i18n: &I18n,
    theme: &OrionTheme,
    on_toggle: Option<&ToolToggleHandler>,
) -> Div {
    let texts = tool_card_texts(entry, is_expanded, config, i18n);
    render_tool_entry_card_with_texts(entry, index, is_expanded, texts, i18n, theme, on_toggle)
}

/// Formats the compact meta subline beneath the status chip (`04:31 · 41 ms`, `04:29 · política`).
pub fn format_tool_meta_subline(entry: &ToolEventEntry, i18n: &I18n) -> Option<String> {
    let hm = format_entry_time_hm(entry.timestamp, entry.timestamp_str.as_deref());
    match entry.status {
        ToolExecutionStatus::Pending => None,
        ToolExecutionStatus::Blocked => Some(format!(
            "{} · {}",
            hm.as_deref().unwrap_or("--:--"),
            i18n.t(I18nKey::ToolBlockedReason)
        )),
        _ => match (hm, entry.duration_ms) {
            (Some(hm), Some(dur)) => Some(format!("{hm} · {}", duration_label(dur, i18n.locale()))),
            (None, Some(dur)) => Some(format!("--:-- · {}", duration_label(dur, i18n.locale()))),
            (Some(hm), None) => Some(hm),
            (None, None) => None,
        },
    }
}

fn render_tool_entry_card_with_texts(
    entry: &ToolEventEntry,
    index: usize,
    is_expanded: bool,
    texts: ToolCardTexts,
    i18n: &I18n,
    theme: &OrionTheme,
    on_toggle: Option<&ToolToggleHandler>,
) -> Div {
    let key = tool_entry_key(entry, index);
    let click = |el: Stateful<Div>| -> Stateful<Div> {
        match on_toggle {
            Some(handler) => {
                let handler = Rc::clone(handler);
                let key = key.clone();
                el.on_click(move |_, window, cx| handler(&key, window, cx))
            }
            None => el,
        }
    };

    let font_ui = theme.typography.font_ui;
    let font_mono = theme.typography.font_mono;
    let chip = status_chip_style(entry, i18n, theme);
    let icon = tool_icon_for(&entry.name, &entry.status);
    let icon_color = match entry.status {
        ToolExecutionStatus::Pending | ToolExecutionStatus::Running => theme.accent_text(),
        ToolExecutionStatus::Blocked | ToolExecutionStatus::Failed => theme.bad(),
        ToolExecutionStatus::Success => theme.muted(),
    };

    // Status chip (`.chip`: solid ok, dashed lavender for waiting, bad for blocked/failed)
    let mut status_chip = div()
        .h(px(19.0))
        .px(px(6.0))
        .rounded(px(5.0))
        .border_1()
        .border_color(chip.color.alpha(0.35))
        .flex()
        .items_center()
        .font_family(font_ui)
        .text_size(px(11.0))
        .text_color(chip.color)
        .child(chip.label);

    if chip.dashed {
        status_chip = status_chip.border_dashed();
    }

    // Meta line beneath status chip: `04:31 · 41 ms` or `04:29 · política`
    let meta_subline = format_tool_meta_subline(entry, i18n);

    let mut name_el = div()
        .font_family(font_ui)
        .font_weight(FontWeight::MEDIUM)
        .text_size(px(12.5))
        .text_color(if chip.strikethrough_name {
            theme.muted()
        } else {
            theme.fg()
        })
        .child(entry.name.clone());

    if chip.strikethrough_name {
        name_el = name_el.line_through();
    }

    let mut right_col = div()
        .flex_shrink_0()
        .flex()
        .flex_col()
        .items_end()
        .gap(px(3.0))
        .child(status_chip);

    if let Some(meta) = meta_subline {
        right_col = right_col.child(
            div()
                .font_family(font_mono)
                .text_size(px(11.0))
                .text_color(theme.muted())
                .child(meta),
        );
    }

    let summary_row = click(
        div()
            .id(("tool_entry_row", index))
            .cursor_pointer()
            .w_full()
            .flex()
            .flex_row()
            .items_center()
            .gap(px(10.0))
            // 28×28 Lucide icon tile (`.fi`)
            .child(
                div()
                    .w(px(28.0))
                    .h(px(28.0))
                    .flex_shrink_0()
                    .rounded(px(7.0))
                    .bg(theme.elevated())
                    .border_1()
                    .border_color(theme.line_soft())
                    .flex()
                    .items_center()
                    .justify_center()
                    .child(
                        svg()
                            .path(icon.path())
                            .w(px(15.0))
                            .h(px(15.0))
                            .flex_none()
                            .text_color(icon_color),
                    ),
            )
            // Center: tool name + compact mono args preview
            .child(
                div()
                    .flex_1()
                    .min_w(px(0.0))
                    .flex()
                    .flex_col()
                    .gap(px(1.0))
                    .child(name_el)
                    .child(
                        div()
                            .font_family(font_mono)
                            .text_size(px(11.5))
                            .text_color(theme.muted())
                            .overflow_hidden()
                            .child(if is_expanded {
                                entry.id.clone()
                            } else {
                                texts.args.clone()
                            }),
                    ),
            )
            .child(right_col),
    );

    let mut row = div()
        .w_full()
        .px(px(16.0))
        .py(px(10.0))
        .border_b_1()
        .border_color(theme.line_soft())
        .flex()
        .flex_col()
        .gap(px(6.0))
        .child(summary_row);

    // Optional error banner when expanded or present on failure
    if is_expanded {
        if let Some(err) = texts.error {
            row = row.child(
                div()
                    .px(px(8.0))
                    .py(px(6.0))
                    .bg(theme.canvas())
                    .border_1()
                    .border_color(theme.bad().alpha(0.35))
                    .rounded(px(5.0))
                    .font_family(font_mono)
                    .text_size(px(11.0))
                    .text_color(theme.bad())
                    .child(err),
            );
        }
        if let Some(caller_info) = texts.meta {
            row = row.child(
                div()
                    .font_family(font_mono)
                    .text_size(px(11.0))
                    .text_color(theme.muted())
                    .child(caller_info),
            );
        }
        row = row
            .child(
                div()
                    .flex()
                    .flex_col()
                    .gap(px(2.0))
                    .child(
                        div()
                            .font_family(font_ui)
                            .text_size(px(11.0))
                            .text_color(theme.muted())
                            .child(format!("{}:", i18n.t(I18nKey::ConsoleArgsFormatted))),
                    )
                    .child(
                        div()
                            .p(px(8.0))
                            .bg(theme.canvas())
                            .border_1()
                            .border_color(theme.line_soft())
                            .rounded(px(5.0))
                            .font_family(font_mono)
                            .text_size(px(11.0))
                            .text_color(theme.muted())
                            .child(texts.args),
                    ),
            )
            .child(
                div()
                    .flex()
                    .flex_col()
                    .gap(px(2.0))
                    .child(
                        div()
                            .font_family(font_ui)
                            .text_size(px(11.0))
                            .text_color(theme.muted())
                            .child(format!("{}:", i18n.t(I18nKey::ConsoleResultFormatted))),
                    )
                    .child(
                        div()
                            .p(px(8.0))
                            .bg(theme.canvas())
                            .border_1()
                            .border_color(theme.line_soft())
                            .rounded(px(5.0))
                            .font_family(font_mono)
                            .text_size(px(11.0))
                            .text_color(theme.fg())
                            .child(texts.result),
                    ),
            );
    }

    row
}

#[cfg(test)]
mod tests {
    use super::*;
    use orion_protocol::tools::ToolExecutionStatus;
    use serde_json::json;

    #[test]
    fn test_tool_entry_card_generation() {
        let entry = ToolEventEntry::new(
            "os_focus_window",
            json!({ "hwnd": 1234, "title": "Orion IDE" }),
            45000.0,
        )
        .with_result(json!({ "success": true }), ToolExecutionStatus::Success);

        let i18n = I18n::es();
        let theme = OrionTheme::new();
        let config = ToolFeedConfig::default();

        let _card = render_tool_entry_card(&entry, &config, &i18n, &theme);

        let texts = tool_card_texts(&entry, false, &config, &i18n);
        assert!(texts.args.contains("Orion IDE"));
        assert_eq!(texts.result, r#"{"success":true}"#);
        assert_eq!(texts.error, None);
    }

    #[test]
    fn test_tool_entry_card_interactive_expanded() {
        let mut entry = ToolEventEntry::new(
            "os_send_credentials",
            json!({ "password": "fake-supersecretpassword", "username": "admin" }),
            45100.0,
        )
        .with_result(
            json!({ "authenticated": true, "session": "ok" }),
            ToolExecutionStatus::Success,
        );
        entry.duration_ms = Some(15.4);
        entry.caller = Some("voice_gateway".to_string());

        let i18n = I18n::es();
        let theme = OrionTheme::new();
        let config = ToolFeedConfig::default();

        let _expanded_card =
            render_tool_entry_card_interactive(&entry, 0, true, &config, &i18n, &theme);

        let texts = tool_card_texts(&entry, true, &config, &i18n);
        assert!(!texts.args.contains("fake-supersecretpassword"));
        assert!(texts.args.contains("[REDACTED]"));
        assert!(texts.args.contains("admin"));
        assert_eq!(
            texts.meta.as_deref(),
            Some("nodo: - | origen: voice_gateway | traza: -")
        );
    }

    // Q4-03: error banners are redacted and truncated.
    #[test]
    fn q4_03_error_banner_is_redacted_and_truncated() {
        let mut entry = ToolEventEntry::new("http_get", json!({}), 1.0);
        entry.error_msg = Some(format!(
            "401 for token=fake_tok_abcdef Bearer fake_bearer_xyz {}",
            "x".repeat(5000)
        ));
        let config = ToolFeedConfig::default();
        let texts = tool_card_texts(&entry, false, &config, &I18n::en());
        let err = texts.error.expect("error banner");
        assert!(!err.contains("fake_tok_abcdef"), "{err}");
        assert!(!err.contains("fake_bearer_xyz"), "{err}");
        assert!(err.chars().count() <= config.max_result_preview_chars + 1);
    }

    // Q4-24: expansion is keyed by span id, not by ring position.
    #[test]
    fn q4_24_entry_key_prefers_id() {
        let mut entry = ToolEventEntry::new("t", json!({}), 1.0);
        assert_eq!(tool_entry_key(&entry, 3), "#3");
        entry.id = "span-42".to_string();
        assert_eq!(tool_entry_key(&entry, 3), "span-42");
    }

    #[test]
    fn test_render_tool_feed_interactive_empty_and_populated() {
        let i18n = I18n::es();
        let theme = OrionTheme::new();
        let config = ToolFeedConfig::default();

        let empty_feed = render_tool_feed_interactive(&[], None, &config, &i18n, &theme);
        let _ = empty_feed;

        let entries = vec![
            ToolEventEntry::new("tool_1", json!({}), 100.0),
            ToolEventEntry::new("tool_2", json!({ "key": "val" }), 101.0),
        ];

        let mut expanded = HashSet::new();
        expanded.insert(tool_entry_key(&entries[1], 1));

        let populated_feed =
            render_tool_feed_interactive(&entries, Some(&expanded), &config, &i18n, &theme);
        let _ = populated_feed;
    }
}
