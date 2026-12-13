//! Modal scrim and occluded surface helpers ported from `refs/quiet-md/src/design/dialog.rs`.
//!
//! Guarantees pointer hits, hover events, and scroll wheel events NEVER leak through a modal,
//! popover, or sidebar to the editor canvas beneath it.

use gpui::*;

pub type DialogFocus = super::focus::Scope;

/// Full-window occluded scrim that blocks hover, pointer, and scroll events from reaching the page.
pub fn scrim() -> Div {
    div()
        .absolute()
        .inset_0()
        .occlude()
        .on_scroll(|_, _, cx| cx.stop_propagation())
}

/// Wraps any floating surface (sidebar, popover, modal card) so clicks and wheel scroll never leak.
pub fn surface(el: Div) -> Div {
    el.occlude()
        .on_mouse_down(MouseButton::Left, |_, _, cx| cx.stop_propagation())
        .on_mouse_down(MouseButton::Right, |_, _, cx| cx.stop_propagation())
        .on_scroll(|_, _, cx| cx.stop_propagation())
}
