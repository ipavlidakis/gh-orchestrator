//! The rows of one unified text patch, kept as ranges into the patch text.

mod expand;
mod layout;
mod whitespace;
mod words;
mod wrap;

pub use expand::{EXPAND_LINES, Gap, Reveals, Toward, reveal};
pub use layout::{Band, Layout};
pub use words::changed_words;
pub use wrap::{TAB, wrap_points};

use crate::review::Side;
use std::{ops::Range, sync::Arc};

pub const LINE_HEIGHT: f32 = 20.;
pub const SEPARATOR_HEIGHT: f32 = 32.;
/// The space around a separator and below the last line.
pub const GAP: f32 = 8.;
/// Longer lines have no word comparison and no colours.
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
    /// The numbers in the old and the new file. The number of the other side of a change is zero.
    old: u32,
    new: u32,
    start: u32,
    end: u32,
}

impl Row {
    pub fn number(&self, side: Side) -> u32 {
        match side {
            Side::Left => self.old,
            Side::Right => self.new,
        }
    }
}

#[derive(Clone, Debug, PartialEq)]
pub struct Hunk {
    pub rows: Range<usize>,
    /// Unmodified lines between the previous hunk and this one that are not shown.
    pub skipped: u32,
    /// The gap above this hunk.
    pub gap: Gap,
    /// Whitespace is hidden and the hunk then has no change.
    quiet: bool,
    /// The numbers that the hunk covers in the old and the new file.
    old: Range<u32>,
    new: Range<u32>,
}

#[derive(Debug)]
pub struct FileDiff {
    text: Arc<str>,
    pub rows: Vec<Row>,
    pub hunks: Vec<Hunk>,
    /// An upper bound for the columns of the widest line, with tabs of two columns.
    pub columns: usize,
    pub largest_number: u32,
    /// The gap below the last hunk, when the file is known.
    pub trailing: Option<Gap>,
    /// The end of the patch in `text`. Inserted lines follow it.
    patch: usize,
}

impl FileDiff {
    /// Reads the hunks of a GitHub file patch. Returns `None` for text that is not a valid patch.
    pub fn parse(text: &str) -> Option<Self> {
        u32::try_from(text.len()).ok()?;
        let mut diff = Self {
            text: text.into(),
            rows: Vec::with_capacity(text.len() / 32),
            hunks: Vec::new(),
            columns: 0,
            largest_number: 0,
            trailing: None,
            patch: text.len(),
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
                let rows = diff.rows.len()..diff.rows.len();
                let old_first = old_range.0 + u32::from(old_range.1 == 0);
                diff.hunks.push(Hunk {
                    rows,
                    skipped,
                    quiet: false,
                    gap: Gap {
                        index: diff.hunks.len(),
                        start: new.max(1),
                        size: skipped,
                    },
                    old: old_first..old_first.saturating_add(old_range.1),
                    new: first..first.saturating_add(new_range.1),
                });
                (old, old_left) = old_range;
                // An empty side names the line before the hunk.
                (new, new_left) = (first, new_range.1);
                continue;
            }
            let (kind, old, new) = match line.as_bytes().first() {
                Some(b'\\') => (RowKind::NoNewline, 0, 0),
                Some(b'-') if old_left > 0 => (RowKind::Deletion, take(&mut old, &mut old_left), 0),
                Some(b'+') if new_left > 0 => (RowKind::Addition, 0, take(&mut new, &mut new_left)),
                Some(b' ') | None if old_left > 0 && new_left > 0 => {
                    let old = take(&mut old, &mut old_left);
                    (RowKind::Context, old, take(&mut new, &mut new_left))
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
                old,
                new,
                start: content_start as u32,
                end: (start + content.len()) as u32,
            });
            hunk.rows.end = diff.rows.len();
            if content.len() * 2 > diff.columns {
                let tabs = content.bytes().filter(|byte| *byte == b'\t').count();
                diff.columns = diff.columns.max(content.len() + tabs);
            }
            diff.largest_number = diff.largest_number.max(old).max(new);
        }
        let empty = diff.hunks.iter().any(|hunk| hunk.rows.is_empty());
        if diff.hunks.is_empty() || empty || old_left != 0 || new_left != 0 {
            return None;
        }
        diff.rows.shrink_to_fit();
        Some(diff)
    }

    /// The patch as GitHub sent it.
    pub fn text(&self) -> &str {
        &self.text[..self.patch]
    }

    /// The line comes from the file, not from the patch. GitHub refuses a comment on it.
    pub fn is_inserted(&self, row: Row) -> bool {
        row.start as usize > self.patch
    }

    pub fn line(&self, row: Row) -> &str {
        &self.text[row.start as usize..row.end as usize]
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

type Extent = (u32, u32);

/// Reads `@@ -old,count +new,count @@`. An omitted count is one.
fn header(line: &str) -> Option<(Extent, Extent)> {
    let (ranges, _) = line.strip_prefix("@@ -")?.split_once(" @@")?;
    let (old, new) = ranges.split_once(" +")?;
    let side = |text: &str| -> Option<Extent> {
        let (start, count) = text.split_once(',').unwrap_or((text, "1"));
        Some((start.parse().ok()?, count.parse().ok()?))
    };
    Some((side(old)?, side(new)?))
}

#[cfg(test)]
mod tests;
