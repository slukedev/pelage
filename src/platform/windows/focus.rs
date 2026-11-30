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

/// Where the keyboard can rest: an island in the ring, or the `n`th GPUI-drawn card painted this
/// frame.
#[derive(Copy, Clone, PartialEq, Eq, Debug)]
pub(crate) enum Stop {
    Island(u64),
    Card(usize),
}

/// The first stop after `from` in `direction` that `accepts`, the terminus always accepting.
pub(crate) fn walk_stops(
    stops: &[Stop],
    from: Stop,
    direction: Direction,
    mut accepts: impl FnMut(Stop) -> bool,
) -> Option<Stop> {
    let at = stops.iter().position(|stop| *stop == from)?;
    let n = stops.len();
    (1..n).find_map(|step| {
        let stop = stops[match direction {
            Direction::Forward => (at + step) % n,
            Direction::Backward => (at + n - step) % n,
        }];
        (stop == Stop::Island(TERMINUS) || accepts(stop)).then_some(stop)
    })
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

    /// Every stop in Tab order from the terminus, each card after the island painted before it
    /// (`after`, by card); `None` while the ring is broken.
    pub(crate) fn stops(&self, after: &[u64]) -> Option<Vec<Stop>> {
        let mut islands = vec![TERMINUS];
        if !self.is_empty() {
            let mut at = TERMINUS;
            loop {
                at = self.step(at, Direction::Forward)?;
                if at == TERMINUS {
                    break;
                }
                if islands.contains(&at) {
                    return None;
                }
                islands.push(at);
            }
        }
        let cards_after = |island: u64| {
            after
                .iter()
                .enumerate()
                .filter(move |(_, after)| **after == island)
                .map(|(card, _)| Stop::Card(card))
        };
        let mut stops: Vec<Stop> = islands
            .iter()
            .flat_map(|&island| std::iter::once(Stop::Island(island)).chain(cards_after(island)))
            .collect();
        // After an island the ring lost: last, rather than unreachable.
        stops.extend(
            after
                .iter()
                .enumerate()
                .filter(|(_, after)| !islands.contains(after))
                .map(|(card, _)| Stop::Card(card)),
        );
        Some(stops)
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
    fn cards_sit_between_the_islands_painted_around_them() {
        let ring = ring(&[1, 2]);
        let stops = ring.stops(&[TERMINUS, 1, 1, 2]).unwrap();
        use Stop::{Card, Island};
        assert_eq!(
            stops,
            [
                Island(0),
                Card(0),
                Island(1),
                Card(1),
                Card(2),
                Island(2),
                Card(3)
            ]
        );
        let all = |_| true;
        assert_eq!(
            walk_stops(&stops, Island(0), Direction::Forward, all),
            Some(Card(0))
        );
        assert_eq!(
            walk_stops(&stops, Card(2), Direction::Forward, all),
            Some(Island(2))
        );
        assert_eq!(
            walk_stops(&stops, Card(3), Direction::Forward, all),
            Some(Island(0))
        );
        assert_eq!(
            walk_stops(&stops, Island(1), Direction::Backward, all),
            Some(Card(0))
        );
        assert_eq!(
            walk_stops(&stops, Island(0), Direction::Backward, all),
            Some(Card(3))
        );
        let no_islands = |stop| matches!(stop, Card(_));
        assert_eq!(
            walk_stops(&stops, Card(0), Direction::Forward, no_islands),
            Some(Card(1))
        );
    }

    #[test]
    fn cards_alone_need_no_ring() {
        let stops = FocusRing::default().stops(&[TERMINUS, TERMINUS]).unwrap();
        assert_eq!(
            stops,
            [Stop::Island(TERMINUS), Stop::Card(0), Stop::Card(1)]
        );
        assert_eq!(
            walk_stops(&stops, Stop::Card(1), Direction::Forward, |_| true),
            Some(Stop::Island(TERMINUS))
        );
    }

    #[test]
    fn a_card_after_a_lost_island_comes_last() {
        let stops = ring(&[1]).stops(&[7]).unwrap();
        assert_eq!(stops, [Stop::Island(0), Stop::Island(1), Stop::Card(0)]);
        assert_eq!(ring(&[1, 2]).stops(&[]).map(|s| s.len()), Some(3));
        let mut broken = ring(&[1, 2]);
        broken.forget(2);
        assert_eq!(broken.stops(&[]), None);
    }

    #[test]
    fn a_cycle_without_the_terminus_ends() {
        let mut ring = FocusRing::default();
        ring.link(1, Some(2));
        ring.link(2, Some(1));
        assert_eq!(ring.walk(1, Direction::Forward, |_| false), None);
    }
}
