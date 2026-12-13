//! Pure Lab model (`web/src/features/lab.ts`, `web/src/keys/lab.ts`).
//!
//! The Lab has two independent parts: the passive menu (`LabMenu`, opened by `Cmd+K`) and the
//! pass (`LabPhase`: reading, proposal, walking or failed). Every transition here is a pure
//! function over plain data; the window shell performs the side effects (AI request, ghosting,
//! applying fixes) that a transition asks for.

use std::ops::Range;

pub use crate::lab_scan::*;
use crate::studio;
pub use crate::studio::Suggestion;

/// Minimum selection words for a scoped Lab pass (`studio::SCOPED_LAB_MIN_WORDS`).
pub const LAB_MIN_WORDS: usize = studio::SCOPED_LAB_MIN_WORDS;

/// Guide row label (`lab.ts` menu, first row).
pub const GUIDE_LABEL: &str = "The Lab guide…";
/// Note shown beside the guide row.
pub const GUIDE_NOTE: &str = "Overview";
/// The guide card's Trim entry (`TRIMS_ABOUT`, `lab.ts:197`).
pub const TRIMS_ABOUT: &str = "Fades passages to cut roughly 10%, 20%, 30%, or 50%. Click faded text to revive, or Ghost all to apply.";
/// The guide card's closing callout (`GUIDE_NOTE`, `lab.ts:198`).
pub const GUIDE_CALLOUT: &str =
    "Never rewrites your prose. Marks and trims only; typo fixes ask first.";

/// The guide card's sections in order: `(title, [(label, about)])` (`lab.ts:573-615`).
pub fn guide_sections() -> Vec<(&'static str, Vec<(String, &'static str)>)> {
    let ideas = |marks: bool| {
        LabKind::IDEAS
            .into_iter()
            .filter(|k| (k.family() == LabFamily::Marks) == marks)
            .map(|k| (k.label().to_string(), k.about()))
            .collect()
    };
    let trims = format!(
        "{} to {}",
        TrimLevel::Slight.label(),
        TrimLevel::Half.label()
    );
    vec![
        ("Proofread", ideas(false)),
        ("Mark", ideas(true)),
        ("Trim", vec![(trims, TRIMS_ABOUT)]),
    ]
}

/// Trim strength (`web/src/ai/prompts.ts` `TRIM_LEVELS`).
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum TrimLevel {
    Slight,
    Tighten,
    Sharper,
    Half,
}

impl TrimLevel {
    pub const ALL: [TrimLevel; 4] = [Self::Slight, Self::Tighten, Self::Sharper, Self::Half];

    pub const fn label(self) -> &'static str {
        match self {
            Self::Slight => "Slight trim",
            Self::Tighten => "Tighten more",
            Self::Sharper => "Even sharper",
            Self::Half => "Cut in half",
        }
    }

    pub const fn percent(self) -> u32 {
        match self {
            Self::Slight => 10,
            Self::Tighten => 20,
            Self::Sharper => 30,
            Self::Half => 50,
        }
    }

    /// Closest level for a legacy trim percentage.
    pub fn from_percent(percent: u32) -> Self {
        Self::ALL
            .into_iter()
            .min_by_key(|l| l.percent().abs_diff(percent))
            .unwrap_or(Self::Slight)
    }

    /// Index of this level in the menu's level strip (0 is "Original").
    pub fn menu_index(self) -> usize {
        Self::ALL
            .iter()
            .position(|l| *l == self)
            .map_or(0, |i| i + 1)
    }
}

/// What a Lab pass looks for (`LAB_KINDS`).
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum LabKind {
    Typos,
    Weak,
    Long,
    Convoluted,
    Tone,
    Filler,
    Trim(TrimLevel),
}

/// How a pass presents its items (`family()` in `lab.ts`).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum LabFamily {
    Trim,
    Typos,
    Marks,
}

impl LabKind {
    /// The six idea rows, in menu order (`IDEAS`).
    pub const IDEAS: [LabKind; 6] = [
        Self::Typos,
        Self::Weak,
        Self::Long,
        Self::Convoluted,
        Self::Tone,
        Self::Filler,
    ];

    pub const fn label(self) -> &'static str {
        match self {
            Self::Typos => "Fix punctuation and typos",
            Self::Weak => "Mark the weakest sentences",
            Self::Long => "Mark sentences that run long",
            Self::Convoluted => "Mark convoluted sentences",
            Self::Tone => "Mark words that don\u{2019}t fit the tone",
            Self::Filler => "Mark hedges and filler",
            Self::Trim(level) => level.label(),
        }
    }

    /// Id used by `studio` and by AI prompts.
    pub const fn id(self) -> &'static str {
        match self {
            Self::Typos => "typos",
            Self::Weak => "weak",
            Self::Long => "long",
            Self::Convoluted => "convoluted",
            Self::Tone => "tone",
            Self::Filler => "filler",
            Self::Trim(_) => "trim",
        }
    }

    pub const fn family(self) -> LabFamily {
        match self {
            Self::Trim(_) => LabFamily::Trim,
            Self::Typos => LabFamily::Typos,
            Self::Weak | Self::Long | Self::Convoluted | Self::Tone | Self::Filler => {
                LabFamily::Marks
            }
        }
    }

    /// The idea's line in The Lab guide card (`IDEAS[].about`, `lab.ts:187-194`).
    pub const fn about(self) -> &'static str {
        match self {
            Self::Typos => {
                "Catches misspellings, repeated words, and punctuation slips. Review each fix before applying."
            }
            Self::Weak => "Flags low-value or repetitive sentences.",
            Self::Long => "Flags dense sentences where readers may lose the thread.",
            Self::Convoluted => "Flags tangled phrasing that hides a simple point.",
            Self::Tone => "Flags words stiffer or more casual than the surrounding text.",
            Self::Filler => "Flags softeners and padding that add no meaning.",
            Self::Trim(_) => TRIMS_ABOUT,
        }
    }

    /// Parses a CLI / command id (`trim`, `typos`, `filler`, ...).
    pub fn parse(id: &str, level: TrimLevel) -> Option<Self> {
        match id.trim().to_ascii_lowercase().as_str() {
            "trim" => Some(Self::Trim(level)),
            "typos" | "typo" => Some(Self::Typos),
            "weak" => Some(Self::Weak),
            "long" => Some(Self::Long),
            "convoluted" => Some(Self::Convoluted),
            "tone" => Some(Self::Tone),
            "filler" | "hedges" => Some(Self::Filler),
            _ => None,
        }
    }
}

/// Card hint for a family (`HINTS`).
pub const fn family_hint(family: LabFamily) -> &'static str {
    match family {
        LabFamily::Trim => "Faded words will be ghosted. Click a passage to revive it.",
        LabFamily::Typos => "Hover a mark to see the fix. Click to keep the original.",
        LabFamily::Marks => "Hover a mark to see why. Click to dismiss.",
    }
}

/// Outcome text when a pass finds nothing (`NOTHING`).
pub const fn nothing_found(family: LabFamily) -> &'static str {
    match family {
        LabFamily::Trim => "Nothing to cut.",
        LabFamily::Typos => "No typos or punctuation slips found.",
        LabFamily::Marks => "Nothing to mark.",
    }
}

// ---------------------------------------------------------------------------
// Menu
// ---------------------------------------------------------------------------

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum LabMenuZone {
    Row,
    Level,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum LabScopeChoice {
    Selection,
    WholePiece,
}

/// Scope bar state. The bar exists only while the editor has a selection.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum MenuScope {
    NoSelection,
    Ineligible {
        words: usize,
    },
    Eligible {
        range: Range<usize>,
        words: usize,
        choice: LabScopeChoice,
    },
}

impl MenuScope {
    pub fn from_selection(text: &str, selection: Range<usize>) -> Self {
        if selection.is_empty() {
            return Self::NoSelection;
        }
        let words = studio::selection_words(text, selection.clone());
        if words >= LAB_MIN_WORDS {
            Self::Eligible {
                range: selection,
                words,
                choice: LabScopeChoice::Selection,
            }
        } else {
            Self::Ineligible { words }
        }
    }

    /// The range a run should be scoped to, if any.
    pub fn chosen_range(&self) -> Option<Range<usize>> {
        match self {
            Self::Eligible {
                range,
                choice: LabScopeChoice::Selection,
                ..
            } => Some(range.clone()),
            _ => None,
        }
    }

    pub fn choice(&self) -> Option<LabScopeChoice> {
        match self {
            Self::Eligible { choice, .. } => Some(*choice),
            _ => None,
        }
    }

    /// `"Selection · N words"` (or `N/MIN` when too short), `None` without a selection.
    pub fn selection_label(&self) -> Option<String> {
        match self {
            Self::NoSelection => None,
            Self::Ineligible { words } => Some(format!(
                "Selection · {words}/{LAB_MIN_WORDS} word{}",
                plural(LAB_MIN_WORDS)
            )),
            Self::Eligible { words, .. } => {
                Some(format!("Selection · {words} word{}", plural(*words)))
            }
        }
    }

    pub fn note(&self) -> Option<String> {
        match self {
            Self::NoSelection => None,
            Self::Ineligible { .. } => Some(format!("Selection needs {LAB_MIN_WORDS}+ words")),
            Self::Eligible { .. } => Some("\u{2190} \u{2192} switch".to_string()),
        }
    }
}

const fn plural(n: usize) -> &'static str {
    if n == 1 { "" } else { "s" }
}

/// What a menu row or level runs.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum MenuChoice {
    Guide,
    Idea(LabKind),
    Original,
    Trim(TrimLevel),
}

/// Passive Lab menu (`keys/lab.ts` `LabMenuState`).
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct LabMenu {
    pub zone: LabMenuZone,
    pub index: usize,
    pub pending_level: usize,
    pub scope: MenuScope,
    /// Editor selection to restore when the menu closes.
    pub restore: Range<usize>,
}

/// Classified menu key (`classifyLabMenuKey`).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum LabMenuKey {
    Pass,
    Close,
    Row(isize),
    Level(isize),
    Scope(LabScopeChoice),
    Run,
    Block,
}

/// Commands that keep working while the menu is open (`NATIVE_PASS` plus the palette).
pub const MENU_PASS_COMMANDS: [&str; 7] = [
    "new", "close", "settings", "minimize", "quit", "hide", "palette",
];

pub const MENU_ROW_COUNT: usize = 1 + LabKind::IDEAS.len();
pub const MENU_LEVEL_COUNT: usize = 1 + TrimLevel::ALL.len();

fn wrap(value: isize, count: usize) -> usize {
    let c = count as isize;
    (((value % c) + c) % c) as usize
}

impl LabMenu {
    pub fn open(pending_level: usize, scope: MenuScope, restore: Range<usize>) -> Self {
        Self {
            zone: LabMenuZone::Row,
            index: 0,
            pending_level,
            scope,
            restore,
        }
    }

    pub fn row_labels() -> Vec<String> {
        std::iter::once(GUIDE_LABEL.to_string())
            .chain(LabKind::IDEAS.iter().map(|k| k.label().to_string()))
            .collect()
    }

    pub fn level_labels() -> Vec<String> {
        std::iter::once("Original".to_string())
            .chain(TrimLevel::ALL.iter().map(|l| l.label().to_string()))
            .collect()
    }

    pub fn move_row(&mut self, delta: isize) {
        self.index = match self.zone {
            LabMenuZone::Level if delta < 0 => MENU_ROW_COUNT - 1,
            LabMenuZone::Level => 0,
            LabMenuZone::Row => wrap(self.index as isize + delta, MENU_ROW_COUNT),
        };
        self.zone = LabMenuZone::Row;
    }

    pub fn move_level(&mut self, delta: isize) {
        let base = match self.zone {
            LabMenuZone::Level => self.index,
            LabMenuZone::Row => self.pending_level,
        };
        self.zone = LabMenuZone::Level;
        self.index = wrap(base as isize + delta, MENU_LEVEL_COUNT);
    }

    pub fn hover_row(&mut self, row: usize) {
        self.zone = LabMenuZone::Row;
        self.index = row.min(MENU_ROW_COUNT - 1);
    }

    pub fn hover_level(&mut self, level: usize) {
        self.zone = LabMenuZone::Level;
        self.index = level.min(MENU_LEVEL_COUNT - 1);
    }

    pub fn set_scope(&mut self, next: LabScopeChoice) {
        if let MenuScope::Eligible { choice, .. } = &mut self.scope {
            *choice = next;
        }
    }

    pub fn can_toggle_scope(&self) -> bool {
        matches!(self.scope, MenuScope::Eligible { .. })
    }

    pub fn current_choice(&self) -> MenuChoice {
        match self.zone {
            LabMenuZone::Level => match self.index.checked_sub(1) {
                Some(i) => TrimLevel::ALL
                    .get(i)
                    .copied()
                    .map_or(MenuChoice::Original, MenuChoice::Trim),
                None => MenuChoice::Original,
            },
            LabMenuZone::Row => match self.index.checked_sub(1) {
                Some(i) => LabKind::IDEAS
                    .get(i)
                    .copied()
                    .map_or(MenuChoice::Guide, MenuChoice::Idea),
                None => MenuChoice::Guide,
            },
        }
    }

    /// Classifies a chord (`Cmd+K`, `Down`, `Ctrl+J`, ...) given the command it maps to.
    pub fn classify(&self, chord: &str, command: Option<&str>) -> LabMenuKey {
        match chord {
            "Escape" => LabMenuKey::Close,
            "Down" | "Ctrl+J" => LabMenuKey::Row(1),
            "Up" | "Ctrl+K" => LabMenuKey::Row(-1),
            "Tab" => LabMenuKey::Level(1),
            "Shift+Tab" => LabMenuKey::Level(-1),
            "Left" if self.can_toggle_scope() => LabMenuKey::Scope(LabScopeChoice::Selection),
            "Right" if self.can_toggle_scope() => LabMenuKey::Scope(LabScopeChoice::WholePiece),
            "Return" => LabMenuKey::Run,
            _ => match command {
                Some("lab") => LabMenuKey::Close,
                Some(cmd) if MENU_PASS_COMMANDS.contains(&cmd) => LabMenuKey::Pass,
                _ => LabMenuKey::Block,
            },
        }
    }
}

// ---------------------------------------------------------------------------
// Pass
// ---------------------------------------------------------------------------

/// A trim cut's decision (`pass.kept` / `pass.ghosted`).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum CutDecision {
    /// Faded, will be ghosted by Ghost all.
    Proposed,
    Ghost,
    Revived,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct LabItem {
    pub suggestion: Suggestion,
    pub decision: CutDecision,
}

/// What a pass has found, about the text as it was when the pass was asked for.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct LabProposal {
    pub kind: LabKind,
    pub scope: Option<Range<usize>>,
    pub items: Vec<LabItem>,
    /// Count of items when the walk started (typos `order.length`).
    pub order_len: usize,
    /// Plain text the items refer to; any other edit puts the pass away.
    pub text: String,
}

impl LabProposal {
    pub fn new(
        kind: LabKind,
        scope: Option<Range<usize>>,
        suggestions: Vec<Suggestion>,
        text: String,
    ) -> Self {
        let items: Vec<LabItem> = suggestions
            .into_iter()
            .map(|suggestion| LabItem {
                suggestion,
                decision: CutDecision::Proposed,
            })
            .collect();
        Self {
            kind,
            scope,
            order_len: items.len(),
            items,
            text,
        }
    }

    pub fn suggestions(&self) -> Vec<Suggestion> {
        self.items.iter().map(|i| i.suggestion.clone()).collect()
    }

    /// Words before and after the proposed cuts (`counts()` in `lab.ts`).
    pub fn trim_counts(&self) -> (usize, usize) {
        let before = match &self.scope {
            Some(r) => studio::selection_words(&self.text, r.clone()),
            None => studio::count_words(&self.text),
        };
        let cut: usize = self
            .items
            .iter()
            .filter(|i| i.decision != CutDecision::Revived)
            .filter_map(|i| self.text.get(i.suggestion.range.clone()))
            .map(studio::count_words)
            .sum();
        (before, before.saturating_sub(cut))
    }

    /// Item whose range holds `offset`.
    pub fn item_at(&self, offset: usize) -> Option<usize> {
        self.items.iter().position(|i| {
            i.suggestion.range.start <= offset
                && offset < i.suggestion.range.end.max(i.suggestion.range.start + 1)
        })
    }

    /// Ranges a Ghost all would ghost.
    pub fn ghost_ranges(&self) -> Vec<Range<usize>> {
        self.items
            .iter()
            .filter(|i| i.decision != CutDecision::Revived)
            .map(|i| i.suggestion.range.clone())
            .collect()
    }

    /// Drops item `idx` after its edit landed, shifting later ranges by the length change.
    pub fn drop_item(&mut self, idx: usize, applied: Option<(&Suggestion, String)>) {
        if idx >= self.items.len() {
            return;
        }
        let removed = self.items.remove(idx);
        if let Some((sug, new_text)) = applied {
            let old_len = sug.range.len() as isize;
            let delta = sug.replacement.len() as isize - old_len;
            for item in &mut self.items {
                if item.suggestion.range.start >= removed.suggestion.range.end {
                    let r = &mut item.suggestion.range;
                    r.start = (r.start as isize + delta).max(0) as usize;
                    r.end = (r.end as isize + delta).max(0) as usize;
                }
            }
            if let Some(scope) = &mut self.scope {
                scope.end = (scope.end as isize + delta).max(scope.start as isize) as usize;
            }
            self.text = new_text;
        }
    }
}

/// The Lab pass state machine (`pass.mode`).
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub enum LabPhase {
    #[default]
    Closed,
    Reading {
        kind: LabKind,
        scope: Option<Range<usize>>,
    },
    Proposal(LabProposal),
    Walking {
        proposal: LabProposal,
        step: usize,
    },
    Failed {
        kind: LabKind,
        reason: String,
    },
}

/// Side effect a pass transition asks the shell to carry out.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum LabEffect {
    None,
    /// Ghost these ranges in the document (Ghost all / last walk decision).
    Ghost(Vec<Range<usize>>),
    /// Replace text (Fix all applies in reverse order).
    Apply(Vec<Suggestion>),
    /// Move the editor to show this range (walk step).
    Reveal(Range<usize>),
}

/// A walk-through or card command (`lab.ghost`, `lab.fix`, ...).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum WalkCommand {
    Ghost,
    Revive,
    Next,
    Cancel,
    Fix,
    Keep,
}

impl WalkCommand {
    pub fn from_key(key: &str, family: LabFamily) -> Option<Self> {
        match (family, key) {
            (LabFamily::Trim, "g") => Some(Self::Ghost),
            (LabFamily::Trim, "r") => Some(Self::Revive),
            (LabFamily::Trim, "n") => Some(Self::Next),
            (LabFamily::Trim, "c") => Some(Self::Cancel),
            (LabFamily::Typos, "f") => Some(Self::Fix),
            (LabFamily::Typos, "k") => Some(Self::Keep),
            _ => None,
        }
    }
}

impl LabPhase {
    pub fn is_open(&self) -> bool {
        !matches!(self, Self::Closed)
    }

    pub fn is_reading(&self) -> bool {
        matches!(self, Self::Reading { .. })
    }

    pub fn kind(&self) -> Option<LabKind> {
        match self {
            Self::Closed => None,
            Self::Reading { kind, .. } | Self::Failed { kind, .. } => Some(*kind),
            Self::Proposal(p) | Self::Walking { proposal: p, .. } => Some(p.kind),
        }
    }

    pub fn proposal(&self) -> Option<&LabProposal> {
        match self {
            Self::Proposal(p) | Self::Walking { proposal: p, .. } => Some(p),
            _ => None,
        }
    }

    /// Menu level index reflecting the active trim (`pendingIndex`).
    pub fn pending_level(&self) -> usize {
        match self {
            Self::Failed { .. } => 0,
            _ => match self.kind() {
                Some(LabKind::Trim(level)) => level.menu_index(),
                _ => 0,
            },
        }
    }

    /// Delivers a finished reading; an empty result fails with the family's outcome.
    pub fn deliver(&mut self, suggestions: Vec<Suggestion>, text: String) {
        let Self::Reading { kind, scope } = self else {
            return;
        };
        let (kind, scope) = (*kind, scope.clone());
        *self = if suggestions.is_empty() {
            Self::Failed {
                kind,
                reason: nothing_found(kind.family()).to_string(),
            }
        } else {
            Self::Proposal(LabProposal::new(kind, scope, suggestions, text))
        };
    }

    /// `Esc`: walking summarizes back to the proposal; anything else puts the pass away.
    pub fn escape(&mut self) {
        *self = match std::mem::take(self) {
            Self::Walking { proposal, .. } => Self::Proposal(proposal),
            _ => Self::Closed,
        };
    }

    /// Ghost all / Fix all (`makeCuts` / `fixAll`).
    pub fn apply_all(&mut self) -> LabEffect {
        let Some(p) = self.proposal() else {
            return LabEffect::None;
        };
        let fx = match p.kind.family() {
            LabFamily::Trim => LabEffect::Ghost(p.ghost_ranges()),
            LabFamily::Typos => LabEffect::Apply(p.suggestions()),
            LabFamily::Marks => return LabEffect::None,
        };
        *self = Self::Closed;
        fx
    }

    /// Walk through (`walk()`): proposal → walking at step 0.
    pub fn walk(&mut self) -> LabEffect {
        let Self::Proposal(p) = self else {
            return LabEffect::None;
        };
        if p.items.is_empty() || p.kind.family() == LabFamily::Marks {
            return LabEffect::None;
        }
        let mut proposal = p.clone();
        proposal.order_len = proposal.items.len();
        let first = proposal.items[0].suggestion.range.clone();
        *self = Self::Walking { proposal, step: 0 };
        LabEffect::Reveal(first)
    }

    /// Current walk step as `(position, total)` for the card (1-based position).
    pub fn step(&self) -> Option<(usize, usize)> {
        let Self::Walking { proposal, step } = self else {
            return None;
        };
        Some(match proposal.kind.family() {
            LabFamily::Typos => (
                proposal.order_len - proposal.items.len() + step + 1,
                proposal.order_len,
            ),
            _ => (step + 1, proposal.items.len()),
        })
    }

    /// Trim walk decisions (`choose()`).
    pub fn choose(&mut self, cmd: WalkCommand) -> LabEffect {
        let Self::Walking { proposal, step } = self else {
            return LabEffect::None;
        };
        if proposal.kind.family() != LabFamily::Trim {
            return LabEffect::None;
        }
        if cmd == WalkCommand::Cancel {
            *self = Self::Closed;
            return LabEffect::None;
        }
        let Some(item) = proposal.items.get_mut(*step) else {
            return LabEffect::None;
        };
        match cmd {
            WalkCommand::Ghost => item.decision = CutDecision::Ghost,
            WalkCommand::Revive => item.decision = CutDecision::Revived,
            _ => {}
        }
        if *step + 1 < proposal.items.len() {
            *step += 1;
            return LabEffect::Reveal(proposal.items[*step].suggestion.range.clone());
        }
        let all_decided = proposal
            .items
            .iter()
            .all(|i| i.decision != CutDecision::Proposed);
        if all_decided {
            let ranges = proposal.ghost_ranges();
            *self = Self::Closed;
            LabEffect::Ghost(ranges)
        } else {
            let p = proposal.clone();
            *self = Self::Proposal(p);
            LabEffect::None
        }
    }

    /// Typo walk decision (`decide()`): returns the fix to apply when fixing.
    pub fn decide(&mut self, cmd: WalkCommand) -> LabEffect {
        let Self::Walking { proposal, step } = self else {
            return LabEffect::None;
        };
        if proposal.kind.family() != LabFamily::Typos {
            return LabEffect::None;
        }
        let Some(item) = proposal.items.get(*step) else {
            return LabEffect::None;
        };
        match cmd {
            WalkCommand::Fix => LabEffect::Apply(vec![item.suggestion.clone()]),
            WalkCommand::Keep => {
                let idx = *step;
                self.drop_item(idx, None);
                self.reveal_current()
            }
            _ => LabEffect::None,
        }
    }

    /// Removes item `idx` (fixed, kept or dismissed) and settles the phase.
    pub fn drop_item(&mut self, idx: usize, applied: Option<(&Suggestion, String)>) {
        match self {
            Self::Proposal(p) => {
                p.drop_item(idx, applied);
                if p.items.is_empty() {
                    *self = Self::Closed;
                }
            }
            Self::Walking { proposal, step } => {
                proposal.drop_item(idx, applied);
                if proposal.items.is_empty() {
                    *self = Self::Closed;
                } else if *step >= proposal.items.len() {
                    let p = proposal.clone();
                    *self = Self::Proposal(p);
                }
            }
            _ => {}
        }
    }

    fn reveal_current(&self) -> LabEffect {
        match self {
            Self::Walking { proposal, step } => {
                proposal.items.get(*step).map_or(LabEffect::None, |i| {
                    LabEffect::Reveal(i.suggestion.range.clone())
                })
            }
            _ => LabEffect::None,
        }
    }

    pub fn current_reveal(&self) -> LabEffect {
        self.reveal_current()
    }

    /// Click on a passage in proposal mode: trim toggles revive, typos keep the original,
    /// marks dismiss.
    pub fn click(&mut self, offset: usize) -> bool {
        let Self::Proposal(p) = self else {
            return false;
        };
        let Some(idx) = p.item_at(offset) else {
            return false;
        };
        match p.kind.family() {
            LabFamily::Trim => {
                let item = &mut p.items[idx];
                item.decision = match item.decision {
                    CutDecision::Revived => CutDecision::Proposed,
                    _ => CutDecision::Revived,
                };
            }
            LabFamily::Typos | LabFamily::Marks => self.drop_item(idx, None),
        }
        true
    }

    /// Whether `text` is still the text the pass is about.
    pub fn still_matches(&self, text: &str) -> bool {
        match self.proposal() {
            Some(p) => p.text == text,
            None => true,
        }
    }
}

// ---------------------------------------------------------------------------
// Card view model
// ---------------------------------------------------------------------------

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
    pub badge: &'static str,
    pub action: CardActionKind,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum CardActionKind {
    ApplyAll,
    Walk,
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
    pub actions: Vec<CardAction>,
    pub step: Option<(usize, usize)>,
    pub scoped: bool,
}

const fn act(label: &'static str, badge: &'static str, action: CardActionKind) -> CardAction {
    CardAction {
        label,
        badge,
        action,
    }
}

const ESC: &str = "Esc";
const APPLY: &str = "\u{2318}\u{21b5}";
const WALK: &str = "\u{21e7}\u{2318}\u{21b5}";

fn percent_change(before: usize, after: usize) -> i64 {
    if before == 0 {
        return 0;
    }
    let p = ((after as f64 - before as f64) / before as f64 * 100.0).round() as i64;
    if p == 0 { 0 } else { p }
}

impl LabCardModel {
    pub fn from_phase(phase: &LabPhase) -> Option<Self> {
        let kind = phase.kind()?;
        let family = kind.family();
        let name = kind.label().to_string();
        let hint = family_hint(family).to_string();
        let model = |card_phase, state_text: String, hint_text: String, actions, scoped| {
            Some(Self {
                phase: card_phase,
                kind,
                name: name.clone(),
                state_text,
                hint_text,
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
                        act("Ghost all", APPLY, CardActionKind::ApplyAll),
                        act("Cancel", ESC, CardActionKind::Dismiss),
                    ],
                    _ => vec![act("Done", ESC, CardActionKind::Dismiss)],
                };
                model(
                    LabCardPhase::Reading,
                    "Reading\u{2026}".into(),
                    hint,
                    actions,
                    scope.is_some(),
                )
            }
            LabPhase::Failed { reason, .. } => model(
                LabCardPhase::Failed,
                String::new(),
                reason.clone(),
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
                                act("Ghost all", APPLY, CardActionKind::ApplyAll),
                                act("Walk through", WALK, CardActionKind::Walk),
                                act("Cancel", ESC, CardActionKind::Dismiss),
                            ],
                        )
                    }
                    LabFamily::Typos => (
                        format!("{} found", p.items.len()),
                        vec![
                            act("Fix all", APPLY, CardActionKind::ApplyAll),
                            act("Walk through", WALK, CardActionKind::Walk),
                            act("Done", ESC, CardActionKind::Dismiss),
                        ],
                    ),
                    LabFamily::Marks => (
                        format!("{} marked", p.items.len()),
                        vec![act("Done", ESC, CardActionKind::Dismiss)],
                    ),
                };
                model(
                    LabCardPhase::Proposal,
                    state,
                    hint,
                    actions,
                    p.scope.is_some(),
                )
            }
            LabPhase::Walking { proposal, step } => {
                let (pos, total) = phase.step().unwrap_or((step + 1, proposal.items.len()));
                let (hint_text, actions) = match family {
                    LabFamily::Typos => {
                        let line = proposal.items.get(*step).map_or(hint.clone(), |item| {
                            let under = proposal
                                .text
                                .get(item.suggestion.range.clone())
                                .unwrap_or_default();
                            let reason = if item.suggestion.reason.is_empty() {
                                String::new()
                            } else {
                                format!(" \u{b7} {}", item.suggestion.reason)
                            };
                            format!("{under} \u{2192} {}{reason}", item.suggestion.replacement)
                        });
                        (
                            line,
                            vec![
                                act("Fix", "f", CardActionKind::Step(WalkCommand::Fix)),
                                act("Keep", "k", CardActionKind::Step(WalkCommand::Keep)),
                                act("Stop", ESC, CardActionKind::Summarize),
                            ],
                        )
                    }
                    _ => (
                        hint,
                        vec![
                            act("Ghost", "g", CardActionKind::Step(WalkCommand::Ghost)),
                            act("Revive", "r", CardActionKind::Step(WalkCommand::Revive)),
                            act("Next", "n", CardActionKind::Step(WalkCommand::Next)),
                            act("Cancel", "c", CardActionKind::Step(WalkCommand::Cancel)),
                        ],
                    ),
                };
                model(
                    LabCardPhase::Walking,
                    format!("{pos} of {total}"),
                    hint_text,
                    actions,
                    proposal.scope.is_some(),
                )
            }
        }
    }

    /// Card width (`cardWidth()` for trim proposals, CSS default otherwise).
    pub fn width(&self) -> f32 {
        match (self.kind.family(), self.phase) {
            (LabFamily::Trim, LabCardPhase::Proposal | LabCardPhase::Walking) => {
                601.5 + 7.0 * (self.name.chars().count() as f32 - 11.0)
            }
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
