//! The retries of failed jobs, from the details of a check.

#![cfg(unix)]

mod support;

use gh_backend::{Backend, Scope, ScopeId, viewer as wire};
use gh_settings::Category;
use serde_json::{Value, json};
use support::scripted::*;
use support::*;
use uuid::Uuid;

const HEAD: &str = "0123456789012345678901234567890123456789";

fn job() -> Value {
    json!({"id": 49, "run_id": 918, "run_attempt": 1, "head_sha": HEAD, "name": "Tests",
        "status": "completed", "conclusion": "failure"})
}

fn run(attempt: u64) -> Value {
    json!({"id": 918, "run_attempt": attempt, "head_sha": HEAD, "status": "completed",
        "conclusion": "failure", "created_at": "2999-01-01T00:00:00Z"})
}

fn access() -> Value {
    json!({"data": {"repository": {"pullRequest": {"headRefOid": HEAD,
        "repository": {"viewerPermission": "WRITE"}}}}})
}

fn feature(command: Value) -> Value {
    json!({"_0": {"actionsFeature": {"_0": command}}})
}

fn failed_jobs(selection: &Value, command: Uuid) -> Value {
    let fields = json!({"_0": selection, "command": command});
    json!({"write": feature(json!({"rerunFailedJobs": fields}))})
}

fn confirm(selection: &Value, command: Uuid) -> Value {
    let fields = json!({"_0": selection, "command": command});
    json!({"read": feature(json!({"confirmRetry": fields}))})
}

#[test]
fn failed_jobs_rerun_once_and_an_uncertain_post_reads_the_run() {
    let gh = FakeGh::new();
    let (mut caller, github, scope, authority) = signed_in(&gh);
    let mut send = |command: Value| {
        let (_, slot) = caller.send(scope, Some(authority), command);
        caller.wait(&slot)
    };
    let url = "https://github.com/fixture/project/actions/runs/918/job/49";
    let check = json!({"__typename": "CheckRun", "name": "build", "status": "COMPLETED",
        "conclusion": "FAILURE", "detailsUrl": url});
    github.answer(pull_request(
        json!({"headRefOid": HEAD, "commits": {"nodes": [{"commit": {
        "oid": HEAD, "statusCheckRollup": {"state": "FAILURE", "contexts": {"nodes": [check],
        "pageInfo": {"hasNextPage": false, "endCursor": null}}}}}]}}),
    ));
    let checks = send(wire::request(&address(), "checks", json!({})));
    let reference =
        checks.value["read"]["_0"]["viewer"]["_0"]["checks"]["_0"]["actionsReference"].clone();
    let details = json!({"read": feature(json!({"details": {
        "_0": {"viewer": {"_0": reference}}, "target": {"job": {"id": 49, "runID": 918}}}}))});
    let load = |send: &mut dyn FnMut(Value) -> Outcome| {
        github.answer(job());
        github.answer(run(1));
        github.answer(access());
        let loaded = send(details.clone());
        assert!(loaded.success, "{loaded:?}");
        loaded.value["read"]["_0"]["actionsFeature"]["_0"]["details"]["_0"].clone()
    };

    let selection = load(&mut send);
    let before = github.urls.lock().unwrap().len();
    github.answer(access());
    github.answer(run(1));
    github.respond(201, "", json!({}));
    let command = Uuid::new_v4();
    let written = send(failed_jobs(&selection, command));
    assert!(written.success, "{:?}", (&written, &github.urls));
    assert_eq!(
        written.value,
        json!({"written": feature(json!({"rerunAccepted": {}}))})
    );
    assert_eq!(
        github.urls.lock().unwrap().last().unwrap(),
        "https://api.github.com/repos/fixture/project/actions/runs/918/rerun-failed-jobs"
    );
    assert!(
        github.authorized.lock().unwrap()[before..]
            .iter()
            .all(|sent| *sent)
    );
    assert!(
        !send(failed_jobs(&selection, command)).success,
        "one POST per command"
    );

    // The POST gets no answer. The core then reads the run once and confirms only a POST that
    // GitHub accepted.
    let selection = load(&mut send);
    github.answer(access());
    github.answer(run(1));
    let command = Uuid::new_v4();
    let unknown = send(failed_jobs(&selection, command));
    assert_eq!(
        unknown.value,
        json!({"backend": {"_0": {"uncertain": {"command": command}}}}),
        "{:?}",
        github.urls
    );
    github.answer(run(2));
    let confirmed = send(confirm(&selection, command));
    assert_eq!(
        confirmed.value,
        json!({"read": feature(json!({"retryConfirmed": {"_0": false}}))}),
        "{:?}",
        github.urls
    );
    assert_eq!(
        github.urls.lock().unwrap().last().unwrap(),
        "https://api.github.com/repos/fixture/project/actions/runs/918"
    );
}

#[test]
fn a_dashboard_check_reruns_its_job() {
    let gh = FakeGh::new();
    let (mut caller, github, _, authority) = signed_in(&gh);
    let dashboard = caller
        .host
        .open(Scope::Dashboard(Category::ReviewRequested))
        .unwrap();
    let mut send = |scope: ScopeId, command: Value| {
        let (_, slot) = caller.send(scope, Some(authority), command);
        caller.wait(&slot)
    };
    github.answer(serde_json::from_slice(&corpus("review-checks")).unwrap());
    let configure = json!({"configure": {"_0": {
        "id": Uuid::new_v4(), "dashboardScope": Uuid::new_v4(), "notificationScope": Uuid::new_v4(),
        "retiredNotificationScopes": [], "configuration": {
            "category": "reviewRequested", "repositories": [{"owner": "Fixture", "name": "project"}],
            "notifications": [], "pageSize": 8, "interval": 60,
        }
    }}});
    assert!(send(ScopeId::ROOT, configure).success);
    let synchronize = json!({"synchronize": {"wait": true}});
    let row = loop {
        let listed = send(dashboard, synchronize.clone());
        let rows = &listed.value["feed"]["_0"]["snapshot"]["dashboard"]["_0"]["partial"]["_0"];
        if let Some(row) = rows.get(0) {
            break row.clone();
        }
    };
    let reference = row["reference"].clone();
    let rerun = |reference: &Value| {
        let fields = json!({"_0": reference, "runID": 918, "jobID": 49, "command": Uuid::new_v4()});
        json!({"write": {"_0": {"dashboard": {"_0": {"rerunJob": fields}}}}})
    };
    let mut changed = reference.clone();
    changed["head"] = json!("another");
    assert_eq!(
        send(dashboard, rerun(&changed)).value,
        json!({"backend": {"_0": {"expiredReference": {}}}})
    );

    let head = reference["head"].clone();
    let mut original = job();
    original["head_sha"] = head.clone();
    let mut current = run(1);
    current["head_sha"] = head.clone();
    let mut allowed = access();
    allowed["data"]["repository"]["pullRequest"]["headRefOid"] = head;
    github.answer(current.clone());
    github.answer(json!({"total_count": 1, "jobs": [original]}));
    github.answer(allowed);
    github.answer(current);
    github.respond(201, "", json!({}));
    let written = send(dashboard, rerun(&reference));
    assert!(written.success, "{:?}", (&written, &github.urls));
    assert_eq!(
        github.urls.lock().unwrap().last().unwrap(),
        "https://api.github.com/repos/elsewhere/library/actions/jobs/49/rerun"
    );
}
