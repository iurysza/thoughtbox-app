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
use crate::chrome::{MONO_FONT, ThemePalette, hsla_hex, hsla_hex_alpha};
use crate::design::{
    dialog,
    motion::{Easing, Tween},
};
use crate::lab::{CardActionKind, LabCardModel, LabCardPhase};
use crate::prefs::Prefs;
use crate::ui::shortcuts::UI_FONT;

pub const CARD_IN: Duration = Duration::from_millis(180);
const CARD_REDUCED: Duration = Duration::from_millis(140);
const CARD_WIDTH: f32 = 560.0;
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
    pub fn walk_key(&self, key: &str) -> Option<CardActionKind> {
        let model = self.model.as_ref()?;
        if model.phase != LabCardPhase::Walking {
            return None;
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
            wd if wd > 0.0 => wd * scale.max(1.0),
            _ => CARD_WIDTH * scale.max(1.0),
        };
        let width = base.min((f32::from(w.viewport_size().width) - 32.0).max(280.0));
        let lift = if reduced(&self.prefs) {
            px(0.0)
        } else {
            rise(t, 6.0)
        };

        let mut title = div().flex().items_center().gap(px(10.0)).child(
            div()
                .font_weight(FontWeight::BOLD)
                .text_size(px(13.5 * scale))
                .line_height(px(20.0 * scale))
                .text_color(p.text_hsla())
                .child(model.name.clone()),
        );
        if model.scoped {
            title = title.child(
                div()
                    .px(px(7.0))
                    .py(px(1.0))
                    .rounded(px(9.0))
                    .bg(p.keycap_bg_hsla())
                    .border_1()
                    .border_color(p.keycap_edge_hsla())
                    .text_size(px(11.0 * scale))
                    .text_color(p.dim_text_hsla())
                    .child("Selection"),
            );
        }
        if !model.state_text.is_empty() {
            title = title.child(
                div()
                    .text_size(px(13.0 * scale))
                    .line_height(px(20.0 * scale))
                    .text_color(p.accent_hsla())
                    .child(model.state_text.clone()),
            );
        }

        let hover = p.row_lit_hsla();
        let keycap_bg = p.keycap_bg_hsla();
        let keycap_edge = p.keycap_edge_hsla();
        let keycap_fg = hsla_hex_alpha(p.text, 0.78);
        let mut actions = div()
            .flex()
            .flex_wrap()
            .items_center()
            .gap(px(8.0))
            .pt(px(6.0));
        for (i, a) in model.actions.iter().enumerate() {
            let kind = a.action;
            let has_mac_glyph = a.badge.chars().any(|c| {
                matches!(
                    c,
                    '\u{2318}'
                        | '\u{21e7}'
                        | '\u{21b5}'
                        | '\u{21a9}'
                        | '\u{23ce}'
                        | '\u{2325}'
                        | '\u{2303}'
                )
            });
            let badge_font = if has_mac_glyph { UI_FONT } else { MONO_FONT };
            let badge_size = if has_mac_glyph {
                13.5 * scale
            } else {
                12.5 * scale
            };
            actions = actions.child(
                div()
                    .id(("lab-card-action", i))
                    .h(px(34.0 * scale))
                    .pl(px(13.0))
                    .pr(px(9.0))
                    .rounded(px(7.0))
                    .border_1()
                    .border_color(p.popover_edge_hsla())
                    .flex()
                    .items_center()
                    .gap(px(8.0))
                    .cursor_pointer()
                    .text_size(px(13.5 * scale))
                    .font_weight(FontWeight::MEDIUM)
                    .text_color(p.text_hsla())
                    .whitespace_nowrap()
                    .hover(move |s| s.bg(hover))
                    .child(a.label)
                    .child(
                        div()
                            .flex()
                            .items_center()
                            .justify_center()
                            .min_w(px(22.0 * scale))
                            .h(px(22.0 * scale))
                            .px(px(6.0))
                            .rounded(px(4.5))
                            .bg(keycap_bg)
                            .border_1()
                            .border_color(keycap_edge)
                            .font_family(badge_font)
                            .font_weight(FontWeight::MEDIUM)
                            .text_size(px(badge_size))
                            .line_height(px(16.0 * scale))
                            .text_color(keycap_fg)
                            .child(a.badge),
                    )
                    .on_click(cx.listener(move |_, _, _, cx| {
                        cx.emit(LabCardEvent::Action(kind));
                    })),
            );
        }

        let hint_color = if model.highlight_hint {
            hsla_hex_alpha(p.text, 0.90)
        } else {
            hsla_hex_alpha(p.text, 0.56)
        };
        let hint_row = if model.highlight_hint {
            div()
                .flex()
                .items_start()
                .gap(px(8.0))
                .pt(px(2.0))
                .child(
                    div()
                        .mt(px(6.5 * scale))
                        .w(px(6.0))
                        .h(px(6.0))
                        .flex_none()
                        .rounded(px(99.0))
                        .bg(hsla_hex(p.lab)),
                )
                .child(
                    div()
                        .flex_1()
                        .min_w_0()
                        .text_size(px(12.5 * scale))
                        .line_height(px(19.0 * scale))
                        .text_color(hint_color)
                        .child(model.hint_text.clone()),
                )
        } else {
            div()
                .pt(px(1.0))
                .text_size(px(12.5 * scale))
                .line_height(px(19.0 * scale))
                .text_color(hint_color)
                .child(model.hint_text.clone())
        };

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
                .pt(px(12.0))
                .pb(px(13.0))
                .px(px(16.0))
                .rounded(px(10.0))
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
                .text_size(px(13.0 * scale))
                .line_height(px(20.0 * scale))
                .opacity(t.clamp(0.0, 1.0))
                .flex()
                .flex_col()
                .gap(px(3.0))
                .child(
                    canvas(move |b, _, _| painted.set(Some(b)), |_, _, _, _| {})
                        .absolute()
                        .inset_0(),
                )
                .child(title)
                .child(hint_row)
                .child(actions),
        )
        .into_any_element()
    }
}

/// Floating Lab mark reason tooltip (`#labtip`, `lab.css:477-512`), anchored cleanly
/// above (or below near the top edge) a hovered, caret-focused, or active stepped mark.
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
