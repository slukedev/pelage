# Security

## Supported versions

Only the latest commit on `main` gets fixes, on every platform.

## Reporting a problem

Report security problems privately through GitHub: on [slukedev/NativeGPUI](https://github.com/slukedev/NativeGPUI), open the Security tab and click Report a vulnerability.

Please don't open a public issue for a security problem; give us a chance to fix it before it's public.

Include the steps to reproduce it, the OS and version (and on Linux the desktop and session type), and the commit you built from.

## Response

This is a small project kept up in spare time. We answer and fix reports on a best-effort basis, with no promised response time.

## Design

What the framework does to keep an app built on it safe:

- **`unsafe` stays in platform code.** It appears only under `src/platform/` and the bindings and vendored crates in `crates/`, each block with a `SAFETY` comment. `src/core` denies `unsafe_code`.
- **DLL search is hardened on Windows.** Runtime DLLs load with `LOAD_LIBRARY_SEARCH_APPLICATION_DIR | LOAD_LIBRARY_SEARCH_SYSTEM32`, never the default search path, so a planted DLL in the working directory or `PATH` is not picked up. A missing Windows App SDK runtime is a reported error, not a crash.
- **Portal and OS input is untrusted.** Values from xdg portals, D-Bus, UISettings and AppKit are validated and clamped before use, and their absence is tolerated.
- **URLs open through an allowlist.** Links open only through the platform opener (NSWorkspace, `ShellExecuteW` with the `open` verb, the OpenURI portal) and only for `http`, `https` and `mailto` unless the app passes its own allowlist. No other scheme reaches the shell.
- **Dependencies are checked in CI.** `cargo deny` runs on every push and pull request: known advisories, yanked crates, a license allowlist and allowed sources (`deny.toml`).
- **CI runs with least privilege.** Workflows get a read-only token, never persist checkout credentials, never run `pull_request_target`, and pin third-party actions to a commit. The Windows App SDK installer is used only if its Authenticode signature is valid and from Microsoft.
