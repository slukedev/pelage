//! What Kotlin's `GpuiInputConnection` asks of GPUI's focused text input. Android's input methods
//! speak in UTF-16 offsets into the whole document, as GPUI's `InputHandler` does, so each
//! `InputConnection` call maps onto a handler call or two: composing text is GPUI's marked text,
//! a commit replaces it (or the selection), and deleting around the caret replaces the ranges
//! beside the selection with nothing.
//!
//! The op codes are `GpuiInputConnection`'s; results come back as strings, `None` when there is
//! no input to answer.

use std::ops::Range;

/// The focused input, as the ops need it. Ranges are UTF-16.
pub(crate) trait Editor {
    fn selection(&mut self) -> Option<Range<usize>>;
    fn marked(&mut self) -> Option<Range<usize>>;
    fn text(&mut self, range: Range<usize>) -> Option<String>;
    /// Replaces `range`, or the marked text, or the selection, and puts the caret after it.
    fn replace(&mut self, range: Option<Range<usize>>, text: &str);
    /// Replaces as [`Editor::replace`] and marks the new text; `selected` is within it.
    fn replace_and_mark(
        &mut self,
        range: Option<Range<usize>>,
        text: &str,
        selected: Option<Range<usize>>,
    );
    fn unmark(&mut self);
}

pub(crate) const HAS_INPUT: i32 = 0;
pub(crate) const TEXT_BEFORE: i32 = 1;
pub(crate) const TEXT_AFTER: i32 = 2;
pub(crate) const SELECTED_TEXT: i32 = 3;
/// `"start end marked_start marked_end"`, -1 for no marked text.
pub(crate) const STATE: i32 = 4;
pub(crate) const COMMIT: i32 = 5;
pub(crate) const SET_COMPOSING: i32 = 6;
pub(crate) const SET_COMPOSING_REGION: i32 = 7;
pub(crate) const FINISH_COMPOSING: i32 = 8;
pub(crate) const DELETE_SURROUNDING: i32 = 9;
pub(crate) const SET_SELECTION: i32 = 10;

/// The most an input method may read around the caret in one call.
const MAX_READ: usize = 64 * 1024;

fn units(text: &str) -> usize {
    text.encode_utf16().count()
}

fn count(value: i32) -> usize {
    usize::try_from(value).unwrap_or(0).min(MAX_READ)
}

/// Where the caret goes after a commit or composition of `len` units at `start`, by Android's
/// `newCursorPosition`: above 0 it counts from the text's end (1 is just after it), otherwise
/// from its start.
fn caret(start: usize, len: usize, new_cursor: i32) -> usize {
    let anchor = if new_cursor > 0 { start + len } else { start };
    let offset = if new_cursor > 0 {
        i64::from(new_cursor) - 1
    } else {
        i64::from(new_cursor)
    };
    usize::try_from(anchor as i64 + offset).unwrap_or(0)
}

/// Runs one op. `a` and `b` are its integer arguments, `text` its string.
pub(crate) fn run(
    editor: &mut dyn Editor,
    op: i32,
    a: i32,
    b: i32,
    text: Option<&str>,
) -> Option<String> {
    let text = text.unwrap_or_default();
    match op {
        HAS_INPUT => editor.selection().map(|_| String::from("1")),
        TEXT_BEFORE => {
            let selection = editor.selection()?;
            let start = selection.start.saturating_sub(count(a));
            editor.text(start..selection.start)
        }
        TEXT_AFTER => {
            let selection = editor.selection()?;
            editor.text(selection.end..selection.end + count(a))
        }
        SELECTED_TEXT => {
            let selection = editor.selection()?;
            if selection.is_empty() {
                return Some(String::new());
            }
            editor.text(selection)
        }
        STATE => {
            let selection = editor.selection()?;
            let (marked_start, marked_end) = match editor.marked() {
                Some(marked) => (marked.start as i64, marked.end as i64),
                None => (-1, -1),
            };
            Some(format!(
                "{} {} {marked_start} {marked_end}",
                selection.start, selection.end
            ))
        }
        COMMIT => {
            let at = editor
                .marked()
                .or_else(|| editor.selection())
                .map_or(0, |range| range.start);
            editor.replace(None, text);
            let to = caret(at, units(text), a);
            if to != at + units(text) {
                select(editor, to..to);
            }
            Some(String::new())
        }
        SET_COMPOSING => {
            let len = units(text);
            let within = caret(0, len, a).min(len);
            if text.is_empty() {
                editor.replace(None, "");
            } else {
                editor.replace_and_mark(None, text, Some(within..within));
            }
            Some(String::new())
        }
        SET_COMPOSING_REGION => {
            let (start, end) = order(a, b);
            if start == end {
                editor.unmark();
                return Some(String::new());
            }
            let selection = editor.selection()?;
            let region = editor.text(start..end)?;
            let len = units(&region);
            // Re-marking keeps the caret where it was, relative to the region.
            let within = selection.start.clamp(start, start + len) - start;
            let within_end = selection.end.clamp(start, start + len) - start;
            editor.replace_and_mark(Some(start..start + len), &region, Some(within..within_end));
            Some(String::new())
        }
        FINISH_COMPOSING => {
            editor.unmark();
            Some(String::new())
        }
        DELETE_SURROUNDING => {
            let selection = editor.selection()?;
            let after = count(b);
            if after > 0 {
                editor.replace(Some(selection.end..selection.end + after), "");
            }
            let before = count(a).min(selection.start);
            if before > 0 {
                editor.replace(Some(selection.start - before..selection.start), "");
            }
            // The selection itself stays, shifted by what went before it.
            let kept = selection.start - before..selection.end - before;
            if editor.selection() != Some(kept.clone()) {
                select(editor, kept);
            }
            Some(String::new())
        }
        SET_SELECTION => {
            let (start, end) = order(a, b);
            select(editor, start..end);
            Some(String::new())
        }
        _ => None,
    }
}

fn order(a: i32, b: i32) -> (usize, usize) {
    let a = usize::try_from(a).unwrap_or(0);
    let b = usize::try_from(b).unwrap_or(0);
    (a.min(b), a.max(b))
}

/// GPUI's input handler has no "select this range": the range's own text is put back marked
/// with the wanted selection inside it, then unmarked, which leaves the text alone and the
/// selection where it was asked for.
fn select(editor: &mut dyn Editor, range: Range<usize>) {
    if range.is_empty() {
        editor.replace(Some(range), "");
        return;
    }
    let Some(text) = editor.text(range.clone()) else {
        return;
    };
    let len = units(&text);
    editor.replace_and_mark(Some(range.start..range.start + len), &text, Some(0..len));
    editor.unmark();
}

#[cfg(test)]
mod tests {
    use super::*;

    /// A document in UTF-16 units, as GPUI's handlers see one.
    #[derive(Default)]
    struct Doc {
        text: Vec<u16>,
        selection: Range<usize>,
        marked: Option<Range<usize>>,
    }

    impl Doc {
        fn new(text: &str, caret: usize) -> Self {
            Self {
                text: text.encode_utf16().collect(),
                selection: caret..caret,
                marked: None,
            }
        }

        fn string(&self) -> String {
            String::from_utf16(&self.text).unwrap()
        }

        fn splice(&mut self, range: Range<usize>, text: &str) -> Range<usize> {
            let end = range.end.min(self.text.len());
            let start = range.start.min(end);
            let new: Vec<u16> = text.encode_utf16().collect();
            let len = new.len();
            self.text.splice(start..end, new);
            start..start + len
        }
    }

    impl Editor for Doc {
        fn selection(&mut self) -> Option<Range<usize>> {
            Some(self.selection.clone())
        }

        fn marked(&mut self) -> Option<Range<usize>> {
            self.marked.clone()
        }

        fn text(&mut self, range: Range<usize>) -> Option<String> {
            let end = range.end.min(self.text.len());
            let start = range.start.min(end);
            String::from_utf16(&self.text[start..end]).ok()
        }

        fn replace(&mut self, range: Option<Range<usize>>, text: &str) {
            let range = range
                .or(self.marked.clone())
                .unwrap_or(self.selection.clone());
            let new = self.splice(range, text);
            self.selection = new.end..new.end;
            self.marked = None;
        }

        fn replace_and_mark(
            &mut self,
            range: Option<Range<usize>>,
            text: &str,
            selected: Option<Range<usize>>,
        ) {
            let range = range
                .or(self.marked.clone())
                .unwrap_or(self.selection.clone());
            let new = self.splice(range, text);
            self.marked = (!text.is_empty()).then(|| new.clone());
            self.selection = match selected {
                Some(within) => new.start + within.start..new.start + within.end,
                None => new.end..new.end,
            };
        }

        fn unmark(&mut self) {
            self.marked = None;
        }
    }

    fn op(doc: &mut Doc, op: i32, a: i32, b: i32, text: &str) -> Option<String> {
        run(doc, op, a, b, Some(text))
    }

    #[test]
    fn composing_then_committing_types_one_word() {
        let mut doc = Doc::new("", 0);
        op(&mut doc, SET_COMPOSING, 1, 0, "h");
        op(&mut doc, SET_COMPOSING, 1, 0, "hel");
        assert_eq!(doc.string(), "hel");
        assert_eq!(doc.marked, Some(0..3));
        op(&mut doc, COMMIT, 1, 0, "hello ");
        assert_eq!(doc.string(), "hello ");
        assert_eq!(doc.marked, None);
        assert_eq!(doc.selection, 6..6);
    }

    #[test]
    fn finishing_a_composition_keeps_its_text() {
        let mut doc = Doc::new("a ", 2);
        op(&mut doc, SET_COMPOSING, 1, 0, "word");
        op(&mut doc, FINISH_COMPOSING, 0, 0, "");
        assert_eq!(doc.string(), "a word");
        assert_eq!(doc.marked, None);
        assert_eq!(doc.selection, 6..6);
    }

    #[test]
    fn delete_surrounding_removes_before_and_after_the_caret() {
        let mut doc = Doc::new("abcdef", 3);
        op(&mut doc, DELETE_SURROUNDING, 2, 1, "");
        assert_eq!(doc.string(), "aef");
        assert_eq!(doc.selection, 1..1);
    }

    #[test]
    fn text_around_the_caret_counts_utf16_units() {
        let mut doc = Doc::new("a😀b", 3);
        assert_eq!(op(&mut doc, TEXT_BEFORE, 2, 0, "").as_deref(), Some("😀"));
        assert_eq!(op(&mut doc, TEXT_AFTER, 5, 0, "").as_deref(), Some("b"));
    }

    #[test]
    fn set_selection_moves_the_caret_without_changing_text() {
        let mut doc = Doc::new("hello", 5);
        op(&mut doc, SET_SELECTION, 1, 3, "");
        assert_eq!(doc.string(), "hello");
        assert_eq!(doc.selection, 1..3);
        assert_eq!(doc.marked, None);
        op(&mut doc, SET_SELECTION, 2, 2, "");
        assert_eq!(doc.selection, 2..2);
        assert_eq!(doc.string(), "hello");
    }

    #[test]
    fn a_composing_region_marks_existing_text_for_correction() {
        let mut doc = Doc::new("teh cat", 3);
        op(&mut doc, SET_COMPOSING_REGION, 0, 3, "");
        assert_eq!(doc.marked, Some(0..3));
        assert_eq!(doc.selection, 3..3);
        op(&mut doc, COMMIT, 1, 0, "the");
        assert_eq!(doc.string(), "the cat");
    }

    #[test]
    fn state_reports_selection_and_composition() {
        let mut doc = Doc::new("", 0);
        assert_eq!(op(&mut doc, STATE, 0, 0, "").as_deref(), Some("0 0 -1 -1"));
        op(&mut doc, SET_COMPOSING, 1, 0, "ab");
        assert_eq!(op(&mut doc, STATE, 0, 0, "").as_deref(), Some("2 2 0 2"));
    }

    #[test]
    fn a_commit_with_a_cursor_before_the_text_puts_the_caret_there() {
        let mut doc = Doc::new("", 0);
        op(&mut doc, COMMIT, 0, 0, "ab");
        assert_eq!(doc.string(), "ab");
        assert_eq!(doc.selection, 0..0);
    }

    #[test]
    fn unknown_ops_and_huge_reads_are_harmless() {
        let mut doc = Doc::new("abc", 1);
        assert_eq!(op(&mut doc, 99, 0, 0, ""), None);
        assert_eq!(
            op(&mut doc, TEXT_AFTER, i32::MAX, 0, "").as_deref(),
            Some("bc")
        );
        assert_eq!(op(&mut doc, TEXT_BEFORE, -5, 0, "").as_deref(), Some(""));
    }
}
