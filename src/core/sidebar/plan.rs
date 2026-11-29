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

    let mut content = Vec::new();
    let mut structural = old.roots.len() != new.roots.len() || old.nodes.len() != new.nodes.len();
    if !structural {
        structural = !old.child_keys(None).eq(new.child_keys(None));
        for key in new.preorder() {
            let (Some(old_node), Some(new_node)) = (old.node(key), new.node(key)) else {
                structural = true;
                break;
            };
            if old_node.content() != new_node.content() {
                content.push(key);
            }
            structural = structural || !old.child_keys(Some(key)).eq(new.child_keys(Some(key)));
        }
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
}
