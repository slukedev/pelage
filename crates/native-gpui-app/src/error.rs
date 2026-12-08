//! The one error type: every message names what is wrong and what to do about it.

use std::fmt;
use std::io;
use std::path::{Path, PathBuf};

/// Result with this crate's [`Error`].
pub type Result<T, E = Error> = std::result::Result<T, E>;

/// Why reading, checking or generating failed.
///
/// `Display` gives a message fit to show as is: it names the file or the manifest field and says
/// what to change.
#[derive(Debug)]
#[non_exhaustive]
pub enum Error {
    /// A file could not be read or written.
    Io {
        /// What was being done, such as "read the manifest".
        action: &'static str,
        /// The file or directory.
        path: PathBuf,
        /// The operating system's error.
        source: io::Error,
    },
    /// `NativeApp.toml` is not valid TOML or does not match the schema (an unknown key, a wrong
    /// type, a missing table). The message carries the line and column.
    Parse {
        /// The manifest.
        path: PathBuf,
        /// The parser's message, with the line, column and offending text.
        message: String,
    },
    /// A value parsed but is not allowed.
    Invalid {
        /// The manifest field, such as `[app] id` or `[[documents]] #2 mime`.
        field: String,
        /// What is wrong and what to do.
        message: String,
    },
    /// An icon file is missing, outside the manifest's directory, too large or not a usable PNG.
    Icon {
        /// The manifest field naming the icon, such as `[icon] source`.
        field: &'static str,
        /// The path as resolved.
        path: PathBuf,
        /// What is wrong and what to do.
        message: String,
    },
    /// An output path would leave the output directory, or the output directory is unusable.
    Output {
        /// The offending path.
        path: PathBuf,
        /// What is wrong.
        message: String,
    },
}

impl Error {
    pub(crate) fn io(action: &'static str, path: &Path, source: io::Error) -> Self {
        Self::Io {
            action,
            path: path.to_path_buf(),
            source,
        }
    }

    pub(crate) fn invalid(field: impl Into<String>, message: impl Into<String>) -> Self {
        Self::Invalid {
            field: field.into(),
            message: message.into(),
        }
    }

    pub(crate) fn icon(field: &'static str, path: &Path, message: impl Into<String>) -> Self {
        Self::Icon {
            field,
            path: path.to_path_buf(),
            message: message.into(),
        }
    }

    pub(crate) fn output(path: &Path, message: impl Into<String>) -> Self {
        Self::Output {
            path: path.to_path_buf(),
            message: message.into(),
        }
    }
}

impl fmt::Display for Error {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::Io {
                action,
                path,
                source,
            } => write!(f, "could not {action} {}: {source}", path.display()),
            Self::Parse { path, message } => {
                write!(
                    f,
                    "{} is not a valid NativeApp.toml:\n{}",
                    path.display(),
                    message.trim_end()
                )
            }
            Self::Invalid { field, message } => write!(f, "{field}: {message}"),
            Self::Icon {
                field,
                path,
                message,
            } => write!(f, "{field} ({}): {message}", path.display()),
            Self::Output { path, message } => write!(f, "output {}: {message}", path.display()),
        }
    }
}

impl std::error::Error for Error {
    fn source(&self) -> Option<&(dyn std::error::Error + 'static)> {
        match self {
            Self::Io { source, .. } => Some(source),
            _ => None,
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn invalid_names_the_field_first() {
        let error = Error::invalid("[app] id", "needs two segments");
        assert_eq!(error.to_string(), "[app] id: needs two segments");
    }

    #[test]
    fn io_names_the_action_and_the_path() {
        let error = Error::io(
            "read the manifest",
            Path::new("NativeApp.toml"),
            io::Error::new(io::ErrorKind::NotFound, "not found"),
        );
        assert_eq!(
            error.to_string(),
            "could not read the manifest NativeApp.toml: not found"
        );
    }

    #[test]
    fn io_exposes_its_source() {
        let error = Error::io("read", Path::new("x"), io::Error::other("boom"));
        assert!(std::error::Error::source(&error).is_some());
    }

    #[test]
    fn icon_names_the_field_and_the_path() {
        let error = Error::icon("[icon] source", Path::new("icon.png"), "is not square");
        assert_eq!(error.to_string(), "[icon] source (icon.png): is not square");
    }
}
