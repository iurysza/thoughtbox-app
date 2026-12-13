#!/usr/bin/env bash
# side_by_side.sh — Isolated live side-by-side comparison harness (Original Thoughtbox vs Thought Box RS).
#
# Pure native macOS AX-free implementation (zero Accessibility API / zero Peekaboo):
#   - Window bounds:  CGWindowListCopyWindowInfo (via scripts/win_ctl.swift)
#   - Focus by PID:   NSRunningApplication(processIdentifier:).activate
#   - Input events:   CoreGraphics CGEvent (click, double/triple, right, shift, drag, scroll, hotkey, press, type)
#   - Screenshots:    screencapture -x -R <x,y,w,h>
#   - Video:          screencapture -x -v -V <sec> -R <x,y,w,h>
#   - Frontmost PID:  lsappinfo front / info -only pid
#
# Hard safety invariants (PLAN.md / COORDINATION.md):
#   1. Full OS-level home, prefs & binary isolation:
#      - Original Thoughtbox.app runs from an ephemeral copy with a throwaway CFBundleIdentifier,
#        BOTH CFFIXED_USER_HOME and HOME set to the temp dir, SHELL=/usr/bin/false, temp --socket,
#        temp .md file, temp session.json, and all AI API env vars unset.
#      - Thought Box RS binary is copied into the workflow's temp dir first and launched with
#        BOTH HOME and CFFIXED_USER_HOME set to its own temp dir, THOUGHTBOX_KEYCHAIN=off,
#        SHELL=/usr/bin/false, temp --socket, --size 720x820, temp .md file, and AI env vars unset.
#      - No workflow may trigger AI (`??`, `ctrl,shift,g`).
#   2. Screen-lock guard: refuses to launch if CGSSessionScreenIsLocked == 1 (loginwindow).
#   3. Real Library snapshot guard:
#      - Snapshots (path, size, mtime_ns, sha256) of ~/Library/Application Support/Write_On,
#        ~/Library/Application Support/Thoughtbox RS, and real prefs plists before launch,
#        after each workflow, and at exit. On any diff: kills spawned apps, prints exact diff, exits non-zero.
#   4. Target PID + real window bounds guard:
#      - Before EVERY CGEvent step, asserts frontmost PID == target PID (via lsappinfo)
#        and real CGWindowList bounds still match the observed window. Aborts workflow on mismatch.
#   5. Strict cleanup on EXIT / INT / TERM / ERR:
#      - Stops recorder, terminates ONLY spawned PIDs, unregisters temp .app via lsregister -u,
#        deletes ONLY this run's throwaway defaults domain (`defaults delete <id>`) and plist,
#        and removes temp directories.
#
# Usage:
#   ./scripts/side_by_side.sh --dry-run [--phase open-questions|parity|all] [--orig-only]
#   ./scripts/side_by_side.sh --preflight
#   ./scripts/side_by_side.sh --allow-live --phase parity --rs-bin build/results/side-by-side/thoughtbox-slice1-bin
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

if [ "$MODE" = "live" ] && [ "$ORIG_ONLY" = 0 ]; then
  [ -x "$RS_BIN" ] || { echo "error: Thought Box binary not executable at $RS_BIN (run ./pilot build)" >&2; exit 2; }
fi

exec python3 -u - "$ROOT" "$WORKFLOWS_FILE" "$OUT_ROOT" "$ORIG_APP_SRC" "$RS_BIN" "$WORKFLOW" "$PHASE" "$ORIG_ONLY" "$MODE" <<'PY'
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
    REAL_HOME / "Library" / "Application Support" / "Thought Box",
]
REAL_PREFS_PLISTS = [
    REAL_HOME / "Library" / "Preferences" / "dev.iurysouza.writeon.plist",
    REAL_HOME / "Library" / "Preferences" / "dev.iurysouza.thoughtbox-rs.plist",
    REAL_HOME / "Library" / "Preferences" / "com.thesimhons.writeon.plist",
    REAL_HOME / "Library" / "Preferences" / "thoughtbox.plist",
]
LSREGISTER = "/System/Library/Frameworks/CoreServices.framework/Frameworks/LaunchServices.framework/Support/lsregister"
WIN_CTL_SRC = root / "scripts" / "win_ctl.swift"
WIN_CTL_BIN = out_root / "win_ctl"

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
    return {"size": st.st_size, "mtime_ns": st.st_mtime_ns, "sha256": digest}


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
    for k in sorted(set(before) | set(after)):
        b, a = before.get(k), after.get(k)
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


def ensure_win_ctl() -> pathlib.Path:
    if dry_run:
        return WIN_CTL_BIN
    out_root.mkdir(parents=True, exist_ok=True)
    if not WIN_CTL_BIN.exists() or WIN_CTL_BIN.stat().st_mtime < WIN_CTL_SRC.stat().st_mtime:
        subprocess.run(["swiftc", "-O", str(WIN_CTL_SRC), "-o", str(WIN_CTL_BIN)], check=True, timeout=30)
    return WIN_CTL_BIN


def run_cmd(cmd: list[str], *, env: dict | None = None, check: bool = True, timeout: float = 15.0) -> None:
    if dry_run:
        prefix = ""
        if env:
            tags = [f"{k}={env[k]}" for k in ("HOME", "CFFIXED_USER_HOME", "THOUGHTBOX_KEYCHAIN", "SHELL") if k in env]
            if tags:
                prefix = " ".join(tags) + " "
        print(f"[dry-run] {prefix}{' '.join(cmd)}")
        return
    subprocess.run(cmd, env=env, check=check, timeout=timeout)


def assert_screen_unlocked() -> None:
    if dry_run:
        print("[dry-run] win_ctl screen-unlocked")
        return
    ctl = ensure_win_ctl()
    proc = subprocess.run([str(ctl), "screen-unlocked"], capture_output=True, text=True, timeout=5)
    if proc.returncode != 0:
        raise SystemExit(proc.stderr.strip() or "error: macOS screen is locked")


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

    subprocess.run(["ditto", str(orig_app_src), str(iso_app)], check=True, timeout=30)
    orig_home.mkdir(parents=True, exist_ok=True)
    with plist_path.open("rb") as f:
        plist = plistlib.load(f)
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
        subprocess.run([LSREGISTER, "-u", str(iso_app)], stdout=subprocess.DEVNULL, stderr=subprocess.DEVNULL, timeout=10)
    if bundle_id:
        subprocess.run(["defaults", "delete", bundle_id], stdout=subprocess.DEVNULL, stderr=subprocess.DEVNULL, timeout=10)
        throwaway_plist = REAL_HOME / "Library" / "Preferences" / f"{bundle_id}.plist"
        if throwaway_plist.exists():
            try:
                throwaway_plist.unlink()
            except OSError:
                pass
    if tmp_dir is not None and tmp_dir.exists():
        shutil.rmtree(tmp_dir, ignore_errors=True)


def get_frontmost_pid() -> int:
    front = subprocess.check_output(["lsappinfo", "front"], text=True, timeout=5).strip()
    out = subprocess.check_output(["lsappinfo", "info", "-only", "pid", front], text=True, timeout=5)
    m = re.search(r'"pid"\s*=\s*(\d+)', out)
    if not m:
        raise RuntimeError(f"unable to parse frontmost PID from lsappinfo output: {out!r}")
    return int(m.group(1))


def read_main_window_bounds(pid: int) -> dict | None:
    ctl = ensure_win_ctl()
    proc = subprocess.run([str(ctl), "list", str(pid)], capture_output=True, text=True, timeout=5)
    if proc.returncode != 0:
        return None
    try:
        windows = json.loads(proc.stdout)
    except json.JSONDecodeError:
        return None
    candidates = [w for w in windows if w.get("width", 0) >= 300 and w.get("height", 0) >= 300]
    if not candidates:
        return None
    best = max(candidates, key=lambda w: w["width"] * w["height"])
    return {
        "x": int(round(best["x"])),
        "y": int(round(best["y"])),
        "width": int(round(best["width"])),
        "height": int(round(best["height"])),
    }


def read_aux_window_bounds(pid: int, main_box: dict) -> dict | None:
    """Return the auxiliary renderable window (>=300x300) for PID, e.g. Settings."""
    ctl = ensure_win_ctl()
    proc = subprocess.run([str(ctl), "list", str(pid)], capture_output=True, text=True, timeout=5)
    if proc.returncode != 0:
        return None
    try:
        windows = json.loads(proc.stdout)
    except json.JSONDecodeError:
        return None
    main_area = main_box["width"] * main_box["height"]
    candidates = [
        w for w in windows
        if w.get("width", 0) >= 300
        and w.get("height", 0) >= 300
        and abs(w["width"] * w["height"] - main_area) > 5000
    ]
    if not candidates:
        return None
    best = max(candidates, key=lambda w: w["width"] * w["height"])
    return {
        "x": int(round(best["x"])),
        "y": int(round(best["y"])),
        "width": int(round(best["width"])),
        "height": int(round(best["height"])),
    }


def wait_for_window(pid: int, timeout: float = 12.0) -> dict:
    deadline = time.monotonic() + timeout
    while time.monotonic() < deadline:
        box = read_main_window_bounds(pid)
        if box is not None:
            return box
        time.sleep(0.2)
    raise RuntimeError(f"timed out waiting {timeout}s for renderable window (>=300x300) on PID {pid}")


def focus_pid(pid: int) -> None:
    ctl = ensure_win_ctl()
    if dry_run:
        print(f"[dry-run] focus_pid({pid})")
        return
    subprocess.run([str(ctl), "focus", str(pid)], capture_output=True, text=True, timeout=5)
    for attempt in range(5):
        if get_frontmost_pid() == pid:
            return
        if attempt == 1:
            subprocess.run(
                [
                    "osascript", "-e",
                    f'tell application "System Events" to set frontmost of (first process whose unix id is {pid}) to true',
                ],
                capture_output=True,
                text=True,
                timeout=5,
            )
        time.sleep(0.15)


def assert_target_frontmost_and_bounds(target_pid: int, expected_box: dict, tol: int = 16) -> dict:
    front_pid = get_frontmost_pid()
    if front_pid != target_pid:
        raise RuntimeError(
            f"SAFETY ABORT: frontmost PID is {front_pid}, expected target PID {target_pid}; "
            "refusing to send CGEvent input to the wrong app"
        )
    cur = read_main_window_bounds(target_pid)
    if cur is None:
        raise RuntimeError(f"SAFETY ABORT: no renderable windows found for PID {target_pid}")
    if (
        abs(cur["x"] - expected_box["x"]) > tol
        or abs(cur["y"] - expected_box["y"]) > tol
        or abs(cur["width"] - expected_box["width"]) > tol
        or abs(cur["height"] - expected_box["height"]) > tol
    ):
        raise RuntimeError(
            f"SAFETY ABORT: window bounds drifted for PID {target_pid}: "
            f"expected {expected_box} (±{tol}px), observed {cur}"
        )
    return cur


def inspect_lsof_real_library(pid: int) -> tuple[list[str], list[str]]:
    proc = subprocess.run(["lsof", "-n", "-P", "-F", "n", "-p", str(pid)], capture_output=True, text=True, timeout=10)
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

    def handle_sig(signum, _frame):
        cleanup_isolated_run([orig_proc], None, iso_app, bundle_id, tmp_dir)
        sys.exit(128 + signum)

    signal.signal(signal.SIGINT, handle_sig)
    signal.signal(signal.SIGTERM, handle_sig)

    try:
        orig_exec, orig_home, iso_app, bundle_id = prepare_isolated_orig(tmp_dir, run_id)
        sock = orig_home / "control.sock"
        orig_env = build_isolated_env(orig_home, sock, is_rs=False)
        orig_cmd = [str(orig_exec), "-ApplePersistenceIgnoreState", "YES", "--socket", str(sock), str(orig_doc)]
        print(f"PREFLIGHT: launching isolated original ({bundle_id}) for 5 s with ZERO input...")
        orig_proc = subprocess.Popen(orig_cmd, env=orig_env, stdout=subprocess.DEVNULL, stderr=subprocess.DEVNULL)
        time.sleep(4.0)
        if orig_proc.poll() is not None:
            print(f"FAIL preflight: isolated original exited early with code {orig_proc.returncode}", file=sys.stderr)
            return 1
        lsof_real_lib, lsof_forbidden = inspect_lsof_real_library(orig_proc.pid)
        time.sleep(1.0)
    finally:
        cleanup_isolated_run([orig_proc], None, iso_app, bundle_id, tmp_dir)

    time.sleep(0.5)
    after_snap = snapshot_real_library()
    snap_diffs = diff_snapshots(before_snap, after_snap)
    throwaway_plist = REAL_HOME / "Library" / "Preferences" / f"{bundle_id}.plist"
    throwaway_cleaned = not throwaway_plist.exists()

    print("\n--- PREFLIGHT FORBIDDEN REAL WRITEON/THOUGHTBOX LSOF HITS ---")
    print("  (none — PASS)" if not lsof_forbidden else "\n".join(f"  FORBIDDEN: {p}" for p in lsof_forbidden))
    print("\n--- PREFLIGHT REAL LIBRARY SNAPSHOT DIFF (before vs after) ---")
    print("  (0 differences — PASS)" if not snap_diffs else "\n".join(f"  DIFF: {d}" for d in snap_diffs))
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
assert_screen_unlocked()


def map_coords(rx: int, ry: int, win_box: dict, coord_space: str = "prose", aux_box: dict | None = None) -> tuple[int, int]:
    """Map coordinates into real observed window bounds.
    - 'prose' (default): reference 720x820 prose-column coords centered in win_box.
    - 'window': offset from win_box edges (negative rx/ry measure from right/bottom edge).
    - 'aux_window': offset inside auxiliary window (e.g., standalone Settings window).
    """
    if coord_space == "window":
        gx = win_box["x"] + (win_box["width"] + rx if rx < 0 else rx)
        gy = win_box["y"] + (win_box["height"] + ry if ry < 0 else ry)
        return int(gx), int(gy)
    if coord_space == "aux_window":
        target = aux_box or win_box
        gx = target["x"] + (target["width"] + rx if rx < 0 else rx)
        gy = target["y"] + (target["height"] + ry if ry < 0 else ry)
        return int(gx), int(gy)
    col_left = max(40, (win_box["width"] - 640) // 2)
    gx = win_box["x"] + col_left + (rx - 40)
    gy = win_box["y"] + round(0.18 * win_box["height"]) + (ry - round(0.18 * 820))
    return int(gx), int(gy)


def step_to_winctl(ctl: pathlib.Path, step: dict, win_box: dict, aux_box: dict | None = None) -> list[list[str]]:
    act = step["action"]
    space = step.get("coord_space", "prose")
    if act == "move":
        gx, gy = map_coords(step["rx"], step["ry"], win_box, space, aux_box)
        return [[str(ctl), "move", str(gx), str(gy)]]
    if act == "right_click":
        gx, gy = map_coords(step["rx"], step["ry"], win_box, space, aux_box)
        return [[str(ctl), "click", str(gx), str(gy), "1", "right"]]
    if act == "click":
        gx, gy = map_coords(step["rx"], step["ry"], win_box, space, aux_box)
        count = int(step.get("count", 1))
        cmd = [str(ctl), "click", str(gx), str(gy), str(count), "left"]
        if step.get("modifiers") == "shift":
            cmd.append("shift")
        return [cmd]
    if act == "drag":
        fx, fy = map_coords(step["from_rx"], step["from_ry"], win_box, space, aux_box)
        tx, ty = map_coords(step["to_rx"], step["to_ry"], win_box, space, aux_box)
        return [[
            str(ctl), "drag",
            str(fx), str(fy), str(tx), str(ty),
            str(step.get("duration_ms", 500)),
            str(step.get("steps", 16)),
        ]]
    if act == "scroll":
        gx, gy = map_coords(step["rx"], step["ry"], win_box, space, aux_box)
        return [[
            str(ctl), "scroll",
            str(gx), str(gy),
            step["direction"],
            str(step["amount"]),
        ]]
    if act == "hotkey":
        return [[str(ctl), "hotkey", step["keys"]]]
    if act == "press":
        return [[str(ctl), "press", step["key"]]]
    if act == "type":
        return [[str(ctl), "type", step["text"]]]
    raise ValueError(f"unsupported workflow action: {act}")


def rect_str(box: dict) -> str:
    return f"{box['x']},{box['y']},{box['width']},{box['height']}"


def union_rect_str(a: dict, b: dict | None) -> str:
    if b is None:
        return rect_str(a)
    x1 = min(a["x"], b["x"])
    y1 = min(a["y"], b["y"])
    x2 = max(a["x"] + a["width"], b["x"] + b["width"])
    y2 = max(a["y"] + a["height"], b["y"] + b["height"])
    return f"{x1},{y1},{x2 - x1},{y2 - y1}"


ctl_bin = ensure_win_ctl()
session_before_snap = {} if dry_run else snapshot_real_library()
workflow_results: list[dict] = []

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
    video_name = "orig.mov" if orig_only else "side-by-side.mov"

    print(f"=== Workflow: {name} [{wf['phase']} · {wf['section']}] — {wf['description']} ===")
    orig_exec, orig_home, iso_app, bundle_id = prepare_isolated_orig(tmp_dir, run_id)

    orig_sock = orig_home / "control.sock"
    rs_sock = rs_home / "control.sock"
    orig_env = build_isolated_env(orig_home, orig_sock, is_rs=False)
    rs_env = build_isolated_env(rs_home, rs_sock, is_rs=True)
    rs_exec = tmp_dir / "thoughtbox-isolated"

    orig_cmd = [str(orig_exec), "-ApplePersistenceIgnoreState", "YES", "--socket", str(orig_sock), str(orig_doc)]
    rs_cmd = [
        str(rs_exec),
        "--size", f"{geom['rs']['width']}x{geom['rs']['height']}",
        "--socket", str(rs_sock),
        str(rs_doc),
    ]

    if dry_run:
        print("[dry-run] snapshot real Library guard (Write_On, Thoughtbox RS, real prefs plists)")
        print(f"[dry-run] unset AI env vars: {', '.join(UNSET_AI_ENV)}")
        print(f"[dry-run] write fixture '{wf['fixture']}' -> {orig_doc}" + ("" if orig_only else f" and {rs_doc}"))
        run_cmd(orig_cmd, env=orig_env)
        if not orig_only:
            print(f"[dry-run] cp {rs_bin} {rs_exec}")
            run_cmd(rs_cmd, env=rs_env)
        print("[dry-run] read real bounds via win_ctl list <pid> (zero AX)")
        print(f"[dry-run] start video recorder (bg): screencapture -x -v -V {wf['duration_sec']} -R <union_rect> {wf_out / video_name}")
        sides = [("orig", "<ORIG_PID>", geom["orig"])] if orig_only else [
            ("orig", "<ORIG_PID>", geom["orig"]),
            ("rs", "<RS_PID>", geom["rs"]),
        ]
        for step in wf["steps"]:
            if step["action"] == "screenshot":
                lbl = step["label"]
                run_cmd(["screencapture", "-x", "-R", "<orig_rect>", str(wf_out / f"{lbl}-orig.png")])
                if not orig_only:
                    run_cmd(["screencapture", "-x", "-R", "<rs_rect>", str(wf_out / f"{lbl}-rs.png")])
            elif step["action"] == "burst":
                print(f"[dry-run] capture burst '{step['label']}' ({step['count']} frames @ {step['interval_ms']}ms)")
            elif step["action"] == "sleep_ms":
                print(f"[dry-run] sleep {step['ms']}ms")
            else:
                for _, pid_tok, box in sides:
                    print(f"[dry-run] win_ctl focus {pid_tok} && assert frontmost PID == {pid_tok} (lsappinfo) && real bounds match")
                    for c in step_to_winctl(ctl_bin, step, box):
                        run_cmd(c)
        print(f"[dry-run] cleanup: stop recorder, terminate PIDs, lsregister -u {iso_app}, defaults delete {bundle_id}, rm -rf {tmp_dir}")
        print("[dry-run] compare real Library snapshot guard (fail non-zero on any diff)")
        continue

    wf_before_snap = snapshot_real_library()
    wf_out.mkdir(parents=True, exist_ok=True)
    orig_doc.write_text(fixture_text)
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
    wf_error: str | None = None
    orig_box: dict | None = None
    rs_box: dict | None = None

    def wf_sig(signum, _frame):
        cleanup_isolated_run([orig_proc, rs_proc], rec_proc, iso_app, bundle_id, tmp_dir)
        sys.exit(128 + signum)

    signal.signal(signal.SIGINT, wf_sig)
    signal.signal(signal.SIGTERM, wf_sig)

    try:
        # Pass 1: Isolated Original Thoughtbox.app (sequentially, zero window overlap/focus fights).
        orig_proc = subprocess.Popen(orig_cmd, env=orig_env, stdout=subprocess.DEVNULL, stderr=subprocess.DEVNULL)
        orig_box = wait_for_window(orig_proc.pid)
        time.sleep(1.0)
        orig_box = read_main_window_bounds(orig_proc.pid) or orig_box
        print(f"  [orig] real bounds={orig_box}")
        orig_rect = rect_str(orig_box)

        focus_pid(orig_proc.pid)
        time.sleep(0.15)
        pass_dur = max(6, min(11, int(wf["duration_sec"]) // 2))
        orig_mov = wf_out / "orig.mov"
        if orig_mov.exists():
            orig_mov.unlink()
        rec_proc = subprocess.Popen(
            ["screencapture", "-x", "-v", "-V", str(pass_dur), "-R", orig_rect, str(orig_mov)],
            stdout=subprocess.DEVNULL,
            stderr=subprocess.DEVNULL,
        )
        time.sleep(0.3)

        for step in wf["steps"]:
            if step["action"] == "screenshot":
                lbl = step["label"]
                focus_pid(orig_proc.pid)
                time.sleep(0.1)
                run_cmd(["screencapture", "-x", "-R", orig_rect, str(wf_out / f"{lbl}-orig.png")])
            elif step["action"] == "burst":
                lbl = step["label"]
                count = int(step["count"])
                interval_s = float(step["interval_ms"]) / 1000.0
                burst_log = []
                t0 = time.monotonic()
                for idx in range(count):
                    rem = (t0 + idx * interval_s) - time.monotonic()
                    if rem > 0:
                        time.sleep(rem)
                    elapsed_ms = int((time.monotonic() - t0) * 1000)
                    out_png = wf_out / f"{lbl}-{idx:02d}-{elapsed_ms:04d}ms-orig.png"
                    run_cmd(["screencapture", "-x", "-R", orig_rect, str(out_png)])
                    burst_log.append({"index": idx, "elapsed_ms": elapsed_ms, "file": out_png.name})
                (wf_out / f"{lbl}-burst.json").write_text(json.dumps(burst_log, indent=2) + "\n")
            elif step["action"] == "sleep_ms":
                time.sleep(float(step["ms"]) / 1000.0)
            else:
                focus_pid(orig_proc.pid)
                time.sleep(0.08)
                assert_target_frontmost_and_bounds(orig_proc.pid, orig_box)
                aux_box = None
                if step.get("coord_space") == "aux_window":
                    aux_box = read_aux_window_bounds(orig_proc.pid, orig_box)
                    if aux_box is None:
                        print("  [orig] warning: aux_window not found for step, skipping click")
                        continue
                for c in step_to_winctl(ctl_bin, step, orig_box, aux_box):
                    run_cmd(c)

        # Let screencapture -V finish naturally so the .mov header flushes cleanly.
        if rec_proc is not None and rec_proc.poll() is None:
            try:
                rec_proc.wait(timeout=pass_dur + 4)
            except subprocess.TimeoutExpired:
                rec_proc.terminate()
                rec_proc.wait(timeout=2)
        rec_proc = None
        if orig_proc is not None and orig_proc.poll() is None:
            orig_proc.terminate()
            try:
                orig_proc.wait(timeout=3)
            except subprocess.TimeoutExpired:
                orig_proc.kill()
                orig_proc.wait(timeout=2)
        orig_proc = None

        # Pass 2: Isolated Thought Box RS at identical window dimensions (width x height).
        if not orig_only:
            rs_cmd_matched = [
                str(rs_exec),
                "--size", f"{orig_box['width']}x{orig_box['height']}",
                "--socket", str(rs_sock),
                str(rs_doc),
            ]
            rs_proc = subprocess.Popen(rs_cmd_matched, env=rs_env, stdout=subprocess.DEVNULL, stderr=subprocess.DEVNULL)
            rs_box = wait_for_window(rs_proc.pid)
            time.sleep(1.0)
            rs_box = read_main_window_bounds(rs_proc.pid) or rs_box
            print(f"  [rs]   real bounds={rs_box}")
            rs_rect = rect_str(rs_box)

            focus_pid(rs_proc.pid)
            time.sleep(0.15)
            rs_mov = wf_out / "rs.mov"
            if rs_mov.exists():
                rs_mov.unlink()
            rec_proc = subprocess.Popen(
                ["screencapture", "-x", "-v", "-V", str(pass_dur), "-R", rs_rect, str(rs_mov)],
                stdout=subprocess.DEVNULL,
                stderr=subprocess.DEVNULL,
            )
            time.sleep(0.3)

            for step in wf["steps"]:
                if step["action"] == "screenshot":
                    lbl = step["label"]
                    focus_pid(rs_proc.pid)
                    time.sleep(0.1)
                    run_cmd(["screencapture", "-x", "-R", rs_rect, str(wf_out / f"{lbl}-rs.png")])
                elif step["action"] == "burst":
                    continue
                elif step["action"] == "sleep_ms":
                    time.sleep(float(step["ms"]) / 1000.0)
                else:
                    focus_pid(rs_proc.pid)
                    time.sleep(0.08)
                    assert_target_frontmost_and_bounds(rs_proc.pid, rs_box)
                    aux_box = None
                    if step.get("coord_space") == "aux_window":
                        aux_box = read_aux_window_bounds(rs_proc.pid, rs_box)
                        if aux_box is None:
                            print("  [rs]   warning: aux_window not found for step, skipping click")
                            continue
                    for c in step_to_winctl(ctl_bin, step, rs_box, aux_box):
                        run_cmd(c)

            if rec_proc is not None and rec_proc.poll() is None:
                try:
                    rec_proc.wait(timeout=pass_dur + 4)
                except subprocess.TimeoutExpired:
                    rec_proc.terminate()
                    rec_proc.wait(timeout=2)
            rec_proc = None

        screenshots = [
            {
                "step_index": idx,
                "label": step["label"],
                "orig": f"{step['label']}-orig.png",
                "rs": None if orig_only else f"{step['label']}-rs.png",
            }
            for idx, step in enumerate(wf["steps"])
            if step.get("action") == "screenshot"
        ]
        (wf_out / "manifest.json").write_text(json.dumps({
            "workflow": name,
            "captured_at": time.strftime("%Y-%m-%dT%H:%M:%SZ", time.gmtime()),
            "phase": wf["phase"],
            "section": wf["section"],
            "description": wf["description"],
            "orig_only": orig_only,
            "orig_app": str(orig_app_src),
            "rs_bin": None if orig_only else str(rs_bin),
            "orig_bounds": orig_box,
            "rs_bounds": rs_box,
            "orig_video": str(wf_out / "orig.mov"),
            "rs_video": None if orig_only else str(wf_out / "rs.mov"),
            "screenshots": screenshots,
            "isolated_tmp": str(tmp_dir),
        }, indent=2) + "\n")
    except Exception as exc:
        wf_error = str(exc)
        print(f"WORKFLOW SKIPPED ({name}): {wf_error}", file=sys.stderr)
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

    workflow_results.append({
        "workflow": name,
        "ok": wf_error is None,
        "error": wf_error,
        "orig_bounds": orig_box,
        "rs_bounds": rs_box,
    })

if not dry_run:
    out_root.mkdir(parents=True, exist_ok=True)
    (out_root / "run-summary.json").write_text(json.dumps(workflow_results, indent=2) + "\n")
    session_after_snap = snapshot_real_library()
    diffs = diff_snapshots(session_before_snap, session_after_snap)
    if diffs:
        print("SAFETY ABORT: real Library changed across side_by_side session:", file=sys.stderr)
        for d in diffs:
            print(f"  {d}", file=sys.stderr)
        sys.exit(1)
    failed = [r for r in workflow_results if not r["ok"]]
    if failed:
        print(f"COMPLETED WITH {len(failed)}/{len(workflow_results)} SKIPPED WORKFLOWS", file=sys.stderr)
        sys.exit(1)
PY
