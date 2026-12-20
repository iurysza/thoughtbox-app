---
description: Prerequisites, vendored GPUI setup, environment checks, macOS bundle packaging and debug builds for Thoughtbox.
---

# Building Thoughtbox from source

Thoughtbox builds on macOS 13 or later on Apple Silicon and Intel Macs. This guide covers prerequisites, fetching the vendored GPUI base, packaging `Thoughtbox.app` with `./scripts/install-app.sh` and running debug builds.

See [Vendored GPUI patch series](../patches/quiet-md/README.md) for Metal shader patch details and [Project README](../README.md) for `./pilot` checks, tests and visual verification gates.

## Requirements

Install these tools before running `./setup` or building:

- macOS 13 or later with Xcode Command Line Tools (full Xcode is not needed because `gpui_apple` enables `runtime_shaders` and compiles Metal shaders at runtime)
- Rust `1.100.1` via `rustup`, pinned in [`rust-toolchain.toml`](../rust-toolchain.toml), with the `rustfmt` and `clippy` components
- Python 3 for `./setup` and `./pilot` verification scripts
- Git and the GitHub CLI (`gh`) for `./setup` to clone the pinned GPUI base
- `oxlint` `1.95.0` for `./pilot doctor` and `./pilot check` (install it on `PATH` or warm the offline Bun cache once with `bunx oxlint@1.95.0 --version`)

Building and installing the app do not require `oxlint`.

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

`./pilot doctor` checks the pinned `rustup` toolchain (`rustfmt` and `clippy` included), `python3`, `perl` (pre-installed on macOS), `oxlint` `1.95.0` and `refs/quiet-md` patch integrity. It also checks workspace manifests, debug binary freshness and running `thoughtbox-host` processes. It exits with code `2` when a required check fails.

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
