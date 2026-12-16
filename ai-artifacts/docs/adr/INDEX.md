---
description: Index of Thoughtbox architecture decision records grouped by status.
---

# Architecture decision records

These records capture durable, hard-to-reverse technical decisions evidenced in the Thoughtbox codebase.

## Active

| ADR | Area | Summary |
|---|---|---|
| [0001](0001-pure-zero-dependency-editor-crate.md) | Core model | Keep the `editor` crate zero-dependency, I/O-free and UTF-8 offset based internally. |
| [0002](0002-main-dispatch-queue-proof-for-appkit-ffi.md) | macOS FFI | Require a runtime `MainThreadProof` verifying `_dispatch_main_q` for all AppKit and HIToolbox calls. |
| [0003](0003-vendored-gpui-patch-series-and-runtime-shaders.md) | Rendering | Maintain custom Metal shaders as a verified patch series over pinned vendored GPUI compiled at runtime. |
| [0004](0004-hybrid-ai-transport-without-http-crate-stack.md) | AI transport | Use `/usr/bin/curl` over stdin for HTTPS and raw `TcpStream` for local HTTP instead of an HTTP client crate stack. |
