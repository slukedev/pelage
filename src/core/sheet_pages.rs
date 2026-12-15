//! The pages pushed inside a sheet that GPUI draws (macOS, Windows, Linux and Android): the top
//! page, and while a push or pop runs, the page it covers or uncovers too, moved as the
//! platform moves pages. iOS pushes a `UINavigationController` instead (`ios::sheet`).

#![cfg_attr(target_os = "ios", allow(dead_code))]

use gpui::{AnyElement, AnyView, Hsla, IntoElement, ParentElement, Styled, Window, div, relative};

use crate::controls::sheet::{PageOp, SheetHandle};
use crate::core::motion::{Easing, animate_frame};

/// How far a back gesture's preview shifts the top page, as a share of the width.
const PEEK_SHIFT: f32 = 0.1;

/// How a platform moves one page over another.
#[derive(Clone, Copy, Debug, PartialEq)]
pub(crate) enum PageStyle {
    /// The new page slides across the whole width over the old one, which moves back by
    /// `under` of the width and dims by `dim` (UIKit's push, `AdwNavigationView`'s slide).
    #[cfg_attr(any(target_os = "windows", target_os = "android"), allow(dead_code))]
    Cover { under: f32, dim: f32 },
    /// Both pages move `distance` px and cross through a fade (Material's shared axis X, a
    /// WinUI Frame's slide).
    #[cfg_attr(
        not(any(target_os = "windows", target_os = "android")),
        allow(dead_code)
    )]
    Axis { distance: f32 },
}

/// The sheet's pages over `root`, laid out at the top page's height, or filling a sheet of fixed
/// height. `surface` fills each page,
/// so a page sliding over another hides it. `peek`, 0 to 1, is a back gesture's progress: the
/// top page shifts toward the edge and dims a little over the page it would uncover, as
/// Android's predictive back previews an in-app pop.
pub(crate) fn page_stack(
    handle: &SheetHandle,
    root: AnyView,
    style: PageStyle,
    easing: Easing,
    surface: Hsla,
    peek: f32,
    window: &Window,
) -> AnyElement {
    handle.set_page_easing(easing);
    let current = handle
        .top_page()
        .and_then(|entry| entry.view)
        .unwrap_or_else(|| root.clone());
    let Some(moving) = handle.page_move() else {
        if peek > 0. && handle.depth() > 0 {
            let under = under_top(handle).unwrap_or(root);
            return div()
                .relative()
                .size_full()
                .overflow_hidden()
                .child(
                    div()
                        .size_full()
                        .bg(surface)
                        .child(under)
                        .absolute()
                        .top_0()
                        .left_0(),
                )
                .child(
                    div()
                        .relative()
                        .size_full()
                        .bg(surface)
                        .left(relative(PEEK_SHIFT * peek))
                        .opacity(1. - 0.2 * peek)
                        .child(current),
                )
                .into_any_element();
        }
        return div().size_full().child(current).into_any_element();
    };
    let frame = animate_frame(window, &moving.animation);
    let t = frame.progress.clamp(0., 1.2);
    let fade = frame.crossfade;
    let other = match moving.op {
        // The page now under the new top one.
        PageOp::Push => under_top(handle).unwrap_or(root),
        PageOp::Pop => match moving.leaving {
            Some(view) => view,
            None => return div().size_full().child(current).into_any_element(),
        },
    };
    let layer = |view: AnyView| div().size_full().bg(surface).child(view);
    let reduced = fade < 1.;
    if reduced {
        // Reduce Motion: the new page fades in where it rests, over the old one.
        return div()
            .relative()
            .size_full()
            .overflow_hidden()
            .child(layer(other).absolute().top_0().left_0().opacity(1. - fade))
            .child(layer(current).relative().opacity(fade))
            .into_any_element();
    }
    let (current_x, current_opacity, other_x, other_opacity, dim) = placement(style, moving.op, t);
    let dimmer = |amount: f32| {
        (amount > 0.).then(|| div().absolute().inset_0().bg(gpui::black().opacity(amount)))
    };
    let stack = div().relative().size_full().overflow_hidden();
    match moving.op {
        // The new page comes in over the old.
        PageOp::Push => stack
            .child(
                layer(other)
                    .absolute()
                    .top_0()
                    .left(relative(other_x))
                    .opacity(other_opacity),
            )
            .children(dimmer(dim))
            .child(
                layer(current)
                    .relative()
                    .left(relative(current_x))
                    .opacity(current_opacity),
            ),
        // The old page leaves over the one it uncovers.
        PageOp::Pop => stack
            .child(
                layer(current)
                    .relative()
                    .left(relative(current_x))
                    .opacity(current_opacity),
            )
            .children(dimmer(dim))
            .child(
                layer(other)
                    .absolute()
                    .top_0()
                    .left(relative(other_x))
                    .opacity(other_opacity),
            ),
    }
    .into_any_element()
}

/// The view under the top page: the page below it, or the root's when one page is pushed.
fn under_top(handle: &SheetHandle) -> Option<AnyView> {
    let pages = handle.pages();
    match pages.len() {
        0 | 1 => None,
        n => pages[n - 2].view.clone(),
    }
}

/// Where each page sits at progress `t`: the current page's offset (a fraction of the width)
/// and opacity, the other page's, and how dark the page underneath is.
fn placement(style: PageStyle, op: PageOp, t: f32) -> (f32, f32, f32, f32, f32) {
    match (style, op) {
        (PageStyle::Cover { under, dim }, PageOp::Push) => {
            (1. - t, 1., -under * t, 1., dim * t.min(1.))
        }
        (PageStyle::Cover { under, dim }, PageOp::Pop) => {
            (-under * (1. - t), 1., t, 1., dim * (1. - t).max(0.))
        }
        (PageStyle::Axis { distance }, op) => {
            // A fraction of a typical sheet's width: the move is short either way.
            let shift = distance / 400.;
            let (enter, leave) = match op {
                PageOp::Push => (1., -1.),
                PageOp::Pop => (-1., 1.),
            };
            let out = 1. - (t / 0.35).min(1.);
            let into = ((t - 0.35) / 0.65).clamp(0., 1.);
            (enter * shift * (1. - t), into, leave * shift * t, out, 0.)
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_cover_push_ends_with_the_new_page_in_place() {
        let style = PageStyle::Cover {
            under: 0.3,
            dim: 0.1,
        };
        let (x, opacity, under, _, dim) = placement(style, PageOp::Push, 1.);
        assert_eq!((x, opacity), (0., 1.));
        assert!((under + 0.3).abs() < 1e-6);
        assert!((dim - 0.1).abs() < 1e-6);
        let (x, _, leaving, _, dim) = placement(style, PageOp::Pop, 1.);
        assert_eq!((x, leaving, dim), (0., 1., 0.));
    }

    #[test]
    fn the_shared_axis_crosses_through_a_fade() {
        let style = PageStyle::Axis { distance: 30. };
        let (_, into, _, out, _) = placement(style, PageOp::Push, 0.3);
        assert_eq!(into, 0.);
        assert!(out > 0.);
        let (x, into, _, out, _) = placement(style, PageOp::Push, 1.);
        assert_eq!((x, into, out), (0., 1., 0.));
    }
}
