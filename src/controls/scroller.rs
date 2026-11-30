use gpui::{ElementId, ScrollHandle};

/// AppKit's scroll bars over GPUI content, driving the handles; size it to the scrolled area.
pub fn native_scroll_bars(id: impl Into<ElementId>) -> NativeScrollBars {
    NativeScrollBars {
        id: id.into(),
        vertical: None,
        horizontal: None,
    }
}

pub struct NativeScrollBars {
    pub(crate) id: ElementId,
    pub(crate) vertical: Option<ScrollHandle>,
    pub(crate) horizontal: Option<ScrollHandle>,
}

impl NativeScrollBars {
    pub fn vertical(mut self, handle: &ScrollHandle) -> Self {
        self.vertical = Some(handle.clone());
        self
    }

    pub fn horizontal(mut self, handle: &ScrollHandle) -> Self {
        self.horizontal = Some(handle.clone());
        self
    }
}
