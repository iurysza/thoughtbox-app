//! Fixed-seed, stateful input tests. Failure messages identify the seed, step and operation.
use editor::model::{Groups, Rng, Run};
use editor::{Editor, Pos, Scope, VimMode};
use std::collections::BTreeSet;

const SEEDS: u64 = 24;
const STEPS: usize = 180;
const SOURCE: &str = "Élan naïve café. Coração 中文.\n\nSegundo 🌿 parágrafo.\n\nMais um fim.";
const WORDS: &[&str] = &["λ", "élan", "café", "漢字", "ação"];
const SENTENCES: &[&str] = &["Vê só!", "É uma ideia.", "L'été 🌿 avance."];
const PARAGRAPHS: &[&str] = &["Um novo parágrafo. É isso.", "Otra línea.", "Bonjour café."];

fn choose(rng: &mut Rng, len: usize) -> usize {
    (rng.next_f64() * len as f64) as usize
}

fn make_editor(seed: u64) -> Editor {
    let mut e = Editor::new(SOURCE.into());
    e.set_seed(seed);
    e.set_time_ms(0);
    e
}

fn nested(e: &mut Editor, rng: &mut Rng) -> [String; 3] {
    let at = Pos::new(0, "Élan ".len());
    let word = e
        .create_group_at_with_scope(at, Scope::Word)
        .expect("word target");
    assert_eq!(
        e.add_variant(&word, WORDS[choose(rng, WORDS.len())]),
        Some(1)
    );
    let sentence = e
        .create_group_at_with_scope(at, Scope::Sentence)
        .expect("sentence target");
    assert_eq!(
        e.add_variant(&sentence, SENTENCES[choose(rng, SENTENCES.len())]),
        Some(1)
    );
    assert!(
        e.groups()
            .get(&sentence)
            .is_some_and(|g| !g.saved_runs.is_empty())
    );
    assert!(e.activate(&sentence, 0));
    let paragraph = e
        .create_group_at_with_scope(at, Scope::Paragraph)
        .expect("paragraph target");
    assert_eq!(
        e.add_variant(&paragraph, PARAGRAPHS[choose(rng, PARAGRAPHS.len())]),
        Some(1)
    );
    assert!(
        e.groups()
            .get(&paragraph)
            .is_some_and(|g| !g.saved_runs.is_empty())
    );
    assert!(e.activate(&paragraph, 0));
    assert_eq!(
        e.alternatives().len(),
        3,
        "all three layers restore together"
    );
    [word, sentence, paragraph]
}

fn check_runs(runs: &[Run], groups: &Groups, at: &str) {
    for r in runs {
        for (reference, scope) in [(&r.vid, Scope::Word), (&r.sentence_vid, Scope::Sentence)] {
            if let Some(id) = reference {
                assert_eq!(
                    groups.get(id).map(|g| g.scope),
                    Some(scope),
                    "dangling or mistyped run {id}: {at}"
                );
            }
        }
    }
}

fn check(e: &Editor, at: &str) {
    let text = e.text();
    let range = |r: std::ops::Range<usize>| {
        assert!(
            r.start <= r.end && text.is_char_boundary(r.start) && text.is_char_boundary(r.end),
            "invalid range {r:?}: {at}, text {text:?}"
        );
    };
    range(e.selection());
    assert!(text.is_char_boundary(e.caret()), "caret: {at}");
    assert!(text.is_char_boundary(e.vim_cursor()), "Vim cursor: {at}");
    let lines = e.lines();
    assert_eq!(lines.len(), e.blocks().len(), "line/block count: {at}");
    assert!(!lines.is_empty(), "missing first block: {at}");
    let mut start = 0;
    for (line, block) in lines.iter().zip(e.blocks()) {
        range(line.range.clone());
        assert_eq!(line.range.start, start, "block offset: {at}");
        assert_eq!(
            &text[line.range.clone()],
            block.text(),
            "line/block mismatch: {at}"
        );
        start = line.range.end + 1;
        if let Some(id) = &block.vid {
            assert_eq!(
                e.groups().get(id).map(|g| g.scope),
                Some(Scope::Paragraph),
                "paragraph id: {at}"
            );
        }
        check_runs(&block.runs, e.groups(), at);
    }
    assert_eq!(start, text.len() + 1, "last block: {at}");
    for group in e.alternatives() {
        range(group.range.clone());
        assert!(group.active < group.variants, "visible variant index: {at}");
    }
    for (id, group) in e.groups().iter() {
        assert!(
            group.active < group.variants.len(),
            "active variant {id}: {at}"
        );
        let mut saved = BTreeSet::new();
        for (index, runs) in &group.saved_runs {
            assert!(
                saved.insert(*index) && *index < group.variants.len(),
                "saved slot {id}/{index}: {at}"
            );
            check_runs(runs, e.groups(), at);
            let restored = runs.iter().map(|r| r.text.as_str()).collect::<String>();
            // Active entries can be historical caches. Inactive ones must be restorable.
            if *index != group.active {
                assert_eq!(
                    restored, group.variants[*index],
                    "saved text {id}/{index}: {at}"
                );
            }
        }
    }
}

fn same_document(e: &Editor, expected: &Editor, at: &str) {
    assert_eq!(
        e.text(),
        expected.text(),
        "text after history round-trip: {at}"
    );
    assert_eq!(
        e.blocks(),
        expected.blocks(),
        "runs after history round-trip: {at}"
    );
    assert_eq!(
        e.groups(),
        expected.groups(),
        "groups after history round-trip: {at}"
    );
}

fn full_history_round_trip(e: &mut Editor, at: &str) {
    while e.redo() {
        check(e, at);
    }
    let tip = e.clone_without_history();
    let mut undone = 0;
    while e.undo() {
        undone += 1;
        check(e, at);
    }
    assert!(undone > 0, "no edits reached history: {at}");
    let oldest = e.clone_without_history();
    for _ in 0..undone {
        assert!(e.redo(), "missing redo: {at}");
        check(e, at);
    }
    assert!(!e.redo(), "extra redo: {at}");
    same_document(e, &tip, at);
    for _ in 0..undone {
        assert!(e.undo(), "missing undo: {at}");
    }
    assert!(!e.undo(), "extra undo: {at}");
    same_document(e, &oldest, at);
}

#[test]
fn nested_alternatives_survive_random_cycles_edits_and_history() {
    let mut visited = BTreeSet::new();
    for seed in 1..=SEEDS {
        let mut rng = Rng::new(0x93d9_f2a7 ^ seed);
        let mut e = make_editor(seed);
        let ids = nested(&mut e, &mut rng);
        for step in 0..STEPS {
            e.set_time_ms((step as u64 + 1) * 1_000);
            let layer = choose(&mut rng, ids.len());
            let id = &ids[layer];
            let replacement = [WORDS, SENTENCES, PARAGRAPHS][layer];
            let text = replacement[choose(&mut rng, replacement.len())];
            let variant = e.groups().get(id).map(|group| {
                (
                    choose(&mut rng, group.variants.len()),
                    group.active,
                    group.variants.len(),
                )
            });
            let op = choose(&mut rng, 9);
            let took = match (op, variant, e.group_range(id)) {
                (0, Some((index, _, _)), Some(_)) => e.activate(id, index),
                (1, Some((index, _, _)), Some(_)) => e.edit_variant(id, index, text),
                (2..=3, Some((_, active, count)), Some(_)) if count > 1 => {
                    let next = if op == 2 {
                        (active + 1) % count
                    } else {
                        (active + count - 1) % count
                    };
                    e.activate_cycle(id, next).is_some()
                }
                (4, _, Some(r)) if !r.is_empty() => {
                    let ends: Vec<_> = e.text()[r.clone()]
                        .char_indices()
                        .map(|(i, _)| r.start + i)
                        .collect();
                    let at = ends[choose(&mut rng, ends.len())];
                    e.select(at..at);
                    e.insert("é");
                    true
                }
                (5, _, Some(_)) => e.add_variant(id, text).is_some(),
                (6, _, _) => e.undo(),
                (7, _, _) => e.redo(),
                (8, _, Some(r)) => {
                    e.select(r);
                    e.cycle(if choose(&mut rng, 2) == 0 { 1 } else { -1 })
                }
                _ => false,
            };
            if took {
                visited.insert((layer, op));
            }
            check(
                &e,
                &format!("alternatives seed {seed}, step {step}, layer {layer}, op {op}"),
            );
        }
        full_history_round_trip(&mut e, &format!("alternatives seed {seed}, history"));
    }
    for layer in 0..3 {
        for op in 0..9 {
            assert!(
                visited.contains(&(layer, op)),
                "layer {layer}, op {op} never took effect"
            );
        }
    }
}

const MOTIONS: &[&str] = &[
    "h", "j", "k", "l", "{", "}", "W", "B", "E", "$", "0", "g g", "G",
];
const NORMAL: &[&str] = &[
    "v",
    "V",
    "i",
    "a",
    "r é",
    "C",
    "D",
    "S",
    "s",
    "X",
    "Y",
    "~",
    "J",
    "o",
    "p",
    "P",
    "u",
    "Ctrl+R",
    "Tab",
    "Shift+Tab",
    "d",
    "2",
    "Escape",
];
const VISUAL: &[&str] = &[
    "o",
    "p",
    "P",
    "y",
    "d",
    "c",
    "~",
    "V",
    "v",
    "Tab",
    "Shift+Tab",
    "Escape",
];
const INSERT: &[&str] = &[
    "é",
    "🌿",
    "中",
    " ",
    "Backspace",
    "Enter",
    "Left",
    "Right",
    "Escape",
    "Ctrl+[",
];

#[test]
fn vim_state_machine_survives_random_multibyte_input_and_history() {
    let mut seen = BTreeSet::new();
    let mut seen_keys = BTreeSet::new();
    let mut saw_pending = false;
    let mut saw_cycle = false;
    for seed in 1..=SEEDS {
        let mut rng = Rng::new(0xa6e7_1d31 ^ seed);
        let mut e = make_editor(seed);
        let ids = nested(&mut e, &mut rng);
        e.set_vim(true);
        let word = e.group_range(&ids[0]).expect("visible seeded word");
        assert!(e.vim_move_to_byte(word.start));
        assert!(e.key("Tab"));
        assert!(
            e.take_last_cycle().is_some(),
            "Vim Tab did not cycle seeded Alternatives"
        );
        assert!(e.key("Shift+Tab"));
        assert!(
            e.take_last_cycle().is_some(),
            "Vim Shift+Tab did not cycle seeded Alternatives"
        );
        for step in 0..STEPS {
            e.set_time_ms((step as u64 + 1) * 1_000);
            let mode = e.vim_mode();
            seen.insert(format!("{mode:?}"));
            saw_pending |= !e.vim_pending().is_empty();
            let pool = match mode {
                VimMode::Insert => INSERT,
                _ if choose(&mut rng, 4) == 0 => MOTIONS,
                VimMode::Visual | VimMode::VisualLine => VISUAL,
                _ => NORMAL,
            };
            let sequence = pool[choose(&mut rng, pool.len())];
            seen_keys.insert(sequence);
            let keys = if sequence == " " {
                vec!["Space"]
            } else {
                sequence.split(' ').collect()
            };
            for key in keys {
                e.key(key);
                saw_cycle |= e.take_last_cycle().is_some();
                check(
                    &e,
                    &format!("Vim seed {seed}, step {step}, {mode:?}, {sequence:?}, key {key:?}"),
                );
            }
        }
        full_history_round_trip(&mut e, &format!("Vim seed {seed}, history"));
    }
    assert_eq!(
        seen,
        ["Insert", "Normal", "Visual", "VisualLine"]
            .map(str::to_string)
            .into()
    );
    assert!(saw_pending);
    assert!(saw_cycle);
    for key in MOTIONS.iter().chain(NORMAL).chain(VISUAL).chain(INSERT) {
        assert!(
            seen_keys.contains(key),
            "key sequence never sampled: {key:?}"
        );
    }
}

#[test]
fn vim_put_restores_alternatives_hidden_two_levels_deep() {
    let mut e = make_editor(17);
    let [word, sentence, paragraph] = nested(&mut e, &mut Rng::new(17));
    let original = e.text().to_owned();
    assert!(e.activate(&sentence, 1));
    assert!(e.activate(&paragraph, 1));
    assert!(e.group_range(&sentence).is_none() && e.group_range(&word).is_none());
    e.set_vim(true);
    assert!(e.vim_move_to_byte(0));
    assert!(e.key("d"));
    assert!(e.key("d"));
    assert!(e.groups().get(&paragraph).is_none());
    assert!(e.key("P"));
    assert!(e.activate(&paragraph, 0));
    assert!(e.activate(&sentence, 0));
    assert!(e.group_range(&word).is_some());
    assert_eq!(e.text(), original);
    check(&e, "linewise put with two hidden scopes");
}
