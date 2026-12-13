//! Selection-preserving link target and mutation planning.

use super::*;

impl Editor {
    /// Finds the full link at the caret, or the selection/word for a new link.
    pub fn link_target(&self) -> Option<(Range<usize>, Option<String>)> {
        let (start, end) = self.ordered();
        if start.block != end.block {
            return None;
        }
        let range = self.selection();
        let mut at = self.block_start(start.block);
        for run in &self.blocks[start.block].runs {
            let run_end = at + run.text.len();
            if run.href.is_some()
                && at <= range.start
                && range.end <= run_end
                && range.start < run_end
            {
                return Some((at..run_end, run.href.clone()));
            }
            at = run_end;
        }
        let range = if range.is_empty() {
            self.word_range_at(range.start)
        } else {
            range
        };
        (!range.is_empty()).then_some((range, None))
    }

    /// Links the selection or word while keeping the exact anchor and head.
    pub fn set_link(&mut self, href: Option<&str>) -> bool {
        let Some((range, _)) = self.link_target() else {
            return false;
        };
        let start = self.pos_of(range.start);
        let end = self.pos_of(range.end);
        let href = match href {
            Some(h) => match crate::links::normalize_link_href(h, true) {
                Some(ok) => Some(ok),
                None => return false,
            },
            None => None,
        };
        let (anchor, head) = (self.anchor, self.head);
        self.change(None, true, |d| {
            d.blocks = blocks::set_link(&d.blocks, start, end, href.as_deref());
            d.selection = Some((anchor, head));
        })
    }

    pub fn ghost_will_revive(&self) -> Option<bool> {
        let (start, end) = self.ordered();
        blocks::ghost_plan(&self.blocks, start, end).map(|(revives, _)| revives)
    }
}
