---
status: accepted
---

# Vendored GPUI patch series with runtime Metal shaders

Thoughtbox builds against a pinned checkout of Quiet MD's vendored Zed GPUI crates, applying custom Metal post-process shaders (`BackdropBlur`, `ScanShader`, `VerticalFade` and `ThemeTransition`) and stable-Rust compatibility fixes as an ordered patch series under `patches/quiet-md/`. The `gpui_apple` dependency enables `runtime_shaders` so Metal shaders compile at runtime, while process startup warms the Metal device, shader library and render pipelines on a background thread.

## Considered options

- Committing the entire vendored GPUI tree directly into the Thoughtbox repository and requiring full Xcode's offline `metal` compiler.
- Tracking only the minimal patch series over a pinned base commit and compiling Metal shaders at runtime with parallel startup warm-up.

## Consequences

- Developers and CI environments with Xcode Command Line Tools only (without full Xcode) can build and verify Thoughtbox locally.
- `./pilot check` verifies byte-for-byte that the local `refs/quiet-md` checkout matches the pinned base commit plus `patches/quiet-md/`, preventing untracked local drift.
- Running Metal library and pipeline compilation on a background thread at process entry overlaps it with main-thread AppKit and input-source initialization so opening the first window hits in-process Metal caches.
- Only one developer or worker can edit the shared `refs/quiet-md` checkout at a time until changes are exported as a new numbered patch.
