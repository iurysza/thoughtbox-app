#!/usr/bin/env bash
# Capture native GPUI renders at exact 1920x1210 baseline dimensions (1280x807 logical)
# in parallel inside isolated per-job temp HOME directories (never touching real ~/Library),
# and compare against visual/baselines/ with pixel_diff.
#
# Usage:
#   ./scripts/visual_parity.sh [--gating-only | --all] [--jobs <n>] [--no-diff]
#
# Default: captures only non-advisory gating screens from scripts/parity_budgets.json
# (skipping screens with an active exact_twin in scripts/parity_exact_budgets.json and
# unbudgeted screens). Pass --all for a full 29-screen manual capture.
set -euo pipefail

ROOT="$(cd "$(dirname "${BASH_SOURCE[0]}")/.." && pwd)"
cd "$ROOT"

APP="${THOUGHTBOX_BIN:-$ROOT/target/debug/thoughtbox}"
DIFF="${PIXEL_DIFF_BIN:-$ROOT/target/debug/pixel_diff}"
MODE="gating"
RUN_DIFF=1
JOBS="${PARITY_JOBS:-}"

while [ $# -gt 0 ]; do
  case "$1" in
    --gating-only) MODE="gating"; shift ;;
    --all) MODE="all"; shift ;;
    --no-diff) RUN_DIFF=0; shift ;;
    --jobs) JOBS="$2"; shift 2 ;;
    --jobs=*) JOBS="${1#--jobs=}"; shift ;;
    -h|--help)
      sed -n '2,12p' "$0"
      exit 0
      ;;
    *) echo "error: unknown option '$1'" >&2; exit 2 ;;
  esac
done

exec python3 -u - "$ROOT" "$APP" "$DIFF" "$MODE" "$RUN_DIFF" "$JOBS" <<'PY'
from concurrent.futures import ThreadPoolExecutor, as_completed
import json
import os
import pathlib
import shutil
import signal
import subprocess
import sys
import tempfile
import threading

root = pathlib.Path(sys.argv[1])
app_bin = pathlib.Path(sys.argv[2])
diff_bin = pathlib.Path(sys.argv[3])
mode = sys.argv[4]
run_diff = sys.argv[5] == "1"
jobs_arg = sys.argv[6].strip()

DEFAULT_JOBS = min(6, os.cpu_count() or 4)
if jobs_arg:
    try:
        PARITY_JOBS = int(jobs_arg)
    except ValueError as exc:
        raise SystemExit(f"error: invalid --jobs / PARITY_JOBS value {jobs_arg!r}") from exc
    if PARITY_JOBS < 1:
        raise SystemExit(f"error: --jobs / PARITY_JOBS must be >= 1, got {PARITY_JOBS}")
else:
    PARITY_JOBS = DEFAULT_JOBS

if not app_bin.exists():
    raise SystemExit(f"error: thoughtbox binary not found at {app_bin}; run ./pilot build first")

REAL_HOME = pathlib.Path(os.path.expanduser("~")).resolve()
UNSET_AI_ENV = [
    "WRITEON_API_KEY",
    "WRITEON_BASE_URL",
    "WRITEON_API_FORMAT",
    "WRITEON_MODEL",
    "LUNAROUTE_API_KEY",
    "LUNAROUTE_BASE_URL",
    "ANTHROPIC_API_KEY",
    "OPENAI_API_KEY",
    "THOUGHTBOX_KEYCHAIN_SERVICE",
]

out_dir = root / "build" / "results" / "parity"
out_dir.mkdir(parents=True, exist_ok=True)

LIGHT_SAMPLE = """
# Notes from a long run

The best ideas show up on long runs, not at the desk.

I come home with one sentence and the rough shape of a post.

Then I sit down and try it three ways before I pick one.
"""

RICH_SAMPLE = """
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
"""

LAB_SAMPLE = """
# Notes from a long run

The best ideas show up on long runs, not at the desk.
I come home with one sentence and the rough shape of a post.

So I sit down and, in my view, I really quite honestly try it three ways before I pick one.

The tool keeps every version in place. It marks what could go, and I decide. It never rewrites a word.
"""

TYPO_SAMPLE = """
# Proofreading pass

This paragraph has teh quick typo and a doubled the the word so the Lab can catch both without rewriting a single voice choice.
"""

light_f = out_dir / "light-sample.md"
rich_f = out_dir / "rich-sample.md"
lab_f = out_dir / "lab-sample.md"
typo_f = out_dir / "typo-sample.md"
light_f.write_text(LIGHT_SAMPLE)
rich_f.write_text(RICH_SAMPLE)
lab_f.write_text(LAB_SAMPLE)
typo_f.write_text(TYPO_SAMPLE)

ALL_SCREENS: list[tuple[str, list[str]]] = [
    ("01-read-mode--read.png", ["--size", "1280x807", "--output-size", "1920x1210", "--font-size", "24", "--no-caret"]),
    ("01-read-mode--chrome.png", ["--size", "1280x807", "--output-size", "1920x1210", "--font-size", "24", "--edit", "--no-caret"]),
    ("04-alternatives-panel.png", ["--size", "1280x807", "--output-size", "1920x1210", "--font-size", "24", "--edit", "--panel", "alternatives", "--no-caret"]),
    ("08-overflow.png", ["--size", "1280x807", "--output-size", "1920x1210", "--font-size", "24", "--edit", "--panel", "overflow", "--no-caret"]),
    ("09-rich-formatting.png", ["--size", "1280x807", "--output-size", "1920x1210", "--font-size", "20", "--edit", "--no-caret", str(rich_f)]),
    ("10-links.png", ["--size", "1280x807", "--output-size", "1920x1210", "--font-size", "20", "--edit", "--panel", "link", "--no-caret", str(rich_f)]),
    ("11-command-palette.png", ["--size", "1280x807", "--output-size", "1920x1210", "--font-size", "24", "--edit", "--panel", "palette", "--no-caret"]),
    ("12-shortcuts-card.png", ["--size", "1280x807", "--output-size", "1920x1210", "--font-size", "24", "--edit", "--panel", "shortcuts", "--no-caret"]),
    ("13-vim-mode.png", ["--size", "1280x807", "--output-size", "1920x1210", "--font-size", "24", "--edit", "--vim", "normal"]),
    ("15-export.png", ["--size", "1280x807", "--output-size", "1920x1210", "--font-size", "24", "--edit", "--panel", "source", "--no-caret"]),
    ("16-share.png", ["--size", "1280x807", "--output-size", "1920x1210", "--font-size", "24", "--edit", "--panel", "share", "--no-caret"]),
    ("18-review-sidebar.png", ["--size", "1280x807", "--output-size", "1920x1210", "--font-size", "24", "--edit", "--panel", "review", "--sample-reviews", "--no-caret"]),
    ("19-lab-marks.png", ["--size", "1280x807", "--output-size", "1920x1210", "--font-size", "24", "--edit", "--lab", "filler", "--no-caret", str(lab_f)]),
    ("20-lab-trim.png", ["--size", "1280x807", "--output-size", "1920x1210", "--font-size", "24", "--edit", "--lab", "trim", "--no-caret", str(lab_f)]),
    ("21-lab-walk-through.png", ["--size", "1280x807", "--output-size", "1920x1210", "--font-size", "24", "--edit", "--lab", "trim", "--walk", "--no-caret", str(lab_f)]),
    ("22-lab-typos.png", ["--size", "1280x807", "--output-size", "1920x1210", "--font-size", "24", "--edit", "--lab", "typos", "--no-caret", str(typo_f)]),
    ("25a-scan-beam.png", ["--size", "1280x807", "--output-size", "1920x1210", "--font-size", "24", "--edit", "--scan", "--scan-style", "beam", "--no-caret", str(lab_f)]),
    ("26-themes--write-on-light.png", ["--size", "1280x807", "--output-size", "1920x1210", "--font-size", "24", "--edit", "--theme", "write-on-light", "--no-caret", str(light_f)]),
    ("26-themes-catppuccin.png", ["--size", "1280x807", "--output-size", "1920x1210", "--font-size", "24", "--edit", "--theme", "catppuccin-mocha", "--no-caret"]),
    ("27-translucent.png", ["--size", "1280x807", "--output-size", "1920x1210", "--font-size", "24", "--edit", "--translucent", "--no-caret", str(light_f)]),
    ("28-text-width.png", ["--size", "1280x807", "--output-size", "1920x1210", "--font-size", "24", "--edit", "--width", "600", "--no-caret"]),
    ("29-ui-font-size.png", ["--size", "1280x807", "--output-size", "1920x1210", "--font-size", "24", "--edit", "--ui-scale", "1.18", "--no-caret"]),
    ("30-sidebar-width.png", ["--size", "1280x807", "--output-size", "1920x1210", "--font-size", "24", "--edit", "--panel", "alternatives", "--sidebar-width", "364", "--no-caret"]),
    ("31-font.png", ["--size", "1280x807", "--output-size", "1920x1210", "--font-size", "24", "--edit", "--font", "Charter", "--no-caret", str(light_f)]),
    ("32-settings-general.png", ["--size", "1280x807", "--output-size", "1920x1210", "--font-size", "24", "--edit", "--panel", "settings", "--settings-tab", "general", "--no-caret"]),
    ("32b-settings-appearance.png", ["--size", "1280x807", "--output-size", "1920x1210", "--font-size", "24", "--edit", "--panel", "settings", "--settings-tab", "appearance", "--no-caret"]),
    ("33-settings-ai.png", ["--size", "1280x807", "--output-size", "1920x1210", "--font-size", "24", "--edit", "--panel", "settings", "--settings-tab", "ai", "--no-caret"]),
    ("34-settings-shortcuts.png", ["--size", "1280x807", "--output-size", "1920x1210", "--font-size", "24", "--edit", "--panel", "settings", "--settings-tab", "shortcuts", "--no-caret"]),
    ("context-menu.png", ["--size", "1280x807", "--output-size", "1920x1210", "--font-size", "24", "--edit", "--panel", "context", "--no-caret"]),
]

DIFF_MASKS: dict[str, str] = {
    "01-read-mode--read.png": "600,1070,720,100",
    "01-read-mode--chrome.png": "600,1070,720,100",
    "04-alternatives-panel.png": "600,1070,720,100",
    "08-overflow.png": "600,1070,720,100",
    "09-rich-formatting.png": "600,1070,720,100",
    "10-links.png": "600,1070,720,100",
    "11-command-palette.png": "600,1070,720,100",
    "12-shortcuts-card.png": "600,1070,720,100",
    "13-vim-mode.png": "600,1070,720,100",
    "15-export.png": "600,1070,720,100",
    "16-share.png": "600,1070,720,100",
    "18-review-sidebar.png": "600,1070,720,100",
    "19-lab-marks.png": "600,1070,720,100",
    "20-lab-trim.png": "600,1070,720,100",
    "21-lab-walk-through.png": "600,1070,720,100",
    "22-lab-typos.png": "600,1070,720,100",
    "25a-scan-beam.png": "760,20,400,80",
    "26-themes--write-on-light.png": "700,1070,520,100",
    "28-text-width.png": "600,1070,720,100",
    "29-ui-font-size.png": "600,1070,720,100",
    "30-sidebar-width.png": "600,1070,720,100",
    "31-font.png": "600,1070,720,100",
    "32-settings-general.png": "600,1070,720,100",
    "33-settings-ai.png": "600,1070,720,100",
}


def load_gating_screens() -> set[str]:
    budgets = json.loads((root / "scripts" / "parity_budgets.json").read_text())
    exact_path = root / "scripts" / "parity_exact_budgets.json"
    gated_exact = (
        set(json.loads(exact_path.read_text()).get("screens", {}).keys())
        if exact_path.exists()
        else set()
    )
    gating: set[str] = set()
    for name, cfg in budgets.get("screens", {}).items():
        twin = cfg.get("exact_twin")
        if twin and twin in gated_exact:
            continue
        gating.add(name)
    return gating


def build_isolated_env(home: pathlib.Path) -> dict[str, str]:
    env = dict(os.environ)
    for k in UNSET_AI_ENV:
        env.pop(k, None)
    env["HOME"] = str(home)
    env["CFFIXED_USER_HOME"] = str(home)
    env["SHELL"] = "/usr/bin/false"
    env["THOUGHTBOX_KEYCHAIN"] = "off"
    return env


if mode == "gating":
    gating_set = load_gating_screens()
    selected_jobs = [job for job in ALL_SCREENS if job[0] in gating_set]
else:
    selected_jobs = list(ALL_SCREENS)

tmp_dir = pathlib.Path(tempfile.mkdtemp(prefix=f"thoughtbox-parity-{os.getpid()}-"))
resolved_tmp = tmp_dir.resolve()
active_procs: set[subprocess.Popen] = set()
procs_lock = threading.Lock()


def cleanup_procs() -> None:
    with procs_lock:
        procs = list(active_procs)
    for p in procs:
        if p.poll() is None:
            p.terminate()
    for p in procs:
        if p.poll() is None:
            try:
                p.wait(timeout=3)
            except subprocess.TimeoutExpired:
                p.kill()


def on_sig(signum, _frame):
    cleanup_procs()
    shutil.rmtree(tmp_dir, ignore_errors=True)
    sys.exit(128 + signum)


signal.signal(signal.SIGINT, on_sig)
signal.signal(signal.SIGTERM, on_sig)

try:
    def run_one(idx: int, spec: tuple[str, list[str]]) -> dict:
        filename, extra = spec
        job_home = tmp_dir / f"home-{idx:02d}"
        job_home.mkdir(parents=True, exist_ok=True)
        env = build_isolated_env(job_home)
        resolved_home = pathlib.Path(env["HOME"]).resolve()
        resolved_cf = pathlib.Path(env["CFFIXED_USER_HOME"]).resolve()
        if (
            resolved_home == REAL_HOME
            or resolved_cf == REAL_HOME
            or not resolved_home.is_relative_to(resolved_tmp)
            or not resolved_cf.is_relative_to(resolved_tmp)
        ):
            raise RuntimeError(f"isolated HOME check failed for {filename}")
        cmd = [str(app_bin), "--smoke", str(out_dir / filename), *extra]
        proc = subprocess.Popen(
            cmd,
            env=env,
            stdout=subprocess.PIPE,
            stderr=subprocess.PIPE,
            text=True,
        )
        with procs_lock:
            active_procs.add(proc)
        try:
            try:
                stdout, stderr = proc.communicate(timeout=30)
            except subprocess.TimeoutExpired:
                proc.kill()
                stdout, stderr = proc.communicate(timeout=5)
                return {
                    "idx": idx,
                    "filename": filename,
                    "returncode": -1,
                    "stdout": stdout,
                    "stderr": (stderr or "") + "\n(timed out after 30s)",
                }
            return {
                "idx": idx,
                "filename": filename,
                "returncode": proc.returncode,
                "stdout": stdout,
                "stderr": stderr,
            }
        finally:
            with procs_lock:
                active_procs.discard(proc)

    workers = min(PARITY_JOBS, max(1, len(selected_jobs)))
    results: list[dict] = []
    with ThreadPoolExecutor(max_workers=workers) as pool:
        futures = [pool.submit(run_one, idx, spec) for idx, spec in enumerate(selected_jobs)]
        for fut in as_completed(futures):
            results.append(fut.result())

    results.sort(key=lambda r: r["idx"])
    failures = [r for r in results if r["returncode"] != 0]
    if failures:
        print(f"visual_parity capture FAILED ({len(failures)}/{len(selected_jobs)} screens):", file=sys.stderr)
        for f in failures:
            detail = (f["stderr"] or f["stdout"] or "").strip()
            print(f"  FAIL {f['filename']} (exit {f['returncode']}): {detail}", file=sys.stderr)
        sys.exit(1)

    scope_label = "gating" if mode == "gating" else "all"
    print(
        f"Visual parity capture complete: {len(selected_jobs)} {scope_label} screen(s) "
        f"({workers} workers, isolated HOME) -> {out_dir}"
    )
finally:
    cleanup_procs()
    shutil.rmtree(tmp_dir, ignore_errors=True)

if run_diff:
    print("=== Quantitative pixel_diff against original baselines (tol=16) ===")
    captured_names = {name for name, _ in selected_jobs}
    for filename, mask in DIFF_MASKS.items():
        if filename not in captured_names:
            continue
        baseline = root / "visual" / "baselines" / filename
        actual = out_dir / filename
        if baseline.exists() and actual.exists():
            subprocess.run(
                [
                    str(diff_bin),
                    str(baseline),
                    str(actual),
                    "--tolerance",
                    "16",
                    "--mask",
                    mask,
                    "--diff-out",
                    str(out_dir / f"{filename[:-4]}.diff.png"),
                ],
                check=True,
            )
PY
