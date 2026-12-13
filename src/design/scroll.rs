//! Hover/drag trackless scrollbar ported from `refs/quiet-md/src/design/scroll.rs`.
//!
//! Renders over any `overflow_y_scroll` container tracked by a GPUI `ScrollHandle`, fading in on
//! hover or scroll and supporting smooth thumb dragging.

use std::cell::Cell;
use std::rc::Rc;
use std::time::{Duration, Instant};

use gpui::*;

pub const THUMB: f32 = 6.5;
pub const PAD: f32 = 2.0;
pub const BAR: f32 = 10.0;
pub const MIN: f32 = 24.0;
pub const HIDE: Duration = Duration::from_millis(600);
pub const FADE: Duration = Duration::from_millis(150);

pub const HOVER: f32 = 0.5;
pub const HELD: f32 = 1.0;

pub fn ends_for(r: f32) -> f32 {
    if r > 0.0 { r + PAD } else { PAD }
}

pub fn thumb_tone(tone: f32, alpha: f32) -> Hsla {
    let a = (0.14 + 0.28 * tone.clamp(0.0, 1.0)) * alpha.clamp(0.0, 1.0);
    super::color::muted_thumb(a)
}

pub fn paint_thumb(window: &mut Window, thumb: Bounds<Pixels>, color: Hsla) {
    window
        .paint_quad(fill(thumb, color).corner_radii(thumb.size.width.min(thumb.size.height) * 0.5));
}

fn wake(window: &mut Window, cx: &mut App, wait: Duration) {
    let (handle, view) = (window.window_handle(), window.current_view());
    cx.spawn(async move |cx| {
        cx.background_executor().timer(wait).await;
        if let Err(err) = handle.update(cx, |_, window, cx| redraw(view, window, cx)) {
            // Window closed before scrollbar fade timer fired; ignore closed-window wake.
            let _err = err;
        }
    })
    .detach();
}

fn redraw(view: EntityId, window: &mut Window, cx: &mut App) {
    cx.notify(view);
    window.refresh();
}

#[derive(Default)]
pub struct Tone {
    at: Cell<Option<(f32, Instant)>>,
}

impl Tone {
    pub fn step(&self, target: f32, window: &mut Window, cx: &mut App) -> f32 {
        let now = cx.background_executor().now();
        let (v, t) = self.at.get().unwrap_or((target, now));
        let d = now.duration_since(t).as_secs_f32() / FADE.as_secs_f32();
        let v = if target > v {
            (v + d).min(target)
        } else if target < v {
            (v - d).max(target)
        } else {
            v
        };
        self.at.set(Some((v, now)));
        if (v - target).abs() > 1e-4 {
            wake(window, cx, super::motion::DRAG_AUTOSCROLL_TICK);
        }
        v
    }
}

#[derive(Default)]
pub struct Fade {
    at: Cell<Option<(f32, Instant)>>,
    moved: Cell<Option<(f32, Option<Instant>)>>,
    seen: Cell<Option<Instant>>,
}

impl Fade {
    pub fn step(&self, active: bool, offset: f32, window: &mut Window, cx: &mut App) -> f32 {
        let now = cx.background_executor().now();
        match self.moved.get() {
            Some((o, _)) if (o - offset).abs() < 0.5 => {}
            None => self.moved.set(Some((offset, None))),
            _ => self.moved.set(Some((offset, Some(now)))),
        }
        let scrolled = self
            .moved
            .get()
            .is_some_and(|(_, t)| t.is_some_and(|t| now.duration_since(t) < HIDE));
        if active || scrolled {
            self.seen.set(Some(now));
        }
        let lingering = self
            .seen
            .get()
            .is_some_and(|t| now.duration_since(t) < HIDE);
        let target = if active || scrolled || lingering {
            1.0
        } else {
            0.0
        };
        let (a, t) = self.at.get().unwrap_or((0.0, now));
        let step = now.duration_since(t).as_secs_f32() / FADE.as_secs_f32();
        let a = if target > a {
            (a + step).min(1.0)
        } else if target < a {
            (a - step).max(0.0)
        } else {
            a
        };
        self.at.set(Some((a, now)));
        let wait = if (a - target).abs() > 1e-4 {
            Some(super::motion::DRAG_AUTOSCROLL_TICK)
        } else if lingering && !active {
            self.seen
                .get()
                .map(|t| HIDE.saturating_sub(now.duration_since(t)) + Duration::from_millis(1))
        } else {
            None
        };
        if let Some(wait) = wait {
            wake(window, cx, wait);
        }
        a
    }
}

#[derive(Default)]
pub struct ScrollBar {
    grab: Cell<Option<(Pixels, Pixels, Pixels)>>,
    fade: Fade,
    radius: Cell<(f32, f32)>,
    over: Cell<bool>,
    on_thumb: Cell<bool>,
    tone: Tone,
}

impl ScrollBar {
    pub fn render(self: &Rc<Self>, handle: &ScrollHandle) -> impl IntoElement + use<> {
        let (list, list2) = (handle.clone(), handle.clone());
        let (sb, sb2) = (self.clone(), self.clone());
        canvas(
            move |_, window, _| {
                let area = list.bounds();
                let inset = px(PAD);
                let (r_top, r_bottom) = sb.radius.get();
                let (ends, ends_b) = (px(ends_for(r_top)), px(ends_for(r_bottom)));
                let view = area.size.height;
                let content = view + list.max_offset().y;
                if content <= view + px(1.0) {
                    return None;
                }
                let track = (view - ends - ends_b).max(px(1.0));
                let h = match sb.grab.get() {
                    Some((_, _, h)) => h,
                    None => (track * (view / content)).max(px(MIN)).min(track),
                };
                let content = sb.grab.get().map_or(content, |(_, c, _)| c);
                let offset = -list.offset().y;
                let top =
                    area.top() + ends + (track - h) * (offset / (content - view)).clamp(0.0, 1.0);
                let zone = Bounds::new(
                    point(area.right() - px(BAR), area.top()),
                    size(px(BAR), view),
                );
                Some((
                    area,
                    top,
                    h,
                    track,
                    inset,
                    content,
                    offset,
                    window.insert_hitbox(zone, HitboxBehavior::BlockMouseExceptScroll),
                ))
            },
            move |_, state, window, cx| {
                let sb = sb2;
                let Some((area, top, h, track, inset, content, offset, hitbox)) = state else {
                    sb.grab.set(None);
                    return;
                };
                let view = window.current_view();
                window.set_cursor_style(CursorStyle::Arrow, &hitbox);
                let held = sb.grab.get().is_some();
                let mouse = window.mouse_position();
                let over = area.contains(&mouse);
                sb.over.set(over);
                let on_thumb = hitbox.is_hovered(window) && mouse.y >= top && mouse.y <= top + h;
                sb.on_thumb.set(on_thumb);
                let a = sb.fade.step(over || held, f32::from(offset), window, cx);
                let tone = sb.tone.step(
                    if held {
                        HELD
                    } else if on_thumb {
                        HOVER
                    } else {
                        0.0
                    },
                    window,
                    cx,
                );
                if a > 0.0 {
                    let thumb = Bounds::new(
                        point(area.right() - inset - px(THUMB), top),
                        size(px(THUMB), h),
                    );
                    paint_thumb(window, thumb, thumb_tone(tone, a));
                }
                window.on_mouse_event({
                    let (sb, hitbox, list) = (sb.clone(), hitbox.clone(), list2.clone());
                    move |ev: &MouseDownEvent, phase, window, cx| {
                        if phase != DispatchPhase::Bubble
                            || ev.button != MouseButton::Left
                            || !hitbox.is_hovered(window)
                        {
                            return;
                        }
                        let on = ev.position.y >= top && ev.position.y <= top + h;
                        let dy = if on { ev.position.y - top } else { h * 0.5 };
                        if !on {
                            let travel = (track - h).max(px(1.0));
                            let f = ((ev.position.y
                                - dy
                                - area.top()
                                - px(ends_for(sb.radius.get().0)))
                                / travel)
                                .clamp(0.0, 1.0);
                            list.set_offset(point(list.offset().x, -list.max_offset().y * f));
                        }
                        sb.grab.set(Some((dy, content, h)));
                        cx.stop_propagation();
                        redraw(view, window, cx);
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
                                let f = ((ev.position.y
                                    - dy
                                    - area.top()
                                    - px(ends_for(sb.radius.get().0)))
                                    / travel)
                                    .clamp(0.0, 1.0);
                                list.set_offset(point(list.offset().x, -list.max_offset().y * f));
                                redraw(view, window, cx);
                            }
                            Some(_) => {
                                sb.grab.set(None);
                                redraw(view, window, cx);
                            }
                            None if area.contains(&ev.position) != sb.over.get() => {
                                redraw(view, window, cx);
                            }
                            None if (ev.position.x >= area.right() - px(BAR)
                                && ev.position.x <= area.right()
                                && ev.position.y >= top
                                && ev.position.y <= top + h)
                                != sb.on_thumb.get() =>
                            {
                                redraw(view, window, cx);
                            }
                            None => {}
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
                            redraw(view, window, cx);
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

thread_local! {
    static BARS: std::cell::RefCell<std::collections::HashMap<&'static str, Rc<ScrollBar>>> = Default::default();
}

pub fn bar(key: &'static str, handle: &ScrollHandle, r: f32) -> impl IntoElement + use<> {
    let b = BARS.with(|m| m.borrow_mut().entry(key).or_default().clone());
    b.radius.set((r, r));
    b.render(handle)
}
