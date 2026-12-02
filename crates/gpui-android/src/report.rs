//! What a window's render thread tells the UI thread about the frames it drew: whether the
//! swapchain keeps refusing them, and when the renderer needs everything drawn again.

use std::time::Duration;

/// Redraws in a row after the swapchain refused a frame, before waiting for the next change.
pub(crate) const MAX_REDRAWS: u32 = 4;

/// What the render thread learned since the UI thread last asked.
#[derive(Default, Clone, Copy, Debug, PartialEq)]
pub(crate) struct Report {
    /// Frames the swapchain did not take, in a row. Carries over from one report to the next.
    pub(crate) unpresented: u32,
    /// The renderer wants a full redraw (its atlas or surface was remade).
    pub(crate) needs_redraw: bool,
    /// The slowest present since the last report.
    pub(crate) slowest: Duration,
}

impl Report {
    /// Folds in one frame the render thread finished.
    pub(crate) fn drew(&mut self, presented: bool, needs_redraw: bool, took: Duration) {
        self.unpresented = if presented {
            0
        } else {
            self.unpresented.saturating_add(1)
        };
        self.needs_redraw |= needs_redraw;
        self.slowest = self.slowest.max(took);
    }

    /// Hands over what was learned. The count of refused frames goes on, so a swapchain that
    /// refuses every frame is redrawn [`MAX_REDRAWS`] times, not forever.
    pub(crate) fn take(&mut self) -> Self {
        let report = *self;
        *self = Self {
            unpresented: report.unpresented,
            ..Self::default()
        };
        report
    }

    /// Whether the UI thread should ask for another frame.
    pub(crate) fn wants_frame(&self) -> bool {
        self.needs_redraw || self.unpresented > 0
    }

    /// Whether the next frame must redraw everything, rather than only what changed.
    pub(crate) fn forces_redraw(&self) -> bool {
        self.needs_redraw || (1..=MAX_REDRAWS).contains(&self.unpresented)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn refused(report: &mut Report) {
        report.drew(false, false, Duration::ZERO);
    }

    #[test]
    fn a_swapchain_refusing_every_frame_is_redrawn_a_bounded_number_of_times() {
        let mut slot = Report::default();
        let mut forced = 0;
        for _ in 0..100 {
            refused(&mut slot);
            if slot.take().forces_redraw() {
                forced += 1;
            }
        }
        assert_eq!(forced, MAX_REDRAWS);
    }

    #[test]
    fn a_presented_frame_starts_the_count_again() {
        let mut slot = Report::default();
        for _ in 0..10 {
            refused(&mut slot);
            slot.take();
        }
        slot.drew(true, false, Duration::ZERO);
        assert!(!slot.take().forces_redraw());
        refused(&mut slot);
        assert!(slot.take().forces_redraw());
    }

    #[test]
    fn taking_clears_the_redraw_request_and_the_slowest_present() {
        let mut slot = Report::default();
        slot.drew(true, true, Duration::from_millis(30));
        slot.drew(true, false, Duration::from_millis(10));
        let report = slot.take();
        assert!(report.needs_redraw);
        assert_eq!(report.slowest, Duration::from_millis(30));
        assert_eq!(slot, Report::default());
    }
}
