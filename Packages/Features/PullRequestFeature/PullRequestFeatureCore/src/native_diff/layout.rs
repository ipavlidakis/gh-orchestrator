//! Where the rows of a diff are drawn: below each other, or with the old file beside the new one.
use super::{FileDiff, GAP, LINE_HEIGHT, RowKind, SEPARATOR_HEIGHT};
use crate::review::Side;
use std::ops::Range;

/// The old and the new row of a drawn line.
type Pair = [Option<usize>; 2];

/// The drawn lines of one hunk.
#[derive(Clone, Debug, PartialEq)]
pub struct Band {
    pub lines: Range<usize>,
    /// The top of the first line, below the separator.
    pub top: f32,
}

#[derive(Debug)]
pub struct Layout {
    /// The rows of each line, if the sides are beside each other.
    pairs: Option<Vec<Pair>>,
    /// One band for each hunk.
    pub bands: Vec<Band>,
    /// The top of the separator below the last hunk.
    pub trailing: Option<f32>,
    pub height: f32,
}

impl Layout {
    pub fn new(diff: &FileDiff, split: bool) -> Self {
        let mut pairs = split.then(Vec::new);
        let (mut bands, mut height) = (Vec::with_capacity(diff.hunks.len()), 0.);
        for (index, hunk) in diff.hunks.iter().enumerate() {
            if hunk.skipped > 0 {
                // The first separator touches the file header.
                height += SEPARATOR_HEIGHT + GAP * if index == 0 { 1. } else { 2. };
            }
            let lines = match &mut pairs {
                None => hunk.rows.clone(),
                Some(pairs) => {
                    let start = pairs.len();
                    pair(diff, hunk.rows.clone(), pairs);
                    start..pairs.len()
                }
            };
            let top = height;
            height += lines.len() as f32 * LINE_HEIGHT;
            bands.push(Band { lines, top });
        }
        let trailing = (diff.hidden_below > 0).then(|| {
            let top = height + GAP;
            height = top + SEPARATOR_HEIGHT;
            top
        });
        Self {
            pairs,
            bands,
            trailing,
            height: height + GAP,
        }
    }

    pub fn is_split(&self) -> bool {
        self.pairs.is_some()
    }

    /// The row in each column of a line. One column has only the first one.
    pub fn cells(&self, line: usize) -> Pair {
        self.pairs
            .as_ref()
            .map_or([Some(line), None], |pairs| pairs[line])
    }

    /// The side and the number of a line in a column, as GitHub addresses it.
    pub fn address(&self, diff: &FileDiff, line: usize, column: usize) -> Option<(Side, u32)> {
        let row = diff.rows[self.cells(line)[column]?];
        let side = match row.kind {
            RowKind::NoNewline => return None,
            RowKind::Deletion => Side::Left,
            RowKind::Context if self.is_split() && column == 0 => Side::Left,
            RowKind::Context | RowKind::Addition => Side::Right,
        };
        Some((side, row.number(side)))
    }

    /// The bands that touch a vertical range of the file body, with their separators.
    pub fn bands_in(&self, top: f32, bottom: f32) -> Range<usize> {
        let first = self
            .bands
            .partition_point(|band| band.top + band.lines.len() as f32 * LINE_HEIGHT <= top);
        let end = self
            .bands
            .partition_point(|band| band.top - SEPARATOR_HEIGHT - GAP < bottom);
        first..end.max(first)
    }

    /// The lines of one band that touch a vertical range of the file body.
    pub fn lines_in(band: &Band, top: f32, bottom: f32) -> Range<usize> {
        let count = band.lines.len();
        let first = (((top - band.top) / LINE_HEIGHT).floor().max(0.) as usize).min(count);
        let end = (((bottom - band.top) / LINE_HEIGHT).ceil().max(0.) as usize).min(count);
        band.lines.start + first..band.lines.start + end.max(first)
    }

    /// The line at a vertical position, or nothing between two hunks.
    pub fn line_at(&self, y: f32) -> Option<usize> {
        let band = &self.bands[self.bands_in(y, y).next()?];
        (y >= band.top).then(|| Self::lines_in(band, y, y + 1.).next())?
    }

    /// The line at or above a vertical position, or the first line.
    pub fn nearest(&self, y: f32) -> usize {
        let after = self.bands.partition_point(|band| band.top <= y);
        let band = &self.bands[after.saturating_sub(1)];
        let line = ((y - band.top) / LINE_HEIGHT).max(0.) as usize;
        (band.lines.start + line).min(band.lines.end.saturating_sub(1))
    }

    pub fn top(&self, line: usize) -> f32 {
        let band = self
            .bands
            .partition_point(|band| band.lines.end <= line)
            .min(self.bands.len() - 1);
        let band = &self.bands[band];
        band.top + (line - band.lines.start) as f32 * LINE_HEIGHT
    }

    /// The line with a number of the old or the new file.
    pub fn line_of(&self, diff: &FileDiff, side: Side, number: u32) -> Option<usize> {
        let excluded = match side {
            Side::Left => RowKind::Addition,
            Side::Right => RowKind::Deletion,
        };
        let (row, band) = diff
            .hunks
            .iter()
            .zip(&self.bands)
            .find_map(|(hunk, band)| {
                let rows = &diff.rows[hunk.rows.clone()];
                // The last row with a number shows quickly that a hunk is above the line.
                let last = rows.iter().rev().map(|row| row.number(side));
                if last.into_iter().find(|last| *last > 0)? < number {
                    return None;
                }
                let row = rows.iter().position(|row| {
                    row.kind != RowKind::NoNewline
                        && row.kind != excluded
                        && row.number(side) == number
                })?;
                Some((hunk.rows.start + row, band))
            })?;
        let column = usize::from(side == Side::Right);
        match self.pairs {
            None => Some(row),
            Some(_) => band
                .lines
                .clone()
                .find(|line| self.cells(*line)[column] == Some(row)),
        }
    }
}

/// Puts the first deletion of a block beside its first addition. An unchanged row is on both sides.
fn pair(diff: &FileDiff, rows: Range<usize>, pairs: &mut Vec<Pair>) {
    let (mut old, mut new): (Vec<usize>, Vec<usize>) = (Vec::new(), Vec::new());
    let flush = |old: &mut Vec<usize>, new: &mut Vec<usize>, pairs: &mut Vec<Pair>| {
        let length = old.len().max(new.len());
        pairs.extend((0..length).map(|index| [old.get(index).copied(), new.get(index).copied()]));
        old.clear();
        new.clear();
    };
    let mut last = RowKind::Context;
    for index in rows {
        let kind = diff.rows[index].kind;
        // The marker of a missing line break belongs to the row above it.
        let place = if kind == RowKind::NoNewline {
            last
        } else {
            kind
        };
        match place {
            RowKind::Deletion => {
                if !new.is_empty() && kind == RowKind::Deletion {
                    flush(&mut old, &mut new, pairs);
                }
                old.push(index);
            }
            RowKind::Addition => new.push(index),
            RowKind::Context | RowKind::NoNewline => {
                flush(&mut old, &mut new, pairs);
                pairs.push([Some(index), Some(index)]);
            }
        }
        last = place;
    }
    flush(&mut old, &mut new, pairs);
}
