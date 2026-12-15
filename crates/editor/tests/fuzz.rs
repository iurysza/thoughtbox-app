//! Random edits must never panic, and every saved state must read back as the same text,
//! line kinds, marks and groups. Raise `EDITOR_FUZZ_SEEDS` for a longer run.

use editor::Editor;
use editor::model::Rng;

const WORDS: &[&str] = &[
    "a",
    "an",
    "idea",
    "test",
    "é",
    "👍🏽",
    "naïve",
    "**",
    "*",
    "`",
    "[x](https://e.com)",
    "# ",
    "> ",
    "- ",
    "1. ",
    "\t",
    " ",
    "<u>",
    "&amp;",
    "--> ",
    "\\",
];
const KEYS: &[&str] = &[
    "Enter",
    "Backspace",
    "Delete",
    "Left",
    "Right",
    "Up",
    "Down",
    "Shift+Left",
    "Shift+Right",
    "Tab",
    "Ctrl+N",
    "Ctrl+P",
];

fn run_random_op(e: &mut Editor, rng: &mut Rng) {
    match (rng.next_f64() * 14.0) as u32 {
        0 => {
            e.toggle_bold();
        }
        1 => {
            e.toggle_italic();
        }
        2 => {
            e.toggle_underline();
        }
        3 => {
            e.toggle_code();
        }
        4 => {
            e.toggle_ghost();
        }
        5 => {
            e.toggle_heading(1);
        }
        6 => {
            e.toggle_heading(2);
        }
        7 => {
            e.toggle_code_block();
        }
        8 => {
            e.toggle_quote();
        }
        9 => {
            e.toggle_bullet_list();
        }
        10 => {
            e.toggle_numbered_list();
        }
        11 => {
            e.undo();
        }
        12 => {
            e.redo();
        }
        _ => {
            e.key(pick(rng, KEYS));
        }
    }
}
const VIM: &[&str] = &[
    "h",
    "j",
    "k",
    "l",
    "w",
    "b",
    "e",
    "0",
    "^",
    "$",
    "g",
    "G",
    "2",
    "3",
    "d",
    "c",
    "y",
    "x",
    "X",
    "D",
    "C",
    "S",
    "s",
    "J",
    "~",
    "p",
    "P",
    "u",
    "Ctrl+R",
    "v",
    "V",
    "i",
    "a",
    "I",
    "A",
    "o",
    "O",
    "Escape",
    "Tab",
    "Shift+Tab",
];

fn pick<'a>(rng: &mut Rng, list: &'a [&'a str]) -> &'a str {
    list[(rng.next_f64() * list.len() as f64) as usize % list.len()]
}

fn check(e: &Editor) {
    let back = Editor::decode(&e.encode());
    assert_eq!(back.note(), None, "{:?}", e.encode());
    let kinds = |x: &Editor| x.lines().into_iter().map(|l| l.kind).collect::<Vec<_>>();
    // Blank lines at the end are not saved, as in the original.
    let trimmed = e.text().trim_end_matches('\n');
    assert_eq!(
        back.text().trim_end_matches('\n'),
        trimmed,
        "text of {:?}",
        e.encode()
    );
    let n = back.lines().len().min(e.lines().len());
    assert_eq!(
        kinds(&back)[..n],
        kinds(e)[..n],
        "kinds of {:?}",
        e.encode()
    );
    let alts = |x: &Editor| {
        x.alternatives()
            .into_iter()
            .map(|a| (a.range, a.variants, a.active))
            .collect::<Vec<_>>()
    };
    assert_eq!(alts(&back), alts(e), "groups of {:?}", e.encode());
    let r = e.selection();
    assert!(
        r.start <= r.end
            && r.end <= e.text().len()
            && e.text().is_char_boundary(r.start)
            && e.text().is_char_boundary(r.end)
    );
}

fn check_table_invariants(e: &Editor) {
    let blocks = e.blocks();
    let mut i = 0;
    while i < blocks.len() {
        if !blocks[i].kind.is_table() {
            assert!(blocks[i].table_aligns.is_empty());
            i += 1;
            continue;
        }
        assert_eq!(blocks[i].kind, editor::BlockKind::TableHeader);
        let ncols = editor::table::cell_count(&blocks[i].text());
        assert_eq!(blocks[i].table_aligns.len(), ncols);
        let start = i;
        i += 1;
        while i < blocks.len() && blocks[i].kind.is_table() {
            assert_eq!(blocks[i].kind, editor::BlockKind::TableRow);
            assert!(blocks[i].table_aligns.is_empty());
            assert_eq!(editor::table::cell_count(&blocks[i].text()), ncols);
            i += 1;
        }
        for b in &blocks[start..i] {
            for run in &b.runs {
                if run.text.contains('\t') {
                    assert!(!run.is_marked(), "marked tab in table block: {run:?}");
                }
            }
        }
    }
}

#[test]
fn random_edits_with_tables() {
    let fixture = "# Notes\n\n| Port | Title | Path |\n| ---: | --- | :---: |\n| 8855 | **Studio** | `~/src` |\n| 4317 | review | `~/dev` |\n\nTrailing line.";
    for seed in 1..=24u64 {
        let mut rng = Rng::new(seed * 104_729);
        let mut e = Editor::decode(fixture);
        e.set_time_ms(0);
        e.set_seed(seed);
        let mut t = 0;
        for _ in 0..200 {
            t += (rng.next_f64() * 900.0) as u64;
            e.set_time_ms(t);
            let len = e.text().len();
            match (rng.next_f64() * 10.0) as u32 {
                0..=2 => {
                    e.insert(pick(&mut rng, WORDS));
                }
                3 => {
                    let a = (rng.next_f64() * (len + 1) as f64) as usize;
                    let b = (rng.next_f64() * (len + 1) as f64) as usize;
                    e.select(a.min(b)..a.max(b));
                }
                4 => {
                    if let Some(id) = e.create_group() {
                        let w = pick(&mut rng, WORDS).to_string();
                        e.add_variant(&id, &format!("{w}x"));
                    }
                }
                5 => {
                    e.cycle(if rng.next_f64() < 0.5 { 1 } else { -1 });
                }
                6 => {
                    let on = e.vim_mode() == editor::VimMode::Off;
                    if rng.next_f64() < 0.25 {
                        e.set_vim(on);
                    }
                }
                7 if e.vim_mode() != editor::VimMode::Off
                    && e.vim_mode() != editor::VimMode::Insert =>
                {
                    e.key(pick(&mut rng, VIM));
                }
                _ => {
                    run_random_op(&mut e, &mut rng);
                }
            }
            check_table_invariants(&e);
            check(&e);
        }
        while e.undo() {
            check_table_invariants(&e);
            check(&e);
        }
        while e.redo() {
            check_table_invariants(&e);
            check(&e);
        }
    }
}

#[test]
fn random_edits() {
    let seeds: u64 = std::env::var("EDITOR_FUZZ_SEEDS")
        .ok()
        .and_then(|s| s.parse().ok())
        .unwrap_or(60);
    for seed in 1..=seeds {
        let mut rng = Rng::new(seed * 7919);
        let mut e = Editor::new("Start here. It is a test.\n\nSecond line".into());
        e.set_time_ms(0);
        e.set_seed(seed);
        let mut t = 0;
        for _ in 0..200 {
            t += (rng.next_f64() * 900.0) as u64;
            e.set_time_ms(t);
            let len = e.text().len();
            match (rng.next_f64() * 10.0) as u32 {
                0..=2 => {
                    e.insert(pick(&mut rng, WORDS));
                }
                3 => {
                    let a = (rng.next_f64() * (len + 1) as f64) as usize;
                    let b = (rng.next_f64() * (len + 1) as f64) as usize;
                    e.select(a.min(b)..a.max(b));
                }
                4 => {
                    if let Some(id) = e.create_group() {
                        let w = pick(&mut rng, WORDS).to_string();
                        e.add_variant(&id, &format!("{w}x"));
                    }
                }
                5 => {
                    e.cycle(if rng.next_f64() < 0.5 { 1 } else { -1 });
                }
                6 => {
                    let on = e.vim_mode() == editor::VimMode::Off;
                    if rng.next_f64() < 0.2 {
                        e.set_vim(on);
                    }
                }
                7 if e.vim_mode() != editor::VimMode::Off
                    && e.vim_mode() != editor::VimMode::Insert =>
                {
                    e.key(pick(&mut rng, VIM));
                }
                _ => {
                    run_random_op(&mut e, &mut rng);
                }
            }
            check(&e);
        }
        while e.undo() {
            check(&e);
        }
        while e.redo() {
            check(&e);
        }
    }
}
