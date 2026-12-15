//! The pure half of `pelage::system` on Android: the status codes Kotlin's `AppServices`
//! answers with, how its text answers are read, and how shared files are staged where its
//! `FileProvider` can serve them. Compiled everywhere so the tests run on any host.

use std::collections::hash_map::RandomState;
use std::ffi::OsStr;
use std::fs;
use std::hash::{BuildHasher, Hasher};
use std::io;
use std::path::{Path, PathBuf};
use std::sync::{Mutex, PoisonError};
use std::time::{Duration, SystemTime, UNIX_EPOCH};

use crate::core::system::{
    Activation, AppInfo, DeviceKind, NetworkState, NotificationAction, NotificationPermission,
    NotificationResponse, Reachability, ShareItem, SystemError, SystemInfo, Target,
    activations_for, create_private_dir, normalize_os_app_id, targets_from_urls,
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
    /// `PelageActivity` never attached `AppServices`, so it has no context.
    pub(crate) const NOT_ATTACHED: i32 = 9;
    /// No app can take what was shared.
    pub(crate) const NO_APP: i32 = 10;
    /// The user has not unlocked the device since it started: credential storage is closed.
    pub(crate) const LOCKED: i32 = 11;
    /// The answer comes later through `nativeAnswer`.
    pub(crate) const PENDING: i32 = -1;
}

/// `NetworkRules`' reachability codes; `NetworkWatch.kt` declares the same numbers.
pub(crate) mod network {
    pub(crate) const OFFLINE: i32 = 0;
    /// A network that Android has not found to reach the internet: a captive portal, or a
    /// local network only.
    pub(crate) const LIMITED: i32 = 1;
    pub(crate) const ONLINE: i32 = 2;
}

/// The default network as `NetworkWatch` reports it.
pub(crate) fn network_state(reachability: i32, expensive: bool, constrained: bool) -> NetworkState {
    let reachability = match reachability {
        network::OFFLINE => Reachability::Offline,
        network::LIMITED => Reachability::Limited,
        network::ONLINE => Reachability::Online,
        _ => return NetworkState::new(Reachability::Unknown, None, None),
    };
    let expensive = (reachability != Reachability::Offline).then_some(expensive);
    NetworkState::new(reachability, expensive, Some(constrained))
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
        code::NOT_ATTACHED => {
            SystemError::Unavailable("PelageActivity; AppServices was never attached to it".into())
        }
        code::NO_APP => SystemError::Unavailable("an app to share with".into()),
        code::LOCKED => SystemError::Locked,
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

/// `systemInfo`: `Build.VERSION.RELEASE`, the default locale's BCP 47 tag, `1` on a tablet
/// (smallest width 600 dp or more), and the device's name (`Settings.Global.DEVICE_NAME`, else
/// `Build.MODEL`). Anything unreadable stays unknown.
pub(crate) fn system_info(text: Option<&str>) -> SystemInfo {
    let mut info = SystemInfo::unknown();
    if let Some([release, locale, tablet, name]) = text.and_then(fields) {
        info.os_version = release.to_owned();
        info.locale = locale.to_owned();
        info.device = if tablet == "1" {
            DeviceKind::Tablet
        } else {
            DeviceKind::Phone
        };
        info.device_name = Some(name.to_owned());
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
    let absolute = |path: &str| path.starts_with('/').then(|| Path::new(path).to_path_buf());
    Some(ContextDirs {
        files: absolute(files)?,
        cache: absolute(cache)?,
        no_backup: absolute(no_backup)?,
    })
}

/// The folder under the cache that the library's `FileProvider` serves, and nothing else.
/// `res/xml/pelage_share_paths.xml` names the same folder.
pub(crate) const SHARE_FOLDER: &str = "pelage-share";

/// The most bytes one share copies.
pub(crate) const SHARE_MAX_BYTES: u64 = 1024 * 1024 * 1024;

/// How long a share's files stay for the receiving app, whose read grant lasts as long as its
/// task: a mail draft may read its attachment only when it is sent. `ShareSheet.KEEP_MILLIS`
/// in Kotlin, which sweeps at startup, is the same.
pub(crate) const SHARE_KEEP: Duration = Duration::from_secs(60 * 60);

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
        SystemTime::now()
            .duration_since(UNIX_EPOCH)
            .map(|time| time.as_nanos())
            .unwrap_or_default(),
    );
    let high = hasher.finish();
    let low = RandomState::new().build_hasher().finish();
    format!("{high:016x}{low:016x}")
}

/// One share stages at a time, so a sweep never sees a batch that is still being written.
static STAGING: Mutex<()> = Mutex::new(());

/// Copies each of `files` to `root/<nonce>/<index>/<name>`, at most [`SHARE_MAX_BYTES`] in
/// all. A copy, not a link, so the app may rewrite or delete its file once shared. Then removes
/// the shares under `root` older than [`SHARE_KEEP`] at `now`. Blocking.
pub(crate) fn stage_files(
    root: &Path,
    nonce: &str,
    files: &[PathBuf],
    now: SystemTime,
) -> Result<Vec<PathBuf>, SystemError> {
    stage_within(root, nonce, files, now, SHARE_MAX_BYTES)
}

fn stage_within(
    root: &Path,
    nonce: &str,
    files: &[PathBuf],
    now: SystemTime,
    max_bytes: u64,
) -> Result<Vec<PathBuf>, SystemError> {
    let _staging = STAGING.lock().unwrap_or_else(PoisonError::into_inner);
    create_private_dir(root)?;
    let batch = root.join(nonce);
    create_private_dir(&batch)?;
    let mut budget = max_bytes;
    let mut staged = Vec::with_capacity(files.len());
    let result = files.iter().enumerate().try_for_each(|(index, file)| {
        let dir = batch.join(index.to_string());
        create_private_dir(&dir)?;
        let target = dir.join(staged_name(file.file_name()));
        budget -= copy_within(file, &target, budget)?;
        staged.push(target);
        Ok(())
    });
    if let Err(error) = result {
        let _ = fs::remove_dir_all(&batch);
        return Err(error);
    }
    remove_stale_shares(root, nonce, now);
    Ok(staged)
}

/// Copies `source` to a new file `target`, failing once it passes `budget` bytes (a file that
/// grows while it is copied included). The bytes copied.
fn copy_within(source: &Path, target: &Path, budget: u64) -> Result<u64, SystemError> {
    let failed =
        |error: io::Error| SystemError::Failed(format!("cannot stage a shared file: {error}"));
    let mut input = fs::File::open(source).map_err(failed)?;
    let mut options = fs::OpenOptions::new();
    options.write(true).create_new(true);
    #[cfg(unix)]
    std::os::unix::fs::OpenOptionsExt::mode(&mut options, 0o600);
    let mut output = options.open(target).map_err(failed)?;
    let copied = io::copy(
        &mut io::Read::take(&mut input, budget.saturating_add(1)),
        &mut output,
    )
    .map_err(failed)?;
    if copied > budget {
        return Err(SystemError::Failed(
            "the shared files are too large to copy for sharing".into(),
        ));
    }
    Ok(copied)
}

/// Removes every entry of `root` but `keep` last changed [`SHARE_KEEP`] or more from `now`,
/// either way, so a clock set back does not keep a share forever.
fn remove_stale_shares(root: &Path, keep: &str, now: SystemTime) {
    let Ok(entries) = fs::read_dir(root) else {
        return;
    };
    for entry in entries.flatten() {
        if entry.file_name() == keep {
            continue;
        }
        // `DirEntry::metadata` does not follow a link.
        let Ok(changed) = entry.metadata().and_then(|metadata| metadata.modified()) else {
            continue;
        };
        let age = now
            .duration_since(changed)
            .unwrap_or_else(|ahead| ahead.duration());
        if age < SHARE_KEEP {
            continue;
        }
        let path = entry.path();
        // `remove_dir_all` does not follow a link it finds; a stray file is removed as is. One
        // that cannot be removed now is tried again on the next share.
        let _ = if entry.file_type().is_ok_and(|kind| kind.is_dir()) {
            fs::remove_dir_all(&path)
        } else {
            fs::remove_file(&path)
        };
    }
}

/// The staged paths for Kotlin, one per line; `None` when there are none.
pub(crate) fn file_list(files: &[PathBuf]) -> Option<String> {
    let lines: Vec<&str> = files.iter().filter_map(|path| path.to_str()).collect();
    (!lines.is_empty()).then(|| lines.join("\n"))
}

/// A notification's actions as `Notifications.actions` reads them: id, title, `r` for a reply
/// or `b`, and placeholder, split by U+001F; actions split by U+001E. Validation keeps both
/// separators out of every field. `None` when there are none.
pub(crate) fn action_list(actions: &[NotificationAction]) -> Option<String> {
    if actions.is_empty() {
        return None;
    }
    let entries: Vec<String> = actions
        .iter()
        .map(|action| {
            let kind = if action.is_reply() { "r" } else { "b" };
            let placeholder = action.reply_placeholder().unwrap_or_default();
            [action.id(), action.title(), kind, placeholder].join("\u{1f}")
        })
        .collect();
    Some(entries.join("\u{1e}"))
}

/// `Activations.kt`'s kinds.
pub(crate) mod kind {
    pub(crate) const NOTIFICATION: i32 = 1;
    pub(crate) const LINK: i32 = 2;
}

/// What Kotlin reports, checked as untrusted: a notification's tag, action and reply, or a
/// link. Links to files are not taken: another app's paths mean nothing in this one's sandbox.
pub(crate) fn activation(
    kind: i32,
    first: Option<&str>,
    second: Option<&str>,
    third: Option<&str>,
) -> Option<Activation> {
    match kind {
        kind::NOTIFICATION => {
            NotificationResponse::from_platform(first?, second, third).map(Activation::Notification)
        }
        kind::LINK => {
            let targets: Vec<Target> = targets_from_urls(&[first?])
                .into_iter()
                .filter(|target| matches!(target, Target::Url(_)))
                .collect();
            if targets.is_empty() {
                return None;
            }
            activations_for(targets).into_iter().next()
        }
        _ => None,
    }
}

/// `AppServices.listenActivations`' answer: groups of four, kind first. A group that does not
/// parse is skipped.
pub(crate) fn activations(flat: &[Option<String>]) -> Vec<Activation> {
    flat.as_chunks::<4>()
        .0
        .iter()
        .filter_map(|group| {
            let kind = group[0].as_deref()?.parse().ok()?;
            activation(
                kind,
                group[1].as_deref(),
                group[2].as_deref(),
                group[3].as_deref(),
            )
        })
        .collect()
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
        assert_eq!(loaded(&[code::LOCKED as u8]), Err(SystemError::Locked));
        assert_eq!(deleted(code::LOCKED), Err(SystemError::Locked));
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
        let info = system_info(Some("16\u{1f}en-GB\u{1f}1\u{1f}Luke\u{2019}s Pixel Tablet"));
        assert_eq!(info.os_version, "16");
        assert_eq!(info.locale, "en-GB");
        assert_eq!(info.device, DeviceKind::Tablet);
        assert_eq!(
            info.device_name.as_deref(),
            Some("Luke\u{2019}s Pixel Tablet")
        );
        assert_eq!(
            system_info(Some("16\u{1f}en-GB\u{1f}0\u{1f}Pixel 9")).device,
            DeviceKind::Phone
        );
        assert_eq!(
            system_info(Some("16\u{1f}en-GB\u{1f}0")),
            SystemInfo::unknown()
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

    fn sources(temp: &TempDir) -> (PathBuf, PathBuf) {
        let source = temp.path().join("source");
        let a = source.join("same.txt");
        let b = source.join("other").join("same.txt");
        fs::create_dir_all(b.parent().unwrap()).unwrap();
        fs::write(&a, "a").unwrap();
        fs::write(&b, "b").unwrap();
        (a, b)
    }

    #[test]
    fn staging_copies_each_file_into_its_own_folder() {
        let temp = TempDir::new();
        let (a, b) = sources(&temp);
        let root = temp.path().join(SHARE_FOLDER);

        let staged = stage_files(&root, "n", &[a.clone(), b], SystemTime::now()).unwrap();
        assert_eq!(
            staged,
            [root.join("n/0/same.txt"), root.join("n/1/same.txt")]
        );
        assert_eq!(fs::read_to_string(&staged[0]).unwrap(), "a");
        assert_eq!(fs::read_to_string(&staged[1]).unwrap(), "b");

        fs::write(&a, "rewritten").unwrap();
        fs::remove_file(&a).unwrap();
        assert_eq!(
            fs::read_to_string(&staged[0]).unwrap(),
            "a",
            "a copy, not a second name for the app's file"
        );
    }

    #[test]
    fn a_new_share_keeps_recent_shares_and_drops_stale_ones() {
        let temp = TempDir::new();
        let (a, _) = sources(&temp);
        let root = temp.path().join(SHARE_FOLDER);
        let now = SystemTime::now();
        let one = std::slice::from_ref(&a);

        stage_files(&root, "first", one, now).unwrap();
        stage_files(&root, "second", one, now + SHARE_KEEP / 2).unwrap();
        assert!(root.join("first/0/same.txt").exists(), "still in reach");

        stage_files(&root, "third", one, now + SHARE_KEEP * 2).unwrap();
        assert!(!root.join("first").exists());
        assert!(!root.join("second").exists());
        assert!(root.join("third/0/same.txt").exists());
    }

    #[test]
    fn a_share_far_in_the_future_is_stale_too() {
        let temp = TempDir::new();
        let (a, _) = sources(&temp);
        let root = temp.path().join(SHARE_FOLDER);
        let now = SystemTime::now();
        stage_files(&root, "first", std::slice::from_ref(&a), now).unwrap();
        let before = now.checked_sub(SHARE_KEEP * 2).unwrap();
        stage_files(&root, "second", std::slice::from_ref(&a), before).unwrap();
        assert!(!root.join("first").exists());
    }

    #[test]
    fn staging_runs_one_share_at_a_time_without_losing_either() {
        let temp = TempDir::new();
        let (a, _) = sources(&temp);
        let root = temp.path().join(SHARE_FOLDER);
        let now = SystemTime::now();
        std::thread::scope(|scope| {
            for index in 0..8 {
                let (root, a) = (&root, &a);
                scope.spawn(move || {
                    stage_files(root, &format!("n{index}"), std::slice::from_ref(a), now).unwrap();
                });
            }
        });
        for index in 0..8 {
            assert!(root.join(format!("n{index}/0/same.txt")).exists());
        }
    }

    #[test]
    fn staging_past_the_budget_fails_and_leaves_nothing_behind() {
        let temp = TempDir::new();
        let (a, b) = sources(&temp);
        let root = temp.path().join(SHARE_FOLDER);
        let now = SystemTime::now();
        assert!(stage_within(&root, "fits", &[a.clone(), b.clone()], now, 2).is_ok());
        let error = stage_within(&root, "over", &[a, b], now, 1).unwrap_err();
        assert!(matches!(error, SystemError::Failed(_)));
        assert!(!root.join("over").exists());
    }

    #[test]
    fn staging_a_missing_file_fails_and_leaves_nothing_behind() {
        let temp = TempDir::new();
        let root = temp.path().join(SHARE_FOLDER);
        let missing = temp.path().join("gone.txt");
        let error = stage_files(&root, "n", &[missing], SystemTime::now()).unwrap_err();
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

    #[test]
    fn actions_are_sent_as_one_separated_string() {
        assert_eq!(action_list(&[]), None);
        let actions = [
            NotificationAction::reply("reply", "Reply").placeholder("Message"),
            NotificationAction::destructive("delete", "Delete"),
        ];
        assert_eq!(
            action_list(&actions).as_deref(),
            Some("reply\u{1f}Reply\u{1f}r\u{1f}Message\u{1e}delete\u{1f}Delete\u{1f}b\u{1f}")
        );
    }

    #[test]
    fn taps_and_links_are_checked_as_untrusted() {
        let Some(Activation::Notification(tap)) =
            activation(kind::NOTIFICATION, Some("n1"), Some("reply"), Some("Hi"))
        else {
            panic!("a tap was not read");
        };
        assert_eq!(tap.id.as_str(), "n1");
        assert_eq!(tap.reply.as_deref(), Some("Hi"));
        assert!(activation(kind::NOTIFICATION, Some("../n"), None, None).is_none());
        assert!(activation(kind::NOTIFICATION, None, None, None).is_none());
        assert!(matches!(
            activation(kind::LINK, Some("fieldnotes://note/1"), None, None),
            Some(Activation::OpenUrls(urls)) if urls.len() == 1
        ));
        for refused in [
            "file:///sdcard/a.txt",
            "content://evil/a",
            "intent://x#Intent;end",
            "javascript:alert(1)",
            "not a url",
        ] {
            assert!(
                activation(kind::LINK, Some(refused), None, None).is_none(),
                "{refused}"
            );
        }
        assert!(activation(7, Some("n1"), None, None).is_none());
    }

    #[test]
    fn queued_activations_are_read_in_groups_of_four() {
        let some = |text: &str| Some(text.to_owned());
        let flat = [
            some("1"),
            some("n1"),
            None,
            None,
            some("x"),
            some("n2"),
            None,
            None,
            some("2"),
            some("https://example.com/a"),
            None,
            None,
            some("1"),
        ];
        let read = activations(&flat);
        assert_eq!(read.len(), 2);
        assert!(matches!(&read[0], Activation::Notification(tap) if tap.action.is_none()));
        assert!(matches!(&read[1], Activation::OpenUrls(_)));
    }

    #[test]
    fn the_default_network_reads_as_the_shared_state() {
        let online = network_state(network::ONLINE, true, false);
        assert_eq!(online.reachability, Reachability::Online);
        assert_eq!(
            (online.expensive, online.constrained),
            (Some(true), Some(false))
        );
        let offline = network_state(network::OFFLINE, true, true);
        assert_eq!(offline.reachability, Reachability::Offline);
        assert_eq!((offline.expensive, offline.constrained), (None, Some(true)));
        assert_eq!(
            network_state(network::LIMITED, false, false).reachability,
            Reachability::Limited
        );
        assert_eq!(
            network_state(9, true, true),
            NetworkState::new(Reachability::Unknown, None, None)
        );
    }
}
