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
