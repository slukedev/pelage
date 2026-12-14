//! iPhone's sidebar: a root list that pushes the selected page, as Settings, Mail and Notes do.
//!
//! A `UINavigationController` hosted over GPUI's view owns the bar and the list; the pushed view
//! controller is clear, so GPUI's page shows through it. Every transition is interactive and
//! scrubbed from GPUI's frame, so the bar, the list and the GPUI-drawn page land in one commit.

pub(crate) mod navigator;
pub(crate) mod outline;
pub(crate) mod stack;
pub(crate) mod under_bars;

#[cfg(target_os = "ios")]
mod controller;
#[cfg(target_os = "ios")]
mod list;
#[cfg(target_os = "ios")]
mod page;

#[cfg(target_os = "ios")]
pub(crate) use controller::Navigation;
#[cfg(target_os = "ios")]
pub(crate) use page::{content_top, navigation_page, set_root_title};
