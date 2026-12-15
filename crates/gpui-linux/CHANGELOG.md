# Changelog

## Unreleased: vendor zed-industries/zed 90d8514

First vendored copy, from zed-industries/zed
`90d8514059561f0e44af0a32e84e1c329cef3232` (main, 2026-10-09), the
revision `crates/gpui-macos` and `crates/gpui-windows` already track.
`src/` is verbatim; `Cargo.toml` mirrors upstream with concrete workspace
versions.

Patches:

- `0001` puts windows on an opaque visual when the X server has no DRI3,
  where Mesa's software Vulkan driver before 24.1 drops every frame
  presented to a 32-bit window.
