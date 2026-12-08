//! The clipboard and dropped files: what an app copies, checked before the OS sees it, and what
//! it reads back or has dropped on it, made safe before the app sees it.

use std::fmt;
use std::fs;
use std::path::PathBuf;

use url::Url;

use super::share::NEVER_SHARED_SCHEMES;
use super::{SystemError, TextRules, check_line};

/// The longest text copied, in bytes.
pub const CLIPBOARD_TEXT_MAX_BYTES: usize = 16 * 1024 * 1024;
/// The longest link copied, in bytes.
pub const CLIPBOARD_URL_MAX_BYTES: usize = 8 * 1024;
/// The most files copied, read or dropped at once.
pub const CLIPBOARD_FILES_MAX: usize = 1024;
/// The largest PNG copied or read, in bytes.
pub const CLIPBOARD_IMAGE_MAX_BYTES: usize = 64 * 1024 * 1024;
/// The widest or tallest image copied or read, in pixels.
pub const CLIPBOARD_IMAGE_MAX_SIDE: u32 = 16_384;

/// What is on the clipboard, or what to put there. Its `Debug` output names the kind and size,
/// never the content, so it is safe in logs.
#[derive(Clone, PartialEq, Eq)]
#[non_exhaustive]
pub enum ClipboardContent {
    /// Not empty, at most 16 MiB, no NUL characters.
    Text(String),
    /// An absolute link, at most 8 KiB. Copying refuses `file`, `content`, `intent`,
    /// `android-app`, `javascript`, `data` and `vbscript` links; copy files as
    /// [`ClipboardContent::Files`]. Read back, a link is text that is one `http`, `https` or
    /// `mailto` URL and nothing else.
    Url(String),
    /// 1 to 1024 absolute paths to files or folders that exist. Each is resolved (symbolic
    /// links and `..`) off the UI thread, and the resolved path is what is copied or answered.
    Files(Vec<PathBuf>),
    /// A PNG image, at most 64 MiB and 16,384 pixels on a side. Images read in another format
    /// are converted to PNG.
    Png(Vec<u8>),
}

impl fmt::Debug for ClipboardContent {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::Text(text) => write!(f, "Text({} bytes)", text.len()),
            Self::Url(url) => write!(f, "Url({} bytes)", url.len()),
            Self::Files(paths) => write!(f, "Files({} paths)", paths.len()),
            Self::Png(png) => write!(f, "Png({} bytes)", png.len()),
        }
    }
}

/// How to copy.
#[derive(Copy, Clone, PartialEq, Eq, Hash, Debug, Default)]
pub struct ClipboardOptions {
    sensitive: bool,
}

impl ClipboardOptions {
    pub fn new() -> Self {
        Self::default()
    }

    /// Marks the copy as a secret, such as a password or a one-time code, so the system keeps
    /// it out of clipboard history, previews and sync where it can: Android 13 and later hide
    /// it in the copy preview, macOS marks it concealed for clipboard managers, Windows keeps
    /// it out of clipboard history and cloud sync, iOS keeps it off other devices. Off by
    /// default.
    pub fn sensitive(mut self, sensitive: bool) -> Self {
        self.sensitive = sensitive;
        self
    }

    pub fn is_sensitive(&self) -> bool {
        self.sensitive
    }
}

const URL: TextRules = TextRules {
    blank: "the copied link is empty",
    too_long: "the copied link is longer than 8 KiB",
    control: "the copied link holds a control character",
};

/// A copy whose content passed every check that needs no file system. A platform calls
/// [`ClipboardWrite::resolve`] off the UI thread when it holds files.
#[derive(Clone, PartialEq, Eq, Debug)]
pub struct ClipboardWrite {
    content: ClipboardContent,
    options: ClipboardOptions,
}

impl ClipboardWrite {
    /// Checks `content` by the rules [`ClipboardContent`] gives. A link is trimmed and copied in
    /// its standard form.
    pub fn new(content: ClipboardContent, options: ClipboardOptions) -> Result<Self, SystemError> {
        let content = match content {
            ClipboardContent::Text(text) => {
                if text.is_empty() {
                    return Err(SystemError::InvalidInput("there is nothing to copy"));
                }
                if text.len() > CLIPBOARD_TEXT_MAX_BYTES {
                    return Err(SystemError::InvalidInput(
                        "the copied text is longer than 16 MiB",
                    ));
                }
                if text.contains('\0') {
                    return Err(SystemError::InvalidInput("the copied text holds a NUL"));
                }
                ClipboardContent::Text(text)
            }
            ClipboardContent::Url(url) => ClipboardContent::Url(copied_url(&url)?),
            ClipboardContent::Files(paths) => {
                check_paths(&paths)?;
                ClipboardContent::Files(paths)
            }
            ClipboardContent::Png(png) => {
                png_size(&png)?;
                ClipboardContent::Png(png)
            }
        };
        Ok(Self { content, options })
    }

    pub fn content(&self) -> &ClipboardContent {
        &self.content
    }

    #[cfg_attr(target_os = "linux", allow(dead_code))]
    pub fn options(&self) -> ClipboardOptions {
        self.options
    }

    /// The copy with each file's path resolved; other content as it is. Blocking when it holds
    /// files: call it off the UI thread.
    pub fn resolve(self) -> Result<Self, SystemError> {
        let content = match self.content {
            ClipboardContent::Files(paths) => {
                let resolved = resolve_paths(&paths);
                if resolved.len() != paths.len() {
                    return Err(SystemError::InvalidInput(
                        "a copied file does not exist or cannot be resolved",
                    ));
                }
                ClipboardContent::Files(resolved)
            }
            other => other,
        };
        Ok(Self { content, ..self })
    }

    pub fn into_content(self) -> ClipboardContent {
        self.content
    }
}

fn copied_url(url: &str) -> Result<String, SystemError> {
    let url = url.trim();
    check_line(url, CLIPBOARD_URL_MAX_BYTES, true, URL)?;
    let parsed = Url::parse(url)
        .map_err(|_| SystemError::InvalidInput("the copied link is not a valid URL"))?;
    if NEVER_SHARED_SCHEMES.contains(&parsed.scheme()) {
        return Err(SystemError::InvalidInput(
            "the copied link's scheme is never copied as a link",
        ));
    }
    let url = String::from(parsed);
    if url.len() > CLIPBOARD_URL_MAX_BYTES {
        return Err(SystemError::InvalidInput(
            "the copied link is longer than 8 KiB",
        ));
    }
    Ok(url)
}

/// 1 to [`CLIPBOARD_FILES_MAX`] absolute paths free of NUL bytes.
pub(crate) fn check_paths(paths: &[PathBuf]) -> Result<(), SystemError> {
    if paths.is_empty() {
        return Err(SystemError::InvalidInput("there are no files"));
    }
    if paths.len() > CLIPBOARD_FILES_MAX {
        return Err(SystemError::InvalidInput("at most 1024 files at once"));
    }
    for path in paths {
        if path.as_os_str().as_encoded_bytes().contains(&0) {
            return Err(SystemError::InvalidInput("a path holds a NUL byte"));
        }
        if !path.is_absolute() {
            return Err(SystemError::InvalidInput("a path is not absolute"));
        }
    }
    Ok(())
}

/// Each path that is absolute and exists, resolved, in order, without repeats; at most
/// [`CLIPBOARD_FILES_MAX`]. What the OS hands over (a paste, a drop) goes through this before
/// the app sees it. Blocking: call it off the UI thread.
pub(crate) fn resolve_paths(paths: &[PathBuf]) -> Vec<PathBuf> {
    let mut resolved: Vec<PathBuf> = Vec::new();
    for path in paths {
        if resolved.len() == CLIPBOARD_FILES_MAX {
            break;
        }
        if !path.is_absolute() || path.as_os_str().as_encoded_bytes().contains(&0) {
            continue;
        }
        let Ok(canonical) = fs::canonicalize(path) else {
            continue;
        };
        if !resolved.contains(&canonical) {
            resolved.push(canonical);
        }
    }
    resolved
}

/// Files dropped on a view, as GPUI hands them over: resolved off the UI thread by
/// [`resolve_dropped`], the same way copied and shared files are.
pub(crate) fn resolve_dropped(paths: &[PathBuf]) -> Result<Vec<PathBuf>, SystemError> {
    let resolved = resolve_paths(paths);
    if resolved.is_empty() {
        return Err(SystemError::InvalidInput(
            "no dropped file exists or can be resolved",
        ));
    }
    Ok(resolved)
}

/// Text read from the clipboard as the app sees it: a link when it is exactly one `http`,
/// `https` or `mailto` URL, else the text; `None` when it is empty.
pub(crate) fn classify_text(text: String) -> Option<ClipboardContent> {
    if text.is_empty() {
        return None;
    }
    let trimmed = text.trim();
    let is_link = trimmed.len() <= CLIPBOARD_URL_MAX_BYTES
        && !trimmed.chars().any(char::is_whitespace)
        && Url::parse(trimmed).is_ok_and(|url| {
            matches!(url.scheme(), "http" | "https" | "mailto")
                && (url.scheme() == "mailto" || url.has_host())
        });
    Some(if is_link {
        ClipboardContent::Url(trimmed.to_owned())
    } else {
        ClipboardContent::Text(text)
    })
}

const PNG_SIGNATURE: [u8; 8] = [0x89, b'P', b'N', b'G', b'\r', b'\n', 0x1a, b'\n'];

/// The width and height a PNG's header gives, when it is a PNG within the limits; reads only
/// the first 24 bytes.
pub(crate) fn png_size(png: &[u8]) -> Result<(u32, u32), SystemError> {
    if png.len() > CLIPBOARD_IMAGE_MAX_BYTES {
        return Err(SystemError::InvalidInput("the image is larger than 64 MiB"));
    }
    let header = png
        .get(..24)
        .filter(|header| header[..8] == PNG_SIGNATURE && &header[12..16] == b"IHDR")
        .ok_or(SystemError::InvalidInput("the image is not a PNG"))?;
    let side = |at: usize| {
        u32::from_be_bytes([header[at], header[at + 1], header[at + 2], header[at + 3]])
    };
    let (width, height) = (side(16), side(20));
    if width == 0 || height == 0 {
        return Err(SystemError::InvalidInput("the image is empty"));
    }
    if width > CLIPBOARD_IMAGE_MAX_SIDE || height > CLIPBOARD_IMAGE_MAX_SIDE {
        return Err(SystemError::InvalidInput(
            "the image is wider or taller than 16,384 pixels",
        ));
    }
    Ok((width, height))
}

/// An image read from the clipboard as PNG: a PNG within the limits as it is, another format
/// decoded and encoded again. `None` when it cannot be read or breaks the limits. Decoding is
/// slow: call it off the UI thread.
pub(crate) fn image_as_png(bytes: Vec<u8>, format: Option<image::ImageFormat>) -> Option<Vec<u8>> {
    if bytes.len() > CLIPBOARD_IMAGE_MAX_BYTES {
        return None;
    }
    if bytes.starts_with(&PNG_SIGNATURE) {
        return png_size(&bytes).is_ok().then_some(bytes);
    }
    let mut reader = image::ImageReader::new(std::io::Cursor::new(&bytes));
    match format {
        Some(format) => reader.set_format(format),
        None => reader = reader.with_guessed_format().ok()?,
    }
    let mut limits = image::Limits::default();
    limits.max_image_width = Some(CLIPBOARD_IMAGE_MAX_SIDE);
    limits.max_image_height = Some(CLIPBOARD_IMAGE_MAX_SIDE);
    limits.max_alloc = Some(512 * 1024 * 1024);
    reader.limits(limits);
    let decoded = reader.decode().ok()?;
    let mut png = Vec::new();
    decoded
        .write_to(&mut std::io::Cursor::new(&mut png), image::ImageFormat::Png)
        .ok()?;
    (png.len() <= CLIPBOARD_IMAGE_MAX_BYTES).then_some(png)
}

#[cfg(test)]
mod tests {
    use super::super::testing::TempDir;
    use super::*;

    fn write(content: ClipboardContent) -> Result<ClipboardContent, SystemError> {
        ClipboardWrite::new(content, ClipboardOptions::new()).map(ClipboardWrite::into_content)
    }

    fn png(width: u32, height: u32) -> Vec<u8> {
        let mut png = Vec::new();
        image::RgbaImage::new(width, height)
            .write_to(&mut std::io::Cursor::new(&mut png), image::ImageFormat::Png)
            .unwrap();
        png
    }

    #[test]
    fn debug_never_shows_the_content() {
        let shown = format!(
            "{:?} {:?}",
            ClipboardContent::Text("hunter2".into()),
            ClipboardContent::Url("https://example.com/?token=abc".into())
        );
        assert_eq!(shown, "Text(7 bytes) Url(30 bytes)");
        let write = ClipboardWrite::new(
            ClipboardContent::Text("hunter2".into()),
            ClipboardOptions::new().sensitive(true),
        )
        .unwrap();
        assert!(!format!("{write:?}").contains("hunter2"));
    }

    #[test]
    fn options_are_not_sensitive_by_default() {
        assert!(!ClipboardOptions::default().is_sensitive());
        assert!(ClipboardOptions::new().sensitive(true).is_sensitive());
    }

    #[test]
    fn text_must_hold_something_and_no_nul() {
        assert_eq!(
            write(ClipboardContent::Text(String::new())),
            Err(SystemError::InvalidInput("there is nothing to copy"))
        );
        assert_eq!(
            write(ClipboardContent::Text("a\0b".into())),
            Err(SystemError::InvalidInput("the copied text holds a NUL"))
        );
        assert_eq!(
            write(ClipboardContent::Text(" \t\r\n\u{1b}[0m".into())),
            Ok(ClipboardContent::Text(" \t\r\n\u{1b}[0m".into()))
        );
    }

    #[test]
    fn text_is_limited_to_16_mib() {
        let at_limit = "a".repeat(CLIPBOARD_TEXT_MAX_BYTES);
        assert!(write(ClipboardContent::Text(at_limit.clone())).is_ok());
        assert_eq!(
            write(ClipboardContent::Text(at_limit + "a")),
            Err(SystemError::InvalidInput(
                "the copied text is longer than 16 MiB"
            ))
        );
    }

    #[test]
    fn a_link_is_copied_trimmed_in_its_standard_form() {
        assert_eq!(
            write(ClipboardContent::Url("  HTTPS://Example.COM  ".into())),
            Ok(ClipboardContent::Url("https://example.com/".into()))
        );
        assert_eq!(
            write(ClipboardContent::Url("notes://open/42".into())),
            Ok(ClipboardContent::Url("notes://open/42".into()))
        );
    }

    #[test]
    fn links_that_name_local_content_or_script_are_refused() {
        for url in [
            "file:///etc/passwd",
            "javascript:alert(1)",
            "data:text/html,x",
            "content://a/b",
            "intent://x#Intent;end",
            "vbscript:x",
        ] {
            assert_eq!(
                write(ClipboardContent::Url(url.into())),
                Err(SystemError::InvalidInput(
                    "the copied link's scheme is never copied as a link"
                )),
                "{url}"
            );
        }
    }

    #[test]
    fn malformed_or_multiline_links_are_refused() {
        assert_eq!(
            write(ClipboardContent::Url("not a link".into())),
            Err(SystemError::InvalidInput(
                "the copied link is not a valid URL"
            ))
        );
        assert_eq!(
            write(ClipboardContent::Url("https://a\nb".into())),
            Err(SystemError::InvalidInput(
                "the copied link holds a control character"
            ))
        );
        assert_eq!(
            write(ClipboardContent::Url("   ".into())),
            Err(SystemError::InvalidInput("the copied link is empty"))
        );
    }

    #[test]
    fn files_must_be_absolute_and_few_enough() {
        assert_eq!(
            write(ClipboardContent::Files(vec![])),
            Err(SystemError::InvalidInput("there are no files"))
        );
        assert_eq!(
            write(ClipboardContent::Files(vec!["notes.txt".into()])),
            Err(SystemError::InvalidInput("a path is not absolute"))
        );
        let many = vec![PathBuf::from("/a"); CLIPBOARD_FILES_MAX + 1];
        assert_eq!(
            write(ClipboardContent::Files(many)),
            Err(SystemError::InvalidInput("at most 1024 files at once"))
        );
    }

    #[test]
    fn copied_files_resolve_to_their_canonical_paths() {
        let temp = TempDir::new();
        let file = temp.path().join("a.txt");
        fs::write(&file, b"x").unwrap();
        fs::create_dir(temp.path().join("sub")).unwrap();
        let roundabout = temp.path().join("sub").join("..").join("a.txt");
        let resolved = ClipboardWrite::new(
            ClipboardContent::Files(vec![roundabout, temp.path().join("sub")]),
            ClipboardOptions::new(),
        )
        .unwrap()
        .resolve()
        .unwrap();
        assert_eq!(
            resolved.into_content(),
            ClipboardContent::Files(vec![
                fs::canonicalize(&file).unwrap(),
                fs::canonicalize(temp.path().join("sub")).unwrap()
            ])
        );
    }

    #[test]
    fn copying_a_missing_file_is_refused() {
        let temp = TempDir::new();
        let missing = ClipboardWrite::new(
            ClipboardContent::Files(vec![temp.path().join("missing")]),
            ClipboardOptions::new(),
        )
        .unwrap()
        .resolve();
        assert_eq!(
            missing,
            Err(SystemError::InvalidInput(
                "a copied file does not exist or cannot be resolved"
            ))
        );
    }

    #[test]
    fn dropped_paths_keep_only_what_exists_without_repeats() {
        let temp = TempDir::new();
        let file = temp.path().join("a.txt");
        fs::write(&file, b"x").unwrap();
        let canonical = fs::canonicalize(&file).unwrap();
        assert_eq!(
            resolve_dropped(&[
                file.clone(),
                PathBuf::from("relative.txt"),
                temp.path().join("missing"),
                temp.path().join(".").join("a.txt"),
            ]),
            Ok(vec![canonical])
        );
        assert_eq!(
            resolve_dropped(&[temp.path().join("missing")]),
            Err(SystemError::InvalidInput(
                "no dropped file exists or can be resolved"
            ))
        );
    }

    #[cfg(unix)]
    #[test]
    fn a_dropped_symlink_resolves_to_its_target() {
        let temp = TempDir::new();
        let target = temp.path().join("target.txt");
        fs::write(&target, b"x").unwrap();
        let link = temp.path().join("link.txt");
        std::os::unix::fs::symlink(&target, &link).unwrap();
        assert_eq!(
            resolve_dropped(&[link]),
            Ok(vec![fs::canonicalize(&target).unwrap()])
        );
    }

    #[cfg(unix)]
    #[test]
    fn a_path_with_nul_is_never_copied_or_handed_over() {
        use std::ffi::OsStr;
        use std::os::unix::ffi::OsStrExt;

        let path = PathBuf::from(OsStr::from_bytes(b"/tmp/a\0b"));
        assert!(resolve_paths(std::slice::from_ref(&path)).is_empty());
        assert_eq!(
            write(ClipboardContent::Files(vec![path])),
            Err(SystemError::InvalidInput("a path holds a NUL byte"))
        );
    }

    #[test]
    fn a_png_header_gives_its_size() {
        assert_eq!(png_size(&png(3, 2)), Ok((3, 2)));
        assert!(write(ClipboardContent::Png(png(1, 1))).is_ok());
    }

    #[test]
    fn anything_but_a_png_is_refused() {
        assert_eq!(
            png_size(b"GIF89a....................."),
            Err(SystemError::InvalidInput("the image is not a PNG"))
        );
        assert_eq!(
            png_size(&PNG_SIGNATURE),
            Err(SystemError::InvalidInput("the image is not a PNG"))
        );
        assert_eq!(
            png_size(&[]),
            Err(SystemError::InvalidInput("the image is not a PNG"))
        );
    }

    #[test]
    fn a_png_header_claiming_a_huge_or_empty_image_is_refused() {
        let mut huge = png(1, 1);
        huge[16..20].copy_from_slice(&(CLIPBOARD_IMAGE_MAX_SIDE + 1).to_be_bytes());
        assert_eq!(
            png_size(&huge),
            Err(SystemError::InvalidInput(
                "the image is wider or taller than 16,384 pixels"
            ))
        );
        let mut empty = png(1, 1);
        empty[20..24].copy_from_slice(&0u32.to_be_bytes());
        assert_eq!(
            png_size(&empty),
            Err(SystemError::InvalidInput("the image is empty"))
        );
    }

    #[test]
    fn a_png_header_never_panics_on_any_prefix() {
        let whole = png(2, 2);
        for end in 0..=whole.len() {
            let _ = png_size(&whole[..end]);
        }
    }

    #[test]
    fn a_read_image_in_another_format_becomes_png() {
        let mut bmp = Vec::new();
        image::RgbaImage::new(4, 3)
            .write_to(&mut std::io::Cursor::new(&mut bmp), image::ImageFormat::Bmp)
            .unwrap();
        let converted = image_as_png(bmp, Some(image::ImageFormat::Bmp)).unwrap();
        assert_eq!(png_size(&converted), Ok((4, 3)));
        let original = png(5, 5);
        assert_eq!(image_as_png(original.clone(), None), Some(original));
        assert_eq!(image_as_png(b"not an image".to_vec(), None), None);
    }

    #[test]
    fn read_text_that_is_one_web_link_is_a_link() {
        assert_eq!(
            classify_text(" https://example.com/a \n".into()),
            Some(ClipboardContent::Url("https://example.com/a".into()))
        );
        assert_eq!(
            classify_text("mailto:a@b.c".into()),
            Some(ClipboardContent::Url("mailto:a@b.c".into()))
        );
        for text in [
            "see https://example.com",
            "https://a.com https://b.com",
            "javascript:alert(1)",
            "file:///etc/passwd",
            "notes://x",
            "https:",
        ] {
            assert_eq!(
                classify_text(text.into()),
                Some(ClipboardContent::Text(text.into())),
                "{text}"
            );
        }
        assert_eq!(classify_text(String::new()), None);
    }
}
