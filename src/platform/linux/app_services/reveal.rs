//! Reveal in the file manager: `org.freedesktop.FileManager1.ShowItems` selects the item in
//! Files, Dolphin, Nemo or Thunar; without one, the OpenURI portal's `OpenDirectory` opens the
//! folder that holds it.

use std::fs::File;
use std::path::Path;

use ashpd::WindowIdentifier;
use ashpd::desktop::open_uri::OpenDirectoryRequest;
use ashpd::zbus;

use super::bus::{self, Fault};
use crate::core::system::SystemError;

const FILE_MANAGER: &str = "org.freedesktop.FileManager1";
const FILE_MANAGER_PATH: &str = "/org/freedesktop/FileManager1";
const MISSING: &str = "a file manager (org.freedesktop.FileManager1) or xdg-desktop-portal";

/// Shows `path`, already canonical, in the file manager.
pub(super) async fn reveal(
    connection: zbus::Connection,
    path: &Path,
    parent: Option<WindowIdentifier>,
) -> Result<(), SystemError> {
    let uri = file_uri(path).ok_or(SystemError::InvalidInput(
        "the path cannot be written as a file URI",
    ))?;
    let shown = connection
        .call_method(
            Some(FILE_MANAGER),
            FILE_MANAGER_PATH,
            Some(FILE_MANAGER),
            "ShowItems",
            &(vec![uri.as_str()], ""),
        )
        .await;
    match shown {
        Ok(_) => return Ok(()),
        Err(error) if bus::fault(&error) == Fault::NoBus => {
            return Err(bus::bus_error(&error, MISSING));
        }
        // Inside a sandbox the name is usually filtered out; any failure tries the portal.
        Err(error) => log::debug!("FileManager1.ShowItems failed: {}", bus::describe(&error)),
    }
    let file = File::open(path).map_err(|error| SystemError::Failed(error.to_string()))?;
    let opened = OpenDirectoryRequest::default()
        .identifier(parent)
        .connection(Some(connection))
        .send(&file)
        .await;
    match opened {
        Ok(_) => Ok(()),
        Err(error) => Err(match bus::portal_fault(&error) {
            Fault::NoBus | Fault::Missing => SystemError::Unavailable(MISSING.into()),
            Fault::Denied | Fault::Cancelled => SystemError::Denied,
            Fault::Other => SystemError::Failed(format!("OpenURI portal: {error}")),
        }),
    }
}

/// `path` as a `file://` URI, every byte outside the URL path set percent-encoded.
pub(super) fn file_uri(path: &Path) -> Option<String> {
    url::Url::from_file_path(path).ok().map(String::from)
}

#[cfg(test)]
mod tests {
    use std::ffi::OsStr;
    use std::os::unix::ffi::OsStrExt;

    use super::*;

    fn round_trip(path: &Path) {
        let uri = file_uri(path).expect("an absolute path");
        let parsed = url::Url::parse(&uri).expect("a valid URI");
        assert_eq!(parsed.to_file_path().as_deref(), Ok(path), "{uri}");
    }

    #[test]
    fn reserved_characters_are_percent_encoded() {
        let uri = file_uri(Path::new("/home/a b/#1?x=%41.txt")).unwrap();
        assert_eq!(uri, "file:///home/a%20b/%231%3Fx=%2541.txt");
    }

    #[test]
    fn newlines_and_unicode_are_encoded_and_round_trip() {
        let path = Path::new("/tmp/line\nbreak/caf\u{e9} \u{1f600}");
        let uri = file_uri(path).unwrap();
        assert!(!uri.contains('\n'));
        assert!(uri.is_ascii());
        assert!(uri.contains("%0A"));
        assert!(uri.contains("caf%C3%A9"));
        round_trip(path);
    }

    #[test]
    fn odd_paths_round_trip() {
        for path in [
            "/",
            "/home/a b/c d.txt",
            "/x/%2F/y",
            "/x/a#b?c;d",
            "/x/[brackets]{braces}<angles>",
            "/x/back\\slash",
            "/x/tab\there",
        ] {
            round_trip(Path::new(path));
        }
    }

    #[test]
    fn a_non_utf8_name_is_encoded_bytewise() {
        let path = Path::new(OsStr::from_bytes(b"/tmp/\xff\xfe"));
        let uri = file_uri(path).unwrap();
        assert_eq!(uri, "file:///tmp/%FF%FE");
        round_trip(path);
    }

    #[test]
    fn a_relative_path_has_no_uri() {
        assert_eq!(file_uri(Path::new("relative/file")), None);
    }
}
