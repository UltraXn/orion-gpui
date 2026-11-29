//! # Orion HUD Tools & OS Console
//!
//! Sliding Events/Tools Console + Live Voice Transcription + Windows UI Automation Drawer
//! (`ToolsAndOsConsole`) for Orion GPUI Desktop Client.
//!
//! Provides live tool execution logs, transcript bubbles, top-level window lists,
//! inspected accessibility trees, fail-closed confirmation prompt cards for OS actions,
//! sensitive value redaction, and character-safe multiline formatting.

pub mod approval_card;
pub mod console;
pub mod format;
pub mod os_drawer;
pub mod redaction;
pub mod tools_feed;
pub mod transcript;
pub mod truncation;

#[cfg(test)]
mod qa4_regressions;
#[cfg(test)]
mod tests;

pub use approval_card::{
    ApprovalCardModel, approval_target_line, render_approval_card, resolve_approval_click,
};
pub use console::{ConsoleTab, OsActionDecision, ToolsAndOsConsole};
pub use format::{
    StatusChipStyle, duration_label, format_time_hm, format_timestamp_tabular,
    format_timestamp_tabular_precise, format_ui_rect, is_dry_run_outcome, status_chip_style,
    status_color, status_label, status_symbol, tool_icon_for,
};
pub use os_drawer::{
    FlattenedTreeNode, OsDecisionHandler, confirmation_action_desc, flatten_ui_tree,
    render_os_drawer, render_os_drawer_with_handlers,
};
pub use redaction::{
    REDACTED_PLACEHOLDER, SENSITIVE_KEY_PATTERNS, is_sensitive_key, redact_sensitive_json,
    redact_sensitive_text, redact_sensitive_value,
};
pub use tools_feed::{
    AutoScrollToggleHandler, CodingJobAbortHandler, ToolCardTexts, ToolFeedConfig,
    ToolToggleHandler, render_coding_jobs_strip, render_tool_entry_card,
    render_tool_entry_card_interactive, render_tool_entry_card_with_handler, render_tool_feed,
    render_tool_feed_interactive, render_tool_feed_with_handlers, tool_card_texts, tool_entry_key,
};
pub use transcript::{
    SpeakerKind, TranscriptConfig, classify_speaker, render_transcript_bubble,
    render_transcript_feed, render_transcript_feed_scrolled, render_transcript_feed_with_id,
    speaker_label, transcript_row_tones,
};
pub use truncation::{
    DEFAULT_ELLIPSIS, format_tool_args_pretty, format_tool_result_pretty, tool_error_preview,
    truncate_chars, truncate_ring_items, truncate_tool_args_preview, truncate_tool_result_preview,
};
