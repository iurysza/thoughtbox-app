#![cfg(feature = "test-support")]
//! Whole-app scaling benchmark on generated documents. Ignored by default because it only times:
//! `cargo test --release --features test-support --bench perf_hunt -- --ignored --nocapture`

use std::time::{Duration, Instant};

use editor::Editor;
use editor::review::{Anchor, Kind, ReviewItem, Scope, Status};
use gpui::{
    Modifiers, MouseMoveEvent, ScrollDelta, ScrollEvent, TestAppContext, VisualTestContext,
    WindowHandle, point, px, size,
};
use thoughtbox::Workspace;
use thoughtbox::app::{self, Launch, test_support};
use thoughtbox::lab::{CardActionKind, LabKind, TrimLevel};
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

fn open(cx: &mut TestAppContext, markdown: String) -> (VisualTestContext, WindowHandle<Workspace>) {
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
    let vcx = VisualTestContext::from_window(handle.into(), cx);
    vcx.run_until_parked();
    (vcx, handle)
}

fn redraw(vcx: &mut VisualTestContext, handle: WindowHandle<Workspace>) {
    handle
        .update(vcx, |_, w, cx| {
            cx.notify();
            w.refresh();
        })
        .expect("window open");
    vcx.run_until_parked();
}

#[gpui::test]
#[ignore = "benchmark, run by hand"]
fn bench_table_redraw(cx: &mut TestAppContext) {
    cx.update(app::init);
    for rows in [20, 200, 2_000, 10_000] {
        let mut md = String::from("| Name | Role | Notes |\n| --- | --- | --- |\n");
        for i in 0..rows {
            md.push_str(&format!(
                "| Person {i} | Writer | Some **notes** about row {i} |\n"
            ));
        }
        let (mut vcx, handle) = open(cx, md);
        report("table_draw", rows, 0, || redraw(&mut vcx, handle));
        report("table_type", rows, 0, || vcx.simulate_input("x"));
    }
}

#[gpui::test]
#[ignore = "benchmark, run by hand"]
fn bench_export_preview(cx: &mut TestAppContext) {
    cx.update(app::init);
    for blocks in [100, 1_000, 5_000] {
        let (mut vcx, handle) = open(cx, document(blocks, 0));
        report("plain_draw", blocks, 0, || redraw(&mut vcx, handle));
        handle
            .update(&mut vcx, |ws, w, cx| {
                ws.run_command_for_test("source", w, cx)
            })
            .expect("window open");
        vcx.run_until_parked();
        report("export_draw", blocks, 0, || redraw(&mut vcx, handle));
    }
}

/// Opens a Lens pass over `blocks` paragraphs that each hold one filler phrase.
fn lens_pass(
    cx: &mut TestAppContext,
    blocks: usize,
    kind: LabKind,
) -> (VisualTestContext, WindowHandle<Workspace>) {
    let md = (0..blocks)
        .map(|i| {
            format!("Paragraph {i} is really basically just a draft. In order to test carefully, I kind of wrote the sentence with extra filler words.\n\n")
        })
        .collect();
    let (mut vcx, handle) = open(cx, md);
    handle
        .update(&mut vcx, |ws, w, cx| {
            test_support::start_lab(ws, kind, w, cx);
            test_support::deliver_offline_lab(ws, cx);
        })
        .expect("window open");
    vcx.run_until_parked();
    (vcx, handle)
}

#[gpui::test]
#[ignore = "benchmark, run by hand"]
fn bench_lens(cx: &mut TestAppContext) {
    cx.update(app::init);
    for blocks in [100, 500, 2_000] {
        let (mut vcx, _) = lens_pass(cx, blocks, LabKind::Filler);
        let mut x = 0.0;
        report("lens_hover", blocks, 0, || {
            x += 1.0;
            vcx.simulate_event(MouseMoveEvent {
                position: point(px(20.0 + x), px(700.0)),
                pressed_button: None,
                modifiers: Modifiers::none(),
            });
        });
        let mut times: Vec<f64> = (0..5)
            .map(|_| {
                let (mut vcx, handle) = lens_pass(cx, blocks, LabKind::Trim(TrimLevel::Half));
                let start = Instant::now();
                handle
                    .update(&mut vcx, |ws, w, cx| {
                        test_support::lab_card_action(ws, CardActionKind::ApplyAll, w, cx);
                    })
                    .expect("window open");
                let ms = start.elapsed().as_secs_f64() * 1000.0;
                let status = handle
                    .update(&mut vcx, |ws, w, cx| ws.snapshot(w, cx).status_message)
                    .expect("window open")
                    .unwrap_or_default();
                assert!(
                    status.starts_with("Ghosted"),
                    "nothing was ghosted: {status:?}"
                );
                eprintln!("{status}");
                ms
            })
            .collect();
        times.sort_by(f64::total_cmp);
        println!(
            "APP ghost_all    blocks={blocks:<6} reviews=0    median={:>9.3}ms min={:>9.3}ms max={:>9.3}ms",
            times[2], times[0], times[4]
        );
    }
}

/// Prints how far each Export tab scrolls, so two builds can be compared for layout changes.
#[gpui::test]
#[ignore = "layout trace, run by hand"]
fn trace_export_layout(cx: &mut TestAppContext) {
    cx.update(app::init);
    let part = "# Title\n\nA **bold** and *soft* paragraph with `code` that is long enough to wrap \
                over more than one line in the preview, whatever the tab, because it keeps going \
                and going.\n\n> quoted one\n\n> quoted two\n\n- first\n- second\n\n1. one\n2. two\n\n\
                - [ ] open\n- [x] done\n\n```\nlet x = 1;\n# not a title\n```\n\n## Next\n\n\
                | A | B |\n| --- | --- |\n| one | two |\n\nLast words.\n\n";
    for repeat in [1, 3, 12] {
        for format in ["markdown", "plain", "rich"] {
            let (mut vcx, handle) = open(cx, part.repeat(repeat));
            for command in ["source".to_string(), format!("source.format.{format}")] {
                handle
                    .update(&mut vcx, |ws, w, cx| {
                        ws.run_command_for_test(&command, w, cx)
                    })
                    .expect("window open");
                vcx.run_until_parked();
            }
            vcx.cx
                .background_executor
                .advance_clock(std::time::Duration::from_secs(1));
            redraw(&mut vcx, handle);
            for _ in 0..200 {
                vcx.simulate_event(ScrollEvent {
                    position: point(px(640.0), px(380.0)),
                    delta: ScrollDelta::Pixels(point(px(0.0), px(-120.0))),
                    ..ScrollEvent::default()
                });
            }
            let y = handle
                .update(&mut vcx, |ws, w, cx| ws.snapshot(w, cx).export_scroll_y)
                .expect("window open");
            println!("LAYOUT {format} x{repeat} scrolls {y:?}");
        }
    }
}

/// Times common keys on documents of several shapes, to find work that grows with the document.
#[gpui::test]
#[ignore = "benchmark, run by hand"]
fn bench_key_sweep(cx: &mut TestAppContext) {
    cx.update(app::init);
    let sentence = "Some words with **bold** and *soft* text run on and on. ";
    let list = |n: usize| (0..n).map(|i| format!("{}. Item {i}\n", i + 1)).collect();
    let code = |n: usize| format!("```\n{}```\n", "let x = 1;\n".repeat(n));
    let shapes: [(&str, [String; 2]); 5] = [
        ("paragraphs", [document(500, 0), document(5_000, 0)]),
        ("reviewed", [document(500, 50), document(500, 500)]),
        ("one_para", [sentence.repeat(200), sentence.repeat(2_000)]),
        ("numbered", [list(500), list(5_000)]),
        ("code", [code(500), code(5_000)]),
    ];
    for (shape, sizes) in shapes {
        for (step, markdown) in sizes.into_iter().enumerate() {
            let bytes = markdown.len();
            let (mut vcx, handle) = open(cx, markdown);
            println!("SWEEP {shape} size={step} bytes={bytes}");
            report("draw", step, 0, || redraw(&mut vcx, handle));
            for keys in [
                "x",
                "backspace",
                "down",
                "right",
                "alt-right",
                "cmd-right",
                "shift-down",
                "pagedown",
                "cmd-down",
                "enter",
                "cmd-up",
                "cmd-b",
                "cmd-z",
                "cmd-a",
                "cmd-c",
            ] {
                report(keys, step, 0, || vcx.simulate_keystrokes(keys));
            }
        }
    }
}

/// Types into one very long paragraph for long enough to attach a profiler.
#[gpui::test]
#[ignore = "profiling loop, run by hand"]
fn profile_long_paragraph(cx: &mut TestAppContext) {
    cx.update(app::init);
    let text = "Some words with **bold** and *soft* text run on and on. ".repeat(2_000);
    let (mut vcx, _) = open(cx, text);
    let start = Instant::now();
    while start.elapsed() < Duration::from_secs(8) {
        vcx.simulate_input("x");
    }
}

/// Presses Clear in the Review drawer with every note open.
#[gpui::test]
#[ignore = "benchmark, run by hand"]
fn bench_review_clear(cx: &mut TestAppContext) {
    cx.update(app::init);
    for (blocks, reviews) in [(200, 20), (1_000, 100), (1_000, 400)] {
        let mut times: Vec<f64> = (0..5)
            .map(|_| {
                let (mut vcx, handle) = open(cx, document(blocks, reviews));
                handle
                    .update(&mut vcx, |ws, w, cx| {
                        ws.run_command_for_test("review", w, cx)
                    })
                    .expect("window open");
                vcx.run_until_parked();
                vcx.cx
                    .background_executor
                    .advance_clock(Duration::from_secs(1));
                redraw(&mut vcx, handle);
                let before = handle
                    .update(&mut vcx, |ws, _, _| ws.review_ids().len())
                    .expect("window open");
                assert_eq!(before, reviews, "every note must be loaded");
                let start = Instant::now();
                handle
                    .update(&mut vcx, |ws, _, cx| {
                        test_support::press_review_clear(ws, cx)
                    })
                    .expect("window open");
                vcx.run_until_parked();
                let ms = start.elapsed().as_secs_f64() * 1000.0;
                let left = handle
                    .update(&mut vcx, |ws, _, _| ws.review_ids().len())
                    .expect("window open");
                assert_eq!(left, 0, "every note must be gone");
                ms
            })
            .collect();
        times.sort_by(f64::total_cmp);
        println!(
            "APP review_clear blocks={blocks:<6} reviews={reviews:<4} median={:>9.3}ms min={:>9.3}ms max={:>9.3}ms",
            times[2], times[0], times[4]
        );
    }
}

/// Suspects that only show in unusual documents: wrapped Vim motion and many notes in one
/// long paragraph, and notes whose quote is gone.
#[gpui::test]
#[ignore = "benchmark, run by hand"]
fn bench_rare_shapes(cx: &mut TestAppContext) {
    cx.update(app::init);
    let sentence = "Some words with **bold** and *soft* text run on and on. ";
    for repeat in [20, 200, 2_000] {
        let markdown = sentence.repeat(repeat);
        let handle = cx
            .update(|cx| {
                app::open_window(
                    cx,
                    Launch {
                        markdown,
                        prefs: Prefs {
                            vim_mode: true,
                            ..Prefs::default()
                        },
                        size: size(px(1280.0), px(807.0)),
                    },
                )
            })
            .expect("window opens");
        let mut vcx = VisualTestContext::from_window(handle.into(), cx);
        vcx.run_until_parked();
        report("vim_gj", repeat, 0, || vcx.simulate_keystrokes("g j"));
        report("vim_w", repeat, 0, || vcx.simulate_keystrokes("w"));
    }
    for (repeat, reviews) in [(200, 100), (2_000, 100), (2_000, 500)] {
        for detached in [false, true] {
            let mut ed = Editor::decode(&sentence.repeat(repeat));
            let len = ed.text().len();
            let items = (0..reviews)
                .map(|i| {
                    let at = i * (len - 60) / reviews;
                    let quote = if detached {
                        "gone for good".to_string()
                    } else {
                        ed.text()[at..at + 9].to_string()
                    };
                    let mut anchor = Anchor::new(0, at, at + 9, &quote);
                    anchor.detached = detached;
                    ReviewItem {
                        id: format!("r{i}"),
                        kind: Kind::Comment,
                        scope: Scope::Inline,
                        body: "Check this".into(),
                        status: Status::Open,
                        created_at: 0,
                        author: None,
                        suggestion: None,
                        anchor: Some(anchor),
                    }
                })
                .collect();
            ed.set_reviews(items);
            let (mut vcx, handle) = open(cx, ed.encode());
            let kind = if detached { "gone" } else { "held" };
            report(&format!("{kind}_draw"), repeat, reviews, || {
                redraw(&mut vcx, handle)
            });
            report(&format!("{kind}_type"), repeat, reviews, || {
                vcx.simulate_input("x")
            });
        }
    }
}

/// Offline Lens passes run on the UI thread when a pass is delivered.
#[test]
#[ignore = "benchmark, run by hand"]
fn bench_offline_lens() {
    let prose = "I think we should definately just really try to utilize teh plan in order to \
                 make it very good. ";
    for (shape, text) in [
        ("prose_x100", format!("{prose}\n\n").repeat(100)),
        ("prose_x1000", format!("{prose}\n\n").repeat(1_000)),
        ("one_para_x100", prose.repeat(100)),
        ("one_para_x400", prose.repeat(400)),
    ] {
        let bytes = text.len();
        for (name, kind) in [
            ("typos", LabKind::Typos),
            ("weak", LabKind::Weak),
            ("filler", LabKind::Filler),
            ("trim", LabKind::Trim(TrimLevel::Tighten)),
        ] {
            let mut times: Vec<f64> = (0..5)
                .map(|_| {
                    let start = Instant::now();
                    std::hint::black_box(thoughtbox::lab::offline_suggestions(&text, kind, None));
                    start.elapsed().as_secs_f64() * 1000.0
                })
                .collect();
            times.sort_by(f64::total_cmp);
            println!(
                "LENS {name:<7} {shape:<14} bytes={bytes:<7} median={:>10.3}ms min={:>10.3}ms max={:>10.3}ms",
                times[2], times[0], times[4]
            );
        }
    }
}
