//! A viewer that outlives a configuration change, and replies with odd shapes. Both began as
//! probes of the planner's review.

mod support;

use gh_backend::{ScopeId, viewer as wire};
use serde_json::{Value, json};
use support::scripted::*;
use support::*;
use uuid::Uuid;

/// A complete summary reply.
fn summary() -> Value {
    pull_request(
        json!({"title": "T", "body": "", "state": "OPEN", "isDraft": false,
        "createdAt": "2001-01-01T00:01:00Z", "headRefName": "h", "baseRefName": "b",
        "additions": 1, "deletions": 0, "mergeable": "MERGEABLE", "commits": {"totalCount": 1}}),
    )
}

fn threads() -> Value {
    let page = json!({"hasNextPage": false, "endCursor": null});
    let comment = json!({"id": "c", "body": "text", "url": "https://github.com/c",
        "createdAt": "2001-01-01T00:01:00Z", "lastEditedAt": null});
    pull_request(json!({"reviewThreads": {"pageInfo": page, "nodes": [{
        "id": "t", "path": "a.txt", "isResolved": false, "isOutdated": false,
        "comments": {"nodes": [comment], "pageInfo": page}}]}}))
}

/// The planner's probe: a viewer that is open during a configuration change.
#[test]
fn a_viewer_reads_again_after_a_configuration_change() {
    let gh = FakeGh::new();
    let (mut caller, github, scope, authority) = signed_in(&gh);
    let mut send = |scope: ScopeId, command: Value| {
        let (_, slot) = caller.send(scope, Some(authority), command);
        caller.wait(&slot)
    };
    let change = || {
        json!({"configure": {"_0": {
        "id": Uuid::new_v4(), "dashboardScope": Uuid::new_v4(), "notificationScope": Uuid::new_v4(),
        "retiredNotificationScopes": [], "configuration": {
            "category": "reviewRequested", "repositories": [{"owner": "Fixture", "name": "project"}],
            "notifications": [], "pageSize": 8, "interval": 60}}}})
    };
    for round in 0..3 {
        assert!(send(ScopeId::ROOT, change()).success);
        // The listing of the new configuration finds the network down or takes its own answer.
        std::thread::sleep(std::time::Duration::from_millis(200));
        github.answers.lock().unwrap().clear();
        github.answer(summary());
        let read = send(scope, wire::request(&address(), "summary", json!({})));
        assert!(read.success, "round {round}: {read:?}");
    }
}

/// The planner's probe: a reply with an odd shape fails that read and nothing else.
#[test]
fn an_odd_reply_shape_does_not_stop_the_host() {
    let pull = |value: Value| json!({"data": {"repository": {"pullRequest": value}}});
    let rollup = |contexts: Value| {
        pull(
            json!({"headRefOid": "h", "commits": {"nodes": [{"commit": {"oid": "h",
            "statusCheckRollup": {"state": "FAILURE", "contexts": contexts}}}]}}),
        )
    };
    let cases = [
        ("summary", json!([1])),
        ("summary", json!({"data": []})),
        ("summary", json!({"data": {"repository": "x"}})),
        ("summary", pull(json!("x"))),
        ("activity", pull(json!("x"))),
        (
            "activity",
            pull(json!({"timelineItems": {"nodes": "x", "pageInfo": {}}})),
        ),
        ("threads", pull(json!([]))),
        ("replies", json!({"data": {"node": "x"}})),
        ("replies", json!({"data": "x"})),
        ("checks", rollup(json!([]))),
        (
            "checks",
            rollup(json!({"nodes": ["x"], "pageInfo": {"hasNextPage": false}})),
        ),
        (
            "summary",
            pull(json!({"createdAt": "not a date", "title": "T"})),
        ),
        (
            "files",
            pull(json!({"id": "pr", "baseRefOid": "b", "headRefOid": "h",
            "changedFiles": 1, "files": "x"})),
        ),
    ];
    let gh = FakeGh::new();
    let (mut caller, github, scope, authority) = signed_in(&gh);
    let mut read = |name: &str| {
        let fields = if name == "replies" {
            json!({"threadID": "t"})
        } else {
            json!({})
        };
        let command = wire::request(&address(), name, fields);
        let (_, slot) = caller.send(scope, Some(authority), command);
        caller.wait(&slot)
    };
    for (name, body) in cases {
        github.answers.lock().unwrap().clear();
        // Replies load for a thread that a read has listed.
        if name == "replies" {
            github.answer(threads());
            assert!(read("threads").success);
        }
        github.answer(body.clone());
        let reply = read(name);
        assert!(
            github.answers.lock().unwrap().is_empty(),
            "{name} {body}: not read"
        );
        assert!(!reply.success, "{name} {body}: {reply:?}");
        github.answer(summary());
        let alive = read("summary");
        assert!(alive.success, "after {name} {body}: {alive:?}");
    }
}
