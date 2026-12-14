# Changelog

Notable changes to Pelage. The format follows [Keep a Changelog](https://keepachangelog.com/en/1.1.0/). No version is released yet; this log starts after macOS, iOS, Windows and Linux were merged, and the git history has everything before it.

## [Unreleased]

### Added

- Android 12 (API 31) and later: GPUI on Vulkan with a GL fallback, interactive controls as Material 3 Expressive composables in the `android/pelage` Kotlin library, navigation with predictive back, the theme and accessibility tree mirrored into Compose ([#1](https://github.com/slukedev/pelage/pull/1)).
- `pelage::system` on every platform: notifications and their permission, the app badge, sharing, revealing a file, launch at login, keep awake, request attention, secure storage, app folders, and app and system info ([#2](https://github.com/slukedev/pelage/pull/2)).
- `pelage-app`, which reads `NativeApp.toml` and writes each platform's icons and packaging files ([#2](https://github.com/slukedev/pelage/pull/2)).
- The `app_services` example, a settings window for `pelage::system`.
- `pelage::system::open_url` and `open_url_allowing` open a link without a window, with the same scheme rules as sharing.
- `register_url_schemes` registers the app's link schemes for an unpackaged build: the registry on Windows, a hidden desktop entry and `mimeapps.list` on Linux. Universal links reach `on_activation` on macOS and iOS (`gpui_macos` patch 0010, `gpui_ios`), and `pelage-app` writes `[urls] links` as associated domains entitlements and Android App Links with `autoVerify`.
- `app_phase` and `observe_app_phase` report whether the app is active, inactive or in the background; `observe_network` calls back when the network changes. Android now reports the network state.
- `register_background_refresh`, `schedule_background_refresh` and `cancel_background_refresh`: `BGAppRefreshTask` on iOS, `NSBackgroundActivityScheduler` on macOS, WorkManager on Android. `pelage-app`'s `[background] refresh` declares the iOS task. `Capability::Lifecycle` and `Capability::BackgroundRefresh` say where they work.
- `SystemError::Locked` for a keychain, keyring or Android credential storage that opens only once the user unlocks it, and `SecureStore::for_app_variant` for a second store beside the app's own (production and development, say).
- CI: clippy on macOS, the packaging crate's tests on macOS and Windows, a macOS gallery smoke with light and dark screenshots, actionlint and zizmor for the workflows, and a check that every git dependency is pinned to a commit.
- A release workflow: a version tag runs CI, builds `pelage-app` for Linux, macOS and Windows, and drafts a GitHub release with SHA-256 sums and build provenance.
- Dependabot for GitHub Actions, Cargo and Gradle, weekly and grouped.

### Changed

- `rust-toolchain.toml` pins Rust 1.97, and every crate declares `rust-version = "1.97"`.
- Linux desktop entries the library writes leave a plain executable path unquoted in `Exec`, since `xdg-open`'s own launcher does not unquote.

### Fixed

- Android: a render thread panic aborts instead of freezing the window, the startup renderer never touches a destroyed surface, and a swapchain that keeps refusing frames is redrawn only four times.
- Android: a frame painted before an edit's handler runs no longer undoes the edit, and hidden controls stay composed, so a scroll never rebuilds them.
- An inverted stepper, level or slider range no longer crashes a TalkBack adjust.
- Windows: notifications are withdrawn by tag and group, and a share Windows never asks for still settles.
- Linux: notification posts and secure storage calls run one at a time, and reveal goes through the portal with an `O_PATH` handle.

### Security

- Shared links are parsed in core and refused for the `file`, `content`, `intent`, `android-app`, `javascript`, `data` and `vbscript` schemes on every platform.
- Large Windows secrets are written in random chunk generations with a SHA-256 check under a cross-process lock.
- `pelage-app` keeps every output directory inside its root and accepts only `#fragment` references in a Linux SVG icon.
- Android release builds log where a panic happened, never its message, and Gradle verifies every artifact against a SHA-256 sum.
- `serde_json` moves to 1.0.157, past RUSTSEC-2026-0649, RUSTSEC-2026-0650 and RUSTSEC-2026-0659.
- `cargo deny` allows git sources only from zed and the forks zed's pinned revision uses, and allows one `gpui` version.

[Unreleased]: https://github.com/slukedev/pelage/commits/main
