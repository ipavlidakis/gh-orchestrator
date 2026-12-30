//! The question before a merge.

use super::*;
use pull_request_feature_core::review::{MergeAction, MergeMethod};

/// Opens the question as the "Squash and merge" button does.
fn open(test: &mut Test<'_>) {
    test.change(|state| {
        let summary = state.summary.as_mut().unwrap();
        summary.state = "OPEN".into();
        summary.is_draft = false;
        summary.mergeable = "MERGEABLE".into();
        summary.merge_state_status = Some("CLEAN".into());
        summary.is_merge_queue_enabled = Some(false);
        summary.repository = serde_json::from_value(serde_json::json!({
            "viewerPermission": "WRITE", "squashMergeAllowed": true,
            "mergeCommitAllowed": false, "rebaseMergeAllowed": false,
            "autoMergeAllowed": false,
        }))
        .ok();
        let request = state.merge_request(MergeAction::Merge {}, MergeMethod::Squash, false);
        state.open_merge(request.expect("a pull request that can be merged"));
    });
}

#[gpui::test]
fn no_key_merges_without_going_to_the_button(cx: &mut TestAppContext) {
    let mut test = Test::new(cx);
    open(&mut test);
    let tree = test.tree();
    for name in ["AlertDialog", "Squash and merge", "Cancel"] {
        assert!(tree.contains(name), "{name}: {tree}");
    }
    // Return on the card says no, and the submit key says nothing.
    test.keys(SUBMIT);
    assert!(test.open_sheet());
    test.keys("enter");
    assert!(!test.open_sheet());
    assert!(test.sent.borrow().is_empty());

    open(&mut test);
    test.keys("tab tab enter");
    test.keys("enter");
    let sent = test.sent.borrow();
    assert_eq!(sent.len(), 1);
    let (tag, fields, _) = sent[0].operation();
    assert_eq!(tag, "merge");
    let head = test.view.read_with(test.cx, |view, _| {
        view.state.summary.as_ref().unwrap().head_ref_oid.clone()
    });
    assert_eq!(fields["_0"]["expectedHeadOID"], head.unwrap());
}

#[gpui::test]
fn a_moved_head_holds_the_merge(cx: &mut TestAppContext) {
    let mut test = Test::new(cx);
    open(&mut test);
    test.change(|state| {
        state.summary.as_mut().unwrap().head_ref_oid = Some("moved".into());
    });
    assert!(test.tree().contains("The pull request changed"));
    test.keys("tab tab enter");
    assert!(test.sent.borrow().is_empty());
}

#[gpui::test]
fn an_uncertain_merge_offers_only_the_check(cx: &mut TestAppContext) {
    let mut test = Test::new(cx);
    open(&mut test);
    test.keys("tab tab enter");
    let id = test.sent.borrow()[0].id;
    test.change(|state| state.writes.uncertain(id));
    let tree = test.tree();
    for name in ["Check on GitHub…", "Close"] {
        assert!(tree.contains(name), "{name}: {tree}");
    }
    // The check comes before Close in the order of the keys.
    test.keys("tab enter");
    let sent = test.sent.borrow();
    assert_eq!(sent.len(), 2);
    assert_eq!(sent[1].id, id, "a check of the same change, not a new one");
}
