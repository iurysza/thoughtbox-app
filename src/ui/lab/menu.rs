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
}

pub struct LabMenuView {
    focus: FocusHandle,
    prefs: Prefs,
    palette: ThemePalette,
    /// Last open menu, kept while the fade-out runs.
    shown: Option<LabMenu>,
    open: bool,
    anim: Tween,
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
        }
    }

    pub fn is_focused(&self, w: &Window) -> bool {
        self.focus.is_focused(w)
    }

    pub fn focus(&self, w: &mut Window, cx: &mut App) {
        self.focus.focus(w, cx);
    }

    /// Pushes the current menu (or `None` when closed) and starts the open/close tween.
    pub fn sync(
        &mut self,
        menu: Option<&LabMenu>,
        prefs: &Prefs,
        palette: &ThemePalette,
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
            let (target, dur) = match (next_open, reduced(prefs)) {
                (_, true) => (f32::from(u8::from(next_open)), MENU_REDUCED),
                (true, false) => (1.0, MENU_IN),
                (false, false) => (0.0, MENU_OUT),
            };
            self.anim.animate_to_at(target, dur, Easing::EaseOut, now);
        }
        cx.notify();
    }

    pub fn is_animating(&self, now: Instant) -> bool {
        self.anim.is_active_at(now)
    }

    fn classify(&self, e: &KeyDownEvent) -> Option<(LabMenuKey, Option<String>)> {
        let menu = self.shown.as_ref()?;
        let chord = crate::keystroke_to_chord(&e.keystroke)?;
        let command = self
            .prefs
            .keybindings
            .command_for(&chord)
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
                .px(px(16.0))
                .pb(px(8.0))
                .font_family(MONO_FONT)
                .text_size(px(11.0 * scale))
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
        let p = self.palette;
        let scale = ui_scale(&self.prefs);
        let width = (MENU_WIDTH * scale.max(1.0)).min(f32::from(w.viewport_size().width) - 32.0);
        let lift = if reduced(&self.prefs) {
            px(0.0)
        } else {
            rise(t, 8.0)
        };

        let mut rows = div().flex().flex_col().px(px(6.0));
        for (i, label) in LabMenu::row_labels().into_iter().enumerate() {
            let current = menu.zone == LabMenuZone::Row && menu.index == i;
            let note = (i == 0).then_some(GUIDE_NOTE);
            rows = rows.child(
                div()
                    .id(("lab-row", i))
                    .h(px(31.0 * scale))
                    .px(px(10.0))
                    .rounded(px(6.0))
                    .flex()
                    .items_center()
                    .justify_between()
                    .cursor_pointer()
                    .when(current, |d| {
                        d.bg(p.row_lit_hsla())
                            .border_l_2()
                            .border_color(p.accent_hsla())
                    })
                    .text_color(if current {
                        p.text_hsla()
                    } else {
                        p.dim_text_hsla()
                    })
                    .child(label)
                    .when_some(note, |d, n| {
                        d.child(div().text_color(p.dim_text_hsla()).child(n))
                    })
                    .on_hover(cx.listener(move |_, hovered: &bool, _, cx| {
                        if *hovered {
                            cx.emit(LabMenuEvent::HoverRow(i));
                        }
                    }))
                    .on_click(cx.listener(move |_, _, _, cx| {
                        cx.emit(LabMenuEvent::RunRow(i));
                    })),
            );
        }

        let mut levels = div()
            .flex()
            .items_center()
            .gap(px(6.0))
            .px(px(12.0))
            .pt(px(10.0));
        for (i, label) in LabMenu::level_labels().into_iter().enumerate() {
            let current = menu.zone == LabMenuZone::Level && menu.index == i;
            let pending = menu.pending_level == i;
            let amount = i
                .checked_sub(1)
                .and_then(|j| TrimLevel::ALL.get(j))
                .map(|l| format!("~{}%", l.percent()));
            levels = levels.child(
                div()
                    .id(("lab-level", i))
                    .flex_1()
                    .h(px(44.0 * scale))
                    .rounded(px(6.0))
                    .border_1()
                    .border_color(if current {
                        p.accent_hsla()
                    } else if pending {
                        hsla_hex_alpha(p.text, 0.35)
                    } else {
                        hsla_hex_alpha(p.text, 0.12)
                    })
                    .when(current, |d| d.bg(hsla_hex_alpha(p.accent, 0.14)))
                    .flex()
                    .flex_col()
                    .items_center()
                    .justify_center()
                    .cursor_pointer()
                    .text_color(if current || pending {
                        p.text_hsla()
                    } else {
                        p.dim_text_hsla()
                    })
                    .child(label)
                    .when_some(amount, |d, a| {
                        d.child(
                            div()
                                .text_size(px(10.5 * scale))
                                .text_color(if current {
                                    p.accent_hsla()
                                } else {
                                    p.dim_text_hsla()
                                })
                                .child(a),
                        )
                    })
                    .on_hover(cx.listener(move |_, hovered: &bool, _, cx| {
                        if *hovered {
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
                .when_some(scope, |d, s| d.child(s))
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
                cx.listener(|_, _, _, cx| {
                    cx.stop_propagation();
                    cx.emit(LabMenuEvent::Dismiss);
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
