//! Passive Lab menu (`#labmenu`, `lab.ts:310-706`, `keys/lab.ts`).
//!
//! Opening moves focus into the menu so no key reaches the editor or Vim: every chord is
//! classified (`LabMenu::classify`) and either handled, passed to a native command, or
//! blocked. It slides up in 200 ms and fades out in 140 ms (`lab.css:1-35`).

use std::time::{Duration, Instant};

use gpui::{prelude::*, *};

use super::{reduced, rise, ui_scale};
use crate::chrome::{MONO_FONT, ThemePalette, hsla_hex_alpha};
use crate::design::{
    dialog,
    motion::{Easing, Tween},
};
use crate::lab::{
    GUIDE_NOTE, LabMenu, LabMenuKey, LabMenuZone, LabScopeChoice, MenuScope, TrimLevel,
};
use crate::prefs::Prefs;

pub const MENU_IN: Duration = Duration::from_millis(200);
pub const MENU_OUT: Duration = Duration::from_millis(140);
const MENU_REDUCED: Duration = Duration::from_millis(140);
const MENU_WIDTH: f32 = 620.0;
const MENU_BOTTOM: f32 = 13.0;

#[derive(Clone, Debug, PartialEq, Eq)]
pub enum LabMenuEvent {
    /// A classified key (`Pass` carries the command to run).
    Key(LabMenuKey, Option<String>),
    HoverRow(usize),
    HoverLevel(usize),
    Scope(LabScopeChoice),
    /// Click on a row or level: hover then run it.
    RunRow(usize),
    RunLevel(usize),
    /// Click outside the menu.
    Dismiss,
    /// Secondary click outside the menu: dismiss and open the editor context menu there.
    RightClickOutside(Point<Pixels>),
}

pub struct LabMenuView {
    focus: FocusHandle,
    prefs: Prefs,
    palette: ThemePalette,
    /// Last open menu, kept while the fade-out runs.
    shown: Option<LabMenu>,
    open: bool,
    anim: Tween,
    /// Last pointer position seen while open; seeded on first render so a stationary cursor
    /// (such as right after clicking the bottom LAB pill) never steals the initial selection.
    pointer: Option<Point<Pixels>>,
}

impl EventEmitter<LabMenuEvent> for LabMenuView {}

impl LabMenuView {
    pub fn new(prefs: &Prefs, palette: &ThemePalette, cx: &mut Context<Self>) -> Self {
        Self {
            focus: cx.focus_handle(),
            prefs: prefs.clone(),
            palette: *palette,
            shown: None,
            open: false,
            anim: Tween::settled_at(0.0, cx.background_executor().now()),
            pointer: None,
        }
    }

    pub fn is_focused(&self, w: &Window) -> bool {
        self.focus.is_focused(w)
    }

    pub fn focus(&self, w: &mut Window, cx: &mut App) {
        self.focus.focus(w, cx);
    }

    /// Pushes the current menu (or `None` when closed) and starts the open/close tween.
    /// `instant` (smoke captures) lands on the end state with no tween.
    pub fn sync(
        &mut self,
        menu: Option<&LabMenu>,
        prefs: &Prefs,
        palette: &ThemePalette,
        instant: bool,
        cx: &mut Context<Self>,
    ) {
        let now = cx.background_executor().now();
        self.prefs = prefs.clone();
        self.palette = *palette;
        let next_open = menu.is_some();
        if let Some(m) = menu {
            self.shown = Some(m.clone());
        }
        if next_open != self.open {
            self.open = next_open;
            self.pointer = None;
            let (target, dur) = match (next_open, reduced(prefs)) {
                (_, true) => (f32::from(u8::from(next_open)), MENU_REDUCED),
                (true, false) => (1.0, MENU_IN),
                (false, false) => (0.0, MENU_OUT),
            };
            if instant {
                self.anim = Tween::settled_at(target, now);
            } else {
                self.anim.animate_to_at(target, dur, Easing::EaseOut, now);
            }
        }
        cx.notify();
    }

    pub fn is_animating(&self, now: Instant) -> bool {
        self.anim.is_active_at(now)
    }

    fn classify(&self, e: &KeyDownEvent) -> Option<(LabMenuKey, Option<String>)> {
        let menu = self.shown.as_ref()?;
        let chord = crate::keystroke_to_chord(&e.keystroke)?;
        let command =
            crate::platform_input::command_for_scope(&self.prefs.keybindings, &chord, "global")
                .map(str::to_string);
        let key = menu.classify(&chord, command.as_deref());
        Some((key, command))
    }

    fn scope_bar(&self, scope: &MenuScope, scale: f32, cx: &mut Context<Self>) -> Option<Div> {
        let label = scope.selection_label()?;
        let p = &self.palette;
        let choice = scope.choice();
        let eligible = choice.is_some();
        let chip = |id: &'static str, text: String, on: bool, cx: &mut Context<Self>| {
            let mut d = div()
                .id(id)
                .px(px(9.0))
                .py(px(2.0))
                .rounded(px(5.0))
                .border_1()
                .border_color(if on {
                    hsla_hex_alpha(p.accent, 0.7)
                } else {
                    hsla_hex_alpha(p.text, 0.0)
                })
                .bg(if on {
                    hsla_hex_alpha(p.text, 0.05)
                } else {
                    hsla_hex_alpha(p.text, 0.0)
                })
                .text_color(if on { p.text_hsla() } else { p.dim_text_hsla() })
                .child(text);
            if eligible {
                let next = if id == "lab-scope-sel" {
                    LabScopeChoice::Selection
                } else {
                    LabScopeChoice::WholePiece
                };
                d = d.cursor_pointer().on_click(cx.listener(move |_, _, _, cx| {
                    cx.emit(LabMenuEvent::Scope(next));
                }));
            }
            d
        };
        let sel_on = choice == Some(LabScopeChoice::Selection);
        let whole_on = choice == Some(LabScopeChoice::WholePiece) || !eligible;
        Some(
            div()
                .flex()
                .items_center()
                .justify_between()
                .mx(px(12.0))
                .px(px(4.0))
                .pb(px(2.0))
                .font_family(MONO_FONT)
                .text_size(px(12.0 * scale))
                .child(
                    div()
                        .flex()
                        .items_center()
                        .gap(px(6.0))
                        .child(chip("lab-scope-sel", label, sel_on, cx))
                        .child(chip("lab-scope-doc", "Whole piece".into(), whole_on, cx)),
                )
                .child(
                    div()
                        .text_color(p.faint_hsla())
                        .child(scope.note().unwrap_or_default()),
                ),
        )
    }
}

impl Focusable for LabMenuView {
    fn focus_handle(&self, _: &App) -> FocusHandle {
        self.focus.clone()
    }
}

impl Render for LabMenuView {
    fn render(&mut self, w: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let now = cx.background_executor().now();
        let t = self.anim.value_at(now);
        if self.anim.is_active_at(now) {
            w.request_animation_frame();
        }
        let Some(menu) = self.shown.clone().filter(|_| self.open || t > 0.001) else {
            return div().into_any_element();
        };
        if self.open && self.pointer.is_none() {
            self.pointer = Some(w.mouse_position());
        }
        let p = self.palette;
        let scale = ui_scale(&self.prefs);
        let width = (MENU_WIDTH * scale.max(1.0)).min(f32::from(w.viewport_size().width) - 32.0);
        let lift = if reduced(&self.prefs) {
            px(0.0)
        } else {
            rise(t, 8.0)
        };

        // `#labmenu .row`: 32.5px mono 14px rows, 6px side margin, 8px radius; the current row
        // is lit by `--row-lit` only (no edge bar).
        let row = |i: usize, label: String, cx: &mut Context<Self>| {
            let current = menu.zone == LabMenuZone::Row && menu.index == i;
            let note = (i == 0).then_some(GUIDE_NOTE);
            div()
                .id(("lab-row", i))
                .mx(px(6.0))
                .h(px(32.5 * scale))
                .px(px(10.0))
                .rounded(px(8.0))
                .flex()
                .items_center()
                .justify_between()
                .cursor_pointer()
                .when(current, |d| d.bg(p.row_lit_hsla()))
                .text_size(px(14.0 * scale))
                .text_color(p.text_hsla())
                .whitespace_nowrap()
                .child(label)
                .when_some(note, |d, n| {
                    d.child(
                        div()
                            .text_size(px(12.0 * scale))
                            .text_color(p.dim_text_hsla())
                            .child(n),
                    )
                })
                .on_mouse_move(cx.listener(move |this, e: &MouseMoveEvent, _, cx| {
                    if !this.open || this.pointer == Some(e.position) {
                        return;
                    }
                    this.pointer = Some(e.position);
                    if this
                        .shown
                        .as_ref()
                        .is_none_or(|m| m.zone != LabMenuZone::Row || m.index != i)
                    {
                        cx.emit(LabMenuEvent::HoverRow(i));
                    }
                }))
                .on_click(cx.listener(move |_, _, _, cx| {
                    cx.emit(LabMenuEvent::RunRow(i));
                }))
        };
        // `#labmenu hr`: 1px `--popover-edge`, inset 16px.
        let rule = |top: f32, bottom: f32| {
            div()
                .flex_none()
                .h(px(1.0))
                .mx(px(16.0))
                .mt(px(top))
                .mb(px(bottom))
                .bg(p.popover_edge_hsla())
        };
        let mut labels = LabMenu::row_labels().into_iter().enumerate();
        let mut rows = div().flex().flex_col();
        if let Some((i, guide)) = labels.next() {
            rows = rows.child(row(i, guide, cx)).child(rule(6.0, 6.5));
        }
        for (i, label) in labels {
            rows = rows.child(row(i, label, cx));
        }
        rows = rows.child(rule(5.5, 8.0));

        // `#labmenu .levels` / `.level`: 45.5px outlined buttons, name over a dim `~N%`.
        let level_lit = hsla_hex_alpha(p.text, 0.12);
        let level_edge = hsla_hex_alpha(p.text, 0.55);
        let level_ring = hsla_hex_alpha(p.text, 0.25);
        let ring_pending = hsla_hex_alpha(p.accent, 0.45);
        let mut levels = div().flex().items_center().gap(px(4.0)).px(px(12.0));
        for (i, label) in LabMenu::level_labels().into_iter().enumerate() {
            let current = menu.zone == LabMenuZone::Level && menu.index == i;
            let pending = menu.pending_level == i;
            let amount = i
                .checked_sub(1)
                .and_then(|j| TrimLevel::ALL.get(j))
                .map(|l| format!("~{}%", l.percent()));
            let edge = if pending {
                p.accent_hsla()
            } else if current {
                level_edge
            } else {
                p.popover_edge_hsla()
            };
            let ring = current.then(|| {
                vec![BoxShadow {
                    color: if pending { ring_pending } else { level_ring },
                    offset: point(px(0.0), px(0.0)),
                    blur_radius: px(0.0),
                    spread_radius: px(1.0),
                    inset: false,
                }]
            });
            levels = levels.child(
                div()
                    .id(("lab-level", i))
                    .relative()
                    .flex_1()
                    .min_w_0()
                    .h(px(45.5 * scale))
                    .rounded(px(5.0))
                    .border_1()
                    .border_color(edge)
                    .when(current, |d| d.bg(level_lit))
                    .when_some(ring, |d, r| d.shadow(r))
                    .cursor_pointer()
                    .text_size(px(13.0 * scale))
                    .line_height(px(16.0 * scale))
                    .child(
                        div()
                            .absolute()
                            .left_0()
                            .right_0()
                            .top(px(5.8 * scale))
                            .flex()
                            .justify_center()
                            .whitespace_nowrap()
                            .text_color(if pending {
                                p.accent_hsla()
                            } else {
                                p.text_hsla()
                            })
                            .child(label),
                    )
                    .when_some(amount, |d, a| {
                        d.child(
                            div()
                                .absolute()
                                .left_0()
                                .right_0()
                                .top(px(21.8 * scale))
                                .flex()
                                .justify_center()
                                .text_size(px(11.0 * scale))
                                .text_color(p.dim_text_hsla())
                                .child(a),
                        )
                    })
                    .on_mouse_move(cx.listener(move |this, e: &MouseMoveEvent, _, cx| {
                        if !this.open || this.pointer == Some(e.position) {
                            return;
                        }
                        this.pointer = Some(e.position);
                        if this
                            .shown
                            .as_ref()
                            .is_none_or(|m| m.zone != LabMenuZone::Level || m.index != i)
                        {
                            cx.emit(LabMenuEvent::HoverLevel(i));
                        }
                    }))
                    .on_click(cx.listener(move |_, _, _, cx| {
                        cx.emit(LabMenuEvent::RunLevel(i));
                    })),
            );
        }

        let scope = self.scope_bar(&menu.scope, scale, cx);
        let panel = dialog::surface(
            div()
                .absolute()
                .left(relative(0.5))
                .ml(px(-width * 0.5))
                .bottom(px(MENU_BOTTOM) + lift)
                .w(px(width))
                .pt(px(10.0))
                .pb(px(14.0))
                .rounded(px(12.0))
                .border_1()
                .border_color(p.popover_edge_hsla())
                .bg(p.popover_hsla())
                .shadow(vec![BoxShadow {
                    color: p.shadow_deep_hsla(),
                    offset: point(px(0.0), px(14.0)),
                    blur_radius: px(40.0),
                    spread_radius: px(0.0),
                    inset: false,
                }])
                .font_family(MONO_FONT)
                .text_size(px(12.5 * scale))
                .opacity(t.clamp(0.0, 1.0))
                .flex()
                .flex_col()
                .when_some(scope, |d, s| {
                    d.child(s).child(
                        div()
                            .flex_none()
                            .h(px(1.0))
                            .mx(px(16.0))
                            .mt(px(6.0))
                            .mb(px(6.5))
                            .bg(p.popover_edge_hsla()),
                    )
                })
                .child(rows)
                .child(levels),
        );

        // Full-window occluding layer: wheel and hover never reach the page; a click outside
        // the menu dismisses it.
        if !self.open {
            // Fading out: paint only, so clicks and keys reach the page at once.
            return div().absolute().inset_0().child(panel).into_any_element();
        }
        div()
            .id("lab-menu-layer")
            .absolute()
            .inset_0()
            .track_focus(&self.focus)
            .key_context("LabMenu")
            .occlude()
            .on_scroll(|_, _, cx| cx.stop_propagation())
            .on_mouse_down(
                MouseButton::Left,
                cx.listener(|_, e: &MouseDownEvent, _, cx| {
                    cx.stop_propagation();
                    if crate::platform_input::secondary_click(&e.modifiers) {
                        cx.emit(LabMenuEvent::RightClickOutside(e.position));
                    } else {
                        cx.emit(LabMenuEvent::Dismiss);
                    }
                }),
            )
            .on_mouse_down(
                MouseButton::Right,
                cx.listener(|_, e: &MouseDownEvent, _, cx| {
                    cx.stop_propagation();
                    cx.emit(LabMenuEvent::RightClickOutside(e.position));
                }),
            )
            .on_key_down(cx.listener(|this, e: &KeyDownEvent, w, cx| {
                if !this.open {
                    return;
                }
                if let Some((key, command)) = this.classify(e) {
                    w.prevent_default();
                    cx.stop_propagation();
                    cx.emit(LabMenuEvent::Key(key, command));
                }
            }))
            .child(panel)
            .into_any_element()
    }
}
