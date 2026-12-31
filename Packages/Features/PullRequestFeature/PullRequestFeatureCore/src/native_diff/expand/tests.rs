use super::*;
use crate::native_diff::Layout;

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

fn open(reveals: &[(usize, Toward)]) -> Reveals {
    let mut all = Reveals::new();
    for (gap, toward) in reveals {
        all.entry(*gap).or_default().grow(*toward);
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
    let closed = base.expanded(&text, &Reveals::new()).unwrap();
    assert_eq!(closed.hunks.len(), 2);
    assert_eq!(
        closed.trailing,
        Some(Gap {
            index: 2,
            size: 149
        })
    );
    assert_eq!(closed.hidden_below, 149);

    // Above the first hunk: the 100 lines next to it.
    let diff = base.expanded(&text, &open(&[(0, Toward::End)])).unwrap();
    assert_eq!(numbers(&diff, 0), (200, 300, 199));
    let row = diff.rows[0];
    assert_eq!((row.old, row.new, diff.line(row)), (200, 200, "l200"));
    assert!(diff.is_inserted(row));
    assert!(!diff.is_inserted(diff.rows[100]));
    assert_eq!(diff.text(), base.text());

    // A gap of less than one step joins its hunks. The old numbers are one behind.
    let diff = base.expanded(&text, &open(&[(1, Toward::Both)])).unwrap();
    assert_eq!(diff.hunks.len(), 1);
    assert_eq!(numbers(&diff, 0), (300, 351, 299));
    let row = diff.rows[1];
    assert_eq!((row.old, row.new), (300, 301));
    assert_eq!(diff.hunks[0].rows.len(), 52);

    // Below the last hunk, then all of it.
    let diff = base.expanded(&text, &open(&[(2, Toward::Start)])).unwrap();
    assert_eq!((numbers(&diff, 1), diff.hidden_below), ((351, 451, 50), 49));
    let diff = base.expanded(&text, &open(&[(2, Toward::All)])).unwrap();
    assert_eq!((numbers(&diff, 1).1, diff.hidden_below), (500, 0));
    assert_eq!(diff.rows.last().unwrap().old, 498);
    assert_eq!(Layout::new(&diff, false).trailing, None);
    assert!(Layout::new(&closed, true).trailing.is_some());
}

#[test]
fn a_large_gap_between_hunks_opens_at_one_end() {
    let base = FileDiff::parse(&patch(&[1, 302])).unwrap();
    let diff = base
        .expanded(&file(302), &open(&[(1, Toward::Start)]))
        .unwrap();
    assert_eq!(numbers(&diff, 0), (1, 101, 0));
    assert_eq!(numbers(&diff, 1), (302, 302, 200));
    assert_eq!(
        diff.hunks[1].gap,
        Gap {
            index: 1,
            size: 300
        }
    );
    assert_eq!(diff.trailing, None);
    let both = open(&[(1, Toward::End), (1, Toward::Start), (1, Toward::Start)]);
    let diff = base.expanded(&file(302), &both).unwrap();
    assert_eq!((diff.hunks.len(), diff.rows.len()), (1, 302));
}

#[test]
fn a_file_that_does_not_agree_with_the_patch_gives_nothing() {
    let base = FileDiff::parse("@@ -3,2 +3,2 @@\n a\n-b\n+c").unwrap();
    let none = Reveals::new();
    assert!(base.expanded("x\ny\na\nc\nz\n", &none).is_some());
    assert!(base.expanded("x\r\ny\r\na\r\nc\r\n", &none).is_some());
    assert!(base.expanded("x\ny\na\nd\n", &none).is_none());
    assert!(base.expanded("x\ny\na\n", &none).is_none());
    assert!(base.expanded("", &none).is_none());
    // The patch says that the last line has no line break.
    let base = FileDiff::parse("@@ -2 +2 @@\n-a\n+b\n\\ No newline at end of file").unwrap();
    assert!(base.expanded("x\nb", &none).is_some());
    assert!(base.expanded("x\nb\n", &none).is_none());
    assert!(base.expanded("x\nb\nmore", &none).is_none());
    // The last line without a line break is a line of the file.
    let base = FileDiff::parse("@@ -1 +1 @@\n-a\n+b").unwrap();
    let diff = base.expanded("b\nc", &open(&[(1, Toward::All)])).unwrap();
    assert_eq!(diff.line(*diff.rows.last().unwrap()), "c");
}
