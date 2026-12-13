"""Unit tests for scripts/check_test_floor.py."""

from __future__ import annotations

import unittest

from scripts.check_test_floor import evaluate_floor


class CheckTestFloorTests(unittest.TestCase):
    FLOOR = {
        "min_total_passed": 320,
        "steps": {
            "unit": 184,
            "editor": 100,
            "snapshots": 3,
            "cli": 10,
            "ui": 22,
            "smoke": 1,
        },
    }

    def test_passes_at_or_above_floor(self) -> None:
        ok, errors, summary = evaluate_floor(
            self.FLOOR,
            observed_total=325,
            observed_steps={
                "unit": 186,
                "editor": 102,
                "snapshots": 3,
                "cli": 10,
                "ui": 23,
                "smoke": 1,
            },
            skipped=set(),
        )
        self.assertTrue(ok, errors)
        self.assertEqual(errors, [])
        self.assertIn("total 325/320", summary)

    def test_catches_silent_unit_test_loss(self) -> None:
        ok, errors, _ = evaluate_floor(
            self.FLOOR,
            observed_total=153,
            observed_steps={
                "unit": 17,
                "editor": 100,
                "snapshots": 3,
                "cli": 10,
                "ui": 22,
                "smoke": 1,
            },
            skipped=set(),
        )
        self.assertFalse(ok)
        joined = "\n".join(errors)
        self.assertIn("unit", joined)
        self.assertIn("17", joined)
        self.assertIn("184", joined)
        self.assertIn("total passed 153 < floor 320", joined)

    def test_catches_single_step_drop_even_if_total_grew(self) -> None:
        ok, errors, _ = evaluate_floor(
            self.FLOOR,
            observed_total=350,
            observed_steps={
                "unit": 100,
                "editor": 214,
                "snapshots": 3,
                "cli": 10,
                "ui": 22,
                "smoke": 1,
            },
            skipped=set(),
        )
        self.assertFalse(ok)
        self.assertTrue(any("step 'unit'" in e for e in errors))

    def test_respects_explicit_skip_for_no_smoke(self) -> None:
        ok, errors, _ = evaluate_floor(
            self.FLOOR,
            observed_total=319,
            observed_steps={
                "unit": 184,
                "editor": 100,
                "snapshots": 3,
                "cli": 10,
                "ui": 22,
            },
            skipped={"smoke"},
        )
        self.assertTrue(ok, errors)

    def test_catches_missing_step(self) -> None:
        ok, errors, _ = evaluate_floor(
            self.FLOOR,
            observed_total=320,
            observed_steps={
                "unit": 184,
                "editor": 122,
                "snapshots": 3,
                "cli": 10,
                "smoke": 1,
            },
            skipped=set(),
        )
        self.assertFalse(ok)
        self.assertTrue(any("step 'ui' did not report" in e for e in errors))


if __name__ == "__main__":
    unittest.main()
