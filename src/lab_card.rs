//! Lab card view model, snapshots, and offline pass runner (`report()` in `lab.ts`).

use std::ops::Range;

use crate::design::keycap;
use crate::lab::{
    CutDecision, LabFamily, LabKind, LabMenu, LabMenuZone, LabPhase, LabScopeChoice, Suggestion,
    WalkCommand, pass_hint, walk_hint,
};
use crate::prefs::Keybindings;
use crate::studio;

/// Minimum elapsed seconds before showing the live timer (`· 2s`) on the running card.
pub const RUNNING_ELAPSED_THRESHOLD_SECS: u64 = 2;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum LabCardPhase {
    Reading,
    Proposal,
    Walking,
    Failed,
}

/// Live status context while `LabPhase::Reading` is running.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct LabReadingStatus {
    /// Active model name when known (e.g. `qwen3.5:27b` or `gemini-4-hydrogen`).
    pub model: Option<String>,
    /// Whole seconds elapsed since the pass started.
    pub elapsed_secs: u64,
}

/// One card button: label plus key badge.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct CardAction {
    pub label: &'static str,
    pub badge: String,
    pub action: CardActionKind,
    pub primary: bool,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum CardActionKind {
    ApplyAll,
    Walk,
    WalkLast,
    Dismiss,
    Summarize,
    Step(WalkCommand),
}

/// Everything the card shows (`report()` in `lab.ts`).
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct LabCardModel {
    pub phase: LabCardPhase,
    pub kind: LabKind,
    pub name: String,
    pub state_text: String,
    /// Elapsed timer pill shown in accent color during `Reading` once `>= 2s` (e.g. `"4s"`).
    pub elapsed_label: Option<String>,
    pub hint_text: String,
    /// True when `hint_text` shows a specific mark's reason or fix preview (rendered brighter).
    pub highlight_hint: bool,
    pub actions: Vec<CardAction>,
    pub step: Option<(usize, usize)>,
    pub scoped: bool,
}

fn act(label: &'static str, badge: impl Into<String>, action: CardActionKind) -> CardAction {
    CardAction {
        label,
        badge: badge.into(),
        action,
        primary: false,
    }
}

fn primary_act(
    label: &'static str,
    badge: impl Into<String>,
    action: CardActionKind,
) -> CardAction {
    CardAction {
        label,
        badge: badge.into(),
        action,
        primary: true,
    }
}

const ESC: &str = "Esc";

const fn plural(n: usize) -> &'static str {
    if n == 1 { "" } else { "s" }
}

impl LabCardModel {
    pub fn from_phase(phase: &LabPhase) -> Option<Self> {
        Self::from_phase_with_reading(
            phase,
            None,
            &Keybindings::default(),
            &LabReadingStatus::default(),
        )
    }

    pub fn from_phase_with_focus(phase: &LabPhase, focused_item: Option<usize>) -> Option<Self> {
        Self::from_phase_with_reading(
            phase,
            focused_item,
            &Keybindings::default(),
            &LabReadingStatus::default(),
        )
    }

    pub fn from_phase_with_focus_and_keys(
        phase: &LabPhase,
        focused_item: Option<usize>,
        bindings: &Keybindings,
    ) -> Option<Self> {
        Self::from_phase_with_reading(phase, focused_item, bindings, &LabReadingStatus::default())
    }

    pub fn from_phase_with_reading(
        phase: &LabPhase,
        focused_item: Option<usize>,
        bindings: &Keybindings,
        reading: &LabReadingStatus,
    ) -> Option<Self> {
        let apply_badge = keycap::display_primary_chord(bindings, "lab.apply").unwrap_or_default();
        let walk_badge = keycap::display_primary_chord(bindings, "lab.walk").unwrap_or_default();
        let kind = phase.kind()?;
        let family = kind.family();
        let hint = pass_hint(kind).to_string();
        let model = |card_phase,
                     name: String,
                     state_text: String,
                     elapsed_label: Option<String>,
                     hint_text: String,
                     highlight_hint: bool,
                     actions,
                     scoped| {
            Some(Self {
                phase: card_phase,
                kind,
                name,
                state_text,
                elapsed_label,
                hint_text,
                highlight_hint,
                actions,
                step: phase.step(),
                scoped,
            })
        };
        match phase {
            LabPhase::Closed => None,
            LabPhase::Reading { scope, .. } => {
                let state_text = match reading
                    .model
                    .as_deref()
                    .map(str::trim)
                    .filter(|m| !m.is_empty())
                {
                    Some(m) => format!("Analyzing with {m}"),
                    None => "Analyzing".to_string(),
                };
                let elapsed_label = (reading.elapsed_secs >= RUNNING_ELAPSED_THRESHOLD_SECS)
                    .then(|| format!("{}s", reading.elapsed_secs));
                model(
                    LabCardPhase::Reading,
                    kind.short_label().to_string(),
                    state_text,
                    elapsed_label,
                    String::new(),
                    false,
                    vec![act("Stop", ESC, CardActionKind::Dismiss)],
                    scope.is_some(),
                )
            }
            LabPhase::Failed { reason, .. } => model(
                LabCardPhase::Failed,
                kind.short_label().to_string(),
                String::new(),
                None,
                reason.clone(),
                false,
                vec![act("Done", ESC, CardActionKind::Dismiss)],
                false,
            ),
            LabPhase::Proposal(p) => {
                let (name, state, actions) = match family {
                    LabFamily::Trim => {
                        let (before, after) = p.trim_counts();
                        let cut = before.saturating_sub(after);
                        let state = format!("{cut} word{} removed", plural(cut));
                        (
                            kind.short_label().to_string(),
                            state,
                            vec![
                                primary_act("Accept all", &apply_badge, CardActionKind::ApplyAll),
                                act("Step through", &walk_badge, CardActionKind::Walk),
                                act("Cancel", ESC, CardActionKind::Dismiss),
                            ],
                        )
                    }
                    LabFamily::Typos => (
                        kind.count_label(p.items.len()),
                        String::new(),
                        vec![
                            primary_act("Apply", &apply_badge, CardActionKind::ApplyAll),
                            act("Step through", &walk_badge, CardActionKind::Walk),
                            act("Done", ESC, CardActionKind::Dismiss),
                        ],
                    ),
                    LabFamily::Marks => {
                        let mut actions = Vec::with_capacity(2);
                        if !p.items.is_empty() {
                            actions.push(act("Step through", &walk_badge, CardActionKind::Walk));
                        }
                        actions.push(act("Done", ESC, CardActionKind::Dismiss));
                        (kind.count_label(p.items.len()), String::new(), actions)
                    }
                };
                let (hint_text, highlight) = match focused_item {
                    Some(idx) => match family {
                        LabFamily::Trim => match p.trim_card_status(idx, true) {
                            Some(msg) => (msg, true),
                            None => (hint, false),
                        },
                        LabFamily::Typos | LabFamily::Marks => match p.item_reason(idx) {
                            Some(reason) => (reason, true),
                            None => (hint, false),
                        },
                    },
                    None => (hint, false),
                };
                model(
                    LabCardPhase::Proposal,
                    name,
                    state,
                    None,
                    hint_text,
                    highlight,
                    actions,
                    p.scope.is_some(),
                )
            }
            LabPhase::Walking { proposal, step } => {
                let (pos, total) = phase.step().unwrap_or((step + 1, proposal.items.len()));
                let (hint_text, highlight, actions) = match family {
                    LabFamily::Typos => {
                        let (line, lit) = match proposal.item_reason(*step) {
                            Some(line) => (line, true),
                            None => (hint, false),
                        };
                        (
                            line,
                            lit,
                            vec![
                                primary_act("Fix", "F", CardActionKind::Step(WalkCommand::Fix)),
                                act("Keep", "K", CardActionKind::Step(WalkCommand::Keep)),
                                act("Prev", "P", CardActionKind::Step(WalkCommand::Prev)),
                                act("Next", "N", CardActionKind::Step(WalkCommand::Next)),
                                act("Done", ESC, CardActionKind::Summarize),
                            ],
                        )
                    }
                    LabFamily::Marks => {
                        let (line, lit) = match proposal.item_reason(*step) {
                            Some(line) => (line, true),
                            None => (walk_hint(kind).to_string(), false),
                        };
                        (
                            line,
                            lit,
                            vec![
                                act("Dismiss", "D", CardActionKind::Step(WalkCommand::Dismiss)),
                                act("Prev", "P", CardActionKind::Step(WalkCommand::Prev)),
                                act("Next", "N", CardActionKind::Step(WalkCommand::Next)),
                                act("Done", ESC, CardActionKind::Summarize),
                            ],
                        )
                    }
                    LabFamily::Trim => {
                        let (line, lit) = match proposal.trim_card_status(*step, false) {
                            Some(line) => (line, true),
                            None => (hint, false),
                        };
                        let is_revived = proposal
                            .items
                            .get(*step)
                            .is_some_and(|item| item.decision == CutDecision::Revived);
                        let toggle = if is_revived {
                            primary_act("Ghost", "G", CardActionKind::Step(WalkCommand::ToggleTrim))
                        } else {
                            primary_act(
                                "Revive",
                                "R",
                                CardActionKind::Step(WalkCommand::ToggleTrim),
                            )
                        };
                        (
                            line,
                            lit,
                            vec![
                                toggle,
                                act("Prev", "P", CardActionKind::Step(WalkCommand::Prev)),
                                act("Next", "N", CardActionKind::Step(WalkCommand::Next)),
                                act("Done", ESC, CardActionKind::Summarize),
                            ],
                        )
                    }
                };
                model(
                    LabCardPhase::Walking,
                    kind.short_label().to_string(),
                    format!("{pos} of {total}"),
                    None,
                    hint_text,
                    highlight,
                    actions,
                    proposal.scope.is_some(),
                )
            }
        }
    }

    /// Card width: calm, compact width per phase without cramping single-row controls.
    pub fn width(&self) -> f32 {
        match (self.kind.family(), self.phase) {
            (_, LabCardPhase::Reading) => 480.0,
            (_, LabCardPhase::Failed) => 480.0,
            (LabFamily::Marks, LabCardPhase::Proposal) => {
                if self.highlight_hint {
                    540.0
                } else {
                    560.0
                }
            }
            (LabFamily::Typos, LabCardPhase::Proposal) => 512.0,
            (LabFamily::Trim, LabCardPhase::Proposal) => 480.0,
            (LabFamily::Trim, LabCardPhase::Walking) => 512.0,
            (LabFamily::Typos, LabCardPhase::Walking) => 560.0,
            (LabFamily::Marks, LabCardPhase::Walking) => 520.0,
        }
    }
}

// ---------------------------------------------------------------------------
// Snapshots (public test seam)
// ---------------------------------------------------------------------------

/// Plain-data view of the open Lab menu.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct LabMenuSnapshot {
    pub zone: LabMenuZone,
    pub index: usize,
    pub pending_level: usize,
    pub scope: Option<LabScopeChoice>,
    pub rows: Vec<String>,
    pub levels: Vec<String>,
}

impl LabMenuSnapshot {
    pub fn of(menu: &LabMenu) -> Self {
        Self {
            zone: menu.zone,
            index: menu.index,
            pending_level: menu.pending_level,
            scope: menu.scope.choice(),
            rows: LabMenu::row_labels(),
            levels: LabMenu::level_labels(),
        }
    }
}

/// Plain-data view of the Lab pass card.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct LabCardSnapshot {
    pub phase: LabCardPhase,
    pub kind: String,
    pub name: String,
    pub state_text: String,
    pub elapsed_label: Option<String>,
    pub hint_text: String,
    pub actions: Vec<String>,
    pub step: Option<(usize, usize)>,
}

impl LabCardSnapshot {
    pub fn of(card: &LabCardModel) -> Self {
        Self {
            phase: card.phase,
            kind: card.kind.id().to_string(),
            name: card.name.clone(),
            state_text: card.state_text.clone(),
            elapsed_label: card.elapsed_label.clone(),
            hint_text: card.hint_text.clone(),
            actions: card.actions.iter().map(|a| a.label.to_string()).collect(),
            step: card.step,
        }
    }
}

/// Lab motion state for tests (`lab.css` transitions, `fx/scan-shader.ts`).
#[derive(Clone, Debug, PartialEq)]
pub struct LabMotion {
    pub menu_animating: bool,
    pub card_animating: bool,
    pub scan_active: bool,
    pub scan_style: crate::prefs::ScanStyle,
    pub scan_strength: crate::prefs::ScanStrength,
    pub scan_speed: crate::prefs::ScanSpeed,
    pub scan_y: Option<f32>,
}

/// One sweep of the scan over `height` pixels (`sweepPlan`), in seconds.
pub fn sweep_secs(speed: crate::prefs::ScanSpeed, height: f32) -> f32 {
    let (lo, hi) = speed.bounds_secs();
    (height.max(1.0) / speed.px_per_sec()).clamp(lo, hi)
}

/// Sweep position 0..=1 at `elapsed` seconds: top to bottom, eased, then again.
pub fn sweep_progress(speed: crate::prefs::ScanSpeed, height: f32, elapsed: f32) -> f32 {
    let period = sweep_secs(speed, height);
    let t = (elapsed.max(0.0) % period) / period;
    crate::anim::Easing::EaseInOut.apply(t)
}

/// Offline result for a pass (used live after the scan and by `--lab` smoke captures).
pub fn offline_suggestions(
    text: &str,
    kind: LabKind,
    scope: Option<Range<usize>>,
) -> Vec<Suggestion> {
    match kind {
        LabKind::Trim(level) => studio::trim(text, level.percent(), scope),
        _ => match scope {
            Some(r) => studio::scoped_suggestions(text, kind.id(), r),
            None => studio::suggestions(text, kind.id()),
        },
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::lab::{LabProposal, TrimLevel};

    #[test]
    fn card_badges_reflect_custom_lab_keybindings() {
        let phase = LabPhase::Proposal(LabProposal::new(
            LabKind::Trim(TrimLevel::Tighten),
            None,
            Vec::new(),
            "One two three four.".into(),
        ));
        let default_model =
            LabCardModel::from_phase_with_focus_and_keys(&phase, None, &Keybindings::default())
                .unwrap();
        assert_eq!(default_model.actions[0].badge, "⌘↩");
        assert_eq!(default_model.actions[1].badge, "⇧⌘↩");

        let mut custom = Keybindings::default();
        custom.set("lab.apply", &["F8"]).unwrap();
        custom.set("lab.walk", &[]).unwrap();
        let custom_model =
            LabCardModel::from_phase_with_focus_and_keys(&phase, None, &custom).unwrap();
        assert_eq!(custom_model.actions[0].badge, "F8");
        assert_eq!(custom_model.actions[1].badge, "");
    }

    #[test]
    fn trim_proposal_card_copy_is_concise_and_singular_aware() {
        // 0 words removed
        let zero = LabPhase::Proposal(LabProposal::new(
            LabKind::Trim(TrimLevel::Slight),
            None,
            Vec::new(),
            "One two three.".into(),
        ));
        let card0 = LabCardModel::from_phase(&zero).unwrap();
        assert_eq!(card0.state_text, "0 words removed");
        assert!(card0.hint_text.is_empty());
        assert_eq!(
            card0.actions.iter().map(|a| a.label).collect::<Vec<_>>(),
            vec!["Accept all", "Step through", "Cancel"]
        );
        assert_eq!(card0.actions[0].badge, "⌘↩");
        assert_eq!(card0.actions[1].badge, "⇧⌘↩");
        assert_eq!(card0.actions[2].badge, "Esc");

        // 1 word removed (singular)
        let one = LabPhase::Proposal(LabProposal::new(
            LabKind::Trim(TrimLevel::Tighten),
            None,
            vec![Suggestion {
                range: 0..4,
                replacement: String::new(),
                reason: String::new(),
            }],
            "One two three.".into(),
        ));
        let card1 = LabCardModel::from_phase(&one).unwrap();
        assert_eq!(card1.state_text, "1 word removed");
        assert!(card1.hint_text.is_empty());

        // Plural words removed
        let many = LabPhase::Proposal(LabProposal::new(
            LabKind::Trim(TrimLevel::Tighten),
            None,
            vec![Suggestion {
                range: 0..8,
                replacement: String::new(),
                reason: String::new(),
            }],
            "One two three four.".into(),
        ));
        let card2 = LabCardModel::from_phase(&many).unwrap();
        assert_eq!(card2.state_text, "2 words removed");
        assert!(card2.hint_text.is_empty());
    }

    #[test]
    fn running_card_is_strictly_split_from_ready_state() {
        let bindings = Keybindings::default();
        for (kind, expected_title) in [
            (LabKind::Long, "Long sentences"),
            (LabKind::Typos, "Fix typos"),
            (LabKind::Weak, "Weak sentences"),
            (LabKind::Trim(TrimLevel::Tighten), "Tighten 20%"),
        ] {
            let phase = LabPhase::Reading { kind, scope: None };

            // Before 2s: no elapsed timer, no premature hint, only Stop [Esc].
            let early = LabCardModel::from_phase_with_reading(
                &phase,
                None,
                &bindings,
                &LabReadingStatus {
                    model: None,
                    elapsed_secs: 1,
                },
            )
            .unwrap();
            assert_eq!(early.phase, LabCardPhase::Reading);
            assert_eq!(early.name, expected_title);
            assert_eq!(early.state_text, "Analyzing");
            assert!(!early.state_text.contains("Reading"));
            assert_eq!(early.elapsed_label, None);
            assert!(
                early.hint_text.is_empty(),
                "running card must never show premature hint"
            );
            let labels: Vec<_> = early.actions.iter().map(|a| a.label).collect();
            assert_eq!(labels, vec!["Stop"]);
            assert_eq!(early.actions[0].badge, "Esc");
            assert_eq!(early.actions[0].action, CardActionKind::Dismiss);

            // At >= 2s with model: shows model name and elapsed seconds.
            let local = LabCardModel::from_phase_with_reading(
                &phase,
                None,
                &bindings,
                &LabReadingStatus {
                    model: Some("qwen3.5:27b".into()),
                    elapsed_secs: 4,
                },
            )
            .unwrap();
            assert_eq!(local.state_text, "Analyzing with qwen3.5:27b");
            assert_eq!(local.elapsed_label.as_deref(), Some("4s"));
            assert!(local.hint_text.is_empty());
            assert_eq!(
                local.actions.iter().map(|a| a.label).collect::<Vec<_>>(),
                vec!["Stop"]
            );
        }
    }

    #[test]
    fn trim_walk_uses_single_contextual_toggle_and_omits_cancel() {
        let mut phase = LabPhase::Proposal(LabProposal::new(
            LabKind::Trim(TrimLevel::Tighten),
            None,
            vec![
                Suggestion {
                    range: 0..5,
                    replacement: String::new(),
                    reason: String::new(),
                },
                Suggestion {
                    range: 6..11,
                    replacement: String::new(),
                    reason: String::new(),
                },
            ],
            "alpha beta gamma".into(),
        ));
        phase.walk();

        // Focused item is Proposed (cut/faded) -> single Revive [R] button, no Ghost, no Cancel.
        let cut_card = LabCardModel::from_phase(&phase).unwrap();
        let cut_labels: Vec<_> = cut_card.actions.iter().map(|a| a.label).collect();
        assert_eq!(cut_labels, vec!["Revive", "Prev", "Next", "Done"]);
        assert_eq!(cut_card.actions[0].badge, "R");
        assert_eq!(
            cut_card.actions[0].action,
            CardActionKind::Step(WalkCommand::ToggleTrim)
        );
        assert!(!cut_labels.contains(&"Cancel"));

        // Toggling revives in place -> button flips to Ghost [G].
        phase.choose(WalkCommand::ToggleTrim);
        assert_eq!(phase.step(), Some((1, 2)));
        let revived_card = LabCardModel::from_phase(&phase).unwrap();
        let revived_labels: Vec<_> = revived_card.actions.iter().map(|a| a.label).collect();
        assert_eq!(revived_labels, vec!["Ghost", "Prev", "Next", "Done"]);
        assert_eq!(revived_card.actions[0].badge, "G");
        assert_eq!(
            revived_card.actions[0].action,
            CardActionKind::Step(WalkCommand::ToggleTrim)
        );
        assert!(!revived_labels.contains(&"Cancel"));

        // Toggling again returns it to Proposed -> button flips back to Revive [R].
        phase.choose(WalkCommand::ToggleTrim);
        let back_card = LabCardModel::from_phase(&phase).unwrap();
        assert_eq!(
            back_card
                .actions
                .iter()
                .map(|a| a.label)
                .collect::<Vec<_>>(),
            vec!["Revive", "Prev", "Next", "Done"]
        );
    }
}
