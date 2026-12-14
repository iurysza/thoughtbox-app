//! Pure GPUI vector painters for the minimalist studio main-window chrome icons.
//!
//! Geometry and stroke weights match `/tmp/theme-transition-studio/index.html` (L1196–1413)
//! with subpixel-aligned Retina (2x) coordinates inside each button's fixed hitbox.

use gpui::{
    Bounds, Hsla, LineCap, LineJoin, PathBuilder, PathStyle, Pixels, Point, StrokeOptions, Window,
    point, px,
};

const KAPPA: f32 = 0.552_284_8;

const SHORTCUTS_STROKE: f32 = 1.35;
const SHARE_STROKE: f32 = 1.45;
const STUDIO_ICON_STROKE: f32 = 1.4;
const LENS_APERTURE_STROKE: f32 = 1.35;
const LINKEDIN_STROKE: f32 = 1.72;

/// Pure geometry description of the restored Retina-refined Alternates icon (`○ ● ○` over baseline).
#[derive(Clone, Copy, Debug, PartialEq)]
pub(crate) struct AlternatesIconGeometry {
    pub stroke_width: f32,
    pub left_ring: (f32, f32, f32),
    pub right_ring: (f32, f32, f32),
    pub center: (f32, f32, f32),
    pub center_filled: bool,
    pub baseline_x: (f32, f32),
    pub baseline_y: f32,
}

impl AlternatesIconGeometry {
    /// Retina-refined `1.4px` stroke geometry matching Share, Review, and Overflow.
    /// Solid center dot when Alternates marks are ON; hollow center ring when OFF.
    pub(crate) const fn for_state(active: bool) -> Self {
        Self {
            stroke_width: STUDIO_ICON_STROKE,
            left_ring: (-8.0, -3.8, 2.45),
            right_ring: (8.0, -3.8, 2.45),
            center: (0.0, -3.8, if active { 3.1 } else { 2.65 }),
            center_filled: active,
            baseline_x: (-10.8, 10.8),
            baseline_y: 6.8,
        }
    }
}

#[derive(Clone, Copy)]
struct ViewBox {
    origin: Point<Pixels>,
    min_x: f32,
    min_y: f32,
    scale_x: f32,
    scale_y: f32,
}

impl ViewBox {
    fn new(bounds: Bounds<Pixels>, min_x: f32, min_y: f32, w: f32, h: f32) -> Self {
        // Snap origin to half-point boundaries (exact integer physical pixels on 2x Retina).
        let ox = (f32::from(bounds.origin.x) * 2.0).round() * 0.5;
        let oy = (f32::from(bounds.origin.y) * 2.0).round() * 0.5;
        Self {
            origin: point(px(ox), px(oy)),
            min_x,
            min_y,
            scale_x: f32::from(bounds.size.width) / w,
            scale_y: f32::from(bounds.size.height) / h,
        }
    }

    fn pt(self, x: f32, y: f32) -> Point<Pixels> {
        point(
            self.origin.x + px((x - self.min_x) * self.scale_x),
            self.origin.y + px((y - self.min_y) * self.scale_y),
        )
    }

    fn stroke_width(self, width: f32) -> f32 {
        width * 0.5 * (self.scale_x + self.scale_y)
    }
}

fn round_stroke(width: f32) -> PathBuilder {
    PathBuilder::stroke(px(width)).with_style(PathStyle::Stroke(StrokeOptions {
        line_width: width,
        line_cap: LineCap::Round,
        line_join: LineJoin::Round,
        ..Default::default()
    }))
}

fn paint_builder(pb: PathBuilder, color: Hsla, window: &mut Window) {
    match pb.build() {
        Ok(path) => window.paint_path(path, color),
        Err(err) => eprintln!("thoughtbox: failed to build chrome icon path: {err}"),
    }
}

fn add_rounded_rect(pb: &mut PathBuilder, vb: ViewBox, x: f32, y: f32, w: f32, h: f32, r: f32) {
    let r = r.min(w * 0.5).min(h * 0.5);
    let k = r * KAPPA;

    pb.move_to(vb.pt(x + r, y));
    pb.line_to(vb.pt(x + w - r, y));
    pb.cubic_bezier_to(
        vb.pt(x + w, y + r),
        vb.pt(x + w - r + k, y),
        vb.pt(x + w, y + r - k),
    );
    pb.line_to(vb.pt(x + w, y + h - r));
    pb.cubic_bezier_to(
        vb.pt(x + w - r, y + h),
        vb.pt(x + w, y + h - r + k),
        vb.pt(x + w - r + k, y + h),
    );
    pb.line_to(vb.pt(x + r, y + h));
    pb.cubic_bezier_to(
        vb.pt(x, y + h - r),
        vb.pt(x + r - k, y + h),
        vb.pt(x, y + h - r + k),
    );
    pb.line_to(vb.pt(x, y + r));
    pb.cubic_bezier_to(vb.pt(x + r, y), vb.pt(x, y + r - k), vb.pt(x + r - k, y));
    pb.close();
}

fn add_right_rounded_strip(
    pb: &mut PathBuilder,
    vb: ViewBox,
    x: f32,
    y: f32,
    w: f32,
    h: f32,
    r: f32,
) {
    let r = r.min(w).min(h * 0.5);
    let k = r * KAPPA;

    pb.move_to(vb.pt(x, y));
    pb.line_to(vb.pt(x + w - r, y));
    pb.cubic_bezier_to(
        vb.pt(x + w, y + r),
        vb.pt(x + w - r + k, y),
        vb.pt(x + w, y + r - k),
    );
    pb.line_to(vb.pt(x + w, y + h - r));
    pb.cubic_bezier_to(
        vb.pt(x + w - r, y + h),
        vb.pt(x + w, y + h - r + k),
        vb.pt(x + w - r + k, y + h),
    );
    pb.line_to(vb.pt(x, y + h));
    pb.close();
}

fn add_circle(pb: &mut PathBuilder, vb: ViewBox, cx: f32, cy: f32, r: f32) {
    let k = r * KAPPA;
    pb.move_to(vb.pt(cx + r, cy));
    pb.cubic_bezier_to(
        vb.pt(cx, cy + r),
        vb.pt(cx + r, cy + k),
        vb.pt(cx + k, cy + r),
    );
    pb.cubic_bezier_to(
        vb.pt(cx - r, cy),
        vb.pt(cx - k, cy + r),
        vb.pt(cx - r, cy + k),
    );
    pb.cubic_bezier_to(
        vb.pt(cx, cy - r),
        vb.pt(cx - r, cy - k),
        vb.pt(cx - k, cy - r),
    );
    pb.cubic_bezier_to(
        vb.pt(cx + r, cy),
        vb.pt(cx + k, cy - r),
        vb.pt(cx + r, cy - k),
    );
    pb.close();
}

/// Top-right Shortcuts icon: crisp rounded `18x13` keyboard frame (`r=3.2`, `1.35px` stroke),
/// 3 clean key dots + spacebar.
pub(crate) fn paint_shortcuts_icon(bounds: Bounds<Pixels>, color: Hsla, window: &mut Window) {
    let vb = ViewBox::new(bounds, -13.0, -9.0, 26.0, 18.0);
    let mut frame = round_stroke(vb.stroke_width(SHORTCUTS_STROKE));
    add_rounded_rect(&mut frame, vb, -9.0, -6.5, 18.0, 13.0, 3.2);
    paint_builder(frame, color, window);

    let mut keys = PathBuilder::fill();
    for k in 0..3 {
        let kx = -9.0 + 3.6 + (k as f32) * 4.2;
        add_rounded_rect(&mut keys, vb, kx, -2.5, 2.4, 2.0, 0.55);
    }
    add_rounded_rect(&mut keys, vb, -4.0, 2.0, 8.0, 1.8, 0.6);
    paint_builder(keys, color, window);
}

/// Bottom-left Share icon: minimal `1.45px`-stroke open upload tray + crisp up arrow.
pub(crate) fn paint_share_icon(bounds: Bounds<Pixels>, color: Hsla, window: &mut Window) {
    let vb = ViewBox::new(bounds, -10.0, -10.0, 20.0, 20.0);
    let mut pb = round_stroke(vb.stroke_width(SHARE_STROKE));

    // Up arrow stem + chevron
    pb.move_to(vb.pt(0.0, 2.0));
    pb.line_to(vb.pt(0.0, -6.0));
    pb.move_to(vb.pt(-3.5, -2.5));
    pb.line_to(vb.pt(0.0, -6.0));
    pb.line_to(vb.pt(3.5, -2.5));

    // Open U-shaped upload tray with subtle rounded bottom corners
    let r = 1.2;
    let k = r * KAPPA;
    pb.move_to(vb.pt(-5.5, 0.0));
    pb.line_to(vb.pt(-5.5, 6.0 - r));
    pb.cubic_bezier_to(
        vb.pt(-5.5 + r, 6.0),
        vb.pt(-5.5, 6.0 - r + k),
        vb.pt(-5.5 + r - k, 6.0),
    );
    pb.line_to(vb.pt(5.5 - r, 6.0));
    pb.cubic_bezier_to(
        vb.pt(5.5, 6.0 - r),
        vb.pt(5.5 - r + k, 6.0),
        vb.pt(5.5, 6.0 - r + k),
    );
    pb.line_to(vb.pt(5.5, 0.0));

    paint_builder(pb, color, window);
}

/// Bottom-center Lens aperture glyph: `1.35px` outer ring + crisp center pupil dot.
pub(crate) fn paint_lens_aperture_icon(bounds: Bounds<Pixels>, color: Hsla, window: &mut Window) {
    let vb = ViewBox::new(bounds, 0.0, 0.0, 14.0, 14.0);
    let mut ring = round_stroke(vb.stroke_width(LENS_APERTURE_STROKE));
    add_circle(&mut ring, vb, 7.0, 7.0, 5.0);
    paint_builder(ring, color, window);

    let mut pupil = PathBuilder::fill();
    add_circle(&mut pupil, vb, 7.0, 7.0, 1.7);
    paint_builder(pupil, color, window);
}

/// Bottom-center Alternatives / Marks toggle icon: Retina-refined three-circle Alternates switcher
/// (`○ ● ○` over a baseline at `1.4px` stroke weight — solid center dot when ON, hollow ring when OFF).
pub(crate) fn paint_alternates_icon(
    bounds: Bounds<Pixels>,
    color: Hsla,
    active: bool,
    window: &mut Window,
) {
    let geom = AlternatesIconGeometry::for_state(active);
    let vb = ViewBox::new(bounds, -13.0, -9.0, 26.0, 18.0);
    let mut strokes = round_stroke(vb.stroke_width(geom.stroke_width));
    add_circle(
        &mut strokes,
        vb,
        geom.left_ring.0,
        geom.left_ring.1,
        geom.left_ring.2,
    );
    add_circle(
        &mut strokes,
        vb,
        geom.right_ring.0,
        geom.right_ring.1,
        geom.right_ring.2,
    );
    if !geom.center_filled {
        add_circle(
            &mut strokes,
            vb,
            geom.center.0,
            geom.center.1,
            geom.center.2,
        );
    }
    strokes.move_to(vb.pt(geom.baseline_x.0, geom.baseline_y));
    strokes.line_to(vb.pt(geom.baseline_x.1, geom.baseline_y));
    paint_builder(strokes, color, window);

    if geom.center_filled {
        let mut dot = PathBuilder::fill();
        add_circle(&mut dot, vb, geom.center.0, geom.center.1, geom.center.2);
        paint_builder(dot, color, window);
    }
}

/// Bottom-right Review icon: `14x14` rounded square (`r=3.5`) with a crisp vector checkmark inside.
pub(crate) fn paint_review_icon(bounds: Bounds<Pixels>, color: Hsla, window: &mut Window) {
    let vb = ViewBox::new(bounds, -13.0, -9.0, 26.0, 18.0);
    let mut pb = round_stroke(vb.stroke_width(STUDIO_ICON_STROKE));
    add_rounded_rect(&mut pb, vb, -7.0, -7.0, 14.0, 14.0, 3.5);
    pb.move_to(vb.pt(-3.5, 0.0));
    pb.line_to(vb.pt(-1.0, 2.5));
    pb.line_to(vb.pt(3.5, -2.5));
    paint_builder(pb, color, window);
}

/// Bottom-right Overflow icon: `14x14` rounded square (`r=3.5`) with a clean right-sidebar split
/// line inside, plus an optional tinted right-pane fill when the Overflow drawer is open.
pub(crate) fn paint_overflow_icon(
    bounds: Bounds<Pixels>,
    color: Hsla,
    active_pane_fill: Option<Hsla>,
    window: &mut Window,
) {
    let vb = ViewBox::new(bounds, -13.0, -9.0, 26.0, 18.0);
    if let Some(fill_color) = active_pane_fill {
        let mut pane = PathBuilder::fill();
        add_right_rounded_strip(&mut pane, vb, 2.0, -7.0, 5.0, 14.0, 3.5);
        paint_builder(pane, fill_color, window);
    }

    let mut pb = round_stroke(vb.stroke_width(STUDIO_ICON_STROKE));
    add_rounded_rect(&mut pb, vb, -7.0, -7.0, 14.0, 14.0, 3.5);
    pb.move_to(vb.pt(2.0, -7.0));
    pb.line_to(vb.pt(2.0, 7.0));
    paint_builder(pb, color, window);
}

/// Runaway LinkedIn gag toolbar icon (`web/index.html:130-136`).
pub(crate) fn paint_linkedin_icon(bounds: Bounds<Pixels>, color: Hsla, window: &mut Window) {
    let vb = ViewBox::new(bounds, -10.0, -10.0, 20.0, 20.0);
    let mut pb = round_stroke(vb.stroke_width(LINKEDIN_STROKE));
    add_rounded_rect(&mut pb, vb, -7.59, -7.59, 15.18, 15.18, 2.65);
    pb.move_to(vb.pt(-3.58, -1.07));
    pb.line_to(vb.pt(-3.58, 3.65));
    pb.move_to(vb.pt(-0.24, -1.07));
    pb.line_to(vb.pt(-0.24, 3.65));
    let r = 2.13;
    let k = r * KAPPA;
    pb.move_to(vb.pt(-0.24, 1.06));
    pb.cubic_bezier_to(
        vb.pt(1.89, 1.06 - r),
        vb.pt(-0.24, 1.06 - k),
        vb.pt(1.89 - k, 1.06 - r),
    );
    pb.cubic_bezier_to(
        vb.pt(4.02, 1.06),
        vb.pt(1.89 + k, 1.06 - r),
        vb.pt(4.02, 1.06 - k),
    );
    pb.line_to(vb.pt(4.02, 3.65));
    paint_builder(pb, color, window);

    let mut dot = PathBuilder::fill();
    add_circle(&mut dot, vb, -3.57, -3.72, 0.8);
    paint_builder(dot, color, window);
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn alternates_icon_geometry_uses_retina_1_4px_stroke_and_solid_vs_hollow_center() {
        let on = AlternatesIconGeometry::for_state(true);
        let off = AlternatesIconGeometry::for_state(false);

        assert_eq!(on.stroke_width, 1.4);
        assert_eq!(off.stroke_width, 1.4);

        // Restored three-circle-above-baseline silhouette (`○ ● ○` over baseline).
        assert_eq!(on.left_ring, (-8.0, -3.8, 2.45));
        assert_eq!(on.right_ring, (8.0, -3.8, 2.45));
        assert_eq!(on.baseline_x, (-10.8, 10.8));
        assert_eq!(on.baseline_y, 6.8);

        assert_eq!(off.left_ring, on.left_ring);
        assert_eq!(off.right_ring, on.right_ring);
        assert_eq!(off.baseline_x, on.baseline_x);
        assert_eq!(off.baseline_y, on.baseline_y);

        // ON has a solid center dot; OFF has a hollow center ring.
        assert!(on.center_filled);
        assert_eq!(on.center, (0.0, -3.8, 3.1));
        assert!(!off.center_filled);
        assert_eq!(off.center, (0.0, -3.8, 2.65));
    }
}
