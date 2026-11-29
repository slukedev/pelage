# Contributing

## Requirements

Rust 1.97 or later on every platform, plus:

| Platform | Needs |
|---|---|
| macOS | macOS 26 or later on Apple silicon, Xcode command line tools |
| Windows | Windows 10 or 11 x64, Visual Studio Build Tools with the C++ workload and a Windows SDK, the [Windows App SDK 2.7 runtime](https://aka.ms/windowsappsdk/2.7/latest/windowsappruntimeinstall-x64.exe), Git Bash for the gate |
| Linux (Ubuntu package names) | `libxkbcommon-dev libxkbcommon-x11-dev libwayland-dev libvulkan-dev libx11-xcb-dev libxcb-xkb-dev libfontconfig-dev libfreetype-dev libssl-dev libzstd-dev`, and for screenshots `xvfb imagemagick xdotool dbus-x11 python3-gi mesa-vulkan-drivers` |

## Build

```sh
cargo build --release --examples
cargo build --release --examples --features private-api   # macOS only
```

Examples that need another platform or the `private-api` feature are skipped by the build.

## The gate

Before you send a change, run it on your platform:

```sh
./scripts/check.sh
```

It must end with `== VERDICT: PASS`. What it runs depends on the host:

- **macOS:** both feature configs, formatting, unit tests, the probes in `probes/`, docs, zero warnings, and `./scripts/surface.sh`, which keeps the public surface additive. It opens a few small windows, so run it in an unlocked session.
- **Linux:** the build, formatting, clippy, unit tests, docs, zero warnings, and the showcase example screenshotted under Xvfb in light and dark.
- **Windows** (from Git Bash): the build, formatting, clippy, unit tests, docs and zero warnings. The WinUI smoke runs in CI.

CI runs the gate on all three, plus `cargo deny check`. A change that touches `src/core` or `src/controls` affects every platform; check at least one other with `cargo check --target <triple>`.

`./scripts/keys.sh` and `./scripts/menubar.sh` are macOS-only and list their permission needs at the top.

## Linux screenshots

```sh
cargo build --release --example gallery
scripts/linux/smoke.sh shots                                       # shots/linux-{light,dark}.png
SHOT_APPEARANCE=dark scripts/linux/shot.sh target/release/examples/gallery shots/dark.png 3
```

`shot.sh` starts Xvfb, a private session bus and, with `SHOT_APPEARANCE`, a fake Settings portal (`scripts/linux/fake_portal.py`) that serves the color scheme, so a run is reproducible on any machine. Rendering uses lavapipe when no GPU driver is set. The app's output goes next to the image as a `.log`.

## WinUI bindings

`crates/winui` holds generated Rust bindings for the WinUI 3 types we use. To add a type or move to a new Windows App SDK, regenerate them; the script's header says what it reads:

```sh
crates/winui/regen.sh
```

Commit the regenerated sources with the change that needed them. Never edit generated files by hand.

## Code

* A comment only where the code is incomprehensible without one.
* `unsafe` only under `src/platform/` and `crates/`, each block with a `// SAFETY:` comment. `src/core` denies it.
* Refactors preserve behaviour.
* Keep the public surface: `./scripts/surface.sh` fails on anything removed or changed. Platform-only setters compile everywhere and document where they are ignored.

## Vendored GPUI crates

One zed revision for everything: `gpui`, `gpui_platform`, and the vendored `crates/gpui-macos` and `crates/gpui-windows` all track the same commit. Never gpui from crates.io, never two revisions; `cargo tree -i gpui` must show one.

Each vendored crate is zed's code at that revision plus a small patch series in its `patches/`. To move to a newer gpui, move both crates in the same change, following [crates/gpui-macos/UPSTREAM.md](crates/gpui-macos/UPSTREAM.md) and [crates/gpui-windows/UPSTREAM.md](crates/gpui-windows/UPSTREAM.md).

## Dependencies

`cargo deny check` must pass: no known advisories, licenses from the allowlist in `deny.toml`, crates only from crates.io and the allowed git organizations. A new duplicate major version is a warning; say why it is needed in the commit message.

## Commits

* Conventional Commits with a lowercase imperative subject: `fix(sidebar): keep the selection after a collapse`.
* The scope is the area you changed, such as `sidebar`, `windows`, `linux` or `gpui-macos`.
* One concern per commit.
* No AI or tool attribution trailers.

## License

By contributing, you agree that your contributions are licensed under the MIT license in [LICENSE](LICENSE). Changes under `crates/gpui-macos` and `crates/gpui-windows` are Apache-2.0, like the rest of those crates.
