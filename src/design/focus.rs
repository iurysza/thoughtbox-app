//! Keyboard focus, focus scopes, and focus trapping ported from `refs/quiet-md/src/design/focus.rs`.
//!
//! A dialog, popover, or sidebar layer holds focus via [`Scope`] (`sync`ed each frame):
//! opening saves the previous focus and focuses the layer (or an `autofocus` control inside);
//! closing restores focus cleanly back to whoever held it before.

use std::cell::{Cell, RefCell};

use gpui::*;

thread_local! {
    static VISIBLE: Cell<bool> = const { Cell::new(false) };
    static AUTOFOCUS: RefCell<Vec<WeakFocusHandle>> = const { RefCell::new(Vec::new()) };
    static EAT_UP: Cell<bool> = const { Cell::new(false) };
}

fn set_visible(on: bool, window: &mut Window) {
    if VISIBLE.with(|v| v.replace(on)) != on {
        window.refresh();
    }
}

/// Window root wrapper: tracks keyboard vs pointer focus modality and handles global Tab cycling.
pub fn root<E: InteractiveElement>(e: E) -> E {
    e.capture_key_down(|_, window, _| {
        EAT_UP.with(|x| x.set(false));
        set_visible(true, window);
    })
    .capture_key_up(|ev, window, _| {
        if EAT_UP.with(|x| x.replace(false))
            && matches!(ev.keystroke.key.as_str(), "enter" | "space")
        {
            window.prevent_default();
        }
    })
    .capture_any_mouse_down(|_, window, _| set_visible(false, window))
    .on_key_down(|ev, window, cx| {
        if ev.keystroke.key != "tab"
            || ev.keystroke.modifiers.platform
            || ev.keystroke.modifiers.control
            || ev.keystroke.modifiers.alt
        {
            return;
        }
        step(!ev.keystroke.modifiers.shift, None, window, cx);
        cx.stop_propagation();
    })
}

pub fn pick<T: PartialEq>(stops: &[T], at: Option<&T>, forward: bool) -> Option<usize> {
    let n = stops.len();
    if n == 0 {
        return None;
    }
    Some(match at.and_then(|a| stops.iter().position(|s| s == a)) {
        Some(i) if forward => (i + 1) % n,
        Some(i) => (i + n - 1) % n,
        None if forward => 0,
        None => n - 1,
    })
}

pub fn stops(scope: Option<&FocusHandle>, window: &mut Window) -> Vec<FocusHandle> {
    let all = window.tab_stops();
    match scope {
        Some(s) => all
            .into_iter()
            .filter(|h| h != s && s.contains(h, window))
            .collect(),
        None => all,
    }
}

pub fn step(forward: bool, scope: Option<&FocusHandle>, window: &mut Window, cx: &mut App) -> bool {
    let stops = stops(scope, window);
    let at = window.focused(cx);
    let Some(i) = pick(&stops, at.as_ref(), forward) else {
        return false;
    };
    window.focus(&stops[i], cx);
    set_visible(true, window);
    true
}

/// Marks `handle` as the preferred initial focus target when its enclosing [`Scope`] opens.
pub fn autofocus(handle: &FocusHandle) {
    AUTOFOCUS.with(|a| {
        let mut a = a.borrow_mut();
        a.retain(|h| h.upgrade().is_some());
        if a.len() > 64 {
            a.clear();
        }
        a.push(handle.downgrade());
    });
}

/// Clears any pending autofocus registrations before laying out a new frame.
pub fn clear_autofocus() {
    AUTOFOCUS.with(|a| a.borrow_mut().clear());
}

fn enter(scope: &FocusHandle, first: bool, window: &mut Window, cx: &mut App) {
    let marked = AUTOFOCUS.with(|a| {
        a.borrow()
            .iter()
            .filter_map(WeakFocusHandle::upgrade)
            .find(|h| h.is_rendered(window) && scope.contains(h, window))
    });
    let target = marked.or_else(|| {
        if first {
            stops(Some(scope), window).into_iter().next()
        } else {
            None
        }
    });
    if let Some(t) = target {
        window.focus(&t, cx);
    }
}

/// A focus-trapped layer (dialog, popover, menu) that takes focus on open and restores it on close.
pub struct Scope {
    pub handle: FocusHandle,
    prev: Option<FocusHandle>,
    active_tag: Option<&'static str>,
    first: bool,
}

impl Scope {
    pub fn new(cx: &mut App) -> Self {
        Self {
            handle: cx.focus_handle(),
            prev: None,
            active_tag: None,
            first: true,
        }
    }

    /// Synchronizes focus with the active overlay tag (`None` when closed, `Some(kind)` when open).
    ///
    /// Owns initial focus entry (via [`autofocus`] or the scope handle), preserves the original
    /// pre-overlay focus across overlay switches, and restores it cleanly when closed.
    pub fn sync_tag(&mut self, tag: Option<&'static str>, window: &mut Window, cx: &mut App) {
        if tag == self.active_tag {
            return;
        }
        let was_open = self.active_tag.is_some();
        self.active_tag = tag;
        if tag.is_some() {
            if !was_open {
                let current = window.focused(cx);
                if !self.handle.contains_focused(window, cx) {
                    self.prev = current.filter(|f| *f != self.handle);
                }
            }
            let marked = AUTOFOCUS.with(|a| {
                a.borrow()
                    .iter()
                    .rev()
                    .filter_map(WeakFocusHandle::upgrade)
                    .next()
            });
            if let Some(target) = marked {
                window.focus(&target, cx);
            } else {
                window.focus(&self.handle, cx);
            }
            let (scope, first) = (self.handle.clone(), self.first);
            window.on_next_frame(move |window, cx| {
                if scope.contains_focused(window, cx) && window.focused(cx).as_ref() == Some(&scope)
                {
                    enter(&scope, first, window, cx);
                }
            });
        } else if let Some(p) = self.prev.take() {
            window.focus(&p, cx);
        }
    }
}

/// Container that tracks `scope` and keeps Tab / Shift+Tab trapped inside it.
pub fn trap<E: InteractiveElement>(e: E, scope: &FocusHandle) -> E {
    let s = scope.clone();
    e.track_focus(scope).on_key_down(move |ev, window, cx| {
        if ev.keystroke.key != "tab"
            || ev.keystroke.modifiers.platform
            || ev.keystroke.modifiers.control
            || ev.keystroke.modifiers.alt
        {
            return;
        }
        step(!ev.keystroke.modifiers.shift, Some(&s), window, cx);
        cx.stop_propagation();
    })
}

#[cfg(test)]
mod tests {
    use super::pick;

    #[test]
    fn tab_wraps_round() {
        let s = ["a", "b", "c"];
        assert_eq!(pick(&s, Some(&"a"), true), Some(1));
        assert_eq!(pick(&s, Some(&"c"), true), Some(0));
        assert_eq!(pick(&s, Some(&"a"), false), Some(2));
        assert_eq!(pick(&s, Some(&"b"), false), Some(0));
    }

    #[test]
    fn from_outside_picks_first_or_last() {
        let s = ["a", "b", "c"];
        assert_eq!(pick(&s, None, true), Some(0));
        assert_eq!(pick(&s, Some(&"z"), true), Some(0));
        assert_eq!(pick(&s, Some(&"z"), false), Some(2));
        assert_eq!(pick::<&str>(&[], None, true), None);
    }
}
