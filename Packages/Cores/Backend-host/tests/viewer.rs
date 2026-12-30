//! The reads of a pull request scope. Only GitHub mode binds by address, so a fake transport
//! stands for api.github.com.

mod support;

use gh_backend::{Backend, Scope, ScopeId, viewer as wire};
use gh_backend_host::{
    Config, Endpoint, GitHubCli, Request, Response, SystemClock, Transport, TransportError,
};
use gh_models::dashboard::PullRequestAddress;
use gh_settings::Repository;
use serde_json::{Value, json};
use std::collections::VecDeque;
use std::sync::atomic::AtomicBool;
use std::sync::{Arc, Mutex};
use support::*;
use uuid::Uuid;

#[derive(Default)]
struct Scripted {
    /// Status, header lines and body. No answer is a network that is down.
    answers: Mutex<VecDeque<(u16, String, Vec<u8>)>>,
    urls: Mutex<Vec<String>>,
}

impl Scripted {
    fn answer(&self, body: Value) {
        self.respond(200, "", body);
    }

    fn respond(&self, status: u16, headers: &str, body: Value) {
        let body = serde_json::to_vec(&body).unwrap();
        let headers = format!("content-type:application/json\n{headers}");
        self.answers
            .lock()
            .unwrap()
            .push_back((status, headers, body));
    }
}

impl Transport for Scripted {
    fn send(&self, request: &Request, _: &AtomicBool) -> Result<Response, TransportError> {
        self.urls.lock().unwrap().push(request.url.clone());
        let answer = self.answers.lock().unwrap().pop_front();
        let (status, headers, body) = answer.ok_or(TransportError::Failed)?;
        Ok(Response {
            status,
            headers,
            body,
        })
    }
}

fn pull(number: u64) -> PullRequestAddress {
    PullRequestAddress {
        repository: Repository::parse("fixture/project").unwrap(),
        number,
    }
}

fn address() -> PullRequestAddress {
    pull(1)
}

fn signed_in(gh: &FakeGh) -> (Caller, Arc<Scripted>, ScopeId, Uuid) {
    let github = Arc::new(Scripted::default());
    github.answer(json!({"login": "signed-rust-fixture"}));
    let mut caller = Caller::from_config(Config {
        endpoint: Endpoint::GitHub,
        clock: Arc::new(SystemClock::default()),
        credentials: Arc::new(GitHubCli {
            executables: vec![gh.path()],
            timeout: WAIT,
        }),
        transport: github.clone(),
    });
    let authority = caller.request("status").authority.unwrap();
    let scope = caller.host.open(Scope::PullRequest(address())).unwrap();
    (caller, github, scope, authority)
}

fn pull_request(fields: Value) -> Value {
    let mut revision = json!({"id": "pr", "baseRefOid": "base", "headRefOid": "head"});
    for (name, value) in fields.as_object().unwrap() {
        revision[name] = value.clone();
    }
    json!({"data": {"repository": {"pullRequest": revision}}})
}

#[test]
fn a_file_page_and_its_patches_arrive_in_chunks() {
    let gh = FakeGh::new();
    let (mut caller, github, scope, authority) = signed_in(&gh);
    let mut read = |name: &str, fields: Value| {
        let command = wire::request(&address(), name, fields);
        let (_, slot) = caller.send(scope, Some(authority), command);
        caller.wait(&slot)
    };

    let file = json!({"path": "a.txt", "additions": 1, "deletions": 0,
        "changeType": "MODIFIED", "viewerViewedState": "UNVIEWED"});
    github.answer(pull_request(json!({"changedFiles": 1,
        "files": {"nodes": [file, null], "pageInfo": {"hasNextPage": false, "endCursor": null}}})));
    let files = read("files", json!({}));
    assert!(files.success, "{files:?}");
    let value = &files.value["read"]["_0"]["viewer"]["_0"]["files"]["_0"];
    assert_eq!(value["files"]["nodes"].as_array().unwrap().len(), 1);
    assert_eq!(value["headRefOid"], "head");

    let text = "+line\n".repeat(20_000);
    github.answer(json!([{"filename": "a.txt", "sha": "0", "patch": text},
        {"filename": "b.bin", "sha": "1"}]));
    github.answer(pull_request(json!({})));
    let page = json!({"id": Uuid::new_v4(), "number": 1,
        "revision": {"id": "pr", "baseRefOid": "base", "headRefOid": "head"}});
    let mut offset = 0;
    let mut bytes = Vec::new();
    let mut chunks = 0;
    loop {
        let reply = read("patchPage", json!({"_0": page, "offset": offset}));
        assert!(reply.success, "{reply:?}");
        let chunk = reply.value["read"]["_0"]["viewer"]["_0"]["patchPage"]["_0"].clone();
        let chunk: wire::PatchChunk = serde_json::from_value(chunk).unwrap();
        bytes.extend(wire::patch_bytes(&chunk.bytes).unwrap());
        chunks += 1;
        let Some(next) = chunk.next_offset else { break };
        offset = next;
    }
    assert!(chunks > 1);
    let patches: Vec<wire::Patch> = serde_json::from_slice(&bytes).unwrap();
    assert_eq!(patches[0].patch.as_deref(), Some(text.as_str()));
    assert!(patches[1].unavailable.is_some());
    // The page is complete, so its transfer is gone.
    let gone = read("patchPage", json!({"_0": page, "offset": 65_536}));
    assert_eq!(
        gone.value,
        json!({"backend": {"_0": {"expiredReference": {}}}})
    );
    let urls = github.urls.lock().unwrap();
    assert!(
        urls.iter()
            .any(|url| url.ends_with("/pulls/1/files?per_page=100&page=1")),
        "{urls:?}"
    );
}

#[test]
fn another_address_and_a_closed_scope_are_refused() {
    let gh = FakeGh::new();
    let (mut caller, github, scope, authority) = signed_in(&gh);
    let other = pull(2);
    let (_, slot) = caller.send(
        scope,
        Some(authority),
        wire::request(&other, "files", json!({})),
    );
    assert_eq!(
        caller.wait(&slot).value,
        json!({"backend": {"_0": {"expiredReference": {}}}})
    );
    assert_eq!(
        github.urls.lock().unwrap().len(),
        1,
        "no read for another address"
    );
}

fn viewer_failure(reason: Value) -> Value {
    json!({"backend": {"_0": {"viewer": {"_0": reason}}}})
}

fn github_failure(failure: Value) -> Value {
    viewer_failure(json!({"gitHub": {"_0": failure}}))
}

#[test]
fn each_failure_has_its_own_reply() {
    let gh = FakeGh::new();
    let (mut caller, github, scope, authority) = signed_in(&gh);
    let mut read = || {
        let command = wire::request(&address(), "summary", json!({}));
        let (_, slot) = caller.send(scope, Some(authority), command);
        caller.wait(&slot).value
    };

    github.respond(404, "", json!({"message": "Not Found"}));
    assert_eq!(
        read(),
        github_failure(json!({"httpStatus": {"_0": 404}})),
        "not found"
    );
    // GraphQL answers a hidden or absent repository with 200 and an error.
    github.answer(json!({"data": {"repository": null},
        "errors": [{"type": "NOT_FOUND", "message": "Could not resolve to a Repository"}]}));
    assert_eq!(
        read(),
        github_failure(json!({"graphQLRejected": {}})),
        "not found, GraphQL"
    );
    github.respond(
        403,
        "x-ratelimit-remaining:10\n",
        json!({"message": "Forbidden"}),
    );
    assert_eq!(
        read(),
        github_failure(json!({"httpStatus": {"_0": 403}})),
        "no access"
    );
    // Offline: the transport has no answer.
    assert_eq!(
        read(),
        github_failure(json!({"transportUnavailable": {}})),
        "offline"
    );
    github.respond(
        403,
        "retry-after:60\n",
        json!({"message": "secondary rate limit"}),
    );
    let limited = read();
    let throttled = &limited["backend"]["_0"]["viewer"]["_0"]["gitHub"]["_0"]["throttled"]["_0"];
    assert_eq!(throttled["bucket"], "secondary", "{limited}");
    assert!(throttled["retryAt"].is_number());
}

#[test]
fn a_rejected_token_ends_the_read_as_signed_out() {
    let gh = FakeGh::new();
    let (mut caller, github, scope, authority) = signed_in(&gh);
    github.respond(401, "", json!({"message": "Bad credentials"}));
    let command = wire::request(&address(), "summary", json!({}));
    let (_, slot) = caller.send(scope, Some(authority), command);
    assert_eq!(
        caller.wait(&slot).value,
        json!({"backend": {"_0": {"signedOut": {}}}})
    );
}

#[test]
fn a_new_head_between_files_and_patches_is_reported() {
    let gh = FakeGh::new();
    let (mut caller, github, scope, authority) = signed_in(&gh);
    let mut read = |name: &str, fields: Value| {
        let (_, slot) = caller.send(
            scope,
            Some(authority),
            wire::request(&address(), name, fields),
        );
        caller.wait(&slot)
    };
    let file = json!({"path": "a.txt", "additions": 1, "deletions": 0,
        "changeType": "MODIFIED", "viewerViewedState": "UNVIEWED"});
    github.answer(pull_request(json!({"changedFiles": 1,
        "files": {"nodes": [file], "pageInfo": {"hasNextPage": false, "endCursor": null}}})));
    assert!(read("files", json!({})).success);
    github.answer(json!([{"filename": "a.txt", "sha": "0", "patch": "+a"}]));
    github.answer(pull_request(json!({"headRefOid": "newer"})));
    let page = json!({"id": Uuid::new_v4(), "number": 1,
        "revision": {"id": "pr", "baseRefOid": "base", "headRefOid": "head"}});
    let reply = read("patchPage", json!({"_0": page, "offset": 0}));
    assert_eq!(
        reply.value,
        viewer_failure(json!({"diffRevisionChanged": {}}))
    );
}

#[test]
fn the_ui_types_accept_each_conversation_reply() {
    let gh = FakeGh::new();
    let (mut caller, github, scope, authority) = signed_in(&gh);
    let mut read = |name: &str, fields: Value| {
        let (_, slot) = caller.send(
            scope,
            Some(authority),
            wire::request(&address(), name, fields),
        );
        let reply = caller.wait(&slot);
        assert!(reply.success, "{name}: {reply:?}");
        reply.value["read"]["_0"]["viewer"]["_0"][name]["_0"].clone()
    };
    let at = "2001-01-01T00:01:00Z";
    let page = json!({"hasNextPage": false, "endCursor": null});
    let comment = json!({"id": "c", "body": "text", "url": "https://github.com/c",
        "createdAt": at, "lastEditedAt": null});

    github.answer(pull_request(
        json!({"title": "T", "body": "", "state": "OPEN",
        "isDraft": false, "createdAt": at, "headRefName": "h", "baseRefName": "b",
        "additions": 1, "deletions": 0, "mergeable": "MERGEABLE", "commits": {"totalCount": 1},
        "labels": {"nodes": [null], "pageInfo": page}}),
    ));
    let summary: wire::Summary = serde_json::from_value(read("summary", json!({}))).unwrap();
    // Dates count from 2001, as Swift writes them.
    assert_eq!(summary.created_at, Some(60.));
    assert!(summary.labels.unwrap().nodes.is_empty());

    let event = json!({"__typename": "IssueComment", "id": "e", "createdAt": at,
        "actor": {"login": "a"}});
    let commit = json!({"__typename": "PullRequestCommit", "commit": {"oid": "abc",
        "messageHeadline": "Fix", "committedDate": at, "url": "https://github.com/x",
        "author": {"name": "Ada", "avatarUrl": "https://github.com/a.png", "user": null}}});
    github.answer(pull_request(json!({"timelineItems":
        {"nodes": [event, {}, commit], "pageInfo": page}})));
    let activity: wire::Page<wire::Activity> =
        serde_json::from_value(read("activity", json!({}))).unwrap();
    assert_eq!(activity.nodes.len(), 2);
    assert_eq!(
        (
            activity.nodes[0].body.as_str(),
            activity.nodes[0].created_at
        ),
        ("", 60.)
    );
    assert_eq!(activity.nodes[1].id, "abc");
    assert_eq!(activity.nodes[1].body, "Fix");
    assert_eq!(activity.nodes[1].author.as_ref().unwrap().login, "Ada");

    github.answer(pull_request(
        json!({"reviewThreads": {"pageInfo": page, "nodes": [{
        "id": "t", "path": "a.txt", "isResolved": false, "isOutdated": false,
        "comments": {"nodes": [comment], "pageInfo": page}}]}}),
    ));
    let threads: wire::Page<wire::Thread> =
        serde_json::from_value(read("threads", json!({}))).unwrap();
    assert_eq!(threads.nodes[0].comments.nodes[0].created_at, 60.);

    github.answer(
        json!({"data": {"node": {"__typename": "PullRequestReviewThread", "id": "t",
        "pullRequest": {"id": "pr"}, "comments": {"nodes": [comment], "pageInfo": page}}}}),
    );
    let replies: wire::Page<wire::Comment> =
        serde_json::from_value(read("replies", json!({"threadID": "t"}))).unwrap();
    assert_eq!(replies.nodes[0].id, "c");

    let run = json!({"__typename": "CheckRun", "name": "build", "status": "COMPLETED",
        "conclusion": "SUCCESS", "detailsUrl": "https://github.com/r"});
    let status = json!({"__typename": "StatusContext", "context": "ci", "state": "FAILURE",
        "targetUrl": "https://ci.example"});
    github.answer(pull_request(
        json!({"commits": {"nodes": [{"commit": {"oid": "head",
        "statusCheckRollup": {"state": "FAILURE",
            "contexts": {"nodes": [run, status], "pageInfo": page}}}}]}}),
    ));
    let checks: wire::ChecksPage = serde_json::from_value(read("checks", json!({}))).unwrap();
    assert_eq!(checks.rollup_state.as_deref(), Some("FAILURE"));
    let row = &checks.checks.nodes[1];
    assert_eq!(
        (row.name.as_str(), row.status.as_str()),
        ("ci", "COMPLETED")
    );
    assert_eq!(row.conclusion.as_deref(), Some("FAILURE"));
}

#[test]
fn the_details_of_a_listed_check_load() {
    let gh = FakeGh::new();
    let (mut caller, github, scope, authority) = signed_in(&gh);
    let mut send = |command: Value| {
        let (_, slot) = caller.send(scope, Some(authority), command);
        caller.wait(&slot)
    };
    let head = "0123456789012345678901234567890123456789";
    let url = "https://github.com/fixture/project/actions/runs/918/job/49";
    let run = json!({"__typename": "CheckRun", "name": "build", "status": "COMPLETED",
        "conclusion": "FAILURE", "detailsUrl": url});
    github.answer(pull_request(
        json!({"headRefOid": head, "commits": {"nodes": [{"commit": {
        "oid": head, "statusCheckRollup": {"state": "FAILURE", "contexts": {"nodes": [run],
        "pageInfo": {"hasNextPage": false, "endCursor": null}}}}}]}}),
    ));
    let checks = send(wire::request(&address(), "checks", json!({})));
    assert!(checks.success, "{checks:?}");
    let reference =
        checks.value["read"]["_0"]["viewer"]["_0"]["checks"]["_0"]["actionsReference"].clone();
    let _: wire::ActionsReference = serde_json::from_value(reference.clone()).unwrap();
    let details = json!({"read": {"_0": {"actionsFeature": {"_0": {"details": {
        "_0": {"viewer": {"_0": reference}}, "target": {"job": {"id": 49, "runID": 918}}}}}}}});

    github.respond(404, "", json!({"message": "Not Found"}));
    let missing = send(details.clone());
    assert_eq!(
        missing.value,
        json!({"backend": {"_0": {"actions": {"_0": {"requestStatus": {"_0": 404}}}}}})
    );

    github.answer(
        json!({"id": 49, "run_id": 918, "run_attempt": 2, "head_sha": head,
        "name": "Integration tests", "status": "completed", "conclusion": "failure"}),
    );
    github.answer(
        json!({"id": 918, "run_attempt": 3, "head_sha": head, "status": "completed",
        "conclusion": "failure", "created_at": "2026-10-10T00:00:00Z"}),
    );
    github.answer(
        json!({"data": {"repository": {"pullRequest": {"headRefOid": head,
        "repository": {"viewerPermission": "READ"}}}}}),
    );
    let loaded = send(details);
    assert!(loaded.success, "{loaded:?}");
    let details = &loaded.value["read"]["_0"]["actionsFeature"]["_0"]["details"];
    assert_eq!(details["_0"]["address"]["number"], 1);
    let shown = &details["_1"];
    assert_eq!(
        (&shown["runID"], &shown["runAttempt"]),
        (&json!(918), &json!(3))
    );
    assert_eq!(
        (&shown["jobID"], &shown["jobAttempt"]),
        (&json!(49), &json!(2))
    );
    assert_eq!(shown["viewerCanRetry"], false);
    assert_eq!(shown["jobSummary"]["name"], "Integration tests", "{shown}");
}
