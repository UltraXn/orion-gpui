//! GPUI Emotional Mood Panel (`MoodBadgePanel`) for OrionXn (canon-violet-v2).
//!
//! Layout (`300 px` bottom-left right column, `#0A0A0A` cell):
//! - Header row (`.nm`): Lucide icon in lavender (`#B993FF`, zero emoji) + 18 px SemiBold mood name
//!   + right-aligned subtitle chip (`Modo ingeniero`).
//! - Description (`.ds`): 12 px muted copy.
//! - 3 trait rows (`.tr2`): `Energía`, `Paciencia`, `Sarcasmo` with 20-segment progress bars
//!   (`#8C4AF0` filled, `#262626` track) and right-aligned tabular mono value (`85`, `90`, `35`).

use gpui::{Context, Div, FontWeight, IntoElement, Render, Window, div, prelude::*, px, svg};
use orion_config::i18n::I18n;
use orion_protocol::mood::MoodSnapshot;
use orion_state::HudSnapshot;
use orion_theme::OrionTheme;

use crate::metrics::{
    AffinityMetrics, MOOD_BAR_SEGMENTS, MoodPresentation, MoodTelemetry, mood_icon, segments_filled,
};

/// GPUI component representing the emotional mood cell in the HUD.
pub struct MoodBadgePanel {
    pub mood: MoodSnapshot,
    pub i18n: I18n,
    pub theme: OrionTheme,
    pub is_expanded: bool,
    pub transition_epoch: usize,
    pub affinity: Option<AffinityMetrics>,
}

impl MoodBadgePanel {
    /// Constructs a new `MoodBadgePanel` with initial default chill mood.
    pub fn new(i18n: I18n, theme: OrionTheme) -> Self {
        Self {
            mood: MoodSnapshot::default(),
            i18n,
            theme,
            is_expanded: false,
            transition_epoch: 0,
            affinity: None,
        }
    }

    /// Synchronizes panel state from a reactive `HudSnapshot`.
    pub fn update_from_snapshot(&mut self, snapshot: &HudSnapshot, cx: Option<&mut Context<Self>>) {
        if self.mood.current_mood != snapshot.mood.current_mood {
            self.transition_epoch = self.transition_epoch.wrapping_add(1);
        }
        self.mood = snapshot.mood.clone();
        if let Some(cx) = cx {
            cx.notify();
        }
    }

    /// Updates internal mood snapshot directly.
    pub fn update_mood(&mut self, mood: &MoodSnapshot, cx: Option<&mut Context<Self>>) {
        if self.mood.current_mood != mood.current_mood {
            self.transition_epoch = self.transition_epoch.wrapping_add(1);
        }
        self.mood = mood.clone();
        if let Some(cx) = cx {
            cx.notify();
        }
    }

    /// Sets or updates user affinity metrics (kept for state compatibility; hidden in v2 view).
    pub fn set_affinity(
        &mut self,
        affinity: Option<AffinityMetrics>,
        cx: Option<&mut Context<Self>>,
    ) {
        self.affinity = affinity;
        if let Some(cx) = cx {
            cx.notify();
        }
    }

    /// Sets the active i18n coordinator.
    pub fn set_i18n(&mut self, i18n: I18n, cx: Option<&mut Context<Self>>) {
        self.i18n = i18n;
        if let Some(cx) = cx {
            cx.notify();
        }
    }

    /// Sets the active UI theme.
    pub fn set_theme(&mut self, theme: OrionTheme) {
        self.theme = theme;
    }

    /// Toggles expanded details view.
    pub fn toggle_expanded(&mut self, cx: Option<&mut Context<Self>>) {
        self.is_expanded = !self.is_expanded;
        if let Some(cx) = cx {
            cx.notify();
        }
    }

    /// Computes high-level telemetry and presentation data, including affinity if present.
    pub fn telemetry(&self) -> MoodTelemetry {
        MoodTelemetry::from_snapshot_with_affinity(&self.mood, self.affinity, &self.i18n)
    }

    /// Returns presentation data for the active mood.
    pub fn presentation(&self) -> MoodPresentation {
        MoodPresentation::from_mood_with_emoji(
            &self.mood.current_mood,
            &self.mood.emoji,
            &self.i18n,
        )
    }

    /// Returns the localized chip text displayed on the right of the mood header (the mood subtitle).
    pub fn mood_chip_label(&self) -> String {
        self.presentation().subtitle.to_string()
    }
}

fn render_segmented_trait_row(label: &str, pct: u8, theme: &OrionTheme) -> Div {
    let filled = segments_filled(pct as f32);
    let font_ui = theme.typography.font_ui;
    let font_mono = theme.typography.font_mono;

    let mut bar = div().flex_1().flex().flex_row().gap(px(2.0)).items_center();
    for i in 0..MOOD_BAR_SEGMENTS {
        let color = if i < filled {
            theme.accent()
        } else {
            theme.track()
        };
        bar = bar.child(div().flex_1().h(px(6.0)).rounded(px(1.0)).bg(color));
    }

    div()
        .w_full()
        .flex()
        .flex_row()
        .items_center()
        .gap(px(8.0))
        .child(
            div()
                .w(px(70.0))
                .flex_shrink_0()
                .font_family(font_ui)
                .text_size(px(11.5))
                .text_color(theme.muted())
                .child(label.to_string()),
        )
        .child(bar)
        .child(
            div()
                .w(px(34.0))
                .flex_shrink_0()
                .flex()
                .justify_end()
                .font_family(font_mono)
                .text_size(px(11.5))
                .text_color(theme.muted())
                .child(pct.to_string()),
        )
}

impl Render for MoodBadgePanel {
    fn render(&mut self, _window: &mut Window, _cx: &mut Context<Self>) -> impl IntoElement {
        let telemetry = self.telemetry();
        let pres = &telemetry.presentation;
        let theme = self.theme;
        let font_ui = theme.typography.font_ui;

        let icon = mood_icon(&self.mood.current_mood);
        let energy_label = telemetry.energy.label(&self.i18n);
        let patience_label = telemetry.patience.label(&self.i18n);
        let sarcasm_label = telemetry.sarcasm.label(&self.i18n);

        div()
            .flex()
            .flex_col()
            .size_full()
            .bg(theme.cell())
            .px(px(16.0))
            .py(px(14.0))
            .gap(px(12.0))
            // Header row (.nm): Lucide icon in lavender + bold name + right subtitle chip
            .child(
                div()
                    .w_full()
                    .flex()
                    .flex_row()
                    .items_center()
                    .gap(px(10.0))
                    .child(
                        svg()
                            .path(icon.path())
                            .w(px(16.0))
                            .h(px(16.0))
                            .flex_none()
                            .text_color(theme.accent_text()),
                    )
                    .child(
                        div()
                            .font_family(font_ui)
                            .font_weight(FontWeight::SEMIBOLD)
                            .text_size(px(18.0))
                            .text_color(theme.fg())
                            .child(pres.name.clone()),
                    )
                    .child(div().flex_1())
                    .child(
                        div()
                            .h(px(19.0))
                            .px(px(6.0))
                            .rounded(px(5.0))
                            .border_1()
                            .border_color(theme.line())
                            .flex()
                            .items_center()
                            .font_family(font_ui)
                            .text_size(px(11.0))
                            .text_color(theme.fg())
                            .child(pres.subtitle),
                    ),
            )
            // Description (.ds)
            .child(
                div()
                    .font_family(font_ui)
                    .text_size(px(12.0))
                    .text_color(theme.muted())
                    .child(pres.description),
            )
            // 3 segmented trait bars (Energía, Paciencia, Sarcasmo)
            .child(render_segmented_trait_row(
                energy_label,
                telemetry.energy.percentage,
                &theme,
            ))
            .child(render_segmented_trait_row(
                patience_label,
                telemetry.patience.percentage,
                &theme,
            ))
            .child(render_segmented_trait_row(
                sarcasm_label,
                telemetry.sarcasm.percentage,
                &theme,
            ))
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use orion_protocol::mood::MoodType;

    #[test]
    fn test_mood_badge_panel_initialization_and_updates() {
        let i18n = I18n::es();
        let theme = OrionTheme::default();
        let mut panel = MoodBadgePanel::new(i18n, theme);

        // Initial default mood is CHILL
        let pres = panel.presentation();
        assert_eq!(pres.mood_type, MoodType::Chill);
        assert_eq!(pres.emoji, "☕");
        assert_eq!(pres.name, "Relajado");
        assert!(!pres.subtitle.is_empty());

        let telem = panel.telemetry();
        assert_eq!(telem.energy.percentage, 85);
        assert_eq!(telem.patience.percentage, 90);
        assert_eq!(telem.sarcasm.percentage, 70);
        assert!(!telem.manual_override);
        assert_eq!(panel.transition_epoch, 0);
        assert_eq!(panel.affinity, None);

        // Update mood with same mood: transition epoch does not advance
        let same_chill = MoodSnapshot::default();
        panel.update_mood(&same_chill, None);
        assert_eq!(panel.transition_epoch, 0);

        // Update mood to FOCUS with manual override: transition epoch advances
        let new_mood = MoodSnapshot {
            current_mood: MoodType::Focus,
            emoji: "🧠".to_string(),
            energy: 0.95,
            patience: 0.80,
            sarcasm: 0.35,
            manual_override: true,
            updated_ts: 1731461000.0,
        };
        panel.update_mood(&new_mood, None);
        assert_eq!(panel.transition_epoch, 1);

        let pres2 = panel.presentation();
        assert_eq!(pres2.mood_type, MoodType::Focus);
        assert_eq!(pres2.emoji, "🧠");
        assert_eq!(pres2.name, "Enfocado");

        let telem2 = panel.telemetry();
        assert_eq!(telem2.energy.percentage, 95);
        assert_eq!(telem2.patience.percentage, 80);
        assert_eq!(telem2.sarcasm.percentage, 35);
        assert!(telem2.manual_override);
        assert_eq!(telem2.override_label(&panel.i18n), "Control Manual");

        // Toggle expanded view
        assert!(!panel.is_expanded);
        panel.toggle_expanded(None);
        assert!(panel.is_expanded);

        // Switch locale to English
        panel.set_i18n(I18n::en(), None);
        let pres_en = panel.presentation();
        assert_eq!(pres_en.name, "Focus");
        assert_eq!(
            panel.telemetry().override_label(&panel.i18n),
            "Manual Override"
        );
    }

    #[test]
    fn test_mood_badge_panel_update_from_snapshot() {
        let i18n = I18n::es();
        let theme = OrionTheme::default();
        let mut panel = MoodBadgePanel::new(i18n, theme);

        let snapshot = HudSnapshot {
            mood: MoodSnapshot {
                current_mood: MoodType::Sarcastic,
                emoji: "🃏".to_string(),
                energy: 0.60,
                patience: 0.40,
                sarcasm: 0.95,
                manual_override: false,
                updated_ts: 1731462000.0,
            },
            ..HudSnapshot::default()
        };

        panel.update_from_snapshot(&snapshot, None);
        assert_eq!(panel.transition_epoch, 1);

        let pres = panel.presentation();
        assert_eq!(pres.mood_type, MoodType::Sarcastic);
        assert_eq!(pres.emoji, "🃏");
        assert_eq!(pres.name, "Sarcástico");

        let telem = panel.telemetry();
        assert_eq!(telem.sarcasm.percentage, 95);
        assert_eq!(telem.patience.percentage, 40);
        assert_eq!(telem.energy.percentage, 60);
        assert!(!telem.manual_override);
    }

    #[test]
    fn test_mood_badge_panel_affinity_integration() {
        let i18n = I18n::es();
        let theme = OrionTheme::default();
        let mut panel = MoodBadgePanel::new(i18n, theme);

        assert!(panel.affinity.is_none());
        assert!(panel.telemetry().affinity.is_none());

        let aff = AffinityMetrics::from_rbac_level(0);
        panel.set_affinity(Some(aff), None);
        assert_eq!(panel.affinity, Some(aff));

        let telem = panel.telemetry();
        assert_eq!(telem.affinity, Some(aff));
        assert_eq!(telem.affinity.unwrap().confianza, 100);
        assert_eq!(telem.affinity.unwrap().paciencia, 100);
        assert_eq!(telem.affinity.unwrap().sarcasmo, 75);
        assert_eq!(telem.affinity.unwrap().lealtad, 100);

        panel.set_affinity(None, None);
        assert!(panel.affinity.is_none());
        assert!(panel.telemetry().affinity.is_none());
    }

    #[test]
    fn test_mood_badge_panel_unknown_mood_rendering_no_panic() {
        let i18n = I18n::es();
        let theme = OrionTheme::default();
        let mut panel = MoodBadgePanel::new(i18n, theme);

        let unknown_mood = MoodSnapshot {
            current_mood: MoodType::Unknown("NEW_AI_MODEL_STATE".to_string()),
            emoji: "".to_string(),
            energy: 0.5,
            patience: 0.5,
            sarcasm: 0.5,
            manual_override: false,
            updated_ts: 1731463000.0,
        };

        panel.update_mood(&unknown_mood, None);
        assert_eq!(panel.transition_epoch, 1);

        let pres = panel.presentation();
        assert_eq!(pres.emoji, "✨");
        assert_eq!(pres.palette.name, "UNKNOWN");
        assert!(!pres.name.is_empty());
    }

    #[test]
    fn segments_filled_matches_20_step_scale() {
        use crate::metrics::segments_filled;
        assert_eq!(segments_filled(85.0), 17);
        assert_eq!(segments_filled(90.0), 18);
        assert_eq!(segments_filled(35.0), 7);
        assert_eq!(segments_filled(0.0), 0);
        assert_eq!(segments_filled(-10.0), 0);
        assert_eq!(segments_filled(f32::NAN), 0);
        assert_eq!(segments_filled(125.0), 20);
    }

    #[test]
    fn mood_presentation_has_no_emoji_in_v2_header() {
        use crate::metrics::mood_icon;
        use orion_theme::HudIcon;
        assert_eq!(mood_icon(&MoodType::Focus), HudIcon::Target);
        assert_eq!(mood_icon(&MoodType::Chill), HudIcon::Coffee);
        assert_eq!(mood_icon(&MoodType::Sarcastic), HudIcon::Flame);
        assert_eq!(mood_icon(&MoodType::Exhausted), HudIcon::BatteryLow);
        assert_eq!(mood_icon(&MoodType::Sentinel), HudIcon::ShieldAlert);
        assert_eq!(mood_icon(&MoodType::Creative), HudIcon::Sparkles);
        assert_eq!(mood_icon(&MoodType::Support), HudIcon::HeartHandshake);
        assert_eq!(
            mood_icon(&MoodType::Unknown("X".into())),
            HudIcon::CircleHelp
        );
    }

    #[test]
    fn mood_chip_is_subtitle() {
        let mut panel = MoodBadgePanel::new(I18n::es(), OrionTheme::new());
        panel.update_mood(
            &MoodSnapshot {
                current_mood: MoodType::Focus,
                ..Default::default()
            },
            None,
        );
        assert_eq!(panel.mood_chip_label(), "Modo ingeniero");
        panel.set_i18n(I18n::en(), None);
        assert_eq!(panel.mood_chip_label(), "Engineer mode");
    }

    #[test]
    fn s15_mood_panel_set_theme_updates_theme() {
        use orion_theme::Color;

        let mut panel = MoodBadgePanel::new(I18n::es(), OrionTheme::new());
        let mut custom = OrionTheme::new();
        custom.brand.cell = Color::from_hex(0xFFFFFF);
        panel.set_theme(custom);
        assert_eq!(panel.theme.cell(), Color::from_hex(0xFFFFFF).to_gpui_hsla());
    }
}
