//! File dialogs, links and the screen colour picker: one set of calls on every platform.
//!
//! Each returns a [`Task`] that settles off the UI thread, so the window keeps drawing while a
//! dialog is up. A cancelled dialog is an empty result, never an error.
//!
//! - macOS: `NSOpenPanel` and `NSSavePanel`; links through `NSWorkspace`.
//! - Windows: `IFileOpenDialog` and `IFileSaveDialog` on a dedicated STA thread, owned by the
//!   window; links through the shell.
//! - Linux: the FileChooser, OpenURI and Screenshot portals, parented to the window on X11.
//!
//! Links open only when their scheme is allowed: `http`, `https` and `mailto`, or the app's own
//! list through [`open_url_allowing`].

use std::path::PathBuf;

use gpui::{App, Hsla, Task, Window};

pub use crate::core::dialogs::{
    DialogError, FileFilter, OPENABLE_SCHEMES, OpenOptions, SaveOptions, openable_scheme,
};

#[cfg(target_os = "linux")]
use crate::platform::linux::dialogs as imp;
#[cfg(any(target_os = "macos", target_os = "windows", target_os = "ios"))]
use crate::platform::shell_dialogs as imp;

/// The chosen files or folders; empty when the user cancels.
pub fn open_files(
    window: &Window,
    cx: &App,
    options: OpenOptions,
) -> Task<Result<Vec<PathBuf>, DialogError>> {
    imp::open_files(window, cx, options)
}

/// The path to save to, or `None` when the user cancels.
pub fn save_file(
    window: &Window,
    cx: &App,
    options: SaveOptions,
) -> Task<Result<Option<PathBuf>, DialogError>> {
    imp::save_file(window, cx, options)
}

/// Opens an `http`, `https` or `mailto` link in the user's handler for it.
pub fn open_url(window: &Window, cx: &App, url: &str) -> Task<Result<(), DialogError>> {
    open_url_allowing(window, cx, url, &OPENABLE_SCHEMES)
}

/// As [`open_url`], with the app's own list of schemes it may open.
pub fn open_url_allowing(
    window: &Window,
    cx: &App,
    url: &str,
    schemes: &[&str],
) -> Task<Result<(), DialogError>> {
    if openable_scheme(url, schemes).is_none() {
        return Task::ready(Err(DialogError::Refused(format!(
            "{url:?} is not a link the app may open"
        ))));
    }
    imp::open_url(window, cx, url.trim())
}

/// A colour the user picks from anywhere on screen; `None` when they cancel. Linux only, through
/// the Screenshot portal; macOS and Windows answer `None` at once, their colour wells having a
/// picker of their own.
pub fn pick_color(window: &Window, cx: &App) -> Task<Result<Option<Hsla>, DialogError>> {
    imp::pick_color(window, cx)
}
