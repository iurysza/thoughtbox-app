//! Pure UI state machines (Functional Core, zero GPUI dependencies).
//!
//! Replaces parallel boolean flags (`panel_open`, `overflow_open`, `review_open`,
//! `palette_open`, `shortcuts_open`, `source_open`, `share_open`,
//! `link_open`, `context_menu`, `lab_open`, `lab_scanning`) with explicit
//! discriminated unions so invalid UI states are unrepresentable.

use std::ops::Range;

use editor::Scope;

use crate::control::review::{Kind as ReviewKind, ReviewItem, Status as ReviewStatus};

/// Filter mode for the right-hand Review sidebar (`web/src/features/review.ts`).
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum ReviewFilter {
    #[default]
    Open,
    All,
}

/// Ephemeral feedback state for the Review sidebar's `Skill` copy button.
/// Exact CLI agent skill installation prompt copied by Review's `Skill` button
/// (`web/src/doc/review-skill.ts:1-12`).
pub const AGENT_SKILL_PROMPT: &str = concat!(
    "Install the Thoughtbox CLI skill so you can read and review my open Thoughtbox drafts:\n\n",
    "1. Install the `thoughtbox` skill globally:\n",
    "   `npx skills add https://github.com/iurysza/thoughtbox-app --skill thoughtbox -g -y`\n",
    "2. Make sure `thoughtbox` is runnable: if it is not on PATH, symlink `~/Applications/Thoughtbox.app/Contents/SharedSupport/bin/thoughtbox` (or `/Applications/Thoughtbox.app/Contents/SharedSupport/bin/thoughtbox`) to `~/.local/bin/thoughtbox` (or invoke the bundle path directly).\n",
    "3. Verify the connection by running `thoughtbox windows --json` and confirm you are ready to review my open document."
);

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum SkillCopyState {
    #[default]
    Idle,
    Copied,
    Failed,
}

impl SkillCopyState {
    /// Quiet bottom-left footer label when review notes exist.
    pub const fn label(self) -> &'static str {
        match self {
            Self::Idle => "Copy skill",
            Self::Copied => "Copied",
            Self::Failed => "Not copied",
        }
    }

    /// Empty-state CTA label beneath `No review notes`.
    pub const fn empty_label(self) -> &'static str {
        match self {
            Self::Idle => "Copy agent skill",
            Self::Copied => "Copied",
            Self::Failed => "Not copied",
        }
    }
}

/// Pure state machine for the Review sidebar (filter, skill copy feedback, section splitting).
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct ReviewSidebarState {
    pub filter: ReviewFilter,
    pub skill_copy: SkillCopyState,
}

impl ReviewSidebarState {
    pub fn set_filter(&mut self, filter: ReviewFilter) {
        self.filter = filter;
    }

    pub fn mark_skill_copied(&mut self) {
        self.skill_copy = SkillCopyState::Copied;
    }

    pub fn mark_skill_failed(&mut self) {
        self.skill_copy = SkillCopyState::Failed;
    }

    pub fn reset_skill_copy(&mut self) {
        self.skill_copy = SkillCopyState::Idle;
    }

    /// True when resolved notes exist (so `Open`/`All` filter and `Clear` button should appear).
    pub fn has_resolved(items: &[ReviewItem]) -> bool {
        items.iter().any(|r| r.status != ReviewStatus::Open)
    }

    /// Splits visible review items under the active filter into `(general, anchored_notes)`.
    pub fn split_visible<'a>(
        &self,
        items: &'a [ReviewItem],
    ) -> (Vec<&'a ReviewItem>, Vec<&'a ReviewItem>) {
        let show_all = self.filter == ReviewFilter::All && Self::has_resolved(items);
        let visible = items
            .iter()
            .filter(|r| show_all || r.status == ReviewStatus::Open);
        let mut general = Vec::new();
        let mut notes = Vec::new();
        for item in visible {
            if item.kind == ReviewKind::General || item.anchor.is_none() {
                general.push(item);
            } else {
                notes.push(item);
            }
        }
        // `web/src/doc/review.ts:910-927`: document-general notes ordered by creation time;
        // anchored notes ordered by `(block, start_offset, created_at)`.
        general.sort_by_key(|item| item.created_at);
        notes.sort_by_key(|item| {
            let (blk, off) = item
                .anchor
                .as_ref()
                .map_or((usize::MAX, 0), |a| (a.block, a.start));
            (blk, off, item.created_at)
        });
        (general, notes)
    }
}

/// Pure helper implementing Overflow `Cmd+Return` ("use into page", `web/src/doc/overflow.ts`):
/// takes the selected range (or the enclosing non-blank paragraph if selection is collapsed on a
/// non-empty line) and returns `(taken_text, remaining_overflow)`.
///
/// When the selection is collapsed on an empty/whitespace-only line, returns `None` so neither
/// live preview nor `use` grabs an unrelated neighboring paragraph.
pub fn take_overflow_selection(overflow: &str, range: Range<usize>) -> Option<(String, String)> {
    if overflow.trim().is_empty() {
        return None;
    }
    let len = overflow.len();
    let start = overflow.floor_char_boundary(range.start.min(len));
    let end = overflow.floor_char_boundary(range.end.min(len));
    let (lo, hi) = if start < end {
        (start, end)
    } else {
        // Collapsed caret: check the current hard line first. Empty/whitespace-only line -> None.
        let cur_line_start = overflow[..start].rfind('\n').map_or(0, |i| i + 1);
        let cur_line_end = overflow[start..].find('\n').map_or(len, |i| start + i);
        if overflow[cur_line_start..cur_line_end].trim().is_empty() {
            return None;
        }
        // Expand upward across consecutive non-blank lines.
        let mut para_start = cur_line_start;
        while para_start > 0 {
            let prev_end = para_start - 1; // byte before '\n'
            let prev_start = overflow[..prev_end].rfind('\n').map_or(0, |i| i + 1);
            if overflow[prev_start..prev_end].trim().is_empty() {
                break;
            }
            para_start = prev_start;
        }
        // Expand downward across consecutive non-blank lines.
        let mut para_end = cur_line_end;
        while para_end < len {
            let next_start = para_end + 1; // byte after '\n'
            let next_end = overflow[next_start..]
                .find('\n')
                .map_or(len, |i| next_start + i);
            if overflow[next_start..next_end].trim().is_empty() {
                break;
            }
            para_end = next_end;
        }
        (para_start, para_end)
    };
    let taken = overflow[lo..hi].trim().to_string();
    if taken.is_empty() {
        return None;
    }
    let left = overflow[..lo].trim_end_matches('\n');
    let right = overflow[hi..].trim_start_matches('\n');
    let remaining = match (left.is_empty(), right.is_empty()) {
        (true, true) => String::new(),
        (false, true) => left.to_string(),
        (true, false) => right.to_string(),
        (false, false) => format!("{left}\n\n{right}"),
    };
    Some((taken, remaining))
}

/// Exact text that Overflow `use` (`Cmd+Return`) will insert onto the main page for the current
/// Overflow buffer and selection/caret. Single source of truth shared by live inline preview and
/// `use_overflow_selection`.
pub fn overflow_preview_text(overflow: &str, range: Range<usize>) -> Option<String> {
    take_overflow_selection(overflow, range).map(|(taken, _)| taken)
}

/// UI state for the Command Palette modal.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct CommandPaletteState {
    pub query: String,
    pub selected_index: usize,
}

/// Kind of searchable Quick Picker modal (`Pick Theme` / `Pick Font`).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum PickerKind {
    Theme,
    Font,
}

/// UI state for the searchable Quick Picker modal (`Pick Theme` / `Pick Font`).
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct QuickPickerState {
    pub kind: PickerKind,
    pub query: String,
    pub selected_index: usize,
}

impl QuickPickerState {
    pub fn new(kind: PickerKind, selected_index: usize) -> Self {
        Self {
            kind,
            query: String::new(),
            selected_index,
        }
    }
}

/// UI state for the inline Link popover (`10-links.png`).
#[derive(Clone, Debug, PartialEq)]
pub struct LinkPopoverState {
    pub url: String,
    pub has_existing_link: bool,
    pub x: f32,
    pub y: f32,
    pub error: Option<String>,
}

impl Default for LinkPopoverState {
    fn default() -> Self {
        Self {
            url: String::new(),
            has_existing_link: false,
            x: 320.0,
            y: 200.0,
            error: None,
        }
    }
}

/// Active export preview format tab (`15-export.png`).
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum ExportFormat {
    #[default]
    Markdown,
    PlainText,
    RichText,
}

/// UI state for the Export / Source overlay (`15-export.png`).
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct SourceOverlayState {
    pub format: ExportFormat,
    pub copied: bool,
    pub trimmed: bool,
}

/// UI state for the right-click Context Menu.
#[derive(Clone, Debug, PartialEq)]
pub struct ContextMenuState {
    pub x: f32,
    pub y: f32,
    pub target_label: Option<String>,
    pub has_target: bool,
    pub is_ghosted: bool,
    pub can_ghost: bool,
    pub can_stash: bool,
}

impl Default for ContextMenuState {
    fn default() -> Self {
        Self {
            x: 240.0,
            y: 240.0,
            target_label: None,
            has_target: false,
            is_ghosted: false,
            can_ghost: false,
            can_stash: false,
        }
    }
}

/// Legacy single-drawer view derived for backwards-compatible snapshot callers.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub enum ActiveDrawer {
    #[default]
    None,
    Alternatives(AltPanelState),
    Overflow,
    Review,
}

/// Right-hand drawer state (`web/src/features/review.ts:913-914` — Overflow and Review
/// exclude each other on the right while Alternatives stays independent on the left).
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum RightDrawer {
    #[default]
    None,
    Overflow,
    Review,
}

/// Active Alternatives scope tab (`Word` / `Phrase`, `Sentence`, `Paragraph`).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum AltScope {
    Word,
    Phrase,
    Sentence,
    Paragraph,
}

impl From<Scope> for AltScope {
    fn from(scope: Scope) -> Self {
        match scope {
            Scope::Word => Self::Word,
            Scope::Phrase => Self::Phrase,
            Scope::Sentence => Self::Sentence,
            Scope::Paragraph => Self::Paragraph,
        }
    }
}

/// Kind of row displayed inside an open sidebar list.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum RowKind {
    Variant,
    AiVariant,
    Draft,
    OverflowParagraph,
    ReviewGeneral,
    ReviewNote,
}

/// One rendered row in the Command Palette (`web/src/keys/palette.ts`).
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct PaletteRow {
    pub command: String,
    pub label: String,
    pub group: String,
    pub keys: String,
    pub enabled: bool,
}

/// One rendered row in the searchable Quick Picker (`Pick Theme` / `Pick Font`).
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct PickerRow {
    /// Theme id (`"thoughtbox"`) or font family name (`"IBM Plex Mono"`).
    pub id: String,
    /// Human-readable display name.
    pub label: String,
    /// Category tag (`"Dark"` / `"Light"` or `"Mono"` / `"Serif"` / `"Sans"`).
    pub category: String,
    /// True when this row matches the currently applied preference.
    pub active: bool,
}

/// One visible list row reported on [`crate::UiSnapshot::sidebar_rows`].
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct SidebarRow {
    pub text: String,
    pub kind: RowKind,
}

/// Per-drawer and per-micro-interaction animation flags exposed behind `test-support`.
#[cfg(feature = "test-support")]
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct DrawerMotion {
    pub alternatives_animating: bool,
    pub overflow_animating: bool,
    pub review_animating: bool,
    pub width_animating: bool,
    pub rows_fading: bool,
    pub ai_row_arriving: bool,
    pub row_shaking: bool,
    pub review_card_arriving: bool,
}

/// Read-only chrome state snapshot reported on [`crate::UiSnapshot::chrome`].
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct ChromeSnapshot {
    pub read_mode: bool,
    pub chrome_visible: bool,
    pub wordcount_text: String,
    pub vim_badge: Option<String>,
    pub alternates_active: bool,
    pub lab_active: bool,
    pub overflow_active: bool,
    pub review_active: bool,
    pub review_badge_count: usize,
    pub tooltip_text: Option<String>,
    pub tooltip_instant: bool,
}

/// Pure state machine for the Alternatives sidebar (matches `web/src/doc/panel-state.ts`).
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct AltPanelState {
    pub vid: String,
    pub phase: AltPanelPhase,
    /// Monotonic id of the in-flight AI generation request; invalidated on rescope/close/edit.
    pub asking_request_id: Option<u64>,
    pub focused_row: usize,
    /// Explicit empty draft bullet visibility (matches `panel-state.ts` `draft` flag).
    /// True on fresh singleton open, after `Enter`, or after emptying a variant row; stays
    /// true when stepping up/down so a singleton group never loses its draft row.
    pub has_draft: bool,
    pub status_message: Option<String>,
    /// Anchor position where the panel opened so cycling `Word -> Sentence -> Paragraph -> Word`
    /// always returns to the same word even if variants grow/shrink or outer scopes wrap it.
    pub spot: Option<editor::Pos>,
    /// Most recently visited group id per `[Word, Phrase, Sentence, Paragraph]` within this panel
    /// session so rescoping stays anchored inside the same sentence/word/phrase even when a variant
    /// shrinks shorter than `spot`.
    pub scope_vids: Box<[Option<String>; 4]>,
    /// Whether the narrowest tab slot displays `Phrase` instead of `Word` for this session.
    pub has_phrase_slot: bool,
    /// Remembered `(block, start, end)` for returning to a `Phrase` selection after widening.
    pub phrase_span: Option<(usize, usize, usize)>,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum AltPanelPhase {
    Browsing,
    AskingAi,
}

impl AltPanelState {
    fn scope_index(scope: Scope) -> usize {
        match scope {
            Scope::Word => 0,
            Scope::Phrase => 1,
            Scope::Sentence => 2,
            Scope::Paragraph => 3,
        }
    }

    pub fn open(vid: String, single_variant: bool) -> Self {
        Self::open_at(vid, single_variant, 0, None)
    }

    pub fn open_at(
        vid: String,
        single_variant: bool,
        active_variant: usize,
        spot: Option<editor::Pos>,
    ) -> Self {
        Self {
            vid,
            phase: AltPanelPhase::Browsing,
            asking_request_id: None,
            focused_row: if single_variant { 1 } else { active_variant },
            has_draft: single_variant,
            status_message: None,
            spot,
            scope_vids: Box::new([None, None, None, None]),
            has_phrase_slot: false,
            phrase_span: None,
        }
    }

    pub fn set_scope_vid(&mut self, scope: Scope, vid: String) {
        self.scope_vids[Self::scope_index(scope)] = Some(vid);
        if scope == Scope::Phrase {
            self.has_phrase_slot = true;
        }
    }

    pub fn scope_vid(&self, scope: Scope) -> Option<&str> {
        self.scope_vids[Self::scope_index(scope)].as_deref()
    }

    pub fn is_asking(&self) -> bool {
        self.phase == AltPanelPhase::AskingAi
    }

    pub fn set_asking(&mut self) {
        self.phase = AltPanelPhase::AskingAi;
        self.asking_request_id = None;
        self.status_message = None;
    }

    pub fn set_asking_request(&mut self, request_id: u64) {
        self.phase = AltPanelPhase::AskingAi;
        self.asking_request_id = Some(request_id);
        self.status_message = None;
    }

    pub fn finish_asking(&mut self, status: Option<String>) {
        self.phase = AltPanelPhase::Browsing;
        self.asking_request_id = None;
        self.status_message = status;
    }

    /// Moves focused row by `delta` (`-1` or `+1`), clamping to `0..row_count` without wrapping.
    pub fn step_row(&mut self, delta: isize, row_count: usize) -> usize {
        let max_idx = row_count.saturating_sub(1);
        let next = if delta < 0 {
            self.focused_row.saturating_sub(delta.unsigned_abs())
        } else {
            self.focused_row.saturating_add(delta as usize).min(max_idx)
        };
        self.focused_row = next;
        next
    }

    /// Steps scope `Word/Phrase <-> Sentence <-> Paragraph` wrapping (`Tab` / `Shift+Tab`, §2).
    pub fn next_scope(current: Scope, delta: isize) -> Scope {
        Self::next_scope_for(current, current == Scope::Phrase, delta)
    }

    /// Steps scope using `Phrase` in the narrowest slot when `has_phrase_slot` is active.
    pub fn next_scope_for(current: Scope, has_phrase_slot: bool, delta: isize) -> Scope {
        let scopes = if has_phrase_slot || current == Scope::Phrase {
            [Scope::Phrase, Scope::Sentence, Scope::Paragraph]
        } else {
            [Scope::Word, Scope::Sentence, Scope::Paragraph]
        };
        let idx = scopes.iter().position(|&s| s == current).unwrap_or(0) as isize;
        let next = (idx + delta).rem_euclid(scopes.len() as isize) as usize;
        scopes[next]
    }
}

/// Key-routing policy enforced by an open overlay (`ORIGINAL-BEHAVIOUR.md` §2).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum OverlayKeyPolicy {
    /// Command Palette: swallows all keys except native `Cmd+Q/W/,/M/H` and Palette's own controls.
    SwallowExceptNative,
    /// Cards / Export / Share / Link / ContextMenu: Esc closes, global keymap still runs.
    AllowGlobals,
}

/// Mutually exclusive modal/popover overlay (matches `web/src/doc/overlays.ts`).
#[derive(Clone, Debug, Default, PartialEq)]
pub enum ActiveOverlay {
    #[default]
    None,
    Palette(CommandPaletteState),
    QuickPicker(QuickPickerState),
    Shortcuts,
    /// The Lab guide card (`cards.open('lab-guide')`).
    LabGuide,
    Source(SourceOverlayState),
    Share {
        selected: usize,
    },
    Link(LinkPopoverState),
    ContextMenu {
        menu: ContextMenuState,
        selected: usize,
    },
}

impl ActiveOverlay {
    pub fn is_open(&self) -> bool {
        !matches!(self, Self::None)
    }

    pub fn key_policy(&self) -> OverlayKeyPolicy {
        match self {
            Self::Palette(_) | Self::QuickPicker(_) => OverlayKeyPolicy::SwallowExceptNative,
            Self::None
            | Self::Shortcuts
            | Self::LabGuide
            | Self::Source(_)
            | Self::Share { .. }
            | Self::Link(_)
            | Self::ContextMenu { .. } => OverlayKeyPolicy::AllowGlobals,
        }
    }

    pub fn kind_name(&self) -> &'static str {
        match self {
            Self::None => "none",
            Self::Palette(_) => "palette",
            Self::QuickPicker(st) => match st.kind {
                PickerKind::Theme => "pick-theme",
                PickerKind::Font => "pick-font",
            },
            Self::Shortcuts => "shortcuts",
            Self::LabGuide => "lab-guide",
            Self::Source(_) => "source",
            Self::Share { .. } => "share",
            Self::Link(_) => "link",
            Self::ContextMenu { .. } => "context",
        }
    }
}

pub use crate::lab::{LabMenu, LabPhase};

/// Logical focus owner across the window.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum FocusTarget {
    #[default]
    Editor,
    AlternativesRow(usize),
    OverflowField,
    ReviewPanel,
    PaletteField,
    PickerField,
    LinkField,
    OverlayCard,
    LabMenu,
    LabCard,
}

/// Single coherent UI state for one document window.
///
/// Alternatives occupies the left drawer slot independently while Overflow and Review
/// share the mutually exclusive right drawer slot (`web/src/features/review.ts:913-914`).
#[derive(Clone, Debug, PartialEq)]
pub struct UiState {
    pub read: bool,
    pub alternates_on: bool,
    pub left_drawer: Option<AltPanelState>,
    pub right_drawer: RightDrawer,
    pub overlay: ActiveOverlay,
    pub lab: LabPhase,
    /// Passive Lab menu (`Cmd+K`), independent of the pass.
    pub lab_menu: Option<LabMenu>,
    /// Focus target remembered before an overlay opened, restored when it closes.
    pub saved_focus: FocusTarget,
}

impl Default for UiState {
    fn default() -> Self {
        Self {
            read: false,
            alternates_on: true,
            left_drawer: None,
            right_drawer: RightDrawer::None,
            overlay: ActiveOverlay::None,
            lab: LabPhase::Closed,
            lab_menu: None,
            saved_focus: FocusTarget::Editor,
        }
    }
}

/// Side effect requested by a pure state transition (executed by the shell).
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum UiEffect {
    Focus(FocusTarget),
    ReleaseSingletonGroup(String),
}

impl UiState {
    /// Derived single-drawer projection for backwards-compatible snapshot consumers.
    pub fn legacy_drawer(&self) -> ActiveDrawer {
        if let Some(alt) = &self.left_drawer {
            ActiveDrawer::Alternatives(alt.clone())
        } else {
            match self.right_drawer {
                RightDrawer::Overflow => ActiveDrawer::Overflow,
                RightDrawer::Review => ActiveDrawer::Review,
                RightDrawer::None => ActiveDrawer::None,
            }
        }
    }

    pub fn set_read(&mut self, read: bool) -> Vec<UiEffect> {
        self.read = read;
        let mut effects = Vec::new();
        if read {
            if let Some(alt) = self.left_drawer.take() {
                effects.push(UiEffect::ReleaseSingletonGroup(alt.vid));
            }
            self.right_drawer = RightDrawer::None;
            self.lab = LabPhase::Closed;
            self.lab_menu = None;
            if matches!(
                self.overlay,
                ActiveOverlay::Share { .. }
                    | ActiveOverlay::Source(_)
                    | ActiveOverlay::ContextMenu { .. }
                    | ActiveOverlay::Link(_)
            ) {
                effects.extend(self.close_overlay());
            }
            effects.push(UiEffect::Focus(FocusTarget::Editor));
        }
        effects
    }

    pub fn open_alternatives(&mut self, vid: String, single_variant: bool) -> Vec<UiEffect> {
        self.open_alternatives_at(vid, single_variant, 0, None)
    }

    pub fn open_alternatives_at(
        &mut self,
        vid: String,
        single_variant: bool,
        active_variant: usize,
        spot: Option<editor::Pos>,
    ) -> Vec<UiEffect> {
        self.open_alternatives_scoped(vid, None, single_variant, active_variant, spot, false)
    }

    /// Rescopes the open Alternatives panel to `scope` while preserving the session's
    /// remembered per-scope group ids (`scope_vids`) and releasing the previous singleton.
    pub fn rescope_alternatives_at(
        &mut self,
        vid: String,
        scope: Scope,
        single_variant: bool,
        active_variant: usize,
        spot: Option<editor::Pos>,
    ) -> Vec<UiEffect> {
        self.open_alternatives_scoped(vid, Some(scope), single_variant, active_variant, spot, true)
    }

    fn open_alternatives_scoped(
        &mut self,
        vid: String,
        scope: Option<Scope>,
        single_variant: bool,
        active_variant: usize,
        spot: Option<editor::Pos>,
        preserve_scope_vids: bool,
    ) -> Vec<UiEffect> {
        let mut effects = Vec::new();
        let (prev_scope_vids, prev_has_phrase, prev_phrase_span) = if preserve_scope_vids {
            self.left_drawer
                .as_ref()
                .map(|p| (p.scope_vids.clone(), p.has_phrase_slot, p.phrase_span))
                .unwrap_or_else(|| (Box::new([None, None, None, None]), false, None))
        } else {
            (Box::new([None, None, None, None]), false, None)
        };
        if let Some(prev) = &self.left_drawer
            && prev.vid != vid
        {
            effects.push(UiEffect::ReleaseSingletonGroup(prev.vid.clone()));
        }
        self.read = false;
        self.overlay = ActiveOverlay::None;
        let mut state = AltPanelState::open_at(vid.clone(), single_variant, active_variant, spot);
        state.scope_vids = prev_scope_vids;
        state.has_phrase_slot = prev_has_phrase || scope == Some(Scope::Phrase);
        state.phrase_span = prev_phrase_span;
        if let Some(sc) = scope {
            state.set_scope_vid(sc, vid);
        }
        let target = FocusTarget::AlternativesRow(state.focused_row);
        self.left_drawer = Some(state);
        effects.push(UiEffect::Focus(target));
        effects
    }

    /// Closes ONLY the left Alternatives drawer (`Esc`, `panel.ts:480-484`), leaving any
    /// right-hand Overflow/Review drawer open.
    pub fn close_alternatives(&mut self) -> Vec<UiEffect> {
        let mut effects = Vec::new();
        if let Some(alt) = self.left_drawer.take() {
            effects.push(UiEffect::ReleaseSingletonGroup(alt.vid));
            effects.push(UiEffect::Focus(FocusTarget::Editor));
        }
        effects
    }

    /// Closes the left Alternatives drawer without altering keyboard focus (e.g., when clicking
    /// outside onto another focusable surface such as Overflow or a chrome button).
    pub fn close_alternatives_keeping_focus(&mut self) -> Vec<UiEffect> {
        let mut effects = Vec::new();
        if let Some(alt) = self.left_drawer.take() {
            effects.push(UiEffect::ReleaseSingletonGroup(alt.vid));
        }
        effects
    }

    /// Closes whichever right-hand drawer (`Overflow` or `Review`) is currently open, returning
    /// focus to the main editor if focus was inside that drawer.
    pub fn close_right_drawer(&mut self, current_focus: FocusTarget) -> Vec<UiEffect> {
        if self.right_drawer == RightDrawer::None {
            return Vec::new();
        }
        let was_overflow = self.right_drawer == RightDrawer::Overflow;
        let was_review = self.right_drawer == RightDrawer::Review;
        self.right_drawer = RightDrawer::None;
        if (was_overflow && current_focus == FocusTarget::OverflowField)
            || (was_review && current_focus == FocusTarget::ReviewPanel)
        {
            vec![UiEffect::Focus(FocusTarget::Editor)]
        } else {
            Vec::new()
        }
    }

    pub fn toggle_overflow(&mut self, current_focus: FocusTarget) -> Vec<UiEffect> {
        if self.right_drawer == RightDrawer::Overflow {
            self.right_drawer = RightDrawer::None;
            // `overflow.ts:112` — closing Overflow while focused inside it returns focus to Editor.
            return if current_focus == FocusTarget::OverflowField {
                vec![UiEffect::Focus(FocusTarget::Editor)]
            } else {
                Vec::new()
            };
        }
        self.read = false;
        self.right_drawer = RightDrawer::Overflow;
        // Opening Overflow immediately focuses the scratchpad editor (restoring cursor memory
        // and activating live inline preview on the main page) while leaving any open left-hand
        // Alternatives panel intact.
        vec![UiEffect::Focus(FocusTarget::OverflowField)]
    }

    pub fn toggle_review(&mut self, current_focus: FocusTarget) -> Vec<UiEffect> {
        if self.right_drawer == RightDrawer::Review {
            self.right_drawer = RightDrawer::None;
            return if current_focus == FocusTarget::ReviewPanel {
                vec![UiEffect::Focus(FocusTarget::Editor)]
            } else {
                Vec::new()
            };
        }
        let closing_overflow = self.right_drawer == RightDrawer::Overflow;
        self.read = false;
        self.right_drawer = RightDrawer::Review;
        if closing_overflow && current_focus == FocusTarget::OverflowField {
            vec![UiEffect::Focus(FocusTarget::Editor)]
        } else {
            Vec::new()
        }
    }

    pub fn open_overlay(
        &mut self,
        next: ActiveOverlay,
        current_focus: FocusTarget,
    ) -> Vec<UiEffect> {
        if !self.overlay.is_open() {
            self.saved_focus = current_focus;
        }
        self.overlay = next;
        // Overlay focus entry is owned by `design::focus::Scope` + `autofocus`,
        // avoiding any competing `UiEffect::Focus` race with the focus trap.
        Vec::new()
    }

    pub fn close_overlay(&mut self) -> Vec<UiEffect> {
        if !self.overlay.is_open() {
            return Vec::new();
        }
        self.overlay = ActiveOverlay::None;
        let restore = match self.saved_focus {
            FocusTarget::AlternativesRow(i) if self.left_drawer.is_some() => {
                FocusTarget::AlternativesRow(i)
            }
            FocusTarget::OverflowField if self.right_drawer == RightDrawer::Overflow => {
                FocusTarget::OverflowField
            }
            FocusTarget::ReviewPanel if self.right_drawer == RightDrawer::Review => {
                FocusTarget::ReviewPanel
            }
            _ => FocusTarget::Editor,
        };
        vec![UiEffect::Focus(restore)]
    }

    pub fn active_alternatives(&self) -> Option<&AltPanelState> {
        self.left_drawer.as_ref()
    }

    pub fn active_alternatives_mut(&mut self) -> Option<&mut AltPanelState> {
        self.left_drawer.as_mut()
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn left_alternatives_coexists_while_right_drawers_exclude_each_other() {
        let mut ui = UiState::default();
        let fx = ui.open_alternatives("g1".into(), true);
        assert!(ui.left_drawer.is_some());
        assert_eq!(ui.right_drawer, RightDrawer::None);
        assert_eq!(fx, vec![UiEffect::Focus(FocusTarget::AlternativesRow(1))]);

        // Opening Overflow on the right keeps Alternatives open on the left and focuses Overflow.
        let fx2 = ui.toggle_overflow(FocusTarget::AlternativesRow(1));
        assert!(ui.left_drawer.is_some());
        assert_eq!(ui.right_drawer, RightDrawer::Overflow);
        assert_eq!(fx2, vec![UiEffect::Focus(FocusTarget::OverflowField)]);

        // Switching right side to Review closes Overflow, keeps Alternatives open.
        let fx3 = ui.toggle_review(FocusTarget::Editor);
        assert!(ui.left_drawer.is_some());
        assert_eq!(ui.right_drawer, RightDrawer::Review);
        assert!(fx3.is_empty());

        // Esc closes only Alternatives, leaving Review open.
        let fx4 = ui.close_alternatives();
        assert!(ui.left_drawer.is_none());
        assert_eq!(ui.right_drawer, RightDrawer::Review);
        assert_eq!(
            fx4,
            vec![
                UiEffect::ReleaseSingletonGroup("g1".into()),
                UiEffect::Focus(FocusTarget::Editor)
            ]
        );
    }

    #[test]
    fn closing_or_switching_focused_overflow_returns_focus_to_editor() {
        let mut ui = UiState::default();
        assert_eq!(
            ui.toggle_overflow(FocusTarget::Editor),
            vec![UiEffect::Focus(FocusTarget::OverflowField)]
        );
        assert_eq!(ui.right_drawer, RightDrawer::Overflow);

        // Closing Overflow while focused inside it returns focus to Editor.
        assert_eq!(
            ui.toggle_overflow(FocusTarget::OverflowField),
            vec![UiEffect::Focus(FocusTarget::Editor)]
        );
        assert_eq!(ui.right_drawer, RightDrawer::None);

        // Switching from focused Overflow to Review also returns focus to Editor.
        assert_eq!(
            ui.toggle_overflow(FocusTarget::Editor),
            vec![UiEffect::Focus(FocusTarget::OverflowField)]
        );
        assert_eq!(
            ui.toggle_review(FocusTarget::OverflowField),
            vec![UiEffect::Focus(FocusTarget::Editor)]
        );
        assert_eq!(ui.right_drawer, RightDrawer::Review);
    }

    #[test]
    fn alternatives_row_step_clamps_without_wrapping() {
        let mut alt = AltPanelState::open("g1".into(), true);
        assert_eq!(alt.focused_row, 1);
        assert_eq!(alt.step_row(-1, 2), 0);
        assert_eq!(alt.step_row(-1, 2), 0);
        assert_eq!(alt.step_row(1, 2), 1);
        assert_eq!(alt.step_row(1, 2), 1);
    }

    #[test]
    fn overlays_save_and_restore_previous_focus() {
        let mut ui = UiState::default();
        ui.open_alternatives("g1".into(), false);

        let fx = ui.open_overlay(
            ActiveOverlay::Palette(CommandPaletteState::default()),
            FocusTarget::AlternativesRow(2),
        );
        assert!(fx.is_empty());
        assert_eq!(ui.overlay.kind_name(), "palette");

        // Opening another overlay replaces the first without clobbering saved_focus.
        let fx2 = ui.open_overlay(ActiveOverlay::Shortcuts, FocusTarget::PaletteField);
        assert!(fx2.is_empty());
        assert_eq!(ui.overlay.kind_name(), "shortcuts");

        let fx3 = ui.close_overlay();
        assert!(!ui.overlay.is_open());
        assert_eq!(fx3, vec![UiEffect::Focus(FocusTarget::AlternativesRow(2))]);
    }

    #[test]
    fn read_mode_closes_drawers_and_lab() {
        let mut ui = UiState::default();
        ui.open_alternatives("g9".into(), true);
        ui.toggle_overflow(FocusTarget::Editor);
        ui.lab = LabPhase::Reading {
            kind: crate::lab::LabKind::Trim(crate::lab::TrimLevel::Tighten),
            scope: None,
        };
        ui.lab_menu = Some(LabMenu::open(0, crate::lab::MenuScope::NoSelection, 0..0));

        let fx = ui.set_read(true);
        assert!(ui.read);
        assert!(ui.left_drawer.is_none());
        assert_eq!(ui.right_drawer, RightDrawer::None);
        assert_eq!(ui.lab, LabPhase::Closed);
        assert!(ui.lab_menu.is_none());
        assert_eq!(
            fx,
            vec![
                UiEffect::ReleaseSingletonGroup("g9".into()),
                UiEffect::Focus(FocusTarget::Editor)
            ]
        );
    }

    #[test]
    fn overflow_focuses_on_open_while_review_keeps_editor_focus() {
        let mut ui = UiState::default();
        assert_eq!(
            ui.toggle_overflow(FocusTarget::Editor),
            vec![UiEffect::Focus(FocusTarget::OverflowField)]
        );
        assert_eq!(ui.right_drawer, RightDrawer::Overflow);
        assert!(ui.toggle_review(FocusTarget::Editor).is_empty());
        assert_eq!(ui.right_drawer, RightDrawer::Review);
        assert!(ui.toggle_review(FocusTarget::Editor).is_empty());
        assert_eq!(ui.right_drawer, RightDrawer::None);
    }

    #[test]
    fn alternatives_scope_wraps_and_asking_transitions_are_pure() {
        assert_eq!(AltPanelState::next_scope(Scope::Word, 1), Scope::Sentence);
        assert_eq!(
            AltPanelState::next_scope(Scope::Sentence, 1),
            Scope::Paragraph
        );
        assert_eq!(AltPanelState::next_scope(Scope::Paragraph, 1), Scope::Word);
        assert_eq!(AltPanelState::next_scope(Scope::Word, -1), Scope::Paragraph);

        let mut alt = AltPanelState::open("g1".into(), true);
        assert!(!alt.is_asking());
        alt.set_asking();
        assert!(alt.is_asking());
        alt.finish_asking(Some("offline".into()));
        assert!(!alt.is_asking());
        assert_eq!(alt.status_message.as_deref(), Some("offline"));
    }

    #[test]
    fn overflow_take_selection_handles_ranges_and_collapsed_paragraphs() {
        let text = "First note.\n\nSecond note.\n\nThird note.";
        let (taken, rem) = take_overflow_selection(text, 13..25).expect("selected range");
        assert_eq!(taken, "Second note.");
        assert_eq!(rem, "First note.\n\nThird note.");

        // Collapsed caret inside second paragraph takes that whole paragraph.
        let (taken2, rem2) = take_overflow_selection(text, 16..16).expect("enclosing paragraph");
        assert_eq!(taken2, "Second note.");
        assert_eq!(rem2, "First note.\n\nThird note.");
        assert_eq!(
            overflow_preview_text(text, 16..16).as_deref(),
            Some("Second note.")
        );
        assert_eq!(
            overflow_preview_text(text, 13..25).as_deref(),
            Some("Second note.")
        );

        // Collapsed caret on an empty line between paragraphs yields None for both preview and use.
        let blank_line_offset = "First note.\n".len();
        assert_eq!(
            take_overflow_selection(text, blank_line_offset..blank_line_offset),
            None
        );
        assert_eq!(
            overflow_preview_text(text, blank_line_offset..blank_line_offset),
            None
        );

        // Multi-line soft-break paragraph preview matches commit identically.
        let multiline = "Spare lines.\n\nLine one\nLine two\n\nEnd.";
        let inside_line_two = multiline.find("two").expect("find two");
        let (taken3, rem3) =
            take_overflow_selection(multiline, inside_line_two..inside_line_two).expect("para");
        assert_eq!(taken3, "Line one\nLine two");
        assert_eq!(rem3, "Spare lines.\n\nEnd.");
        assert_eq!(
            overflow_preview_text(multiline, inside_line_two..inside_line_two).as_deref(),
            Some("Line one\nLine two")
        );

        assert_eq!(take_overflow_selection("   \n ", 0..0), None);
        assert_eq!(overflow_preview_text("First.\n", 7..7), None);
    }

    #[test]
    fn close_right_drawer_and_alternatives_keeping_focus_emit_exact_effects() {
        let mut ui = UiState {
            right_drawer: RightDrawer::Overflow,
            ..UiState::default()
        };
        assert_eq!(
            ui.close_right_drawer(FocusTarget::OverflowField),
            vec![UiEffect::Focus(FocusTarget::Editor)]
        );
        assert_eq!(ui.right_drawer, RightDrawer::None);

        ui.right_drawer = RightDrawer::Review;
        assert!(ui.close_right_drawer(FocusTarget::Editor).is_empty());
        assert_eq!(ui.right_drawer, RightDrawer::None);

        ui.right_drawer = RightDrawer::Review;
        assert_eq!(
            ui.close_right_drawer(FocusTarget::ReviewPanel),
            vec![UiEffect::Focus(FocusTarget::Editor)]
        );
        ui.right_drawer = RightDrawer::Review;
        assert_eq!(
            ui.toggle_review(FocusTarget::ReviewPanel),
            vec![UiEffect::Focus(FocusTarget::Editor)]
        );
        ui.right_drawer = RightDrawer::Review;
        let _ = ui.open_overlay(ActiveOverlay::Shortcuts, FocusTarget::ReviewPanel);
        assert_eq!(
            ui.close_overlay(),
            vec![UiEffect::Focus(FocusTarget::ReviewPanel)]
        );

        let _ = ui.open_alternatives("g1".into(), true);
        assert_eq!(
            ui.close_alternatives_keeping_focus(),
            vec![UiEffect::ReleaseSingletonGroup("g1".into())]
        );
        assert!(ui.left_drawer.is_none());
    }

    #[test]
    fn review_sidebar_filters_and_splits_general_vs_notes() {
        use crate::control::review::{Anchor, Scope as ReviewScope};
        let items = vec![
            ReviewItem {
                id: "r1".into(),
                kind: ReviewKind::General,
                scope: ReviewScope::Document,
                body: "Overall".into(),
                status: ReviewStatus::Open,
                created_at: 1,
                author: Some("A".into()),
                suggestion: None,
                anchor: None,
            },
            ReviewItem {
                id: "r2".into(),
                kind: ReviewKind::Comment,
                scope: ReviewScope::Inline,
                body: "Tighten".into(),
                status: ReviewStatus::Resolved,
                created_at: 2,
                author: Some("B".into()),
                suggestion: None,
                anchor: Some(Anchor::new(0, 0, 5, "hello")),
            },
        ];
        assert!(ReviewSidebarState::has_resolved(&items));
        let mut st = ReviewSidebarState::default();
        let (gen_open, notes_open) = st.split_visible(&items);
        assert_eq!(gen_open.len(), 1);
        assert!(notes_open.is_empty());

        st.set_filter(ReviewFilter::All);
        let (gen_all, notes_all) = st.split_visible(&items);
        assert_eq!(gen_all.len(), 1);
        assert_eq!(notes_all.len(), 1);
    }
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct ShareRow {
    pub id: String,
    pub label: String,
    pub keys: String,
    pub enabled: bool,
    pub detail: Option<String>,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct MenuRow {
    pub label: String,
    pub keys: String,
    pub enabled: bool,
}

#[cfg(feature = "test-support")]
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct OverlayMotion {
    pub palette_animating: bool,
    pub card_animating: bool,
    pub source_animating: bool,
    pub share_animating: bool,
    pub link_animating: bool,
    pub menu_animating: bool,
}
