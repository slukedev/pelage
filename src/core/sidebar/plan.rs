use super::model::Model;

pub(crate) enum Plan {
    Nothing,
    Reload,
    Content(Vec<u64>),
    Structural {
        #[cfg_attr(target_os = "windows", allow(dead_code))]
        content: Vec<u64>,
        #[cfg_attr(any(target_os = "linux", target_os = "windows"), allow(dead_code))]
        old_children: Vec<(Option<u64>, Vec<u64>)>,
    },
}

pub(crate) fn plan_diff(old: &Model, new: &Model) -> Plan {
    if old.nodes.is_empty() {
        return if new.nodes.is_empty() {
            Plan::Nothing
        } else {
            Plan::Reload
        };
    }

    // Every row in both trees is compared, even once the change is known to be structural:
    // moving and inserting rows does not redraw the ones that stay.
    let mut content = Vec::new();
    let mut structural =
        old.nodes.len() != new.nodes.len() || !old.child_keys(None).eq(new.child_keys(None));
    for key in new.preorder() {
        let (Some(old_node), Some(new_node)) = (old.node(key), new.node(key)) else {
            structural = true;
            continue;
        };
        if old_node.content() != new_node.content() {
            content.push(key);
        }
        structural = structural || !old.child_keys(Some(key)).eq(new.child_keys(Some(key)));
    }

    if structural {
        let mut old_children = vec![(None, old.child_keys(None).collect())];
        old_children.extend(
            old.preorder()
                .into_iter()
                .filter(|&key| {
                    new.node(key).is_some() && old.parent_key(key) == new.parent_key(key)
                })
                .map(|key| (Some(key), old.child_keys(Some(key)).collect())),
        );
        return Plan::Structural {
            content,
            old_children,
        };
    }
    if content.is_empty() {
        Plan::Nothing
    } else {
        Plan::Content(content)
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::core::sidebar::{SidebarItem, sidebar_group, sidebar_item};

    fn tree(items: &[SidebarItem]) -> Model {
        Model::build(items)
    }

    fn places() -> Vec<SidebarItem> {
        vec![
            sidebar_group("fav", "Favourites").children([
                sidebar_item("home", "Home"),
                sidebar_item("docs", "Documents"),
            ]),
            sidebar_group("tags", "Tags").child(sidebar_item("red", "Red")),
        ]
    }

    #[test]
    fn the_first_tree_reloads_and_an_empty_one_does_nothing() {
        assert!(matches!(
            plan_diff(&Model::default(), &tree(&places())),
            Plan::Reload
        ));
        assert!(matches!(
            plan_diff(&Model::default(), &Model::default()),
            Plan::Nothing
        ));
    }

    #[test]
    fn an_identical_tree_changes_nothing() {
        assert!(matches!(
            plan_diff(&tree(&places()), &tree(&places())),
            Plan::Nothing
        ));
    }

    #[test]
    fn a_changed_title_or_badge_reloads_only_that_row() {
        let mut next = places();
        next[0].children[1] = sidebar_item("docs", "Docs").badge(3);
        let Plan::Content(rows) = plan_diff(&tree(&places()), &tree(&next)) else {
            panic!("a content edit is not structural");
        };
        assert_eq!(rows, [tree(&next).key_for_id("docs").unwrap()]);
    }

    #[test]
    fn a_reorder_is_structural_and_keeps_the_old_children_to_diff_against() {
        let old = tree(&places());
        let mut next = places();
        next[0].children.reverse();
        let Plan::Structural {
            content,
            old_children,
        } = plan_diff(&old, &tree(&next))
        else {
            panic!("a reorder is structural");
        };
        assert!(content.is_empty());
        let fav = old.key_for_id("fav");
        let (_, was) = old_children
            .iter()
            .find(|(parent, _)| *parent == fav)
            .unwrap();
        assert_eq!(*was, old.child_keys(fav).collect::<Vec<_>>());
    }

    #[test]
    fn an_added_row_is_structural() {
        let mut next = places();
        next[1].children.push(sidebar_item("blue", "Blue"));
        assert!(matches!(
            plan_diff(&tree(&places()), &tree(&next)),
            Plan::Structural { .. }
        ));
    }

    #[test]
    fn a_row_renamed_alongside_an_added_row_is_still_reloaded() {
        let mut next = places();
        next[0].children[0] = sidebar_item("home", "House");
        next[1].children.push(sidebar_item("blue", "Blue"));
        let Plan::Structural { content, .. } = plan_diff(&tree(&places()), &tree(&next)) else {
            panic!("an added row is structural");
        };
        assert_eq!(content, [tree(&next).key_for_id("home").unwrap()]);
    }

    #[test]
    fn a_row_renamed_after_a_new_one_is_still_reloaded() {
        let mut next = places();
        next[0].children.insert(0, sidebar_item("new", "New"));
        next[0].children.pop();
        next[1].children[0] = sidebar_item("red", "Crimson");
        let Plan::Structural { content, .. } = plan_diff(&tree(&places()), &tree(&next)) else {
            panic!("a replaced row is structural");
        };
        assert_eq!(content, [tree(&next).key_for_id("red").unwrap()]);
    }

    #[test]
    fn a_row_moved_to_another_parent_is_not_diffed_under_its_old_one() {
        let home = || sidebar_item("home", "Home").child(sidebar_item("desk", "Desktop"));
        let old = tree(&[
            sidebar_group("fav", "Favourites").child(home()),
            sidebar_group("tags", "Tags"),
        ]);
        let stays = tree(&[
            sidebar_group("fav", "Favourites").child(home().badge(1)),
            sidebar_group("tags", "Tags").child(sidebar_item("red", "Red")),
        ]);
        let moved = tree(&[
            sidebar_group("fav", "Favourites"),
            sidebar_group("tags", "Tags").child(home()),
        ]);
        let diffed = |next: &Model| match plan_diff(&old, next) {
            Plan::Structural { old_children, .. } => old_children
                .iter()
                .any(|(parent, _)| *parent == old.key_for_id("home")),
            _ => panic!("both edits are structural"),
        };
        assert!(diffed(&stays));
        assert!(!diffed(&moved));
    }

    mod properties {
        use std::collections::HashMap;

        use proptest::prelude::*;

        use super::*;

        /// A tree from rows of `(id, title, depth)`: each row nests under the last row one level
        /// up, so any list of rows is a valid outline.
        fn outline(rows: &[(u8, u8, usize)]) -> Vec<SidebarItem> {
            fn attach(items: &mut Vec<SidebarItem>, depth: usize, item: SidebarItem) {
                match items.last_mut() {
                    Some(last) if depth > 0 => attach(&mut last.children, depth - 1, item),
                    _ => items.push(item),
                }
            }
            let mut items = Vec::new();
            for (id, title, depth) in rows {
                attach(
                    &mut items,
                    *depth,
                    sidebar_item(format!("{id}"), format!("{title}")),
                );
            }
            items
        }

        fn trees() -> impl Strategy<Value = Vec<SidebarItem>> {
            prop::collection::vec((0u8..10, 0u8..3, 0usize..3), 0..12)
                .prop_map(|rows| outline(&rows))
        }

        /// Every row's parent, children and content, by key.
        fn shape(model: &Model) -> HashMap<u64, (Option<u64>, Vec<u64>, u64)> {
            model
                .preorder()
                .into_iter()
                .map(|key| {
                    let node = model.node(key).unwrap();
                    let children = model.child_keys(Some(key)).collect();
                    (key, (model.parent_key(key), children, node.content()))
                })
                .collect()
        }

        proptest! {
            /// The plan names exactly the surviving rows whose content changed, and is
            /// structural exactly when rows came, went or moved.
            #[test]
            fn the_plan_matches_what_changed(old in trees(), new in trees()) {
                let (old, new) = (tree(&old), tree(&new));
                let (before, after) = (shape(&old), shape(&new));
                let changed: Vec<u64> = new
                    .preorder()
                    .into_iter()
                    .filter(|key| before.get(key).is_some_and(|was| was.2 != after[key].2))
                    .collect();
                let same_rows = old.child_keys(None).eq(new.child_keys(None))
                    && before.len() == after.len()
                    && after.iter().all(|(key, now)| {
                        before.get(key).is_some_and(|was| was.0 == now.0 && was.1 == now.1)
                    });
                match plan_diff(&old, &new) {
                    Plan::Nothing => {
                        prop_assert!(!old.nodes.is_empty() || new.nodes.is_empty());
                        prop_assert!(same_rows && changed.is_empty());
                    }
                    Plan::Reload => prop_assert!(old.nodes.is_empty() && !new.nodes.is_empty()),
                    Plan::Content(keys) => {
                        prop_assert!(same_rows);
                        prop_assert_eq!(keys, changed);
                    }
                    Plan::Structural { content, old_children } => {
                        prop_assert!(!same_rows);
                        prop_assert_eq!(content, changed);
                        prop_assert_eq!(old_children[0].0, None);
                        for (parent, was) in &old_children[1..] {
                            let parent = parent.unwrap();
                            prop_assert!(after.contains_key(&parent));
                            prop_assert_eq!(&before[&parent].1, was);
                        }
                    }
                }
            }
        }
    }
}
