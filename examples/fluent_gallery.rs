//! Every control on Windows: WinUI 3 in XAML islands, the menu bar and the navigation pane.
//!
//! `NG_QUIT_AFTER=<seconds>` quits on its own, for a CI run that screenshots the window first.
//! `RUST_LOG=info` logs to stderr, each handler included, so a smoke test can see it fire.

use std::time::Duration;

use gpui::{
    App, Bounds, Context, Hsla, Render, SharedString, Window, WindowBounds, actions, div, point,
    prelude::*, px, rgb, size,
};
use native_gpui::dialogs;
use native_gpui::sidebar::{NativeSidebar, SidebarMetrics, SidebarOptions};
use native_gpui::{
    Alert, AlertRole, AlertStyle, CheckState, ControlSize, DateElements, LevelStyle, MenuCommand,
    MenuEntry, MenuSection, Theme, Toast, add_menu, extend_menu, form_button_row, form_row,
    form_section, install_menus, native_button, native_checkbox, native_color_well,
    native_combo_box, native_context_menu, native_date_picker, native_form, native_label,
    native_level, native_path_control, native_popup, native_progress, native_radio, native_root,
    native_rule, native_search_field, native_secure_field, native_segmented, native_slider,
    native_spinner, native_stepper, native_switch, native_symbol, native_text_field, on_menu_state,
    present_alert, replace_about_row, show_toast, sidebar_group, sidebar_item, window_options,
};

actions!(gallery, [Reset, ToggleCompact, OpenFile, About]);

struct Gallery {
    page: SharedString,
    switch: bool,
    checked: CheckState,
    radio: usize,
    segment: usize,
    slider: f64,
    level: f64,
    stepper: f64,
    rating: f64,
    choice: usize,
    color: Hsla,
    date: f64,
    text: String,
    secret: String,
    search: String,
    combo: String,
    compact: bool,
    picked: Option<usize>,
    asked: usize,
    wifi: bool,
    band: usize,
    proxy: String,
    dns: bool,
    name: String,
}

impl Gallery {
    fn ask(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        self.asked += 1;
        let asked = self.asked;
        let answer = present_alert(
            Alert::new("Delete Report?")
                .message("This can’t be undone.")
                .button("Delete", AlertRole::Destructive)
                .button("Cancel", AlertRole::Cancel)
                .style(AlertStyle::Critical),
            window,
            cx,
        );
        cx.spawn(async move |_, _| {
            log::info!("gallery: alert {asked} -> {:?}", answer.await);
        })
        .detach();
    }

    fn forms(&mut self, cx: &mut Context<Self>) -> impl IntoElement {
        div().p_6().child(
            native_form("settings")
                .section(
                    form_section()
                        .title("Network")
                        .row(
                            form_row("wifi", "Wi-Fi")
                                .subtitle("Connect to nearby networks")
                                .icon("wifi")
                                .switch(
                                    self.wifi,
                                    cx.listener(|this, on: &bool, _, cx| {
                                        log::info!("gallery: form wifi {on}");
                                        this.wifi = *on;
                                        cx.notify();
                                    }),
                                ),
                        )
                        .row(
                            form_row("band", "Band")
                                .icon("antenna.radiowaves.left.and.right")
                                .popup(
                                    ["Automatic", "2.4 GHz", "5 GHz"],
                                    self.band,
                                    cx.listener(|this, index: &usize, _, cx| {
                                        this.band = *index;
                                        cx.notify();
                                    }),
                                ),
                        )
                        .row(
                            form_row("advanced", "Advanced")
                                .subtitle("Proxy and DNS")
                                .icon("gearshape")
                                .expander(
                                    vec![
                                        form_row("proxy", "Proxy").entry(
                                            self.proxy.clone(),
                                            cx.listener(|this, text: &String, _, cx| {
                                                this.proxy.clone_from(text);
                                                cx.notify();
                                            }),
                                        ),
                                        form_row("dns", "Encrypted DNS").switch(
                                            self.dns,
                                            cx.listener(|this, on: &bool, _, cx| {
                                                this.dns = *on;
                                                cx.notify();
                                            }),
                                        ),
                                    ],
                                    true,
                                ),
                        ),
                )
                .section(
                    form_section()
                        .title("Account")
                        .description("Signed in on this device")
                        .row(form_row("name", "Name").icon("person").entry(
                            self.name.clone(),
                            cx.listener(|this, text: &String, _, cx| {
                                this.name.clone_from(text);
                                cx.notify();
                            }),
                        ))
                        .row(
                            form_row("devices", "Devices")
                                .subtitle("3 signed in")
                                .icon("laptopcomputer")
                                .on_activate(|_, _, _| log::info!("gallery: form devices")),
                        )
                        .row(
                            form_button_row("sign-out", "Sign Out", |_, _, _| {
                                log::info!("gallery: form sign out")
                            })
                            .destructive(),
                        ),
                ),
        )
    }

    fn row(&self, name: &'static str) -> gpui::Div {
        div()
            .flex()
            .items_center()
            .gap_4()
            .min_h(px(44.))
            .child(div().w(px(120.)).child(native_label(name, name)))
    }

    fn controls(&mut self, cx: &mut Context<Self>) -> impl IntoElement {
        div()
            .flex()
            .flex_col()
            .gap_1()
            .p_6()
            .max_w(px(800.))
            .child(
                self.row("Buttons")
                    .child(native_button("save", "Save").default_button(true).on_click(
                        cx.listener(|this, _, _, cx| {
                            log::info!("gallery: save clicked");
                            this.picked = None;
                            cx.notify();
                        }),
                    ))
                    .child(native_button("cancel", "Cancel"))
                    .child(native_button("trash", "Trash").symbol("trash"))
                    .child(native_button("archive", "Archive").enabled(false)),
            )
            .child(
                self.row("Feedback")
                    .child(
                        native_button("ask", "Delete…")
                            .on_click(cx.listener(|this, _, window, cx| this.ask(window, cx))),
                    )
                    .child(native_button("notify", "Notify").on_click(|_, window, cx| {
                        show_toast(
                            Toast::new("Report Moved to Archive").action("Undo", |_, _| {
                                log::info!("gallery: toast undo");
                            }),
                            window,
                            cx,
                        );
                    })),
            )
            .child(
                self.row("Toggles")
                    .child(native_switch("switch", self.switch).on_change(cx.listener(
                        |this, on: &bool, _, cx| {
                            log::info!("gallery: switch {on}");
                            this.switch = *on;
                            cx.notify();
                        },
                    )))
                    .child(
                        native_checkbox("check", false)
                            .state(self.checked)
                            .title("Mixed Allowed")
                            .on_change(cx.listener(|this, state: &CheckState, _, cx| {
                                log::info!("gallery: check {state:?}");
                                this.checked = *state;
                                cx.notify();
                            })),
                    )
                    .children((0..2).map(|index| {
                        native_radio(("radio", index), self.radio == index)
                            .title(if index == 0 { "Daily" } else { "Weekly" })
                            .on_change(cx.listener(move |this, _: &bool, _, cx| {
                                this.radio = index;
                                cx.notify();
                            }))
                    })),
            )
            .child(
                self.row("Segments").child(
                    native_segmented("segments", self.segment)
                        .segments(["List", "Grid", "Columns"])
                        .on_change(cx.listener(|this, index: &usize, _, cx| {
                            log::info!("gallery: segment {index}");
                            this.segment = *index;
                            cx.notify();
                        })),
                ),
            )
            .child(
                self.row("Slider").child(
                    div().w(px(260.)).child(
                        native_slider("slider", self.slider)
                            .ticks(5)
                            .on_change(cx.listener(|this, value: &f64, _, cx| {
                                log::info!("gallery: slider {value:.2}");
                                this.slider = *value;
                                cx.notify();
                            })),
                    ),
                ),
            )
            .child(
                // A range that starts above zero, following a value the app changes on its own.
                self.row("Level").child(
                    div().w(px(260.)).child(
                        native_slider("level", self.level)
                            .range(10., 20.)
                            .on_change(cx.listener(|this, value: &f64, _, cx| {
                                log::info!("gallery: level {value:.1}");
                                this.level = *value;
                                cx.notify();
                            })),
                    ),
                ),
            )
            .child(
                self.row("Numbers")
                    .child(
                        native_stepper("stepper", self.stepper)
                            .range(0., 10.)
                            .on_change(cx.listener(|this, value: &f64, _, cx| {
                                this.stepper = *value;
                                cx.notify();
                            })),
                    )
                    .child(
                        native_level("rating", self.rating)
                            .editable(true)
                            .on_change(cx.listener(|this, value: &f64, _, cx| {
                                this.rating = *value;
                                cx.notify();
                            })),
                    ),
            )
            .child(
                self.row("Progress")
                    .child(
                        div()
                            .w(px(200.))
                            .child(native_progress("progress", self.slider)),
                    )
                    .child(native_spinner("spinner"))
                    .child(native_spinner("small spinner").control_size(ControlSize::Small))
                    .child(native_spinner("done").fraction(Some(0.6)))
                    .child(
                        div().w(px(120.)).child(
                            native_level("battery", self.slider * 5.)
                                .style(LevelStyle::ContinuousCapacity)
                                .warning_value(3.5)
                                .critical_value(4.5),
                        ),
                    ),
            )
            .child(
                self.row("Pickers")
                    .child(
                        native_popup("popup", self.choice)
                            .items(["Automatic", "Light", "Dark"])
                            .on_change(cx.listener(|this, index: &usize, _, cx| {
                                this.choice = *index;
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
                            .elements(DateElements::DateTime)
                            .on_change(cx.listener(|this, seconds: &f64, _, cx| {
                                this.date = *seconds;
                                cx.notify();
                            })),
                    ),
            )
            .child(
                self.row("Text").child(
                    native_text_field("text", &self.text)
                        .placeholder("Name")
                        .on_change(cx.listener(|this, text: &String, _, cx| {
                            log::info!("gallery: text {text:?}");
                            this.text = text.clone();
                            cx.notify();
                        })),
                ),
            )
            .child(
                self.row("")
                    .child(
                        native_secure_field("secret", &self.secret)
                            .placeholder("Password")
                            .on_change(cx.listener(|this, text: &String, _, cx| {
                                this.secret = text.clone();
                                cx.notify();
                            })),
                    )
                    .child(
                        native_search_field("search", &self.search)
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
            .child(div().h(px(1.)).my_2().child(native_rule("rule")))
            .child(
                self.row("Path").child(
                    div()
                        .flex_1()
                        .child(native_path_control("path", r"C:\Users\Public\Documents")),
                ),
            )
            .child(
                self.row("Menu").child(
                    native_context_menu(
                        "context",
                        div()
                            .flex()
                            .items_center()
                            .gap_2()
                            .p_3()
                            .rounded(px(6.))
                            .border_1()
                            .border_color(rgb(0x8a8a8a))
                            .child(native_symbol(
                                "icon",
                                "folder",
                                16.,
                                gpui::FontWeight::NORMAL,
                            ))
                            .child(native_label(
                                "hint",
                                match self.picked {
                                    Some(index) => ["Open", "", "Rename", "Delete"]
                                        .get(index)
                                        .copied()
                                        .unwrap_or(""),
                                    None => "Right-Click Here",
                                },
                            )),
                    )
                    .entries([
                        MenuEntry::item("Open")
                            .symbol("folder")
                            .key("o", gpui::Modifiers::command()),
                        MenuEntry::separator(),
                        MenuEntry::item("Rename"),
                        MenuEntry::item("Delete").symbol("trash"),
                    ])
                    .on_select(cx.listener(|this, index: &usize, _, cx| {
                        this.picked = Some(*index);
                        cx.notify();
                    })),
                ),
            )
    }
}

impl Render for Gallery {
    fn render(&mut self, window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let metrics = cx
            .try_global::<SidebarMetrics>()
            .copied()
            .unwrap_or_default();
        let dark = Theme::global(cx).appearance == native_gpui::core::theme::Appearance::Dark;
        let _ = window;
        native_root(
            div()
                .size_full()
                .pl(metrics.left)
                .pr(metrics.right)
                .text_color(if dark { rgb(0xffffff) } else { rgb(0x1a1a1a) })
                .child(
                    div()
                        .id("scroll")
                        .size_full()
                        .overflow_y_scroll()
                        .map(|scroll| {
                            if self.page == "forms" {
                                scroll.child(self.forms(cx).into_any_element())
                            } else {
                                scroll.child(self.controls(cx).into_any_element())
                            }
                        }),
                ),
        )
    }
}

struct AboutView;

impl Render for AboutView {
    fn render(&mut self, _: &mut Window, _: &mut Context<Self>) -> impl IntoElement {
        native_root(
            div()
                .size_full()
                .flex()
                .flex_col()
                .items_center()
                .justify_center()
                .gap_4()
                .child(native_label("about", "Native GPUI Gallery"))
                .child(
                    native_button("ok", "OK")
                        .default_button(true)
                        .on_click(|_, window, _| {
                            log::info!("gallery: about closed");
                            window.remove_window();
                        }),
                ),
        )
    }
}

fn open_about(cx: &mut App) {
    let opened = cx.open_window(
        gpui::WindowOptions {
            titlebar: Some(gpui::TitlebarOptions {
                title: Some("About".into()),
                ..window_options().titlebar.unwrap_or_default()
            }),
            window_bounds: Some(WindowBounds::centered(size(px(360.), px(220.)), cx)),
            is_resizable: false,
            ..window_options()
        },
        |window, cx| {
            log::info!("gallery: about opened");
            window.on_window_should_close(cx, |_, _| {
                log::info!("gallery: about closed");
                true
            });
            cx.new(|_| AboutView)
        },
    );
    if let Err(error) = opened {
        log::error!("gallery: about: {error}");
    }
}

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

fn main() {
    init_log();
    gpui_platform::application().run(|cx: &mut App| {
        install_menus(cx);
        add_menu(
            "Gallery",
            [
                MenuCommand::new("Reset", Reset).key("cmd-r"),
                MenuCommand::new("Compact", ToggleCompact).key("cmd-shift-c"),
            ],
        );
        extend_menu(
            MenuSection::File,
            [MenuCommand::new("Open…", OpenFile).key("cmd-o")],
        );
        on_menu_state(|action| {
            action
                .as_any()
                .is::<ToggleCompact>()
                .then(|| CheckState::from(false))
        });

        let window = cx
            .open_window(
                gpui::WindowOptions {
                    titlebar: Some(gpui::TitlebarOptions {
                        title: Some("Gallery".into()),
                        ..window_options().titlebar.unwrap_or_default()
                    }),
                    window_bounds: Some(WindowBounds::Windowed(Bounds {
                        origin: point(px(160.), px(120.)),
                        size: size(px(1100.), px(760.)),
                    })),
                    ..window_options()
                },
                |window, cx| {
                    let sidebar = NativeSidebar::install(window, cx, SidebarOptions::default());
                    sidebar.update(&[
                        sidebar_group("controls", "Controls").children([
                            sidebar_item("buttons", "Buttons").symbol("square.and.pencil"),
                            sidebar_item("toggles", "Toggles").symbol("checkmark.circle"),
                            sidebar_item("ranges", "Ranges")
                                .symbol("slider.horizontal.3")
                                .badge(3),
                        ]),
                        sidebar_group("more", "More").children([
                            sidebar_item("pickers", "Pickers").symbol("calendar"),
                            sidebar_item("text", "Text").symbol("textformat"),
                            sidebar_item("forms", "Forms").symbol("list.bullet"),
                        ]),
                    ]);
                    sidebar.set_selected(Some("buttons"));
                    let gallery = cx.new(|_| Gallery {
                        page: "buttons".into(),
                        switch: true,
                        checked: CheckState::Mixed,
                        radio: 0,
                        segment: 1,
                        slider: 0.4,
                        level: 12.,
                        stepper: 3.,
                        rating: 3.,
                        choice: 0,
                        color: rgb(0x0078d4).into(),
                        date: 1_767_225_600.,
                        text: String::new(),
                        secret: String::new(),
                        search: String::new(),
                        combo: "Medium".into(),
                        compact: false,
                        picked: None,
                        asked: 0,
                        wifi: true,
                        band: 0,
                        proxy: String::new(),
                        dns: true,
                        name: "Alex".into(),
                    });
                    let weak = gallery.downgrade();
                    sidebar.on_settings(|_, _| log::info!("gallery: settings"));
                    sidebar.on_select(move |id, _, cx| {
                        log::info!("gallery: page {id:?}");
                        if let (Some(id), Some(gallery)) = (id.clone(), weak.upgrade()) {
                            gallery.update(cx, |gallery, cx| {
                                gallery.page = id;
                                cx.notify();
                            });
                        }
                    });
                    gallery
                },
            )
            .expect("the gallery window opens");

        cx.on_action(move |_: &ToggleCompact, cx| {
            let _ = window.update(cx, |gallery, window, cx| {
                gallery.compact = !gallery.compact;
                if let Some(sidebar) = NativeSidebar::get(window, cx) {
                    sidebar.set_collapsed(gallery.compact);
                }
            });
        });
        cx.on_action(move |_: &Reset, cx| {
            let _ = window.update(cx, |gallery, _, cx| {
                gallery.slider = 0.4;
                gallery.stepper = 3.;
                cx.notify();
            });
        });
        cx.on_action(move |_: &OpenFile, cx| {
            let _ = window.update(cx, |_, window, cx| {
                let picked = dialogs::open_files(window, cx, dialogs::OpenOptions::files());
                cx.spawn(async move |_, _| {
                    if let Ok(paths) = picked.await {
                        eprintln!("opened {paths:?}");
                    }
                })
                .detach();
            });
        });

        replace_about_row(About);
        cx.on_action(|_: &About, cx| open_about(cx));
        // The last window closing quits, as a Windows app does.
        cx.on_window_closed(|cx, _| {
            if cx.windows().is_empty() {
                log::info!("gallery: quit");
                cx.quit();
            }
        })
        .detach();
        // The app moves the level on its own a second in; the slider must follow.
        cx.spawn(async move |cx| {
            cx.background_executor().timer(Duration::from_secs(1)).await;
            let _ = window.update(cx, |gallery, _, cx| {
                gallery.level = 17.;
                log::info!("gallery: level set 17");
                cx.notify();
            });
        })
        .detach();

        if let Some(seconds) = std::env::var("NG_QUIT_AFTER")
            .ok()
            .and_then(|value| value.parse::<u64>().ok())
        {
            cx.spawn(async move |cx| {
                cx.background_executor()
                    .timer(Duration::from_secs(seconds))
                    .await;
                cx.update(|cx| cx.quit());
            })
            .detach();
        }
        cx.activate(true);
    });
}
