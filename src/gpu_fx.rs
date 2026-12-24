//! Effects drawn by our Metal shaders, with plain-quad stand-ins elsewhere.
//!
//! GPUI's wgpu renderer skips the Metal-only primitives, so without a stand-in an open
//! sidebar would have no background at all.

use gpui::{
    Bounds, Corners, Hsla, Pixels, Window, fill, linear_color_stop, linear_gradient, point, px,
    size,
};

use crate::platform::MACOS;

/// A blurred, tinted backdrop; an opaque panel where blur is unavailable.
pub(crate) fn backdrop(
    w: &mut Window,
    bounds: Bounds<Pixels>,
    blur: Pixels,
    saturation: f32,
    tint: Hsla,
) {
    if MACOS {
        w.paint_backdrop_blur(bounds, Corners::default(), blur, saturation, tint);
    } else {
        w.paint_quad(fill(bounds, tint.alpha(1.0)));
    }
}

/// Solid and end distances of the fade at the top and bottom edges.
#[derive(Clone, Copy, Debug, PartialEq)]
pub(crate) struct FadeBands {
    pub top: (f32, f32),
    pub bottom: (f32, f32),
}

/// Dissolves content into `color` at the top and bottom edges of `bounds`.
pub(crate) fn vertical_fade(w: &mut Window, bounds: Bounds<Pixels>, color: Hsla, bands: FadeBands) {
    let FadeBands { top, bottom } = bands;
    if MACOS {
        let (ts, te, bs, be) = (px(top.0), px(top.1), px(bottom.0), px(bottom.1));
        w.paint_vertical_fade(bounds, color, ts, te, bs, be);
        return;
    }
    for (rect, angle, solid) in fade_quads(bounds, bands).into_iter().flatten() {
        w.paint_quad(fill(
            rect,
            linear_gradient(
                angle,
                linear_color_stop(color, solid),
                linear_color_stop(color.opacity(0.0), 1.0),
            ),
        ));
    }
}

/// `(quad, CSS gradient angle, solid share)` for each edge that fades.
fn fade_quads(bounds: Bounds<Pixels>, bands: FadeBands) -> [Option<(Bounds<Pixels>, f32, f32)>; 2] {
    let quad = |(solid, end): (f32, f32), at_top: bool| {
        let height = end.min(f32::from(bounds.size.height));
        if height <= 0.0 {
            return None;
        }
        let y = if at_top {
            bounds.top()
        } else {
            bounds.bottom() - px(height)
        };
        let rect = Bounds::new(point(bounds.left(), y), size(bounds.size.width, px(height)));
        let angle = if at_top { 180.0 } else { 0.0 };
        Some((rect, angle, (solid / height).clamp(0.0, 1.0)))
    };
    [quad(bands.top, true), quad(bands.bottom, false)]
}

/// A soft horizontal beam, standing in for the Lens scan shader.
pub(crate) fn soft_beam(w: &mut Window, bounds: Bounds<Pixels>, color: Hsla) {
    let half = size(bounds.size.width, bounds.size.height * 0.5);
    let middle = bounds.top() + half.height;
    for (top, angle) in [(bounds.top(), 0.0), (middle, 180.0)] {
        w.paint_quad(fill(
            Bounds::new(point(bounds.left(), top), half),
            linear_gradient(
                angle,
                linear_color_stop(color.opacity(0.35), 0.0),
                linear_color_stop(color.opacity(0.0), 1.0),
            ),
        ));
    }
    w.paint_quad(fill(
        Bounds::new(
            point(bounds.left(), middle - px(0.5)),
            size(bounds.size.width, px(1.0)),
        ),
        color,
    ));
}

#[cfg(test)]
mod tests {
    use super::*;
    // `gpui` exports a `test` attribute; keep the built-in one.
    use core::prelude::v1::test;

    #[test]
    fn fade_quads_hug_each_edge_and_skip_empty_bands() {
        let view = Bounds::new(point(px(10.0), px(20.0)), size(px(300.0), px(100.0)));
        let [top, bottom] = fade_quads(
            view,
            FadeBands {
                top: (0.0, 0.0),
                bottom: (3.0, 30.0),
            },
        );
        assert!(top.is_none());
        let (rect, angle, solid) = bottom.unwrap();
        assert_eq!(rect.bottom(), view.bottom());
        assert_eq!(rect.size, size(px(300.0), px(30.0)));
        assert_eq!(angle, 0.0);
        assert!((solid - 0.1).abs() < 1e-6);
    }

    #[test]
    fn fade_quads_never_leave_a_short_view() {
        let view = Bounds::new(point(px(0.0), px(0.0)), size(px(50.0), px(8.0)));
        let bands = FadeBands {
            top: (2.0, 40.0),
            bottom: (2.0, 40.0),
        };
        for (rect, ..) in fade_quads(view, bands).into_iter().flatten() {
            assert_eq!(rect, view);
        }
    }
}
