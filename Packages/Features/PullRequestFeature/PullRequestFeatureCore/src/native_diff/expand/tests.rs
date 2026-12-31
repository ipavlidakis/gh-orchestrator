use super::*;
use crate::native_diff::Layout;
use std::sync::Arc;

/// Lines "l1" to the last one, with a line break after each.
fn file(lines: u32) -> String {
    (1..=lines).map(|line| format!("l{line}\n")).collect()
}

/// One added line at each place of the new file, with no context around it.
fn patch(places: &[u32]) -> String {
    let hunk = |(before, place): (usize, &u32)| {
        format!(
            "@@ -{},0 +{place} @@\n+l{place}\n",
            place - 1 - before as u32
        )
    };
    let hunks: String = places.iter().enumerate().map(hunk).collect();
    hunks.trim_end().into()
}

fn gap(index: usize, start: u32, size: u32) -> Gap {
    Gap { index, start, size }
}

fn open(presses: &[(Gap, Toward)]) -> Reveals {
    let mut all = Reveals::new();
    for (gap, toward) in presses {
        reveal(&mut all, *gap, *toward);
    }
    all
}

fn numbers(diff: &FileDiff, hunk: usize) -> (u32, u32, u32) {
    let rows = &diff.rows[diff.hunks[hunk].rows.clone()];
    let (first, last) = (rows[0], rows[rows.len() - 1]);
    (first.new, last.new, diff.hunks[hunk].skipped)
}

#[test]
fn each_gap_opens_from_its_ends_with_the_numbers_of_both_files() {
    // Gaps of 299, 50 and 149 lines.
    let base = FileDiff::parse(&patch(&[300, 351])).unwrap();
    let text = file(500);
    let closed = base.expanded(Some(&text), &Reveals::new()).unwrap();
    assert_eq!(closed.hunks.len(), 2);
    let below = gap(2, 352, 149);
    assert_eq!(closed.trailing, Some(below));

    // Above the first hunk: the 100 lines next to it.
    let diff = base
        .expanded(Some(&text), &open(&[(gap(0, 1, 299), Toward::End)]))
        .unwrap();
    assert_eq!(numbers(&diff, 0), (200, 300, 199));
    let row = diff.rows[0];
    assert_eq!((row.old, row.new, diff.line(row)), (200, 200, "l200"));
    assert!(diff.is_inserted(row));
    assert!(!diff.is_inserted(diff.rows[100]));
    assert_eq!(diff.text(), base.text());

    // A gap of less than one step joins its hunks. The old numbers are one behind.
    let diff = base
        .expanded(Some(&text), &open(&[(gap(1, 301, 50), Toward::Both)]))
        .unwrap();
    assert_eq!(diff.hunks.len(), 1);
    assert_eq!(numbers(&diff, 0), (300, 351, 299));
    let row = diff.rows[1];
    assert_eq!((row.old, row.new), (300, 301));
    assert_eq!(diff.hunks[0].rows.len(), 52);

    // Below the last hunk, then all of it.
    let diff = base
        .expanded(Some(&text), &open(&[(below, Toward::Start)]))
        .unwrap();
    assert_eq!(numbers(&diff, 1), (351, 451, 50));
    assert_eq!(diff.trailing, Some(gap(2, 452, 49)));
    let diff = base
        .expanded(Some(&text), &open(&[(below, Toward::All)]))
        .unwrap();
    assert_eq!((numbers(&diff, 1).1, diff.trailing), (500, None));
    assert_eq!(diff.rows.last().unwrap().old, 498);
    assert_eq!(Layout::new(&diff, false).trailing, None);
    assert!(Layout::new(&closed, true).trailing.is_some());
}

#[test]
fn a_large_gap_between_hunks_opens_at_one_end() {
    let base = FileDiff::parse(&patch(&[1, 302])).unwrap();
    let diff = base
        .expanded(Some(&file(302)), &open(&[(gap(1, 2, 300), Toward::Start)]))
        .unwrap();
    assert_eq!(numbers(&diff, 0), (1, 101, 0));
    assert_eq!(numbers(&diff, 1), (302, 302, 200));
    let rest = gap(1, 102, 200);
    assert_eq!(diff.hunks[1].gap, rest);
    assert_eq!(diff.trailing, None);
    let both = open(&[
        (gap(1, 2, 300), Toward::Start),
        (rest, Toward::End),
        (rest, Toward::Start),
    ]);
    let diff = base.expanded(Some(&file(302)), &both).unwrap();
    assert_eq!((diff.hunks.len(), diff.rows.len()), (1, 302));
}

#[test]
fn a_file_that_does_not_agree_with_the_patch_gives_nothing() {
    let base = FileDiff::parse("@@ -3,2 +3,2 @@\n a\n-b\n+c").unwrap();
    let none = Reveals::new();
    assert!(base.expanded(Some("x\ny\na\nc\nz\n"), &none).is_some());
    assert!(base.expanded(Some("x\r\ny\r\na\r\nc\r\n"), &none).is_some());
    assert!(base.expanded(Some("x\ny\na\nd\n"), &none).is_none());
    assert!(base.expanded(Some("x\ny\na\n"), &none).is_none());
    assert!(base.expanded(Some(""), &none).is_none());
    // The patch says that the last line has no line break.
    let base = FileDiff::parse("@@ -2 +2 @@\n-a\n+b\n\\ No newline at end of file").unwrap();
    assert!(base.expanded(Some("x\nb"), &none).is_some());
    assert!(base.expanded(Some("x\nb\n"), &none).is_none());
    assert!(base.expanded(Some("x\nb\nmore"), &none).is_none());
    // The last line without a line break is a line of the file.
    let base = FileDiff::parse("@@ -1 +1 @@\n-a\n+b").unwrap();
    let diff = base
        .expanded(Some("b\nc"), &open(&[(gap(1, 2, 1), Toward::All)]))
        .unwrap();
    assert_eq!(diff.line(*diff.rows.last().unwrap()), "c");
}

#[test]
fn a_hunk_without_a_change_joins_its_gaps_and_opened_lines_stay() {
    // Changes at lines 10 and 30. The one at line 20 is only whitespace.
    let patch = "@@ -10 +10 @@\n-a\n+l10\n@@ -20 +20 @@\n-l 20\n+l20\n@@ -30 +30 @@\n-c\n+l30";
    let base = Arc::new(FileDiff::parse(patch).unwrap());
    let text = file(40);
    let hidden = base.arranged(true, Some(&text), &Reveals::new()).unwrap();
    assert_eq!(hidden.hunks.len(), 2);
    let joined = gap(2, 11, 19);
    assert_eq!((hidden.hunks[1].gap, hidden.hunks[1].skipped), (joined, 19));
    assert_eq!(hidden.trailing, Some(gap(3, 31, 10)));
    // The patch alone has the same gap.
    let closed = base.arranged(true, None, &Reveals::new()).unwrap();
    assert_eq!((closed.hunks[1].gap, closed.trailing), (joined, None));
    assert_eq!(closed.text(), patch);

    let reveals = open(&[(joined, Toward::All)]);
    let diff = base.arranged(true, Some(&text), &reveals).unwrap();
    let row = |new| *diff.rows.iter().find(|row| row.new == new).unwrap();
    assert_eq!((row(19).old, row(21).old), (19, 21));
    assert!(diff.is_inserted(row(19)));
    // The line that whitespace hiding made unchanged is still a line of the patch.
    assert_eq!((row(20).kind, row(20).old), (RowKind::Context, 20));
    assert!(!diff.is_inserted(row(20)));

    // With whitespace shown again, the opened lines are still there.
    let all = base.arranged(false, Some(&text), &reveals).unwrap();
    assert!((11..30).all(|line| all.rows.iter().any(|row| row.new == line)));
}

#[test]
fn a_file_with_only_whitespace_changes_stays_without_a_diff() {
    let base = Arc::new(FileDiff::parse("@@ -2 +2 @@\n-b \n+b").unwrap());
    let reveals = open(&[(gap(0, 1, 1), Toward::All)]);
    assert!(base.arranged(true, Some("a\nb\n"), &reveals).is_none());
    assert!(base.arranged(false, Some("a\nb\n"), &reveals).is_some());
}
