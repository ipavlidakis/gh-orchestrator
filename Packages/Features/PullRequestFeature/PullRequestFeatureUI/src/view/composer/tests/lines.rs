//! Comments on lines of Files changed, and the comments that wait for a review.

use super::*;
use pull_request_feature_core::review::{Selection, Side};

const FILE: &str = "Sources/Branches.swift";

/// Lines 2 and 3, which the fixture adds.
fn range() -> Selection {
    Selection {
        path: FILE.into(),
        start: 2,
        end: 3,
        start_side: Side::Right,
        end_side: Side::Right,
    }
}

/// Opens the sheet as the "+" of a selected range does.
fn open(test: &mut Test<'_>) {
    test.change(|state| {
        state.select_section(Section::Files);
        for _ in 0..8 {
            for read in state.drain() {
                let value = fixture::response(&read);
                state.complete(read, Ok(value));
            }
        }
        let patch = state.patches.iter().find(|row| row.filename == FILE);
        let seen = patch.unwrap().patch.clone().unwrap();
        state.open_line_comment(range(), &seen);
    });
    assert!(test.open_sheet());
}

fn pending(test: &mut Test<'_>) -> usize {
    test.view.read_with(test.cx, |view, _| {
        view.state.writes.formal.annotations.len()
    })
}

/// Writes a comment and keeps it for the review, with the keys only.
fn add_to_review(test: &mut Test<'_>, text: &str) {
    open(test);
    test.type_text(text);
    // The text, "Cancel", "Add to review".
    test.keys("tab tab enter");
    assert!(!test.open_sheet());
}

#[gpui::test]
fn a_comment_on_a_range_is_sent_once_and_a_refusal_keeps_its_text(cx: &mut TestAppContext) {
    let mut test = Test::new(cx);
    open(&mut test);
    test.type_text("Say where");
    let tree = test.tree();
    for name in ["Leave comment", "Post comment", "Add to review"] {
        assert!(tree.contains(name), "{name}: {tree}");
    }
    test.keys(SUBMIT);
    test.keys(SUBMIT);
    let id = {
        let sent = test.sent.borrow();
        assert_eq!(sent.len(), 1);
        let (operation, fields, _) = sent[0].operation();
        assert_eq!(operation, "addLineComment");
        assert_eq!(fields["body"], "Say where");
        assert_eq!(fields["selection"], serde_json::json!(range()));
        sent[0].id
    };
    test.change(|state| state.writes.reject(id, "GitHub denied it.".into()));
    assert!(test.open_sheet());
    test.keys(SUBMIT);
    assert_eq!(test.sent.borrow()[1].operation().1["body"], "Say where");
}

#[gpui::test]
fn a_pending_comment_holds_the_window_and_goes_out_once_with_its_review(cx: &mut TestAppContext) {
    let mut test = Test::new(cx);
    add_to_review(&mut test, "Name the branch");
    assert_eq!(pending(&mut test), 1);
    assert!(test.sent.borrow().is_empty(), "nothing goes to GitHub yet");

    // It is a draft that the close of the window would lose.
    let window = test.cx.update(|window, _| window.window_handle());
    test.cx
        .update(|_, cx| crate::view::close::close_window(window, cx));
    test.cx.run_until_parked();
    assert!(
        test.view
            .read_with(test.cx, |view, _| view.question.is_some())
    );
    test.keys("enter");

    test.change(|state| state.writes.open(Target::Review));
    assert!(test.tree().contains("1 pending comment"));
    test.keys(SUBMIT);
    let id = {
        let sent = test.sent.borrow();
        assert_eq!(sent.len(), 1);
        let (operation, fields, _) = sent[0].operation();
        assert_eq!(operation, "submitReview");
        let fields = serde_json::to_string(&fields).unwrap();
        assert_eq!(fields.matches("Name the branch").count(), 1, "{fields}");
        sent[0].id
    };
    test.change(|state| state.writes.uncertain(id));
    test.keys(SUBMIT);
    assert_eq!(test.sent.borrow().len(), 1);
    assert_eq!(pending(&mut test), 1, "it stays until GitHub confirms");
}

#[gpui::test]
fn a_pending_comment_is_deleted_in_the_sheet_and_on_its_card(cx: &mut TestAppContext) {
    let mut test = Test::new(cx);
    add_to_review(&mut test, "From the sheet");
    test.change(|state| state.writes.open(Target::Review));
    // The text, then the Delete of the comment.
    test.keys("tab enter");
    assert_eq!(pending(&mut test), 0);
    assert!(test.focus().0, "the keys stay in the sheet");
    test.keys("escape");

    add_to_review(&mut test, "From the card");
    let tree = test.tree();
    assert!(tree.contains("Delete pending comment"), "{tree}");
    // The card shows the text, not only its author.
    assert!(tree.contains("From the card"), "{tree}");
    let view = test.view.clone();
    test.cx
        .update(|window, cx| view.update(cx, |view, cx| view.focus(window, cx)));
    test.cx.run_until_parked();
    for _ in 0..200 {
        test.keys("tab");
        let tree: serde_json::Value = serde_json::from_str(&test.tree()).unwrap();
        let focused = tree["gpui_focus"].as_str().unwrap_or_default();
        let label = tree["nodes"][focused]["aria"]["label"].as_str();
        if label.is_some_and(|label| label.starts_with("Delete pending comment")) {
            break;
        }
    }
    test.keys("enter");
    assert_eq!(pending(&mut test), 0);
    assert!(test.sent.borrow().is_empty());
}

#[gpui::test]
fn the_discard_question_counts_the_pending_comments(cx: &mut TestAppContext) {
    let mut test = Test::new(cx);
    add_to_review(&mut test, "Name the branch");
    test.change(|state| state.writes.open(Target::Review));
    // The text, the Delete of the comment, the outcome, "Discard review".
    test.keys("tab tab tab enter");
    let tree = test.tree();
    let one = "Your review and 1 pending comment will be deleted.";
    assert!(tree.contains(one), "{tree}");
    test.keys("escape");

    test.change(|state| {
        let mut second = state.writes.formal.annotations[0].clone();
        second.id = Default::default();
        state.writes.formal.annotations.push(second);
        state.writes.formal.body = "Ship it".into();
    });
    test.keys("escape");
    test.change(|state| state.writes.open(Target::Review));
    // One more Delete.
    test.keys("tab tab tab tab enter");
    let tree = test.tree();
    let two = "Your review and 2 pending comments will be deleted.";
    assert!(tree.contains(two), "{tree}");
}
