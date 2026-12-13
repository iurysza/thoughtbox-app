#!/usr/bin/env python3
"""Ratchet gate for ./pilot verify passing AND ignored test counts.

Prevents silent test loss (for example, moving code from a bin target into lib and
forgetting `--lib` in `cargo test`) and prevents hiding failures behind `#[ignore]`.
Fails non-zero if:
  - any non-skipped step's passing count or overall total drops below `scripts/test_floor.json`, OR
  - any non-skipped step's ignored count or overall ignored total rises above `scripts/test_floor.json`, OR
  - a run observes a step that `scripts/test_floor.json` does not track (a new tests/*.rs
    target must be added to the floor, e.g. with `--ratchet`, so it cannot sit outside it).

`--ratchet` rewrites the floor from a run: passing floors only grow, ignored ceilings only
shrink, and newly observed steps are added. It refuses to ratchet a run that lost tests.
"""

from __future__ import annotations

import argparse
import json
import sys
from pathlib import Path
from typing import Any

DEFAULT_FLOOR = Path(__file__).resolve().parent / "test_floor.json"


def evaluate_floor(
    floor: dict[str, Any],
    observed_total: int,
    observed_steps: dict[str, int],
    skipped: set[str],
    observed_ignored_total: int = 0,
    observed_ignored_steps: dict[str, int] | None = None,
) -> tuple[bool, list[str], str]:
    errors: list[str] = []
    ignored_steps = observed_ignored_steps or {}
    step_floors: dict[str, int] = {
        k: int(v) for k, v in floor.get("steps", {}).items()
    }
    max_ignored_steps: dict[str, int] = {
        k: int(v) for k, v in floor.get("max_ignored", {}).items()
    }
    min_total = int(floor.get("min_total_passed", 0))
    max_total_ignored = floor.get("max_total_ignored")

    skipped_deduction = sum(step_floors.get(name, 0) for name in skipped)
    required_total = max(0, min_total - skipped_deduction)

    parts: list[str] = []
    for name, min_count in step_floors.items():
        if name in skipped:
            parts.append(f"{name}=skipped")
            continue
        if name not in observed_steps:
            errors.append(
                f"step '{name}' did not report any passing tests (floor {min_count})"
            )
            parts.append(f"{name}=MISSING/{min_count}")
            continue
        actual = observed_steps[name]
        ign = ignored_steps.get(name, 0)
        ign_tag = f" [ign {ign}]" if ign or name in max_ignored_steps else ""
        parts.append(f"{name}={actual}/{min_count}{ign_tag}")
        if actual < min_count:
            errors.append(
                f"step '{name}' passed {actual} tests < floor {min_count} "
                f"(lost {min_count - actual} tests)"
            )
        if name in max_ignored_steps and ign > max_ignored_steps[name]:
            errors.append(
                f"step '{name}' ignored {ign} tests > ceiling {max_ignored_steps[name]} "
                f"(ignored count went UP by {ign - max_ignored_steps[name]})"
            )

    for name in sorted(set(observed_steps) - set(step_floors) - skipped):
        errors.append(
            f"step '{name}' is not tracked in the test floor "
            f"(observed {observed_steps[name]} passed); add it with --ratchet"
        )
        parts.append(f"{name}={observed_steps[name]}/UNTRACKED")

    # Also fail if any unconfigured step unexpectedly introduces ignored tests when ceiling is tracked.
    if max_total_ignored is not None:
        for name, ign in sorted(ignored_steps.items()):
            if name in skipped or name in max_ignored_steps:
                continue
            if ign > 0:
                errors.append(
                    f"step '{name}' ignored {ign} tests > default ceiling 0"
                )

    if observed_total < required_total:
        errors.append(
            f"total passed {observed_total} < floor {required_total} "
            f"(lost {required_total - observed_total} tests)"
        )

    if max_total_ignored is not None:
        max_ign_int = int(max_total_ignored)
        if observed_ignored_total > max_ign_int:
            errors.append(
                f"total ignored {observed_ignored_total} > ceiling {max_ign_int} "
                f"(ignored count went UP by {observed_ignored_total - max_ign_int})"
            )
        ign_summary = f", ignored {observed_ignored_total}/{max_ign_int}"
    else:
        ign_summary = f", ignored {observed_ignored_total}"

    summary = (
        f"passed {observed_total}/{required_total}{ign_summary} ("
        + ", ".join(parts)
        + ")"
    )
    return (len(errors) == 0), errors, summary


UNTRACKED_MARKER = "is not tracked in the test floor"


def ratchet_floor(
    floor: dict[str, Any],
    observed_steps: dict[str, int],
    skipped: set[str],
    observed_ignored_steps: dict[str, int] | None = None,
) -> tuple[dict[str, Any], list[str]]:
    """Return (new_floor, changes). Passing floors only grow, ignored ceilings only
    shrink, newly observed steps are added. Skipped steps are left untouched."""
    ignored_steps = observed_ignored_steps or {}
    new = dict(floor)
    steps = {k: int(v) for k, v in floor.get("steps", {}).items()}
    max_ign = {k: int(v) for k, v in floor.get("max_ignored", {}).items()}
    changes: list[str] = []
    for name, count in sorted(observed_steps.items()):
        if name in skipped:
            continue
        ign = ignored_steps.get(name, 0)
        if name not in steps:
            steps[name] = count
            max_ign[name] = ign
            changes.append(f"added step '{name}': floor {count}, ignored ceiling {ign}")
            continue
        if count > steps[name]:
            changes.append(f"step '{name}' floor {steps[name]} -> {count}")
            steps[name] = count
        old_ign = max_ign.get(name)
        if old_ign is None or ign < old_ign:
            changes.append(f"step '{name}' ignored ceiling {old_ign} -> {ign}")
            max_ign[name] = ign
    new_total = sum(steps.values())
    old_total = int(floor.get("min_total_passed", 0))
    if new_total > old_total:
        changes.append(f"min_total_passed {old_total} -> {new_total}")
        new["min_total_passed"] = new_total
    new_ign_total = sum(max_ign.values())
    old_ign_total = floor.get("max_total_ignored")
    if old_ign_total is None or new_ign_total < int(old_ign_total):
        changes.append(f"max_total_ignored {old_ign_total} -> {new_ign_total}")
        new["max_total_ignored"] = new_ign_total
    new["steps"] = steps
    new["max_ignored"] = max_ign
    return new, changes


def parse_step_arg(raw: str) -> tuple[str, int]:
    if "=" not in raw:
        raise argparse.ArgumentTypeError(f"expected NAME=COUNT, got {raw!r}")
    name, count_str = raw.split("=", 1)
    try:
        count = int(count_str)
    except ValueError as exc:
        raise argparse.ArgumentTypeError(
            f"invalid integer count in {raw!r}"
        ) from exc
    if count < 0:
        raise argparse.ArgumentTypeError(f"negative count in {raw!r}")
    return name, count


def main(argv: list[str] | None = None) -> int:
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument(
        "--floor",
        type=Path,
        default=DEFAULT_FLOOR,
        help="Path to test_floor.json",
    )
    parser.add_argument(
        "--total",
        type=int,
        required=True,
        help="Total passing tests reported by pilot verify",
    )
    parser.add_argument(
        "--ignored-total",
        type=int,
        default=0,
        help="Total ignored tests reported by pilot verify",
    )
    parser.add_argument(
        "--step",
        action="append",
        default=[],
        type=parse_step_arg,
        help="Observed passing step count as NAME=COUNT (repeatable)",
    )
    parser.add_argument(
        "--ignored-step",
        action="append",
        default=[],
        type=parse_step_arg,
        help="Observed ignored step count as NAME=COUNT (repeatable)",
    )
    parser.add_argument(
        "--skip",
        action="append",
        default=[],
        help="Step intentionally skipped (e.g. smoke under --no-smoke)",
    )
    parser.add_argument(
        "--ratchet",
        action="store_true",
        help="Rewrite the floor: grow passing floors, shrink ignored ceilings, add new steps",
    )
    args = parser.parse_args(argv)

    if not args.floor.is_file():
        print(f"error: test floor file missing: {args.floor}", file=sys.stderr)
        return 1

    floor = json.loads(args.floor.read_text(encoding="utf-8"))
    ok, errors, summary = evaluate_floor(
        floor=floor,
        observed_total=args.total,
        observed_steps=dict(args.step),
        skipped=set(args.skip),
        observed_ignored_total=args.ignored_total,
        observed_ignored_steps=dict(args.ignored_step),
    )
    if args.ratchet:
        blocking = [e for e in errors if UNTRACKED_MARKER not in e]
        if blocking:
            print(f"test-floor FAIL (not ratcheting): {summary}", file=sys.stderr)
            for err in blocking:
                print(f"  - {err}", file=sys.stderr)
            return 1
        new_floor, changes = ratchet_floor(
            floor, dict(args.step), set(args.skip), dict(args.ignored_step)
        )
        if changes:
            args.floor.write_text(json.dumps(new_floor, indent=2) + "\n", encoding="utf-8")
            print(f"test-floor RATCHET: {len(changes)} change(s) -> {args.floor}")
            for c in changes:
                print(f"  - {c}")
        else:
            print(f"test-floor RATCHET: no changes ({summary})")
        return 0

    if ok:
        print(f"test-floor PASS: {summary}")
        return 0

    print(f"test-floor FAIL: {summary}", file=sys.stderr)
    for err in errors:
        print(f"  - {err}", file=sys.stderr)
    print(
        f"  Floor file: {args.floor} (ratchet: passed may only grow, ignored may only shrink)",
        file=sys.stderr,
    )
    return 1


if __name__ == "__main__":
    raise SystemExit(main())
