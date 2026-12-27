use super::{Selection, Side};
use serde::Serialize;

const LEADING_ROWS: usize = 4;
const ROW_LIMIT: usize = 12;

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize)]
#[serde(rename_all = "camelCase")]
pub enum RowKind {
    Addition,
    Deletion,
    Context,
}

/// One displayed diff line with its number on the side the comment uses.
#[derive(Clone, Debug, PartialEq, Eq, Serialize)]
pub struct DiffRow {
    pub kind: RowKind,
    pub number: u32,
    pub text: String,
}

struct Line {
    row: DiffRow,
    left: Option<u32>,
    right: Option<u32>,
}

impl Line {
    fn is(&self, side: Side, number: u32) -> bool {
        let actual = match side {
            Side::Left => self.left,
            Side::Right => self.right,
        };
        actual == Some(number)
    }
}

impl DiffRow {
    /// The rows from the same hunk that end at the commented line. A longer
    /// selection keeps the rows nearest its end.
    pub fn around(patch: &str, selection: &Selection) -> Vec<Self> {
        let mut hunk: Vec<Line> = Vec::new();
        let (mut left, mut right) = (0, 0);
        for text in patch.lines() {
            if let Some((old, new)) = hunk_start(text) {
                hunk.clear();
                (left, right) = (old, new);
                continue;
            }
            let (kind, old, new) = match text.as_bytes().first() {
                Some(b'+') => (RowKind::Addition, None, Some(right)),
                Some(b'-') => (RowKind::Deletion, Some(left), None),
                Some(b' ') | None => (RowKind::Context, Some(left), Some(right)),
                _ => continue,
            };
            left += u32::from(old.is_some());
            right += u32::from(new.is_some());
            hunk.push(Line {
                row: Self {
                    kind,
                    number: new.or(old).unwrap_or_default(),
                    text: text.get(1..).unwrap_or_default().to_owned(),
                },
                left: old,
                right: new,
            });
            let end = hunk.len() - 1;
            if hunk[end].is(selection.end_side, selection.end) {
                let first = hunk
                    .iter()
                    .position(|line| line.is(selection.start_side, selection.start))
                    .unwrap_or(end)
                    .min((end + 1).saturating_sub(LEADING_ROWS))
                    .max((end + 1).saturating_sub(ROW_LIMIT));
                return hunk.drain(first..).map(|line| line.row).collect();
            }
        }
        Vec::new()
    }
}

fn hunk_start(line: &str) -> Option<(u32, u32)> {
    let range = line.strip_prefix("@@ ")?.split_once(" @@")?.0;
    let (left, right) = range.split_once(' ')?;
    let first = |range: &str, sign| {
        let range = range.strip_prefix(sign)?;
        range.split(',').next()?.parse::<u32>().ok()
    };
    Some((first(left, '-')?, first(right, '+')?))
}

#[cfg(test)]
mod tests {
    use super::*;

    const PATCH: &str = "@@ -1,5 +1,6 @@\n one\n-two\n+second\n+third\n four\n five\n six\n@@ -20,2 +21,2 @@\n-old\n+new\n end";

    fn rows(side: Side, start: u32, end: u32) -> Vec<(RowKind, u32, String)> {
        let selection = Selection {
            path: "a".into(),
            start,
            end,
            start_side: side,
            end_side: side,
        };
        DiffRow::around(PATCH, &selection)
            .into_iter()
            .map(|row| (row.kind, row.number, row.text))
            .collect()
    }

    #[test]
    fn context_ends_at_the_commented_line_and_stays_in_its_hunk() {
        use RowKind::*;
        assert_eq!(
            rows(Side::Right, 3, 3),
            [
                (Context, 1, "one".into()),
                (Deletion, 2, "two".into()),
                (Addition, 2, "second".into()),
                (Addition, 3, "third".into()),
            ]
        );
        assert_eq!(
            rows(Side::Right, 21, 21),
            [(Deletion, 20, "old".into()), (Addition, 21, "new".into())]
        );
        assert_eq!(rows(Side::Left, 2, 2).last().unwrap().0, Deletion);
        assert_eq!(rows(Side::Right, 1, 6).len(), 7);
        assert!(rows(Side::Right, 99, 99).is_empty());
    }
}
