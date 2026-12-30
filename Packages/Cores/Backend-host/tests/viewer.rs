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
    answers: Mutex<VecDeque<Vec<u8>>>,
    urls: Mutex<Vec<String>>,
}

impl Scripted {
    fn answer(&self, body: Value) {
        let body = serde_json::to_vec(&body).unwrap();
        self.answers.lock().unwrap().push_back(body);
    }
}

impl Transport for Scripted {
    fn send(&self, request: &Request, _: &AtomicBool) -> Result<Response, TransportError> {
        self.urls.lock().unwrap().push(request.url.clone());
        let body = self.answers.lock().unwrap().pop_front();
        Ok(Response {
            status: 200,
            headers: "content-type:application/json\n".into(),
            body: body.ok_or(TransportError::Failed)?,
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
