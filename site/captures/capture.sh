#!/usr/bin/env bash
# Re-renders every homepage capture from the installed app's headless --smoke mode.
# Usage: site/captures/capture.sh [path/to/Thoughtbox binary]
# Needs ffmpeg and cwebp. Writes into site/assets/. Smoke mode uses a temp support dir.
set -euo pipefail
here="$(cd "$(dirname "$0")" && pwd)"
bin="${1:-$HOME/Applications/Thoughtbox.app/Contents/MacOS/Thoughtbox}"
img="$here/../assets/img"; v2="$img/v2"; vid="$here/../assets/video"
tmp="$(mktemp -d)"; trap 'rm -rf "$tmp"' EXIT
mkdir -p "$v2" "$vid"
model="qwen3.5:27b"

shot() { local out="$1"; shift; "$bin" --smoke "$out" "$@" >/dev/null 2>&1; [ -s "$out" ] || { echo "capture failed: $out" >&2; exit 1; }; }
webp() { cwebp -quiet -q 88 -m 6 -sharp_yuv "$1" -o "$2"; }

# Stills. Wide is 1280x800, narrow is 640x860, both rendered at 2x.
for v in w m; do
  if [ "$v" = w ]; then size=1280x800; hsize=1280x800; sfx=""; else size=640x860; hsize=640x720; sfx="-m"; fi
  shot "$tmp/hero$sfx.png" --size "$hsize" --edit "$here/hero.md"
  webp "$tmp/hero$sfx.png" "$v2/hero$sfx.webp"
  for kind in typos filler trim; do
    extra=(); [ "$kind" = typos ] && extra=(--lab-hover 0)
    shot "$tmp/$kind$sfx.png" --size "$size" --no-caret --lab "$kind" ${extra[@]+"${extra[@]}"} "$here/lens.md"
  done
  webp "$tmp/typos$sfx.png" "$v2/lens-typos$sfx.webp"
  webp "$tmp/filler$sfx.png" "$v2/lens-marks$sfx.webp"
  webp "$tmp/trim$sfx.png" "$v2/lens-trim$sfx.webp"

  # Scan film: two waiting passes of the beam (down, up), then the reveal pass onto the marks.
  fps=30; pass=48; n=0; d="$tmp/f$sfx"; mkdir -p "$d"
  for i in $(seq 0 $((pass * 2 - 1))); do
    p=$(awk -v i="$i" -v n="$pass" 'BEGIN{pi=3.14159265; t=i/n; if(t>1)t=2-t; printf "%.4f",(1-cos(pi*t))/2}')
    shot "$(printf '%s/%04d.png' "$d" $n)" --size "$size" --no-caret --lab filler --scan --lab-model "$model" \
      --lab-elapsed $((i / fps + 1)) --scan-progress "$p" "$here/lens.md"
    n=$((n + 1))
  done
  for i in $(seq 0 40); do
    r=$(awk -v i="$i" 'BEGIN{printf "%.4f", i/40*1.25}')
    shot "$(printf '%s/%04d.png' "$d" $n)" --size "$size" --no-caret --lab filler --scan-reveal "$r" "$here/lens.md"
    n=$((n + 1))
  done
  ffmpeg -loglevel error -y -framerate $fps -i "$d/%04d.png" -c:v libx264 -preset veryslow -crf 23 \
    -pix_fmt yuv420p -movflags +faststart -an "$vid/lens-scan$sfx.mp4"
  poster="$(printf '%s/%04d.png' "$d" 22)"
  if [ "$v" = w ]; then webp "$poster" "$img/lens-running.webp"; else webp "$poster" "$v2/lens-running-m.webp"; fi
done

# AI settings, Local with Ollama detected. The Cloud capture is assets/img/settings-ai.webp.
shot "$tmp/local.png" --size 780x520 --panel settings --settings-tab ai --settings-menu local-testing
webp "$tmp/local.png" "$v2/settings-local.webp"
for service in local cloud; do
  extra=()
  [ "$service" = local ] && extra=(--settings-menu local-testing)
  shot "$tmp/$service-light.png" --size 780x520 --theme thoughtbox-light --panel settings --settings-tab ai "${extra[@]}"
  webp "$tmp/$service-light.png" "$img/settings-$service-light.webp"
done
echo "captures written to $img and $vid"
