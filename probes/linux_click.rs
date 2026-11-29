//! A fixed layout for `probes/linux_click.sh`: each handler prints what it saw, one line each.
//! Button at (40, 40), switch at (40, 100), field at (40, 160), checkbox at (40, 220), slider
//! from (40, 280), all 34 px tall, in window coordinates without decorations.

use gpui::{App, Bounds, Context, Render, Window, WindowBounds, div, point, prelude::*, px, size};
use native_gpui::{
    CheckState, native_button, native_checkbox, native_slider, native_switch, native_text_field,
    tokens,
};

struct Probe {
    on: bool,
    text: String,
    check: CheckState,
    value: f64,
}

fn at(y: f32) -> gpui::Div {
    div().absolute().left(px(40.)).top(px(y))
}

impl Render for Probe {
    fn render(&mut self, _: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        div()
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
    }
}

fn main() {
    gpui_platform::application().run(|cx: &mut App| {
        tokens::init(cx);
        let bounds = Bounds::new(point(px(0.), px(0.)), size(px(400.), px(360.)));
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
                })
            },
        )
        .ok();
    });
}
