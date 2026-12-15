//! Where a row dragged in the sidebar lands, for the platforms that draw their own drag:
//! on a row that takes it, or between two rows of the dragged row's parent.
#![cfg_attr(not(any(test, target_os = "linux")), allow(dead_code))]

use super::model::Model;

/// Where a drop would land.
#[derive(Copy, Clone, PartialEq, Eq, Debug)]
pub(crate) enum DropTarget {
    /// On the row with this key.
    Onto(u64),
    /// Into `parent` at `index`, counted in the list with the dragged row still in it.
    Between { parent: Option<u64>, index: usize },
}

/// What may happen to a dragged row.
#[derive(Copy, Clone, Debug)]
pub(crate) struct Allowed {
    /// Rows move within their parent.
    pub reorder: bool,
    /// Rows drop onto rows that accept drops.
    pub onto: bool,
}

/// The target for `source` held over the row `over`, `y` the pointer's height in that row from
/// 0 at its top to 1 at its foot. Over a row that takes drops, its middle half is the row itself
/// and the edges place between rows, as GTK's list rows split a drop.
pub(crate) fn row_target(
    model: &Model,
    source: u64,
    over: u64,
    y: f32,
    allowed: Allowed,
) -> Option<DropTarget> {
    let node = model.node(over)?;
    let onto = allowed.onto && over != source && node.drops && !node.group;
    let parent = model.parent_key(source);
    let sibling = allowed.reorder && model.parent_key(over) == parent && !node.group;
    let between = |below: bool| {
        let at = model.child_keys(parent).position(|k| k == over)?;
        Some(DropTarget::Between {
            parent,
            index: at + usize::from(below),
        })
    };
    match (onto, sibling) {
        (true, true) if y < 0.25 => between(false),
        (true, true) if y > 0.75 => between(true),
        (true, _) => Some(DropTarget::Onto(over)),
        (false, true) => between(y > 0.5),
        (false, false) => None,
    }
}

/// The index `source` ends at once moved to `index` of its parent's list, counted without it, or
/// `None` when it would not move.
pub(crate) fn moved_index(model: &Model, source: u64, index: usize) -> Option<usize> {
    let parent = model.parent_key(source);
    let from = model.child_keys(parent).position(|k| k == source)?;
    let to = index.saturating_sub(usize::from(index > from));
    (to != from).then_some(to)
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::core::sidebar::{sidebar_group, sidebar_item};
    use crate::core::value::hash_of;

    fn model() -> Model {
        Model::build(&[
            sidebar_group("work", "Work").children([
                sidebar_item("a", "A").draggable(true),
                sidebar_item("b", "B").draggable(true),
                sidebar_item("c", "C"),
            ]),
            sidebar_group("companies", "Companies").children([
                sidebar_item("x", "X").accepts_drops(true),
                sidebar_item("y", "Y").accepts_drops(true),
            ]),
        ])
    }

    const BOTH: Allowed = Allowed {
        reorder: true,
        onto: true,
    };
    const ONTO: Allowed = Allowed {
        reorder: false,
        onto: true,
    };

    #[test]
    fn a_row_lands_on_a_row_that_takes_drops() {
        let m = model();
        let (a, x) = (hash_of("a"), hash_of("x"));
        assert_eq!(row_target(&m, a, x, 0.5, ONTO), Some(DropTarget::Onto(x)));
        assert_eq!(
            row_target(&m, a, x, 0.1, BOTH),
            Some(DropTarget::Onto(x)),
            "another parent's row is never a place to move to"
        );
        assert_eq!(row_target(&m, a, hash_of("work"), 0.5, BOTH), None);
        assert_eq!(row_target(&m, x, x, 0.5, ONTO), None, "not on itself");
    }

    #[test]
    fn siblings_split_at_the_middle_and_rows_that_take_drops_at_their_edges() {
        let m = model();
        let (a, b, x, y) = (hash_of("a"), hash_of("b"), hash_of("x"), hash_of("y"));
        let work = Some(hash_of("work"));
        assert_eq!(
            row_target(&m, a, b, 0.6, BOTH),
            Some(DropTarget::Between {
                parent: work,
                index: 2
            })
        );
        assert_eq!(
            row_target(&m, a, b, 0.4, BOTH),
            Some(DropTarget::Between {
                parent: work,
                index: 1
            })
        );
        let companies = Some(hash_of("companies"));
        assert_eq!(
            row_target(&m, x, y, 0.1, BOTH),
            Some(DropTarget::Between {
                parent: companies,
                index: 1
            })
        );
        assert_eq!(row_target(&m, x, y, 0.5, BOTH), Some(DropTarget::Onto(y)));
        assert_eq!(row_target(&m, a, b, 0.6, ONTO), None);
    }

    #[test]
    fn the_index_counts_the_list_without_the_dragged_row() {
        let m = model();
        let a = hash_of("a");
        assert_eq!(moved_index(&m, a, 0), None);
        assert_eq!(
            moved_index(&m, a, 1),
            None,
            "just below itself is where it is"
        );
        assert_eq!(moved_index(&m, a, 2), Some(1));
        assert_eq!(moved_index(&m, a, 3), Some(2));
        assert_eq!(moved_index(&m, hash_of("c"), 0), Some(0));
    }
}
