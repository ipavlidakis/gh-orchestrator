//! The merge and lifecycle rules that the at-most-once table does not cover.

#![cfg(unix)]

mod support;
// Each test crate uses its own part of the table.
#[allow(dead_code)]
#[path = "viewer_writes/table.rs"]
mod table;

use gh_backend::{ScopeId, viewer as wire};
use serde_json::{Value, json};
use support::once::*;
use support::scripted::{address, pull_request};
use support::*;
use table::*;
use uuid::Uuid;

fn row(name: &str) -> &'static Write {
    WRITES.iter().find(|write| write.name == name).unwrap()
}

/// A merge whose preflight answers with `change` applied to a mergeable pull request.
fn merge_after(operation: Value, change: Value) -> (bool, Value, usize) {
    let gh = FakeGh::new();
    let mut run = Run::new(&gh, WAIT);
    let scope = run.viewer();
    summary(&mut run, scope);
    let mut preflight = summary_fields("", true);
    for (name, value) in change.as_object().unwrap() {
        preflight["data"]["repository"]["pullRequest"][name] = value.clone();
    }
    run.answer(preflight);
    run.answer((row("merge").accepted)());
    let reply = run.send(scope, command(operation, Uuid::new_v4()));
    (reply.success, reply.value, run.total())
}

fn refused() -> Value {
    json!({"backend": {"_0": {"viewer": {"_0": {"actionRejected": {"_0":
        {"refusedMerge": {}}}}}}}})
}

#[test]
fn a_merge_is_sent_only_for_the_head_and_base_that_the_user_saw() {
    for change in [
        json!({"headRefOid": "newer"}),
        json!({"baseRefName": "other"}),
    ] {
        let (_, value, sent) = merge_after(merge("head", false), change);
        assert_eq!((value, sent), (refused(), 0));
    }
    let (_, value, sent) = merge_after(merge("", false), json!({}));
    assert_eq!((value, sent), (refused(), 0));
}

#[test]
fn rules_are_bypassed_only_when_the_operation_says_so() {
    let blocked = || json!({"mergeStateStatus": "BLOCKED", "viewerCanMergeAsAdmin": true});
    let (_, value, sent) = merge_after(merge("head", false), blocked());
    assert_eq!((value, sent), (refused(), 0));
    let (success, _, sent) = merge_after(merge("head", true), blocked());
    assert_eq!((success, sent), (true, 1));
    for field in [
        "bypassRules",
        "expectedHeadOID",
        "expectedBaseRefName",
        "method",
    ] {
        let mut operation = merge("head", true);
        operation["merge"]["_0"]
            .as_object_mut()
            .unwrap()
            .remove(field);
        let (success, value, sent) = merge_after(operation, blocked());
        assert_eq!((success, sent), (false, 0), "{field}: {value}");
    }
}

#[test]
fn an_uncertain_change_succeeds_only_if_the_readback_shows_it() {
    let merged = |head: &str, state: &str| {
        let mut fields = summary_fields("", true);
        fields["data"]["repository"]["pullRequest"]["headRefOid"] = head.into();
        fields["data"]["repository"]["pullRequest"]["state"] = state.into();
        fields
    };
    for (name, readback, success) in [
        ("merge", merged("head", "MERGED"), true),
        ("merge", merged("head", "OPEN"), false),
        ("merge", merged("newer", "MERGED"), false),
        ("updateLifecycle", lifecycle("CLOSED"), true),
        ("updateLifecycle", lifecycle("OPEN"), false),
    ] {
        let gh = FakeGh::new();
        let mut run = Run::new(&gh, WAIT);
        let write = row(name);
        let (scope, _) = ready(&mut run, write);
        run.server.answer(Answer::Json(502, b"{}".to_vec()));
        run.answer(readback);
        let id = Uuid::new_v4();
        let outcome = run.send(scope, command((write.operation)(), id));
        assert_eq!(outcome.success, success, "{name}: {outcome:?}");
        assert!(success || outcome.value == uncertain(id), "{outcome:?}");
        assert_eq!(run.total(), 1, "{name}");
    }
}

/// The UI reads this after an uncertain lifecycle change.
#[test]
fn the_lifecycle_status_read_answers() {
    let gh = FakeGh::new();
    let mut run = Run::new(&gh, WAIT);
    let scope = run.viewer();
    run.answer(lifecycle("CLOSED"));
    let command = wire::request(&address(), "lifecycleStatus", json!({}));
    let reply = run.send(scope, command);
    let status = &reply.value["read"]["_0"]["viewer"]["_0"]["lifecycleStatus"]["_0"];
    assert_eq!(status["state"], "CLOSED", "{reply:?}");
}

/// The mutation that one operation sent, its input, and the reply under `name`.
fn sent(run: &mut Run, scope: ScopeId, operation: Value, name: &str) -> (String, Value, Value) {
    let reply = run.send(scope, command(operation, Uuid::new_v4()));
    assert!(reply.success, "{reply:?}");
    let bodies = std::mem::take(&mut *run.bodies.lock().unwrap());
    let [body] = bodies.as_slice() else {
        panic!("one mutation: {bodies:?}")
    };
    let query = body["query"].as_str().unwrap();
    let mutation = query.split("action: ").nth(1).unwrap();
    let mutation = mutation.split('(').next().unwrap().to_owned();
    let value = reply.value["written"]["_0"]["viewer"]["_0"][name]["_0"].clone();
    (mutation, body["variables"]["input"].clone(), value)
}

#[test]
fn each_merge_action_and_method_sends_its_own_mutation() {
    let gh = FakeGh::new();
    for (method, expected) in [
        ("MERGE", wire::MergeMethod::Merge),
        ("SQUASH", wire::MergeMethod::Squash),
        ("REBASE", wire::MergeMethod::Rebase),
    ] {
        let request = json!({"mergeMethod": method});
        for (action, mutation, change, state, after) in [
            (
                "merge",
                "mergePullRequest",
                json!({}),
                "MERGED",
                Value::Null,
            ),
            (
                "enableAutoMerge",
                "enablePullRequestAutoMerge",
                json!({"viewerCanEnableAutoMerge": true}),
                "OPEN",
                request.clone(),
            ),
            (
                "disableAutoMerge",
                "disablePullRequestAutoMerge",
                json!({"viewerCanDisableAutoMerge": true, "autoMergeRequest": request}),
                "OPEN",
                Value::Null,
            ),
        ] {
            let mut run = Run::new(&gh, WAIT);
            let scope = run.viewer();
            summary(&mut run, scope);
            let mut preflight = summary_fields("", true);
            for (name, value) in change.as_object().unwrap() {
                preflight["data"]["repository"]["pullRequest"][name] = value.clone();
            }
            run.answer(preflight);
            run.answer(json!({"data": {"action": {"pullRequest":
                {"id": "pr", "state": state, "autoMergeRequest": after}}}}));
            let operation = json!({"merge": {"_0": {"action": {action: {}}, "method": method,
                "expectedHeadOID": "head", "expectedBaseRefName": "b", "bypassRules": false}}});
            let (name, input, reply) = sent(&mut run, scope, operation, "merge");
            let exact = match action {
                "disableAutoMerge" => json!({"pullRequestId": "pr"}),
                _ => json!({"expectedHeadOid": "head", "mergeMethod": method,
                    "pullRequestId": "pr"}),
            };
            assert_eq!(
                (name.as_str(), input),
                (mutation, exact),
                "{method} {action}"
            );
            assert_eq!(
                (&reply["id"], &reply["state"]),
                (&json!("pr"), &json!(state))
            );
            let auto: Option<wire::AutoMerge> =
                serde_json::from_value(reply["autoMergeRequest"].clone()).unwrap();
            let auto = auto.map(|auto| auto.merge_method);
            assert_eq!(auto, (action == "enableAutoMerge").then_some(expected));
        }
    }
}

/// The state, draft, archived and locked values of a pull request.
type Stage = (&'static str, bool, bool, bool);

fn stage((state, draft, archived, locked): Stage) -> Value {
    json!({"id": "pr", "state": state, "isDraft": draft, "isArchived": archived,
        "locked": locked, "viewerDidAuthor": true, "viewerCanClose": true,
        "viewerCanReopen": true, "autoMergeRequest": null,
        "repository": {"mergeCommitAllowed": true, "squashMergeAllowed": true,
            "rebaseMergeAllowed": true, "autoMergeAllowed": true, "viewerPermission": "WRITE"}})
}

#[test]
fn each_lifecycle_action_sends_its_own_mutation() {
    const OPEN: Stage = ("OPEN", false, false, false);
    const CLOSED: Stage = ("CLOSED", false, false, false);
    const DRAFT: Stage = ("OPEN", true, false, false);
    const ARCHIVED: Stage = ("OPEN", false, true, false);
    const LOCKED: Stage = ("OPEN", false, false, true);
    let gh = FakeGh::new();
    for (action, mutation, key, before, after) in [
        (
            "readyForReview",
            "markPullRequestReadyForReview",
            "pullRequestId",
            DRAFT,
            OPEN,
        ),
        (
            "convertToDraft",
            "convertPullRequestToDraft",
            "pullRequestId",
            OPEN,
            DRAFT,
        ),
        ("close", "closePullRequest", "pullRequestId", OPEN, CLOSED),
        ("reopen", "reopenPullRequest", "pullRequestId", CLOSED, OPEN),
        (
            "archive",
            "archivePullRequest",
            "pullRequestId",
            OPEN,
            ARCHIVED,
        ),
        (
            "unarchive",
            "unarchivePullRequest",
            "pullRequestId",
            ARCHIVED,
            OPEN,
        ),
        ("lock", "lockLockable", "lockableId", OPEN, LOCKED),
        ("unlock", "unlockLockable", "lockableId", LOCKED, OPEN),
    ] {
        let mut run = Run::new(&gh, WAIT);
        let scope = run.viewer();
        summary(&mut run, scope);
        run.answer(pull_request(stage(before)));
        run.answer(json!({"data": {"action": {"pullRequest": stage(after)}}}));
        let expected = json!({"id": "pr", "state": before.0, "isDraft": before.1});
        let operation = json!({"updateLifecycle": {"action": action, "expected": expected}});
        let (name, input, reply) = sent(&mut run, scope, operation, "lifecycle");
        assert_eq!(
            (name.as_str(), input),
            (mutation, json!({key: "pr"})),
            "{action}"
        );
        let status: wire::LifecycleStatus = serde_json::from_value(reply).unwrap();
        let (state, draft, archived, locked) = after;
        assert_eq!(
            (
                status.state.as_str(),
                status.is_draft,
                status.is_archived,
                status.locked
            ),
            (state, draft, Some(archived), Some(locked)),
            "{action}"
        );
    }
}
