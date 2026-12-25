//! Counted Vim puts must equal the same put repeated over the whole document.

use editor::blocks::{Pos, insert_runs, insert_text, with_runs};
use editor::model::{Block, BlockKind, Groups, Rng, Run};
use editor::vim::{Register, clamp_normal, put_register};
use editor::vim::{next_grapheme_offset, prev_grapheme_offset};

/// Reference: places every repeat into the full document.
fn put_over_document(
    blocks: &[Block],
    pos: Pos,
    reg: &Register,
    before: bool,
    n: usize,
) -> (Vec<Block>, Pos) {
    let from = clamp_normal(blocks, pos);
    let text = blocks[from.block].text();
    let mut caret = if before || text.is_empty() {
        from
    } else {
        Pos::new(from.block, next_grapheme_offset(&text, from.offset, 1))
    };
    let mut next = blocks.to_vec();
    for _ in 0..n {
        let placed = match &reg.runs {
            Some(runs) => insert_runs(&next, caret, runs),
            None => insert_text(&next, caret, &reg.text),
        };
        next = placed.blocks;
        caret = placed.caret;
    }
    let dest = next[caret.block].text();
    if caret.offset > 0 {
        caret = Pos::new(caret.block, prev_grapheme_offset(&dest, caret.offset, 1));
    }
    let caret = clamp_normal(&next, caret);
    (next, caret)
}

#[test]
fn counted_puts_match_placing_each_repeat_in_the_document() {
    let mut rng = Rng::new(11);
    let mut pick = |n: usize| (rng.next_f64() * n as f64) as usize;
    let words = ["", "a", "plain words", "café 👩‍👩‍👧 end", "x | y", "  "];
    let kinds = [
        BlockKind::P,
        BlockKind::Blank,
        BlockKind::Code,
        BlockKind::H(2),
        BlockKind::TableHeader,
        BlockKind::TableRow,
        BlockKind::Quote,
        BlockKind::Ul,
    ];
    for case in 0..2_000 {
        let line = |pick: &mut dyn FnMut(usize) -> usize| -> Vec<Run> {
            (0..pick(3))
                .map(|_| Run {
                    bold: pick(2) == 0,
                    code: pick(4) == 0,
                    ..Run::plain(words[pick(words.len())])
                })
                .collect()
        };
        let blocks: Vec<Block> = (0..1 + pick(5))
            .map(|_| match kinds[pick(kinds.len())] {
                BlockKind::Blank => Block::blank(),
                kind => with_runs(kind, None, line(&mut pick)),
            })
            .collect();
        let lines: Vec<Vec<Run>> = (0..1 + pick(3)).map(|_| line(&mut pick)).collect();
        let text = lines
            .iter()
            .map(|l| l.iter().map(|r| r.text.as_str()).collect::<String>())
            .collect::<Vec<_>>()
            .join("\n");
        let reg = Register {
            text,
            runs: (pick(2) == 0).then_some(lines),
            linewise: false,
            blocks: None,
            groups: None,
        };
        let block = pick(blocks.len());
        let len = blocks[block].text().len();
        let offset = (0..=pick(len + 1))
            .rev()
            .find(|&i| blocks[block].text().is_char_boundary(i))
            .unwrap_or(0);
        let (before, n) = (pick(2) == 0, 1 + pick(4));
        let pos = Pos::new(block, offset);
        let (got, caret, _) = put_register(&blocks, pos, &reg, before, n, &Groups::default());
        let want = put_over_document(&blocks, pos, &reg, before, n);
        assert_eq!(
            (got, caret),
            want,
            "case {case}: {blocks:?} {pos:?} {reg:?} x{n}"
        );
    }
}
