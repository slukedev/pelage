//! Launch at login.
//!
//! Unsandboxed, the app writes its own XDG autostart entry, `$XDG_CONFIG_HOME/autostart/<id>.desktop`,
//! which every desktop that follows the Desktop Application Autostart spec starts at login.
//! Sandboxed (Flatpak, Snap), only the Background portal can do that: it is asked with
//! `autostart` and the app's command line, and since it cannot be queried, its last answer is
//! kept in the app's config folder.

use std::fs::{self, File, OpenOptions};
use std::io::{self, Read, Write};
use std::os::unix::fs::{DirBuilderExt, OpenOptionsExt};
use std::path::{Path, PathBuf};
use std::time::{SystemTime, UNIX_EPOCH};

use ashpd::WindowIdentifier;
use ashpd::desktop::background::{BackgroundProxy, BackgroundRequestOptions};
use ashpd::zbus;

use super::bus::{self, Fault};
use crate::core::system::{LoginItemStatus, SystemError};

/// The most of a desktop entry read back.
const ENTRY_MAX_BYTES: u64 = 64 * 1024;
const STATE_FILE: &str = "launch-at-login";
const PORTAL_MISSING: &str = "xdg-desktop-portal with the Background portal";

/// Where autostart entries live: the user's folder first, then the system's, in the spec's
/// order of precedence.
#[derive(Clone, Debug, PartialEq, Eq)]
pub(super) struct Folders {
    pub user: PathBuf,
    pub system: Vec<PathBuf>,
}

impl Folders {
    /// From `$XDG_CONFIG_HOME` (else `$HOME/.config`) and `$XDG_CONFIG_DIRS` (else `/etc/xdg`);
    /// relative entries are ignored, as the Base Directory spec says.
    pub(super) fn new(
        home: Option<&Path>,
        config_home: Option<&Path>,
        config_dirs: Option<&str>,
    ) -> Result<Self, SystemError> {
        let user = match config_home.filter(|path| path.is_absolute()) {
            Some(config) => config.to_owned(),
            None => home
                .filter(|path| path.is_absolute())
                .map(|home| home.join(".config"))
                .ok_or_else(|| {
                    SystemError::Unavailable("no absolute home directory ($HOME)".into())
                })?,
        };
        let mut system: Vec<PathBuf> = config_dirs
            .unwrap_or_default()
            .split(':')
            .map(PathBuf::from)
            .filter(|path| path.is_absolute())
            .map(|dir| dir.join("autostart"))
            .collect();
        if system.is_empty() {
            system.push(PathBuf::from("/etc/xdg/autostart"));
        }
        Ok(Self {
            user: user.join("autostart"),
            system,
        })
    }

    fn from_env() -> Result<Self, SystemError> {
        let path = |name: &str| std::env::var_os(name).map(PathBuf::from);
        let dirs = std::env::var("XDG_CONFIG_DIRS").ok();
        Self::new(
            path("HOME").as_deref(),
            path("XDG_CONFIG_HOME").as_deref(),
            dirs.as_deref(),
        )
    }
}

/// `arg` quoted for a desktop entry's `Exec` key, then escaped as a string value: `None` when it
/// holds a control character, which neither rule can carry safely. A plain path stays unquoted,
/// since `xdg-open`'s own launcher does not unquote.
pub(super) fn exec_arg(arg: &str) -> Option<String> {
    if arg.is_empty() || arg.chars().any(char::is_control) {
        return None;
    }
    if arg.chars().all(|c| {
        c.is_ascii_alphanumeric() || matches!(c, '/' | '.' | '_' | '-' | '+' | ',' | '@' | ':')
    }) {
        return Some(arg.to_owned());
    }
    let mut quoted = String::with_capacity(arg.len() + 2);
    quoted.push('"');
    for c in arg.chars() {
        match c {
            // Quoting escapes these with a backslash; the string rule then doubles every
            // backslash, so each becomes two backslashes and the character.
            '"' | '`' | '$' => {
                quoted.push_str("\\\\");
                quoted.push(c);
            }
            '\\' => quoted.push_str("\\\\\\\\"),
            '%' => quoted.push_str("%%"),
            c => quoted.push(c),
        }
    }
    quoted.push('"');
    Some(quoted)
}

/// `text` as a desktop entry string value; `None` with a control character.
pub(super) fn string_value(text: &str) -> Option<String> {
    if text.chars().any(char::is_control) {
        return None;
    }
    Some(text.replace('\\', "\\\\"))
}

/// The entry that starts `exe` at login, named `name`.
pub(super) fn entry(name: &str, exe: &Path) -> Result<String, SystemError> {
    let exec = exe
        .to_str()
        .filter(|_| exe.is_absolute())
        .and_then(exec_arg)
        .ok_or(SystemError::Unavailable(
            "an executable path a desktop entry can hold (absolute, UTF-8, no control characters)"
                .into(),
        ))?;
    let name = string_value(name).ok_or(SystemError::InvalidInput(
        "the app name holds a control character",
    ))?;
    Ok(format!(
        "[Desktop Entry]\nType=Application\nName={name}\nExec={exec}\nTerminal=false\n\
         X-GNOME-Autostart-enabled=true\n"
    ))
}

/// The entry that turns off a system-wide entry of the same name.
pub(super) fn hidden_entry(name: &str) -> String {
    let name = string_value(name).unwrap_or_else(|| "App".into());
    format!("[Desktop Entry]\nType=Application\nName={name}\nHidden=true\n")
}

/// Whether an entry starts the app: not `Hidden`, not turned off with GNOME's key.
pub(super) fn entry_enabled(contents: &str) -> bool {
    let mut in_main = false;
    for line in contents.lines().map(str::trim) {
        if line.starts_with('[') {
            in_main = line == "[Desktop Entry]";
            continue;
        }
        if !in_main {
            continue;
        }
        let Some((key, value)) = line.split_once('=') else {
            continue;
        };
        match (key.trim(), value.trim()) {
            ("Hidden", "true") | ("X-GNOME-Autostart-enabled", "false") => return false,
            _ => {}
        }
    }
    true
}

/// The status the files say, the user's entry overriding the system's.
pub(super) fn status_of(user: Option<&str>, system: Option<&str>) -> LoginItemStatus {
    match user.or(system) {
        Some(contents) if entry_enabled(contents) => LoginItemStatus::Enabled,
        _ => LoginItemStatus::Disabled,
    }
}

fn read_bounded(path: &Path) -> io::Result<Option<String>> {
    let file = match File::open(path) {
        Ok(file) => file,
        Err(error) if error.kind() == io::ErrorKind::NotFound => return Ok(None),
        Err(error) => return Err(error),
    };
    if !file.metadata()?.is_file() {
        return Ok(None);
    }
    let mut contents = String::new();
    file.take(ENTRY_MAX_BYTES)
        .read_to_string(&mut contents)
        .map(|_| Some(contents))
}

fn io_error(error: io::Error) -> SystemError {
    match error.kind() {
        io::ErrorKind::PermissionDenied => SystemError::Denied,
        _ => SystemError::Failed(format!("the autostart entry: {error}")),
    }
}

fn file_name(id: &str) -> String {
    format!("{id}.desktop")
}

fn system_entry(folders: &Folders, id: &str) -> io::Result<Option<String>> {
    for dir in &folders.system {
        if let Some(contents) = read_bounded(&dir.join(file_name(id)))? {
            return Ok(Some(contents));
        }
    }
    Ok(None)
}

/// The autostart status of the unsandboxed app `id`.
pub(super) fn file_status(id: &str) -> Result<LoginItemStatus, SystemError> {
    let folders = Folders::from_env()?;
    let user = read_bounded(&folders.user.join(file_name(id))).map_err(io_error)?;
    let system = match user {
        Some(_) => None,
        None => system_entry(&folders, id).map_err(io_error)?,
    };
    Ok(status_of(user.as_deref(), system.as_deref()))
}

/// Writes or removes the unsandboxed app's entry, then reads the status back.
pub(super) fn set_file(
    id: &str,
    name: &str,
    enabled: bool,
) -> Result<LoginItemStatus, SystemError> {
    let folders = Folders::from_env()?;
    let target = folders.user.join(file_name(id));
    if enabled {
        let exe = executable()?;
        write_atomically(&folders.user, &target, &entry(name, &exe)?).map_err(io_error)?;
    } else if system_entry(&folders, id).map_err(io_error)?.is_some() {
        write_atomically(&folders.user, &target, &hidden_entry(name)).map_err(io_error)?;
    } else {
        match fs::remove_file(&target) {
            Ok(()) => {}
            Err(error) if error.kind() == io::ErrorKind::NotFound => {}
            Err(error) => return Err(io_error(error)),
        }
    }
    file_status(id)
}

/// What to start at login: the AppImage when running from one, else this executable.
pub(super) fn executable() -> Result<PathBuf, SystemError> {
    let exe = std::env::current_exe()
        .and_then(fs::canonicalize)
        .map_err(|_| SystemError::Unavailable("the path of the running executable".into()))?;
    let absolute = |name: &str| {
        std::env::var_os(name)
            .map(PathBuf::from)
            .filter(|path| path.is_absolute())
    };
    let image = absolute("APPIMAGE").filter(|image| image.is_file());
    let mount = absolute("APPDIR").and_then(|dir| fs::canonicalize(dir).ok());
    Ok(launcher(exe, image, mount.as_deref()))
}

/// `image` when `exe`, canonical, runs from the AppImage's canonical mount `mount`; else `exe`.
/// The AppImage runtime exports `APPIMAGE` and `APPDIR` to every child, so a program started
/// from inside another AppImage inherits both and is not inside that mount.
fn launcher(exe: PathBuf, image: Option<PathBuf>, mount: Option<&Path>) -> PathBuf {
    match (image, mount) {
        (Some(image), Some(mount)) if mount.parent().is_some() && exe.starts_with(mount) => image,
        _ => exe,
    }
}

/// Replaces `target` in `dir` with `contents` through a private temporary file and a rename,
/// so a reader never sees half an entry.
pub(super) fn write_atomically(dir: &Path, target: &Path, contents: &str) -> io::Result<()> {
    fs::DirBuilder::new()
        .recursive(true)
        .mode(0o700)
        .create(dir)?;
    let nanos = SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .map_or(0, |elapsed| elapsed.as_nanos());
    let temporary = dir.join(format!(".{}.{nanos}.tmp", std::process::id()));
    let written = (|| {
        let mut file = OpenOptions::new()
            .write(true)
            .create_new(true)
            .mode(0o600)
            .open(&temporary)?;
        file.write_all(contents.as_bytes())?;
        file.sync_all()?;
        fs::rename(&temporary, target)
    })();
    if written.is_err() {
        let _ = fs::remove_file(&temporary);
    }
    written
}

/// The last answer the Background portal gave, kept in `config`; `Disabled` when it was never
/// asked.
pub(super) fn portal_status(config: &Path) -> Result<LoginItemStatus, SystemError> {
    let saved = read_bounded(&config.join(STATE_FILE)).map_err(io_error)?;
    Ok(match saved.as_deref().map(str::trim) {
        Some("enabled") => LoginItemStatus::Enabled,
        _ => LoginItemStatus::Disabled,
    })
}

fn save_portal_status(config: &Path, enabled: bool) -> Result<(), SystemError> {
    let text = if enabled { "enabled\n" } else { "disabled\n" };
    write_atomically(config, &config.join(STATE_FILE), text).map_err(io_error)
}

/// Asks the Background portal to start the app at login, or not, and keeps its answer.
pub(super) async fn set_portal(
    connection: zbus::Connection,
    config: PathBuf,
    name: String,
    enabled: bool,
    parent: Option<WindowIdentifier>,
) -> Result<LoginItemStatus, SystemError> {
    let command = executable()?
        .to_str()
        .map(str::to_owned)
        .ok_or(SystemError::Unavailable(
            "an executable path in UTF-8".into(),
        ))?;
    let portal_error = |error: ashpd::Error| match bus::portal_fault(&error) {
        Fault::NoBus | Fault::Missing => SystemError::Unavailable(PORTAL_MISSING.into()),
        Fault::Denied | Fault::Cancelled => SystemError::Denied,
        Fault::Other => SystemError::Failed(format!("Background portal: {error}")),
    };
    let proxy = BackgroundProxy::with_connection(connection)
        .await
        .map_err(portal_error)?;
    let options = BackgroundRequestOptions::default()
        .set_reason(name.as_str())
        .set_auto_start(enabled)
        .set_dbus_activatable(false)
        .set_command([command]);
    let answer = proxy
        .request_background(parent.as_ref(), options)
        .await
        .and_then(|request| request.response())
        .map_err(portal_error)?;
    save_portal_status(&config, answer.auto_start())?;
    match (enabled, answer.auto_start()) {
        (true, false) => Err(SystemError::Denied),
        (_, true) => Ok(LoginItemStatus::Enabled),
        (false, false) => Ok(LoginItemStatus::Disabled),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn an_appimage_is_started_only_when_this_executable_runs_from_its_mount() {
        let image = || Some(PathBuf::from("/home/ana/Apps/Notes.AppImage"));
        let inside = PathBuf::from("/tmp/.mount_NotesX/usr/bin/notes");
        let outside = PathBuf::from("/home/ana/src/notes/target/debug/notes");
        let mount = Path::new("/tmp/.mount_NotesX");
        assert_eq!(
            launcher(inside.clone(), image(), Some(mount)),
            PathBuf::from("/home/ana/Apps/Notes.AppImage")
        );
        assert_eq!(launcher(outside.clone(), image(), Some(mount)), outside);
        assert_eq!(launcher(inside.clone(), image(), None), inside);
        assert_eq!(launcher(inside.clone(), None, Some(mount)), inside);
        assert_eq!(
            launcher(outside.clone(), image(), Some(Path::new("/"))),
            outside
        );
        assert_eq!(
            launcher(
                PathBuf::from("/tmp/.mount_NotesXY/usr/bin/notes"),
                image(),
                Some(mount)
            ),
            PathBuf::from("/tmp/.mount_NotesXY/usr/bin/notes")
        );
    }

    #[test]
    fn exec_args_are_quoted_then_string_escaped() {
        assert_eq!(exec_arg("/usr/bin/notes").unwrap(), "/usr/bin/notes");
        assert_eq!(
            exec_arg("/opt/My App/notes").unwrap(),
            r#""/opt/My App/notes""#
        );
        assert_eq!(exec_arg("/a\"b").unwrap(), r#""/a\\"b""#);
        assert_eq!(exec_arg("/a`b$c").unwrap(), r#""/a\\`b\\$c""#);
        assert_eq!(exec_arg("/a\\b").unwrap(), r#""/a\\\\b""#);
        assert_eq!(exec_arg("/100%/x").unwrap(), r#""/100%%/x""#);
        assert_eq!(exec_arg("/a'b=c;d#e").unwrap(), r#""/a'b=c;d#e""#);
        assert_eq!(exec_arg("/caf\u{e9}").unwrap(), "\"/caf\u{e9}\"");
    }

    #[test]
    fn exec_args_with_control_characters_are_refused() {
        assert_eq!(exec_arg("/a\nb"), None);
        assert_eq!(exec_arg("/a\tb"), None);
        assert_eq!(exec_arg("/a\rb"), None);
        assert_eq!(exec_arg("/a\u{7f}b"), None);
        assert_eq!(exec_arg(""), None);
    }

    #[test]
    fn the_entry_starts_the_absolute_executable() {
        let entry = entry("Notes \\ Co", Path::new("/opt/notes/bin/notes")).unwrap();
        assert!(entry.starts_with("[Desktop Entry]\n"));
        assert!(entry.contains("\nType=Application\n"));
        assert!(entry.contains("\nName=Notes \\\\ Co\n"));
        assert!(entry.contains("\nExec=/opt/notes/bin/notes\n"));
        assert!(entry_enabled(&entry));
    }

    #[test]
    fn an_executable_path_an_entry_cannot_hold_is_refused() {
        assert!(matches!(
            entry("Notes", Path::new("relative/notes")),
            Err(SystemError::Unavailable(_))
        ));
        assert!(matches!(
            entry("Notes", Path::new("/opt/no\ntes")),
            Err(SystemError::Unavailable(_))
        ));
    }

    #[test]
    fn hidden_and_gnome_disabled_entries_are_off() {
        assert!(!entry_enabled(&hidden_entry("Notes")));
        assert!(!entry_enabled(
            "[Desktop Entry]\nExec=x\nX-GNOME-Autostart-enabled=false\n"
        ));
        assert!(entry_enabled("[Desktop Entry]\nExec=x\nHidden=false\n"));
        assert!(entry_enabled(
            "[Desktop Entry]\nExec=x\n[Desktop Action quit]\nHidden=true\n"
        ));
        assert!(entry_enabled(
            "# comment\n[Desktop Entry]\n Hidden = false \n"
        ));
    }

    #[test]
    fn the_users_entry_overrides_the_systems() {
        let on = "[Desktop Entry]\nExec=x\n";
        let off = "[Desktop Entry]\nHidden=true\n";
        assert_eq!(status_of(None, None), LoginItemStatus::Disabled);
        assert_eq!(status_of(Some(on), None), LoginItemStatus::Enabled);
        assert_eq!(status_of(None, Some(on)), LoginItemStatus::Enabled);
        assert_eq!(status_of(Some(off), Some(on)), LoginItemStatus::Disabled);
        assert_eq!(status_of(Some(on), Some(off)), LoginItemStatus::Enabled);
    }

    #[test]
    fn folders_follow_the_base_directory_spec() {
        let folders = Folders::new(Some(Path::new("/home/u")), None, None).unwrap();
        assert_eq!(folders.user, Path::new("/home/u/.config/autostart"));
        assert_eq!(folders.system, [PathBuf::from("/etc/xdg/autostart")]);

        let folders = Folders::new(
            Some(Path::new("/home/u")),
            Some(Path::new("/cfg")),
            Some("relative:/opt/xdg::/usr/etc/xdg"),
        )
        .unwrap();
        assert_eq!(folders.user, Path::new("/cfg/autostart"));
        assert_eq!(
            folders.system,
            [
                PathBuf::from("/opt/xdg/autostart"),
                PathBuf::from("/usr/etc/xdg/autostart")
            ]
        );

        let relative = Folders::new(Some(Path::new("/home/u")), Some(Path::new("cfg")), None);
        assert_eq!(
            relative.unwrap().user,
            Path::new("/home/u/.config/autostart")
        );
        assert!(matches!(
            Folders::new(None, None, None),
            Err(SystemError::Unavailable(_))
        ));
    }

    #[test]
    fn an_atomic_write_replaces_the_file_privately_and_leaves_no_temporary() {
        use std::os::unix::fs::PermissionsExt;

        let dir = std::env::temp_dir().join(format!(
            "pelage-autostart-{}-{}",
            std::process::id(),
            SystemTime::now()
                .duration_since(UNIX_EPOCH)
                .unwrap()
                .as_nanos()
        ));
        let target = dir.join("autostart").join("com.example.notes.desktop");
        let folder = target.parent().unwrap();
        write_atomically(folder, &target, "one").unwrap();
        write_atomically(folder, &target, "two").unwrap();
        assert_eq!(fs::read_to_string(&target).unwrap(), "two");
        let mode = fs::metadata(&target).unwrap().permissions().mode() & 0o777;
        assert_eq!(mode, 0o600);
        assert_eq!(fs::read_dir(folder).unwrap().count(), 1);

        assert_eq!(portal_status(&dir).unwrap(), LoginItemStatus::Disabled);
        save_portal_status(&dir, true).unwrap();
        assert_eq!(portal_status(&dir).unwrap(), LoginItemStatus::Enabled);
        save_portal_status(&dir, false).unwrap();
        assert_eq!(portal_status(&dir).unwrap(), LoginItemStatus::Disabled);
        fs::remove_dir_all(&dir).unwrap();
    }
}
