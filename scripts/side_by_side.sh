#!/usr/bin/env bash
# side_by_side.sh — Isolated live side-by-side comparison harness (Original Thoughtbox vs Thought Box RS).
#
# Hard safety invariants (PLAN.md / COORDINATION.md):
#   1. Full OS-level home & prefs isolation:
#      - Original Thoughtbox.app runs from an ephemeral copy with a throwaway CFBundleIdentifier,
#        BOTH CFFIXED_USER_HOME and HOME set to the temp dir, SHELL=/usr/bin/false, temp --socket,
#        temp .md file, and all AI API env vars unset.
#      - Thought Box RS runs with BOTH HOME and CFFIXED_USER_HOME set to its own temp dir,
#        THOUGHTBOX_KEYCHAIN=off, temp WRITEON_SOCKET / --socket, temp .md file, and all AI env vars unset.
#      - No workflow may trigger AI (`??`, `ctrl,shift,g`).
#   2. Real Library snapshot guard:
#      - Snapshots (path, size, mtime_ns, sha256) of ~/Library/Application Support/Write_On,
#        ~/Library/Application Support/Thoughtbox RS, and real prefs plists before launch,
#        after each workflow, and at exit. On any diff: kills spawned apps, prints exact diff, exits non-zero.
#   3. Target PID + window bounds guard:
#      - Before EVERY keyboard or mouse step, asserts frontmost app PID == target PID (via lsappinfo)
#        and window bounds match expected geometry (via peekaboo window list). Aborts on mismatch.
#   4. Strict cleanup on EXIT / INT / TERM / ERR:
#      - Stops recorder, terminates ONLY spawned PIDs, unregisters temp .app via lsregister -u,
#        deletes ONLY this run's throwaway defaults domain (`defaults delete <id>`) and plist,
#        and removes temp directories.
#   5. `--preflight` mode:
#      - Launches isolated original for 5 s with ZERO input, inspects `lsof -p <pid>` and the
#        before/after Library snapshot guard to prove nothing under real Library paths was opened or modified.
#
# Usage:
#   ./scripts/side_by_side.sh --dry-run [--phase open-questions|parity|all] [--orig-only]
#   ./scripts/side_by_side.sh --preflight
#   ./scripts/side_by_side.sh --allow-live --phase open-questions --orig-only
#   ./scripts/side_by_side.sh --allow-live --workflow s4-scrolling-and-isolation
set -euo pipefail

ROOT="$(cd "$(dirname "${BASH_SOURCE[0]}")/.." && pwd)"
WORKFLOWS_FILE="$ROOT/scripts/side_by_side_workflows.json"
OUT_ROOT="$ROOT/build/results/side-by-side"
ORIG_APP_SRC="/Applications/Thoughtbox.app"
RS_BIN="$ROOT/target/debug/thoughtbox"
WORKFLOW="all"
PHASE="all"
ORIG_ONLY=0
MODE=""

usage() {
  cat <<'EOF'
Usage: scripts/side_by_side.sh (--dry-run | --preflight | --allow-live) [options]

Modes (exactly one required):
  --dry-run                     Print planned isolation, launch, capture, and input steps
                                without launching apps or touching the screen.
  --preflight                   Launch ONLY the isolated original for 5 s with ZERO input,
                                prove via `lsof -p <pid>` and real-Library snapshot guard that
                                no real Library paths were opened or modified, then clean up.
  --allow-live                  Run live interactive workflows (only after lead clears it).

Options:
  --phase <open-questions|parity|all>
                                Filter workflows by phase (default: all).
  --workflow <name|all>         Run one named workflow from scripts/side_by_side_workflows.json.
  --orig-only                   Launch only the isolated original Thoughtbox.app.
  --orig-app <path>             Path to original Thoughtbox.app (default: /Applications/Thoughtbox.app)
  --rs-bin <path>               Path to thoughtbox binary (default: target/debug/thoughtbox)
  --out <dir>                   Output root (default: build/results/side-by-side)
  -h, --help                    Show this help
EOF
}

while [ $# -gt 0 ]; do
  case "$1" in
    --dry-run) MODE="dry-run"; shift ;;
    --preflight) MODE="preflight"; shift ;;
    --allow-live) MODE="live"; shift ;;
    --phase) PHASE="$2"; shift 2 ;;
    --workflow) WORKFLOW="$2"; shift 2 ;;
    --orig-only) ORIG_ONLY=1; shift ;;
    --orig-app) ORIG_APP_SRC="$2"; shift 2 ;;
    --rs-bin) RS_BIN="$2"; shift 2 ;;
    --out) OUT_ROOT="$2"; shift 2 ;;
    -h|--help) usage; exit 0 ;;
    *) echo "error: unknown option '$1'" >&2; usage >&2; exit 2 ;;
  esac
done

[ -n "$MODE" ] || { echo "error: must pass one of --dry-run, --preflight, or --allow-live" >&2; usage >&2; exit 2; }

case "$PHASE" in
  all|open-questions|parity) ;;
  *) echo "error: unknown --phase '$PHASE' (expected open-questions|parity|all)" >&2; exit 2 ;;
esac

[ -f "$WORKFLOWS_FILE" ] || { echo "error: missing workflows file $WORKFLOWS_FILE" >&2; exit 2; }
command -v python3 >/dev/null 2>&1 || { echo "error: python3 required" >&2; exit 2; }

if [ "$MODE" = "live" ] || [ "$MODE" = "preflight" ]; then
  [ -d "$ORIG_APP_SRC" ] || { echo "error: original app not found at $ORIG_APP_SRC" >&2; exit 2; }
fi

if [ "$MODE" = "live" ]; then
  command -v peekaboo >/dev/null 2>&1 || { echo "error: peekaboo CLI required" >&2; exit 2; }
  if [ "$ORIG_ONLY" = 0 ]; then
    [ -x "$RS_BIN" ] || { echo "error: Thought Box RS binary not executable at $RS_BIN (run ./pilot build)" >&2; exit 2; }
  fi
  # Read-only permission preflight (--no-remote avoids wedged daemon) so we never trigger OS prompts.
  PERM_JSON="$(peekaboo permissions status --no-remote --json 2>/dev/null || true)"
  if ! python3 -c '
import json, sys
try:
    d = json.loads(sys.argv[1])
except Exception:
    sys.exit(1)
perms = d.get("data", {}).get("permissions", [])
if not perms:
    sys.exit(1)
for p in perms:
    if p.get("isRequired") and not p.get("isGranted"):
        sys.exit(1)
' "$PERM_JSON"; then
    echo "error: Peekaboo screen_recording/accessibility permissions not granted; refusing to trigger OS prompt" >&2
    exit 2
  fi
fi

exec python3 -u - "$ROOT" "$WORKFLOWS_FILE" "$OUT_ROOT" "$ORIG_APP_SRC" "$RS_BIN" "$WORKFLOW" "$PHASE" "$ORIG_ONLY" "$MODE" <<'PY'
import ctypes
import hashlib
import json
import os
import pathlib
import plistlib
import re
import shutil
import signal
import subprocess
import sys
import tempfile
import time

root = pathlib.Path(sys.argv[1])
workflows_path = pathlib.Path(sys.argv[2])
out_root = pathlib.Path(sys.argv[3])
orig_app_src = pathlib.Path(sys.argv[4])
rs_bin = pathlib.Path(sys.argv[5])
selected_workflow = sys.argv[6]
selected_phase = sys.argv[7]
orig_only = sys.argv[8] == "1"
mode = sys.argv[9]  # "dry-run" | "preflight" | "live"
dry_run = mode == "dry-run"

REAL_HOME = pathlib.Path(os.path.expanduser("~")).resolve()
REAL_APP_SUPPORT_DIRS = [
    REAL_HOME / "Library" / "Application Support" / "Write_On",
    REAL_HOME / "Library" / "Application Support" / "Thoughtbox RS",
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

FORBIDDEN_HOTKEYS = {"ctrl,shift,g"}

spec = json.loads(workflows_path.read_text())
geom = spec["geometry"]
fixtures = spec["fixtures"]
all_workflows = spec["workflows"]


def validate_no_ai_triggers(workflows: list[dict]) -> None:
    for wf in workflows:
        for idx, step in enumerate(wf.get("steps", [])):
            act = step.get("action")
            if act == "type" and "??" in step.get("text", ""):
                raise SystemExit(f"error: workflow {wf['name']} step {idx} triggers AI ('??' forbidden)")
            if act == "hotkey" and step.get("keys", "").lower() in FORBIDDEN_HOTKEYS:
                raise SystemExit(f"error: workflow {wf['name']} step {idx} triggers AI ({step['keys']} forbidden)")


def file_record(path: pathlib.Path) -> dict:
    st = path.lstat()
    digest = None
    if path.is_file() and not path.is_symlink():
        h = hashlib.sha256()
        with path.open("rb") as f:
            for chunk in iter(lambda: f.read(65536), b""):
                h.update(chunk)
        digest = h.hexdigest()
    return {
        "size": st.st_size,
        "mtime_ns": st.st_mtime_ns,
        "sha256": digest,
    }


def snapshot_real_library() -> dict[str, dict]:
    snap: dict[str, dict] = {}
    for base in REAL_APP_SUPPORT_DIRS:
        if base.exists():
            for p in sorted(base.rglob("*")):
                if p.is_file() or p.is_symlink():
                    try:
                        snap[str(p)] = file_record(p)
                    except OSError as exc:
                        snap[str(p)] = {"error": str(exc)}
    for plist in REAL_PREFS_PLISTS:
        if plist.exists():
            try:
                snap[str(plist)] = file_record(plist)
            except OSError as exc:
                snap[str(plist)] = {"error": str(exc)}
    return snap


def diff_snapshots(before: dict[str, dict], after: dict[str, dict]) -> list[str]:
    diffs: list[str] = []
    all_keys = sorted(set(before) | set(after))
    for k in all_keys:
        b = before.get(k)
        a = after.get(k)
        if b is None:
            diffs.append(f"ADDED   {k}: {a}")
        elif a is None:
            diffs.append(f"REMOVED {k}: {b}")
        elif b != a:
            diffs.append(f"CHANGED {k}:\n  before={b}\n  after ={a}")
    return diffs


def build_isolated_env(target_home: pathlib.Path, socket_path: pathlib.Path, *, is_rs: bool) -> dict[str, str]:
    env = dict(os.environ)
    for k in UNSET_AI_ENV:
        env.pop(k, None)
    env["HOME"] = str(target_home)
    env["CFFIXED_USER_HOME"] = str(target_home)
    env["WRITEON_SOCKET"] = str(socket_path)
    env["SHELL"] = "/usr/bin/false"
    if is_rs:
        env["THOUGHTBOX_KEYCHAIN"] = "off"
    return env


def run_cmd(cmd: list[str], *, env: dict | None = None, check: bool = True) -> None:
    if cmd and cmd[0] == "peekaboo" and "--no-remote" not in cmd:
        cmd = [*cmd, "--no-remote"]
    if dry_run:
        prefix = ""
        if env:
            tags = [f"{k}={env[k]}" for k in ("HOME", "CFFIXED_USER_HOME", "THOUGHTBOX_KEYCHAIN", "SHELL") if k in env]
            if tags:
                prefix = " ".join(tags) + " "
        print(f"[dry-run] {prefix}{' '.join(cmd)}")
        return
    subprocess.run(cmd, env=env, check=check)


def prepare_isolated_orig(tmp_dir: pathlib.Path, run_id: str) -> tuple[pathlib.Path, pathlib.Path, pathlib.Path, str]:
    iso_app = tmp_dir / "Thoughtbox-Isolated.app"
    orig_home = tmp_dir / "home-orig"
    bundle_id = f"dev.thoughtbox.sidebyside.{run_id}"
    plist_path = iso_app / "Contents" / "Info.plist"
    if dry_run:
        print(f"[dry-run] ditto {orig_app_src} {iso_app}")
        print(f"[dry-run] patch CFBundleIdentifier -> {bundle_id} in {plist_path}")
        print(f"[dry-run] codesign --force --sign - {iso_app}")
        return iso_app / "Contents" / "MacOS" / "WriteOn", orig_home, iso_app, bundle_id

    subprocess.run(["ditto", str(orig_app_src), str(iso_app)], check=True)
    orig_home.mkdir(parents=True, exist_ok=True)
    with plist_path.open("rb") as f:
        plist = plistlib.load(f)
    exec_name = plist.get("CFBundleExecutable", "WriteOn")
    plist["CFBundleIdentifier"] = bundle_id
    plist["CFBundleName"] = "Thoughtbox Isolated"
    with plist_path.open("wb") as f:
        plistlib.dump(plist, f)
    subprocess.run(["codesign", "--force", "--sign", "-", str(iso_app)], check=True, stdout=subprocess.DEVNULL, stderr=subprocess.DEVNULL)
    return iso_app / "Contents" / "MacOS" / exec_name, orig_home, iso_app, bundle_id


def cleanup_isolated_run(
    procs: list[subprocess.Popen | None],
    rec_proc: subprocess.Popen | None,
    iso_app: pathlib.Path | None,
    bundle_id: str | None,
    tmp_dir: pathlib.Path | None,
) -> None:
    if rec_proc is not None and rec_proc.poll() is None:
        rec_proc.send_signal(signal.SIGINT)
        try:
            rec_proc.wait(timeout=5)
        except subprocess.TimeoutExpired:
            rec_proc.kill()
            rec_proc.wait(timeout=2)
    for p in procs:
        if p is not None and p.poll() is None:
            p.terminate()
            try:
                p.wait(timeout=3)
            except subprocess.TimeoutExpired:
                p.kill()
                p.wait(timeout=2)
    if iso_app is not None and iso_app.exists():
        subprocess.run([LSREGISTER, "-u", str(iso_app)], stdout=subprocess.DEVNULL, stderr=subprocess.DEVNULL)
    if bundle_id:
        subprocess.run(["defaults", "delete", bundle_id], stdout=subprocess.DEVNULL, stderr=subprocess.DEVNULL)
        # Remove ONLY the throwaway plist created by this exact run_id.
        throwaway_plist = REAL_HOME / "Library" / "Preferences" / f"{bundle_id}.plist"
        if throwaway_plist.exists():
            try:
                throwaway_plist.unlink()
            except OSError:
                pass
    if tmp_dir is not None and tmp_dir.exists():
        shutil.rmtree(tmp_dir, ignore_errors=True)


def get_frontmost_pid() -> int:
    front = subprocess.check_output(["lsappinfo", "front"], text=True).strip()
    out = subprocess.check_output(["lsappinfo", "info", "-only", "pid", front], text=True)
    m = re.search(r'"pid"\s*=\s*(\d+)', out)
    if not m:
        raise RuntimeError(f"unable to parse frontmost PID from lsappinfo output: {out!r}")
    return int(m.group(1))


def wait_for_window(pid: int, timeout: float = 12.0) -> None:
    deadline = time.monotonic() + timeout
    while time.monotonic() < deadline:
        proc = subprocess.run(
            ["peekaboo", "window", "list", "--no-remote", "--pid", str(pid), "--json"],
            capture_output=True,
            text=True,
        )
        if proc.returncode == 0:
            try:
                data = json.loads(proc.stdout)
                for w in data.get("data", {}).get("windows", []):
                    b = w.get("bounds")
                    if isinstance(b, dict):
                        ww, wh = b.get("width", 0), b.get("height", 0)
                    elif isinstance(b, list) and len(b) == 2:
                        ww, wh = b[1][0], b[1][1]
                    else:
                        ww, wh = 0, 0
                    if ww >= 300 and wh >= 300:
                        return
            except (json.JSONDecodeError, TypeError, IndexError):
                pass
        time.sleep(0.25)
    raise RuntimeError(f"timed out waiting {timeout}s for renderable window (>=300x300) on PID {pid}")


def set_window_bounds_retry(pid: int, box: dict) -> None:
    cmd = [
        "peekaboo", "window", "set-bounds", "--pid", str(pid),
        "--x", str(box["x"]), "--y", str(box["y"]),
        "--width", str(box["width"]), "--height", str(box["height"]),
        "--no-remote",
    ]
    last_err = None
    for _ in range(5):
        subprocess.run(
            ["peekaboo", "window", "focus", "--pid", str(pid), "--no-remote"],
            capture_output=True,
            text=True,
        )
        time.sleep(0.15)
        proc = subprocess.run(cmd, capture_output=True, text=True)
        if proc.returncode == 0:
            return
        last_err = proc.stderr.strip() or proc.stdout.strip()
        time.sleep(0.4)
    raise RuntimeError(f"set-bounds failed for PID {pid} ({box}): {last_err}")


def assert_target_frontmost_and_bounds(target_pid: int, expected_box: dict, tol: int = 12) -> None:
    front_pid = get_frontmost_pid()
    if front_pid != target_pid:
        raise RuntimeError(
            f"SAFETY ABORT: frontmost PID is {front_pid}, expected target PID {target_pid}; "
            "refusing to send keyboard/mouse input to the wrong app"
        )
    raw = subprocess.check_output(
        ["peekaboo", "window", "list", "--no-remote", "--pid", str(target_pid), "--json"],
        text=True,
    )
    data = json.loads(raw)
    windows = data.get("data", {}).get("windows", [])
    if not windows:
        raise RuntimeError(f"SAFETY ABORT: no renderable windows found for PID {target_pid}")
    matched = False
    observed = []
    for w in windows:
        b = w.get("bounds")
        if isinstance(b, dict) and all(k in b for k in ("x", "y", "width", "height")):
            x, y, ww, wh = b["x"], b["y"], b["width"], b["height"]
        elif isinstance(b, list) and len(b) == 2:
            x, y = b[0]
            ww, wh = b[1]
        else:
            continue
        observed.append((x, y, ww, wh))
        if (
            abs(x - expected_box["x"]) <= tol
            and abs(y - expected_box["y"]) <= tol
            and abs(ww - expected_box["width"]) <= tol
            and abs(wh - expected_box["height"]) <= tol
        ):
            matched = True
            break
    if not matched:
        raise RuntimeError(
            f"SAFETY ABORT: window bounds mismatch for PID {target_pid}: "
            f"expected {expected_box} (±{tol}px), observed {observed}"
        )


def inspect_lsof_real_library(pid: int) -> tuple[list[str], list[str]]:
    """Return (all_paths_under_real_library, forbidden_real_writeon_or_thoughtbox_paths)."""
    proc = subprocess.run(["lsof", "-n", "-P", "-F", "n", "-p", str(pid)], capture_output=True, text=True)
    lib_prefix = str(REAL_HOME / "Library") + "/"
    forbidden_prefixes = [str(d) for d in REAL_APP_SUPPORT_DIRS]
    forbidden_exact = {str(p) for p in REAL_PREFS_PLISTS}
    under_real_lib: list[str] = []
    forbidden_hits: list[str] = []
    for line in proc.stdout.splitlines():
        if not line.startswith("n"):
            continue
        path = line[1:]
        if path.startswith(lib_prefix):
            under_real_lib.append(path)
        if any(path == pref or path.startswith(pref + "/") for pref in forbidden_prefixes) or path in forbidden_exact:
            forbidden_hits.append(path)
    return sorted(set(under_real_lib)), sorted(set(forbidden_hits))


def run_preflight() -> int:
    run_id = f"preflight-{os.getpid()}-{int(time.time())}"
    tmp_dir = pathlib.Path(tempfile.mkdtemp(prefix=f"thoughtbox-sbs-{run_id}-"))
    orig_doc = tmp_dir / "doc-preflight.md"
    orig_doc.write_text(fixtures["prose"])

    before_snap = snapshot_real_library()
    orig_proc = None
    iso_app = None
    bundle_id = None
    lsof_real_lib: list[str] = []
    lsof_forbidden: list[str] = []
    interrupted = False

    def handle_sig(signum, _frame):
        nonlocal interrupted
        interrupted = True
        cleanup_isolated_run([orig_proc], None, iso_app, bundle_id, tmp_dir)
        sys.exit(128 + signum)

    signal.signal(signal.SIGINT, handle_sig)
    signal.signal(signal.SIGTERM, handle_sig)

    try:
        orig_exec, orig_home, iso_app, bundle_id = prepare_isolated_orig(tmp_dir, run_id)
        sock = orig_home / "control.sock"
        orig_env = build_isolated_env(orig_home, sock, is_rs=False)
        orig_cmd = [
            str(orig_exec),
            "-ApplePersistenceIgnoreState", "YES",
            "--socket", str(sock),
            str(orig_doc),
        ]
        print(f"PREFLIGHT: launching isolated original ({bundle_id}) for 5 s with ZERO input...")
        print(f"  HOME={orig_env['HOME']}")
        print(f"  CFFIXED_USER_HOME={orig_env['CFFIXED_USER_HOME']}")
        print(f"  SHELL={orig_env['SHELL']}")
        print(f"  SOCKET={sock}")
        orig_proc = subprocess.Popen(orig_cmd, env=orig_env, stdout=subprocess.DEVNULL, stderr=subprocess.DEVNULL)
        time.sleep(4.0)
        if orig_proc.poll() is not None:
            print(f"FAIL preflight: isolated original exited early with code {orig_proc.returncode}", file=sys.stderr)
            return 1
        lsof_real_lib, lsof_forbidden = inspect_lsof_real_library(orig_proc.pid)
        time.sleep(1.0)
    finally:
        cleanup_isolated_run([orig_proc], None, iso_app, bundle_id, tmp_dir)

    if interrupted:
        return 130

    # Wait briefly for cfprefsd / filesystem to settle after cleanup, then verify snapshot guard.
    time.sleep(0.5)
    after_snap = snapshot_real_library()
    snap_diffs = diff_snapshots(before_snap, after_snap)
    throwaway_plist = REAL_HOME / "Library" / "Preferences" / f"{bundle_id}.plist"
    throwaway_cleaned = not throwaway_plist.exists()

    print("\n--- PREFLIGHT LSOF (paths under real ~/Library) ---")
    if lsof_real_lib:
        for p in lsof_real_lib:
            print(f"  {p}")
    else:
        print("  (none)")

    print("\n--- PREFLIGHT FORBIDDEN REAL WRITEON/THOUGHTBOX LSOF HITS ---")
    if lsof_forbidden:
        for p in lsof_forbidden:
            print(f"  FORBIDDEN: {p}")
    else:
        print("  (none — PASS)")

    print("\n--- PREFLIGHT REAL LIBRARY SNAPSHOT DIFF (before vs after) ---")
    if snap_diffs:
        for d in snap_diffs:
            print(f"  DIFF: {d}")
    else:
        print("  (0 differences — PASS)")

    print(f"\n--- PREFLIGHT CLEANUP ---")
    print(f"  throwaway plist removed ({throwaway_plist.name}): {throwaway_cleaned}")
    print(f"  temp dir removed ({tmp_dir}): {not tmp_dir.exists()}")

    ok = (not lsof_forbidden) and (not snap_diffs) and throwaway_cleaned and (not tmp_dir.exists())
    print(f"\nPREFLIGHT RESULT: {'PASS' if ok else 'FAIL'}")
    return 0 if ok else 1


if mode == "preflight":
    sys.exit(run_preflight())

if selected_workflow != "all":
    workflows = [w for w in all_workflows if w["name"] == selected_workflow]
    if not workflows:
        names = ", ".join(w["name"] for w in all_workflows)
        print(f"error: unknown workflow '{selected_workflow}' (available: {names})", file=sys.stderr)
        sys.exit(2)
elif selected_phase != "all":
    workflows = [w for w in all_workflows if w.get("phase") == selected_phase]
else:
    workflows = all_workflows

validate_no_ai_triggers(workflows)


def native_triple_click(gx: float, gy: float) -> None:
    """Send a genuine macOS CGEvent triple-click (clickState 1, 2, 3) at global screen coords."""
    class CGPoint(ctypes.Structure):
        _fields_ = [("x", ctypes.c_double), ("y", ctypes.c_double)]

    cg = ctypes.CDLL("/System/Library/Frameworks/CoreGraphics.framework/CoreGraphics")
    cg.CGEventCreateMouseEvent.argtypes = [ctypes.c_void_p, ctypes.c_uint32, CGPoint, ctypes.c_uint32]
    cg.CGEventCreateMouseEvent.restype = ctypes.c_void_p
    cg.CGEventSetIntegerValueField.argtypes = [ctypes.c_void_p, ctypes.c_uint32, ctypes.c_int64]
    cg.CGEventPost.argtypes = [ctypes.c_uint32, ctypes.c_void_p]
    cg.CFRelease.argtypes = [ctypes.c_void_p]

    kCGEventLeftMouseDown = 1
    kCGEventLeftMouseUp = 2
    kCGMouseButtonLeft = 0
    kCGMouseEventClickState = 1
    kCGHIDEventTap = 0
    pt = CGPoint(gx, gy)

    for click_state in (1, 2, 3):
        down = cg.CGEventCreateMouseEvent(None, kCGEventLeftMouseDown, pt, kCGMouseButtonLeft)
        cg.CGEventSetIntegerValueField(down, kCGMouseEventClickState, click_state)
        cg.CGEventPost(kCGHIDEventTap, down)
        cg.CFRelease(down)
        time.sleep(0.015)
        up = cg.CGEventCreateMouseEvent(None, kCGEventLeftMouseUp, pt, kCGMouseButtonLeft)
        cg.CGEventSetIntegerValueField(up, kCGMouseEventClickState, click_state)
        cg.CGEventPost(kCGHIDEventTap, up)
        cg.CFRelease(up)
        time.sleep(0.035)


def step_to_peekaboo(step: dict, win_box: dict) -> list[list[str]]:
    act = step["action"]
    wx, wy = win_box["x"], win_box["y"]
    if act == "move":
        return [["peekaboo", "move", "--coords", f"{wx + step['rx']},{wy + step['ry']}"]]
    if act == "right_click":
        return [["peekaboo", "click", "--coords", f"{wx + step['rx']},{wy + step['ry']}", "--right", "--foreground"]]
    if act == "click":
        gx = wx + step["rx"]
        gy = wy + step["ry"]
        count = int(step.get("count", 1))
        mods = step.get("modifiers")
        if count == 2:
            return [["peekaboo", "click", "--coords", f"{gx},{gy}", "--double", "--foreground"]]
        if count == 3:
            return [["__TRIPLE_CLICK__", str(gx), str(gy)]]
        if mods == "shift":
            return [[
                "peekaboo", "drag",
                "--from-coords", f"{gx},{gy}",
                "--to-coords", f"{gx},{gy}",
                "--modifiers", "shift",
                "--duration", "50",
                "--steps", "1",
            ]]
        return [["peekaboo", "click", "--coords", f"{gx},{gy}", "--foreground"]]
    if act == "drag":
        fx, fy = wx + step["from_rx"], wy + step["from_ry"]
        tx, ty = wx + step["to_rx"], wy + step["to_ry"]
        return [[
            "peekaboo", "drag",
            "--from-coords", f"{fx},{fy}",
            "--to-coords", f"{tx},{ty}",
            "--duration", str(step.get("duration_ms", 500)),
            "--steps", str(step.get("steps", 16)),
        ]]
    if act == "scroll":
        gx, gy = wx + step["rx"], wy + step["ry"]
        cmd = [
            "peekaboo", "scroll",
            "--direction", step["direction"],
            "--amount", str(step["amount"]),
        ]
        if step.get("smooth"):
            cmd.append("--smooth")
        return [
            ["peekaboo", "move", "--coords", f"{gx},{gy}"],
            cmd,
        ]
    if act == "hotkey":
        return [["peekaboo", "hotkey", step["keys"]]]
    if act == "press":
        return [["peekaboo", "press", step["key"]]]
    if act == "type":
        return [["peekaboo", "type", step["text"]]]
    raise ValueError(f"unsupported workflow action: {act}")


session_before_snap = {} if dry_run else snapshot_real_library()

for wf in workflows:
    name = wf["name"]
    wf_out = out_root / name
    run_id = f"{os.getpid()}-{name}"
    tmp_dir = (
        pathlib.Path(f"/tmp/thoughtbox-sbs-{run_id}")
        if dry_run
        else pathlib.Path(tempfile.mkdtemp(prefix=f"thoughtbox-sbs-{name}-"))
    )
    rs_home = tmp_dir / "home-rs"
    orig_doc = tmp_dir / "doc-orig.md"
    rs_doc = tmp_dir / "doc-rs.md"
    fixture_text = fixtures[wf["fixture"]]
    capture_region = geom["orig_capture_region"] if orig_only else geom["capture_region"]
    video_name = "orig.mp4" if orig_only else "side-by-side.mp4"

    print(f"=== Workflow: {name} [{wf['phase']} · {wf['section']}] — {wf['description']} ===")
    orig_exec, orig_home, iso_app, bundle_id = prepare_isolated_orig(tmp_dir, run_id)

    orig_sock = orig_home / "control.sock"
    rs_sock = rs_home / "control.sock"
    orig_env = build_isolated_env(orig_home, orig_sock, is_rs=False)
    rs_env = build_isolated_env(rs_home, rs_sock, is_rs=True)
    rs_exec = tmp_dir / "thoughtbox-isolated"

    orig_cmd = [
        str(orig_exec),
        "-ApplePersistenceIgnoreState", "YES",
        "--socket", str(orig_sock),
        str(orig_doc),
    ]
    rs_cmd = [
        str(rs_exec),
        "--size", f"{geom['rs']['width']}x{geom['rs']['height']}",
        "--socket", str(rs_sock),
        str(rs_doc),
    ]
    orig_rect = f"{geom['orig']['x']},{geom['orig']['y']},{geom['orig']['width']},{geom['orig']['height']}"
    rs_rect = f"{geom['rs']['x']},{geom['rs']['y']},{geom['rs']['width']},{geom['rs']['height']}"
    rec_cmd = [
        "peekaboo", "capture", "live",
        "--no-remote",
        "--capture-engine", "cg",
        "--mode", "area",
        "--region", capture_region,
        "--duration", str(wf["duration_sec"]),
        "--active-fps", "10",
        "--path", str(wf_out / "frames"),
        "--video-out", str(wf_out / video_name),
    ]

    if dry_run:
        print(f"[dry-run] snapshot real Library guard (Write_On, Thoughtbox RS, real prefs plists)")
        print(f"[dry-run] unset AI env vars: {', '.join(UNSET_AI_ENV)}")
        print(f"[dry-run] write fixture '{wf['fixture']}' -> {orig_doc}" + ("" if orig_only else f" and {rs_doc}"))
        print(f"[dry-run] mkdir -p {wf_out}/frames")
        run_cmd(orig_cmd, env=orig_env)
        if not orig_only:
            print(f"[dry-run] cp {rs_bin} {rs_exec}")
            run_cmd(rs_cmd, env=rs_env)
        run_cmd([
            "peekaboo", "window", "set-bounds", "--pid", "<ORIG_PID>",
            "--x", str(geom["orig"]["x"]), "--y", str(geom["orig"]["y"]),
            "--width", str(geom["orig"]["width"]), "--height", str(geom["orig"]["height"]),
        ])
        if not orig_only:
            run_cmd([
                "peekaboo", "window", "set-bounds", "--pid", "<RS_PID>",
                "--x", str(geom["rs"]["x"]), "--y", str(geom["rs"]["y"]),
                "--width", str(geom["rs"]["width"]), "--height", str(geom["rs"]["height"]),
            ])
        print(f"[dry-run] start recorder (bg): {' '.join(rec_cmd)}")
        sides = [("orig", "<ORIG_PID>", geom["orig"])] if orig_only else [
            ("orig", "<ORIG_PID>", geom["orig"]),
            ("rs", "<RS_PID>", geom["rs"]),
        ]
        for step in wf["steps"]:
            if step["action"] == "screenshot":
                lbl = step["label"]
                run_cmd(["screencapture", "-x", "-R", orig_rect, str(wf_out / f"{lbl}-orig.png")])
                if not orig_only:
                    run_cmd(["screencapture", "-x", "-R", rs_rect, str(wf_out / f"{lbl}-rs.png")])
                    run_cmd(["screencapture", "-x", "-R", capture_region, str(wf_out / f"{lbl}-both.png")])
            elif step["action"] == "burst":
                print(f"[dry-run] capture burst '{step['label']}' ({step['count']} frames @ {step['interval_ms']}ms) via screencapture -x -R {orig_rect}")
            elif step["action"] == "sleep_ms":
                run_cmd(["peekaboo", "sleep", str(step["ms"])])
            else:
                for _, pid_tok, box in sides:
                    run_cmd(["peekaboo", "window", "focus", "--pid", pid_tok])
                    print(f"[dry-run] assert frontmost PID == {pid_tok} and window bounds == {box}")
                    for c in step_to_peekaboo(step, box):
                        if c and c[0] == "__TRIPLE_CLICK__":
                            print(f"[dry-run] native_triple_click({c[1]}, {c[2]})")
                        else:
                            run_cmd(c)
        print(f"[dry-run] cleanup: stop recorder, terminate PIDs, lsregister -u {iso_app}, defaults delete {bundle_id}, rm throwaway plist, rm -rf {tmp_dir}")
        print("[dry-run] compare real Library snapshot guard (fail non-zero on any diff)")
        continue

    wf_before_snap = snapshot_real_library()
    wf_out.mkdir(parents=True, exist_ok=True)
    (wf_out / "frames").mkdir(parents=True, exist_ok=True)
    orig_doc.write_text(fixture_text)
    # Seed isolated temp session.json so Thoughtbox.app opens orig_doc instead of the welcome page.
    orig_state_dir = orig_home / "Library" / "Application Support" / "Write_On"
    orig_state_dir.mkdir(parents=True, exist_ok=True)
    (orig_state_dir / "session.json").write_text(json.dumps({
        "version": 1,
        "clean": True,
        "windows": [{"kind": "file", "id": "sbs-1", "path": str(orig_doc)}],
    }))
    if not orig_only:
        rs_home.mkdir(parents=True, exist_ok=True)
        rs_doc.write_text(fixture_text)
        shutil.copy2(rs_bin, rs_exec)
        rs_exec.chmod(0o755)

    orig_proc = None
    rs_proc = None
    rec_proc = None

    def wf_sig(signum, _frame):
        cleanup_isolated_run([orig_proc, rs_proc], rec_proc, iso_app, bundle_id, tmp_dir)
        sys.exit(128 + signum)

    signal.signal(signal.SIGINT, wf_sig)
    signal.signal(signal.SIGTERM, wf_sig)

    try:
        orig_proc = subprocess.Popen(orig_cmd, env=orig_env, stdout=subprocess.DEVNULL, stderr=subprocess.DEVNULL)
        if not orig_only:
            rs_proc = subprocess.Popen(rs_cmd, env=rs_env, stdout=subprocess.DEVNULL, stderr=subprocess.DEVNULL)
        wait_for_window(orig_proc.pid)
        if rs_proc is not None:
            wait_for_window(rs_proc.pid)
        time.sleep(1.0)

        set_window_bounds_retry(orig_proc.pid, geom["orig"])
        if rs_proc is not None:
            set_window_bounds_retry(rs_proc.pid, geom["rs"])
        time.sleep(0.4)

        rec_proc = subprocess.Popen(rec_cmd, stdout=subprocess.DEVNULL, stderr=subprocess.DEVNULL)
        time.sleep(0.3)

        sides = [("orig", orig_proc, geom["orig"])] if orig_only else [
            ("orig", orig_proc, geom["orig"]),
            ("rs", rs_proc, geom["rs"]),
        ]
        for step in wf["steps"]:
            if step["action"] == "screenshot":
                lbl = step["label"]
                run_cmd(["peekaboo", "window", "focus", "--pid", str(orig_proc.pid)])
                time.sleep(0.08)
                run_cmd(["screencapture", "-x", "-R", orig_rect, str(wf_out / f"{lbl}-orig.png")])
                if rs_proc is not None:
                    run_cmd(["peekaboo", "window", "focus", "--pid", str(rs_proc.pid)])
                    time.sleep(0.08)
                    run_cmd(["screencapture", "-x", "-R", rs_rect, str(wf_out / f"{lbl}-rs.png")])
                    run_cmd(["screencapture", "-x", "-R", capture_region, str(wf_out / f"{lbl}-both.png")])
            elif step["action"] == "burst":
                lbl = step["label"]
                count = int(step["count"])
                interval_s = float(step["interval_ms"]) / 1000.0
                burst_log = []
                t0 = time.monotonic()
                for idx in range(count):
                    target_t = t0 + idx * interval_s
                    rem = target_t - time.monotonic()
                    if rem > 0:
                        time.sleep(rem)
                    elapsed_ms = int((time.monotonic() - t0) * 1000)
                    out_png = wf_out / f"{lbl}-{idx:02d}-{elapsed_ms:04d}ms-orig.png"
                    run_cmd(["screencapture", "-x", "-R", orig_rect, str(out_png)])
                    burst_log.append({"index": idx, "elapsed_ms": elapsed_ms, "file": out_png.name})
                (wf_out / f"{lbl}-burst.json").write_text(json.dumps(burst_log, indent=2) + "\n")
            elif step["action"] == "sleep_ms":
                run_cmd(["peekaboo", "sleep", str(step["ms"])])
            else:
                for _, proc, box in sides:
                    run_cmd(["peekaboo", "window", "focus", "--pid", str(proc.pid)])
                    time.sleep(0.08)
                    assert_target_frontmost_and_bounds(proc.pid, box)
                    for c in step_to_peekaboo(step, box):
                        if c and c[0] == "__TRIPLE_CLICK__":
                            native_triple_click(float(c[1]), float(c[2]))
                        else:
                            run_cmd(c)

        (wf_out / "manifest.json").write_text(json.dumps({
            "workflow": name,
            "phase": wf["phase"],
            "section": wf["section"],
            "description": wf["description"],
            "orig_only": orig_only,
            "orig_app": str(orig_app_src),
            "rs_bin": None if orig_only else str(rs_bin),
            "video": str(wf_out / video_name),
            "frames_dir": str(wf_out / "frames"),
            "isolated_tmp": str(tmp_dir),
        }, indent=2) + "\n")
    finally:
        cleanup_isolated_run([orig_proc, rs_proc], rec_proc, iso_app, bundle_id, tmp_dir)
        wf_after_snap = snapshot_real_library()
        diffs = diff_snapshots(wf_before_snap, wf_after_snap)
        if diffs:
            print(f"SNAPSHOT GUARD FAIL during workflow '{name}':", file=sys.stderr)
            for d in diffs:
                print(f"  {d}", file=sys.stderr)
            sys.exit(1)
        print(f"SNAPSHOT GUARD PASS ({name}): 0 differences in real Library")

if not dry_run:
    session_after_snap = snapshot_real_library()
    diffs = diff_snapshots(session_before_snap, session_after_snap)
    if diffs:
        print("SAFETY ABORT: real Library changed across side_by_side session:", file=sys.stderr)
        for d in diffs:
            print(f"  {d}", file=sys.stderr)
        sys.exit(1)
PY
