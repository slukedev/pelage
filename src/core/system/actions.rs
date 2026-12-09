//! A notification's buttons and text reply, checked before any platform sees them.

use super::notification::{NOTIFICATION_ID_MAX_BYTES, TokenRules, validate_token_with};
use super::{SystemError, TextRules, check_line};

/// The most actions one notification may carry: Android shows three, and the other platforms
/// at least as many.
pub const NOTIFICATION_ACTIONS_MAX: usize = 3;
/// The longest action title or reply placeholder, in bytes.
pub const NOTIFICATION_ACTION_TITLE_MAX_BYTES: usize = 64;

/// A button on a notification, or a field to reply in. Tapping one brings the app forward and
/// delivers an [`Activation::Notification`](crate::system::Activation::Notification) with its
/// id.
///
/// ```
/// # use pelage::system::{Notification, NotificationAction};
/// let message = Notification::new("Ana")
///     .body("Lunch at noon?")
///     .action(NotificationAction::reply("reply", "Reply").placeholder("Message"))
///     .action(NotificationAction::button("accept", "Accept"))
///     .action(NotificationAction::destructive("decline", "Decline"));
/// ```
///
/// The id is 1 to 64 ASCII letters, digits, `.`, `_` and `-`, and not `default`, which stands
/// for the notification itself on Linux. The title and the placeholder are one line of at
/// most 64 bytes, and the title is not blank.
#[derive(Clone, Debug, PartialEq, Eq)]
#[must_use]
pub struct NotificationAction {
    id: String,
    title: String,
    kind: ActionKind,
}

/// What an action is.
#[derive(Clone, Debug, PartialEq, Eq)]
pub(crate) enum ActionKind {
    Button,
    /// Shown in red where the platform marks destructive actions (Apple, Windows).
    Destructive,
    /// A text field, where the platform has one; elsewhere a button.
    Reply {
        placeholder: Option<String>,
    },
}

impl NotificationAction {
    /// A plain button.
    pub fn button(id: impl Into<String>, title: impl Into<String>) -> Self {
        Self {
            id: id.into(),
            title: title.into(),
            kind: ActionKind::Button,
        }
    }

    /// A button for an action that deletes or declines: red on Apple platforms and Windows,
    /// plain elsewhere.
    pub fn destructive(id: impl Into<String>, title: impl Into<String>) -> Self {
        Self {
            id: id.into(),
            title: title.into(),
            kind: ActionKind::Destructive,
        }
    }

    /// A text field the user replies in without opening the app first, where the platform has
    /// one ([`Capability::NotificationReplies`](crate::system::Capability::NotificationReplies)).
    /// The response carries what they typed. Where there is none it is a button, and the
    /// response has no reply.
    pub fn reply(id: impl Into<String>, title: impl Into<String>) -> Self {
        Self {
            id: id.into(),
            title: title.into(),
            kind: ActionKind::Reply { placeholder: None },
        }
    }

    /// The hint shown in an empty reply field. Ignored on buttons.
    pub fn placeholder(mut self, placeholder: impl Into<String>) -> Self {
        if let ActionKind::Reply { placeholder: slot } = &mut self.kind {
            *slot = Some(placeholder.into());
        }
        self
    }

    pub fn id(&self) -> &str {
        &self.id
    }

    pub fn title(&self) -> &str {
        &self.title
    }

    /// Whether this is a reply field.
    #[cfg_attr(target_os = "linux", allow(dead_code))]
    pub(crate) fn is_reply(&self) -> bool {
        matches!(self.kind, ActionKind::Reply { .. })
    }

    #[cfg_attr(target_os = "linux", allow(dead_code))]
    pub(crate) fn is_destructive(&self) -> bool {
        matches!(self.kind, ActionKind::Destructive)
    }

    /// The placeholder, never `Some("")`.
    #[cfg_attr(target_os = "linux", allow(dead_code))]
    pub(crate) fn reply_placeholder(&self) -> Option<&str> {
        match &self.kind {
            ActionKind::Reply { placeholder } => placeholder.as_deref().filter(|p| !p.is_empty()),
            _ => None,
        }
    }

    pub(crate) fn validate(&self) -> Result<(), SystemError> {
        validate_action_id(&self.id)?;
        check_line(
            &self.title,
            NOTIFICATION_ACTION_TITLE_MAX_BYTES,
            true,
            TITLE,
        )?;
        if let ActionKind::Reply {
            placeholder: Some(placeholder),
        } = &self.kind
        {
            check_line(
                placeholder,
                NOTIFICATION_ACTION_TITLE_MAX_BYTES,
                false,
                PLACEHOLDER,
            )?;
        }
        Ok(())
    }
}

/// The action id a platform reports for a click on the notification itself on Linux.
pub(crate) const DEFAULT_ACTION: &str = "default";

const ACTION_ID: TokenRules = TokenRules {
    empty: "a notification action id is empty",
    too_long: "a notification action id is longer than 64 bytes",
    charset: "a notification action id may hold only ASCII letters, digits, '.', '_' and '-'",
};

/// An action id's rules, shared by what the app posts and what a platform reports back.
pub(crate) fn validate_action_id(id: &str) -> Result<(), SystemError> {
    validate_token_with(id, ACTION_ID)?;
    if id == DEFAULT_ACTION {
        return Err(SystemError::InvalidInput(
            "a notification action id may not be \"default\"",
        ));
    }
    debug_assert!(id.len() <= NOTIFICATION_ID_MAX_BYTES);
    Ok(())
}

/// Checks a notification's actions: at most [`NOTIFICATION_ACTIONS_MAX`], each valid, ids
/// unique, and at most one reply field.
pub(crate) fn validate_actions(actions: &[NotificationAction]) -> Result<(), SystemError> {
    if actions.len() > NOTIFICATION_ACTIONS_MAX {
        return Err(SystemError::InvalidInput(
            "a notification has at most 3 actions",
        ));
    }
    for (index, action) in actions.iter().enumerate() {
        action.validate()?;
        if actions[..index]
            .iter()
            .any(|earlier| earlier.id == action.id)
        {
            return Err(SystemError::InvalidInput(
                "two notification actions have the same id",
            ));
        }
    }
    if actions.iter().filter(|action| action.is_reply()).count() > 1 {
        return Err(SystemError::InvalidInput(
            "a notification has at most one reply action",
        ));
    }
    Ok(())
}

/// A name for a set of actions, the same for the same set: Apple registers actions under a
/// category, so notifications with the same buttons share one. `ng.` and 16 hex digits of a
/// stable FNV-1a hash of every field.
#[cfg_attr(
    not(any(target_os = "macos", target_os = "ios", test)),
    allow(dead_code)
)]
pub(crate) fn category_id(actions: &[NotificationAction]) -> String {
    const OFFSET: u64 = 0xcbf2_9ce4_8422_2325;
    const PRIME: u64 = 0x0100_0000_01b3;
    let mut hash = OFFSET;
    let mut feed = |bytes: &[u8]| {
        for &byte in bytes {
            hash ^= u64::from(byte);
            hash = hash.wrapping_mul(PRIME);
        }
        // A separator no field can hold keeps ("ab", "c") apart from ("a", "bc").
        hash ^= 0xff;
        hash = hash.wrapping_mul(PRIME);
    };
    for action in actions {
        feed(action.id.as_bytes());
        feed(action.title.as_bytes());
        match &action.kind {
            ActionKind::Button => feed(b"b"),
            ActionKind::Destructive => feed(b"d"),
            ActionKind::Reply { placeholder } => {
                feed(b"r");
                feed(placeholder.as_deref().unwrap_or_default().as_bytes());
            }
        }
    }
    format!("ng.{hash:016x}")
}

const TITLE: TextRules = TextRules {
    blank: "a notification action title is empty",
    too_long: "a notification action title is longer than 64 bytes",
    control: "a notification action title holds a control character",
};

const PLACEHOLDER: TextRules = TextRules {
    blank: "a reply placeholder is empty",
    too_long: "a reply placeholder is longer than 64 bytes",
    control: "a reply placeholder holds a control character",
};

#[cfg(test)]
mod tests {
    use super::*;

    fn invalid(rule: &'static str) -> Result<(), SystemError> {
        Err(SystemError::InvalidInput(rule))
    }

    #[test]
    fn each_kind_keeps_its_fields() {
        let reply = NotificationAction::reply("r", "Reply").placeholder("Message");
        assert!(reply.is_reply());
        assert_eq!(reply.reply_placeholder(), Some("Message"));
        assert!(NotificationAction::destructive("d", "Delete").is_destructive());
        let button = NotificationAction::button("b", "Open").placeholder("ignored");
        assert_eq!(button.reply_placeholder(), None);
        assert_eq!(button.id(), "b");
        assert_eq!(button.title(), "Open");
    }

    #[test]
    fn an_empty_placeholder_reads_as_none() {
        let reply = NotificationAction::reply("r", "Reply").placeholder("");
        assert_eq!(reply.reply_placeholder(), None);
        assert_eq!(reply.validate(), Ok(()));
    }

    #[test]
    fn ids_follow_the_token_rules_and_default_is_reserved() {
        assert_eq!(
            NotificationAction::button("", "Open").validate(),
            invalid("a notification action id is empty")
        );
        assert_eq!(
            NotificationAction::button("a b", "Open").validate(),
            invalid(
                "a notification action id may hold only ASCII letters, digits, '.', '_' and '-'"
            )
        );
        assert_eq!(
            NotificationAction::button("a".repeat(65), "Open").validate(),
            invalid("a notification action id is longer than 64 bytes")
        );
        assert_eq!(
            NotificationAction::button("default", "Open").validate(),
            invalid("a notification action id may not be \"default\"")
        );
        assert_eq!(
            NotificationAction::button("Default", "Open").validate(),
            Ok(())
        );
    }

    #[test]
    fn titles_and_placeholders_are_one_short_line() {
        assert_eq!(
            NotificationAction::button("a", " ").validate(),
            invalid("a notification action title is empty")
        );
        assert_eq!(
            NotificationAction::button("a", "x".repeat(65)).validate(),
            invalid("a notification action title is longer than 64 bytes")
        );
        assert_eq!(
            NotificationAction::button("a", "a\nb").validate(),
            invalid("a notification action title holds a control character")
        );
        assert_eq!(
            NotificationAction::reply("a", "Reply")
                .placeholder("a\tb")
                .validate(),
            invalid("a reply placeholder holds a control character")
        );
    }

    #[test]
    fn a_notification_has_at_most_three_unique_actions_and_one_reply() {
        let three: Vec<_> = (0..3)
            .map(|n| NotificationAction::button(format!("a{n}"), "A"))
            .collect();
        assert_eq!(validate_actions(&three), Ok(()));
        let mut four = three.clone();
        four.push(NotificationAction::button("a3", "A"));
        assert_eq!(
            validate_actions(&four),
            invalid("a notification has at most 3 actions")
        );
        assert_eq!(
            validate_actions(&[
                NotificationAction::button("same", "A"),
                NotificationAction::destructive("same", "B"),
            ]),
            invalid("two notification actions have the same id")
        );
        assert_eq!(
            validate_actions(&[
                NotificationAction::reply("r1", "A"),
                NotificationAction::reply("r2", "B"),
            ]),
            invalid("a notification has at most one reply action")
        );
    }

    #[test]
    fn category_ids_are_stable_per_set_and_differ_between_sets() {
        let set = [
            NotificationAction::reply("reply", "Reply").placeholder("Message"),
            NotificationAction::destructive("decline", "Decline"),
        ];
        let id = category_id(&set);
        assert_eq!(id, category_id(&set.clone()));
        assert!(id.starts_with("ng.") && id.len() == 19, "{id}");
        assert_ne!(id, category_id(&set[..1]));
        assert_ne!(
            category_id(&[NotificationAction::button("ab", "c")]),
            category_id(&[NotificationAction::button("a", "bc")])
        );
        assert_ne!(
            category_id(&[NotificationAction::button("a", "b")]),
            category_id(&[NotificationAction::destructive("a", "b")])
        );
        assert_eq!(category_id(&[]), category_id(&[]));
    }
}
