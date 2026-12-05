//! The pure half of `native_gpui::system` on Android: the status codes Kotlin's `AppServices`
//! answers with, how its text answers are read, and how shared files are staged where its
//! `FileProvider` can serve them. Compiled everywhere so the tests run on any host.

use std::collections::hash_map::RandomState;
use std::ffi::OsStr;
use std::fs;
use std::hash::{BuildHasher, Hasher};
use std::io;
use std::path::{Path, PathBuf};

use crate::core::system::{
    AppInfo, DeviceKind, NotificationPermission, ShareItem, SystemError, SystemInfo,
    create_private_dir, normalize_os_app_id,
};

/// `AppServices`' status codes; `AppServices.kt` declares the same numbers.
pub(crate) mod code {
    /// Done, or permission granted.
    pub(crate) const OK: i32 = 0;
    pub(crate) const DENIED: i32 = 1;
    pub(crate) const NOT_DETERMINED: i32 = 2;
    /// No activity is attached to show anything in.
    pub(crate) const NO_ACTIVITY: i32 = 3;
    /// A permission request is already showing.
    pub(crate) const BUSY: i32 = 4;
    /// The app's manifest does not declare `POST_NOTIFICATIONS`.
    pub(crate) const NOT_DECLARED: i32 = 5;
    pub(crate) const FAILED: i32 = 6;
    /// Secure storage has no such item.
    pub(crate) const NOT_FOUND: i32 = 7;
    /// Android Keystore cannot be used.
    pub(crate) const NO_KEYSTORE: i32 = 8;
    /// `NativeGpuiActivity` never attached `AppServices`, so it has no context.
    pub(crate) const NOT_ATTACHED: i32 = 9;
    /// No app can take what was shared.
    pub(crate) const NO_APP: i32 = 10;
    /// The answer comes later through `nativeAnswer`.
    pub(crate) const PENDING: i32 = -1;
}

/// The error a code that is not a success stands for.
pub(crate) fn error(status: i32) -> SystemError {
    match status {
        code::DENIED => SystemError::Denied,
        code::NO_ACTIVITY => SystemError::Unavailable("an activity to show it in".into()),
        code::BUSY => SystemError::Unavailable("another permission request is showing".into()),
        code::NOT_DECLARED => SystemError::Unavailable(
            "android.permission.POST_NOTIFICATIONS in the app's manifest".into(),
        ),
        code::NO_KEYSTORE => SystemError::Unavailable("Android Keystore".into()),
        code::NOT_ATTACHED => SystemError::Unavailable(
            "NativeGpuiActivity; AppServices was never attached to it".into(),
        ),
        code::NO_APP => SystemError::Unavailable("an app to share with".into()),
        code::FAILED => SystemError::Failed("Android refused the request".into()),
        other => SystemError::Failed(format!("unexpected answer {other} from AppServices")),
    }
}

pub(crate) fn permission(status: i32) -> Result<NotificationPermission, SystemError> {
    match status {
        code::OK => Ok(NotificationPermission::Granted),
        code::DENIED => Ok(NotificationPermission::Denied),
        code::NOT_DETERMINED => Ok(NotificationPermission::NotDetermined),
        other => Err(error(other)),
    }
}

pub(crate) fn done(status: i32) -> Result<(), SystemError> {
    match status {
        code::OK => Ok(()),
        other => Err(error(other)),
    }
}

/// `secureDelete`'s answer: whether something was deleted.
pub(crate) fn deleted(status: i32) -> Result<bool, SystemError> {
    match status {
        code::OK => Ok(true),
        code::NOT_FOUND => Ok(false),
        other => Err(error(other)),
    }
}

/// `secureLoad`'s answer: a status byte, then the secret when it is [`code::OK`].
pub(crate) fn loaded(answer: &[u8]) -> Result<Option<&[u8]>, SystemError> {
    let Some((&status, secret)) = answer.split_first() else {
        return Err(error(code::FAILED));
    };
    match i32::from(status) {
        code::OK => Ok(Some(secret)),
        code::NOT_FOUND if secret.is_empty() => Ok(None),
        code::NOT_FOUND => Err(error(code::FAILED)),
        other => Err(error(other)),
    }
}

/// Kotlin joins the fields of a text answer with U+001F, which none of them holds.
const SEPARATOR: char = '\u{1f}';

fn fields<const N: usize>(text: &str) -> Option<[&str; N]> {
    let parts: Vec<&str> = text.split(SEPARATOR).collect();
    parts.try_into().ok()
}

/// `appInfo`: package name, label, version name and long version code. The package name goes
/// through [`normalize_os_app_id`]; a missing version name reads as the version code.
pub(crate) fn app_info(text: &str) -> Option<AppInfo> {
    let [package, label, version, code] = fields(text)?;
    let id = normalize_os_app_id(package)?;
    let code = code.parse::<i64>().ok()?.to_string();
    let version = if version.trim().is_empty() {
        code.clone()
    } else {
        version.trim().to_owned()
    };
    let name = if label.trim().is_empty() {
        package.trim()
    } else {
        label.trim()
    };
    let info = AppInfo::new(id, name, version).build(code);
    info.validate().is_ok().then_some(info)
}

/// `systemInfo`: `Build.VERSION.RELEASE`, the default locale's BCP 47 tag, and `1` on a tablet
/// (smallest width 600 dp or more). Anything unreadable stays unknown.
pub(crate) fn system_info(text: Option<&str>) -> SystemInfo {
    let mut info = SystemInfo::unknown();
    if let Some([release, locale, tablet]) = text.and_then(fields) {
        info.os_version = release.to_owned();
        info.locale = locale.to_owned();
        info.device = if tablet == "1" {
            DeviceKind::Tablet
        } else {
            DeviceKind::Phone
        };
    }
    info
}

/// The folders `Context` names, all absolute.
#[derive(Clone, Debug, PartialEq, Eq)]
pub(crate) struct ContextDirs {
    pub(crate) files: PathBuf,
    pub(crate) cache: PathBuf,
    pub(crate) no_backup: PathBuf,
}

/// `directories`: `getFilesDir`, `getCacheDir` and `getNoBackupFilesDir`.
pub(crate) fn context_dirs(text: &str) -> Option<ContextDirs> {
    let [files, cache, no_backup] = fields(text)?;
    let absolute = |path: &str| {
        let path = Path::new(path);
        path.is_absolute().then(|| path.to_path_buf())
    };
    Some(ContextDirs {
        files: absolute(files)?,
        cache: absolute(cache)?,
        no_backup: absolute(no_backup)?,
    })
}

/// The folder under the cache that the library's `FileProvider` serves, and nothing else.
/// `res/xml/nativegpui_share_paths.xml` names the same folder.
pub(crate) const SHARE_FOLDER: &str = "native-gpui-share";

/// The most bytes one share copies. Files on the app's own storage are hard linked and cost
/// nothing; this bounds the copies of files that cannot be linked.
pub(crate) const SHARE_COPY_MAX_BYTES: u64 = 1024 * 1024 * 1024;

/// What one share hands Kotlin: the text, links one per line, and the resolved files.
#[derive(Debug, Default, PartialEq, Eq)]
pub(crate) struct ShareParts {
    pub(crate) text: Option<String>,
    pub(crate) files: Vec<PathBuf>,
}

/// Splits resolved items: text and links join into one `EXTRA_TEXT`, a line each, in order.
pub(crate) fn share_parts(items: Vec<ShareItem>) -> ShareParts {
    let mut lines = Vec::new();
    let mut files = Vec::new();
    for item in items {
        match item {
            ShareItem::Text(text) | ShareItem::Url(text) => lines.push(text),
            ShareItem::File(path) => files.push(path),
        }
    }
    ShareParts {
        text: (!lines.is_empty()).then(|| lines.join("\n")),
        files,
    }
}

/// The name a staged copy gets: the file's own, as UTF-8, with control characters (a line feed
/// would split the list Kotlin reads) made `_`.
pub(crate) fn staged_name(name: Option<&OsStr>) -> String {
    let name: String = name
        .map(|name| name.to_string_lossy())
        .unwrap_or_default()
        .chars()
        .map(|c| if c.is_control() { '_' } else { c })
        .collect();
    if name.is_empty() {
        "file".to_owned()
    } else {
        name
    }
}

/// A fresh folder name for one share: unguessable, so a stale grant to an older share never
/// names a newer one.
pub(crate) fn share_nonce() -> String {
    let mut hasher = RandomState::new().build_hasher();
    hasher.write_u128(
        std::time::SystemTime::now()
            .duration_since(std::time::UNIX_EPOCH)
            .map(|time| time.as_nanos())
            .unwrap_or_default(),
    );
    let high = hasher.finish();
    let low = RandomState::new().build_hasher().finish();
    format!("{high:016x}{low:016x}")
}

/// Puts each of `files` in `root/<nonce>/<index>/<name>`: a hard link where the file system
/// allows one, else a copy (at most [`SHARE_COPY_MAX_BYTES`] in all). Then removes every older
/// share under `root`, whose grants the receiving apps had their chance to use. Blocking.
pub(crate) fn stage_files(
    root: &Path,
    nonce: &str,
    files: &[PathBuf],
) -> Result<Vec<PathBuf>, SystemError> {
    let failed =
        |error: io::Error| SystemError::Failed(format!("cannot stage a shared file: {error}"));
    create_private_dir(root)?;
    let batch = root.join(nonce);
    create_private_dir(&batch)?;
    let mut copied = 0u64;
    let mut staged = Vec::with_capacity(files.len());
    let result = files.iter().enumerate().try_for_each(|(index, file)| {
        let dir = batch.join(index.to_string());
        create_private_dir(&dir)?;
        let target = dir.join(staged_name(file.file_name()));
        if fs::hard_link(file, &target).is_err() {
            let size = fs::metadata(file).map_err(failed)?.len();
            copied = copied.saturating_add(size);
            if copied > SHARE_COPY_MAX_BYTES {
                return Err(SystemError::Failed(
                    "the shared files are too large to copy for sharing".into(),
                ));
            }
            fs::copy(file, &target).map_err(failed)?;
        }
        staged.push(target);
        Ok(())
    });
    if let Err(error) = result {
        let _ = fs::remove_dir_all(&batch);
        return Err(error);
    }
    remove_older_shares(root, nonce);
    Ok(staged)
}

fn remove_older_shares(root: &Path, keep: &str) {
    let Ok(entries) = fs::read_dir(root) else {
        return;
    };
    for entry in entries.flatten() {
        if entry.file_name() == keep {
            continue;
        }
        let path = entry.path();
        // `remove_dir_all` does not follow a link it finds; a stray file is removed as is. One
        // that cannot be removed now is tried again on the next share.
        let _ = match entry.file_type() {
            Ok(kind) if kind.is_dir() => fs::remove_dir_all(&path),
            _ => fs::remove_file(&path),
        };
    }
}

/// The staged paths for Kotlin, one per line; `None` when there are none.
pub(crate) fn file_list(files: &[PathBuf]) -> Option<String> {
    let lines: Vec<&str> = files.iter().filter_map(|path| path.to_str()).collect();
    (!lines.is_empty()).then(|| lines.join("\n"))
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::core::system::testing::TempDir;

    #[test]
    fn status_codes_map_to_the_shared_errors() {
        assert_eq!(done(code::OK), Ok(()));
        assert_eq!(done(code::DENIED), Err(SystemError::Denied));
        assert!(matches!(
            done(code::NO_ACTIVITY),
            Err(SystemError::Unavailable(_))
        ));
        assert!(matches!(done(code::BUSY), Err(SystemError::Unavailable(_))));
        assert!(matches!(
            done(code::NOT_ATTACHED),
            Err(SystemError::Unavailable(_))
        ));
        assert!(matches!(done(code::FAILED), Err(SystemError::Failed(_))));
        assert!(matches!(done(1234), Err(SystemError::Failed(_))));
        assert!(matches!(done(code::PENDING), Err(SystemError::Failed(_))));
    }

    #[test]
    fn permission_codes_read_as_states() {
        assert_eq!(permission(code::OK), Ok(NotificationPermission::Granted));
        assert_eq!(permission(code::DENIED), Ok(NotificationPermission::Denied));
        assert_eq!(
            permission(code::NOT_DETERMINED),
            Ok(NotificationPermission::NotDetermined)
        );
        assert!(matches!(
            permission(code::NOT_DECLARED),
            Err(SystemError::Unavailable(_))
        ));
    }

    #[test]
    fn delete_tells_found_from_not_found() {
        assert_eq!(deleted(code::OK), Ok(true));
        assert_eq!(deleted(code::NOT_FOUND), Ok(false));
        assert!(matches!(
            deleted(code::NO_KEYSTORE),
            Err(SystemError::Unavailable(_))
        ));
    }

    #[test]
    fn a_load_answer_is_a_status_byte_then_the_secret() {
        assert_eq!(loaded(&[0, 1, 2, 3]), Ok(Some(&[1u8, 2, 3][..])));
        assert_eq!(loaded(&[0]), Ok(Some(&[][..])));
        assert_eq!(loaded(&[code::NOT_FOUND as u8]), Ok(None));
        assert!(matches!(
            loaded(&[code::NOT_FOUND as u8, 9]),
            Err(SystemError::Failed(_))
        ));
        assert!(matches!(loaded(&[]), Err(SystemError::Failed(_))));
        assert!(matches!(
            loaded(&[code::NO_KEYSTORE as u8]),
            Err(SystemError::Unavailable(_))
        ));
    }

    #[test]
    fn app_info_reads_the_package_and_normalizes_its_id() {
        let info = app_info("dev.sluke.my_app\u{1f}My App\u{1f}1.2.0\u{1f}42").unwrap();
        assert_eq!(info.id, "dev.sluke.my-app");
        assert_eq!(info.name, "My App");
        assert_eq!(info.version, "1.2.0");
        assert_eq!(info.build.as_deref(), Some("42"));
    }

    #[test]
    fn app_info_falls_back_for_a_missing_label_or_version() {
        let info = app_info("dev.sluke.app\u{1f} \u{1f}\u{1f}7").unwrap();
        assert_eq!(info.name, "dev.sluke.app");
        assert_eq!(info.version, "7");
    }

    #[test]
    fn app_info_refuses_malformed_answers() {
        assert_eq!(app_info(""), None);
        assert_eq!(app_info("dev.sluke.app\u{1f}App\u{1f}1.0"), None);
        assert_eq!(app_info("dev.sluke.app\u{1f}App\u{1f}1.0\u{1f}x"), None);
        assert_eq!(app_info("app\u{1f}App\u{1f}1.0\u{1f}1"), None);
        assert_eq!(
            app_info("dev.sluke.app\u{1f}App\u{1f}1.0\u{1f}1\u{1f}extra"),
            None
        );
    }

    #[test]
    fn system_info_reads_release_locale_and_tablets() {
        let info = system_info(Some("16\u{1f}en-GB\u{1f}1"));
        assert_eq!(info.os_version, "16");
        assert_eq!(info.locale, "en-GB");
        assert_eq!(info.device, DeviceKind::Tablet);
        assert_eq!(
            system_info(Some("16\u{1f}en-GB\u{1f}0")).device,
            DeviceKind::Phone
        );
        assert_eq!(system_info(None), SystemInfo::unknown());
        assert_eq!(system_info(Some("16")), SystemInfo::unknown());
    }

    #[test]
    fn context_dirs_must_be_absolute() {
        let dirs = context_dirs(
            "/data/user/0/a/files\u{1f}/data/user/0/a/cache\u{1f}/data/user/0/a/no_backup",
        )
        .unwrap();
        assert_eq!(dirs.cache, Path::new("/data/user/0/a/cache"));
        assert_eq!(context_dirs("files\u{1f}/c\u{1f}/n"), None);
        assert_eq!(context_dirs("/f\u{1f}/c"), None);
    }

    #[test]
    fn share_parts_join_text_and_links_and_keep_files_apart() {
        let parts = share_parts(vec![
            ShareItem::Text("hello".into()),
            ShareItem::File("/a/b.txt".into()),
            ShareItem::Url("https://example.com".into()),
        ]);
        assert_eq!(parts.text.as_deref(), Some("hello\nhttps://example.com"));
        assert_eq!(parts.files, [PathBuf::from("/a/b.txt")]);
        assert_eq!(share_parts(vec![ShareItem::File("/x".into())]).text, None);
    }

    #[test]
    fn staged_names_lose_control_characters() {
        assert_eq!(staged_name(Some(OsStr::new("a\nb.txt"))), "a_b.txt");
        assert_eq!(staged_name(Some(OsStr::new("report.pdf"))), "report.pdf");
        assert_eq!(staged_name(None), "file");
    }

    #[test]
    fn nonces_differ() {
        let a = share_nonce();
        assert_eq!(a.len(), 32);
        assert_ne!(a, share_nonce());
    }

    #[test]
    fn staging_links_each_file_into_its_own_folder_and_drops_older_shares() {
        let temp = TempDir::new();
        let source = temp.path().join("source");
        fs::create_dir(&source).unwrap();
        let a = source.join("same.txt");
        let b = source.join("other").join("same.txt");
        fs::create_dir(b.parent().unwrap()).unwrap();
        fs::write(&a, "a").unwrap();
        fs::write(&b, "b").unwrap();
        let root = temp.path().join(SHARE_FOLDER);

        let first = stage_files(&root, "first", std::slice::from_ref(&a)).unwrap();
        assert_eq!(first, [root.join("first/0/same.txt")]);

        let second = stage_files(&root, "second", &[a.clone(), b.clone()]).unwrap();
        assert_eq!(
            second,
            [
                root.join("second/0/same.txt"),
                root.join("second/1/same.txt")
            ]
        );
        assert_eq!(fs::read_to_string(&second[0]).unwrap(), "a");
        assert_eq!(fs::read_to_string(&second[1]).unwrap(), "b");
        assert!(!root.join("first").exists());
        assert!(a.exists(), "the app's own file stays");
    }

    #[test]
    fn staging_a_missing_file_fails_and_leaves_nothing_behind() {
        let temp = TempDir::new();
        let root = temp.path().join(SHARE_FOLDER);
        let missing = temp.path().join("gone.txt");
        let error = stage_files(&root, "n", &[missing]).unwrap_err();
        assert!(matches!(error, SystemError::Failed(_)));
        assert!(!root.join("n").exists());
    }

    #[test]
    fn file_lists_are_one_path_per_line() {
        assert_eq!(file_list(&[]), None);
        assert_eq!(
            file_list(&["/a/0/x".into(), "/a/1/y".into()]).as_deref(),
            Some("/a/0/x\n/a/1/y")
        );
    }
}
