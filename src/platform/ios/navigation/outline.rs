//! The sidebar tree as an inset-grouped list: each top-level group is a section headed by its own
//! row, which folds its children away; top-level rows between groups share a headerless section.

#![cfg_attr(not(target_os = "ios"), allow(dead_code))]

use std::collections::HashSet;

use crate::core::sidebar::model::Model;
use crate::core::sidebar::plan::Plan;

/// Keeps a headerless section's id apart from its first row's.
const LOOSE: u64 = 0x9e37_79b9_7f4a_7c15;

#[derive(Clone, PartialEq, Eq, Debug)]
pub struct Section {
    pub id: u64,
    /// The group whose row heads the section.
    pub header: Option<u64>,
    /// Every row below the header in display order, with its outline parent.
    pub rows: Vec<(u64, Option<u64>)>,
}

/// Every item and section id is unique, as a diffable data source requires: the model already
/// leaves out repeated ids, and anything that still repeats (a section id meeting another) is
/// dropped or moved here rather than raising inside UIKit.
pub fn sections(model: &Model) -> Vec<Section> {
    let mut out: Vec<Section> = Vec::new();
    let mut items = HashSet::new();
    let mut section_ids = HashSet::new();
    for &root in &model.roots {
        let node = &model.nodes[root];
        if !items.insert(node.key) {
            continue;
        }
        if node.group {
            let mut rows = Vec::new();
            descendants(model, root, &mut rows, &mut items);
            out.push(Section {
                id: unique_section(node.key, &mut section_ids),
                header: Some(node.key),
                rows,
            });
            continue;
        }
        let open = out.last_mut().filter(|section| section.header.is_none());
        let section = match open {
            Some(section) => section,
            None => {
                out.push(Section {
                    id: unique_section(node.key ^ LOOSE, &mut section_ids),
                    header: None,
                    rows: Vec::new(),
                });
                out.last_mut().expect("just pushed")
            }
        };
        section.rows.push((node.key, None));
        descendants(model, root, &mut section.rows, &mut items);
    }
    out
}

fn unique_section(mut id: u64, taken: &mut HashSet<u64>) -> u64 {
    while !taken.insert(id) {
        id = id.wrapping_add(LOOSE);
    }
    id
}

fn descendants(
    model: &Model,
    parent: usize,
    rows: &mut Vec<(u64, Option<u64>)>,
    items: &mut HashSet<u64>,
) {
    let parent_key = model.nodes[parent].key;
    for &child in &model.nodes[parent].children {
        if items.insert(model.nodes[child].key) {
            rows.push((model.nodes[child].key, Some(parent_key)));
            descendants(model, child, rows, items);
        }
    }
}

/// How a change reaches the diffable data source.
#[derive(Clone, PartialEq, Eq, Debug)]
pub enum Apply {
    Nothing,
    /// The same rows in the same places; these redraw in place.
    Reconfigure(Vec<u64>),
    /// Rows came, went or moved: new section snapshots, animated unless it is the first fill.
    Replace {
        animate: bool,
        reconfigure: Vec<u64>,
    },
}

pub fn apply_for(plan: Plan) -> Apply {
    match plan {
        Plan::Nothing => Apply::Nothing,
        Plan::Content(keys) => Apply::Reconfigure(keys),
        Plan::Reload => Apply::Replace {
            animate: false,
            reconfigure: Vec::new(),
        },
        Plan::Structural { content, .. } => Apply::Replace {
            animate: true,
            reconfigure: content,
        },
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::core::sidebar::plan::plan_diff;
    use crate::core::sidebar::{sidebar_group, sidebar_item};

    fn key(model: &Model, id: &str) -> u64 {
        model.key_for_id(id).unwrap()
    }

    #[test]
    fn loose_rows_share_one_headerless_section_between_groups() {
        let model = Model::build(&[
            sidebar_item("inbox", "Inbox"),
            sidebar_item("sent", "Sent"),
            sidebar_group("icloud", "iCloud").children([
                sidebar_item("notes", "Notes"),
                sidebar_item("work", "Work").child(sidebar_item("q3", "Q3")),
            ]),
            sidebar_item("trash", "Trash"),
        ]);
        let k = |id| key(&model, id);
        let sections = sections(&model);
        assert_eq!(
            sections,
            vec![
                Section {
                    id: k("inbox") ^ LOOSE,
                    header: None,
                    rows: vec![(k("inbox"), None), (k("sent"), None)],
                },
                Section {
                    id: k("icloud"),
                    header: Some(k("icloud")),
                    rows: vec![
                        (k("notes"), Some(k("icloud"))),
                        (k("work"), Some(k("icloud"))),
                        (k("q3"), Some(k("work"))),
                    ],
                },
                Section {
                    id: k("trash") ^ LOOSE,
                    header: None,
                    rows: vec![(k("trash"), None)],
                },
            ]
        );
    }

    #[test]
    fn a_loose_rows_children_follow_it_in_its_section() {
        let model = Model::build(&[
            sidebar_item("a", "A").child(sidebar_item("a1", "A1")),
            sidebar_item("b", "B"),
        ]);
        let k = |id| key(&model, id);
        assert_eq!(
            sections(&model)[0].rows,
            vec![(k("a"), None), (k("a1"), Some(k("a"))), (k("b"), None)]
        );
    }

    #[test]
    fn a_group_whose_id_meets_a_loose_sections_id_gets_one_of_its_own() {
        let model = Model::build(&[sidebar_item("a", "A")]);
        let mut taken = HashSet::from([key(&model, "a") ^ LOOSE]);
        let moved = unique_section(key(&model, "a") ^ LOOSE, &mut taken);
        assert_ne!(moved, key(&model, "a") ^ LOOSE);
        assert!(taken.contains(&moved));
    }

    #[test]
    fn a_section_keeps_its_id_when_rows_are_added_after_its_first() {
        let before = Model::build(&[sidebar_item("a", "A")]);
        let after = Model::build(&[sidebar_item("a", "A"), sidebar_item("b", "B")]);
        assert_eq!(sections(&before)[0].id, sections(&after)[0].id);
    }

    #[test]
    fn only_the_first_fill_lands_without_animation() {
        let empty = Model::default();
        let one = Model::build(&[sidebar_item("a", "A")]);
        let two = Model::build(&[sidebar_item("a", "A"), sidebar_item("b", "B")]);
        assert_eq!(
            apply_for(plan_diff(&empty, &one)),
            Apply::Replace {
                animate: false,
                reconfigure: vec![]
            }
        );
        assert!(matches!(
            apply_for(plan_diff(&one, &two)),
            Apply::Replace { animate: true, .. }
        ));
    }
}
