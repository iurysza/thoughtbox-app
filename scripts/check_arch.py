#!/usr/bin/env python3
"""Static architecture, import-boundary, dependency, dead-code, and safety verifier.

Enforces Thoughtbox's Functional Core / Imperative Shell boundaries:
  1. Pure Core (`crates/editor`, `src/state.rs`, `src/prefs.rs`, `src/studio.rs`,
     `src/share.rs`, `src/sound.rs`, `src/storage.rs`, `src/updates.rs`,
     `src/ai_client.rs`, `src/anim.rs`, `src/control/**`) must not import `gpui`
     or UI shell modules.
  2. Design primitives (`src/design/**`) must not import domain/app modules.
  3. Widgets (`src/text_field.rs`) and `src/editor_view/**` follow inward-only edges.
  4. Cargo dependency hygiene (`crates/editor` stays zero-dep; no unused deps).
  5. Dead-code / lint-suppression bans, panic/unwrap/boolean-soup ratchets, and
     module line-count guardrails (legacy debt is ratcheted in arch_baseline.json
     so it can only shrink, never grow).
"""

from __future__ import annotations

import argparse
import json
import os
import pathlib
import re
import subprocess
import sys
from dataclasses import dataclass, field

ROOT = pathlib.Path(__file__).resolve().parent.parent
BASELINE_PATH = ROOT / "scripts" / "arch_baseline.json"

MAX_NEW_FILE_LINES = 1200

PURE_CORE_FILES = {
    "src/state.rs",
    "src/prefs.rs",
    "src/studio.rs",
    "src/share.rs",
    "src/sound.rs",
    "src/storage.rs",
    "src/updates.rs",
    "src/ai_client.rs",
    "src/anim.rs",
}

UI_SHELL_MODULES = {
    "panels",
    "paint",
    "chrome",
    "design",
    "editor_view",
    "text_field",
    "ui",
    "input",
    "menubar",
    "settings_window",
}

DESIGN_FORBIDDEN = {
    "editor",
    "crate::state",
    "crate::panels",
    "crate::storage",
    "crate::ai_client",
    "crate::studio",
    "crate::control",
    "crate::editor_view",
    "crate::ui",
    "crate::share",
    "crate::updates",
}

TEXT_FIELD_FORBIDDEN = {
    "editor",
    "crate::panels",
    "crate::storage",
    "crate::ai_client",
    "crate::studio",
    "crate::control",
}

EDITOR_VIEW_FORBIDDEN = {
    "crate::panels",
    "crate::storage",
    "crate::ai_client",
    "crate::updates",
    "crate::share",
}

FORBIDDEN_MACROS = [
    ("todo!", re.compile(r"\btodo!\s*\(")),
    ("unimplemented!", re.compile(r"\bunimplemented!\s*\(")),
    ("dbg!", re.compile(r"\bdbg!\s*\(")),
]

PRINT_MACROS = [
    ("println!", re.compile(r"\bprintln!\s*\(")),
]

# UI-thread modules: GPUI views, window command handlers and chrome all run on the
# foreground executor, so blocking file, channel or sleep calls there freeze the app.
UI_THREAD_PREFIXES = ("src/ui/", "src/editor_view/")
UI_THREAD_FILES = {
    "src/chrome.rs",
    "src/chrome_fx.rs",
    "src/chrome_icons.rs",
    "src/menubar.rs",
    "src/panels.rs",
    "src/share_x.rs",
    "src/text_field.rs",
    "src/theme_transition.rs",
}
BLOCKING_IO_PATTERNS = [
    ("std::fs::write/read*", re.compile(r"\bfs::(?:write|read|read_to_string|read_dir)\s*\(")),
    ("Receiver::recv", re.compile(r"\.recv\s*\(\s*\)")),
    ("std::thread::sleep", re.compile(r"\bthread::sleep\s*\(")),
]
BLOCKING_IO_ALLOW = "arch:allow-blocking-io:"
# Cloning a whole `Editor` copies its undo history; UI code must use
# `clone_without_history()` (see 54c862a).
EDITOR_CLONE_RE = re.compile(r"\bEditor::clone\b|\bdoc(?:_mut)?(?:\s*\(\s*\))?\s*\.clone\s*\(\s*\)")
EDITOR_CLONE_ALLOW = "arch:allow-editor-clone:"
# Vetted macOS AppKit / ObjC FFI boundary modules; every one must gate entries with `MainThreadProof`.
MACOS_APPKIT_FFI_ALLOWED = {
    "src/macos_main_thread.rs",
    "src/autocomplete/macos.rs",
    "src/clipboard.rs",
}
UNSAFE_MAIN_MARKER_RE = re.compile(r"\bMainThreadMarker::new_unchecked\b")
DISPATCH_SYNC_RE = re.compile(r"\bdispatch_sync(?:_f)?\s*\(")
RAW_PTHREAD_MAIN_RE = re.compile(r"\bpthread_main_np\b")
RAW_OBJC_IDENT_RE = re.compile(
    r"\b(?:objc_msgSend|objc_getClass|msg_send!|TSMGetInputSource\w*|islGetInputSourceList\w*)\b"
)
RAW_APPKIT_SYMBOL_RE = re.compile(
    r'(?:c?"(?:NSSpellChecker|NSPasteboard|NSWorkspace)"|name\s*=\s*"(?:AppKit|HIToolbox|Carbon)")'
)
ALLOW_RE = re.compile(r"#(!?)\[allow\(([^)]+)\)\]")
BOOL_OPEN_RE = re.compile(r"\b([a-z0-9_]+_open)\s*:\s*bool\b")
SILENT_ERR_RE = re.compile(
    r"\bif\s+let\s+Ok\s*\(|\blet\s+_\s*=|\.ok\(\)\s*;|\bErr\s*\(\s*_\s*\)\s*=>\s*(?:\{\s*\}|\(\s*\))"
)
USE_STMT_RE = re.compile(r"^\s*(?:pub(?:\([^)]*\))?\s+)?use\s+([^;]+);", re.M)


@dataclass
class Violation:
    rule: str
    path: str
    line: int
    message: str
    ratcheted: bool = False

    def to_dict(self) -> dict:
        return {
            "rule": self.rule,
            "path": self.path,
            "line": self.line,
            "message": self.message,
            "ratcheted": self.ratcheted,
        }


@dataclass
class Metrics:
    allow_dead_code: dict[str, int] = field(default_factory=dict)
    unwrap_count: dict[str, int] = field(default_factory=dict)
    expect_count: dict[str, int] = field(default_factory=dict)
    panic_count: dict[str, int] = field(default_factory=dict)
    silent_err_swallow: dict[str, int] = field(default_factory=dict)
    open_bool_fields: dict[str, int] = field(default_factory=dict)
    oversized_files: dict[str, int] = field(default_factory=dict)
    boundary_debt: dict[str, int] = field(default_factory=dict)
    ui_blocking_io: dict[str, int] = field(default_factory=dict)


def strip_comments_and_strings(src: str) -> str:
    """Replace Rust comments and string literals with spaces while preserving newlines."""
    out: list[str] = []
    i = 0
    n = len(src)
    while i < n:
        c = src[i]
        # Line comment
        if c == "/" and i + 1 < n and src[i + 1] == "/":
            while i < n and src[i] != "\n":
                out.append(" ")
                i += 1
            continue
        # Block comment (supports nesting)
        if c == "/" and i + 1 < n and src[i + 1] == "*":
            depth = 1
            out.extend([" ", " "])
            i += 2
            while i < n and depth > 0:
                if src[i] == "/" and i + 1 < n and src[i + 1] == "*":
                    depth += 1
                    out.extend([" ", " "])
                    i += 2
                elif src[i] == "*" and i + 1 < n and src[i + 1] == "/":
                    depth -= 1
                    out.extend([" ", " "])
                    i += 2
                else:
                    out.append("\n" if src[i] == "\n" else " ")
                    i += 1
            continue
        # Raw string r#"..."# or br#"..."#
        if (c == "r" or (c == "b" and i + 1 < n and src[i + 1] == "r")) and (
            i == 0 or not (src[i - 1].isalnum() or src[i - 1] == "_")
        ):
            j = i + (2 if c == "b" else 1)
            hashes = 0
            while j < n and src[j] == "#":
                hashes += 1
                j += 1
            if j < n and src[j] == '"':
                out.extend([" "] * (j - i + 1))
                i = j + 1
                closing = '"' + ("#" * hashes)
                while i < n:
                    if src.startswith(closing, i):
                        out.extend([" "] * len(closing))
                        i += len(closing)
                        break
                    out.append("\n" if src[i] == "\n" else " ")
                    i += 1
                continue
        # Normal string "..."
        if c == '"':
            out.append(" ")
            i += 1
            while i < n:
                if src[i] == "\\" and i + 1 < n:
                    out.append(" ")
                    out.append("\n" if src[i + 1] == "\n" else " ")
                    i += 2
                elif src[i] == '"':
                    out.append(" ")
                    i += 1
                    break
                else:
                    out.append("\n" if src[i] == "\n" else " ")
                    i += 1
            continue
        # Char literal 'x' or '\n' (avoid lifetimes like 'a or 'static)
        if c == "'" and i + 2 < n:
            if src[i + 1] == "\\":
                end = src.find("'", i + 2)
                if end != -1 and end - i <= 12 and "\n" not in src[i:end]:
                    out.extend([" "] * (end - i + 1))
                    i = end + 1
                    continue
            elif src[i + 2] == "'" and src[i + 1] != "\n":
                out.extend([" ", " ", " "])
                i += 3
                continue
        out.append(c)
        i += 1
    return "".join(out)


def strip_cfg_test_blocks(cleaned: str) -> str:
    """Blank out `#[cfg(test)] mod ... { ... }` and `#[cfg(test)] fn ... { ... }` blocks,
    preserving line numbers."""
    chars = list(cleaned)
    pattern = re.compile(r"#\[cfg\(test\)\]")
    n = len(chars)
    pos = 0
    while True:
        m = pattern.search(cleaned, pos)
        if not m:
            break
        start = m.start()
        # Find the opening brace of the item attached to #[cfg(test)]
        brace = cleaned.find("{", m.end())
        semi = cleaned.find(";", m.end())
        if semi != -1 and (brace == -1 or semi < brace):
            # Single-line `#[cfg(test)] mod tests;` or `use ...;`
            for k in range(start, semi + 1):
                if chars[k] != "\n":
                    chars[k] = " "
            pos = semi + 1
            continue
        if brace == -1:
            break
        depth = 0
        i = brace
        while i < n:
            if chars[i] == "{":
                depth += 1
            elif chars[i] == "}":
                depth -= 1
                if depth == 0:
                    i += 1
                    break
            i += 1
        for k in range(start, i):
            if chars[k] != "\n":
                chars[k] = " "
        pos = i
    return "".join(chars)


def line_of(text: str, offset: int) -> int:
    return text.count("\n", 0, offset) + 1


def expand_use_tree(expr: str) -> list[str]:
    """Flatten simple Rust use statements into top-level import prefixes."""
    expr = re.sub(r"\s+", " ", expr).strip()
    if "{" not in expr:
        return [expr.split(" as ")[0].strip()]
    prefix, rest = expr.split("{", 1)
    prefix = prefix.strip().rstrip(":")
    inner = rest.rsplit("}", 1)[0]
    items: list[str] = []
    depth = 0
    buf: list[str] = []
    for ch in inner:
        if ch == "{":
            depth += 1
        elif ch == "}":
            depth -= 1
        if ch == "," and depth == 0:
            items.append("".join(buf).strip())
            buf = []
        else:
            buf.append(ch)
    if buf:
        items.append("".join(buf).strip())
    results: list[str] = []
    for item in items:
        if not item:
            continue
        item = item.split(" as ")[0].strip()
        if item == "self":
            results.append(prefix)
        elif prefix:
            results.append(f"{prefix}::{item}")
        else:
            results.append(item)
    return results


def iter_rust_files() -> list[pathlib.Path]:
    files: list[pathlib.Path] = []
    for base in (ROOT / "crates" / "editor" / "src", ROOT / "src"):
        if base.exists():
            files.extend(sorted(base.rglob("*.rs")))
    return files


def layer_of(rel: str) -> str:
    if rel.startswith("crates/editor/src/"):
        return "editor_crate"
    if rel in PURE_CORE_FILES or rel.startswith("src/control/"):
        return "pure_core"
    if rel.startswith("src/design/"):
        return "design"
    if rel == "src/text_field.rs":
        return "text_field"
    if rel.startswith("src/editor_view/"):
        return "editor_view"
    if rel.startswith("src/bin/"):
        return "cli_bin"
    return "ui_shell"


def check_imports(rel: str, layer: str, prod: str, violations: list[Violation], metrics: Metrics) -> None:
    for m in USE_STMT_RE.finditer(prod):
        ln = line_of(prod, m.start())
        imports = expand_use_tree(m.group(1))
        for imp in imports:
            root_crate = imp.split("::")[0]
            parts = imp.split("::")
            second = f"{parts[0]}::{parts[1]}" if len(parts) >= 2 else imp

            if layer == "editor_crate":
                if root_crate in {"gpui", "gpui_apple", "gpui_platform", "serde", "serde_json", "image"}:
                    violations.append(
                        Violation("import-boundary", rel, ln, f"crates/editor must stay pure (forbids `{imp}`)")
                    )
            elif layer == "pure_core":
                if root_crate in {"gpui", "gpui_apple", "gpui_platform"}:
                    metrics.boundary_debt[rel] = metrics.boundary_debt.get(rel, 0) + 1
                    violations.append(
                        Violation("import-boundary", rel, ln, f"pure core module cannot import GPUI (`{imp}`)")
                    )
                elif parts[0] == "crate" and len(parts) >= 2 and parts[1] in UI_SHELL_MODULES:
                    metrics.boundary_debt[rel] = metrics.boundary_debt.get(rel, 0) + 1
                    violations.append(
                        Violation(
                            "import-boundary",
                            rel,
                            ln,
                            f"pure core module cannot depend outward on UI module (`{imp}`)",
                        )
                    )
            elif layer == "design":
                if root_crate in DESIGN_FORBIDDEN or second in DESIGN_FORBIDDEN:
                    metrics.boundary_debt[rel] = metrics.boundary_debt.get(rel, 0) + 1
                    violations.append(
                        Violation(
                            "import-boundary",
                            rel,
                            ln,
                            f"design primitive cannot depend on domain/app module (`{imp}`)",
                        )
                    )
            elif layer == "text_field":
                if root_crate in TEXT_FIELD_FORBIDDEN or second in TEXT_FIELD_FORBIDDEN:
                    metrics.boundary_debt[rel] = metrics.boundary_debt.get(rel, 0) + 1
                    violations.append(
                        Violation(
                            "import-boundary",
                            rel,
                            ln,
                            f"text_field widget cannot depend on domain/app module (`{imp}`)",
                        )
                    )
            elif layer == "editor_view":
                if root_crate in EDITOR_VIEW_FORBIDDEN or second in EDITOR_VIEW_FORBIDDEN:
                    metrics.boundary_debt[rel] = metrics.boundary_debt.get(rel, 0) + 1
                    violations.append(
                        Violation(
                            "import-boundary",
                            rel,
                            ln,
                            f"editor_view cannot depend on shell/IO module (`{imp}`)",
                        )
                    )


def is_ui_thread_module(rel: str) -> bool:
    if rel in UI_THREAD_FILES or rel.startswith(UI_THREAD_PREFIXES):
        return True
    return rel.startswith("src/window_") and rel.endswith(".rs")


def has_allow_marker(raw_lines: list[str], line: int, marker: str) -> bool:
    """A `// <marker> <reason>` comment on the same or the preceding line, reason required."""
    for text in raw_lines[max(0, line - 2) : line]:
        idx = text.find(marker)
        if idx >= 0 and "//" in text[:idx] and text[idx + len(marker) :].strip():
            return True
    return False


def has_non_doc_justification_comment(line: str) -> bool:
    """Return True if `line` contains a non-doc `// ...` comment (excluding `///` and `//!`)."""
    idx = line.find("//")
    if idx < 0:
        return False
    after = line[idx + 2 :]
    if after.startswith(("/", "!")):
        return False
    return bool(after.strip())


def check_lint_suppressions(
    rel: str, prod: str, raw_lines: list[str], violations: list[Violation], metrics: Metrics
) -> None:
    """Ratchets dead-code/unused allows and requires non-doc justification on clippy allows."""
    for m in ALLOW_RE.finditer(prod):
        inner = m.group(2)
        ln = line_of(prod, m.start())
        if "dead_code" in inner or "unused" in inner:
            metrics.allow_dead_code[rel] = metrics.allow_dead_code.get(rel, 0) + 1
        elif "clippy::" in inner:
            # Require a non-doc `// ...` justification comment on the same or immediately preceding line.
            ctx_lines = raw_lines[max(0, ln - 2) : ln]
            if not any(has_non_doc_justification_comment(l) for l in ctx_lines):
                violations.append(
                    Violation(
                        "unjustified-clippy-allow",
                        rel,
                        ln,
                        f"`#[allow({inner})]` requires a one-line non-doc `// ...` justification comment or `#[expect(..., reason = \"...\")]`",
                    )
                )


def check_ui_thread_hygiene(
    rel: str, prod: str, raw_lines: list[str], violations: list[Violation], metrics: Metrics
) -> None:
    """Counts unannotated blocking I/O (ratcheted per file) and fails on full Editor clones."""
    if not is_ui_thread_module(rel):
        return
    blocking = 0
    for _label, rx in BLOCKING_IO_PATTERNS:
        for m in rx.finditer(prod):
            if not has_allow_marker(raw_lines, line_of(prod, m.start()), BLOCKING_IO_ALLOW):
                blocking += 1
    if blocking:
        metrics.ui_blocking_io[rel] = blocking
    for m in EDITOR_CLONE_RE.finditer(prod):
        ln = line_of(prod, m.start())
        if has_allow_marker(raw_lines, ln, EDITOR_CLONE_ALLOW):
            continue
        violations.append(
            Violation(
                "ui-editor-clone",
                rel,
                ln,
                "cloning an `Editor` copies its undo history; use `clone_without_history()` "
                f"or annotate `// {EDITOR_CLONE_ALLOW} <why>`",
            )
        )


def strip_comments_keep_strings(src: str) -> str:
    """Replace Rust comments with spaces while preserving string literals and newlines."""
    out: list[str] = []
    i = 0
    n = len(src)
    while i < n:
        c = src[i]
        if c == "/" and i + 1 < n and src[i + 1] == "/":
            while i < n and src[i] != "\n":
                out.append(" ")
                i += 1
            continue
        if c == "/" and i + 1 < n and src[i + 1] == "*":
            depth = 1
            out.extend([" ", " "])
            i += 2
            while i < n and depth > 0:
                if src[i] == "/" and i + 1 < n and src[i + 1] == "*":
                    depth += 1
                    out.extend([" ", " "])
                    i += 2
                elif src[i] == "*" and i + 1 < n and src[i + 1] == "/":
                    depth -= 1
                    out.extend([" ", " "])
                    i += 2
                else:
                    out.append("\n" if src[i] == "\n" else " ")
                    i += 1
            continue
        if c == '"':
            out.append(c)
            i += 1
            while i < n:
                if src[i] == "\\" and i + 1 < n:
                    out.append(src[i])
                    out.append(src[i + 1])
                    i += 2
                elif src[i] == '"':
                    out.append('"')
                    i += 1
                    break
                else:
                    out.append(src[i])
                    i += 1
            continue
        out.append(c)
        i += 1
    return "".join(out)


def check_macos_ffi_hygiene(
    rel: str, prod: str, prod_with_strings: str, violations: list[Violation]
) -> None:
    """Enforces main-dispatch-queue safety across all macOS AppKit / ObjC FFI callsites."""
    for m in UNSAFE_MAIN_MARKER_RE.finditer(prod):
        violations.append(
            Violation(
                "macos-ffi-unsafe-main-marker",
                rel,
                line_of(prod, m.start()),
                "`MainThreadMarker::new_unchecked` is forbidden; prove main-queue execution via `MainThreadProof::current()`",
            )
        )
    for m in DISPATCH_SYNC_RE.finditer(prod):
        violations.append(
            Violation(
                "macos-ffi-dispatch-sync",
                rel,
                line_of(prod, m.start()),
                "`dispatch_sync`/`dispatch_sync_f` is forbidden in production code (deadlock and queue-label hazard); use `dispatch_async_main`",
            )
        )
    if rel in MACOS_APPKIT_FFI_ALLOWED:
        if "MainThreadProof" not in prod:
            violations.append(
                Violation(
                    "macos-ffi-missing-proof",
                    rel,
                    1,
                    "vetted macOS AppKit FFI module must gate entries with `MainThreadProof`",
                )
            )
        if rel != "src/macos_main_thread.rs":
            for m in RAW_PTHREAD_MAIN_RE.finditer(prod):
                violations.append(
                    Violation(
                        "macos-ffi-raw-pthread-main",
                        rel,
                        line_of(prod, m.start()),
                        "use `MainThreadProof::current()` instead of raw `pthread_main_np()` (checks both main thread and `_dispatch_main_q`)",
                    )
                )
        return

    for m in RAW_OBJC_IDENT_RE.finditer(prod):
        violations.append(
            Violation(
                "macos-ffi-unvetted-appkit",
                rel,
                line_of(prod, m.start()),
                f"raw Objective-C/HIToolbox FFI (`{m.group(0)}`) is forbidden outside vetted main-queue boundary modules {sorted(MACOS_APPKIT_FFI_ALLOWED)}",
            )
        )
    for m in RAW_APPKIT_SYMBOL_RE.finditer(prod_with_strings):
        violations.append(
            Violation(
                "macos-ffi-unvetted-appkit",
                rel,
                line_of(prod_with_strings, m.start()),
                f"AppKit/HIToolbox symbol (`{m.group(0)}`) is forbidden outside vetted main-queue boundary modules {sorted(MACOS_APPKIT_FFI_ALLOWED)}",
            )
        )


def check_cargo_dependencies(violations: list[Violation]) -> None:
    editor_toml = (ROOT / "crates" / "editor" / "Cargo.toml").read_text()
    dep_section = re.split(r"^\[dependencies\]\s*$", editor_toml, flags=re.M)
    if len(dep_section) > 1:
        tail = re.split(r"^\[", dep_section[1], flags=re.M)[0]
        for line in tail.splitlines():
            s = line.strip()
            if s and not s.startswith("#"):
                violations.append(
                    Violation(
                        "dependency-rule",
                        "crates/editor/Cargo.toml",
                        1,
                        f"crates/editor must have zero runtime dependencies; found `{s}`",
                    )
                )

    root_toml = (ROOT / "Cargo.toml").read_text()
    if "fdl_core" in root_toml:
        violations.append(
            Violation(
                "dependency-rule",
                "Cargo.toml",
                1,
                "Cargo.toml must not depend on refs/quiet-md's Feishu fdl_core crate",
            )
        )

    # Check declared runtime dependencies are actually used in src/
    all_src = "\n".join(p.read_text() for p in (ROOT / "src").rglob("*.rs"))
    dep_match = re.search(r"^\[dependencies\]\s*\n(.*?)(?=^\[|\Z)", root_toml, re.M | re.S)
    if dep_match:
        for raw_line in dep_match.group(1).splitlines():
            s = raw_line.strip()
            if not s or s.startswith("#") or "=" not in s:
                continue
            crate = s.split("=", 1)[0].strip()
            ident = crate.replace("-", "_")
            # gpui_apple and gpui_platform are linked/used by gpui runtime or platform wiring
            if ident in {"gpui_apple", "gpui_platform"}:
                continue
            if not re.search(rf"\b{re.escape(ident)}\b", all_src):
                violations.append(
                    Violation(
                        "unused-dependency",
                        "Cargo.toml",
                        1,
                        f"declared dependency `{crate}` is never referenced in src/",
                    )
                )


def load_baseline() -> dict:
    if not BASELINE_PATH.exists():
        return {}
    return json.loads(BASELINE_PATH.read_text())


def collect_rustc_dead_code() -> tuple[int, dict[str, int], str]:
    toolchain = os.environ.get("PILOT_TOOLCHAIN", "1.100.1")
    cargo_rustup = pathlib.Path.home() / ".cargo" / "bin" / "rustup"
    rustup_bin = (
        str(cargo_rustup)
        if cargo_rustup.is_file() and os.access(cargo_rustup, os.X_OK)
        else "rustup"
    )
    proc = subprocess.run(
        [
            rustup_bin,
            "run",
            toolchain,
            "cargo",
            "check",
            "-p",
            "thoughtbox",
            "-p",
            "editor",
            "--lib",
            "--bins",
            "--message-format=json",
        ],
        cwd=ROOT,
        capture_output=True,
        text=True,
    )
    counts: dict[str, int] = {}
    for line in proc.stdout.splitlines():
        try:
            msg = json.loads(line)
        except json.JSONDecodeError:
            continue
        if msg.get("reason") != "compiler-message":
            continue
        inner = msg.get("message") or {}
        code = (inner.get("code") or {}).get("code")
        if code != "dead_code":
            continue
        spans = inner.get("spans") or []
        fname = next((s["file_name"] for s in spans if s.get("is_primary")), None)
        if not fname and spans:
            fname = spans[0].get("file_name")
        if not fname:
            fname = "<unknown>"
        counts[fname] = counts.get(fname, 0) + 1
    return proc.returncode, dict(sorted(counts.items())), proc.stderr


METRIC_KEYS = (
    "allow_dead_code",
    "dead_code_warnings",
    "unwrap_count",
    "expect_count",
    "panic_count",
    "silent_err_swallow",
    "open_bool_fields",
    "oversized_files",
    "boundary_debt",
    "ui_blocking_io",
)


def git_head_files(root: Path = ROOT) -> set[str]:
    """Return paths tracked at HEAD so new files cannot silently receive baseline slots."""
    proc = subprocess.run(
        ["git", "ls-tree", "-r", "--name-only", "HEAD"],
        cwd=root,
        capture_output=True,
        text=True,
    )
    if proc.returncode != 0:
        return set()
    return {line.strip() for line in proc.stdout.splitlines() if line.strip()}


def validate_baseline_slots(baseline: dict, head_files: set[str]) -> list[Violation]:
    """Reject baseline debt slots for paths not at HEAD unless listed in `approved_relocations`."""
    approved = set(baseline.get("approved_relocations", []))
    out: list[Violation] = []
    for category in METRIC_KEYS:
        slots = baseline.get(category, {})
        if not isinstance(slots, dict):
            continue
        for rel, count in sorted(slots.items()):
            if count and rel not in head_files and rel not in approved:
                out.append(
                    Violation(
                        "unapproved-baseline-slot",
                        rel,
                        1,
                        f"baseline {category}[{rel}]={count} is for a new file not at HEAD and not in `approved_relocations`",
                    )
                )
    return out


def check_baseline_update(
    old_baseline: dict,
    new_snapshot: dict,
    head_files: set[str],
    allow_increase: bool = False,
) -> list[str]:
    """Validate that `new_snapshot` does not add unapproved slots or raise debt (unless allowed)."""
    errors: list[str] = []
    for v in validate_baseline_slots(new_snapshot, head_files):
        errors.append(f"Refusing to add baseline slot: {v.message}")
    if old_baseline and not allow_increase:
        for category in METRIC_KEYS:
            cur_map = new_snapshot.get(category, {})
            old_map = old_baseline.get(category, {})
            for k, v in sorted(cur_map.items()):
                if v > old_map.get(k, 0):
                    errors.append(
                        f"Refusing to raise baseline for {category}[{k}]: {old_map.get(k, 0)} -> {v} (pass --allow-increase)"
                    )
    return errors


def main() -> int:
    parser = argparse.ArgumentParser(description="Static architecture & code-hygiene gate")
    parser.add_argument("--json", action="store_true", help="Emit JSON report on stdout")
    parser.add_argument("--strict", action="store_true", help="Ignore legacy baseline ratchet")
    parser.add_argument(
        "--dead-code-only",
        action="store_true",
        help="Run only the rustc dead_code compiler-warning ratchet via cargo check --message-format=json",
    )
    parser.add_argument(
        "--update-baseline",
        action="store_true",
        help="Write current metrics to scripts/arch_baseline.json (only shrinks unless --allow-increase)",
    )
    parser.add_argument(
        "--allow-increase",
        action="store_true",
        help="Allow --update-baseline to initialize or raise baseline entries",
    )
    args = parser.parse_args()

    baseline = {} if args.strict else load_baseline()
    head_files = git_head_files()

    if args.dead_code_only:
        rc, dc_counts, stderr = collect_rustc_dead_code()
        if rc != 0:
            print(stderr, file=sys.stderr)
            return rc
        if args.update_baseline:
            old_baseline = load_baseline()
            updated = dict(old_baseline)
            updated["dead_code_warnings"] = dc_counts
            errors = check_baseline_update(
                old_baseline, updated, head_files, allow_increase=args.allow_increase
            )
            if errors:
                for err in errors:
                    print(err, file=sys.stderr)
                return 2
            BASELINE_PATH.write_text(json.dumps(updated, indent=2, sort_keys=True) + "\n")
            print(f"Updated dead_code_warnings in {BASELINE_PATH.relative_to(ROOT)}")
            return 0
        dc_base = baseline.get("dead_code_warnings", {})
        dc_failures: list[Violation] = (
            [] if args.strict else validate_baseline_slots({"dead_code_warnings": dc_base, "approved_relocations": baseline.get("approved_relocations", [])}, head_files)
        )
        for rel, count in sorted(dc_counts.items()):
            allowed = dc_base.get(rel, 0)
            if count > allowed:
                dc_failures.append(
                    Violation(
                        "dead-code-warning",
                        rel,
                        1,
                        f"rustc dead_code warnings: found {count}, max allowed by baseline is {allowed}",
                    )
                )
        if args.json:
            print(
                json.dumps(
                    {
                        "ok": len(dc_failures) == 0,
                        "total": sum(dc_counts.values()),
                        "counts": dc_counts,
                        "failures": [v.to_dict() for v in dc_failures],
                    },
                    indent=2,
                )
            )
        elif dc_failures:
            for v in dc_failures:
                print(f"FAIL [{v.rule}] {v.path}:{v.line}: {v.message}", file=sys.stderr)
            return 1
        else:
            print(f"PASS dead_code ratchet ({sum(dc_counts.values())} legacy warnings across {len(dc_counts)} files; 0 regressions)")
        return 0 if not dc_failures else 1

    violations: list[Violation] = []
    metrics = Metrics()

    check_cargo_dependencies(violations)

    for path in iter_rust_files():
        rel = path.relative_to(ROOT).as_posix()
        raw = path.read_text()
        raw_lines = raw.splitlines()
        layer = layer_of(rel)

        cleaned = strip_comments_and_strings(raw)
        prod = strip_cfg_test_blocks(cleaned)
        prod_with_strings = strip_cfg_test_blocks(strip_comments_keep_strings(raw))

        # 1. Import boundaries
        check_imports(rel, layer, prod, violations, metrics)

        # 1b. UI-thread hygiene: no blocking I/O, no full Editor clones
        check_ui_thread_hygiene(rel, prod, raw_lines, violations, metrics)

        # 1c. macOS AppKit / ObjC main-dispatch-queue FFI hygiene
        check_macos_ffi_hygiene(rel, prod, prod_with_strings, violations)

        # 2. Module size check (ratcheted for legacy monoliths)
        total_lines = len(raw_lines)
        if total_lines > MAX_NEW_FILE_LINES:
            metrics.oversized_files[rel] = total_lines

        # 3. Dead-code & lint suppression checks
        check_lint_suppressions(rel, prod, raw_lines, violations, metrics)

        # 4. Forbidden macros in non-test production code
        for name, rx in FORBIDDEN_MACROS:
            for m in rx.finditer(prod):
                violations.append(
                    Violation("forbidden-macro", rel, line_of(prod, m.start()), f"`{name}` forbidden in production code")
                )
        if layer != "cli_bin":
            for name, rx in PRINT_MACROS:
                for m in rx.finditer(prod):
                    violations.append(
                        Violation("stdout-in-app", rel, line_of(prod, m.start()), f"`{name}` in non-CLI module")
                    )

        # 5. Panic-prone unwrap()/expect()/panic!() in production code (ratcheted; 0 in new files)
        if layer != "cli_bin":
            u_count = len(re.findall(r"\.unwrap\s*\(", prod))
            e_count = len(re.findall(r"\.expect\s*\(", prod))
            p_count = len(re.findall(r"\bpanic!\s*\(", prod))
            if u_count:
                metrics.unwrap_count[rel] = u_count
            if e_count:
                metrics.expect_count[rel] = e_count
            if p_count:
                metrics.panic_count[rel] = p_count
            s_count = len(SILENT_ERR_RE.findall(prod))
            if s_count:
                metrics.silent_err_swallow[rel] = s_count

        # 6. Boolean-soup `*_open: bool` fields anywhere in non-CLI src/
        if rel.startswith("src/") and layer != "cli_bin":
            b_matches = list(BOOL_OPEN_RE.finditer(prod))
            if b_matches:
                metrics.open_bool_fields[rel] = len(b_matches)

    old_baseline = load_baseline()
    current_snapshot = {
        "allow_dead_code": metrics.allow_dead_code,
        "approved_relocations": sorted(set(old_baseline.get("approved_relocations", []))),
        "dead_code_warnings": old_baseline.get("dead_code_warnings", {}),
        "unwrap_count": metrics.unwrap_count,
        "expect_count": metrics.expect_count,
        "panic_count": metrics.panic_count,
        "silent_err_swallow": metrics.silent_err_swallow,
        "open_bool_fields": metrics.open_bool_fields,
        "oversized_files": metrics.oversized_files,
        "boundary_debt": metrics.boundary_debt,
        "ui_blocking_io": metrics.ui_blocking_io,
    }

    if args.update_baseline:
        rc, dc_counts, stderr = collect_rustc_dead_code()
        if rc != 0:
            print(stderr, file=sys.stderr)
            return rc
        current_snapshot["dead_code_warnings"] = dc_counts
        errors = check_baseline_update(
            old_baseline, current_snapshot, head_files, allow_increase=args.allow_increase
        )
        if errors:
            for err in errors:
                print(err, file=sys.stderr)
            return 2
        BASELINE_PATH.write_text(json.dumps(current_snapshot, indent=2, sort_keys=True) + "\n")
        print(f"Updated {BASELINE_PATH.relative_to(ROOT)}")
        return 0

    if not args.strict:
        violations.extend(validate_baseline_slots(baseline, head_files))

    # Apply ratchet comparison against baseline
    # First mark ratcheted import-boundary debt if <= baseline
    seen_boundary: dict[str, int] = {}
    for v in violations:
        if v.rule == "import-boundary":
            allowed = baseline.get("boundary_debt", {}).get(v.path, 0)
            seen_boundary[v.path] = seen_boundary.get(v.path, 0) + 1
            if seen_boundary[v.path] <= allowed:
                v.ratcheted = True

    def check_ratchet(category: str, cur_map: dict[str, int], rule: str, label: str) -> None:
        base_map = baseline.get(category, {})
        for rel, count in sorted(cur_map.items()):
            allowed = base_map.get(rel, 0)
            if count > allowed:
                violations.append(
                    Violation(
                        rule,
                        rel,
                        1,
                        f"{label}: found {count}, max allowed by baseline is {allowed}",
                    )
                )

    check_ratchet("allow_dead_code", metrics.allow_dead_code, "dead-code-allow", "dead_code/unused allow attribute(s)")
    check_ratchet("unwrap_count", metrics.unwrap_count, "unwrap-in-prod", "production .unwrap() call(s)")
    check_ratchet("expect_count", metrics.expect_count, "expect-in-prod", "production .expect() call(s)")
    check_ratchet("panic_count", metrics.panic_count, "panic-in-prod", "production panic!() call(s)")
    check_ratchet(
        "silent_err_swallow",
        metrics.silent_err_swallow,
        "silent-error-swallow",
        "silent error-swallowing pattern(s) (`if let Ok(..)`, `let _ =`, `.ok();`)",
    )
    check_ratchet("open_bool_fields", metrics.open_bool_fields, "boolean-soup-state", "`*_open: bool` state field(s)")
    check_ratchet(
        "ui_blocking_io",
        metrics.ui_blocking_io,
        "ui-thread-blocking-io",
        "blocking `fs::write/read*`, `.recv()` or `thread::sleep` in a UI-thread module "
        f"(move it to `cx.background_executor().spawn(..)` or annotate `// {BLOCKING_IO_ALLOW} <why>`)",
    )
    check_ratchet("oversized_files", metrics.oversized_files, "god-module-size", f"file exceeds {MAX_NEW_FILE_LINES} lines")

    hard_failures = [v for v in violations if not v.ratcheted]
    ratcheted_items = [v for v in violations if v.ratcheted]

    if args.json:
        print(
            json.dumps(
                {
                    "ok": len(hard_failures) == 0,
                    "strict": args.strict,
                    "failures": [v.to_dict() for v in hard_failures],
                    "ratchetedDebtCount": len(ratcheted_items),
                    "metrics": current_snapshot,
                },
                indent=2,
            )
        )
    else:
        if hard_failures:
            for v in hard_failures:
                print(f"FAIL [{v.rule}] {v.path}:{v.line}: {v.message}", file=sys.stderr)
            print(
                f"\narch check failed: {len(hard_failures)} violation(s) "
                f"({len(ratcheted_items)} ratcheted legacy debt item(s))",
                file=sys.stderr,
            )
        else:
            debt_totals = {k: sum(current_snapshot[k].values()) for k in METRIC_KEYS if current_snapshot.get(k)}
            print(f"PASS arch check (0 regressions; tracked legacy debt: {debt_totals})")

    return 0 if not hard_failures else 1


if __name__ == "__main__":
    raise SystemExit(main())
