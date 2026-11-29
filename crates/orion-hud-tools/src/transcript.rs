//! Live Voice Transcript Feed component for OrionXn GPUI HUD (canon-violet-v2).
//!
//! Renders clean hairline-separated editorial rows (52 px speaker column + message body):
//! - User (`Tú` / `You`) in muted grey (`#8A8A8E`).
//! - OrionXn in brand lavender (`#B993FF`).
//! - Unknown speakers redacted via `redact_sensitive_text`.

use gpui::{Div, Hsla, ScrollHandle, Stateful, div, prelude::*, px};
use orion_config::i18n::{I18n, I18nKey};
use orion_protocol::voice::TranscriptEntry;
use orion_theme::OrionTheme;

use crate::redaction::redact_sensitive_text;

/// Canonical speaker classification for transcript rows.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum SpeakerKind {
    User,
    Orion,
    Other,
}

/// Classifies a raw speaker string into `User`, `Orion`, or `Other`.
pub fn classify_speaker(raw: &str) -> SpeakerKind {
    let lower = raw.trim().to_ascii_lowercase();
    match lower.as_str() {
        "user" | "tú" | "tu" | "you" => SpeakerKind::User,
        "orion" | "orionxn" | "assistant" | "model" | "" => SpeakerKind::Orion,
        _ => SpeakerKind::Other,
    }
}

/// Resolves the localized speaker label (`Tú`/`You`, `OrionXn`, or redacted unknown).
pub fn speaker_label(raw: &str, i18n: &I18n) -> String {
    match classify_speaker(raw) {
        SpeakerKind::User => i18n.t(I18nKey::ConsoleUserLabel).to_string(),
        SpeakerKind::Orion => i18n.t(I18nKey::ConsoleOrionLabel).to_string(),
        SpeakerKind::Other => redact_sensitive_text(raw.trim()),
    }
}

/// Returns `(speaker_color, message_color)` for a transcript row in `canon-violet-v2`.
pub fn transcript_row_tones(kind: SpeakerKind, theme: &OrionTheme) -> (Hsla, Hsla) {
    match kind {
        SpeakerKind::Orion => (theme.accent_text(), theme.fg()),
        SpeakerKind::User | SpeakerKind::Other => (theme.muted(), theme.fg()),
    }
}

/// Transcript display configuration.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct TranscriptConfig {
    pub max_display_items: usize,
    pub auto_follow: bool,
}

impl Default for TranscriptConfig {
    fn default() -> Self {
        Self {
            max_display_items: 50,
            auto_follow: true,
        }
    }
}

/// Renders the transcript messages list.
pub fn render_transcript_feed(
    entries: &[TranscriptEntry],
    config: &TranscriptConfig,
    i18n: &I18n,
    theme: &OrionTheme,
) -> Stateful<Div> {
    render_transcript_feed_scrolled(entries, config, i18n, theme, None)
}

/// Same as [`render_transcript_feed`], tracking `scroll` so the owner can follow new lines.
pub fn render_transcript_feed_scrolled(
    entries: &[TranscriptEntry],
    config: &TranscriptConfig,
    i18n: &I18n,
    theme: &OrionTheme,
    scroll: Option<&ScrollHandle>,
) -> Stateful<Div> {
    render_transcript_feed_with_id(entries, config, i18n, theme, scroll, "transcript_scroll")
}

/// Same as [`render_transcript_feed_scrolled`] with an explicit element ID so both the
/// always-visible bottom-left transcript cell and the right-column tab can coexist cleanly.
pub fn render_transcript_feed_with_id(
    entries: &[TranscriptEntry],
    config: &TranscriptConfig,
    i18n: &I18n,
    theme: &OrionTheme,
    scroll: Option<&ScrollHandle>,
    element_id: &'static str,
) -> Stateful<Div> {
    let mut container = div()
        .id(element_id)
        .overflow_y_scroll()
        .flex()
        .flex_col()
        .px(px(16.0))
        .py(px(4.0))
        .w_full()
        .flex_1()
        .min_h(px(0.0));
    if let Some(handle) = scroll {
        container = container.track_scroll(handle);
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
                .child(i18n.t(I18nKey::ConsoleEmptyTranscript)),
        );
    }

    let items_to_show = if entries.len() > config.max_display_items {
        &entries[entries.len() - config.max_display_items..]
    } else {
        entries
    };

    for entry in items_to_show {
        container = container.child(render_transcript_bubble(entry, i18n, theme));
    }

    container
}

/// Renders a single editorial transcript row (52 px speaker column + message body, 1 px line_soft divider).
pub fn render_transcript_bubble(entry: &TranscriptEntry, i18n: &I18n, theme: &OrionTheme) -> Div {
    let kind = classify_speaker(&entry.speaker);
    let label = speaker_label(&entry.speaker, i18n);
    let (speaker_color, text_color) = transcript_row_tones(kind, theme);
    let font_ui = theme.typography.font_ui;
    let safe_text = redact_sensitive_text(&entry.text);

    div()
        .w_full()
        .flex()
        .flex_row()
        .items_start()
        .gap(px(10.0))
        .py(px(8.0))
        .border_b_1()
        .border_color(theme.line_soft())
        .child(
            div()
                .w(px(52.0))
                .flex_shrink_0()
                .pt(px(2.0))
                .font_family(font_ui)
                .text_size(px(11.5))
                .text_color(speaker_color)
                .child(label),
        )
        .child(
            div()
                .flex_1()
                .min_w(px(0.0))
                .font_family(font_ui)
                .text_size(px(13.0))
                .line_height(px(19.0))
                .text_color(text_color)
                .child(safe_text),
        )
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn test_render_transcript_bubble() {
        let entry = TranscriptEntry {
            id: "t_1".to_string(),
            speaker: "User".to_string(),
            text: "¿Cuál es la temperatura de la GPU?".to_string(),
            timestamp: 46000.0,
        };

        let i18n = I18n::es();
        let theme = OrionTheme::new();
        let _bubble = render_transcript_bubble(&entry, &i18n, &theme);
    }

    #[test]
    fn speaker_label_maps_user_orion_and_redacts_unknown() {
        let es = I18n::es();
        let en = I18n::en();
        assert_eq!(speaker_label("user", &es), "Tú");
        assert_eq!(speaker_label("User", &en), "You");
        assert_eq!(speaker_label("orion", &es), "OrionXn");
        assert_eq!(speaker_label("assistant", &en), "OrionXn");
        assert_eq!(speaker_label("model", &es), "OrionXn");
        let redacted = speaker_label("Bearer secret_tok_999", &es);
        assert!(!redacted.contains("secret_tok_999"));
    }

    #[test]
    fn transcript_row_tones_use_lavender_for_orionxn() {
        let theme = OrionTheme::new();
        let (orion_lbl, orion_txt) = transcript_row_tones(SpeakerKind::Orion, &theme);
        assert_eq!(orion_lbl, theme.accent_text());
        assert_eq!(orion_txt, theme.fg());

        let (user_lbl, user_txt) = transcript_row_tones(SpeakerKind::User, &theme);
        assert_eq!(user_lbl, theme.muted());
        assert_eq!(user_txt, theme.fg());
    }
}
