//! Reveal in the file manager: `org.freedesktop.FileManager1.ShowItems` selects the item in
//! Files, Dolphin, Nemo or Thunar; without one, the OpenURI portal's `OpenDirectory` opens the
//! folder that holds it.
//!
//! The portal is tried only when the file manager definitely did not show the item. One that
//! does not answer in time is taken to be starting: it still gets the request, and asking the
//! portal too would open a second window.

use std::fs::OpenOptions;
use std::io;
use std::os::unix::fs::OpenOptionsExt;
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
    match shown.map_err(|error| (after_show_items(&error), error)) {
        Ok(_) => return Ok(()),
        Err((Next::Done(result), _)) => return result,
        Err((Next::Portal, error)) => {
            log::debug!("FileManager1.ShowItems failed: {}", bus::describe(&error));
        }
    }
    let file = open_path(path).map_err(|error| SystemError::Failed(error.to_string()))?;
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

/// What to do after `ShowItems` failed.
#[derive(Debug, PartialEq)]
pub(super) enum Next {
    /// Answer this.
    Done(Result<(), SystemError>),
    /// Ask the OpenURI portal.
    Portal,
}

pub(super) fn after_show_items(error: &zbus::Error) -> Next {
    if bus::fault(error) == Fault::NoBus {
        return Next::Done(Err(bus::bus_error(error, MISSING)));
    }
    if timed_out(error) {
        log::debug!("FileManager1.ShowItems did not answer in time; it is taken as delivered");
        return Next::Done(Ok(()));
    }
    // Inside a sandbox the name is usually filtered out; any other failure tries the portal.
    Next::Portal
}

/// Whether the call ran out of time rather than failed: the request may still be served.
fn timed_out(error: &zbus::Error) -> bool {
    match error {
        zbus::Error::InputOutput(error) => error.kind() == io::ErrorKind::TimedOut,
        zbus::Error::MethodError(..) | zbus::Error::FDO(_) => matches!(
            bus::describe(error).as_str(),
            "org.freedesktop.DBus.Error.NoReply"
                | "org.freedesktop.DBus.Error.Timeout"
                | "org.freedesktop.DBus.Error.TimedOut"
        ),
        _ => false,
    }
}

/// A handle on `path` for the portal that neither reads it nor blocks: `O_PATH` does not open
/// the file itself, so a FIFO without a writer or a device node is never touched. The portal
/// accepts `O_PATH` descriptors.
fn open_path(path: &Path) -> io::Result<std::fs::File> {
    OpenOptions::new()
        .read(true)
        .custom_flags(libc::O_PATH)
        .open(path)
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
    fn a_timeout_counts_as_delivered_and_a_definite_failure_tries_the_portal() {
        let timeout =
            zbus::Error::InputOutput(io::Error::new(io::ErrorKind::TimedOut, "timed out").into());
        assert_eq!(after_show_items(&timeout), Next::Done(Ok(())));
        let no_reply = zbus::Error::FDO(Box::new(zbus::fdo::Error::NoReply("slow".into())));
        assert_eq!(after_show_items(&no_reply), Next::Done(Ok(())));

        let missing = zbus::Error::FDO(Box::new(zbus::fdo::Error::ServiceUnknown("no".into())));
        assert_eq!(after_show_items(&missing), Next::Portal);
        let denied = zbus::Error::FDO(Box::new(zbus::fdo::Error::AccessDenied("no".into())));
        assert_eq!(after_show_items(&denied), Next::Portal);
        let failed = zbus::Error::FDO(Box::new(zbus::fdo::Error::Failed("no".into())));
        assert_eq!(after_show_items(&failed), Next::Portal);

        let no_bus = zbus::Error::Address("unset".into());
        assert!(matches!(
            after_show_items(&no_bus),
            Next::Done(Err(SystemError::Unavailable(_)))
        ));
    }

    #[test]
    fn a_fifo_without_a_writer_is_opened_without_blocking() {
        let dir = std::env::temp_dir().join(format!("ngpui-reveal-{}", std::process::id()));
        std::fs::create_dir_all(&dir).unwrap();
        let fifo = dir.join("pipe");
        let _ = std::fs::remove_file(&fifo);
        let name = std::ffi::CString::new(fifo.as_os_str().as_bytes()).unwrap();
        // SAFETY: `name` is a NUL-terminated path that outlives the call.
        assert_eq!(unsafe { libc::mkfifo(name.as_ptr(), 0o600) }, 0);
        let opened = open_path(&fifo);
        let _ = std::fs::remove_file(&fifo);
        let _ = std::fs::remove_dir(&dir);
        assert!(opened.is_ok());
    }

    #[test]
    fn a_relative_path_has_no_uri() {
        assert_eq!(file_uri(Path::new("relative/file")), None);
    }
}
