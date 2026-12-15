use super::*;
use gh_rust_github_core::{
    viewer::{
        ViewerConversationRead, ViewerReaction, ViewerReactionContent::*, ViewerThreadReference,
    },
    viewer_writes::{
        CommentCreateCommand, CommentCreateOutcome, CommentCreateTarget, ConversationAction,
        ConversationCommand, ConversationFailure, ConversationOutcome, ConversationSubmission,
        ConversationUpdate, DeleteCommentAdmission, DeleteCommentCommand, DeleteCommentPreflight,
        ReactionUpdate, ThreadResolutionUpdate, ViewerWriteAdmissionError,
    },
};

const SUMMARY: &str = include_str!("../fixtures/viewer/summary.response.json");
const ACTIVITY: &str = include_str!("../fixtures/viewer/activity-first.response.json");
const THREADS: &str = include_str!("../fixtures/viewer/threads-first.response.json");
const REPLIES: &str = include_str!("../fixtures/viewer/replies.response.json");
const ISSUE_PERMISSION: &str =
    include_str!("../fixtures/viewer_writes/delete-permission-issue.request.json");
const REVIEW_PERMISSION: &str =
    include_str!("../fixtures/viewer_writes/delete-permission-review.request.json");
const ISSUE_DELETE: &str = include_str!("../fixtures/viewer_writes/delete-issue.request.json");
const REVIEW_DELETE: &str = include_str!("../fixtures/viewer_writes/delete-review.request.json");
const RESOLVE: &str = include_str!("../fixtures/viewer_writes/resolve-thread.request.json");
const UNRESOLVE: &str = include_str!("../fixtures/viewer_writes/unresolve-thread.request.json");
const ADD: &str = include_str!("../fixtures/viewer_writes/add-reaction.request.json");
const REMOVE: &str = include_str!("../fixtures/viewer_writes/remove-reaction.request.json");
const MUTATION_ID: u128 = 0x70D2A0DD_8BCD_4F9B_8F39_AABBCCDDEEFF;
const DELETE_ACK: &str =
    r#"{"data":{"action":{"clientMutationId":"70D2A0DD-8BCD-4F9B-8F39-AABBCCDDEEFF"}}}"#;
const THREAD_ACK: &str = r#"{"data":{"action":{"thread":{"id":"PRRT_fixture_1","isResolved":true,"viewerCanResolve":false,"viewerCanUnresolve":true}}}}"#;
const REACTION_ACK: &str = r#"{"data":{"action":{"subject":{"id":"R1","viewerCanReact":true,"reactionGroups":[{"content":"HEART","viewerHasReacted":true,"reactors":{"totalCount":7}}]}}}}"#;

#[test]
fn issue_and_review_deletion_pin_permission_and_echo_the_exact_uuid() {
    let mut f = Fixture::new();
    load_activity(&mut f);
    load_threads(&mut f);
    for (index, (id, kind, expected_read, expected_post)) in [
        ("C1", "IssueComment", ISSUE_PERMISSION, ISSUE_DELETE),
        (
            "RC1",
            "PullRequestReviewComment",
            REVIEW_PERMISSION,
            REVIEW_DELETE,
        ),
    ]
    .into_iter()
    .enumerate()
    {
        let command = COMMAND + index as u128;
        let preflight = begin_delete(&mut f, command, id).preflight.unwrap();
        assert_eq!(f.last_request_body(), expected_read.trim_end());
        assert_eq!(
            f.wire.0.borrow().last().unwrap().1.operation,
            "pullRequestCommentDeletePermission"
        );
        let reply = f.last_reply(200, &permission(id, kind, "true", "true"));
        let sent = submit_delete(&mut f, preflight, reply, VIEWER).unwrap();
        assert_post(&f, command, expected_post, "deletePullRequestComment");
        assert_eq!(
            finish(&mut f, sent, Ok(response(200, DELETE_ACK)), VIEWER),
            ConversationOutcome::Confirmed(ConversationUpdate::Deleted)
        );
        assert_eq!(
            begin_delete(&mut f, command, id).preflight.err(),
            Some(ConversationFailure::Admission(
                ViewerWriteAdmissionError::DuplicateCommand
            ))
        );
        assert_eq!(
            begin_delete(&mut f, COMMAND + 10, id).preflight.err(),
            Some(ConversationFailure::TargetChanged)
        );
    }
    assert_eq!(f.posts.len(), 2);
    assert_eq!(f.wire.0.borrow().len(), 4);
}

#[test]
fn deletion_rejects_stale_node_kind_and_permissions_before_dispatch() {
    let mut f = Fixture::new();
    load_activity(&mut f);
    assert_eq!(
        begin_delete(&mut f, COMMAND, "R1").preflight.err(),
        Some(ConversationFailure::DeleteUnavailable)
    );
    assert_eq!(
        begin_delete(&mut f, COMMAND, "outside").preflight.err(),
        Some(ConversationFailure::TargetChanged)
    );
    assert_eq!(f.wire.0.borrow().len(), 1);
    for (index, body) in [
        permission("another", "IssueComment", "true", "true"),
        permission("C1", "PullRequestReviewComment", "true", "true"),
        permission("C1", "PullRequestReview", "true", "true"),
        permission("C1", "IssueComment", "false", "true"),
        permission("C1", "IssueComment", "true", "false"),
        permission("C1", "IssueComment", "null", "true"),
        r#"{"data":{"node":null}}"#.into(),
    ]
    .into_iter()
    .enumerate()
    {
        let preflight = begin_delete(&mut f, COMMAND + index as u128, "C1")
            .preflight
            .unwrap();
        let reply = f.last_reply(200, &body);
        assert_eq!(
            submit_delete(&mut f, preflight, reply, VIEWER).err(),
            Some(ConversationFailure::DeleteUnavailable)
        );
    }
    assert!(f.posts.is_empty());
}

#[test]
fn delete_permission_replaces_only_the_same_authenticated_comment_read() {
    let mut f = Fixture::new();
    load_activity(&mut f);
    load_threads(&mut f);
    let first = begin_delete(&mut f, COMMAND, "C1").preflight.unwrap();
    let request = f.wire.0.borrow()[2].1.clone();
    let anonymous = f
        .reads
        .subscribe(
            f.reads.scope(Partition::Anonymous).unwrap(),
            request.clone(),
        )
        .unwrap();
    let mut ordinary = request;
    ordinary.operation = "pullRequestCommentEditPreflight".into();
    let ordinary = f.reads.subscribe(f.viewer.scope(), ordinary).unwrap();
    let other = begin_delete(&mut f, COMMAND + 1, "RC1").preflight.unwrap();
    let next = begin_delete(&mut f, COMMAND + 2, "C1");
    assert_cancelled(next.invalidated, first.subscription());
    let allowed = permission("C1", "IssueComment", "true", "true");
    assert_eq!(f.reply_at(3, 200, &allowed).subscription, anonymous);
    let mismatch = f.reply_at(4, 200, &allowed);
    assert_eq!(mismatch.subscription, ordinary);
    assert_eq!(
        submit_delete(&mut f, next.preflight.unwrap(), mismatch, VIEWER).err(),
        Some(ConversationFailure::UnexpectedCompletion)
    );
    let review = permission("RC1", "PullRequestReviewComment", "true", "true");
    let reply = f.reply_at(5, 200, &review);
    assert_eq!(reply.subscription, other.subscription());
    assert_eq!(
        submit_delete(&mut f, other, reply, VIEWER + 1).err(),
        Some(ConversationFailure::Admission(
            ViewerWriteAdmissionError::StaleViewer(ViewerError::Retired)
        ))
    );
    assert!(f.posts.is_empty());
}

#[test]
fn resolution_and_reaction_match_swifts_direct_mutations_and_typed_reply() {
    let mut f = Fixture::new();
    load(&mut f, ViewerConversationRead::Summary, SUMMARY);
    load_activity(&mut f);
    let thread = load_threads(&mut f);
    for (index, (resolved, request)) in [(true, RESOLVE), (false, UNRESOLVE)]
        .into_iter()
        .enumerate()
    {
        let command = COMMAND + index as u128;
        let sent = direct(
            &mut f,
            command,
            ConversationAction::Resolution {
                thread: thread.clone(),
                resolved,
            },
        )
        .unwrap();
        assert_post(&f, command, request, "setReviewThreadResolved");
        // Swift returns the resolved state and permissions GitHub reports.
        let expected = ConversationUpdate::Resolution(ThreadResolutionUpdate {
            id: THREAD.into(),
            is_resolved: true,
            viewer_can_resolve: false,
            viewer_can_unresolve: true,
        });
        assert_eq!(
            finish(&mut f, sent, Ok(response(200, THREAD_ACK)), VIEWER),
            ConversationOutcome::Confirmed(expected)
        );
    }
    let sent = direct(&mut f, COMMAND + 2, react("R1", Heart, true)).unwrap();
    assert_post(&f, COMMAND + 2, ADD, "setPullRequestReaction");
    let expected = ConversationUpdate::Reaction(ReactionUpdate {
        id: "R1".into(),
        viewer_can_react: true,
        reaction_groups: vec![ViewerReaction {
            content: Heart,
            viewer_has_reacted: true,
            total_count: 7,
        }],
    });
    assert_eq!(
        finish(&mut f, sent, Ok(response(200, REACTION_ACK)), VIEWER),
        ConversationOutcome::Confirmed(expected)
    );
    let sent = direct(&mut f, COMMAND + 3, react("PR_fixture", Eyes, false)).unwrap();
    assert_post(&f, COMMAND + 3, REMOVE, "setPullRequestReaction");
    let ack = r#"{"data":{"action":{"subject":{"id":"PR_fixture","viewerCanReact":false,"reactionGroups":[]}}}}"#;
    let expected = ConversationUpdate::Reaction(ReactionUpdate {
        id: "PR_fixture".into(),
        viewer_can_react: false,
        reaction_groups: vec![],
    });
    assert_eq!(
        finish(&mut f, sent, Ok(response(200, ack)), VIEWER),
        ConversationOutcome::Confirmed(expected)
    );
    assert_eq!(f.wire.0.borrow().len(), 3);
    assert_eq!(f.posts.len(), 4);
}

#[test]
fn reactions_accept_issued_comments_and_revoke_retired_thread_subjects() {
    let mut f = Fixture::new();
    load_activity(&mut f);
    let thread = load_threads(&mut f);
    load(
        &mut f,
        ViewerConversationRead::Replies {
            thread: &thread,
            after: None,
        },
        REPLIES,
    );
    let created = f
        .writes
        .submit_new_comment(
            CommentCreateCommand {
                id: COMMAND,
                target: CommentCreateTarget::Thread(thread.clone()),
                body: "Created".into(),
            },
            context(&mut f.viewer, &f.catalog, VIEWER),
            &f.endpoints,
            &mut f.reads,
            |post| f.posts.push(post),
        )
        .unwrap();
    let ack = r#"{"data":{"addPullRequestReviewThreadReply":{"comment":{"id":"created","body":"Created","url":"https://github.com/fixture/project/pull/1#r","createdAt":"2026-10-10T00:00:02Z"}}}}"#;
    assert!(matches!(
        created.finish(
            Ok(response(200, ack)),
            context(&mut f.viewer, &f.catalog, VIEWER),
            &mut f.reads,
            &Fields
        ),
        CommentCreateOutcome::Confirmed(_)
    ));
    for (index, (subject, content, token)) in [
        ("C1", ThumbsUp, "THUMBS_UP"),
        ("RC1", ThumbsDown, "THUMBS_DOWN"),
        ("C2", Laugh, "LAUGH"),
        ("C3", Hooray, "HOORAY"),
        ("created", Confused, "CONFUSED"),
        ("created", Rocket, "ROCKET"),
    ]
    .into_iter()
    .enumerate()
    {
        let command = COMMAND + 1 + index as u128;
        let sent = direct(&mut f, command, react(subject, content, true)).unwrap();
        let body = String::from_utf8_lossy(&f.posts.last().unwrap().body);
        assert!(body.ends_with(&format!(r#""content":"{token}","id":"{subject}"}}}}"#)));
        assert_eq!(
            finish(&mut f, sent, Err(TransportFailure), VIEWER),
            ConversationOutcome::Uncertain {
                command_id: command
            }
        );
    }
    for id in ["outside", "E1", "OID1", "PR_fixture"] {
        assert_eq!(
            direct(&mut f, COMMAND + 10, react(id, Heart, true)).err(),
            Some(ConversationFailure::TargetChanged)
        );
    }
    let sent = direct(&mut f, COMMAND + 10, react("C2", Eyes, true)).unwrap();
    f.viewer
        .retain_conversation_threads(&[], dashboard(&f.catalog), &mut f.reads)
        .unwrap();
    assert_eq!(
        direct(&mut f, COMMAND + 11, react("C2", Eyes, true)).err(),
        Some(ConversationFailure::TargetChanged)
    );
    assert_eq!(
        begin_delete(&mut f, COMMAND + 11, "created")
            .preflight
            .err(),
        Some(ConversationFailure::TargetChanged)
    );
    assert_eq!(
        direct(
            &mut f,
            COMMAND + 11,
            ConversationAction::Resolution {
                thread,
                resolved: true
            }
        )
        .err(),
        Some(ConversationFailure::TargetChanged)
    );
    let ack = REACTION_ACK.replace("\"R1\"", "\"C2\"");
    assert_eq!(
        finish(&mut f, sent, Ok(response(200, &ack)), VIEWER),
        ConversationOutcome::Uncertain {
            command_id: COMMAND + 10
        }
    );
    assert_eq!(f.wire.0.borrow().len(), 3);
    assert_eq!(f.posts.len(), 8);
}

#[test]
fn lost_delete_reply_and_wrong_token_consume_the_id_without_a_readback() {
    let mut f = Fixture::new();
    load_activity(&mut f);
    let wrong = DELETE_ACK.replace("70D2A0DD", "AAAAAAAA");
    for (index, reply) in [
        Err(TransportFailure),
        Ok(response(200, &wrong)),
        Ok(response(
            200,
            r#"{"data":{"action":{"clientMutationId":null}}}"#,
        )),
    ]
    .into_iter()
    .enumerate()
    {
        let id = COMMAND + index as u128;
        let sent = delete(&mut f, id);
        assert_eq!(
            finish(&mut f, sent, reply, VIEWER),
            ConversationOutcome::Uncertain { command_id: id }
        );
        assert_eq!(
            f.begin(command(id, true)).preflight.err(),
            Some(FileViewedPreflightError::DuplicateCommand)
        );
    }
    let sent = delete(&mut f, COMMAND + 3);
    let rejected = envelope_error(r#"{"data":{"action":null}}"#, "FORBIDDEN", r#"["action"]"#);
    assert_eq!(
        finish(&mut f, sent, Ok(response(200, &rejected)), VIEWER),
        ConversationOutcome::Rejected(FileViewedRejection::GraphQlRejected)
    );
    let sent = delete(&mut f, COMMAND + 4);
    f.replace_lease();
    assert_eq!(
        finish(&mut f, sent, Ok(response(200, DELETE_ACK)), VIEWER),
        ConversationOutcome::Uncertain {
            command_id: COMMAND + 4
        }
    );
    assert_eq!(f.posts.len(), 5);
    assert_eq!(f.wire.0.borrow().len(), 6);
}

#[test]
fn wrong_identity_missing_typed_state_and_retired_peer_never_confirm_direct_writes() {
    let mut f = Fixture::new();
    load_activity(&mut f);
    let thread = load_threads(&mut f);
    for (index, ack) in [
        THREAD_ACK.replace("PRRT_fixture_1", "another"),
        THREAD_ACK.replace("\"viewerCanResolve\":false", "\"viewerCanResolve\":null"),
    ]
    .into_iter()
    .enumerate()
    {
        let id = COMMAND + index as u128;
        let sent = direct(
            &mut f,
            id,
            ConversationAction::Resolution {
                thread: thread.clone(),
                resolved: true,
            },
        )
        .unwrap();
        assert_eq!(
            finish(&mut f, sent, Ok(response(200, &ack)), VIEWER),
            ConversationOutcome::Uncertain { command_id: id }
        );
    }
    for (index, ack) in [
        REACTION_ACK.replace("\"R1\"", "\"another\""),
        REACTION_ACK.replace("\"HEART\"", "\"UNRECOGNIZED\""),
        r#"{"data":{"action":{"subject":{"id":"R1","viewerCanReact":true,"reactionGroups":null}}}}"#.into(),
        r#"{"data":{"action":{"subject":{"id":"R1","reactionGroups":[]}}}}"#.into(),
    ].into_iter().enumerate() {
        let id = COMMAND + 2 + index as u128;
        let sent = direct(&mut f, id, react("R1", Heart, true)).unwrap();
        assert_eq!(finish(&mut f, sent, Ok(response(200, &ack)), VIEWER), ConversationOutcome::Uncertain { command_id: id });
    }
    let sent = direct(&mut f, COMMAND + 6, react("R1", Heart, true)).unwrap();
    assert_eq!(
        finish(&mut f, sent, Ok(response(200, REACTION_ACK)), VIEWER + 1),
        ConversationOutcome::Uncertain {
            command_id: COMMAND + 6
        }
    );
    assert_eq!(f.wire.0.borrow().len(), 2);
    assert_eq!(f.posts.len(), 7);
}

const THREAD: &str = "PRRT_fixture_1";

fn react(
    id: &str,
    content: gh_rust_github_core::viewer::ViewerReactionContent,
    added: bool,
) -> ConversationAction {
    ConversationAction::Reaction {
        subject_id: id.into(),
        content,
        added,
    }
}

fn permission(id: &str, kind: &str, author: &str, delete: &str) -> String {
    format!(
        r#"{{"data":{{"node":{{"id":"{id}","__typename":"{kind}","viewerDidAuthor":{author},"viewerCanDelete":{delete}}}}}}}"#
    )
}

fn begin_delete(f: &mut Fixture, id: u128, comment_id: &str) -> DeleteCommentAdmission {
    f.writes.begin_delete_comment(
        DeleteCommentCommand {
            id,
            comment_id: comment_id.into(),
            mutation_id: MUTATION_ID,
        },
        context(&mut f.viewer, &f.catalog, VIEWER),
        &f.endpoints,
        &mut f.reads,
    )
}

fn delete(f: &mut Fixture, id: u128) -> ConversationSubmission {
    let preflight = begin_delete(f, id, "C1").preflight.unwrap();
    let reply = f.last_reply(200, &permission("C1", "IssueComment", "true", "true"));
    submit_delete(f, preflight, reply, VIEWER).unwrap()
}

fn submit_delete(
    f: &mut Fixture,
    preflight: DeleteCommentPreflight,
    reply: Completion,
    viewer_id: u128,
) -> Result<ConversationSubmission, ConversationFailure> {
    preflight.submit(
        reply,
        context(&mut f.viewer, &f.catalog, viewer_id),
        &mut f.reads,
        &str::to_owned,
        |post| f.posts.push(post),
    )
}

fn direct(
    f: &mut Fixture,
    id: u128,
    action: ConversationAction,
) -> Result<ConversationSubmission, ConversationFailure> {
    f.writes.submit_conversation_action(
        ConversationCommand { id, action },
        context(&mut f.viewer, &f.catalog, VIEWER),
        &f.endpoints,
        &mut f.reads,
        |post| f.posts.push(post),
    )
}

fn finish(
    f: &mut Fixture,
    sent: ConversationSubmission,
    reply: Result<Response, TransportFailure>,
    viewer_id: u128,
) -> ConversationOutcome {
    sent.finish(
        reply,
        context(&mut f.viewer, &f.catalog, viewer_id),
        &mut f.reads,
        &str::to_owned,
    )
}

fn assert_post(f: &Fixture, id: u128, expected: &str, operation: &str) {
    let post = f.posts.last().unwrap();
    assert_eq!(post.body, expected.trim_end().as_bytes());
    assert_eq!(post.command_id, id);
    assert_eq!(post.operation, operation);
    assert_eq!(post.scope, f.viewer.scope());
    assert_eq!(post.scope.lease(), Some(CREDENTIALS.lease));
    assert!(post.origin == f.endpoints.graphql_origin);
    assert_eq!(post.target, f.endpoints.graphql_target);
}

fn load_activity(f: &mut Fixture) {
    load(
        f,
        ViewerConversationRead::Activity { after: None },
        ACTIVITY,
    );
}

fn load_threads(f: &mut Fixture) -> ViewerThreadReference {
    // The source fixtures reuse C1 across surfaces. GitHub node IDs are global.
    let threads = THREADS.replace("\"id\": \"C1\"", "\"id\": \"RC1\"");
    load(f, ViewerConversationRead::Threads { after: None }, &threads);
    f.viewer.conversation_thread(THREAD).unwrap()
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

struct Fields;

impl DetailFields for Fields {
    fn url(&self, value: &str) -> Option<String> {
        SummaryFields.url(value)
    }
    fn url_parts(&self, _: &str) -> Option<DetailUrlParts> {
        None
    }
    fn date(&self, value: &str) -> Option<SystemTime> {
        let seconds = value.strip_prefix("2026-10-10T00:00:")?.strip_suffix('Z')?;
        let seconds = seconds.parse::<f64>().ok()?;
        Some(
            SystemTime::UNIX_EPOCH
                + Duration::from_secs(1_791_590_400)
                + Duration::from_secs_f64(seconds),
        )
    }
}
