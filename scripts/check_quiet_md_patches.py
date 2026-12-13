#!/usr/bin/env python3
"""Keep the vendored GPUI/Metal patchset in `patches/quiet-md/` honest.

`refs/quiet-md` is a gitignored checkout of Quiet MD pinned at `BASE`. Our edits to
its vendored GPUI (Rust compat fixes, the Metal post-process shaders) live in
`patches/quiet-md/*.patch`, applied in file-name order by `./setup`.

The check clones refs/quiet-md at BASE into a temp dir (`--no-hardlinks`, offline),
applies every patch with `git apply`, then compares that tree with the live working
tree file by file: same paths (tracked plus untracked, ignored files skipped), same
bytes, same executable bit, same symlink targets.

It never writes to refs/quiet-md, not even object or pack timestamps: the live repo is
only read (rev-parse, ls-files, file contents), and all git writes happen in the copy.

USAGE
  check_quiet_md_patches.py            fresh BASE + patches == live, else exit 1
  check_quiet_md_patches.py --state    print pristine | applied | drift (used by ./setup)
  --repo <dir> --patches <dir> --base <sha>  override the defaults (self-tests)
"""

from __future__ import annotations

import argparse
import os
import pathlib
import shutil
import stat
import subprocess
import sys
import tempfile

ROOT = pathlib.Path(__file__).resolve().parent.parent
BASE = "41f1538856571da948bc8f3b1d80b4611db1cf5b"
DEFAULT_REPO = ROOT / "refs" / "quiet-md"
DEFAULT_PATCHES = ROOT / "patches" / "quiet-md"


class CheckError(Exception):
    """A problem a human must fix; the message says what and how."""


def git(repo: pathlib.Path, *args: str) -> str:
    # GIT_OPTIONAL_LOCKS=0 stops read commands from refreshing the live index.
    env = {**os.environ, "GIT_OPTIONAL_LOCKS": "0"}
    proc = subprocess.run(
        ["git", "-C", str(repo), *args], capture_output=True, text=True, env=env, check=False
    )
    if proc.returncode != 0:
        raise CheckError(f"git {' '.join(args)} failed in {repo}:\n{proc.stderr.strip()}")
    return proc.stdout


def patch_files(patches: pathlib.Path) -> list[pathlib.Path]:
    files = sorted(patches.glob("*.patch"))
    if not files:
        raise CheckError(f"no *.patch files in {patches}")
    return files


def listing(repo: pathlib.Path) -> set[str]:
    """Tracked plus untracked, non-ignored paths: what a patch series must account for."""
    out = git(repo, "ls-files", "-z", "--cached", "--others", "--exclude-standard")
    return {p for p in out.split("\0") if p}


def same_file(a: pathlib.Path, b: pathlib.Path) -> bool:
    sa, sb = os.lstat(a), os.lstat(b)
    if stat.S_ISLNK(sa.st_mode) or stat.S_ISLNK(sb.st_mode):
        return stat.S_ISLNK(sa.st_mode) == stat.S_ISLNK(sb.st_mode) and os.readlink(a) == os.readlink(b)
    if bool(sa.st_mode & 0o111) != bool(sb.st_mode & 0o111) or sa.st_size != sb.st_size:
        return False
    with open(a, "rb") as fa, open(b, "rb") as fb:
        while True:
            ca, cb = fa.read(1 << 20), fb.read(1 << 20)
            if ca != cb:
                return False
            if not ca:
                return True


def differences(want: pathlib.Path, live: pathlib.Path) -> list[str]:
    """Paths where `live` differs from `want`, as `A`dded / `D`eleted / `M`odified lines."""
    w, l = listing(want), listing(live)
    out = [f"D {p}" for p in sorted(w - l)] + [f"A {p}" for p in sorted(l - w)]
    out += [f"M {p}" for p in sorted(w & l) if not same_file(want / p, live / p)]
    return sorted(out, key=lambda s: s[2:])


def fresh_copy(repo: pathlib.Path, base: str, dest: pathlib.Path) -> pathlib.Path:
    git(dest.parent, "clone", "--quiet", "--no-hardlinks", "--no-checkout", str(repo), str(dest))
    git(dest, "-c", "advice.detachedHead=false", "checkout", "--quiet", "--detach", base)
    # Same ignore rules as the live checkout, so ls-files lists the same kind of paths.
    exclude = repo / ".git" / "info" / "exclude"
    if exclude.is_file():
        shutil.copyfile(exclude, dest / ".git" / "info" / "exclude")
    return dest


def apply(copy: pathlib.Path, base: str, patches: list[pathlib.Path]) -> None:
    try:
        git(copy, "apply", "--whitespace=nowarn", *map(str, patches))
    except CheckError as err:
        raise CheckError(f"patches do not apply onto a fresh checkout of {base}:\n{err}") from None


def state(repo: pathlib.Path, base: str, patches: list[pathlib.Path], tmp: pathlib.Path) -> tuple[str, list[str]]:
    """Return ("pristine" | "applied" | "drift", how live differs from BASE + patches)."""
    head = git(repo, "rev-parse", "HEAD").strip()
    if head != base:
        raise CheckError(f"{repo} is at {head}, expected the pinned base {base}")
    copy = fresh_copy(repo, base, tmp / "fresh")
    if not differences(copy, repo):
        return "pristine", []
    apply(copy, base, patches)
    diff = differences(copy, repo)
    return ("applied", []) if not diff else ("drift", diff)


def main(argv: list[str]) -> int:
    ap = argparse.ArgumentParser(description=__doc__, formatter_class=argparse.RawDescriptionHelpFormatter)
    ap.add_argument("--repo", type=pathlib.Path, default=DEFAULT_REPO)
    ap.add_argument("--patches", type=pathlib.Path, default=DEFAULT_PATCHES)
    ap.add_argument("--base", default=BASE)
    ap.add_argument("--state", action="store_true", help="print pristine|applied|drift and exit 0")
    args = ap.parse_args(argv)

    repo = args.repo.resolve()
    if not (repo / ".git").exists():
        print(f"error: {repo} is not a git checkout (run ./setup)", file=sys.stderr)
        return 2
    tmp = pathlib.Path(tempfile.mkdtemp(prefix="quiet-md-patches-"))
    try:
        patches = patch_files(args.patches.resolve())
        found, drift = state(repo, args.base, patches, tmp)
        if args.state:
            print(found)
            for line in drift:
                print(f"  {line}", file=sys.stderr)
            return 0
        if found == "applied":
            print(f"quiet-md: {len(patches)} patches apply onto {args.base[:12]} and match refs/quiet-md byte for byte")
            return 0
        if found == "pristine":
            print("error: refs/quiet-md is the bare base; run ./setup to apply patches/quiet-md", file=sys.stderr)
            return 1
        print("error: refs/quiet-md differs from base + patches/quiet-md:", file=sys.stderr)
        for line in drift:
            print(f"  {line}", file=sys.stderr)
        print("Capture the edits as a new patches/quiet-md/NNNN-*.patch (see patches/quiet-md/README.md).", file=sys.stderr)
        return 1
    except CheckError as err:
        print(f"error: {err}", file=sys.stderr)
        return 1
    finally:
        shutil.rmtree(tmp, ignore_errors=True)


if __name__ == "__main__":
    sys.exit(main(sys.argv[1:]))
