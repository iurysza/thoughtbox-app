#!/usr/bin/env python3
"""Like-for-like offscreen parity gate (visual/baselines-exact/ vs build/results/parity-exact/).

Unlike scripts/check_parity.py (which compares against video-clip frames with caption masks),
this gate diffs exact same-fixture, same-size (1920x1210), same-theme/font offscreen renders
from the isolated original Thoughtbox.app (`WKWebView.takeSnapshot`) against Thought Box RS
(`--smoke` offscreen Metal). Budgets in `scripts/parity_exact_budgets.json` may only shrink.
"""

from __future__ import annotations

import argparse
import json
import math
import pathlib
import subprocess
import sys

ROOT = pathlib.Path(__file__).resolve().parent.parent
BUDGETS_PATH = ROOT / "scripts" / "parity_exact_budgets.json"
BASELINES_DIR = ROOT / "visual" / "baselines-exact"
ACTUAL_DIR = ROOT / "build" / "results" / "parity-exact"
PIXEL_DIFF = ROOT / "target" / "debug" / "pixel_diff"


def main() -> int:
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument("--capture-rs", action="store_true", help="Capture fresh RS renders before comparing")
    parser.add_argument("--rs-bin", default=str(ROOT / "target" / "debug" / "thoughtbox"), help="Path to thoughtbox binary")
    parser.add_argument("--jobs", type=int, default=None, help="Parallel capture worker count (default: PARITY_JOBS or min(6, cpu_count))")
    parser.add_argument("--seed-budgets", action="store_true", help="Seed parity_exact_budgets.json from observed diffs (initial setup only)")
    parser.add_argument("--seed-missing", action="store_true", help="Add newly captured screens to parity_exact_budgets.json without modifying existing budgets")
    parser.add_argument("--ratchet", action="store_true", help="On a full pass, strictly lower budgets to min(current, round(achieved + 0.15, 2))")
    parser.add_argument("--json", action="store_true", help="Emit JSON report")
    args = parser.parse_args()

    if args.capture_rs:
        cap_cmd = [
            "bash",
            str(ROOT / "scripts" / "capture_like_for_like.sh"),
            "--capture-rs",
            "--rs-bin",
            args.rs_bin,
        ]
        if args.jobs is not None:
            cap_cmd.extend(["--jobs", str(args.jobs)])
        res = subprocess.run(cap_cmd, cwd=ROOT)
        if res.returncode != 0:
            return res.returncode

    if not PIXEL_DIFF.exists():
        print(f"missing pixel_diff binary at {PIXEL_DIFF}; run ./pilot build first", file=sys.stderr)
        return 2

    existing_screens: dict = {}
    if args.seed_budgets:
        tol = 16
        screen_names = sorted(
            p.name for p in ACTUAL_DIR.glob("*.png")
            if not p.name.endswith(".diff.png") and (BASELINES_DIR / p.name).exists()
        )
        screens_cfg = {n: {"max_diff_pct": 100.0} for n in screen_names}
        budgets = {}
    else:
        if not BUDGETS_PATH.exists():
            print(f"missing {BUDGETS_PATH}; run with --seed-budgets first", file=sys.stderr)
            return 2
        budgets = json.loads(BUDGETS_PATH.read_text())
        tol = int(budgets.get("tolerance", 16))
        existing_screens = dict(budgets.get("screens", {}))
        screens_cfg = dict(existing_screens)
        if args.seed_missing:
            for p in sorted(ACTUAL_DIR.glob("*.png")):
                if p.name.endswith(".diff.png") or not (BASELINES_DIR / p.name).exists():
                    continue
                if p.name not in screens_cfg:
                    screens_cfg[p.name] = {"max_diff_pct": 100.0}

    results = []
    failures = []

    for name, cfg in sorted(screens_cfg.items()):
        baseline = BASELINES_DIR / name
        actual = ACTUAL_DIR / name
        max_pct = float(cfg["max_diff_pct"])
        if not baseline.exists():
            failures.append({"screen": name, "error": f"missing baseline {baseline}"})
            continue
        if not actual.exists():
            failures.append({"screen": name, "error": f"missing RS render {actual}"})
            continue

        diff_out = ACTUAL_DIR / f"{name[:-4]}.diff.png"
        proc = subprocess.run(
            [
                str(PIXEL_DIFF),
                str(baseline),
                str(actual),
                "--tolerance", str(tol),
                "--diff-out", str(diff_out),
                "--json",
            ],
            capture_output=True,
            text=True,
        )
        if proc.returncode != 0:
            failures.append({"screen": name, "error": proc.stderr.strip() or f"exit {proc.returncode}"})
            continue

        data = json.loads(proc.stdout)
        metrics = data.get("full_frame") or {}
        pct = float(metrics.get("diff_pct", 100.0))
        mae = float(metrics.get("mae", 0.0))
        passed = pct <= max_pct
        entry = {
            "screen": name,
            "raw_diff_pct": pct,
            "diff_pct": round(pct, 2),
            "budget_pct": round(max_pct, 2),
            "mae": round(mae, 2),
            "diff_png": str(diff_out),
            "ok": passed,
        }
        results.append(entry)
        if not passed:
            failures.append(entry)

    if args.seed_budgets:
        if failures:
            print("error: cannot seed budgets with errors:", failures, file=sys.stderr)
            return 1
        seeded = {
            "comment": "Ratcheting like-for-like offscreen pixel budgets (visual/baselines-exact vs RS --smoke, tol=16, unmasked). Values may only shrink.",
            "tolerance": tol,
            "screens": {
                r["screen"]: {"max_diff_pct": math.ceil(r["raw_diff_pct"] * 100.0) / 100.0}
                for r in results
            },
        }
        BUDGETS_PATH.write_text(json.dumps(seeded, indent=2) + "\n")
        if not args.json:
            print(f"Seeded {len(results)} exact budgets -> {BUDGETS_PATH.relative_to(ROOT)}")

    if args.json:
        print(json.dumps({"ok": len(failures) == 0, "results": results, "failures": failures}, indent=2))
    else:
        for r in results:
            mark = "OK  " if r["ok"] else "FAIL"
            print(f"{mark} {r['screen']:36s} {r['diff_pct']:5.2f}% (budget <= {r['budget_pct']:5.2f}%, mae={r['mae']:.2f})")
        for f in failures:
            if "error" in f:
                print(f"FAIL {f['screen']:36s} {f['error']}", file=sys.stderr)

    if args.seed_missing and not failures:
        added = 0
        for r in results:
            name = r["screen"]
            if name not in existing_screens:
                existing_screens[name] = {"max_diff_pct": math.ceil(r["raw_diff_pct"] * 100.0) / 100.0}
                added += 1
        if added:
            ordered = {k: existing_screens[k] for k in sorted(existing_screens)}
            BUDGETS_PATH.write_text(
                json.dumps(
                    {"comment": budgets.get("comment", ""), "tolerance": tol, "screens": ordered},
                    indent=2,
                )
                + "\n"
            )
            if not args.json:
                print(f"Added {added} new exact budget(s) -> {BUDGETS_PATH.relative_to(ROOT)} (existing budgets untouched)")

    if args.ratchet and not failures and not args.seed_budgets and not args.seed_missing:
        changed = 0
        for r in results:
            old_b = float(screens_cfg[r["screen"]]["max_diff_pct"])
            new_b = round(min(old_b, r["diff_pct"] + 0.15), 2)
            if new_b < old_b:
                screens_cfg[r["screen"]]["max_diff_pct"] = new_b
                changed += 1
        if changed:
            BUDGETS_PATH.write_text(json.dumps({"comment": budgets.get("comment", ""), "tolerance": tol, "screens": screens_cfg}, indent=2) + "\n")
            if not args.json:
                print(f"Ratcheted {changed} exact parity budget(s) downward in {BUDGETS_PATH.relative_to(ROOT)}")

    return 0 if not failures else 1


if __name__ == "__main__":
    raise SystemExit(main())
