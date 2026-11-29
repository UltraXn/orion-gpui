//! Fixed-width tabular timestamp and status badge formatting helpers.

use gpui::Hsla;
use orion_config::i18n::{I18n, I18nKey, Locale};
use orion_protocol::os::UiRect;
use orion_protocol::tools::{ToolEventEntry, ToolExecutionStatus};
use orion_theme::{HudIcon, OrionTheme};

/// Formats an epoch timestamp in seconds to a fixed-width `HH:MM:SS` string suitable for `tabular-nums`.
pub fn format_timestamp_tabular(timestamp: f64) -> String {
    if timestamp <= 0.0 {
        return "--:--:--".to_string();
    }

    let total_secs = (timestamp as u64) % 86400;
    let hours = total_secs / 3600;
    let minutes = (total_secs % 3600) / 60;
    let seconds = total_secs % 60;

    format!("{hours:02}:{minutes:02}:{seconds:02}")
}

/// Formats an epoch timestamp in seconds to a high-precision `HH:MM:SS.mmm` string.
pub fn format_timestamp_tabular_precise(timestamp: f64) -> String {
    if timestamp <= 0.0 {
        return "--:--:--.---".to_string();
    }

    let millis = ((timestamp.fract() * 1000.0).round() as u64).min(999);
    let total_secs = (timestamp as u64) % 86400;
    let hours = total_secs / 3600;
    let minutes = (total_secs % 3600) / 60;
    let seconds = total_secs % 60;

    format!("{hours:02}:{minutes:02}:{seconds:02}.{millis:03}")
}

/// Formats a bounding UI rectangle to a compact string, e.g. `[0, 0, 1920x1080]`.
pub fn format_ui_rect(rect: Option<&UiRect>) -> String {
    match rect {
        Some(r) => format!(
            "[{}, {}, {}×{}]",
            r.x.round() as i32,
            r.y.round() as i32,
            r.width.round() as i32,
            r.height.round() as i32
        ),
        None => "[-,-,-×-]".to_string(),
    }
}

/// Returns the semantic theme color for a given tool execution status.
pub fn status_color(status: &ToolExecutionStatus, theme: &OrionTheme) -> Hsla {
    match status {
        ToolExecutionStatus::Success => theme.ok(),
        ToolExecutionStatus::Blocked => theme.bad(),
        ToolExecutionStatus::Failed => theme.warn(),
        ToolExecutionStatus::Running => theme.accent(),
        ToolExecutionStatus::Pending => theme.accent_text(),
    }
}

/// Returns the localized label for a tool execution status.
pub fn status_label(status: &ToolExecutionStatus, i18n: &I18n) -> &'static str {
    match status {
        ToolExecutionStatus::Success => i18n.t(I18nKey::ConsoleStatusSuccess),
        ToolExecutionStatus::Blocked => i18n.t(I18nKey::ConsoleStatusBlocked),
        ToolExecutionStatus::Failed => i18n.t(I18nKey::ConsoleStatusFailed),
        ToolExecutionStatus::Running => i18n.t(I18nKey::ConsoleStatusRunning),
        ToolExecutionStatus::Pending => i18n.t(I18nKey::ConsoleStatusPending),
    }
}

/// Returns a symbol/icon associated with the status (WCAG non-color-only indicator).
pub fn status_symbol(status: &ToolExecutionStatus) -> &'static str {
    match status {
        ToolExecutionStatus::Success => "✓",
        ToolExecutionStatus::Blocked => "⛔",
        ToolExecutionStatus::Failed => "✗",
        ToolExecutionStatus::Running => "⟳",
        ToolExecutionStatus::Pending => "⏳",
    }
}

/// Visual styling descriptor for a v2 tool feed status chip.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct StatusChipStyle {
    pub label: &'static str,
    pub color: Hsla,
    pub dashed: bool,
    pub strikethrough_name: bool,
}

/// Detects whether a tool entry represents a dry-run / simulated execution outcome.
///
/// Fail-closed: a simulated outcome must NEVER be labelled `"Ejecutado"` / `"Executed"`.
pub fn is_dry_run_outcome(entry: &ToolEventEntry) -> bool {
    if let Some(err) = entry.error_msg.as_deref() {
        let up = err.to_ascii_uppercase();
        if up.contains("DRY_RUN") || up.contains("DRYRUNACTIVE") || up.contains("SIMULATED") {
            return true;
        }
    }
    // `result` carries the MCP tool result; Python spans forward the same data as `attrs`
    // (deserialized into `args`). Both must be checked (FIX-15 H-2).
    entry
        .result
        .iter()
        .chain(std::iter::once(&entry.args))
        .any(json_reports_dry_run)
}

/// `true` if a tool result/attrs JSON reports a simulated outcome: `outcome:
/// "simulated_dry_run"` (serde form of `ActionOutcome::SimulatedDryRun`), `dry_run: true`,
/// or the `SIMULATED_DRY_RUN` / `DRY_RUN_SIMULATED` / `DryRunActive` markers.
fn json_reports_dry_run(value: &serde_json::Value) -> bool {
    if value.is_null() {
        return false;
    }
    if value
        .get("dry_run")
        .and_then(serde_json::Value::as_bool)
        .unwrap_or(false)
    {
        return true;
    }
    let s = value.to_string().to_ascii_uppercase();
    s.contains("SIMULATED_DRY_RUN") || s.contains("DRY_RUN_SIMULATED") || s.contains("DRYRUNACTIVE")
}

/// Resolves the v2 status chip style (`canon-violet-v2.html`).
pub fn status_chip_style(
    entry: &ToolEventEntry,
    i18n: &I18n,
    theme: &OrionTheme,
) -> StatusChipStyle {
    if !matches!(
        entry.status,
        ToolExecutionStatus::Blocked | ToolExecutionStatus::Failed
    ) && is_dry_run_outcome(entry)
    {
        return StatusChipStyle {
            label: i18n.console_status_simulated(),
            color: theme.warn(),
            dashed: true,
            strikethrough_name: false,
        };
    }

    match entry.status {
        ToolExecutionStatus::Success => StatusChipStyle {
            label: i18n.t(I18nKey::ConsoleStatusSuccess),
            color: theme.ok(),
            dashed: false,
            strikethrough_name: false,
        },
        ToolExecutionStatus::Pending => StatusChipStyle {
            label: i18n.t(I18nKey::ConsoleStatusPending),
            color: theme.accent_text(),
            dashed: true,
            strikethrough_name: false,
        },
        ToolExecutionStatus::Running => StatusChipStyle {
            label: i18n.t(I18nKey::ConsoleStatusRunning),
            color: theme.accent_text(),
            dashed: true,
            strikethrough_name: false,
        },
        ToolExecutionStatus::Blocked => StatusChipStyle {
            label: i18n.t(I18nKey::ConsoleStatusBlocked),
            color: theme.bad(),
            dashed: false,
            strikethrough_name: true,
        },
        ToolExecutionStatus::Failed => StatusChipStyle {
            label: i18n.t(I18nKey::ConsoleStatusFailed),
            color: theme.bad(),
            dashed: false,
            strikethrough_name: false,
        },
    }
}

/// Formats an epoch timestamp in seconds to compact `HH:MM` (`04:31`) for v2 tool rows.
pub fn format_time_hm(timestamp: f64) -> String {
    if !timestamp.is_finite() || timestamp <= 0.0 {
        return "--:--".to_string();
    }
    let total_secs = (timestamp as u64) % 86400;
    let hours = total_secs / 3600;
    let minutes = (total_secs % 3600) / 60;
    format!("{hours:02}:{minutes:02}")
}

/// Parses an ISO-8601 / RFC3339 timestamp string (e.g. Python `desktop_hud.py` `ts`)
/// into `HH:MM` UTC without external datetime dependencies.
pub fn parse_iso_hm_utc(raw: &str) -> Option<String> {
    let s = raw.trim();
    let bytes = s.as_bytes();
    // Minimum: YYYY-MM-DDTHH:MM (16 bytes)
    if bytes.len() < 16 {
        return None;
    }
    let is_digits = |slice: &[u8]| slice.iter().all(u8::is_ascii_digit);
    if !is_digits(&bytes[0..4])
        || bytes[4] != b'-'
        || !is_digits(&bytes[5..7])
        || bytes[7] != b'-'
        || !is_digits(&bytes[8..10])
    {
        return None;
    }
    let month: u32 = s[5..7].parse().ok()?;
    let day: u32 = s[8..10].parse().ok()?;
    if !(1..=12).contains(&month) || !(1..=31).contains(&day) {
        return None;
    }
    if !matches!(bytes[10], b'T' | b't' | b' ') {
        return None;
    }
    if !is_digits(&bytes[11..13]) || bytes[13] != b':' || !is_digits(&bytes[14..16]) {
        return None;
    }
    let hh: i32 = s[11..13].parse().ok()?;
    let mm: i32 = s[14..16].parse().ok()?;
    if !(0..=23).contains(&hh) || !(0..=59).contains(&mm) {
        return None;
    }

    let mut rest = &s[16..];
    if let Some(after_colon) = rest.strip_prefix(':') {
        if after_colon.len() < 2 || !is_digits(&after_colon.as_bytes()[..2]) {
            return None;
        }
        let ss: u32 = after_colon[..2].parse().ok()?;
        if ss > 60 {
            return None;
        }
        rest = &after_colon[2..];
        if let Some(after_dot) = rest.strip_prefix('.') {
            let frac_len = after_dot.bytes().take_while(u8::is_ascii_digit).count();
            if frac_len == 0 {
                return None;
            }
            rest = &after_dot[frac_len..];
        }
    }

    let offset_mins: i32 = if rest.is_empty() || rest.eq_ignore_ascii_case("Z") {
        0
    } else {
        let tz = rest.strip_prefix('+').or_else(|| rest.strip_prefix('-'))?;
        let sign = if rest.starts_with('-') { -1 } else { 1 };
        let (tz_h, tz_m) = if tz.len() == 5 && tz.as_bytes()[2] == b':' {
            (&tz[0..2], &tz[3..5])
        } else if tz.len() == 4 {
            (&tz[0..2], &tz[2..4])
        } else {
            return None;
        };
        if !is_digits(tz_h.as_bytes()) || !is_digits(tz_m.as_bytes()) {
            return None;
        }
        let oh: i32 = tz_h.parse().ok()?;
        let om: i32 = tz_m.parse().ok()?;
        if !(0..=23).contains(&oh) || !(0..=59).contains(&om) {
            return None;
        }
        sign * (oh * 60 + om)
    };

    let utc_mins = (hh * 60 + mm - offset_mins).rem_euclid(24 * 60);
    Some(format!("{:02}:{:02}", utc_mins / 60, utc_mins % 60))
}

/// Formats a tool entry's time as `HH:MM` UTC, using `timestamp` when positive/finite,
/// or falling back to parsing ISO-8601 `timestamp_str`.
pub fn format_entry_time_hm(timestamp: f64, timestamp_str: Option<&str>) -> Option<String> {
    if timestamp.is_finite() && timestamp > 0.0 {
        return Some(format_time_hm(timestamp));
    }
    timestamp_str.and_then(parse_iso_hm_utc)
}

/// Formats tool duration cleanly with locale-aware seconds (`41 ms`, `1,2 s` / `1.2 s`).
pub fn duration_label(duration_ms: f64, locale: Locale) -> String {
    if !duration_ms.is_finite() || duration_ms < 0.0 {
        return "0 ms".to_string();
    }
    if duration_ms < 1000.0 {
        format!("{:.0} ms", duration_ms)
    } else {
        let secs = duration_ms / 1000.0;
        let raw = format!("{secs:.1} s");
        match locale {
            Locale::Es => raw.replace('.', ","),
            Locale::En => raw,
        }
    }
}

/// Selects the Lucide icon for a tool feed row based on status and tool name.
pub fn tool_icon_for(name: &str, status: &ToolExecutionStatus) -> HudIcon {
    if matches!(status, ToolExecutionStatus::Blocked) {
        return HudIcon::Ban;
    }
    let lower = name.trim().to_ascii_lowercase();
    if lower.contains("hotkey") || lower.contains("type_text") || lower.contains("key") {
        HudIcon::Keyboard
    } else if lower.contains("window") || lower.contains("ui_tree") || lower.contains("invoke") {
        HudIcon::AppWindow
    } else if lower.contains("sirius")
        || lower.contains("browser")
        || lower.contains("extract")
        || lower.contains("web")
    {
        HudIcon::Compass
    } else if lower.contains("status")
        || lower.contains("telemetry")
        || lower.contains("health")
        || lower.contains("gpu")
    {
        HudIcon::Activity
    } else {
        HudIcon::Terminal
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn test_format_timestamp_tabular() {
        // 13:45:30 -> 13*3600 + 45*60 + 30 = 46800 + 2700 + 30 = 49530
        let ts = 49530.456;
        assert_eq!(format_timestamp_tabular(ts), "13:45:30");
        assert_eq!(format_timestamp_tabular_precise(ts), "13:45:30.456");
        assert_eq!(format_timestamp_tabular(0.0), "--:--:--");
    }

    #[test]
    fn test_format_ui_rect() {
        let rect = UiRect::new(10.0, 20.0, 800.0, 600.0);
        assert_eq!(format_ui_rect(Some(&rect)), "[10, 20, 800×600]");
        assert_eq!(format_ui_rect(None), "[-,-,-×-]");
    }

    #[test]
    fn test_status_symbol_and_labels() {
        let i18n_es = I18n::es();
        let i18n_en = I18n::en();

        assert_eq!(status_symbol(&ToolExecutionStatus::Success), "✓");
        assert_eq!(status_symbol(&ToolExecutionStatus::Blocked), "⛔");

        assert_eq!(
            status_label(&ToolExecutionStatus::Success, &i18n_es),
            "Ejecutado"
        );
        assert_eq!(
            status_label(&ToolExecutionStatus::Success, &i18n_en),
            "Executed"
        );
        assert_eq!(
            status_label(&ToolExecutionStatus::Blocked, &i18n_es),
            "Bloqueado"
        );
        assert_eq!(
            status_label(&ToolExecutionStatus::Blocked, &i18n_en),
            "Blocked"
        );
        // Q4-12: `Failed` is localized too.
        assert_eq!(
            status_label(&ToolExecutionStatus::Failed, &i18n_es),
            "Fallido"
        );
        assert_eq!(
            status_label(&ToolExecutionStatus::Failed, &i18n_en),
            "Failed"
        );
    }

    #[test]
    fn status_chip_style_matches_v2_and_dry_run_never_executed() {
        use orion_protocol::tools::ToolEventEntry;
        use serde_json::json;

        let es = I18n::es();
        let theme = OrionTheme::new();

        let ok_entry = ToolEventEntry::new("os_focus_window", json!({}), 100.0)
            .with_result(json!({"ok": true}), ToolExecutionStatus::Success);
        let ok_st = status_chip_style(&ok_entry, &es, &theme);
        assert_eq!(ok_st.label, "Ejecutado");
        assert_eq!(ok_st.color, theme.ok());
        assert!(!ok_st.dashed);
        assert!(!ok_st.strikethrough_name);

        let pending_entry = ToolEventEntry::new("os_send_hotkey", json!({}), 100.0);
        let pend_st = status_chip_style(&pending_entry, &es, &theme);
        assert_eq!(pend_st.label, "Esperando");
        assert_eq!(pend_st.color, theme.accent_text());
        assert!(pend_st.dashed);

        let blocked_entry = ToolEventEntry::new("os_send_hotkey", json!({}), 100.0)
            .with_result(json!({"blocked": true}), ToolExecutionStatus::Blocked);
        let blk_st = status_chip_style(&blocked_entry, &es, &theme);
        assert_eq!(blk_st.label, "Bloqueado");
        assert_eq!(blk_st.color, theme.bad());
        assert!(blk_st.strikethrough_name);

        // Fail-closed: dry-run simulated outcome must NEVER be labelled "Ejecutado".
        let dry_entry = ToolEventEntry::new("os_send_hotkey", json!({}), 100.0).with_result(
            json!({"status": "DRY_RUN_SIMULATED", "dry_run": true}),
            ToolExecutionStatus::Success,
        );
        let dry_st = status_chip_style(&dry_entry, &es, &theme);
        assert_eq!(dry_st.label, "Simulado");
        assert_ne!(dry_st.label, "Ejecutado");
        assert_eq!(dry_st.color, theme.warn());
    }

    #[test]
    fn duration_label_and_tool_icons_match_v2() {
        use orion_config::i18n::Locale;
        use orion_theme::HudIcon;

        assert_eq!(duration_label(41.0, Locale::Es), "41 ms");
        assert_eq!(duration_label(1200.0, Locale::Es), "1,2 s");
        assert_eq!(duration_label(1200.0, Locale::En), "1.2 s");

        assert_eq!(
            tool_icon_for("os_send_hotkey", &ToolExecutionStatus::Pending),
            HudIcon::Keyboard
        );
        assert_eq!(
            tool_icon_for("os_send_hotkey", &ToolExecutionStatus::Blocked),
            HudIcon::Ban
        );
        assert_eq!(
            tool_icon_for("os_focus_window", &ToolExecutionStatus::Success),
            HudIcon::AppWindow
        );
        assert_eq!(
            tool_icon_for("sirius_extract_page", &ToolExecutionStatus::Success),
            HudIcon::Compass
        );
        assert_eq!(
            tool_icon_for("node_status", &ToolExecutionStatus::Success),
            HudIcon::Activity
        );
    }
}
