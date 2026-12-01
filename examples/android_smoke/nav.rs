//! `NG_SMOKE_PAGE=nav`: a sidebar shown as Android's list-detail, its pages drawn by GPUI. Each
//! page has a region with a long-press menu and a GPUI-drawn text field, so the smoke can push,
//! go back, open menus and type through the IME. Every handler logs one `smoke: nav` line.

use std::cell::Cell;

use gpui::{
    AnyWindowHandle, App, AppContext, Bounds, Context, Entity, FocusHandle, Focusable, FontWeight,
    Hsla, InteractiveElement, IntoElement, ParentElement, Pixels, Render, ScrollHandle,
    SharedString, StatefulInteractiveElement, Styled, Window, WindowAppearance, WindowOptions,
    accesskit::Role, actions, canvas, div, px, rgb,
};
use native_gpui::dialogs::{self, OpenOptions, SaveOptions};
use native_gpui::sidebar::{
    NativeSidebar, SidebarItem, SidebarMetrics, SidebarOptions, sidebar_group, sidebar_item,
};
use native_gpui::{
    MenuCommand, MenuEntry, MenuSection, add_menu, extend_menu, install_menus, native_context_menu,
    native_root, native_scroll,
};

use super::field::TextField;

actions!(
    nav_smoke,
    [
        NewNote, Find, Refresh, OpenFile, SaveFile, OpenLink, PickColour
    ]
);

type Row = (&'static str, &'static str, &'static str, i64);

const MAIL: &[Row] = &[
    ("inbox", "Inbox", "tray.full", 12),
    ("sent", "Sent", "paperplane", 0),
    ("drafts", "Drafts", "doc.text", 3),
    ("archive", "Archive", "archivebox", 0),
];

const LABELS: &[Row] = &[
    ("work", "Work", "tag", 0),
    ("travel", "Travel", "airplane", 2),
    ("later", "Read later", "bookmark", 0),
];

fn items() -> Vec<SidebarItem> {
    let rows = |rows: &[Row]| -> Vec<SidebarItem> {
        rows.iter()
            .map(|&(id, title, symbol, badge)| {
                let item = sidebar_item(id, title).symbol(symbol);
                if badge > 0 { item.badge(badge) } else { item }
            })
            .collect()
    };
    vec![
        sidebar_group("mail", "Mail").children(rows(MAIL)),
        sidebar_group("labels", "Labels").children(rows(LABELS)),
    ]
}

fn title_of(id: &str) -> Option<&'static str> {
    MAIL.iter()
        .chain(LABELS)
        .find(|row| row.0 == id)
        .map(|row| row.1)
}

fn row_menu() -> Vec<MenuEntry> {
    vec![
        MenuEntry::item("Mark all as read").symbol("envelope.open"),
        MenuEntry::item("Pin").symbol("pin").checked(true),
        MenuEntry::separator(),
        MenuEntry::item("Delete").symbol("trash"),
    ]
}

fn region_menu() -> Vec<MenuEntry> {
    vec![
        MenuEntry::item("Reply").symbol("arrowshape.turn.up.left"),
        MenuEntry::item("Archive").symbol("archivebox"),
        MenuEntry::item("Move to")
            .symbol("folder")
            .submenu([MenuEntry::item("Work"), MenuEntry::item("Travel")]),
        MenuEntry::item("Print").symbol("printer").disabled(),
        MenuEntry::separator(),
        MenuEntry::item("Delete").symbol("trash"),
    ]
}

/// Material 3 baseline roles for the page GPUI draws.
struct Palette {
    surface: Hsla,
    container: Hsla,
    on_surface: Hsla,
    on_surface_variant: Hsla,
    outline: Hsla,
}

impl Palette {
    fn new(appearance: WindowAppearance) -> Self {
        let dark = matches!(
            appearance,
            WindowAppearance::Dark | WindowAppearance::VibrantDark
        );
        let pick = |light: u32, dark_value: u32| -> Hsla {
            rgb(if dark { dark_value } else { light }).into()
        };
        Self {
            surface: pick(0xfef7ff, 0x141218),
            container: pick(0xf3edf7, 0x211f26),
            on_surface: pick(0x1d1b20, 0xe6e0e9),
            on_surface_variant: pick(0x49454f, 0xcac4d0),
            outline: pick(0xcac4d0, 0x49454f),
        }
    }
}

pub struct NavSmoke {
    sidebar: Option<NativeSidebar>,
    selected: Option<SharedString>,
    field: Entity<TextField>,
    scroll: ScrollHandle,
}

impl NavSmoke {
    fn install(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let sidebar = NativeSidebar::install(window, cx, SidebarOptions::default());
        sidebar.update(&items());
        let this = cx.entity().downgrade();
        sidebar.on_select(move |id, _, cx| {
            log::info!("smoke: nav page {}", id.as_deref().unwrap_or("none"));
            let id = id.clone();
            this.update(cx, |this, cx| {
                this.selected = id;
                cx.notify();
            })
            .ok();
        });
        sidebar.on_menu(
            |_| row_menu(),
            |id, index, _, _| log::info!("smoke: nav row menu {id} {index}"),
        );
        self.sidebar = Some(sidebar);
    }
}

impl Render for NavSmoke {
    fn render(&mut self, window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        if self.sidebar.is_none() {
            self.install(window, cx);
        }
        let palette = Palette::new(window.appearance());

        let metrics = cx
            .try_global::<SidebarMetrics>()
            .copied()
            .unwrap_or_default();
        let title = self
            .selected
            .as_deref()
            .and_then(title_of)
            .unwrap_or("Nothing selected");
        let detail = match self.selected.as_deref() {
            Some(id) => format!("Messages in {}", title_of(id).unwrap_or(id)),
            None => "Pick a mailbox in the list.".to_owned(),
        };
        native_root(
            div()
                .id("nav-page")
                .size_full()
                .bg(palette.surface)
                .text_color(palette.on_surface)
                .pt(metrics.top)
                .pl(metrics.left + px(16.))
                .pr(metrics.right + px(16.))
                .flex()
                .flex_col()
                .gap(px(16.))
                .child(
                    div()
                        .id("nav-heading")
                        .role(Role::Heading)
                        .aria_label(title)
                        .pt(px(8.))
                        .text_size(px(28.))
                        .line_height(px(36.))
                        .child(title),
                )
                .child(
                    div()
                        .text_size(px(16.))
                        .text_color(palette.on_surface_variant)
                        .child(detail),
                )
                .child(
                    native_context_menu(
                        "nav-region",
                        div()
                            .id("nav-card")
                            .role(Role::Button)
                            .aria_label("Message from Ada, long press for options")
                            .relative()
                            .p(px(16.))
                            .rounded(px(16.))
                            .bg(palette.container)
                            .border_1()
                            .border_color(palette.outline)
                            .flex()
                            .flex_col()
                            .gap(px(4.))
                            .child(div().font_weight(FontWeight::MEDIUM).child("Ada Lovelace"))
                            .child(
                                div()
                                    .text_color(palette.on_surface_variant)
                                    .child("Long press this message for its options."),
                            )
                            .child(report("longpress", true)),
                    )
                    .entries(region_menu())
                    .on_select(|index, _, _| log::info!("smoke: nav menu {index}")),
                )
                .child(
                    div()
                        .relative()
                        .child(self.field.clone())
                        .child(report("field", false)),
                )
                .child(
                    div()
                        .flex_1()
                        .min_h_0()
                        .child(offset_log(&self.scroll))
                        .child(
                            native_scroll("nav-messages", &self.scroll).child(
                                // Padding, not a margin: the scroll extent counts it.
                                div()
                                    .flex()
                                    .flex_col()
                                    .gap(px(8.))
                                    .pb(metrics.bottom + px(16.))
                                    .children((1..=24).map(|n| {
                                        div()
                                            .h(px(56.))
                                            .px(px(16.))
                                            .flex()
                                            .items_center()
                                            .rounded(px(12.))
                                            .bg(palette.container)
                                            .child(format!("Message {n}"))
                                    })),
                            ),
                        ),
                ),
        )
        .title("Smoke")
    }
}

/// Logs the messages' scroll offset, in 8 px steps, whenever it changes, so the smoke can tell a
/// fling moved them.
fn offset_log(scroll: &ScrollHandle) -> impl IntoElement {
    let scroll = scroll.clone();
    canvas(
        |_, _, _| {},
        move |_, _, _, _| {
            thread_local! {
                static LAST: Cell<i32> = const { Cell::new(0) };
            }
            let offset = (f32::from(scroll.offset().y) / 8.).round() as i32 * 8;
            if LAST.replace(offset) != offset {
                log::info!("smoke: nav messages offset {offset}");
            }
        },
    )
    .absolute()
    .size_0()
}

/// Logs where `what` is on screen, in pixels, once per change, so the smoke script can touch it.
fn report(what: &'static str, centre: bool) -> impl IntoElement {
    canvas(
        |_, _, _| {},
        move |bounds: Bounds<Pixels>, _, window, _| {
            thread_local! {
                static LAST: Cell<[(i32, i32); 2]> = const { Cell::new([(0, 0); 2]) };
            }
            let scale = window.scale_factor();
            let point = if centre {
                bounds.center()
            } else {
                gpui::point(bounds.left() + px(24.), bounds.center().y)
            };
            let x = (f32::from(point.x) * scale).round() as i32;
            let y = (f32::from(point.y) * scale).round() as i32;
            let slot = usize::from(what == "field");
            let mut last = LAST.get();
            if last[slot] != (x, y) {
                last[slot] = (x, y);
                LAST.set(last);
                log::info!("smoke: nav {what} at {x} {y}");
            }
        },
    )
    .absolute()
    .top_0()
    .left_0()
    .size_full()
}

pub fn open(cx: &mut App) {
    install_menus(cx);
    extend_menu(
        MenuSection::File,
        [MenuCommand::new("New Note", NewNote).key("cmd-n")],
    );
    add_menu(
        "Mailbox",
        [
            MenuCommand::new("Find", Find).key("cmd-f"),
            MenuCommand::new("Refresh", Refresh).key("cmd-r"),
        ],
    );
    add_menu(
        "Dialogs",
        [
            MenuCommand::new("Open…", OpenFile).key("cmd-o"),
            MenuCommand::new("Save…", SaveFile).key("cmd-s"),
            MenuCommand::new("Open Link", OpenLink).key("cmd-l"),
            MenuCommand::new("Colour", PickColour).key("cmd-k"),
        ],
    );
    cx.on_action(|_: &NewNote, _| log::info!("smoke: nav command new"));
    cx.on_action(|_: &Find, _| log::info!("smoke: nav command find"));
    cx.on_action(|_: &Refresh, _| log::info!("smoke: nav command refresh"));
    let window = cx
        .open_window(WindowOptions::default(), |window, cx| {
            let field = cx.new(|cx| TextField::new("Search mail", cx));
            let view = cx.new(|cx| {
                cx.observe_window_appearance(window, |_, _, cx| cx.notify())
                    .detach();
                NavSmoke {
                    sidebar: None,
                    selected: None,
                    field,
                    scroll: ScrollHandle::new(),
                }
            });
            view.update(cx, |view, cx| view.install(window, cx));
            view
        })
        .expect("open the navigation smoke window");
    let handle: AnyWindowHandle = window.into();
    on_window(cx, handle, |_: &OpenFile, window, cx| {
        let picked = dialogs::open_files(window, cx, OpenOptions::files());
        cx.spawn(async move |_| match picked.await {
            Ok(paths) => log::info!("smoke: nav opened {}", paths.len()),
            Err(error) => log::info!("smoke: nav open failed: {error}"),
        })
        .detach();
    });
    on_window(cx, handle, |_: &SaveFile, window, cx| {
        let options = SaveOptions {
            name: Some("Notes.txt".into()),
            ..SaveOptions::default()
        };
        let saved = dialogs::save_file_with(window, cx, options, || b"smoke".to_vec());
        cx.spawn(async move |_| match saved.await {
            Ok(path) => log::info!("smoke: nav saved {}", path.is_some()),
            Err(error) => log::info!("smoke: nav save failed: {error}"),
        })
        .detach();
    });
    on_window(cx, handle, |_: &OpenLink, window, cx| {
        let opened = dialogs::open_url(window, cx, "https://www.example.com/");
        cx.spawn(async move |_| log::info!("smoke: nav link {}", opened.await.is_ok()))
            .detach();
    });
    on_window(cx, handle, |_: &PickColour, window, cx| {
        let picked = dialogs::pick_color(window, cx);
        cx.spawn(async move |_| match picked.await {
            Ok(colour) => log::info!("smoke: nav colour {}", colour.is_some()),
            Err(error) => log::info!("smoke: nav colour failed: {error}"),
        })
        .detach();
    });
    cx.activate(true);
}

/// Runs `run` on the smoke's window when the menu command `A` fires.
fn on_window<A: gpui::Action>(
    cx: &mut App,
    handle: AnyWindowHandle,
    run: impl Fn(&A, &mut Window, &mut App) + 'static,
) {
    let run = std::rc::Rc::new(run);
    cx.on_action(move |action: &A, cx| {
        // The window is busy dispatching this action; run once it is free again.
        let (run, action) = (run.clone(), action.boxed_clone());
        cx.defer(move |cx| {
            handle
                .update(cx, |_, window, cx| {
                    if let Some(action) = action.as_any().downcast_ref::<A>() {
                        run(action, window, cx);
                    }
                })
                .ok();
        });
    });
}

impl Focusable for NavSmoke {
    fn focus_handle(&self, cx: &App) -> FocusHandle {
        self.field.focus_handle(cx)
    }
}
