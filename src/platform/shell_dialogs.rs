//! macOS and Windows dialogs: GPUI's own pickers, already the native panels, each owned by the
//! active window.

use std::path::PathBuf;

use gpui::{App, Hsla, PathPromptOptions, Task, Window};

use crate::core::dialogs::{DialogError, OpenOptions, SaveOptions};

pub(crate) fn open_files(
    _: &Window,
    cx: &App,
    options: OpenOptions,
) -> Task<Result<Vec<PathBuf>, DialogError>> {
    let picked = cx.prompt_for_paths(PathPromptOptions {
        files: !options.directories,
        directories: options.directories,
        multiple: options.multiple,
        prompt: options.accept_label.map(Into::into),
    });
    cx.background_executor()
        .spawn(async move { settle(picked.await).map(Option::unwrap_or_default) })
}

pub(crate) fn save_file(
    _: &Window,
    cx: &App,
    options: SaveOptions,
) -> Task<Result<Option<PathBuf>, DialogError>> {
    let folder = options.folder.unwrap_or_default();
    let picked = cx.prompt_for_new_path(&folder, options.name.as_deref());
    cx.background_executor()
        .spawn(async move { settle(picked.await) })
}

/// `url` has passed the scheme allowlist.
pub(crate) fn open_url(_: &Window, cx: &App, url: &str) -> Task<Result<(), DialogError>> {
    cx.open_url(url);
    Task::ready(Ok(()))
}

pub(crate) fn pick_color(_: &Window, _: &App) -> Task<Result<Option<Hsla>, DialogError>> {
    Task::ready(Ok(None))
}

fn settle<T, E: std::fmt::Display>(
    received: Result<Result<Option<T>, E>, impl std::fmt::Debug>,
) -> Result<Option<T>, DialogError> {
    match received {
        Ok(Ok(picked)) => Ok(picked),
        Ok(Err(error)) => Err(DialogError::Failed(error.to_string())),
        // The window closed before the panel answered.
        Err(_) => Ok(None),
    }
}
