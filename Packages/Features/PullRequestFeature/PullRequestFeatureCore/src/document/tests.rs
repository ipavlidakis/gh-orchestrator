use super::*;
use crate::{
    fixture::response,
    review::{Selection, Side, Target},
    state::Resource,
};
use gh_presentation::Link;

#[test]
fn pending_annotations_bind_to_the_exact_side_and_ignore_stale_removals() {
    let mut state =
        State::new(Link::parse("https://github.com/octo-labs/workbench/pull/42/files").unwrap());
    for _ in 0..2 {
        for read in state.drain() {
            let result = response(&read);
            state.complete(read, Ok(result));
        }
    }
    let path = "Sources/Branches.swift".to_owned();
    let paths = vec![path.clone()];
    let revision = state.review_revision().unwrap();
    let add = |state: &mut State, start, end, side, body: &str| {
        state.writes.open(Target::Line {
            selection: Selection {
                path: path.clone(),
                start,
                end,
                start_side: side,
                end_side: side,
            },
            revision: revision.clone(),
        });
        state.writes.edit_body(body.to_owned());
        state.add_review_annotation();
    };
    add(&mut state, 2, 2, Side::Left, "Old line");
    add(&mut state, 2, 3, Side::Right, "New range");
    let retired = state.writes.formal.annotations[1].id;
    add(&mut state, 2, 3, Side::Right, "Replacement range");
    let current = state.writes.formal.annotations[1].id;
    assert_ne!(retired, current);
    let (slots, cards) = inline_threads(&state, &paths, |_| String::new());
    let published_slots = slots.len() - 2;
    assert_eq!(slots[published_slots]["line"], 2);
    assert_eq!(slots[published_slots]["side"], "deletions");
    assert_eq!(slots[published_slots + 1]["line"], 3);
    assert_eq!(slots[published_slots + 1]["side"], "additions");
    assert!(cards[published_slots].thread_id.is_none());
    assert_eq!(cards[published_slots + 1].location, "R2 to R3");
    assert_eq!(
        cards[published_slots + 1].comments[0].body,
        "Replacement range"
    );
    state.remove_inline_annotation(retired);
    assert_eq!(state.writes.formal.annotations.len(), 2);
    state.remove_inline_annotation(current);
    assert_eq!(state.writes.formal.annotations.len(), 1);
    let (slots, _) = inline_threads(&state, &paths, |_| String::new());
    assert_eq!(slots.len(), published_slots + 1);

    state.writes.open(Target::Review);
    let draft_id = state.writes.formal.annotations[0].id;
    let sheet = crate::sheet::sheet(&state);
    let pending = sheet["review"]["pending"].as_array().unwrap();
    assert_eq!(pending.len(), 1);
    assert_eq!(pending[0]["comment"]["id"], json!(draft_id.to_string()));
    let attempt = state.submit_review_draft().unwrap();
    assert!(
        attempt.operation().1["_0"]["annotations"][0]
            .get("id")
            .is_none()
    );
    state.remove_inline_annotation(draft_id);
    assert_eq!(state.writes.formal.annotations.len(), 1);
    state.writes.reject(attempt.id, "Fixture rejection".into());

    state.refresh();
    let summary = state
        .drain()
        .into_iter()
        .find(|read| read.resource == Resource::Summary)
        .unwrap();
    let mut value = response(&summary);
    value["headRefOid"] = json!("d7eaebdb9ec839e6afc56afe438b07cdc41350a5");
    state.complete(summary, Ok(value));
    state.remove_inline_annotation(draft_id);
    assert!(state.inline_review_annotations().is_empty());
    assert_eq!(state.writes.formal.annotations[0].id, draft_id);
}

#[test]
fn inline_review_and_replies_bind_to_file_side_line_and_catalog_revision() {
    let mut state =
        State::new(Link::parse("https://github.com/octo-labs/workbench/pull/42/files").unwrap());
    let initial = state.drain();
    assert!(
        initial
            .iter()
            .all(|read| matches!(read.resource, Resource::Summary | Resource::Files))
    );
    for read in initial {
        let value = response(&read);
        state.complete(read, Ok(value));
    }
    let paths = vec!["Sources/Branches.swift".to_owned()];
    let reads = state.drain();
    let scoped_threads = reads
        .iter()
        .find(|read| read.resource == Resource::FileThreads)
        .unwrap();
    let value = response(scoped_threads);
    state.complete(scoped_threads.clone(), Ok(value));
    let (annotations, cards) = inline_threads(&state, &paths, |_| "recently".into());
    assert_eq!(
        annotations,
        vec![json!({
            "id": "file-thread:thread-3",
            "path": "Sources/Branches.swift",
            "line": 2,
            "side": "additions"
        })]
    );
    assert_eq!(cards[0].heading, "Comment on line");
    assert_eq!(cards[0].location, "R2");
    assert_eq!(cards[0].label, "Comment on new line 2");
    assert_eq!(
        cards[0].comments[0].body,
        "Can we keep the branch name in the cached snapshot?"
    );
    assert!(cards[0].has_more);
    assert!(state.threads.rows.is_empty());

    state.next(Resource::FileReplies("thread-3".into()));
    let pending_reply = state.drain().pop().unwrap();
    assert_eq!(pending_reply.after.as_deref(), Some("reply-2"));
    let value = response(&pending_reply);
    state.complete(pending_reply.clone(), Ok(value.clone()));
    let (_, cards) = inline_threads(&state, &paths, |_| "recently".into());
    assert_eq!(cards[0].comments.len(), 2);
    assert!(!cards[0].has_more);

    state.refresh();
    let summary = state
        .drain()
        .into_iter()
        .find(|read| read.resource == Resource::Summary)
        .unwrap();
    let mut new_revision = response(&summary);
    new_revision["headRefOid"] = json!("d7eaebdb9ec839e6afc56afe438b07cdc41350a5");
    state.complete(summary, Ok(new_revision));
    state.complete(pending_reply, Ok(value));
    state.complete(scoped_threads.clone(), Ok(response(scoped_threads)));
    let (annotations, cards) = inline_threads(&state, &paths, |_| "recently".into());
    assert!(annotations.is_empty());
    assert!(cards.is_empty());
}

#[test]
fn comment_badges_and_delete_follow_the_server_fields() {
    let mut state =
        State::new(Link::parse("https://github.com/octo-labs/workbench/pull/42/files").unwrap());
    let mut comment: super::super::wire::Comment = serde_json::from_value(json!({
        "id":"c","body":"b","url":"https://github.com/c","createdAt":1.0,
        "author":{"login":"fixture-maintainer","avatarUrl":"https://avatars.githubusercontent.com/u/1"},
        "authorAssociation":"CONTRIBUTOR"
    }))
    .unwrap();
    // The signed-in login alone never permits a deletion.
    state.viewer = Some("fixture-maintainer".into());
    let card = inline::published(&state, &comment, &|_| "now".into());
    assert_eq!(card.badges, ["Contributor"]);
    assert!(!card.can_delete);
    let summary = state.drain().remove(0);
    let value = response(&summary);
    state.complete(summary, Ok(value));
    comment.viewer_did_author = Some(true);
    assert!(!inline::published(&state, &comment, &|_| String::new()).can_delete);
    comment.viewer_can_delete = Some(true);
    let card = inline::published(&state, &comment, &|_| String::new());
    assert_eq!(card.badges, ["Contributor", "Author"]);
    assert!(card.can_delete);
}

#[test]
fn a_delayed_summary_allows_line_comments() {
    let mut state =
        State::new(Link::parse("https://github.com/octo-labs/workbench/pull/42/files").unwrap());
    let summary = state
        .drain()
        .into_iter()
        .find(|read| read.resource == Resource::Summary)
        .unwrap();
    assert!(!can_comment(&state));
    let value = response(&summary);
    state.complete(summary, Ok(value));
    assert!(can_comment(&state));
}

#[test]
fn a_line_comment_belongs_to_the_text_that_the_person_saw() {
    use crate::review::{Selection, Side};
    let mut state =
        State::new(Link::parse("https://github.com/octo-labs/workbench/pull/42/files").unwrap());
    let settle = |state: &mut State, head: &str| {
        for _ in 0..8 {
            for read in state.drain() {
                let mut value = response(&read);
                if matches!(read.resource, Resource::Summary | Resource::Files) {
                    value["headRefOid"] = head.into();
                }
                state.complete(read, Ok(value));
            }
        }
    };
    settle(&mut state, "h1");
    let selection = Selection {
        path: "Sources/Branches.swift".into(),
        start: 3,
        end: 3,
        start_side: Side::Right,
        end_side: Side::Right,
    };
    state.open_line_comment(selection.clone(), "@@ -1 +1,9 @@ another text");
    assert!(state.writes.composer.is_none());
    let seen = state.patches[0].patch.clone().unwrap();
    state.open_line_comment(selection, &seen);
    assert!(state.writes.composer.is_some());
    state.writes.edit_body("A comment".into());
    assert!(state.can_submit_review_draft());

    // The open sheet belongs to the old head commit.
    state.refresh_window();
    settle(&mut state, "h2");
    assert!(!state.can_submit_review_draft());
    assert!(state.submit_review_draft().is_none());
    state.add_review_annotation();
    assert!(state.writes.formal.annotations.is_empty());
}

#[test]
fn the_subtitle_says_who_did_what_in_every_state() {
    let mut state =
        State::new(Link::parse("https://github.com/octo-labs/workbench/pull/42").unwrap());
    for read in state.drain() {
        let result = response(&read);
        state.complete(read, Ok(result));
    }
    let mut summary = state.summary.clone().unwrap();
    summary.author = None;
    summary.timeline_commits =
        serde_json::from_value(serde_json::json!({"filteredCount":1})).unwrap();
    let line = |state: &State, summary: &Summary| {
        let line = subtitle(state, summary, |_| "1 day ago".into());
        let actor = line.actor.as_ref().map(|actor| actor.login.clone());
        (line.label(), actor, line.words)
    };
    let deleted = Some("Deleted user".to_owned());
    for (name, label) in [("OPEN", "Open"), ("CLOSED", "Closed")] {
        summary.state = name.into();
        summary.is_draft = false;
        assert_eq!(
            line(&state, &summary),
            (label, deleted.clone(), "wants to merge 1 commit".into())
        );
    }
    summary.state = "OPEN".into();
    summary.is_draft = true;
    assert_eq!(line(&state, &summary).0, "Draft");
    // The event of the merge is not loaded, so nobody is named.
    summary.state = "MERGED".into();
    assert_eq!(
        line(&state, &summary),
        ("Merged", None, "1 commit merged".into())
    );
    summary.timeline_commits = None;
    assert_eq!(line(&state, &summary), ("Merged", None, "Merged".into()));
    let merged = serde_json::json!({"id":"m","__typename":"MergedEvent","body":"","createdAt":1.0,
        "author":{"login":"merger","url":null}});
    state
        .activity
        .rows
        .push(serde_json::from_value(merged).unwrap());
    assert_eq!(
        line(&state, &summary),
        ("Merged", Some("merger".into()), "merged".into())
    );
}

#[test]
fn each_unusual_row_of_the_page_reads() {
    let link = Link::parse("https://github.com/octo-labs/workbench/pull/42").unwrap();
    let mut state = State::new(link);
    let url = "https://github.com/octo-labs/workbench/pull/42#x";
    for row in [
        // A deleted user, a review without a text and a commit without an account.
        json!({"id":"gone","__typename":"IssueComment","body":"Bye","createdAt":1.0,"url":url,"author":null}),
        json!({"id":"review","__typename":"PullRequestReview","body":"","createdAt":2.0,"url":url,"state":"APPROVED"}),
        json!({"id":"0123456789abcdef","__typename":"PullRequestCommit","body":"Fix","createdAt":3.0}),
    ] {
        state
            .activity
            .rows
            .push(serde_json::from_value(row).unwrap());
    }
    let comment = json!({"id":"old","body":"Old","url":url,"createdAt":4.0});
    state.threads.rows.push(
        serde_json::from_value(json!({"id":"outdated","path":"a.rs","line":null,
            "isResolved":false,"isOutdated":true,
            "comments":{"nodes":[],"pageInfo":{"hasNextPage":false,"endCursor":null}}}))
        .unwrap(),
    );
    state.replies.entry("outdated".into()).or_default().rows =
        vec![serde_json::from_value(comment).unwrap()];
    let (rows, _) = crate::document::page_rows(&state, |_| "now".into());
    let mut ids: Vec<_> = rows.iter().map(|row| row.id.as_str()).collect();
    ids.sort_unstable();
    assert_eq!(ids, ["0123456789abcdef", "gone", "old", "review"]);
    assert!(rows.iter().all(|row| row.author.is_none()));
    let old = rows.iter().find(|row| row.id == "old").unwrap();
    assert_eq!(old.file_path, "a.rs");
}

#[test]
fn a_thread_stays_below_its_review_when_other_rows_share_its_time() {
    let link = Link::parse("https://github.com/octo-labs/workbench/pull/42").unwrap();
    let mut state = State::new(link);
    let url = "https://github.com/octo-labs/workbench/pull/42#x";
    for (id, kind) in [
        ("older", "IssueComment"),
        ("review", "PullRequestReview"),
        ("newer", "IssueComment"),
    ] {
        let row = json!({"id":id,"__typename":kind,"body":"","createdAt":1.0,"url":url});
        state
            .activity
            .rows
            .push(serde_json::from_value(row).unwrap());
    }
    state.threads.rows.push(
        serde_json::from_value(json!({"id":"thread","path":"a.rs","line":1,
            "isResolved":false,"isOutdated":false,
            "comments":{"nodes":[],"pageInfo":{"hasNextPage":false,"endCursor":null}}}))
        .unwrap(),
    );
    let comment = json!({"id":"root","body":"","url":url,"createdAt":1.0,
        "pullRequestReview":{"id":"review"}});
    state.replies.entry("thread".into()).or_default().rows =
        vec![serde_json::from_value(comment).unwrap()];
    let (rows, _) = crate::document::page_rows(&state, |_| "now".into());
    let ids: Vec<_> = rows.iter().map(|row| row.id.as_str()).collect();
    assert_eq!(ids, ["newer", "review", "root", "older"]);
}
