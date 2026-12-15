//! GPUI on gpui_android with hosted Material controls: a large title and a list of 40 rows drawn
//! edge to edge, kept clear of the status bar, the display cutout and the navigation bar, each row
//! ending in a `native_switch` (Material 3 Expressive's `Switch` on Android). Rows highlight on
//! touch, the list flings with Android's own friction, and the switches move with their rows.
//!
//! Build and run on a device or emulator with `scripts/android/run.sh android_smoke`. It runs on
//! the desktop too (`cargo run --example android_smoke`). `NG_SMOKE_PAGE=controls` shows every
//! hosted control instead.

use std::cell::Cell;

use gpui::{
    App, AppContext, Bounds, Context, FontWeight, Hsla, InteractiveElement, IntoElement,
    ParentElement, Pixels, Render, ScrollHandle, SharedString, StatefulInteractiveElement, Styled,
    Window, WindowAppearance, WindowOptions, accesskit::Role, canvas, div, prelude::FluentBuilder,
    px, rgb,
};
use pelage::{native_root, native_scroll, native_switch};

#[path = "android_smoke/controls.rs"]
mod controls;
#[path = "android_smoke/field.rs"]
mod field;
#[path = "android_smoke/nav.rs"]
mod nav;

const ROWS: usize = 40;

/// Material 3 baseline roles.
struct Palette {
    surface: Hsla,
    container: Hsla,
    pressed: Hsla,
    outline: Hsla,
    on_surface: Hsla,
    on_surface_variant: Hsla,
    primary: Hsla,
    on_primary: Hsla,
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
            pressed: pick(0xe6e0e9, 0x36343b),
            outline: pick(0xcac4d0, 0x49454f),
            on_surface: pick(0x1d1b20, 0xe6e0e9),
            on_surface_variant: pick(0x49454f, 0xcac4d0),
            primary: pick(0x6750a4, 0xd0bcff),
            on_primary: pick(0xffffff, 0x381e72),
        }
    }
}

struct Smoke {
    selected: Option<usize>,
    on: [bool; ROWS],
    scroll: ScrollHandle,
}

const TOPICS: [&str; 8] = [
    "Inbox",
    "Photos",
    "Travel",
    "Recipes",
    "Music",
    "Reading list",
    "Fitness",
    "Receipts",
];

impl Smoke {
    fn row(&self, index: usize, palette: &Palette, cx: &mut Context<Self>) -> impl IntoElement {
        let title: SharedString = format!("{} {}", TOPICS[index % TOPICS.len()], index + 1).into();
        let detail: SharedString =
            format!("{} items, updated {} min ago", index * 3 + 2, index + 1).into();
        let selected = self.selected == Some(index);
        let initial: SharedString = title.chars().take(1).collect::<String>().into();
        div()
            .id(("row", index))
            .role(Role::Button)
            .aria_label(title.clone())
            .h(px(72.))
            .px(px(16.))
            .flex()
            .items_center()
            .gap(px(16.))
            .when(selected, |row| row.bg(palette.pressed))
            .active(|style| style.bg(palette.pressed))
            .on_click(cx.listener(move |this, _, _, cx| {
                this.selected = Some(index);
                cx.notify();
            }))
            .child(
                div()
                    .size(px(40.))
                    .rounded_full()
                    .flex()
                    .items_center()
                    .justify_center()
                    .bg(palette.primary)
                    .text_color(palette.on_primary)
                    .font_weight(FontWeight::MEDIUM)
                    .child(initial),
            )
            .child(
                div()
                    .flex_1()
                    .flex()
                    .flex_col()
                    .child(
                        div()
                            .text_size(px(16.))
                            .text_color(palette.on_surface)
                            .child(title.clone()),
                    )
                    .child(
                        div()
                            .text_size(px(14.))
                            .text_color(palette.on_surface_variant)
                            .child(detail),
                    ),
            )
            .child(
                div()
                    .relative()
                    .child(
                        native_switch(("switch", index), self.on[index])
                            .accessible_label(title)
                            .on_change(cx.listener(move |this, on: &bool, _, cx| {
                                this.on[index] = *on;
                                log::info!(
                                    "smoke: switch {} is {}",
                                    index + 1,
                                    if *on { "on" } else { "off" }
                                );
                                cx.notify();
                            })),
                    )
                    .when(index == 0, |cell| {
                        let expect = if self.on[0] { "off" } else { "on" };
                        cell.child(
                            canvas(
                                |_, _, _| {},
                                move |bounds, _, window, _| {
                                    report_tap_target(bounds, window.scale_factor(), expect)
                                },
                            )
                            .absolute()
                            .top_0()
                            .left_0()
                            .size_full(),
                        )
                    }),
            )
    }
}

impl Render for Smoke {
    fn render(&mut self, window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let palette = Palette::new(window.appearance());
        let viewport = window.viewport_size();
        let visible = window.fully_visible_bounds();
        let top = visible.top();
        let left = visible.left();
        let right = viewport.width - visible.right();
        let bottom = viewport.height - visible.bottom();
        native_root(
            div()
                .id("smoke")
                .size_full()
                .bg(palette.surface)
                .text_color(palette.on_surface)
                .flex()
                .flex_col()
                .pt(top)
                .pl(left)
                .pr(right)
                .child(
                    div()
                        .id("title")
                        .role(Role::Heading)
                        .px(px(16.))
                        .pt(px(24.))
                        .pb(px(16.))
                        .text_size(px(32.))
                        .line_height(px(40.))
                        .child("Smoke"),
                )
                .child(
                    div().flex_1().min_h_0().child(
                        native_scroll("rows", &self.scroll).child(
                            // Padding, not a margin: the scroll extent counts it, so the last row
                            // stops clear of the navigation bar.
                            div().px(px(16.)).pb(bottom + px(16.)).child(
                                div()
                                    .rounded(px(16.))
                                    .overflow_hidden()
                                    .bg(palette.container)
                                    .border_1()
                                    .border_color(palette.outline)
                                    .children((0..ROWS).map(|index| self.row(index, &palette, cx))),
                            ),
                        ),
                    ),
                ),
        )
    }
}

/// Tells `scripts/android/smoke.sh` where the first switch is on screen, in pixels, and the line
/// a tap there should log. Logged only when it changes.
fn report_tap_target(bounds: Bounds<Pixels>, scale: f32, expect: &'static str) {
    thread_local! {
        static LAST: Cell<Option<(i32, i32, &'static str)>> = const { Cell::new(None) };
    }
    let center = bounds.center();
    let x = (f32::from(center.x) * scale).round() as i32;
    let y = (f32::from(center.y) * scale).round() as i32;
    if LAST.replace(Some((x, y, expect))) != Some((x, y, expect)) {
        log::info!("smoke: tap {x} {y} expect smoke: switch 1 is {expect}");
    }
}

#[path = "smoke_pages/feedback.rs"]
mod feedback;
#[path = "smoke_pages/form.rs"]
mod form;
#[path = "smoke_pages/sheet.rs"]
mod sheet;
#[path = "smoke_pages/steps.rs"]
mod steps;

/// `NG_SMOKE_PAGE` picks a page other slices' smokes add; without it, the switch list.
fn launch(cx: &mut App) {
    match std::env::var("NG_SMOKE_PAGE").as_deref() {
        Ok("controls") => return controls::open(cx),
        Ok("feedback") => return feedback::open(cx),
        Ok("form") => return form::open(cx),
        Ok("sheet") => return sheet::open(cx),
        Ok("nav") => return nav::open(cx),
        _ => {}
    }
    cx.open_window(WindowOptions::default(), |window, cx| {
        cx.new(|cx| {
            cx.observe_window_appearance(window, |_, _, cx| cx.notify())
                .detach();
            Smoke {
                selected: None,
                on: std::array::from_fn(|index| index % 3 == 0),
                scroll: ScrollHandle::new(),
            }
        })
    })
    .expect("open the smoke window");
    cx.activate(true);
}

pelage::android_main!(launch);

fn main() {
    gpui_platform::application().run(launch);
}
