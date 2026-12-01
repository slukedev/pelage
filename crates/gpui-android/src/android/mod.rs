mod dispatcher;
mod display;
mod events;
mod hooks;
mod host;
mod java;
mod jni_entry;
mod platform;
mod prewarm;
mod text_system;
mod theme;
mod window;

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
            let message = crate::panic_text::logged(payload.as_ref());
            log::error!("panic in an Android callback: {message}; aborting");
            std::process::abort()
        }
    }
}

/// Replaces the panic hook with one that logs where a panic happened, and its message only in
/// debug builds: a message can quote user text, even a secure field's. Call after [`on_load`],
/// which installs its own.
pub fn install_panic_log() {
    std::panic::set_hook(Box::new(|info| {
        let message = crate::panic_text::logged(info.payload());
        match info.location() {
            Some(at) => log::error!("panicked at {}:{}: {message}", at.file(), at.line()),
            None => log::error!("panicked: {message}"),
        }
    }));
}
