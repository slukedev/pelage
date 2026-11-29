use std::collections::HashMap;

/// Where Tab goes between islands: [`TERMINUS`] is GPUI's own window, the loop's start and end.
pub(crate) const TERMINUS: u64 = 0;

/// The sidebar's pane, outside the ring: Tab reaches it first from GPUI and Shift+Tab last.
pub(crate) const PANE: u64 = u64::MAX;

#[derive(Copy, Clone, PartialEq, Eq, Debug)]
pub(crate) enum Direction {
    Forward,
    Backward,
}

/// The Tab order `Host::commit` writes, one link at a time, as a map of successors.
#[derive(Clone, Default, Debug)]
pub(crate) struct FocusRing {
    next: HashMap<u64, u64>,
}

impl FocusRing {
    pub(crate) fn link(&mut self, from: u64, to: Option<u64>) {
        match to {
            Some(to) => {
                self.next.insert(from, to);
            }
            None => {
                self.next.remove(&from);
            }
        }
    }

    /// A retired island leaves the ring; its neighbours are relinked by the next commit.
    pub(crate) fn forget(&mut self, key: u64) {
        self.next.remove(&key);
        self.next.retain(|_, to| *to != key);
    }

    pub(crate) fn step(&self, from: u64, direction: Direction) -> Option<u64> {
        match direction {
            Direction::Forward => self.next.get(&from).copied(),
            Direction::Backward => self
                .next
                .iter()
                .find_map(|(key, to)| (*to == from).then_some(*key)),
        }
    }

    /// The first stop after `from` that `accepts`, the terminus always accepting; `None` when the
    /// ring is broken before it gets there.
    pub(crate) fn walk(
        &self,
        from: u64,
        direction: Direction,
        mut accepts: impl FnMut(u64) -> bool,
    ) -> Option<u64> {
        let mut at = from;
        for _ in 0..=self.next.len() {
            at = self.step(at, direction)?;
            if at == TERMINUS || accepts(at) {
                return Some(at);
            }
            if at == from {
                return None;
            }
        }
        None
    }

    pub(crate) fn is_empty(&self) -> bool {
        self.next.is_empty()
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn ring(order: &[u64]) -> FocusRing {
        let mut ring = FocusRing::default();
        let mut from = TERMINUS;
        for &key in order {
            ring.link(from, Some(key));
            from = key;
        }
        ring.link(from, Some(TERMINUS));
        ring
    }

    #[test]
    fn tab_walks_the_paint_order_and_returns_to_gpui() {
        let ring = ring(&[1, 2, 3]);
        assert_eq!(ring.walk(TERMINUS, Direction::Forward, |_| true), Some(1));
        assert_eq!(ring.walk(1, Direction::Forward, |_| true), Some(2));
        assert_eq!(ring.walk(3, Direction::Forward, |_| true), Some(TERMINUS));
        assert_eq!(ring.walk(1, Direction::Backward, |_| true), Some(TERMINUS));
        assert_eq!(ring.walk(TERMINUS, Direction::Backward, |_| true), Some(3));
    }

    #[test]
    fn islands_that_refuse_focus_are_skipped() {
        let ring = ring(&[1, 2, 3]);
        assert_eq!(ring.walk(1, Direction::Forward, |key| key != 2), Some(3));
        assert_eq!(
            ring.walk(TERMINUS, Direction::Forward, |_| false),
            Some(TERMINUS)
        );
    }

    #[test]
    fn a_forgotten_island_breaks_the_ring_until_relinked() {
        let mut ring = ring(&[1, 2, 3]);
        ring.forget(2);
        assert_eq!(ring.walk(1, Direction::Forward, |_| true), None);
        ring.link(1, Some(3));
        assert_eq!(ring.walk(1, Direction::Forward, |_| true), Some(3));
    }

    #[test]
    fn an_empty_ring_goes_nowhere() {
        let ring = FocusRing::default();
        assert!(ring.is_empty());
        assert_eq!(ring.walk(TERMINUS, Direction::Forward, |_| true), None);
    }

    #[test]
    fn a_cycle_without_the_terminus_ends() {
        let mut ring = FocusRing::default();
        ring.link(1, Some(2));
        ring.link(2, Some(1));
        assert_eq!(ring.walk(1, Direction::Forward, |_| false), None);
    }
}
