#![cfg(target_os = "ios")]
//! UIKit platform for GPUI.
//!
//! [`IosPlatform`] runs `UIApplicationMain` with a UIScene lifecycle: GPUI's launch callback runs
//! when the first scene connects, and each GPUI window is a full-screen `GPUIView` (a UIView
//! backed by a `CAMetalLayer`) in that scene. Rendering, text and task dispatch come from
//! `gpui_apple`. See the crate README for the hooks the Pelage realizer uses.

mod accessibility;
mod display;
mod display_link;
mod events;
mod hooks;
mod keyboard;
mod lifecycle;
mod pasteboard;
mod platform;
mod text_input;
mod view;
mod window;

pub use hooks::{NativeWindow, Subscription, Trait};
pub use lifecycle::{lifecycle_phase, observe_lifecycle};
pub use platform::IosPlatform;

use std::panic::{AssertUnwindSafe, catch_unwind};

/// Runs `body`, aborting the process if it panics. Every Objective-C entry point goes through
/// this: unwinding into UIKit frames is undefined, and GPUI state after a panic is not usable.
pub(crate) fn guard<R>(body: impl FnOnce() -> R) -> R {
    match catch_unwind(AssertUnwindSafe(body)) {
        Ok(value) => value,
        Err(_) => {
            log::error!("panic in a UIKit callback; aborting");
            std::process::abort()
        }
    }
}
