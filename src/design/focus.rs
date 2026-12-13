//! Keyboard focus, focus scopes, and focus trapping ported from `refs/quiet-md/src/design/focus.rs`.
//!
//! Focus traps restrict Tab traversal to an interactive surface.

use std::cell::Cell;

use gpui::*;

thread_local! {
    static VISIBLE: Cell<bool> = const { Cell::new(false) };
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
