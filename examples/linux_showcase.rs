//! Every Linux control in one window, with a sidebar and a 1000-row list.
//!
//! `SHOWCASE_PAGE=list` opens the list; `SHOWCASE_FRAMES=1` logs how long each frame takes to
//! build, lay out and paint, to stderr. `SHOWCASE_WIDTH=400 SHOWCASE_SHOW_CONTENT=1` opens a
//! collapsed window on the content page, shown from code; `SHOWCASE_WELCOME=1` hides the sidebar
//! for a full-window first run.

use std::time::Instant;

use gpui::{
    App, Bounds, Context, FontWeight, Hsla, Render, ScrollHandle, SharedString,
    UniformListScrollHandle, Window, WindowBounds, actions, div, prelude::*, px, size,
    uniform_list,
};
use pelage::sidebar::{NativeSidebar, SidebarOptions, sidebar_group, sidebar_item};
use pelage::tokens::{SystemColor, system_color};
use pelage::{
    CheckState, DateElements, FontDesign, LabelAlign, MenuCommand, MenuEntry, MenuSection,
    TrackingMode, add_menu, extend_menu, install_menus, native_button, native_checkbox,
    native_color_well, native_combo_box, native_context_menu, native_date_picker, native_label,
    native_level, native_menu_button, native_path_control, native_popup, native_progress,
    native_radio, native_root, native_rule, native_scroll_bars, native_search_field,
    native_secure_field, native_segmented, native_slider, native_spinner, native_stepper,
    native_switch, native_text_field, native_titled_menu_button, replace_about_row, tokens,
    window_options,
};

/// Where the titled menu button can move a due date.
const DUE_DAYS: [&str; 4] = ["Today", "Tomorrow", "This Weekend", "Next Week"];

actions!(showcase, [About, Refresh, ToggleSidebar]);

struct Showcase {
    page: SharedString,
    switch: bool,
    check: CheckState,
    radio: usize,
    segment: usize,
    slider: f64,
    ticks: f64,
    stepper: f64,
    choice: usize,
    due: usize,
    color: Hsla,
    date: f64,
    name: String,
    password: String,
    amount: String,
    search: String,
    combo: String,
    picked: SharedString,
    list: UniformListScrollHandle,
    scroll: ScrollHandle,
    frames: bool,
}

fn row(label: &'static str) -> gpui::Div {
    div()
        .flex()
        .items_center()
        .gap(px(12.))
        .min_h(px(44.))
        .child(
            div()
                .w(px(120.))
                .flex_none()
                .text_color(system_color(SystemColor::SecondaryLabel))
                .child(label),
        )
}

impl Showcase {
    fn controls(&mut self, cx: &mut Context<Self>) -> impl IntoElement {
        div()
            .flex()
            .flex_col()
            .gap(px(4.))
            .p(px(24.))
            .child(
                row("Buttons")
                    .child(
                        native_button("b-save", "Save")
                            .default_button(true)
                            .on_click(cx.listener(|this, _, _, cx| {
                                this.picked = "Saved".into();
                                cx.notify();
                            })),
                    )
                    .child(native_button("b-cancel", "Cancel"))
                    .child(native_button("b-off", "Disabled").enabled(false))
                    .child(native_button("b-add", "Add").symbol("plus"))
                    .child(native_button("b-trash", "Delete").symbol("trash"))
                    .child(
                        native_button("b-import", "Import").leading_symbol("square.and.arrow.down"),
                    )
                    .child(native_button("b-on", "Bold").on(true))
                    .child(
                        native_menu_button("b-more", "ellipsis.circle")
                            .accessible_label("More")
                            .entries(more_entries())
                            .on_select(|index, _, _| eprintln!("menu button picked {index}")),
                    ),
            )
            .child(
                row("Toggles")
                    .child(native_switch("sw", self.switch).on_change(cx.listener(
                        |this, on: &bool, _, cx| {
                            this.switch = *on;
                            cx.notify();
                        },
                    )))
                    .child(native_switch("sw-off", true).enabled(false))
                    .child(
                        native_checkbox("cb", false)
                            .state(self.check)
                            .title("Notifications")
                            .on_change(cx.listener(|this, state: &CheckState, _, cx| {
                                this.check = *state;
                                cx.notify();
                            })),
                    )
                    .child(native_checkbox("cb-on", true).title("Sound"))
                    .children((0..2).map(|i| {
                        native_radio(("radio", i), self.radio == i)
                            .title(["Light", "Dark"][i])
                            .on_change(cx.listener(move |this, _: &bool, _, cx| {
                                this.radio = i;
                                cx.notify();
                            }))
                    })),
            )
            .child(
                row("Segments").child(
                    native_segmented("seg", self.segment)
                        .segments(["Day", "Week", "Month"])
                        .tracking_mode(TrackingMode::SelectOne)
                        .on_change(cx.listener(|this, i: &usize, _, cx| {
                            this.segment = *i;
                            cx.notify();
                        })),
                ),
            )
            .child(
                row("Slider")
                    .child(
                        div()
                            .w(px(220.))
                            .child(native_slider("sl", self.slider).on_change(cx.listener(
                                |this, v: &f64, _, cx| {
                                    this.slider = *v;
                                    cx.notify();
                                },
                            ))),
                    )
                    .child(
                        div().w(px(220.)).child(
                            native_slider("sl-ticks", self.ticks)
                                .range(0., 10.)
                                .ticks(6)
                                .snap_to_ticks(true)
                                .on_change(cx.listener(|this, v: &f64, _, cx| {
                                    this.ticks = *v;
                                    cx.notify();
                                })),
                        ),
                    ),
            )
            .child(
                row("Stepper").child(
                    native_stepper("st", self.stepper)
                        .range(0., 100.)
                        .on_change(cx.listener(|this, v: &f64, _, cx| {
                            this.stepper = *v;
                            cx.notify();
                        })),
                ),
            )
            .child(
                row("Text")
                    .child(
                        native_text_field("tf", &self.name)
                            .placeholder("Name")
                            .on_change(cx.listener(|this, text: &String, _, cx| {
                                this.name = text.clone();
                                cx.notify();
                            })),
                    )
                    .child(
                        native_secure_field("pw", &self.password)
                            .placeholder("Password")
                            .on_change(cx.listener(|this, text: &String, _, cx| {
                                this.password = text.clone();
                                cx.notify();
                            })),
                    ),
            )
            .child(
                row("Amount").child(
                    native_text_field("amount", &self.amount)
                        .placeholder("0.00")
                        .text_align(LabelAlign::Center)
                        .font_size(28.)
                        .font_weight(FontWeight::SEMIBOLD)
                        .font_design(FontDesign::Rounded)
                        .monospaced_digits(true)
                        .borderless()
                        .focus_ring(false)
                        .on_change(cx.listener(|this, text: &String, _, cx| {
                            this.amount = text.clone();
                            cx.notify();
                        })),
                ),
            )
            .child(
                row("Search")
                    .child(
                        native_search_field("sf", &self.search)
                            .placeholder("Search")
                            .on_change(cx.listener(|this, text: &String, _, cx| {
                                this.search = text.clone();
                                cx.notify();
                            })),
                    )
                    .child(
                        native_combo_box("combo", &self.combo)
                            .items(["Small", "Medium", "Large"])
                            .on_change(cx.listener(|this, text: &String, _, cx| {
                                this.combo = text.clone();
                                cx.notify();
                            })),
                    ),
            )
            .child(
                row("Pickers")
                    .child(
                        native_popup("pop", self.choice)
                            .items(["Automatic", "Always", "Never"])
                            .on_change(cx.listener(|this, i: &usize, _, cx| {
                                this.choice = *i;
                                cx.notify();
                            })),
                    )
                    .child(
                        native_titled_menu_button("due", DUE_DAYS[self.due])
                            .entries(
                                DUE_DAYS
                                    .iter()
                                    .enumerate()
                                    .map(|(i, day)| MenuEntry::item(*day).checked(i == self.due)),
                            )
                            .on_select(cx.listener(|this, i: &usize, _, cx| {
                                this.due = *i;
                                cx.notify();
                            })),
                    )
                    .child(
                        native_color_well("color", self.color).on_change(cx.listener(
                            |this, color: &Hsla, _, cx| {
                                this.color = *color;
                                cx.notify();
                            },
                        )),
                    )
                    .child(
                        native_date_picker("date", self.date)
                            .elements(DateElements::Date)
                            .on_change(cx.listener(|this, at: &f64, _, cx| {
                                this.date = *at;
                                cx.notify();
                            })),
                    ),
            )
            .child(row("Path").child(div().w(px(420.)).child(
                native_path_control("path", "/usr/share/icons/Adwaita").on_click(cx.listener(
                    |this, path: &String, _, cx| {
                        this.picked = path.clone().into();
                        cx.notify();
                    },
                )),
            )))
            .child(
                row("Progress")
                    .child(native_progress("pr", self.slider).width(px(160.)))
                    .child(
                        native_progress("pr-busy", 0.)
                            .indeterminate(true)
                            .width(px(160.)),
                    )
                    .child(native_spinner("spin").control_size(pelage::ControlSize::Small))
                    .child(native_level("lv", 3.).width(px(100.))),
            )
            .child(div().h(px(1.)).my(px(8.)).child(native_rule("rule")))
            .child(
                row("Labels")
                    .child(div().w(px(160.)).child(native_label(
                        "l-long",
                        "A long label that does not fit and ends in an ellipsis",
                    )))
                    .child(
                        div().w(px(120.)).child(
                            native_label("l-num", "1,234.50")
                                .tabular(true)
                                .color(SystemColor::SecondaryLabel),
                        ),
                    )
                    .child(
                        div().w(px(240.)).h(px(20.)).child(
                            native_context_menu("ctx", native_label("l-ctx", &self.picked))
                                .entries([
                                    MenuEntry::item("Copy").key("c", gpui::Modifiers::command()),
                                    MenuEntry::item("Paste").disabled(),
                                    MenuEntry::separator(),
                                    MenuEntry::item("Move To").submenu([
                                        MenuEntry::item("Documents"),
                                        MenuEntry::item("Desktop"),
                                    ]),
                                ])
                                .on_select(cx.listener(|this, index: &usize, _, cx| {
                                    this.picked = format!("Picked row {index}").into();
                                    cx.notify();
                                })),
                        ),
                    ),
            )
    }

    fn list(&self) -> impl IntoElement {
        div()
            .relative()
            .size_full()
            .child(
                uniform_list("rows", 1000, |range, _, _| {
                    range
                        .map(|i| {
                            div()
                                .id(i)
                                .flex()
                                .items_center()
                                .gap(px(12.))
                                .h(px(36.))
                                .px(px(24.))
                                .child(native_label(("row", i), &format!("Row {i}")).tabular(true))
                        })
                        .collect()
                })
                .size_full()
                .track_scroll(&self.list),
            )
            .child(
                div()
                    .absolute()
                    .inset_0()
                    .child(native_scroll_bars("bars").vertical(&self.list.0.borrow().base_handle)),
            )
    }
}

impl Render for Showcase {
    fn render(&mut self, _: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let started = Instant::now();
        let frames = self.frames;
        let page = if self.page.as_ref() == "list" {
            self.list().into_any_element()
        } else {
            div()
                .id("page")
                .size_full()
                .overflow_y_scroll()
                .track_scroll(&self.scroll)
                .child(self.controls(cx))
                .into_any_element()
        };
        let timing = gpui::canvas(
            |_, _, _| {},
            move |_, _, _, _| {
                if frames {
                    eprintln!("frame {:.2} ms", started.elapsed().as_secs_f64() * 1000.);
                }
            },
        );
        native_root(div().size_full().child(page).child(timing))
            .sidebar_title("Showcase")
            .title(if self.page.as_ref() == "list" {
                "List"
            } else {
                "Controls"
            })
            .subtitle(if self.page.as_ref() == "list" {
                "1000 rows"
            } else {
                "Every control"
            })
            .header_start(native_button("hb-new", "New").symbol("plus"))
            .header_end(native_button("hb-share", "Share").symbol("square.and.arrow.up"))
            .header_end(
                native_menu_button("hb-more", "ellipsis")
                    .accessible_label("Main Menu")
                    .entries(more_entries())
                    .on_select(|index, _, _| eprintln!("header menu picked {index}")),
            )
    }
}

/// A menu with a submenu: picks are depth-first indices, the submenu's rows counted.
fn more_entries() -> [MenuEntry; 5] {
    [
        MenuEntry::item("Rename").symbol("pencil"),
        MenuEntry::item("Sort By").submenu([
            MenuEntry::item("Name").checked(true),
            MenuEntry::item("Date Modified"),
            MenuEntry::item("Size"),
        ]),
        MenuEntry::item("Duplicate"),
        MenuEntry::Separator,
        MenuEntry::item("Delete").symbol("trash"),
    ]
}

fn main() {
    let page: SharedString = std::env::var("SHOWCASE_PAGE")
        .unwrap_or_else(|_| "controls".into())
        .into();
    let frames = std::env::var_os("SHOWCASE_FRAMES").is_some();
    // A narrower window shows the sidebar and the content one at a time.
    let width = std::env::var("SHOWCASE_WIDTH")
        .ok()
        .and_then(|width| width.parse::<f32>().ok())
        .unwrap_or(980.);
    init_log();
    gpui_platform::application().run(move |cx: &mut App| {
        tokens::init(cx);
        install_menus(cx);
        extend_menu(
            MenuSection::View,
            [MenuCommand::new("Refresh", Refresh).key("cmd-r")],
        );
        add_menu(
            "Showcase",
            [MenuCommand::new("Show Sidebar", ToggleSidebar).key("f9")],
        );
        replace_about_row(About);
        cx.on_action(|_: &Refresh, _| eprintln!("refresh"));
        cx.on_action(|_: &About, _| eprintln!("about"));

        let bounds = Bounds::centered(None, size(px(width), px(720.)), cx);
        let options = gpui::WindowOptions {
            window_bounds: Some(WindowBounds::Windowed(bounds)),
            ..window_options()
        };
        cx.open_window(options, move |window, cx| {
            let sidebar = NativeSidebar::install(
                window,
                cx,
                SidebarOptions {
                    reorderable: true,
                    draggable_rows: true,
                    ..SidebarOptions::default()
                },
            );
            sidebar.update(&[
                sidebar_group("g-show", "Showcase").children([
                    sidebar_item("controls", "Controls").symbol("square.grid.2x2"),
                    sidebar_item("list", "Long List")
                        .symbol("list.bullet")
                        .badge(1000),
                ]),
                sidebar_group("g-places", "Places").children([
                    sidebar_item("home", "Home").symbol("house"),
                    sidebar_item("docs", "Documents")
                        .symbol("folder")
                        .children([
                            sidebar_item("work", "Work")
                                .symbol("folder")
                                .draggable(true),
                            sidebar_item("taxes", "Taxes")
                                .symbol("folder")
                                .draggable(true),
                        ]),
                    sidebar_item("trash", "Trash")
                        .symbol("trash")
                        .accepts_drops(true),
                ]),
                // Symbols older icon themes lack, drawn from Pelage's own glyphs there.
                sidebar_group("g-mail", "Mail").children([
                    sidebar_item("inbox", "Inbox").symbol("tray.full").badge(3),
                    sidebar_item("flagged", "Flagged").symbol("flag"),
                    sidebar_item("tags", "Tags").symbol("tag"),
                    sidebar_item("weather", "Weather").symbol("weather-clear"),
                ]),
            ]);
            sidebar.on_reorder(|moved, _, _| eprintln!("reorder {moved:?}"));
            sidebar.on_drop_row(|dropped, _, _| eprintln!("drop row {dropped:?}"));
            sidebar.on_drop_paths(|dropped, _, _| eprintln!("drop paths {dropped:?}"));
            sidebar.set_selected(Some(page.as_ref()));
            if std::env::var_os("SHOWCASE_SHOW_CONTENT").is_some() {
                sidebar.show_content(true);
            }
            if std::env::var_os("SHOWCASE_WELCOME").is_some() {
                sidebar.set_hidden(true);
            }
            let view = cx.new(|_| Showcase {
                page: page.clone(),
                switch: true,
                check: CheckState::Mixed,
                radio: 0,
                segment: 1,
                slider: 0.4,
                ticks: 4.,
                stepper: 12.,
                choice: 0,
                due: 1,
                color: gpui::rgb(0x3584e4).into(),
                date: 1_796_000_000.,
                name: "Ada Lovelace".into(),
                password: "hunter2".into(),
                amount: "1,110.00".into(),
                search: String::new(),
                combo: "Medium".into(),
                picked: "Right-click for a menu".into(),
                list: UniformListScrollHandle::new(),
                scroll: ScrollHandle::new(),
                frames,
            });
            let weak = view.downgrade();
            sidebar.on_select(move |id, _, cx| {
                if let (Some(id), Some(view)) = (id.clone(), weak.upgrade()) {
                    view.update(cx, |this, cx| {
                        this.page = id;
                        cx.notify();
                    });
                }
            });
            cx.on_action(move |_: &ToggleSidebar, _| sidebar.toggle());
            view
        })
        .ok();
        cx.activate(true);
    });
}

/// Records at `RUST_LOG`'s level (`warn` by default) to stderr, so a renderer failure is visible.
struct Stderr(log::LevelFilter);

impl log::Log for Stderr {
    fn enabled(&self, metadata: &log::Metadata) -> bool {
        metadata.level() <= self.0
    }

    fn log(&self, record: &log::Record) {
        if self.enabled(record.metadata()) {
            eprintln!("{} {}: {}", record.level(), record.target(), record.args());
        }
    }

    fn flush(&self) {}
}

fn init_log() {
    let level = std::env::var("RUST_LOG")
        .ok()
        .and_then(|value| value.parse().ok())
        .unwrap_or(log::LevelFilter::Warn);
    if log::set_boxed_logger(Box::new(Stderr(level))).is_ok() {
        log::set_max_level(level);
    }
}
