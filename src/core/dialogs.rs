//! What a file dialog is asked for, shared by every platform's dialogs.

use std::fmt;
use std::path::PathBuf;

/// Files a dialog offers: by glob pattern (`*.png`) or MIME type (`image/png`).
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct FileFilter {
    pub name: String,
    pub patterns: Vec<String>,
    pub mime_types: Vec<String>,
}

impl FileFilter {
    pub fn new(name: impl Into<String>) -> Self {
        Self {
            name: name.into(),
            ..Self::default()
        }
    }

    pub fn pattern(mut self, pattern: impl Into<String>) -> Self {
        self.patterns.push(pattern.into());
        self
    }

    pub fn mime_type(mut self, mime_type: impl Into<String>) -> Self {
        self.mime_types.push(mime_type.into());
        self
    }
}

#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct OpenOptions {
    pub title: Option<String>,
    pub accept_label: Option<String>,
    pub directories: bool,
    pub multiple: bool,
    pub filters: Vec<FileFilter>,
    pub folder: Option<PathBuf>,
}

#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct SaveOptions {
    pub title: Option<String>,
    pub accept_label: Option<String>,
    pub name: Option<String>,
    pub filters: Vec<FileFilter>,
    pub folder: Option<PathBuf>,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub enum DialogError {
    /// The system has no dialog service; the text says what to install.
    Unavailable(String),
    /// The URL's scheme is not one the app may open.
    Refused(String),
    Failed(String),
}

impl fmt::Display for DialogError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::Unavailable(what) => write!(f, "no dialog service: {what}"),
            Self::Refused(what) => write!(f, "refused: {what}"),
            Self::Failed(what) => write!(f, "dialog failed: {what}"),
        }
    }
}

impl std::error::Error for DialogError {}

/// The schemes opened without an explicit allowlist.
pub const OPENABLE_SCHEMES: [&str; 3] = ["http", "https", "mailto"];

/// `url`'s scheme, lowercased, when it is in `allowed`; the check every platform's opener makes.
pub fn openable_scheme<'a>(url: &str, allowed: &[&'a str]) -> Option<&'a str> {
    let url = url.trim();
    if url.chars().any(char::is_control) {
        return None;
    }
    let (scheme, rest) = url.split_once(':')?;
    if rest.is_empty() {
        return None;
    }
    allowed
        .iter()
        .find(|allowed| allowed.eq_ignore_ascii_case(scheme))
        .copied()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn only_listed_schemes_open() {
        assert_eq!(
            openable_scheme("https://gnome.org", &OPENABLE_SCHEMES),
            Some("https")
        );
        assert_eq!(openable_scheme("HTTP://x", &OPENABLE_SCHEMES), Some("http"));
        assert_eq!(
            openable_scheme("mailto:a@b.c", &OPENABLE_SCHEMES),
            Some("mailto")
        );
        assert_eq!(
            openable_scheme("file:///etc/passwd", &OPENABLE_SCHEMES),
            None
        );
        assert_eq!(
            openable_scheme("javascript:alert(1)", &OPENABLE_SCHEMES),
            None
        );
        assert_eq!(openable_scheme("https:", &OPENABLE_SCHEMES), None);
        assert_eq!(openable_scheme("https://a\nb", &OPENABLE_SCHEMES), None);
        assert_eq!(openable_scheme("no scheme", &OPENABLE_SCHEMES), None);
        assert_eq!(openable_scheme("file:///tmp/a", &["file"]), Some("file"));
    }
}
