//! Puts unmodified lines of the new file between the hunks of a patch.
use super::{FileDiff, Hunk, Row, RowKind};
use std::{collections::BTreeMap, ops::Range};

/// The lines that one press shows. A larger gap opens from each end, or as a whole.
pub const EXPAND_LINES: u32 = 100;

/// The unmodified lines above a hunk, or below the last one.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Gap {
    /// The position of the gap between the hunks of the patch.
    pub index: usize,
    /// All lines of the gap, shown or not.
    pub size: u32,
}

/// The shown lines of a gap, from its first line and from its last one.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct Reveal {
    first: u32,
    last: u32,
}

/// The end of a gap that shows more lines.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Toward {
    /// From the first line, below the hunk before the gap.
    Start,
    /// From the last line, above the hunk after the gap.
    End,
    Both,
    All,
}

pub type Reveals = BTreeMap<usize, Reveal>;

impl Reveal {
    pub fn grow(&mut self, toward: Toward) {
        let more = |lines: &mut u32| *lines = lines.saturating_add(EXPAND_LINES);
        match toward {
            Toward::Start => more(&mut self.first),
            Toward::End => more(&mut self.last),
            Toward::Both => {
                more(&mut self.first);
                more(&mut self.last);
            }
            Toward::All => self.first = u32::MAX,
        }
    }
}

impl FileDiff {
    /// A copy of a parsed patch with lines of `file`, the new version. Returns `None` if the
    /// file does not agree with the patch.
    pub fn expanded(&self, file: &str, reveals: &Reveals) -> Option<Self> {
        let lines: Vec<&str> = match file.strip_suffix('\n').unwrap_or(file) {
            "" if file.is_empty() => Vec::new(),
            body => body
                .split('\n')
                .map(|line| line.strip_suffix('\r').unwrap_or(line))
                .collect(),
        };
        self.agrees(file, &lines)?;
        let mut text = self.text().to_owned();
        let mut out = Self {
            text: "".into(),
            rows: Vec::with_capacity(self.rows.len()),
            hunks: Vec::with_capacity(self.hunks.len()),
            columns: self.columns,
            largest_number: self.largest_number,
            trailing: None,
            hidden_below: 0,
            patch: self.patch,
        };
        let mut current: Option<Hunk> = None;
        let (mut old_end, mut new_end) = (1, 1);
        for index in 0..=self.hunks.len() {
            let next = self.hunks.get(index);
            let (size, offset) = match next {
                Some(hunk) => {
                    let size = hunk.new.start.checked_sub(new_end)?;
                    // Both files have the same lines in a gap.
                    if hunk.old.start.checked_sub(old_end)? != size {
                        return None;
                    }
                    (size, i64::from(hunk.new.start) - i64::from(hunk.old.start))
                }
                None => (
                    (lines.len() as u32 + 1).checked_sub(new_end)?,
                    i64::from(new_end) - i64::from(old_end),
                ),
            };
            let reveal = reveals.get(&index).copied().unwrap_or_default();
            let mut first = reveal.first.min(size);
            let mut last = reveal.last.min(size - first);
            let hidden = size - first - last;
            // Without a hunk on one side, or without hidden lines, one hunk takes all.
            if next.is_none() {
                (first, last) = (first + last, 0);
            } else if index == 0 || hidden == 0 {
                (first, last) = (0, first + last);
            }
            let mut insert = |out: &mut Self, hunk: &mut Hunk, numbers: Range<u32>| {
                for new in numbers {
                    let line = lines[new as usize - 1];
                    let old = u32::try_from(i64::from(new) - offset).ok()?;
                    text.push('\n');
                    let start = u32::try_from(text.len()).ok()?;
                    text.push_str(line);
                    out.push(
                        hunk,
                        Row {
                            kind: RowKind::Context,
                            old,
                            new,
                            start,
                            end: u32::try_from(text.len()).ok()?,
                        },
                    );
                    hunk.old.end = old + 1;
                    hunk.new.end = new + 1;
                }
                Some(())
            };
            if first > 0 {
                insert(&mut out, current.as_mut()?, new_end..new_end + first)?;
            }
            let Some(next) = next else {
                out.trailing = (size > 0).then_some(Gap { index, size });
                out.hidden_below = hidden;
                break;
            };
            if current.is_none() || hidden > 0 {
                out.hunks.extend(current.take());
                let top = next.new.start - last;
                current = Some(Hunk {
                    rows: out.rows.len()..out.rows.len(),
                    skipped: hidden,
                    gap: Gap { index, size },
                    old: (i64::from(top) - offset) as u32..next.old.start,
                    new: top..next.new.start,
                });
            }
            let hunk = current.as_mut()?;
            insert(&mut out, hunk, next.new.start - last..next.new.start)?;
            for row in &self.rows[next.rows.clone()] {
                out.push(hunk, *row);
            }
            (hunk.old.end, hunk.new.end) = (next.old.end, next.new.end);
            (old_end, new_end) = (next.old.end, next.new.end);
        }
        out.hunks.extend(current);
        out.text = text.into();
        Some(out)
    }

    fn push(&mut self, hunk: &mut Hunk, row: Row) {
        self.rows.push(row);
        hunk.rows.end = self.rows.len();
        self.largest_number = self.largest_number.max(row.old).max(row.new);
    }

    /// Each line of the new side of the patch is in the file.
    fn agrees(&self, file: &str, lines: &[&str]) -> Option<()> {
        let mut last_new = 0;
        for row in &self.rows {
            match row.kind {
                RowKind::Context | RowKind::Addition => {
                    let line = lines.get((row.new as usize).checked_sub(1)?)?;
                    if *line != self.line(*row) {
                        return None;
                    }
                    last_new = row.new;
                }
                RowKind::NoNewline if last_new > 0 => {
                    if last_new as usize != lines.len() || file.ends_with('\n') {
                        return None;
                    }
                }
                RowKind::Deletion => last_new = 0,
                RowKind::NoNewline => {}
            }
        }
        Some(())
    }
}

#[cfg(test)]
mod tests;
