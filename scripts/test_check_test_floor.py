#!/usr/bin/env python3
"""Unit tests for scripts/check_test_floor.py."""

from __future__ import annotations

import json
import sys
import tempfile
import unittest
from pathlib import Path

sys.path.insert(0, str(Path(__file__).resolve().parent.parent))
from scripts.check_test_floor import evaluate_floor, main, ratchet_floor  # noqa: E402


class CheckTestFloorTests(unittest.TestCase):
    FLOOR = {
        "min_total_passed": 327,
        "max_total_ignored": 6,
        "steps": {
            "unit": 184,
            "editor": 91,
            "snapshots": 3,
            "cli": 11,
            "ui": 24,
            "slice2": 13,
            "smoke": 1,
        },
        "max_ignored": {
            "unit": 0,
            "editor": 0,
            "snapshots": 0,
            "cli": 0,
            "ui": 0,
            "slice2": 6,
            "smoke": 0,
        },
    }

    def test_passes_at_or_above_floor_and_at_or_below_ignored_ceiling(self) -> None:
        ok, errors, summary = evaluate_floor(
            self.FLOOR,
            observed_total=330,
            observed_steps={
                "unit": 185,
                "editor": 92,
                "snapshots": 3,
                "cli": 11,
                "ui": 24,
                "slice2": 14,
                "smoke": 1,
            },
            skipped=set(),
            observed_ignored_total=5,
            observed_ignored_steps={"slice2": 5},
        )
        self.assertTrue(ok, errors)
        self.assertEqual(errors, [])
        self.assertIn("passed 330/327", summary)
        self.assertIn("ignored 5/6", summary)

    def test_catches_silent_unit_test_loss(self) -> None:
        ok, errors, _ = evaluate_floor(
            self.FLOOR,
            observed_total=160,
            observed_steps={
                "unit": 17,
                "editor": 91,
                "snapshots": 3,
                "cli": 11,
                "ui": 24,
                "slice2": 13,
                "smoke": 1,
            },
            skipped=set(),
            observed_ignored_total=6,
            observed_ignored_steps={"slice2": 6},
        )
        self.assertFalse(ok)
        joined = "\n".join(errors)
        self.assertIn("unit", joined)
        self.assertIn("17", joined)
        self.assertIn("184", joined)
        self.assertIn("total passed 160 < floor 327", joined)

    def test_catches_single_step_drop_even_if_total_grew(self) -> None:
        ok, errors, _ = evaluate_floor(
            self.FLOOR,
            observed_total=360,
            observed_steps={
                "unit": 100,
                "editor": 208,
                "snapshots": 3,
                "cli": 11,
                "ui": 24,
                "slice2": 13,
                "smoke": 1,
            },
            skipped=set(),
            observed_ignored_total=6,
            observed_ignored_steps={"slice2": 6},
        )
        self.assertFalse(ok)
        self.assertTrue(any("step 'unit'" in e for e in errors))

    def test_catches_ignored_count_increasing_overall_or_per_step(self) -> None:
        ok, errors, _ = evaluate_floor(
            self.FLOOR,
            observed_total=327,
            observed_steps={
                "unit": 184,
                "editor": 91,
                "snapshots": 3,
                "cli": 11,
                "ui": 24,
                "slice2": 13,
                "smoke": 1,
            },
            skipped=set(),
            observed_ignored_total=7,
            observed_ignored_steps={"slice2": 7},
        )
        self.assertFalse(ok)
        joined = "\n".join(errors)
        self.assertIn("step 'slice2' ignored 7 tests > ceiling 6", joined)
        self.assertIn("total ignored 7 > ceiling 6", joined)

        # Even if total ignored stays <= 6, adding an ignored test to `ui` (ceiling 0) must fail.
        ok2, errors2, _ = evaluate_floor(
            self.FLOOR,
            observed_total=327,
            observed_steps={
                "unit": 184,
                "editor": 91,
                "snapshots": 3,
                "cli": 11,
                "ui": 24,
                "slice2": 13,
                "smoke": 1,
            },
            skipped=set(),
            observed_ignored_total=6,
            observed_ignored_steps={"ui": 1, "slice2": 5},
        )
        self.assertFalse(ok2)
        self.assertTrue(any("step 'ui' ignored 1 tests > ceiling 0" in e for e in errors2))

    def test_respects_explicit_skip_for_no_smoke(self) -> None:
        ok, errors, _ = evaluate_floor(
            self.FLOOR,
            observed_total=326,
            observed_steps={
                "unit": 184,
                "editor": 91,
                "snapshots": 3,
                "cli": 11,
                "ui": 24,
                "slice2": 13,
            },
            skipped={"smoke"},
            observed_ignored_total=6,
            observed_ignored_steps={"slice2": 6},
        )
        self.assertTrue(ok, errors)

    def test_catches_missing_step(self) -> None:
        ok, errors, _ = evaluate_floor(
            self.FLOOR,
            observed_total=327,
            observed_steps={
                "unit": 184,
                "editor": 104,
                "snapshots": 3,
                "cli": 11,
                "ui": 24,
                "smoke": 1,
            },
            skipped=set(),
            observed_ignored_total=0,
            observed_ignored_steps={},
        )
        self.assertFalse(ok)
        self.assertTrue(any("step 'slice2' did not report" in e for e in errors))

    def _full_steps(self) -> dict[str, int]:
        return dict(self.FLOOR["steps"])

    def test_fails_on_untracked_step(self) -> None:
        steps = self._full_steps()
        steps["lab_core"] = 13
        ok, errors, summary = evaluate_floor(
            self.FLOOR,
            observed_total=340,
            observed_steps=steps,
            skipped=set(),
            observed_ignored_total=0,
            observed_ignored_steps={},
        )
        self.assertFalse(ok)
        self.assertTrue(any("'lab_core' is not tracked" in e for e in errors))
        self.assertIn("lab_core=13/UNTRACKED", summary)

    def test_ratchet_grows_floors_shrinks_ceilings_and_adds_steps(self) -> None:
        steps = self._full_steps()
        steps["ui"] = 30
        steps["unit"] = 100  # a drop must never lower the floor
        steps["lab_core"] = 13
        new, changes = ratchet_floor(
            self.FLOOR, steps, set(), {"slice2": 2, "lab_core": 0}
        )
        self.assertEqual(new["steps"]["ui"], 30)
        self.assertEqual(new["steps"]["unit"], 184)
        self.assertEqual(new["steps"]["lab_core"], 13)
        self.assertEqual(new["max_ignored"]["slice2"], 2)
        self.assertEqual(new["max_ignored"]["lab_core"], 0)
        self.assertEqual(new["max_total_ignored"], 2)
        self.assertEqual(new["min_total_passed"], sum(new["steps"].values()))
        self.assertTrue(any("added step 'lab_core'" in c for c in changes))

    def test_ratchet_never_raises_ignored_ceiling_or_touches_skipped(self) -> None:
        steps = self._full_steps()
        steps.pop("smoke")
        new, _ = ratchet_floor(self.FLOOR, steps, {"smoke"}, {"slice2": 9})
        self.assertEqual(new["max_ignored"]["slice2"], 6)
        self.assertEqual(new["steps"]["smoke"], 1)

    def test_ratchet_cli_refuses_lossy_run_and_adds_new_step(self) -> None:
        with tempfile.TemporaryDirectory() as d:
            path = Path(d) / "floor.json"
            path.write_text(json.dumps(self.FLOOR))
            base = ["--floor", str(path), "--ratchet", "--ignored-total", "0"]
            lossy = [f"--step={k}={v}" for k, v in self._full_steps().items() if k != "unit"]
            self.assertEqual(main(base + ["--total", "10", "--step", "unit=1", *lossy]), 1)
            self.assertEqual(json.loads(path.read_text()), self.FLOOR)

            good = [f"--step={k}={v}" for k, v in self._full_steps().items()]
            rc = main(base + ["--total", "340", *good, "--step", "lab_card=2"])
            self.assertEqual(rc, 0)
            saved = json.loads(path.read_text())
            self.assertEqual(saved["steps"]["lab_card"], 2)
            self.assertEqual(saved["max_ignored"]["lab_card"], 0)
            # Same run now passes the plain gate.
            plain = ["--floor", str(path), "--total", "340", *good, "--step", "lab_card=2"]
            self.assertEqual(main(plain), 0)


if __name__ == "__main__":
    unittest.main()
