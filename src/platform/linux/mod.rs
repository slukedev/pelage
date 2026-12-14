//! Linux: controls drawn with GPUI to libadwaita's spec (Breeze's deltas on KDE), the window's
//! chrome as an Adwaita header bar, and the desktop reached through xdg-desktop-portal.

pub(crate) mod app_services;
pub mod chrome;
pub(crate) mod controls;
pub(crate) mod desktop;
pub(crate) mod dialogs;
pub(crate) mod feedback;
pub(crate) mod glyph;
pub(crate) mod icons;
pub(crate) mod kit;
pub(crate) mod locale;
pub(crate) mod menus;
pub(crate) mod popover;
pub(crate) mod root;
pub(crate) mod settings;
pub(crate) mod style;
pub mod tokens;
pub(crate) mod window_manager;
