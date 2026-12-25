---
description: Prerequisites, vendored GPUI setup, environment checks, macOS and Linux packaging and debug builds for Thoughtbox.
---

# Building Thoughtbox from source

Thoughtbox builds on macOS 13 or later on Apple Silicon and Intel Macs, and on Linux ([Build on Linux](#build-on-linux)). This guide covers prerequisites, fetching the vendored GPUI base, packaging `Thoughtbox.app` with `./scripts/install-app.sh` and running debug builds.

See [Vendored GPUI patch series](../patches/quiet-md/README.md) for Metal shader patch details and [Project README](../README.md) for `./pilot` checks, tests and visual verification gates.

## Requirements

Install these tools before running `./setup` or building:

- On macOS: macOS 13 or later with Xcode Command Line Tools (full Xcode is not needed because `gpui_apple` enables `runtime_shaders` and compiles Metal shaders at runtime)
- Rust `1.100.1` via `rustup`, pinned in [`rust-toolchain.toml`](../rust-toolchain.toml), with the `rustfmt` and `clippy` components
- Python 3 for `./setup` and `./pilot` verification scripts
- Git and the GitHub CLI (`gh`) for `./setup` to clone the pinned GPUI base

## Clone and set up vendored GPUI

1. Clone [iurysza/thoughtbox-app](https://github.com/iurysza/thoughtbox-app) and enter the repository directory.
2. Fetch the pinned vendored GPUI checkout into `refs/quiet-md` and apply the patch series with [`./setup`](../setup).
3. Verify your toolchain, `refs/quiet-md` patches and local prerequisites with [`./pilot`](../pilot) `doctor`.

```sh
./setup
env -u RUSTUP_TOOLCHAIN ./pilot doctor
```

`./setup` clones `s1dashu/quiet-md` at the pinned revision, checks its state and applies `patches/quiet-md/*.patch`. You can re-run `./setup` safely. It skips an already patched checkout and fails loudly if `refs/quiet-md` has uncaptured edits. For patch maintenance, see [Vendored GPUI patch series](../patches/quiet-md/README.md).

Always prefix `./pilot`, `./scripts/install-app.sh` and `cargo` commands with `env -u RUSTUP_TOOLCHAIN` so an inherited shell variable does not override `rust-toolchain.toml`. `./pilot` defaults to Rust `1.100.1` and accepts `PILOT_TOOLCHAIN` if you need to override the toolchain name.

`./pilot doctor` checks the pinned `rustup` toolchain (`rustfmt` and `clippy` included), `python3`, `perl` (pre-installed on macOS) and `refs/quiet-md` patch integrity. It also checks workspace manifests, debug binary freshness and running `thoughtbox-host` processes. It exits with code `2` when a required check fails.

## Install the macOS app bundle and CLI

Build and install `Thoughtbox.app` and the `thoughtbox` CLI with [`./scripts/install-app.sh`](../scripts/install-app.sh):

```sh
env -u RUSTUP_TOOLCHAIN ./scripts/install-app.sh
```

By default, the installer runs these steps:

- builds `thoughtbox-app` and `thoughtbox` through `./pilot build --dist` using Cargo's `dist` profile (fat LTO, single codegen unit and stripped symbols)
- packages `~/Applications/Thoughtbox.app` with `Contents/MacOS/Thoughtbox`, `Contents/SharedSupport/bin/thoughtbox`, `AppIcon.icns`, bundled fonts and a generated `Info.plist`
- ad-hoc signs the bundle with `codesign` and registers it with Launch Services
- symlinks `~/.local/bin/thoughtbox` to the bundled CLI and removes stale `writeon` symlinks pointing into older bundles
- warns if an older `Thoughtbox.app` process is still running so you know to relaunch it

Pass `--fast` (or `--release`) for quicker local installs using Cargo's `release` profile (thin LTO instead of fat LTO):

```sh
env -u RUSTUP_TOOLCHAIN ./scripts/install-app.sh --fast
```

| Option | Effect |
|---|---|
| `--dist` | Select Cargo's `dist` profile (default: fat LTO, single codegen unit). |
| `--fast`, `--release` | Build with Cargo's `release` profile (thin LTO) for quicker local installs. |
| `--cli-dir DIR` | Place the `thoughtbox` symlink in `DIR` instead of `~/.local/bin` (also configurable via `THOUGHTBOX_CLI_DIR`). |
| `--no-cli` | Install the app bundle without creating a CLI symlink. |
| `DEST` | Positional path for the `.app` bundle instead of `~/Applications/Thoughtbox.app`. |

## Build on Linux

CI builds on Ubuntu 24.04 for x86_64, and releases also build for arm64. Install the system packages, then set up and run as on macOS:

```sh
./scripts/linux-deps.sh
./setup
env -u RUSTUP_TOOLCHAIN cargo run --bin thoughtbox-app
```

On other distributions, install the development packages for fontconfig, freetype, wayland, xkbcommon, xkbcommon-x11, x11-xcb and xcb, plus a C toolchain and `pkg-config`. Running the app needs a Vulkan driver.

| Script | What it does |
|---|---|
| `./scripts/package-linux.sh` | Builds with the `dist` profile and writes a `.tar.gz` and, where `dpkg` exists, a `.deb` to `dist/`. |
| `./scripts/smoke-linux.sh` | Opens the debug app on a virtual X11 display and checks for its window and control socket. Install its packages with `./scripts/linux-deps.sh --smoke`. |
| `python3 scripts/test_install.py` | Tests packaging and the Linux path of `install.sh` with stand-in binaries. Also runs on macOS. |

Pushing a `v*` tag runs `.github/workflows/release-linux.yml`, which builds both architectures and waits up to an hour for `scripts/release.sh --publish` to create the release. It then adds the packages and `SHA256SUMS-linux.txt`.

Platform differences live in `src/platform.rs` (wording and conventions), `src/platform_input.rs` (Ctrl for Cmd), `src/app_paths.rs` (directories), `src/secret_store.rs` (API keys), `src/gpu_fx.rs` (stand-ins for the Metal effects) and `src/window_frame.rs` (title bar where the compositor draws none). Test builds use macOS conventions on both systems, so the Linux side of each is tested through functions that take the platform as an argument. The visual goldens and `tests/smoke.rs` need Metal and run on macOS only.

## Debug builds and running directly

Build all four workspace binaries (`thoughtbox-app`, `thoughtbox`, `thoughtbox-host` and `pixel_diff`) in `target/debug/` with Cargo's `dev` profile (`debug = 0` for faster rebuilds):

```sh
env -u RUSTUP_TOOLCHAIN ./pilot build
```

Pass `--bin thoughtbox-app` (or `--bin thoughtbox`) to compile a single binary. Launch the debug app directly after building, or compile and run it in one step:

```sh
./target/debug/thoughtbox-app

# Or build and launch directly with Cargo
env -u RUSTUP_TOOLCHAIN cargo +1.100.1 run --bin thoughtbox-app
```

For static checks, unit tests, headless GPUI suites and offscreen visual goldens, see the Development section of [Project README](../README.md) and [System architecture](ARCHITECTURE.md).
