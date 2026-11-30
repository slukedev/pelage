//! Where scrolled content sits when a platform scroll view owns the scrolling: the mapping between
//! its content offset (UIKit's `contentOffset`, which runs past the edges while the content
//! rubber-bands) and GPUI's clamped `ScrollHandle` offset plus the overscroll drawn on top of it.

use gpui::{Axis, Edges, Point, Size, point, size};

/// The directions a scroll view moves its content in.
#[derive(Copy, Clone, PartialEq, Eq, Debug)]
pub struct ScrollAxes {
    pub vertical: bool,
    pub horizontal: bool,
}

impl ScrollAxes {
    pub const VERTICAL: Self = Self {
        vertical: true,
        horizontal: false,
    };
    pub const HORIZONTAL: Self = Self {
        vertical: false,
        horizontal: true,
    };
    pub const BOTH: Self = Self {
        vertical: true,
        horizontal: true,
    };

    pub fn allows(self, axis: Axis) -> bool {
        match axis {
            Axis::Vertical => self.vertical,
            Axis::Horizontal => self.horizontal,
        }
    }
}

impl Default for ScrollAxes {
    fn default() -> Self {
        Self::VERTICAL
    }
}

/// The content size a platform scroll view needs so that its offsets cover exactly GPUI's range.
/// `scrollable` is GPUI's maximum scroll distance per axis; GPUI's content already includes the
/// `insets` as padding, which the platform adds back on its own. An axis that does not scroll gets
/// the visible width or height, so the platform finds nothing to scroll there.
pub fn content_size(
    viewport: Size<f64>,
    scrollable: Point<f64>,
    insets: Edges<f64>,
    axes: ScrollAxes,
) -> Size<f64> {
    let along = |allowed: bool, extent: f64, distance: f64, leading: f64, trailing: f64| {
        let visible = (extent - leading - trailing).max(0.);
        if allowed {
            (extent + distance.max(0.) - leading - trailing).max(0.)
        } else {
            visible
        }
    };
    size(
        along(
            axes.horizontal,
            viewport.width,
            scrollable.x,
            insets.left,
            insets.right,
        ),
        along(
            axes.vertical,
            viewport.height,
            scrollable.y,
            insets.top,
            insets.bottom,
        ),
    )
}

/// Where GPUI draws content the platform has scrolled to `content_offset`.
#[derive(Copy, Clone, PartialEq, Debug)]
pub struct Placement {
    /// For `ScrollHandle::set_offset`: zero at rest, negative as content moves up or left.
    pub offset: Point<f64>,
    /// How far past an edge the content is pulled, as a translation of the whole content: positive
    /// past the top or leading edge, negative past the bottom or trailing edge.
    pub overscroll: Point<f64>,
}

/// Splits the platform's offset into the part GPUI scrolls and the rubber band past an edge.
pub fn place(content_offset: Point<f64>, insets: Edges<f64>, scrollable: Point<f64>) -> Placement {
    let split = |offset: f64, leading: f64, max: f64| {
        let travelled = offset + leading;
        let clamped = travelled.clamp(0., max.max(0.));
        (-clamped, clamped - travelled)
    };
    let (x, overscroll_x) = split(content_offset.x, insets.left, scrollable.x);
    let (y, overscroll_y) = split(content_offset.y, insets.top, scrollable.y);
    Placement {
        offset: point(x, y),
        overscroll: point(overscroll_x, overscroll_y),
    }
}

/// The platform offset that shows what GPUI shows at `offset`: the inverse of [`place`] at rest.
pub fn content_offset(offset: Point<f64>, insets: Edges<f64>) -> Point<f64> {
    point(-offset.x - insets.left, -offset.y - insets.top)
}

/// The bottom content inset that keeps content clear of the keyboard: the part of the scroll view
/// it covers beyond the safe area the platform already insets by.
pub fn keyboard_inset(view_bottom: f64, visible_bottom: f64, safe_area_bottom: f64) -> f64 {
    ((view_bottom - visible_bottom) - safe_area_bottom).max(0.)
}

/// The axis a pan moves along: vertical unless it went further sideways.
pub fn pan_axis(translation: Point<f64>) -> Axis {
    if translation.x.abs() > translation.y.abs() {
        Axis::Horizontal
    } else {
        Axis::Vertical
    }
}

/// A scroll view under a touch: how deeply it is nested and which ways it moves.
#[derive(Copy, Clone, PartialEq, Eq, Debug)]
pub struct Candidate {
    pub depth: usize,
    pub axes: ScrollAxes,
}

/// Which of the scroll views under a touch takes a pan along `axis`: the innermost that moves
/// that way, so a horizontal row inside a vertical page takes sideways pans and the page the rest.
pub fn pan_owner(candidates: &[Candidate], axis: Axis) -> Option<usize> {
    candidates
        .iter()
        .enumerate()
        .filter(|(_, candidate)| candidate.axes.allows(axis))
        .max_by_key(|(_, candidate)| candidate.depth)
        .map(|(index, _)| index)
}

#[cfg(test)]
mod tests {
    use super::*;

    fn edges(top: f64, bottom: f64) -> Edges<f64> {
        Edges {
            top,
            right: 0.,
            bottom,
            left: 0.,
        }
    }

    #[test]
    fn the_platform_scrolls_exactly_as_far_as_gpui_can() {
        let viewport = size(402., 874.);
        let insets = edges(62., 34.);
        let scrollable = point(0., 1200.);
        let content = content_size(viewport, scrollable, insets, ScrollAxes::VERTICAL);
        let farthest = content.height + insets.bottom - viewport.height;
        let at_end = place(point(0., farthest), insets, scrollable);
        assert_eq!(at_end.offset, point(0., -1200.));
        assert_eq!(at_end.overscroll, point(0., 0.));
        let at_rest = place(point(0., -insets.top), insets, scrollable);
        assert_eq!(at_rest.offset, point(0., 0.));
        assert_eq!(at_rest.overscroll, point(0., 0.));
    }

    #[test]
    fn an_axis_that_does_not_scroll_offers_nothing_to_scroll() {
        let content = content_size(
            size(400., 300.),
            point(80., 500.),
            edges(20., 10.),
            ScrollAxes::VERTICAL,
        );
        assert_eq!(content.width, 400.);
        assert_eq!(content.height, 770.);
    }

    #[test]
    fn pulling_past_either_edge_becomes_overscroll_not_offset() {
        let insets = edges(62., 0.);
        let past_top = place(point(0., -62. - 40.), insets, point(0., 500.));
        assert_eq!(past_top.offset.y, 0.);
        assert_eq!(past_top.overscroll.y, 40.);
        let past_bottom = place(point(0., 500. - 62. + 25.), insets, point(0., 500.));
        assert_eq!(past_bottom.offset.y, -500.);
        assert_eq!(past_bottom.overscroll.y, -25.);
    }

    #[test]
    fn content_shorter_than_the_view_still_rubber_bands_from_rest() {
        let pulled_up = place(point(0., 30.), Edges::default(), point(0., 0.));
        assert_eq!(pulled_up.offset.y, 0.);
        assert_eq!(pulled_up.overscroll.y, -30.);
    }

    #[test]
    fn a_gpui_offset_maps_back_to_the_platform_offset_that_shows_it() {
        let insets = Edges {
            top: 62.,
            right: 0.,
            bottom: 34.,
            left: 16.,
        };
        let offset = point(-40., -310.);
        let there = place(content_offset(offset, insets), insets, point(100., 900.));
        assert_eq!(there.offset, offset);
        assert_eq!(there.overscroll, point(0., 0.));
    }

    #[test]
    fn the_keyboard_insets_only_what_the_safe_area_does_not() {
        assert_eq!(keyboard_inset(874., 874. - 34., 34.), 0.);
        assert_eq!(keyboard_inset(874., 874. - 336., 34.), 302.);
        assert_eq!(keyboard_inset(500., 538., 0.), 0.);
    }

    #[test]
    fn a_pan_follows_the_way_it_moved_most() {
        assert_eq!(pan_axis(point(3., -12.)), Axis::Vertical);
        assert_eq!(pan_axis(point(-14., 9.)), Axis::Horizontal);
        assert_eq!(pan_axis(point(10., 10.)), Axis::Vertical);
    }

    #[test]
    fn the_innermost_scroll_view_that_moves_that_way_takes_the_pan() {
        let page = Candidate {
            depth: 0,
            axes: ScrollAxes::VERTICAL,
        };
        let row = Candidate {
            depth: 1,
            axes: ScrollAxes::HORIZONTAL,
        };
        let grid = Candidate {
            depth: 2,
            axes: ScrollAxes::BOTH,
        };
        assert_eq!(pan_owner(&[page, row], Axis::Horizontal), Some(1));
        assert_eq!(pan_owner(&[page, row], Axis::Vertical), Some(0));
        assert_eq!(pan_owner(&[row, page, grid], Axis::Vertical), Some(2));
        assert_eq!(pan_owner(&[row], Axis::Vertical), None);
    }
}
