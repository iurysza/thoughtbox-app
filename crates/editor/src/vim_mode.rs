//! Vim mode state machine and Normal/Visual key dispatch on [`Editor`].

use super::*;

impl Editor {
    pub fn vim_mode(&self) -> VimMode {
        self.mode
    }

    /// Turns Vim mode on (in normal mode) or off.
    pub fn set_vim(&mut self, on: bool) {
        if on == (self.mode != VimMode::Off) {
            return;
        }
        self.vim = VimState::default();
        self.goal = None;
        self.goal_x = None;
        if on {
            self.mode = VimMode::Insert;
            self.enter_normal(false);
        } else {
            self.mode = VimMode::Off;
        }
    }

    /// The count and operator typed so far, as the mode indicator shows them.
    pub fn vim_pending(&self) -> String {
        let op = match self.vim.pending_op {
            Some(Operator::Delete) => "d",
            Some(Operator::Change) => "c",
            Some(Operator::Yank) => "y",
            None => "",
        };
        let g = if self.vim.pending_g { "g" } else { "" };
        let r = if self.vim.pending_r { "r" } else { "" };
        format!("{}{op}{}{g}{r}", self.vim.op_count, self.vim.count)
    }

    /// The text in the Vim register, and whether it is whole lines.
    pub fn vim_register(&self) -> Option<(&str, bool)> {
        self.register
            .as_ref()
            .map(|r| (r.text.as_str(), r.linewise))
    }

    pub(super) fn enter_normal(&mut self, step_back: bool) {
        self.goal = None;
        self.goal_x = None;
        let (s, e) = self.ordered();
        let target = if step_back && s == e && s.offset > 0 {
            Pos::new(
                s.block,
                vim::prev_grapheme_offset(&self.blocks[s.block].text(), s.offset, 1),
            )
        } else {
            s
        };
        let at = vim::clamp_normal(&self.blocks, target);
        self.anchor = at;
        self.head = at;
        if self.mode == VimMode::Insert {
            self.history.break_group();
        }
        self.mode = VimMode::Normal;
        self.clear_pending();
    }

    fn enter_insert(&mut self, at: Option<Pos>) {
        self.goal = None;
        self.goal_x = None;
        if let Some(at) = at {
            let at = self.clamp(at);
            self.anchor = at;
            self.head = at;
        }
        if self.mode != VimMode::Insert {
            self.history.break_group();
        }
        self.mode = VimMode::Insert;
        self.clear_pending();
    }

    pub(super) fn clear_pending(&mut self) {
        self.vim.count.clear();
        self.vim.op_count.clear();
        self.vim.pending_op = None;
        self.vim.pending_g = false;
        self.vim.pending_r = false;
    }

    fn record_yank(&mut self, range: VimRange, reg: &Register) {
        let byte_range = match range {
            VimRange::Line { from, to } => {
                let last = self.blocks.len().saturating_sub(1);
                let from = from.min(last);
                let to = to.clamp(from, last);
                self.starts[from]..(self.starts[to] + self.blocks[to].len())
            }
            VimRange::Char { start, end } => self.offset_of(start)..self.offset_of(end),
        };
        self.last_yank = Some(YankEvent {
            range: byte_range,
            text: reg.text.clone(),
            linewise: reg.linewise,
        });
    }

    fn parse_count(s: &str) -> Option<usize> {
        s.parse::<usize>().ok()
    }

    fn consume_count(&mut self) -> Option<usize> {
        let n = Self::parse_count(&self.vim.count);
        self.clear_pending();
        n
    }

    fn effective_count(&mut self) -> Option<usize> {
        let a = Self::parse_count(&self.vim.op_count);
        let b = Self::parse_count(&self.vim.count);
        self.clear_pending();
        match (a, b) {
            (None, None) => None,
            (a, b) => Some(a.unwrap_or(1) * b.unwrap_or(1)),
        }
    }

    fn current_pos(&self) -> Pos {
        match self.mode {
            VimMode::Visual | VimMode::VisualLine => {
                vim::clamp_normal(&self.blocks, self.vim.cursor)
            }
            _ => vim::clamp_normal(&self.blocks, self.ordered().0),
        }
    }

    fn visual_range(&self) -> VimRange {
        vim::visual_range(
            &self.blocks,
            self.vim.anchor,
            self.vim.cursor,
            self.mode == VimMode::VisualLine,
        )
    }

    pub(super) fn visual_span(&self) -> (Pos, Pos) {
        vim::range_span(&self.blocks, self.visual_range())
    }

    pub(super) fn paint_visual(&mut self) {
        let (s, e) = self.visual_span();
        self.anchor = s;
        self.head = e;
    }

    fn move_to(&mut self, pos: Pos) {
        let pos = self.clamp(pos);
        self.anchor = pos;
        self.head = pos;
    }

    pub(super) fn exit_visual(&mut self, collapse: bool) {
        let at = vim::clamp_normal(&self.blocks, self.vim.cursor);
        self.mode = VimMode::Normal;
        self.clear_pending();
        if collapse {
            self.move_to(at);
        }
    }

    fn toggle_visual(&mut self, linewise: bool) {
        if self.cancel_pending_op() {
            return;
        }
        self.consume_count();
        let wanted = if linewise {
            VimMode::VisualLine
        } else {
            VimMode::Visual
        };
        match self.mode {
            m if m == wanted => self.exit_visual(true),
            VimMode::Visual | VimMode::VisualLine => {
                self.mode = wanted;
                self.paint_visual();
            }
            _ => {
                let at = self.current_pos();
                self.vim.anchor = at;
                self.vim.cursor = at;
                self.mode = wanted;
                self.paint_visual();
            }
        }
    }

    fn cancel_pending_op(&mut self) -> bool {
        if self.mode != VimMode::Normal || self.vim.pending_op.is_none() {
            return false;
        }
        self.clear_pending();
        true
    }

    fn change_blocks(&mut self, blocks: Vec<Block>, caret: Pos, groups: Option<Groups>) -> bool {
        self.change(None, true, |d| {
            d.blocks = blocks;
            if let Some(g) = groups {
                d.groups = g;
            }
            d.selection = Some((caret, caret));
        })
    }

    fn run_operator_on_range(&mut self, op: Operator, range: Option<VimRange>) {
        let Some(range) = range else { return };
        if op == Operator::Yank {
            let reg = vim::yank_range(&self.blocks, range, Some(&self.groups));
            self.record_yank(range, &reg);
            self.register = Some(reg);
            let start = match range {
                VimRange::Line { from, .. } => {
                    Pos::new(from, vim::first_non_blank(&self.blocks[from].text()))
                }
                VimRange::Char { start, .. } => start,
            };
            let at = vim::clamp_normal(&self.blocks, start);
            self.move_to(at);
            return;
        }
        let for_change = op == Operator::Change;
        let edit = vim::delete_motion_range(&self.blocks, range, for_change, Some(&self.groups));
        self.register = edit.register;
        self.goal = None;
        self.goal_x = None;
        self.change_blocks(edit.blocks, edit.caret, None);
        if for_change {
            self.enter_insert(None);
        }
    }

    fn run_motion(&mut self, motion: Motion) {
        self.goal_x = None;
        if matches!(self.mode, VimMode::Visual | VimMode::VisualLine) {
            let n = self.consume_count();
            let vertical = matches!(motion, Motion::Down | Motion::Up);
            let (pos, goal) = vim::apply_motion(
                &self.blocks,
                self.current_pos(),
                motion,
                n,
                if vertical { self.goal } else { None },
            );
            self.goal = Some(goal);
            self.vim.cursor = pos;
            self.paint_visual();
            return;
        }
        let pos = self.current_pos();
        if let Some(op) = self.vim.pending_op {
            let n = self.effective_count();
            let range = vim::operator_range(&self.blocks, pos, motion, n, op);
            self.run_operator_on_range(op, range);
            return;
        }
        let n = self.consume_count();
        let keep = matches!(motion, Motion::Down | Motion::Up);
        let (moved, goal) = vim::apply_motion(
            &self.blocks,
            pos,
            motion,
            n,
            if keep { self.goal } else { None },
        );
        self.goal = Some(goal);
        self.move_to(moved);
    }

    fn run_operator(&mut self, op: Operator) {
        if matches!(self.mode, VimMode::Visual | VimMode::VisualLine) {
            let range = self.visual_range();
            self.mode = VimMode::Normal;
            self.clear_pending();
            self.run_operator_on_range(op, Some(range));
            return;
        }
        match self.vim.pending_op {
            Some(pending) if pending == op => {
                let n = self.effective_count().unwrap_or(1);
                let pos = self.current_pos();
                let to = (pos.block + n - 1).min(self.blocks.len() - 1);
                if op == Operator::Yank {
                    let range = VimRange::Line {
                        from: pos.block,
                        to,
                    };
                    let reg = vim::yank_range(&self.blocks, range, Some(&self.groups));
                    self.record_yank(range, &reg);
                    self.register = Some(reg);
                } else {
                    let for_change = op == Operator::Change;
                    if for_change && n == 1 && self.blocks[pos.block].kind.is_table() {
                        let cell = crate::table::cell_bounds_at(
                            &self.blocks[pos.block].text(),
                            pos.offset,
                        );
                        let range = VimRange::Char {
                            start: Pos::new(pos.block, cell.start),
                            end: Pos::new(pos.block, cell.end),
                        };
                        self.run_operator_on_range(Operator::Change, Some(range));
                        return;
                    }
                    let edit = vim::delete_lines(
                        &self.blocks,
                        pos.block,
                        to,
                        for_change,
                        Some(&self.groups),
                    );
                    self.register = edit.register;
                    self.goal = None;
                    self.goal_x = None;
                    self.change_blocks(edit.blocks, edit.caret, None);
                    if for_change {
                        self.enter_insert(None);
                    }
                }
            }
            Some(_) => self.clear_pending(),
            None => {
                self.vim.op_count = std::mem::take(&mut self.vim.count);
                self.vim.pending_op = Some(op);
                self.vim.pending_g = false;
            }
        }
    }

    fn run_edit(&mut self) -> Option<(Pos, usize)> {
        if self.cancel_pending_op() {
            return None;
        }
        let n = self.consume_count().unwrap_or(1);
        Some((self.current_pos(), n))
    }

    /// `gj`/`gk`, and `j`/`k` when they follow wrapped lines. Operators and Visual Line mode
    /// keep whole lines, as in the original.
    fn run_wrapped(&mut self, down: bool, layout: Option<&mut dyn VimLayout>) {
        if self.vim.pending_op.is_some() || self.mode == VimMode::VisualLine {
            self.run_motion(if down { Motion::Down } else { Motion::Up });
            return;
        }
        let n = self.consume_count();
        self.wrapped_move(down, n, layout);
    }

    /// `Ctrl+D` / `Ctrl+U`: half a page of wrapped lines down or up, times the count.
    fn run_page(&mut self, down: bool, layout: Option<&mut dyn VimLayout>) {
        if self.cancel_pending_op() {
            return;
        }
        let n = self.consume_count().unwrap_or(1);
        let half = layout
            .as_ref()
            .map_or(self.half_page, |l| l.half_page_lines())
            .max(1);
        self.wrapped_move(down, Some(half.saturating_mul(n)), layout);
    }

    fn wrapped_move(&mut self, down: bool, n: Option<usize>, layout: Option<&mut dyn VimLayout>) {
        let goal = self.goal_x.or(match self.goal {
            Some(None) => Some(f32::INFINITY),
            _ => None,
        });
        let from = self.current_pos();
        let blocks = &self.blocks;
        let (pos, x) = match layout {
            Some(layout) => {
                vim::apply_visual_vertical_motion(blocks, from, down, n, goal, &mut |b| {
                    layout.block_lines(b)
                })
            }
            None => vim::apply_visual_vertical_motion(blocks, from, down, n, goal, &mut |b| {
                vim::logical_lines(&blocks[b])
            }),
        };
        self.goal_x = Some(x);
        if matches!(self.mode, VimMode::Visual | VimMode::VisualLine) {
            self.vim.cursor = pos;
            self.paint_visual();
        } else {
            self.move_to(pos);
        }
    }

    /// The count typed so far in Vim normal or visual mode (operator count times motion
    /// count), without using it up. The app reads it before a wrapped-line move of its own.
    pub fn vim_count(&self) -> Option<usize> {
        let a = Self::parse_count(&self.vim.op_count);
        let b = Self::parse_count(&self.vim.count);
        match (a, b) {
            (None, None) => None,
            (a, b) => Some(a.unwrap_or(1) * b.unwrap_or(1)),
        }
    }

    /// Moves the Vim cursor to `byte` in `text()` as a vertical motion would, for an app that
    /// measures wrapped lines itself: it uses up the count, extends a visual selection, and
    /// with a pending operator (`dj`, `yk`) acts on the whole lines from the cursor to there.
    /// Outside normal and visual mode it moves the caret. The kept column stays as it was, so
    /// the app keeps its own x for a run of moves.
    pub fn vim_move_to_byte(&mut self, byte: usize) -> bool {
        let at = self.pos_of(byte);
        match self.mode {
            VimMode::Off | VimMode::Insert => {
                self.history.break_group();
                self.move_to(at);
            }
            VimMode::Visual | VimMode::VisualLine => {
                self.consume_count();
                self.vim.cursor = vim::clamp_normal(&self.blocks, at);
                self.paint_visual();
            }
            VimMode::Normal => {
                let target = vim::clamp_normal(&self.blocks, at);
                if let Some(op) = self.vim.pending_op {
                    self.effective_count();
                    let from = self.current_pos().block;
                    let range = VimRange::Line {
                        from: from.min(target.block),
                        to: from.max(target.block),
                    };
                    self.run_operator_on_range(op, Some(range));
                } else {
                    self.consume_count();
                    self.move_to(target);
                }
            }
        }
        true
    }

    pub(super) fn normal_key(
        &mut self,
        k: Keys,
        name: &str,
        layout: Option<&mut dyn VimLayout>,
    ) -> bool {
        let visual = matches!(self.mode, VimMode::Visual | VimMode::VisualLine);
        let plain = !k.ctrl && !k.cmd && !k.alt;
        let is_escape =
            (name == "Escape" && plain) || (k.ctrl && !k.cmd && !k.alt && !k.shift && name == "[");

        // Pending `r<c>` replacement char (handled BEFORE counts so `r3` replaces with `'3'`).
        if self.vim.pending_r {
            if is_escape {
                self.clear_pending();
                return true;
            }
            if plain {
                let repl = if name == "Space" {
                    Some(" ")
                } else if name.chars().count() == 1 {
                    Some(name)
                } else {
                    None
                };
                if let Some(ch) = repl {
                    if visual {
                        let range = self.visual_range();
                        self.mode = VimMode::Normal;
                        self.clear_pending();
                        if let Some(edit) =
                            crate::vim_ops::replace_visual_chars(&self.blocks, range, ch)
                        {
                            self.goal = None;
                            self.goal_x = None;
                            self.change_blocks(edit.blocks, edit.caret, None);
                        }
                    } else {
                        let n = self.consume_count().unwrap_or(1);
                        let pos = self.current_pos();
                        if let Some(edit) = crate::vim_ops::replace_chars(&self.blocks, pos, n, ch)
                        {
                            self.goal = None;
                            self.goal_x = None;
                            self.change_blocks(edit.blocks, edit.caret, None);
                        }
                    }
                    return true;
                }
            }
            self.clear_pending();
            return true;
        }

        // Counts.
        if plain && name.len() == 1 {
            let ch = name.as_bytes()[0];
            if (b'1'..=b'9').contains(&ch) || (ch == b'0' && !self.vim.count.is_empty()) {
                if self.vim.count.len() < 4 {
                    self.vim.count.push(ch as char);
                }
                return true;
            }
        }
        if self.vim.pending_g {
            self.vim.pending_g = false;
            if plain && name == "g" {
                self.run_motion(Motion::Top);
                return true;
            }
            if plain && (name == "j" || name == "k") {
                self.run_wrapped(name == "j", layout);
                return true;
            }
            if plain && name == "d" {
                self.pending_open_link = self.link_href_at_caret();
                self.clear_pending();
                return true;
            }
            self.clear_pending();
            return true;
        }
        if k.ctrl && !k.shift && !k.cmd && !k.alt && (name == "d" || name == "u") {
            self.run_page(name == "d", layout);
            return true;
        }
        if plain && (name == "j" || name == "k") && layout.as_ref().is_some_and(|l| l.wrapped_jk())
        {
            self.run_wrapped(name == "j", layout);
            return true;
        }
        let motion = if plain {
            match name {
                "h" | "Left" => Some(Motion::Left),
                "j" | "Down" => Some(Motion::Down),
                "k" | "Up" => Some(Motion::Up),
                "l" | "Right" => Some(Motion::Right),
                "w" => Some(Motion::WordForward),
                "b" => Some(Motion::WordBackward),
                "e" => Some(Motion::WordEnd),
                "W" => Some(Motion::BigWordForward),
                "B" => Some(Motion::BigWordBackward),
                "E" => Some(Motion::BigWordEnd),
                "}" => Some(Motion::ParagraphForward),
                "{" => Some(Motion::ParagraphBackward),
                "0" | "Home" => Some(Motion::LineStart),
                "^" => Some(Motion::FirstNonBlank),
                "$" | "End" => Some(Motion::LineEnd),
                "G" => Some(Motion::Bottom),
                _ => None,
            }
        } else {
            None
        };
        if let Some(m) = motion {
            self.run_motion(m);
            return true;
        }
        if plain && name == "g" {
            self.vim.pending_g = true;
            return true;
        }
        let versions =
            (plain && (name == "Tab")) || (k.ctrl && !k.shift && (name == "n" || name == "p"));
        if versions || (k.shift && name == "Tab" && !k.ctrl && !k.cmd) {
            let delta = if name == "p" || (name == "Tab" && k.shift) {
                -1
            } else {
                1
            };
            self.clear_pending();
            self.cycle(delta);
            return true;
        }
        if is_escape {
            if visual {
                self.exit_visual(true);
            } else {
                self.clear_pending();
            }
            return true;
        }
        if plain {
            match name {
                "d" => self.run_operator(Operator::Delete),
                "x" if visual => self.run_operator(Operator::Delete),
                "c" => self.run_operator(Operator::Change),
                "y" => self.run_operator(Operator::Yank),
                "v" => self.toggle_visual(false),
                "V" => self.toggle_visual(true),
                "r" => {
                    if visual || !self.cancel_pending_op() {
                        self.vim.pending_r = true;
                    }
                }
                "o" if visual => {
                    std::mem::swap(&mut self.vim.anchor, &mut self.vim.cursor);
                    self.clear_pending();
                    self.paint_visual();
                }
                "p" | "P" if visual => {
                    let range = self.visual_range();
                    self.mode = VimMode::Normal;
                    self.clear_pending();
                    if let Some(register) = self.register.clone() {
                        let (blocks, caret, groups, overwritten) = crate::vim_ops::put_visual(
                            &self.blocks,
                            range,
                            &register,
                            &self.groups,
                        );
                        if name == "p" {
                            self.register = Some(overwritten);
                        }
                        self.goal = None;
                        self.goal_x = None;
                        self.change_blocks(blocks, caret, Some(groups));
                    }
                }
                "~" => {
                    if visual {
                        let range = self.visual_range();
                        self.mode = VimMode::Normal;
                        self.clear_pending();
                        if let Some(edit) = crate::vim_ops::toggle_case_range(&self.blocks, range) {
                            self.goal = None;
                            self.goal_x = None;
                            self.change_blocks(edit.blocks, edit.caret, None);
                        }
                    } else if let Some((pos, n)) = self.run_edit()
                        && let Some(edit) = crate::vim_ops::toggle_case_normal(&self.blocks, pos, n)
                    {
                        self.goal = None;
                        self.goal_x = None;
                        self.change_blocks(edit.blocks, edit.caret, None);
                    }
                }
                "J" => {
                    if visual {
                        let (s, e) = self.visual_span();
                        let last = self.blocks.len().saturating_sub(1);
                        let to = if s.block == e.block {
                            (s.block + 1).min(last)
                        } else {
                            e.block
                        };
                        self.mode = VimMode::Normal;
                        self.clear_pending();
                        if let Some(edit) = crate::vim_ops::join_lines(&self.blocks, s.block, to) {
                            self.goal = None;
                            self.goal_x = None;
                            self.change_blocks(edit.blocks, edit.caret, None);
                        }
                    } else if let Some((pos, n)) = self.run_edit() {
                        let joins = if n <= 1 { 1 } else { n - 1 };
                        let to = (pos.block + joins).min(self.blocks.len().saturating_sub(1));
                        if let Some(edit) = crate::vim_ops::join_lines(&self.blocks, pos.block, to)
                        {
                            self.goal = None;
                            self.goal_x = None;
                            self.change_blocks(edit.blocks, edit.caret, None);
                        }
                    }
                }
                "Y" => {
                    if visual {
                        let (s, e) = self.visual_span();
                        let range = VimRange::Line {
                            from: s.block,
                            to: e.block,
                        };
                        self.mode = VimMode::Normal;
                        self.clear_pending();
                        self.run_operator_on_range(Operator::Yank, Some(range));
                    } else if let Some((pos, n)) = self.run_edit() {
                        let to = (pos.block + n - 1).min(self.blocks.len().saturating_sub(1));
                        let range = VimRange::Line {
                            from: pos.block,
                            to,
                        };
                        let reg = vim::yank_range(&self.blocks, range, Some(&self.groups));
                        self.record_yank(range, &reg);
                        self.register = Some(reg);
                    }
                }
                "D" | "X" if visual => {
                    let (s, e) = self.visual_span();
                    let range = VimRange::Line {
                        from: s.block,
                        to: e.block,
                    };
                    self.mode = VimMode::Normal;
                    self.clear_pending();
                    self.run_operator_on_range(Operator::Delete, Some(range));
                }
                "C" | "S" if visual => {
                    let (s, e) = self.visual_span();
                    let range = VimRange::Line {
                        from: s.block,
                        to: e.block,
                    };
                    self.mode = VimMode::Normal;
                    self.clear_pending();
                    self.run_operator_on_range(Operator::Change, Some(range));
                }
                "s" if visual => self.run_operator(Operator::Change),
                _ if visual => return self.has_pending_then_clear(),
                "C" => {
                    if !self.cancel_pending_op() {
                        let n = self.consume_count();
                        let pos = self.current_pos();
                        let range = vim::operator_range(
                            &self.blocks,
                            pos,
                            Motion::LineEnd,
                            n,
                            Operator::Change,
                        );
                        if range.is_some() {
                            self.run_operator_on_range(Operator::Change, range);
                        } else {
                            self.enter_insert(Some(pos));
                        }
                    }
                }
                "D" => {
                    if !self.cancel_pending_op() {
                        let n = self.consume_count();
                        let pos = self.current_pos();
                        let range = vim::operator_range(
                            &self.blocks,
                            pos,
                            Motion::LineEnd,
                            n,
                            Operator::Delete,
                        );
                        self.run_operator_on_range(Operator::Delete, range);
                    }
                }
                "S" => {
                    if let Some((pos, n)) = self.run_edit() {
                        if n == 1 && self.blocks[pos.block].kind.is_table() {
                            let cell = crate::table::cell_bounds_at(
                                &self.blocks[pos.block].text(),
                                pos.offset,
                            );
                            let range = VimRange::Char {
                                start: Pos::new(pos.block, cell.start),
                                end: Pos::new(pos.block, cell.end),
                            };
                            self.run_operator_on_range(Operator::Change, Some(range));
                            return true;
                        }
                        let edit = crate::vim_ops::change_lines(
                            &self.blocks,
                            pos.block,
                            n,
                            Some(&self.groups),
                        );
                        self.register = edit.register;
                        self.goal = None;
                        self.goal_x = None;
                        self.change_blocks(edit.blocks, edit.caret, None);
                        self.enter_insert(None);
                    }
                }
                "s" => {
                    if let Some((pos, n)) = self.run_edit() {
                        let range = vim::operator_range(
                            &self.blocks,
                            pos,
                            Motion::Right,
                            Some(n),
                            Operator::Change,
                        );
                        if range.is_some() {
                            self.run_operator_on_range(Operator::Change, range);
                        } else {
                            self.enter_insert(Some(pos));
                        }
                    }
                }
                "X" => {
                    if let Some((pos, n)) = self.run_edit()
                        && let Some(edit) =
                            crate::vim_ops::delete_chars_before(&self.blocks, pos, n)
                    {
                        self.register = edit.register;
                        self.goal = None;
                        self.goal_x = None;
                        self.change_blocks(edit.blocks, edit.caret, None);
                    }
                }
                "i" => {
                    if !self.cancel_pending_op() {
                        self.consume_count();
                        let at = self.current_pos();
                        self.enter_insert(Some(at));
                    }
                }
                "a" => {
                    if !self.cancel_pending_op() {
                        self.consume_count();
                        let pos = self.current_pos();
                        let text = self.blocks[pos.block].text();
                        let offset = if text.is_empty() {
                            0
                        } else {
                            vim::next_grapheme_offset(&text, pos.offset, 1)
                        };
                        self.enter_insert(Some(Pos::new(pos.block, offset)));
                    }
                }
                "I" => {
                    if !self.cancel_pending_op() {
                        self.consume_count();
                        let pos = self.current_pos();
                        let offset = vim::first_non_blank(&self.blocks[pos.block].text());
                        self.enter_insert(Some(Pos::new(pos.block, offset)));
                    }
                }
                "A" => {
                    if !self.cancel_pending_op() {
                        self.consume_count();
                        let pos = self.current_pos();
                        let len = self.blocks[pos.block].len();
                        self.enter_insert(Some(Pos::new(pos.block, len)));
                    }
                }
                "o" | "O" => {
                    if let Some((pos, _)) = self.run_edit() {
                        let (blocks, caret) = if name == "o" {
                            vim::open_line_below(&self.blocks, pos)
                        } else {
                            vim::open_line_above(&self.blocks, pos)
                        };
                        self.change_blocks(blocks, caret, None);
                        self.enter_insert(None);
                    }
                }
                "x" => {
                    if let Some((pos, n)) = self.run_edit()
                        && let Some(edit) = vim::delete_chars(&self.blocks, pos, n)
                    {
                        self.register = edit.register;
                        self.goal = None;
                        self.goal_x = None;
                        self.change_blocks(edit.blocks, edit.caret, None);
                    }
                }
                "p" | "P" => {
                    if let Some((pos, n)) = self.run_edit()
                        && let Some(register) = self.register.clone()
                    {
                        let (blocks, caret, groups) = vim::put_register(
                            &self.blocks,
                            pos,
                            &register,
                            name == "P",
                            n,
                            &self.groups,
                        );
                        self.goal = None;
                        self.goal_x = None;
                        self.change_blocks(blocks, caret, Some(groups));
                    }
                }
                "u" => {
                    if let Some((_, n)) = self.run_edit() {
                        for _ in 0..n {
                            if !self.undo() {
                                break;
                            }
                        }
                        self.goal = None;
                        self.goal_x = None;
                    }
                }
                _ => return self.has_pending_then_clear(),
            }
            return true;
        }
        if k.ctrl && !k.shift && name == "r" && !visual {
            if let Some((_, n)) = self.run_edit() {
                for _ in 0..n {
                    if !self.redo() {
                        break;
                    }
                }
                self.goal = None;
                self.goal_x = None;
            }
            return true;
        }
        if k.ctrl && k.shift && (name == "a" || name == "g") {
            if visual && name == "g" && self.selection_spans_multiple_blocks() {
                return false;
            }
            let created = self.create_group().is_some();
            if visual {
                self.exit_visual(true);
            }
            return created;
        }
        // Anything else that would type is swallowed: keys are commands here.
        !k.ctrl && !k.cmd
    }

    fn has_pending_then_clear(&mut self) -> bool {
        self.clear_pending();
        true
    }
}
