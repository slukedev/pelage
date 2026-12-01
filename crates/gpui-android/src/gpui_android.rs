//! Android platform for GPUI.
//!
//! [`AndroidPlatform`] runs inside an Android app's own loop: Kotlin's `NativeGpuiActivity`
//! loads the app's library, whose `JNI_OnLoad` (written by `native_gpui::android_main!`) calls
//! [`on_load`]. GPUI's main thread is Android's UI thread; its tasks run from an eventfd on the
//! main `ALooper`, frames come from `Choreographer`, and each GPUI window draws with `gpui_wgpu`
//! (Vulkan, GL as a fallback) into the activity's `SurfaceView`. See the README.
//!
//! The pure parts (run queue, handles, the config record, keys, pointer decoding, link policy)
//! compile on every host so their tests run anywhere.

#![cfg_attr(not(target_os = "android"), allow(dead_code))]

mod config;
mod handles;
mod keys;
mod panic_text;
mod queue;
mod touch;
mod url;

#[cfg(target_os = "android")]
pub use android::install_panic_log;
pub use url::{DEFAULT_SCHEMES, allowed_scheme};

#[cfg(target_os = "android")]
mod android;

#[cfg(target_os = "android")]
pub use android::{
    AndroidPlatform, ControlLayer, NativeWindow, observe_theme, on_load, open_url_allowing,
    theme_record,
};
