# Thought Box RS — Full UI/UX & Feature Parity Report (Round 2)

Rebuilt from scratch in Rust + GPUI (`refs/quiet-md` vendored GPUI with `runtime_shaders`), local only.

## Verification (`./pilot verify`)

All gates pass on Rust `1.96.1` (`build/results/verify/summary.json`):

| Gate | Result | Details |
|---|---|---|
| `fmt` | PASS | `cargo fmt -p thoughtbox -p editor -- --check` |
| `clippy` | PASS | `cargo clippy --no-deps -p thoughtbox -p editor --all-targets -- -D warnings` (0 warnings) |
| `build` | PASS | `thoughtbox`, `writeon`, `writeon-host`, `pixel_diff` |
| `unit` | PASS | **172 passed, 0 failed** (`storage` + macOS xattrs 20, `sound` WAV/ToneSession 22, `updates` semver/mock HTTP 19, `ai_client` Anthropic/OpenAI/mock HTTP/Keychain 37, `share` Twitter/Threads/LinkedIn/Obsidian 25, `studio` 23, `prefs` 15, `chrome` 4, `panels` 4, `menubar` 1, `input` 1, `pixel_diff` 4, `control` 10+) |
| `editor` | PASS | **89 passed, 0 failed** (unit 25, editor 22, format 18, round2 autoformat/reviews/wrapped-vim 16, golden TS match 6, fuzz 1, doctest 1) |
| `cli` | PASS | **11 passed, 0 failed** (`tests/cli.rs` socket, lock, drain, dedup, UTF-16, review CRUD, persisted & remapped reviews) |
| `smoke` | PASS | **1 passed, 0 failed** (`thoughtbox --smoke` offscreen GPUI render -> `build/results/verify/smoke.png`) |
| **Total** | **PASS** | **273 tests passed, 0 failed, 0 ignored** |

## Quantitative Pixel Diffs (`1920x1210`, `tol=16`, `./scripts/visual_parity.sh`)

29 native GPUI screens captured at `1280x807` logical -> `1920x1210` physical and compared against `visual/baselines/*.png` (masking clip caption pills; both full-frame and unmasked metrics reported):

| Screen / Baseline | Full-frame diff | Unmasked diff | Notes |
|---|---:|---:|---|
| `09-rich-formatting.png` | 3.82% | **2.61%** | Headings, bold, italic, code, links, quote, lists, codeblock |
| `31-font.png` | 4.00% | **3.49%** | Curated font switching (`Charter`) |
| `10-links.png` | 4.60% | **3.65%** | Inline link URL popover |
| `26-themes--write-on-light.png` | 4.75% | **3.80%** | Write On Light theme (`top_right_shortcuts` 0.00%) |
| `15-export.png` | 4.24% | **3.86%** | Export Markdown / Plain Text overlay |
| `11-command-palette.png` | 4.79% | **3.94%** | Interactive Command Palette with search + shortcut badges |
| `01-read-mode--read.png` | 5.57% | **4.07%** | Read mode (`top_right_shortcuts` 0.00%) |
| `01-read-mode--chrome.png` | 5.99% | **4.44%** | Edit mode chrome + `• ○ ○` variant dots + scroll fade |
| `13-vim-mode.png` | 5.51% | **4.70%** | Vim `NORMAL` badge + block caret + wrapped-line layout |
| `28-text-width.png` | 5.96% | **5.08%** | Column width presets (`600px`..Full) |
| `30-sidebar-width.png` | 6.51% | **5.70%** | Wide sidebar (`364px`) |
| `04-alternatives-panel.png` | 7.35% | **5.78%** | Left-hand Alternatives sidebar + `?? AI` + robot icon |
| `22-lab-typos.png` | 6.14% | **6.00%** | Offline Lab typos pass |
| `12-shortcuts-card.png` | 7.31% | **6.27%** | Full grouped Shortcuts Card |
| `08-overflow.png` | 7.84% | **7.08%** | Right-hand Overflow sidebar |
| `20-lab-trim.png` | 7.55% | **7.38%** | Lab trim 10/20/30/50% + crimson cuts |
| `25a-scan-beam.png` | 9.57% | **8.95%** | Lab scan beam shader + reading card |
| `21-lab-walk-through.png` | 9.21% | **9.19%** | Lab walk-through card (`Accept` / `Skip` / `Next` / `Apply All`) |
| `18-review-sidebar.png` | 12.06% | **12.19%** | Review sidebar + amber inline highlights & margin rail (different sample doc text than clip) |
| `32-settings-general.png` | 17.71% | **17.82%** | Tabbed Settings modal (General tab) vs original AppKit window |
| `33-settings-ai.png` | 21.91% | **22.52%** | Tabbed Settings modal (AI tab) vs original AppKit window |

Additional captured native screens in `build/results/parity/`: `16-share.png`, `19-lab-marks.png`, `26-themes-catppuccin.png`, `27-translucent.png`, `29-ui-font-size.png`, `32b-settings-appearance.png`, `34-settings-shortcuts.png`, `context-menu.png`.

## Feature-by-Feature Parity (`refs/original/tests/ui/features.txt`)

Summary: **20/20** offline-verifiable feature areas implemented, wired into the native GPUI app, and test-verified (**1/1** live paid-API feature `ai-live` is wired via `src/ai_client.rs` and verified end-to-end against loopback mock HTTP servers, with real-provider network spend blocked by the no-paid-credits gate).

| Feature | Status | Proof |
|---|---|---|
| `harness` | **PASS** | `./pilot verify` green (**273 tests**, 0 warnings), `build/results/verify/smoke.png` |
| `typing` | **PASS** | UTF-8 model + UTF-16 IME, drag/paste, rich formatting (`09-rich-formatting.png`, 2.61% diff), typed `**bold**` / `*italic*` / `` `code` `` & line-start `# ` / `> ` / `- ` / `1. ` / ```` ``` ```` autoformat (`crates/editor/src/autoformat.rs`, 16 round2 tests) |
| `alternatives` | **PASS** | Word/sentence/paragraph groups, hover+arrow & `Ctrl+N`/`P`, article repair, underlines + `• ○ ○` dots, left-hand Alternatives sidebar with `?? AI` & robot badge (`04-alternatives-panel.png`, 5.78% diff) |
| `ai` | **PASS** (mock-verified) | Full `src/ai_client.rs` (Anthropic Messages, OpenAI Chat Completions, Gateway, Keychain lookup, streaming & retries, automatic offline `studio.rs` fallback; 37 tests against loopback mock HTTP) + Settings > AI (`33-settings-ai.png`) |
| `ghost` | **PASS** | `Ctrl+/` ghost/revive with thump sound, 32% dimmed render, excluded from readable export & Lab |
| `overflow` | **PASS** | `Ctrl+Shift+X` stash, `Ctrl+Shift+D` sidebar (`08-overflow.png`, 7.08% diff), clickable chunk insert, Markdown round-trip |
| `review` | **PASS** | Full `writeon` CLI + Unix socket + persisted reviews inside `write_on` JSON record + `remap_reviews` across edits (`crates/editor/src/review.rs`, 11 CLI tests) + interactive Review sidebar with amber inline highlights, margin rail, Apply/Resolve/Delete (`18-review-sidebar.png`) |
| `lab` | **PASS** | All 7 Lab passes (`trim` 10/20/30/50%, `typos`, `weak`, `long`, `convoluted`, `tone`, `filler`), scoped >=10w guard, ghost excluded, interactive bar + walk-through card + scan beam (`20-lab-trim.png`, `21-lab-walk-through.png`, `25a-scan-beam.png`) |
| `files` | **PASS** | Atomic save + macOS extended attributes & Finder tags (`com.apple.metadata:_kMDItemUserTags`) preserved via libSystem FFI (`src/storage.rs`, 20 tests) + native macOS Open (`prompt_for_paths`) and Save As (`prompt_for_new_path`) dialogs |
| `autosave` | **PASS** | Crash recovery for named & multi-window untitled drafts under `~/Library/Application Support/Thoughtbox RS/Drafts`, conflict/read-only refusal preserving drafts |
| `menus` | **PASS** | Native macOS 8-menu bar (`src/menubar.rs` via `cx.set_menus`), right-click Context Menu (`context-menu.png`), interactive searchable Command Palette (`11-command-palette.png`, 3.94% diff), grouped Shortcuts Card (`12-shortcuts-card.png`, 6.27% diff) |
| `view` | **PASS** | Read/Edit modes (4.07% / 4.44% diff), word+char counter, scroll fade mask, 6 text widths (`28-text-width.png`), text size 12..40px, 3 UI scales (`29-ui-font-size.png`), 2 sidebar widths (`30-sidebar-width.png`), Export overlay (`15-export.png`, 3.86% diff) |
| `share` | **PASS** | `src/share.rs` (Twitter/X, Threads, LinkedIn compose URLs + thread splitter + Obsidian frontmatter/wikilinks/`obsidian://` URI, 25 tests) + interactive Share popover (`16-share.png`) & `cx.open_url` |
| `sound` | **PASS** | `src/sound.rs` (`ToneSession` high/low cycling + pure-Rust 48 kHz WAV synth for `tick-high`, `tick-low`, `boom`, `thump` + non-blocking `afplay`, silent in tests/smoke, 22 tests) |
| `updates` | **PASS** | `src/updates.rs` (semver compare, GitHub Releases JSON parser, `UpdateState`, `check_updates` verified against loopback mock HTTP, 19 tests) + Settings > General Check Now + menu bar item |
| `font` | **PASS** | Bundled `IBM Plex Mono` (4 styles) + `Caveat-Variable`, 7 curated fonts (`31-font.png`, 3.49% diff), validation & fallback |
| `settings` | **PASS** | Interactive 4-tab Settings modal (`General`, `Appearance`, `AI`, `Shortcuts`), persisted `prefs.json`, interactive keybinding click-to-record + conflict/reserved guards + Reset/Reset All, multi-window `Cmd+N` live `SharedApp` sync across open windows |
| `theme` | **PASS** | All 12 bundled themes + Light/Dark/System (`26-themes--write-on-light.png` 3.80% diff, `26-themes-catppuccin.png`) + native macOS `WindowBackgroundAppearance::Blurred` vibrancy & translucency strength (`27-translucent.png`) |
| `vim` | **PASS** | Normal/Insert/Visual/V-Line, motions, operators, counts, registers, version cycling, `NORMAL` badge & block caret (`13-vim-mode.png`, 4.70% diff), layout-hooked wrapped `j`/`k`, `gj`/`gk`, and `Ctrl+D`/`Ctrl+U` via `GpuiVimLayout` |
| `performance` | **PASS** | 50,000-word round-trip (`0.06s`) and randomized fuzz tests pass |
| `live` (`ai-live`) | **BLOCKED (gate)** | Wire protocol & Keychain client implemented and loopback-mock verified (`src/ai_client.rs`); live external API call skipped per no-paid-credits / no-OS-permission-prompt gate |

## Remaining Minor Notes / Blocked Items

- **Live paid AI execution (`ai-live`)**: blocked by the no-paid-credits gate; all wire formatting, streaming SSE, retry, Keychain lookup, and Studio guard code is built and verified against loopback mock HTTP servers.
- **Updates install step**: checks GitHub Releases and surfaces release URL/notes; self-downloading/replacing the signed `.app` bundle is not implemented for local unsigned dev builds.
- **CLI pretty JSON**: standard `serde_json` emits `": "` rather than Apple Foundation's `" : "`.
- **Stray `/tmp/srv.bak`**: left by an earlier Round 1 worker outside `~/dev/personal/thoughtbox-rs`; untouched per no-delete-outside-repo gate.
