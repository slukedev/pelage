# Upstream

Repo: https://github.com/zed-industries/zed
Revision: `90d8514059561f0e44af0a32e84e1c329cef3232` (main, 2026-10-09)

| zed crate                    | here                                  |
| ---------------------------- | ------------------------------------- |
| `crates/gpui_platform/src`   | `src/`, verbatim plus `patches/`      |
| `crates/gpui_platform/benches` | not vendored                        |
| `crates/gpui`, `gpui_macos`, `gpui_windows`, `gpui_linux`, `gpui_wgpu`, `gpui_web` | git dependencies, same revision (the root `[patch]` swaps in `crates/gpui-macos` and `crates/gpui-windows`) |
| (none)                       | `gpui_ios`: path dependency on `crates/gpui-ios` |
| (none)                       | `gpui_android`: path dependency on `crates/gpui-android` |

The root `Cargo.toml` patches `gpui_platform` to this crate, so every
`gpui_platform` in the dependency graph, including the dev-dependency the
examples use, is this copy.

`Cargo.toml` mirrors zed's `crates/gpui_platform/Cargo.toml` with concrete
versions from zed's workspace `Cargo.toml` at the revision. It differs in
four ways: no benches (and so no `bench_metrics` or `criterion`
dev-dependencies), a macOS dev-dependency on `gpui` with `test-support` for
the `#[cfg(test)]` module, the iOS dependency `patches/0001` needs, and the
Android dependency `patches/0002` needs.

Everything that differs from upstream in `src/` lives in `patches/`, one
file per change, with provenance in the file header. On this tip that is
`0001-ios-platform.patch`: `current_platform` returns `gpui_ios::IosPlatform`
on iOS, and `0002-android-platform.patch`: it returns
`gpui_android::AndroidPlatform` on Android.

## Rolling

Roll together with `crates/gpui-macos` and `crates/gpui-windows`, to the same
revision `R` (see `crates/gpui-macos/UPSTREAM.md` for picking one).

1. Copy `crates/gpui_platform/src/*` over `src/`. Commit as
   "gpui_platform from zed-industries/zed at R, verbatim".
2. `Cargo.toml`: every `rev =` to `R`; mirror upstream's features and
   dependencies, keeping the four differences above. Commit.
3. `git apply --3way patches/*.patch`, resolve, run
   `rustfmt --edition 2024 --style-edition 2024 src/*.rs`. If a hunk has no
   target, stop and say which one; do not weaken the patch.
4. Regenerate each patch from the verbatim commit and check
   `diff -r src <zed>/crates/gpui_platform/src` is exactly the patches.
5. Update this file.
