# Thoughtbox Quantitative Geometry & Typography

Source of truth: `~/dev/oss/thoughtbox-app` (`Sources/WriteOn/DocumentWindowController.swift`, `web/styles/*.css`, `web/themes/*.json`, `web/src/theme.ts`, `web/src/textsize.ts`, `web/src/textwidth.ts`, `web/src/uisize.ts`, `web/src/sidebarwidth.ts`) cross-checked against extracted 1920x1210 frames in `visual/baselines/`.

## 1. Window & Viewport Scale

- App default window size (`DocumentWindowController.referencePageSize`): **1548 x 976** logical px (min **720 x 480**).
- macOS titlebar: **28 px** transparent full-size content view (`titleVisibility = .hidden`).
- Feature clips (`37` MP4s): **1920 x 1210 px** at 30 fps.
  - Pixel measurements on `01-read-mode--chrome.png` and `26-themes--write-on-light.png` confirm the clips were captured at **1280 x 806.67 logical px @ 1.5x scale**:
    - Body column: `x = 374..1539 px` (`width = 1166 px` -> `777.3 logical px`, matching `--column: 780px` centered at `(1280 - 780)/2 = 250px * 1.5 = 375px`).
    - Top-right keyboard icon: `x = 1848..1885, y = 77..103` -> `right = 23.3px, top = 51.3px` (matching `right: 22px`, `top: 28 + 23 = 51px`).
    - Bottom-right review / overflow icons: `bottom = 24.0px`, `right = 61.3px / 23.3px` (matching `bottom: 23px`, `right: 60px / 22px`).
  - Note: Clip videos also include white caption pills near the bottom center (typically `y ~ 1090..1165`) and drawn arrow cursors in some frames. Use `--mask` in `pixel_diff` when comparing against captioned clip frames, and always report unmasked and masked diffs separately.

## 2. Editor Column & Vertical Rhythm

- Column width: `min(780px, 100% - 88px)` (`--column: 780px`, `--gutter: 44px`).
- Width presets: Narrow `600px`, Compact `680px`, Default `780px`, Wide `920px`, Wider `1120px`, Full `100%`.
- Page padding: top `calc(18vh + 0.85px)`, bottom `45vh`.
- Scroll fade mask: transparent `0..53px`, fade to opaque `53..96px`, opaque middle, fade out `calc(100% - 96px)..calc(100% - 53px)`.
- Tab width: `4` spaces.

## 3. Fonts & Typography

Converted TrueType fonts live in `assets/fonts/` (with `LICENSE-IBM-Plex.txt` and `LICENSE-Caveat.txt`):

| File | Family | Weight / Style | UPM | Ascent / Descent | Advance (`M`) |
|---|---|---|---:|---:|---:|
| `assets/fonts/IBMPlexMono-Regular.ttf` | `IBM Plex Mono` | 400 normal | 1000 | 1025 / -275 | 600 |
| `assets/fonts/IBMPlexMono-Bold.ttf` | `IBM Plex Mono` | 700 normal | 1000 | 1025 / -275 | 600 |
| `assets/fonts/IBMPlexMono-Italic.ttf` | `IBM Plex Mono` | 400 italic | 1000 | 1025 / -275 | 600 |
| `assets/fonts/IBMPlexMono-BoldItalic.ttf` | `IBM Plex Mono` | 700 italic | 1000 | 1025 / -275 | 600 |
| `assets/fonts/Caveat-Variable.ttf` | `Caveat` | 400..700 normal | 1000 | 960 / -300 | 720 |

- Body prose: `IBM Plex Mono` 400, **20px / 36px** (range 12..40px step 2; `line = round(size / 20 * 36)`). At 20px, monospace advance is **12.0px** (**65 columns** in 780px).
- Headings (`weight: 700`, `--heading-color` = 82% text + 18% accent):
  - H1: `1.5em` (30px), line-height `1.32` (39.6px), letter-spacing `-0.025em`
  - H2: `1.25em` (25px), line-height `1.38` (34.5px), letter-spacing `-0.02em`
  - H3: `1.1em` (22px), line-height `1.45` (31.9px), letter-spacing `-0.012em`
  - H4–H6: `1.02em` (20.4px), line-height `1.55` (31.6px), letter-spacing `-0.02em`
- Chrome typography (`--ui-scale`: `0.88` small, `1.0` default, `1.18` large):
  - `#wordcount`: `IBM Plex Mono` 400, `10.72px / 16px`, letter-spacing `0.055em`
  - `#vim-mode`: `IBM Plex Mono` 400, `10.72px / 16px`, letter-spacing `0.08em`
  - `#lab`: `IBM Plex Mono` 400, `10px / 28px`, letter-spacing `1.74px`
  - `#toggle-overflow` (`XYZ`): `IBM Plex Mono` 700, `10px / 1`
  - `#tooltip`: `IBM Plex Mono` 400, `9.92px / 14px`, letter-spacing `0.045em`
  - Panel titles (`Word / Sentence / Paragraph`, `Overflow`, `Review`): `Caveat` 400, `20.2px / 28px`

## 4. UI Chrome Positions (Logical px)

In read mode (`read == true`), only `#wordcount` is visible; all `.chrome` controls are hidden.

| Control | Anchor | Size | Default Color (Dark / Light) |
|---|---|---|---|
| `#wordcount` | `left: 16`, `top: 48` (`28 + 20`), pad `3.5 8 4.5 8` | auto | `#26293c` / `#d9d4d1` |
| `#vim-mode` | `left: 16`, `top: 70` (`28 + 22 + 20`), pad `2 8` | auto | `#575763` / `#b1abad` (`accent` in normal/visual) |
| `#open-shortcuts` | `right: 22`, `top: 51` (`28 + 23`) | `26 x 18` | `#635b62` / `#989398` |
| `#save` | `left: 21`, `bottom: 22` | `20 x 20` | `#635b62` / `#989398` |
| `#open` | `left: 55`, `bottom: 22` | `20 x 20` | `#635b62` / `#989398` |
| `#share` | `left: 91`, `bottom: 22` | `20 x 20` | `#635b62` / `#989398` |
| `#lab` | `left: 50% - 23`, `bottom: 13` | `46 x 26` | label `#847c83`/`#78727c`, dash `#605f69`/`#a8a3a6` |
| `#toggle-alternates` | `left: 50% + 37`, `bottom: 17` | `26 x 18` | `#817cd4` / `#5a54c4` (active default) |
| `#toggle-review` | `right: 60`, `bottom: 23` | `26 x 18` | `#635b62` / `#989398` |
| `#toggle-overflow` | `right: 22`, `bottom: 23` | `26 x 18` | `#635b62` / `#989398` |

## 5. Theme Palettes (Write On Dark & Write On Light)

Write On Light optional tokens are derived via `round(mix(bg, base[from], amount))` from `web/src/theme.ts`:

| Token | Write On (Dark) | Write On Light |
|---|---|---|
| `bg` | `#050a1c` | `#f6f1ea` |
| `text` | `#f5d1c0` | `#2a2438` |
| `accent` | `#817cd4` | `#5a54c4` |
| `sentence_dot` | `#c29abe` | `#8f4f88` |
| `paragraph_dot` | `#c88d6c` | `#b0683f` |
| `lab` | `#c81042` | `#c81042` |
| `panel` | `#0a0f1f` | `#efe9e0` |
| `popover` | `#121522` | `#fbf8f3` |
| `popover_edge` | `#232735` | `#ddd5c9` |
| `edge` | `#1f2334` | `#ded8d5` |
| `dim_icon` | `#635b62` | `#989398` |
| `dim_text` | `#857b82` | `#78727c` |
| `faint` | `#26293c` | `#d9d4d1` |
| `faint_lit` | `#575763` | `#b1abad` |
| `tip` | `#5a5b6a` | `#ada7aa` |
| `lab_label` | `#847c83` | `#78727c` |
| `lab_dash` | `#605f69` | `#a8a3a6` |
| `hover` | `#98a8e2` | `#5a54c4` |
| `paragraph_bar` | `#805448` | `#cc9f83` |
| `ring` | `#6c6879` | `#a09b9f` |
| `review` | `#e8b356` | `#b87210` |
| `review_ins` | `#74c68a` | `#268048` |
