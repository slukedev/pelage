mod accessibility;
mod dispatcher;
mod display;
mod events;
mod hooks;
mod host;
mod java;
mod jni_entry;
mod platform;
mod prewarm;
mod render;
mod text_system;
mod theme;
mod window;

pub use accessibility::MirrorNode;
pub use hooks::{ControlLayer, NativeWindow};
pub use jni_entry::on_load;
pub use platform::{AndroidPlatform, open_url_allowing};
pub use theme::{observe_theme, theme_record};

use std::panic::{AssertUnwindSafe, catch_unwind};

/// Runs `body`, aborting the process if it panics. Every JNI entry and looper callback goes
/// through this: unwinding into ART frames is undefined, and GPUI state after a panic is not
/// usable.
pub(crate) fn guard<R>(body: impl FnOnce() -> R) -> R {
    match catch_unwind(AssertUnwindSafe(body)) {
        Ok(value) => value,
        Err(payload) => {
            let message = payload
                .downcast_ref::<&str>()
                .copied()
                .or_else(|| payload.downcast_ref::<String>().map(String::as_str))
                .unwrap_or("non-string payload");
            log::error!("panic in an Android callback: {message}; aborting");
            std::process::abort()
        }
    }
}
