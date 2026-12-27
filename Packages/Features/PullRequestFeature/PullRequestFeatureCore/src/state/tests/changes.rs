use super::*;
use crate::{
    document,
    review::{Attempt, Event, LifecycleChange, Phase, Selection, Side, Target},
    sheet::sheet,
};

/// Both sections loaded, with the reply and one top-level comment written by the viewer.
fn loaded(suffix: &str) -> State {
    let mut state = open(suffix);
    for _ in 0..4 {
        for read in state.drain() {
            let mut value = response(&read);
            for list in [value["nodes"].as_array_mut()].into_iter().flatten() {
                for row in list {
                    let own = matches!(row["id"].as_str(), Some("thread-reply" | "issue-99"));
                    row["viewerDidAuthor"] = json!(own);
                    row["viewerCanDelete"] = json!(true);
                }
            }
            state.complete(read, Ok(value));
        }
        if state
            .replies
            .get("thread-3")
            .is_some_and(|list| list.paging.next.is_some())
        {
            state.next(Resource::Replies("thread-3".into()));
        }
        if state
            .file_replies
            .get("thread-3")
            .is_some_and(|list| list.paging.next.is_some())
        {
            state.next(Resource::FileReplies("thread-3".into()));
        }
        if state.activity.paging.next.is_some() {
            state.next(Resource::Activity);
        }
    }
    state
}

fn finish(state: &mut State, attempt: &Attempt, value: Value) {
    let outcome = attempt.outcome(value).unwrap();
    state.apply_review_receipt(attempt, outcome);
}

#[test]
fn deleting_needs_authorship_and_permission_from_github() {
    let mut state = loaded("");
    assert!(state.delete_comment("thread-root").is_none());
    assert!(state.delete_comment("issue-1").is_none());
    assert!(state.delete_comment("missing").is_none());
    for row in &mut state.activity.rows {
        row.viewer_can_delete = Some(false);
    }
    assert!(state.delete_comment("issue-99").is_none());
}

#[test]
fn a_deleted_comment_leaves_after_confirmation_and_stays_after_a_failure() {
    let mut state = loaded("");
    let attempt = state.delete_comment("issue-99").unwrap();
    assert_eq!(
        attempt.operation(),
        (
            "deleteComment",
            json!({"commentID":"issue-99"}),
            "acknowledged"
        )
    );
    // One write at a time, including a repeated Delete.
    assert!(state.delete_comment("issue-99").is_none());
    assert!(state.is_deleting("issue-99"));
    let row = |state: &State| {
        let value = document::conversation(state, false, |_| String::new());
        let rows = value["rows"].as_array().unwrap().clone();
        rows.into_iter().find(|row| row["id"] == "issue-99")
    };
    assert_eq!(row(&state).unwrap()["isDeleting"], true);

    state
        .writes
        .reject(attempt.id, "GitHub denied this change.".into());
    assert!(state.writes.failed);
    assert_eq!(
        state.writes.message.as_deref(),
        Some("Couldn’t delete the comment. GitHub denied this change.")
    );
    assert_eq!(row(&state).unwrap()["isDeleting"], false);

    let attempt = state.delete_comment("issue-99").unwrap();
    finish(&mut state, &attempt, Value::Null);
    assert!(row(&state).is_none());
    assert_eq!(state.writes.phase(), None);
}

#[test]
fn deleting_the_last_comment_removes_its_thread_from_both_sections() {
    let mut state = loaded("");
    state.select_section(Section::Files);
    for _ in 0..3 {
        next_batch(&mut state);
    }
    for list in [&mut state.replies, &mut state.file_replies] {
        let list = list.get_mut("thread-3").unwrap();
        list.paging.next = None;
        list.rows.truncate(1);
        list.rows[0].viewer_did_author = Some(true);
        list.rows[0].viewer_can_delete = Some(true);
    }
    let id = state.file_replies["thread-3"].rows[0].id.clone();
    let attempt = state.delete_comment(&id).unwrap();
    finish(&mut state, &attempt, Value::Null);
    assert!(state.file_threads.rows.is_empty() && state.threads.rows.is_empty());
    assert!(state.file_replies.is_empty() && state.replies.is_empty());
}

#[test]
fn deleting_a_root_comment_loads_the_replies_that_remain() {
    let mut state = open("");
    next_batch(&mut state);
    let list = state.replies.get_mut("thread-3").unwrap();
    assert!(list.paging.next.is_some());
    list.rows[0].viewer_did_author = Some(true);
    list.rows[0].viewer_can_delete = Some(true);
    state.drain();
    let attempt = state.delete_comment("thread-root").unwrap();
    finish(&mut state, &attempt, Value::Null);
    assert_eq!(state.threads.rows.len(), 1);
    let read = find(&mut state, &Resource::Replies("thread-3".into()));
    assert_eq!(read.after, None);
}

#[test]
fn lifecycle_offers_only_the_fitting_permitted_change() {
    let mut state = loaded("");
    assert_eq!(state.lifecycle_change(), None);
    let summary = state.summary.as_mut().unwrap();
    summary.viewer_did_author = Some(true);
    assert_eq!(
        state.lifecycle_change(),
        Some(LifecycleChange::ConvertToDraft)
    );
    let cases: [fn(&mut Summary); 4] = [
        |summary| summary.viewer_can_update = Some(false),
        |summary| summary.is_archived = Some(true),
        |summary| summary.state = "MERGED".into(),
        |summary| summary.viewer_did_author = Some(false),
    ];
    for change in cases {
        let original = state.summary.clone();
        change(state.summary.as_mut().unwrap());
        assert_eq!(state.lifecycle_change(), None);
        assert!(state.change_lifecycle().is_none());
        state.summary = original;
    }
    state.summary.as_mut().unwrap().is_draft = true;
    assert_eq!(
        state.lifecycle_change(),
        Some(LifecycleChange::ReadyForReview)
    );
}

#[test]
fn lifecycle_changes_after_confirmation_and_never_replays_a_lost_response() {
    let mut state = loaded("/files");
    let summary = state.summary.as_mut().unwrap();
    summary.viewer_did_author = Some(true);
    summary.is_draft = true;
    let id = summary.id.clone();
    let status = |draft: bool| json!({"id":id,"state":"OPEN","isDraft":draft});

    let attempt = state.change_lifecycle().unwrap();
    assert_eq!(
        attempt.operation(),
        (
            "updateLifecycle",
            json!({"action":"readyForReview","expected":status(true)}),
            "lifecycle"
        )
    );
    assert!(state.change_lifecycle().is_none());
    assert!(attempt.outcome(status(true)).is_none());
    assert!(
        attempt
            .outcome(json!({"id":"other","state":"OPEN","isDraft":false}))
            .is_none()
    );

    state.writes.uncertain(attempt.id);
    assert!(state.change_lifecycle().is_none());
    assert_eq!(state.writes.check().unwrap().id, attempt.id);
    assert_eq!(state.writes.phase(), Some(Phase::Checking));
    assert!(attempt.left_unchanged(&status(true)));
    assert!(!attempt.left_unchanged(&status(false)));
    state.writes.unchanged(attempt.id);
    assert!(state.summary.as_ref().unwrap().is_draft && state.writes.failed);

    let attempt = state.change_lifecycle().unwrap();
    finish(&mut state, &attempt, status(false));
    assert!(!state.summary.as_ref().unwrap().is_draft);
    assert!(!state.writes.failed);
    assert_eq!(
        state.lifecycle_change(),
        Some(LifecycleChange::ConvertToDraft)
    );
    find(&mut state, &Resource::Summary);
    state.select_section(Section::Conversation);
    find(&mut state, &Resource::Activity);
}

fn add_pending(state: &mut State, body: &str) {
    let revision = state.review_revision().unwrap();
    state.writes.open(Target::Line {
        selection: Selection {
            path: "Sources/Branches.swift".into(),
            start: 3,
            end: 3,
            start_side: Side::Right,
            end_side: Side::Right,
        },
        revision,
    });
    state.writes.edit_body(body.into());
    state.add_review_annotation();
}

#[test]
fn the_review_panel_shows_read_only_pending_comments_and_explains_own_pull_requests() {
    let mut state = loaded("/files");
    state.viewer = Some("octo-reviewer".into());
    add_pending(&mut state, "Keep this short.");
    state.writes.open(Target::Review);
    let panel = sheet(&state);
    assert_eq!(panel["canSubmit"], true);
    let review = &panel["review"];
    assert_eq!(review["canDiscard"], true);
    let item = &review["pending"][0];
    assert_eq!(item["line"], "Line 3");
    assert_eq!(item["comment"]["author"], "octo-reviewer");
    assert_eq!(item["comment"]["badges"], json!(["Pending"]));
    assert_eq!(item["comment"]["url"], Value::Null);
    let rows = item["rows"].as_array().unwrap();
    assert_eq!(rows.len(), 4);
    assert_eq!(rows[1]["kind"], "deletion");
    assert_eq!(rows[3]["text"], "    let branchName: String");
    assert!(
        review["choices"]
            .as_array()
            .unwrap()
            .iter()
            .all(|choice| choice["enabled"] == true)
    );

    state.summary.as_mut().unwrap().viewer_did_author = Some(true);
    let choices = sheet(&state)["review"]["choices"].clone();
    assert_eq!(choices[0]["enabled"], true);
    assert_eq!(choices[1]["enabled"], false);
    assert_eq!(
        choices[1]["detail"],
        "Pull request authors can’t approve their own pull requests."
    );
    assert_eq!(choices[2]["enabled"], false);
}

#[test]
fn discarding_drops_the_review_unless_github_may_have_it() {
    let mut state = loaded("/files");
    add_pending(&mut state, "First");
    // Commenting on the same line edits the pending comment.
    let selection = state.writes.formal.annotations[0].selection.clone();
    let revision = state.review_revision().unwrap();
    let line = Target::Line {
        selection,
        revision,
    };
    state.writes.open(line.clone());
    assert_eq!(state.writes.body(&line), "First");
    state.writes.dismiss();

    state.discard_review();
    assert_eq!(state.writes.formal.annotations.len(), 1);
    state.writes.open(Target::Review);
    state.writes.edit_body("Summary".into());
    state.writes.formal.event = Event::Approve;
    let attempt = state.submit_review_draft().unwrap();
    state.discard_review();
    state.writes.uncertain(attempt.id);
    state.discard_review();
    assert_eq!(state.writes.formal.annotations.len(), 1);
    state.writes.check();
    state.writes.uncertain(attempt.id);
    let receipt = json!({"id":"r","kind":"PullRequestReview","state":"APPROVED","body":"Summary","createdAt":1.0});
    finish(&mut state, &attempt, receipt);
    assert!(state.writes.formal.is_empty());

    add_pending(&mut state, "Second");
    state.writes.open(Target::Review);
    let version = state.files_version;
    state.discard_review();
    assert!(state.writes.formal.is_empty() && state.writes.composer.is_none());
    assert!(state.files_version > version && state.inline_review_annotations().is_empty());
}
