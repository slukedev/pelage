//! The clipboard and drag and drop, over GPUI's own clipboard and drop events: the checks and
//! the path resolution `share` uses, and what GPUI leaves out (secrets, files, a change count).

use std::path::PathBuf;

use gpui::{
    App, ClipboardEntry, ClipboardItem, ExternalDragPayload, ExternalPaths, FileDragPaths, Image,
    ImageFormat, Task,
};

use super::imp;
use crate::core::system::{
    ClipboardContent, ClipboardOptions, ClipboardWrite, SystemError, classify_text, image_as_png,
    resolve_dropped, resolve_paths,
};

/// Puts `content` on the clipboard, replacing what was there. Text, links and images go
/// everywhere [`Capability::Clipboard`](crate::system::Capability::Clipboard) and
/// [`Capability::ClipboardImages`](crate::system::Capability::ClipboardImages) say; files where
/// [`Capability::ClipboardFiles`](crate::system::Capability::ClipboardFiles) does. Files are
/// resolved off the UI thread first, and the resolved paths are copied.
///
/// Mark passwords, keys and one-time codes [`ClipboardOptions::sensitive`]. Nothing copied is
/// ever logged.
pub fn write_clipboard(
    content: ClipboardContent,
    options: ClipboardOptions,
    cx: &App,
) -> Task<Result<(), SystemError>> {
    let write = match ClipboardWrite::new(content, options) {
        Ok(write) => write,
        Err(error) => return Task::ready(Err(error)),
    };
    if !matches!(write.content(), ClipboardContent::Files(_)) {
        return Task::ready(imp::write_clipboard(write, cx));
    }
    let resolved = cx
        .background_executor()
        .spawn(async move { write.resolve() });
    cx.spawn(async move |cx| {
        let write = resolved.await?;
        cx.update(|cx| imp::write_clipboard(write, cx))
    })
}

/// What is on the clipboard: files when there are files (resolved, only those that exist), else
/// an image as PNG, else a link when the text is exactly one `http`, `https` or `mailto` URL,
/// else the text; `None` when it is empty or holds nothing of these.
///
/// On iOS reading shows the system's paste prompt when another app copied: call it only when the
/// user pastes, from a Paste command or button. Android shows a notice that the app read the
/// clipboard. The clipboard is read on the UI thread, as GPUI reads it; images are converted
/// and files resolved off it.
pub fn read_clipboard(cx: &App) -> Task<Result<Option<ClipboardContent>, SystemError>> {
    let Some(item) = cx.read_from_clipboard() else {
        return Task::ready(Ok(None));
    };
    cx.background_executor()
        .spawn(async move { Ok(content_of(item)) })
}

/// A number that changes whenever anything is copied, by this app or another, asked without
/// reading the clipboard and without a paste prompt. Compare it when the app becomes active to
/// enable a Paste button. [`SystemError::Unsupported`] where
/// [`Capability::ClipboardChanges`](crate::system::Capability::ClipboardChanges) is false.
pub fn clipboard_change_count() -> Result<u64, SystemError> {
    imp::clipboard_change_count()
}

/// Files dropped on a view, from GPUI's `on_drop::<ExternalPaths>`, resolved off the UI thread:
/// each path that exists, with symbolic links and `..` resolved, without repeats, at most
/// 1,024. [`SystemError::InvalidInput`] when none exists.
pub fn dropped_files(paths: &ExternalPaths, cx: &App) -> Task<Result<Vec<PathBuf>, SystemError>> {
    let paths = paths.paths().to_vec();
    cx.background_executor()
        .spawn(async move { resolve_dropped(&paths) })
}

/// What to hand GPUI's `external_drag_payload` so files dragged out of a view land in another
/// app: the paths resolved off the UI thread, as a drop or a copy resolves them. Prepare it
/// before the drag starts, as GPUI asks for it synchronously when the drag leaves the window.
/// GPUI starts the system's drag on macOS and on Wayland; elsewhere the drag stays in the
/// window.
pub fn file_drag_payload(
    paths: Vec<PathBuf>,
    cx: &App,
) -> Task<Result<ExternalDragPayload, SystemError>> {
    if let Err(error) = crate::core::system::check_paths(&paths) {
        return Task::ready(Err(error));
    }
    cx.background_executor().spawn(async move {
        let resolved = resolve_paths(&paths);
        if resolved.len() != paths.len() {
            return Err(SystemError::InvalidInput(
                "a dragged file does not exist or cannot be resolved",
            ));
        }
        Ok(ExternalDragPayload::Files(FileDragPaths::new(
            resolved.into_iter().map(|path| {
                let directory = path.is_dir();
                (path, directory)
            }),
        )))
    })
}

/// The first useful entry of what GPUI read, in the order [`read_clipboard`] gives. Blocking.
fn content_of(item: ClipboardItem) -> Option<ClipboardContent> {
    let entries: Vec<ClipboardEntry> = item.into_entries().collect();
    let files = entries.iter().find_map(|entry| match entry {
        ClipboardEntry::ExternalPaths(paths) => Some(resolve_paths(paths.paths())),
        _ => None,
    });
    if let Some(files) = files.filter(|files| !files.is_empty()) {
        return Some(ClipboardContent::Files(files));
    }
    let image = entries.iter().find_map(|entry| match entry {
        ClipboardEntry::Image(image) => {
            image_as_png(image.bytes().to_vec(), image_format(image.format()))
        }
        _ => None,
    });
    if let Some(png) = image {
        return Some(ClipboardContent::Png(png));
    }
    let text: String = entries
        .into_iter()
        .filter_map(|entry| match entry {
            ClipboardEntry::String(string) => Some(string.text().to_owned()),
            _ => None,
        })
        .collect();
    classify_text(text)
}

/// The `image` crate's name for a GPUI clipboard image format; `None` for SVG, which is not
/// rasterized here.
fn image_format(format: ImageFormat) -> Option<image::ImageFormat> {
    Some(match format {
        ImageFormat::Png => image::ImageFormat::Png,
        ImageFormat::Jpeg => image::ImageFormat::Jpeg,
        ImageFormat::Webp => image::ImageFormat::WebP,
        ImageFormat::Gif => image::ImageFormat::Gif,
        ImageFormat::Bmp => image::ImageFormat::Bmp,
        ImageFormat::Tiff => image::ImageFormat::Tiff,
        ImageFormat::Ico => image::ImageFormat::Ico,
        ImageFormat::Pnm => image::ImageFormat::Pnm,
        ImageFormat::Svg => return None,
    })
}

/// Writes text, a link or a PNG through GPUI's clipboard, which each platform implements; files
/// are [`SystemError::Unsupported`] here, as GPUI does not write them.
#[cfg_attr(target_os = "android", allow(dead_code))]
pub(crate) fn write_with_gpui(content: ClipboardContent, cx: &App) -> Result<(), SystemError> {
    let item = match content {
        ClipboardContent::Text(text) | ClipboardContent::Url(text) => {
            ClipboardItem::new_string(text)
        }
        ClipboardContent::Png(png) => ClipboardItem::from(Image::from_bytes(ImageFormat::Png, png)),
        ClipboardContent::Files(_) => return Err(SystemError::Unsupported),
    };
    cx.write_to_clipboard(item);
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;
    use gpui::ClipboardString;

    #[test]
    fn files_come_before_images_and_text() {
        let dir = std::env::temp_dir();
        let item = ClipboardItem {
            entries: vec![
                ClipboardEntry::String(ClipboardString::new("x".into())),
                ClipboardEntry::ExternalPaths(ExternalPaths(vec![dir.clone()].into())),
            ],
        };
        assert_eq!(
            content_of(item),
            Some(ClipboardContent::Files(vec![
                std::fs::canonicalize(dir).unwrap()
            ]))
        );
    }

    #[test]
    fn missing_files_fall_back_to_the_text() {
        let item = ClipboardItem {
            entries: vec![
                ClipboardEntry::ExternalPaths(ExternalPaths(
                    vec![PathBuf::from("/no/such/path/here")].into(),
                )),
                ClipboardEntry::String(ClipboardString::new("https://example.com".into())),
            ],
        };
        assert_eq!(
            content_of(item),
            Some(ClipboardContent::Url("https://example.com".into()))
        );
    }

    #[test]
    fn an_image_is_read_as_png() {
        let mut bmp = Vec::new();
        image::RgbaImage::new(2, 2)
            .write_to(&mut std::io::Cursor::new(&mut bmp), image::ImageFormat::Bmp)
            .unwrap();
        let item = ClipboardItem::from(Image::from_bytes(ImageFormat::Bmp, bmp));
        let Some(ClipboardContent::Png(png)) = content_of(item) else {
            panic!("expected a PNG");
        };
        assert!(png.starts_with(b"\x89PNG"));
    }

    #[test]
    fn an_empty_clipboard_is_none() {
        assert_eq!(content_of(ClipboardItem { entries: vec![] }), None);
        assert_eq!(content_of(ClipboardItem::new_string(String::new())), None);
    }
}
