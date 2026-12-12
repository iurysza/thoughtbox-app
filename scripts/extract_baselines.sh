#!/usr/bin/env bash
set -euo pipefail

CLIPS_DIR="${1:-$HOME/dev/personal/tools/media-production/ai-artifacts/thoughtbox-features}"
OUT_DIR="${2:-$(cd "$(dirname "$0")/.." && pwd)/visual/baselines}"

mkdir -p "$OUT_DIR"

if [ ! -d "$CLIPS_DIR" ]; then
  echo "error: clips directory not found: $CLIPS_DIR" >&2
  exit 1
fi

MANIFEST="$OUT_DIR/manifest.json"
TMP_ROWS="$(mktemp)"
trap 'rm -f "$TMP_ROWS"' EXIT

count=0
for mp4 in "$CLIPS_DIR"/*.mp4; do
  [ -e "$mp4" ] || continue
  base="$(basename "$mp4" .mp4)"
  info="$(ffprobe -v error -select_streams v:0 -show_entries stream=width,height,duration,nb_frames,r_frame_rate -of csv=p=0 "$mp4")"
  IFS=',' read -r width height r_frame_rate duration nb_frames <<< "$info"
  # ffprobe csv output order follows stream struct order; fetch explicitly via json for safety
  json_info="$(ffprobe -v error -select_streams v:0 -show_entries stream=width,height,duration,nb_frames,r_frame_rate -of json "$mp4")"
  read -r width height duration nb_frames fps mid_ts <<< "$(python3 -c '
import json, sys
s = json.loads(sys.argv[1])["streams"][0]
w = int(s["width"])
h = int(s["height"])
dur = float(s.get("duration") or 0.0)
nbf = int(s.get("nb_frames") or 0)
fps = s.get("r_frame_rate", "30/1")
mid = max(0.0, min(dur - 0.1, dur * 0.5)) if dur > 0.2 else 0.0
print(w, h, f"{dur:.6f}", nbf, fps, f"{mid:.3f}")
' "$json_info")"

  out_png="$OUT_DIR/${base}.png"
  ffmpeg -y -v error -ss "$mid_ts" -i "$mp4" -frames:v 1 -compression_level 9 "$out_png"

  printf '%s\t%s\t%s\t%s\t%s\t%s\t%s\t%s\n' \
    "$base" "$(basename "$mp4")" "${base}.png" "$width" "$height" "$duration" "$nb_frames" "$mid_ts" >> "$TMP_ROWS"
  count=$((count + 1))
done

# Additional state-specific baseline frames for core chrome verification:
# - 01-read-mode: read mode (0.3s) and full chrome mode (7.8s)
# - 26-themes: Write On Light theme (11.5s)
ffmpeg -y -v error -ss 0.300 -i "$CLIPS_DIR/01-read-mode.mp4" -frames:v 1 -compression_level 9 "$OUT_DIR/01-read-mode--read.png"
ffmpeg -y -v error -ss 7.800 -i "$CLIPS_DIR/01-read-mode.mp4" -frames:v 1 -compression_level 9 "$OUT_DIR/01-read-mode--chrome.png"
ffmpeg -y -v error -ss 11.500 -i "$CLIPS_DIR/26-themes.mp4" -frames:v 1 -compression_level 9 "$OUT_DIR/26-themes--write-on-light.png"

python3 - "$TMP_ROWS" "$MANIFEST" "$CLIPS_DIR" <<'PY'
import json, os, sys

rows_path, manifest_path, clips_dir = sys.argv[1], sys.argv[2], sys.argv[3]
clips = []
with open(rows_path, "r", encoding="utf-8") as f:
    for line in f:
        clip_id, mp4, png, w, h, dur, nbf, ts = line.rstrip("\n").split("\t")
        clips.append({
            "id": clip_id,
            "source_mp4": mp4,
            "baseline_png": png,
            "width": int(w),
            "height": int(h),
            "duration_sec": float(dur),
            "nb_frames": int(nbf),
            "sample_sec": float(ts),
        })

extras = [
    {"id": "01-read-mode--read", "source_mp4": "01-read-mode.mp4", "baseline_png": "01-read-mode--read.png", "width": 1920, "height": 1210, "sample_sec": 0.300, "note": "Read mode: only text + word count"},
    {"id": "01-read-mode--chrome", "source_mp4": "01-read-mode.mp4", "baseline_png": "01-read-mode--chrome.png", "width": 1920, "height": 1210, "sample_sec": 7.800, "note": "Full chrome visible in Write On dark"},
    {"id": "26-themes--write-on-light", "source_mp4": "26-themes.mp4", "baseline_png": "26-themes--write-on-light.png", "width": 1920, "height": 1210, "sample_sec": 11.500, "note": "Full chrome visible in Write On Light"},
]

manifest = {
    "source_dir": clips_dir,
    "clip_count": len(clips),
    "reference_logical_size": {"width": 1548, "height": 976},
    "clip_pixel_size": {"width": 1920, "height": 1210},
    "clip_to_logical_scale": {
        "x": round(1920 / 1548, 6),
        "y": round(1210 / 976, 6),
    },
    "clips": clips,
    "state_frames": extras,
}

with open(manifest_path, "w", encoding="utf-8") as f:
    json.dump(manifest, f, indent=2)
    f.write("\n")

print(f"wrote {len(clips)} clip baselines + {len(extras)} state frames to {manifest_path}")
PY
