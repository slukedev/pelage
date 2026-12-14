//! Motion as data and time: springs and curves sampled by elapsed time, never by frame count.

use std::f32::consts::TAU;
use std::sync::atomic::{AtomicBool, AtomicU32, Ordering};
use std::time::{Duration, Instant};

use gpui::Window;

/// Within this of the target, a spring is at rest.
const REST: f32 = 0.001;

/// Below this a spring would ring for minutes, or forever at zero.
const MIN_DAMPING: f32 = 0.05;

/// No spring keeps a window ticking longer than this, whatever it was given.
const MAX_SETTLING: Duration = Duration::from_secs(10);

/// A unit step response, as SwiftUI describes springs: `response` is the period in seconds of the
/// undamped oscillation, and a `damping_fraction` of 1 is critically damped.
#[derive(Copy, Clone, PartialEq, Debug)]
pub struct Spring {
    pub response: f32,
    pub damping_fraction: f32,
}

impl Spring {
    pub const fn new(response: f32, damping_fraction: f32) -> Self {
        Self {
            response,
            damping_fraction,
        }
    }

    /// Progress at `t` seconds of a move from 0 to 1 that starts at rest.
    pub fn sample(&self, t: f32) -> f32 {
        if t <= 0. {
            return 0.;
        }
        let (omega, zeta) = self.terms();
        if (zeta - 1.).abs() < 1e-4 {
            return 1. - (-omega * t).exp() * (1. + omega * t);
        }
        if zeta < 1. {
            let damped = omega * (1. - zeta * zeta).sqrt();
            let decay = (-zeta * omega * t).exp();
            return 1. - decay * ((damped * t).cos() + zeta * omega / damped * (damped * t).sin());
        }
        let root = (zeta * zeta - 1.).sqrt();
        let (fast, slow) = (-omega * (zeta + root), -omega * (zeta - root));
        1. - (fast * (slow * t).exp() - slow * (fast * t).exp()) / (fast - slow)
    }

    /// How long until the spring stays within 0.1% of its target.
    pub fn settling_time(&self) -> Duration {
        let (omega, zeta) = self.terms();
        // The slowest decaying term bounds the distance left from then on.
        let (rate, scale) = if zeta < 1. {
            let damped = (1. - zeta * zeta).sqrt();
            (zeta * omega, 1. / damped)
        } else if (zeta - 1.).abs() < 1e-4 {
            // (1 + wt) e^-wt <= 2 e^-wt/2 for every t.
            (omega / 2., 2.)
        } else {
            let root = (zeta * zeta - 1.).sqrt();
            let slow = omega * (zeta - root);
            (slow, (zeta + root) / (2. * root))
        };
        let seconds = (scale / REST).ln().max(0.) / rate;
        if !seconds.is_finite() {
            return MAX_SETTLING;
        }
        Duration::from_secs_f32(seconds.max(0.)).min(MAX_SETTLING)
    }

    /// Angular frequency and damping ratio, both clamped to a spring that comes to rest.
    fn terms(&self) -> (f32, f32) {
        let response = if self.response.is_finite() {
            self.response.max(f32::EPSILON)
        } else {
            1.
        };
        let zeta = if self.damping_fraction.is_finite() {
            self.damping_fraction.max(MIN_DAMPING)
        } else {
            1.
        };
        (TAU / response, zeta)
    }
}

/// A cubic Bézier timing curve from (0, 0) to (1, 1), as CSS and XAML key splines write it.
#[derive(Copy, Clone, PartialEq, Debug)]
pub struct Curve {
    pub x1: f32,
    pub y1: f32,
    pub x2: f32,
    pub y2: f32,
}

impl Curve {
    pub const LINEAR: Curve = Curve::new(0., 0., 1., 1.);

    pub const fn new(x1: f32, y1: f32, x2: f32, y2: f32) -> Self {
        Self { x1, y1, x2, y2 }
    }

    /// The curve's height where its x is `progress`. A control point that is not finite counts
    /// as the linear curve's.
    pub fn sample(&self, progress: f32) -> f32 {
        let x = if progress.is_nan() {
            0.
        } else {
            progress.clamp(0., 1.)
        };
        if x == 0. || x == 1. {
            return x;
        }
        let t = self.solve_x(x);
        bezier(t, finite_or(self.y1, 0.), finite_or(self.y2, 1.))
    }

    fn solve_x(&self, x: f32) -> f32 {
        let x1 = finite_or(self.x1, 0.).clamp(0., 1.);
        let x2 = finite_or(self.x2, 1.).clamp(0., 1.);
        let mut t = x;
        for _ in 0..8 {
            let error = bezier(t, x1, x2) - x;
            if error.abs() < 1e-6 {
                return t;
            }
            let slope = bezier_slope(t, x1, x2);
            if slope.abs() < 1e-6 {
                break;
            }
            t = (t - error / slope).clamp(0., 1.);
        }
        let (mut low, mut high) = (0., 1.);
        for _ in 0..32 {
            t = (low + high) / 2.;
            if bezier(t, x1, x2) < x {
                low = t;
            } else {
                high = t;
            }
        }
        t
    }
}

fn finite_or(value: f32, or: f32) -> f32 {
    if value.is_finite() { value } else { or }
}

fn bezier(t: f32, p1: f32, p2: f32) -> f32 {
    let u = 1. - t;
    3. * u * u * t * p1 + 3. * u * t * t * p2 + t * t * t
}

fn bezier_slope(t: f32, p1: f32, p2: f32) -> f32 {
    let u = 1. - t;
    3. * u * u * p1 + 6. * u * t * (p2 - p1) + 3. * t * t * (1. - p2)
}

#[derive(Copy, Clone, PartialEq, Debug)]
pub enum Easing {
    Spring(Spring),
    Curve(Curve, Duration),
}

impl Easing {
    pub fn duration(&self) -> Duration {
        match self {
            Easing::Spring(spring) => spring.settling_time(),
            Easing::Curve(_, duration) => *duration,
        }
    }

    pub fn sample(&self, elapsed: Duration) -> f32 {
        match self {
            Easing::Spring(spring) => spring.sample(elapsed.as_secs_f32()),
            Easing::Curve(curve, duration) if duration.is_zero() => curve.sample(1.),
            Easing::Curve(curve, duration) => {
                curve.sample(elapsed.as_secs_f32() / duration.as_secs_f32())
            }
        }
    }
}

/// One platform's motion vocabulary: how things move into place, small quick changes, and exits.
#[derive(Copy, Clone, PartialEq, Debug)]
pub struct Motion {
    pub standard: Easing,
    pub quick: Easing,
    pub exit: Easing,
}

impl Motion {
    /// SwiftUI's `.smooth` and `.snappy` springs, and an ease-in exit.
    pub const APPLE: Motion = Motion {
        standard: Easing::Spring(Spring::new(0.5, 1.)),
        quick: Easing::Spring(Spring::new(0.35, 0.85)),
        exit: Easing::Curve(Curve::new(0.42, 0., 1., 1.), Duration::from_millis(200)),
    };

    /// WinUI's fast-out-slow-in key spline at its normal and fast durations, and its exit spline.
    pub const FLUENT: Motion = Motion {
        standard: Easing::Curve(Curve::new(0., 0., 0., 1.), Duration::from_millis(250)),
        quick: Easing::Curve(Curve::new(0., 0., 0., 1.), Duration::from_millis(167)),
        exit: Easing::Curve(Curve::new(1., 0., 1., 1.), Duration::from_millis(167)),
    };

    /// libadwaita's ease-out-cubic timed animation, its critically damped swipe spring, and
    /// `AdwToastOverlay`'s 300 ms `ease` hide.
    pub const ADWAITA: Motion = Motion {
        standard: Easing::Curve(Curve::new(0.33, 1., 0.68, 1.), Duration::from_millis(250)),
        quick: Easing::Spring(Spring::new(0.2, 1.)),
        exit: Easing::Curve(Curve::new(0.25, 0.1, 0.25, 1.), Duration::from_millis(300)),
    };

    /// Material 3 Expressive's motion scheme, as Compose's `MotionScheme.expressive()` springs
    /// it: the default spatial spring, with its bounce, for movement; the fast spatial one for
    /// small quick changes; and the fast effects spring, which never overshoots, for fading out.
    pub const MATERIAL: Motion = Motion {
        standard: Easing::Spring(material::DEFAULT_SPATIAL),
        quick: Easing::Spring(material::FAST_SPATIAL),
        exit: Easing::Spring(material::FAST_EFFECTS),
    };

    /// The vocabulary of the platform this was built for.
    pub const fn native() -> Motion {
        if cfg!(any(target_os = "macos", target_os = "ios")) {
            Self::APPLE
        } else if cfg!(target_os = "windows") {
            Self::FLUENT
        } else if cfg!(target_os = "android") {
            Self::MATERIAL
        } else {
            Self::ADWAITA
        }
    }
}

/// Material 3 Expressive's springs (`ExpressiveMotionTokens` in Compose's material3 1.5), each a
/// stiffness and damping ratio on a unit mass written as a [`Spring`] whose `response` is
/// `2 pi / sqrt(stiffness)`. Spatial springs move things and may bounce; effects springs change
/// colour and opacity and never overshoot.
pub mod material {
    use super::Spring;

    /// Stiffness 380, damping 0.8.
    pub const DEFAULT_SPATIAL: Spring = Spring::new(0.322_32, 0.8);
    /// Stiffness 800, damping 0.6.
    pub const FAST_SPATIAL: Spring = Spring::new(0.222_14, 0.6);
    /// Stiffness 200, damping 0.8.
    pub const SLOW_SPATIAL: Spring = Spring::new(0.444_29, 0.8);
    /// Stiffness 1600, damping 1.
    pub const DEFAULT_EFFECTS: Spring = Spring::new(0.157_08, 1.);
    /// Stiffness 3800, damping 1.
    pub const FAST_EFFECTS: Spring = Spring::new(0.101_93, 1.);
    /// Stiffness 800, damping 1.
    pub const SLOW_EFFECTS: Spring = Spring::new(0.222_14, 1.);
}

/// The system's animation duration scale, as an `f32`'s bits: Android's animator duration scale.
/// 1 where the system has none.
static DURATION_SCALE: AtomicU32 = AtomicU32::new(0x3f80_0000);

/// How much longer than written animations run: 1 normally, 2 at double length, 0 for none.
pub fn duration_scale() -> f32 {
    f32::from_bits(DURATION_SCALE.load(Ordering::Relaxed))
}

/// For a platform with a system-wide scale; a negative or broken value counts as 1.
#[cfg_attr(not(target_os = "android"), allow(dead_code))]
pub(crate) fn set_duration_scale(scale: f32) {
    let scale = if scale.is_finite() && scale >= 0. {
        scale
    } else {
        1.
    };
    DURATION_SCALE.store(scale.to_bits(), Ordering::Relaxed);
}

/// The longest scale honoured; Android's developer options stop at 10.
const MAX_SCALE: f32 = 10.;

/// How long `duration` lasts under the system's scale.
pub fn scaled(duration: Duration) -> Duration {
    duration.mul_f32(duration_scale().min(MAX_SCALE))
}

/// Elapsed wall time as the written easing sees it under `scale`.
fn unscaled(elapsed: Duration, scale: f32) -> Duration {
    if scale <= 0. {
        Duration::MAX
    } else if scale == 1. {
        elapsed
    } else {
        // A subnormal scale divides past what a `Duration` holds: that is the end of time.
        Duration::try_from_secs_f32(elapsed.as_secs_f32() / scale.min(MAX_SCALE))
            .unwrap_or(Duration::MAX)
    }
}

/// How long Reduce Motion's crossfade lasts.
pub const CROSSFADE: Duration = Duration::from_millis(150);

/// The crossfade's ease-out: quick to show the change, gentle as it settles.
const CROSSFADE_CURVE: Curve = Curve::new(0., 0., 0.58, 1.);

/// The system's Reduce Motion setting as the platform last reported it.
static SYSTEM_REDUCED: AtomicBool = AtomicBool::new(false);

/// Whether the system asks for reduced motion now: Reduce Motion, "Remove animations", Windows'
/// animation effects turned off, GNOME's animations turned off. It changes live, as the
/// platform reports it; [`Theme::reduced_motion`](crate::Theme::reduced_motion) is the same
/// setting for code that renders from the theme.
pub fn system_reduces_motion() -> bool {
    SYSTEM_REDUCED.load(Ordering::Relaxed)
}

pub(crate) fn set_system_reduces_motion(reduced: bool) {
    SYSTEM_REDUCED.store(reduced, Ordering::Relaxed);
}

/// What Reduce Motion does to an [`Animation`].
#[derive(Copy, Clone, PartialEq, Eq, Hash, Debug, Default)]
pub enum WhenReduced {
    /// Movement lands at once and [`Animation::crossfade`] runs from 0 to 1 over [`CROSSFADE`],
    /// so the change fades in instead of popping. Follows the system's setting live: the
    /// animation is reduced while `reduced` is set or the system asks for it.
    #[default]
    Crossfade,
    /// Lands at once, with no crossfade, and only when `reduced` is set. For code that draws its
    /// own reduced variant.
    Jump,
}

/// A transition from 0 to 1 that started at an instant. Under Reduce Motion it moves nothing:
/// see [`WhenReduced`].
#[derive(Copy, Clone, PartialEq, Debug)]
pub struct Animation {
    pub easing: Easing,
    pub started: Instant,
    /// Reduce Motion as the caller read it, usually from [`Theme`](crate::Theme).
    pub reduced: bool,
    pub when_reduced: WhenReduced,
}

impl Animation {
    /// Starts now; reduced motion becomes a crossfade.
    pub fn new(easing: Easing, reduced: bool) -> Self {
        Self {
            easing,
            started: Instant::now(),
            reduced,
            when_reduced: WhenReduced::Crossfade,
        }
    }

    /// The same animation, landing at once under reduced motion instead of crossfading.
    pub fn jump_when_reduced(self) -> Self {
        Self {
            when_reduced: WhenReduced::Jump,
            ..self
        }
    }

    /// How far it has moved: the eased progress, 1 at once when reduced.
    pub fn progress(&self, now: Instant) -> f32 {
        self.progress_at(now, duration_scale(), system_reduces_motion())
    }

    /// How far a reduced animation's crossfade has run, 0 to 1; 1 when motion is not reduced or
    /// the animation jumps. Multiply what the change shows (its opacity) by it:
    /// `opacity * progress.clamp(0., 1.) * crossfade` fades with the motion normally and over
    /// [`CROSSFADE`] when reduced.
    pub fn crossfade(&self, now: Instant) -> f32 {
        self.crossfade_at(now, duration_scale(), system_reduces_motion())
    }

    pub fn is_done(&self, now: Instant) -> bool {
        self.is_done_at(now, duration_scale(), system_reduces_motion())
    }

    /// Whether reduced motion applies, given the system's setting.
    fn is_reduced(&self, system: bool) -> bool {
        self.reduced || (system && self.when_reduced == WhenReduced::Crossfade)
    }

    fn progress_at(&self, now: Instant, scale: f32, system: bool) -> f32 {
        if self.is_reduced(system) {
            return 1.;
        }
        let elapsed = unscaled(now.saturating_duration_since(self.started), scale);
        if elapsed >= self.easing.duration() {
            return 1.;
        }
        self.easing.sample(elapsed)
    }

    fn crossfade_at(&self, now: Instant, scale: f32, system: bool) -> f32 {
        if !self.is_reduced(system) || self.when_reduced == WhenReduced::Jump {
            return 1.;
        }
        let elapsed = unscaled(now.saturating_duration_since(self.started), scale);
        if elapsed >= CROSSFADE {
            return 1.;
        }
        CROSSFADE_CURVE.sample(elapsed.as_secs_f32() / CROSSFADE.as_secs_f32())
    }

    fn is_done_at(&self, now: Instant, scale: f32, system: bool) -> bool {
        let elapsed = unscaled(now.saturating_duration_since(self.started), scale);
        if !self.is_reduced(system) {
            return elapsed >= self.easing.duration();
        }
        self.when_reduced == WhenReduced::Jump || elapsed >= CROSSFADE
    }
}

/// What an animation shows at one frame.
#[derive(Copy, Clone, PartialEq, Debug)]
pub struct Frame {
    /// [`Animation::progress`].
    pub progress: f32,
    /// [`Animation::crossfade`].
    pub crossfade: f32,
}

/// The animation's progress now, asking for another frame only while it is still moving.
pub fn animate(window: &Window, animation: &Animation) -> f32 {
    animate_frame(window, animation).progress
}

/// The animation's progress and crossfade now, asking for another frame only while either is
/// still changing.
pub fn animate_frame(window: &Window, animation: &Animation) -> Frame {
    let now = Instant::now();
    if !animation.is_done(now) {
        window.request_animation_frame();
    }
    Frame {
        progress: animation.progress(now),
        crossfade: animation.crossfade(now),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn springs() -> [Spring; 4] {
        [
            Spring::new(0.5, 1.),
            Spring::new(0.35, 0.85),
            Spring::new(0.3, 0.3),
            Spring::new(0.4, 2.),
        ]
    }

    #[test]
    fn a_spring_starts_at_rest_and_settles_on_its_target() {
        for spring in springs() {
            assert_eq!(spring.sample(0.), 0.);
            let settled = spring.settling_time().as_secs_f32();
            for step in 0..100 {
                let t = settled + step as f32 * 0.01;
                assert!(
                    (spring.sample(t) - 1.).abs() <= REST,
                    "{spring:?} is {} at {t}s",
                    spring.sample(t)
                );
            }
        }
    }

    #[test]
    fn the_settling_time_is_tight_enough_to_stop_ticking_soon() {
        for spring in springs() {
            assert!(
                spring.settling_time() < Duration::from_secs(3),
                "{spring:?}"
            );
        }
    }

    #[test]
    fn an_undamped_or_broken_spring_still_stops() {
        for spring in [
            Spring::new(0.5, 0.),
            Spring::new(0.5, -3.),
            Spring::new(0.5, f32::NAN),
            Spring::new(f32::INFINITY, 0.5),
            Spring::new(-1., 0.5),
            Spring::new(1e9, 0.01),
        ] {
            let settling = spring.settling_time();
            assert!(
                settling <= MAX_SETTLING,
                "{spring:?} settles in {settling:?}"
            );
            let animation = Animation {
                easing: Easing::Spring(spring),
                started: Instant::now(),
                reduced: false,
                when_reduced: WhenReduced::Jump,
            };
            let later = animation.started + MAX_SETTLING;
            assert!(animation.is_done(later), "{spring:?}");
            assert_eq!(animation.progress(later), 1.);
            assert!(spring.sample(0.3).is_finite(), "{spring:?}");
        }
    }

    #[test]
    fn only_an_underdamped_spring_overshoots() {
        let peak = |spring: Spring| {
            (0..300)
                .map(|i| spring.sample(i as f32 / 100.))
                .fold(0., f32::max)
        };
        assert!(peak(Spring::new(0.3, 0.3)) > 1.2);
        assert!(peak(Spring::new(0.5, 1.)) <= 1.);
        assert!(peak(Spring::new(0.4, 2.)) <= 1.);
    }

    #[test]
    fn a_curve_runs_from_its_start_to_its_end() {
        for motion in [Motion::APPLE, Motion::FLUENT, Motion::ADWAITA] {
            for easing in [motion.standard, motion.quick, motion.exit] {
                let Easing::Curve(curve, _) = easing else {
                    continue;
                };
                assert_eq!(curve.sample(0.), 0.);
                assert_eq!(curve.sample(1.), 1.);
                assert_eq!(curve.sample(-1.), 0.);
                assert_eq!(curve.sample(2.), 1.);
            }
        }
    }

    #[test]
    fn a_curve_with_rising_control_points_never_goes_back() {
        for curve in [
            Curve::new(0., 0., 0., 1.),
            Curve::new(0.33, 1., 0.68, 1.),
            Curve::new(0.42, 0., 1., 1.),
            Curve::LINEAR,
        ] {
            let samples: Vec<f32> = (0..=200).map(|i| curve.sample(i as f32 / 200.)).collect();
            assert!(
                samples.windows(2).all(|pair| pair[1] >= pair[0] - 1e-5),
                "{curve:?}"
            );
        }
        assert!((Curve::LINEAR.sample(0.25) - 0.25).abs() < 1e-4);
    }

    #[test]
    fn progress_follows_elapsed_time_not_frames() {
        let started = Instant::now();
        let animation = Animation {
            easing: Easing::Curve(Curve::LINEAR, Duration::from_millis(100)),
            started,
            reduced: false,
            when_reduced: WhenReduced::Jump,
        };
        let at = |ms| animation.progress(started + Duration::from_millis(ms));
        assert!((at(50) - 0.5).abs() < 1e-3);
        assert_eq!(at(100), 1.);
        assert_eq!(at(1000), 1.);
        assert!(!animation.is_done(started + Duration::from_millis(99)));
        assert!(animation.is_done(started + Duration::from_millis(100)));
    }

    #[test]
    fn material_springs_match_compose_stiffness_and_damping() {
        use material::*;
        for (spring, stiffness, damping) in [
            (DEFAULT_SPATIAL, 380., 0.8),
            (FAST_SPATIAL, 800., 0.6),
            (SLOW_SPATIAL, 200., 0.8),
            (DEFAULT_EFFECTS, 1600., 1.),
            (FAST_EFFECTS, 3800., 1.),
            (SLOW_EFFECTS, 800., 1.),
        ] {
            let omega = TAU / spring.response;
            let error = (omega * omega - stiffness).abs() / stiffness;
            assert!(error < 1e-3, "{spring:?} is off by {error}");
            assert_eq!(spring.damping_fraction, damping);
        }
    }

    #[test]
    fn material_spatial_springs_bounce_and_effects_springs_do_not() {
        let peak = |spring: Spring| {
            (0..600)
                .map(|i| spring.sample(i as f32 / 600.))
                .fold(0., f32::max)
        };
        assert!(peak(material::DEFAULT_SPATIAL) > 1.01);
        assert!(peak(material::FAST_SPATIAL) > 1.05);
        assert!(peak(material::FAST_EFFECTS) <= 1.);
        assert!(Motion::MATERIAL.exit.duration() < Duration::from_millis(400));
    }

    #[test]
    fn a_doubled_duration_scale_takes_twice_as_long() {
        let started = Instant::now();
        let animation = Animation {
            easing: Easing::Curve(Curve::LINEAR, Duration::from_millis(100)),
            started,
            reduced: false,
            when_reduced: WhenReduced::Jump,
        };
        let at = started + Duration::from_millis(100);
        assert!((animation.progress_at(at, 2., false) - 0.5).abs() < 1e-3);
        assert!(!animation.is_done_at(at, 2., false));
        assert!(animation.is_done_at(started + Duration::from_millis(200), 2., false));
    }

    #[test]
    fn a_zero_duration_scale_lands_at_once() {
        let animation = Animation::new(Motion::MATERIAL.standard, false);
        assert!(animation.is_done_at(animation.started, 0., false));
        assert_eq!(animation.progress_at(animation.started, 0., false), 1.);
    }

    #[test]
    fn a_vanishingly_small_duration_scale_lands_at_once_without_overflow() {
        let animation = Animation::new(Motion::ADWAITA.standard, false);
        let later = animation.started + Duration::from_secs(1);
        for scale in [f32::MIN_POSITIVE, 1e-40, 1e-30] {
            assert!(animation.is_done_at(later, scale, false), "{scale}");
            assert_eq!(animation.progress_at(later, scale, false), 1.);
        }
    }

    #[test]
    fn a_curve_with_broken_control_points_still_runs_from_0_to_1() {
        for curve in [
            Curve::new(f32::NAN, 0., 1., 1.),
            Curve::new(0., f32::NAN, 1., f32::INFINITY),
        ] {
            for step in 0..=10 {
                let y = curve.sample(step as f32 / 10.);
                assert!(y.is_finite(), "{curve:?} at {step}");
            }
            assert_eq!(curve.sample(1.), 1.);
        }
    }

    #[test]
    fn reduced_motion_lands_at_once_and_crossfades() {
        let animation = Animation::new(Motion::APPLE.standard, true);
        let started = animation.started;
        assert_eq!(animation.progress_at(started, 1., false), 1.);
        assert_eq!(animation.crossfade_at(started, 1., false), 0.);
        assert!(!animation.is_done_at(started, 1., false));
        let halfway = animation.crossfade_at(started + CROSSFADE / 2, 1., false);
        assert!(halfway > 0.5 && halfway < 1., "{halfway}");
        assert_eq!(animation.crossfade_at(started + CROSSFADE, 1., false), 1.);
        assert!(animation.is_done_at(started + CROSSFADE, 1., false));
    }

    #[test]
    fn a_jump_lands_at_once_with_nothing_to_fade() {
        let animation = Animation::new(Motion::APPLE.standard, true).jump_when_reduced();
        assert!(animation.is_done_at(animation.started, 1., false));
        assert_eq!(animation.progress_at(animation.started, 1., false), 1.);
        assert_eq!(animation.crossfade_at(animation.started, 1., false), 1.);
    }

    #[test]
    fn a_crossfade_follows_the_system_setting_live_and_a_jump_does_not() {
        let crossfade = Animation::new(Motion::ADWAITA.standard, false);
        let at = crossfade.started + Duration::from_millis(50);
        assert!(crossfade.progress_at(at, 1., false) < 1.);
        assert_eq!(crossfade.crossfade_at(at, 1., false), 1.);
        assert_eq!(crossfade.progress_at(at, 1., true), 1.);
        assert!(crossfade.crossfade_at(at, 1., true) < 1.);

        let jump = crossfade.jump_when_reduced();
        assert_eq!(
            jump.progress_at(at, 1., true),
            jump.progress_at(at, 1., false)
        );
        assert_eq!(jump.crossfade_at(at, 1., true), 1.);
    }

    #[test]
    fn removed_animations_end_the_crossfade_at_once() {
        let animation = Animation::new(Motion::MATERIAL.standard, true);
        assert_eq!(animation.crossfade_at(animation.started, 0., false), 1.);
        assert!(animation.is_done_at(animation.started, 0., false));
    }

    #[test]
    fn a_crossfade_never_goes_back() {
        let animation = Animation::new(Motion::APPLE.standard, true);
        let samples: Vec<f32> = (0..=30)
            .map(|ms| {
                animation.crossfade_at(animation.started + Duration::from_millis(ms * 6), 1., false)
            })
            .collect();
        assert!(samples.windows(2).all(|pair| pair[1] >= pair[0]));
        assert_eq!(samples.last(), Some(&1.));
    }
}
