use super::*;
use gh_rust_github_core::{
    viewer::ViewerComment,
    viewer_writes::{
        CommentConfirmation, CommentCreateOutcome, DiffLineSelection, DiffSide::*,
        LineCommentAdmission, LineCommentCommand, LineCommentFailure, LineCommentPreflight,
        LineCommentSubmission, LineConfirmationAdmission, LineConfirmationRead,
        ViewerWriteAdmissionError,
    },
};

const SINGLE: &str = include_str!("../fixtures/viewer_writes/line-comment-single.request.json");
const RANGE: &str = include_str!("../fixtures/viewer_writes/line-comment-range.request.json");
const CROSS: &str = include_str!("../fixtures/viewer_writes/line-comment-cross-side.request.json");
const RECENT: &str =
    include_str!("../fixtures/viewer_writes/recent-line-comment-threads.request.json");
const BODY: &str = "  Draft / Cafe\u{301}\n\"quoted\"  ";
const NODE: &str = r#"{"id":"created","body":"  Draft \/ Cafe\u0301\n\"quoted\"  ","bodyHTML":"<p>Draft</p>","createdAt":"2026-10-10T00:00:00.500Z","url":"https://github.com/fixture/project/pull/1#r","viewerDidAuthor":true,"pullRequestReview":{"id":"PRR_fixture"}}"#;

#[test]
fn pins_swift_preflight_and_each_single_or_range_mutation() {
    let mut f = Fixture::new();
    for (index, (selection, expected)) in [(single(), SINGLE), (range(), RANGE), (cross(), CROSS)]
        .into_iter()
        .enumerate()
    {
        let id = COMMAND + index as u128;
        let sent = start(&mut f, id, selection);
        assert_eq!(f.last_request_body(), PREFLIGHT);
        assert_eq!(
            f.wire.0.borrow().last().unwrap().1.operation,
            "pullRequestDiffWritePreflight"
        );
        let post = f.posts.last().unwrap();
        assert_eq!(post.body, expected.trim_end().as_bytes());
        assert_eq!(post.operation, "addPullRequestLineComment");
        assert_eq!(post.command_id, id);
        assert_eq!(post.scope, f.viewer.scope());
        assert_eq!(post.scope.lease(), Some(CREDENTIALS.lease));
        assert!(post.origin == f.endpoints.graphql_origin);
        assert_eq!(post.target, f.endpoints.graphql_target);
        let ack = acknowledgement("COMMENTED", NODE);
        let CommentCreateOutcome::Confirmed(comment) =
            finish(&mut f, sent, Ok(response(200, &ack)), VIEWER)
        else {
            panic!("expected a typed line comment")
        };
        assert_eq!(comment.id, "created");
        assert_eq!(comment.body, BODY);
        assert_eq!(comment.body_html.as_deref(), Some("<p>Draft</p>"));
        assert_eq!(comment.review_id.as_deref(), Some("PRR_fixture"));
    }
    assert_eq!(f.posts.len(), 3);
    assert_eq!(f.wire.0.borrow().len(), 3);
}

#[test]
fn rejects_blank_invalid_or_stale_targets_before_any_post() {
    let mut f = Fixture::new();
    assert!(DiffLineSelection::new(String::new(), 1, 1, Left, Left).is_none());
    assert!(DiffLineSelection::new(PATH.into(), 0, 1, Left, Left).is_none());
    assert!(DiffLineSelection::new(PATH.into(), 2, 1, Right, Right).is_none());
    assert!(
        DiffLineSelection::new(PATH.into(), 2, 1, Left, Right)
            .unwrap()
            .is_range()
    );
    assert!(
        DiffLineSelection::new(PATH.into(), 1, 1, Left, Right)
            .unwrap()
            .is_range()
    );
    let mut command = command_for(COMMAND, single());
    command.body = " \u{200b}\u{0085}\n".into();
    assert_eq!(
        begin(&mut f, command).preflight.err(),
        Some(LineCommentFailure::BlankBody)
    );
    let command = command_for(
        COMMAND,
        DiffLineSelection::new("outside".into(), 1, 1, Right, Right).unwrap(),
    );
    assert_eq!(
        begin(&mut f, command).preflight.err(),
        Some(LineCommentFailure::TargetChanged)
    );
    let mut command = command_for(COMMAND, cross());
    command.expected.base = "obsolete".into();
    assert_eq!(
        begin(&mut f, command).preflight.err(),
        Some(LineCommentFailure::TargetChanged)
    );
    assert!(f.wire.0.borrow().is_empty());
    for (index, current) in [
        CURRENT.replace("fixture-pr", "different-node"),
        CURRENT.replace("fixture-base", "different-base"),
        CURRENT.replace(HEAD, "different-head"),
    ]
    .into_iter()
    .enumerate()
    {
        let preflight = begin(&mut f, command_for(COMMAND + index as u128, single()))
            .preflight
            .unwrap();
        let reply = f.last_reply(200, &current);
        assert_eq!(
            submit(&mut f, preflight, reply, VIEWER).err(),
            Some(LineCommentFailure::TargetChanged)
        );
    }
    assert!(f.posts.is_empty());
}

#[test]
fn file_viewed_and_line_comment_share_only_the_targeted_preflight() {
    let mut f = Fixture::new();
    let initial = f.begin(command(COMMAND, true)).preflight.unwrap();
    let mut request = f.wire.0.borrow()[0].1.clone();
    request.operation = "pullRequestDiffRevision".into();
    let ordinary = f.reads.subscribe(f.viewer.scope(), request).unwrap();
    let line = begin(&mut f, command_for(COMMAND + 1, cross()));
    assert_cancelled(line.invalidated, initial.subscription());
    let file = f.begin(command(COMMAND + 2, true));
    assert_cancelled(file.invalidated, line.preflight.unwrap().subscription());
    assert_eq!(f.reply_at(1, 200, CURRENT).subscription, ordinary);
    assert_eq!(
        f.begin(command(COMMAND + 1, true)).preflight.err(),
        Some(FileViewedPreflightError::DuplicateCommand)
    );
    assert!(f.posts.is_empty());
}

#[test]
fn ambiguity_consumes_the_command_and_performs_no_automatic_read_or_replay() {
    let mut f = Fixture::new();
    let ack = acknowledgement("COMMENTED", NODE);
    let nested = envelope_error(
        &ack,
        "FORBIDDEN",
        r#"["addPullRequestReview","pullRequestReview","comments"]"#,
    );
    for (index, reply) in [
        Err(TransportFailure),
        Ok(response(200, &acknowledgement("APPROVED", NODE))),
        Ok(response(200, &acknowledgement("COMMENTED", ""))),
        Ok(response(200, &acknowledgement("COMMENTED", "null"))),
        Ok(response(200, &nested)),
    ]
    .into_iter()
    .enumerate()
    {
        let id = COMMAND + index as u128;
        let sent = start(&mut f, id, single());
        assert_eq!(
            finish(&mut f, sent, reply, VIEWER),
            CommentCreateOutcome::Uncertain { command_id: id }
        );
        assert_eq!(
            begin(&mut f, command_for(id, cross())).preflight.err(),
            Some(LineCommentFailure::Admission(
                ViewerWriteAdmissionError::DuplicateCommand
            ))
        );
    }
    let sent = start(&mut f, COMMAND + 5, single());
    let denied = envelope_error(
        r#"{"data":{"addPullRequestReview":null}}"#,
        "FORBIDDEN",
        r#"["addPullRequestReview"]"#,
    );
    assert_eq!(
        finish(&mut f, sent, Ok(response(200, &denied)), VIEWER),
        CommentCreateOutcome::Rejected(FileViewedRejection::GraphQlRejected)
    );
    assert_eq!(f.posts.len(), 6);
    assert_eq!(f.wire.0.borrow().len(), 6);
}

#[test]
fn explicit_confirmation_filters_coordinates_before_matching_the_original_draft() {
    let mut f = Fixture::new();
    let original = || confirmation(&["shown", "Café"]);
    let row = thread(NODE);
    let outdated = row
        .replace("\"line\":15", "\"line\":null")
        .replace("\"originalLine\":50", "\"originalLine\":15");
    let decomposed = row.replace("é", "e\u{301}");
    let known = thread(&NODE.replace("\"created\"", "\"Cafe\u{301}\""));
    let other_author =
        thread(&NODE.replace("\"viewerDidAuthor\":true", "\"viewerDidAuthor\":false"));
    let other_body = thread(&NODE.replace(r"e\u0301", "é"));
    let old = thread(&NODE.replace("00:00:00.500Z", "00:00:00.499Z"));
    let filtered = [
        row.replace("Sources", "Docs"),
        row.replace("\"line\":15", "\"line\":16"),
        row.replace("\"diffSide\":\"RIGHT\"", "\"diffSide\":\"LEFT\""),
        row.replace("\"startLine\":19", "\"startLine\":18"),
        row.replace("\"startDiffSide\":\"LEFT\"", "\"startDiffSide\":\"RIGHT\""),
        known,
        other_author,
        other_body,
        old,
    ]
    .join(",");
    for (selection, nodes, expected) in [
        (cross(), filtered.clone(), None),
        (cross(), format!("{filtered},{outdated}"), Some("created")),
        (cross(), decomposed, Some("created")),
        (cross(), format!("{row},{outdated}"), None),
        (single(), row.clone(), Some("created")),
        (range(), row, None),
    ] {
        let read = confirm(&mut f, selection, revision(), original())
            .read
            .unwrap();
        assert_eq!(f.last_request_body(), RECENT.trim_end());
        assert_eq!(
            f.wire.0.borrow().last().unwrap().1.operation,
            "recentPullRequestReviewThreads"
        );
        let reply = f.last_reply(200, &recent(&nodes));
        assert_eq!(reply.subscription, read.subscription());
        let matches = complete(&mut f, read, reply, VIEWER).unwrap();
        assert_eq!(
            matches.as_ref().map(|comment| comment.id.as_str()),
            expected
        );
    }
    assert!(f.posts.is_empty());
}

#[test]
fn explicit_confirmation_is_targeted_and_stale_peer_or_lease_cannot_publish() {
    let mut f = Fixture::new();
    let mut wrong = revision();
    wrong.head = "different-head".into();
    assert_eq!(
        confirm(&mut f, cross(), wrong, confirmation(&[]))
            .read
            .err(),
        Some(LineCommentFailure::TargetChanged)
    );
    let first = confirm(&mut f, cross(), revision(), confirmation(&[]))
        .read
        .unwrap();
    let mut other = f.wire.0.borrow()[0].1.clone();
    other.body = Some(
        RECENT
            .replace(r#""number":1"#, r#""number":2"#)
            .into_bytes(),
    );
    let other = f.reads.subscribe(f.viewer.scope(), other).unwrap();
    let next = confirm(&mut f, cross(), revision(), confirmation(&[]));
    assert_cancelled(next.invalidated, first.subscription());
    assert_eq!(f.reply_at(1, 200, &recent("")).subscription, other);
    let reply = f.last_reply(200, &recent(&thread(NODE)));
    assert_eq!(
        complete(&mut f, next.read.unwrap(), reply, VIEWER + 1),
        Err(LineCommentFailure::Admission(
            ViewerWriteAdmissionError::StaleViewer(ViewerError::Retired)
        ))
    );

    let sent = start(&mut f, COMMAND, cross());
    let read = confirm(&mut f, cross(), revision(), confirmation(&[]))
        .read
        .unwrap();
    let held = f.last_reply(200, &recent(&thread(NODE)));
    f.replace_lease();
    assert_eq!(
        complete(&mut f, read, held, VIEWER),
        Err(LineCommentFailure::Admission(
            ViewerWriteAdmissionError::StaleViewer(ViewerError::Retired)
        ))
    );
    let ack = acknowledgement("COMMENTED", NODE);
    assert_eq!(
        finish(&mut f, sent, Ok(response(200, &ack)), VIEWER),
        CommentCreateOutcome::Uncertain {
            command_id: COMMAND
        }
    );
    assert_eq!(f.posts.len(), 1);
}

fn single() -> DiffLineSelection {
    DiffLineSelection::new(PATH.into(), 15, 15, Right, Right).unwrap()
}

fn range() -> DiffLineSelection {
    DiffLineSelection::new(PATH.into(), 12, 15, Right, Right).unwrap()
}

fn cross() -> DiffLineSelection {
    DiffLineSelection::new(PATH.into(), 19, 15, Left, Right).unwrap()
}

fn acknowledgement(state: &str, nodes: &str) -> String {
    [
        r#"{"data":{"addPullRequestReview":{"pullRequestReview":{"state":""#,
        state,
        r#"","comments":{"nodes":["#,
        nodes,
        "]}}}}}",
    ]
    .concat()
}

fn thread(comment: &str) -> String {
    [r#"{"id":"T1","path":"Sources/quoted \"é\".swift","line":15,"diffSide":"RIGHT","startLine":19,"startDiffSide":"LEFT","originalLine":50,"isResolved":false,"isOutdated":false,"comments":{"pageInfo":{"hasNextPage":false},"nodes":["#, comment, "]}}"].concat()
}

fn recent(nodes: &str) -> String {
    [r#"{"data":{"repository":{"pullRequest":{"reviewThreads":{"pageInfo":{"hasNextPage":true,"endCursor":"newer"},"nodes":["#, nodes, "]}}}}}"].concat()
}

fn command_for(id: u128, selection: DiffLineSelection) -> LineCommentCommand {
    LineCommentCommand {
        id,
        selection,
        body: BODY.into(),
        expected: revision(),
    }
}

fn begin(f: &mut Fixture, command: LineCommentCommand) -> LineCommentAdmission {
    f.writes.begin_line_comment(
        command,
        context(&mut f.viewer, &f.catalog, VIEWER),
        &f.endpoints,
        &mut f.reads,
    )
}

fn start(f: &mut Fixture, id: u128, selection: DiffLineSelection) -> LineCommentSubmission {
    let preflight = begin(f, command_for(id, selection)).preflight.unwrap();
    let reply = f.last_reply(200, CURRENT);
    assert_eq!(reply.subscription, preflight.subscription());
    submit(f, preflight, reply, VIEWER).unwrap()
}

fn submit(
    f: &mut Fixture,
    preflight: LineCommentPreflight,
    reply: Completion,
    viewer_id: u128,
) -> Result<LineCommentSubmission, LineCommentFailure> {
    preflight.submit(
        reply,
        context(&mut f.viewer, &f.catalog, viewer_id),
        &mut f.reads,
        |post| f.posts.push(post),
    )
}

fn finish(
    f: &mut Fixture,
    sent: LineCommentSubmission,
    reply: Result<Response, TransportFailure>,
    viewer_id: u128,
) -> CommentCreateOutcome {
    sent.finish(
        reply,
        context(&mut f.viewer, &f.catalog, viewer_id),
        &mut f.reads,
        &DateFields,
    )
}

fn confirmation(known_ids: &[&str]) -> CommentConfirmation {
    CommentConfirmation {
        body: BODY.into(),
        started: DateFields.date("2026-10-10T00:00:00.500Z").unwrap() + Duration::from_secs(1),
        known_ids: known_ids.iter().map(|id| (*id).into()).collect(),
    }
}

fn confirm(
    f: &mut Fixture,
    selection: DiffLineSelection,
    expected: DiffRevision,
    confirmation: CommentConfirmation,
) -> LineConfirmationAdmission {
    f.writes.begin_line_confirmation(
        selection,
        expected,
        confirmation,
        context(&mut f.viewer, &f.catalog, VIEWER),
        &f.endpoints,
        &mut f.reads,
    )
}

fn complete(
    f: &mut Fixture,
    read: LineConfirmationRead,
    reply: Completion,
    viewer_id: u128,
) -> Result<Option<ViewerComment>, LineCommentFailure> {
    read.finish(
        reply,
        context(&mut f.viewer, &f.catalog, viewer_id),
        &mut f.reads,
        &DateFields,
        &|id| id.replace("e\u{301}", "é"),
    )
}

struct DateFields;

impl DetailFields for DateFields {
    fn url(&self, value: &str) -> Option<String> {
        SummaryFields.url(value)
    }
    fn url_parts(&self, _: &str) -> Option<DetailUrlParts> {
        None
    }
    fn date(&self, value: &str) -> Option<SystemTime> {
        if value == "2026-10-10T00:00:00.499Z" {
            return Some(SystemTime::UNIX_EPOCH + Duration::from_millis(1_791_590_400_499));
        }
        SummaryFields.date(value)
    }
}

#[test]
fn standalone_file_comment_sends_a_revision_pinned_rest_post_after_preflight() {
    use gh_rust_github_core::viewer_writes::{DiffCommentCommand, DiffCommentLocation};
    let mut f = Fixture::new();
    for (id, current) in [
        (COMMAND, CURRENT.replace(HEAD, "changed")),
        (COMMAND + 1, CURRENT.into()),
    ] {
        let start = f
            .writes
            .begin_diff_comment(
                DiffCommentCommand {
                    id,
                    location: DiffCommentLocation::File(PATH.into()),
                    body: BODY.into(),
                    expected: revision(),
                },
                context(&mut f.viewer, &f.catalog, VIEWER),
                &f.endpoints,
                &mut f.reads,
            )
            .preflight
            .unwrap();
        assert_eq!(f.last_request_body(), PREFLIGHT);
        let reply = f.last_reply(200, &current);
        let sent = submit(&mut f, start, reply, VIEWER);
        if id == COMMAND {
            assert_eq!(sent.err(), Some(LineCommentFailure::TargetChanged));
            assert!(f.posts.is_empty());
            continue;
        }
        let post = f.posts.last().unwrap();
        assert_eq!(post.operation, "addPullRequestFileComment");
        assert!(post.origin == f.endpoints.rest_origin);
        assert_eq!(post.target, "/repos/fixture/project/pulls/1/comments");
        assert_eq!(
            std::str::from_utf8(&post.body).unwrap(),
            r#"{"body":"  Draft \/ Café\n\"quoted\"  ","commit_id":"aaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaa","path":"Sources\/quoted \"é\".swift","subject_type":"file"}"#
        );
        let ack = format!(
            r#"{{"node_id":"created","path":"Sources/quoted \"é\".swift","commit_id":"{HEAD}","body":"Draft","html_url":"https://github.com/fixture/project/pull/1#r","created_at":"2026-10-10T00:00:00.500Z"}}"#
        );
        let outcome = finish(&mut f, sent.unwrap(), Ok(response(201, &ack)), VIEWER);
        assert!(
            matches!(outcome, CommentCreateOutcome::Confirmed(comment) if comment.id == "created")
        );
    }
    assert_eq!(f.posts.len(), 1);
}

#[test]
fn standalone_file_comment_recovers_only_a_file_thread_on_its_original_revision() {
    use gh_rust_github_core::viewer_writes::DiffCommentLocation;
    let mut f = Fixture::new();
    let line = thread(NODE);
    let file = line.replace(r#""line":15"#, r#""subjectType":"FILE","line":null"#);
    let wrong_path = file.replace("Sources", "Docs");
    for (row, current, expected) in [
        (line, HEAD, Ok(None)),
        (wrong_path, HEAD, Ok(None)),
        (
            file.clone(),
            "changed",
            Err(LineCommentFailure::TargetChanged),
        ),
        (file, HEAD, Ok(Some("created".to_string()))),
    ] {
        let read = f
            .writes
            .begin_diff_confirmation(
                DiffCommentLocation::File(PATH.into()),
                revision(),
                confirmation(&[]),
                context(&mut f.viewer, &f.catalog, VIEWER),
                &f.endpoints,
                &mut f.reads,
            )
            .read
            .unwrap();
        assert!(f.last_request_body().contains("subjectType"));
        let body = recent(&row).replace(
            "\"pullRequest\":{",
            &format!("\"pullRequest\":{{\"id\":\"fixture-pr\",\"baseRefOid\":\"fixture-base\",\"headRefOid\":\"{current}\","),
        );
        let reply = f.last_reply(200, &body);
        assert_eq!(
            complete(&mut f, read, reply, VIEWER).map(|result| result.map(|comment| comment.id)),
            expected
        );
    }
    assert!(f.posts.is_empty());
}
