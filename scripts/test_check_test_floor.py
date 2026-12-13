"""Unit tests for scripts/check_test_floor.py."""

from __future__ import annotations

import unittest

from scripts.check_test_floor import evaluate_floor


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


if __name__ == "__main__":
    unittest.main()
