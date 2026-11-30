# Security

## Supported versions

Only the latest commit on `main` gets fixes, on every platform.

## Reporting a problem

Report security problems privately through GitHub: on [slukedev/NativeGPUI](https://github.com/slukedev/NativeGPUI), open the Security tab and click Report a vulnerability.

Please don't open a public issue for a security problem; give us a chance to fix it before it's public.

Include the steps to reproduce it, the OS and version (and on Linux the desktop and session type; on iOS the device or simulator), and the commit you built from.

## Response

This is a small project kept up in spare time. We answer and fix reports on a best-effort basis, with no promised response time.

## Design

What the framework does to keep an app built on it safe:

- **`unsafe` stays in platform code.** It appears only under `src/platform/` and the bindings and vendored crates in `crates/`, each block with a `SAFETY` comment. `src/core` denies `unsafe_code`.
- **DLL search is hardened on Windows.** Runtime DLLs load with `LOAD_LIBRARY_SEARCH_APPLICATION_DIR | LOAD_LIBRARY_SEARCH_SYSTEM32`, never the default search path, so a planted DLL in the working directory or `PATH` is not picked up. A missing Windows App SDK runtime is a reported error, not a crash.
- **Portal and OS input is untrusted.** Values from xdg portals, D-Bus, UISettings, AppKit and UIKit are validated and clamped before use, and their absence is tolerated. On iOS an object from UIKit is checked for nil and for its class before it is used.
- **URLs open through an allowlist.** Links open only through the platform opener (NSWorkspace, `UIApplication.open`, `ShellExecuteW` with the `open` verb, the OpenURI portal) and only for `http`, `https` and `mailto` unless the app passes its own allowlist. No other scheme reaches the shell. On iOS the scheme UIKit parses must also match the one the allowlist passed.
- **No private API on iOS.** The iOS code uses public UIKit API only, with no private selectors and no `dlopen`, so an app built on it can go through App Review. `unsafe` there is the Objective-C boundary in `src/platform/ios` and `crates/gpui-ios`, and a Rust panic in a UIKit callback is caught there instead of unwinding into UIKit.
- **Files on iOS stay in their sandbox.** The app reaches a file outside its container only when the user picks it in the Files picker; its security scope is opened for that file alone and closed again beyond the newest 32. Bytes being saved are staged under a sanitized name in the app's `tmp`, exported as a copy and deleted.
- **The pasteboard is read only on paste.** Enabling Paste asks UIKit whether the pasteboard has text or images, which never shows iOS's paste prompt; its contents are read only when the app pastes.
- **Dependencies are checked in CI.** `cargo deny` runs on every push and pull request: known advisories, yanked crates, a license allowlist and allowed sources (`deny.toml`).
- **CI runs with least privilege.** Workflows get a read-only token, never persist checkout credentials, never run `pull_request_target`, and pin third-party actions to a commit. The Windows App SDK installer is used only if its Authenticode signature is valid and from Microsoft.
