//! Right-hand Overflow sidebar entity (`web/src/features/overflow.ts`, `web/styles/panels.css`).
//!
//! Non-modal scratchpad: opening immediately focuses the Vim-capable multiline `OverflowEditor`
//! (at line 1 col 0 on first open, or restoring the clamped remembered cursor position on reopen,
//! cleanly in Vim Normal mode when Vim is enabled), `Esc` clears selection / exits Vim modes before
//! closing Overflow, `Cmd+Return` moves selection/paragraph into the page, and there are ZERO
//! invented buttons.

use std::cell::Cell;
use std::ops::Range;
use std::rc::Rc;
use std::time::Instant;

use gpui::{prelude::*, *};

use super::DrawerVisibility;
use super::overflow_editor::{OverflowEditor, OverflowEditorEvent};
use crate::chrome::{HAND_FONT, ThemePalette};
use crate::design::{
    dialog,
    motion::{DRAWER_IN, DRAWER_OUT, DRAWER_WIDTH, Easing, Tween},
    scroll::{Tone, paint_thumb},
};

/// Slim, airy translucent scrollbar metrics for Overflow (`4px` rounded pill inset from right edge).
const SCROLLBAR_THUMB_W: f32 = 4.0;
const SCROLLBAR_RIGHT_INSET: f32 = 5.0;
const SCROLLBAR_END_INSET: f32 = 8.0;
const SCROLLBAR_HIT_W: f32 = 14.0;
const SCROLLBAR_MIN_H: f32 = 28.0;
const SCROLLBAR_ALPHA_REST: f32 = 0.22;
const SCROLLBAR_ALPHA_HOVER: f32 = 0.40;
const SCROLLBAR_ALPHA_HELD: f32 = 0.56;
use crate::platform_input::primary_held;
use crate::prefs::Prefs;
use crate::state::{RowKind, SidebarRow, overflow_preview_text};

#[derive(Clone, Debug, PartialEq, Eq)]
pub enum OverflowEvent {
    Changed(String),
    SelectionChanged,
    FocusChanged,
    PointerDown,
    UseSelection(Range<usize>),
    Close,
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
    editor: Entity<OverflowEditor>,
    _editor_sub: Subscription,
    props: OverflowProps,
    slide_anim: Tween,
    width_anim: Tween,
    prev_visibility: DrawerVisibility,
    cmd_dragging: bool,
    /// Scroll container for the scratchpad: long Overflow text scrolls inside the drawer.
    pub(crate) scroll: ScrollHandle,
    /// Slim, soft translucent scrollbar for the scratchpad viewport.
    scrollbar: Rc<OverflowScrollBar>,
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
        let editor = cx.new(|cx| OverflowEditor::new(prefs, palette, initial_text.clone(), cx));
        let editor_sub = cx.subscribe(&editor, Self::on_editor_event);
        Self {
            focus,
            editor,
            _editor_sub: editor_sub,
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
            scrollbar: Rc::new(OverflowScrollBar::default()),
            followed: Rc::new(Cell::new(None)),
        }
    }

    #[cfg(feature = "test-support")]
    pub fn editor(&self) -> Entity<OverflowEditor> {
        self.editor.clone()
    }

    pub fn is_focused(&self, w: &Window, cx: &App) -> bool {
        self.editor.read(cx).is_focused(w) || self.focus.contains_focused(w, cx)
    }

    pub fn input_text(&self, cx: &App) -> String {
        self.editor.read(cx).text().to_string()
    }

    pub fn selection(&self, cx: &App) -> Range<usize> {
        self.editor.read(cx).selection()
    }

    pub fn vim_mode(&self, cx: &App) -> editor::VimMode {
        self.editor.read(cx).vim_mode()
    }

    pub fn vim_pending(&self, cx: &App) -> String {
        self.editor.read(cx).vim_pending()
    }

    /// Exact preview text that `use` (`Cmd+Return`) will insert onto the main page right now.
    pub fn preview_text(&self, cx: &App) -> Option<String> {
        let ed = self.editor.read(cx);
        overflow_preview_text(ed.text(), ed.selection())
    }

    pub fn focus_field(&mut self, w: &mut Window, cx: &mut Context<Self>) {
        self.followed.set(None);
        self.editor.update(cx, |ed, cx| ed.focus_for_open(w, cx));
    }

    pub fn set_smoke_focus(
        &mut self,
        focused: bool,
        selection: Option<Range<usize>>,
        visual_line: bool,
        cx: &mut Context<Self>,
    ) {
        self.editor.update(cx, |ed, cx| {
            ed.set_smoke_focus(focused, selection, visual_line, cx)
        });
    }

    pub(crate) fn set_scroll_y(&self, y: f32, cx: &App) {
        let ed = self.editor.read(cx);
        let sel = ed.selection();
        self.followed.set(Some((sel.end, ed.text().len())));
        let max = f32::from(self.scroll.max_offset().y).max(0.0);
        let clamped = y.max(0.0).min(max);
        self.scroll.set_offset(point(px(0.0), px(-clamped)));
    }

    pub fn sync_props(&mut self, next: OverflowProps, cx: &mut Context<Self>) {
        let now = cx.background_executor().now();
        let instant = next.is_smoke;
        let open = next.visibility.is_visible();
        let was_open = self.prev_visibility.is_visible();
        let target_w = next.prefs.sidebar_width;
        if (target_w - self.props.prefs.sidebar_width).abs() > 0.5 {
            if was_open && open {
                self.width_anim
                    .transition(target_w, DRAWER_WIDTH, Easing::Drawer, instant, now);
            } else {
                self.width_anim.set_settled_at(target_w, now);
            }
        }
        if next.visibility != self.prev_visibility {
            self.prev_visibility = next.visibility;
            if open {
                self.followed.set(None);
            }
            let dur = if open { DRAWER_IN } else { DRAWER_OUT };
            self.slide_anim.transition(
                if open { 1.0 } else { 0.0 },
                dur,
                Easing::Drawer,
                instant,
                now,
            );
        }
        let closing = was_open && !open;
        let text_differs = self.editor.read(cx).text() != next.text;
        self.editor.update(cx, |ed, cx| {
            if closing {
                ed.remember_cursor();
            }
            ed.apply_style_and_prefs(&next.prefs, &next.palette, cx);
            if text_differs {
                ed.set_external_text(next.text.clone(), cx);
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
        self.editor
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

    /// Horizontal pixels currently occupied on the right edge (`width * slide_t`).
    pub fn visible_width(&self, now: Instant) -> f32 {
        self.width_anim.value_at(now) * self.slide_anim.value_at(now).clamp(0.0, 1.0)
    }

    pub fn is_visible(&self, now: Instant) -> bool {
        self.props.visibility.is_visible() || self.slide_anim.value_at(now) > 0.005
    }

    fn on_editor_event(
        &mut self,
        _editor: Entity<OverflowEditor>,
        ev: &OverflowEditorEvent,
        cx: &mut Context<Self>,
    ) {
        match ev {
            OverflowEditorEvent::Changed(text) => {
                self.props.text = text.clone();
                cx.emit(OverflowEvent::Changed(text.clone()));
            }
            OverflowEditorEvent::SelectionChanged => {
                cx.emit(OverflowEvent::SelectionChanged);
            }
            OverflowEditorEvent::FocusChanged => {
                cx.emit(OverflowEvent::FocusChanged);
            }
            OverflowEditorEvent::CloseDrawer => {
                cx.emit(OverflowEvent::Close);
            }
            OverflowEditorEvent::Undo => {
                cx.emit(OverflowEvent::GlobalCommand("undo".to_string()));
            }
            OverflowEditorEvent::Redo => {
                cx.emit(OverflowEvent::GlobalCommand("redo".to_string()));
            }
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

        let title_h = top_offset + 28.0 * scale;
        let hint_h = 92.0;

        let title = div()
            .absolute()
            .top_0()
            .left_0()
            .right_0()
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
        let editor_for_follow = self.editor.clone();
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
                            .child(self.editor.clone()),
                    ),
            )
            .child(super::sidebar_fade::sidebar_scroll_fade(
                &self.scroll,
                palette,
                self.props.prefs.translucent,
                self.props.prefs.translucent_strength,
                scale,
            ))
            .child(self.scrollbar.render(&self.scroll, palette))
            .child(
                canvas(
                    |_, _, _| (),
                    move |_, _, w, cx| {
                        follow_caret(&editor_for_follow, &scroll_for_follow, &followed, w, cx);
                    },
                )
                .absolute()
                .size_0(),
            );

        let use_key = crate::design::keycap::primary_chord(&self.props.prefs.keybindings, "use");
        let hint_content = if let Some(ref key) = use_key {
            crate::design::keycap::footer_hints(
                &[(key.as_str(), "or drag into the page to use")],
                &palette,
                scale,
            )
        } else {
            crate::design::keycap::footer_hints(
                &[("", "Drag into the page to use")],
                &palette,
                scale,
            )
        };
        let hint = div()
            .absolute()
            .bottom_0()
            .left_0()
            .right_0()
            .h(px(hint_h))
            .child(
                div()
                    .absolute()
                    .left(px(22.0))
                    .right(px(22.0))
                    .bottom(px(68.5))
                    .child(hint_content),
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
                    .child(
                        div()
                            .size_full()
                            .flex()
                            .flex_col()
                            .child(div().h(px(title_h)).flex_shrink_0())
                            .child(body)
                            .child(div().h(px(hint_h)).flex_shrink_0()),
                    )
                    .child(title)
                    .child(hint),
            );

        dialog::surface(div().relative().size_full().child(inner))
            .track_focus(&self.focus)
            .key_context("OverflowDrawer")
            .capture_any_mouse_down(cx.listener(|this, e: &MouseDownEvent, w, cx| {
                this.cmd_dragging = e.modifiers.platform || primary_held(&e.modifiers);
                this.editor.update(cx, |ed, cx| ed.focus_keep_cursor(w, cx));
                cx.emit(OverflowEvent::PointerDown);
            }))
            .on_mouse_up(
                MouseButton::Left,
                cx.listener(move |this, e: &MouseUpEvent, w, cx| {
                    if this.cmd_dragging {
                        this.cmd_dragging = false;
                        let drawer_left = f32::from(w.viewport_size().width) - width;
                        if f32::from(e.position.x) < drawer_left {
                            let range = this.editor.read(cx).selection();
                            cx.emit(OverflowEvent::UseSelection(range));
                        }
                    }
                }),
            )
            .capture_key_down(cx.listener(|this, e: &KeyDownEvent, w, cx| {
                use crate::input_router::InputDecision;
                let vim_mode = this.editor.read(cx).vim_mode();
                let m = e.keystroke.modifiers;
                let ctrl_only = m.control && !m.platform && !m.alt && !m.shift;
                let vim_modal = matches!(
                    vim_mode,
                    editor::VimMode::Normal | editor::VimMode::Visual | editor::VimMode::VisualLine
                );
                if (vim_modal
                    && ctrl_only
                    && matches!(e.keystroke.key.as_str(), "u" | "d" | "r" | "["))
                    || (vim_mode == editor::VimMode::Insert
                        && ctrl_only
                        && matches!(e.keystroke.key.as_str(), "[" | "w"))
                {
                    return;
                }
                let event = match super::sidebar_input(
                    crate::state::FocusTarget::OverflowField,
                    &e.keystroke,
                    &this.props.prefs,
                ) {
                    InputDecision::OverflowUse => {
                        OverflowEvent::UseSelection(this.editor.read(cx).selection())
                    }
                    InputDecision::Command(cmd) => OverflowEvent::GlobalCommand(cmd.into()),
                    _ => return,
                };
                cx.emit(event);
                w.prevent_default();
                cx.stop_propagation();
            }))
            .into_any_element()
    }
}

/// Keeps the scratchpad caret inside the scroll viewport (with `scroll-padding-block`
/// 22px / 28px) whenever the caret or text changed since the last follow.
fn follow_caret(
    editor: &Entity<OverflowEditor>,
    scroll: &ScrollHandle,
    followed: &Rc<Cell<Option<(usize, usize)>>>,
    w: &mut Window,
    cx: &mut App,
) {
    let ed = editor.read(cx);
    let len = ed.text().len();
    let Some((caret, caret_y, lh)) = ed.caret_paint_y() else {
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

/// Computes the soft translucent thumb color for Overflow's scrollbar across rest/hover/drag tones.
fn overflow_thumb_color(palette: ThemePalette, tone: f32) -> Hsla {
    let t = tone.clamp(0.0, 1.0);
    let alpha = if t <= 0.5 {
        SCROLLBAR_ALPHA_REST + (SCROLLBAR_ALPHA_HOVER - SCROLLBAR_ALPHA_REST) * (t * 2.0)
    } else {
        SCROLLBAR_ALPHA_HOVER + (SCROLLBAR_ALPHA_HELD - SCROLLBAR_ALPHA_HOVER) * ((t - 0.5) * 2.0)
    };
    let mut color = palette.dim_text_hsla();
    color.a *= alpha;
    color
}

/// Slim, soft translucent trackless scrollbar tailored for the Overflow scratchpad.
#[derive(Default)]
struct OverflowScrollBar {
    grab: Cell<Option<(Pixels, Pixels, Pixels)>>,
    on_bar: Cell<bool>,
    tone: Tone,
}

impl OverflowScrollBar {
    fn render(
        self: &Rc<Self>,
        handle: &ScrollHandle,
        palette: ThemePalette,
    ) -> impl IntoElement + use<> {
        let (list, list2) = (handle.clone(), handle.clone());
        let (sb, sb2) = (self.clone(), self.clone());
        canvas(
            move |_, window, _| {
                let area = list.bounds();
                let view = area.size.height;
                let content = view + list.max_offset().y;
                if content <= view + px(1.0) {
                    return None;
                }
                let ends = px(SCROLLBAR_END_INSET);
                let track = (view - ends * 2.0).max(px(1.0));
                let h = match sb.grab.get() {
                    Some((_, _, h)) => h,
                    None => (track * (view / content))
                        .max(px(SCROLLBAR_MIN_H))
                        .min(track),
                };
                let content = sb.grab.get().map_or(content, |(_, c, _)| c);
                let offset = -list.offset().y;
                let top =
                    area.top() + ends + (track - h) * (offset / (content - view)).clamp(0.0, 1.0);
                let zone = Bounds::new(
                    point(area.right() - px(SCROLLBAR_HIT_W), area.top()),
                    size(px(SCROLLBAR_HIT_W), view),
                );
                Some((
                    area,
                    top,
                    h,
                    track,
                    content,
                    window.insert_hitbox(zone, HitboxBehavior::BlockMouseExceptScroll),
                ))
            },
            move |_, state, window, cx| {
                let sb = sb2;
                let Some((area, top, h, track, content, hitbox)) = state else {
                    sb.grab.set(None);
                    sb.on_bar.set(false);
                    return;
                };
                let view = window.current_view();
                window.set_cursor_style(CursorStyle::Arrow, &hitbox);
                let held = sb.grab.get().is_some();
                let on_bar = hitbox.is_hovered(window);
                sb.on_bar.set(on_bar);
                let target_tone = if held {
                    1.0
                } else if on_bar {
                    0.5
                } else {
                    0.0
                };
                let tone = sb.tone.step(target_tone, window, cx);
                let thumb = Bounds::new(
                    point(
                        area.right() - px(SCROLLBAR_RIGHT_INSET + SCROLLBAR_THUMB_W),
                        top,
                    ),
                    size(px(SCROLLBAR_THUMB_W), h),
                );
                paint_thumb(window, thumb, overflow_thumb_color(palette, tone));

                window.on_mouse_event({
                    let (sb, hitbox, list) = (sb.clone(), hitbox.clone(), list2.clone());
                    move |ev: &MouseDownEvent, phase, window, cx| {
                        if phase != DispatchPhase::Bubble
                            || ev.button != MouseButton::Left
                            || !hitbox.is_hovered(window)
                        {
                            return;
                        }
                        let on_thumb = ev.position.y >= top && ev.position.y <= top + h;
                        let dy = if on_thumb {
                            ev.position.y - top
                        } else {
                            h * 0.5
                        };
                        if !on_thumb {
                            let travel = (track - h).max(px(1.0));
                            let f = ((ev.position.y - dy - area.top() - px(SCROLLBAR_END_INSET))
                                / travel)
                                .clamp(0.0, 1.0);
                            list.set_offset(point(list.offset().x, -list.max_offset().y * f));
                        }
                        sb.grab.set(Some((dy, content, h)));
                        cx.stop_propagation();
                        cx.notify(view);
                        window.refresh();
                    }
                });
                window.on_mouse_event({
                    let (sb, list) = (sb.clone(), list2.clone());
                    move |ev: &MouseMoveEvent, phase, window, cx| {
                        if phase != DispatchPhase::Bubble {
                            return;
                        }
                        match sb.grab.get() {
                            Some((dy, _, h)) if ev.pressed_button == Some(MouseButton::Left) => {
                                let travel = (track - h).max(px(1.0));
                                let f =
                                    ((ev.position.y - dy - area.top() - px(SCROLLBAR_END_INSET))
                                        / travel)
                                        .clamp(0.0, 1.0);
                                list.set_offset(point(list.offset().x, -list.max_offset().y * f));
                                cx.notify(view);
                                window.refresh();
                            }
                            Some(_) => {
                                sb.grab.set(None);
                                cx.notify(view);
                                window.refresh();
                            }
                            None => {
                                let over = ev.position.x >= area.right() - px(SCROLLBAR_HIT_W)
                                    && ev.position.x <= area.right()
                                    && ev.position.y >= area.top()
                                    && ev.position.y <= area.bottom();
                                if over != sb.on_bar.get() {
                                    cx.notify(view);
                                    window.refresh();
                                }
                            }
                        }
                    }
                });
                window.on_mouse_event({
                    let sb = sb.clone();
                    move |ev: &MouseUpEvent, phase, window, cx| {
                        if phase == DispatchPhase::Bubble
                            && ev.button == MouseButton::Left
                            && sb.grab.take().is_some()
                        {
                            cx.notify(view);
                            window.refresh();
                        }
                    }
                });
            },
        )
        .absolute()
        .top(relative(0.5))
        .left(relative(0.5))
        .size_0()
    }
}

#[cfg(test)]
mod tests {
    use super::overflow_thumb_color;
    use crate::chrome::palette_from_theme;
    use crate::prefs::theme_by_id;

    #[test]
    fn overflow_thumb_color_is_soft_at_rest_and_brightens_on_hover_and_drag() {
        for id in ["thoughtbox", "thoughtbox-light"] {
            let p = palette_from_theme(theme_by_id(id));
            let rest = overflow_thumb_color(p, 0.0);
            let hover = overflow_thumb_color(p, 0.5);
            let held = overflow_thumb_color(p, 1.0);
            assert!(
                (0.18..=0.25).contains(&rest.a),
                "{id}: rest alpha must stay subtle (got {})",
                rest.a
            );
            assert!(
                hover.a > rest.a && held.a > hover.a,
                "{id}: thumb alpha must brighten rest ({}) < hover ({}) < held ({})",
                rest.a,
                hover.a,
                held.a
            );
        }
    }
}
