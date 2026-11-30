//! Pure GPUI on gpui_ios: a 200-row list that highlights on touch-down, a text field, safe-area
//! padding and automatic dark mode. Build with `scripts/ios/bundle.sh ios_smoke`.
//!
//! `IOS_SMOKE_SCRIPT=1` (set through `SIMCTL_CHILD_IOS_SMOKE_SCRIPT=1` with simctl) replays a
//! scroll, a tap and some typing through GPUI's own input dispatch in debug builds, so the
//! simulator can be exercised without a person.

use gpui::{
    App, Bounds, ClickEvent, Context, ElementInputHandler, Entity, EntityInputHandler, FocusHandle,
    Focusable, Hsla, KeyBinding, Pixels, PlatformInput, Point, ShapedLine, SharedString, TextRun,
    TouchDragEvent, TouchEvent, TouchId, TouchPhase, UTF16Selection, UniformListScrollHandle,
    Window, WindowAppearance, WindowOptions, actions, canvas, div, fill, point, prelude::*, px,
    rgb, size, uniform_list,
};
use std::ops::Range;

actions!(ios_smoke, [Backspace, Done]);

const ROWS: usize = 200;
const ROW_HEIGHT: f32 = 52.;

struct Palette {
    background: Hsla,
    card: Hsla,
    pressed: Hsla,
    separator: Hsla,
    label: Hsla,
    secondary: Hsla,
    tint: Hsla,
}

impl Palette {
    fn new(appearance: WindowAppearance) -> Self {
        let dark = matches!(
            appearance,
            WindowAppearance::Dark | WindowAppearance::VibrantDark
        );
        let color = |light: u32, dark_value: u32| -> Hsla {
            rgb(if dark { dark_value } else { light }).into()
        };
        Self {
            background: color(0xf2f2f7, 0x000000),
            card: color(0xffffff, 0x1c1c1e),
            pressed: color(0xd1d1d6, 0x3a3a3c),
            separator: color(0xc6c6c8, 0x38383a),
            label: color(0x000000, 0xffffff),
            secondary: color(0x8a8a8e, 0x8d8d93),
            tint: color(0x007aff, 0x0a84ff),
        }
    }
}

struct Field {
    focus: FocusHandle,
    text: String,
    selection: Range<usize>,
    marked: Option<Range<usize>>,
    line: Option<ShapedLine>,
    bounds: Option<Bounds<Pixels>>,
}

impl Field {
    fn new(cx: &mut Context<Self>) -> Self {
        Self {
            focus: cx.focus_handle(),
            text: String::new(),
            selection: 0..0,
            marked: None,
            line: None,
            bounds: None,
        }
    }

    fn offset_to_utf16(&self, offset: usize) -> usize {
        self.text[..offset.min(self.text.len())]
            .encode_utf16()
            .count()
    }

    fn offset_from_utf16(&self, offset: usize) -> usize {
        let mut units = 0;
        for (index, ch) in self.text.char_indices() {
            if units >= offset {
                return index;
            }
            units += ch.len_utf16();
        }
        self.text.len()
    }

    fn range_from_utf16(&self, range: &Range<usize>) -> Range<usize> {
        self.offset_from_utf16(range.start)..self.offset_from_utf16(range.end)
    }

    fn range_to_utf16(&self, range: &Range<usize>) -> Range<usize> {
        self.offset_to_utf16(range.start)..self.offset_to_utf16(range.end)
    }

    fn backspace(&mut self, _: &Backspace, window: &mut Window, cx: &mut Context<Self>) {
        if self.selection.is_empty() {
            let end = self.selection.start;
            let start = self.text[..end]
                .char_indices()
                .next_back()
                .map_or(0, |(index, _)| index);
            self.selection = start..end;
        }
        self.replace_text_in_range(None, "", window, cx);
    }

    fn done(&mut self, _: &Done, window: &mut Window, cx: &mut Context<Self>) {
        window.blur(cx);
        cx.notify();
    }
}

impl Focusable for Field {
    fn focus_handle(&self, _: &App) -> FocusHandle {
        self.focus.clone()
    }
}

impl EntityInputHandler for Field {
    fn text_for_range(
        &mut self,
        range: Range<usize>,
        actual: &mut Option<Range<usize>>,
        _: &mut Window,
        _: &mut Context<Self>,
    ) -> Option<String> {
        let range = self.range_from_utf16(&range);
        actual.replace(self.range_to_utf16(&range));
        Some(self.text[range].to_string())
    }

    fn selected_text_range(
        &mut self,
        _: bool,
        _: &mut Window,
        _: &mut Context<Self>,
    ) -> Option<UTF16Selection> {
        Some(UTF16Selection {
            range: self.range_to_utf16(&self.selection),
            reversed: false,
        })
    }

    fn marked_text_range(&self, _: &mut Window, _: &mut Context<Self>) -> Option<Range<usize>> {
        self.marked.as_ref().map(|range| self.range_to_utf16(range))
    }

    fn unmark_text(&mut self, _: &mut Window, _: &mut Context<Self>) {
        self.marked = None;
    }

    fn replace_text_in_range(
        &mut self,
        range: Option<Range<usize>>,
        text: &str,
        _: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let range = range
            .map(|range| self.range_from_utf16(&range))
            .or(self.marked.clone())
            .unwrap_or(self.selection.clone());
        self.text.replace_range(range.clone(), text);
        let caret = range.start + text.len();
        self.selection = caret..caret;
        self.marked = None;
        cx.notify();
    }

    fn replace_and_mark_text_in_range(
        &mut self,
        range: Option<Range<usize>>,
        text: &str,
        selected: Option<Range<usize>>,
        _: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let range = range
            .map(|range| self.range_from_utf16(&range))
            .or(self.marked.clone())
            .unwrap_or(self.selection.clone());
        self.text.replace_range(range.clone(), text);
        self.marked = (!text.is_empty()).then(|| range.start..range.start + text.len());
        let caret = range.start + text.len();
        self.selection = match selected {
            Some(selected) => {
                let start = range.start + self.text[range.start..].len().min(selected.start);
                let end = range.start + self.text[range.start..].len().min(selected.end);
                start..end
            }
            None => caret..caret,
        };
        cx.notify();
    }

    fn bounds_for_range(
        &mut self,
        range: Range<usize>,
        bounds: Bounds<Pixels>,
        _: &mut Window,
        _: &mut Context<Self>,
    ) -> Option<Bounds<Pixels>> {
        let line = self.line.as_ref()?;
        let range = self.range_from_utf16(&range);
        Some(Bounds::from_corners(
            point(bounds.left() + line.x_for_index(range.start), bounds.top()),
            point(bounds.left() + line.x_for_index(range.end), bounds.bottom()),
        ))
    }

    fn character_index_for_point(
        &mut self,
        at: Point<Pixels>,
        _: &mut Window,
        _: &mut Context<Self>,
    ) -> Option<usize> {
        let bounds = self.bounds?;
        let line = self.line.as_ref()?;
        let index = line.closest_index_for_x(at.x - bounds.left());
        Some(self.offset_to_utf16(index))
    }

    fn text_length_utf16(&mut self, _: &mut Window, _: &mut Context<Self>) -> Option<usize> {
        Some(self.text.encode_utf16().count())
    }
}

impl Render for Field {
    fn render(&mut self, window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let palette = Palette::new(window.appearance());
        let focused = self.focus.is_focused(window);
        let entity = cx.entity();
        let empty = self.text.is_empty();
        let text: SharedString = if empty {
            "Search".into()
        } else {
            self.text.clone().into()
        };
        let color = if empty {
            palette.secondary
        } else {
            palette.label
        };
        let caret = self.selection.end;
        let tint = palette.tint;
        div()
            .id("field")
            .key_context("Field")
            .track_focus(&self.focus)
            .on_action(cx.listener(Self::backspace))
            .on_action(cx.listener(Self::done))
            .on_click(cx.listener(|this, _: &ClickEvent, window, cx| {
                window.focus(&this.focus, cx);
                window.request_virtual_keyboard();
            }))
            .mx(px(16.))
            .h(px(40.))
            .px(px(12.))
            .rounded(px(10.))
            .bg(palette.card)
            .flex()
            .items_center()
            .child(
                canvas(
                    move |bounds, window, _| {
                        let style = window.text_style();
                        let run = TextRun {
                            len: text.len(),
                            font: style.font(),
                            color,
                            background_color: None,
                            underline: None,
                            strikethrough: None,
                        };
                        let line =
                            window
                                .text_system()
                                .shape_line(text.clone(), px(17.), &[run], None);
                        (bounds, line)
                    },
                    move |_, (bounds, line), window, cx| {
                        window.handle_input(
                            &entity.read(cx).focus.clone(),
                            ElementInputHandler::new(bounds, entity.clone()),
                            cx,
                        );
                        let line_height = px(22.);
                        let origin = point(bounds.left(), bounds.center().y - line_height / 2.);
                        line.paint(origin, line_height, gpui::TextAlign::Left, None, window, cx)
                            .ok();
                        if focused {
                            let x = if empty {
                                px(0.)
                            } else {
                                line.x_for_index(caret)
                            };
                            window.paint_quad(fill(
                                Bounds::new(
                                    point(origin.x + x, origin.y),
                                    size(px(2.), line_height),
                                ),
                                tint,
                            ));
                        }
                        entity.update(cx, |field, _| {
                            field.line = Some(line);
                            field.bounds = Some(bounds);
                        });
                    },
                )
                .size_full(),
            )
    }
}

struct Smoke {
    field: Entity<Field>,
    pressed: Option<usize>,
    selected: Option<usize>,
    scroll: UniformListScrollHandle,
}

impl Smoke {
    fn row(&self, index: usize, palette: &Palette, cx: &mut Context<Self>) -> impl IntoElement {
        let background = if self.pressed == Some(index) {
            palette.pressed
        } else {
            palette.card
        };
        let selected = self.selected == Some(index);
        let this = cx.entity().downgrade();
        div()
            .id(index)
            .w_full()
            .h(px(ROW_HEIGHT))
            .px(px(16.))
            .bg(background)
            .relative()
            .flex()
            .items_center()
            .justify_between()
            .child(
                div()
                    .text_size(px(17.))
                    .text_color(palette.label)
                    .child(format!("Row {}", index + 1)),
            )
            .child(
                div()
                    .text_size(px(17.))
                    .text_color(if selected {
                        palette.tint
                    } else {
                        palette.secondary
                    })
                    .child(if selected { "Selected" } else { "" }),
            )
            .child(
                div()
                    .absolute()
                    .bottom_0()
                    .left(px(16.))
                    .right_0()
                    .h(px(0.5))
                    .bg(palette.separator),
            )
            .child(
                canvas(
                    |_, _, _| {},
                    move |bounds, _, window, _| {
                        let this = this.clone();
                        window.on_mouse_event(move |event: &TouchDragEvent, phase, _, cx| {
                            if phase.bubble()
                                && event.phase == TouchPhase::Started
                                && bounds.contains(&event.start_position)
                            {
                                this.update(cx, |smoke, cx| {
                                    smoke.pressed = Some(index);
                                    cx.notify();
                                })
                                .ok();
                            }
                        });
                    },
                )
                .absolute()
                .size_full(),
            )
            .on_click(cx.listener(move |this, _: &ClickEvent, _, cx| {
                this.selected = Some(index);
                this.pressed = None;
                cx.notify();
            }))
    }
}

impl Render for Smoke {
    fn render(&mut self, window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let palette = Palette::new(window.appearance());
        let viewport = window.viewport_size();
        let visible = window.fully_visible_bounds();
        let top = visible.top();
        let bottom = viewport.height - visible.bottom();
        let entity = cx.entity();
        div()
            .size_full()
            .bg(palette.background)
            .text_color(palette.label)
            .pt(top)
            .flex()
            .flex_col()
            .on_scroll_wheel(cx.listener(|this, _, _, cx| {
                if this.pressed.take().is_some() {
                    cx.notify();
                }
            }))
            .child(
                div()
                    .px(px(16.))
                    .pt(px(8.))
                    .pb(px(8.))
                    .text_size(px(34.))
                    .font_weight(gpui::FontWeight::BOLD)
                    .child("Smoke"),
            )
            .child(self.field.clone())
            .child(
                uniform_list("rows", ROWS, move |range, window, cx| {
                    let palette = Palette::new(window.appearance());
                    entity.update(cx, |this, cx| {
                        range.map(|index| this.row(index, &palette, cx)).collect()
                    })
                })
                .track_scroll(&self.scroll)
                .mt(px(16.))
                .flex_1()
                .pb(bottom),
            )
    }
}

#[cfg(debug_assertions)]
fn replay(window: &mut Window, cx: &mut App, field: Entity<Field>) {
    let handle = window.window_handle();
    let executor = cx.background_executor().clone();
    cx.spawn(async move |cx| {
        let pause = |ms| executor.timer(std::time::Duration::from_millis(ms));
        let mut touch = |id: u64, phase, y: f32| {
            let event = PlatformInput::Touch(TouchEvent {
                id: TouchId(id),
                phase,
                position: point(px(200.), px(y)),
                predicted_position: None,
                force: None,
            });
            handle
                .update(cx, |_, window, cx| window.dispatch_event(event, cx))
                .ok();
        };
        pause(1500).await;
        let mut y = 700.;
        touch(1, TouchPhase::Started, y);
        for _ in 0..20 {
            pause(16).await;
            y -= 25.;
            touch(1, TouchPhase::Moved, y);
        }
        touch(1, TouchPhase::Ended, y);
        pause(3000).await;
        touch(2, TouchPhase::Started, 400.);
        pause(1200).await;
        touch(2, TouchPhase::Ended, 400.);
        pause(500).await;
        handle
            .update(cx, |_, window, cx| {
                let focus = field.read(cx).focus.clone();
                window.focus(&focus, cx);
                field.update(cx, |field, cx| {
                    field.replace_text_in_range(None, "Hello", window, cx);
                });
            })
            .ok();
        log::info!("ios_smoke: replay finished");
    })
    .detach();
}

fn main() {
    gpui_platform::application().run(|cx: &mut App| {
        cx.bind_keys([
            KeyBinding::new("backspace", Backspace, Some("Field")),
            KeyBinding::new("enter", Done, Some("Field")),
        ]);
        #[cfg_attr(not(debug_assertions), expect(unused_variables))]
        let window = cx
            .open_window(WindowOptions::default(), |window, cx| {
                cx.new(|cx| {
                    cx.observe_window_appearance(window, |_, _, cx| cx.notify())
                        .detach();
                    Smoke {
                        field: cx.new(Field::new),
                        pressed: None,
                        selected: None,
                        scroll: UniformListScrollHandle::new(),
                    }
                })
            })
            .expect("open the smoke window");
        #[cfg(debug_assertions)]
        if std::env::var_os("IOS_SMOKE_SCRIPT").is_some() {
            window
                .update(cx, |smoke, window, cx| {
                    replay(window, cx, smoke.field.clone());
                })
                .ok();
        }
    });
}
