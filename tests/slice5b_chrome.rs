#![cfg(feature = "test-support")]
//! Headless GPUI E2E tests for Slice 5b (Chrome, Read Mode, Word Count, Tooltips & Visual Polish).
//!
//! Test contract: `ai-artifacts/rewrite/slice5-contract.md` (§1 `ChromeSnapshot`, §2 tests #13–#19).
//! Drives real GPUI input events through `VisualTestContext` and asserts against `UiSnapshot`.

use std::time::Duration;

use gpui::{
    Modifiers, MouseButton, MouseDownEvent, MouseMoveEvent, MouseUpEvent, Pixels, Point,
    TestAppContext, VisualTestContext, point, px, size,
};
use thoughtbox::app::test_support::{self, SeedReview};
use thoughtbox::app::{self, Launch};
use thoughtbox::prefs::Prefs;
use thoughtbox::state::{ActiveOverlay, FocusTarget};
use thoughtbox::{UiSnapshot, Workspace};

const WIN_W: f32 = 1280.0;
const WIN_H: f32 = 807.0;

fn open_workspace(
    cx: &mut TestAppContext,
    markdown: &str,
    mut prefs: Prefs,
) -> (VisualTestContext, gpui::WindowHandle<Workspace>) {
    cx.update(app::init);
    prefs.sound = false;
    let handle = cx
        .update(|app_cx| {
            app::open_window(
                app_cx,
                Launch {
                    markdown: markdown.to_string(),
                    prefs,
                    size: size(px(WIN_W), px(WIN_H)),
                },
            )
        })
        .expect("hermetic test workspace window should open");
    let vcx = VisualTestContext::from_window(handle.into(), cx);
    vcx.run_until_parked();
    (vcx, handle)
}

fn snap(vcx: &mut VisualTestContext, handle: gpui::WindowHandle<Workspace>) -> UiSnapshot {
    handle
        .update(vcx, |view, window, app_cx| view.snapshot(window, app_cx))
        .expect("workspace window should remain open")
}

fn click_at(vcx: &mut VisualTestContext, pos: Point<Pixels>, click_count: usize) {
    vcx.simulate_event(MouseDownEvent {
        position: pos,
        modifiers: Modifiers::default(),
        button: MouseButton::Left,
        click_count,
        first_mouse: false,
    });
    vcx.simulate_event(MouseUpEvent {
        position: pos,
        modifiers: Modifiers::default(),
        button: MouseButton::Left,
        click_count,
    });
    vcx.run_until_parked();
}

fn move_mouse(vcx: &mut VisualTestContext, pos: Point<Pixels>) {
    vcx.simulate_event(MouseMoveEvent {
        position: pos,
        pressed_button: None,
        modifiers: Modifiers::default(),
    });
    vcx.run_until_parked();
}

fn advance_ms(vcx: &mut VisualTestContext, ms: u64) {
    vcx.executor().advance_clock(Duration::from_millis(ms));
    vcx.run_until_parked();
}

// Chrome button hit centers for a 1280x807 window (matching `src/chrome.rs` constants).
fn wordcount_center() -> Point<Pixels> {
    point(px(16.0 + 48.0), px(48.0 + 12.0))
}
fn share_center() -> Point<Pixels> {
    point(px(21.0 + 10.0), px(WIN_H - 22.0 - 10.0))
}
fn former_open_slot_center() -> Point<Pixels> {
    point(px(55.0 + 10.0), px(WIN_H - 22.0 - 10.0))
}
fn former_share_slot_center() -> Point<Pixels> {
    point(px(91.0 + 10.0), px(WIN_H - 22.0 - 10.0))
}
fn lab_center() -> Point<Pixels> {
    point(px(WIN_W * 0.5), px(WIN_H - 13.0 - 13.0))
}
fn alternates_center() -> Point<Pixels> {
    point(px(WIN_W * 0.5 + 44.0 + 13.0), px(WIN_H - 17.0 - 9.0))
}
fn review_center() -> Point<Pixels> {
    point(px(WIN_W - 60.0 - 13.0), px(WIN_H - 23.0 - 9.0))
}
fn overflow_center() -> Point<Pixels> {
    point(px(WIN_W - 22.0 - 13.0), px(WIN_H - 23.0 - 9.0))
}
fn shortcuts_center() -> Point<Pixels> {
    point(px(WIN_W - 22.0 - 13.0), px(28.0 + 23.0 + 9.0))
}
fn neutral_center() -> Point<Pixels> {
    point(px(WIN_W * 0.5), px(WIN_H * 0.5))
}

// ============================================================================
// #13: Read Mode toggle hides chrome & Vim badge, closes Share & Source, keeps wordcount clickable
// ============================================================================

#[gpui::test]
fn slice5_read_mode_toggle_hides_chrome_and_vim_badge_keeps_wordcount_clickable(
    cx: &mut TestAppContext,
) {
    let prefs = Prefs {
        vim_mode: true,
        ..Prefs::default()
    };
    let (mut vcx, handle) = open_workspace(cx, "Hello world from Thoughtbox.", prefs);

    let s0 = snap(&mut vcx, handle);
    assert!(!s0.chrome.read_mode);
    assert!(s0.chrome.chrome_visible);
    assert_eq!(s0.chrome.vim_badge.as_deref(), Some("NORMAL"));

    // Cmd+Shift+R enters Read Mode: hides chrome & Vim badge.
    vcx.simulate_keystrokes("cmd-shift-r");
    vcx.run_until_parked();
    let s1 = snap(&mut vcx, handle);
    assert!(s1.chrome.read_mode);
    assert!(!s1.chrome.chrome_visible);
    assert_eq!(s1.chrome.vim_badge, None);

    // Clicking #wordcount while in Read Mode toggles Read Mode back off.
    click_at(&mut vcx, wordcount_center(), 1);
    let s2 = snap(&mut vcx, handle);
    assert!(!s2.chrome.read_mode);
    assert!(s2.chrome.chrome_visible);
    assert_eq!(s2.chrome.vim_badge.as_deref(), Some("NORMAL"));

    // Entering Read Mode closes Share overlay.
    click_at(&mut vcx, share_center(), 1);
    assert!(matches!(
        snap(&mut vcx, handle).overlay,
        ActiveOverlay::Share { .. }
    ));
    vcx.simulate_keystrokes("cmd-shift-r");
    vcx.run_until_parked();
    let s3 = snap(&mut vcx, handle);
    assert!(s3.chrome.read_mode);
    assert_eq!(s3.overlay, ActiveOverlay::None);

    // Exit Read Mode, open Source overlay (Cmd+Shift+E), then Cmd+Shift+R closes Source too.
    click_at(&mut vcx, wordcount_center(), 1);
    vcx.simulate_keystrokes("cmd-shift-e");
    vcx.run_until_parked();
    assert!(matches!(
        snap(&mut vcx, handle).overlay,
        ActiveOverlay::Source(_)
    ));
    vcx.simulate_keystrokes("cmd-shift-r");
    vcx.run_until_parked();
    let s4 = snap(&mut vcx, handle);
    assert!(s4.chrome.read_mode);
    assert_eq!(s4.overlay, ActiveOverlay::None);
}

// ============================================================================
// #14: Word count & selection count (singular/plural + excludes newlines)
// ============================================================================

#[gpui::test]
fn slice5_wordcount_tracks_document_and_selection_counts(cx: &mut TestAppContext) {
    // Singular document: 1 word, 1 char.
    let (mut vcx, handle) = open_workspace(cx, "a", Prefs::default());
    let s_one = snap(&mut vcx, handle);
    assert_eq!(s_one.chrome.wordcount_text, "1 word 1 char");

    // Select that single char -> singular selected.
    vcx.simulate_keystrokes("cmd-a");
    vcx.run_until_parked();
    let s_one_sel = snap(&mut vcx, handle);
    assert_eq!(s_one_sel.chrome.wordcount_text, "1 word 1 char selected");

    // Multi-paragraph document: selection char count MUST exclude newlines (`readmode.ts:48`).
    let (mut vcx2, handle2) = open_workspace(cx, "Morning sun\n\nSecond line", Prefs::default());
    let s_doc = snap(&mut vcx2, handle2);
    // "Morning sun" (11 chars, 2 words) + "Second line" (11 chars, 2 words) = 4 words 22 chars.
    assert_eq!(s_doc.chrome.wordcount_text, "4 words 22 chars");

    // Select all across the blank line: still 4 words 22 chars selected (NOT 24!).
    vcx2.simulate_keystrokes("cmd-a");
    vcx2.run_until_parked();
    let s_sel = snap(&mut vcx2, handle2);
    assert_eq!(s_sel.chrome.wordcount_text, "4 words 22 chars selected");
}

// ============================================================================
// #15: Bottom chrome active flags and Review badge count
// ============================================================================

#[gpui::test]
fn slice5_bottom_chrome_active_flags_and_review_badge_count(cx: &mut TestAppContext) {
    let (mut vcx, handle) = open_workspace(cx, "First paragraph with words.", Prefs::default());

    let s0 = snap(&mut vcx, handle);
    assert!(s0.chrome.alternates_active);
    assert!(!s0.chrome.lab_active);
    assert!(!s0.chrome.overflow_active);
    assert!(!s0.chrome.review_active);
    assert_eq!(s0.chrome.review_badge_count, 0);

    // Cmd+Shift+M toggles alternates_active.
    vcx.simulate_keystrokes("cmd-shift-m");
    vcx.run_until_parked();
    assert!(!snap(&mut vcx, handle).chrome.alternates_active);
    vcx.simulate_keystrokes("cmd-shift-m");
    vcx.run_until_parked();
    assert!(snap(&mut vcx, handle).chrome.alternates_active);

    // Cmd+K activates Lab, Esc closes it.
    vcx.simulate_keystrokes("cmd-k");
    vcx.run_until_parked();
    assert!(snap(&mut vcx, handle).chrome.lab_active);
    vcx.simulate_keystrokes("escape");
    vcx.run_until_parked();
    assert!(!snap(&mut vcx, handle).chrome.lab_active);

    // Cmd+Shift+D toggles Overflow; Cmd+Shift+C switches to Review.
    vcx.simulate_keystrokes("cmd-shift-d");
    vcx.run_until_parked();
    let s_ovf = snap(&mut vcx, handle);
    assert!(s_ovf.chrome.overflow_active);
    assert!(!s_ovf.chrome.review_active);

    vcx.simulate_keystrokes("cmd-shift-c");
    vcx.run_until_parked();
    let s_rev = snap(&mut vcx, handle);
    assert!(!s_rev.chrome.overflow_active);
    assert!(s_rev.chrome.review_active);

    // Seed 2 open review items -> badge count becomes 2.
    handle
        .update(&mut vcx, |ws, window, app_cx| {
            test_support::seed_reviews(
                ws,
                vec![
                    SeedReview {
                        quote: Some("First".into()),
                        replace: None,
                        body: "Tighten opening".into(),
                        author: Some("Editor".into()),
                    },
                    SeedReview {
                        quote: Some("words".into()),
                        replace: None,
                        body: "General note".into(),
                        author: Some("Editor".into()),
                    },
                ],
                window,
                app_cx,
            );
        })
        .expect("seed reviews");
    vcx.run_until_parked();
    assert_eq!(snap(&mut vcx, handle).chrome.review_badge_count, 2);

    // Resolving one item drops badge count to 1; resolving second drops to 0.
    vcx.simulate_keystrokes("ctrl-shift-e");
    vcx.run_until_parked();
    assert_eq!(snap(&mut vcx, handle).chrome.review_badge_count, 1);

    vcx.simulate_keystrokes("ctrl-shift-e");
    vcx.run_until_parked();
    assert_eq!(snap(&mut vcx, handle).chrome.review_badge_count, 0);
}

// ============================================================================
// #16: Vim mode badge visibility and Read Mode suppression
// ============================================================================

#[gpui::test]
fn slice5_vim_mode_badge_visibility_and_read_mode_suppression(cx: &mut TestAppContext) {
    // Vim off -> badge is None.
    let (mut vcx_off, handle_off) = open_workspace(cx, "Plain text", Prefs::default());
    assert_eq!(snap(&mut vcx_off, handle_off).chrome.vim_badge, None);

    // Vim on -> NORMAL, INSERT, VISUAL, and suppressed in Read Mode.
    let prefs = Prefs {
        vim_mode: true,
        ..Prefs::default()
    };
    let (mut vcx, handle) = open_workspace(cx, "Hello Vim world", prefs);
    assert_eq!(
        snap(&mut vcx, handle).chrome.vim_badge.as_deref(),
        Some("NORMAL")
    );

    vcx.simulate_keystrokes("i");
    vcx.run_until_parked();
    assert_eq!(
        snap(&mut vcx, handle).chrome.vim_badge.as_deref(),
        Some("INSERT")
    );

    vcx.simulate_keystrokes("escape");
    vcx.run_until_parked();
    assert_eq!(
        snap(&mut vcx, handle).chrome.vim_badge.as_deref(),
        Some("NORMAL")
    );

    vcx.simulate_keystrokes("v");
    vcx.run_until_parked();
    assert_eq!(
        snap(&mut vcx, handle).chrome.vim_badge.as_deref(),
        Some("VISUAL")
    );

    vcx.simulate_keystrokes("escape");
    vcx.run_until_parked();
    assert_eq!(
        snap(&mut vcx, handle).chrome.vim_badge.as_deref(),
        Some("NORMAL")
    );

    // Read Mode suppresses the Vim badge; leaving Read Mode restores it.
    vcx.simulate_keystrokes("cmd-shift-r");
    vcx.run_until_parked();
    assert_eq!(snap(&mut vcx, handle).chrome.vim_badge, None);

    vcx.simulate_keystrokes("cmd-shift-r");
    vcx.run_until_parked();
    assert_eq!(
        snap(&mut vcx, handle).chrome.vim_badge.as_deref(),
        Some("NORMAL")
    );
}

// ============================================================================
// #17: Hover tooltips, 200 ms instant sweep, and Read Mode / Share suppression
// ============================================================================

#[gpui::test]
fn slice5_tooltips_show_on_hover_instant_sweep_within_200ms_and_hide_in_read_mode(
    cx: &mut TestAppContext,
) {
    // >4000-char document so a bound `post` shortcut triggers the genuine
    // "too long" status note (`share.ts:37`, `CopyThenOpen`) without calling internal methods.
    let long_doc = "word ".repeat(900);
    let mut prefs = Prefs::default();
    prefs.keybindings.set("post", &["Ctrl+Shift+P"]).unwrap();
    let (mut vcx, handle) = open_workspace(cx, &long_doc, prefs);

    assert_eq!(snap(&mut vcx, handle).chrome.tooltip_text, None);

    // Save & Open chrome icons are absent: hovering their former slots shows no tooltip.
    move_mouse(&mut vcx, former_open_slot_center());
    assert_eq!(snap(&mut vcx, handle).chrome.tooltip_text, None);
    move_mouse(&mut vcx, former_share_slot_center());
    assert_eq!(snap(&mut vcx, handle).chrome.tooltip_text, None);

    // First hover on Lab -> stays hidden before 600 ms, then shows keysFor[0] ("Cmd+K") with normal entrance.
    move_mouse(&mut vcx, lab_center());
    assert_eq!(
        snap(&mut vcx, handle).chrome.tooltip_text,
        None,
        "hover tooltip must not appear immediately"
    );
    advance_ms(&mut vcx, 550);
    assert_eq!(
        snap(&mut vcx, handle).chrome.tooltip_text,
        None,
        "hover tooltip must stay hidden before 600 ms"
    );
    // Moving off before 600 ms cancels the pending hover cleanly.
    move_mouse(&mut vcx, neutral_center());
    advance_ms(&mut vcx, 300);
    assert_eq!(snap(&mut vcx, handle).chrome.tooltip_text, None);

    // Steady 600 ms hover on Lab -> shows "Cmd+K" with normal entrance (not instant).
    move_mouse(&mut vcx, lab_center());
    assert_eq!(snap(&mut vcx, handle).chrome.tooltip_text, None);
    advance_ms(&mut vcx, 600);
    let s1 = snap(&mut vcx, handle);
    assert_eq!(s1.chrome.tooltip_text.as_deref(), Some("Cmd+K"));
    assert!(!s1.chrome.tooltip_instant);

    // Sweep off visible Lab tooltip, wait 80 ms (< 200 ms), hover Alternates -> instant sweep ("Cmd+Shift+M").
    move_mouse(&mut vcx, neutral_center());
    advance_ms(&mut vcx, 80);
    move_mouse(&mut vcx, alternates_center());
    let s2 = snap(&mut vcx, handle);
    assert_eq!(s2.chrome.tooltip_text.as_deref(), Some("Cmd+Shift+M"));
    assert!(s2.chrome.tooltip_instant);

    // Sweep off Alternates, wait 250 ms (> 200 ms), hover Share at bottom-left -> waits 600 ms, then fresh non-instant entrance ("Share").
    move_mouse(&mut vcx, neutral_center());
    advance_ms(&mut vcx, 250);
    move_mouse(&mut vcx, share_center());
    assert_eq!(snap(&mut vcx, handle).chrome.tooltip_text, None);
    advance_ms(&mut vcx, 600);
    let s3 = snap(&mut vcx, handle);
    assert_eq!(s3.chrome.tooltip_text.as_deref(), Some("Share"));
    assert!(!s3.chrome.tooltip_instant);

    // Hovering WordCount never shows custom `#tooltip` (uses native title in original).
    move_mouse(&mut vcx, wordcount_center());
    assert_eq!(snap(&mut vcx, handle).chrome.tooltip_text, None);

    // Entering Read Mode clears stale hover and suppresses hover tooltips.
    advance_ms(&mut vcx, 250);
    move_mouse(&mut vcx, share_center());
    advance_ms(&mut vcx, 600);
    assert_eq!(
        snap(&mut vcx, handle).chrome.tooltip_text.as_deref(),
        Some("Share")
    );
    vcx.simulate_keystrokes("cmd-shift-r");
    vcx.run_until_parked();
    assert_eq!(snap(&mut vcx, handle).chrome.tooltip_text, None);

    // Leaving Read Mode does NOT resurrect stale hover tooltip.
    vcx.simulate_keystrokes("cmd-shift-r");
    vcx.run_until_parked();
    assert_eq!(snap(&mut vcx, handle).chrome.tooltip_text, None);

    // Trigger real Share "too long" status note via Ctrl+Shift+P: survives Read Mode & Share menu.
    vcx.simulate_keystrokes("ctrl-shift-p");
    vcx.run_until_parked();
    let expected_note = "Too long for X (4,499 / 280 chars)";
    assert_eq!(
        snap(&mut vcx, handle).chrome.tooltip_text.as_deref(),
        Some(expected_note)
    );

    // Entering Read Mode keeps status note visible (`chrome.css:253`).
    vcx.simulate_keystrokes("cmd-shift-r");
    vcx.run_until_parked();
    assert_eq!(
        snap(&mut vcx, handle).chrome.tooltip_text.as_deref(),
        Some(expected_note)
    );

    // Clicking wordcount exits Read Mode and clears the active note (`tooltips.ts:97`).
    click_at(&mut vcx, wordcount_center(), 1);
    assert_eq!(snap(&mut vcx, handle).chrome.tooltip_text, None);

    // Opening Share menu suppresses hover tooltips (`chrome.css:254`)...
    click_at(&mut vcx, share_center(), 1);
    move_mouse(&mut vcx, lab_center());
    assert!(matches!(
        snap(&mut vcx, handle).overlay,
        ActiveOverlay::Share { .. }
    ));
    assert_eq!(snap(&mut vcx, handle).chrome.tooltip_text, None);
}

// ============================================================================
// #18: Clicking chrome controls preserves editor caret & selection (`tooltips.ts:103`)
// ============================================================================

#[gpui::test]
fn slice5_chrome_click_preserves_editor_caret_and_selection(cx: &mut TestAppContext) {
    let (mut vcx, handle) = open_workspace(cx, "Morning sunlight hits the desk.", Prefs::default());

    // Move caret to start, then select the first 7 bytes ("Morning") via Shift+Right.
    vcx.simulate_keystrokes("cmd-left");
    for _ in 0..7 {
        vcx.simulate_keystrokes("shift-right");
    }
    vcx.run_until_parked();
    let before = snap(&mut vcx, handle);
    assert_eq!(before.selection, 0..7);
    assert_eq!(before.focus, FocusTarget::Editor);

    // Click Alternates toggle, Overflow toggle, and Wordcount twice.
    click_at(&mut vcx, alternates_center(), 1);
    click_at(&mut vcx, overflow_center(), 1);
    click_at(&mut vcx, wordcount_center(), 1);
    click_at(&mut vcx, wordcount_center(), 1);

    let after = snap(&mut vcx, handle);
    assert_eq!(after.selection, before.selection);
    assert_eq!(after.caret, before.caret);
    assert_eq!(after.focus, FocusTarget::Editor);
    assert_eq!(after.chrome.wordcount_text, "1 word 7 chars selected");
}

// ============================================================================
// #19: Exact-baseline chrome parity (blank-line selection stub + Runaway LinkedIn gag)
// ============================================================================

#[gpui::test]
fn slice5_exact_baseline_lab_menu_and_chrome_parity(cx: &mut TestAppContext) {
    // 1. Multi-paragraph partial range selection must NOT emit a stray selection rect on the empty blank line.
    let (mut vcx, handle) = open_workspace(cx, "First line\n\nSecond line", Prefs::default());
    vcx.simulate_keystrokes("cmd-up cmd-left right right");
    // Select from "rst line" across the blank line into "Sec" (non-blockwise multi-paragraph selection).
    for _ in 0..13 {
        vcx.simulate_keystrokes("shift-right");
    }
    vcx.run_until_parked();
    let s_sel = snap(&mut vcx, handle);
    assert_eq!(s_sel.chrome.wordcount_text, "3 words 11 chars selected");
    // Only the two non-empty lines should paint selection rects (never a stub on the blank line).
    assert_eq!(
        s_sel.selection_rects.len(),
        2,
        "empty blank line between paragraphs must not paint a selection stub: {:?}",
        s_sel.selection_rects
    );

    // 2. Runaway LinkedIn gag button activates when `prefs.linkedin_joke` is enabled and flees on approach.
    let mut prefs = Prefs {
        linkedin_joke: true,
        ..Prefs::default()
    };
    prefs.set_theme("thoughtbox-light");
    let (mut vcx_li, handle_li) = open_workspace(cx, "Light theme chrome check.", prefs);
    // Former LinkedIn slot (136, WIN_H - 32) is no longer near the shifted home slot.
    move_mouse(&mut vcx_li, point(px(136.0), px(WIN_H - 32.0)));
    assert!(
        !snap(&mut vcx_li, handle_li).animating,
        "former LinkedIn slot should not trigger flee after shifting next to Share"
    );
    // Approach default LinkedIn center (66, WIN_H - 32) right next to Share: triggers 280 ms hop animation.
    move_mouse(&mut vcx_li, point(px(66.0), px(WIN_H - 32.0)));
    let s_li = snap(&mut vcx_li, handle_li);
    assert!(
        s_li.animating,
        "approaching runaway LinkedIn button should start hop animation"
    );
    advance_ms(&mut vcx_li, 320);
    assert!(!snap(&mut vcx_li, handle_li).animating);
}

// ============================================================================
// #20: Top-right Shortcuts icon sits BEHIND right drawers (Review / Overflow),
// bottom-right drawer toggles stay clickable above them, and editor text does NOT shift.
// ============================================================================

#[gpui::test]
fn slice5_shortcuts_behind_right_drawers_and_editor_stays_stationary(cx: &mut TestAppContext) {
    let (mut vcx, handle) = open_workspace(
        cx,
        "Paragraph for drawer occlusion and zero-reflow verification.",
        Prefs::default(),
    );

    let baseline_line_x = snap(&mut vcx, handle)
        .visible_lines
        .first()
        .expect("visible line 0")
        .origin
        .x;

    // 1. With drawers closed, top-right Shortcuts icon is clickable.
    click_at(&mut vcx, shortcuts_center(), 1);
    assert_eq!(
        snap(&mut vcx, handle).overlay,
        ActiveOverlay::Shortcuts,
        "Shortcuts icon must open Keyboard Shortcuts when right drawers are closed"
    );
    vcx.simulate_keystrokes("escape");
    vcx.run_until_parked();
    assert_eq!(snap(&mut vcx, handle).overlay, ActiveOverlay::None);

    // 2. Open Review drawer -> `⌨` sits behind it (clicking top-right must NOT open Shortcuts),
    //    and editor prose x-origin does NOT shift left.
    click_at(&mut vcx, review_center(), 1);
    advance_ms(&mut vcx, 260);
    vcx.refresh().expect("refresh window");
    let rev_snap = snap(&mut vcx, handle);
    assert!(rev_snap.chrome.review_active);
    assert_eq!(
        rev_snap.visible_lines.first().expect("line 0").origin.x,
        baseline_line_x,
        "opening Review sidebar must NOT shift or reflow editor text horizontally"
    );
    click_at(&mut vcx, shortcuts_center(), 1);
    assert_eq!(
        snap(&mut vcx, handle).overlay,
        ActiveOverlay::None,
        "Shortcuts icon must be occluded behind open Review drawer"
    );

    // 3. Bottom-right Overflow toggle stays clickable ABOVE open Review drawer to switch drawers.
    click_at(&mut vcx, overflow_center(), 1);
    advance_ms(&mut vcx, 260);
    vcx.refresh().expect("refresh window");
    let ovf_snap = snap(&mut vcx, handle);
    assert!(ovf_snap.chrome.overflow_active);
    assert!(!ovf_snap.chrome.review_active);
    assert_eq!(
        ovf_snap.visible_lines.first().expect("line 0").origin.x,
        baseline_line_x,
        "opening Overflow sidebar must NOT shift or reflow editor text horizontally"
    );
    click_at(&mut vcx, shortcuts_center(), 1);
    assert_eq!(
        snap(&mut vcx, handle).overlay,
        ActiveOverlay::None,
        "Shortcuts icon must be occluded behind open Overflow drawer"
    );

    // 4. Clicking bottom-right Overflow toggle again closes the drawer, uncovering `⌨`.
    click_at(&mut vcx, overflow_center(), 1);
    advance_ms(&mut vcx, 220);
    vcx.refresh().expect("refresh window");
    assert!(!snap(&mut vcx, handle).chrome.overflow_active);
    click_at(&mut vcx, shortcuts_center(), 1);
    assert_eq!(
        snap(&mut vcx, handle).overlay,
        ActiveOverlay::Shortcuts,
        "Shortcuts icon must be clickable again once right drawers close"
    );
}

// ============================================================================
// #21: All 6 chrome icons show live keybinding tooltips reliably across caret
// blinks, direct A->B hops, badge hover, right drawers, clicks, and rebinds.
// ============================================================================

#[gpui::test]
fn slice5_all_chrome_icons_show_live_tooltips_across_blinks_drawers_clicks_and_rebinds(
    cx: &mut TestAppContext,
) {
    let prefs = Prefs {
        blink_caret: true,
        ..Prefs::default()
    };
    let (mut vcx, handle) = open_workspace(cx, "Steady chrome tooltip verification.", prefs);

    // 1. Hover every one of the 6 chrome icons with caret blinking active; verify
    //    each tooltip appears reliably and paints within safe viewport bounds.
    let icons = [
        ("Share", share_center(), "Share", false),
        ("Lens", lab_center(), "Cmd+K", false),
        ("Alternates", alternates_center(), "Cmd+Shift+M", false),
        ("Review", review_center(), "Cmd+Shift+C", false),
        ("Overflow", overflow_center(), "Cmd+Shift+D", false),
        ("Shortcuts", shortcuts_center(), "Shortcuts", true),
    ];
    for (name, pos, expected, below_titlebar) in icons {
        move_mouse(&mut vcx, neutral_center());
        advance_ms(&mut vcx, 250);
        move_mouse(&mut vcx, pos);
        // Step through several caret-blink redraw ticks before the 600 ms dwell completes.
        for _ in 0..5 {
            advance_ms(&mut vcx, 100);
        }
        assert_eq!(
            snap(&mut vcx, handle).chrome.tooltip_text,
            None,
            "{name} tooltip must stay hidden before 600 ms"
        );
        advance_ms(&mut vcx, 120);
        vcx.refresh().expect("refresh painted tooltip");
        assert_eq!(
            snap(&mut vcx, handle).chrome.tooltip_text.as_deref(),
            Some(expected),
            "{name} tooltip must show reliably even across caret blink redraws"
        );
        let tip_bounds = vcx
            .debug_bounds("chrome-hover-tooltip")
            .expect("chrome-hover-tooltip must paint");
        if below_titlebar {
            assert!(
                f32::from(tip_bounds.origin.y) >= 69.0,
                "Shortcuts tooltip ({tip_bounds:?}) must sit cleanly below the top-right icon & titlebar"
            );
        } else {
            assert!(
                f32::from(tip_bounds.bottom()) <= WIN_H - 36.0,
                "{name} tooltip ({tip_bounds:?}) must sit cleanly above the bottom chrome icon"
            );
        }
    }

    // 2. Direct A -> B hop (Review -> Overflow and Overflow -> Review without touching neutral)
    //    must NEVER drop icon B's tooltip due to icon A's leave event.
    move_mouse(&mut vcx, neutral_center());
    advance_ms(&mut vcx, 250);
    move_mouse(&mut vcx, review_center());
    advance_ms(&mut vcx, 200);
    move_mouse(&mut vcx, overflow_center());
    advance_ms(&mut vcx, 620);
    assert_eq!(
        snap(&mut vcx, handle).chrome.tooltip_text.as_deref(),
        Some("Cmd+Shift+D"),
        "direct Review -> Overflow hop must reliably show Overflow tooltip"
    );
    // Direct hop while visible switches instantly to Review.
    move_mouse(&mut vcx, review_center());
    assert_eq!(
        snap(&mut vcx, handle).chrome.tooltip_text.as_deref(),
        Some("Cmd+Shift+C"),
        "direct Overflow -> Review hop while visible must switch to Review tooltip"
    );

    // 3. Re-hovering the same icon multiple times works every single time.
    for round in 0..3 {
        move_mouse(&mut vcx, neutral_center());
        assert_eq!(snap(&mut vcx, handle).chrome.tooltip_text, None);
        advance_ms(&mut vcx, 250);
        move_mouse(&mut vcx, alternates_center());
        advance_ms(&mut vcx, 620);
        assert_eq!(
            snap(&mut vcx, handle).chrome.tooltip_text.as_deref(),
            Some("Cmd+Shift+M"),
            "re-hover round {round} on Alternates must show tooltip"
        );
    }

    // 4. Clicking an icon dismisses its tooltip immediately, and leaving + re-entering
    //    shows the tooltip reliably again (no GPUI hover_listener_state desync).
    click_at(&mut vcx, alternates_center(), 1);
    assert_eq!(
        snap(&mut vcx, handle).chrome.tooltip_text,
        None,
        "clicking Alternates must dismiss its tooltip immediately"
    );
    move_mouse(&mut vcx, neutral_center());
    advance_ms(&mut vcx, 250);
    move_mouse(&mut vcx, alternates_center());
    advance_ms(&mut vcx, 620);
    assert_eq!(
        snap(&mut vcx, handle).chrome.tooltip_text.as_deref(),
        Some("Cmd+Shift+M"),
        "re-hovering Alternates after clicking it must show tooltip again"
    );

    // 5. Seed an open Review item -> Review drawer opens automatically; verify Review & Overflow
    //    keep their tooltips above the drawer, badge region hits Review, and Shortcuts stays occluded.
    handle
        .update(&mut vcx, |ws, window, app_cx| {
            test_support::seed_reviews(
                ws,
                vec![SeedReview {
                    quote: Some("Steady".into()),
                    replace: None,
                    body: "Check badge hitbox".into(),
                    author: Some("Editor".into()),
                }],
                window,
                app_cx,
            );
        })
        .expect("seed review");
    advance_ms(&mut vcx, 260);
    vcx.refresh().expect("refresh open review drawer");
    assert!(snap(&mut vcx, handle).chrome.review_active);

    // Upper-right edge of the amber badge sits above the 18px icon at y = WIN_H - 23 - 18 - 3.
    move_mouse(&mut vcx, neutral_center());
    advance_ms(&mut vcx, 250);
    let badge_top = point(px(WIN_W - 60.0 - 2.0), px(WIN_H - 23.0 - 18.0 - 3.0));
    move_mouse(&mut vcx, badge_top);
    advance_ms(&mut vcx, 620);
    assert_eq!(
        snap(&mut vcx, handle).chrome.tooltip_text.as_deref(),
        Some("Cmd+Shift+C"),
        "hovering the Review open-count badge must show the Review keybinding tooltip even with Review drawer open"
    );
    move_mouse(&mut vcx, neutral_center());
    advance_ms(&mut vcx, 250);
    move_mouse(&mut vcx, overflow_center());
    advance_ms(&mut vcx, 620);
    assert_eq!(
        snap(&mut vcx, handle).chrome.tooltip_text.as_deref(),
        Some("Cmd+Shift+D"),
        "Overflow tooltip must still work while Review drawer is open"
    );
    move_mouse(&mut vcx, shortcuts_center());
    advance_ms(&mut vcx, 620);
    assert_eq!(
        snap(&mut vcx, handle).chrome.tooltip_text,
        None,
        "Shortcuts tooltip must stay suppressed while occluded behind Review drawer"
    );
    // Close Review drawer: badge hover continues working cleanly when closed too.
    click_at(&mut vcx, review_center(), 1);
    advance_ms(&mut vcx, 220);
    assert!(!snap(&mut vcx, handle).chrome.review_active);
    move_mouse(&mut vcx, neutral_center());
    advance_ms(&mut vcx, 250);
    move_mouse(&mut vcx, badge_top);
    advance_ms(&mut vcx, 620);
    assert_eq!(
        snap(&mut vcx, handle).chrome.tooltip_text.as_deref(),
        Some("Cmd+Shift+C"),
        "hovering the Review badge with drawer closed must show the Review keybinding tooltip"
    );

    // 6. Live keybinding rebinds immediately update every chrome icon's tooltip.
    let mut custom_prefs = Prefs::default();
    custom_prefs
        .keybindings
        .set("shortcuts", &["Cmd+Alt+/"])
        .unwrap();
    custom_prefs
        .keybindings
        .set("share", &["Cmd+Alt+S"])
        .unwrap();
    custom_prefs.keybindings.set("lab", &["Cmd+Alt+L"]).unwrap();
    let (mut vcx_rebind, handle_rebind) =
        open_workspace(cx, "Live rebind tooltip check.", custom_prefs);
    for (pos, expected) in [
        (shortcuts_center(), "Cmd+Alt+/"),
        (share_center(), "Cmd+Alt+S"),
        (lab_center(), "Cmd+Alt+L"),
    ] {
        move_mouse(&mut vcx_rebind, neutral_center());
        advance_ms(&mut vcx_rebind, 250);
        move_mouse(&mut vcx_rebind, pos);
        advance_ms(&mut vcx_rebind, 620);
        assert_eq!(
            snap(&mut vcx_rebind, handle_rebind)
                .chrome
                .tooltip_text
                .as_deref(),
            Some(expected),
            "rebound chrome icon tooltip must reflect live prefs.keybindings"
        );
    }
}
