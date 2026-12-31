use super::*;
use crate::{
    document,
    review::{Attempt, Event, LifecycleChange, Phase, Selection, Side, Target},
    sheet::sheet,
};

#[path = "review_tasks.rs"]
mod review_tasks;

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
fn lifecycle_offers_only_the_fitting_permitted_changes() {
    use LifecycleChange::*;
    let mut state = loaded("");
    assert_eq!(state.lifecycle_changes(), []);
    assert!(state.change_lifecycle(ConvertToDraft).is_none());
    let base = state.summary.clone().unwrap();
    let mut offered = |change: fn(&mut Summary)| {
        let mut summary = base.clone();
        summary.viewer_can_close = Some(true);
        summary.viewer_can_reopen = Some(true);
        summary.repository = Some(ReviewRepository {
            is_archived: None,
            viewer_permission: Some("WRITE".into()),
            ..Default::default()
        });
        change(&mut summary);
        state.summary = Some(summary);
        state.lifecycle_changes()
    };
    assert_eq!(offered(|_| ()), [ConvertToDraft, Close, Archive, Lock]);
    assert_eq!(
        offered(|summary| {
            summary.is_draft = true;
            summary.locked = Some(true);
        }),
        [ReadyForReview, Close, Archive, Unlock]
    );
    assert_eq!(
        offered(|summary| summary.viewer_can_update = Some(false)),
        [Close, Archive, Lock]
    );
    assert_eq!(
        offered(|summary| summary.state = "CLOSED".into()),
        [Reopen, Archive, Lock]
    );
    assert_eq!(offered(|summary| summary.state = "MERGED".into()), [Lock]);
    assert_eq!(
        offered(|summary| summary.is_archived = Some(true)),
        [Unarchive]
    );
    assert_eq!(
        offered(|summary| {
            summary.viewer_did_author = Some(true);
            summary.repository = None;
        }),
        [ConvertToDraft, Close]
    );
    assert_eq!(
        offered(|summary| {
            summary.viewer_can_close = Some(false);
            summary.repository.as_mut().unwrap().viewer_permission = Some("TRIAGE".into());
        }),
        [Archive]
    );
}

#[test]
fn lifecycle_changes_after_confirmation_and_never_replays_a_lost_response() {
    use LifecycleChange::{ConvertToDraft, ReadyForReview};
    let mut state = loaded("/files");
    let summary = state.summary.as_mut().unwrap();
    summary.viewer_did_author = Some(true);
    summary.is_draft = true;
    let id = summary.id.clone();
    let status = |draft: bool| json!({"id":id,"state":"OPEN","isDraft":draft,"isArchived":false,"locked":false});

    let attempt = state.change_lifecycle(ReadyForReview).unwrap();
    assert_eq!(
        attempt.operation(),
        (
            "updateLifecycle",
            json!({"action":"readyForReview","expected":status(true)}),
            "lifecycle"
        )
    );
    assert!(state.change_lifecycle(ReadyForReview).is_none());
    assert!(attempt.outcome(status(true)).is_none());
    assert!(
        attempt
            .outcome(json!({"id":"other","state":"OPEN","isDraft":false}))
            .is_none()
    );

    state.writes.uncertain(attempt.id);
    assert!(state.change_lifecycle(ReadyForReview).is_none());
    assert_eq!(state.writes.check().unwrap().id, attempt.id);
    assert_eq!(state.writes.phase(), Some(Phase::Checking));
    assert!(attempt.left_unchanged(&status(true)));
    assert!(!attempt.left_unchanged(&status(false)));
    state.writes.unchanged(attempt.id);
    assert!(state.summary.as_ref().unwrap().is_draft && state.writes.failed);

    let attempt = state.change_lifecycle(ReadyForReview).unwrap();
    finish(&mut state, &attempt, status(false));
    assert!(!state.summary.as_ref().unwrap().is_draft);
    assert!(!state.writes.failed);
    assert_eq!(state.lifecycle_changes(), [ConvertToDraft]);
    find(&mut state, &Resource::Summary);
    state.select_section(Section::Conversation);
    find(&mut state, &Resource::Activity);
}

#[test]
fn a_change_keeps_the_timeline_until_conversation_reads_it_again() {
    let mut state = loaded("/files");
    state.summary.as_mut().unwrap().repository = Some(ReviewRepository {
        viewer_permission: Some("ADMIN".into()),
        ..Default::default()
    });
    state.select_section(Section::Conversation);
    run(state.drain(), &mut state);
    assert!(state.activity.paging.loaded);
    state.select_section(Section::Files);
    state.drain();
    let rows = state.activity.rows.len();

    let attempt = state.change_lifecycle(LifecycleChange::Lock).unwrap();
    let status = json!({"id":"PR_viewer_fixture","state":"OPEN","isDraft":false,"isArchived":false,"locked":true});
    finish(&mut state, &attempt, status);
    // The count of the tab stays, and nothing is read for a tab that does not show.
    assert!(state.activity.paging.loaded);
    assert_eq!(state.activity.rows.len(), rows);
    let read = |state: &mut State| {
        let reads = state.drain();
        reads.iter().any(|read| read.resource == Resource::Activity)
    };
    assert!(!read(&mut state));
    state.select_section(Section::Conversation);
    assert!(read(&mut state));
}

#[test]
fn locking_and_archiving_confirm_their_own_flags() {
    use LifecycleChange::{Archive, Lock, Unarchive, Unlock};
    let mut state = loaded("");
    state.summary.as_mut().unwrap().repository = Some(ReviewRepository {
        is_archived: None,
        viewer_permission: Some("ADMIN".into()),
        ..Default::default()
    });
    let status = |state: &str, archived: bool, locked: bool| json!({"id":"PR_viewer_fixture","state":state,"isDraft":false,"isArchived":archived,"locked":locked});
    let attempt = state.change_lifecycle(Lock).unwrap();
    assert!(attempt.outcome(status("OPEN", false, false)).is_none());
    finish(&mut state, &attempt, status("OPEN", false, true));
    assert_eq!(state.lifecycle_changes().last(), Some(&Unlock));
    let attempt = state.change_lifecycle(Archive).unwrap();
    assert!(attempt.left_unchanged(&status("OPEN", false, true)));
    finish(&mut state, &attempt, status("CLOSED", true, true));
    assert_eq!(state.lifecycle_changes(), [Unarchive]);
}

#[test]
fn a_task_change_needs_edit_permission_and_the_shown_text() {
    let mut state = loaded("");
    let body = "Intro\n\n- [ ] one\n- [x] two";
    let row = |state: &State, id: &str| {
        let value = document::conversation(state, false, |_| String::new());
        let rows = value["rows"].as_array().unwrap().clone();
        rows.into_iter().find(|row| row["id"] == id).unwrap()
    };
    state.summary.as_mut().unwrap().body = body.into();
    assert!(state.set_task("summary", 10, true, body).is_none());
    assert_eq!(row(&state, "summary")["canEditTasks"], false);
    state.summary.as_mut().unwrap().viewer_can_update = Some(true);
    assert_eq!(
        row(&state, "summary")["tasks"],
        json!([{"offset":10,"checked":false},{"offset":20,"checked":true}])
    );
    assert!(state.set_task("summary", 10, true, "Older text").is_none());
    assert!(state.set_task("summary", 10, false, body).is_none());
    // A press on a body with other states than the shown ones changes nothing.
    assert!(
        state
            .set_task_number("summary", 0, true, &[false])
            .is_none()
    );
    assert!(
        state
            .set_task_number("summary", 0, true, &[true, true])
            .is_none()
    );
    assert_eq!(state.pending_task("summary"), None);
    let attempt = state
        .set_task_number("summary", 0, true, &[false, true])
        .unwrap();
    assert_eq!(state.pending_task("summary"), Some((0, true)));
    assert_eq!(state.pending_task("issue-1"), None);
    assert_eq!(
        attempt.operation(),
        (
            "setDescriptionTask",
            json!({"offset":10,"checked":true,"expectedBody":body}),
            "description"
        )
    );
    let pending = row(&state, "summary");
    assert_eq!(pending["isUpdatingTasks"], true);
    assert_eq!(pending["canEditTasks"], false);
    assert!(attempt.left_unchanged(&json!({"body":body})));
    let updated = body.replace("[ ]", "[x]");
    let value = json!({"id":"PR_viewer_fixture","body":updated,"bodyHTML":"<p>new</p>"});
    finish(&mut state, &attempt, value);
    assert_eq!(state.summary.as_ref().unwrap().body, updated);
    find(&mut state, &Resource::Summary);

    // A comment sends its whole text with the version that the viewer saw.
    let comment = state
        .activity
        .rows
        .iter_mut()
        .find(|row| row.id == "issue-1")
        .unwrap();
    comment.body = body.into();
    comment.last_edited_at = Some(7.);
    assert!(state.set_task("issue-1", 20, false, body).is_none());
    state
        .activity
        .rows
        .iter_mut()
        .for_each(|row| row.viewer_can_update = Some(true));
    let attempt = state.set_task("issue-1", 20, false, body).unwrap();
    let updated = body.replace("[x]", "[ ]");
    assert_eq!(
        attempt.operation(),
        (
            "updateComment",
            json!({"_0":{"id":"issue-1","pullRequestID":"PR_viewer_fixture","kind":"IssueComment"},
                "body":updated,"expected":{"body":body,"lastEditedAt":7.0}}),
            "comment"
        )
    );
    state
        .writes
        .reject(attempt.id, "GitHub denied this change.".into());
    assert_eq!(row(&state, "issue-1")["tasks"][1]["checked"], true);
    let attempt = state.set_task("issue-1", 20, false, body).unwrap();
    finish(
        &mut state,
        &attempt,
        json!({"id":"issue-1","body":updated,"bodyHTML":null,"lastEditedAt":9.0}),
    );
    assert_eq!(row(&state, "issue-1")["tasks"][1]["checked"], false);
}

#[test]
fn the_conversation_loads_every_page_and_lists_the_newest_event_first() {
    let mut state = open("");
    for _ in 0..3 {
        next_batch(&mut state);
    }
    assert!(state.activity.paging.next.is_none());
    let value = document::conversation(&state, false, |_| String::new());
    let ids: Vec<_> = value["rows"]
        .as_array()
        .unwrap()
        .iter()
        .map(|row| row["id"].as_str().unwrap().to_owned())
        .collect();
    assert_eq!(
        ids,
        ["summary", "issue-99", "review-7", "thread-root", "issue-1"]
    );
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
