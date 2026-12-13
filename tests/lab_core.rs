//! Lab core: menu, walkthrough and card model (moved out of `src/lab.rs`).

use std::ops::Range;

use thoughtbox::lab::*;

fn sug(range: Range<usize>, rep: &str) -> Suggestion {
    Suggestion {
        range,
        replacement: rep.into(),
        reason: String::new(),
    }
}

#[test]
fn menu_rows_and_levels_match_original() {
    let rows = LabMenu::row_labels();
    assert_eq!(rows.len(), 7);
    assert_eq!(rows[0], "The Lab guide…");
    assert_eq!(rows[5], "Mark words that don\u{2019}t fit the tone");
    assert_eq!(
        LabMenu::level_labels(),
        [
            "Original",
            "Slight trim",
            "Tighten more",
            "Even sharper",
            "Cut in half"
        ]
    );
}

#[test]
fn guide_card_sections_match_original() {
    let sections = guide_sections();
    let titles: Vec<_> = sections.iter().map(|(t, _)| *t).collect();
    assert_eq!(titles, ["Proofread", "Mark", "Trim"]);
    assert_eq!(sections[0].1[0].0, "Fix punctuation and typos");
    assert_eq!(
        sections[0].1[0].1,
        "Catches misspellings, repeated words, and punctuation slips. Review each fix before applying."
    );
    assert_eq!(sections[1].1.len(), 5);
    assert_eq!(
        sections[1].1[4].1,
        "Flags softeners and padding that add no meaning."
    );
    assert_eq!(sections[2].1[0].0, "Slight trim to Cut in half");
    assert_eq!(sections[2].1[0].1, TRIMS_ABOUT);
    assert_eq!(
        GUIDE_CALLOUT,
        "Never rewrites your prose. Marks and trims only; typo fixes ask first."
    );
}

#[test]
fn menu_rows_and_levels_wrap() {
    let mut m = LabMenu::open(0, MenuScope::NoSelection, 0..0);
    m.move_row(-1);
    assert_eq!((m.zone, m.index), (LabMenuZone::Row, 6));
    m.move_row(1);
    assert_eq!(m.index, 0);
    m.move_level(-1);
    assert_eq!((m.zone, m.index), (LabMenuZone::Level, 4));
    m.move_level(1);
    assert_eq!(m.index, 0);
    m.move_row(-1);
    assert_eq!((m.zone, m.index), (LabMenuZone::Row, 6));
    m.pending_level = 2;
    m.move_level(1);
    assert_eq!(m.index, 3);
    assert_eq!(m.current_choice(), MenuChoice::Trim(TrimLevel::Sharper));
}

#[test]
fn menu_classifies_keys() {
    let m = LabMenu::open(0, MenuScope::NoSelection, 0..0);
    assert_eq!(m.classify("Ctrl+K", Some("x")), LabMenuKey::Row(-1));
    assert_eq!(m.classify("Left", None), LabMenuKey::Block);
    assert_eq!(m.classify("Cmd+K", Some("lab")), LabMenuKey::Close);
    assert_eq!(m.classify("Cmd+Q", Some("quit")), LabMenuKey::Pass);
    assert_eq!(m.classify("Cmd+B", Some("bold")), LabMenuKey::Block);
    let text = "one two three four five six seven eight nine ten eleven";
    let mut s = LabMenu::open(0, MenuScope::from_selection(text, 0..text.len()), 0..0);
    assert_eq!(
        s.classify("Right", None),
        LabMenuKey::Scope(LabScopeChoice::WholePiece)
    );
    s.set_scope(LabScopeChoice::WholePiece);
    assert_eq!(s.scope.chosen_range(), None);
}

#[test]
fn scope_labels() {
    let text = "one two three";
    let short = MenuScope::from_selection(text, 0..7);
    assert_eq!(
        short.selection_label().as_deref(),
        Some("Selection · 2/10 words")
    );
    assert_eq!(short.note().as_deref(), Some("Selection needs 10+ words"));
    assert_eq!(
        MenuScope::from_selection(text, 3..3),
        MenuScope::NoSelection
    );
}

#[test]
fn trim_proposal_card_and_walk() {
    let text = "aa bb cc dd ee ff gg hh ii jj".to_string();
    let mut phase = LabPhase::Reading {
        kind: LabKind::Trim(TrimLevel::Slight),
        scope: None,
    };
    phase.deliver(vec![sug(0..3, ""), sug(6..9, "")], text);
    let card = LabCardModel::from_phase(&phase).unwrap();
    assert_eq!(card.state_text, "10 → 8 words · −20%");
    assert_eq!(card.name, "Slight trim");
    assert!(phase.click(1));
    let card = LabCardModel::from_phase(&phase).unwrap();
    assert_eq!(card.state_text, "10 → 9 words · −10%");
    assert_eq!(phase.walk(), LabEffect::Reveal(0..3));
    assert_eq!(phase.step(), Some((1, 2)));
    phase.choose(WalkCommand::Next);
    assert_eq!(phase.step(), Some((2, 2)));
    phase.escape();
    assert!(matches!(phase, LabPhase::Proposal(_)));
    phase.escape();
    assert_eq!(phase, LabPhase::Closed);
}

#[test]
fn trim_walk_all_decided_ghosts() {
    let mut phase = LabPhase::Proposal(LabProposal::new(
        LabKind::Trim(TrimLevel::Half),
        None,
        vec![sug(0..2, ""), sug(3..5, "")],
        "ab cd ef".into(),
    ));
    phase.walk();
    phase.choose(WalkCommand::Revive);
    assert_eq!(
        phase.choose(WalkCommand::Ghost),
        LabEffect::Ghost(std::iter::once(3..5).collect())
    );
    assert_eq!(phase, LabPhase::Closed);
}

#[test]
fn typos_walk_fix_and_keep() {
    let mut phase = LabPhase::Proposal(LabProposal::new(
        LabKind::Typos,
        None,
        vec![sug(0..3, "the"), sug(4..7, "cat")],
        "teh cta sat".into(),
    ));
    let card = LabCardModel::from_phase(&phase).unwrap();
    assert_eq!(card.state_text, "2 found");
    phase.walk();
    let fx = phase.decide(WalkCommand::Fix);
    let LabEffect::Apply(list) = fx else { panic!() };
    phase.drop_item(0, Some((&list[0], "the cta sat".into())));
    assert_eq!(phase.step(), Some((2, 2)));
    phase.decide(WalkCommand::Keep);
    assert_eq!(phase, LabPhase::Closed);
}

#[test]
fn empty_delivery_fails_with_outcome() {
    let mut phase = LabPhase::Reading {
        kind: LabKind::Filler,
        scope: None,
    };
    phase.deliver(Vec::new(), String::new());
    assert_eq!(
        phase,
        LabPhase::Failed {
            kind: LabKind::Filler,
            reason: "Nothing to mark.".into()
        }
    );
}

#[test]
fn scan_empty_delivery_fades_out_smoothly_to_idle() {
    use std::time::{Duration, Instant};
    use thoughtbox::prefs::{Motion, ScanSpeed, ScanStrength, ScanStyle};

    let t0 = Instant::now();
    let bounds = ScanTextBounds {
        text_top: 150.0,
        text_bottom: 350.0,
        viewport_top: 0.0,
        viewport_bottom: 807.0,
        has_blocks_above: false,
        has_blocks_below: false,
    };
    let look = ScanLookConfig {
        style: ScanStyle::Beam,
        strength: ScanStrength::Default,
        speed: ScanSpeed::Default,
    };
    let mut scan = ScanChoreography::new();
    scan.start_waiting(look, Motion::Full, t0);
    scan.tick(t0, Some(bounds));
    let t1 = t0 + Duration::from_millis(200);
    scan.tick(t1, Some(bounds));
    scan.on_results_arrived(false, Motion::Full, t1);
    assert!(matches!(
        scan.state(),
        ScanState::FadingBeforeReveal {
            then_reveal: RevealAfterFade::Stop,
            ..
        }
    ));
    assert_eq!(scan.reveal_state(), LabRevealState::Settled);
    scan.tick(t1 + Duration::from_millis(260), Some(bounds));
    assert_eq!(*scan.state(), ScanState::Idle);
    assert!(!scan.is_animating());
}

#[test]
fn scan_reveal_duration_and_speed_scaling() {
    use thoughtbox::prefs::ScanSpeed;

    assert!((reveal_duration_secs(100.0) - 0.90).abs() < 1e-4);
    assert!(reveal_duration_secs(450.0) > 1.1 && reveal_duration_secs(450.0) < 1.4);
    assert!((reveal_duration_secs(2000.0) - 1.60).abs() < 1e-4);

    assert!(waiting_overshoot_px(ScanSpeed::Slow) < waiting_overshoot_px(ScanSpeed::Default));
    assert!(waiting_overshoot_px(ScanSpeed::Default) < waiting_overshoot_px(ScanSpeed::Fast));
}

fn mark_sug(range: Range<usize>, reason: &str) -> Suggestion {
    Suggestion {
        range,
        replacement: String::new(),
        reason: reason.into(),
    }
}

#[test]
fn marks_walk_next_prev_dismiss_and_reason() {
    let text = "This is really basically just filler.".to_string();
    let mut phase = LabPhase::Proposal(LabProposal::new(
        LabKind::Filler,
        None,
        vec![
            mark_sug(8..14, "Filler / hedge: \"really\""),
            mark_sug(15..24, "Filler / hedge: \"basically\""),
            mark_sug(25..29, "Filler / hedge: \"just\""),
        ],
        text,
    ));

    let prop_card = LabCardModel::from_phase(&phase).unwrap();
    assert_eq!(prop_card.state_text, "3 marked");
    assert_eq!(
        prop_card
            .actions
            .iter()
            .map(|a| a.label)
            .collect::<Vec<_>>(),
        vec!["Walk through", "Next", "Done"]
    );

    assert_eq!(phase.walk(), LabEffect::Reveal(8..14));
    assert_eq!(phase.step(), Some((1, 3)));
    let walk_card = LabCardModel::from_phase(&phase).unwrap();
    assert_eq!(walk_card.hint_text, "Filler / hedge: \"really\"");
    assert!(walk_card.highlight_hint);
    assert_eq!(
        walk_card
            .actions
            .iter()
            .map(|a| a.label)
            .collect::<Vec<_>>(),
        vec!["Dismiss", "Next", "Prev", "Done"]
    );

    assert_eq!(
        phase.walk_mark(WalkCommand::Next),
        LabEffect::Reveal(15..24)
    );
    assert_eq!(phase.step(), Some((2, 3)));
    assert_eq!(
        phase.walk_mark(WalkCommand::Next),
        LabEffect::Reveal(25..29)
    );
    assert_eq!(phase.step(), Some((3, 3)));
    // Wraps forward cleanly.
    assert_eq!(phase.walk_mark(WalkCommand::Next), LabEffect::Reveal(8..14));
    assert_eq!(phase.step(), Some((1, 3)));
    // Wraps backward cleanly.
    assert_eq!(
        phase.walk_mark(WalkCommand::Prev),
        LabEffect::Reveal(25..29)
    );
    assert_eq!(phase.step(), Some((3, 3)));

    // Dismissing the last mark advances cleanly to the next remaining mark.
    assert_eq!(
        phase.walk_mark(WalkCommand::Dismiss),
        LabEffect::Reveal(8..14)
    );
    assert_eq!(phase.step(), Some((1, 2)));
    assert_eq!(
        phase.walk_mark(WalkCommand::Dismiss),
        LabEffect::Reveal(15..24)
    );
    assert_eq!(phase.step(), Some((1, 1)));
    assert_eq!(phase.walk_mark(WalkCommand::Dismiss), LabEffect::None);
    assert_eq!(phase, LabPhase::Closed);
}

#[test]
fn trim_and_typos_support_prev_and_walk_last() {
    let mut trim = LabPhase::Proposal(LabProposal::new(
        LabKind::Trim(TrimLevel::Slight),
        None,
        vec![sug(0..2, ""), sug(3..5, ""), sug(6..8, "")],
        "aa bb cc".into(),
    ));
    assert_eq!(trim.walk_last(), LabEffect::Reveal(6..8));
    assert_eq!(trim.step(), Some((3, 3)));
    assert_eq!(trim.choose(WalkCommand::Prev), LabEffect::Reveal(3..5));
    assert_eq!(trim.step(), Some((2, 3)));
    assert_eq!(trim.choose(WalkCommand::Next), LabEffect::Reveal(6..8));
    assert_eq!(trim.choose(WalkCommand::Next), LabEffect::Reveal(0..2));
    assert_eq!(trim.step(), Some((1, 3)));

    let mut typos = LabPhase::Proposal(LabProposal::new(
        LabKind::Typos,
        None,
        vec![sug(0..3, "the"), sug(4..7, "cat")],
        "teh cta".into(),
    ));
    assert_eq!(typos.walk_last(), LabEffect::Reveal(4..7));
    assert_eq!(typos.step(), Some((2, 2)));
    assert_eq!(typos.decide(WalkCommand::Prev), LabEffect::Reveal(0..3));
    assert_eq!(typos.step(), Some((1, 2)));
    assert_eq!(typos.decide(WalkCommand::Next), LabEffect::Reveal(4..7));
    assert_eq!(typos.step(), Some((2, 2)));
}

#[test]
fn scoped_middle_band_stays_strictly_bounded_through_waiting_and_reveal() {
    use std::time::{Duration, Instant};

    use thoughtbox::prefs::{Motion, ScanSpeed, ScanStrength, ScanStyle};

    let look = ScanLookConfig {
        style: ScanStyle::Beam,
        strength: ScanStrength::Default,
        speed: ScanSpeed::Default,
    };
    let scoped = ScanTextBounds {
        text_top: 320.0,
        text_bottom: 420.0,
        viewport_top: 0.0,
        viewport_bottom: 807.0,
        has_blocks_above: false,
        has_blocks_below: false,
    };
    let t0 = Instant::now();
    let mut scan = ScanChoreography::new();
    scan.start_waiting(look, Motion::Full, t0);
    // Frame 1 before paint has no bounds yet -> stays PendingStart (never jumps to viewport top).
    scan.tick(t0, None);
    assert!(matches!(
        scan.state(),
        ScanState::Waiting {
            position: WaitingPosition::PendingStart,
            ..
        }
    ));

    // Paint measures scoped band -> starts cleanly at scoped.text_top (320.0).
    scan.sync_bounds(scoped);
    let mut now = t0;
    let mut min_y = f32::INFINITY;
    let mut max_y = f32::NEG_INFINITY;
    for _ in 0..220 {
        now += Duration::from_millis(16);
        scan.tick(now, Some(scoped));
        let frame = scan.beam_frame().expect("scoped waiting beam active");
        assert!(
            frame.y >= scoped.text_top - 0.5 && frame.y <= scoped.text_bottom + 0.5,
            "scoped waiting beam escaped [{}, {}]: y={}",
            scoped.text_top,
            scoped.text_bottom,
            frame.y
        );
        min_y = min_y.min(frame.y);
        max_y = max_y.max(frame.y);
    }
    assert!(
        min_y < scoped.text_top + 10.0 && max_y > scoped.text_bottom - 10.0,
        "scoped waiting beam must traverse full scoped band: min={min_y}, max={max_y}"
    );

    // Results arrive -> FadingBeforeReveal -> Revealing -> FadingOut -> Idle, all inside [320, 420].
    scan.on_results_arrived(true, Motion::Full, now);
    let mut saw_reveal = false;
    for _ in 0..160 {
        now += Duration::from_millis(16);
        scan.tick(now, Some(scoped));
        if let ScanState::Revealing {
            band: RevealBand::Locked(band),
            ..
        } = scan.state()
        {
            saw_reveal = true;
            assert!(
                (band.top - scoped.text_top).abs() < 0.5
                    && (band.bottom - scoped.text_bottom).abs() < 0.5,
                "scoped reveal band must match scoped text: {band:?}"
            );
        }
        if let Some(frame) = scan.beam_frame() {
            assert!(
                frame.y >= scoped.text_top - 0.5 && frame.y <= scoped.text_bottom + 0.5,
                "scoped reveal/fade beam escaped [{}, {}]: y={}",
                scoped.text_top,
                scoped.text_bottom,
                frame.y
            );
        }
    }
    assert!(saw_reveal, "must pass through Revealing");
    assert_eq!(*scan.state(), ScanState::Idle);
}
