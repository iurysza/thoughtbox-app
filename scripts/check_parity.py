#!/usr/bin/env python3
"""Clip-based visual parity budget gate for Thought Box RS.

Compares captured native GPUI screens in `build/results/parity/` against
video-clip baselines in `visual/baselines/` using `target/debug/pixel_diff`.

Gate policy:
- Fixed measurement tolerance (`MEASUREMENT_TOLERANCE_PCT = 0.05` percentage points):
  clip baselines were extracted from demo videos showing different documents/fonts,
  so legitimate CSS-wrapping fixes can shift pixel diffs by 0.004–0.03 points without
  regression. Budgets in `scripts/parity_budgets.json` are NEVER raised; screens pass
  when `diff_pct <= budget_pct + MEASUREMENT_TOLERANCE_PCT`.
- Exact-twin advisory downgrade: whenever a clip screen declares `"exact_twin"` AND
  that twin is actively gated in `scripts/parity_exact_budgets.json`, the clip check is
  reported as `[advisory]` (printed, never fails the gate) because `check_parity_exact.py`
  is the authoritative like-for-like oracle. Clip screens without a gated exact twin
  remain strictly gating.
- `--ratchet`: on a green run, lowers every passing screen's budget downward to
  `min(current, round(achieved + 0.15, 2))`.
"""

from __future__ import annotations

import argparse
import json
import pathlib
import subprocess
import sys

ROOT = pathlib.Path(__file__).resolve().parent.parent
BUDGETS_PATH = ROOT / "scripts" / "parity_budgets.json"
EXACT_BUDGETS_PATH = ROOT / "scripts" / "parity_exact_budgets.json"
PARITY_DIR = ROOT / "build" / "results" / "parity"
BASELINES_DIR = ROOT / "visual" / "baselines"
PIXEL_DIFF = ROOT / "target" / "debug" / "pixel_diff"

# Fixed measurement tolerance (percentage points) applied to clip-based baselines
# without raising stored budgets.
MEASUREMENT_TOLERANCE_PCT = 0.05


def load_gated_exact_screens() -> set[str]:
    if not EXACT_BUDGETS_PATH.exists():
        return set()
    data = json.loads(EXACT_BUDGETS_PATH.read_text())
    return set(data.get("screens", {}).keys())


def main() -> int:
    parser = argparse.ArgumentParser(description="Verify clip-based visual parity budgets")
    parser.add_argument(
        "--capture",
        action="store_true",
        help="Run scripts/visual_parity.sh first to capture fresh PNGs (gating screens only unless --all)",
    )
    parser.add_argument(
        "--all",
        action="store_true",
        help="With --capture, capture all 29 screens including advisory and unbudgeted screens",
    )
    parser.add_argument(
        "--jobs",
        type=int,
        default=None,
        help="Parallel capture worker count (default: PARITY_JOBS or min(6, cpu_count))",
    )
    parser.add_argument("--json", action="store_true", help="Emit JSON report")
    parser.add_argument(
        "--ratchet",
        action="store_true",
        help="On a full pass, strictly lower each passing screen's budget to min(current, round(achieved + 0.15, 2))",
    )
    args = parser.parse_args()

    if args.capture:
        cap_cmd = [
            "bash",
            str(ROOT / "scripts" / "visual_parity.sh"),
            "--all" if args.all else "--gating-only",
            "--no-diff",
        ]
        if args.jobs is not None:
            cap_cmd.extend(["--jobs", str(args.jobs)])
        res = subprocess.run(cap_cmd, cwd=ROOT)
        if res.returncode != 0:
            return res.returncode

    if not PIXEL_DIFF.exists():
        print(f"missing pixel_diff binary at {PIXEL_DIFF}; run ./pilot build first", file=sys.stderr)
        return 2

    budgets = json.loads(BUDGETS_PATH.read_text())
    tol = str(budgets.get("tolerance", 16))
    screens = budgets.get("screens", {})
    gated_exact = load_gated_exact_screens()

    results = []
    failures = []

    for name, cfg in sorted(screens.items()):
        baseline = BASELINES_DIR / name
        actual = PARITY_DIR / name
        max_pct = float(cfg["max_unmasked_pct"])
        exact_twin = cfg.get("exact_twin")
        advisory = bool(exact_twin and exact_twin in gated_exact)

        # When capturing gating-only screens, skip advisory screens rather than diffing stale PNGs.
        if args.capture and not args.all and advisory:
            continue

        if not baseline.exists():
            err = {"screen": name, "error": f"missing baseline {baseline}", "advisory": advisory}
            if not advisory:
                failures.append(err)
            continue
        if not actual.exists():
            err = {"screen": name, "error": f"missing capture {actual} (run with --capture)", "advisory": advisory}
            if not advisory:
                failures.append(err)
            continue

        cmd = [str(PIXEL_DIFF), str(baseline), str(actual), "--tolerance", tol, "--json"]
        mask = cfg.get("mask")
        if mask:
            cmd.extend(["--mask", str(mask)])
        proc = subprocess.run(
            cmd,
            capture_output=True,
            text=True,
        )
        if proc.returncode != 0:
            err = {"screen": name, "error": proc.stderr.strip() or f"exit {proc.returncode}", "advisory": advisory}
            if not advisory:
                failures.append(err)
            continue

        data = json.loads(proc.stdout)
        metrics = data.get("unmasked") or data.get("full_frame") or {}
        pct = float(metrics.get("diff_pct", 100.0))
        passed = pct <= (max_pct + MEASUREMENT_TOLERANCE_PCT)
        entry = {
            "screen": name,
            "unmasked_pct": pct,
            "budget_pct": max_pct,
            "tolerance_pct": MEASUREMENT_TOLERANCE_PCT,
            "ok": passed,
            "advisory": advisory,
            "exact_twin": exact_twin if advisory else None,
        }
        results.append(entry)
        if not passed and not advisory:
            failures.append(entry)

    if args.json:
        print(
            json.dumps(
                {
                    "ok": len(failures) == 0,
                    "measurement_tolerance_pct": MEASUREMENT_TOLERANCE_PCT,
                    "results": results,
                    "failures": failures,
                },
                indent=2,
            )
        )
    else:
        for r in results:
            if r["advisory"]:
                mark = "ADV " if r["ok"] else "WARN"
                twin_note = f" [advisory; exact twin: {r['exact_twin']}]"
            else:
                mark = "OK  " if r["ok"] else "FAIL"
                twin_note = ""
            print(
                f"{mark} {r['screen']:34s} {r['unmasked_pct']:5.2f}% "
                f"(budget <= {r['budget_pct']:5.2f}% +{MEASUREMENT_TOLERANCE_PCT:.2f}){twin_note}"
            )
        for f in failures:
            if "error" in f:
                print(f"FAIL {f['screen']:34s} {f['error']}", file=sys.stderr)

    if args.ratchet and not failures:
        changed = 0
        for r in results:
            if not r["ok"]:
                continue
            name = r["screen"]
            old_b = float(screens[name]["max_unmasked_pct"])
            new_b = round(min(old_b, r["unmasked_pct"] + 0.15), 2)
            if new_b < old_b:
                screens[name]["max_unmasked_pct"] = new_b
                changed += 1
        if changed:
            BUDGETS_PATH.write_text(json.dumps(budgets, indent=2) + "\n")
            if not args.json:
                print(f"Ratcheted {changed} parity budget(s) downward in {BUDGETS_PATH.relative_to(ROOT)}")

    return 0 if not failures else 1


if __name__ == "__main__":
    raise SystemExit(main())
