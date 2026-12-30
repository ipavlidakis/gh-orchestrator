//! Where the drawn rows of a wrapped text are. A row is a part of a line that
//! fits the width. Positions are pixels from the top left of the whole text.

use gpui::{Pixels, Point, ShapedLine, WrappedLine, point, px};
use std::ops::Range;
use std::sync::Arc;

pub(super) struct Row {
    /// The bytes of the whole text that the row shows.
    pub start: usize,
    pub end: usize,
    /// The line of the text, and where the line starts.
    line: usize,
    base: usize,
    /// Where the row starts on the unwrapped line.
    x: Pixels,
}

#[derive(Default)]
pub(super) struct Rows {
    pub lines: Arc<Vec<WrappedLine>>,
    /// The first row of each line.
    pub first: Vec<usize>,
    pub rows: Vec<Row>,
    /// The placeholder takes the place of an empty text.
    pub placeholder: Option<ShapedLine>,
}

impl Rows {
    pub fn new(lines: Vec<WrappedLine>) -> Self {
        let (mut first, mut rows, mut base) = (Vec::new(), Vec::new(), 0);
        for (line, shaped) in lines.iter().enumerate() {
            first.push(rows.len());
            let mut start = 0;
            let breaks = shaped.wrap_boundaries.iter().map(|boundary| {
                let run = &shaped.unwrapped_layout.runs[boundary.run_ix];
                run.glyphs[boundary.glyph_ix].index
            });
            for end in breaks.chain([shaped.len()]) {
                rows.push(Row {
                    start: base + start,
                    end: base + end,
                    line,
                    base,
                    x: shaped.unwrapped_layout.x_for_index(start),
                });
                start = end;
            }
            base += shaped.len() + 1;
        }
        Self {
            lines: Arc::new(lines),
            first,
            rows,
            placeholder: None,
        }
    }

    /// The row of a position. Where a line wraps, one position ends a row and
    /// starts the next, and `upstream` says that it ends one.
    pub fn row(&self, index: usize, upstream: bool) -> usize {
        let row = self
            .rows
            .partition_point(|row| row.start <= index)
            .saturating_sub(1);
        match row.checked_sub(1) {
            Some(before)
                if upstream && self.rows[row].start == index && self.rows[before].end == index =>
            {
                before
            }
            _ => row,
        }
    }

    pub fn x(&self, row: usize, index: usize) -> Pixels {
        let row = &self.rows[row];
        let index = index.clamp(row.start, row.end);
        self.lines[row.line]
            .unwrapped_layout
            .x_for_index(index - row.base)
            - row.x
    }

    pub fn position(&self, index: usize, upstream: bool, height: Pixels) -> Point<Pixels> {
        if self.rows.is_empty() {
            return point(px(0.), px(0.));
        }
        let row = self.row(index, upstream);
        point(self.x(row, index), height * row as f32)
    }

    /// The position of a row closest to `x`, and whether it is the end of a
    /// wrapped row.
    pub fn index_in(&self, row: usize, x: Pixels) -> (usize, bool) {
        let Some(found) = self.rows.get(row) else {
            return (0, false);
        };
        let line = &self.lines[found.line].unwrapped_layout;
        let index = found.base + line.closest_index_for_x(x + found.x);
        let index = index.clamp(found.start, found.end);
        (index, index == found.end && self.wraps(row))
    }

    pub fn wraps(&self, row: usize) -> bool {
        self.rows
            .get(row + 1)
            .is_some_and(|next| next.start == self.rows[row].end)
    }

    /// The parts of a selection, one for each row that it covers, among `rows`.
    /// A part that goes on to the next line is a little wider.
    pub fn selected(
        &self,
        selection: Range<usize>,
        rows: Range<usize>,
    ) -> impl Iterator<Item = (usize, Pixels, Pixels)> {
        let rows = rows.start..rows.end.min(self.rows.len());
        rows.filter_map(move |row| {
            let found = &self.rows[row];
            if selection.end <= found.start || selection.start > found.end {
                return None;
            }
            let on = selection.end > found.end && !self.wraps(row);
            let from = self.x(row, selection.start);
            let to = self.x(row, selection.end) + if on { px(4.) } else { px(0.) };
            (to > from).then_some((row, from, to))
        })
    }
}
