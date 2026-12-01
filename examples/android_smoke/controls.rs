//! `NG_SMOKE_PAGE=controls`: every hosted control in its common states, the Material 3
//! Expressive realization on Android. The first screen holds the controls the smoke drives (a
//! button, a checkbox, a segment and a field); each reports where it is and the line a tap should
//! log, as `smoke: step <n> <tap|type:TEXT> <x> <y> expect <line>`.

use std::cell::RefCell;
use std::collections::HashMap;

use gpui::{
    AnyElement, App, AppContext, Bounds, Context, FontWeight, Hsla, InteractiveElement,
    IntoElement, ParentElement, Pixels, Render, ScrollHandle, SharedString, Styled, Window,
    WindowOptions, canvas, div, px, rgb,
};
use native_gpui::{
    ButtonBezel, CheckState, ColorWellStyle, ControlSize, DateElements, LevelStyle, MenuEntry,
    TrackingMode, native_button, native_checkbox, native_color_well, native_combo_box,
    native_context_menu, native_date_picker, native_label, native_level, native_path_control,
    native_popup, native_progress, native_radio, native_root, native_rule, native_scroll,
    native_search_field, native_secure_field, native_segmented, native_slider, native_spinner,
    native_stepper, native_symbol, native_text_field,
};

use native_gpui::core::theme::SystemColor;

use super::Palette;

const SEGMENTS: [&str; 3] = ["Day", "Week", "Month"];

struct Controls {
    taps: usize,
    sync: bool,
    select_all: CheckState,
    size: usize,
    segment: usize,
    name: String,
    password: String,
    search: String,
    combo: String,
    volume: f64,
    stepped: f64,
    count: f64,
    rating: f64,
    theme: usize,
    seconds: f64,
    color: Hsla,
    bold: bool,
    expanded: bool,
    scroll: ScrollHandle,
}

impl Controls {
    fn section(&self, title: &'static str, palette: &Palette) -> gpui::Div {
        div().flex().flex_col().gap(px(12.)).pt(px(24.)).child(
            div()
                .text_size(px(14.))
                .font_weight(FontWeight::MEDIUM)
                .text_color(palette.primary)
                .child(title),
        )
    }

    /// Each target sits in a row of its own, so its reporter is as wide as the control.
    fn basics(&mut self, palette: &Palette, cx: &mut Context<Self>) -> impl IntoElement {
        let checkbox_expect = if self.sync { "off" } else { "on" };
        let next_segment = (self.segment + 1) % SEGMENTS.len();
        self.section("Try it", palette)
            .child(
                div().flex().gap(px(8.)).items_center().child(target(
                    1,
                    "tap",
                    format!("smoke: button Save tapped {}", self.taps + 1),
                    |b| b.center(),
                    native_button("save", "Save")
                        .default_button(true)
                        .on_click(cx.listener(|this, _, _, cx| {
                            this.taps += 1;
                            log::info!("smoke: button Save tapped {}", this.taps);
                            cx.notify();
                        })),
                )),
            )
            .child(
                div().flex().child(target(
                    2,
                    "tap",
                    format!("smoke: checkbox Sync photos is {checkbox_expect}"),
                    |b| b.center(),
                    native_checkbox("sync", self.sync)
                        .title("Sync photos")
                        .on_change(cx.listener(|this, state: &CheckState, _, cx| {
                            this.sync = *state == CheckState::On;
                            log::info!(
                                "smoke: checkbox Sync photos is {}",
                                if this.sync { "on" } else { "off" }
                            );
                            cx.notify();
                        })),
                )),
            )
            .child(
                div().flex().child(target(
                    3,
                    "tap",
                    format!("smoke: segment {next_segment} picked"),
                    move |b| {
                        let width = f32::from(b.size.width) / SEGMENTS.len() as f32;
                        gpui::point(
                            b.left() + px(width * (next_segment as f32 + 0.5)),
                            b.center().y,
                        )
                    },
                    native_segmented("range", self.segment)
                        .segments(SEGMENTS)
                        .on_change(cx.listener(|this, index: &usize, _, cx| {
                            this.segment = *index;
                            log::info!("smoke: segment {index} picked");
                            cx.notify();
                        })),
                )),
            )
            .child(target(
                4,
                "type:hello",
                "smoke: field is hello".into(),
                |b| b.center(),
                native_text_field("name", &self.name)
                    .placeholder("Name")
                    .stretch()
                    .on_change(cx.listener(|this, text: &String, _, cx| {
                        this.name = text.clone();
                        log::info!("smoke: field is {text}");
                        cx.notify();
                    })),
            ))
    }

    fn buttons(&mut self, palette: &Palette, cx: &mut Context<Self>) -> impl IntoElement {
        let row = || div().flex().flex_wrap().gap(px(8.)).items_center();
        self.section("Buttons", palette)
            .child(
                row()
                    .child(native_button("filled", "Filled").default_button(true))
                    .child(native_button("tonal", "Tonal"))
                    .child(
                        native_button("outlined", "Outlined").bezel_style(ButtonBezel::SmallSquare),
                    )
                    .child(native_button("text", "Text").bezel_style(ButtonBezel::Toolbar)),
            )
            .child(
                row()
                    .child(
                        native_button("add", "Add")
                            .symbol("plus")
                            .default_button(true),
                    )
                    .child(native_button("fav", "Favourite").symbol("heart"))
                    .child(
                        native_button("edit", "Edit")
                            .symbol("pencil")
                            .bezel_style(ButtonBezel::SmallSquare),
                    )
                    .child(
                        native_button("delete", "Delete")
                            .symbol("trash")
                            .bezel_style(ButtonBezel::Toolbar),
                    )
                    .child(
                        native_button("bold", "Bold")
                            .symbol("textformat")
                            .on(self.bold)
                            .on_click(cx.listener(|this, _, _, cx| {
                                this.bold = !this.bold;
                                cx.notify();
                            })),
                    )
                    .child(
                        native_button("more", "More")
                            .bezel_style(ButtonBezel::Disclosure)
                            .on(self.expanded)
                            .on_click(cx.listener(|this, _, _, cx| {
                                this.expanded = !this.expanded;
                                cx.notify();
                            })),
                    )
                    .child(native_button("help", "Help").bezel_style(ButtonBezel::HelpButton)),
            )
            .child(
                row()
                    .child(native_button("share", "Share").trailing_symbol("square.and.arrow.up"))
                    .child(native_button("beta", "Beta").bezel_style(ButtonBezel::Badge))
                    .child(
                        native_button("options", "Options")
                            .bezel_style(ButtonBezel::PushDisclosure),
                    )
                    .child(native_button("off", "Disabled").enabled(false)),
            )
            .child(
                row()
                    .child(native_button("small", "Small").control_size(ControlSize::Small))
                    .child(
                        native_button("large", "Large")
                            .default_button(true)
                            .control_size(ControlSize::Large),
                    ),
            )
    }

    fn selection(&mut self, palette: &Palette, cx: &mut Context<Self>) -> impl IntoElement {
        let sizes = ["Small", "Medium", "Large"];
        self.section("Selection", palette)
            .child(
                native_checkbox("all", false)
                    .title("Select all")
                    .state(self.select_all)
                    .on_change(cx.listener(|this, state: &CheckState, _, cx| {
                        this.select_all = *state;
                        cx.notify();
                    })),
            )
            .child(
                native_checkbox("locked", true)
                    .title("Locked")
                    .enabled(false),
            )
            .child(
                div()
                    .flex()
                    .flex_col()
                    .children(sizes.iter().enumerate().map(|(index, title)| {
                        native_radio(("size", index), self.size == index)
                            .title(*title)
                            .on_change(cx.listener(move |this, _: &bool, _, cx| {
                                this.size = index;
                                cx.notify();
                            }))
                    })),
            )
            .child(
                native_segmented("views", 0)
                    .segments(["List", "Grid", "Columns"])
                    .symbols(["list.bullet", "square.grid.2x2", "slider.horizontal.3"])
                    .tracking_mode(TrackingMode::SelectAny),
            )
            .child(
                native_segmented("nav", 0)
                    .segments(["Back", "Forward"])
                    .tracking_mode(TrackingMode::Momentary)
                    .segment_enabled(1, false),
            )
    }

    fn text(&mut self, palette: &Palette, cx: &mut Context<Self>) -> impl IntoElement {
        self.section("Text", palette)
            .child(
                native_secure_field("password", &self.password)
                    .placeholder("Password")
                    .stretch()
                    .on_change(cx.listener(|this, text: &String, _, cx| {
                        this.password = text.clone();
                        cx.notify();
                    })),
            )
            .child(
                native_search_field("search", &self.search)
                    .placeholder("Search")
                    .stretch()
                    .on_change(cx.listener(|this, text: &String, _, cx| {
                        this.search = text.clone();
                        cx.notify();
                    })),
            )
            .child(
                native_combo_box("combo", &self.combo)
                    .items(["Small", "Medium", "Large"])
                    .placeholder("Size")
                    .stretch()
                    .on_change(cx.listener(|this, text: &String, _, cx| {
                        this.combo = text.clone();
                        cx.notify();
                    })),
            )
            .child(
                native_text_field("link", "ftp:/broken")
                    .error(true)
                    .stretch(),
            )
            .child(
                native_text_field("disabled", "Read only")
                    .enabled(false)
                    .stretch(),
            )
    }

    fn values(&mut self, palette: &Palette, cx: &mut Context<Self>) -> impl IntoElement {
        self.section("Values", palette)
            .child(native_slider("volume", self.volume).on_change(cx.listener(
                |this, value: &f64, _, cx| {
                    this.volume = *value;
                    cx.notify();
                },
            )))
            .child(
                native_slider("stepped", self.stepped)
                    .range(0., 4.)
                    .ticks(5)
                    .snap_to_ticks(true)
                    .on_change(cx.listener(|this, value: &f64, _, cx| {
                        this.stepped = *value;
                        cx.notify();
                    })),
            )
            .child(
                div()
                    .flex()
                    .items_center()
                    .gap(px(16.))
                    .child(
                        native_stepper("count", self.count)
                            .range(0., 10.)
                            .accessible_label("Copies")
                            .on_change(cx.listener(|this, value: &f64, _, cx| {
                                this.count = *value;
                                cx.notify();
                            })),
                    )
                    .child(
                        div()
                            .text_color(palette.on_surface)
                            .child(SharedString::from(format!("{} copies", self.count))),
                    ),
            )
            .child(native_progress("progress", self.volume))
            .child(native_progress("busy", 0.).indeterminate(true))
            .child(native_progress("thin", 0.3).control_size(ControlSize::Small))
            .child(
                div()
                    .flex()
                    .gap(px(16.))
                    .items_center()
                    .child(native_spinner("spinner"))
                    .child(native_spinner("partial").fraction(Some(0.65)))
                    .child(native_spinner("tiny").control_size(ControlSize::Small)),
            )
            .child(
                native_level("rating", self.rating)
                    .editable(true)
                    .on_change(cx.listener(|this, value: &f64, _, cx| {
                        this.rating = *value;
                        cx.notify();
                    })),
            )
            .child(
                native_level("battery", 4.)
                    .style(LevelStyle::ContinuousCapacity)
                    .range(0., 5.)
                    .warning_value(3.5)
                    .critical_value(4.5),
            )
    }

    fn pickers(&mut self, palette: &Palette, cx: &mut Context<Self>) -> impl IntoElement {
        self.section("Menus and pickers", palette)
            .child(
                native_popup("theme", self.theme)
                    .entries([
                        MenuEntry::item("Automatic").symbol("sparkles"),
                        MenuEntry::item("Light").symbol("sun.max"),
                        MenuEntry::item("Dark").symbol("moon"),
                    ])
                    .on_change(cx.listener(|this, index: &usize, _, cx| {
                        this.theme = *index;
                        cx.notify();
                    })),
            )
            .child(
                native_popup("actions", 0).pull_down(true).entries([
                    MenuEntry::item("Actions"),
                    MenuEntry::item("Rename").symbol("pencil"),
                    MenuEntry::item("Move")
                        .submenu([MenuEntry::item("Inbox"), MenuEntry::item("Archive")]),
                    MenuEntry::separator(),
                    MenuEntry::item("Delete").symbol("trash"),
                ]),
            )
            .child(
                native_date_picker("when", self.seconds)
                    .elements(DateElements::DateTime)
                    .on_change(cx.listener(|this, seconds: &f64, _, cx| {
                        this.seconds = *seconds;
                        cx.notify();
                    })),
            )
            .child(
                div()
                    .flex()
                    .gap(px(16.))
                    .items_center()
                    .child(
                        native_color_well("color", self.color)
                            .accessible_label("Accent")
                            .on_change(cx.listener(|this, color: &Hsla, _, cx| {
                                this.color = *color;
                                cx.notify();
                            })),
                    )
                    .child(native_color_well("mini", self.color).style(ColorWellStyle::Minimal))
                    .child(native_color_well("wide", self.color).style(ColorWellStyle::Expanded)),
            )
            .child(native_path_control(
                "path",
                "/storage/emulated/0/Documents/Notes",
            ))
            .child(
                native_context_menu(
                    "card",
                    div()
                        .h(px(72.))
                        .rounded(px(16.))
                        .bg(palette.container)
                        .flex()
                        .items_center()
                        .px(px(16.))
                        .child("Long press for a menu"),
                )
                .entries([
                    MenuEntry::item("Copy").symbol("doc.on.doc"),
                    MenuEntry::item("Share").symbol("square.and.arrow.up"),
                    MenuEntry::separator(),
                    MenuEntry::item("Delete").symbol("trash"),
                ])
                .on_select(|index, _, _| log::info!("smoke: context menu row {index}")),
            )
    }

    fn statics(&mut self, palette: &Palette) -> impl IntoElement {
        let symbols = [
            "house",
            "magnifyingglass",
            "gear",
            "star.fill",
            "heart",
            "trash",
            "folder",
            "bell",
        ];
        self.section("Labels and symbols", palette)
            .child(native_label("primary", "Primary label"))
            .child(native_label("secondary", "Secondary label").color(SystemColor::SecondaryLabel))
            .child(native_label("accent", "Accent label").color(SystemColor::ControlAccent))
            .child(native_label("orange", "Orange label").color(SystemColor::SystemOrange))
            .child(native_label("disabled-label", "Disabled label").disabled(true))
            .child(div().h(px(1.)).w_full().child(native_rule("rule")))
            .child(
                div()
                    .flex()
                    .gap(px(16.))
                    .children(symbols.iter().enumerate().map(|(index, name)| {
                        native_symbol(("symbol", index), name, 24., FontWeight::NORMAL)
                            .tint(SystemColor::SecondaryLabel)
                    })),
            )
    }
}

/// `child` with a reporter on top that logs the step's tap point in pixels when it changes.
fn target(
    step: u32,
    action: &'static str,
    expect: String,
    point: impl Fn(Bounds<Pixels>) -> gpui::Point<Pixels> + 'static,
    child: impl IntoElement,
) -> AnyElement {
    div()
        .relative()
        .child(child)
        .child(
            canvas(
                |_, _, _| {},
                move |bounds, _, window, _| {
                    report(step, action, &expect, point(bounds), window.scale_factor())
                },
            )
            .absolute()
            .top_0()
            .left_0()
            .size_full(),
        )
        .into_any_element()
}

fn report(step: u32, action: &str, expect: &str, at: gpui::Point<Pixels>, scale: f32) {
    thread_local! {
        static LAST: RefCell<HashMap<u32, String>> = RefCell::new(HashMap::new());
    }
    let x = (f32::from(at.x) * scale).round() as i32;
    let y = (f32::from(at.y) * scale).round() as i32;
    let line = format!("smoke: step {step} {action} {x} {y} expect {expect}");
    let changed = LAST.with_borrow_mut(|last| {
        if last.get(&step) == Some(&line) {
            return false;
        }
        last.insert(step, line.clone());
        true
    });
    if changed {
        log::info!("{line}");
    }
}

impl Render for Controls {
    fn render(&mut self, window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let palette = Palette::new(window.appearance());
        let viewport = window.viewport_size();
        let visible = window.fully_visible_bounds();
        let bottom = viewport.height - visible.bottom();
        let basics = self.basics(&palette, cx).into_any_element();
        let buttons = self.buttons(&palette, cx).into_any_element();
        let selection = self.selection(&palette, cx).into_any_element();
        let text = self.text(&palette, cx).into_any_element();
        let values = self.values(&palette, cx).into_any_element();
        let pickers = self.pickers(&palette, cx).into_any_element();
        let statics = self.statics(&palette).into_any_element();
        native_root(
            div()
                .id("controls")
                .size_full()
                .bg(palette.surface)
                .text_color(palette.on_surface)
                .flex()
                .flex_col()
                .pt(visible.top())
                .pl(visible.left())
                .pr(viewport.width - visible.right())
                .child(
                    div()
                        .px(px(16.))
                        .pt(px(16.))
                        .text_size(px(32.))
                        .line_height(px(40.))
                        .child("Controls"),
                )
                .child(
                    div().flex_1().min_h_0().child(
                        native_scroll("page", &self.scroll).child(
                            div()
                                .px(px(16.))
                                .pb(bottom + px(32.))
                                .flex()
                                .flex_col()
                                .child(basics)
                                .child(buttons)
                                .child(selection)
                                .child(text)
                                .child(values)
                                .child(pickers)
                                .child(statics),
                        ),
                    ),
                ),
        )
    }
}

pub fn open(cx: &mut App) {
    cx.open_window(WindowOptions::default(), |window, cx| {
        cx.new(|cx| {
            cx.observe_window_appearance(window, |_, _, cx| cx.notify())
                .detach();
            Controls {
                taps: 0,
                sync: false,
                select_all: CheckState::Mixed,
                size: 1,
                segment: 0,
                name: String::new(),
                password: "hunter2".into(),
                search: String::new(),
                combo: String::new(),
                volume: 0.6,
                stepped: 2.,
                count: 2.,
                rating: 3.5,
                theme: 0,
                seconds: 1_798_675_200.,
                color: rgb(0x6750a4).into(),
                bold: true,
                expanded: false,
                scroll: ScrollHandle::new(),
            }
        })
    })
    .expect("open the controls window");
    cx.activate(true);
}
