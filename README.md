# Thoughtbox

<picture>
  <source media="(prefers-color-scheme: dark)" srcset="./assets/thoughtbox-banner-dark.png">
  <source media="(prefers-color-scheme: light)" srcset="./assets/thoughtbox-banner-light.png">
  <img alt="Thoughtbox: Play around with ideas. A tool for thinking." src="./assets/thoughtbox-banner-dark.png">
</picture>

A native macOS writing workbench written in Rust with GPUI and Metal, built for thinking clearly and playing around with your ideas. Try the interactive demo at [thoughtbox.iurysouza.dev](https://thoughtbox.iurysouza.dev).

Keep several versions of a word, phrase, sentence or paragraph in place, fade lines out without deleting them and scan drafts with a local or cloud model. Everything saves into one plain Markdown file that other editors can still read.

- Keep nested versions of a word, phrase, sentence or paragraph in place and cycle through them with the keyboard.
- Fade text out (`Cmd+/`) instead of deleting it, or stash passages in Overflow (`Cmd+Shift+D`) and preview where they land at your cursor before inserting them in one undoable step.
- Scan drafts with Lens (`Cmd+K`) for typos, Trim cuts (10%, 20%, 30% or half) and five Marks passes (weak, long, convoluted, tone and filler). Lens detects running Ollama or LM Studio servers on loopback with zero setup, connects to Gemini, OpenAI, Anthropic, LunaRoute or custom endpoints, and falls back to local or offline heuristics automatically.
- Edit in Vim Normal, Insert, Visual and VisualLine modes with wrapped-line awareness, rebind any shortcut and collaborate with external tools through the read-and-review `thoughtbox` CLI.

## Install on macOS

Thoughtbox runs on macOS 13 or later.

### Quick install (Apple Silicon)

Install `Thoughtbox.app` and the `thoughtbox` CLI from [GitHub Releases](https://github.com/iurysza/thoughtbox-app/releases/latest) with SHA-256 verification and no Gatekeeper prompt:

```sh
curl -fsSL https://thoughtbox.iurysouza.dev/install.sh | sh
```

You can also download the latest Apple Silicon `.dmg` directly from [GitHub Releases](https://github.com/iurysza/thoughtbox-app/releases/latest).

### Build from source

Building from source works on Apple Silicon and Intel Macs and requires Xcode Command Line Tools (full Xcode is not needed because Metal shaders compile at runtime), Rust `1.100.1` via `rustup` (from `rust-toolchain.toml`), Python 3 and the GitHub CLI (`gh`).

Clone [iurysza/thoughtbox-app](https://github.com/iurysza/thoughtbox-app), fetch the pinned vendored GPUI base, apply the Metal shader patches and install the app bundle:

```sh
./setup
env -u RUSTUP_TOOLCHAIN ./pilot doctor
env -u RUSTUP_TOOLCHAIN ./scripts/install-app.sh
```

The installer builds `thoughtbox-app` and `thoughtbox` with Cargo's `dist` profile, packages `~/Applications/Thoughtbox.app` and links `~/.local/bin/thoughtbox`. Pass `--fast` for a quicker thin-LTO build, or launch a debug build directly:

```sh
env -u RUSTUP_TOOLCHAIN ./pilot build
env -u RUSTUP_TOOLCHAIN cargo +1.100.1 run --bin thoughtbox-app
```

## Work with a draft

Launch Thoughtbox from `~/Applications/Thoughtbox.app` or open a Markdown file directly:

```sh
open -a ~/Applications/Thoughtbox.app draft.md
```

Use the keyboard to explore phrasing without losing earlier takes:

- Press `Cmd+Shift+A` on a word, phrase, sentence or paragraph to open Alternatives, then press `Option+]` and `Option+[` to cycle versions in place. Press `Cmd+Shift+G` to generate AI alternatives.
- Press `Cmd+/` to fade a sentence or paragraph out while keeping it on the page, or press `Cmd+Shift+X` to stash a passage in Overflow (`Cmd+Shift+D`).
- Press `Cmd+K` to open Lens, pick a pass and press `Esc` at any time to stop a running scan. Every typo fix waits for your approval.
- Press `Cmd+P` to open the Command Palette, or press `Cmd+,` to configure Appearance, Shortcuts and local or cloud AI.
- Press `Cmd+Shift+E` to export clean Markdown, rich text or plain text containing only your active choices and no faded lines.

When a document holds stashed notes, alternative groups or review items, Thoughtbox appends an optional `<!-- overflow -->` section and a trailing `<!-- thoughtbox {...} -->` record while keeping the main prose plain Markdown.

## How a draft flows

For a single Markdown file:

```mermaid
flowchart LR
	Draft["Plain .md draft"] -->|"Cmd+Shift+A / Cmd+/"| Explore["Alternatives, ghosting and Overflow"]
	Explore -->|"Cmd+K"| Lens["Lens scan (local or cloud AI)"]
	Lens -->|"Cmd+Shift+E"| Export["Clean Markdown, rich or plain text"]
```

Lens never rewrites your prose. It marks issues or fades proposed cuts so you decide what stays.

## Review with external agents

The bundled `thoughtbox` CLI talks to the running app over `~/Library/Application Support/Thoughtbox/control.sock`. External tools can read open drafts and attach non-destructive comments or in-place suggestions without editing document text:

```sh
thoughtbox windows --json
thoughtbox read --format json
thoughtbox review comment --block 2 --body "Tighten this opening." --author "Claude"
thoughtbox review suggest --quote "very good" --replace "sharp" --body "Stronger adjective"
```

Review notes appear in the Review sidebar (`Cmd+Shift+C`), follow edits and re-attach on undo. You apply or resolve suggestions inside Thoughtbox. Run `thoughtbox --help` for batch input, focusing notes and JSON output flags.

## Documentation

Architecture and domain documentation lives under [ai-artifacts/](./ai-artifacts/README.md):

- [Knowledge base index](./ai-artifacts/README.md): routes across all project documentation.
- [Domain context glossary](./ai-artifacts/CONTEXT.md): canonical terms including Alternative Group, Ghosted Text, Overflow, Lens Pass and Review Anchor.
- [System architecture](./ai-artifacts/ARCHITECTURE.md): crate boundaries, invariants and runtime flows with Mermaid sequence diagrams.
- [Type breakdown](./ai-artifacts/TYPE-BREAKDOWN.md): core domain types, state machines, execution pipelines, side-effect boundaries and error recovery.
- [Architecture decision records](./ai-artifacts/docs/adr/INDEX.md): durable technical trade-offs backed by the codebase.
- [Vendored GPUI patch series](./patches/quiet-md/README.md): custom Metal post-process shaders and patch maintenance.

## Development

Use `./pilot` to run static gates, unit suites, headless GPUI end-to-end tests and offscreen visual golden comparisons (always strip any inherited `RUSTUP_TOOLCHAIN`):

```sh
# Static checks: rustfmt, architecture boundaries, dead-code budget, public-repo leak scan, site JS lint, GPUI patches, self-tests and clippy
env -u RUSTUP_TOOLCHAIN ./pilot check

# Unit tests for the editor crate and main package (or list all integration targets)
env -u RUSTUP_TOOLCHAIN ./pilot test
env -u RUSTUP_TOOLCHAIN ./pilot test list

# Offscreen visual golden regression suite (isolated temporary HOME, no host keychain or network)
env -u RUSTUP_TOOLCHAIN ./pilot visual

# Full verification pipeline with logs and diffs written to build/results/verify/
env -u RUSTUP_TOOLCHAIN ./pilot verify
```

### Static quality gates and exceptions

Each `./pilot check` gate can also run alone with `--only <gate>`:

- **`fmt`**: enforces `rustfmt` across `thoughtbox` and `editor`. Fix with `cargo fmt`.
- **`arch` & `dead-code`**: enforces Functional Core boundaries, `MainThreadProof` macOS FFI rules, and downward-only ceilings in `scripts/arch_baseline.json`.
- **`leaks`**: scans lines added relative to `origin/main` (plus staged, unstaged, and untracked files) for local macOS home or private temp paths (`/Users/<name>/`), `*.ts.net` hostnames, and common API/key prefixes (`sk-`, `ghp_`, `xoxb-`, `AKIA`, private key headers). For an intentional test fixture, add `leak-check: allow <reason>` on the line or register `<path>:<rule>:<substring> # <reason>` in `scripts/public_leak_allowlist.txt`.
- **`site-lint`**: runs pinned `oxlint 1.95.0` (`.oxlintrc.json`, `correctness`, `no-undef`, `no-unused-vars`) over `site/*.js`, `scripts/site-worker.js`, `scripts/site-*.mjs`, and `scripts/test-site-*.mjs`. Warm the offline cache once with `bunx oxlint@1.95.0 --version` (checked by `./pilot doctor`). Declare cross-file `<script>` globals in `.oxlintrc.json` overrides instead of disabling rules, and re-run `node scripts/site-stamp.mjs` after editing `site/`.
- **`quiet-md` & `selftests`**: verifies `refs/quiet-md` matches `patches/quiet-md` and runs self-tests for the arch, leak, test-floor, and visual-golden gates.
- **`clippy`**: enforces `[workspace.lints]` and `clippy.toml` on both default and `test-support` builds (`#![forbid(unsafe_code)]` in `crates/editor`, `unused_must_use`, `await_holding_lock`, `await_holding_refcell_ref`, `undocumented_unsafe_blocks`, and disallowed `std::thread::sleep` / `MainThreadMarker::new_unchecked`). For legitimate worker or test waits, add a narrow `#[expect(clippy::disallowed_methods, reason = "...")]` on the smallest scope rather than a module-wide `allow`.

To regenerate visual baselines after an intentional UI change, rebuild and pass `--update`:

```sh
env -u RUSTUP_TOOLCHAIN ./pilot build
env -u RUSTUP_TOOLCHAIN ./pilot visual --update
```

To run the pure document model tests directly:

```sh
env -u RUSTUP_TOOLCHAIN cargo +1.100.1 test -p editor
```

The pure zero-dependency UTF-8 document model, Alternatives tree, Vim engine and structural-sharing undo history live in `crates/editor/`. The native GPUI macOS app, Metal shaders, Lens client, settings and `thoughtbox` CLI live in `src/`. Integration, CLI and visual golden tests live in `tests/`.

## License

MIT. See [LICENSE](./LICENSE).
