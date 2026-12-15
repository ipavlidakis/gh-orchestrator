use super::*;
use gh_rust_github_core::{
    viewer::{ViewerCommentKind, ViewerCommentTarget, ViewerMergeMethod},
    viewer_writes::{
        MergeAction, MergeAdmission, MergeCommand, MergeDispatch, MergeFailure, MergeMutation,
        MergeNext, MergeOutcome, MergePreflight, MergeSubmission, MergeUpdate,
        ViewerWriteAdmissionError,
    },
};

use MergeAction::{DisableAutoMerge, EnableAutoMerge, Merge};
use ViewerMergeMethod::{Merge as MergeCommit, Rebase, Squash};

const SUMMARY: &str = include_str!("../fixtures/viewer/summary.response.json");
const SUMMARY_REQUEST: &str = include_str!("../fixtures/viewer/summary.request.json");
const MERGE: &str = include_str!("../fixtures/viewer_writes/merge.request.json");
const ENABLE: &str = include_str!("../fixtures/viewer_writes/enable-auto-merge.request.json");
const DISABLE: &str = include_str!("../fixtures/viewer_writes/disable-auto-merge.request.json");

#[test]
fn merge_paths_pin_the_full_preflight_and_each_exact_swift_mutation() {
    let mut f = Fixture::new();
    let bypass = SUMMARY.replace("CLEAN", "BLOCKED").replace(
        "\"viewerCanMergeAsAdmin\": false",
        "\"viewerCanMergeAsAdmin\": true",
    );
    let enable = summary("OPEN", None).replace("CLEAN", "BLOCKED");
    let disable = summary("OPEN", Some("REBASE"))
        .replace("\"isDraft\": false", "\"isDraft\": true")
        .replace(
            "\"isMergeQueueEnabled\": false",
            "\"isMergeQueueEnabled\": true",
        )
        .replace("MAINTAIN", "READ");
    for (index, (action, method, operation, request, preflight, state, auto_merge)) in [
        (
            Merge,
            Squash,
            "mergePullRequest",
            MERGE,
            bypass,
            "MERGED",
            None,
        ),
        (
            EnableAutoMerge,
            MergeCommit,
            "enablePullRequestAutoMerge",
            ENABLE,
            enable,
            "OPEN",
            Some(MergeCommit),
        ),
        (
            DisableAutoMerge,
            Rebase,
            "disablePullRequestAutoMerge",
            DISABLE,
            disable,
            "OPEN",
            None,
        ),
    ]
    .into_iter()
    .enumerate()
    {
        let id = COMMAND + index as u128;
        let mut command = merge(id, action, method);
        command.bypass_rules = action == Merge;
        let sent = start(&mut f, command, &preflight);
        assert_eq!(f.last_request_body(), SUMMARY_REQUEST);
        assert_eq!(
            f.wire.0.borrow().last().unwrap().1.operation,
            "pullRequestWritePreflight"
        );
        let post = f.posts.last().unwrap();
        assert_eq!(post.body, request.trim_end().as_bytes());
        assert_eq!(post.operation, operation);
        assert_eq!(post.command_id, id);
        assert_eq!(post.scope, f.viewer.scope());
        assert_eq!(post.scope.lease(), Some(CREDENTIALS.lease));
        assert!(post.origin == f.endpoints.graphql_origin);
        assert_eq!(post.target, f.endpoints.graphql_target);
        let echoed = ack(state, auto_merge.map(|_| "MERGE"));
        assert_eq!(
            terminal(finish(&mut f, sent, Ok(response(200, &echoed)), VIEWER)),
            confirmed(state, auto_merge)
        );
        assert_eq!(f.wire.0.borrow().len(), index + 1);
    }
    assert_eq!(f.posts.len(), 3);
}

#[test]
fn confirmed_noop_precedes_permissions_but_requires_the_reviewed_head_and_base() {
    let mut f = Fixture::new();
    for (index, (action, state, method)) in [
        (Merge, "MERGED", None),
        (EnableAutoMerge, "MERGED", None),
        (EnableAutoMerge, "OPEN", Some("SQUASH")),
        (DisableAutoMerge, "OPEN", None),
    ]
    .into_iter()
    .enumerate()
    {
        let id = COMMAND + index as u128;
        let mut command = merge(id, action, Squash);
        command.bypass_rules = true;
        let preflight = begin(&mut f, command).preflight.unwrap();
        let read_only = summary(state, method).replace("MAINTAIN", "READ");
        let reply = f.last_reply(200, &read_only);
        let MergeDispatch::AlreadyApplied(update) =
            submit(&mut f, preflight, reply, VIEWER).unwrap()
        else {
            panic!("expected a confirmed no-op")
        };
        assert_eq!(update.id, "PR_fixture");
        assert_eq!(update.state, state);
        assert_eq!(update.auto_merge_method, method.map(|_| Squash));
    }
    let merged = summary("MERGED", None);
    for (index, current) in [
        merged.replace(HEAD, "moved-head"),
        merged.replace("\"baseRefName\": \"main\"", "\"baseRefName\": \"release\""),
        merged.replace("PR_fixture", ""),
    ]
    .into_iter()
    .enumerate()
    {
        let preflight = begin(&mut f, merge(COMMAND + 10 + index as u128, Merge, Squash))
            .preflight
            .unwrap();
        let reply = f.last_reply(200, &current);
        assert_eq!(
            submit(&mut f, preflight, reply, VIEWER).err(),
            Some(MergeFailure::ReviewedRevisionChanged)
        );
    }
    // The full write summary has PR_fixture. The known Files parent in this
    // viewer is fixture-pr. A private preflight must not replace it.
    let target = ViewerCommentTarget {
        id: "IC_fixture_1".into(),
        pull_request_id: "fixture-pr".into(),
        kind: ViewerCommentKind::Issue,
    };
    assert!(
        f.viewer
            .subscribe_comment(&target, dashboard(&f.catalog), &f.endpoints, &mut f.reads)
            .subscription
            .is_ok()
    );
    assert!(f.posts.is_empty());
}

#[test]
fn action_specific_rules_gate_a_post_after_the_reviewed_revision_matches() {
    let mut f = Fixture::new();
    let open = summary("OPEN", None);
    let cases = [
        (Merge, false, summary("CLOSED", None)),
        (
            Merge,
            false,
            open.replace("\"isDraft\": false", "\"isDraft\": true"),
        ),
        (Merge, false, open.replace("MERGEABLE", "CONFLICTING")),
        (
            Merge,
            false,
            open.replace(
                "\"isMergeQueueEnabled\": false",
                "\"isMergeQueueEnabled\": null",
            ),
        ),
        (
            Merge,
            false,
            open.replace(
                "\"squashMergeAllowed\": true",
                "\"squashMergeAllowed\": false",
            ),
        ),
        (Merge, false, open.replace("MAINTAIN", "READ")),
        (Merge, false, open.replace("CLEAN", "UNKNOWN")),
        (Merge, false, open.replace("CLEAN", "BLOCKED")),
        (Merge, true, open.replace("CLEAN", "BEHIND")),
        (EnableAutoMerge, true, open.clone()),
        (
            EnableAutoMerge,
            false,
            open.replace(
                "\"viewerCanEnableAutoMerge\": true",
                "\"viewerCanEnableAutoMerge\": false",
            ),
        ),
        (
            EnableAutoMerge,
            false,
            open.replace("\"autoMergeAllowed\": true", "\"autoMergeAllowed\": false"),
        ),
        (EnableAutoMerge, false, summary("OPEN", Some("REBASE"))),
        (DisableAutoMerge, true, summary("OPEN", Some("SQUASH"))),
        (DisableAutoMerge, false, summary("OPEN", Some("REBASE"))),
        (
            DisableAutoMerge,
            false,
            summary("OPEN", Some("SQUASH")).replace(
                "\"viewerCanDisableAutoMerge\": true",
                "\"viewerCanDisableAutoMerge\": false",
            ),
        ),
        (DisableAutoMerge, false, summary("CLOSED", Some("SQUASH"))),
    ];
    for (index, (action, bypass, current)) in cases.into_iter().enumerate() {
        let mut command = merge(COMMAND + index as u128, action, Squash);
        command.bypass_rules = bypass;
        let preflight = begin(&mut f, command).preflight.unwrap();
        let reply = f.last_reply(200, &current);
        assert_eq!(
            submit(&mut f, preflight, reply, VIEWER).err(),
            Some(MergeFailure::Unavailable)
        );
    }
    assert!(f.posts.is_empty());
    assert_eq!(f.wire.0.borrow().len(), 17);
}

#[test]
fn ambiguity_reads_the_same_summary_once_and_only_confirms_the_reviewed_target() {
    let mut f = Fixture::new();
    let merged = summary("MERGED", None);
    for (index, (action, reply, observed, confirms)) in [
        (Merge, Err(TransportFailure), merged.clone(), true),
        (
            Merge,
            Err(TransportFailure),
            merged.replace(HEAD, "moved"),
            false,
        ),
        (
            Merge,
            Err(TransportFailure),
            merged.replace("\"baseRefName\": \"main\"", "\"baseRefName\": \"release\""),
            false,
        ),
        (
            Merge,
            Err(TransportFailure),
            merged.replace("PR_fixture", "replaced"),
            false,
        ),
        (
            EnableAutoMerge,
            Ok(response(200, &ack("OPEN", Some("REBASE")))),
            summary("OPEN", Some("SQUASH")),
            true,
        ),
        (
            EnableAutoMerge,
            Ok(response(503, "fixture lost")),
            summary("OPEN", Some("REBASE")),
            false,
        ),
        (
            DisableAutoMerge,
            Ok(response(
                200,
                r#"{"data":{"action":{"pullRequest":{"id":"PR_fixture","state":"OPEN"}}}}"#,
            )),
            summary("OPEN", None),
            true,
        ),
        (
            DisableAutoMerge,
            Ok(response(
                200,
                &envelope_error(
                    &ack("OPEN", None),
                    "FORBIDDEN",
                    r#"["action","pullRequest","autoMergeRequest"]"#,
                ),
            )),
            summary("OPEN", Some("SQUASH")),
            false,
        ),
    ]
    .into_iter()
    .enumerate()
    {
        let id = COMMAND + index as u128;
        let preflight = if action == DisableAutoMerge {
            SUMMARY.to_owned()
        } else {
            summary("OPEN", None)
        };
        let sent = start(&mut f, merge(id, action, Squash), &preflight);
        let recovery = finish(&mut f, sent, reply, VIEWER);
        let MergeNext::Readback(readback) = recovery.next else {
            panic!("expected one targeted readback")
        };
        assert!(recovery.invalidated.is_empty());
        assert_eq!(f.last_request_body(), SUMMARY_REQUEST);
        let completion = f.last_reply(200, &observed);
        assert_eq!(completion.subscription, readback.subscription());
        let result = readback.finish(
            completion,
            context(&mut f.viewer, &f.catalog, VIEWER),
            &mut f.reads,
            &Fields,
        );
        if confirms {
            let state = if action == Merge { "MERGED" } else { "OPEN" };
            assert_eq!(
                result,
                confirmed(state, (action == EnableAutoMerge).then_some(Squash))
            );
        } else {
            assert_eq!(result, MergeOutcome::Uncertain { command_id: id });
        }
    }
    assert_eq!(f.posts.len(), 8);
    assert_eq!(f.wire.0.borrow().len(), 16);
}

#[test]
fn preflight_and_readback_invalidate_only_that_operation_address_and_authentication() {
    let mut f = Fixture::new();
    let initial = begin(&mut f, merge(COMMAND, Merge, Squash))
        .preflight
        .unwrap();
    f.reads.cancel(initial.subscription()).unwrap();
    let request = f.wire.0.borrow()[0].1.clone();
    let scope = f.viewer.scope();
    let same = f.reads.subscribe(scope, request.clone()).unwrap();
    let mut normal_summary = request.clone();
    normal_summary.operation = "pullRequestSummary".into();
    let normal = f.reads.subscribe(scope, normal_summary).unwrap();
    let mut other_pr = request.clone();
    other_pr.body = Some(
        SUMMARY_REQUEST
            .replace(r#""number":1"#, r#""number":2"#)
            .into_bytes(),
    );
    let other = f.reads.subscribe(scope, other_pr).unwrap();
    let public = f
        .reads
        .subscribe(
            f.reads.scope(Partition::Anonymous).unwrap(),
            request.clone(),
        )
        .unwrap();
    let admission = begin(&mut f, merge(COMMAND + 1, Merge, Squash));
    assert_cancelled(admission.invalidated, same);
    let reply = f.last_reply(200, SUMMARY);
    let sent = submitted(submit(&mut f, admission.preflight.unwrap(), reply, VIEWER).unwrap());
    assert_eq!(
        f.begin(command(COMMAND + 1, true)).preflight.err(),
        Some(FileViewedPreflightError::DuplicateCommand)
    );
    let same = f.reads.subscribe(scope, request).unwrap();
    let recovery = finish(&mut f, sent, Err(TransportFailure), VIEWER);
    assert_cancelled(recovery.invalidated, same);
    let MergeNext::Readback(readback) = recovery.next else {
        panic!("expected the targeted readback")
    };
    assert_eq!(f.reply_at(2, 200, SUMMARY).subscription, normal);
    assert_eq!(f.reply_at(3, 200, SUMMARY).subscription, other);
    assert_eq!(f.reply_at(4, 200, SUMMARY).subscription, public);
    let reply = f.last_reply(200, &summary("MERGED", None));
    assert_eq!(
        readback.finish(
            reply,
            context(&mut f.viewer, &f.catalog, VIEWER),
            &mut f.reads,
            &Fields
        ),
        confirmed("MERGED", None)
    );
    assert_eq!(f.posts.len(), 1);
}

#[test]
fn definite_denial_and_replaced_viewer_lease_never_read_back_or_publish_a_held_result() {
    let mut f = Fixture::new();
    let preflight = begin(&mut f, merge(COMMAND, Merge, Squash))
        .preflight
        .unwrap();
    let reply = f.last_reply(200, SUMMARY);
    assert_eq!(
        submit(&mut f, preflight, reply, VIEWER + 1).err(),
        Some(MergeFailure::Admission(
            ViewerWriteAdmissionError::StaleViewer(ViewerError::Retired)
        ))
    );
    assert!(f.posts.is_empty());
    let denial = envelope_error(r#"{"data":null}"#, "FORBIDDEN", r#"["action"]"#);
    let sent = start(&mut f, merge(COMMAND + 1, Merge, Squash), SUMMARY);
    assert_eq!(
        terminal(finish(&mut f, sent, Ok(response(200, &denial)), VIEWER)),
        MergeOutcome::Rejected(FileViewedRejection::GraphQlRejected)
    );
    let sent = start(&mut f, merge(COMMAND + 2, Merge, Squash), SUMMARY);
    let read = start(&mut f, merge(COMMAND + 3, Merge, Squash), SUMMARY);
    let recovery = finish(&mut f, read, Err(TransportFailure), VIEWER);
    let MergeNext::Readback(readback) = recovery.next else {
        panic!("expected readback")
    };
    let held = f.last_reply(200, &summary("MERGED", None));
    let reads = f.wire.0.borrow().len();
    f.replace_lease();
    assert_eq!(
        terminal(finish(
            &mut f,
            sent,
            Ok(response(200, &ack("MERGED", None))),
            VIEWER
        )),
        MergeOutcome::Uncertain {
            command_id: COMMAND + 2
        }
    );
    assert_eq!(
        readback.finish(
            held,
            context(&mut f.viewer, &f.catalog, VIEWER),
            &mut f.reads,
            &Fields
        ),
        MergeOutcome::Uncertain {
            command_id: COMMAND + 3
        }
    );
    assert_eq!(f.wire.0.borrow().len(), reads);
    assert_eq!(f.posts.len(), 3);
}

fn summary(state: &str, method: Option<&str>) -> String {
    SUMMARY
        .replace("\"state\": \"OPEN\"", &format!("\"state\": \"{state}\""))
        .replace(r#"{"mergeMethod": "SQUASH"}"#, &auto_merge(method))
}

fn ack(state: &str, method: Option<&str>) -> String {
    let automatic = auto_merge(method);
    format!(
        r#"{{"data":{{"action":{{"pullRequest":{{"id":"PR_fixture","state":"{state}","autoMergeRequest":{automatic}}}}}}}}}"#
    )
}

fn auto_merge(method: Option<&str>) -> String {
    method.map_or_else(
        || "null".into(),
        |method| format!(r#"{{"mergeMethod":"{method}"}}"#),
    )
}

fn merge(id: u128, action: MergeAction, method: ViewerMergeMethod) -> MergeCommand {
    MergeCommand {
        id,
        action,
        method,
        expected_head_oid: HEAD.into(),
        expected_base_ref_name: "main".into(),
        bypass_rules: false,
    }
}

fn confirmed(state: &str, method: Option<ViewerMergeMethod>) -> MergeOutcome {
    MergeOutcome::Confirmed(MergeUpdate {
        id: "PR_fixture".into(),
        state: state.into(),
        auto_merge_method: method,
    })
}

fn begin(f: &mut Fixture, command: MergeCommand) -> MergeAdmission {
    f.writes.begin_merge(
        command,
        context(&mut f.viewer, &f.catalog, VIEWER),
        &f.endpoints,
        &mut f.reads,
    )
}

fn start(f: &mut Fixture, command: MergeCommand, body: &str) -> MergeSubmission {
    let preflight = begin(f, command).preflight.unwrap();
    let completion = f.last_reply(200, body);
    assert_eq!(completion.subscription, preflight.subscription());
    submitted(submit(f, preflight, completion, VIEWER).unwrap())
}

fn submitted(result: MergeDispatch) -> MergeSubmission {
    let MergeDispatch::Submitted(sent) = result else {
        panic!("expected the single mutation")
    };
    sent
}

fn submit(
    f: &mut Fixture,
    preflight: MergePreflight,
    completion: Completion,
    viewer_id: u128,
) -> Result<MergeDispatch, MergeFailure> {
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
    submission: MergeSubmission,
    response: Result<Response, TransportFailure>,
    viewer_id: u128,
) -> MergeMutation {
    submission.finish(
        response,
        context(&mut f.viewer, &f.catalog, viewer_id),
        &f.endpoints,
        &mut f.reads,
    )
}

fn terminal(result: MergeMutation) -> MergeOutcome {
    assert!(result.invalidated.is_empty());
    let MergeNext::Finished(outcome) = result.next else {
        panic!("expected a terminal mutation result")
    };
    outcome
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
        (value == "2026-10-10T00:00:00.500Z")
            .then(|| SystemTime::UNIX_EPOCH + Duration::from_millis(1_791_590_400_500))
    }
}
