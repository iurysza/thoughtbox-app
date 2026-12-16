# Thoughtbox

Thoughtbox is a native macOS writing workbench written in Rust with GPUI and Metal. It is built for thinking clearly and playing around with your ideas while keeping your writing in readable Markdown files.

## What Thoughtbox does

- In-place alternatives: store multiple versions of a word, phrase, sentence or paragraph and cycle through them without losing nested alternatives inside outer scopes.
- Ghosting and overflow: fade text instead of deleting it, stash passages into the Overflow drawer and preview where stashed text lands on the page before inserting it in one undoable step.
- Lens scanning: run optical AI passes (Typos, Trim and five Marks passes for weak, long, convoluted, tone and filler prose) that mark or fade passages without rewriting your voice. Every typo fix waits for your approval.
- Local and cloud AI with automatic fallback: detect running Ollama or LM Studio servers on loopback with zero setup, or connect to Google Gemini, OpenAI, Anthropic, LunaRoute or a custom endpoint. When cloud is unconfigured or fails before streaming, Thoughtbox falls back to a local server and then to built-in offline heuristics.
- Vim mode: edit in Normal, Insert, Visual and VisualLine modes with wrapped-line layout awareness.
- Review sidebar and CLI: inspect open drafts and attach non-destructive comments or in-place suggestions from external tools over a local Unix socket with the `thoughtbox` CLI. Review anchors follow edits and re-attach on undo.

## File format

Thoughtbox saves plain Markdown files that other editors can read. When a document contains stashed notes, alternative groups or review items, Thoughtbox appends an optional `<!-- overflow -->` section and a trailing `<!-- thoughtbox {...} -->` metadata record.

## Prerequisites

- macOS with Apple Silicon or Intel and Xcode Command Line Tools (full Xcode is not required because Metal shaders compile at runtime).
- Rust toolchain `1.100.1` via `rustup` (declared in `rust-toolchain.toml`).
- Python 3 and `gh` CLI for initial vendored GPUI setup and verification scripts.

## Setup and build

1. Fetch the pinned vendored GPUI checkout and apply Thoughtbox's Metal shader patches:

```sh
./setup
```

2. Verify your environment and toolchain (strip any inherited `RUSTUP_TOOLCHAIN` so `./pilot` uses the pinned toolchain):

```sh
env -u RUSTUP_TOOLCHAIN ./pilot doctor
```

3. Build the workspace binaries (`thoughtbox-app`, `thoughtbox`, `thoughtbox-host` and `pixel_diff`):

```sh
env -u RUSTUP_TOOLCHAIN ./pilot build
```

4. Launch the desktop app in debug mode:

```sh
env -u RUSTUP_TOOLCHAIN cargo +1.100.1 run --bin thoughtbox-app
```

## Verification and tests

Use `./pilot` to run static gates, unit suites, headless GPUI end-to-end tests and offscreen visual golden comparisons.

```sh
# Static checks: rustfmt, architecture boundaries, dead-code budget, GPUI patches, self-tests and clippy
env -u RUSTUP_TOOLCHAIN ./pilot check

# Unit tests for the editor crate and main package
env -u RUSTUP_TOOLCHAIN ./pilot test

# List every discovered integration test target
env -u RUSTUP_TOOLCHAIN ./pilot test list

# Offscreen visual golden regression suite (isolated temporary HOME, no host keychain or network)
env -u RUSTUP_TOOLCHAIN ./pilot visual

# Full verification pipeline with logs and diffs written to build/results/verify/
env -u RUSTUP_TOOLCHAIN ./pilot verify
```

To regenerate visual baselines after an intentional UI change, rebuild and pass `--update`:

```sh
env -u RUSTUP_TOOLCHAIN ./pilot build
env -u RUSTUP_TOOLCHAIN ./pilot visual --update
```

To run the pure document model tests directly:

```sh
env -u RUSTUP_TOOLCHAIN cargo +1.100.1 test -p editor
```

## Documentation

Architecture and domain documentation lives under [ai-artifacts/](ai-artifacts/README.md):

- [Knowledge base index](ai-artifacts/README.md) routes you across all project documentation and historical archives.
- [Domain context glossary](ai-artifacts/CONTEXT.md) defines canonical Thoughtbox terms such as Alternative Group, Ghosted Text, Overflow, Lens Pass and Review Anchor.
- [System architecture](ai-artifacts/ARCHITECTURE.md) explains crate boundaries, invariants and runtime flows with Mermaid sequence diagrams.
- [Type breakdown](ai-artifacts/TYPE-BREAKDOWN.md) maps core domain types, state machines, execution pipelines, side-effect boundaries and error recovery.
- [Architecture decision records](ai-artifacts/docs/adr/INDEX.md) capture durable technical trade-offs backed by the codebase.
- [Vendored GPUI patch series](patches/quiet-md/README.md) documents the custom Metal post-process shaders and how patches are maintained.
