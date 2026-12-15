//! A page's outermost scroll runs under its bar and the tab bar, as a UIKit page's does: its
//! content insets keep the content clear of them at rest, and it scrolls under them from there.

#![cfg_attr(not(target_os = "ios"), allow(dead_code))]

use gpui::{Bounds, Pixels, px};

/// How far past its own bounds a scroll reaches, and the insets that make up for it.
#[derive(Clone, Copy, Debug, PartialEq)]
pub(crate) struct UnderBars {
    /// The scroll's frame: to the screen's top when it starts at or above the bar's bottom, to
    /// its bottom when it ends at or below the tab bar's top.
    pub(crate) frame: Bounds<Pixels>,
    pub(crate) top: f64,
    pub(crate) bottom: f64,
}

impl UnderBars {
    /// `top` and `bottom`: where the bar ends and the tab bar starts, from the screen's edges.
    pub(crate) fn reach(
        bounds: Bounds<Pixels>,
        height: Pixels,
        top: Pixels,
        bottom: Pixels,
    ) -> Self {
        let slack = px(0.5);
        let mut frame = bounds;
        let (mut inset_top, mut inset_bottom) = (0., 0.);
        if top > px(0.) && bounds.top() <= top + slack {
            frame.origin.y = px(0.);
            inset_top = f64::from(top);
        }
        let end = if bottom > px(0.) && bounds.bottom() >= height - bottom - slack {
            inset_bottom = f64::from(bottom);
            height
        } else {
            bounds.bottom()
        };
        frame.size.height = end - frame.origin.y;
        Self {
            frame,
            top: inset_top,
            bottom: inset_bottom,
        }
    }
}

/// The offset a scroll at rest at the top moves to when its top inset changes, so its content
/// stays just below the bar; a scroll moved away from the top keeps its offset.
pub(crate) fn rest_offset(offset: f64, was: f64, now: f64) -> Option<f64> {
    ((was - now).abs() > 0.5 && offset <= -was + 0.5).then_some(-now)
}

#[cfg(test)]
mod tests {
    use super::*;
    use gpui::{point, size};

    fn bounds(top: f32, height: f32) -> Bounds<Pixels> {
        Bounds {
            origin: point(px(0.), px(top)),
            size: size(px(400.), px(height)),
        }
    }

    #[test]
    fn a_page_list_reaches_both_edges() {
        let under = UnderBars::reach(bounds(160., 600.), px(874.), px(160.), px(114.));
        assert_eq!(under.frame, bounds(0., 874.));
        assert_eq!((under.top, under.bottom), (160., 114.));
    }

    #[test]
    fn a_list_below_other_content_keeps_its_top() {
        let under = UnderBars::reach(bounds(300., 460.), px(874.), px(160.), px(114.));
        assert_eq!(under.frame, bounds(300., 574.));
        assert_eq!((under.top, under.bottom), (0., 114.));
    }

    #[test]
    fn a_list_that_ignores_the_bars_still_clears_them() {
        let under = UnderBars::reach(bounds(0., 874.), px(874.), px(160.), px(114.));
        assert_eq!(under.frame, bounds(0., 874.));
        assert_eq!((under.top, under.bottom), (160., 114.));
    }

    #[test]
    fn a_short_list_ends_where_it_does() {
        let under = UnderBars::reach(bounds(160., 200.), px(874.), px(160.), px(114.));
        assert_eq!(under.frame, bounds(0., 360.));
        assert_eq!((under.top, under.bottom), (160., 0.));
    }

    #[test]
    fn only_a_scroll_at_rest_follows_a_new_inset() {
        assert_eq!(rest_offset(0., 0., 160.), Some(-160.));
        assert_eq!(rest_offset(-62., 62., 160.), Some(-160.));
        assert_eq!(rest_offset(200., 62., 160.), None);
        assert_eq!(rest_offset(-160., 160., 160.), None);
    }
}
