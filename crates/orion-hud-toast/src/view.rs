//! GPUI Toast Component View (S3).
//!
//! Faithful implementation of the native Windows overlay toast mockup
//! (`docs/brand/logo/windows-toast-preview.html` and `MANUAL-DE-MARCA.md`).
//!
//! Features:
//! - 350 px fixed width, 10 px radius, borderless outer frame, Brand color palette.
//! - Topbar: Small chaflán symbol icon representation, "OrionXn" label, Category chip, Close '✕' button.
//! - Main body: Title, description, Context pill (process/watts).
//! - Animated TTL countdown progress bar.
//! - Actions: Approve (violet) / Deny (secondary) or View in HUD / Dismiss.
//! - ArmGate: Ignores button clicks within the first 600 ms after shown.
//! - NO Enter / Esc key shortcuts (window does not take focus).
//! - NO "Limitar a 220 W" action.
//! - 220 ms slide-up entry.

use std::cell::Cell;
use std::rc::Rc;
use std::time::Instant;

use gpui::{App, Context, Div, Stateful, Window, div, prelude::*, px};
use orion_config::i18n::I18n;
use orion_theme::brand::BrandTokens;

use crate::{
    ArmGate, TOAST_HEIGHT, TOAST_WIDTH, Toast, ToastAction, ToastButtonSpec, ToastButtonSpecs,
    ToastId, ToastLayoutBudget, ToastPalette, ToastViewData, resolve_toast_action_dispatch,
    resolve_toast_palette,
};

/// Callback for toast user interactions: `(id, action, window, app)`.
pub type ToastActionCallback = Rc<dyn Fn(ToastId, ToastAction, &mut Window, &mut App)>;

/// Localized tooltip view rendered on hover over the toast close (`✕`) button (T-12).
pub struct ToastCloseTooltip {
    pub text: String,
    pub brand: BrandTokens,
}

impl gpui::Render for ToastCloseTooltip {
    fn render(&mut self, _window: &mut Window, _cx: &mut Context<Self>) -> impl IntoElement {
        let palette = resolve_toast_palette(&self.brand, false);
        div()
            .px(px(8.0))
            .py(px(4.0))
            .rounded(px(4.0))
            .bg(palette.topbar_bg.to_gpui_hsla())
            .border_1()
            .border_color(palette.line_border.to_gpui_hsla())
            .text_xs()
            .text_color(palette.fg.to_gpui_hsla())
            .child(self.text.clone())
    }
}

/// Embedded SVG source for the small 16-32 px OrionXn chaflán brand symbol.
pub const ORIONXN_SYMBOL_SMALL_SVG: &str =
    include_str!("../../../docs/brand/kit/orionxn-symbol-small.svg");

/// Builds the topbar container with `10 px` rounded top corners so GPUI `0.2.2`
/// (whose `.overflow_hidden()` clips to a rectangle) preserves rounded card corners (S23d).
pub fn toast_topbar_container(budget: &ToastLayoutBudget, palette: &ToastPalette) -> Div {
    div()
        .h(px(budget.topbar_height))
        .flex_none()
        .flex()
        .flex_row()
        .items_center()
        .justify_between()
        .px(px(12.0))
        .bg(palette.topbar_bg.to_gpui_hsla())
        .rounded_t(px(10.0))
        .border_b_1()
        .border_color(palette.line_border.to_gpui_hsla())
}

/// Builds the bottom actions row container with `10 px` rounded bottom corners so GPUI `0.2.2`
/// preserves rounded card corners on the bottom edge (S23d).
pub fn toast_actions_container(budget: &ToastLayoutBudget, palette: &ToastPalette) -> Div {
    div()
        .h(px(budget.actions_height))
        .flex_none()
        .flex()
        .flex_row()
        .items_center()
        .justify_end()
        .gap(px(8.0))
        .px(px(12.0))
        .bg(palette.actions_bg.to_gpui_hsla())
        .rounded_b(px(10.0))
        .border_t_1()
        .border_color(palette.line_border.to_gpui_hsla())
}

/// Renders a native Windows toast notification matching the OrionXn brand preview.
pub fn render_toast(
    toast: &Toast,
    i18n: &I18n,
    brand: &BrandTokens,
    arm_gate: &Rc<Cell<ArmGate>>,
    now: Instant,
    on_action: Option<&ToastActionCallback>,
) -> Div {
    let view_data = ToastViewData::from_toast(toast, i18n, now);
    let buttons = ToastButtonSpecs::from_toast_and_view(toast, &view_data);
    let palette = resolve_toast_palette(brand, view_data.is_danger);
    let budget = ToastLayoutBudget::DEFAULT;
    let gate_cell = Rc::clone(arm_gate);
    let toast_id = toast.id;

    let accent_hsla = palette.accent_bg.to_gpui_hsla();
    let accent_fg_hsla = palette.accent_fg.to_gpui_hsla();
    let cell_hsla = palette.cell_bg.to_gpui_hsla();
    let context_bg_hsla = palette.context_bg.to_gpui_hsla();
    let actions_bg_hsla = palette.actions_bg.to_gpui_hsla();
    let track_hsla = palette.track_bg.to_gpui_hsla();
    let line_hsla = palette.line_border.to_gpui_hsla();
    let context_border_hsla = palette.context_border.to_gpui_hsla();
    let fg_hsla = palette.fg.to_gpui_hsla();
    let muted_hsla = palette.muted.to_gpui_hsla();
    let context_fg_hsla = palette.context_fg.to_gpui_hsla();
    let violet_hsla = palette.violet.to_gpui_hsla();
    let primary_hover_hsla = palette.primary_hover_bg.to_gpui_hsla();

    let make_btn = |el: Stateful<Div>, spec: ToastButtonSpec| -> Stateful<Div> {
        let el = el.child(spec.label.clone());
        let el = if let Some(tooltip_text) = spec.tooltip.clone().filter(|t| !t.is_empty()) {
            let brand = *brand;
            el.tooltip(move |_window, cx| {
                let text = tooltip_text.clone();
                cx.new(|_| ToastCloseTooltip { text, brand }).into()
            })
        } else {
            el
        };
        if let Some(cb) = on_action {
            let cb = Rc::clone(cb);
            let gate_cell = Rc::clone(&gate_cell);
            let toast = toast.clone();
            el.on_click(move |_, window, cx| {
                resolve_toast_action_dispatch(
                    &spec,
                    &gate_cell,
                    Instant::now(),
                    &toast,
                    |id, act| cb(id, act, window, cx),
                );
            })
        } else {
            el
        }
    };

    // Calculate entrance slide offset (220 ms cubic ease-out)
    let elapsed = now
        .saturating_duration_since(toast.created_at)
        .as_secs_f32();
    let anim_progress = (elapsed / 0.22).clamp(0.0, 1.0);
    let ease_out = 1.0 - (1.0 - anim_progress).powi(3);
    let slide_y = (1.0 - ease_out) * 28.0;

    div()
        .w(px(TOAST_WIDTH))
        .h(px(TOAST_HEIGHT))
        .bg(cell_hsla)
        .rounded(px(10.0))
        .overflow_hidden()
        .flex()
        .flex_col()
        .top(px(slide_y))
        // Topbar (fixed height so actions row can never be pushed out)
        .child(
            toast_topbar_container(&budget, &palette)
                .child(
                    div()
                        .flex()
                        .flex_row()
                        .items_center()
                        .gap(px(8.0))
                        .min_w_0()
                        // Chaflán icon tile
                        .child(
                            div()
                                .w(px(18.0))
                                .h(px(18.0))
                                .flex_none()
                                .bg(cell_hsla)
                                .border_1()
                                .border_color(line_hsla)
                                .rounded(px(3.0))
                                .flex()
                                .items_center()
                                .justify_center()
                                .text_xs()
                                .text_color(violet_hsla)
                                .child("✦"),
                        )
                        .child(
                            div()
                                .flex_none()
                                .text_xs()
                                .font_weight(gpui::FontWeight::SEMIBOLD)
                                .text_color(fg_hsla)
                                .child("OrionXn"),
                        )
                        .child(
                            div()
                                .px(px(6.0))
                                .py(px(1.0))
                                .rounded(px(3.0))
                                .bg(accent_hsla)
                                .border_1()
                                .border_color(accent_hsla)
                                .text_xs()
                                .font_weight(gpui::FontWeight::MEDIUM)
                                .text_color(accent_fg_hsla)
                                .truncate()
                                .child(view_data.category.clone()),
                        ),
                )
                // Close button
                .child(make_btn(
                    div()
                        .id(("toast_close", toast_id.0))
                        .debug_selector(|| "toast-close".to_string())
                        .flex_none()
                        .cursor_pointer()
                        .px(px(4.0))
                        .py(px(2.0))
                        .rounded(px(3.0))
                        .text_xs()
                        .text_color(muted_hsla)
                        .hover(move |s| s.bg(line_hsla).text_color(fg_hsla)),
                    buttons.close,
                )),
        )
        // Main content (bounded flex_1 container: 1-line title, <=2-line description, 1-line context pill)
        .child(
            div()
                .flex_1()
                .min_h_0()
                .overflow_hidden()
                .px(px(12.0))
                .py(px(budget.body_pad_y))
                .flex()
                .flex_col()
                .gap(px(budget.body_gap))
                .child(
                    div()
                        .w_full()
                        .h(px(budget.title_line_height))
                        .line_height(px(budget.title_line_height))
                        .flex_none()
                        .text_sm()
                        .font_weight(gpui::FontWeight::SEMIBOLD)
                        .text_color(fg_hsla)
                        .truncate()
                        .child(view_data.title.clone()),
                )
                .when(!view_data.description.is_empty(), |el| {
                    el.child(
                        div()
                            .w_full()
                            .max_h(px(budget.description_max_height()))
                            .overflow_hidden()
                            .text_xs()
                            .text_color(muted_hsla)
                            .line_height(px(budget.description_line_height))
                            .child(view_data.description.clone()),
                    )
                })
                .when(!view_data.context_line.is_empty(), |el| {
                    el.child(
                        div()
                            .w_full()
                            .h(px(budget.context_height))
                            .flex_none()
                            .flex()
                            .flex_row()
                            .items_center()
                            .px(px(9.0))
                            .bg(context_bg_hsla)
                            .border_1()
                            .border_color(context_border_hsla)
                            .rounded(px(5.0))
                            .overflow_hidden()
                            .child(
                                div()
                                    .w_full()
                                    .min_w_0()
                                    .text_xs()
                                    .text_color(context_fg_hsla)
                                    .truncate()
                                    .child(view_data.context_line.clone()),
                            ),
                    )
                }),
        )
        // TTL Track and Progress Bar
        .child(
            div()
                .h(px(budget.ttl_height))
                .flex_none()
                .w_full()
                .bg(track_hsla)
                .overflow_hidden()
                .child(
                    div()
                        .h_full()
                        .w(px(TOAST_WIDTH * view_data.ttl_fraction))
                        .bg(accent_hsla),
                ),
        )
        // Actions (fixed height pinned to bottom of toast window)
        .child(
            toast_actions_container(&budget, &palette)
                // Secondary button if present
                .children(buttons.secondary.map(|sec_spec| {
                    make_btn(
                        div()
                            .id(("toast_secondary", toast_id.0))
                            .debug_selector(|| "toast-secondary".to_string())
                            .cursor_pointer()
                            .px(px(12.0))
                            .py(px(5.0))
                            .rounded(px(5.0))
                            .bg(actions_bg_hsla)
                            .border_1()
                            .border_color(line_hsla)
                            .text_xs()
                            .text_color(fg_hsla)
                            .hover(move |s| s.bg(track_hsla)),
                        sec_spec,
                    )
                }))
                // Primary button
                .child(make_btn(
                    div()
                        .id(("toast_primary", toast_id.0))
                        .debug_selector(|| "toast-primary".to_string())
                        .cursor_pointer()
                        .px(px(12.0))
                        .py(px(5.0))
                        .rounded(px(5.0))
                        .bg(accent_hsla)
                        .border_1()
                        .border_color(accent_hsla)
                        .text_xs()
                        .font_weight(gpui::FontWeight::SEMIBOLD)
                        .text_color(accent_fg_hsla)
                        .hover(move |s| s.bg(primary_hover_hsla)),
                    buttons.primary,
                )),
        )
}
