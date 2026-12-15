//! The source-list sidebar as data: items, the tree they build and the minimal update between two.

pub mod drop;
pub mod model;
pub mod plan;

use std::path::PathBuf;

use gpui::{App, Global, Pixels, SharedString, Size, Window};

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

/// Where GPUI's content starts beside the sidebar and an inspector, published as a global by
/// [`native_root`](crate::native_root) and the sidebar on every platform.
///
/// `left`, `top`, `right` and `bottom` are insets for the app to pad its content by. `chrome` is
/// room the root already lays the content beside, so no padding is needed for it, but which the
/// window's viewport still counts. [`content_size`](Self::content_size) takes both away, so
/// layouts that switch at a width see the room their content really has.
#[derive(Copy, Clone, PartialEq, Debug, Default)]
pub struct SidebarMetrics {
    pub left: Pixels,
    pub top: Pixels,
    pub right: Pixels,
    pub bottom: Pixels,
    /// Linux: the window frame's shadow, the header bar and a sidebar beside the content.
    /// Zero elsewhere, where the content keeps the whole window.
    pub chrome: Size<Pixels>,
    pub thickness: Pixels,
    /// No sidebar beside the content: hidden, or a page of its own in a narrow window.
    pub collapsed: bool,
}

impl Global for SidebarMetrics {}

impl SidebarMetrics {
    /// The size the app's content has in `window`, insets and chrome taken away.
    pub fn content_size(&self, window: &Window) -> Size<Pixels> {
        let viewport = window.viewport_size();
        Size {
            width: (viewport.width - self.left - self.right - self.chrome.width).max(Pixels::ZERO),
            height: (viewport.height - self.top - self.bottom - self.chrome.height)
                .max(Pixels::ZERO),
        }
    }

    /// The current window's metrics, or none when nothing has published them yet.
    pub fn current(cx: &App) -> Self {
        cx.try_global::<Self>().copied().unwrap_or_default()
    }
}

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
    pub(crate) drag: bool,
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
        drag: false,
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

    /// Takes files, and rows that are [`draggable`](Self::draggable), dropped on it.
    pub fn accepts_drops(mut self, accepts: bool) -> Self {
        self.drops = accepts;
        self
    }

    /// Drags onto rows that [`accept_drops`](Self::accepts_drops), reported by `on_drop_row`.
    /// Rows of a `reorderable` sidebar drag within their parent whatever this says.
    pub fn draggable(mut self, draggable: bool) -> Self {
        self.drag = draggable;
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

/// A draggable row, `id`, dropped on the row `onto`.
#[derive(Clone, PartialEq, Eq, Debug)]
pub struct SidebarRowDrop {
    pub id: SharedString,
    pub onto: SharedString,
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
