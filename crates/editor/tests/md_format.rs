use editor::md_format::format_blocks;
use editor::model::{Block, BlockKind, Run, Scope, TableAlign};
use editor::review::{
    Anchor, Kind as ReviewKind, ReviewItem, Scope as ReviewScope, Status as ReviewStatus,
};
use editor::{Editor, VimMode};

fn assert_idempotent(ed: &mut Editor) {
    let before_blocks = ed.blocks().to_vec();
    let before_groups = ed.groups().clone();
    let before_md = ed.markdown();
    assert!(
        !ed.format_markdown(),
        "second format_markdown() must be a no-op (strictly idempotent)"
    );
    assert_eq!(ed.blocks(), before_blocks.as_slice());
    assert_eq!(ed.groups(), &before_groups);
    assert_eq!(ed.markdown(), before_md);
}

#[test]
fn promotes_headings_quotes_lists_and_strips_closing_hashes() {
    let raw = "\
# Main Title ##
##   Subtitle ###   
> A wise quote
- first bullet
* second bullet
+ third bullet
1. first numbered
2) second numbered
>50% growth is not a quote
* * *
---";
    let mut ed = Editor::new(raw.to_string());
    assert!(ed.format_markdown());

    let kinds: Vec<BlockKind> = ed.blocks().iter().map(|b| b.kind).collect();
    assert_eq!(
        kinds,
        vec![
            BlockKind::H(1),
            BlockKind::Blank,
            BlockKind::H(2),
            BlockKind::Blank,
            BlockKind::Quote,
            BlockKind::Blank,
            BlockKind::Ul,
            BlockKind::Ul,
            BlockKind::Ul,
            BlockKind::Blank,
            BlockKind::Ol,
            BlockKind::Ol,
            BlockKind::Blank,
            BlockKind::P,
            BlockKind::P,
            BlockKind::P,
        ]
    );
    assert_eq!(ed.blocks()[0].text(), "Main Title");
    assert_eq!(ed.blocks()[2].text(), "Subtitle");
    assert_eq!(ed.blocks()[4].text(), "A wise quote");
    assert_eq!(ed.blocks()[6].text(), "first bullet");
    assert_eq!(ed.blocks()[10].text(), "first numbered");
    assert_eq!(ed.blocks()[11].text(), "second numbered");
    assert_eq!(ed.blocks()[13].text(), ">50% growth is not a quote");
    assert_eq!(ed.blocks()[14].text(), "* * *");
    assert_eq!(ed.blocks()[15].text(), "---");
    assert_idempotent(&mut ed);
}

#[test]
fn strips_closing_hashes_on_existing_headings_but_keeps_csharp_and_code() {
    let mut ed = Editor::decode("## Already Heading ## ##\n\n## C#\n\n## Title `##`");
    // Editor::decode keeps the second literal `##`; format_markdown cleans it idempotently.
    assert!(ed.format_markdown());
    assert_eq!(ed.blocks()[0].kind, BlockKind::H(2));
    assert_eq!(ed.blocks()[0].text(), "Already Heading");
    assert_eq!(ed.blocks()[2].text(), "C#");
    assert_eq!(ed.blocks()[4].text(), "Title ##");
    assert!(ed.blocks()[4].runs[1].code);
    assert_idempotent(&mut ed);
}

#[test]
fn promotes_fenced_code_blocks_and_leaves_code_untouched() {
    let raw = "\
Intro line
```rust
    let x = **not_bold**;   
  # not a heading

    let y = 5 * 3;
```
~~~
  tilde block  
~~~
Outro line";
    let mut ed = Editor::new(raw.to_string());
    assert!(ed.format_markdown());

    let kinds: Vec<BlockKind> = ed.blocks().iter().map(|b| b.kind).collect();
    assert_eq!(
        kinds,
        vec![
            BlockKind::P,
            BlockKind::Blank,
            BlockKind::Code,
            BlockKind::Code,
            BlockKind::Code,
            BlockKind::Code,
            BlockKind::Blank,
            BlockKind::Code,
            BlockKind::Blank,
            BlockKind::P,
        ]
    );
    // Indentation, trailing spaces, and literal Markdown inside Code stay verbatim.
    assert_eq!(ed.blocks()[2].text(), "    let x = **not_bold**;   ");
    assert_eq!(ed.blocks()[3].text(), "  # not a heading");
    assert_eq!(ed.blocks()[4].text(), "");
    assert_eq!(ed.blocks()[5].text(), "    let y = 5 * 3;");
    assert_eq!(ed.blocks()[7].text(), "  tilde block  ");
    assert_idempotent(&mut ed);
}

#[test]
fn unclosed_fence_and_vid_or_ghost_interior_skip_fence_promotion() {
    // Unclosed fence must not swallow the rest of the document.
    let mut ed = Editor::new("```\nnot closed".to_string());
    assert!(!ed.format_markdown());
    assert_eq!(ed.blocks()[0].kind, BlockKind::P);
    assert_eq!(ed.blocks()[1].kind, BlockKind::P);

    // Interior line with ghost run skips fence promotion.
    let blocks = vec![
        Block::new(BlockKind::P, vec![Run::plain("```")]),
        Block::new(
            BlockKind::P,
            vec![Run {
                text: "secret".into(),
                ghost: true,
                ..Run::default()
            }],
        ),
        Block::new(BlockKind::P, vec![Run::plain("```")]),
    ];
    let out = format_blocks(&blocks);
    assert!(out.iter().all(|b| b.kind == BlockKind::P));
    assert!(out[1].runs[0].ghost);

    // Interior line with paragraph vid skips fence promotion.
    let mut with_vid = blocks.clone();
    with_vid[1].runs[0].ghost = false;
    with_vid[1].vid = Some("p1".into());
    let out_vid = format_blocks(&with_vid);
    assert!(out_vid.iter().all(|b| b.kind == BlockKind::P));
    assert_eq!(out_vid[1].vid.as_deref(), Some("p1"));
}

#[test]
fn promotes_gfm_pipe_tables_and_skips_when_any_line_has_vid_or_ghost() {
    let raw = "\
Before table
| Name | Score | Notes |
| --- | ---: | :---: |
| **Ada** | 99 | `fast` |
|  Bob  |  85  |  [site](https://example.com)  |
After table";
    let mut ed = Editor::new(raw.to_string());
    assert!(ed.format_markdown());

    let kinds: Vec<BlockKind> = ed.blocks().iter().map(|b| b.kind).collect();
    assert_eq!(
        kinds,
        vec![
            BlockKind::P,
            BlockKind::Blank,
            BlockKind::TableHeader,
            BlockKind::TableRow,
            BlockKind::TableRow,
            BlockKind::Blank,
            BlockKind::P,
        ]
    );
    assert_eq!(
        ed.blocks()[2].table_aligns,
        vec![TableAlign::Left, TableAlign::Right, TableAlign::Center]
    );
    assert_eq!(ed.blocks()[2].text(), "Name\tScore\tNotes");
    assert_eq!(ed.blocks()[3].text(), "Ada\t99\tfast");
    assert!(ed.blocks()[3].runs[0].bold);
    assert!(
        ed.blocks()[3]
            .runs
            .iter()
            .any(|r| r.text == "fast" && r.code)
    );
    assert_eq!(ed.blocks()[4].text(), "Bob\t85\tsite");
    assert!(
        ed.blocks()[4]
            .runs
            .iter()
            .any(|r| r.text == "site" && r.href.as_deref() == Some("https://example.com"))
    );
    assert_idempotent(&mut ed);

    // Skip entire table if any row has vid or ghost.
    let blocks_with_ghost = vec![
        Block::new(BlockKind::P, vec![Run::plain("| A | B |")]),
        Block::new(BlockKind::P, vec![Run::plain("| --- | --- |")]),
        Block::new(
            BlockKind::P,
            vec![Run {
                text: "| 1 | 2 |".into(),
                ghost: true,
                ..Run::default()
            }],
        ),
    ];
    let skipped = format_blocks(&blocks_with_ghost);
    assert!(skipped.iter().all(|b| b.kind == BlockKind::P));
    assert!(skipped[2].runs[0].ghost);
}

#[test]
fn promotes_inline_markdown_and_protects_underscores_math_code_and_links() {
    let raw = "Use **bold**, __also__, *ital*, _word_, `**code**`, <u>under</u>, [docs](https://example.com), foo_bar_baz, 5 * 3, and \\*escaped\\*.";
    let mut ed = Editor::new(raw.to_string());
    assert!(ed.format_markdown());

    let runs = &ed.blocks()[0].runs;
    assert!(runs.iter().any(|r| r.text == "bold" && r.bold));
    assert!(runs.iter().any(|r| r.text == "also" && r.bold));
    assert!(runs.iter().any(|r| r.text == "ital" && r.italic));
    assert!(runs.iter().any(|r| r.text == "word" && r.italic));
    assert!(
        runs.iter()
            .any(|r| r.text == "**code**" && r.code && !r.bold)
    );
    assert!(runs.iter().any(|r| r.text == "under" && r.underline));
    assert!(
        runs.iter()
            .any(|r| r.text == "docs" && r.href.as_deref() == Some("https://example.com"))
    );
    let text = ed.text();
    assert!(text.contains("foo_bar_baz"));
    assert!(text.contains("5 * 3"));
    assert!(text.contains("\\*escaped\\*"));
    // Ensure foo_bar_baz and 5 * 3 were not italicized.
    assert!(!runs.iter().any(|r| r.text == "bar" && r.italic));
    assert_idempotent(&mut ed);
}

#[test]
fn inline_promotion_skips_existing_code_and_href_runs_and_stays_idempotent() {
    let blocks = vec![Block::new(
        BlockKind::P,
        vec![
            Run {
                text: "**in_code**".into(),
                code: true,
                ..Run::default()
            },
            Run::plain(" "),
            Run {
                text: "**in_link**".into(),
                href: Some("https://example.com".into()),
                ..Run::default()
            },
        ],
    )];
    let out = format_blocks(&blocks);
    assert_eq!(out, blocks);

    // Inline promotion exposing `# ` inside a marked run must NOT promote to heading on pass 2.
    let mut ed = Editor::new("**#** Not a heading".to_string());
    assert!(ed.format_markdown());
    assert_eq!(ed.blocks()[0].kind, BlockKind::P);
    assert_eq!(ed.blocks()[0].runs[0].text, "#");
    assert!(ed.blocks()[0].runs[0].bold);
    assert_idempotent(&mut ed);
}

#[test]
fn whitespace_cleanup_and_blank_line_normalization() {
    let raw = "\n\n   \t  \n  First line   \n  Second line\t\n\n\n\n# Heading\nBody\n- a\n- b\n1. c\n2. d\n> q1\n> q2\nFinal   \n\n   \n";
    let mut ed = Editor::new(raw.to_string());
    assert!(ed.format_markdown());

    let kinds: Vec<BlockKind> = ed.blocks().iter().map(|b| b.kind).collect();
    assert_eq!(
        kinds,
        vec![
            BlockKind::P,
            BlockKind::P,
            BlockKind::Blank,
            BlockKind::H(1),
            BlockKind::Blank,
            BlockKind::P,
            BlockKind::Blank,
            BlockKind::Ul,
            BlockKind::Ul,
            BlockKind::Blank,
            BlockKind::Ol,
            BlockKind::Ol,
            BlockKind::Blank,
            BlockKind::Quote,
            BlockKind::Quote,
            BlockKind::Blank,
            BlockKind::P,
        ]
    );
    assert_eq!(ed.blocks()[0].text(), "First line");
    assert_eq!(ed.blocks()[1].text(), "Second line");
    assert_eq!(ed.blocks()[16].text(), "Final");
    assert_idempotent(&mut ed);

    // All-blank / whitespace-only document collapses cleanly to a single Blank block.
    let mut empty = Editor::new("\n   \n\t\t\n".to_string());
    assert!(empty.format_markdown());
    assert_eq!(empty.blocks(), &[Block::blank()]);
    assert_idempotent(&mut empty);
}

#[test]
fn trims_table_cells_and_separates_adjacent_tables() {
    let blocks = vec![
        Block {
            kind: BlockKind::TableHeader,
            vid: None,
            runs: vec![Run::plain("  Col A  \t  Col B  ")],
            table_aligns: vec![TableAlign::Left, TableAlign::Right],
        },
        Block::new(BlockKind::TableRow, vec![Run::plain("  v1  \t  v2  ")]),
        Block {
            kind: BlockKind::TableHeader,
            vid: None,
            runs: vec![Run::plain("  T2 A \t T2 B ")],
            table_aligns: vec![TableAlign::Center, TableAlign::Left],
        },
        Block::new(BlockKind::TableRow, vec![Run::plain(" x \t y ")]),
    ];
    let out = format_blocks(&blocks);
    assert_eq!(out.len(), 5);
    assert_eq!(out[0].kind, BlockKind::TableHeader);
    assert_eq!(out[0].text(), "Col A\tCol B");
    assert_eq!(out[1].kind, BlockKind::TableRow);
    assert_eq!(out[1].text(), "v1\tv2");
    assert_eq!(out[2].kind, BlockKind::Blank);
    assert_eq!(out[3].kind, BlockKind::TableHeader);
    assert_eq!(out[3].text(), "T2 A\tT2 B");
    assert_eq!(out[4].kind, BlockKind::TableRow);
    assert_eq!(out[4].text(), "x\ty");
    assert_eq!(format_blocks(&out), out);
}

#[test]
fn single_step_atomic_undo_and_redo() {
    let messy = "\n\n# Title ##\n  Some **bold** text   \n- item 1\n1. num 1\n\n\n";
    let mut ed = Editor::new(messy.to_string());
    let before_blocks = ed.blocks().to_vec();
    let before_text = ed.text().to_string();

    assert!(ed.format_markdown());
    assert_ne!(ed.blocks(), before_blocks.as_slice());
    let formatted_blocks = ed.blocks().to_vec();

    // No-op second call must not add a spurious undo step.
    assert!(!ed.format_markdown());

    // Single undo restores the entire messy document identically.
    assert!(ed.undo());
    assert_eq!(ed.blocks(), before_blocks.as_slice());
    assert_eq!(ed.text(), before_text);
    // No extra undo steps left.
    assert!(!ed.undo());

    // Single redo reapplies the formatted document.
    assert!(ed.redo());
    assert_eq!(ed.blocks(), formatted_blocks.as_slice());
}

#[test]
fn preserves_three_layer_alternatives_saved_runs_and_ghost_runs() {
    let mut ed = Editor::new("  First **bright** day. Second line.  \n\n\n# Heading".to_string());
    ed.set_seed(42);

    // 1. Word-level group on "bright" (note: inside raw `**bright**`).
    let bright_start = ed.text().find("bright").unwrap();
    ed.select(bright_start..bright_start + "bright".len());
    let word_id = ed.create_group_with_scope(Scope::Word).unwrap();
    ed.add_variant(&word_id, "vivid");
    ed.activate(&word_id, 0);

    // 2. Sentence-level group enclosing the first sentence (containing the word group).
    let sent_start = ed.text().find("First").unwrap();
    let sent_end = ed.text().find("day.").unwrap() + "day.".len();
    ed.select(sent_start..sent_end);
    let sent_id = ed.create_group_with_scope(Scope::Sentence).unwrap();
    ed.add_variant(&sent_id, "Another sunny morning.");
    // Switch to variant 1 so variant 0's inner word group is stored in `saved_runs`, then back?
    // Keep variant 1 active so `saved_runs` holds the nested word_id!
    assert_eq!(ed.groups().get(&sent_id).unwrap().active, 1);
    assert!(
        !ed.groups().get(&sent_id).unwrap().saved_runs.is_empty(),
        "inactive sentence variant must hold saved_runs with nested word group"
    );

    // 3. Paragraph-level group on block 0.
    ed.select(0..0);
    let para_id = ed.create_group_with_scope(Scope::Paragraph).unwrap();
    ed.add_variant(&para_id, "Completely rewritten paragraph.");
    ed.activate(&para_id, 0);

    // 4. Ghost run on "Second".
    let second_start = ed.text().find("Second").unwrap();
    ed.select(second_start..second_start + "Second".len());
    ed.toggle_ghost();

    assert!(ed.format_markdown());

    // All three layers + saved_runs + ghost survived!
    assert_eq!(ed.blocks()[0].vid.as_deref(), Some(para_id.as_str()));
    assert!(ed.groups().contains(&para_id));
    assert!(ed.groups().contains(&sent_id));
    assert!(ed.groups().contains(&word_id));
    assert!(
        !ed.groups().get(&sent_id).unwrap().saved_runs.is_empty(),
        "saved_runs on sentence group must survive formatting"
    );
    assert!(
        ed.blocks()[0]
            .runs
            .iter()
            .any(|r| r.sentence_vid.as_deref() == Some(sent_id.as_str())),
        "sentence_vid run must survive formatting"
    );
    assert!(
        ed.blocks()[0]
            .runs
            .iter()
            .any(|r| r.ghost && r.text.contains("Second")),
        "ghost run must survive formatting"
    );
    // Heading promoted & separated by a single blank line.
    assert_eq!(ed.blocks()[1].kind, BlockKind::Blank);
    assert_eq!(ed.blocks()[2].kind, BlockKind::H(1));
    assert_eq!(ed.blocks()[2].text(), "Heading");

    // Switching sentence variant back to 0 restores the nested word group losslessly!
    assert!(ed.activate(&sent_id, 0));
    assert!(
        ed.blocks()[0]
            .runs
            .iter()
            .any(|r| r.vid.as_deref() == Some(word_id.as_str())),
        "restoring sentence variant 0 must bring back nested word group"
    );

    // Undo reverts format_markdown (activate does not record undo unless it loses ghost text).
    assert!(ed.undo());
    assert!(ed.groups().contains(&para_id));
    assert!(ed.groups().contains(&sent_id));
    assert!(ed.groups().contains(&word_id));
}

#[test]
fn never_empties_sole_vid_carrier_run_when_trimming() {
    let blocks = vec![Block::new(
        BlockKind::P,
        vec![
            Run {
                text: "   ".into(),
                vid: Some("w1".into()),
                ..Run::default()
            },
            Run::plain("hello   "),
        ],
    )];
    let out = format_blocks(&blocks);
    assert_eq!(out[0].kind, BlockKind::P);
    assert_eq!(out[0].runs[0].vid.as_deref(), Some("w1"));
    assert_eq!(out[0].runs[0].text, "   ");
    assert_eq!(out[0].runs[1].text, "hello");
    assert_eq!(format_blocks(&out), out);
}

#[test]
fn inline_promotion_inherits_vid_and_does_not_cross_vid_boundary() {
    // Delimiters inside a single vid run promote while keeping vid intact.
    let inside = vec![Block::new(
        BlockKind::P,
        vec![Run {
            text: "very **fast** run".into(),
            vid: Some("w1".into()),
            sentence_vid: Some("s1".into()),
            ghost: true,
            ..Run::default()
        }],
    )];
    let out = format_blocks(&inside);
    assert_eq!(out[0].runs.len(), 3);
    for r in &out[0].runs {
        assert_eq!(r.vid.as_deref(), Some("w1"));
        assert_eq!(r.sentence_vid.as_deref(), Some("s1"));
        assert!(r.ghost);
    }
    assert!(out[0].runs[1].bold);
    assert_eq!(out[0].runs[1].text, "fast");

    // Delimiters spanning across a vid boundary stay literal so the group is never split.
    let across = vec![Block::new(
        BlockKind::P,
        vec![
            Run::plain("**start "),
            Run {
                text: "end**".into(),
                vid: Some("w1".into()),
                ..Run::default()
            },
        ],
    )];
    let out_across = format_blocks(&across);
    assert_eq!(out_across, across);

    // Block prefix inside a vid run is not promoted.
    let vid_prefix = vec![Block::new(
        BlockKind::P,
        vec![Run {
            text: "# Heading".into(),
            vid: Some("w1".into()),
            ..Run::default()
        }],
    )];
    let out_prefix = format_blocks(&vid_prefix);
    assert_eq!(out_prefix[0].kind, BlockKind::P);
    assert_eq!(out_prefix[0].runs[0].vid.as_deref(), Some("w1"));
}

#[test]
fn remaps_review_anchors_and_restores_on_undo() {
    let mut ed = Editor::new("# Title\nTarget paragraph here.".to_string());
    let quote = "Target paragraph here.".to_string();
    let item = ReviewItem {
        id: "r1".into(),
        kind: ReviewKind::Comment,
        scope: ReviewScope::Paragraph,
        body: "Tighten this sentence.".into(),
        status: ReviewStatus::Open,
        created_at: 1,
        author: Some("agent".into()),
        suggestion: None,
        anchor: Some(Anchor::new(1, 0, quote.len(), quote.clone())),
    };
    ed.set_reviews(vec![item]);

    // Formatting inserts a Blank line between `# Title` and `Target paragraph here.`,
    // shifting block 1 -> block 2.
    assert!(ed.format_markdown());
    assert_eq!(ed.blocks()[2].text(), quote);
    let remapped = ed.reviews()[0].anchor.as_ref().unwrap();
    assert!(!remapped.detached);
    assert_eq!(remapped.block, 2);

    assert!(ed.undo());
    let restored = ed.reviews()[0].anchor.as_ref().unwrap();
    assert_eq!(restored.block, 1);
}

#[test]
fn caret_remapping_and_vim_cursor_validity_across_modes() {
    // Non-Vim caret sits inside `# Heading` after `# ` (offset 5 -> "Hea|ding").
    let mut ed = Editor::new("\n# Heading\nBody".to_string());
    let heading_start = ed.text().find("# Heading").unwrap();
    ed.select(heading_start + 5..heading_start + 5);
    assert!(ed.format_markdown());
    // Leading blank removed (block 1 -> 0), `# ` stripped (offset 5 -> 3: "Hea|ding").
    assert_eq!(ed.caret(), 3);

    // Every Vim mode remains valid and never panics after formatting.
    for mode in [
        VimMode::Off,
        VimMode::Normal,
        VimMode::Insert,
        VimMode::Visual,
        VimMode::VisualLine,
    ] {
        let mut ved = Editor::new("\n\n  # Title ##\n  Body **word**  \n\n".to_string());
        match mode {
            VimMode::Off => {}
            VimMode::Normal => ved.set_vim(true),
            VimMode::Insert => {
                ved.set_vim(true);
                ved.key("i");
            }
            VimMode::Visual => {
                ved.set_vim(true);
                ved.key("j");
                ved.key("v");
                ved.key("l");
            }
            VimMode::VisualLine => {
                ved.set_vim(true);
                ved.key("j");
                ved.key("V");
            }
        }
        assert!(ved.format_markdown(), "mode={mode:?}");
        assert!(ved.caret() <= ved.text().len());
        assert!(ved.text().is_char_boundary(ved.caret()));
        if matches!(
            mode,
            VimMode::Normal | VimMode::Visual | VimMode::VisualLine
        ) {
            assert_eq!(ved.vim_mode(), VimMode::Normal);
            // Subsequent Vim motions must work cleanly without panic.
            ved.key("j");
            ved.key("l");
        }
    }
}

#[test]
fn preserves_paragraph_vid_on_block_promotion_and_whitespace_only_guard() {
    // Paragraph vid survives promotion from P("# Title") -> H(1)("Title").
    let mut ed = Editor::new("# Original Title".to_string());
    ed.set_seed(9);
    ed.select(0..0);
    let para_id = ed.create_group_with_scope(Scope::Paragraph).unwrap();
    ed.add_variant(&para_id, "Alt Title");
    ed.activate(&para_id, 0);

    assert!(ed.format_markdown());
    assert_eq!(ed.blocks()[0].kind, BlockKind::H(1));
    assert_eq!(ed.blocks()[0].vid.as_deref(), Some(para_id.as_str()));
    assert_eq!(ed.blocks()[0].text(), "Original Title");
    assert_eq!(ed.groups().get(&para_id).unwrap().shown(), "Original Title");
    assert_idempotent(&mut ed);

    // Whitespace-only P with ghost or paragraph vid must NOT collapse to Blank.
    let ws_ghost = vec![Block::new(
        BlockKind::P,
        vec![Run {
            text: "   ".into(),
            ghost: true,
            ..Run::default()
        }],
    )];
    let out_ghost = format_blocks(&ws_ghost);
    assert_eq!(out_ghost[0].kind, BlockKind::P);
    assert!(out_ghost[0].runs[0].ghost);

    let ws_vid = vec![Block {
        kind: BlockKind::P,
        vid: Some("p1".into()),
        runs: vec![Run::plain("   ")],
        table_aligns: Vec::new(),
    }];
    let out_vid = format_blocks(&ws_vid);
    assert_eq!(out_vid[0].kind, BlockKind::P);
    assert_eq!(out_vid[0].vid.as_deref(), Some("p1"));
    assert_eq!(out_vid[0].text(), "   ");
}

#[test]
fn empty_fence_and_pre_styled_pipe_table_promote_cleanly() {
    // Empty fenced code block -> single empty Code block.
    let mut empty_fence = Editor::new("```\n```".to_string());
    assert!(empty_fence.format_markdown());
    assert_eq!(empty_fence.blocks().len(), 1);
    assert_eq!(empty_fence.blocks()[0].kind, BlockKind::Code);
    assert_eq!(empty_fence.blocks()[0].text(), "");
    assert_idempotent(&mut empty_fence);

    // Pre-styled pipe table cells (bold/code runs, no vid/ghost) retain marks.
    let styled_table = vec![
        Block::new(
            BlockKind::P,
            vec![
                Run::plain("| "),
                Run {
                    text: "Key".into(),
                    bold: true,
                    ..Run::default()
                },
                Run::plain(" | Value |"),
            ],
        ),
        Block::new(BlockKind::P, vec![Run::plain("| --- | ---: |")]),
        Block::new(
            BlockKind::P,
            vec![
                Run::plain("| "),
                Run {
                    text: "a|b".into(),
                    code: true,
                    ..Run::default()
                },
                Run::plain(" | *ok* |"),
            ],
        ),
    ];
    let out = format_blocks(&styled_table);
    assert_eq!(out.len(), 2);
    assert_eq!(out[0].kind, BlockKind::TableHeader);
    assert_eq!(
        out[0].table_aligns,
        vec![TableAlign::Left, TableAlign::Right]
    );
    assert_eq!(out[0].text(), "Key\tValue");
    assert!(out[0].runs[0].bold);
    assert_eq!(out[1].kind, BlockKind::TableRow);
    assert_eq!(out[1].text(), "a|b\tok");
    assert!(out[1].runs[0].code);
    assert!(out[1].runs.iter().any(|r| r.text == "ok" && r.italic));
    assert_eq!(format_blocks(&out), out);
}
