#!/usr/bin/env python3
"""Self-tests for scripts/check_quiet_md_patches.py on a tiny throwaway repo (never refs/)."""

from __future__ import annotations

import io
import os
import pathlib
import subprocess
import sys
import tempfile
import unittest
from contextlib import redirect_stderr, redirect_stdout

sys.path.insert(0, str(pathlib.Path(__file__).resolve().parent))
import check_quiet_md_patches as cq  # noqa: E402


def sh(cwd: pathlib.Path, *args: str) -> str:
    env = {**os.environ, "GIT_AUTHOR_NAME": "t", "GIT_AUTHOR_EMAIL": "t@t", "GIT_COMMITTER_NAME": "t", "GIT_COMMITTER_EMAIL": "t@t"}
    return subprocess.run(["git", *args], cwd=cwd, env=env, check=True, capture_output=True, text=True).stdout


class CheckQuietMdPatchesTests(unittest.TestCase):
    def setUp(self) -> None:
        self._tmp = tempfile.TemporaryDirectory()
        root = pathlib.Path(self._tmp.name)
        self.repo, self.patches = root / "repo", root / "patches"
        self.repo.mkdir()
        self.patches.mkdir()
        sh(self.repo, "init", "-q")
        (self.repo / "a.rs").write_text("fn a() {}\n")
        (self.repo / "run.sh").write_text("#!/bin/sh\n")
        (self.repo / "run.sh").chmod(0o755)
        (self.repo / ".gitignore").write_text("/target\n")
        sh(self.repo, "add", "-A")
        sh(self.repo, "commit", "-qm", "base")
        self.base = sh(self.repo, "rev-parse", "HEAD").strip()
        # Two patches: edit a file, then add one.
        (self.repo / "a.rs").write_text("fn a() { 1; }\n")
        (self.patches / "0001-edit.patch").write_text(sh(self.repo, "diff"))
        sh(self.repo, "add", "-A")
        (self.repo / "b.metal").write_text("// shader\n")
        sh(self.repo, "add", "-N", "b.metal")
        (self.patches / "0002-add.patch").write_text(sh(self.repo, "diff"))
        sh(self.repo, "reset", "-q")

    def tearDown(self) -> None:
        self._tmp.cleanup()

    def run_check(self, *extra: str) -> tuple[int, str, str]:
        out, err = io.StringIO(), io.StringIO()
        with redirect_stdout(out), redirect_stderr(err):
            code = cq.main(["--repo", str(self.repo), "--patches", str(self.patches), "--base", self.base, *extra])
        return code, out.getvalue(), err.getvalue()

    def test_patched_tree_passes_and_reports_applied(self) -> None:
        self.assertEqual(self.run_check()[0], 0)
        self.assertEqual(self.run_check("--state")[1].strip(), "applied")

    def test_pristine_base_is_reported_and_fails_the_check(self) -> None:
        sh(self.repo, "checkout", "-q", "--", ".")
        (self.repo / "b.metal").unlink()
        self.assertEqual(self.run_check("--state")[1].strip(), "pristine")
        self.assertEqual(self.run_check()[0], 1)

    def test_uncaptured_edit_is_drift(self) -> None:
        (self.repo / "a.rs").write_text("fn a() { 2; }\n")
        code, _, err = self.run_check()
        self.assertEqual(code, 1)
        self.assertIn("M a.rs", err)

    def test_untracked_file_is_drift_but_ignored_files_are_not(self) -> None:
        (self.repo / "target").mkdir()
        (self.repo / "target" / "x.o").write_text("bin")
        self.assertEqual(self.run_check()[0], 0)
        (self.repo / "stray.rs").write_text("x\n")
        code, _, err = self.run_check()
        self.assertEqual(code, 1)
        self.assertIn("A stray.rs", err)

    def test_mode_change_is_drift(self) -> None:
        (self.repo / "run.sh").chmod(0o644)
        code, _, err = self.run_check()
        self.assertEqual(code, 1)
        self.assertIn("M run.sh", err)

    def test_patch_that_does_not_apply_fails(self) -> None:
        (self.patches / "0003-bad.patch").write_text(
            "diff --git a/a.rs b/a.rs\n--- a/a.rs\n+++ b/a.rs\n@@ -1 +1 @@\n-nope\n+never\n"
        )
        code, _, err = self.run_check()
        self.assertEqual(code, 1)
        self.assertIn("do not apply", err)

    def test_wrong_base_fails(self) -> None:
        code, _, err = self.run_check("--base", "0" * 40)
        self.assertEqual(code, 1)
        self.assertIn("expected the pinned base", err)

    def test_check_never_writes_to_the_repo_git_dir(self) -> None:
        git_dir = self.repo / ".git"
        before = {p: p.stat().st_mtime_ns for p in git_dir.rglob("*")}
        self.run_check()
        after = {p: p.stat().st_mtime_ns for p in git_dir.rglob("*")}
        self.assertEqual(before, after)


if __name__ == "__main__":
    unittest.main()
