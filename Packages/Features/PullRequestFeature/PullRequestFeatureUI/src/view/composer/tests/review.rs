//! The sheet that finishes a review.

use super::*;
use pull_request_feature_core::review::Event;

/// Opens the sheet as "Review…" does.
fn open(test: &mut Test<'_>) {
    test.change(|state| {
        state.writes.formal.revision = state.review_revision();
        state.writes.open(Target::Review);
    });
}

fn review(test: &mut Test<'_>) -> (Event, String) {
    test.view.read_with(test.cx, |view, _| {
        let formal = &view.state.writes.formal;
        (formal.event, formal.body.clone())
    })
}

#[gpui::test]
fn the_keys_choose_the_outcome_and_one_review_goes_out(cx: &mut TestAppContext) {
    let mut test = Test::new(cx);
    open(&mut test);
    let tree = test.tree();
    for name in [
        "Finish your review",
        "Leave a comment",
        "Review outcome",
        "Request changes",
        "Submit review",
    ] {
        assert!(tree.contains(name), "{name}: {tree}");
    }
    assert!(!tree.contains("Discard review"), "nothing to discard");
    test.type_text("Ship it");
    test.keys("tab down");
    assert_eq!(review(&mut test).0, Event::Approve);
    // The outcomes have the keys: the submit key works there too.
    test.keys(SUBMIT);
    test.keys(SUBMIT);
    let sent = test.sent.borrow();
    assert_eq!(sent.len(), 1);
    let (tag, fields, _) = sent[0].operation();
    assert_eq!(tag, "submitReview");
    let fields = serde_json::to_string(&fields).unwrap();
    for part in ["APPROVE", "Ship it", "head"] {
        assert!(fields.contains(part), "{part}: {fields}");
    }
}

#[gpui::test]
fn a_changed_head_holds_the_review_until_the_person_takes_it(cx: &mut TestAppContext) {
    let mut test = Test::new(cx);
    open(&mut test);
    test.type_text("Looks good");
    test.change(|state| {
        state.summary.as_mut().unwrap().head_ref_oid = Some("newer-head".into());
    });
    test.keys(SUBMIT);
    assert!(test.sent.borrow().is_empty());
    assert!(test.tree().contains("Use current revision"));
    test.change(|state| state.writes.formal.revision = state.review_revision());
    test.keys(SUBMIT);
    let (_, fields, _) = test.sent.borrow()[0].operation();
    let fields = serde_json::to_string(&fields).unwrap();
    assert!(fields.contains("newer-head"), "{fields}");
}

#[gpui::test]
fn failures_keep_the_review_and_an_uncertain_one_is_not_sent_twice(cx: &mut TestAppContext) {
    let mut test = Test::new(cx);
    open(&mut test);
    test.type_text("Keep me");
    test.keys(SUBMIT);
    let id = test.sent.borrow()[0].id;
    test.change(|state| state.writes.reject(id, "You cannot review here.".into()));
    assert!(test.open_sheet());
    assert_eq!(review(&mut test), (Event::Comment, "Keep me".into()));

    test.keys(SUBMIT);
    let id = test.sent.borrow()[1].id;
    test.change(|state| state.writes.uncertain(id));
    test.keys(SUBMIT);
    assert_eq!(test.sent.borrow().len(), 2);
    assert!(test.tree().contains("Check on GitHub…"));
    assert_eq!(review(&mut test).1, "Keep me");
}

#[gpui::test]
fn a_review_is_dropped_only_after_a_yes(cx: &mut TestAppContext) {
    let mut test = Test::new(cx);
    open(&mut test);
    // An empty review is no draft, so the window asks nothing.
    assert!(
        !test
            .view
            .read_with(test.cx, |view, _| view.state.writes.unsent())
    );
    test.type_text("Half a thought");
    test.change(|_| {});
    // The text, the outcome, "Discard review".
    test.keys("tab tab enter");
    assert!(test.tree().contains("Discard this review?"));
    test.keys("escape");
    assert_eq!(review(&mut test).1, "Half a thought");
    assert!(test.open_sheet());
    // Back on the text: "Discard review" again, then past "Cancel" to the yes.
    test.keys("tab tab enter");
    test.keys("tab tab enter");
    assert_eq!(review(&mut test).1, "");
    assert!(!test.open_sheet());
    assert!(test.sent.borrow().is_empty());
}

#[gpui::test]
fn an_author_cannot_approve_their_own_pull_request(cx: &mut TestAppContext) {
    let mut test = Test::new(cx);
    test.change(|state| state.summary.as_mut().unwrap().viewer_did_author = Some(true));
    open(&mut test);
    assert!(
        test.tree()
            .contains("Pull request authors can’t approve their own pull requests.")
    );
    test.keys("tab down");
    assert_eq!(review(&mut test).0, Event::Comment);
}
