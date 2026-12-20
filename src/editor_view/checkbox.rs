//! Crisp vector checkbox geometry, painting, hover feedback, and click-to-toggle for
//! native GFM task-list items (`LineKind::Task(bool)`).

use std::cell::RefCell;
use std::rc::Rc;

use gpui::{
    BorderStyle, Bounds, Context, Corners, Edges, Hitbox, HitboxBehavior, Hsla, LineCap, LineJoin,
    MouseDownEvent, PathBuilder, PathStyle, Pixels, Point, StrokeOptions, Window, fill, point, px,
    quad, size,
};

use super::metrics;
use super::text::TextLayout;
use super::view::{EditorView, EditorViewEvent};
use crate::chrome::{ThemePalette, hsla_hex_alpha};

/// Per-block visual input passed into `RichTextElement` for `LineKind::Task(bool)`.
#[derive(Clone, Debug)]
pub struct TaskCheckbox {
    pub checked: bool,
    pub hovered: bool,
    pub indent: f32,
    pub border_color: Hsla,
    pub hover_border_color: Hsla,
    pub checked_fill: Hsla,
    pub check_color: Hsla,
}

impl TaskCheckbox {
    pub fn from_palette(checked: bool, hovered: bool, indent: f32, palette: &ThemePalette) -> Self {
        Self {
            checked,
            hovered,
            indent,
            border_color: hsla_hex_alpha(palette.text, metrics::TASK_UNCHECKED_BORDER_ALPHA),
            hover_border_color: palette.accent_hsla(),
            checked_fill: palette.accent_hsla(),
            check_color: palette.bg_hsla(),
        }
    }
}

/// Window-space geometry captured during `RichTextElement::prepaint` for checkbox hit-testing.
#[derive(Clone, Copy, Debug)]
pub struct PaintedCheckbox {
    pub block: usize,
    #[cfg(feature = "test-support")]
    pub box_bounds: Bounds<Pixels>,
    pub hit_bounds: Bounds<Pixels>,
}

/// Computes `(box_bounds, hit_bounds)` in window coordinates for a task item's left-gutter checkbox.
pub(super) fn checkbox_geometry(
    bounds: Bounds<Pixels>,
    layout: &TextLayout,
    indent: f32,
) -> (Bounds<Pixels>, Bounds<Pixels>) {
    let side = (layout.font_size * 0.72).clamp(13.0, 18.0).round();
    let cx = f32::from(bounds.left()) - indent * 0.56;
    let (top, baseline, _) = layout.row_metrics_for_y(bounds.top());
    let cap_h = (layout.font_size * 0.68).min((baseline - top) * 0.9);
    let cy = baseline - cap_h * 0.5;
    let box_x = (cx - side * 0.5).round();
    let box_y = (cy - side * 0.5).round();
    let box_bounds = Bounds::new(point(px(box_x), px(box_y)), size(px(side), px(side)));

    let pad = 4.0_f32;
    let hit_left = box_x - pad;
    let hit_top = box_y - pad;
    let hit_right = (box_x + side + pad).min(f32::from(bounds.left()) - 2.0);
    let hit_bottom = box_y + side + pad;
    let hit_bounds = Bounds::new(
        point(px(hit_left), px(hit_top)),
        size(
            px((hit_right - hit_left).max(side)),
            px(hit_bottom - hit_top),
        ),
    );
    (box_bounds, hit_bounds)
}

/// Registers the pointer hitbox and records painted checkbox bounds during `RichTextElement::prepaint`.
pub(super) fn prepaint_checkbox(
    block: usize,
    bounds: Bounds<Pixels>,
    layout: &TextLayout,
    task: Option<&TaskCheckbox>,
    out: Option<&Rc<RefCell<Vec<PaintedCheckbox>>>>,
    pointer_hitboxes: &mut Vec<Hitbox>,
    window: &mut Window,
) {
    let Some(cb) = task else {
        return;
    };
    let (_box_bounds, hit_bounds) = checkbox_geometry(bounds, layout, cb.indent);
    pointer_hitboxes.push(window.insert_hitbox(hit_bounds, HitboxBehavior::Normal));
    if let Some(sink) = out {
        sink.borrow_mut().push(PaintedCheckbox {
            block,
            #[cfg(feature = "test-support")]
            box_bounds: _box_bounds,
            hit_bounds,
        });
    }
}

/// Paints the vector rounded-square checkbox (and Retina checkmark when checked).
pub(super) fn paint_checkbox(
    window: &mut Window,
    bounds: Bounds<Pixels>,
    layout: &TextLayout,
    cb: &TaskCheckbox,
) {
    let (box_bounds, _) = checkbox_geometry(bounds, layout, cb.indent);
    let side = f32::from(box_bounds.size.width);
    let radius = px((side * 0.24).clamp(3.2, 4.2));
    if cb.checked {
        window.paint_quad(fill(box_bounds, cb.checked_fill).corner_radii(Corners::all(radius)));
        let x = f32::from(box_bounds.origin.x);
        let y = f32::from(box_bounds.origin.y);
        let stroke_w = (side * 0.125).clamp(1.65, 2.1);
        let mut pb =
            PathBuilder::stroke(px(stroke_w)).with_style(PathStyle::Stroke(StrokeOptions {
                line_width: stroke_w,
                line_cap: LineCap::Round,
                line_join: LineJoin::Round,
                ..Default::default()
            }));
        pb.move_to(point(px(x + side * 0.26), px(y + side * 0.52)));
        pb.line_to(point(px(x + side * 0.43), px(y + side * 0.69)));
        pb.line_to(point(px(x + side * 0.74), px(y + side * 0.34)));
        match pb.build() {
            Ok(path) => window.paint_path(path, cb.check_color),
            Err(err) => eprintln!("thoughtbox: failed to build checkbox path: {err}"),
        }
    } else {
        let border = if cb.hovered {
            cb.hover_border_color
        } else {
            cb.border_color
        };
        window.paint_quad(quad(
            box_bounds,
            Corners::all(radius),
            Hsla::transparent_black(),
            Edges::all(px(1.5)),
            border,
            BorderStyle::default(),
        ));
    }
}

impl EditorView {
    /// Returns the block index of a painted checkbox containing `p`, respecting scroll-fade bands.
    /// Works in both distraction-free (`ui.read == true`) and chrome-visible modes.
    pub fn hit_checkbox_at(&self, p: Point<Pixels>) -> Option<usize> {
        let vb = self.list.viewport_bounds();
        let fade = px(metrics::SCROLL_FADE_SOLID_PX);
        if vb.size.height > fade * 2.0 && (p.y < vb.top() + fade || p.y > vb.bottom() - fade) {
            return None;
        }
        self.checkboxes
            .borrow()
            .iter()
            .find(|cb| cb.hit_bounds.contains(&p))
            .map(|cb| cb.block)
    }

    /// Handles left click on a task checkbox without moving caret/selection or starting a drag.
    pub(super) fn handle_checkbox_mouse_down(
        &mut self,
        e: &MouseDownEvent,
        w: &mut Window,
        cx: &mut Context<Self>,
    ) -> bool {
        if e.modifiers.control || e.modifiers.platform {
            return false;
        }
        let Some(block_idx) = self.hit_checkbox_at(e.position) else {
            return false;
        };
        w.prevent_default();
        cx.stop_propagation();
        if self.doc.toggle_task_checked(block_idx) {
            self.sync_list_len();
            cx.emit(EditorViewEvent::Edited);
            cx.notify();
        }
        true
    }

    pub(super) fn sync_checkbox_hover(&mut self, pos: Point<Pixels>) -> bool {
        let hit = self.hit_checkbox_at(pos);
        if self.hovered_checkbox == hit {
            return false;
        }
        self.hovered_checkbox = hit;
        true
    }

    pub fn clear_hovered_checkbox(&mut self, cx: &mut Context<Self>) -> bool {
        if self.hovered_checkbox.take().is_some() {
            cx.notify();
            true
        } else {
            false
        }
    }

    pub(super) fn clear_pointer_hovers(&mut self, cx: &mut Context<Self>) {
        self.clear_hovered_link(cx);
        self.clear_hovered_review_bar(cx);
        self.clear_hovered_checkbox(cx);
    }

    /// Window-space painted checkbox box bounds for block `block` (headless GPUI E2E tests).
    #[cfg(feature = "test-support")]
    pub fn checkbox_bounds(&self, block: usize) -> Option<Bounds<Pixels>> {
        self.checkboxes
            .borrow()
            .iter()
            .find(|cb| cb.block == block)
            .map(|cb| cb.box_bounds)
    }
}
