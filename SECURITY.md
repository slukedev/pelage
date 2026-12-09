# Security

## Supported versions

| Version | Security fixes |
|---|---|
| `main` | Yes, on every platform |
| Tagged releases | The newest one, through its next release; older ones get no backports |

No release is tagged yet, so today only `main` is supported.

## Reporting a problem

Report it privately through GitHub's private vulnerability reporting: open [the advisory form](https://github.com/slukedev/pelage/security/advisories/new), or the repository's Security tab and then Report a vulnerability.

Don't open a public issue, pull request or discussion for it before a fix is out.

Include the steps to reproduce it, the OS and version (and on Linux the desktop and session type; on iOS the device or simulator; on Android the device or emulator and its API level), and the commit or release you built from.

## Response

This is a small project kept up in spare time. We answer and fix reports on a best-effort basis, with no promised response time.

## Design

What the framework does to keep an app built on it safe:

- **`unsafe` stays in platform code.** It appears only under `src/platform/` and the bindings and vendored crates in `crates/`, each block with a `SAFETY` comment. `src/core` denies `unsafe_code`.
- **DLL search is hardened on Windows.** Runtime DLLs load with `LOAD_LIBRARY_SEARCH_APPLICATION_DIR | LOAD_LIBRARY_SEARCH_SYSTEM32`, never the default search path, so a planted DLL in the working directory or `PATH` is not picked up. A missing Windows App SDK runtime is a reported error, not a crash.
- **Portal and OS input is untrusted.** Values from xdg portals, D-Bus, UISettings, AppKit, UIKit and Android's configuration are validated and clamped before use, and their absence is tolerated. On iOS an object from UIKit is checked for nil and for its class before it is used.
- **URLs open through an allowlist.** Links open only through the platform opener (NSWorkspace, `UIApplication.open`, `ShellExecuteW` with the `open` verb, the OpenURI portal, a browsable `ACTION_VIEW` intent) and only for `http`, `https` and `mailto` unless the app passes its own allowlist. No other scheme reaches the shell. On iOS the scheme UIKit parses must also match the one the allowlist passed, and on Android the one `Uri.parse` finds; Android also refuses `intent:`, `android-app:`, `file:`, `content:` and `javascript:` links whatever the allowlist says, and never sets a component from a link. Links shared through `system::share` follow the same allowlist, must parse as URLs, and are refused on every platform when their scheme is `file`, `content`, `intent`, `android-app`, `javascript`, `data` or `vbscript`, whatever the allowlist says.
- **No private API on iOS.** The iOS code uses public UIKit API only, with no private selectors and no `dlopen`, so an app built on it can go through App Review. `unsafe` there is the Objective-C boundary in `src/platform/ios` and `crates/gpui-ios`, and a Rust panic in a UIKit callback is caught there instead of unwinding into UIKit.
- **Files on iOS stay in their sandbox.** The app reaches a file outside its container only when the user picks it in the Files picker; its security scope is opened for that file alone and closed again beyond the newest 32. Bytes being saved are staged under a sanitized name in the app's `tmp`, exported as a copy and deleted.
- **The Android surface is small.** An app built on the framework exports only its launcher activity, opts into Android 16's `enforceIntentFilter`, and declares no storage permission: files come through the Storage Access Framework only. The Kotlin library declares one permission and one component, both for `pelage::system`: `POST_NOTIFICATIONS`, asked for only when the app calls `request_notification_permission` (an app that never notifies removes it with `tools:node="remove"`), and `ShareFileProvider`, which is not exported and serves only the files a share stages in `cache/pelage-share/`, by a read grant to the app the user picks. Launch extras that set the app's environment are read only in debuggable builds. The sample app keeps its data on the device: `allowBackup="false"` stops cloud backup, and its data extraction rules exclude every domain from device-to-device transfer too, which `allowBackup` alone does not on Android 12 and later. An app sets its own backup rules; the library imposes none.
- **JNI is checked on Android.** Kotlin holds each activity as a handle with a generation, never a pointer, so a stale or forged handle resolves to nothing. Every native method checks that it runs on the UI thread, and a Rust panic aborts instead of unwinding into ART. Rust and Kotlin share a protocol version, and a malformed frame batch is rejected before any of it applies.
- **Secure fields stay out of keyboards and the clipboard.** On Android a secure field offers no copy or cut and asks for a keyboard that does not learn from it.
- **The pasteboard is read only on paste.** Enabling Paste asks UIKit whether the pasteboard has text or images, which never shows iOS's paste prompt; its contents are read only when the app pastes. On Android the clipboard is read only when GPUI pastes.
- **Dependencies are checked in CI.** `cargo deny` runs on every push and pull request: known advisories, yanked crates, a license allowlist, one `gpui` version, and sources limited to crates.io, zed and the forks zed's pinned revision uses (`deny.toml`). `scripts/sources.sh` fails unless every git dependency is pinned to a full commit and every zed crate is at the one revision. Gradle verifies every artifact against a SHA-256 sum and its wrapper against Gradle's published checksums. One toolchain, `rust-toolchain.toml`, builds everything.
- **CI runs with least privilege.** Every job gets a read-only token unless it states more, checkouts never persist credentials, no workflow runs on `pull_request_target`, and every action is pinned to the full commit its version tag points to. actionlint and zizmor check the workflows on every change. actionlint and the Windows App SDK downloads are checked against pinned SHA-256 sums, and the Windows App SDK installer is used only if its Authenticode signature is valid and from Microsoft.
- **Releases carry provenance.** A release is drafted only from a version tag, after the full CI passes on it, with SHA-256 sums and a signed build provenance attestation for every file (`gh attestation verify <file> --repo slukedev/pelage`). Nothing is published to crates.io.
