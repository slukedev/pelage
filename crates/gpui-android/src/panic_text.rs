//! What a panic writes to logcat. A panic message can quote user text (a str slicing panic
//! prints the string it sliced, which may be a secure field's contents), and logcat is readable
//! through adb, so release builds log only where it panicked.

use std::any::Any;

/// Stands in for the message in release builds.
pub(crate) const WITHHELD: &str = "message withheld in release builds";

/// The panic's message in debug builds; [`WITHHELD`] in release builds.
pub(crate) fn logged(payload: &(dyn Any + Send)) -> &str {
    loggable(payload, cfg!(debug_assertions))
}

fn loggable(payload: &(dyn Any + Send), full: bool) -> &str {
    if !full {
        return WITHHELD;
    }
    payload
        .downcast_ref::<&str>()
        .copied()
        .or_else(|| payload.downcast_ref::<String>().map(String::as_str))
        .unwrap_or("non-string payload")
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn release_builds_never_log_the_payload() {
        let secret =
            String::from("byte index 3 is not a char boundary; it is inside 'é' of `hunter2é`");
        assert_eq!(loggable(&secret, false), WITHHELD);
        assert_eq!(loggable(&"static secret", false), WITHHELD);
    }

    #[test]
    fn debug_builds_log_the_whole_message() {
        assert_eq!(loggable(&String::from("owned"), true), "owned");
        assert_eq!(loggable(&"static", true), "static");
        assert_eq!(loggable(&7_u32, true), "non-string payload");
    }
}
