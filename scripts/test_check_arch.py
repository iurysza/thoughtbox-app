#!/usr/bin/env python3
"""Self-tests for scripts/check_arch.py so the static analysis gate itself stays reliable."""

from __future__ import annotations

import sys
import unittest
from pathlib import Path

sys.path.insert(0, str(Path(__file__).resolve().parent))
import check_arch  # noqa: E402


class CheckArchTests(unittest.TestCase):
    def test_strip_comments_and_strings_preserves_lines(self) -> None:
        src = 'fn a() {\n  // todo!("ignored")\n  let s = "unwrap()";\n  let r = r#"/* not comment */"#;\n  /* nested /* block */ comment */\n  x.unwrap();\n}\n'
        cleaned = check_arch.strip_comments_and_strings(src)
        self.assertEqual(src.count("\n"), cleaned.count("\n"))
        self.assertNotIn("todo!", cleaned)
        self.assertEqual(cleaned.count(".unwrap()"), 1)

    def test_strip_cfg_test_blocks_ignores_test_code(self) -> None:
        src = """
fn prod() -> usize { 1 }

#[cfg(test)]
mod tests {
    #[test]
    fn t() {
        let x: Option<i32> = Some(1);
        assert_eq!(x.unwrap(), 1);
    }
}
"""
        cleaned = check_arch.strip_comments_and_strings(src)
        prod = check_arch.strip_cfg_test_blocks(cleaned)
        self.assertNotIn("unwrap", prod)
        self.assertIn("fn prod()", prod)

    def test_pure_core_cannot_import_gpui_or_ui(self) -> None:
        src = "use gpui::Window;\nuse crate::panels::{SettingsState, LabState};\n"
        violations: list[check_arch.Violation] = []
        metrics = check_arch.Metrics()
        check_arch.check_imports("src/state.rs", "pure_core", src, violations, metrics)
        self.assertEqual(len(violations), 3)
        self.assertEqual(metrics.boundary_debt["src/state.rs"], 3)

    def test_design_cannot_import_domain_or_panels(self) -> None:
        src = "use gpui::Hsla;\nuse crate::chrome::ThemePalette;\nuse editor::Editor;\nuse crate::state::ActiveOverlay;\n"
        violations: list[check_arch.Violation] = []
        metrics = check_arch.Metrics()
        check_arch.check_imports("src/design/focus.rs", "design", src, violations, metrics)
        self.assertEqual(len(violations), 2)
        self.assertTrue(all(v.rule == "import-boundary" for v in violations))

    def test_editor_view_cannot_import_io_or_panels(self) -> None:
        src = "use gpui::*;\nuse editor::Editor;\nuse crate::design::focus;\nuse crate::storage::Storage;\n"
        violations: list[check_arch.Violation] = []
        metrics = check_arch.Metrics()
        check_arch.check_imports("src/editor_view/view.rs", "editor_view", src, violations, metrics)
        self.assertEqual(len(violations), 1)
        self.assertIn("crate::storage::Storage", violations[0].message)

    def test_silent_error_swallowing_regex_catches_all_patterns(self) -> None:
        src = (
            "fn f() {\n"
            "  if let Ok(x) = g() { use_x(x); }\n"
            "  let _ = this.update(cx, |w, cx| {});\n"
            "  drop_err().ok();\n"
            "  match save() { Ok(()) => {}, Err(_) => {} }\n"
            "  match save() { Ok(()) => (), Err(_) => () }\n"
            "}\n"
        )
        cleaned = check_arch.strip_comments_and_strings(src)
        matches = check_arch.SILENT_ERR_RE.findall(cleaned)
        self.assertEqual(len(matches), 5)

    def test_validate_baseline_slots_rejects_unapproved_new_files(self) -> None:
        head = {"src/chrome.rs", "src/panels.rs"}
        baseline = {
            "approved_relocations": ["src/window_services.rs"],
            "silent_err_swallow": {
                "src/chrome.rs": 1,
                "src/window_services.rs": 12,
                "src/editor_view/text.rs": 5,
            },
            "open_bool_fields": {
                "src/editor_view/view.rs": 1,
            },
        }
        violations = check_arch.validate_baseline_slots(baseline, head)
        paths = sorted(v.path for v in violations)
        self.assertEqual(paths, ["src/editor_view/text.rs", "src/editor_view/view.rs"])
        self.assertTrue(all(v.rule == "unapproved-baseline-slot" for v in violations))

    def test_check_baseline_update_ratchets_dead_code_warnings(self) -> None:
        head = {"src/share.rs", "src/ai_client.rs"}
        old = {
            "dead_code_warnings": {"src/share.rs": 33, "src/ai_client.rs": 12},
            "unwrap_count": {"src/share.rs": 2},
        }
        shrunk = {
            "dead_code_warnings": {"src/share.rs": 19, "src/ai_client.rs": 7},
            "unwrap_count": {},
        }
        self.assertEqual(check_arch.check_baseline_update(old, shrunk, head), [])

        raised = {
            "dead_code_warnings": {"src/share.rs": 34, "src/ai_client.rs": 7},
            "unwrap_count": {},
        }
        errs = check_arch.check_baseline_update(old, raised, head)
        self.assertEqual(len(errs), 1)
        self.assertIn("dead_code_warnings[src/share.rs]: 33 -> 34", errs[0])
        self.assertEqual(
            check_arch.check_baseline_update(old, raised, head, allow_increase=True),
            [],
        )


if __name__ == "__main__":
    unittest.main()
