# Contributing

## Requirements

Rust 1.97, pinned in `rust-toolchain.toml`: rustup installs it on first use with rustfmt, clippy and the iOS and Android targets. Every crate declares it as `rust-version`, so move both together. Plus:

| Platform | Needs |
|---|---|
| macOS | macOS 26 or later on Apple silicon, Xcode command line tools |
| iOS (from a Mac) | Xcode 26 or later (the iOS 26 SDK and simulators), `rustup target add aarch64-apple-ios-sim aarch64-apple-ios` |
| Android (from Linux) | The Android SDK with `platforms;android-37.2`, `build-tools;37.0.0` and `platform-tools`, NDK r30 (`ndk;30.0.16248370`) with `ANDROID_NDK_HOME` pointing at it, JDK 21, `cargo install cargo-ndk --version 4.1.2 --locked`, `rustup target add aarch64-linux-android x86_64-linux-android`; for the smoke, an emulator or device and `python3-pil` |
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

For Android, with the SDK and NDK installed:

```sh
scripts/android/build.sh android_smoke --release           # prints the APK's path
scripts/android/run.sh android_smoke <serial>
(cd android && ./gradlew :pelage:lint :pelage:testDebugUnitTest)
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
| macOS | both feature configs with clippy, formatting, unit tests, the packaging crate, pinned git sources, the probes in `probes/`, docs, zero warnings, `./scripts/surface.sh` (the public surface stays additive). Opens small windows: run it unlocked. With both iOS targets installed, also the simulator examples, the device library and clippy for the simulator; without them it prints how to add them and skips | `scripts/ios/smoke.sh gallery <udid> shots` for a change under `src/platform/ios` or `crates/gpui-ios` (launches the gallery on a booted simulator and screenshots it) |
| Linux | build, formatting, clippy, unit tests, the packaging crate, pinned git sources, docs, zero warnings, the gallery in light and dark under Xvfb. With the Android targets installed and `ANDROID_NDK_HOME` set, also clippy for `aarch64-linux-android`; with the SDK and a JDK too, the Kotlin library's unit tests and lint through the Gradle wrapper. Without them it prints what is missing and skips | `probes/linux_click.sh` after `cargo build --example linux_click`; `scripts/android/smoke.sh android_smoke <serial> shots` for a change under `src/platform/android`, `crates/gpui-android` or `android/` (with `NG_SMOKE_PAGE=controls`, `feedback` or `form` for those pages) |
| Windows (Git Bash) | build, formatting, clippy, unit tests, the packaging crate, pinned git sources, docs, zero warnings | `scripts/windows/gallery.ps1 -Exe target/release/examples/gallery.exe` and `scripts/windows/smoke.ps1 -Exe target/release/examples/fluent_gallery.exe` (they click, type and screenshot; leave the desktop alone while they run) |

CI runs all of it on the three hosts (the macOS job also screenshots the gallery in light and dark with `scripts/macos/smoke.sh`), an `ios` job on macOS (both iOS targets, clippy, docs and the simulator smoke), an `android` job on Linux (clippy for both Android targets, docs, `gpui_android`'s tests, the Kotlin library's lint, unit tests and release build, and the emulator smoke of every page), plus `cargo deny check`, `scripts/sources.sh` and Gradle wrapper validation, and actionlint and zizmor on the workflows, and uploads screenshots and logs. A change to `src/core` or `src/controls` reaches every platform: `cargo check --all-targets --target <triple>` for the others at least (`aarch64-apple-darwin`, `aarch64-apple-ios-sim`, `x86_64-pc-windows-msvc`, `x86_64-unknown-linux-gnu`, `aarch64-linux-android`). The pure iOS decisions in `src/platform/ios/plan.rs` and `rules.rs`, and the Android realizer's rules, batch format and control props, build on every host, so `cargo test --lib` runs their tests anywhere.

A change to the batch format in `src/platform/android/batch.rs` changes Kotlin's side too: regenerate the golden files and tables with `NG_WRITE_GOLDEN=1 cargo test --lib android::batch`, then run the Kotlin unit tests.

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
* On Android, every native method runs inside `gpui_android`'s guard, which aborts on a panic instead of unwinding into ART. Kotlin members Rust calls by name carry `@Keep`.
* Refactors preserve behaviour.
* Keep the public surface: `./scripts/surface.sh` fails on anything removed or changed. Platform-only setters compile everywhere and document where they are ignored.

## Vendored GPUI crates

One zed revision for everything: `gpui`, the vendored `crates/gpui-platform`, `crates/gpui-macos`, `crates/gpui-windows` and `crates/gpui-linux`, and `crates/gpui-ios`'s and `crates/gpui-android`'s zed dependencies all track the same commit. Never gpui from crates.io, never two revisions; `cargo tree -i gpui` must show one.

Each vendored crate is zed's code at that revision plus a small patch series in its `patches/`. To move to a newer gpui, move all three crates in the same change, following [crates/gpui-macos/UPSTREAM.md](crates/gpui-macos/UPSTREAM.md), [crates/gpui-windows/UPSTREAM.md](crates/gpui-windows/UPSTREAM.md) and [crates/gpui-linux/UPSTREAM.md](crates/gpui-linux/UPSTREAM.md).

## Dependencies

`cargo deny check` must pass: no known advisories, licenses from the allowlist in `deny.toml`, crates only from crates.io and the git repositories it names, and one `gpui`. A new duplicate major version is a warning; say why it is needed in the commit message. `scripts/sources.sh` must pass too: every git dependency pinned to a full commit, every zed crate at the root `Cargo.toml`'s revision.

Dependabot proposes updates weekly, a week after they are released, grouped per ecosystem. It leaves zed's crates and the `windows` crates' minor and major versions alone; those move by hand. A Gradle update needs its verification metadata regenerated, below, before it can pass.

Gradle checks every artifact it resolves, plugins included, against the sha256 sums in `android/gradle/verification-metadata.xml`, and fails the build on a missing or wrong one. After changing a version in `android/gradle/libs.versions.toml` or adding a dependency, regenerate it with the tasks CI and the build script run, so every configuration they resolve is covered:

```sh
cd android
./gradlew --no-configuration-cache --write-verification-metadata sha256 lint test assembleDebug assembleRelease
```

Gradle only adds entries; delete the ones for versions you removed. AAPT2 is resolved per host OS, so for a new AGP version also add the sums of `aapt2-<version>-osx.jar` and `aapt2-<version>-windows.jar` from Google's Maven repository next to the Linux one Gradle wrote. Review the diff before committing: every new sum should belong to a dependency you meant to add. Sources and javadoc jars, which IDEs download, are trusted without sums.

## Releases

1. Set the version in the root `Cargo.toml`, and rename `## [Unreleased]` in `CHANGELOG.md` to `## [x.y.z] - YYYY-MM-DD` above a fresh empty `## [Unreleased]`.
2. Merge that to `main`, then tag the merge commit `vx.y.z` and push the tag.
3. The `release` workflow checks the tag against `Cargo.toml` and the changelog, runs all of CI on it, builds `pelage-app` for Linux, macOS and Windows, and drafts a GitHub release with a source archive, SHA-256 sums and build provenance. Read the draft and publish it.

Anyone can check a file against its provenance with `gh attestation verify <file> --repo slukedev/pelage`. Nothing goes to crates.io; every crate is `publish = false`.

## Commits

* Conventional Commits with a lowercase imperative subject: `fix(sidebar): keep the selection after a collapse`.
* The scope is the area you changed, such as `sidebar`, `ios`, `android`, `windows`, `linux`, `gpui-macos`, `gpui-ios` or `gpui-android`.
* One concern per commit.
* No AI or tool attribution trailers.

## License

By contributing, you agree that your contributions are licensed under the MIT license in [LICENSE](LICENSE). Changes under `crates/gpui-macos`, `crates/gpui-windows`, `crates/gpui-linux`, `crates/gpui-platform`, `crates/gpui-ios` and `crates/gpui-android` are Apache-2.0, like the rest of those crates.
