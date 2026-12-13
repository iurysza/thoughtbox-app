//! Right-hand Overflow sidebar entity (`web/src/features/overflow.ts`, `web/styles/panels.css`).
//!
//! Non-modal scratchpad: opening NEVER steals focus from the editor, clicking inside focuses
//! the multiline `TextField`, `Escape` NEVER closes it, `Ctrl+Return` moves selection/paragraph
//! into the page, and there are ZERO invented buttons.

use std::cell::Cell;
use std::ops::Range;
use std::rc::Rc;
use std::time::Instant;

use gpui::{prelude::*, *};

use super::DrawerVisibility;
use crate::chrome::{HAND_FONT, MONO_FONT, ThemePalette};
use crate::design::{
    dialog,
    motion::{DRAWER_IN, DRAWER_OUT, DRAWER_WIDTH, Easing, Tween},
};
use crate::prefs::Prefs;
use crate::state::{RowKind, SidebarRow};
use crate::text_field::{TextField, TextFieldEvent, UndoPolicy};

#[derive(Clone, Debug, PartialEq, Eq)]
pub enum OverflowEvent {
    Changed(String),
    UseSelection(Range<usize>),
    GlobalCommand(String),
}

#[derive(Clone)]
pub struct OverflowProps {
    pub visibility: DrawerVisibility,
    pub is_smoke: bool,
    pub prefs: Prefs,
    pub palette: ThemePalette,
    pub text: String,
}

impl Default for OverflowProps {
    fn default() -> Self {
        let prefs = Prefs::default();
        let palette = crate::chrome::palette_from_theme(prefs.current_theme());
        Self {
            visibility: DrawerVisibility::Closed,
            is_smoke: false,
            prefs,
            palette,
            text: String::new(),
        }
    }
}

pub struct OverflowPanel {
    focus: FocusHandle,
    field: Entity<TextField>,
    _field_sub: Subscription,
    props: OverflowProps,
    slide_anim: Tween,
    width_anim: Tween,
    prev_visibility: DrawerVisibility,
    cmd_dragging: bool,
    /// Scroll container for the scratchpad: long Overflow text scrolls inside the drawer.
    pub(crate) scroll: ScrollHandle,
    /// `(caret byte, text len)` last followed; a change (typing, arrows) re-reveals the caret,
    /// wheel scrolling alone never fights the user.
    followed: Rc<Cell<Option<(usize, usize)>>>,
}

impl EventEmitter<OverflowEvent> for OverflowPanel {}

impl OverflowPanel {
    pub fn new(
        prefs: &Prefs,
        palette: &ThemePalette,
        initial_text: String,
        cx: &mut Context<Self>,
    ) -> Self {
        let now = cx.background_executor().now();
        let focus = cx.focus_handle();
        let scale = if prefs.ui_scale.is_finite() && prefs.ui_scale > 0.0 {
            prefs.ui_scale
        } else {
            1.0
        };
        let field = cx.new(|cx| {
            let mut tf = TextField::new(palette, cx);
            tf.set_multiline(true);
            tf.set_wrap(true);
            tf.set_undo_policy(UndoPolicy::DelegateToOwner);
            tf.apply_palette(
                palette,
                prefs.font.clone(),
                15.0 * scale,
                22.0 * scale,
                palette.text_hsla(),
                palette.dim_text_hsla(),
            );
            if !initial_text.is_empty() {
                tf.set_text_to_end(initial_text.clone(), cx);
            }
            tf
        });
        let field_sub = cx.subscribe(&field, Self::on_field_event);
        Self {
            focus,
            field,
            _field_sub: field_sub,
            props: OverflowProps {
                prefs: prefs.clone(),
                palette: *palette,
                text: initial_text,
                ..OverflowProps::default()
            },
            slide_anim: Tween::settled_at(0.0, now),
            width_anim: Tween::settled_at(prefs.sidebar_width, now),
            prev_visibility: DrawerVisibility::Closed,
            cmd_dragging: false,
            scroll: ScrollHandle::new(),
            followed: Rc::new(Cell::new(None)),
        }
    }

    #[cfg(feature = "test-support")]
    pub fn field(&self) -> Entity<TextField> {
        self.field.clone()
    }

    pub fn is_focused(&self, w: &Window, cx: &App) -> bool {
        self.field.read(cx).focus_handle().is_focused(w) || self.focus.contains_focused(w, cx)
    }

    pub fn input_text(&self, cx: &App) -> String {
        self.field.read(cx).text().to_string()
    }

    pub fn selection(&self, cx: &App) -> Range<usize> {
        self.field.read(cx).selection()
    }

    pub fn focus_field(&mut self, w: &mut Window, cx: &mut Context<Self>) {
        self.field.update(cx, |f, cx| f.focus_end(w, cx));
    }

    pub fn sync_props(&mut self, next: OverflowProps, cx: &mut Context<Self>) {
        let now = cx.background_executor().now();
        let instant = next.is_smoke;
        let target_w = next.prefs.sidebar_width;
        if (target_w - self.props.prefs.sidebar_width).abs() > 0.5 {
            self.width_anim
                .transition(target_w, DRAWER_WIDTH, Easing::Drawer, instant, now);
        }
        let open = next.visibility.is_visible();
        if next.visibility != self.prev_visibility {
            self.prev_visibility = next.visibility;
            let dur = if open { DRAWER_IN } else { DRAWER_OUT };
            self.slide_anim.transition(
                if open { 1.0 } else { 0.0 },
                dur,
                Easing::Drawer,
                instant,
                now,
            );
        }
        let scale = if next.prefs.ui_scale.is_finite() && next.prefs.ui_scale > 0.0 {
            next.prefs.ui_scale
        } else {
            1.0
        };
        let text_differs = self.field.read(cx).text() != next.text;
        self.field.update(cx, |f, cx| {
            f.apply_palette(
                &next.palette,
                next.prefs.font.clone(),
                15.0 * scale,
                22.0 * scale,
                next.palette.text_hsla(),
                next.palette.dim_text_hsla(),
            );
            if text_differs {
                f.set_text_to_end(next.text.clone(), cx);
            }
        });
        self.props = next;
    }

    pub fn is_animating(&self, now: Instant) -> bool {
        self.slide_anim.is_active_at(now) || self.width_anim.is_active_at(now)
    }

    #[cfg(feature = "test-support")]
    pub fn slide_animating(&self, now: Instant) -> bool {
        self.slide_anim.is_active_at(now)
    }

    #[cfg(feature = "test-support")]
    pub fn width_animating(&self, now: Instant) -> bool {
        self.width_anim.is_active_at(now)
    }

    /// Visible control labels rendered in Overflow (always empty — zero buttons per §6).
    pub fn visible_controls(&self) -> Vec<String> {
        Vec::new()
    }

    /// Non-empty overflow paragraphs rendered in the scratchpad.
    pub fn snapshot_rows(&self, cx: &App) -> Vec<SidebarRow> {
        self.field
            .read(cx)
            .text()
            .split("\n\n")
            .map(str::trim)
            .filter(|s| !s.is_empty())
            .map(|chunk| SidebarRow {
                text: chunk.to_string(),
                kind: RowKind::OverflowParagraph,
            })
            .collect()
    }

    pub fn current_width(&self, now: Instant) -> f32 {
        self.width_anim.value_at(now)
    }

    pub fn is_visible(&self, now: Instant) -> bool {
        self.props.visibility.is_visible() || self.slide_anim.value_at(now) > 0.005
    }

    fn on_field_event(
        &mut self,
        _field: Entity<TextField>,
        ev: &TextFieldEvent,
        cx: &mut Context<Self>,
    ) {
        match ev {
            TextFieldEvent::Changed(text) => {
                self.props.text = text.clone();
                cx.emit(OverflowEvent::Changed(text.clone()));
            }
            TextFieldEvent::Undo => {
                cx.emit(OverflowEvent::GlobalCommand("undo".to_string()));
            }
            TextFieldEvent::Redo => {
                cx.emit(OverflowEvent::GlobalCommand("redo".to_string()));
            }
            _ => {}
        }
    }
}

impl Render for OverflowPanel {
    fn render(&mut self, w: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let now = cx.background_executor().now();
        if !self.is_visible(now) {
            return div().into_any_element();
        }
        if self.is_animating(now) {
            w.request_animation_frame();
        }

        let palette = self.props.palette;
        let scale = if self.props.prefs.ui_scale.is_finite() && self.props.prefs.ui_scale > 0.0 {
            self.props.prefs.ui_scale
        } else {
            1.0
        };
        let slide_t = self.slide_anim.value_at(now);
        let width = self.width_anim.value_at(now);
        let slide_right = -width * (1.0 - slide_t);
        let vh = f32::from(w.viewport_size().height);
        let top_offset = (vh * 0.18 + 0.4).max(72.0);

        let panel_glass = palette.panel_glass_hsla(
            self.props.prefs.translucent,
            self.props.prefs.translucent_strength,
        );

        let title = div()
            .pt(px(top_offset))
            .pl(px(22.0))
            .pr(px(22.0))
            .font_family(HAND_FONT)
            .text_size(px(20.2 * scale))
            .line_height(px(28.0 * scale))
            .text_color(palette.accent_hsla())
            .child("Overflow");

        // `panels.css:299`: textarea top is `18vh + 23.3px` + `16px` padding while title ends at
        // `18vh + 28.4px`, leaving `11px` gap between title and first scratchpad line.
        // Scrollable scratchpad (`panels.css:319` `overflow-y: auto; scroll-padding-block`):
        // wheel scrolls the text, typing past the bottom follows the caret, and the drawer
        // surface swallows wheel events so the page never scrolls underneath.
        let field_for_follow = self.field.clone();
        let scroll_for_follow = self.scroll.clone();
        let followed = self.followed.clone();
        let body = div()
            .flex_1()
            .min_h_0()
            .relative()
            .child(
                div()
                    .id("overflow-scroll")
                    .size_full()
                    .overflow_y_scroll()
                    .track_scroll(&self.scroll)
                    .child(
                        div()
                            .px(px(22.0))
                            .pt(px(11.0))
                            .pb(px(24.0))
                            .child(self.field.clone()),
                    ),
            )
            .child(crate::design::scroll::bar(
                "overflow-scroll",
                &self.scroll,
                4.0,
            ))
            .child(
                canvas(
                    |_, _, _| (),
                    move |_, _, w, cx| {
                        follow_caret(&field_for_follow, &scroll_for_follow, &followed, w, cx);
                    },
                )
                .absolute()
                .size_0(),
            );

        let hint = div().h(px(92.0)).flex_shrink_0().relative().child(
            div()
                .absolute()
                .left(px(22.0))
                .right(px(22.0))
                .bottom(px(70.5))
                .font_family(MONO_FONT)
                .text_size(px(10.0 * scale))
                .line_height(px(14.0 * scale))
                .text_color(palette.dim_text_hsla())
                .child("ctrl+↵ or drag into the page to use"),
        );

        let inner = div()
            .absolute()
            .right(px(slide_right))
            .top_0()
            .bottom_0()
            .w(px(width))
            .child(super::frosted_panel_backdrop(panel_glass))
            .child(
                div()
                    .relative()
                    .size_full()
                    .border_l_1()
                    .border_color(palette.edge_hsla())
                    .flex()
                    .flex_col()
                    .child(title)
                    .child(body)
                    .child(hint),
            );

        dialog::surface(div().relative().size_full().child(inner))
            .track_focus(&self.focus)
            .key_context("OverflowDrawer")
            .capture_any_mouse_down(cx.listener(|this, e: &MouseDownEvent, w, cx| {
                this.cmd_dragging = e.modifiers.platform;
                this.focus_field(w, cx);
            }))
            .on_mouse_up(
                MouseButton::Left,
                cx.listener(move |this, e: &MouseUpEvent, w, cx| {
                    if this.cmd_dragging {
                        this.cmd_dragging = false;
                        let drawer_left = f32::from(w.viewport_size().width) - width;
                        if f32::from(e.position.x) < drawer_left {
                            let range = this.field.read(cx).selection();
                            cx.emit(OverflowEvent::UseSelection(range));
                        }
                    }
                }),
            )
            .capture_key_down(cx.listener(|this, e: &KeyDownEvent, w, cx| {
                let ks = &e.keystroke;
                // Ctrl+Return moves the selected text (or enclosing paragraph) into the editor page.
                if ks.key == "enter"
                    && ks.modifiers.control
                    && !ks.modifiers.platform
                    && !ks.modifiers.alt
                    && !ks.modifiers.shift
                {
                    let range = this.field.read(cx).selection();
                    cx.emit(OverflowEvent::UseSelection(range));
                    w.prevent_default();
                    cx.stop_propagation();
                    return;
                }
                // Escape NEVER closes Overflow (`ORIGINAL-BEHAVIOUR.md` §1, `OPEN-QUESTIONS-ANSWERED.md` §3).
                if let Some(cmd) = super::sidebar_global_command(e, &this.props.prefs) {
                    cx.emit(OverflowEvent::GlobalCommand(cmd));
                    w.prevent_default();
                    cx.stop_propagation();
                }
            }))
            .into_any_element()
    }
}

/// Keeps the scratchpad caret inside the scroll viewport (with `scroll-padding-block`
/// 22px / 28px) whenever the caret or text changed since the last follow.
fn follow_caret(
    field: &Entity<TextField>,
    scroll: &ScrollHandle,
    followed: &Rc<Cell<Option<(usize, usize)>>>,
    w: &mut Window,
    cx: &mut App,
) {
    let f = field.read(cx);
    let len = f.text().len();
    let Some((caret, caret_y, lh)) = f.caret_paint_y() else {
        return;
    };
    let key = Some((caret, len));
    if followed.get() == key {
        return;
    }
    let vb = scroll.bounds();
    if f32::from(vb.size.height) <= 1.0 {
        return;
    }
    followed.set(key);
    let (pad_top, pad_bottom) = (22.0, 28.0);
    let top = f32::from(vb.top()) + pad_top;
    let bottom = f32::from(vb.bottom()) - pad_bottom;
    let delta = if caret_y + lh > bottom {
        caret_y + lh - bottom
    } else if caret_y < top {
        caret_y - top
    } else {
        return;
    };
    let off = scroll.offset();
    let max = f32::from(scroll.max_offset().y);
    let next_y = (f32::from(off.y) - delta).clamp(-max.max(0.0), 0.0);
    if (next_y - f32::from(off.y)).abs() > 0.5 {
        scroll.set_offset(point(off.x, px(next_y)));
        w.refresh();
    }
}
