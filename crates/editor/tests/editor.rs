//! The editor API, end to end.

use editor::{Editor, LineKind, VimMode};

fn ed(text: &str) -> Editor {
    let mut e = Editor::new(text.to_string());
    e.set_time_ms(0);
    e.set_seed(7);
    e
}

#[test]
fn new_text_and_caret_at_end() {
    let e = ed("Hello\n\nWorld");
    assert_eq!(e.text(), "Hello\n\nWorld");
    assert_eq!(e.selection(), 12..12);
    assert_eq!(e.lines()[1].kind, LineKind::Blank);
    assert_eq!(e.encode(), "Hello\n\nWorld\n");
}

#[test]
fn insert_replaces_the_selection_and_undo_redo_restore_it() {
    let mut e = ed("Hello world");
    e.select(6..11);
    assert!(e.insert("there"));
    assert_eq!(e.text(), "Hello there");
    assert_eq!(e.selection(), 11..11);
    assert!(e.undo());
    assert_eq!(e.text(), "Hello world");
    assert_eq!(e.selection(), 6..11);
    assert!(e.redo());
    assert_eq!(e.text(), "Hello there");
    assert!(!e.redo());
}

#[test]
fn typing_coalesces_in_bursts_and_breaks_on_a_new_place() {
    let mut e = ed("");
    e.insert("a");
    e.set_time_ms(300);
    e.insert("b");
    e.set_time_ms(1500);
    e.insert("c");
    assert_eq!(e.text(), "abc");
    e.undo();
    assert_eq!(e.text(), "ab");
    e.undo();
    assert_eq!(e.text(), "");
    e.redo();
    e.redo();
    e.select(0..0);
    e.insert("X");
    e.undo();
    assert_eq!(e.text(), "abc");
}

#[test]
fn return_backspace_and_delete() {
    let mut e = ed("Hello world");
    e.select(5..5);
    e.insert("\n");
    assert_eq!(e.text(), "Hello\n world");
    assert_eq!(e.selection(), 6..6);
    e.backspace();
    assert_eq!(e.text(), "Hello world");
    e.select(5..5);
    e.delete_forward();
    assert_eq!(e.text(), "Helloworld");
    e.key("Backspace");
    assert_eq!(e.text(), "Hellworld");
    e.select(2..7);
    e.key("Backspace");
    assert_eq!(e.text(), "Held");
}

#[test]
fn utf8_offsets_never_split_a_character() {
    let mut e = ed("a👍🏽b é");
    e.select(2..2);
    assert_eq!(e.selection(), 1..1, "inside the emoji floors to its start");
    e.select(1..9);
    assert_eq!(e.copy().as_deref(), Some("👍🏽"));
    e.select(9..9);
    e.backspace();
    assert_eq!(e.text(), "ab é");
}

#[test]
fn headings_and_blocks_are_line_kinds_not_text() {
    let mut e = ed("Title\nBody");
    e.select(0..0);
    e.toggle_heading(1);
    assert_eq!(e.text(), "Title\nBody");
    assert_eq!(e.lines()[0].kind, LineKind::Heading(1));
    e.select(7..7);
    e.toggle_numbered_list();
    assert_eq!(e.lines()[1].kind, LineKind::Numbered(1));
    assert_eq!(e.encode(), "# Title\n1. Body\n");
    let back = Editor::decode(&e.encode());
    assert_eq!(back.text(), "Title\nBody");
    assert_eq!(back.lines()[0].kind, LineKind::Heading(1));
    e.undo();
    assert_eq!(e.lines()[1].kind, LineKind::Paragraph);
}

#[test]
fn typed_hashes_stay_plain_and_are_escaped_on_save() {
    let mut e = ed("");
    e.insert("# not a heading");
    assert_eq!(e.lines()[0].kind, LineKind::Paragraph);
    assert_eq!(e.encode(), "\\# not a heading\n");
    assert_eq!(Editor::decode(&e.encode()).text(), "# not a heading");
}

#[test]
fn bold_italic_and_spans() {
    let mut e = ed("make it bold now");
    e.select(9..9);
    assert!(e.toggle_bold());
    let spans = e.spans();
    let bold: Vec<_> = spans
        .iter()
        .filter(|s| s.bold)
        .map(|s| s.range.clone())
        .collect();
    assert_eq!(bold, vec![8..12]);
    e.select(0..4);
    e.toggle_italic();
    assert_eq!(e.encode(), "*make* it **bold** now\n");
    e.select(8..12);
    e.toggle_bold();
    assert_eq!(e.encode(), "*make* it bold now\n");
    assert!(e.undo());
    assert_eq!(e.encode(), "*make* it **bold** now\n");
    let back = Editor::decode("A **b** and *i*\n");
    assert!(back.spans().iter().any(|s| s.bold && s.range == (2..3)));
    assert_eq!(back.text(), "A b and i");
}

#[test]
fn typing_inside_bold_stays_bold() {
    let mut e = Editor::decode("**bold**\n");
    e.select(2..2);
    e.insert("XY");
    assert_eq!(e.encode(), "**boXYld**\n");
}

#[test]
fn alternatives_create_add_cycle_and_save() {
    let mut e = ed("It is a test of things.");
    e.select(9..9);
    let id = e.create_group().expect("group");
    assert_eq!(
        e.encode(),
        "It is a test of things.\n",
        "a group of one is not saved"
    );
    assert_eq!(e.add_variant(&id, "trial"), Some(1));
    assert_eq!(e.text(), "It is a trial of things.");
    let alts = e.alternatives();
    assert_eq!(alts.len(), 1);
    assert_eq!(alts[0].range, 8..13);
    assert_eq!((alts[0].variants, alts[0].active), (2, 1));
    e.select(10..10);
    assert!(e.cycle(1));
    assert_eq!(e.text(), "It is a test of things.");
    assert_eq!(
        e.selection(),
        12..12,
        "the caret goes to the end of the new text"
    );
    assert!(e.cycle(-1));
    assert_eq!(e.text(), "It is a trial of things.");
    let file = e.encode();
    assert!(
        file.starts_with("It is a trial of things.\n\n<!-- thoughtbox {\"version\":1,"),
        "{file}"
    );
    let mut back = Editor::decode(&file);
    assert_eq!(back.text(), "It is a trial of things.");
    assert_eq!(back.alternatives()[0].range, 8..13);
    back.select(9..9);
    assert!(back.cycle(1));
    assert_eq!(back.text(), "It is a test of things.");
}

#[test]
fn cycling_a_word_group_fixes_the_article() {
    let mut e = ed("It is a test.");
    e.select(9..9);
    let id = e.create_group().unwrap();
    e.add_variant(&id, "idea");
    assert_eq!(e.text(), "It is an idea.");
    e.select(10..10);
    e.cycle(1);
    assert_eq!(e.text(), "It is a test.");
}

#[test]
fn cycling_is_not_an_undo_step() {
    let mut e = ed("one two");
    e.select(0..3);
    let id = e.create_group().unwrap();
    e.add_variant(&id, "uno");
    e.select(1..1);
    e.cycle(1);
    assert_eq!(e.text(), "one two");
    e.undo();
    assert_eq!(
        e.text(),
        "one two",
        "undo takes back the added version, not the swap"
    );
    assert!(e.alternatives().is_empty());
}

#[test]
fn cycling_with_a_selection_selects_the_new_version() {
    let mut e = ed("Whole paragraph. Two sentences.");
    e.select(0..31);
    let id = e.create_group().unwrap();
    assert_eq!(e.target().unwrap().scope, editor::Scope::Paragraph);
    e.add_variant(&id, "One.");
    e.select(0..4);
    assert!(e.cycle(1));
    assert_eq!(e.text(), "Whole paragraph. Two sentences.");
    assert_eq!(e.selection(), 0..31);
    assert_eq!(e.lines()[0].group.as_deref(), Some(id.as_str()));
}

#[test]
fn ghost_and_revive() {
    let mut e = ed("Keep this. Drop this.");
    e.select(11..21);
    assert!(e.toggle_ghost());
    assert!(e.spans().iter().any(|s| s.ghost && s.range == (11..21)));
    assert_eq!(e.markdown(), "Keep this.");
    let file = e.encode();
    assert!(file.contains("<span data-ghost>Drop this.</span>"));
    assert_eq!(Editor::decode(&file).spans(), e.spans());
    e.select(13..13);
    assert!(e.toggle_ghost());
    assert!(!e.spans().iter().any(|s| s.ghost));
}

#[test]
fn ghost_requires_at_least_one_complete_word_but_always_revives() {
    let mut e = ed("something else. I see a dog. hello world");

    // Sub-word prefix ('som'), infix ('meth'), suffix ('ing'), single char ('s') -> rejected.
    for range in [0..3, 2..6, 6..9, 0..1] {
        e.select(range.clone());
        assert_eq!(
            e.ghost_will_revive(),
            None,
            "sub-word {range:?} must not be ghostable"
        );
        assert!(
            !e.toggle_ghost(),
            "sub-word {range:?} must not toggle ghost"
        );
        assert!(e.spans().iter().all(|s| !s.ghost));
    }

    // Punctuation-only ('.'), whitespace-only (' '), and two half-words ('lo wo') -> rejected.
    let dot = e.text().find('.').unwrap();
    let space = e.text().find(' ').unwrap();
    let hello = e.text().find("hello world").unwrap();
    for range in [dot..dot + 1, space..space + 1, hello + 3..hello + 8] {
        e.select(range.clone());
        assert_eq!(e.ghost_will_revive(), None);
        assert!(!e.toggle_ghost());
        assert!(e.spans().iter().all(|s| !s.ghost));
    }

    // Standalone 1-letter words ('I', 'a') -> allowed.
    let i_pos = e.text().find("I see").unwrap();
    e.select(i_pos..i_pos + 1);
    assert_eq!(e.ghost_will_revive(), Some(false));
    assert!(e.toggle_ghost());
    assert!(
        e.spans()
            .iter()
            .any(|s| s.ghost && s.range == (i_pos..i_pos + 1))
    );
    assert!(e.toggle_ghost()); // revive

    let a_pos = e.text().find(" a ").unwrap() + 1;
    e.select(a_pos..a_pos + 1);
    assert_eq!(e.ghost_will_revive(), Some(false));
    assert!(e.toggle_ghost());
    assert!(
        e.spans()
            .iter()
            .any(|s| s.ghost && s.range == (a_pos..a_pos + 1))
    );
    assert!(e.toggle_ghost()); // revive

    // Full word + trailing punctuation ('dog.') -> allowed.
    let dog_pos = e.text().find("dog.").unwrap();
    e.select(dog_pos..dog_pos + 4);
    assert_eq!(e.ghost_will_revive(), Some(false));
    assert!(e.toggle_ghost());
    assert!(
        e.spans()
            .iter()
            .any(|s| s.ghost && s.range == (dog_pos..dog_pos + 4))
    );
    assert!(e.toggle_ghost()); // revive

    // Collapsed caret inside 'something' expands to the full word -> allowed.
    e.select(4..4);
    assert_eq!(e.ghost_will_revive(), Some(false));
    assert!(e.toggle_ghost());
    assert!(e.spans().iter().any(|s| s.ghost && s.range == (0..9)));

    // Reviving from a sub-word selection ('meth') inside the ghosted word -> allowed.
    e.select(2..6);
    assert_eq!(e.ghost_will_revive(), Some(true));
    assert!(e.toggle_ghost());
    assert!(e.spans().iter().all(|s| !s.ghost));
}

#[test]
fn ghost_plan_enforces_complete_word_minimum_and_allows_revive() {
    use editor::blocks::{ghost_plan, set_ghost, with_runs};
    use editor::{Block, BlockKind, Pos, Run};

    let p = |text: &str| -> Block { with_runs(BlockKind::P, None, vec![Run::plain(text)]) };

    // Sub-word prefix, infix, suffix, and single letter inside "something".
    let one = vec![p("something")];
    for (s, e) in [(0, 3), (2, 6), (6, 9), (0, 1), (4, 5)] {
        assert_eq!(
            ghost_plan(&one, Pos::new(0, s), Pos::new(0, e)),
            None,
            "sub-word {s}..{e} in 'something' must not ghost"
        );
    }

    // Punctuation-only and whitespace-only selections.
    let punct = vec![p("... , —   hello")];
    for (s, e) in [
        (0, 1),
        (0, 3),
        (4, 5),
        (6, 6 + "—".len()),
        (3, 4),
        (9, 12),
        (0, 12),
    ] {
        assert_eq!(
            ghost_plan(&punct, Pos::new(0, s), Pos::new(0, e)),
            None,
            "non-word range {s}..{e} must not ghost"
        );
    }

    // Two partial half-word fragments with no complete word ("lo wo" across "hello world").
    let two = vec![p("hello world")];
    assert_eq!(ghost_plan(&two, Pos::new(0, 3), Pos::new(0, 8)), None);

    // Two partial half-word fragments across blocks ("lo" + "wo").
    let multi = vec![p("hello"), p("world")];
    assert_eq!(ghost_plan(&multi, Pos::new(0, 3), Pos::new(1, 2)), None);

    // Contractions and hyphenated words use the same word boundaries as `word_at`.
    let compound = vec![p("don't half-baked")];
    assert_eq!(ghost_plan(&compound, Pos::new(0, 0), Pos::new(0, 3)), None);
    assert_eq!(ghost_plan(&compound, Pos::new(0, 6), Pos::new(0, 10)), None);
    assert_eq!(
        ghost_plan(&compound, Pos::new(0, 0), Pos::new(0, 5)),
        Some((false, vec![(Pos::new(0, 0), Pos::new(0, 5))]))
    );
    assert_eq!(
        ghost_plan(&compound, Pos::new(0, 6), Pos::new(0, 16)),
        Some((false, vec![(Pos::new(0, 6), Pos::new(0, 16))]))
    );

    // Standalone 1-letter words ('I', 'a'), full word, word+punctuation ('dog.'), multi-word, paragraph.
    let sentence = vec![p("I see a dog.")];
    for (s, e) in [(0, 1), (6, 7), (2, 5), (8, 12), (2, 11), (0, 12)] {
        assert_eq!(
            ghost_plan(&sentence, Pos::new(0, s), Pos::new(0, e)),
            Some((false, vec![(Pos::new(0, s), Pos::new(0, e))])),
            "range {s}..{e} must be allowed"
        );
    }
    assert_eq!(
        ghost_plan(&sentence, Pos::new(0, 11), Pos::new(0, 12)),
        None
    );

    // Collapsed caret inside a word expands via `word_at` to the full word.
    assert_eq!(
        ghost_plan(&one, Pos::new(0, 4), Pos::new(0, 4)),
        Some((false, vec![(Pos::new(0, 0), Pos::new(0, 9))]))
    );

    // Reviving existing ghost text still works from any sub-selection inside it.
    let ghosted = set_ghost(&one, Pos::new(0, 0), Pos::new(0, 9), true);
    for (s, e) in [(0, 1), (0, 3), (2, 6), (6, 9), (4, 4)] {
        assert_eq!(
            ghost_plan(&ghosted, Pos::new(0, s), Pos::new(0, e)),
            Some((true, vec![(Pos::new(0, 0), Pos::new(0, 9))])),
            "reviving from {s}..{e} must always work"
        );
    }
}

#[test]
fn overflow_round_trips() {
    let mut e = ed("Body");
    e.set_overflow("Spare.".into());
    assert_eq!(e.encode(), "Body\n\n<!-- overflow -->\n\nSpare.\n");
    assert_eq!(Editor::decode(&e.encode()).overflow(), "Spare.");
}

#[test]
fn decode_reads_the_original_fixture() {
    let file = "\n# Title here\n\nIt is a test of things.\n\n<!-- write_on {\"version\":1,\"html\":\"<p><br></p><p># <span data-vid=\\\"aaaaaa1\\\">Title here</span></p><p><br></p><p>It is a <span data-vid=\\\"bbbbbb2\\\">test</span> of things.</p>\",\"groups\":{\"aaaaaa1\":{\"scope\":\"sentence\",\"variants\":[\"Title here\",\"Other title\"],\"active\":0},\"bbbbbb2\":{\"scope\":\"word\",\"variants\":[\"test\",\"trial\"],\"active\":0,\"ai\":[\"trial\"]}}} -->\n";
    let e = Editor::decode(file);
    assert_eq!(e.text(), "\nTitle here\n\nIt is a test of things.");
    assert_eq!(e.note(), None);
    assert_eq!(e.lines()[1].kind, LineKind::Heading(1));
    let alts = e.alternatives();
    assert_eq!(
        alts.iter().map(|a| a.range.clone()).collect::<Vec<_>>(),
        vec![1..11, 21..25]
    );
    assert_eq!(
        e.encode(),
        file.replace("<!-- write_on ", "<!-- thoughtbox ")
    );
}

#[test]
fn keys_without_vim() {
    let mut e = ed("");
    for k in ["H", "i", "Space", "t", "h", "e", "r", "e"] {
        assert!(e.key(k));
    }
    assert_eq!(e.text(), "Hi there");
    e.key("Tab");
    assert_eq!(e.text(), "Hi there\t");
    e.key("Shift+Tab");
    assert_eq!(e.text(), "Hi there\t");
    e.key("Left");
    e.key("Shift+Left");
    assert_eq!(e.selection(), 7..8);
    assert!(e.toggle_bold());
    assert!(
        e.spans().iter().any(|s| s.bold && s.range == (7..8)),
        "bold acts on the exact selection"
    );
}

#[test]
fn vim_normal_insert_and_operators() {
    let mut e = ed("one two three\nfour five");
    e.set_vim(true);
    assert_eq!(e.vim_mode(), VimMode::Normal);
    assert_eq!(
        e.selection(),
        22..22,
        "the block caret sits on the last character"
    );
    assert!(!e.insert("x"), "keys are commands in normal mode");
    for k in ["g", "g"] {
        e.key(k);
    }
    assert_eq!(e.selection(), 0..0);
    e.key("w");
    assert_eq!(e.selection(), 4..4);
    e.key("d");
    e.key("w");
    assert_eq!(e.text(), "one three\nfour five");
    e.key("u");
    assert_eq!(e.text(), "one two three\nfour five");
    e.key("Ctrl+R");
    assert_eq!(e.text(), "one three\nfour five");
    e.key("2");
    e.key("x");
    assert_eq!(e.text(), "one ree\nfour five");
    e.key("d");
    e.key("d");
    assert_eq!(e.text(), "four five");
    assert_eq!(e.vim_register(), Some(("one ree", true)));
    e.key("p");
    assert_eq!(e.text(), "four five\none ree");
    e.key("c");
    e.key("w");
    assert_eq!(e.vim_mode(), VimMode::Insert);
    assert!(e.insert("two"));
    assert_eq!(e.text(), "four five\ntwo ree");
    e.key("Escape");
    assert_eq!(e.vim_mode(), VimMode::Normal);
    assert_eq!(
        e.selection(),
        12..12,
        "Escape steps back onto the last typed character"
    );
    e.key("u");
    assert_eq!(
        e.text(),
        "four five\n ree",
        "as in the original, the typing is its own step"
    );
    e.key("u");
    assert_eq!(e.text(), "four five\none ree");
    e.key("A");
    e.insert("!");
    e.key("Escape");
    assert_eq!(e.text(), "four five\none ree!");
    e.key("o");
    e.insert("new");
    e.key("Escape");
    assert_eq!(e.text(), "four five\none ree!\nnew");
    e.key("k");
    e.key("y");
    e.key("y");
    e.key("P");
    assert_eq!(e.text(), "four five\none ree!\none ree!\nnew");
    e.key("I");
    assert_eq!(e.selection(), 10..10);
}

#[test]
fn vim_visual_mode() {
    let mut e = ed("alpha beta gamma");
    e.set_vim(true);
    e.key("0");
    e.key("v");
    e.key("e");
    assert_eq!(e.vim_mode(), VimMode::Visual);
    assert_eq!(e.selection(), 0..5);
    e.key("d");
    assert_eq!(e.text(), " beta gamma");
    assert_eq!(e.vim_mode(), VimMode::Normal);
    e.key("V");
    assert_eq!(e.selection(), 0..11);
    e.key("y");
    assert_eq!(e.vim_register(), Some((" beta gamma", true)));
    e.key("v");
    e.key("Escape");
    assert_eq!(e.vim_mode(), VimMode::Normal);
}

#[test]
fn vim_versions_keys_cycle_groups() {
    let mut e = ed("say hello now");
    e.select(5..5);
    let id = e.create_group().unwrap();
    e.add_variant(&id, "hi");
    e.set_vim(true);
    e.select(4..4);
    assert!(e.key("Tab"));
    assert_eq!(e.text(), "say hello now");
    assert_eq!(
        e.selection(),
        4..4,
        "the block caret rests on the group's first character"
    );
    e.key("Ctrl+N");
    assert_eq!(e.text(), "say hi now");
    e.key("v");
    e.key("Shift+Tab");
    assert_eq!(e.text(), "say hello now");
    assert_eq!(
        e.selection(),
        4..9,
        "visual mode reselects the shown version"
    );
    assert_eq!(e.vim_mode(), VimMode::Visual);
}

#[test]
fn vim_counts_and_motions() {
    let mut e = ed("a b c d e\nline two\nline three");
    e.set_vim(true);
    e.key("g");
    e.key("g");
    e.key("3");
    e.key("w");
    assert_eq!(e.selection(), 6..6);
    e.key("$");
    assert_eq!(e.selection(), 8..8);
    e.key("j");
    assert_eq!(e.selection(), 17..17, "the end-of-line column sticks");
    e.key("G");
    assert_eq!(e.selection(), 19..19);
    e.key("d");
    e.key("k");
    assert_eq!(e.text(), "a b c d e");
    e.key("0");
    e.key("d");
    e.key("$");
    assert_eq!(e.text(), "");
}

#[test]
fn paste_is_its_own_step_and_keeps_lines() {
    let mut e = ed("ab");
    e.select(1..1);
    e.insert("x");
    e.paste("1\n2");
    assert_eq!(e.text(), "ax1\n2b");
    e.undo();
    assert_eq!(e.text(), "axb");
}

#[test]
fn word_line_and_boundary_helpers_match_expectations() {
    let e = ed("alpha beta\nsecond line");
    assert_eq!(e.word_range_at(2), 0..5);
    assert_eq!(e.word_range_at(7), 6..10);
    assert_eq!(e.line_range_at(2), 0..10);
    assert_eq!(e.line_range_at(14), 11..22);
    assert_eq!(e.next_word_boundary(0), 5);
    assert_eq!(e.next_word_boundary(5), 10);
    assert_eq!(e.prev_word_boundary(10), 6);
    assert_eq!(e.prev_word_boundary(6), 0);
}

#[test]
fn edit_variant_and_release_singleton_group() {
    let mut e = ed("A bright morning ahead.");
    e.select(2..8);
    let id = e.create_group_with_scope(editor::Scope::Word).unwrap();
    assert!(e.groups().contains(&id));
    assert!(e.edit_variant(&id, 0, "sunny"));
    assert_eq!(e.text(), "A sunny morning ahead.");
    // Singleton group releases cleanly on close, keeping the text.
    assert!(e.release_singleton_group(&id));
    assert!(!e.groups().contains(&id));
    assert_eq!(e.text(), "A sunny morning ahead.");
}

#[test]
fn ime_composition_cancel_preserves_immediate_prior_typing() {
    let mut e = ed("Hello world");
    e.select(0..0);
    // Type "ab" immediately (within the 700ms undo coalesce window).
    assert!(e.insert("a"));
    assert!(e.insert("b"));
    assert_eq!(e.text(), "abHello world");

    e.composition_begin();
    let r1 = e.composition_update(None, "n");
    assert_eq!(r1, Some(2..3));
    assert_eq!(e.text(), "abnHello world");
    let r2 = e.composition_update(None, "nihon");
    assert_eq!(r2, Some(2..7));
    assert_eq!(e.text(), "abnihonHello world");

    // Cancelling via composition_cancel or empty commit restores "ab" intact.
    assert!(e.composition_cancel());
    assert_eq!(e.text(), "abHello world");
    assert_eq!(e.composition_range(), None);

    // Repeating with empty commit also preserves "ab".
    assert_eq!(e.composition_update(None, "nihon"), Some(2..7));
    assert!(!e.composition_commit(None, ""));
    assert_eq!(e.text(), "abHello world");
}

#[test]
fn ime_composition_commit_is_single_isolated_undo_step() {
    let mut e = ed("Hello world");
    e.select(0..0);
    assert!(e.insert("a"));
    assert!(e.insert("b"));
    assert_eq!(e.text(), "abHello world");

    assert_eq!(e.composition_update(None, "ni"), Some(2..4));
    assert_eq!(e.composition_update(None, "nihon"), Some(2..7));
    assert!(e.composition_commit(None, "日本"));
    assert_eq!(e.text(), "ab日本Hello world");
    assert_eq!(e.composition_range(), None);

    // One undo removes ONLY the committed composition, leaving "ab" intact.
    assert!(e.undo());
    assert_eq!(e.text(), "abHello world");

    // Next undo removes "ab".
    assert!(e.undo());
    assert_eq!(e.text(), "Hello world");
}

#[test]
fn multi_scope_singleton_switching_preserves_word_alternatives() {
    let mut e = ed("First sentence here. It is useful today something trajectory.");
    let word_start = e.text().find("something").unwrap();
    let spot = editor::Pos::new(0, word_start);
    e.select(word_start..word_start);

    // 1. Word scope: add "therefore"
    let word_id = e.create_group_with_scope(editor::Scope::Word).unwrap();
    assert_eq!(e.add_variant(&word_id, "therefore"), Some(1));
    assert_eq!(
        e.text(),
        "First sentence here. It is useful today therefore trajectory."
    );
    assert_eq!(
        e.groups().get(&word_id).unwrap().variants,
        vec!["something", "therefore"]
    );

    // 2. Open Sentence scope (singleton) -> Word group must stay intact
    let sent_id = e
        .create_group_at_with_scope(spot, editor::Scope::Sentence)
        .unwrap();
    assert_ne!(sent_id, word_id);
    assert_eq!(
        e.groups().get(&word_id).unwrap().variants,
        vec!["something", "therefore"],
        "opening singleton Sentence scope must not destroy inner Word group"
    );

    // 3. Switch Sentence -> Paragraph (release singleton Sentence, open singleton Paragraph)
    let para_id = e
        .create_group_at_with_scope(spot, editor::Scope::Paragraph)
        .unwrap();
    assert!(e.release_singleton_group(&sent_id));
    assert_ne!(para_id, word_id);
    assert_eq!(
        e.groups().get(&word_id).unwrap().variants,
        vec!["something", "therefore"],
        "opening singleton Paragraph scope must not destroy inner Word group"
    );

    // 4. Switch Paragraph -> Word (release singleton Paragraph, resolve Word at spot)
    let back_word_id = e
        .create_group_at_with_scope(spot, editor::Scope::Word)
        .unwrap();
    assert!(e.release_singleton_group(&para_id));
    assert_eq!(back_word_id, word_id);
    let group = e.groups().get(&word_id).unwrap();
    assert_eq!(group.variants, vec!["something", "therefore"]);
    assert_eq!(group.active, 1);
    let alts = e.alternatives();
    assert_eq!(alts.len(), 1);
    assert_eq!(alts[0].id, word_id);
    assert_eq!(alts[0].variants, 2);
}

#[test]
fn multi_scope_coexisting_word_sentence_and_paragraph_variants() {
    let mut e = ed("First sentence here. It is useful today something trajectory.");
    let word_start = e.text().find("something").unwrap();
    let spot = editor::Pos::new(0, word_start);
    e.select(word_start..word_start);

    // Save 2 variants on Word
    let word_id = e.create_group_with_scope(editor::Scope::Word).unwrap();
    assert_eq!(e.add_variant(&word_id, "therefore"), Some(1));

    // Save 2 variants on Sentence wrapping Word
    let sent_id = e
        .create_group_at_with_scope(spot, editor::Scope::Sentence)
        .unwrap();
    assert_eq!(
        e.add_variant(&sent_id, "A totally different sentence."),
        Some(1)
    );
    assert_eq!(
        e.text(),
        "First sentence here. A totally different sentence."
    );
    // Word group is preserved inside Sentence variant 0's saved runs.
    assert!(e.groups().contains(&word_id));

    // Switch Sentence back to variant 0 -> Word group is live again with both variants!
    assert!(e.activate(&sent_id, 0));
    assert_eq!(
        e.text(),
        "First sentence here. It is useful today therefore trajectory."
    );
    assert_eq!(
        e.create_group_at_with_scope(spot, editor::Scope::Word),
        Some(word_id.clone())
    );
    assert_eq!(
        e.groups().get(&word_id).unwrap().variants,
        vec!["something", "therefore"]
    );

    // Both Word and Sentence are simultaneously active in `alternatives()` and round-trip via encode/decode.
    let alts = e.alternatives();
    assert_eq!(alts.len(), 2);
    assert!(
        alts.iter()
            .any(|g| g.id == word_id && g.scope == editor::Scope::Word)
    );
    assert!(
        alts.iter()
            .any(|g| g.id == sent_id && g.scope == editor::Scope::Sentence)
    );
    let encoded = e.encode();
    let decoded = Editor::decode(&encoded);
    assert_eq!(decoded.alternatives().len(), 2);
    assert_eq!(
        decoded.groups().get(&word_id).unwrap().variants,
        vec!["something", "therefore"]
    );
    assert_eq!(
        decoded.groups().get(&sent_id).unwrap().variants,
        vec![
            "It is useful today therefore trajectory.",
            "A totally different sentence."
        ]
    );

    // Save 2 variants on Paragraph wrapping both Sentence and Word
    let para_id = e
        .create_group_at_with_scope(spot, editor::Scope::Paragraph)
        .unwrap();
    assert_eq!(e.add_variant(&para_id, "Brand new paragraph."), Some(1));
    assert_eq!(e.text(), "Brand new paragraph.");
    assert!(e.groups().contains(&sent_id));
    assert!(e.groups().contains(&word_id));

    // Switch Paragraph back to variant 0 -> both Sentence and Word are restored!
    assert!(e.activate(&para_id, 0));
    assert_eq!(
        e.text(),
        "First sentence here. It is useful today therefore trajectory."
    );
    assert_eq!(e.alternatives().len(), 3);
    assert_eq!(
        e.create_group_at_with_scope(spot, editor::Scope::Word),
        Some(word_id.clone())
    );
    assert_eq!(
        e.create_group_at_with_scope(spot, editor::Scope::Sentence),
        Some(sent_id.clone())
    );
    assert_eq!(
        e.create_group_at_with_scope(spot, editor::Scope::Paragraph),
        Some(para_id.clone())
    );
}

#[test]
fn shrinking_word_variant_keeps_spot_aligned_across_scope_cycle() {
    let mut e = ed("It is useful today something trajectory.");
    let word_start = e.text().find("something").unwrap();
    let spot = editor::Pos::new(0, word_start);
    e.select((word_start + 7)..(word_start + 7)); // near end of "something"

    let word_id = e.create_group_with_scope(editor::Scope::Word).unwrap();
    assert_eq!(e.add_variant(&word_id, "so"), Some(1));
    assert_eq!(e.text(), "It is useful today so trajectory.");

    // Cycling Sentence -> Paragraph -> Word using `spot` returns to `word_id` ("so"), NOT "trajectory".
    let sent_id = e
        .create_group_at_with_scope(spot, editor::Scope::Sentence)
        .unwrap();
    let para_id = e
        .create_group_at_with_scope(spot, editor::Scope::Paragraph)
        .unwrap();
    e.release_singleton_group(&sent_id);
    let back_id = e
        .create_group_at_with_scope(spot, editor::Scope::Word)
        .unwrap();
    e.release_singleton_group(&para_id);
    assert_eq!(back_id, word_id);
    assert_eq!(
        e.groups().get(&word_id).unwrap().variants,
        vec!["something", "so"]
    );
}

#[test]
fn nested_word_inside_sentence_syncs_enclosing_variants_and_preserves_both_scopes() {
    let mut e = ed(
        "what My goal wasn't to predict the future, just to get a clearer picture of the trajectory.",
    );
    let spot = editor::Pos::new(0, 0);
    e.select(0..0);

    // Pre-existing multi-variant Paragraph group (matching Iury's 4-screenshot setup).
    let para_id = e
        .create_group_at_with_scope(spot, editor::Scope::Paragraph)
        .unwrap();
    assert_eq!(e.add_variant(&para_id, "Another paragraph."), Some(1));
    assert!(e.activate(&para_id, 0));

    // 1. Add Word alternative: ["what", "something"], active = "something".
    let word_id = e
        .create_group_at_with_scope(spot, editor::Scope::Word)
        .unwrap();
    assert_eq!(e.add_variant(&word_id, "something"), Some(1));
    assert!(e.text().starts_with("something My goal"));
    assert!(
        e.groups()
            .get(&para_id)
            .unwrap()
            .shown()
            .starts_with("something My goal"),
        "Paragraph active variant must stay in sync with inner Word swap"
    );

    // 2. Switch to Sentence and add 2nd variant "what".
    let sent_id = e
        .create_group_at_with_scope(spot, editor::Scope::Sentence)
        .unwrap();
    assert_eq!(e.add_variant(&sent_id, "what"), Some(1));
    assert_eq!(e.text(), "what");
    assert_eq!(e.groups().get(&para_id).unwrap().shown(), "what");
    assert!(
        e.groups().contains(&word_id),
        "inner Word group from Sentence variant 0 must remain preserved"
    );

    // 3. Switch to Word on Sentence variant 1 ("what"), add a Word alternative "which".
    let word2_id = e
        .create_group_at_with_scope(spot, editor::Scope::Word)
        .unwrap();
    assert_ne!(word2_id, word_id);
    assert_eq!(e.add_variant(&word2_id, "which"), Some(1));
    assert_eq!(e.text(), "which");
    assert_eq!(
        e.groups().get(&sent_id).unwrap().variants[1],
        "which",
        "editing/adding inner Word variant must sync enclosing Sentence active variant"
    );
    assert_eq!(
        e.groups().get(&para_id).unwrap().shown(),
        "which",
        "editing/adding inner Word variant must sync enclosing Paragraph active variant"
    );

    // 4. Switch Sentence back to variant 0 -> original Word group ["what", "something"] restored!
    assert!(e.activate(&sent_id, 0));
    assert!(e.text().starts_with("something My goal"));
    assert_eq!(
        e.create_group_at_with_scope(spot, editor::Scope::Word),
        Some(word_id.clone())
    );
    assert_eq!(
        e.groups().get(&word_id).unwrap().variants,
        vec!["what", "something"]
    );

    // 5. Cycle & edit inner Word inside Sentence variant 0 -> Sentence & Paragraph stay in sync!
    assert!(e.activate(&word_id, 0));
    assert!(e.edit_variant(&word_id, 0, "actually"));
    assert!(e.text().starts_with("actually My goal"));
    assert!(
        e.groups().get(&sent_id).unwrap().variants[0].starts_with("actually My goal"),
        "Sentence variant 0 must sync when inner Word is cycled and edited"
    );
    assert!(
        e.groups()
            .get(&para_id)
            .unwrap()
            .shown()
            .starts_with("actually My goal")
    );

    // 6. Toggle Sentence to variant 1 and back to 0 -> NEVER snaps back to stale old words!
    assert!(e.activate(&sent_id, 1));
    assert_eq!(e.text(), "which");
    assert_eq!(
        e.create_group_at_with_scope(spot, editor::Scope::Word),
        Some(word2_id.clone())
    );
    assert_eq!(
        e.groups().get(&word2_id).unwrap().variants,
        vec!["what", "which"]
    );

    assert!(e.activate(&sent_id, 0));
    assert!(e.text().starts_with("actually My goal"));
    assert_eq!(
        e.groups().get(&word_id).unwrap().variants,
        vec!["actually", "something"]
    );
    assert_eq!(e.groups().get(&word_id).unwrap().active, 0);
}

#[test]
fn sentence_variant_without_period_resolves_existing_sentence_not_swallowing_next() {
    let mut e = ed("what My goal wasn't to predict. Second sentence here.");
    let spot = editor::Pos::new(0, 0);
    e.select(0..0);

    let word_id = e
        .create_group_at_with_scope(spot, editor::Scope::Word)
        .unwrap();
    assert_eq!(e.add_variant(&word_id, "something"), Some(1));

    let sent_id = e
        .create_group_at_with_scope(spot, editor::Scope::Sentence)
        .unwrap();
    // Add a short Sentence variant WITHOUT a trailing period while a 2nd sentence follows.
    assert_eq!(e.add_variant(&sent_id, "what"), Some(1));
    assert_eq!(e.text(), "what Second sentence here.");

    // Switch to Word on "what" (singleton), then back to Sentence: must resolve `sent_id`,
    // NOT create a new sentence group that swallows " Second sentence here."!
    let word2_id = e
        .create_group_at_with_scope(spot, editor::Scope::Word)
        .unwrap();
    let back_sent = e
        .create_group_at_with_scope(spot, editor::Scope::Sentence)
        .unwrap();
    e.release_singleton_group(&word2_id);
    assert_eq!(back_sent, sent_id);
    assert_eq!(
        e.groups().get(&sent_id).unwrap().variants,
        vec!["something My goal wasn't to predict.", "what"]
    );

    // Switching Sentence back to variant 0 still restores `word_id` intact.
    assert!(e.activate(&sent_id, 0));
    assert_eq!(
        e.text(),
        "something My goal wasn't to predict. Second sentence here."
    );
    assert_eq!(
        e.create_group_at_with_scope(spot, editor::Scope::Word),
        Some(word_id.clone())
    );
    assert_eq!(
        e.groups().get(&word_id).unwrap().variants,
        vec!["what", "something"]
    );
}

#[test]
fn short_sentence_variant_with_deeper_spot_keeps_sentence_and_inner_word_intact() {
    let mut e = ed("A very long first sentence with something inside. Second sentence here.");
    let word_start = e.text().find("something").unwrap();
    let spot = editor::Pos::new(0, word_start);
    e.select(word_start..word_start);

    let word_id = e
        .create_group_at_with_scope(spot, editor::Scope::Word)
        .unwrap();
    assert_eq!(e.add_variant(&word_id, "anything"), Some(1));

    let sent_id = e
        .create_group_at_with_scope(spot, editor::Scope::Sentence)
        .unwrap();
    assert_eq!(e.add_variant(&sent_id, "what"), Some(1));
    assert_eq!(e.text(), "what Second sentence here.");

    // Sentence shrank to `0..4`, well before `spot` (32). Clamping inside `sent_id`'s place
    // targets "what" inside Sentence 1, NOT "here" in Sentence 2.
    let place = e.group_place(&sent_id).unwrap();
    assert_eq!((place.start, place.end), (0, 4));
    let clamped = editor::Pos::new(place.block, place.start);
    let word2_id = e
        .create_group_at_with_scope(clamped, editor::Scope::Word)
        .unwrap();
    assert_eq!(e.groups().get(&word2_id).unwrap().shown(), "what");
    let back_sent = e
        .create_group_at_with_scope(clamped, editor::Scope::Sentence)
        .unwrap();
    e.release_singleton_group(&word2_id);
    assert_eq!(back_sent, sent_id);

    // Restoring Sentence variant 0 makes `spot` (32) hit `word_id` again.
    assert!(e.activate(&sent_id, 0));
    assert_eq!(
        e.create_group_at_with_scope(spot, editor::Scope::Word),
        Some(word_id.clone())
    );
    assert_eq!(
        e.groups().get(&word_id).unwrap().variants,
        vec!["something", "anything"]
    );
}

#[test]
fn phrase_scope_nests_inside_sentence_cycles_undoes_and_roundtrips_markdown() {
    let text = "Most writing tools keep the last thing you typed. This one keeps the others too.";
    let mut e = Editor::new(text.into());

    // Select a 5-word phrase strictly inside sentence 1 -> resolves to Scope::Phrase.
    e.select(24..48);
    let phrase_id = e.create_group().expect("phrase group");
    assert_eq!(
        e.groups().get(&phrase_id).unwrap().scope,
        editor::Scope::Phrase
    );
    assert_eq!(
        e.groups().get(&phrase_id).unwrap().shown(),
        "the last thing you typed"
    );
    assert_eq!(e.add_variant(&phrase_id, "your most recent edit"), Some(1));
    assert_eq!(
        e.text(),
        "Most writing tools keep your most recent edit. This one keeps the others too."
    );

    // Cycle back to original phrase, then nest inside Sentence scope cleanly.
    assert!(e.activate(&phrase_id, 0));
    let spot = editor::Pos::new(0, 24);
    let sent_id = e
        .create_group_at_with_scope(spot, editor::Scope::Sentence)
        .expect("sentence group");
    assert_eq!(
        e.groups().get(&sent_id).unwrap().scope,
        editor::Scope::Sentence
    );
    assert_eq!(
        e.add_variant(&sent_id, "Ordinary editors save only your final line."),
        Some(1)
    );
    assert_eq!(
        e.text(),
        "Ordinary editors save only your final line. This one keeps the others too."
    );

    // Switching Sentence back to variant 0 restores the nested Phrase group losslessly.
    assert!(e.activate(&sent_id, 0));
    assert_eq!(
        e.groups().get(&phrase_id).unwrap().variants,
        vec!["the last thing you typed", "your most recent edit"]
    );

    // Encode & decode roundtrip preserves `scope: "phrase"` and nested Sentence cleanly.
    let encoded = e.encode();
    let decoded = Editor::decode(&encoded);
    assert_eq!(
        decoded.groups().get(&phrase_id).unwrap().scope,
        editor::Scope::Phrase
    );
    assert_eq!(
        decoded.groups().get(&sent_id).unwrap().scope,
        editor::Scope::Sentence
    );

    // Undo restores previous sentence variant cleanly.
    assert!(e.undo());
    assert!(e.text().starts_with("Most writing tools keep "));
}

#[test]
fn selecting_sentence_without_trailing_period_targets_sentence_not_word() {
    let text = "Most writing tools keep the last thing you typed. This one keeps the others too.";
    let mut e = Editor::new(text.into());
    e.select(0..48); // Stops right before `.`
    let target = e.target().expect("target");
    assert_eq!(target.scope, editor::Scope::Sentence);
    assert_eq!(
        target.text,
        "Most writing tools keep the last thing you typed."
    );
    assert_eq!((target.start, target.end), (0, 49));
}

#[test]
fn restore_cursor_pos_clamps_clears_selection_and_resets_vim_to_normal() {
    let mut e = Editor::new("First line.\n\nSecond café line.".into());
    e.select(0..11);
    assert!(!e.selection().is_empty());

    // Restoring collapses active selection and lands at exact (block, offset).
    e.restore_cursor_pos(editor::Pos::new(2, 7), true);
    assert_eq!(e.cursor_pos(), editor::Pos::new(2, 7));
    assert_eq!(e.selection().start, e.selection().end);

    // Out-of-bounds block/offset and mid-UTF-8 byte offsets clamp safely.
    let mut shrunk = Editor::new("café".into());
    // 'é' occupies bytes 3..5; offset 4 is mid-char and clamps down to 3.
    shrunk.restore_cursor_pos(editor::Pos::new(9, 4), true);
    assert_eq!(shrunk.cursor_pos(), editor::Pos::new(0, 3));
    shrunk.restore_cursor_pos(editor::Pos::new(9, 99), true);
    assert_eq!(shrunk.cursor_pos(), editor::Pos::new(0, 5));

    // Empty document clamps cleanly to (0, 0) in both Vim OFF and Vim ON.
    let mut empty = Editor::new(String::new());
    empty.restore_cursor_pos(editor::Pos::new(4, 12), true);
    assert_eq!(empty.cursor_pos(), editor::Pos::new(0, 0));
    empty.set_vim(true);
    empty.restore_cursor_pos(editor::Pos::new(4, 12), true);
    assert_eq!(empty.cursor_pos(), editor::Pos::new(0, 0));
    assert_eq!(empty.vim_mode(), editor::VimMode::Normal);

    // Vim Insert / Visual / pending state resets cleanly to Normal at remembered position.
    let mut vim_ed = Editor::new("Alpha beta.\n\nGamma delta.".into());
    vim_ed.set_vim(true);
    vim_ed.restore_cursor_pos(editor::Pos::new(2, 6), true);
    assert_eq!(vim_ed.cursor_pos(), editor::Pos::new(2, 6));
    assert_eq!(vim_ed.vim_mode(), editor::VimMode::Normal);

    // Enter Insert mode, then restore -> exits Insert cleanly to Normal.
    vim_ed.key("i");
    assert_eq!(vim_ed.vim_mode(), editor::VimMode::Insert);
    vim_ed.restore_cursor_pos(editor::Pos::new(2, 6), true);
    assert_eq!(vim_ed.vim_mode(), editor::VimMode::Normal);
    assert_eq!(vim_ed.cursor_pos(), editor::Pos::new(2, 6));

    // Enter Visual mode with a selection, then restore -> exits Visual & collapses selection.
    vim_ed.key("v");
    vim_ed.key("e");
    assert_eq!(vim_ed.vim_mode(), editor::VimMode::Visual);
    assert!(!vim_ed.selection().is_empty());
    let remembered = vim_ed.cursor_pos();
    vim_ed.restore_cursor_pos(remembered, true);
    assert_eq!(vim_ed.vim_mode(), editor::VimMode::Normal);
    assert_eq!(vim_ed.cursor_pos(), remembered);
    assert!(vim_ed.selection().is_empty());

    // Pending operator (`d`) clears cleanly on restore.
    vim_ed.key("d");
    assert_eq!(vim_ed.vim_pending(), "d");
    vim_ed.restore_cursor_pos(remembered, true);
    assert_eq!(vim_ed.vim_pending(), "");
    assert_eq!(vim_ed.vim_mode(), editor::VimMode::Normal);
}
