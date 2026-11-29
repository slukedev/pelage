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
//!
//! Everything a realizer does on the UI thread is diffing props and applying them. I/O, decoding
//! and anything that can block goes through [`crate::core::exec`]. `unsafe` stays in here, each
//! block with a `SAFETY` comment.

#[cfg(target_os = "linux")]
pub(crate) mod linux;
#[cfg(target_os = "macos")]
pub(crate) mod macos;
#[cfg(any(target_os = "macos", target_os = "windows"))]
pub(crate) mod shell_dialogs;
// The Windows realizer's pure parts compile everywhere so their tests run on any host.
#[cfg(any(target_os = "windows", test))]
pub(crate) mod windows;

/// What a [`MenuView`](crate::core::menu::MenuView) row holds to build its view.
#[cfg(target_os = "macos")]
pub(crate) use macos::controls::menu::MenuViewBuild;
#[cfg(not(target_os = "macos"))]
pub(crate) type MenuViewBuild = ();
