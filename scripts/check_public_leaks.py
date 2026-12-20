#!/usr/bin/env python3
"""Scan added lines relative to origin/main (plus staged, unstaged, untracked) for public-repo leaks.

Catches local macOS user-home and private temp paths, Tailnet hostnames (*.ts.net),
and common secret/key prefixes before they reach the public repository.

Allowlist mechanisms (for intentional fixtures/examples):
  1. Inline on the matched line: `leak-check: allow <non-empty reason>`
  2. Optional file `scripts/public_leak_allowlist.txt` with lines `<path>:<rule>:<substring> # <reason>`

Run `--self-test` to verify planted positives, negatives, allowlists, and self-cleanliness.
"""

from __future__ import annotations

import argparse
import os
import pathlib
import re
import subprocess
import sys
import tempfile
from dataclasses import dataclass

ROOT = pathlib.Path(__file__).resolve().parent.parent
DEFAULT_ALLOWLIST = ROOT / "scripts" / "public_leak_allowlist.txt"

# Patterns are built without literal self-matching tokens so this script never flags itself.
RULES: tuple[tuple[str, re.Pattern[str], str], ...] = (
    (
        "macos-home-path",
        re.compile(r"/" + r"Users/[A-Za-z0-9._-]+/"),
        "local macOS home path",
    ),
    (
        "macos-private-var",
        re.compile(r"/" + r"private/var/"),
        "local macOS private temp path",
    ),
    (
        "tailnet-host",
        re.compile(r"[A-Za-z0-9._-]+\.ts\." + r"net\b"),
        "Tailscale Tailnet hostname",
    ),
    (
        "secret-sk",
        re.compile(r"\bsk" + r"-(?:proj-|ant-|live-|test-)?[A-Za-z0-9_-]{16,}"),
        "API secret key prefix (sk-)",
    ),
    (
        "secret-github",
        re.compile(
            r"\b(?:ghp|gho|ghu|ghs|ghr)" + r"_[A-Za-z0-9]{16,}"
            r"|\bgithub_pat" + r"_[A-Za-z0-9_]{20,}"
        ),
        "GitHub token prefix",
    ),
    (
        "secret-slack",
        re.compile(r"\bxox" + r"[baprs]-[A-Za-z0-9-]{10,}"),
        "Slack token prefix",
    ),
    (
        "secret-aws",
        re.compile(r"\bAK" + r"IA[0-9A-Z]{16}\b"),
        "AWS access key ID prefix",
    ),
    (
        "secret-private-key",
        re.compile(r"-----BEGIN [A-Z0-9 ]*PRI" + r"VATE KEY-----"),
        "PEM private key header",
    ),
)

INLINE_ALLOW_RE = re.compile(r"leak-check:\s*allow\s+\S")
HUNK_RE = re.compile(r"^@@ -\d+(?:,\d+)? \+(\d+)(?:,\d+)? @@")


@dataclass(frozen=True)
class AllowRule:
    path: str
    rule: str
    needle: str


@dataclass(frozen=True)
class Finding:
    path: str
    line: int
    rule: str
    summary: str
    snippet: str


def load_allowlist(path: pathlib.Path | None) -> list[AllowRule]:
    if path is None or not path.is_file():
        return []
    entries: list[AllowRule] = []
    for lineno, raw in enumerate(path.read_text(encoding="utf-8").splitlines(), start=1):
        body = raw.split("#", 1)[0].strip()
        if not body:
            continue
        parts = body.split(":", 2)
        if len(parts) != 3 or not all(p.strip() for p in parts):
            raise ValueError(
                f"{path}:{lineno}: expected `<path>:<rule>:<substring> # <reason>`"
            )
        entries.append(AllowRule(parts[0].strip(), parts[1].strip(), parts[2].strip()))
    return entries


def is_allowlisted(
    rel_path: str, rule: str, text: str, allowlist: list[AllowRule]
) -> bool:
    if INLINE_ALLOW_RE.search(text):
        return True
    for entry in allowlist:
        if entry.path == rel_path and entry.rule == rule and entry.needle in text:
            return True
    return False


def scan_line(
    rel_path: str,
    lineno: int,
    text: str,
    allowlist: list[AllowRule],
) -> list[Finding]:
    findings: list[Finding] = []
    for rule, pattern, summary in RULES:
        if pattern.search(text) and not is_allowlisted(rel_path, rule, text, allowlist):
            snippet = text.strip()
            if len(snippet) > 120:
                snippet = snippet[:117] + "..."
            findings.append(Finding(rel_path, lineno, rule, summary, snippet))
    return findings


def parse_added_lines(diff_text: str) -> list[tuple[str, int, str]]:
    added: list[tuple[str, int, str]] = []
    cur_file: str | None = None
    cur_line = 0
    for raw in diff_text.splitlines():
        if raw.startswith("+++ b/"):
            cur_file = raw[6:]
            continue
        if raw.startswith("+++ /dev/null"):
            cur_file = None
            continue
        if raw.startswith("@@ "):
            m = HUNK_RE.match(raw)
            if m:
                cur_line = int(m.group(1))
            continue
        if cur_file is None:
            continue
        if raw.startswith("+") and not raw.startswith("+++"):
            added.append((cur_file, cur_line, raw[1:]))
            cur_line += 1
        elif not raw.startswith("-") and not raw.startswith("\\"):
            cur_line += 1
    return added


def git_run(repo: pathlib.Path, *args: str) -> subprocess.CompletedProcess[str]:
    return subprocess.run(
        ["git", *args],
        cwd=repo,
        capture_output=True,
        text=True,
        errors="replace",
    )


def resolve_base_ref(repo: pathlib.Path, requested: str) -> str:
    if git_run(repo, "rev-parse", "--verify", "--quiet", requested).returncode == 0:
        return requested
    raise RuntimeError(
        f"base ref '{requested}' not found in {repo}; pass --base <ref> or fetch origin/main"
    )


def is_binary(path: pathlib.Path) -> bool:
    try:
        chunk = path.read_bytes()[:8192]
    except OSError:
        return True
    return b"\x00" in chunk


def collect_repo_added_lines(
    repo: pathlib.Path, base_ref: str
) -> list[tuple[str, int, str]]:
    seen: set[tuple[str, int, str]] = set()
    rows: list[tuple[str, int, str]] = []

    def add_row(item: tuple[str, int, str]) -> None:
        if item not in seen:
            seen.add(item)
            rows.append(item)

    # 1. Working tree relative to base (commits on branch + staged + unstaged tracked changes).
    # 2. Index relative to base (catches staged-only leaks even if reverted in working tree).
    for diff_args in (
        ("diff", "--unified=0", "--no-color", "--no-ext-diff", base_ref),
        ("diff", "--cached", "--unified=0", "--no-color", "--no-ext-diff", base_ref),
    ):
        proc = git_run(repo, *diff_args)
        if proc.returncode != 0:
            raise RuntimeError(f"git {' '.join(diff_args)} failed: {proc.stderr.strip()}")
        for item in parse_added_lines(proc.stdout):
            add_row(item)

    # 3. Untracked non-ignored regular files (skip symlinks such as worktree refs/).
    untracked = git_run(repo, "ls-files", "--others", "--exclude-standard", "-z")
    if untracked.returncode != 0:
        raise RuntimeError(f"git ls-files failed: {untracked.stderr.strip()}")
    for rel in untracked.stdout.split("\x00"):
        if not rel:
            continue
        full = repo / rel
        if full.is_symlink() or not full.is_file() or is_binary(full):
            continue
        try:
            text = full.read_text(encoding="utf-8", errors="replace")
        except OSError:
            continue
        for lineno, line in enumerate(text.splitlines(), start=1):
            add_row((rel, lineno, line))

    return rows


def scan_repo(
    repo: pathlib.Path, base_ref: str, allowlist: list[AllowRule]
) -> list[Finding]:
    findings: list[Finding] = []
    for rel_path, lineno, text in collect_repo_added_lines(repo, base_ref):
        findings.extend(scan_line(rel_path, lineno, text, allowlist))
    return findings


def run_self_test() -> int:
    # 1. Self-cleanliness: scanning this script as added lines must yield zero findings.
    self_path = pathlib.Path(__file__).resolve()
    self_findings: list[Finding] = []
    for lineno, line in enumerate(
        self_path.read_text(encoding="utf-8").splitlines(), start=1
    ):
        self_findings.extend(scan_line("scripts/check_public_leaks.py", lineno, line, []))
    assert not self_findings, f"scanner flagged itself: {self_findings}"

    # 2. Planted positives (constructed dynamically so source never contains literal leaks).
    positives: list[tuple[str, str]] = [
        ("macos-home-path", "let p = \"/" + "Users/alice/project\";"),
        ("macos-private-var", "TMP=/" + "private/var/folders/ab/cd"),
        ("tailnet-host", "https://laptop.taila1b2c3.ts." + "net:8443"),
        ("secret-sk", "KEY=sk" + "-proj-AbCdEfGhIjKlMnOpQrSt"),
        ("secret-github", "TOKEN=ghp" + "_1234567890abcdef12345678"),
        ("secret-slack", "SLACK=xox" + "b-1234567890-abcdefghij"),
        ("secret-aws", "AWS=AK" + "IAIOSFODNN7EXAMPLE"),
        ("secret-private-key", "-----BEGIN RSA PRI" + "VATE KEY-----"),
    ]
    for expected_rule, sample in positives:
        got = scan_line("fixture.txt", 1, sample, [])
        rules = [f.rule for f in got]
        assert expected_rule in rules, f"expected {expected_rule} for {sample!r}, got {rules}"

    # 3. Planted negatives: benign text + inline/file allowlists.
    negatives = [
        "Document paths like /Users/<name>/ in README.md",
        "class=\"sk-btn sk-fade-in\"",
        "https://thoughtbox.iurysouza.dev/install",
        "let p = \"/" + "Users/alice/fixture\"; // leak-check: allow synthetic test fixture",
    ]
    for sample in negatives:
        got = scan_line("fixture.txt", 1, sample, [])
        assert not got, f"unexpected finding for {sample!r}: {got}"

    # 4. Inline allowlist without a reason must still fail.
    bad_allow = "let p = \"/" + "Users/alice/oops\"; // leak-check: allow   "
    assert scan_line("fixture.txt", 1, bad_allow, []), "empty allow reason should fail"

    # 5. File-based allowlist matches exact path + rule + substring.
    needle = "/" + "Users/fixture/"
    allow_rules = [AllowRule("fixture.json", "macos-home-path", needle)]
    assert not scan_line("fixture.json", 1, f'{{"p": "{needle}a"}}', allow_rules)
    assert scan_line("other.json", 1, f'{{"p": "{needle}a"}}', allow_rules)

    # 6. End-to-end git repo test: committed, staged, unstaged, and untracked leaks.
    with tempfile.TemporaryDirectory() as tmp:
        repo = pathlib.Path(tmp)
        env = {
            **os.environ,
            "GIT_AUTHOR_NAME": "t",
            "GIT_AUTHOR_EMAIL": "t@t",
            "GIT_COMMITTER_NAME": "t",
            "GIT_COMMITTER_EMAIL": "t@t",
        }

        def sh(*args: str) -> None:
            subprocess.run(["git", *args], cwd=repo, env=env, check=True, capture_output=True)

        sh("init", "-q")
        (repo / "base.txt").write_text("clean\n", encoding="utf-8")
        sh("add", "base.txt")
        sh("commit", "-qm", "base")
        sh("update-ref", "refs/remotes/origin/main", "HEAD")

        # Committed leak relative to origin/main
        (repo / "committed.txt").write_text("url=https://box.tail99.ts." + "net\n", encoding="utf-8")
        sh("add", "committed.txt")
        sh("commit", "-qm", "add committed leak")

        # Staged-only leak (modified back in working tree)
        (repo / "staged.txt").write_text("k=ghp" + "_abcdef1234567890abcd\n", encoding="utf-8")
        sh("add", "staged.txt")
        (repo / "staged.txt").write_text("clean now\n", encoding="utf-8")

        # Unstaged tracked leak
        (repo / "base.txt").write_text("clean\n/" + "Users/bob/x\n", encoding="utf-8")

        # Untracked leak
        (repo / "new.txt").write_text("AK" + "IAIOSFODNN7EXAMPLE\n", encoding="utf-8")

        found = scan_repo(repo, "origin/main", [])
        found_pairs = {(f.path, f.rule) for f in found}
        expected_pairs = {
            ("committed.txt", "tailnet-host"),
            ("staged.txt", "secret-github"),
            ("base.txt", "macos-home-path"),
            ("new.txt", "secret-aws"),
        }
        assert found_pairs == expected_pairs, f"expected {expected_pairs}, got {found_pairs}"

    print("PASS public-leak-selftest (self-clean, 8 positives, 4 negatives, allowlists, git e2e)")
    return 0


def main(argv: list[str] | None = None) -> int:
    parser = argparse.ArgumentParser(description="Check added lines for public-repo leaks.")
    parser.add_argument("--repo", type=pathlib.Path, default=ROOT)
    parser.add_argument("--base", default="origin/main")
    parser.add_argument("--allowlist", type=pathlib.Path, default=DEFAULT_ALLOWLIST)
    parser.add_argument("--self-test", action="store_true")
    args = parser.parse_args(argv)

    if args.self_test:
        return run_self_test()

    try:
        base_ref = resolve_base_ref(args.repo, args.base)
        allowlist = load_allowlist(args.allowlist)
        findings = scan_repo(args.repo, base_ref, allowlist)
    except (RuntimeError, ValueError) as err:
        print(f"error: {err}", file=sys.stderr)
        return 2

    if findings:
        for f in findings:
            print(f"{f.path}:{f.line}: [{f.rule}] {f.summary}: {f.snippet}", file=sys.stderr)
        print(
            f"FAIL public-leaks: {len(findings)} potential leak(s) found relative to {base_ref}. "
            "Remove them or add `leak-check: allow <reason>` on the line.",
            file=sys.stderr,
        )
        return 1

    print(f"PASS public-leaks (0 leaks in changes relative to {base_ref})")
    return 0


if __name__ == "__main__":
    raise SystemExit(main())
