//! `GtkTextView` in a scrolled window, drawn with the entry's look: the 6 px rounded fill, 9 px
//! sides and the focus ring while it has focus. Paragraphs wrap at word boundaries and the view
//! scrolls to keep the caret in sight; an overlay indicator shows where the view is while the
//! pointer is over it.
//!
//! Editing follows `GtkTextView`: Up and Down keep the caret's column, Home and End go to the
//! ends of the visual line and Ctrl+Home and Ctrl+End to the ends of the text, Page Up and Page
//! Down move by a view, Return starts a line, Tab inserts a tab and Ctrl+Tab moves focus on. A
//! double click selects a word and a triple click the line. Text arrives through GPUI's input
//! handler, so IME composition works as in the entry. Only the paragraphs that changed are
//! shaped again, and only the visible ones are painted.

use std::collections::HashMap;
use std::ops::Range;
use std::rc::Rc;
use std::time::Instant;

use gpui::{
    AnyElement, App, Bounds, ClipboardItem, Context, Element, ElementId, ElementInputHandler,
    Entity, EntityInputHandler, FocusHandle, GlobalElementId, Hsla, InspectorElementId,
    InteractiveElement, IntoElement, KeyDownEvent, LayoutId, MouseButton, MouseDownEvent,
    ParentElement, Pixels, Point, Role, ScrollWheelEvent, SharedString, StatefulInteractiveElement,
    Style, Styled, Task, TextRun, UTF16Selection, UnderlineStyle, Window, WrappedLine, div, fill,
    point, prelude::FluentBuilder, px, relative, size,
};

use super::model::Model;
use super::{BLINK_HALF, BLINK_STOPS, edit_menu};
use crate::controls::NativeTextView;
use crate::controls::text_view::WIDTH;
use crate::core::a11y::accessible_name;
use crate::core::element::{ComposedElement, composed_element};
use crate::core::menu::TextCommand;
use crate::core::value::{NativeHandler, NativeValue};
use crate::platform::linux::controls::menu::{Hooks, OpenMenu, Pick, Row, panel};
use crate::platform::linux::controls::{
    Disabled, FocusStop, control_height, font_scale, keyed, pointer_capture, ring, text_base,
};
use crate::platform::linux::popover::Placement;
use crate::platform::linux::style::{Palette, palette};
use crate::platform::linux::tokens::adwaita::metrics as m;

/// The overlay indicator's width and its inset from the view's edge.
const INDICATOR_WIDTH: f32 = 3.;
const INDICATOR_INSET: f32 = 2.;

/// One paragraph laid out: where it starts in the text and in the view, and its wrapped line.
struct Paragraph {
    start: usize,
    top: Pixels,
    line: WrappedLine,
}

impl Paragraph {
    /// The byte offset, within the paragraph, at which each of its visual rows starts.
    fn rows(&self) -> Vec<usize> {
        let layout = &self.line.unwrapped_layout;
        std::iter::once(0)
            .chain(
                self.line
                    .wrap_boundaries
                    .iter()
                    .map(|b| layout.runs[b.run_ix].glyphs[b.glyph_ix].index),
            )
            .collect()
    }

    fn x(&self, local: usize) -> Pixels {
        self.line.unwrapped_layout.x_for_index(local)
    }
}

/// What a layout was made for; any change lays the text out again.
#[derive(Clone, PartialEq)]
struct LayoutKey {
    edits: u64,
    width: Pixels,
    font_size: Pixels,
    ink: Hsla,
}

#[derive(Default)]
struct Layout {
    paragraphs: Vec<Paragraph>,
    height: Pixels,
}

impl Layout {
    /// The paragraph holding `offset`: the last that starts at or before it.
    fn paragraph_of(&self, offset: usize) -> Option<&Paragraph> {
        let at = self.paragraphs.partition_point(|p| p.start <= offset);
        self.paragraphs.get(at.checked_sub(1)?)
    }

    /// Where the caret at `offset` sits: its row's top left, in content coordinates. An offset at a
    /// wrap is drawn at the start of the next row, as GTK draws it.
    fn position(&self, offset: usize, line_height: Pixels) -> Point<Pixels> {
        let Some(paragraph) = self.paragraph_of(offset) else {
            return Point::default();
        };
        let local = offset - paragraph.start;
        let rows = paragraph.rows();
        let row = rows
            .partition_point(|&start| start <= local)
            .saturating_sub(1);
        point(
            paragraph.x(local) - paragraph.x(rows[row]),
            paragraph.top + line_height * row as f32,
        )
    }

    /// The offset nearest `at`, in content coordinates. Past a wrapped row's end it is the last
    /// grapheme of that row, so the caret stays on the row clicked.
    fn index(&self, at: Point<Pixels>, line_height: Pixels, model: &Model) -> usize {
        let Some(first) = self.paragraphs.first() else {
            return 0;
        };
        if at.y < first.top {
            return 0;
        }
        let found = self.paragraphs.partition_point(|p| p.top <= at.y);
        let paragraph = &self.paragraphs[found.saturating_sub(1)];
        let rows = paragraph.rows();
        let row = (((at.y - paragraph.top) / line_height).max(0.) as usize).min(rows.len() - 1);
        let row_start = rows[row];
        let len = paragraph.line.len();
        let row_end = rows.get(row + 1).copied().unwrap_or(len);
        let x = paragraph.x(row_start) + at.x.max(px(0.));
        let local = paragraph
            .line
            .unwrapped_layout
            .closest_index_for_x(x)
            .clamp(row_start, row_end);
        let offset = paragraph.start + local;
        if row + 1 < rows.len() && local >= row_end {
            return model.prev_grapheme(offset).max(paragraph.start + row_start);
        }
        offset
    }
}

/// The scroll offset that keeps `top..bottom` (content coordinates) inside a `visible` tall view
/// scrolled to `scroll`, moving as little as it can.
pub(crate) fn reveal(scroll: Pixels, top: Pixels, bottom: Pixels, visible: Pixels) -> Pixels {
    if top < scroll {
        top
    } else if bottom > scroll + visible {
        bottom - visible
    } else {
        scroll
    }
}

/// `scroll` held inside the content: `content` tall in a `visible` tall view.
pub(crate) fn clamp_scroll(scroll: Pixels, content: Pixels, visible: Pixels) -> Pixels {
    scroll.min((content - visible).max(px(0.))).max(px(0.))
}

/// The overlay indicator's top and length for a `visible` window onto `content`, scrolled to
/// `scroll`; `None` when everything fits.
pub(crate) fn indicator(
    scroll: Pixels,
    content: Pixels,
    visible: Pixels,
) -> Option<(Pixels, Pixels)> {
    if content <= visible || visible <= px(0.) {
        return None;
    }
    let track = visible - px(2. * INDICATOR_INSET);
    let length = (track * (visible / content)).max(px(24.)).min(track);
    let travel = track - length;
    let top = px(INDICATOR_INSET) + travel * (scroll / (content - visible)).clamp(0., 1.);
    Some((top, length))
}

pub(crate) struct ViewState {
    model: Model,
    focus: FocusHandle,
    applied: Option<SharedString>,
    edits: u64,
    layout: Layout,
    laid_for: Option<LayoutKey>,
    origin: Point<Pixels>,
    line_height: Pixels,
    visible: Pixels,
    scroll: Pixels,
    /// The caret the view last scrolled to; a new caret is brought into sight once.
    revealed: Option<usize>,
    /// The column Up and Down keep, from where the caret was before the first of them.
    goal_x: Option<Pixels>,
    selecting: bool,
    blink_from: Instant,
    blink: Option<Task<()>>,
    change: Option<NativeHandler>,
    enabled: bool,
    writable: bool,
    menu: Option<OpenMenu>,
    menu_actions: Vec<TextCommand>,
}

impl ViewState {
    fn new(text: &str, cx: &mut App) -> Self {
        Self {
            model: Model::multiline(text),
            focus: cx.focus_handle(),
            applied: None,
            edits: 0,
            layout: Layout::default(),
            laid_for: None,
            origin: Point::default(),
            line_height: px(0.),
            visible: px(0.),
            scroll: px(0.),
            revealed: None,
            goal_x: None,
            selecting: false,
            blink_from: Instant::now(),
            blink: None,
            change: None,
            enabled: true,
            writable: true,
            menu: None,
            menu_actions: Vec::new(),
        }
    }

    /// The offset under a window position.
    fn index_at(&self, position: Point<Pixels>) -> usize {
        let at = position - self.origin + point(px(0.), self.scroll);
        self.layout.index(at, self.line_height, &self.model)
    }

    fn changed(&mut self, text_changed: bool, window: &mut Window, cx: &mut Context<Self>) {
        self.edits += 1;
        self.restart_blink(window, cx);
        cx.notify();
        if text_changed
            && self.model.marked().is_none()
            && self.applied.as_deref() != Some(self.model.text())
        {
            let text = self.model.text().to_owned();
            self.applied = Some(SharedString::from(text.clone()));
            if let Some(change) = self.change.clone() {
                window.defer(cx, move |window, cx| {
                    change(NativeValue::Text(text), window, cx)
                });
            }
        }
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

    fn edit(&mut self, command: TextCommand, window: &mut Window, cx: &mut Context<Self>) {
        let now = Instant::now();
        let writable = self.writable;
        let changed = match command {
            TextCommand::Undo if writable => self.model.undo(),
            TextCommand::Redo if writable => self.model.redo(),
            TextCommand::Copy | TextCommand::Cut => {
                let selected = self.model.selected_text().to_owned();
                if !selected.is_empty() {
                    cx.write_to_clipboard(ClipboardItem::new_string(selected));
                }
                if command == TextCommand::Cut && writable && !self.model.selection().is_empty() {
                    self.model.replace(None, "", now);
                    true
                } else {
                    false
                }
            }
            TextCommand::Paste if writable => {
                match cx.read_from_clipboard().and_then(|item| item.text()) {
                    Some(text) => {
                        self.model.replace(None, &text, now);
                        true
                    }
                    None => false,
                }
            }
            TextCommand::SelectAll => {
                self.model.select_all();
                false
            }
            _ => false,
        };
        self.goal_x = None;
        self.changed(changed, window, cx);
    }

    /// The caret's place, as the content coordinates of its row's top.
    fn caret(&self) -> Point<Pixels> {
        self.layout.position(self.model.cursor(), self.line_height)
    }

    /// Up or Down by `rows`, keeping the column the first of them started from.
    fn vertical(&mut self, rows: f32, extend: bool) {
        let caret = self.caret();
        let x = *self.goal_x.get_or_insert(caret.x);
        let y = caret.y + self.line_height * rows;
        let to = if y < px(0.) {
            0
        } else if y >= self.layout.height {
            self.model.text().len()
        } else {
            let at = point(x, y + self.line_height / 2.);
            self.layout.index(at, self.line_height, &self.model)
        };
        self.model.move_to(to, extend);
    }

    /// Home or End of the visual row the caret is on.
    fn row_edge(&mut self, end: bool, extend: bool) {
        let caret = self.caret();
        let x = if end { px(f32::MAX / 4.) } else { px(0.) };
        let at = point(x, caret.y + self.line_height / 2.);
        let to = self.layout.index(at, self.line_height, &self.model);
        self.model.move_to(to, extend);
    }

    fn key(&mut self, event: &KeyDownEvent, window: &mut Window, cx: &mut Context<Self>) -> bool {
        let keystroke = &event.keystroke;
        let mods = keystroke.modifiers;
        let (ctrl, shift) = (mods.control, mods.shift);
        let now = Instant::now();
        if self.model.marked().is_some() {
            return false;
        }
        let page = (self.visible / self.line_height).floor().max(1.);
        let writable = self.writable;
        let mut keeps_goal = false;
        match (keystroke.key.as_str(), ctrl, shift) {
            ("left", _, _) => self.model.step(false, ctrl, shift),
            ("right", _, _) => self.model.step(true, ctrl, shift),
            ("up", false, _) => {
                self.vertical(-1., shift);
                keeps_goal = true;
            }
            ("down", false, _) => {
                self.vertical(1., shift);
                keeps_goal = true;
            }
            ("pageup", false, _) => {
                self.vertical(-page, shift);
                keeps_goal = true;
            }
            ("pagedown", false, _) => {
                self.vertical(page, shift);
                keeps_goal = true;
            }
            ("home", true, _) => self.model.move_to(0, shift),
            ("end", true, _) => self.model.move_to(self.model.text().len(), shift),
            ("home", false, _) => self.row_edge(false, shift),
            ("end", false, _) => self.row_edge(true, shift),
            ("tab", true, false) => {
                window.focus_next(cx);
                return true;
            }
            ("tab", true, true) => {
                window.focus_prev(cx);
                return true;
            }
            ("tab", false, false) if writable => {
                self.model.replace(None, "\t", now);
                self.goal_x = None;
                self.changed(true, window, cx);
                return true;
            }
            ("enter", _, _) if writable => {
                self.model.replace(None, "\n", now);
                self.goal_x = None;
                self.changed(true, window, cx);
                return true;
            }
            ("backspace", _, _) if writable => {
                let gone = self.model.backspace(ctrl, now);
                self.goal_x = None;
                self.changed(gone, window, cx);
                return true;
            }
            ("delete", false, true) => {
                self.edit(TextCommand::Cut, window, cx);
                return true;
            }
            ("delete", _, _) if writable => {
                let gone = self.model.delete(ctrl, now);
                self.goal_x = None;
                self.changed(gone, window, cx);
                return true;
            }
            (key, true, shift) => {
                let command = match (key, shift) {
                    ("a", false) => TextCommand::SelectAll,
                    ("c", false) | ("insert", false) => TextCommand::Copy,
                    ("x", false) => TextCommand::Cut,
                    ("v", false) => TextCommand::Paste,
                    ("z", false) => TextCommand::Undo,
                    ("z", true) | ("y", false) => TextCommand::Redo,
                    _ => return false,
                };
                self.edit(command, window, cx);
                return true;
            }
            ("insert", false, true) => {
                self.edit(TextCommand::Paste, window, cx);
                return true;
            }
            _ => return false,
        }
        if !keeps_goal {
            self.goal_x = None;
        }
        self.changed(false, window, cx);
        true
    }

    /// Lays the text out again if anything it depends on changed. Paragraphs whose text and
    /// look are unchanged keep their shaping, so typing reshapes only the paragraph typed in.
    fn lay_out(
        &mut self,
        key: LayoutKey,
        font: &gpui::Font,
        line_height: Pixels,
        window: &mut Window,
    ) {
        if self.laid_for.as_ref() == Some(&key) {
            return;
        }
        let same_look = self.laid_for.as_ref().is_some_and(|held| {
            held.width == key.width && held.font_size == key.font_size && held.ink == key.ink
        });
        let mut reusable: HashMap<SharedString, WrappedLine> = if same_look {
            std::mem::take(&mut self.layout.paragraphs)
                .into_iter()
                .map(|p| (p.line.text.clone(), p.line))
                .collect()
        } else {
            HashMap::new()
        };
        let marked = self.model.marked();
        let text = self.model.text();
        let mut paragraphs = Vec::new();
        let mut top = px(0.);
        let mut start = 0;
        for piece in text.split('\n') {
            let range = start..start + piece.len();
            let composing = marked
                .as_ref()
                .filter(|m| m.start >= range.start && m.end <= range.end);
            let piece_text = SharedString::from(piece.to_owned());
            let reused = composing
                .is_none()
                .then(|| reusable.remove(&piece_text))
                .flatten();
            let line = match reused {
                Some(line) => line,
                None => {
                    let local = composing.map(|m| m.start - start..m.end - start);
                    let runs = runs(piece.len(), local, font, key.ink);
                    window
                        .text_system()
                        .shape_text(piece_text, key.font_size, &runs, Some(key.width), None)
                        .ok()
                        .and_then(|mut lines| lines.pop())
                        .unwrap_or_default()
                }
            };
            let rows = line.wrap_boundaries.len() + 1;
            paragraphs.push(Paragraph { start, top, line });
            top += line_height * rows as f32;
            start = range.end + 1;
        }
        self.layout = Layout {
            paragraphs,
            height: top,
        };
        self.laid_for = Some(key);
    }
}

/// The runs of a paragraph `len` bytes long, the composition in it underlined.
fn runs(len: usize, marked: Option<Range<usize>>, font: &gpui::Font, ink: Hsla) -> Vec<TextRun> {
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
    match marked {
        Some(m) => [
            run(m.start, false),
            run(m.end - m.start, true),
            run(len - m.end, false),
        ]
        .into_iter()
        .filter(|r| r.len > 0)
        .collect(),
        None => vec![run(len, false)],
    }
}

impl EntityInputHandler for ViewState {
    fn text_for_range(
        &mut self,
        range: Range<usize>,
        actual: &mut Option<Range<usize>>,
        _: &mut Window,
        _: &mut Context<Self>,
    ) -> Option<String> {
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
        if !self.writable {
            return;
        }
        let range = range.map(|r| self.model.range_of_utf16(&r));
        self.model.replace(range, text, Instant::now());
        self.goal_x = None;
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
        if !self.writable {
            return;
        }
        let range = range.map(|r| self.model.range_of_utf16(&r));
        let selected = selected.map(|r| {
            let byte = |units: usize| {
                let mut seen = 0;
                for (i, c) in text.char_indices() {
                    if seen >= units {
                        return i;
                    }
                    seen += c.len_utf16();
                }
                text.len()
            };
            byte(r.start)..byte(r.end)
        });
        self.model.compose(range, text, selected, Instant::now());
        self.changed(false, window, cx);
    }

    fn bounds_for_range(
        &mut self,
        range: Range<usize>,
        _: Bounds<Pixels>,
        _: &mut Window,
        _: &mut Context<Self>,
    ) -> Option<Bounds<Pixels>> {
        let range = self.model.range_of_utf16(&range);
        let lift = |at: Point<Pixels>| self.origin + at - point(px(0.), self.scroll);
        let start = lift(self.layout.position(range.start, self.line_height));
        let end = lift(self.layout.position(range.end, self.line_height));
        Some(Bounds::from_corners(
            start,
            point(end.x.max(start.x), end.y + self.line_height),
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
        self.writable
    }
}

/// The text area: selection, text, composition underline and caret, clipped and scrolled.
struct Area {
    state: Entity<ViewState>,
    placeholder: SharedString,
    font_size: Pixels,
    line_height: Pixels,
    rows: u32,
    palette: Rc<Palette>,
    ink: Hsla,
    selection: Hsla,
}

impl IntoElement for Area {
    type Element = Self;

    fn into_element(self) -> Self {
        self
    }
}

impl Element for Area {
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
        style.size.height = (self.line_height * self.rows as f32).into();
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
        let font = gpui::Font {
            family: p.font_family.clone(),
            ..window.text_style().font()
        };
        let lh = self.line_height;
        let ink = self.ink;
        let font_size = self.font_size;
        let edits = self.state.read(cx).edits;
        let key = LayoutKey {
            edits,
            // Room for the caret after the longest row.
            width: (bounds.size.width - px(1.)).max(px(1.)),
            font_size,
            ink,
        };
        let state = self.state.clone();
        let (scroll, caret, selection, empty, writable) = state.update(cx, |state, _| {
            state.lay_out(key, &font, lh, window);
            state.line_height = lh;
            state.visible = bounds.size.height;
            let caret = state.caret();
            let cursor = state.model.cursor();
            let mut scroll = state.scroll;
            if state.revealed != Some(cursor) {
                state.revealed = Some(cursor);
                scroll = reveal(scroll, caret.y, caret.y + lh, bounds.size.height);
            }
            state.scroll = clamp_scroll(scroll, state.layout.height, bounds.size.height);
            state.origin = bounds.origin;
            (
                state.scroll,
                caret,
                state.model.selection(),
                state.model.text().is_empty(),
                state.writable,
            )
        });

        let top = bounds.top() - scroll;
        // Held out of the state while painting, which needs `cx` mutably.
        let (layout, blink_on) = self.state.update(cx, |state, _| {
            (std::mem::take(&mut state.layout), state.caret_visible())
        });
        window.with_content_mask(Some(gpui::ContentMask { bounds }), |window| {
            let first = layout.paragraphs.partition_point(|p| {
                p.top + lh * (p.line.wrap_boundaries.len() + 1) as f32 <= scroll
            });
            let shade = if focused {
                self.selection
            } else {
                p.view_fg.opacity(0.1)
            };
            let mut painted = Vec::new();
            for paragraph in &layout.paragraphs[first..] {
                if paragraph.top >= scroll + bounds.size.height {
                    break;
                }
                let origin = point(bounds.left(), top + paragraph.top);
                if !selection.is_empty() {
                    paint_selection(paragraph, &selection, origin, lh, shade, window);
                }
                painted.push((origin, &paragraph.line));
            }
            for (origin, line) in painted {
                if let Err(error) = line.paint(origin, lh, gpui::TextAlign::Left, None, window, cx)
                {
                    log::debug!("text view text did not paint: {error}");
                }
            }
            if empty && !self.placeholder.is_empty() {
                let run = TextRun {
                    len: self.placeholder.len(),
                    font: font.clone(),
                    color: p.dim(),
                    background_color: None,
                    underline: None,
                    strikethrough: None,
                };
                let shaped = window.text_system().shape_text(
                    self.placeholder.clone(),
                    font_size,
                    &[run],
                    Some(bounds.size.width),
                    Some(self.rows as usize),
                );
                let mut y = bounds.top();
                for line in shaped.into_iter().flatten() {
                    let _ = line.paint(
                        point(bounds.left(), y),
                        lh,
                        gpui::TextAlign::Left,
                        None,
                        window,
                        cx,
                    );
                    y += lh * (line.wrap_boundaries.len() + 1) as f32;
                }
            }
            if focused && writable && selection.is_empty() && blink_on {
                let x = (bounds.left() + caret.x).round();
                window.paint_quad(fill(
                    Bounds::new(point(x, top + caret.y), size(px(1.), lh)),
                    ink,
                ));
            }
        });
        self.state.update(cx, |state, _| state.layout = layout);

        let focus = self.state.read(cx).focus.clone();
        window.handle_input(
            &focus,
            ElementInputHandler::new(bounds, self.state.clone()),
            cx,
        );
    }
}

/// The selected part of each visual row of `paragraph`, filled.
fn paint_selection(
    paragraph: &Paragraph,
    selection: &Range<usize>,
    origin: Point<Pixels>,
    line_height: Pixels,
    color: Hsla,
    window: &mut Window,
) {
    let len = paragraph.line.len();
    let end = paragraph.start + len;
    if selection.end < paragraph.start || selection.start > end {
        return;
    }
    let rows = paragraph.rows();
    let local =
        selection.start.saturating_sub(paragraph.start)..(selection.end - paragraph.start).min(len);
    // A selection that runs on past this paragraph covers its line break too, as a sliver.
    let into_next = selection.end > end;
    for (row, &row_start) in rows.iter().enumerate() {
        let row_end = rows.get(row + 1).copied().unwrap_or(len);
        let from = local.start.max(row_start);
        let to = local.end.min(row_end);
        let last = row + 1 == rows.len();
        if from > to || (from == to && !(last && into_next)) {
            continue;
        }
        let left = paragraph.x(from) - paragraph.x(row_start);
        let mut right = paragraph.x(to) - paragraph.x(row_start);
        if last && into_next {
            right += line_height / 3.;
        }
        let y = origin.y + line_height * row as f32;
        window.paint_quad(fill(
            Bounds::from_corners(
                point(origin.x + left, y),
                point(origin.x + right, y + line_height),
            ),
            color,
        ));
    }
}

fn menu_open(state: &mut ViewState) -> &mut Option<OpenMenu> {
    &mut state.menu
}

impl ComposedElement for NativeTextView {
    fn render(&mut self, window: &mut Window, cx: &mut App) -> AnyElement {
        let name = accessible_name(self.accessible_label.as_ref());
        let p = palette();
        let text = self.text.clone();
        let state = keyed(window, cx, |cx| ViewState::new(&text, cx));
        let enabled = self.enabled;
        let writable = self.writable();
        let change = self.on_change.clone();
        state.update(cx, |state, _| {
            state.change = change;
            state.enabled = enabled;
            state.writable = writable;
            if state.applied.as_ref() != Some(&self.text) && state.model.marked().is_none() {
                state.applied = Some(self.text.clone());
                if state.model.text() != self.text.as_ref() {
                    state.model.set_text(&self.text);
                    state.edits += 1;
                }
            }
        });

        let read = state.read(cx);
        let focus = read.focus.clone();
        let focused = focus.is_focused(window);
        let selecting = read.selecting;
        let scale = self
            .font_size
            .map_or(font_scale(self.control_size), |size| {
                size / f32::from(p.font_size)
            });
        let font_size = self.font_size.map(px).unwrap_or(p.font_size * scale);
        let line_height = (font_size * 1.2).round();
        // One line is exactly as tall as an entry of the same size.
        let pad_y = ((control_height(self.control_size) - line_height) / 2.)
            .floor()
            .max(px(4.));
        let radius = p.radius.entry;
        let indicator = indicator(read.scroll, read.layout.height, read.visible);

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

        let area = Area {
            state: state.clone(),
            placeholder: self.placeholder.clone(),
            font_size,
            line_height,
            rows: self.lines,
            palette: p.clone(),
            ink: if self.error { p.error } else { p.fg },
            selection: if self.error { p.error } else { p.accent_bg }.opacity(0.3),
        };
        let ring_color = if self.error {
            p.error.opacity(p.focus_ring.a)
        } else {
            p.focus_ring
        };
        let ring = focused.then(|| ring(radius, m::FOCUS_OFFSET_INSET, ring_color));
        let hc_border = p.high_contrast.then(|| p.border());
        let breeze = p.breeze.is_some();

        let press_state = state.clone();
        let middle_state = state.clone();
        let menu_state = state.clone();
        let key_state = state.clone();
        let wheel_state = state.clone();
        let move_state = state.clone();
        let up_state = state.clone();

        text_base(div(), &p)
            .id(self.id.clone())
            .key_context("NativeTextView")
            .group("ng-text-view")
            .role(Role::MultilineTextInput)
            .aria_placeholder(self.placeholder.clone())
            .when_some(name, |this, name| this.aria_label(name))
            .focus_stop(&focus, enabled)
            .relative()
            .flex()
            .flex_col()
            .map(|this| {
                if self.stretch {
                    this.w_full()
                } else {
                    this.w(px(WIDTH))
                }
            })
            .min_w(px(m::PROGRESS_MIN_WIDTH / 2.))
            .px(px(m::ENTRY_PAD_X))
            .py(pad_y)
            .rounded(radius)
            .map(|this| {
                if breeze {
                    this.bg(p.view_bg).border_1().border_color(p.border())
                } else {
                    this.bg(p.fg(p.alpha.button))
                }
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
                                n if n >= 3 => state.model.select(state.model.paragraph_at(at)),
                                _ => state.model.move_to(at, event.modifiers.shift),
                            }
                            state.selecting = event.click_count < 2;
                            state.goal_x = None;
                            state.changed(false, window, cx);
                        });
                    },
                )
                .on_mouse_down(
                    MouseButton::Middle,
                    move |event: &MouseDownEvent, window, cx| {
                        cx.stop_propagation();
                        if !middle_state.read(cx).writable {
                            return;
                        }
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
                    let handled = key_state.update(cx, |state, cx| state.key(event, window, cx));
                    if handled {
                        cx.stop_propagation();
                    }
                })
            })
            .on_scroll_wheel(move |event: &ScrollWheelEvent, _, cx| {
                wheel_state.update(cx, |state, cx| {
                    let delta = event.delta.pixel_delta(state.line_height).y;
                    let scroll =
                        clamp_scroll(state.scroll - delta, state.layout.height, state.visible);
                    if scroll != state.scroll {
                        state.scroll = scroll;
                        cx.stop_propagation();
                        cx.notify();
                    }
                });
            })
            .child(area)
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
                            if !selected.is_empty() {
                                cx.write_to_primary(ClipboardItem::new_string(selected));
                            }
                            cx.notify();
                        });
                    },
                ))
            })
            .when_some(indicator, |this, (top, length)| {
                let thumb = p.fg.opacity(0.4);
                this.child(
                    div()
                        .absolute()
                        .right(px(INDICATOR_INSET))
                        .top(top)
                        .w(px(INDICATOR_WIDTH))
                        .h(length)
                        .rounded(px(INDICATOR_WIDTH / 2.))
                        .bg(thumb)
                        .opacity(0.)
                        .group_hover("ng-text-view", |style| style.opacity(1.)),
                )
            })
            .children(ring)
            .children(context_menu)
            .into_any_element()
    }
}

composed_element!(NativeTextView);

fn open_context_menu(
    state: &Entity<ViewState>,
    at: Point<Pixels>,
    window: &mut Window,
    cx: &mut App,
) {
    let read = state.read(cx);
    let has_selection = !read.model.selection().is_empty();
    let has_text = !read.model.text().is_empty();
    let (rows, actions) = edit_menu(has_selection, read.writable, has_text, cx);
    let menu = OpenMenu::new(rows, Placement::At(at), window, cx);
    state.update(cx, |state, cx| {
        state.menu_actions = actions;
        state.menu = Some(menu);
        cx.notify();
    });
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn revealing_moves_the_view_only_as_far_as_it_must() {
        let (visible, lh) = (px(100.), px(20.));
        assert_eq!(reveal(px(0.), px(40.), px(40.) + lh, visible), px(0.));
        assert_eq!(reveal(px(0.), px(100.), px(100.) + lh, visible), px(20.));
        assert_eq!(reveal(px(80.), px(40.), px(40.) + lh, visible), px(40.));
    }

    #[test]
    fn scrolling_stops_at_both_ends_and_short_text_never_scrolls() {
        assert_eq!(clamp_scroll(px(-5.), px(300.), px(100.)), px(0.));
        assert_eq!(clamp_scroll(px(500.), px(300.), px(100.)), px(200.));
        assert_eq!(clamp_scroll(px(50.), px(80.), px(100.)), px(0.));
    }

    #[test]
    fn the_indicator_shows_only_when_text_overflows_and_tracks_the_scroll() {
        assert_eq!(indicator(px(0.), px(80.), px(100.)), None);
        let (top, length) = indicator(px(0.), px(400.), px(100.)).unwrap();
        assert_eq!(top, px(INDICATOR_INSET));
        assert!(length >= px(24.));
        let (bottom_top, bottom_length) = indicator(px(300.), px(400.), px(100.)).unwrap();
        assert_eq!(bottom_top + bottom_length, px(100. - INDICATOR_INSET));
    }

    #[test]
    fn a_huge_text_keeps_a_grabbable_indicator() {
        let (_, length) = indicator(px(0.), px(1_000_000.), px(100.)).unwrap();
        assert_eq!(length, px(24.));
    }
}
