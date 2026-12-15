use gpui::{
    App, Bounds, Context, Hsla, Render, Window, WindowBounds, div, point, prelude::*, px, rgb, size,
};
use pelage::{
    MenuEntry, MenuOrigin, native_context_menu, native_menu_button, native_popup, native_root,
    native_titled_menu_button, window_options,
};

fn accent_entries() -> [MenuEntry; 5] {
    [
        MenuEntry::item("Automatic").symbol("paintpalette"),
        MenuEntry::item("Graphite").symbol("circle.fill"),
        MenuEntry::item("Vivid Blue").symbol("drop.fill"),
        MenuEntry::separator(),
        MenuEntry::item("Custom…")
            .symbol("slider.horizontal.3")
            .disabled(),
    ]
}

fn accent_color(index: usize) -> Hsla {
    match index {
        0 => rgb(0xffd60a).into(),
        1 => rgb(0x8e8e93).into(),
        2 => rgb(0x0a84ff).into(),
        _ => rgb(0xff453a).into(),
    }
}

// AppKit lifts entry 0 onto a pull-down's button face and hides it from the list.
fn document_entries() -> [MenuEntry; 5] {
    [
        MenuEntry::item("Document"),
        MenuEntry::item("New Sketch").symbol("doc.badge.plus"),
        MenuEntry::item("Duplicate").symbol("plus.square.on.square"),
        MenuEntry::separator(),
        MenuEntry::item("Move to Trash").symbol("trash"),
    ]
}

/// A menu button's entries with a submenu; picks report depth-first indices.
fn view_entries() -> [MenuEntry; 4] {
    [
        MenuEntry::item("Show Hidden Files").symbol("eye"),
        MenuEntry::item("Sort By")
            .symbol("arrow.up.arrow.down")
            .submenu([
                MenuEntry::item("Name"),
                MenuEntry::item("Date Modified"),
                MenuEntry::item("Size"),
            ]),
        MenuEntry::separator(),
        MenuEntry::item("Reset View"),
    ]
}

/// The title of a depth-first index into `entries`, submenus counted.
fn picked(entries: &[MenuEntry], index: Option<usize>) -> String {
    fn walk(entries: &[MenuEntry], wanted: usize, at: &mut usize) -> Option<String> {
        for entry in entries {
            let here = *at;
            *at += 1;
            if let MenuEntry::Item { title, submenu, .. } = entry {
                if here == wanted {
                    return Some(title.clone());
                }
                if let Some(found) = walk(submenu, wanted, at) {
                    return Some(found);
                }
            }
        }
        None
    }
    index
        .and_then(|index| walk(entries, index, &mut 0))
        .unwrap_or_else(|| "none".into())
}

/// The days a due date can move to; the titled menu button shows the one chosen.
const DUE_DAYS: [&str; 4] = ["Today", "Tomorrow", "This Weekend", "Next Week"];

fn region_entries() -> [MenuEntry; 5] {
    [
        MenuEntry::item("Tag Red").symbol("circle.fill"),
        MenuEntry::item("Tag Green").symbol("circle.fill"),
        MenuEntry::item("Tag Purple").symbol("circle.fill"),
        MenuEntry::separator(),
        MenuEntry::item("Locked").symbol("lock").disabled(),
    ]
}

fn tag_color(index: Option<usize>) -> Hsla {
    match index {
        Some(0) => rgb(0xff453a).into(),
        Some(1) => rgb(0x30d158).into(),
        Some(2) => rgb(0xbf5af2).into(),
        _ => rgb(0x2c2c2e).into(),
    }
}

fn title(entries: &[MenuEntry], index: Option<usize>) -> String {
    match index.and_then(|index| entries.get(index)) {
        Some(MenuEntry::Item { title, .. }) => title.clone(),
        _ => "—".into(),
    }
}

fn region(label: &'static str, tag: Option<usize>) -> gpui::Div {
    div()
        .w(px(240.))
        .h(px(110.))
        .rounded_lg()
        .bg(tag_color(tag))
        .flex()
        .items_center()
        .justify_center()
        .child(format!("{label} — right-click"))
}

struct Menus {
    accent: usize,
    document: Option<usize>,
    region: Option<usize>,
    pointer_region: Option<usize>,
    view: Option<usize>,
    due: usize,
}

impl Render for Menus {
    fn render(&mut self, _: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let accent = accent_entries();
        let accent_title = title(&accent, Some(self.accent));
        let document = document_entries();
        let document_title = title(&document, self.document);
        let view_title = picked(&view_entries(), self.view);
        let view_button = |id: &'static str, cx: &mut Context<Self>| {
            native_menu_button(id, "ellipsis.circle")
                .accessible_label("View Options")
                .entries(view_entries())
                .on_select(cx.listener(|this, index: &usize, _, cx| {
                    this.view = Some(*index);
                    cx.notify();
                }))
        };
        let header_button = view_button("view-header", cx);
        let content_button = view_button("view", cx);

        native_root(
            div()
                .size_full()
                .bg(rgb(0x1c1c1e))
                .text_color(rgb(0xf2f2f7))
                .flex()
                .flex_col()
                .p_6()
                .gap_5()
                .child(
                    div()
                        .flex()
                        .items_center()
                        .gap_3()
                        .child(
                            native_popup("accent", self.accent)
                                .entries(accent)
                                .on_change(cx.listener(|this, index: &usize, _, cx| {
                                    this.accent = *index;
                                    cx.notify();
                                })),
                        )
                        .child(
                            div()
                                .size(px(40.))
                                .rounded_md()
                                .bg(accent_color(self.accent)),
                        )
                        .child(accent_title),
                )
                .child(
                    div()
                        .flex()
                        .items_center()
                        .gap_3()
                        .child(
                            native_popup("document", self.document.unwrap_or(0))
                                .pull_down(true)
                                .entries(document)
                                .on_change(cx.listener(|this, index: &usize, _, cx| {
                                    this.document = Some(*index);
                                    cx.notify();
                                })),
                        )
                        .child(format!("action: {document_title}")),
                )
                .child(
                    div()
                        .flex()
                        .items_center()
                        .gap_3()
                        .child(content_button)
                        .child(format!("view: {view_title}")),
                )
                .child(
                    native_titled_menu_button("due", DUE_DAYS[self.due])
                        .entries(
                            DUE_DAYS.iter().enumerate().map(|(index, day)| {
                                MenuEntry::item(*day).checked(index == self.due)
                            }),
                        )
                        .on_select(cx.listener(|this, index: &usize, _, cx| {
                            this.due = *index;
                            cx.notify();
                        })),
                )
                .child(
                    native_popup("locked", 0)
                        .items(["Locked pop-up"])
                        .enabled(false),
                )
                .child(
                    native_context_menu("element-origin", region("ELEMENT", self.region))
                        .origin(MenuOrigin::ElementTopLeft)
                        .entries(region_entries())
                        .on_select(cx.listener(|this, index: &usize, _, cx| {
                            this.region = Some(*index);
                            cx.notify();
                        })),
                )
                .child(
                    native_context_menu("pointer", region("POINTER", self.pointer_region))
                        .entries(region_entries())
                        .on_select(cx.listener(|this, index: &usize, _, cx| {
                            this.pointer_region = Some(*index);
                            cx.notify();
                        })),
                ),
        )
        .title("Menus")
        .header_end(header_button)
    }
}

fn main() {
    gpui_platform::application().run(|cx: &mut App| {
        cx.open_window(
            gpui::WindowOptions {
                window_bounds: Some(WindowBounds::Windowed(Bounds {
                    origin: point(px(1400.), px(120.)),
                    size: size(px(520.), px(560.)),
                })),
                ..window_options()
            },
            |_, cx| {
                cx.new(|_| Menus {
                    accent: 0,
                    document: None,
                    region: None,
                    pointer_region: None,
                    view: None,
                    due: 1,
                })
            },
        )
        .unwrap();
        cx.activate(true);
    });
}
