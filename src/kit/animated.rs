//! A value that moves to each new target with the platform's motion.

use std::time::Instant;

use gpui::Window;

use crate::core::motion::{Animation, Easing, animate};

/// A number that eases toward the last target it was given, sampled by elapsed time.
///
/// Keep one in keyed state (`window.use_keyed_state`) and call [`set`](Self::set) with the
/// value the component should show each render: a changed target starts a move from wherever
/// the value is now, so input in the middle of a move redirects it without a jump. Sampling
/// with [`value`](Self::value) asks for another frame only while it moves.
#[derive(Copy, Clone, PartialEq, Debug)]
pub struct Animated {
    from: f32,
    to: f32,
    animation: Option<Animation>,
}

impl Animated {
    pub fn new(value: f32) -> Self {
        Self {
            from: value,
            to: value,
            animation: None,
        }
    }

    pub fn target(&self) -> f32 {
        self.to
    }

    /// Moves toward `target` with `easing`; nothing changes when it already is the target.
    /// With `reduced` (Reduce Motion) it is there at once.
    pub fn set(&mut self, target: f32, easing: Easing, reduced: bool) {
        self.set_at(target, easing, reduced, Instant::now());
    }

    /// The value now, asking `window` for another frame while it moves.
    pub fn value(&self, window: &Window) -> f32 {
        match &self.animation {
            Some(animation) => {
                let progress = animate(window, animation);
                self.from + (self.to - self.from) * progress
            }
            None => self.to,
        }
    }

    fn set_at(&mut self, target: f32, easing: Easing, reduced: bool, now: Instant) {
        if target == self.to || !target.is_finite() {
            return;
        }
        self.from = self.value_at(now);
        self.to = target;
        self.animation = Some(Animation {
            easing,
            started: now,
            reduced,
        });
    }

    fn value_at(&self, now: Instant) -> f32 {
        match &self.animation {
            Some(animation) => self.from + (self.to - self.from) * animation.progress(now),
            None => self.to,
        }
    }
}

#[cfg(test)]
mod tests {
    use std::time::Duration;

    use super::*;
    use crate::core::motion::Curve;

    const LINEAR: Easing = Easing::Curve(Curve::LINEAR, Duration::from_millis(100));

    #[test]
    fn a_new_target_starts_from_where_the_value_is_now() {
        let start = Instant::now();
        let mut value = Animated::new(0.);
        value.set_at(1., LINEAR, false, start);
        let halfway = start + Duration::from_millis(50);
        assert!((value.value_at(halfway) - 0.5).abs() < 0.01);

        value.set_at(0., LINEAR, false, halfway);
        assert!((value.value_at(halfway) - 0.5).abs() < 0.01);
        assert_eq!(value.value_at(halfway + Duration::from_millis(100)), 0.);
    }

    #[test]
    fn the_same_target_does_not_restart_the_move() {
        let start = Instant::now();
        let mut value = Animated::new(0.);
        value.set_at(1., LINEAR, false, start);
        value.set_at(1., LINEAR, false, start + Duration::from_millis(50));
        assert_eq!(value.value_at(start + Duration::from_millis(100)), 1.);
    }

    #[test]
    fn reduced_motion_arrives_at_once() {
        let start = Instant::now();
        let mut value = Animated::new(0.);
        value.set_at(4., LINEAR, true, start);
        assert_eq!(value.value_at(start), 4.);
    }

    #[test]
    fn a_target_that_is_not_a_number_is_ignored() {
        let mut value = Animated::new(2.);
        value.set(f32::NAN, LINEAR, false);
        assert_eq!(value.target(), 2.);
    }
}
