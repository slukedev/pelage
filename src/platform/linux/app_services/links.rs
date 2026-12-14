//! Opening links in other apps, and claiming URL schemes for this one.
//!
//! A link opens through the OpenURI portal, which works inside a sandbox, else through
//! `xdg-open`. An unsandboxed app with no installed desktop entry claims its schemes with a
//! desktop entry of its own in `$XDG_DATA_HOME/applications`, listed under
//! `[Added Associations]` in `$XDG_CONFIG_HOME/mimeapps.list`, as the MIME applications spec
//! lets a program add itself without taking a default the user chose.

use std::fs;
use std::io::{self, Read};
use std::path::{Path, PathBuf};
use std::process::{Command, Stdio};
use std::time::Duration;

use ashpd::desktop::open_uri::OpenFileRequest;
use gpui::BackgroundExecutor;

use super::autostart::{exec_arg, executable, string_value, write_atomically};
use super::bus::{self, Fault};
use crate::core::system::SystemError;

/// How long `xdg-open` may take before the link counts as handed over: some handlers keep it
/// running until the browser they started exits.
const XDG_OPEN_WAIT: Duration = Duration::from_secs(5);
/// The most of `mimeapps.list` or a desktop entry read back.
const FILE_MAX_BYTES: u64 = 256 * 1024;
const ASSOCIATIONS: &str = "[Added Associations]";

/// Opens `url`, already checked, with the portal, else `xdg-open`.
pub(super) async fn open_url(url: String, executor: BackgroundExecutor) -> Result<(), SystemError> {
    let uri = ashpd::Uri::parse(&url)
        .map_err(|_| SystemError::InvalidInput("the link is not a valid URL"))?;
    let portal = bus::within(
        &executor,
        bus::PROMPT_TIMEOUT,
        "the OpenURI portal",
        async {
            OpenFileRequest::default()
                .ask(false)
                .send_uri(&uri)
                .await
                .and_then(|request| request.response())
                .map_err(|error| match bus::portal_fault(&error) {
                    Fault::NoBus | Fault::Missing => {
                        SystemError::Unavailable("the OpenURI portal".into())
                    }
                    Fault::Denied | Fault::Cancelled => SystemError::Denied,
                    Fault::Other => SystemError::Failed("the OpenURI portal failed".into()),
                })
        },
    )
    .await;
    match portal {
        Err(SystemError::Unavailable(_)) if !ashpd::is_sandboxed() => {
            xdg_open(&url, &executor).await
        }
        other => other,
    }
}

async fn xdg_open(url: &str, executor: &BackgroundExecutor) -> Result<(), SystemError> {
    let mut child = Command::new("xdg-open")
        .arg(url)
        .stdin(Stdio::null())
        .stdout(Stdio::null())
        .stderr(Stdio::null())
        .spawn()
        .map_err(|_| SystemError::Unavailable("the OpenURI portal or xdg-open".into()))?;
    let started = std::time::Instant::now();
    loop {
        match child.try_wait() {
            Ok(Some(status)) if status.success() => return Ok(()),
            // xdg-open's exit status 3 is "no tool found", 4 "the action failed".
            Ok(Some(_)) => return Err(SystemError::Failed("no app opened the link".into())),
            Ok(None) if started.elapsed() >= XDG_OPEN_WAIT => {
                // Still running: it found a handler that keeps it waiting. Reap it later.
                std::thread::spawn(move || child.wait());
                return Ok(());
            }
            Ok(None) => executor.timer(Duration::from_millis(50)).await,
            Err(_) => return Err(SystemError::Failed("xdg-open failed".into())),
        }
    }
}

/// Where desktop entries and `mimeapps.list` are, from the XDG base directory variables.
pub(super) struct Places {
    pub data_home: PathBuf,
    pub data_dirs: Vec<PathBuf>,
    pub config_home: PathBuf,
}

impl Places {
    fn from_env() -> Result<Self, SystemError> {
        let absolute = |name: &str| {
            std::env::var_os(name)
                .map(PathBuf::from)
                .filter(|path| path.is_absolute())
        };
        let home = absolute("HOME")
            .ok_or_else(|| SystemError::Unavailable("no absolute home directory ($HOME)".into()))?;
        let mut data_dirs: Vec<PathBuf> = std::env::var("XDG_DATA_DIRS")
            .unwrap_or_default()
            .split(':')
            .map(PathBuf::from)
            .filter(|path| path.is_absolute())
            .collect();
        if data_dirs.is_empty() {
            data_dirs = vec!["/usr/local/share".into(), "/usr/share".into()];
        }
        Ok(Self {
            data_home: absolute("XDG_DATA_HOME").unwrap_or_else(|| home.join(".local/share")),
            data_dirs,
            config_home: absolute("XDG_CONFIG_HOME").unwrap_or_else(|| home.join(".config")),
        })
    }
}

/// Claims `schemes` for this executable unless an installed package's desktop entry does.
pub(super) fn register(id: &str, name: &str, schemes: &[String]) -> Result<(), SystemError> {
    if ashpd::is_sandboxed() {
        return Ok(());
    }
    let places = Places::from_env()?;
    let file = format!("{id}.desktop");
    if places
        .data_dirs
        .iter()
        .any(|dir| dir.join("applications").join(&file).is_file())
    {
        return Ok(());
    }
    let applications = places.data_home.join("applications");
    let entry = scheme_entry(name, &executable()?, schemes)?;
    write_atomically(&applications, &applications.join(&file), &entry).map_err(io_error)?;
    let list = places.config_home.join("mimeapps.list");
    let current = read_bounded(&list).map_err(io_error)?.unwrap_or_default();
    if let Some(updated) = with_associations(&current, &file, schemes) {
        write_atomically(&places.config_home, &list, &updated).map_err(io_error)?;
    }
    Ok(())
}

/// A desktop entry that opens `schemes` links with `exe`, kept out of menus.
pub(super) fn scheme_entry(
    name: &str,
    exe: &Path,
    schemes: &[String],
) -> Result<String, SystemError> {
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
    let types: String = schemes
        .iter()
        .map(|scheme| format!("x-scheme-handler/{scheme};"))
        .collect();
    Ok(format!(
        "[Desktop Entry]\nType=Application\nName={name}\nExec={exec} %u\nTerminal=false\n\
         NoDisplay=true\nMimeType={types}\n"
    ))
}

/// `list` with `file` first among the handlers of each scheme in `[Added Associations]`, or
/// `None` when it already is. Every other line is kept as it was.
pub(super) fn with_associations(list: &str, file: &str, schemes: &[String]) -> Option<String> {
    let mut lines: Vec<String> = list.lines().map(str::to_owned).collect();
    let section = lines.iter().position(|line| line.trim() == ASSOCIATIONS);
    let (start, mut end) = match section {
        Some(start) => {
            let end = lines[start + 1..]
                .iter()
                .position(|line| line.trim_start().starts_with('['))
                .map_or(lines.len(), |offset| start + 1 + offset);
            (start, end)
        }
        None => {
            if lines.last().is_some_and(|line| !line.trim().is_empty()) {
                lines.push(String::new());
            }
            lines.push(ASSOCIATIONS.to_owned());
            (lines.len() - 1, lines.len())
        }
    };
    let mut changed = section.is_none();
    for scheme in schemes {
        let key = format!("x-scheme-handler/{scheme}");
        let found = (start + 1..end).find(|&index| {
            lines[index]
                .split_once('=')
                .is_some_and(|(name, _)| name.trim() == key)
        });
        match found {
            Some(index) => {
                let (_, value) = lines[index].split_once('=').unwrap_or_default();
                let others: Vec<&str> = value
                    .split(';')
                    .map(str::trim)
                    .filter(|handler| !handler.is_empty() && *handler != file)
                    .collect();
                let first = value.split(';').map(str::trim).next() == Some(file);
                if !first {
                    let mut handlers = vec![file];
                    handlers.extend(others);
                    lines[index] = format!("{key}={};", handlers.join(";"));
                    changed = true;
                }
            }
            None => {
                lines.insert(end, format!("{key}={file};"));
                end += 1;
                changed = true;
            }
        }
    }
    changed.then(|| {
        let mut text = lines.join("\n");
        text.push('\n');
        text
    })
}

fn read_bounded(path: &Path) -> io::Result<Option<String>> {
    let file = match fs::File::open(path) {
        Ok(file) => file,
        Err(error) if error.kind() == io::ErrorKind::NotFound => return Ok(None),
        Err(error) => return Err(error),
    };
    let mut text = String::new();
    file.take(FILE_MAX_BYTES).read_to_string(&mut text)?;
    Ok(Some(text))
}

fn io_error(error: io::Error) -> SystemError {
    SystemError::Failed(format!(
        "could not write the desktop entry: {}",
        error.kind()
    ))
}

#[cfg(test)]
mod tests {
    use super::*;

    fn schemes(list: &[&str]) -> Vec<String> {
        list.iter().map(|scheme| (*scheme).to_owned()).collect()
    }

    #[test]
    fn the_entry_opens_links_with_the_executable_out_of_menus() {
        let entry = scheme_entry(
            "Field Notes",
            Path::new("/opt/notes/notes app"),
            &schemes(&["notes", "notes-dev"]),
        )
        .unwrap();
        assert!(entry.contains("Exec=\"/opt/notes/notes app\" %u\n"));
        assert!(entry.contains("NoDisplay=true\n"));
        assert!(entry.contains("MimeType=x-scheme-handler/notes;x-scheme-handler/notes-dev;\n"));
        assert!(scheme_entry("Notes", Path::new("notes"), &schemes(&["notes"])).is_err());
    }

    #[test]
    fn an_empty_list_gains_the_section() {
        assert_eq!(
            with_associations("", "a.desktop", &schemes(&["notes"])).as_deref(),
            Some("[Added Associations]\nx-scheme-handler/notes=a.desktop;\n")
        );
    }

    #[test]
    fn the_app_goes_first_and_other_handlers_and_sections_stay() {
        let list = "[Default Applications]\nx-scheme-handler/notes=user.desktop;\n\n\
                    [Added Associations]\nx-scheme-handler/notes=other.desktop;a.desktop;\n\
                    text/plain=editor.desktop;\n[Removed Associations]\nimage/png=v.desktop;\n";
        let updated = with_associations(list, "a.desktop", &schemes(&["notes", "notes-dev"]))
            .expect("changed");
        assert_eq!(
            updated,
            "[Default Applications]\nx-scheme-handler/notes=user.desktop;\n\n\
             [Added Associations]\nx-scheme-handler/notes=a.desktop;other.desktop;\n\
             text/plain=editor.desktop;\nx-scheme-handler/notes-dev=a.desktop;\n\
             [Removed Associations]\nimage/png=v.desktop;\n"
        );
        assert_eq!(
            with_associations(&updated, "a.desktop", &schemes(&["notes", "notes-dev"])),
            None
        );
    }

    #[test]
    fn a_list_without_the_section_keeps_what_it_had() {
        let updated = with_associations(
            "[Default Applications]\ntext/plain=e.desktop;",
            "a.desktop",
            &schemes(&["notes"]),
        )
        .unwrap();
        assert_eq!(
            updated,
            "[Default Applications]\ntext/plain=e.desktop;\n\n[Added Associations]\n\
             x-scheme-handler/notes=a.desktop;\n"
        );
    }
}
