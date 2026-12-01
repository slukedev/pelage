//! `NG_SMOKE_PAGE=form`: a settings page built from the shared form builders, under a large top
//! app bar that collapses as the list scrolls. On Android it is Settings' grouped list.

use gpui::{
    App, AppContext, Context, IntoElement, ParentElement, Render, SharedString, Styled, Window,
    WindowOptions, div,
};
use native_gpui::core::sidebar::SidebarMetrics;
use native_gpui::tokens::{SystemColor, system_color};
use native_gpui::{
    form_button_row, form_row, form_section, native_form, native_root, native_switch,
};

use super::steps;

const THEMES: [&str; 3] = ["System default", "Light", "Dark"];

struct Settings {
    wifi: bool,
    bluetooth: bool,
    adaptive: bool,
    reduce_motion: bool,
    theme: usize,
    name: SharedString,
    password: SharedString,
}

impl Render for Settings {
    fn render(&mut self, _: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let metrics = cx
            .try_global::<SidebarMetrics>()
            .cloned()
            .unwrap_or_default();
        let network = form_section()
            .title("Network")
            .row(
                form_row("wifi", "Wi-Fi")
                    .subtitle(if self.wifi {
                        "Connected to Home"
                    } else {
                        "Off"
                    })
                    .switch(
                        self.wifi,
                        cx.listener(|this, on: &bool, _, cx| {
                            this.wifi = *on;
                            log::info!("smoke: form Wi-Fi is {}", if *on { "on" } else { "off" });
                            cx.notify();
                        }),
                    ),
            )
            .row(form_row("bluetooth", "Bluetooth").switch(
                self.bluetooth,
                cx.listener(|this, on: &bool, _, cx| {
                    this.bluetooth = *on;
                    cx.notify();
                }),
            ))
            .row(
                form_row("hotspot", "Hotspot and tethering")
                    .subtitle("Off")
                    .on_activate(|_, _, _| log::info!("smoke: form opened hotspot")),
            )
            .description("Wi-Fi stays on in airplane mode when you turn it on there.");
        let display = form_section()
            .title("Display")
            .row(form_row("theme", "Theme").popup(
                THEMES,
                self.theme,
                cx.listener(|this, index: &usize, _, cx| {
                    this.theme = *index;
                    log::info!("smoke: form theme is {}", THEMES[*index]);
                    cx.notify();
                }),
            ))
            .row(
                form_row("adaptive", "Adaptive brightness")
                    .subtitle("Adjusts to your surroundings")
                    .control(native_switch("adaptive-switch", self.adaptive).on_change(
                        cx.listener(|this, on: &bool, _, cx| {
                            this.adaptive = *on;
                            cx.notify();
                        }),
                    )),
            )
            .row(form_row("advanced", "Advanced").expander(
                vec![
                    form_row("reduce-motion", "Remove animations").switch(
                        self.reduce_motion,
                        cx.listener(|this, on: &bool, _, cx| {
                            this.reduce_motion = *on;
                            cx.notify();
                        }),
                    ),
                    form_row("font", "Font size").subtitle("Default"),
                ],
                false,
            ));
        let account = form_section()
            .title("Account")
            .row(form_row("name", "Device name").entry(
                self.name.clone(),
                cx.listener(|this, text: &String, _, cx| {
                    this.name = text.clone().into();
                    cx.notify();
                }),
            ))
            .row(form_row("password", "Backup password").secure_entry(
                self.password.clone(),
                cx.listener(|this, text: &String, _, cx| {
                    this.password = text.clone().into();
                    cx.notify();
                }),
            ))
            .row(
                form_button_row("sign-out", "Sign out", |_, _, _| {
                    log::info!("smoke: form sign out")
                })
                .destructive(),
            );
        let about = form_section().title("About").rows(
            [
                ("model", "Model", "Pixel 7"),
                ("android", "Android version", "16"),
                ("security", "Security update", "December 1, 2026"),
                ("build", "Build number", "BP3A.251205.001"),
                ("storage", "Storage", "38 GB used of 128 GB"),
            ]
            .map(|(id, title, value)| form_row(id, title).subtitle(value)),
        );
        native_root(
            div()
                .size_full()
                .bg(system_color(SystemColor::ControlBackground))
                .pt(metrics.top)
                .flex()
                .flex_col()
                .child(
                    native_form("settings")
                        .section(network)
                        .section(display)
                        .section(account)
                        .section(about),
                ),
        )
        .title("Settings")
    }
}

pub fn open(cx: &mut App) {
    steps::text(1, "Wi-Fi", "smoke: form Wi-Fi is off");
    steps::text(2, "Theme", "-");
    steps::text(3, "Dark", "smoke: form theme is Dark");
    cx.open_window(WindowOptions::default(), |_, cx| {
        cx.new(|cx| {
            cx.observe_global::<SidebarMetrics>(|_, cx| cx.notify())
                .detach();
            Settings {
                wifi: true,
                bluetooth: false,
                adaptive: true,
                reduce_motion: false,
                theme: 0,
                name: "My Pixel".into(),
                password: "correct horse".into(),
            }
        })
    })
    .expect("open the form page");
    cx.activate(true);
}
