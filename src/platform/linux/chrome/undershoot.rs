//! `AdwToolbarView`'s flat top bar casts nothing until content scrolls under it; then the
//! undershoot shows: a 1 px line of the pane's shade at 75%, fading out over 4 px below it.

use std::cell::RefCell;

use gpui::{
    AnyElement, Bounds, Hsla, IntoElement, Pixels, Styled, Window, WindowId, canvas, fill,
    linear_color_stop, linear_gradient, point, px, size,
};

use crate::platform::linux::style::Palette;

#[derive(Copy, Clone, Debug, PartialEq)]
pub(crate) enum Pane {
    Content,
    Sidebar,
}

thread_local! {
    static SCROLLED: RefCell<Vec<(WindowId, Bounds<Pixels>, Pane)>> = const { RefCell::new(Vec::new()) };
}

/// Forgets last frame's scrolled views; the root calls it before its children render.
pub(crate) fn begin_frame(window: WindowId) {
    SCROLLED.with(|s| s.borrow_mut().retain(|(w, _, _)| *w != window));
}

/// A scroll view whose content is scrolled down, from its prepaint.
pub(crate) fn scrolled(window: &Window, viewport: Bounds<Pixels>, pane: Pane) {
    let id = window.window_handle().window_id();
    SCROLLED.with(|s| s.borrow_mut().push((id, viewport, pane)));
}

/// The stretches of a bar's bottom edge `bar` that scrolled views touch, clipped to it.
fn spans(bar: Bounds<Pixels>, views: &[(Bounds<Pixels>, Pane)]) -> Vec<(Pixels, Pixels, Pane)> {
    views
        .iter()
        .filter(|(view, _)| (view.top() - bar.top()).abs() < px(1.5))
        .filter_map(|(view, pane)| {
            let (from, to) = (view.left().max(bar.left()), view.right().min(bar.right()));
            (to > from).then_some((from, to, *pane))
        })
        .collect()
}

/// Laid over the top of the panes, under any overlay; paints only where a view is scrolled.
pub(crate) fn undershoot(palette: &Palette) -> AnyElement {
    let shade = |pane: Pane| -> Hsla {
        if palette.high_contrast {
            return palette.border();
        }
        let shade = match pane {
            Pane::Content => palette.shade,
            Pane::Sidebar => palette.sidebar_shade,
        };
        shade.opacity(0.75)
    };
    let (content, sidebar) = (shade(Pane::Content), shade(Pane::Sidebar));
    canvas(
        |_, _, _| {},
        move |bounds, _, window, _| {
            let id = window.window_handle().window_id();
            let views: Vec<_> = SCROLLED.with(|s| {
                s.borrow()
                    .iter()
                    .filter(|(w, _, _)| *w == id)
                    .map(|(_, view, pane)| (*view, *pane))
                    .collect()
            });
            for (from, to, pane) in spans(bounds, &views) {
                let color = if pane == Pane::Sidebar {
                    sidebar
                } else {
                    content
                };
                let at = point(from, bounds.top());
                window.paint_quad(fill(Bounds::new(at, size(to - from, px(1.))), color));
                window.paint_quad(fill(
                    Bounds::new(at, size(to - from, px(4.))),
                    linear_gradient(
                        180.,
                        linear_color_stop(color, 0.),
                        linear_color_stop(color.opacity(0.), 1.),
                    ),
                ));
            }
        },
    )
    .absolute()
    .top_0()
    .left_0()
    .right_0()
    .h(px(4.))
    .into_any_element()
}

#[cfg(test)]
mod tests {
    use super::*;

    fn rect(x: f32, y: f32, w: f32, h: f32) -> Bounds<Pixels> {
        Bounds::new(point(px(x), px(y)), size(px(w), px(h)))
    }

    #[test]
    fn only_views_scrolled_under_the_bar_cast_it_and_only_across_their_width() {
        let bar = rect(0., 47., 800., 4.);
        let views = [
            (rect(240., 47., 600., 400.), Pane::Content),
            (rect(0., 47., 240., 400.), Pane::Sidebar),
            (rect(300., 200., 200., 100.), Pane::Content),
        ];
        assert_eq!(
            spans(bar, &views),
            [
                (px(240.), px(800.), Pane::Content),
                (px(0.), px(240.), Pane::Sidebar),
            ]
        );
        assert!(spans(bar, &[]).is_empty());
    }
}
