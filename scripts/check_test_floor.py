#!/usr/bin/env python3
"""Ratchet gate for ./pilot verify passing test counts.

Prevents silent test loss (for example, moving code from a bin target into lib and
forgetting `--lib` in `cargo test`). Fails non-zero if any non-skipped step or the
overall passing test total drops below `scripts/test_floor.json`.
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
) -> tuple[bool, list[str], str]:
    errors: list[str] = []
    step_floors: dict[str, int] = {
        k: int(v) for k, v in floor.get("steps", {}).items()
    }
    min_total = int(floor.get("min_total_passed", 0))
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
        parts.append(f"{name}={actual}/{min_count}")
        if actual < min_count:
            errors.append(
                f"step '{name}' passed {actual} tests < floor {min_count} "
                f"(lost {min_count - actual} tests)"
            )

    if observed_total < required_total:
        errors.append(
            f"total passed {observed_total} < floor {required_total} "
            f"(lost {required_total - observed_total} tests)"
        )

    summary = (
        f"total {observed_total}/{required_total} (" + ", ".join(parts) + ")"
    )
    return (len(errors) == 0), errors, summary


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
        "--step",
        action="append",
        default=[],
        type=parse_step_arg,
        help="Observed step count as NAME=COUNT (repeatable)",
    )
    parser.add_argument(
        "--skip",
        action="append",
        default=[],
        help="Step intentionally skipped (e.g. smoke under --no-smoke)",
    )
    args = parser.parse_args(argv)

    if not args.floor.is_file():
        print(f"error: test floor file missing: {args.floor}", file=sys.stderr)
        return 1

    floor = json.loads(args.floor.read_text(encoding="utf-8"))
    observed_steps = dict(args.step)
    ok, errors, summary = evaluate_floor(
        floor=floor,
        observed_total=args.total,
        observed_steps=observed_steps,
        skipped=set(args.skip),
    )
    if ok:
        print(f"test-floor PASS: {summary}")
        return 0

    print(f"test-floor FAIL: {summary}", file=sys.stderr)
    for err in errors:
        print(f"  - {err}", file=sys.stderr)
    print(
        f"  Floor file: {args.floor} (ratchet: counts may only grow unless lead approves)",
        file=sys.stderr,
    )
    return 1


if __name__ == "__main__":
    raise SystemExit(main())
