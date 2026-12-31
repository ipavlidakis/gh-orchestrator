//! The text, selection and history of one field. It draws nothing.

use super::boundaries::*;
use std::ops::Range;

const HISTORY: usize = 100;

#[derive(Clone, Copy, PartialEq, Eq)]
pub enum Motion {
    Left,
    Right,
    WordLeft,
    WordRight,
    Start,
    End,
}

#[derive(Clone)]
struct Snapshot {
    text: String,
    anchor: usize,
    head: usize,
}

#[derive(Default)]
pub struct Editor {
    text: String,
    /// The end of the selection that stays.
    anchor: usize,
    /// The end of the selection with the caret.
    head: usize,
    /// The text that an input method still composes.
    marked: Option<Range<usize>>,
    undo: Vec<Snapshot>,
    redo: Vec<Snapshot>,
    /// Where the last typed character ended, so that a run of them is one step.
    typed: Option<usize>,
    /// The text keeps its line breaks and tabs.
    multiline: bool,
}

impl Editor {
    pub fn multiline() -> Self {
        Self {
            multiline: true,
            ..Self::default()
        }
    }

    fn clean(&self, text: &str) -> String {
        if self.multiline {
            lines(text)
        } else {
            one_line(text)
        }
    }

    pub fn text(&self) -> &str {
        &self.text
    }

    pub fn head(&self) -> usize {
        self.head
    }

    pub fn reversed(&self) -> bool {
        self.head < self.anchor
    }

    pub fn selection(&self) -> Range<usize> {
        self.head.min(self.anchor)..self.head.max(self.anchor)
    }

    pub fn selected(&self) -> &str {
        &self.text[self.selection()]
    }

    pub fn marked(&self) -> Option<Range<usize>> {
        self.marked.clone()
    }

    /// A value from the owner replaces the text and its history. The same value
    /// keeps the caret.
    pub fn set_value(&mut self, value: &str) {
        let value = self.clean(value);
        if value != self.text {
            *self = Self {
                text: value.clone(),
                anchor: value.len(),
                head: value.len(),
                multiline: self.multiline,
                ..Self::default()
            };
        }
    }

    pub fn move_to(&mut self, offset: usize, extend: bool) {
        self.head = snap(&self.text, offset);
        if !extend {
            self.anchor = self.head;
        }
        self.typed = None;
    }

    fn target(&self, motion: Motion) -> usize {
        match motion {
            Motion::Left => previous_grapheme(&self.text, self.head),
            Motion::Right => next_grapheme(&self.text, self.head),
            Motion::WordLeft => previous_word(&self.text, self.head),
            Motion::WordRight => next_word(&self.text, self.head),
            Motion::Start => 0,
            Motion::End => self.text.len(),
        }
    }

    pub fn motion(&mut self, motion: Motion, extend: bool) {
        let selection = self.selection();
        // An arrow first leaves the selection at its side.
        let offset = match motion {
            Motion::Left if !extend && !selection.is_empty() => selection.start,
            Motion::Right if !extend && !selection.is_empty() => selection.end,
            motion => self.target(motion),
        };
        self.move_to(offset, extend);
    }

    pub fn select(&mut self, range: Range<usize>) {
        self.move_to(range.start, false);
        self.move_to(range.end, true);
    }

    pub fn select_all(&mut self) {
        self.select(0..self.text.len());
    }

    pub fn select_word(&mut self, offset: usize) {
        self.select(word_at(&self.text, snap(&self.text, offset)));
    }

    // ponytail: each step holds the whole text, so 100 steps of 256 KB take
    // 26 MB. Store the changed ranges if a longer text is ever edited.
    fn snapshot(&self) -> Snapshot {
        Snapshot {
            text: self.text.clone(),
            anchor: self.anchor,
            head: self.head,
        }
    }

    fn remember(&mut self) {
        if self.undo.len() == HISTORY {
            self.undo.remove(0);
        }
        self.undo.push(self.snapshot());
        self.redo.clear();
    }

    fn splice(&mut self, range: Range<usize>, new: &str) {
        self.text.replace_range(range.clone(), new);
        self.head = range.start + new.len();
        self.anchor = self.head;
    }

    /// Puts typed or pasted text in `range`, or in place of the composed text or
    /// the selection.
    pub fn replace(&mut self, range: Option<Range<usize>>, new: &str) {
        let new = self.clean(new);
        let range = range
            .or_else(|| self.marked.clone())
            .unwrap_or_else(|| self.selection());
        if range.is_empty() && new.is_empty() {
            self.marked = None;
            return;
        }
        let typing = range.is_empty() && new.chars().count() == 1 && new != " " && new != "\n";
        // A composition is one step, and so is a run of typed characters.
        if self.marked.take().is_none() && !(typing && self.typed == Some(range.start)) {
            self.remember();
        }
        self.splice(range, &new);
        self.typed = typing.then_some(self.head);
    }

    /// Shows the text that an input method composes. `selected` counts UTF-16
    /// units from the start of `new`.
    pub fn compose(
        &mut self,
        range: Option<Range<usize>>,
        new: &str,
        selected: Option<Range<usize>>,
    ) {
        let range = range
            .or_else(|| self.marked.clone())
            .unwrap_or_else(|| self.selection());
        if self.marked.is_none() {
            self.remember();
        }
        let new = &self.clean(new);
        let start = range.start;
        self.splice(range, new);
        self.marked = (!new.is_empty()).then(|| start..start + new.len());
        if let Some(selected) = selected {
            let byte = |units| start + from_utf16(new, units);
            self.anchor = byte(selected.start);
            self.head = byte(selected.end);
        }
        self.typed = None;
    }

    pub fn unmark(&mut self) {
        self.marked = None;
    }

    /// Removes the selection, or the text from the caret to where `motion` ends.
    pub fn delete(&mut self, motion: Motion) {
        let mut range = self.selection();
        if range.is_empty() {
            let target = self.target(motion);
            range = self.head.min(target)..self.head.max(target);
        }
        if !range.is_empty() {
            self.replace(Some(range), "");
        }
    }

    fn step(&mut self, back: bool) {
        let (from, to) = if back {
            (&mut self.undo, &mut self.redo)
        } else {
            (&mut self.redo, &mut self.undo)
        };
        let Some(next) = from.pop() else { return };
        to.push(Snapshot {
            text: std::mem::replace(&mut self.text, next.text),
            anchor: std::mem::replace(&mut self.anchor, next.anchor),
            head: std::mem::replace(&mut self.head, next.head),
        });
        self.marked = None;
        self.typed = None;
    }

    pub fn can_undo(&self) -> bool {
        !self.undo.is_empty()
    }

    pub fn can_redo(&self) -> bool {
        !self.redo.is_empty()
    }

    pub fn undo(&mut self) {
        self.step(true);
    }

    pub fn redo(&mut self) {
        self.step(false);
    }
}

/// A field has one line, and GPUI cannot shape a line break. Breaks and tabs
/// become spaces, and other control characters go.
fn one_line(text: &str) -> String {
    text.replace("\r\n", " ")
        .chars()
        .map(|c| match c {
            '\n' | '\r' | '\t' | '\u{2028}' | '\u{2029}' => ' ',
            c => c,
        })
        .filter(|c| !c.is_control())
        .collect()
}

/// Every kind of line break becomes `\n`. Tabs stay, and other control
/// characters go.
fn lines(text: &str) -> String {
    text.replace("\r\n", "\n")
        .chars()
        .map(|c| match c {
            '\r' | '\u{2028}' | '\u{2029}' => '\n',
            c => c,
        })
        .filter(|&c| !c.is_control() || c == '\n' || c == '\t')
        .collect()
}

/// The byte offset of a UTF-16 offset, which the platform input methods use.
pub fn from_utf16(text: &str, units: usize) -> usize {
    let mut seen = 0;
    text.char_indices()
        .find(|(_, c)| {
            let inside = seen >= units;
            seen += c.len_utf16();
            inside
        })
        .map_or(text.len(), |(i, _)| i)
}

pub fn to_utf16(text: &str, offset: usize) -> usize {
    // An input method can point inside a cluster that it composes.
    text[..text.floor_char_boundary(offset)]
        .encode_utf16()
        .count()
}

#[cfg(test)]
mod tests {
    use super::*;

    fn typed(text: &str) -> Editor {
        let mut editor = Editor::default();
        for c in text.chars() {
            editor.replace(None, &c.to_string());
        }
        editor
    }

    #[test]
    fn moves_and_deletes_by_character_and_word() {
        let mut editor = typed("one two");
        editor.motion(Motion::WordLeft, false);
        assert_eq!(editor.head(), 4);
        editor.motion(Motion::Left, true);
        assert_eq!((editor.selected(), editor.reversed()), (" ", true));
        editor.motion(Motion::Right, false);
        assert_eq!((editor.head(), editor.selected()), (4, ""));
        editor.motion(Motion::End, false);
        editor.delete(Motion::WordLeft);
        assert_eq!(editor.text(), "one ");
        editor.motion(Motion::Start, false);
        editor.delete(Motion::Right);
        editor.delete(Motion::Left);
        assert_eq!(editor.text(), "ne ");
    }

    #[test]
    fn undo_takes_a_typed_word_at_once() {
        let mut editor = typed("one two");
        editor.undo();
        assert_eq!(editor.text(), "one ");
        editor.undo();
        assert_eq!(editor.text(), "one");
        editor.undo();
        assert_eq!(editor.text(), "");
        editor.redo();
        assert_eq!(editor.text(), "one");
        editor.replace(None, "!");
        editor.redo();
        assert_eq!(editor.text(), "one!");
    }

    #[test]
    fn a_paste_stays_on_one_line() {
        let mut editor = Editor::default();
        editor.replace(None, "a\r\nb\nc\rd\u{2028}e\u{2029}f\u{7}");
        assert_eq!(editor.text(), "a b c d e f");
        editor.set_value("from\nthe owner");
        assert_eq!(editor.text(), "from the owner");
    }

    #[test]
    fn a_multiline_text_keeps_its_breaks() {
        let mut editor = Editor::multiline();
        editor.replace(None, "a\r\nb\rc\u{2028}\td\u{7}");
        assert_eq!(editor.text(), "a\nb\nc\n\td");
        editor.set_value("one\ntwo");
        editor.replace(None, "\r\n");
        assert_eq!(editor.text(), "one\ntwo\n");
        editor.compose(None, "x\ny", None);
        editor.replace(None, "z");
        assert_eq!(editor.text(), "one\ntwo\nz");
    }

    #[test]
    fn a_new_line_is_its_own_step() {
        let mut editor = Editor::multiline();
        for text in ["a", "b", "\n", "c"] {
            editor.replace(None, text);
        }
        editor.undo();
        assert_eq!(editor.text(), "ab\n");
        editor.undo();
        assert_eq!(editor.text(), "ab");
        editor.undo();
        assert_eq!(editor.text(), "");
    }

    #[test]
    fn a_composition_is_one_step_and_counts_utf16() {
        let mut editor = typed("😀");
        assert_eq!(to_utf16(editor.text(), 4), 2);
        assert_eq!(from_utf16(editor.text(), 2), 4);
        editor.compose(None, "ni", Some(2..2));
        editor.compose(None, "に", Some(1..1));
        assert_eq!((editor.marked(), editor.head()), (Some(4..7), 7));
        editor.replace(None, "日");
        assert_eq!((editor.text(), editor.marked()), ("😀日", None));
        editor.undo();
        assert_eq!(editor.text(), "😀");
    }

    #[test]
    fn a_value_from_the_owner_keeps_the_caret_only_when_it_is_the_same() {
        let mut editor = typed("abc");
        editor.motion(Motion::Left, false);
        editor.set_value("abc");
        assert_eq!(editor.head(), 2);
        editor.set_value("other");
        editor.undo();
        assert_eq!((editor.text(), editor.head()), ("other", 5));
    }
}
