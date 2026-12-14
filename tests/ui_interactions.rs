//! Headless GPUI interactive E2E tests driven exclusively through real input events
//! (`VisualTestContext`) and verified through the public `thoughtbox` seam (`UiSnapshot`).
//!
//! Test oracle: `ai-artifacts/rewrite/ORIGINAL-BEHAVIOUR.md` (source-cited spec of
//! `/Users/developer/dev/oss/thoughtbox-app`). One test per behavioural rule, named
//! after the rule, covering defects D1–D5, focus/key routing, motion timings, IME,
//! and large-document virtualization. Every test asserts a positive side effect so it
//! cannot pass vacuously if input events are dropped.

use std::time::Duration;

use gpui::{
    Modifiers, MouseButton, MouseDownEvent, MouseUpEvent, Pixels, Point, ScrollDelta, ScrollEvent,
    ScrollSource, TestAppContext, TouchPhase, VisualTestContext, point, px, size,
};
use thoughtbox::app::test_support::{self, OutsideEffect};
use thoughtbox::app::{self, Launch};
use thoughtbox::prefs::{DEFAULT_COMMANDS, Prefs};
use thoughtbox::state::{ActiveOverlay, FocusTarget, LabPhase, RightDrawer};
use thoughtbox::{UiSnapshot, Workspace};

fn open_test_workspace_with_prefs(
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
        .expect("hermetic test workspace window should open");
    let vcx = VisualTestContext::from_window(handle.into(), cx);
    vcx.run_until_parked();
    (vcx, handle)
}

fn open_test_workspace(
    cx: &mut TestAppContext,
    markdown: &str,
) -> (VisualTestContext, gpui::WindowHandle<Workspace>) {
    open_test_workspace_with_prefs(cx, markdown, Prefs::default())
}

fn snap(vcx: &mut VisualTestContext, handle: gpui::WindowHandle<Workspace>) -> UiSnapshot {
    handle
        .update(vcx, |view, window, app_cx| view.snapshot(window, app_cx))
        .expect("workspace window should remain open")
}

fn ime_mark(vcx: &mut VisualTestContext, handle: gpui::WindowHandle<Workspace>, preedit: &str) {
    handle
        .update(vcx, |ws, window, app_cx| {
            test_support::ime_mark(ws, preedit, window, app_cx);
        })
        .expect("workspace window should remain open");
    vcx.run_until_parked();
}

fn ime_commit(vcx: &mut VisualTestContext, handle: gpui::WindowHandle<Workspace>, text: &str) {
    handle
        .update(vcx, |ws, window, app_cx| {
            test_support::ime_commit(ws, text, window, app_cx);
        })
        .expect("workspace window should remain open");
    vcx.run_until_parked();
}

fn recorded_effects(
    vcx: &mut VisualTestContext,
    handle: gpui::WindowHandle<Workspace>,
) -> Vec<OutsideEffect> {
    handle
        .update(vcx, |ws, _window, app_cx| {
            test_support::recorded_effects(ws, app_cx)
        })
        .expect("workspace window should remain open")
}

fn click_at(
    vcx: &mut VisualTestContext,
    pos: Point<Pixels>,
    click_count: usize,
    modifiers: Modifiers,
) {
    vcx.simulate_event(MouseDownEvent {
        position: pos,
        modifiers,
        button: MouseButton::Left,
        click_count,
        first_mouse: false,
    });
    vcx.simulate_event(MouseUpEvent {
        position: pos,
        modifiers,
        button: MouseButton::Left,
        click_count,
    });
    vcx.run_until_parked();
}

fn right_click_at(vcx: &mut VisualTestContext, pos: Point<Pixels>) {
    vcx.simulate_event(MouseDownEvent {
        position: pos,
        modifiers: Modifiers::none(),
        button: MouseButton::Right,
        click_count: 1,
        first_mouse: false,
    });
    vcx.simulate_event(MouseUpEvent {
        position: pos,
        modifiers: Modifiers::none(),
        button: MouseButton::Right,
        click_count: 1,
    });
    vcx.run_until_parked();
}

fn scroll_at(vcx: &mut VisualTestContext, pos: Point<Pixels>, dy: f32) {
    vcx.simulate_event(ScrollEvent {
        position: pos,
        delta: ScrollDelta::Pixels(point(px(0.0), px(dy))),
        modifiers: Modifiers::none(),
        touch_phase: TouchPhase::Moved,
        source: ScrollSource::Pointer,
    });
    vcx.run_until_parked();
}

fn advance_ms(vcx: &mut VisualTestContext, ms: u64) {
    vcx.cx
        .background_executor
        .advance_clock(Duration::from_millis(ms));
    vcx.run_until_parked();
}

fn long_document() -> String {
    (1..=45)
        .map(|i| format!("Paragraph {i}: The quick brown fox jumps over the lazy dog."))
        .collect::<Vec<_>>()
        .join("\n\n")
}

fn n_paragraph_document(paragraphs: usize) -> String {
    // Each paragraph has 50 words (so 1,000 paragraphs = 50,000 words).
    let sentence = "one two three four five six seven eight nine ten \
                    eleven twelve thirteen fourteen fifteen sixteen seventeen eighteen nineteen twenty \
                    twentyone twentytwo twentythree twentyfour twentyfive twentysix twentyseven twentyeight twentynine thirty \
                    thirtyone thirtytwo thirtythree thirtyfour thirtyfive thirtysix thirtyseven thirtyeight thirtynine forty \
                    fortyone fortytwo fortythree fortyfour fortyfive fortysix fortyseven fortyeight fortynine";
    (1..=paragraphs)
        .map(|i| format!("P{i:04} {sentence}"))
        .collect::<Vec<_>>()
        .join("\n\n")
}

fn fifty_thousand_word_document() -> String {
    n_paragraph_document(1000)
}

// ============================================================================
// D1: Overlay scroll isolation (ORIGINAL-BEHAVIOUR.md §4)
// ============================================================================

/// D1: First prove editor wheel-scroll works (non-zero offset), then open Command Palette
/// (`Cmd+P`), wheel in both directions over the palette, and assert editor_scroll_y is
/// unchanged while overlay_scroll_y is present and moves in both directions.
#[gpui::test]
fn d1_overlay_scroll_does_not_scroll_editor(cx: &mut TestAppContext) {
    let (mut vcx, handle) = open_test_workspace(cx, &long_document());

    // Negative control: editor wheel scroll actually moves editor_scroll_y first.
    let initial = snap(&mut vcx, handle);
    scroll_at(&mut vcx, point(px(640.0), px(400.0)), -220.0);
    let scrolled_editor = snap(&mut vcx, handle);
    assert!(
        (scrolled_editor.editor_scroll_y - initial.editor_scroll_y).abs() > 1.0,
        "precondition failed: editor wheel scroll did not move editor_scroll_y ({} -> {})",
        initial.editor_scroll_y,
        scrolled_editor.editor_scroll_y
    );

    // Open Command Palette via Cmd+P (ORIGINAL-BEHAVIOUR.md §1–2).
    vcx.simulate_keystrokes("cmd-p");
    let before = snap(&mut vcx, handle);
    assert!(
        matches!(before.overlay, ActiveOverlay::Palette(_)),
        "expected Command Palette on cmd-p, got {:?}",
        before.overlay
    );
    let y0 = before
        .overlay_scroll_y
        .expect("D1: Palette must expose overlay_scroll_y");

    // Wheel down then up over the centered overlay list.
    let center = point(px(640.0), px(360.0));
    scroll_at(&mut vcx, center, -240.0);
    let after_down = snap(&mut vcx, handle);
    assert!(
        (after_down.editor_scroll_y - before.editor_scroll_y).abs() < 0.01,
        "D1 regression (wheel down): overlay scroll moved editor_scroll_y from {} to {}",
        before.editor_scroll_y,
        after_down.editor_scroll_y
    );
    let y1 = after_down
        .overlay_scroll_y
        .expect("D1: Palette lost overlay_scroll_y after wheel down");
    assert!(
        (y1 - y0).abs() > 0.5,
        "D1 regression: overflowing palette did not scroll on wheel down ({y0} -> {y1})"
    );

    scroll_at(&mut vcx, center, 120.0);
    let after_up = snap(&mut vcx, handle);
    assert!(
        (after_up.editor_scroll_y - before.editor_scroll_y).abs() < 0.01,
        "D1 regression (wheel up): overlay scroll moved editor_scroll_y from {} to {}",
        before.editor_scroll_y,
        after_up.editor_scroll_y
    );
    let y2 = after_up
        .overlay_scroll_y
        .expect("D1: Palette lost overlay_scroll_y after wheel up");
    assert!(
        (y2 - y1).abs() > 0.5,
        "D1 regression: overflowing palette did not scroll back on wheel up ({y1} -> {y2})"
    );
}

// ============================================================================
// D2: Word selection, triple-click (settled), and shift-click (§3)
// ============================================================================

/// D2: Double-click selects the word under the pointer.
#[gpui::test]
fn d2_double_click_selects_word(cx: &mut TestAppContext) {
    let text = "Morning sunlight hits the desk.\n\nSecond paragraph stays below.";
    let (mut vcx, handle) = open_test_workspace(cx, text);

    let initial = snap(&mut vcx, handle);
    let line0 = initial
        .visible_lines
        .first()
        .expect("at least one laid-out line must be visible");

    let word_pos = point(
        line0.origin.x + px(24.0),
        line0.origin.y + line0.size.height * 0.5,
    );
    click_at(&mut vcx, word_pos, 2, Modifiers::none());

    let after_double = snap(&mut vcx, handle);
    let selected_word = &after_double.markdown[after_double.selection.clone()];
    assert_eq!(
        selected_word, "Morning",
        "D2 regression: double-click selected {selected_word:?} (range {:?})",
        after_double.selection
    );
    assert!(
        after_double.block_selection.is_none(),
        "word selection must not paint blockwise frame/rail, got {:?}",
        after_double.block_selection
    );
}

/// D2 settled by live capture `oq2-triple-click-unit` (see `OPEN-QUESTIONS-ANSWERED.md`):
/// triple-clicking inside a wrapped paragraph selects the entire `<p>` paragraph across all
/// visual lines (not just one visual line) AND paints the blockwise frame + left rail.
#[gpui::test]
fn d2_triple_click_selects_unit(cx: &mut TestAppContext) {
    let wrapped_para = "Morning sunlight hits the desk while the coffee cools. This paragraph wraps across multiple visual lines so triple-click proves whole-paragraph selection rather than a single visual line.";
    let text = format!("{wrapped_para}\n\nSecond paragraph stays below.");
    let (mut vcx, handle) = open_test_workspace(cx, &text);
    let initial = snap(&mut vcx, handle);
    let line0 = initial.visible_lines.first().expect("visible line 0");
    let pos = point(
        line0.origin.x + px(24.0),
        line0.origin.y + line0.size.height * 0.5,
    );
    click_at(&mut vcx, pos, 3, Modifiers::none());
    let after_triple = snap(&mut vcx, handle);
    let selected = &after_triple.markdown[after_triple.selection.clone()];
    assert_eq!(
        selected, wrapped_para,
        "D2 regression: triple-click must select the entire wrapped paragraph, got {selected:?} (range {:?})",
        after_triple.selection
    );
    let block_sel = after_triple
        .block_selection
        .expect("D2 regression: triple-click whole-paragraph selection must populate block_selection (frame + rail)");
    assert!(
        block_sel.frame.size.width > px(0.0) && block_sel.frame.size.height > px(0.0),
        "block_selection.frame must have non-zero area, got {:?}",
        block_sel.frame
    );
    assert!(
        block_sel.rail.size.width > px(0.0) && block_sel.rail.size.height > px(0.0),
        "block_selection.rail must have non-zero area, got {:?}",
        block_sel.rail
    );
    assert!(
        block_sel.rail.size.width < block_sel.frame.size.width,
        "block_selection.rail ({:?}) should be a narrow vertical bar relative to frame ({:?})",
        block_sel.rail,
        block_sel.frame
    );
}

/// D2 companion: Shift-click extends the selection from the existing anchor.
#[gpui::test]
fn d2_shift_click_extends_selection(cx: &mut TestAppContext) {
    let text = "Morning sunlight hits the desk.\n\nSecond paragraph stays below.";
    let (mut vcx, handle) = open_test_workspace(cx, text);

    let initial = snap(&mut vcx, handle);
    assert!(
        initial.visible_lines.len() >= 2,
        "expected at least 2 visible lines"
    );
    let line0 = &initial.visible_lines[0];
    let line1 = &initial.visible_lines[1];

    // Anchor strictly mid-line so the resulting range selection is partial-block (not blockwise).
    let start_pos = point(
        line0.origin.x + px(48.0),
        line0.origin.y + line0.size.height * 0.5,
    );
    click_at(&mut vcx, start_pos, 1, Modifiers::none());
    let anchored = snap(&mut vcx, handle);
    assert!(
        anchored.selection.is_empty(),
        "single click should place a collapsed caret"
    );
    assert!(
        anchored.caret > 0,
        "mid-line click should place caret past offset 0, got {}",
        anchored.caret
    );

    let extend_pos = point(
        line1.origin.x + px(80.0),
        line1.origin.y + line1.size.height * 0.5,
    );
    click_at(&mut vcx, extend_pos, 1, Modifiers::shift());
    let extended = snap(&mut vcx, handle);

    assert_eq!(
        extended.selection.start, anchored.caret,
        "shift-click should keep the original caret as anchor"
    );
    assert!(
        extended.selection.end > extended.selection.start,
        "shift-click should extend selection forward, got {:?}",
        extended.selection
    );
    assert!(
        extended.markdown[extended.selection.clone()].contains('\n'),
        "shift-click into line 1 should span across the paragraph break"
    );
    assert!(
        extended.block_selection.is_none(),
        "partial-block shift-click range must not paint blockwise frame/rail, got {:?}",
        extended.block_selection
    );
}

// ============================================================================
// D3: Drag stability & auto-scroll (ORIGINAL-BEHAVIOUR.md §3 & §5)
// ============================================================================

/// D3 + §5: Triple-click block selection activates the 95 ms selection frame/rail tween
/// (`selection_animating == true` right away, `false` after > 95 ms), whereas drag-selecting
/// across text keeps `selection_animating == false` throughout the drag and keeps laid-out
/// line origins stable.
#[gpui::test]
fn d3_drag_selection_keeps_line_origins_stable_and_disables_frame_animation(
    cx: &mut TestAppContext,
) {
    let text = "First line of calm prose.\n\nSecond line stays locked in place.";
    let (mut vcx, handle) = open_test_workspace(cx, text);

    let before = snap(&mut vcx, handle);
    assert!(
        before.visible_lines.len() >= 2,
        "expected at least 2 visible lines, got {}",
        before.visible_lines.len()
    );
    let orig_positions: Vec<Point<Pixels>> =
        before.visible_lines.iter().map(|l| l.origin).collect();

    // Positive non-vacuity control: prove `selection_animating` actually fires on non-drag
    // block selection (95 ms ease-out tween per ORIGINAL-BEHAVIOUR.md §3/§5) and settles.
    let line0_pos = point(
        before.visible_lines[0].origin.x + px(24.0),
        before.visible_lines[0].origin.y + before.visible_lines[0].size.height * 0.5,
    );
    click_at(&mut vcx, line0_pos, 3, Modifiers::none());
    let after_triple = snap(&mut vcx, handle);
    assert!(
        after_triple.block_selection.is_some(),
        "triple-click should produce a blockwise selection before checking selection_animating"
    );
    assert!(
        after_triple.selection_animating,
        "§5 vacuity catch: triple-click block selection must start the 95ms selection_animating tween"
    );
    advance_ms(&mut vcx, 120);
    let after_settle = snap(&mut vcx, handle);
    assert!(
        !after_settle.selection_animating,
        "§5 regression: selection_animating must settle to false after > 95ms"
    );

    // Clear selection, then drag across both paragraphs: `selection_animating` must stay false.
    let start_pos = point(
        before.visible_lines[0].origin.x + px(2.0),
        before.visible_lines[0].origin.y + before.visible_lines[0].size.height * 0.5,
    );
    let mid_pos = point(
        before.visible_lines[0].origin.x + px(140.0),
        before.visible_lines[0].origin.y + before.visible_lines[0].size.height * 0.5,
    );
    let end_pos = point(
        before.visible_lines[1].origin.x + px(260.0),
        before.visible_lines[1].origin.y + before.visible_lines[1].size.height * 0.5,
    );

    vcx.simulate_mouse_down(start_pos, MouseButton::Left, Modifiers::none());
    vcx.simulate_mouse_move(mid_pos, MouseButton::Left, Modifiers::none());
    vcx.run_until_parked();
    let during_mid = snap(&mut vcx, handle);
    assert!(
        !during_mid.selection.is_empty(),
        "mid-drag must already have an active selection"
    );

    vcx.simulate_mouse_move(end_pos, MouseButton::Left, Modifiers::none());
    vcx.run_until_parked();
    let during_end = snap(&mut vcx, handle);
    assert!(
        during_end.selection.len() > during_mid.selection.len(),
        "drag into line 1 must extend selection ({} -> {})",
        during_mid.selection.len(),
        during_end.selection.len()
    );

    assert!(
        !during_mid.selection_animating && !during_end.selection_animating,
        "§5 regression: selection_animating must be off while dragging"
    );

    vcx.simulate_mouse_up(end_pos, MouseButton::Left, Modifiers::none());
    vcx.run_until_parked();
    let after = snap(&mut vcx, handle);
    assert_eq!(
        after.selection, during_end.selection,
        "mouse up should keep the final drag selection"
    );

    for (phase, s) in [
        ("mid-drag", &during_mid),
        ("end-drag", &during_end),
        ("post-drag", &after),
    ] {
        let positions: Vec<Point<Pixels>> = s.visible_lines.iter().map(|l| l.origin).collect();
        assert_eq!(
            positions, orig_positions,
            "D3 regression ({phase}): visible line origins shifted during drag selection"
        );
    }
}

/// D3 companion: Dragging past the bottom edge auto-scrolls the document, increasing
/// editor_scroll_y while preserving line x-origin and shifting surviving lines by -scroll_delta.
#[gpui::test]
fn d3_drag_past_bottom_edge_auto_scrolls_smoothly(cx: &mut TestAppContext) {
    let (mut vcx, handle) = open_test_workspace(cx, &long_document());

    let before = snap(&mut vcx, handle);
    let line0 = before
        .visible_lines
        .first()
        .expect("at least one visible line");
    let orig_x = f32::from(line0.origin.x);
    let start_pos = point(
        line0.origin.x + px(12.0),
        line0.origin.y + line0.size.height * 0.5,
    );
    let bottom_edge = point(line0.origin.x + px(80.0), px(802.0));

    vcx.simulate_mouse_down(start_pos, MouseButton::Left, Modifiers::none());
    vcx.simulate_mouse_move(bottom_edge, MouseButton::Left, Modifiers::none());

    // Advance enough ticks to confirm real auto-scroll while keeping overlapping lines in view.
    for _ in 0..8 {
        advance_ms(&mut vcx, 32);
        if snap(&mut vcx, handle).editor_scroll_y - before.editor_scroll_y > 60.0 {
            break;
        }
    }

    let during = snap(&mut vcx, handle);
    vcx.simulate_mouse_up(bottom_edge, MouseButton::Left, Modifiers::none());
    vcx.run_until_parked();

    let scroll_delta = during.editor_scroll_y - before.editor_scroll_y;
    assert!(
        scroll_delta > 1.0,
        "drag past bottom edge did not auto-scroll editor_scroll_y ({} -> {})",
        before.editor_scroll_y,
        during.editor_scroll_y
    );
    assert!(
        !during.selection.is_empty(),
        "auto-scrolling drag should maintain an active selection"
    );
    assert!(
        !during.visible_lines.is_empty(),
        "auto-scrolling drag must still render visible lines"
    );
    for l in &during.visible_lines {
        assert!(
            (f32::from(l.origin.x) - orig_x).abs() < 0.5,
            "auto-scroll drag introduced horizontal line shift: {} -> {}",
            orig_x,
            f32::from(l.origin.x)
        );
    }

    // Mandatory line-matching check: at least 3 surviving lines from `before` must appear in
    // `during` shifted by `-scroll_delta` (±1.5 px y) with identical x (±0.5 px).
    let mut matched = 0usize;
    for b_line in &before.visible_lines {
        let expected_y = f32::from(b_line.origin.y) - scroll_delta;
        if let Some(d_match) = during
            .visible_lines
            .iter()
            .find(|l| (f32::from(l.origin.y) - expected_y).abs() < 1.5)
        {
            assert!(
                (f32::from(d_match.origin.x) - f32::from(b_line.origin.x)).abs() < 0.5,
                "matched surviving line shifted horizontally: {} -> {}",
                f32::from(b_line.origin.x),
                f32::from(d_match.origin.x)
            );
            matched += 1;
        }
    }
    assert!(
        matched >= 3,
        "D3 vacuity catch: expected >= 3 surviving lines shifted by -scroll_delta ({scroll_delta:.1}px), matched only {matched}"
    );
}

// ============================================================================
// D4: Real focus & key-routing model (ORIGINAL-BEHAVIOUR.md §1–2)
// One test per rule, named after the rule, each with positive non-vacuity checks.
// ============================================================================

/// D4 rule: Palette receives typed query (`"exp"`), filters/navigates commands, swallows
/// editor keys and non-native globals (`Cmd+S`, `Ctrl+Shift+D/C`, `Cmd+K`, `Ctrl+U`),
/// executes the selected command on Enter (`Export` -> `Source`), and toggles closed on `Cmd+P`.
#[gpui::test]
fn palette_swallows_editor_keys_and_globals_except_native(cx: &mut TestAppContext) {
    let (mut vcx, handle) = open_test_workspace(cx, "Morning sunlight hits the desk.");
    let before = snap(&mut vcx, handle);

    vcx.simulate_keystrokes("cmd-p");
    let opened = snap(&mut vcx, handle);
    assert!(matches!(opened.overlay, ActiveOverlay::Palette(_)));
    assert_ne!(
        opened.focus,
        FocusTarget::Editor,
        "opening Palette must move focus out of Editor"
    );

    // Positive non-vacuity check: typed query must actually land in Palette state (not dropped).
    vcx.simulate_input("exp");
    let typed = snap(&mut vcx, handle);
    match &typed.overlay {
        ActiveOverlay::Palette(st) => {
            assert_eq!(
                st.query, "exp",
                "D4 vacuity catch: typed query 'exp' did not reach Palette TextField (got {:?})",
                st.query
            );
        }
        other => panic!("expected Palette after typing query, got {other:?}"),
    }

    // Non-native globals (including Cmd+S) must be swallowed without leaving Palette or mutating editor.
    vcx.simulate_keystrokes("cmd-s cmd-shift-d cmd-shift-c cmd-k cmd-shift-e");
    let while_open = snap(&mut vcx, handle);
    match &while_open.overlay {
        ActiveOverlay::Palette(st) => {
            assert_eq!(st.query, "exp", "global chords mutated Palette query");
        }
        other => panic!("global shortcut escaped Palette and changed overlay to {other:?}"),
    }
    assert!(
        while_open.left_drawer.is_none() && while_open.right_drawer == RightDrawer::None,
        "global drawer shortcut fired while Palette was open (left={:?}, right={:?})",
        while_open.left_drawer,
        while_open.right_drawer
    );
    assert_eq!(
        while_open.markdown, before.markdown,
        "typing inside Palette mutated editor markdown"
    );
    assert_eq!(
        while_open.caret, before.caret,
        "keys inside Palette moved editor caret"
    );

    // Positive check: Enter runs the filtered "Export" command -> opens Source overlay.
    vcx.simulate_keystrokes("enter");
    let after_enter = snap(&mut vcx, handle);
    assert!(
        matches!(after_enter.overlay, ActiveOverlay::Source(_)),
        "Enter on Palette query 'exp' should execute Export (expected Source overlay, got {:?})",
        after_enter.overlay
    );
    vcx.simulate_keystrokes("escape");
    assert_eq!(snap(&mut vcx, handle).overlay, ActiveOverlay::None);

    // Spec §1: Cmd+P toggles Palette closed when already open.
    vcx.simulate_keystrokes("cmd-p");
    assert!(matches!(
        snap(&mut vcx, handle).overlay,
        ActiveOverlay::Palette(_)
    ));
    vcx.simulate_keystrokes("cmd-p");
    assert_eq!(
        snap(&mut vcx, handle).overlay,
        ActiveOverlay::None,
        "Cmd+P while Palette is open must close Palette (ORIGINAL-BEHAVIOUR.md §1)"
    );
}

/// D4 rule: Closing Command Palette restores focus to the editor AND its exact prior selection.
#[gpui::test]
fn palette_close_restores_exact_selection(cx: &mut TestAppContext) {
    let (mut vcx, handle) = open_test_workspace(cx, "Morning sunlight hits the desk.");
    let initial = snap(&mut vcx, handle);
    let line0 = initial.visible_lines.first().expect("visible line 0");
    click_at(
        &mut vcx,
        point(
            line0.origin.x + px(24.0),
            line0.origin.y + line0.size.height * 0.5,
        ),
        2,
        Modifiers::none(),
    );
    let before = snap(&mut vcx, handle);
    assert!(
        !before.selection.is_empty(),
        "precondition failed: expected non-empty selection before opening palette"
    );

    vcx.simulate_keystrokes("cmd-p");
    vcx.simulate_input("a");
    match snap(&mut vcx, handle).overlay {
        ActiveOverlay::Palette(st) => {
            assert_eq!(
                st.query, "a",
                "Palette must receive input before close-restore check"
            );
        }
        other => panic!("expected Palette overlay, got {other:?}"),
    }

    vcx.simulate_keystrokes("escape");
    let closed = snap(&mut vcx, handle);
    assert_eq!(closed.overlay, ActiveOverlay::None);
    assert_eq!(closed.focus, FocusTarget::Editor);
    assert_eq!(
        closed.selection, before.selection,
        "closing Palette lost exact editor selection ({:?} != {:?})",
        closed.selection, before.selection
    );
}

/// Opening Overflow (`Cmd+Shift+D`) immediately focuses `OverflowField` so typing and
/// keyboard navigation work right away, while clicking the editor canvas returns focus to
/// Editor without closing Overflow.
#[gpui::test]
fn overflow_open_immediately_focuses_overflow_and_editor_click_returns_focus(
    cx: &mut TestAppContext,
) {
    let (mut vcx, handle) = open_test_workspace(cx, "Keep typing here.");
    let initial = snap(&mut vcx, handle);
    let line0 = *initial.visible_lines.first().expect("visible line 0");
    let editor_click = point(
        line0.origin.x + px(4.0),
        line0.origin.y + line0.size.height * 0.5,
    );
    click_at(&mut vcx, editor_click, 1, Modifiers::none());

    vcx.simulate_keystrokes("cmd-shift-d");
    let opened = snap(&mut vcx, handle);
    assert_eq!(opened.right_drawer, RightDrawer::Overflow);
    assert_eq!(
        opened.focus,
        FocusTarget::OverflowField,
        "opening Overflow must immediately focus OverflowField"
    );

    vcx.simulate_input("Spare ");
    assert!(
        snap(&mut vcx, handle)
            .sidebar_input_text
            .as_deref()
            .unwrap_or("")
            .contains("Spare "),
        "typing immediately after opening Overflow must insert into Overflow"
    );

    // Clicking back in the editor returns focus to Editor while keeping Overflow open.
    click_at(&mut vcx, editor_click, 1, Modifiers::none());
    let back_in_editor = snap(&mut vcx, handle);
    assert_eq!(back_in_editor.right_drawer, RightDrawer::Overflow);
    assert_eq!(back_in_editor.focus, FocusTarget::Editor);
    vcx.simulate_input("Now ");
    assert!(
        snap(&mut vcx, handle).markdown.contains("Now "),
        "typing after clicking the editor while Overflow is open must insert into the editor"
    );
}

/// D4 rule: Opening Review (`Ctrl+Shift+C`) does NOT move focus away from the editor.
#[gpui::test]
fn review_open_does_not_move_focus(cx: &mut TestAppContext) {
    let (mut vcx, handle) = open_test_workspace(cx, "Review drawer stays non-modal.");
    let initial = snap(&mut vcx, handle);
    let line0 = initial.visible_lines.first().expect("visible line 0");
    click_at(
        &mut vcx,
        point(
            line0.origin.x + px(4.0),
            line0.origin.y + line0.size.height * 0.5,
        ),
        1,
        Modifiers::none(),
    );

    vcx.simulate_keystrokes("cmd-shift-c");
    let opened = snap(&mut vcx, handle);
    assert_eq!(opened.right_drawer, RightDrawer::Review);
    assert_eq!(
        opened.focus,
        FocusTarget::Editor,
        "opening Review must not move focus away from Editor"
    );

    vcx.simulate_input("Edit ");
    assert!(
        snap(&mut vcx, handle).markdown.contains("Edit "),
        "typing while Review is open must still insert into the editor"
    );
}

/// D4 rule: Clicking into an open sidebar field moves focus OUT of `FocusTarget::Editor`
/// (catches frozen smoke-mode `editor_focused = true`), typed text lands in Overflow
/// (`sidebar_input_text`), and the editor body / selection / caret stay untouched.
/// (Overflow content round-trips through saved Markdown in the original, so we check the
/// visible editor body, selection, and caret rather than raw full-file markdown equality.)
#[gpui::test]
fn clicking_overflow_sidebar_moves_focus_out_of_editor(cx: &mut TestAppContext) {
    let body = "Editor text stays untouched.";
    let (mut vcx, handle) = open_test_workspace(cx, body);

    let initial = snap(&mut vcx, handle);
    let line0 = *initial.visible_lines.first().expect("visible line 0");

    vcx.simulate_keystrokes("cmd-shift-d");
    assert_eq!(snap(&mut vcx, handle).right_drawer, RightDrawer::Overflow);
    assert_eq!(
        snap(&mut vcx, handle).focus,
        FocusTarget::OverflowField,
        "opening Overflow must immediately focus OverflowField"
    );

    // Click back into the editor canvas so focus is in Editor while Overflow stays open.
    click_at(
        &mut vcx,
        point(
            line0.origin.x + px(4.0),
            line0.origin.y + line0.size.height * 0.5,
        ),
        1,
        Modifiers::none(),
    );
    assert_eq!(
        snap(&mut vcx, handle).focus,
        FocusTarget::Editor,
        "clicking center editor must move focus back to Editor before clicking Overflow"
    );

    // Click inside the right-hand Overflow drawer body (1280px window; drawer sits at right edge).
    click_at(&mut vcx, point(px(1140.0), px(300.0)), 1, Modifiers::none());
    let focused_sidebar = snap(&mut vcx, handle);
    assert_ne!(
        focused_sidebar.focus,
        FocusTarget::Editor,
        "clicking into Overflow drawer field must move focus away from Editor"
    );

    vcx.simulate_input("stashed");
    let after_type = snap(&mut vcx, handle);
    assert!(
        after_type
            .sidebar_input_text
            .as_deref()
            .unwrap_or("")
            .contains("stashed"),
        "typing after clicking Overflow drawer must land in sidebar_input_text, got {:?}",
        after_type.sidebar_input_text
    );
    assert_eq!(
        after_type.markdown.lines().next(),
        Some(body),
        "typing in Overflow drawer must not mutate the editor body paragraph"
    );
    assert_eq!(
        after_type.selection, focused_sidebar.selection,
        "typing in Overflow drawer must not change editor selection"
    );
    assert_eq!(
        after_type.caret, focused_sidebar.caret,
        "typing in Overflow drawer must not move editor caret"
    );
}

/// D4 rule: Overflow and Review occupy the right drawer and are mutually exclusive.
#[gpui::test]
fn overflow_and_review_are_mutually_exclusive(cx: &mut TestAppContext) {
    let (mut vcx, handle) = open_test_workspace(cx, "Right drawer mutual exclusion.");

    vcx.simulate_keystrokes("cmd-shift-d");
    assert_eq!(snap(&mut vcx, handle).right_drawer, RightDrawer::Overflow);

    vcx.simulate_keystrokes("cmd-shift-c");
    assert_eq!(
        snap(&mut vcx, handle).right_drawer,
        RightDrawer::Review,
        "opening Review must close Overflow"
    );

    vcx.simulate_keystrokes("cmd-shift-d");
    assert_eq!(
        snap(&mut vcx, handle).right_drawer,
        RightDrawer::Overflow,
        "opening Overflow must close Review"
    );
}

/// D4 rule: Only one overlay is open at a time; opening a second replaces the first.
#[gpui::test]
fn only_one_overlay_open_at_a_time(cx: &mut TestAppContext) {
    let (mut vcx, handle) = open_test_workspace(cx, "Single overlay invariant.");

    vcx.simulate_keystrokes("cmd-shift-e");
    assert!(
        matches!(snap(&mut vcx, handle).overlay, ActiveOverlay::Source(_)),
        "expected Source overlay on cmd-shift-e"
    );

    vcx.simulate_keystrokes("cmd-p");
    assert!(
        matches!(snap(&mut vcx, handle).overlay, ActiveOverlay::Palette(_)),
        "expected Palette to replace Source overlay"
    );

    vcx.simulate_keystrokes("escape");
    assert_eq!(
        snap(&mut vcx, handle).overlay,
        ActiveOverlay::None,
        "previous overlay remained stacked underneath Palette"
    );
}

/// D4 rule: Alternatives panel (`Ctrl+Shift+A`) focuses a row, Up/Down move without wrapping,
/// never move the editor caret, and Esc closes and returns focus to the editor.
#[gpui::test]
fn alternatives_up_down_do_not_wrap(cx: &mut TestAppContext) {
    let text = "Morning sunlight hits the desk.\n\nSecond paragraph stays below.";
    let (mut vcx, handle) = open_test_workspace(cx, text);
    let initial = snap(&mut vcx, handle);
    let line0 = initial.visible_lines.first().expect("visible line 0");
    click_at(
        &mut vcx,
        point(
            line0.origin.x + px(24.0),
            line0.origin.y + line0.size.height * 0.5,
        ),
        1,
        Modifiers::none(),
    );
    let before = snap(&mut vcx, handle);

    vcx.simulate_keystrokes("cmd-shift-a");
    let opened = snap(&mut vcx, handle);
    assert!(opened.left_drawer.is_some());
    assert!(
        matches!(opened.focus, FocusTarget::AlternativesRow(_)),
        "opening Alternatives must focus a row, got {:?}",
        opened.focus
    );

    vcx.simulate_keystrokes("up up");
    assert_eq!(
        snap(&mut vcx, handle).focus,
        FocusTarget::AlternativesRow(0),
        "Up in Alternatives panel must clamp at row 0 without wrapping"
    );

    vcx.simulate_keystrokes("down down down");
    let at_bottom = snap(&mut vcx, handle);
    let FocusTarget::AlternativesRow(bottom_idx) = at_bottom.focus else {
        panic!(
            "Down moved focus out of Alternatives rows: {:?}",
            at_bottom.focus
        );
    };
    assert!(
        bottom_idx >= 1,
        "expected at least 2 rows (active + draft), got {bottom_idx}"
    );
    vcx.simulate_keystrokes("down");
    assert_eq!(
        snap(&mut vcx, handle).focus,
        FocusTarget::AlternativesRow(bottom_idx),
        "Down at bottom of Alternatives panel must clamp without wrapping"
    );
    assert_eq!(
        at_bottom.caret, before.caret,
        "Up/Down in Alternatives panel moved editor caret"
    );

    vcx.simulate_keystrokes("escape");
    let closed = snap(&mut vcx, handle);
    assert!(closed.left_drawer.is_none());
    assert_eq!(closed.focus, FocusTarget::Editor);
}

/// D4 / settled `oq5-alternatives-focus-and-exit` (`OPEN-QUESTIONS-ANSWERED.md §5`):
/// 1. Typing immediately after opening Alternatives lands in the draft row (`sidebar_input_text`).
/// 2. `Return` commits and adds/focuses a new empty draft row (`Up` returns to the typed row).
/// 3. Clicking another word in the editor retargets the panel without closing it.
/// 4. `Esc` closes the panel and returns focus + live caret to the editor.
#[gpui::test]
fn alternatives_oq5_typing_return_retarget_and_esc_exit(cx: &mut TestAppContext) {
    let text = "Morning waits.\n\nCoffee cools.";
    let (mut vcx, handle) = open_test_workspace(cx, text);
    let initial = snap(&mut vcx, handle);
    let first_line = *initial
        .visible_lines
        .first()
        .expect("visible line 0 ('Morning waits.')");
    let last_line = *initial
        .visible_lines
        .last()
        .expect("last visible line ('Coffee cools.')");
    assert!(
        last_line.origin.y > first_line.origin.y,
        "expected 'Coffee cools.' on a distinct line below 'Morning waits.'"
    );

    // Click inside "Morning" and open Alternatives.
    click_at(
        &mut vcx,
        point(
            first_line.origin.x + px(16.0),
            first_line.origin.y + first_line.size.height * 0.5,
        ),
        1,
        Modifiers::none(),
    );
    vcx.simulate_keystrokes("cmd-shift-a");
    let opened = snap(&mut vcx, handle);
    let opened_vid = opened
        .left_drawer
        .as_ref()
        .expect("expected Alternatives left_drawer on open")
        .vid
        .clone();
    let FocusTarget::AlternativesRow(opened_row) = opened.focus else {
        panic!(
            "opening Alternatives must focus a row immediately, got {:?}",
            opened.focus
        );
    };

    // 1. Typing on open lands directly in the draft row.
    vcx.simulate_input("Dawn");
    let typed = snap(&mut vcx, handle);
    assert_eq!(
        typed.sidebar_input_text.as_deref(),
        Some("Dawn"),
        "typing immediately after opening Alternatives must land in sidebar_input_text, got {:?}",
        typed.sidebar_input_text
    );

    // 2. Return commits and adds/focuses a new empty draft row; Up returns to "Dawn".
    vcx.simulate_keystrokes("enter");
    let after_enter = snap(&mut vcx, handle);
    let FocusTarget::AlternativesRow(new_draft_row) = after_enter.focus else {
        panic!(
            "Return in Alternatives row must focus the new empty draft row, got {:?}",
            after_enter.focus
        );
    };
    assert!(
        new_draft_row > opened_row,
        "Return should append and focus a new draft row below row {opened_row}, got {new_draft_row}"
    );
    assert_eq!(
        after_enter.sidebar_input_text.as_deref(),
        Some(""),
        "new draft row focused after Return must be empty, got {:?}",
        after_enter.sidebar_input_text
    );

    vcx.simulate_keystrokes("up");
    let after_up = snap(&mut vcx, handle);
    assert_eq!(
        after_up.focus,
        FocusTarget::AlternativesRow(opened_row),
        "Up from new draft row should return to the typed row"
    );
    assert_eq!(
        after_up.sidebar_input_text.as_deref(),
        Some("Dawn"),
        "navigating Up back to the committed row should expose 'Dawn', got {:?}",
        after_up.sidebar_input_text
    );

    // 3. Clicking another word ("Coffee") in the editor closes Alternatives immediately and
    //    naturally places the caret + focus on "Coffee" (never swallowing the click).
    click_at(
        &mut vcx,
        point(
            last_line.origin.x + px(16.0),
            last_line.origin.y + last_line.size.height * 0.5,
        ),
        1,
        Modifiers::none(),
    );
    let after_outside_click = snap(&mut vcx, handle);
    assert!(
        after_outside_click.left_drawer.is_none(),
        "clicking outside Alternatives on the editor canvas must close Alternatives immediately (got {:?})",
        after_outside_click.left_drawer
    );
    assert_eq!(
        after_outside_click.focus,
        FocusTarget::Editor,
        "clicking editor canvas outside Alternatives must focus Editor"
    );
    assert!(
        after_outside_click.caret >= "Morning waits.".len(),
        "caret should land on the clicked 'Coffee' paragraph, got offset {}",
        after_outside_click.caret
    );

    // 4. Re-opening Alternatives on "Coffee" creates a fresh group and Esc closes it cleanly.
    vcx.simulate_keystrokes("cmd-shift-a");
    let reopened = snap(&mut vcx, handle);
    match &reopened.left_drawer {
        Some(st) => assert_ne!(st.vid, opened_vid),
        other => panic!("expected Alternatives open on Coffee, got {other:?}"),
    }
    vcx.simulate_keystrokes("escape");
    let closed = snap(&mut vcx, handle);
    assert!(closed.left_drawer.is_none());
    assert_eq!(
        closed.focus,
        FocusTarget::Editor,
        "Esc from Alternatives must return focus to Editor"
    );
    assert!(
        closed.caret >= "Morning waits.".len(),
        "caret should remain on the 'Coffee' paragraph after Esc, got offset {}",
        closed.caret
    );

    vcx.simulate_input("!");
    let after_edit = snap(&mut vcx, handle);
    assert!(
        after_edit.markdown.contains('!'),
        "editor must receive typing immediately after Esc closes Alternatives"
    );
}

/// D4 / Opus re-review problem 2, updated for live editing: a new bullet becomes a real
/// alternative as soon as it is typed into (no Enter needed). Typing "one", Return, "two",
/// Up (to "one"), Return must not duplicate "one" or re-add "two"; it opens one empty bullet.
#[gpui::test]
fn alternatives_live_draft_up_return_adds_no_duplicate(cx: &mut TestAppContext) {
    let text = "Morning waits.\n\nSecond paragraph.";
    let (mut vcx, handle) = open_test_workspace(cx, text);
    let initial = snap(&mut vcx, handle);
    let line0 = initial.visible_lines.first().expect("visible line 0");

    click_at(
        &mut vcx,
        point(
            line0.origin.x + px(16.0),
            line0.origin.y + line0.size.height * 0.5,
        ),
        1,
        Modifiers::none(),
    );
    vcx.simulate_keystrokes("cmd-shift-a");
    assert!(snap(&mut vcx, handle).left_drawer.is_some());

    // Commit first variant "one" -> variants = ["Morning", "one"], focus on empty draft row 2.
    vcx.simulate_input("one");
    assert_eq!(
        snap(&mut vcx, handle).sidebar_input_text.as_deref(),
        Some("one")
    );
    vcx.simulate_keystrokes("enter");
    assert_eq!(
        snap(&mut vcx, handle).focus,
        FocusTarget::AlternativesRow(2),
        "Return after 'one' should focus empty draft row 2"
    );
    assert_eq!(
        snap(&mut vcx, handle).sidebar_input_text.as_deref(),
        Some("")
    );

    // Type "two" in the draft row, then press Up to move to existing row 1 ("one"), then Return.
    vcx.simulate_input("two");
    assert_eq!(
        snap(&mut vcx, handle).sidebar_input_text.as_deref(),
        Some("two")
    );
    vcx.simulate_keystrokes("up");
    let at_one = snap(&mut vcx, handle);
    assert_eq!(at_one.focus, FocusTarget::AlternativesRow(1));
    assert_eq!(
        at_one.sidebar_input_text.as_deref(),
        Some("one"),
        "Up from draft row should display row 1 ('one'), got {:?}",
        at_one.sidebar_input_text
    );

    // "two" is already live. Return on row 1 opens one fresh empty bullet after the
    // existing ones, without duplicating "one" or adding "two" twice.
    vcx.simulate_keystrokes("enter");
    let after_return = snap(&mut vcx, handle);
    assert_eq!(
        after_return.focus,
        FocusTarget::AlternativesRow(3),
        "Return should focus a new empty bullet after Morning/one/two (focus={:?})",
        after_return.focus
    );
    assert_eq!(after_return.sidebar_input_text.as_deref(), Some(""));
    let texts: Vec<_> = after_return
        .sidebar_rows
        .iter()
        .map(|r| r.text.as_str())
        .collect();
    assert_eq!(
        texts,
        ["Morning", "one", "two", ""],
        "no duplicate / stale rows"
    );
    assert_eq!(
        after_return.sidebar_rows.len(),
        4,
        "3 alternatives + the fresh bullet"
    );

    // Walk back up: "two" (row 2) -> "one" (row 1) -> "Morning" (row 0).
    vcx.simulate_keystrokes("up");
    let walk2 = snap(&mut vcx, handle);
    assert_eq!(walk2.focus, FocusTarget::AlternativesRow(2));
    assert_eq!(walk2.sidebar_input_text.as_deref(), Some("two"));

    vcx.simulate_keystrokes("up");
    let walk1 = snap(&mut vcx, handle);
    assert_eq!(walk1.focus, FocusTarget::AlternativesRow(1));
    assert_eq!(walk1.sidebar_input_text.as_deref(), Some("one"));

    vcx.simulate_keystrokes("up");
    let walk0 = snap(&mut vcx, handle);
    assert_eq!(walk0.focus, FocusTarget::AlternativesRow(0));
    assert_eq!(walk0.sidebar_input_text.as_deref(), Some("Morning"));
    // Leaving the empty bullet drops it: 3 alternatives = 3 bullets.
    assert_eq!(walk0.sidebar_rows.len(), 3);
}

/// D4 rule: With Vim mode enabled, keys typed into a focused sidebar field (`AlternativesRow`)
/// run in `global` mode, bypass Vim Normal-mode editor commands (`d d`, `x`, `j`, `k`), and
/// land directly in the row (`sidebar_input_text`). Pressing `Enter` in an Alternatives row
/// creates or focuses the empty draft row (`ORIGINAL-BEHAVIOUR.md §2`).
#[gpui::test]
fn sidebar_field_keys_bypass_vim(cx: &mut TestAppContext) {
    let prefs = Prefs {
        vim_mode: true,
        ..Prefs::default()
    };
    let text = "Morning sunlight hits the desk.\n\nSecond paragraph stays below.";
    let (mut vcx, handle) = open_test_workspace_with_prefs(cx, text, prefs);

    let initial = snap(&mut vcx, handle);
    let line0 = initial.visible_lines.first().expect("visible line 0");
    click_at(
        &mut vcx,
        point(
            line0.origin.x + px(4.0),
            line0.origin.y + line0.size.height * 0.5,
        ),
        1,
        Modifiers::none(),
    );

    // Positive precondition: prove Vim Normal mode is genuinely active in the editor (`x` deletes 1 char).
    vcx.simulate_keystrokes("x");
    let after_vim_x = snap(&mut vcx, handle);
    assert_eq!(
        after_vim_x.markdown.len() + 1,
        initial.markdown.len(),
        "precondition failed: Vim Normal mode 'x' did not delete a character in the editor"
    );
    vcx.simulate_keystrokes("u");
    let restored = snap(&mut vcx, handle);
    assert_eq!(restored.markdown, initial.markdown);

    // Open Alternatives panel on "Morning" (focuses the draft row TextField).
    vcx.simulate_keystrokes("cmd-shift-a");
    let opened = snap(&mut vcx, handle);
    assert!(opened.left_drawer.is_some());
    assert!(matches!(opened.focus, FocusTarget::AlternativesRow(_)));

    // Type Vim destructive Normal-mode letters into the sidebar row; they must land in
    // `sidebar_input_text` rather than executing Vim commands in the editor.
    vcx.simulate_input("ddxjk");
    let during = snap(&mut vcx, handle);
    assert_eq!(
        during.sidebar_input_text.as_deref(),
        Some("ddxjk"),
        "D4 vacuity catch: typed 'ddxjk' did not land in Alternatives sidebar_input_text (got {:?})",
        during.sidebar_input_text
    );
    assert!(
        during.markdown.contains("Second paragraph stays below."),
        "D4 regression: Vim Normal-mode keys typed in sidebar row mutated the editor"
    );
    assert_eq!(
        during.caret, restored.caret,
        "Vim keys typed in sidebar row moved editor caret"
    );
    assert!(
        matches!(during.focus, FocusTarget::AlternativesRow(_)),
        "focus should stay in AlternativesRow while typing"
    );

    // Spec §2 (`web/src/features/panel.ts:456-466`): Enter creates or focuses the empty draft row.
    vcx.simulate_keystrokes("enter");
    let after_enter = snap(&mut vcx, handle);
    assert!(
        matches!(after_enter.focus, FocusTarget::AlternativesRow(_)),
        "Enter in Alternatives row should keep focus in an AlternativesRow, got {:?}",
        after_enter.focus
    );
    assert_eq!(
        after_enter.sidebar_input_text.as_deref(),
        Some(""),
        "Enter in Alternatives row should create/focus an empty draft row, got {:?}",
        after_enter.sidebar_input_text
    );
    assert!(
        after_enter
            .markdown
            .contains("Second paragraph stays below."),
        "Enter in sidebar row must not touch unrelated paragraphs"
    );
}

// ============================================================================
// D5: Motion & animation timings (ORIGINAL-BEHAVIOUR.md §5)
// ============================================================================

/// D5 rule: Drawers animate in over 220 ms and out over 160 ms.
#[gpui::test]
fn d5_drawer_animates_220ms_in_and_160ms_out(cx: &mut TestAppContext) {
    let (mut vcx, handle) = open_test_workspace(cx, "Drawer motion timing.");

    // Open Overflow drawer (220 ms in).
    vcx.simulate_keystrokes("cmd-shift-d");
    assert!(
        snap(&mut vcx, handle).animating,
        "D5 regression: drawer open should start animating immediately"
    );
    advance_ms(&mut vcx, 110);
    assert!(
        snap(&mut vcx, handle).animating,
        "D5 regression: drawer open animation finished too early (at 110 ms < 220 ms)"
    );
    advance_ms(&mut vcx, 150);
    assert!(
        !snap(&mut vcx, handle).animating,
        "D5 regression: drawer open animation still running past 260 ms (> 220 ms)"
    );

    // Close Overflow drawer (160 ms out).
    vcx.simulate_keystrokes("cmd-shift-d");
    assert!(
        snap(&mut vcx, handle).animating,
        "D5 regression: drawer close should start animating immediately"
    );
    advance_ms(&mut vcx, 80);
    assert!(
        snap(&mut vcx, handle).animating,
        "D5 regression: drawer close animation finished too early (at 80 ms < 160 ms)"
    );
    advance_ms(&mut vcx, 120);
    assert!(
        !snap(&mut vcx, handle).animating,
        "D5 regression: drawer close animation still running past 200 ms (> 160 ms)"
    );
}

/// D5 rule: Command Palette opens over 150 ms and closes instantly (animating == false next frame).
#[gpui::test]
fn d5_palette_opens_over_150ms_and_closes_instantly(cx: &mut TestAppContext) {
    let (mut vcx, handle) = open_test_workspace(cx, "Palette motion timing.");

    vcx.simulate_keystrokes("cmd-p");
    assert!(
        snap(&mut vcx, handle).animating,
        "D5 regression: Palette open should animate over 150 ms"
    );
    advance_ms(&mut vcx, 75);
    assert!(
        snap(&mut vcx, handle).animating,
        "D5 regression: Palette open animation finished too early (at 75 ms < 150 ms)"
    );
    advance_ms(&mut vcx, 110);
    assert!(
        !snap(&mut vcx, handle).animating,
        "D5 regression: Palette open animation still running past 185 ms (> 150 ms)"
    );

    // Close Palette with Esc — must be instant on the next frame (§5).
    vcx.simulate_keystrokes("escape");
    advance_ms(&mut vcx, 16);
    let closed = snap(&mut vcx, handle);
    assert_eq!(closed.overlay, ActiveOverlay::None);
    assert!(
        !closed.animating,
        "D5 regression: Palette close must be instant (animating == false)"
    );
}

/// Caret blink settled by live capture `oq1-caret-blink` (`OPEN-QUESTIONS-ANSWERED.md §1`):
/// ~1,000 ms period (~600 ms ON, ~400 ms OFF) when `prefs.blink_caret == true`. Catches frozen
/// smoke-mode `caret_alpha = 1.0` and dead/one-shot blink timers under the GPUI test clock.
#[gpui::test]
fn caret_blinks_over_test_clock(cx: &mut TestAppContext) {
    let prefs = Prefs {
        blink_caret: true,
        ..Default::default()
    };
    let (mut vcx, handle) = open_test_workspace_with_prefs(cx, "Caret blink check.", prefs);
    let initial = snap(&mut vcx, handle);
    let line0 = initial.visible_lines.first().expect("visible line 0");
    click_at(
        &mut vcx,
        point(
            line0.origin.x + px(4.0),
            line0.origin.y + line0.size.height * 0.5,
        ),
        1,
        Modifiers::none(),
    );

    let at_0ms = snap(&mut vcx, handle);
    assert!(
        at_0ms.caret_alpha > 0.5,
        "caret should be visible immediately after focus click (caret_alpha={})",
        at_0ms.caret_alpha
    );

    advance_ms(&mut vcx, 250);
    let at_250ms = snap(&mut vcx, handle);
    assert!(
        at_250ms.caret_alpha > 0.5,
        "caret should remain ON at 250ms inside ~600ms ON window (caret_alpha={})",
        at_250ms.caret_alpha
    );

    advance_ms(&mut vcx, 450);
    let at_700ms = snap(&mut vcx, handle);
    assert!(
        at_700ms.caret_alpha < 0.5,
        "caret should blink OFF at 700ms inside ~600..1000ms OFF window (caret_alpha={})",
        at_700ms.caret_alpha
    );

    advance_ms(&mut vcx, 450);
    let at_1150ms = snap(&mut vcx, handle);
    assert!(
        at_1150ms.caret_alpha > 0.5,
        "caret should blink back ON at 1150ms in second ~1000ms cycle (caret_alpha={})",
        at_1150ms.caret_alpha
    );
}

/// Default `prefs.blink_caret == false` keeps the cursor steady at `1.0` with no blink wake timer.
#[gpui::test]
fn caret_stays_steady_without_blink_timer_by_default(cx: &mut TestAppContext) {
    let (mut vcx, handle) = open_test_workspace(cx, "Steady caret check.");
    let initial = snap(&mut vcx, handle);
    let line0 = initial.visible_lines.first().expect("visible line 0");
    click_at(
        &mut vcx,
        point(
            line0.origin.x + px(4.0),
            line0.origin.y + line0.size.height * 0.5,
        ),
        1,
        Modifiers::none(),
    );

    for step_ms in [0u64, 250, 450, 450] {
        if step_ms > 0 {
            advance_ms(&mut vcx, step_ms);
        }
        let s = snap(&mut vcx, handle);
        assert_eq!(
            s.caret_alpha, 1.0,
            "default non-blinking caret must remain steady at 1.0"
        );
        let has_timer = handle
            .update(&mut vcx, |ws, _, cx| {
                thoughtbox::app::test_support::editor_has_blink_timer(ws, cx)
            })
            .unwrap();
        assert!(
            !has_timer,
            "default non-blinking caret must not schedule idle blink wake timers"
        );
    }
}

// ============================================================================
// Core editing, IME composition (behind `test-support` feature), undo, scroll & perf
// ============================================================================

/// IME composition (Opus re-review problem 1):
/// 1. Typing "ab" then immediately composing "nihon" -> committing "日本" replaces the preedit
///    cleanly with collapsed selection, and ONE `cmd-z` removes ONLY "日本" while keeping "ab".
/// 2. Typing "ab" then immediately composing "nihon" -> cancelling via empty commit restores
///    "ab" intact (rollback must not coalesce with and erase earlier typing).
#[gpui::test]
fn ime_composition_marks_then_commits_and_updates_selection(cx: &mut TestAppContext) {
    // Case A: type "ab", immediately compose "nihon", commit "日本", single Cmd+Z removes only "日本".
    let (mut vcx, handle) = open_test_workspace(cx, "Hello world");
    let initial = snap(&mut vcx, handle);
    let line0 = initial.visible_lines.first().expect("visible line 0");
    click_at(
        &mut vcx,
        point(
            line0.origin.x + px(4.0),
            line0.origin.y + line0.size.height * 0.5,
        ),
        1,
        Modifiers::none(),
    );

    vcx.simulate_input("ab");
    let after_ab = snap(&mut vcx, handle);
    assert!(
        after_ab.markdown.starts_with("abHello world"),
        "precondition: typing 'ab' should insert before 'Hello world', got {:?}",
        after_ab.markdown
    );

    // Start IME immediately (< 700ms coalesce window) so any shared undo step is exposed.
    ime_mark(&mut vcx, handle, "nihon");
    let marked = snap(&mut vcx, handle);
    assert!(
        marked.markdown.contains("abnihon"),
        "IME preedit should appear right after 'ab', got {:?}",
        marked.markdown
    );

    ime_commit(&mut vcx, handle, "日本");
    let committed = snap(&mut vcx, handle);
    assert!(
        committed.markdown.starts_with("ab日本Hello world"),
        "IME commit should replace 'nihon' with '日本' after 'ab', got {:?}",
        committed.markdown
    );
    assert!(
        !committed.markdown.contains("nihon"),
        "IME commit must replace marked preedit instead of duplicating it: {:?}",
        committed.markdown
    );
    assert!(
        committed.selection.is_empty(),
        "selection should be collapsed after IME commit, got {:?}",
        committed.selection
    );
    assert!(
        committed.caret >= "ab日本".len(),
        "caret should advance past 'ab' + committed UTF-8 bytes, got {}",
        committed.caret
    );

    // One Cmd+Z must undo ONLY the committed IME composition ("日本") and leave "ab" intact.
    vcx.simulate_keystrokes("cmd-z");
    let after_undo = snap(&mut vcx, handle);
    assert_eq!(
        after_undo.markdown, after_ab.markdown,
        "IME undo bug: single Cmd+Z must remove only '日本' and keep 'ab' intact (got {:?})",
        after_undo.markdown
    );

    // Case B: type "cd", immediately compose "nihon", cancel with empty commit -> "cd" stays intact.
    vcx.simulate_input("cd");
    let after_cd = snap(&mut vcx, handle);
    assert!(
        after_cd.markdown.contains("cd"),
        "precondition: typing 'cd' should insert into document, got {:?}",
        after_cd.markdown
    );
    ime_mark(&mut vcx, handle, "nihon");
    assert!(
        snap(&mut vcx, handle).markdown.contains("nihon"),
        "IME preedit should appear before cancel"
    );
    ime_commit(&mut vcx, handle, "");
    let after_cancel = snap(&mut vcx, handle);
    assert_eq!(
        after_cancel.markdown, after_cd.markdown,
        "IME cancel bug: cancelling preedit must remove only 'nihon' and preserve earlier typing (got {:?})",
        after_cancel.markdown
    );
}

/// Core editing E2E: typing, undo, and scrolling the editor canvas directly.
#[gpui::test]
fn editor_typing_undo_and_wheel_scroll_work_end_to_end(cx: &mut TestAppContext) {
    let (mut vcx, handle) = open_test_workspace(cx, &long_document());
    let initial = snap(&mut vcx, handle);

    let line0 = initial.visible_lines.first().expect("visible line 0");
    click_at(
        &mut vcx,
        point(
            line0.origin.x + px(4.0),
            line0.origin.y + line0.size.height * 0.5,
        ),
        1,
        Modifiers::none(),
    );
    vcx.simulate_input("Hello ");
    let after_type = snap(&mut vcx, handle);
    assert!(
        after_type.markdown.contains("Hello "),
        "typing should insert text into document"
    );

    vcx.simulate_keystrokes("cmd-z");
    let after_undo = snap(&mut vcx, handle);
    assert_eq!(
        after_undo.markdown, initial.markdown,
        "cmd-z should undo inserted text"
    );

    scroll_at(&mut vcx, point(px(640.0), px(400.0)), -240.0);
    let after_scroll = snap(&mut vcx, handle);
    assert!(
        (after_scroll.editor_scroll_y - after_undo.editor_scroll_y).abs() > 1.0,
        "wheel scroll over editor should move editor_scroll_y (stayed at {})",
        after_scroll.editor_scroll_y
    );
}

/// Perf guard: opening a 50,000-word document (1,000 paragraphs), typing one character, and
/// scrolling one page must stay virtualized (`blocks_shaped <= visible_lines + small overscan`,
/// `full_doc_scans <= 2`) AND scale O(viewport) rather than O(doc_size) compared to a 5x smaller
/// (10,000-word) control document.
#[gpui::test]
fn perf_50k_words_typing_and_scroll_stay_virtualized(cx: &mut TestAppContext) {
    const OVERSCAN: usize = 32;

    // Negative scaling control: measure a 10,000-word (200-paragraph) document first.
    let small_doc = n_paragraph_document(200);
    let (mut small_vcx, small_handle) = open_test_workspace(cx, &small_doc);
    let small_initial = snap(&mut small_vcx, small_handle);
    scroll_at(&mut small_vcx, point(px(640.0), px(400.0)), -800.0);
    let small_scrolled = snap(&mut small_vcx, small_handle);

    let doc = fifty_thousand_word_document();
    assert!(doc.split_whitespace().count() >= 50_000);
    let (mut vcx, handle) = open_test_workspace(cx, &doc);

    let initial = snap(&mut vcx, handle);
    assert!(
        !initial.visible_lines.is_empty() && initial.visible_lines.len() < 120,
        "50k-word doc should virtualize visible_lines, got {}",
        initial.visible_lines.len()
    );
    assert!(
        initial.frame_stats.blocks_shaped > 0,
        "frame_stats.blocks_shaped must be wired and > 0 on initial paint"
    );
    assert!(
        initial.frame_stats.blocks_shaped <= initial.visible_lines.len() + OVERSCAN,
        "initial paint shaped {} blocks for {} visible lines (overscan budget +{OVERSCAN})",
        initial.frame_stats.blocks_shaped,
        initial.visible_lines.len()
    );
    assert!(
        initial.frame_stats.full_doc_scans <= 2,
        "initial paint ran {} full_doc_scans (budget <= 2)",
        initial.frame_stats.full_doc_scans
    );
    assert!(
        initial.frame_stats.blocks_shaped <= small_initial.frame_stats.blocks_shaped + 16,
        "5x larger doc raised initial blocks_shaped ({} vs 10k-word {})",
        initial.frame_stats.blocks_shaped,
        small_initial.frame_stats.blocks_shaped
    );
    assert!(
        initial.frame_stats.full_doc_scans <= small_initial.frame_stats.full_doc_scans,
        "5x larger doc raised initial full_doc_scans ({} vs 10k-word {})",
        initial.frame_stats.full_doc_scans,
        small_initial.frame_stats.full_doc_scans
    );

    let line0 = initial.visible_lines.first().expect("visible line 0");
    click_at(
        &mut vcx,
        point(
            line0.origin.x + px(4.0),
            line0.origin.y + line0.size.height * 0.5,
        ),
        1,
        Modifiers::none(),
    );
    vcx.simulate_input("Z");
    let after_type = snap(&mut vcx, handle);
    assert!(
        after_type.markdown.starts_with("ZP0001") || after_type.markdown.contains("ZP0001"),
        "typing one character in 50k-word doc must insert it"
    );
    assert!(
        after_type.frame_stats.blocks_shaped <= after_type.visible_lines.len() + OVERSCAN,
        "typing one char shaped {} blocks for {} visible lines (overscan budget +{OVERSCAN})",
        after_type.frame_stats.blocks_shaped,
        after_type.visible_lines.len()
    );
    assert!(
        after_type.frame_stats.full_doc_scans <= 2,
        "typing one char ran {} full_doc_scans (budget <= 2)",
        after_type.frame_stats.full_doc_scans
    );

    scroll_at(&mut vcx, point(px(640.0), px(400.0)), -800.0);
    let after_scroll = snap(&mut vcx, handle);
    assert!(
        (after_scroll.editor_scroll_y - after_type.editor_scroll_y).abs() > 10.0,
        "one-page wheel scroll on 50k-word doc must move editor_scroll_y"
    );
    assert!(
        after_scroll.visible_lines.len() < 120,
        "scrolling 50k-word doc must remain virtualized, got {} visible lines",
        after_scroll.visible_lines.len()
    );
    assert!(
        after_scroll.frame_stats.blocks_shaped > 0,
        "frame_stats.blocks_shaped must be > 0 after scrolling one page"
    );
    assert!(
        after_scroll.frame_stats.blocks_shaped <= after_scroll.visible_lines.len() + OVERSCAN,
        "one-page scroll shaped {} blocks for {} visible lines (overscan budget +{OVERSCAN})",
        after_scroll.frame_stats.blocks_shaped,
        after_scroll.visible_lines.len()
    );
    assert!(
        after_scroll.frame_stats.full_doc_scans <= 2,
        "one-page scroll ran {} full_doc_scans (budget <= 2)",
        after_scroll.frame_stats.full_doc_scans
    );
    assert!(
        after_scroll.frame_stats.blocks_shaped <= small_scrolled.frame_stats.blocks_shaped + 16,
        "5x larger doc raised post-scroll blocks_shaped ({} vs 10k-word {})",
        after_scroll.frame_stats.blocks_shaped,
        small_scrolled.frame_stats.blocks_shaped
    );
    assert!(
        after_scroll.frame_stats.full_doc_scans <= small_scrolled.frame_stats.full_doc_scans,
        "5x larger doc raised post-scroll full_doc_scans ({} vs 10k-word {})",
        after_scroll.frame_stats.full_doc_scans,
        small_scrolled.frame_stats.full_doc_scans
    );
}

/// Hermetic effects guard (Opus re-review problem 4): Share / Post to Twitter (`Ctrl+Shift+P`)
/// from a hermetic window must NEVER call out to the OS; it must record exactly one
/// `OutsideEffect::OpenUrl` targeting the X compose URL and perform no other outside effects.
#[gpui::test]
fn hermetic_share_records_open_url_without_reaching_os(cx: &mut TestAppContext) {
    let mut prefs = Prefs {
        sound: false,
        ..Prefs::default()
    };
    prefs.keybindings.set("post", &["Ctrl+Shift+P"]).unwrap();
    let body = "Calm notes from a morning run.";
    let (mut vcx, handle) = open_test_workspace_with_prefs(cx, body, prefs);

    assert!(
        recorded_effects(&mut vcx, handle).is_empty(),
        "no outside effects should be recorded before triggering Share"
    );

    // Trigger Share -> Post to Twitter/X (`Ctrl+Shift+P` -> PanelAction::ShareTo("Twitter")).
    vcx.simulate_keystrokes("ctrl-shift-p");

    let effects = recorded_effects(&mut vcx, handle);
    assert_eq!(
        effects.len(),
        1,
        "expected exactly one recorded outside effect (OpenUrl) and nothing else, got {effects:?}"
    );
    match &effects[0] {
        OutsideEffect::OpenUrl(url) => {
            assert!(
                url.starts_with("https://x.com/intent/post"),
                "expected X compose URL prefix, got {url:?}"
            );
            assert!(
                url.contains("Calm"),
                "expected X compose URL to contain encoded document prose, got {url:?}"
            );
        }
        other => panic!("expected OutsideEffect::OpenUrl, got {other:?}"),
    }
    assert_eq!(
        snap(&mut vcx, handle).markdown,
        body,
        "Share action must not mutate editor markdown"
    );
}

#[gpui::test]
fn share_post_shortcut_on_long_doc_shows_too_long_note_without_side_effects(
    cx: &mut TestAppContext,
) {
    let mut prefs = Prefs {
        sound: false,
        ..Prefs::default()
    };
    prefs.keybindings.set("post", &["Ctrl+Shift+P"]).unwrap();
    let body = ["Calm notes from a long morning run across Berlin."; 14].join(" ");
    assert!(body.chars().count() > 280);
    let (mut vcx, handle) = open_test_workspace_with_prefs(cx, &body, prefs);

    // Direct `Ctrl+Shift+P` on a long doc must NEVER open X or mutate the clipboard.
    vcx.simulate_keystrokes("ctrl-shift-p");

    let effects = recorded_effects(&mut vcx, handle);
    assert!(
        effects.is_empty(),
        "over-limit X post must not open a URL or touch the clipboard, got {effects:?}"
    );
    let after = snap(&mut vcx, handle);
    let expected = format!("Too long for X ({} / 280 chars)", body.chars().count());
    assert_eq!(after.status_message.as_deref(), Some(expected.as_str()));
    assert_eq!(
        after.chrome.tooltip_text.as_deref(),
        Some(expected.as_str())
    );
}

// ============================================================================
// Slice 1 live side-by-side parity findings (`slice1-findings.md`)
// ============================================================================

/// Finding #1 (`slice1-findings.md` — `s2/01`, `s6/01`): right-clicking a word opens the
/// context menu with item 0 highlighted (`selected == 0`), `Ghost` and `Stash in Overflow`
/// enabled (`can_ghost && can_stash`), and pressing `Return` activates item 0 to open
/// Alternatives with focus in the draft row.
#[gpui::test]
fn finding1_context_menu_word_right_click_enables_actions_and_return_opens_alternatives(
    cx: &mut TestAppContext,
) {
    let body = "Morning sunlight hits the desk while the coffee cools.";
    let (mut vcx, handle) = open_test_workspace(cx, body);

    let initial = snap(&mut vcx, handle);
    let line0 = initial
        .visible_lines
        .first()
        .expect("at least one line must be visible");
    // Click over "sunlight" (starts at column 8; ~115px into the line at default mono metrics).
    let word_pos = point(
        line0.origin.x + px(115.0),
        line0.origin.y + line0.size.height * 0.5,
    );
    right_click_at(&mut vcx, word_pos);

    let opened = snap(&mut vcx, handle);
    match &opened.overlay {
        ActiveOverlay::ContextMenu { menu, selected } => {
            assert_eq!(
                *selected, 0,
                "Finding #1: context menu must pre-highlight item 0 on open"
            );
            assert!(
                menu.has_target,
                "Finding #1: right-clicking 'sunlight' must resolve a target"
            );
            assert_eq!(
                menu.target_label.as_deref(),
                Some("sunlight"),
                "Finding #1: single-word right-click must label target 'sunlight', got {:?}",
                menu.target_label
            );
            assert!(
                menu.can_ghost,
                "Finding #1: Ghost must be enabled when right-clicking a word"
            );
            assert!(
                menu.can_stash,
                "Finding #1: Stash in Overflow must be enabled when right-clicking a word"
            );
        }
        other => panic!("Finding #1: right-click must open ContextMenu, got {other:?}"),
    }

    vcx.simulate_keystrokes("enter");
    let after_return = snap(&mut vcx, handle);
    assert_eq!(
        after_return.overlay,
        ActiveOverlay::None,
        "Finding #1: Return in ContextMenu must dismiss the menu"
    );
    assert!(
        after_return.left_drawer.is_some(),
        "Finding #1: Return on item 0 of ContextMenu must open the Alternatives panel"
    );
    assert!(
        matches!(after_return.focus, FocusTarget::AlternativesRow(_)),
        "Finding #1: opening Alternatives via ContextMenu Return must focus a row, got {:?}",
        after_return.focus
    );
}

/// Finding #1 (`slice1-findings.md` — `s3/06`): right-clicking a multi-word selection uses
/// the generic `"Alternatives for selection"` label (`target_label: None` with `has_target: true`)
/// instead of quoting a long snippet that overflows the shortcut text outside the menu border.
#[gpui::test]
fn finding1_context_menu_multi_word_selection_uses_generic_selection_label(
    cx: &mut TestAppContext,
) {
    let body = "Morning sunlight hits the desk while the coffee cools. This paragraph wraps across multiple lines.";
    let (mut vcx, handle) = open_test_workspace(cx, body);

    let initial = snap(&mut vcx, handle);
    let line0 = initial
        .visible_lines
        .first()
        .expect("at least one line must be visible");
    let start_pos = point(
        line0.origin.x + px(95.0),
        line0.origin.y + line0.size.height * 0.5,
    );
    let end_pos = point(
        line0.origin.x + px(420.0),
        line0.origin.y + line0.size.height * 0.5,
    );
    click_at(&mut vcx, start_pos, 1, Modifiers::none());
    click_at(&mut vcx, end_pos, 1, Modifiers::shift());

    let selected = snap(&mut vcx, handle);
    let slice = &selected.markdown[selected.selection.clone()];
    assert!(
        slice.contains(' ') && slice.len() > 15,
        "test setup must select a multi-word phrase, got {slice:?}"
    );

    let mid_pos = point(
        line0.origin.x + px(220.0),
        line0.origin.y + line0.size.height * 0.5,
    );
    right_click_at(&mut vcx, mid_pos);

    let opened = snap(&mut vcx, handle);
    match &opened.overlay {
        ActiveOverlay::ContextMenu { menu, selected } => {
            assert_eq!(
                *selected, 0,
                "Finding #1: context menu must pre-highlight item 0 on open"
            );
            assert!(
                menu.has_target,
                "Finding #1: multi-word selection right-click must have a target"
            );
            assert!(
                menu.target_label.is_none(),
                "Finding #1: multi-word selection must use generic 'Alternatives for selection' (target_label: None), got {:?}",
                menu.target_label
            );
            assert!(
                menu.can_ghost,
                "Finding #1: Ghost must be enabled on selection"
            );
            assert!(
                menu.can_stash,
                "Finding #1: Stash in Overflow must be enabled on selection"
            );
        }
        other => {
            panic!("Finding #1: right-click on selection must open ContextMenu, got {other:?}")
        }
    }
}

/// Finding #2 (`slice1-findings.md` — `s2/02`, `s2/03`): `Cmd+K` opens the passive Lab menu
/// without immediately auto-running trim cuts across the document, and `Esc` closes Lab.
#[gpui::test]
fn finding2_cmd_k_opens_passive_lab_without_auto_trim_and_esc_closes(cx: &mut TestAppContext) {
    let body = "# Notes from a long run\n\nThe best ideas show up on long runs, not at the desk. I come home with one sentence and the rough shape of a post.\n\nThen I sit down and try it three ways before I pick one.";
    let (mut vcx, handle) = open_test_workspace(cx, body);

    vcx.simulate_keystrokes("cmd-k");
    let opened = snap(&mut vcx, handle);
    assert!(
        opened.lab_menu.is_some(),
        "Finding #2: Cmd+K must open the passive Lab menu"
    );
    assert!(
        !opened.lab.is_open(),
        "Finding #2: Cmd+K must NOT auto-run trim or start a Lab pass, got {:?}",
        opened.lab
    );

    vcx.simulate_keystrokes("escape");
    let closed = snap(&mut vcx, handle);
    assert!(
        closed.lab_menu.is_none(),
        "Finding #2: Esc must close the Lab menu"
    );
    assert!(
        !closed.lab.is_open(),
        "Finding #2: Esc must leave Lab closed, got {:?}",
        closed.lab
    );
}

/// Opening The Lab menu (via `Cmd+K` or clicking the bottom LAB pill) highlights
/// "Fix punctuation and typos" by default so `Enter` runs it right away, while Up/Down
/// and pointer motion move cleanly from there.
#[gpui::test]
fn lab_menu_opens_on_fix_punctuation_and_typos_and_runs_on_enter(cx: &mut TestAppContext) {
    use thoughtbox::lab::{DEFAULT_MENU_ROW, LabKind, LabMenuZone, MenuChoice};

    let body = "# Notes\n\nThe best ideas show up on long runs, not at the desk.";
    let (mut vcx, handle) = open_test_workspace(cx, body);

    // 1. Opening via Cmd+K selects "Fix punctuation and typos" (row 1).
    vcx.simulate_keystrokes("cmd-k");
    let opened = snap(&mut vcx, handle)
        .lab_menu
        .expect("Cmd+K must open The Lab menu");
    assert_eq!(opened.zone, LabMenuZone::Row);
    assert_eq!(opened.index, DEFAULT_MENU_ROW);
    assert_eq!(opened.current_choice(), MenuChoice::Idea(LabKind::Typos));

    // 2. Arrow Down moves to "Mark the weakest sentences"; Arrow Up returns to Typos then Guide.
    vcx.simulate_keystrokes("down");
    let down = snap(&mut vcx, handle).lab_menu.expect("menu stays open");
    assert_eq!(down.index, DEFAULT_MENU_ROW + 1);
    assert_eq!(down.current_choice(), MenuChoice::Idea(LabKind::Weak));
    vcx.simulate_keystrokes("up up");
    let up = snap(&mut vcx, handle).lab_menu.expect("menu stays open");
    assert_eq!(up.index, 0);
    assert_eq!(up.current_choice(), MenuChoice::Guide);

    // 3. Closing and reopening resets cleanly back to "Fix punctuation and typos".
    vcx.simulate_keystrokes("escape cmd-k");
    let reopened = snap(&mut vcx, handle)
        .lab_menu
        .expect("Cmd+K must reopen The Lab menu");
    assert_eq!(reopened.zone, LabMenuZone::Row);
    assert_eq!(reopened.index, DEFAULT_MENU_ROW);
    assert_eq!(reopened.current_choice(), MenuChoice::Idea(LabKind::Typos));

    // 4. Pressing Enter immediately runs "Fix punctuation and typos".
    vcx.simulate_keystrokes("enter");
    vcx.run_until_parked();
    let after_enter = snap(&mut vcx, handle);
    assert!(after_enter.lab_menu.is_none());
    assert_eq!(
        after_enter.lab,
        LabPhase::Reading {
            kind: LabKind::Typos,
            scope: None,
        },
        "Enter on freshly opened Lab menu must start Fix punctuation and typos"
    );

    // 5. Dismiss pass, then click the bottom LAB pill (`1280x807` window, centered at bottom):
    //    stationary cursor over the bottom trim-level strip must NOT steal initial selection
    //    from "Fix punctuation and typos".
    vcx.simulate_keystrokes("escape");
    vcx.run_until_parked();
    let lab_pill = point(px(640.0), px(781.0));
    click_at(&mut vcx, lab_pill, 1, Modifiers::none());
    let via_pill = snap(&mut vcx, handle)
        .lab_menu
        .expect("clicking LAB pill must open The Lab menu");
    assert_eq!(via_pill.zone, LabMenuZone::Row);
    assert_eq!(via_pill.index, DEFAULT_MENU_ROW);
    assert_eq!(via_pill.current_choice(), MenuChoice::Idea(LabKind::Typos));

    // 6. Actively moving the pointer onto another row updates selection cleanly.
    //    Lab menu panel is 620px wide centered at bottom=13px; row 2 sits ~205px from bottom.
    vcx.simulate_mouse_move(point(px(640.0), px(570.0)), None, Modifiers::none());
    vcx.run_until_parked();
    let hovered = snap(&mut vcx, handle)
        .lab_menu
        .expect("menu remains open on pointer hover");
    assert_eq!(hovered.zone, LabMenuZone::Row);
    assert_ne!(
        hovered.index, DEFAULT_MENU_ROW,
        "moving pointer to another row should move selection cleanly"
    );
}

/// `lab.ts:568-570`: Return on 'The Lab guide…' opens the guide card (`cards.open('lab-guide')`),
/// never a status toast; Esc closes it and focus goes back to the editor.
#[gpui::test]
fn lab_guide_row_opens_guide_card_and_esc_closes(cx: &mut TestAppContext) {
    let body = "# Notes\n\nThe best ideas show up on long runs, not at the desk.";
    let (mut vcx, handle) = open_test_workspace(cx, body);

    vcx.simulate_keystrokes("cmd-k");
    assert!(snap(&mut vcx, handle).lab_menu.is_some());
    vcx.simulate_keystrokes("up enter");
    vcx.run_until_parked();
    let opened = snap(&mut vcx, handle);
    assert_eq!(opened.overlay, ActiveOverlay::LabGuide);
    assert!(opened.lab_menu.is_none(), "the menu closes under the card");
    assert!(!opened.lab.is_open(), "the guide must not start a pass");
    assert_eq!(
        opened.status_message, None,
        "the guide is a card, not a status toast"
    );

    vcx.simulate_keystrokes("escape");
    vcx.run_until_parked();
    let closed = snap(&mut vcx, handle);
    assert_eq!(closed.overlay, ActiveOverlay::None);
    assert_eq!(closed.focus, FocusTarget::Editor);
}

/// Finding #5 (`slice1-findings.md` — `s5/01`, `s5/02`): typing `Quick **bold** check `
/// mid-word leaves `**bold**` as literal asterisks (matching Original Thoughtbox) AND a
/// single `Cmd+Z` reverts the entire typed burst back to the original document.
#[gpui::test]
fn finding5_typing_bold_mid_word_stays_literal_and_single_undo_reverts_burst(
    cx: &mut TestAppContext,
) {
    let body = "Morning sunlight hits the desk while the coffee cools.";
    let (mut vcx, handle) = open_test_workspace(cx, body);

    let initial = snap(&mut vcx, handle);
    let line0 = initial
        .visible_lines
        .first()
        .expect("at least one line must be visible");
    // Place caret mid-word inside "sunlight" (~105px into line 0).
    let mid_word = point(
        line0.origin.x + px(105.0),
        line0.origin.y + line0.size.height * 0.5,
    );
    click_at(&mut vcx, mid_word, 1, Modifiers::none());

    let before_type = snap(&mut vcx, handle);
    assert!(
        before_type.caret > 8 && before_type.caret < 16,
        "test setup must place caret mid-word inside 'sunlight', got caret {}",
        before_type.caret
    );

    // Type one burst character-by-character just as a user does.
    for ch in "Quick **bold** check ".chars() {
        let s = ch.to_string();
        vcx.simulate_input(&s);
    }
    let after_type = snap(&mut vcx, handle);
    assert!(
        after_type.markdown.contains("Quick") && after_type.markdown.contains("check"),
        "typing burst must land in document, got {:?}",
        after_type.markdown
    );
    assert!(
        after_type.markdown.contains(r"\*\*bold\*\*"),
        "Finding #5: typing '**bold**' mid-word must stay literal (escaped in markdown), not auto-format to bold: got {:?}",
        after_type.markdown
    );

    vcx.simulate_keystrokes("cmd-z");
    let after_undo = snap(&mut vcx, handle);
    assert_eq!(
        after_undo.markdown, body,
        "Finding #5: a single Cmd+Z must revert the entire typed burst back to the original document"
    );
}

/// Finding #6 (`slice1-findings.md` — `s4/03`, `s5/03`; `visual/baselines-exact/06-palette-empty.png`;
/// `web/src/keys/palette.ts:32,341-355`): `text.tab` and `text.tabBack` stay in `DEFAULT_COMMANDS`
/// for the keymap, while the open Command Palette (`Cmd+P`) exposes `UiSnapshot.palette_rows`
/// (empty when closed), excludes Tab/Palette rows, sorts enabled rows before disabled rows,
/// shows the original's top rows starting `Undo`, `Redo`, `Alternatives`, `AI Alternatives`,
/// `Show Alternative Marks`, `Review Sidebar`, `Review: Copy Agent Skill`, `Overflow`, `The Lab`,
/// `Read Mode`, `Export`, and narrows on `"exp"` with `"Export"` first.
#[gpui::test]
fn finding6_palette_excludes_tab_commands_and_matches_original_order(cx: &mut TestAppContext) {
    // Internal Tab / Shift+Tab focus plumbing is removed from DEFAULT_COMMANDS (P1 #3).
    assert!(
        !DEFAULT_COMMANDS.iter().any(|c| c.command == "text.tab")
            && !DEFAULT_COMMANDS.iter().any(|c| c.command == "text.tabBack"),
        "text.tab and text.tabBack must be removed from DEFAULT_COMMANDS"
    );

    // Caret starts on a trailing blank line (no word target), matching `06-palette-empty.png`
    // where the editor was blurred before opening the Command Palette.
    let (mut vcx, handle) = open_test_workspace(cx, "Morning sunlight hits the desk.\n\n");
    let initial = snap(&mut vcx, handle);
    assert!(
        initial.palette_rows.is_empty(),
        "Finding #6: UiSnapshot.palette_rows must be empty while Palette is closed, got {} rows",
        initial.palette_rows.len()
    );

    vcx.simulate_keystrokes("cmd-p");
    let opened = snap(&mut vcx, handle);
    match &opened.overlay {
        ActiveOverlay::Palette(st) => {
            assert_eq!(st.query, "", "freshly opened Palette must have empty query");
            assert_eq!(
                st.selected_index, 0,
                "freshly opened Palette must highlight row 0"
            );
        }
        other => panic!("Finding #6: Cmd+P must open Palette overlay, got {other:?}"),
    }

    assert!(
        !opened.palette_rows.is_empty(),
        "Finding #6: open Palette must populate UiSnapshot.palette_rows"
    );
    let excluded: Vec<&str> = opened
        .palette_rows
        .iter()
        .filter(|r| {
            matches!(
                r.label.as_str(),
                "Insert Tab" | "Keep Focus on Shift+Tab" | "Command Palette"
            )
        })
        .map(|r| r.label.as_str())
        .collect();
    assert!(
        excluded.is_empty(),
        "Finding #6: Command Palette must exclude Tab/Palette rows, found {excluded:?}"
    );

    // `web/src/keys/palette.ts:344`: enabled rows always sort before disabled rows.
    assert!(
        !opened
            .palette_rows
            .windows(2)
            .any(|pair| !pair[0].enabled && pair[1].enabled),
        "Finding #6: enabled palette rows must sort strictly before disabled rows, got {:?}",
        opened
            .palette_rows
            .iter()
            .map(|r| (r.label.as_str(), r.enabled))
            .collect::<Vec<_>>()
    );

    let labels: Vec<&str> = opened
        .palette_rows
        .iter()
        .map(|r| r.label.as_str())
        .collect();
    let expected_top = [
        "Undo",
        "Redo",
        "Paste as Plain Text",
        "Alternatives",
        "AI Alternatives",
        "Show Alternative Marks",
        "Review Sidebar",
        "Review: Copy Agent Skill",
        "Overflow",
        "Lens",
        "Read Mode",
        "Export",
    ];
    assert!(
        labels.len() >= expected_top.len(),
        "Finding #6: expected at least {} palette rows, got {}",
        expected_top.len(),
        labels.len()
    );
    assert_eq!(
        &labels[..expected_top.len()],
        &expected_top,
        "Finding #6: empty Command Palette top rows must match visual/baselines-exact/06-palette-empty.png"
    );

    // Typing "exp" narrows palette_rows to matching commands with "Export" first.
    vcx.simulate_input("exp");
    let filtered = snap(&mut vcx, handle);
    assert!(
        !filtered.palette_rows.is_empty()
            && filtered.palette_rows.len() < opened.palette_rows.len(),
        "Finding #6: typing 'exp' must narrow palette_rows (opened={}, filtered={})",
        opened.palette_rows.len(),
        filtered.palette_rows.len()
    );
    assert_eq!(
        filtered.palette_rows[0].label, "Export",
        "Finding #6: typing 'exp' must rank 'Export' first, got {:?}",
        filtered.palette_rows
    );
    assert!(
        filtered.palette_rows.iter().all(|r| {
            r.label.to_ascii_lowercase().contains("exp")
                || r.group.to_ascii_lowercase().contains("exp")
                || r.keys.to_ascii_lowercase().contains("exp")
        }),
        "Finding #6: every filtered row for 'exp' must match query, got {:?}",
        filtered.palette_rows
    );

    // Closing Palette clears palette_rows back to empty.
    vcx.simulate_keystrokes("escape");
    let closed = snap(&mut vcx, handle);
    assert_eq!(closed.overlay, ActiveOverlay::None);
    assert!(
        closed.palette_rows.is_empty(),
        "Finding #6: closing Palette must clear UiSnapshot.palette_rows"
    );
}

/// Finding #7 (`slice1-findings.md` — `s3/01`, `s4/01`): opening a document immediately
/// focuses the editor and paints a visible caret (`caret_alpha > 0.5`) before any click.
#[gpui::test]
fn finding7_startup_caret_visible_with_editor_focus(cx: &mut TestAppContext) {
    let body = "# Notes from a long run\n\nMorning sunlight hits the desk.";
    let (mut vcx, handle) = open_test_workspace(cx, body);

    let initial = snap(&mut vcx, handle);
    assert_eq!(
        initial.focus,
        FocusTarget::Editor,
        "Finding #7: fresh window must start with FocusTarget::Editor, got {:?}",
        initial.focus
    );
    assert!(
        initial.caret_alpha > 0.5,
        "Finding #7: startup caret must be visible immediately on open before any click, got caret_alpha={}",
        initial.caret_alpha
    );
}

/// Finding #8 (`slice1-findings.md` — `s3/04`, `s3/05`): multi-line wrapped selections paint
/// contiguous vertical bands with no dark gaps between consecutive wrapped lines.
#[gpui::test]
fn finding8_multiline_selection_rects_are_contiguous_without_vertical_gaps(
    cx: &mut TestAppContext,
) {
    let body = "Morning sunlight hits the desk while the coffee cools. This paragraph wraps across multiple visual lines so shift-click selection spans three consecutive visual lines cleanly without any vertical gaps between painted highlight bands.";
    let (mut vcx, handle) = open_test_workspace(cx, body);

    let initial = snap(&mut vcx, handle);
    assert!(
        initial.visible_lines.len() >= 3,
        "test fixture must wrap across at least 3 visual lines, got {}",
        initial.visible_lines.len()
    );
    let line0 = initial.visible_lines[0];
    let line2 = initial.visible_lines[2];

    let start_pos = point(
        line0.origin.x + px(95.0),
        line0.origin.y + line0.size.height * 0.5,
    );
    let end_pos = point(
        line2.origin.x + px(260.0),
        line2.origin.y + line2.size.height * 0.5,
    );
    click_at(&mut vcx, start_pos, 1, Modifiers::none());
    click_at(&mut vcx, end_pos, 1, Modifiers::shift());

    let selected = snap(&mut vcx, handle);
    assert!(
        selected.selection_rects.len() >= 3,
        "Finding #8: 3-line wrapped selection must paint at least 3 selection_rects, got {:?}",
        selected.selection_rects
    );
    for pair in selected.selection_rects.windows(2) {
        let gap = f32::from(pair[1].origin.y) - f32::from(pair[0].bottom());
        assert!(
            gap <= 1.0,
            "Finding #8: consecutive wrapped selection rects have a {:.2}px vertical gap ({:?} -> {:?})",
            gap,
            pair[0],
            pair[1]
        );
    }
}

fn lab_walk_document() -> String {
    let mut out = String::from("# A long run of notes\n\n");
    for i in 1..=36 {
        out.push_str(&format!(
            "Paragraph {i} is really basically just about the morning run. In order to get out early, I kind of set the alarm for six. The river path was quiet and the air was cold.\n\n"
        ));
    }
    out
}

fn draw_frames(vcx: &mut VisualTestContext, n: usize) {
    for _ in 0..n {
        advance_ms(vcx, 16);
    }
}

/// Lab walkthrough: every step scrolls its mark into the calm band above the Lab card. The
/// active text is never hidden behind the card or pushed under the title bar.
#[gpui::test]
fn lab_walkthrough_keeps_active_mark_above_card(cx: &mut TestAppContext) {
    let body = lab_walk_document();
    let (mut vcx, handle) = open_test_workspace(cx, &body);
    handle
        .update(&mut vcx, |ws, w, cx| {
            test_support::start_lab(
                ws,
                thoughtbox::lab::LabKind::Trim(thoughtbox::lab::TrimLevel::Half),
                w,
                cx,
            );
            test_support::deliver_offline_lab(ws, cx);
            test_support::lab_card_action(ws, thoughtbox::lab::CardActionKind::Walk, w, cx);
        })
        .unwrap();
    draw_frames(&mut vcx, 12);
    let total = match &snap(&mut vcx, handle).lab {
        LabPhase::Walking { proposal, .. } => proposal.items.len(),
        other => panic!("Walk must start a walkthrough, got {other:?}"),
    };
    assert!(
        total >= 6,
        "need a long walk to test scrolling, got {total}"
    );

    let mut scrolled = false;
    for step in 0..total.min(24) {
        let s = snap(&mut vcx, handle);
        let card_top = s.lab_card_top.expect("Lab card must paint while walking");
        let mark = handle
            .update(&mut vcx, |ws, _, cx| {
                test_support::lab_current_mark_bounds(ws, cx)
            })
            .unwrap()
            .unwrap_or_else(|| panic!("step {step}: active mark must be laid out"));
        let (top, bottom) = (f32::from(mark.origin.y), f32::from(mark.bottom()));
        assert!(
            bottom <= card_top - 8.0,
            "step {step}: active mark (bottom {bottom}) must sit above the Lab card (top {card_top})"
        );
        assert!(
            top >= 28.0,
            "step {step}: active mark (top {top}) must stay below the title bar"
        );
        scrolled |= s.editor_scroll_y > 0.0;
        vcx.simulate_keystrokes("n");
        draw_frames(&mut vcx, 12);
        if !matches!(snap(&mut vcx, handle).lab, LabPhase::Walking { .. }) {
            break;
        }
    }
    assert!(
        scrolled,
        "walking a long document must scroll marks into view"
    );
}

/// Lab card: Esc steps back from walking, Esc again closes it, and Done never leaves it stuck.
#[gpui::test]
fn lab_card_esc_and_done_always_close(cx: &mut TestAppContext) {
    let body = lab_walk_document();
    let (mut vcx, handle) = open_test_workspace(cx, &body);
    handle
        .update(&mut vcx, |ws, w, cx| {
            test_support::start_lab(
                ws,
                thoughtbox::lab::LabKind::Trim(thoughtbox::lab::TrimLevel::Slight),
                w,
                cx,
            );
            test_support::deliver_offline_lab(ws, cx);
            test_support::lab_card_action(ws, thoughtbox::lab::CardActionKind::Walk, w, cx);
        })
        .unwrap();
    draw_frames(&mut vcx, 4);
    assert!(matches!(
        snap(&mut vcx, handle).lab,
        LabPhase::Walking { .. }
    ));
    vcx.simulate_keystrokes("escape");
    assert!(
        matches!(snap(&mut vcx, handle).lab, LabPhase::Proposal(_)),
        "Esc while walking returns to the proposal"
    );
    vcx.simulate_keystrokes("escape");
    let closed = snap(&mut vcx, handle);
    assert!(!closed.lab.is_open(), "second Esc closes the Lab card");
    draw_frames(&mut vcx, 2);
    assert_eq!(
        snap(&mut vcx, handle).lab_card_top,
        None,
        "card must stop painting"
    );

    // A marking pass closes with Done.
    handle
        .update(&mut vcx, |ws, w, cx| {
            test_support::start_lab(ws, thoughtbox::lab::LabKind::Filler, w, cx);
            test_support::deliver_offline_lab(ws, cx);
            test_support::lab_card_action(ws, thoughtbox::lab::CardActionKind::Dismiss, w, cx);
        })
        .unwrap();
    assert!(
        !snap(&mut vcx, handle).lab.is_open(),
        "Done closes a marking pass"
    );

    // Cmd+K then a click outside the menu dismisses it and focus returns to the editor.
    vcx.simulate_keystrokes("cmd-k");
    assert!(snap(&mut vcx, handle).lab_menu.is_some());
    click_at(&mut vcx, point(px(40.0), px(120.0)), 1, Modifiers::none());
    let after = snap(&mut vcx, handle);
    assert!(
        after.lab_menu.is_none(),
        "click outside dismisses the Lab menu"
    );
    assert_eq!(after.focus, FocusTarget::Editor);
}

/// Status messages ('Applied 6 Lab suggestions', export notices) clear themselves after a
/// few seconds and sit clear of the bottom chrome.
#[gpui::test]
fn status_message_auto_clears_and_avoids_bottom_chrome(cx: &mut TestAppContext) {
    let (mut vcx, handle) = open_test_workspace(cx, "Some words to keep the editor company.");
    handle
        .update(&mut vcx, |ws, _, cx| {
            test_support::set_status_message(ws, "Applied 6 Lab suggestions", cx)
        })
        .unwrap();
    draw_frames(&mut vcx, 2);
    assert_eq!(
        snap(&mut vcx, handle).status_message.as_deref(),
        Some("Applied 6 Lab suggestions")
    );
    let b = vcx
        .debug_bounds("status-message")
        .expect("status message must paint");
    let vh = 807.0;
    assert!(
        f32::from(b.bottom()) < vh - 80.0,
        "status message must sit clear of the bottom chrome, bottom {}",
        f32::from(b.bottom())
    );

    advance_ms(&mut vcx, 1500);
    assert!(
        snap(&mut vcx, handle).status_message.is_some(),
        "still showing mid-way"
    );
    advance_ms(&mut vcx, 1700);
    assert_eq!(
        snap(&mut vcx, handle).status_message,
        None,
        "status message must clear after ~3s"
    );

    // A new message restarts the clock.
    handle
        .update(&mut vcx, |ws, _, cx| {
            test_support::set_status_message(ws, "Copied formatted piece", cx)
        })
        .unwrap();
    draw_frames(&mut vcx, 1);
    advance_ms(&mut vcx, 3200);
    assert_eq!(snap(&mut vcx, handle).status_message, None);
}

/// Error and fallback status notes (e.g. Lens offline fallback, Share over-limit refusal) stay
/// visible for 10 s, pause their countdown while hovered, dismiss immediately on click, and
/// coexist cleanly with chrome icon hover tooltips.
#[gpui::test]
fn error_status_note_stays_ten_seconds_pauses_on_hover_and_dismisses_on_click(
    cx: &mut TestAppContext,
) {
    let long_doc = "word ".repeat(80);
    let mut prefs = Prefs::default();
    prefs.keybindings.set("post", &["Ctrl+Shift+P"]).unwrap();
    let (mut vcx, handle) = open_test_workspace_with_prefs(cx, &long_doc, prefs);

    let err_msg = "Lens used the offline model. The request was refused (404).";
    handle
        .update(&mut vcx, |ws, _, cx| {
            ws.show_error_status_note(err_msg, cx);
        })
        .unwrap();
    draw_frames(&mut vcx, 2);

    // Error pill paints with PointingHand cursor and stays active past the 3 s brief TTL (5 s & 9 s).
    let pill_bounds = vcx
        .debug_bounds("status-message-pill")
        .expect("error status pill must paint");
    handle
        .update(&mut vcx, |_ws, w, _| {
            assert_eq!(
                w.cursor_style_at(pill_bounds.center()),
                Some(gpui::CursorStyle::PointingHand),
                "dismissible error toast must advertise pointer cursor"
            );
        })
        .unwrap();

    advance_ms(&mut vcx, 5_000);
    assert_eq!(
        snap(&mut vcx, handle).status_message.as_deref(),
        Some(err_msg),
        "error note must still be visible at 5 s"
    );
    advance_ms(&mut vcx, 4_000);
    assert_eq!(
        snap(&mut vcx, handle).status_message.as_deref(),
        Some(err_msg),
        "error note must still be visible at 9 s"
    );
    advance_ms(&mut vcx, 1_200);
    assert_eq!(
        snap(&mut vcx, handle).status_message,
        None,
        "error note must auto-clear after 10 s"
    );

    // Hovering over an error note pauses its countdown indefinitely; leaving resumes the remainder.
    handle
        .update(&mut vcx, |ws, _, cx| {
            ws.show_error_status_note(err_msg, cx);
        })
        .unwrap();
    draw_frames(&mut vcx, 2);
    let pill_bounds = vcx
        .debug_bounds("status-message-pill")
        .expect("error status pill must paint");

    advance_ms(&mut vcx, 2_000);
    vcx.simulate_mouse_move(pill_bounds.center(), None, Modifiers::none());
    draw_frames(&mut vcx, 2);

    // Advance 15 s while hovered (17 s total, well past 10 s) -> still visible!
    advance_ms(&mut vcx, 15_000);
    assert_eq!(
        snap(&mut vcx, handle).status_message.as_deref(),
        Some(err_msg),
        "hovering error note must pause its auto-dismiss timer"
    );

    // Move off the pill -> remaining 8 s countdown resumes cleanly.
    vcx.simulate_mouse_move(point(px(24.0), px(400.0)), None, Modifiers::none());
    draw_frames(&mut vcx, 2);
    advance_ms(&mut vcx, 7_000);
    assert_eq!(
        snap(&mut vcx, handle).status_message.as_deref(),
        Some(err_msg),
        "error note must stay visible until remaining 8 s after hover leave elapses"
    );
    advance_ms(&mut vcx, 1_200);
    assert_eq!(
        snap(&mut vcx, handle).status_message,
        None,
        "error note must auto-clear once resumed remainder elapses"
    );

    // Clicking an error note dismisses it immediately.
    handle
        .update(&mut vcx, |ws, _, cx| {
            ws.show_error_status_note(err_msg, cx);
        })
        .unwrap();
    draw_frames(&mut vcx, 2);
    let pill_bounds = vcx
        .debug_bounds("status-message-pill")
        .expect("error status pill must paint");
    click_at(&mut vcx, pill_bounds.center(), 1, Modifiers::none());
    draw_frames(&mut vcx, 1);
    assert_eq!(
        snap(&mut vcx, handle).status_message,
        None,
        "clicking error note must dismiss it immediately"
    );

    // Error status note + icon hover tooltip coexist cleanly via schedule_tooltip_wake.
    handle
        .update(&mut vcx, |ws, _, cx| {
            ws.show_error_status_note(err_msg, cx);
        })
        .unwrap();
    draw_frames(&mut vcx, 2);
    let lab_center = point(px(1280.0 * 0.5), px(807.0 - 13.0 - 13.0));
    vcx.simulate_mouse_move(lab_center, None, Modifiers::none());
    draw_frames(&mut vcx, 1);
    advance_ms(&mut vcx, 650);
    let mid = snap(&mut vcx, handle);
    assert_eq!(mid.status_message.as_deref(), Some(err_msg));
    assert_eq!(
        mid.chrome.tooltip_text.as_deref(),
        Some("Cmd+K"),
        "chrome icon hover tooltip must still wake at 600 ms while a 10 s error note is active"
    );
    advance_ms(&mut vcx, 9_500);
    let after = snap(&mut vcx, handle);
    assert_eq!(
        after.status_message, None,
        "error note must still expire at 10 s after earlier hover tooltip wake"
    );
    assert_eq!(
        after.chrome.tooltip_text.as_deref(),
        Some("Cmd+K"),
        "hover tooltip must remain intact after error note expires"
    );

    // Real Share TooLong refusal stays visible at 9 s on both status pill and chrome note, then clears at 10 s.
    vcx.simulate_mouse_move(point(px(24.0), px(400.0)), None, Modifiers::none());
    vcx.simulate_keystrokes("ctrl-shift-p");
    vcx.run_until_parked();
    draw_frames(&mut vcx, 2);
    let too_long = snap(&mut vcx, handle);
    assert!(
        too_long
            .status_message
            .as_deref()
            .is_some_and(|m| m.starts_with("Too long for X (")),
        "expected Too long for X status message, got {:?}",
        too_long.status_message
    );
    assert_eq!(too_long.chrome.tooltip_text, too_long.status_message);

    advance_ms(&mut vcx, 9_000);
    let at_9s = snap(&mut vcx, handle);
    assert_eq!(at_9s.status_message, too_long.status_message);
    assert_eq!(at_9s.chrome.tooltip_text, too_long.chrome.tooltip_text);

    advance_ms(&mut vcx, 1_200);
    let at_10s = snap(&mut vcx, handle);
    assert_eq!(at_10s.status_message, None);
    assert_eq!(at_10s.chrome.tooltip_text, None);
}

// ============================================================================
// Caret auto-scroll with scroll margin (keyboard + Vim)
// ============================================================================

fn caret_geometry(
    vcx: &mut VisualTestContext,
    handle: gpui::WindowHandle<Workspace>,
) -> (f32, f32, f32) {
    handle
        .update(vcx, |ws, _w, app_cx| {
            test_support::editor_caret_geometry(ws, app_cx)
        })
        .expect("workspace window should remain open")
        .expect("caret must be painted inside the editor viewport")
}

/// Asserts the caret row stays inside the viewport with a generous (>= ~20%) bottom margin.
fn assert_caret_inside_margin(
    vcx: &mut VisualTestContext,
    handle: gpui::WindowHandle<Workspace>,
    label: &str,
) {
    let (caret_y, top, h) = caret_geometry(vcx, handle);
    let rel = caret_y - top;
    assert!(
        rel >= h * 0.15 && rel <= h * 0.80,
        "{label}: caret row at {rel:.1}px of a {h:.1}px viewport left the scroll margin band"
    );
}

fn drive_caret_down(
    vcx: &mut VisualTestContext,
    handle: gpui::WindowHandle<Workspace>,
    key: &str,
    presses: usize,
    label: &str,
) {
    let mut scrolled_at = None;
    for i in 0..presses {
        vcx.simulate_keystrokes(key);
        vcx.run_until_parked();
        let s = snap(vcx, handle);
        if scrolled_at.is_none() && s.editor_scroll_y > 1.0 {
            scrolled_at = Some(i);
            // Scrolling must start BEFORE the caret reaches the bottom edge.
            let (caret_y, top, h) = caret_geometry(vcx, handle);
            assert!(
                caret_y - top < h * 0.85,
                "{label}: viewport only started following at the bottom edge ({:.1}/{h:.1})",
                caret_y - top
            );
        }
        if scrolled_at.is_some() {
            assert_caret_inside_margin(vcx, handle, label);
        }
    }
    let s = snap(vcx, handle);
    assert!(
        scrolled_at.is_some() && s.editor_scroll_y > 200.0,
        "{label}: caret moved down {presses} rows but editor_scroll_y stayed at {}",
        s.editor_scroll_y
    );
}

#[gpui::test]
fn arrow_down_auto_scrolls_long_doc_with_margin(cx: &mut TestAppContext) {
    let (mut vcx, handle) = open_test_workspace(cx, &long_document());
    vcx.simulate_keystrokes("cmd-up");
    vcx.run_until_parked();
    let start = snap(&mut vcx, handle);
    assert!(
        start.editor_scroll_y.abs() < 1.0,
        "precondition: doc starts at the top"
    );
    drive_caret_down(&mut vcx, handle, "down", 40, "arrow down");

    // Moving back up keeps the caret inside the top margin too.
    let bottom = snap(&mut vcx, handle).editor_scroll_y;
    for _ in 0..12 {
        vcx.simulate_keystrokes("up");
        vcx.run_until_parked();
    }
    assert!(
        snap(&mut vcx, handle).editor_scroll_y < bottom - 1.0,
        "arrow up never scrolled the viewport back"
    );
    assert_caret_inside_margin(&mut vcx, handle, "arrow up");
}

#[gpui::test]
fn vim_j_auto_scrolls_long_doc_with_margin(cx: &mut TestAppContext) {
    let prefs = Prefs {
        vim_mode: true,
        ..Prefs::default()
    };
    let (mut vcx, handle) = open_test_workspace_with_prefs(cx, &long_document(), prefs);
    vcx.simulate_keystrokes("escape g g");
    vcx.run_until_parked();
    assert!(snap(&mut vcx, handle).editor_scroll_y.abs() < 1.0);
    drive_caret_down(&mut vcx, handle, "j", 40, "vim j");
    let bottom = snap(&mut vcx, handle).editor_scroll_y;
    for _ in 0..12 {
        vcx.simulate_keystrokes("k");
        vcx.run_until_parked();
    }
    assert!(
        snap(&mut vcx, handle).editor_scroll_y < bottom - 1.0,
        "vim k never scrolled the viewport back"
    );
    assert_caret_inside_margin(&mut vcx, handle, "vim k");
}

/// macOS Control+Click is a secondary click: it opens the editor context menu like a right-click.
#[gpui::test]
fn control_click_opens_context_menu(cx: &mut TestAppContext) {
    let (mut vcx, handle) = open_test_workspace(cx, "Morning sunlight hits the desk.");
    let initial = snap(&mut vcx, handle);
    let line0 = *initial.visible_lines.first().expect("line 0");
    let pos = point(
        line0.origin.x + px(115.0),
        line0.origin.y + line0.size.height * 0.5,
    );
    click_at(
        &mut vcx,
        pos,
        1,
        Modifiers {
            control: true,
            ..Modifiers::none()
        },
    );
    let opened = snap(&mut vcx, handle);
    assert!(
        matches!(opened.overlay, ActiveOverlay::ContextMenu { .. }),
        "Control+Click must open the context menu, got {:?}",
        opened.overlay
    );

    // A second Control+Click on another word while the menu is open must retarget cleanly.
    let word1 = point(
        line0.origin.x + px(24.0),
        line0.origin.y + line0.size.height * 0.5,
    );
    click_at(
        &mut vcx,
        word1,
        1,
        Modifiers {
            control: true,
            ..Modifiers::none()
        },
    );
    let retargeted = snap(&mut vcx, handle);
    assert_eq!(
        retargeted
            .context_menu_items
            .first()
            .map(|r| r.label.as_str()),
        Some("Alternatives for “Morning”"),
        "second Control+Click must retarget ContextMenu directly, got {:?}",
        retargeted.context_menu_items
    );
    assert_eq!(retargeted.focus, FocusTarget::Editor);
}

/// Regression tests for real-macOS right-click failures:
/// - Right-clicking through an open Lab menu must dismiss Lab and open the context menu on the word.
/// - Left-clicking outside the context menu must close it without stealing focus from the editor.
/// - Scrolling while the context menu is open must close the menu (`contextmenu.ts:153`).
/// - Toggling Read Mode must persist `Prefs::read_mode` (`main.ts:49`) so relaunch does not trap
///   the user back in Read Mode where right-click is suppressed.
#[gpui::test]
fn right_click_through_lab_menu_scroll_close_and_read_mode_persistence(cx: &mut TestAppContext) {
    let body = "Morning sunlight hits the desk.\n\nSecond paragraph for scrolling.\n\nThird line.";
    let (mut vcx, handle) = open_test_workspace(cx, body);
    let initial = snap(&mut vcx, handle);
    let line0 = *initial.visible_lines.first().expect("line 0");
    let word_sunlight = point(
        line0.origin.x + px(115.0),
        line0.origin.y + line0.size.height * 0.5,
    );
    let word_morning = point(
        line0.origin.x + px(24.0),
        line0.origin.y + line0.size.height * 0.5,
    );

    // 1. Open Lab menu (Cmd+K), then right-click a word: Lab closes and ContextMenu opens.
    vcx.simulate_keystrokes("cmd-k");
    assert!(snap(&mut vcx, handle).lab_menu.is_some());
    right_click_at(&mut vcx, word_sunlight);
    let after_rc = snap(&mut vcx, handle);
    assert!(
        after_rc.lab_menu.is_none(),
        "right-click outside Lab menu must dismiss it"
    );
    assert_eq!(
        after_rc
            .context_menu_items
            .first()
            .map(|r| r.label.as_str()),
        Some("Alternatives for “sunlight”"),
        "right-click through Lab menu must open ContextMenu on clicked word: {:?}",
        after_rc.context_menu_items
    );
    assert_eq!(after_rc.focus, FocusTarget::Editor);

    // 2. Second right-click on another word retargets directly.
    right_click_at(&mut vcx, word_morning);
    let retargeted = snap(&mut vcx, handle);
    assert_eq!(
        retargeted
            .context_menu_items
            .first()
            .map(|r| r.label.as_str()),
        Some("Alternatives for “Morning”"),
    );

    // 3. Scrolling closes the context menu cleanly.
    vcx.simulate_event(ScrollEvent {
        position: point(px(40.0), px(120.0)),
        delta: ScrollDelta::Pixels(point(px(0.0), px(-36.0))),
        ..Default::default()
    });
    vcx.run_until_parked();
    assert_eq!(
        snap(&mut vcx, handle).overlay,
        ActiveOverlay::None,
        "scrolling outside ContextMenu must dismiss it"
    );

    // 4. Open again, left-click outside in empty margin -> closes menu and keeps Editor focus.
    right_click_at(&mut vcx, word_sunlight);
    assert!(matches!(
        snap(&mut vcx, handle).overlay,
        ActiveOverlay::ContextMenu { .. }
    ));
    click_at(&mut vcx, point(px(24.0), px(120.0)), 1, Modifiers::none());
    let after_left = snap(&mut vcx, handle);
    assert_eq!(after_left.overlay, ActiveOverlay::None);
    assert_eq!(
        after_left.focus,
        FocusTarget::Editor,
        "dismissing ContextMenu by left-clicking outside must leave focus on Editor"
    );

    // 5. Read Mode toggle updates persisted `Prefs::read_mode` and round-trips through JSON.
    assert!(Prefs::default().read_mode);
    vcx.simulate_keystrokes("cmd-shift-r");
    let read_on_prefs = handle
        .read_with(&vcx, |ws, _| test_support::workspace_prefs(ws))
        .unwrap();
    assert!(
        read_on_prefs.read_mode,
        "entering Read Mode must persist read_mode=true"
    );
    vcx.simulate_keystrokes("cmd-shift-r");
    let read_off_prefs = handle
        .read_with(&vcx, |ws, _| test_support::workspace_prefs(ws))
        .unwrap();
    assert!(
        !read_off_prefs.read_mode,
        "exiting Read Mode must persist read_mode=false"
    );
    let roundtrip = Prefs::from_json(&read_off_prefs.to_json()).unwrap();
    assert!(!roundtrip.read_mode);

    // Right-click works immediately after exiting Read Mode.
    right_click_at(&mut vcx, word_sunlight);
    assert!(matches!(
        snap(&mut vcx, handle).overlay,
        ActiveOverlay::ContextMenu { .. }
    ));
}

/// Lab scan choreography: short docs stay strictly within laid-out text bounds, and result
/// delivery transitions Waiting -> FadingBeforeReveal -> Revealing -> FadingOut -> Idle cleanly.
#[gpui::test]
fn lab_scan_choreography_tracks_text_bounds_and_progressively_reveals(cx: &mut TestAppContext) {
    use thoughtbox::lab::{ScanState, WaitingPosition};

    let body = "Actually this first short paragraph really has basically extra filler words.\n\n\
                Perhaps this second short paragraph also has quite a few unnecessary words to cut.";
    let (mut vcx, handle) = open_test_workspace(cx, body);
    let tick_frames = |vcx: &mut VisualTestContext, n: usize| {
        for _ in 0..n {
            advance_ms(vcx, 16);
            handle.update(vcx, |_, w, _| w.refresh()).unwrap();
            vcx.run_until_parked();
        }
    };

    tick_frames(&mut vcx, 3);

    handle
        .update(&mut vcx, |ws, w, cx| {
            test_support::start_lab(
                ws,
                thoughtbox::lab::LabKind::Trim(thoughtbox::lab::TrimLevel::Half),
                w,
                cx,
            );
        })
        .unwrap();
    tick_frames(&mut vcx, 14);

    let bounds = handle
        .read_with(&vcx, test_support::lab_text_bounds)
        .unwrap()
        .expect("editor must measure laid-out text bounds");
    assert!(
        !bounds.has_blocks_above && !bounds.has_blocks_below,
        "short doc must not report off-screen blocks: {bounds:?}"
    );
    assert!(
        bounds.text_bottom < bounds.viewport_bottom - 200.0,
        "short doc text bottom ({}) must sit well above empty viewport bottom ({})",
        bounds.text_bottom,
        bounds.viewport_bottom
    );
    let waiting_state = handle
        .read_with(&vcx, test_support::lab_scan_state)
        .unwrap();
    match waiting_state {
        ScanState::Waiting {
            position: WaitingPosition::Active { beam_y, band, .. },
            ..
        } => {
            assert!(
                band.top >= bounds.text_top - 1.0 && band.bottom <= bounds.text_bottom + 1.0,
                "waiting sweep band {band:?} must stay within text bounds {bounds:?}"
            );
            assert!(
                beam_y >= band.top - 1.0 && beam_y <= band.bottom + 1.0,
                "waiting beam_y={beam_y} must stay inside band {band:?}"
            );
        }
        other => panic!("expected Waiting Active scan state, got {other:?}"),
    }

    // Deliver results -> smooth FadingBeforeReveal -> Revealing -> FadingOut -> Idle.
    handle
        .update(&mut vcx, |ws, _, cx| {
            test_support::deliver_offline_lab(ws, cx);
        })
        .unwrap();
    let after_deliver = handle
        .read_with(&vcx, test_support::lab_scan_state)
        .unwrap();
    assert!(
        matches!(after_deliver, ScanState::FadingBeforeReveal { .. }),
        "result arrival must enter FadingBeforeReveal, got {after_deliver:?}"
    );

    tick_frames(&mut vcx, 16);
    let during_reveal = handle
        .read_with(&vcx, test_support::lab_scan_state)
        .unwrap();
    assert!(
        matches!(during_reveal, ScanState::Revealing { .. }),
        "after ~250ms fade, choreography must enter Revealing, got {during_reveal:?}"
    );

    // Advance into bottom fade-out (~106ms of 240ms), then past fade-out -> cleanly Idle.
    tick_frames(&mut vcx, 70);
    let during_fadeout = handle
        .read_with(&vcx, test_support::lab_scan_state)
        .unwrap();
    assert!(
        matches!(during_fadeout, ScanState::FadingOut { .. }),
        "at bottom of reveal pass, scan must enter FadingOut, got {during_fadeout:?}"
    );
    tick_frames(&mut vcx, 20);
    let settled_state = handle
        .read_with(&vcx, test_support::lab_scan_state)
        .unwrap();
    assert_eq!(
        settled_state,
        ScanState::Idle,
        "after reveal + fade-out, scan must settle cleanly to Idle"
    );
}

/// Scoped Lab scan E2E: selecting ONLY paragraph 3 of a 5-paragraph document keeps both Waiting
/// ping-pong and Revealing strictly inside paragraph 3's vertical bounds (including frame 1!),
/// while switching the menu scope to Whole piece sweeps all 5 paragraphs instead.
#[gpui::test]
fn scoped_lab_scan_stays_strictly_inside_middle_paragraph_and_switches_to_whole_piece(
    cx: &mut TestAppContext,
) {
    use thoughtbox::lab::{
        LabKind, LabScopeChoice, MenuScope, RevealBand, ScanState, TrimLevel, WaitingPosition,
    };

    let p1 =
        "First paragraph opens the essay with actually quite a few extra filler words here today.";
    let p2 = "Second paragraph builds the scene while really basically adding several unnecessary words to read.";
    let p3 = "Actually this third middle paragraph really has basically extra filler words to read. Perhaps this second sentence also adds quite a few unnecessary words to cut cleanly.";
    let p4 = "Fourth paragraph continues the argument with perhaps quite a lot of padding below the selection.";
    let p5 = "Fifth paragraph closes the document with truly extra unnecessary words far below the middle block.";
    let body = format!("{p1}\n\n{p2}\n\n{p3}\n\n{p4}\n\n{p5}");

    let p1_start = body.find(p1).unwrap();
    let p1_range = p1_start..p1_start + p1.len();
    let p3_start = body.find(p3).unwrap();
    let p3_range = p3_start..p3_start + p3.len();
    let p5_start = body.find(p5).unwrap();
    let p5_range = p5_start..p5_start + p5.len();

    let (mut vcx, handle) = open_test_workspace(cx, &body);
    let tick_frames = |vcx: &mut VisualTestContext, n: usize| {
        for _ in 0..n {
            advance_ms(vcx, 16);
            handle.update(vcx, |_, w, _| w.refresh()).unwrap();
            vcx.run_until_parked();
        }
    };
    tick_frames(&mut vcx, 3);

    let (p1_bounds, p3_bounds, p5_bounds) = handle
        .read_with(&vcx, |ws, app_cx| {
            let b1 = test_support::editor_text_bounds(ws, p1_range.clone(), app_cx)
                .expect("paragraph 1 must be laid out");
            let b3 = test_support::editor_text_bounds(ws, p3_range.clone(), app_cx)
                .expect("paragraph 3 must be laid out");
            let b5 = test_support::editor_text_bounds(ws, p5_range.clone(), app_cx)
                .expect("paragraph 5 must be laid out");
            (b1, b3, b5)
        })
        .unwrap();
    assert!(
        f32::from(p3_bounds.top()) > f32::from(p1_bounds.bottom()) + 40.0
            && f32::from(p5_bounds.top()) > f32::from(p3_bounds.bottom()) + 40.0,
        "paragraphs must be well separated vertically: p1={p1_bounds:?}, p3={p3_bounds:?}, p5={p5_bounds:?}"
    );

    // Triple-click paragraph 3 to select ONLY the middle paragraph (>= SCOPED_LAB_MIN_WORDS words).
    click_at(&mut vcx, p3_bounds.center(), 3, Modifiers::none());
    tick_frames(&mut vcx, 2);
    let selected = snap(&mut vcx, handle).selection;
    assert_eq!(
        selected, p3_range,
        "triple-click must select paragraph 3 exactly"
    );

    // Open Lab menu via Cmd+K and verify default Selection scope on paragraph 3.
    vcx.simulate_keystrokes("cmd-k");
    tick_frames(&mut vcx, 2);
    let menu = snap(&mut vcx, handle)
        .lab_menu
        .expect("Cmd+K must open Lab menu");
    assert!(
        matches!(
            &menu.scope,
            MenuScope::Eligible {
                range,
                choice: LabScopeChoice::Selection,
                ..
            } if *range == p3_range
        ),
        "Lab menu must default to Selection scope on paragraph 3, got {:?}",
        menu.scope
    );

    // Trigger Cut in half (`Shift+Tab` selects last trim level, `Return` starts the pass).
    vcx.simulate_keystrokes("shift-tab enter");

    let phase = handle
        .read_with(&vcx, |ws, _| test_support::lab_phase(ws))
        .unwrap();
    assert_eq!(
        phase,
        LabPhase::Reading {
            kind: LabKind::Trim(TrimLevel::Half),
            scope: Some(p3_range.clone()),
        },
        "LabPhase::Reading must carry paragraph 3 scope"
    );

    // Check EVERY frame from frame 1 onward (catches stale whole-doc last_text_bounds on frame 1!).
    let p1_bot = f32::from(p1_bounds.bottom());
    let p3_top = f32::from(p3_bounds.top());
    let p3_bot = f32::from(p3_bounds.bottom());
    let p5_top = f32::from(p5_bounds.top());
    let mut saw_waiting_active = false;
    let mut min_waiting_y = f32::INFINITY;
    let mut max_waiting_y = f32::NEG_INFINITY;
    for frame_idx in 0..90 {
        tick_frames(&mut vcx, 1);
        let tb = handle
            .read_with(&vcx, test_support::lab_text_bounds)
            .unwrap()
            .expect("scoped text bounds must be measured");
        assert!(
            !tb.has_blocks_above && !tb.has_blocks_below,
            "frame {frame_idx}: scoped middle paragraph must not report off-screen blocks: {tb:?}"
        );
        assert!(
            tb.text_top > p1_bot + 20.0 && tb.text_bottom < p5_top - 20.0,
            "frame {frame_idx}: scoped bounds {tb:?} escaped toward p1 ({p1_bot}) or p5 ({p5_top})"
        );
        assert!(
            tb.text_top >= p3_top - 4.0 && tb.text_bottom <= p3_bot + 4.0,
            "frame {frame_idx}: scoped bounds {tb:?} must match paragraph 3 [{p3_top}, {p3_bot}]"
        );
        let st = handle
            .read_with(&vcx, test_support::lab_scan_state)
            .unwrap();
        if let ScanState::Waiting {
            position: WaitingPosition::Active { beam_y, band, .. },
            ..
        } = st
        {
            saw_waiting_active = true;
            min_waiting_y = min_waiting_y.min(beam_y);
            max_waiting_y = max_waiting_y.max(beam_y);
            assert!(
                band.top >= p3_top - 4.0 && band.bottom <= p3_bot + 4.0,
                "frame {frame_idx}: waiting band {band:?} escaped paragraph 3 [{p3_top}, {p3_bot}]"
            );
            assert!(
                beam_y >= p3_top - 4.0 && beam_y <= p3_bot + 4.0,
                "frame {frame_idx}: waiting beam_y={beam_y} escaped paragraph 3 [{p3_top}, {p3_bot}]"
            );
        }
    }
    assert!(saw_waiting_active, "must observe active Waiting beam");
    assert!(
        max_waiting_y - min_waiting_y > 30.0,
        "scoped waiting beam must actively sweep across paragraph 3: min={min_waiting_y}, max={max_waiting_y}"
    );

    // Deliver offline suggestions -> Revealing must stay strictly inside paragraph 3 too.
    handle
        .update(&mut vcx, |ws, _, app_cx| {
            test_support::deliver_offline_lab(ws, app_cx);
        })
        .unwrap();
    let delivered_phase = handle
        .read_with(&vcx, |ws, _| test_support::lab_phase(ws))
        .unwrap();
    assert!(
        matches!(delivered_phase, LabPhase::Proposal(_)),
        "expected Proposal after offline delivery, got {delivered_phase:?}"
    );
    let after_deliver_scan = handle
        .read_with(&vcx, test_support::lab_scan_state)
        .unwrap();
    assert!(
        matches!(after_deliver_scan, ScanState::FadingBeforeReveal { .. }),
        "expected FadingBeforeReveal after delivery, got {after_deliver_scan:?}"
    );
    let mut saw_reveal_locked = false;
    for frame_idx in 0..110 {
        tick_frames(&mut vcx, 1);
        let tb = handle
            .read_with(&vcx, test_support::lab_text_bounds)
            .unwrap()
            .expect("scoped reveal bounds must remain measured");
        assert!(
            tb.text_top >= p3_top - 4.0 && tb.text_bottom <= p3_bot + 4.0,
            "reveal frame {frame_idx}: bounds {tb:?} escaped paragraph 3 [{p3_top}, {p3_bot}]"
        );
        let st = handle
            .read_with(&vcx, test_support::lab_scan_state)
            .unwrap();
        if let ScanState::Revealing {
            band: RevealBand::Locked(band),
            ..
        } = st
        {
            saw_reveal_locked = true;
            assert!(
                band.top >= p3_top - 4.0 && band.bottom <= p3_bot + 4.0,
                "reveal band {band:?} escaped paragraph 3 [{p3_top}, {p3_bot}]"
            );
        }
        if st == ScanState::Idle {
            break;
        }
    }
    assert!(saw_reveal_locked, "must lock RevealBand inside paragraph 3");

    // Dismiss Lab, re-open menu with paragraph 3 still selected, switch to Whole piece -> full doc!
    vcx.simulate_keystrokes("escape");
    tick_frames(&mut vcx, 2);
    vcx.simulate_keystrokes("cmd-k");
    tick_frames(&mut vcx, 2);
    vcx.simulate_keystrokes("right");
    tick_frames(&mut vcx, 1);
    let switched_menu = snap(&mut vcx, handle)
        .lab_menu
        .expect("Lab menu must remain open after switching scope");
    assert_eq!(
        switched_menu.scope.choice(),
        Some(LabScopeChoice::WholePiece),
        "Right arrow must switch scope to Whole piece"
    );
    assert_eq!(switched_menu.scope.chosen_range(), None);

    vcx.simulate_keystrokes("shift-tab enter");
    let whole_phase = handle
        .read_with(&vcx, |ws, _| test_support::lab_phase(ws))
        .unwrap();
    assert_eq!(
        whole_phase,
        LabPhase::Reading {
            kind: LabKind::Trim(TrimLevel::Half),
            scope: None,
        },
        "Whole piece pass must run with scope = None"
    );
    tick_frames(&mut vcx, 6);
    let whole_tb = handle
        .read_with(&vcx, test_support::lab_text_bounds)
        .unwrap()
        .expect("whole-doc bounds must be measured");
    assert!(
        whole_tb.text_top <= p1_bot && whole_tb.text_bottom >= p5_top,
        "Whole piece scan must sweep from paragraph 1 ({p1_bot}) through paragraph 5 ({p5_top}), got {whole_tb:?}"
    );
    let whole_state = handle
        .read_with(&vcx, test_support::lab_scan_state)
        .unwrap();
    match whole_state {
        ScanState::Waiting {
            position: WaitingPosition::Active { band, .. },
            ..
        } => {
            assert!(
                band.top <= p1_bot && band.bottom >= p5_top,
                "Whole piece waiting band {band:?} must cover paragraphs 1..5"
            );
        }
        other => panic!("expected Waiting Active for Whole piece pass, got {other:?}"),
    }
}

// ============================================================================
// Mouse cursor styles: chrome / status bar / margins vs editor prose vs links
// ============================================================================

#[gpui::test]
fn link_hover_shows_pointing_hand_in_edit_and_read_mode_prose_shows_ibeam(cx: &mut TestAppContext) {
    let md = "Read [Thoughtbox](https://example.com) in calm prose.";
    let (mut vcx, handle) = open_test_workspace(cx, md);
    draw_frames(&mut vcx, 2);

    // "Read " = 0..5, "Thoughtbox" = 5..15, " in calm prose." = 15..30
    let (link_pt, prose_pt) = handle
        .read_with(&vcx, |ws, app_cx| {
            let link_b = test_support::editor_text_bounds(ws, 5..15, app_cx)
                .expect("link span must be laid out");
            let prose_b = test_support::editor_text_bounds(ws, 17..25, app_cx)
                .expect("prose span must be laid out");
            (link_b.center(), prose_b.center())
        })
        .unwrap();

    // Hover over link in Edit Mode -> PointingHand (both GPUI window hit-test & EditorView state).
    vcx.simulate_event(gpui::MouseMoveEvent {
        position: link_pt,
        pressed_button: None,
        modifiers: Modifiers::none(),
    });
    draw_frames(&mut vcx, 1);
    let (win_cursor, ed_cursor) = handle
        .update(&mut vcx, |ws, w, app_cx| {
            (
                w.cursor_style_at(link_pt),
                test_support::editor_cursor_style(ws, app_cx),
            )
        })
        .unwrap();
    assert_eq!(
        win_cursor,
        Some(gpui::CursorStyle::PointingHand),
        "hovering inline link in Edit Mode must resolve PointingHand"
    );
    assert_eq!(ed_cursor, gpui::CursorStyle::PointingHand);

    // Move off link onto normal prose -> IBeam.
    vcx.simulate_event(gpui::MouseMoveEvent {
        position: prose_pt,
        pressed_button: None,
        modifiers: Modifiers::none(),
    });
    draw_frames(&mut vcx, 1);
    let (win_cursor, ed_cursor) = handle
        .update(&mut vcx, |ws, w, app_cx| {
            (
                w.cursor_style_at(prose_pt),
                test_support::editor_cursor_style(ws, app_cx),
            )
        })
        .unwrap();
    assert_eq!(
        win_cursor,
        Some(gpui::CursorStyle::IBeam),
        "hovering normal prose must resolve IBeam"
    );
    assert_eq!(ed_cursor, gpui::CursorStyle::IBeam);

    // Enter Read Mode (Ctrl+Shift+R): links remain PointingHand, prose remains IBeam.
    vcx.simulate_keystrokes("cmd-shift-r");
    draw_frames(&mut vcx, 2);
    assert!(snap(&mut vcx, handle).chrome.read_mode);

    vcx.simulate_event(gpui::MouseMoveEvent {
        position: link_pt,
        pressed_button: None,
        modifiers: Modifiers::none(),
    });
    draw_frames(&mut vcx, 1);
    let (read_link_cursor, read_ed_cursor) = handle
        .update(&mut vcx, |ws, w, app_cx| {
            (
                w.cursor_style_at(link_pt),
                test_support::editor_cursor_style(ws, app_cx),
            )
        })
        .unwrap();
    assert_eq!(
        read_link_cursor,
        Some(gpui::CursorStyle::PointingHand),
        "hovering inline link in Read Mode must resolve PointingHand"
    );
    assert_eq!(read_ed_cursor, gpui::CursorStyle::PointingHand);
}

#[gpui::test]
fn chrome_status_bar_and_margins_never_show_ibeam_cursor(cx: &mut TestAppContext) {
    let prefs = Prefs {
        vim_mode: true,
        ..Prefs::default()
    };
    let (mut vcx, handle) = open_test_workspace_with_prefs(cx, &long_document(), prefs);
    handle
        .update(&mut vcx, |ws, _, app_cx| {
            test_support::set_status_message(ws, "Saved draft", app_cx);
        })
        .unwrap();
    draw_frames(&mut vcx, 2);

    let win_w = 1280.0_f32;
    let win_h = 807.0_f32;
    let status_bounds = vcx
        .debug_bounds("status-message")
        .expect("status message must paint");

    let arrow_points: &[(&str, Point<Pixels>)] = &[
        ("titlebar", point(px(win_w * 0.5), px(14.0))),
        ("top chrome strip", point(px(win_w * 0.5), px(34.0))),
        ("left window margin", point(px(24.0), px(win_h * 0.5))),
        (
            "right window margin",
            point(px(win_w - 24.0), px(win_h * 0.5)),
        ),
        (
            "bottom chrome strip",
            point(px(win_w * 0.25), px(win_h - 24.0)),
        ),
        (
            "former open button slot",
            point(px(55.0 + 10.0), px(win_h - 22.0 - 10.0)),
        ),
        (
            "former share button slot",
            point(px(91.0 + 10.0), px(win_h - 22.0 - 10.0)),
        ),
        ("vim mode badge", point(px(16.0 + 24.0), px(70.0 + 10.0))),
        (
            "status message pill",
            point(status_bounds.center().x, status_bounds.center().y),
        ),
    ];

    let pointer_points: &[(&str, Point<Pixels>)] = &[
        ("wordcount", point(px(16.0 + 48.0), px(48.0 + 12.0))),
        ("shortcuts", point(px(win_w - 22.0 - 13.0), px(51.0 + 9.0))),
        ("share", point(px(21.0 + 10.0), px(win_h - 22.0 - 10.0))),
        ("lab", point(px(win_w * 0.5), px(win_h - 13.0 - 13.0))),
        (
            "alternates",
            point(px(win_w * 0.5 + 37.0 + 13.0), px(win_h - 17.0 - 9.0)),
        ),
        (
            "review",
            point(px(win_w - 60.0 - 13.0), px(win_h - 23.0 - 9.0)),
        ),
        (
            "overflow",
            point(px(win_w - 22.0 - 13.0), px(win_h - 23.0 - 9.0)),
        ),
    ];

    handle
        .update(&mut vcx, |_ws, w, _app_cx| {
            for &(label, pos) in arrow_points {
                let style = w.cursor_style_at(pos);
                assert_eq!(
                    style,
                    Some(gpui::CursorStyle::Arrow),
                    "{label} at {pos:?} must show Arrow cursor, got {style:?}"
                );
            }
            for &(label, pos) in pointer_points {
                let style = w.cursor_style_at(pos);
                assert_eq!(
                    style,
                    Some(gpui::CursorStyle::PointingHand),
                    "{label} button at {pos:?} must show PointingHand cursor, got {style:?}"
                );
            }
        })
        .unwrap();
}

/// Multi-block blockwise selections (heading + paragraph, adjacent paragraphs, Cmd+A, and Vim
/// VisualLine across paragraphs) must paint ONE unified selection frame + continuous left rail
/// spanning the full selection — never overlapping per-block frames or mixed inline pills.
#[gpui::test]
fn multi_block_selection_paints_single_unified_frame_without_overlap(cx: &mut TestAppContext) {
    let text = concat!(
        "# My Agentic Coding workflow\n",
        "Late 2026 version\n",
        "\n",
        "Today I'd like to take a look at how that article has aged. I wasn't trying to predict anything, but it's useful to understand the trajectory.\n",
        "You see, ideally you should have a clear picture, at least of the direction things are moving, so you're better prepared for what's to come."
    );
    let (mut vcx, handle) = open_test_workspace(cx, text);
    let initial = snap(&mut vcx, handle);
    assert!(
        initial.visible_lines.len() >= 5,
        "expected heading, subtitle, blank line, and multi-line paragraphs, got {}",
        initial.visible_lines.len()
    );

    let heading_line = initial.visible_lines[0];
    let subtitle_line = initial.visible_lines[1];
    let last_line = *initial.visible_lines.last().unwrap();

    // 1. Triple-click heading and drag down into adjacent subtitle (`DragMode::Line`).
    let heading_pt = point(
        heading_line.origin.x + px(24.0),
        heading_line.origin.y + heading_line.size.height * 0.5,
    );
    let subtitle_pt = point(
        subtitle_line.origin.x + px(24.0),
        subtitle_line.origin.y + subtitle_line.size.height * 0.5,
    );
    vcx.simulate_event(MouseDownEvent {
        position: heading_pt,
        modifiers: Modifiers::none(),
        button: MouseButton::Left,
        click_count: 3,
        first_mouse: false,
    });
    vcx.simulate_mouse_move(subtitle_pt, MouseButton::Left, Modifiers::none());
    vcx.simulate_event(MouseUpEvent {
        position: subtitle_pt,
        modifiers: Modifiers::none(),
        button: MouseButton::Left,
        click_count: 3,
    });
    vcx.run_until_parked();
    advance_ms(&mut vcx, 120);

    let heading_para = snap(&mut vcx, handle);
    assert_eq!(
        heading_para.selection,
        0.."My Agentic Coding workflow\nLate 2026 version".len(),
        "triple-click + drag across heading & subtitle must select both full blocks"
    );
    let bs = heading_para
        .block_selection
        .expect("heading + subtitle full-block selection must paint a unified blockwise frame");
    assert!(
        heading_para.selection_rects.is_empty(),
        "blockwise selection must not mix inline pills: {:?}",
        heading_para.selection_rects
    );
    let pad_y = 5.0_f32;
    let expected_top = f32::from(heading_line.origin.y) - pad_y;
    let expected_bottom = f32::from(subtitle_line.origin.y + subtitle_line.size.height) + pad_y;
    assert!(
        (f32::from(bs.frame.top()) - expected_top).abs() <= 1.0,
        "unified frame top ({:?}) should start {pad_y}px above heading ({expected_top})",
        bs.frame.top()
    );
    assert!(
        (f32::from(bs.frame.bottom()) - expected_bottom).abs() <= 1.0,
        "unified frame bottom ({:?}) should end {pad_y}px below subtitle ({expected_bottom})",
        bs.frame.bottom()
    );
    assert!(
        (f32::from(bs.rail.origin.x) - f32::from(bs.frame.origin.x)).abs() <= 0.5,
        "rail must sit flush on unified frame left edge: rail={:?}, frame={:?}",
        bs.rail,
        bs.frame
    );
    assert!(
        f32::from(bs.rail.size.height) >= f32::from(bs.frame.size.height) - 13.0,
        "rail must span continuously along the unified frame height: rail={:?}, frame={:?}",
        bs.rail,
        bs.frame
    );

    // 2. Cmd+A across all blocks (heading + subtitle + blank + two adjacent paragraphs).
    vcx.simulate_keystrokes("cmd-a");
    vcx.run_until_parked();
    advance_ms(&mut vcx, 120);
    handle
        .update(&mut vcx, |_, w, cx| {
            w.simulate_next_frame(cx);
        })
        .unwrap();
    vcx.run_until_parked();
    let all = snap(&mut vcx, handle);
    let all_bs = all
        .block_selection
        .expect("Cmd+A must paint one unified blockwise frame across the entire document");
    assert!(
        all.selection_rects.is_empty(),
        "Cmd+A must not paint inline pills alongside blockwise frame: {:?}",
        all.selection_rects
    );
    assert!(
        (f32::from(all_bs.frame.top()) - expected_top).abs() <= 1.0
            && (f32::from(all_bs.frame.bottom())
                - (f32::from(last_line.origin.y + last_line.size.height) + pad_y))
                .abs()
                <= 1.0,
        "Cmd+A unified frame {:?} should span from heading top ({expected_top}) to last line bottom ({})",
        all_bs.frame,
        f32::from(last_line.origin.y + last_line.size.height) + pad_y
    );

    // 3. Vim VisualLine across two adjacent blocks paints one unified frame + rail.
    let vim_prefs = Prefs {
        vim_mode: true,
        ..Prefs::default()
    };
    let (mut vcx_vim, handle_vim) = open_test_workspace_with_prefs(
        cx,
        "# Heading line\nAdjacent subtitle\n\nTrailing paragraph.",
        vim_prefs,
    );
    let vim_init = snap(&mut vcx_vim, handle_vim);
    let v_line0 = vim_init.visible_lines[0];
    let v_line1 = vim_init.visible_lines[1];
    vcx_vim.simulate_keystrokes("g g shift-v j");
    vcx_vim.run_until_parked();
    advance_ms(&mut vcx_vim, 120);
    handle_vim
        .update(&mut vcx_vim, |_, w, cx| {
            w.simulate_next_frame(cx);
        })
        .unwrap();
    vcx_vim.run_until_parked();
    let vim_sel = snap(&mut vcx_vim, handle_vim);
    let vim_bs = vim_sel
        .block_selection
        .expect("Vim VisualLine across two blocks must paint one unified blockwise frame");
    assert!(
        vim_sel.selection_rects.is_empty(),
        "Vim VisualLine must not paint inline pills: {:?}",
        vim_sel.selection_rects
    );
    assert!(
        (f32::from(vim_bs.frame.top()) - (f32::from(v_line0.origin.y) - pad_y)).abs() <= 1.0
            && (f32::from(vim_bs.frame.bottom())
                - (f32::from(v_line1.origin.y + v_line1.size.height) + pad_y))
                .abs()
                <= 1.0,
        "Vim VisualLine frame {:?} should span block 0..=1 cleanly",
        vim_bs.frame
    );
}

/// Partial cross-paragraph selections (both start-of-block-1 to mid-block-2 and mid-block-1 to
/// mid-block-2) must paint consistent inline pills across all blocks — NEVER mixing a blockwise
/// frame with inline pills and NEVER overlapping vertically between adjacent blocks.
#[gpui::test]
fn partial_cross_paragraph_selection_uses_consistent_inline_pills_without_overlap(
    cx: &mut TestAppContext,
) {
    let text = concat!(
        "Today I'd like to take a look at how that article has aged. I wasn't trying to predict anything, but it's useful to understand the trajectory.\n",
        "You see, ideally you should have a clear picture, at least of the direction things are moving, so you're better prepared for what's to come."
    );
    let (mut vcx, handle) = open_test_workspace(cx, text);
    let initial = snap(&mut vcx, handle);
    assert!(
        initial.visible_lines.len() >= 4,
        "expected two adjacent wrapped paragraphs (>= 4 visual lines), got {}",
        initial.visible_lines.len()
    );

    let first_row = initial.visible_lines[0];
    // Pick a full-width row inside paragraph 2 (second-to-last row) so x+120px lands mid-line.
    let second_para_row = initial.visible_lines[initial.visible_lines.len() - 2];

    // Case 1: Start of paragraph 1 (offset 0) into middle of paragraph 2.
    // Previously this falsely painted a blockwise frame on paragraph 1 + inline pills on paragraph 2!
    let start_of_para1 = point(
        first_row.origin.x + px(1.0),
        first_row.origin.y + first_row.size.height * 0.5,
    );
    let mid_para2 = point(
        second_para_row.origin.x + px(120.0),
        second_para_row.origin.y + second_para_row.size.height * 0.5,
    );
    click_at(&mut vcx, start_of_para1, 1, Modifiers::none());
    click_at(&mut vcx, mid_para2, 1, Modifiers::shift());

    let start_to_mid = snap(&mut vcx, handle);
    assert_eq!(
        start_to_mid.selection.start, 0,
        "selection must start at offset 0 of paragraph 1 to test the mixed frame/pill regression"
    );
    assert!(
        start_to_mid.markdown[start_to_mid.selection.clone()].contains('\n')
            && start_to_mid.selection.end < start_to_mid.markdown.len(),
        "selection must cross paragraph boundary and stop mid-paragraph 2: {:?}",
        start_to_mid.selection
    );
    assert!(
        start_to_mid.block_selection.is_none(),
        "partial cross-paragraph selection starting at offset 0 must NEVER paint a blockwise frame: {:?}",
        start_to_mid.block_selection
    );
    assert!(
        start_to_mid.selection_rects.len() >= 3,
        "expected inline pill rects across all selected visual lines, got {:?}",
        start_to_mid.selection_rects
    );
    for pair in start_to_mid.selection_rects.windows(2) {
        let gap = f32::from(pair[1].origin.y) - f32::from(pair[0].bottom());
        assert!(
            (-0.01..=1.0).contains(&gap),
            "adjacent-paragraph inline pills must meet flush without vertical overlap or gaps (gap={gap:.2}px: {:?} -> {:?})",
            pair[0],
            pair[1]
        );
    }

    // Case 2: Mid-paragraph 1 to mid-paragraph 2 across adjacent paragraphs.
    let mid_para1 = point(
        first_row.origin.x + px(140.0),
        first_row.origin.y + first_row.size.height * 0.5,
    );
    click_at(&mut vcx, mid_para1, 1, Modifiers::none());
    click_at(&mut vcx, mid_para2, 1, Modifiers::shift());

    let mid_to_mid = snap(&mut vcx, handle);
    assert!(
        mid_to_mid.selection.start > 0
            && mid_to_mid.markdown[mid_to_mid.selection.clone()].contains('\n')
            && mid_to_mid.selection.end < mid_to_mid.markdown.len(),
        "mid-to-mid selection must span across paragraphs: {:?}",
        mid_to_mid.selection
    );
    assert!(
        mid_to_mid.block_selection.is_none(),
        "mid-to-mid cross-paragraph selection must not paint a blockwise frame: {:?}",
        mid_to_mid.block_selection
    );
    assert!(
        mid_to_mid.selection_rects.len() >= 3,
        "expected inline pills for mid-to-mid cross-paragraph selection, got {:?}",
        mid_to_mid.selection_rects
    );
    for pair in mid_to_mid.selection_rects.windows(2) {
        let gap = f32::from(pair[1].origin.y) - f32::from(pair[0].bottom());
        assert!(
            (-0.01..=1.0).contains(&gap),
            "mid-to-mid inline pills must meet flush without vertical overlap or gaps (gap={gap:.2}px: {:?} -> {:?})",
            pair[0],
            pair[1]
        );
    }
}

#[gpui::test]
fn link_hover_tooltip_shows_url_and_hides_on_leave_drag_and_overlay(cx: &mut TestAppContext) {
    let md = "Read [Thoughtbox](https://thoughtbox.app/docs/) in calm prose.";
    let (mut vcx, handle) = open_test_workspace(cx, md);
    draw_frames(&mut vcx, 2);

    assert_eq!(
        snap(&mut vcx, handle).link_tooltip,
        None,
        "link tooltip must be hidden before hovering a link"
    );

    // "Read " = 0..5, "Thoughtbox" = 5..15, " in calm prose." = 15..30
    let (link_b, prose_pt) = handle
        .read_with(&vcx, |ws, app_cx| {
            let link_b = test_support::editor_text_bounds(ws, 5..15, app_cx)
                .expect("link span must be laid out");
            let prose_b = test_support::editor_text_bounds(ws, 17..25, app_cx)
                .expect("prose span must be laid out");
            (link_b, prose_b.center())
        })
        .unwrap();
    let link_pt = link_b.center();

    // Hover over link in Edit Mode -> floating tooltip appears above link.
    vcx.simulate_event(gpui::MouseMoveEvent {
        position: link_pt,
        pressed_button: None,
        modifiers: Modifiers::none(),
    });
    draw_frames(&mut vcx, 2);
    assert_eq!(
        snap(&mut vcx, handle).link_tooltip.as_deref(),
        Some("thoughtbox.app/docs \u{00b7} \u{2318}Click"),
        "hovering an inline link must show formatted URL + Cmd+Click hint"
    );
    let tip_bounds = vcx
        .debug_bounds("link-hover-tip")
        .expect("floating link tooltip element must paint");
    assert!(
        tip_bounds.bottom() <= link_b.top(),
        "link tooltip ({tip_bounds:?}) must float cleanly above link bounds ({link_b:?})"
    );

    // Holding Cmd while hovering keeps tooltip visible and PointingHand active.
    vcx.simulate_event(gpui::MouseMoveEvent {
        position: link_pt,
        pressed_button: None,
        modifiers: Modifiers::command(),
    });
    draw_frames(&mut vcx, 1);
    assert_eq!(
        snap(&mut vcx, handle).link_tooltip.as_deref(),
        Some("thoughtbox.app/docs \u{00b7} \u{2318}Click")
    );
    let cmd_cursor = handle
        .update(&mut vcx, |_ws, w, _| w.cursor_style_at(link_pt))
        .unwrap();
    assert_eq!(cmd_cursor, Some(gpui::CursorStyle::PointingHand));

    // Move off link onto normal prose -> tooltip hides.
    vcx.simulate_event(gpui::MouseMoveEvent {
        position: prose_pt,
        pressed_button: None,
        modifiers: Modifiers::none(),
    });
    draw_frames(&mut vcx, 2);
    assert_eq!(
        snap(&mut vcx, handle).link_tooltip,
        None,
        "moving pointer off link onto prose must hide link tooltip"
    );
    assert!(vcx.debug_bounds("link-hover-tip").is_none());

    // Enter Read Mode (Ctrl+Shift+R): link hover tooltip still works.
    vcx.simulate_keystrokes("cmd-shift-r");
    draw_frames(&mut vcx, 2);
    assert!(snap(&mut vcx, handle).chrome.read_mode);
    vcx.simulate_event(gpui::MouseMoveEvent {
        position: link_pt,
        pressed_button: None,
        modifiers: Modifiers::none(),
    });
    draw_frames(&mut vcx, 2);
    assert_eq!(
        snap(&mut vcx, handle).link_tooltip.as_deref(),
        Some("thoughtbox.app/docs \u{00b7} \u{2318}Click"),
        "hovering an inline link in Read Mode must still show the URL tooltip"
    );

    // Exit Read Mode, then open Command Palette -> overlay suppresses link tooltip.
    vcx.simulate_keystrokes("cmd-shift-r");
    draw_frames(&mut vcx, 2);
    vcx.simulate_event(gpui::MouseMoveEvent {
        position: link_pt,
        pressed_button: None,
        modifiers: Modifiers::none(),
    });
    draw_frames(&mut vcx, 1);
    assert!(snap(&mut vcx, handle).link_tooltip.is_some());

    vcx.simulate_keystrokes("cmd-p");
    draw_frames(&mut vcx, 2);
    assert_eq!(
        snap(&mut vcx, handle).link_tooltip,
        None,
        "opening an overlay must suppress the link tooltip"
    );
    vcx.simulate_keystrokes("escape");
    draw_frames(&mut vcx, 2);

    // Starting a plain click / drag clears the link tooltip.
    vcx.simulate_event(gpui::MouseMoveEvent {
        position: link_pt,
        pressed_button: None,
        modifiers: Modifiers::none(),
    });
    draw_frames(&mut vcx, 1);
    assert!(snap(&mut vcx, handle).link_tooltip.is_some());
    vcx.simulate_event(MouseDownEvent {
        button: MouseButton::Left,
        position: link_pt,
        modifiers: Modifiers::none(),
        click_count: 1,
        first_mouse: false,
    });
    vcx.simulate_event(MouseUpEvent {
        button: MouseButton::Left,
        position: link_pt,
        modifiers: Modifiers::none(),
        click_count: 1,
    });
    draw_frames(&mut vcx, 1);
    assert_eq!(
        snap(&mut vcx, handle).link_tooltip,
        None,
        "mouse down / drag start on link must hide the link tooltip"
    );
}

#[gpui::test]
fn cmd_click_on_link_opens_url_in_edit_and_read_mode_plain_click_does_not(cx: &mut TestAppContext) {
    let md = "Read [Thoughtbox](https://thoughtbox.app/guide) in calm prose.";
    let (mut vcx, handle) = open_test_workspace(cx, md);
    draw_frames(&mut vcx, 2);

    let (link_pt, read_word_pt) = handle
        .read_with(&vcx, |ws, app_cx| {
            let link_b = test_support::editor_text_bounds(ws, 5..15, app_cx)
                .expect("link span must be laid out");
            let read_b = test_support::editor_text_bounds(ws, 0..4, app_cx)
                .expect("word span must be laid out");
            (link_b.center(), read_b.center())
        })
        .unwrap();

    // Plain click on inline link places caret normally and does NOT open the URL.
    vcx.simulate_event(MouseDownEvent {
        button: MouseButton::Left,
        position: link_pt,
        modifiers: Modifiers::none(),
        click_count: 1,
        first_mouse: false,
    });
    vcx.simulate_event(MouseUpEvent {
        button: MouseButton::Left,
        position: link_pt,
        modifiers: Modifiers::none(),
        click_count: 1,
    });
    draw_frames(&mut vcx, 1);
    let plain_opens: Vec<_> = recorded_effects(&mut vcx, handle)
        .into_iter()
        .filter(|e| matches!(e, OutsideEffect::OpenUrl(_)))
        .collect();
    assert!(
        plain_opens.is_empty(),
        "plain click on a link must NOT open URL, got {plain_opens:?}"
    );
    let caret_after_plain = snap(&mut vcx, handle).caret;
    assert!(
        (5..=16).contains(&caret_after_plain),
        "plain click on link must place caret inside the link text, got {caret_after_plain}"
    );

    // Double-click "Read" so we have an active selection (0..4) before Cmd+Click.
    vcx.simulate_event(MouseDownEvent {
        button: MouseButton::Left,
        position: read_word_pt,
        modifiers: Modifiers::none(),
        click_count: 2,
        first_mouse: false,
    });
    vcx.simulate_event(MouseUpEvent {
        button: MouseButton::Left,
        position: read_word_pt,
        modifiers: Modifiers::none(),
        click_count: 2,
    });
    draw_frames(&mut vcx, 1);
    let sel_before = snap(&mut vcx, handle).selection;
    assert_eq!(sel_before, 0..4, "precondition: 'Read' should be selected");

    // Cmd+Click on inline link in Edit Mode opens URL without clobbering selection or text.
    vcx.simulate_event(MouseDownEvent {
        button: MouseButton::Left,
        position: link_pt,
        modifiers: Modifiers::command(),
        click_count: 1,
        first_mouse: false,
    });
    vcx.simulate_event(MouseUpEvent {
        button: MouseButton::Left,
        position: link_pt,
        modifiers: Modifiers::command(),
        click_count: 1,
    });
    draw_frames(&mut vcx, 1);
    let opens_after_edit: Vec<_> = recorded_effects(&mut vcx, handle)
        .into_iter()
        .filter(|e| matches!(e, OutsideEffect::OpenUrl(_)))
        .collect();
    assert_eq!(
        opens_after_edit,
        vec![OutsideEffect::OpenUrl(
            "https://thoughtbox.app/guide".to_string()
        )],
        "Cmd+Click on inline link in Edit Mode must open exact href via effects port"
    );
    let after_edit = snap(&mut vcx, handle);
    assert_eq!(after_edit.markdown, md, "Cmd+Click must not edit document");
    assert_eq!(
        after_edit.selection, sel_before,
        "Cmd+Click must not clobber existing selection"
    );

    // Switch to Read Mode (Ctrl+Shift+R) and Cmd+Click again -> opens URL again.
    vcx.simulate_keystrokes("cmd-shift-r");
    draw_frames(&mut vcx, 2);
    assert!(snap(&mut vcx, handle).chrome.read_mode);
    vcx.simulate_event(MouseDownEvent {
        button: MouseButton::Left,
        position: link_pt,
        modifiers: Modifiers::command(),
        click_count: 1,
        first_mouse: false,
    });
    vcx.simulate_event(MouseUpEvent {
        button: MouseButton::Left,
        position: link_pt,
        modifiers: Modifiers::command(),
        click_count: 1,
    });
    draw_frames(&mut vcx, 1);
    let opens_after_read: Vec<_> = recorded_effects(&mut vcx, handle)
        .into_iter()
        .filter(|e| matches!(e, OutsideEffect::OpenUrl(_)))
        .collect();
    assert_eq!(
        opens_after_read.len(),
        2,
        "Cmd+Click on inline link in Read Mode must also open exact href, got {opens_after_read:?}"
    );
    assert_eq!(
        opens_after_read[1],
        OutsideEffect::OpenUrl("https://thoughtbox.app/guide".to_string())
    );
    assert_eq!(snap(&mut vcx, handle).markdown, md);
}

#[gpui::test]
fn vim_ctrl_u_and_ctrl_d_smooth_scroll_and_export_routing(cx: &mut TestAppContext) {
    let vim_prefs = Prefs {
        vim_mode: true,
        ..Prefs::default()
    };
    let (mut vcx, handle) = open_test_workspace_with_prefs(cx, &long_document(), vim_prefs);
    vcx.simulate_keystrokes("escape g g");
    vcx.run_until_parked();
    assert!(snap(&mut vcx, handle).editor_scroll_y.abs() < 1.0);

    // Ctrl+D in Vim Normal starts smooth half-page scroll and settles without opening any overlay.
    vcx.simulate_keystrokes("ctrl-d");
    vcx.run_until_parked();
    let mid_down = snap(&mut vcx, handle);
    assert_eq!(mid_down.overlay, ActiveOverlay::None);
    assert!(
        mid_down.smooth_scroll_active,
        "Ctrl+D must start smooth half-page scroll animation"
    );
    // Mid-tween frame (~48 ms) should be smoothly part-way down.
    for _ in 0..3 {
        advance_ms(&mut vcx, 16);
        handle
            .update(&mut vcx, |_, w, _| w.refresh())
            .expect("refresh");
        vcx.run_until_parked();
    }
    let partway_down = snap(&mut vcx, handle).editor_scroll_y;
    for _ in 0..12 {
        advance_ms(&mut vcx, 16);
        handle
            .update(&mut vcx, |_, w, _| w.refresh())
            .expect("refresh");
        vcx.run_until_parked();
    }
    let settled_down = snap(&mut vcx, handle);
    assert!(
        !settled_down.smooth_scroll_active,
        "Ctrl+D smooth scroll must settle cleanly"
    );
    assert!(
        partway_down > 10.0 && partway_down < settled_down.editor_scroll_y,
        "Ctrl+D must animate smoothly across frames (mid={partway_down}, final={})",
        settled_down.editor_scroll_y
    );
    assert!(
        settled_down.editor_scroll_y > 100.0,
        "Ctrl+D must scroll down roughly half a viewport, got {}",
        settled_down.editor_scroll_y
    );

    // Ctrl+U in Vim Normal scrolls half-page UP (does NOT open Export!) and settles cleanly.
    vcx.simulate_keystrokes("ctrl-u");
    vcx.run_until_parked();
    let mid_up = snap(&mut vcx, handle);
    assert_eq!(
        mid_up.overlay,
        ActiveOverlay::None,
        "Ctrl+U in Vim Normal must NOT open Export overlay"
    );
    assert!(
        mid_up.smooth_scroll_active,
        "Ctrl+U must start smooth half-page scroll animation"
    );
    for _ in 0..16 {
        advance_ms(&mut vcx, 16);
        handle
            .update(&mut vcx, |_, w, _| w.refresh())
            .expect("refresh");
        vcx.run_until_parked();
    }
    let settled_up = snap(&mut vcx, handle);
    assert!(
        !settled_up.smooth_scroll_active,
        "Ctrl+U smooth scroll must settle cleanly"
    );
    assert!(
        settled_up.editor_scroll_y < settled_down.editor_scroll_y - 80.0,
        "Ctrl+U must scroll back up (was {}, now {})",
        settled_down.editor_scroll_y,
        settled_up.editor_scroll_y
    );

    // Export (Cmd+Shift+E) works cleanly in Vim Insert without colliding with Ctrl+U.
    vcx.simulate_keystrokes("i");
    vcx.run_until_parked();
    assert_eq!(
        snap(&mut vcx, handle).chrome.vim_badge.as_deref(),
        Some("INSERT")
    );
    vcx.simulate_keystrokes("cmd-shift-e");
    vcx.run_until_parked();
    assert!(
        matches!(snap(&mut vcx, handle).overlay, ActiveOverlay::Source(_)),
        "Cmd+Shift+E in Vim Insert must open Export"
    );

    // Export (Cmd+Shift+E) with Vim OFF also opens Export, while Ctrl+U does not.
    let (mut vcx_off, handle_off) = open_test_workspace(cx, "Plain draft");
    vcx_off.simulate_keystrokes("ctrl-u");
    vcx_off.run_until_parked();
    assert_eq!(
        snap(&mut vcx_off, handle_off).overlay,
        ActiveOverlay::None,
        "Ctrl+U must no longer open Export"
    );
    vcx_off.simulate_keystrokes("cmd-shift-e");
    vcx_off.run_until_parked();
    assert!(
        matches!(
            snap(&mut vcx_off, handle_off).overlay,
            ActiveOverlay::Source(_)
        ),
        "Cmd+Shift+E with Vim OFF must open Export"
    );
}

#[gpui::test]
fn vim_motions_never_emit_edited_or_cancel_active_lab_scan(cx: &mut TestAppContext) {
    let vim_prefs = Prefs {
        vim_mode: true,
        ..Prefs::default()
    };
    let (mut vcx, handle) = open_test_workspace_with_prefs(
        cx,
        "First line of prose.\n\nSecond line of prose.",
        vim_prefs,
    );
    vcx.simulate_keystrokes("g g");
    vcx.run_until_parked();

    handle
        .update(&mut vcx, |ws, w, cx| {
            test_support::start_lab(ws, thoughtbox::lab::LabKind::Filler, w, cx);
        })
        .expect("window open");
    draw_frames(&mut vcx, 2);
    assert!(
        matches!(snap(&mut vcx, handle).lab, LabPhase::Reading { .. }),
        "precondition: Lab scan must be Reading"
    );

    // Motions h/j/k/l and visual toggle must NOT emit Edited or cancel the active Lab scan.
    vcx.simulate_keystrokes("l l j k h v l escape");
    draw_frames(&mut vcx, 2);
    assert!(
        matches!(snap(&mut vcx, handle).lab, LabPhase::Reading { .. }),
        "Vim motions must never abort an active Lab scan"
    );

    // An actual edit (`x`) DOES cancel the active Lab scan.
    vcx.simulate_keystrokes("x");
    draw_frames(&mut vcx, 2);
    assert_eq!(
        snap(&mut vcx, handle).lab,
        LabPhase::Closed,
        "actual edit must cancel the active Lab scan"
    );
}

#[gpui::test]
fn vim_yank_and_cmd_c_write_clipboard_and_trigger_visual_yank_flash(cx: &mut TestAppContext) {
    let vim_prefs = Prefs {
        vim_mode: true,
        ..Prefs::default()
    };
    let (mut vcx, handle) =
        open_test_workspace_with_prefs(cx, "alpha beta\ngamma delta", vim_prefs);
    vcx.simulate_keystrokes("g g");
    draw_frames(&mut vcx, 2);

    // 1. `yy` writes line to clipboard and triggers yank flash that settles cleanly.
    vcx.simulate_keystrokes("y y");
    vcx.run_until_parked();
    assert_eq!(
        vcx.read_from_clipboard().and_then(|c| c.text()),
        Some("alpha beta".to_string())
    );
    assert!(
        snap(&mut vcx, handle).yank_flash_active,
        "yy must activate visual yank flash"
    );
    for _ in 0..18 {
        advance_ms(&mut vcx, 16);
    }
    assert!(
        !snap(&mut vcx, handle).yank_flash_active,
        "yy visual yank flash must settle cleanly"
    );

    // 2. `yw` writes word to clipboard and triggers yank flash.
    vcx.simulate_keystrokes("y w");
    vcx.run_until_parked();
    assert_eq!(
        vcx.read_from_clipboard().and_then(|c| c.text()),
        Some("alpha ".to_string())
    );
    assert!(
        snap(&mut vcx, handle).yank_flash_active,
        "yw must activate visual yank flash"
    );
    for _ in 0..18 {
        advance_ms(&mut vcx, 16);
    }
    assert!(!snap(&mut vcx, handle).yank_flash_active);

    // 3. Visual `y` writes selection to clipboard and triggers yank flash.
    vcx.simulate_keystrokes("v e y");
    vcx.run_until_parked();
    assert_eq!(
        vcx.read_from_clipboard().and_then(|c| c.text()),
        Some("alpha".to_string())
    );
    assert!(
        snap(&mut vcx, handle).yank_flash_active,
        "Visual y must activate visual yank flash"
    );
    for _ in 0..18 {
        advance_ms(&mut vcx, 16);
    }
    assert!(!snap(&mut vcx, handle).yank_flash_active);

    // 4. `Cmd+C` in Visual mode copies selection to clipboard and triggers yank flash.
    vcx.simulate_keystrokes("w v e cmd-c");
    vcx.run_until_parked();
    assert_eq!(
        vcx.read_from_clipboard().and_then(|c| c.text()),
        Some("beta".to_string())
    );
    assert!(
        snap(&mut vcx, handle).yank_flash_active,
        "Cmd+C in Vim Visual must activate visual yank flash"
    );
    for _ in 0..18 {
        advance_ms(&mut vcx, 16);
    }
    assert!(!snap(&mut vcx, handle).yank_flash_active);
}

#[gpui::test]
fn vim_escape_and_insert_np_priority_with_lab_alternatives_and_gd(cx: &mut TestAppContext) {
    let vim_prefs = Prefs {
        vim_mode: true,
        ..Prefs::default()
    };
    let (mut vcx, handle) = open_test_workspace_with_prefs(
        cx,
        "This draft is really basically just a test.\n\n",
        vim_prefs,
    );
    vcx.simulate_keystrokes("g g");
    draw_frames(&mut vcx, 2);

    handle
        .update(&mut vcx, |ws, w, cx| {
            test_support::start_lab(ws, thoughtbox::lab::LabKind::Filler, w, cx);
            test_support::deliver_offline_lab(ws, cx);
        })
        .expect("window open");
    draw_frames(&mut vcx, 3);
    assert!(matches!(snap(&mut vcx, handle).lab, LabPhase::Proposal(_)));

    // 1. Esc in Vim Insert exits Insert to Normal WITHOUT closing Lab Proposal.
    vcx.simulate_keystrokes("i");
    draw_frames(&mut vcx, 2);
    assert_eq!(
        snap(&mut vcx, handle).chrome.vim_badge.as_deref(),
        Some("INSERT")
    );
    vcx.simulate_keystrokes("escape");
    draw_frames(&mut vcx, 2);
    let after_insert_esc = snap(&mut vcx, handle);
    assert_eq!(after_insert_esc.chrome.vim_badge.as_deref(), Some("NORMAL"));
    assert!(
        matches!(after_insert_esc.lab, LabPhase::Proposal(_)),
        "Esc from Vim Insert must NOT dismiss Lab"
    );

    // 2. Esc in Vim Visual exits Visual to Normal WITHOUT closing Lab Proposal.
    vcx.simulate_keystrokes("v l escape");
    draw_frames(&mut vcx, 2);
    let after_visual_esc = snap(&mut vcx, handle);
    assert_eq!(after_visual_esc.chrome.vim_badge.as_deref(), Some("NORMAL"));
    assert!(
        matches!(after_visual_esc.lab, LabPhase::Proposal(_)),
        "Esc from Vim Visual must NOT dismiss Lab"
    );

    // 3. Esc with pending operator (`d`) clears pending WITHOUT closing Lab Proposal.
    vcx.simulate_keystrokes("d");
    draw_frames(&mut vcx, 1);
    assert_eq!(
        snap(&mut vcx, handle).chrome.vim_badge.as_deref(),
        Some("NORMAL · d")
    );
    vcx.simulate_keystrokes("escape");
    draw_frames(&mut vcx, 2);
    let after_pending_esc = snap(&mut vcx, handle);
    assert_eq!(
        after_pending_esc.chrome.vim_badge.as_deref(),
        Some("NORMAL")
    );
    assert!(
        matches!(after_pending_esc.lab, LabPhase::Proposal(_)),
        "Esc with pending op must NOT dismiss Lab"
    );

    // 4. Plain `n`/`p` in Vim Insert types 'n'/'p' while Lab Proposal is open (never enters Walking).
    vcx.simulate_keystrokes("0 i");
    draw_frames(&mut vcx, 1);
    vcx.simulate_keystrokes("n");
    vcx.simulate_keystrokes("p");
    draw_frames(&mut vcx, 2);
    let after_np = snap(&mut vcx, handle);
    assert!(
        after_np.markdown.starts_with("npThis draft"),
        "n/p in Vim Insert must type into the editor instead of starting Lab walk, got {:?}",
        after_np.markdown
    );
    assert!(
        !matches!(after_np.lab, LabPhase::Walking { .. }),
        "n/p in Vim Insert must never enter Lab Walking"
    );

    // 5. Alternatives open + focus in editor + Insert mode: 1st Esc closes Alternatives before Insert->Normal.
    vcx.simulate_keystrokes("escape");
    draw_frames(&mut vcx, 2);
    vcx.simulate_keystrokes("cmd-shift-a");
    draw_frames(&mut vcx, 3);
    assert!(snap(&mut vcx, handle).left_drawer.is_some());
    // Focus Editor programmatically while Alternatives stays open, then enter Insert.
    handle
        .update(&mut vcx, |ws, w, app_cx| {
            ws.focus_editor_for_test(w, app_cx);
        })
        .expect("focus editor");
    draw_frames(&mut vcx, 2);
    assert_eq!(snap(&mut vcx, handle).focus, FocusTarget::Editor);
    assert!(snap(&mut vcx, handle).left_drawer.is_some());
    vcx.simulate_keystrokes("i");
    draw_frames(&mut vcx, 1);
    assert_eq!(
        snap(&mut vcx, handle).chrome.vim_badge.as_deref(),
        Some("INSERT")
    );
    vcx.simulate_keystrokes("escape");
    draw_frames(&mut vcx, 2);
    let after_alt_esc = snap(&mut vcx, handle);
    assert!(
        after_alt_esc.left_drawer.is_none(),
        "1st Esc with Alternatives open and editor focused must close Alternatives"
    );
    assert_eq!(
        after_alt_esc.chrome.vim_badge.as_deref(),
        Some("INSERT"),
        "1st Esc must close Alternatives BEFORE exiting Vim Insert mode"
    );

    // 6. `gd` on an inline link opens the URL via effects port.
    let (mut vcx_link, handle_link) = open_test_workspace_with_prefs(
        cx,
        "Read the [guide](https://thoughtbox.app/guide) now.",
        Prefs {
            vim_mode: true,
            ..Prefs::default()
        },
    );
    vcx_link.simulate_keystrokes("g g w w g d");
    draw_frames(&mut vcx_link, 2);
    let opens: Vec<_> = recorded_effects(&mut vcx_link, handle_link)
        .into_iter()
        .filter(|e| matches!(e, OutsideEffect::OpenUrl(_)))
        .collect();
    assert_eq!(
        opens,
        vec![OutsideEffect::OpenUrl(
            "https://thoughtbox.app/guide".to_string()
        )],
        "gd on an inline link must open its href via effects port"
    );
}

#[gpui::test]
fn vim_pending_badge_visual_line_caret_and_replace_char(cx: &mut TestAppContext) {
    let vim_prefs = Prefs {
        vim_mode: true,
        ..Prefs::default()
    };
    let (mut vcx, handle) =
        open_test_workspace_with_prefs(cx, "hello world\nsecond line", vim_prefs);
    vcx.simulate_keystrokes("g g");
    draw_frames(&mut vcx, 2);

    vcx.simulate_keystrokes("d");
    draw_frames(&mut vcx, 1);
    assert_eq!(
        snap(&mut vcx, handle).chrome.vim_badge.as_deref(),
        Some("NORMAL · d")
    );
    vcx.simulate_keystrokes("escape");
    draw_frames(&mut vcx, 1);
    assert_eq!(
        snap(&mut vcx, handle).chrome.vim_badge.as_deref(),
        Some("NORMAL")
    );

    vcx.simulate_keystrokes("3");
    draw_frames(&mut vcx, 1);
    assert_eq!(
        snap(&mut vcx, handle).chrome.vim_badge.as_deref(),
        Some("NORMAL · 3")
    );
    vcx.simulate_keystrokes("escape");
    draw_frames(&mut vcx, 1);

    // `r<c>` shows `NORMAL · r` while pending and replaces the char under cursor.
    vcx.simulate_keystrokes("r");
    draw_frames(&mut vcx, 1);
    assert_eq!(
        snap(&mut vcx, handle).chrome.vim_badge.as_deref(),
        Some("NORMAL · r")
    );
    vcx.simulate_keystrokes("shift-h");
    draw_frames(&mut vcx, 2);
    let after_r = snap(&mut vcx, handle);
    assert_eq!(after_r.chrome.vim_badge.as_deref(), Some("NORMAL"));
    assert!(
        after_r.markdown.starts_with("Hello world"),
        "rH must replace 'h' with 'H', got {:?}",
        after_r.markdown
    );

    // `V` enters VISUAL LINE with unified block selection and visible block caret.
    vcx.simulate_keystrokes("shift-v");
    draw_frames(&mut vcx, 2);
    let vl = snap(&mut vcx, handle);
    assert_eq!(vl.chrome.vim_badge.as_deref(), Some("VISUAL LINE"));
    assert!(
        vl.block_selection.is_some(),
        "VISUAL LINE must paint a unified block selection frame"
    );
    assert!(
        vl.caret_alpha > 0.5,
        "block caret must stay visible in VISUAL LINE, got alpha {}",
        vl.caret_alpha
    );

    // Visual mode with count shows `VISUAL · 2`.
    vcx.simulate_keystrokes("v 2");
    draw_frames(&mut vcx, 1);
    assert_eq!(
        snap(&mut vcx, handle).chrome.vim_badge.as_deref(),
        Some("VISUAL · 2")
    );
}

#[gpui::test]
fn vim_visual_line_upward_selection_scrolls_without_flicker(cx: &mut TestAppContext) {
    let vim_prefs = Prefs {
        vim_mode: true,
        ..Prefs::default()
    };
    let (mut vcx, handle) = open_test_workspace_with_prefs(cx, &long_document(), vim_prefs);

    // Jump to the bottom of the long multi-paragraph document.
    vcx.simulate_keystrokes("escape shift-g");
    draw_frames(&mut vcx, 3);
    let at_bottom = snap(&mut vcx, handle);
    assert!(
        at_bottom.editor_scroll_y > 200.0,
        "precondition: G must scroll to the bottom of long_document, got scroll_y={}",
        at_bottom.editor_scroll_y
    );

    // Entering VisualLine (None -> Some) starts the 95 ms entrance animation once, then settles.
    vcx.simulate_keystrokes("shift-v");
    draw_frames(&mut vcx, 1);
    let entered_v = snap(&mut vcx, handle);
    assert_eq!(entered_v.chrome.vim_badge.as_deref(), Some("VISUAL LINE"));
    assert!(
        entered_v.block_selection.is_some(),
        "V must paint a unified block selection frame"
    );
    assert!(
        entered_v.selection_animating,
        "entering VisualLine (None -> Some) must start the entrance animation"
    );
    advance_ms(&mut vcx, 120);
    draw_frames(&mut vcx, 1);
    let settled_v = snap(&mut vcx, handle);
    assert!(
        !settled_v.selection_animating,
        "VisualLine entrance animation must settle after > 95ms"
    );

    // Move upward repeatedly with `k`: viewport must scroll UP smoothly with top margin
    // AND `selection_animating` must stay false on every `Some -> Some` step (zero flicker).
    let start_scroll = settled_v.editor_scroll_y;
    let mut prev_caret = settled_v.caret;
    let mut scrolled_up = false;
    for step in 0..35 {
        vcx.simulate_keystrokes("k");
        draw_frames(&mut vcx, 2);
        let s = snap(&mut vcx, handle);
        assert!(
            !s.selection_animating,
            "step {step}: pressing k in VisualLine (Some -> Some) must NOT restart block selection animation"
        );
        assert!(
            s.block_selection.is_some(),
            "step {step}: VisualLine block selection frame must remain visible while scrolling up"
        );
        assert!(
            s.caret < prev_caret,
            "step {step}: active VisualLine cursor must move upward ({} -> {})",
            prev_caret,
            s.caret
        );
        prev_caret = s.caret;
        if s.editor_scroll_y < start_scroll - 1.0 {
            scrolled_up = true;
            assert_caret_inside_margin(&mut vcx, handle, "vim VisualLine k");
        }
    }
    let after_up = snap(&mut vcx, handle);
    assert!(
        scrolled_up && after_up.editor_scroll_y < start_scroll - 150.0,
        "VisualLine upward selection must scroll viewport up (started at {start_scroll}, ended at {})",
        after_up.editor_scroll_y
    );

    // Shrinking selection back down with `j` must also stay settled with zero flicker.
    for step in 0..4 {
        vcx.simulate_keystrokes("j");
        draw_frames(&mut vcx, 1);
        let s = snap(&mut vcx, handle);
        assert!(
            !s.selection_animating,
            "step {step}: pressing j in VisualLine (Some -> Some) must NOT restart block selection animation"
        );
    }

    // Pressing `o` swaps anchor & cursor to the bottom end and scrolls down to reveal it.
    let before_o = snap(&mut vcx, handle);
    vcx.simulate_keystrokes("o");
    draw_frames(&mut vcx, 3);
    let after_o_bottom = snap(&mut vcx, handle);
    assert!(
        !after_o_bottom.selection_animating,
        "pressing o in VisualLine must not restart block selection animation"
    );
    assert!(
        after_o_bottom.caret > before_o.caret,
        "pressing o must move active cursor to the bottom anchor ({} -> {})",
        before_o.caret,
        after_o_bottom.caret
    );
    assert!(
        after_o_bottom.editor_scroll_y > before_o.editor_scroll_y + 100.0,
        "pressing o must scroll viewport to reveal the newly active bottom end ({} -> {})",
        before_o.editor_scroll_y,
        after_o_bottom.editor_scroll_y
    );

    // Pressing `o` again swaps back to the top cursor and scrolls back up to reveal it.
    vcx.simulate_keystrokes("o");
    draw_frames(&mut vcx, 3);
    let after_o_top = snap(&mut vcx, handle);
    assert!(
        after_o_top.caret < after_o_bottom.caret,
        "second o must return active cursor to the top end"
    );
    assert!(
        after_o_top.editor_scroll_y < after_o_bottom.editor_scroll_y - 100.0,
        "second o must scroll viewport back up to reveal the top cursor ({} -> {})",
        after_o_bottom.editor_scroll_y,
        after_o_top.editor_scroll_y
    );
}

#[gpui::test]
fn vim_visual_char_and_shift_up_upward_selection_scroll_viewport(cx: &mut TestAppContext) {
    // 1. Vim Visual (`v`) upward selection from bottom scrolls viewport up with margin.
    let vim_prefs = Prefs {
        vim_mode: true,
        ..Prefs::default()
    };
    let (mut vcx, handle) = open_test_workspace_with_prefs(cx, &long_document(), vim_prefs);
    vcx.simulate_keystrokes("escape shift-g");
    draw_frames(&mut vcx, 3);
    let bottom = snap(&mut vcx, handle);
    assert!(
        bottom.editor_scroll_y > 200.0,
        "precondition: G must scroll to the bottom, got {}",
        bottom.editor_scroll_y
    );

    vcx.simulate_keystrokes("v");
    draw_frames(&mut vcx, 1);
    assert_eq!(
        snap(&mut vcx, handle).chrome.vim_badge.as_deref(),
        Some("VISUAL")
    );

    let mut scrolled_up = false;
    for _ in 0..35 {
        vcx.simulate_keystrokes("k");
        draw_frames(&mut vcx, 2);
        let s = snap(&mut vcx, handle);
        if s.editor_scroll_y < bottom.editor_scroll_y - 1.0 {
            scrolled_up = true;
            assert_caret_inside_margin(&mut vcx, handle, "vim Visual k");
        }
    }
    let after_visual_up = snap(&mut vcx, handle);
    assert!(
        scrolled_up && after_visual_up.editor_scroll_y < bottom.editor_scroll_y - 150.0,
        "Vim Visual upward selection must scroll viewport up ({} -> {})",
        bottom.editor_scroll_y,
        after_visual_up.editor_scroll_y
    );

    // Pressing `o` in charwise Visual also reveals the bottom anchor.
    vcx.simulate_keystrokes("o");
    draw_frames(&mut vcx, 3);
    let after_o = snap(&mut vcx, handle);
    assert!(
        after_o.editor_scroll_y > after_visual_up.editor_scroll_y + 100.0,
        "Visual o must scroll viewport back to reveal the bottom anchor ({} -> {})",
        after_visual_up.editor_scroll_y,
        after_o.editor_scroll_y
    );

    // 2. Non-Vim Shift+Up upward selection from bottom also scrolls viewport up with margin.
    let (mut vcx_std, handle_std) = open_test_workspace(cx, &long_document());
    vcx_std.simulate_keystrokes("cmd-down");
    draw_frames(&mut vcx_std, 3);
    let std_bottom = snap(&mut vcx_std, handle_std);
    assert!(
        std_bottom.editor_scroll_y > 200.0,
        "precondition: Cmd+Down must scroll to the bottom, got {}",
        std_bottom.editor_scroll_y
    );

    let mut std_scrolled_up = false;
    for _ in 0..35 {
        vcx_std.simulate_keystrokes("shift-up");
        draw_frames(&mut vcx_std, 2);
        let s = snap(&mut vcx_std, handle_std);
        if s.editor_scroll_y < std_bottom.editor_scroll_y - 1.0 {
            std_scrolled_up = true;
            assert_caret_inside_margin(&mut vcx_std, handle_std, "Shift+Up");
        }
    }
    let after_shift_up = snap(&mut vcx_std, handle_std);
    assert!(
        std_scrolled_up && after_shift_up.editor_scroll_y < std_bottom.editor_scroll_y - 150.0,
        "non-Vim Shift+Up upward selection must scroll viewport up ({} -> {})",
        std_bottom.editor_scroll_y,
        after_shift_up.editor_scroll_y
    );
}

#[gpui::test]
fn vim_charwise_visual_never_flips_to_block_frame_across_paragraphs_or_blank_lines(
    cx: &mut TestAppContext,
) {
    let text = concat!(
        "Berlin is freezing and grey, a reminder that the year is almost over. It's wild how much day-to-day engineering has shifted since January. Looking back at the piece I wrote about my agentic coding workflow, I'm floored by how fast everything has moved.\n",
        "\n",
        "My goal wasn't to predict the future, just to get a clearer picture of the trajectory."
    );
    let vim_prefs = Prefs {
        vim_mode: true,
        ..Prefs::default()
    };
    let (mut vcx, handle) = open_test_workspace_with_prefs(cx, text, vim_prefs);

    // Anchor at col 0 of paragraph 1 and enter character-wise Visual (`v`).
    vcx.simulate_keystrokes("g g 0 v");
    draw_frames(&mut vcx, 2);
    assert_eq!(
        snap(&mut vcx, handle).chrome.vim_badge.as_deref(),
        Some("VISUAL")
    );

    // Walk across: end of paragraph 1 (`$`), blank line (`j`), paragraph 2 (`j`),
    // very end of paragraph 2 (`$`), one char left (`h`), and back onto final `.` (`l`).
    // None of these may EVER hijack character-wise `v` into a blockwise frame!
    for (label, keys) in [
        ("end of paragraph 1", "$"),
        ("blank line between paragraphs", "j"),
        ("start of paragraph 2", "j"),
        ("end of paragraph 2 (final period)", "$"),
        ("one char before end", "h"),
        ("back onto final period", "l"),
    ] {
        vcx.simulate_keystrokes(keys);
        draw_frames(&mut vcx, 2);
        let s = snap(&mut vcx, handle);
        assert_eq!(
            s.chrome.vim_badge.as_deref(),
            Some("VISUAL"),
            "{label}: must remain in character-wise VISUAL mode"
        );
        assert!(
            s.block_selection.is_none(),
            "{label}: Vim character-wise Visual (`v`) must NEVER flip to a blockwise frame (selection={:?}, block={:?})",
            s.selection,
            s.block_selection
        );
        assert!(
            !s.selection_animating,
            "{label}: staying in inline pills must not trigger selection morph animation"
        );
        assert!(
            !s.selection_rects.is_empty(),
            "{label}: inline selection pills must stay painted across all selected lines"
        );
    }
}

#[gpui::test]
fn selection_mode_morphs_smoothly_between_inline_pills_and_block_frame(cx: &mut TestAppContext) {
    let text = concat!(
        "Berlin is freezing and grey, a reminder that the year is almost over.\n",
        "\n",
        "My goal wasn't to predict the future, just to get a clearer picture of the trajectory."
    );
    let mode_t = |vcx: &mut VisualTestContext, handle: gpui::WindowHandle<Workspace>| -> f32 {
        handle
            .read_with(vcx, |ws, cx| {
                thoughtbox::app::test_support::editor_selection_mode_t(ws, cx)
            })
            .expect("read workspace")
    };
    let render_frame = |vcx: &mut VisualTestContext, handle: gpui::WindowHandle<Workspace>| {
        handle
            .update(vcx, |_, w, cx| {
                w.simulate_next_frame(cx);
            })
            .expect("simulate frame");
        vcx.run_until_parked();
    };

    // 1. Full motion: `v` -> `V` -> `v` morphs smoothly over ~90ms and settles cleanly.
    let vim_prefs = Prefs {
        vim_mode: true,
        motion: thoughtbox::prefs::Motion::Full,
        ..Prefs::default()
    };
    let (mut vcx, handle) = open_test_workspace_with_prefs(cx, text, vim_prefs);

    vcx.simulate_keystrokes("g g 0 v $");
    draw_frames(&mut vcx, 2);
    let in_v = snap(&mut vcx, handle);
    assert!(in_v.block_selection.is_none());
    assert!(!in_v.selection_animating);
    assert!(
        mode_t(&mut vcx, handle) <= 0.001,
        "pure inline Visual mode must settle at selection_mode_t == 0.0"
    );

    // Toggle `v` -> `V`: starts smooth 90ms morph 0.0 -> 1.0.
    vcx.simulate_keystrokes("shift-v");
    draw_frames(&mut vcx, 1);
    let entered_vl = snap(&mut vcx, handle);
    assert_eq!(entered_vl.chrome.vim_badge.as_deref(), Some("VISUAL LINE"));
    assert!(entered_vl.block_selection.is_some());
    assert!(
        entered_vl.selection_animating,
        "switching v -> V must start the inline-to-blockwise morph animation"
    );

    advance_ms(&mut vcx, 12);
    render_frame(&mut vcx, handle);
    let mid_in_t = mode_t(&mut vcx, handle);
    let mid_in = snap(&mut vcx, handle);
    let mid_frame = mid_in
        .block_selection
        .expect("mid-flight v -> V must paint morphing block frame");
    assert!(
        mid_in_t > 0.05 && mid_in_t < 0.98,
        "at 12ms into 90ms EaseOut morph, selection_mode_t must be strictly mid-flight, got {mid_in_t}"
    );
    assert!(mid_in.selection_animating);

    advance_ms(&mut vcx, 95);
    render_frame(&mut vcx, handle);
    let settled_vl = snap(&mut vcx, handle);
    let settled_vl_t = mode_t(&mut vcx, handle);
    let settled_frame = settled_vl
        .block_selection
        .expect("settled VisualLine must paint full block frame");
    assert!(
        settled_frame.frame.size.width > mid_frame.frame.size.width,
        "block frame width must breathe smoothly outward from mid-morph ({:?}) to settled ({:?})",
        mid_frame.frame.size.width,
        settled_frame.frame.size.width
    );
    assert!(
        !settled_vl.selection_animating && (settled_vl_t - 1.0).abs() < 1e-4,
        "after >90ms, v -> V morph must settle at 1.0 with zero frames wasted (anim={}, t={settled_vl_t})",
        settled_vl.selection_animating
    );

    // Toggle `V` -> `v`: starts smooth 90ms morph 1.0 -> 0.0 back into inline pills.
    vcx.simulate_keystrokes("v");
    draw_frames(&mut vcx, 1);
    let back_to_v = snap(&mut vcx, handle);
    assert_eq!(back_to_v.chrome.vim_badge.as_deref(), Some("VISUAL"));
    assert!(back_to_v.block_selection.is_none());
    assert!(
        back_to_v.selection_animating,
        "switching V -> v must smoothly morph back to inline pills instead of 1-frame snapping"
    );

    advance_ms(&mut vcx, 12);
    render_frame(&mut vcx, handle);
    let mid_out_t = mode_t(&mut vcx, handle);
    assert!(
        mid_out_t > 0.02 && mid_out_t < 0.95,
        "at 12ms into 90ms V -> v morph, selection_mode_t must be strictly mid-flight, got {mid_out_t}"
    );

    advance_ms(&mut vcx, 95);
    render_frame(&mut vcx, handle);
    let settled_v = snap(&mut vcx, handle);
    let settled_v_t = mode_t(&mut vcx, handle);
    assert!(
        !settled_v.selection_animating && settled_v_t.abs() < 1e-4,
        "after >90ms, V -> v morph must settle at 0.0 (anim={}, t={settled_v_t})",
        settled_v.selection_animating
    );

    // 2. Reduced motion: `v` -> `V` -> `v` settles instantaneously with zero animation frames.
    let reduced_prefs = Prefs {
        vim_mode: true,
        motion: thoughtbox::prefs::Motion::Reduced,
        ..Prefs::default()
    };
    let (mut vcx_r, handle_r) = open_test_workspace_with_prefs(cx, text, reduced_prefs);
    vcx_r.simulate_keystrokes("g g 0 v $");
    draw_frames(&mut vcx_r, 1);
    assert!(!snap(&mut vcx_r, handle_r).selection_animating);
    assert!(mode_t(&mut vcx_r, handle_r).abs() < 1e-4);

    vcx_r.simulate_keystrokes("shift-v");
    draw_frames(&mut vcx_r, 1);
    let r_vl = snap(&mut vcx_r, handle_r);
    assert!(r_vl.block_selection.is_some());
    assert!(
        !r_vl.selection_animating && (mode_t(&mut vcx_r, handle_r) - 1.0).abs() < 1e-4,
        "Motion::Reduced must settle v -> V immediately without animating"
    );

    vcx_r.simulate_keystrokes("v");
    draw_frames(&mut vcx_r, 1);
    let r_v = snap(&mut vcx_r, handle_r);
    assert!(r_v.block_selection.is_none());
    assert!(
        !r_v.selection_animating && mode_t(&mut vcx_r, handle_r).abs() < 1e-4,
        "Motion::Reduced must settle V -> v immediately without animating"
    );
}

#[gpui::test]
fn cmd_v_pastes_markdown_as_formatted_blocks_with_single_step_undo(cx: &mut TestAppContext) {
    let (mut vcx, handle) = open_test_workspace(cx, "");
    let md = "# Welcome\n\nWrite with **bold**, *italic*, and [Thoughtbox](https://example.com).";
    vcx.write_to_clipboard(gpui::ClipboardItem::new_string(md.to_string()));
    vcx.simulate_keystrokes("cmd-v");
    draw_frames(&mut vcx, 1);

    let after_paste = snap(&mut vcx, handle);
    assert_eq!(
        after_paste.markdown, md,
        "Cmd+V must parse Markdown into real heading, emphasis, and link runs (not escaped raw tags)"
    );
    assert!(
        after_paste.visible_lines.len() >= 3,
        "expected heading, blank, and body lines rendered, got {}",
        after_paste.visible_lines.len()
    );
    assert!(
        after_paste.visible_lines[0].size.height > after_paste.visible_lines[2].size.height,
        "H1 heading must render taller than body paragraph (h1={:?}, body={:?})",
        after_paste.visible_lines[0].size.height,
        after_paste.visible_lines[2].size.height
    );

    // Single Cmd+Z undoes the entire rich Markdown paste atomically.
    vcx.simulate_keystrokes("cmd-z");
    draw_frames(&mut vcx, 1);
    assert_eq!(
        snap(&mut vcx, handle).markdown,
        "",
        "one Cmd+Z must undo the entire pasted Markdown block atomically"
    );
}

#[gpui::test]
fn cmd_v_pastes_rich_html_and_falls_through_vscode_monospace_html(cx: &mut TestAppContext) {
    let (mut vcx, handle) = open_test_workspace(cx, "");
    let html = r#"<html><head><style>body{color:red}</style></head><body><h2>From Browser</h2><p>Read <strong>clearly</strong> with <em>style</em> and <a href="https://example.com">links</a>.</p></body></html>"#;
    let entry = gpui::ClipboardEntry::String(
        gpui::ClipboardString::new("From Browser\nRead clearly with style and links.".into())
            .with_html(html.into()),
    );
    vcx.write_to_clipboard(gpui::ClipboardItem::from(entry));
    vcx.simulate_keystrokes("cmd-v");
    draw_frames(&mut vcx, 1);

    let pasted = snap(&mut vcx, handle);
    assert_eq!(
        pasted.markdown,
        "## From Browser\n\nRead **clearly** with *style* and [links](https://example.com)."
    );

    // Single Cmd+Z undoes rich HTML paste cleanly.
    vcx.simulate_keystrokes("cmd-z");
    draw_frames(&mut vcx, 1);
    assert_eq!(snap(&mut vcx, handle).markdown, "");

    // VS Code syntax-highlighted monospace HTML carrying Markdown falls through to Markdown.
    let vscode_html = r#"<div style="font-family: Menlo, Monaco, monospace; white-space: pre;"><div><span style="color:#569cd6;font-weight:bold;"># Editor Heading</span></div><div><span>Use **bold** text</span></div></div>"#;
    let vscode_plain = "# Editor Heading\n\nUse **bold** text";
    let entry = gpui::ClipboardEntry::String(
        gpui::ClipboardString::new(vscode_plain.into()).with_html(vscode_html.into()),
    );
    vcx.write_to_clipboard(gpui::ClipboardItem::from(entry));
    vcx.simulate_keystrokes("cmd-v");
    draw_frames(&mut vcx, 1);
    assert_eq!(snap(&mut vcx, handle).markdown, vscode_plain);
}

#[gpui::test]
fn cmd_shift_v_pastes_literal_raw_text_without_markdown_conversion(cx: &mut TestAppContext) {
    let (mut vcx, handle) = open_test_workspace(cx, "");
    let raw = "# Literal Heading\n\n**not bold** and [raw](https://example.com)";
    vcx.write_to_clipboard(gpui::ClipboardItem::new_string(raw.to_string()));
    vcx.simulate_keystrokes("cmd-shift-v");
    draw_frames(&mut vcx, 1);

    let after = snap(&mut vcx, handle);
    assert!(
        after.markdown.starts_with("\\# Literal Heading"),
        "Cmd+Shift+V must paste literal `#` text instead of converting to a heading, got: {:?}",
        after.markdown
    );
    assert!(
        after.markdown.contains("\\*\\*not bold\\*\\*"),
        "Cmd+Shift+V must paste literal `**` markers without bolding, got: {:?}",
        after.markdown
    );
    assert!(
        after.visible_lines.len() >= 3
            && (after.visible_lines[0].size.height - after.visible_lines[2].size.height).abs()
                < px(1.0),
        "plain-pasted `#` line must render at normal body height, not heading height"
    );

    vcx.simulate_keystrokes("cmd-z");
    draw_frames(&mut vcx, 1);
    assert_eq!(snap(&mut vcx, handle).markdown, "");

    // Command Palette exposes "Paste as Plain Text" when searched.
    vcx.simulate_keystrokes("cmd-p");
    vcx.simulate_input("paste");
    draw_frames(&mut vcx, 1);
    let pal = snap(&mut vcx, handle);
    assert_eq!(
        pal.palette_rows.first().map(|r| r.label.as_str()),
        Some("Paste as Plain Text"),
        "Command Palette must surface Paste as Plain Text when searching 'paste'"
    );
}

#[gpui::test]
fn cmd_c_and_cmd_v_round_trip_formatted_document_with_html_flavor(cx: &mut TestAppContext) {
    let initial = "# Draft Title\n\nKeep **bold**, *italic*, and [docs](https://example.com).";
    let (mut vcx, handle) = open_test_workspace(cx, initial);
    vcx.simulate_keystrokes("cmd-a cmd-c");
    draw_frames(&mut vcx, 1);

    let item = vcx
        .read_from_clipboard()
        .expect("Cmd+C must populate clipboard");
    assert_eq!(item.text().as_deref(), Some(initial));
    let html = item
        .entries()
        .iter()
        .find_map(|e| match e {
            gpui::ClipboardEntry::String(s) => s.html.as_deref(),
            _ => None,
        })
        .expect("Cmd+C must include semantic HTML flavor");
    assert!(html.contains("<h1>Draft Title</h1>"), "got html: {html}");
    assert!(html.contains("<strong>bold</strong>"), "got html: {html}");
    assert!(html.contains("<em>italic</em>"), "got html: {html}");
    assert!(
        html.contains("<a href=\"https://example.com\">docs</a>"),
        "got html: {html}"
    );

    // Delete all, paste back via Cmd+V, verify lossless formatting round-trip.
    vcx.simulate_keystrokes("backspace");
    draw_frames(&mut vcx, 1);
    assert_eq!(snap(&mut vcx, handle).markdown, "");

    vcx.simulate_keystrokes("cmd-v");
    draw_frames(&mut vcx, 1);
    assert_eq!(snap(&mut vcx, handle).markdown, initial);
}

#[gpui::test]
fn vim_tab_and_shift_tab_play_cycle_sound_consistently(cx: &mut TestAppContext) {
    // Build a document with word, sentence, and paragraph alternatives plus a plain paragraph.
    let mut doc = editor::Editor::new(
        "alpha plain.\nFirst sentence. Second plain.\nPara one.\nNo alts here.".to_string(),
    );

    // 1. Word group on "alpha" (3 variants, active = 0).
    doc.select(0..5);
    let word_vid = doc
        .create_group_with_scope(editor::Scope::Word)
        .expect("word group");
    doc.add_variant(&word_vid, "beta").expect("add beta");
    doc.add_variant(&word_vid, "gamma").expect("add gamma");
    assert!(doc.activate(&word_vid, 0));

    // 2. Sentence group on "First sentence." (2 variants, active = 0).
    let first_start = doc.text().find("First").expect("First offset");
    doc.select(first_start..first_start);
    let sent_vid = doc
        .create_group_with_scope(editor::Scope::Sentence)
        .expect("sentence group");
    doc.add_variant(&sent_vid, "Updated sentence.")
        .expect("add sentence variant");
    assert!(doc.activate(&sent_vid, 0));

    // 3. Paragraph group on "Para one." (2 variants, active = 0).
    let para_start = doc.text().find("Para").expect("Para offset");
    doc.select(para_start..para_start);
    let para_vid = doc
        .create_group_with_scope(editor::Scope::Paragraph)
        .expect("paragraph group");
    doc.add_variant(&para_vid, "Para two.")
        .expect("add paragraph variant");
    assert!(doc.activate(&para_vid, 0));

    let encoded = doc.encode();
    let prefs = Prefs {
        vim_mode: true,
        sound: true,
        sound_pack: thoughtbox::prefs::SoundPack::Classic,
        ..Prefs::default()
    };
    let (mut vcx, handle) = open_test_workspace_with_prefs(cx, &encoded, prefs);

    let play_sounds = |vcx: &mut VisualTestContext| -> Vec<String> {
        recorded_effects(vcx, handle)
            .into_iter()
            .filter_map(|e| match e {
                OutsideEffect::PlaySound(name) => Some(name),
                _ => None,
            })
            .collect()
    };

    // Start in Vim Normal mode on "alpha".
    vcx.simulate_keystrokes("g g 0");
    draw_frames(&mut vcx, 1);
    assert_eq!(
        snap(&mut vcx, handle).chrome.vim_badge.as_deref(),
        Some("NORMAL")
    );
    assert!(play_sounds(&mut vcx).is_empty());

    // Word group in Vim Normal: Tab -> beta (High), Tab -> gamma (High), Tab -> alpha (Low),
    // Shift+Tab -> gamma (High), Tab -> alpha (Low).
    let mut expected: Vec<String> = Vec::new();

    vcx.simulate_keystrokes("tab");
    draw_frames(&mut vcx, 1);
    assert!(snap(&mut vcx, handle).markdown.starts_with("beta plain."));
    expected.push("tick-high".to_string());
    assert_eq!(
        play_sounds(&mut vcx),
        expected,
        "Tab to non-home must play tick-high"
    );

    vcx.simulate_keystrokes("tab");
    draw_frames(&mut vcx, 1);
    assert!(snap(&mut vcx, handle).markdown.starts_with("gamma plain."));
    expected.push("tick-high".to_string());
    assert_eq!(
        play_sounds(&mut vcx),
        expected,
        "Tab to second non-home must play tick-high"
    );

    vcx.simulate_keystrokes("tab");
    draw_frames(&mut vcx, 1);
    assert!(snap(&mut vcx, handle).markdown.starts_with("alpha plain."));
    expected.push("tick-low".to_string());
    assert_eq!(
        play_sounds(&mut vcx),
        expected,
        "Tab wrapping back to home must play tick-low"
    );

    vcx.simulate_keystrokes("shift-tab");
    draw_frames(&mut vcx, 1);
    assert!(snap(&mut vcx, handle).markdown.starts_with("gamma plain."));
    expected.push("tick-high".to_string());
    assert_eq!(
        play_sounds(&mut vcx),
        expected,
        "Shift+Tab to non-home must play tick-high"
    );

    vcx.simulate_keystrokes("tab");
    draw_frames(&mut vcx, 1);
    assert!(snap(&mut vcx, handle).markdown.starts_with("alpha plain."));
    expected.push("tick-low".to_string());
    assert_eq!(
        play_sounds(&mut vcx),
        expected,
        "Tab returning to home must play tick-low"
    );

    // Plain word "plain" with NO alternatives: Tab and Shift+Tab must play nothing.
    vcx.simulate_keystrokes("w");
    draw_frames(&mut vcx, 1);
    let md_before_plain = snap(&mut vcx, handle).markdown;
    vcx.simulate_keystrokes("tab shift-tab");
    draw_frames(&mut vcx, 1);
    assert_eq!(snap(&mut vcx, handle).markdown, md_before_plain);
    assert_eq!(
        play_sounds(&mut vcx),
        expected,
        "Tab / Shift+Tab on text without alternatives must play no sound"
    );

    // Sentence alternative in Vim Normal: Tab -> Updated sentence. (High), Shift+Tab -> First sentence. (Low).
    vcx.simulate_keystrokes("j 0");
    draw_frames(&mut vcx, 1);
    vcx.simulate_keystrokes("tab");
    draw_frames(&mut vcx, 1);
    assert!(
        snap(&mut vcx, handle)
            .markdown
            .contains("Updated sentence.")
    );
    expected.push("tick-high".to_string());
    assert_eq!(
        play_sounds(&mut vcx),
        expected,
        "Sentence Tab must play tick-high"
    );

    vcx.simulate_keystrokes("shift-tab");
    draw_frames(&mut vcx, 1);
    assert!(snap(&mut vcx, handle).markdown.contains("First sentence."));
    expected.push("tick-low".to_string());
    assert_eq!(
        play_sounds(&mut vcx),
        expected,
        "Sentence Shift+Tab back to home must play tick-low"
    );

    // Paragraph alternative in Vim Normal: Tab / Shift+Tab AND Ctrl+N / Ctrl+P.
    vcx.simulate_keystrokes("j 0");
    draw_frames(&mut vcx, 1);
    vcx.simulate_keystrokes("tab");
    draw_frames(&mut vcx, 1);
    assert!(snap(&mut vcx, handle).markdown.contains("Para two."));
    expected.push("tick-high".to_string());
    assert_eq!(
        play_sounds(&mut vcx),
        expected,
        "Paragraph Tab must play tick-high"
    );

    vcx.simulate_keystrokes("shift-tab");
    draw_frames(&mut vcx, 1);
    assert!(snap(&mut vcx, handle).markdown.contains("Para one."));
    expected.push("tick-low".to_string());
    assert_eq!(
        play_sounds(&mut vcx),
        expected,
        "Paragraph Shift+Tab back to home must play tick-low"
    );

    vcx.simulate_keystrokes("ctrl-n");
    draw_frames(&mut vcx, 1);
    assert!(snap(&mut vcx, handle).markdown.contains("Para two."));
    expected.push("tick-high".to_string());
    assert_eq!(
        play_sounds(&mut vcx),
        expected,
        "Paragraph Ctrl+N must play tick-high"
    );

    vcx.simulate_keystrokes("ctrl-p");
    draw_frames(&mut vcx, 1);
    assert!(snap(&mut vcx, handle).markdown.contains("Para one."));
    expected.push("tick-low".to_string());
    assert_eq!(
        play_sounds(&mut vcx),
        expected,
        "Paragraph Ctrl+P back to home must play tick-low"
    );

    // Plain paragraph with no alternatives: Tab, Shift+Tab, Ctrl+N, Ctrl+P play nothing.
    vcx.simulate_keystrokes("j 0");
    draw_frames(&mut vcx, 1);
    let md_before_no_alt = snap(&mut vcx, handle).markdown;
    vcx.simulate_keystrokes("tab shift-tab ctrl-n ctrl-p");
    draw_frames(&mut vcx, 1);
    assert_eq!(snap(&mut vcx, handle).markdown, md_before_no_alt);
    assert_eq!(
        play_sounds(&mut vcx),
        expected,
        "Cycling on a paragraph with no alternatives must play no sound"
    );

    // Vim Visual mode on "alpha": Tab -> beta (High), Shift+Tab -> alpha (Low).
    vcx.simulate_keystrokes("g g 0 v e");
    draw_frames(&mut vcx, 1);
    assert_eq!(
        snap(&mut vcx, handle).chrome.vim_badge.as_deref(),
        Some("VISUAL")
    );

    vcx.simulate_keystrokes("tab");
    draw_frames(&mut vcx, 1);
    assert!(snap(&mut vcx, handle).markdown.starts_with("beta plain."));
    expected.push("tick-high".to_string());
    assert_eq!(
        play_sounds(&mut vcx),
        expected,
        "Visual Tab must play tick-high"
    );

    vcx.simulate_keystrokes("shift-tab");
    draw_frames(&mut vcx, 1);
    assert!(snap(&mut vcx, handle).markdown.starts_with("alpha plain."));
    expected.push("tick-low".to_string());
    assert_eq!(
        play_sounds(&mut vcx),
        expected,
        "Visual Shift+Tab back to home must play tick-low"
    );

    vcx.simulate_keystrokes("escape");
    draw_frames(&mut vcx, 1);

    // Alternatives panel Up/Down on "alpha": Down -> beta (High), Up -> alpha (Low), Up at top -> no-op.
    vcx.simulate_keystrokes("cmd-shift-a");
    draw_frames(&mut vcx, 2);
    assert!(snap(&mut vcx, handle).left_drawer.is_some());

    vcx.simulate_keystrokes("down");
    draw_frames(&mut vcx, 1);
    assert!(snap(&mut vcx, handle).markdown.starts_with("beta plain."));
    expected.push("tick-high".to_string());
    assert_eq!(
        play_sounds(&mut vcx),
        expected,
        "Alternatives panel Down must play tick-high"
    );

    vcx.simulate_keystrokes("up");
    draw_frames(&mut vcx, 1);
    assert!(snap(&mut vcx, handle).markdown.starts_with("alpha plain."));
    expected.push("tick-low".to_string());
    assert_eq!(
        play_sounds(&mut vcx),
        expected,
        "Alternatives panel Up back to home must play tick-low"
    );

    vcx.simulate_keystrokes("up");
    draw_frames(&mut vcx, 1);
    assert_eq!(
        play_sounds(&mut vcx),
        expected,
        "Alternatives panel Up at top row (no-op) must play no sound"
    );

    // Hover + Right/Left arrows in non-Vim mode: Right -> beta (High), Left -> alpha (Low).
    let (mut vcx_hover, handle_hover) = open_test_workspace_with_prefs(
        cx,
        &encoded,
        Prefs {
            vim_mode: false,
            sound: true,
            sound_pack: thoughtbox::prefs::SoundPack::Classic,
            ..Prefs::default()
        },
    );
    draw_frames(&mut vcx_hover, 2);
    let line0 = snap(&mut vcx_hover, handle_hover).visible_lines[0];
    vcx_hover.simulate_event(gpui::MouseMoveEvent {
        position: point(
            line0.origin.x + px(8.0),
            line0.origin.y + line0.size.height * 0.5,
        ),
        pressed_button: None,
        modifiers: Modifiers::none(),
    });
    draw_frames(&mut vcx_hover, 1);

    vcx_hover.simulate_keystrokes("right");
    draw_frames(&mut vcx_hover, 1);
    assert!(
        snap(&mut vcx_hover, handle_hover)
            .markdown
            .starts_with("beta plain.")
    );
    let hover_sounds = |vcx: &mut VisualTestContext| -> Vec<String> {
        recorded_effects(vcx, handle_hover)
            .into_iter()
            .filter_map(|e| match e {
                OutsideEffect::PlaySound(name) => Some(name),
                _ => None,
            })
            .collect()
    };
    assert_eq!(
        hover_sounds(&mut vcx_hover),
        vec!["tick-high".to_string()],
        "Hover + Right arrow to non-home must play tick-high"
    );

    vcx_hover.simulate_keystrokes("left");
    draw_frames(&mut vcx_hover, 1);
    assert!(
        snap(&mut vcx_hover, handle_hover)
            .markdown
            .starts_with("alpha plain.")
    );
    assert_eq!(
        hover_sounds(&mut vcx_hover),
        vec!["tick-high".to_string(), "tick-low".to_string()],
        "Hover + Left arrow back to home must play tick-low"
    );
}

struct MockCompletionProvider;

impl thoughtbox::autocomplete::CompletionProvider for MockCompletionProvider {
    fn complete(
        &self,
        ctx: thoughtbox::autocomplete::CompletionContext,
    ) -> thoughtbox::autocomplete::CompletionFuture {
        use thoughtbox::autocomplete::CompletionCandidate;
        let out = match ctx.prefix.as_str() {
            "meeti" => vec![
                CompletionCandidate::suffix("ng"),
                CompletionCandidate::suffix("ngs"),
            ],
            "meetin" => vec![
                CompletionCandidate::suffix("g"),
                CompletionCandidate::suffix("gs"),
            ],
            "omw" => vec![CompletionCandidate::replacement(3, "On my way!")],
            "" if ctx.paragraph.ends_with("Thank you so ") => {
                vec![CompletionCandidate::suffix("much")]
            }
            _ => Vec::new(),
        };
        Box::pin(std::future::ready(out))
    }
}

#[gpui::test]
fn inline_prediction_typing_trim_tab_accept_undo_and_esc_dismiss(cx: &mut TestAppContext) {
    let (mut vcx, handle) = open_test_workspace(cx, "");
    handle
        .update(&mut vcx, |ws, _w, cx| {
            ws.set_completion_provider_for_test(
                std::sync::Arc::new(MockCompletionProvider),
                Duration::from_millis(60),
                cx,
            );
        })
        .expect("inject mock completion provider");
    draw_frames(&mut vcx, 1);

    // Type partial word "We should schedule a meeti" -> debounced off-thread lookup produces "ng".
    vcx.simulate_input("We should schedule a meeti");
    advance_ms(&mut vcx, 80);
    draw_frames(&mut vcx, 1);
    let s1 = snap(&mut vcx, handle);
    assert_eq!(s1.inline_prediction.as_deref(), Some("ng"));

    // Typing matching letter 'n' smoothly trims the ghost suffix ("ng" -> "g") without waiting.
    vcx.simulate_input("n");
    draw_frames(&mut vcx, 1);
    let s2 = snap(&mut vcx, handle);
    assert_eq!(s2.inline_prediction.as_deref(), Some("g"));
    assert_eq!(s2.markdown.trim_end(), "We should schedule a meetin");

    // Pressing Tab accepts the prediction atomically.
    vcx.simulate_keystrokes("tab");
    draw_frames(&mut vcx, 1);
    let s3 = snap(&mut vcx, handle);
    assert_eq!(s3.markdown.trim_end(), "We should schedule a meeting");
    assert_eq!(s3.inline_prediction, None);

    // Cmd+Z reverts ONLY the accepted completion, restoring "We should schedule a meetin".
    vcx.simulate_keystrokes("cmd-z");
    draw_frames(&mut vcx, 1);
    let s4 = snap(&mut vcx, handle);
    assert_eq!(s4.markdown.trim_end(), "We should schedule a meetin");
    assert_eq!(s4.inline_prediction, None);

    // Option+Esc triggers immediately (0 debounce), and a second Option+Esc cycles to "gs".
    vcx.simulate_keystrokes("alt-escape");
    draw_frames(&mut vcx, 1);
    assert_eq!(
        snap(&mut vcx, handle).inline_prediction.as_deref(),
        Some("g")
    );
    vcx.simulate_keystrokes("alt-escape");
    draw_frames(&mut vcx, 1);
    assert_eq!(
        snap(&mut vcx, handle).inline_prediction.as_deref(),
        Some("gs")
    );

    // Esc dismisses the prediction cleanly.
    vcx.simulate_keystrokes("escape");
    draw_frames(&mut vcx, 1);
    assert_eq!(snap(&mut vcx, handle).inline_prediction, None);

    // System text replacement ("omw" -> " → On my way!") replaces prefix on Tab & reverts on Undo.
    vcx.simulate_input(" omw");
    advance_ms(&mut vcx, 80);
    draw_frames(&mut vcx, 1);
    assert_eq!(
        snap(&mut vcx, handle).inline_prediction.as_deref(),
        Some(" → On my way!")
    );
    vcx.simulate_keystrokes("tab");
    draw_frames(&mut vcx, 1);
    assert_eq!(
        snap(&mut vcx, handle).markdown.trim_end(),
        "We should schedule a meetin On my way!"
    );
    vcx.simulate_keystrokes("cmd-z");
    draw_frames(&mut vcx, 1);
    assert_eq!(
        snap(&mut vcx, handle).markdown.trim_end(),
        "We should schedule a meetin omw"
    );

    // Next-word inline prediction after space ("Thank you so " -> "much").
    vcx.simulate_keystrokes("enter");
    vcx.simulate_input("Thank you so ");
    advance_ms(&mut vcx, 80);
    draw_frames(&mut vcx, 1);
    assert_eq!(
        snap(&mut vcx, handle).inline_prediction.as_deref(),
        Some("much")
    );
    vcx.simulate_keystrokes("tab");
    draw_frames(&mut vcx, 1);
    assert!(
        snap(&mut vcx, handle)
            .markdown
            .contains("Thank you so much")
    );
}

#[gpui::test]
fn inline_prediction_suppressed_in_vim_normal_overlays_and_when_disabled(cx: &mut TestAppContext) {
    // 1. Vim mode: suppressed in Normal, active in Insert, Esc exits Insert and clears ghost.
    let vim_prefs = Prefs {
        vim_mode: true,
        predictive_text: true,
        ..Prefs::default()
    };
    let (mut vcx, handle) = open_test_workspace_with_prefs(cx, "", vim_prefs);
    handle
        .update(&mut vcx, |ws, _w, cx| {
            ws.set_completion_provider_for_test(
                std::sync::Arc::new(MockCompletionProvider),
                Duration::ZERO,
                cx,
            );
        })
        .expect("inject mock completion provider");
    draw_frames(&mut vcx, 1);

    // Enter Insert mode, type partial word -> ghost shows.
    vcx.simulate_keystrokes("i");
    vcx.simulate_input("meeti");
    draw_frames(&mut vcx, 1);
    assert_eq!(
        snap(&mut vcx, handle).inline_prediction.as_deref(),
        Some("ng")
    );

    // Pressing Esc in Vim Insert returns to Normal AND clears the ghost prediction.
    vcx.simulate_keystrokes("escape");
    draw_frames(&mut vcx, 1);
    let normal_snap = snap(&mut vcx, handle);
    assert_eq!(normal_snap.chrome.vim_badge.as_deref(), Some("NORMAL"));
    assert_eq!(normal_snap.inline_prediction, None);

    // Option+Esc in Vim Normal never shows a prediction.
    vcx.simulate_keystrokes("alt-escape");
    draw_frames(&mut vcx, 1);
    assert_eq!(snap(&mut vcx, handle).inline_prediction, None);

    // Re-enter Insert at end of line, trigger prediction, open Command Palette -> suppressed.
    vcx.simulate_keystrokes("shift-a");
    vcx.simulate_keystrokes("alt-escape");
    draw_frames(&mut vcx, 1);
    assert_eq!(
        snap(&mut vcx, handle).inline_prediction.as_deref(),
        Some("ng")
    );
    vcx.simulate_keystrokes("cmd-p");
    draw_frames(&mut vcx, 1);
    assert_eq!(snap(&mut vcx, handle).inline_prediction, None);

    // 2. Toggle disabled (`predictive_text: false`): never triggers on typing or Option+Esc.
    let disabled_prefs = Prefs {
        predictive_text: false,
        ..Prefs::default()
    };
    let (mut vcx_off, handle_off) = open_test_workspace_with_prefs(cx, "", disabled_prefs);
    handle_off
        .update(&mut vcx_off, |ws, _w, cx| {
            ws.set_completion_provider_for_test(
                std::sync::Arc::new(MockCompletionProvider),
                Duration::ZERO,
                cx,
            );
        })
        .expect("inject mock completion provider");
    vcx_off.simulate_input("meeti");
    vcx_off.simulate_keystrokes("alt-escape");
    draw_frames(&mut vcx_off, 1);
    assert_eq!(snap(&mut vcx_off, handle_off).inline_prediction, None);
}

#[gpui::test]
fn inline_prediction_midline_flows_and_accepts_cleanly(cx: &mut TestAppContext) {
    let (mut vcx, handle) = open_test_workspace(cx, "schedule a meeti soon.");
    handle
        .update(&mut vcx, |ws, _w, cx| {
            ws.set_completion_provider_for_test(
                std::sync::Arc::new(MockCompletionProvider),
                Duration::ZERO,
                cx,
            );
        })
        .expect("inject mock completion provider");
    draw_frames(&mut vcx, 1);

    // Position caret right after "meeti" (6 chars before end: " soon.").
    vcx.simulate_keystrokes("cmd-right left left left left left left");
    draw_frames(&mut vcx, 1);
    assert_eq!(snap(&mut vcx, handle).caret, "schedule a meeti".len());

    // Trigger inline prediction mid-line: splices ghost cleanly before " soon.".
    vcx.simulate_keystrokes("alt-escape");
    draw_frames(&mut vcx, 2);
    assert_eq!(
        snap(&mut vcx, handle).inline_prediction.as_deref(),
        Some("ng")
    );

    // Tab accepts cleanly mid-line without corrupting trailing text.
    vcx.simulate_keystrokes("tab");
    draw_frames(&mut vcx, 1);
    assert_eq!(
        snap(&mut vcx, handle).markdown.trim_end(),
        "schedule a meeting soon."
    );
}

#[gpui::test]
fn inline_prediction_calls_provider_on_foreground_thread_and_drops_stale_async_results(
    cx: &mut TestAppContext,
) {
    use std::future::Future;
    use std::pin::Pin;
    use std::sync::{Arc, Mutex};
    use std::task::{Context as TaskContext, Poll, Waker};
    use std::thread::{self, ThreadId};
    use thoughtbox::autocomplete::{CompletionCandidate, CompletionContext, CompletionFuture};

    struct DeferredSlot {
        result: Option<Vec<CompletionCandidate>>,
        waker: Option<Waker>,
    }

    struct DeferredFuture(Arc<Mutex<DeferredSlot>>);
    impl Future for DeferredFuture {
        type Output = Vec<CompletionCandidate>;
        fn poll(self: Pin<&mut Self>, cx: &mut TaskContext<'_>) -> Poll<Self::Output> {
            let mut slot = self.0.lock().unwrap();
            if let Some(res) = slot.result.take() {
                Poll::Ready(res)
            } else {
                slot.waker = Some(cx.waker().clone());
                Poll::Pending
            }
        }
    }

    type SharedDeferredSlot = Arc<Mutex<DeferredSlot>>;
    type RecordedCall = (String, ThreadId, SharedDeferredSlot);

    struct RecordingAsyncProvider {
        expected_thread: ThreadId,
        calls: Mutex<Vec<RecordedCall>>,
    }

    impl thoughtbox::autocomplete::CompletionProvider for RecordingAsyncProvider {
        fn complete(&self, ctx: CompletionContext) -> CompletionFuture {
            let slot = Arc::new(Mutex::new(DeferredSlot {
                result: None,
                waker: None,
            }));
            self.calls.lock().unwrap().push((
                ctx.prefix,
                thread::current().id(),
                Arc::clone(&slot),
            ));
            Box::pin(DeferredFuture(slot))
        }
    }

    let provider = Arc::new(RecordingAsyncProvider {
        expected_thread: thread::current().id(),
        calls: Mutex::new(Vec::new()),
    });
    let (mut vcx, handle) = open_test_workspace(cx, "");
    handle
        .update(&mut vcx, |ws, _w, cx| {
            ws.set_completion_provider_for_test(
                Arc::clone(&provider) as thoughtbox::autocomplete::SharedCompletionProvider,
                Duration::from_millis(50),
                cx,
            );
        })
        .expect("inject deferred completion provider");
    draw_frames(&mut vcx, 1);

    // 1. Type "meeti", let debounce fire -> provider called on foreground thread, still pending.
    vcx.simulate_input("meeti");
    advance_ms(&mut vcx, 60);
    draw_frames(&mut vcx, 1);
    assert_eq!(snap(&mut vcx, handle).inline_prediction, None);
    let first_slot = {
        let calls = provider.calls.lock().unwrap();
        assert_eq!(calls.len(), 1);
        assert_eq!(calls[0].0, "meeti");
        assert_eq!(
            calls[0].1, provider.expected_thread,
            "CompletionProvider::complete must run on foreground thread, never a background worker"
        );
        Arc::clone(&calls[0].2)
    };

    // 2. Type "n" before first async response arrives -> first request is superseded.
    vcx.simulate_input("n");
    advance_ms(&mut vcx, 60);
    draw_frames(&mut vcx, 1);
    let second_slot = {
        let calls = provider.calls.lock().unwrap();
        assert_eq!(calls.len(), 2);
        assert_eq!(calls[1].0, "meetin");
        assert_eq!(calls[1].1, provider.expected_thread);
        Arc::clone(&calls[1].2)
    };

    // Resolving the stale first slot must NOT populate stale ghost text.
    {
        let mut s = first_slot.lock().unwrap();
        s.result = Some(vec![CompletionCandidate::suffix("STALE")]);
        if let Some(w) = s.waker.take() {
            w.wake();
        }
    }
    draw_frames(&mut vcx, 1);
    assert_eq!(snap(&mut vcx, handle).inline_prediction, None);

    // Resolving the current second slot wakes the foreground task and displays "g".
    {
        let mut s = second_slot.lock().unwrap();
        s.result = Some(vec![CompletionCandidate::suffix("g")]);
        if let Some(w) = s.waker.take() {
            w.wake();
        }
    }
    draw_frames(&mut vcx, 1);
    assert_eq!(
        snap(&mut vcx, handle).inline_prediction.as_deref(),
        Some("g")
    );
}

#[gpui::test]
fn read_mode_backspace_and_sibling_editing_keys_work_with_vim_off(cx: &mut TestAppContext) {
    let (mut vcx, handle) = open_test_workspace(cx, "");
    let doc_text = |vcx: &mut VisualTestContext| {
        snap(vcx, handle)
            .markdown
            .trim_end_matches('\n')
            .to_string()
    };
    handle
        .update(&mut vcx, |ws, _w, cx| {
            ws.set_completion_provider_for_test(
                std::sync::Arc::new(MockCompletionProvider),
                Duration::from_millis(50),
                cx,
            );
        })
        .expect("inject mock completion provider");

    // Enter Read Mode (the default launch mode in the real app).
    vcx.simulate_keystrokes("cmd-shift-r");
    draw_frames(&mut vcx, 1);
    assert!(
        snap(&mut vcx, handle).chrome.read_mode,
        "test must run in Read Mode"
    );

    // 1. Type and press Backspace repeatedly ("back back back").
    vcx.simulate_input("hello world");
    assert_eq!(doc_text(&mut vcx), "hello world");
    vcx.simulate_keystrokes("backspace backspace backspace");
    assert_eq!(doc_text(&mut vcx), "hello wo");

    // 2. Shift+Backspace and Ctrl+H delete backward.
    vcx.simulate_keystrokes("shift-backspace");
    assert_eq!(doc_text(&mut vcx), "hello w");
    vcx.simulate_keystrokes("ctrl-h");
    assert_eq!(doc_text(&mut vcx), "hello ");

    // 3. Alt+Backspace deletes word backward; Cmd+Backspace deletes to line start.
    vcx.simulate_input("again");
    assert_eq!(doc_text(&mut vcx), "hello again");
    vcx.simulate_keystrokes("alt-backspace");
    assert_eq!(doc_text(&mut vcx), "hello ");
    vcx.simulate_input("friend");
    vcx.simulate_keystrokes("cmd-backspace");
    assert_eq!(doc_text(&mut vcx), "");

    // 4. Arrow Left + forward Delete + Alt+Delete + Enter + Backspace across block break.
    vcx.simulate_input("ab cd");
    vcx.simulate_keystrokes("left left left left");
    vcx.simulate_keystrokes("delete");
    assert_eq!(doc_text(&mut vcx), "a cd");
    vcx.simulate_keystrokes("alt-delete");
    assert_eq!(doc_text(&mut vcx), "a");
    vcx.simulate_keystrokes("enter");
    vcx.simulate_input("line2");
    assert_eq!(doc_text(&mut vcx), "a\nline2");
    vcx.simulate_keystrokes("backspace backspace backspace backspace backspace backspace");
    assert_eq!(doc_text(&mut vcx), "a");

    // 5. Cut, Paste, Undo, Redo work in Read Mode.
    vcx.simulate_keystrokes("cmd-a");
    vcx.simulate_keystrokes("cmd-x");
    assert_eq!(doc_text(&mut vcx), "");
    vcx.simulate_keystrokes("cmd-v");
    assert_eq!(doc_text(&mut vcx), "a");
    vcx.simulate_keystrokes("cmd-z");
    assert_eq!(doc_text(&mut vcx), "");
    vcx.simulate_keystrokes("cmd-shift-z");
    assert_eq!(doc_text(&mut vcx), "a");

    // 6. Inline predictive text works in Read Mode and Backspace deletes without being swallowed.
    vcx.simulate_keystrokes("backspace");
    vcx.simulate_input("meeti");
    advance_ms(&mut vcx, 60);
    draw_frames(&mut vcx, 1);
    assert_eq!(
        snap(&mut vcx, handle).inline_prediction.as_deref(),
        Some("ng")
    );
    vcx.simulate_keystrokes("backspace backspace");
    draw_frames(&mut vcx, 1);
    assert_eq!(doc_text(&mut vcx), "mee");
    assert_eq!(snap(&mut vcx, handle).inline_prediction, None);
    assert!(
        snap(&mut vcx, handle).chrome.read_mode,
        "editing keys must keep Read Mode active"
    );
}

#[gpui::test]
fn read_mode_with_vim_insert_repeated_backspace_and_sibling_keys_work(cx: &mut TestAppContext) {
    // Exact reproduction of live user config: read_mode=true, vim_mode=true, predictive_text=true.
    let prefs = Prefs {
        read_mode: true,
        vim_mode: true,
        predictive_text: true,
        ..Prefs::default()
    };
    let (mut vcx, handle) = open_test_workspace_with_prefs(cx, "", prefs);
    let doc_text = |vcx: &mut VisualTestContext| {
        snap(vcx, handle)
            .markdown
            .trim_end_matches('\n')
            .to_string()
    };
    handle
        .update(&mut vcx, |ws, _w, cx| {
            ws.set_completion_provider_for_test(
                std::sync::Arc::new(MockCompletionProvider),
                Duration::from_millis(50),
                cx,
            );
        })
        .expect("inject mock completion provider");

    // Enter Read Mode (test harness starts with initial_read=false, real app starts with read_mode=true).
    vcx.simulate_keystrokes("cmd-shift-r");
    draw_frames(&mut vcx, 1);
    assert!(snap(&mut vcx, handle).chrome.read_mode);

    // Enter Vim Insert mode, type, then press Backspace repeatedly ("back back back back").
    vcx.simulate_keystrokes("i");
    vcx.simulate_input("testing");
    assert_eq!(doc_text(&mut vcx), "testing");
    vcx.simulate_keystrokes("backspace backspace backspace backspace");
    assert_eq!(doc_text(&mut vcx), "tes");

    // Shift+Backspace, Ctrl+H, Ctrl+W, Alt+Backspace, Enter all work in Vim Insert + Read Mode.
    vcx.simulate_keystrokes("shift-backspace");
    assert_eq!(doc_text(&mut vcx), "te");
    vcx.simulate_keystrokes("ctrl-h");
    assert_eq!(doc_text(&mut vcx), "t");
    vcx.simulate_input("wo words");
    assert_eq!(doc_text(&mut vcx), "two words");
    vcx.simulate_keystrokes("ctrl-w");
    assert_eq!(doc_text(&mut vcx), "two ");
    vcx.simulate_keystrokes("alt-backspace");
    assert_eq!(doc_text(&mut vcx), "");

    // Active ghost prediction in Vim Insert + Read Mode: Backspace deletes immediately and clears ghost.
    vcx.simulate_input("meeti");
    advance_ms(&mut vcx, 60);
    draw_frames(&mut vcx, 1);
    assert_eq!(
        snap(&mut vcx, handle).inline_prediction.as_deref(),
        Some("ng")
    );
    vcx.simulate_keystrokes("backspace backspace");
    draw_frames(&mut vcx, 1);
    assert_eq!(doc_text(&mut vcx), "mee");
    assert_eq!(snap(&mut vcx, handle).inline_prediction, None);

    // Enter creates a newline; Escape exits to Normal where Vim editing continues cleanly.
    vcx.simulate_keystrokes("enter");
    vcx.simulate_input("next");
    assert_eq!(doc_text(&mut vcx), "mee\nnext");
    vcx.simulate_keystrokes("escape");
    vcx.simulate_keystrokes("x");
    assert_eq!(doc_text(&mut vcx), "mee\nnex");
    vcx.simulate_keystrokes("u");
    assert_eq!(doc_text(&mut vcx), "mee\nnext");
}

#[gpui::test]
fn custom_ctrl_h_shortcut_takes_precedence_over_default_ctrl_h_backspace(cx: &mut TestAppContext) {
    let mut prefs = Prefs::default();
    prefs
        .keybindings
        .set_replacing("read", &["Ctrl+H"])
        .expect("bind Ctrl+H to read mode");
    let (mut vcx, handle) = open_test_workspace_with_prefs(cx, "hello", prefs);
    vcx.simulate_keystrokes("cmd-right");
    assert!(!snap(&mut vcx, handle).chrome.read_mode);

    vcx.simulate_keystrokes("ctrl-h");
    draw_frames(&mut vcx, 1);
    assert!(
        snap(&mut vcx, handle).chrome.read_mode,
        "custom Ctrl+H binding must run its configured command instead of deleting backward"
    );
    assert_eq!(
        snap(&mut vcx, handle).markdown.trim_end_matches('\n'),
        "hello"
    );
}

#[gpui::test]
fn p0_p1_review_copy_skill_wired_and_returns_true_via_palette_and_binding(cx: &mut TestAppContext) {
    let mut prefs = Prefs::default();
    prefs
        .keybindings
        .set("review.copySkill", &["F8"])
        .expect("bind review.copySkill");
    let (mut vcx, handle) = open_test_workspace_with_prefs(cx, "Draft prose.", prefs);

    // Invoke via Command Palette.
    vcx.simulate_keystrokes("cmd-p");
    vcx.simulate_input("Copy Agent Skill");
    vcx.simulate_keystrokes("enter");
    draw_frames(&mut vcx, 1);

    let effects = recorded_effects(&mut vcx, handle);
    assert!(
        effects.iter().any(|e| matches!(
            e,
            OutsideEffect::WriteClipboard(text) if text == thoughtbox::state::AGENT_SKILL_PROMPT
        )),
        "review.copySkill via Palette must copy AGENT_SKILL_PROMPT, got {effects:?}"
    );
    assert_eq!(
        snap(&mut vcx, handle).status_message.as_deref(),
        Some("Review skill copied.")
    );

    // Invoke via custom binding F8.
    let before_count = recorded_effects(&mut vcx, handle).len();
    vcx.simulate_keystrokes("f8");
    draw_frames(&mut vcx, 1);
    assert!(
        recorded_effects(&mut vcx, handle).len() > before_count,
        "review.copySkill custom binding F8 must copy AGENT_SKILL_PROMPT"
    );
}

#[gpui::test]
fn p0_p1_undo_redo_rebind_routes_via_command_dispatcher_and_syncs_alternatives(
    cx: &mut TestAppContext,
) {
    let mut prefs = Prefs::default();
    prefs.keybindings.set("undo", &["F8"]).unwrap();
    prefs.keybindings.set("redo", &["F9"]).unwrap();
    let (mut vcx, handle) = open_test_workspace_with_prefs(cx, "Morning light.", prefs);
    let initial = snap(&mut vcx, handle);
    let line0 = initial.visible_lines.first().expect("line 0");
    click_at(
        &mut vcx,
        point(
            line0.origin.x + px(12.0),
            line0.origin.y + line0.size.height * 0.5,
        ),
        1,
        Modifiers::none(),
    );
    vcx.simulate_keystrokes("cmd-shift-a");
    assert!(
        snap(&mut vcx, handle).left_drawer.is_some(),
        "Alternatives drawer should open on Cmd+Shift+A"
    );
    // Add a second variant in the focused draft row so history records the alternative edit.
    vcx.simulate_input("Dawn");
    draw_frames(&mut vcx, 1);
    assert!(
        snap(&mut vcx, handle).markdown.contains("Dawn"),
        "typing alternative variant must update document, got {:?}",
        snap(&mut vcx, handle).markdown
    );
    // Return focus to Editor programmatically while keeping Alternatives open.
    handle
        .update(&mut vcx, |ws, w, app_cx| {
            ws.focus_editor_for_test(w, app_cx);
        })
        .expect("focus editor");
    draw_frames(&mut vcx, 1);
    assert_eq!(
        snap(&mut vcx, handle).focus,
        FocusTarget::Editor,
        "editor must hold focus before testing undo rebind"
    );
    assert!(snap(&mut vcx, handle).left_drawer.is_some());

    // Old hardcoded Cmd+Z must NOT undo once undo is rebound to F8!
    vcx.simulate_keystrokes("cmd-z");
    draw_frames(&mut vcx, 1);
    assert!(
        snap(&mut vcx, handle).markdown.contains("Dawn"),
        "Cmd+Z must not bypass undo rebind"
    );

    // Rebound F8 runs undo via command dispatcher AND calls sync_alternatives_after_history!
    vcx.simulate_keystrokes("f8");
    draw_frames(&mut vcx, 1);
    let after_undo = snap(&mut vcx, handle);
    assert!(
        after_undo.markdown.contains("Morning") && !after_undo.markdown.contains("Dawn"),
        "rebound undo (F8) must revert document history, got {:?}",
        after_undo.markdown
    );
    assert!(
        after_undo.left_drawer.is_none()
            || after_undo
                .left_drawer
                .as_ref()
                .is_some_and(|a| a.has_draft && a.focused_row == 1),
        "rebound undo (F8) must sync alternatives drawer after history, got {:?}",
        after_undo.left_drawer
    );

    // Rebound F9 runs redo and restores the alternative variant.
    vcx.simulate_keystrokes("f9");
    draw_frames(&mut vcx, 1);
    assert!(
        snap(&mut vcx, handle).markdown.contains("Dawn"),
        "rebound redo (F9) must restore document history, got {:?}",
        snap(&mut vcx, handle).markdown
    );
}

#[gpui::test]
fn p0_p1_cmd_shift_equals_zooms_in_and_overflow_use_respects_rebind(cx: &mut TestAppContext) {
    let mut prefs = Prefs::default();
    prefs.keybindings.set("use", &["F8"]).unwrap();
    let (mut vcx, handle) = open_test_workspace_with_prefs(cx, "Morning sunlight.", prefs);

    // Cmd+Shift+= transparently normalizes to Cmd+= (view.fontLarger).
    let size_before = handle
        .update(&mut vcx, |ws, _, _| {
            test_support::workspace_prefs(ws).font_size
        })
        .unwrap();
    vcx.simulate_keystrokes("cmd-shift-=");
    draw_frames(&mut vcx, 1);
    let size_after = handle
        .update(&mut vcx, |ws, _, _| {
            test_support::workspace_prefs(ws).font_size
        })
        .unwrap();
    assert!(
        size_after > size_before,
        "Cmd+Shift+= must increase font size (before={size_before}, after={size_after})"
    );

    // Stash "Morning" via Cmd+Shift+X into Overflow, focus Overflow, select all.
    let s = snap(&mut vcx, handle);
    let line0 = s.visible_lines.first().expect("line 0");
    click_at(
        &mut vcx,
        point(
            line0.origin.x + px(14.0),
            line0.origin.y + line0.size.height * 0.5,
        ),
        2,
        Modifiers::none(),
    );
    vcx.simulate_keystrokes("cmd-shift-x");
    assert_eq!(snap(&mut vcx, handle).markdown.trim(), "sunlight.");
    click_at(&mut vcx, point(px(1140.0), px(300.0)), 1, Modifiers::none());
    assert_eq!(snap(&mut vcx, handle).focus, FocusTarget::OverflowField);
    vcx.simulate_keystrokes("cmd-a");

    // Old hardcoded Ctrl+Return must NOT move text when "use" is rebound to F8.
    vcx.simulate_keystrokes("ctrl-enter");
    assert_eq!(
        snap(&mut vcx, handle).markdown.trim(),
        "sunlight.",
        "Ctrl+Return must not trigger Overflow use when rebound to F8"
    );

    // Rebound F8 triggers OverflowUse and moves "Morning" back into the document.
    vcx.simulate_keystrokes("f8");
    assert!(
        snap(&mut vcx, handle).markdown.contains("Morning"),
        "rebound Overflow use (F8) must move selection back into the page, got {:?}",
        snap(&mut vcx, handle).markdown
    );
}

#[gpui::test]
fn p0_p1_unified_list_nav_works_across_context_menu_share_and_lab_menu(cx: &mut TestAppContext) {
    let (mut vcx, handle) = open_test_workspace(cx, "Morning sunlight hits the desk.");
    let s = snap(&mut vcx, handle);
    let line0 = s.visible_lines.first().expect("line 0");

    // Context Menu supports Ctrl+N / Ctrl+P / Ctrl+J / Ctrl+K.
    vcx.simulate_event(MouseDownEvent {
        position: point(
            line0.origin.x + px(16.0),
            line0.origin.y + line0.size.height * 0.5,
        ),
        modifiers: Modifiers::none(),
        button: MouseButton::Right,
        click_count: 1,
        first_mouse: false,
    });
    vcx.run_until_parked();
    vcx.simulate_keystrokes("ctrl-n");
    assert!(matches!(
        snap(&mut vcx, handle).overlay,
        ActiveOverlay::ContextMenu { selected: 1, .. }
    ));
    vcx.simulate_keystrokes("ctrl-j");
    assert!(matches!(
        snap(&mut vcx, handle).overlay,
        ActiveOverlay::ContextMenu { selected: 2, .. }
    ));
    vcx.simulate_keystrokes("ctrl-p");
    assert!(matches!(
        snap(&mut vcx, handle).overlay,
        ActiveOverlay::ContextMenu { selected: 1, .. }
    ));
    vcx.simulate_keystrokes("ctrl-k");
    assert!(matches!(
        snap(&mut vcx, handle).overlay,
        ActiveOverlay::ContextMenu { selected: 0, .. }
    ));
    vcx.simulate_keystrokes("escape");

    // Lab Menu supports Ctrl+N / Ctrl+P / Ctrl+J / Ctrl+K.
    vcx.simulate_keystrokes("cmd-k");
    let start_idx = snap(&mut vcx, handle)
        .lab_menu
        .as_ref()
        .expect("lab menu open")
        .index;
    vcx.simulate_keystrokes("ctrl-n");
    assert_eq!(
        snap(&mut vcx, handle).lab_menu.as_ref().map(|m| m.index),
        Some(start_idx + 1)
    );
    vcx.simulate_keystrokes("ctrl-j");
    assert_eq!(
        snap(&mut vcx, handle).lab_menu.as_ref().map(|m| m.index),
        Some(start_idx + 2)
    );
    vcx.simulate_keystrokes("ctrl-p");
    assert_eq!(
        snap(&mut vcx, handle).lab_menu.as_ref().map(|m| m.index),
        Some(start_idx + 1)
    );
    vcx.simulate_keystrokes("ctrl-k");
    assert_eq!(
        snap(&mut vcx, handle).lab_menu.as_ref().map(|m| m.index),
        Some(start_idx)
    );
    vcx.simulate_keystrokes("escape");
}
