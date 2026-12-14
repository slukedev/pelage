//! Secrets and the names they are stored under.

use std::fmt;

use zeroize::Zeroizing;

use super::SystemError;
use super::app::validate_app_id;

/// The longest account name, in bytes.
pub const ACCOUNT_MAX_BYTES: usize = 256;
/// The largest secret, in bytes.
pub const SECRET_MAX_BYTES: usize = 64 * 1024;

/// Bytes to keep secret, such as a token or a password. Its memory is zeroed when it is
/// dropped. It never prints: `{:?}` shows only its length, and it has no `Display`. It is not
/// `Clone`, so each copy is one the app made on purpose through [`Secret::expose`].
///
/// Build one from a `String` or `Vec<u8>` the app owns; the buffer moves in without a copy.
pub struct Secret(Zeroizing<Vec<u8>>);

impl Secret {
    /// The secret's bytes.
    pub fn expose(&self) -> &[u8] {
        &self.0
    }

    /// The secret as text, or `None` when it is not UTF-8.
    pub fn expose_str(&self) -> Option<&str> {
        std::str::from_utf8(&self.0).ok()
    }

    pub fn len(&self) -> usize {
        self.0.len()
    }

    pub fn is_empty(&self) -> bool {
        self.0.is_empty()
    }
}

impl From<Vec<u8>> for Secret {
    fn from(bytes: Vec<u8>) -> Self {
        Self(Zeroizing::new(bytes))
    }
}

impl From<String> for Secret {
    fn from(text: String) -> Self {
        Self::from(text.into_bytes())
    }
}

impl fmt::Debug for Secret {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        write!(f, "Secret(<redacted, {} bytes>)", self.0.len())
    }
}

/// A secure store's service name: the same rule as an app id
/// ([`validate_app_id`]), so names from different apps do not collide
/// in stores shared by every app of the user, such as Windows' Credential Manager.
pub fn validate_service(service: &str) -> Result<(), SystemError> {
    validate_app_id(service).map_err(|_| {
        SystemError::InvalidInput(
            "the service must be a reverse-DNS name, as in com.example.app.tokens",
        )
    })
}

/// The longest variant name [`variant_service`] takes, in bytes.
pub const VARIANT_MAX_BYTES: usize = 32;

/// `<service>.<variant>`: a store beside `service` whose items no other store sees. `variant` is
/// 1 to 32 ASCII letters, digits and `-`, starting with a letter.
pub fn variant_service(service: &str, variant: &str) -> Result<String, SystemError> {
    let valid = variant.len() <= VARIANT_MAX_BYTES
        && variant.starts_with(|c: char| c.is_ascii_alphabetic())
        && variant
            .bytes()
            .all(|b| b.is_ascii_alphanumeric() || b == b'-');
    if !valid {
        return Err(SystemError::InvalidInput(
            "the variant must be 1 to 32 ASCII letters, digits and '-', starting with a letter",
        ));
    }
    let combined = format!("{service}.{variant}");
    validate_service(&combined)?;
    Ok(combined)
}

/// An account name: 1 to 256 bytes, not blank, no control characters.
pub fn validate_account(account: &str) -> Result<(), SystemError> {
    if account.trim().is_empty() {
        return Err(SystemError::InvalidInput("the account is empty"));
    }
    if account.len() > ACCOUNT_MAX_BYTES {
        return Err(SystemError::InvalidInput(
            "the account is longer than 256 bytes",
        ));
    }
    if account.chars().any(char::is_control) {
        return Err(SystemError::InvalidInput(
            "the account holds a control character",
        ));
    }
    Ok(())
}

/// A secret to store: at most 64 KiB. An empty secret is allowed.
pub fn validate_secret(secret: &Secret) -> Result<(), SystemError> {
    if secret.len() > SECRET_MAX_BYTES {
        return Err(SystemError::InvalidInput(
            "the secret is larger than 64 KiB",
        ));
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_variant_is_a_store_beside_the_service() {
        assert_eq!(
            variant_service("com.example.notes", "development"),
            Ok("com.example.notes.development".to_owned())
        );
        assert_eq!(
            variant_service("com.example.notes", "staging-2"),
            Ok("com.example.notes.staging-2".to_owned())
        );
    }

    #[test]
    fn a_variant_name_follows_its_rules() {
        for variant in ["", "2dev", "dev.x", "dev_x", "dév", &"a".repeat(33)] {
            assert!(
                matches!(
                    variant_service("com.example.notes", variant),
                    Err(SystemError::InvalidInput(_))
                ),
                "{variant:?}"
            );
        }
        assert!(variant_service("com.example.notes", &"a".repeat(32)).is_ok());
    }

    #[test]
    fn debug_shows_only_the_length() {
        let secret = Secret::from("hunter2hunte".to_owned());
        assert_eq!(format!("{secret:?}"), "Secret(<redacted, 12 bytes>)");
        assert!(!format!("{secret:#?}").contains("hunter"));
    }

    #[test]
    fn expose_returns_the_bytes() {
        let secret = Secret::from(vec![0, 159, 146, 150]);
        assert_eq!(secret.expose(), &[0, 159, 146, 150]);
        assert_eq!(secret.expose_str(), None);
        assert_eq!(secret.len(), 4);
    }

    #[test]
    fn expose_str_returns_utf8_text() {
        assert_eq!(Secret::from("ключ".to_owned()).expose_str(), Some("ключ"));
    }

    #[test]
    fn an_empty_secret_is_allowed() {
        let secret = Secret::from(Vec::new());
        assert!(secret.is_empty());
        assert_eq!(validate_secret(&secret), Ok(()));
    }

    #[test]
    fn a_secret_of_64_kib_passes_and_one_byte_more_does_not() {
        assert_eq!(
            validate_secret(&Secret::from(vec![7; SECRET_MAX_BYTES])),
            Ok(())
        );
        assert_eq!(
            validate_secret(&Secret::from(vec![7; SECRET_MAX_BYTES + 1])),
            Err(SystemError::InvalidInput(
                "the secret is larger than 64 KiB"
            ))
        );
    }

    #[test]
    fn a_service_follows_the_app_id_rules() {
        assert_eq!(validate_service("com.example.notes.sync"), Ok(()));
        for service in ["", "tokens", "com.example:x", "com..x", "com.exämple"] {
            assert_eq!(
                validate_service(service),
                Err(SystemError::InvalidInput(
                    "the service must be a reverse-DNS name, as in com.example.app.tokens"
                )),
                "{service:?}"
            );
        }
    }

    #[test]
    fn an_account_is_valid_up_to_256_bytes() {
        assert_eq!(validate_account("me@example.com"), Ok(()));
        assert_eq!(validate_account("用户 ✓"), Ok(()));
        assert_eq!(validate_account(&"a".repeat(256)), Ok(()));
        assert_eq!(
            validate_account(&"a".repeat(257)),
            Err(SystemError::InvalidInput(
                "the account is longer than 256 bytes"
            ))
        );
    }

    #[test]
    fn a_blank_account_is_rejected() {
        for account in ["", " ", "\u{3000}"] {
            assert_eq!(
                validate_account(account),
                Err(SystemError::InvalidInput("the account is empty")),
                "{account:?}"
            );
        }
    }

    #[test]
    fn an_account_with_a_control_character_is_rejected() {
        for account in ["a\0b", "a\nb", "a\tb", "a\u{7f}"] {
            assert_eq!(
                validate_account(account),
                Err(SystemError::InvalidInput(
                    "the account holds a control character"
                )),
                "{account:?}"
            );
        }
    }
}
