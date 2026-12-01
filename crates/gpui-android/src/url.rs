//! Which links the platform hands to another app. Kotlin checks again after `Uri.parse`, so a
//! link must pass both parsers.

/// What `Platform::open_url` opens when the app names no list of its own.
pub const DEFAULT_SCHEMES: [&str; 3] = ["http", "https", "mailto"];

/// Never opened, whatever the app allows: they reach into other apps' components or files, or
/// run script.
const REFUSED: [&str; 5] = ["intent", "android-app", "file", "content", "javascript"];

/// The link's scheme in lowercase when it is one of `allowed` and not refused.
pub fn allowed_scheme(url: &str, allowed: &[&str]) -> Option<String> {
    if url.is_empty() || url.chars().any(|c| c.is_control() || c.is_whitespace()) {
        return None;
    }
    let (scheme, rest) = url.split_once(':')?;
    let mut chars = scheme.chars();
    let valid = chars.next().is_some_and(|c| c.is_ascii_alphabetic())
        && chars.all(|c| c.is_ascii_alphanumeric() || matches!(c, '+' | '-' | '.'));
    if !valid || rest.is_empty() {
        return None;
    }
    let scheme = scheme.to_ascii_lowercase();
    if REFUSED.contains(&scheme.as_str()) {
        return None;
    }
    if matches!(scheme.as_str(), "http" | "https") && !rest.starts_with("//") {
        return None;
    }
    allowed
        .iter()
        .any(|allowed| allowed.eq_ignore_ascii_case(&scheme))
        .then_some(scheme)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn https_link_is_allowed_by_default() {
        assert_eq!(
            allowed_scheme("https://example.com/a", &DEFAULT_SCHEMES),
            Some("https".into())
        );
    }

    #[test]
    fn scheme_case_does_not_matter() {
        assert_eq!(
            allowed_scheme("MAILTO:someone@example.com", &DEFAULT_SCHEMES),
            Some("mailto".into())
        );
    }

    #[test]
    fn intent_links_are_refused_even_when_allowed() {
        assert_eq!(
            allowed_scheme("intent://scan#Intent;end", &["intent"]),
            None
        );
    }

    #[test]
    fn javascript_is_refused() {
        assert_eq!(allowed_scheme("javascript:alert(1)", &["javascript"]), None);
    }

    #[test]
    fn schemes_outside_the_list_are_refused() {
        assert_eq!(allowed_scheme("tel:123", &DEFAULT_SCHEMES), None);
    }

    #[test]
    fn app_listed_schemes_are_allowed() {
        assert_eq!(allowed_scheme("tel:123", &["tel"]), Some("tel".into()));
    }

    #[test]
    fn http_without_an_authority_is_refused() {
        assert_eq!(allowed_scheme("https:example.com", &DEFAULT_SCHEMES), None);
    }

    #[test]
    fn links_with_whitespace_or_controls_are_refused() {
        assert_eq!(allowed_scheme("https://a.com/\nb", &DEFAULT_SCHEMES), None);
    }

    #[test]
    fn text_without_a_scheme_is_refused() {
        assert_eq!(allowed_scheme("example.com", &DEFAULT_SCHEMES), None);
    }
}
