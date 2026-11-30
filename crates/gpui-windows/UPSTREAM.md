# Upstream

Repo: https://github.com/zed-industries/zed
Revision: `90d8514059561f0e44af0a32e84e1c329cef3232` (main, 2026-10-09)

| zed crate                    | here                                     |
| ---------------------------- | ---------------------------------------- |
| `crates/gpui_windows/src`    | `src/`, verbatim plus `patches/`         |
| `crates/gpui_windows/build.rs` | `build.rs`, verbatim                   |
| `crates/gpui`                | git dependency, same revision            |
| `crates/collections`         | git dependency, same revision            |
| `crates/gpui_util`           | git dependency, same revision            |
| `crates/scheduler`           | git dependency, same revision            |

This revision is the one `crates/gpui-macos` vendors. Sources and every
`rev =` in `Cargo.toml` use it. Never mix revisions, and never use the
crates.io `gpui` release. The root `Cargo.toml` routes zed's
`gpui_windows` here with `[patch."https://github.com/zed-industries/zed"]`.

`Cargo.toml` mirrors upstream's `crates/gpui_windows/Cargo.toml` with
concrete versions from zed's workspace `Cargo.toml` at the revision. The
`windows` feature list is the workspace's list plus the crate's own.

Everything that differs from upstream lives in `patches/`, one file per
change, with the reason in the file header. On this tip that is `0001`
and `0002`. `CHANGELOG.md` records each roll.

## Rolling

Move this crate and `crates/gpui-macos` together, to the same revision `R`.

1. Copy `crates/gpui_windows/src/*` and `build.rs` over `src/` and
   `build.rs`, deleting files upstream removed. Commit as
   "gpui_windows from zed-industries/zed at R, verbatim".
2. `Cargo.toml`: every `rev =` to `R`; mirror upstream's manifest with
   versions from zed's workspace `Cargo.toml` at `R`. Commit.
3. `git apply --3way patches/*.patch` from this directory, resolve, run
   `rustfmt --edition 2024 --style-edition 2024 src/*.rs`. Commit per
   patch. If a hunk has no target, stop and say which one.
4. Regenerate each patch file from `git diff <verbatim commit> <patch commit>
   -- .` (paths relative to this directory, as `src/...`), and check that
   `diff -r src <zed>/crates/gpui_windows/src` is exactly the patches.
5. Update this file and `CHANGELOG.md`.

On Linux, `cargo check --target x86_64-pc-windows-msvc -p gpui_windows`
type-checks the crate. Debug builds use runtime shader compilation;
`build.rs` only runs `fxc.exe` for release builds on a Windows host.
Behavior needs a Windows machine.
