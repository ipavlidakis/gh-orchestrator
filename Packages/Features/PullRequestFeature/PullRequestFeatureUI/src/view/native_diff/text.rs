//! Selects and copies the text of one file, in one column.
use super::{
    Body, NativeDiff,
    columns::{Columns, advance},
    line::{Display, parts},
    paint::shape,
    pointer::Hit,
};
use gh_design_system::family;
use gh_design_system::{Copy, SelectAll};
use gpui::{ClipboardItem, Context, SharedString, Window, font, px};
use pull_request_feature_core::native_diff::{FileDiff, Layout, RowKind};
use std::ops::Range;

/// A drawn line and a byte in its text.
pub(super) type Caret = (usize, usize);

#[derive(Clone, Debug, PartialEq)]
pub(super) struct Text {
    pub path: SharedString,
    pub column: usize,
    /// The part that stays when the pointer moves: a position, a word, or a line.
    anchor: Range<Caret>,
    pub head: Caret,
}

impl Text {
    fn range(&self) -> Range<Caret> {
        self.anchor.start.min(self.head)..self.anchor.end.max(self.head)
    }

    /// The selected bytes of a line, and whether the selection continues on the next line.
    pub fn in_line(&self, line: usize, length: usize) -> Option<(Range<usize>, bool)> {
        let Range { start, end } = self.range();
        if start == end || !(start.0..=end.0).contains(&line) {
            return None;
        }
        let from = if line == start.0 { start.1 } else { 0 };
        let (to, more) = match line == end.0 {
            true => (end.1, false),
            false => (length, true),
        };
        Some((from.min(length)..to.min(length), more))
    }

    fn copied(&self, diff: &FileDiff, layout: &Layout) -> Option<String> {
        let Range { start, end } = self.range();
        let lines = (start.0..=end.0).filter_map(|line| {
            let row = diff.rows[layout.cells(line)[self.column]?];
            // The marker for a missing line break is not a part of the file.
            if row.kind == RowKind::NoNewline {
                return None;
            }
            let text = diff.line(row);
            let (range, _) = self.in_line(line, text.len())?;
            Some(&text[range])
        });
        let text = lines.collect::<Vec<_>>().join("\n");
        (!text.is_empty()).then_some(text)
    }
}

/// The word, the space, or the sign at a byte.
pub(in crate::view) fn word(text: &str, at: usize) -> Range<usize> {
    let kind = |character: char| match character {
        _ if character.is_alphanumeric() || character == '_' => 0,
        _ if character.is_whitespace() => 1,
        _ => 2,
    };
    // The end of a line belongs to its last character.
    let last = text.chars().next_back().map_or(0, char::len_utf8);
    let at = at.min(text.len() - last);
    let Some(found) = text[at..].chars().next() else {
        return 0..0;
    };
    let same = |other: &char| kind(found) < 2 && kind(*other) == kind(found);
    let length = |characters: &mut dyn Iterator<Item = char>| -> usize {
        characters.take_while(same).map(char::len_utf8).sum()
    };
    let before = length(&mut text[..at].chars().rev());
    let after = length(&mut text[at..].chars()).max(found.len_utf8());
    at - before..at + after
}

impl NativeDiff {
    /// The byte that is nearest to a position in a line.
    pub(super) fn caret(&self, hit: Hit, window: &Window) -> Caret {
        let file = &self.files[hit.file];
        let Body::Diff(diff, layout) = &file.body else {
            return (hit.line, 0);
        };
        let Some(row) = layout.cells(hit.line)[hit.column] else {
            return (hit.line, 0);
        };
        let columns = self.columns(diff, layout);
        let left = self.parsed[&file.path].left;
        let text = diff.line(diff.rows[row]);
        let display = match layout.wrap() {
            None => Display::new(text, visible(&columns, left)),
            Some(width) => match parts(text, width).into_iter().nth(hit.part) {
                Some((_, display)) => display,
                // Below the end of the shorter side of a pair.
                None => return (hit.line, text.len()),
            },
        };
        let x = hit.x - columns.gutter - advance() + left - display.column as f32 * advance();
        let runs = [(display.text.len(), self.theme.text)];
        let line = shape(
            display.text.clone(),
            &runs,
            &font(family::monospace()),
            window,
        );
        let at = line.closest_index_for_x(px(x.max(0.)));
        (hit.line, display.source(at))
    }

    pub(super) fn press_text(&mut self, hit: Hit, caret: Caret, clicks: usize, shift: bool) {
        let file = &self.files[hit.file];
        let Body::Diff(diff, layout) = &file.body else {
            return;
        };
        if shift
            && let Some(mut old) = self.text.take()
            && old.path == file.path
            && old.column == hit.column
        {
            old.head = caret;
            self.text = Some(old);
            return;
        }
        let row = layout.cells(hit.line)[hit.column];
        let text = row.map_or("", |row| diff.line(diff.rows[row]));
        let bytes = match clicks {
            0 | 1 => caret.1..caret.1,
            2 => word(text, caret.1),
            _ => 0..text.len(),
        };
        self.text = Some(Text {
            path: file.path.clone(),
            column: hit.column,
            anchor: (hit.line, bytes.start)..(hit.line, bytes.end),
            head: caret,
        });
    }

    pub(super) fn copy(&mut self, _: &Copy, _: &mut Window, cx: &mut Context<Self>) {
        if let Some(text) = &self.text
            && let Some(file) = self.file(&text.path)
            && let Body::Diff(diff, layout) = &self.files[file].body
            && let Some(copied) = text.copied(diff, layout)
        {
            cx.write_to_clipboard(ClipboardItem::new_string(copied));
        }
    }

    /// Selects the file with the selection, or the file at the top of the view.
    pub(super) fn select_all(&mut self, _: &SelectAll, _: &mut Window, cx: &mut Context<Self>) {
        let current = self.text.as_ref().and_then(|text| self.file(&text.path));
        let Some(file) = current.or(self.file_at(self.scroll)) else {
            return;
        };
        let Body::Diff(_, layout) = &self.files[file].body else {
            return;
        };
        let last = layout
            .bands
            .last()
            .map_or(0, |band| band.lines.end.saturating_sub(1));
        let new = usize::from(layout.is_split());
        let mut column = self.text.as_ref().map_or(new, |text| text.column);
        // An added or a deleted file has lines in one column only.
        if (0..=last).all(|line| layout.cells(line)[column].is_none()) {
            column = new - column;
        }
        self.text = Some(Text {
            path: self.files[file].path.clone(),
            column,
            anchor: (0, 0)..(0, 0),
            head: (last, usize::MAX),
        });
        cx.notify();
    }
}

/// The text columns that a file column shows.
pub(super) fn visible(columns: &Columns, left: f32) -> Range<usize> {
    let first = (left / advance()) as usize;
    first..first + ((columns.width - columns.gutter) / advance()) as usize + 2
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_selection_copies_the_lines_of_its_column() {
        let patch = "@@ -1,2 +1,3 @@\n one\n-two\n+zwei é\n+drei\n\\ No newline at end of file";
        let diff = FileDiff::parse(patch).unwrap();
        let text = |column, anchor: Range<Caret>, head| Text {
            path: "a".into(),
            column,
            anchor,
            head,
        };
        let copy = |text: &Text, split| text.copied(&diff, &Layout::new(&diff, split));
        let all = text(0, (0, 1)..(0, 1), (4, 99));
        assert_eq!(copy(&all, false).unwrap(), "ne\ntwo\nzwei é\ndrei");
        let backwards = text(1, (2, 2)..(2, 2), (0, 3));
        assert_eq!(copy(&backwards, true).unwrap(), "\nzwei é\ndr");
        assert_eq!(copy(&text(0, (1, 1)..(1, 1), (1, 1)), false), None);
        assert_eq!(all.in_line(1, 3), Some((0..3, true)));
    }

    #[test]
    fn a_double_click_selects_a_word() {
        let text = "let é_1 = a.b;";
        for (at, found) in [
            (0, "let"),
            (6, "é_1"),
            (4, "é_1"),
            (8, " "),
            (9, "="),
            (15, ";"),
        ] {
            assert_eq!(&text[word(text, at.min(text.len()))], found, "{at}");
        }
        assert_eq!(word("", 0), 0..0);
    }
}
