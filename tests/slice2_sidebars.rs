//! Headless GPUI E2E tests for Sidebars (Alternatives, Overflow, Review).
//!
//! Drives real GPUI input events through `VisualTestContext` and asserts against
//! the split drawer model (`UiSnapshot.left_drawer: Option<AltPanelState>`,
//! `UiSnapshot.right_drawer: RightDrawer`), per-drawer `DrawerMotion` flags,
//! `sidebar_controls`, `alternatives_scope`, and hermetic `OutsideEffect` records.

use std::time::Duration;

use gpui::{
    Modifiers, MouseButton, MouseDownEvent, MouseUpEvent, Pixels, Point, TestAppContext,
    VisualTestContext, point, px, size,
};
use thoughtbox::app::test_support::{self, OutsideEffect, SeedReview};
use thoughtbox::app::{self, Launch};
use thoughtbox::prefs::Prefs;
use thoughtbox::state::{
    ActiveOverlay, AltPanelPhase, AltScope, FocusTarget, LabPhase, RightDrawer,
};
use thoughtbox::{UiSnapshot, Workspace};

fn open_test_workspace_with_prefs(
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

// Split drawer query helpers using final `left_drawer` / `right_drawer` seam fields.
fn has_alternatives(s: &UiSnapshot) -> bool {
    s.left_drawer.is_some()
}

fn alternatives_vid(s: &UiSnapshot) -> Option<&str> {
    s.left_drawer.as_ref().map(|st| st.vid.as_str())
}

fn is_overflow_open(s: &UiSnapshot) -> bool {
    s.right_drawer == RightDrawer::Overflow
}

fn is_review_open(s: &UiSnapshot) -> bool {
    s.right_drawer == RightDrawer::Review
}

fn snap(vcx: &mut VisualTestContext, handle: gpui::WindowHandle<Workspace>) -> UiSnapshot {
    handle
        .update(vcx, |view, window, app_cx| view.snapshot(window, app_cx))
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

fn advance_ms(vcx: &mut VisualTestContext, ms: u64) {
    vcx.executor().advance_clock(Duration::from_millis(ms));
    vcx.run_until_parked();
}

// ============================================================================
// 1. Drawer motion (ORIGINAL-BEHAVIOUR.md §5)
// ============================================================================

/// §5: Alternatives drawer (`#panel`) animates in over 220 ms and out over 160 ms.
#[gpui::test]
fn slice2_drawer_motion_alternatives_220ms_in_160ms_out(cx: &mut TestAppContext) {
    let (mut vcx, handle) = open_test_workspace(cx, "Morning sunlight hits the desk.");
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
    let opened = snap(&mut vcx, handle);
    assert!(has_alternatives(&opened));
    assert!(
        opened.drawer_motion.alternatives_animating,
        "Alternatives drawer open must start 220 ms alternatives_animating tween immediately"
    );
    assert!(
        !opened.drawer_motion.overflow_animating && !opened.drawer_motion.review_animating,
        "opening Alternatives must not animate Overflow or Review"
    );
    advance_ms(&mut vcx, 110);
    assert!(
        snap(&mut vcx, handle).drawer_motion.alternatives_animating,
        "Alternatives drawer open must still animate at 110 ms (< 220 ms)"
    );
    advance_ms(&mut vcx, 140);
    assert!(
        !snap(&mut vcx, handle).drawer_motion.alternatives_animating,
        "Alternatives drawer open must settle after 250 ms (> 220 ms)"
    );

    vcx.simulate_keystrokes("escape");
    let closed = snap(&mut vcx, handle);
    assert!(!has_alternatives(&closed));
    assert!(
        closed.drawer_motion.alternatives_animating,
        "Alternatives drawer close must start 160 ms alternatives_animating tween immediately"
    );
    advance_ms(&mut vcx, 80);
    assert!(
        snap(&mut vcx, handle).drawer_motion.alternatives_animating,
        "Alternatives drawer close must still animate at 80 ms (< 160 ms)"
    );
    advance_ms(&mut vcx, 110);
    assert!(
        !snap(&mut vcx, handle).drawer_motion.alternatives_animating,
        "Alternatives drawer close must settle after 190 ms (> 160 ms)"
    );
}

/// §5: Review drawer (`#review`) animates in over 220 ms and out over 160 ms (and ignores Esc).
#[gpui::test]
fn slice2_drawer_motion_review_220ms_in_160ms_out(cx: &mut TestAppContext) {
    let (mut vcx, handle) = open_test_workspace(cx, "Review drawer motion timing.");

    vcx.simulate_keystrokes("cmd-shift-c");
    let opened = snap(&mut vcx, handle);
    assert!(is_review_open(&opened));
    assert!(opened.drawer_motion.review_animating);
    assert!(
        !opened.drawer_motion.overflow_animating && !opened.drawer_motion.alternatives_animating,
        "opening Review must not animate Overflow or Alternatives"
    );
    advance_ms(&mut vcx, 110);
    assert!(snap(&mut vcx, handle).drawer_motion.review_animating);
    advance_ms(&mut vcx, 140);
    assert!(!snap(&mut vcx, handle).drawer_motion.review_animating);

    // Close Review via Esc (160 ms out) per smart right-sidebar Esc cascade.
    vcx.simulate_keystrokes("escape");
    let closed = snap(&mut vcx, handle);
    assert_eq!(closed.right_drawer, RightDrawer::None);
    assert!(closed.drawer_motion.review_animating);
    advance_ms(&mut vcx, 80);
    assert!(snap(&mut vcx, handle).drawer_motion.review_animating);
    advance_ms(&mut vcx, 110);
    assert!(!snap(&mut vcx, handle).drawer_motion.review_animating);
}

/// §5: Changing sidebar width (`Default` <-> `Wide`) animates over 180 ms drawer easing.
#[gpui::test]
fn slice2_drawer_width_change_animates_180ms(cx: &mut TestAppContext) {
    let (mut vcx, handle) = open_test_workspace(cx, "Sidebar width change timing.");
    vcx.simulate_keystrokes("cmd-shift-d");
    advance_ms(&mut vcx, 260);
    let settled = snap(&mut vcx, handle);
    assert!(is_overflow_open(&settled));
    assert!(!settled.drawer_motion.overflow_animating);
    assert!(!settled.drawer_motion.width_animating);

    handle
        .update(&mut vcx, |ws, w, app_cx| {
            test_support::set_sidebar_width(ws, true, w, app_cx);
        })
        .expect("workspace window should remain open");
    vcx.run_until_parked();
    assert!(
        snap(&mut vcx, handle).drawer_motion.width_animating,
        "width_animating must start immediately when sidebar width toggles"
    );
    advance_ms(&mut vcx, 90);
    assert!(
        snap(&mut vcx, handle).drawer_motion.width_animating,
        "width_animating must still be active at 90 ms (< 180 ms)"
    );
    advance_ms(&mut vcx, 120);
    assert!(
        !snap(&mut vcx, handle).drawer_motion.width_animating,
        "width_animating must settle after 210 ms (> 180 ms)"
    );
}

// ============================================================================
// 2. Alternatives panel (ORIGINAL-BEHAVIOUR.md §§1, 2, 5 & oq5)
// ============================================================================

/// §2 (`web/src/features/panel.ts:472-475`): Backspace on an empty draft row moves focus up
/// to the previous row, while Backspace on a non-empty row edits text normally.
#[gpui::test]
fn slice2_alternatives_backspace_on_empty_draft_row_moves_up(cx: &mut TestAppContext) {
    let (mut vcx, handle) = open_test_workspace(cx, "Morning sunlight hits the desk.");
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
    vcx.simulate_input("Dawn");
    vcx.simulate_keystrokes("enter");
    let at_empty_draft = snap(&mut vcx, handle);
    assert_eq!(at_empty_draft.focus, FocusTarget::AlternativesRow(2));
    assert_eq!(at_empty_draft.sidebar_input_text.as_deref(), Some(""));

    // Backspace on empty draft row 2 must move focus up to row 1 ("Dawn").
    vcx.simulate_keystrokes("backspace");
    let moved_up = snap(&mut vcx, handle);
    assert_eq!(
        moved_up.focus,
        FocusTarget::AlternativesRow(1),
        "Backspace on empty draft row must move focus up to row 1, got {:?}",
        moved_up.focus
    );
    assert_eq!(
        moved_up.sidebar_input_text.as_deref(),
        Some("Dawn"),
        "focusing row 1 via empty-draft Backspace should expose 'Dawn', got {:?}",
        moved_up.sidebar_input_text
    );

    // Backspace on non-empty row 1 must delete one char ("Daw"), not jump to row 0.
    vcx.simulate_keystrokes("backspace");
    let edited = snap(&mut vcx, handle);
    assert_eq!(edited.focus, FocusTarget::AlternativesRow(1));
    assert_eq!(edited.sidebar_input_text.as_deref(), Some("Daw"));
}

/// §2 & §6 (`web/src/features/panel.ts:182,294-297`): Typing `??` into the empty Alternatives
/// draft row starts the asking state (`AltPanelPhase::AskingAi`) without hitting the network.
#[gpui::test]
fn slice2_alternatives_double_question_starts_asking_state(cx: &mut TestAppContext) {
    let (mut vcx, handle) = open_test_workspace(cx, "Morning sunlight hits the desk.");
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
    assert!(has_alternatives(&snap(&mut vcx, handle)));

    // Typing `??` directly into the empty draft row triggers AI asking immediately (no `?? AI` button).
    vcx.simulate_input("??");
    let asking = snap(&mut vcx, handle);
    match &asking.left_drawer {
        Some(st) => {
            assert_eq!(
                st.phase,
                AltPanelPhase::AskingAi,
                "typing '??' in empty draft row must enter AltPanelPhase::AskingAi, got {:?}",
                st.phase
            );
        }
        None => panic!("expected Alternatives left_drawer in AskingAi phase, got None"),
    }
}

/// §5: Typing `??` records an `OutsideEffect::AiRequest` in hermetic mode (never hits network),
/// and arriving AI suggestions animate in over 160 ms (`drawer_motion.ai_row_arriving`).
#[gpui::test]
fn slice2_alternatives_ai_outside_effect_and_row_arrive_160ms(cx: &mut TestAppContext) {
    let (mut vcx, handle) = open_test_workspace(cx, "Morning sunlight hits the desk.");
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
    vcx.simulate_input("??");

    let effects = recorded_effects(&mut vcx, handle);
    assert!(
        effects
            .iter()
            .any(|e| matches!(e, OutsideEffect::AiRequest(_))),
        "typing '??' in hermetic mode must record OutsideEffect::AiRequest, got {effects:?}"
    );

    handle
        .update(&mut vcx, |ws, w, app_cx| {
            test_support::deliver_ai_suggestion(ws, "Daybreak", w, app_cx);
        })
        .expect("workspace window should remain open");
    vcx.run_until_parked();

    let arrived = snap(&mut vcx, handle);
    assert!(
        arrived
            .sidebar_rows
            .iter()
            .any(|r| r.text.contains("Daybreak")),
        "delivered AI suggestion 'Daybreak' must appear in sidebar_rows, got {:?}",
        arrived.sidebar_rows
    );
    assert!(
        arrived.drawer_motion.ai_row_arriving,
        "ai_row_arriving must start 160 ms tween immediately on suggestion delivery"
    );
    advance_ms(&mut vcx, 80);
    assert!(
        snap(&mut vcx, handle).drawer_motion.ai_row_arriving,
        "ai_row_arriving must still animate at 80 ms (< 160 ms)"
    );
    advance_ms(&mut vcx, 110);
    assert!(
        !snap(&mut vcx, handle).drawer_motion.ai_row_arriving,
        "ai_row_arriving must settle after 190 ms (> 160 ms)"
    );
}

/// §5 (`web/src/features/panel.ts:347-350`): Retargeting Alternatives to another word fades
/// the panel rows in over 130 ms (`drawer_motion.rows_fading`).
#[gpui::test]
fn slice2_alternatives_retarget_fades_rows_130ms(cx: &mut TestAppContext) {
    let (mut vcx, handle) = open_test_workspace(cx, "Morning waits.\n\nCoffee cools.");
    let initial = snap(&mut vcx, handle);
    let first = *initial.visible_lines.first().expect("line 0");

    click_at(
        &mut vcx,
        point(
            first.origin.x + px(16.0),
            first.origin.y + first.size.height * 0.5,
        ),
        1,
        Modifiers::none(),
    );
    vcx.simulate_keystrokes("cmd-shift-a");
    advance_ms(&mut vcx, 260);
    let before_vid = alternatives_vid(&snap(&mut vcx, handle))
        .expect("Alternatives must be open")
        .to_string();

    // Switching scope with Tab retargets Alternatives to a different group and runs the 130 ms fade.
    vcx.simulate_keystrokes("tab");
    let retargeted = snap(&mut vcx, handle);
    assert_ne!(
        alternatives_vid(&retargeted),
        Some(before_vid.as_str()),
        "rescoping Alternatives must retarget to a different group"
    );
    assert!(
        retargeted.drawer_motion.rows_fading,
        "retargeting Alternatives must start 130 ms rows_fading tween immediately"
    );
    advance_ms(&mut vcx, 65);
    assert!(
        snap(&mut vcx, handle).drawer_motion.rows_fading,
        "rows_fading must still animate at 65 ms (< 130 ms)"
    );
    advance_ms(&mut vcx, 95);
    assert!(
        !snap(&mut vcx, handle).drawer_motion.rows_fading,
        "rows_fading must settle after 160 ms (> 130 ms)"
    );
}

/// §5 (`web/styles/panels.css:239-252`): Submitting a duplicate/rejected row in Alternatives
/// rejects the duplicate and triggers the 280 ms horizontal shake (`drawer_motion.row_shaking`).
#[gpui::test]
fn slice2_alternatives_duplicate_row_rejected_and_shakes_280ms(cx: &mut TestAppContext) {
    let (mut vcx, handle) = open_test_workspace(cx, "Morning sunlight hits the desk.");
    let initial = snap(&mut vcx, handle);
    let line0 = initial.visible_lines.first().expect("line 0");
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
    let rows_before = snap(&mut vcx, handle).sidebar_rows.len();
    vcx.simulate_input("Morning");
    vcx.simulate_keystrokes("enter");

    let rejected = snap(&mut vcx, handle);
    assert_eq!(
        rejected.sidebar_rows.len(),
        rows_before,
        "duplicate variant 'Morning' must not add a new row"
    );
    assert!(
        rejected.drawer_motion.row_shaking,
        "duplicate submission must start 280 ms row_shaking tween immediately"
    );
    advance_ms(&mut vcx, 140);
    assert!(
        snap(&mut vcx, handle).drawer_motion.row_shaking,
        "row_shaking must still animate at 140 ms (< 280 ms)"
    );
    advance_ms(&mut vcx, 170);
    assert!(
        !snap(&mut vcx, handle).drawer_motion.row_shaking,
        "row_shaking must settle after 310 ms (> 280 ms)"
    );
}

/// §2 (`web/src/features/panel.ts:416-476`): `Tab` / `Shift+Tab` inside an Alternatives row
/// cycles scope `Word` -> `Sentence` -> `Paragraph` -> `Word` (wrapping in both directions).
#[gpui::test]
fn slice2_alternatives_tab_shift_tab_cycles_scope_with_wrap(cx: &mut TestAppContext) {
    let (mut vcx, handle) = open_test_workspace(cx, "Morning sunlight hits the desk.");
    let initial = snap(&mut vcx, handle);
    let line0 = initial.visible_lines.first().expect("line 0");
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

    assert_eq!(
        snap(&mut vcx, handle).alternatives_scope,
        Some(AltScope::Word)
    );
    vcx.simulate_keystrokes("tab");
    assert_eq!(
        snap(&mut vcx, handle).alternatives_scope,
        Some(AltScope::Sentence)
    );
    vcx.simulate_keystrokes("tab");
    assert_eq!(
        snap(&mut vcx, handle).alternatives_scope,
        Some(AltScope::Paragraph)
    );
    vcx.simulate_keystrokes("tab");
    assert_eq!(
        snap(&mut vcx, handle).alternatives_scope,
        Some(AltScope::Word)
    );
    vcx.simulate_keystrokes("shift-tab");
    assert_eq!(
        snap(&mut vcx, handle).alternatives_scope,
        Some(AltScope::Paragraph)
    );
}

/// Reproduces Iury's exact bug report:
/// 1. Open Alternatives on word "something"
/// 2. Type "therefore" char-by-char (no Enter!)
/// 3. Press Tab (Word -> Sentence), Tab (Sentence -> Paragraph), Tab (Paragraph -> Word)
/// 4. Assert BOTH "something" and "therefore" remain intact in the Word group & panel rows.
#[gpui::test]
fn slice2_alternatives_tab_scope_cycle_preserves_typed_word_variants(cx: &mut TestAppContext) {
    let body = "Today I'd like to take a look at how that article has aged. I wasn't trying to predict anything, but it's useful today something trajectory.";
    let (mut vcx, handle) = open_test_workspace(cx, body);
    let word_start = body.find("something").expect("word in fixture");
    let word_bounds = handle
        .update(&mut vcx, |ws, _w, app_cx| {
            test_support::editor_text_bounds(
                ws,
                word_start..(word_start + "something".len()),
                app_cx,
            )
        })
        .expect("window open")
        .expect("word bounds");
    click_at(
        &mut vcx,
        point(
            word_bounds.origin.x + word_bounds.size.width * 0.5,
            word_bounds.origin.y + word_bounds.size.height * 0.5,
        ),
        1,
        Modifiers::none(),
    );

    vcx.simulate_keystrokes("cmd-shift-a");
    let opened = snap(&mut vcx, handle);
    assert_eq!(opened.alternatives_scope, Some(AltScope::Word));
    let word_vid = alternatives_vid(&opened).expect("word vid").to_string();
    assert_eq!(
        opened
            .sidebar_rows
            .iter()
            .map(|r| r.text.as_str())
            .collect::<Vec<_>>(),
        vec!["something", ""]
    );

    // Type "therefore" char-by-char WITHOUT pressing Enter.
    for ch in "therefore".chars() {
        vcx.simulate_input(&ch.to_string());
    }
    let after_type = snap(&mut vcx, handle);
    assert_eq!(
        after_type
            .sidebar_rows
            .iter()
            .map(|r| r.text.as_str())
            .collect::<Vec<_>>(),
        vec!["something", "therefore"],
        "live typing must immediately sync sidebar_rows on every character"
    );
    assert!(
        after_type
            .markdown
            .contains("useful today therefore trajectory."),
        "document text must update live to 'therefore', got {:?}",
        after_type.markdown
    );

    // Tab: Word -> Sentence
    vcx.simulate_keystrokes("tab");
    let sentence_snap = snap(&mut vcx, handle);
    assert_eq!(sentence_snap.alternatives_scope, Some(AltScope::Sentence));
    assert!(
        sentence_snap
            .sidebar_rows
            .first()
            .is_some_and(|r| r.text.contains("useful today therefore trajectory.")),
        "Sentence scope must show current active text with 'therefore', got {:?}",
        sentence_snap.sidebar_rows
    );

    // Tab: Sentence -> Paragraph
    vcx.simulate_keystrokes("tab");
    let para_snap = snap(&mut vcx, handle);
    assert_eq!(para_snap.alternatives_scope, Some(AltScope::Paragraph));

    // Tab: Paragraph -> Word -> MUST return to the SAME Word group with BOTH variants intact!
    vcx.simulate_keystrokes("tab");
    let back_to_word = snap(&mut vcx, handle);
    assert_eq!(back_to_word.alternatives_scope, Some(AltScope::Word));
    assert_eq!(
        alternatives_vid(&back_to_word),
        Some(word_vid.as_str()),
        "tabbing back to Word must resolve the original Word group, not recreate a singleton"
    );
    assert_eq!(
        back_to_word
            .sidebar_rows
            .iter()
            .map(|r| r.text.as_str())
            .collect::<Vec<_>>(),
        vec!["something", "therefore"],
        "tabbing Word -> Sentence -> Paragraph -> Word must preserve BOTH 'something' and 'therefore'"
    );
    assert_eq!(
        back_to_word.focus,
        FocusTarget::AlternativesRow(1),
        "re-entering Word group must focus the active variant row ('therefore')"
    );
    assert_eq!(
        back_to_word.sidebar_input_text.as_deref(),
        Some("therefore")
    );
}

/// Typing in Sentence scope (with spaces, no Enter), tabbing Paragraph -> Word -> Sentence
/// preserves both Sentence variants; and Word + Sentence variants coexist when both are saved.
#[gpui::test]
fn slice2_alternatives_sentence_and_word_variants_coexist_across_tabs(cx: &mut TestAppContext) {
    let body = "First sentence here. It is useful today something trajectory.";
    let (mut vcx, handle) = open_test_workspace(cx, body);
    let word_start = body.find("something").expect("word in fixture");
    let word_bounds = handle
        .update(&mut vcx, |ws, _w, app_cx| {
            test_support::editor_text_bounds(
                ws,
                word_start..(word_start + "something".len()),
                app_cx,
            )
        })
        .expect("window open")
        .expect("word bounds");
    click_at(
        &mut vcx,
        point(
            word_bounds.origin.x + word_bounds.size.width * 0.5,
            word_bounds.origin.y + word_bounds.size.height * 0.5,
        ),
        1,
        Modifiers::none(),
    );

    // Save Word alternative "therefore" (no Enter).
    vcx.simulate_keystrokes("cmd-shift-a");
    for ch in "therefore".chars() {
        vcx.simulate_input(&ch.to_string());
    }

    // Tab to Sentence and type a multi-word alternative (with spaces, no Enter).
    vcx.simulate_keystrokes("tab");
    assert_eq!(
        snap(&mut vcx, handle).alternatives_scope,
        Some(AltScope::Sentence)
    );
    for ch in "Another clear sentence.".chars() {
        vcx.simulate_input(&ch.to_string());
    }
    let after_sent = snap(&mut vcx, handle);
    assert_eq!(
        after_sent
            .sidebar_rows
            .iter()
            .map(|r| r.text.as_str())
            .collect::<Vec<_>>(),
        vec![
            "It is useful today therefore trajectory.",
            "Another clear sentence."
        ]
    );

    // Tab: Sentence -> Paragraph -> Word -> Sentence -> BOTH Sentence variants preserved!
    vcx.simulate_keystrokes("tab");
    assert_eq!(
        snap(&mut vcx, handle).alternatives_scope,
        Some(AltScope::Paragraph)
    );
    vcx.simulate_keystrokes("tab");
    assert_eq!(
        snap(&mut vcx, handle).alternatives_scope,
        Some(AltScope::Word)
    );
    vcx.simulate_keystrokes("tab");
    let back_to_sent = snap(&mut vcx, handle);
    assert_eq!(back_to_sent.alternatives_scope, Some(AltScope::Sentence));
    assert_eq!(
        back_to_sent
            .sidebar_rows
            .iter()
            .map(|r| r.text.as_str())
            .collect::<Vec<_>>(),
        vec![
            "It is useful today therefore trajectory.",
            "Another clear sentence."
        ],
        "both Sentence variants must survive Paragraph -> Word -> Sentence cycle"
    );

    // Step Up to Sentence variant 0 -> restores the inner Word group!
    vcx.simulate_keystrokes("up");
    assert!(
        snap(&mut vcx, handle)
            .markdown
            .contains("It is useful today therefore trajectory.")
    );
    // Shift+Tab back to Word -> BOTH Word variants are STILL intact!
    vcx.simulate_keystrokes("shift-tab");
    let back_to_word = snap(&mut vcx, handle);
    assert_eq!(back_to_word.alternatives_scope, Some(AltScope::Word));
    assert_eq!(
        back_to_word
            .sidebar_rows
            .iter()
            .map(|r| r.text.as_str())
            .collect::<Vec<_>>(),
        vec!["something", "therefore"],
        "inner Word variants must be restored intact when returning from Sentence variant 0"
    );
}

/// Typing an alternative without pressing Enter and closing with Esc saves the variant;
/// reopening Alternatives on that word shows both variants, and shrinking a word stays on-spot.
#[gpui::test]
fn slice2_alternatives_esc_saves_without_enter_and_short_variant_keeps_spot(
    cx: &mut TestAppContext,
) {
    let body = "It is useful today something trajectory.";
    let (mut vcx, handle) = open_test_workspace(cx, body);
    let word_start = body.find("something").expect("word in fixture");
    let word_bounds = handle
        .update(&mut vcx, |ws, _w, app_cx| {
            test_support::editor_text_bounds(
                ws,
                word_start..(word_start + "something".len()),
                app_cx,
            )
        })
        .expect("window open")
        .expect("word bounds");
    // Click near the END of "something" so a shorter variant ("so") would strand an unanchored caret.
    click_at(
        &mut vcx,
        point(
            word_bounds.origin.x + word_bounds.size.width * 0.85,
            word_bounds.origin.y + word_bounds.size.height * 0.5,
        ),
        1,
        Modifiers::none(),
    );

    vcx.simulate_keystrokes("cmd-shift-a");
    for ch in "so".chars() {
        vcx.simulate_input(&ch.to_string());
    }
    // Cycle Sentence -> Paragraph -> Word with a much shorter variant ("so" vs "something").
    vcx.simulate_keystrokes("tab");
    vcx.simulate_keystrokes("tab");
    vcx.simulate_keystrokes("tab");
    let cycled = snap(&mut vcx, handle);
    assert_eq!(cycled.alternatives_scope, Some(AltScope::Word));
    assert_eq!(
        cycled
            .sidebar_rows
            .iter()
            .map(|r| r.text.as_str())
            .collect::<Vec<_>>(),
        vec!["something", "so"],
        "shorter variant must stay anchored on its own Word group across Tab cycle"
    );

    // Press Esc WITHOUT pressing Enter -> panel closes AND variant stays saved in the document.
    vcx.simulate_keystrokes("escape");
    let closed = snap(&mut vcx, handle);
    assert!(!has_alternatives(&closed));
    assert!(
        closed.markdown.contains("useful today so trajectory."),
        "Esc after live typing must keep the typed alternative saved, got {:?}",
        closed.markdown
    );

    // Click on "so" and reopen Alternatives -> both "something" and "so" must still exist.
    let so_bounds = handle
        .update(&mut vcx, |ws, _w, app_cx| {
            test_support::editor_text_bounds(ws, word_start..(word_start + "so".len()), app_cx)
        })
        .expect("window open")
        .expect("so bounds");
    click_at(
        &mut vcx,
        point(
            so_bounds.origin.x + so_bounds.size.width * 0.5,
            so_bounds.origin.y + so_bounds.size.height * 0.5,
        ),
        1,
        Modifiers::none(),
    );
    vcx.simulate_keystrokes("cmd-shift-a");
    let reopened = snap(&mut vcx, handle);
    assert_eq!(
        reopened
            .sidebar_rows
            .iter()
            .map(|r| r.text.as_str())
            .collect::<Vec<_>>(),
        vec!["something", "so"],
        "reopening Alternatives after Esc must still show both saved variants"
    );
}

// ============================================================================
// 3. Overflow sidebar (ORIGINAL-BEHAVIOUR.md §§1, 2)
// ============================================================================

/// §2: `Ctrl+Shift+X` stashes the current editor selection into Overflow (removing it from
/// the page and opening Overflow); focusing Overflow and pressing `Ctrl+Return` moves the
/// selected Overflow text back into the page.
#[gpui::test]
fn slice2_overflow_stash_selection_and_ctrl_return_moves_into_page(cx: &mut TestAppContext) {
    let (mut vcx, handle) = open_test_workspace(cx, "Morning sunlight hits the desk.");
    let initial = snap(&mut vcx, handle);
    let line0 = initial.visible_lines.first().expect("visible line 0");

    // Double-click "Morning" and stash it with Ctrl+Shift+X.
    click_at(
        &mut vcx,
        point(
            line0.origin.x + px(16.0),
            line0.origin.y + line0.size.height * 0.5,
        ),
        2,
        Modifiers::none(),
    );
    let selected = snap(&mut vcx, handle);
    assert_eq!(&selected.markdown[selected.selection.clone()], "Morning");

    vcx.simulate_keystrokes("cmd-shift-x");
    let stashed = snap(&mut vcx, handle);
    assert!(
        is_overflow_open(&stashed),
        "Ctrl+Shift+X must open Overflow drawer, got {:?}",
        stashed.right_drawer
    );
    let body_line = stashed.markdown.lines().next().unwrap_or("");
    assert!(
        !body_line.contains("Morning"),
        "Ctrl+Shift+X must remove stashed word from the editor body, got {body_line:?}"
    );

    // Click into Overflow textarea, verify "Morning" is there, select all, and Ctrl+Return to use it.
    click_at(&mut vcx, point(px(1140.0), px(300.0)), 1, Modifiers::none());
    let in_overflow = snap(&mut vcx, handle);
    assert_eq!(in_overflow.focus, FocusTarget::OverflowField);
    assert!(
        in_overflow
            .sidebar_input_text
            .as_deref()
            .unwrap_or("")
            .contains("Morning"),
        "stashed text 'Morning' must appear in Overflow textarea, got {:?}",
        in_overflow.sidebar_input_text
    );

    vcx.simulate_keystrokes("cmd-a");
    vcx.simulate_keystrokes("cmd-enter");
    let used = snap(&mut vcx, handle);
    let restored_body = used.markdown.lines().next().unwrap_or("");
    assert!(
        restored_body.contains("Morning"),
        "Ctrl+Return in Overflow must move selected text back into the page, got {restored_body:?}"
    );
}

/// §2: Undo (`Cmd+Z`) after editing/stashing in Overflow uses the shared document history.
#[gpui::test]
fn slice2_overflow_undo_uses_document_history(cx: &mut TestAppContext) {
    let original = "Morning sunlight hits the desk.";
    let (mut vcx, handle) = open_test_workspace(cx, original);
    let initial = snap(&mut vcx, handle);
    let line0 = initial.visible_lines.first().expect("visible line 0");

    // Stash "Morning" via Ctrl+Shift+X, then focus Overflow and press Cmd+Z.
    click_at(
        &mut vcx,
        point(
            line0.origin.x + px(16.0),
            line0.origin.y + line0.size.height * 0.5,
        ),
        2,
        Modifiers::none(),
    );
    vcx.simulate_keystrokes("cmd-shift-x");
    click_at(&mut vcx, point(px(1140.0), px(300.0)), 1, Modifiers::none());
    assert_eq!(snap(&mut vcx, handle).focus, FocusTarget::OverflowField);

    vcx.simulate_keystrokes("cmd-z");
    let undone = snap(&mut vcx, handle);
    assert_eq!(
        undone.markdown.lines().next(),
        Some(original),
        "Cmd+Z while Overflow is focused must undo through shared document history, got {:?}",
        undone.markdown
    );
    assert_eq!(
        undone.sidebar_input_text.as_deref().unwrap_or("").trim(),
        "",
        "undoing stash via document history must also remove the stashed text from Overflow"
    );
}

// ============================================================================
// 4. Review sidebar (ORIGINAL-BEHAVIOUR.md §§2, 5, 6)
// ============================================================================

/// §2 & §5: Review cards arrive over 160 ms (`review_card_arriving`); global review chords
/// `Ctrl+Shift+]` (next), `Ctrl+Shift+[` (previous), `Ctrl+Shift+Return` (apply), and
/// `Ctrl+Shift+E` (resolve) operate while editor focus stays intact.
#[gpui::test]
fn slice2_review_chords_next_prev_apply_resolve_and_card_arrive_160ms(cx: &mut TestAppContext) {
    let (mut vcx, handle) =
        open_test_workspace(cx, "Morning sunlight keeps the workbench warm and steady.");
    vcx.simulate_keystrokes("cmd-shift-c");
    advance_ms(&mut vcx, 260);
    assert!(is_review_open(&snap(&mut vcx, handle)));
    assert_eq!(snap(&mut vcx, handle).focus, FocusTarget::Editor);

    handle
        .update(&mut vcx, |ws, w, app_cx| {
            test_support::seed_reviews(
                ws,
                vec![
                    SeedReview {
                        quote: Some("keeps".to_string()),
                        replace: Some("holds onto".to_string()),
                        body: "Tighter verb choice.".to_string(),
                        author: Some("Reviewer".to_string()),
                    },
                    SeedReview {
                        quote: Some("workbench".to_string()),
                        replace: None,
                        body: "Strong metaphor; keep concrete.".to_string(),
                        author: Some("Reviewer".to_string()),
                    },
                ],
                w,
                app_cx,
            );
        })
        .expect("workspace window should remain open");
    vcx.run_until_parked();

    let seeded = snap(&mut vcx, handle);
    assert_eq!(seeded.review_open_count, 2);
    assert!(
        seeded.drawer_motion.review_card_arriving,
        "seeding review cards must start 160 ms review_card_arriving tween"
    );
    advance_ms(&mut vcx, 80);
    assert!(
        snap(&mut vcx, handle).drawer_motion.review_card_arriving,
        "review_card_arriving must still animate at 80 ms (< 160 ms)"
    );
    advance_ms(&mut vcx, 110);
    assert!(
        !snap(&mut vcx, handle).drawer_motion.review_card_arriving,
        "review_card_arriving must settle after 190 ms (> 160 ms)"
    );

    // Step through review cards with Ctrl+Shift+] and Ctrl+Shift+[ while editor stays focused.
    vcx.simulate_keystrokes("ctrl-shift-]");
    let first_active = snap(&mut vcx, handle);
    assert_eq!(first_active.focus, FocusTarget::Editor);
    let id1 = first_active
        .active_review_id
        .clone()
        .expect("Ctrl+Shift+] must activate a review card");
    vcx.simulate_keystrokes("ctrl-shift-]");
    let id2 = snap(&mut vcx, handle)
        .active_review_id
        .expect("second Ctrl+Shift+] must advance to second review card");
    assert_ne!(id1, id2, "Ctrl+Shift+] must advance active_review_id");
    vcx.simulate_keystrokes("ctrl-shift-[");
    assert_eq!(
        snap(&mut vcx, handle).active_review_id.as_deref(),
        Some(id1.as_str()),
        "Ctrl+Shift+[ must step back to previous review card"
    );

    // Apply suggestion (`Ctrl+Shift+Return`) -> replaces "keeps" with "holds onto" and decrements open count.
    vcx.simulate_keystrokes("ctrl-shift-enter");
    let applied = snap(&mut vcx, handle);
    assert!(
        applied.markdown.contains("holds onto"),
        "Ctrl+Shift+Return must apply active suggestion, got {:?}",
        applied.markdown
    );
    assert_eq!(applied.review_open_count, 1);

    // Resolve remaining comment (`Ctrl+Shift+E`) -> open count reaches 0.
    vcx.simulate_keystrokes("ctrl-shift-e");
    let resolved = snap(&mut vcx, handle);
    assert_eq!(resolved.review_open_count, 0);
}

// ============================================================================
// 5. Controls inventory (ORIGINAL-BEHAVIOUR.md §6 — zero invented controls)
// ============================================================================

/// §6: Assert the exact visible control labels in each sidebar and explicitly ban all
/// invented controls (`×`, `✕`, `Close`, `+ Add`, `Add`, `?? AI`).
#[gpui::test]
fn slice2_controls_inventory_matches_spec_and_forbids_invented_controls(cx: &mut TestAppContext) {
    const FORBIDDEN: &[&str] = &["×", "✕", "Close", "+ Add", "Add", "?? AI"];
    let (mut vcx, handle) = open_test_workspace(cx, "Morning sunlight hits the desk.");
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

    // 1. Alternatives: exact tabs `Word`, `Sentence`, `Paragraph` (no close, no Add, no `?? AI`).
    vcx.simulate_keystrokes("cmd-shift-a");
    let alt = snap(&mut vcx, handle);
    assert_eq!(alt.sidebar_controls, vec!["Word", "Sentence", "Paragraph"]);
    for bad in FORBIDDEN {
        assert!(
            !alt.sidebar_controls.iter().any(|c| c.contains(bad)),
            "Alternatives exposed forbidden control {bad:?} in {:?}",
            alt.sidebar_controls
        );
    }
    vcx.simulate_keystrokes("escape");

    // 2. Overflow: zero buttons (only title + textarea + hint).
    vcx.simulate_keystrokes("cmd-shift-d");
    let ovf = snap(&mut vcx, handle);
    assert!(
        ovf.sidebar_controls.is_empty(),
        "Overflow must expose zero buttons, got {:?}",
        ovf.sidebar_controls
    );

    // 3. Review (empty): pure header + empty-state `Copy agent skill` link (no `Open`/`All`, `Clear`, or boxed header Skill button).
    vcx.simulate_keystrokes("cmd-shift-c");
    let rev = snap(&mut vcx, handle);
    assert_eq!(rev.sidebar_controls, vec!["Copy agent skill"]);
    for bad in FORBIDDEN {
        assert!(
            !rev.sidebar_controls.iter().any(|c| c.contains(bad)),
            "Review exposed forbidden control {bad:?} in {:?}",
            rev.sidebar_controls
        );
    }

    // Seed an open Suggestion + Comment -> populated Review exposes Clear, inline Apply/Dismiss/Resolve,
    // and quiet bottom-left `Copy skill` (no boxed header Skill button, no bottom keybinding legend).
    handle
        .update(&mut vcx, |ws, w, app_cx| {
            test_support::seed_reviews(
                ws,
                vec![
                    SeedReview {
                        quote: Some("Morning".into()),
                        replace: Some("Early".into()),
                        body: "Sharpen opening word.".into(),
                        author: Some("Reviewer".into()),
                    },
                    SeedReview {
                        quote: Some("desk".into()),
                        replace: None,
                        body: "Concrete detail works well.".into(),
                        author: Some("Reviewer".into()),
                    },
                ],
                w,
                app_cx,
            );
        })
        .expect("seeding reviews must succeed");
    vcx.run_until_parked();
    let populated = snap(&mut vcx, handle);
    assert_eq!(
        populated.sidebar_controls,
        vec!["Clear", "Apply", "Dismiss", "Resolve", "Copy skill"]
    );
}

// ============================================================================
// 6. Opus Slice 2 Review: coexistence, focus return, full global keymap, row edits
// ============================================================================

/// Opus blocking finding #2 (`review.ts:913-914`): Alternatives sits on the left and MUST
/// stay open alongside the right drawer (Overflow or Review); only Overflow and Review are
/// mutually exclusive on the right.
#[gpui::test]
fn slice2_alternatives_stays_open_alongside_overflow_and_review(cx: &mut TestAppContext) {
    let (mut vcx, handle) = open_test_workspace(cx, "Morning sunlight hits the desk.");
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
    let alt_only = snap(&mut vcx, handle);
    assert!(
        has_alternatives(&alt_only),
        "Ctrl+Shift+A must open Alternatives on the left"
    );

    // Open Overflow on the right -> Alternatives MUST remain open simultaneously.
    vcx.simulate_keystrokes("cmd-shift-d");
    let alt_and_overflow = snap(&mut vcx, handle);
    assert!(
        has_alternatives(&alt_and_overflow),
        "opening Overflow must NOT close Alternatives on the left"
    );
    assert!(
        is_overflow_open(&alt_and_overflow),
        "Overflow must be open on the right alongside Alternatives"
    );

    // Switch right side to Review -> Overflow closes, Review opens, Alternatives STILL stays open.
    vcx.simulate_keystrokes("cmd-shift-c");
    let alt_and_review = snap(&mut vcx, handle);
    assert!(
        has_alternatives(&alt_and_review),
        "opening Review must NOT close Alternatives on the left"
    );
    assert!(
        is_review_open(&alt_and_review) && !is_overflow_open(&alt_and_review),
        "Review must replace Overflow on the right while Alternatives stays open"
    );
}

/// Opus blocking finding #1 (`overflow.ts:112`): Closing a drawer that holds keyboard focus
/// (either toggling Overflow closed with `Ctrl+Shift+D`, or switching Overflow -> Review via
/// `Ctrl+Shift+C`) MUST return focus to `FocusTarget::Editor` so subsequent typing lands in
/// the editor instead of being dropped by an unmounted field.
#[gpui::test]
fn slice2_closing_focused_overflow_returns_focus_to_editor(cx: &mut TestAppContext) {
    let (mut vcx, handle) = open_test_workspace(cx, "Base line.");

    // Open Overflow, focus its textarea, type text into it, then close with Ctrl+Shift+D.
    vcx.simulate_keystrokes("cmd-shift-d");
    click_at(&mut vcx, point(px(1140.0), px(300.0)), 1, Modifiers::none());
    assert_eq!(snap(&mut vcx, handle).focus, FocusTarget::OverflowField);
    vcx.simulate_input("spare");
    assert!(
        snap(&mut vcx, handle)
            .sidebar_input_text
            .as_deref()
            .unwrap_or("")
            .contains("spare"),
        "precondition: typing in focused Overflow must land in Overflow field"
    );

    vcx.simulate_keystrokes("cmd-shift-d");
    let after_close = snap(&mut vcx, handle);
    assert!(!is_overflow_open(&after_close));
    assert_eq!(
        after_close.focus,
        FocusTarget::Editor,
        "closing focused Overflow with Ctrl+Shift+D must return focus to Editor"
    );

    vcx.simulate_input("Typed ");
    assert!(
        snap(&mut vcx, handle)
            .markdown
            .lines()
            .next()
            .unwrap_or("")
            .contains("Typed "),
        "typing immediately after closing focused Overflow must land in the editor"
    );

    // Also verify switching directly from focused Overflow -> Review returns focus to Editor.
    vcx.simulate_keystrokes("cmd-shift-d");
    click_at(&mut vcx, point(px(1140.0), px(300.0)), 1, Modifiers::none());
    assert_eq!(snap(&mut vcx, handle).focus, FocusTarget::OverflowField);

    vcx.simulate_keystrokes("cmd-shift-c");
    let switched = snap(&mut vcx, handle);
    assert!(is_review_open(&switched) && !is_overflow_open(&switched));
    assert_eq!(
        switched.focus,
        FocusTarget::Editor,
        "switching focused Overflow to Review must return focus to Editor"
    );
    vcx.simulate_input("More ");
    assert!(
        snap(&mut vcx, handle)
            .markdown
            .lines()
            .next()
            .unwrap_or("")
            .contains("More "),
        "typing after switching focused Overflow to Review must land in the editor"
    );
}

/// Opus blocking finding #3 (`ORIGINAL-BEHAVIOUR.md §2` lines 61-70): With focus inside a
/// sidebar field (`OverflowField`) and Vim mode ON, EVERY default global binding must dispatch
/// through the real global keymap (never dropped by an incomplete allowlist and never leaking
/// characters into the field), while Vim Normal-mode letters type literally into the sidebar.
#[gpui::test]
fn slice2_sidebar_field_runs_all_default_global_chords_and_blocks_vim(cx: &mut TestAppContext) {
    #[derive(Clone, Copy)]
    enum Expect {
        Palette,
        Source,
        Lab,
        Link,
        Review,
        Alternatives,
        NoLeak,
    }

    // Complete default global binding table for Thoughtbox P1 macOS keymap,
    // excluding destructive/toggle-self bindings tested separately (`cmd-shift-d`, `cmd-shift-r`).
    const GLOBAL_TABLE: &[(&str, Expect)] = &[
        ("cmd-p", Expect::Palette),
        ("cmd-shift-e", Expect::Source),
        ("cmd-k", Expect::Lab),
        ("cmd-l", Expect::Link),
        ("cmd-shift-c", Expect::Review),
        ("cmd-shift-a", Expect::Alternatives),
        ("alt-]", Expect::NoLeak),
        ("alt-[", Expect::NoLeak),
        ("cmd-/", Expect::NoLeak),
        ("cmd-b", Expect::NoLeak),
        ("cmd-i", Expect::NoLeak),
        ("cmd-u", Expect::NoLeak),
        ("cmd-e", Expect::NoLeak),
        ("cmd-1", Expect::NoLeak),
        ("cmd-2", Expect::NoLeak),
        ("cmd-3", Expect::NoLeak),
        ("cmd-shift-`", Expect::NoLeak),
        ("cmd-shift-9", Expect::NoLeak),
        ("cmd-shift-8", Expect::NoLeak),
        ("cmd-shift-7", Expect::NoLeak),
        ("cmd-shift-x", Expect::NoLeak),
        ("ctrl-shift-]", Expect::NoLeak),
        ("ctrl-shift-[", Expect::NoLeak),
        ("ctrl-shift-enter", Expect::NoLeak),
        ("ctrl-shift-e", Expect::NoLeak),
        ("cmd-s", Expect::NoLeak),
        ("cmd-o", Expect::NoLeak),
        ("cmd-shift-o", Expect::NoLeak),
        ("cmd-shift-m", Expect::NoLeak),
        ("cmd-=", Expect::NoLeak),
        ("cmd--", Expect::NoLeak),
        ("cmd-0", Expect::NoLeak),
    ];

    let prefs = Prefs {
        vim_mode: true,
        ..Prefs::default()
    };
    let (mut vcx, handle) = open_test_workspace_with_prefs(
        cx,
        "Morning sunlight hits the desk.\n\nSecond paragraph stays intact.",
        prefs,
    );

    // Ensure Overflow is open and focused.
    let focus_overflow = |vcx: &mut VisualTestContext| {
        if !is_overflow_open(&snap(vcx, handle)) {
            vcx.simulate_keystrokes("cmd-shift-d");
        }
        click_at(vcx, point(px(1140.0), px(300.0)), 1, Modifiers::none());
        assert_eq!(
            snap(vcx, handle).focus,
            FocusTarget::OverflowField,
            "failed to focus OverflowField"
        );
    };

    // First prove Overflow runs its own Vim mode without mutating the main editor:
    // Normal mode does not leak into the editor, and `i` enters Insert where letters type literally.
    focus_overflow(&mut vcx);
    vcx.simulate_keystrokes("d d x j k");
    vcx.simulate_keystrokes("i");
    vcx.simulate_input("ddxjk");
    vcx.simulate_keystrokes("escape");
    let after_vim_letters = snap(&mut vcx, handle);
    assert_eq!(
        after_vim_letters.sidebar_input_text.as_deref(),
        Some("ddxjk"),
        "Vim Insert letters must type literally into focused Overflow field"
    );
    assert!(
        after_vim_letters
            .markdown
            .contains("Second paragraph stays intact."),
        "Vim letters in Overflow field must not mutate editor"
    );

    // Now exercise EVERY default global binding from the table while OverflowField has focus.
    for &(chord, expected) in GLOBAL_TABLE {
        focus_overflow(&mut vcx);
        let text_before = snap(&mut vcx, handle)
            .sidebar_input_text
            .unwrap_or_default();

        vcx.simulate_keystrokes(chord);
        let after = snap(&mut vcx, handle);

        match expected {
            Expect::Palette => {
                assert!(
                    matches!(after.overlay, ActiveOverlay::Palette(_)),
                    "global chord '{chord}' dropped while sidebar field focused (overlay={:?})",
                    after.overlay
                );
                vcx.simulate_keystrokes("escape");
            }
            Expect::Source => {
                assert!(
                    matches!(after.overlay, ActiveOverlay::Source(_)),
                    "global chord '{chord}' dropped while sidebar field focused (overlay={:?})",
                    after.overlay
                );
                vcx.simulate_keystrokes("escape");
            }
            Expect::Lab => {
                assert!(
                    after.lab_menu.is_some() || after.lab != LabPhase::Closed,
                    "global chord '{chord}' dropped while sidebar field focused"
                );
                vcx.simulate_keystrokes("escape");
            }
            Expect::Link => {
                assert!(
                    matches!(after.overlay, ActiveOverlay::Link(_)),
                    "global chord '{chord}' dropped while sidebar field focused (overlay={:?})",
                    after.overlay
                );
                vcx.simulate_keystrokes("escape");
            }
            Expect::Review => {
                assert!(
                    is_review_open(&after),
                    "global chord '{chord}' dropped while sidebar field focused"
                );
            }
            Expect::Alternatives => {
                assert!(
                    has_alternatives(&after),
                    "global chord '{chord}' dropped while sidebar field focused"
                );
                vcx.simulate_keystrokes("escape");
            }
            Expect::NoLeak => {
                if after.focus == FocusTarget::OverflowField {
                    assert_eq!(
                        after.sidebar_input_text.as_deref().unwrap_or(""),
                        text_before,
                        "global chord '{chord}' leaked text into sidebar field"
                    );
                }
            }
        }
    }

    // Finally verify Ctrl+Shift+R (Read mode) works from a focused sidebar field and closes Alternatives.
    focus_overflow(&mut vcx);
    vcx.simulate_keystrokes("cmd-shift-r");
    let in_read = snap(&mut vcx, handle);
    assert!(
        !has_alternatives(&in_read),
        "Ctrl+Shift+R from sidebar field must enter Read mode cleanly"
    );
}

/// Opus divergence (`web/src/features/panel.ts:480-484`): Window-bubble `Esc` MUST close
/// Alternatives even after focus has moved back to `FocusTarget::Editor`.
#[gpui::test]
fn slice2_esc_with_editor_focus_closes_alternatives(cx: &mut TestAppContext) {
    let (mut vcx, handle) = open_test_workspace(cx, "Morning sunlight hits the desk.");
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
    assert!(has_alternatives(&snap(&mut vcx, handle)));

    // Move focus programmatically back to Editor while Alternatives remains open on the left.
    handle
        .update(&mut vcx, |ws, w, app_cx| {
            ws.focus_editor_for_test(w, app_cx);
        })
        .expect("focus editor");
    vcx.run_until_parked();
    let editor_focused_with_alts = snap(&mut vcx, handle);
    assert_eq!(
        editor_focused_with_alts.focus,
        FocusTarget::Editor,
        "precondition: focus must be back in Editor"
    );
    assert!(
        has_alternatives(&editor_focused_with_alts),
        "precondition: Alternatives must still be open on the left"
    );

    // Pressing Esc while focus is in Editor must close Alternatives (window bubble phase).
    vcx.simulate_keystrokes("escape");
    let closed = snap(&mut vcx, handle);
    assert!(
        !has_alternatives(&closed),
        "Esc with focus in Editor must close Alternatives (panel.ts:480-484)"
    );
    assert_eq!(closed.focus, FocusTarget::Editor);
}

/// Opus non-blocking finding #3 (`web/src/features/panel.ts:310-322`): Clearing an existing
/// Alternatives row to empty text removes that variant from the group rather than silently
/// keeping stale document state.
#[gpui::test]
fn slice2_clearing_alternatives_row_removes_variant(cx: &mut TestAppContext) {
    let (mut vcx, handle) = open_test_workspace(cx, "Morning sunlight hits the desk.");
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
    vcx.simulate_input("Dawn");
    vcx.simulate_keystrokes("enter");
    // Now 2 variants: ["Morning", "Dawn"], focus on empty draft row 2.
    assert_eq!(
        snap(&mut vcx, handle).focus,
        FocusTarget::AlternativesRow(2)
    );

    // Move up to row 1 ("Dawn"), clear it completely, then move up to row 0 / down to draft.
    vcx.simulate_keystrokes("up");
    assert_eq!(
        snap(&mut vcx, handle).sidebar_input_text.as_deref(),
        Some("Dawn")
    );
    vcx.simulate_keystrokes("cmd-a");
    vcx.simulate_keystrokes("backspace");
    vcx.simulate_keystrokes("down");

    let after_clear = snap(&mut vcx, handle);
    assert!(
        !after_clear.markdown.contains("Dawn"),
        "clearing variant row 'Dawn' must remove 'Dawn' from document, got {:?}",
        after_clear.markdown
    );
    // Only 1 variant ("Morning") remains, so bottom draft row is index 1 (not index 2).
    assert_eq!(
        after_clear.focus,
        FocusTarget::AlternativesRow(1),
        "after removing 'Dawn', empty draft row must shift back to index 1, got {:?}",
        after_clear.focus
    );
    assert_eq!(after_clear.sidebar_input_text.as_deref(), Some(""));
}

/// Opus non-blocking finding #2: Uncommitted text typed into the Alternatives draft row must
/// survive navigating `Up` to an existing row and `Down` back to the draft row.
#[gpui::test]
fn slice2_alternatives_draft_text_survives_up_down(cx: &mut TestAppContext) {
    let (mut vcx, handle) = open_test_workspace(cx, "Morning sunlight hits the desk.");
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
    vcx.simulate_input("Dawn");
    vcx.simulate_keystrokes("enter");
    assert_eq!(
        snap(&mut vcx, handle).focus,
        FocusTarget::AlternativesRow(2)
    );

    // Type uncommitted draft "twilight", navigate Up to "Dawn", then Down back to draft row.
    vcx.simulate_input("twilight");
    assert_eq!(
        snap(&mut vcx, handle).sidebar_input_text.as_deref(),
        Some("twilight")
    );
    vcx.simulate_keystrokes("up");
    assert_eq!(
        snap(&mut vcx, handle).sidebar_input_text.as_deref(),
        Some("Dawn")
    );
    vcx.simulate_keystrokes("down");
    let back_to_draft = snap(&mut vcx, handle);
    assert_eq!(back_to_draft.focus, FocusTarget::AlternativesRow(2));
    assert_eq!(
        back_to_draft.sidebar_input_text.as_deref(),
        Some("twilight"),
        "uncommitted draft text must survive Up/Down navigation, got {:?}",
        back_to_draft.sidebar_input_text
    );
}

/// Requirement 1: Clicking anywhere outside the left Alternatives sidebar (including the main
/// editor canvas, even on the same word, or margins / right sidebar) closes Alternatives
/// immediately and naturally places the caret/focus where clicked, while clicking inside
/// Alternatives keeps it open cleanly.
#[gpui::test]
fn slice2_alternatives_click_outside_dismisses_and_click_inside_keeps_open(
    cx: &mut TestAppContext,
) {
    let (mut vcx, handle) = open_test_workspace(cx, "Morning sunlight hits the desk.");
    let initial = snap(&mut vcx, handle);
    let line0 = *initial.visible_lines.first().expect("visible line 0");
    let morning_pos = point(
        line0.origin.x + px(16.0),
        line0.origin.y + line0.size.height * 0.5,
    );

    click_at(&mut vcx, morning_pos, 1, Modifiers::none());
    vcx.simulate_keystrokes("cmd-shift-a");
    advance_ms(&mut vcx, 260);
    let opened = snap(&mut vcx, handle);
    assert!(
        has_alternatives(&opened),
        "Alternatives drawer must be open"
    );

    vcx.simulate_input("Dawn");
    assert_eq!(
        snap(&mut vcx, handle).sidebar_input_text.as_deref(),
        Some("Dawn")
    );

    // Clicking INSIDE the Alternatives drawer keeps it open and preserves rows/draft.
    click_at(&mut vcx, point(px(120.0), px(340.0)), 1, Modifiers::none());
    let after_inside = snap(&mut vcx, handle);
    assert!(
        has_alternatives(&after_inside),
        "clicking inside Alternatives panel must keep it open"
    );

    // Clicking OUTSIDE on the main editor canvas closes Alternatives immediately and places caret.
    let desk_pos = point(
        line0.origin.x + px(240.0),
        line0.origin.y + line0.size.height * 0.5,
    );
    click_at(&mut vcx, desk_pos, 1, Modifiers::none());
    let after_outside = snap(&mut vcx, handle);
    assert!(
        !has_alternatives(&after_outside),
        "clicking on editor canvas outside Alternatives must close it immediately"
    );
    assert_eq!(
        after_outside.focus,
        FocusTarget::Editor,
        "clicking on editor canvas must naturally focus Editor"
    );
    assert!(
        after_outside.caret > "Morning ".len(),
        "editor click must not be swallowed; caret should land where clicked (got {})",
        after_outside.caret
    );

    // Re-open Alternatives alongside Overflow; clicking inside Overflow closes Alternatives
    // while focusing Overflow cleanly.
    vcx.simulate_keystrokes("cmd-shift-d");
    vcx.simulate_keystrokes("cmd-shift-a");
    assert!(has_alternatives(&snap(&mut vcx, handle)));
    click_at(&mut vcx, point(px(1140.0), px(300.0)), 1, Modifiers::none());
    let after_right_click = snap(&mut vcx, handle);
    assert!(
        !has_alternatives(&after_right_click),
        "clicking right sidebar outside Alternatives must close Alternatives"
    );
    assert!(
        is_overflow_open(&after_right_click),
        "clicking Overflow must keep Overflow open"
    );
    assert_eq!(after_right_click.focus, FocusTarget::OverflowField);
}

fn overflow_scroll(
    vcx: &mut VisualTestContext,
    handle: gpui::WindowHandle<Workspace>,
) -> (f32, f32) {
    handle
        .update(vcx, |ws, _w, app_cx| {
            test_support::overflow_scroll(ws, app_cx)
        })
        .expect("workspace window should remain open")
}

fn wheel_at(vcx: &mut VisualTestContext, pos: Point<Pixels>, dy: f32) {
    vcx.simulate_event(gpui::ScrollEvent {
        position: pos,
        delta: gpui::ScrollDelta::Pixels(point(px(0.0), px(dy))),
        modifiers: Modifiers::none(),
        touch_phase: gpui::TouchPhase::Moved,
        source: gpui::ScrollSource::Pointer,
    });
    vcx.run_until_parked();
}

/// Overflow with more text than fits the drawer: typing past the bottom follows the caret,
/// the mouse wheel scrolls the scratchpad both ways, and the page never scrolls underneath.
#[gpui::test]
fn slice2_overflow_long_text_scrolls_inside_drawer(cx: &mut TestAppContext) {
    let (mut vcx, handle) = open_test_workspace(
        cx,
        &(1..=40)
            .map(|i| format!("Page paragraph {i}."))
            .collect::<Vec<_>>()
            .join("\n\n"),
    );
    vcx.simulate_keystrokes("cmd-shift-d");
    vcx.run_until_parked();
    vcx.cx
        .background_executor
        .advance_clock(Duration::from_millis(400));
    vcx.run_until_parked();
    assert!(is_overflow_open(&snap(&mut vcx, handle)));
    click_at(&mut vcx, point(px(1140.0), px(300.0)), 1, Modifiers::none());
    assert_eq!(snap(&mut vcx, handle).focus, FocusTarget::OverflowField);

    for i in 0..60 {
        vcx.simulate_input(&format!("overflow chunk {i}"));
        vcx.simulate_keystrokes("enter");
    }
    vcx.simulate_input("LAST LINE");
    vcx.run_until_parked();

    let page_before = snap(&mut vcx, handle).editor_scroll_y;
    let (typed_off, max) = overflow_scroll(&mut vcx, handle);
    assert!(
        max > 200.0,
        "60 lines must overflow the drawer (max offset {max})"
    );
    assert!(
        typed_off > max - 40.0,
        "typing past the bottom must follow the caret (offset {typed_off}, max {max})"
    );

    // Wheel up inside Overflow scrolls the scratchpad, never the page.
    let inside = point(px(1140.0), px(500.0));
    wheel_at(&mut vcx, inside, 300.0);
    let (up_off, _) = overflow_scroll(&mut vcx, handle);
    assert!(
        up_off < typed_off - 100.0,
        "wheel up did not scroll Overflow ({typed_off} -> {up_off})"
    );
    wheel_at(&mut vcx, inside, -150.0);
    let (down_off, _) = overflow_scroll(&mut vcx, handle);
    assert!(
        down_off > up_off + 50.0,
        "wheel down did not scroll Overflow ({up_off} -> {down_off})"
    );
    assert!(
        (snap(&mut vcx, handle).editor_scroll_y - page_before).abs() < 0.5,
        "wheel over Overflow leaked into the page scroll"
    );
}

/// Alternatives edit live: typing into the new bullet makes it a real alternative without
/// Enter (shown in the page at once), N alternatives render exactly N bullets (no trailing
/// empty dot), Return starts a fresh bullet, and no "return adds" hint is rendered.
#[gpui::test]
fn slice2_alternatives_live_edit_without_enter_and_no_trailing_bullet(cx: &mut TestAppContext) {
    use thoughtbox::state::RowKind;
    let (mut vcx, handle) = open_test_workspace(cx, "Morning sunlight hits the desk.");
    let line0 = *snap(&mut vcx, handle)
        .visible_lines
        .first()
        .expect("line 0");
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

    // Type without Enter: the row is already a live alternative shown in the page.
    vcx.simulate_input("Dawn");
    let live = snap(&mut vcx, handle);
    assert!(
        live.markdown.contains("Dawn"),
        "typing must apply live, got {:?}",
        live.markdown
    );
    let kinds: Vec<_> = live.sidebar_rows.iter().map(|r| r.kind).collect();
    assert_eq!(
        live.sidebar_rows.len(),
        2,
        "2 alternatives = 2 bullets, got {kinds:?}"
    );
    assert!(
        !kinds.contains(&RowKind::Draft),
        "no dangling empty bullet, got {kinds:?}"
    );
    assert_eq!(live.focus, FocusTarget::AlternativesRow(1));

    // Keep typing in place: still one row, edited live.
    vcx.simulate_input("break");
    let edited = snap(&mut vcx, handle);
    assert!(
        edited.markdown.contains("Dawnbreak"),
        "got {:?}",
        edited.markdown
    );
    assert_eq!(edited.sidebar_rows.len(), 2);

    // Return adds a new (empty) bullet row; typing fills it in live.
    vcx.simulate_keystrokes("enter");
    let fresh = snap(&mut vcx, handle);
    assert_eq!(
        fresh.sidebar_rows.len(),
        3,
        "Return must add a new bullet row"
    );
    assert_eq!(fresh.focus, FocusTarget::AlternativesRow(2));
    vcx.simulate_input("Dusk");
    let three = snap(&mut vcx, handle);
    assert_eq!(three.sidebar_rows.len(), 3, "3 alternatives = 3 bullets");
    assert!(three.sidebar_rows.iter().all(|r| r.kind != RowKind::Draft));
    assert!(three.markdown.contains("Dusk"));
    assert!(
        three
            .sidebar_controls
            .iter()
            .all(|c| !c.contains("return adds")),
        "no 'return adds' hint, got {:?}",
        three.sidebar_controls
    );
}

/// Decor & caret parity (`panel.ts:352`): opening the Alternatives panel on a paragraph
/// hides the editor caret (including the Vim block caret), keeps the same paragraph group
/// active on same-paragraph clicks, and restores the caret when closed.
#[gpui::test]
fn slice2_paragraph_alternatives_hides_vim_caret_and_tracks_rows(cx: &mut TestAppContext) {
    let md = concat!(
        "\n",
        "# My Agentic Coding workflow\n\n",
        "Berlin is freezing and grey right now, a blunt reminder that the year is almost over.\n",
        "<!-- write_on {\"version\":1,\"html\":\"<p><br></p><p># My Agentic Coding workflow</p><p><br></p>",
        "<p data-vid=\\\"p1\\\">Berlin is freezing and grey right now, a blunt reminder that the year is almost over.</p>\",",
        "\"groups\":{\"p1\":{\"scope\":\"paragraph\",\"variants\":[",
        "\"Berlin is freezing and grey right now, a blunt reminder that the year is almost over.\",",
        "\"Winter in Berlin has arrived in full force.\",",
        "\"Another grey December week in Berlin.\",",
        "\"The year is winding down under grey Berlin skies.\"],\"active\":0}}} -->\n"
    );
    let prefs = Prefs {
        vim_mode: true,
        ..Prefs::default()
    };
    let (mut vcx, handle) = open_test_workspace_with_prefs(cx, md, prefs);

    let initial = snap(&mut vcx, handle);
    assert!(
        initial.caret_alpha > 0.5,
        "precondition: Vim Normal mode caret must be visible before opening Alternatives (got {})",
        initial.caret_alpha
    );

    // Click inside the paragraph with 4 alternatives and open Alternatives.
    let para_line = *initial
        .visible_lines
        .last()
        .expect("paragraph line must be laid out");
    let para_pt = point(
        para_line.origin.x + px(24.0),
        para_line.origin.y + para_line.size.height * 0.5,
    );
    click_at(&mut vcx, para_pt, 1, Modifiers::none());
    vcx.simulate_keystrokes("cmd-shift-a");
    advance_ms(&mut vcx, 260);

    let opened = snap(&mut vcx, handle);
    assert_eq!(opened.alternatives_scope, Some(AltScope::Paragraph));
    assert_eq!(opened.sidebar_rows.len(), 4);
    assert_eq!(
        opened.caret_alpha, 0.0,
        "editor caret (including Vim block caret) must hide while Alternatives panel is open"
    );

    // Pressing Enter adds a 5th draft row (which drives listed_rows / dotsFor) while keeping caret hidden.
    vcx.simulate_keystrokes("enter");
    let with_draft = snap(&mut vcx, handle);
    assert_eq!(with_draft.sidebar_rows.len(), 5);
    assert_eq!(with_draft.caret_alpha, 0.0);

    // Closing Alternatives with Esc restores focus & Vim caret visibility.
    vcx.simulate_keystrokes("escape");
    advance_ms(&mut vcx, 220);
    let closed = snap(&mut vcx, handle);
    assert!(!has_alternatives(&closed));
    assert!(
        closed.caret_alpha > 0.5,
        "closing Alternatives must restore editor caret visibility (got {})",
        closed.caret_alpha
    );
}

/// Triggering `ai-alternatives` (`Ctrl+Shift+G`) while the Alternatives sidebar is closed must
/// immediately open the sidebar in `AltPanelPhase::AskingAi` before AI resolves; when a batch of
/// AI alternatives arrives, the staggered entrance cascade animates across all newly added items
/// and settles cleanly (and is bypassed under `Motion::Reduced`).
#[gpui::test]
fn slice2_ai_alternatives_opens_sidebar_immediately_and_staggers_batch_entrance(
    cx: &mut TestAppContext,
) {
    let (mut vcx, handle) = open_test_workspace(cx, "Morning sunlight hits the desk.");
    let initial = snap(&mut vcx, handle);
    assert!(!has_alternatives(&initial));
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

    // Trigger AI Alternatives while sidebar is CLOSED via Ctrl+Shift+G.
    vcx.simulate_keystrokes("cmd-shift-g");
    let asking = snap(&mut vcx, handle);
    let alt = asking
        .left_drawer
        .as_ref()
        .expect("Ctrl+Shift+G while sidebar is closed must immediately open Alternatives sidebar");
    assert_eq!(
        alt.phase,
        AltPanelPhase::AskingAi,
        "sidebar must enter AskingAi immediately before AI resolves, got {:?}",
        alt.phase
    );
    assert!(
        asking.drawer_motion.alternatives_animating,
        "sidebar must immediately begin sliding in"
    );
    assert!(
        recorded_effects(&mut vcx, handle)
            .iter()
            .any(|e| matches!(e, OutsideEffect::AiRequest(_))),
        "Ctrl+Shift+G must dispatch OutsideEffect::AiRequest"
    );

    // Let drawer slide settle while AI is still in flight.
    advance_ms(&mut vcx, 260);
    assert_eq!(
        snap(&mut vcx, handle).left_drawer.as_ref().map(|a| a.phase),
        Some(AltPanelPhase::AskingAi),
        "sidebar must stay in AskingAi until suggestions arrive"
    );

    // Deliver a batch of 3 AI alternatives: staggered window is (3 - 1) * 65 + 160 = 290 ms.
    handle
        .update(&mut vcx, |ws, w, app_cx| {
            test_support::deliver_ai_suggestions(
                ws,
                &["Daybreak", "First light", "Sunrise"],
                w,
                app_cx,
            );
        })
        .expect("workspace window should remain open");
    vcx.run_until_parked();

    let arrived = snap(&mut vcx, handle);
    assert_eq!(
        arrived.left_drawer.as_ref().map(|a| a.phase),
        Some(AltPanelPhase::Browsing),
        "delivering suggestions must transition back to Browsing"
    );
    let ai_rows: Vec<&str> = arrived
        .sidebar_rows
        .iter()
        .filter(|r| r.kind == thoughtbox::state::RowKind::AiVariant)
        .map(|r| r.text.as_str())
        .collect();
    assert_eq!(ai_rows, vec!["Daybreak", "First light", "Sunrise"]);
    assert!(
        arrived.drawer_motion.ai_row_arriving,
        "staggered AI entrance animation must start immediately"
    );

    // Still active past single-item 160 ms because of the 2 * 65 ms batch stagger (total 290 ms).
    advance_ms(&mut vcx, 200);
    assert!(
        snap(&mut vcx, handle).drawer_motion.ai_row_arriving,
        "3-item staggered entrance must still be active at 200 ms (< 290 ms)"
    );

    // Settled cleanly past 290 ms.
    advance_ms(&mut vcx, 120);
    assert!(
        !snap(&mut vcx, handle).drawer_motion.ai_row_arriving,
        "3-item staggered entrance must settle cleanly after 320 ms (> 290 ms)"
    );

    // Triggering Ctrl+Shift+G again while the sidebar is ALREADY open immediately enters AskingAi.
    vcx.simulate_keystrokes("cmd-shift-g");
    let asking_again = snap(&mut vcx, handle);
    assert_eq!(
        asking_again.left_drawer.as_ref().map(|a| a.phase),
        Some(AltPanelPhase::AskingAi),
        "re-triggering AI Alternatives while sidebar is already open must enter AskingAi immediately"
    );
}

/// Under `Motion::Reduced`, newly arriving AI alternatives bypass staggered entrance animation.
#[gpui::test]
fn slice2_ai_alternatives_reduced_motion_bypasses_stagger_animation(cx: &mut TestAppContext) {
    let prefs = Prefs {
        motion: thoughtbox::prefs::Motion::Reduced,
        ..Prefs::default()
    };
    let (mut vcx, handle) =
        open_test_workspace_with_prefs(cx, "Morning sunlight hits the desk.", prefs);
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

    vcx.simulate_keystrokes("cmd-shift-g");
    assert_eq!(
        snap(&mut vcx, handle).left_drawer.as_ref().map(|a| a.phase),
        Some(AltPanelPhase::AskingAi)
    );
    handle
        .update(&mut vcx, |ws, w, app_cx| {
            test_support::deliver_ai_suggestions(ws, &["Daybreak", "First light"], w, app_cx);
        })
        .expect("workspace window should remain open");
    vcx.run_until_parked();

    let arrived = snap(&mut vcx, handle);
    assert!(
        !arrived.drawer_motion.ai_row_arriving,
        "Motion::Reduced must bypass AI staggered entrance animation"
    );
}

/// Reproduces the exact 4-screenshot Word -> Sentence -> Word -> Sentence regression:
/// 1. Word scope: add 'something' on 'what', then enter a duplicate draft 'what' (populates
///    `draft_buffer`) before tabbing to Sentence.
/// 2. Sentence scope: verify singleton draft row is present with empty field (zero stale text
///    leak), stays visible when stepping Up/Down, and adding short period-less 'what' keeps
///    both Sentence variants intact even with a following sentence.
/// 3. Shift+Tab back to Word and Tab back to Sentence: never swallows the next sentence,
///    never loses Sentence or inner Word variants, and cycling inner Word keeps Sentence in sync.
#[gpui::test]
fn slice2_alternatives_four_screenshot_word_sentence_roundtrip_and_zero_leak(
    cx: &mut TestAppContext,
) {
    use thoughtbox::state::RowKind;

    let body = "what My goal wasn't to predict the future, just to get a clearer picture of the trajectory. Second sentence stays untouched.";
    let (mut vcx, handle) = open_test_workspace(cx, body);
    let word_bounds = handle
        .update(&mut vcx, |ws, _w, app_cx| {
            test_support::editor_text_bounds(ws, 0.."what".len(), app_cx)
        })
        .expect("window open")
        .expect("word bounds");
    click_at(
        &mut vcx,
        point(
            word_bounds.origin.x + word_bounds.size.width * 0.5,
            word_bounds.origin.y + word_bounds.size.height * 0.5,
        ),
        1,
        Modifiers::none(),
    );

    // 1. Word scope: add "something" -> ["what", "something"], active = "something".
    vcx.simulate_keystrokes("cmd-shift-a");
    for ch in "something".chars() {
        vcx.simulate_input(&ch.to_string());
    }
    let word_snap = snap(&mut vcx, handle);
    assert_eq!(word_snap.alternatives_scope, Some(AltScope::Word));
    assert_eq!(
        word_snap
            .sidebar_rows
            .iter()
            .map(|r| r.text.as_str())
            .collect::<Vec<_>>(),
        vec!["what", "something"]
    );

    // Typing a duplicate ("what") char-by-char must NOT leave a stale partial variant ("wha")
    // behind; it collapses back to a draft row and activates the matching variant.
    vcx.simulate_keystrokes("enter");
    vcx.simulate_input("what");
    assert_eq!(
        snap(&mut vcx, handle)
            .sidebar_rows
            .iter()
            .filter(|r| r.kind != RowKind::Draft)
            .map(|r| r.text.as_str())
            .collect::<Vec<_>>(),
        vec!["what", "something"],
        "duplicate char-by-char typing must never leave a partial 'wha' variant"
    );

    // Return to active "something" while `draft_buffer` still holds uncommitted "what"
    // from the duplicate draft row above, then switch to Sentence.
    vcx.simulate_keystrokes("up");
    assert_eq!(
        snap(&mut vcx, handle).sidebar_input_text.as_deref(),
        Some("something")
    );

    // 2. Tab to Sentence: must show singleton Sentence + empty draft row with ZERO leaked text.
    vcx.simulate_keystrokes("tab");
    let sent_single = snap(&mut vcx, handle);
    assert_eq!(sent_single.alternatives_scope, Some(AltScope::Sentence));
    assert_eq!(sent_single.focus, FocusTarget::AlternativesRow(1));
    assert_eq!(
        sent_single.sidebar_input_text.as_deref(),
        Some(""),
        "Sentence draft field must start empty with zero stale text leaked from Word"
    );
    assert_eq!(
        sent_single
            .sidebar_rows
            .iter()
            .map(|r| (r.kind, r.text.as_str()))
            .collect::<Vec<_>>(),
        vec![
            (
                RowKind::Variant,
                "something My goal wasn't to predict the future, just to get a clearer picture of the trajectory."
            ),
            (RowKind::Draft, ""),
        ]
    );

    // Stepping Up on a singleton Sentence keeps the empty draft row visible; Down returns to it.
    vcx.simulate_keystrokes("up");
    let sent_up = snap(&mut vcx, handle);
    assert_eq!(sent_up.focus, FocusTarget::AlternativesRow(0));
    assert_eq!(
        sent_up.sidebar_rows.len(),
        2,
        "singleton Sentence must keep its empty draft row visible when stepping Up"
    );
    assert_eq!(sent_up.sidebar_rows[1].kind, RowKind::Draft);
    vcx.simulate_keystrokes("down");
    assert_eq!(
        snap(&mut vcx, handle).focus,
        FocusTarget::AlternativesRow(1)
    );

    // 3. Type short period-less Sentence alternative "what" (while a 2nd sentence follows).
    for ch in "what".chars() {
        vcx.simulate_input(&ch.to_string());
    }
    let sent_two = snap(&mut vcx, handle);
    assert_eq!(
        sent_two
            .sidebar_rows
            .iter()
            .map(|r| r.text.as_str())
            .collect::<Vec<_>>(),
        vec![
            "something My goal wasn't to predict the future, just to get a clearer picture of the trajectory.",
            "what"
        ]
    );
    assert_eq!(
        sent_two.markdown.trim(),
        "what Second sentence stays untouched."
    );

    // 4. Shift+Tab back to Word -> shows singleton ["what", ""] inside Sentence 1.
    vcx.simulate_keystrokes("shift-tab");
    let word_on_what = snap(&mut vcx, handle);
    assert_eq!(word_on_what.alternatives_scope, Some(AltScope::Word));
    assert_eq!(
        word_on_what
            .sidebar_rows
            .iter()
            .map(|r| (r.kind, r.text.as_str()))
            .collect::<Vec<_>>(),
        vec![(RowKind::Variant, "what"), (RowKind::Draft, "")]
    );

    // 5. Tab back to Sentence -> MUST resolve the existing 2-variant Sentence group (never
    //    swallowing " Second sentence stays untouched.")!
    vcx.simulate_keystrokes("tab");
    let back_to_sent = snap(&mut vcx, handle);
    assert_eq!(back_to_sent.alternatives_scope, Some(AltScope::Sentence));
    assert_eq!(
        back_to_sent
            .sidebar_rows
            .iter()
            .map(|r| r.text.as_str())
            .collect::<Vec<_>>(),
        vec![
            "something My goal wasn't to predict the future, just to get a clearer picture of the trajectory.",
            "what"
        ]
    );

    // 6. Step Up to Sentence variant 0, then Shift+Tab to Word -> original ["what", "something"]
    //    is 100% restored, and switching Word back to "what" live-syncs Sentence variant 0!
    vcx.simulate_keystrokes("up");
    vcx.simulate_keystrokes("shift-tab");
    let restored_word = snap(&mut vcx, handle);
    assert_eq!(restored_word.alternatives_scope, Some(AltScope::Word));
    assert_eq!(
        restored_word
            .sidebar_rows
            .iter()
            .map(|r| r.text.as_str())
            .collect::<Vec<_>>(),
        vec!["what", "something"]
    );

    vcx.simulate_keystrokes("up");
    vcx.simulate_keystrokes("tab");
    let synced_sent = snap(&mut vcx, handle);
    assert_eq!(synced_sent.alternatives_scope, Some(AltScope::Sentence));
    assert_eq!(
        synced_sent
            .sidebar_rows
            .iter()
            .map(|r| r.text.as_str())
            .collect::<Vec<_>>(),
        vec![
            "what My goal wasn't to predict the future, just to get a clearer picture of the trajectory.",
            "what"
        ]
    );
}

/// Deep word offset + short Sentence replacement ("what") must stay anchored inside Sentence 1
/// across `Sentence -> Paragraph -> Word -> Sentence` (never drifting into Sentence 2), and
/// `Cmd+Z` inside the Alternatives panel must delegate to document undo without popping stale
/// `TextField` text from a prior scope.
#[gpui::test]
fn slice2_alternatives_deeper_spot_short_sentence_and_panel_undo_delegate(cx: &mut TestAppContext) {
    let body = "A very long first sentence with something inside. Second sentence here.";
    let (mut vcx, handle) = open_test_workspace(cx, body);
    let word_start = body.find("something").expect("word in fixture");
    let word_bounds = handle
        .update(&mut vcx, |ws, _w, app_cx| {
            test_support::editor_text_bounds(
                ws,
                word_start..(word_start + "something".len()),
                app_cx,
            )
        })
        .expect("window open")
        .expect("word bounds");
    click_at(
        &mut vcx,
        point(
            word_bounds.origin.x + word_bounds.size.width * 0.5,
            word_bounds.origin.y + word_bounds.size.height * 0.5,
        ),
        1,
        Modifiers::none(),
    );

    vcx.simulate_keystrokes("cmd-shift-a");
    for ch in "anything".chars() {
        vcx.simulate_input(&ch.to_string());
    }

    // Tab to Sentence and replace Sentence 1 with short "what" (len 4 < offset 32).
    vcx.simulate_keystrokes("tab");
    for ch in "what".chars() {
        vcx.simulate_input(&ch.to_string());
    }
    assert_eq!(
        snap(&mut vcx, handle).markdown.trim(),
        "what Second sentence here."
    );

    // Tab to Paragraph -> Tab to Word: must target "what" inside Sentence 1, NOT "here" in Sentence 2!
    vcx.simulate_keystrokes("tab");
    assert_eq!(
        snap(&mut vcx, handle).alternatives_scope,
        Some(AltScope::Paragraph)
    );
    vcx.simulate_keystrokes("tab");
    let word_after_cycle = snap(&mut vcx, handle);
    assert_eq!(word_after_cycle.alternatives_scope, Some(AltScope::Word));
    assert_eq!(
        word_after_cycle
            .sidebar_rows
            .first()
            .map(|r| r.text.as_str()),
        Some("what"),
        "Word after Sentence->Paragraph->Word must stay inside Sentence 1 ('what'), got {:?}",
        word_after_cycle.sidebar_rows
    );

    // Tab back to Sentence -> still has both Sentence 1 variants; Cmd+Z delegates to document undo.
    vcx.simulate_keystrokes("tab");
    let sent_again = snap(&mut vcx, handle);
    assert_eq!(sent_again.alternatives_scope, Some(AltScope::Sentence));
    assert_eq!(
        sent_again
            .sidebar_rows
            .iter()
            .map(|r| r.text.as_str())
            .collect::<Vec<_>>(),
        vec!["A very long first sentence with anything inside.", "what"]
    );

    vcx.simulate_keystrokes("cmd-z");
    let undone = snap(&mut vcx, handle);
    assert!(
        undone
            .markdown
            .contains("A very long first sentence with anything inside."),
        "Cmd+Z in Alternatives panel must undo the Sentence addition in the document, got {:?}",
        undone.markdown
    );
}

/// Interactive paragraph `.review-bar` hover & click + one-shot `review-pulse` &
/// `review-applied-flash` animations (`decor.ts:261-276, 723-794`, `editor.css:175-218`).
#[gpui::test]
fn slice2_paragraph_review_bar_hover_click_pulse_and_applied_flash(cx: &mut TestAppContext) {
    cx.update(app::init);
    let prefs = Prefs {
        sound: false,
        ..Prefs::default()
    };
    // Wide enough that opening the 328px Review drawer leaves the right-margin `.review-bar`
    // uncovered so pointer hover syncs live between EditorView and ReviewPanel.
    let handle = cx
        .update(|app_cx| {
            app::open_window(
                app_cx,
                Launch {
                    markdown: "First paragraph to review cleanly.".to_string(),
                    prefs,
                    size: size(px(1500.0), px(807.0)),
                },
            )
        })
        .expect("hermetic test workspace window should open");
    let mut vcx = VisualTestContext::from_window(handle.into(), cx);
    vcx.run_until_parked();
    let review_id = handle
        .update(&mut vcx, |ws, w, app_cx| {
            test_support::seed_paragraph_review(
                ws,
                0,
                Some("Sharper rewritten paragraph.".into()),
                "Tighten whole paragraph.".into(),
                Some("Reviewer".into()),
                w,
                app_cx,
            )
        })
        .expect("workspace open")
        .expect("paragraph review id");
    vcx.run_until_parked();

    // Seeding a review auto-opens the Review sidebar; close it so we test clicking `.review-bar`
    // while the Review drawer is closed.
    vcx.simulate_keystrokes("cmd-shift-c");
    advance_ms(&mut vcx, 200);

    // Precondition: Review sidebar is closed, paragraph `.review-bar` is painted in right margin.
    assert_eq!(snap(&mut vcx, handle).right_drawer, RightDrawer::None);
    let bar_bounds = handle
        .update(&mut vcx, |ws, _, app_cx| {
            test_support::editor_review_bar_bounds(ws, &review_id, app_cx)
        })
        .expect("workspace open")
        .expect("paragraph review bar should be painted");

    // Hover within the generous `-8px` horizontal hit zone of the bar (5px left of bar_bounds.left()).
    let hit_pt = point(
        bar_bounds.left() - px(5.0),
        bar_bounds.top() + bar_bounds.size.height * 0.5,
    );
    vcx.simulate_event(gpui::MouseMoveEvent {
        position: hit_pt,
        pressed_button: None,
        modifiers: Modifiers::none(),
    });
    vcx.run_until_parked();

    let (cursor, hovered_pair) = handle
        .update(&mut vcx, |ws, _, app_cx| {
            (
                test_support::editor_cursor_style(ws, app_cx),
                test_support::hovered_review_id(ws, app_cx),
            )
        })
        .expect("workspace open");
    assert_eq!(cursor, gpui::CursorStyle::PointingHand);
    assert_eq!(hovered_pair.0.as_deref(), Some(review_id.as_str()));

    // Clicking the `.review-bar` opens Review sidebar, activates that item, and fires `review-pulse`.
    click_at(&mut vcx, hit_pt, 1, Modifiers::none());
    let after_click = snap(&mut vcx, handle);
    assert_eq!(after_click.right_drawer, RightDrawer::Review);
    assert_eq!(
        after_click.active_review_id.as_deref(),
        Some(review_id.as_str())
    );
    assert!(
        handle
            .update(&mut vcx, |ws, _, app_cx| {
                test_support::editor_review_flash_active(ws, app_cx)
            })
            .expect("workspace open"),
        "clicking .review-bar must trigger one-shot review-pulse ('focus')"
    );
    // Review panel syncs hovered card id when open.
    let (_, panel_hovered) = handle
        .update(&mut vcx, |ws, _, app_cx| {
            test_support::hovered_review_id(ws, app_cx)
        })
        .expect("workspace open");
    assert_eq!(panel_hovered.as_deref(), Some(review_id.as_str()));

    // Wait > 280 ms: review-pulse auto-expires cleanly and stops animating.
    advance_ms(&mut vcx, 320);
    assert!(
        !handle
            .update(&mut vcx, |ws, _, app_cx| {
                test_support::editor_review_flash_active(ws, app_cx)
            })
            .expect("workspace open"),
        "review-pulse must settle cleanly after 280 ms"
    );

    // Apply the suggestion (`Ctrl+Shift+Return`): replaces text and triggers 260 ms applied flash.
    vcx.simulate_keystrokes("ctrl-shift-enter");
    vcx.run_until_parked();
    assert!(
        snap(&mut vcx, handle)
            .markdown
            .contains("Sharper rewritten paragraph.")
    );
    assert!(
        handle
            .update(&mut vcx, |ws, _, app_cx| {
                test_support::editor_review_flash_active(ws, app_cx)
            })
            .expect("workspace open"),
        "applying a review suggestion must trigger review-applied-flash"
    );
    advance_ms(&mut vcx, 300);
    assert!(
        !handle
            .update(&mut vcx, |ws, _, app_cx| {
                test_support::editor_review_flash_active(ws, app_cx)
            })
            .expect("workspace open"),
        "review-applied-flash must settle cleanly after 260 ms"
    );
}

/// Reduced-motion durations for `review-pulse` (180 ms) & `review-applied-flash` (160 ms).
#[gpui::test]
fn slice2_review_flashes_respect_reduced_motion_timings(cx: &mut TestAppContext) {
    let prefs = Prefs {
        motion: thoughtbox::prefs::Motion::Reduced,
        ..Prefs::default()
    };
    let (mut vcx, handle) = open_test_workspace_with_prefs(cx, "Quick brown fox.", prefs);
    handle
        .update(&mut vcx, |ws, w, app_cx| {
            test_support::seed_reviews(
                ws,
                vec![test_support::SeedReview {
                    quote: Some("Quick".into()),
                    replace: Some("Swift".into()),
                    body: "Stronger adjective.".into(),
                    author: Some("Reviewer".into()),
                }],
                w,
                app_cx,
            );
        })
        .expect("seed review");
    vcx.run_until_parked();

    // `Ctrl+Shift+]` focuses review item and triggers reduced 180 ms pulse.
    vcx.simulate_keystrokes("ctrl-shift-]");
    vcx.run_until_parked();
    assert!(
        handle
            .update(&mut vcx, |ws, _, app_cx| {
                test_support::editor_review_flash_active(ws, app_cx)
            })
            .expect("workspace open")
    );
    advance_ms(&mut vcx, 120);
    assert!(
        handle
            .update(&mut vcx, |ws, _, app_cx| {
                test_support::editor_review_flash_active(ws, app_cx)
            })
            .expect("workspace open")
    );
    advance_ms(&mut vcx, 80);
    assert!(
        !handle
            .update(&mut vcx, |ws, _, app_cx| {
                test_support::editor_review_flash_active(ws, app_cx)
            })
            .expect("workspace open"),
        "reduced-motion review-pulse must expire by 180 ms"
    );

    // `Ctrl+Shift+Return` applies and triggers reduced 160 ms applied flash.
    vcx.simulate_keystrokes("ctrl-shift-enter");
    vcx.run_until_parked();
    assert!(
        handle
            .update(&mut vcx, |ws, _, app_cx| {
                test_support::editor_review_flash_active(ws, app_cx)
            })
            .expect("workspace open")
    );
    advance_ms(&mut vcx, 180);
    assert!(
        !handle
            .update(&mut vcx, |ws, _, app_cx| {
                test_support::editor_review_flash_active(ws, app_cx)
            })
            .expect("workspace open"),
        "reduced-motion review-applied-flash must expire by 160 ms"
    );
}

/// Non-Vim keyboard-led caret tinting (`alternatives.ts:598-664`), 120 ms opacity fade-in
/// (`editor.css:121-128`), and singleton 1-variant inline Word/Sentence marks while Alternatives
/// panel is open (`decor.ts:278, 324-352, 606-624`).
#[gpui::test]
fn slice2_keyboard_led_caret_tint_fade_and_singleton_inline_marks(cx: &mut TestAppContext) {
    let md = concat!(
        "This one keeps the others.\n",
        "<!-- write_on {\"version\":1,\"html\":\"<p>This one <span data-vid=\\\"w1\\\">keeps</span> the others.</p>\",",
        "\"groups\":{\"w1\":{\"scope\":\"word\",\"variants\":[\"keeps\",\"holds\",\"saves\"],\"active\":0}}} -->\n"
    );
    let (mut vcx, handle) = open_test_workspace(cx, md);

    // Click at start of line (`mousedown` sets `led = false`): no caret tint on `"keeps"`.
    let line0 = *snap(&mut vcx, handle)
        .visible_lines
        .first()
        .expect("line 0");
    click_at(
        &mut vcx,
        point(
            line0.origin.x + px(2.0),
            line0.origin.y + line0.size.height * 0.5,
        ),
        1,
        Modifiers::none(),
    );
    let (tint0, _) = handle
        .update(&mut vcx, |ws, _, app_cx| {
            test_support::editor_hover_tint(ws, app_cx)
        })
        .expect("workspace open");
    assert_eq!(tint0, None);

    // Arrow right into `"keeps"` (non-Vim keyboard navigation sets `led = true` and starts 120 ms fade-in).
    for _ in 0..10 {
        vcx.simulate_keystrokes("right");
    }
    vcx.run_until_parked();
    let (tint_entered, alpha_start) = handle
        .update(&mut vcx, |ws, _, app_cx| {
            test_support::editor_hover_tint(ws, app_cx)
        })
        .expect("workspace open");
    assert!(
        tint_entered.is_some(),
        "arrowing into an alternative group in non-Vim mode must activate keyboard-led caret tint"
    );
    assert!(
        alpha_start < 1.0,
        "entering hover/caret tint must start 120 ms fade-in below full opacity (got {alpha_start})"
    );
    assert!(snap(&mut vcx, handle).animating);

    // After 150 ms, fade-in settles cleanly at opacity 1.0 with zero redraw storm.
    advance_ms(&mut vcx, 150);
    let (tint_settled, alpha_end) = handle
        .update(&mut vcx, |ws, _, app_cx| {
            test_support::editor_hover_tint(ws, app_cx)
        })
        .expect("workspace open");
    assert!(tint_settled.is_some());
    assert!((alpha_end - 1.0).abs() < 1e-3);
    assert!(
        !snap(&mut vcx, handle).animating,
        "hover tint fade must stop requesting animation frames once settled"
    );

    // Typing a character clears `led = false` -> caret tint turns off while typing.
    vcx.simulate_input("s");
    vcx.run_until_parked();
    let (tint_typing, _) = handle
        .update(&mut vcx, |ws, _, app_cx| {
            test_support::editor_hover_tint(ws, app_cx)
        })
        .expect("workspace open");
    assert_eq!(
        tint_typing, None,
        "typing text must clear keyboard-led caret tint"
    );

    // Singleton 1-variant inline Word mark: place caret on `"others"` (not yet a group),
    // open Alternatives (`Ctrl+Shift+A` -> 1 variant + draft row = 2 rows), verify inline mark paints with 2 dots.
    vcx.simulate_keystrokes("cmd-right left left left");
    vcx.run_until_parked();
    vcx.simulate_keystrokes("cmd-shift-a");
    advance_ms(&mut vcx, 250);
    let opened = snap(&mut vcx, handle);
    let active_vid = opened
        .left_drawer
        .as_ref()
        .map(|a| a.vid.clone())
        .expect("Alternatives panel should open on singleton word");
    let painted = handle
        .update(&mut vcx, |ws, _, app_cx| {
            test_support::editor_painted_inline_alts(ws, app_cx)
        })
        .expect("workspace open");
    let singleton_mark = painted
        .iter()
        .find(|m| m.id == active_vid)
        .expect("1-variant inline Word group must paint underline + dots while Alternatives panel has >= 2 rows");
    assert_eq!(singleton_mark.scope, editor::Scope::Word);
    assert!(
        singleton_mark.variants >= 2,
        "singleton inline mark must paint max(variants, active_panel_rows) >= 2 dots, got {}",
        singleton_mark.variants
    );
}

// ============================================================================
// 5. Scope-bound AI Alternatives generation, Phrase scope, and stale-token guard
// ============================================================================

/// Regression test for the critical Sentence-scope bug: when the caret sits at the end of
/// `"typed."` and the user switches the Alternatives sidebar to `Sentence` and asks AI (`??`),
/// the request MUST target the full sentence (never `"typed"`), single-word synonyms MUST be
/// rejected by the sanity guard, and only a single Sentence underline lane may paint.
#[gpui::test]
fn slice2_alternatives_sentence_tab_targets_full_sentence_and_rejects_word_synonyms(
    cx: &mut TestAppContext,
) {
    let text = "Most writing tools keep the last thing you typed. This one keeps the others too.";
    let (mut vcx, handle) = open_test_workspace(cx, text);
    // Place collapsed caret right after `"typed."` (offset 49) — exact repro of the bug!
    handle
        .update(&mut vcx, |ws, _, app_cx| {
            ws.select_range(49..49, app_cx);
        })
        .expect("workspace open");
    vcx.run_until_parked();

    // Open Alternatives (Word on `"typed"`), then Tab to `Sentence` and type `??`.
    vcx.simulate_keystrokes("cmd-shift-a");
    assert_eq!(
        snap(&mut vcx, handle).alternatives_scope,
        Some(AltScope::Word)
    );

    vcx.simulate_keystrokes("tab");
    let sent_snap = snap(&mut vcx, handle);
    assert_eq!(sent_snap.alternatives_scope, Some(AltScope::Sentence));
    assert_eq!(
        sent_snap.sidebar_rows.first().map(|r| r.text.as_str()),
        Some("Most writing tools keep the last thing you typed.")
    );

    vcx.simulate_input("??");
    let asking = snap(&mut vcx, handle);
    assert_eq!(
        asking.left_drawer.as_ref().map(|a| a.phase),
        Some(AltPanelPhase::AskingAi)
    );

    // Verify the captured generation token targets the FULL SENTENCE, never `"typed"`.
    let token = handle
        .update(&mut vcx, |ws, _, _| ws.last_alt_request())
        .expect("workspace open")
        .expect("AI generation token captured");
    assert_eq!(token.scope, editor::Scope::Sentence);
    assert_eq!(
        token.target_text,
        "Most writing tools keep the last thing you typed."
    );
    assert_eq!(token.range_in_block, 0..49);

    // Single-word synonyms MUST be rejected by the Sentence sanity guard!
    let accepted_bad = handle
        .update(&mut vcx, |ws, window, app_cx| {
            ws.deliver_ai_suggestions_for_token(
                &token,
                &["wrote", "entered", "put down", "drafted", "keyed in"],
                window,
                app_cx,
            )
        })
        .expect("workspace open");
    assert!(
        !accepted_bad,
        "single-word synonyms must NEVER be accepted as Sentence alternatives"
    );
    vcx.run_until_parked();
    let after_bad = snap(&mut vcx, handle);
    assert_eq!(
        after_bad.sidebar_rows.len(),
        2, // original sentence + draft row (no polluted word synonyms)
        "rejected synonyms must not pollute Sentence variants: {:?}",
        after_bad.sidebar_rows
    );

    // Ask AI again on Sentence and deliver genuine full-sentence alternatives.
    vcx.simulate_input("??");
    let token2 = handle
        .update(&mut vcx, |ws, _, _| ws.last_alt_request())
        .expect("workspace open")
        .expect("second Sentence token");
    assert_eq!(token2.scope, editor::Scope::Sentence);
    assert!(token2.request_id > token.request_id);

    let accepted_good = handle
        .update(&mut vcx, |ws, window, app_cx| {
            ws.deliver_ai_suggestions_for_token(
                &token2,
                &[
                    "Most editors only remember your final edit.",
                    "Ordinary writing apps save just your latest line.",
                    "Most apps discard every draft except the last one.",
                ],
                window,
                app_cx,
            )
        })
        .expect("workspace open");
    assert!(accepted_good);
    vcx.run_until_parked();

    // Editor paints exactly ONE Sentence underline + dot row over `0..49` (never stacked doubles!).
    let painted = handle
        .update(&mut vcx, |ws, _, app_cx| {
            test_support::editor_painted_inline_alts(ws, app_cx)
        })
        .expect("workspace open");
    assert_eq!(
        painted.len(),
        1,
        "Sentence must paint exactly ONE inline mark (no double underline/dots), got {painted:?}"
    );
    assert_eq!(painted[0].scope, editor::Scope::Sentence);
    assert_eq!(painted[0].range, 0..49);
}
/// Switching scope tabs invalidates any in-flight AI request so a stale `Word` response can
/// NEVER land inside the `Sentence` tab.
#[gpui::test]
fn slice2_alternatives_stale_word_response_rejected_after_switching_to_sentence(
    cx: &mut TestAppContext,
) {
    let text = "Most writing tools keep the last thing you typed. This one keeps the others too.";
    let (mut vcx, handle) = open_test_workspace(cx, text);
    handle
        .update(&mut vcx, |ws, _, app_cx| {
            ws.select_range(45..45, app_cx);
        })
        .expect("workspace open");
    vcx.run_until_parked();

    vcx.simulate_keystrokes("cmd-shift-a");
    vcx.simulate_input("??");
    let word_token = handle
        .update(&mut vcx, |ws, _, _| ws.last_alt_request())
        .expect("workspace open")
        .expect("word token");
    assert_eq!(word_token.scope, editor::Scope::Word);
    assert_eq!(word_token.target_text, "typed");

    // Switch immediately to Sentence before the Word request completes.
    vcx.simulate_keystrokes("tab");
    let on_sentence = snap(&mut vcx, handle);
    assert_eq!(on_sentence.alternatives_scope, Some(AltScope::Sentence));
    assert_eq!(
        on_sentence.left_drawer.as_ref().map(|a| a.phase),
        Some(AltPanelPhase::Browsing),
        "rescoping must cancel AskingAi immediately"
    );

    // Late Word response arrives — MUST be rejected!
    let leaked = handle
        .update(&mut vcx, |ws, window, app_cx| {
            ws.deliver_ai_suggestions_for_token(&word_token, &["wrote", "drafted"], window, app_cx)
        })
        .expect("workspace open");
    assert!(
        !leaked,
        "stale Word response must be rejected after switching to Sentence"
    );
    vcx.run_until_parked();
    let after = snap(&mut vcx, handle);
    assert!(
        !after.sidebar_rows.iter().any(|r| r.text == "wrote"),
        "stale Word suggestion must never appear in Sentence rows: {:?}",
        after.sidebar_rows
    );
}

/// Selecting a multi-word sub-sentence string opens `Phrase` scope (`Phrase · Sentence · Paragraph`),
/// targets those exact words for AI generation, and round-trips cleanly across scope tabs.
#[gpui::test]
fn slice2_alternatives_multi_word_selection_opens_phrase_scope_and_roundtrips_tabs(
    cx: &mut TestAppContext,
) {
    let text = "Most writing tools keep the last thing you typed. This one keeps the others too.";
    let (mut vcx, handle) = open_test_workspace(cx, text);
    // Select `"the last thing you typed"` (24..48).
    handle
        .update(&mut vcx, |ws, _, app_cx| {
            ws.select_range(24..48, app_cx);
        })
        .expect("workspace open");
    vcx.run_until_parked();

    vcx.simulate_keystrokes("cmd-shift-a");
    let opened = snap(&mut vcx, handle);
    assert_eq!(opened.alternatives_scope, Some(AltScope::Phrase));
    assert_eq!(
        opened.sidebar_controls,
        vec!["Phrase", "Sentence", "Paragraph"]
    );
    assert_eq!(
        opened.sidebar_rows.first().map(|r| r.text.as_str()),
        Some("the last thing you typed")
    );

    // Asking AI on Phrase targets those exact words with `Scope::Phrase`.
    vcx.simulate_input("??");
    let phrase_token = handle
        .update(&mut vcx, |ws, _, _| ws.last_alt_request())
        .expect("workspace open")
        .expect("phrase token");
    assert_eq!(phrase_token.scope, editor::Scope::Phrase);
    assert_eq!(phrase_token.target_text, "the last thing you typed");

    // Tab widens to Sentence while keeping the Phrase slot remembered; Shift+Tab returns to Phrase!
    vcx.simulate_keystrokes("tab");
    let on_sent = snap(&mut vcx, handle);
    assert_eq!(on_sent.alternatives_scope, Some(AltScope::Sentence));
    assert_eq!(
        on_sent.sidebar_controls,
        vec!["Phrase", "Sentence", "Paragraph"]
    );

    vcx.simulate_keystrokes("shift-tab");
    let back_to_phrase = snap(&mut vcx, handle);
    assert_eq!(back_to_phrase.alternatives_scope, Some(AltScope::Phrase));
    assert_eq!(
        back_to_phrase.sidebar_rows.first().map(|r| r.text.as_str()),
        Some("the last thing you typed")
    );
}

/// Selecting all words of a sentence without dragging over its trailing period resolves directly
/// to `Sentence` (including `.`) instead of creating a redundant full-sentence `Word`/`Phrase` lane.
#[gpui::test]
fn slice2_alternatives_selecting_sentence_without_period_resolves_to_sentence_single_underline(
    cx: &mut TestAppContext,
) {
    let text = "Most writing tools keep the last thing you typed. This one keeps the others too.";
    let (mut vcx, handle) = open_test_workspace(cx, text);
    handle
        .update(&mut vcx, |ws, _, app_cx| {
            ws.select_range(0..48, app_cx);
        })
        .expect("workspace open");
    vcx.run_until_parked();

    vcx.simulate_keystrokes("cmd-shift-a");
    let opened = snap(&mut vcx, handle);
    assert_eq!(opened.alternatives_scope, Some(AltScope::Sentence));
    assert_eq!(
        opened.sidebar_controls,
        vec!["Word", "Sentence", "Paragraph"]
    );
    assert_eq!(
        opened.sidebar_rows.first().map(|r| r.text.as_str()),
        Some("Most writing tools keep the last thing you typed.")
    );
    let painted = handle
        .update(&mut vcx, |ws, _, app_cx| {
            test_support::editor_painted_inline_alts(ws, app_cx)
        })
        .expect("workspace open");
    assert_eq!(painted.len(), 1);
    assert_eq!(painted[0].scope, editor::Scope::Sentence);
    assert_eq!(painted[0].range, 0..49);
}

/// Requirement 2: Right sidebars (`Overflow` and `Review`) stay open on center editor clicks,
/// and implement the smart `Esc` cascade (clearing selection or exiting Vim Insert/Visual first,
/// then closing the right sidebar cleanly).
#[gpui::test]
fn slice2_right_sidebar_stays_open_on_center_click_and_smart_esc_cascade(cx: &mut TestAppContext) {
    let (mut vcx, handle) =
        open_test_workspace(cx, "Morning sunlight hits the desk.\n\nSecond line.");
    let initial = snap(&mut vcx, handle);
    let line0 = *initial.visible_lines.first().expect("line 0");
    let line_last = *initial.visible_lines.last().expect("last line");
    let center_click = point(
        line_last.origin.x + px(24.0),
        line_last.origin.y + line_last.size.height * 0.5,
    );

    // 1. Overflow stays open when clicking in the center editor canvas; caret moves freely.
    vcx.simulate_keystrokes("cmd-shift-d");
    assert!(is_overflow_open(&snap(&mut vcx, handle)));
    click_at(&mut vcx, center_click, 1, Modifiers::none());
    let after_center = snap(&mut vcx, handle);
    assert!(
        is_overflow_open(&after_center),
        "clicking center editor canvas MUST NOT close Overflow"
    );
    assert_eq!(after_center.focus, FocusTarget::Editor);
    assert!(after_center.caret > "Morning sunlight".len());

    // 2. Editor focused (Vim OFF) + Overflow open -> Esc closes Overflow cleanly.
    vcx.simulate_keystrokes("escape");
    let after_esc = snap(&mut vcx, handle);
    assert!(
        !is_overflow_open(&after_esc),
        "Esc with Editor focused (no modal) must close Overflow"
    );

    // 3. Review stays open on center click, and Esc from Editor closes Review cleanly.
    vcx.simulate_keystrokes("cmd-shift-c");
    assert!(is_review_open(&snap(&mut vcx, handle)));
    click_at(
        &mut vcx,
        point(
            line0.origin.x + px(16.0),
            line0.origin.y + line0.size.height * 0.5,
        ),
        1,
        Modifiers::none(),
    );
    assert!(
        is_review_open(&snap(&mut vcx, handle)),
        "clicking center editor canvas MUST NOT close Review"
    );
    vcx.simulate_keystrokes("escape");
    assert!(
        !is_review_open(&snap(&mut vcx, handle)),
        "Esc with Editor focused must close Review"
    );

    // 4. Inside Overflow (Vim OFF): active selection -> first Esc clears selection, second closes.
    vcx.simulate_keystrokes("cmd-shift-d");
    click_at(&mut vcx, point(px(1140.0), px(300.0)), 1, Modifiers::none());
    vcx.simulate_input("Spare note here.");
    vcx.simulate_keystrokes("cmd-a");
    let selected = snap(&mut vcx, handle);
    assert_eq!(selected.focus, FocusTarget::OverflowField);
    assert!(!selected.overflow_selection.is_empty());

    vcx.simulate_keystrokes("escape");
    let cleared = snap(&mut vcx, handle);
    assert!(
        is_overflow_open(&cleared),
        "first Esc with active selection in Overflow must keep Overflow open"
    );
    assert_eq!(cleared.focus, FocusTarget::OverflowField);
    assert!(
        cleared.overflow_selection.is_empty(),
        "first Esc must clear Overflow selection"
    );

    vcx.simulate_keystrokes("escape");
    let closed = snap(&mut vcx, handle);
    assert!(
        !is_overflow_open(&closed),
        "second Esc with no selection in Overflow must close Overflow"
    );
    assert_eq!(
        closed.focus,
        FocusTarget::Editor,
        "closing Overflow with Esc must return focus to main editor"
    );

    // 5. Editor focused with Vim ON (Insert mode) while Overflow is open: first Esc exits
    //    Insert -> Normal (Overflow stays open), second Esc in Normal closes Overflow!
    handle
        .update(&mut vcx, |ws, w, app_cx| {
            ws.run_command_for_test("vim.toggle", w, app_cx);
        })
        .expect("toggle vim");
    vcx.run_until_parked();
    vcx.simulate_keystrokes("cmd-shift-d");
    // Return focus to main editor canvas while keeping Overflow open.
    click_at(&mut vcx, center_click, 1, Modifiers::none());
    assert_eq!(snap(&mut vcx, handle).focus, FocusTarget::Editor);
    vcx.simulate_keystrokes("i");
    assert_eq!(
        snap(&mut vcx, handle).chrome.vim_badge.as_deref(),
        Some("INSERT")
    );
    vcx.simulate_keystrokes("escape");
    let after_insert_esc = snap(&mut vcx, handle);
    assert!(
        is_overflow_open(&after_insert_esc),
        "first Esc in Vim Insert must exit to Normal without closing Overflow"
    );
    assert_eq!(after_insert_esc.chrome.vim_badge.as_deref(), Some("NORMAL"));
    vcx.simulate_keystrokes("escape");
    assert!(
        !is_overflow_open(&snap(&mut vcx, handle)),
        "second Esc in Vim Normal must close Overflow"
    );
}

/// Requirements 3 & 4: While Overflow is open and focused, the main editor keeps a persistent
/// landing caret visible AND renders a live non-destructive inline preview matching either the
/// selected text or current non-empty paragraph (none on an empty line), with zero Document or
/// History mutation, matching `Cmd+Return` (`use`) identically.
#[gpui::test]
fn slice2_overflow_persistent_landing_caret_and_live_non_destructive_preview(
    cx: &mut TestAppContext,
) {
    let initial_md = "Opening line.\n\nClosing line.";
    let (mut vcx, handle) = open_test_workspace(cx, initial_md);
    let overflow_text = "Spare lines wait here.\n\nSecond spare thought.";
    handle
        .update(&mut vcx, |ws, _, app_cx| {
            ws.set_overflow_for_test(overflow_text.into(), app_cx);
            ws.select_range(13..13, app_cx);
        })
        .expect("seed overflow and place caret");
    vcx.run_until_parked();
    let rev_before = snap(&mut vcx, handle).doc_rev;
    vcx.simulate_keystrokes("cmd-shift-d");

    // Click inside Overflow to focus it.
    click_at(&mut vcx, point(px(1140.0), px(300.0)), 1, Modifiers::none());
    let focused_ovf = snap(&mut vcx, handle);
    assert_eq!(focused_ovf.focus, FocusTarget::OverflowField);
    assert!(
        focused_ovf.caret_alpha > 0.5,
        "main-editor persistent landing caret must remain visible while Overflow is focused (got {})",
        focused_ovf.caret_alpha
    );
    assert_eq!(
        focused_ovf.markdown, initial_md,
        "live preview must NEVER mutate Document"
    );
    assert_eq!(
        focused_ovf.doc_rev, rev_before,
        "live preview must NEVER mutate Document or push History entries"
    );
    assert!(
        focused_ovf.overflow_preview.is_some(),
        "cursor on non-empty Overflow paragraph must show live inline preview"
    );

    // Select exact phrase "wait here" in Overflow -> preview updates instantaneously to "wait here".
    let phrase_pos = overflow_text.find("wait here").expect("phrase");
    handle
        .update(&mut vcx, |ws, _, app_cx| {
            ws.select_overflow_for_test(phrase_pos..(phrase_pos + "wait here".len()), app_cx);
        })
        .expect("select phrase in overflow");
    vcx.run_until_parked();
    let phrase_snap = snap(&mut vcx, handle);
    assert_eq!(
        phrase_snap.overflow_preview.as_deref(),
        Some("wait here"),
        "selected phrase in Overflow must preview that exact phrase on the main page"
    );
    assert_eq!(phrase_snap.markdown, initial_md);
    assert_eq!(phrase_snap.doc_rev, rev_before);

    // Move Overflow cursor onto the blank line between paragraphs -> preview disappears, caret stays.
    let blank = "Spare lines wait here.\n".len();
    handle
        .update(&mut vcx, |ws, _, app_cx| {
            ws.select_overflow_for_test(blank..blank, app_cx);
        })
        .expect("move to blank line");
    vcx.run_until_parked();
    let blank_snap = snap(&mut vcx, handle);
    assert_eq!(
        blank_snap.overflow_preview, None,
        "empty line in Overflow must show no preview text"
    );
    assert!(
        blank_snap.caret_alpha > 0.5,
        "persistent landing caret must still remain visible on empty Overflow line"
    );

    // Move Overflow cursor onto the second paragraph -> preview matches second paragraph.
    let second = overflow_text.find("Second").expect("second para");
    handle
        .update(&mut vcx, |ws, _, app_cx| {
            ws.select_overflow_for_test(second..second, app_cx);
        })
        .expect("move to second para");
    vcx.run_until_parked();
    let para_snap = snap(&mut vcx, handle);
    assert_eq!(
        para_snap.overflow_preview.as_deref(),
        Some("Second spare thought.")
    );
    assert_eq!(para_snap.doc_rev, rev_before);

    // Commit with Cmd+Return -> commits the EXACT previewed text into the main document.
    vcx.simulate_keystrokes("cmd-enter");
    let committed = snap(&mut vcx, handle);
    assert_eq!(committed.focus, FocusTarget::Editor);
    assert_eq!(committed.overflow_preview, None);
    assert!(
        committed
            .markdown
            .contains("Opening line.Second spare thought."),
        "Cmd+Return must commit the exact previewed text at the landing caret, got {:?}",
        committed.markdown
    );
    assert!(committed.doc_rev > rev_before);
    assert!(committed.doc_can_undo);
}

/// Requirement 5: Full Vim mode inside Overflow (Normal / Insert / Visual / VisualLine, motions,
/// operators, undo/redo, live preview tracking Visual selection, Esc cascade, and immediate
/// Settings Vim toggle sync).
#[gpui::test]
fn slice2_overflow_full_vim_mode_motions_visual_live_preview_and_settings_sync(
    cx: &mut TestAppContext,
) {
    let (mut vcx, handle) = open_test_workspace(cx, "Main draft.");
    handle
        .update(&mut vcx, |ws, w, app_cx| {
            ws.set_overflow_for_test("Alpha beta gamma.\n\nSecond line here.".into(), app_cx);
            ws.run_command_for_test("vim.toggle", w, app_cx);
        })
        .expect("seed overflow + enable vim");
    vcx.run_until_parked();

    vcx.simulate_keystrokes("cmd-shift-d");
    click_at(&mut vcx, point(px(1140.0), px(300.0)), 1, Modifiers::none());
    let focused = snap(&mut vcx, handle);
    assert_eq!(focused.focus, FocusTarget::OverflowField);
    assert_eq!(
        focused.overflow_vim_mode,
        editor::VimMode::Normal,
        "Overflow must start in Vim Normal mode when prefs.vim_mode is enabled"
    );
    assert_eq!(focused.chrome.vim_badge.as_deref(), Some("NORMAL"));

    // Navigate with `gg` to start of Overflow, `w` to "beta", enter Visual `v`, `e` to select "beta".
    vcx.simulate_keystrokes("g g");
    vcx.simulate_keystrokes("w");
    vcx.simulate_keystrokes("v");
    vcx.simulate_keystrokes("e");
    let visual = snap(&mut vcx, handle);
    assert_eq!(visual.overflow_vim_mode, editor::VimMode::Visual);
    assert_eq!(visual.chrome.vim_badge.as_deref(), Some("VISUAL"));
    assert_eq!(
        visual.overflow_preview.as_deref(),
        Some("beta"),
        "Vim Visual selection in Overflow must live-update main-page inline preview"
    );

    // First Esc exits Visual back to Normal (keeping Overflow open).
    vcx.simulate_keystrokes("escape");
    let back_normal = snap(&mut vcx, handle);
    assert!(is_overflow_open(&back_normal));
    assert_eq!(back_normal.overflow_vim_mode, editor::VimMode::Normal);
    assert_eq!(
        back_normal.overflow_preview.as_deref(),
        Some("Alpha beta gamma.")
    );

    // Vim Insert + typing + Esc + `u` undo + `ctrl-r` redo inside Overflow.
    // Note: after `ve` + `Esc`, the Vim Normal cursor sits on the final char `'a'` of `"beta"`,
    // so `i` + `"X"` inserts before `'a'` -> `"betXa"`.
    vcx.simulate_keystrokes("i");
    assert_eq!(
        snap(&mut vcx, handle).overflow_vim_mode,
        editor::VimMode::Insert
    );
    vcx.simulate_input("X");
    vcx.simulate_keystrokes("escape");
    let after_insert = snap(&mut vcx, handle);
    assert_eq!(after_insert.overflow_vim_mode, editor::VimMode::Normal);
    assert!(
        after_insert
            .sidebar_input_text
            .as_deref()
            .unwrap_or("")
            .contains("betXa"),
        "Vim Insert typing in Overflow must edit text, got {:?}",
        after_insert.sidebar_input_text
    );
    vcx.simulate_keystrokes("u");
    assert!(
        !snap(&mut vcx, handle)
            .sidebar_input_text
            .as_deref()
            .unwrap_or("")
            .contains("betXa"),
        "Vim `u` in Overflow Normal mode must undo"
    );
    vcx.simulate_keystrokes("ctrl-r");
    assert!(
        snap(&mut vcx, handle)
            .sidebar_input_text
            .as_deref()
            .unwrap_or("")
            .contains("betXa"),
        "Vim `Ctrl+R` in Overflow Normal mode must redo"
    );
    vcx.simulate_keystrokes("u");

    // VisualLine (`V`) on first line + Cmd+Return drops that exact line onto the main page!
    vcx.simulate_keystrokes("shift-v");
    let vline = snap(&mut vcx, handle);
    assert_eq!(vline.overflow_vim_mode, editor::VimMode::VisualLine);
    assert_eq!(vline.chrome.vim_badge.as_deref(), Some("VISUAL LINE"));
    assert_eq!(vline.overflow_preview.as_deref(), Some("Alpha beta gamma."));
    vcx.simulate_keystrokes("cmd-enter");
    let after_use = snap(&mut vcx, handle);
    assert_eq!(after_use.focus, FocusTarget::Editor);
    assert!(
        after_use.markdown.contains("Alpha beta gamma."),
        "Cmd+Return from Overflow Vim VisualLine must commit the selected line to the main page, got {:?}",
        after_use.markdown
    );

    // Toggling Vim mode OFF updates Overflow immediately.
    handle
        .update(&mut vcx, |ws, w, app_cx| {
            ws.run_command_for_test("vim.toggle", w, app_cx);
        })
        .expect("disable vim");
    vcx.run_until_parked();
    assert_eq!(
        snap(&mut vcx, handle).overflow_vim_mode,
        editor::VimMode::Off,
        "toggling Vim mode in Settings/command must update Overflow immediately"
    );

    // Re-enable Vim mode, focus Overflow in Normal mode, and verify Esc closes Overflow cleanly.
    handle
        .update(&mut vcx, |ws, w, app_cx| {
            ws.run_command_for_test("vim.toggle", w, app_cx);
        })
        .expect("re-enable vim");
    vcx.run_until_parked();
    click_at(&mut vcx, point(px(1140.0), px(300.0)), 1, Modifiers::none());
    assert_eq!(
        snap(&mut vcx, handle).overflow_vim_mode,
        editor::VimMode::Normal
    );
    vcx.simulate_keystrokes("escape");
    let closed = snap(&mut vcx, handle);
    assert!(
        !is_overflow_open(&closed),
        "Esc in Overflow Vim Normal mode (no selection) must close Overflow"
    );
    assert_eq!(closed.focus, FocusTarget::Editor);
}

/// Opening Overflow immediately focuses `OverflowEditor` at line 1 col 0 on first open (with
/// immediate live inline preview and persistent main landing caret), remembers & restores the
/// exact cursor position across close/reopen (clearing any stale selection), and supports the
/// full `⇧⌘D` -> move -> `Esc` -> reposition main caret -> `⇧⌘D` -> `⌘↩` dance across keyboard,
/// Command Palette, and bottom-right Overflow icon triggers.
#[gpui::test]
fn slice2_overflow_immediate_focus_first_open_and_cursor_memory_dance(cx: &mut TestAppContext) {
    let initial_md = "Spot A line.\n\nSpot B line.";
    let overflow_text = "First spare paragraph.\n\nSecond spare paragraph.\n\nThird spare.";
    let (mut vcx, handle) = open_test_workspace(cx, initial_md);
    handle
        .update(&mut vcx, |ws, _, app_cx| {
            ws.set_overflow_for_test(overflow_text.into(), app_cx);
            ws.select_range(12..12, app_cx);
        })
        .expect("seed overflow and place main caret at spot A");
    vcx.run_until_parked();

    // 1. First open via Cmd+Shift+D immediately focuses Overflow at block 0, col 0 (NOT EOF!)
    //    and immediately activates live inline preview of line 1 at spot A.
    vcx.simulate_keystrokes("cmd-shift-d");
    let first_open = snap(&mut vcx, handle);
    assert!(is_overflow_open(&first_open));
    assert_eq!(
        first_open.focus,
        FocusTarget::OverflowField,
        "first open of Overflow must immediately focus OverflowField"
    );
    assert_eq!(
        first_open.overflow_selection,
        0..0,
        "first open must place Overflow cursor at line 1 col 0 (not EOF), got {:?}",
        first_open.overflow_selection
    );
    assert!(
        first_open.caret_alpha > 0.5,
        "main-editor persistent landing caret must stay visible on immediate Overflow focus"
    );
    assert_eq!(
        first_open.overflow_preview.as_deref(),
        Some("First spare paragraph."),
        "live inline preview must immediately show line 1 on first open"
    );

    // 2. Navigate down to paragraph 2, col 3 (`Second` -> offset after `Sec`), then close via Esc.
    vcx.simulate_keystrokes("down down right right right");
    let moved = snap(&mut vcx, handle);
    let expected_byte = overflow_text.find("Second").expect("second") + 3;
    assert_eq!(
        moved.overflow_selection,
        expected_byte..expected_byte,
        "arrow navigation must land on paragraph 2 col 3"
    );
    assert_eq!(
        moved.overflow_preview.as_deref(),
        Some("Second spare paragraph.")
    );

    vcx.simulate_keystrokes("escape");
    let after_esc = snap(&mut vcx, handle);
    assert!(!is_overflow_open(&after_esc));
    assert_eq!(after_esc.focus, FocusTarget::Editor);
    assert_eq!(after_esc.caret, 12, "main caret must remain at spot A");

    // 3. Reposition main caret to spot B (end of second line) and reopen via Cmd+Shift+D.
    let spot_b = initial_md.len();
    handle
        .update(&mut vcx, |ws, _, app_cx| {
            ws.select_range(spot_b..spot_b, app_cx);
        })
        .expect("move main caret to spot B");
    vcx.run_until_parked();

    vcx.simulate_keystrokes("cmd-shift-d");
    let reopened = snap(&mut vcx, handle);
    assert!(is_overflow_open(&reopened));
    assert_eq!(reopened.focus, FocusTarget::OverflowField);
    assert_eq!(
        reopened.overflow_selection,
        expected_byte..expected_byte,
        "reopening Overflow must restore exact remembered line & column, got {:?}",
        reopened.overflow_selection
    );
    assert_eq!(
        reopened.overflow_preview.as_deref(),
        Some("Second spare paragraph."),
        "reopening Overflow must immediately preview remembered paragraph at spot B"
    );

    // 4. Stale selection is cleared on reopen (collapsing cleanly to remembered caret position).
    vcx.simulate_keystrokes("shift-right shift-right shift-right");
    let with_sel = snap(&mut vcx, handle);
    assert_eq!(
        with_sel.overflow_selection,
        expected_byte..(expected_byte + 3),
        "precondition: selection active before closing"
    );
    vcx.simulate_keystrokes("cmd-shift-d");
    assert!(!is_overflow_open(&snap(&mut vcx, handle)));
    vcx.simulate_keystrokes("cmd-shift-d");
    let reopened_collapsed = snap(&mut vcx, handle);
    assert_eq!(reopened_collapsed.focus, FocusTarget::OverflowField);
    assert_eq!(
        reopened_collapsed.overflow_selection,
        (expected_byte + 3)..(expected_byte + 3),
        "reopening Overflow must clear stale selection while keeping remembered cursor position"
    );

    // 5. Opening via bottom-right Overflow icon also immediately focuses Overflow at remembered cursor.
    vcx.simulate_keystrokes("escape");
    assert_eq!(snap(&mut vcx, handle).focus, FocusTarget::Editor);
    click_at(
        &mut vcx,
        point(px(1280.0 - 22.0 - 13.0), px(807.0 - 23.0 - 9.0)),
        1,
        Modifiers::none(),
    );
    let icon_open = snap(&mut vcx, handle);
    assert!(is_overflow_open(&icon_open));
    assert_eq!(
        icon_open.focus,
        FocusTarget::OverflowField,
        "clicking bottom-right Overflow icon must immediately focus OverflowField"
    );
    assert_eq!(
        icon_open.overflow_selection,
        (expected_byte + 3)..(expected_byte + 3)
    );

    // 6. Opening via Command Palette (`Overflow`) also immediately focuses Overflow at remembered cursor.
    vcx.simulate_keystrokes("escape");
    vcx.simulate_keystrokes("cmd-p");
    vcx.simulate_input("Overflow");
    vcx.simulate_keystrokes("enter");
    let palette_open = snap(&mut vcx, handle);
    assert!(is_overflow_open(&palette_open));
    assert_eq!(
        palette_open.focus,
        FocusTarget::OverflowField,
        "opening Overflow via Command Palette must immediately focus OverflowField"
    );
    assert_eq!(
        palette_open.overflow_selection,
        (expected_byte + 3)..(expected_byte + 3)
    );

    // 7. Commit with Cmd+Return -> inserts remembered paragraph 2 at spot B.
    vcx.simulate_keystrokes("cmd-enter");
    let used = snap(&mut vcx, handle);
    assert_eq!(used.focus, FocusTarget::Editor);
    assert!(
        used.markdown
            .contains("Spot B line.Second spare paragraph."),
        "Cmd+Return after reopen must commit remembered paragraph at spot B, got {:?}",
        used.markdown
    );
}

/// With Vim mode ON, opening Overflow immediately focuses `OverflowEditor` in Vim Normal mode
/// at line 1 col 0 (first open) or the exact remembered position (subsequent opens), even if
/// Overflow was previously closed from Insert or Visual mode.
#[gpui::test]
fn slice2_overflow_vim_immediate_focus_normal_mode_and_cursor_memory_dance(
    cx: &mut TestAppContext,
) {
    let prefs = Prefs {
        vim_mode: true,
        ..Prefs::default()
    };
    let (mut vcx, handle) =
        open_test_workspace_with_prefs(cx, "Spot A paragraph.\n\nSpot B paragraph.", prefs);
    let overflow_text = "Alpha line.\n\nBeta line.\n\nGamma line.";
    handle
        .update(&mut vcx, |ws, _, app_cx| {
            ws.set_overflow_for_test(overflow_text.into(), app_cx);
        })
        .expect("seed overflow");
    vcx.run_until_parked();

    // 1. First open: immediately focused in Vim Normal mode at block 0, col 0 with preview of line 1.
    vcx.simulate_keystrokes("cmd-shift-d");
    let first = snap(&mut vcx, handle);
    assert!(is_overflow_open(&first));
    assert_eq!(first.focus, FocusTarget::OverflowField);
    assert_eq!(first.overflow_vim_mode, editor::VimMode::Normal);
    assert_eq!(first.chrome.vim_badge.as_deref(), Some("NORMAL"));
    assert_eq!(first.overflow_selection, 0..0);
    assert_eq!(first.overflow_preview.as_deref(), Some("Alpha line."));

    // 2. Immediately navigate with Vim `j j l l` (no click needed!) -> lands on "Beta" col 2 (`t`).
    vcx.simulate_keystrokes("j j l l");
    let beta_col2 = overflow_text.find("Beta").expect("beta") + 2;
    let moved = snap(&mut vcx, handle);
    assert_eq!(moved.overflow_selection, beta_col2..beta_col2);
    assert_eq!(moved.overflow_preview.as_deref(), Some("Beta line."));

    // 3. Esc closes Overflow cleanly and restores focus to main editor.
    vcx.simulate_keystrokes("escape");
    let closed = snap(&mut vcx, handle);
    assert!(!is_overflow_open(&closed));
    assert_eq!(closed.focus, FocusTarget::Editor);

    // 4. Move main editor cursor (`j j`) and reopen Overflow -> lands in Normal mode at Beta col 2!
    vcx.simulate_keystrokes("j j");
    vcx.simulate_keystrokes("cmd-shift-d");
    let reopened = snap(&mut vcx, handle);
    assert!(is_overflow_open(&reopened));
    assert_eq!(reopened.focus, FocusTarget::OverflowField);
    assert_eq!(reopened.overflow_vim_mode, editor::VimMode::Normal);
    assert_eq!(reopened.chrome.vim_badge.as_deref(), Some("NORMAL"));
    assert_eq!(
        reopened.overflow_selection,
        beta_col2..beta_col2,
        "reopening Overflow in Vim mode must restore exact remembered Normal position"
    );
    assert_eq!(reopened.overflow_preview.as_deref(), Some("Beta line."));

    // 5. Enter Vim Insert mode, close directly via Cmd+Shift+D -> reopen resumes cleanly in Normal!
    vcx.simulate_keystrokes("i");
    assert_eq!(
        snap(&mut vcx, handle).overflow_vim_mode,
        editor::VimMode::Insert
    );
    vcx.simulate_keystrokes("cmd-shift-d");
    assert!(!is_overflow_open(&snap(&mut vcx, handle)));
    vcx.simulate_keystrokes("cmd-shift-d");
    let after_insert_reopen = snap(&mut vcx, handle);
    assert_eq!(after_insert_reopen.focus, FocusTarget::OverflowField);
    assert_eq!(
        after_insert_reopen.overflow_vim_mode,
        editor::VimMode::Normal,
        "reopening Overflow after closing from Vim Insert must resume in Normal mode"
    );
    assert_eq!(after_insert_reopen.overflow_selection, beta_col2..beta_col2);

    // 6. Enter Vim Visual mode (`v e`), close directly via Cmd+Shift+D -> reopen resumes in Normal
    //    with cleared selection so `j` and `Esc` work immediately!
    vcx.simulate_keystrokes("v e");
    assert_eq!(
        snap(&mut vcx, handle).overflow_vim_mode,
        editor::VimMode::Visual
    );
    vcx.simulate_keystrokes("cmd-shift-d");
    assert!(!is_overflow_open(&snap(&mut vcx, handle)));
    vcx.simulate_keystrokes("cmd-shift-d");
    let after_visual_reopen = snap(&mut vcx, handle);
    assert_eq!(after_visual_reopen.focus, FocusTarget::OverflowField);
    assert_eq!(
        after_visual_reopen.overflow_vim_mode,
        editor::VimMode::Normal,
        "reopening Overflow after closing from Vim Visual must resume in Normal mode"
    );
    assert!(
        after_visual_reopen.overflow_selection.is_empty(),
        "reopening Overflow after closing from Vim Visual must clear stale selection"
    );
    vcx.simulate_keystrokes("j j");
    assert_eq!(
        snap(&mut vcx, handle).overflow_preview.as_deref(),
        Some("Gamma line."),
        "Vim `j` must work immediately on reopen"
    );
    vcx.simulate_keystrokes("escape");
    assert!(
        !is_overflow_open(&snap(&mut vcx, handle)),
        "single Esc in Normal mode on reopen must close Overflow"
    );
}

/// Remembered Overflow cursor clamps safely without panicking when Overflow shrinks, clears,
/// contains multi-byte UTF-8, or receives a `stash` (`⇧⌘X`) while closed.
#[gpui::test]
fn slice2_overflow_cursor_memory_clamps_safely_on_shrink_and_stash(cx: &mut TestAppContext) {
    let (mut vcx, handle) = open_test_workspace(cx, "Morning sunlight hits the desk.");
    let long_overflow =
        "Line one.\n\nLine two.\n\nLine three.\n\nFourth paragraph with plenty of characters.";
    handle
        .update(&mut vcx, |ws, _, app_cx| {
            ws.set_overflow_for_test(long_overflow.into(), app_cx);
        })
        .expect("seed long overflow");
    vcx.run_until_parked();

    // Open Overflow, move cursor deep into the 4th paragraph, then close with Esc.
    vcx.simulate_keystrokes("cmd-shift-d");
    let deep = long_overflow.len() - 4;
    handle
        .update(&mut vcx, |ws, _, app_cx| {
            ws.select_overflow_for_test(deep..deep, app_cx);
        })
        .expect("place deep cursor");
    vcx.run_until_parked();
    vcx.simulate_keystrokes("escape");
    assert!(!is_overflow_open(&snap(&mut vcx, handle)));

    // 1. Shrink Overflow externally to a short multi-byte line -> reopen clamps safely, no panic.
    handle
        .update(&mut vcx, |ws, _, app_cx| {
            ws.set_overflow_for_test("café".into(), app_cx);
        })
        .expect("shrink overflow");
    vcx.run_until_parked();
    vcx.simulate_keystrokes("cmd-shift-d");
    let shrunk = snap(&mut vcx, handle);
    assert_eq!(shrunk.focus, FocusTarget::OverflowField);
    assert_eq!(shrunk.overflow_selection, "café".len().."café".len());
    assert_eq!(shrunk.overflow_preview.as_deref(), Some("café"));

    // 2. Close and empty Overflow -> reopen clamps to 0..0 with no preview.
    vcx.simulate_keystrokes("escape");
    handle
        .update(&mut vcx, |ws, _, app_cx| {
            ws.set_overflow_for_test(String::new(), app_cx);
        })
        .expect("clear overflow");
    vcx.run_until_parked();
    vcx.simulate_keystrokes("cmd-shift-d");
    let emptied = snap(&mut vcx, handle);
    assert_eq!(emptied.focus, FocusTarget::OverflowField);
    assert_eq!(emptied.overflow_selection, 0..0);
    assert_eq!(emptied.overflow_preview, None);

    // 3. Close Overflow, select "Morning" in main editor, and stash via Cmd+Shift+X ->
    //    Overflow opens cleanly focused with clamped cursor and stashed preview.
    vcx.simulate_keystrokes("escape");
    let line0 = *snap(&mut vcx, handle)
        .visible_lines
        .first()
        .expect("line 0");
    click_at(
        &mut vcx,
        point(
            line0.origin.x + px(16.0),
            line0.origin.y + line0.size.height * 0.5,
        ),
        2,
        Modifiers::none(),
    );
    vcx.simulate_keystrokes("cmd-shift-x");
    let after_stash = snap(&mut vcx, handle);
    assert!(is_overflow_open(&after_stash));
    assert_eq!(after_stash.focus, FocusTarget::OverflowField);
    assert_eq!(after_stash.overflow_selection, 0..0);
    assert_eq!(after_stash.overflow_preview.as_deref(), Some("Morning"));
}

fn bounds_center(vcx: &mut VisualTestContext, selector: String) -> Point<Pixels> {
    let key: &'static str = Box::leak(selector.into_boxed_str());
    let b = vcx
        .debug_bounds(key)
        .unwrap_or_else(|| panic!("expected rendered debug bounds for {key:?}"));
    b.center()
}

/// Clicking `[ Apply ↩ ]` on BOTH an inactive card (first click!) and an active card mutates
/// document text cleanly in Vim OFF and Vim ON, updates open count, and supports `Cmd+Z` Undo.
#[gpui::test]
fn slice2_review_apply_button_click_active_and_inactive_cards_vim_off_and_on(
    cx: &mut TestAppContext,
) {
    for vim_mode in [false, true] {
        let prefs = Prefs {
            vim_mode,
            ..Prefs::default()
        };
        let (mut vcx, handle) = open_test_workspace_with_prefs(
            cx,
            "Morning sunlight keeps the quiet workbench warm.",
            prefs,
        );
        vcx.simulate_keystrokes("cmd-shift-c");
        advance_ms(&mut vcx, 260);
        assert!(is_review_open(&snap(&mut vcx, handle)));

        handle
            .update(&mut vcx, |ws, w, app_cx| {
                test_support::seed_reviews(
                    ws,
                    vec![
                        SeedReview {
                            quote: Some("keeps".into()),
                            replace: Some("holds".into()),
                            body: "Tighter verb.".into(),
                            author: Some("Reviewer".into()),
                        },
                        SeedReview {
                            quote: Some("quiet".into()),
                            replace: Some("steady".into()),
                            body: "Stronger adjective.".into(),
                            author: Some("Reviewer".into()),
                        },
                    ],
                    w,
                    app_cx,
                );
            })
            .expect("seed reviews");
        advance_ms(&mut vcx, 200);

        let ids = handle
            .update(&mut vcx, |ws, _, _| ws.review_ids())
            .expect("review ids");
        assert_eq!(ids.len(), 2);
        let (id1, id2) = (&ids[0], &ids[1]);
        // Last seeded card (`id2`) is active; `id1` is inactive.
        let before = snap(&mut vcx, handle);
        assert_eq!(before.active_review_id.as_deref(), Some(id2.as_str()));
        assert_eq!(before.review_open_count, 2);

        // 1. Click `[ Apply ↩ ]` directly on INACTIVE card `id1` — must apply on the FIRST click!
        let apply1 = bounds_center(&mut vcx, format!("review-apply-{id1}"));
        click_at(&mut vcx, apply1, 1, Modifiers::none());
        let after_first = snap(&mut vcx, handle);
        assert_eq!(
            after_first.markdown.trim(),
            "Morning sunlight holds the quiet workbench warm.",
            "first click on inactive Apply must mutate text (vim_mode={vim_mode})"
        );
        assert_eq!(after_first.review_open_count, 1);
        assert_eq!(after_first.focus, FocusTarget::ReviewPanel);

        // 2. Click `[ Apply ↩ ]` on ACTIVE card `id2` — must mutate text immediately too!
        let apply2 = bounds_center(&mut vcx, format!("review-apply-{id2}"));
        click_at(&mut vcx, apply2, 1, Modifiers::none());
        let after_second = snap(&mut vcx, handle);
        assert_eq!(
            after_second.markdown.trim(),
            "Morning sunlight holds the steady workbench warm.",
            "click on active Apply must mutate text (vim_mode={vim_mode})"
        );
        assert_eq!(after_second.review_open_count, 0);

        // 3. `Cmd+Z` while Review still has focus cleanly reverts both applied suggestions.
        vcx.simulate_keystrokes("cmd-z");
        assert_eq!(
            snap(&mut vcx, handle).markdown.trim(),
            "Morning sunlight holds the quiet workbench warm.",
            "first Cmd+Z must revert second apply (vim_mode={vim_mode})"
        );
        vcx.simulate_keystrokes("cmd-z");
        assert_eq!(
            snap(&mut vcx, handle).markdown.trim(),
            "Morning sunlight keeps the quiet workbench warm.",
            "second Cmd+Z must revert first apply (vim_mode={vim_mode})"
        );
    }
}

/// Clicking inside Review focuses `ReviewPanel`: `↓`/`↑` and `j`/`k` step cards in visual order,
/// plain `Return` (`↩`) applies the active suggestion, `e` resolves comments, and `Esc` closes
/// Review and returns focus to `Editor` (both Vim OFF and Vim ON).
#[gpui::test]
fn slice2_review_focused_keyboard_nav_return_apply_resolve_and_escape_vim_off_and_on(
    cx: &mut TestAppContext,
) {
    for vim_mode in [false, true] {
        let prefs = Prefs {
            vim_mode,
            ..Prefs::default()
        };
        let (mut vcx, handle) = open_test_workspace_with_prefs(
            cx,
            "Morning sunlight keeps the workbench steady.",
            prefs,
        );
        vcx.simulate_keystrokes("cmd-shift-c");
        advance_ms(&mut vcx, 260);

        // Seed in reverse document order so visual order (`Morning`, `workbench`, `steady`)
        // differs from insertion order.
        handle
            .update(&mut vcx, |ws, w, app_cx| {
                test_support::seed_reviews(
                    ws,
                    vec![
                        SeedReview {
                            quote: Some("steady".into()),
                            replace: Some("calm".into()),
                            body: "Calmer ending.".into(),
                            author: Some("Reviewer".into()),
                        },
                        SeedReview {
                            quote: Some("workbench".into()),
                            replace: None,
                            body: "Good concrete noun.".into(),
                            author: Some("Reviewer".into()),
                        },
                        SeedReview {
                            quote: Some("Morning".into()),
                            replace: Some("Early".into()),
                            body: "Tighter opening.".into(),
                            author: Some("Reviewer".into()),
                        },
                    ],
                    w,
                    app_cx,
                );
            })
            .expect("seed reviews");
        advance_ms(&mut vcx, 200);

        let ids = handle
            .update(&mut vcx, |ws, _, _| ws.review_ids())
            .expect("review ids");
        let (id_steady, id_bench, id_morning) = (&ids[0], &ids[1], &ids[2]);

        // Click first visual card (`id_morning`) to focus ReviewPanel.
        let card_pt = bounds_center(&mut vcx, format!("review-card-{id_morning}"));
        click_at(&mut vcx, card_pt, 1, Modifiers::none());
        let focused = snap(&mut vcx, handle);
        assert_eq!(focused.focus, FocusTarget::ReviewPanel);
        assert_eq!(
            focused.active_review_id.as_deref(),
            Some(id_morning.as_str())
        );

        // Navigate with ↓, j, ↑, k in exact visual order.
        vcx.simulate_keystrokes("down");
        assert_eq!(
            snap(&mut vcx, handle).active_review_id.as_deref(),
            Some(id_bench.as_str()),
            "down must step to middle card in visual order (vim_mode={vim_mode})"
        );
        vcx.simulate_keystrokes("j");
        assert_eq!(
            snap(&mut vcx, handle).active_review_id.as_deref(),
            Some(id_steady.as_str()),
            "j must step to last card in visual order (vim_mode={vim_mode})"
        );
        vcx.simulate_keystrokes("up");
        assert_eq!(
            snap(&mut vcx, handle).active_review_id.as_deref(),
            Some(id_bench.as_str()),
            "up must step back to middle card (vim_mode={vim_mode})"
        );
        vcx.simulate_keystrokes("k");
        assert_eq!(
            snap(&mut vcx, handle).active_review_id.as_deref(),
            Some(id_morning.as_str()),
            "k must step back to first card (vim_mode={vim_mode})"
        );

        // Press plain `Return` (`↩`) -> applies active suggestion (`Morning` -> `Early`)!
        vcx.simulate_keystrokes("enter");
        let after_enter1 = snap(&mut vcx, handle);
        assert_eq!(
            after_enter1.markdown.trim(),
            "Early sunlight keeps the workbench steady.",
            "plain Return in focused Review must apply suggestion (vim_mode={vim_mode})"
        );
        assert_eq!(after_enter1.review_open_count, 2);
        assert_eq!(
            after_enter1.active_review_id.as_deref(),
            Some(id_bench.as_str())
        );

        // Press plain `e` -> resolves comment (`workbench`) and advances to `steady`.
        vcx.simulate_keystrokes("e");
        let after_resolve = snap(&mut vcx, handle);
        assert_eq!(after_resolve.review_open_count, 1);
        assert_eq!(
            after_resolve.active_review_id.as_deref(),
            Some(id_steady.as_str())
        );

        // Press plain `Return` (`↩`) -> applies `steady` -> `calm`!
        vcx.simulate_keystrokes("enter");
        let after_enter2 = snap(&mut vcx, handle);
        assert_eq!(
            after_enter2.markdown.trim(),
            "Early sunlight keeps the workbench calm.",
            "second plain Return must apply next suggestion (vim_mode={vim_mode})"
        );
        assert_eq!(after_enter2.review_open_count, 0);

        // Press `Esc` -> closes Review drawer and returns focus cleanly to Editor.
        vcx.simulate_keystrokes("escape");
        let closed = snap(&mut vcx, handle);
        assert_eq!(closed.right_drawer, RightDrawer::None);
        assert_eq!(closed.focus, FocusTarget::Editor);
    }
}

/// Applying two length-changing suggestions sequentially in the same paragraph (even after
/// inserting a new line above shifts the block index) remaps anchors with zero drift.
#[gpui::test]
fn slice2_review_sequential_same_paragraph_length_change_and_block_shift_no_drift(
    cx: &mut TestAppContext,
) {
    let (mut vcx, handle) = open_test_workspace(cx, "Alpha very long phrase here and final word.");
    vcx.simulate_keystrokes("cmd-shift-c");
    advance_ms(&mut vcx, 260);

    handle
        .update(&mut vcx, |ws, w, app_cx| {
            test_support::seed_reviews(
                ws,
                vec![
                    SeedReview {
                        quote: Some("very long phrase".into()),
                        replace: Some("short".into()),
                        body: "Tighten phrase.".into(),
                        author: Some("Reviewer".into()),
                    },
                    SeedReview {
                        quote: Some("final".into()),
                        replace: Some("ultimate".into()),
                        body: "Stronger word.".into(),
                        author: Some("Reviewer".into()),
                    },
                ],
                w,
                app_cx,
            );
        })
        .expect("seed reviews");
    advance_ms(&mut vcx, 200);

    // Insert a heading + newline ABOVE the reviewed paragraph while Editor still has focus:
    // this shifts the reviewed paragraph from block 0 to block 1!
    vcx.simulate_keystrokes("cmd-up");
    vcx.simulate_input("Intro");
    vcx.simulate_keystrokes("enter");
    vcx.run_until_parked();

    let ids = handle
        .update(&mut vcx, |ws, _, _| ws.review_ids())
        .expect("review ids");
    let (id1, id2) = (&ids[0], &ids[1]);

    // Apply suggestion 1 (shrinks text by 11 bytes) via clicking Apply.
    let apply1 = bounds_center(&mut vcx, format!("review-apply-{id1}"));
    click_at(&mut vcx, apply1, 1, Modifiers::none());
    let after1 = snap(&mut vcx, handle);
    assert!(
        after1.markdown.contains("Alpha short here and final word."),
        "first suggestion must apply after block shift, got {:?}",
        after1.markdown
    );
    assert_eq!(after1.review_open_count, 1);

    // Apply suggestion 2 via plain Return (ReviewPanel is now focused and `id2` is active).
    vcx.simulate_keystrokes("enter");
    let after2 = snap(&mut vcx, handle);
    assert!(
        after2
            .markdown
            .contains("Alpha short here and ultimate word."),
        "second suggestion must apply cleanly with zero offset drift, got {:?}",
        after2.markdown
    );
    assert_eq!(after2.review_open_count, 0);
    assert_eq!(after2.status_message, None);
    let _ = id2;
}

/// Multi-run formatted quote replacement, empty-string deletion suggestion, heading & table
/// cell suggestions, Undo (`Cmd+Z`), and clear error status note when an anchor detaches.
#[gpui::test]
fn slice2_review_multi_run_deletion_table_and_detached_error_note(cx: &mut TestAppContext) {
    let doc = "# Draft Title\n\nThe **quick** brown fox very softly jumps.\n\n| Col A | Col B |\n| --- | --- |\n| bad | good |";
    let (mut vcx, handle) = open_test_workspace(cx, doc);
    vcx.simulate_keystrokes("cmd-shift-c");
    advance_ms(&mut vcx, 260);

    handle
        .update(&mut vcx, |ws, w, app_cx| {
            test_support::seed_reviews(
                ws,
                vec![
                    SeedReview {
                        quote: Some("Title".into()),
                        replace: Some("Heading".into()),
                        body: "Sharper heading.".into(),
                        author: Some("Reviewer".into()),
                    },
                    SeedReview {
                        quote: Some("quick brown".into()),
                        replace: Some("fast red".into()),
                        body: "Spanning bold + plain runs.".into(),
                        author: Some("Reviewer".into()),
                    },
                    SeedReview {
                        quote: Some("very ".into()),
                        replace: Some(String::new()),
                        body: "Cut filler adverb.".into(),
                        author: Some("Reviewer".into()),
                    },
                    SeedReview {
                        quote: Some("bad".into()),
                        replace: Some("fixed".into()),
                        body: "Fix table cell.".into(),
                        author: Some("Reviewer".into()),
                    },
                    SeedReview {
                        quote: Some("jumps".into()),
                        replace: Some("leaps".into()),
                        body: "Detached target.".into(),
                        author: Some("Reviewer".into()),
                    },
                ],
                w,
                app_cx,
            );
        })
        .expect("seed reviews");
    advance_ms(&mut vcx, 200);

    let ids = handle
        .update(&mut vcx, |ws, _, _| ws.review_ids())
        .expect("review ids");
    assert_eq!(ids.len(), 5);

    // Apply heading, multi-run formatted quote, empty deletion, and table cell suggestions.
    for id in &ids[..4] {
        let pt = bounds_center(&mut vcx, format!("review-apply-{id}"));
        click_at(&mut vcx, pt, 1, Modifiers::none());
    }
    let after_four = snap(&mut vcx, handle);
    assert!(
        after_four.markdown.contains("# Draft Heading"),
        "heading suggestion failed: {:?}",
        after_four.markdown
    );
    assert!(
        after_four
            .markdown
            .contains("The fast red fox softly jumps."),
        "multi-run + deletion suggestions failed: {:?}",
        after_four.markdown
    );
    assert!(
        after_four.markdown.contains("| fixed | good |"),
        "table cell suggestion failed: {:?}",
        after_four.markdown
    );
    assert_eq!(after_four.review_open_count, 1);

    // Undo reverts the table cell apply cleanly, then redo restores it.
    vcx.simulate_keystrokes("cmd-z");
    assert!(
        snap(&mut vcx, handle).markdown.contains("| bad | good |"),
        "Cmd+Z must revert applied table suggestion"
    );
    vcx.simulate_keystrokes("cmd-shift-z");
    assert!(
        snap(&mut vcx, handle).markdown.contains("| fixed | good |"),
        "Cmd+Shift+Z must redo applied table suggestion"
    );

    // Edit away "jumps" in the document so `ids[4]` detaches.
    let jumps_md = snap(&mut vcx, handle).markdown;
    let jumps_offset = editor::Editor::decode(&jumps_md)
        .text()
        .find("jumps")
        .expect("jumps in doc");
    let jumps_bounds = handle
        .update(&mut vcx, |ws, _, app_cx| {
            test_support::editor_text_bounds(ws, jumps_offset..jumps_offset + 5, app_cx)
        })
        .expect("window open")
        .expect("jumps bounds");
    click_at(
        &mut vcx,
        point(
            jumps_bounds.origin.x + jumps_bounds.size.width * 0.5,
            jumps_bounds.origin.y + jumps_bounds.size.height * 0.5,
        ),
        2,
        Modifiers::none(),
    );
    vcx.simulate_input("sprints");
    vcx.run_until_parked();

    // Clicking Apply on the detached card must NOT fail silently — must show a clear error note!
    let detached_apply = bounds_center(&mut vcx, format!("review-apply-{}", ids[4]));
    click_at(&mut vcx, detached_apply, 1, Modifiers::none());
    let after_detached = snap(&mut vcx, handle);
    assert!(
        after_detached.markdown.contains("softly sprints."),
        "detached apply must not corrupt edited text"
    );
    assert_eq!(after_detached.review_open_count, 1);
    assert!(
        after_detached
            .status_message
            .as_deref()
            .is_some_and(|m| m.contains("detached") || m.contains("no longer")),
        "detached apply must surface a clear error status note, got {:?}",
        after_detached.status_message
    );
}

/// Global `Ctrl+Shift+Return` (`review.apply`), clicking `[ Apply ↩ ]`, and pressing plain `Return`
/// in focused Review ALL mutate document text cleanly across Vim Normal, Insert, Visual, and Off.
#[gpui::test]
fn slice2_review_apply_works_across_all_vim_modes_normal_insert_visual_and_off(
    cx: &mut TestAppContext,
) {
    #[derive(Clone, Copy, Debug)]
    enum Mode {
        Off,
        Normal,
        Insert,
        Visual,
    }
    for mode in [Mode::Off, Mode::Normal, Mode::Insert, Mode::Visual] {
        let prefs = Prefs {
            vim_mode: !matches!(mode, Mode::Off),
            ..Prefs::default()
        };
        let (mut vcx, handle) = open_test_workspace_with_prefs(
            cx,
            "One alpha word, two beta word, three gamma word.",
            prefs,
        );
        vcx.simulate_keystrokes("cmd-shift-c");
        advance_ms(&mut vcx, 260);

        handle
            .update(&mut vcx, |ws, w, app_cx| {
                test_support::seed_reviews(
                    ws,
                    vec![
                        SeedReview {
                            quote: Some("alpha".into()),
                            replace: Some("ALPHA".into()),
                            body: "Caps 1.".into(),
                            author: Some("Reviewer".into()),
                        },
                        SeedReview {
                            quote: Some("beta".into()),
                            replace: Some("BETA".into()),
                            body: "Caps 2.".into(),
                            author: Some("Reviewer".into()),
                        },
                        SeedReview {
                            quote: Some("gamma".into()),
                            replace: Some("GAMMA".into()),
                            body: "Caps 3.".into(),
                            author: Some("Reviewer".into()),
                        },
                    ],
                    w,
                    app_cx,
                );
            })
            .expect("seed reviews");
        advance_ms(&mut vcx, 200);

        let enter_mode = |vcx: &mut VisualTestContext| match mode {
            Mode::Off | Mode::Normal => {}
            Mode::Insert => {
                // Ensure we start from Normal before pressing `i`, so re-entering Insert never types `'i'`.
                if snap(vcx, handle).chrome.vim_badge.as_deref() != Some("INSERT") {
                    vcx.simulate_keystrokes("i");
                }
            }
            Mode::Visual => {
                vcx.simulate_keystrokes("v");
                vcx.simulate_keystrokes("l");
                vcx.simulate_keystrokes("l");
            }
        };

        let ids = handle
            .update(&mut vcx, |ws, _, _| ws.review_ids())
            .expect("review ids");

        // 1. Global `Ctrl+Shift+Return` while Editor has focus in `mode` applies active (`gamma`).
        enter_mode(&mut vcx);
        vcx.simulate_keystrokes("ctrl-shift-enter");
        assert!(
            snap(&mut vcx, handle).markdown.contains("GAMMA"),
            "Ctrl+Shift+Return must apply in {mode:?}"
        );

        // 2. Clicking `[ Apply ↩ ]` while Editor was in `mode` applies `alpha`.
        // Re-focus editor into `mode` first.
        let line0 = *snap(&mut vcx, handle)
            .visible_lines
            .first()
            .expect("line 0");
        click_at(
            &mut vcx,
            point(
                line0.origin.x + px(8.0),
                line0.origin.y + line0.size.height * 0.5,
            ),
            1,
            Modifiers::none(),
        );
        enter_mode(&mut vcx);
        let apply_alpha = bounds_center(&mut vcx, format!("review-apply-{}", ids[0]));
        click_at(&mut vcx, apply_alpha, 1, Modifiers::none());
        assert!(
            snap(&mut vcx, handle).markdown.contains("ALPHA"),
            "clicking Apply must apply in {mode:?}"
        );

        // 3. Plain `Return` (`↩`) in focused Review applies remaining `beta`.
        let card_beta = bounds_center(&mut vcx, format!("review-card-{}", ids[1]));
        click_at(&mut vcx, card_beta, 1, Modifiers::none());
        vcx.simulate_keystrokes("enter");
        let done = snap(&mut vcx, handle);
        assert_eq!(
            done.markdown.trim(),
            "One ALPHA word, two BETA word, three GAMMA word.",
            "plain Return in focused Review must apply in {mode:?}"
        );
        assert_eq!(done.review_open_count, 0);
    }
}

/// Guard: Use Overflow Selection (`Cmd+Return`, rebound key, direct command, and Command Palette)
/// must NEVER insert/move items, mutate Overflow, or insert a stray newline when the Overflow
/// pane is closed (including with active selection, Vim modes, Read Mode, or Review open).
#[gpui::test]
fn slice2_overflow_use_blocked_when_overflow_pane_closed_across_modes_and_palette(
    cx: &mut TestAppContext,
) {
    let initial_md = "Morning sunlight hits the desk.";
    let overflow_seed = "Spare thought one.\n\nSpare thought two.";
    let (mut vcx, handle) = open_test_workspace(cx, initial_md);
    handle
        .update(&mut vcx, |ws, _, app_cx| {
            ws.set_overflow_for_test(overflow_seed.into(), app_cx);
            ws.select_range(7..7, app_cx);
        })
        .expect("seed overflow");
    vcx.run_until_parked();

    let overflow_text = |vcx: &mut VisualTestContext| {
        handle
            .update(vcx, |ws, _, app_cx| ws.overflow_text_for_test(app_cx))
            .expect("read overflow")
    };
    let rev_before = snap(&mut vcx, handle).doc_rev;
    assert!(!is_overflow_open(&snap(&mut vcx, handle)));

    // 1. Collapsed caret in Editor with Overflow closed: Cmd+Return does nothing & no newline.
    vcx.simulate_keystrokes("cmd-enter");
    let after_collapsed = snap(&mut vcx, handle);
    assert_eq!(after_collapsed.markdown, initial_md);
    assert_eq!(after_collapsed.doc_rev, rev_before);
    assert_eq!(after_collapsed.selection, 7..7);
    assert_eq!(after_collapsed.focus, FocusTarget::Editor);
    assert_eq!(overflow_text(&mut vcx), overflow_seed);

    // 2. Active selection in Editor with Overflow closed: Cmd+Return does nothing & keeps selection.
    handle
        .update(&mut vcx, |ws, _, app_cx| ws.select_range(0..7, app_cx))
        .expect("select Morning");
    vcx.run_until_parked();
    vcx.simulate_keystrokes("cmd-enter");
    let after_selected = snap(&mut vcx, handle);
    assert_eq!(after_selected.markdown, initial_md);
    assert_eq!(after_selected.doc_rev, rev_before);
    assert_eq!(after_selected.selection, 0..7);
    assert_eq!(overflow_text(&mut vcx), overflow_seed);

    // 3. Direct "use" command invocation with Overflow closed does nothing.
    handle
        .update(&mut vcx, |ws, w, app_cx| {
            ws.run_command_for_test("use", w, app_cx);
        })
        .expect("invoke use");
    vcx.run_until_parked();
    let after_cmd = snap(&mut vcx, handle);
    assert_eq!(after_cmd.markdown, initial_md);
    assert_eq!(after_cmd.doc_rev, rev_before);
    assert_eq!(overflow_text(&mut vcx), overflow_seed);

    // 4. Command Palette marks "Use Overflow Selection" disabled when Overflow is closed.
    vcx.simulate_keystrokes("cmd-p");
    vcx.simulate_input("Use Overflow");
    let pal_closed = snap(&mut vcx, handle);
    let use_row = pal_closed
        .palette_rows
        .iter()
        .find(|r| r.command == "use")
        .expect("Use Overflow Selection row in palette");
    assert!(
        !use_row.enabled,
        "Use Overflow Selection must be disabled in Palette when Overflow is closed"
    );
    vcx.simulate_keystrokes("enter");
    vcx.simulate_keystrokes("escape");
    assert_eq!(snap(&mut vcx, handle).markdown, initial_md);
    assert_eq!(snap(&mut vcx, handle).doc_rev, rev_before);
    assert_eq!(overflow_text(&mut vcx), overflow_seed);

    // 5. Vim modes (Normal, Visual, Insert) with Overflow closed: Cmd+Return does nothing & no newline.
    handle
        .update(&mut vcx, |ws, w, app_cx| {
            ws.run_command_for_test("vim.toggle", w, app_cx);
        })
        .expect("enable vim");
    vcx.run_until_parked();
    vcx.simulate_keystrokes("cmd-enter"); // Normal
    assert_eq!(snap(&mut vcx, handle).markdown, initial_md);
    assert_eq!(snap(&mut vcx, handle).doc_rev, rev_before);
    vcx.simulate_keystrokes("v");
    vcx.simulate_keystrokes("l");
    vcx.simulate_keystrokes("cmd-enter"); // Visual
    assert_eq!(snap(&mut vcx, handle).markdown, initial_md);
    assert_eq!(snap(&mut vcx, handle).doc_rev, rev_before);
    vcx.simulate_keystrokes("escape");
    vcx.simulate_keystrokes("i");
    vcx.simulate_keystrokes("cmd-enter"); // Insert
    assert_eq!(snap(&mut vcx, handle).markdown, initial_md);
    assert_eq!(snap(&mut vcx, handle).doc_rev, rev_before);
    assert_eq!(overflow_text(&mut vcx), overflow_seed);
    handle
        .update(&mut vcx, |ws, w, app_cx| {
            ws.run_command_for_test("vim.toggle", w, app_cx);
        })
        .expect("disable vim");
    vcx.run_until_parked();

    // 6. Read Mode hides Overflow even if right_drawer was Overflow: Cmd+Return & "use" must do nothing.
    vcx.simulate_keystrokes("cmd-shift-d");
    assert!(is_overflow_open(&snap(&mut vcx, handle)));
    vcx.simulate_keystrokes("cmd-shift-r");
    vcx.simulate_keystrokes("cmd-enter");
    handle
        .update(&mut vcx, |ws, w, app_cx| {
            ws.run_command_for_test("use", w, app_cx);
        })
        .expect("use in read mode");
    vcx.run_until_parked();
    assert_eq!(snap(&mut vcx, handle).markdown, initial_md);
    assert_eq!(snap(&mut vcx, handle).doc_rev, rev_before);
    assert_eq!(overflow_text(&mut vcx), overflow_seed);
    vcx.simulate_keystrokes("cmd-shift-r");

    // 7. Switching right drawer to Review closes Overflow: Cmd+Return in Editor must do nothing.
    vcx.simulate_keystrokes("cmd-shift-c");
    assert!(!is_overflow_open(&snap(&mut vcx, handle)));
    vcx.simulate_keystrokes("cmd-enter");
    assert_eq!(snap(&mut vcx, handle).markdown, initial_md);
    assert_eq!(snap(&mut vcx, handle).doc_rev, rev_before);
    assert_eq!(overflow_text(&mut vcx), overflow_seed);

    // 8. Re-opening Overflow and clicking back into Editor re-enables default Cmd+Return.
    vcx.simulate_keystrokes("cmd-shift-d");
    assert!(is_overflow_open(&snap(&mut vcx, handle)));
    let line0 = *snap(&mut vcx, handle)
        .visible_lines
        .first()
        .expect("line 0");
    click_at(
        &mut vcx,
        point(
            line0.origin.x + px(8.0),
            line0.origin.y + line0.size.height * 0.5,
        ),
        1,
        Modifiers::none(),
    );
    assert_eq!(snap(&mut vcx, handle).focus, FocusTarget::Editor);
    vcx.simulate_keystrokes("cmd-enter");
    let after_open_use = snap(&mut vcx, handle);
    assert!(
        after_open_use.markdown.contains("Spare thought one."),
        "default Cmd+Return from Editor must work when Overflow pane IS open, got {:?}",
        after_open_use.markdown
    );
    assert_eq!(overflow_text(&mut vcx).trim(), "Spare thought two.");
}

/// When Overflow IS open, Use Overflow Selection works via Overflow focus (`Cmd+Return`),
/// Editor focus (`Cmd+Return`), Command Palette, and rebound shortcuts; closing Overflow
/// immediately disables it again.
#[gpui::test]
fn slice2_overflow_use_works_when_open_and_respects_rebind_guard(cx: &mut TestAppContext) {
    let mut prefs = Prefs::default();
    prefs.keybindings.set("use", &["F8"]).unwrap();
    let (mut vcx, handle) = open_test_workspace_with_prefs(cx, "Opening line.", prefs);
    let overflow_seed = "First spare.\n\nSecond spare.\n\nThird spare.";
    handle
        .update(&mut vcx, |ws, _, app_cx| {
            ws.set_overflow_for_test(overflow_seed.into(), app_cx);
            ws.select_range("Opening line.".len().."Opening line.".len(), app_cx);
        })
        .expect("seed overflow");
    vcx.run_until_parked();

    let rev0 = snap(&mut vcx, handle).doc_rev;
    // Closed: rebound F8 in editor must do nothing.
    vcx.simulate_keystrokes("f8");
    assert_eq!(snap(&mut vcx, handle).markdown, "Opening line.");
    assert_eq!(snap(&mut vcx, handle).doc_rev, rev0);

    // Open Overflow -> Palette enables "Use Overflow Selection" and running it inserts "First spare.".
    vcx.simulate_keystrokes("cmd-shift-d");
    assert!(is_overflow_open(&snap(&mut vcx, handle)));
    vcx.simulate_keystrokes("cmd-p");
    vcx.simulate_input("Use Overflow");
    let pal_open = snap(&mut vcx, handle);
    let use_row = pal_open
        .palette_rows
        .iter()
        .find(|r| r.command == "use")
        .expect("Use Overflow Selection row when open");
    assert!(
        use_row.enabled,
        "Use Overflow Selection must be enabled when Overflow pane is open"
    );
    vcx.simulate_keystrokes("enter");
    let after_palette = snap(&mut vcx, handle);
    assert_eq!(after_palette.focus, FocusTarget::Editor);
    assert!(
        after_palette.markdown.contains("Opening line.First spare."),
        "Palette Use Overflow Selection must insert first paragraph, got {:?}",
        after_palette.markdown
    );

    // Focus is now in Editor while Overflow is STILL open: Palette still enables it and F8 works.
    assert!(is_overflow_open(&after_palette));
    vcx.simulate_keystrokes("cmd-p");
    vcx.simulate_input("Use Overflow");
    let pal_from_editor = snap(&mut vcx, handle);
    assert!(
        pal_from_editor
            .palette_rows
            .iter()
            .find(|r| r.command == "use")
            .is_some_and(|r| r.enabled),
        "Use Overflow Selection must stay enabled in Palette while Overflow is open even with editor focus"
    );
    vcx.simulate_keystrokes("escape");

    vcx.simulate_keystrokes("f8");
    let after_editor_use = snap(&mut vcx, handle);
    assert!(
        after_editor_use.markdown.contains("Second spare."),
        "rebound Use Overflow Selection from Editor must work while Overflow is open, got {:?}",
        after_editor_use.markdown
    );

    // Close Overflow -> F8 in Editor is immediately blocked again.
    vcx.simulate_keystrokes("escape");
    assert!(!is_overflow_open(&snap(&mut vcx, handle)));
    let md_before_close_use = snap(&mut vcx, handle).markdown;
    let rev_before_close_use = snap(&mut vcx, handle).doc_rev;
    vcx.simulate_keystrokes("f8");
    assert_eq!(snap(&mut vcx, handle).markdown, md_before_close_use);
    assert_eq!(snap(&mut vcx, handle).doc_rev, rev_before_close_use);
    let remaining = handle
        .update(&mut vcx, |ws, _, app_cx| ws.overflow_text_for_test(app_cx))
        .expect("read overflow");
    assert_eq!(remaining.trim(), "Third spare.");
}

#[gpui::test]
fn slice2_review_clear_removes_every_note_and_keeps_the_text(cx: &mut TestAppContext) {
    let (mut vcx, handle) = open_test_workspace(cx, "Alpha one.\n\nBeta two.\n\nGamma three.");
    let note = |quote: &str, replace: Option<&str>| SeedReview {
        body: "Check this".into(),
        author: None,
        quote: Some(quote.into()),
        replace: replace.map(Into::into),
    };
    handle
        .update(&mut vcx, |ws, w, cx| {
            let items = vec![
                note("Alpha", None),
                note("Beta", Some("Delta")),
                note("Gamma", None),
            ];
            test_support::seed_reviews(ws, items, w, cx);
        })
        .expect("workspace open");
    vcx.run_until_parked();
    let before = snap(&mut vcx, handle);
    assert_eq!(before.review_open_count, 3);

    handle
        .update(&mut vcx, |ws, _, cx| {
            test_support::press_review_clear(ws, cx)
        })
        .expect("workspace open");
    vcx.run_until_parked();

    let after = snap(&mut vcx, handle);
    let left = handle
        .update(&mut vcx, |ws, _, _| ws.review_ids())
        .expect("workspace open");
    assert!(left.is_empty(), "notes left: {left:?}");
    assert_eq!(after.review_open_count, 0);
    assert_eq!(after.active_review_id, None);
    assert_eq!(after.markdown, before.markdown);
}
