//! A fixed layout for `probes/linux_click.sh`: each handler prints what it saw, one line each.
//! Button at (40, 40), switch at (40, 100), field at (40, 160), checkbox at (40, 220), slider
//! from (40, 280), stepper at (40, 340), all 34 px tall, in window coordinates without
//! decorations. File menu rows Open (Ctrl+O) and Save (Ctrl+S) are added after `install_menus`.

use gpui::{App, Bounds, Context, Render, Window, WindowBounds, div, point, prelude::*, px, size};
use native_gpui::{
    CheckState, MenuCommand, MenuSection, extend_menu, install_menus, native_button,
    native_checkbox, native_root, native_slider, native_stepper, native_switch, native_text_field,
    tokens,
};

gpui::actions!(probe, [Open, Save]);

struct Probe {
    on: bool,
    text: String,
    check: CheckState,
    value: f64,
    count: f64,
}

fn at(y: f32) -> gpui::Div {
    div().absolute().left(px(40.)).top(px(y))
}

impl Render for Probe {
    fn render(&mut self, _: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let page = div()
            .size_full()
            .bg(tokens::window_background())
            .child(
                at(40.).child(native_button("button", "Press").on_click(|_, _, _| {
                    println!("clicked");
                })),
            )
            .child(
                at(100.).child(native_switch("switch", self.on).on_change(cx.listener(
                    |this, on: &bool, _, cx| {
                        println!("switch {on}");
                        this.on = *on;
                        cx.notify();
                    },
                ))),
            )
            .child(
                at(160.).child(
                    native_text_field("field", &self.text)
                        .on_change(cx.listener(|this, text: &String, _, cx| {
                            this.text = text.clone();
                            cx.notify();
                        }))
                        .on_submit(|text, _, _| println!("submit {text}")),
                ),
            )
            .child(
                at(220.).child(
                    native_checkbox("check", false)
                        .state(self.check)
                        .title("Check")
                        .on_change(cx.listener(|this, state: &CheckState, _, cx| {
                            println!("check {state:?}");
                            this.check = *state;
                            cx.notify();
                        })),
                ),
            )
            .child(
                at(280.)
                    .w(px(200.))
                    .child(native_slider("slider", self.value).on_change(cx.listener(
                        |this, value: &f64, _, cx| {
                            if (value - this.value).abs() > 0.05 {
                                println!("slider {value:.2}");
                            }
                            this.value = *value;
                            cx.notify();
                        },
                    ))),
            )
            .child(
                at(340.).child(
                    native_stepper("stepper", self.count)
                        .range(0., 1000.)
                        .on_change(cx.listener(|this, value: &f64, _, cx| {
                            println!("stepper {value}");
                            this.count = *value;
                            cx.notify();
                        })),
                ),
            );
        native_root(page).header_bar(false)
    }
}

fn main() {
    gpui_platform::application().run(|cx: &mut App| {
        tokens::init(cx);
        install_menus(cx);
        extend_menu(
            MenuSection::File,
            [
                MenuCommand::new("Open…", Open).key("cmd-o"),
                MenuCommand::new("Save…", Save).key("cmd-s"),
            ],
        );
        cx.on_action(|_: &Open, _| println!("open"));
        cx.on_action(|_: &Save, _| println!("save"));
        let bounds = Bounds::new(point(px(0.), px(0.)), size(px(400.), px(420.)));
        cx.open_window(
            gpui::WindowOptions {
                window_bounds: Some(WindowBounds::Windowed(bounds)),
                ..Default::default()
            },
            |_, cx| {
                cx.new(|_| Probe {
                    on: false,
                    text: String::new(),
                    check: CheckState::Off,
                    value: 0.,
                    count: 3.,
                })
            },
        )
        .ok();
    });
}
