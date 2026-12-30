//! A fake transport, so a host in GitHub mode can bind a pull request by its address.

use super::{Caller, FakeGh, WAIT};
use gh_backend::{Backend, Scope, ScopeId};
use gh_backend_host::{
    Config, Endpoint, GitHubCli, Request, Response, SystemClock, Transport, TransportError,
};
use gh_models::dashboard::PullRequestAddress;
use gh_settings::Repository;
use serde_json::{Value, json};
use std::collections::VecDeque;
use std::sync::atomic::AtomicBool;
use std::sync::{Arc, Mutex};
use uuid::Uuid;

#[derive(Default)]
pub struct Scripted {
    /// Status, header lines and body. No answer is a network that is down.
    pub answers: Mutex<VecDeque<(u16, String, Vec<u8>)>>,
    pub urls: Mutex<Vec<String>>,
    /// Whether each request carried the token.
    pub authorized: Mutex<Vec<bool>>,
}

impl Scripted {
    pub fn answer(&self, body: Value) {
        self.respond(200, "", body);
    }

    pub fn respond(&self, status: u16, headers: &str, body: Value) {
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
        let authorized = request
            .headers
            .iter()
            .any(|(name, _)| *name == "authorization");
        self.authorized.lock().unwrap().push(authorized);
        let answer = self.answers.lock().unwrap().pop_front();
        let (status, headers, body) = answer.ok_or(TransportError::Failed)?;
        Ok(Response {
            status,
            headers,
            body,
        })
    }
}

pub fn pull(number: u64) -> PullRequestAddress {
    PullRequestAddress {
        repository: Repository::parse("fixture/project").unwrap(),
        number,
    }
}

pub fn address() -> PullRequestAddress {
    pull(1)
}

pub fn signed_in(gh: &FakeGh) -> (Caller, Arc<Scripted>, ScopeId, Uuid) {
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

pub fn pull_request(fields: Value) -> Value {
    let mut revision = json!({"id": "pr", "baseRefOid": "base", "headRefOid": "head"});
    for (name, value) in fields.as_object().unwrap() {
        revision[name] = value.clone();
    }
    json!({"data": {"repository": {"pullRequest": revision}}})
}
