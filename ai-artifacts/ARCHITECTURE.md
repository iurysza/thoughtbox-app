---
description: System boundaries, crate and subsystem topology, architectural invariants, core runtime sequence flows and verification gates for Thoughtbox.
---

# Thoughtbox architecture

Thoughtbox splits its native macOS writing workbench into a pure Functional Core and a thin Imperative Shell built on GPUI and Metal. All business rules, document mutations, keyboard precedence decisions, UI state transitions and offline heuristics live in pure Rust modules with zero UI framework dependencies, while disk I/O, network transport, audio, Keychain access and AppKit FFI live at audited edge boundaries.

See the [Domain context glossary](CONTEXT.md) for canonical terms used throughout this document, and the [Type breakdown](TYPE-BREAKDOWN.md) for concrete types, execution pipelines and error flows.

## System boundaries and dependency direction

The Cargo workspace contains two Rust packages (`editor` and `thoughtbox`) plus a vendored GPUI fork patched with custom Metal post-process shaders (`patches/quiet-md`). Dependencies point strictly inward toward the pure document model and pure state machines.

```mermaid
flowchart TB
    subgraph External["External boundaries"]
        FS["Filesystem and Drafts"]
        KC["macOS Keychain"]
        Net["Cloud HTTPS / Local Loopback"]
        AppKit["macOS AppKit and HIToolbox"]
        Audio["macOS AudioToolbox"]
        Sock["Local Unix Socket"]
        Metal["GPUI and Metal Shaders"]
    end

    subgraph Shell["Imperative shell (thoughtbox binary crate)"]
        App["App entrypoints and EffectsPort"]
        Win["Window shell and command dispatch"]
        UI["Overlays, sidebars and settings views"]
        EV["EditorView canvas and ShapedCache"]
        Design["Design primitives and motion curves"]
        Ffi["Vetted AppKit FFI (MainThreadProof)"]
        Cli["thoughtbox CLI and control server"]
    end

    subgraph Core["Functional core (zero GPUI dependencies)"]
        State["UiState, InputRouter and LabPhase"]
        Prefs["Prefs, themes and keybindings"]
        Studio["Offline Studio and Lab/Alt guards"]
        Ai["AI routing, Wire and transport watchdogs"]
        Store["Storage and DraftTarget"]
        Ctrl["Control workspace and review sync"]
        Sound["ToneSession and WAV synthesis"]
    end

    subgraph Model["Pure document crate (editor)"]
        Ed["Editor, Block, Run, VariantGroup, History, Vim, Review"]
    end

    App --> Win
    Win --> UI
    Win --> EV
    Win --> State
    Win --> Ai
    Win --> Store
    Win --> Ctrl
    Win --> Sound
    Win --> Ffi
    UI --> Design
    UI --> State
    EV --> Design
    EV --> Ed
    EV --> Metal
    Design --> Metal
    State --> Ed
    State --> Studio
    Ai --> Studio
    Ctrl --> Ed
    Cli --> Ctrl

    Store --> FS
    Ai --> KC
    Ai --> Net
    Ffi --> AppKit
    Sound --> Audio
    Cli --> Sock
```

### Workspace packages and binaries

The workspace builds four binaries from the main package alongside the reusable `editor` library:

- `editor` crate: zero-dependency pure Rust document model, three-layer Alternatives, structural-sharing undo history, Vim state machine, Markdown/HTML paste parsers, Markdown serializer and UTF-16 Review anchor remapper.
- `thoughtbox-app`: native GPUI macOS desktop editor, settings window, offscreen `--smoke` renderer and embedded Unix control-socket host.
- `thoughtbox`: standalone CLI that speaks newline-delimited JSON-RPC over the control socket to read open documents and manage non-destructive Review Items without mutating prose.
- `thoughtbox-host`: headless control-socket host binary used for CLI and protocol testing without a GUI window.
- `pixel_diff`: image comparator that checks offscreen smoke renders against visual baselines.

### Subsystem layers

Static architecture checks enforce the boundary between layers at build verification time:

- Document crate (`editor`): forbids all external runtime dependencies, including `gpui`, `serde` and `image`, and performs zero file or network I/O.
- Pure core modules in `thoughtbox` (UI state, preferences, offline Studio, sharing, sound synthesis, storage, update checks, animation math, AI client and control workspace): cannot import GPUI crates or outward UI shell modules.
- Design subsystem: provides GPUI visual primitives, focus rings, keycaps, menus and motion curves; cannot import domain or application modules.
- Reusable text input widget: cannot import document, storage, AI, Studio or control modules.
- Editor canvas subsystem (`editor_view`): renders virtualized blocks, inline pills, selection morphs, Lab marks, Review highlights and Overflow landing previews; cannot import persistence, AI transport, update or share modules.
- Window shell and UI views: coordinate pure state machines with GPUI entities, background executors and `EffectsPort`.

## Architectural invariants

Thoughtbox enforces key invariants through both Rust types and automated Python architecture gates run by `./pilot check`:

- Single source of truth for UI state: parallel open/closed booleans are replaced by discriminated unions (`ActiveOverlay`, `RightDrawer`, `LabPhase`, `AltPanelState`, `FocusTarget`) so impossible UI combinations cannot be represented.
- Non-blocking UI thread: GPUI views, chrome and window handlers forbid blocking filesystem calls, blocking channel receives and thread sleeps unless explicitly justified with an allow marker. Disk writes, AI HTTP calls, Keychain queries and update checks run on background threads or GPUI's background executor.
- Zero history cloning in UI sync: syncing the live `Editor` to the control workspace or snapshots must call `clone_without_history()` instead of full `Editor::clone()`, avoiding repeated copies of the 500-entry undo stack.
- Structural main-dispatch-queue safety for macOS AppKit FFI: raw Objective-C, AppKit and HIToolbox calls are forbidden outside three vetted boundary modules, every entry requires a runtime `MainThreadProof` (which proves both `pthread_main_np` and libdispatch's `_dispatch_main_q` label), and `dispatch_sync` is forbidden to eliminate deadlocks.
- Hermetic side-effect isolation: `EffectsPort` switches between `Live` (real OS clipboard, prefs disk writes, URL opening, audio, Keychain, network) and `Hermetic` (in-memory recorded no-ops), letting headless GPUI tests and offscreen visual goldens run with zero host side effects.
- Verified vendored GPUI patches: every modification to vendored GPUI and its Metal shaders lives as an ordered patch series verified byte-for-byte against a pinned base revision.

## Core runtime flows

### Keyboard input routing, editing and live Overflow landing preview

Every keystroke passes through a two-stage pure keyboard router (`InputRouter`) before mutating the document or triggering commands. Moving text between the main document and Overflow records a single shared undo snapshot, while focusing Overflow renders a live display-only landing preview on the main canvas without touching `Editor` or `History`.

```mermaid
sequenceDiagram
    actor Writer
    participant GPUI as GPUI Window
    participant Shell as Window Shell
    participant Router as InputRouter (Pure)
    participant Ed as Editor Crate
    participant EV as EditorView Canvas
    participant Store as Storage (Background)

    Writer->>GPUI: Press keystroke
    GPUI->>Shell: intercept_input(keystroke)
    Shell->>Router: intercept(InputContext)
    Router-->>Shell: InputDecision (Consume / Command / Pass)

    alt Intercepted by ContextMenu, active Lens or Escape
        Shell->>Shell: Apply decision and stop propagation
    else Passed to focused view
        GPUI->>EV: Handle key in Editor or Overflow editor
        alt Main editor edit
            EV->>Ed: Mutate blocks, runs or Vim state
            Ed-->>EV: Updated text_rev and content_rev
            EV->>Shell: Notify edit
            Shell->>Store: Schedule 350ms debounced DraftTarget write
        else Overflow caret or selection change
            EV->>Shell: Overflow selection changed
            Shell->>Shell: Compute take_overflow_selection(overflow, range)
            Shell->>EV: Push OverflowLanding::Preview(text)
            EV->>EV: Splice display-only text and tapered underline
        end
        opt Unhandled key bubbles to window root
            GPUI->>Shell: bubble_input(keystroke)
            Shell->>Router: bubble(InputContext, walk_key)
            Router-->>Shell: InputDecision
            Shell->>Shell: Execute fallback action
        end
    end
```

### Lens optical scan, walk and cooperative cancellation

Lens separates the passive menu (`LabMenu`) from the active pass state machine (`LabPhase`). Running a pass starts the Metal scan shader and audio bed immediately, guarantees at least one visual sweep cycle (unless reduced motion is active), runs AI transport off the UI thread with cooperative cancellation and falls back to Offline Studio heuristics if live AI is unavailable or errors out.

```mermaid
sequenceDiagram
    actor Writer
    participant Shell as Window Shell
    participant Lab as LabPhase (Pure)
    participant EV as EditorView and Metal Scan
    participant BG as Background Executor
    participant AI as AiClient and Lab AI
    participant Studio as Offline Studio

    Writer->>Shell: Pick pass in LabMenu (Typos, Trim or Marks)
    Shell->>Shell: Bump lab_run and create CancelToken
    Shell->>Lab: Transition to LabPhase::Reading
    Shell->>EV: start_lab_scan(look, motion)
    Shell->>BG: Spawn sweep timer and AI resolution task

    BG->>AI: Resolve runtime AiClient (Cloud / Local / Offline)
    AI-->>Shell: Update lab_reading_model badge

    alt Writer presses Escape or starts another pass
        Writer->>Shell: Cancel request
        Shell->>AI: CancelToken.cancel()
        Note over AI: Plain TCP closes within 200ms, curl child killed within 50ms
        Shell->>Lab: Transition to LabPhase::Closed
        Shell->>EV: stop_lab_scan()
    else Scan completes
        alt Live route active
            BG->>AI: run_with_cancel(text, kind, scope, cancel)
            AI->>Studio: Validate JSON quotes and ranges through Studio guards
            AI-->>BG: Result<Vec<Suggestion>, LabRunError>
        else Offline route
            BG-->>BG: Skip network
        end
        BG->>BG: Await sweep timer floor
        BG-->>Shell: Deliver results if lab_run still matches
        opt Live failed or route offline
            Shell->>Studio: offline_suggestions(text, kind, scope)
            Studio-->>Shell: Deterministic suggestions
        end
        Shell->>Lab: deliver(suggestions, snapshot_text)
        Lab-->>Shell: LabPhase::Proposal or LabPhase::Failed
        Shell->>EV: Paint marks, fades and floating Lens card

        loop Optional Lens Walk
            Writer->>Shell: Walk keys (n/p, g/r, f/k, d)
            Shell->>Lab: walk / step_nav / choose
            Lab-->>Shell: LabEffect (Reveal / Ghost / Apply)
            Shell->>EV: Scroll to range or apply edit to Editor
        end
    end
```

### AI provider resolution, local fallback and offline degradation

AI routing resolves credentials and endpoints once per runtime request off the UI thread, enforcing HTTPS for non-local hosts and checking macOS Keychain before environment variables. When Cloud mode has local fallback enabled, unconfigured credentials route directly to a detected local Ollama or LM Studio server, and configured Cloud calls retry once on local loopback if Cloud fails before emitting visible content.

```mermaid
sequenceDiagram
    participant Caller as Lens or Alternatives Caller
    participant Local as Local Fallback Resolver
    participant Direct as Direct Route Resolver
    participant KC as Keychain and Env
    participant Probe as Loopback Probe (220ms budget, 15s TTL)
    participant Wire as Transport (curl HTTPS / TcpStream HTTP)
    participant Studio as Offline Studio

    Caller->>Local: resolve_runtime_client(AiConfig)
    alt Provider::Local
        Local->>Probe: Probe Ollama (11434) and LM Studio (1234)
        Probe-->>Local: DetectedLocalServer or None
        Local-->>Caller: Route::Live(local) or Route::Offline(NoLocalServer)
    else Cloud provider (OpenRouter, Gemini, OpenAI, Anthropic, LunaRoute, Custom)
        Local->>Direct: resolve_direct(AiConfig)
        Direct->>KC: Lookup Keychain (with legacy migration) then env vars
        KC-->>Direct: Option<Key>
        Direct-->>Local: Route::Live(cloud) or Route::Offline(reason)
        alt Route::Offline(NoKey) and local_fallback enabled
            Local->>Probe: detect_local_cached()
            Probe-->>Local: Primary local server with models (if running)
            Local-->>Caller: Route::Live(local) or Route::Offline(NoKey)
        else Route::Live(cloud)
            Local-->>Caller: AiClient with cloud route and optional fallback probe
        end
    end

    alt Client has Route::Live
        Caller->>Wire: ask_with_fallback(Asked, CancelToken)
        Wire-->>Caller: Streamed SSE answer
        opt Cloud failed before first visible token and local_fallback enabled
            Wire->>Probe: detect_local_cached()
            Probe-->>Wire: Local Live route
            Wire->>Wire: Retry once on loopback TcpStream
        end
        opt Request refused unsupported parameter
            Wire->>Wire: Remember refused Part and retry without it
        end
    else Client is Offline or live call fails
        Caller->>Studio: Run deterministic offline heuristics
        Studio-->>Caller: Local suggestions
    end
```

### Review CLI socket IPC, anchor remapping and in-place apply

The desktop app hosts a Unix-domain socket server (`control::server`) using event-driven `poll(2)` wakeup rather than busy polling. The `thoughtbox` CLI sends newline-delimited JSON-RPC requests tagged with a per-request UUID so mutating calls are idempotent. Review anchors use UTF-16 offsets, quoted text, an FNV-1a hash and 24-unit context windows so comments follow edits, detach when quoted text disappears and re-attach on undo.

```mermaid
sequenceDiagram
    actor Agent as External Agent / User
    participant CLI as thoughtbox CLI
    participant Server as Control Socket Server
    participant WS as Control Workspace (Mutex)
    participant Win as AppWindow Shell
    participant Ed as Editor Crate

    Agent->>CLI: thoughtbox review suggest --block ... --quote ...
    CLI->>Server: Connect Unix socket + JSON-RPC line with request id
    Server->>Server: Validate method and check idempotency replay cache
    Server->>WS: Handle review.suggest on target window
    WS->>WS: Build UTF-16 Anchor (quote, FNV-1a hash, 24-unit context)
    WS-->>Server: Ok(created ReviewItem)
    Server-->>CLI: JSON-RPC response line

    Win->>WS: Sync active reviews into UI sidebar and Editor metadata
    Note over Win,Ed: When writer edits document text
    Win->>WS: sync_from_editor(source) via clone_without_history()
    WS->>Ed: remap_reviews(prev_blocks, next_blocks)
    Ed-->>WS: Shifted, detached or re-attached ReviewItems

    Agent->>Win: Writer clicks Apply or presses Return in Review sidebar
    Win->>Ed: resolve_byte_range(lines, text, item)
    alt Anchor still matches exact quote
        Win->>Ed: replace_range(byte_range, replacement)
        Win->>WS: Mark ReviewItem status = Applied and advance active item
        Win->>Win: Trigger applied highlight flash and schedule draft save
    else Anchor detached or drifted
        Win->>Win: Show status error note without mutating document
    end
```

## Custom GPUI and Metal rendering pipeline

Thoughtbox builds against a pinned vendored GPUI checkout patched with four Metal post-process shaders (`patches/quiet-md`):

- `BackdropBlur`: frosted-glass blur behind translucent windows and popovers.
- `ScanShader`: optical Lens scanning beam across the text bounds (`Beam`, `Liquid`, `Prism`, `Comet`) with full-width margins.
- `VerticalFade`: dual-source blended scroll fades at top and bottom viewport edges.
- `ThemeTransition`: private GPU snapshot capture plus radial iris bloom when switching themes.

Text shaping runs through a 256-entry cross-frame LRU `ShapedCache` inside `editor_view`. Lookups hash borrowed inputs (text, placeholder, styled runs, typography spec, wrap width and display scale factor) and verify structural equality with zero heap allocations on cache hits.

Because Thoughtbox compiles Metal shaders at runtime (`runtime_shaders` feature) so builds succeed without full Xcode, the app warms the Metal device, shader library and render pipelines on a background thread at process startup while main-thread AppKit and input-source setup runs in parallel.

## Verification architecture

`./pilot verify` executes the standalone verification pipeline without screen takeover or host contamination:

- Static gates (`./pilot check`): checks `rustfmt`, enforces layer import boundaries and UI-thread blocking-I/O budgets, checks `dead_code` budgets against a committed baseline, scans added lines for public-repo leaks, verifies `refs/quiet-md` matches the base SHA plus `patches/quiet-md` byte-for-byte, runs Python gate self-tests and runs Clippy with `-D warnings` on both default and `test-support` builds.
- Unit and property suites: runs `editor` tests (including fuzzers and golden format cases) and `thoughtbox` unit tests (including the 3,600-cell keyboard precedence matrix).
- Headless GPUI integration suites: automatically discovers every integration test target under `tests/`, launching hermetic GPUI windows via `EffectsPort::Hermetic` and asserting against read-only `UiSnapshot` state.
- Offscreen visual golden regression (`./pilot visual`): renders 23 screens in parallel via `thoughtbox-app --smoke` inside isolated temporary `HOME` directories (`THOUGHTBOX_KEYCHAIN=off`, AI env stripped) and verifies pixel accuracy with `pixel_diff`.
- Test floor guard: confirms passing test counts never drop and ignored counts never rise compared to the committed floor.
