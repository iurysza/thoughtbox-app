//! Cross-frame LRU cache of shaped text blocks for [`super::text::RichTextElement`].
//!
//! Caches immutable shaped `WrappedLine` segments and `Row` geometry keyed by EVERY input that
//! affects shaping (text, placeholder, styled runs, font/size/line-height/color spec, wrap width,
//! and display scale factor). Lookup hashes borrowed inputs and verifies exact structural equality
//! with zero heap allocations on a cache hit.

use std::cell::RefCell;
use std::collections::HashMap;
use std::collections::hash_map::DefaultHasher;
use std::hash::{Hash, Hasher};
use std::ops::Range;
use std::rc::Rc;

use editor::Line;
use gpui::{Font, Hsla, Pixels, SharedString, StrikethroughStyle, UnderlineStyle, WrappedLine};

use super::text::{Row, StyledRun, TextSpec};

/// Default maximum number of shaped blocks retained across frames.
pub const DEFAULT_SHAPED_CACHE_CAPACITY: usize = 256;

/// Immutable result of shaping one text block at a given wrap width and display scale.
pub struct ShapedBlock {
    pub lines: Rc<[(usize, WrappedLine)]>,
    pub rows: Rc<[Row]>,
    pub total_height: Pixels,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
struct UnderlineKey {
    thickness_bits: u32,
    color_bits: Option<[u32; 4]>,
    wavy: bool,
}

impl UnderlineKey {
    fn from_style(u: UnderlineStyle) -> Self {
        Self {
            thickness_bits: f32::from(u.thickness).to_bits(),
            color_bits: u.color.map(hsla_bits),
            wavy: u.wavy,
        }
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
struct StrikethroughKey {
    thickness_bits: u32,
    color_bits: Option<[u32; 4]>,
}

impl StrikethroughKey {
    fn from_style(s: StrikethroughStyle) -> Self {
        Self {
            thickness_bits: f32::from(s.thickness).to_bits(),
            color_bits: s.color.map(hsla_bits),
        }
    }
}

#[derive(Clone, Debug, PartialEq, Eq)]
struct RunKey {
    len: usize,
    font: Font,
    color_bits: [u32; 4],
    underline: Option<UnderlineKey>,
    strikethrough: Option<StrikethroughKey>,
}

impl RunKey {
    fn from_run(sr: &StyledRun) -> Self {
        Self {
            len: sr.len,
            font: sr.font.clone(),
            color_bits: hsla_bits(sr.color),
            underline: sr.underline.map(UnderlineKey::from_style),
            strikethrough: sr.strikethrough.map(StrikethroughKey::from_style),
        }
    }

    fn matches(&self, sr: &StyledRun) -> bool {
        self.len == sr.len
            && self.color_bits == hsla_bits(sr.color)
            && self.underline == sr.underline.map(UnderlineKey::from_style)
            && self.strikethrough == sr.strikethrough.map(StrikethroughKey::from_style)
            && self.font == sr.font
    }
}

/// Complete invalidation key for one shaped block (borrowed lookup input).
pub(super) struct ShapedLookup<'a> {
    pub(super) text: &'a str,
    pub(super) placeholder: Option<&'a (SharedString, Hsla)>,
    pub(super) runs: &'a [StyledRun],
    pub(super) spec: &'a TextSpec,
    pub(super) wrap_w: Option<Pixels>,
    pub(super) scale_factor: f32,
}

impl ShapedLookup<'_> {
    fn key_hash(&self) -> u64 {
        let mut h = DefaultHasher::new();
        self.text.hash(&mut h);
        match self.placeholder {
            Some((ph, col)) => {
                1u8.hash(&mut h);
                ph.as_ref().hash(&mut h);
                hsla_bits(*col).hash(&mut h);
            }
            None => 0u8.hash(&mut h),
        }
        self.runs.len().hash(&mut h);
        for sr in self.runs {
            sr.len.hash(&mut h);
            sr.font.hash(&mut h);
            hsla_bits(sr.color).hash(&mut h);
            sr.underline.map(UnderlineKey::from_style).hash(&mut h);
            sr.strikethrough
                .map(StrikethroughKey::from_style)
                .hash(&mut h);
        }
        self.spec.font_family.as_ref().hash(&mut h);
        self.spec.weight.0.to_bits().hash(&mut h);
        self.spec.italic.hash(&mut h);
        hsla_bits(self.spec.color).hash(&mut h);
        self.spec.size.to_bits().hash(&mut h);
        self.spec.line_height.to_bits().hash(&mut h);
        self.wrap_w.map(|w| f32::from(w).to_bits()).hash(&mut h);
        self.scale_factor.to_bits().hash(&mut h);
        h.finish()
    }

    fn to_owned_key(&self, text: SharedString) -> ShapedBlockKey {
        ShapedBlockKey {
            text,
            placeholder: self
                .placeholder
                .map(|(ph, col)| (ph.clone(), hsla_bits(*col))),
            runs: self.runs.iter().map(RunKey::from_run).collect(),
            font_family: self.spec.font_family.clone(),
            weight_bits: self.spec.weight.0.to_bits(),
            italic: self.spec.italic,
            spec_color_bits: hsla_bits(self.spec.color),
            font_size_bits: self.spec.size.to_bits(),
            line_height_bits: self.spec.line_height.to_bits(),
            wrap_w_bits: self.wrap_w.map(|w| f32::from(w).to_bits()),
            scale_bits: self.scale_factor.to_bits(),
        }
    }
}

#[derive(Clone, Debug, PartialEq, Eq)]
struct ShapedBlockKey {
    text: SharedString,
    placeholder: Option<(SharedString, [u32; 4])>,
    runs: Vec<RunKey>,
    font_family: SharedString,
    weight_bits: u32,
    italic: bool,
    spec_color_bits: [u32; 4],
    font_size_bits: u32,
    line_height_bits: u32,
    wrap_w_bits: Option<u32>,
    scale_bits: u32,
}

impl ShapedBlockKey {
    fn matches(&self, q: &ShapedLookup<'_>) -> bool {
        if self.wrap_w_bits != q.wrap_w.map(|w| f32::from(w).to_bits())
            || self.font_size_bits != q.spec.size.to_bits()
            || self.line_height_bits != q.spec.line_height.to_bits()
            || self.scale_bits != q.scale_factor.to_bits()
            || self.weight_bits != q.spec.weight.0.to_bits()
            || self.italic != q.spec.italic
            || self.spec_color_bits != hsla_bits(q.spec.color)
            || self.font_family.as_ref() != q.spec.font_family.as_ref()
            || self.runs.len() != q.runs.len()
            || self.text.as_ref() != q.text
        {
            return false;
        }
        let ph_eq = match (&self.placeholder, q.placeholder) {
            (None, None) => true,
            (Some((a, ac)), Some((b, bc))) => a.as_ref() == b.as_ref() && *ac == hsla_bits(*bc),
            _ => false,
        };
        if !ph_eq {
            return false;
        }
        self.runs
            .iter()
            .zip(q.runs.iter())
            .all(|(rk, sr)| rk.matches(sr))
    }
}

struct CacheEntry {
    key: ShapedBlockKey,
    shaped: Rc<ShapedBlock>,
    last_used: u64,
}

/// Bounded LRU store of shaped blocks shared across frames by [`super::view::EditorView`].
pub struct ShapedBlockLru {
    entries: HashMap<u64, CacheEntry>,
    capacity: usize,
    tick: u64,
}

impl ShapedBlockLru {
    pub fn new(capacity: usize) -> Self {
        let cap = capacity.max(1);
        Self {
            entries: HashMap::with_capacity(cap),
            capacity: cap,
            tick: 0,
        }
    }

    pub(super) fn get(&mut self, query: &ShapedLookup<'_>) -> Option<Rc<ShapedBlock>> {
        let hash = query.key_hash();
        let entry = self.entries.get_mut(&hash)?;
        if !entry.key.matches(query) {
            return None;
        }
        self.tick = self.tick.wrapping_add(1);
        entry.last_used = self.tick;
        Some(Rc::clone(&entry.shaped))
    }

    pub(super) fn insert(
        &mut self,
        query: &ShapedLookup<'_>,
        text: SharedString,
        shaped: Rc<ShapedBlock>,
    ) {
        let hash = query.key_hash();
        self.tick = self.tick.wrapping_add(1);
        let key = query.to_owned_key(text);
        self.entries.insert(
            hash,
            CacheEntry {
                key,
                shaped,
                last_used: self.tick,
            },
        );
        if self.entries.len() > self.capacity {
            self.evict_lru();
        }
    }

    fn evict_lru(&mut self) {
        // Evict down to ~87.5% capacity in one pass so eviction stays amortized O(1).
        let target = (self.capacity - (self.capacity / 8).max(1)).max(1);
        let to_remove = self.entries.len().saturating_sub(target);
        if to_remove == 0 {
            return;
        }
        let mut order: Vec<(u64, u64)> = self
            .entries
            .iter()
            .map(|(&h, e)| (e.last_used, h))
            .collect();
        order.sort_unstable_by_key(|&(used, _)| used);
        for (_, h) in order.into_iter().take(to_remove) {
            self.entries.remove(&h);
        }
    }

    #[cfg(test)]
    pub(super) fn len(&self) -> usize {
        self.entries.len()
    }
}

/// Shared handle to a cross-frame [`ShapedBlockLru`].
pub type ShapedBlockCache = Rc<RefCell<ShapedBlockLru>>;

pub fn new_shaped_block_cache() -> ShapedBlockCache {
    Rc::new(RefCell::new(ShapedBlockLru::new(
        DEFAULT_SHAPED_CACHE_CAPACITY,
    )))
}

#[inline]
fn hsla_bits(c: Hsla) -> [u32; 4] {
    [c.h.to_bits(), c.s.to_bits(), c.l.to_bits(), c.a.to_bits()]
}

/// Computes a targeted `(old_list_range, new_mid_count)` splice for `ListState` when the
/// document block count changes, preserving measured heights and scroll anchor for all
/// unchanged prefix/suffix blocks (list item 0 = top spacer, `1..=N` = blocks, `N+1` = bottom).
pub(super) fn compute_list_splice(
    prev_lines: Option<&[Line]>,
    new_lines: &[Line],
    list_item_count: usize,
) -> (Range<usize>, usize) {
    let wanted = new_lines.len().max(1) + 2;
    let Some(prev) = prev_lines else {
        return (0..list_item_count, wanted);
    };
    if prev.is_empty() || new_lines.is_empty() || prev.len() + 2 != list_item_count {
        return (0..list_item_count, wanted);
    }

    let min_len = prev.len().min(new_lines.len());
    let mut prefix = 0usize;
    while prefix < min_len
        && prev[prefix].range == new_lines[prefix].range
        && prev[prefix].kind == new_lines[prefix].kind
    {
        prefix += 1;
    }

    let max_suffix = min_len - prefix;
    let mut suffix = 0usize;
    if max_suffix > 0 {
        let delta = new_lines[new_lines.len() - 1].range.start as isize
            - prev[prev.len() - 1].range.start as isize;
        while suffix < max_suffix {
            let ol = &prev[prev.len() - 1 - suffix];
            let nl = &new_lines[new_lines.len() - 1 - suffix];
            if ol.kind == nl.kind
                && ol.range.len() == nl.range.len()
                && (nl.range.start as isize - ol.range.start as isize) == delta
            {
                suffix += 1;
            } else {
                break;
            }
        }
    }

    let old_start = 1 + prefix;
    let old_end = 1 + (prev.len() - suffix);
    let new_mid = new_lines.len() - prefix - suffix;
    (old_start..old_end, new_mid)
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::chrome;
    use gpui::{FontStyle, FontWeight, font, px};

    fn dummy_block(h: f32) -> Rc<ShapedBlock> {
        Rc::new(ShapedBlock {
            lines: Rc::from(Vec::new()),
            rows: Rc::from(Vec::new()),
            total_height: px(h),
        })
    }

    fn base_spec() -> TextSpec {
        TextSpec::from_palette(&chrome::THOUGHTBOX_DARK, chrome::MONO_FONT, 20.0, 32.0)
    }

    fn plain_run(len: usize, spec: &TextSpec) -> StyledRun {
        StyledRun {
            len,
            font: font(spec.font_family.clone()),
            color: spec.color,
            underline: None,
            strikethrough: None,
        }
    }

    #[test]
    fn cache_hits_on_identical_key_and_invalidates_on_every_visual_input() {
        let mut lru = ShapedBlockLru::new(16);
        let spec = base_spec();
        let text = SharedString::from("Hello Thoughtbox");
        let runs = vec![plain_run(text.len(), &spec)];
        let block = dummy_block(32.0);

        let q = ShapedLookup {
            text: text.as_ref(),
            placeholder: None,
            runs: &runs,
            spec: &spec,
            wrap_w: Some(px(640.0)),
            scale_factor: 2.0,
        };
        assert!(lru.get(&q).is_none());
        lru.insert(&q, text.clone(), Rc::clone(&block));

        // Identical lookup hits and returns the exact same Rc allocation.
        let hit = lru.get(&q).expect("identical key must hit");
        assert!(Rc::ptr_eq(&hit, &block));

        // 1. Text change misses.
        let mut q_text = ShapedLookup {
            text: "Hello Thoughtbox!",
            ..q
        };
        assert!(lru.get(&q_text).is_none());
        q_text.text = text.as_ref();
        assert!(lru.get(&q_text).is_some());

        // 2. Wrap width change misses.
        let q_width = ShapedLookup {
            wrap_w: Some(px(641.0)),
            ..q
        };
        assert!(lru.get(&q_width).is_none());

        // 3. Display scale factor change misses.
        let q_scale = ShapedLookup {
            scale_factor: 1.0,
            ..q
        };
        assert!(lru.get(&q_scale).is_none());

        // 4. Font size change misses.
        let mut spec_fs = spec.clone();
        spec_fs.size = 22.0;
        let q_fs = ShapedLookup {
            spec: &spec_fs,
            ..q
        };
        assert!(lru.get(&q_fs).is_none());

        // 5. Line height change misses.
        let mut spec_lh = spec.clone();
        spec_lh.line_height = 36.0;
        let q_lh = ShapedLookup {
            spec: &spec_lh,
            ..q
        };
        assert!(lru.get(&q_lh).is_none());

        // 5b. Strikethrough style change misses.
        let mut struck_runs = runs.clone();
        struck_runs[0].strikethrough = Some(StrikethroughStyle {
            thickness: px(1.0),
            color: Some(spec.color),
        });
        let q_strike = ShapedLookup {
            runs: &struck_runs,
            ..q
        };
        assert!(lru.get(&q_strike).is_none());

        // 6. Theme / color change misses.
        let light_theme = crate::prefs::THEMES
            .iter()
            .find(|t| t.kind == crate::prefs::ThemeKind::Light)
            .expect("bundled light theme exists");
        let light_palette = chrome::palette_from_theme(light_theme);
        let light_spec = TextSpec::from_palette(&light_palette, chrome::MONO_FONT, 20.0, 32.0);
        let light_runs = vec![plain_run(text.len(), &light_spec)];
        let q_theme = ShapedLookup {
            runs: &light_runs,
            spec: &light_spec,
            ..q
        };
        assert!(lru.get(&q_theme).is_none());

        // 7. Bold run change misses.
        let mut bold_runs = runs.clone();
        bold_runs[0].font.weight = FontWeight::BOLD;
        let q_bold = ShapedLookup {
            runs: &bold_runs,
            ..q
        };
        assert!(lru.get(&q_bold).is_none());

        // 8. Italic run change misses.
        let mut italic_runs = runs.clone();
        italic_runs[0].font.style = FontStyle::Italic;
        let q_italic = ShapedLookup {
            runs: &italic_runs,
            ..q
        };
        assert!(lru.get(&q_italic).is_none());

        // 9. Link underline change misses.
        let mut link_runs = runs.clone();
        link_runs[0].underline = Some(UnderlineStyle {
            thickness: px(1.5),
            color: Some(chrome::THOUGHTBOX_DARK.accent_hsla()),
            ..Default::default()
        });
        let q_link = ShapedLookup {
            runs: &link_runs,
            ..q
        };
        assert!(lru.get(&q_link).is_none());

        // 10. Ghost / Lab dim opacity change misses.
        let mut ghost_runs = runs.clone();
        ghost_runs[0].color = ghost_runs[0].color.opacity(0.11);
        let q_ghost = ShapedLookup {
            runs: &ghost_runs,
            ..q
        };
        assert!(lru.get(&q_ghost).is_none());

        // 11. Placeholder change misses.
        let ph = (SharedString::from("Write..."), spec.color.opacity(0.4));
        let q_ph = ShapedLookup {
            placeholder: Some(&ph),
            ..q
        };
        assert!(lru.get(&q_ph).is_none());
    }

    #[test]
    fn cache_evicts_least_recently_used_entries_when_over_capacity() {
        let mut lru = ShapedBlockLru::new(4);
        let spec = base_spec();

        let make_key = |i: usize| -> (SharedString, Vec<StyledRun>) {
            let t = SharedString::from(format!("Block {i}"));
            let r = vec![plain_run(t.len(), &spec)];
            (t, r)
        };

        let items: Vec<_> = (0..5).map(make_key).collect();
        for (text, runs) in items.iter().take(4) {
            let q = ShapedLookup {
                text: text.as_ref(),
                placeholder: None,
                runs,
                spec: &spec,
                wrap_w: Some(px(500.0)),
                scale_factor: 2.0,
            };
            lru.insert(&q, text.clone(), dummy_block(32.0));
        }
        assert_eq!(lru.len(), 4);

        // Touch item 0 so item 1 becomes least recently used.
        let q0 = ShapedLookup {
            text: items[0].0.as_ref(),
            placeholder: None,
            runs: &items[0].1,
            spec: &spec,
            wrap_w: Some(px(500.0)),
            scale_factor: 2.0,
        };
        assert!(lru.get(&q0).is_some());

        // Insert item 4 -> exceeds capacity 4, evicting item 1 (LRU) while retaining item 0.
        let q4 = ShapedLookup {
            text: items[4].0.as_ref(),
            placeholder: None,
            runs: &items[4].1,
            spec: &spec,
            wrap_w: Some(px(500.0)),
            scale_factor: 2.0,
        };
        lru.insert(&q4, items[4].0.clone(), dummy_block(32.0));
        assert!(lru.len() <= 4);
        assert!(lru.get(&q0).is_some(), "recently touched item 0 must stay");
        assert!(lru.get(&q4).is_some(), "newly inserted item 4 must stay");

        let q1 = ShapedLookup {
            text: items[1].0.as_ref(),
            placeholder: None,
            runs: &items[1].1,
            spec: &spec,
            wrap_w: Some(px(500.0)),
            scale_factor: 2.0,
        };
        assert!(
            lru.get(&q1).is_none(),
            "least recently used item 1 must be evicted"
        );
    }

    #[test]
    fn targeted_list_splice_preserves_unchanged_prefix_and_suffix_blocks() {
        use editor::LineKind;

        let mk = |r: Range<usize>| Line {
            range: r,
            kind: LineKind::Paragraph,
            group: None,
        };
        let prev = vec![mk(0..10), mk(11..25), mk(26..40), mk(41..55)];
        // Splitting block 1 ("11..25") into two blocks ("11..18", "19..26"), shifting suffix by +1.
        let next = vec![mk(0..10), mk(11..18), mk(19..26), mk(27..41), mk(42..56)];
        // List items: [top_spacer, b0, b1, b2, b3, bottom_spacer] -> len = 6.
        let (old_range, new_count) = compute_list_splice(Some(&prev), &next, 6);
        assert_eq!(
            old_range,
            2..3,
            "only split block 1 (list item 2) should splice"
        );
        assert_eq!(new_count, 2);
        assert_eq!(6 - old_range.len() + new_count, next.len() + 2);

        // Merging block 1 and 2 back together -> splices list items 2..4 into 1.
        let (merge_range, merge_count) = compute_list_splice(Some(&next), &prev, 7);
        assert_eq!(merge_range, 2..4);
        assert_eq!(merge_count, 1);
        assert_eq!(7 - merge_range.len() + merge_count, prev.len() + 2);
    }

    #[gpui::test]
    fn mouse_move_over_plain_prose_skips_redraw_while_alt_and_link_hover_notify(
        cx: &mut gpui::TestAppContext,
    ) {
        use crate::editor_view::{EditorView, EditorViewOptions};
        use editor::Editor;
        use gpui::{
            AppContext, Modifiers, MouseMoveEvent, VisualTestContext, WindowBounds, WindowOptions,
            bounds, point, px, size,
        };

        let md = "Plain prose line with no marks at all here.\n\nVisit [Thoughtbox](https://thoughtbox.app) and try quick words.";
        let mut doc = Editor::decode(md);
        let quick_start = doc.text().find("quick").expect("alt word present");
        doc.select(quick_start..quick_start + "quick".len());
        let vid = doc.create_group().expect("word group created");
        doc.add_variant(&vid, "fast").expect("second variant added");
        doc.select(0..0);
        assert_eq!(doc.alternatives().len(), 1, "one multi-variant alt group");
        let opts = EditorViewOptions::default();

        let handle = cx
            .update(|app_cx| {
                app_cx.open_window(
                    WindowOptions {
                        window_bounds: Some(WindowBounds::Windowed(bounds(
                            point(px(0.0), px(0.0)),
                            size(px(1000.0), px(700.0)),
                        ))),
                        ..Default::default()
                    },
                    |_w, cx| cx.new(|cx| EditorView::new(doc, opts, cx)),
                )
            })
            .expect("editor test window opens");
        let mut vcx = VisualTestContext::from_window(handle.into(), cx);
        vcx.run_until_parked();

        let (plain_line, link_bounds, alt_bounds) = handle
            .update(&mut vcx, |ed, _w, _cx| {
                let lines = ed.visible_lines();
                assert!(lines.len() >= 2, "expected at least 2 visible lines");
                let text = ed.doc().text();
                let link_start = text.find("Thoughtbox").expect("link text present");
                let link_rect = ed
                    .text_bounds(link_start..link_start + "Thoughtbox".len())
                    .expect("link bounds present");
                let alt_start = text.find("fast").expect("alt word present");
                let alt_rect = ed
                    .text_bounds(alt_start..alt_start + "fast".len())
                    .expect("alt bounds present");
                (lines[0], link_rect, alt_rect)
            })
            .expect("window alive");

        let before_plain = handle
            .update(&mut vcx, |ed, _, _| ed.render_count)
            .expect("window alive");

        // Sweep across 30 positions on the plain prose line: ZERO redundant renders!
        let plain_y = plain_line.origin.y + plain_line.size.height * 0.5;
        for step in 0..30 {
            vcx.simulate_event(MouseMoveEvent {
                position: point(plain_line.origin.x + px(4.0 + step as f32 * 8.0), plain_y),
                pressed_button: None,
                modifiers: Modifiers::none(),
            });
            vcx.run_until_parked();
        }
        let (after_plain, last_hover) = handle
            .update(&mut vcx, |ed, _, _| (ed.render_count, ed.hover))
            .expect("window alive");
        assert_eq!(
            after_plain, before_plain,
            "sweeping across plain prose must trigger 0 redraws (was {before_plain} -> {after_plain})"
        );
        assert!(
            last_hover.is_some(),
            "hover byte offset must still stay updated without redrawing"
        );

        // Moving onto the inline link MUST update hovered_link and trigger a redraw.
        let link_mid = point(
            link_bounds.origin.x + link_bounds.size.width * 0.5,
            link_bounds.origin.y + link_bounds.size.height * 0.5,
        );
        vcx.simulate_event(MouseMoveEvent {
            position: link_mid,
            pressed_button: None,
            modifiers: Modifiers::none(),
        });
        vcx.run_until_parked();
        let (after_link, hovered_href) = handle
            .update(&mut vcx, |ed, _, _| {
                (ed.render_count, ed.hovered_link().map(|l| l.href.clone()))
            })
            .expect("window alive");
        assert!(
            after_link > after_plain,
            "moving onto a link must trigger a redraw"
        );
        assert_eq!(hovered_href.as_deref(), Some("https://thoughtbox.app"));

        // Moving onto the inline alternative ("quick") MUST clear link, trigger redraw, and
        // subsequent moves WITHIN the same alternative word must NOT trigger extra redraws.
        let alt_y = alt_bounds.origin.y + alt_bounds.size.height * 0.5;
        vcx.simulate_event(MouseMoveEvent {
            position: point(alt_bounds.origin.x + px(2.0), alt_y),
            pressed_button: None,
            modifiers: Modifiers::none(),
        });
        vcx.run_until_parked();
        let (after_alt_enter, hovered_href_after) = handle
            .update(&mut vcx, |ed, _, _| {
                (ed.render_count, ed.hovered_link().map(|l| l.href.clone()))
            })
            .expect("window alive");
        assert!(
            after_alt_enter > after_link,
            "entering an alternative group must trigger a redraw"
        );
        assert_eq!(hovered_href_after, None);

        // Moving inside the same alternative word ("quick") does not redraw.
        vcx.simulate_event(MouseMoveEvent {
            position: point(alt_bounds.origin.x + alt_bounds.size.width * 0.6, alt_y),
            pressed_button: None,
            modifiers: Modifiers::none(),
        });
        vcx.run_until_parked();
        let after_alt_inside = handle
            .update(&mut vcx, |ed, _, _| ed.render_count)
            .expect("window alive");
        assert_eq!(
            after_alt_inside, after_alt_enter,
            "moving within the same alternative group must not trigger redundant redraws"
        );

        // Moving off the alternative back onto plain prose MUST trigger a redraw (clears tint).
        vcx.simulate_event(MouseMoveEvent {
            position: point(plain_line.origin.x + px(12.0), plain_y),
            pressed_button: None,
            modifiers: Modifiers::none(),
        });
        vcx.run_until_parked();
        let after_alt_exit = handle
            .update(&mut vcx, |ed, _, _| ed.render_count)
            .expect("window alive");
        assert!(
            after_alt_exit > after_alt_inside,
            "leaving an alternative group must trigger a redraw to clear hover tint"
        );
    }

    #[gpui::test]
    fn editor_view_400_paragraphs_isolated_perf_and_invalidation(cx: &mut gpui::TestAppContext) {
        use std::time::{Duration, Instant};

        use crate::editor_view::{EditorView, EditorViewOptions};
        use editor::Editor;
        use gpui::{
            AppContext, Modifiers, MouseButton, MouseDownEvent, MouseMoveEvent, MouseUpEvent,
            ScrollDelta, ScrollEvent, ScrollSource, TouchPhase, VisualTestContext, WindowBounds,
            WindowOptions, bounds, point, px, size,
        };

        let mut md = String::with_capacity(400 * 240);
        for i in 1..=400 {
            if i % 25 == 1 {
                md.push_str(&format!("# Section {i} Writing Notes\n\n"));
            }
            md.push_str(&format!(
                "Paragraph {i:03} explores **careful prose** with *subtle cadence*, `inline code`, \
and a [Thoughtbox](https://thoughtbox.app/docs/{i}) reference so wrapping, run building, \
and layout caching exercise real typography across multiple wrapped visual rows.\n\n"
            ));
        }

        let doc = Editor::decode(&md);
        let opts = EditorViewOptions {
            prefs: crate::prefs::Prefs {
                blink_caret: true,
                ..Default::default()
            },
            ..Default::default()
        };

        let t_open = Instant::now();
        let handle = cx
            .update(|app_cx| {
                app_cx.open_window(
                    WindowOptions {
                        window_bounds: Some(WindowBounds::Windowed(bounds(
                            point(px(0.0), px(0.0)),
                            size(px(1280.0), px(807.0)),
                        ))),
                        ..Default::default()
                    },
                    |_w, cx| cx.new(|cx| EditorView::new(doc, opts, cx)),
                )
            })
            .expect("editor window opens");
        let mut vcx = VisualTestContext::from_window(handle.into(), cx);
        vcx.run_until_parked();
        let open_ms = t_open.elapsed().as_secs_f64() * 1000.0;

        let line0 = handle
            .update(&mut vcx, |ed, _, _| ed.visible_lines()[1])
            .expect("window alive");
        let line_y = line0.origin.y + line0.size.height * 0.5;
        let click_pos = point(line0.origin.x + px(4.0), line_y);
        vcx.simulate_event(MouseDownEvent {
            position: click_pos,
            modifiers: Modifiers::none(),
            button: MouseButton::Left,
            click_count: 1,
            first_mouse: false,
        });
        vcx.simulate_event(MouseUpEvent {
            position: click_pos,
            modifiers: Modifiers::none(),
            button: MouseButton::Left,
            click_count: 1,
        });
        vcx.run_until_parked();

        // 40 blink ticks directly on EditorView (no Workspace chrome).
        let t_blink = Instant::now();
        let renders_before_blink = handle
            .update(&mut vcx, |ed, _, _| ed.render_count)
            .expect("alive");
        for _ in 0..40 {
            vcx.cx
                .background_executor
                .advance_clock(Duration::from_millis(530));
            vcx.run_until_parked();
        }
        let blink_ms = t_blink.elapsed().as_secs_f64() * 1000.0;
        let renders_after_blink = handle
            .update(&mut vcx, |ed, _, _| ed.render_count)
            .expect("alive");
        assert!(renders_after_blink > renders_before_blink);

        // 160 mouse moves across plain prose on line 0.
        let t_hover = Instant::now();
        let renders_before_hover = handle
            .update(&mut vcx, |ed, _, _| ed.render_count)
            .expect("alive");
        for step in 0..160 {
            let x = line0.origin.x + px(6.0 + (step % 40) as f32 * 4.0);
            vcx.simulate_event(MouseMoveEvent {
                position: point(x, line_y),
                pressed_button: None,
                modifiers: Modifiers::none(),
            });
            vcx.run_until_parked();
        }
        let hover_ms = t_hover.elapsed().as_secs_f64() * 1000.0;
        let renders_after_hover = handle
            .update(&mut vcx, |ed, _, _| ed.render_count)
            .expect("alive");
        assert_eq!(
            renders_after_hover, renders_before_hover,
            "160 mouse moves over plain prose must trigger 0 redraws"
        );

        // 20 typing frames directly on EditorView.
        let t_type = Instant::now();
        for ch in "abcdefghijklmnopqrst".chars() {
            vcx.simulate_input(&ch.to_string());
        }
        let type_ms = t_type.elapsed().as_secs_f64() * 1000.0;

        // 20 scroll steps (10 down, 10 back up).
        let t_scroll = Instant::now();
        for dir in [-120.0_f32, 120.0_f32] {
            for _ in 0..10 {
                vcx.simulate_event(ScrollEvent {
                    position: point(px(640.0), px(400.0)),
                    delta: ScrollDelta::Pixels(point(px(0.0), px(dir))),
                    modifiers: Modifiers::none(),
                    touch_phase: TouchPhase::Moved,
                    source: ScrollSource::Pointer,
                });
                vcx.run_until_parked();
            }
        }
        let scroll_ms = t_scroll.elapsed().as_secs_f64() * 1000.0;

        eprintln!(
            "PERF_EDITOR_400P: open={open_ms:.2}ms | 40x_blink={blink_ms:.2}ms (renders={}) | 160x_hover={hover_ms:.2}ms (renders=0) | 20x_type={type_ms:.2}ms | 20x_scroll={scroll_ms:.2}ms",
            renders_after_blink - renders_before_blink
        );
    }
}
