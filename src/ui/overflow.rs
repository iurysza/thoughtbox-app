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
use crate::chrome::{HAND_FONT, ThemePalette, hsla_hex_alpha};
use crate::design::{
    dialog,
    motion::{DRAWER_IN, DRAWER_OUT, DRAWER_WIDTH, Easing, Tween},
    scroll::{Tone, paint_thumb},
};

/// Top and bottom smooth scroll fade height (logical px, scaled by `ui_scale`; matches
/// `panels.css:324-337` fade mask so scrolled text dissolves gently instead of clipping hard).
const SCROLL_FADE_TOP_PX: f32 = 30.0;
const SCROLL_FADE_BOTTOM_PX: f32 = 30.0;
/// Solid 2px cap at the clip edge so Retina subpixel glyphs never peek through at `y = 0`.
const SCROLL_FADE_SOLID_PX: f32 = 2.0;
/// Outer feather painted behind the header/footer chrome so even translucent glass windows
/// (where desktop vibrancy can shift the panel tint by a few RGB steps) never show a hard seam.
const SCROLL_FADE_OUTER_PX: f32 = 14.0;
/// Scroll distances over which top/bottom fades ramp `0 -> 1` (unscrolled first/last lines stay crisp;
/// full fade is reached before text touches the clip boundary given `pt = 11px`, `pb = 24px`).
const SCROLL_FADE_TOP_RAMP_PX: f32 = 10.0;
const SCROLL_FADE_BOTTOM_RAMP_PX: f32 = 12.0;

/// Slim, airy translucent scrollbar metrics for Overflow (`4px` rounded pill inset from right edge).
const SCROLLBAR_THUMB_W: f32 = 4.0;
const SCROLLBAR_RIGHT_INSET: f32 = 5.0;
const SCROLLBAR_END_INSET: f32 = 8.0;
const SCROLLBAR_HIT_W: f32 = 14.0;
const SCROLLBAR_MIN_H: f32 = 28.0;
const SCROLLBAR_ALPHA_REST: f32 = 0.22;
const SCROLLBAR_ALPHA_HOVER: f32 = 0.40;
const SCROLLBAR_ALPHA_HELD: f32 = 0.56;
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
            scrollbar: Rc::new(OverflowScrollBar::default()),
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
        let field_for_follow = self.field.clone();
        let scroll_for_follow = self.scroll.clone();
        let scroll_for_fade = self.scroll.clone();
        let fade_surface = blend_hex(palette.bg, palette.panel, panel_glass.a);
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
            .child(
                canvas(
                    |_, _, _| (),
                    move |bounds, _, w, _| {
                        paint_overflow_scroll_fade(
                            bounds,
                            &scroll_for_fade,
                            fade_surface,
                            scale,
                            w,
                        );
                    },
                )
                .absolute()
                .inset_0(),
            )
            .child(self.scrollbar.render(&self.scroll, palette))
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

        let use_key = self
            .props
            .prefs
            .keybindings
            .keys_for("use")
            .into_iter()
            .next()
            .unwrap_or_else(|| "Ctrl+Return".to_string());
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
                    .child(crate::design::keycap::footer_hints(
                        &[(&use_key, "or drag into the page to use")],
                        &palette,
                        scale,
                    )),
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

/// Blends `fg` over `bg` at `alpha` (`0..=1`), matching the composited frosted panel backdrop
/// (`panel_glass` over `palette.bg`) so scroll fades merge seamlessly in dark and light themes.
fn blend_hex(bg: u32, fg: u32, alpha: f32) -> u32 {
    let a = alpha.clamp(0.0, 1.0);
    let ch = |shift: u32| -> u32 {
        let b = ((bg >> shift) & 0xff) as f32;
        let f = ((fg >> shift) & 0xff) as f32;
        (b * (1.0 - a) + f * a).round().clamp(0.0, 255.0) as u32
    };
    (ch(16) << 16) | (ch(8) << 8) | ch(0)
}

/// Smoothstep easing `t^2 * (3 - 2t)` for zero-slope feathering at both ends of a fade band.
fn smoothstep(t: f32) -> f32 {
    let x = t.clamp(0.0, 1.0);
    x * x * (3.0 - 2.0 * x)
}

/// Returns `(top_strength, bottom_strength)` in `0.0..=1.0` for Overflow's scroll fade overlays.
fn scroll_fade_strengths(scrolled_top: f32, max_scroll: f32) -> (f32, f32) {
    let top = scrolled_top.max(0.0);
    let max = max_scroll.max(0.0);
    let remaining = (max - top).max(0.0);
    let top_s = (top / SCROLL_FADE_TOP_RAMP_PX).clamp(0.0, 1.0);
    let bottom_s = (remaining / SCROLL_FADE_BOTTOM_RAMP_PX).clamp(0.0, 1.0);
    (top_s, bottom_s)
}

/// Paints smooth 1px-stepped top and bottom scroll fades over the Overflow scroll viewport.
/// Uses a hitbox-free `canvas` so mouse clicks, wheel scrolling, and text selection pass through.
fn paint_overflow_scroll_fade(
    bounds: Bounds<Pixels>,
    scroll: &ScrollHandle,
    surface_hex: u32,
    scale: f32,
    w: &mut Window,
) {
    let view_h = f32::from(bounds.size.height);
    if view_h <= 2.0 {
        return;
    }
    let scrolled_top = (-f32::from(scroll.offset().y)).max(0.0);
    let max_scroll = f32::from(scroll.max_offset().y).max(0.0);
    let (top_s, bottom_s) = scroll_fade_strengths(scrolled_top, max_scroll);

    let x = bounds.origin.x;
    let width = bounds.size.width;
    let top_y = f32::from(bounds.origin.y);
    let bottom_y = f32::from(bounds.origin.y + bounds.size.height);
    let max_band = (view_h * 0.25).floor().max(8.0);
    let outer = (SCROLL_FADE_OUTER_PX * scale).round().max(4.0);
    let outer_steps = outer as usize;

    if top_s > 0.004 {
        // Outer upward feather behind the header title eliminates any Mach-band seam on
        // translucent glass windows while keeping the title crisp on top.
        for i in 0..outer_steps {
            let t = ((i + 1) as f32) / (outer_steps as f32);
            let alpha = smoothstep(t) * top_s;
            if alpha <= 0.002 {
                continue;
            }
            w.paint_quad(fill(
                Bounds::new(point(x, px(top_y - outer + i as f32)), size(width, px(1.0))),
                hsla_hex_alpha(surface_hex, alpha),
            ));
        }

        let band = (SCROLL_FADE_TOP_PX * scale).round().clamp(8.0, max_band);
        let steps = band as usize;
        let ramp_denom = (band - SCROLL_FADE_SOLID_PX).max(1.0);
        for i in 0..steps {
            let t = ((i as f32) - SCROLL_FADE_SOLID_PX + 1.0).max(0.0) / ramp_denom;
            let alpha = (1.0 - smoothstep(t)) * top_s;
            if alpha <= 0.002 {
                continue;
            }
            w.paint_quad(fill(
                Bounds::new(point(x, px(top_y + i as f32)), size(width, px(1.0))),
                hsla_hex_alpha(surface_hex, alpha),
            ));
        }
    }

    if bottom_s > 0.004 {
        let band = (SCROLL_FADE_BOTTOM_PX * scale).round().clamp(8.0, max_band);
        let steps = band as usize;
        let start_y = bottom_y - band;
        let ramp_denom = (band - SCROLL_FADE_SOLID_PX).max(1.0);
        for i in 0..steps {
            let dist_from_bottom = (steps - 1 - i) as f32;
            let t = (dist_from_bottom - SCROLL_FADE_SOLID_PX + 1.0).max(0.0) / ramp_denom;
            let alpha = (1.0 - smoothstep(t)) * bottom_s;
            if alpha <= 0.002 {
                continue;
            }
            w.paint_quad(fill(
                Bounds::new(point(x, px(start_y + i as f32)), size(width, px(1.0))),
                hsla_hex_alpha(surface_hex, alpha),
            ));
        }

        // Outer downward feather behind the footer hint eliminates any bottom seam on glass.
        for i in 0..outer_steps {
            let t = (i as f32) / (outer_steps as f32);
            let alpha = (1.0 - smoothstep(t)) * bottom_s;
            if alpha <= 0.002 {
                continue;
            }
            w.paint_quad(fill(
                Bounds::new(point(x, px(bottom_y + i as f32)), size(width, px(1.0))),
                hsla_hex_alpha(surface_hex, alpha),
            ));
        }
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
    use super::{blend_hex, overflow_thumb_color, scroll_fade_strengths};
    use crate::chrome::palette_from_theme;
    use crate::prefs::theme_by_id;

    #[test]
    fn scroll_fade_strengths_ramp_cleanly_at_edges() {
        // Short content: neither fade active.
        assert_eq!(scroll_fade_strengths(0.0, 0.0), (0.0, 0.0));
        // Long content at top: top fade off, bottom fade active.
        assert_eq!(scroll_fade_strengths(0.0, 200.0), (0.0, 1.0));
        // Mid-scroll: both fades fully active.
        assert_eq!(scroll_fade_strengths(80.0, 200.0), (1.0, 1.0));
        // At bottom: top fade active, bottom fade off.
        assert_eq!(scroll_fade_strengths(200.0, 200.0), (1.0, 0.0));
        // Partial ramp near top edge.
        let (top_half, bottom_full) = scroll_fade_strengths(5.0, 200.0);
        assert!((top_half - 0.5).abs() < 1e-4);
        assert_eq!(bottom_full, 1.0);
    }

    #[test]
    fn blend_hex_matches_dark_and_light_frosted_surfaces() {
        let dark = palette_from_theme(theme_by_id("write-on"));
        let dark_glass = dark.panel_glass_hsla(false, 0.0);
        assert_eq!(blend_hex(dark.bg, dark.panel, dark_glass.a), 0x090e1f);

        let light = palette_from_theme(theme_by_id("write-on-light"));
        let light_glass = light.panel_glass_hsla(false, 0.0);
        assert_eq!(blend_hex(light.bg, light.panel, light_glass.a), 0xf0eae2);
    }

    #[test]
    fn overflow_thumb_color_is_soft_at_rest_and_brightens_on_hover_and_drag() {
        for id in ["write-on", "write-on-light"] {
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
