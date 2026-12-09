//! Notifications and the app badge.

use std::fmt;
use std::sync::atomic::{AtomicU64, Ordering};
use std::time::{SystemTime, UNIX_EPOCH};

use super::actions::{NotificationAction, validate_actions};
use super::{SystemError, TextRules, check_line, check_text};

/// The longest title or subtitle, in bytes.
pub const NOTIFICATION_TITLE_MAX_BYTES: usize = 256;
/// The longest body, in bytes.
pub const NOTIFICATION_BODY_MAX_BYTES: usize = 4096;
/// The longest notification id or thread, in bytes.
pub const NOTIFICATION_ID_MAX_BYTES: usize = 64;
/// The highest badge count shown; higher counts show this.
pub const BADGE_MAX: u32 = 99_999;

/// Whether the app may post notifications.
#[derive(Copy, Clone, PartialEq, Eq, Hash, Debug)]
#[non_exhaustive]
pub enum NotificationPermission {
    Granted,
    Denied,
    /// The user has not been asked yet.
    NotDetermined,
    /// Apple only: notifications are delivered quietly to Notification Center until the user
    /// decides.
    Provisional,
}

impl NotificationPermission {
    /// Whether [`notify`](crate::system::notify) may post: [`Granted`](Self::Granted) or
    /// [`Provisional`](Self::Provisional).
    pub fn allows_posting(self) -> bool {
        matches!(self, Self::Granted | Self::Provisional)
    }
}

/// A notification's id: 1 to 64 ASCII letters, digits, `.`, `_` and `-`. Posting again with the
/// same id replaces the earlier notification.
#[derive(Clone, PartialEq, Eq, Hash, Debug)]
pub struct NotificationId(String);

impl NotificationId {
    /// `id` when it follows the rules above.
    pub fn new(id: impl Into<String>) -> Result<Self, SystemError> {
        let id = id.into();
        validate_token(&id, ID)?;
        Ok(Self(id))
    }

    pub fn as_str(&self) -> &str {
        &self.0
    }
}

impl From<NotificationId> for String {
    fn from(id: NotificationId) -> Self {
        id.0
    }
}

impl From<&NotificationId> for String {
    fn from(id: &NotificationId) -> Self {
        id.0.clone()
    }
}

impl fmt::Display for NotificationId {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str(&self.0)
    }
}

pub(super) struct TokenRules {
    pub(super) empty: &'static str,
    pub(super) too_long: &'static str,
    pub(super) charset: &'static str,
}

const ID: TokenRules = TokenRules {
    empty: "the notification id is empty",
    too_long: "the notification id is longer than 64 bytes",
    charset: "the notification id may hold only ASCII letters, digits, '.', '_' and '-'",
};

const THREAD: TokenRules = TokenRules {
    empty: "the notification thread is empty",
    too_long: "the notification thread is longer than 64 bytes",
    charset: "the notification thread may hold only ASCII letters, digits, '.', '_' and '-'",
};

/// `token` against the id rules, with `rules`' messages.
pub(super) fn validate_token_with(token: &str, rules: TokenRules) -> Result<(), SystemError> {
    validate_token(token, rules)
}

fn validate_token(token: &str, rules: TokenRules) -> Result<(), SystemError> {
    if token.is_empty() {
        return Err(SystemError::InvalidInput(rules.empty));
    }
    if token.len() > NOTIFICATION_ID_MAX_BYTES {
        return Err(SystemError::InvalidInput(rules.too_long));
    }
    if !token
        .bytes()
        .all(|b| b.is_ascii_alphanumeric() || matches!(b, b'.' | b'_' | b'-'))
    {
        return Err(SystemError::InvalidInput(rules.charset));
    }
    Ok(())
}

/// A fresh id, unique within this process and, by the process id and the time, across
/// launches: `ng-<pid>-<nanoseconds>-<counter>` in hex.
pub fn generate_notification_id() -> NotificationId {
    static NEXT: AtomicU64 = AtomicU64::new(0);
    let count = NEXT.fetch_add(1, Ordering::Relaxed);
    let nanos = SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .map_or(0, |since| since.as_nanos() as u64);
    NotificationId(format!("ng-{:x}-{nanos:x}-{count:x}", std::process::id()))
}

/// A notification to post with [`notify`](crate::system::notify):
///
/// ```
/// # use pelage::system::Notification;
/// let done = Notification::new("Export finished")
///     .body("notes.pdf is in Downloads")
///     .thread("exports");
/// ```
///
/// Checked when posted: a title that is not blank, title and subtitle at most 256 bytes and the
/// body at most 4096, no control characters except line breaks and tabs in the body, and an id
/// and thread as [`NotificationId`]'s. Bidirectional formatting characters are kept, since
/// right-to-left text needs them; the system shows the app's name beside the text.
#[derive(Clone, Debug, PartialEq, Eq)]
#[must_use]
pub struct Notification {
    id: Option<String>,
    title: String,
    body: String,
    subtitle: Option<String>,
    thread: Option<String>,
    sound: bool,
    actions: Vec<NotificationAction>,
}

impl Notification {
    pub fn new(title: impl Into<String>) -> Self {
        Self {
            id: None,
            title: title.into(),
            body: String::new(),
            subtitle: None,
            thread: None,
            sound: true,
            actions: Vec::new(),
        }
    }

    /// Adds a button or a reply field, shown in the order added. At most three, with unique
    /// ids and one reply field; [`NotificationAction`] has the rules.
    pub fn action(mut self, action: NotificationAction) -> Self {
        self.actions.push(action);
        self
    }

    pub fn body(mut self, body: impl Into<String>) -> Self {
        self.body = body.into();
        self
    }

    /// A second line under the title. Apple and Windows; elsewhere it leads the body.
    pub fn subtitle(mut self, subtitle: impl Into<String>) -> Self {
        self.subtitle = Some(subtitle.into());
        self
    }

    /// Groups notifications that belong together, such as one conversation's messages.
    pub fn thread(mut self, thread: impl Into<String>) -> Self {
        self.thread = Some(thread.into());
        self
    }

    /// Posts without the notification sound.
    pub fn silent(mut self) -> Self {
        self.sound = false;
        self
    }

    /// The id to post under, replacing any notification with the same id; a fresh one when
    /// not set. Pass the [`NotificationId`] that [`notify`](crate::system::notify) answered to
    /// replace that notification.
    pub fn id(mut self, id: impl Into<String>) -> Self {
        self.id = Some(id.into());
        self
    }

    /// Checks the notification and fixes its id; what a platform posts.
    pub(crate) fn prepare(self) -> Result<PreparedNotification, SystemError> {
        check_line(&self.title, NOTIFICATION_TITLE_MAX_BYTES, true, TITLE)?;
        check_text(&self.body, NOTIFICATION_BODY_MAX_BYTES, false, BODY)?;
        if let Some(subtitle) = &self.subtitle {
            check_line(subtitle, NOTIFICATION_TITLE_MAX_BYTES, false, SUBTITLE)?;
        }
        if let Some(thread) = &self.thread {
            validate_token(thread, THREAD)?;
        }
        validate_actions(&self.actions)?;
        let id = match self.id {
            Some(id) => NotificationId::new(id)?,
            None => generate_notification_id(),
        };
        Ok(PreparedNotification {
            id,
            title: self.title,
            body: self.body,
            subtitle: self.subtitle.filter(|subtitle| !subtitle.is_empty()),
            thread: self.thread,
            sound: self.sound,
            actions: self.actions,
        })
    }
}

const TITLE: TextRules = TextRules {
    blank: "the notification title is empty",
    too_long: "the notification title is longer than 256 bytes",
    control: "the notification title holds a control character",
};

const SUBTITLE: TextRules = TextRules {
    blank: "the notification subtitle is empty",
    too_long: "the notification subtitle is longer than 256 bytes",
    control: "the notification subtitle holds a control character",
};

const BODY: TextRules = TextRules {
    blank: "the notification body is empty",
    too_long: "the notification body is longer than 4096 bytes",
    control: "the notification body holds a control character other than a line break or tab",
};

/// A [`Notification`] that passed every check, with its id fixed. Only
/// [`Notification::prepare`] makes one.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct PreparedNotification {
    id: NotificationId,
    title: String,
    body: String,
    subtitle: Option<String>,
    thread: Option<String>,
    sound: bool,
    actions: Vec<NotificationAction>,
}

impl PreparedNotification {
    pub fn id(&self) -> &NotificationId {
        &self.id
    }

    pub fn title(&self) -> &str {
        &self.title
    }

    /// Possibly empty.
    pub fn body(&self) -> &str {
        &self.body
    }

    /// Never `Some("")`.
    pub fn subtitle(&self) -> Option<&str> {
        self.subtitle.as_deref()
    }

    #[cfg_attr(any(target_os = "linux", target_os = "windows"), allow(dead_code))]
    pub fn thread(&self) -> Option<&str> {
        self.thread.as_deref()
    }

    pub fn sound(&self) -> bool {
        self.sound
    }

    /// Checked: at most three, unique ids, one reply at most.
    pub fn actions(&self) -> &[NotificationAction] {
        &self.actions
    }
}

/// The badge a count shows: `None` and `Some(0)` clear it, counts above [`BADGE_MAX`] show
/// [`BADGE_MAX`].
pub fn clamp_badge(count: Option<u32>) -> Option<u32> {
    count
        .filter(|&count| count > 0)
        .map(|count| count.min(BADGE_MAX))
}

#[cfg(test)]
mod tests {
    use std::collections::HashSet;

    use super::*;

    fn invalid(rule: &'static str) -> Result<PreparedNotification, SystemError> {
        Err(SystemError::InvalidInput(rule))
    }

    #[test]
    fn a_minimal_notification_gets_defaults_and_an_id() {
        let prepared = Notification::new("Done").prepare().unwrap();
        assert_eq!(prepared.title(), "Done");
        assert_eq!(prepared.body(), "");
        assert_eq!(prepared.subtitle(), None);
        assert_eq!(prepared.thread(), None);
        assert!(prepared.sound());
        assert!(prepared.id().as_str().starts_with("ng-"));
    }

    #[test]
    fn the_builder_sets_every_field() {
        let prepared = Notification::new("Title")
            .body("Line one\nLine two\twith tab")
            .subtitle("Sub")
            .thread("chat.42")
            .id("msg-1")
            .silent()
            .prepare()
            .unwrap();
        assert_eq!(prepared.id().as_str(), "msg-1");
        assert_eq!(prepared.body(), "Line one\nLine two\twith tab");
        assert_eq!(prepared.subtitle(), Some("Sub"));
        assert_eq!(prepared.thread(), Some("chat.42"));
        assert!(!prepared.sound());
    }

    #[test]
    fn an_empty_subtitle_is_dropped() {
        let prepared = Notification::new("T").subtitle("").prepare().unwrap();
        assert_eq!(prepared.subtitle(), None);
    }

    #[test]
    fn a_blank_title_is_rejected() {
        for title in ["", "   ", "\u{a0}\u{3000}"] {
            assert_eq!(
                Notification::new(title).prepare(),
                invalid("the notification title is empty"),
                "{title:?}"
            );
        }
    }

    #[test]
    fn a_title_at_256_bytes_passes_and_257_does_not() {
        assert!(Notification::new("a".repeat(256)).prepare().is_ok());
        assert_eq!(
            Notification::new("a".repeat(257)).prepare(),
            invalid("the notification title is longer than 256 bytes")
        );
    }

    #[test]
    fn a_title_with_a_newline_or_nul_is_rejected() {
        for title in ["a\nb", "a\0b", "a\tb"] {
            assert_eq!(
                Notification::new(title).prepare(),
                invalid("the notification title holds a control character"),
                "{title:?}"
            );
        }
    }

    #[test]
    fn a_body_at_4096_bytes_passes_and_4097_does_not() {
        assert!(
            Notification::new("T")
                .body("é".repeat(2048))
                .prepare()
                .is_ok()
        );
        assert_eq!(
            Notification::new("T").body("a".repeat(4097)).prepare(),
            invalid("the notification body is longer than 4096 bytes")
        );
    }

    #[test]
    fn a_body_with_nul_or_escape_is_rejected() {
        for body in ["a\0b", "\u{1b}[2J", "bell\u{7}", "c1\u{9b}"] {
            assert_eq!(
                Notification::new("T").body(body).prepare(),
                invalid(
                    "the notification body holds a control character other than a line break or tab"
                ),
                "{body:?}"
            );
        }
    }

    #[test]
    fn a_subtitle_follows_the_title_rules() {
        assert_eq!(
            Notification::new("T").subtitle("a\nb").prepare(),
            invalid("the notification subtitle holds a control character")
        );
        assert_eq!(
            Notification::new("T").subtitle("a".repeat(257)).prepare(),
            invalid("the notification subtitle is longer than 256 bytes")
        );
    }

    #[test]
    fn unicode_and_bidi_text_is_kept() {
        let prepared = Notification::new("مرحبا \u{2067}abc\u{2069}")
            .body("日本語 🎉")
            .prepare()
            .unwrap();
        assert_eq!(prepared.title(), "مرحبا \u{2067}abc\u{2069}");
    }

    #[test]
    fn an_id_follows_the_token_rules() {
        assert_eq!(
            Notification::new("T").id("").prepare(),
            invalid("the notification id is empty")
        );
        assert_eq!(
            Notification::new("T").id("a".repeat(65)).prepare(),
            invalid("the notification id is longer than 64 bytes")
        );
        assert!(Notification::new("T").id("a".repeat(64)).prepare().is_ok());
        for id in ["a b", "a/b", "ü", "a\0"] {
            assert_eq!(
                Notification::new("T").id(id).prepare(),
                invalid(
                    "the notification id may hold only ASCII letters, digits, '.', '_' and '-'"
                ),
                "{id:?}"
            );
        }
    }

    #[test]
    fn a_thread_follows_the_token_rules() {
        assert_eq!(
            Notification::new("T").thread("").prepare(),
            invalid("the notification thread is empty")
        );
        assert_eq!(
            Notification::new("T").thread("a:b").prepare(),
            invalid(
                "the notification thread may hold only ASCII letters, digits, '.', '_' and '-'"
            )
        );
    }

    #[test]
    fn notification_id_new_accepts_exactly_the_allowed_bytes() {
        for b in 0u8..=127 {
            let allowed = b.is_ascii_alphanumeric() || matches!(b, b'.' | b'_' | b'-');
            assert_eq!(
                NotificationId::new(format!("x{}", b as char)).is_ok(),
                allowed,
                "byte {b}"
            );
        }
    }

    #[test]
    fn generated_ids_are_unique_and_valid() {
        let ids: Vec<_> = (0..1000).map(|_| generate_notification_id()).collect();
        let unique: HashSet<_> = ids.iter().collect();
        assert_eq!(unique.len(), ids.len());
        for id in &ids {
            assert_eq!(NotificationId::new(id.as_str()).as_ref(), Ok(id));
        }
    }

    #[test]
    fn generated_ids_are_unique_across_threads() {
        let threads: Vec<_> = (0..4)
            .map(|_| {
                std::thread::spawn(|| {
                    (0..250)
                        .map(|_| generate_notification_id())
                        .collect::<Vec<_>>()
                })
            })
            .collect();
        let all: Vec<_> = threads
            .into_iter()
            .flat_map(|thread| thread.join().unwrap())
            .collect();
        assert_eq!(all.iter().collect::<HashSet<_>>().len(), 1000);
    }

    #[test]
    fn badge_none_and_zero_clear() {
        assert_eq!(clamp_badge(None), None);
        assert_eq!(clamp_badge(Some(0)), None);
    }

    #[test]
    fn badge_counts_are_clamped() {
        assert_eq!(clamp_badge(Some(1)), Some(1));
        assert_eq!(clamp_badge(Some(99_999)), Some(99_999));
        assert_eq!(clamp_badge(Some(100_000)), Some(99_999));
        assert_eq!(clamp_badge(Some(u32::MAX)), Some(99_999));
    }

    #[test]
    fn a_posted_id_can_be_posted_again() {
        let posted = NotificationId::new("msg-1").unwrap();
        let by_ref = Notification::new("T").id(&posted).prepare().unwrap();
        let by_value = Notification::new("T").id(posted.clone()).prepare().unwrap();
        assert_eq!(by_ref.id(), &posted);
        assert_eq!(by_value.id(), &posted);
    }

    #[test]
    fn posting_is_allowed_when_granted_or_provisional() {
        assert!(NotificationPermission::Granted.allows_posting());
        assert!(NotificationPermission::Provisional.allows_posting());
        assert!(!NotificationPermission::Denied.allows_posting());
        assert!(!NotificationPermission::NotDetermined.allows_posting());
    }

    #[test]
    fn actions_are_kept_in_order_and_checked_when_posted() {
        use crate::core::system::NotificationAction;
        let prepared = Notification::new("T")
            .action(NotificationAction::button("open", "Open"))
            .action(NotificationAction::destructive("delete", "Delete"))
            .prepare()
            .unwrap();
        let ids: Vec<_> = prepared.actions().iter().map(|a| a.id()).collect();
        assert_eq!(ids, ["open", "delete"]);
        assert_eq!(
            Notification::new("T")
                .action(NotificationAction::button("x", ""))
                .prepare(),
            invalid("a notification action title is empty")
        );
    }

    #[test]
    fn notification_id_displays_as_its_text() {
        assert_eq!(NotificationId::new("a.b").unwrap().to_string(), "a.b");
    }
}
