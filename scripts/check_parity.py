#!/usr/bin/env python3
"""Visual parity budget gate for Thought Box RS.

Compares captured native GPUI screens in `build/results/parity/` against
`visual/baselines/` using `target/debug/pixel_diff` and fails if any tracked
screen regresses past its unmasked diff budget in `scripts/parity_budgets.json`.
"""

from __future__ import annotations

import argparse
import json
import pathlib
import subprocess
import sys

ROOT = pathlib.Path(__file__).resolve().parent.parent
BUDGETS_PATH = ROOT / "scripts" / "parity_budgets.json"
PARITY_DIR = ROOT / "build" / "results" / "parity"
BASELINES_DIR = ROOT / "visual" / "baselines"
PIXEL_DIFF = ROOT / "target" / "debug" / "pixel_diff"


def main() -> int:
    parser = argparse.ArgumentParser(description="Verify visual parity budgets")
    parser.add_argument(
        "--capture",
        action="store_true",
        help="Run scripts/visual_parity.sh first to capture fresh PNGs",
    )
    parser.add_argument("--json", action="store_true", help="Emit JSON report")
    args = parser.parse_args()

    if args.capture:
        res = subprocess.run(["bash", str(ROOT / "scripts" / "visual_parity.sh")], cwd=ROOT)
        if res.returncode != 0:
            return res.returncode

    if not PIXEL_DIFF.exists():
        print(f"missing pixel_diff binary at {PIXEL_DIFF}; run ./pilot build first", file=sys.stderr)
        return 2

    budgets = json.loads(BUDGETS_PATH.read_text())
    tol = str(budgets.get("tolerance", 16))
    screens = budgets.get("screens", {})

    results = []
    failures = []

    for name, cfg in sorted(screens.items()):
        baseline = BASELINES_DIR / name
        actual = PARITY_DIR / name
        max_pct = float(cfg["max_unmasked_pct"])
        if not baseline.exists():
            failures.append({"screen": name, "error": f"missing baseline {baseline}"})
            continue
        if not actual.exists():
            failures.append({"screen": name, "error": f"missing capture {actual} (run with --capture)"})
            continue

        proc = subprocess.run(
            [str(PIXEL_DIFF), str(baseline), str(actual), "--tol", tol, "--json"],
            capture_output=True,
            text=True,
        )
        if proc.returncode != 0:
            failures.append({"screen": name, "error": proc.stderr.strip() or f"exit {proc.returncode}"})
            continue

        data = json.loads(proc.stdout)
        metrics = data.get("unmasked") or data.get("full_frame") or {}
        pct = float(metrics.get("diff_pct", 100.0))
        passed = pct <= max_pct
        entry = {"screen": name, "unmasked_pct": pct, "budget_pct": max_pct, "ok": passed}
        results.append(entry)
        if not passed:
            failures.append(entry)

    if args.json:
        print(json.dumps({"ok": len(failures) == 0, "results": results, "failures": failures}, indent=2))
    else:
        for r in results:
            mark = "OK  " if r["ok"] else "FAIL"
            print(f"{mark} {r['screen']:34s} {r['unmasked_pct']:5.2f}% (budget <= {r['budget_pct']:5.2f}%)")
        for f in failures:
            if "error" in f:
                print(f"FAIL {f['screen']:34s} {f['error']}", file=sys.stderr)

    return 0 if not failures else 1


if __name__ == "__main__":
    raise SystemExit(main())
