//! Tabs as Android shows them: a navigation bar under 600 dp and a navigation rail from there
//! (expanded from 1200 dp), each page with its own bar. Today has top app bar actions, search and
//! a FAB menu that hides while the list scrolls down; Work has a floating toolbar holding its
//! floating action button and pushes a page that Back (and its predictive gesture) pops; Meals
//! opens a modal bottom sheet holding a form, dragged between half and full height, and lists
//! the week's meals with swipe actions.
//!
//! Build and run on a device or emulator with `scripts/android/run.sh sections`. Elsewhere the
//! tabs are the sidebar, the bars are not shown and the sheet resolves at once.

use gpui::{
    AnyElement, App, AppContext, Context, IntoElement, ParentElement, Render, ScrollHandle,
    SharedString, Styled, Window, WindowOptions, div, px,
};
use pelage::sidebar::SidebarMetrics;
use pelage::{
    Detent, MenuEntry, NativeNavigation, PageRef, bar_button, bar_menu, dismiss_sheet, form_row,
    form_section, native_button, native_form, native_label, native_page, native_pages, native_root,
    native_scroll, page_search, present_sheet, search_result, sheet, swipe_action, tab,
};

const TASKS: [(&str, &str); 6] = [
    ("essay", "Draft the history essay"),
    ("lab", "Lab report"),
    ("dana", "Call Dana about the invoice"),
    ("groceries", "Buy groceries"),
    ("review", "Review the pull request"),
    ("plan", "Plan next week"),
];

struct Sections {
    navigation: NativeNavigation,
    query: SharedString,
    recent: Vec<SharedString>,
    status: SharedString,
    scroll: ScrollHandle,
    meals: Vec<SharedString>,
}

struct PlanSheet {
    name: SharedString,
    leftovers: bool,
}

impl Render for PlanSheet {
    fn render(&mut self, _: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let this = cx.entity();
        let leftovers = this.clone();
        native_form("plan-form")
            .section(
                form_section()
                    .row(form_row("dish", "Dish").entry(self.name.clone(), {
                        move |text: &String, _, cx: &mut App| {
                            this.update(cx, |sheet, cx| {
                                sheet.name = text.clone().into();
                                cx.notify();
                            });
                        }
                    }))
                    .row(form_row("leftovers", "Leftovers").switch(
                        self.leftovers,
                        move |on: &bool, _, cx: &mut App| {
                            leftovers.update(cx, |sheet, cx| {
                                sheet.leftovers = *on;
                                cx.notify();
                            });
                        },
                    )),
            )
            .section(
                form_section().row(
                    form_row("save", "Plan dinner")
                        .on_activate(|_, window, cx| dismiss_sheet(window, cx)),
                ),
            )
    }
}

impl Sections {
    fn new(window: &mut Window, cx: &mut Context<Self>) -> Self {
        let navigation = NativeNavigation::install(window, cx);
        navigation.set_tabs(&[
            tab("today", "Today", "sun.max").badge("3"),
            tab("work", "Work", "folder"),
            tab("meals", "Meals", "cart"),
        ]);
        let this = cx.entity().downgrade();
        navigation.on_select_tab(move |_, _, cx| {
            let _ = this.update(cx, |_, cx| cx.notify());
        });
        let this = cx.entity().downgrade();
        navigation.on_stack(move |_, _, _, cx| {
            let _ = this.update(cx, |_, cx| cx.notify());
        });
        cx.observe_global::<SidebarMetrics>(|_, cx| cx.notify())
            .detach();
        Self {
            navigation,
            query: SharedString::default(),
            recent: vec!["essay".into(), "invoice".into()],
            status: SharedString::default(),
            scroll: ScrollHandle::new(),
            meals: vec!["Tacos".into(), "Lentil soup".into(), "Pasta".into()],
        }
    }

    fn set_status(&mut self, status: &str, cx: &mut Context<Self>) {
        self.status = SharedString::from(status.to_owned());
        cx.notify();
    }

    fn page(&self, page: &PageRef, cx: &mut Context<Self>) -> AnyElement {
        let metrics = cx
            .try_global::<SidebarMetrics>()
            .copied()
            .unwrap_or_default();
        let body = match (page.tab.as_ref(), page.key.as_ref()) {
            ("work", "work") => self.work(cx),
            ("work", _) => self.details(),
            ("meals", _) => self.meals(cx),
            _ => self.today(cx),
        };
        div()
            .size_full()
            .pt(metrics.top)
            .pl(metrics.left)
            .pr(metrics.right)
            .pb(metrics.bottom)
            .flex()
            .flex_col()
            .gap(px(8.))
            .child(native_label("status", &self.status))
            .child(div().flex_1().min_h_0().child(body))
            .into_any_element()
    }

    fn today(&self, cx: &mut Context<Self>) -> AnyElement {
        let entity = cx.entity();
        let query = self.query.to_lowercase();
        let results = TASKS
            .iter()
            .filter(|(_, title)| !query.is_empty() && title.to_lowercase().contains(&query))
            .map(|(id, title)| {
                search_result(*id, *title)
                    .detail("Due this week")
                    .symbol("checkmark.circle")
                    .group(if *id == "essay" || *id == "lab" {
                        "Assignments"
                    } else {
                        "Tasks"
                    })
            });
        let on_query = entity.clone();
        let on_pick = entity.clone();
        let on_new = entity.clone();
        let on_refresh = entity.clone();
        let on_sort = entity.clone();
        let rows = (0..30).map(|index| {
            let (id, title) = TASKS[index % TASKS.len()];
            div()
                .h(px(56.))
                .px(px(16.))
                .flex()
                .items_center()
                .child(native_label(("row", index), &format!("{title} ({id})")))
        });
        native_page(native_scroll("today-list", &self.scroll).children(rows))
            .title("Today")
            .search(
                page_search("Search Today")
                    .query(self.query.clone())
                    .results(results)
                    .suggestions(self.recent.clone())
                    .on_query(move |text, _, cx| {
                        on_query.update(cx, |this, cx| {
                            this.query = text.clone();
                            cx.notify();
                        });
                    })
                    .on_pick(move |id, _, cx| {
                        on_pick.update(cx, |this, cx| this.set_status(&format!("Opened {id}"), cx));
                    }),
            )
            .trailing(bar_button(
                "refresh",
                "arrow.clockwise",
                "Refresh",
                move |_, cx| on_refresh.update(cx, |this, cx| this.set_status("Refreshed", cx)),
            ))
            .trailing(bar_menu(
                "sort",
                "arrow.up.arrow.down",
                "Sort",
                [
                    MenuEntry::item("Sort by Due"),
                    MenuEntry::item("Sort by Name"),
                ],
                move |index, _, cx| {
                    on_sort.update(cx, |this, cx| this.set_status(&format!("Sort {index}"), cx))
                },
            ))
            .primary(bar_menu(
                "new",
                "plus",
                "New",
                [
                    MenuEntry::item("Task").symbol("checkmark.circle"),
                    MenuEntry::item("Event").symbol("calendar"),
                ],
                move |index, _, cx| {
                    let what = if index == 0 { "New task" } else { "New event" };
                    on_new.update(cx, |this, cx| this.set_status(what, cx));
                },
            ))
            .into_any_element()
    }

    fn work(&self, cx: &mut Context<Self>) -> AnyElement {
        let step = |id: &'static str, symbol: &'static str, title: &'static str| {
            let entity = cx.entity();
            bar_button(id, symbol, title, move |_, cx| {
                entity.update(cx, |this, cx| this.set_status(title, cx))
            })
        };
        let entity = cx.entity();
        let navigation = self.navigation.clone();
        let open = native_button("open", "Open project").on_click(move |_, _, cx| {
            navigation.push("work", "details");
            cx.refresh_windows();
        });
        native_page(open)
            .title("Work")
            .toolbar(step("previous", "chevron.left", "Previous"))
            .toolbar(step("next", "chevron.right", "Next"))
            .toolbar(step("share", "square.and.arrow.up", "Share"))
            .primary(bar_button("new-task", "plus", "New task", move |_, cx| {
                entity.update(cx, |this, cx| this.set_status("New task", cx));
            }))
            .into_any_element()
    }

    fn details(&self) -> AnyElement {
        native_page(native_label("details-body", "Dashboard rebuild"))
            .title("Dashboard Rebuild")
            .into_any_element()
    }

    fn meals(&self, cx: &mut Context<Self>) -> AnyElement {
        let entity = cx.entity();
        let button = native_button("plan", "Plan a meal").on_click(move |_, window, cx| {
            let detents = [Detent::Medium, Detent::Large];
            let closed = present_sheet(sheet().detents(detents), window, cx, |_, _, _| PlanSheet {
                name: SharedString::default(),
                leftovers: false,
            });
            let entity = entity.clone();
            cx.spawn(async move |cx| {
                let status = match closed.await {
                    Ok(()) => "Sheet closed",
                    Err(_) => "The sheet did not open",
                };
                entity.update(cx, |this, cx| this.set_status(status, cx));
            })
            .detach();
        });
        let rows = self.meals.iter().enumerate().map(|(index, meal)| {
            let cooked = cx.entity();
            let removed = cx.entity();
            let name = meal.clone();
            form_row(("meal", index), meal.clone())
                .leading_swipe(
                    swipe_action("Cooked", move |_, cx| {
                        let status = format!("Cooked {name}");
                        cooked.update(cx, |this, cx| this.set_status(&status, cx));
                    })
                    .symbol("checkmark"),
                )
                .trailing_swipe(
                    swipe_action("Delete", move |_, cx| {
                        removed.update(cx, |this, cx| {
                            this.meals.remove(index);
                            cx.notify();
                        });
                    })
                    .symbol("trash")
                    .destructive(),
                )
        });
        let week = native_form("meals-form").section(form_section().title("This Week").rows(rows));
        native_page(
            div()
                .size_full()
                .flex()
                .flex_col()
                .gap(px(8.))
                .child(button)
                .child(div().flex_1().min_h_0().child(week)),
        )
        .title("Meals")
        .into_any_element()
    }
}

impl Render for Sections {
    fn render(&mut self, _: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let entity = cx.entity();
        native_root(native_pages(move |page, _, cx| {
            entity.update(cx, |this, cx| this.page(page, cx))
        }))
    }
}

fn launch(cx: &mut App) {
    cx.open_window(WindowOptions::default(), |window, cx| {
        cx.new(|cx| Sections::new(window, cx))
    })
    .expect("open the sections window");
    cx.activate(true);
}

pelage::android_main!(launch);

fn main() {
    gpui_platform::application().run(launch);
}
