//! Launch at login, keeping the display awake, and asking for the user's attention.

use super::{SystemError, TextRules, check_line};

/// The longest keep-awake reason, in bytes.
pub const AWAKE_REASON_MAX_BYTES: usize = 128;

/// Whether the app opens when the user logs in.
#[derive(Copy, Clone, PartialEq, Eq, Hash, Debug)]
#[non_exhaustive]
pub enum LoginItemStatus {
    Enabled,
    Disabled,
    /// Registered, but the user must still allow it in the system's settings (macOS Login
    /// Items).
    RequiresApproval,
}

/// How strongly to ask for the user's attention.
#[derive(Copy, Clone, PartialEq, Eq, Hash, Debug, Default)]
#[non_exhaustive]
pub enum Attention {
    /// Once: a single Dock bounce, a taskbar flash or an urgency hint.
    #[default]
    Informational,
    /// Until the user switches to the app.
    Critical,
}

const REASON: TextRules = TextRules {
    blank: "the keep-awake reason is empty",
    too_long: "the keep-awake reason is longer than 128 bytes",
    control: "the keep-awake reason holds a control character",
};

/// Why the app keeps the display awake, shown by tools such as `pmset -g assertions` or
/// `powercfg /requests`: one line, not blank, at most 128 bytes.
pub fn validate_awake_reason(reason: &str) -> Result<(), SystemError> {
    check_line(reason, AWAKE_REASON_MAX_BYTES, true, REASON)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_short_reason_is_valid() {
        assert_eq!(validate_awake_reason("Playing a video"), Ok(()));
        assert_eq!(validate_awake_reason(&"a".repeat(128)), Ok(()));
    }

    #[test]
    fn a_blank_reason_is_rejected() {
        assert_eq!(
            validate_awake_reason(" "),
            Err(SystemError::InvalidInput("the keep-awake reason is empty"))
        );
    }

    #[test]
    fn an_overlong_reason_is_rejected() {
        assert_eq!(
            validate_awake_reason(&"a".repeat(129)),
            Err(SystemError::InvalidInput(
                "the keep-awake reason is longer than 128 bytes"
            ))
        );
    }

    #[test]
    fn a_reason_with_a_control_character_is_rejected() {
        assert_eq!(
            validate_awake_reason("a\0b"),
            Err(SystemError::InvalidInput(
                "the keep-awake reason holds a control character"
            ))
        );
    }

    #[test]
    fn attention_defaults_to_informational() {
        assert_eq!(Attention::default(), Attention::Informational);
    }
}
