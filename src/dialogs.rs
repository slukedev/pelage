//! File dialogs, links and the screen colour picker: one set of calls on every platform.
//!
//! Each returns a [`Task`] that settles off the UI thread, so the window keeps drawing while a
//! dialog is up. A cancelled dialog is an empty result, never an error.
//!
//! - macOS: `NSOpenPanel` and `NSSavePanel`; links through `NSWorkspace`.
//! - Windows: `IFileOpenDialog` and `IFileSaveDialog` on a dedicated STA thread, owned by the
//!   window; links through the shell.
//! - Linux: the FileChooser, OpenURI and Screenshot portals, parented to the window on X11.
//! - iOS: the Files picker, which keeps a picked file's security scope open for the app; links
//!   through `UIApplication`; the system colour picker.
//! - Android: the Storage Access Framework pickers, no storage permission asked for. A picked
//!   document comes back as `/proc/self/fd/<n>`, its descriptor opened through `ContentResolver`
//!   and kept open for the newest 32 picks; folders answer [`DialogError::Unavailable`]. Links
//!   open in a Custom Tab, never `intent:`, `file:`, `content:` or `javascript:` links whatever
//!   the list says; `pick_color` shows a Material colour sheet.
//!
//! Links open only when their scheme is allowed: `http`, `https` and `mailto`, or the app's own
//! list through [`open_url_allowing`].

use std::path::PathBuf;

use gpui::{App, Hsla, Task, Window};

pub use crate::core::dialogs::{
    DialogError, FileFilter, OPENABLE_SCHEMES, OpenOptions, SaveOptions, openable_scheme,
};

#[cfg(target_os = "android")]
use crate::platform::android::dialogs as imp;
#[cfg(target_os = "ios")]
use crate::platform::ios::dialogs as imp;
#[cfg(target_os = "linux")]
use crate::platform::linux::dialogs as imp;
#[cfg(any(target_os = "macos", target_os = "windows"))]
use crate::platform::shell_dialogs as imp;

/// The chosen files or folders; empty when the user cancels.
pub fn open_files(
    window: &Window,
    cx: &App,
    options: OpenOptions,
) -> Task<Result<Vec<PathBuf>, DialogError>> {
    imp::open_files(window, cx, options)
}

/// The path to save to, or `None` when the user cancels. The app writes the file itself.
///
/// On iOS the Files picker moves an empty placeholder to where the user puts it and answers its
/// new path, whose security scope stays open for the app; [`save_file_with`] needs no
/// placeholder.
pub fn save_file(
    window: &Window,
    cx: &App,
    options: SaveOptions,
) -> Task<Result<Option<PathBuf>, DialogError>> {
    imp::save_file(window, cx, options)
}

/// Asks where to save, then writes the bytes `contents` makes there; the path saved to, or
/// `None` when the user cancels. `contents` and the write run on the background executor, never
/// on the UI thread.
///
/// On macOS, Windows and Linux the save panel comes first and `contents` runs only once the
/// user has picked a path. On iOS the bytes come first: they are written to a file of their own
/// in the app's `tmp`, a copy is exported where the user picks with the Files picker, and the
/// staged file is deleted whatever the answer. Prefer this to [`save_file`] on iOS, where the
/// app cannot write to a picked folder by path.
pub fn save_file_with<F>(
    window: &Window,
    cx: &App,
    options: SaveOptions,
    contents: F,
) -> Task<Result<Option<PathBuf>, DialogError>>
where
    F: FnOnce() -> Vec<u8> + Send + 'static,
{
    #[cfg(target_os = "ios")]
    {
        imp::save_file_with(window, cx, options, Box::new(contents))
    }
    #[cfg(not(target_os = "ios"))]
    {
        let picked = imp::save_file(window, cx, options);
        let background = cx.background_executor().clone();
        cx.spawn(async move |_| {
            let Some(path) = picked.await? else {
                return Ok(None);
            };
            background
                .spawn(async move {
                    std::fs::write(&path, contents())
                        .map(|()| Some(path))
                        .map_err(|error| DialogError::Failed(error.to_string()))
                })
                .await
        })
    }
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
        // The link can carry a token or the user's content: the error does not repeat it.
        return Task::ready(Err(DialogError::Refused(
            "the link's scheme is not one the app may open".into(),
        )));
    }
    imp::open_url(window, cx, url.trim())
}

/// A colour the user picks from anywhere on screen; `None` when they cancel. Linux only, through
/// the Screenshot portal; macOS and Windows answer `None` at once, their colour wells having a
/// picker of their own.
pub fn pick_color(window: &Window, cx: &App) -> Task<Result<Option<Hsla>, DialogError>> {
    imp::pick_color(window, cx)
}
