//! Comprehensive tests for automatic lists (bullets, numbered lists, GFM checkboxes),
//! native `BlockKind::Task(bool)` editing, Vim `o`/`O`, Markdown & HTML round-trips,
//! Alternatives/ghost/Review preservation, and `md_format` task support.

use editor::review::{Anchor, Kind, ReviewItem, Scope as ReviewScope, Status};
use editor::{BlockKind, ClipboardPayload, Editor, LineKind, Scope, VimMode};

fn ed(text: &str) -> Editor {
    let mut e = Editor::new(text.to_string());
    e.set_time_ms(0);
    e.set_seed(11);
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

#[test]
fn auto_lists_defaults_on_while_full_autoformat_stays_off() {
    let mut e = ed("");
    assert!(!e.autoformat_enabled());
    assert!(e.auto_lists_enabled());

    // Inline marks, headings, quotes, and fences stay literal when autoformat is false.
    type_keys(&mut e, "# **bold** *italic* `code`");
    assert_eq!(e.lines()[0].kind, LineKind::Paragraph);
    assert_eq!(e.text(), "# **bold** *italic* `code`");
    assert!(e.spans().iter().all(|s| !s.bold && !s.italic && !s.code));

    let mut q = ed("");
    type_keys(&mut q, "> quote");
    assert_eq!(q.lines()[0].kind, LineKind::Paragraph);
    assert_eq!(q.text(), "> quote");

    let mut f = ed("");
    type_keys(&mut f, "```code");
    assert_eq!(f.lines()[0].kind, LineKind::Paragraph);
    assert_eq!(f.text(), "```code");
}

#[test]
fn auto_list_triggers_on_paragraph_for_bullets_numbers_and_tasks() {
    for (typed, expected_kind, expected_text) in [
        ("- first", LineKind::Bullet, "first"),
        ("* star", LineKind::Bullet, "star"),
        ("+ plus", LineKind::Bullet, "plus"),
        ("1. one", LineKind::Numbered(1), "one"),
        ("42. answer", LineKind::Numbered(1), "answer"),
        ("123456789. nine", LineKind::Numbered(1), "nine"),
        ("[] open", LineKind::Task(false), "open"),
        ("[ ] open", LineKind::Task(false), "open"),
        ("[x] done", LineKind::Task(true), "done"),
        ("[X] done", LineKind::Task(true), "done"),
    ] {
        let mut e = ed("");
        type_keys(&mut e, typed);
        assert_eq!(e.lines()[0].kind, expected_kind, "typed={typed}");
        assert_eq!(e.text(), expected_text, "typed={typed}");
    }

    // Direct single-insert prefixes on P (e.g. IME commit of "- [ ] " or "* [x] ").
    for (prefix, expected_kind) in [
        ("- [] ", LineKind::Task(false)),
        ("- [ ] ", LineKind::Task(false)),
        ("* [ ] ", LineKind::Task(false)),
        ("+ [ ] ", LineKind::Task(false)),
        ("- [x] ", LineKind::Task(true)),
        ("- [X] ", LineKind::Task(true)),
        ("* [x] ", LineKind::Task(true)),
        ("* [X] ", LineKind::Task(true)),
        ("+ [x] ", LineKind::Task(true)),
        ("+ [X] ", LineKind::Task(true)),
    ] {
        let mut e = ed("");
        assert!(e.insert(prefix));
        assert_eq!(e.lines()[0].kind, expected_kind, "prefix={prefix:?}");
        assert_eq!(e.text(), "", "prefix={prefix:?}");
    }

    // 10-digit ordered marker must not trigger (CommonMark 1..=9 digits).
    let mut e = ed("");
    type_keys(&mut e, "1234567890. nope");
    assert_eq!(e.lines()[0].kind, LineKind::Paragraph);
    assert_eq!(e.text(), "1234567890. nope");
}

#[test]
fn two_step_bullet_then_checkbox_typing_flow() {
    for (seq, expected_kind, expected_text) in [
        ("- [ ] buy milk", LineKind::Task(false), "buy milk"),
        ("- [] buy milk", LineKind::Task(false), "buy milk"),
        ("- [x] shipped", LineKind::Task(true), "shipped"),
        ("- [X] shipped", LineKind::Task(true), "shipped"),
        ("* [ ] star task", LineKind::Task(false), "star task"),
        ("+ [x] plus done", LineKind::Task(true), "plus done"),
    ] {
        let mut e = ed("");
        type_keys(&mut e, seq);
        assert_eq!(e.lines()[0].kind, expected_kind, "seq={seq}");
        assert_eq!(e.text(), expected_text, "seq={seq}");
    }
}

#[test]
fn immediate_undo_reverts_auto_list_conversion_to_literal_marker() {
    // 1. Bullet marker `- ` -> immediate Cmd+Z restores literal `- `.
    let mut e = ed("");
    type_keys(&mut e, "- ");
    assert_eq!(e.lines()[0].kind, LineKind::Bullet);
    assert_eq!(e.text(), "");
    assert!(e.undo());
    assert_eq!(e.lines()[0].kind, LineKind::Paragraph);
    assert_eq!(e.text(), "- ");

    // 2. Two-step `- ` + `[ ] ` -> immediate Cmd+Z restores literal `[ ] ` inside bullet,
    //    then next undo steps back to empty bullet, then literal `- `.
    let mut t = ed("");
    type_keys(&mut t, "- ");
    assert_eq!(t.lines()[0].kind, LineKind::Bullet);
    t.set_time_ms(5000);
    type_keys(&mut t, "[ ] ");
    assert_eq!(t.lines()[0].kind, LineKind::Task(false));
    assert_eq!(t.text(), "");

    assert!(t.undo());
    assert_eq!(t.lines()[0].kind, LineKind::Bullet);
    assert_eq!(t.text(), "[ ] ");

    assert!(t.undo());
    assert_eq!(t.lines()[0].kind, LineKind::Bullet);
    assert_eq!(t.text(), "");

    assert!(t.undo());
    assert_eq!(t.lines()[0].kind, LineKind::Paragraph);
    assert_eq!(t.text(), "- ");
}

#[test]
fn auto_lists_disabled_and_non_trigger_contexts() {
    // Disabled explicitly (as OverflowEditor does).
    let mut off = ed("");
    off.set_auto_lists(false);
    assert!(!off.auto_lists_enabled());
    type_keys(&mut off, "- [ ] keep literal");
    assert_eq!(off.lines()[0].kind, LineKind::Paragraph);
    assert_eq!(off.text(), "- [ ] keep literal");

    // Mid-line dash does not trigger.
    let mut mid = ed("hello");
    type_keys(&mut mid, " - world");
    assert_eq!(mid.lines()[0].kind, LineKind::Paragraph);
    assert_eq!(mid.text(), "hello - world");

    // Inside code block does not trigger.
    let mut code = Editor::decode("```\n\n```\n");
    code.select(0..0);
    type_keys(&mut code, "- not a bullet");
    assert_eq!(code.lines()[0].kind, LineKind::Code);
    assert_eq!(code.text(), "- not a bullet");

    // Inside table cell does not trigger.
    let mut tbl = Editor::decode("| A | B |\n| - | - |\n|  | x |\n");
    let cell_pos = tbl.lines()[1].range.start;
    tbl.select(cell_pos..cell_pos);
    type_keys(&mut tbl, "- cell");
    assert_eq!(tbl.lines()[1].kind, LineKind::TableRow);
    assert!(tbl.blocks()[1].text().starts_with("- cell"));

    // Inside inline-code run does not trigger.
    let mut inline_code = ed("`x`");
    inline_code.select(0..3);
    inline_code.toggle_code();
    inline_code.select(0..0);
    // Replace inside code run: set code mark on "- " directly.
    let mut ic = Editor::decode("`-`");
    ic.select(1..1);
    // Insert space right after `-` inside inline code -> should NOT convert to Ul.
    ic.insert(" ");
    assert_eq!(ic.lines()[0].kind, LineKind::Paragraph);

    // Paste plain never triggers auto-lists.
    let mut p = ed("");
    p.paste_plain("- ");
    assert_eq!(p.lines()[0].kind, LineKind::Paragraph);
    assert_eq!(p.text(), "- ");

    // IME composition never triggers auto-lists.
    let mut ime = ed("");
    ime.composition_begin();
    ime.composition_update(None, "- ");
    assert_eq!(ime.lines()[0].kind, LineKind::Paragraph);
    ime.composition_cancel();
}

#[test]
fn enter_continuation_empty_exit_and_backspace_demote() {
    // Non-empty checked Task(true) + Enter spawns UNCHECKED Task(false)!
    let mut e = ed("");
    type_keys(&mut e, "- [x] finished item");
    assert_eq!(e.lines()[0].kind, LineKind::Task(true));
    assert!(e.key("Enter"));
    assert_eq!(e.lines().len(), 2);
    assert_eq!(e.lines()[0].kind, LineKind::Task(true));
    assert_eq!(e.lines()[1].kind, LineKind::Task(false));

    // Empty Task(false) + Enter exits to Blank.
    assert!(e.key("Enter"));
    assert_eq!(e.lines().len(), 2);
    assert_eq!(e.lines()[1].kind, LineKind::Blank);

    // Splitting a checked Task(true) in the middle keeps left checked, right unchecked!
    let mut split = Editor::decode("- [x] first second\n");
    split.select(5..5);
    assert!(split.key("Enter"));
    assert_eq!(split.lines()[0].kind, LineKind::Task(true));
    assert_eq!(split.blocks()[0].text(), "first");
    assert_eq!(split.lines()[1].kind, LineKind::Task(false));
    assert_eq!(split.blocks()[1].text(), " second");

    // Splitting a checked Task(true) at offset 0 inserts an UNCHECKED Task(false) above!
    let mut zero = Editor::decode("- [x] kept\n");
    zero.select(0..0);
    assert!(zero.key("Enter"));
    assert_eq!(zero.lines()[0].kind, LineKind::Task(false));
    assert_eq!(zero.blocks()[0].text(), "");
    assert_eq!(zero.lines()[1].kind, LineKind::Task(true));
    assert_eq!(zero.blocks()[1].text(), "kept");

    // Bullet + Enter continues Ul, empty Enter exits to Blank.
    let mut ul = ed("");
    type_keys(&mut ul, "- one");
    assert!(ul.key("Enter"));
    assert_eq!(ul.lines()[1].kind, LineKind::Bullet);
    assert!(ul.key("Enter"));
    assert_eq!(ul.lines()[1].kind, LineKind::Blank);

    // Numbered + Enter continues Ol (numbering 1, 2), empty Enter exits to Blank.
    let mut ol = ed("");
    type_keys(&mut ol, "1. alpha");
    assert!(ol.key("Enter"));
    assert_eq!(ol.lines()[0].kind, LineKind::Numbered(1));
    assert_eq!(ol.lines()[1].kind, LineKind::Numbered(2));
    assert!(ol.key("Enter"));
    assert_eq!(ol.lines()[1].kind, LineKind::Blank);

    // Backspace at offset 0 demotes Ul/Ol/Task(_) to P/Blank without merging upward.
    let mut bs = Editor::decode("lead\n- [x] task\n- bullet\n1. num\n");
    let task_start = bs.lines()[1].range.start;
    bs.select(task_start..task_start);
    assert!(bs.key("Backspace"));
    assert_eq!(bs.lines()[1].kind, LineKind::Paragraph);
    assert_eq!(bs.blocks()[1].text(), "task");

    let empty_task = Editor::decode("- [ ] ");
    let mut et = empty_task;
    et.select(0..0);
    assert!(et.key("Backspace"));
    assert_eq!(et.lines()[0].kind, LineKind::Blank);
}

#[test]
fn vim_normal_o_and_shift_o_continue_non_empty_lists_and_tasks() {
    let mut e = Editor::decode("- bullet\n1. num\n- [x] done\n");
    e.set_vim(true);
    assert_eq!(e.vim_mode(), VimMode::Normal);

    // On non-empty Ul: `o` opens a new Ul below.
    e.select(0..0);
    assert!(e.key("o"));
    assert_eq!(e.vim_mode(), VimMode::Insert);
    assert_eq!(e.lines()[1].kind, LineKind::Bullet);
    assert!(e.key("Escape"));

    // On empty Ul: `o` opens a Blank line below.
    assert!(e.key("o"));
    assert_eq!(e.lines()[2].kind, LineKind::Blank);
    assert!(e.key("Escape"));

    // On non-empty checked Task(true): `o` and `O` open UNCHECKED Task(false)!
    let mut t = Editor::decode("- [x] done\n");
    t.set_vim(true);
    t.select(0..0);
    assert!(t.key("o"));
    assert_eq!(t.lines()[0].kind, LineKind::Task(true));
    assert_eq!(t.lines()[1].kind, LineKind::Task(false));
    assert!(t.key("Escape"));

    // Back to block 0, `O` opens an UNCHECKED Task(false) above.
    t.select(0..0);
    assert!(t.key("O"));
    assert_eq!(t.lines()[0].kind, LineKind::Task(false));
    assert_eq!(t.lines()[1].kind, LineKind::Task(true));
}

#[test]
fn toggle_task_list_and_toggle_task_checked_preserve_caret_and_undo_atomically() {
    let mut e = Editor::decode("- [ ] alpha\n- [x] beta\nplain\n");
    // Caret in middle of "plain"
    let plain_mid = e.lines()[2].range.start + 2;
    e.select(plain_mid..plain_mid);

    // Clicking block 0 toggles Task(false) -> Task(true) without moving caret.
    assert!(e.toggle_task_checked(0));
    assert_eq!(e.lines()[0].kind, LineKind::Task(true));
    assert_eq!(e.selection(), plain_mid..plain_mid);
    assert!(e.undo());
    assert_eq!(e.lines()[0].kind, LineKind::Task(false));
    assert_eq!(e.selection(), plain_mid..plain_mid);

    // Non-task block returns false.
    assert!(!e.toggle_task_checked(2));

    // toggle_task_checked_at_selection on a plain line converts it to Task(false).
    assert!(e.toggle_task_checked_at_selection());
    assert_eq!(e.lines()[2].kind, LineKind::Task(false));
    // Pressing again flips it to Task(true).
    assert!(e.toggle_task_checked_at_selection());
    assert_eq!(e.lines()[2].kind, LineKind::Task(true));
    // Pressing again flips it back to Task(false).
    assert!(e.toggle_task_checked_at_selection());
    assert_eq!(e.lines()[2].kind, LineKind::Task(false));

    // toggle_task_list on a mixed selection of checked + unchecked tasks demotes all to P.
    let start = e.lines()[0].range.start;
    let end = e.lines()[1].range.end;
    e.select(start..end);
    assert!(e.toggle_task_list());
    assert_eq!(e.lines()[0].kind, LineKind::Paragraph);
    assert_eq!(e.lines()[1].kind, LineKind::Paragraph);
}

#[test]
fn gfm_markdown_and_html_round_trips() {
    let md = "# Plan\n\n- [ ] Draft intro\n- [x] Polish **ending**\n- [ ] \n";
    let e = Editor::decode(md);
    assert_eq!(e.lines()[0].kind, LineKind::Heading(1));
    assert_eq!(e.lines()[2].kind, LineKind::Task(false));
    assert_eq!(e.lines()[3].kind, LineKind::Task(true));
    assert_eq!(e.lines()[4].kind, LineKind::Task(false));
    assert_eq!(e.blocks()[4].text(), "");

    // Pure GFM task list saves cleanly with ZERO `<!-- thoughtbox` HTML comment!
    let encoded = e.encode();
    assert!(
        !encoded.contains("<!-- thoughtbox"),
        "pure task list should not need thoughtbox record:\n{encoded}"
    );
    assert_eq!(
        encoded,
        "- [ ] Draft intro\n- [x] Polish **ending**\n- [ ] \n"
            .replace("- [ ] Draft", "# Plan\n\n- [ ] Draft")
    );
    assert_eq!(Editor::decode(&encoded).blocks(), e.blocks());

    // Word count excludes `- [ ] ` markers.
    assert_eq!(e.word_count(), 5); // Plan + Draft + intro + Polish + ending

    // Semantic HTML copy + paste round-trip.
    let html = editor::paste::blocks_to_semantic_html(e.blocks());
    assert!(html.contains("<ul data-task-list>"), "html={html}");
    assert!(html.contains("data-checked=\"false\""), "html={html}");
    assert!(html.contains("data-checked=\"true\""), "html={html}");

    let mut dst = ed("");
    assert!(dst.paste_rich(&ClipboardPayload::with_html(e.markdown(), html)));
    assert_eq!(dst.blocks()[2].kind, BlockKind::Task(false));
    assert_eq!(dst.blocks()[2].text(), "Draft intro");
    assert_eq!(dst.blocks()[3].kind, BlockKind::Task(true));
    assert_eq!(dst.blocks()[3].text(), "Polish ending");

    // External GitHub/Notion-style HTML with `<input type="checkbox">` (including `<p>` wrapper).
    let github_html = "<ul><li><p><input type=\"checkbox\" disabled> Open item</p></li><li><input type=\"checkbox\" checked> Done item</li></ul>";
    let parsed = editor::paste::parse_clipboard_html(github_html);
    assert_eq!(parsed.len(), 2);
    assert_eq!(parsed[0].kind, BlockKind::Task(false));
    assert_eq!(parsed[0].text(), "Open item");
    assert_eq!(parsed[1].kind, BlockKind::Task(true));
    assert_eq!(parsed[1].text(), "Done item");

    // Markdown paste with indented/varied markers.
    let mut md_dst = ed("");
    assert!(md_dst.paste_rich(&ClipboardPayload::plain(
        "- [ ] first\n  * [X] second\n+ [x] third"
    )));
    assert_eq!(md_dst.blocks()[0].kind, BlockKind::Task(false));
    assert_eq!(md_dst.blocks()[1].kind, BlockKind::Task(true));
    assert_eq!(md_dst.blocks()[2].kind, BlockKind::Task(true));
}

#[test]
fn alternatives_saved_runs_ghost_and_reviews_survive_task_toggle_and_round_trip() {
    let mut e = Editor::decode("- [ ] Write the quick draft today.\n");
    // Word alternative on "quick"
    e.select(10..15);
    let word_id = e.create_group_with_scope(Scope::Word).unwrap();
    e.add_variant(&word_id, "crisp");
    assert_eq!(e.text(), "Write the crisp draft today.");

    // Sentence alternative wrapping the whole line (with saved_runs holding nested word alt!)
    e.select(0..e.text().len());
    let sent_id = e.create_group_with_scope(Scope::Sentence).unwrap();
    e.add_variant(&sent_id, "Ship the final note.");
    assert_eq!(e.text(), "Ship the final note.");
    // Cycle back to variant 0 -> nested word group restores via saved_runs!
    assert!(e.cycle(-1));
    assert_eq!(e.text(), "Write the crisp draft today.");

    // Ghost "today"
    let today_start = e.text().find("today").unwrap();
    e.select(today_start..(today_start + 5));
    assert!(e.toggle_ghost());

    // Add Review anchor on "crisp"
    let crisp_start = e.text().find("crisp").unwrap();
    assert!(e.set_reviews(vec![ReviewItem {
        id: "rev_task_1".into(),
        status: Status::Open,
        kind: Kind::Comment,
        scope: ReviewScope::Inline,
        author: Some("reviewer".into()),
        created_at: 1,
        body: "Nice word choice".into(),
        suggestion: None,
        anchor: Some(Anchor {
            context_before: "the ".into(),
            context_after: " draft".into(),
            ..Anchor::new(0, crisp_start, crisp_start + 5, "crisp")
        }),
    }]));

    // Toggle checkbox checked -> alternatives, ghost, and review anchor stay 100% intact!
    assert!(e.toggle_task_checked(0));
    assert_eq!(e.lines()[0].kind, LineKind::Task(true));
    assert_eq!(e.alternatives().len(), 2);
    assert!(e.spans().iter().any(|s| s.ghost));
    let anchor = e.reviews()[0].anchor.as_ref().unwrap();
    assert_eq!(anchor.block, 0);
    assert_eq!(anchor.start, crisp_start);
    assert_eq!(anchor.end, crisp_start + 5);

    // Encode & decode round-trip preserves checked task + alternatives + saved_runs + ghost + review!
    let saved = e.encode();
    let reopened = Editor::decode(&saved);
    assert_eq!(reopened.lines()[0].kind, LineKind::Task(true));
    assert_eq!(reopened.text(), e.text());
    assert_eq!(reopened.alternatives().len(), 2);
    assert!(reopened.spans().iter().any(|s| s.ghost));
    assert_eq!(reopened.reviews().len(), 1);
    assert_eq!(reopened.reviews()[0].anchor, e.reviews()[0].anchor);
}

#[test]
fn md_format_promotes_raw_tasks_trims_whitespace_and_groups_cleanly() {
    let mut e = Editor::new(
        "# Checklist ##\n  - [ ]   Buy coffee   \n- [X]  Send email \nPlain follow-up".into(),
    );
    assert!(e.format_markdown());
    assert_eq!(
        e.markdown(),
        "# Checklist\n\n- [ ] Buy coffee\n- [x] Send email\n\nPlain follow-up"
    );
    assert_eq!(e.blocks()[2].kind, BlockKind::Task(false));
    assert_eq!(e.blocks()[3].kind, BlockKind::Task(true));
    // Idempotent on second run.
    assert!(!e.format_markdown());
}
