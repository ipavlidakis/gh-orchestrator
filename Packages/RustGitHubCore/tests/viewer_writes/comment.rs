use super::*;
use gh_rust_github_core::{
    viewer::{
        ViewerComment, ViewerCommentKind, ViewerCommentTarget, ViewerCommentVersion,
        ViewerReactionContent,
    },
    viewer_writes::{
        CommentEditAdmission, CommentEditCommand, CommentEditDispatch, CommentEditFailure,
        CommentEditMutation, CommentEditNext, CommentEditOutcome, CommentEditPreflight,
        CommentEditReadback, CommentEditSubmission, ViewerWriteAdmissionError,
    },
};

const ISSUE_READ: &str = include_str!("../fixtures/viewer/comment-issue.request.json");
const REVIEW_READ: &str = include_str!("../fixtures/viewer/comment-review.request.json");
const ISSUE_EDIT: &str = include_str!("../fixtures/viewer_writes/issue-edit.request.json");
const REVIEW_EDIT: &str = include_str!("../fixtures/viewer_writes/review-edit.request.json");
const BEFORE: &str = include_str!("../fixtures/viewer/editable-comment.response.json");
const AFTER: &str = include_str!("../fixtures/viewer_writes/comment-edit.response.json");
const BODY: &str = "Review / \"quoted\"\nCafe\u{301}";
const ORIGINAL: &str = "Cafe\u{301}\nLatest text";
const ORIGINAL_TIME: &str = "2026-10-10T00:00:04.500Z";
const EDIT_TIME: &str = "2026-10-10T00:00:09.250Z";

#[test]
fn issue_and_review_edits_match_swift_requests_and_confirm_the_full_typed_comment() {
    let mut f = Fixture::new();
    for (offset, kind, expected_read, expected_mutation, operation) in [
        (
            0,
            ViewerCommentKind::Issue,
            ISSUE_READ,
            ISSUE_EDIT,
            "updateIssueComment",
        ),
        (
            1,
            ViewerCommentKind::Review,
            REVIEW_READ,
            REVIEW_EDIT,
            "updatePullRequestReviewComment",
        ),
    ] {
        let id = COMMAND + offset;
        let preflight = begin(&mut f, edit(id, kind)).preflight.unwrap();
        assert_eq!(f.last_request_body(), expected_read);
        let completion = f.last_reply(200, &before(kind));
        let sent = submitted(submit(&mut f, preflight, completion, VIEWER).unwrap());
        let post = f.posts.last().unwrap();
        assert_eq!(post.body, expected_mutation.trim_end().as_bytes());
        assert_eq!(post.operation, operation);
        assert_eq!(post.command_id, id);
        assert_eq!(post.scope, f.viewer.scope());
        assert_eq!(post.scope.lease(), Some(CREDENTIALS.lease));
        assert!(post.origin == f.endpoints.graphql_origin);
        assert_eq!(post.target, f.endpoints.graphql_target);
        let result = finish(
            &mut f,
            sent,
            Ok(response(200, &for_kind(AFTER, kind))),
            VIEWER,
        );
        let comment = confirmed(terminal(result));
        assert_comment(&comment, kind);
        assert_eq!(f.posts.len(), offset as usize + 1);
        assert_eq!(f.wire.0.borrow().len(), offset as usize + 1);
    }
}

#[test]
fn a_review_body_is_read_before_its_one_post_and_asks_for_no_delete_right() {
    let kind = ViewerCommentKind::ReviewBody;
    let mut f = Fixture::new();
    for (offset, current, error) in [
        (
            0,
            before(kind).replace("\"viewerCanUpdate\": true", "\"viewerCanUpdate\": false"),
            CommentEditFailure::UnavailableComment,
        ),
        (
            1,
            before(kind).replace("Cafe\\u0301", "Other"),
            CommentEditFailure::StaleComment,
        ),
    ] {
        let preflight = begin(&mut f, edit(COMMAND + offset, kind)).preflight.unwrap();
        let completion = f.last_reply(200, &current);
        assert_eq!(
            submit(&mut f, preflight, completion, VIEWER).err(),
            Some(error)
        );
    }
    assert!(f.posts.is_empty());

    let sent = start_edit(&mut f, COMMAND + 2, kind);
    let query = f.last_request_body();
    assert!(query.contains("... on PullRequestReview {"), "{query}");
    assert!(!query.contains("viewerCanDelete"), "{query}");
    let post = f.posts.last().unwrap();
    assert_eq!(post.operation, "updatePullRequestReview");
    let body = std::str::from_utf8(&post.body).unwrap();
    assert!(
        body.contains("updatePullRequestReview(input: {pullRequestReviewId: $id, body: $body})"),
        "{body}"
    );
    assert!(body.contains("comment: pullRequestReview {"), "{body}");
    let result = finish(
        &mut f,
        sent,
        Ok(response(200, &for_kind(AFTER, kind))),
        VIEWER,
    );
    assert_eq!(confirmed(terminal(result)).body, BODY);
    assert_eq!(f.posts.len(), 1);
}

#[test]
fn already_applied_takes_precedence_over_the_permission_and_draft_baseline() {
    let mut f = Fixture::new();
    for (offset, kind) in [ViewerCommentKind::Issue, ViewerCommentKind::Review]
        .into_iter()
        .enumerate()
    {
        let preflight = begin(&mut f, edit(COMMAND + offset as u128, kind))
            .preflight
            .unwrap();
        let denied =
            readback(kind).replace("\"viewerCanUpdate\": true", "\"viewerCanUpdate\": false");
        let completion = f.last_reply(200, &denied);
        let CommentEditDispatch::AlreadyApplied(comment) =
            submit(&mut f, preflight, completion, VIEWER).unwrap()
        else {
            panic!("expected current comment without a POST")
        };
        assert_eq!(comment.body, BODY);
        assert_eq!(comment.viewer_can_update, Some(false));
        assert_eq!(comment.last_edited_at, Fields.date(EDIT_TIME));
    }
    assert!(f.posts.is_empty());
    assert_eq!(f.wire.0.borrow().len(), 2);
}

#[test]
fn proposals_without_a_loaded_parent_nonblank_body_permission_or_exact_version_send_no_post() {
    let kind = ViewerCommentKind::Issue;
    let mut f = Fixture::new();
    let mut request = edit(COMMAND, kind);
    request.target.pull_request_id = "other-pr".into();
    assert_eq!(
        begin(&mut f, request).preflight.err(),
        Some(CommentEditFailure::UnavailableComment)
    );
    for body in ["", "\u{a0}\t\r\n"] {
        let mut request = edit(COMMAND, kind);
        request.body = body.into();
        assert_eq!(
            begin(&mut f, request).preflight.err(),
            Some(CommentEditFailure::EmptyComment)
        );
    }
    assert!(f.wire.0.borrow().is_empty());

    let current = before(kind);
    let cases = [
        (
            r#"{"data":{"node":{}}}"#.to_owned(),
            CommentEditFailure::UnavailableComment,
        ),
        (
            current.replace("fixture-pr", "wrong-parent"),
            CommentEditFailure::UnavailableComment,
        ),
        (
            current.replace("IC_fixture_1", "wrong-id"),
            CommentEditFailure::UnavailableComment,
        ),
        (
            current.replace("IssueComment\"", "PullRequestReviewComment\""),
            CommentEditFailure::UnavailableComment,
        ),
        (
            current.replace("\"viewerCanUpdate\": true", "\"viewerCanUpdate\": false"),
            CommentEditFailure::UnavailableComment,
        ),
        (
            current.replace("\"viewerCanUpdate\": true", "\"viewerCanUpdate\": null"),
            CommentEditFailure::UnavailableComment,
        ),
        (
            current.replace("Cafe\\u0301", "Café"),
            CommentEditFailure::StaleComment,
        ),
        (
            current.replace(ORIGINAL_TIME, EDIT_TIME),
            CommentEditFailure::StaleComment,
        ),
        (
            current.replace(&format!("\"{ORIGINAL_TIME}\""), "null"),
            CommentEditFailure::StaleComment,
        ),
    ];
    for (index, (body, error)) in cases.into_iter().enumerate() {
        let preflight = begin(&mut f, edit(COMMAND + index as u128, kind))
            .preflight
            .unwrap();
        let completion = f.last_reply(200, &body);
        assert_eq!(
            submit(&mut f, preflight, completion, VIEWER).err(),
            Some(error)
        );
    }
    assert!(f.posts.is_empty());
    assert_eq!(f.wire.0.borrow().len(), 9);
}

#[test]
fn transport_loss_reads_back_only_the_original_comment_and_reserves_the_id_for_all_writes() {
    let kind = ViewerCommentKind::Review;
    let mut f = Fixture::new();
    let sent = start_edit(&mut f, COMMAND, kind);
    assert_eq!(
        f.begin(command(COMMAND, true)).preflight.err(),
        Some(FileViewedPreflightError::DuplicateCommand)
    );
    let request = f.wire.0.borrow()[0].1.clone();
    let scope = f.viewer.scope();
    let other_scope = f.reads.scope(Partition::Anonymous).unwrap();
    let same_comment = f.reads.subscribe(scope, request.clone()).unwrap();
    let other_account = f.reads.subscribe(other_scope, request.clone()).unwrap();
    let mut other_comment = request;
    other_comment.body = Some(ISSUE_READ.as_bytes().to_vec());
    let other_comment = f.reads.subscribe(scope, other_comment).unwrap();
    let result = finish(&mut f, sent, Err(TransportFailure), VIEWER);
    assert_cancelled(result.invalidated, same_comment);
    let read = pending_readback(result.next);
    assert_eq!(f.last_request_body(), REVIEW_READ);
    assert_eq!(
        f.reply_at(2, 200, &before(kind)).subscription,
        other_account
    );
    assert_eq!(
        f.reply_at(3, 200, &before(ViewerCommentKind::Issue))
            .subscription,
        other_comment
    );
    let completion = f.last_reply(200, &readback(kind));
    assert_eq!(completion.subscription, read.subscription());
    assert_comment(
        &confirmed(finish_readback(&mut f, read, completion, VIEWER)),
        kind,
    );
    f.replace_lease();
    assert_eq!(
        begin(&mut f, edit(COMMAND, ViewerCommentKind::Issue))
            .preflight
            .err(),
        Some(CommentEditFailure::Admission(
            ViewerWriteAdmissionError::DuplicateCommand
        ))
    );
    assert_eq!(f.posts.len(), 1);
    assert_eq!(f.wire.0.borrow().len(), 5);
}

#[test]
fn ambiguous_edit_evidence_stays_uncertain_when_the_single_readback_disagrees_or_fails() {
    let kind = ViewerCommentKind::Issue;
    let mut f = Fixture::new();
    let uncertain = [
        (200, AFTER.replace("fixture-pr", "wrong-parent")),
        (200, AFTER.replace("IC_fixture_1", "other-comment")),
        (
            200,
            AFTER.replace(
                "\"id\": \"IC_fixture_1\"",
                "\"__typename\": \"PullRequestReviewComment\", \"id\": \"IC_fixture_1\"",
            ),
        ),
        (200, AFTER.replace("Cafe\\u0301", "Café")),
        (
            200,
            envelope_error(AFTER, "FORBIDDEN", r#"["action", "comment", "author"]"#),
        ),
        (200, "malformed".to_owned()),
        (408, "timeout".to_owned()),
    ];
    for (index, (status, mutation)) in uncertain.into_iter().enumerate() {
        let id = COMMAND + index as u128;
        let sent = start_edit(&mut f, id, kind);
        let result = finish(&mut f, sent, Ok(response(status, &mutation)), VIEWER);
        assert!(result.invalidated.is_empty());
        let read = pending_readback(result.next);
        assert_eq!(f.last_request_body(), ISSUE_READ);
        let completion = if index % 2 == 0 {
            f.last_reply(200, &before(kind))
        } else {
            f.last_reply(404, "missing comment")
        };
        assert_eq!(
            finish_readback(&mut f, read, completion, VIEWER),
            CommentEditOutcome::Uncertain { command_id: id }
        );
    }
    assert_eq!(f.posts.len(), 7);
    assert_eq!(f.wire.0.borrow().len(), 14);
}

#[test]
fn definite_denials_do_not_start_readback_and_throttled_admission_routes_invalidation() {
    let kind = ViewerCommentKind::Issue;
    let mut f = Fixture::new();
    let denial = envelope_error(r#"{"data":null}"#, "FORBIDDEN", r#"["action"]"#);
    for (offset, status, body, error) in [
        (
            0,
            200,
            denial.as_str(),
            FileViewedRejection::GraphQlRejected,
        ),
        (
            1,
            403,
            "fixture denied",
            FileViewedRejection::HttpStatus(403),
        ),
    ] {
        let sent = start_edit(&mut f, COMMAND + offset, kind);
        let result = finish(&mut f, sent, Ok(response(status, body)), VIEWER);
        assert_eq!(terminal(result), CommentEditOutcome::Rejected(error));
    }
    assert_eq!(f.wire.0.borrow().len(), 2);

    let id = COMMAND + 3;
    let sent = start_edit(&mut f, id, kind);
    let request = f.wire.0.borrow().last().unwrap().1.clone();
    let original = f
        .reads
        .subscribe(f.viewer.scope(), request.clone())
        .unwrap();
    let mut throttle_probe = request;
    throttle_probe.operation = "throttleFixture".into();
    f.reads.subscribe(f.viewer.scope(), throttle_probe).unwrap();
    let attempt = f.wire.0.borrow().last().unwrap().0;
    let mut throttled = response(429, "fixture throttle");
    throttled.rate_limit = Some(RateLimit {
        status: 429,
        kind: LimitKind::Secondary,
        resource: Some("graphql".into()),
        retry_at: Duration::from_secs(60),
    });
    assert!(matches!(
        f.reads
            .complete(attempt, Ok(throttled))
            .pop()
            .unwrap()
            .result,
        Err(ReadError::RateLimited(_))
    ));
    let result = finish(&mut f, sent, Err(TransportFailure), VIEWER);
    assert_cancelled(result.invalidated, original);
    assert!(
        matches!(result.next, CommentEditNext::Finished(CommentEditOutcome::Uncertain { command_id }) if command_id == id)
    );
    assert_eq!(f.posts.len(), 3);
    assert_eq!(f.wire.0.borrow().len(), 5);
}

#[test]
fn original_viewer_subscriber_and_lease_fence_preflight_mutation_and_readback() {
    let kind = ViewerCommentKind::Review;
    let mut f = Fixture::new();
    let preflight = begin(&mut f, edit(COMMAND, kind)).preflight.unwrap();
    let completion = f.last_reply(200, &before(kind));
    assert_eq!(
        submit(&mut f, preflight, completion, VIEWER + 1).err(),
        Some(CommentEditFailure::Admission(
            ViewerWriteAdmissionError::StaleViewer(ViewerError::Retired)
        ))
    );
    let old = begin(&mut f, edit(COMMAND + 1, kind)).preflight.unwrap();
    let completion = f.last_reply(200, &before(kind));
    let current = begin(&mut f, edit(COMMAND + 2, kind)).preflight.unwrap();
    assert_ne!(old.subscription(), current.subscription());
    assert_eq!(
        submit(&mut f, current, completion, VIEWER).err(),
        Some(CommentEditFailure::UnexpectedCompletion)
    );
    assert!(f.posts.is_empty());

    let reply_id = COMMAND + 3;
    let sent = start_edit(&mut f, reply_id, kind);
    let live_reply = finish(
        &mut f,
        sent,
        Ok(response(200, &for_kind(AFTER, kind))),
        VIEWER + 1,
    );
    assert_eq!(
        terminal(live_reply),
        CommentEditOutcome::Uncertain {
            command_id: reply_id
        }
    );
    let read_id = COMMAND + 4;
    let sent = start_edit(&mut f, read_id, kind);
    let result = finish(&mut f, sent, Err(TransportFailure), VIEWER);
    let read = pending_readback(result.next);
    let held = f.last_reply(200, &readback(kind));
    f.replace_lease();
    assert_eq!(
        finish_readback(&mut f, read, held, VIEWER),
        CommentEditOutcome::Uncertain {
            command_id: read_id
        }
    );
    assert_eq!(f.posts.len(), 2);
}

fn edit(id: u128, kind: ViewerCommentKind) -> CommentEditCommand<'static> {
    CommentEditCommand {
        id,
        target: ViewerCommentTarget {
            id: match kind {
                ViewerCommentKind::Issue => "IC_fixture_1",
                ViewerCommentKind::Review => "PRRC_fixture_2",
                ViewerCommentKind::ReviewBody => "PRR_fixture_3",
            }
            .into(),
            pull_request_id: "fixture-pr".into(),
            kind,
        },
        body: BODY.into(),
        expected: ViewerCommentVersion {
            body: ORIGINAL,
            last_edited_at: Fields.date(ORIGINAL_TIME),
        },
    }
}

fn for_kind(body: &str, kind: ViewerCommentKind) -> String {
    match kind {
        ViewerCommentKind::Issue => body.replace("\"pullRequest\":", "\"__typename\": \"IssueComment\", \"pullRequest\":"),
        ViewerCommentKind::Review => body
            .replace("IC_fixture_1", "PRRC_fixture_2")
            .replace("\"pullRequest\":", "\"__typename\": \"PullRequestReviewComment\", \"pullRequestReview\": {\"id\": \"review-fixture\"}, \"pullRequest\":"),
        ViewerCommentKind::ReviewBody => body
            .replace("IC_fixture_1", "PRR_fixture_3")
            .replace("\"pullRequest\":", "\"__typename\": \"PullRequestReview\", \"pullRequest\":"),
    }
}

fn before(kind: ViewerCommentKind) -> String {
    for_kind(BEFORE, kind)
        .replace("PR_fixture", "fixture-pr")
        .replace("\"viewerCanUpdate\": false", "\"viewerCanUpdate\": true")
}

fn readback(kind: ViewerCommentKind) -> String {
    let node = AFTER.split_once("\"comment\": ").unwrap().1;
    let node = node.trim().strip_suffix('}').unwrap().trim_end();
    let node = node.strip_suffix("}}").unwrap();
    for_kind(&format!("{{\"data\":{{\"node\": {node}}}}}"), kind)
}

fn assert_comment(comment: &ViewerComment, kind: ViewerCommentKind) {
    assert_eq!(comment.id, edit(COMMAND, kind).target.id);
    assert_eq!(comment.body, BODY);
    assert_eq!(comment.body_html.as_deref(), Some("<p>Edited Markdown</p>"));
    assert_eq!(comment.pull_request_id.as_deref(), Some("fixture-pr"));
    assert_eq!(comment.author.as_ref().unwrap().login, "editor");
    assert_eq!(comment.last_edited_at, Fields.date(EDIT_TIME));
    assert_eq!(comment.viewer_can_update, Some(true));
    assert_eq!(comment.viewer_did_author, Some(false));
    assert_eq!(
        comment.review_id.as_deref(),
        (kind == ViewerCommentKind::Review).then_some("review-fixture")
    );
    let reactions = comment.reaction_groups.as_ref().unwrap();
    assert_eq!(reactions[0].content, ViewerReactionContent::Rocket);
    assert_eq!(reactions[0].total_count, 2);
}

fn begin(f: &mut Fixture, edit: CommentEditCommand<'_>) -> CommentEditAdmission {
    f.writes.begin_comment_edit(
        edit,
        context(&mut f.viewer, &f.catalog, VIEWER),
        &f.endpoints,
        &mut f.reads,
    )
}

fn start_edit(f: &mut Fixture, id: u128, kind: ViewerCommentKind) -> CommentEditSubmission {
    let preflight = begin(f, edit(id, kind)).preflight.unwrap();
    let reply = f.last_reply(200, &before(kind));
    submitted(submit(f, preflight, reply, VIEWER).unwrap())
}

fn submitted(dispatch: CommentEditDispatch) -> CommentEditSubmission {
    let CommentEditDispatch::Submitted(submission) = dispatch else {
        panic!("expected one POST")
    };
    submission
}

fn submit(
    f: &mut Fixture,
    preflight: CommentEditPreflight,
    completion: Completion,
    viewer_id: u128,
) -> Result<CommentEditDispatch, CommentEditFailure> {
    preflight.submit(
        completion,
        context(&mut f.viewer, &f.catalog, viewer_id),
        &mut f.reads,
        &Fields,
        |post| f.posts.push(post),
    )
}

fn finish(
    f: &mut Fixture,
    sent: CommentEditSubmission,
    response: Result<Response, TransportFailure>,
    viewer_id: u128,
) -> CommentEditMutation {
    sent.finish(
        response,
        context(&mut f.viewer, &f.catalog, viewer_id),
        &f.endpoints,
        &mut f.reads,
        &Fields,
    )
}

fn finish_readback(
    f: &mut Fixture,
    read: CommentEditReadback,
    completion: Completion,
    viewer_id: u128,
) -> CommentEditOutcome {
    read.finish(
        completion,
        context(&mut f.viewer, &f.catalog, viewer_id),
        &mut f.reads,
        &Fields,
    )
}

fn pending_readback(result: CommentEditNext) -> CommentEditReadback {
    let CommentEditNext::Readback(read) = result else {
        panic!("expected the targeted readback")
    };
    read
}

fn terminal(result: CommentEditMutation) -> CommentEditOutcome {
    let CommentEditNext::Finished(outcome) = result.next else {
        panic!("expected a terminal mutation result")
    };
    assert!(result.invalidated.is_empty());
    outcome
}

fn confirmed(outcome: CommentEditOutcome) -> ViewerComment {
    let CommentEditOutcome::Confirmed(comment) = outcome else {
        panic!("expected a confirmed comment, received {outcome:?}")
    };
    comment
}

struct Fields;

impl DetailFields for Fields {
    fn url(&self, value: &str) -> Option<String> {
        value.starts_with("https://").then(|| value.to_owned())
    }
    fn url_parts(&self, _: &str) -> Option<DetailUrlParts> {
        None
    }
    fn date(&self, value: &str) -> Option<SystemTime> {
        let offset = match value {
            "2026-10-10T00:00:01Z" => 1_000,
            ORIGINAL_TIME => 4_500,
            EDIT_TIME => 9_250,
            _ => return None,
        };
        Some(SystemTime::UNIX_EPOCH + Duration::from_millis(1_791_590_400_000 + offset))
    }
}
