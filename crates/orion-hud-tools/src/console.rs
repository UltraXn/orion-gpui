//! Composite Sliding Tools & OS Console component for Orion GPUI HUD.
//!
//! Integrates Live Tool Execution Logs, Live Voice Transcript, and
//! Windows UI Automation Drawer in a collapsible / sliding multi-tab panel.

use std::cell::RefCell;
use std::collections::{HashMap, HashSet};
use std::rc::Rc;
use std::time::Instant;

use gpui::{
    ClickEvent, Context, Div, EventEmitter, FontWeight, Hsla, IntoElement, Point, Render,
    ScrollHandle, Stateful, Window, div, prelude::*, px, transparent_black,
};
use orion_config::i18n::{I18n, I18nKey, Locale};
use orion_protocol::CodingJobSummary;
use orion_protocol::os::{UiElementNode, WindowInfo};
use orion_protocol::tools::ToolEventEntry;
use orion_protocol::voice::TranscriptEntry;
use orion_state::{ApprovalArmGate, HudSnapshot, PendingOsAction};
use orion_theme::OrionTheme;

use crate::approval_card::{current_unix_secs, render_approval_card};
use crate::os_drawer::{OsDecisionHandler, render_os_drawer_with_handlers};
use crate::tools_feed::{
    AutoScrollToggleHandler, CodingJobAbortHandler, ToolCardTexts, ToolFeedConfig,
    ToolFeedRenderOptions, ToolToggleHandler, render_tool_feed_cached, tool_card_texts,
    tool_entry_key,
};
use crate::transcript::{TranscriptConfig, render_transcript_feed_scrolled};

#[derive(Debug, Clone)]
struct CachedToolPreview {
    entry: ToolEventEntry,
    is_expanded: bool,
    config: ToolFeedConfig,
    locale: Locale,
    texts: ToolCardTexts,
}

/// Human decision on a pending OS action, emitted when Approve / Deny is clicked.
///
/// The host (orion-app) subscribes and forwards it to the OS action executor.
#[derive(Clone, PartialEq, Eq)]
pub struct OsActionDecision {
    pub token: String,
    pub approve: bool,
}

impl std::fmt::Debug for OsActionDecision {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("OsActionDecision")
            .field("token", &"[REDACTED]")
            .field("approve", &self.approve)
            .finish()
    }
}

/// Returns the 2 px tab underline color: brand violet `#8C4AF0` when active, transparent otherwise.
pub fn active_tab_underline_color(is_active: bool, theme: &OrionTheme) -> Hsla {
    if is_active {
        theme.accent()
    } else {
        transparent_black()
    }
}

/// Active view tab in the Tools & OS Console panel.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub enum ConsoleTab {
    #[default]
    Tools,
    Transcript,
    OsAutomation,
}

impl ConsoleTab {
    pub fn label(&self, i18n: &I18n) -> &'static str {
        match self {
            Self::Tools => i18n.t(I18nKey::ConsoleToolFeed),
            Self::Transcript => i18n.t(I18nKey::ConsoleLiveTranscription),
            Self::OsAutomation => i18n.t(I18nKey::OsDrawerTitle),
        }
    }
}

/// Composite Sliding Events/Tools Console + Transcription + OS Automation Inspector.
pub struct ToolsAndOsConsole {
    pub active_tab: ConsoleTab,
    pub is_expanded: bool,
    pub auto_follow_transcript: bool,
    pub tool_entries: Vec<ToolEventEntry>,
    /// Expanded cards, keyed by [`tool_entry_key`] (span id) so they survive ring shifts.
    pub expanded_tool_keys: HashSet<String>,
    pub transcript_entries: Vec<TranscriptEntry>,
    pub active_windows: Vec<WindowInfo>,
    pub foreground_tree: Option<UiElementNode>,
    pub pending_actions: Vec<PendingOsAction>,
    pub coding_jobs: Vec<CodingJobSummary>,
    pub on_abort: Option<CodingJobAbortHandler>,
    pub feed_config: ToolFeedConfig,
    pub transcript_config: TranscriptConfig,
    pub i18n: I18n,
    pub theme: OrionTheme,
    tools_scroll: ScrollHandle,
    transcript_scroll: ScrollHandle,
    os_scroll: ScrollHandle,
    preview_cache: RefCell<HashMap<String, CachedToolPreview>>,
    /// Click-arming gate (600 ms before Approve accepts clicks) for the visible front card ONLY.
    visible_approval_gate: Option<(String, ApprovalArmGate)>,
    #[cfg(test)]
    preview_cache_misses: std::cell::Cell<usize>,
}

impl EventEmitter<OsActionDecision> for ToolsAndOsConsole {}

impl ToolsAndOsConsole {
    /// Creates a new `ToolsAndOsConsole` with the given i18n coordinator and theme tokens.
    pub fn new(i18n: I18n, theme: OrionTheme) -> Self {
        Self {
            active_tab: ConsoleTab::Tools,
            is_expanded: true,
            auto_follow_transcript: true,
            tool_entries: Vec::new(),
            expanded_tool_keys: HashSet::new(),
            transcript_entries: Vec::new(),
            active_windows: Vec::new(),
            foreground_tree: None,
            pending_actions: Vec::new(),
            coding_jobs: Vec::new(),
            on_abort: None,
            feed_config: ToolFeedConfig::default(),
            transcript_config: TranscriptConfig::default(),
            i18n,
            theme,
            tools_scroll: ScrollHandle::new(),
            transcript_scroll: ScrollHandle::new(),
            os_scroll: ScrollHandle::new(),
            preview_cache: RefCell::new(HashMap::new()),
            visible_approval_gate: None,
            #[cfg(test)]
            preview_cache_misses: std::cell::Cell::new(0),
        }
    }

    fn sync_visible_arm_gate_at(&mut self, now: Instant) {
        match self.pending_actions.first() {
            Some(front) => {
                let same_front = self
                    .visible_approval_gate
                    .as_ref()
                    .is_some_and(|(tok, _)| tok == &front.confirmation_token);
                if !same_front {
                    self.visible_approval_gate =
                        Some((front.confirmation_token.clone(), ApprovalArmGate::new(now)));
                }
            }
            None => {
                self.visible_approval_gate = None;
            }
        }
    }

    /// Rearms the currently visible approval card so Approve waits a fresh 600 ms
    /// (e.g. when reopening the drawer).
    pub fn rearm_visible_approval(&mut self) {
        self.rearm_visible_approval_at(Instant::now());
    }

    pub(crate) fn rearm_visible_approval_at(&mut self, now: Instant) {
        if let Some(front) = self.pending_actions.first() {
            self.visible_approval_gate =
                Some((front.confirmation_token.clone(), ApprovalArmGate::new(now)));
        } else {
            self.visible_approval_gate = None;
        }
    }

    #[cfg(test)]
    pub(crate) fn visible_approval_arm_gate(&self) -> Option<(&str, ApprovalArmGate)> {
        self.visible_approval_gate
            .as_ref()
            .map(|(tok, gate)| (tok.as_str(), *gate))
    }

    /// Sets an interactive abort handler for active coding jobs.
    pub fn set_on_abort(&mut self, handler: CodingJobAbortHandler) {
        self.on_abort = Some(handler);
    }

    /// Synchronizes console data from a reactive `HudSnapshot`.
    pub fn update_from_snapshot(&mut self, snapshot: &HudSnapshot, cx: Option<&mut Context<Self>>) {
        self.update_from_snapshot_at(snapshot, Instant::now(), cx);
    }

    pub(crate) fn update_from_snapshot_at(
        &mut self,
        snapshot: &HudSnapshot,
        now: Instant,
        cx: Option<&mut Context<Self>>,
    ) {
        let tools_changed = self.tool_entries != snapshot.tool_entries;
        let transcript_changed = self.transcript_entries != snapshot.transcript_entries;
        if tools_changed {
            self.tool_entries = snapshot.tool_entries.clone();
        }
        if transcript_changed {
            self.transcript_entries = snapshot.transcript_entries.clone();
        }
        self.active_windows = snapshot.uia.top_level_windows.clone();
        self.foreground_tree = snapshot.uia.foreground_tree.clone();
        self.pending_actions = snapshot.pending_actions.clone();
        self.coding_jobs = snapshot.coding_jobs.clone();

        // Arm ONLY the visible front card; queued cards wait until promoted to slot 0.
        self.sync_visible_arm_gate_at(now);

        // Forget expanded cards that are no longer in the ring.
        let live: HashSet<String> = self
            .tool_entries
            .iter()
            .enumerate()
            .map(|(i, e)| tool_entry_key(e, i))
            .collect();
        self.expanded_tool_keys.retain(|k| live.contains(k));

        if tools_changed {
            let _ = self.resolve_tool_card_texts();
        }

        // Follow new content: the tool feed shows newest first (top), the transcript
        // newest last (bottom).
        if tools_changed && self.feed_config.auto_scroll {
            self.tools_scroll.set_offset(Point::default());
        }
        if transcript_changed && self.auto_follow_transcript {
            self.transcript_scroll.scroll_to_bottom();
        }

        if let Some(cx) = cx {
            cx.notify();
        }
    }

    /// Switches the active view tab.
    pub fn set_tab(&mut self, tab: ConsoleTab, cx: Option<&mut Context<Self>>) {
        self.active_tab = tab;
        if let Some(cx) = cx {
            cx.notify();
        }
    }

    /// Updates the active UI theme tokens.
    pub fn set_theme(&mut self, theme: OrionTheme) {
        self.theme = theme;
    }

    /// Toggles the collapsed/expanded sliding drawer state.
    pub fn toggle_expanded(&mut self, cx: Option<&mut Context<Self>>) {
        self.is_expanded = !self.is_expanded;
        if let Some(cx) = cx {
            cx.notify();
        }
    }

    /// Toggles auto-scroll behavior for the tools execution feed.
    pub fn toggle_auto_scroll(&mut self, cx: Option<&mut Context<Self>>) {
        self.feed_config.auto_scroll = !self.feed_config.auto_scroll;
        if self.feed_config.auto_scroll {
            self.tools_scroll.set_offset(Point::default());
        }
        if let Some(cx) = cx {
            cx.notify();
        }
    }

    /// Sets explicit auto-scroll state (e.g. paused when the user scrolls up).
    pub fn set_auto_scroll(&mut self, enabled: bool, cx: Option<&mut Context<Self>>) {
        self.feed_config.auto_scroll = enabled;
        if let Some(cx) = cx {
            cx.notify();
        }
    }

    /// Returns true if auto-scroll is currently active in the tools feed.
    pub fn is_auto_scroll_enabled(&self) -> bool {
        self.feed_config.auto_scroll
    }

    /// Toggles expanded details view for the tool entry currently at `index`.
    pub fn toggle_tool_entry_expanded(&mut self, index: usize, cx: Option<&mut Context<Self>>) {
        if let Some(entry) = self.tool_entries.get(index) {
            let key = tool_entry_key(entry, index);
            self.toggle_tool_entry_key(&key, cx);
        }
    }

    /// Toggles expanded details view for the tool entry with expansion `key`.
    pub fn toggle_tool_entry_key(&mut self, key: &str, cx: Option<&mut Context<Self>>) {
        if !self.expanded_tool_keys.remove(key) {
            self.expanded_tool_keys.insert(key.to_string());
        }
        if let Some(cx) = cx {
            cx.notify();
        }
    }

    /// Returns true if the tool entry currently at `index` is expanded.
    pub fn is_tool_entry_expanded(&self, index: usize) -> bool {
        self.tool_entries
            .get(index)
            .is_some_and(|e| self.expanded_tool_keys.contains(&tool_entry_key(e, index)))
    }

    /// Expands all currently visible tool entries.
    pub fn expand_all_tool_entries(&mut self, cx: Option<&mut Context<Self>>) {
        for (idx, entry) in self.tool_entries.iter().enumerate() {
            self.expanded_tool_keys.insert(tool_entry_key(entry, idx));
        }
        if let Some(cx) = cx {
            cx.notify();
        }
    }

    /// Collapses all currently expanded tool entries.
    pub fn collapse_all_tool_entries(&mut self, cx: Option<&mut Context<Self>>) {
        self.expanded_tool_keys.clear();
        if let Some(cx) = cx {
            cx.notify();
        }
    }

    /// Toggles auto-follow behavior in the transcript feed.
    pub fn toggle_auto_follow(&mut self, cx: Option<&mut Context<Self>>) {
        self.auto_follow_transcript = !self.auto_follow_transcript;
        self.transcript_config.auto_follow = self.auto_follow_transcript;
        if let Some(cx) = cx {
            cx.notify();
        }
    }

    /// Clears local tool execution logs and reset expanded indices.
    pub fn clear_tool_logs(&mut self, cx: Option<&mut Context<Self>>) {
        self.tool_entries.clear();
        self.expanded_tool_keys.clear();
        self.preview_cache.borrow_mut().clear();
        if let Some(cx) = cx {
            cx.notify();
        }
    }

    /// Resolves redacted/formatted card texts for the visible window (`max_display_items`),
    /// reusing cached entries whenever `(entry, is_expanded, feed_config, locale)` match.
    pub(crate) fn resolve_tool_card_texts(&self) -> Vec<ToolCardTexts> {
        let entries = &self.tool_entries;
        if entries.is_empty() || self.feed_config.max_display_items == 0 {
            self.preview_cache.borrow_mut().clear();
            return Vec::new();
        }
        let start_idx = entries
            .len()
            .saturating_sub(self.feed_config.max_display_items);
        let visible = &entries[start_idx..];
        let locale = self.i18n.locale();
        let mut cache = self.preview_cache.borrow_mut();
        let mut live_keys = HashSet::with_capacity(visible.len());
        let mut out = Vec::with_capacity(visible.len());

        for (offset, entry) in visible.iter().enumerate() {
            let idx = start_idx + offset;
            let key = tool_entry_key(entry, idx);
            let is_expanded = self.expanded_tool_keys.contains(&key);
            live_keys.insert(key.clone());

            let hit = cache.get(&key).filter(|cached| {
                cached.is_expanded == is_expanded
                    && cached.config == self.feed_config
                    && cached.locale == locale
                    && cached.entry == *entry
            });

            let texts = match hit {
                Some(cached) => cached.texts.clone(),
                None => {
                    #[cfg(test)]
                    self.preview_cache_misses
                        .set(self.preview_cache_misses.get() + 1);
                    let texts = tool_card_texts(entry, is_expanded, &self.feed_config, &self.i18n);
                    cache.insert(
                        key,
                        CachedToolPreview {
                            entry: entry.clone(),
                            is_expanded,
                            config: self.feed_config,
                            locale,
                            texts: texts.clone(),
                        },
                    );
                    texts
                }
            };
            out.push(texts);
        }

        cache.retain(|k, _| live_keys.contains(k));
        out
    }

    /// Records the human decision on a pending action: removes it from the local list and
    /// returns the decision to forward, or `None` if the token is not pending.
    pub fn decide_action(
        &mut self,
        token: &str,
        approve: bool,
        cx: Option<&mut Context<Self>>,
    ) -> Option<OsActionDecision> {
        self.decide_action_at(token, approve, Instant::now(), cx)
    }

    pub(crate) fn decide_action_at(
        &mut self,
        token: &str,
        approve: bool,
        now: Instant,
        cx: Option<&mut Context<Self>>,
    ) -> Option<OsActionDecision> {
        let before = self.pending_actions.len();
        self.pending_actions
            .retain(|a| a.confirmation_token != token);
        let found = self.pending_actions.len() != before;
        // Any newly promoted front card must start a fresh 600 ms arming delay.
        self.sync_visible_arm_gate_at(now);
        if let Some(cx) = cx {
            cx.notify();
        }
        found.then(|| OsActionDecision {
            token: token.to_string(),
            approve,
        })
    }

    /// Approves a pending confirmation action by token (see [`Self::decide_action`]).
    pub fn approve_action(
        &mut self,
        token: &str,
        cx: Option<&mut Context<Self>>,
    ) -> Option<OsActionDecision> {
        self.decide_action(token, true, cx)
    }

    /// Denies a pending confirmation action by token (see [`Self::decide_action`]).
    pub fn deny_action(
        &mut self,
        token: &str,
        cx: Option<&mut Context<Self>>,
    ) -> Option<OsActionDecision> {
        self.decide_action(token, false, cx)
    }

    /// Returns whether at least one pending OS approval card is currently visible.
    pub fn has_pending_approval(&self) -> bool {
        !self.pending_actions.is_empty()
    }

    /// Denies the currently visible top pending approval card (used by `Esc` hotkey).
    pub fn deny_first_pending(
        &mut self,
        cx: Option<&mut Context<Self>>,
    ) -> Option<OsActionDecision> {
        let token = self.pending_actions.first()?.confirmation_token.clone();
        self.deny_action(&token, cx)
    }

    /// Returns the `(tools_count, transcript_count_opt, automation_pending_count)` for the v2 tabs bar.
    pub fn tab_counts(&self) -> (usize, Option<usize>, usize) {
        (self.tool_entries.len(), None, self.pending_actions.len())
    }

    /// Renders the 40 px v2 tab navigation bar with 2 px violet active underline and mono count pills.
    fn render_header(&self, cx: &mut Context<Self>) -> Div {
        let (tools_count, transcript_count, pending_count) = self.tab_counts();
        let theme = self.theme;
        let font_ui = theme.typography.font_ui;
        let font_mono = theme.typography.font_mono;
        let has_approval_above = !self.pending_actions.is_empty();

        let tab_btn = |tab: ConsoleTab, count_opt: Option<usize>, is_active: bool| {
            let label = tab.label(&self.i18n);
            let text_col = if is_active { theme.fg() } else { theme.muted() };
            let underline = active_tab_underline_color(is_active, &theme);

            let mut btn = div()
                .id(("console_tab", tab as usize))
                .on_click(cx.listener(move |this, _: &ClickEvent, _, cx| {
                    this.set_tab(tab, Some(cx));
                }))
                .h_full()
                .flex()
                .flex_row()
                .items_center()
                .gap(px(7.0))
                .border_b_2()
                .border_color(underline)
                .cursor_pointer()
                .child(
                    div()
                        .font_family(font_ui)
                        .text_size(px(12.5))
                        .text_color(text_col)
                        .child(label),
                );

            if let Some(count) = count_opt.filter(|&c| c > 0) {
                btn = btn.child(
                    div()
                        .px(px(5.0))
                        .py(px(1.0))
                        .bg(theme.elevated())
                        .rounded(px(4.0))
                        .font_family(font_mono)
                        .font_weight(FontWeight::MEDIUM)
                        .text_size(px(10.5))
                        .text_color(theme.muted())
                        .child(count.to_string()),
                );
            }

            btn
        };

        let tools_tab = tab_btn(
            ConsoleTab::Tools,
            Some(tools_count),
            self.active_tab == ConsoleTab::Tools,
        );
        let transcript_tab = tab_btn(
            ConsoleTab::Transcript,
            transcript_count,
            self.active_tab == ConsoleTab::Transcript,
        );
        let os_tab = tab_btn(
            ConsoleTab::OsAutomation,
            Some(pending_count),
            self.active_tab == ConsoleTab::OsAutomation,
        );

        let mut bar = div()
            .w_full()
            .h(px(40.0))
            .flex_shrink_0()
            .px(px(16.0))
            .border_b_1()
            .border_color(theme.line())
            .flex()
            .flex_row()
            .gap(px(18.0))
            .child(tools_tab)
            .child(transcript_tab)
            .child(os_tab);

        if has_approval_above {
            bar = bar.border_t_1();
        }
        bar
    }

    /// Renders the active tab body (a scroll container that fills the remaining height).
    fn render_body(&self, cx: &mut Context<Self>) -> Stateful<Div> {
        match self.active_tab {
            ConsoleTab::Tools => {
                let weak = cx.weak_entity();
                let on_toggle: ToolToggleHandler = {
                    let weak = weak.clone();
                    Rc::new(move |key, _window, app| {
                        let _ =
                            weak.update(app, |this, cx| this.toggle_tool_entry_key(key, Some(cx)));
                    })
                };
                let on_auto_scroll: AutoScrollToggleHandler = {
                    let weak = weak.clone();
                    Rc::new(move |_window, app| {
                        let _ = weak.update(app, |this, cx| this.toggle_auto_scroll(Some(cx)));
                    })
                };
                let precomputed = self.resolve_tool_card_texts();
                render_tool_feed_cached(
                    &self.tool_entries,
                    Some(&self.expanded_tool_keys),
                    &self.feed_config,
                    &self.i18n,
                    &self.theme,
                    ToolFeedRenderOptions {
                        on_toggle: Some(&on_toggle),
                        on_auto_scroll: Some(&on_auto_scroll),
                        scroll: Some(&self.tools_scroll),
                        precomputed_texts: Some(&precomputed),
                        coding_jobs: Some(&self.coding_jobs),
                        on_abort: self.on_abort.as_ref(),
                    },
                )
            }
            ConsoleTab::Transcript => render_transcript_feed_scrolled(
                &self.transcript_entries,
                &self.transcript_config,
                &self.i18n,
                &self.theme,
                Some(&self.transcript_scroll),
            ),
            ConsoleTab::OsAutomation => render_os_drawer_with_handlers(
                &self.active_windows,
                self.foreground_tree.as_ref(),
                &[],
                &self.i18n,
                &self.theme,
                None,
                Some(&self.os_scroll),
            ),
        }
    }
}

impl Render for ToolsAndOsConsole {
    fn render(&mut self, _window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        self.sync_visible_arm_gate_at(Instant::now());
        let header = self.render_header(cx);
        let mut panel = div().flex().flex_col().size_full().bg(self.theme.cell());

        // Elevated approval card sits ABOVE the tabs whenever a decision waits on Nero.
        if let Some(pending) = self.pending_actions.first() {
            let arm_gate = self
                .visible_approval_gate
                .as_ref()
                .filter(|(tok, _)| tok == &pending.confirmation_token)
                .map(|(_, gate)| *gate)
                .unwrap_or_else(|| ApprovalArmGate::new(Instant::now()));
            let weak = cx.weak_entity();
            let on_decision: OsDecisionHandler = Rc::new(move |token, approve, _window, app| {
                let _ = weak.update(app, |this, cx| {
                    if let Some(decision) = this.decide_action(token, approve, Some(&mut *cx)) {
                        cx.emit(decision);
                    }
                });
            });
            panel = panel.child(render_approval_card(
                pending,
                1,
                self.pending_actions.len(),
                arm_gate,
                current_unix_secs(),
                &self.i18n,
                &self.theme,
                Some(&on_decision),
            ));
        }

        panel = panel.child(header);

        if self.is_expanded {
            // `min_h(0)` lets the flex child shrink below its content so the feed scrolls.
            panel = panel.child(
                div()
                    .flex_1()
                    .min_h(px(0.0))
                    .flex()
                    .flex_col()
                    .child(self.render_body(cx)),
            );
        }

        panel
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;

    #[test]
    fn test_console_initial_state_and_tab_switching() {
        let i18n = I18n::es();
        let theme = OrionTheme::new();
        let mut console = ToolsAndOsConsole::new(i18n, theme);

        assert_eq!(console.active_tab, ConsoleTab::Tools);
        assert!(console.is_expanded);

        console.set_tab(ConsoleTab::Transcript, None);
        assert_eq!(console.active_tab, ConsoleTab::Transcript);

        console.set_tab(ConsoleTab::OsAutomation, None);
        assert_eq!(console.active_tab, ConsoleTab::OsAutomation);

        console.toggle_expanded(None);
        assert!(!console.is_expanded);
    }

    #[test]
    fn test_console_entry_expand_and_auto_scroll() {
        let i18n = I18n::es();
        let theme = OrionTheme::new();
        let mut console = ToolsAndOsConsole::new(i18n, theme);

        console
            .tool_entries
            .push(ToolEventEntry::new("test_tool", json!({}), 100.0));
        console
            .tool_entries
            .push(ToolEventEntry::new("test_tool_2", json!({}), 101.0));

        assert!(!console.is_tool_entry_expanded(0));
        console.toggle_tool_entry_expanded(0, None);
        assert!(console.is_tool_entry_expanded(0));

        console.toggle_tool_entry_expanded(0, None);
        assert!(!console.is_tool_entry_expanded(0));

        console.expand_all_tool_entries(None);
        assert!(console.is_tool_entry_expanded(0));
        assert!(console.is_tool_entry_expanded(1));

        console.collapse_all_tool_entries(None);
        assert!(!console.is_tool_entry_expanded(0));
        assert!(!console.is_tool_entry_expanded(1));

        // Auto-scroll toggle and explicit set
        assert!(console.is_auto_scroll_enabled());
        console.toggle_auto_scroll(None);
        assert!(!console.is_auto_scroll_enabled());
        console.set_auto_scroll(true, None);
        assert!(console.is_auto_scroll_enabled());
        console.set_auto_scroll(false, None);
        assert!(!console.is_auto_scroll_enabled());
    }

    #[test]
    fn test_console_pending_action_resolution() {
        let i18n = I18n::en();
        let theme = OrionTheme::new();
        let mut console = ToolsAndOsConsole::new(i18n, theme);

        let action = PendingOsAction::new(
            "tok_xyz",
            orion_protocol::os::OsActionRequest::SendHotkey {
                keys: vec!["Alt".to_string(), "F4".to_string()],
            },
            "Close window",
            50000.0,
        );

        console.pending_actions.push(action);
        assert_eq!(console.pending_actions.len(), 1);

        let decision = console.approve_action("tok_xyz", None);
        assert_eq!(console.pending_actions.len(), 0);
        assert_eq!(
            decision,
            Some(OsActionDecision {
                token: "tok_xyz".to_string(),
                approve: true
            })
        );
        // Unknown token: nothing to forward.
        assert_eq!(console.deny_action("tok_xyz", None), None);
    }

    // Q4-15: Deny produces a decision with approve = false (forwarded by the host).
    #[test]
    fn q4_15_deny_emits_a_negative_decision() {
        let mut console = ToolsAndOsConsole::new(I18n::es(), OrionTheme::new());
        console.pending_actions.push(PendingOsAction::new(
            "tok_deny",
            orion_protocol::os::OsActionRequest::ListWindows,
            "List",
            1.0,
        ));
        let decision = console.deny_action("tok_deny", None).expect("pending");
        assert!(!decision.approve);
        assert!(console.pending_actions.is_empty());
        assert!(!format!("{decision:?}").contains("tok_deny"));
    }

    // Q4-24: expansion follows the entry (by id) when the ring drops older entries.
    #[test]
    fn q4_24_expanded_state_follows_entry_id_across_ring_shift() {
        let mut console = ToolsAndOsConsole::new(I18n::es(), OrionTheme::new());
        let mk = |id: &str| {
            let mut e = ToolEventEntry::new("t", json!({}), 1.0);
            e.id = id.to_string();
            e
        };
        let snap = |ids: &[&str]| HudSnapshot {
            tool_entries: ids.iter().map(|i| mk(i)).collect(),
            ..HudSnapshot::default()
        };
        console.update_from_snapshot(&snap(&["a", "b"]), None);
        console.toggle_tool_entry_expanded(1, None); // "b"
        assert!(console.is_tool_entry_expanded(1));

        // Ring drops "a" and appends "c": "b" moves to index 0 and stays expanded.
        console.update_from_snapshot(&snap(&["b", "c"]), None);
        assert!(console.is_tool_entry_expanded(0));
        assert!(!console.is_tool_entry_expanded(1));

        // "b" leaves the ring: its key is forgotten.
        console.update_from_snapshot(&snap(&["c", "d"]), None);
        assert!(console.expanded_tool_keys.is_empty());
    }

    // Q4-09: preview cache avoids recomputing unchanged cards while invalidating safely on
    // in-place updates, expand/collapse, direct i18n/feed_config mutation, and ring eviction.
    #[test]
    fn q4_09_preview_cache_hits_and_invalidates_safely() {
        let mut console = ToolsAndOsConsole::new(I18n::es(), OrionTheme::new());
        let mk = |id: &str, name: &str| {
            let mut e = ToolEventEntry::new(name, json!({ "query": "status check ok" }), 1.0);
            e.id = id.to_string();
            e.caller = Some("voice-agent".to_string());
            e.node = Some("local".to_string());
            e.trace_id = Some("tr-1".to_string());
            e
        };

        let snap = |entries: Vec<ToolEventEntry>| HudSnapshot {
            tool_entries: entries,
            ..HudSnapshot::default()
        };

        // 1. Initial snapshot warms cache (2 misses).
        console.update_from_snapshot(&snap(vec![mk("t1", "alpha"), mk("t2", "beta")]), None);
        assert_eq!(console.preview_cache_misses.get(), 2);
        assert_eq!(console.preview_cache.borrow().len(), 2);

        // 2. Repeated resolution hits cache with zero misses.
        let texts = console.resolve_tool_card_texts();
        assert_eq!(texts.len(), 2);
        assert_eq!(console.preview_cache_misses.get(), 2);

        // 3. In-place entry update (same len and same id, new result with secret) invalidates only t1.
        let mut updated_t1 = mk("t1", "alpha");
        updated_t1.result = Some(json!({ "access_token": "fake_token_should_redact", "ok": true }));
        console.update_from_snapshot(&snap(vec![updated_t1.clone(), mk("t2", "beta")]), None);
        assert_eq!(console.preview_cache_misses.get(), 3);
        let texts_after_update = console.resolve_tool_card_texts();
        assert_eq!(console.preview_cache_misses.get(), 3);
        assert!(
            !texts_after_update[0]
                .result
                .contains("fake_token_should_redact")
        );

        // 4. Expand toggle invalidates only the toggled card and populates localized meta.
        console.toggle_tool_entry_key("t1", None);
        let expanded = console.resolve_tool_card_texts();
        assert_eq!(console.preview_cache_misses.get(), 4);
        let meta_es = expanded[0].meta.as_deref().expect("expanded meta");
        assert!(meta_es.contains("nodo:"));

        // 5. Direct `pub` field mutations (`i18n`, `feed_config`) invalidate stale entries.
        console.i18n = I18n::en();
        let en_texts = console.resolve_tool_card_texts();
        assert_eq!(console.preview_cache_misses.get(), 6);
        let meta_en = en_texts[0].meta.as_deref().expect("expanded meta en");
        assert!(meta_en.contains("node:"));

        console.feed_config.max_args_preview_chars = 10;
        let truncated = console.resolve_tool_card_texts();
        assert_eq!(console.preview_cache_misses.get(), 8);
        assert!(truncated[1].args.len() <= 13);

        // 6. Ring eviction / clear prunes dropped keys so cache stays bounded.
        console.update_from_snapshot(&snap(vec![mk("t2", "beta"), mk("t3", "gamma")]), None);
        assert_eq!(console.preview_cache.borrow().len(), 2);
        assert!(!console.preview_cache.borrow().contains_key("t1"));

        console.clear_tool_logs(None);
        assert!(console.preview_cache.borrow().is_empty());
    }

    // Q4-15: re-enabling auto-scroll resets the feed scroll offset to the top (newest first).
    #[test]
    fn q4_15_auto_scroll_reenable_resets_feed_to_top() {
        let mut console = ToolsAndOsConsole::new(I18n::es(), OrionTheme::new());
        let scrolled = gpui::point(px(0.), px(-120.));
        console.tools_scroll.set_offset(scrolled);
        assert_eq!(console.tools_scroll.offset(), scrolled);

        // Disabling auto-scroll leaves the user's scroll position untouched.
        console.toggle_auto_scroll(None);
        assert!(!console.is_auto_scroll_enabled());
        assert_eq!(console.tools_scroll.offset(), scrolled);

        // Re-enabling auto-scroll resets the feed back to the top.
        console.toggle_auto_scroll(None);
        assert!(console.is_auto_scroll_enabled());
        assert_eq!(console.tools_scroll.offset(), Point::default());
    }

    #[test]
    fn tab_counts_reflect_tools_and_pending() {
        let mut console = ToolsAndOsConsole::new(I18n::es(), OrionTheme::new());
        console
            .tool_entries
            .push(ToolEventEntry::new("os_focus_window", json!({}), 100.0));
        console
            .tool_entries
            .push(ToolEventEntry::new("node_status", json!({}), 101.0));
        console.pending_actions.push(PendingOsAction::new(
            "fake_tok_tab_1",
            orion_protocol::os::OsActionRequest::ListWindows,
            "Listar",
            102.0,
        ));
        assert_eq!(console.tab_counts(), (2, None, 1));
    }

    #[test]
    fn active_tab_underline_is_accent() {
        let theme = OrionTheme::new();
        assert_eq!(active_tab_underline_color(true, &theme), theme.accent());
        assert_eq!(active_tab_underline_color(false, &theme).a, 0.0);
    }
}
