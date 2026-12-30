//! The merge and lifecycle rules that the at-most-once table does not cover.

#![cfg(unix)]

mod support;
// Each test crate uses its own part of the table.
#[allow(dead_code)]
#[path = "viewer_writes/table.rs"]
mod table;

use serde_json::{Value, json};
use support::once::*;
use support::scripted::address;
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
    let command = gh_backend::viewer::request(&address(), "lifecycleStatus", json!({}));
    let reply = run.send(scope, command);
    let status = &reply.value["read"]["_0"]["viewer"]["_0"]["lifecycleStatus"]["_0"];
    assert_eq!(status["state"], "CLOSED", "{reply:?}");
}
