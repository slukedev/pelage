//! Escaping for every text format the generator writes.
//!
//! Values reach these functions validated (no control characters in single-line fields), but each
//! escaper is still complete for its format, so an unexpected character can never break out of
//! the value it is in.

use std::fmt::Write as _;

/// Escapes text for XML element content and attribute values (both quote styles).
///
/// Tabs, carriage returns and newlines become character references so attribute value
/// normalization keeps them; other characters XML 1.0 forbids become U+FFFD.
pub fn xml(text: &str) -> String {
    let mut out = String::with_capacity(text.len());
    for c in text.chars() {
        match c {
            '&' => out.push_str("&amp;"),
            '<' => out.push_str("&lt;"),
            '>' => out.push_str("&gt;"),
            '"' => out.push_str("&quot;"),
            '\'' => out.push_str("&apos;"),
            '\t' => out.push_str("&#9;"),
            '\n' => out.push_str("&#10;"),
            '\r' => out.push_str("&#13;"),
            c if is_xml_char(c) => out.push(c),
            _ => out.push('\u{FFFD}'),
        }
    }
    out
}

/// Whether XML 1.0 allows `c` in a document.
fn is_xml_char(c: char) -> bool {
    matches!(c, '\t' | '\n' | '\r' | '\u{20}'..='\u{D7FF}' | '\u{E000}'..='\u{FFFD}' | '\u{10000}'..)
}

/// Escapes text for a JSON string literal, without the surrounding quotes.
pub fn json(text: &str) -> String {
    let mut out = String::with_capacity(text.len());
    for c in text.chars() {
        match c {
            '"' => out.push_str("\\\""),
            '\\' => out.push_str("\\\\"),
            '\n' => out.push_str("\\n"),
            '\r' => out.push_str("\\r"),
            '\t' => out.push_str("\\t"),
            c if (c as u32) < 0x20 || c == '\u{7F}' || c == '\u{2028}' || c == '\u{2029}' => {
                let _ = write!(out, "\\u{:04x}", c as u32);
            }
            c => out.push(c),
        }
    }
    out
}

/// Escapes a `string` or `localestring` value of a desktop entry (`Name`, `Comment`).
///
/// The Desktop Entry Specification defines `\s`, `\n`, `\t`, `\r` and `\\`. A leading space is
/// written as `\s`, since readers trim it otherwise.
pub fn desktop(text: &str) -> String {
    let mut out = String::with_capacity(text.len());
    for (index, c) in text.chars().enumerate() {
        match c {
            '\\' => out.push_str("\\\\"),
            '\n' => out.push_str("\\n"),
            '\t' => out.push_str("\\t"),
            '\r' => out.push_str("\\r"),
            ' ' if index == 0 => out.push_str("\\s"),
            c if c.is_control() => out.push('\u{FFFD}'),
            c => out.push(c),
        }
    }
    out
}

/// Escapes one item of a desktop entry list value (`Categories`, `MimeType`): as [`desktop`],
/// plus `;` as `\;`.
pub fn desktop_list_item(text: &str) -> String {
    desktop(text).replace(';', "\\;")
}

/// Quotes one argument of a desktop entry `Exec` key.
///
/// An argument with no reserved character is written as is. Otherwise it is double quoted, with
/// `"`, `` ` ``, `$` and `\` backslash escaped inside the quotes, as the specification's `Exec`
/// rules say. A literal `%` is doubled. The result is then escaped as a string value, which
/// doubles every backslash again, so `a\b` becomes `"a\\\\b"` in the file.
pub fn desktop_exec_arg(arg: &str) -> String {
    const RESERVED: &[char] = &[
        ' ', '\t', '\n', '"', '\'', '\\', '>', '<', '~', '|', '&', ';', '$', '*', '?', '#', '(',
        ')', '`', '=',
    ];
    let needs_quotes = arg.is_empty() || arg.contains(RESERVED);
    let mut quoted = String::with_capacity(arg.len() + 2);
    if needs_quotes {
        quoted.push('"');
    }
    for c in arg.chars() {
        match c {
            '"' | '`' | '$' | '\\' if needs_quotes => {
                quoted.push('\\');
                quoted.push(c);
            }
            '%' => quoted.push_str("%%"),
            c => quoted.push(c),
        }
    }
    if needs_quotes {
        quoted.push('"');
    }
    let mut out = String::with_capacity(quoted.len());
    for c in quoted.chars() {
        match c {
            '\\' => out.push_str("\\\\"),
            '\n' => out.push_str("\\n"),
            '\t' => out.push_str("\\t"),
            '\r' => out.push_str("\\r"),
            c if c.is_control() => out.push('\u{FFFD}'),
            c => out.push(c),
        }
    }
    out
}

/// Escapes text for a resource script (`.rc`) string literal, without the surrounding quotes.
///
/// `"` is doubled and `\` escaped, as rc.exe reads C-style escapes in string literals.
pub fn rc(text: &str) -> String {
    let mut out = String::with_capacity(text.len());
    for c in text.chars() {
        match c {
            '"' => out.push_str("\"\""),
            '\\' => out.push_str("\\\\"),
            '\n' => out.push_str("\\n"),
            '\t' => out.push_str("\\t"),
            '\r' => out.push_str("\\r"),
            c if c.is_control() => out.push('\u{FFFD}'),
            c => out.push(c),
        }
    }
    out
}

/// Escapes text for an Android string resource: XML escaping first, then the backslash escapes
/// aapt2 reads (`\\`, `\'`, `\"`, `\n`, `\t`), and a leading `@` or `?`, which would otherwise make
/// the value a reference.
pub fn android_string(text: &str) -> String {
    let mut out = String::with_capacity(text.len());
    for (index, c) in text.chars().enumerate() {
        match c {
            '\\' => out.push_str("\\\\"),
            '\'' => out.push_str("\\'"),
            '"' => out.push_str("\\&quot;"),
            '\n' => out.push_str("\\n"),
            '\t' => out.push_str("\\t"),
            '@' | '?' if index == 0 => {
                out.push('\\');
                out.push(c);
            }
            '&' => out.push_str("&amp;"),
            '<' => out.push_str("&lt;"),
            '>' => out.push_str("&gt;"),
            c if c.is_control() || !is_xml_char(c) => out.push('\u{FFFD}'),
            c => out.push(c),
        }
    }
    out
}

#[cfg(test)]
mod tests {
    use super::*;

    const HOSTILE: &[&str] = &[
        "Tom & Jerry's \"Best\" <App>",
        "\"; rm -rf / #",
        "line one\nline two\r\n\tindented",
        "\u{202E}gpj.exe",
        "Rocket \u{1F680} App",
        "]]> <!-- --> <?xml?>",
        "$(whoami) `id` %u %%",
        "back\\slash\\",
    ];

    #[test]
    fn xml_escapes_the_five_entities() {
        assert_eq!(
            xml("<a href=\"x\">'&'</a>"),
            "&lt;a href=&quot;x&quot;&gt;&apos;&amp;&apos;&lt;/a&gt;"
        );
    }

    #[test]
    fn xml_keeps_whitespace_as_character_references() {
        assert_eq!(xml("a\tb\nc\rd"), "a&#9;b&#10;c&#13;d");
    }

    #[test]
    fn xml_replaces_characters_xml_forbids() {
        assert_eq!(xml("a\u{0}b\u{1B}c\u{FFFF}"), "a\u{FFFD}b\u{FFFD}c\u{FFFD}");
    }

    #[test]
    fn xml_keeps_emoji_and_bidi_characters_as_text() {
        assert_eq!(xml("\u{1F680}\u{202E}"), "\u{1F680}\u{202E}");
    }

    #[test]
    fn xml_output_of_hostile_text_never_contains_markup_characters() {
        for text in HOSTILE {
            let escaped = xml(text);
            assert!(
                !escaped.contains(['<', '>', '"', '\'', '\n', '\r']),
                "{escaped}"
            );
            assert!(
                escaped
                    .match_indices('&')
                    .all(|(i, _)| escaped[i..].starts_with("&amp;")
                        || escaped[i..].starts_with("&lt;")
                        || escaped[i..].starts_with("&gt;")
                        || escaped[i..].starts_with("&quot;")
                        || escaped[i..].starts_with("&apos;")
                        || escaped[i..].starts_with("&#")),
                "{escaped}"
            );
        }
    }

    #[test]
    fn json_escapes_quotes_backslashes_and_controls() {
        assert_eq!(json("a\"b\\c\nd\u{1}e"), "a\\\"b\\\\c\\nd\\u0001e");
    }

    #[test]
    fn json_escapes_line_separators() {
        assert_eq!(json("\u{2028}\u{2029}"), "\\u2028\\u2029");
    }

    #[test]
    fn desktop_escapes_the_specified_sequences() {
        assert_eq!(desktop("a\\b\nc\td\re"), "a\\\\b\\nc\\td\\re");
    }

    #[test]
    fn desktop_escapes_a_leading_space_only() {
        assert_eq!(desktop(" a b"), "\\sa b");
    }

    #[test]
    fn desktop_output_of_hostile_text_is_one_line() {
        for text in HOSTILE {
            assert!(!desktop(text).contains(['\n', '\r']), "{text:?}");
        }
    }

    #[test]
    fn desktop_list_item_escapes_semicolons() {
        assert_eq!(desktop_list_item("a;b"), "a\\;b");
    }

    #[test]
    fn desktop_exec_arg_leaves_a_plain_word_alone() {
        assert_eq!(desktop_exec_arg("my-app_2"), "my-app_2");
    }

    #[test]
    fn desktop_exec_arg_quotes_spaces() {
        assert_eq!(desktop_exec_arg("my app"), "\"my app\"");
    }

    #[test]
    fn desktop_exec_arg_escapes_inside_quotes_then_as_a_string() {
        // Inside quotes: \" \` \$ \\ ; then the string escape doubles each backslash.
        assert_eq!(
            desktop_exec_arg("a\"b`c$d\\e"),
            "\"a\\\\\"b\\\\`c\\\\$d\\\\\\\\e\""
        );
    }

    #[test]
    fn desktop_exec_arg_doubles_percent() {
        assert_eq!(desktop_exec_arg("100%"), "100%%");
    }

    #[test]
    fn desktop_exec_arg_quotes_an_injection_attempt() {
        assert_eq!(desktop_exec_arg("\"; rm -rf /"), "\"\\\\\"; rm -rf /\"");
    }

    #[test]
    fn desktop_exec_arg_quotes_the_empty_string() {
        assert_eq!(desktop_exec_arg(""), "\"\"");
    }

    #[test]
    fn rc_doubles_quotes_and_escapes_backslashes() {
        assert_eq!(rc("say \"hi\" C:\\x"), "say \"\"hi\"\" C:\\\\x");
    }

    #[test]
    fn rc_output_of_hostile_text_has_no_lone_quote_or_newline() {
        for text in HOSTILE {
            let escaped = rc(text);
            assert!(!escaped.contains(['\n', '\r']), "{escaped}");
            assert_eq!(
                escaped.replace("\"\"", "").matches('"').count(),
                0,
                "{escaped}"
            );
        }
    }

    #[test]
    fn android_string_escapes_apostrophes_quotes_and_backslashes() {
        assert_eq!(
            android_string("It's \"x\" \\"),
            "It\\'s \\&quot;x\\&quot; \\\\"
        );
    }

    #[test]
    fn android_string_escapes_a_leading_reference_character() {
        assert_eq!(android_string("@string/x"), "\\@string/x");
        assert_eq!(android_string("?attr"), "\\?attr");
    }

    #[test]
    fn android_string_escapes_markup() {
        assert_eq!(android_string("<b>&"), "&lt;b&gt;&amp;");
    }
}
