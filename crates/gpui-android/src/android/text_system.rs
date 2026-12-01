//! Text through `gpui_wgpu`'s cosmic-text system with Android's own fonts. fontdb does not look
//! in `/system/fonts`, so the files there are mapped (never copied) and parsed on the background
//! executor, all before GPUI launches.

use gpui::{BackgroundExecutor, PlatformTextSystem};
use gpui_wgpu::CosmicTextSystem;
use std::{
    borrow::Cow,
    fs::File,
    path::{Path, PathBuf},
    sync::Arc,
    time::Instant,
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

/// Loads every system face on a worker, in one batch: the text system's lock is taken once,
/// before GPUI launches, so the UI thread never waits on it or shapes against a font list that
/// is still growing. `loaded` runs on the UI thread once every face is in; the first window's
/// renderer is made on another worker meanwhile, and GPUI launches when both are done.
pub(crate) fn load_system_fonts(
    text_system: Arc<CosmicTextSystem>,
    background: &BackgroundExecutor,
    foreground: &gpui::ForegroundExecutor,
    loaded: impl FnOnce() + 'static,
) {
    let task = background.spawn(async move {
        let started = Instant::now();
        let mut files = font_files();
        // The primary family first, so its faces win ties in fontdb's matching.
        files.sort_by_key(|path| !is_primary(path));
        if !files.iter().any(|path| is_primary(path)) {
            log::warn!("no {PRIMARY_FAMILY} in the system fonts; text falls back to another face");
        }
        let fonts: Vec<Cow<'static, [u8]>> = files
            .iter()
            .filter_map(|path| map(path))
            .map(Cow::Borrowed)
            .collect();
        let count = fonts.len();
        if let Err(error) = text_system.add_fonts(fonts) {
            log::error!("system fonts refused: {error:#}");
        }
        (count, started.elapsed())
    });
    foreground
        .spawn(async move {
            let (count, took) = task.await;
            log::info!(
                "{count} system font files loaded in {} ms, off the UI thread",
                took.as_millis()
            );
            loaded();
        })
        .detach();
}
