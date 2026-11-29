use gpui::{Bounds, Pixels};

/// A rectangle in physical pixels, relative to the parent window's client area.
#[derive(Copy, Clone, PartialEq, Eq, Debug, Default)]
pub(crate) struct PhysicalRect {
    pub(crate) x: i32,
    pub(crate) y: i32,
    pub(crate) width: i32,
    pub(crate) height: i32,
}

/// The display scale GPUI reports, made safe to multiply by.
pub(crate) fn sane_scale(scale: f32) -> f32 {
    if scale.is_finite() && scale > 0. {
        scale.clamp(0.5, 8.)
    } else {
        1.
    }
}

/// Rounds each edge rather than the size, so rectangles that touch in logical pixels still touch.
pub(crate) fn to_physical(bounds: Bounds<Pixels>, scale: f32) -> PhysicalRect {
    let scale = sane_scale(scale);
    let edge = |logical: f32| -> i32 {
        let physical = (logical * scale).round();
        if physical.is_finite() {
            physical.clamp(i32::MIN as f32 / 2., i32::MAX as f32 / 2.) as i32
        } else {
            0
        }
    };
    let left = edge(f32::from(bounds.origin.x));
    let top = edge(f32::from(bounds.origin.y));
    let right = edge(f32::from(bounds.origin.x + bounds.size.width));
    let bottom = edge(f32::from(bounds.origin.y + bounds.size.height));
    PhysicalRect {
        x: left,
        y: top,
        width: (right - left).max(0),
        height: (bottom - top).max(0),
    }
}

#[cfg(test)]
mod tests {
    use gpui::{point, px, size};

    use super::*;

    fn rect(x: f32, y: f32, w: f32, h: f32) -> Bounds<Pixels> {
        Bounds::new(point(px(x), px(y)), size(px(w), px(h)))
    }

    #[test]
    fn whole_scales_multiply_exactly() {
        let at = |scale| to_physical(rect(10., 20., 100., 32.), scale);
        assert_eq!(
            at(1.),
            PhysicalRect {
                x: 10,
                y: 20,
                width: 100,
                height: 32
            }
        );
        assert_eq!(
            at(2.),
            PhysicalRect {
                x: 20,
                y: 40,
                width: 200,
                height: 64
            }
        );
    }

    #[test]
    fn fractional_scales_leave_no_gap_between_neighbours() {
        let left = to_physical(rect(0., 0., 33.3, 10.), 1.5);
        let right = to_physical(rect(33.3, 0., 33.3, 10.), 1.5);
        assert_eq!(left.x + left.width, right.x);
        assert_eq!(to_physical(rect(0., 0., 100., 32.), 1.5).height, 48);
    }

    #[test]
    fn a_scrolled_off_origin_stays_negative() {
        let r = to_physical(rect(-12.5, -4., 50., 20.), 2.);
        assert_eq!((r.x, r.y, r.width, r.height), (-25, -8, 100, 40));
    }

    #[test]
    fn a_broken_scale_falls_back_to_one() {
        for scale in [0., -1., f32::NAN, f32::INFINITY] {
            assert_eq!(to_physical(rect(1., 2., 3., 4.), scale).width, 3);
        }
    }

    #[test]
    fn an_empty_or_inverted_rect_has_no_size() {
        assert_eq!(to_physical(rect(5., 5., 0., 0.), 1.5).width, 0);
        assert_eq!(to_physical(rect(5., 5., -3., 2.), 1.).width, 0);
    }
}
