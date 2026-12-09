//! Banners, split buttons and status pages in each of their states, from one codebase on every
//! platform: an `AdwBanner`, `AdwSplitButton` and `AdwStatusPage` on Linux, an `InfoBar` and a
//! `SplitButton` on Windows, Material 3 Expressive on Android.
//!
//! `NG_COMPONENTS_EMPTY=1` opens on the empty library, the status page filling the view, and
//! `NG_QUIT_AFTER=<seconds>` quits on its own. Each handler logs one `components:` line.

use std::time::Duration;

use gpui::{
    App, Bounds, Context, Div, Render, SharedString, Window, WindowBounds, WindowOptions, div,
    prelude::*, px, size,
};
use pelage::tokens::{SystemColor, system_color};
use pelage::{
    BannerSeverity, MenuEntry, native_banner, native_button, native_root, native_split_button,
    native_status_page, tokens, window_options,
};

const FORMATS: [&str; 3] = ["PDF", "PNG Image", "Plain Text"];

struct Components {
    offline: bool,
    empty: bool,
    format: usize,
}

fn note(what: impl std::fmt::Display) {
    eprintln!("INFO components: {what}");
}

fn caption(text: &'static str) -> Div {
    div()
        .text_color(system_color(SystemColor::SecondaryLabel))
        .text_size(px(12.))
        .child(text)
}

impl Components {
    fn banners(&self, cx: &mut Context<Self>) -> Div {
        div()
            .flex()
            .flex_col()
            .gap(px(12.))
            .child(
                native_banner("offline", "No Internet Connection")
                    .button("Retry")
                    .severity(BannerSeverity::Warning)
                    .revealed(self.offline)
                    .on_button(cx.listener(|this, _, _, cx| {
                        note("banner Retry");
                        this.offline = false;
                        cx.notify();
                    })),
            )
            .child(
                native_banner("update", "An Update Is Ready")
                    .button("Restart")
                    .suggested(true),
            )
            .child(native_banner("read-only", "This Folder Is Read-Only"))
            .child(
                native_banner(
                    "error",
                    "Some files could not be synced because the server is out of space",
                )
                .button("Details")
                .severity(BannerSeverity::Error),
            )
    }

    fn split_buttons(&self, cx: &mut Context<Self>) -> Div {
        let pick = cx.listener(|this, index: &usize, _, cx| {
            note(format_args!("split pick {index}"));
            this.format = *index;
            cx.notify();
        });
        div()
            .flex()
            .flex_wrap()
            .items_center()
            .gap(px(12.))
            .px(px(16.))
            .child(
                native_split_button("export", format!("Export {}", FORMATS[self.format]))
                    .items(FORMATS)
                    .on_click(|_, _, _| note("split Export"))
                    .on_select(pick),
            )
            .child(
                native_split_button("save", "Save")
                    .suggested(true)
                    .entries([
                        MenuEntry::item("Save As…"),
                        MenuEntry::item("Save a Copy…"),
                        MenuEntry::separator(),
                        MenuEntry::item("Revert"),
                    ])
                    .on_click(|_, _, _| note("split Save")),
            )
            .child(
                native_split_button("share", "Share")
                    .items(["Copy Link", "Email"])
                    .enabled(false),
            )
            .child(
                native_split_button("new", "New Document")
                    .symbol("plus")
                    .items(["New Folder", "New Window"]),
            )
    }
}

impl Render for Components {
    fn render(&mut self, _: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let theme = pelage::Theme::global(cx).clone();
        let body = if self.empty {
            div().size_full().child(
                native_status_page("empty", "No Downloads")
                    .symbol("square.and.arrow.down")
                    .description("Files you download appear here")
                    .action("Browse Files")
                    .on_action(cx.listener(|this, _, _, cx| {
                        note("status Browse Files");
                        this.empty = false;
                        cx.notify();
                    })),
            )
        } else {
            div()
                .size_full()
                .flex()
                .flex_col()
                .gap(px(16.))
                .child(self.banners(cx))
                .child(caption("Split buttons").px(px(16.)))
                .child(self.split_buttons(cx))
                .child(
                    div()
                        .flex_1()
                        .flex()
                        .gap(px(16.))
                        .px(px(16.))
                        .pb(px(16.))
                        .child(
                            div().flex_1().child(
                                native_status_page("search", "No Results Found")
                                    .symbol("magnifyingglass")
                                    .description("Try a different search")
                                    .compact(true),
                            ),
                        )
                        .child(div().flex_1().flex().flex_col().gap(px(8.)).child(
                            native_button("toggle", "Toggle Offline").on_click(cx.listener(
                                |this, _, _, cx| {
                                    this.offline = !this.offline;
                                    note(format_args!("offline {}", this.offline));
                                    cx.notify();
                                },
                            )),
                        )),
                )
        };
        native_root(
            div()
                .size_full()
                .bg(tokens::window_background())
                .font_family(theme.font_family.clone())
                .text_size(theme.font_size)
                .text_color(system_color(SystemColor::Label))
                .child(body),
        )
        .title(SharedString::from("Components"))
    }
}

fn main() {
    gpui_platform::application().run(launch);
}

pelage::android_main!(launch);

fn launch(cx: &mut App) {
    tokens::init(cx);
    let empty = std::env::var("NG_COMPONENTS_EMPTY").is_ok_and(|value| value == "1");
    let width = std::env::var("NG_COMPONENTS_WIDTH")
        .ok()
        .and_then(|value| value.parse::<f32>().ok())
        .filter(|width| (320. ..=2000.).contains(width))
        .unwrap_or(900.);
    let bounds = Bounds::centered(None, size(px(width), px(720.)), cx);
    let options = WindowOptions {
        window_bounds: Some(WindowBounds::Windowed(bounds)),
        ..window_options()
    };
    cx.open_window(options, move |window, cx| {
        window.set_window_title("Components");
        cx.new(|_| Components {
            offline: true,
            empty,
            format: 0,
        })
    })
    .ok();
    if let Some(seconds) = std::env::var("NG_QUIT_AFTER")
        .ok()
        .and_then(|value| value.parse::<f64>().ok())
        .filter(|seconds| seconds.is_finite() && *seconds >= 0.)
    {
        cx.spawn(async move |cx| {
            cx.background_executor()
                .timer(Duration::from_secs_f64(seconds.min(86_400.)))
                .await;
            cx.update(|cx| cx.quit());
        })
        .detach();
    }
}
