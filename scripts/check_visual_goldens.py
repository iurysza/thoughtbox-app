#!/usr/bin/env python3
"""Self-contained native visual golden regression gate for Thoughtbox.

Captures Thoughtbox's own key screens deterministically in parallel via offscreen
Metal (`thoughtbox-app --smoke`) inside isolated per-job temporary HOME directories
(zero dependency on any external app, zero screen takeover, never touches real
`~/Library`), and compares each PNG against canonical goldens under
`tests/visual_goldens/` using `target/debug/pixel_diff`.

Usage:
  scripts/check_visual_goldens.py                    # capture + compare (never mutates goldens)
  scripts/check_visual_goldens.py --update           # capture + update tests/visual_goldens/
  scripts/check_visual_goldens.py --no-capture       # compare existing actuals against goldens
  scripts/check_visual_goldens.py --only <id>        # filter to matching screen id(s)
  scripts/check_visual_goldens.py --json             # machine-readable JSON report
"""

from __future__ import annotations

import argparse
from concurrent.futures import ThreadPoolExecutor, as_completed
from dataclasses import dataclass
import hashlib
import json
import os
import pathlib
import shutil
import signal
import struct
import subprocess
import sys
import tempfile
import threading
import time
from typing import Any

ROOT = pathlib.Path(__file__).resolve().parent.parent
DEFAULT_GOLDENS_DIR = ROOT / "tests" / "visual_goldens"
DEFAULT_ACTUAL_DIR = ROOT / "build" / "results" / "visual" / "actual"
DEFAULT_DIFF_DIR = ROOT / "build" / "results" / "verify" / "visual-diffs"
DEFAULT_APP_BIN = ROOT / "target" / "debug" / "thoughtbox-app"
DEFAULT_DIFF_BIN = ROOT / "target" / "debug" / "pixel_diff"

DEFAULT_THRESHOLDS: dict[str, Any] = {
    "channel_tolerance": 2,
    "max_diff_pixels": 0,
    "max_diff_pct": 0.0,
    "max_mae_255": 0.01,
    "max_channel_diff": 2,
}

UNSET_AI_ENV = (
    "THOUGHTBOX_API_KEY",
    "THOUGHTBOX_BASE_URL",
    "THOUGHTBOX_API_FORMAT",
    "THOUGHTBOX_MODEL",
    "WRITEON_API_KEY",
    "WRITEON_BASE_URL",
    "WRITEON_API_FORMAT",
    "WRITEON_MODEL",
    "LUNAROUTE_API_KEY",
    "LUNAROUTE_BASE_URL",
    "ANTHROPIC_API_KEY",
    "OPENAI_API_KEY",
    "OPENROUTER_API_KEY",
    "THOUGHTBOX_KEYCHAIN_SERVICE",
)

LIGHT_MD = """# Notes from a long run

The best ideas show up on long runs, not at the desk.

I come home with one sentence and the rough shape of a post.

Then I sit down and try it three ways before I pick one.
"""

RICH_MD = """# Rich formatting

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

SELECTION_MD = """# Notes from a long run

Morning sunlight hits the desk while the coffee cools. This paragraph wraps across multiple visual lines so whole-paragraph selection clearly shows the block frame and vertical rail.

The best ideas show up on long runs, not at the desk. I come home with one sentence and the rough shape of a post.

Then I sit down and try it three ways before I pick one.
"""

LAB_TRIM_MD = """# Notes from a long run

The best ideas show up on long runs, not at the desk.
I come home with one sentence and the rough shape of a post.

So I sit down and, in my view, I really quite honestly try it three ways before I pick one.

The tool keeps every version in place. It marks what could go, and I decide. It never rewrites a word.
"""

LAB_TYPOS_MD = """# Proofreading pass

This paragraph has teh quick typo and a doubled the the word so the Lab can catch both without rewriting a single voice choice.
"""


@dataclass(frozen=True)
class ScreenSpec:
    screen_id: str
    description: str
    logical_size: str
    output_size: str
    fixture: str
    args: tuple[str, ...]

    @property
    def filename(self) -> str:
        return f"{self.screen_id}.png"


SCREENS: tuple[ScreenSpec, ...] = (
    ScreenSpec(
        "01-editor-dark",
        "Main editor in Edit mode (Thoughtbox Dark)",
        "1280x800",
        "1280x800",
        "welcome",
        ("--font-size", "24", "--edit", "--no-caret"),
    ),
    ScreenSpec(
        "02-editor-light",
        "Main editor in Edit mode (Thoughtbox Light)",
        "1280x800",
        "1280x800",
        "light",
        ("--font-size", "24", "--edit", "--theme", "thoughtbox-light", "--no-caret"),
    ),
    ScreenSpec(
        "03-read-mode",
        "Main editor in Read mode (chrome hidden)",
        "1280x800",
        "1280x800",
        "welcome",
        ("--font-size", "24", "--no-caret"),
    ),
    ScreenSpec(
        "04-rich-formatting",
        "Rich formatting: headings, emphasis, code, links, quotes, lists, codeblock",
        "1280x800",
        "1280x800",
        "rich",
        ("--font-size", "20", "--edit", "--no-caret"),
    ),
    ScreenSpec(
        "05-selection-block",
        "Whole-paragraph block selection frame and margin rail",
        "1280x800",
        "1280x800",
        "selection",
        ("--font-size", "24", "--edit", "--select", "block:1", "--no-caret"),
    ),
    ScreenSpec(
        "06-vim-normal",
        "Vim Normal mode badge and concentric block caret",
        "1280x800",
        "1280x800",
        "welcome",
        ("--font-size", "24", "--edit", "--vim", "normal"),
    ),
    ScreenSpec(
        "07-vim-visual",
        "Vim Visual mode badge and inline pill selection",
        "1280x800",
        "1280x800",
        "welcome",
        ("--font-size", "24", "--edit", "--vim", "visual"),
    ),
    ScreenSpec(
        "08-alternatives-sidebar",
        "Left Alternatives sidebar with populated word variants",
        "1280x800",
        "1280x800",
        "welcome",
        ("--font-size", "24", "--edit", "--panel", "alternatives", "--no-caret"),
    ),
    ScreenSpec(
        "09-review-sidebar",
        "Right Review sidebar with inline highlights and comment/suggestion cards",
        "1280x800",
        "1280x800",
        "welcome",
        ("--font-size", "24", "--edit", "--panel", "review", "--sample-reviews", "--no-caret"),
    ),
    ScreenSpec(
        "10-overflow-sidebar",
        "Right Overflow scratchpad sidebar",
        "1280x800",
        "1280x800",
        "welcome",
        ("--font-size", "24", "--edit", "--panel", "overflow", "--no-caret"),
    ),
    ScreenSpec(
        "11-command-palette",
        "Command Palette overlay with shortcut badges",
        "1280x800",
        "1280x800",
        "welcome",
        ("--font-size", "24", "--edit", "--panel", "palette", "--no-caret"),
    ),
    ScreenSpec(
        "12-pick-theme",
        "Searchable Pick Theme quick picker with studio Aa swatches",
        "1280x800",
        "1280x800",
        "welcome",
        ("--font-size", "24", "--edit", "--panel", "pick-theme", "--no-caret"),
    ),
    ScreenSpec(
        "13-pick-font",
        "Searchable Pick Font quick picker",
        "1280x800",
        "1280x800",
        "welcome",
        ("--font-size", "24", "--edit", "--panel", "pick-font", "--no-caret"),
    ),
    ScreenSpec(
        "14-shortcuts-card",
        "Grouped Keyboard Shortcuts card",
        "1280x800",
        "1280x800",
        "welcome",
        ("--font-size", "24", "--edit", "--panel", "shortcuts", "--no-caret"),
    ),
    ScreenSpec(
        "15-link-popover",
        "Inline Link URL editor popover",
        "1280x800",
        "1280x800",
        "rich",
        ("--font-size", "20", "--edit", "--panel", "link", "--no-caret"),
    ),
    ScreenSpec(
        "16-share-popover",
        "Minimal 2-row Share popover",
        "1280x800",
        "1280x800",
        "welcome",
        ("--font-size", "24", "--edit", "--panel", "share", "--no-caret"),
    ),
    ScreenSpec(
        "17-lab-menu",
        "The Lab pass picker menu",
        "1280x800",
        "1280x800",
        "welcome",
        ("--font-size", "24", "--edit", "--panel", "lab", "--no-caret"),
    ),
    ScreenSpec(
        "18-lab-typos-proposal",
        "The Lab Typos pass with hover proposal tooltip",
        "1280x800",
        "1280x800",
        "lab_typos",
        ("--font-size", "24", "--edit", "--lab", "typos", "--lab-hover", "0", "--no-caret"),
    ),
    ScreenSpec(
        "19-lab-trim-walk",
        "The Lab Trim pass walking card",
        "1280x800",
        "1280x800",
        "lab_trim",
        ("--font-size", "24", "--edit", "--lab", "trim", "--walk", "--no-caret"),
    ),
    ScreenSpec(
        "20-settings-general",
        "Native Settings window: General tab",
        "780x520",
        "780x520",
        "welcome",
        ("--panel", "settings-window", "--settings-tab", "general"),
    ),
    ScreenSpec(
        "21-settings-appearance",
        "Native Settings window: Appearance tab",
        "780x520",
        "780x520",
        "welcome",
        ("--panel", "settings-window", "--settings-tab", "appearance"),
    ),
    ScreenSpec(
        "22-settings-ai",
        "Native Settings window: AI tab",
        "780x520",
        "780x520",
        "welcome",
        ("--panel", "settings-window", "--settings-tab", "ai"),
    ),
    ScreenSpec(
        "23-settings-shortcuts",
        "Native Settings window: Shortcuts tab",
        "780x520",
        "780x520",
        "welcome",
        ("--panel", "settings-window", "--settings-tab", "shortcuts"),
    ),
)


def sha256_file(path: pathlib.Path) -> str:
    h = hashlib.sha256()
    with path.open("rb") as f:
        for chunk in iter(lambda: f.read(65536), b""):
            h.update(chunk)
    return h.hexdigest()


def png_dimensions(path: pathlib.Path) -> tuple[int, int]:
    """Read (width, height) directly from a PNG's IHDR header."""
    with path.open("rb") as f:
        header = f.read(24)
    if len(header) < 24 or header[:8] != b"\x89PNG\r\n\x1a\n" or header[12:16] != b"IHDR":
        raise ValueError(f"{path} is not a valid PNG")
    width, height = struct.unpack(">II", header[16:24])
    return width, height


def build_isolated_env(
    home: pathlib.Path,
    base_env: dict[str, str] | None = None,
) -> dict[str, str]:
    """Build an isolated subprocess environment that never touches the user's real HOME or Keychain."""
    env = dict(os.environ if base_env is None else base_env)
    for key in UNSET_AI_ENV:
        env.pop(key, None)
    resolved_home = str(home.resolve())
    env["HOME"] = resolved_home
    env["CFFIXED_USER_HOME"] = resolved_home
    env["SHELL"] = "/usr/bin/false"
    env["THOUGHTBOX_KEYCHAIN"] = "off"
    return env


def verify_isolated_env(env: dict[str, str], sandbox_root: pathlib.Path, real_home: pathlib.Path) -> None:
    resolved_root = sandbox_root.resolve()
    resolved_real = real_home.resolve()
    for var in ("HOME", "CFFIXED_USER_HOME"):
        val = pathlib.Path(env.get(var, "")).resolve()
        if val == resolved_real or not val.is_relative_to(resolved_root):
            raise RuntimeError(f"isolated {var} guard failed: {val} (sandbox={resolved_root})")
    if env.get("THOUGHTBOX_KEYCHAIN") != "off":
        raise RuntimeError("isolated env guard failed: THOUGHTBOX_KEYCHAIN must be 'off'")


def write_fixtures(dest_dir: pathlib.Path, welcome_path: pathlib.Path) -> dict[str, pathlib.Path]:
    dest_dir.mkdir(parents=True, exist_ok=True)
    fixtures: dict[str, pathlib.Path] = {}
    sources = {
        "welcome": welcome_path.read_text(encoding="utf-8"),
        "light": LIGHT_MD,
        "rich": RICH_MD,
        "selection": SELECTION_MD,
        "lab_trim": LAB_TRIM_MD,
        "lab_typos": LAB_TYPOS_MD,
    }
    for name, body in sources.items():
        path = dest_dir / f"fixture-{name}.md"
        path.write_text(body, encoding="utf-8")
        fixtures[name] = path
    return fixtures


def select_screens(only: list[str] | None) -> list[ScreenSpec]:
    if not only:
        return list(SCREENS)
    wanted = {item.removesuffix(".png") for item in only}
    selected = [s for s in SCREENS if s.screen_id in wanted]
    known = {s.screen_id for s in SCREENS}
    unknown = sorted(wanted - known)
    if unknown:
        raise ValueError(f"unknown screen id(s): {', '.join(unknown)}")
    return selected


def merge_thresholds(manifest: dict[str, Any], screen_id: str) -> dict[str, Any]:
    merged = dict(DEFAULT_THRESHOLDS)
    merged.update(manifest.get("thresholds", {}))
    screen_cfg = manifest.get("screens", {}).get(screen_id, {})
    if isinstance(screen_cfg, dict) and isinstance(screen_cfg.get("thresholds"), dict):
        merged.update(screen_cfg["thresholds"])
    return merged


def evaluate_metrics(metrics: dict[str, Any], thresholds: dict[str, Any]) -> tuple[bool, list[str]]:
    """Evaluate pixel_diff full_frame metrics against tight golden thresholds."""
    reasons: list[str] = []
    diff_pixels = int(metrics.get("diff_pixels", 0))
    diff_pct = float(metrics.get("diff_pct", 0.0))
    mae_255 = float(metrics.get("mae_255", 0.0))
    max_channel_diff = int(metrics.get("max_channel_diff", 0))

    max_diff_pixels = int(thresholds["max_diff_pixels"])
    max_diff_pct = float(thresholds["max_diff_pct"])
    max_mae_255 = float(thresholds["max_mae_255"])
    max_channel_limit = int(thresholds["max_channel_diff"])

    if diff_pixels > max_diff_pixels:
        reasons.append(f"diff_pixels={diff_pixels} > {max_diff_pixels}")
    if diff_pct > max_diff_pct:
        reasons.append(f"diff_pct={diff_pct:.4f}% > {max_diff_pct:.4f}%")
    if mae_255 > max_mae_255:
        reasons.append(f"mae={mae_255:.4f}/255 > {max_mae_255:.4f}/255")
    if max_channel_diff > max_channel_limit:
        reasons.append(f"max_channel_diff={max_channel_diff} > {max_channel_limit}")
    return (len(reasons) == 0), reasons


def capture_screens(
    screens: list[ScreenSpec],
    out_dir: pathlib.Path,
    app_bin: pathlib.Path,
    jobs: int,
    welcome_path: pathlib.Path,
) -> float:
    if not app_bin.exists():
        raise FileNotFoundError(f"thoughtbox-app binary not found at {app_bin}; run ./pilot build first")
    out_dir.mkdir(parents=True, exist_ok=True)
    tmp_dir = pathlib.Path(tempfile.mkdtemp(prefix=f"thoughtbox-visual-{os.getpid()}-"))
    real_home = pathlib.Path(os.path.expanduser("~")).resolve()
    active_procs: set[subprocess.Popen[str]] = set()
    procs_lock = threading.Lock()
    started = time.monotonic()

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

    old_sigint = signal.getsignal(signal.SIGINT)
    old_sigterm = signal.getsignal(signal.SIGTERM)

    def on_sig(signum: int, _frame: Any) -> None:
        cleanup_procs()
        shutil.rmtree(tmp_dir, ignore_errors=True)
        sys.exit(128 + signum)

    signal.signal(signal.SIGINT, on_sig)
    signal.signal(signal.SIGTERM, on_sig)

    try:
        fixtures = write_fixtures(tmp_dir / "fixtures", welcome_path)

        def run_one(idx: int, spec: ScreenSpec) -> dict[str, Any]:
            job_home = tmp_dir / f"home-{idx:02d}"
            job_home.mkdir(parents=True, exist_ok=True)
            env = build_isolated_env(job_home)
            verify_isolated_env(env, tmp_dir, real_home)

            out_png = out_dir / spec.filename
            if out_png.exists():
                out_png.unlink()

            cmd = [
                str(app_bin),
                "--smoke",
                str(out_png),
                "--size",
                spec.logical_size,
                "--output-size",
                spec.output_size,
                *spec.args,
                str(fixtures[spec.fixture]),
            ]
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
                    stdout, stderr = proc.communicate(timeout=45)
                except subprocess.TimeoutExpired:
                    proc.kill()
                    stdout, stderr = proc.communicate(timeout=5)
                    return {
                        "idx": idx,
                        "screen_id": spec.screen_id,
                        "returncode": -1,
                        "stdout": stdout,
                        "stderr": (stderr or "") + "\n(timed out after 45s)",
                    }
                if proc.returncode == 0 and not out_png.exists():
                    return {
                        "idx": idx,
                        "screen_id": spec.screen_id,
                        "returncode": -2,
                        "stdout": stdout,
                        "stderr": f"exited 0 but wrote no PNG at {out_png}",
                    }
                return {
                    "idx": idx,
                    "screen_id": spec.screen_id,
                    "returncode": proc.returncode,
                    "stdout": stdout,
                    "stderr": stderr,
                }
            finally:
                with procs_lock:
                    active_procs.discard(proc)

        workers = min(max(1, jobs), max(1, len(screens)))
        results: list[dict[str, Any]] = []
        with ThreadPoolExecutor(max_workers=workers) as pool:
            futures = [pool.submit(run_one, i, s) for i, s in enumerate(screens)]
            for fut in as_completed(futures):
                results.append(fut.result())

        results.sort(key=lambda r: r["idx"])
        failures = [r for r in results if r["returncode"] != 0]
        if failures:
            lines = [f"offscreen capture failed ({len(failures)}/{len(screens)} screen(s)):"]
            for fail in failures:
                detail = (fail["stderr"] or fail["stdout"] or "").strip()
                lines.append(f"  FAIL {fail['screen_id']} (exit {fail['returncode']}): {detail}")
            raise RuntimeError("\n".join(lines))
        return time.monotonic() - started
    finally:
        cleanup_procs()
        shutil.rmtree(tmp_dir, ignore_errors=True)
        signal.signal(signal.SIGINT, old_sigint)
        signal.signal(signal.SIGTERM, old_sigterm)


def compare_screen(
    spec: ScreenSpec,
    goldens_dir: pathlib.Path,
    actual_dir: pathlib.Path,
    diff_dir: pathlib.Path,
    diff_bin: pathlib.Path,
    thresholds: dict[str, Any],
) -> dict[str, Any]:
    golden_path = goldens_dir / spec.filename
    actual_path = actual_dir / spec.filename
    if not golden_path.exists():
        return {
            "screen": spec.screen_id,
            "ok": False,
            "error": f"missing golden {golden_path} (run ./pilot visual --update)",
        }
    if not actual_path.exists():
        return {
            "screen": spec.screen_id,
            "ok": False,
            "error": f"missing capture {actual_path}",
        }

    tol = str(int(thresholds["channel_tolerance"]))
    proc = subprocess.run(
        [str(diff_bin), str(golden_path), str(actual_path), "--tolerance", tol, "--json"],
        capture_output=True,
        text=True,
    )
    if proc.returncode != 0:
        return {
            "screen": spec.screen_id,
            "ok": False,
            "error": (proc.stderr or proc.stdout).strip() or f"pixel_diff exited {proc.returncode}",
        }

    data = json.loads(proc.stdout)
    metrics = data.get("full_frame") or {}
    ok, reasons = evaluate_metrics(metrics, thresholds)

    entry: dict[str, Any] = {
        "screen": spec.screen_id,
        "width": int(data.get("width", 0)),
        "height": int(data.get("height", 0)),
        "diff_pixels": int(metrics.get("diff_pixels", 0)),
        "diff_pct": round(float(metrics.get("diff_pct", 0.0)), 6),
        "mae_255": round(float(metrics.get("mae_255", 0.0)), 6),
        "max_channel_diff": int(metrics.get("max_channel_diff", 0)),
        "ok": ok,
        "reasons": reasons,
    }

    if not ok:
        diff_dir.mkdir(parents=True, exist_ok=True)
        diff_png = diff_dir / f"{spec.screen_id}.diff.png"
        sbs_png = diff_dir / f"{spec.screen_id}.side-by-side.png"
        art_proc = subprocess.run(
            [
                str(diff_bin),
                str(golden_path),
                str(actual_path),
                "--tolerance",
                tol,
                "--diff-out",
                str(diff_png),
                "--side-by-side",
                str(sbs_png),
                "--json",
            ],
            capture_output=True,
            text=True,
        )
        if art_proc.returncode == 0:
            entry["diff_png"] = str(diff_png)
            entry["side_by_side_png"] = str(sbs_png)
        else:
            entry["diff_artifact_error"] = (art_proc.stderr or art_proc.stdout).strip()

    return entry


def write_manifest(goldens_dir: pathlib.Path, screens: list[ScreenSpec], existing: dict[str, Any] | None = None) -> dict[str, Any]:
    prev_screens = dict((existing or {}).get("screens", {}))
    thresholds = dict(DEFAULT_THRESHOLDS)
    if existing and isinstance(existing.get("thresholds"), dict):
        thresholds.update(existing["thresholds"])

    for spec in screens:
        png = goldens_dir / spec.filename
        width, height = png_dimensions(png)
        entry: dict[str, Any] = {
            "file": spec.filename,
            "description": spec.description,
            "logical_size": spec.logical_size,
            "width": width,
            "height": height,
            "bytes": png.stat().st_size,
            "sha256": sha256_file(png),
        }
        prev = prev_screens.get(spec.screen_id)
        if isinstance(prev, dict) and "thresholds" in prev:
            entry["thresholds"] = prev["thresholds"]
        prev_screens[spec.screen_id] = entry

    ordered = {k: prev_screens[k] for k in sorted(prev_screens)}
    manifest = {
        "schema_version": 1,
        "comment": "Canonical native visual regression goldens for Thoughtbox. Update intentionally with ./pilot visual --update.",
        "thresholds": thresholds,
        "screens": ordered,
    }
    (goldens_dir / "manifest.json").write_text(json.dumps(manifest, indent=2) + "\n", encoding="utf-8")
    return manifest


def load_manifest(goldens_dir: pathlib.Path) -> dict[str, Any]:
    path = goldens_dir / "manifest.json"
    if not path.exists():
        return {"thresholds": dict(DEFAULT_THRESHOLDS), "screens": {}}
    return json.loads(path.read_text(encoding="utf-8"))


def run_compare(
    screens: list[ScreenSpec],
    goldens_dir: pathlib.Path,
    actual_dir: pathlib.Path,
    diff_dir: pathlib.Path,
    diff_bin: pathlib.Path,
) -> tuple[bool, list[dict[str, Any]], list[dict[str, Any]]]:
    if not diff_bin.exists():
        raise FileNotFoundError(f"pixel_diff binary not found at {diff_bin}; run ./pilot build first")

    manifest = load_manifest(goldens_dir)
    if diff_dir.exists():
        for stale in diff_dir.glob("*.png"):
            stale.unlink(missing_ok=True)

    results: list[dict[str, Any]] = []
    failures: list[dict[str, Any]] = []
    for spec in screens:
        thresholds = merge_thresholds(manifest, spec.screen_id)
        res = compare_screen(spec, goldens_dir, actual_dir, diff_dir, diff_bin, thresholds)
        results.append(res)
        if not res["ok"]:
            failures.append(res)
    return (len(failures) == 0), results, failures


def main(argv: list[str] | None = None) -> int:
    parser = argparse.ArgumentParser(description=__doc__, formatter_class=argparse.RawDescriptionHelpFormatter)
    parser.add_argument("--update", action="store_true", help="Capture fresh renders and update canonical goldens in tests/visual_goldens/")
    parser.add_argument("--no-capture", action="store_true", help="Skip rendering and compare existing actual PNGs against goldens")
    parser.add_argument("--only", action="append", default=[], help="Restrict to one or more screen IDs (repeatable)")
    parser.add_argument("--jobs", type=int, default=min(6, os.cpu_count() or 4), help="Parallel offscreen render workers")
    parser.add_argument("--app-bin", type=pathlib.Path, default=DEFAULT_APP_BIN, help="Path to thoughtbox-app binary")
    parser.add_argument("--diff-bin", type=pathlib.Path, default=DEFAULT_DIFF_BIN, help="Path to pixel_diff binary")
    parser.add_argument("--goldens-dir", type=pathlib.Path, default=DEFAULT_GOLDENS_DIR, help="Directory holding canonical golden PNGs and manifest.json")
    parser.add_argument("--actual-dir", type=pathlib.Path, default=DEFAULT_ACTUAL_DIR, help="Directory for freshly captured actual PNGs")
    parser.add_argument("--diff-dir", type=pathlib.Path, default=DEFAULT_DIFF_DIR, help="Directory for mismatch diff + side-by-side PNGs")
    parser.add_argument("--welcome", type=pathlib.Path, default=ROOT / "src" / "welcome.md", help="Welcome document fixture path")
    parser.add_argument("--list", action="store_true", help="List all registered visual golden screens and exit")
    parser.add_argument("--json", action="store_true", help="Emit machine-readable JSON output")
    args = parser.parse_args(argv)

    if args.list:
        for spec in SCREENS:
            print(f"{spec.screen_id:24s} {spec.output_size:10s} {spec.description}")
        return 0

    try:
        screens = select_screens(args.only)
    except ValueError as exc:
        print(f"error: {exc}", file=sys.stderr)
        return 2

    if args.update:
        if args.no_capture:
            print("error: --update cannot be combined with --no-capture", file=sys.stderr)
            return 2
        try:
            elapsed = capture_screens(screens, args.goldens_dir, args.app_bin, args.jobs, args.welcome)
        except (FileNotFoundError, RuntimeError) as exc:
            print(f"error: {exc}", file=sys.stderr)
            return 1
        existing = load_manifest(args.goldens_dir) if args.only else None
        manifest = write_manifest(args.goldens_dir, screens, existing=existing)
        total_kb = sum((args.goldens_dir / s.filename).stat().st_size for s in screens) / 1024.0
        if args.json:
            print(
                json.dumps(
                    {
                        "ok": True,
                        "mode": "update",
                        "screens": len(screens),
                        "total_kb": round(total_kb, 1),
                        "capture_seconds": round(elapsed, 2),
                        "goldens_dir": str(args.goldens_dir),
                        "manifest": manifest,
                    },
                    indent=2,
                )
            )
        else:
            print(
                f"Updated {len(screens)} visual golden(s) ({total_kb:.1f} KB total) in {elapsed:.1f}s -> {args.goldens_dir}"
            )
        return 0

    capture_seconds = 0.0
    if not args.no_capture:
        try:
            capture_seconds = capture_screens(screens, args.actual_dir, args.app_bin, args.jobs, args.welcome)
        except (FileNotFoundError, RuntimeError) as exc:
            print(f"error: {exc}", file=sys.stderr)
            return 1

    try:
        ok, results, failures = run_compare(
            screens,
            args.goldens_dir,
            args.actual_dir,
            args.diff_dir,
            args.diff_bin,
        )
    except FileNotFoundError as exc:
        print(f"error: {exc}", file=sys.stderr)
        return 2

    if args.json:
        print(
            json.dumps(
                {
                    "ok": ok,
                    "mode": "verify",
                    "screens": len(screens),
                    "passed": len(results) - len(failures),
                    "failed": len(failures),
                    "capture_seconds": round(capture_seconds, 2),
                    "goldens_dir": str(args.goldens_dir),
                    "diff_dir": str(args.diff_dir),
                    "results": results,
                    "failures": failures,
                },
                indent=2,
            )
        )
    else:
        for r in results:
            if "error" in r:
                print(f"FAIL {r['screen']:26s} {r['error']}", file=sys.stderr)
            elif r["ok"]:
                print(
                    f"OK   {r['screen']:26s} {r['width']}x{r['height']:<5d} "
                    f"diff={r['diff_pixels']}px ({r['diff_pct']:.4f}%) mae={r['mae_255']:.4f} max_delta={r['max_channel_diff']}"
                )
            else:
                reason_str = ", ".join(r.get("reasons", []))
                print(
                    f"FAIL {r['screen']:26s} {r['width']}x{r['height']:<5d} "
                    f"{reason_str}",
                    file=sys.stderr,
                )
                if "side_by_side_png" in r:
                    print(f"     side-by-side diff: {r['side_by_side_png']}", file=sys.stderr)
        summary = (
            f"visual goldens {'PASS' if ok else 'FAIL'}: "
            f"{len(results) - len(failures)}/{len(results)} matched"
        )
        if capture_seconds > 0:
            summary += f" (captured in {capture_seconds:.1f}s)"
        print(summary, file=sys.stdout if ok else sys.stderr)

    return 0 if ok else 1


if __name__ == "__main__":
    raise SystemExit(main())
