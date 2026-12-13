#!/usr/bin/env bash
# Capture native GPUI renders at exact 1920x1210 baseline dimensions (1280x807 logical)
# across every screen and feature state, and compare against visual/baselines/ with pixel_diff.
set -euo pipefail

ROOT="$(cd "$(dirname "${BASH_SOURCE[0]}")/.." && pwd)"
cd "$ROOT"

OUT="$ROOT/build/results/parity"
mkdir -p "$OUT"

APP="${THOUGHTBOX_BIN:-$ROOT/target/debug/thoughtbox}"
DIFF="${PIXEL_DIFF_BIN:-$ROOT/target/debug/pixel_diff}"

cat > "$OUT/light-sample.md" << 'EOF'

# Notes from a long run

The best ideas show up on long runs, not at the desk.

I come home with one sentence and the rough shape of a post.

Then I sit down and try it three ways before I pick one.
EOF

cat > "$OUT/rich-sample.md" << 'EOF'

# Rich formatting

This line has **bold**, *italic*, and `inline code` with a [link](https://example.com).

> A blockquote sits behind a quiet vertical rail.

- First bullet item
- Second bullet item

1. First numbered item
2. Second numbered item

```
fn main() { println!("hello"); }
```
EOF

cat > "$OUT/lab-sample.md" << 'EOF'

# Notes from a long run

The best ideas show up on long runs, not at the desk.
I come home with one sentence and the rough shape of a post.

So I sit down and, in my view, I really quite honestly try it three ways before I pick one.

The tool keeps every version in place. It marks what could go, and I decide. It never rewrites a word.
EOF

cat > "$OUT/typo-sample.md" << 'EOF'

# Proofreading pass

This paragraph has teh quick typo and a doubled the the word so the Lab can catch both without rewriting a single voice choice.
EOF

# Core screens
"$APP" --smoke "$OUT/01-read-mode--read.png" --size 1280x807 --output-size 1920x1210 --font-size 24 --no-caret
"$APP" --smoke "$OUT/01-read-mode--chrome.png" --size 1280x807 --output-size 1920x1210 --font-size 24 --edit --no-caret
"$APP" --smoke "$OUT/04-alternatives-panel.png" --size 1280x807 --output-size 1920x1210 --font-size 24 --edit --panel alternatives --no-caret
"$APP" --smoke "$OUT/08-overflow.png" --size 1280x807 --output-size 1920x1210 --font-size 24 --edit --panel overflow --no-caret
"$APP" --smoke "$OUT/09-rich-formatting.png" --size 1280x807 --output-size 1920x1210 --font-size 20 --edit --no-caret "$OUT/rich-sample.md"
"$APP" --smoke "$OUT/10-links.png" --size 1280x807 --output-size 1920x1210 --font-size 20 --edit --panel link --no-caret "$OUT/rich-sample.md"
"$APP" --smoke "$OUT/11-command-palette.png" --size 1280x807 --output-size 1920x1210 --font-size 24 --edit --panel palette --no-caret
"$APP" --smoke "$OUT/12-shortcuts-card.png" --size 1280x807 --output-size 1920x1210 --font-size 24 --edit --panel shortcuts --no-caret
"$APP" --smoke "$OUT/13-vim-mode.png" --size 1280x807 --output-size 1920x1210 --font-size 24 --edit --vim normal
"$APP" --smoke "$OUT/15-export.png" --size 1280x807 --output-size 1920x1210 --font-size 24 --edit --panel source --no-caret
"$APP" --smoke "$OUT/16-share.png" --size 1280x807 --output-size 1920x1210 --font-size 24 --edit --panel share --no-caret
"$APP" --smoke "$OUT/18-review-sidebar.png" --size 1280x807 --output-size 1920x1210 --font-size 24 --edit --panel review --sample-reviews --no-caret
"$APP" --smoke "$OUT/19-lab-marks.png" --size 1280x807 --output-size 1920x1210 --font-size 24 --edit --lab filler --no-caret "$OUT/lab-sample.md"
"$APP" --smoke "$OUT/20-lab-trim.png" --size 1280x807 --output-size 1920x1210 --font-size 24 --edit --lab trim --no-caret "$OUT/lab-sample.md"
"$APP" --smoke "$OUT/21-lab-walk-through.png" --size 1280x807 --output-size 1920x1210 --font-size 24 --edit --lab trim --walk --no-caret "$OUT/lab-sample.md"
"$APP" --smoke "$OUT/22-lab-typos.png" --size 1280x807 --output-size 1920x1210 --font-size 24 --edit --lab typos --no-caret "$OUT/typo-sample.md"
"$APP" --smoke "$OUT/25a-scan-beam.png" --size 1280x807 --output-size 1920x1210 --font-size 24 --edit --scan --no-caret "$OUT/lab-sample.md"
"$APP" --smoke "$OUT/26-themes--write-on-light.png" --size 1280x807 --output-size 1920x1210 --font-size 24 --edit --theme write-on-light --no-caret "$OUT/light-sample.md"
"$APP" --smoke "$OUT/26-themes-catppuccin.png" --size 1280x807 --output-size 1920x1210 --font-size 24 --edit --theme catppuccin-mocha --no-caret
"$APP" --smoke "$OUT/27-translucent.png" --size 1280x807 --output-size 1920x1210 --font-size 24 --edit --translucent --no-caret "$OUT/light-sample.md"
"$APP" --smoke "$OUT/28-text-width.png" --size 1280x807 --output-size 1920x1210 --font-size 24 --edit --width 600 --no-caret
"$APP" --smoke "$OUT/29-ui-font-size.png" --size 1280x807 --output-size 1920x1210 --font-size 24 --edit --ui-scale 1.18 --no-caret
"$APP" --smoke "$OUT/30-sidebar-width.png" --size 1280x807 --output-size 1920x1210 --font-size 24 --edit --panel alternatives --sidebar-width 364 --no-caret
"$APP" --smoke "$OUT/31-font.png" --size 1280x807 --output-size 1920x1210 --font-size 24 --edit --font "Charter" --no-caret "$OUT/light-sample.md"
"$APP" --smoke "$OUT/32-settings-general.png" --size 1280x807 --output-size 1920x1210 --font-size 24 --edit --panel settings --settings-tab general --no-caret
"$APP" --smoke "$OUT/32b-settings-appearance.png" --size 1280x807 --output-size 1920x1210 --font-size 24 --edit --panel settings --settings-tab appearance --no-caret
"$APP" --smoke "$OUT/33-settings-ai.png" --size 1280x807 --output-size 1920x1210 --font-size 24 --edit --panel settings --settings-tab ai --no-caret
"$APP" --smoke "$OUT/34-settings-shortcuts.png" --size 1280x807 --output-size 1920x1210 --font-size 24 --edit --panel settings --settings-tab shortcuts --no-caret
"$APP" --smoke "$OUT/context-menu.png" --size 1280x807 --output-size 1920x1210 --font-size 24 --edit --panel context --no-caret

echo "=== Quantitative pixel_diff against original baselines (tol=16) ==="
for pair in \
  "01-read-mode--read.png:600,1070,720,100" \
  "01-read-mode--chrome.png:600,1070,720,100" \
  "04-alternatives-panel.png:600,1070,720,100" \
  "08-overflow.png:600,1070,720,100" \
  "09-rich-formatting.png:600,1070,720,100" \
  "10-links.png:600,1070,720,100" \
  "11-command-palette.png:600,1070,720,100" \
  "12-shortcuts-card.png:600,1070,720,100" \
  "13-vim-mode.png:600,1070,720,100" \
  "15-export.png:600,1070,720,100" \
  "16-share.png:600,1070,720,100" \
  "18-review-sidebar.png:600,1070,720,100" \
  "19-lab-marks.png:600,1070,720,100" \
  "20-lab-trim.png:600,1070,720,100" \
  "21-lab-walk-through.png:600,1070,720,100" \
  "22-lab-typos.png:600,1070,720,100" \
  "25a-scan-beam.png:760,20,400,80" \
  "26-themes--write-on-light.png:700,1070,520,100" \
  "28-text-width.png:600,1070,720,100" \
  "29-ui-font-size.png:600,1070,720,100" \
  "30-sidebar-width.png:600,1070,720,100" \
  "31-font.png:600,1070,720,100" \
  "32-settings-general.png:600,1070,720,100" \
  "33-settings-ai.png:600,1070,720,100"; do
  file="${pair%%:*}"
  mask="${pair#*:}"
  if [ -f "visual/baselines/$file" ] && [ -f "$OUT/$file" ]; then
    "$DIFF" "visual/baselines/$file" "$OUT/$file" --tolerance 16 --mask "$mask" --diff-out "$OUT/${file%.png}.diff.png"
  fi
done
