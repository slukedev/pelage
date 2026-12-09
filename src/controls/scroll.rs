use std::rc::Rc;

use gpui::prelude::*;
use gpui::{AnyElement, App, ElementId, ScrollHandle, StyleRefinement, Window, div};

use crate::core::scroll::ScrollAxes;

/// GPUI content that scrolls the platform's way, tracked by `handle`. On iOS a real
/// `UIScrollView` moves it: UIKit's tracking, deceleration, rubber band, bounce, status bar tap to
/// the top and scroll indicators, with the content inset by the safe area and the keyboard like a
/// UIKit list. Elsewhere GPUI scrolls it under the platform's scroll bars. Fills its parent unless
/// styled otherwise; scrolls vertically unless told otherwise.
///
/// On iOS, content that scrolls itself, such as a [`native_form`](crate::native_form), takes the
/// scrolling: this scroll then stops scrolling and gives up the status bar tap.
pub fn native_scroll(id: impl Into<ElementId>, handle: &ScrollHandle) -> NativeScroll {
    let mut style = div().size_full();
    NativeScroll {
        id: id.into(),
        handle: handle.clone(),
        axes: ScrollAxes::VERTICAL,
        scrolls_to_top: None,
        on_refresh: None,
        refreshing: false,
        style: std::mem::take(Styled::style(&mut style)),
        content: Content::Children(Vec::new()),
    }
}

pub struct NativeScroll {
    pub(crate) id: ElementId,
    pub(crate) handle: ScrollHandle,
    pub(crate) axes: ScrollAxes,
    pub(crate) scrolls_to_top: Option<bool>,
    #[cfg_attr(not(target_os = "ios"), allow(dead_code))]
    pub(crate) on_refresh: Option<Rc<dyn Fn(&mut Window, &mut App)>>,
    #[cfg_attr(not(target_os = "ios"), allow(dead_code))]
    pub(crate) refreshing: bool,
    pub(crate) style: StyleRefinement,
    pub(crate) content: Content,
}

pub(crate) enum Content {
    Children(Vec<AnyElement>),
    /// An element that scrolls itself with the handle, such as a tracked `uniform_list`.
    Container(AnyElement),
}

impl NativeScroll {
    /// Scrolls sideways only.
    pub fn horizontal(mut self) -> Self {
        self.axes = ScrollAxes::HORIZONTAL;
        self
    }

    /// Scrolls both ways, locking each pan to the direction it starts in.
    pub fn both_axes(mut self) -> Self {
        self.axes = ScrollAxes::BOTH;
        self
    }

    /// iOS only: whether a tap on the status bar scrolls this back to the top. On for vertical
    /// scrolling; keep it on for one scroll view per screen, as UIKit asks.
    pub fn scrolls_to_top(mut self, scrolls: bool) -> Self {
        self.scrolls_to_top = Some(scrolls);
        self
    }

    /// iOS only: pulling the content down past its top refreshes it, with a `UIRefreshControl`
    /// spinning above it, as Mail's inbox does. `handler` runs a turn after the pull; start the
    /// work there and pass [`Self::refreshing`] true until it is done. The spinner stops the first
    /// frame after `handler` runs in which `refreshing` is false. Ignored on the other platforms,
    /// which have no pull to refresh: give the same action a Refresh command or button there.
    pub fn on_refresh(mut self, handler: impl Fn(&mut Window, &mut App) + 'static) -> Self {
        self.on_refresh = Some(Rc::new(handler));
        self
    }

    /// iOS only: whether the content is being refreshed. True shows the refresh spinner whether
    /// or not a pull started it; false hides it with UIKit's own motion. Needs
    /// [`Self::on_refresh`]; ignored elsewhere.
    pub fn refreshing(mut self, refreshing: bool) -> Self {
        self.refreshing = refreshing;
        self
    }

    /// Scrolls `container`, an element that already scrolls with this handle (a `uniform_list`
    /// tracking it, say), in place of children. It pads itself; nothing is added around it.
    pub fn container(mut self, container: impl IntoElement) -> Self {
        self.content = Content::Container(container.into_any_element());
        self
    }

    #[cfg_attr(not(target_os = "ios"), allow(dead_code))]
    pub(crate) fn scrolls_to_top_or_default(&self) -> bool {
        self.scrolls_to_top.unwrap_or(self.axes.vertical)
    }
}

impl ParentElement for NativeScroll {
    fn extend(&mut self, elements: impl IntoIterator<Item = AnyElement>) {
        match &mut self.content {
            Content::Children(children) => children.extend(elements),
            Content::Container(_) => {
                self.content = Content::Children(elements.into_iter().collect());
            }
        }
    }
}

impl Styled for NativeScroll {
    fn style(&mut self) -> &mut StyleRefinement {
        &mut self.style
    }
}

/// The scrolling div for children: overflow along the scroll axes, tracked by the handle. Sideways
/// it lays its children out in a row, so they keep their own widths.
pub(crate) fn scrolling_div(handle: &ScrollHandle, axes: ScrollAxes) -> gpui::Stateful<gpui::Div> {
    let scroller = div().id("scroll").size_full().track_scroll(handle);
    match (axes.vertical, axes.horizontal) {
        (true, true) => scroller.overflow_scroll(),
        (false, true) => scroller.overflow_x_scroll().flex(),
        _ => scroller.overflow_y_scroll(),
    }
}

#[cfg(not(target_os = "ios"))]
impl gpui::IntoElement for NativeScroll {
    type Element = gpui::Stateful<gpui::Div>;

    fn into_element(self) -> Self::Element {
        let mut bars = super::native_scroll_bars("bars");
        if self.axes.vertical {
            bars = bars.vertical(&self.handle);
        }
        if self.axes.horizontal {
            bars = bars.horizontal(&self.handle);
        }
        let body = match self.content {
            Content::Children(children) => scrolling_div(&self.handle, self.axes)
                .children(children)
                .into_any_element(),
            Content::Container(container) => container,
        };
        let mut root = div().id(self.id);
        *Styled::style(&mut root) = self.style;
        root.relative()
            .child(body)
            .child(div().absolute().inset_0().child(bars))
            .into_element()
    }
}
