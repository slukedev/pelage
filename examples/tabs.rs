//! Tabs: an app whose sections are tabs, each with its own stack of pages. On iPhone a tab bar
//! with a search tab, pages pushed under a navigation bar with its own buttons, swipe actions on
//! rows, a timer above the tab bar and a sheet with detents. Elsewhere the tabs are the sidebar
//! and the sheet is the window's (macOS) or not shown. No `cfg`: the same file runs everywhere.
//!
//! The New Item sheet opens at launch, so a screenshot shows the sheet, the bar and the tabs;
//! `NG_TABS_PLAIN=1` leaves it closed. `NG_TABS_SCROLL=1` leaves it closed too and opens Today
//! scrolled partway down a longer list, its rows under the folded bar.

use gpui::{
    App, AppContext, Bounds, Context, Entity, IntoElement, ParentElement, Render, SharedString,
    Styled, Window, WindowBounds, WindowOptions, div, px, rgb, size,
};
use pelage::sidebar::SidebarMetrics;
use pelage::tokens::{SystemColor, system_color};
use pelage::{
    Detent, Haptic, MenuEntry, NativeNavigation, PageRef, Tab, bar_button, bar_group, bar_menu,
    dismiss_sheet, form_row, form_section, haptic, native_button, native_form, native_page,
    native_pages, native_root, present_sheet, sheet, swipe_action, tab, tab_accessory, tokens,
    window_options,
};

const SECTIONS: [(&str, &str, &str); 3] = [
    ("today", "Today", "sun.max"),
    ("library", "Library", "books.vertical"),
    ("notes", "Notes", "note.text"),
];
const SEARCH: &str = "search";

struct Item {
    id: usize,
    tab: &'static str,
    title: SharedString,
    done: bool,
}

struct TabsApp {
    items: Vec<Item>,
    next: usize,
    query: SharedString,
    timer: bool,
    /// The row Today opens scrolled to.
    scroll_to: Option<usize>,
}

impl TabsApp {
    fn new() -> Self {
        let mut app = Self {
            items: Vec::new(),
            next: 0,
            query: SharedString::default(),
            timer: true,
            scroll_to: None,
        };
        for (tab, title) in [
            ("today", "Call the dentist"),
            ("today", "Pick up groceries"),
            ("library", "The Left Hand of Darkness"),
            ("library", "A Wizard of Earthsea"),
            ("notes", "Ideas for the weekend"),
        ] {
            app.add(tab, title);
        }
        if flag("NG_TABS_SCROLL") {
            for title in [
                "Water the plants",
                "Return the library books",
                "Book a haircut",
                "Pay the electric bill",
                "Email the landlord",
                "Plan the weekend hike",
                "Renew the passport",
                "Back up the laptop",
                "Order a birthday gift",
                "Clean out the fridge",
                "Call Grandma",
                "Fix the bike tire",
            ] {
                app.add("today", title);
            }
            app.scroll_to = app
                .items
                .iter()
                .filter(|item| item.tab == "today")
                .nth(5)
                .map(|item| item.id);
        }
        app
    }

    fn add(&mut self, tab: &'static str, title: &str) {
        self.items.push(Item {
            id: self.next,
            tab,
            title: title.to_owned().into(),
            done: false,
        });
        self.next += 1;
    }

    fn tabs(&self) -> Vec<Tab> {
        let mut tabs: Vec<_> = SECTIONS
            .iter()
            .map(|(id, title, symbol)| {
                let open = self
                    .items
                    .iter()
                    .filter(|item| item.tab == *id && !item.done)
                    .count();
                let tab = tab(*id, *title, *symbol);
                if open > 0 {
                    tab.badge(open.to_string())
                } else {
                    tab
                }
            })
            .collect();
        tabs.push(tab(SEARCH, "Search", "magnifyingglass").search());
        tabs
    }

    fn page(
        &mut self,
        page: &PageRef,
        this: &Entity<Self>,
        cx: &mut Context<Self>,
    ) -> gpui::AnyElement {
        let metrics = cx
            .try_global::<SidebarMetrics>()
            .cloned()
            .unwrap_or_default();
        let body = if page.depth == 0 {
            self.list(page, this)
        } else {
            self.detail(page)
        };
        let padded = div()
            .size_full()
            .pl(metrics.left)
            .pr(metrics.right)
            .pt(metrics.top)
            .pb(metrics.bottom)
            .child(body);
        if page.depth > 0 {
            let tab = page.tab.clone();
            return native_page(padded)
                .title(self.title_of(&page.key))
                .trailing(bar_button(
                    "share",
                    "square.and.arrow.up",
                    "Share",
                    |window, cx| haptic(Haptic::Selection, window, cx),
                ))
                .primary(bar_button(
                    "done",
                    "checkmark",
                    "Done",
                    move |window, cx| {
                        if let Some(navigation) = NativeNavigation::get(window, cx) {
                            navigation.pop(&tab);
                        }
                    },
                ))
                .into_any_element();
        }
        let title = SECTIONS
            .iter()
            .find(|(id, ..)| *id == page.tab.as_ref())
            .map_or("Search", |(_, title, _)| *title);
        let add = {
            let this = this.clone();
            let tab = page.tab.clone();
            move |window: &mut Window, cx: &mut App| open_sheet(&this, tab.clone(), window, cx)
        };
        let pick = {
            let this = this.clone();
            move |index: usize, window: &mut Window, cx: &mut App| {
                if index == 0 {
                    this.update(cx, |app, cx| {
                        app.timer = !app.timer;
                        cx.notify();
                    });
                    sync(&this, window, cx);
                }
            }
        };
        let timer = if self.timer {
            "Hide Timer"
        } else {
            "Show Timer"
        };
        native_page(padded)
            .title(title)
            .large_title(true)
            .trailing(bar_group([
                bar_button("add", "plus", "New Item", add),
                bar_menu("more", "ellipsis", "More", [MenuEntry::item(timer)], pick),
            ]))
            .into_any_element()
    }

    fn title_of(&self, key: &str) -> SharedString {
        key.strip_prefix("item-")
            .and_then(|id| id.parse::<usize>().ok())
            .and_then(|id| self.items.iter().find(|item| item.id == id))
            .map_or_else(|| "Item".into(), |item| item.title.clone())
    }

    fn list(&self, page: &PageRef, this: &Entity<Self>) -> gpui::AnyElement {
        let searching = page.tab.as_ref() == SEARCH;
        let query = self.query.to_lowercase();
        let rows = self
            .items
            .iter()
            .filter(|item| {
                if searching {
                    !query.is_empty() && item.title.to_lowercase().contains(&query)
                } else {
                    item.tab == page.tab.as_ref()
                }
            })
            .map(|item| {
                let id = item.id;
                let tab = page.tab.clone();
                let complete = {
                    let this = this.clone();
                    move |window: &mut Window, cx: &mut App| {
                        haptic(Haptic::Success, window, cx);
                        this.update(cx, |app, cx| {
                            if let Some(item) = app.items.iter_mut().find(|item| item.id == id) {
                                item.done = !item.done;
                            }
                            cx.notify();
                        });
                        sync(&this, window, cx);
                    }
                };
                let delete = {
                    let this = this.clone();
                    move |window: &mut Window, cx: &mut App| {
                        this.update(cx, |app, cx| {
                            app.items.retain(|item| item.id != id);
                            cx.notify();
                        });
                        sync(&this, window, cx);
                    }
                };
                form_row(("item", id), item.title.clone())
                    .subtitle(if item.done { "Done" } else { "Open" })
                    .on_activate(move |_, window, cx| {
                        if let Some(navigation) = NativeNavigation::get(window, cx) {
                            navigation.push(&tab, format!("item-{id}"));
                        }
                    })
                    .leading_swipe(
                        swipe_action("Complete", complete)
                            .symbol("checkmark")
                            .tint(rgb(0x34c759)),
                    )
                    .trailing_swipe(swipe_action("Delete", delete).symbol("trash").destructive())
            });
        let form = native_form(SharedString::from(format!("list-{}", page.tab)))
            .section(form_section().rows(rows));
        match self.scroll_to.filter(|_| page.tab.as_ref() == "today") {
            Some(id) => form.scroll_to(("item", id)).into_any_element(),
            None => form.into_any_element(),
        }
    }

    fn detail(&self, page: &PageRef) -> gpui::AnyElement {
        div()
            .size_full()
            .p_4()
            .text_color(system_color(SystemColor::Label))
            .child(self.title_of(&page.key))
            .into_any_element()
    }
}

impl Render for TabsApp {
    fn render(&mut self, _: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let this = cx.entity();
        native_root(native_pages(move |page, _, cx| {
            let held = this.clone();
            this.update(cx, |app, cx| app.page(page, &held, cx))
        }))
        .title("Tabs")
    }
}

/// The New Item sheet: a name, and Add.
struct NewItem {
    app: Entity<TabsApp>,
    tab: SharedString,
    name: SharedString,
}

impl Render for NewItem {
    fn render(&mut self, _: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let this = cx.entity();
        let typed = this.clone();
        let form = native_form("new-item").section(form_section().title("New Item").row(
            form_row("name", "Name").entry(self.name.clone(), move |text, _, cx| {
                typed.update(cx, |sheet, _| sheet.name = text.clone().into());
            }),
        ));
        let add =
            native_button("add", "Add")
                .default_button(true)
                .on_click(move |_, window, cx| {
                    let (app, tab, name) = {
                        let sheet = this.read(cx);
                        (sheet.app.clone(), sheet.tab.clone(), sheet.name.clone())
                    };
                    let tab = SECTIONS
                        .iter()
                        .map(|(id, ..)| *id)
                        .find(|id| *id == tab.as_ref())
                        .unwrap_or("today");
                    let name = if name.is_empty() {
                        "New Item".into()
                    } else {
                        name
                    };
                    app.update(cx, |app, cx| {
                        app.add(tab, &name);
                        cx.notify();
                    });
                    dismiss_sheet(window, cx);
                });
        native_root(
            div()
                .size_full()
                .pt_6()
                .flex()
                .flex_col()
                .child(div().flex_1().child(form))
                .child(div().p_4().flex().justify_end().child(add)),
        )
    }
}

/// The tabs, their badges and the timer, from the app's state.
fn sync(app: &Entity<TabsApp>, window: &mut Window, cx: &mut App) {
    let Some(navigation) = NativeNavigation::get(window, cx) else {
        return;
    };
    let (tabs, timer) = {
        let app = app.read(cx);
        (app.tabs(), app.timer)
    };
    navigation.set_tabs(&tabs);
    navigation.set_accessory(timer.then(|| {
        tab_accessory("timer", "Focus")
            .subtitle("24:59")
            .on_tap(|window, cx| haptic(Haptic::Light, window, cx))
    }));
}

fn open_sheet(app: &Entity<TabsApp>, tab: SharedString, window: &mut Window, cx: &mut App) {
    let app = app.clone();
    let task = present_sheet(
        sheet()
            .detents([Detent::Medium, Detent::Large])
            .size(size(px(420.), px(260.))),
        window,
        cx,
        move |_, _| NewItem {
            app,
            tab,
            name: SharedString::default(),
        },
    );
    let handle = window.window_handle();
    cx.spawn(async move |cx| {
        let shown = task.await;
        let _ = handle.update(cx, |_, window, cx| {
            if let Some(app) = window.root::<TabsApp>().flatten() {
                sync(&app, window, cx);
            }
            if let Err(error) = shown {
                log::warn!("tabs: no sheet here: {error:?}");
            }
        });
    })
    .detach();
}

fn main() {
    gpui_platform::application().run(launch);
}

pelage::android_main!(launch);

fn launch(cx: &mut App) {
    tokens::init(cx);
    let options = WindowOptions {
        window_bounds: Some(WindowBounds::Windowed(Bounds::centered(
            None,
            size(px(900.), px(620.)),
            cx,
        ))),
        ..window_options()
    };
    let opened = cx.open_window(options, |window, cx| {
        window.set_window_title("Tabs");
        let navigation = NativeNavigation::install(window, cx);
        let app = cx.new(|_| TabsApp::new());
        sync(&app, window, cx);
        let searched = app.downgrade();
        navigation.on_search(move |query, _, cx| {
            let _ = searched.update(cx, |app, cx| {
                app.query = query.clone();
                cx.notify();
            });
        });
        let selected = app.downgrade();
        navigation.on_select_tab(move |_, _, cx| {
            let _ = selected.update(cx, |_, cx| cx.notify());
        });
        if !flag("NG_TABS_PLAIN") && !flag("NG_TABS_SCROLL") {
            let launched = app.clone();
            window.on_next_frame(move |window, cx| {
                open_sheet(&launched, "today".into(), window, cx);
            });
        }
        app
    });
    if opened.is_err() {
        log::error!("tabs: the window did not open");
        cx.quit();
    }
}

fn flag(name: &str) -> bool {
    std::env::var_os(name).is_some()
}
