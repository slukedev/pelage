//! Links the app opens in another app, and the URL schemes it claims for itself.

use url::Url;

use super::SystemError;
use super::share::NEVER_SHARED_SCHEMES;
use crate::core::dialogs::openable_scheme;

/// The longest link [`open_url`](crate::system::open_url) opens, in bytes.
pub const OPEN_URL_MAX_BYTES: usize = 8 * 1024;

/// Schemes no app may claim: the web, files, script and data, and schemes the systems route
/// themselves. `pelage-app` refuses the same list in `NativeApp.toml`.
const RESERVED_SCHEMES: &[&str] = &[
    "about",
    "android-app",
    "blob",
    "chrome",
    "content",
    "data",
    "file",
    "filesystem",
    "ftp",
    "http",
    "https",
    "intent",
    "jar",
    "javascript",
    "mailto",
    "resource",
    "sms",
    "tel",
    "vbscript",
    "view-source",
    "ws",
    "wss",
];

/// `url` trimmed, checked and in its standard form, for
/// [`open_url`](crate::system::open_url): at most 8 KiB, one line, a valid URL whose scheme is
/// in `schemes`, and never a scheme that names a local file, another app's component or script,
/// whatever `schemes` says.
pub(crate) fn check_open_url(url: &str, schemes: &[&str]) -> Result<String, SystemError> {
    let url = url.trim();
    if url.len() > OPEN_URL_MAX_BYTES {
        return Err(SystemError::InvalidInput("the link is longer than 8 KiB"));
    }
    if openable_scheme(url, schemes).is_none() {
        return Err(SystemError::InvalidInput(
            "the link's scheme is not one the app may open",
        ));
    }
    let parsed =
        Url::parse(url).map_err(|_| SystemError::InvalidInput("the link is not a valid URL"))?;
    if NEVER_SHARED_SCHEMES.contains(&parsed.scheme()) {
        return Err(SystemError::InvalidInput(
            "the link's scheme is never opened",
        ));
    }
    let url = String::from(parsed);
    if url.len() > OPEN_URL_MAX_BYTES {
        return Err(SystemError::InvalidInput("the link is longer than 8 KiB"));
    }
    Ok(url)
}

/// A scheme the app claims: RFC 3986 (`ALPHA *( ALPHA / DIGIT / "+" / "-" / "." )`), lowercase,
/// 2 to 39 characters (the MSIX limit), and not one of the reserved schemes; the rule
/// `NativeApp.toml`'s `[urls] schemes` follows.
pub(crate) fn validate_app_scheme(scheme: &str) -> Result<(), SystemError> {
    let grammar = scheme.starts_with(|c: char| c.is_ascii_lowercase())
        && scheme.bytes().all(|b| {
            b.is_ascii_lowercase() || b.is_ascii_digit() || matches!(b, b'+' | b'-' | b'.')
        });
    if !grammar || !(2..=39).contains(&scheme.len()) {
        return Err(SystemError::InvalidInput(
            "a URL scheme is 2 to 39 lowercase letters, digits, '+', '-' and '.', starting with a letter",
        ));
    }
    if RESERVED_SCHEMES.contains(&scheme) || scheme.starts_with("ms-") {
        return Err(SystemError::InvalidInput(
            "a URL scheme is reserved by the system or the web",
        ));
    }
    Ok(())
}

/// Checks every scheme and refuses an empty list or one that names a scheme twice.
pub(crate) fn validate_app_schemes(schemes: &[&str]) -> Result<(), SystemError> {
    if schemes.is_empty() || schemes.len() > 16 {
        return Err(SystemError::InvalidInput("register 1 to 16 URL schemes"));
    }
    for (index, scheme) in schemes.iter().enumerate() {
        validate_app_scheme(scheme)?;
        if schemes[..index].contains(scheme) {
            return Err(SystemError::InvalidInput("a URL scheme is listed twice"));
        }
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::core::dialogs::OPENABLE_SCHEMES;

    #[test]
    fn web_and_mail_links_open_in_their_standard_form() {
        assert_eq!(
            check_open_url("  HTTPS://Example.COM ", &OPENABLE_SCHEMES),
            Ok("https://example.com/".to_owned())
        );
        assert_eq!(
            check_open_url("mailto:ana@example.com", &OPENABLE_SCHEMES),
            Ok("mailto:ana@example.com".to_owned())
        );
    }

    #[test]
    fn other_schemes_need_the_apps_list() {
        assert!(check_open_url("bureau://day/today", &OPENABLE_SCHEMES).is_err());
        assert_eq!(
            check_open_url("bureau://day/today", &["bureau"]),
            Ok("bureau://day/today".to_owned())
        );
    }

    #[test]
    fn local_and_script_links_never_open_whatever_the_list_says() {
        for url in [
            "file:///etc/passwd",
            "javascript:alert(1)",
            "data:text/html,hi",
            "intent://x#Intent;end",
            "content://a/b",
            "vbscript:x",
            "android-app://com.example",
        ] {
            let scheme = url.split(':').next().unwrap();
            assert!(
                matches!(
                    check_open_url(url, &[scheme]),
                    Err(SystemError::InvalidInput(_))
                ),
                "{url}"
            );
        }
    }

    #[test]
    fn malformed_overlong_and_multiline_links_are_refused() {
        assert!(check_open_url("https://", &OPENABLE_SCHEMES).is_err());
        assert!(check_open_url("https://a\nb", &OPENABLE_SCHEMES).is_err());
        let long = format!("https://example.com/{}", "a".repeat(OPEN_URL_MAX_BYTES));
        assert!(check_open_url(&long, &OPENABLE_SCHEMES).is_err());
    }

    #[test]
    fn app_schemes_follow_the_manifests_rule() {
        for scheme in ["bureau", "my-app+x.y2", "ab"] {
            assert_eq!(validate_app_scheme(scheme), Ok(()), "{scheme}");
        }
        for scheme in [
            "", "a", "Bureau", "1app", "my_app", "bureau:", "https", "file", "ms-word",
        ] {
            assert!(validate_app_scheme(scheme).is_err(), "{scheme}");
        }
        assert!(validate_app_scheme(&"a".repeat(40)).is_err());
    }

    #[test]
    fn a_scheme_list_is_one_to_sixteen_distinct_schemes() {
        assert_eq!(validate_app_schemes(&["bureau", "bureau-dev"]), Ok(()));
        assert!(validate_app_schemes(&[]).is_err());
        assert!(validate_app_schemes(&["bureau", "bureau"]).is_err());
    }
}
