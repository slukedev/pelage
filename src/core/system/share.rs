//! Sharing and revealing files: checks made before the platform's share sheet or file manager.

use std::fs;
use std::path::{Path, PathBuf};

use url::Url;

use super::{SystemError, TextRules, check_text};
use crate::core::dialogs::openable_scheme;

/// The most items one share may hold.
pub const SHARE_MAX_ITEMS: usize = 32;
/// The longest shared text, in bytes.
pub const SHARE_TEXT_MAX_BYTES: usize = 64 * 1024;
/// The longest shared link, in bytes.
pub const SHARE_URL_MAX_BYTES: usize = 8 * 1024;
/// Schemes never shared, whatever the app allows: they name a local file, another app's
/// content or component, or script, and would get past the checks a [`ShareItem::File`] gets.
pub(crate) const NEVER_SHARED_SCHEMES: [&str; 7] = [
    "file",
    "content",
    "intent",
    "android-app",
    "javascript",
    "data",
    "vbscript",
];

/// One thing to share.
#[derive(Clone, Debug, PartialEq, Eq)]
#[non_exhaustive]
pub enum ShareItem {
    /// Not blank, at most 64 KiB, no control characters except line breaks and tabs.
    Text(String),
    /// An absolute link whose scheme is allowed: `http`, `https` and `mailto`, or the app's own
    /// list through [`share_allowing`](crate::system::share_allowing). At most 8 KiB, and a
    /// valid URL. `file`, `content`, `intent`, `android-app`, `javascript`, `data` and
    /// `vbscript` links are refused whatever the list says. What is shared is the link in its
    /// standard form, as the `url` crate writes it.
    Url(String),
    /// An absolute path to an existing regular file. What is shared is the file the path
    /// resolves to when the share runs, symbolic links followed; a directory is refused.
    File(PathBuf),
}

/// How a share ended.
#[derive(Copy, Clone, PartialEq, Eq, Hash, Debug)]
#[non_exhaustive]
pub enum ShareOutcome {
    /// The user picked a destination. Some platforms cannot tell whether it then completed.
    Shared,
    Cancelled,
}

const TEXT: TextRules = TextRules {
    blank: "shared text is empty",
    too_long: "shared text is longer than 64 KiB",
    control: "shared text holds a control character other than a line break or tab",
};

/// `url` trimmed, checked and in its standard form.
fn check_url(url: &str, schemes: &[&str]) -> Result<String, SystemError> {
    let url = url.trim();
    if url.len() > SHARE_URL_MAX_BYTES {
        return Err(SystemError::InvalidInput(
            "a shared link is longer than 8 KiB",
        ));
    }
    if openable_scheme(url, schemes).is_none() {
        return Err(SystemError::InvalidInput(
            "a shared link's scheme is not one the app may share",
        ));
    }
    let parsed = Url::parse(url)
        .map_err(|_| SystemError::InvalidInput("a shared link is not a valid URL"))?;
    if NEVER_SHARED_SCHEMES.contains(&parsed.scheme()) {
        return Err(SystemError::InvalidInput(
            "a shared link's scheme is never shared",
        ));
    }
    let url = String::from(parsed);
    if url.len() > SHARE_URL_MAX_BYTES {
        return Err(SystemError::InvalidInput(
            "a shared link is longer than 8 KiB",
        ));
    }
    Ok(url)
}

fn check_path(path: &Path, what_relative: &'static str) -> Result<(), SystemError> {
    if path.as_os_str().is_empty() {
        return Err(SystemError::InvalidInput("the path is empty"));
    }
    if path.as_os_str().as_encoded_bytes().contains(&0) {
        return Err(SystemError::InvalidInput("the path holds a NUL byte"));
    }
    if !path.is_absolute() {
        return Err(SystemError::InvalidInput(what_relative));
    }
    Ok(())
}

/// Items that passed every check that needs no file system. A platform calls
/// [`ShareRequest::resolve`] on the background executor before it shows anything.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct ShareRequest {
    items: Vec<ShareItem>,
}

impl ShareRequest {
    /// Checks `items`: 1 to [`SHARE_MAX_ITEMS`] of them, text and links as [`ShareItem`] says,
    /// file paths absolute and free of NUL bytes. Links are trimmed and parsed.
    pub fn new(items: Vec<ShareItem>, schemes: &[&str]) -> Result<Self, SystemError> {
        if items.is_empty() {
            return Err(SystemError::InvalidInput("there is nothing to share"));
        }
        if items.len() > SHARE_MAX_ITEMS {
            return Err(SystemError::InvalidInput("a share holds at most 32 items"));
        }
        let items = items
            .into_iter()
            .map(|item| match item {
                ShareItem::Text(text) => {
                    check_text(&text, SHARE_TEXT_MAX_BYTES, true, TEXT)?;
                    Ok(ShareItem::Text(text))
                }
                ShareItem::Url(url) => check_url(&url, schemes).map(ShareItem::Url),
                ShareItem::File(path) => {
                    check_path(&path, "a shared file's path is not absolute")?;
                    Ok(ShareItem::File(path))
                }
            })
            .collect::<Result<_, _>>()?;
        Ok(Self { items })
    }

    /// The items to share, each file's path made canonical (symbolic links and `..` resolved)
    /// and checked to be a regular file. Blocking: call it on the background executor.
    ///
    /// The canonical path is what reaches the OS, so a link changed after this call cannot
    /// redirect the share. The file itself can still change or vanish before the receiving app
    /// reads it.
    #[cfg_attr(target_os = "linux", allow(dead_code))]
    pub fn resolve(self) -> Result<Vec<ShareItem>, SystemError> {
        self.items
            .into_iter()
            .map(|item| match item {
                ShareItem::File(path) => resolve_file(&path).map(ShareItem::File),
                other => Ok(other),
            })
            .collect()
    }

    /// The items as checked, before [`ShareRequest::resolve`].
    #[cfg(test)]
    pub fn items(&self) -> &[ShareItem] {
        &self.items
    }
}

#[cfg_attr(target_os = "linux", allow(dead_code))]
fn resolve_file(path: &Path) -> Result<PathBuf, SystemError> {
    // The path is the user's content, and names their account: the error names neither.
    let failed =
        |error: std::io::Error| SystemError::Failed(format!("cannot share a file: {error}"));
    let canonical = fs::canonicalize(path).map_err(failed)?;
    let metadata = fs::metadata(&canonical).map_err(failed)?;
    if !metadata.is_file() {
        return Err(SystemError::InvalidInput(
            "a shared file is a directory or not a regular file",
        ));
    }
    Ok(canonical)
}

/// A path to show in the file manager, checked without touching the file system: absolute and
/// free of NUL bytes. A platform calls [`RevealRequest::resolve`] on the background executor.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct RevealRequest {
    path: PathBuf,
}

impl RevealRequest {
    pub fn new(path: &Path) -> Result<Self, SystemError> {
        check_path(path, "the path to reveal is not absolute")?;
        Ok(Self {
            path: path.to_path_buf(),
        })
    }

    /// The path made canonical; a file or a directory, which must exist. Blocking: call it on
    /// the background executor.
    pub fn resolve(self) -> Result<PathBuf, SystemError> {
        fs::canonicalize(&self.path)
            .map_err(|error| SystemError::Failed(format!("cannot reveal the path: {error}")))
    }
}

#[cfg(test)]
mod tests {
    use super::super::testing::TempDir;
    use super::*;
    use crate::core::dialogs::OPENABLE_SCHEMES;

    fn request(items: Vec<ShareItem>) -> Result<ShareRequest, SystemError> {
        ShareRequest::new(items, &OPENABLE_SCHEMES)
    }

    fn invalid(rule: &'static str) -> Result<ShareRequest, SystemError> {
        Err(SystemError::InvalidInput(rule))
    }

    #[test]
    fn an_empty_share_is_rejected() {
        assert_eq!(request(vec![]), invalid("there is nothing to share"));
    }

    #[test]
    fn a_share_holds_at_most_32_items() {
        let text = || ShareItem::Text("x".into());
        assert!(request((0..32).map(|_| text()).collect()).is_ok());
        assert_eq!(
            request((0..33).map(|_| text()).collect()),
            invalid("a share holds at most 32 items")
        );
    }

    #[test]
    fn text_follows_the_multiline_rules() {
        assert!(request(vec![ShareItem::Text("a\r\nb\tc".into())]).is_ok());
        assert_eq!(
            request(vec![ShareItem::Text("  ".into())]),
            invalid("shared text is empty")
        );
        assert_eq!(
            request(vec![ShareItem::Text("a\0b".into())]),
            invalid("shared text holds a control character other than a line break or tab")
        );
        assert_eq!(
            request(vec![ShareItem::Text("a".repeat(SHARE_TEXT_MAX_BYTES + 1))]),
            invalid("shared text is longer than 64 KiB")
        );
        assert!(request(vec![ShareItem::Text("a".repeat(SHARE_TEXT_MAX_BYTES))]).is_ok());
    }

    #[test]
    fn links_with_allowed_schemes_are_trimmed() {
        let shared = request(vec![ShareItem::Url("  https://example.com/a  ".into())]).unwrap();
        assert_eq!(
            shared.items(),
            [ShareItem::Url("https://example.com/a".into())]
        );
    }

    #[test]
    fn links_with_other_schemes_are_rejected() {
        for url in [
            "javascript:alert(1)",
            "file:///etc/passwd",
            "https:",
            "no scheme",
            "https://a\nb",
        ] {
            assert_eq!(
                request(vec![ShareItem::Url(url.into())]),
                invalid("a shared link's scheme is not one the app may share"),
                "{url:?}"
            );
        }
    }

    #[test]
    fn the_apps_own_schemes_are_allowed() {
        assert!(ShareRequest::new(vec![ShareItem::Url("notes://x".into())], &["notes"]).is_ok());
    }

    #[test]
    fn some_schemes_are_never_shared_whatever_the_app_allows() {
        let all = [
            "https",
            "file",
            "content",
            "intent",
            "android-app",
            "javascript",
            "data",
            "vbscript",
        ];
        for url in [
            "file:///etc/passwd",
            "FILE:///etc/passwd",
            "content://com.example.provider/secret",
            "intent://scan/#Intent;scheme=zxing;end",
            "android-app://com.example/https/example.com",
            "javascript:alert(1)",
            "data:text/html,<script>alert(1)</script>",
            "vbscript:msgbox(1)",
        ] {
            assert_eq!(
                ShareRequest::new(vec![ShareItem::Url(url.into())], &all),
                invalid("a shared link's scheme is never shared"),
                "{url:?}"
            );
        }
    }

    #[test]
    fn a_malformed_link_is_rejected_before_any_platform_sees_it() {
        for url in [
            "https://",
            "https://exa mple.com/",
            "http://[::1/",
            "https://example.com:99999/",
        ] {
            assert_eq!(
                request(vec![ShareItem::Url(url.into())]),
                invalid("a shared link is not a valid URL"),
                "{url:?}"
            );
        }
    }

    #[test]
    fn a_link_is_shared_in_its_standard_form() {
        let shared = request(vec![
            ShareItem::Url("HTTPS://Example.COM".into()),
            ShareItem::Url("mailto:a@b.c".into()),
        ])
        .unwrap();
        assert_eq!(
            shared.items(),
            [
                ShareItem::Url("https://example.com/".into()),
                ShareItem::Url("mailto:a@b.c".into())
            ]
        );
    }

    #[test]
    fn an_overlong_link_is_rejected() {
        let url = format!("https://e.com/{}", "a".repeat(SHARE_URL_MAX_BYTES));
        assert_eq!(
            request(vec![ShareItem::Url(url)]),
            invalid("a shared link is longer than 8 KiB")
        );
    }

    #[test]
    fn a_relative_or_empty_file_path_is_rejected() {
        assert_eq!(
            request(vec![ShareItem::File("notes.txt".into())]),
            invalid("a shared file's path is not absolute")
        );
        assert_eq!(
            request(vec![ShareItem::File(PathBuf::new())]),
            invalid("the path is empty")
        );
    }

    #[cfg(unix)]
    #[test]
    fn a_file_path_with_nul_is_rejected() {
        use std::ffi::OsStr;
        use std::os::unix::ffi::OsStrExt;

        let path = PathBuf::from(OsStr::from_bytes(b"/tmp/a\0b"));
        assert_eq!(
            request(vec![ShareItem::File(path)]),
            invalid("the path holds a NUL byte")
        );
    }

    #[test]
    fn resolving_a_file_makes_its_path_canonical() {
        let temp = TempDir::new();
        let file = temp.path().join("a.txt");
        fs::write(&file, b"x").unwrap();
        fs::create_dir(temp.path().join("sub")).unwrap();
        let roundabout = temp.path().join("sub").join("..").join("a.txt");
        let resolved = request(vec![
            ShareItem::File(roundabout),
            ShareItem::Text("t".into()),
        ])
        .unwrap()
        .resolve()
        .unwrap();
        assert_eq!(
            resolved,
            vec![
                ShareItem::File(fs::canonicalize(&file).unwrap()),
                ShareItem::Text("t".into())
            ]
        );
    }

    #[test]
    fn resolving_a_directory_is_refused() {
        let temp = TempDir::new();
        assert_eq!(
            request(vec![ShareItem::File(temp.path().to_path_buf())])
                .unwrap()
                .resolve(),
            Err(SystemError::InvalidInput(
                "a shared file is a directory or not a regular file"
            ))
        );
    }

    #[test]
    fn resolving_a_missing_file_fails_without_naming_it() {
        let temp = TempDir::new();
        let result = request(vec![ShareItem::File(temp.path().join("secret-plans.txt"))])
            .unwrap()
            .resolve();
        let Err(SystemError::Failed(message)) = result else {
            panic!("{result:?}");
        };
        assert!(!message.contains("secret-plans"), "{message}");
        assert!(
            !message.contains(&*temp.path().to_string_lossy()),
            "{message}"
        );
    }

    #[cfg(unix)]
    #[test]
    fn a_symlink_shares_its_target() {
        let temp = TempDir::new();
        let target = temp.path().join("target.txt");
        fs::write(&target, b"x").unwrap();
        let link = temp.path().join("link.txt");
        std::os::unix::fs::symlink(&target, &link).unwrap();
        let resolved = request(vec![ShareItem::File(link)])
            .unwrap()
            .resolve()
            .unwrap();
        assert_eq!(
            resolved,
            vec![ShareItem::File(fs::canonicalize(&target).unwrap())]
        );
    }

    #[cfg(unix)]
    #[test]
    fn a_symlink_to_a_directory_is_refused() {
        let temp = TempDir::new();
        let link = temp.path().join("dir-link");
        std::os::unix::fs::symlink(temp.path(), &link).unwrap();
        assert!(matches!(
            request(vec![ShareItem::File(link)]).unwrap().resolve(),
            Err(SystemError::InvalidInput(_))
        ));
    }

    #[test]
    fn reveal_requires_an_absolute_path() {
        assert_eq!(
            RevealRequest::new(Path::new("a/b")),
            Err(SystemError::InvalidInput(
                "the path to reveal is not absolute"
            ))
        );
        assert_eq!(
            RevealRequest::new(Path::new("")),
            Err(SystemError::InvalidInput("the path is empty"))
        );
    }

    #[test]
    fn reveal_resolves_files_and_directories() {
        let temp = TempDir::new();
        let file = temp.path().join("a.txt");
        fs::write(&file, b"x").unwrap();
        assert_eq!(
            RevealRequest::new(&file).unwrap().resolve(),
            Ok(fs::canonicalize(&file).unwrap())
        );
        assert_eq!(
            RevealRequest::new(temp.path()).unwrap().resolve(),
            Ok(fs::canonicalize(temp.path()).unwrap())
        );
    }

    #[test]
    fn revealing_a_missing_path_fails_without_naming_it() {
        let temp = TempDir::new();
        let result = RevealRequest::new(&temp.path().join("secret-plans"))
            .unwrap()
            .resolve();
        let Err(SystemError::Failed(message)) = result else {
            panic!("{result:?}");
        };
        assert!(!message.contains("secret-plans"), "{message}");
    }

    mod properties {
        use proptest::prelude::*;

        use super::*;

        proptest! {
            /// Whatever the app allows and however the link is written, a link that passes is
            /// a parsed URL with an allowed scheme that is never one of the refused ones, and
            /// it parses back to itself.
            #[test]
            fn a_passed_link_is_standard_and_allowed(
                scheme in prop_oneof![
                    Just("https"), Just("FILE"), Just("Data"), Just("javascript"),
                    Just("intent"), Just("content"), Just("android-app"), Just("vbscript"),
                    Just("notes"), Just(" https"), Just("\u{a0}file"),
                ],
                rest in "[:/a-zA-Z0-9%@.?#&=\\\\ ]{0,24}",
            ) {
                let allowed = [
                    "https", "file", "data", "javascript", "intent", "content", "android-app",
                    "vbscript", "notes",
                ];
                let url = format!("{scheme}{rest}");
                if let Ok(request) = ShareRequest::new(vec![ShareItem::Url(url)], &allowed) {
                    let [ShareItem::Url(shared)] = request.items() else {
                        panic!("one link in, one link out");
                    };
                    let parsed = Url::parse(shared).unwrap();
                    prop_assert!(allowed.contains(&parsed.scheme()));
                    prop_assert!(!NEVER_SHARED_SCHEMES.contains(&parsed.scheme()));
                    prop_assert_eq!(parsed.as_str(), shared.as_str());
                    prop_assert!(shared.len() <= SHARE_URL_MAX_BYTES);
                }
            }
        }
    }
}
