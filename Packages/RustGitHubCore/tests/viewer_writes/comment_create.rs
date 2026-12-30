use super::*;
use gh_rust_github_core::{
    viewer::{ViewerComment, ViewerConversationRead, ViewerReadError, ViewerThreadReference},
    viewer_writes::{
        CommentConfirmation, CommentConfirmationAdmission, CommentConfirmationRead,
        CommentCreateCommand, CommentCreateFailure, CommentCreateOutcome, CommentCreateSubmission,
        CommentCreateTarget, ViewerWriteAdmissionError,
    },
};

const SUMMARY: &str = include_str!("../fixtures/viewer/summary.response.json");
const THREADS: &str = include_str!("../fixtures/viewer/threads-first.response.json");
const ISSUE_POST: &str = include_str!("../fixtures/viewer_writes/add-comment.request.json");
const THREAD_POST: &str = include_str!("../fixtures/viewer_writes/reply-comment.request.json");
const ISSUE_READ: &str = include_str!("../fixtures/viewer_writes/recent-comments.request.json");
const THREAD_READ: &str = include_str!("../fixtures/viewer_writes/recent-replies.request.json");
const PR: &str = "PR_fixture";
const THREAD: &str = "PRRT_fixture_1";
const BODY: &str = "  Draft / Cafe\u{301}\n\"quoted\"  ";
const WIRE_BODY: &str = r#""  Draft \/ Cafe\u0301\n\"quoted\"  ""#;
const BOUNDARY: &str = "2026-10-10T00:00:00.500Z";
const TOO_OLD: &str = "2026-10-10T00:00:00.499Z";
const NEWER: &str = "2026-10-10T00:00:02Z";

#[test]
fn both_create_paths_submit_once_without_a_preflight_and_return_typed_comments() {
    let mut f = Fixture::new();
    load(&mut f, ViewerConversationRead::Summary, SUMMARY);
    load(
        &mut f,
        ViewerConversationRead::Threads { after: None },
        THREADS,
    );
    let thread = f.viewer.conversation_thread(THREAD).unwrap();
    for (index, (target, review, expected, operation)) in [
        (issue(), false, ISSUE_POST, "addPullRequestComment"),
        (
            CommentCreateTarget::Thread(thread),
            true,
            THREAD_POST,
            "replyToReviewThread",
        ),
    ]
    .into_iter()
    .enumerate()
    {
        let id = COMMAND + index as u128;
        let sent = send(&mut f, id, target).unwrap();
        let post = f.posts.last().unwrap();
        assert_eq!(post.body, expected.trim_end().as_bytes());
        assert_eq!(post.command_id, id);
        assert_eq!(post.operation, operation);
        assert_eq!(post.scope, f.viewer.scope());
        assert_eq!(post.scope.lease(), Some(CREDENTIALS.lease));
        assert!(post.origin == f.endpoints.graphql_origin);
        assert_eq!(post.target, f.endpoints.graphql_target);
        let node = comment("created", WIRE_BODY, "true", NEWER, review);
        let ack = acknowledgement(&node, review);
        let CommentCreateOutcome::Confirmed(confirmed) =
            finish(&mut f, sent, Ok(response(200, &ack)), VIEWER)
        else {
            panic!("expected a typed GitHub comment")
        };
        assert_eq!(confirmed.id, "created");
        assert_eq!(confirmed.body, BODY);
        assert_eq!(confirmed.body_html.as_deref(), Some("<p>Draft</p>"));
        assert_eq!(confirmed.created_at, Fields.date(NEWER).unwrap());
        assert_eq!(confirmed.reaction_groups.unwrap()[0].total_count, 1);
        assert_eq!(
            confirmed.review_id.as_deref(),
            review.then_some("PRR_created")
        );
    }
    assert_eq!(f.posts.len(), 2);
    assert_eq!(f.wire.0.borrow().len(), 2);
}

#[test]
fn a_lost_or_partial_mutation_reply_stays_uncertain_until_the_explicit_read() {
    let mut f = Fixture::new();
    load(&mut f, ViewerConversationRead::Summary, SUMMARY);
    load(
        &mut f,
        ViewerConversationRead::Threads { after: None },
        THREADS,
    );
    let thread = f.viewer.conversation_thread(THREAD).unwrap();
    for (index, (target, thread, read_fixture, read_operation)) in [
        (issue(), None, ISSUE_READ, "recentPullRequestComments"),
        (
            CommentCreateTarget::Thread(thread.clone()),
            Some(thread),
            THREAD_READ,
            "recentReviewThreadReplies",
        ),
    ]
    .into_iter()
    .enumerate()
    {
        let id = COMMAND + index as u128;
        let read_count = f.wire.0.borrow().len();
        let sent = send(&mut f, id, target).unwrap();
        let review = thread.is_some();
        let node = comment("late", WIRE_BODY, "true", BOUNDARY, review);
        let partial = envelope_error(
            &acknowledgement(&node, true),
            "FORBIDDEN",
            r#"["addPullRequestReviewThreadReply","comment","bodyHTML"]"#,
        );
        let reply = if review {
            Ok(response(200, &partial))
        } else {
            Err(TransportFailure)
        };
        assert_eq!(
            finish(&mut f, sent, reply, VIEWER),
            CommentCreateOutcome::Uncertain { command_id: id }
        );
        assert_eq!(f.wire.0.borrow().len(), read_count);
        assert_eq!(
            send(&mut f, id, issue()).err(),
            Some(CommentCreateFailure::Admission(
                ViewerWriteAdmissionError::DuplicateCommand
            ))
        );

        let read = confirm(&mut f, thread, original(&[])).read.unwrap();
        assert_eq!(f.last_request_body(), read_fixture.trim_end());
        assert_eq!(
            f.wire.0.borrow().last().unwrap().1.operation,
            read_operation
        );
        let recent = recent_nodes(&node, review);
        let reply = f.last_reply(200, &recent);
        assert_eq!(reply.subscription, read.subscription());
        let found = confirmed(&mut f, read, reply, VIEWER).unwrap().unwrap();
        assert_eq!(found.id, "late");
        assert_eq!(found.review_id.as_deref(), review.then_some("PRR_created"));
    }
    assert_eq!(f.wire.0.borrow().len(), 4);
    assert_eq!(f.posts.len(), 2);
}

#[test]
fn explicit_confirmation_requires_one_unknown_viewer_authored_bytewise_match() {
    let mut f = Fixture::new();
    let original = || original(&["shown", "Café"]);
    let good = comment("match", WIRE_BODY, "true", BOUNDARY, false);
    let recent = [
        comment("shown", WIRE_BODY, "true", NEWER, false),
        comment("Cafe\u{301}", WIRE_BODY, "true", NEWER, false),
        comment("wrong-author", WIRE_BODY, "false", NEWER, false),
        comment("unknown-author", WIRE_BODY, "null", NEWER, false),
        comment("old", WIRE_BODY, "true", TOO_OLD, false),
        comment(
            "different-markdown",
            &WIRE_BODY.replace(r"e\u0301", "é"),
            "true",
            NEWER,
            false,
        ),
    ]
    .join(",");
    for (nodes, expected) in [
        (String::new(), None),
        (recent.clone(), None),
        (format!("{recent},{good}"), Some("match")),
        (format!("{recent},{good},{good}"), None),
        (
            format!(
                "{recent},{good},{}",
                comment("other", WIRE_BODY, "true", NEWER, false)
            ),
            None,
        ),
    ] {
        let read = confirm(&mut f, None, original()).read.unwrap();
        let reply = f.last_reply(200, &recent_nodes(&nodes, false));
        let comment = confirmed(&mut f, read, reply, VIEWER).unwrap();
        assert_eq!(comment.as_ref().map(|value| value.id.as_str()), expected);
    }
    assert!(f.posts.is_empty());
}

#[test]
fn confirmation_invalidates_only_its_authenticated_address_or_thread() {
    let mut f = Fixture::new();
    let initial = confirm(&mut f, None, original(&[])).read.unwrap();
    let request = f.wire.0.borrow()[0].1.clone();
    let mut other = request.clone();
    other.body = Some(
        ISSUE_READ
            .replace(r#""number":1"#, r#""number":2"#)
            .into_bytes(),
    );
    let other = f.reads.subscribe(f.viewer.scope(), other).unwrap();
    let anonymous = f
        .reads
        .subscribe(f.reads.scope(Partition::Anonymous).unwrap(), request)
        .unwrap();
    let next = confirm(&mut f, None, original(&[]));
    assert_cancelled(next.invalidated, initial.subscription());
    assert_eq!(
        f.reply_at(1, 200, &recent_nodes("", false)).subscription,
        other
    );
    assert_eq!(
        f.reply_at(2, 200, &recent_nodes("", false)).subscription,
        anonymous
    );
    let reply = f.last_reply(200, &recent_nodes("", false));
    assert_eq!(
        confirmed(&mut f, next.read.unwrap(), reply, VIEWER).unwrap(),
        None
    );

    load(
        &mut f,
        ViewerConversationRead::Threads { after: None },
        THREADS,
    );
    let thread = f.viewer.conversation_thread(THREAD).unwrap();
    let other_thread = f.viewer.conversation_thread("PRRT_fixture_2").unwrap();
    let initial = confirm(&mut f, Some(thread.clone()), original(&[]))
        .read
        .unwrap();
    let other = confirm(&mut f, Some(other_thread), original(&[]))
        .read
        .unwrap();
    let next = confirm(&mut f, Some(thread), original(&[]));
    assert_cancelled(next.invalidated, initial.subscription());
    let reply = f.reply_at(6, 200, &recent_nodes("", true));
    assert_eq!(reply.subscription, other.subscription());
    assert_eq!(confirmed(&mut f, other, reply, VIEWER).unwrap(), None);
    let reply = f.last_reply(200, &recent_nodes("", true));
    assert_eq!(
        confirmed(&mut f, next.read.unwrap(), reply, VIEWER).unwrap(),
        None
    );
    assert!(f.posts.is_empty());
}

#[test]
fn invalid_targets_and_retired_viewers_cannot_send_or_publish() {
    let mut f = Fixture::new();
    assert_eq!(
        send(&mut f, COMMAND, issue()).err(),
        Some(CommentCreateFailure::TargetChanged)
    );
    assert_eq!(f.wire.0.borrow().len(), 0);
    assert!(f.posts.is_empty());
    let mut foreign = Fixture::new();
    load(
        &mut foreign,
        ViewerConversationRead::Threads { after: None },
        THREADS,
    );
    load(&mut f, ViewerConversationRead::Summary, SUMMARY);
    load(
        &mut f,
        ViewerConversationRead::Threads { after: None },
        THREADS,
    );
    let foreign = foreign.viewer.conversation_thread(THREAD).unwrap();
    assert_eq!(
        send(
            &mut f,
            COMMAND,
            CommentCreateTarget::Thread(foreign.clone())
        )
        .err(),
        Some(CommentCreateFailure::TargetChanged)
    );
    assert_eq!(
        confirm(&mut f, Some(foreign), original(&[])).read.err(),
        Some(CommentCreateFailure::TargetChanged)
    );
    let sent = send(&mut f, COMMAND, issue()).unwrap();
    assert_eq!(
        f.begin(command(COMMAND, true)).preflight.err(),
        Some(FileViewedPreflightError::DuplicateCommand)
    );
    let node = comment("late", WIRE_BODY, "true", NEWER, false);
    let ack = acknowledgement(&node, false);
    assert_eq!(
        finish(&mut f, sent, Ok(response(200, &ack)), VIEWER + 1),
        CommentCreateOutcome::Uncertain {
            command_id: COMMAND
        }
    );
    let sent = send(&mut f, COMMAND + 1, issue()).unwrap();
    let read = confirm(&mut f, None, original(&[])).read.unwrap();
    let reply = f.last_reply(200, &recent_nodes(&node, false));
    f.replace_lease();
    assert_eq!(
        finish(&mut f, sent, Ok(response(200, &ack)), VIEWER),
        CommentCreateOutcome::Uncertain {
            command_id: COMMAND + 1
        }
    );
    assert_eq!(
        confirmed(&mut f, read, reply, VIEWER),
        Err(CommentCreateFailure::Admission(
            ViewerWriteAdmissionError::StaleViewer(ViewerError::Retired)
        ))
    );
    assert_eq!(f.posts.len(), 2);
    assert_eq!(f.wire.0.borrow().len(), 3);
}

/// A rejection would invite the user to send the comment again, so an answer that holds data is
/// never one.
#[test]
fn an_error_beside_data_leaves_the_write_uncertain() {
    let mut f = Fixture::new();
    load(&mut f, ViewerConversationRead::Summary, SUMMARY);
    let node = comment("many", WIRE_BODY, "true", NEWER, false);
    let answer = envelope_error(
        &acknowledgement(&node, false),
        "FORBIDDEN",
        r#"["addComment"]"#,
    );
    let mut limited = response(200, &answer);
    limited.rate_limit = Some(RateLimit {
        status: 200,
        kind: LimitKind::Primary,
        resource: None,
        retry_at: Duration::from_secs(60),
    });
    for (index, reply) in [response(200, &answer), limited].into_iter().enumerate() {
        let command_id = COMMAND + index as u128;
        let sent = send(&mut f, command_id, issue()).unwrap();
        assert_eq!(
            finish(&mut f, sent, Ok(reply), VIEWER),
            CommentCreateOutcome::Uncertain { command_id }
        );
    }
}

#[test]
fn distinguishes_rejected_writes_from_bad_acknowledgements_or_bounded_reads() {
    let mut f = Fixture::new();
    load(&mut f, ViewerConversationRead::Summary, SUMMARY);
    let sent = send(&mut f, COMMAND, issue()).unwrap();
    let denied = envelope_error(
        r#"{"data":{"addComment":null}}"#,
        "FORBIDDEN",
        r#"["addComment"]"#,
    );
    assert_eq!(
        finish(&mut f, sent, Ok(response(200, &denied)), VIEWER),
        CommentCreateOutcome::Rejected(FileViewedRejection::GraphQlRejected)
    );
    let sent = send(&mut f, COMMAND + 1, issue()).unwrap();
    let missing = acknowledgement("null", false);
    assert_eq!(
        finish(&mut f, sent, Ok(response(200, &missing)), VIEWER),
        CommentCreateOutcome::Uncertain {
            command_id: COMMAND + 1
        }
    );
    assert_eq!(f.wire.0.borrow().len(), 1);

    let node = comment("many", WIRE_BODY, "true", NEWER, false);
    let malformed = ["null".into(), [node.as_str(); 51].join(",")];
    for nodes in malformed {
        let read = confirm(&mut f, None, original(&[])).read.unwrap();
        let reply = f.last_reply(200, &recent_nodes(&nodes, false));
        assert!(matches!(
            confirmed(&mut f, read, reply, VIEWER),
            Err(CommentCreateFailure::Read(ViewerReadError::InvalidField(_)))
        ));
    }
    assert_eq!(f.posts.len(), 2);
}

fn issue() -> CommentCreateTarget {
    CommentCreateTarget::PullRequest(PR.into())
}

fn comment(id: &str, body: &str, authored: &str, date: &str, review: bool) -> String {
    let review = if review {
        r#", "pullRequestReview":{"id":"PRR_created"}"#
    } else {
        ""
    };
    format!(
        r#"{{"id":"{id}","body":{body},"bodyHTML":"<p>Draft</p>","createdAt":"{date}","url":"https://github.com/fixture/project/pull/1#comment","viewerDidAuthor":{authored},"reactionGroups":[{{"content":"EYES","viewerHasReacted":false,"reactors":{{"totalCount":1}}}}]{review}}}"#
    )
}

fn acknowledgement(node: &str, review: bool) -> String {
    if review {
        [
            r#"{"data":{"addPullRequestReviewThreadReply":{"comment":"#,
            node,
            "}}}",
        ]
        .concat()
    } else {
        [
            r#"{"data":{"addComment":{"commentEdge":{"node":"#,
            node,
            "}}}}",
        ]
        .concat()
    }
}

fn recent_nodes(nodes: &str, review: bool) -> String {
    if review {
        [r#"{"data":{"node":{"comments":{"nodes":["#, nodes, "]}}}}"].concat()
    } else {
        [
            r#"{"data":{"repository":{"pullRequest":{"comments":{"nodes":["#,
            nodes,
            "]}}}}}",
        ]
        .concat()
    }
}

fn original(known_ids: &[&str]) -> CommentConfirmation {
    CommentConfirmation {
        body: BODY.into(),
        started: Fields.date(BOUNDARY).unwrap() + Duration::from_secs(1),
        known_ids: known_ids.iter().map(|id| (*id).into()).collect(),
    }
}

fn load(f: &mut Fixture, selection: ViewerConversationRead<'_>, body: &str) {
    f.viewer
        .subscribe_conversation(selection, dashboard(&f.catalog), &f.endpoints, &mut f.reads)
        .unwrap();
    let reply = f.last_reply(200, body);
    f.viewer
        .complete_conversation(reply, dashboard(&f.catalog), &mut f.reads, &Fields)
        .unwrap();
}

fn send(
    f: &mut Fixture,
    id: u128,
    target: CommentCreateTarget,
) -> Result<CommentCreateSubmission, CommentCreateFailure> {
    f.writes.submit_new_comment(
        CommentCreateCommand {
            id,
            target,
            body: BODY.into(),
        },
        context(&mut f.viewer, &f.catalog, VIEWER),
        &f.endpoints,
        &mut f.reads,
        |post| f.posts.push(post),
    )
}

fn finish(
    f: &mut Fixture,
    sent: CommentCreateSubmission,
    reply: Result<Response, TransportFailure>,
    viewer_id: u128,
) -> CommentCreateOutcome {
    sent.finish(
        reply,
        context(&mut f.viewer, &f.catalog, viewer_id),
        &mut f.reads,
        &Fields,
    )
}

fn confirm(
    f: &mut Fixture,
    thread: Option<ViewerThreadReference>,
    original: CommentConfirmation,
) -> CommentConfirmationAdmission {
    f.writes.begin_comment_confirmation(
        thread,
        original,
        context(&mut f.viewer, &f.catalog, VIEWER),
        &f.endpoints,
        &mut f.reads,
    )
}

fn confirmed(
    f: &mut Fixture,
    read: CommentConfirmationRead,
    reply: Completion,
    viewer_id: u128,
) -> Result<Option<ViewerComment>, CommentCreateFailure> {
    read.finish(
        reply,
        context(&mut f.viewer, &f.catalog, viewer_id),
        &mut f.reads,
        &Fields,
        &|id| id.replace("e\u{301}", "é"),
    )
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
        let milliseconds = match value {
            TOO_OLD => 499,
            BOUNDARY => 500,
            "2026-10-10T00:00:01Z" => 1_000,
            NEWER => 2_000,
            _ => return None,
        };
        Some(SystemTime::UNIX_EPOCH + Duration::from_millis(1_791_590_400_000 + milliseconds))
    }
}
