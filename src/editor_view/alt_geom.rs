//! Pure vertical & horizontal geometry for inline alternative underlines, dots,
//! and hover/caret highlight bands across body text and headings (`H1`–`H6`).
//!
//! Scaling directly from each block's actual `font_size` (rather than the document's
//! body font size) keeps top headroom above ascenders and the Vim block caret
//! proportional across Body, H1, H2, and H3, while keeping nested Word/Sentence lanes
//! and multi-row wrapped seams collision-free.

use editor::Scope;

use super::metrics;
use super::paint_marks::{
    DOT_SIZE, SENTENCE_AMP, SENTENCE_DOTS, SENTENCE_LEAD, SENTENCE_LINE, SENTENCE_STROKE_W,
    SENTENCE_TRAIL, WORD_AMP, WORD_DOTS, WORD_LEAD, WORD_LINE, WORD_STROKE_W, WORD_TRAIL,
};

/// `web/src/editor/decor.ts:122-125` — hover/caret tint reach around baseline at canonical 20px.
/// Tuple order: `(before, after, above, below, lead, trail)`.
pub(crate) const TINT_WORD: (f32, f32, f32, f32, f32, f32) = (1.0, 0.5, 20.45, 9.3, 8.0, 8.0);
pub(crate) const TINT_SENTENCE: (f32, f32, f32, f32, f32, f32) =
    (0.0, -1.0, 20.55, 15.5, 13.0, 12.0);

/// Proportional minimum headroom above the Vim block caret (`6%` of block `font_size`, min `0.5px`).
pub(crate) const TINT_MIN_TOP_HEADROOM_RATIO: f32 = 0.06;
pub(crate) const TINT_MIN_TOP_HEADROOM_MIN_PX: f32 = 0.5;

/// Proportional minimum cushion below variant dots / caret (`5%` of block `font_size`, min `0.5px`).
pub(crate) const TINT_MIN_BOTTOM_PAD_RATIO: f32 = 0.05;
pub(crate) const TINT_MIN_BOTTOM_PAD_MIN_PX: f32 = 0.5;

/// Canonical 20px base size used by `decor.ts` stroke and tint lengths.
const CANONICAL_FONT_SIZE_PX: f32 = 20.0;

/// Computed underline/dot offsets (relative to baseline) and fade lengths for one inline alternative.
#[derive(Clone, Copy, Debug, PartialEq)]
pub(crate) struct InlineAltMetrics {
    pub(crate) line_off: f32,
    pub(crate) dots_off: f32,
    pub(crate) lead: f32,
    pub(crate) trail: f32,
    pub(crate) amp: f32,
    pub(crate) stroke_w: f32,
}

/// Visual-row inputs for computing `HoverTint::Inline` bands.
#[derive(Clone, Copy, Debug, PartialEq)]
pub(crate) struct InlineTintRowInput {
    pub(crate) x0: f32,
    pub(crate) x1: f32,
    pub(crate) row_top: f32,
    pub(crate) row_bottom: f32,
    pub(crate) glyph_top: f32,
    pub(crate) baseline: f32,
    pub(crate) glyph_bottom: f32,
}

/// Computed window-space rectangle and fade edge widths for one visual row of `HoverTint::Inline`.
#[derive(Clone, Copy, Debug, PartialEq)]
pub(crate) struct InlineTintStrip {
    pub(crate) left: f32,
    pub(crate) right: f32,
    pub(crate) top: f32,
    pub(crate) bottom: f32,
    pub(crate) lead_w: f32,
    pub(crate) trail_w: f32,
}

/// Returns the block's decoration scale relative to the canonical 20px body size.
pub(crate) fn block_decor_scale(block_font_size: f32, fallback_body_scale: f32) -> f32 {
    if block_font_size.is_finite() && block_font_size > 1.0 {
        block_font_size / CANONICAL_FONT_SIZE_PX
    } else if fallback_body_scale.is_finite() && fallback_body_scale > 0.05 {
        fallback_body_scale
    } else {
        1.0
    }
}

/// Computes baseline-relative underline/dot offsets and pen-fade lengths for an inline
/// `Word` or `Sentence` alternative in a block with `block_font_size`.
///
/// - On body text (`block_font_size == body_scale * 20`), this reproduces the canonical
///   `WORD_*` and `SENTENCE_*` metrics verbatim.
/// - On headings (`H1`–`H3`), the `Word` lane scales with `block_font_size` so underlines
///   and dots stay cleanly below heading descenders and the taller Vim block caret, while the
///   `Sentence` lane stacks directly beneath the `Word` dots using the body dot-lane pitch so
///   nested Word+Sentence marks never invert and headings never collide with adjacent blocks.
pub(crate) fn inline_alt_metrics(
    scope: Scope,
    block_font_size: f32,
    body_scale: f32,
) -> Option<InlineAltMetrics> {
    let b_scale = block_decor_scale(block_font_size, body_scale);
    let d_scale = if body_scale.is_finite() && body_scale > 0.05 {
        body_scale
    } else {
        b_scale
    };
    let dot_r = DOT_SIZE * 0.5;
    let word_line_off = WORD_LINE * b_scale;
    let word_dots_off =
        (WORD_DOTS * b_scale).max(word_line_off + dot_r + WORD_STROKE_W * 0.5 + 1.0);
    match scope {
        Scope::Word | Scope::Phrase => Some(InlineAltMetrics {
            line_off: word_line_off,
            dots_off: word_dots_off,
            lead: WORD_LEAD * b_scale,
            trail: WORD_TRAIL * b_scale,
            amp: WORD_AMP,
            stroke_w: WORD_STROKE_W,
        }),
        Scope::Sentence => {
            let lane_gap = ((SENTENCE_LINE - WORD_DOTS) * d_scale).max(dot_r + 0.4);
            let line_off = word_dots_off + lane_gap;
            let dots_gap = ((SENTENCE_DOTS - SENTENCE_LINE) * d_scale)
                .max(dot_r + SENTENCE_STROKE_W * 0.5 + 1.0);
            let dots_off = line_off + dots_gap;
            Some(InlineAltMetrics {
                line_off,
                dots_off,
                lead: SENTENCE_LEAD * b_scale,
                trail: SENTENCE_TRAIL * b_scale,
                amp: SENTENCE_AMP,
                stroke_w: SENTENCE_STROKE_W,
            })
        }
        Scope::Paragraph => None,
    }
}

/// Computes all visual-row strips for `HoverTint::Inline`, scaling proportionally with
/// `block_font_size`, guaranteeing calm top headroom above the Vim block caret & ascenders
/// and clean bottom enclosure of descenders, underline, and dots, with flush non-overlapping
/// seams across wrapped rows.
pub(crate) fn compute_inline_tint_strips(
    scope: Scope,
    rows: &[InlineTintRowInput],
    block_font_size: f32,
    line_height: f32,
    body_scale: f32,
) -> Vec<InlineTintStrip> {
    if rows.is_empty() {
        return Vec::new();
    }
    let Some(alt) = inline_alt_metrics(scope, block_font_size, body_scale) else {
        return Vec::new();
    };
    let b_scale = block_decor_scale(block_font_size, body_scale);
    let eff_fs = b_scale * CANONICAL_FONT_SIZE_PX;
    let lh = line_height.max(1.0);
    let caret_h = (eff_fs * metrics::CARET_HEIGHT_RATIO).min(lh);
    let min_top_headroom = (eff_fs * TINT_MIN_TOP_HEADROOM_RATIO).max(TINT_MIN_TOP_HEADROOM_MIN_PX);
    let min_bottom_pad = (eff_fs * TINT_MIN_BOTTOM_PAD_RATIO).max(TINT_MIN_BOTTOM_PAD_MIN_PX);
    let dot_r = DOT_SIZE * 0.5;

    let (before, after, above, below, lead, trail) = match scope {
        Scope::Sentence => TINT_SENTENCE,
        _ => TINT_WORD,
    };

    let raw_below = match scope {
        Scope::Sentence => alt.dots_off + (below - SENTENCE_DOTS) * b_scale,
        _ => below * b_scale,
    };

    let last_idx = rows.len() - 1;
    let mut strips: Vec<InlineTintStrip> = rows
        .iter()
        .enumerate()
        .map(|(idx, row)| {
            let first = idx == 0;
            let last = idx == last_idx;
            let left = row.x0 - if first { before * b_scale } else { 0.0 };
            let right = row.x1 + if last { after * b_scale } else { 0.0 };
            let width = (right - left).max(0.0);

            let caret_top = row.row_top + (lh - caret_h) * 0.5;
            let caret_bottom = caret_top + caret_h;

            let raw_top = row.baseline - above * b_scale;
            let content_top = caret_top.min(row.glyph_top);
            let top = raw_top.min(content_top - min_top_headroom);

            let dots_bottom = row.baseline + alt.dots_off + dot_r + min_bottom_pad;
            let bottom = (row.baseline + raw_below)
                .max(dots_bottom)
                .max(caret_bottom + min_bottom_pad)
                .max(row.glyph_bottom + min_bottom_pad * 0.5)
                .max(top + 8.0);

            let lead_w = if first {
                (lead * b_scale).min(width * 0.45)
            } else {
                0.0
            };
            let trail_w = if last {
                (trail * b_scale).min(width * 0.45)
            } else {
                0.0
            };

            InlineTintStrip {
                left,
                right,
                top,
                bottom,
                lead_w,
                trail_w,
            }
        })
        .collect();

    // Snap adjacent wrapped rows to a single flush seam so translucent strips never double-paint.
    for i in 0..strips.len().saturating_sub(1) {
        if strips[i].bottom > strips[i + 1].top {
            let line_boundary = (rows[i].row_bottom + rows[i + 1].row_top) * 0.5;
            let seam = line_boundary.clamp(strips[i + 1].top, strips[i].bottom);
            strips[i].bottom = seam;
            strips[i + 1].top = seam;
        }
    }

    strips
}

/// Drops redundant sub-sentence (`Word`/`Phrase`) marks that coincide with an enclosing
/// `Sentence` mark (same start, end within 2 bytes of terminal punctuation) so a sentence
/// never paints two stacked identical underlines and dot rows, unless the sub-sentence group
/// is explicitly targeted by the open Alternatives panel.
pub(super) fn dedup_coincident_inline_alts(
    alts: &mut Vec<super::paint_marks::AltMark>,
    active_panel_vid: Option<&str>,
) {
    let sentence_ranges: Vec<std::ops::Range<usize>> = alts
        .iter()
        .filter(|a| a.scope == Scope::Sentence)
        .map(|a| a.range.clone())
        .collect();
    if sentence_ranges.is_empty() {
        return;
    }
    alts.retain(|a| {
        if !a.scope.is_sub_sentence() || active_panel_vid == Some(a.seed.as_str()) {
            return true;
        }
        !sentence_ranges
            .iter()
            .any(|sr| a.range.start == sr.start && a.range.end.abs_diff(sr.end) <= 2)
    });
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::prefs::line_height_of;

    /// Representative CoreText `(ascent_ratio, descent_ratio)` pairs across Serif, Sans, and Mono.
    const FONT_PROFILES: &[(&str, f32, f32)] = &[
        ("IBM Plex Mono", 0.770, 0.230),
        ("SF Mono", 0.967, 0.211),
        ("New York", 0.952, 0.241),
        ("Charter", 0.980, 0.240),
        ("Iowan Old Style", 1.036, 0.329),
        ("SF Pro", 0.967, 0.211),
        ("Avenir Next", 1.000, 0.366),
    ];

    fn make_row(
        row_y: f32,
        font_size: f32,
        line_height: f32,
        ascent_ratio: f32,
        descent_ratio: f32,
    ) -> (InlineTintRowInput, f32, f32) {
        let ascent = font_size * ascent_ratio;
        let descent = font_size * descent_ratio;
        let pad_top = ((line_height - (ascent + descent)) * 0.5).max(0.0);
        let glyph_top = row_y + pad_top;
        let baseline = glyph_top + ascent;
        let glyph_bottom = baseline + descent;
        let caret_h = (font_size * metrics::CARET_HEIGHT_RATIO).min(line_height);
        let caret_top = row_y + (line_height - caret_h) * 0.5;
        let caret_bottom = caret_top + caret_h;
        (
            InlineTintRowInput {
                x0: 200.0,
                x1: 520.0,
                row_top: row_y,
                row_bottom: row_y + line_height,
                glyph_top,
                baseline,
                glyph_bottom,
            },
            caret_top,
            caret_bottom,
        )
    }

    #[test]
    fn heading_and_body_tints_enclose_caret_glyphs_and_dots_with_proportional_headroom() {
        for body_fs in [14.0_f32, 20.0, 24.0, 32.0, 40.0] {
            let body_scale = body_fs / 20.0;
            for &(font_name, ar, dr) in FONT_PROFILES {
                for scope in [Scope::Word, Scope::Sentence] {
                    let mut headroom_by_level = [0.0_f32; 4];
                    for level in 0u8..=3 {
                        let (scale, lh_mult, _) = metrics::heading_metrics(level);
                        let fs = body_fs * scale;
                        let lh = if level == 0 {
                            line_height_of(body_fs)
                        } else {
                            (fs * lh_mult).floor()
                        };
                        let (row, caret_top, caret_bottom) = make_row(100.0, fs, lh, ar, dr);
                        let alt = inline_alt_metrics(scope, fs, body_scale).unwrap();
                        let strips = compute_inline_tint_strips(scope, &[row], fs, lh, body_scale);
                        assert_eq!(strips.len(), 1);
                        let s = strips[0];

                        let content_top = caret_top.min(row.glyph_top);
                        let top_headroom = content_top - s.top;
                        let min_expected_headroom =
                            (fs * TINT_MIN_TOP_HEADROOM_RATIO).max(TINT_MIN_TOP_HEADROOM_MIN_PX);
                        assert!(
                            top_headroom + 1e-4 >= min_expected_headroom,
                            "{font_name} body={body_fs} H{level} {scope:?}: top headroom {top_headroom:.3} < {min_expected_headroom:.3}"
                        );
                        assert!(
                            s.top < caret_top && s.top < row.glyph_top,
                            "{font_name} body={body_fs} H{level} {scope:?}: tint top {} must be above caret_top {} and glyph_top {}",
                            s.top,
                            caret_top,
                            row.glyph_top
                        );

                        let dots_bottom = row.baseline + alt.dots_off + DOT_SIZE * 0.5;
                        assert!(
                            s.bottom > dots_bottom,
                            "{font_name} body={body_fs} H{level} {scope:?}: tint bottom {} must be below dots bottom {}",
                            s.bottom,
                            dots_bottom
                        );
                        assert!(
                            s.bottom > caret_bottom,
                            "{font_name} body={body_fs} H{level} {scope:?}: tint bottom {} must be below caret bottom {}",
                            s.bottom,
                            caret_bottom
                        );
                        assert!(
                            s.bottom > row.glyph_bottom,
                            "{font_name} body={body_fs} H{level} {scope:?}: tint bottom {} must be below glyph_bottom {}",
                            s.bottom,
                            row.glyph_bottom
                        );
                        headroom_by_level[level as usize] = top_headroom;
                    }

                    // Headroom scales strictly upward with heading font size: H1 > H2 > H3 > Body.
                    assert!(
                        headroom_by_level[1] > headroom_by_level[2]
                            && headroom_by_level[2] > headroom_by_level[3]
                            && headroom_by_level[3] > headroom_by_level[0],
                        "{font_name} body={body_fs} {scope:?}: expected headroom H1>H2>H3>Body, got {headroom_by_level:?}"
                    );
                }
            }
        }
    }

    #[test]
    fn word_and_sentence_lanes_never_collide_on_headings_or_small_text() {
        for body_fs in [12.0_f32, 16.0, 20.0, 28.0, 40.0] {
            let body_scale = body_fs / 20.0;
            for level in 0u8..=3 {
                let (scale, _, _) = metrics::heading_metrics(level);
                let fs = body_fs * scale;
                let word = inline_alt_metrics(Scope::Word, fs, body_scale).unwrap();
                let sent = inline_alt_metrics(Scope::Sentence, fs, body_scale).unwrap();

                let dot_r = DOT_SIZE * 0.5;
                assert!(
                    word.dots_off - dot_r > word.line_off + WORD_STROKE_W * 0.5,
                    "body={body_fs} H{level}: word dots overlap word line"
                );
                assert!(
                    sent.line_off > word.dots_off + dot_r,
                    "body={body_fs} H{level}: sentence line ({}) must sit below word dots bottom ({})",
                    sent.line_off,
                    word.dots_off + dot_r
                );
                assert!(
                    sent.dots_off - dot_r > sent.line_off + SENTENCE_STROKE_W * 0.5,
                    "body={body_fs} H{level}: sentence dots overlap sentence line"
                );
            }
        }
    }

    #[test]
    fn wrapped_heading_tint_strips_meet_at_flush_non_overlapping_seam() {
        let body_fs = 20.0;
        let body_scale = 1.0;
        let (scale, lh_mult, _) = metrics::heading_metrics(1);
        let fs = body_fs * scale;
        let lh = (fs * lh_mult).floor();

        for &(_, ar, dr) in FONT_PROFILES {
            let (r0, c0_top, c0_bot) = make_row(100.0, fs, lh, ar, dr);
            let (r1, c1_top, c1_bot) = make_row(100.0 + lh, fs, lh, ar, dr);
            let strips = compute_inline_tint_strips(Scope::Sentence, &[r0, r1], fs, lh, body_scale);
            assert_eq!(strips.len(), 2);
            // Zero vertical overlap between wrapped rows.
            assert!(
                strips[0].bottom <= strips[1].top + 1e-4,
                "wrapped rows overlap: row0 bottom {} > row1 top {}",
                strips[0].bottom,
                strips[1].top
            );
            // Both rows still cleanly enclose their own Vim block caret.
            assert!(strips[0].top < c0_top && strips[0].bottom > c0_bot);
            assert!(strips[1].top < c1_top && strips[1].bottom > c1_bot);
        }
    }

    #[test]
    fn body_text_inline_alt_offsets_match_canonical_decor_ts_at_20px() {
        let word = inline_alt_metrics(Scope::Word, 20.0, 1.0).unwrap();
        assert!((word.line_off - WORD_LINE).abs() < 1e-5);
        assert!((word.dots_off - WORD_DOTS).abs() < 1e-5);

        let sent = inline_alt_metrics(Scope::Sentence, 20.0, 1.0).unwrap();
        assert!((sent.line_off - SENTENCE_LINE).abs() < 1e-5);
        assert!((sent.dots_off - SENTENCE_DOTS).abs() < 1e-5);

        let phrase = inline_alt_metrics(Scope::Phrase, 20.0, 1.0).unwrap();
        assert_eq!(phrase, word);
    }

    #[test]
    fn dedup_coincident_inline_alts_hides_redundant_word_mark_over_same_sentence() {
        use super::super::paint_marks::AltMark;
        let mk = |seed: &str, range: std::ops::Range<usize>, scope: Scope| AltMark {
            seed: seed.into(),
            range,
            scope,
            variants: 6,
            active: 0,
            line_color: gpui::hsla(0.0, 0.0, 0.5, 1.0),
            dot_color: gpui::hsla(0.0, 0.0, 0.5, 1.0),
            ring_color: gpui::hsla(0.0, 0.0, 0.5, 1.0),
        };
        // Legacy coincident Word (0..48) + Sentence (0..49) + distinct inner Word (10..15).
        let mut alts = vec![
            mk("dup-word", 0..48, Scope::Word),
            mk("inner-word", 10..15, Scope::Word),
            mk("sent", 0..49, Scope::Sentence),
        ];
        dedup_coincident_inline_alts(&mut alts, Some("sent"));
        let ids: Vec<&str> = alts.iter().map(|a| a.seed.as_str()).collect();
        assert_eq!(ids, vec!["inner-word", "sent"]);
    }
}
