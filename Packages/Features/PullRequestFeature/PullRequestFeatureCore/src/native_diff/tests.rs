use super::*;

fn shape(patch: &str) -> Vec<(RowKind, u32, String)> {
    let diff = FileDiff::parse(patch).unwrap();
    diff.rows
        .iter()
        .map(|row| (row.kind, row.number, diff.line(*row).to_owned()))
        .collect()
}

#[test]
fn rows_keep_both_line_numbers_and_the_text_of_each_side() {
    use RowKind::*;
    assert_eq!(
        shape("@@ -3,3 +5,3 @@ fn x()\n a\n-b\r\n+--c\r\n \n"),
        [
            (Context, 5, "a".into()),
            (Deletion, 4, "b".into()),
            (Addition, 6, "--c".into()),
            (Context, 7, String::new()),
        ]
    );
    assert_eq!(
        shape("@@ -1 +1 @@\n-é\n\\ No newline at end of file\n+日\n\\ No newline at end of file"),
        [
            (Deletion, 1, "é".into()),
            (NoNewline, 0, " No newline at end of file".into()),
            (Addition, 1, "日".into()),
            (NoNewline, 0, " No newline at end of file".into()),
        ]
    );
}

#[test]
fn separators_count_the_skipped_lines_and_move_the_rows() {
    let diff =
        FileDiff::parse("@@ -4,1 +4,2 @@\n a\n+b\n@@ -9,1 +10,0 @@\n-c\n@@ -20 +20 @@\n-d\n+e")
            .unwrap();
    let skipped: Vec<_> = diff.hunks.iter().map(|hunk| hunk.skipped).collect();
    // Lines 1-3, then 6-10, then 11-19 of the new file.
    assert_eq!(skipped, [3, 5, 9]);
    assert_eq!(diff.hunks[0].top, 40.);
    assert_eq!(diff.hunks[1].top, 40. + 40. + 48.);
    assert_eq!(diff.height, diff.hunks[2].top + 40. + GAP);
    assert_eq!(diff.hunks_in(0., 41.), 0..1);
    assert_eq!(diff.rows_in(&diff.hunks[0], 60., 61.), 1..2);
    assert_eq!(diff.hunks_in(diff.height, diff.height + 9.), 3..3);
}

#[test]
fn new_and_deleted_files_have_no_separator() {
    for patch in ["@@ -0,0 +1,2 @@\n+a\n+b", "@@ -1,2 +0,0 @@\n-a\n-b"] {
        assert_eq!(
            FileDiff::parse(patch).unwrap().hunks[0].skipped,
            0,
            "{patch}"
        );
    }
}

#[test]
fn invalid_patches_are_refused() {
    for patch in [
        "",
        "text",
        "@@ -1 +1 @@\n-a",
        "@@ -1,x +1 @@\n a",
        "@@ -1 +1 @@\n-a\n+b\n+c",
    ] {
        assert!(FileDiff::parse(patch).is_none(), "{patch:?}");
    }
}

#[test]
fn edited_lines_pair_inside_one_block() {
    let diff = FileDiff::parse("@@ -1,4 +1,4 @@\n-a\n-b\n+c\n x\n-d\n+e\n+f").unwrap();
    assert_eq!(diff.edited_pairs(&diff.hunks[0]), [(0, 2), (4, 5)]);
}

#[test]
fn only_changed_words_are_marked() {
    let (old, new) = ("let name = \"café one\";", "let title = \"café two\";");
    let (removed, added) = changed_words(old, new);
    let text = |line: &str, ranges: &[Range<usize>]| -> Vec<String> {
        ranges
            .iter()
            .map(|range| line[range.clone()].to_owned())
            .collect()
    };
    assert_eq!(text(old, &removed), ["name", "one"]);
    assert_eq!(text(new, &added), ["title", "two"]);
    assert_eq!(changed_words("same", "same"), (vec![], vec![]));
    let (removed, added) = changed_words("", "a b");
    assert!(removed.is_empty() && added.iter().eq([&(0..3)]));
}

#[test]
fn a_comment_goes_below_the_line_of_its_side() {
    let diff = FileDiff::parse("@@ -4,3 +4,3 @@\n a\n-b\n+c\n d\n@@ -20 +20 @@\n-e\n+f").unwrap();
    let below = |left, line| {
        let bottom = diff.below_line(left, line)?;
        let hunk = diff.hunks.iter().rfind(|hunk| hunk.top < bottom)?;
        Some(hunk.rows.start + ((bottom - hunk.top) / LINE_HEIGHT) as usize - 1)
    };
    // The rows are a, b, c, d, e and f.
    assert_eq!(
        [4, 5, 6, 20].map(|line| below(true, line)),
        [Some(0), Some(1), Some(3), Some(4)]
    );
    assert_eq!(
        [4, 5, 6, 20].map(|line| below(false, line)),
        [Some(0), Some(2), Some(3), Some(5)]
    );
    assert_eq!((below(true, 7), below(false, 21)), (None, None));
}
