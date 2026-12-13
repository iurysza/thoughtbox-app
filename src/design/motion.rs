//! Named motion curves and durations matching `ai-artifacts/rewrite/ORIGINAL-BEHAVIOUR.md` §5
//! and `ai-artifacts/rewrite/OPEN-QUESTIONS-ANSWERED.md` §1, §4, §8.

use gpui::{prelude::*, *};

pub use crate::anim::{
    AI_ROW_ARRIVE, ASKING_Q1_CYCLE_SECS, ASKING_Q2_CYCLE_SECS, CARET_WIDTH_PT,
    DRAG_AUTOSCROLL_TICK, DRAWER_IN, DRAWER_OUT, DRAWER_WIDTH, Easing, OVERLAY_IN, OVERLAY_OUT,
    PALETTE_IN, PALETTE_OUT, PANEL_RETARGET_FADE, POPOVER_IN, POPOVER_OUT, REVIEW_CARD_ARRIVE,
    ROW_SHAKE, SELECTION_FRAME, TOOLTIP_DELAY, TOOLTIP_FADE, Tween,
};

struct FadeTooltip {
    label: SharedString,
    fade: Tween,
}

impl Render for FadeTooltip {
    fn render(&mut self, window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let now = cx.background_executor().now();
        let alpha = self.fade.value_at(now).clamp(0.0, 1.0);
        if self.fade.is_active_at(now) {
            window.request_animation_frame();
        }
        let palette = crate::design::palette();
        div()
            .px(px(8.0))
            .py(px(4.0))
            .rounded(px(6.0))
            .bg(crate::chrome::hsla_hex_alpha(palette.panel, 0.96 * alpha))
            .border_1()
            .border_color(crate::chrome::hsla_hex_alpha(palette.edge, 0.85 * alpha))
            .font_family(crate::chrome::MONO_FONT)
            .text_size(px(11.0))
            .text_color(crate::chrome::hsla_hex_alpha(palette.text, alpha))
            .child(self.label.clone())
    }
}

/// Attaches a zero-delay, 140 ms ease-out fading tooltip matching original Thought Box timing.
pub fn with_tooltip<E: StatefulInteractiveElement>(el: E, label: impl Into<SharedString>) -> E {
    let label: SharedString = label.into();
    el.tooltip_show_delay(TOOLTIP_DELAY).tooltip(move |_, cx| {
        let now = cx.background_executor().now();
        let mut fade = Tween::settled_at(0.0, now);
        fade.animate_to_at(1.0, TOOLTIP_FADE, Easing::EaseOut, now);
        cx.new(|_| FadeTooltip {
            label: label.clone(),
            fade,
        })
        .into()
    })
}
