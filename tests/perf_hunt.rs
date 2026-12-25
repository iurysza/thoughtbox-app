#![cfg(feature = "test-support")]
//! Whole-app scaling benchmark on generated documents. Ignored by default because it only times:
//! `cargo test --release --features test-support --test perf_hunt -- --ignored --nocapture`

use std::time::{Duration, Instant};

use editor::Editor;
use editor::review::{Anchor, Kind, ReviewItem, Scope, Status};
use gpui::{TestAppContext, VisualTestContext, px, size};
use thoughtbox::app::{self, Launch};
use thoughtbox::prefs::Prefs;

const WARMUP: usize = 3;
const REPEATS: usize = 15;

fn document(blocks: usize, reviews: usize) -> String {
    let md: String = (0..blocks)
        .map(|i| {
            format!(
                "Paragraph {i} explores **careful prose** with *subtle cadence*, `inline code` \
                 and enough words that wrapping and layout look real.\n\n"
            )
        })
        .collect();
    let mut ed = Editor::decode(&md);
    let items = (0..reviews)
        .map(|i| ReviewItem {
            id: format!("r{i}"),
            kind: Kind::Comment,
            scope: Scope::Inline,
            body: "Check this".into(),
            status: Status::Open,
            created_at: 0,
            author: None,
            suggestion: None,
            anchor: Some(Anchor::new(
                i * ed.blocks().len() / reviews,
                0,
                9,
                "Paragraph",
            )),
        })
        .collect();
    ed.set_reviews(items);
    ed.encode()
}

fn report(name: &str, blocks: usize, reviews: usize, mut run: impl FnMut()) {
    let mut times: Vec<f64> = (0..WARMUP + REPEATS)
        .map(|_| {
            let start = Instant::now();
            run();
            start.elapsed().as_secs_f64() * 1000.0
        })
        .skip(WARMUP)
        .collect();
    times.sort_by(f64::total_cmp);
    println!(
        "APP {name:<12} blocks={blocks:<6} reviews={reviews:<4} median={:>9.3}ms min={:>9.3}ms max={:>9.3}ms",
        times[REPEATS / 2],
        times[0],
        times[REPEATS - 1]
    );
}

#[gpui::test]
#[ignore = "benchmark, run by hand"]
fn bench_typing_and_redraw(cx: &mut TestAppContext) {
    cx.update(app::init);
    for (blocks, reviews) in [
        (1_000, 0),
        (1_000, 1),
        (1_000, 200),
        (10_000, 0),
        (10_000, 1),
        (10_000, 200),
    ] {
        let markdown = document(blocks, reviews);
        let handle = cx
            .update(|cx| {
                app::open_window(
                    cx,
                    Launch {
                        markdown,
                        prefs: Prefs::default(),
                        size: size(px(1280.0), px(807.0)),
                    },
                )
            })
            .expect("window opens");
        let mut vcx = VisualTestContext::from_window(handle.into(), cx);
        vcx.run_until_parked();
        report("type_char", blocks, reviews, || vcx.simulate_input("x"));
        report("arrow_left", blocks, reviews, || {
            vcx.simulate_keystrokes("left")
        });
        report("enter", blocks, reviews, || {
            vcx.simulate_keystrokes("enter")
        });
        report("redraw", blocks, reviews, || {
            vcx.cx
                .background_executor
                .advance_clock(Duration::from_millis(530));
            vcx.run_until_parked();
            vcx.refresh().expect("refresh");
        });
        let text = handle
            .update(&mut vcx, |ws, w, cx| ws.snapshot(w, cx).markdown)
            .expect("window open");
        assert!(text.contains("xxxx"), "typing must reach the document");
    }
}
