//! Prints every review anchor after each step of a seeded random editing session, so two builds
//! can be compared: run on both and `cmp` the output.
//!
//! `cargo run --release -p editor --example review_trace -- [seeds]`

use editor::Editor;
use editor::model::Rng;
use editor::review::{Anchor, Kind, ReviewItem, Scope, Status};

const TYPED: &[&str] = &[
    "a",
    "word",
    " ",
    "é",
    "👍🏽",
    "repeat",
    "\n",
    "two\nlines",
    "",
];

fn pick(rng: &mut Rng, n: usize) -> usize {
    ((rng.next_f64() * n as f64) as usize).min(n - 1)
}

fn items(ed: &Editor, rng: &mut Rng) -> Vec<ReviewItem> {
    (0..12)
        .filter_map(|i| {
            let block = pick(rng, ed.blocks().len());
            let text: Vec<u16> = ed.blocks()[block].text().encode_utf16().collect();
            if text.is_empty() {
                return None;
            }
            let paragraph = i % 3 == 0;
            let start = if paragraph { 0 } else { pick(rng, text.len()) };
            let end = if paragraph {
                text.len()
            } else {
                (start + 1 + pick(rng, 8)).min(text.len())
            };
            let quote = String::from_utf16(&text[start..end]).ok()?;
            Some(ReviewItem {
                id: format!("r{i}"),
                kind: if i % 2 == 0 {
                    Kind::Comment
                } else {
                    Kind::Suggestion
                },
                scope: if paragraph {
                    Scope::Paragraph
                } else {
                    Scope::Inline
                },
                body: "note".into(),
                status: Status::Open,
                created_at: 0,
                author: None,
                suggestion: (i % 2 == 1).then(|| "new".into()),
                anchor: Some(Anchor::new(block, start, end, quote)),
            })
        })
        .collect()
}

fn main() {
    let seeds: u64 = std::env::args()
        .nth(1)
        .and_then(|s| s.parse().ok())
        .unwrap_or(300);
    for seed in 0..seeds {
        let mut rng = Rng::new(seed);
        let mut ed = Editor::decode(
            "# Title repeat\n\nThe **quick** brown fox 👍🏽 jumps.\n\nrepeat repeat repeat\n\n\
             - item one\n\n- item two\n\n> quoted *é* line\n\nrepeat repeat repeat\n\n\
             | A | B |\n| --- | --- |\n| one | two |\n\nLast plain words here.",
        );
        ed.set_seed(seed);
        ed.set_time_ms(0);
        let list = items(&ed, &mut rng);
        ed.set_reviews(list);
        for step in 0..60 {
            ed.set_time_ms(step * 400);
            let len = ed.text().len();
            let a = pick(&mut rng, len + 1);
            match pick(&mut rng, 10) {
                0..=2 => ed.select(a..a),
                3 => ed.select(a..(a + pick(&mut rng, 30)).min(len)),
                _ => {}
            }
            let op = pick(&mut rng, 12);
            let changed = match op {
                0..=4 => ed.insert(TYPED[pick(&mut rng, TYPED.len())]),
                5 | 6 => ed.backspace(),
                7 => ed.delete_forward(),
                8 => ed.enter(),
                9 => ed.undo(),
                10 => ed.redo(),
                _ => ed.toggle_bold(),
            };
            println!("{seed}.{step} op{op} {changed} {:?}", ed.selection());
            for r in ed.reviews() {
                println!("  {} {:?}", r.id, r.anchor);
            }
        }
        println!("{}", ed.encode());
    }
}
