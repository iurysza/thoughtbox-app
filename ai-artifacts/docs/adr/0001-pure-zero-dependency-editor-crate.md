---
status: accepted
---

# Pure zero-dependency editor crate with UTF-8 offsets

The `editor` crate implements the Thoughtbox document model, three-layer Alternatives, structural-sharing undo history, Vim state machine, Markdown/HTML paste parsers, file serialization and Review anchor remapping with zero external Cargo dependencies and zero file or UI I/O. Internally, all document offsets are UTF-8 byte offsets into visible text, converting to UTF-16 code units only at the Review wire and anchor boundary.

## Considered options

- Coupling the document model directly to GPUI entities and external Markdown, JSON and Unicode crates.
- Isolating the document model in a standalone zero-dependency crate shared by the desktop app and headless control binaries.

## Consequences

- The desktop app, the `thoughtbox-host` binary, property tests and multi-seed Vim/Alternatives fuzzers all drive the exact same model without launching a window or touching disk.
- Static architecture checks forbid adding runtime dependencies or GPUI imports to `editor`, preventing UI concerns from leaking inward.
- The crate maintains its own lightweight JSON parser, HTML/Markdown paste parsers and grapheme boundary logic instead of delegating to external crates, trading small built-in implementations for minimal compile times and strict hermeticity.
- Review anchors convert UTF-16 offsets at the boundary so files and JSON-RPC payloads remain compatible with the `thoughtbox` CLI and UTF-16 anchor hashes.
