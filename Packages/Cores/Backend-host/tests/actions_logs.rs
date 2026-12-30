//! The log of a job, through both legs: the API redirect and the storage download.

#![cfg(unix)]

mod support;

use gh_backend::{Backend, Scope, ScopeId, viewer as wire};
use serde_json::{Value, json};
use support::scripted::*;
use support::*;

const HEAD: &str = "0123456789012345678901234567890123456789";
const STORAGE: &str = "https://results-receiver.actions.githubusercontent.com/logs/1?sig=fixture";

fn redirect(github: &Scripted, location: &str) {
    github.respond(302, &format!("location:{location}\n"), json!(null));
}

fn text(github: &Scripted, body: Vec<u8>) {
    let headers = "content-type:text/plain; charset=utf-8\n".to_owned();
    github
        .answers
        .lock()
        .unwrap()
        .push_back((200, headers, body));
}

fn failure(name: &str) -> Value {
    json!({"backend": {"_0": {"actions": {"_0": {"diagnostics": {"_0": {name: {}}}}}}}})
}

#[test]
fn the_log_of_a_job_loads_and_bounds_itself() {
    let gh = FakeGh::new();
    let (mut caller, github, scope, authority) = signed_in(&gh);
    let history = caller.host.open(Scope::Diagnostics).unwrap();
    let mut send = |scope: ScopeId, command: Value| {
        let (_, slot) = caller.send(scope, Some(authority), command);
        caller.wait(&slot)
    };
    let url = "https://github.com/fixture/project/actions/runs/918/job/49";
    let run = json!({"__typename": "CheckRun", "name": "build", "status": "COMPLETED",
        "conclusion": "FAILURE", "detailsUrl": url});
    github.answer(pull_request(
        json!({"headRefOid": HEAD, "commits": {"nodes": [{"commit": {
        "oid": HEAD, "statusCheckRollup": {"state": "FAILURE", "contexts": {"nodes": [run],
        "pageInfo": {"hasNextPage": false, "endCursor": null}}}}}]}}),
    ));
    let checks = send(scope, wire::request(&address(), "checks", json!({})));
    let reference =
        checks.value["read"]["_0"]["viewer"]["_0"]["checks"]["_0"]["actionsReference"].clone();
    github.answer(
        json!({"id": 49, "run_id": 918, "run_attempt": 1, "head_sha": HEAD,
        "name": "Tests", "status": "completed", "conclusion": "failure"}),
    );
    github.answer(
        json!({"id": 918, "run_attempt": 1, "head_sha": HEAD, "status": "completed",
        "conclusion": "failure", "created_at": "2026-10-10T00:00:00Z"}),
    );
    github.answer(
        json!({"data": {"repository": {"pullRequest": {"headRefOid": HEAD,
        "repository": {"viewerPermission": "WRITE"}}}}}),
    );
    let details = send(
        scope,
        json!({"read": {"_0": {"actionsFeature": {"_0": {"details": {
            "_0": {"viewer": {"_0": reference}},
            "target": {"job": {"id": 49, "runID": 918}}}}}}}}),
    );
    assert!(details.success, "{details:?}");
    let selection = details.value["read"]["_0"]["actionsFeature"]["_0"]["details"]["_0"].clone();
    let log = |selection: &Value| json!({"read": {"_0": {"actionsFeature": {"_0": {"jobLog": {"_0": selection}}}}}});
    let shown = |value: &Value| value["read"]["_0"]["actionsFeature"]["_0"]["jobLog"]["_0"].clone();

    let before = github.urls.lock().unwrap().len();
    redirect(&github, STORAGE);
    text(&github, b"first\nsecond\n".to_vec());
    let loaded = send(scope, log(&selection));
    assert!(loaded.success, "{loaded:?}");
    assert_eq!(shown(&loaded.value), json!({"text": "first\nsecond\n"}));
    assert_eq!(
        github.urls.lock().unwrap()[before..],
        [
            "https://api.github.com/repos/fixture/project/actions/jobs/49/logs".to_owned(),
            STORAGE.to_owned()
        ]
    );
    assert_eq!(github.authorized.lock().unwrap()[before..], [true, false]);

    redirect(&github, STORAGE);
    text(&github, b"line\n".repeat(20_000));
    let cut = shown(&send(scope, log(&selection)).value);
    assert!(cut["truncation"].is_string(), "{cut}");
    assert!(cut["text"].as_str().unwrap().len() <= 64 * 1024);

    redirect(&github, "https://example.com/logs?sig=fixture");
    assert_eq!(
        send(scope, log(&selection)).value,
        failure("logRedirectRejected")
    );
    // The storage service cannot sign the user out.
    redirect(&github, STORAGE);
    github.respond(401, "", json!(null));
    assert!(!send(scope, log(&selection)).success);
    assert!(
        send(scope, wire::request(&address(), "checks", json!({}))).value
            != json!({"backend": {"_0": {"signedOut": {}}}})
    );

    // The history holds the API leg only. The address of the download is a storage secret.
    let records = send(history, json!({"synchronize": {"wait": false}})).value;
    let records = records.to_string();
    assert!(records.contains("api.github.com/repos/fixture/project/actions/jobs/49/logs"));
    for secret in ["results-receiver", "example.com", "sig="] {
        assert!(!records.contains(secret), "{secret}: {records}");
    }

    let mut unknown = selection.clone();
    unknown["id"] = json!("00000000-0000-0000-0000-000000000000");
    assert_eq!(
        send(scope, log(&unknown)).value,
        json!({"backend": {"_0": {"expiredReference": {}}}})
    );
}
