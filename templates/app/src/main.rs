//! A new Pelage app: one window of native controls, named by NativeApp.toml. The same code
//! runs on macOS, Windows, Linux, iPhone and Android.
//!
//! `cargo run` opens it on the desktop. For a phone, a package, and the patterns that keep an
//! app fast (work off the UI thread, debounced saves), see docs/getting-started.md in Pelage.

use gpui::{
    App, Bounds, Context, Render, ScrollHandle, Window, WindowBounds, WindowOptions, div,
    prelude::*, px, size,
};
use pelage::sidebar::SidebarMetrics;
use pelage::system;
use pelage::{
    Toast, form_button_row, form_row, form_section, install_menus, native_form, native_root,
    native_scroll, show_toast, tokens, window_options,
};

struct Hello {
    name: String,
    scroll: ScrollHandle,
}

impl Hello {
    fn greet(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let name = self.name.trim();
        if !name.is_empty() {
            show_toast(Toast::new(format!("Hello, {name}")), window, cx);
        }
    }
}

impl Render for Hello {
    fn render(&mut self, _: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        // Where content starts: below a phone's bars and beside a sidebar.
        let inset = cx
            .try_global::<SidebarMetrics>()
            .copied()
            .unwrap_or_default();
        let form = native_form("hello").section(
            form_section()
                .row(form_row("name", "Name").entry(
                    self.name.clone(),
                    cx.listener(|this, text: &String, _, cx| {
                        this.name = text.clone();
                        cx.notify();
                    }),
                ))
                .row(
                    form_button_row(
                        "greet",
                        "Say Hello",
                        cx.listener(|this, _: &(), window, cx| this.greet(window, cx)),
                    )
                    .enabled(!self.name.trim().is_empty()),
                ),
        );
        native_root(
            div()
                .size_full()
                .pl(inset.left)
                .pt(inset.top)
                .pr(inset.right)
                .pb(inset.bottom)
                .child(native_scroll("page", &self.scroll).child(form)),
        )
        .title(system::app_info().name)
    }
}

fn launch(cx: &mut App) {
    // First: the id names the app's folders, its secure store and its notifications.
    if let Err(error) = system::configure(pelage::app_info!()) {
        log::warn!("configure: {error}");
    }
    tokens::init(cx);
    install_menus(cx);

    let info = system::app_info();
    let options = WindowOptions {
        window_bounds: Some(WindowBounds::Windowed(Bounds::centered(
            None,
            size(px(640.), px(480.)),
            cx,
        ))),
        app_id: Some(info.id.clone()),
        ..window_options()
    };
    let opened = cx.open_window(options, |window, cx| {
        window.set_window_title(&info.name);
        cx.new(|cx| {
            cx.observe_global::<SidebarMetrics>(|_, cx| cx.notify())
                .detach();
            Hello {
                name: String::new(),
                scroll: ScrollHandle::new(),
            }
        })
    });
    if opened.is_err() {
        log::error!("the window did not open");
        cx.quit();
        return;
    }
    cx.activate(true);
}

// Android starts the app from its activity; elsewhere this expands to nothing.
pelage::android_main!(launch);

fn main() {
    gpui_platform::application().run(launch);
}
