//! The question before a merge.

use super::*;
use pull_request_feature_core::review::{MergeAction, MergeMethod};

/// An open pull request that the person may merge in the given ways.
fn able(state: &mut State, methods: [bool; 3], change: impl FnOnce(&mut State)) {
    let [merge, squash, rebase] = methods;
    let summary = state.summary.as_mut().unwrap();
    summary.state = "OPEN".into();
    summary.is_draft = false;
    summary.mergeable = "MERGEABLE".into();
    summary.merge_state_status = Some("CLEAN".into());
    summary.is_merge_queue_enabled = Some(false);
    summary.repository = serde_json::from_value(serde_json::json!({
        "viewerPermission": "WRITE", "mergeCommitAllowed": merge,
        "squashMergeAllowed": squash, "rebaseMergeAllowed": rebase,
        "autoMergeAllowed": true,
    }))
    .ok();
    change(state);
}

/// Opens the question as the "Squash and merge" button does.
fn open(test: &mut Test<'_>) {
    test.change(|state| {
        able(state, [false, true, false], |_| {});
        let request = state.merge_request(MergeAction::Merge {}, MergeMethod::Squash, false);
        state.open_merge(request.expect("a pull request that can be merged"));
    });
}

/// Shows the Merge status section, with the keys on the page.
fn panel(test: &mut Test<'_>, methods: [bool; 3], change: impl FnOnce(&mut State)) {
    test.change(|state| {
        able(state, methods, change);
        state.select_section(Section::Merge);
    });
    test.view
        .update_in(test.cx, |view, window, cx| view.focus(window, cx));
    test.cx.run_until_parked();
}

/// Presses Tab until the control with this name has the keys.
fn reach(test: &mut Test<'_>, name: &str) {
    for _ in 0..40 {
        test.keys("tab");
        let tree: serde_json::Value = serde_json::from_str(&test.tree()).unwrap();
        let focused = tree["gpui_focus"].as_str().unwrap_or_default();
        if tree["nodes"][focused]["aria"]["label"] == name {
            return;
        }
    }
    panic!("no key reaches {name}");
}

fn head(test: &mut Test<'_>) -> String {
    test.view.read_with(test.cx, |view, _| {
        let summary = view.state.summary.as_ref().unwrap();
        summary.head_ref_oid.clone().unwrap()
    })
}

/// The only change that went out, after the question said yes.
fn confirmed(test: &mut Test<'_>) -> serde_json::Value {
    assert!(test.sent.borrow().is_empty(), "nothing before the yes");
    test.keys("tab tab enter");
    let sent = test.sent.borrow();
    assert_eq!(sent.len(), 1);
    let (tag, fields, _) = sent[0].operation();
    assert_eq!(tag, "merge");
    fields["_0"].clone()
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
    // A check reads the pull request. A second merge would be Sending.
    let phase = test
        .view
        .read_with(test.cx, |view, _| view.state.writes.phase());
    assert_eq!(phase, Some(Phase::Checking));
    let sent = test.sent.borrow();
    assert_eq!(sent.len(), 2);
    assert_eq!(sent[1].id, id, "a check of the same change, not a new one");
    assert_eq!(sent[1].confirmation().unwrap().0, "summary");
}

#[gpui::test]
fn turning_auto_merge_on_and_off_asks_first(cx: &mut TestAppContext) {
    let mut test = Test::new(cx);
    panel(&mut test, [false, true, false], |state| {
        let summary = state.summary.as_mut().unwrap();
        summary.merge_state_status = Some("BLOCKED".into());
        summary.viewer_can_enable_auto_merge = Some(true);
    });
    reach(&mut test, "Enable auto-merge");
    test.keys("enter");
    assert!(test.open_sheet());
    let request = confirmed(&mut test);
    assert_eq!(
        request["action"],
        serde_json::json!({"enableAutoMerge": {}})
    );
    assert_eq!(request["expectedHeadOID"], head(&mut test));

    test.sent.borrow_mut().clear();
    test.change(|state| {
        state.writes = Default::default();
    });
    panel(&mut test, [false, true, false], |state| {
        let summary = state.summary.as_mut().unwrap();
        summary.merge_state_status = Some("BLOCKED".into());
        summary.viewer_can_disable_auto_merge = Some(true);
        summary.auto_merge_request =
            serde_json::from_value(serde_json::json!({"mergeMethod": "SQUASH"})).ok();
    });
    reach(&mut test, "Disable auto-merge");
    test.keys("enter");
    assert!(test.open_sheet());
    let request = confirmed(&mut test);
    assert_eq!(
        request["action"],
        serde_json::json!({"disableAutoMerge": {}})
    );
}

#[gpui::test]
fn the_method_that_the_keys_choose_is_asked_and_sent(cx: &mut TestAppContext) {
    let mut test = Test::new(cx);
    panel(&mut test, [true, true, true], |_| {});
    reach(&mut test, "Choose merge method");
    // A menu closes in a window that is not active.
    test.cx.update(|window, _| window.activate_window());
    test.cx.run_until_parked();
    // Nothing is marked when the menu opens: the third Down marks Rebase.
    test.keys("enter");
    test.keys("down down down enter");
    reach(&mut test, "Rebase and merge");
    test.keys("enter");
    assert!(test.tree().contains("AlertDialog"));
    assert!(test.tree().contains("Rebase and merge"));
    assert_eq!(confirmed(&mut test)["method"], "REBASE");
}
