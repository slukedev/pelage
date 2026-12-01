//! Text through `gpui_wgpu`'s cosmic-text system with Android's own fonts. fontdb does not look
//! in `/system/fonts`, so the files there are mapped (never copied) on the background executor:
//! the Roboto family first, then every other face, each batch followed by a redraw.

use gpui::{BackgroundExecutor, PlatformTextSystem};
use gpui_wgpu::CosmicTextSystem;
use std::{
    borrow::Cow,
    fs::File,
    path::{Path, PathBuf},
    sync::Arc,
};

/// The platform's sans-serif on AOSP and Pixel devices; other faces fill in through fallback.
pub(crate) const PRIMARY_FAMILY: &str = "Roboto";

const FONT_DIRS: [&str; 2] = ["/system/fonts", "/product/fonts"];

pub(crate) fn new() -> Arc<CosmicTextSystem> {
    Arc::new(CosmicTextSystem::new_without_system_fonts(PRIMARY_FAMILY))
}

fn font_files() -> Vec<PathBuf> {
    let mut files: Vec<PathBuf> = FONT_DIRS
        .iter()
        .filter_map(|dir| std::fs::read_dir(dir).ok())
        .flatten()
        .filter_map(|entry| entry.ok().map(|entry| entry.path()))
        .filter(|path| {
            path.extension()
                .and_then(|ext| ext.to_str())
                .is_some_and(|ext| {
                    matches!(ext.to_ascii_lowercase().as_str(), "ttf" | "otf" | "ttc")
                })
        })
        .collect();
    files.sort();
    files
}

fn is_primary(path: &Path) -> bool {
    path.file_name()
        .and_then(|name| name.to_str())
        .is_some_and(|name| name.starts_with(PRIMARY_FAMILY))
}

/// Maps a font file for the life of the process and returns its bytes.
fn map(path: &Path) -> Option<&'static [u8]> {
    let file = File::open(path).ok()?;
    // SAFETY: system font files are on read-only partitions and never change while the process
    // runs, so the mapping's contents cannot change under the slice.
    let mapping = unsafe { memmap2::Mmap::map(&file) }.ok()?;
    let mapping: &'static memmap2::Mmap = Box::leak(Box::new(mapping));
    Some(&mapping[..])
}

/// Adds faces one file at a time, so the text system's lock is held only briefly between UI
/// frames that shape text.
fn add(text_system: &CosmicTextSystem, files: &[PathBuf]) -> usize {
    let mut added = 0;
    for path in files {
        let Some(bytes) = map(path) else {
            continue;
        };
        if text_system.add_fonts(vec![Cow::Borrowed(bytes)]).is_ok() {
            added += 1;
        }
    }
    added
}

/// Loads the system fonts off the UI thread. `loaded` runs on the UI thread with `false` once
/// the primary family is in, which is when GPUI can first shape text, and with `true` once
/// every face is.
pub(crate) fn load_system_fonts(
    text_system: Arc<CosmicTextSystem>,
    background: &BackgroundExecutor,
    foreground: &gpui::ForegroundExecutor,
    loaded: impl Fn(bool) + 'static,
) {
    let primary = background.spawn({
        let text_system = text_system.clone();
        async move {
            let (mut primary, mut rest): (Vec<_>, Vec<_>) =
                font_files().into_iter().partition(|p| is_primary(p));
            if primary.is_empty() {
                log::warn!("no {PRIMARY_FAMILY} in the system fonts; loading every face first");
                std::mem::swap(&mut primary, &mut rest);
            }
            let count = add(&text_system, &primary);
            (count, rest)
        }
    });
    let background = background.clone();
    foreground
        .spawn(async move {
            let (count, rest) = primary.await;
            log::info!("{count} {PRIMARY_FAMILY} faces loaded");
            loaded(false);
            let others = background
                .spawn(async move { add(&text_system, &rest) })
                .await;
            log::info!("{others} more system font files loaded");
            loaded(true);
        })
        .detach();
}
