//! `pelage::system` on Windows: the decisions that need no Windows call, kept apart so
//! their tests run on any host.

#![cfg_attr(not(target_os = "windows"), allow(dead_code))]

use std::ops::Range;
use std::path::PathBuf;

use crate::core::system::{
    AppInfo, Attention, LoginItemStatus, NotificationPermission, SECRET_MAX_BYTES, ShareItem,
    SystemError, normalize_os_app_id,
};

/// The group every notification is posted in. Windows replaces a notification only when both
/// its tag and its group match, so one group keeps "same id replaces" true whatever the thread.
pub(crate) const NOTIFICATION_GROUP: &str = "pelage";

/// The longest toast payload, in UTF-8 bytes: the Windows App SDK refuses payloads over 5 KB.
/// UTF-8 is never shorter than UTF-16, so a payload within it fits either way.
pub(crate) const TOAST_PAYLOAD_MAX: usize = 5120;

const ELLIPSIS: char = '\u{2026}';

/// Text made safe for an XML text node or attribute: the five special characters escaped and
/// anything XML 1.0 cannot hold replaced by U+FFFD.
pub(crate) fn xml_escape(text: &str) -> String {
    let mut out = String::with_capacity(text.len());
    for ch in text.chars() {
        push_escaped(&mut out, ch);
    }
    out
}

fn push_escaped(out: &mut String, ch: char) {
    match ch {
        '&' => out.push_str("&amp;"),
        '<' => out.push_str("&lt;"),
        '>' => out.push_str("&gt;"),
        '"' => out.push_str("&quot;"),
        '\'' => out.push_str("&apos;"),
        '\t' | '\n' | '\r' => out.push(ch),
        '\u{0}'..='\u{1F}' | '\u{FFFE}' | '\u{FFFF}' => out.push(char::REPLACEMENT_CHARACTER),
        _ => out.push(ch),
    }
}

fn escaped_len(ch: char) -> usize {
    let mut buffer = String::new();
    push_escaped(&mut buffer, ch);
    buffer.len()
}

/// The toast XML for a notification: title, then subtitle and body as the next lines of
/// `ToastGeneric`, silent when `sound` is off. A body that would push the payload past
/// [`TOAST_PAYLOAD_MAX`] is cut at a character and ends with an ellipsis.
#[cfg(test)]
pub(crate) fn toast_xml(title: &str, subtitle: Option<&str>, body: &str, sound: bool) -> String {
    toast_payload(title, subtitle, body, sound, &ToastExtras::default())
}

/// What a toast carries besides its text: the `launch` attribute (already escaped), whether
/// buttons take their style hints, and the `<actions>` element.
#[derive(Default)]
pub(crate) struct ToastExtras {
    pub(crate) launch: String,
    pub(crate) button_styles: bool,
    pub(crate) actions: String,
}

/// The toast XML with `extras`: the body is cut so the whole payload, actions included, fits.
pub(crate) fn toast_payload(
    title: &str,
    subtitle: Option<&str>,
    body: &str,
    sound: bool,
    extras: &ToastExtras,
) -> String {
    let head = {
        let mut head = String::from("<toast");
        if !extras.launch.is_empty() {
            head.push_str(" launch=\"");
            head.push_str(&extras.launch);
            head.push('"');
        }
        if extras.button_styles {
            head.push_str(r#" useButtonStyle="true""#);
        }
        head.push_str(r#"><visual><binding template="ToastGeneric"><text>"#);
        head.push_str(&xml_escape(title));
        head.push_str("</text>");
        if let Some(subtitle) = subtitle {
            head.push_str("<text>");
            head.push_str(&xml_escape(subtitle));
            head.push_str("</text>");
        }
        head
    };
    let tail = format!(
        "</binding></visual>{}{}</toast>",
        if sound {
            ""
        } else {
            r#"<audio silent="true"/>"#
        },
        extras.actions,
    );
    let mut xml = head;
    if !body.is_empty() {
        let budget =
            TOAST_PAYLOAD_MAX.saturating_sub(xml.len() + tail.len() + "<text></text>".len());
        xml.push_str("<text>");
        xml.push_str(&fit_escaped(body, budget));
        xml.push_str("</text>");
    }
    xml.push_str(&tail);
    xml
}

/// `text` escaped, cut so the result is at most `budget` bytes, with an ellipsis when cut.
fn fit_escaped(text: &str, budget: usize) -> String {
    let full = xml_escape(text);
    if full.len() <= budget {
        return full;
    }
    let room = budget.saturating_sub(ELLIPSIS.len_utf8());
    let mut out = String::new();
    for ch in text.chars() {
        if out.len() + escaped_len(ch) > room {
            break;
        }
        push_escaped(&mut out, ch);
    }
    out.push(ELLIPSIS);
    out
}

/// `AppNotificationSetting` values.
pub(crate) const SETTING_ENABLED: i32 = 0;
pub(crate) const SETTING_UNSUPPORTED: i32 = 5;

/// What an `AppNotificationSetting` means for the app. Windows never asks the user: it is on
/// unless the user, a policy or the manifest turned it off.
pub(crate) fn notification_permission(setting: i32) -> Result<NotificationPermission, SystemError> {
    match setting {
        SETTING_ENABLED => Ok(NotificationPermission::Granted),
        SETTING_UNSUPPORTED => Err(SystemError::Unavailable(
            "app notifications for this app; Windows reports them unsupported".to_owned(),
        )),
        _ => Ok(NotificationPermission::Denied),
    }
}

/// The text on the taskbar badge: the count up to 99, then `99+`.
pub(crate) fn badge_label(count: u32) -> String {
    if count > 99 {
        "99+".to_owned()
    } else {
        count.to_string()
    }
}

/// The badge text's height in pixels for an icon `size` pixels square, smaller for longer text.
pub(crate) fn badge_font_px(size: usize, label: &str) -> i32 {
    let percent = match label.chars().count() {
        0 | 1 => 80,
        2 => 66,
        _ => 50,
    };
    i32::try_from(size * percent / 100)
        .unwrap_or(i32::MAX)
        .max(6)
}

/// The badge disc's colour, Fluent's critical red, as `0xRRGGBB`.
pub(crate) const BADGE_RGB: u32 = 0xC4_2B_1C;

/// How much of the pixel at `(x, y)` the badge disc covers, `0..=255`, sampled 4 by 4.
fn disc_coverage(size: usize, x: usize, y: usize) -> u32 {
    let radius = size as f32 / 2.0;
    let mut inside = 0;
    for sy in 0..4 {
        for sx in 0..4 {
            let px = x as f32 + (sx as f32 + 0.5) / 4.0 - radius;
            let py = y as f32 + (sy as f32 + 0.5) / 4.0 - radius;
            if px * px + py * py <= radius * radius {
                inside += 1;
            }
        }
    }
    inside * 255 / 16
}

/// The badge's pixels, `size` by `size`, top row first, as straight-alpha BGRA words
/// (`0xAARRGGBB`): a red disc with the text in white. `text` is the text's coverage per pixel,
/// `0..=255`, the same size.
pub(crate) fn badge_pixels(size: usize, text: &[u8]) -> Vec<u32> {
    let (red, green, blue) = (
        (BADGE_RGB >> 16) & 0xFF,
        (BADGE_RGB >> 8) & 0xFF,
        BADGE_RGB & 0xFF,
    );
    (0..size * size)
        .map(|index| {
            let (x, y) = (index % size, index / size);
            let alpha = disc_coverage(size, x, y);
            if alpha == 0 {
                return 0;
            }
            let ink = u32::from(text.get(index).copied().unwrap_or(0));
            let mix = |channel: u32| (channel * (255 - ink) + 255 * ink) / 255;
            (alpha << 24) | (mix(red) << 16) | (mix(green) << 8) | mix(blue)
        })
        .collect()
}

/// `FLASHWINFO` flags.
pub(crate) const FLASHW_TRAY: u32 = 0x2;
pub(crate) const FLASHW_ALL: u32 = 0x3;
pub(crate) const FLASHW_TIMERNOFG: u32 = 0xC;

/// `FlashWindowEx`'s flags and count: one flash of the taskbar button, or the caption and button
/// until the window comes to the foreground.
pub(crate) fn flash_plan(attention: Attention) -> (u32, u32) {
    match attention {
        Attention::Informational => (FLASHW_TRAY, 1),
        Attention::Critical => (FLASHW_ALL | FLASHW_TIMERNOFG, 0),
    }
}

/// What a share hands to `DataPackage`, which holds one text, one web link and a list of files.
#[derive(Debug, Default, PartialEq, Eq)]
pub(crate) struct ShareContent {
    /// Every text item and every link but the web link, one per line.
    pub text: Option<String>,
    /// The first `http` or `https` link.
    pub web_link: Option<String>,
    pub files: Vec<PathBuf>,
}

/// Sorts resolved share items into what `DataPackage` can hold.
pub(crate) fn share_content(items: Vec<ShareItem>) -> ShareContent {
    let mut content = ShareContent::default();
    let mut lines = Vec::new();
    for item in items {
        match item {
            ShareItem::Text(text) => lines.push(text),
            ShareItem::Url(url) => {
                let web = url.split_once(':').is_some_and(|(scheme, _)| {
                    matches!(scheme.to_ascii_lowercase().as_str(), "http" | "https")
                });
                if web && content.web_link.is_none() {
                    content.web_link = Some(url);
                } else {
                    lines.push(url);
                }
            }
            ShareItem::File(path) => content.files.push(path),
        }
    }
    if !lines.is_empty() {
        content.text = Some(lines.join("\n"));
    }
    content
}

/// A path without the `\\?\` prefix `canonicalize` adds, for shell calls that refuse it:
/// `\\?\C:\x` becomes `C:\x` and `\\?\UNC\server\share\x` becomes `\\server\share\x`. Other
/// verbatim forms, such as a volume GUID path, stay as they are.
pub(crate) fn strip_verbatim(path: &[u16]) -> Vec<u16> {
    let wide = |text: &str| text.encode_utf16().collect::<Vec<u16>>();
    let verbatim = wide(r"\\?\");
    let Some(rest) = path.strip_prefix(verbatim.as_slice()) else {
        return path.to_vec();
    };
    let unc = wide(r"UNC\");
    if rest.len() >= unc.len() && rest[..unc.len()].eq_ignore_ascii_case_wide(&unc) {
        let mut out = wide(r"\\");
        out.extend_from_slice(&rest[unc.len()..]);
        return out;
    }
    let drive = rest.len() >= 3
        && u8::try_from(rest[0]).is_ok_and(|letter| letter.is_ascii_alphabetic())
        && rest[1] == u16::from(b':')
        && rest[2] == u16::from(b'\\');
    if drive { rest.to_vec() } else { path.to_vec() }
}

trait WideEq {
    fn eq_ignore_ascii_case_wide(&self, other: &[u16]) -> bool;
}

impl WideEq for [u16] {
    fn eq_ignore_ascii_case_wide(&self, other: &[u16]) -> bool {
        let fold = |unit: u16| match u8::try_from(unit) {
            Ok(byte) => u16::from(byte.to_ascii_lowercase()),
            Err(_) => unit,
        };
        self.len() == other.len() && self.iter().zip(other).all(|(a, b)| fold(*a) == fold(*b))
    }
}

/// The `Run` value's data for the executable at `exe`: the path in quotes. A path with a quote
/// in it cannot be quoted safely and is refused.
pub(crate) fn run_command(exe: &str) -> Result<String, SystemError> {
    if exe.is_empty() || exe.contains('"') || exe.chars().any(char::is_control) {
        return Err(SystemError::Unavailable(
            "an executable path that can be quoted for the Run key".to_owned(),
        ));
    }
    Ok(format!("\"{exe}\""))
}

/// One registry value a URL scheme's registration writes: under
/// `HKEY_CURRENT_USER\<key>`, the value `name` (`None` for the key's default) holds `data`.
#[derive(Clone, Debug, PartialEq, Eq)]
pub(crate) struct RegistryValue {
    pub(crate) key: String,
    pub(crate) name: Option<&'static str>,
    pub(crate) data: String,
}

/// What registers `scheme` for the executable at `exe` without a package: the class key that
/// marks it a URL protocol, its icon, and the command that starts the executable with the
/// link as its one argument, which `single_instance` reads.
pub(crate) fn protocol_values(
    scheme: &str,
    app_name: &str,
    exe: &str,
) -> Result<Vec<RegistryValue>, SystemError> {
    let quoted = run_command(exe)?;
    let name: String = app_name.chars().filter(|c| !c.is_control()).collect();
    let key = format!(r"Software\Classes\{scheme}");
    let value = |key: String, name, data| RegistryValue { key, name, data };
    Ok(vec![
        value(key.clone(), None, format!("URL:{name}")),
        value(key.clone(), Some("URL Protocol"), String::new()),
        value(format!(r"{key}\DefaultIcon"), None, format!("{quoted},0")),
        value(
            format!(r"{key}\shell\open\command"),
            None,
            format!("{quoted} \"%1\""),
        ),
    ])
}

/// Whether a `StartupApproved\Run` value lets the entry run: Task Manager and Settings write it
/// with the low bit of the first byte set when the user turns the entry off. No value means
/// nobody turned it off.
pub(crate) fn startup_approved(value: Option<&[u8]>) -> bool {
    value
        .and_then(|bytes| bytes.first())
        .is_none_or(|first| first & 1 == 0)
}

/// The status of the app's `Run` entry. An entry that starts another path is not this app's.
/// One the user turned off in Task Manager stays registered but needs the user to turn it back
/// on: the app must not override that choice, so it is [`LoginItemStatus::RequiresApproval`].
pub(crate) fn run_key_status(
    value: Option<&str>,
    expected: &str,
    approved: Option<&[u8]>,
) -> LoginItemStatus {
    match value {
        Some(value) if value.trim().to_lowercase() == expected.to_lowercase() => {
            if startup_approved(approved) {
                LoginItemStatus::Enabled
            } else {
                LoginItemStatus::RequiresApproval
            }
        }
        _ => LoginItemStatus::Disabled,
    }
}

/// `StartupTaskState` values.
pub(crate) const TASK_DISABLED: i32 = 0;
pub(crate) const TASK_DISABLED_BY_USER: i32 = 1;
pub(crate) const TASK_ENABLED: i32 = 2;
pub(crate) const TASK_DISABLED_BY_POLICY: i32 = 3;
pub(crate) const TASK_ENABLED_BY_POLICY: i32 = 4;

/// What a packaged app's `StartupTaskState` means. Turned off by the user, it waits for the
/// user as in [`run_key_status`].
pub(crate) fn startup_task_status(state: i32) -> LoginItemStatus {
    match state {
        TASK_ENABLED | TASK_ENABLED_BY_POLICY => LoginItemStatus::Enabled,
        TASK_DISABLED_BY_USER => LoginItemStatus::RequiresApproval,
        TASK_DISABLED | TASK_DISABLED_BY_POLICY => LoginItemStatus::Disabled,
        // A state newer than this code: not known to run, so off.
        _ => LoginItemStatus::Disabled,
    }
}

/// Whether a policy holds the task in a state the app asked to leave.
pub(crate) fn startup_task_held_by_policy(state: i32, enabled: bool) -> bool {
    (enabled && state == TASK_DISABLED_BY_POLICY) || (!enabled && state == TASK_ENABLED_BY_POLICY)
}

/// The app identity of a packaged app: its package name as the id, display name and version.
/// `None` when the name is not a valid id.
pub(crate) fn package_app_info(
    name: &str,
    display_name: &str,
    version: [u16; 4],
) -> Option<AppInfo> {
    let id = normalize_os_app_id(name)?;
    let [major, minor, build, revision] = version;
    let display = display_name.trim();
    let mut info = AppInfo::new(
        id,
        if display.is_empty() { name } else { display },
        format!("{major}.{minor}.{build}"),
    );
    if revision != 0 {
        info = info.build(revision.to_string());
    }
    Some(info)
}

/// The largest blob one credential holds (`CRED_MAX_CREDENTIAL_BLOB_SIZE`).
pub(crate) const CREDENTIAL_BLOB_MAX: usize = 5 * 512;

/// The length of a secret's SHA-256 digest, kept in its header.
pub(crate) const DIGEST_LEN: usize = 32;

const HEADER_MAGIC: [u8; 4] = *b"ngs2";
const HEADER_LEN: usize = 4 + 8 + 4 + 4 + DIGEST_LEN;

/// The most secret bytes that fit in the header's own credential.
pub(crate) const INLINE_MAX: usize = CREDENTIAL_BLOB_MAX - HEADER_LEN;

/// Where a secret lives: in its header credential, or in chunks named by a random generation,
/// so a new secret is written in full before the header points at it and two writers never
/// share chunk names. The digest lets a reader refuse chunks that do not make up the secret
/// the header was written for.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) struct Header {
    pub generation: u64,
    /// `0` when the secret is inline, after the header.
    pub chunks: u32,
    pub len: u32,
    /// SHA-256 of the whole secret.
    pub digest: [u8; DIGEST_LEN],
}

impl Header {
    /// The header for a secret of `len` bytes with SHA-256 `digest`, written as `generation`.
    pub(crate) fn plan(generation: u64, len: usize, digest: [u8; DIGEST_LEN]) -> Self {
        let chunks = if len <= INLINE_MAX {
            0
        } else {
            len.div_ceil(CREDENTIAL_BLOB_MAX)
        };
        Self {
            generation,
            chunks: u32::try_from(chunks).unwrap_or(u32::MAX),
            len: u32::try_from(len).unwrap_or(u32::MAX),
            digest,
        }
    }

    /// The byte range of each chunk; empty when the secret is inline.
    pub(crate) fn chunk_ranges(&self) -> Vec<Range<usize>> {
        let len = self.len as usize;
        (0..self.chunks as usize)
            .map(|index| {
                let start = index * CREDENTIAL_BLOB_MAX;
                start..(start + CREDENTIAL_BLOB_MAX).min(len)
            })
            .collect()
    }

    /// The header's blob, with `inline` after it (empty for a chunked secret).
    pub(crate) fn encode(&self, inline: &[u8]) -> Vec<u8> {
        let mut blob = Vec::with_capacity(HEADER_LEN + inline.len());
        blob.extend_from_slice(&HEADER_MAGIC);
        blob.extend_from_slice(&self.generation.to_le_bytes());
        blob.extend_from_slice(&self.chunks.to_le_bytes());
        blob.extend_from_slice(&self.len.to_le_bytes());
        blob.extend_from_slice(&self.digest);
        blob.extend_from_slice(inline);
        blob
    }

    /// The header and the inline bytes in `blob`; `None` when it is not a header this module
    /// wrote or its numbers do not agree.
    pub(crate) fn decode(blob: &[u8]) -> Option<(Self, &[u8])> {
        let (head, inline) = blob.split_at_checked(HEADER_LEN)?;
        if head[..4] != HEADER_MAGIC {
            return None;
        }
        let bytes = |at: usize| head.get(at..at + 4)?.try_into().ok();
        let header = Self {
            generation: u64::from_le_bytes(head.get(4..12)?.try_into().ok()?),
            chunks: u32::from_le_bytes(bytes(12)?),
            len: u32::from_le_bytes(bytes(16)?),
            digest: head.get(20..HEADER_LEN)?.try_into().ok()?,
        };
        let len = header.len as usize;
        let consistent = len <= SECRET_MAX_BYTES
            && Self::plan(header.generation, len, header.digest) == header
            && (header.chunks != 0 || inline.len() == len)
            && (header.chunks == 0 || inline.is_empty());
        consistent.then_some((header, inline))
    }
}

/// One component of a credential's target name: ASCII lowercase letters, digits, `.`, `-`,
/// `_` and `@` as they are, every other UTF-8 byte as `%XX`. Credential Manager compares
/// names without case, so upper case letters are escaped too and no two inputs collide.
pub(crate) fn target_component(text: &str) -> String {
    let mut out = String::with_capacity(text.len());
    for byte in text.bytes() {
        match byte {
            b'a'..=b'z' | b'0'..=b'9' | b'.' | b'-' | b'_' | b'@' => out.push(char::from(byte)),
            _ => out.push_str(&format!("%{byte:02X}")),
        }
    }
    out
}

/// The target name of the header credential for `service` and `account`:
/// `<service>/<account>`, each part through [`target_component`], so neither holds a `/`.
pub(crate) fn credential_target(service: &str, account: &str) -> String {
    format!(
        "{}/{}",
        target_component(service),
        target_component(account)
    )
}

/// The target name of chunk `index` of generation `generation` under the header `target`.
/// Header names hold one `/`, chunk names three, so the two never collide.
pub(crate) fn chunk_target(target: &str, generation: u64, index: u32) -> String {
    format!("{target}/{generation}/{index}")
}

/// The `CredEnumerateW` filter for every chunk under the header `target`.
pub(crate) fn chunk_filter(target: &str) -> String {
    format!("{target}/*")
}

/// The generation and index of a chunk name under `target`; `None` for any other name.
pub(crate) fn parse_chunk(target: &str, name: &str) -> Option<(u64, u32)> {
    let rest = name.strip_prefix(target)?.strip_prefix('/')?;
    let (generation, index) = rest.split_once('/')?;
    Some((decimal(generation)?, decimal(index)?))
}

fn decimal<T: std::str::FromStr>(text: &str) -> Option<T> {
    (!text.is_empty() && text.bytes().all(|byte| byte.is_ascii_digit()))
        .then(|| text.parse().ok())
        .flatten()
}

/// Whether the chunk `name` under `target` is left over from another generation than `header`'s,
/// or lies beyond its last chunk. `header` is the one stored now, read again just before the
/// sweep, so a writer that lost a race deletes its own chunks and never the winner's.
pub(crate) fn stale_chunk(target: &str, name: &str, header: Option<&Header>) -> bool {
    match (parse_chunk(target, name), header) {
        (Some(_), None) => true,
        (Some((generation, index)), Some(header)) => {
            generation != header.generation || index >= header.chunks
        }
        (None, _) => false,
    }
}

/// Whether a secret of `len` bytes with SHA-256 `digest` is the one `header` was written for.
pub(crate) fn matches_header(header: &Header, len: usize, digest: &[u8; DIGEST_LEN]) -> bool {
    len == header.len as usize && *digest == header.digest
}

/// The name of the session-wide mutex that serializes writers of the credential `target`
/// across processes, from the target's SHA-256 (a target can be longer than an object name).
pub(crate) fn lock_name(target_digest: &[u8; DIGEST_LEN]) -> String {
    let mut name = String::from("Local\\pelage.secure-store.");
    for byte in target_digest {
        name.push_str(&format!("{byte:02x}"));
    }
    name
}

/// `"10.0.26100"` from `RtlGetVersion`'s numbers.
pub(crate) fn os_version(major: u32, minor: u32, build: u32) -> String {
    format!("{major}.{minor}.{build}")
}

#[cfg(test)]
mod tests {
    use super::*;

    fn wide(text: &str) -> Vec<u16> {
        text.encode_utf16().collect()
    }

    #[test]
    fn xml_escape_escapes_the_five_specials() {
        assert_eq!(
            xml_escape(r#"a & b < c > d "e" 'f'"#),
            "a &amp; b &lt; c &gt; d &quot;e&quot; &apos;f&apos;"
        );
    }

    #[test]
    fn xml_escape_replaces_what_xml_cannot_hold_and_keeps_line_breaks() {
        assert_eq!(
            xml_escape("a\u{1}b\u{FFFE}c\u{FFFF}"),
            "a\u{FFFD}b\u{FFFD}c\u{FFFD}"
        );
        assert_eq!(xml_escape("one\r\ntwo\tthree"), "one\r\ntwo\tthree");
        assert_eq!(xml_escape("\u{202E}bidi"), "\u{202E}bidi");
    }

    #[test]
    fn a_toast_has_title_subtitle_and_body_in_order() {
        assert_eq!(
            toast_xml("Title", Some("Sub"), "Body", true),
            r#"<toast><visual><binding template="ToastGeneric"><text>Title</text><text>Sub</text><text>Body</text></binding></visual></toast>"#
        );
    }

    #[test]
    fn a_silent_toast_without_body_or_subtitle() {
        assert_eq!(
            toast_xml("T", None, "", false),
            r#"<toast><visual><binding template="ToastGeneric"><text>T</text></binding></visual><audio silent="true"/></toast>"#
        );
    }

    #[test]
    fn toast_text_cannot_break_out_of_its_element() {
        let xml = toast_xml("</text><evil/>", None, "<audio src='x'/>", true);
        assert!(!xml.contains("<evil"));
        assert!(!xml.contains("<audio"));
        assert!(xml.contains("&lt;/text&gt;&lt;evil/&gt;"));
    }

    #[test]
    fn a_long_body_is_cut_to_fit_the_payload_limit() {
        let title = "\"".repeat(256);
        let subtitle = "&".repeat(256);
        let body = "<".repeat(4096);
        let xml = toast_xml(&title, Some(&subtitle), &body, false);
        assert!(xml.len() <= TOAST_PAYLOAD_MAX, "{}", xml.len());
        assert!(xml.contains("&lt;\u{2026}</text>"));
        assert!(xml.ends_with("</toast>"));
    }

    #[test]
    fn a_body_is_cut_on_a_character_boundary() {
        let body = "\u{1F600}".repeat(2000);
        let xml = toast_xml("T", None, &body, true);
        assert!(xml.len() <= TOAST_PAYLOAD_MAX);
        assert!(xml.contains("\u{1F600}\u{2026}</text>"));
    }

    #[test]
    fn a_body_within_the_limit_is_whole() {
        let body = "a".repeat(4096);
        assert!(toast_xml("T", None, &body, true).contains(&body));
    }

    #[test]
    fn notification_settings_map_to_permissions() {
        assert_eq!(
            notification_permission(0),
            Ok(NotificationPermission::Granted)
        );
        for denied in 1..=4 {
            assert_eq!(
                notification_permission(denied),
                Ok(NotificationPermission::Denied)
            );
        }
        assert!(matches!(
            notification_permission(5),
            Err(SystemError::Unavailable(_))
        ));
        assert_eq!(
            notification_permission(42),
            Ok(NotificationPermission::Denied)
        );
    }

    #[test]
    fn badge_labels_stop_at_ninety_nine() {
        assert_eq!(badge_label(1), "1");
        assert_eq!(badge_label(99), "99");
        assert_eq!(badge_label(100), "99+");
        assert_eq!(badge_label(99_999), "99+");
    }

    #[test]
    fn badge_text_shrinks_as_it_grows() {
        assert!(badge_font_px(16, "9") > badge_font_px(16, "99"));
        assert!(badge_font_px(16, "99") > badge_font_px(16, "99+"));
        assert!(badge_font_px(1, "99+") >= 6);
    }

    #[test]
    fn badge_pixels_are_a_disc_with_white_text() {
        let size = 16;
        let mut text = vec![0u8; size * size];
        text[8 * size + 8] = 255;
        let pixels = badge_pixels(size, &text);
        assert_eq!(pixels.len(), size * size);
        assert_eq!(pixels[0], 0, "a corner is outside the disc");
        assert_eq!(
            pixels[8 * size + 8],
            0xFFFF_FFFF,
            "full ink is opaque white"
        );
        assert_eq!(
            pixels[8 * size + 7],
            0xFF00_0000 | BADGE_RGB,
            "no ink is the disc colour"
        );
        let edge = pixels[2 * size + 2] >> 24;
        assert!(edge > 0 && edge < 255, "the edge is antialiased: {edge}");
    }

    #[test]
    fn badge_pixels_tolerate_short_text_coverage() {
        assert_eq!(badge_pixels(4, &[]).len(), 16);
    }

    #[test]
    fn attention_flashes_once_or_until_foreground() {
        assert_eq!(flash_plan(Attention::Informational), (FLASHW_TRAY, 1));
        assert_eq!(
            flash_plan(Attention::Critical),
            (FLASHW_ALL | FLASHW_TIMERNOFG, 0)
        );
    }

    #[test]
    fn share_content_joins_text_and_picks_the_first_web_link() {
        let content = share_content(vec![
            ShareItem::Text("hello".into()),
            ShareItem::Url("mailto:a@example.com".into()),
            ShareItem::Url("HTTPS://example.com/a".into()),
            ShareItem::Url("https://example.com/b".into()),
            ShareItem::File(PathBuf::from(r"C:\a.txt")),
        ]);
        assert_eq!(
            content,
            ShareContent {
                text: Some("hello\nmailto:a@example.com\nhttps://example.com/b".into()),
                web_link: Some("HTTPS://example.com/a".into()),
                files: vec![PathBuf::from(r"C:\a.txt")],
            }
        );
    }

    #[test]
    fn share_content_without_text_has_none() {
        let content = share_content(vec![ShareItem::Url("https://example.com".into())]);
        assert_eq!(content.text, None);
        assert_eq!(content.web_link.as_deref(), Some("https://example.com"));
    }

    #[test]
    fn verbatim_drive_paths_lose_their_prefix() {
        assert_eq!(
            strip_verbatim(&wide(r"\\?\C:\Users\a.txt")),
            wide(r"C:\Users\a.txt")
        );
    }

    #[test]
    fn verbatim_unc_paths_become_unc_paths() {
        assert_eq!(
            strip_verbatim(&wide(r"\\?\UNC\server\share\a.txt")),
            wide(r"\\server\share\a.txt")
        );
        assert_eq!(
            strip_verbatim(&wide(r"\\?\unc\server\share")),
            wide(r"\\server\share")
        );
    }

    #[test]
    fn other_paths_are_kept() {
        for path in [
            r"C:\plain.txt",
            r"\\server\share\x",
            r"\\?\Volume{0000}\x",
            r"\\?\C:",
            "",
        ] {
            assert_eq!(strip_verbatim(&wide(path)), wide(path), "{path}");
        }
    }

    #[test]
    fn run_command_quotes_the_path() {
        assert_eq!(
            run_command(r"C:\Program Files\App\app.exe"),
            Ok(r#""C:\Program Files\App\app.exe""#.to_owned())
        );
    }

    #[test]
    fn run_command_refuses_what_it_cannot_quote() {
        assert!(run_command(r#"C:\a"b.exe"#).is_err());
        assert!(run_command("").is_err());
        assert!(run_command("C:\\a\nb.exe").is_err());
    }

    #[test]
    fn startup_approved_reads_the_low_bit() {
        assert!(startup_approved(None));
        assert!(startup_approved(Some(&[])));
        assert!(startup_approved(Some(&[2, 0, 0, 0])));
        assert!(startup_approved(Some(&[6, 0, 0, 0])));
        assert!(!startup_approved(Some(&[3, 0, 0, 0, 1, 2, 3, 4])));
    }

    #[test]
    fn run_key_status_needs_this_exe_and_the_users_approval() {
        let expected = r#""C:\App\app.exe""#;
        assert_eq!(
            run_key_status(None, expected, None),
            LoginItemStatus::Disabled
        );
        assert_eq!(
            run_key_status(Some(r#""C:\Old\app.exe""#), expected, None),
            LoginItemStatus::Disabled
        );
        assert_eq!(
            run_key_status(Some(r#""c:\app\APP.exe""#), expected, None),
            LoginItemStatus::Enabled
        );
        assert_eq!(
            run_key_status(Some(expected), expected, Some(&[3, 0, 0, 0])),
            LoginItemStatus::RequiresApproval
        );
    }

    #[test]
    fn startup_task_states_map_to_statuses() {
        assert_eq!(startup_task_status(TASK_ENABLED), LoginItemStatus::Enabled);
        assert_eq!(
            startup_task_status(TASK_ENABLED_BY_POLICY),
            LoginItemStatus::Enabled
        );
        assert_eq!(
            startup_task_status(TASK_DISABLED),
            LoginItemStatus::Disabled
        );
        assert_eq!(
            startup_task_status(TASK_DISABLED_BY_POLICY),
            LoginItemStatus::Disabled
        );
        assert_eq!(
            startup_task_status(TASK_DISABLED_BY_USER),
            LoginItemStatus::RequiresApproval
        );
        assert_eq!(startup_task_status(99), LoginItemStatus::Disabled);
    }

    #[test]
    fn policy_holds_only_the_opposite_state() {
        assert!(startup_task_held_by_policy(TASK_DISABLED_BY_POLICY, true));
        assert!(startup_task_held_by_policy(TASK_ENABLED_BY_POLICY, false));
        assert!(!startup_task_held_by_policy(TASK_ENABLED_BY_POLICY, true));
        assert!(!startup_task_held_by_policy(TASK_DISABLED_BY_USER, true));
    }

    #[test]
    fn package_info_takes_name_display_name_and_version() {
        let info = package_app_info("Contoso.Notes", "Notes", [1, 2, 3, 0]).expect("valid");
        assert_eq!(info.id, "Contoso.Notes");
        assert_eq!(info.name, "Notes");
        assert_eq!(info.version, "1.2.3");
        assert_eq!(info.build, None);
        let info = package_app_info("Contoso.Notes", " ", [1, 2, 3, 4]).expect("valid");
        assert_eq!(info.name, "Contoso.Notes");
        assert_eq!(info.build.as_deref(), Some("4"));
        assert_eq!(package_app_info("bad name", "x", [1, 0, 0, 0]), None);
    }

    const D: [u8; DIGEST_LEN] = [0xAB; DIGEST_LEN];

    #[test]
    fn small_secrets_are_inline_and_large_ones_chunked() {
        assert_eq!(Header::plan(1, 0, D).chunks, 0);
        assert_eq!(Header::plan(1, INLINE_MAX, D).chunks, 0);
        assert_eq!(Header::plan(1, INLINE_MAX + 1, D).chunks, 1);
        assert_eq!(Header::plan(1, CREDENTIAL_BLOB_MAX + 1, D).chunks, 2);
        assert_eq!(
            Header::plan(1, SECRET_MAX_BYTES, D).chunks as usize,
            SECRET_MAX_BYTES.div_ceil(CREDENTIAL_BLOB_MAX)
        );
    }

    #[test]
    fn chunk_ranges_cover_the_secret_once() {
        let len = 3 * CREDENTIAL_BLOB_MAX + 7;
        let ranges = Header::plan(9, len, D).chunk_ranges();
        assert_eq!(ranges.len(), 4);
        assert_eq!(ranges[0], 0..CREDENTIAL_BLOB_MAX);
        assert_eq!(ranges[3], 3 * CREDENTIAL_BLOB_MAX..len);
        assert!(
            ranges
                .iter()
                .all(|range| range.len() <= CREDENTIAL_BLOB_MAX)
        );
        assert!(Header::plan(9, 10, D).chunk_ranges().is_empty());
    }

    #[test]
    fn every_blob_fits_a_credential() {
        let inline = Header::plan(1, INLINE_MAX, D).encode(&[7; INLINE_MAX]);
        assert_eq!(inline.len(), CREDENTIAL_BLOB_MAX);
    }

    #[test]
    fn headers_round_trip() {
        let header = Header::plan(7, 5, D);
        let blob = header.encode(b"hello");
        assert_eq!(Header::decode(&blob), Some((header, &b"hello"[..])));
        let chunked = Header::plan(8, 10_000, D);
        assert_eq!(
            Header::decode(&chunked.encode(&[])),
            Some((chunked, &[][..]))
        );
        let empty = Header::plan(1, 0, D);
        assert_eq!(Header::decode(&empty.encode(&[])), Some((empty, &[][..])));
        let wide = Header::plan(u64::MAX, 3, [7; DIGEST_LEN]);
        assert_eq!(
            Header::decode(&wide.encode(b"abc")),
            Some((wide, &b"abc"[..]))
        );
    }

    #[test]
    fn earlier_header_formats_are_refused() {
        let mut blob = Header::plan(1, 5, D).encode(b"hello");
        blob[..4].copy_from_slice(b"ngs1");
        assert_eq!(Header::decode(&blob), None);
    }

    #[test]
    fn a_secret_matches_its_header_only_with_the_same_length_and_digest() {
        let header = Header::plan(1, 10_000, D);
        assert!(matches_header(&header, 10_000, &D));
        assert!(!matches_header(&header, 9_999, &D), "a chunk is missing");
        let mut spliced = D;
        spliced[31] ^= 1;
        assert!(
            !matches_header(&header, 10_000, &spliced),
            "another writer's chunk"
        );
    }

    #[test]
    fn lock_names_are_session_local_and_short() {
        let name = lock_name(&[0x0F; DIGEST_LEN]);
        assert!(name.starts_with("Local\\pelage.secure-store."));
        assert!(name.ends_with(&"0f".repeat(DIGEST_LEN)));
        assert!(name.len() < 260);
        assert!(!name["Local\\".len()..].contains('\\'));
    }

    #[test]
    fn inconsistent_headers_are_refused() {
        assert_eq!(Header::decode(b"short"), None);
        assert_eq!(Header::decode(&[b'x'; HEADER_LEN]), None);
        let header = Header::plan(1, 5, D);
        assert_eq!(
            Header::decode(&header.encode(b"four")),
            None,
            "wrong length"
        );
        let mut chunked = Header::plan(1, 10_000, D);
        assert_eq!(
            Header::decode(&chunked.encode(b"x")),
            None,
            "chunked with inline bytes"
        );
        chunked.chunks = 1;
        assert_eq!(Header::decode(&chunked.encode(&[])), None, "too few chunks");
        let huge = Header {
            generation: 1,
            chunks: u32::MAX,
            len: u32::MAX,
            digest: D,
        };
        assert_eq!(
            Header::decode(&huge.encode(&[])),
            None,
            "over the size limit"
        );
    }

    #[test]
    fn target_components_escape_case_separators_and_wildcards() {
        assert_eq!(target_component("user@example.com"), "user@example.com");
        assert_eq!(target_component("A/b%c*d"), "%41%2Fb%25c%2Ad");
        assert_eq!(target_component("é"), "%C3%A9");
        assert_eq!(target_component("a b"), "a%20b");
    }

    #[test]
    fn credential_targets_do_not_collide() {
        let services = ["com.example.app", "com.Example.app", "com.example.app2"];
        let accounts = [
            "alice", "Alice", "ALICE", "a/b", "a%2Fb", "a%2fb", "a/1/0", "a*", "a", "é",
            "e\u{301}", "a b", "a%20b", "%41lice",
        ];
        let mut seen = std::collections::HashMap::new();
        for service in services {
            for account in accounts {
                let target = credential_target(service, account).to_lowercase();
                assert_eq!(target.matches('/').count(), 1, "{target}");
                if let Some(previous) = seen.insert(target.clone(), (service, account)) {
                    panic!("{previous:?} and {:?} share {target}", (service, account));
                }
            }
        }
    }

    #[test]
    fn chunk_names_never_name_a_header() {
        let target = credential_target("com.example.app", "a");
        let chunk = chunk_target(&target, 3, 0);
        assert_eq!(chunk, "com.example.app/a/3/0");
        assert_eq!(chunk.matches('/').count(), 3);
        assert_eq!(chunk_filter(&target), "com.example.app/a/*");
    }

    #[test]
    fn chunk_names_parse_back() {
        let target = "com.example.app/a";
        assert_eq!(parse_chunk(target, "com.example.app/a/3/12"), Some((3, 12)));
        assert_eq!(parse_chunk(target, "com.example.app/a"), None);
        assert_eq!(parse_chunk(target, "com.example.app/ab/3/1"), None);
        assert_eq!(parse_chunk(target, "com.example.app/a/3"), None);
        assert_eq!(parse_chunk(target, "com.example.app/a/3/x"), None);
        assert_eq!(parse_chunk(target, "com.example.app/a/-1/0"), None);
        assert_eq!(parse_chunk(target, "com.example.app/a/3/0/9"), None);
        let largest = format!("com.example.app/a/{}/0", u64::MAX);
        assert_eq!(parse_chunk(target, &largest), Some((u64::MAX, 0)));
        let past = format!("com.example.app/a/{}0/0", u64::MAX);
        assert_eq!(parse_chunk(target, &past), None);
    }

    #[test]
    fn stale_chunks_are_other_generations_or_past_the_end() {
        let target = "s.t/a";
        let header = Header::plan(5, 3 * CREDENTIAL_BLOB_MAX, D);
        assert!(!stale_chunk(target, "s.t/a/5/0", Some(&header)));
        assert!(!stale_chunk(target, "s.t/a/5/2", Some(&header)));
        assert!(stale_chunk(target, "s.t/a/5/3", Some(&header)));
        assert!(stale_chunk(target, "s.t/a/4/0", Some(&header)));
        assert!(stale_chunk(target, "s.t/a/5/0", None));
        assert!(!stale_chunk(target, "s.t/b/4/0", None));
    }

    #[test]
    fn a_writer_that_lost_a_race_sweeps_its_own_chunks_and_keeps_the_winners() {
        let target = "s.t/a";
        let ours = Header::plan(11, 2 * CREDENTIAL_BLOB_MAX, D);
        let stored = Header::plan(22, 3 * CREDENTIAL_BLOB_MAX, D);
        assert!(stale_chunk(
            target,
            &chunk_target(target, ours.generation, 0),
            Some(&stored)
        ));
        assert!(!stale_chunk(
            target,
            &chunk_target(target, stored.generation, 2),
            Some(&stored)
        ));
    }

    #[test]
    fn os_version_is_dotted() {
        assert_eq!(os_version(10, 0, 26100), "10.0.26100");
    }

    #[test]
    fn a_scheme_starts_the_quoted_executable_with_the_link() {
        let values = protocol_values("bureau", "Bureau", r"C:\Apps\Bureau\bureau.exe").unwrap();
        let find = |key: &str, name: Option<&str>| {
            values
                .iter()
                .find(|value| value.key == key && value.name == name)
                .map(|value| value.data.as_str())
        };
        assert_eq!(find(r"Software\Classes\bureau", None), Some("URL:Bureau"));
        assert_eq!(
            find(r"Software\Classes\bureau", Some("URL Protocol")),
            Some("")
        );
        assert_eq!(
            find(r"Software\Classes\bureau\DefaultIcon", None),
            Some(r#""C:\Apps\Bureau\bureau.exe",0"#)
        );
        assert_eq!(
            find(r"Software\Classes\bureau\shell\open\command", None),
            Some(r#""C:\Apps\Bureau\bureau.exe" "%1""#)
        );
        assert!(protocol_values("bureau", "Bureau", "C:\\a\"b.exe").is_err());
    }
}
