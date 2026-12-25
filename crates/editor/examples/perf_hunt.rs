//! Scaling benchmark for the pure editor, using generated documents only.
//!
//! `cargo run --release -p editor --example perf_hunt -- [filter] [blocks,blocks,...]`
//!
//! Prints the median, minimum and maximum of repeated runs after a warm-up.

use std::hint::black_box;
use std::time::Instant;

use editor::Editor;
use editor::review::{Anchor, Kind, ReviewItem, Scope, Status};

const WARMUP: usize = 2;
const REPEATS: usize = 11;

fn markdown(blocks: usize) -> String {
    let mut out = String::with_capacity(blocks * 200);
    for i in 0..blocks {
        match i % 20 {
            0 => out.push_str(&format!("## Section {i}\n\n")),
            7 => out.push_str(&format!("- list item {i} with *some* emphasis\n\n")),
            _ => out.push_str(&format!(
                "Paragraph {i} explores **careful prose** with *subtle cadence*, `inline code` \
                 and a [link](https://example.com/{i}) so that runs and wrapping look real.\n\n"
            )),
        }
    }
    out
}

/// Inline comments spread evenly over the document, each on the first word of its block.
fn reviews(ed: &Editor, count: usize) -> Vec<ReviewItem> {
    let blocks = ed.blocks();
    (0..count)
        .filter_map(|i| {
            let block = i * blocks.len() / count;
            let text = blocks[block].text();
            let quote = text.split_whitespace().next()?.to_string();
            let end = quote.encode_utf16().count();
            Some(ReviewItem {
                id: format!("r{i}"),
                kind: Kind::Comment,
                scope: Scope::Inline,
                body: "Check this".into(),
                status: Status::Open,
                created_at: 0,
                author: None,
                suggestion: None,
                anchor: Some(Anchor::new(block, 0, end, quote)),
            })
        })
        .collect()
}

struct Bench {
    filter: String,
}

impl Bench {
    /// Times `run` on a fresh `setup()` value each repeat; `ops` divides the result.
    fn case<S, R>(
        &self,
        name: &str,
        blocks: usize,
        ops: usize,
        mut setup: impl FnMut() -> S,
        mut run: impl FnMut(&mut S) -> R,
    ) {
        if !name.contains(&self.filter) {
            return;
        }
        let mut times = Vec::with_capacity(REPEATS);
        for i in 0..WARMUP + REPEATS {
            let mut state = setup();
            let start = Instant::now();
            black_box(run(&mut state));
            let ms = start.elapsed().as_secs_f64() * 1000.0 / ops as f64;
            if i >= WARMUP {
                times.push(ms);
            }
        }
        times.sort_by(f64::total_cmp);
        println!(
            "{name:<26} blocks={blocks:<6} median={:>10.4}ms min={:>10.4}ms max={:>10.4}ms",
            times[REPEATS / 2],
            times[0],
            times[REPEATS - 1]
        );
    }
}

fn type_chars(ed: &mut Editor, n: usize) {
    for _ in 0..n {
        ed.insert("x");
    }
}

fn main() {
    let mut args = std::env::args().skip(1);
    let bench = Bench {
        filter: args.next().unwrap_or_default(),
    };
    let sizes: Vec<usize> = args.next().map_or_else(
        || vec![100, 1_000, 10_000],
        |s| s.split(',').filter_map(|n| n.parse().ok()).collect(),
    );
    for n in sizes {
        let md = markdown(n);
        let mut base = Editor::decode(&md);
        let middle = base.lines()[n / 2].range.start + 3;
        base.select(middle..middle);
        let mut reviewed = base.clone();
        let items = reviews(&reviewed, 200.min(n));
        reviewed.set_reviews(items);
        let file = reviewed.encode();
        let len = base.text().len();

        bench.case("decode", n, 1, || (), |()| Editor::decode(&md));
        bench.case("decode_reviews", n, 1, || (), |()| Editor::decode(&file));
        bench.case("encode", n, 1, || base.clone(), |e| e.encode());
        bench.case("lines", n, 1, || base.clone(), |e| e.lines());
        bench.case("spans", n, 1, || base.clone(), |e| e.spans());
        bench.case("alternatives", n, 1, || base.clone(), |e| e.alternatives());
        bench.case("type_char", n, 5, || base.clone(), |e| type_chars(e, 5));
        bench.case(
            "type_char_200_reviews",
            n,
            5,
            || reviewed.clone(),
            |e| {
                type_chars(e, 5);
            },
        );
        bench.case("backspace", n, 1, || base.clone(), Editor::backspace);
        bench.case("enter", n, 1, || base.clone(), Editor::enter);
        bench.case(
            "arrow_down",
            n,
            10,
            || base.clone(),
            |e| {
                for _ in 0..10 {
                    e.key("down");
                }
            },
        );
        bench.case(
            "select_all_bold",
            n,
            1,
            || base.clone(),
            |e| {
                e.select(0..len);
                e.toggle_bold()
            },
        );
        bench.case(
            "select_all_copy",
            n,
            1,
            || base.clone(),
            |e| {
                e.select(0..len);
                e.copy()
            },
        );
        bench.case("paste_document", n, 1, || base.clone(), |e| e.paste(&md));
        let mut yanked = base.clone();
        yanked.set_vim(true);
        yanked.key("escape");
        for key in ["y", "w"] {
            yanked.key(key);
        }
        for (name, keys) in [("vim_put", "p"), ("vim_put_50", "50p")] {
            bench.case(
                name,
                n,
                1,
                || yanked.clone(),
                |e| {
                    let before = e.text().len();
                    for key in keys.chars() {
                        e.key(&key.to_string());
                    }
                    assert!(e.text().len() > before, "the put must add text");
                },
            );
        }
        bench.case(
            "undo",
            n,
            1,
            || {
                let mut e = base.clone();
                e.insert("x");
                e
            },
            Editor::undo,
        );
        bench.case(
            "undo_200_reviews",
            n,
            1,
            || {
                let mut e = reviewed.clone();
                e.insert("x");
                e
            },
            Editor::undo,
        );
    }
}
