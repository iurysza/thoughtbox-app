//! Title bar and resize edges for Wayland compositors that draw none (GNOME).
//!
//! Elsewhere the system decorates the window and this adds nothing.

use gpui::{prelude::*, *};

use crate::chrome::TITLEBAR_HEIGHT;
use crate::menubar::CloseWindow;

const EDGE: f32 = 5.0;
const CORNER: f32 = 12.0;

/// Titlebar options for a document window. macOS shows no title; Linux task switchers need one.
pub(crate) fn titlebar() -> TitlebarOptions {
    TitlebarOptions {
        title: (!crate::platform::MACOS).then(|| "Thoughtbox".into()),
        appears_transparent: true,
        ..Default::default()
    }
}

pub(crate) fn client_frame(color: Hsla, w: &Window) -> Option<AnyElement> {
    let Decorations::Client { tiling } = w.window_decorations() else {
        return None;
    };
    let controls = w.window_controls();
    let button = |id: &'static str, glyph: &'static str| {
        div()
            .id(id)
            .size(px(22.0))
            .flex()
            .items_center()
            .justify_center()
            .rounded_full()
            .text_size(px(13.0))
            .text_color(color.opacity(0.7))
            .hover(move |s| s.bg(color.opacity(0.12)))
            .on_mouse_down(MouseButton::Left, |_, _, cx| cx.stop_propagation())
            .child(glyph)
    };
    let bar = div()
        .id("client-titlebar")
        .occlude()
        .absolute()
        .top_0()
        .left_0()
        .right_0()
        .h(px(TITLEBAR_HEIGHT))
        .px(px(8.0))
        .flex()
        .items_center()
        .justify_end()
        .gap(px(4.0))
        .on_mouse_down(MouseButton::Left, |e, w, _| {
            if e.click_count == 2 {
                w.zoom_window();
            } else {
                w.start_window_move();
            }
        })
        .on_mouse_down(MouseButton::Right, |e, w, _| w.show_window_menu(e.position))
        .when(controls.minimize, |d| {
            d.child(button("window-minimize", "\u{2212}").on_click(|_, w, _| w.minimize_window()))
        })
        .when(controls.maximize, |d| {
            d.child(button("window-maximize", "\u{25a1}").on_click(|_, w, _| w.zoom_window()))
        })
        .child(
            button("window-close", "\u{00d7}")
                // The action, not `remove_window`, so pending edits are saved first.
                .on_click(|_, w, cx| w.dispatch_action(Box::new(CloseWindow), cx)),
        );
    let edges = resize_edges(tiling).into_iter().map(|(edge, cursor)| {
        let d = div().occlude().absolute().cursor(cursor);
        let long = px(CORNER);
        let thin = px(EDGE);
        let d = match edge {
            ResizeEdge::Top => d.top_0().left(long).right(long).h(thin),
            ResizeEdge::Bottom => d.bottom_0().left(long).right(long).h(thin),
            ResizeEdge::Left => d.left_0().top(long).bottom(long).w(thin),
            ResizeEdge::Right => d.right_0().top(long).bottom(long).w(thin),
            ResizeEdge::TopLeft => d.top_0().left_0().size(thin),
            ResizeEdge::TopRight => d.top_0().right_0().size(thin),
            ResizeEdge::BottomLeft => d.bottom_0().left_0().size(long),
            ResizeEdge::BottomRight => d.bottom_0().right_0().size(long),
        };
        d.on_mouse_down(MouseButton::Left, move |_, w, cx| {
            cx.stop_propagation();
            w.start_window_resize(edge);
        })
    });
    Some(
        div()
            .absolute()
            .inset_0()
            .child(bar)
            .children(edges)
            .into_any_element(),
    )
}

/// The edges a pointer may drag: none along a tiled or maximized side.
fn resize_edges(tiling: Tiling) -> Vec<(ResizeEdge, CursorStyle)> {
    use CursorStyle as C;
    use ResizeEdge as E;
    let (t, b, l, r) = (!tiling.top, !tiling.bottom, !tiling.left, !tiling.right);
    [
        (t, E::Top, C::ResizeUpDown),
        (b, E::Bottom, C::ResizeUpDown),
        (l, E::Left, C::ResizeLeftRight),
        (r, E::Right, C::ResizeLeftRight),
        (t && l, E::TopLeft, C::ResizeUpLeftDownRight),
        (b && r, E::BottomRight, C::ResizeUpLeftDownRight),
        (t && r, E::TopRight, C::ResizeUpRightDownLeft),
        (b && l, E::BottomLeft, C::ResizeUpRightDownLeft),
    ]
    .into_iter()
    .filter_map(|(free, edge, cursor)| free.then_some((edge, cursor)))
    .collect()
}

#[cfg(test)]
mod tests {
    use super::*;
    // `gpui` exports a `test` attribute; keep the built-in one.
    use core::prelude::v1::test;

    #[test]
    fn tiled_sides_cannot_be_dragged() {
        assert_eq!(resize_edges(Tiling::default()).len(), 8);
        assert!(resize_edges(Tiling::tiled()).is_empty());
        let left_half = Tiling {
            right: false,
            ..Tiling::tiled()
        };
        assert_eq!(resize_edges(left_half).len(), 1);
    }
}
