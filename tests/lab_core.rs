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
    assert_eq!(rows[0], "Lens guide…");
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
        "Catches misspellings, doubled words and punctuation slips. You review every fix before anything changes."
    );
    assert_eq!(sections[1].1.len(), 5);
    for (label, about) in &sections[1].1 {
        assert!(
            !about.starts_with("Flags "),
            "Mark description for {label:?} should not use repetitive 'Flags ...' starter: {about:?}"
        );
    }
    assert_eq!(
        sections[1].1[4].1,
        "Calls out softeners and padding you can cut without losing meaning."
    );
    assert_eq!(
        sections[2].1[0].0,
        "Slight trim \u{b7} Tighten more \u{b7} Even sharper \u{b7} Cut in half"
    );
    assert_eq!(sections[2].1[0].1, TRIMS_ABOUT);
    assert_eq!(
        GUIDE_CALLOUT,
        "Lens never rewrites your prose. It only marks and trims, and every typo fix waits for your approval."
    );
}

#[test]
fn menu_rows_and_levels_wrap() {
    let mut m = LabMenu::open(0, MenuScope::NoSelection, 0..0);
    assert_eq!((m.zone, m.index), (LabMenuZone::Row, DEFAULT_MENU_ROW));
    assert_eq!(m.current_choice(), MenuChoice::Idea(LabKind::Typos));
    m.move_row(-1);
    assert_eq!((m.zone, m.index), (LabMenuZone::Row, 0));
    assert_eq!(m.current_choice(), MenuChoice::Guide);
    m.move_row(-1);
    assert_eq!((m.zone, m.index), (LabMenuZone::Row, 6));
    m.move_row(1);
    assert_eq!(m.index, 0);
    m.move_row(1);
    assert_eq!(m.index, DEFAULT_MENU_ROW);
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
    assert_eq!(card.state_text, "2 words removed");
    assert_eq!(card.name, "Trim 10%");
    assert!(card.hint_text.is_empty());
    assert_eq!(
        card.actions.iter().map(|a| a.label).collect::<Vec<_>>(),
        vec!["Accept all", "Step through", "Cancel"]
    );
    assert!(phase.click(1));
    let card = LabCardModel::from_phase(&phase).unwrap();
    assert_eq!(card.state_text, "1 word removed");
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
    assert_eq!(card.name, "2 typos found");
    assert_eq!(card.state_text, "");
    assert_eq!(card.hint_text, "Hover a mark to preview.");
    assert_eq!(
        card.actions.iter().map(|a| a.label).collect::<Vec<_>>(),
        vec!["Apply", "Step through", "Done"]
    );
    phase.walk();
    let fx = phase.decide(WalkCommand::Fix);
    let LabEffect::Apply(list) = fx else { panic!() };
    phase.drop_item(0, Some((&list[0], "the cta sat".into())));
    assert_eq!(phase.step(), Some((2, 2)));
    phase.decide(WalkCommand::Keep);
    assert_eq!(phase, LabPhase::Closed);
}

#[test]
fn typos_walk_length_changing_fixes_shift_remaining_ranges_without_drift() {
    let initial = "I saw the the teh dog and calmly calmly walked.".to_string();
    let s0 = sug(6..13, "the");
    let s1 = sug(14..17, "the");
    let s2 = sug(26..39, "calmly");
    let mut phase = LabPhase::Proposal(LabProposal::new(
        LabKind::Typos,
        None,
        vec![s0, s1, s2],
        initial.clone(),
    ));
    phase.walk();

    // Fix 1: "the the" -> "the" (-4 bytes) shifts "teh" (14..17 -> 10..13) and "calmly calmly" (26..39 -> 22..35).
    let LabEffect::Apply(list0) = phase.decide(WalkCommand::Fix) else {
        panic!("expected Apply for typo 0");
    };
    let mut text = initial;
    text.replace_range(list0[0].range.clone(), &list0[0].replacement);
    assert_eq!(text, "I saw the teh dog and calmly calmly walked.");
    phase.drop_item(0, Some((&list0[0], text.clone())));
    assert_eq!(phase.current_reveal(), LabEffect::Reveal(10..13));
    assert_eq!(&text[10..13], "teh");

    // Skip to item 1 ("calmly calmly"), fix out of order (-7 bytes): earlier "teh" (10..13) stays intact.
    assert_eq!(phase.decide(WalkCommand::Next), LabEffect::Reveal(22..35));
    assert_eq!(&text[22..35], "calmly calmly");
    let LabEffect::Apply(list2) = phase.decide(WalkCommand::Fix) else {
        panic!("expected Apply for typo 2");
    };
    text.replace_range(list2[0].range.clone(), &list2[0].replacement);
    assert_eq!(text, "I saw the teh dog and calmly walked.");
    phase.drop_item(1, Some((&list2[0], text.clone())));
    assert_eq!(phase.current_reveal(), LabEffect::Reveal(10..13));
    assert_eq!(&text[10..13], "teh");

    // Fix final remaining typo "teh" -> "the".
    let LabEffect::Apply(list1) = phase.decide(WalkCommand::Fix) else {
        panic!("expected Apply for typo 1");
    };
    text.replace_range(list1[0].range.clone(), &list1[0].replacement);
    assert_eq!(text, "I saw the the dog and calmly walked.");
    phase.drop_item(0, Some((&list1[0], text)));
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

    assert!((reveal_duration_secs(100.0) - 1.05).abs() < 1e-4);
    assert!(reveal_duration_secs(400.0) > 1.05 && reveal_duration_secs(400.0) < 1.20);
    assert!((reveal_duration_secs(2000.0) - 1.50).abs() < 1e-4);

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
    // Filler pass: no prose reason, no tooltip, and no crimson note row (highlight_hint = false).
    let text = "This is really basically just filler.".to_string();
    let mut phase = LabPhase::Proposal(LabProposal::new(
        LabKind::Filler,
        None,
        vec![
            mark_sug(8..14, ""),
            mark_sug(15..24, "Filler / hedge: \"basically\""),
            mark_sug(25..29, ""),
        ],
        text,
    ));

    let prop_card = LabCardModel::from_phase(&phase).unwrap();
    assert_eq!(prop_card.name, "3 hedges & filler");
    assert_eq!(prop_card.state_text, "");
    assert_eq!(prop_card.hint_text, pass_hint(LabKind::Filler));
    assert!(!prop_card.highlight_hint);
    assert_eq!(
        prop_card
            .actions
            .iter()
            .map(|a| a.label)
            .collect::<Vec<_>>(),
        vec!["Step through", "Done"]
    );

    assert_eq!(phase.walk(), LabEffect::Reveal(8..14));
    assert_eq!(phase.step(), Some((1, 3)));
    let walk_card = LabCardModel::from_phase(&phase).unwrap();
    assert_eq!(walk_card.hint_text, walk_hint(LabKind::Filler));
    assert!(!walk_card.highlight_hint);
    assert_eq!(
        walk_card
            .actions
            .iter()
            .map(|a| a.label)
            .collect::<Vec<_>>(),
        vec!["Dismiss", "Prev", "Next", "Done"]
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

    // Verify Trim Walk renders single contextual toggle (Revive <-> Ghost) without Cancel,
    // and Prev [P] precedes Next [N] on Trim and Typos walk cards.
    let trim_labels: Vec<_> = LabCardModel::from_phase(&trim)
        .unwrap()
        .actions
        .iter()
        .map(|a| a.label)
        .collect();
    assert_eq!(trim_labels, vec!["Revive", "Prev", "Next", "Done"]);
    trim.choose(WalkCommand::ToggleTrim);
    let trim_revived_labels: Vec<_> = LabCardModel::from_phase(&trim)
        .unwrap()
        .actions
        .iter()
        .map(|a| a.label)
        .collect();
    assert_eq!(trim_revived_labels, vec!["Ghost", "Prev", "Next", "Done"]);
    let typos_labels: Vec<_> = LabCardModel::from_phase(&typos)
        .unwrap()
        .actions
        .iter()
        .map(|a| a.label)
        .collect();
    assert_eq!(typos_labels, vec!["Fix", "Keep", "Prev", "Next", "Done"]);
}

#[test]
fn lab_feedback_tooltips_tautology_filter_long_metrics_and_trim_deltas() {
    // 1. Typos: `<before> → <after>` directly, plus ` · <reason>` ONLY when non-tautological.
    let text = "what My goal wasn't to predict teh the the its future.".to_string();
    let prop = LabProposal::new(
        LabKind::Typos,
        None,
        vec![
            Suggestion {
                range: 0..12,
                replacement: "My goal".into(),
                reason: "  Stray word 'what' at start of sentence.  ".into(),
            },
            Suggestion {
                range: 31..34,
                replacement: "the".into(),
                reason: "Misspelled.".into(),
            },
            Suggestion {
                range: 35..42,
                replacement: "the".into(),
                reason: "Doubled word.".into(),
            },
            Suggestion {
                range: 43..46,
                replacement: "it's".into(),
                reason: "Contraction for \"it is\"".into(),
            },
        ],
        text,
    );
    assert_eq!(
        prop.item_tooltip(0).as_deref(),
        Some("what My goal \u{2192} My goal \u{b7} Stray word 'what' at start of sentence.")
    );
    assert_eq!(prop.item_reason(0), prop.item_tooltip(0));
    assert_eq!(prop.item_tooltip(1).as_deref(), Some("teh \u{2192} the"));
    assert_eq!(
        prop.item_tooltip(2).as_deref(),
        Some("the the \u{2192} the")
    );
    assert_eq!(
        prop.item_tooltip(3).as_deref(),
        Some("its \u{2192} it's \u{b7} Contraction for \"it is\"")
    );
    assert_eq!(prop.item_tooltip(99), None);

    // 2. Trim: no floating tooltip; walk card shows factual word deltas (accounting for case fixes).
    let trim_text = "In my view, this line stays. Extra filler sentence goes here.".to_string();
    let mut trim = LabPhase::Proposal(LabProposal::new(
        LabKind::Trim(TrimLevel::Tighten),
        None,
        vec![
            Suggestion {
                range: 0..16,
                replacement: "This".into(),
                reason: "Padding this sentence can lose.".into(),
            },
            Suggestion {
                range: 28..61,
                replacement: String::new(),
                reason: "Little would be lost without this sentence.".into(),
            },
        ],
        trim_text,
    ));
    let trim_prop = trim.proposal().unwrap();
    assert_eq!(trim_prop.item_tooltip(0), None);
    assert_eq!(trim_prop.item_tooltip(1), None);
    assert_eq!(trim_prop.item_reason(0), None);
    let focus_card = LabCardModel::from_phase_with_focus(&trim, Some(0)).unwrap();
    assert_eq!(
        focus_card.hint_text,
        "Proposed cut \u{b7} \u{2212}3 words \u{b7} click to revive"
    );
    trim.walk();
    let walk0 = LabCardModel::from_phase(&trim).unwrap();
    assert_eq!(walk0.hint_text, "Proposed cut \u{b7} \u{2212}3 words");
    trim.choose(WalkCommand::Revive);
    let walk1 = LabCardModel::from_phase(&trim).unwrap();
    assert_eq!(walk1.hint_text, "Proposed cut \u{b7} \u{2212}5 words");
    trim.choose(WalkCommand::Prev);
    let walk0_revived = LabCardModel::from_phase(&trim).unwrap();
    assert_eq!(walk0_revived.hint_text, "Revived \u{b7} kept in piece");

    // 3. Filler: no floating tooltip even if raw reason is populated.
    let filler = LabProposal::new(
        LabKind::Filler,
        None,
        vec![mark_sug(0..4, "Filler word"), mark_sug(5..7, "")],
        "just it".into(),
    );
    assert_eq!(filler.item_tooltip(0), None);
    assert_eq!(filler.item_reason(0), None);

    // 4. Long: deterministic word/clause metrics (ignores numbers like $1,000 and times like 12:30).
    let long_single = "One two three four five six seven eight nine ten.";
    let long_multi = "At 12:30 we paid $1,000, waited an hour, checked the ledger; then we left.";
    let long_doc = format!("{long_single} {long_multi}");
    let long_prop = LabProposal::new(
        LabKind::Long,
        None,
        vec![
            mark_sug(0..long_single.len(), "Long sentence."),
            mark_sug(long_single.len() + 1..long_doc.len(), "Sprawling sentence."),
        ],
        long_doc,
    );
    assert_eq!(long_prop.item_tooltip(0).as_deref(), Some("10 words"));
    assert_eq!(
        long_prop.item_tooltip(1).as_deref(),
        Some("14 words \u{b7} 4 clauses")
    );
    assert_eq!(long_prop.item_reason(1), long_prop.item_tooltip(1));

    // 5. Weak / Convoluted / Tone: tautology filter suppresses tooltip AND crimson note row.
    assert_eq!(clean_reason(LabKind::Weak, "Weak sentence."), None);
    assert_eq!(clean_reason(LabKind::Weak, "Adds little."), None);
    assert_eq!(
        clean_reason(LabKind::Weak, "Repeats the opening claim about latency."),
        Some("Repeats the opening claim about latency.".into())
    );
    assert_eq!(clean_reason(LabKind::Convoluted, "Hard to follow."), None);
    assert_eq!(
        clean_reason(LabKind::Convoluted, "Convoluted phrasing."),
        None
    );
    assert_eq!(
        clean_reason(LabKind::Convoluted, "Buries the verb behind two clauses."),
        Some("Buries the verb behind two clauses.".into())
    );
    assert_eq!(
        clean_reason(LabKind::Tone, "Doesn\u{2019}t fit the tone."),
        None
    );
    assert_eq!(clean_reason(LabKind::Tone, "Tone clash."), None);
    assert_eq!(
        clean_reason(LabKind::Tone, "Corporate jargon in plain prose."),
        Some("Corporate jargon in plain prose.".into())
    );

    let mut weak_phase = LabPhase::Proposal(LabProposal::new(
        LabKind::Weak,
        None,
        vec![
            mark_sug(0..10, "Weak sentence."),
            mark_sug(11..25, "Repeats the first sentence."),
        ],
        "First one. Second part ok".into(),
    ));
    assert_eq!(weak_phase.proposal().unwrap().item_tooltip(0), None);
    let focused_taut = LabCardModel::from_phase_with_focus(&weak_phase, Some(0)).unwrap();
    assert!(!focused_taut.highlight_hint);
    let focused_good = LabCardModel::from_phase_with_focus(&weak_phase, Some(1)).unwrap();
    assert!(focused_good.highlight_hint);
    assert_eq!(focused_good.hint_text, "Repeats the first sentence.");

    weak_phase.walk();
    let walk_taut = LabCardModel::from_phase(&weak_phase).unwrap();
    assert!(
        !walk_taut.highlight_hint,
        "tautological reason must suppress crimson note row while walking"
    );
    assert_eq!(walk_taut.hint_text, walk_hint(LabKind::Weak));
    weak_phase.walk_mark(WalkCommand::Next);
    let walk_good = LabCardModel::from_phase(&weak_phase).unwrap();
    assert!(walk_good.highlight_hint);
    assert_eq!(walk_good.hint_text, "Repeats the first sentence.");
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

mod scan_choreography_tests {
    use std::time::{Duration, Instant};

    use thoughtbox::lab::*;
    use thoughtbox::prefs::{Motion, ScanSpeed, ScanStrength, ScanStyle};

    fn look(speed: ScanSpeed) -> ScanLookConfig {
        ScanLookConfig {
            style: ScanStyle::Beam,
            strength: ScanStrength::Default,
            speed,
        }
    }

    fn short_doc_bounds() -> ScanTextBounds {
        ScanTextBounds {
            text_top: 150.0,
            text_bottom: 390.0,
            viewport_top: 0.0,
            viewport_bottom: 807.0,
            has_blocks_above: false,
            has_blocks_below: false,
        }
    }

    fn long_doc_middle_bounds() -> ScanTextBounds {
        ScanTextBounds {
            text_top: -20.0,
            text_bottom: 840.0,
            viewport_top: 0.0,
            viewport_bottom: 807.0,
            has_blocks_above: true,
            has_blocks_below: true,
        }
    }

    #[test]
    fn short_doc_ping_pong_stays_strictly_within_text_bounds() {
        let t0 = Instant::now();
        let bounds = short_doc_bounds();
        let mut scan = ScanChoreography::new();
        scan.start_waiting(look(ScanSpeed::Default), Motion::Full, t0);
        scan.tick(t0, Some(bounds));

        let mut now = t0;
        let mut saw_down = false;
        let mut saw_up = false;
        let mut min_y = f32::INFINITY;
        let mut max_y = f32::NEG_INFINITY;
        let mut prev_y = bounds.text_top;

        for _ in 0..240 {
            now += Duration::from_millis(16);
            scan.tick(now, Some(bounds));
            let frame = scan.beam_frame().expect("waiting beam must paint");
            assert!(
                frame.y >= bounds.text_top - 0.5 && frame.y <= bounds.text_bottom + 0.5,
                "beam escaped short-doc text bounds: y={} not in [{}, {}]",
                frame.y,
                bounds.text_top,
                bounds.text_bottom
            );
            assert!(
                (frame.y - prev_y).abs() < 20.0,
                "discontinuous beam jump: prev={prev_y} -> cur={}",
                frame.y
            );
            prev_y = frame.y;
            min_y = min_y.min(frame.y);
            max_y = max_y.max(frame.y);
            if let ScanState::Waiting {
                position: WaitingPosition::Active { dir, .. },
                ..
            } = scan.state()
            {
                match dir {
                    SweepDir::Down => saw_down = true,
                    SweepDir::Up => saw_up = true,
                }
            }
        }
        assert!(
            saw_down && saw_up,
            "waiting beam must ping-pong down and up"
        );
        assert!(
            max_y > bounds.text_bottom - 15.0 && min_y < bounds.text_top + 15.0,
            "beam must traverse the full text band: min={min_y}, max={max_y}"
        );
    }

    #[test]
    fn waiting_fades_in_smoothly_over_180ms() {
        let t0 = Instant::now();
        let bounds = short_doc_bounds();
        let mut scan = ScanChoreography::new();
        scan.start_waiting(look(ScanSpeed::Default), Motion::Full, t0);
        scan.tick(t0, Some(bounds));
        assert!(scan.beam_frame().is_none(), "alpha starts at 0.0");

        scan.tick(t0 + Duration::from_millis(60), Some(bounds));
        let mid = scan.beam_frame().expect("beam fading in").alpha;
        assert!(mid > 0.1 && mid < 0.95, "mid fade-in alpha={mid}");

        scan.tick(t0 + Duration::from_millis(200), Some(bounds));
        let full = scan.beam_frame().expect("beam settled").alpha;
        assert!((full - 1.0).abs() < 1e-4, "full fade-in alpha={full}");
    }

    #[test]
    fn long_doc_overshoot_never_stays_offscreen_more_than_two_seconds() {
        let bounds = long_doc_middle_bounds();
        for speed in [ScanSpeed::Slow, ScanSpeed::Default, ScanSpeed::Fast] {
            let t0 = Instant::now();
            let mut scan = ScanChoreography::new();
            scan.start_waiting(look(speed), Motion::Full, t0);
            scan.tick(t0, Some(bounds));

            let mut now = t0;
            let mut cur_offscreen_ms = 0u32;
            let mut max_offscreen_ms = 0u32;
            let mut ever_offscreen_bottom = false;
            let mut ever_offscreen_top = false;
            for _ in 0..1000 {
                now += Duration::from_millis(16);
                scan.tick(now, Some(bounds));
                let y = scan.beam_frame().expect("waiting beam active").y;
                let off_top = y < bounds.viewport_top;
                let off_bot = y > bounds.viewport_bottom;
                if off_top || off_bot {
                    ever_offscreen_top |= off_top;
                    ever_offscreen_bottom |= off_bot;
                    cur_offscreen_ms += 16;
                    max_offscreen_ms = max_offscreen_ms.max(cur_offscreen_ms);
                } else {
                    cur_offscreen_ms = 0;
                }
            }
            assert!(
                ever_offscreen_bottom && ever_offscreen_top,
                "{speed:?}: beam should gently overshoot both clipped edges"
            );
            assert!(
                max_offscreen_ms <= 2000,
                "{speed:?}: beam stayed off-screen for {max_offscreen_ms} ms (> 2000 ms)"
            );
        }
    }

    #[test]
    fn live_scroll_updates_sweep_bounds_without_jumping_beam() {
        let t0 = Instant::now();
        let top_bounds = ScanTextBounds {
            text_top: 150.0,
            text_bottom: 900.0,
            viewport_top: 0.0,
            viewport_bottom: 807.0,
            has_blocks_above: false,
            has_blocks_below: true,
        };
        let mut scan = ScanChoreography::new();
        scan.start_waiting(look(ScanSpeed::Default), Motion::Full, t0);
        let mut now = t0;
        scan.tick(now, Some(top_bounds));

        for _ in 0..70 {
            now += Duration::from_millis(16);
            scan.tick(now, Some(top_bounds));
        }
        let y_before_scroll = scan.beam_frame().unwrap().y;

        let bottom_bounds = ScanTextBounds {
            text_top: -40.0,
            text_bottom: 350.0,
            viewport_top: 0.0,
            viewport_bottom: 807.0,
            has_blocks_above: true,
            has_blocks_below: false,
        };
        now += Duration::from_millis(16);
        scan.tick(now, Some(bottom_bounds));
        let y_after_scroll = scan.beam_frame().unwrap().y;

        assert!(
            (y_after_scroll - y_before_scroll).abs() < 15.0,
            "scrolling must not jump beam: before={y_before_scroll}, after={y_after_scroll}"
        );

        let expected_band = bottom_bounds.waiting_band(ScanSpeed::Default);
        for _ in 0..120 {
            now += Duration::from_millis(16);
            scan.tick(now, Some(bottom_bounds));
        }
        let y_settled = scan.beam_frame().unwrap().y;
        assert!(
            y_settled >= expected_band.top - 1.0 && y_settled <= expected_band.bottom + 1.0,
            "beam must track scrolled text band: y={y_settled}, band={expected_band:?}"
        );
    }

    #[test]
    fn full_lifecycle_waiting_fade_reveal_fadeout_idle() {
        let t0 = Instant::now();
        let bounds = short_doc_bounds();
        let mut scan = ScanChoreography::new();

        scan.start_waiting(look(ScanSpeed::Default), Motion::Full, t0);
        let mut now = t0 + Duration::from_millis(250);
        scan.tick(t0, Some(bounds));
        scan.tick(now, Some(bounds));
        assert!(matches!(scan.state(), ScanState::Waiting { .. }));
        assert!((scan.beam_frame().unwrap().alpha - 1.0).abs() < 1e-4);

        scan.on_results_arrived(true, Motion::Full, now);
        assert!(matches!(scan.state(), ScanState::FadingBeforeReveal { .. }));
        assert_eq!(scan.reveal_state(), LabRevealState::Unrevealed);

        now += Duration::from_millis(110);
        scan.tick(now, Some(bounds));
        let fade_alpha = scan.beam_frame().unwrap().alpha;
        assert!(
            fade_alpha > 0.05 && fade_alpha < 0.95,
            "waiting beam must fade smoothly before reveal, got alpha={fade_alpha}"
        );
        assert_eq!(scan.reveal_state(), LabRevealState::Unrevealed);

        now += Duration::from_millis(130);
        scan.tick(now, Some(bounds));
        assert!(matches!(scan.state(), ScanState::Revealing { .. }));

        let dur_ms = (reveal_duration_secs(bounds.reveal_band().height()) * 1000.0) as u64;
        now += Duration::from_millis(dur_ms / 2);
        scan.tick(now, Some(bounds));
        assert!(matches!(scan.state(), ScanState::Revealing { .. }));
        let rev = scan.reveal_state();
        let beam_y = scan.beam_frame().unwrap().y;
        assert!(
            (beam_y - 270.0).abs() < 25.0,
            "reveal beam should be near midpoint (~270), got {beam_y}"
        );
        let top_t = rev.reveal_t_for_row(155.0, 185.0);
        let bottom_t = rev.reveal_t_for_row(350.0, 385.0);
        assert!(
            top_t > 0.9,
            "lines well above reveal beam must be revealed (t={top_t})"
        );
        assert_eq!(
            bottom_t, 0.0,
            "lines below reveal beam must remain completely untouched"
        );
        assert_eq!(rev.reveal_t_for_row(-100.0, -60.0), 1.0);
        assert_eq!(rev.reveal_t_for_row(500.0, 540.0), 1.0);

        now += Duration::from_millis(dur_ms / 2 + 80);
        scan.tick(now, Some(bounds));
        assert!(matches!(scan.state(), ScanState::FadingOut { .. }));
        let out_alpha = scan.beam_frame().unwrap().alpha;
        assert!(
            out_alpha > 0.05 && out_alpha < 0.95,
            "reveal beam must fade out smoothly at bottom, got alpha={out_alpha}"
        );

        now += Duration::from_millis(220);
        scan.tick(now, Some(bounds));
        assert_eq!(*scan.state(), ScanState::Idle);
        assert!(!scan.is_animating());
        assert!(scan.beam_frame().is_none());
        assert_eq!(scan.reveal_state(), LabRevealState::Settled);
    }

    #[test]
    fn reduced_motion_bypasses_all_scan_and_reveal_animations() {
        let t0 = Instant::now();
        let bounds = short_doc_bounds();
        let mut scan = ScanChoreography::new();

        scan.start_waiting(look(ScanSpeed::Default), Motion::Reduced, t0);
        assert_eq!(*scan.state(), ScanState::Idle);
        assert!(!scan.is_animating());

        scan.start_waiting(look(ScanSpeed::Default), Motion::Full, t0);
        scan.tick(t0 + Duration::from_millis(100), Some(bounds));
        assert!(scan.is_animating());
        scan.on_results_arrived(true, Motion::Reduced, t0 + Duration::from_millis(120));
        assert_eq!(*scan.state(), ScanState::Idle);
        assert_eq!(scan.reveal_state(), LabRevealState::Settled);
    }

    #[test]
    fn trim_opacity_interpolates_smoothly_from_full_to_target() {
        assert!((trim_opacity_for_reveal(0.0, 0.22) - 1.0).abs() < 1e-6);
        assert!((trim_opacity_for_reveal(1.0, 0.22) - 0.22).abs() < 1e-6);
        let mid = trim_opacity_for_reveal(0.5, 0.22);
        assert!((mid - 0.61).abs() < 1e-5);
    }

    #[test]
    fn shrink_to_hairline_compresses_thickness_and_pulses_bloom_during_fades() {
        let t0 = Instant::now();
        let bounds = short_doc_bounds();
        let mut scan = ScanChoreography::new();
        scan.start_waiting(look(ScanSpeed::Default), Motion::Full, t0);
        scan.tick(t0, Some(bounds));
        let t1 = t0 + Duration::from_millis(240);
        scan.tick(t1, Some(bounds));

        let waiting = scan.beam_frame().expect("waiting frame");
        assert!((waiting.thickness_scale - 1.0).abs() < 1e-5);
        assert_eq!(waiting.bloom_boost, 0.0);

        scan.on_results_arrived(true, Motion::Full, t1);
        scan.tick(t1 + Duration::from_millis(110), Some(bounds));
        let mid_fade = scan.beam_frame().expect("mid fade-before-reveal");
        assert!(
            mid_fade.thickness_scale < 0.35
                && mid_fade.thickness_scale >= SHRINK_HAIRLINE_MIN_SCALE,
            "expected compressed hairline scale, got {}",
            mid_fade.thickness_scale
        );
        assert!(
            mid_fade.bloom_boost > 0.3,
            "expected bloom concentration pulse, got {}",
            mid_fade.bloom_boost
        );

        scan.set_smoke_reveal(look(ScanSpeed::Default), bounds, 1.12, t1);
        let end_fade = scan.beam_frame().expect("mid fade-out");
        assert!(
            end_fade.thickness_scale < 0.25
                && end_fade.thickness_scale >= SHRINK_HAIRLINE_MIN_SCALE,
            "expected hairline compression in FadingOut, got {}",
            end_fade.thickness_scale
        );
        assert!(end_fade.alpha > 0.2 && end_fade.alpha < 0.8);
    }

    #[test]
    fn waiting_beam_reports_direction_and_elastic_pendulum_velocity() {
        let t0 = Instant::now();
        let bounds = short_doc_bounds();
        let mut scan = ScanChoreography::new();
        scan.start_waiting(look(ScanSpeed::Default), Motion::Full, t0);
        scan.tick(t0, Some(bounds));

        let mut saw_pos_dir = false;
        let mut saw_neg_dir = false;
        let mut min_vel = f32::INFINITY;
        let mut max_vel = f32::NEG_INFINITY;
        let mut now = t0;
        for _ in 0..200 {
            now += Duration::from_millis(16);
            scan.tick(now, Some(bounds));
            let frame = scan.beam_frame().expect("waiting frame");
            if frame.dir > 0.0 {
                saw_pos_dir = true;
            } else {
                saw_neg_dir = true;
            }
            min_vel = min_vel.min(frame.vel_norm);
            max_vel = max_vel.max(frame.vel_norm);
        }
        assert!(saw_pos_dir && saw_neg_dir);
        assert!(
            min_vel < 0.35,
            "expected turnaround deceleration, min_vel={min_vel}"
        );
        assert!(
            max_vel > 0.90,
            "expected full mid-span velocity, max_vel={max_vel}"
        );
    }
}

#[test]
fn clicking_marks_inspects_without_dismissing() {
    let mut phase = LabPhase::Proposal(LabProposal::new(
        LabKind::Filler,
        None,
        vec![sug(0..3, ""), sug(4..7, "")],
        "aaa bbb ccc".into(),
    ));
    assert!(phase.click(1));
    assert!(phase.click(5));
    assert!(phase.click(5));
    assert_eq!(phase.proposal().unwrap().items.len(), 2);
    assert!(!phase.click(9), "click off a mark is a no-op");

    phase.walk();
    assert!(phase.click(5));
    assert_eq!(
        phase.step(),
        Some((2, 2)),
        "walking click jumps to the mark"
    );
    assert_eq!(phase.proposal().unwrap().items.len(), 2);

    let mut typos = LabPhase::Proposal(LabProposal::new(
        LabKind::Typos,
        None,
        vec![sug(0..3, "the")],
        "teh cat".into(),
    ));
    assert!(typos.click(1));
    assert!(typos.is_open(), "typo click must not keep-and-close");
}
