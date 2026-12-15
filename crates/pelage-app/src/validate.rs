//! Field rules. Each function returns the message for [`Error::Invalid`](crate::Error::Invalid);
//! the caller adds the field's name.

/// Longest app id, in bytes, as the runtime's rule allows.
pub const MAX_ID_LEN: usize = 155;
/// Longest single-line text field, in bytes.
pub const MAX_LINE_LEN: usize = 512;

/// Checks single-line text: non-empty after trimming, at most `max` bytes, no control
/// characters, no bidirectional overrides or isolates, no XML noncharacters.
pub fn single_line(text: &str, max: usize) -> Result<(), String> {
    if text.trim().is_empty() {
        return Err("must not be empty".into());
    }
    if text.trim() != text {
        return Err("must not start or end with whitespace".into());
    }
    if text.len() > max {
        return Err(format!("is {} bytes; the limit is {max}", text.len()));
    }
    if let Some(c) = text.chars().find(|c| c.is_control()) {
        return Err(format!(
            "contains the control character U+{:04X}; use plain text on one line",
            c as u32
        ));
    }
    if let Some(c) = text.chars().find(|c| is_bidi_control(*c)) {
        return Err(format!(
            "contains the bidirectional formatting character U+{:04X}, which can make the \
             text display differently from what it is; remove it",
            c as u32
        ));
    }
    if let Some(c) = text.chars().find(|c| matches!(c, '\u{FFFE}' | '\u{FFFF}')) {
        return Err(format!(
            "contains the noncharacter U+{:04X}; remove it",
            c as u32
        ));
    }
    Ok(())
}

/// Longest long description, in bytes: Google Play's limit for a full description.
pub const MAX_LONG_TEXT_LEN: usize = 4000;

/// Splits text into paragraphs at blank lines, joining the lines inside one with a space, so a
/// TOML multi-line string can wrap. Each paragraph follows [`single_line`]'s rules.
pub fn paragraphs(text: &str, max: usize) -> Result<Vec<String>, String> {
    if text.len() > max {
        return Err(format!("is {} bytes; the limit is {max}", text.len()));
    }
    let mut paragraphs = Vec::new();
    let mut current: Vec<&str> = Vec::new();
    for line in text.lines().map(str::trim) {
        if line.is_empty() {
            if !current.is_empty() {
                paragraphs.push(current.join(" "));
                current.clear();
            }
        } else {
            current.push(line);
        }
    }
    if !current.is_empty() {
        paragraphs.push(current.join(" "));
    }
    if paragraphs.is_empty() {
        return Err("must not be empty".into());
    }
    for (number, paragraph) in paragraphs.iter().enumerate() {
        single_line(paragraph, max).map_err(|m| format!("paragraph {} {m}", number + 1))?;
    }
    Ok(paragraphs)
}

fn is_bidi_control(c: char) -> bool {
    matches!(c, '\u{202A}'..='\u{202E}' | '\u{2066}'..='\u{2069}' | '\u{061C}')
}

/// Checks an app id with the runtime's rule: ASCII letters, digits, `-` and `.`, at least two
/// non-empty dot-separated segments, at most [`MAX_ID_LEN`] bytes.
pub fn app_id(id: &str) -> Result<(), String> {
    if id.is_empty() {
        return Err("must not be empty; use reverse DNS such as \"com.example.notes\"".into());
    }
    if id.len() > MAX_ID_LEN {
        return Err(format!("is {} bytes; the limit is {MAX_ID_LEN}", id.len()));
    }
    if let Some(c) = id
        .chars()
        .find(|c| !(c.is_ascii_alphanumeric() || *c == '-' || *c == '.'))
    {
        return Err(format!(
            "contains {c:?}; use only ASCII letters, digits, '-' and '.', as in \"com.example.notes\""
        ));
    }
    let segments: Vec<&str> = id.split('.').collect();
    if segments.len() < 2 {
        return Err(
            "needs at least two segments separated by '.', such as \"com.example.notes\"".into(),
        );
    }
    if segments.iter().any(|segment| segment.is_empty()) {
        return Err("has an empty segment (a leading, trailing or doubled '.')".into());
    }
    Ok(())
}

/// Turns a valid app id into an Android `applicationId`: `-` becomes `_`.
///
/// Fails when a segment starts with something other than a letter, which Android forbids and no
/// rewrite fixes without changing the id's meaning.
pub fn android_id_from(id: &str) -> Result<String, String> {
    let sanitized = id.replace('-', "_");
    android_id(&sanitized).map_err(|message| {
        format!(
            "{message}; set [platforms.android] application_id to an id Android accepts \
             (each segment starts with a letter; letters, digits and '_' only)"
        )
    })?;
    Ok(sanitized)
}

/// Checks an Android `applicationId`: two or more segments, each starting with an ASCII letter,
/// then ASCII letters, digits or `_`.
pub fn android_id(id: &str) -> Result<(), String> {
    if id.split('.').count() < 2 {
        return Err("Android needs at least two segments".into());
    }
    if id.len() > MAX_ID_LEN {
        return Err(format!("is {} bytes; the limit is {MAX_ID_LEN}", id.len()));
    }
    for segment in id.split('.') {
        let mut chars = segment.chars();
        match chars.next() {
            Some(c) if c.is_ascii_alphabetic() => {}
            _ => {
                return Err(format!(
                    "the segment {segment:?} does not start with a letter, which Android requires"
                ));
            }
        }
        if let Some(c) = chars.find(|c| !(c.is_ascii_alphanumeric() || *c == '_')) {
            return Err(format!(
                "the segment {segment:?} contains {c:?}, which Android forbids"
            ));
        }
    }
    Ok(())
}

/// URL schemes an app may not claim: the web, files, script and data URLs, and schemes the
/// operating systems route themselves.
pub const RESERVED_SCHEMES: &[&str] = &[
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
    "ms-settings",
    "resource",
    "sms",
    "tel",
    "vbscript",
    "view-source",
    "ws",
    "wss",
];

/// Checks a URL scheme: RFC 3986 grammar (`ALPHA *( ALPHA / DIGIT / "+" / "-" / "." )`),
/// lowercase, 2 to 39 characters (the MSIX limit), and not reserved.
pub fn url_scheme(scheme: &str) -> Result<(), String> {
    if scheme.ends_with(':') || scheme.contains("://") {
        return Err(format!(
            "write the scheme alone, without ':' or '//', such as {:?}",
            scheme
                .trim_end_matches(':')
                .split(':')
                .next()
                .unwrap_or_default()
        ));
    }
    let mut chars = scheme.chars();
    if !chars.next().is_some_and(|c| c.is_ascii_alphabetic()) {
        return Err(format!("{scheme:?} must start with a letter (RFC 3986)"));
    }
    if let Some(c) = chars.find(|c| !(c.is_ascii_alphanumeric() || matches!(c, '+' | '-' | '.'))) {
        return Err(format!(
            "{scheme:?} contains {c:?}; a scheme has letters, digits, '+', '-' and '.' (RFC 3986)"
        ));
    }
    let lowercase = scheme.to_ascii_lowercase();
    if RESERVED_SCHEMES.contains(&lowercase.as_str()) || lowercase.starts_with("ms-") {
        return Err(format!(
            "{scheme:?} is reserved by the system or the web; claim a scheme of your own, such as \"myapp\""
        ));
    }
    if scheme.chars().any(|c| c.is_ascii_uppercase()) {
        return Err(format!(
            "{scheme:?} has uppercase letters; schemes are case-insensitive, so write it in lowercase: {:?}",
            scheme.to_ascii_lowercase()
        ));
    }
    if !(2..=39).contains(&scheme.len()) {
        return Err(format!("{scheme:?} must be 2 to 39 characters long"));
    }
    Ok(())
}

/// Parses `#RRGGBB`, either case.
pub fn color(text: &str) -> Result<[u8; 3], String> {
    let hex = text
        .strip_prefix('#')
        .filter(|hex| hex.len() == 6 && hex.chars().all(|c| c.is_ascii_hexdigit()))
        .ok_or_else(|| {
            format!("{text:?} is not a colour; write it as #RRGGBB, such as \"#1E6FD9\"")
        })?;
    let channel = |i: usize| u8::from_str_radix(&hex[i..i + 2], 16).map_err(|e| e.to_string());
    Ok([channel(0)?, channel(2)?, channel(4)?])
}

/// A version split into its numeric core and the rest.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Version {
    /// The text as written.
    pub text: String,
    /// Major, minor and patch; missing parts are 0.
    pub core: [u16; 3],
    /// How many numeric parts were written (1 to 3).
    pub parts: usize,
}

/// Checks a version: one to three dot-separated numbers, each at most 65535 (the Windows
/// limit), optionally followed by a semver `-pre` or `+build` suffix.
pub fn version(text: &str) -> Result<Version, String> {
    let core_text = text.split(['-', '+']).next().unwrap_or_default();
    let suffix = &text[core_text.len()..];
    if suffix.len() == 1
        || suffix
            .chars()
            .skip(1)
            .any(|c| !(c.is_ascii_alphanumeric() || matches!(c, '.' | '-' | '+')))
    {
        return Err(format!(
            "{text:?} has an invalid suffix; use a version such as \"1.2.0\" or \"1.2.0-beta.1\""
        ));
    }
    let numbers: Vec<&str> = core_text.split('.').collect();
    if numbers.is_empty() || numbers.len() > 3 {
        return Err(format!(
            "{text:?} must have one to three numbers, such as \"1.2.0\""
        ));
    }
    let mut core = [0u16; 3];
    for (slot, number) in core.iter_mut().zip(&numbers) {
        if number.is_empty() || !number.chars().all(|c| c.is_ascii_digit()) {
            return Err(format!(
                "{text:?} is not a version; use numbers such as \"1.2.0\""
            ));
        }
        if number.len() > 1 && number.starts_with('0') {
            return Err(format!("{text:?} has a leading zero in {number:?}"));
        }
        *slot = number.parse().map_err(|_| {
            format!("{text:?} has {number:?}, above 65535, the largest part Windows allows")
        })?;
    }
    Ok(Version {
        text: text.to_string(),
        core,
        parts: numbers.len(),
    })
}

/// Checks an OS version such as `26.0`: one to three numbers.
pub fn os_version(text: &str) -> Result<(), String> {
    let ok = !text.is_empty()
        && text.split('.').count() <= 3
        && text
            .split('.')
            .all(|n| !n.is_empty() && n.len() <= 5 && n.chars().all(|c| c.is_ascii_digit()));
    if ok {
        Ok(())
    } else {
        Err(format!("{text:?} is not a version; write it as \"26.0\""))
    }
}

/// Checks a MIME type: `type/subtype` per RFC 6838, lowercase, with a top-level type a document
/// can have.
pub fn mime(text: &str) -> Result<(), String> {
    const TYPES: &[&str] = &[
        "application",
        "audio",
        "font",
        "image",
        "model",
        "text",
        "video",
    ];
    let Some((top, sub)) = text.split_once('/') else {
        return Err(format!(
            "{text:?} is not a MIME type; write it as type/subtype, such as \"application/x-notes\""
        ));
    };
    if !TYPES.contains(&top) {
        return Err(format!(
            "{text:?} has the top-level type {top:?}; use one of {}",
            TYPES.join(", ")
        ));
    }
    let restricted = |name: &str| {
        !name.is_empty()
            && name.len() <= 127
            && name
                .chars()
                .next()
                .is_some_and(|c| c.is_ascii_alphanumeric())
            && name
                .chars()
                .all(|c| c.is_ascii_alphanumeric() || "!#$&-^_.+".contains(c))
    };
    if !restricted(sub) {
        return Err(format!(
            "{text:?} has an invalid subtype (RFC 6838: letters, digits and !#$&-^_.+)"
        ));
    }
    if text.chars().any(|c| c.is_ascii_uppercase()) {
        return Err(format!("{text:?} must be lowercase"));
    }
    Ok(())
}

/// Checks a file extension: lowercase ASCII letters and digits, `-` or `_` inside, 1 to 32
/// characters, no leading dot.
pub fn extension(text: &str) -> Result<(), String> {
    if let Some(rest) = text.strip_prefix('.') {
        return Err(format!("write the extension without the dot: {rest:?}"));
    }
    let ok = (1..=32).contains(&text.len())
        && text
            .chars()
            .next()
            .is_some_and(|c| c.is_ascii_alphanumeric())
        && text
            .chars()
            .all(|c| c.is_ascii_lowercase() || c.is_ascii_digit() || matches!(c, '-' | '_'));
    if ok {
        Ok(())
    } else {
        Err(format!(
            "{text:?} is not an extension; use 1 to 32 lowercase letters and digits, such as \"notes\""
        ))
    }
}

/// Checks an executable name: ASCII letters, digits, `-` and `_`, 1 to 64 characters, so it is
/// safe on every platform's command line and in file names.
pub fn executable(text: &str) -> Result<(), String> {
    let ok = (1..=64).contains(&text.len())
        && text
            .chars()
            .next()
            .is_some_and(|c| c.is_ascii_alphanumeric())
        && text
            .chars()
            .all(|c| c.is_ascii_alphanumeric() || matches!(c, '-' | '_'));
    if ok {
        Ok(())
    } else {
        Err(format!(
            "{text:?} is not an executable name; use ASCII letters, digits, '-' and '_', without \".exe\""
        ))
    }
}

/// Checks a date written `YYYY-MM-DD`.
pub fn date(text: &str) -> Result<(), String> {
    let bytes = text.as_bytes();
    let digits = |range: std::ops::Range<usize>| bytes[range].iter().all(u8::is_ascii_digit);
    let shape = bytes.len() == 10
        && bytes[4] == b'-'
        && bytes[7] == b'-'
        && digits(0..4)
        && digits(5..7)
        && digits(8..10);
    let month: u32 = if shape {
        text[5..7].parse().unwrap_or(0)
    } else {
        0
    };
    let day: u32 = if shape {
        text[8..10].parse().unwrap_or(0)
    } else {
        0
    };
    if shape && (1..=12).contains(&month) && (1..=31).contains(&day) {
        Ok(())
    } else {
        Err(format!("{text:?} is not a date; write it as YYYY-MM-DD"))
    }
}

/// Checks a homepage: an `https://` URL with a host, no whitespace or control characters.
pub fn https_url(text: &str) -> Result<(), String> {
    let host = text.strip_prefix("https://").unwrap_or_default();
    let ok = !host.is_empty()
        && !host.starts_with('/')
        && text.len() <= 2048
        && !text
            .chars()
            .any(|c| c.is_whitespace() || c.is_control() || matches!(c, '"' | '<' | '>' | '\\'));
    if ok {
        Ok(())
    } else {
        Err(format!(
            "{text:?} is not an https URL; write it as \"https://example.com\""
        ))
    }
}

/// Checks an app link (an Apple universal link, an Android App Link): `https://`, a lowercase
/// host name with at least one dot, and a path that starts and ends with `/`. No port, user,
/// query or fragment. Returns the host and the path.
pub fn app_link(text: &str) -> Result<(String, String), String> {
    let refuse = || {
        format!(
            "{text:?} is not an app link; write an https host and path prefix, such as \"https://example.com/open/\""
        )
    };
    let rest = text.strip_prefix("https://").ok_or_else(refuse)?;
    let (host, path) = match rest.find('/') {
        Some(slash) => (&rest[..slash], &rest[slash..]),
        None => (rest, "/"),
    };
    let label_ok = |label: &str| {
        (1..=63).contains(&label.len())
            && !label.starts_with('-')
            && !label.ends_with('-')
            && label
                .chars()
                .all(|c| c.is_ascii_lowercase() || c.is_ascii_digit() || c == '-')
    };
    if host.len() > 253 || !host.contains('.') || !host.split('.').all(label_ok) {
        return Err(format!(
            "{text:?} needs a lowercase host name such as \"example.com\", with no port or user"
        ));
    }
    let path_ok = path.len() <= 1024
        && path.ends_with('/')
        && !path.contains("//")
        && path
            .chars()
            .all(|c| c.is_ascii_alphanumeric() || matches!(c, '/' | '-' | '_' | '.' | '~'));
    if !path_ok || path.split('/').any(|part| part == "." || part == "..") {
        return Err(format!(
            "{text:?} needs a path prefix that ends with '/', of letters, digits, '-', '_', '.' and '~', with no query or fragment"
        ));
    }
    Ok((host.to_owned(), path.to_owned()))
}

/// Checks an SPDX license expression loosely: identifiers, `AND`, `OR`, `WITH` and parentheses.
pub fn license(text: &str) -> Result<(), String> {
    let ok = !text.is_empty()
        && text.len() <= 256
        && text
            .chars()
            .all(|c| c.is_ascii_alphanumeric() || matches!(c, '-' | '.' | '+' | ' ' | '(' | ')'));
    if ok {
        Ok(())
    } else {
        Err(format!(
            "{text:?} is not an SPDX license expression such as \"MIT OR Apache-2.0\""
        ))
    }
}

/// Checks an MSIX `Identity` publisher: an X.500 distinguished name starting with `CN=`.
pub fn msix_publisher(text: &str) -> Result<(), String> {
    single_line(text, 8192)?;
    if text.starts_with("CN=") && text.len() > 3 {
        Ok(())
    } else {
        Err(format!(
            "{text:?} must be the signing certificate's subject, starting with \"CN=\", such as \"CN=Example Ltd\""
        ))
    }
}

/// Turns a document type's name into a slug for identifiers: lowercase ASCII letters and digits
/// with single `-` between words, at most 64 characters; `fallback` when nothing is left.
pub fn slug(name: &str, fallback: &str) -> String {
    let mut slug = String::new();
    for c in name.chars() {
        if c.is_ascii_alphanumeric() {
            slug.push(c.to_ascii_lowercase());
        } else if !slug.is_empty() && !slug.ends_with('-') {
            slug.push('-');
        }
        if slug.len() >= 64 {
            break;
        }
    }
    let slug = slug.trim_end_matches('-');
    if slug.is_empty() || !slug.starts_with(|c: char| c.is_ascii_alphabetic()) {
        fallback.to_string()
    } else {
        slug.to_string()
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn single_line_accepts_emoji_and_punctuation() {
        assert_eq!(single_line("Rocket \u{1F680} & \"Co\" <3", 100), Ok(()));
    }

    #[test]
    fn single_line_rejects_empty() {
        assert!(single_line("   ", 10).unwrap_err().contains("empty"));
    }

    #[test]
    fn single_line_rejects_surrounding_whitespace() {
        assert!(single_line(" a", 10).unwrap_err().contains("whitespace"));
    }

    #[test]
    fn single_line_rejects_newline() {
        assert!(single_line("a\nb", 10).unwrap_err().contains("U+000A"));
    }

    #[test]
    fn single_line_rejects_nul() {
        assert!(single_line("a\0b", 10).unwrap_err().contains("U+0000"));
    }

    #[test]
    fn single_line_rejects_bidi_override() {
        assert!(
            single_line("a\u{202E}b", 10)
                .unwrap_err()
                .contains("U+202E")
        );
    }

    #[test]
    fn single_line_rejects_bidi_isolate() {
        assert!(
            single_line("a\u{2067}b", 10)
                .unwrap_err()
                .contains("U+2067")
        );
    }

    #[test]
    fn single_line_rejects_noncharacter() {
        assert!(single_line("a\u{FFFF}", 10).unwrap_err().contains("U+FFFF"));
    }

    #[test]
    fn single_line_rejects_text_over_the_limit() {
        assert!(single_line("abcd", 3).unwrap_err().contains("limit is 3"));
    }

    #[test]
    fn app_id_accepts_reverse_dns_with_hyphens() {
        assert_eq!(app_id("com.example.my-app2"), Ok(()));
    }

    #[test]
    fn app_id_rejects_one_segment() {
        assert!(app_id("notes").unwrap_err().contains("two segments"));
    }

    #[test]
    fn app_id_rejects_empty_segment() {
        assert!(app_id("com..notes").unwrap_err().contains("empty segment"));
        assert!(app_id(".com.notes").unwrap_err().contains("empty segment"));
        assert!(app_id("com.notes.").unwrap_err().contains("empty segment"));
    }

    #[test]
    fn app_id_rejects_underscore_and_slash() {
        assert!(app_id("com.my_app").unwrap_err().contains("'_'"));
        assert!(app_id("com.x/../y").unwrap_err().contains("'/'"));
    }

    #[test]
    fn app_id_rejects_non_ascii() {
        assert!(app_id("com.exämple").is_err());
    }

    #[test]
    fn app_id_rejects_empty() {
        assert!(app_id("").unwrap_err().contains("empty"));
    }

    #[test]
    fn app_id_accepts_exactly_the_limit() {
        let id = format!("a.{}", "b".repeat(MAX_ID_LEN - 2));
        assert_eq!(app_id(&id), Ok(()));
    }

    #[test]
    fn app_id_rejects_one_byte_over_the_limit() {
        let id = format!("a.{}", "b".repeat(MAX_ID_LEN - 1));
        assert!(app_id(&id).unwrap_err().contains("155"));
    }

    #[test]
    fn android_id_from_replaces_hyphens() {
        assert_eq!(
            android_id_from("com.example.my-app"),
            Ok("com.example.my_app".into())
        );
    }

    #[test]
    fn android_id_from_rejects_a_segment_starting_with_a_digit() {
        let message = android_id_from("com.example.2d").unwrap_err();
        assert!(message.contains("application_id"), "{message}");
    }

    #[test]
    fn android_id_rejects_a_segment_starting_with_an_underscore() {
        assert!(android_id("com._x").is_err());
    }

    #[test]
    fn android_id_rejects_one_segment() {
        assert!(android_id("app").is_err());
    }

    #[test]
    fn url_scheme_accepts_rfc3986_characters() {
        assert_eq!(url_scheme("my-app+x.y2"), Ok(()));
    }

    #[test]
    fn url_scheme_rejects_reserved() {
        for scheme in [
            "http",
            "https",
            "file",
            "javascript",
            "data",
            "mailto",
            "ms-calculator",
        ] {
            assert!(
                url_scheme(scheme).unwrap_err().contains("reserved"),
                "{scheme}"
            );
        }
    }

    #[test]
    fn url_scheme_rejects_reserved_in_any_case() {
        assert!(url_scheme("HTTPS").unwrap_err().contains("reserved"));
    }

    #[test]
    fn url_scheme_rejects_uppercase() {
        assert!(url_scheme("MyApp").unwrap_err().contains("\"myapp\""));
    }

    #[test]
    fn url_scheme_rejects_a_leading_digit() {
        assert!(
            url_scheme("1app")
                .unwrap_err()
                .contains("start with a letter")
        );
    }

    #[test]
    fn url_scheme_rejects_underscore() {
        assert!(url_scheme("my_app").unwrap_err().contains("'_'"));
    }

    #[test]
    fn url_scheme_rejects_a_trailing_colon() {
        assert!(url_scheme("myapp:").unwrap_err().contains("without ':'"));
        assert!(url_scheme("myapp://").unwrap_err().contains("without ':'"));
    }

    #[test]
    fn url_scheme_rejects_length_outside_2_to_39() {
        assert!(url_scheme("a").is_err());
        assert!(url_scheme(&"a".repeat(40)).is_err());
        assert_eq!(url_scheme(&"a".repeat(39)), Ok(()));
    }

    #[test]
    fn url_scheme_rejects_empty() {
        assert!(url_scheme("").is_err());
    }

    #[test]
    fn color_parses_either_case() {
        assert_eq!(color("#1e6FD9"), Ok([0x1E, 0x6F, 0xD9]));
    }

    #[test]
    fn color_rejects_short_form_and_missing_hash() {
        assert!(color("#fff").is_err());
        assert!(color("1E6FD9").is_err());
        assert!(color("#GGGGGG").is_err());
    }

    #[test]
    fn version_parses_three_parts() {
        let version = version("1.20.3").unwrap();
        assert_eq!((version.core, version.parts), ([1, 20, 3], 3));
    }

    #[test]
    fn version_pads_missing_parts() {
        assert_eq!(version("2").unwrap().core, [2, 0, 0]);
    }

    #[test]
    fn version_accepts_a_prerelease_suffix() {
        assert_eq!(version("1.2.0-beta.1+abc").unwrap().core, [1, 2, 0]);
    }

    #[test]
    fn version_rejects_four_parts() {
        assert!(version("1.2.3.4").is_err());
    }

    #[test]
    fn version_rejects_parts_over_65535() {
        assert!(version("1.65536.0").unwrap_err().contains("65535"));
    }

    #[test]
    fn version_rejects_text() {
        assert!(version("one").is_err());
        assert!(version("1..2").is_err());
        assert!(version("").is_err());
        assert!(version("1.2-").is_err());
        assert!(version("1.2-be ta").is_err());
    }

    #[test]
    fn version_rejects_leading_zero() {
        assert!(version("01.2").unwrap_err().contains("leading zero"));
    }

    #[test]
    fn os_version_accepts_major_minor() {
        assert_eq!(os_version("26.0"), Ok(()));
    }

    #[test]
    fn os_version_rejects_text() {
        assert!(os_version("26.x").is_err());
        assert!(os_version("").is_err());
    }

    #[test]
    fn mime_accepts_vendor_types() {
        assert_eq!(mime("application/vnd.example.notes+json"), Ok(()));
    }

    #[test]
    fn mime_rejects_missing_subtype() {
        assert!(mime("text").is_err());
        assert!(mime("text/").is_err());
    }

    #[test]
    fn mime_rejects_unknown_top_level_type() {
        assert!(mime("multipart/mixed").unwrap_err().contains("top-level"));
    }

    #[test]
    fn mime_rejects_uppercase() {
        assert!(mime("text/Plain").unwrap_err().contains("lowercase"));
    }

    #[test]
    fn mime_rejects_parameters() {
        assert!(mime("text/plain; charset=utf-8").is_err());
    }

    #[test]
    fn extension_rejects_a_leading_dot() {
        assert!(extension(".notes").unwrap_err().contains("without the dot"));
    }

    #[test]
    fn extension_rejects_uppercase_and_separators() {
        assert!(extension("Notes").is_err());
        assert!(extension("a/b").is_err());
        assert!(extension("").is_err());
    }

    #[test]
    fn extension_accepts_lowercase_and_digits() {
        assert_eq!(extension("mp4"), Ok(()));
    }

    #[test]
    fn executable_rejects_spaces_and_dots() {
        assert!(executable("my app").is_err());
        assert!(executable("app.exe").is_err());
        assert!(executable("-rf").is_err());
    }

    #[test]
    fn date_accepts_iso_dates() {
        assert_eq!(date("2026-12-05"), Ok(()));
    }

    #[test]
    fn date_rejects_other_shapes() {
        assert!(date("2026-13-01").is_err());
        assert!(date("05-12-2026").is_err());
        assert!(date("2026-1-5").is_err());
    }

    #[test]
    fn https_url_rejects_http_and_spaces() {
        assert!(https_url("http://example.com").is_err());
        assert!(https_url("https://exa mple.com").is_err());
        assert!(https_url("https://").is_err());
        assert_eq!(https_url("https://example.com/app"), Ok(()));
    }

    #[test]
    fn license_accepts_spdx_expressions() {
        assert_eq!(license("MIT OR Apache-2.0"), Ok(()));
        assert!(license("MIT; rm").is_err());
    }

    #[test]
    fn msix_publisher_needs_cn() {
        assert_eq!(msix_publisher("CN=Example Ltd, O=Example"), Ok(()));
        assert!(msix_publisher("Example").is_err());
    }

    #[test]
    fn slug_lowercases_and_joins_words() {
        assert_eq!(slug("Rich Text Notes!", "doc"), "rich-text-notes");
    }

    #[test]
    fn slug_falls_back_when_nothing_is_left() {
        assert_eq!(slug("\u{1F680}", "doc1"), "doc1");
        assert_eq!(slug("2D Scene", "doc1"), "doc1");
    }
}
