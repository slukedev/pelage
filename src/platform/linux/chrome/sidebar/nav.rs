//! The sidebar as the rows on screen, and what each key does to them.

use std::collections::HashSet;
use std::time::{Duration, Instant};

use gpui::SharedString;

use crate::core::sidebar::SidebarIcon;
use crate::core::sidebar::model::Model;

#[derive(Clone, Debug, PartialEq)]
pub(crate) struct Line {
    pub key: u64,
    pub parent: Option<u64>,
    pub depth: usize,
    pub header: bool,
    pub first: bool,
    pub title: SharedString,
    pub icon: Option<SidebarIcon>,
    pub badge: Option<i64>,
    pub muted: bool,
    pub expandable: bool,
    pub expanded: bool,
    pub drops: bool,
    pub drag: bool,
}

/// Groups become section headers; their children and expanded items' children follow them.
pub(crate) fn lines(model: &Model, expanded: &HashSet<u64>, groups_open: bool) -> Vec<Line> {
    let mut out = Vec::with_capacity(model.nodes.len());
    let mut stack: Vec<(usize, usize)> = model.roots.iter().rev().map(|&i| (i, 0)).collect();
    while let Some((index, depth)) = stack.pop() {
        let node = &model.nodes[index];
        let header = node.group && depth == 0;
        let expandable = !header && !node.children.is_empty();
        let open = if header {
            groups_open || expanded.contains(&node.key)
        } else {
            expanded.contains(&node.key)
        };
        out.push(Line {
            key: node.key,
            parent: node.parent.map(|p| model.nodes[p].key),
            depth: if header { 0 } else { depth },
            header,
            first: out.is_empty(),
            title: node.title.clone(),
            icon: node.icon.clone(),
            badge: node.badge,
            muted: node.muted,
            expandable,
            expanded: open,
            drops: node.drops,
            drag: node.drag,
        });
        if open || header && groups_open {
            let child_depth = if header { depth } else { depth + 1 };
            stack.extend(node.children.iter().rev().map(|&c| (c, child_depth)));
        }
    }
    out
}

#[derive(Debug, PartialEq)]
pub(crate) enum Nav {
    Select(u64),
    Expand(u64, bool),
    None,
}

/// Type-to-select: letters typed within a second of each other form one prefix.
#[derive(Default)]
pub(crate) struct Typeahead {
    prefix: String,
    last: Option<Instant>,
}

const TYPEAHEAD_RESET: Duration = Duration::from_secs(1);

impl Typeahead {
    pub fn push(&mut self, typed: &str, now: Instant) -> &str {
        if self
            .last
            .is_none_or(|last| now.saturating_duration_since(last) > TYPEAHEAD_RESET)
        {
            self.prefix.clear();
        }
        self.last = Some(now);
        if self.prefix.chars().count() < 64 {
            self.prefix
                .extend(typed.chars().flat_map(char::to_lowercase));
        }
        &self.prefix
    }
}

/// What `key` does with `selected` among `lines`; `typed` is the text a letter key types.
pub(crate) fn navigate(
    lines: &[Line],
    selected: Option<u64>,
    key: &str,
    prefix: Option<&str>,
) -> Nav {
    let selectable = |line: &&Line| !line.header;
    let at = selected.and_then(|key| lines.iter().position(|l| l.key == key));
    let pick = |line: Option<&Line>| line.map_or(Nav::None, |l| Nav::Select(l.key));
    match key {
        "down" => match at {
            Some(i) => pick(lines[i + 1..].iter().find(selectable)),
            None => pick(lines.iter().find(selectable)),
        },
        "up" => match at {
            Some(i) => pick(lines[..i].iter().rev().find(selectable)),
            None => pick(lines.iter().rev().find(selectable)),
        },
        "home" => pick(lines.iter().find(selectable)),
        "end" => pick(lines.iter().rev().find(selectable)),
        "right" => match at.map(|i| &lines[i]) {
            Some(line) if line.expandable && !line.expanded => Nav::Expand(line.key, true),
            Some(line) if line.expandable => pick(
                at.and_then(|i| lines.get(i + 1))
                    .filter(|next| next.parent == Some(line.key)),
            ),
            _ => Nav::None,
        },
        "left" => match at.map(|i| &lines[i]) {
            Some(line) if line.expandable && line.expanded => Nav::Expand(line.key, false),
            Some(line) => pick(
                line.parent
                    .and_then(|parent| lines.iter().find(|l| l.key == parent && !l.header)),
            ),
            None => Nav::None,
        },
        _ => {
            let Some(prefix) = prefix.filter(|p| !p.is_empty()) else {
                return Nav::None;
            };
            let start = match at {
                Some(i) if prefix.chars().count() == 1 => i + 1,
                Some(i) => i,
                None => 0,
            };
            let len = lines.len();
            pick(
                (0..len)
                    .map(|k| &lines[(start + k) % len])
                    .find(|l| !l.header && l.title.to_lowercase().starts_with(prefix)),
            )
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::core::sidebar::{sidebar_group, sidebar_item};

    fn model() -> Model {
        Model::build(&[
            sidebar_group("places", "Places").children([
                sidebar_item("home", "Home"),
                sidebar_item("docs", "Documents")
                    .children([sidebar_item("work", "Work"), sidebar_item("taxes", "Taxes")]),
                sidebar_item("dl", "Downloads"),
            ]),
            sidebar_group("tags", "Tags").child(sidebar_item("red", "Red")),
        ])
    }

    fn key(model: &Model, id: &str) -> u64 {
        model.key_for_id(id).unwrap()
    }

    fn titles(lines: &[Line]) -> Vec<&str> {
        lines.iter().map(|l| l.title.as_ref()).collect()
    }

    #[test]
    fn collapsed_items_hide_their_children_and_groups_are_headers() {
        let model = model();
        let closed = lines(&model, &HashSet::new(), true);
        assert_eq!(
            titles(&closed),
            ["Places", "Home", "Documents", "Downloads", "Tags", "Red"]
        );
        assert!(closed[0].header && closed[0].first && !closed[4].first);
        let open = lines(&model, &HashSet::from([key(&model, "docs")]), true);
        assert_eq!(open[3].title.as_ref(), "Work");
        assert_eq!(open[3].depth, 1);
    }

    #[test]
    fn arrows_skip_headers_and_stop_at_the_ends() {
        let model = model();
        let lines = lines(&model, &HashSet::new(), true);
        let home = key(&model, "home");
        let dl = key(&model, "dl");
        let red = key(&model, "red");
        assert_eq!(navigate(&lines, None, "down", None), Nav::Select(home));
        assert_eq!(navigate(&lines, Some(dl), "down", None), Nav::Select(red));
        assert_eq!(navigate(&lines, Some(red), "down", None), Nav::None);
        assert_eq!(navigate(&lines, Some(home), "up", None), Nav::None);
        assert_eq!(navigate(&lines, Some(red), "home", None), Nav::Select(home));
        assert_eq!(navigate(&lines, Some(home), "end", None), Nav::Select(red));
    }

    #[test]
    fn right_expands_then_enters_and_left_collapses_then_leaves() {
        let model = model();
        let docs = key(&model, "docs");
        let work = key(&model, "work");
        let closed = lines(&model, &HashSet::new(), true);
        assert_eq!(
            navigate(&closed, Some(docs), "right", None),
            Nav::Expand(docs, true)
        );
        let open = lines(&model, &HashSet::from([docs]), true);
        assert_eq!(
            navigate(&open, Some(docs), "right", None),
            Nav::Select(work)
        );
        assert_eq!(navigate(&open, Some(work), "left", None), Nav::Select(docs));
        assert_eq!(
            navigate(&open, Some(docs), "left", None),
            Nav::Expand(docs, false)
        );
        let home = key(&model, "home");
        assert_eq!(navigate(&open, Some(home), "left", None), Nav::None);
    }

    #[test]
    fn typing_selects_the_next_row_starting_with_the_prefix() {
        let model = model();
        let lines = lines(&model, &HashSet::new(), true);
        let docs = key(&model, "docs");
        let dl = key(&model, "dl");
        assert_eq!(navigate(&lines, None, "d", Some("d")), Nav::Select(docs));
        assert_eq!(
            navigate(&lines, Some(docs), "d", Some("d")),
            Nav::Select(dl)
        );
        assert_eq!(
            navigate(&lines, Some(docs), "o", Some("do")),
            Nav::Select(docs)
        );
        assert_eq!(
            navigate(&lines, Some(docs), "o", Some("dow")),
            Nav::Select(dl)
        );
        assert_eq!(navigate(&lines, Some(docs), "x", Some("x")), Nav::None);

        let mut typeahead = Typeahead::default();
        let now = Instant::now();
        assert_eq!(typeahead.push("D", now), "d");
        assert_eq!(typeahead.push("o", now + Duration::from_millis(300)), "do");
        assert_eq!(typeahead.push("h", now + Duration::from_secs(3)), "h");
    }
}
