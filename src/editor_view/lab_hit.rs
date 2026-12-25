//! Lab passage geometry and hit-testing helpers on [`EditorView`].

use std::ops::Range;

use gpui::{Bounds, Pixels, Point, px};

use super::view::{EditorLabView, EditorView};

impl EditorView {
    pub(crate) fn has_marked_text(&self) -> bool {
        self.marked.is_some()
    }

    /// Window-space bounding rectangles for `range` across all currently laid-out blocks.
    pub(crate) fn range_rects(&self, range: Range<usize>) -> Vec<Bounds<Pixels>> {
        if range.is_empty() {
            return Vec::new();
        }
        let map = self.cache.borrow();
        let mut out = Vec::new();
        // Spans are in document order, so only the blocks `range` touches are visited.
        let first = self.block_spans.partition_point(|s| s.end <= range.start);
        for (bi, span) in self.block_spans.iter().enumerate().skip(first) {
            if span.start >= range.end {
                break;
            }
            let Some(layout) = map.get(&bi) else {
                continue;
            };
            let block_len = span.end - span.start;
            let lo = range.start.saturating_sub(span.start).min(block_len);
            let hi = range.end.saturating_sub(span.start).min(block_len);
            if lo < hi {
                out.extend(layout.rects_for(lo..hi));
            }
        }
        out
    }

    /// Returns `(item_index, item_start_offset)` if window point `pos` lands directly on one
    /// of the active Lab pass items (including its underline).
    pub(crate) fn hit_lab_item_at(&self, pos: Point<Pixels>) -> Option<(usize, usize)> {
        let EditorLabView::Marks { items, .. } = &self.opts.lab else {
            return None;
        };
        for (idx, item) in items.iter().enumerate() {
            for rect in self.range_rects(item.range.clone()) {
                if pos.x >= rect.origin.x - px(2.0)
                    && pos.x <= rect.right() + px(2.0)
                    && pos.y >= rect.origin.y
                    && pos.y <= rect.bottom() + px(4.0)
                {
                    return Some((idx, item.range.start));
                }
            }
        }
        None
    }

    /// Lab walkthrough: keeps `range` inside a calm central band of the editor viewport,
    /// leaving `bottom_clearance` free at the window bottom (the Lab card sits there).
    ///
    /// Does nothing while the range already sits in the band, so stepping between close
    /// marks never jumps. Otherwise its top lands at ~38% of the band. When the range is
    /// not laid out yet, it scrolls its block into view and reports [`BandScroll::Pending`]
    /// so the caller retries next frame.
    pub fn scroll_range_into_band(
        &mut self,
        range: Range<usize>,
        bottom_clearance: Pixels,
        window_height: Pixels,
    ) -> BandScroll {
        let vb = self.list.viewport_bounds();
        let top = vb.origin.y.max(px(0.0));
        let bottom = (vb.origin.y + vb.size.height).min(window_height - bottom_clearance);
        let in_viewport =
            |b: &Bounds<Pixels>| b.origin.y >= vb.origin.y && b.bottom() <= vb.bottom();
        let bounds = self.text_bounds(range.clone()).filter(|b| in_viewport(b));
        let Some(b) = bounds.filter(|_| vb.size.height > px(0.0) && bottom > top) else {
            if let Some((bi, _)) = self.block_local(range.start) {
                self.list.scroll_to_reveal_item(bi + 1);
            }
            return BandScroll::Pending;
        };
        let band_h = bottom - top;
        let calm_top = top + band_h * 0.12;
        if b.origin.y >= calm_top && b.bottom() <= bottom {
            return BandScroll::Settled;
        }
        let target = top + band_h * 0.38;
        let delta = b.origin.y - target;
        if delta.abs() < px(1.0) {
            return BandScroll::Settled;
        }
        self.list.scroll_by(delta);
        BandScroll::Moved
    }
}

/// Outcome of [`EditorView::scroll_range_into_band`].
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum BandScroll {
    /// Already inside the band; nothing moved.
    Settled,
    /// Scrolled; check again next frame to confirm.
    Moved,
    /// Not laid out yet; its block was revealed, retry next frame.
    Pending,
}
