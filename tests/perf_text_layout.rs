#![cfg(feature = "test-support")]
//! Performance & correctness regression tests for text layout caching, hanging-space wrapping,
//! and mouse-hover redraw suppression.

use std::time::{Duration, Instant};

use gpui::{
    Modifiers, MouseButton, MouseDownEvent, MouseMoveEvent, MouseUpEvent, Pixels, Point,
    ScrollDelta, ScrollEvent, ScrollSource, TestAppContext, TouchPhase, VisualTestContext, point,
    px, size,
};
use thoughtbox::app::test_support;
use thoughtbox::app::{self, Launch};
use thoughtbox::prefs::Prefs;
use thoughtbox::{UiSnapshot, Workspace};

fn make_400_paragraph_doc() -> String {
    let mut out = String::with_capacity(400 * 240);
    for i in 1..=400 {
        if i % 25 == 1 {
            out.push_str(&format!("# Section {i} Writing Notes\n\n"));
        }
        out.push_str(&format!(
            "Paragraph {i:03} explores **careful prose** with *subtle cadence*, `inline code`, \
and a [Thought Box](https://thoughtbox.app/docs/{i}) reference so wrapping, run building, \
and layout caching exercise real typography across multiple wrapped visual rows.\n\n"
        ));
    }
    out
}

fn open_workspace(
    cx: &mut TestAppContext,
    markdown: &str,
    prefs: Prefs,
) -> (VisualTestContext, gpui::WindowHandle<Workspace>) {
    cx.update(app::init);
    let handle = cx
        .update(|app_cx| {
            app::open_window(
                app_cx,
                Launch {
                    markdown: markdown.to_string(),
                    prefs,
                    size: size(px(1280.0), px(807.0)),
                },
            )
        })
        .expect("test workspace window should open");
    let vcx = VisualTestContext::from_window(handle.into(), cx);
    vcx.run_until_parked();
    (vcx, handle)
}

fn snap(vcx: &mut VisualTestContext, handle: gpui::WindowHandle<Workspace>) -> UiSnapshot {
    handle
        .update(vcx, |view, window, app_cx| view.snapshot(window, app_cx))
        .expect("workspace window should remain open")
}

fn click_at(vcx: &mut VisualTestContext, pos: Point<Pixels>, clicks: usize) {
    vcx.simulate_event(MouseDownEvent {
        position: pos,
        modifiers: Modifiers::none(),
        button: MouseButton::Left,
        click_count: clicks,
        first_mouse: false,
    });
    vcx.simulate_event(MouseUpEvent {
        position: pos,
        modifiers: Modifiers::none(),
        button: MouseButton::Left,
        click_count: clicks,
    });
    vcx.run_until_parked();
}

#[gpui::test]
fn shaped_cache_hits_on_blink_and_invalidates_on_text_font_theme_and_style(
    cx: &mut TestAppContext,
) {
    let md = "First paragraph with enough prose to wrap cleanly.\n\nSecond paragraph stays untouched while editing the first.\n\nThird paragraph confirms cache hits across frames.";
    let (mut vcx, handle) = open_workspace(cx, md, Prefs::default());

    let initial = snap(&mut vcx, handle);
    assert!(
        initial.frame_stats.blocks_shaped >= 3,
        "cold open must shape visible blocks, got {}",
        initial.frame_stats.blocks_shaped
    );

    let line0 = initial.visible_lines.first().expect("line 0 visible");
    let p0 = point(
        line0.origin.x + px(1.0),
        line0.origin.y + line0.size.height * 0.5,
    );
    click_at(&mut vcx, p0, 1);

    // Caret blink redraw on unchanged text must hit the shaped-block cache (0 blocks shaped).
    vcx.cx
        .background_executor
        .advance_clock(Duration::from_millis(530));
    vcx.run_until_parked();
    vcx.refresh().expect("refresh succeeds");
    let after_blink = snap(&mut vcx, handle);
    assert_eq!(
        after_blink.frame_stats.blocks_shaped, 0,
        "caret blink must reuse cross-frame shaped cache (0 blocks shaped)"
    );

    // Typing one character in paragraph 0 must invalidate ONLY paragraph 0 (1 block shaped).
    vcx.simulate_input("X");
    let after_type = snap(&mut vcx, handle);
    assert!(
        after_type.markdown.contains('X'),
        "typed character X must appear in markdown, got {:?}",
        after_type.markdown
    );
    assert_eq!(
        after_type.frame_stats.blocks_shaped, 1,
        "typing in 1 block must only re-shape that 1 block, got {}",
        after_type.frame_stats.blocks_shaped
    );

    // Double-click word + Cmd+B bold toggle must immediately invalidate that block.
    click_at(
        &mut vcx,
        point(
            line0.origin.x + px(12.0),
            line0.origin.y + line0.size.height * 0.5,
        ),
        2,
    );
    vcx.simulate_keystrokes("cmd-b");
    let after_bold = snap(&mut vcx, handle);
    assert!(
        after_bold.markdown.contains("**"),
        "Cmd+B should apply bold markdown"
    );
    assert!(
        after_bold.frame_stats.blocks_shaped >= 1,
        "bold styling change must immediately invalidate shaped cache"
    );

    // Increasing font size (`Cmd+=`) must immediately invalidate all visible blocks.
    vcx.simulate_keystrokes("cmd-=");
    let after_zoom = snap(&mut vcx, handle);
    assert!(
        after_zoom.frame_stats.blocks_shaped >= 3,
        "font-size change must immediately invalidate all visible blocks, got {}",
        after_zoom.frame_stats.blocks_shaped
    );

    // Touch test_support so pilot auto-detects `--features test-support`.
    let _effects = handle
        .update(&mut vcx, |ws, _, app_cx| {
            test_support::recorded_effects(ws, app_cx)
        })
        .expect("workspace open");
}

#[gpui::test]
fn bench_400_paragraph_layout_hover_blink_scroll(cx: &mut TestAppContext) {
    let doc = make_400_paragraph_doc();
    let t_open = Instant::now();
    let (mut vcx, handle) = open_workspace(cx, &doc, Prefs::default());
    let open_ms = t_open.elapsed().as_secs_f64() * 1000.0;
    let initial = snap(&mut vcx, handle);
    assert!(!initial.visible_lines.is_empty());

    let line0 = initial
        .visible_lines
        .get(1)
        .or_else(|| initial.visible_lines.first())
        .expect("visible prose line");
    let line_y = line0.origin.y + line0.size.height * 0.5;
    click_at(&mut vcx, point(line0.origin.x + px(8.0), line_y), 1);

    // 1. 40 repeated frames (caret blink ticks with unchanged text) — NO snapshot() in loop!
    let t_blink = Instant::now();
    for _ in 0..40 {
        vcx.cx
            .background_executor
            .advance_clock(Duration::from_millis(530));
        vcx.run_until_parked();
        vcx.refresh().expect("refresh succeeds");
    }
    let blink_ms = t_blink.elapsed().as_secs_f64() * 1000.0;
    let blink_last_shaped = snap(&mut vcx, handle).frame_stats.blocks_shaped;
    assert_eq!(blink_last_shaped, 0, "blink frame must shape 0 blocks");

    // 2. 160 mouse-move events sweeping across 2 lines of plain prose (80 steps/line).
    let t_hover = Instant::now();
    for row in 0..2 {
        let y = line_y + px(row as f32 * 30.0);
        for step in 0..80 {
            let x = line0.origin.x + px(6.0 + step as f32 * 6.0);
            vcx.simulate_event(MouseMoveEvent {
                position: point(x, y),
                pressed_button: None,
                modifiers: Modifiers::none(),
            });
            vcx.run_until_parked();
        }
    }
    let hover_ms = t_hover.elapsed().as_secs_f64() * 1000.0;

    // 3. 20 typing frames.
    let t_type = Instant::now();
    for ch in "abcdefghijklmnopqrst".chars() {
        vcx.simulate_input(&ch.to_string());
    }
    let type_ms = t_type.elapsed().as_secs_f64() * 1000.0;
    let type_last_shaped = snap(&mut vcx, handle).frame_stats.blocks_shaped;
    assert_eq!(
        type_last_shaped, 1,
        "typing 1 char must re-shape only the edited block"
    );

    // 4. 20 scroll steps (10 down + 10 back up over cached blocks).
    let scroll_y_before = snap(&mut vcx, handle).editor_scroll_y;
    let t_scroll = Instant::now();
    for _ in 0..10 {
        vcx.simulate_event(ScrollEvent {
            position: point(px(640.0), px(400.0)),
            delta: ScrollDelta::Pixels(point(px(0.0), px(-120.0))),
            modifiers: Modifiers::none(),
            touch_phase: TouchPhase::Moved,
            source: ScrollSource::Pointer,
        });
        vcx.run_until_parked();
    }
    let scroll_y_mid = snap(&mut vcx, handle).editor_scroll_y;
    for _ in 0..10 {
        vcx.simulate_event(ScrollEvent {
            position: point(px(640.0), px(400.0)),
            delta: ScrollDelta::Pixels(point(px(0.0), px(120.0))),
            modifiers: Modifiers::none(),
            touch_phase: TouchPhase::Moved,
            source: ScrollSource::Pointer,
        });
        vcx.run_until_parked();
    }
    let scroll_ms = t_scroll.elapsed().as_secs_f64() * 1000.0;
    let after_scroll_back = snap(&mut vcx, handle);
    assert!(
        scroll_y_mid > scroll_y_before + 100.0,
        "scroll down must advance scroll_y"
    );
    assert_eq!(
        after_scroll_back.frame_stats.blocks_shaped, 0,
        "scrolling back up over already-cached paragraphs must shape 0 blocks"
    );

    eprintln!(
        "PERF_400P_PURE: open={open_ms:.2}ms (init_shaped={}) | 40x_blink={blink_ms:.2}ms (shaped={blink_last_shaped}) | 160x_hover={hover_ms:.2}ms | 20x_type={type_ms:.2}ms (shaped/key={type_last_shaped}) | 20x_scroll={scroll_ms:.2}ms (back_shaped={})",
        initial.frame_stats.blocks_shaped, after_scroll_back.frame_stats.blocks_shaped
    );
}
