# Contributing

## Requirements

Rust 1.97 or later on every platform, plus:

| Platform | Needs |
|---|---|
| macOS | macOS 26 or later on Apple silicon, Xcode command line tools |
| iOS (from a Mac) | Xcode 26 or later (the iOS 26 SDK and simulators), `rustup target add aarch64-apple-ios-sim aarch64-apple-ios` |
| Windows | Windows 10 or 11 x64, Visual Studio Build Tools with the C++ workload and a Windows SDK, the [Windows App SDK 2.7 runtime](https://aka.ms/windowsappsdk/2.7/latest/windowsappruntimeinstall-x64.exe), Git Bash for the gate |
| Linux (Ubuntu package names) | `libxkbcommon-dev libxkbcommon-x11-dev libwayland-dev libvulkan-dev libx11-xcb-dev libxcb-xkb-dev libfontconfig-dev libfreetype-dev libssl-dev libzstd-dev`, and for screenshots `xvfb imagemagick xdotool dbus-x11 python3-gi mesa-vulkan-drivers` |

## Build

```sh
cargo build --release --examples
cargo build --release --examples --features private-api   # macOS only
```

For iOS, from a Mac:

```sh
IPHONEOS_DEPLOYMENT_TARGET=26.0 cargo build --release --target aarch64-apple-ios-sim --examples
scripts/ios/run.sh gallery <simulator udid>
```

Examples that need another platform or the `private-api` feature are skipped by the build.

## The gate

Before you send a change, run it on your platform:

```sh
./scripts/check.sh
```

It must end with `== VERDICT: PASS`. Per host:

| Host | `check.sh` runs | Also run |
|---|---|---|
| macOS | both feature configs, formatting, unit tests, the probes in `probes/`, docs, zero warnings, `./scripts/surface.sh` (the public surface stays additive). Opens small windows: run it unlocked. With both iOS targets installed, also the simulator examples, the device library and clippy for the simulator; without them it prints how to add them and skips | `scripts/ios/smoke.sh gallery <udid> shots` for a change under `src/platform/ios` or `crates/gpui-ios` (launches the gallery on a booted simulator and screenshots it) |
| Linux | build, formatting, clippy, unit tests, docs, zero warnings, the gallery in light and dark under Xvfb | `probes/linux_click.sh` after `cargo build --example linux_click` |
| Windows (Git Bash) | build, formatting, clippy, unit tests, docs, zero warnings | `scripts/windows/gallery.ps1 -Exe target/release/examples/gallery.exe` and `scripts/windows/smoke.ps1 -Exe target/release/examples/fluent_gallery.exe` (they click, type and screenshot; leave the desktop alone while they run) |

CI runs all of it on the three hosts, an `ios` job on macOS (both iOS targets, clippy, docs and the simulator smoke), plus `cargo deny check`, and uploads screenshots and logs. A change to `src/core` or `src/controls` reaches every platform: `cargo check --all-targets --target <triple>` for the others at least (`aarch64-apple-darwin`, `aarch64-apple-ios-sim`, `x86_64-pc-windows-msvc`, `x86_64-unknown-linux-gnu`). The pure iOS decisions in `src/platform/ios/plan.rs` and `rules.rs` build on every host, so `cargo test --lib` runs their tests anywhere.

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
* On iOS, public API only, and no Rust panic unwinds into UIKit: wrap a callback that runs app code in `guarded`.
* Refactors preserve behaviour.
* Keep the public surface: `./scripts/surface.sh` fails on anything removed or changed. Platform-only setters compile everywhere and document where they are ignored.

## Vendored GPUI crates

One zed revision for everything: `gpui`, the vendored `crates/gpui-platform`, `crates/gpui-macos` and `crates/gpui-windows`, and `crates/gpui-ios`'s zed dependencies all track the same commit. Never gpui from crates.io, never two revisions; `cargo tree -i gpui` must show one.

Each vendored crate is zed's code at that revision plus a small patch series in its `patches/`. To move to a newer gpui, move both crates in the same change, following [crates/gpui-macos/UPSTREAM.md](crates/gpui-macos/UPSTREAM.md) and [crates/gpui-windows/UPSTREAM.md](crates/gpui-windows/UPSTREAM.md).

## Dependencies

`cargo deny check` must pass: no known advisories, licenses from the allowlist in `deny.toml`, crates only from crates.io and the allowed git organizations. A new duplicate major version is a warning; say why it is needed in the commit message.

## Commits

* Conventional Commits with a lowercase imperative subject: `fix(sidebar): keep the selection after a collapse`.
* The scope is the area you changed, such as `sidebar`, `ios`, `windows`, `linux`, `gpui-macos` or `gpui-ios`.
* One concern per commit.
* No AI or tool attribution trailers.

## License

By contributing, you agree that your contributions are licensed under the MIT license in [LICENSE](LICENSE). Changes under `crates/gpui-macos`, `crates/gpui-windows`, `crates/gpui-platform` and `crates/gpui-ios` are Apache-2.0, like the rest of those crates.
