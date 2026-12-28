use super::*;
use gh_rust_github_core::{
    viewer::{ViewerLifecycleState, ViewerLifecycleStatus, ViewerMergeMethod},
    viewer_writes::{
        LifecycleAction, LifecycleAdmission, LifecycleCommand, LifecycleDispatch, LifecycleFailure,
        LifecycleMutation, LifecycleNext, LifecycleOutcome, LifecyclePreflight,
        LifecycleSubmission, ViewerWriteAdmissionError,
    },
};

use LifecycleAction::{Close, ConvertToDraft, ReadyForReview, Reopen};
use ViewerLifecycleState::{Closed, Merged, Open};

const READ: &str = include_str!("../fixtures/viewer/lifecycle.request.json");
const BASE: &str = include_str!("../fixtures/viewer/lifecycle.response.json");
const READY: &str = include_str!("../fixtures/viewer_writes/lifecycle-ready.request.json");
const DRAFT: &str = include_str!("../fixtures/viewer_writes/lifecycle-draft.request.json");
const CLOSE: &str = include_str!("../fixtures/viewer_writes/lifecycle-close.request.json");
const REOPEN: &str = include_str!("../fixtures/viewer_writes/lifecycle-reopen.request.json");

#[test]
fn the_four_lifecycle_routes_match_swift_and_preserve_full_typed_status() {
    let mut f = Fixture::new();
    for (index, (action, state, draft, next_state, next_draft, operation, request)) in [
        (
            ReadyForReview,
            Open,
            true,
            Open,
            false,
            "markPullRequestReadyForReview",
            READY,
        ),
        (
            ConvertToDraft,
            Open,
            false,
            Open,
            true,
            "convertPullRequestToDraft",
            DRAFT,
        ),
        (Close, Open, true, Closed, true, "closePullRequest", CLOSE),
        (
            Reopen,
            Closed,
            true,
            Open,
            true,
            "reopenPullRequest",
            REOPEN,
        ),
    ]
    .into_iter()
    .enumerate()
    {
        let id = COMMAND + index as u128;
        let baseline = expected(id, action, state, draft);
        let submission = start(&mut f, baseline, &node(state, draft));
        assert_eq!(f.last_request_body(), READ);
        let post = f.posts.last().unwrap();
        assert_eq!(post.body, request.trim_end().as_bytes());
        assert_eq!(post.operation, operation);
        assert_eq!(post.command_id, id);
        assert_eq!(post.scope, f.viewer.scope());
        assert_eq!(post.scope.lease(), Some(CREDENTIALS.lease));
        assert!(post.origin == f.endpoints.graphql_origin);
        assert_eq!(post.target, f.endpoints.graphql_target);
        let applied = terminal(finish(
            &mut f,
            submission,
            Ok(response(200, &posted(&node(next_state, next_draft)))),
            VIEWER,
        ));
        let LifecycleOutcome::Confirmed(applied) = applied else {
            panic!("expected a confirmed lifecycle status")
        };
        assert_eq!(applied.id, "PR_fixture");
        assert_eq!(applied.state, next_state);
        assert_eq!(applied.is_draft, next_draft);
        assert_eq!(applied.viewer_can_reopen, Some(next_state == Closed));
        assert_eq!(applied.auto_merge_method, Some(ViewerMergeMethod::Rebase));
        let repository = applied.repository.unwrap();
        assert!(repository.rebase_merge_allowed);
        assert!(!repository.squash_merge_allowed);
        assert_eq!(f.wire.0.borrow().len(), index + 1);
    }
    assert_eq!(f.posts.len(), 4);
}

/// Archive and lock use other input fields and payload records than the stage changes.
#[test]
fn archive_and_lock_require_their_roles_and_confirm_the_requested_flag() {
    use LifecycleAction::{Archive, Lock, Unarchive, Unlock};
    let status = |archived: bool, locked: bool, role: &str| {
        let role = format!("\"viewerPermission\": \"{role}\"");
        node(Open, false)
            .replace(
                "\"isArchived\": false",
                &format!("\"isArchived\": {archived}, \"locked\": {locked}"),
            )
            .replace("\"viewerPermission\": \"MAINTAIN\"", &role)
    };
    let mut f = Fixture::new();
    for (index, (action, before, after, input, record)) in [
        (
            Archive,
            (false, false),
            (true, false),
            "ArchivePullRequestInput",
            "{ pullRequest {",
        ),
        (
            Unarchive,
            (true, false),
            (false, false),
            "UnarchivePullRequestInput",
            "{ pullRequest {",
        ),
        (
            Lock,
            (false, false),
            (false, true),
            "LockLockableInput",
            "pullRequest: lockedRecord { ... on PullRequest {",
        ),
        (
            Unlock,
            (false, true),
            (false, false),
            "UnlockLockableInput",
            "pullRequest: unlockedRecord { ... on PullRequest {",
        ),
    ]
    .into_iter()
    .enumerate()
    {
        let locks = matches!(action, Lock | Unlock);
        let id = COMMAND + 2 * index as u128;
        let denied = begin(&mut f, expected(id, action, Open, false))
            .preflight
            .unwrap();
        let reply = f.last_reply(
            200,
            &read(&status(
                before.0,
                before.1,
                if locks { "TRIAGE" } else { "READ" },
            )),
        );
        assert!(matches!(
            submit(&mut f, denied, reply, VIEWER),
            Err(LifecycleFailure::UnavailableLifecycle)
        ));
        let role = if locks { "WRITE" } else { "TRIAGE" };
        let submission = start(
            &mut f,
            expected(id + 1, action, Open, false),
            &status(before.0, before.1, role),
        );
        let body = std::str::from_utf8(&f.posts.last().unwrap().body).unwrap();
        assert!(body.contains(input) && body.contains(record), "{body}");
        let field = if locks { "lockableId" } else { "pullRequestId" };
        assert!(
            body.ends_with(&format!(r#""input":{{"{field}":"PR_fixture"}}}}}}"#)),
            "{body}"
        );
        let applied = terminal(finish(
            &mut f,
            submission,
            Ok(response(200, &posted(&status(after.0, after.1, role)))),
            VIEWER,
        ));
        let LifecycleOutcome::Confirmed(applied) = applied else {
            panic!("expected a confirmed lifecycle status")
        };
        assert_eq!(
            (applied.is_archived, applied.locked),
            (Some(after.0), Some(after.1))
        );
    }
}

#[test]
fn an_already_applied_state_is_returned_after_only_a_same_node_read() {
    let mut f = Fixture::new();
    for (index, (action, state, draft)) in [
        (ReadyForReview, Open, false),
        (ConvertToDraft, Open, true),
        (Close, Closed, false),
        (Reopen, Open, true),
    ]
    .into_iter()
    .enumerate()
    {
        let preflight = begin(
            &mut f,
            expected(COMMAND + index as u128, action, Merged, !draft),
        )
        .preflight
        .unwrap();
        let current = node(state, draft).replace("\"isArchived\": false", "\"isArchived\": true");
        let reply = f.last_reply(200, &read(&current));
        let LifecycleDispatch::AlreadyApplied(status) =
            submit(&mut f, preflight, reply, VIEWER).unwrap()
        else {
            panic!("expected the applied status")
        };
        assert_eq!(status.state, state);
        assert_eq!(status.is_draft, draft);
        assert_eq!(status.is_archived, Some(true));
    }
    let preflight = begin(&mut f, expected(COMMAND + 4, Reopen, Closed, true))
        .preflight
        .unwrap();
    let reply = f.last_reply(
        200,
        &read(&node(Open, false).replace("PR_fixture", "different-node")),
    );
    assert_eq!(
        submit(&mut f, preflight, reply, VIEWER).err(),
        Some(LifecycleFailure::StaleLifecycle)
    );
    assert!(f.posts.is_empty());
    assert_eq!(f.wire.0.borrow().len(), 5);
}

#[test]
fn stale_baseline_and_fresh_archive_and_action_permissions_can_block_writes() {
    let mut f = Fixture::new();
    let open = node(Open, true);
    let closed = node(Closed, true);
    let cases = [
        (
            ReadyForReview,
            Open,
            true,
            open.replace("MAINTAIN", "READ"),
            LifecycleFailure::UnavailableLifecycle,
        ),
        (
            ConvertToDraft,
            Open,
            false,
            node(Open, false).replace("\"isArchived\": false", "\"isArchived\": null"),
            LifecycleFailure::UnavailableLifecycle,
        ),
        (
            Close,
            Open,
            true,
            open.replace("\"viewerCanClose\": true", "\"viewerCanClose\": false"),
            LifecycleFailure::UnavailableLifecycle,
        ),
        (
            Reopen,
            Closed,
            true,
            closed.replace("\"viewerCanReopen\": true", "\"viewerCanReopen\": null"),
            LifecycleFailure::UnavailableLifecycle,
        ),
        (
            Close,
            Open,
            true,
            node(Open, false),
            LifecycleFailure::StaleLifecycle,
        ),
        (
            Reopen,
            Closed,
            true,
            node(Merged, true),
            LifecycleFailure::StaleLifecycle,
        ),
        (
            ReadyForReview,
            Open,
            true,
            open.replace("PR_fixture", "other-node"),
            LifecycleFailure::StaleLifecycle,
        ),
    ];
    for (index, (action, state, draft, current, error)) in cases.into_iter().enumerate() {
        let preflight = begin(
            &mut f,
            expected(COMMAND + index as u128, action, state, draft),
        )
        .preflight
        .unwrap();
        let reply = f.last_reply(200, &read(&current));
        assert_eq!(submit(&mut f, preflight, reply, VIEWER).err(), Some(error));
    }
    assert_eq!(f.wire.0.borrow().len(), 7);
    assert!(f.posts.is_empty());

    // Author or repository write authority changes draft state. Close and
    // reopen depend on their dedicated capabilities, even with READ access.
    let author = open
        .replace("MAINTAIN", "READ")
        .replace("\"viewerDidAuthor\": false", "\"viewerDidAuthor\": true");
    for (index, (action, state, current)) in [
        (ReadyForReview, Open, author),
        (
            ConvertToDraft,
            Open,
            node(Open, false).replace("MAINTAIN", "WRITE"),
        ),
        (
            ConvertToDraft,
            Open,
            node(Open, false).replace("MAINTAIN", "ADMIN"),
        ),
        (Close, Open, open.replace("MAINTAIN", "READ")),
        (Reopen, Closed, closed.replace("MAINTAIN", "READ")),
    ]
    .into_iter()
    .enumerate()
    {
        let draft = !matches!(action, ConvertToDraft);
        start(
            &mut f,
            expected(COMMAND + 10 + index as u128, action, state, draft),
            &current,
        );
    }
    assert_eq!(f.posts.len(), 5);
}

#[test]
fn a_lost_reply_reads_one_target_and_reserves_the_id_for_all_viewer_writes() {
    let mut f = Fixture::new();
    let submission = start(
        &mut f,
        expected(COMMAND, Close, Open, true),
        &node(Open, true),
    );
    assert_eq!(
        f.begin(command(COMMAND, true)).preflight.err(),
        Some(FileViewedPreflightError::DuplicateCommand)
    );
    let request = f.wire.0.borrow()[0].1.clone();
    let same = f
        .reads
        .subscribe(f.viewer.scope(), request.clone())
        .unwrap();
    let public = f
        .reads
        .subscribe(
            f.reads.scope(Partition::Anonymous).unwrap(),
            request.clone(),
        )
        .unwrap();
    let mut other_pr = request;
    other_pr.body = Some(READ.replace(r#""number":1"#, r#""number":2"#).into_bytes());
    let other_pr = f.reads.subscribe(f.viewer.scope(), other_pr).unwrap();
    let result = finish(&mut f, submission, Err(TransportFailure), VIEWER);
    assert_cancelled(result.invalidated, same);
    assert_eq!(f.last_request_body(), READ);
    assert_eq!(f.reply_at(2, 200, BASE).subscription, public);
    assert_eq!(f.reply_at(3, 200, BASE).subscription, other_pr);
    let LifecycleNext::Readback(readback) = result.next else {
        panic!("expected one readback")
    };
    let reply = f.last_reply(200, &read(&node(Closed, false)));
    assert_eq!(reply.subscription, readback.subscription());
    let confirmed = readback.finish(
        reply,
        context(&mut f.viewer, &f.catalog, VIEWER),
        &mut f.reads,
        &Offline,
    );
    assert!(
        matches!(confirmed, LifecycleOutcome::Confirmed(status) if status.state == Closed && !status.is_draft)
    );
    f.replace_lease();
    assert_eq!(
        begin(&mut f, expected(COMMAND, Reopen, Closed, true))
            .preflight
            .err(),
        Some(LifecycleFailure::Admission(
            ViewerWriteAdmissionError::DuplicateCommand
        ))
    );
    assert_eq!(f.posts.len(), 1);
    assert_eq!(f.wire.0.borrow().len(), 5);
}

#[test]
fn ambiguous_replies_require_matching_readback_and_definite_denials_end_immediately() {
    let mut f = Fixture::new();
    let expected_open = node(Open, true);
    let wrong = node(Closed, true).replace("PR_fixture", "other-node");
    let partial = envelope_error(
        &posted(&node(Closed, true)),
        "FORBIDDEN",
        r#"["action","pullRequest","state"]"#,
    );
    let cases = [
        (200, posted(&expected_open), read(&expected_open)),
        (200, posted(&wrong), read(&wrong)),
        (
            200,
            partial,
            r#"{"data":{"repository":{"pullRequest":null}}}"#.into(),
        ),
        (408, "timeout".into(), read(&node(Merged, true))),
    ];
    for (index, (status, mutation, confirmation)) in cases.into_iter().enumerate() {
        let command_id = COMMAND + index as u128;
        let submission = start(
            &mut f,
            expected(command_id, Close, Open, true),
            &expected_open,
        );
        let result = finish(&mut f, submission, Ok(response(status, &mutation)), VIEWER);
        let LifecycleNext::Readback(pending) = result.next else {
            panic!("expected the targeted readback")
        };
        assert!(result.invalidated.is_empty());
        let reply = f.last_reply(200, &confirmation);
        assert_eq!(
            pending.finish(
                reply,
                context(&mut f.viewer, &f.catalog, VIEWER),
                &mut f.reads,
                &Offline
            ),
            LifecycleOutcome::Uncertain { command_id }
        );
    }
    for (index, (status, body, error)) in [
        (
            403,
            "fixture denied".into(),
            FileViewedRejection::HttpStatus(403),
        ),
        (
            200,
            envelope_error(r#"{"data":null}"#, "FORBIDDEN", r#"["action"]"#),
            FileViewedRejection::GraphQlRejected,
        ),
    ]
    .into_iter()
    .enumerate()
    {
        let submission = start(
            &mut f,
            expected(COMMAND + 5 + index as u128, Close, Open, true),
            &expected_open,
        );
        assert_eq!(
            terminal(finish(
                &mut f,
                submission,
                Ok(response(status, &body)),
                VIEWER
            )),
            LifecycleOutcome::Rejected(error)
        );
    }
    assert_eq!(f.posts.len(), 6);
    assert_eq!(f.wire.0.borrow().len(), 10);
}

#[test]
fn preflight_mutation_and_readback_reject_late_results_after_peer_or_lease_replacement() {
    let mut f = Fixture::new();
    let preflight = begin(&mut f, expected(COMMAND, Close, Open, true))
        .preflight
        .unwrap();
    let reply = f.last_reply(200, BASE);
    assert_eq!(
        submit(&mut f, preflight, reply, VIEWER + 1).err(),
        Some(LifecycleFailure::Admission(
            ViewerWriteAdmissionError::StaleViewer(ViewerError::Retired)
        ))
    );
    assert!(f.posts.is_empty());

    let post_id = COMMAND + 1;
    let submission = start(
        &mut f,
        expected(post_id, Close, Open, true),
        &node(Open, true),
    );
    let read_id = COMMAND + 2;
    let second = start(
        &mut f,
        expected(read_id, Close, Open, true),
        &node(Open, true),
    );
    let recovery = finish(&mut f, second, Err(TransportFailure), VIEWER);
    let LifecycleNext::Readback(readback) = recovery.next else {
        panic!("expected readback")
    };
    let held = f.last_reply(200, &read(&node(Closed, false)));
    let reads = f.wire.0.borrow().len();
    f.replace_lease();
    let old_mutation = finish(
        &mut f,
        submission,
        Ok(response(200, &posted(&node(Closed, true)))),
        VIEWER,
    );
    assert_eq!(
        terminal(old_mutation),
        LifecycleOutcome::Uncertain {
            command_id: post_id
        }
    );
    assert_eq!(
        readback.finish(
            held,
            context(&mut f.viewer, &f.catalog, VIEWER),
            &mut f.reads,
            &Offline
        ),
        LifecycleOutcome::Uncertain {
            command_id: read_id
        }
    );
    assert_eq!(f.wire.0.borrow().len(), reads);
    assert_eq!(f.posts.len(), 2);
}

fn node(state: ViewerLifecycleState, draft: bool) -> String {
    let value = BASE.split_once("\"pullRequest\": ").unwrap().1;
    let value = value
        .trim()
        .strip_suffix('}')
        .unwrap()
        .trim_end()
        .strip_suffix("}}")
        .unwrap();
    let state_text = match state {
        Open => "OPEN",
        Closed => "CLOSED",
        Merged => "MERGED",
    };
    value
        .replace("OPEN", state_text)
        .replace("\"isDraft\": true", &format!("\"isDraft\": {draft}"))
        .replace(
            "\"viewerCanClose\": true",
            &format!("\"viewerCanClose\": {}", state == Open),
        )
        .replace(
            "\"viewerCanReopen\": false",
            &format!("\"viewerCanReopen\": {}", state == Closed),
        )
}

fn read(node: &str) -> String {
    format!(r#"{{"data":{{"repository":{{"pullRequest":{node}}}}}}}"#)
}

fn posted(node: &str) -> String {
    format!(r#"{{"data":{{"action":{{"pullRequest":{node}}}}}}}"#)
}

fn expected(
    id: u128,
    action: LifecycleAction,
    state: ViewerLifecycleState,
    is_draft: bool,
) -> LifecycleCommand {
    LifecycleCommand {
        id,
        action,
        expected: ViewerLifecycleStatus {
            id: "PR_fixture".into(),
            state,
            is_draft,
            is_archived: Some(true),
            locked: None,
            viewer_did_author: Some(false),
            viewer_can_close: None,
            viewer_can_reopen: None,
            repository: None,
            auto_merge_method: None,
        },
    }
}

fn begin(f: &mut Fixture, command: LifecycleCommand) -> LifecycleAdmission {
    f.writes.begin_lifecycle(
        command,
        context(&mut f.viewer, &f.catalog, VIEWER),
        &f.endpoints,
        &mut f.reads,
    )
}

fn start(f: &mut Fixture, command: LifecycleCommand, before: &str) -> LifecycleSubmission {
    let preflight = begin(f, command).preflight.unwrap();
    let reply = f.last_reply(200, &read(before));
    assert_eq!(reply.subscription, preflight.subscription());
    let LifecycleDispatch::Submitted(submission) = submit(f, preflight, reply, VIEWER).unwrap()
    else {
        panic!("expected the requested mutation")
    };
    submission
}

fn submit(
    f: &mut Fixture,
    preflight: LifecyclePreflight,
    completion: Completion,
    viewer_id: u128,
) -> Result<LifecycleDispatch, LifecycleFailure> {
    preflight.submit(
        completion,
        context(&mut f.viewer, &f.catalog, viewer_id),
        &mut f.reads,
        &Offline,
        |post| f.posts.push(post),
    )
}

fn finish(
    f: &mut Fixture,
    submission: LifecycleSubmission,
    response: Result<Response, TransportFailure>,
    viewer_id: u128,
) -> LifecycleMutation {
    submission.finish(
        response,
        context(&mut f.viewer, &f.catalog, viewer_id),
        &f.endpoints,
        &mut f.reads,
    )
}

fn terminal(result: LifecycleMutation) -> LifecycleOutcome {
    assert!(result.invalidated.is_empty());
    let LifecycleNext::Finished(outcome) = result.next else {
        panic!("expected a terminal mutation result")
    };
    outcome
}
