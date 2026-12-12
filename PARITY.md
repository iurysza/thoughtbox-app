# Thought Box RS — Parity & Verification Report

Rebuilt from scratch in Rust + GPUI (`refs/quiet-md` vendored GPUI with `runtime_shaders`), local only.

## Verification (`./pilot verify`)

All gates pass on Rust `1.96.1` (`build/results/verify/summary.json`):

| Gate | Result | Details |
|---|---|---|
| `fmt` | PASS | `cargo fmt -p thoughtbox -p editor -- --check` |
| `clippy` | PASS | `cargo clippy --no-deps -p thoughtbox -p editor --all-targets -- -D warnings` (0 warnings) |
| `build` | PASS | `thoughtbox`, `writeon`, `writeon-host`, `pixel_diff` |
| `unit` | PASS | 82 passed, 0 failed (`prefs` 15, `storage` 16, `studio` 23, `chrome` 3, `input` 1, `control` 20, `pixel_diff` 4) |
| `editor` | PASS | 59 passed, 0 failed (unit, editor, format, 50k-word perf, fuzz, golden TS match, doctest) |
| `cli` | PASS | 10 passed, 0 failed (`tests/cli.rs` socket, lock, drain, dedup, UTF-16, review CRUD, errors) |
| `smoke` | PASS | 1 passed, 0 failed (`thoughtbox --smoke` offscreen GPUI render -> `build/results/verify/smoke.png`) |
| **Total** | **PASS** | **152 tests passed, 0 failed, 0 ignored** |

## Quantitative Pixel Diffs (`1920x1210`, `tol=16`)

Captured via `./scripts/visual_parity.sh` against `visual/baselines/*.png` (masking clip caption pills; both full-frame and unmasked metrics reported):

| Baseline | Full-frame diff | Unmasked diff | Notable regions | Diff artifact |
|---|---:|---:|---|---|
| `01-read-mode--read.png` | 5.57% | **4.07%** | `top_right_shortcuts` 0.00%, `top_left_wordcount` 1.65% | `build/results/parity/01-read-mode--read.diff.png` |
| `01-read-mode--chrome.png` | 5.99% | **4.44%** | `top_right_shortcuts` 0.00%, `bottom_left_files` 4.44%, `bottom_right_panels` 6.00% | `build/results/parity/01-read-mode--chrome.diff.png` |
| `26-themes--write-on-light.png` | 4.75% | **3.80%** | `top_right_shortcuts` 0.00%, `top_left_wordcount` 1.45% | `build/results/parity/26-themes--write-on-light.diff.png` |
| `04-alternatives-panel.png` | 8.39% | **6.88%** | Alternatives sidebar + variant dots | `build/results/parity/04-alternatives-panel.diff.png` |
| `08-overflow.png` | 7.49% | **6.72%** | Overflow sidebar + clips | `build/results/parity/08-overflow.diff.png` |
| `20-lab-trim.png` | 7.55% | **7.38%** | Lab bar + crimson trim marks | `build/results/parity/20-lab-trim.diff.png` |
| `18-review-sidebar.png` | 10.58% | **10.66%** | Review sidebar (different sample text than clip) | `build/results/parity/18-review-sidebar.diff.png` |

## Feature-by-Feature Parity (`refs/original/tests/ui/features.txt`)

Summary: **16/20** full/substantive parity, **2/20** partial (`ai` offline-only, `share` UI popover), **2/20** unported (`sound`, `updates`). `live` (`ai-live`) excluded by offline gate.

| Feature | Status | Evidence / Notes |
|---|---|---|
| `harness` | PASS | `./pilot verify` green (152 tests), `build/results/verify/smoke.png` |
| `typing` | PASS (gap: autoformat) | UTF-8 model + UTF-16 IME, drag/paste/formatting (`09-rich-formatting.png`); typed `**bold**` autoformat not implemented |
| `alternatives` | PASS | Word/sentence/paragraph groups, hover+arrow & `Ctrl+N`/`P`, article repair, signature underlines + dots (`04-alternatives-panel.png`, 6.88% diff) |
| `ai` | PARTIAL (offline) | Offline deterministic AI alternatives + guards (`src/studio.rs`, `Ctrl+Shift+G`); no live network providers |
| `ghost` | PASS | `Ctrl+/` ghost/revive, 32% dimmed render, excluded from readable export and Lab passes |
| `overflow` | PASS | `Ctrl+Shift+X` stash, `Ctrl+Shift+D` sidebar (`08-overflow.png`, 6.72% diff), `<!-- overflow -->` round-trip |
| `review` | PASS (in-memory) | Full `writeon` CLI + socket server + Review sidebar (`18-review-sidebar.png`) + 10 CLI tests; reviews stay in memory and do not remap across manual edits |
| `lab` | PASS (offline) | All 7 modes (`trim` 10/20/30/50%, `typos`, `weak`, `long`, `convoluted`, `tone`, `filler`), scoped >=10w guard, ghost excluded (`20-lab-trim.png`, 7.38% diff) |
| `files` | PASS (gaps noted) | Atomic save, symlink & permission preservation, external-change/read-only refusal (16 storage tests); Finder tags/xattrs and native Open/Save-As dialogs not wired |
| `autosave` | PASS | Drafts under `~/Library/Application Support/Thoughtbox RS/Drafts`, crash recovery for named & untitled windows, clean-draft pruning |
| `menus` | PASS (in-window) | Command Palette (`11-command-palette.png`), Shortcuts Card (`12-shortcuts-card.png`), keybinding table; native macOS menubar & right-click menu not wired |
| `view` | PASS | Read/Edit modes (`01-read-mode--read.png` 4.07%, `01-read-mode--chrome.png` 4.44%), word+char counter, scroll fade mask, 6 widths, text size 12..40px, 3 UI scales, Export (`15-export.png`) |
| `share` | PARTIAL | Share popover rendered (`16-share.png`); OS share sheet / Obsidian vault write not wired |
| `sound` | GAP | Audio playback not ported |
| `updates` | GAP | Auto-update checker not ported |
| `font` | PASS | Bundled IBM Plex Mono (4 styles) + Caveat-Variable, 7 curated fonts, fallback validation |
| `settings` | PASS (single-window) | Settings overlay (`32-settings-general.png`), persisted `prefs.json`, keybinding conflict/reserved guards (15 tests); click-to-rebind UI and multi-window sync not wired |
| `theme` | PASS (gap: vibrancy) | All 12 themes with derived color mixing (`26-themes--write-on-light.png` 3.80%, `26-themes-catppuccin.png`), Light/Dark/System; NSVisualEffectView translucency not wired |
| `vim` | PASS (gap: wrapped) | Normal/Insert/Visual/V-Line, motions, operators, counts, registers, version cycling, `NORMAL` badge & block caret (`13-vim-mode.png`), golden-matched; wrapped `j`/`k` and `Ctrl+D`/`U` not ported |
| `performance` | PASS | 50,000-word round-trip (`0.06s`) and fuzz tests pass |
| `live` | N/A | Excluded by offline / no-paid-credits gate |

## Known Gaps

1. Editor: typed `**bold**` autoformat, wrapped-line Vim `j`/`k` & `Ctrl+D`/`U`, and review-anchor remapping across manual edits.
2. Storage & macOS integration: Finder tags/xattrs, native Open/Save-As sheets, native macOS menubar/context menu, NSVisualEffectView window translucency, multi-window settings sync.
3. CLI: reviews live in memory (not persisted to disk), pretty JSON uses `": "` rather than Apple's `" : "`.
4. Unported features: `sound`, `updates`, live Share/Obsidian export, live network AI providers.
5. Leftover `/tmp/srv.bak` from earlier CLI worker (outside repo, untouched per gate).
