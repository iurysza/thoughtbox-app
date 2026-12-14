//! Interactive paragraph `.review-bar` geometry/hit-testing, review highlights, and one-shot
//! `review-pulse` / `review-applied-flash` animations (`web/src/editor/decor.ts:442-562, 723-794`,
//! `web/styles/editor.css:141-218`).

use std::cell::RefCell;
use std::ops::Range;
use std::rc::Rc;
use std::time::{Duration, Instant};

use editor::Line;
use gpui::{
    Bounds, Context, Hitbox, HitboxBehavior, Hsla, MouseDownEvent, Pixels, Point, Window, fill,
    point, px, size,
};

use super::metrics;
use super::text::TextLayout;
use super::view::{EditorView, EditorViewEvent};
use crate::anim::{
    Easing, REVIEW_APPLIED_FLASH, REVIEW_APPLIED_FLASH_REDUCED, REVIEW_PULSE_FOCUS,
    REVIEW_PULSE_FOCUS_REDUCED,
};
use crate::chrome::{ThemePalette, hsla_hex_alpha};
use crate::control::review::{
    Kind as ReviewKind, ReviewItem, Scope as ReviewScope, Status as ReviewStatus,
};
use crate::prefs::Motion;

/// `web/src/editor/decor.ts:486-490` — right-margin paragraph review bar geometry.
pub(crate) const REVIEW_BAR_OFFSET_X: f32 = 14.0;
pub(crate) const REVIEW_BAR_WIDTH: f32 = 3.0;
/// `web/styles/editor.css:187-191` — `.review-bar::after { inset: -4px -8px; }` generous hit zone.
pub(crate) const REVIEW_BAR_HIT_PAD_X: f32 = 8.0;
pub(crate) const REVIEW_BAR_HIT_PAD_Y: f32 = 4.0;

/// Paragraph-scoped review right-margin bar + optional active/hovered wash (`decor.ts:453-492`).
#[derive(Clone, Debug)]
pub struct ParagraphReviewMark {
    pub id: String,
    pub wash: Option<Hsla>,
    pub bar_color: Hsla,
    pub bar_radius: f32,
}

/// Recorded painted geometry of one interactive paragraph `.review-bar` for hit-testing & cursor styling.
#[derive(Clone, Debug, PartialEq)]
pub struct PaintedReviewBar {
    pub id: String,
    pub block: usize,
    pub bar_bounds: Bounds<Pixels>,
    pub hit_bounds: Bounds<Pixels>,
}

/// Inline review wash + underline painted behind intact text.
#[derive(Clone, Debug)]
pub struct ReviewMark {
    pub range: Range<usize>,
    pub wash: Hsla,
    pub line: Hsla,
    pub dashed: bool,
}

/// Resolved inline review highlight span in document byte offsets.
#[derive(Clone, Debug)]
pub(super) struct InlineReviewSpan {
    pub(super) range: Range<usize>,
    pub(super) wash: Hsla,
    pub(super) line: Hsla,
    pub(super) dashed: bool,
}

/// Target region for a one-shot review animation (`decor.ts:723-794`).
#[derive(Clone, Debug, PartialEq, Eq)]
pub(crate) enum ReviewFxTarget {
    Inline(Range<usize>),
    Paragraph(usize),
}

/// Kind of one-shot review animation (`editor.css:205-218`).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum ReviewFxKind {
    /// Focus pulse (`decor.ts:723-752`, `280ms` / reduced `180ms`, `--review-flash`).
    PulseFocus,
    /// Applied suggestion flash (`decor.ts:754-794`, `260ms` / reduced `160ms`, `--review-ins-bg` + `--review-ins`).
    AppliedFlash,
}

/// Sampled frame values for an active [`ReviewFlash`].
#[derive(Clone, Copy, Debug, PartialEq)]
pub(crate) struct ReviewFlashSample {
    pub(crate) opacity: f32,
    pub(crate) scale_x: f32,
    pub(crate) scale_y: f32,
}

/// Active one-shot review pulse or applied-suggestion flash.
#[derive(Clone, Debug)]
pub(crate) struct ReviewFlash {
    pub(crate) kind: ReviewFxKind,
    pub(crate) target: ReviewFxTarget,
    started: Instant,
    duration: Duration,
    reduced_motion: bool,
}

impl ReviewFlash {
    pub(crate) fn pulse_focus(target: ReviewFxTarget, reduced_motion: bool, now: Instant) -> Self {
        Self {
            kind: ReviewFxKind::PulseFocus,
            target,
            started: now,
            duration: if reduced_motion {
                REVIEW_PULSE_FOCUS_REDUCED
            } else {
                REVIEW_PULSE_FOCUS
            },
            reduced_motion,
        }
    }

    pub(crate) fn applied(target: ReviewFxTarget, reduced_motion: bool, now: Instant) -> Self {
        Self {
            kind: ReviewFxKind::AppliedFlash,
            target,
            started: now,
            duration: if reduced_motion {
                REVIEW_APPLIED_FLASH_REDUCED
            } else {
                REVIEW_APPLIED_FLASH
            },
            reduced_motion,
        }
    }

    pub(crate) fn is_active_at(&self, now: Instant) -> bool {
        now.saturating_duration_since(self.started) < self.duration
    }

    pub(crate) fn sample_at(&self, now: Instant) -> Option<ReviewFlashSample> {
        let elapsed = now.saturating_duration_since(self.started).as_secs_f32();
        let dur = self.duration.as_secs_f32().max(1e-5);
        if elapsed >= dur {
            return None;
        }
        let easing = if self.reduced_motion {
            Easing::Ease
        } else {
            Easing::EaseOut
        };
        let p = easing.apply(elapsed / dur);
        let sample = match (self.kind, self.reduced_motion) {
            (ReviewFxKind::PulseFocus, true) => ReviewFlashSample {
                opacity: (0.55 * (1.0 - p)).clamp(0.0, 1.0),
                scale_x: 1.0,
                scale_y: 1.0,
            },
            (ReviewFxKind::PulseFocus, false) => ReviewFlashSample {
                opacity: (0.9 * (1.0 - p)).clamp(0.0, 1.0),
                scale_x: 1.0 + 0.01 * (1.0 - p),
                scale_y: 1.0 + 0.01 * (1.0 - p),
            },
            (ReviewFxKind::AppliedFlash, true) => ReviewFlashSample {
                opacity: (0.75 * (1.0 - p)).clamp(0.0, 1.0),
                scale_x: 1.0,
                scale_y: 1.0,
            },
            (ReviewFxKind::AppliedFlash, false) => {
                // `decor.ts:784`: [{ opacity: 1, scaleY: 0.94 }, { opacity: 0.85, scaleY: 1, offset: 0.35 }, { opacity: 0, scaleY: 1 }]
                if p <= 0.35 {
                    let seg = (p / 0.35).clamp(0.0, 1.0);
                    ReviewFlashSample {
                        opacity: 1.0 - 0.15 * seg,
                        scale_x: 1.0,
                        scale_y: 0.94 + 0.06 * seg,
                    }
                } else {
                    let seg = ((p - 0.35) / 0.65).clamp(0.0, 1.0);
                    ReviewFlashSample {
                        opacity: (0.85 * (1.0 - seg)).clamp(0.0, 1.0),
                        scale_x: 1.0,
                        scale_y: 1.0,
                    }
                }
            }
        };
        (sample.opacity > 0.002).then_some(sample)
    }
}

/// Block-local paint descriptor for an active one-shot review pulse or applied flash.
#[derive(Clone, Debug)]
pub enum ReviewFlashMark {
    Inline {
        range: Range<usize>,
        fill: Hsla,
        bottom_border: Option<Hsla>,
        scale_x: f32,
        scale_y: f32,
    },
    Paragraph {
        fill: Hsla,
        bottom_border: Option<Hsla>,
        scale_x: f32,
        scale_y: f32,
    },
}

/// Computed geometry of a paragraph-scoped review's highlight rect and right-margin bar
/// (`web/src/editor/decor.ts:453-492`).
pub(crate) fn compute_paragraph_review_geom(
    bounds: Bounds<Pixels>,
    first_glyph_top: f32,
    last_glyph_bottom: f32,
) -> (Bounds<Pixels>, Bounds<Pixels>) {
    let top = first_glyph_top - 2.0;
    let bottom = last_glyph_bottom + 2.0;
    let height = (bottom - top).max(8.0);
    let hl = Bounds::new(
        point(bounds.left() - px(4.0), px(top)),
        size(bounds.size.width + px(8.0), px(height)),
    );
    let bar = Bounds::new(
        point(bounds.right() + px(REVIEW_BAR_OFFSET_X), px(top + 2.0)),
        size(px(REVIEW_BAR_WIDTH), px((height - 4.0).max(6.0))),
    );
    (hl, bar)
}

/// Expands a painted paragraph `.review-bar` by its generous CSS hit zone (`inset: -4px -8px`,
/// `web/styles/editor.css:187-191`).
pub(crate) fn paragraph_review_bar_hit_rect(bar: Bounds<Pixels>) -> Bounds<Pixels> {
    Bounds::new(
        point(
            bar.origin.x - px(REVIEW_BAR_HIT_PAD_X),
            bar.origin.y - px(REVIEW_BAR_HIT_PAD_Y),
        ),
        size(
            bar.size.width + px(REVIEW_BAR_HIT_PAD_X * 2.0),
            bar.size.height + px(REVIEW_BAR_HIT_PAD_Y * 2.0),
        ),
    )
}

/// Registers GPUI pointer hitboxes and records painted geometry for any paragraph `.review-bar`s
/// on this block during `RichTextElement::prepaint`.
pub(super) fn prepaint_review_bars(
    block_id: usize,
    bounds: Bounds<Pixels>,
    layout: &TextLayout,
    paragraph_reviews: &[ParagraphReviewMark],
    review_bars_out: Option<&Rc<RefCell<Vec<PaintedReviewBar>>>>,
    pointer_hitboxes: &mut Vec<Hitbox>,
    window: &mut Window,
) {
    if paragraph_reviews.is_empty() {
        return;
    }
    let Some((first_top, last_bottom)) = layout.first_and_last_glyph_bounds() else {
        return;
    };
    let (_, bar_rect) = compute_paragraph_review_geom(bounds, first_top, last_bottom);
    let hit_rect = paragraph_review_bar_hit_rect(bar_rect);
    pointer_hitboxes.push(window.insert_hitbox(hit_rect, HitboxBehavior::Normal));
    if let Some(out) = review_bars_out {
        let mut bars = out.borrow_mut();
        for pr in paragraph_reviews {
            bars.push(PaintedReviewBar {
                id: pr.id.clone(),
                block: block_id,
                bar_bounds: bar_rect,
                hit_bounds: hit_rect,
            });
        }
    }
}

fn scale_bounds_centered(rect: Bounds<Pixels>, scale_x: f32, scale_y: f32) -> Bounds<Pixels> {
    let w = f32::from(rect.size.width);
    let h = f32::from(rect.size.height);
    let nw = w * scale_x;
    let nh = h * scale_y;
    Bounds::new(
        point(
            rect.origin.x + px((w - nw) * 0.5),
            rect.origin.y + px((h - nh) * 0.5),
        ),
        size(px(nw.max(1.0)), px(nh.max(1.0))),
    )
}

/// Paints review highlights (inline wash+underline, paragraph wash+margin bar) and active
/// one-shot `review-pulse` / `review-applied-flash` overlays behind text.
#[allow(clippy::too_many_arguments)]
pub(super) fn paint_review_underlays(
    w: &mut Window,
    layout: &TextLayout,
    bounds: Bounds<Pixels>,
    lh: Pixels,
    font_size: f32,
    inline_reviews: &[ReviewMark],
    paragraph_reviews: &[ParagraphReviewMark],
    flashes: &[ReviewFlashMark],
) {
    let rev_glyph_h = (font_size * metrics::CARET_HEIGHT_RATIO).min(f32::from(lh));
    for rev in inline_reviews {
        for r in layout.rects_for(rev.range.clone()) {
            let g_top = f32::from(r.origin.y) + (f32::from(lh) - rev_glyph_h) * 0.5;
            let pill = Bounds::new(
                point(r.origin.x - px(1.5), px(g_top - 2.0)),
                size(r.size.width + px(3.0), px(rev_glyph_h + 4.0)),
            );
            w.paint_quad(fill(pill, rev.wash).corner_radii(px(3.0)));
            let ul_y = px(g_top + rev_glyph_h + 1.5);
            let ul_x0 = f32::from(r.origin.x) - 1.5;
            let ul_w = f32::from(r.size.width) + 3.0;
            if rev.dashed {
                let mut x = ul_x0;
                let end = ul_x0 + ul_w;
                while x < end {
                    let seg_w = (end - x).min(4.0);
                    w.paint_quad(fill(
                        Bounds::new(point(px(x), ul_y), size(px(seg_w), px(1.5))),
                        rev.line,
                    ));
                    x += 7.0;
                }
            } else {
                w.paint_quad(fill(
                    Bounds::new(point(px(ul_x0), ul_y), size(px(ul_w), px(1.5))),
                    rev.line,
                ));
            }
        }
    }

    if !paragraph_reviews.is_empty()
        && let Some((first_top, last_bottom)) = layout.first_and_last_glyph_bounds()
    {
        let (hl_rect, bar_rect) = compute_paragraph_review_geom(bounds, first_top, last_bottom);
        for pr in paragraph_reviews {
            if let Some(wash) = pr.wash {
                w.paint_quad(fill(hl_rect, wash).corner_radii(px(4.0)));
            }
            w.paint_quad(fill(bar_rect, pr.bar_color).corner_radii(px(pr.bar_radius)));
        }
    }

    for flash in flashes {
        match flash {
            ReviewFlashMark::Inline {
                range,
                fill: fill_color,
                bottom_border,
                scale_x,
                scale_y,
            } => {
                for r in layout.rects_for(range.clone()) {
                    let g_top = f32::from(r.origin.y) + (f32::from(lh) - rev_glyph_h) * 0.5;
                    let base = Bounds::new(
                        point(r.origin.x - px(2.0), px(g_top - 1.0)),
                        size(
                            (r.size.width + px(4.0)).max(px(6.0)),
                            px((rev_glyph_h + 3.0).max(8.0)),
                        ),
                    );
                    let rect = scale_bounds_centered(base, *scale_x, *scale_y);
                    w.paint_quad(fill(rect, *fill_color).corner_radii(px(3.0)));
                    if let Some(border) = bottom_border {
                        let line_h = px(1.5);
                        w.paint_quad(fill(
                            Bounds::new(
                                point(rect.origin.x, rect.bottom() - line_h),
                                size(rect.size.width, line_h),
                            ),
                            *border,
                        ));
                    }
                }
            }
            ReviewFlashMark::Paragraph {
                fill: fill_color,
                bottom_border,
                scale_x,
                scale_y,
            } => {
                if let Some((first_top, last_bottom)) = layout.first_and_last_glyph_bounds() {
                    let (hl_rect, _) =
                        compute_paragraph_review_geom(bounds, first_top, last_bottom);
                    let rect = scale_bounds_centered(hl_rect, *scale_x, *scale_y);
                    let radius = if bottom_border.is_some() { 3.0 } else { 4.0 };
                    w.paint_quad(fill(rect, *fill_color).corner_radii(px(radius)));
                    if let Some(border) = bottom_border {
                        let line_h = px(1.5);
                        w.paint_quad(fill(
                            Bounds::new(
                                point(rect.origin.x, rect.bottom() - line_h),
                                size(rect.size.width, line_h),
                            ),
                            *border,
                        ));
                    }
                }
            }
        }
    }
}

/// Splits visible reviews into inline spans and paragraph-scoped right-margin bars
/// (`web/src/editor/decor.ts:442-562`, `web/styles/base.css:87-92`).
pub(super) fn partition_reviews(
    reviews: &[ReviewItem],
    active_review: Option<&str>,
    hovered_review: Option<&str>,
    doc_lines: &[Line],
    doc_text: &str,
    palette: &ThemePalette,
) -> (Vec<InlineReviewSpan>, Vec<(usize, ParagraphReviewMark)>) {
    let mut inline = Vec::new();
    let mut paragraph = Vec::new();
    for r in reviews {
        let Some(anchor) = &r.anchor else {
            continue;
        };
        if r.scope == ReviewScope::Document || anchor.detached {
            continue;
        }
        let active = active_review == Some(r.id.as_str());
        let hovered = hovered_review == Some(r.id.as_str());
        let highlighted = active || hovered;
        if r.status != ReviewStatus::Open && !active {
            continue;
        }
        let res_mul = if r.status != ReviewStatus::Open {
            0.45
        } else {
            1.0
        };
        let is_suggestion = r.kind == ReviewKind::Suggestion;
        if r.scope == ReviewScope::Paragraph {
            paragraph.push((
                anchor.block,
                ParagraphReviewMark {
                    id: r.id.clone(),
                    wash: highlighted.then(|| hsla_hex_alpha(palette.review, 0.14 * res_mul)),
                    bar_color: hsla_hex_alpha(
                        palette.review,
                        (if highlighted { 0.94 } else { 0.58 }) * res_mul,
                    ),
                    bar_radius: if is_suggestion { 1.0 } else { 2.0 },
                },
            ));
        } else if !anchor.quote.is_empty() {
            let found = doc_lines
                .get(anchor.block)
                .and_then(|line| {
                    doc_text[line.range.clone()]
                        .find(anchor.quote.as_str())
                        .map(|rel| line.range.start + rel)
                })
                .or_else(|| doc_text.find(anchor.quote.as_str()));
            if let Some(pos) = found {
                inline.push(InlineReviewSpan {
                    range: pos..pos + anchor.quote.len(),
                    wash: hsla_hex_alpha(
                        palette.review,
                        (if highlighted { 0.26 } else { 0.14 }) * res_mul,
                    ),
                    line: hsla_hex_alpha(
                        palette.review,
                        (if highlighted { 0.95 } else { 0.62 }) * res_mul,
                    ),
                    dashed: is_suggestion,
                });
            }
        }
    }
    (inline, paragraph)
}

/// Collects block-local inline review marks and paragraph review marks for `block_idx`.
pub(super) fn collect_block_reviews(
    inline_reviews: &[InlineReviewSpan],
    paragraph_reviews: &[(usize, ParagraphReviewMark)],
    block_idx: usize,
    block_start: usize,
    block_end: usize,
    text_len: usize,
) -> (Vec<ReviewMark>, Vec<ParagraphReviewMark>) {
    let mut inline = Vec::new();
    for rev in inline_reviews {
        if rev.range.end <= block_start || rev.range.start >= block_end {
            continue;
        }
        let lo = rev.range.start.saturating_sub(block_start).min(text_len);
        let hi = rev.range.end.saturating_sub(block_start).min(text_len);
        inline.push(ReviewMark {
            range: lo..hi,
            wash: rev.wash,
            line: rev.line,
            dashed: rev.dashed,
        });
    }
    let paragraph = paragraph_reviews
        .iter()
        .filter(|(bi, _)| *bi == block_idx)
        .map(|(_, m)| m.clone())
        .collect();
    (inline, paragraph)
}

/// Converts sampled frame-level review flashes into block-local [`ReviewFlashMark`]s.
pub(super) fn collect_block_review_flashes(
    flashes: &[(ReviewFxKind, ReviewFxTarget, ReviewFlashSample)],
    block_idx: usize,
    block_start: usize,
    block_end: usize,
    text_len: usize,
    palette: &ThemePalette,
) -> Vec<ReviewFlashMark> {
    let mut out = Vec::new();
    for (kind, target, sample) in flashes {
        let (fill_color, bottom_border) = match kind {
            ReviewFxKind::PulseFocus => {
                (hsla_hex_alpha(palette.review, 0.34 * sample.opacity), None)
            }
            ReviewFxKind::AppliedFlash => (
                hsla_hex_alpha(palette.review_ins, 0.16 * sample.opacity),
                Some(hsla_hex_alpha(palette.review_ins, sample.opacity)),
            ),
        };
        match target {
            ReviewFxTarget::Inline(r) => {
                if r.end > block_start && r.start < block_end {
                    let lo = r.start.saturating_sub(block_start).min(text_len);
                    let hi = r.end.saturating_sub(block_start).min(text_len);
                    if lo < hi {
                        out.push(ReviewFlashMark::Inline {
                            range: lo..hi,
                            fill: fill_color,
                            bottom_border,
                            scale_x: sample.scale_x,
                            scale_y: sample.scale_y,
                        });
                    }
                }
            }
            ReviewFxTarget::Paragraph(bi) if *bi == block_idx => {
                out.push(ReviewFlashMark::Paragraph {
                    fill: fill_color,
                    bottom_border,
                    scale_x: sample.scale_x,
                    scale_y: sample.scale_y,
                });
            }
            ReviewFxTarget::Paragraph(_) => {}
        }
    }
    out
}

impl EditorView {
    /// True while a one-shot `review-pulse` or `review-applied-flash` animation is active.
    pub fn is_review_flash_animating(&self, now: Instant) -> bool {
        !self.opts.render_mode.is_smoke_snapshot()
            && self.review_flashes.iter().any(|f| f.is_active_at(now))
    }

    pub(super) fn sample_review_flashes(
        &mut self,
        is_smoke: bool,
        now: Instant,
        w: &mut Window,
    ) -> Vec<(ReviewFxKind, ReviewFxTarget, ReviewFlashSample)> {
        if is_smoke || self.opts.mode.is_read_mode() {
            self.review_flashes.clear();
            return Vec::new();
        }
        self.review_flashes.retain(|f| f.is_active_at(now));
        if !self.review_flashes.is_empty() {
            w.request_animation_frame();
        }
        self.review_flashes
            .iter()
            .filter_map(|f| f.sample_at(now).map(|s| (f.kind, f.target.clone(), s)))
            .collect()
    }

    /// Returns the review item id whose painted paragraph `.review-bar` hit zone (`inset: -4px -8px`)
    /// contains `p`, or `None` in Read Mode or inside scroll-fade bands.
    pub fn hit_review_bar_at(&self, p: Point<Pixels>) -> Option<String> {
        if self.opts.mode.is_read_mode() {
            return None;
        }
        let vb = self.list.viewport_bounds();
        let fade = px(metrics::SCROLL_FADE_SOLID_PX);
        if vb.size.height > fade * 2.0 && (p.y < vb.top() + fade || p.y > vb.bottom() - fade) {
            return None;
        }
        self.review_bars
            .borrow()
            .iter()
            .find(|bar| bar.hit_bounds.contains(&p))
            .map(|bar| bar.id.clone())
    }

    /// Handles left mouse down on a painted paragraph `.review-bar`, returning `true` if handled.
    pub(super) fn handle_review_bar_mouse_down(
        &mut self,
        e: &MouseDownEvent,
        w: &mut Window,
        cx: &mut Context<Self>,
    ) -> bool {
        if e.modifiers.control || e.modifiers.platform {
            return false;
        }
        let Some(review_id) = self.hit_review_bar_at(e.position) else {
            return false;
        };
        w.prevent_default();
        cx.stop_propagation();
        cx.emit(EditorViewEvent::ClickedReviewBar(review_id));
        true
    }

    /// Updates `hovered_review_bar` on pointer move, returning `true` if hover state changed.
    pub(super) fn sync_review_bar_hover(
        &mut self,
        pos: Point<Pixels>,
        cx: &mut Context<Self>,
    ) -> bool {
        let hit_bar = self.hit_review_bar_at(pos);
        if self.hovered_review_bar == hit_bar {
            return false;
        }
        self.hovered_review_bar = hit_bar.clone();
        cx.emit(EditorViewEvent::HoveredReviewChanged(hit_bar));
        true
    }

    /// Clears any hovered paragraph `.review-bar` and notifies parent listeners on change.
    pub fn clear_hovered_review_bar(&mut self, cx: &mut Context<Self>) -> bool {
        if self.hovered_review_bar.take().is_some() {
            cx.emit(EditorViewEvent::HoveredReviewChanged(None));
            cx.notify();
            true
        } else {
            false
        }
    }

    /// Triggers a one-shot `review-pulse` ('focus') highlight on `item` (`decor.ts:723-752`).
    pub fn trigger_review_pulse(&mut self, item: &ReviewItem, cx: &mut Context<Self>) {
        if self.opts.mode.is_read_mode() || self.opts.render_mode.is_smoke_snapshot() {
            return;
        }
        let Some(anchor) = &item.anchor else {
            return;
        };
        if item.scope == ReviewScope::Document || anchor.detached {
            return;
        }
        let target = if item.scope == ReviewScope::Paragraph {
            ReviewFxTarget::Paragraph(anchor.block)
        } else if !anchor.quote.is_empty() {
            let cached = self.ensure_doc_cache();
            let doc_text = self.doc.text();
            let found = cached
                .lines
                .get(anchor.block)
                .and_then(|line| {
                    doc_text[line.range.clone()]
                        .find(anchor.quote.as_str())
                        .map(|rel| line.range.start + rel)
                })
                .or_else(|| doc_text.find(anchor.quote.as_str()));
            let Some(pos) = found else {
                return;
            };
            ReviewFxTarget::Inline(pos..pos + anchor.quote.len())
        } else {
            return;
        };
        let reduced = self.opts.prefs.motion == Motion::Reduced;
        let now = cx.background_executor().now();
        self.review_flashes
            .push(ReviewFlash::pulse_focus(target, reduced, now));
        cx.notify();
    }

    /// Triggers a one-shot `review-applied-flash` over an applied suggestion range (`decor.ts:754-794`).
    pub fn trigger_review_applied_flash(
        &mut self,
        block: usize,
        range: Option<Range<usize>>,
        cx: &mut Context<Self>,
    ) {
        if self.opts.mode.is_read_mode() || self.opts.render_mode.is_smoke_snapshot() {
            return;
        }
        let target = match range {
            Some(r) if !r.is_empty() => ReviewFxTarget::Inline(r),
            _ => ReviewFxTarget::Paragraph(block),
        };
        let reduced = self.opts.prefs.motion == Motion::Reduced;
        let now = cx.background_executor().now();
        self.review_flashes
            .push(ReviewFlash::applied(target, reduced, now));
        cx.notify();
    }

    #[cfg(feature = "test-support")]
    pub fn review_bar_bounds(&self, id: &str) -> Option<Bounds<Pixels>> {
        self.review_bars
            .borrow()
            .iter()
            .find(|b| b.id == id)
            .map(|b| b.bar_bounds)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn paragraph_review_bar_sits_14px_right_of_block() {
        let block = Bounds::new(point(px(280.0), px(180.0)), size(px(720.0), px(140.0)));
        let (hl, bar) = compute_paragraph_review_geom(block, 188.0, 312.0);
        assert!((f32::from(hl.left()) - 276.0).abs() < 1e-4);
        assert!((f32::from(hl.size.width) - 728.0).abs() < 1e-4);
        assert!((f32::from(bar.left()) - (280.0 + 720.0 + 14.0)).abs() < 1e-4);
        assert!((f32::from(bar.size.width) - 3.0).abs() < 1e-4);
        assert!((f32::from(bar.top()) - 188.0).abs() < 1e-4);
        assert!((f32::from(bar.size.height) - (312.0 - 188.0)).abs() < 1e-4);
    }

    #[test]
    fn review_bar_hit_rect_expands_by_8px_x_and_4px_y() {
        let bar = Bounds::new(point(px(1014.0), px(188.0)), size(px(3.0), px(124.0)));
        let hit = paragraph_review_bar_hit_rect(bar);
        assert!((f32::from(hit.left()) - 1006.0).abs() < 1e-4);
        assert!((f32::from(hit.top()) - 184.0).abs() < 1e-4);
        assert!((f32::from(hit.size.width) - 19.0).abs() < 1e-4);
        assert!((f32::from(hit.size.height) - 132.0).abs() < 1e-4);
    }

    #[test]
    fn partition_reviews_splits_paragraph_margin_bars_and_inline_marks() {
        use crate::chrome::THOUGHTBOX_DARK;
        use crate::control::review::Anchor;
        use editor::LineKind;

        let text = "First paragraph here.\nSecond paragraph here.";
        let lines = vec![
            Line {
                range: 0..21,
                kind: LineKind::Paragraph,
                group: None,
            },
            Line {
                range: 22..44,
                kind: LineKind::Paragraph,
                group: None,
            },
        ];
        let reviews = vec![
            ReviewItem {
                id: "r-para-open".into(),
                kind: ReviewKind::Comment,
                scope: ReviewScope::Paragraph,
                body: "Tighten opening.".into(),
                status: ReviewStatus::Open,
                created_at: 1,
                author: None,
                suggestion: None,
                anchor: Some(Anchor::new(0, 0, 21, "First paragraph here.")),
            },
            ReviewItem {
                id: "r-para-active".into(),
                kind: ReviewKind::Suggestion,
                scope: ReviewScope::Paragraph,
                body: "Rewrite second.".into(),
                status: ReviewStatus::Open,
                created_at: 2,
                author: None,
                suggestion: Some("Better second.".into()),
                anchor: Some(Anchor::new(1, 0, 22, "Second paragraph here.")),
            },
            ReviewItem {
                id: "r-inline-sug".into(),
                kind: ReviewKind::Suggestion,
                scope: ReviewScope::Inline,
                body: "Swap word.".into(),
                status: ReviewStatus::Open,
                created_at: 3,
                author: None,
                suggestion: Some("intro".into()),
                anchor: Some(Anchor::new(0, 6, 15, "paragraph")),
            },
        ];

        let (inline, para) = partition_reviews(
            &reviews,
            Some("r-para-active"),
            None,
            &lines,
            text,
            &THOUGHTBOX_DARK,
        );
        assert_eq!(inline.len(), 1);
        assert_eq!(inline[0].range, 6..15);
        assert!(inline[0].dashed);

        assert_eq!(para.len(), 2);
        assert_eq!(para[0].0, 0);
        assert_eq!(para[0].1.id, "r-para-open");
        assert!(para[0].1.wash.is_none());
        assert!((para[0].1.bar_radius - 2.0).abs() < 1e-4);

        assert_eq!(para[1].0, 1);
        assert_eq!(para[1].1.id, "r-para-active");
        assert!(para[1].1.wash.is_some());
        assert!((para[1].1.bar_radius - 1.0).abs() < 1e-4);
        assert!(para[1].1.bar_color.a > para[0].1.bar_color.a);

        // Hovering a paragraph review bar activates its 0.14 wash and 0.94 bar highlight too.
        let (_, para_hovered) = partition_reviews(
            &reviews,
            None,
            Some("r-para-open"),
            &lines,
            text,
            &THOUGHTBOX_DARK,
        );
        assert!(para_hovered[0].1.wash.is_some());
        assert!((para_hovered[0].1.bar_color.a - 0.94).abs() < 0.01);
        assert!(para_hovered[1].1.wash.is_none());
    }

    #[test]
    fn review_pulse_and_applied_flash_respect_durations_and_reduced_motion() {
        let t0 = Instant::now();

        let pulse_norm = ReviewFlash::pulse_focus(ReviewFxTarget::Inline(0..5), false, t0);
        let s0 = pulse_norm.sample_at(t0).expect("pulse active at t=0");
        assert!((s0.opacity - 0.9).abs() < 1e-3);
        assert!((s0.scale_x - 1.01).abs() < 1e-3);
        assert!(pulse_norm.is_active_at(t0 + Duration::from_millis(200)));
        assert!(!pulse_norm.is_active_at(t0 + Duration::from_millis(280)));
        assert!(
            pulse_norm
                .sample_at(t0 + Duration::from_millis(280))
                .is_none()
        );

        let pulse_red = ReviewFlash::pulse_focus(ReviewFxTarget::Paragraph(0), true, t0);
        let sr0 = pulse_red
            .sample_at(t0)
            .expect("reduced pulse active at t=0");
        assert!((sr0.opacity - 0.55).abs() < 1e-3);
        assert!((sr0.scale_x - 1.0).abs() < 1e-4);
        assert!(pulse_red.is_active_at(t0 + Duration::from_millis(120)));
        assert!(!pulse_red.is_active_at(t0 + Duration::from_millis(180)));

        let applied_norm = ReviewFlash::applied(ReviewFxTarget::Inline(0..8), false, t0);
        let sa0 = applied_norm.sample_at(t0).expect("applied active at t=0");
        assert!((sa0.opacity - 1.0).abs() < 1e-3);
        assert!((sa0.scale_y - 0.94).abs() < 1e-3);
        assert!(applied_norm.is_active_at(t0 + Duration::from_millis(200)));
        assert!(!applied_norm.is_active_at(t0 + Duration::from_millis(260)));

        let applied_red = ReviewFlash::applied(ReviewFxTarget::Inline(0..8), true, t0);
        let sar0 = applied_red
            .sample_at(t0)
            .expect("reduced applied active at t=0");
        assert!((sar0.opacity - 0.75).abs() < 1e-3);
        assert!((sar0.scale_y - 1.0).abs() < 1e-4);
        assert!(applied_red.is_active_at(t0 + Duration::from_millis(100)));
        assert!(!applied_red.is_active_at(t0 + Duration::from_millis(160)));
    }
}
