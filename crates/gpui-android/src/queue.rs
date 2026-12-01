//! The run queue behind both executors. `gpui::queue` is not compiled for Android, so the
//! dispatcher keeps its own: three lanes, served in a fixed weighted cycle so a busy high lane
//! never starves the others.

use gpui::Priority;
use std::collections::VecDeque;

/// Lanes in the order of [`CYCLE`]'s indices.
const HIGH: usize = 0;
const MEDIUM: usize = 1;
const LOW: usize = 2;

/// Six high, three medium, one low: `scheduler::Priority::weight`'s 60/30/10.
const CYCLE: [usize; 10] = [
    HIGH, MEDIUM, HIGH, HIGH, MEDIUM, HIGH, LOW, HIGH, MEDIUM, HIGH,
];

pub(crate) struct PriorityQueue<T> {
    lanes: [VecDeque<T>; 3],
    turn: usize,
}

impl<T> Default for PriorityQueue<T> {
    fn default() -> Self {
        Self {
            lanes: [VecDeque::new(), VecDeque::new(), VecDeque::new()],
            turn: 0,
        }
    }
}

impl<T> PriorityQueue<T> {
    pub(crate) fn push(&mut self, priority: Priority, item: T) {
        let lane = match priority {
            Priority::RealtimeAudio | Priority::High => HIGH,
            Priority::Medium => MEDIUM,
            Priority::Low => LOW,
        };
        self.lanes[lane].push_back(item);
    }

    /// The next item: the lane whose turn it is, else the busiest-weighted lane that has one.
    pub(crate) fn pop(&mut self) -> Option<T> {
        for step in 0..CYCLE.len() {
            let lane = CYCLE[(self.turn + step) % CYCLE.len()];
            if let Some(item) = self.lanes[lane].pop_front() {
                self.turn = (self.turn + step + 1) % CYCLE.len();
                return Some(item);
            }
        }
        None
    }

    pub(crate) fn is_empty(&self) -> bool {
        self.lanes.iter().all(VecDeque::is_empty)
    }

    #[cfg(test)]
    fn len(&self) -> usize {
        self.lanes.iter().map(VecDeque::len).sum()
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn pop_returns_items_of_one_lane_in_fifo_order() {
        let mut queue = PriorityQueue::default();
        for item in 0..5 {
            queue.push(Priority::Medium, item);
        }
        let popped: Vec<_> = std::iter::from_fn(|| queue.pop()).collect();
        assert_eq!(popped, vec![0, 1, 2, 3, 4]);
    }

    #[test]
    fn high_lane_is_served_first_on_an_empty_cycle() {
        let mut queue = PriorityQueue::default();
        queue.push(Priority::Low, "low");
        queue.push(Priority::Medium, "medium");
        queue.push(Priority::High, "high");
        assert_eq!(queue.pop(), Some("high"));
    }

    #[test]
    fn low_lane_is_not_starved_by_a_busy_high_lane() {
        let mut queue = PriorityQueue::default();
        for _ in 0..100 {
            queue.push(Priority::High, "high");
        }
        queue.push(Priority::Low, "low");
        let position = std::iter::from_fn(|| queue.pop())
            .position(|item| item == "low")
            .expect("low item is served");
        assert!(position < CYCLE.len(), "low served at {position}");
    }

    #[test]
    fn realtime_items_share_the_high_lane() {
        let mut queue = PriorityQueue::default();
        queue.push(Priority::Low, 1);
        queue.push(Priority::RealtimeAudio, 2);
        assert_eq!(queue.pop(), Some(2));
    }

    #[test]
    fn queue_is_empty_after_every_item_is_popped() {
        let mut queue = PriorityQueue::default();
        queue.push(Priority::High, ());
        queue.push(Priority::Low, ());
        assert_eq!(queue.len(), 2);
        while queue.pop().is_some() {}
        assert!(queue.is_empty());
    }
}
