//! Tabs: an app whose sections are tabs, each with its own stack of pages. On iPhone a tab bar
//! with a search tab, pages pushed under a navigation bar with its own buttons, swipe actions on
//! rows, a timer above the tab bar and a sheet with detents. Elsewhere the tabs are the sidebar,
//! and the sheet is each platform's own: a window sheet on macOS, a `ContentDialog` on Windows,
//! an `AdwDialog` on Linux and a bottom sheet on Android. No `cfg`: the same file runs
//! everywhere.
//!
//! The New Item sheet opens at launch, so a screenshot shows the sheet, the bar and the tabs;
//! `NG_TABS_PLAIN=1` leaves it closed. `NG_TABS_SCROLL=1` leaves it closed too and opens Today
//! scrolled partway down a longer list, its rows under the folded bar. `NG_TABS_SHEET_PAGE=1`
//! opens the sheet with its Repeat page pushed, the back button in the sheet's bar, its options
//! choice rows; `NG_TABS_SHEET_PAGE=custom` pushes its Custom page too, a step with its own Close
//! and Done. The sheet's Due row is a titled menu button. `NG_TABS_SHEET_HEIGHT=<px>` gives the
//! sheet a fixed height.

use std::cell::Cell;
use std::rc::Rc;

use gpui::{
    App, AppContext, Bounds, Context, Entity, InteractiveElement, IntoElement, ParentElement,
    Render, SharedString, StatefulInteractiveElement, Styled, WeakEntity, Window, WindowBounds,
    WindowOptions, div, px, rgb, size,
};
use pelage::kit::Design;
use pelage::sidebar::SidebarMetrics;
use pelage::tokens::{SystemColor, system_color};
use pelage::{
    Alert, AlertRole, Detent, Haptic, MenuEntry, NativeNavigation, PageRef, SheetHandle, Tab,
    bar_button, bar_group, bar_menu, form_row, form_section, haptic, native_form, native_page,
    native_pages, native_root, native_titled_menu_button, present_alert, present_sheet, sheet,
    sheet_page, swipe_action, tab, tab_accessory, tokens, window_options,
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

/// The New Item sheet: a name, the days it repeats on, and Add once there is a name. Typing
/// marks edits, so a swipe down, Cancel or Escape asks before discarding them.
struct NewItem {
    app: Entity<TabsApp>,
    tab: SharedString,
    name: SharedString,
    days: [bool; 7],
    repeat: &'static str,
    due: &'static str,
    sheet: SheetHandle,
}

const REPEATS: [&str; 4] = ["Never", "Every Day", "Every Week", "Every Month"];
/// What the Repeat page's Custom step offers.
const CUSTOM: [&str; 3] = ["Every 2 Weeks", "Every 3 Weeks", "Every 2 Months"];
/// The days the Due row's titled menu button offers; it shows the one chosen.
const DUES: [&str; 4] = ["Today", "Tomorrow", "This Weekend", "Next Week"];

impl NewItem {
    fn new(
        app: Entity<TabsApp>,
        tab: SharedString,
        sheet: &SheetHandle,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> Self {
        sheet.on_primary(cx, |this, _, cx| this.add(cx));
        sheet.on_attempt_dismiss(cx, |this, window, cx| this.confirm_discard(window, cx));
        if let Some(page) = std::env::var_os("NG_TABS_SHEET_PAGE") {
            let item = cx.entity().downgrade();
            let sheet = sheet.clone();
            window.on_next_frame(move |window, cx| {
                open_repeat(&sheet, item.clone(), window, cx);
                if page == "custom" || page == "closed" {
                    open_custom(&sheet, item, window, cx);
                }
                if page == "closed" {
                    close_custom(&sheet, cx);
                }
            });
        }
        Self {
            app,
            tab,
            name: SharedString::default(),
            days: [false; 7],
            repeat: REPEATS[0],
            due: DUES[1],
            sheet: sheet.clone(),
        }
    }

    fn edited(&mut self, cx: &mut Context<Self>) {
        let edits = !self.name.trim().is_empty()
            || self.days.contains(&true)
            || self.repeat != REPEATS[0]
            || self.due != DUES[1];
        self.sheet.set_has_edits(edits, cx);
        self.sheet
            .set_primary_enabled(!self.name.trim().is_empty(), cx);
        cx.notify();
    }

    fn add(&mut self, cx: &mut Context<Self>) {
        let tab = SECTIONS
            .iter()
            .map(|(id, ..)| *id)
            .find(|id| *id == self.tab.as_ref())
            .unwrap_or("today");
        let name = self.name.trim().to_owned();
        self.app.update(cx, |app, cx| {
            app.add(tab, &name);
            cx.notify();
        });
        self.sheet.dismiss(cx);
    }

    fn confirm_discard(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let answer = present_alert(
            Alert::new("Discard Changes?")
                .button("Discard Changes", AlertRole::Destructive)
                .button("Keep Editing", AlertRole::Cancel),
            window,
            cx,
        );
        let sheet = self.sheet.clone();
        cx.spawn(async move |_, cx| {
            if answer.await == Some(0) {
                cx.update(|cx| sheet.dismiss(cx));
            }
        })
        .detach();
    }
}

impl Render for NewItem {
    fn render(&mut self, _: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let design = Design::current(cx);
        let typed = cx.entity();
        let days = ["S", "M", "T", "W", "T", "F", "S"]
            .iter()
            .enumerate()
            .map(|(index, letter)| {
                let on = self.days[index];
                let toggled = cx.entity();
                div()
                    .id(("day", index))
                    .size(px(36.))
                    .flex()
                    .items_center()
                    .justify_center()
                    .rounded_full()
                    .bg(if on {
                        design.accent()
                    } else {
                        design.color(SystemColor::SecondarySystemFill)
                    })
                    .text_color(if on {
                        gpui::white()
                    } else {
                        design.color(SystemColor::Label)
                    })
                    .child(*letter)
                    .on_click(move |_, _, cx| {
                        toggled.update(cx, |this, cx| {
                            this.days[index] = !this.days[index];
                            this.edited(cx);
                        });
                    })
            });
        // GPUI's own drawing in the sheet, above a native form.
        let repeat = div()
            .w_full()
            .px_5()
            .pt_4()
            .pb_2()
            .flex()
            .justify_between()
            .children(days);
        let item = cx.entity().downgrade();
        let sheet = self.sheet.clone();
        let form = native_form("new-item").section(
            form_section()
                .row(
                    form_row("name", "Name").entry(self.name.clone(), move |text, _, cx| {
                        typed.update(cx, |sheet, cx| {
                            sheet.name = text.clone().into();
                            sheet.edited(cx);
                        });
                    }),
                )
                .row(
                    form_row("due", "Due").control(
                        native_titled_menu_button("due-day", self.due)
                            .entries(DUES.map(|day| MenuEntry::item(day).checked(day == self.due)))
                            .on_select(cx.listener(|this, index: &usize, _, cx| {
                                this.due = DUES[*index];
                                this.edited(cx);
                            })),
                    ),
                )
                .row(
                    form_row("repeat", "Repeat")
                        .subtitle(self.repeat)
                        .on_activate(move |_, window, cx| {
                            open_repeat(&sheet, item.clone(), window, cx)
                        }),
                ),
        );
        div().w_full().flex().flex_col().child(repeat).child(form)
    }
}

/// A page pushed inside the sheet: its bar shows Repeat and a back button.
fn open_repeat(sheet: &SheetHandle, item: WeakEntity<NewItem>, window: &mut Window, cx: &mut App) {
    sheet.push_page(sheet_page("Repeat"), window, cx, move |sheet, _, _| {
        RepeatPage {
            item,
            sheet: sheet.clone(),
        }
    });
}

struct RepeatPage {
    item: WeakEntity<NewItem>,
    sheet: SheetHandle,
}

impl Render for RepeatPage {
    fn render(&mut self, _: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let chosen = self
            .item
            .upgrade()
            .map_or(REPEATS[0], |item| item.read(cx).repeat);
        let rows = REPEATS.iter().map(|&repeat| {
            let item = self.item.clone();
            let sheet = self.sheet.clone();
            form_row(repeat, repeat).choice(repeat == chosen, move |_, _, cx| {
                let _ = item.update(cx, |item, cx| {
                    item.repeat = repeat;
                    item.edited(cx);
                });
                sheet.pop_page(cx);
            })
        });
        let item = self.item.clone();
        let sheet = self.sheet.clone();
        let custom = form_row("custom", "Custom")
            .subtitle(if CUSTOM.contains(&chosen) { chosen } else { "" })
            .on_activate(move |_, window, cx| open_custom(&sheet, item.clone(), window, cx));
        div().w_full().child(
            native_form("repeat")
                .section(form_section().rows(rows))
                .section(form_section().row(custom)),
        )
    }
}

/// A step of its own: its Close, and Done once a choice is made.
fn open_custom(sheet: &SheetHandle, item: WeakEntity<NewItem>, window: &mut Window, cx: &mut App) {
    let picked = Rc::new(Cell::new(None::<&'static str>));
    let page = {
        let (item, sheet, picked) = (item.clone(), sheet.clone(), picked.clone());
        sheet_page("Custom")
            .cancel("Close")
            .primary("Done", move |_, cx| {
                let Some(repeat) = picked.get() else {
                    return;
                };
                let _ = item.update(cx, |item, cx| {
                    item.repeat = repeat;
                    item.edited(cx);
                });
                sheet.pop_to_root(cx);
            })
            .primary_enabled(false)
    };
    sheet.push_page(page, window, cx, move |sheet, _, _| CustomPage {
        sheet: sheet.clone(),
        picked,
    });
}

/// The Custom step turned into its result in place: no way back, and Done at the end.
fn close_custom(sheet: &SheetHandle, cx: &mut App) {
    sheet.replace_top_page(
        sheet_page("Repeat Set")
            .subtitle("Every 2 Weeks")
            .done_trailing("Done")
            .can_pop(false),
        cx,
    );
}

struct CustomPage {
    sheet: SheetHandle,
    picked: Rc<Cell<Option<&'static str>>>,
}

impl Render for CustomPage {
    fn render(&mut self, _: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let rows = CUSTOM.iter().map(|&repeat| {
            let chosen = self.picked.get() == Some(repeat);
            form_row(repeat, repeat).choice(
                chosen,
                cx.listener(move |this, _, _, cx| {
                    this.picked.set(Some(repeat));
                    this.sheet.set_page_primary_enabled(true, cx);
                    cx.notify();
                }),
            )
        });
        div()
            .w_full()
            .child(native_form("custom").section(form_section().rows(rows)))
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
    let mut new_item = sheet()
        .title("New Item")
        .cancel("Cancel")
        .primary("Add")
        .primary_enabled(false)
        .detents([Detent::Medium, Detent::Large])
        .width(px(420.));
    // A fixed height, as a list that fills its sheet would ask for.
    if let Some(height) = std::env::var("NG_TABS_SHEET_HEIGHT")
        .ok()
        .and_then(|height| height.parse::<f32>().ok())
    {
        new_item = new_item.height(px(height));
    }
    let task = present_sheet(new_item, window, cx, move |sheet, window, cx| {
        NewItem::new(app, tab, sheet, window, cx)
    });
    let handle = window.window_handle();
    cx.spawn(async move |cx| {
        let shown = task.await;
        let _ = handle.update(cx, |_, window, cx| {
            if let Some(app) = window.root::<TabsApp>().flatten() {
                sync(&app, window, cx);
            }
            if let Err(error) = shown {
                log::warn!("tabs: the sheet did not open: {error:?}");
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
