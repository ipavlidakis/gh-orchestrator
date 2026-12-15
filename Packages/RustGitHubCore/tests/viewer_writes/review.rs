use super::*;
use gh_rust_github_core::{
    viewer::{ViewerActivity, ViewerConversationRead},
    viewer_writes::{
        DiffLineSelection,
        DiffSide::{Left, Right},
        ReviewAdmission, ReviewAnnotation, ReviewAnnotationsRead, ReviewCommand,
        ReviewConfirmation, ReviewConfirmationNext,
        ReviewEvent::{self, Approve, Comment, RequestChanges},
        ReviewFailure, ReviewOutcome, ReviewPreflight, ReviewRecentRead, ReviewRequest,
        ReviewSubmission, ViewerWriteAdmissionError,
    },
};
use std::sync::Arc;

const PREFLIGHT: &str = include_str!("../fixtures/viewer_writes/review-preflight.request.json");
const APPROVE: &str = include_str!("../fixtures/viewer_writes/submit-review-approve.request.json");
const CHANGES: &str =
    include_str!("../fixtures/viewer_writes/submit-review-request-changes.request.json");
const COMMENT: &str = include_str!("../fixtures/viewer_writes/submit-review-comment.request.json");
const RECENT: &str = include_str!("../fixtures/viewer_writes/confirm-review.request.json");
const ANNOTATIONS: &str =
    include_str!("../fixtures/viewer_writes/confirm-review-annotations.request.json");
const MUTATION_ID: u128 = 0x70D2A0DD_8BCD_4F9B_8F39_AABBCCDDEEFF;
const TOKEN: &str = "70D2A0DD-8BCD-4F9B-8F39-AABBCCDDEEFF";
const BODY: &str = " \u{200b}Review / Cafe\u{301}\n";
const ANNOTATION: &str = "  Annotation / Cafe\u{301}  ";
const BOUNDARY: &str = "2026-10-10T00:00:00.500Z";
const OLDER: &str = "2026-10-10T00:00:00.499Z";

#[test]
fn pins_swift_preflight_and_three_events_and_acknowledges_the_original_command() {
    for (event, summary, annotations, request, github_state) in [
        (Approve, "", vec![], APPROVE, "APPROVED"),
        (
            RequestChanges,
            BODY,
            annotated(),
            CHANGES,
            "CHANGES_REQUESTED",
        ),
        (Comment, "", vec![cross()], COMMENT, "COMMENTED"),
    ] {
        let mut f = Fixture::new();
        let count = annotations.len();
        let sent = start(
            &mut f,
            cmd(COMMAND, event, summary, annotations),
            &allowed(),
        );
        assert_eq!(f.last_request_body(), PREFLIGHT.trim_end());
        assert_eq!(
            f.wire.0.borrow().last().unwrap().1.operation,
            "pullRequestReviewPreflight"
        );
        let post = f.posts.last().unwrap();
        assert_eq!(post.body, request.trim_end().as_bytes());
        assert_eq!(post.command_id, COMMAND);
        assert_eq!(post.operation, "submitPullRequestReview");
        assert_eq!(post.scope, f.viewer.scope());
        assert_eq!(post.scope.lease(), Some(CREDENTIALS.lease));
        assert!(post.origin == f.endpoints.graphql_origin);
        assert_eq!(post.target, f.endpoints.graphql_target);
        let reported_body = if event == RequestChanges {
            "Review / Café"
        } else {
            ""
        };
        let node = review("confirmed", github_state, reported_body, count, BOUNDARY);
        let ReviewOutcome::Confirmed(accepted) =
            finish(&mut f, sent, Ok(response(200, &ack(TOKEN, &node))), VIEWER)
        else {
            panic!("expected a typed GitHub review")
        };
        assert_eq!(accepted.id, "confirmed");
        assert_eq!(accepted.body, reported_body);
        assert_eq!(accepted.state.as_deref(), Some(github_state));
        assert_eq!(accepted.review_comment_count, Some(count as i64));
        let ReviewConfirmationNext::Confirmed(receipt) =
            confirm(&mut f, COMMAND, VIEWER).next.unwrap()
        else {
            panic!("accepted receipt resolves without HTTP")
        };
        assert!(Arc::ptr_eq(&accepted, &receipt));
        assert_eq!(f.wire.0.borrow().len(), 1);
        assert_eq!(f.posts.len(), 1);
    }
}

#[test]
fn validates_content_then_revision_then_action_restrictions() {
    let mut f = Fixture::new();
    let blank = " \u{200b}\n";
    for command in [
        cmd(COMMAND, Comment, blank, vec![]),
        cmd(COMMAND, RequestChanges, blank, vec![single()]),
        cmd(
            COMMAND,
            Approve,
            "",
            vec![ReviewAnnotation {
                body: blank.into(),
                ..single()
            }],
        ),
        cmd(COMMAND, Approve, "", vec![single(); 101]),
    ] {
        assert_eq!(
            begin(&mut f, command).preflight.err(),
            Some(ReviewFailure::InvalidContent)
        );
    }
    assert!(f.wire.0.borrow().is_empty());
    let blocked = allowed()
        .replace("\"state\":\"OPEN\"", "\"state\":\"CLOSED\"")
        .replace("\"isArchived\":false", "\"isArchived\":true")
        .replace("\"locked\":false", "\"locked\":true")
        .replace("\"viewerDidAuthor\":false", "\"viewerDidAuthor\":true");
    let archived = blocked.replace("CLOSED", "OPEN");
    let locked = archived.replace("\"isArchived\":true", "\"isArchived\":false");
    let own = locked.replace("\"READ\"", "\"WRITE\"");
    for (index, (current, failure)) in [
        (
            blocked.replace("fixture-base", "old-base"),
            ReviewFailure::StaleRevision,
        ),
        (blocked, ReviewFailure::Closed),
        (archived, ReviewFailure::Archived),
        (locked, ReviewFailure::Locked),
        (own.clone(), ReviewFailure::OwnPullRequest),
        (
            allowed().replace(HEAD, "other-head"),
            ReviewFailure::StaleRevision,
        ),
    ]
    .into_iter()
    .enumerate()
    {
        let preflight = begin(&mut f, cmd(COMMAND + index as u128, Approve, "", vec![]))
            .preflight
            .unwrap();
        let completion = f.last_reply(200, &current);
        assert_eq!(
            submit(&mut f, preflight, completion, VIEWER).err(),
            Some(failure)
        );
    }
    assert!(f.posts.is_empty());
    let sent = start(
        &mut f,
        cmd(COMMAND + 6, Comment, "Allowed self-comment", vec![]),
        &own,
    );
    assert_eq!(
        finish(&mut f, sent, Err(TransportFailure), VIEWER),
        ReviewOutcome::Uncertain {
            command_id: COMMAND + 6
        }
    );
    assert_eq!(f.posts.len(), 1);
}

#[test]
fn text_review_can_use_the_issued_summary_revision_without_opening_files() {
    let mut f = Fixture::new();
    f.viewer = ViewerReads::from_dashboard(&f.catalog, GENERATION, &f.reference, &f.reads).unwrap();
    let mut command = cmd(COMMAND, Approve, "", vec![]);
    command.request.revision.id = "PR_fixture".into();
    assert_eq!(
        begin(&mut f, command).preflight.err(),
        Some(ReviewFailure::StaleRevision)
    );
    let summary = include_str!("../fixtures/viewer/summary.response.json");
    f.viewer
        .subscribe_conversation(
            ViewerConversationRead::Summary,
            dashboard(&f.catalog),
            &f.endpoints,
            &mut f.reads,
        )
        .unwrap();
    let reply = f.last_reply(200, summary);
    f.viewer
        .complete_conversation(reply, dashboard(&f.catalog), &mut f.reads, &Fields)
        .unwrap();
    let mut command = cmd(COMMAND, Approve, "", vec![]);
    command.request.revision.id = "PR_fixture".into();
    let preflight = allowed().replace("fixture-pr", "PR_fixture");
    let sent = start(&mut f, command, &preflight);
    let node = review("confirmed", "APPROVED", "", 0, BOUNDARY);
    assert!(matches!(
        finish(&mut f, sent, Ok(response(200, &ack(TOKEN, &node))), VIEWER),
        ReviewOutcome::Confirmed(_)
    ));
    assert_eq!(f.posts.len(), 1);
    assert_eq!(f.wire.0.borrow().len(), 2);
}

#[test]
fn ambiguous_write_never_replays_and_missing_or_definitely_rejected_ids_use_no_http() {
    let mut f = Fixture::new();
    let valid = review("confirmed", "APPROVED", "", 0, BOUNDARY);
    let wrong = ack("wrong", &valid);
    let no_node = ack(TOKEN, "null");
    let old = ack(TOKEN, &valid.replace(HEAD, "wrong-head"));
    let wrong_author = ack(
        TOKEN,
        &valid.replace("\"viewerDidAuthor\":true", "\"viewerDidAuthor\":false"),
    );
    let wrong_state = ack(TOKEN, &valid.replace("APPROVED", "COMMENTED"));
    let missing_time = ack(
        TOKEN,
        &valid.replace(
            &format!("\"submittedAt\":\"{BOUNDARY}\""),
            "\"submittedAt\":null",
        ),
    );
    for (index, reply) in [
        Err(TransportFailure),
        Ok(response(200, &wrong)),
        Ok(response(200, &no_node)),
        Ok(response(200, &old)),
        Ok(response(200, &wrong_author)),
        Ok(response(200, &wrong_state)),
        Ok(response(200, &missing_time)),
    ]
    .into_iter()
    .enumerate()
    {
        let id = COMMAND + index as u128;
        let sent = start(&mut f, cmd(id, Approve, "", vec![]), &allowed());
        assert_eq!(
            finish(&mut f, sent, reply, VIEWER),
            ReviewOutcome::Uncertain { command_id: id }
        );
        assert_eq!(
            f.begin(command(id, true)).preflight.err(),
            Some(FileViewedPreflightError::DuplicateCommand)
        );
    }
    let id = COMMAND + 7;
    let sent = start(&mut f, cmd(id, Approve, "", vec![]), &allowed());
    let denied = envelope_error(
        r#"{"data":{"addPullRequestReview":null}}"#,
        "FORBIDDEN",
        r#"["addPullRequestReview"]"#,
    );
    assert_eq!(
        finish(&mut f, sent, Ok(response(200, &denied)), VIEWER),
        ReviewOutcome::Rejected(FileViewedRejection::GraphQlRejected)
    );
    for id in [id, COMMAND + 40] {
        assert!(matches!(
            confirm(&mut f, id, VIEWER).next.unwrap(),
            ReviewConfirmationNext::Missing
        ));
    }
    assert_eq!(f.posts.len(), 8);
    assert_eq!(f.wire.0.borrow().len(), 8);
}

#[test]
fn recent_confirmation_checks_known_ids_exactly_one_match_and_original_evidence() {
    let mut f = Fixture::new();
    let sent = start(
        &mut f,
        cmd(COMMAND, RequestChanges, BODY, vec![]),
        &allowed(),
    );
    assert_eq!(
        finish(&mut f, sent, Err(TransportFailure), VIEWER),
        ReviewOutcome::Uncertain {
            command_id: COMMAND
        }
    );
    let good = review("new", "CHANGES_REQUESTED", "Review / Café", 0, BOUNDARY);
    let filtered = [
        review("known", "CHANGES_REQUESTED", "Review / Café", 0, BOUNDARY),
        review("Café", "CHANGES_REQUESTED", "Review / Café", 0, BOUNDARY),
        review("old", "CHANGES_REQUESTED", "Review / Café", 0, OLDER),
        review("count", "CHANGES_REQUESTED", "Review / Café", 1, BOUNDARY),
        review("body", "CHANGES_REQUESTED", "Review / Coffee", 0, BOUNDARY),
        review("commit", "CHANGES_REQUESTED", "Review / Café", 0, BOUNDARY)
            .replace(HEAD, "another"),
        review("author", "CHANGES_REQUESTED", "Review / Café", 0, BOUNDARY)
            .replace("\"viewerDidAuthor\":true", "\"viewerDidAuthor\":false"),
        review("state", "COMMENTED", "Review / Café", 0, BOUNDARY),
    ]
    .join(",");
    for (id, nodes, expected) in [
        ("fixture-pr", filtered.clone(), None),
        ("another", good.clone(), None),
        ("fixture-pr", format!("{filtered},null,{good}"), Some("new")),
        ("fixture-pr", format!("{good},{good}"), None),
    ] {
        let read = recent_read(&mut f, COMMAND);
        assert_eq!(f.last_request_body(), RECENT.trim_end());
        let reply = f.last_reply(200, &recent(id, &nodes));
        match finish_recent(&mut f, read, reply, VIEWER).next.unwrap() {
            ReviewConfirmationNext::Missing => assert!(expected.is_none()),
            ReviewConfirmationNext::Confirmed(review) => {
                assert_eq!(Some(review.id.as_str()), expected)
            }
            _ => panic!("text-only reviews have no annotation read"),
        }
    }
    assert_eq!(f.wire.0.borrow().len(), 5);
    assert_eq!(f.posts.len(), 1);
}

#[test]
fn conditional_annotation_read_compares_original_coordinates_and_full_multiset() {
    let mut f = Fixture::new();
    let sent = start(
        &mut f,
        cmd(COMMAND, RequestChanges, BODY, annotated()),
        &allowed(),
    );
    assert_eq!(
        finish(&mut f, sent, Err(TransportFailure), VIEWER),
        ReviewOutcome::Uncertain {
            command_id: COMMAND
        }
    );
    let review = review("new", "CHANGES_REQUESTED", "Review / Café", 3, BOUNDARY);
    let single = annotation("new", r#""  Annotation / Café  ""#, false);
    let range = annotation("new", r#""Range""#, true);
    let irrelevant = annotation("another-review", r#""other""#, true);
    for (nodes, confirms) in [
        (format!("{range},{single},{irrelevant},{single}"), true),
        (format!("{range},{single}"), false),
        (format!("{range},{single},{range}"), false),
        (
            format!("{range},{single},{single}")
                .replace("\"originalStartLine\":19", "\"originalStartLine\":18"),
            false,
        ),
        (
            format!("{range},{single},{single}")
                .replace("\"startDiffSide\":\"LEFT\"", "\"startDiffSide\":\"RIGHT\""),
            false,
        ),
        (
            format!("{range},{single},{single}")
                .replace("  Annotation / Café  ", "Annotation / Café"),
            false,
        ),
    ] {
        let next = annotation_read(&mut f, &review);
        assert_eq!(f.last_request_body(), ANNOTATIONS.trim_end());
        let reply = f.last_reply(200, &annotation_page(&nodes));
        assert_eq!(reply.subscription, next.subscription());
        let confirmed = finish_annotations(&mut f, next, reply, VIEWER).unwrap();
        assert_eq!(
            confirmed.as_ref().map(|value| value.id.as_str()),
            confirms.then_some("new")
        );
    }
    assert_eq!(f.wire.0.borrow().len(), 13);
    assert_eq!(f.posts.len(), 1);
}

#[test]
fn receipts_are_bounded_and_fenced_by_original_viewer_and_lease() {
    let mut f = Fixture::new();
    let good = ack(TOKEN, &review("confirmed", "APPROVED", "", 0, BOUNDARY));
    for index in 0..33 {
        let id = COMMAND + index;
        let sent = start(&mut f, cmd(id, Approve, "", vec![]), &allowed());
        if index % 2 == 0 {
            assert!(matches!(
                finish(&mut f, sent, Ok(response(200, &good)), VIEWER),
                ReviewOutcome::Confirmed(_)
            ));
        } else {
            assert_eq!(
                finish(&mut f, sent, Err(TransportFailure), VIEWER),
                ReviewOutcome::Uncertain { command_id: id }
            );
        }
    }
    assert!(matches!(
        confirm(&mut f, COMMAND, VIEWER).next.unwrap(),
        ReviewConfirmationNext::Missing
    ));
    assert!(matches!(
        confirm(&mut f, COMMAND + 32, VIEWER + 1).next.unwrap(),
        ReviewConfirmationNext::Missing
    ));
    assert!(matches!(
        confirm(&mut f, COMMAND + 32, VIEWER).next.unwrap(),
        ReviewConfirmationNext::Confirmed(_)
    ));
    assert_eq!(f.wire.0.borrow().len(), 33);
    let read = recent_read(&mut f, COMMAND + 1);
    let reply = f.last_reply(
        200,
        &recent("fixture-pr", &review("new", "APPROVED", "", 0, BOUNDARY)),
    );
    f.replace_lease();
    assert!(matches!(
        finish_recent(&mut f, read, reply, VIEWER).next.unwrap(),
        ReviewConfirmationNext::Missing
    ));
    for id in [COMMAND + 1, COMMAND + 32] {
        assert!(matches!(
            confirm(&mut f, id, VIEWER).next.unwrap(),
            ReviewConfirmationNext::Missing
        ));
    }
    assert_eq!(f.posts.len(), 33);
    assert_eq!(f.wire.0.borrow().len(), 34);
}

#[test]
fn preflight_and_confirmation_reads_are_exactly_scoped_and_late_annotations_are_fenced() {
    let mut f = Fixture::new();
    let first = begin(&mut f, cmd(COMMAND, Approve, "", vec![]))
        .preflight
        .unwrap();
    let mut other = f.wire.0.borrow()[0].1.clone();
    other.body = Some(
        PREFLIGHT
            .replace(r#""number":1"#, r#""number":2"#)
            .into_bytes(),
    );
    let other = f.reads.subscribe(f.viewer.scope(), other).unwrap();
    let next = begin(&mut f, cmd(COMMAND + 1, RequestChanges, BODY, annotated()));
    assert_cancelled(next.invalidated, first.subscription());
    assert_eq!(f.reply_at(1, 200, &allowed()).subscription, other);
    let reply = f.last_reply(200, &allowed());
    let sent = submit(&mut f, next.preflight.unwrap(), reply, VIEWER).unwrap();
    assert_eq!(
        finish(&mut f, sent, Err(TransportFailure), VIEWER),
        ReviewOutcome::Uncertain {
            command_id: COMMAND + 1
        }
    );
    let first = recent_read(&mut f, COMMAND + 1);
    let next = confirm(&mut f, COMMAND + 1, VIEWER);
    assert_cancelled(next.invalidated, first.subscription());
    let ReviewConfirmationNext::Recent(next) = next.next.unwrap() else {
        panic!("expected a fresh review read")
    };
    let node = review("new", "CHANGES_REQUESTED", "Review / Café", 3, BOUNDARY);
    let reply = f.last_reply(200, &recent("fixture-pr", &node));
    let next = finish_recent(&mut f, next, reply, VIEWER);
    let ReviewConfirmationNext::Annotations(next) = next.next.unwrap() else {
        panic!("expected annotation read")
    };
    let reply = f.last_reply(200, &annotation_page(""));
    f.replace_lease();
    assert_eq!(
        finish_annotations(&mut f, next, reply, VIEWER).unwrap(),
        None
    );
    assert_eq!(f.posts.len(), 1);
}

fn cmd(
    id: u128,
    event: ReviewEvent,
    body: &str,
    annotations: Vec<ReviewAnnotation>,
) -> ReviewCommand {
    ReviewCommand {
        id,
        mutation_id: MUTATION_ID,
        request: ReviewRequest {
            revision: revision(),
            event,
            body: body.into(),
            annotations,
        },
    }
}

fn single() -> ReviewAnnotation {
    ReviewAnnotation {
        selection: DiffLineSelection::new(PATH.into(), 15, 15, Right, Right).unwrap(),
        body: ANNOTATION.into(),
    }
}

fn cross() -> ReviewAnnotation {
    ReviewAnnotation {
        selection: DiffLineSelection::new(PATH.into(), 19, 15, Left, Right).unwrap(),
        body: "Range".into(),
    }
}

fn annotated() -> Vec<ReviewAnnotation> {
    vec![single(), cross(), single()]
}

fn allowed() -> String {
    [r#"{"data":{"repository":{"pullRequest":{"id":"fixture-pr","baseRefOid":"fixture-base","headRefOid":""#, HEAD,
     r#"","state":"OPEN","isArchived":false,"locked":false,"viewerDidAuthor":false,"repository":{"viewerPermission":"READ"},"reviews":{"nodes":[null,{"id":"known"},{"id":"Cafe\u0301"}]}}}}}"#].concat()
}

fn review(id: &str, state: &str, body: &str, count: usize, date: &str) -> String {
    format!(
        r#"{{"id":"{id}","__typename":"PullRequestReview","state":"{state}","body":"{body}","createdAt":"{date}","submittedAt":"{date}","viewerDidAuthor":true,"reviewedCommit":{{"oid":"{HEAD}"}},"comments":{{"totalCount":{count}}}}}"#
    )
}

fn ack(token: &str, review: &str) -> String {
    [
        r#"{"data":{"addPullRequestReview":{"clientMutationId":""#,
        token,
        r#"","pullRequestReview":"#,
        review,
        "}}}",
    ]
    .concat()
}

fn recent(id: &str, reviews: &str) -> String {
    [
        r#"{"data":{"repository":{"pullRequest":{"id":""#,
        id,
        r#"","reviews":{"nodes":["#,
        reviews,
        "]}}}}}",
    ]
    .concat()
}

fn annotation(id: &str, body: &str, range: bool) -> String {
    let start = if range {
        r#", "originalStartLine":19,"startDiffSide":"LEFT""#
    } else {
        ""
    };
    [
        r#"{"path":"Sources/quoted \"e\u0301\".swift","originalLine":15,"diffSide":"RIGHT""#,
        start,
        r#", "comments":{"nodes":[{"body":"#,
        body,
        r#", "pullRequestReview":{"id":""#,
        id,
        "\"}}]}}",
    ]
    .concat()
}

fn annotation_page(nodes: &str) -> String {
    [
        r#"{"data":{"repository":{"pullRequest":{"reviewThreads":{"nodes":["#,
        nodes,
        "]}}}}}",
    ]
    .concat()
}

fn begin(f: &mut Fixture, command: ReviewCommand) -> ReviewAdmission {
    f.writes.begin_review(
        command,
        context(&mut f.viewer, &f.catalog, VIEWER),
        &f.endpoints,
        &mut f.reads,
    )
}

fn start(f: &mut Fixture, command: ReviewCommand, current: &str) -> ReviewSubmission {
    let preflight = begin(f, command).preflight.unwrap();
    let reply = f.last_reply(200, current);
    assert_eq!(reply.subscription, preflight.subscription());
    submit(f, preflight, reply, VIEWER).unwrap()
}

fn submit(
    f: &mut Fixture,
    preflight: ReviewPreflight,
    reply: Completion,
    viewer_id: u128,
) -> Result<ReviewSubmission, ReviewFailure> {
    let started = Fields.date(BOUNDARY).unwrap() + Duration::from_secs(1);
    preflight.submit(
        reply,
        context(&mut f.viewer, &f.catalog, viewer_id),
        &mut f.reads,
        started,
        |post| f.posts.push(post),
    )
}

fn finish(
    f: &mut Fixture,
    sent: ReviewSubmission,
    reply: Result<Response, TransportFailure>,
    viewer_id: u128,
) -> ReviewOutcome {
    f.writes.finish_review(
        sent,
        reply,
        context(&mut f.viewer, &f.catalog, viewer_id),
        &mut f.reads,
        &Fields,
        &normalize,
    )
}

fn confirm(f: &mut Fixture, id: u128, viewer_id: u128) -> ReviewConfirmation {
    f.writes.begin_review_confirmation(
        id,
        context(&mut f.viewer, &f.catalog, viewer_id),
        &f.endpoints,
        &mut f.reads,
    )
}

fn recent_read(f: &mut Fixture, id: u128) -> ReviewRecentRead {
    let ReviewConfirmationNext::Recent(read) = confirm(f, id, VIEWER).next.unwrap() else {
        panic!("expected recent review check")
    };
    read
}

fn finish_recent(
    f: &mut Fixture,
    read: ReviewRecentRead,
    reply: Completion,
    viewer_id: u128,
) -> ReviewConfirmation {
    assert_eq!(reply.subscription, read.subscription());
    read.finish(
        reply,
        context(&mut f.viewer, &f.catalog, viewer_id),
        &f.endpoints,
        &mut f.reads,
        &Fields,
        &normalize,
    )
}

fn annotation_read(f: &mut Fixture, node: &str) -> ReviewAnnotationsRead {
    let read = recent_read(f, COMMAND);
    let reply = f.last_reply(200, &recent("fixture-pr", node));
    let ReviewConfirmationNext::Annotations(read) =
        finish_recent(f, read, reply, VIEWER).next.unwrap()
    else {
        panic!("expected annotation check")
    };
    read
}

fn finish_annotations(
    f: &mut Fixture,
    read: ReviewAnnotationsRead,
    reply: Completion,
    viewer_id: u128,
) -> Result<Option<Arc<ViewerActivity>>, ReviewFailure> {
    read.finish(
        reply,
        context(&mut f.viewer, &f.catalog, viewer_id),
        &mut f.reads,
        &normalize,
    )
}

fn normalize(value: &str) -> String {
    value.replace("e\u{301}", "é")
}

struct Fields;

impl DetailFields for Fields {
    fn url(&self, value: &str) -> Option<String> {
        SummaryFields.url(value)
    }
    fn url_parts(&self, _: &str) -> Option<DetailUrlParts> {
        None
    }
    fn date(&self, value: &str) -> Option<SystemTime> {
        if value == OLDER {
            return Some(SystemTime::UNIX_EPOCH + Duration::from_millis(1_791_590_400_499));
        }
        SummaryFields.date(value)
    }
}
