# Changelog

## Unreleased: vendor zed-industries/zed 90d8514

First vendored copy, from zed-industries/zed
`90d8514059561f0e44af0a32e84e1c329cef3232` (main, 2026-10-09), the
revision `crates/gpui-macos` already tracks. `src/` and `build.rs` are
verbatim; `Cargo.toml` mirrors upstream with concrete workspace versions.

Patches:

- `0001` composites child windows above GPUI's content.
- `0002` adds a message filter that runs before TranslateMessage and
  DispatchMessage.
- `0003` loads GPU vendor libraries from the application and System32
  folders only, never the default search path.
