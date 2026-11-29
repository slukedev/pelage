//! The source-list sidebar as data: items, the tree they build and the minimal update between two.

pub mod model;
pub mod plan;

use std::path::PathBuf;

use gpui::{Global, Pixels, SharedString};

use super::theme::SystemColor;

/// How rows are sized. macOS honours every size and Linux scales its rows; Windows rows have one
/// height.
#[derive(Copy, Clone, PartialEq, Eq, Debug, Default)]
pub enum SidebarRowSize {
    #[default]
    System,
    Small,
    Medium,
    Large,
}

/// macOS only; ignored elsewhere.
#[derive(Copy, Clone, PartialEq, Eq, Debug, Default)]
pub enum PaneAlign {
    #[default]
    WindowAligned,
    FillPane,
}

/// Where GPUI's content starts beside the sidebar and an inspector.
#[derive(Copy, Clone, PartialEq, Debug, Default)]
pub struct SidebarMetrics {
    pub left: Pixels,
    pub top: Pixels,
    pub right: Pixels,
    pub bottom: Pixels,
    pub thickness: Pixels,
    pub collapsed: bool,
}

impl Global for SidebarMetrics {}

#[derive(Clone, Debug, PartialEq, Eq, Hash)]
pub enum SidebarIcon {
    Symbol(SharedString),
    /// A symbol, else this CoreTypes resource.
    SymbolOrResource(SharedString, SharedString),
    SystemResource(SharedString),
    Dot(Option<(u8, u8, u8)>),
    Dots,
    /// A template symbol in this colour wherever AppKit tints the row.
    TintedSymbol(SharedString, SystemColor),
}

#[derive(Clone, Debug)]
pub struct SidebarItem {
    pub(crate) id: SharedString,
    pub(crate) title: SharedString,
    pub(crate) icon: Option<SidebarIcon>,
    pub(crate) badge: Option<i64>,
    pub(crate) eject: bool,
    pub(crate) drops: bool,
    pub(crate) muted: bool,
    pub(crate) group: bool,
    pub(crate) children: Vec<SidebarItem>,
}

pub fn sidebar_item(id: impl Into<SharedString>, title: impl Into<SharedString>) -> SidebarItem {
    SidebarItem {
        id: id.into(),
        title: title.into(),
        icon: None,
        badge: None,
        eject: false,
        drops: false,
        muted: false,
        group: false,
        children: Vec::new(),
    }
}

pub fn sidebar_group(id: impl Into<SharedString>, title: impl Into<SharedString>) -> SidebarItem {
    SidebarItem {
        group: true,
        ..sidebar_item(id, title)
    }
}

impl SidebarItem {
    pub fn symbol(self, name: impl Into<SharedString>) -> Self {
        self.icon(SidebarIcon::Symbol(name.into()))
    }

    pub fn system_image(self, resource: impl Into<SharedString>) -> Self {
        self.icon(SidebarIcon::SystemResource(resource.into()))
    }

    pub fn icon(mut self, icon: SidebarIcon) -> Self {
        self.icon = Some(icon);
        self
    }

    pub fn ejectable(mut self, ejectable: bool) -> Self {
        self.eject = ejectable;
        self
    }

    pub fn accepts_drops(mut self, accepts: bool) -> Self {
        self.drops = accepts;
        self
    }

    /// Inks a template icon grey rather than in the accent colour while its window is key.
    pub fn muted(mut self, muted: bool) -> Self {
        self.muted = muted;
        self
    }

    pub fn badge(mut self, count: i64) -> Self {
        self.badge = Some(count);
        self
    }

    pub fn child(mut self, item: SidebarItem) -> Self {
        self.children.push(item);
        self
    }

    pub fn children(mut self, items: impl IntoIterator<Item = SidebarItem>) -> Self {
        self.children.extend(items);
        self
    }
}

#[derive(Copy, Clone, PartialEq, Eq, Debug, Default)]
pub struct SidebarDiff {
    pub unchanged: bool,
    pub reloaded_items: usize,
    pub inserted: usize,
    pub removed: usize,
    pub moved: usize,
    pub full_reloads: usize,
}

#[derive(Clone, PartialEq, Eq, Debug)]
pub struct SidebarDrop {
    pub paths: Vec<PathBuf>,
    pub group: SharedString,
    pub index: usize,
    pub onto: Option<SharedString>,
}

#[derive(Clone, PartialEq, Eq, Debug)]
pub struct SidebarMove {
    pub id: SharedString,
    pub parent: Option<SharedString>,
    pub index: usize,
}

#[derive(Clone, PartialEq, Eq, Debug)]
pub struct SidebarExpand {
    pub id: SharedString,
    pub expanded: bool,
}
