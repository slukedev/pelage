# gpui_macos

The macOS platform crate of GPUI, vendored from zed-industries/zed at revision `90d8514059561f0e44af0a32e84e1c329cef3232`.
`src/` is upstream's `crates/gpui_macos/src`; `patches/` holds every difference, one file per change.
`UPSTREAM.md` explains the layout and how to move to a newer revision.
Licensed under Apache-2.0 (`LICENSE-APACHE`).

## Drops

A drop reaches the app as `ExternalPaths`, in this order of preference: Finder's file list, files a
drag source promised (written into a fresh temporary directory, under names checked to stay in
it), a `public.file-url`, an `http`/`https` URL, then PNG or TIFF data written to a temporary file.
The URL is the one entry that is not a path: gpui has no other place for it, so it arrives as a
`PathBuf` holding the URL text. Check for an `http://` or `https://` prefix before treating an
entry as a file, and never open or stat a URL entry as one.

`GPUI_LAUNCH_TRACE` (`1` for stderr, or a file to append to) is read in debug builds, and in
release builds only with the `launch-trace` feature.
