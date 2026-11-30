//! The app's menu commands. iPhone shows no menu bar: phase two turns these rows into
//! `UIKeyCommand`s for a hardware keyboard. Until then they are accepted and not shown.

use gpui::{Action, App, SharedString};

use crate::core::menu::{MenuCommand, MenuSection};
use crate::core::value::CheckState;

pub fn install_menus(_: &mut App) {}

pub fn add_menu(_: &str, _: impl IntoIterator<Item = MenuCommand>) {}

pub fn set_menu(_: &str, _: impl IntoIterator<Item = MenuCommand>) {}

pub fn prepend_menu(_: MenuSection, _: impl IntoIterator<Item = MenuCommand>) {}

pub fn extend_menu(_: MenuSection, _: impl IntoIterator<Item = MenuCommand>) {}

pub fn replace_edit_rows(_: impl IntoIterator<Item = MenuCommand>) {}

/// iOS apps have no About row; ignored.
pub fn replace_about_row(_: impl Action) {}

pub fn on_menu_state<S: Into<CheckState>>(_: impl Fn(&dyn Action) -> Option<S> + 'static) {}

pub fn on_menu_enabled(_: impl Fn(&dyn Action) -> bool + 'static) {}

pub fn on_menu_title(_: impl Fn(&dyn Action) -> Option<SharedString> + 'static) {}
