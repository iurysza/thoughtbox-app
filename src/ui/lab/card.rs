//! Lab pass card (`#labcard`, `lab.ts:792-896`, `lab.css:206-300`).
//!
//! Non-modal: the editor keeps focus while a proposal is out, so clicks on passages still
//! reach the text. Walk-through keys (`g r n c f k`) and `Esc` are routed by `AppWindow`
//! through [`LabCardView::walk_key`]. The card rises in 180 ms and closes instantly.

use std::cell::Cell;
use std::rc::Rc;
use std::time::{Duration, Instant};

use gpui::{prelude::*, *};

use super::{reduced, rise, ui_scale};
use crate::chrome::{MONO_FONT, ThemePalette, hsla_hex_alpha};
use crate::design::{
    dialog,
    motion::{Easing, Tween},
};
use crate::lab::{CardActionKind, LabCardModel, LabCardPhase};
use crate::prefs::Prefs;

pub const CARD_IN: Duration = Duration::from_millis(180);
const CARD_REDUCED: Duration = Duration::from_millis(140);
const CARD_WIDTH: f32 = 500.0;
const CARD_BOTTOM: f32 = 55.0;

#[derive(Clone, Debug, PartialEq, Eq)]
pub enum LabCardEvent {
    Action(CardActionKind),
    /// `Esc` while walking: back to the proposal (`summarize()`).
    Escape,
    /// A global chord pressed while the card holds focus.
    GlobalCommand(String),
}

pub struct LabCardView {
    focus: FocusHandle,
    prefs: Prefs,
    palette: ThemePalette,
    model: Option<LabCardModel>,
    anim: Tween,
    /// Window bounds the card painted last frame (`None` while closed).
    painted: Rc<Cell<Option<Bounds<Pixels>>>>,
}

impl EventEmitter<LabCardEvent> for LabCardView {}

impl LabCardView {
    pub fn new(prefs: &Prefs, palette: &ThemePalette, cx: &mut Context<Self>) -> Self {
        Self {
            focus: cx.focus_handle(),
            prefs: prefs.clone(),
            palette: *palette,
            model: None,
            anim: Tween::settled_at(0.0, cx.background_executor().now()),
            painted: Rc::new(Cell::new(None)),
        }
    }

    /// Top edge of the card as painted, so the walkthrough can keep marks above it.
    pub fn painted_top(&self) -> Option<Pixels> {
        self.model.as_ref()?;
        self.painted.get().map(|b| b.origin.y)
    }

    pub fn sync(
        &mut self,
        model: Option<LabCardModel>,
        prefs: &Prefs,
        palette: &ThemePalette,
        cx: &mut Context<Self>,
    ) {
        let now = cx.background_executor().now();
        self.prefs = prefs.clone();
        self.palette = *palette;
        match (&self.model, &model) {
            (None, Some(_)) => {
                let dur = if reduced(prefs) {
                    CARD_REDUCED
                } else {
                    CARD_IN
                };
                self.anim.set_settled_at(0.0, now);
                self.anim.animate_to_at(1.0, dur, Easing::EaseOut, now);
            }
            // `#labcard` has no closing transition: it goes at once.
            (Some(_), None) => self.anim.set_settled_at(0.0, now),
            _ => {}
        }
        self.model = model;
        cx.notify();
    }

    pub fn is_animating(&self, now: Instant) -> bool {
        self.anim.is_active_at(now)
    }

    pub fn is_focused(&self, w: &Window) -> bool {
        self.focus.is_focused(w)
    }

    /// Action for a walk-through key on the current card (`LAB_WALK` keymap).
    pub fn walk_key(&self, key: &str) -> Option<CardActionKind> {
        let model = self.model.as_ref()?;
        if model.phase != LabCardPhase::Walking {
            return None;
        }
        model
            .actions
            .iter()
            .find(|a| a.badge == key)
            .map(|a| a.action)
    }
}

impl Focusable for LabCardView {
    fn focus_handle(&self, _: &App) -> FocusHandle {
        self.focus.clone()
    }
}

impl Render for LabCardView {
    fn render(&mut self, w: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let Some(model) = self.model.clone() else {
            self.painted.set(None);
            return div().into_any_element();
        };
        let painted = self.painted.clone();
        let now = cx.background_executor().now();
        let t = self.anim.value_at(now);
        if self.anim.is_active_at(now) {
            w.request_animation_frame();
        }
        let p = self.palette;
        let scale = ui_scale(&self.prefs);
        let base = match model.width() {
            wd if wd > 0.0 => wd,
            _ => CARD_WIDTH * scale.max(1.0),
        };
        let width = base.min(f32::from(w.viewport_size().width) - 32.0);
        let lift = if reduced(&self.prefs) {
            px(0.0)
        } else {
            rise(t, 6.0)
        };

        let mut title = div().flex().items_center().gap(px(10.0)).child(
            div()
                .font_weight(FontWeight::BOLD)
                .text_color(p.text_hsla())
                .child(model.name.clone()),
        );
        if model.scoped {
            title = title.child(
                div()
                    .px(px(6.0))
                    .rounded(px(9.0))
                    .bg(p.keycap_bg_hsla())
                    .text_size(px(10.5 * scale))
                    .text_color(p.dim_text_hsla())
                    .child("Selection"),
            );
        }
        if !model.state_text.is_empty() {
            title = title.child(
                div()
                    .text_color(p.accent_hsla())
                    .child(model.state_text.clone()),
            );
        }

        let hover = p.row_lit_hsla();
        let mut actions = div().flex().items_center().gap(px(6.0)).pt(px(4.0));
        for (i, a) in model.actions.iter().enumerate() {
            let kind = a.action;
            actions = actions.child(
                div()
                    .id(("lab-card-action", i))
                    .h(px(30.0 * scale))
                    .px(px(12.0))
                    .rounded(px(5.0))
                    .border_1()
                    .border_color(p.popover_edge_hsla())
                    .flex()
                    .items_center()
                    .gap(px(7.0))
                    .cursor_pointer()
                    .text_size(px(13.0 * scale))
                    .text_color(p.text_hsla())
                    .hover(move |s| s.bg(hover))
                    .child(a.label)
                    .child(
                        div()
                            .text_size(px(11.0 * scale))
                            .text_color(p.dim_text_hsla())
                            .child(a.badge),
                    )
                    .on_click(cx.listener(move |_, _, _, cx| {
                        cx.emit(LabCardEvent::Action(kind));
                    })),
            );
        }

        dialog::surface(
            div()
                .absolute()
                .left(relative(0.5))
                .ml(px(-width * 0.5))
                .bottom(px(CARD_BOTTOM) - lift)
                .w(px(width))
                .track_focus(&self.focus)
                .key_context("LabCard")
                .on_key_down(cx.listener(|this, e: &KeyDownEvent, w, cx| {
                    let ks = &e.keystroke;
                    let plain =
                        !ks.modifiers.platform && !ks.modifiers.control && !ks.modifiers.alt;
                    let event = if ks.key == "escape" {
                        Some(LabCardEvent::Escape)
                    } else if let Some(kind) = plain.then(|| this.walk_key(&ks.key)).flatten() {
                        Some(LabCardEvent::Action(kind))
                    } else {
                        crate::keystroke_to_chord(ks)
                            .and_then(|c| {
                                this.prefs.keybindings.command_for(&c).map(str::to_string)
                            })
                            .map(LabCardEvent::GlobalCommand)
                    };
                    // Walking owns the keyboard: nothing reaches the editor or Vim.
                    w.prevent_default();
                    cx.stop_propagation();
                    if let Some(ev) = event {
                        cx.emit(ev);
                    }
                }))
                .pt(px(8.0))
                .pb(px(10.0))
                .px(px(14.0))
                .rounded(px(8.0))
                .border_1()
                .border_color(p.popover_edge_hsla())
                .bg(p.popover_hsla())
                .shadow(vec![BoxShadow {
                    color: p.shadow_hsla(),
                    offset: point(px(0.0), px(10.0)),
                    blur_radius: px(20.0),
                    spread_radius: px(0.0),
                    inset: false,
                }])
                .font_family(MONO_FONT)
                .text_size(px(12.0 * scale))
                .line_height(px(19.5 * scale))
                .opacity(t.clamp(0.0, 1.0))
                .flex()
                .flex_col()
                .child(
                    canvas(move |b, _, _| painted.set(Some(b)), |_, _, _, _| {})
                        .absolute()
                        .inset_0(),
                )
                .child(title)
                .child(
                    div()
                        .text_color(hsla_hex_alpha(p.text, 0.42))
                        .child(model.hint_text.clone()),
                )
                .child(actions),
        )
        .into_any_element()
    }
}
