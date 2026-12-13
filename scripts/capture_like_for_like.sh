#!/usr/bin/env bash
# capture_like_for_like.sh — Isolated offscreen like-for-like baseline & RS comparison pipeline.
#
# Uses the original Thoughtbox.app's built-in offscreen UITestHarness (`--ui-test` + WKWebView.takeSnapshot,
# alphaValue=0, ignoresMouseEvents=true, .accessory — zero visible windows, works while screen is locked)
# alongside Thought Box RS's offscreen Metal `--smoke` render on the EXACT same Markdown fixtures,
# window dimensions (1280x807 -> 1920x1210), theme, and font.
#
# Hard safety invariants:
#   - Isolated `ditto` copy of /Applications/Thoughtbox.app with throwaway CFBundleIdentifier + ad-hoc sign.
#   - BOTH CFFIXED_USER_HOME and HOME set to temp dir, SHELL=/usr/bin/false, all AI env vars unset.
#   - Real-Library snapshot guard (Write_On, Thoughtbox RS, real prefs plists) before/after every launch.
#   - Copies RS binary into temp dir before running `--smoke`.
#   - Strict cleanup on EXIT / INT / TERM / ERR.
#
# Usage:
#   ./scripts/capture_like_for_like.sh --preflight
#   ./scripts/capture_like_for_like.sh --capture-orig
#   ./scripts/capture_like_for_like.sh --capture-rs [--rs-bin <path>] [--jobs <n>]
#   ./scripts/capture_like_for_like.sh --all [--rs-bin <path>] [--jobs <n>]
set -euo pipefail

ROOT="$(cd "$(dirname "${BASH_SOURCE[0]}")/.." && pwd)"
ORIG_APP_SRC="/Applications/Thoughtbox.app"
HARNESS_JS="/Users/developer/dev/oss/thoughtbox-app/tests/ui/_harness.js"
SCENARIO_JS="$ROOT/scripts/orig_baselines.js"
ORIG_OUT="$ROOT/visual/baselines-exact"
RS_OUT="$ROOT/build/results/parity-exact"
RS_BIN="$ROOT/target/debug/thoughtbox"
MODE=""
WITH_SELECTION=1
WITH_PALETTE_QUERY=1
WITH_SETTINGS=1
JOBS="${PARITY_JOBS:-}"

while [ $# -gt 0 ]; do
  case "$1" in
    --preflight) MODE="preflight"; shift ;;
    --capture-orig) MODE="capture-orig"; shift ;;
    --capture-rs) MODE="capture-rs"; shift ;;
    --all) MODE="all"; shift ;;
    --rs-bin) RS_BIN="$2"; shift 2 ;;
    --orig-app) ORIG_APP_SRC="$2"; shift 2 ;;
    --jobs) JOBS="$2"; shift 2 ;;
    --jobs=*) JOBS="${1#--jobs=}"; shift ;;
    --with-selection) WITH_SELECTION=1; shift ;;
    --with-palette-query) WITH_PALETTE_QUERY=1; shift ;;
    --with-settings) WITH_SETTINGS=1; shift ;;
    --all-hooks) WITH_SELECTION=1; WITH_PALETTE_QUERY=1; WITH_SETTINGS=1; shift ;;
    -h|--help)
      sed -n '2,25p' "$0"
      exit 0
      ;;
    *) echo "error: unknown option '$1'" >&2; exit 2 ;;
  esac
done

[ -n "$MODE" ] || { echo "error: pass one of --preflight | --capture-orig | --capture-rs | --all" >&2; exit 2; }

exec python3 -u - "$ROOT" "$ORIG_APP_SRC" "$HARNESS_JS" "$SCENARIO_JS" "$ORIG_OUT" "$RS_OUT" "$RS_BIN" "$MODE" "$WITH_SELECTION" "$WITH_PALETTE_QUERY" "$WITH_SETTINGS" "$JOBS" <<'PY'
from concurrent.futures import ThreadPoolExecutor, as_completed
import hashlib
import json
import os
import pathlib
import plistlib
import shutil
import signal
import subprocess
import sys
import tempfile
import threading
import time

root = pathlib.Path(sys.argv[1])
orig_app_src = pathlib.Path(sys.argv[2])
harness_js = pathlib.Path(sys.argv[3])
scenario_js = pathlib.Path(sys.argv[4])
orig_out = pathlib.Path(sys.argv[5])
rs_out = pathlib.Path(sys.argv[6])
rs_bin = pathlib.Path(sys.argv[7])
mode = sys.argv[8]
with_selection = sys.argv[9] == "1"
with_palette_query = sys.argv[10] == "1"
with_settings = sys.argv[11] == "1"
jobs_arg = sys.argv[12].strip() if len(sys.argv) > 12 else ""

DEFAULT_JOBS = min(6, os.cpu_count() or 4)
if jobs_arg:
    try:
        RS_JOBS = int(jobs_arg)
    except ValueError as exc:
        raise SystemExit(f"error: invalid --jobs / PARITY_JOBS value {jobs_arg!r}") from exc
    if RS_JOBS < 1:
        raise SystemExit(f"error: --jobs / PARITY_JOBS must be >= 1, got {RS_JOBS}")
else:
    RS_JOBS = DEFAULT_JOBS

REAL_HOME = pathlib.Path(os.path.expanduser("~")).resolve()
REAL_APP_SUPPORT_DIRS = [
    REAL_HOME / "Library" / "Application Support" / "Write_On",
    REAL_HOME / "Library" / "Application Support" / "Thoughtbox RS",
    REAL_HOME / "Library" / "Application Support" / "Thought Box",
]
REAL_PREFS_PLISTS = [
    REAL_HOME / "Library" / "Preferences" / "dev.iurysouza.writeon.plist",
    REAL_HOME / "Library" / "Preferences" / "dev.iurysouza.thoughtbox-rs.plist",
    REAL_HOME / "Library" / "Preferences" / "com.thesimhons.writeon.plist",
    REAL_HOME / "Library" / "Preferences" / "thoughtbox.plist",
]
LSREGISTER = "/System/Library/Frameworks/CoreServices.framework/Frameworks/LaunchServices.framework/Support/lsregister"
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

RICH_MD = """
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

LIGHT_MD = """
# Notes from a long run

The best ideas show up on long runs, not at the desk.

I come home with one sentence and the rough shape of a post.

Then I sit down and try it three ways before I pick one.
"""

SELECTION_MD = """
# Notes from a long run

Morning sunlight hits the desk while the coffee cools. This paragraph wraps across multiple visual lines so triple-click can show whether WebKit selects the whole paragraph or a single visual line.

The best ideas show up on long runs, not at the desk. I come home with one sentence and the rough shape of a post.

Then I sit down and try it three ways before I pick one.
"""


def sha256_file(path: pathlib.Path) -> str:
    h = hashlib.sha256()
    with path.open("rb") as f:
        for chunk in iter(lambda: f.read(65536), b""):
            h.update(chunk)
    return h.hexdigest()


def snapshot_real_library() -> dict[str, dict]:
    snap: dict[str, dict] = {}
    for base in REAL_APP_SUPPORT_DIRS:
        if base.exists():
            for p in sorted(base.rglob("*")):
                if p.is_file() or p.is_symlink():
                    st = p.lstat()
                    snap[str(p)] = {
                        "size": st.st_size,
                        "mtime_ns": st.st_mtime_ns,
                        "sha256": sha256_file(p) if p.is_file() and not p.is_symlink() else None,
                    }
    for plist in REAL_PREFS_PLISTS:
        if plist.exists():
            st = plist.lstat()
            snap[str(plist)] = {
                "size": st.st_size,
                "mtime_ns": st.st_mtime_ns,
                "sha256": sha256_file(plist),
            }
    return snap


def diff_snapshots(before: dict[str, dict], after: dict[str, dict]) -> list[str]:
    diffs: list[str] = []
    for k in sorted(set(before) | set(after)):
        b, a = before.get(k), after.get(k)
        if b is None:
            diffs.append(f"ADDED   {k}: {a}")
        elif a is None:
            diffs.append(f"REMOVED {k}: {b}")
        elif b != a:
            diffs.append(f"CHANGED {k}:\n  before={b}\n  after ={a}")
    return diffs


def build_isolated_env(home: pathlib.Path, *, is_rs: bool) -> dict[str, str]:
    env = dict(os.environ)
    for k in UNSET_AI_ENV:
        env.pop(k, None)
    env["HOME"] = str(home)
    env["CFFIXED_USER_HOME"] = str(home)
    env["SHELL"] = "/usr/bin/false"
    if is_rs:
        env["THOUGHTBOX_KEYCHAIN"] = "off"
    return env


def prepare_isolated_orig(tmp_dir: pathlib.Path, run_id: str) -> tuple[pathlib.Path, pathlib.Path, pathlib.Path, str, dict]:
    iso_app = tmp_dir / "Thoughtbox-Isolated.app"
    orig_home = tmp_dir / "home-orig"
    bundle_id = f"dev.thoughtbox.likeforlike.{run_id}"
    subprocess.run(["ditto", str(orig_app_src), str(iso_app)], check=True, timeout=30)
    orig_home.mkdir(parents=True, exist_ok=True)
    plist_path = iso_app / "Contents" / "Info.plist"
    with plist_path.open("rb") as f:
        plist = plistlib.load(f)
    orig_meta = {
        "bundle_version": plist.get("CFBundleVersion"),
        "short_version": plist.get("CFBundleShortVersionString"),
        "writeon_commit": plist.get("WriteOnCommit"),
        "writeon_source": plist.get("WriteOnSource"),
    }
    exec_name = plist.get("CFBundleExecutable", "WriteOn")
    plist["CFBundleIdentifier"] = bundle_id
    plist["CFBundleName"] = "Thoughtbox Isolated"
    with plist_path.open("wb") as f:
        plistlib.dump(plist, f)
    subprocess.run(
        ["codesign", "--force", "--sign", "-", str(iso_app)],
        check=True,
        stdout=subprocess.DEVNULL,
        stderr=subprocess.DEVNULL,
        timeout=30,
    )
    return iso_app / "Contents" / "MacOS" / exec_name, orig_home, iso_app, bundle_id, orig_meta


def cleanup_isolated(
    proc: subprocess.Popen | None,
    iso_app: pathlib.Path | None,
    bundle_id: str | None,
    tmp_dir: pathlib.Path | None,
) -> None:
    if proc is not None and proc.poll() is None:
        proc.terminate()
        try:
            proc.wait(timeout=4)
        except subprocess.TimeoutExpired:
            proc.kill()
            proc.wait(timeout=2)
    if iso_app is not None and iso_app.exists():
        subprocess.run([LSREGISTER, "-u", str(iso_app)], stdout=subprocess.DEVNULL, stderr=subprocess.DEVNULL, timeout=10)
    if bundle_id:
        subprocess.run(["defaults", "delete", bundle_id], stdout=subprocess.DEVNULL, stderr=subprocess.DEVNULL, timeout=10)
        throwaway = REAL_HOME / "Library" / "Preferences" / f"{bundle_id}.plist"
        if throwaway.exists():
            try:
                throwaway.unlink()
            except OSError:
                pass
    if tmp_dir is not None and tmp_dir.exists():
        shutil.rmtree(tmp_dir, ignore_errors=True)


def inspect_lsof_forbidden(pid: int) -> list[str]:
    try:
        proc = subprocess.run(
            ["lsof", "-n", "-P", "-F", "n", "-p", str(pid)],
            capture_output=True,
            text=True,
            timeout=10,
        )
    except (subprocess.TimeoutExpired, OSError):
        return []
    forbidden_prefixes = [str(d) for d in REAL_APP_SUPPORT_DIRS]
    forbidden_exact = {str(p) for p in REAL_PREFS_PLISTS}
    hits = []
    for line in proc.stdout.splitlines():
        if not line.startswith("n"):
            continue
        p = line[1:]
        if any(p == pref or p.startswith(pref + "/") for pref in forbidden_prefixes) or p in forbidden_exact:
            hits.append(p)
    return sorted(set(hits))


def detect_external_user_apps(exclude_prefix: pathlib.Path | None = None) -> list[tuple[int, str]]:
    """Detect already-running Thought Box / Thought Box RS / thoughtbox / WriteOn user apps outside our process tree."""
    try:
        proc = subprocess.run(
            ["ps", "-axo", "pid=,ppid=,ucomm=,args="],
            capture_output=True,
            text=True,
            timeout=10,
        )
    except (subprocess.TimeoutExpired, OSError):
        return []
    if proc.returncode != 0:
        return []

    rows: list[tuple[int, int, str, str]] = []
    parent_of: dict[int, int] = {}
    children_of: dict[int, list[int]] = {}
    for line in proc.stdout.splitlines():
        parts = line.strip().split(None, 3)
        if len(parts) < 3:
            continue
        try:
            pid = int(parts[0])
            ppid = int(parts[1])
        except ValueError:
            continue
        ucomm = parts[2]
        args = parts[3] if len(parts) > 3 else ""
        rows.append((pid, ppid, ucomm, args))
        parent_of[pid] = ppid
        children_of.setdefault(ppid, []).append(pid)

    # Exclude ourselves, all ancestors, and all descendants.
    own_tree: set[int] = set()
    cur = os.getpid()
    while cur and cur not in own_tree:
        own_tree.add(cur)
        cur = parent_of.get(cur, 0)
    stack = [os.getpid()]
    while stack:
        node = stack.pop()
        for child in children_of.get(node, []):
            if child not in own_tree:
                own_tree.add(child)
                stack.append(child)

    exclude_str = str(exclude_prefix) if exclude_prefix is not None else None
    found: list[tuple[int, str]] = []
    for pid, _ppid, ucomm, args in rows:
        if pid in own_tree:
            continue
        if exclude_str and exclude_str in args:
            continue
        ucomm_low = ucomm.lower()
        is_user_app = (
            ucomm_low in {"thoughtboxrs", "thoughtbox", "writeon"}
            or "Thought Box.app/Contents/MacOS/" in args
            or "Thought Box RS.app/Contents/MacOS/" in args
            or "Thoughtbox.app/Contents/MacOS/" in args
        )
        if is_user_app:
            found.append((pid, ucomm))
    return sorted(set(found))


def run_orig_harness(scenario_body: str, out_dir: pathlib.Path, *, preflight: bool) -> dict:
    run_id = f"{'pre' if preflight else 'cap'}-{os.getpid()}-{int(time.time())}"
    tmp_dir = pathlib.Path(tempfile.mkdtemp(prefix=f"thoughtbox-lfl-{run_id}-"))
    before_snap = snapshot_real_library()
    proc: subprocess.Popen | None = None
    iso_app: pathlib.Path | None = None
    bundle_id: str | None = None
    lsof_hits: list[str] = []
    meta: dict = {}

    def on_sig(signum, _frame):
        cleanup_isolated(proc, iso_app, bundle_id, tmp_dir)
        sys.exit(128 + signum)

    signal.signal(signal.SIGINT, on_sig)
    signal.signal(signal.SIGTERM, on_sig)

    try:
        orig_exec, orig_home, iso_app, bundle_id, meta = prepare_isolated_orig(tmp_dir, run_id)
        scen_dir = tmp_dir / "scenarios"
        scen_dir.mkdir(parents=True, exist_ok=True)
        shutil.copy2(harness_js, scen_dir / "_harness.js")
        scen_file = scen_dir / "run.js"
        scen_file.write_text(scenario_body)

        run_out = tmp_dir / "out"
        run_out.mkdir(parents=True, exist_ok=True)
        # Seed shared fixture markdown files in run_out so scenario can read them via test.readFile.
        (run_out / "fixture-welcome.md").write_text((root / "src" / "welcome.md").read_text())
        (run_out / "fixture-rich.md").write_text(RICH_MD)
        (run_out / "fixture-light.md").write_text(LIGHT_MD)
        (run_out / "fixture-selection.md").write_text(SELECTION_MD)

        env = build_isolated_env(orig_home, is_rs=False)
        cmd = [
            str(orig_exec),
            "--ui-test", str(scen_file),
            "--out", str(run_out),
            "--size", "1280x807",
            "--zoom", "1.5",
            "--timeout", "60",
            "--setting", "themeMode=dark",
            "--setting", "themeDark=write-on",
            "--setting", "textSize=24",
            "--setting", "read=true",
            "--setting", "sound=false",
        ]
        log_path = tmp_dir / "app.log"
        with log_path.open("w") as log_f:
            proc = subprocess.Popen(cmd, env=env, stdout=log_f, stderr=subprocess.STDOUT)
            if preflight:
                time.sleep(2.5)
                if proc.poll() is None:
                    lsof_hits = inspect_lsof_forbidden(proc.pid)
            rc = proc.wait(timeout=75)

        res_path = run_out / "result.json"
        if not res_path.exists():
            app_log = log_path.read_text(errors="replace")
            raise RuntimeError(f"original harness exited {rc} without result.json:\n{app_log}")
        result = json.loads(res_path.read_text())
        if not result.get("ok"):
            raise RuntimeError(f"original harness failed: {result.get('failures')}")

        if not preflight:
            out_dir.mkdir(parents=True, exist_ok=True)
            copied = []
            for snap_name in result.get("snapshots", []):
                src_png = run_out / snap_name
                if src_png.exists():
                    shutil.copy2(src_png, out_dir / snap_name)
                    copied.append(snap_name)
            manifest = {
                "captured_at": time.strftime("%Y-%m-%dT%H:%M:%SZ", time.gmtime()),
                "size_logical": "1280x807",
                "zoom": 1.5,
                "size_physical": "1920x1210",
                "settings": {
                    "themeMode": "dark",
                    "themeDark": "write-on",
                    "textSize": 24,
                    "read": True,
                    "sound": False,
                },
                "original_app": str(orig_app_src),
                "original_meta": meta,
                "fixtures": {
                    "welcome": sha256_file(root / "src" / "welcome.md"),
                    "rich": hashlib.sha256(RICH_MD.encode()).hexdigest(),
                    "light": hashlib.sha256(LIGHT_MD.encode()).hexdigest(),
                    "selection": hashlib.sha256(SELECTION_MD.encode()).hexdigest(),
                },
                "snapshots": sorted(copied),
                "duration_ms": result.get("durationMs"),
            }
            (out_dir / "manifest.json").write_text(json.dumps(manifest, indent=2) + "\n")
        return {"result": result, "lsof_hits": lsof_hits, "meta": meta}
    finally:
        cleanup_isolated(proc, iso_app, bundle_id, tmp_dir)
        time.sleep(0.3)
        after_snap = snapshot_real_library()
        diffs = diff_snapshots(before_snap, after_snap)
        if diffs:
            print("SNAPSHOT GUARD FAIL during like-for-like capture:", file=sys.stderr)
            for d in diffs:
                print(f"  {d}", file=sys.stderr)
            sys.exit(1)
        print(f"SNAPSHOT GUARD PASS ({'preflight' if preflight else 'capture-orig'}): 0 differences in real Library")


def run_rs_captures() -> None:
    if not rs_bin.exists():
        raise SystemExit(f"error: RS binary not found at {rs_bin}")
    tmp_dir = pathlib.Path(tempfile.mkdtemp(prefix=f"thoughtbox-lfl-rs-{os.getpid()}-"))
    resolved_tmp = tmp_dir.resolve()
    external_apps = detect_external_user_apps(exclude_prefix=tmp_dir)
    before_snap = snapshot_real_library()
    active_procs: set[subprocess.Popen] = set()
    procs_lock = threading.Lock()
    all_lsof_hits: list[tuple[str, str]] = []
    capture_failed = False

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
        rs_exec = tmp_dir / "thoughtbox-isolated"
        shutil.copy2(rs_bin, rs_exec)
        rs_exec.chmod(0o755)

        rs_out.mkdir(parents=True, exist_ok=True)
        welcome_f = tmp_dir / "welcome.md"
        rich_f = tmp_dir / "rich.md"
        light_f = tmp_dir / "light.md"
        selection_f = tmp_dir / "selection.md"
        welcome_f.write_text((root / "src" / "welcome.md").read_text())
        rich_f.write_text(RICH_MD)
        light_f.write_text(LIGHT_MD)
        selection_f.write_text(SELECTION_MD)

        # (filename, logical_size, output_size, extra_args)
        jobs = [
            ("01-read-mode.png", "1280x807", "1920x1210", ["--font-size", "24", "--no-caret", str(welcome_f)]),
            ("02-edit-chrome.png", "1280x807", "1920x1210", ["--font-size", "24", "--edit", "--no-caret", str(welcome_f)]),
            ("03-alternatives-3rows.png", "1280x807", "1920x1210", ["--font-size", "24", "--edit", "--panel", "alternatives", "--no-caret", str(welcome_f)]),
            ("04-overflow-2chunks.png", "1280x807", "1920x1210", ["--font-size", "24", "--edit", "--panel", "overflow", "--no-caret", str(welcome_f)]),
            ("05-review-open-cards.png", "1280x807", "1920x1210", ["--font-size", "24", "--edit", "--panel", "review", "--sample-reviews", "--no-caret", str(welcome_f)]),
            ("06-palette-empty.png", "1280x807", "1920x1210", ["--font-size", "24", "--edit", "--panel", "palette", "--no-caret", str(welcome_f)]),
            ("08-shortcuts-card.png", "1280x807", "1920x1210", ["--font-size", "24", "--edit", "--panel", "shortcuts", "--no-caret", str(welcome_f)]),
            ("09-export.png", "1280x807", "1920x1210", ["--font-size", "24", "--edit", "--panel", "source", "--no-caret", str(welcome_f)]),
            ("10-share.png", "1280x807", "1920x1210", ["--font-size", "24", "--edit", "--panel", "share", "--no-caret", str(welcome_f)]),
            ("11-vim-normal.png", "1280x807", "1920x1210", ["--font-size", "24", "--edit", "--vim", "normal", str(welcome_f)]),
            ("12-rich-formatting.png", "1280x807", "1920x1210", ["--font-size", "20", "--edit", "--no-caret", str(rich_f)]),
            ("13-link-popover.png", "1280x807", "1920x1210", ["--font-size", "20", "--edit", "--panel", "link", "--no-caret", str(rich_f)]),
            ("14-light-theme.png", "1280x807", "1920x1210", ["--font-size", "24", "--edit", "--theme", "write-on-light", "--no-caret", str(light_f)]),
        ]
        if with_palette_query:
            jobs.append((
                "07-palette-typed-query.png", "1280x807", "1920x1210",
                ["--font-size", "24", "--edit", "--panel", "palette", "--palette-query", "exp", "--no-caret", str(welcome_f)],
            ))
        if with_selection:
            jobs.extend([
                ("15-word-selection-pill.png", "1280x807", "1920x1210", ["--font-size", "24", "--edit", "--select", "1:0..1:7", "--no-caret", str(selection_f)]),
                ("16-triple-click-block-selection.png", "1280x807", "1920x1210", ["--font-size", "24", "--edit", "--select", "block:1", "--no-caret", str(selection_f)]),
                ("17-drag-range-selection.png", "1280x807", "1920x1210", ["--font-size", "24", "--edit", "--select", "1:12..2:33", "--no-caret", str(selection_f)]),
            ])
        if with_settings:
            # Matches visual/baselines-exact/18-settings-general.png (standalone 780x520 native Settings window).
            jobs.append((
                "18-settings-general.png", "780x520", "780x520",
                ["--panel", "settings-window", "--settings-tab", "general", str(welcome_f)],
            ))

        def run_one(idx: int, spec: tuple[str, str, str, list[str]]) -> dict:
            filename, logical_sz, out_sz, extra = spec
            job_home = tmp_dir / f"home-rs-{idx:02d}"
            job_home.mkdir(parents=True, exist_ok=True)
            job_env = build_isolated_env(job_home, is_rs=True)
            resolved_home = pathlib.Path(job_env["HOME"]).resolve()
            resolved_cf = pathlib.Path(job_env["CFFIXED_USER_HOME"]).resolve()
            if (
                resolved_home == REAL_HOME
                or resolved_cf == REAL_HOME
                or not resolved_home.is_relative_to(resolved_tmp)
                or not resolved_cf.is_relative_to(resolved_tmp)
            ):
                raise RuntimeError(
                    f"isolated HOME check failed for {filename}: HOME={resolved_home}, CFFIXED_USER_HOME={resolved_cf}"
                )
            out_png = rs_out / filename
            cmd = [
                str(rs_exec),
                "--smoke", str(out_png),
                "--size", logical_sz,
                "--output-size", out_sz,
                *extra,
            ]
            proc = subprocess.Popen(
                cmd,
                env=job_env,
                stdout=subprocess.PIPE,
                stderr=subprocess.PIPE,
                text=True,
            )
            with procs_lock:
                active_procs.add(proc)
            lsof_hits: list[str] = []
            try:
                try:
                    stdout, stderr = proc.communicate(timeout=0.45)
                except subprocess.TimeoutExpired:
                    if proc.poll() is None:
                        lsof_hits = inspect_lsof_forbidden(proc.pid)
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
                            "lsof_hits": lsof_hits,
                        }
                return {
                    "idx": idx,
                    "filename": filename,
                    "returncode": proc.returncode,
                    "stdout": stdout,
                    "stderr": stderr,
                    "lsof_hits": lsof_hits,
                }
            finally:
                with procs_lock:
                    active_procs.discard(proc)

        workers = min(RS_JOBS, len(jobs))
        results: list[dict] = []
        with ThreadPoolExecutor(max_workers=workers) as pool:
            futures = [pool.submit(run_one, idx, spec) for idx, spec in enumerate(jobs)]
            for fut in as_completed(futures):
                results.append(fut.result())

        results.sort(key=lambda r: r["idx"])
        for r in results:
            for hit in r["lsof_hits"]:
                all_lsof_hits.append((r["filename"], hit))

        failures = [r for r in results if r["returncode"] != 0]
        if failures:
            capture_failed = True
            print(f"RS offscreen capture FAILED ({len(failures)}/{len(jobs)} screens failed):", file=sys.stderr)
            for f in failures:
                detail = (f["stderr"] or f["stdout"] or "").strip()
                print(f"  FAIL {f['filename']} (exit {f['returncode']}): {detail}", file=sys.stderr)
            sys.exit(1)

        print(f"RS offscreen capture complete: {len(jobs)} screens ({workers} workers) -> {rs_out}")
    finally:
        cleanup_procs()
        shutil.rmtree(tmp_dir, ignore_errors=True)
        if all_lsof_hits:
            print("SNAPSHOT GUARD FAIL during RS capture (spawned --smoke opened real Library paths):", file=sys.stderr)
            for fname, hit in all_lsof_hits:
                print(f"  {fname}: {hit}", file=sys.stderr)
            sys.exit(1)
        after_snap = snapshot_real_library()
        diffs = diff_snapshots(before_snap, after_snap)
        if diffs:
            if external_apps:
                pids_str = ", ".join(f"{pid} ({name})" for pid, name in external_apps)
                print(
                    f"SNAPSHOT GUARD PASS (external Thought Box PID {pids_str} active; "
                    f"isolated HOME verified; {len(diffs)} external Library change(s) ignored)"
                )
            else:
                print("SNAPSHOT GUARD FAIL during RS capture:", file=sys.stderr)
                for d in diffs:
                    print(f"  {d}", file=sys.stderr)
                sys.exit(1)
        elif not capture_failed:
            if external_apps:
                pids_str = ", ".join(f"{pid} ({name})" for pid, name in external_apps)
                print(
                    f"SNAPSHOT GUARD PASS (capture-rs): 0 differences in real Library "
                    f"(external Thought Box PID {pids_str} active; isolated HOME verified)"
                )
            else:
                print("SNAPSHOT GUARD PASS (capture-rs): 0 differences in real Library")


if mode == "preflight":
    preflight_js = """
const env = await t.call('test.environment');
t.assert(env.onADisplay === false, `expected onADisplay=false, got ${env.onADisplay}`);
t.assert(env.alpha === 0, `expected alpha=0, got ${env.alpha}`);
t.assert(env.active === false, `expected active=false, got ${env.active}`);
await t.wait(4500);
await t.snap('preflight');
t.log('env', JSON.stringify({ onADisplay: env.onADisplay, alpha: env.alpha, active: env.active, home: env.home, support: env.support }));
"""
    info = run_orig_harness(preflight_js, orig_out, preflight=True)
    print("PREFLIGHT LSOF FORBIDDEN HITS:", info["lsof_hits"] or "(none — PASS)")
    print("PREFLIGHT LOGS:", info["result"].get("logs"))
    if info["lsof_hits"]:
        sys.exit(1)
    print("PREFLIGHT RESULT: PASS")
elif mode == "capture-orig":
    info = run_orig_harness(scenario_js.read_text(), orig_out, preflight=False)
    print(f"ORIGINAL BASELINES CAPTURED: {len(info['result'].get('snapshots', []))} PNGs -> {orig_out}")
elif mode == "capture-rs":
    run_rs_captures()
elif mode == "all":
    info = run_orig_harness(scenario_js.read_text(), orig_out, preflight=False)
    print(f"ORIGINAL BASELINES CAPTURED: {len(info['result'].get('snapshots', []))} PNGs -> {orig_out}")
    run_rs_captures()
PY
