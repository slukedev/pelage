//! The few symbols the controls themselves need, drawn here so they never wait on an icon theme.
//! Each is a 16 px monochrome shape tinted at paint time; other symbols come from `icons`.

use std::sync::Arc;

use gpui::{
    App, Bounds, Element, ElementId, GlobalElementId, Hsla, InspectorElementId, IntoElement,
    LayoutId, Pixels, SharedString, Style, TransformationMatrix, Window, size,
};

#[derive(Copy, Clone, PartialEq, Eq, Hash, Debug)]
pub(crate) enum Glyph {
    Check,
    Dash,
    Close,
    Minimize,
    Maximize,
    Restore,
    PanDown,
    PanUp,
    PanStart,
    PanEnd,
    Add,
    Remove,
    Search,
    Clear,
    Menu,
    Reveal,
    Conceal,
    Calendar,
    Edit,
    ExpanderArrow,
    More,
    Sun,
    Flag,
    Tag,
    Inbox,
}

macro_rules! svg {
    ($($body:literal)+) => {
        concat!(
            r#"<svg xmlns="http://www.w3.org/2000/svg" width="16" height="16" viewBox="0 0 16 16">"#,
            $($body,)+
            "</svg>"
        )
    };
}

impl Glyph {
    fn source(self) -> (&'static str, &'static str) {
        match self {
            Glyph::Check => (
                "ng-glyph:check",
                svg!(
                    r#"<path transform="translate(1 1)" d="M13.145 2.9a1.25 1.25 0 0 0-1.766.092l-5.68 6.305-2.881-2.909a1.25 1.25 0 0 0-1.766 1.77l4.743 4.768 7.442-8.262a1.25 1.25 0 0 0-.092-1.764z"/>"#
                ),
            ),
            Glyph::Dash => (
                "ng-glyph:dash",
                svg!(r#"<rect x="2" y="6" width="12" height="4" rx="2"/>"#),
            ),
            Glyph::Close => (
                "ng-glyph:close",
                svg!(
                    r#"<path d="M4.4 3 8 6.6 11.6 3 13 4.4 9.4 8l3.6 3.6-1.4 1.4L8 9.4 4.4 13 3 11.6 6.6 8 3 4.4z"/>"#
                ),
            ),
            Glyph::Minimize => (
                "ng-glyph:minimize",
                svg!(r#"<rect x="3" y="11" width="10" height="2" rx="1"/>"#),
            ),
            Glyph::Maximize => (
                "ng-glyph:maximize",
                svg!(
                    r#"<path fill-rule="evenodd" d="M5 3h6a2 2 0 0 1 2 2v6a2 2 0 0 1-2 2H5a2 2 0 0 1-2-2V5a2 2 0 0 1 2-2zm0 2v6h6V5z"/>"#
                ),
            ),
            Glyph::Restore => (
                "ng-glyph:restore",
                svg!(
                    r#"<path fill-rule="evenodd" d="M6 5h5a1 1 0 0 1 1 1v5a1 1 0 0 1-1 1H6a1 1 0 0 1-1-1V6a1 1 0 0 1 1-1zm1 2v3h3V7z"/>"#
                ),
            ),
            Glyph::PanDown => (
                "ng-glyph:pan-down",
                svg!(
                    r#"<path d="M3.3 5.3a1 1 0 0 1 1.4 0L8 8.6l3.3-3.3a1 1 0 1 1 1.4 1.4l-4 4a1 1 0 0 1-1.4 0l-4-4a1 1 0 0 1 0-1.4z"/>"#
                ),
            ),
            Glyph::PanUp => (
                "ng-glyph:pan-up",
                svg!(
                    r#"<path d="M12.7 10.7a1 1 0 0 1-1.4 0L8 7.4l-3.3 3.3a1 1 0 1 1-1.4-1.4l4-4a1 1 0 0 1 1.4 0l4 4a1 1 0 0 1 0 1.4z"/>"#
                ),
            ),
            Glyph::PanStart => (
                "ng-glyph:pan-start",
                svg!(
                    r#"<path d="M10.7 3.3a1 1 0 0 1 0 1.4L7.4 8l3.3 3.3a1 1 0 1 1-1.4 1.4l-4-4a1 1 0 0 1 0-1.4l4-4a1 1 0 0 1 1.4 0z"/>"#
                ),
            ),
            Glyph::PanEnd => (
                "ng-glyph:pan-end",
                svg!(
                    r#"<path d="M5.3 12.7a1 1 0 0 1 0-1.4L8.6 8 5.3 4.7a1 1 0 0 1 1.4-1.4l4 4a1 1 0 0 1 0 1.4l-4 4a1 1 0 0 1-1.4 0z"/>"#
                ),
            ),
            Glyph::Add => (
                "ng-glyph:add",
                svg!(r#"<path d="M7 2h2v5h5v2H9v5H7V9H2V7h5z"/>"#),
            ),
            Glyph::Remove => (
                "ng-glyph:remove",
                svg!(r#"<rect x="2" y="7" width="12" height="2"/>"#),
            ),
            Glyph::Search => (
                "ng-glyph:search",
                svg!(
                    r#"<path fill-rule="evenodd" d="M6.5 1a5.5 5.5 0 0 1 4.383 8.823l3.4 3.4-1.06 1.06-3.4-3.4A5.5 5.5 0 1 1 6.5 1zm0 2a3.5 3.5 0 1 0 0 7 3.5 3.5 0 0 0 0-7z"/>"#
                ),
            ),
            Glyph::Clear => (
                "ng-glyph:clear",
                svg!(
                    r#"<path fill-rule="evenodd" d="M8 1a7 7 0 1 1 0 14A7 7 0 0 1 8 1zM5.4 4 4 5.4 6.6 8 4 10.6 5.4 12 8 9.4l2.6 2.6 1.4-1.4L9.4 8 12 5.4 10.6 4 8 6.6z"/>"#
                ),
            ),
            Glyph::Menu => (
                "ng-glyph:menu",
                svg!(r#"<path d="M1 2h14v2H1zm0 5h14v2H1zm0 5h14v2H1z"/>"#),
            ),
            Glyph::Reveal => (
                "ng-glyph:reveal",
                svg!(
                    r#"<path fill-rule="evenodd" d="M8 3c3.5 0 6.1 2.6 7 5-0.9 2.4-3.5 5-7 5S1.9 10.4 1 8c0.9-2.4 3.5-5 7-5zm0 2a3 3 0 1 0 0 6 3 3 0 0 0 0-6zm0 2a1 1 0 1 1 0 2 1 1 0 0 1 0-2z"/>"#
                ),
            ),
            Glyph::Conceal => (
                "ng-glyph:conceal",
                svg!(
                    r#"<path d="M2.7 1.3 14.7 13.3l-1.4 1.4-2.1-2.1A7.6 7.6 0 0 1 8 13c-3.5 0-6.1-2.6-7-5 .5-1.3 1.4-2.6 2.6-3.6L1.3 2.7zM5 5.8A6 6 0 0 0 3.2 8 5.6 5.6 0 0 0 8 11c.6 0 1.2-.1 1.7-.3L8.6 9.6A2 2 0 0 1 6.4 7.4zM8 3c3.5 0 6.1 2.6 7 5a7.6 7.6 0 0 1-1.9 2.8l-1.4-1.4c.4-.4.8-.9 1.1-1.4A5.6 5.6 0 0 0 8 5c-.3 0-.6 0-.9.1L5.5 3.5A7.7 7.7 0 0 1 8 3z"/>"#
                ),
            ),
            Glyph::Calendar => (
                "ng-glyph:calendar",
                svg!(
                    r#"<path fill-rule="evenodd" d="M4 1h2v1h4V1h2v1h1a2 2 0 0 1 2 2v9a2 2 0 0 1-2 2H3a2 2 0 0 1-2-2V4a2 2 0 0 1 2-2h1zM3 6v7h10V6z"/>"#
                ),
            ),
            Glyph::Edit => (
                "ng-glyph:edit",
                svg!(
                    r#"<path fill="none" stroke="black" stroke-width="2" stroke-linecap="round" stroke-linejoin="round" d="M2 13l1 1M2 11l3 3M10 3l3 3M2 14v-3l8.46-8.46a2.18 2.18 0 0 1 3.08 0 2.16 2.16 0 0 1-.08 3L5 14z"/>"#
                ),
            ),
            Glyph::ExpanderArrow => (
                "ng-glyph:expander-arrow",
                svg!(
                    r#"<path fill="none" stroke="black" stroke-width="2" stroke-linecap="round" stroke-linejoin="round" d="M3 10l5-5 5 5"/>"#
                ),
            ),
            Glyph::More => (
                "ng-glyph:more",
                svg!(
                    r#"<circle cx="8" cy="3" r="1.5"/><circle cx="8" cy="8" r="1.5"/><circle cx="8" cy="13" r="1.5"/>"#
                ),
            ),
            Glyph::Sun => (
                "ng-glyph:sun",
                svg!(
                    r#"<circle cx="8" cy="8" r="3"/><path fill="none" stroke="black" stroke-width="1.5" stroke-linecap="round" d="M8 1v1.5M8 13.5V15M1 8h1.5M13.5 8H15M3.05 3.05l1.06 1.06M11.89 11.89l1.06 1.06M3.05 12.95l1.06-1.06M11.89 4.11l1.06-1.06"/>"#
                ),
            ),
            Glyph::Flag => (
                "ng-glyph:flag",
                svg!(r#"<path d="M3 1h2v14H3zm3 1h8l-2 3.5L14 9H6z"/>"#),
            ),
            Glyph::Tag => (
                "ng-glyph:tag",
                svg!(
                    r#"<path fill="none" stroke="black" stroke-width="2" stroke-linejoin="round" d="M8.6 2H14v5.4L7.5 14 2 8.5z"/><circle cx="11" cy="5" r="1.25"/>"#
                ),
            ),
            Glyph::Inbox => (
                "ng-glyph:inbox",
                svg!(
                    r#"<path fill="none" stroke="black" stroke-width="2" stroke-linejoin="round" d="M2 8.5 3.7 3h8.6L14 8.5V13H2zm0 0h3.5a2.5 2.5 0 0 0 5 0H14"/>"#
                ),
            ),
        }
    }
}

/// A monochrome 16 px shape filling `side` square, in `color`.
pub(crate) fn glyph(glyph: Glyph, side: Pixels, color: Hsla) -> Shape {
    let (path, data) = glyph.source();
    Shape {
        path: SharedString::new_static(path),
        data: Data::Static(data.as_bytes()),
        side,
        color,
        turns: 0.,
    }
}

/// An icon-theme SVG already in memory, keyed by its file path.
pub(crate) fn themed(path: SharedString, data: Arc<[u8]>, side: Pixels, color: Hsla) -> Shape {
    Shape {
        path,
        data: Data::Shared(data),
        side,
        color,
        turns: 0.,
    }
}

enum Data {
    Static(&'static [u8]),
    Shared(Arc<[u8]>),
}

pub(crate) struct Shape {
    path: SharedString,
    data: Data,
    side: Pixels,
    color: Hsla,
    turns: f32,
}

impl Shape {
    /// Turned clockwise about its centre by `turns` of a full circle, as `-gtk-icon-transform`.
    pub fn rotated(mut self, turns: f32) -> Self {
        self.turns = turns;
        self
    }
}

impl Element for Shape {
    type RequestLayoutState = ();
    type PrepaintState = ();

    fn id(&self) -> Option<ElementId> {
        None
    }

    fn source_location(&self) -> Option<&'static std::panic::Location<'static>> {
        None
    }

    fn request_layout(
        &mut self,
        _: Option<&GlobalElementId>,
        _: Option<&InspectorElementId>,
        window: &mut Window,
        cx: &mut App,
    ) -> (LayoutId, ()) {
        let style = Style {
            size: size(self.side.into(), self.side.into()),
            flex_shrink: 0.,
            ..Style::default()
        };
        (window.request_layout(style, [], cx), ())
    }

    fn prepaint(
        &mut self,
        _: Option<&GlobalElementId>,
        _: Option<&InspectorElementId>,
        _: Bounds<Pixels>,
        _: &mut (),
        _: &mut Window,
        _: &mut App,
    ) {
    }

    fn paint(
        &mut self,
        _: Option<&GlobalElementId>,
        _: Option<&InspectorElementId>,
        bounds: Bounds<Pixels>,
        _: &mut (),
        _: &mut (),
        window: &mut Window,
        cx: &mut App,
    ) {
        let data = match &self.data {
            Data::Static(bytes) => *bytes,
            Data::Shared(bytes) => bytes,
        };
        let transform = if self.turns == 0. {
            TransformationMatrix::unit()
        } else {
            let (center, scale) = (bounds.center(), window.scale_factor());
            TransformationMatrix::unit()
                .translate(center.scale(scale))
                .rotate(gpui::radians(self.turns * std::f32::consts::TAU))
                .translate(center.scale(-scale))
        };
        if let Err(error) = window.paint_svg(
            bounds,
            self.path.clone(),
            Some(data),
            transform,
            self.color,
            cx,
        ) {
            log::debug!("could not draw {}: {error}", self.path);
        }
    }
}

impl IntoElement for Shape {
    type Element = Self;

    fn into_element(self) -> Self {
        self
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn every_glyph_has_its_own_cache_key() {
        let all = [
            Glyph::Check,
            Glyph::Dash,
            Glyph::Close,
            Glyph::Minimize,
            Glyph::Maximize,
            Glyph::Restore,
            Glyph::PanDown,
            Glyph::PanUp,
            Glyph::PanStart,
            Glyph::PanEnd,
            Glyph::Add,
            Glyph::Remove,
            Glyph::Search,
            Glyph::Clear,
            Glyph::Menu,
            Glyph::Reveal,
            Glyph::Conceal,
            Glyph::Calendar,
            Glyph::Edit,
            Glyph::ExpanderArrow,
            Glyph::More,
            Glyph::Sun,
            Glyph::Flag,
            Glyph::Tag,
            Glyph::Inbox,
        ];
        let mut keys: Vec<_> = all.iter().map(|g| g.source().0).collect();
        keys.sort_unstable();
        keys.dedup();
        assert_eq!(keys.len(), all.len());
        for glyph in all {
            assert!(glyph.source().1.starts_with("<svg"));
        }
    }
}
