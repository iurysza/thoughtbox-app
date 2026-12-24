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

    def _hygiene(self, rel: str, src: str) -> tuple[list, "check_arch.Metrics"]:
        cleaned = check_arch.strip_comments_and_strings(src)
        prod = check_arch.strip_cfg_test_blocks(cleaned)
        violations: list[check_arch.Violation] = []
        metrics = check_arch.Metrics()
        check_arch.check_ui_thread_hygiene(rel, prod, src.splitlines(), violations, metrics)
        return violations, metrics

    def test_ui_thread_scope(self) -> None:
        for rel in ("src/window_commands.rs", "src/ui/review.rs", "src/editor_view/view.rs", "src/chrome.rs"):
            self.assertTrue(check_arch.is_ui_thread_module(rel), rel)
        for rel in ("src/storage.rs", "src/updates.rs", "src/control/server.rs", "src/bin/thoughtbox.rs"):
            self.assertFalse(check_arch.is_ui_thread_module(rel), rel)

    def test_blocking_io_in_ui_module_is_counted(self) -> None:
        src = (
            "fn a() {\n"
            "    std::fs::write(p, b);\n"
            "    let s = fs::read_to_string(p);\n"
            "    let v = rx.recv();\n"
            "    std::thread::sleep(d);\n"
            "}\n"
        )
        violations, metrics = self._hygiene("src/window_commands.rs", src)
        self.assertEqual(violations, [])
        self.assertEqual(metrics.ui_blocking_io["src/window_commands.rs"], 4)

    def test_blocking_io_ignored_outside_ui_and_in_tests_and_recv_timeout(self) -> None:
        src = "fn a() { std::fs::write(p, b); rx.recv_timeout(d); }\n"
        _, metrics = self._hygiene("src/storage.rs", src)
        self.assertEqual(metrics.ui_blocking_io, {})
        src = "fn a() { rx.recv_timeout(d); rx.try_recv(); }\n#[cfg(test)]\nmod tests {\n    fn t() { std::fs::read(p); }\n}\n"
        _, metrics = self._hygiene("src/ui/review.rs", src)
        self.assertEqual(metrics.ui_blocking_io, {})

    def test_blocking_io_allow_marker_needs_reason(self) -> None:
        src = (
            "fn a() {\n"
            "    // arch:allow-blocking-io: runs on the background executor\n"
            "    std::fs::write(p, b);\n"
            "    std::fs::write(p, b); // arch:allow-blocking-io: background thread\n"
            "    // arch:allow-blocking-io:\n"
            "    std::fs::write(p, b);\n"
            "}\n"
        )
        _, metrics = self._hygiene("src/window_io.rs", src)
        self.assertEqual(metrics.ui_blocking_io["src/window_io.rs"], 1)

    def test_editor_clone_in_ui_module_fails(self) -> None:
        src = (
            "fn a() {\n"
            "    let d = self.editor.read(cx).doc().clone();\n"
            "    let e = Editor::clone(&doc);\n"
            "    let f = ed.doc.clone();\n"
            "    let ok = self.editor.read(cx).doc().clone_without_history();\n"
            "    let fine = self.editor.clone();\n"
            "    // arch:allow-editor-clone: snapshot for undo test\n"
            "    let g = doc.clone();\n"
            "}\n"
        )
        violations, _ = self._hygiene("src/window_render.rs", src)
        self.assertEqual([v.line for v in violations], [2, 3, 4])
        self.assertTrue(all(v.rule == "ui-editor-clone" for v in violations))
        violations, _ = self._hygiene("src/storage.rs", src)
        self.assertEqual(violations, [])

    def _macos_ffi(self, rel: str, src: str) -> list:
        cleaned = check_arch.strip_comments_and_strings(src)
        prod = check_arch.strip_cfg_test_blocks(cleaned)
        prod_with_strings = check_arch.strip_cfg_test_blocks(
            check_arch.strip_comments_keep_strings(src)
        )
        violations: list[check_arch.Violation] = []
        check_arch.check_macos_ffi_hygiene(rel, prod, prod_with_strings, violations)
        return violations

    def test_macos_ffi_forbids_unvetted_appkit_and_unsafe_main_marker(self) -> None:
        src = (
            '#[link(name = "AppKit", kind = "framework")]\n'
            'unsafe extern "C" { fn objc_msgSend(); }\n'
            'fn f() {\n'
            '    let _ = MainThreadMarker::new_unchecked();\n'
            '    let _ = c"NSSpellChecker";\n'
            '    dispatch_sync_f(q, ctx, work);\n'
            '}\n'
        )
        violations = self._macos_ffi("src/ui/settings/mod.rs", src)
        rules = {v.rule for v in violations}
        self.assertIn("macos-ffi-unsafe-main-marker", rules)
        self.assertIn("macos-ffi-dispatch-sync", rules)
        self.assertIn("macos-ffi-unvetted-appkit", rules)

    def test_macos_ffi_vetted_module_requires_proof_and_bans_raw_pthread_main(self) -> None:
        bad = 'fn f() { unsafe { pthread_main_np(); objc_msgSend(); } }\n'
        violations = self._macos_ffi("src/autocomplete/macos.rs", bad)
        rules = {v.rule for v in violations}
        self.assertIn("macos-ffi-missing-proof", rules)
        self.assertIn("macos-ffi-raw-pthread-main", rules)

        good = 'fn f(_p: MainThreadProof) { unsafe { objc_msgSend(); } }\n'
        self.assertEqual(self._macos_ffi("src/autocomplete/macos.rs", good), [])

        # Tests may still use dispatch_sync_f to prove MainThreadProof rejects secondary queues.
        gate_with_test = (
            "fn f() -> Option<MainThreadProof> { unsafe { pthread_main_np(); None } }\n"
            "#[cfg(test)]\n"
            "mod tests {\n"
            "    fn t() { dispatch_sync_f(q, ctx, work); }\n"
            "}\n"
        )
        self.assertEqual(self._macos_ffi("src/macos_main_thread.rs", gate_with_test), [])

    def _lint_suppressions(self, rel: str, src: str) -> list:
        cleaned = check_arch.strip_comments_and_strings(src)
        prod = check_arch.strip_cfg_test_blocks(cleaned)
        violations: list[check_arch.Violation] = []
        metrics = check_arch.Metrics()
        check_arch.check_lint_suppressions(rel, prod, src.splitlines(), violations, metrics)
        return violations

    def test_clippy_allow_rejects_doc_comments_and_accepts_non_doc_justification(self) -> None:
        src = (
            "//! Inner doc comment\n"
            "#![allow(clippy::too_many_arguments)]\n"
            "/// Outer doc comment\n"
            "#[allow(clippy::too_many_arguments)]\n"
            "fn rejected_outer_doc() {}\n"
            "//\n"
            "#[allow(clippy::too_many_arguments)]\n"
            "fn rejected_empty_comment() {}\n"
            "// Explicitly bundles paint coordinates without extra wrapper struct.\n"
            "#[allow(clippy::too_many_arguments)]\n"
            "fn accepted_preceding_comment() {}\n"
            "/// Outer doc comment plus inline justification.\n"
            "#[allow(clippy::too_many_arguments)] // Keeps paint targets explicit.\n"
            "fn accepted_inline_comment() {}\n"
            "/// Outer doc comment above expect with reason.\n"
            '#[expect(clippy::too_many_arguments, reason = "paint pass stays flat")]\n'
            "fn accepted_expect() {}\n"
        )
        violations = self._lint_suppressions("src/editor_view/paint_marks.rs", src)
        self.assertEqual([v.line for v in violations], [2, 4, 7])
        self.assertTrue(all(v.rule == "unjustified-clippy-allow" for v in violations))


if __name__ == "__main__":
    unittest.main()
