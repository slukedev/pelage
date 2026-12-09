//! A window's toasts: one shown at a time, the rest queued, each timed while not hovered.

use std::collections::VecDeque;
use std::time::{Duration, Instant};

use gpui::SharedString;

#[derive(Copy, Clone, PartialEq, Eq, Hash, Debug, Default)]
pub enum ToastPriority {
    #[default]
    Normal,
    /// Shown at once; the toast it displaces waits at the front of the queue with the time it
    /// had left.
    High,
}

pub struct Entry<T> {
    pub title: SharedString,
    pub priority: ToastPriority,
    /// `None` stays until dismissed.
    pub timeout: Option<Duration>,
    pub payload: T,
}

pub struct Shown<T> {
    pub entry: Entry<T>,
    /// Distinct for every toast shown, so its views are never reused for the next.
    pub serial: u64,
    pub since: Instant,
    left: Option<Duration>,
    running: Option<Instant>,
}

/// The least a displaced toast shows for when it comes back, so it can still be read.
const MIN_RESUMED: Duration = Duration::from_secs(1);

impl<T> Shown<T> {
    /// When it expires; `None` while paused, untimed, or timed past what an `Instant` holds.
    pub fn deadline(&self) -> Option<Instant> {
        self.running?.checked_add(self.left?)
    }

    /// Its entry, timed for the time it had left.
    fn resumed(self, now: Instant) -> Entry<T> {
        let left = match (self.left, self.running) {
            (Some(left), Some(since)) => {
                Some(left.saturating_sub(now.saturating_duration_since(since)))
            }
            (left, _) => left,
        };
        Entry {
            timeout: left.map(|left| left.max(MIN_RESUMED)),
            ..self.entry
        }
    }
}

pub struct Leaving<T> {
    pub entry: Entry<T>,
    pub serial: u64,
    pub since: Instant,
}

pub struct ToastQueue<T> {
    shown: Option<Shown<T>>,
    waiting: VecDeque<Entry<T>>,
    leaving: Option<Leaving<T>>,
    hovered: bool,
    serial: u64,
}

impl<T> Default for ToastQueue<T> {
    fn default() -> Self {
        Self {
            shown: None,
            waiting: VecDeque::new(),
            leaving: None,
            hovered: false,
            serial: 0,
        }
    }
}

/// More than this waiting and the oldest is dropped: a burst must not keep the screen busy.
const MAX_WAITING: usize = 8;

impl<T> ToastQueue<T> {
    pub fn shown(&self) -> Option<&Shown<T>> {
        self.shown.as_ref()
    }

    pub fn leaving(&self) -> Option<&Leaving<T>> {
        self.leaving.as_ref()
    }

    pub fn is_idle(&self) -> bool {
        self.shown.is_none() && self.leaving.is_none() && self.waiting.is_empty()
    }

    /// The same title as the shown toast replaces it in place, its timer restarted; the same
    /// title as a waiting one takes its place in the queue.
    pub fn push(&mut self, entry: Entry<T>, now: Instant) {
        if let Some(shown) = self.shown.as_mut().filter(|s| s.entry.title == entry.title) {
            shown.left = entry.timeout;
            shown.running = (!self.hovered).then_some(now);
            shown.entry = entry;
            return;
        }
        if let Some(waiting) = self.waiting.iter_mut().find(|w| w.title == entry.title) {
            *waiting = entry;
            return;
        }
        match (&self.shown, entry.priority) {
            (None, _) => self.show(entry, now),
            (Some(_), ToastPriority::High) => {
                if let Some(displaced) = self.shown.take() {
                    self.trim(MAX_WAITING - 1);
                    self.waiting.push_front(displaced.resumed(now));
                }
                self.show(entry, now);
            }
            (Some(_), ToastPriority::Normal) => {
                self.waiting.push_back(entry);
                self.trim(MAX_WAITING);
            }
        }
    }

    /// Drops the oldest waiting toasts down to `len`.
    fn trim(&mut self, len: usize) {
        while self.waiting.len() > len {
            self.waiting.pop_front();
        }
    }

    /// Dismisses toast `serial` if it is the one shown; whether it was. A leaving toast's
    /// controls can still be clicked, and must not act twice.
    pub fn dismiss_shown(&mut self, serial: u64, now: Instant) -> bool {
        if self
            .shown
            .as_ref()
            .is_none_or(|shown| shown.serial != serial)
        {
            return false;
        }
        self.dismiss(now);
        true
    }

    /// The pointer over the toast stops its clock; leaving it resumes with the time it had left.
    /// With nothing shown there is nothing under the pointer, and the next toast starts timed.
    pub fn hover(&mut self, hovered: bool, now: Instant) {
        let Some(shown) = self.shown.as_mut() else {
            return;
        };
        self.hovered = hovered;
        match (hovered, shown.running) {
            (true, Some(since)) => {
                shown.left = shown
                    .left
                    .map(|left| left.saturating_sub(now.saturating_duration_since(since)));
                shown.running = None;
            }
            (false, None) => shown.running = Some(now),
            _ => {}
        }
    }

    pub fn deadline(&self) -> Option<Instant> {
        self.shown.as_ref()?.deadline()
    }

    /// Dismisses the shown toast once its time is up; whether anything changed.
    pub fn expire(&mut self, now: Instant) -> bool {
        if self.deadline().is_some_and(|deadline| deadline <= now) {
            self.dismiss(now);
            return true;
        }
        false
    }

    /// The shown toast starts leaving and the next waiting one, if any, comes in.
    pub fn dismiss(&mut self, now: Instant) {
        let Some(shown) = self.shown.take() else {
            return;
        };
        self.leaving = Some(Leaving {
            entry: shown.entry,
            serial: shown.serial,
            since: now,
        });
        // The pointer is over the old toast, not the new one.
        self.hovered = false;
        if let Some(next) = self.waiting.pop_front() {
            self.show(next, now);
        }
    }

    /// Forgets the leaving toast once its exit has run `exit`.
    pub fn settle(&mut self, exit: Duration, now: Instant) -> bool {
        let done = self
            .leaving
            .as_ref()
            .is_some_and(|leaving| now.saturating_duration_since(leaving.since) >= exit);
        if done {
            self.leaving = None;
        }
        done
    }

    fn show(&mut self, entry: Entry<T>, now: Instant) {
        self.serial += 1;
        self.shown = Some(Shown {
            left: entry.timeout,
            running: (!self.hovered).then_some(now),
            entry,
            serial: self.serial,
            since: now,
        });
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn entry(
        title: impl Into<SharedString>,
        secs: Option<u64>,
        priority: ToastPriority,
    ) -> Entry<u8> {
        Entry {
            title: title.into(),
            priority,
            timeout: secs.map(Duration::from_secs),
            payload: 0,
        }
    }

    fn title<T>(queue: &ToastQueue<T>) -> Option<&str> {
        queue.shown().map(|shown| shown.entry.title.as_ref())
    }

    #[test]
    fn one_at_a_time_in_order() {
        let t0 = Instant::now();
        let mut queue = ToastQueue::default();
        queue.push(entry("a", Some(5), ToastPriority::Normal), t0);
        queue.push(entry("b", Some(5), ToastPriority::Normal), t0);
        assert_eq!(title(&queue), Some("a"));
        assert!(!queue.expire(t0 + Duration::from_secs(4)));
        assert!(queue.expire(t0 + Duration::from_secs(5)));
        assert_eq!(title(&queue), Some("b"));
        assert_eq!(queue.leaving().map(|l| l.entry.title.as_ref()), Some("a"));
        assert!(queue.expire(t0 + Duration::from_secs(10)));
        assert!(title(&queue).is_none());
        assert!(queue.settle(Duration::from_millis(200), t0 + Duration::from_secs(11)));
        assert!(queue.is_idle());
    }

    #[test]
    fn the_same_title_replaces_and_restarts_the_clock() {
        let t0 = Instant::now();
        let mut queue = ToastQueue::default();
        queue.push(entry("saved", Some(5), ToastPriority::Normal), t0);
        let serial = queue.shown().unwrap().serial;
        queue.push(
            entry("saved", Some(5), ToastPriority::Normal),
            t0 + Duration::from_secs(4),
        );
        assert_eq!(queue.shown().unwrap().serial, serial);
        assert!(!queue.expire(t0 + Duration::from_secs(6)));
        assert!(queue.expire(t0 + Duration::from_secs(9)));
    }

    #[test]
    fn the_same_title_while_waiting_keeps_one_place() {
        let t0 = Instant::now();
        let mut queue = ToastQueue::default();
        queue.push(entry("a", Some(1), ToastPriority::Normal), t0);
        queue.push(entry("b", Some(1), ToastPriority::Normal), t0);
        queue.push(entry("b", Some(3), ToastPriority::Normal), t0);
        queue.dismiss(t0);
        assert_eq!(title(&queue), Some("b"));
        assert_eq!(queue.deadline(), Some(t0 + Duration::from_secs(3)));
        queue.dismiss(t0);
        assert!(title(&queue).is_none());
    }

    #[test]
    fn high_priority_displaces_to_the_front() {
        let t0 = Instant::now();
        let mut queue = ToastQueue::default();
        queue.push(entry("a", Some(5), ToastPriority::Normal), t0);
        queue.push(entry("b", Some(5), ToastPriority::Normal), t0);
        queue.push(entry("urgent", Some(5), ToastPriority::High), t0);
        assert_eq!(title(&queue), Some("urgent"));
        queue.dismiss(t0);
        assert_eq!(title(&queue), Some("a"));
    }

    #[test]
    fn a_displaced_toast_survives_a_full_queue_with_its_time_left() {
        let t0 = Instant::now();
        let s = Duration::from_secs;
        let mut queue = ToastQueue::default();
        for i in 0..9 {
            queue.push(entry(format!("t{i}"), Some(5), ToastPriority::Normal), t0);
        }
        assert_eq!(queue.waiting.len(), MAX_WAITING);
        queue.push(entry("urgent", Some(5), ToastPriority::High), t0 + s(3));
        assert_eq!(title(&queue), Some("urgent"));
        assert_eq!(queue.waiting.len(), MAX_WAITING);
        assert_eq!(queue.waiting.front().map(|e| e.title.as_ref()), Some("t0"));
        assert_eq!(queue.waiting.get(1).map(|e| e.title.as_ref()), Some("t2"));
        queue.dismiss(t0 + s(4));
        assert_eq!(title(&queue), Some("t0"));
        assert_eq!(queue.deadline(), Some(t0 + s(6)));
    }

    #[test]
    fn a_nearly_spent_toast_comes_back_long_enough_to_read() {
        let t0 = Instant::now();
        let mut queue = ToastQueue::default();
        queue.push(entry("a", Some(5), ToastPriority::Normal), t0);
        let late = t0 + Duration::from_millis(4900);
        queue.push(entry("urgent", None, ToastPriority::High), late);
        queue.dismiss(late);
        assert_eq!(queue.deadline(), Some(late + MIN_RESUMED));
    }

    #[test]
    fn a_toast_is_dismissed_once_by_its_own_serial() {
        let t0 = Instant::now();
        let mut queue = ToastQueue::default();
        queue.push(entry("a", Some(5), ToastPriority::Normal), t0);
        queue.push(entry("b", Some(5), ToastPriority::Normal), t0);
        let a = queue.shown().unwrap().serial;
        assert!(queue.dismiss_shown(a, t0));
        assert_eq!(title(&queue), Some("b"));
        assert!(!queue.dismiss_shown(a, t0));
        assert_eq!(title(&queue), Some("b"));
    }

    #[test]
    fn hovering_pauses_the_clock() {
        let t0 = Instant::now();
        let s = Duration::from_secs;
        let mut queue = ToastQueue::default();
        queue.push(entry("a", Some(5), ToastPriority::Normal), t0);
        queue.hover(true, t0 + s(2));
        assert_eq!(queue.deadline(), None);
        assert!(!queue.expire(t0 + s(60)));
        queue.hover(false, t0 + s(60));
        assert_eq!(queue.deadline(), Some(t0 + s(63)));
        assert!(queue.expire(t0 + s(63)));
    }

    #[test]
    fn a_timeout_past_the_end_of_time_never_expires() {
        let t0 = Instant::now();
        let mut queue = ToastQueue::default();
        queue.push(
            Entry {
                timeout: Some(Duration::MAX),
                ..entry("a", None, ToastPriority::Normal)
            },
            t0,
        );
        assert_eq!(queue.deadline(), None);
        assert!(!queue.expire(t0 + Duration::from_secs(3600)));
        queue.push(entry("b", None, ToastPriority::High), t0);
        queue.dismiss(t0);
        assert_eq!(title(&queue), Some("a"));
        assert_eq!(queue.deadline(), None);
    }

    #[test]
    fn untimed_toasts_stay_until_dismissed() {
        let t0 = Instant::now();
        let mut queue = ToastQueue::default();
        queue.push(entry("a", None, ToastPriority::Normal), t0);
        assert_eq!(queue.deadline(), None);
        assert!(!queue.expire(t0 + Duration::from_secs(3600)));
        queue.dismiss(t0);
        assert!(queue.shown().is_none());
    }

    #[test]
    fn a_burst_is_bounded() {
        let t0 = Instant::now();
        let mut queue = ToastQueue::default();
        for i in 0..20 {
            queue.push(entry(format!("t{i}"), Some(1), ToastPriority::Normal), t0);
        }
        assert_eq!(title(&queue), Some("t0"));
        assert_eq!(queue.waiting.len(), MAX_WAITING);
        assert_eq!(queue.waiting.front().map(|e| e.title.as_ref()), Some("t12"));
    }

    mod properties {
        use proptest::prelude::*;

        use super::*;

        #[derive(Clone, Debug)]
        enum Op {
            Push(u8, Option<u64>, bool),
            Hover(bool),
            Dismiss,
            DismissShown,
            Wait(u64),
        }

        fn ops() -> impl Strategy<Value = Vec<Op>> {
            let op = prop_oneof![
                4 => (0u8..12, prop::option::of(0u64..10_000), any::<bool>())
                    .prop_map(|(title, ms, high)| Op::Push(title, ms, high)),
                1 => any::<bool>().prop_map(Op::Hover),
                1 => Just(Op::Dismiss),
                1 => Just(Op::DismissShown),
                2 => (0u64..6_000).prop_map(Op::Wait),
            ];
            prop::collection::vec(op, 0..60)
        }

        proptest! {
            /// Whatever is pushed, hovered, dismissed or waited out: one toast is shown while any
            /// wait, the queue stays bounded and free of repeats, serials only grow, and the
            /// clock runs only while the toast is shown, timed and not hovered.
            #[test]
            fn the_queue_keeps_its_rules(ops in ops()) {
                let mut queue = ToastQueue::default();
                let mut now = Instant::now();
                let mut hovered = false;
                let mut last_serial = 0;
                for op in ops {
                    match op {
                        Op::Push(title, ms, high) => {
                            let priority = if high { ToastPriority::High } else { ToastPriority::Normal };
                            queue.push(Entry {
                                title: format!("t{title}").into(),
                                priority,
                                timeout: ms.map(Duration::from_millis),
                                payload: (),
                            }, now);
                        }
                        Op::Hover(over) => {
                            hovered = over && queue.shown().is_some();
                            queue.hover(over, now);
                        }
                        Op::Dismiss => {
                            queue.dismiss(now);
                            hovered = false;
                        }
                        Op::DismissShown => {
                            if let Some(serial) = queue.shown().map(|shown| shown.serial) {
                                prop_assert!(queue.dismiss_shown(serial, now));
                                prop_assert!(!queue.dismiss_shown(serial, now));
                                hovered = false;
                            }
                        }
                        Op::Wait(ms) => {
                            now += Duration::from_millis(ms);
                            if queue.expire(now) {
                                hovered = false;
                            }
                        }
                    }
                    prop_assert!(queue.waiting.len() <= MAX_WAITING);
                    prop_assert!(queue.shown().is_some() || queue.waiting.is_empty());
                    let mut titles: Vec<&str> = queue.waiting.iter().map(|w| w.title.as_ref()).collect();
                    titles.extend(queue.shown().map(|shown| shown.entry.title.as_ref()));
                    let count = titles.len();
                    titles.sort_unstable();
                    titles.dedup();
                    prop_assert_eq!(titles.len(), count);
                    if let Some(shown) = queue.shown() {
                        prop_assert!(shown.serial >= last_serial);
                        last_serial = shown.serial;
                        let timed = shown.entry.timeout.is_some();
                        prop_assert_eq!(queue.deadline().is_some(), timed && !hovered);
                        if let Some(deadline) = queue.deadline() {
                            prop_assert!(deadline >= now);
                        }
                    } else {
                        prop_assert_eq!(queue.deadline(), None);
                    }
                }
            }
        }
    }
}
