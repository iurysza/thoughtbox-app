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
pub const GUIDE_LABEL: &str = "Lens guide…";
/// Note shown beside the guide row.
pub const GUIDE_NOTE: &str = "Overview";
/// The guide card's Trim entry (`TRIMS_ABOUT`, `lab.ts:197`).
pub const TRIMS_ABOUT: &str = "Fades passages you can spare, from 10% to 50% of your draft. Click any faded passage to revive it, or select Accept all to apply.";
/// The guide card's closing callout (`GUIDE_NOTE`, `lab.ts:198`).
pub const GUIDE_CALLOUT: &str = "Lens never rewrites your prose. It only marks and trims, and every typo fix waits for your approval.";

/// The guide card's sections in order: `(title, [(label, about)])` (`lab.ts:573-615`).
pub fn guide_sections() -> Vec<(&'static str, Vec<(String, &'static str)>)> {
    let ideas = |marks: bool| {
        LabKind::IDEAS
            .into_iter()
            .filter(|k| (k.family() == LabFamily::Marks) == marks)
            .map(|k| (k.label().to_string(), k.about()))
            .collect()
    };
    let trims = TrimLevel::ALL
        .iter()
        .map(|l| l.label())
        .collect::<Vec<_>>()
        .join(" \u{b7} ");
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

    /// Concise title for the floating Lens analysis card.
    pub const fn short_label(self) -> &'static str {
        match self {
            Self::Slight => "Trim 10%",
            Self::Tighten => "Tighten 20%",
            Self::Sharper => "Sharper 30%",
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

    /// Concise pass title for the floating Lens analysis card.
    pub const fn short_label(self) -> &'static str {
        match self {
            Self::Typos => "Fix typos",
            Self::Weak => "Weak sentences",
            Self::Long => "Long sentences",
            Self::Convoluted => "Convoluted sentences",
            Self::Tone => "Tone mismatches",
            Self::Filler => "Hedges & filler",
            Self::Trim(level) => level.short_label(),
        }
    }

    /// Ready-state headline with count (e.g. `4 long sentences`, `3 typos found`, `Tighten 20%`).
    pub fn count_label(self, count: usize) -> String {
        match self {
            Self::Typos => format!("{count} typo{} found", plural(count)),
            Self::Weak => format!("{count} weak sentence{}", plural(count)),
            Self::Long => format!("{count} long sentence{}", plural(count)),
            Self::Convoluted => format!("{count} convoluted sentence{}", plural(count)),
            Self::Tone => format!(
                "{count} tone mismatch{}",
                if count == 1 { "" } else { "es" }
            ),
            Self::Filler => {
                if count == 1 {
                    "1 hedge or filler".into()
                } else {
                    format!("{count} hedges & filler")
                }
            }
            Self::Trim(level) => level.short_label().into(),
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
                "Catches misspellings, doubled words and punctuation slips. You review every fix before anything changes."
            }
            Self::Weak => {
                "Highlights sentences that repeat an earlier idea or carry little weight."
            }
            Self::Long => "Finds sprawling sentences where readers can lose the thread.",
            Self::Convoluted => "Shows where tangled phrasing gets in the way of a clear point.",
            Self::Tone => {
                "Spots words that read stiffer or more casual than the rest of the piece."
            }
            Self::Filler => "Calls out softeners and padding you can cut without losing meaning.",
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

/// Concise post-completion card hint for a family (`HINTS`).
pub const fn family_hint(family: LabFamily) -> &'static str {
    match family {
        LabFamily::Trim => "",
        LabFamily::Typos => "Hover a mark to preview.",
        LabFamily::Marks => "Hover a mark to inspect.",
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
/// Row highlighted when The Lab menu opens ("Fix punctuation and typos").
pub const DEFAULT_MENU_ROW: usize = 1;

fn wrap(value: isize, count: usize) -> usize {
    let c = count as isize;
    (((value % c) + c) % c) as usize
}

impl LabMenu {
    pub fn open(pending_level: usize, scope: MenuScope, restore: Range<usize>) -> Self {
        Self {
            zone: LabMenuZone::Row,
            index: DEFAULT_MENU_ROW,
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
        crate::input_router::InputRouter::lab_menu(self.can_toggle_scope(), chord, command)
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

    /// Item overlapped by `selection` (or holding `selection.start` when collapsed).
    pub fn item_for_selection(&self, selection: &Range<usize>) -> Option<usize> {
        if selection.is_empty() {
            self.item_at(selection.start)
        } else {
            self.items
                .iter()
                .position(|i| i.suggestion.range == *selection)
                .or_else(|| {
                    self.items.iter().position(|i| {
                        i.suggestion.range.start < selection.end
                            && selection.start < i.suggestion.range.end
                    })
                })
        }
    }

    /// Net words removed by Trim item `idx` (accounting for case-fix replacements).
    pub fn trim_cut_words(&self, idx: usize) -> Option<usize> {
        let item = self.items.get(idx)?;
        let before = self
            .text
            .get(item.suggestion.range.clone())
            .map_or(0, studio::count_words);
        let after = studio::count_words(&item.suggestion.replacement);
        Some(before.saturating_sub(after))
    }

    /// Factual word-delta status line for a Trim item on the bottom Lab card.
    pub fn trim_card_status(&self, idx: usize, proposal_focus: bool) -> Option<String> {
        let item = self.items.get(idx)?;
        let words = self.trim_cut_words(idx)?;
        let delta = (words > 0).then(|| format!("\u{2212}{words} word{}", plural(words)));
        Some(if proposal_focus {
            match item.decision {
                CutDecision::Revived => "Revived \u{b7} click to cut again".into(),
                CutDecision::Proposed | CutDecision::Ghost => match delta {
                    Some(d) => format!("Proposed cut \u{b7} {d} \u{b7} click to revive"),
                    None => "Proposed cut \u{b7} click to revive".into(),
                },
            }
        } else {
            match item.decision {
                CutDecision::Revived => "Revived \u{b7} kept in piece".into(),
                CutDecision::Ghost => match delta {
                    Some(d) => format!("Marked to ghost \u{b7} {d}"),
                    None => "Marked to ghost".into(),
                },
                CutDecision::Proposed => match delta {
                    Some(d) => format!("Proposed cut \u{b7} {d}"),
                    None => "Proposed cut".into(),
                },
            }
        })
    }

    /// Human-readable reason, metric, or fix preview for item `idx`.
    /// - Typos: `"<original> → <replacement>"` (plus `" · <reason>"` when non-tautological).
    /// - Long: deterministic word/clause metrics (`"42 words · 4 clauses"` or `"42 words"`).
    /// - Weak / Convoluted / Tone: cleaned reason, or `None` if empty/tautological.
    /// - Filler / Trim: `None`.
    pub fn item_reason(&self, idx: usize) -> Option<String> {
        let item = self.items.get(idx)?;
        match self.kind {
            LabKind::Typos => {
                let under = self
                    .text
                    .get(item.suggestion.range.clone())
                    .unwrap_or_default();
                let mut line = format!("{under} \u{2192} {}", item.suggestion.replacement);
                if let Some(reason) = clean_reason(LabKind::Typos, &item.suggestion.reason) {
                    line.push_str(" \u{b7} ");
                    line.push_str(&reason);
                }
                Some(line)
            }
            LabKind::Long => {
                let passage = self.text.get(item.suggestion.range.clone())?;
                long_metrics(passage)
            }
            LabKind::Weak | LabKind::Convoluted | LabKind::Tone => {
                clean_reason(self.kind, &item.suggestion.reason)
            }
            LabKind::Filler | LabKind::Trim(_) => None,
        }
    }

    /// Floating Proposal mouse-hover tooltip text for item `idx`.
    ///
    /// Returns `None` for Trim and Filler, `<before> → <after>` (+ optional non-obvious reason)
    /// for Typos, deterministic metrics for Long, and cleaned non-tautological reasons for
    /// Weak / Convoluted / Tone.
    pub fn item_tooltip(&self, idx: usize) -> Option<String> {
        self.item_reason(idx)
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
        if let Some((_sug, new_text)) = applied {
            let delta = new_text.len() as isize - self.text.len() as isize;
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
    /// Toggle the focused Trim walk passage between cut (`Proposed`) and `Revived` in place.
    ToggleTrim,
    Next,
    Prev,
    Cancel,
    Fix,
    Keep,
    Dismiss,
}

impl WalkCommand {
    pub fn from_key(key: &str, family: LabFamily) -> Option<Self> {
        match key.to_ascii_lowercase().as_str() {
            "n" => return Some(Self::Next),
            "p" => return Some(Self::Prev),
            _ => {}
        }
        match (family, key.to_ascii_lowercase().as_str()) {
            (LabFamily::Trim, "g") => Some(Self::Ghost),
            (LabFamily::Trim, "r") => Some(Self::Revive),
            (LabFamily::Trim, "c") => Some(Self::Cancel),
            (LabFamily::Typos, "f") => Some(Self::Fix),
            (LabFamily::Typos, "k") => Some(Self::Keep),
            (LabFamily::Marks, "d") => Some(Self::Dismiss),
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

    pub fn scope(&self) -> Option<&Range<usize>> {
        match self {
            Self::Reading { scope, .. } => scope.as_ref(),
            Self::Proposal(p) | Self::Walking { proposal: p, .. } => p.scope.as_ref(),
            Self::Closed | Self::Failed { .. } => None,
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

    /// Walk through (`walk()`): proposal → walking at step 0 (Trim, Typos, and Marks).
    pub fn walk(&mut self) -> LabEffect {
        self.walk_at(true)
    }

    /// Walk through starting on the last item (`p` from proposal).
    pub fn walk_last(&mut self) -> LabEffect {
        self.walk_at(false)
    }

    fn walk_at(&mut self, first: bool) -> LabEffect {
        let Self::Proposal(p) = self else {
            return LabEffect::None;
        };
        if p.items.is_empty() {
            return LabEffect::None;
        }
        let mut proposal = p.clone();
        proposal.order_len = proposal.items.len();
        let step = if first { 0 } else { proposal.items.len() - 1 };
        let target = proposal.items[step].suggestion.range.clone();
        *self = Self::Walking { proposal, step };
        LabEffect::Reveal(target)
    }

    /// Current walk step as `(position, total)` for the card (1-based position).
    pub fn step(&self) -> Option<(usize, usize)> {
        let Self::Walking { proposal, step } = self else {
            return None;
        };
        Some(match proposal.kind.family() {
            LabFamily::Typos => (
                (proposal.order_len.saturating_sub(proposal.items.len()) + step + 1)
                    .min(proposal.order_len),
                proposal.order_len,
            ),
            _ => (step + 1, proposal.items.len()),
        })
    }

    /// Cycles the active walking step forward (`delta = 1`) or backward (`delta = -1`),
    /// wrapping cleanly across all pass types (Trim, Typos, and Marks).
    pub fn step_nav(&mut self, forward: bool) -> LabEffect {
        let Self::Walking { proposal, step } = self else {
            return LabEffect::None;
        };
        let len = proposal.items.len();
        if len == 0 {
            *self = Self::Closed;
            return LabEffect::None;
        }
        *step = if forward {
            (*step + 1) % len
        } else if *step == 0 {
            len - 1
        } else {
            *step - 1
        };
        LabEffect::Reveal(proposal.items[*step].suggestion.range.clone())
    }

    /// Trim walk decisions (`choose()`).
    pub fn choose(&mut self, cmd: WalkCommand) -> LabEffect {
        let Self::Walking { proposal, step } = self else {
            return LabEffect::None;
        };
        if proposal.kind.family() != LabFamily::Trim {
            return LabEffect::None;
        }
        match cmd {
            WalkCommand::Cancel => {
                *self = Self::Closed;
                return LabEffect::None;
            }
            WalkCommand::Next => return self.step_nav(true),
            WalkCommand::Prev => return self.step_nav(false),
            _ => {}
        }
        let Some(item) = proposal.items.get_mut(*step) else {
            return LabEffect::None;
        };
        if cmd == WalkCommand::ToggleTrim {
            item.decision = match item.decision {
                CutDecision::Revived => CutDecision::Proposed,
                CutDecision::Proposed | CutDecision::Ghost => CutDecision::Revived,
            };
            return LabEffect::Reveal(item.suggestion.range.clone());
        }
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

    /// Typo walk decision (`decide()`): returns the fix to apply when fixing,
    /// keeps/drops the item, or cycles with `Next`/`Prev`.
    pub fn decide(&mut self, cmd: WalkCommand) -> LabEffect {
        let Self::Walking { proposal, step } = self else {
            return LabEffect::None;
        };
        if proposal.kind.family() != LabFamily::Typos {
            return LabEffect::None;
        }
        match cmd {
            WalkCommand::Next => return self.step_nav(true),
            WalkCommand::Prev => return self.step_nav(false),
            _ => {}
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

    /// Marks walk actions: cycle with `Next`/`Prev` or `Dismiss` the active mark.
    pub fn walk_mark(&mut self, cmd: WalkCommand) -> LabEffect {
        let Self::Walking { proposal, step } = self else {
            return LabEffect::None;
        };
        if proposal.kind.family() != LabFamily::Marks {
            return LabEffect::None;
        }
        match cmd {
            WalkCommand::Next => self.step_nav(true),
            WalkCommand::Prev => self.step_nav(false),
            WalkCommand::Dismiss => {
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
                } else {
                    if idx < *step {
                        *step = step.saturating_sub(1);
                    }
                    if *step >= proposal.items.len() {
                        *step %= proposal.items.len();
                    }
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

    /// Click on a passage in proposal or walking mode: trim toggles revive; typos and marks
    /// are inspected, never dismissed (walking jumps its step to the clicked item).
    pub fn click(&mut self, offset: usize) -> bool {
        let (family, idx) = match self {
            Self::Proposal(p) | Self::Walking { proposal: p, .. } => {
                let Some(idx) = p.item_at(offset) else {
                    return false;
                };
                (p.kind.family(), idx)
            }
            _ => return false,
        };
        match family {
            LabFamily::Trim => {
                if let Self::Proposal(p) | Self::Walking { proposal: p, .. } = self {
                    let item = &mut p.items[idx];
                    item.decision = match item.decision {
                        CutDecision::Revived => CutDecision::Proposed,
                        _ => CutDecision::Revived,
                    };
                }
            }
            LabFamily::Typos | LabFamily::Marks => {
                if let Self::Walking { step, .. } = self {
                    *step = idx;
                }
            }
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

#[path = "lab_card.rs"]
mod card_model;
pub use card_model::*;

#[path = "lab_feedback.rs"]
mod feedback;
pub use feedback::*;
