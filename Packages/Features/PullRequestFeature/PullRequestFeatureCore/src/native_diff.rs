//! Trial: the rows of one unified text patch, kept as ranges into the patch text.
//! `PLAN-gpui-redesign.md` records the trial. Normal builds do not compile this module.

mod words;

pub use words::changed_words;

use std::{ops::Range, sync::Arc};

pub const LINE_HEIGHT: f32 = 20.;
pub const SEPARATOR_HEIGHT: f32 = 32.;
/// The space around a separator and below the last line.
pub const GAP: f32 = 8.;
/// The web view does not compare or colour longer lines.
pub const MAX_STYLED_LINE: usize = 1_000;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum RowKind {
    Context,
    Deletion,
    Addition,
    /// "No newline at end of file" for the line above.
    NoNewline,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Row {
    pub kind: RowKind,
    /// The old line number of a deletion, and the new line number of any other row.
    pub number: u32,
    start: u32,
    end: u32,
}

#[derive(Clone, Debug, PartialEq)]
pub struct Hunk {
    pub rows: Range<usize>,
    /// Unmodified lines between the previous hunk and this one.
    pub skipped: u32,
    /// The top of the first row, below the separator.
    pub top: f32,
    /// The old number of the first row.
    old: u32,
}

#[derive(Debug)]
pub struct FileDiff {
    text: Arc<str>,
    pub rows: Vec<Row>,
    pub hunks: Vec<Hunk>,
    pub height: f32,
    /// An upper bound for the columns of the widest line, with tabs of two columns.
    pub columns: usize,
    pub largest_number: u32,
}

impl FileDiff {
    /// Reads the hunks of a GitHub file patch. Returns `None` for text that is not a valid patch.
    pub fn parse(text: &str) -> Option<Self> {
        u32::try_from(text.len()).ok()?;
        let mut diff = Self {
            text: text.into(),
            rows: Vec::with_capacity(text.len() / 32),
            hunks: Vec::new(),
            height: 0.,
            columns: 0,
            largest_number: 0,
        };
        let (mut old, mut new, mut old_left, mut new_left) = (0, 0, 0, 0);
        let mut offset = 0;
        for line in text.split('\n') {
            let start = offset;
            offset += line.len() + 1;
            if old_left == 0 && new_left == 0 && line.starts_with("@@ ") {
                let (old_range, new_range) = header(line)?;
                let first = new_range.0 + u32::from(new_range.1 == 0);
                let skipped = first.saturating_sub(new.max(1));
                diff.begin_hunk(skipped, old_range.0);
                (old, old_left) = old_range;
                // An empty side names the line before the hunk.
                (new, new_left) = (first, new_range.1);
                continue;
            }
            let (kind, number) = match line.as_bytes().first() {
                Some(b'\\') => (RowKind::NoNewline, 0),
                Some(b'-') if old_left > 0 => (RowKind::Deletion, take(&mut old, &mut old_left)),
                Some(b'+') if new_left > 0 => (RowKind::Addition, take(&mut new, &mut new_left)),
                Some(b' ') | None if old_left > 0 && new_left > 0 => {
                    take(&mut old, &mut old_left);
                    (RowKind::Context, take(&mut new, &mut new_left))
                }
                // A trailing line break ends the patch.
                None if offset > text.len() => break,
                _ => return None,
            };
            let hunk = diff.hunks.last_mut()?;
            let content = line.strip_suffix('\r').unwrap_or(line);
            // The first byte is the ASCII marker.
            let content_start = start + usize::from(!content.is_empty());
            diff.rows.push(Row {
                kind,
                number,
                start: content_start as u32,
                end: (start + content.len()) as u32,
            });
            hunk.rows.end = diff.rows.len();
            diff.height += LINE_HEIGHT;
            if content.len() * 2 > diff.columns {
                let tabs = content.bytes().filter(|byte| *byte == b'\t').count();
                diff.columns = diff.columns.max(content.len() + tabs);
            }
            diff.largest_number = diff.largest_number.max(number);
        }
        if diff.hunks.is_empty() || old_left != 0 || new_left != 0 {
            return None;
        }
        diff.height += GAP;
        diff.rows.shrink_to_fit();
        Some(diff)
    }

    fn begin_hunk(&mut self, skipped: u32, old: u32) {
        if skipped > 0 {
            // The first separator touches the file header.
            self.height += SEPARATOR_HEIGHT + GAP * if self.hunks.is_empty() { 1. } else { 2. };
        }
        self.hunks.push(Hunk {
            rows: self.rows.len()..self.rows.len(),
            skipped,
            top: self.height,
            old,
        });
    }

    pub fn line(&self, row: Row) -> &str {
        &self.text[row.start as usize..row.end as usize]
    }

    /// The hunks that touch a vertical range of the file body.
    pub fn hunks_in(&self, top: f32, bottom: f32) -> Range<usize> {
        let first = self
            .hunks
            .partition_point(|hunk| hunk.top + hunk.rows.len() as f32 * LINE_HEIGHT <= top);
        let end = self
            .hunks
            .partition_point(|hunk| hunk.top - SEPARATOR_HEIGHT - GAP < bottom);
        first..end.max(first)
    }

    /// The bottom of the row with a line number of the old or the new file.
    pub fn below_line(&self, left: bool, line: u32) -> Option<f32> {
        self.hunks.iter().find_map(|hunk| {
            let mut old = hunk.old;
            let row = self.rows[hunk.rows.clone()].iter().position(|row| {
                let number = match row.kind {
                    RowKind::NoNewline => return false,
                    RowKind::Addition => (!left).then_some(row.number),
                    RowKind::Deletion | RowKind::Context if left => Some(old),
                    RowKind::Context => Some(row.number),
                    RowKind::Deletion => None,
                };
                old += u32::from(row.kind != RowKind::Addition);
                number == Some(line)
            })?;
            Some(hunk.top + (row + 1) as f32 * LINE_HEIGHT)
        })
    }

    /// The rows of one hunk that touch a vertical range of the file body.
    pub fn rows_in(&self, hunk: &Hunk, top: f32, bottom: f32) -> Range<usize> {
        let count = hunk.rows.len();
        let first = (((top - hunk.top) / LINE_HEIGHT).floor().max(0.) as usize).min(count);
        let end = (((bottom - hunk.top) / LINE_HEIGHT).ceil().max(0.) as usize).min(count);
        hunk.rows.start + first..hunk.rows.start + end.max(first)
    }

    /// Edited line pairs of one hunk. The first deletion belongs to the first addition of a block.
    pub fn edited_pairs(&self, hunk: &Hunk) -> Vec<(usize, usize)> {
        let (mut deletions, mut additions, mut pairs) = (Vec::new(), Vec::new(), Vec::new());
        let mut flush = |deletions: &mut Vec<usize>, additions: &mut Vec<usize>| {
            pairs.extend(deletions.drain(..).zip(additions.drain(..)));
        };
        for index in hunk.rows.clone() {
            match self.rows[index].kind {
                RowKind::Deletion => {
                    if !additions.is_empty() {
                        flush(&mut deletions, &mut additions);
                    }
                    deletions.push(index);
                }
                RowKind::Addition => additions.push(index),
                RowKind::Context => flush(&mut deletions, &mut additions),
                RowKind::NoNewline => {}
            }
        }
        flush(&mut deletions, &mut additions);
        pairs
    }
}

fn take(number: &mut u32, left: &mut u32) -> u32 {
    let current = *number;
    *number = number.saturating_add(1);
    *left -= 1;
    current
}

type Side = (u32, u32);

/// Reads `@@ -old,count +new,count @@`. An omitted count is one.
fn header(line: &str) -> Option<(Side, Side)> {
    let (ranges, _) = line.strip_prefix("@@ -")?.split_once(" @@")?;
    let (old, new) = ranges.split_once(" +")?;
    let side = |text: &str| -> Option<Side> {
        let (start, count) = text.split_once(',').unwrap_or((text, "1"));
        Some((start.parse().ok()?, count.parse().ok()?))
    };
    Some((side(old)?, side(new)?))
}

#[cfg(test)]
mod tests;
