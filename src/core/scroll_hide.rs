//! When a floating action button hides: it slides away as content scrolls down and returns on
//! the way up, as Material's FABs do on Android.

/// How far content scrolls the other way before a floating action button that hid returns, or
/// one that shows hides, in dp: a finger's jitter moves neither.
const SCROLL_SLOP: f32 = 12.;

/// Hides a floating action button as content scrolls down and brings it back on the way up.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct ScrollHide {
    shown: bool,
    /// The offset where the current direction of travel began.
    anchor: f32,
    last: f32,
}

impl Default for ScrollHide {
    fn default() -> Self {
        Self {
            shown: true,
            anchor: 0.,
            last: 0.,
        }
    }
}

impl ScrollHide {
    /// Takes the content's scroll offset from its top, in dp, and answers whether the button
    /// shows. At the top it always shows.
    pub fn update(&mut self, offset: f32) -> bool {
        let offset = offset.max(0.);
        if offset <= 0. {
            *self = Self::default();
            return true;
        }
        let down = offset > self.last;
        let was_down = self.last > self.anchor;
        if offset != self.last && down != was_down {
            self.anchor = self.last;
        }
        self.last = offset;
        let travel = offset - self.anchor;
        if travel > SCROLL_SLOP {
            self.shown = false;
        } else if travel < -SCROLL_SLOP {
            self.shown = true;
        }
        self.shown
    }

    pub fn shown(&self) -> bool {
        self.shown
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_button_hides_scrolling_down_and_returns_scrolling_up() {
        let mut hide = ScrollHide::default();
        assert!(hide.update(4.));
        assert!(!hide.update(40.));
        assert!(!hide.update(200.));
        assert!(!hide.update(195.), "jitter up keeps it hidden");
        assert!(hide.update(150.));
        assert!(hide.update(155.), "jitter down keeps it shown");
        assert!(!hide.update(180.));
        assert!(hide.update(0.), "the top always shows it");
    }
}
