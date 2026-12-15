//! The realizers: one per platform, each turning the shared builders into that platform's own UI.
//!
//! A realizer provides:
//!
//! - **Controls.** Either a hosted [`Surface`](crate::core::host::Surface), so `Host<YourSurface>`
//!   keeps native views over GPUI's and each builder gets a
//!   [`NativeElement`](crate::core::element::NativeElement) impl plus `hosted_element!`; or a
//!   composed renderer, where each builder gets a
//!   [`ComposedElement`](crate::core::element::ComposedElement) impl plus `composed_element!`.
//!   Implement the `Element` for every builder in `crate::controls`; builder fields are
//!   `pub(crate)` for this. Ignore props documented "macOS only".
//! - **`native_root`, `native_cached`, `native_opacity`.** Hosted realizers commit their host once
//!   per frame in `native_root`; see `macos::root`.
//! - **Theme.** Call [`crate::core::theme::feed`] at startup and whenever the system's appearance,
//!   accent, contrast, motion or transparency settings change, from the UI thread. Watch for those
//!   changes on the background executor or with the OS's own notifications, never by polling.
//! - **Menus.** Install [`MenuCommand`](crate::core::menu::MenuCommand) rows where the platform
//!   keeps its menus, and show [`MenuEntry`](crate::core::menu::MenuEntry) rows as context menus
//!   and pop-ups. Name the payload a [`MenuView`](crate::core::menu::MenuView) row carries as
//!   `MenuViewBuild` below, and give `MenuView` its constructors.
//! - **Sidebar.** Apply [`plan_diff`](crate::core::sidebar::plan::plan_diff) to the platform's
//!   navigation view.
//! - **Window chrome.** Title bar, backdrop material and window flags in the platform's idiom.
//! - **Alerts, toasts and forms.** A `feedback` module with:
//!   - `present_alert(Alert, &mut Window, &mut App) -> Task<Option<usize>>`: the platform's alert,
//!     resolving to the chosen button's index in [`Alert`](crate::Alert)'s order. Return picks
//!     `AlertKeys::default`, Escape `AlertKeys::cancel`.
//!   - `toast(ToastView, &mut Window, &mut App) -> AnyElement`: one toast, bottom center, with its
//!     own entrance and exit motion; it calls the view's hooks for its action, close and hover.
//!     The shared layer queues, times and positions toasts; `native_root` must draw
//!     `controls::toast::toast_layer()` last over the content.
//!   - `announce(&SharedString, &mut Window, &mut App)`: speak a toast's title to assistive tech.
//!   - `impl ComposedElement for NativeForm`: sections and rows drawn with GPUI, the platform's own
//!     controls inside them.
//!
//! Everything a realizer does on the UI thread is diffing props and applying them. I/O, decoding
//! and anything that can block goes through [`crate::core::exec`]. `unsafe` stays in here, each
//! block with a `SAFETY` comment.

// The Android realizer's pure decisions compile everywhere so their tests run on any host.
#[cfg(any(target_os = "android", test))]
pub(crate) mod android;
// What macOS and iOS share; its pure parts compile everywhere so their tests run on any host.
#[cfg(any(target_os = "macos", target_os = "ios", test))]
pub(crate) mod apple;
// GPUI's prompt, where WinUI cannot show an alert.
#[cfg(target_os = "windows")]
pub(crate) mod interim;
// The iOS realizer's pure decisions compile everywhere so their tests run on any host.
#[cfg(any(target_os = "ios", test))]
pub(crate) mod ios;
#[cfg(target_os = "linux")]
pub(crate) mod linux;
#[cfg(target_os = "macos")]
pub(crate) mod macos;
// The macOS app services' pure decisions, so their tests run on any host.
#[cfg(all(test, not(target_os = "macos")))]
#[path = "macos/app_services/rules.rs"]
mod macos_app_services_rules;
// Tabs as the sidebar where no realizer shows them as tabs yet.
#[cfg(not(any(target_os = "ios", target_os = "android")))]
pub(crate) mod pages;
#[cfg(any(target_os = "macos", target_os = "windows"))]
pub(crate) mod shell_dialogs;
// The Windows realizer's pure parts compile everywhere so their tests run on any host.
#[cfg(any(target_os = "windows", test))]
pub(crate) mod windows;

#[cfg(target_os = "android")]
pub(crate) use android::feedback;
#[cfg(target_os = "ios")]
pub(crate) use ios::feedback;
#[cfg(target_os = "linux")]
pub(crate) use linux::feedback;
#[cfg(target_os = "macos")]
pub(crate) use macos::feedback;
#[cfg(target_os = "windows")]
pub(crate) use windows::feedback;

// Sheets each platform draws in the window that presents them.
#[cfg(target_os = "android")]
pub(crate) use android::sheet as sheets;
#[cfg(target_os = "linux")]
pub(crate) use linux::feedback::sheet as sheets;
#[cfg(target_os = "windows")]
pub(crate) use windows::sheet as sheets;

// `pelage::kit`: each platform's tokens, and how it hosts a view the app made.
#[cfg(target_os = "android")]
pub(crate) use android::kit;
#[cfg(target_os = "ios")]
pub(crate) use ios::kit;
#[cfg(target_os = "linux")]
pub(crate) use linux::kit;
#[cfg(target_os = "macos")]
pub(crate) use macos::kit;
#[cfg(target_os = "windows")]
pub(crate) use windows::kit;

#[cfg(target_os = "android")]
pub(crate) use android::feedback::toast_timeout;
#[cfg(target_os = "android")]
pub(crate) use android::haptics;

/// How long a toast stays: what the app asked for, except where the platform stretches it for
/// assistive tech (Android's accessibility timeout).
#[cfg(not(target_os = "android"))]
pub(crate) fn toast_timeout(
    timeout: std::time::Duration,
    _has_action: bool,
) -> std::time::Duration {
    timeout
}
#[cfg(target_os = "ios")]
pub(crate) use ios::haptics;

/// Haptics are a phone's; elsewhere playing one does nothing.
#[cfg(not(any(target_os = "ios", target_os = "android")))]
pub(crate) mod haptics {
    use gpui::{App, Window};

    use crate::core::haptics::Haptic;

    pub(crate) fn play(_: Haptic, _: &mut Window, _: &mut App) {}

    pub(crate) fn prepare(_: Haptic, _: &mut Window, _: &mut App) {}
}

/// What a [`MenuView`](crate::core::menu::MenuView) row holds to build its view.
#[cfg(target_os = "macos")]
pub(crate) use macos::controls::menu::MenuViewBuild;
#[cfg(not(target_os = "macos"))]
pub(crate) type MenuViewBuild = ();
