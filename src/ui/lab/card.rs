//! Lab pass card (`#labcard`, Direction D · Calm Split-State Card).
//!
//! Non-modal: the editor keeps focus while a proposal is out, so clicks on passages still
//! reach the text. Walk-through keys (`g r n p f k d`) and `Esc` are routed by `AppWindow`
//! through [`LabCardView::walk_key`]. The card rises in 180 ms and closes instantly.

use std::cell::Cell;
#[cfg(feature = "test-support")]
use std::cell::RefCell;
use std::rc::Rc;
use std::time::{Duration, Instant};

use gpui::{prelude::*, *};

use super::{reduced, rise, ui_scale};
use crate::chrome::{MONO_FONT, ThemePalette, hsla_hex, hsla_hex_alpha};
use crate::design::{
    dialog, keycap,
    motion::{Easing, Tween},
};
use crate::lab::{CardAction, CardActionKind, LabCardModel, LabCardPhase, LabFamily, WalkCommand};
use crate::prefs::Prefs;

pub const CARD_IN: Duration = Duration::from_millis(180);
const CARD_REDUCED: Duration = Duration::from_millis(140);
const CARD_WIDTH: f32 = 540.0;
const CARD_BOTTOM: f32 = 55.0;

#[derive(Clone, Debug, PartialEq, Eq)]
pub enum LabCardEvent {
    Action(CardActionKind),
    /// `Esc` while walking: back to the proposal (`summarize()`).
    Escape,
    /// A global chord pressed while the card holds focus.
    GlobalCommand(String),
}

#[cfg(feature = "test-support")]
type ActionBoundsList = Rc<RefCell<Vec<(String, Bounds<Pixels>)>>>;

pub struct LabCardView {
    focus: FocusHandle,
    prefs: Prefs,
    palette: ThemePalette,
    model: Option<LabCardModel>,
    anim: Tween,
    /// Window bounds the card painted last frame (`None` while closed).
    painted: Rc<Cell<Option<Bounds<Pixels>>>>,
    #[cfg(feature = "test-support")]
    action_bounds: ActionBoundsList,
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
            #[cfg(feature = "test-support")]
            action_bounds: Rc::new(RefCell::new(Vec::new())),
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
        instant: bool,
        cx: &mut Context<Self>,
    ) {
        let now = cx.background_executor().now();
        self.prefs = prefs.clone();
        self.palette = *palette;
        match (&self.model, &model) {
            (None, Some(_)) => {
                if instant {
                    self.anim.set_settled_at(1.0, now);
                } else {
                    let dur = if reduced(prefs) {
                        CARD_REDUCED
                    } else {
                        CARD_IN
                    };
                    self.anim.set_settled_at(0.0, now);
                    self.anim.animate_to_at(1.0, dur, Easing::EaseOut, now);
                }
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
    ///
    /// Routes through `WalkCommand::from_key` first so Trim Walk supports both `G` and `R`
    /// even when the card displays a single contextual `Revive` or `Ghost` toggle button.
    pub fn walk_key(&self, key: &str) -> Option<CardActionKind> {
        let model = self.model.as_ref()?;
        if model.phase != LabCardPhase::Walking {
            return None;
        }
        if let Some(cmd) = WalkCommand::from_key(key, model.kind.family()) {
            return Some(CardActionKind::Step(cmd));
        }
        model
            .actions
            .iter()
            .find(|a| a.badge.eq_ignore_ascii_case(key))
            .map(|a| a.action)
    }

    /// Current hint/reason text shown on the card, if open.
    pub fn hint_text(&self) -> Option<String> {
        self.model.as_ref().map(|m| m.hint_text.clone())
    }

    /// Plain-data snapshot of the current card, if open.
    #[cfg(feature = "test-support")]
    pub fn snapshot(&self) -> Option<crate::lab::LabCardSnapshot> {
        self.model.as_ref().map(crate::lab::LabCardSnapshot::of)
    }

    /// Painted window bounds of the named action button on the card (for GPUI click tests).
    #[cfg(feature = "test-support")]
    pub fn action_bounds(&self, label: &str) -> Option<Bounds<Pixels>> {
        self.model.as_ref()?;
        self.action_bounds
            .borrow()
            .iter()
            .find(|(name, _)| name == label)
            .map(|(_, bounds)| *bounds)
    }
}

impl Focusable for LabCardView {
    fn focus_handle(&self, _: &App) -> FocusHandle {
        self.focus.clone()
    }
}

fn status_dot(color: Hsla) -> Div {
    div()
        .w(px(6.0))
        .h(px(6.0))
        .flex_none()
        .rounded(px(99.0))
        .bg(color)
}

fn live_running_dot(p: &ThemePalette) -> Div {
    div()
        .w(px(12.0))
        .h(px(12.0))
        .flex_none()
        .rounded(px(99.0))
        .bg(hsla_hex_alpha(p.accent, if p.dark { 0.22 } else { 0.16 }))
        .flex()
        .items_center()
        .justify_center()
        .child(status_dot(p.accent_hsla()))
}

fn scope_badge(p: &ThemePalette, scale: f32) -> Div {
    div()
        .px(px(6.0))
        .py(px(1.0))
        .rounded(px(9.0))
        .bg(p.keycap_bg_hsla())
        .border_1()
        .border_color(p.keycap_edge_hsla())
        .text_size(px(10.5 * scale))
        .line_height(px(15.0 * scale))
        .text_color(p.dim_text_hsla())
        .child("Selection")
}

fn card_button(
    i: usize,
    a: &CardAction,
    p: &ThemePalette,
    scale: f32,
    pill_style: keycap::PillStyle,
    #[cfg(feature = "test-support")] action_bounds: ActionBoundsList,
    cx: &mut Context<LabCardView>,
) -> Stateful<Div> {
    let kind = a.action;
    let (bg, border, hover_bg) = if a.primary {
        (
            hsla_hex_alpha(p.accent, if p.dark { 0.16 } else { 0.12 }),
            hsla_hex_alpha(p.accent, if p.dark { 0.65 } else { 0.58 }),
            hsla_hex_alpha(p.accent, if p.dark { 0.24 } else { 0.18 }),
        )
    } else {
        (
            hsla_hex_alpha(p.text, if p.dark { 0.02 } else { 0.015 }),
            p.popover_edge_hsla(),
            p.row_lit_hsla(),
        )
    };
    let btn = div()
        .id(("lab-card-action", i))
        .relative()
        .h(px(30.0 * scale))
        .pl(px(11.0))
        .pr(px(8.0))
        .rounded(px(7.0))
        .bg(bg)
        .border_1()
        .border_color(border)
        .flex()
        .items_center()
        .gap(px(7.0))
        .cursor_pointer()
        .text_size(px(12.5 * scale))
        .font_weight(FontWeight::MEDIUM)
        .text_color(p.text_hsla())
        .whitespace_nowrap()
        .hover(move |s| s.bg(hover_bg))
        .child(a.label)
        .when(!a.badge.is_empty(), |d| {
            d.child(keycap::pill_styled(&a.badge, pill_style))
        })
        .on_click(cx.listener(move |_, _, _, cx| {
            cx.emit(LabCardEvent::Action(kind));
        }));
    #[cfg(feature = "test-support")]
    let btn = {
        let label = a.label.to_string();
        btn.child(
            canvas(
                move |b, _, _| {
                    let mut list = action_bounds.borrow_mut();
                    if let Some(existing) = list.iter_mut().find(|(n, _)| *n == label) {
                        existing.1 = b;
                    } else {
                        list.push((label.clone(), b));
                    }
                },
                |_, _, _, _| {},
            )
            .absolute()
            .inset_0(),
        )
    };
    btn
}

fn family_dot_color(model: &LabCardModel, p: &ThemePalette) -> Hsla {
    match model.phase {
        LabCardPhase::Reading => p.accent_hsla(),
        LabCardPhase::Failed => hsla_hex(p.lab),
        LabCardPhase::Proposal | LabCardPhase::Walking => match model.kind.family() {
            LabFamily::Typos => hsla_hex(p.review_ins),
            LabFamily::Marks | LabFamily::Trim => hsla_hex(p.lab),
        },
    }
}

impl Render for LabCardView {
    fn render(&mut self, w: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let Some(model) = self.model.clone() else {
            self.painted.set(None);
            #[cfg(feature = "test-support")]
            self.action_bounds.borrow_mut().clear();
            return div().into_any_element();
        };
        #[cfg(feature = "test-support")]
        self.action_bounds.borrow_mut().clear();
        let painted = self.painted.clone();
        let now = cx.background_executor().now();
        let t = self.anim.value_at(now);
        if self.anim.is_active_at(now) {
            w.request_animation_frame();
        }
        let p = self.palette;
        let scale = ui_scale(&self.prefs);
        let base = match model.width() {
            wd if wd > 0.0 => wd * scale.max(1.0),
            _ => CARD_WIDTH * scale.max(1.0),
        };
        let width = base.min((f32::from(w.viewport_size().width) - 32.0).max(280.0));
        let lift = if reduced(&self.prefs) {
            px(0.0)
        } else {
            rise(t, 6.0)
        };
        let pill_style = keycap::PillStyle::lab_card(&p, scale);
        let border_color = if model.phase == LabCardPhase::Reading {
            hsla_hex_alpha(p.accent, if p.dark { 0.48 } else { 0.44 })
        } else {
            p.popover_edge_hsla()
        };

        let mut shell = div()
            .absolute()
            .left(relative(0.5))
            .ml(px(-width * 0.5))
            .bottom(px(CARD_BOTTOM) - lift)
            .w(px(width))
            .track_focus(&self.focus)
            .key_context("LabCard")
            .on_key_down(cx.listener(|this, e: &KeyDownEvent, w, cx| {
                use crate::input_router::{InputDecision, InputRouter};
                let ks = &e.keystroke;
                let chord = crate::keystroke_to_chord(ks);
                let cmd = crate::window_input::command_for_scope(&this.prefs, &chord, "lab");
                let event = match InputRouter::lab_card(ks.into(), this.walk_key(&ks.key), cmd) {
                    InputDecision::LabEscape => Some(LabCardEvent::Escape),
                    InputDecision::LabAction(action) => Some(LabCardEvent::Action(action)),
                    InputDecision::Command(cmd) => Some(LabCardEvent::GlobalCommand(cmd.into())),
                    _ => None,
                };
                // Walking owns the keyboard: nothing reaches the editor or Vim.
                w.prevent_default();
                cx.stop_propagation();
                if let Some(ev) = event {
                    cx.emit(ev);
                }
            }))
            .rounded(px(12.0))
            .border_1()
            .border_color(border_color)
            .bg(p.popover_hsla())
            .shadow(vec![BoxShadow {
                color: p.shadow_hsla(),
                offset: point(px(0.0), px(10.0)),
                blur_radius: px(22.0),
                spread_radius: px(0.0),
                inset: false,
            }])
            .font_family(MONO_FONT)
            .text_size(px(12.5 * scale))
            .line_height(px(19.0 * scale))
            .opacity(t.clamp(0.0, 1.0))
            .child(
                canvas(move |b, _, _| painted.set(Some(b)), |_, _, _, _| {})
                    .absolute()
                    .inset_0(),
            );

        let compact_row = match model.phase {
            LabCardPhase::Reading | LabCardPhase::Failed => true,
            LabCardPhase::Proposal => {
                model.kind.family() == LabFamily::Marks && !model.highlight_hint
            }
            LabCardPhase::Walking => false,
        };

        if model.phase == LabCardPhase::Reading {
            // Direction D Running state: quiet 2-element row (title + live status | Stop [Esc]).
            let mut title_row = div().flex().items_center().gap(px(8.0)).child(
                div()
                    .font_weight(FontWeight::SEMIBOLD)
                    .text_size(px(12.5 * scale))
                    .line_height(px(18.0 * scale))
                    .text_color(p.text_hsla())
                    .child(model.name.clone()),
            );
            if model.scoped {
                title_row = title_row.child(scope_badge(&p, scale));
            }

            let mut status_row = div()
                .flex()
                .items_center()
                .gap(px(6.0))
                .child(live_running_dot(&p))
                .child(
                    div()
                        .text_size(px(11.5 * scale))
                        .line_height(px(17.0 * scale))
                        .text_color(hsla_hex_alpha(p.text, 0.62))
                        .child(model.state_text.clone()),
                );
            if let Some(elapsed) = &model.elapsed_label {
                status_row = status_row
                    .child(
                        div()
                            .text_size(px(11.5 * scale))
                            .line_height(px(17.0 * scale))
                            .text_color(hsla_hex_alpha(p.text, 0.36))
                            .child("\u{b7}"),
                    )
                    .child(
                        div()
                            .font_weight(FontWeight::MEDIUM)
                            .text_size(px(11.5 * scale))
                            .line_height(px(17.0 * scale))
                            .text_color(p.accent_hsla())
                            .child(elapsed.clone()),
                    );
            }

            let mut actions = div().flex().items_center().gap(px(6.0)).flex_none();
            for (i, a) in model.actions.iter().enumerate() {
                actions = actions.child(card_button(
                    i,
                    a,
                    &p,
                    scale,
                    pill_style,
                    #[cfg(feature = "test-support")]
                    self.action_bounds.clone(),
                    cx,
                ));
            }

            shell = shell
                .px(px(14.0))
                .py(px(10.0))
                .flex()
                .flex_row()
                .items_center()
                .justify_between()
                .gap(px(14.0))
                .child(
                    div()
                        .flex()
                        .flex_col()
                        .gap(px(2.0))
                        .min_w_0()
                        .flex_1()
                        .child(title_row)
                        .child(status_row),
                )
                .child(actions);
        } else if compact_row {
            // Compact single-row Ready card (Marks overview & Failed).
            let dot = status_dot(family_dot_color(&model, &p));
            let mut title_row = div().flex().items_center().gap(px(8.0)).child(dot).child(
                div()
                    .font_weight(FontWeight::SEMIBOLD)
                    .text_size(px(12.5 * scale))
                    .line_height(px(18.0 * scale))
                    .text_color(p.text_hsla())
                    .child(model.name.clone()),
            );
            if model.scoped {
                title_row = title_row.child(scope_badge(&p, scale));
            }

            let mut left = div()
                .flex()
                .flex_col()
                .gap(px(2.0))
                .min_w_0()
                .flex_1()
                .child(title_row);
            if !model.hint_text.is_empty() {
                left = left.child(
                    div()
                        .text_size(px(11.5 * scale))
                        .line_height(px(17.0 * scale))
                        .text_color(hsla_hex_alpha(p.text, 0.56))
                        .child(model.hint_text.clone()),
                );
            }

            let mut actions = div().flex().items_center().gap(px(6.0)).flex_none();
            for (i, a) in model.actions.iter().enumerate() {
                actions = actions.child(card_button(
                    i,
                    a,
                    &p,
                    scale,
                    pill_style,
                    #[cfg(feature = "test-support")]
                    self.action_bounds.clone(),
                    cx,
                ));
            }

            shell = shell
                .px(px(14.0))
                .py(px(10.0))
                .flex()
                .flex_row()
                .items_center()
                .justify_between()
                .gap(px(14.0))
                .child(left)
                .child(actions);
        } else {
            // Two-section Ready / Walk card (Typos Proposal, Trim Proposal, Walking, focused Mark).
            let dot = status_dot(family_dot_color(&model, &p));
            let mut title_row = div().flex().items_center().gap(px(8.0)).child(dot).child(
                div()
                    .font_weight(FontWeight::SEMIBOLD)
                    .text_size(px(12.5 * scale))
                    .line_height(px(18.0 * scale))
                    .text_color(p.text_hsla())
                    .child(model.name.clone()),
            );
            if model.scoped {
                title_row = title_row.child(scope_badge(&p, scale));
            }
            if !model.state_text.is_empty() {
                title_row = title_row.child(
                    div()
                        .font_weight(FontWeight::MEDIUM)
                        .text_size(px(12.0 * scale))
                        .line_height(px(18.0 * scale))
                        .text_color(p.accent_hsla())
                        .child(model.state_text.clone()),
                );
            }

            let mut header = div().flex().flex_col().gap(px(3.0)).child(title_row);
            if !model.hint_text.is_empty() {
                let hint_color = if model.highlight_hint {
                    hsla_hex_alpha(p.text, 0.88)
                } else {
                    hsla_hex_alpha(p.text, 0.56)
                };
                header = header.child(
                    div()
                        .text_size(px(11.5 * scale))
                        .line_height(px(17.5 * scale))
                        .text_color(hint_color)
                        .child(model.hint_text.clone()),
                );
            }

            let mut actions = div().flex().flex_wrap().items_center().gap(px(7.0));
            for (i, a) in model.actions.iter().enumerate() {
                actions = actions.child(card_button(
                    i,
                    a,
                    &p,
                    scale,
                    pill_style,
                    #[cfg(feature = "test-support")]
                    self.action_bounds.clone(),
                    cx,
                ));
            }

            shell = shell
                .px(px(15.0))
                .py(px(11.0))
                .flex()
                .flex_col()
                .gap(px(8.0))
                .child(header)
                .child(actions);
        }

        dialog::surface(shell).into_any_element()
    }
}

/// Floating Lab mark reason tooltip (`#labtip`, `lab.css:477-512`), anchored cleanly
/// above (or below near the top edge) a mouse-hovered Proposal mark.
pub fn lab_tip_view(
    text: &str,
    anchor: Bounds<Pixels>,
    viewport: Size<Pixels>,
    card_top: Option<Pixels>,
    palette: &ThemePalette,
    scale: f32,
) -> Option<AnyElement> {
    let vw = f32::from(viewport.width);
    let vh = f32::from(viewport.height);
    let top_limit = crate::chrome::TITLEBAR_HEIGHT + 8.0;
    let bottom_limit = card_top.map_or(vh - 16.0, |t| f32::from(t) - 8.0);
    let a_top = f32::from(anchor.origin.y);
    let a_bottom = f32::from(anchor.bottom());
    if a_bottom < top_limit || a_top > bottom_limit {
        return None;
    }

    let max_w = (420.0 * scale.max(1.0)).min((vw - 16.0).max(120.0));
    let char_w = 7.6 * scale;
    let est_w = (text.chars().count() as f32 * char_w + 30.0).clamp(96.0, max_w);
    let lines = ((text.chars().count() as f32 * char_w) / (max_w - 28.0).max(80.0))
        .ceil()
        .max(1.0);
    let est_h = lines * (18.5 * scale) + 14.0;

    let center_x = f32::from(anchor.origin.x + anchor.size.width * 0.5);
    let left = (center_x - est_w * 0.5).clamp(8.0, (vw - 8.0 - est_w).max(8.0));
    let place_above = a_top - 6.0 - est_h >= top_limit;

    let mut card = div()
        .id("lab-reason-tip")
        .absolute()
        .left(px(left))
        .max_w(px(max_w))
        .px(px(10.0))
        .py(px(6.0))
        .rounded(px(7.0))
        .border_1()
        .border_color(palette.popover_edge_hsla())
        .bg(palette.popover_hsla())
        .shadow(vec![BoxShadow {
            color: palette.shadow_hsla(),
            offset: point(px(0.0), px(6.0)),
            blur_radius: px(16.0),
            spread_radius: px(0.0),
            inset: false,
        }])
        .flex()
        .items_start()
        .gap(px(8.0))
        .child(
            div()
                .mt(px(6.0 * scale))
                .w(px(6.0))
                .h(px(6.0))
                .flex_none()
                .rounded(px(99.0))
                .bg(hsla_hex(palette.lab)),
        )
        .child(
            div()
                .flex_1()
                .min_w_0()
                .font_family(MONO_FONT)
                .text_size(px(12.5 * scale))
                .line_height(px(18.5 * scale))
                .text_color(palette.text_hsla())
                .child(text.to_string()),
        );

    if place_above {
        card = card.bottom(px((vh - a_top + 6.0).max(8.0)));
    } else {
        let top = (a_bottom + 6.0).min((bottom_limit - est_h).max(top_limit));
        card = card.top(px(top));
    }
    Some(card.into_any_element())
}
