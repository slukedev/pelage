//! Where a form row's control goes in its cell, as Settings places a row's value: trailing at
//! the cell's layout margin beside the title, across the row when there is no title, and under
//! the title, leading, at accessibility text sizes. Compiled everywhere so its tests run on any
//! host.

/// The gap Settings keeps between a stacked title and the value under it.
pub(crate) const STACK_GAP: f64 = 4.;
/// The least a control keeps between itself and its cell's top and bottom.
pub(crate) const ROW_PADDING: f64 = 4.;
/// The least room a trailing control is offered, however long the title.
const MIN_ROOM: f64 = 80.;
/// The gap UIKit keeps between a row's title and its trailing value.
const TITLE_GAP: f64 = 16.;

#[derive(Copy, Clone, PartialEq, Eq, Hash, Debug)]
pub(crate) enum Placement {
    /// Beside the title, at the trailing margin.
    Trailing,
    /// Across the row between its margins: a row without a title.
    Whole,
    /// Under the title, at the leading margin.
    Stacked,
}

pub(crate) fn placement(titled: bool, accessibility_size: bool) -> Placement {
    match (titled, accessibility_size) {
        (false, _) => Placement::Whole,
        (true, true) => Placement::Stacked,
        (true, false) => Placement::Trailing,
    }
}

/// A cell's directional layout margins, in points.
#[derive(Copy, Clone, PartialEq, Debug, Default)]
pub(crate) struct Margins {
    pub top: f64,
    pub leading: f64,
    pub bottom: f64,
    pub trailing: f64,
}

#[derive(Copy, Clone, PartialEq, Debug, Default)]
pub(crate) struct Frame {
    pub x: f64,
    pub y: f64,
    pub width: f64,
    pub height: f64,
}

/// The width a control may take: what the row leaves beside its title, or the row's width
/// between its margins.
pub(crate) fn room(placement: Placement, inside: f64, title_width: f64) -> f64 {
    match placement {
        Placement::Trailing => (inside - title_width - TITLE_GAP).max(MIN_ROOM.min(inside)),
        Placement::Whole | Placement::Stacked => inside,
    }
    .max(0.)
}

/// How far a stacked row's text keeps from its bottom, so the control fits under it.
pub(crate) fn stacked_bottom(text_bottom: f64, control_height: f64) -> f64 {
    text_bottom + STACK_GAP + control_height
}

/// The control's frame in a cell's content view of `width` by `height`, with `text_bottom` the
/// margin under the title when stacked. Right to left mirrors it.
pub(crate) fn control_frame(
    placement: Placement,
    (width, height): (f64, f64),
    margins: Margins,
    (control_width, control_height): (f64, f64),
    text_bottom: f64,
    right_to_left: bool,
) -> Frame {
    let inside = (width - margins.leading - margins.trailing).max(0.);
    let centered = ((height - control_height) / 2.).max(0.);
    let (leading, y, frame_width) = match placement {
        Placement::Trailing => {
            let frame_width = control_width.min(inside);
            (
                width - margins.trailing - frame_width,
                centered,
                frame_width,
            )
        }
        Placement::Whole => (margins.leading, centered, inside),
        Placement::Stacked => (
            margins.leading,
            (height - text_bottom - control_height).max(0.),
            control_width.min(inside),
        ),
    };
    let x = if right_to_left {
        width - leading - frame_width
    } else {
        leading
    };
    Frame {
        x,
        y,
        width: frame_width,
        height: control_height,
    }
}

/// The least height a row needs for its control, beside or across it; a stacked row grows
/// through its text's margins instead.
pub(crate) fn row_height(placement: Placement, text_height: f64, control_height: f64) -> f64 {
    match placement {
        Placement::Stacked => text_height,
        Placement::Trailing | Placement::Whole => {
            text_height.max(control_height + 2. * ROW_PADDING)
        }
    }
}

/// The part of a cell GPUI draws a row's content through: the control's frame, which stays
/// clear of the card's rounded corners and its separator.
pub(crate) fn hole(frame: Frame, cell: (f64, f64)) -> [Frame; 4] {
    let (width, height) = cell;
    let right = (frame.x + frame.width).min(width);
    let bottom = (frame.y + frame.height).min(height);
    [
        Frame {
            x: 0.,
            y: 0.,
            width,
            height: frame.y.max(0.),
        },
        Frame {
            x: 0.,
            y: bottom,
            width,
            height: (height - bottom).max(0.),
        },
        Frame {
            x: 0.,
            y: frame.y,
            width: frame.x.max(0.),
            height: frame.height,
        },
        Frame {
            x: right,
            y: frame.y,
            width: (width - right).max(0.),
            height: frame.height,
        },
    ]
}

/// Whether hosted views laid over `bounds` (x, y, width, height) cover all of a control laid
/// over `extent`: a control that has anything outside them is drawn by GPUI as well.
pub(crate) fn covers(bounds: Option<(f64, f64, f64, f64)>, extent: (f64, f64, f64, f64)) -> bool {
    const SLACK: f64 = 1.;
    let (ex, ey, ew, eh) = extent;
    bounds.is_some_and(|(x, y, width, height)| {
        x <= ex + SLACK
            && y <= ey + SLACK
            && x + width >= ex + ew - SLACK
            && y + height >= ey + eh - SLACK
    })
}

/// `frame` on the display's pixel grid, so UIKit's fill and GPUI's meet without a seam.
pub(crate) fn snap(frame: Frame, scale: f64) -> Frame {
    if scale <= 0. {
        return frame;
    }
    let edge = |value: f64| (value * scale).round() / scale;
    let (x, y) = (edge(frame.x), edge(frame.y));
    Frame {
        x,
        y,
        width: edge(frame.x + frame.width) - x,
        height: edge(frame.y + frame.height) - y,
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    const MARGINS: Margins = Margins {
        top: 11.,
        leading: 16.,
        bottom: 11.,
        trailing: 16.,
    };

    #[test]
    fn a_titled_row_stacks_only_at_accessibility_sizes() {
        assert_eq!(placement(true, false), Placement::Trailing);
        assert_eq!(placement(true, true), Placement::Stacked);
    }

    #[test]
    fn a_row_without_a_title_spans_the_row_at_every_size() {
        assert_eq!(placement(false, false), Placement::Whole);
        assert_eq!(placement(false, true), Placement::Whole);
    }

    #[test]
    fn a_trailing_control_ends_at_the_trailing_margin_centered() {
        let frame = control_frame(
            Placement::Trailing,
            (370., 52.),
            MARGINS,
            (100., 32.),
            0.,
            false,
        );
        assert_eq!(
            frame,
            Frame {
                x: 254.,
                y: 10.,
                width: 100.,
                height: 32.
            }
        );
    }

    #[test]
    fn right_to_left_puts_a_trailing_control_at_the_left_margin() {
        let frame = control_frame(
            Placement::Trailing,
            (370., 52.),
            MARGINS,
            (100., 32.),
            0.,
            true,
        );
        assert_eq!(frame.x, 16.);
    }

    #[test]
    fn a_control_wider_than_the_row_is_held_inside_the_margins() {
        let frame = control_frame(
            Placement::Trailing,
            (370., 52.),
            MARGINS,
            (500., 44.),
            0.,
            false,
        );
        assert_eq!((frame.x, frame.width), (16., 338.));
    }

    #[test]
    fn a_whole_row_control_spans_between_the_margins() {
        let frame = control_frame(
            Placement::Whole,
            (370., 96.),
            MARGINS,
            (20., 88.),
            0.,
            false,
        );
        assert_eq!((frame.x, frame.y, frame.width), (16., 4., 338.));
    }

    #[test]
    fn a_stacked_control_sits_leading_above_the_text_margin() {
        let bottom = 11.;
        let frame = control_frame(
            Placement::Stacked,
            (370., 120.),
            MARGINS,
            (120., 44.),
            bottom,
            false,
        );
        assert_eq!((frame.x, frame.y), (16., 65.));
    }

    #[test]
    fn a_stacked_row_reserves_the_gap_and_the_control_under_its_text() {
        assert_eq!(stacked_bottom(11., 44.), 11. + STACK_GAP + 44.);
    }

    #[test]
    fn the_room_beside_a_title_leaves_the_title_and_its_gap() {
        assert_eq!(room(Placement::Trailing, 338., 100.), 222.);
    }

    #[test]
    fn a_long_title_still_leaves_a_control_some_room() {
        assert_eq!(room(Placement::Trailing, 338., 330.), MIN_ROOM);
    }

    #[test]
    fn a_stacked_control_has_the_whole_row() {
        assert_eq!(room(Placement::Stacked, 338., 330.), 338.);
    }

    #[test]
    fn a_tall_control_grows_its_row_by_its_padding() {
        assert_eq!(
            row_height(Placement::Whole, 52., 88.),
            88. + 2. * ROW_PADDING
        );
        assert_eq!(row_height(Placement::Trailing, 52., 32.), 52.);
    }

    #[test]
    fn hosted_views_across_the_whole_control_leave_nothing_for_gpui() {
        assert!(covers(Some((275., 0., 63., 28.)), (275., 0., 63., 28.)));
    }

    #[test]
    fn a_control_with_nothing_hosted_is_gpui_drawn() {
        assert!(!covers(None, (0., 0., 120., 20.)));
    }

    #[test]
    fn text_beside_a_hosted_view_is_gpui_drawn() {
        assert!(!covers(Some((242., 0., 96., 20.)), (134., 0., 204., 20.)));
    }

    #[test]
    fn snapping_puts_both_edges_on_device_pixels() {
        let snapped = snap(
            Frame {
                x: 16.,
                y: 15.83,
                width: 338.,
                height: 20.33,
            },
            3.,
        );
        for edge in [snapped.y, snapped.y + snapped.height] {
            assert!(
                ((edge * 3.).round() - edge * 3.).abs() < 1e-9,
                "{edge} is off the grid"
            );
        }
        assert!((snapped.y - 15.83).abs() <= 1. / 6.);
    }

    #[test]
    fn the_hole_strips_cover_the_cell_around_the_frame_only() {
        let frame = Frame {
            x: 16.,
            y: 4.,
            width: 338.,
            height: 88.,
        };
        let strips = hole(frame, (370., 96.));
        let area: f64 = strips.iter().map(|s| s.width * s.height).sum();
        assert_eq!(area, 370. * 96. - 338. * 88.);
        for strip in strips {
            let overlaps = strip.x < frame.x + frame.width
                && frame.x < strip.x + strip.width
                && strip.y < frame.y + frame.height
                && frame.y < strip.y + strip.height;
            assert!(!overlaps, "{strip:?} covers the hole");
        }
    }
}
