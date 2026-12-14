//! `GtkEntry` and its kinds: password (`GtkPasswordEntry`, with peek), search (`GtkSearchEntry`,
//! with its icon and clear button) and combo (an entry linked to a dropdown of items).
//!
//! Editing follows GTK: Ctrl moves and deletes by word, Ctrl+Z and Ctrl+Shift+Z undo and redo,
//! Shift+Insert pastes, a double click selects a word and a triple click the line, the middle
//! button pastes the primary selection. Text arrives through GPUI's input handler, so IME
//! composition and dead keys work as in any GTK entry. Enter submits, Escape cancels (and a
//! search clears itself first).

pub(crate) mod model;
pub(crate) mod view;

use std::ops::Range;
use std::rc::Rc;
use std::sync::Arc;
use std::time::{Duration, Instant};

use gpui::{
    AnyElement, App, Bounds, ClipboardItem, Context, Element, ElementId, ElementInputHandler,
    Entity, EntityInputHandler, FocusHandle, FontFeatures, FontWeight, GlobalElementId, Hsla,
    InspectorElementId, InteractiveElement, IntoElement, KeyDownEvent, LayoutId, MouseButton,
    MouseDownEvent, ParentElement, Pixels, Point, Role, ShapedLine, SharedString,
    StatefulInteractiveElement, Style, Styled, Task, TextRun, UTF16Selection, UnderlineStyle,
    Window, div, fill, point, prelude::FluentBuilder, px, relative, size,
};

use self::model::{Model, masked, masked_offset, unmasked_offset};
use super::menu::{Hooks, OpenMenu, Pick, Row, panel};
use super::{Disabled, control_height, font_scale, keyed, pointer_capture, shape, text_base};
use crate::controls::NativeTextField;
use crate::controls::label::LabelAlign;
use crate::controls::text_field::Kind;
use crate::core::a11y::accessible_name;
use crate::core::element::{ComposedElement, composed_element};
use crate::core::menu::TextCommand;
use crate::core::value::{NativeDispatch, NativeHandler, NativeValue};
use crate::platform::linux::controls::FocusStop;
use crate::platform::linux::controls::button::{Look, fills};
use crate::platform::linux::glyph::Glyph;
use crate::platform::linux::popover::{self, Placement};
use crate::platform::linux::style::{Palette, palette};
use crate::platform::linux::tokens::adwaita::metrics as m;

/// GNOME's `cursor-blink-time` and `cursor-blink-timeout` defaults.
const BLINK_HALF: Duration = Duration::from_millis(600);
const BLINK_STOPS: Duration = Duration::from_secs(10);

#[derive(Clone, Default)]
struct Handlers {
    change: Option<NativeHandler>,
    submit: Option<NativeHandler>,
    cancel: Option<NativeHandler>,
    commands: &'static [&'static str],
    command: Option<NativeDispatch>,
}

pub(crate) struct EntryState {
    model: Model,
    focus: FocusHandle,
    applied: Option<SharedString>,
    shown: SharedString,
    shown_for: u64,
    edits: u64,
    secure: bool,
    revealed: bool,
    line: Option<ShapedLine>,
    origin: Point<Pixels>,
    line_height: Pixels,
    scroll: Pixels,
    selecting: bool,
    blink_from: Instant,
    blink: Option<Task<()>>,
    handlers: Handlers,
    enabled: bool,
    took_focus: bool,
    bounds: Bounds<Pixels>,
    items: Option<OpenMenu>,
    menu: Option<OpenMenu>,
    menu_actions: Vec<TextCommand>,
}

impl EntryState {
    fn new(text: &str, cx: &mut App) -> Self {
        Self {
            model: Model::new(text),
            focus: cx.focus_handle(),
            applied: None,
            shown: SharedString::default(),
            shown_for: u64::MAX,
            edits: 0,
            secure: false,
            revealed: false,
            line: None,
            origin: Point::default(),
            line_height: px(0.),
            scroll: px(0.),
            selecting: false,
            blink_from: Instant::now(),
            blink: None,
            handlers: Handlers::default(),
            enabled: true,
            took_focus: false,
            bounds: Bounds::default(),
            items: None,
            menu: None,
            menu_actions: Vec::new(),
        }
    }

    fn masked(&self) -> bool {
        self.secure && !self.revealed
    }

    /// The displayed string, rebuilt only after an edit.
    fn shown(&mut self) -> SharedString {
        if self.shown_for != self.edits {
            self.shown_for = self.edits;
            self.shown = if self.masked() {
                masked(self.model.text()).into()
            } else {
                SharedString::from(self.model.text().to_owned())
            };
        }
        self.shown.clone()
    }

    fn shown_offset(&self, offset: usize) -> usize {
        if self.masked() {
            masked_offset(self.model.text(), offset)
        } else {
            offset
        }
    }

    fn text_offset(&self, offset: usize) -> usize {
        if self.masked() {
            unmasked_offset(self.model.text(), offset)
        } else {
            offset
        }
    }

    fn index_at(&self, position: Point<Pixels>) -> usize {
        let Some(line) = &self.line else {
            return 0;
        };
        let x = position.x - self.origin.x;
        self.text_offset(line.closest_index_for_x(x))
    }

    /// After any change: redraw, restart the caret's blink and tell the app if the text changed.
    fn changed(&mut self, text_changed: bool, window: &mut Window, cx: &mut Context<Self>) {
        self.edits += 1;
        self.restart_blink(window, cx);
        cx.notify();
        if text_changed && self.model.marked().is_none() && self.unreported() {
            let text = self.model.text().to_owned();
            self.applied = Some(SharedString::from(text.clone()));
            if let Some(change) = self.handlers.change.clone() {
                window.defer(cx, move |window, cx| {
                    change(NativeValue::Text(text), window, cx)
                });
            }
        }
    }

    /// Whether the text differs from what the app last set or was last told.
    fn unreported(&self) -> bool {
        self.applied.as_deref() != Some(self.model.text())
    }

    fn restart_blink(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        self.blink_from = Instant::now();
        let started = self.blink_from;
        self.blink = Some(cx.spawn_in(window, async move |this, cx| {
            loop {
                cx.background_executor().timer(BLINK_HALF).await;
                let alive = this
                    .update(cx, |state, cx| {
                        cx.notify();
                        state.blink_from == started && started.elapsed() < BLINK_STOPS
                    })
                    .unwrap_or(false);
                if !alive {
                    break;
                }
            }
        }));
    }

    fn caret_visible(&self) -> bool {
        let elapsed = self.blink_from.elapsed();
        elapsed >= BLINK_STOPS || (elapsed.as_millis() / BLINK_HALF.as_millis()).is_multiple_of(2)
    }

    fn fire(&self, handler: &Option<NativeHandler>, window: &mut Window, cx: &mut Context<Self>) {
        if let Some(handler) = handler.clone() {
            let text = self.model.text().to_owned();
            window.defer(cx, move |window, cx| {
                handler(NativeValue::Text(text), window, cx)
            });
        }
    }

    fn edit(&mut self, command: TextCommand, window: &mut Window, cx: &mut Context<Self>) {
        let now = Instant::now();
        let changed = match command {
            TextCommand::Undo => self.model.undo(),
            TextCommand::Redo => self.model.redo(),
            TextCommand::Copy | TextCommand::Cut if self.secure => false,
            TextCommand::Copy => {
                if !self.model.selection().is_empty() {
                    cx.write_to_clipboard(ClipboardItem::new_string(
                        self.model.selected_text().to_owned(),
                    ));
                }
                false
            }
            TextCommand::Cut => {
                if self.model.selection().is_empty() {
                    false
                } else {
                    cx.write_to_clipboard(ClipboardItem::new_string(
                        self.model.selected_text().to_owned(),
                    ));
                    self.model.replace(None, "", now);
                    true
                }
            }
            TextCommand::Paste => match cx.read_from_clipboard().and_then(|item| item.text()) {
                Some(text) => {
                    self.model.replace(None, &text, now);
                    true
                }
                None => false,
            },
            TextCommand::SelectAll => {
                self.model.select_all();
                false
            }
        };
        self.changed(changed, window, cx);
    }

    /// The AppKit selector a key stands for, when the app asked to handle it itself.
    fn command_for(&self, key: &str, shift: bool) -> Option<&'static str> {
        let caret_at_end =
            self.model.selection().is_empty() && self.model.cursor() == self.model.text().len();
        let selector = match (key, shift) {
            ("up", false) => "moveUp:",
            ("down", false) => "moveDown:",
            ("enter", false) => "insertNewline:",
            ("escape", _) => "cancelOperation:",
            ("tab", false) => "insertTab:",
            ("tab", true) => "insertBacktab:",
            ("right", false) if caret_at_end => "moveRight:",
            _ => return None,
        };
        self.handlers
            .commands
            .iter()
            .copied()
            .find(|c| *c == selector)
    }

    fn key(
        &mut self,
        event: &KeyDownEvent,
        kind: Kind,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> bool {
        let keystroke = &event.keystroke;
        let mods = keystroke.modifiers;
        let ctrl = mods.control;
        let shift = mods.shift;
        let now = Instant::now();
        if let Some(command) = self.command_for(&keystroke.key, shift) {
            if let Some(handler) = self.handlers.command.clone() {
                let text = self.model.text().to_owned();
                window.defer(cx, move |window, cx| {
                    handler(Box::new((command.to_owned(), text)), window, cx)
                });
                return true;
            }
        }
        if self.model.marked().is_some() {
            return false;
        }
        let edit = |state: &mut Self, command, window: &mut Window, cx: &mut Context<Self>| {
            state.edit(command, window, cx);
            true
        };
        match (keystroke.key.as_str(), ctrl, shift) {
            ("left", _, _) => self.model.step(false, ctrl, shift),
            ("right", _, _) => self.model.step(true, ctrl, shift),
            ("home", _, _) | ("up", false, _) if kind != Kind::Combo => {
                self.model.move_to(0, shift)
            }
            ("end", _, _) | ("down", false, _) if kind != Kind::Combo => {
                self.model.move_to(self.model.text().len(), shift)
            }
            ("home", _, _) => self.model.move_to(0, shift),
            ("end", _, _) => self.model.move_to(self.model.text().len(), shift),
            ("backspace", _, _) => {
                let gone = self.model.backspace(ctrl, now);
                self.changed(gone, window, cx);
                return true;
            }
            ("delete", false, true) => return edit(self, TextCommand::Cut, window, cx),
            ("delete", _, _) => {
                let gone = self.model.delete(ctrl, now);
                self.changed(gone, window, cx);
                return true;
            }
            ("insert", false, true) => return edit(self, TextCommand::Paste, window, cx),
            ("insert", true, false) => return edit(self, TextCommand::Copy, window, cx),
            ("a", true, false) => return edit(self, TextCommand::SelectAll, window, cx),
            ("c", true, false) => return edit(self, TextCommand::Copy, window, cx),
            ("x", true, false) => return edit(self, TextCommand::Cut, window, cx),
            ("v", true, false) => return edit(self, TextCommand::Paste, window, cx),
            ("z", true, false) => return edit(self, TextCommand::Undo, window, cx),
            ("z", true, true) | ("y", true, false) => {
                return edit(self, TextCommand::Redo, window, cx);
            }
            ("enter", false, _) => {
                let submit = self.handlers.submit.clone();
                self.fire(&submit, window, cx);
                return true;
            }
            ("escape", _, _) => {
                if kind == Kind::Search && !self.model.text().is_empty() {
                    self.model.select_all();
                    self.model.replace(None, "", now);
                    self.changed(true, window, cx);
                }
                let cancel = self.handlers.cancel.clone();
                self.fire(&cancel, window, cx);
                return true;
            }
            _ => return false,
        }
        self.changed(false, window, cx);
        true
    }
}

impl EntityInputHandler for EntryState {
    fn text_for_range(
        &mut self,
        range: Range<usize>,
        actual: &mut Option<Range<usize>>,
        _: &mut Window,
        _: &mut Context<Self>,
    ) -> Option<String> {
        if self.secure {
            return None;
        }
        let range = self.model.range_of_utf16(&range);
        actual.replace(self.model.utf16_range(&range));
        self.model.text().get(range).map(str::to_owned)
    }

    fn selected_text_range(
        &mut self,
        _: bool,
        _: &mut Window,
        _: &mut Context<Self>,
    ) -> Option<UTF16Selection> {
        Some(UTF16Selection {
            range: self.model.utf16_range(&self.model.selection()),
            reversed: self.model.reversed(),
        })
    }

    fn marked_text_range(&self, _: &mut Window, _: &mut Context<Self>) -> Option<Range<usize>> {
        self.model.marked().map(|r| self.model.utf16_range(&r))
    }

    fn unmark_text(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        self.model.unmark();
        self.changed(true, window, cx);
    }

    fn replace_text_in_range(
        &mut self,
        range: Option<Range<usize>>,
        text: &str,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        if !self.enabled {
            return;
        }
        let range = range.map(|r| self.model.range_of_utf16(&r));
        self.model.replace(range, text, Instant::now());
        self.changed(true, window, cx);
    }

    fn replace_and_mark_text_in_range(
        &mut self,
        range: Option<Range<usize>>,
        text: &str,
        selected: Option<Range<usize>>,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        // GPUI cannot tell the input method this is a password, so a secure field shows no
        // preedit: only the committed text arrives, through `replace_text_in_range`.
        if !self.enabled || self.secure {
            return;
        }
        let range = range.map(|r| self.model.range_of_utf16(&r));
        let selected = selected.map(|r| {
            let units = |offset: usize| {
                text.char_indices()
                    .scan(0, |seen, (i, c)| {
                        let at = *seen;
                        *seen += c.len_utf16();
                        Some((at, i))
                    })
                    .find(|(at, _)| *at >= offset)
                    .map_or(text.len(), |(_, i)| i)
            };
            units(r.start)..units(r.end)
        });
        self.model.compose(range, text, selected, Instant::now());
        self.changed(false, window, cx);
    }

    fn bounds_for_range(
        &mut self,
        range: Range<usize>,
        bounds: Bounds<Pixels>,
        _: &mut Window,
        _: &mut Context<Self>,
    ) -> Option<Bounds<Pixels>> {
        let line = self.line.as_ref()?;
        let range = self.model.range_of_utf16(&range);
        let x = |offset: usize| self.origin.x + line.x_for_index(self.shown_offset(offset));
        Some(Bounds::from_corners(
            point(x(range.start), bounds.top()),
            point(x(range.end), bounds.bottom()),
        ))
    }

    fn character_index_for_point(
        &mut self,
        point: Point<Pixels>,
        _: &mut Window,
        _: &mut Context<Self>,
    ) -> Option<usize> {
        Some(self.model.utf16_of(self.index_at(point)))
    }

    fn accepts_text_input(&self, _: &mut Window, _: &mut Context<Self>) -> bool {
        self.enabled
    }
}

/// The text itself: selection, composition underline, caret, scrolled to keep the caret in view.
struct Line {
    state: Entity<EntryState>,
    placeholder: SharedString,
    font_size: Pixels,
    weight: Option<FontWeight>,
    tabular: bool,
    /// Where text narrower than the field sits: 0 leading, 0.5 centered, 1 trailing.
    align: f32,
    palette: Rc<Palette>,
    /// The text and caret: the foreground, or the error colour under `.error`.
    ink: Hsla,
    selection: Hsla,
}

impl IntoElement for Line {
    type Element = Self;

    fn into_element(self) -> Self {
        self
    }
}

impl Element for Line {
    type RequestLayoutState = ();
    type PrepaintState = ();

    fn id(&self) -> Option<ElementId> {
        None
    }

    fn source_location(&self) -> Option<&'static std::panic::Location<'static>> {
        None
    }

    fn request_layout(
        &mut self,
        _: Option<&GlobalElementId>,
        _: Option<&InspectorElementId>,
        window: &mut Window,
        cx: &mut App,
    ) -> (LayoutId, ()) {
        let mut style = Style::default();
        style.size.width = relative(1.).into();
        style.size.height = (self.font_size * 1.2).into();
        style.flex_grow = 1.;
        style.min_size.width = px(0.).into();
        (window.request_layout(style, [], cx), ())
    }

    fn prepaint(
        &mut self,
        _: Option<&GlobalElementId>,
        _: Option<&InspectorElementId>,
        _: Bounds<Pixels>,
        _: &mut (),
        _: &mut Window,
        _: &mut App,
    ) {
    }

    fn paint(
        &mut self,
        _: Option<&GlobalElementId>,
        _: Option<&InspectorElementId>,
        bounds: Bounds<Pixels>,
        _: &mut (),
        _: &mut (),
        window: &mut Window,
        cx: &mut App,
    ) {
        let p = &self.palette;
        let focused = self.state.read(cx).focus.is_focused(window);
        let style = window.text_style();
        let mut font = gpui::Font {
            family: p.font_family.clone(),
            ..style.font()
        };
        if let Some(weight) = self.weight {
            font.weight = weight;
        }
        if self.tabular {
            font.features = FontFeatures(Arc::new(vec![("tnum".into(), 1)]));
        }
        let (text, selection, marked, cursor, empty) = self.state.update(cx, |state, _| {
            (
                state.shown(),
                state.shown_offset(state.model.selection().start)
                    ..state.shown_offset(state.model.selection().end),
                state
                    .model
                    .marked()
                    .map(|r| state.shown_offset(r.start)..state.shown_offset(r.end)),
                state.shown_offset(state.model.cursor()),
                state.model.text().is_empty(),
            )
        });
        let ink = self.ink;
        let shaped = if empty {
            None
        } else {
            let run = |len: usize, underline: bool| TextRun {
                len,
                font: font.clone(),
                color: ink,
                background_color: None,
                underline: underline.then_some(UnderlineStyle {
                    thickness: px(1.),
                    color: Some(ink),
                    wavy: false,
                }),
                strikethrough: None,
            };
            let runs = match &marked {
                Some(m) => vec![
                    run(m.start, false),
                    run(m.end - m.start, true),
                    run(text.len() - m.end, false),
                ]
                .into_iter()
                .filter(|r| r.len > 0)
                .collect::<Vec<_>>(),
                None => vec![run(text.len(), false)],
            };
            Some(
                window
                    .text_system()
                    .shape_line(text, self.font_size, &runs, None),
            )
        };

        let line_height = bounds.size.height;
        let caret_x = shaped.as_ref().map_or(px(0.), |l| l.x_for_index(cursor));
        let width = shaped.as_ref().map_or(px(0.), |l| l.width());
        let scroll = self.state.update(cx, |state, _| {
            // As GtkEntry does: text too long to fit reads from its start until edited.
            if !focused {
                state.scroll = px(0.);
                return state.scroll;
            }
            let visible = bounds.size.width - px(2.);
            let mut scroll = state.scroll.min((width - visible).max(px(0.)));
            if caret_x - scroll > visible {
                scroll = caret_x - visible;
            }
            if caret_x < scroll {
                scroll = caret_x;
            }
            state.scroll = scroll.max(px(0.));
            state.scroll
        });
        let slack = |width: Pixels| (bounds.size.width - width).max(px(0.)) * self.align;
        let origin = point(bounds.left() - scroll + slack(width), bounds.top());

        window.with_content_mask(Some(gpui::ContentMask { bounds }), |window| {
            if let Some(line) = &shaped {
                if !selection.is_empty() {
                    let fill_color = if focused {
                        self.selection
                    } else {
                        p.view_fg.opacity(0.1)
                    };
                    let left = origin.x + line.x_for_index(selection.start);
                    let right = origin.x + line.x_for_index(selection.end);
                    window.paint_quad(fill(
                        Bounds::from_corners(
                            point(left, bounds.top()),
                            point(right, bounds.bottom()),
                        ),
                        fill_color,
                    ));
                }
                if let Err(error) =
                    line.paint(origin, line_height, gpui::TextAlign::Left, None, window, cx)
                {
                    log::debug!("entry text did not paint: {error}");
                }
            } else if !self.placeholder.is_empty() {
                let run = TextRun {
                    len: self.placeholder.len(),
                    font: font.clone(),
                    color: p.dim(),
                    background_color: None,
                    underline: None,
                    strikethrough: None,
                };
                let placeholder = window.text_system().shape_line(
                    self.placeholder.clone(),
                    self.font_size,
                    &[run],
                    None,
                );
                let at = point(bounds.left() + slack(placeholder.width()), bounds.top());
                let _ = placeholder.paint(at, line_height, gpui::TextAlign::Left, None, window, cx);
            }
            if focused && selection.is_empty() && self.state.read(cx).caret_visible() {
                let x = (origin.x + caret_x).round();
                window.paint_quad(fill(
                    Bounds::new(point(x, bounds.top()), size(px(1.), line_height)),
                    ink,
                ));
            }
        });

        let focus = self.state.read(cx).focus.clone();
        window.handle_input(
            &focus,
            ElementInputHandler::new(bounds, self.state.clone()),
            cx,
        );
        self.state.update(cx, |state, _| {
            state.line = shaped;
            state.origin = origin;
            state.line_height = line_height;
        });
    }
}

fn entry_open(state: &mut EntryState) -> &mut Option<OpenMenu> {
    &mut state.items
}

fn menu_open(state: &mut EntryState) -> &mut Option<OpenMenu> {
    &mut state.menu
}

impl ComposedElement for NativeTextField {
    fn render(&mut self, window: &mut Window, cx: &mut App) -> AnyElement {
        let name = accessible_name(self.accessible_label.as_ref());
        let p = palette();
        let text = self.text.clone();
        let state = keyed(window, cx, |cx| EntryState::new(&text, cx));
        let kind = self.kind;
        let enabled = self.enabled;
        let handlers = Handlers {
            change: self.on_change.clone(),
            submit: self.on_submit.clone(),
            cancel: self.on_cancel.clone(),
            commands: self.commands,
            command: self.on_command.clone(),
        };
        let editing = self.editing.clone();
        state.update(cx, |state, cx| {
            state.handlers = handlers;
            state.enabled = enabled;
            if state.secure != (kind == Kind::Secure) {
                state.secure = kind == Kind::Secure;
                state.edits += 1;
            }
            if state.applied.as_ref() != Some(&self.text) && state.model.marked().is_none() {
                state.applied = Some(self.text.clone());
                if state.model.text() != self.text.as_ref() {
                    state.model.set_text(&self.text);
                    state.edits += 1;
                }
            }
            if let (Some(range), false) = (editing, state.took_focus) {
                state.took_focus = true;
                let chars: Vec<usize> = state.model.text().char_indices().map(|(i, _)| i).collect();
                let at = |c: usize| chars.get(c).copied().unwrap_or(state.model.text().len());
                state.model.select(at(range.start)..at(range.end));
                window.focus(&state.focus, cx);
            }
        });

        let read = state.read(cx);
        let focus = read.focus.clone();
        let focused = focus.is_focused(window);
        let selecting = read.selecting;
        let has_text = !read.model.text().is_empty();
        let revealed = read.revealed;
        let scale = self
            .font_size
            .map_or(font_scale(self.control_size), |size| {
                size / f32::from(p.font_size)
            });
        let font_size = self.font_size.map(px).unwrap_or(p.font_size * scale);
        let height = control_height(self.control_size).max(font_size * 1.2 + px(10.));
        let flat = self.borderless;
        let radius = if flat { px(0.) } else { p.radius.entry };
        let icon_ink = p.fg(p.alpha.entry_icon);

        let items_menu = read.items.as_ref().map(|menu| {
            let pick_state = state.clone();
            let pick: Pick = Rc::new(move |row: &Row, window, cx| {
                pick_state.update(cx, |state, cx| {
                    state.model.select_all();
                    state.model.replace(None, &row.title, Instant::now());
                    state.changed(true, window, cx);
                });
            });
            let width = read.bounds.size.width;
            panel(
                &state,
                menu,
                &p,
                width,
                entry_open,
                Hooks {
                    pick,
                    restore: Some(focus.clone()),
                    on_close: None,
                },
            )
        });
        let context_menu = read.menu.as_ref().map(|menu| {
            let pick_state = state.clone();
            let pick: Pick = Rc::new(move |row: &Row, window, cx| {
                pick_state.update(cx, |state, cx| {
                    if let Some(command) = state.menu_actions.get(row.id).copied() {
                        state.edit(command, window, cx);
                    }
                });
            });
            panel(
                &state,
                menu,
                &p,
                px(0.),
                menu_open,
                Hooks {
                    pick,
                    restore: Some(focus.clone()),
                    on_close: None,
                },
            )
        });

        let line = Line {
            state: state.clone(),
            placeholder: self.placeholder.clone(),
            font_size,
            weight: self.weight,
            tabular: self.tabular,
            align: match self.align {
                LabelAlign::Natural | LabelAlign::Left => 0.,
                LabelAlign::Center => 0.5,
                LabelAlign::Right => 1.,
            },
            palette: p.clone(),
            ink: if self.error { p.error } else { p.fg },
            selection: if self.error { p.error } else { p.accent_bg }.opacity(0.3),
        };

        let leading =
            (kind == Kind::Search).then(|| shape(Glyph::Search, px(m::ICON_SIZE), icon_ink));
        let clear = (kind == Kind::Search && has_text && enabled).then(|| {
            let clear_state = state.clone();
            div()
                .id("ng-entry-clear")
                .flex_none()
                .opacity(m::ENTRY_ICON_OPACITY)
                .hover(|s| s.opacity(1.))
                .on_mouse_down(MouseButton::Left, |_, _, cx| cx.stop_propagation())
                .on_click(move |_, window, cx| {
                    clear_state.update(cx, |state, cx| {
                        state.model.select_all();
                        state.model.replace(None, "", Instant::now());
                        state.changed(true, window, cx);
                        let submit = state.handlers.submit.clone();
                        state.fire(&submit, window, cx);
                    });
                })
                .child(shape(Glyph::Clear, px(m::ICON_SIZE), p.fg))
        });
        let peek = (kind == Kind::Secure && enabled).then(|| {
            let peek_state = state.clone();
            div()
                .id("ng-entry-peek")
                .flex_none()
                .opacity(m::ENTRY_ICON_OPACITY)
                .hover(|s| s.opacity(1.))
                .on_mouse_down(MouseButton::Left, |_, _, cx| cx.stop_propagation())
                .on_click(move |_, _, cx| {
                    peek_state.update(cx, |state, cx| {
                        state.revealed = !state.revealed;
                        state.edits += 1;
                        cx.notify();
                    });
                })
                .child(shape(
                    if revealed {
                        Glyph::Conceal
                    } else {
                        Glyph::Reveal
                    },
                    px(m::ICON_SIZE),
                    p.fg,
                ))
        });
        let combo_button = (kind == Kind::Combo).then(|| {
            let items = self.items.clone();
            let open_state = state.clone();
            let fill = fills(&p, Look::Raised, false);
            div()
                .id("ng-entry-items")
                .flex()
                .flex_none()
                .items_center()
                .justify_center()
                .w(px(m::BUTTON_HEIGHT))
                .h_full()
                .border_l_1()
                .border_color(p.window_bg)
                .when(enabled, |this| {
                    this.hover(move |s| s.bg(fill.hover))
                        .active(move |s| s.bg(fill.active))
                        .on_mouse_down(MouseButton::Left, |_, _, cx| cx.stop_propagation())
                        .on_click(move |_, window, cx| open_items(&open_state, &items, window, cx))
                })
                .child(shape(Glyph::PanDown, px(m::DROPDOWN_ARROW), p.fg))
        });

        let press_state = state.clone();
        let key_state = state.clone();
        let menu_state = state.clone();
        let middle_state = state.clone();
        let move_state = state.clone();
        let up_state = state.clone();
        let store = state.clone();
        let items = self.items.clone();
        let ring_color = if self.error {
            p.error.opacity(p.focus_ring.a)
        } else {
            p.focus_ring
        };
        let ring = (focused && self.focus_ring)
            .then(|| super::ring(radius, m::FOCUS_OFFSET_INSET, ring_color));
        let hc_border = (p.high_contrast && !flat).then(|| p.border());
        let breeze = p.breeze.clone().filter(|_| !flat);

        text_base(div(), &p)
            .id(self.id.clone())
            .key_context("NativeTextField")
            .role(if kind == Kind::Search {
                Role::SearchInput
            } else if kind == Kind::Secure {
                Role::PasswordInput
            } else if kind == Kind::Combo {
                Role::EditableComboBox
            } else {
                Role::TextInput
            })
            .aria_placeholder(self.placeholder.clone())
            .when_some(name, |this, name| this.aria_label(name))
            .focus_stop(&focus, enabled)
            .relative()
            .flex()
            .items_center()
            .gap(px(m::ENTRY_SPACING))
            .h(height)
            .map(|this| {
                if self.stretch {
                    this.w_full()
                } else {
                    this.w(px(200.))
                }
            })
            .min_w(px(m::PROGRESS_MIN_WIDTH / 2.))
            .pl(px(if flat { 2. } else { m::ENTRY_PAD_X }))
            .when(kind != Kind::Combo, |this| {
                this.pr(px(if flat { 2. } else { m::ENTRY_PAD_X }))
            })
            .rounded(radius)
            .overflow_hidden()
            .when(!flat, |this| match &breeze {
                Some(_) => this.bg(p.view_bg).border_1().border_color(p.border()),
                None => this.bg(p.fg(p.alpha.button)),
            })
            .when_some(hc_border, |this, border| {
                this.border_1().border_color(border)
            })
            .text_size(font_size)
            .text_color(p.fg)
            .cursor_text()
            .disabled_look(enabled, &p)
            .when(enabled, |this| {
                this.on_mouse_down(
                    MouseButton::Left,
                    move |event: &MouseDownEvent, window, cx| {
                        cx.stop_propagation();
                        press_state.update(cx, |state, cx| {
                            window.focus(&state.focus, cx);
                            let at = state.index_at(event.position);
                            match event.click_count {
                                2 => state.model.select(state.model.word_at(at)),
                                n if n >= 3 => state.model.select_all(),
                                _ => state.model.move_to(at, event.modifiers.shift),
                            }
                            state.selecting = event.click_count < 2;
                            state.changed(false, window, cx);
                        });
                    },
                )
                .on_mouse_down(
                    MouseButton::Middle,
                    move |event: &MouseDownEvent, window, cx| {
                        cx.stop_propagation();
                        let Some(text) = cx.read_from_primary().and_then(|item| item.text()) else {
                            return;
                        };
                        middle_state.update(cx, |state, cx| {
                            window.focus(&state.focus, cx);
                            let at = state.index_at(event.position);
                            state.model.move_to(at, false);
                            state.model.replace(None, &text, Instant::now());
                            state.changed(true, window, cx);
                        });
                    },
                )
                .on_mouse_down(
                    MouseButton::Right,
                    move |event: &MouseDownEvent, window, cx| {
                        cx.stop_propagation();
                        open_context_menu(&menu_state, event.position, window, cx);
                    },
                )
                .on_key_down(move |event: &KeyDownEvent, window, cx| {
                    if kind == Kind::Combo
                        && matches!(event.keystroke.key.as_str(), "down" | "up")
                        && event.keystroke.modifiers.alt
                    {
                        open_items(&key_state, &items, window, cx);
                        cx.stop_propagation();
                        return;
                    }
                    let handled =
                        key_state.update(cx, |state, cx| state.key(event, kind, window, cx));
                    if handled {
                        cx.stop_propagation();
                    }
                })
            })
            .children(leading)
            .child(line)
            .children(clear)
            .children(peek)
            .children(combo_button)
            .when(selecting, |this| {
                this.child(pointer_capture(
                    move |event, window, cx| {
                        move_state.update(cx, |state, cx| {
                            if !state.selecting {
                                return;
                            }
                            let at = state.index_at(event.position);
                            state.model.move_to(at, true);
                            state.changed(false, window, cx);
                        });
                    },
                    move |_, _, cx| {
                        up_state.update(cx, |state, cx| {
                            state.selecting = false;
                            let selected = state.model.selected_text().to_owned();
                            if !selected.is_empty() && !state.secure {
                                cx.write_to_primary(ClipboardItem::new_string(selected));
                            }
                            cx.notify();
                        });
                    },
                ))
            })
            .child(popover::track_bounds(move |bounds, _, cx| {
                store.update(cx, |state, _| state.bounds = bounds);
            }))
            .children(ring)
            .children(items_menu)
            .children(context_menu)
            .into_any_element()
    }
}

composed_element!(NativeTextField);

fn open_items(
    state: &Entity<EntryState>,
    items: &[SharedString],
    window: &mut Window,
    cx: &mut App,
) {
    if items.is_empty() {
        return;
    }
    let current = state.read(cx).model.text().to_owned();
    let rows: Vec<Row> = items
        .iter()
        .enumerate()
        .map(|(i, item)| Row {
            title: item.clone(),
            checked: (item.as_ref() == current).into(),
            id: i,
            ..Row::blank()
        })
        .collect();
    let bounds = state.read(cx).bounds;
    let mut menu = OpenMenu::new(rows, Placement::Below(bounds), window, cx);
    menu.highlight = items
        .iter()
        .position(|item| item.as_ref() == current)
        .or(Some(0));
    state.update(cx, |state, cx| {
        state.items = Some(menu);
        cx.notify();
    });
}

/// GTK's entry menu: Undo and Redo, then Cut, Copy, Paste, then Select All.
fn open_context_menu(
    state: &Entity<EntryState>,
    at: Point<Pixels>,
    window: &mut Window,
    cx: &mut App,
) {
    let read = state.read(cx);
    let has_selection = !read.model.selection().is_empty();
    let secure = read.secure;
    let has_text = !read.model.text().is_empty();
    let (rows, actions) = edit_menu(has_selection && !secure, true, has_text, cx);
    let menu = OpenMenu::new(rows, Placement::At(at), window, cx);
    state.update(cx, |state, cx| {
        state.menu_actions = actions;
        state.menu = Some(menu);
        cx.notify();
    });
}

/// The rows of GTK's text menu and the command each pickable row runs, by row id. `copy` says
/// whether the selection may be copied, `edit` whether the text may change.
pub(crate) fn edit_menu(
    copy: bool,
    edit: bool,
    has_text: bool,
    cx: &App,
) -> (Vec<Row>, Vec<TextCommand>) {
    let paste = edit
        && cx
            .read_from_clipboard()
            .is_some_and(|item| item.text().is_some());
    let commands = [
        (TextCommand::Undo, edit, "ctrl-z"),
        (TextCommand::Redo, edit, "ctrl-shift-z"),
        (TextCommand::Cut, copy && edit, "ctrl-x"),
        (TextCommand::Copy, copy, "ctrl-c"),
        (TextCommand::Paste, paste, "ctrl-v"),
        (TextCommand::SelectAll, has_text, "ctrl-a"),
    ];
    let mut rows = Vec::new();
    let mut actions = Vec::new();
    for (i, (command, enabled, chord)) in commands.into_iter().enumerate() {
        if i == 2 || i == 5 {
            rows.push(Row::separator());
        }
        rows.push(Row {
            title: command.title().into(),
            enabled,
            accel: Some(crate::platform::linux::menus::chord_label(chord).into()),
            id: actions.len(),
            ..Row::blank()
        });
        actions.push(command);
    }
    (rows, actions)
}
