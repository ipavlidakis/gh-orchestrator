//! Puts unmodified lines of the new file between the hunks of a patch.
use super::{FileDiff, Hunk, Row, RowKind};
use std::{ops::Range, sync::Arc};

/// The lines that one press shows. A larger gap opens from each end, or as a whole.
pub const EXPAND_LINES: u32 = 100;

/// A run of unmodified lines that are not shown, above a hunk or below the last one.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct Gap {
    /// The hunk of the patch at which the run ends. It names the gap while lines of it open.
    pub index: usize,
    /// The number of the first line in the new file.
    pub start: u32,
    pub size: u32,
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

/// The opened lines of one file, as numbers of the new file. They stay the same when the diff
/// hides or shows whitespace.
pub type Reveals = Vec<Range<u32>>;

/// Opens more lines of a gap.
pub fn reveal(reveals: &mut Reveals, gap: Gap, toward: Toward) {
    let end = gap.start.saturating_add(gap.size);
    let lines = gap.size.min(EXPAND_LINES);
    let (first, last) = (gap.start..gap.start + lines, end - lines..end);
    match toward {
        Toward::Start => reveals.push(first),
        Toward::End => reveals.push(last),
        Toward::Both => reveals.extend([first, last]),
        Toward::All => reveals.push(gap.start..end),
    }
}

/// The hunks that are on screen, while they are made.
struct Shown {
    diff: FileDiff,
    hunk: Option<Hunk>,
    /// The first line of the new file after the last shown one, and the next line to decide.
    hidden: u32,
    next: u32,
}

impl Shown {
    fn push(&mut self, index: usize, row: Row) {
        let (rows, start) = (self.diff.rows.len(), self.hidden);
        let size = self.next - start;
        let hunk = self.hunk.get_or_insert(Hunk {
            rows: rows..rows,
            skipped: size,
            gap: Gap { index, start, size },
            quiet: false,
            old: 0..0,
            new: 0..0,
        });
        self.diff.rows.push(row);
        hunk.rows.end = self.diff.rows.len();
        self.diff.largest_number = self.diff.largest_number.max(row.old).max(row.new);
        if row.new > 0 {
            (self.hidden, self.next) = (row.new + 1, row.new + 1);
        }
    }

    fn skip(&mut self, line: u32) {
        self.diff.hunks.extend(self.hunk.take());
        self.next = line + 1;
    }
}

impl FileDiff {
    /// A copy with the opened lines of `file`, the new version, and without the hunks that have
    /// no change to show. Gaps come from the lines that are left. Returns `None` if the file
    /// does not agree with the patch.
    pub fn expanded(&self, file: Option<&str>, reveals: &Reveals) -> Option<Self> {
        let lines: Vec<&str> = match file {
            None | Some("") => Vec::new(),
            Some(file) => file
                .strip_suffix('\n')
                .unwrap_or(file)
                .split('\n')
                .map(|line| line.strip_suffix('\r').unwrap_or(line))
                .collect(),
        };
        if let Some(file) = file {
            self.agrees(file, &lines)?;
        }
        let open = |line: u32| reveals.iter().any(|range| range.contains(&line));
        let mut text = self.text().to_owned();
        let mut out = Shown {
            diff: Self {
                text: "".into(),
                rows: Vec::with_capacity(self.rows.len()),
                hunks: Vec::with_capacity(self.hunks.len()),
                columns: self.columns,
                largest_number: self.largest_number,
                trailing: None,
                patch: self.patch,
            },
            hunk: None,
            hidden: 1,
            next: 1,
        };
        // The old and the new number after the hunk before.
        let (mut old_end, mut new_end) = (1, 1);
        for index in 0..=self.hunks.len() {
            let next = self.hunks.get(index);
            let (gap_end, offset) = match next {
                Some(hunk) => {
                    // Both files have the same lines in a gap.
                    let size = hunk.new.start.checked_sub(new_end)?;
                    if hunk.old.start.checked_sub(old_end)? != size {
                        return None;
                    }
                    let offset = i64::from(hunk.new.start) - i64::from(hunk.old.start);
                    (hunk.new.start, offset)
                }
                None => (
                    file.map_or(new_end, |_| lines.len() as u32 + 1),
                    i64::from(new_end) - i64::from(old_end),
                ),
            };
            if gap_end < new_end {
                return None;
            }
            for new in new_end..gap_end {
                let Some(line) = lines.get(new as usize - 1).filter(|_| open(new)) else {
                    out.skip(new);
                    continue;
                };
                let old = u32::try_from(i64::from(new) - offset).ok()?;
                text.push('\n');
                let start = u32::try_from(text.len()).ok()?;
                text.push_str(line);
                let end = u32::try_from(text.len()).ok()?;
                let kind = RowKind::Context;
                out.push(
                    index,
                    Row {
                        kind,
                        old,
                        new,
                        start,
                        end,
                    },
                );
            }
            let Some(next) = next else { break };
            for &row in &self.rows[next.rows.clone()] {
                // A line of a hunk without a change is shown only if it was opened.
                match row.kind {
                    _ if !next.quiet => out.push(index, row),
                    RowKind::NoNewline if out.hunk.is_some() => out.push(index, row),
                    RowKind::NoNewline => {}
                    _ if open(row.new) => out.push(index, row),
                    _ => out.skip(row.new),
                }
            }
            (old_end, new_end) = (next.old.end, next.new.end);
        }
        let Shown {
            mut diff,
            hunk,
            hidden,
            next,
        } = out;
        diff.hunks.extend(hunk);
        // Without the file, the number of lines below the patch is not known.
        diff.trailing = (file.is_some() && next > hidden).then(|| Gap {
            index: self.hunks.len(),
            start: hidden,
            size: next - hidden,
        });
        diff.text = text.into();
        Some(diff)
    }

    /// The diff to draw. `None` if whitespace is hidden and no change is left.
    pub fn arranged(
        self: &Arc<Self>,
        hide_whitespace: bool,
        file: Option<&str>,
        reveals: &Reveals,
    ) -> Option<Arc<Self>> {
        if !hide_whitespace {
            let opened = file.and_then(|file| self.expanded(Some(file), reveals));
            return Some(opened.map_or_else(|| self.clone(), Arc::new));
        }
        let settled = self.ignoring_whitespace()?;
        file.and_then(|file| settled.expanded(Some(file), reveals))
            .or_else(|| settled.expanded(None, &Reveals::new()))
            .map(Arc::new)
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
