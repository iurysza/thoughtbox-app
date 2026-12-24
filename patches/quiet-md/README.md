# Quiet MD patches

`refs/quiet-md` is a gitignored checkout of [s1dashu/quiet-md](https://github.com/s1dashu/quiet-md) pinned at
`41f1538856571da948bc8f3b1d80b4611db1cf5b`. We build against its vendored Zed GPUI (`vendor/zed/crates/gpui*`).
Every edit we make to it lives here, as a patch series applied in file-name order. Nothing else about the
checkout is ours, so re-cloning it and running `./setup` gives back the exact tree we build.

| Patch | Owns |
|---|---|
| `0001-style-gpui-rustfmt-vendored-zed-gpui-crates.patch` | `rustfmt` (stable, edition 2024) over 47 vendored GPUI files. Formatting only, no behaviour change. Kept separate so the real changes below read cleanly. |
| `0002-fix-gpui-build-on-stable-Rust-map_or_default-empty-d.patch` | Stable Rust compat: `Option::map_or_default` → `map_or_else(Default::default, …)` in `gpui_macos/src/window.rs` (still feature-gated on 1.96), and drops an empty `//` line in an `animation.rs` test. |
| `0003-feat-gpui_apple-Metal-post-process-shaders-BackdropB.patch` | The Metal post-process shaders: `BackdropBlur` (frosted glass), `ScanShader` (Lab scan beam: Beam/Liquid/Prism/Comet, full-width margins, Shrink-to-Hairline), `VerticalFade` (dual-source blended scroll fades), `ThemeTransition` (private GPU snapshot + Radial Iris Bloom). Touches `scene.rs` (primitives + batching), `window.rs` (`paint_*` APIs), `platform.rs` + `gpui_macos/src/window.rs` (`capture_theme_snapshot` / `release_theme_snapshot`), `gpui_apple/{build.rs,shaders.metal,metal_renderer.rs}` (the shaders, pipelines, scratch-texture passes; `framebufferOnly(false)` always, depth-always state so post-process passes composite in order), and no-op arms in the WGPU and DirectX renderers. |
| `0004-fix-gpui_wgpu-drop-unbalanced-binding-in-the-no-op-s.patch` | Fixes the WGPU no-op arm from `0003`, which bound a name in only one alternative and so failed to compile with the Linux window backends on. |

## How it is enforced

- `./setup` clones Quiet MD if needed, checks the pinned SHA, then asks
  `scripts/check_quiet_md_patches.py --state`: `pristine` applies the series, `applied` does nothing,
  `drift` fails and lists the uncaptured paths.
- `./pilot check` (step `quiet-md-patches`, or `./pilot check --only quiet-md`) and `./pilot doctor` run the
  check: clone `refs/quiet-md` offline into a temp dir at the base, `git apply` every patch, and compare the
  result with the live working tree file by file (bytes, executable bit, symlinks, untracked non-ignored files).
  It never writes to `refs/quiet-md`.

## Changing GPUI

1. Edit `refs/quiet-md` (one worker at a time; it is shared by every worktree).
2. Capture the new delta as the next patch, on top of the existing series:

   ```sh
   tmp=$(mktemp -d)
   git clone -q --no-hardlinks --no-checkout refs/quiet-md "$tmp/q"
   git -C "$tmp/q" checkout -q --detach 41f1538856571da948bc8f3b1d80b4611db1cf5b
   git -C "$tmp/q" apply "$PWD"/patches/quiet-md/*.patch
   git -C "$tmp/q" -c user.name='iury souza' -c user.email=iurysza@gmail.com commit -qam "base + existing patches"
   rsync -a --exclude .git refs/quiet-md/ "$tmp/q/"     # bring the live edits over
   git -C "$tmp/q" add -A
   git -C "$tmp/q" -c user.name='iury souza' -c user.email=iurysza@gmail.com commit -qm "feat(gpui): <what>"
   git -C "$tmp/q" format-patch -1 --zero-commit --no-signature --full-index --start-number <N> -o "$PWD/patches/quiet-md"
   rm -rf "$tmp"
   ```

3. `./pilot check --only quiet-md` must pass, then commit the new patch.

Never `git add refs`, and never `git checkout --` / `git reset --hard` inside `refs/quiet-md`: until a patch is
committed here, the working tree is the only copy of an edit.
