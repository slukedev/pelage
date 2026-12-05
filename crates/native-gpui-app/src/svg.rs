//! The scalable icon check: a small XML scanner that accepts only a self-contained SVG. It
//! refuses DTDs and entity declarations, processing instructions other than the XML
//! declaration, scripts, `foreignObject`, event handler attributes, links that are not
//! `#fragment`s (`href`, `xlink:href`, `src`), `url()` that is not a `#fragment`, `@import` and
//! backslashes (CSS escapes could spell either). Character references are decoded before the
//! checks, so they cannot hide a reference. It is a filter for an icon the app's author ships,
//! not a sandbox for untrusted files.

/// Elements an icon must not hold, by local name in lower case.
const REFUSED_ELEMENTS: &[(&str, &str)] = &[
    ("script", "contains a script; icons must not"),
    (
        "foreignobject",
        "contains foreignObject; icon themes do not render it",
    ),
    ("iframe", "contains an iframe; icons must not"),
    ("embed", "contains an embed; icons must not"),
    ("object", "contains an object; icons must not"),
];

const EXTERNAL: &str =
    "references something outside the file; embed it and link only to #fragments";

/// `Ok` when `text` is an SVG document with nothing outside itself; otherwise why not.
pub(crate) fn check(text: &str) -> Result<(), &'static str> {
    let mut rest = text;
    let mut root_seen = false;
    loop {
        let Some(open) = rest.find('<') else {
            check_text(rest)?;
            break;
        };
        check_text(&rest[..open])?;
        rest = &rest[open..];
        if let Some(after) = rest.strip_prefix("<!--") {
            let end = after.find("-->").ok_or("has a comment that never ends")?;
            rest = &after[end + 3..];
        } else if let Some(after) = rest.strip_prefix("<![CDATA[") {
            let end = after
                .find("]]>")
                .ok_or("has a CDATA section that never ends")?;
            check_decoded(&after[..end])?;
            rest = &after[end + 3..];
        } else if rest.starts_with("<!") {
            return Err(
                "has a DOCTYPE or a declaration; remove it (entities can expand without bound)",
            );
        } else if let Some(after) = rest.strip_prefix("<?") {
            let end = after
                .find("?>")
                .ok_or("has a processing instruction that never ends")?;
            let target = after[..end]
                .split(|c: char| c.is_ascii_whitespace())
                .next()
                .unwrap_or_default();
            if root_seen || !target.eq_ignore_ascii_case("xml") {
                return Err("has a processing instruction; remove it");
            }
            rest = &after[end + 2..];
        } else if let Some(after) = rest.strip_prefix("</") {
            let end = after.find('>').ok_or("has a tag that never ends")?;
            rest = &after[end + 1..];
        } else {
            rest = element(&rest[1..], &mut root_seen)?;
        }
    }
    if root_seen {
        Ok(())
    } else {
        Err("has no <svg> element; is it an SVG file?")
    }
}

/// Checks the start tag that `text` begins with (after its `<`) and answers what follows it.
fn element<'a>(text: &'a str, root_seen: &mut bool) -> Result<&'a str, &'static str> {
    let name_end = text
        .find(|c: char| c.is_ascii_whitespace() || c == '/' || c == '>')
        .ok_or("has a tag that never ends")?;
    let name = local_name(&text[..name_end]);
    if !*root_seen {
        if name != "svg" {
            return Err("has no <svg> element; is it an SVG file?");
        }
        *root_seen = true;
    }
    if let Some((_, why)) = REFUSED_ELEMENTS
        .iter()
        .find(|(refused, _)| *refused == name)
    {
        return Err(why);
    }
    let mut rest = &text[name_end..];
    loop {
        rest = rest.trim_start_matches(|c: char| c.is_ascii_whitespace());
        if let Some(after) = rest.strip_prefix("/>") {
            return Ok(after);
        }
        if let Some(after) = rest.strip_prefix('>') {
            return Ok(after);
        }
        let attribute_end = rest
            .find(|c: char| c.is_ascii_whitespace() || matches!(c, '=' | '/' | '>'))
            .ok_or("has a tag that never ends")?;
        let attribute = &rest[..attribute_end];
        if attribute.is_empty() {
            return Err("is not well-formed XML");
        }
        let after_name =
            rest[attribute_end..].trim_start_matches(|c: char| c.is_ascii_whitespace());
        let after_equals = after_name
            .strip_prefix('=')
            .ok_or("has an attribute without a value")?
            .trim_start_matches(|c: char| c.is_ascii_whitespace());
        let quote = after_equals
            .chars()
            .next()
            .filter(|c| matches!(c, '"' | '\''))
            .ok_or("has an attribute value without quotes")?;
        let value_text = &after_equals[1..];
        let close = value_text
            .find(quote)
            .ok_or("has an attribute value that never ends")?;
        check_attribute(attribute, &value_text[..close])?;
        rest = &value_text[close + 1..];
    }
}

fn check_attribute(name: &str, value: &str) -> Result<(), &'static str> {
    let local = local_name(name);
    if local.starts_with("on") {
        return Err("has an event handler attribute; icons must not");
    }
    let value = decode(value)?;
    if matches!(local.as_str(), "href" | "src") && !value.trim_start().starts_with('#') {
        return Err(EXTERNAL);
    }
    check_decoded(&value)
}

/// The part of a qualified name after its prefix, in lower case.
fn local_name(name: &str) -> String {
    name.rsplit(':')
        .next()
        .unwrap_or_default()
        .to_ascii_lowercase()
}

fn check_text(text: &str) -> Result<(), &'static str> {
    check_decoded(&decode(text)?)
}

/// Text or a value after its character references are decoded: no `url()` but `url(#...)`,
/// no `@import`, no `javascript:` and no backslash.
fn check_decoded(text: &str) -> Result<(), &'static str> {
    if text.contains('\\') {
        return Err("has a backslash; CSS escapes could hide a reference");
    }
    let lower = text.to_ascii_lowercase();
    if lower.contains("@import") || lower.contains("javascript:") {
        return Err(EXTERNAL);
    }
    for (at, _) in lower.match_indices("url(") {
        let target = lower[at + 4..]
            .trim_start_matches(|c: char| c.is_ascii_whitespace() || matches!(c, '"' | '\''));
        if !target.starts_with('#') {
            return Err(EXTERNAL);
        }
    }
    Ok(())
}

/// `text` with XML's five named references and numeric character references replaced.
fn decode(text: &str) -> Result<String, &'static str> {
    let mut out = String::with_capacity(text.len());
    let mut rest = text;
    while let Some(amp) = rest.find('&') {
        out.push_str(&rest[..amp]);
        let after = &rest[amp + 1..];
        let end = after.find(';').ok_or("has an & that is not a reference")?;
        let reference = &after[..end];
        let decoded = match reference {
            "lt" => '<',
            "gt" => '>',
            "amp" => '&',
            "quot" => '"',
            "apos" => '\'',
            _ => {
                let number = if let Some(hex) = reference
                    .strip_prefix("#x")
                    .or_else(|| reference.strip_prefix("#X"))
                {
                    u32::from_str_radix(hex, 16).ok()
                } else if let Some(decimal) = reference.strip_prefix('#') {
                    decimal.parse().ok()
                } else {
                    return Err("uses an entity other than XML's own five");
                };
                number
                    .and_then(char::from_u32)
                    .ok_or("has a character reference that is not a character")?
            }
        };
        out.push(decoded);
        rest = &after[end + 1..];
    }
    out.push_str(rest);
    Ok(out)
}

#[cfg(test)]
mod tests {
    use super::*;

    const OK: &str = "<svg xmlns=\"http://www.w3.org/2000/svg\" xmlns:xlink=\"http://www.w3.org/1999/xlink\" viewBox=\"0 0 16 16\">";

    fn wrap(body: &str) -> String {
        format!("{OK}{body}</svg>")
    }

    #[test]
    fn a_self_contained_icon_passes() {
        let text = format!(
            "<?xml version=\"1.0\" encoding=\"UTF-8\"?>\n<!-- made by hand -->\n{}",
            wrap(concat!(
                "<defs><linearGradient id=\"g\"><stop offset=\"0\" stop-color=\"#fff\"/></linearGradient></defs>",
                "<style><![CDATA[ .a { fill: url(#g); } ]]></style>",
                "<use xlink:href=\"#shape\" style=\"fill: url( '#g' )\"/>",
                "<path id=\"shape\" d=\"M0 0h16v16z\" fill=\"url(#g)\"/>",
                "<text>A &amp; B &#x41;</text>",
            ))
        );
        assert_eq!(check(&text), Ok(()));
    }

    #[test]
    fn remote_and_local_links_are_refused_however_they_are_spelled() {
        for body in [
            "<image href=\"https://x/y.png\"/>",
            "<image href = \"http://x/y.png\"/>",
            "<image href='//host/y.png'/>",
            "<image xlink:href=\"file:///etc/passwd\"/>",
            "<image href=\"data:image/png;base64,AAAA\"/>",
            "<image href=\"y.png\"/>",
            "<image SRC=\"y.png\"/>",
            "<image href=\"&#104;ttp://x/\"/>",
            "<a href=\"javascript:alert(1)\"/>",
        ] {
            assert_eq!(check(&wrap(body)), Err(EXTERNAL), "{body}");
        }
    }

    #[test]
    fn css_references_are_refused() {
        for body in [
            "<rect style=\"fill: url(http://x/p.svg#a)\"/>",
            "<rect fill=\"url( 'https://x/a' )\"/>",
            "<rect style=\"background: URL(//x/a)\"/>",
            "<style>rect { fill: url(other.svg#a) }</style>",
            "<style><![CDATA[@import 'https://x/a.css';]]></style>",
            "<style>@import url(#a);</style>",
            "<rect style=\"fill: u&#114;l(http://x/)\"/>",
        ] {
            assert_eq!(check(&wrap(body)), Err(EXTERNAL), "{body}");
        }
        assert!(check(&wrap("<style>rect { fill: u\\72l(x) }</style>")).is_err());
    }

    #[test]
    fn active_content_is_refused() {
        assert!(check(&wrap("<script>alert(1)</script>")).is_err());
        assert!(check(&wrap("<svg:script/>")).is_err());
        assert!(check(&wrap("<foreignObject/>")).is_err());
        assert!(check(&wrap("<rect onclick=\"x()\"/>")).is_err());
        assert!(check(&wrap("<rect ONLOAD = 'x()'/>")).is_err());
    }

    #[test]
    fn declarations_and_instructions_are_refused() {
        let bomb = "<?xml version=\"1.0\"?><!DOCTYPE svg [<!ENTITY a \"aaaa\">]><svg>&a;</svg>";
        assert!(check(bomb).unwrap_err().contains("DOCTYPE"));
        assert!(
            check(&format!(
                "<?xml-stylesheet href=\"https://x/a.css\"?>{}",
                wrap("")
            ))
            .is_err()
        );
        assert!(check(&wrap("<?xml version=\"1.0\"?>")).is_err());
        assert!(check(&wrap("<text>&nbsp;</text>")).is_err());
    }

    #[test]
    fn the_root_must_be_svg_and_the_xml_well_formed_enough_to_read() {
        assert!(check("hello").unwrap_err().contains("<svg>"));
        assert!(check("<html><svg/></html>").unwrap_err().contains("<svg>"));
        assert_eq!(check("<svg/>"), Ok(()));
        assert!(check("<svg width=10/>").is_err());
        assert!(check("<svg width=\"10/>").is_err());
        assert!(check("<svg checked/>").is_err());
        assert!(check("<svg").is_err());
        assert!(check("<svg><!-- open").is_err());
    }
}
