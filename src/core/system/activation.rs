//! What brings the app forward from outside: a notification or one of its actions, links in
//! the app's URL schemes, files to open, a second launch. Everything here comes from another
//! process (the OS, a portal, a notification server, a second instance of the app), so every
//! field is checked as untrusted input before the app sees it.

use std::ffi::OsString;
use std::path::{Path, PathBuf};

use url::Url;

use super::actions::{DEFAULT_ACTION, validate_action_id};
use super::notification::NotificationId;

/// The longest link the app is handed, in bytes.
pub const ACTIVATION_URL_MAX_BYTES: usize = 8 * 1024;
/// The longest path the app is handed, in bytes.
pub const ACTIVATION_PATH_MAX_BYTES: usize = 4096;
/// The most links and files one activation carries; more are dropped.
pub const ACTIVATION_MAX_ITEMS: usize = 64;
/// The longest reply text kept, in bytes; longer text is cut at a character.
pub const REPLY_MAX_BYTES: usize = 4096;

/// Schemes never handed to the app as links: they name a local file (delivered as
/// [`Activation::OpenFiles`] instead), another app's content or component, or script.
const NEVER_OPENED_SCHEMES: [&str; 6] = [
    "content",
    "intent",
    "android-app",
    "javascript",
    "data",
    "vbscript",
];

/// Something outside the app asked it to act, delivered on the UI thread to the handler set
/// with [`on_activation`](crate::system::on_activation).
#[derive(Clone, Debug, PartialEq, Eq)]
#[non_exhaustive]
pub enum Activation {
    /// The user clicked a notification the app posted, or one of its actions.
    Notification(NotificationResponse),
    /// Links to open, in one of the app's URL schemes (`NativeApp.toml`'s `[urls] schemes`).
    /// Each parsed and in its standard form; check the scheme is one of yours before acting.
    OpenUrls(Vec<Url>),
    /// Files to open: absolute paths, as the system or a second launch named them. They may
    /// have changed or gone since; open them as you would a file the user picked.
    OpenFiles(Vec<PathBuf>),
    /// The app was launched again with nothing to open: show a window.
    Reopen,
}

/// Which notification the user clicked, and how.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct NotificationResponse {
    /// The id [`notify`](crate::system::notify) answered.
    pub id: NotificationId,
    /// The [`NotificationAction`](crate::system::NotificationAction) id, or `None` for a click
    /// on the notification itself.
    pub action: Option<String>,
    /// What the user typed in a reply field: at most 4096 bytes, line breaks and tabs kept,
    /// other control characters removed.
    pub reply: Option<String>,
}

impl NotificationResponse {
    /// A response from what a platform reported, or `None` when the id or the action id
    /// breaks the rules: then it was not a notification this app posted. An empty action, or
    /// `default`, is a click on the notification itself.
    pub(crate) fn from_platform(
        id: &str,
        action: Option<&str>,
        reply: Option<&str>,
    ) -> Option<Self> {
        let id = NotificationId::new(id).ok()?;
        let action = match action.filter(|action| !action.is_empty() && *action != DEFAULT_ACTION) {
            Some(action) => {
                validate_action_id(action).ok()?;
                Some(action.to_owned())
            }
            None => None,
        };
        Some(Self {
            id,
            action,
            reply: reply.map(clean_reply),
        })
    }
}

/// Reply text made safe to hand on: control characters other than line breaks and tabs
/// removed, cut to [`REPLY_MAX_BYTES`] at a character.
pub(crate) fn clean_reply(text: &str) -> String {
    let mut out = String::with_capacity(text.len().min(REPLY_MAX_BYTES));
    for c in text.chars() {
        if c.is_control() && !matches!(c, '\n' | '\r' | '\t') {
            continue;
        }
        if out.len() + c.len_utf8() > REPLY_MAX_BYTES {
            break;
        }
        out.push(c);
    }
    out
}

/// A link from the OS, checked: at most [`ACTIVATION_URL_MAX_BYTES`], parses, and not a
/// scheme in [`NEVER_OPENED_SCHEMES`]. `file` links come back as their path.
pub(crate) fn check_incoming_url(text: &str) -> Option<Target> {
    let text = text.trim();
    if text.is_empty()
        || text.len() > ACTIVATION_URL_MAX_BYTES
        || text.chars().any(char::is_control)
    {
        return None;
    }
    let url = Url::parse(text).ok()?;
    if url.scheme() == "file" {
        let path = file_url_path(&url)?;
        return check_incoming_path(&path).map(Target::File);
    }
    if NEVER_OPENED_SCHEMES.contains(&url.scheme())
        || url.cannot_be_a_base() && url.path().is_empty()
    {
        return None;
    }
    (url.as_str().len() <= ACTIVATION_URL_MAX_BYTES).then_some(Target::Url(url))
}

/// A `file` URL's path on this platform; only local files, never another host's.
fn file_url_path(url: &Url) -> Option<PathBuf> {
    match url.host_str() {
        None | Some("") | Some("localhost") => {}
        Some(_) => return None,
    }
    #[cfg(any(unix, windows))]
    {
        url.to_file_path().ok()
    }
    #[cfg(not(any(unix, windows)))]
    {
        None
    }
}

/// A path from the OS or a second launch, checked: absolute, at most
/// [`ACTIVATION_PATH_MAX_BYTES`], no NUL, made of normal components only (no `..`).
pub(crate) fn check_incoming_path(path: &Path) -> Option<PathBuf> {
    let bytes = path.as_os_str().as_encoded_bytes();
    if bytes.is_empty() || bytes.len() > ACTIVATION_PATH_MAX_BYTES || bytes.contains(&0) {
        return None;
    }
    if !path.is_absolute() {
        return None;
    }
    if path
        .components()
        .any(|component| matches!(component, std::path::Component::ParentDir))
    {
        return None;
    }
    Some(path.to_path_buf())
}

/// One thing an activation names.
#[derive(Clone, Debug, PartialEq, Eq)]
pub(crate) enum Target {
    Url(Url),
    File(PathBuf),
}

/// What `targets` ask for: links first, then files, as at most two activations; nothing to
/// open is [`Activation::Reopen`]. Items past [`ACTIVATION_MAX_ITEMS`] are dropped.
pub(crate) fn activations_for(targets: Vec<Target>) -> Vec<Activation> {
    let mut urls = Vec::new();
    let mut files = Vec::new();
    for target in targets.into_iter().take(ACTIVATION_MAX_ITEMS) {
        match target {
            Target::Url(url) => urls.push(url),
            Target::File(path) => files.push(path),
        }
    }
    let mut activations = Vec::new();
    if !urls.is_empty() {
        activations.push(Activation::OpenUrls(urls));
    }
    if !files.is_empty() {
        activations.push(Activation::OpenFiles(files));
    }
    if activations.is_empty() {
        activations.push(Activation::Reopen);
    }
    activations
}

/// Links from the OS (`application:openURLs:`, `scene:openURLContexts:`, an Android `VIEW`
/// intent, a D-Bus `Open`), checked one by one; a bad one is dropped.
pub(crate) fn targets_from_urls<S: AsRef<str>>(urls: &[S]) -> Vec<Target> {
    urls.iter()
        .filter_map(|url| check_incoming_url(url.as_ref()))
        .collect()
}

/// What a command line names, as Windows and Linux pass links and files to a launched app:
/// arguments after the program, skipping options (`-x`, `--x`, and everything Windows App SDK
/// adds, such as `----AppNotificationActivated:`) until a bare `--`. An argument with a URL
/// scheme of two or more characters is a link (so `C:\notes.txt` is a path); anything else is
/// a path, made absolute against `cwd`, the launching process's folder.
#[cfg_attr(
    not(any(target_os = "linux", target_os = "windows", test)),
    allow(dead_code)
)]
pub(crate) fn targets_from_args(args: &[OsString], cwd: Option<&Path>) -> Vec<Target> {
    let mut targets = Vec::new();
    let mut options_done = false;
    for arg in args {
        if targets.len() == ACTIVATION_MAX_ITEMS {
            break;
        }
        if !options_done {
            if arg == "--" {
                options_done = true;
                continue;
            }
            if arg.as_encoded_bytes().first() == Some(&b'-') {
                continue;
            }
        }
        if let Some(text) = arg.to_str().filter(|text| has_url_scheme(text)) {
            if let Some(target) = check_incoming_url(text) {
                targets.push(target);
            }
            continue;
        }
        let path = Path::new(arg);
        let path = if path.is_absolute() {
            path.to_path_buf()
        } else if let Some(cwd) = cwd {
            cwd.join(path)
        } else {
            continue;
        };
        if let Some(path) = check_incoming_path(&normalize(&path)) {
            targets.push(Target::File(path));
        }
    }
    targets
}

/// `path` with `.` dropped and `..` taking off the component before it, without touching the
/// file system; a `..` above the root is dropped.
#[cfg_attr(
    not(any(target_os = "linux", target_os = "windows", test)),
    allow(dead_code)
)]
fn normalize(path: &Path) -> PathBuf {
    use std::path::Component;
    let mut out = PathBuf::new();
    for component in path.components() {
        match component {
            Component::CurDir => {}
            Component::ParentDir => {
                if out.parent().is_some() {
                    out.pop();
                }
            }
            other => out.push(other),
        }
    }
    out
}

/// Whether `text` starts with a URL scheme of at least two characters and a colon.
#[cfg_attr(
    not(any(target_os = "linux", target_os = "windows", test)),
    allow(dead_code)
)]
fn has_url_scheme(text: &str) -> bool {
    let Some((scheme, _)) = text.split_once(':') else {
        return false;
    };
    scheme.len() >= 2
        && scheme.starts_with(|c: char| c.is_ascii_alphabetic())
        && scheme
            .chars()
            .all(|c| c.is_ascii_alphanumeric() || matches!(c, '+' | '-' | '.'))
}

/// What a second launch sends the first: a magic line, then one line per target, `u` and a
/// link or `f` and a path, all UTF-8. Paths that are not UTF-8 are not forwarded.
pub(crate) const FORWARD_MAGIC: &str = "pelage-activation 1";
/// The longest forwarded message, in bytes.
pub(crate) const FORWARD_MAX_BYTES: usize = 256 * 1024;

#[cfg_attr(not(any(target_os = "windows", test)), allow(dead_code))]
pub(crate) fn encode_forward(targets: &[Target]) -> Vec<u8> {
    let mut out = String::from(FORWARD_MAGIC);
    out.push('\n');
    for target in targets.iter().take(ACTIVATION_MAX_ITEMS) {
        let line = match target {
            Target::Url(url) => format!("u{}\n", url.as_str()),
            Target::File(path) => match path.to_str() {
                Some(path) if !path.contains('\n') => format!("f{path}\n"),
                _ => continue,
            },
        };
        if out.len() + line.len() > FORWARD_MAX_BYTES {
            break;
        }
        out.push_str(&line);
    }
    out.into_bytes()
}

/// The targets in a forwarded message, each checked again as if it came from the OS; `None`
/// when the message is not one ([`FORWARD_MAGIC`] missing, too long, not UTF-8).
#[cfg_attr(not(any(target_os = "windows", test)), allow(dead_code))]
pub(crate) fn decode_forward(bytes: &[u8]) -> Option<Vec<Target>> {
    if bytes.len() > FORWARD_MAX_BYTES {
        return None;
    }
    let text = std::str::from_utf8(bytes).ok()?;
    let mut lines = text.split('\n');
    if lines.next()? != FORWARD_MAGIC {
        return None;
    }
    let targets = lines
        .filter(|line| !line.is_empty())
        .take(ACTIVATION_MAX_ITEMS)
        .filter_map(|line| match line.split_at_checked(1)? {
            ("u", url) => match check_incoming_url(url)? {
                Target::Url(url) => Some(Target::Url(url)),
                Target::File(_) => None,
            },
            ("f", path) => check_incoming_path(Path::new(path)).map(Target::File),
            _ => None,
        })
        .collect();
    Some(targets)
}

/// The D-Bus name an app id owns for single-instance and `org.freedesktop.Application`: the
/// id, with an element that starts with a digit prefixed by `_`, as GLib does.
#[cfg_attr(not(any(target_os = "linux", test)), allow(dead_code))]
pub(crate) fn dbus_name(app_id: &str) -> String {
    app_id
        .split('.')
        .map(|part| {
            if part.starts_with(|c: char| c.is_ascii_digit()) {
                format!("_{part}")
            } else {
                part.to_owned()
            }
        })
        .collect::<Vec<_>>()
        .join(".")
}

/// The object path `org.freedesktop.Application` lives at: `/` and the id with `.` as `/`
/// and `-` as `_`, as the Desktop Entry specification's D-Bus activation says.
#[cfg_attr(not(any(target_os = "linux", test)), allow(dead_code))]
pub(crate) fn dbus_path(app_id: &str) -> String {
    let mut path = String::with_capacity(app_id.len() + 1);
    for part in dbus_name(app_id).split('.') {
        path.push('/');
        path.extend(part.chars().map(|c| if c == '-' { '_' } else { c }));
    }
    path
}

#[cfg(test)]
mod tests {
    use super::*;

    fn os(args: &[&str]) -> Vec<OsString> {
        args.iter().map(OsString::from).collect()
    }

    fn url(text: &str) -> Target {
        Target::Url(Url::parse(text).unwrap())
    }

    #[test]
    fn a_response_needs_a_valid_id_and_action() {
        let response = NotificationResponse::from_platform("msg-1", Some("reply"), Some("hi"));
        assert_eq!(
            response,
            Some(NotificationResponse {
                id: NotificationId::new("msg-1").unwrap(),
                action: Some("reply".into()),
                reply: Some("hi".into()),
            })
        );
        assert_eq!(NotificationResponse::from_platform("a b", None, None), None);
        assert_eq!(NotificationResponse::from_platform("", None, None), None);
        assert_eq!(
            NotificationResponse::from_platform("ok", Some("x/y"), None),
            None
        );
    }

    #[test]
    fn default_or_empty_action_is_a_click_on_the_notification() {
        for action in [None, Some(""), Some("default")] {
            let response = NotificationResponse::from_platform("n", action, None).unwrap();
            assert_eq!(response.action, None, "{action:?}");
        }
    }

    #[test]
    fn replies_lose_control_characters_and_stop_at_the_limit() {
        assert_eq!(clean_reply("a\u{0}b\u{1b}[2Jc\nd\te"), "ab[2Jc\nd\te");
        let long = "é".repeat(REPLY_MAX_BYTES);
        let cut = clean_reply(&long);
        assert_eq!(cut.len(), REPLY_MAX_BYTES);
        assert!(cut.chars().all(|c| c == 'é'));
        assert_eq!(
            clean_reply(&"a".repeat(REPLY_MAX_BYTES + 1)).len(),
            REPLY_MAX_BYTES
        );
    }

    #[test]
    fn incoming_links_are_parsed_and_dangerous_schemes_dropped() {
        assert_eq!(
            check_incoming_url(" fieldnotes://note/42?x=1 "),
            Some(url("fieldnotes://note/42?x=1"))
        );
        assert_eq!(
            check_incoming_url("HTTPS://Example.COM"),
            Some(url("https://example.com/"))
        );
        for bad in [
            "javascript:alert(1)",
            "data:text/html,<b>",
            "vbscript:x",
            "intent://x#Intent;end",
            "android-app://com.x",
            "content://com.x/file",
            "not a url",
            "",
            "fieldnotes://a\nb",
        ] {
            assert_eq!(check_incoming_url(bad), None, "{bad:?}");
        }
        let long = format!("fieldnotes://x/{}", "a".repeat(ACTIVATION_URL_MAX_BYTES));
        assert_eq!(check_incoming_url(&long), None);
    }

    #[cfg(unix)]
    #[test]
    fn local_file_links_become_paths_and_remote_ones_are_dropped() {
        assert_eq!(
            check_incoming_url("file:///home/ana/My%20Notes.fnote"),
            Some(Target::File(PathBuf::from("/home/ana/My Notes.fnote")))
        );
        assert_eq!(
            check_incoming_url("file://localhost/tmp/a"),
            Some(Target::File(PathBuf::from("/tmp/a")))
        );
        assert_eq!(check_incoming_url("file://server/share/a"), None);
        assert_eq!(check_incoming_url("file:///tmp/%00x"), None);
    }

    #[cfg(unix)]
    #[test]
    fn paths_must_be_absolute_without_parent_steps_or_nul() {
        assert!(check_incoming_path(Path::new("/a/b")).is_some());
        assert!(check_incoming_path(Path::new("a/b")).is_none());
        assert!(check_incoming_path(Path::new("/a/../b")).is_none());
        assert!(check_incoming_path(Path::new("")).is_none());
        let long = format!("/{}", "a".repeat(ACTIVATION_PATH_MAX_BYTES));
        assert!(check_incoming_path(Path::new(&long)).is_none());
    }

    #[cfg(unix)]
    #[test]
    fn command_lines_name_links_and_files_and_skip_options() {
        let targets = targets_from_args(
            &os(&[
                "--verbose",
                "----AppNotificationActivated:",
                "fieldnotes://open/1",
                "notes/today.fnote",
                "./../x.txt",
                "/abs/file",
                "javascript:alert(1)",
                "--",
                "-dash-file",
            ]),
            Some(Path::new("/home/ana")),
        );
        assert_eq!(
            targets,
            vec![
                url("fieldnotes://open/1"),
                Target::File("/home/ana/notes/today.fnote".into()),
                Target::File("/home/x.txt".into()),
                Target::File("/abs/file".into()),
                Target::File("/home/ana/-dash-file".into()),
            ]
        );
    }

    #[test]
    fn relative_paths_without_a_folder_are_dropped() {
        assert_eq!(targets_from_args(&os(&["notes.txt"]), None), vec![]);
    }

    #[test]
    fn a_drive_letter_is_not_a_scheme() {
        assert!(!has_url_scheme("C:\\notes.txt"));
        assert!(!has_url_scheme("c:/notes.txt"));
        assert!(has_url_scheme("ab:x"));
        assert!(!has_url_scheme("1a:x"));
        assert!(!has_url_scheme("no-colon"));
    }

    #[test]
    fn command_lines_stop_at_the_item_limit() {
        let many: Vec<String> = (0..100).map(|n| format!("fieldnotes://n/{n}")).collect();
        let many: Vec<&str> = many.iter().map(String::as_str).collect();
        assert_eq!(
            targets_from_args(&os(&many), None).len(),
            ACTIVATION_MAX_ITEMS
        );
    }

    #[test]
    fn activations_group_links_then_files_or_reopen() {
        assert_eq!(activations_for(vec![]), vec![Activation::Reopen]);
        let file = PathBuf::from(if cfg!(windows) { "C:\\a" } else { "/a" });
        assert_eq!(
            activations_for(vec![
                Target::File(file.clone()),
                url("x-a://1"),
                url("x-a://2")
            ]),
            vec![
                Activation::OpenUrls(vec![
                    Url::parse("x-a://1").unwrap(),
                    Url::parse("x-a://2").unwrap()
                ]),
                Activation::OpenFiles(vec![file]),
            ]
        );
    }

    #[cfg(unix)]
    #[test]
    fn forwarding_round_trips_and_rechecks_every_line() {
        let targets = vec![url("fieldnotes://a"), Target::File("/tmp/b c".into())];
        assert_eq!(decode_forward(&encode_forward(&targets)), Some(targets));
        let hostile = format!(
            "{FORWARD_MAGIC}\nujavascript:alert(1)\nf../etc/passwd\nfrelative\nx?\nufieldnotes://ok\n"
        );
        assert_eq!(
            decode_forward(hostile.as_bytes()),
            Some(vec![url("fieldnotes://ok")])
        );
    }

    #[test]
    fn forwarding_refuses_what_is_not_a_message() {
        assert_eq!(decode_forward(b""), None);
        assert_eq!(decode_forward(b"hello\nufieldnotes://a\n"), None);
        assert_eq!(decode_forward(&[0xff, 0xfe]), None);
        let mut big = FORWARD_MAGIC.as_bytes().to_vec();
        big.resize(FORWARD_MAX_BYTES + 1, b'a');
        assert_eq!(decode_forward(&big), None);
        assert_eq!(
            decode_forward(format!("{FORWARD_MAGIC}\n").as_bytes()),
            Some(vec![])
        );
    }

    #[test]
    fn forwarding_never_grows_past_its_limit() {
        let long = Url::parse(&format!("x-a://{}", "a".repeat(8000))).unwrap();
        let targets = vec![Target::Url(long); ACTIVATION_MAX_ITEMS];
        assert!(encode_forward(&targets).len() <= FORWARD_MAX_BYTES);
    }

    #[test]
    fn dbus_names_and_paths_follow_glib() {
        assert_eq!(
            dbus_name("com.example.field-notes"),
            "com.example.field-notes"
        );
        assert_eq!(dbus_name("com.2fa.app"), "com._2fa.app");
        assert_eq!(
            dbus_path("com.example.field-notes"),
            "/com/example/field_notes"
        );
        assert_eq!(dbus_path("com.2fa.app"), "/com/_2fa/app");
    }

    /// A small deterministic generator, so the checks below cover many inputs and fail the
    /// same way every run.
    struct Lcg(u64);

    impl Lcg {
        fn next(&mut self) -> u64 {
            self.0 = self
                .0
                .wrapping_mul(6_364_136_223_846_793_005)
                .wrapping_add(1_442_695_040_888_963_407);
            self.0 >> 33
        }

        fn bytes(&mut self, alphabet: &[u8], max: usize) -> Vec<u8> {
            let len = (self.next() as usize) % (max + 1);
            (0..len)
                .map(|_| alphabet[(self.next() as usize) % alphabet.len()])
                .collect()
        }
    }

    const ALPHABET: &[u8] = b"uf\n:/.%-_aZ09 \0\x1b\xff\xc3\xa9javscript:data:file:///..";

    #[test]
    fn decoding_any_message_yields_only_checked_targets() {
        let mut random = Lcg(7);
        for _ in 0..5_000 {
            let mut message = FORWARD_MAGIC.as_bytes().to_vec();
            message.push(b'\n');
            message.extend(random.bytes(ALPHABET, 96));
            for target in decode_forward(&message).unwrap_or_default() {
                match target {
                    Target::Url(url) => {
                        assert!(check_incoming_url(url.as_str()).is_some(), "{url}");
                        assert!(!NEVER_OPENED_SCHEMES.contains(&url.scheme()));
                    }
                    Target::File(path) => assert!(check_incoming_path(&path).is_some()),
                }
            }
        }
    }

    #[test]
    fn replies_from_any_text_are_bounded_and_clean() {
        let mut random = Lcg(11);
        for _ in 0..5_000 {
            let text = String::from_utf8_lossy(&random.bytes(ALPHABET, 64)).into_owned();
            let reply = clean_reply(&text);
            assert!(reply.len() <= REPLY_MAX_BYTES);
            assert!(
                reply
                    .chars()
                    .all(|c| !c.is_control() || matches!(c, '\n' | '\r' | '\t'))
            );
        }
    }
}
