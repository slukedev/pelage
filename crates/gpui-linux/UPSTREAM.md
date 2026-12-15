# Upstream

Repo: https://github.com/zed-industries/zed
Revision: `90d8514059561f0e44af0a32e84e1c329cef3232` (main, 2026-10-09)

| zed crate                  | here                             |
| -------------------------- | -------------------------------- |
| `crates/gpui_linux/src`    | `src/`, verbatim plus `patches/` |
| `crates/gpui`              | git dependency, same revision    |
| `crates/gpui_wgpu`         | git dependency, same revision    |
| `crates/gpui_util`         | git dependency, same revision    |
| `crates/collections`       | git dependency, same revision    |
| `crates/http_client`       | git dependency, same revision    |

This revision is the one `crates/gpui-macos` and `crates/gpui-windows`
vendor. Sources and every `rev =` in `Cargo.toml` use it. Never mix
revisions, and never use the crates.io `gpui` release. The root
`Cargo.toml` routes zed's `gpui_linux` here with
`[patch."https://github.com/zed-industries/zed"]`.

`Cargo.toml` mirrors upstream's `crates/gpui_linux/Cargo.toml` with
concrete versions and features from zed's workspace `Cargo.toml` at the
revision, and zed's workspace lints.

Everything that differs from upstream lives in `patches/`, one file per
change, with the reason in the file header. On this tip that is `0001`.
`CHANGELOG.md` records each roll.

## Rolling

Move this crate with `crates/gpui-macos` and `crates/gpui-windows`, to the
same revision `R`.

1. Copy `crates/gpui_linux/src/*` over `src/`, deleting files upstream
   removed. Commit as "gpui_linux from zed-industries/zed at R, verbatim".
2. `Cargo.toml`: every `rev =` to `R`; mirror upstream's manifest with
   versions from zed's workspace `Cargo.toml` at `R`. Commit.
3. `git apply --3way patches/*.patch` from this directory, resolve, run
   `rustfmt --edition 2024 --style-edition 2024` on the files they touch.
   Commit per patch. If a hunk has no target, stop and say which one, and
   check whether upstream fixed the problem itself.
4. Regenerate each patch file from `git diff <verbatim commit> <patch commit>
   -- .` (paths relative to this directory, as `src/...`), and check that
   `diff -r src <zed>/crates/gpui_linux/src` is exactly the patches.
5. Update this file and `CHANGELOG.md`.

`scripts/linux/smoke.sh` exercises the X11 path under Xvfb, which has no
DRI3, so it runs patch `0001`'s branch on every CI run.
