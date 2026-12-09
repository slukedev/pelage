//! Editable text: caret and selection, IME composition, word movement and undo. A field's model
//! holds a single line; a text view's ([`Model::multiline`]) keeps line breaks and tabs. Offsets
//! are UTF-8 byte offsets on grapheme boundaries; the platform speaks UTF-16, converted here.

use std::ops::Range;
use std::time::{Duration, Instant};

use unicode_segmentation::UnicodeSegmentation;

/// Typing within this of the last keystroke joins the same undo step.
const COALESCE: Duration = Duration::from_millis(1000);
const UNDO_LIMIT: usize = 200;
/// What one field holds at most; a paste beyond it is cut short.
pub(crate) const MAX_LEN: usize = 64 * 1024;
/// What one text view holds at most.
pub(crate) const MAX_MULTILINE_LEN: usize = 1024 * 1024;

#[derive(Clone, Debug, PartialEq)]
struct Snapshot {
    text: String,
    selection: Range<usize>,
}

#[derive(Copy, Clone, Debug, PartialEq)]
enum EditKind {
    Insert,
    Delete,
    Other,
}

#[derive(Clone, Debug)]
pub(crate) struct Model {
    text: String,
    selection: Range<usize>,
    reversed: bool,
    marked: Option<Range<usize>>,
    undo: Vec<Snapshot>,
    redo: Vec<Snapshot>,
    last_edit: Option<(EditKind, Instant, usize)>,
    multiline: bool,
}

impl Model {
    pub fn new(text: &str) -> Self {
        Self::with_lines(text, false)
    }

    /// A text view's model: line breaks and tabs stay, up to [`MAX_MULTILINE_LEN`].
    pub fn multiline(text: &str) -> Self {
        Self::with_lines(text, true)
    }

    fn with_lines(text: &str, multiline: bool) -> Self {
        let mut text = clean(text, multiline);
        fit(&mut text, limit(multiline));
        let end = text.len();
        Self {
            multiline,
            text,
            selection: end..end,
            reversed: false,
            marked: None,
            undo: Vec::new(),
            redo: Vec::new(),
            last_edit: None,
        }
    }

    pub fn text(&self) -> &str {
        &self.text
    }

    pub fn selection(&self) -> Range<usize> {
        self.selection.clone()
    }

    pub fn reversed(&self) -> bool {
        self.reversed
    }

    pub fn marked(&self) -> Option<Range<usize>> {
        self.marked.clone()
    }

    pub fn cursor(&self) -> usize {
        if self.reversed {
            self.selection.start
        } else {
            self.selection.end
        }
    }

    fn anchor(&self) -> usize {
        if self.reversed {
            self.selection.end
        } else {
            self.selection.start
        }
    }

    pub fn selected_text(&self) -> &str {
        &self.text[self.selection.clone()]
    }

    /// The app replaced the text: keep the caret where it was, as far as the new text allows.
    pub fn set_text(&mut self, text: &str) {
        let mut text = clean(text, self.multiline);
        fit(&mut text, limit(self.multiline));
        if text == self.text {
            return;
        }
        self.text = text;
        self.marked = None;
        let clamp = |offset: usize| self.floor(offset.min(self.text.len()));
        self.selection = clamp(self.selection.start)..clamp(self.selection.end);
        self.undo.clear();
        self.redo.clear();
        self.last_edit = None;
    }

    /// The grapheme boundary at or before `offset`.
    fn floor(&self, offset: usize) -> usize {
        if offset >= self.text.len() {
            return self.text.len();
        }
        self.text
            .grapheme_indices(true)
            .map(|(i, _)| i)
            .take_while(|&i| i <= offset)
            .last()
            .unwrap_or(0)
    }

    pub fn prev_grapheme(&self, offset: usize) -> usize {
        self.text
            .grapheme_indices(true)
            .rev()
            .find_map(|(i, _)| (i < offset).then_some(i))
            .unwrap_or(0)
    }

    pub fn next_grapheme(&self, offset: usize) -> usize {
        self.text
            .grapheme_indices(true)
            .find_map(|(i, _)| (i > offset).then_some(i))
            .unwrap_or(self.text.len())
    }

    /// The start of the word at or before `offset`, as Ctrl+Left moves.
    pub fn prev_word(&self, offset: usize) -> usize {
        self.text
            .split_word_bound_indices()
            .rev()
            .find(|(i, word)| *i < offset && is_word(word))
            .map_or(0, |(i, _)| i)
    }

    /// The end of the word at or after `offset`, as Ctrl+Right moves.
    pub fn next_word(&self, offset: usize) -> usize {
        self.text
            .split_word_bound_indices()
            .map(|(i, word)| (i + word.len(), word))
            .find(|(end, word)| *end > offset && is_word(word))
            .map(|(end, _)| end)
            .unwrap_or(self.text.len())
    }

    /// The word around `offset`, as a double click selects it.
    pub fn word_at(&self, offset: usize) -> Range<usize> {
        self.text
            .split_word_bound_indices()
            .map(|(i, word)| i..i + word.len())
            .find(|range| {
                range.contains(&offset) || range.end == offset && offset == self.text.len()
            })
            .unwrap_or(offset..offset)
    }

    pub fn move_to(&mut self, offset: usize, extend: bool) {
        let offset = offset.min(self.text.len());
        if extend {
            let anchor = self.anchor();
            self.reversed = offset < anchor;
            self.selection = anchor.min(offset)..anchor.max(offset);
        } else {
            self.selection = offset..offset;
            self.reversed = false;
        }
        self.last_edit = None;
    }

    pub fn select(&mut self, range: Range<usize>) {
        let end = range.end.min(self.text.len());
        let start = range.start.min(end);
        self.selection = start..end;
        self.reversed = false;
        self.last_edit = None;
    }

    pub fn select_all(&mut self) {
        self.select(0..self.text.len());
    }

    /// Left or Right: collapses a selection to its edge, else moves by a grapheme or a word.
    pub fn step(&mut self, forward: bool, word: bool, extend: bool) {
        if !extend && !self.selection.is_empty() && !word {
            let edge = if forward {
                self.selection.end
            } else {
                self.selection.start
            };
            self.move_to(edge, false);
            return;
        }
        let from = self.cursor();
        let to = match (forward, word) {
            (true, true) => self.next_word(from),
            (true, false) => self.next_grapheme(from),
            (false, true) => self.prev_word(from),
            (false, false) => self.prev_grapheme(from),
        };
        self.move_to(to, extend);
    }

    /// Replaces `range` (the selection when `None`, the composition while composing) with `text`.
    pub fn replace(&mut self, range: Option<Range<usize>>, text: &str, now: Instant) {
        let range = range
            .or_else(|| self.marked.clone())
            .unwrap_or_else(|| self.selection.clone());
        let range = self.floor(range.start)..self.floor(range.end).max(self.floor(range.start));
        let mut text = clean(text, self.multiline);
        fit(&mut text, self.room(&range));
        let kind = if text.is_empty() {
            EditKind::Delete
        } else if range.is_empty() && text.graphemes(true).count() == 1 {
            EditKind::Insert
        } else {
            EditKind::Other
        };
        if self.marked.is_none() {
            self.checkpoint(kind, range.start, now);
        }
        self.text.replace_range(range.clone(), &text);
        let caret = range.start + text.len();
        self.selection = caret..caret;
        self.reversed = false;
        self.marked = None;
        self.last_edit = Some((kind, now, caret));
    }

    /// The IME's in-progress text over `range`, with its own caret or selection inside it.
    pub fn compose(
        &mut self,
        range: Option<Range<usize>>,
        text: &str,
        selected: Option<Range<usize>>,
        now: Instant,
    ) {
        let range = range
            .or_else(|| self.marked.clone())
            .unwrap_or_else(|| self.selection.clone());
        let range = self.floor(range.start)..self.floor(range.end).max(self.floor(range.start));
        if self.marked.is_none() {
            self.checkpoint(EditKind::Other, range.start, now);
        }
        let mut text = clean(text, self.multiline);
        fit(&mut text, self.room(&range));
        self.text.replace_range(range.clone(), &text);
        self.marked = (!text.is_empty()).then(|| range.start..range.start + text.len());
        let inside = selected.unwrap_or(text.len()..text.len());
        let clamp = |o: usize| (range.start + o).min(range.start + text.len());
        self.selection = clamp(inside.start)..clamp(inside.end);
        self.reversed = false;
        self.last_edit = None;
    }

    /// Commits the composition as typed.
    pub fn unmark(&mut self) {
        self.marked = None;
    }

    /// How many bytes `range` may grow to before the model holds all it may.
    fn room(&self, range: &Range<usize>) -> usize {
        limit(self.multiline).saturating_sub(self.text.len() - range.len())
    }

    /// The line around `offset` without its break, as a triple click selects it in a text view.
    pub fn paragraph_at(&self, offset: usize) -> Range<usize> {
        let offset = offset.min(self.text.len());
        let start = self.text[..offset].rfind('\n').map_or(0, |at| at + 1);
        let end = self.text[offset..]
            .find('\n')
            .map_or(self.text.len(), |at| offset + at);
        start..end
    }

    /// Whether anything went; at either edge there may be nothing to take.
    pub fn backspace(&mut self, word: bool, now: Instant) -> bool {
        if self.selection.is_empty() {
            let to = self.cursor();
            let from = if word {
                self.prev_word(to)
            } else {
                self.prev_grapheme(to)
            };
            if from == to {
                return false;
            }
            self.replace(Some(from..to), "", now);
        } else {
            self.replace(None, "", now);
        }
        true
    }

    pub fn delete(&mut self, word: bool, now: Instant) -> bool {
        if self.selection.is_empty() {
            let from = self.cursor();
            let to = if word {
                self.next_word(from)
            } else {
                self.next_grapheme(from)
            };
            if from == to {
                return false;
            }
            self.replace(Some(from..to), "", now);
        } else {
            self.replace(None, "", now);
        }
        true
    }

    fn checkpoint(&mut self, kind: EditKind, at: usize, now: Instant) {
        let joins = matches!(
            self.last_edit,
            Some((last, when, caret))
                if last == kind
                    && kind != EditKind::Other
                    && now.saturating_duration_since(when) < COALESCE
                    && (caret == at || kind == EditKind::Delete)
        );
        if !joins {
            self.undo.push(Snapshot {
                text: self.text.clone(),
                selection: self.selection.clone(),
            });
            if self.undo.len() > UNDO_LIMIT {
                self.undo.remove(0);
            }
        }
        self.redo.clear();
    }

    pub fn undo(&mut self) -> bool {
        self.swap(true)
    }

    pub fn redo(&mut self) -> bool {
        self.swap(false)
    }

    fn swap(&mut self, undo: bool) -> bool {
        let (from, to) = if undo {
            (&mut self.undo, &mut self.redo)
        } else {
            (&mut self.redo, &mut self.undo)
        };
        let Some(snapshot) = from.pop() else {
            return false;
        };
        to.push(Snapshot {
            text: std::mem::replace(&mut self.text, snapshot.text),
            selection: self.selection.clone(),
        });
        self.selection = snapshot.selection;
        self.reversed = false;
        self.marked = None;
        self.last_edit = None;
        true
    }

    pub fn utf16_of(&self, offset: usize) -> usize {
        self.text[..offset.min(self.text.len())]
            .chars()
            .map(char::len_utf16)
            .sum()
    }

    pub fn offset_of_utf16(&self, offset: usize) -> usize {
        let mut units = 0;
        for (i, c) in self.text.char_indices() {
            if units >= offset {
                return i;
            }
            units += c.len_utf16();
        }
        self.text.len()
    }

    pub fn utf16_range(&self, range: &Range<usize>) -> Range<usize> {
        self.utf16_of(range.start)..self.utf16_of(range.end)
    }

    pub fn range_of_utf16(&self, range: &Range<usize>) -> Range<usize> {
        self.offset_of_utf16(range.start)..self.offset_of_utf16(range.end)
    }
}

/// Cuts `text` to at most `room` bytes, on a char boundary.
fn fit(text: &mut String, room: usize) {
    if text.len() > room {
        let mut cut = room;
        while !text.is_char_boundary(cut) {
            cut -= 1;
        }
        text.truncate(cut);
    }
}

fn limit(multiline: bool) -> usize {
    if multiline {
        MAX_MULTILINE_LEN
    } else {
        MAX_LEN
    }
}

fn clean(text: &str, multiline: bool) -> String {
    if multiline {
        multi_line(text)
    } else {
        single_line(text)
    }
}

fn is_word(segment: &str) -> bool {
    segment.chars().any(char::is_alphanumeric)
}

/// A line break or tab in pasted text becomes a space; other control characters are dropped.
pub(crate) fn single_line(text: &str) -> String {
    text.chars()
        .filter_map(|c| match c {
            '\n' | '\r' | '\t' => Some(' '),
            c if c.is_control() => None,
            c => Some(c),
        })
        .collect()
}

/// Line breaks of any platform become `\n`; tabs stay; other control characters are dropped.
pub(crate) fn multi_line(text: &str) -> String {
    let mut out = String::with_capacity(text.len());
    let mut chars = text.chars().peekable();
    while let Some(c) = chars.next() {
        match c {
            '\r' => {
                chars.next_if_eq(&'\n');
                out.push('\n');
            }
            '\n' | '\t' => out.push(c),
            c if c.is_control() => {}
            c => out.push(c),
        }
    }
    out
}

/// What a secure field shows: one bullet per grapheme, and where a text offset lands in it.
pub(crate) fn masked(text: &str) -> String {
    "\u{2022}".repeat(text.graphemes(true).count())
}

pub(crate) fn masked_offset(text: &str, offset: usize) -> usize {
    text.grapheme_indices(true)
        .take_while(|(i, _)| *i < offset)
        .count()
        * '\u{2022}'.len_utf8()
}

pub(crate) fn unmasked_offset(text: &str, masked: usize) -> usize {
    let index = masked / '\u{2022}'.len_utf8();
    text.grapheme_indices(true)
        .nth(index)
        .map_or(text.len(), |(i, _)| i)
}

#[cfg(test)]
mod tests {
    use super::*;

    fn at(model: &Model) -> (usize, usize) {
        let s = model.selection();
        (s.start, s.end)
    }

    #[test]
    fn the_caret_moves_by_grapheme_and_a_selection_collapses_first() {
        let mut m = Model::new("ae\u{301}b");
        m.move_to(0, false);
        m.step(true, false, false);
        assert_eq!(m.cursor(), 1);
        m.step(true, false, false);
        assert_eq!(m.cursor(), 4, "e plus its combining accent is one grapheme");
        m.step(false, false, true);
        assert_eq!(at(&m), (1, 4));
        m.step(true, false, false);
        assert_eq!(at(&m), (4, 4));
    }

    #[test]
    fn words_are_runs_of_letters_and_digits() {
        let m = Model::new("hello, big world");
        assert_eq!(m.next_word(0), 5);
        assert_eq!(m.next_word(5), 10);
        assert_eq!(m.prev_word(16), 11);
        assert_eq!(m.prev_word(11), 7);
        assert_eq!(m.prev_word(3), 0);
        assert_eq!(m.word_at(8), 7..10);
    }

    #[test]
    fn extending_past_the_anchor_flips_the_selection() {
        let mut m = Model::new("abcdef");
        m.move_to(3, false);
        m.move_to(5, true);
        assert_eq!((at(&m), m.reversed()), ((3, 5), false));
        m.move_to(1, true);
        assert_eq!((at(&m), m.reversed()), ((1, 3), true));
        assert_eq!(m.cursor(), 1);
    }

    #[test]
    fn typing_replaces_the_selection_and_backspace_takes_a_grapheme_or_word() {
        let now = Instant::now();
        let mut m = Model::new("one two");
        m.select(4..7);
        m.replace(None, "three", now);
        assert_eq!(m.text(), "one three");
        m.backspace(true, now);
        assert_eq!(m.text(), "one ");
        m.backspace(false, now);
        assert_eq!(m.text(), "one");
        m.move_to(0, false);
        m.delete(false, now);
        assert_eq!(m.text(), "ne");
    }

    #[test]
    fn pasted_lines_become_one_and_controls_vanish() {
        let now = Instant::now();
        let mut m = Model::new("");
        m.replace(None, "a\nb\u{0}c\td", now);
        assert_eq!(m.text(), "a bc d");
    }

    #[test]
    fn a_text_view_keeps_lines_and_tabs_and_unifies_line_breaks() {
        let now = Instant::now();
        let mut m = Model::multiline("a\r\nb");
        assert_eq!(m.text(), "a\nb");
        m.replace(None, "\rc\td\u{0}\r\n", now);
        assert_eq!(m.text(), "a\nb\nc\td\n");
    }

    #[test]
    fn a_triple_click_takes_the_line_without_its_break() {
        let m = Model::multiline("one\ntwo words\n\nfour");
        assert_eq!(m.paragraph_at(0), 0..3);
        assert_eq!(m.paragraph_at(3), 0..3);
        assert_eq!(m.paragraph_at(6), 4..13);
        assert_eq!(m.paragraph_at(14), 14..14);
        assert_eq!(m.paragraph_at(99), 15..19);
    }

    #[test]
    fn a_text_view_holds_more_than_a_field_but_not_without_end() {
        let now = Instant::now();
        let mut m = Model::multiline("");
        m.replace(None, &"x".repeat(MAX_LEN * 2), now);
        assert_eq!(m.text().len(), MAX_LEN * 2);
        m.replace(None, &"é".repeat(MAX_MULTILINE_LEN), now);
        assert!(m.text().len() <= MAX_MULTILINE_LEN);
        assert!(m.text().is_char_boundary(m.text().len()));
    }

    #[test]
    fn a_paste_past_the_limit_is_cut_short_on_a_char_boundary() {
        let now = Instant::now();
        let mut m = Model::new("");
        m.replace(None, &"é".repeat(MAX_LEN), now);
        assert!(m.text().len() <= MAX_LEN);
        assert!(m.text().is_char_boundary(m.text().len()));
    }

    #[test]
    fn composition_and_app_text_are_held_to_the_limit_too() {
        let now = Instant::now();
        let mut m = Model::new(&"a".repeat(MAX_LEN - 1));
        m.compose(None, "かな", None, now);
        assert!(m.text().len() <= MAX_LEN);
        assert!(m.text().is_char_boundary(m.text().len()));
        m.set_text(&"é".repeat(MAX_LEN));
        assert!(m.text().len() <= MAX_LEN);
        assert!(m.text().is_char_boundary(m.text().len()));
    }

    #[test]
    fn deleting_at_an_edge_reports_nothing_went() {
        let now = Instant::now();
        let mut m = Model::new("ab");
        m.move_to(0, false);
        assert!(!m.backspace(false, now));
        assert!(!m.backspace(true, now));
        m.move_to(2, false);
        assert!(!m.delete(false, now));
        assert!(m.backspace(false, now));
        assert_eq!(m.text(), "a");
    }

    #[test]
    fn composition_replaces_itself_until_committed() {
        let now = Instant::now();
        let mut m = Model::new("a");
        m.compose(None, "k", None, now);
        assert_eq!((m.text(), m.marked()), ("ak", Some(1..2)));
        m.compose(None, "か", Some(3..3), now);
        assert_eq!((m.text(), m.marked()), ("aか", Some(1..4)));
        assert_eq!(m.cursor(), 4);
        m.replace(None, "家", now);
        assert_eq!((m.text(), m.marked()), ("a家", None));
        assert!(m.undo());
        assert_eq!(m.text(), "a");
    }

    #[test]
    fn typing_bursts_undo_together_and_redo_comes_back() {
        let now = Instant::now();
        let mut m = Model::new("");
        for (i, c) in ["h", "e", "y"].iter().enumerate() {
            m.replace(None, c, now + Duration::from_millis(100 * i as u64));
        }
        m.replace(None, "!", now + Duration::from_secs(5));
        assert!(m.undo());
        assert_eq!(m.text(), "hey");
        assert!(m.undo());
        assert_eq!(m.text(), "");
        assert!(!m.undo());
        assert!(m.redo());
        assert_eq!(m.text(), "hey");
        m.replace(None, "?", now + Duration::from_secs(9));
        assert!(!m.redo(), "a new edit drops the redo branch");
    }

    #[test]
    fn utf16_offsets_round_trip_through_astral_characters() {
        let m = Model::new("a😀b");
        assert_eq!(m.utf16_of(5), 3);
        assert_eq!(m.offset_of_utf16(3), 5);
        assert_eq!(m.range_of_utf16(&(1..3)), 1..5);
        assert_eq!(m.offset_of_utf16(99), 6);
    }

    #[test]
    fn an_app_set_text_keeps_the_caret_in_bounds() {
        let mut m = Model::new("hello");
        m.move_to(5, false);
        m.set_text("hi");
        assert_eq!(m.cursor(), 2);
    }

    #[test]
    fn a_secure_field_maps_offsets_through_its_bullets() {
        let text = "pa\u{301}ss";
        assert_eq!(masked(text).chars().count(), 4);
        assert_eq!(masked_offset(text, 4), 2 * 3);
        assert_eq!(unmasked_offset(text, 6), 4);
        assert_eq!(unmasked_offset(text, 99), text.len());
    }
}
