//! Links through an Intent, refused unless the scheme is the app's to open. The Storage Access
//! Framework pickers arrive with the control layer.

use std::path::PathBuf;

use gpui::{App, Hsla, Task, Window};

use crate::core::dialogs::{DialogError, OpenOptions, SaveOptions};

// TODO(android-m4): OpenDocument, OpenMultipleDocuments and CreateDocument (design 4.7).
pub(crate) fn open_files(
    _: &Window,
    _: &App,
    _: OpenOptions,
) -> Task<Result<Vec<PathBuf>, DialogError>> {
    Task::ready(Err(DialogError::Unavailable("the file picker".into())))
}

// TODO(android-m4): CreateDocument, returning the picked document's descriptor path.
pub(crate) fn save_file(
    _: &Window,
    _: &App,
    _: SaveOptions,
) -> Task<Result<Option<PathBuf>, DialogError>> {
    Task::ready(Err(DialogError::Unavailable("the save picker".into())))
}

/// `url` already passed the app's scheme list; Android then refuses the schemes no app may
/// open from here (`intent:`, `file:`, `content:`, `javascript:`) and parses it once more.
pub(crate) fn open_url(_: &Window, _: &App, url: &str) -> Task<Result<(), DialogError>> {
    let scheme = url.split(':').next().unwrap_or_default();
    if gpui_android::open_url_allowing(url, &[scheme]) {
        Task::ready(Ok(()))
    } else {
        Task::ready(Err(DialogError::Failed("no app opened the link".into())))
    }
}

/// Android has no screen colour picker for apps; colour wells bring their own sheet.
pub(crate) fn pick_color(_: &Window, _: &App) -> Task<Result<Option<Hsla>, DialogError>> {
    Task::ready(Ok(None))
}
