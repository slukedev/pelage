//! Where the navigation stack is and where it is going: a root list and one pushed page, moved by
//! a spring sampled by elapsed time or by a finger. UIKit's transition is scrubbed to its progress
//! every frame, so the bar, the list and GPUI's page move as one.

#![cfg_attr(not(target_os = "ios"), allow(dead_code))]

use std::time::{Duration, Instant};

use crate::core::motion::Spring;

/// UIKit's push: no overshoot, settled to the eye in about a third of a second.
pub const PUSH: Spring = Spring::new(0.35, 1.);

/// How far the list slides back under the incoming page, as a fraction of the width.
pub const PARALLAX: f32 = 0.3;

const REST: f32 = 0.0005;
const LONGEST: Duration = Duration::from_secs(2);

/// UIScrollView's normal deceleration rate, used to project where a released finger would stop.
const DECELERATION: f32 = 0.998;

#[derive(Copy, Clone, PartialEq, Eq, Debug)]
pub enum Op {
    Push,
    Pop,
}

/// A critically damped move with an initial velocity, sampled by elapsed time.
#[derive(Copy, Clone, PartialEq, Debug)]
pub struct Settle {
    from: f32,
    to: f32,
    velocity: f32,
    omega: f32,
    started: Option<Instant>,
}

impl Settle {
    pub fn new(spring: Spring, from: f32, to: f32, velocity: f32) -> Self {
        let omega = std::f32::consts::TAU / spring.response.max(f32::EPSILON);
        Self {
            from,
            to,
            velocity: if velocity.is_finite() { velocity } else { 0. },
            omega,
            started: None,
        }
    }

    /// The value at `now` and whether it has come to rest. The clock starts at the first sample,
    /// the first frame drawn, so a move never skips its opening.
    pub fn sample(&mut self, now: Instant) -> (f32, bool) {
        let started = *self.started.get_or_insert(now);
        let t = now.saturating_duration_since(started);
        if t >= LONGEST {
            return (self.to, true);
        }
        let t = t.as_secs_f32();
        let c1 = self.from - self.to;
        let c2 = self.velocity + self.omega * c1;
        let decay = (-self.omega * t).exp();
        let offset = (c1 + c2 * t) * decay;
        let speed = (c2 - self.omega * (c1 + c2 * t)) * decay;
        if offset.abs() < REST && speed.abs() < REST * self.omega {
            (self.to, true)
        } else {
            (self.to + offset, false)
        }
    }
}

/// Whether a released edge swipe at `progress` moving at `velocity` (fractions of the width per
/// second) goes back, as UIKit decides: by where the motion would carry it.
pub fn release_completes(progress: f32, velocity: f32) -> bool {
    let projected = progress + velocity / 1000. * DECELERATION / (1. - DECELERATION);
    projected > 0.5
}

#[derive(Copy, Clone, PartialEq, Debug)]
enum Phase {
    Rest {
        pushed: bool,
    },
    Moving {
        op: Op,
        settle: Settle,
        completes: bool,
    },
    Dragging {
        progress: f32,
        velocity: f32,
    },
    /// UIKit was told to finish or cancel and has not yet said it is done.
    Ending {
        op: Op,
        completed: bool,
    },
}

/// What a frame asks of UIKit, and where everything is drawn.
#[derive(Copy, Clone, PartialEq, Debug, Default)]
pub struct Frame {
    /// The running transition's completion, to scrub UIKit's animation to.
    pub percent: Option<f32>,
    /// Finish (`true`) or cancel (`false`) the running transition.
    pub end: Option<bool>,
    /// How far the page has come in: 0 at the root list, 1 pushed.
    pub shown: f32,
    /// Another frame is needed.
    pub moving: bool,
}

#[derive(Clone, Debug)]
pub struct Navigator {
    phase: Phase,
    wanted: bool,
    /// The running transition was started by a person (the back button, the edge, a key), so its
    /// end is reported to the app.
    by_person: bool,
}

impl Default for Navigator {
    fn default() -> Self {
        Self {
            phase: Phase::Rest { pushed: false },
            wanted: false,
            by_person: false,
        }
    }
}

/// What ended: the stack is now `pushed`, and a person asked for it.
#[derive(Copy, Clone, PartialEq, Eq, Debug)]
pub struct Ended {
    pub pushed: bool,
    pub by_person: bool,
}

impl Navigator {
    pub fn is_pushed(&self) -> bool {
        matches!(self.phase, Phase::Rest { pushed: true })
    }

    pub fn is_root(&self) -> bool {
        matches!(self.phase, Phase::Rest { pushed: false })
    }

    /// Sets the stack without a transition, as state restoration does before anything is shown.
    pub fn restore(&mut self, pushed: bool) {
        self.wanted = pushed;
        self.phase = Phase::Rest { pushed };
    }

    /// The app wants the page shown or not. Returns the transition to begin now, if any; a wish
    /// made mid-transition waits for it to end.
    pub fn want(&mut self, pushed: bool) -> Option<Op> {
        self.wanted = pushed;
        self.begin_if_needed(false)
    }

    /// A person asked to go back (the back button or a key).
    pub fn back(&mut self) -> Option<Op> {
        if !self.is_pushed() {
            return None;
        }
        self.wanted = false;
        self.begin_if_needed(true)
    }

    /// UIKit began a pop this navigator did not ask for: the back button.
    pub fn uikit_popped(&mut self) {
        if self.is_pushed() {
            self.wanted = false;
            self.start(Op::Pop, true);
        }
    }

    fn begin_if_needed(&mut self, by_person: bool) -> Option<Op> {
        let Phase::Rest { pushed } = self.phase else {
            return None;
        };
        if pushed == self.wanted {
            return None;
        }
        let op = if self.wanted { Op::Push } else { Op::Pop };
        self.start(op, by_person);
        Some(op)
    }

    fn start(&mut self, op: Op, by_person: bool) {
        self.by_person = by_person;
        self.phase = Phase::Moving {
            op,
            settle: Settle::new(PUSH, 0., 1., 0.),
            completes: true,
        };
    }

    /// An edge swipe began. Returns whether it may go back.
    pub fn drag_began(&mut self) -> bool {
        if !self.is_pushed() {
            return false;
        }
        self.by_person = true;
        self.phase = Phase::Dragging {
            progress: 0.,
            velocity: 0.,
        };
        true
    }

    /// The finger moved: `progress` is the pop's completion, `velocity` its rate per second.
    pub fn drag_moved(&mut self, progress: f32, velocity: f32) {
        if let Phase::Dragging { .. } = self.phase {
            self.phase = Phase::Dragging {
                progress: progress.clamp(0., 1.),
                velocity,
            };
        }
    }

    /// The finger lifted: the pop completes or springs back, carrying the finger's velocity.
    pub fn drag_ended(&mut self, cancelled: bool) {
        let Phase::Dragging { progress, velocity } = self.phase else {
            return;
        };
        let completes = !cancelled && release_completes(progress, velocity);
        let to = if completes { 1. } else { 0. };
        self.phase = Phase::Moving {
            op: Op::Pop,
            settle: Settle::new(PUSH, progress, to, velocity),
            completes,
        };
    }

    /// Samples the move at `now`.
    pub fn frame(&mut self, now: Instant) -> Frame {
        match &mut self.phase {
            Phase::Rest { pushed } => Frame {
                shown: if *pushed { 1. } else { 0. },
                ..Frame::default()
            },
            Phase::Dragging { progress, .. } => Frame {
                percent: Some(*progress),
                shown: 1. - *progress,
                ..Frame::default()
            },
            Phase::Moving {
                op,
                settle,
                completes,
            } => {
                let (op, completes) = (*op, *completes);
                let (value, done) = settle.sample(now);
                let percent = value.clamp(0., 1.);
                let mut frame = Frame {
                    percent: Some(percent),
                    shown: shown(op, percent),
                    moving: !done,
                    end: None,
                };
                if done {
                    frame.end = Some(completes);
                    self.phase = Phase::Ending {
                        op,
                        completed: completes,
                    };
                }
                frame
            }
            Phase::Ending { op, completed } => Frame {
                shown: shown(*op, if *completed { 1. } else { 0. }),
                ..Frame::default()
            },
        }
    }

    /// UIKit finished the transition. Returns what ended and the next transition to begin, when
    /// the app changed its mind meanwhile.
    pub fn transition_ended(&mut self, completed: bool) -> (Option<Ended>, Option<Op>) {
        let op = match self.phase {
            Phase::Ending { op, .. } | Phase::Moving { op, .. } => op,
            Phase::Dragging { .. } => Op::Pop,
            Phase::Rest { .. } => return (None, None),
        };
        let pushed = (op == Op::Push) == completed;
        let by_person = std::mem::take(&mut self.by_person);
        self.phase = Phase::Rest { pushed };
        if by_person {
            self.wanted = pushed;
        }
        let ended = Ended { pushed, by_person };
        (Some(ended), self.begin_if_needed(false))
    }
}

fn shown(op: Op, percent: f32) -> f32 {
    match op {
        Op::Push => percent,
        Op::Pop => 1. - percent,
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn run(navigator: &mut Navigator) -> Vec<Frame> {
        let start = Instant::now();
        let mut frames = Vec::new();
        for i in 0..400 {
            let frame = navigator.frame(start + Duration::from_millis(i * 8));
            frames.push(frame);
            if frame.end.is_some() {
                break;
            }
        }
        frames
    }

    #[test]
    fn a_push_runs_from_the_list_to_the_page_and_waits_for_uikit() {
        let mut nav = Navigator::default();
        assert_eq!(nav.want(true), Some(Op::Push));
        let frames = run(&mut nav);
        let first = frames.first().unwrap();
        assert_eq!(
            first.shown, 0.,
            "the first frame starts the clock at the list"
        );
        let last = frames.last().unwrap();
        assert_eq!(last.end, Some(true));
        assert_eq!(last.shown, 1.);
        assert!(frames.windows(2).all(|w| w[1].shown >= w[0].shown));
        assert!(!nav.is_pushed(), "pushed only once UIKit says so");
        assert_eq!(
            nav.transition_ended(true),
            (
                Some(Ended {
                    pushed: true,
                    by_person: false
                }),
                None
            )
        );
        assert!(nav.is_pushed());
        assert_eq!(
            nav.frame(Instant::now()),
            Frame {
                shown: 1.,
                ..Default::default()
            }
        );
    }

    #[test]
    fn a_push_settles_within_half_a_second() {
        let mut nav = Navigator::default();
        nav.want(true);
        let frames = run(&mut nav);
        let near = frames.iter().position(|f| f.shown > 0.99).unwrap();
        assert!(near * 8 < 500, "{near} frames");
    }

    #[test]
    fn a_wish_made_mid_transition_waits_and_then_runs() {
        let mut nav = Navigator::default();
        nav.want(true);
        assert_eq!(nav.want(false), None);
        run(&mut nav);
        let (ended, next) = nav.transition_ended(true);
        assert_eq!(ended.map(|e| e.pushed), Some(true));
        assert_eq!(next, Some(Op::Pop));
    }

    #[test]
    fn wanting_where_it_already_is_does_nothing() {
        let mut nav = Navigator::default();
        assert_eq!(nav.want(false), None);
        nav.restore(true);
        assert_eq!(nav.want(true), None);
        assert!(nav.is_pushed());
    }

    #[test]
    fn only_a_pushed_page_can_be_swiped_back() {
        let mut nav = Navigator::default();
        assert!(!nav.drag_began());
        nav.want(true);
        assert!(!nav.drag_began(), "not while the push is moving");
        nav.restore(true);
        assert!(nav.drag_began());
    }

    #[test]
    fn a_short_slow_swipe_springs_back_and_keeps_the_page() {
        let mut nav = Navigator::default();
        nav.restore(true);
        nav.drag_began();
        nav.drag_moved(0.2, 0.1);
        assert_eq!(nav.frame(Instant::now()).shown, 0.8);
        nav.drag_ended(false);
        let last = *run(&mut nav).last().unwrap();
        assert_eq!(last.end, Some(false));
        assert_eq!(last.shown, 1.);
        let (ended, _) = nav.transition_ended(false);
        assert_eq!(
            ended,
            Some(Ended {
                pushed: true,
                by_person: true
            })
        );
        assert!(nav.is_pushed());
    }

    #[test]
    fn a_short_flick_goes_back() {
        let mut nav = Navigator::default();
        nav.restore(true);
        nav.drag_began();
        nav.drag_moved(0.15, 2.5);
        nav.drag_ended(false);
        let frames = run(&mut nav);
        assert_eq!(frames.last().unwrap().end, Some(true));
        assert!(
            frames[1].shown < 0.85 - 0.01,
            "the page keeps the finger's speed on release"
        );
        let (ended, _) = nav.transition_ended(true);
        assert_eq!(
            ended,
            Some(Ended {
                pushed: false,
                by_person: true
            })
        );
        assert!(nav.is_root());
    }

    #[test]
    fn a_long_swipe_flicked_back_stays() {
        assert!(!release_completes(0.7, -2.));
        assert!(release_completes(0.6, 0.));
        assert!(!release_completes(0.4, 0.));
    }

    #[test]
    fn a_cancelled_gesture_never_goes_back() {
        let mut nav = Navigator::default();
        nav.restore(true);
        nav.drag_began();
        nav.drag_moved(0.9, 3.);
        nav.drag_ended(true);
        assert_eq!(run(&mut nav).last().unwrap().end, Some(false));
    }

    #[test]
    fn the_back_button_pops_and_is_reported_as_a_person() {
        let mut nav = Navigator::default();
        nav.restore(true);
        nav.uikit_popped();
        run(&mut nav);
        let (ended, next) = nav.transition_ended(true);
        assert_eq!(
            ended,
            Some(Ended {
                pushed: false,
                by_person: true
            })
        );
        assert_eq!(
            next, None,
            "the app is not asked to push back what a person left"
        );
    }

    #[test]
    fn an_app_pop_is_not_reported_as_a_person() {
        let mut nav = Navigator::default();
        nav.restore(true);
        assert_eq!(nav.want(false), Some(Op::Pop));
        run(&mut nav);
        let (ended, _) = nav.transition_ended(true);
        assert_eq!(ended.map(|e| e.by_person), Some(false));
    }

    #[test]
    fn the_settle_carries_its_velocity_and_lands_exactly() {
        let start = Instant::now();
        let mut fling = Settle::new(PUSH, 0.3, 1., 4.);
        let mut still = Settle::new(PUSH, 0.3, 1., 0.);
        fling.sample(start);
        still.sample(start);
        let at = start + Duration::from_millis(16);
        assert!(fling.sample(at).0 > still.sample(at).0);
        assert_eq!(fling.sample(start + Duration::from_secs(3)), (1., true));
    }

    #[test]
    fn a_settle_over_its_limit_lands() {
        let start = Instant::now();
        let mut broken = Settle::new(PUSH, 0., 1., f32::NAN);
        broken.sample(start);
        assert_eq!(broken.sample(start + LONGEST), (1., true));
    }
}
