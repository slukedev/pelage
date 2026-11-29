//! Open and save panels, the same call on every platform.
//!
//! They are GPUI's own pickers, which are already the native ones: on Windows `IFileOpenDialog` and
//! `IFileSaveDialog` on a dedicated STA thread, owned by the active window and cancelled when it
//! closes, so the UI thread keeps pumping while the dialog is up; `NSOpenPanel` and `NSSavePanel`
//! on macOS; the FileChooser portal on Linux.

use std::future::Future;
use std::io;
use std::path::{Path, PathBuf};

use gpui::{App, PathPromptOptions, SharedString};

#[derive(Clone, Debug, Default)]
pub struct OpenOptions {
    pub files: bool,
    pub directories: bool,
    pub multiple: bool,
    /// The confirm button's title; the platform's own when `None`.
    pub prompt: Option<SharedString>,
}

impl OpenOptions {
    pub fn files() -> Self {
        Self {
            files: true,
            ..Self::default()
        }
    }

    pub fn directory() -> Self {
        Self {
            directories: true,
            ..Self::default()
        }
    }

    pub fn multiple(mut self) -> Self {
        self.multiple = true;
        self
    }

    pub fn prompt(mut self, prompt: impl Into<SharedString>) -> Self {
        self.prompt = Some(prompt.into());
        self
    }
}

/// The chosen paths, or `None` when the panel was cancelled.
pub fn open_files(
    cx: &App,
    options: OpenOptions,
) -> impl Future<Output = io::Result<Option<Vec<PathBuf>>>> + 'static {
    let picked = cx.prompt_for_paths(PathPromptOptions {
        files: options.files || !options.directories,
        directories: options.directories,
        multiple: options.multiple,
        prompt: options.prompt,
    });
    async move { settle(picked.await) }
}

/// Where to save, starting in `directory` with `suggested_name` filled in; `None` when cancelled.
pub fn save_file(
    cx: &App,
    directory: &Path,
    suggested_name: Option<&str>,
) -> impl Future<Output = io::Result<Option<PathBuf>>> + 'static {
    let picked = cx.prompt_for_new_path(directory, suggested_name);
    async move { settle(picked.await) }
}

fn settle<T, E: std::fmt::Display>(
    received: Result<Result<Option<T>, E>, impl std::fmt::Debug>,
) -> io::Result<Option<T>> {
    match received {
        Ok(Ok(picked)) => Ok(picked),
        Ok(Err(error)) => Err(io::Error::other(error.to_string())),
        // The window closed before the panel answered.
        Err(_) => Ok(None),
    }
}
