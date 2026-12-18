//! Headless GPUI E2E tests for the bottom Lab card:
//! - Vim Normal mode key routing priority (Cmd+Return, Shift+Cmd+Return, n, p, g, r, f, k, d, Esc)
//! - Unified n/p navigation across Trim, Typos, and Marks (including directly from Proposal)
//! - Cursor/selection following on stepped items
//! - Mark reason display on hover, caret/Vim cursor, and stepping
//! - Individual mark dismissal (`d`) and click-to-toggle / click-to-inspect in the editor

use std::time::Duration;

use gpui::{
    Modifiers, MouseButton, MouseDownEvent, MouseMoveEvent, MouseUpEvent, Pixels, Point,
    TestAppContext, VisualTestContext, point, px, size,
};
use thoughtbox::app::test_support;
use thoughtbox::app::{self, Launch};
use thoughtbox::lab::{
    CardActionKind, CutDecision, LabCardPhase, LabKind, LabPhase, TrimLevel, WalkCommand, walk_hint,
};
use thoughtbox::prefs::Prefs;
use thoughtbox::{UiSnapshot, Workspace};

fn open_workspace(
    cx: &mut TestAppContext,
    markdown: &str,
    vim_mode: bool,
) -> (VisualTestContext, gpui::WindowHandle<Workspace>) {
    cx.update(app::init);
    let prefs = Prefs {
        vim_mode,
        ..Prefs::default()
    };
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

fn snap(vcx: &mut VisualTestContext, handle: gpui::WindowHandle<Workspace>) -> UiSnapshot {
    handle
        .update(vcx, |view, window, app_cx| view.snapshot(window, app_cx))
        .expect("workspace window should remain open")
}

fn draw_frames(vcx: &mut VisualTestContext, n: usize) {
    for _ in 0..n {
        vcx.cx
            .background_executor
            .advance_clock(Duration::from_millis(16));
        vcx.run_until_parked();
    }
}

fn move_mouse(vcx: &mut VisualTestContext, pos: Point<Pixels>) {
    vcx.simulate_event(MouseMoveEvent {
        position: pos,
        pressed_button: None,
        modifiers: Modifiers::none(),
    });
    vcx.run_until_parked();
}

fn click_at(vcx: &mut VisualTestContext, pos: Point<Pixels>) {
    vcx.simulate_event(MouseDownEvent {
        position: pos,
        modifiers: Modifiers::none(),
        button: MouseButton::Left,
        click_count: 1,
        first_mouse: false,
    });
    vcx.simulate_event(MouseUpEvent {
        position: pos,
        modifiers: Modifiers::none(),
        button: MouseButton::Left,
        click_count: 1,
    });
    vcx.run_until_parked();
}

fn start_offline(
    vcx: &mut VisualTestContext,
    handle: gpui::WindowHandle<Workspace>,
    kind: LabKind,
) {
    handle
        .update(vcx, |ws, w, cx| {
            test_support::start_lab(ws, kind, w, cx);
            test_support::deliver_offline_lab(ws, cx);
        })
        .unwrap();
    draw_frames(vcx, 4);
}

#[gpui::test]
fn vim_normal_mode_lab_proposal_and_walking_keybindings(cx: &mut TestAppContext) {
    let text = "This is really basically just a draft. In order to test carefully, I kind of wrote teh sentence with a wierd typo and extra filler words.";
    let (mut vcx, handle) = open_workspace(cx, text, true);

    assert_eq!(
        snap(&mut vcx, handle).chrome.vim_badge.as_deref(),
        Some("NORMAL"),
        "precondition: workspace must start in Vim Normal mode"
    );

    // 1. Trim Proposal + Walking under Vim Normal mode: Shift+Cmd+Return, n, p, r, Esc, Cmd+Return.
    start_offline(&mut vcx, handle, LabKind::Trim(TrimLevel::Half));
    assert!(matches!(snap(&mut vcx, handle).lab, LabPhase::Proposal(_)));

    // Shift+Cmd+Return starts walking instead of being swallowed by Vim.
    vcx.simulate_keystrokes("cmd-shift-enter");
    draw_frames(&mut vcx, 4);
    let (first_range, total_trim) = match &snap(&mut vcx, handle).lab {
        LabPhase::Walking { proposal, step } => {
            assert_eq!(*step, 0);
            (
                proposal.items[0].suggestion.range.clone(),
                proposal.items.len(),
            )
        }
        other => panic!("Shift+Cmd+Return in Vim Normal must enter Walking, got {other:?}"),
    };
    assert!(total_trim >= 2, "expected >= 2 trim cuts, got {total_trim}");
    assert_eq!(
        snap(&mut vcx, handle).selection,
        first_range,
        "starting walk must select the first cut"
    );

    // `n` advances to item 1, `p` returns to item 0 (Vim does not paste or search).
    vcx.simulate_keystrokes("n");
    draw_frames(&mut vcx, 2);
    assert_eq!(snap(&mut vcx, handle).lab.step(), Some((2, total_trim)));
    vcx.simulate_keystrokes("p");
    draw_frames(&mut vcx, 2);
    assert_eq!(snap(&mut vcx, handle).lab.step(), Some((1, total_trim)));

    // `r` revives item 0 and advances, `Esc` summarizes back to Proposal.
    vcx.simulate_keystrokes("r");
    draw_frames(&mut vcx, 2);
    vcx.simulate_keystrokes("escape");
    draw_frames(&mut vcx, 2);
    match &snap(&mut vcx, handle).lab {
        LabPhase::Proposal(p) => {
            assert_eq!(p.items[0].decision, CutDecision::Revived);
        }
        other => panic!("Esc from Walking must return to Proposal, got {other:?}"),
    }

    // `Cmd+Return` applies Ghost all even in Vim Normal mode.
    vcx.simulate_keystrokes("cmd-enter");
    draw_frames(&mut vcx, 2);
    let after_apply = snap(&mut vcx, handle);
    assert!(
        !after_apply.lab.is_open(),
        "Cmd+Return in Vim Normal must apply Ghost all and close Lab"
    );
    assert!(
        after_apply.markdown.contains("~~")
            || after_apply
                .status_message
                .as_deref()
                .is_some_and(|m| m.starts_with("Ghosted")),
        "Ghost all must ghost proposed cuts"
    );

    // 2. Marks pass (Filler) under Vim Normal mode: `n` directly from Proposal, `p`, `d`, `Esc`.
    let (mut vcx, handle) = open_workspace(
        cx,
        "This draft is really basically just full of kind of soft hedges.",
        true,
    );
    start_offline(&mut vcx, handle, LabKind::Filler);
    let initial_marks = match &snap(&mut vcx, handle).lab {
        LabPhase::Proposal(p) => p.items.len(),
        other => panic!("expected Filler Proposal, got {other:?}"),
    };
    assert!(
        initial_marks >= 3,
        "expected >= 3 filler marks, got {initial_marks}"
    );

    // `p` right from Proposal jumps straight into Walking on the LAST mark.
    vcx.simulate_keystrokes("p");
    draw_frames(&mut vcx, 3);
    assert_eq!(
        snap(&mut vcx, handle).lab.step(),
        Some((initial_marks, initial_marks)),
        "`p` from Proposal must start walking on the last mark"
    );

    // `n` wraps back to 1 of N.
    vcx.simulate_keystrokes("n");
    draw_frames(&mut vcx, 3);
    assert_eq!(snap(&mut vcx, handle).lab.step(), Some((1, initial_marks)));

    // `d` dismisses the current mark (NOT Vim delete!) without altering document text.
    let doc_before_d = snap(&mut vcx, handle).markdown;
    vcx.simulate_keystrokes("d");
    draw_frames(&mut vcx, 3);
    let after_d = snap(&mut vcx, handle);
    assert_eq!(
        after_d.markdown, doc_before_d,
        "`d` in Marks walking must dismiss the mark, never mutate text via Vim"
    );
    assert_eq!(
        after_d.lab.step(),
        Some((1, initial_marks - 1)),
        "`d` must remove one mark and stay on the next remaining mark"
    );

    // Double `Esc` closes the card cleanly and restores Vim Normal mode.
    vcx.simulate_keystrokes("escape");
    draw_frames(&mut vcx, 2);
    assert!(matches!(snap(&mut vcx, handle).lab, LabPhase::Proposal(_)));
    vcx.simulate_keystrokes("escape");
    draw_frames(&mut vcx, 2);
    let closed = snap(&mut vcx, handle);
    assert!(
        !closed.lab.is_open(),
        "second Esc in Vim Normal must close Lab"
    );
    assert_eq!(
        closed.chrome.vim_badge.as_deref(),
        Some("NORMAL"),
        "closing Lab must return Vim to Normal mode"
    );
}

#[gpui::test]
fn marks_pass_navigation_selection_reasons_and_click_to_inspect(cx: &mut TestAppContext) {
    // Tone pass carries concrete non-tautological reasons per mark.
    let text = "This essay must utilize synergy and awesome stuff today.";
    let (mut vcx, handle) = open_workspace(cx, text, true);
    start_offline(&mut vcx, handle, LabKind::Tone);

    let items: Vec<_> = match &snap(&mut vcx, handle).lab {
        LabPhase::Proposal(p) => p.items.clone(),
        other => panic!("expected Tone Proposal, got {other:?}"),
    };
    assert!(
        items.len() >= 3,
        "expected >= 3 tone marks, got {}",
        items.len()
    );
    let r0 = items[0].suggestion.range.clone();
    let r1 = items[1].suggestion.range.clone();
    let reason0 = items[0].suggestion.reason.clone();
    let reason1 = items[1].suggestion.reason.clone();
    assert!(!reason0.is_empty() && !reason1.is_empty());

    // Trigger (a): Proposal mouse hover over mark 1 shows floating reason tooltip.
    let mark1_bounds = handle
        .update(&mut vcx, |ws, _, cx| {
            test_support::lab_mark_bounds(ws, 1, cx)
        })
        .unwrap()
        .expect("mark 1 must be laid out");
    let mark1_center = point(
        mark1_bounds.origin.x + mark1_bounds.size.width * 0.5,
        mark1_bounds.origin.y + mark1_bounds.size.height * 0.5,
    );
    move_mouse(&mut vcx, mark1_center);
    draw_frames(&mut vcx, 2);
    assert_eq!(
        snap(&mut vcx, handle).lab_tooltip.as_deref(),
        Some(reason1.as_str()),
        "hovering a marked range in Proposal must show its reason tooltip"
    );

    // Moving mouse off marks clears the hover tooltip.
    move_mouse(&mut vcx, point(px(12.0), px(120.0)));
    draw_frames(&mut vcx, 2);
    assert_eq!(
        snap(&mut vcx, handle).lab_tooltip,
        None,
        "moving mouse away from marks must hide the hover tooltip"
    );

    // Trigger (b): Caret / Vim cursor inside mark 0 updates ONLY the bottom Lab card (NEVER floating tooltip).
    vcx.simulate_keystrokes("0 w w w");
    draw_frames(&mut vcx, 2);
    let caret_snap = snap(&mut vcx, handle);
    assert!(
        r0.contains(&caret_snap.caret),
        "precondition: Vim cursor ({}) should be inside mark 0 ({r0:?})",
        caret_snap.caret
    );
    assert_eq!(
        caret_snap.lab_tooltip, None,
        "caret focus must never trigger floating Lab tooltip"
    );
    assert_eq!(
        caret_snap.lab_card_hint.as_deref(),
        Some(reason0.as_str()),
        "caret inside mark must display reason on the bottom Lab card"
    );

    // Trigger (c): Stepping with `n` / `p` selects each item and updates bottom card ONLY (never floating tooltip).
    vcx.simulate_keystrokes("n");
    draw_frames(&mut vcx, 4);
    let step0 = snap(&mut vcx, handle);
    assert_eq!(step0.selection, r0, "step 1 must select mark 0");
    assert_eq!(step0.lab_card_hint.as_deref(), Some(reason0.as_str()));
    assert_eq!(
        step0.lab_tooltip, None,
        "Walking must not show a floating tooltip"
    );

    // Even hovering a mark during Walking must NOT open the floating tooltip.
    move_mouse(&mut vcx, mark1_center);
    draw_frames(&mut vcx, 2);
    assert_eq!(
        snap(&mut vcx, handle).lab_tooltip,
        None,
        "mouse hover during Walking must not show a floating tooltip"
    );
    move_mouse(&mut vcx, point(px(12.0), px(120.0)));

    vcx.simulate_keystrokes("n");
    draw_frames(&mut vcx, 4);
    let step1 = snap(&mut vcx, handle);
    assert_eq!(step1.selection, r1, "step 2 must select mark 1");
    assert_eq!(step1.lab_card_hint.as_deref(), Some(reason1.as_str()));
    assert_eq!(step1.lab_tooltip, None);

    vcx.simulate_keystrokes("p");
    draw_frames(&mut vcx, 4);
    let back0 = snap(&mut vcx, handle);
    assert_eq!(
        back0.selection, r0,
        "`p` must move selection back to mark 0"
    );
    assert_eq!(back0.lab_card_hint.as_deref(), Some(reason0.as_str()));
    assert_eq!(back0.lab_tooltip, None);

    // Return to Proposal and click directly on mark 0 in the editor -> pins mark 0's reason
    // tooltip without dismissing any marks.
    vcx.simulate_keystrokes("escape");
    draw_frames(&mut vcx, 2);
    let mark0_bounds = handle
        .update(&mut vcx, |ws, _, cx| {
            test_support::lab_mark_bounds(ws, 0, cx)
        })
        .unwrap()
        .expect("mark 0 must be laid out");
    let mark0_center = point(
        mark0_bounds.origin.x + mark0_bounds.size.width * 0.5,
        mark0_bounds.origin.y + mark0_bounds.size.height * 0.5,
    );
    click_at(&mut vcx, mark0_center);
    move_mouse(&mut vcx, point(px(12.0), px(120.0)));
    draw_frames(&mut vcx, 2);
    let after_click = snap(&mut vcx, handle);
    match &after_click.lab {
        LabPhase::Proposal(p) => {
            assert_eq!(
                p.items.len(),
                items.len(),
                "clicking a mark in the editor must not dismiss it"
            );
            assert_eq!(p.items[0].suggestion.range, r0);
        }
        other => panic!("expected Proposal with all marks kept, got {other:?}"),
    }
    assert_eq!(
        after_click.lab_tooltip.as_deref(),
        Some(reason0.as_str()),
        "clicking a mark in Proposal must pin its reason tooltip even after moving mouse away"
    );

    // Filler: no floating tooltip on Proposal hover; pass-aware hint on walk card.
    let (mut vcx, handle) = open_workspace(
        cx,
        "This essay is really basically just filled with kind of filler words.",
        false,
    );
    start_offline(&mut vcx, handle, LabKind::Filler);
    let filler0_bounds = handle
        .update(&mut vcx, |ws, _, cx| {
            test_support::lab_mark_bounds(ws, 0, cx)
        })
        .unwrap()
        .expect("filler 0 must be laid out");
    move_mouse(
        &mut vcx,
        point(
            filler0_bounds.origin.x + filler0_bounds.size.width * 0.5,
            filler0_bounds.origin.y + filler0_bounds.size.height * 0.5,
        ),
    );
    draw_frames(&mut vcx, 2);
    assert_eq!(
        snap(&mut vcx, handle).lab_tooltip,
        None,
        "Filler must not show a floating tooltip on hover"
    );
    vcx.simulate_keystrokes("cmd-shift-enter");
    draw_frames(&mut vcx, 3);
    let filler_walk = snap(&mut vcx, handle);
    assert_eq!(filler_walk.lab_tooltip, None);
    assert_eq!(
        filler_walk.lab_card_hint.as_deref(),
        Some(walk_hint(LabKind::Filler))
    );

    // Long: deterministic word & clause metrics on Proposal hover and on Walking card.
    let long_doc = "We kept adding clause after clause, piling on extra qualifying words, and stretching every thought, until the reader finally lost the thread before the end of the sentence.";
    let (mut vcx, handle) = open_workspace(cx, long_doc, false);
    start_offline(&mut vcx, handle, LabKind::Long);
    let long0_bounds = handle
        .update(&mut vcx, |ws, _, cx| {
            test_support::lab_mark_bounds(ws, 0, cx)
        })
        .unwrap()
        .expect("long 0 must be laid out");
    move_mouse(
        &mut vcx,
        point(
            long0_bounds.origin.x + long0_bounds.size.width * 0.5,
            long0_bounds.origin.y + long0_bounds.size.height * 0.5,
        ),
    );
    draw_frames(&mut vcx, 2);
    assert_eq!(
        snap(&mut vcx, handle).lab_tooltip.as_deref(),
        Some("28 words \u{b7} 4 clauses"),
        "Long Proposal hover must show deterministic word & clause metrics"
    );
    vcx.simulate_keystrokes("cmd-shift-enter");
    draw_frames(&mut vcx, 3);
    let long_walk = snap(&mut vcx, handle);
    assert_eq!(long_walk.lab_tooltip, None);
    assert_eq!(
        long_walk.lab_card_hint.as_deref(),
        Some("28 words \u{b7} 4 clauses")
    );

    // Trim: no floating tooltip on hover, factual word delta on walk card, click toggles revive.
    let (mut vcx, handle) = open_workspace(
        cx,
        "This is really basically just a long draft sentence. In order to keep things simple, I kind of cut the extra words out of the paragraph.",
        false,
    );
    start_offline(&mut vcx, handle, LabKind::Trim(TrimLevel::Half));
    let cut0_bounds = handle
        .update(&mut vcx, |ws, _, cx| {
            test_support::lab_mark_bounds(ws, 0, cx)
        })
        .unwrap()
        .expect("cut 0 must be laid out");
    let cut0_center = point(
        cut0_bounds.origin.x + cut0_bounds.size.width * 0.5,
        cut0_bounds.origin.y + cut0_bounds.size.height * 0.5,
    );
    move_mouse(&mut vcx, cut0_center);
    draw_frames(&mut vcx, 2);
    assert_eq!(
        snap(&mut vcx, handle).lab_tooltip,
        None,
        "Trim must never show a floating tooltip on hover"
    );
    vcx.simulate_keystrokes("cmd-shift-enter");
    draw_frames(&mut vcx, 3);
    let trim_walk = snap(&mut vcx, handle);
    assert_eq!(trim_walk.lab_tooltip, None);
    assert!(
        trim_walk
            .lab_card_hint
            .as_deref()
            .is_some_and(|h| h.starts_with("Proposed cut \u{b7} \u{2212}")),
        "Trim walk card must show factual word delta, got {:?}",
        trim_walk.lab_card_hint
    );
    vcx.simulate_keystrokes("escape");
    draw_frames(&mut vcx, 2);
    click_at(&mut vcx, cut0_center);
    draw_frames(&mut vcx, 2);
    match &snap(&mut vcx, handle).lab {
        LabPhase::Proposal(p) => assert_eq!(
            p.items[0].decision,
            CutDecision::Revived,
            "clicking a faded Trim cut must revive it"
        ),
        other => panic!("expected Trim Proposal, got {other:?}"),
    }
    click_at(&mut vcx, cut0_center);
    draw_frames(&mut vcx, 2);
    match &snap(&mut vcx, handle).lab {
        LabPhase::Proposal(p) => assert_eq!(
            p.items[0].decision,
            CutDecision::Proposed,
            "clicking a revived Trim cut again must mark it to cut again"
        ),
        other => panic!("expected Trim Proposal, got {other:?}"),
    }

    // Typos: Proposal hover shows `<before> → <after>` directly (never "Misspelled.");
    // Walking shows it on the bottom card only (no floating tooltip); click pins it instead of dismissing.
    let (mut vcx, handle) = open_workspace(cx, "I wrote teh wierd sentence today.", false);
    start_offline(&mut vcx, handle, LabKind::Typos);
    let typo_count = match &snap(&mut vcx, handle).lab {
        LabPhase::Proposal(p) => p.items.len(),
        other => panic!("expected Typos Proposal, got {other:?}"),
    };
    assert!(typo_count >= 2, "expected >= 2 typos, got {typo_count}");
    let typo0_bounds = handle
        .update(&mut vcx, |ws, _, cx| {
            test_support::lab_mark_bounds(ws, 0, cx)
        })
        .unwrap()
        .expect("typo 0 must be laid out");
    let typo0_center = point(
        typo0_bounds.origin.x + typo0_bounds.size.width * 0.5,
        typo0_bounds.origin.y + typo0_bounds.size.height * 0.5,
    );
    move_mouse(&mut vcx, typo0_center);
    draw_frames(&mut vcx, 2);
    assert_eq!(
        snap(&mut vcx, handle).lab_tooltip.as_deref(),
        Some("teh \u{2192} the"),
        "Proposal hover tooltip on an obvious typo must show `before → after`"
    );

    vcx.simulate_keystrokes("cmd-shift-enter");
    draw_frames(&mut vcx, 3);
    let typo_walk = snap(&mut vcx, handle);
    assert_eq!(
        typo_walk.lab_tooltip, None,
        "Walking a Typo must not show a floating tooltip"
    );
    assert_eq!(
        typo_walk.lab_card_hint.as_deref(),
        Some("teh \u{2192} the"),
        "bottom Lab card shows `before → after` without tautological reason"
    );
    vcx.simulate_keystrokes("escape");
    draw_frames(&mut vcx, 2);
    click_at(&mut vcx, typo0_center);
    move_mouse(&mut vcx, point(px(12.0), px(120.0)));
    draw_frames(&mut vcx, 2);
    let after_typo_click = snap(&mut vcx, handle);
    match &after_typo_click.lab {
        LabPhase::Proposal(p) => assert_eq!(
            p.items.len(),
            typo_count,
            "clicking a Typo mark must inspect it without removing that suggestion"
        ),
        other => panic!("expected Typos Proposal, got {other:?}"),
    }
    assert_eq!(
        after_typo_click.lab_tooltip.as_deref(),
        Some("teh \u{2192} the"),
        "clicking a Typo mark in Proposal must pin its tooltip even after moving mouse away"
    );
}

fn open_workspace_with_prefs(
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

#[gpui::test]
fn running_card_shows_analyzing_model_elapsed_timer_and_stops_cleanly(cx: &mut TestAppContext) {
    let long_doc = "We kept adding clause after clause, piling on extra qualifying words, and stretching every thought, until the reader finally lost the thread before the end of the sentence.";
    let prefs = Prefs {
        ai_model: "qwen3.5:27b".into(),
        ..Prefs::default()
    };
    let (mut vcx, handle) = open_workspace_with_prefs(cx, long_doc, prefs);

    handle
        .update(&mut vcx, |ws, w, cx| {
            test_support::start_lab(ws, LabKind::Long, w, cx);
        })
        .unwrap();
    vcx.run_until_parked();

    // Immediately after start (0s): Analyzing + model, NO elapsed timer yet, NO premature hint, only Stop [Esc].
    let (card0, has_timer0) = handle
        .update(&mut vcx, |ws, _, cx| {
            (ws.lab_card_snapshot(cx), ws.has_lab_reading_timer())
        })
        .unwrap();
    let card0 = card0.expect("running card must open");
    assert_eq!(card0.phase, LabCardPhase::Reading);
    assert_eq!(card0.name, "Long sentences");
    assert_eq!(card0.state_text, "Analyzing with qwen3.5:27b");
    assert!(!card0.state_text.contains("Reading"));
    assert_eq!(card0.elapsed_label, None);
    assert!(card0.hint_text.is_empty());
    assert_eq!(card0.actions, vec!["Stop"]);
    assert!(has_timer0, "1s tick timer must be armed while Reading");

    // After 1s: still hides elapsed seconds (< 2s threshold).
    vcx.cx
        .background_executor
        .advance_clock(Duration::from_secs(1));
    vcx.run_until_parked();
    let card1 = handle
        .update(&mut vcx, |ws, _, cx| ws.lab_card_snapshot(cx).unwrap())
        .unwrap();
    assert_eq!(card1.elapsed_label, None);

    // After 2s: shows `2s`; after 4s: shows `4s`.
    vcx.cx
        .background_executor
        .advance_clock(Duration::from_secs(1));
    vcx.run_until_parked();
    let card2 = handle
        .update(&mut vcx, |ws, _, cx| ws.lab_card_snapshot(cx).unwrap())
        .unwrap();
    assert_eq!(card2.elapsed_label.as_deref(), Some("2s"));

    vcx.cx
        .background_executor
        .advance_clock(Duration::from_secs(2));
    vcx.run_until_parked();
    let card4 = handle
        .update(&mut vcx, |ws, _, cx| ws.lab_card_snapshot(cx).unwrap())
        .unwrap();
    assert_eq!(card4.elapsed_label.as_deref(), Some("4s"));

    // Delivering results transitions cleanly to Ready Proposal and stops the 1s timer immediately.
    handle
        .update(&mut vcx, |ws, _, cx| {
            test_support::deliver_offline_lab(ws, cx);
        })
        .unwrap();
    vcx.run_until_parked();
    let (ready, has_timer_after) = handle
        .update(&mut vcx, |ws, _, cx| {
            (
                ws.lab_card_snapshot(cx).unwrap(),
                ws.has_lab_reading_timer(),
            )
        })
        .unwrap();
    assert_eq!(ready.phase, LabCardPhase::Proposal);
    assert_eq!(ready.name, "1 long sentence");
    assert_eq!(ready.elapsed_label, None);
    assert_eq!(ready.hint_text, "Hover a mark to inspect.");
    assert_eq!(ready.actions, vec!["Step through", "Done"]);
    assert!(
        !has_timer_after,
        "1s elapsed timer must stop immediately once results arrive"
    );

    // Trim while Running with no model configured: shows `Analyzing` + `Stop` ONLY (no Ghost all, no Done).
    let (mut vcx, handle) = open_workspace(cx, long_doc, false);
    handle
        .update(&mut vcx, |ws, w, cx| {
            test_support::start_lab(ws, LabKind::Trim(TrimLevel::Tighten), w, cx);
        })
        .unwrap();
    vcx.run_until_parked();
    let trim_running = handle
        .update(&mut vcx, |ws, _, cx| ws.lab_card_snapshot(cx).unwrap())
        .unwrap();
    assert_eq!(trim_running.phase, LabCardPhase::Reading);
    assert_eq!(trim_running.name, "Tighten 20%");
    assert_eq!(trim_running.state_text, "Analyzing");
    assert!(trim_running.hint_text.is_empty());
    assert_eq!(trim_running.actions, vec!["Stop"]);

    // Clicking Stop (`CardActionKind::Dismiss`) closes Lab and stops the timer cleanly.
    handle
        .update(&mut vcx, |ws, w, cx| {
            test_support::lab_card_action(ws, CardActionKind::Dismiss, w, cx);
        })
        .unwrap();
    vcx.run_until_parked();
    let (after_stop, has_timer_stop) = handle
        .update(&mut vcx, |ws, _, cx| {
            (ws.lab_card_snapshot(cx), ws.has_lab_reading_timer())
        })
        .unwrap();
    assert!(after_stop.is_none());
    assert!(!has_timer_stop);
    assert!(!snap(&mut vcx, handle).lab.is_open());

    // Pressing Esc while Running also stops and closes cleanly.
    handle
        .update(&mut vcx, |ws, w, cx| {
            test_support::start_lab(ws, LabKind::Typos, w, cx);
        })
        .unwrap();
    vcx.run_until_parked();
    vcx.simulate_keystrokes("escape");
    vcx.run_until_parked();
    assert!(!snap(&mut vcx, handle).lab.is_open());
    assert!(
        !handle
            .update(&mut vcx, |ws, _, _| ws.has_lab_reading_timer())
            .unwrap()
    );
}

#[gpui::test]
fn trim_walk_single_toggle_button_flips_revive_and_ghost_without_cancel(cx: &mut TestAppContext) {
    let text = "This is really basically just a long draft sentence. In order to keep things simple, I kind of cut the extra words out of the paragraph.";
    let (mut vcx, handle) = open_workspace(cx, text, false);
    start_offline(&mut vcx, handle, LabKind::Trim(TrimLevel::Half));

    // Trim Proposal: Accept all, Step through, Cancel (no redundant subtitle).
    let prop = handle
        .update(&mut vcx, |ws, _, cx| ws.lab_card_snapshot(cx).unwrap())
        .unwrap();
    assert_eq!(prop.phase, LabCardPhase::Proposal);
    assert!(prop.state_text.ends_with(" removed"), "{}", prop.state_text);
    assert!(prop.hint_text.is_empty());
    assert_eq!(prop.actions, vec!["Accept all", "Step through", "Cancel"]);

    // Enter Trim Walk -> focused item is Proposed (cut) -> single Revive button, zero Cancel.
    vcx.simulate_keystrokes("cmd-shift-enter");
    draw_frames(&mut vcx, 3);
    let walk_cut = handle
        .update(&mut vcx, |ws, _, cx| ws.lab_card_snapshot(cx).unwrap())
        .unwrap();
    assert_eq!(walk_cut.phase, LabCardPhase::Walking);
    assert_eq!(walk_cut.actions, vec!["Revive", "Prev", "Next", "Done"]);

    // Click single toggle button -> revives in place and flips button to Ghost.
    handle
        .update(&mut vcx, |ws, w, cx| {
            test_support::lab_card_action(ws, CardActionKind::Step(WalkCommand::ToggleTrim), w, cx);
        })
        .unwrap();
    draw_frames(&mut vcx, 2);
    let walk_revived = handle
        .update(&mut vcx, |ws, _, cx| ws.lab_card_snapshot(cx).unwrap())
        .unwrap();
    assert_eq!(walk_revived.step, walk_cut.step);
    assert_eq!(walk_revived.hint_text, "Revived \u{b7} kept in piece");
    assert_eq!(walk_revived.actions, vec!["Ghost", "Prev", "Next", "Done"]);

    // Click single toggle button again -> back to Proposed cut and button flips to Revive.
    handle
        .update(&mut vcx, |ws, w, cx| {
            test_support::lab_card_action(ws, CardActionKind::Step(WalkCommand::ToggleTrim), w, cx);
        })
        .unwrap();
    draw_frames(&mut vcx, 2);
    let walk_back = handle
        .update(&mut vcx, |ws, _, cx| ws.lab_card_snapshot(cx).unwrap())
        .unwrap();
    assert_eq!(walk_back.actions, vec!["Revive", "Prev", "Next", "Done"]);

    // Keyboard `r` still revives & advances, and `g` works even when focused on the card.
    vcx.simulate_keystrokes("r");
    draw_frames(&mut vcx, 2);
    vcx.simulate_keystrokes("p");
    draw_frames(&mut vcx, 2);
    let after_r_prev = handle
        .update(&mut vcx, |ws, _, cx| ws.lab_card_snapshot(cx).unwrap())
        .unwrap();
    assert_eq!(after_r_prev.actions, vec!["Ghost", "Prev", "Next", "Done"]);
    vcx.simulate_keystrokes("g");
    draw_frames(&mut vcx, 2);
    match &snap(&mut vcx, handle).lab {
        LabPhase::Walking { proposal, .. } | LabPhase::Proposal(proposal) => {
            assert_eq!(proposal.items[0].decision, CutDecision::Ghost);
        }
        other => panic!("expected Trim Walking or Proposal after `g`, got {other:?}"),
    }

    // Typos Proposal: Apply, Step through, Done + concise preview hint.
    let (mut vcx, handle) = open_workspace(cx, "I wrote teh wierd sentence today.", false);
    start_offline(&mut vcx, handle, LabKind::Typos);
    let typo_prop = handle
        .update(&mut vcx, |ws, _, cx| ws.lab_card_snapshot(cx).unwrap())
        .unwrap();
    assert_eq!(typo_prop.name, "2 typos found");
    assert_eq!(typo_prop.hint_text, "Hover a mark to preview.");
    assert_eq!(typo_prop.actions, vec!["Apply", "Step through", "Done"]);
}

#[gpui::test]
fn typos_walk_fix_key_and_button_mutate_text_in_vim_off_and_on(cx: &mut TestAppContext) {
    // Includes both length-changing doubled words and misspellings to prove zero offset drift.
    let original = "I saw the the teh dog and calmly calmly met a wierd cat.";

    for vim_mode in [false, true] {
        // 1. Walk with `f` (lowercase) and `shift-f` (uppercase) + `k` (Keep) + `cmd-z` (Undo).
        let (mut vcx, handle) = open_workspace(cx, original, vim_mode);
        start_offline(&mut vcx, handle, LabKind::Typos);

        let initial_count = match &snap(&mut vcx, handle).lab {
            LabPhase::Proposal(p) => p.items.len(),
            other => panic!("vim={vim_mode}: expected Typos Proposal, got {other:?}"),
        };
        assert_eq!(
            initial_count, 4,
            "vim={vim_mode}: expected 4 typos (the the, teh, calmly calmly, wierd)"
        );

        // Enter Walking via Shift+Cmd+Return.
        vcx.simulate_keystrokes("cmd-shift-enter");
        draw_frames(&mut vcx, 3);
        assert!(matches!(
            snap(&mut vcx, handle).lab,
            LabPhase::Walking { .. }
        ));

        // Fix #1 via lowercase `f`: "the the" -> "the" (-4 bytes).
        vcx.simulate_keystrokes("f");
        draw_frames(&mut vcx, 3);
        let s1 = snap(&mut vcx, handle);
        assert_eq!(
            s1.markdown, "I saw the teh dog and calmly calmly met a wierd cat.",
            "vim={vim_mode}: pressing `f` must mutate the document text for typo #1"
        );
        assert_eq!(s1.lab.step(), Some((2, 4)));
        assert_eq!(s1.lab_card_hint.as_deref(), Some("teh \u{2192} the"));

        // Keep #2 via `k`: leaves "teh" untouched and advances cleanly to "calmly calmly".
        vcx.simulate_keystrokes("k");
        draw_frames(&mut vcx, 3);
        let s2 = snap(&mut vcx, handle);
        assert_eq!(
            s2.markdown, "I saw the teh dog and calmly calmly met a wierd cat.",
            "vim={vim_mode}: pressing `k` must keep the original text untouched"
        );
        assert_eq!(s2.lab.step(), Some((3, 4)));
        assert_eq!(
            s2.lab_card_hint.as_deref(),
            Some("calmly calmly \u{2192} calmly")
        );

        // Fix #3 via Shift+F (`shift-f`): "calmly calmly" -> "calmly" (-7 bytes), even if editor holds focus.
        handle
            .update(&mut vcx, |ws, w, cx| ws.focus_editor_for_test(w, cx))
            .unwrap();
        vcx.simulate_keystrokes("shift-f");
        draw_frames(&mut vcx, 3);
        let s3 = snap(&mut vcx, handle);
        assert_eq!(
            s3.markdown, "I saw the teh dog and calmly met a wierd cat.",
            "vim={vim_mode}: pressing `Shift+F` must mutate the document text for typo #3"
        );
        assert_eq!(s3.lab.step(), Some((4, 4)));
        assert_eq!(s3.lab_card_hint.as_deref(), Some("wierd \u{2192} weird"));

        // Fix #4 via real mouse click on the rendered `Fix [F]` card button!
        let fix_bounds = handle
            .update(&mut vcx, |ws, _, cx| ws.lab_card_action_bounds("Fix", cx))
            .unwrap()
            .expect("Fix button bounds must be painted on the Lab card");
        let fix_center = point(
            fix_bounds.origin.x + fix_bounds.size.width * 0.5,
            fix_bounds.origin.y + fix_bounds.size.height * 0.5,
        );
        click_at(&mut vcx, fix_center);
        draw_frames(&mut vcx, 3);
        let s4 = snap(&mut vcx, handle);
        assert_eq!(
            s4.markdown, "I saw the teh dog and calmly met a weird cat.",
            "vim={vim_mode}: clicking Fix button must mutate the document text for typo #4"
        );
        assert!(
            !s4.lab.is_open(),
            "vim={vim_mode}: fixing the final typo must close the Lab card"
        );
        if vim_mode {
            assert_eq!(
                s4.chrome.vim_badge.as_deref(),
                Some("NORMAL"),
                "completing Typos walk must return Vim cleanly to Normal mode"
            );
        }

        // Undo (`cmd-z`) reverts each applied typo fix cleanly in reverse order.
        vcx.simulate_keystrokes("cmd-z");
        draw_frames(&mut vcx, 2);
        assert_eq!(
            snap(&mut vcx, handle).markdown,
            "I saw the teh dog and calmly met a wierd cat.",
            "vim={vim_mode}: first Cmd+Z must revert typo #4"
        );
        vcx.simulate_keystrokes("cmd-z");
        draw_frames(&mut vcx, 2);
        assert_eq!(
            snap(&mut vcx, handle).markdown,
            "I saw the teh dog and calmly calmly met a wierd cat.",
            "vim={vim_mode}: second Cmd+Z must revert typo #3"
        );
        vcx.simulate_keystrokes("cmd-z");
        draw_frames(&mut vcx, 2);
        assert_eq!(
            snap(&mut vcx, handle).markdown,
            original,
            "vim={vim_mode}: third Cmd+Z must restore the original text"
        );

        // 2. Apply all (`cmd-enter`) on Typos Proposal fixes every typo atomically and undoes in one Cmd+Z.
        let (mut vcx, handle) = open_workspace(cx, original, vim_mode);
        start_offline(&mut vcx, handle, LabKind::Typos);
        vcx.simulate_keystrokes("cmd-enter");
        draw_frames(&mut vcx, 3);
        let after_apply = snap(&mut vcx, handle);
        assert_eq!(
            after_apply.markdown, "I saw the the dog and calmly met a weird cat.",
            "vim={vim_mode}: Cmd+Return Apply on Typos Proposal must fix every typo"
        );
        assert!(!after_apply.lab.is_open());
        assert_eq!(after_apply.status_message.as_deref(), Some("Fixed 4"));
        vcx.simulate_keystrokes("cmd-z");
        draw_frames(&mut vcx, 2);
        assert_eq!(
            snap(&mut vcx, handle).markdown,
            original,
            "vim={vim_mode}: single Cmd+Z must undo Apply all atomically"
        );
    }

    // 3. Pressing Enter on a focused typo in Proposal under Vim Normal mode also mutates the text.
    let (mut vcx, handle) = open_workspace(cx, "I wrote teh wierd sentence.", true);
    start_offline(&mut vcx, handle, LabKind::Typos);
    vcx.simulate_keystrokes("0 w w");
    draw_frames(&mut vcx, 2);
    assert_eq!(
        snap(&mut vcx, handle).lab_card_hint.as_deref(),
        Some("teh \u{2192} the")
    );
    vcx.simulate_keystrokes("enter");
    draw_frames(&mut vcx, 3);
    let after_enter = snap(&mut vcx, handle);
    assert_eq!(
        after_enter.markdown, "I wrote the wierd sentence.",
        "Enter on a focused typo in Vim Normal Proposal must apply the fix"
    );
    assert_eq!(after_enter.chrome.vim_badge.as_deref(), Some("NORMAL"));
}
