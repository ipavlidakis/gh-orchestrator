//! Where the rows of a diff are drawn: below each other, or with the old file beside the new one.
use super::{FileDiff, GAP, LINE_HEIGHT, RowKind, SEPARATOR_HEIGHT, wrap::visual_lines};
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
    /// The columns at which lines break, and the visual lines above each line. Absent if each
    /// line is one visual line.
    wrap: Option<(usize, Vec<u32>)>,
}

impl Layout {
    pub fn new(diff: &FileDiff, split: bool) -> Self {
        Self::with(diff, split, None)
    }

    /// `wrap` is the number of columns of code that a column of the view shows.
    /// ponytail: with `wrap`, each call reads each line. That is about 0.1 s for 100,000 lines of
    /// 200 characters on each change of the columns. Keep the counts per width if that occurs.
    pub fn with(diff: &FileDiff, split: bool, wrap: Option<usize>) -> Self {
        let mut wrap = wrap.map(|width| (width, vec![0_u32]));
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
            let mut visual = lines.len();
            if let Some((width, starts)) = &mut wrap {
                let above = starts[lines.start];
                for line in lines.clone() {
                    let cells = match &pairs {
                        None => [Some(line), None],
                        Some(pairs) => pairs[line],
                    };
                    let count = cells
                        .into_iter()
                        .flatten()
                        .map(|row| visual_lines(diff.line(diff.rows[row]), *width))
                        .max()
                        .unwrap_or(1);
                    starts.push(starts[line].saturating_add(count as u32));
                }
                visual = (starts[lines.end] - above) as usize;
            }
            height += visual as f32 * LINE_HEIGHT;
            bands.push(Band { lines, top });
        }
        let trailing = diff.trailing.map(|_| {
            let top = height + GAP;
            height = top + SEPARATOR_HEIGHT;
            top
        });
        Self {
            pairs,
            bands,
            trailing,
            height: height + GAP,
            wrap,
        }
    }

    /// The columns at which lines break.
    pub fn wrap(&self) -> Option<usize> {
        self.wrap.as_ref().map(|(width, _)| *width)
    }

    /// The visual lines above a line, or above the end of the last line.
    fn visual(&self, line: usize) -> usize {
        self.wrap
            .as_ref()
            .map_or(line, |(_, starts)| starts[line] as usize)
    }

    pub fn line_height(&self, line: usize) -> f32 {
        (self.visual(line + 1) - self.visual(line)) as f32 * LINE_HEIGHT
    }

    /// The visual line of a line at a vertical position of the file body.
    pub fn part_at(&self, line: usize, y: f32) -> usize {
        let part = ((y - self.top(line)) / LINE_HEIGHT).max(0.) as usize;
        part.min(self.visual(line + 1) - self.visual(line) - 1)
    }

    fn bottom(&self, band: &Band) -> f32 {
        let count = self.visual(band.lines.end) - self.visual(band.lines.start);
        band.top + count as f32 * LINE_HEIGHT
    }

    /// The number of lines of a band that start before a visual line of the band.
    fn starting_before(&self, band: &Band, visual: usize) -> usize {
        match &self.wrap {
            None => visual.min(band.lines.len()),
            Some((_, starts)) => {
                let above = starts[band.lines.start] as usize;
                starts[band.lines.clone()]
                    .partition_point(|start| (*start as usize - above) < visual)
            }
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
        let first = self.bands.partition_point(|band| self.bottom(band) <= top);
        let end = self
            .bands
            .partition_point(|band| band.top - SEPARATOR_HEIGHT - GAP < bottom);
        first..end.max(first)
    }

    /// The lines of one band that touch a vertical range of the file body.
    pub fn lines_in(&self, band: &Band, top: f32, bottom: f32) -> Range<usize> {
        let count = self.visual(band.lines.end) - self.visual(band.lines.start);
        let visual = ((top - band.top) / LINE_HEIGHT).floor().max(0.) as usize;
        let first = match visual < count {
            // The line that has this visual line.
            true => self.starting_before(band, visual + 1).saturating_sub(1),
            false => band.lines.len(),
        };
        let end = ((bottom - band.top) / LINE_HEIGHT).ceil().max(0.) as usize;
        let end = self.starting_before(band, end);
        band.lines.start + first..band.lines.start + end.max(first)
    }

    /// The line at a vertical position, or nothing between two hunks.
    pub fn line_at(&self, y: f32) -> Option<usize> {
        let band = &self.bands[self.bands_in(y, y).next()?];
        (y >= band.top).then(|| self.lines_in(band, y, y + 1.).next())?
    }

    /// The line at or above a vertical position, or the first line.
    pub fn nearest(&self, y: f32) -> usize {
        let after = self.bands.partition_point(|band| band.top <= y);
        let band = &self.bands[after.saturating_sub(1)];
        let visual = ((y - band.top) / LINE_HEIGHT).max(0.) as usize;
        let line = self.starting_before(band, visual + 1).saturating_sub(1);
        (band.lines.start + line).min(band.lines.end.saturating_sub(1))
    }

    pub fn top(&self, line: usize) -> f32 {
        let band = self
            .bands
            .partition_point(|band| band.lines.end <= line)
            .min(self.bands.len() - 1);
        let band = &self.bands[band];
        band.top + (self.visual(line) - self.visual(band.lines.start)) as f32 * LINE_HEIGHT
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
