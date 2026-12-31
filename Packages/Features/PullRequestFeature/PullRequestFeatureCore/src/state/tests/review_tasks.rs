//! The task boxes of a review body.

use super::*;

#[test]
fn a_review_body_offers_its_task_boxes_and_no_delete() {
    let mut state = loaded("");
    let body = "- [ ] **Start the next round now**";
    let review = |state: &State| {
        let value = document::conversation(state, false, |_| String::new());
        let rows = value["rows"].as_array().unwrap().clone();
        rows.into_iter()
            .find(|row| row["id"] == "review-7")
            .unwrap()
    };
    let row = state
        .activity
        .rows
        .iter_mut()
        .find(|row| row.id == "review-7")
        .unwrap();
    row.body = body.into();
    row.viewer_did_author = Some(true);
    row.viewer_can_delete = Some(true);
    assert_eq!(review(&state)["canEditTasks"], false);
    assert!(state.set_task("review-7", 2, true, body).is_none());
    state
        .activity
        .rows
        .iter_mut()
        .for_each(|row| row.viewer_can_update = Some(true));
    assert_eq!(review(&state)["canDelete"], false);

    let attempt = state
        .set_task_number("review-7", 0, true, &[false])
        .unwrap();
    assert_eq!(state.pending_task("review-7"), Some((0, true)));
    let updated = body.replace("[ ]", "[x]");
    assert_eq!(
        attempt.operation(),
        (
            "updateComment",
            json!({"_0":{"id":"review-7","pullRequestID":"PR_viewer_fixture","kind":"PullRequestReview"},
                "body":updated,"expected":{"body":body,"lastEditedAt":null}}),
            "comment"
        )
    );
    assert_eq!(
        attempt.confirmation().unwrap().1["_0"]["kind"],
        "PullRequestReview"
    );
    finish(
        &mut state,
        &attempt,
        json!({"id":"review-7","body":updated,"bodyHTML":null,"url":"https://github.com/r",
            "createdAt":1.0,"lastEditedAt":9.0}),
    );
    assert_eq!(review(&state)["tasks"][0]["checked"], true);
    assert_eq!(state.pending_task("review-7"), None);
}
