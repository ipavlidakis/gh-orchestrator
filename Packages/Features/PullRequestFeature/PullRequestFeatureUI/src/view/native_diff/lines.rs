//! Selects lines for a comment. The numbers select, and the button beside the pointer comments.
use super::{Body, NativeDiff, headers::header_button, pointer::Hit};
use crate::commands::commands;
use gh_design_system::{Palette, tooltip, typography};
use gpui::{
    Bounds, IntoElement, Pixels, Point, SharedString, black, point, prelude::*, px, size, white,
};
use pull_request_feature_core::{
    native_diff::{FileDiff, LINE_HEIGHT, Layout},
    review::{Selection, Side},
};
use std::ops::Range;

/// The size of the comment button.
const BUTTON: f32 = 24.;

/// The side and the number of a line.
pub(super) type Address = (Side, u32);

#[derive(Clone, Debug, PartialEq)]
pub(super) struct Selected {
    pub path: SharedString,
    /// The line that stays when the pointer moves, and the other end.
    anchor: Address,
    pub head: Address,
}

impl Selected {
    pub fn new(path: SharedString, [anchor, head]: [Address; 2]) -> Self {
        Self { path, anchor, head }
    }

    /// The drawn lines of the selection, and the columns that it covers.
    pub fn drawn(&self, diff: &FileDiff, layout: &Layout) -> Option<(Range<usize>, [bool; 2])> {
        let ends = [self.anchor, self.head];
        let [a, b] = ends.map(|(side, number)| layout.line_of(diff, side, number));
        let (a, b) = (a?, b?);
        let columns = [Side::Left, Side::Right]
            .map(|side| !layout.is_split() || ends.iter().any(|end| end.0 == side));
        Some((a.min(b)..a.max(b) + 1, columns))
    }

    /// The selection contains a line, and GitHub takes a comment on it. GitHub refuses a comment
    /// that has a line from outside the patch.
    fn takes_comment(&self, diff: &FileDiff, layout: &Layout, line: usize) -> bool {
        let in_patch = |line| {
            let mut rows = layout.cells(line).into_iter().flatten();
            rows.all(|row| !diff.is_inserted(diff.rows[row]))
        };
        self.drawn(diff, layout)
            .is_some_and(|(mut lines, _)| lines.contains(&line) && lines.all(in_patch))
    }

    /// The selection as GitHub reads it, from the first line to the last one.
    fn selection(&self, diff: &FileDiff, layout: &Layout) -> Selection {
        let mut ends = [self.anchor, self.head];
        ends.sort_by_key(|(side, number)| {
            (layout.line_of(diff, *side, *number), *side == Side::Right)
        });
        Selection {
            path: self.path.to_string(),
            start: ends[0].1,
            end: ends[1].1,
            start_side: ends[0].0,
            end_side: ends[1].0,
        }
    }

    /// The end that is farther from a line stays when a shift-click extends the selection.
    fn extend(&mut self, diff: &FileDiff, layout: &Layout, to: Address) {
        let line = |end: Address| layout.line_of(diff, end.0, end.1).unwrap_or(0);
        if line(self.head).abs_diff(line(to)) > line(self.anchor).abs_diff(line(to)) {
            self.anchor = self.head;
        }
        self.head = to;
    }
}

impl NativeDiff {
    /// Starts or extends a selection. Returns false if the press removed it.
    pub(super) fn press_number(&mut self, hit: Hit, shift: bool) -> bool {
        let (Some(address), Body::Diff(diff, layout)) =
            (self.address(hit), &self.files[hit.file].body)
        else {
            return false;
        };
        let path = &self.files[hit.file].path;
        if !self.is_current(path) {
            return false;
        }
        let current = self.lines.take().filter(|old| old.path == *path);
        self.lines = match current {
            Some(mut old) if shift => {
                old.extend(diff, layout, address);
                Some(old)
            }
            Some(old) if old.anchor == address && old.head == address => None,
            _ => Some(Selected::new(path.clone(), [address; 2])),
        };
        self.lines.is_some()
    }

    /// The left and the top edge of the comment button in the view.
    fn comment_button_place(&self) -> Option<(Hit, Point<f32>)> {
        let current = |hit: &Hit| self.is_current(&self.files[hit.file].path);
        let hit = self.pointer.hover.filter(|_| self.allows_comments);
        let hit = hit.filter(current)?;
        let Body::Diff(diff, layout) = &self.files[hit.file].body else {
            return None;
        };
        // GitHub takes a comment only on a line of the patch.
        let row = layout.cells(hit.line)[hit.column]?;
        if diff.is_inserted(diff.rows[row]) {
            return None;
        }
        let columns = self.columns(diff, layout);
        let top = self.line_y(hit.file, layout.top(hit.line)) as f32;
        let left = columns.x(hit.column) + columns.gutter - BUTTON / 2.;
        Some((hit, point(left, top - (BUTTON - LINE_HEIGHT) / 2.)))
    }

    pub(super) fn on_comment_button(&self, position: Point<Pixels>) -> bool {
        let position = position - self.bounds.origin;
        self.comment_button_place().is_some_and(|(_, place)| {
            let size = size(px(BUTTON), px(BUTTON));
            Bounds::new(place.map(px), size).contains(&position)
        })
    }

    /// Opens the comment sheet for the line, or for the selection that contains it.
    fn comment(&self, hit: Hit) -> Option<Selection> {
        let file = &self.files[hit.file];
        let Body::Diff(diff, layout) = &file.body else {
            return None;
        };
        let address = self.address(hit)?;
        let includes = |selected: &&Selected| {
            let one_side = selected.anchor.0 == selected.head.0;
            selected.path == file.path
                && (!one_side || selected.anchor.0 == address.0)
                && selected.takes_comment(diff, layout, hit.line)
        };
        let line = Selected::new(file.path.clone(), [address; 2]);
        let selected = self.lines.as_ref().filter(includes);
        Some(selected.unwrap_or(&line).selection(diff, layout))
    }

    /// The button that comments on the line under the pointer, and the file of the line.
    pub(super) fn comment_button(&self, p: Palette) -> Option<(usize, gpui::AnyElement)> {
        let (hit, place) = self.comment_button_place()?;
        let (side, number) = self.address(hit)?;
        let side = match side {
            Side::Left => "old",
            Side::Right => "new",
        };
        let name = SharedString::from(format!("Add comment on {side} line {number}"));
        let (viewer, selection) = (self.viewer, self.comment(hit)?);
        let Body::Diff(diff, _) = &self.files[hit.file].body else {
            return None;
        };
        let diff = diff.clone();
        let button = header_button("native-diff-comment", name.clone(), true, move |cx| {
            (commands(cx).line_comment)(viewer, selection.clone(), diff.text(), cx);
        })
        .size_full()
        .justify_center()
        .rounded(px(6.))
        .bg(match self.theme.dark {
            true => white().opacity(0.12),
            false => black().opacity(0.07),
        })
        .border_1()
        .border_color(p.accent.opacity(0.))
        .focus_visible(move |style| style.border_color(p.accent))
        .child(gh_design_system::label("+", typography::BODY, p.foreground));
        let button = gpui::div()
            .absolute()
            .left(px(place.x))
            .top(px(place.y))
            .size(px(BUTTON))
            .child(tooltip(button, name, p));
        Some((hit.file, button.into_any_element()))
    }

    /// The position in the view of a position in a file body without cards.
    pub(super) fn line_y(&self, file: usize, y: f32) -> f64 {
        let place = super::cards::Place::Line(f64::from(y));
        self.tops[file] + super::HEADER + self.files[file].position(&place) - self.scroll
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use Side::{Left, Right};
    use pull_request_feature_core::native_diff::{Gap, Reveals, Toward, reveal};

    #[test]
    fn a_selection_goes_from_the_first_line_to_the_last_one() {
        let diff = FileDiff::parse("@@ -1,3 +1,3 @@\n a\n-b\n+B\n c").unwrap();
        let mut selected = Selected {
            path: "a".into(),
            anchor: (Right, 3),
            head: (Left, 2),
        };
        for split in [false, true] {
            let layout = Layout::new(&diff, split);
            let value = selected.selection(&diff, &layout);
            let ends = (value.start_side, value.start, value.end_side, value.end);
            assert_eq!(ends, (Left, 2, Right, 3));
        }
        let layout = Layout::new(&diff, false);
        selected.extend(&diff, &layout, (Right, 1));
        assert_eq!((selected.anchor, selected.head), ((Right, 3), (Right, 1)));
        selected.extend(&diff, &layout, (Right, 2));
        assert_eq!((selected.anchor, selected.head), ((Right, 1), (Right, 2)));
        let split = Layout::new(&diff, true);
        let drawn = selected.drawn(&diff, &split);
        assert_eq!(drawn, Some((0..2, [false, true])));
    }

    #[test]
    fn a_comment_does_not_include_lines_from_outside_the_patch() {
        let base = FileDiff::parse("@@ -2,2 +2,2 @@\n b\n-c\n+C").unwrap();
        let mut reveals = Reveals::new();
        let above = Gap {
            index: 0,
            start: 1,
            size: 1,
        };
        reveal(&mut reveals, above, Toward::All);
        let diff = base.expanded(Some("a\nb\nC\n"), &reveals).unwrap();
        for split in [false, true] {
            let layout = Layout::new(&diff, split);
            let line = layout.line_of(&diff, Right, 3).unwrap();
            let takes = |start| {
                let selected = Selected::new("a".into(), [(Right, start), (Right, 3)]);
                selected.takes_comment(&diff, &layout, line)
            };
            assert_eq!([takes(1), takes(2)], [false, true]);
        }
    }
}
