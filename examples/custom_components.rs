//! Three components an app builds itself with `pelage::kit`: a star rating, a tag input
//! and a selectable stat card. No `cfg`: each one takes its spacing, radii, type, colours, state
//! layers, focus ring and motion from the platform it runs on.
//!
//! `NG_EDITING=0` starts with editing off, to see the disabled states. `NG_QUIT_AFTER=<seconds>`
//! quits on its own.

use std::rc::Rc;
use std::time::Duration;

use gpui::{
    App, Bounds, Context, KeyDownEvent, Render, Role, SharedString, Toggled, Window, WindowBounds,
    WindowOptions, div, prelude::*, px, size,
};
use pelage::kit::{
    Animated, Control, ControlSize, Design, DesignStyled, SystemColor, TextRole, accessible_name,
};
use pelage::{
    native_button, native_root, native_switch, native_text_field, tokens, window_options,
};

// The app.

struct Stat {
    title: &'static str,
    value: f32,
    change: f32,
}

struct Demo {
    stats: [Stat; 3],
    selected: usize,
    rating: u8,
    tags: Vec<SharedString>,
    draft: String,
    editing: bool,
}

impl Demo {
    fn refresh(&mut self, cx: &mut Context<Self>) {
        for (at, stat) in self.stats.iter_mut().enumerate() {
            let step = [37., 118., -1.][at];
            stat.change = step;
            stat.value = (stat.value + step).max(0.);
        }
        cx.notify();
    }

    fn add_tag(&mut self, text: &str, cx: &mut Context<Self>) {
        let tag = text.trim();
        if !tag.is_empty() && !self.tags.iter().any(|t| t.eq_ignore_ascii_case(tag)) {
            self.tags.push(SharedString::from(tag.to_owned()));
        }
        self.draft.clear();
        cx.notify();
    }
}

impl Render for Demo {
    fn render(&mut self, window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let design = Design::current(cx);
        let this = cx.entity().downgrade();
        let enabled = self.editing;

        let cards = self.stats.iter().enumerate().map(|(at, stat)| {
            let this = this.clone();
            StatCard {
                id: SharedString::from(format!("stat-{at}")),
                title: stat.title.into(),
                value: stat.value,
                change: stat.change,
                selected: self.selected == at,
                position: (at, self.stats.len()),
                enabled,
                on_select: Rc::new(move |_, cx| {
                    this.update(cx, |demo, cx| {
                        demo.selected = at;
                        cx.notify();
                    })
                    .ok();
                }),
            }
        });

        let rating = {
            let this = this.clone();
            Rating {
                id: "rating".into(),
                label: Some("Rating".into()),
                value: self.rating,
                enabled,
                on_change: Rc::new(move |value, _, cx| {
                    this.update(cx, |demo, cx| {
                        demo.rating = value;
                        cx.notify();
                    })
                    .ok();
                }),
            }
        };

        let tags = TagInput {
            id: "tags".into(),
            tags: self.tags.clone(),
            draft: self.draft.clone(),
            enabled,
            on_remove: {
                let this = this.clone();
                Rc::new(move |at, _, cx| {
                    this.update(cx, |demo, cx| {
                        if at < demo.tags.len() {
                            demo.tags.remove(at);
                            cx.notify();
                        }
                    })
                    .ok();
                })
            },
            on_draft: {
                let this = this.clone();
                Rc::new(move |text, _, cx| {
                    this.update(cx, |demo, _| demo.draft = text.clone()).ok();
                })
            },
            on_add: {
                let this = this.clone();
                Rc::new(move |text, _, cx| {
                    this.update(cx, |demo, cx| demo.add_tag(text, cx)).ok();
                })
            },
        };

        let editing = native_switch("editing", self.editing).on_change({
            let this = this.clone();
            move |on, _, cx| {
                this.update(cx, |demo, cx| {
                    demo.editing = *on;
                    cx.notify();
                })
                .ok();
            }
        });

        let refresh = native_button("refresh", "Refresh")
            .enabled(enabled)
            .on_click({
                let this = this.clone();
                move |_, _, cx| {
                    this.update(cx, |demo, cx| demo.refresh(cx)).ok();
                }
            });

        let heading = |title: &'static str| {
            div()
                .text_role(&design, TextRole::Headline)
                .text_color(design.color(SystemColor::Label))
                .child(title)
        };
        let separator = || {
            div()
                .mx(design.spacing.content)
                .h(design.hairline(window))
                .bg(design.color(SystemColor::Separator))
        };

        native_root(
            div()
                .id("page")
                .size_full()
                .overflow_y_scroll()
                .p(design.spacing.margin)
                .flex()
                .flex_col()
                .gap(design.spacing.related)
                .text_role(&design, TextRole::Body)
                .text_color(design.color(SystemColor::Label))
                .child(
                    div()
                        .flex()
                        .items_center()
                        .justify_between()
                        .child(heading("Overview"))
                        .child(refresh),
                )
                .child(
                    div()
                        .flex()
                        .flex_wrap()
                        .gap(design.spacing.content)
                        .children(cards.collect::<Vec<_>>()),
                )
                .child(div().h(design.spacing.section - design.spacing.related))
                .child(heading("Details"))
                .child(
                    div()
                        .container(&design)
                        .flex()
                        .flex_col()
                        .child(row(&design, "Rating", rating))
                        .child(separator())
                        .child(row(&design, "Tags", tags))
                        .child(separator())
                        .child(row(&design, "Editing", editing)),
                ),
        )
        .title("Custom Components")
    }
}

/// A list row: its title at the leading edge, `control` at the trailing one.
fn row(design: &Design, title: &'static str, control: impl IntoElement) -> impl IntoElement {
    div()
        .flex()
        .items_center()
        .justify_between()
        .gap(design.spacing.content)
        .min_h(design.min_target + design.spacing.related * 2.)
        .px(design.spacing.content)
        .py(design.spacing.related)
        .child(div().flex_none().child(title))
        .child(div().flex().flex_1().justify_end().child(control))
}

// The components.

type OnSelect = Rc<dyn Fn(&mut Window, &mut App)>;

/// A card that shows one figure and is selected by clicking it, or with Space or Enter.
#[derive(IntoElement)]
struct StatCard {
    id: SharedString,
    title: SharedString,
    value: f32,
    change: f32,
    selected: bool,
    position: (usize, usize),
    enabled: bool,
    on_select: OnSelect,
}

impl RenderOnce for StatCard {
    fn render(self, window: &mut Window, cx: &mut App) -> impl IntoElement {
        let design = Design::current(cx);
        let control = Control::new(self.id.clone(), self.enabled, window, cx);
        let state = control.interaction(window, cx);

        // A new figure counts up or down to itself; at once under Reduce Motion.
        let shown = window.use_keyed_state(
            SharedString::from(format!("{}-value", self.id)),
            cx,
            |_, _| Animated::new(self.value),
        );
        shown.update(cx, |shown, _| {
            shown.set(self.value, design.motion.standard, design.reduced_motion)
        });
        let figure = shown.read(cx).value(window).round();

        let radius = design.container.radius;
        let label = design.color(SystemColor::Label);
        let on_select = self.on_select.clone();
        let change = match self.change {
            0. => SharedString::from("No Change"),
            c if c > 0. => format!("+{}", grouped(c)).into(),
            c => format!("\u{2212}{}", grouped(-c)).into(),
        };

        control
            .attach(div().id(self.id.clone()), cx)
            .relative()
            .flex_1()
            .min_w(px(160.))
            .container(&design)
            .p(design.spacing.content)
            .flex()
            .flex_col()
            .gap(px(2.))
            .role(Role::RadioButton)
            .aria_label(self.title.clone())
            .aria_value(grouped(self.value))
            .aria_toggled(if self.selected {
                Toggled::True
            } else {
                Toggled::False
            })
            .aria_position_in_set(self.position.0 + 1)
            .aria_size_of_set(self.position.1)
            .when(!self.enabled, |card| card.opacity(design.disabled_opacity))
            .when(self.enabled, |card| {
                card.on_click(move |_, window, cx| on_select(window, cx))
            })
            .child(
                div()
                    .text_role(&design, TextRole::Subheadline)
                    .text_color(design.color(SystemColor::SecondaryLabel))
                    .child(self.title),
            )
            .child(
                div()
                    .text_role(&design, TextRole::Title)
                    .text_color(label)
                    .child(grouped(figure)),
            )
            .child(
                div()
                    .text_role(&design, TextRole::Caption)
                    .text_color(design.color(SystemColor::SecondaryLabel))
                    .child(change),
            )
            .child(
                div()
                    .absolute()
                    .top_0()
                    .left_0()
                    .size_full()
                    .rounded(radius)
                    .bg(design.state_fill(label, state)),
            )
            .when(self.selected, |card| {
                card.child(
                    div()
                        .absolute()
                        .top_0()
                        .left_0()
                        .size_full()
                        .rounded(radius)
                        .border_2()
                        .border_color(design.accent()),
                )
            })
            .children(control.focus_ring(&design, radius, window, cx))
    }
}

/// `1284` as `1,284`.
fn grouped(value: f32) -> String {
    let digits = (value.round().max(0.) as u64).to_string();
    let mut out = String::new();
    for (at, digit) in digits.chars().enumerate() {
        if at > 0 && (digits.len() - at).is_multiple_of(3) {
            out.push(',');
        }
        out.push(digit);
    }
    out
}

const STARS: u8 = 5;

type OnRate = Rc<dyn Fn(u8, &mut Window, &mut App)>;

/// Zero to five stars. Hovering previews a rating and clicking sets it; with focus, the arrow
/// keys step it and Home and End clear and fill it.
#[derive(IntoElement)]
struct Rating {
    id: SharedString,
    /// Inside a form row, `None` takes the row's title as the name assistive tech reads.
    label: Option<SharedString>,
    value: u8,
    enabled: bool,
    on_change: OnRate,
}

impl RenderOnce for Rating {
    fn render(self, window: &mut Window, cx: &mut App) -> impl IntoElement {
        let design = Design::current(cx);
        let control = Control::new(self.id.clone(), self.enabled, window, cx);
        let state = control.interaction(window, cx);
        let name = accessible_name(self.label.as_ref());

        let preview = window.use_keyed_state(
            SharedString::from(format!("{}-preview", self.id)),
            cx,
            |_, _| None::<u8>,
        );
        let previewed = (*preview.read(cx)).filter(|_| state.hovered);
        let fill = window.use_keyed_state(
            SharedString::from(format!("{}-fill", self.id)),
            cx,
            |_, _| Animated::new(f32::from(self.value)),
        );
        let target = f32::from(previewed.unwrap_or(self.value));
        fill.update(cx, |fill, _| {
            fill.set(target, design.motion.quick, design.reduced_motion)
        });
        let level = fill.read(cx).value(window);

        let cell = design
            .control_height(ControlSize::Regular)
            .max(design.min_target);
        let glyph = cell * 0.6;
        let track = design.color(SystemColor::TertiaryLabel);
        let accent = design.accent();
        let label = design.color(SystemColor::Label);
        let value = self.value;

        let star = |at: u8| {
            let lit = (level - f32::from(at)).clamp(0., 1.);
            let under = previewed == Some(at + 1);
            let alpha = match (under, state.pressed) {
                (true, true) => design.state.pressed,
                (true, false) => design.state.hover,
                _ => 0.,
            };
            let preview = preview.clone();
            let on_change = self.on_change.clone();
            div()
                .id(SharedString::from(format!("{}-star-{at}", self.id)))
                .size(cell)
                .flex()
                .items_center()
                .justify_center()
                .rounded_full()
                .bg(label.opacity(alpha))
                .child(
                    div()
                        .relative()
                        .text_size(glyph)
                        .line_height(glyph)
                        .child(div().text_color(track).child("\u{2605}"))
                        .child(
                            div()
                                .absolute()
                                .top_0()
                                .left_0()
                                .text_color(accent)
                                .opacity(lit)
                                .child("\u{2605}"),
                        ),
                )
                .when(self.enabled, |star| {
                    star.on_hover(move |hovered, window, cx| {
                        preview.update(cx, |preview, cx| {
                            if *hovered {
                                *preview = Some(at + 1);
                            } else if *preview == Some(at + 1) {
                                *preview = None;
                            }
                            cx.notify();
                        });
                        window.refresh();
                    })
                    .on_click(move |_, window, cx| on_change(at + 1, window, cx))
                })
        };

        let on_key = {
            let on_change = self.on_change.clone();
            let preview = preview.clone();
            move |event: &KeyDownEvent, window: &mut Window, cx: &mut App| {
                let next = match event.keystroke.key.as_str() {
                    "left" | "down" => value.saturating_sub(1),
                    "right" | "up" => (value + 1).min(STARS),
                    "home" => 0,
                    "end" => STARS,
                    key => match key.parse::<u8>() {
                        Ok(digit) if digit <= STARS => digit,
                        _ => return,
                    },
                };
                cx.stop_propagation();
                preview.update(cx, |preview, _| *preview = None);
                if next != value {
                    on_change(next, window, cx);
                }
            }
        };

        let radius = cell / 2.;
        control
            .attach(div().id(self.id.clone()), cx)
            .relative()
            .flex()
            // The stars line up with the row's other trailing content; their cells overhang.
            .mx(-(cell - glyph) / 2.)
            .rounded(radius)
            .role(Role::Slider)
            .when_some(name, |this, name| this.aria_label(name))
            .aria_numeric_value(f64::from(value))
            .aria_min_numeric_value(0.)
            .aria_max_numeric_value(f64::from(STARS))
            .aria_numeric_value_step(1.)
            .aria_value(format!("{value} of {STARS}"))
            .when(!self.enabled, |this| this.opacity(design.disabled_opacity))
            .when(self.enabled, |this| this.on_key_down(on_key))
            .children((0..STARS).map(star))
            .children(control.focus_ring(&design, radius, window, cx))
    }
}

type OnIndex = Rc<dyn Fn(usize, &mut Window, &mut App)>;
type OnText = Rc<dyn Fn(&String, &mut Window, &mut App)>;

/// Tags as chips beside a field that adds one on Return. Each chip's remove button is a Tab
/// stop that Space, Enter, Delete or Backspace activates.
#[derive(IntoElement)]
struct TagInput {
    id: SharedString,
    tags: Vec<SharedString>,
    draft: String,
    enabled: bool,
    on_remove: OnIndex,
    on_draft: OnText,
    on_add: OnText,
}

impl RenderOnce for TagInput {
    fn render(self, window: &mut Window, cx: &mut App) -> impl IntoElement {
        let design = Design::current(cx);
        let height = design.control_height(ControlSize::Small);
        let inset = px(3.);
        let button = height - inset * 2.;
        let label = design.color(SystemColor::Label);
        let fill = design.color(SystemColor::SecondarySystemFill);

        let chips = self.tags.iter().enumerate().map(|(at, tag)| {
            // Keyed by position, so removing a chip leaves focus on the one that takes its place.
            let control = Control::new(
                SharedString::from(format!("{}-remove-{at}", self.id)),
                self.enabled,
                window,
                cx,
            );
            let state = control.interaction(window, cx);
            let on_click = self.on_remove.clone();
            let on_key = self.on_remove.clone();
            div()
                .h(height)
                .pl(design.spacing.related)
                .pr(inset)
                .flex()
                .items_center()
                .gap(design.spacing.inline)
                .rounded(height / 2.)
                .bg(fill)
                .text_role(&design, TextRole::Subheadline)
                .child(tag.clone())
                .child(
                    control
                        .attach(
                            div().id(SharedString::from(format!("{}-chip-{at}", self.id))),
                            cx,
                        )
                        .relative()
                        .size(button)
                        .flex_none()
                        .flex()
                        .items_center()
                        .justify_center()
                        .rounded_full()
                        .bg(design.state_fill(label, state))
                        .text_color(design.color(SystemColor::SecondaryLabel))
                        .child("\u{00d7}")
                        .role(Role::Button)
                        .aria_label(format!("Remove {tag}"))
                        .when(self.enabled, |this| {
                            this.on_click(move |_, window, cx| on_click(at, window, cx))
                                .on_key_down(move |event: &KeyDownEvent, window, cx| {
                                    if matches!(
                                        event.keystroke.key.as_str(),
                                        "backspace" | "delete"
                                    ) {
                                        cx.stop_propagation();
                                        on_key(at, window, cx);
                                    }
                                })
                        })
                        .children(control.focus_ring(&design, button / 2., window, cx)),
                )
        });

        let on_draft = self.on_draft.clone();
        let on_add = self.on_add.clone();
        let field = native_text_field(
            SharedString::from(format!("{}-field", self.id)),
            &self.draft,
        )
        .placeholder("Add Tag")
        .accessible_label("Add Tag")
        .enabled(self.enabled)
        .on_change(move |text, window, cx| on_draft(text, window, cx))
        .on_submit(move |text, window, cx| on_add(text, window, cx));

        div()
            .flex()
            .flex_wrap()
            .items_center()
            .justify_end()
            .gap(design.spacing.inline)
            .when(!self.enabled, |this| this.opacity(design.disabled_opacity))
            .children(chips)
            .child(div().w(px(140.)).child(field.stretch()))
    }
}

// Launch.

fn main() {
    gpui_platform::application().run(launch);
}

pelage::android_main!(launch);

fn launch(cx: &mut App) {
    tokens::init(cx);
    let editing = std::env::var("NG_EDITING").map_or(true, |value| value != "0");
    let bounds = Bounds::centered(None, size(px(720.), px(560.)), cx);
    let options = WindowOptions {
        window_bounds: Some(WindowBounds::Windowed(bounds)),
        ..window_options()
    };
    let opened = cx.open_window(options, move |window, cx| {
        window.set_window_title("Custom Components");
        cx.new(|_| Demo {
            stats: [
                Stat {
                    title: "Downloads",
                    value: 12_480.,
                    change: 312.,
                },
                Stat {
                    title: "Reviews",
                    value: 1_284.,
                    change: 46.,
                },
                Stat {
                    title: "Open Issues",
                    value: 7.,
                    change: -2.,
                },
            ],
            selected: 0,
            rating: 4,
            tags: vec!["Design".into(), "Rust".into(), "Native".into()],
            draft: String::new(),
            editing,
        })
    });
    if opened.is_err() {
        cx.quit();
        return;
    }
    if let Some(seconds) = std::env::var("NG_QUIT_AFTER")
        .ok()
        .and_then(|value| value.trim().parse::<f64>().ok())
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
    cx.activate(true);
}
