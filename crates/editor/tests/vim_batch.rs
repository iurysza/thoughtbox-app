//! Unit tests for Vim Batch A core hooks (`doc_revision`, `take_last_yank`, `gd`,
//! pending-state clearing) and Batch B Bullet 1 shorthands & motions (`r<c>`, `C`/`D`/`S`/`s`,
//! `X`/`Y`/`~`/`J`, `{`/`}`, `W`/`B`/`E`, Visual `o`/`p`/`P`, `Ctrl+W`, `Ctrl+[`).

use editor::{Editor, VimMode, YankEvent};

fn vim_editor(text: &str) -> Editor {
    let mut ed = Editor::new(text.to_string());
    ed.set_vim(true);
    ed.select(0..0);
    ed
}

fn keys(ed: &mut Editor, seq: &[&str]) {
    for k in seq {
        ed.key(k);
    }
}

#[test]
fn doc_revision_never_bumps_on_motions_and_bumps_on_edits_and_undo() {
    let mut ed = vim_editor("one two-three four\n\nfive six\nseven");
    let rev0 = ed.doc_revision();

    keys(
        &mut ed,
        &[
            "l", "w", "W", "E", "B", "j", "k", "}", "{", "v", "l", "o", "Escape", "V", "y", "y",
            "y", "Y", "g", "d", "Ctrl+d", "Ctrl+u",
        ],
    );
    assert_eq!(
        ed.doc_revision(),
        rev0,
        "motions, visual toggles, yanks, and gd must never bump doc_revision"
    );

    ed.key("x");
    let rev1 = ed.doc_revision();
    assert!(rev1 > rev0, "delete must bump doc_revision");

    assert!(ed.undo());
    let rev2 = ed.doc_revision();
    assert!(rev2 > rev1, "undo must bump doc_revision");

    assert!(ed.redo());
    assert!(ed.doc_revision() > rev2, "redo must bump doc_revision");
}

#[test]
fn replace_char_count_pending_cancel_and_never_crosses_newline() {
    let mut ed = vim_editor("hello\nworld");
    ed.key("r");
    assert_eq!(ed.vim_pending(), "r");
    ed.key("Escape");
    assert_eq!(ed.vim_pending(), "");
    assert_eq!(ed.text(), "hello\nworld");

    // Ctrl+[ cancels pending `r`.
    ed.key("r");
    assert_eq!(ed.vim_pending(), "r");
    ed.key("Ctrl+[");
    assert_eq!(ed.vim_pending(), "");
    assert_eq!(ed.text(), "hello\nworld");

    // Single replace + digit replacement (`r3` replaces with '3', not count).
    keys(&mut ed, &["r", "H"]);
    assert_eq!(ed.text(), "Hello\nworld");
    keys(&mut ed, &["l", "r", "3"]);
    assert_eq!(ed.text(), "H3llo\nworld");
    keys(&mut ed, &["l", "r", "Space"]);
    assert_eq!(ed.text(), "H3 lo\nworld");

    // Count-aware `3rx` replaces 3 graphemes and lands on the last replaced char.
    ed.select(0..0);
    keys(&mut ed, &["3", "r"]);
    assert_eq!(ed.vim_pending(), "3r");
    ed.key("x");
    assert_eq!(ed.text(), "xxxlo\nworld");
    assert_eq!(ed.vim_cursor(), 2);

    // Count exceeding remaining line length is aborted and NEVER crosses block newline.
    ed.select(3..3); // on 'l' of "xxxlo" (2 chars left)
    keys(&mut ed, &["4", "r", "Z"]);
    assert_eq!(ed.text(), "xxxlo\nworld");

    // Grapheme safety (emoji + combining accent) and preserving bold mark.
    let mut g_ed = vim_editor("a😀e\u{0301}b");
    g_ed.select(0..g_ed.text().len());
    g_ed.toggle_bold();
    g_ed.select(1..1); // on 😀
    keys(&mut g_ed, &["2", "r", "!"]);
    assert_eq!(g_ed.text(), "a!!b");
    assert!(g_ed.spans().iter().all(|s| s.bold));
}

#[test]
fn shorthands_c_d_s_x_y_tilde_and_join() {
    // D (d$) and C (c$)
    let mut ed = vim_editor("alpha beta gamma\nsecond");
    ed.select(6..6);
    ed.key("D");
    assert_eq!(ed.vim_mode(), VimMode::Normal);
    assert_eq!(ed.text(), "alpha \nsecond");
    assert_eq!(ed.vim_register(), Some(("beta gamma", false)));

    ed.select(2..2);
    ed.key("C");
    assert_eq!(ed.vim_mode(), VimMode::Insert);
    ed.insert("ONE");
    ed.key("Escape");
    assert_eq!(ed.text(), "alONE\nsecond");

    // S (cc) and s (cl)
    ed.select(0..0);
    ed.key("S");
    assert_eq!(ed.vim_mode(), VimMode::Insert);
    ed.insert("first");
    ed.key("Escape");
    assert_eq!(ed.text(), "first\nsecond");

    ed.select(1..1);
    keys(&mut ed, &["2", "s"]);
    assert_eq!(ed.vim_mode(), VimMode::Insert);
    ed.insert("OO");
    ed.key("Escape");
    assert_eq!(ed.text(), "fOOst\nsecond");

    // X (delete char before cursor, count-aware, no-op at col 0)
    ed.select(0..0);
    ed.key("X");
    assert_eq!(ed.text(), "fOOst\nsecond");
    ed.select(3..3);
    keys(&mut ed, &["2", "X"]);
    assert_eq!(ed.text(), "fst\nsecond");

    // Y (yy — linewise yank with YankEvent)
    ed.select(0..0);
    assert!(ed.take_last_yank().is_none());
    ed.key("Y");
    assert_eq!(
        ed.take_last_yank(),
        Some(YankEvent {
            range: 0..3,
            text: "fst".to_string(),
            linewise: true,
        })
    );
    assert_eq!(ed.vim_register(), Some(("fst", true)));

    // ~ in Normal with count and in Visual
    let mut tc = vim_editor("AbCd EfG\nhIj");
    keys(&mut tc, &["3", "~"]);
    assert_eq!(tc.text(), "aBcd EfG\nhIj");
    assert_eq!(tc.vim_cursor(), 3);
    keys(&mut tc, &["V", "j", "~"]);
    assert_eq!(tc.vim_mode(), VimMode::Normal);
    assert_eq!(tc.text(), "AbCD eFg\nHiJ");

    // J joins lines separated by single space, trimming leading whitespace on joined line.
    let mut j_ed = vim_editor("hello\n   world\n  again");
    j_ed.key("J");
    assert_eq!(j_ed.text(), "hello world\n  again");
    j_ed.select(0..0);
    j_ed.key("J");
    assert_eq!(j_ed.text(), "hello world again");

    let mut j3 = vim_editor("one\ntwo\nthree\nfour");
    keys(&mut j3, &["3", "J"]);
    assert_eq!(j3.text(), "one two three\nfour");
}

#[test]
fn big_word_motions_paragraph_jumps_and_operators() {
    let mut ed = vim_editor("foo-bar.baz qux/quux end");
    ed.key("W");
    assert_eq!(ed.vim_cursor(), 12); // 'q' of "qux/quux"
    ed.key("E");
    assert_eq!(ed.vim_cursor(), 19); // 'x' of "qux/quux"
    ed.key("B");
    assert_eq!(ed.vim_cursor(), 12);
    ed.key("B");
    assert_eq!(ed.vim_cursor(), 0);

    // Operator targets: dW, cW, yW, dE, yB
    keys(&mut ed, &["y", "W"]);
    assert_eq!(
        ed.take_last_yank(),
        Some(YankEvent {
            range: 0..12,
            text: "foo-bar.baz ".to_string(),
            linewise: false,
        })
    );

    keys(&mut ed, &["d", "W"]);
    assert_eq!(ed.text(), "qux/quux end");

    keys(&mut ed, &["c", "W"]);
    assert_eq!(ed.vim_mode(), VimMode::Insert);
    ed.insert("mid");
    ed.key("Escape");
    assert_eq!(ed.text(), "mid end");

    let mut ed2 = vim_editor("one-two three-four five");
    keys(&mut ed2, &["d", "E"]);
    assert_eq!(ed2.text(), " three-four five");
    keys(&mut ed2, &["W", "W", "y", "B"]);
    assert_eq!(
        ed2.take_last_yank().map(|y| y.text),
        Some("three-four ".to_string())
    );

    // { and } paragraph jumps
    let mut p = vim_editor("p1 line1\np1 line2\n\np2 line1\n\np3 line1");
    p.key("}");
    assert_eq!(p.vim_cursor(), 18); // blank block 2
    p.key("}");
    assert_eq!(p.vim_cursor(), 28); // blank block 4
    p.key("{");
    assert_eq!(p.vim_cursor(), 18); // back to blank block 2
    p.key("{");
    assert_eq!(p.vim_cursor(), 0); // start of block 0

    // d} deletes paragraph cleanly
    keys(&mut p, &["d", "}"]);
    assert_eq!(p.text(), "\np2 line1\n\np3 line1");
}

#[test]
fn visual_o_swap_visual_put_ctrl_w_ctrl_bracket_yank_gd_and_clear_pending() {
    // Visual o swaps anchor and cursor
    let mut ed = vim_editor("abcdef");
    ed.select(2..2);
    keys(&mut ed, &["v", "l", "l"]); // anchor=2, cursor=4 -> "cde" (2..5)
    assert_eq!(ed.selection(), 2..5);
    assert_eq!(ed.vim_cursor(), 4);
    ed.key("o");
    assert_eq!(ed.vim_cursor(), 2);
    ed.key("h"); // extends backward from 2 -> 1 ("bcde", 1..5)
    assert_eq!(ed.selection(), 1..5);
    assert_eq!(ed.vim_cursor(), 1);

    // Visual y records YankEvent with exact byte range
    ed.key("y");
    assert_eq!(ed.vim_mode(), VimMode::Normal);
    assert_eq!(
        ed.take_last_yank(),
        Some(YankEvent {
            range: 1..5,
            text: "bcde".to_string(),
            linewise: false,
        })
    );

    // Visual p replaces selection and updates register; Visual P replaces and keeps register
    let mut pv = vim_editor("alpha beta gamma");
    keys(&mut pv, &["y", "w"]); // register = "alpha "
    let _ = pv.take_last_yank();
    pv.select(6..6);
    keys(&mut pv, &["v", "e", "p"]); // replace "beta" with "alpha "
    assert_eq!(pv.vim_mode(), VimMode::Normal);
    assert_eq!(pv.text(), "alpha alpha  gamma");
    assert_eq!(pv.vim_register(), Some(("beta", false)));

    let mut pv2 = vim_editor("alpha beta gamma");
    keys(&mut pv2, &["y", "e"]); // register = "alpha"
    pv2.select(6..6);
    keys(&mut pv2, &["v", "e", "P"]);
    assert_eq!(pv2.text(), "alpha alpha gamma");
    assert_eq!(pv2.vim_register(), Some(("alpha", false)));

    // Ctrl+W in Insert mode deletes word backward and merges at col 0
    let mut ins = vim_editor("hello world");
    ins.key("A");
    assert_eq!(ins.vim_mode(), VimMode::Insert);
    ins.key("Ctrl+w");
    assert_eq!(ins.text(), "hello ");
    ins.key("Ctrl+w");
    assert_eq!(ins.text(), "");
    // Ctrl+[ exits Insert mode to Normal
    ins.insert("abc");
    ins.key("Ctrl+[");
    assert_eq!(ins.vim_mode(), VimMode::Normal);
    assert_eq!(ins.vim_cursor(), 2);

    // Undo / redo / mouse select clear pending op/count/g/r
    let mut clr = vim_editor("hello world");
    clr.key("x");
    keys(&mut clr, &["3", "d"]);
    assert_eq!(clr.vim_pending(), "3d");
    assert!(clr.undo());
    assert_eq!(clr.vim_pending(), "");
    clr.key("r");
    assert_eq!(clr.vim_pending(), "r");
    assert!(clr.redo());
    assert_eq!(clr.vim_pending(), "");
    clr.key("g");
    assert_eq!(clr.vim_pending(), "g");
    clr.select(2..2);
    assert_eq!(clr.vim_pending(), "");

    // gd opens link under caret in Normal and Visual
    let mut link_ed = vim_editor("Visit guide today.");
    link_ed.select(6..11);
    assert!(link_ed.set_link(Some("https://thoughtbox.app/guide")));
    link_ed.select(7..7);
    keys(&mut link_ed, &["g", "d"]);
    assert_eq!(
        link_ed.take_open_link().as_deref(),
        Some("https://thoughtbox.app/guide")
    );
    // Not on link -> None
    link_ed.select(0..0);
    keys(&mut link_ed, &["g", "d"]);
    assert_eq!(link_ed.take_open_link(), None);
}

#[test]
fn visual_caret_tracks_active_moving_cursor_upward_and_after_o() {
    let mut ed = vim_editor("line zero\nline one\nline two\nline three");
    ed.key("G");
    let bottom = ed.vim_cursor();
    assert_eq!(ed.caret(), bottom);

    // VisualLine moving upward: caret() follows the top moving cursor, not bottom anchor.
    ed.key("V");
    ed.key("k");
    ed.key("k");
    let top_vl = ed.vim_cursor();
    assert!(top_vl < bottom);
    assert_eq!(ed.caret(), top_vl);
    ed.key("o");
    assert_eq!(ed.vim_cursor(), bottom);
    assert_eq!(ed.caret(), bottom);

    // Charwise Visual moving upward: caret() also follows the active moving cursor.
    ed.key("Escape");
    ed.key("G");
    ed.key("v");
    ed.key("k");
    let top_v = ed.vim_cursor();
    assert!(top_v < bottom);
    assert_eq!(ed.caret(), top_v);
    ed.key("o");
    assert_eq!(ed.vim_cursor(), bottom);
    assert_eq!(ed.caret(), bottom);
}
