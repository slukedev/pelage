//! A tab's stack of pages, where it is and where it is going: a push or pop between two stacks,
//! moved by the same spring and finger as the sidebar's page. UIKit's transition is scrubbed to
//! its progress every frame, so the bar and GPUI's pages move as one.

#![cfg_attr(not(target_os = "ios"), allow(dead_code))]

use std::time::Instant;

use super::navigator::{Frame, Op, PUSH, Settle, release_completes};

/// How UIKit moves from one stack to another: a pop when the new top was already in the stack,
/// a push otherwise.
pub fn op_between<K: PartialEq>(from: &[K], to: &[K]) -> Op {
    match to.last() {
        Some(top) if from.contains(top) => Op::Pop,
        _ => Op::Push,
    }
}

/// What the controller does to UIKit's stack now.
#[derive(Clone, PartialEq, Eq, Debug)]
pub enum Begin<K> {
    /// An animated push or pop to this stack, scrubbed from the frames that follow.
    Animate { op: Op, to: Vec<K> },
    /// The top page stays: the pages under it change without a transition.
    Replace(Vec<K>),
}

#[derive(Clone, Debug)]
enum Phase<K> {
    Rest,
    Moving {
        op: Op,
        to: Vec<K>,
        settle: Settle,
        completes: bool,
    },
    Dragging {
        to: Vec<K>,
        progress: f32,
        velocity: f32,
    },
    /// UIKit was told to finish or cancel and has not yet said it is done.
    Ending {
        op: Op,
        to: Vec<K>,
        completed: bool,
    },
}

/// The pages to draw: `top` over `under`, `top` covering `shown` of the width (1 at rest).
#[derive(Clone, PartialEq, Debug)]
pub struct Visible<K> {
    pub under: Option<K>,
    pub top: K,
    pub shown: f32,
}

/// What ended: the stack UIKit now shows, and whether a person moved it.
#[derive(Clone, PartialEq, Eq, Debug)]
pub struct Ended<K> {
    pub stack: Vec<K>,
    pub by_person: bool,
}

#[derive(Clone, Debug)]
pub struct StackNavigator<K> {
    phase: Phase<K>,
    current: Vec<K>,
    wanted: Vec<K>,
    by_person: bool,
    shown: f32,
}

impl<K: Clone + PartialEq> StackNavigator<K> {
    /// A stack resting on its root page.
    pub fn new(root: K) -> Self {
        Self {
            phase: Phase::Rest,
            current: vec![root.clone()],
            wanted: vec![root],
            by_person: false,
            shown: 1.,
        }
    }

    pub fn current(&self) -> &[K] {
        &self.current
    }

    pub fn wanted(&self) -> &[K] {
        &self.wanted
    }

    pub fn is_rest(&self) -> bool {
        matches!(self.phase, Phase::Rest)
    }

    /// At rest with a page over the root, so the back button, edge and keys can pop.
    pub fn can_go_back(&self) -> bool {
        self.is_rest() && self.current.len() > 1
    }

    /// Sets the stack without a transition, as before anything is shown.
    pub fn restore(&mut self, stack: Vec<K>) {
        if stack.is_empty() {
            return;
        }
        self.wanted = stack.clone();
        self.current = stack;
        self.phase = Phase::Rest;
        self.shown = 1.;
    }

    /// The app wants `stack` (root first). A wish made mid-transition waits for it to end.
    pub fn want(&mut self, stack: Vec<K>) -> Option<Begin<K>> {
        if stack.is_empty() {
            return None;
        }
        self.wanted = stack;
        self.begin_if_needed(false)
    }

    /// A person asked to go back (the back button or a key).
    pub fn back(&mut self) -> Option<Begin<K>> {
        if !self.can_go_back() {
            return None;
        }
        self.wanted = self.current[..self.current.len() - 1].to_vec();
        self.begin_if_needed(true)
    }

    /// UIKit began a pop this navigator did not ask for, to the page `to`: the back button's
    /// menu of earlier pages.
    pub fn uikit_popped(&mut self, to: &K) {
        if !self.is_rest() {
            return;
        }
        let Some(index) = self.current.iter().position(|key| key == to) else {
            return;
        };
        if index + 1 == self.current.len() {
            return;
        }
        let stack = self.current[..=index].to_vec();
        self.wanted = stack.clone();
        self.start(Op::Pop, stack, true);
    }

    fn begin_if_needed(&mut self, by_person: bool) -> Option<Begin<K>> {
        if !self.is_rest() || self.current == self.wanted {
            return None;
        }
        let to = self.wanted.clone();
        if to.last() == self.current.last() {
            self.current = to.clone();
            return Some(Begin::Replace(to));
        }
        let op = op_between(&self.current, &to);
        self.start(op, to.clone(), by_person);
        Some(Begin::Animate { op, to })
    }

    fn start(&mut self, op: Op, to: Vec<K>, by_person: bool) {
        self.by_person = by_person;
        self.phase = Phase::Moving {
            op,
            to,
            settle: Settle::new(PUSH, 0., 1., 0.),
            completes: true,
        };
    }

    /// An edge swipe began. Returns whether it may go back; the caller then pops UIKit.
    pub fn drag_began(&mut self) -> bool {
        if !self.can_go_back() {
            return false;
        }
        self.by_person = true;
        self.phase = Phase::Dragging {
            to: self.current[..self.current.len() - 1].to_vec(),
            progress: 0.,
            velocity: 0.,
        };
        true
    }

    /// The finger moved: `progress` is the pop's completion, `velocity` its rate per second.
    pub fn drag_moved(&mut self, progress: f32, velocity: f32) {
        if let Phase::Dragging {
            progress: held,
            velocity: speed,
            ..
        } = &mut self.phase
        {
            *held = progress.clamp(0., 1.);
            *speed = velocity;
        }
    }

    /// The finger lifted: the pop completes or springs back, carrying the finger's velocity.
    pub fn drag_ended(&mut self, cancelled: bool) {
        let Phase::Dragging {
            to,
            progress,
            velocity,
        } = &self.phase
        else {
            return;
        };
        let completes = !cancelled && release_completes(*progress, *velocity);
        let target = if completes { 1. } else { 0. };
        self.phase = Phase::Moving {
            op: Op::Pop,
            to: to.clone(),
            settle: Settle::new(PUSH, *progress, target, *velocity),
            completes,
        };
    }

    /// Samples the move at `now`.
    pub fn frame(&mut self, now: Instant) -> Frame {
        let frame = match &mut self.phase {
            Phase::Rest => Frame {
                shown: 1.,
                ..Frame::default()
            },
            Phase::Dragging { progress, .. } => Frame {
                percent: Some(*progress),
                shown: 1. - *progress,
                ..Frame::default()
            },
            Phase::Moving {
                op,
                to,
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
                    let to = std::mem::take(to);
                    self.phase = Phase::Ending {
                        op,
                        to,
                        completed: completes,
                    };
                }
                frame
            }
            Phase::Ending { op, completed, .. } => Frame {
                shown: shown(*op, if *completed { 1. } else { 0. }),
                ..Frame::default()
            },
        };
        self.shown = frame.shown;
        frame
    }

    /// The pages the last frame drew, and how far the top one covers the other.
    pub fn visible(&self) -> Visible<K> {
        let top_of = |stack: &[K]| stack.last().cloned();
        let current = top_of(&self.current).expect("a stack always holds its root");
        let (op, to) = match &self.phase {
            Phase::Rest => {
                return Visible {
                    under: None,
                    top: current,
                    shown: 1.,
                };
            }
            Phase::Dragging { to, .. } => (Op::Pop, to),
            Phase::Moving { op, to, .. } | Phase::Ending { op, to, .. } => (*op, to),
        };
        let other = top_of(to).unwrap_or_else(|| current.clone());
        let (top, under) = match op {
            Op::Push => (other, current),
            Op::Pop => (current, other),
        };
        Visible {
            under: Some(under),
            top,
            shown: self.shown,
        }
    }

    /// How deep `key` sits in the stack it is drawn in: the one shown, or the one moved to.
    pub fn depth_of(&self, key: &K) -> usize {
        let to = match &self.phase {
            Phase::Rest => None,
            Phase::Moving { to, .. } | Phase::Dragging { to, .. } | Phase::Ending { to, .. } => {
                Some(to)
            }
        };
        self.current
            .iter()
            .position(|held| held == key)
            .or_else(|| to.and_then(|to| to.iter().position(|held| held == key)))
            .unwrap_or(0)
    }

    /// UIKit finished the transition. Returns what ended and what to begin next, when the app
    /// changed its mind meanwhile.
    pub fn transition_ended(&mut self, completed: bool) -> (Option<Ended<K>>, Option<Begin<K>>) {
        let to = match std::mem::replace(&mut self.phase, Phase::Rest) {
            Phase::Rest => return (None, None),
            Phase::Moving { to, .. } | Phase::Ending { to, .. } | Phase::Dragging { to, .. } => to,
        };
        self.shown = 1.;
        if completed && !to.is_empty() {
            self.current = to;
        }
        let by_person = std::mem::take(&mut self.by_person);
        if by_person {
            self.wanted = self.current.clone();
        }
        let ended = Ended {
            stack: self.current.clone(),
            by_person,
        };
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
    use std::time::Duration;

    use super::*;

    fn run(nav: &mut StackNavigator<&'static str>) -> Vec<Frame> {
        let start = Instant::now();
        let mut frames = Vec::new();
        for i in 0..400 {
            let frame = nav.frame(start + Duration::from_millis(i * 8));
            frames.push(frame);
            if frame.end.is_some() {
                break;
            }
        }
        frames
    }

    #[test]
    fn uikit_pops_to_a_page_already_in_the_stack_and_pushes_otherwise() {
        assert_eq!(op_between(&["a", "b"], &["a"]), Op::Pop);
        assert_eq!(op_between(&["a"], &["a", "b"]), Op::Push);
        assert_eq!(op_between(&["a", "b"], &["a", "c"]), Op::Push);
    }

    #[test]
    fn a_push_draws_the_new_page_over_the_old_and_lands_when_uikit_says() {
        let mut nav = StackNavigator::new("root");
        assert_eq!(
            nav.want(vec!["root", "item"]),
            Some(Begin::Animate {
                op: Op::Push,
                to: vec!["root", "item"]
            })
        );
        let frames = run(&mut nav);
        assert_eq!(frames.first().unwrap().shown, 0.);
        assert_eq!(frames.last().unwrap().end, Some(true));
        assert!(frames.windows(2).all(|w| w[1].shown >= w[0].shown));
        let visible = nav.visible();
        assert_eq!(visible.top, "item");
        assert_eq!(visible.under, Some("root"));
        assert_eq!(nav.current(), ["root"], "pushed only once UIKit says so");
        let (ended, next) = nav.transition_ended(true);
        assert_eq!(
            ended,
            Some(Ended {
                stack: vec!["root", "item"],
                by_person: false
            })
        );
        assert_eq!(next, None);
        assert_eq!(nav.visible().under, None);
    }

    #[test]
    fn a_pop_draws_the_leaving_page_over_the_one_it_uncovers() {
        let mut nav = StackNavigator::new("root");
        nav.restore(vec!["root", "a", "b"]);
        assert!(matches!(
            nav.back(),
            Some(Begin::Animate { op: Op::Pop, .. })
        ));
        let first = nav.frame(Instant::now());
        assert_eq!(first.shown, 1.);
        let visible = nav.visible();
        assert_eq!((visible.top, visible.under), ("b", Some("a")));
    }

    #[test]
    fn the_back_button_is_reported_as_a_person_and_becomes_the_wish() {
        let mut nav = StackNavigator::new("root");
        nav.restore(vec!["root", "a"]);
        nav.back();
        run(&mut nav);
        let (ended, _) = nav.transition_ended(true);
        assert!(ended.unwrap().by_person);
        assert_eq!(nav.wanted(), ["root"]);
    }

    #[test]
    fn a_wish_made_mid_transition_waits_and_then_runs() {
        let mut nav = StackNavigator::new("root");
        nav.want(vec!["root", "a"]);
        assert_eq!(nav.want(vec!["root", "a", "b"]), None);
        run(&mut nav);
        let (_, next) = nav.transition_ended(true);
        assert_eq!(
            next,
            Some(Begin::Animate {
                op: Op::Push,
                to: vec!["root", "a", "b"]
            })
        );
    }

    #[test]
    fn changing_only_the_pages_under_the_top_needs_no_transition() {
        let mut nav = StackNavigator::new("root");
        nav.restore(vec!["root", "a", "c"]);
        assert_eq!(
            nav.want(vec!["root", "b", "c"]),
            Some(Begin::Replace(vec!["root", "b", "c"]))
        );
        assert!(nav.is_rest());
        assert_eq!(nav.current(), ["root", "b", "c"]);
    }

    #[test]
    fn wanting_where_it_already_is_does_nothing() {
        let mut nav = StackNavigator::new("root");
        assert_eq!(nav.want(vec!["root"]), None);
        assert_eq!(nav.back(), None, "the root cannot go back");
    }

    #[test]
    fn a_short_slow_swipe_springs_back_and_keeps_the_page() {
        let mut nav = StackNavigator::new("root");
        nav.restore(vec!["root", "a"]);
        assert!(nav.drag_began());
        nav.drag_moved(0.2, 0.1);
        nav.drag_ended(false);
        let last = *run(&mut nav).last().unwrap();
        assert_eq!(last.end, Some(false));
        let (ended, _) = nav.transition_ended(false);
        assert_eq!(ended.unwrap().stack, vec!["root", "a"]);
    }

    #[test]
    fn a_flick_goes_back() {
        let mut nav = StackNavigator::new("root");
        nav.restore(vec!["root", "a"]);
        nav.drag_began();
        nav.drag_moved(0.2, 2.);
        nav.drag_ended(false);
        assert_eq!(run(&mut nav).last().unwrap().end, Some(true));
        let (ended, _) = nav.transition_ended(true);
        assert_eq!(
            ended,
            Some(Ended {
                stack: vec!["root"],
                by_person: true
            })
        );
    }

    #[test]
    fn the_back_menu_pops_to_the_page_picked() {
        let mut nav = StackNavigator::new("root");
        nav.restore(vec!["root", "a", "b", "c"]);
        nav.uikit_popped(&"a");
        run(&mut nav);
        let (ended, _) = nav.transition_ended(true);
        assert_eq!(ended.unwrap().stack, vec!["root", "a"]);
        assert_eq!(nav.wanted(), ["root", "a"]);
    }
}
