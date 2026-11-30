//! Nautilus's path bar: the location as linked crumbs on a tinted bar, the current folder bold.
//! Home collapses to one "Home" crumb; the pop-up style is a dropdown of the ancestors.

use std::sync::OnceLock;

use gpui::{
    AnyElement, App, InteractiveElement, IntoElement, ParentElement, Role, SharedString,
    StatefulInteractiveElement, Styled, StyledText, TextRun, Window, div, prelude::FluentBuilder,
    px,
};

use super::{BOLD, Disabled, control_height, symbol, text_base};
use crate::controls::{NativePathControl, PathStyle, native_popup};
use crate::core::element::{ComposedElement, composed_element};
use crate::core::menu::MenuEntry;
use crate::platform::linux::style::palette;

#[derive(Clone, Debug, PartialEq)]
pub(crate) struct Crumb {
    pub title: String,
    pub path: String,
    pub icon: Option<&'static str>,
}

fn home() -> Option<&'static str> {
    static HOME: OnceLock<Option<String>> = OnceLock::new();
    HOME.get_or_init(|| {
        std::env::var("HOME")
            .ok()
            .filter(|h| h.starts_with('/') && h.len() > 1)
            .map(|h| h.trim_end_matches('/').to_owned())
    })
    .as_deref()
}

/// The crumbs for `path`, root or home first.
pub(crate) fn crumbs(path: &str, home: Option<&str>) -> Vec<Crumb> {
    let mut out = Vec::new();
    let (mut built, rest) = match home.filter(|h| path == *h || path.starts_with(&format!("{h}/")))
    {
        Some(home) => {
            out.push(Crumb {
                title: "Home".into(),
                path: home.into(),
                icon: Some("user-home-symbolic"),
            });
            (home.to_owned(), &path[home.len()..])
        }
        None if path.starts_with('/') => {
            out.push(Crumb {
                title: "/".into(),
                path: "/".into(),
                icon: Some("drive-harddisk-symbolic"),
            });
            (String::new(), path)
        }
        None => (String::new(), path),
    };
    for part in rest.split('/').filter(|p| !p.is_empty()) {
        if !built.is_empty() || path.starts_with('/') {
            built.push('/');
        }
        built.push_str(part);
        out.push(Crumb {
            title: part.into(),
            path: built.clone(),
            icon: None,
        });
    }
    out
}

impl ComposedElement for NativePathControl {
    fn render(&mut self, window: &mut Window, cx: &mut App) -> AnyElement {
        let p = palette();
        let crumbs: Vec<Crumb> = match &self.titles {
            Some(titles) => titles
                .iter()
                .map(|title| Crumb {
                    title: title.to_string(),
                    path: self.path.clone(),
                    icon: None,
                })
                .collect(),
            None => crumbs(&self.path, home()),
        };
        let handler = self.on_click.clone().filter(|_| self.enabled);

        if self.style == PathStyle::PopUp {
            let entries: Vec<MenuEntry> = crumbs
                .iter()
                .rev()
                .map(|crumb| MenuEntry::item(crumb.title.clone()))
                .collect();
            let paths: Vec<String> = crumbs.iter().rev().map(|c| c.path.clone()).collect();
            let mut popup = native_popup(("ng-path-popup", 0usize), 0)
                .entries(entries)
                .enabled(self.enabled)
                .width(gpui::relative(1.));
            if let Some(handler) = handler {
                popup = popup.on_change(move |index, window, cx| {
                    if let Some(path) = paths.get(*index) {
                        handler(path, window, cx);
                    }
                });
            }
            return div()
                .id(self.id.clone())
                .w_full()
                .child(popup)
                .into_any_element();
        }

        let emphasized = self.emphasized;
        let ink = if emphasized { p.accent_fg } else { p.fg };
        let dim = if emphasized {
            p.accent_fg.opacity(0.7)
        } else {
            p.dim()
        };
        let last = crumbs.len().saturating_sub(1);
        let hover = p.fg(p.alpha.hover);
        let active = p.fg(p.alpha.active);
        let mut bar = text_base(div(), &p)
            .id(self.id.clone())
            .role(Role::Navigation)
            .flex()
            .items_center()
            .w_full()
            .min_w_0()
            .h(control_height(crate::core::value::ControlSize::Regular))
            .px(px(3.))
            .rounded(p.radius.button)
            .when(!emphasized, |this| this.bg(p.fg(p.alpha.button)))
            .overflow_hidden()
            .text_color(ink)
            .disabled_look(self.enabled, &p);
        for (i, crumb) in crumbs.iter().enumerate() {
            if i > 0 && !(i == 1 && crumbs[0].title == "/") {
                bar = bar.child(div().flex_none().px(px(2.)).text_color(dim).child("/"));
            }
            let current = i == last;
            let title: SharedString = crumb.title.clone().into();
            let face: AnyElement = if current && !self.bold.is_empty() {
                bold_runs(&title, &self.bold, window).into_any_element()
            } else {
                title.clone().into_any_element()
            };
            let icon = crumb
                .icon
                .filter(|_| self.titles.is_none())
                .map(|name| symbol(name, px(16.), ink, cx));
            let hide_title = crumb.title == "/";
            let path = crumb.path.clone();
            let handler = handler.clone();
            bar = bar.child(
                div()
                    .id(("ng-crumb", i))
                    .role(Role::Link)
                    .aria_label(title.clone())
                    .flex()
                    .items_center()
                    .gap(px(6.))
                    .h(px(28.))
                    .px(px(8.))
                    .rounded(p.radius.toggle)
                    .when(!current, |this| this.flex_shrink(1.).min_w(px(24.)))
                    .when(current, |this| this.flex_none().font_weight(BOLD))
                    .when_some(handler, |this, handler| {
                        this.hover(move |s| s.bg(hover))
                            .active(move |s| s.bg(active))
                            .on_click(move |_, window, cx| handler(&path, window, cx))
                    })
                    .children(icon)
                    .when(!hide_title, |this| {
                        this.child(div().min_w_0().truncate().child(face))
                    }),
            );
        }
        bar.into_any_element()
    }
}

composed_element!(NativePathControl);

/// The title with the characters at `bold` drawn bold, as a search match is.
fn bold_runs(title: &SharedString, bold: &[usize], window: &Window) -> StyledText {
    let base = window.text_style().font();
    let mut runs: Vec<TextRun> = Vec::new();
    for (i, c) in title.chars().enumerate() {
        let weight = if bold.contains(&i) {
            BOLD
        } else {
            gpui::FontWeight::NORMAL
        };
        match runs.last_mut() {
            Some(run) if run.font.weight == weight => run.len += c.len_utf8(),
            _ => runs.push(TextRun {
                len: c.len_utf8(),
                font: gpui::Font {
                    weight,
                    ..base.clone()
                },
                color: window.text_style().color,
                background_color: None,
                underline: None,
                strikethrough: None,
            }),
        }
    }
    StyledText::new(title.clone()).with_runs(runs)
}

#[cfg(test)]
mod tests {
    use super::*;

    fn titles(crumbs: &[Crumb]) -> Vec<&str> {
        crumbs.iter().map(|c| c.title.as_str()).collect()
    }

    #[test]
    fn home_collapses_and_other_paths_start_at_the_root() {
        let home = Some("/home/ada");
        let docs = crumbs("/home/ada/Documents/Taxes", home);
        assert_eq!(titles(&docs), ["Home", "Documents", "Taxes"]);
        assert_eq!(docs[2].path, "/home/ada/Documents/Taxes");
        let etc = crumbs("/etc/fonts/", home);
        assert_eq!(titles(&etc), ["/", "etc", "fonts"]);
        assert_eq!(etc[1].path, "/etc");
        assert_eq!(titles(&crumbs("/home/adam", home)), ["/", "home", "adam"]);
        assert_eq!(titles(&crumbs("/home/ada", home)), ["Home"]);
        assert_eq!(titles(&crumbs("relative/path", None)), ["relative", "path"]);
        assert_eq!(crumbs("relative/path", None)[1].path, "relative/path");
    }
}
