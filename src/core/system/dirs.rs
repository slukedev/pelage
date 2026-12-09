//! Where the app keeps its files, from the inputs each OS gives, and creating those folders so
//! only the user can read them.

use std::fs;
use std::io;
use std::path::{Path, PathBuf};

use super::SystemError;

/// The app's own folders. Each is created on first use; on Unix only the user can open them
/// (mode `0700`).
#[derive(Clone, Debug, PartialEq, Eq, Hash)]
#[non_exhaustive]
pub struct AppDirs {
    /// Settings the user would miss: kept and, where the platform does, backed up.
    pub config: PathBuf,
    /// Documents and databases the app owns.
    pub data: PathBuf,
    /// Anything the app can rebuild; the OS may delete it when space runs low.
    pub cache: PathBuf,
    pub logs: PathBuf,
}

impl AppDirs {
    fn all(&self) -> [&Path; 4] {
        [&self.config, &self.data, &self.cache, &self.logs]
    }
}

/// An absolute Unix path, judged by its text so the answer is the same on every host.
fn unix_absolute(path: &Path) -> bool {
    path.as_os_str().as_encoded_bytes().first() == Some(&b'/')
}

/// An absolute Windows path (`C:\...` or `\\server\...`), judged by its text so the answer is
/// the same on every host.
#[cfg_attr(not(target_os = "windows"), allow(dead_code))]
fn windows_absolute(path: &Path) -> bool {
    let bytes = path.as_os_str().as_encoded_bytes();
    match bytes {
        [drive, b':', separator, ..] => {
            drive.is_ascii_alphabetic() && matches!(separator, b'\\' | b'/')
        }
        [b'\\', b'\\', ..] => true,
        _ => false,
    }
}

#[cfg_attr(target_os = "linux", allow(dead_code))]
fn require(absolute: bool, what: &'static str) -> Result<(), SystemError> {
    if absolute {
        Ok(())
    } else {
        Err(SystemError::Unavailable(format!("{what} is not absolute")))
    }
}

/// macOS and iOS: under the Library folder (`~/Library`, or the container's on iOS and in the
/// macOS sandbox). Config and data share `Application Support`; cache is `Caches`, logs `Logs`.
/// macOS passes the app id so apps sharing a Library stay apart; iOS passes `None`, its
/// container being the app's alone.
#[cfg_attr(not(any(target_os = "macos", target_os = "ios")), allow(dead_code))]
pub fn apple_dirs(library: &Path, id: Option<&str>) -> Result<AppDirs, SystemError> {
    require(unix_absolute(library), "the Library folder")?;
    let under = |folder: &str| {
        let base = library.join(folder);
        match id {
            Some(id) => base.join(id),
            None => base,
        }
    };
    let support = under("Application Support");
    Ok(AppDirs {
        config: support.clone(),
        data: support,
        cache: under("Caches"),
        logs: under("Logs"),
    })
}

/// What the XDG Base Directory spec reads: `$HOME` and the `XDG_*_HOME` variables.
#[cfg_attr(not(target_os = "linux"), allow(dead_code))]
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct XdgEnv {
    pub home: Option<PathBuf>,
    pub config_home: Option<PathBuf>,
    pub data_home: Option<PathBuf>,
    pub cache_home: Option<PathBuf>,
    pub state_home: Option<PathBuf>,
}

/// Linux: `$XDG_CONFIG_HOME/<id>`, `$XDG_DATA_HOME/<id>`, `$XDG_CACHE_HOME/<id>` and
/// `$XDG_STATE_HOME/<id>` for logs. A variable that is unset, empty or relative is ignored, as
/// the spec says, and its default under `$HOME` is used.
#[cfg_attr(not(target_os = "linux"), allow(dead_code))]
pub fn xdg_dirs(env: &XdgEnv, id: &str) -> Result<AppDirs, SystemError> {
    let home = env.home.as_deref().filter(|home| unix_absolute(home));
    let base = |set: &Option<PathBuf>, default: &str| -> Result<PathBuf, SystemError> {
        match set.as_deref().filter(|set| unix_absolute(set)) {
            Some(set) => Ok(set.join(id)),
            None => home.map(|home| home.join(default).join(id)).ok_or_else(|| {
                SystemError::Unavailable("no absolute home directory ($HOME)".into())
            }),
        }
    };
    Ok(AppDirs {
        config: base(&env.config_home, ".config")?,
        data: base(&env.data_home, ".local/share")?,
        cache: base(&env.cache_home, ".cache")?,
        logs: base(&env.state_home, ".local/state")?,
    })
}

/// Windows: `<roaming>\<id>\config` and `\data` under the Roaming AppData folder,
/// `<local>\<id>\cache` and `\logs` under the Local one. The id names the folder, not the
/// display name, so it holds no character Windows refuses; an id whose first part is a DOS
/// device name (`con`, `nul`, `com1`...) is refused.
#[cfg_attr(not(target_os = "windows"), allow(dead_code))]
pub fn windows_dirs(roaming: &Path, local: &Path, id: &str) -> Result<AppDirs, SystemError> {
    require(windows_absolute(roaming), "the Roaming AppData folder")?;
    require(windows_absolute(local), "the Local AppData folder")?;
    let first = id.split('.').next().unwrap_or_default();
    let reserved = matches!(
        first.to_ascii_lowercase().as_str(),
        "con" | "prn" | "aux" | "nul"
    ) || {
        let lower = first.to_ascii_lowercase();
        (lower.starts_with("com") || lower.starts_with("lpt"))
            && lower.len() == 4
            && lower.as_bytes()[3].is_ascii_digit()
    };
    if reserved {
        return Err(SystemError::InvalidInput(
            "the app id starts with a name Windows reserves for a device",
        ));
    }
    Ok(AppDirs {
        config: roaming.join(id).join("config"),
        data: roaming.join(id).join("data"),
        cache: local.join(id).join("cache"),
        logs: local.join(id).join("logs"),
    })
}

/// Android: `files/config` and `files/data` under `Context.getFilesDir`, the cache in
/// `getCacheDir`, logs in `getNoBackupFilesDir/logs` so they are never backed up.
#[cfg_attr(not(target_os = "android"), allow(dead_code))]
pub fn android_dirs(files: &Path, cache: &Path, no_backup: &Path) -> Result<AppDirs, SystemError> {
    require(unix_absolute(files), "the files folder")?;
    require(unix_absolute(cache), "the cache folder")?;
    require(unix_absolute(no_backup), "the no-backup folder")?;
    Ok(AppDirs {
        config: files.join("config"),
        data: files.join("data"),
        cache: cache.to_path_buf(),
        logs: no_backup.join("logs"),
    })
}

/// Creates each of `dirs` with [`create_private_dir`]. Blocking file-system work: a few local
/// `mkdir` and `stat` calls.
pub fn create_app_dirs(dirs: &AppDirs) -> Result<(), SystemError> {
    dirs.all().into_iter().try_for_each(create_private_dir)
}

/// Creates `path` and any missing parents, then makes sure `path` itself is a real directory
/// (not a symbolic link, not a file) that only the user can open: mode `0700` on Unix, tightened
/// if it already existed wider. Symbolic links above `path` are followed, since a user may link
/// `~/.config` elsewhere; at `path` itself one is refused.
pub fn create_private_dir(path: &Path) -> Result<(), SystemError> {
    let failed = |error: io::Error| SystemError::Failed(format!("{}: {error}", path.display()));
    let mut builder = fs::DirBuilder::new();
    builder.recursive(true);
    #[cfg(unix)]
    std::os::unix::fs::DirBuilderExt::mode(&mut builder, 0o700);
    builder.create(path).map_err(failed)?;

    let link = fs::symlink_metadata(path).map_err(failed)?;
    if link.file_type().is_symlink() {
        return Err(SystemError::Failed(format!(
            "{} is a symbolic link, not a directory",
            path.display()
        )));
    }
    if !link.is_dir() {
        return Err(SystemError::Failed(format!(
            "{} is not a directory",
            path.display()
        )));
    }
    #[cfg(unix)]
    restrict(path, &link).map_err(failed)?;
    Ok(())
}

/// Sets mode `0700` through a handle to the directory checked to be the one `link` describes, so
/// a link swapped in after the check is never followed.
#[cfg(unix)]
fn restrict(path: &Path, link: &fs::Metadata) -> io::Result<()> {
    use std::os::unix::fs::{MetadataExt, PermissionsExt};

    let dir = fs::File::open(path)?;
    let opened = dir.metadata()?;
    if !opened.is_dir() || opened.dev() != link.dev() || opened.ino() != link.ino() {
        return Err(io::Error::other(
            "the directory changed while it was checked",
        ));
    }
    if opened.mode() & 0o777 != 0o700 {
        dir.set_permissions(fs::Permissions::from_mode(0o700))?;
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::super::testing::TempDir;
    use super::*;

    const ID: &str = "com.example.notes";

    #[test]
    fn macos_dirs_are_under_library_with_the_id() {
        let library = Path::new("/Users/me/Library");
        let dirs = apple_dirs(library, Some(ID)).unwrap();
        let support = library.join("Application Support").join(ID);
        assert_eq!(
            dirs,
            AppDirs {
                config: support.clone(),
                data: support,
                cache: library.join("Caches").join(ID),
                logs: library.join("Logs").join(ID),
            }
        );
    }

    #[test]
    fn ios_dirs_are_the_containers_own() {
        let library = Path::new("/var/mobile/Containers/Data/Application/X/Library");
        let dirs = apple_dirs(library, None).unwrap();
        assert_eq!(dirs.cache, library.join("Caches"));
        assert_eq!(dirs.data, library.join("Application Support"));
    }

    #[test]
    fn a_relative_library_is_unavailable() {
        assert_eq!(
            apple_dirs(Path::new("Library"), Some(ID)),
            Err(SystemError::Unavailable(
                "the Library folder is not absolute".into()
            ))
        );
    }

    fn home_only() -> XdgEnv {
        XdgEnv {
            home: Some("/home/me".into()),
            ..XdgEnv::default()
        }
    }

    #[test]
    fn xdg_defaults_are_under_home() {
        let dirs = xdg_dirs(&home_only(), ID).unwrap();
        let home = Path::new("/home/me");
        assert_eq!(
            dirs,
            AppDirs {
                config: home.join(".config").join(ID),
                data: home.join(".local/share").join(ID),
                cache: home.join(".cache").join(ID),
                logs: home.join(".local/state").join(ID),
            }
        );
    }

    #[test]
    fn absolute_xdg_variables_win() {
        let env = XdgEnv {
            config_home: Some("/cfg".into()),
            data_home: Some("/data".into()),
            cache_home: Some("/cache".into()),
            state_home: Some("/state".into()),
            ..home_only()
        };
        let dirs = xdg_dirs(&env, ID).unwrap();
        assert_eq!(dirs.config, Path::new("/cfg").join(ID));
        assert_eq!(dirs.data, Path::new("/data").join(ID));
        assert_eq!(dirs.cache, Path::new("/cache").join(ID));
        assert_eq!(dirs.logs, Path::new("/state").join(ID));
    }

    #[test]
    fn relative_and_empty_xdg_variables_are_ignored() {
        let env = XdgEnv {
            config_home: Some("relative/cfg".into()),
            data_home: Some("".into()),
            cache_home: Some("./cache".into()),
            state_home: Some("~/state".into()),
            ..home_only()
        };
        assert_eq!(xdg_dirs(&env, ID), xdg_dirs(&home_only(), ID));
    }

    #[test]
    fn xdg_without_a_home_works_only_when_every_variable_is_set() {
        let all_set = XdgEnv {
            home: None,
            config_home: Some("/c".into()),
            data_home: Some("/d".into()),
            cache_home: Some("/k".into()),
            state_home: Some("/s".into()),
        };
        assert!(xdg_dirs(&all_set, ID).is_ok());
        let missing_state = XdgEnv {
            state_home: None,
            ..all_set
        };
        assert_eq!(
            xdg_dirs(&missing_state, ID),
            Err(SystemError::Unavailable(
                "no absolute home directory ($HOME)".into()
            ))
        );
    }

    #[test]
    fn a_relative_home_is_no_home() {
        let env = XdgEnv {
            home: Some("me".into()),
            ..XdgEnv::default()
        };
        assert!(matches!(
            xdg_dirs(&env, ID),
            Err(SystemError::Unavailable(_))
        ));
    }

    #[test]
    fn windows_dirs_split_roaming_and_local() {
        let roaming = Path::new(r"C:\Users\me\AppData\Roaming");
        let local = Path::new(r"C:\Users\me\AppData\Local");
        let dirs = windows_dirs(roaming, local, ID).unwrap();
        assert_eq!(dirs.config, roaming.join(ID).join("config"));
        assert_eq!(dirs.data, roaming.join(ID).join("data"));
        assert_eq!(dirs.cache, local.join(ID).join("cache"));
        assert_eq!(dirs.logs, local.join(ID).join("logs"));
    }

    #[test]
    fn windows_accepts_unc_and_forward_slash_roots() {
        assert!(windows_dirs(Path::new(r"\\srv\home"), Path::new("D:/local"), ID).is_ok());
    }

    #[test]
    fn windows_refuses_relative_roots() {
        for root in ["AppData", r"C:AppData", r"\AppData", "/home/me"] {
            assert!(
                matches!(
                    windows_dirs(Path::new(root), Path::new(r"C:\L"), ID),
                    Err(SystemError::Unavailable(_))
                ),
                "{root}"
            );
        }
    }

    #[test]
    fn windows_refuses_ids_named_like_devices() {
        let (r, l) = (Path::new(r"C:\R"), Path::new(r"C:\L"));
        for id in ["con.example", "NUL.x", "com1.app", "Lpt9.app", "aux.b"] {
            assert_eq!(
                windows_dirs(r, l, id),
                Err(SystemError::InvalidInput(
                    "the app id starts with a name Windows reserves for a device"
                )),
                "{id}"
            );
        }
        for id in ["com.example", "console.app", "comx.app", "lpt.app"] {
            assert!(windows_dirs(r, l, id).is_ok(), "{id}");
        }
    }

    #[test]
    fn android_dirs_keep_logs_out_of_backups() {
        let files = Path::new("/data/user/0/com.example/files");
        let cache = Path::new("/data/user/0/com.example/cache");
        let no_backup = Path::new("/data/user/0/com.example/no_backup");
        let dirs = android_dirs(files, cache, no_backup).unwrap();
        assert_eq!(dirs.config, files.join("config"));
        assert_eq!(dirs.data, files.join("data"));
        assert_eq!(dirs.cache, cache);
        assert_eq!(dirs.logs, no_backup.join("logs"));
        assert!(android_dirs(Path::new("files"), cache, no_backup).is_err());
    }

    #[test]
    fn creating_a_private_dir_makes_missing_parents() {
        let temp = TempDir::new();
        let path = temp.path().join("a/b/c");
        assert_eq!(create_private_dir(&path), Ok(()));
        assert!(path.is_dir());
        assert_eq!(create_private_dir(&path), Ok(()));
    }

    #[cfg(unix)]
    #[test]
    fn creating_app_dirs_creates_all_four() {
        let temp = TempDir::new();
        let env = XdgEnv {
            home: Some(temp.path().to_path_buf()),
            ..XdgEnv::default()
        };
        let dirs = xdg_dirs(&env, ID).unwrap();
        assert_eq!(create_app_dirs(&dirs), Ok(()));
        assert!(dirs.all().iter().all(|dir| dir.is_dir()));
    }

    #[test]
    fn a_file_in_the_way_is_refused() {
        let temp = TempDir::new();
        let path = temp.path().join("file");
        fs::write(&path, b"x").unwrap();
        assert!(matches!(
            create_private_dir(&path),
            Err(SystemError::Failed(_))
        ));
    }

    #[cfg(unix)]
    #[test]
    fn a_new_private_dir_is_owner_only() {
        use std::os::unix::fs::PermissionsExt;

        let temp = TempDir::new();
        let path = temp.path().join("app");
        create_private_dir(&path).unwrap();
        let mode = fs::metadata(&path).unwrap().permissions().mode();
        assert_eq!(mode & 0o777, 0o700);
    }

    #[cfg(unix)]
    #[test]
    fn an_existing_wider_dir_is_tightened() {
        use std::os::unix::fs::PermissionsExt;

        let temp = TempDir::new();
        let path = temp.path().join("app");
        fs::create_dir(&path).unwrap();
        fs::set_permissions(&path, fs::Permissions::from_mode(0o755)).unwrap();
        create_private_dir(&path).unwrap();
        let mode = fs::metadata(&path).unwrap().permissions().mode();
        assert_eq!(mode & 0o777, 0o700);
    }

    #[cfg(unix)]
    #[test]
    fn a_symlink_to_a_dir_is_refused_and_its_target_untouched() {
        use std::os::unix::fs::PermissionsExt;

        let temp = TempDir::new();
        let target = temp.path().join("elsewhere");
        fs::create_dir(&target).unwrap();
        fs::set_permissions(&target, fs::Permissions::from_mode(0o755)).unwrap();
        let link = temp.path().join("app");
        std::os::unix::fs::symlink(&target, &link).unwrap();
        let error = create_private_dir(&link).unwrap_err();
        assert!(
            matches!(&error, SystemError::Failed(text) if text.contains("symbolic link")),
            "{error:?}"
        );
        let mode = fs::metadata(&target).unwrap().permissions().mode();
        assert_eq!(mode & 0o777, 0o755);
    }

    #[cfg(unix)]
    #[test]
    fn a_dangling_symlink_is_refused() {
        let temp = TempDir::new();
        let link = temp.path().join("app");
        std::os::unix::fs::symlink(temp.path().join("missing"), &link).unwrap();
        assert!(matches!(
            create_private_dir(&link),
            Err(SystemError::Failed(_))
        ));
    }

    #[cfg(unix)]
    #[test]
    fn a_symlinked_parent_is_followed() {
        let temp = TempDir::new();
        let real = temp.path().join("real");
        fs::create_dir(&real).unwrap();
        let linked = temp.path().join("linked");
        std::os::unix::fs::symlink(&real, &linked).unwrap();
        assert_eq!(create_private_dir(&linked.join("app")), Ok(()));
        assert!(real.join("app").is_dir());
    }
}
