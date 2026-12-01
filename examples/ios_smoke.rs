//! Pure GPUI on gpui_ios: a 200-row list that highlights on touch-down, a text field, safe-area
//! padding and automatic dark mode. Build with `scripts/ios/bundle.sh ios_smoke`.
//!
//! `IOS_SMOKE_SCRIPT=1` (set through `SIMCTL_CHILD_IOS_SMOKE_SCRIPT=1` with simctl) replays a
//! scroll, a tap and some typing through GPUI's own input dispatch in debug builds, so the
//! simulator can be exercised without a person.
//!
//! Debug-build probes, each logged to stderr (`simctl launch --console-pty`):
//! - `IOS_SMOKE_AX=1` adds a hosted UISwitch beside the title and dumps the view's
//!   accessibility elements as VoiceOver sees them, before and after activating "Row 3";
//! - `IOS_SMOKE_KEYS=1` logs every key, held repeat and modifier change GPUI receives;
//! - `IOS_SMOKE_ROTATE=landscape|portrait` asks the scene for that orientation after launch;
//! - `IOS_SMOKE_BUSY=1` asks for a frame every 50 ms, also while the scene is in the background;
//! - `IOS_SMOKE_MEMORY=1` sends the app delegate a memory warning 5 s after launch;
//! - `IOS_SMOKE_DEBUG=1` adds gpui_ios's debug lines (the keyboard inset per frame).
//! - `IOS_SMOKE_FRAMES=1` logs the time between frames, for scroll pacing.
//!
//! Scroll variants: the list is a `native_scroll` (a real UIScrollView) unless
//! `IOS_SMOKE_PLAIN=1` makes it a plain GPUI `overflow_y_scroll` div; `IOS_SMOKE_NESTED=1` makes
//! the first row a sideways `native_scroll`, and `IOS_SMOKE_NESTED=plain` a plain GPUI one.

use gpui::{
    App, Bounds, ClickEvent, Context, ElementInputHandler, Entity, EntityInputHandler, FocusHandle,
    Focusable, Hsla, KeyBinding, Pixels, Point, ShapedLine, SharedString, TextRun, TouchDragEvent,
    TouchPhase, UTF16Selection, UniformListScrollHandle, Window, WindowAppearance, WindowOptions,
    accesskit::Role, actions, canvas, div, fill, point, prelude::*, px, rgb, size, uniform_list,
};
use native_gpui::native_scroll;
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
            .role(Role::SearchInput)
            .aria_label("Search")
            .aria_value(self.text.clone())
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
    chips: gpui::ScrollHandle,
}

impl Smoke {
    fn chips(&self, palette: &Palette) -> gpui::AnyElement {
        let strip = div()
            .flex_none()
            .h_full()
            .flex()
            .items_center()
            .gap(px(8.))
            .px(px(16.))
            .children((1..=16).map(|chip| {
                div()
                    .flex_none()
                    .px(px(14.))
                    .py(px(6.))
                    .rounded_full()
                    .bg(palette.background)
                    .text_size(px(15.))
                    .child(format!("Chip {chip}"))
            }));
        if std::env::var("IOS_SMOKE_NESTED").as_deref() == Ok("plain") {
            return div()
                .w_full()
                .h(px(ROW_HEIGHT))
                .bg(palette.card)
                .child(
                    div()
                        .id("chips")
                        .size_full()
                        .overflow_x_scroll()
                        .flex()
                        .child(strip),
                )
                .into_any_element();
        }
        native_scroll("chips", &self.chips)
            .horizontal()
            .w_full()
            .h(px(ROW_HEIGHT))
            .bg(palette.card)
            .child(strip)
            .into_any_element()
    }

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
            .role(Role::Button)
            .aria_label(format!("Row {}", index + 1))
            .aria_selected(selected)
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
        let root = div().id("smoke");
        #[cfg(debug_assertions)]
        let root = if std::env::var_os("IOS_SMOKE_KEYS").is_some() {
            root.on_key_down(|event, _, _| {
                log::info!(
                    "ios_smoke key down {:?} held={}",
                    event.keystroke,
                    event.is_held
                )
            })
            .on_key_up(|event, _, _| log::info!("ios_smoke key up {:?}", event.keystroke))
            .on_modifiers_changed(|event, _, _| {
                log::info!("ios_smoke modifiers {:?}", event.modifiers)
            })
        } else {
            root
        };
        root.size_full()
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
                    .id("title")
                    .role(Role::Heading)
                    .aria_label("Smoke")
                    .px(px(16.))
                    .pt(px(8.))
                    .pb(px(8.))
                    .text_size(px(34.))
                    .font_weight(gpui::FontWeight::BOLD)
                    .child("Smoke"),
            )
            .child(self.field.clone())
            .child(if std::env::var_os("IOS_SMOKE_PLAIN").is_some() {
                // A plain GPUI scroll container, outside any native scroll: GPUI's own touch path.
                div()
                    .id("plain")
                    .overflow_y_scroll()
                    .mt(px(16.))
                    .flex_1()
                    .pb(bottom)
                    .children((0..60).map(|index| match index {
                        0 if std::env::var_os("IOS_SMOKE_NESTED").is_some() => self.chips(&palette),
                        _ => self.row(index, &palette, cx).into_any_element(),
                    }))
                    .into_any_element()
            } else {
                native_scroll("rows-scroll", &self.scroll.0.borrow().base_handle)
                    .container(
                        uniform_list("rows", ROWS, move |range, window, cx| {
                            let palette = Palette::new(window.appearance());
                            let nested = std::env::var_os("IOS_SMOKE_NESTED").is_some();
                            entity.update(cx, |this, cx| {
                                range
                                    .map(|index| match index {
                                        0 if nested => this.chips(&palette),
                                        _ => this.row(index, &palette, cx).into_any_element(),
                                    })
                                    .collect::<Vec<_>>()
                            })
                        })
                        .track_scroll(&self.scroll)
                        .size_full()
                        .pb(bottom),
                    )
                    .mt(px(16.))
                    .flex_1()
                    .into_any_element()
            })
            .children(frame_log())
    }
}

/// `IOS_SMOKE_FRAMES=1`, debug builds: logs the time since the previous frame, for pacing.
fn frame_log() -> Option<impl IntoElement> {
    if !cfg!(debug_assertions) || std::env::var_os("IOS_SMOKE_FRAMES").is_none() {
        return None;
    }
    thread_local! {
        static LAST: std::cell::Cell<Option<std::time::Instant>> = const { std::cell::Cell::new(None) };
    }
    Some(canvas(
        |_, _, _| {},
        |_, _, _, _| {
            let now = std::time::Instant::now();
            if let Some(last) = LAST.replace(Some(now)) {
                log::info!(
                    "ios_smoke frame {:.2} ms",
                    (now - last).as_secs_f64() * 1000.
                );
            }
        },
    ))
}

#[cfg(debug_assertions)]
fn replay(window: &mut Window, cx: &mut App, field: Entity<Field>) {
    use gpui::{PlatformInput, TouchEvent, TouchId};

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

#[cfg(debug_assertions)]
mod probe {
    use objc2::{
        AnyThread, MainThreadMarker, MainThreadOnly, msg_send, rc::Retained, runtime::AnyObject,
    };
    use objc2_core_foundation::{CGPoint, CGRect, CGSize};
    use objc2_foundation::{NSArray, NSString};
    use objc2_ui_kit::{UIInterfaceOrientationMask, UISwitch, UIView, UIWindowScene};

    struct Stderr;

    impl log::Log for Stderr {
        fn enabled(&self, metadata: &log::Metadata) -> bool {
            metadata.level() <= log::Level::Info
                || (std::env::var_os("IOS_SMOKE_DEBUG").is_some()
                    && metadata.target().starts_with("gpui_ios"))
        }

        fn log(&self, record: &log::Record) {
            if self.enabled(record.metadata()) {
                eprintln!("{} {}: {}", record.level(), record.target(), record.args());
            }
        }

        fn flush(&self) {}
    }

    pub fn init_log() {
        if log::set_boxed_logger(Box::new(Stderr)).is_ok() {
            log::set_max_level(log::LevelFilter::Debug);
        }
    }

    pub fn host_switch(view: &UIView) {
        let mtm = MainThreadMarker::from(view);
        let width = view.bounds().size.width;
        let top = view.safeAreaInsets().top;
        let frame = CGRect::new(
            CGPoint::new(width - 16. - 51., top + 14.),
            CGSize::new(51., 31.),
        );
        let switch = UISwitch::initWithFrame(UISwitch::alloc(mtm), frame);
        // SAFETY: `setAccessibilityLabel:` takes an NSString.
        let _: () =
            unsafe { msg_send![&*switch, setAccessibilityLabel: &*NSString::from_str("Hosted")] };
        view.addSubview(&switch);
    }

    fn traits(bits: u64) -> String {
        // SAFETY: reading immutable UIKit constants.
        let names = unsafe {
            use objc2_ui_kit::*;
            [
                (UIAccessibilityTraitButton, "button"),
                (UIAccessibilityTraitHeader, "header"),
                (UIAccessibilityTraitStaticText, "staticText"),
                (UIAccessibilityTraitSelected, "selected"),
                (UIAccessibilityTraitNotEnabled, "notEnabled"),
                (UIAccessibilityTraitAdjustable, "adjustable"),
                (UIAccessibilityTraitSearchField, "searchField"),
                (UIAccessibilityTraitToggleButton, "toggle"),
                (UIAccessibilityTraitLink, "link"),
            ]
        };
        names
            .iter()
            .filter(|(bit, _)| bits & bit != 0)
            .map(|(_, name)| *name)
            .collect::<Vec<_>>()
            .join(",")
    }

    /// One line per element: class, element or container, label, value, traits, screen frame,
    /// and whether its `accessibilityContainer` is the object that listed it.
    pub fn dump(
        object: &AnyObject,
        parent: Option<&AnyObject>,
        depth: usize,
        lines: &mut Vec<String>,
    ) {
        // SAFETY: these are UIAccessibility getters every NSObject answers.
        let (element, label, value, bits, frame, container, children) = unsafe {
            let element: bool = msg_send![object, isAccessibilityElement];
            let label: Option<Retained<NSString>> = msg_send![object, accessibilityLabel];
            let value: Option<Retained<NSString>> = msg_send![object, accessibilityValue];
            let bits: u64 = msg_send![object, accessibilityTraits];
            let frame: CGRect = msg_send![object, accessibilityFrame];
            let container: Option<Retained<AnyObject>> = msg_send![object, accessibilityContainer];
            let children: Option<Retained<NSArray<AnyObject>>> =
                msg_send![object, accessibilityElements];
            (element, label, value, bits, frame, container, children)
        };
        let consistent = match (parent, &container) {
            (Some(parent), Some(container)) => std::ptr::eq(parent, &**container),
            (None, _) => true,
            _ => false,
        };
        lines.push(format!(
            "{}{} {} label={:?} value={:?} traits=[{}] frame=({:.0},{:.0},{:.0},{:.0}){}",
            "  ".repeat(depth),
            object.class().name().to_string_lossy(),
            if element { "element" } else { "container" },
            label.map(|l| l.to_string()),
            value.map(|v| v.to_string()),
            traits(bits),
            frame.origin.x,
            frame.origin.y,
            frame.size.width,
            frame.size.height,
            if consistent {
                ""
            } else {
                " CONTAINER-MISMATCH"
            },
        ));
        if element || depth > 6 {
            return;
        }
        for child in children.iter().flat_map(|children| children.to_vec()) {
            dump(&child, Some(object), depth + 1, lines);
        }
    }

    pub fn dump_view(view: &UIView, title: &str) {
        let mut lines = Vec::new();
        dump(view, None, 0, &mut lines);
        log::info!(
            "ios_smoke ax {title} ({} lines)\n{}",
            lines.len(),
            lines.join("\n")
        );
    }

    /// Double-taps the element labelled `label` the way VoiceOver does.
    pub fn activate(view: &UIView, label: &str) -> bool {
        // SAFETY: as in `dump`; `accessibilityActivate` takes no arguments.
        unsafe {
            let children: Option<Retained<NSArray<AnyObject>>> =
                msg_send![view, accessibilityElements];
            for child in children.iter().flat_map(|c| c.to_vec()) {
                let name: Option<Retained<NSString>> = msg_send![&*child, accessibilityLabel];
                if name.is_some_and(|name| name.to_string() == label) {
                    return msg_send![&*child, accessibilityActivate];
                }
            }
        }
        false
    }

    /// What the system does on memory pressure: the app delegate's memory warning.
    pub fn memory_warning() {
        let Some(mtm) = MainThreadMarker::new() else {
            return;
        };
        let application = objc2_ui_kit::UIApplication::sharedApplication(mtm);
        // SAFETY: `delegate` and `applicationDidReceiveMemoryWarning:` are public UIKit API; the
        // delegate is gpui_ios's, which implements the method.
        unsafe {
            let delegate: Option<Retained<AnyObject>> = msg_send![&*application, delegate];
            if let Some(delegate) = delegate {
                let _: () =
                    msg_send![&*delegate, applicationDidReceiveMemoryWarning: &*application];
                log::info!("ios_smoke memory warning sent");
            }
        }
    }

    pub fn rotate(view: &UIView, landscape: bool) {
        let Some(scene) = view.window().and_then(|window| window.windowScene()) else {
            return;
        };
        let mask = if landscape {
            UIInterfaceOrientationMask::LandscapeRight
        } else {
            UIInterfaceOrientationMask::Portrait
        };
        rotate_scene(&scene, mask);
    }

    fn rotate_scene(scene: &UIWindowScene, mask: UIInterfaceOrientationMask) {
        let preferences =
            objc2_ui_kit::UIWindowSceneGeometryPreferencesIOS::initWithInterfaceOrientations(
                objc2_ui_kit::UIWindowSceneGeometryPreferencesIOS::alloc(),
                mask,
            );
        scene.requestGeometryUpdateWithPreferences_errorHandler(&preferences, None);
    }
}

#[cfg(debug_assertions)]
fn probes(window: &mut Window, cx: &mut App) {
    let Some(view) = gpui_ios::NativeWindow::from_window_handle(window).and_then(|n| n.view())
    else {
        return;
    };
    let executor = cx.background_executor().clone();
    if std::env::var_os("IOS_SMOKE_BUSY").is_some() {
        let handle = window.window_handle();
        let executor = cx.background_executor().clone();
        cx.spawn(async move |cx| {
            loop {
                executor.timer(std::time::Duration::from_millis(50)).await;
                if handle.update(cx, |_, window, _| window.refresh()).is_err() {
                    break;
                }
            }
        })
        .detach();
    }
    if std::env::var_os("IOS_SMOKE_MEMORY").is_some() {
        let executor = cx.background_executor().clone();
        cx.spawn(async move |_| {
            executor.timer(std::time::Duration::from_secs(5)).await;
            probe::memory_warning();
        })
        .detach();
    }
    let ax = std::env::var_os("IOS_SMOKE_AX").is_some();
    let rotate = std::env::var("IOS_SMOKE_ROTATE").ok();
    if !ax && rotate.is_none() {
        return;
    }
    cx.spawn(async move |_| {
        executor.timer(std::time::Duration::from_millis(1500)).await;
        if let Some(rotate) = rotate {
            probe::rotate(&view, rotate == "landscape");
            return;
        }
        probe::host_switch(&view);
        probe::dump_view(&view, "first query");
        executor.timer(std::time::Duration::from_millis(1000)).await;
        probe::dump_view(&view, "after GPUI's tree");
        let activated = probe::activate(&view, "Row 3");
        log::info!("ios_smoke ax activate Row 3 -> {activated}");
        executor.timer(std::time::Duration::from_millis(800)).await;
        probe::dump_view(&view, "after activating Row 3");
    })
    .detach();
}

fn main() {
    #[cfg(debug_assertions)]
    probe::init_log();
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
                        chips: gpui::ScrollHandle::new(),
                    }
                })
            })
            .expect("open the smoke window");
        #[cfg(debug_assertions)]
        window.update(cx, |_, window, cx| probes(window, cx)).ok();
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
