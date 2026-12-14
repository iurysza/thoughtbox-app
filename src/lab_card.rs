//! Lab card view model, snapshots, and offline pass runner (`report()` in `lab.ts`).

use std::ops::Range;

use crate::design::keycap;
use crate::lab::{
    LabFamily, LabKind, LabMenu, LabMenuZone, LabPhase, LabScopeChoice, Suggestion, WalkCommand,
    pass_hint, walk_hint,
};
use crate::prefs::Keybindings;
use crate::studio;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum LabCardPhase {
    Reading,
    Proposal,
    Walking,
    Failed,
}

/// One card button: label plus key badge.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct CardAction {
    pub label: &'static str,
    pub badge: String,
    pub action: CardActionKind,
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
    }
}

const ESC: &str = "Esc";

fn percent_change(before: usize, after: usize) -> i64 {
    if before == 0 {
        return 0;
    }
    let p = ((after as f64 - before as f64) / before as f64 * 100.0).round() as i64;
    if p == 0 { 0 } else { p }
}

impl LabCardModel {
    pub fn from_phase(phase: &LabPhase) -> Option<Self> {
        Self::from_phase_with_focus_and_keys(phase, None, &Keybindings::default())
    }

    pub fn from_phase_with_focus(phase: &LabPhase, focused_item: Option<usize>) -> Option<Self> {
        Self::from_phase_with_focus_and_keys(phase, focused_item, &Keybindings::default())
    }

    pub fn from_phase_with_focus_and_keys(
        phase: &LabPhase,
        focused_item: Option<usize>,
        bindings: &Keybindings,
    ) -> Option<Self> {
        let apply_badge = keycap::display_primary_chord(bindings, "lab.apply").unwrap_or_default();
        let walk_badge = keycap::display_primary_chord(bindings, "lab.walk").unwrap_or_default();
        let kind = phase.kind()?;
        let family = kind.family();
        let name = kind.label().to_string();
        let hint = pass_hint(kind).to_string();
        let model = |card_phase,
                     state_text: String,
                     hint_text: String,
                     highlight_hint: bool,
                     actions,
                     scoped| {
            Some(Self {
                phase: card_phase,
                kind,
                name: name.clone(),
                state_text,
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
                let actions = match family {
                    LabFamily::Trim => vec![
                        act("Ghost all", &apply_badge, CardActionKind::ApplyAll),
                        act("Cancel", ESC, CardActionKind::Dismiss),
                    ],
                    _ => vec![act("Done", ESC, CardActionKind::Dismiss)],
                };
                model(
                    LabCardPhase::Reading,
                    "Reading\u{2026}".into(),
                    hint,
                    false,
                    actions,
                    scope.is_some(),
                )
            }
            LabPhase::Failed { reason, .. } => model(
                LabCardPhase::Failed,
                String::new(),
                reason.clone(),
                false,
                vec![act("Done", ESC, CardActionKind::Dismiss)],
                false,
            ),
            LabPhase::Proposal(p) => {
                let (state, actions) = match family {
                    LabFamily::Trim => {
                        let (before, after) = p.trim_counts();
                        let pct = percent_change(before, after)
                            .to_string()
                            .replace('-', "\u{2212}");
                        (
                            format!("{before} \u{2192} {after} words \u{b7} {pct}%"),
                            vec![
                                act("Ghost all", &apply_badge, CardActionKind::ApplyAll),
                                act("Walk through", &walk_badge, CardActionKind::Walk),
                                act("Cancel", ESC, CardActionKind::Dismiss),
                            ],
                        )
                    }
                    LabFamily::Typos => (
                        format!("{} found", p.items.len()),
                        vec![
                            act("Fix all", &apply_badge, CardActionKind::ApplyAll),
                            act("Walk through", &walk_badge, CardActionKind::Walk),
                            act("Done", ESC, CardActionKind::Dismiss),
                        ],
                    ),
                    LabFamily::Marks => (
                        format!("{} marked", p.items.len()),
                        vec![
                            act("Walk through", &walk_badge, CardActionKind::Walk),
                            act("Next", "N", CardActionKind::Walk),
                            act("Done", ESC, CardActionKind::Dismiss),
                        ],
                    ),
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
                    state,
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
                                act("Fix", "F", CardActionKind::Step(WalkCommand::Fix)),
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
                        (
                            line,
                            lit,
                            vec![
                                act("Ghost", "G", CardActionKind::Step(WalkCommand::Ghost)),
                                act("Revive", "R", CardActionKind::Step(WalkCommand::Revive)),
                                act("Prev", "P", CardActionKind::Step(WalkCommand::Prev)),
                                act("Next", "N", CardActionKind::Step(WalkCommand::Next)),
                                act("Done", ESC, CardActionKind::Summarize),
                            ],
                        )
                    }
                };
                model(
                    LabCardPhase::Walking,
                    format!("{pos} of {total}"),
                    hint_text,
                    highlight,
                    actions,
                    proposal.scope.is_some(),
                )
            }
        }
    }

    /// Card width: wide enough for crisp, single-row buttons across all pass types.
    pub fn width(&self) -> f32 {
        match (self.kind.family(), self.phase) {
            (LabFamily::Trim, LabCardPhase::Proposal) => {
                (601.5 + 7.0 * (self.name.chars().count() as f32 - 11.0)).max(560.0)
            }
            (LabFamily::Trim, LabCardPhase::Walking) => 630.0,
            (LabFamily::Typos, LabCardPhase::Walking) => 590.0,
            (LabFamily::Marks, LabCardPhase::Walking) => 560.0,
            (_, LabCardPhase::Proposal) => 560.0,
            _ => 0.0,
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
}
