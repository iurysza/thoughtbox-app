#!/usr/bin/env bash
# Capture native GPUI renders at exact 1920x1210 baseline dimensions (1280x807 logical)
# and compare against visual/baselines/ with pixel_diff.
set -euo pipefail

ROOT="$(cd "$(dirname "${BASH_SOURCE[0]}")/.." && pwd)"
cd "$ROOT"

OUT="$ROOT/build/results/parity"
mkdir -p "$OUT"

APP="$ROOT/target/debug/thoughtbox"
DIFF="$ROOT/target/debug/pixel_diff"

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

# Drafting in the Lab

I think it is, in my view, kind of really very important to utilize synergy here. There is basically a very long sentence that keeps adding clause after clause, and even more extra words, until the reader finally loses the thread before the end of the thought.
EOF

# Core baseline comparisons (matching clip viewport & 24px recording text size)
"$APP" --smoke "$OUT/01-read-mode--read.png" --size 1280x807 --output-size 1920x1210 --font-size 24 --no-caret
"$APP" --smoke "$OUT/01-read-mode--chrome.png" --size 1280x807 --output-size 1920x1210 --font-size 24 --edit --no-caret
"$APP" --smoke "$OUT/26-themes--write-on-light.png" --size 1280x807 --output-size 1920x1210 --font-size 24 --edit --theme write-on-light --no-caret "$OUT/light-sample.md"

# Feature state renders
"$APP" --smoke "$OUT/04-alternatives-panel.png" --size 1280x807 --output-size 1920x1210 --font-size 24 --edit --panel alternatives --no-caret
"$APP" --smoke "$OUT/08-overflow.png" --size 1280x807 --output-size 1920x1210 --font-size 24 --edit --panel overflow --no-caret
"$APP" --smoke "$OUT/09-rich-formatting.png" --size 1280x807 --output-size 1920x1210 --font-size 20 --edit --no-caret "$OUT/rich-sample.md"
"$APP" --smoke "$OUT/11-command-palette.png" --size 1280x807 --output-size 1920x1210 --font-size 24 --edit --panel palette --no-caret
"$APP" --smoke "$OUT/12-shortcuts-card.png" --size 1280x807 --output-size 1920x1210 --font-size 24 --edit --panel shortcuts --no-caret
"$APP" --smoke "$OUT/13-vim-mode.png" --size 1280x807 --output-size 1920x1210 --font-size 24 --edit --vim normal
"$APP" --smoke "$OUT/15-export.png" --size 1280x807 --output-size 1920x1210 --font-size 24 --edit --panel source --no-caret
"$APP" --smoke "$OUT/16-share.png" --size 1280x807 --output-size 1920x1210 --font-size 24 --edit --panel share --no-caret
"$APP" --smoke "$OUT/18-review-sidebar.png" --size 1280x807 --output-size 1920x1210 --font-size 24 --edit --panel review --sample-reviews --no-caret
"$APP" --smoke "$OUT/20-lab-trim.png" --size 1280x807 --output-size 1920x1210 --font-size 24 --edit --lab trim --no-caret "$OUT/lab-sample.md"
"$APP" --smoke "$OUT/26-themes-catppuccin.png" --size 1280x807 --output-size 1920x1210 --font-size 24 --edit --theme catppuccin-mocha --no-caret
"$APP" --smoke "$OUT/32-settings-general.png" --size 1280x807 --output-size 1920x1210 --font-size 24 --edit --panel settings --no-caret

echo "=== Quantitative pixel_diff against original baselines (tol=16) ==="
"$DIFF" visual/baselines/01-read-mode--read.png "$OUT/01-read-mode--read.png" --tolerance 16 --mask 600,1070,720,100 --regions --diff-out "$OUT/01-read-mode--read.diff.png"
"$DIFF" visual/baselines/01-read-mode--chrome.png "$OUT/01-read-mode--chrome.png" --tolerance 16 --mask 600,1070,720,100 --regions --diff-out "$OUT/01-read-mode--chrome.diff.png"
"$DIFF" visual/baselines/26-themes--write-on-light.png "$OUT/26-themes--write-on-light.png" --tolerance 16 --mask 700,1070,520,100 --regions --diff-out "$OUT/26-themes--write-on-light.diff.png"
"$DIFF" visual/baselines/04-alternatives-panel.png "$OUT/04-alternatives-panel.png" --tolerance 16 --mask 600,1070,720,100 --diff-out "$OUT/04-alternatives-panel.diff.png"
"$DIFF" visual/baselines/08-overflow.png "$OUT/08-overflow.png" --tolerance 16 --mask 600,1070,720,100 --diff-out "$OUT/08-overflow.diff.png"
"$DIFF" visual/baselines/18-review-sidebar.png "$OUT/18-review-sidebar.png" --tolerance 16 --mask 600,1070,720,100 --diff-out "$OUT/18-review-sidebar.diff.png"
"$DIFF" visual/baselines/20-lab-trim.png "$OUT/20-lab-trim.png" --tolerance 16 --mask 600,1070,720,100 --diff-out "$OUT/20-lab-trim.diff.png"
