//! A settings form beside the toast, both shown at launch, to compare with System Settings and
//! the system HUD. `NG_TOAST=plain` drops the toast's action; `NG_QUIT_AFTER=<seconds>` quits.

use std::time::Duration;

use gpui::{
    App, Bounds, Context, Render, Window, WindowBounds, WindowOptions, div, prelude::*, px, size,
};
use native_gpui::tokens::{self, SystemColor, system_color, window_background};
use native_gpui::{
    Toast, form_button_row, form_row, form_section, native_form, native_root, show_toast,
    window_options,
};

struct Hud {
    on: bool,
}

impl Render for Hud {
    fn render(&mut self, _: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let account = form_section()
            .row(
                form_row("wifi", "Wi-Fi")
                    .icon("wifi")
                    .on_activate(|_, _, _| {}),
            )
            .row(
                form_row("bluetooth", "Bluetooth")
                    .icon("dot.radiowaves.left.and.right")
                    .on_activate(|_, _, _| {}),
            )
            .row(
                form_row("network", "Network")
                    .icon("network")
                    .on_activate(|_, _, _| {}),
            );
        let general = form_section()
            .title("General")
            .description("Applies to every window.")
            .row(form_row("sync", "Sync").switch(
                self.on,
                cx.listener(|this, on: &bool, _, cx| {
                    this.on = *on;
                    cx.notify();
                }),
            ))
            .row(
                form_row("delivery", "Delivery")
                    .subtitle("When notes arrive")
                    .popup(["Instantly", "Hourly"], 0, |_, _, _| {}),
            )
            .row(form_button_row("reset", "Reset…", |_, _, _| {}));
        native_root(
            div()
                .size_full()
                .pt(px(52.))
                .bg(window_background())
                .text_color(system_color(SystemColor::Label))
                .child(native_form("hud").section(account).section(general)),
        )
    }
}

fn main() {
    let plain = std::env::var("NG_TOAST").is_ok_and(|value| value == "plain");
    gpui_platform::application().run(move |cx: &mut App| {
        tokens::init(cx);
        let bounds = Bounds::centered(None, size(px(600.), px(520.)), cx);
        let options = WindowOptions {
            window_bounds: Some(WindowBounds::Windowed(bounds)),
            ..window_options()
        };
        let opened = cx.open_window(options, move |window, cx| {
            window.set_window_title("HUD");
            let toast = Toast::new("Draft deleted").timeout(None);
            let toast = if plain {
                toast
            } else {
                toast.action("Undo", |_, _| {})
            };
            show_toast(toast, window, cx);
            cx.new(|_| Hud { on: true })
        });
        if opened.is_err() {
            cx.quit();
            return;
        }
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
    });
}
