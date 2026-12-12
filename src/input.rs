use super::*;

fn bytes(s: &str, r: Range<usize>) -> Range<usize> {
    let convert = |n| {
        let mut units = 0;
        for (i, c) in s.char_indices() {
            units += c.len_utf16();
            if units > n {
                return i;
            }
        }
        s.len()
    };
    convert(r.start)..convert(r.end.max(r.start))
}

fn units(s: &str, r: Range<usize>) -> Range<usize> {
    let convert = |i| s[..s.floor_char_boundary(i)].encode_utf16().count();
    convert(r.start)..convert(r.end)
}

impl Page {
    pub fn replace(&mut self, range: Option<Range<usize>>, s: &str) {
        let marked = self.mark.take();
        if let Some(r) = range.map(|r| bytes(self.doc.text(), r)).or(marked) {
            self.doc.select(r);
        }
        self.doc.insert(s);
        self.anchor = None;
        self.hover = None;
        self.after_edit();
    }
}

impl EntityInputHandler for Page {
    fn text_for_range(
        &mut self,
        r: Range<usize>,
        actual: &mut Option<Range<usize>>,
        _: &mut Window,
        _: &mut Context<Self>,
    ) -> Option<String> {
        let s = self.doc.text();
        let r = bytes(s, r);
        *actual = Some(units(s, r.clone()));
        Some(s[r].to_owned())
    }

    fn text_length_utf16(&mut self, _: &mut Window, _: &mut Context<Self>) -> Option<usize> {
        Some(self.doc.text().encode_utf16().count())
    }

    fn selected_text_range(
        &mut self,
        _: bool,
        _: &mut Window,
        _: &mut Context<Self>,
    ) -> Option<UTF16Selection> {
        Some(UTF16Selection {
            range: units(self.doc.text(), self.doc.selection()),
            reversed: self.anchor == Some(self.doc.selection().end),
        })
    }

    fn marked_text_range(&self, _: &mut Window, _: &mut Context<Self>) -> Option<Range<usize>> {
        self.mark.clone().map(|r| units(self.doc.text(), r))
    }

    fn unmark_text(&mut self, _: &mut Window, _: &mut Context<Self>) {
        self.mark = None;
    }

    fn replace_text_in_range(
        &mut self,
        r: Option<Range<usize>>,
        s: &str,
        _: &mut Window,
        cx: &mut Context<Self>,
    ) {
        if matches!(
            self.doc.vim_mode(),
            editor::VimMode::Normal | editor::VimMode::Visual | editor::VimMode::VisualLine
        ) {
            return;
        }
        self.replace(r, s);
        cx.notify();
    }

    fn replace_and_mark_text_in_range(
        &mut self,
        r: Option<Range<usize>>,
        s: &str,
        sel: Option<Range<usize>>,
        _: &mut Window,
        cx: &mut Context<Self>,
    ) {
        if matches!(
            self.doc.vim_mode(),
            editor::VimMode::Normal | editor::VimMode::Visual | editor::VimMode::VisualLine
        ) {
            return;
        }
        self.replace(r, s);
        let end = self.doc.selection().end;
        let start = end.saturating_sub(s.len());
        self.mark = (!s.is_empty()).then_some(start..end);
        if let Some(sel) = sel {
            let r = bytes(s, sel);
            self.doc.select(start + r.start..start + r.end);
        }
        cx.notify();
    }

    fn bounds_for_range(
        &mut self,
        r: Range<usize>,
        _: Bounds<Pixels>,
        _: &mut Window,
        _: &mut Context<Self>,
    ) -> Option<Bounds<Pixels>> {
        let r = bytes(self.doc.text(), r);
        let p = self.position(r.start)?;
        let end = self.position(r.end)?;
        Some(Bounds::new(
            p,
            size((end.x - p.x).max(px(1.0)), px(self.prefs.font_size * 1.6)),
        ))
    }

    fn character_index_for_point(
        &mut self,
        p: Point<Pixels>,
        _: &mut Window,
        _: &mut Context<Self>,
    ) -> Option<usize> {
        let i = self.hit(p);
        Some(units(self.doc.text(), i..i).start)
    }
}

#[cfg(test)]
mod tests {
    use super::{bytes, units};

    #[test]
    fn native_ranges() {
        let s = "a🐈é";
        assert_eq!(bytes(s, 1..3), 1..5);
        assert_eq!(units(s, 5..7), 3..4);
        assert_eq!(bytes(s, 2..100), 1..7);
    }
}
