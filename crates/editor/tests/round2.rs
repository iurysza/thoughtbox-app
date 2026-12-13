//! Typed Markdown, review persistence and remapping, and Vim's wrapped-line motions.

use editor::review::{Anchor, Kind, ReviewItem, Scope, Status};
use editor::{Editor, LineKind, VimLayout, VimMode, VisualItem, VisualLine};

fn ed(text: &str) -> Editor {
    let mut e = Editor::new(text.to_string());
    e.set_time_ms(0);
    e.set_seed(7);
    e
}

fn type_keys(e: &mut Editor, text: &str) {
    for c in text.chars() {
        let name = if c == ' ' {
            "Space".to_string()
        } else {
            c.to_string()
        };
        assert!(e.key(&name), "key {name}");
    }
}

// --- typed Markdown -----------------------------------------------------------------------

fn ed_autoformat(text: &str) -> Editor {
    let mut e = ed(text);
    e.set_autoformat(true);
    e
}

#[test]
fn default_typing_keeps_mid_word_asterisks_literal_and_single_undo_reverts_burst() {
    let body = "Morning sunlight hits the desk while the coffee cools.";
    let mut e = ed(body);
    assert!(!e.autoformat_enabled());
    // Caret mid-word inside "sunlight": "Morning sun|light..."
    e.select(11..11);
    type_keys(&mut e, "Quick **bold** check ");
    assert_eq!(
        e.text(),
        "Morning sunQuick **bold** check light hits the desk while the coffee cools."
    );
    assert!(e.markdown().contains(r"\*\*bold\*\*"));
    assert!(e.spans().iter().all(|s| !s.bold));
    assert!(e.undo());
    assert_eq!(e.text(), body);
}

#[test]
fn typing_closing_markers_formats_and_one_undo_restores_them() {
    let mut e = ed_autoformat("");
    type_keys(&mut e, "make **it bold**");
    assert_eq!(e.text(), "make it bold");
    assert_eq!(e.selection(), 12..12);
    assert!(e.spans().iter().any(|s| s.bold && s.range == (5..12)));
    assert_eq!(e.encode(), "make **it bold**\n");
    assert!(e.undo());
    assert_eq!(e.text(), "make **it bold**");
    assert_eq!(e.selection(), 16..16);
    assert!(e.spans().iter().all(|s| !s.bold));
    assert!(e.undo());
    assert_eq!(e.text(), "");
}

#[test]
fn italic_and_code_and_literal_asterisks() {
    let mut e = ed_autoformat("");
    type_keys(&mut e, "an *aside* and `code` and 5 * 3 * 2");
    assert_eq!(e.text(), "an aside and code and 5 * 3 * 2");
    let spans = e.spans();
    assert!(spans.iter().any(|s| s.italic && s.range == (3..8)));
    assert!(spans.iter().any(|s| s.code && s.range == (13..17)));
}

#[test]
fn line_start_markers_change_the_line_kind() {
    for (typed, kind, text) in [
        ("# Title", LineKind::Heading(1), "Title"),
        ("## Part", LineKind::Heading(2), "Part"),
        ("### Bit", LineKind::Heading(3), "Bit"),
        ("> said", LineKind::Quote, "said"),
        ("- item", LineKind::Bullet, "item"),
        ("1. first", LineKind::Numbered(1), "first"),
        ("```let x", LineKind::Code, "let x"),
    ] {
        let mut e = ed_autoformat("");
        type_keys(&mut e, typed);
        assert_eq!(e.text(), text, "{typed}");
        assert_eq!(e.lines()[0].kind, kind, "{typed}");
    }
}

#[test]
fn heading_marker_undo_brings_the_hash_back() {
    let mut e = ed_autoformat("");
    type_keys(&mut e, "# ");
    assert_eq!(e.lines()[0].kind, LineKind::Heading(1));
    assert_eq!(e.text(), "");
    type_keys(&mut e, "Title");
    assert_eq!(e.encode(), "# Title\n");
    e.set_time_ms(5000);
    assert!(e.undo());
    assert_eq!(e.text(), "");
    assert_eq!(e.lines()[0].kind, LineKind::Heading(1));
    assert!(e.undo());
    assert_eq!(e.text(), "# ");
    assert_eq!(e.lines()[0].kind, LineKind::Paragraph);
}

#[test]
fn markers_mid_line_pastes_and_the_switch_stay_literal() {
    let mut e = ed_autoformat("a");
    type_keys(&mut e, " # b");
    assert_eq!(e.lines()[0].kind, LineKind::Paragraph);
    let mut e = ed_autoformat("");
    e.paste("**not bold**");
    assert_eq!(e.text(), "**not bold**");
    let mut e = ed_autoformat("");
    e.set_autoformat(false);
    assert!(!e.autoformat_enabled());
    type_keys(&mut e, "# **x**");
    assert_eq!(e.text(), "# **x**");
    assert_eq!(e.lines()[0].kind, LineKind::Paragraph);
}

#[test]
fn typing_in_vim_insert_mode_formats_too() {
    let mut e = ed_autoformat("");
    e.set_vim(true);
    e.key("i");
    type_keys(&mut e, "- *x*");
    assert_eq!(e.text(), "x");
    assert_eq!(e.lines()[0].kind, LineKind::Bullet);
    assert!(e.spans()[0].italic);
}

// --- reviews ------------------------------------------------------------------------------

fn comment(
    id: &str,
    block: usize,
    start: usize,
    quote: &str,
    before: &str,
    after: &str,
) -> ReviewItem {
    ReviewItem {
        id: id.into(),
        kind: Kind::Comment,
        scope: Scope::Inline,
        body: "Tighten this.".into(),
        status: Status::Open,
        created_at: 1_700_000_000_000,
        author: Some("agent".into()),
        suggestion: None,
        anchor: Some(Anchor {
            context_before: before.into(),
            context_after: after.into(),
            ..Anchor::new(block, start, start + quote.encode_utf16().count(), quote)
        }),
    }
}

fn with_review() -> Editor {
    let mut e = ed("Title\n\nThe draft has a weak phrase here.");
    assert!(e.set_reviews(vec![comment(
        "r1",
        2,
        16,
        "weak phrase",
        "The draft has a ",
        " here."
    )]));
    e
}

fn anchor(e: &Editor) -> Anchor {
    e.reviews()[0].anchor.clone().unwrap()
}

#[test]
fn reviews_are_saved_in_the_record_and_read_back() {
    let e = with_review();
    let file = e.encode();
    assert!(file.contains("\"reviews\":[{\"id\":\"r1\",\"kind\":\"comment\""));
    assert!(!e.encode_readable().contains("\"reviews\""));
    let back = Editor::decode(&file);
    assert_eq!(back.reviews(), e.reviews());
    assert_eq!(back.note(), None);
}

#[test]
fn edits_remap_anchors_and_the_file_keeps_them() {
    let mut e = with_review();
    e.select(4..4);
    e.insert("very ");
    let a = anchor(&e);
    assert_eq!((a.block, a.start, a.end), (2, 16, 27));
    e.select(7..7);
    e.enter();
    let a = anchor(&e);
    assert_eq!(a.block, 3);
    let text = e.text().to_string();
    let at = text.find("draft").unwrap();
    e.select(at..at);
    e.insert("new ");
    let a = anchor(&e);
    assert_eq!((a.block, a.start, a.end, a.detached), (3, 20, 31, false));
    let back = Editor::decode(&e.encode());
    assert_eq!(back.reviews()[0].anchor.as_ref().unwrap().start, 20);
}

#[test]
fn deleting_the_quote_detaches_and_undo_reattaches() {
    let mut e = with_review();
    let text = e.text().to_string();
    let at = text.find("weak phrase").unwrap();
    e.select(at..at + "weak phrase".len());
    e.insert("good line");
    assert!(anchor(&e).detached);
    assert!(
        Editor::decode(&e.encode()).reviews()[0]
            .anchor
            .as_ref()
            .unwrap()
            .detached
    );
    assert!(e.undo());
    let a = anchor(&e);
    assert!(!a.detached);
    assert_eq!((a.block, a.start, a.end), (2, 16, 27));
}

#[test]
fn markdown_edited_elsewhere_remaps_reviews_on_open() {
    let file = with_review().encode();
    let edited = file.replacen("The draft", "Intro.\n\nThe draft", 1);
    let back = Editor::decode(&edited);
    assert!(back.note().is_some());
    let a = back.reviews()[0].anchor.clone().unwrap();
    assert_eq!((a.block, a.start, a.detached), (4, 16, false));
}

#[test]
fn set_reviews_keeps_the_first_of_each_id_and_is_not_an_undo_step() {
    let mut e = ed("Hello there");
    let item = comment("r1", 0, 6, "there", "Hello ", "");
    assert!(e.set_reviews(vec![item.clone(), item.clone()]));
    assert_eq!(e.reviews().len(), 1);
    assert!(!e.can_undo());
    assert!(!e.set_reviews(vec![item]));
}

// --- Vim wrapped lines and pages ------------------------------------------------------------

/// Wraps every block after five graphemes; a half page is three lines.
struct FiveWide<'a> {
    texts: Vec<String>,
    jk: bool,
    asked: &'a mut usize,
}

impl VimLayout for FiveWide<'_> {
    fn block_lines(&mut self, block: usize) -> Vec<VisualLine> {
        *self.asked += 1;
        let mut lines: Vec<VisualLine> = Vec::new();
        for (i, (offset, _)) in self.texts[block].char_indices().enumerate() {
            if i % 5 == 0 {
                lines.push(VisualLine::default());
            }
            lines.last_mut().unwrap().items.push(VisualItem {
                offset,
                left: (i % 5) as f32 * 10.0,
                width: 10.0,
            });
        }
        lines
    }

    fn half_page_lines(&self) -> usize {
        3
    }

    fn wrapped_jk(&self) -> bool {
        self.jk
    }
}

fn layout_for<'a>(e: &Editor, jk: bool, asked: &'a mut usize) -> FiveWide<'a> {
    FiveWide {
        texts: e.blocks().iter().map(|b| b.text()).collect(),
        jk,
        asked,
    }
}

fn vim(text: &str) -> Editor {
    let mut e = ed(text);
    e.set_vim(true);
    e.select(0..0);
    e
}

#[test]
fn ctrl_d_and_ctrl_u_move_half_a_page_with_counts() {
    let text: Vec<String> = (0..40).map(|i| format!("line {i}")).collect();
    let mut e = vim(&text.join("\n"));
    e.set_vim_half_page(10);
    assert!(e.key("Ctrl+D"));
    assert_eq!(e.caret(), e.lines()[10].range.start);
    e.key("2");
    e.key("Ctrl+D");
    assert_eq!(e.caret(), e.lines()[30].range.start);
    e.key("Ctrl+U");
    assert_eq!(e.caret(), e.lines()[20].range.start);
    e.key("d");
    e.key("Ctrl+D");
    assert_eq!(e.vim_pending(), "");
    assert_eq!(e.blocks().len(), 40);
}

#[test]
fn gj_and_gk_follow_wrapped_lines_from_the_layout() {
    let mut e = vim("abcdefghij\nxy");
    let mut asked = 0;
    let mut layout = layout_for(&e, false, &mut asked);
    e.key("l");
    e.key("l");
    assert!(e.key_with_layout("g", &mut layout));
    assert!(e.key_with_layout("j", &mut layout));
    assert_eq!(e.caret(), 7);
    e.key_with_layout("g", &mut layout);
    e.key_with_layout("j", &mut layout);
    assert_eq!(e.caret(), 12);
    e.key_with_layout("g", &mut layout);
    e.key_with_layout("k", &mut layout);
    assert_eq!(e.caret(), 7);
    // Plain j still goes by whole lines when the layout does not wrap j and k.
    e.key_with_layout("k", &mut layout);
    assert_eq!(e.caret(), 2);
    e.key_with_layout("j", &mut layout);
    assert_eq!(e.caret(), 12);
    assert!(asked > 0);
}

#[test]
fn wrapped_j_keeps_operators_linewise_and_extends_visual() {
    let mut e = vim("abcdefghij\nxy\nlast");
    let mut asked = 0;
    let mut layout = layout_for(&e, true, &mut asked);
    e.key_with_layout("j", &mut layout);
    assert_eq!(e.caret(), 5);
    e.key_with_layout("v", &mut layout);
    e.key_with_layout("j", &mut layout);
    assert_eq!(e.vim_mode(), VimMode::Visual);
    assert_eq!(e.selection(), 5..12);
    e.key_with_layout("Escape", &mut layout);
    e.select(0..0);
    e.key_with_layout("d", &mut layout);
    e.key_with_layout("j", &mut layout);
    assert_eq!(e.text(), "last");
    e.key("Ctrl+D");
    assert_eq!(e.caret(), 0);
}

#[test]
fn ctrl_d_uses_the_layout_page() {
    let mut e = vim("abcdefghijklmnopqrst\nend");
    let mut asked = 0;
    let mut layout = layout_for(&e, false, &mut asked);
    e.key_with_layout("Ctrl+D", &mut layout);
    assert_eq!(e.caret(), 15);
    e.key_with_layout("Ctrl+U", &mut layout);
    assert_eq!(e.caret(), 0);
}

#[test]
fn vim_move_to_byte_respects_counts_operators_and_visual() {
    let mut e = vim("one\ntwo\nthree\nfour");
    e.key("3");
    assert_eq!(e.vim_count(), Some(3));
    assert!(e.vim_move_to_byte(14));
    assert_eq!(e.caret(), 14);
    assert_eq!(e.vim_count(), None);
    e.select(0..0);
    e.key("v");
    e.vim_move_to_byte(5);
    assert_eq!(e.selection(), 0..6);
    e.key("Escape");
    e.select(4..4);
    e.key("2");
    e.key("d");
    assert_eq!(e.vim_count(), Some(2));
    e.vim_move_to_byte(8);
    assert_eq!(e.text(), "one\nfour");
    assert_eq!(e.vim_register(), Some(("two\nthree", true)));
    e.set_vim(false);
    e.vim_move_to_byte(2);
    assert_eq!(e.selection(), 2..2);
}
