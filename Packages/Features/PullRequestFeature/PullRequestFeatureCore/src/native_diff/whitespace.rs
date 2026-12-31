//! "Hide whitespace changes": a step on a parsed diff, on this device.
use super::{FileDiff, Hunk, Row, RowKind};

/// The line pairs that one block of changes may compare.
// ponytail: a larger block compares only the lines at the same position.
const COMPARED: usize = 250_000;

/// A changed row, with its "No newline at end of file" row.
type Change = (Row, Option<Row>);

impl FileDiff {
    /// The patch with changed lines that differ only in whitespace made unchanged, and a mark on
    /// each hunk that then has no change. Returns `None` if no hunk has one. Line numbers stay,
    /// so GitHub accepts a comment on every line that remains. `expanded` leaves out the marked
    /// hunks.
    pub fn ignoring_whitespace(&self) -> Option<Self> {
        let mut diff = Self {
            text: self.text.clone(),
            rows: Vec::with_capacity(self.rows.len()),
            hunks: Vec::with_capacity(self.hunks.len()),
            columns: self.columns,
            largest_number: self.largest_number,
            trailing: None,
            patch: self.patch,
        };
        for hunk in &self.hunks {
            let start = diff.rows.len();
            let (mut old, mut new): (Vec<Change>, Vec<Change>) = (Vec::new(), Vec::new());
            let mut last = RowKind::Context;
            for &row in &self.rows[hunk.rows.clone()] {
                match row.kind {
                    RowKind::Deletion => {
                        if !new.is_empty() {
                            self.settle(&mut old, &mut new, &mut diff.rows);
                        }
                        old.push((row, None));
                    }
                    RowKind::Addition => new.push((row, None)),
                    RowKind::Context => {
                        self.settle(&mut old, &mut new, &mut diff.rows);
                        diff.rows.push(row);
                    }
                    RowKind::NoNewline => match last {
                        RowKind::Deletion if !old.is_empty() => {
                            old.last_mut().unwrap().1 = Some(row)
                        }
                        RowKind::Addition if !new.is_empty() => {
                            new.last_mut().unwrap().1 = Some(row)
                        }
                        _ => diff.rows.push(row),
                    },
                }
                last = row.kind;
            }
            self.settle(&mut old, &mut new, &mut diff.rows);
            let changed = diff.rows[start..]
                .iter()
                .any(|row| matches!(row.kind, RowKind::Deletion | RowKind::Addition));
            diff.hunks.push(Hunk {
                rows: start..diff.rows.len(),
                quiet: !changed,
                ..hunk.clone()
            });
        }
        diff.hunks.iter().any(|hunk| !hunk.quiet).then_some(diff)
    }

    /// Writes one block of changes: the lines that are equal without whitespace become unchanged
    /// lines, and the other lines stay between them.
    fn settle(&self, old: &mut Vec<Change>, new: &mut Vec<Change>, rows: &mut Vec<Row>) {
        let bare = |change: &Change| -> String {
            let line = self.line(change.0).chars();
            line.filter(|character| !character.is_whitespace())
                .collect()
        };
        let (left, right): (Vec<_>, Vec<_>) = (
            old.iter().map(bare).collect(),
            new.iter().map(bare).collect(),
        );
        let (mut done_old, mut done_new) = (0, 0);
        let push = |rows: &mut Vec<Row>, change: &Change| {
            rows.push(change.0);
            rows.extend(change.1);
        };
        for (i, j) in common(&left, &right) {
            old[done_old..i]
                .iter()
                .for_each(|change| push(rows, change));
            new[done_new..j]
                .iter()
                .for_each(|change| push(rows, change));
            let (row, marker) = new[j];
            let context = Row {
                kind: RowKind::Context,
                old: old[i].0.old,
                ..row
            };
            push(rows, &(context, marker));
            (done_old, done_new) = (i + 1, j + 1);
        }
        old[done_old..].iter().for_each(|change| push(rows, change));
        new[done_new..].iter().for_each(|change| push(rows, change));
        old.clear();
        new.clear();
    }
}

/// The indexes of a longest common subsequence.
fn common(old: &[String], new: &[String]) -> Vec<(usize, usize)> {
    let (rows, columns) = (old.len(), new.len() + 1);
    if old.len().saturating_mul(new.len()) > COMPARED {
        return (0..old.len().min(new.len()))
            .filter(|&index| old[index] == new[index])
            .map(|index| (index, index))
            .collect();
    }
    // The length of the common subsequence of the lines from a position on.
    let mut length = vec![0u32; (rows + 1) * columns];
    for i in (0..rows).rev() {
        for j in (0..new.len()).rev() {
            length[i * columns + j] = if old[i] == new[j] {
                length[(i + 1) * columns + j + 1] + 1
            } else {
                length[(i + 1) * columns + j].max(length[i * columns + j + 1])
            };
        }
    }
    let (mut i, mut j, mut pairs) = (0, 0, Vec::new());
    while i < rows && j < new.len() {
        if old[i] == new[j] {
            pairs.push((i, j));
            (i, j) = (i + 1, j + 1);
        } else if length[(i + 1) * columns + j] >= length[i * columns + j + 1] {
            i += 1;
        } else {
            j += 1;
        }
    }
    pairs
}

#[cfg(test)]
mod tests {
    use super::*;

    fn rows(diff: &FileDiff) -> Vec<(RowKind, u32, u32, &str)> {
        let row = |row: &Row| (row.kind, row.old, row.new, diff.line(*row));
        diff.rows.iter().map(row).collect()
    }

    #[test]
    fn an_indented_block_keeps_only_the_new_lines() {
        let diff = FileDiff::parse("@@ -1,2 +1,4 @@\n-a();\n-b();\n+if x {\n+  a();\n+  b();\n+}");
        let shown = diff.unwrap().ignoring_whitespace().unwrap();
        use RowKind::{Addition, Context};
        assert_eq!(
            rows(&shown),
            [
                (Addition, 0, 1, "if x {"),
                (Context, 1, 2, "  a();"),
                (Context, 2, 3, "  b();"),
                (Addition, 0, 4, "}"),
            ]
        );
    }

    #[test]
    fn a_file_with_only_whitespace_changes_has_no_diff() {
        let patch = "@@ -1 +1 @@\n-a\n\\ No newline at end of file\n+a";
        assert!(
            FileDiff::parse(patch)
                .unwrap()
                .ignoring_whitespace()
                .is_none()
        );
    }
}
