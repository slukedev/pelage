//! Activations on Windows: the decisions that need no Windows call, so their tests run on any
//! host. A toast's buttons and what a click reports back, and the name of the pipe a second
//! launch forwards its command line through.

#![cfg_attr(not(target_os = "windows"), allow(dead_code))]

use crate::core::system::{NotificationAction, NotificationId, NotificationResponse};
use crate::platform::windows::app_services_rules::{ToastExtras, xml_escape};

/// The id of a toast's reply field, read back from `UserInput`.
pub(crate) const REPLY_INPUT: &str = "ng-reply";

/// What a click reports in `Argument`: the notification, and the action when a button was
/// clicked. Ids hold only `[A-Za-z0-9._-]`, so neither `;` nor `=` needs escaping.
pub(crate) fn toast_argument(id: &NotificationId, action: Option<&str>) -> String {
    match action {
        Some(action) => format!("ng-id={id};ng-action={action}"),
        None => format!("ng-id={id}"),
    }
}

/// The toast's `launch`, buttons and reply field for `id` and its actions. A destructive
/// action takes the `Critical` style; a reply action is a text box with its button beside it.
pub(crate) fn toast_extras(id: &NotificationId, actions: &[NotificationAction]) -> ToastExtras {
    let mut extras = ToastExtras {
        launch: xml_escape(&toast_argument(id, None)),
        button_styles: actions.iter().any(NotificationAction::is_destructive),
        actions: String::new(),
    };
    if actions.is_empty() {
        return extras;
    }
    let mut xml = String::from("<actions>");
    for action in actions.iter().filter(|action| action.is_reply()) {
        xml.push_str(r#"<input id=""#);
        xml.push_str(REPLY_INPUT);
        xml.push_str(r#"" type="text""#);
        if let Some(placeholder) = action.reply_placeholder() {
            xml.push_str(r#" placeHolderContent=""#);
            xml.push_str(&xml_escape(placeholder));
            xml.push('"');
        }
        xml.push_str("/>");
    }
    for action in actions {
        xml.push_str(r#"<action content=""#);
        xml.push_str(&xml_escape(action.title()));
        xml.push_str(r#"" arguments=""#);
        xml.push_str(&xml_escape(&toast_argument(id, Some(action.id()))));
        xml.push('"');
        if action.is_reply() {
            xml.push_str(r#" hint-inputId=""#);
            xml.push_str(REPLY_INPUT);
            xml.push('"');
        }
        if action.is_destructive() {
            xml.push_str(r#" hint-buttonStyle="Critical""#);
        }
        xml.push_str("/>");
    }
    xml.push_str("</actions>");
    extras.actions = xml;
    extras
}

/// The response for a click's `Argument` and reply text, or `None` when the argument is not
/// one this app wrote: any other key, a repeated key, or an id that breaks the rules.
pub(crate) fn parse_toast_argument(
    argument: &str,
    reply: Option<&str>,
) -> Option<NotificationResponse> {
    let mut id = None;
    let mut action = None;
    for pair in argument.split(';') {
        let (key, value) = pair.split_once('=')?;
        let slot = match key {
            "ng-id" => &mut id,
            "ng-action" => &mut action,
            _ => return None,
        };
        if slot.replace(value).is_some() {
            return None;
        }
    }
    let reply = action.and(reply).filter(|text| !text.is_empty());
    NotificationResponse::from_platform(id?, action, reply)
}

/// The pipe a second launch writes its command line to: named by the app id, the user's SID
/// and the session, so another user's or session's instance is never found. `None` when a
/// part would not fit a pipe name (256 characters) or holds a character a name cannot.
pub(crate) fn pipe_name(app_id: &str, user_sid: &str, session: u32) -> Option<String> {
    let name = format!(r"\\.\pipe\pelage.{app_id}.{user_sid}.{session}");
    let valid = |part: &str| {
        part.bytes()
            .all(|b| b.is_ascii_alphanumeric() || matches!(b, b'.' | b'-' | b'_'))
    };
    (valid(app_id) && valid(user_sid) && name.len() <= 256).then_some(name)
}

/// The security descriptor for the pipe: full access for the user alone, nothing inherited.
pub(crate) fn pipe_sddl(user_sid: &str) -> String {
    format!("D:P(A;;GA;;;{user_sid})")
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::platform::windows::app_services_rules::{TOAST_PAYLOAD_MAX, toast_payload};

    fn id(text: &str) -> NotificationId {
        NotificationId::new(text).unwrap()
    }

    #[test]
    fn a_toast_without_actions_only_names_its_notification() {
        let extras = toast_extras(&id("n1"), &[]);
        assert_eq!(extras.launch, "ng-id=n1");
        assert!(extras.actions.is_empty());
        assert!(!extras.button_styles);
    }

    #[test]
    fn buttons_reply_and_destructive_styles_are_written() {
        let actions = [
            NotificationAction::reply("reply", "Reply").placeholder("Type \"here\""),
            NotificationAction::destructive("delete", "Delete <all>"),
        ];
        let extras = toast_extras(&id("n1"), &actions);
        assert!(extras.button_styles);
        assert_eq!(
            extras.actions,
            concat!(
                r#"<actions><input id="ng-reply" type="text" placeHolderContent="Type &quot;here&quot;"/>"#,
                r#"<action content="Reply" arguments="ng-id=n1;ng-action=reply" hint-inputId="ng-reply"/>"#,
                r#"<action content="Delete &lt;all&gt;" arguments="ng-id=n1;ng-action=delete" hint-buttonStyle="Critical"/>"#,
                "</actions>"
            )
        );
    }

    #[test]
    fn a_full_toast_with_actions_still_fits_the_payload_limit() {
        let actions = [
            NotificationAction::reply("r".repeat(64), "\"".repeat(64)).placeholder("&".repeat(64)),
            NotificationAction::button("b".repeat(64), "<".repeat(64)),
            NotificationAction::destructive("d".repeat(64), ">".repeat(64)),
        ];
        let extras = toast_extras(&id(&"i".repeat(64)), &actions);
        let xml = toast_payload(
            &"\"".repeat(256),
            Some(&"&".repeat(256)),
            &"<".repeat(4096),
            false,
            &extras,
        );
        assert!(xml.len() <= TOAST_PAYLOAD_MAX, "{}", xml.len());
        assert!(xml.ends_with("</actions></toast>"));
        assert!(xml.starts_with(r#"<toast launch="ng-id=iiii"#));
    }

    #[test]
    fn clicks_parse_back_to_their_notification_and_action() {
        let response = parse_toast_argument("ng-id=n1;ng-action=reply", Some("On my way")).unwrap();
        assert_eq!(response.id.as_str(), "n1");
        assert_eq!(response.action.as_deref(), Some("reply"));
        assert_eq!(response.reply.as_deref(), Some("On my way"));
        let body = parse_toast_argument("ng-id=n1", Some("ignored")).unwrap();
        assert_eq!(body.action, None);
        assert_eq!(body.reply, None);
    }

    #[test]
    fn arguments_this_app_did_not_write_are_ignored() {
        for argument in [
            "",
            "ng-id",
            "ng-id=",
            "ng-id=a b",
            "ng-id=a;ng-id=b",
            "ng-id=a;other=1",
            "ng-action=x",
            "ng-id=a;ng-action=default\u{0}",
        ] {
            assert_eq!(parse_toast_argument(argument, None), None, "{argument:?}");
        }
    }

    #[test]
    fn pipe_names_hold_the_app_user_and_session() {
        assert_eq!(
            pipe_name("com.example.notes", "S-1-5-21-1-2-3-1001", 2).as_deref(),
            Some(r"\\.\pipe\pelage.com.example.notes.S-1-5-21-1-2-3-1001.2")
        );
        assert_eq!(pipe_name("com.example\\x", "S-1", 1), None);
        assert_eq!(pipe_name("a.b", "S 1", 1), None);
        assert_eq!(pipe_name(&"a".repeat(300), "S-1", 1), None);
    }

    #[test]
    fn the_pipe_admits_only_the_user() {
        assert_eq!(pipe_sddl("S-1-5-21-9"), "D:P(A;;GA;;;S-1-5-21-9)");
    }
}
