---
description: Source-backed type reference covering Thoughtbox domain models, pure UI state machines, execution pipelines, side-effect boundaries and error recovery.
---

# Thoughtbox type breakdown

This reference documents the canonical Rust types, state machines, execution pipelines, side-effect boundaries and failure paths confirmed in the codebase (`[existing]`). Types are grouped by crate and subsystem rather than individual file paths so this document stays accurate across internal refactors.

See the [Domain context glossary](CONTEXT.md) for domain definitions and [System architecture](ARCHITECTURE.md) for boundary diagrams and runtime sequences.

## Core domain types (`editor` crate)

All offsets inside `editor` are UTF-8 byte offsets into visible document text (`Editor::text()`), except Review anchors, which store UTF-16 code-unit offsets for wire compatibility with the `thoughtbox` CLI.

### Document structure and alternatives

```rust
// [existing] editor crate: document model
pub struct Editor {
    // Identity & monotonic change counters (skip sync/remap on pure cursor moves)
    doc_id: u64,
    text_rev: u64,
    content_rev: u64,
    doc_rev: u64,

    // Document data & structural-sharing snapshot backing
    blocks: Vec<Block>,
    block_arcs: Vec<Arc<Block>>,
    groups: Groups,
    overflow: String,
    reviews: Vec<ReviewItem>,

    // Selection, history & modal Vim state
    anchor: Pos,
    head: Pos,
    history: History<Snapshot>,
    mode: VimMode,
    vim: VimState,
    register: Option<Register>,
    composition: Option<Composition>,
}

pub struct Block {
    pub kind: BlockKind,           // P, H(u8), Code, Quote, Ul, Ol, Task(bool), TableHeader, TableRow, Blank
    pub vid: Option<String>,       // Paragraph-scope Alternative Group id
    pub runs: Vec<Run>,
    pub table_aligns: Vec<TableAlign>,
}

pub struct Run {
    pub text: String,
    pub vid: Option<String>,          // Word or Phrase Alternative Group id
    pub sentence_vid: Option<String>, // Enclosing Sentence Alternative Group id
    pub ghost: bool,
    pub bold: bool,
    pub italic: bool,
    pub underline: bool,
    pub code: bool,
    pub href: Option<String>,
}

pub enum Scope { Word, Phrase, Sentence, Paragraph }

pub struct VariantGroup {
    pub scope: Scope,
    pub variants: Vec<String>,
    pub active: usize,
    pub ai: Vec<String>,
    pub saved_runs: Vec<(usize, Vec<Run>)>, // Preserves nested inner groups on inactive variants
}
```

Key invariants enforced on these types:

- Three-layer alternative nesting: a single `Run` can participate simultaneously in a `Word` or `Phrase` group (`Run.vid`), an enclosing `Sentence` group (`Run.sentence_vid`) and a `Paragraph` group (`Block.vid`). Switching a `Sentence` or `Paragraph` variant saves its inner `Vec<Run>` in `VariantGroup.saved_runs` so switching back restores nested alternatives losslessly.
- Structural-sharing undo (`History<Snapshot>`): snapshots hold `Vec<Arc<Block>>`, `Arc<Groups>` and `Arc<String>` for overflow, coalescing consecutive typing bursts within `BURST_MS` (700 ms) up to `LIMIT` (500 entries). `History::record_with` builds snapshots lazily only when starting a new undo step.
- Atomic Overflow edits: `Editor::stash_selection` and `Editor::apply_overflow_use` mutate `blocks` and `overflow` inside one `History` entry so a single undo restores both surfaces together.

### Review model and anchor remapping

```rust
// [existing] editor crate: review subsystem
pub enum Kind   { General, Comment, Suggestion }
pub enum Scope  { Document, Paragraph, Inline }
pub enum Status { Open, Applied, Resolved }

pub struct Anchor {
    pub block: usize,
    pub start: usize,          // UTF-16 code units in block text
    pub end: usize,            // UTF-16 code units in block text
    pub quote: String,
    pub content_hash: String,  // 8-hex FNV-1a 32-bit hash over UTF-16 units
    pub context_before: String,// Up to 24 UTF-16 units (never splits surrogate pairs)
    pub context_after: String,
    pub detached: bool,
}

pub struct ReviewItem {
    pub id: String,
    pub kind: Kind,
    pub scope: Scope,
    pub body: String,
    pub status: Status,
    pub created_at: u64,
    pub author: Option<String>,
    pub suggestion: Option<String>,
    pub anchor: Option<Anchor>,
}
```

### Vim state machine

```rust
// [existing] editor crate: Vim subsystem
pub enum VimMode { Off, Normal, Insert, Visual, VisualLine }
```

Wrapped-line motions (`gj`, `gk`, `Ctrl+D`, `Ctrl+U`, and layout-aware `j`/`k`) stay decoupled from GPUI through the `VimLayout` trait (`Editor::key_with_layout`), while pure unit tests run without a UI layout using `DEFAULT_HALF_PAGE`.

## Pure UI and feature state machines (`thoughtbox` core)

All window UI states live in pure Rust modules without GPUI types. State transitions return explicit `Vec<UiEffect>` or `LabEffect` values that the window shell executes.

### Window UI state

```rust
// [existing] thoughtbox core: state subsystem
pub struct UiState {
    pub read: bool,
    pub alternates_on: bool,
    pub left_drawer: Option<AltPanelState>,
    pub right_drawer: RightDrawer,
    pub overlay: ActiveOverlay,
    pub lab: LabPhase,
    pub lab_menu: Option<LabMenu>,
    pub saved_focus: FocusTarget,
}

pub enum RightDrawer { None, Overflow, Review }

pub enum ActiveOverlay {
    None,
    Palette(CommandPaletteState),
    QuickPicker(QuickPickerState),
    Shortcuts,
    LabGuide,
    Source(SourceOverlayState),
    Share { selected: usize },
    Link(LinkPopoverState),
    ContextMenu { menu: ContextMenuState, selected: usize },
}

pub enum OverlayKeyPolicy { SwallowExceptNative, AllowGlobals }

pub enum FocusTarget {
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

pub enum UiEffect {
    Focus(FocusTarget),
    ReleaseSingletonGroup(String),
}
```

State invariants:

- Left and right drawers are independent: `left_drawer` (Alternatives) can stay open alongside `right_drawer`, while `RightDrawer::Overflow` and `RightDrawer::Review` exclude each other.
- `ActiveOverlay` is strictly single-slot: opening any overlay closes the previous one and saves `saved_focus` so closing restores the exact prior surface.
- `AltPanelState` tracks `phase` (`Browsing` or `AskingAi`), monotonic `asking_request_id`, an anchor `spot: Option<Pos>` and per-scope `scope_vids` so `Tab` cycling across `Word`/`Phrase` -> `Sentence` -> `Paragraph` returns to the same group even after text length changes.

### Lens pass state machine

```rust
// [existing] thoughtbox core: lab subsystem
pub enum TrimLevel { Slight, Tighten, Sharper, Half } // 10%, 20%, 30%, 50%

pub enum LabKind {
    Typos, Weak, Long, Convoluted, Tone, Filler,
    Trim(TrimLevel),
}

pub enum LabFamily   { Trim, Typos, Marks }
pub enum CutDecision { Proposed, Ghost, Revived }

pub enum LabPhase {
    Closed,
    Reading  { kind: LabKind, scope: Option<Range<usize>> },
    Proposal(LabProposal),
    Walking  { proposal: LabProposal, step: usize },
    Failed   { kind: LabKind, reason: String },
}

pub enum LabEffect {
    None,
    Ghost(Vec<Range<usize>>),
    Apply(Vec<Suggestion>),
    Reveal(Range<usize>),
}
```

```mermaid
stateDiagram-v2
    [*] --> Closed
    Closed --> Reading : start_lab()
    Reading --> Proposal : deliver(non-empty suggestions)
    Reading --> Failed : deliver(empty) or empty text
    Reading --> Closed : Escape / cancel
    Failed --> Closed : Escape / edit
    Proposal --> Walking : walk() or walk_last()
    Proposal --> Closed : apply_all() / Escape / unrelated edit
    Walking --> Proposal : Escape or incomplete Trim end
    Walking --> Closed : final Trim Ghost / Cancel / last Typo resolved / unrelated edit
```

`LabProposal` stores the exact `text: String` snapshot it was generated against. When an item is applied during a walk, `LabProposal::drop_item` shifts later byte ranges by the length delta. Any unrelated edit invalidates and closes the pass so stale byte ranges never corrupt prose.

### Keyboard router types

```rust
// [existing] thoughtbox core: input_router subsystem
pub struct InputContext<'a> {
    pub overlay: Overlay,
    pub focus: FocusTarget,
    pub vim: VimInput,
    pub lab: LabInput,
    pub lab_menu: bool,
    pub alternatives: bool,
    pub right_drawer: bool,
    pub has_inline_prediction: bool,
    pub composing: bool,
    pub key: InputKey<'a>,
    pub command: Option<&'a str>,
}

pub enum InputDecision<'a> {
    Pass, Consume, InsertTab, TableTab(Direction),
    Command(&'a str), CloseOverlay, CloseContextAndPass,
    PickerStep(Direction), Menu(MenuKey), Link(LinkKey),
    Review(ReviewKey), CloseAlternatives, CloseRightDrawer,
    OverflowUse, CloseLabMenu, LabEscape,
    LabAction(CardActionKind), LabItem { index: usize, shift: bool },
    Prediction(PredictionKey), Vim, SettingsEscape, SettingsFind,
}
```

### AI generation, Overflow preview and inline prediction types

- `AltGenerationToken` (AI Alternatives subsystem): captures `(request_id, vid, scope, block, range_in_block, paragraph_text, target_text, existing_variants)` from the live group rather than the caret. `still_matches(&Editor)` rejects stale responses if the user switched scope or edited the target while AI was running.
- `OverflowLanding` (`editor_view` subsystem): discriminated enum (`Inactive`, `CaretOnly`, `Preview(String)`) driven by pure `take_overflow_selection(overflow, range)`. Keeps a steady landing caret (`LANDING_CARET_ALPHA`) on blur while Overflow is open and splices preview text into `RichTextElement` with a `ghost_span` offset map so hit-testing and document offsets never shift.
- `CompletionContext` and `InlinePrediction` (`autocomplete` subsystem): anchor native macOS `NSSpellChecker` inline predictions to `(doc_rev, doc_caret)` so late responses from AppleSpell are dropped automatically after any newer keystroke.
- `ToneSession<K>` (`sound` subsystem): pure burst state machine (`Inactive` or `Active { home, last_change }`) that picks high versus low pitch ticks when cycling Alternatives, returning to low pitch only when cycling back to the burst's starting variant.

## Execution pipelines and type flows

### Input and editing pipeline

```text
[existing] GPUI Keystroke
  -> InputKey + Command lookup (Prefs::keybindings)
  -> InputContext snapshot (Window Shell)
  -> InputRouter::intercept() -> InputDecision
     ├─ Consume / Window action (ContextMenu, active Lens, Escape)
     └─ Pass -> Focused Entity (EditorView / OverflowPanel / Overlay)
         -> Editor mutation (blocks, groups, overflow, VimMode)
         -> History::record_with() (Arc<Block> snapshot if burst split)
         -> Window Shell::after_edit()
            ├─ ControlWorkspace::sync_from_editor() (clone_without_history + remap_reviews)
            ├─ Schedule debounced DraftTarget write (350 ms) on background executor
            └─ Notify GPUI view -> EditorView render (256-entry ShapedCache LRU)
```

### Lens pass pipeline

```text
[existing] LabMenu choice (MenuChoice + MenuScope)
  -> Window Shell::start_lab()
     ├─ Bump lab_run, allocate CancelToken, set LabPhase::Reading
     ├─ Start Metal ScanShader + audio scan bed
     ├─ Hermetic gate: EffectsPort::intercept_ai_request() (stops here in tests)
     └─ Live background tasks:
        ├─ Resolve AiClient (resolve_runtime_client)
        ├─ Run lab_ai::run_with_cancel() -> Asked -> Wire -> SSE stream
        ├─ Parse & guard via Studio (studio::trim_with_answer / typos_with_answer / marks)
        └─ Await sweep timer floor
  -> Foreground delivery (guarded by lab_run match)
     ├─ Cancelled -> LabPhase::Closed + stop scan
     ├─ Live Ok(suggestions) -> LabPhase::deliver()
     └─ Live Err or Offline -> lab::offline_suggestions() -> LabPhase::deliver()
```

### AI Alternatives pipeline

```text
[existing] Active AltPanelState (vid, scope)
  -> AltGenerationToken::extract(&Editor, vid, request_id)
  -> build_alternatives_request_for_route(..., is_local) -> Asked
  -> Background executor: AiClient::ask_with_fallback(Asked, CancelToken)
  -> Foreground delivery:
     ├─ Verify request_id == alt_request_seq and token.still_matches(&Editor)
     ├─ Parse & deduplicate variants through Studio guards (drop repeats/numbering)
     └─ Editor::add_ai_variant(&vid, text)
```

## Side-effect boundaries

Every interaction with the operating system, hardware or network crosses a narrow, explicit boundary:

- `EffectsPort` (application shell): enum (`Live { prefs_path }` or `Hermetic { clipboard, log }`) wrapping clipboard reads and writes, URL opening, prefs JSON persistence, export dialogs, sound playback, AI request interception and runtime AI client construction.
- `Storage` and `DraftTarget` (`storage` subsystem): atomic file writes (temp file beside target, fsync, copy macOS xattrs including Finder tags, rename) plus background-safe `DraftTarget` handles guarded by a shared `Arc<Mutex<()>>` and `Arc<AtomicU64>` generation counter so an explicit save or newer edit invalidates in-flight background draft writes before they land.
- `Keychain` trait (`ai` subsystem): `SystemKeychain` invokes `/usr/bin/security` with a 10-second deadline and transparently migrates keys from legacy service `dev.iurysouza.writeon` to `dev.iurysouza.thoughtbox`. Disabled automatically under `cfg!(test)`, off macOS or when `THOUGHTBOX_KEYCHAIN=off`; tests inject `NoKeychain` or `MemoryKeychain`.
- AI transport (`ai` subsystem): `RequestWatch` and `CancelToken` enforce four distinct deadlines (`idle: 60s`, `total: 60s`, `first_content: 45s`, `reasoning_without_content: 25s`). Plain HTTP (`TcpStream`, loopback and local LAN only) polls in 200 ms slices and drops the socket immediately on cancel so local Ollama aborts inference. HTTPS pipes headers and JSON bodies to `/usr/bin/curl` over stdin (never argv, never following redirects) with a 50 ms watcher thread that kills and reaps the child process on cancel or timeout.
- `MainThreadProof` (macOS FFI boundary): `!Send`, `!Sync` zero-sized token constructible only via `MainThreadProof::current()`, which verifies both `pthread_main_np() != 0` and matching `_dispatch_main_q` queue labels. Off-main callers hop via `dispatch_async_main`; `NSSpellChecker`, `NSWorkspace` and `NSPasteboard` calls require this proof.
- Control socket server (`control` subsystem): binds a Unix-domain listener with an exclusive lock file, wakes via `poll(2)` on incoming connections or a `QuitHandle` shutdown pipe, caps requests at 4 MiB with 15-second I/O timeouts, caches non-transient responses for mutating methods by request UUID and drains in-flight requests on quit.
- Audio playback (`sound` subsystem): synthesizes classic ticks, booms and ghost/revive brushes in pure Rust (48 kHz mono WAV) and mixes embedded studio sound packs through a persistent macOS AudioToolbox mixer off the UI thread. Stays `Output::Silent` under `cargo test`, `THOUGHTBOX_SILENT` or `THOUGHTBOX_SMOKE`.
- GPUI and Metal rendering (`editor_view` and patched GPUI): `ShapedCache` caches immutable `ShapedBlock` layouts (`Rc<[(usize, WrappedLine)]>`, `Rc<[Row]>`, `total_height`) across frames, while patched `gpui_apple` executes `BackdropBlur`, `ScanShader`, `VerticalFade` and `ThemeTransition` post-process passes on Metal.

## Error and recovery flows

Thoughtbox models expected failures as explicit typed values and maps them to actionable user messages or automatic degradation rather than panicking.

### Persistence failures (`SaveRefusal`)

```text
[existing] Disk state mismatch or permission check in Storage::save()
  -> SaveRefusal::{Changed | Missing | ReadOnly | Untitled}
  -> Wrapped in io::Error (inspectable via SaveRefusal::of(&err))
  -> Unsaved edits written to Drafts/<hash>.draft instead of clobbering target
  -> Window shell displays actionable status note; next open recovers draft if disk differs
```

### AI routing and transport failures (`AiError` and `LabRunError`)

```text
[existing] Config / credential / URL validation
  -> Route::Offline(OfflineReason::{Chosen | NoKey | NoLocalServer | NotAnAddress | InTheClear})
  -> In Cloud mode with local_fallback: OfflineReason::NoKey probes Ollama/LM Studio (220ms)
     ├─ Running server with models -> upgrades to Route::Live(local)
     └─ None -> stays Route::Offline

[existing] Live HTTP/HTTPS exchange
  -> Transport / HTTP / SSE failure
  -> AiError::{Offline | Refused(Refusal) | Failed | CutShort | Cancelled | Timeout | Unreachable | Lost | Insecure | Other}
     ├─ HTTP 4xx naming unsupported parameter -> remember Part, retry without it
     ├─ CutShort (max_tokens before visible text) -> retry with up to 4x token budget
     ├─ Failure before first visible token (not Cancelled) + local_fallback -> retry once on local loopback
     ├─ AiError::Cancelled -> LabRunError::Cancelled -> quietly close Lens scan (no error toast)
     └─ Unrecovered error -> LabRunError::Failed(redacted reason)
        -> Window shell shows status note and falls back to Offline Studio heuristics
```

`Key`'s `Debug` implementation always redacts the secret, and `Refusal` strips the API key from server error strings and truncates to 140 characters before surfacing any message.

### Control socket and Review recovery

```text
[existing] CLI connection or JSON-RPC failure
  -> Server startup: StartError::{AlreadyRunning | PathTooLong | Io}
  -> Request execution: RpcError { code, message, details }
     ├─ Transient codes (not_ready, shutting_down, timeout, no_window, unknown_window, bridge_error)
     │  -> Not cached in idempotency replay table (safe to retry)
     └─ Non-transient mutating outcomes -> Cached by request id (replayed without double-applying)

[existing] Document edited underneath a ReviewItem
  -> editor::review::remap_reviews(prev_blocks, next_blocks)
     ├─ Exact prefix/suffix or single-block delta match -> shift block/offset cleanly
     ├─ Context-confirmed match (24 UTF-16 units) -> re-anchor to moved quote
     └─ Quote missing -> set Anchor.detached = true
        ├─ Apply button guarded by compute_review_apply_guards() (refuses mutation)
        └─ Undo brings quote + context back -> Anchor automatically re-attaches
```
