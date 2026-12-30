//! A retry changes something on GitHub, so one user action sends at most one POST. These tests
//! use the real HTTP transport against a loopback server, which counts what arrives.

#![cfg(unix)]

mod support;

use gh_backend::{Backend, Scope, ScopeId, viewer as wire};
use gh_backend_host::{
    Config, Endpoint, GitHubCli, Request, Response, SystemClock, Transport, TransportError,
    UreqTransport,
};
use gh_settings::Category;
use serde_json::{Value, json};
use std::sync::Arc;
use std::sync::atomic::AtomicBool;
use std::sync::mpsc::{self, Receiver, Sender};
use std::time::Duration;
use support::scripted::{address, pull_request};
use support::*;
use uuid::Uuid;

/// Longer than a test waits, so a held POST can end only for the reason under test.
const NEVER: Duration = Duration::from_secs(600);
const HEAD: &str = "0123456789012345678901234567890123456789";

/// GitHub mode, with each request sent to the loopback server. It reports each retry POST that
/// ended.
struct Loopback(UreqTransport, u16, Sender<()>);

impl Transport for Loopback {
    fn send(&self, request: &Request, cancel: &AtomicBool) -> Result<Response, TransportError> {
        let path = request.url.strip_prefix("https://api.github.com").unwrap();
        let rewired = Request {
            url: format!("http://127.0.0.1:{}{path}", self.1),
            headers: request.headers.clone(),
            body: request.body.clone(),
            limit: request.limit,
            truncate: request.truncate,
        };
        let result = self.0.send(&rewired, cancel);
        if rewired.body.is_some() && rewired.url.contains("/rerun") {
            let _ = self.2.send(());
        }
        result
    }
}

struct Run {
    caller: Caller,
    server: Server,
    authority: Uuid,
    /// The heads of the POSTs that reached the server, GraphQL reads excluded.
    posts: Vec<String>,
    answered: Receiver<()>,
}

impl Run {
    fn new(gh: &FakeGh, timeout: Duration) -> Self {
        let server = Server::new();
        let (ended, answered) = mpsc::channel();
        let caller = Caller::from_config(Config {
            endpoint: Endpoint::GitHub,
            clock: Arc::new(SystemClock::default()),
            credentials: Arc::new(GitHubCli {
                executables: vec![gh.path()],
                timeout: WAIT,
            }),
            transport: Arc::new(Loopback(
                UreqTransport::new(timeout, timeout),
                server.port,
                ended,
            )),
        });
        let mut run = Self {
            caller,
            server,
            authority: Uuid::nil(),
            posts: Vec::new(),
            answered,
        };
        run.answer(json!({"login": "first"}));
        let (_, slot) = run.caller.submit("status");
        run.authority = run.caller.wait(&slot).authority.unwrap();
        run
    }

    fn answer(&self, body: Value) {
        self.server
            .answer(Answer::Json(200, body.to_string().into_bytes()));
    }

    fn start(&mut self, scope: ScopeId, command: Value) -> (gh_backend::Ticket, Slot) {
        self.caller.send(scope, Some(self.authority), command)
    }

    fn send(&mut self, scope: ScopeId, command: Value) -> Outcome {
        let (_, slot) = self.start(scope, command);
        self.caller.wait(&slot)
    }

    /// Reads request heads until the retry POST arrives.
    fn posted(&mut self) {
        loop {
            let head = self.server.arrived();
            if is_retry(&head) {
                return self.posts.push(head);
            }
        }
    }

    /// The retry POSTs that the server ever saw, after a quiet moment for a late repeat.
    fn total(&mut self) -> usize {
        while let Ok(head) = self
            .server
            .requests
            .recv_timeout(Duration::from_millis(500))
        {
            if is_retry(&head) {
                self.posts.push(head);
            }
        }
        self.posts.len()
    }

    /// The selection of the details of a failed job.
    fn selection(&mut self, scope: ScopeId) -> Value {
        let url = "https://github.com/fixture/project/actions/runs/918/job/49";
        let check = json!({"__typename": "CheckRun", "name": "build", "status": "COMPLETED",
            "conclusion": "FAILURE", "detailsUrl": url});
        self.answer(pull_request(
            json!({"headRefOid": HEAD, "commits": {"nodes": [{"commit": {
            "oid": HEAD, "statusCheckRollup": {"state": "FAILURE", "contexts": {"nodes": [check],
            "pageInfo": {"hasNextPage": false, "endCursor": null}}}}}]}}),
        ));
        let checks = self.send(scope, wire::request(&address(), "checks", json!({})));
        let reference =
            checks.value["read"]["_0"]["viewer"]["_0"]["checks"]["_0"]["actionsReference"].clone();
        self.answer(job(HEAD));
        self.answer(run(HEAD));
        self.answer(access(HEAD));
        let details = json!({"details": {
            "_0": {"viewer": {"_0": reference}}, "target": {"job": {"id": 49, "runID": 918}}}});
        let loaded = self.send(scope, json!({"read": feature(details)}));
        assert!(loaded.success, "{loaded:?}");
        loaded.value["read"]["_0"]["actionsFeature"]["_0"]["details"]["_0"].clone()
    }

    /// The reads before the POST of a rerun of failed jobs.
    fn preflight(&self) {
        self.answer(access(HEAD));
        self.answer(run(HEAD));
    }
}

fn is_retry(head: &str) -> bool {
    head.starts_with("post ") && head.lines().next().unwrap().contains("/rerun")
}

fn job(head: &str) -> Value {
    json!({"id": 49, "run_id": 918, "run_attempt": 1, "head_sha": head, "name": "Tests",
        "status": "completed", "conclusion": "failure"})
}

fn run(head: &str) -> Value {
    json!({"id": 918, "run_attempt": 1, "head_sha": head, "status": "completed",
        "conclusion": "failure", "created_at": "2999-01-01T00:00:00Z"})
}

fn access(head: &str) -> Value {
    json!({"data": {"repository": {"pullRequest": {"headRefOid": head,
        "repository": {"viewerPermission": "WRITE"}}}}})
}

fn feature(command: Value) -> Value {
    json!({"_0": {"actionsFeature": {"_0": command}}})
}

fn failed_jobs(selection: &Value, command: Uuid) -> Value {
    let fields = json!({"_0": selection, "command": command});
    json!({"write": feature(json!({"rerunFailedJobs": fields}))})
}

fn uncertain(command: Uuid) -> Value {
    json!({"backend": {"_0": {"uncertain": {"command": command}}}})
}

/// Starts a rerun and holds its POST. Dropping the sender closes the connection.
fn held(run: &mut Run, scope: ScopeId) -> (Value, Uuid, gh_backend::Ticket, Slot, Sender<Vec<u8>>) {
    let selection = run.selection(scope);
    run.preflight();
    let release = run.server.hold();
    let command = Uuid::new_v4();
    let (ticket, slot) = run.start(scope, failed_jobs(&selection, command));
    run.posted();
    (selection, command, ticket, slot, release)
}

fn viewer(run: &mut Run) -> ScopeId {
    run.caller.host.open(Scope::PullRequest(address())).unwrap()
}

#[test]
fn a_timeout_or_a_lost_connection_is_not_repeated() {
    let gh = FakeGh::new();
    for (timeout, offline) in [(Duration::from_secs(1), false), (WAIT, true)] {
        let mut run = Run::new(&gh, timeout);
        let scope = viewer(&mut run);
        let (selection, command, _, slot, release) = held(&mut run, scope);
        // Offline closes the connection with no answer. Otherwise the request times out.
        let release = (!offline).then_some(release);
        assert_eq!(run.caller.wait(&slot).value, uncertain(command));
        drop(release);
        assert!(!run.send(scope, failed_jobs(&selection, command)).success);
        assert_eq!(run.total(), 1, "offline: {offline}");
    }
}

#[test]
fn a_rejected_token_is_not_repeated() {
    let gh = FakeGh::new();
    let mut run = Run::new(&gh, WAIT);
    let scope = viewer(&mut run);
    let selection = run.selection(scope);
    run.preflight();
    run.server.answer(Answer::Json(
        401,
        br#"{"message":"Bad credentials"}"#.to_vec(),
    ));
    assert!(
        !run.send(scope, failed_jobs(&selection, Uuid::new_v4()))
            .success
    );
    assert_eq!(run.total(), 1);
}

#[test]
fn a_cancelled_retry_keeps_its_one_post() {
    let gh = FakeGh::new();
    let mut run = Run::new(&gh, NEVER);
    let scope = viewer(&mut run);
    let (selection, command, ticket, slot, release) = held(&mut run, scope);
    run.caller.host.cancel(ticket);
    // The POST was sent, so the answer is not "cancelled".
    assert_eq!(run.caller.wait(&slot).value, uncertain(command));
    drop(release);
    assert!(!run.send(scope, failed_jobs(&selection, command)).success);
    assert_eq!(run.total(), 1);
}

/// What ends the session or the scope of a waiting retry.
#[derive(Clone, Copy, Debug)]
enum End {
    Account,
    Rejected,
    Close,
}

fn end(run: &mut Run, scope: ScopeId, how: End) {
    match how {
        End::Account => {
            run.answer(json!({"login": "second"}));
            let (_, connected) = run.caller.submit("connectGitHubCLI");
            let connected = run.caller.wait(&connected);
            assert!(connected.success, "{connected:?}");
        }
        End::Rejected => {
            run.server.answer(Answer::Json(
                401,
                br#"{"message":"Bad credentials"}"#.to_vec(),
            ));
            let read = run.send(scope, wire::request(&address(), "summary", json!({})));
            assert_eq!(read.value, json!({"backend": {"_0": {"signedOut": {}}}}));
        }
        End::Close => run.caller.host.close(scope),
    }
}

#[test]
fn a_sent_retry_stays_uncertain_when_its_session_or_scope_ends() {
    let gh = FakeGh::new();
    for how in [End::Account, End::Rejected, End::Close] {
        let mut run = Run::new(&gh, NEVER);
        let scope = viewer(&mut run);
        let (_, command, _, slot, release) = held(&mut run, scope);
        end(&mut run, scope, how);
        // A second answer would panic in the completion.
        assert_eq!(run.caller.wait(&slot).value, uncertain(command), "{how:?}");
        // GitHub answers late. A second answer would panic in the completion.
        release.send(b"{}".to_vec()).unwrap();
        run.answered.recv_timeout(WAIT).expect("the late answer");
        // The worker hands its result to the engine after the transport returns.
        std::thread::sleep(Duration::from_millis(200));
        let (_, status) = run.caller.submit("status");
        run.caller.wait(&status);
        assert_eq!(run.total(), 1, "{how:?}");
    }
}

#[test]
fn a_retry_that_was_not_sent_fails_when_its_session_or_scope_ends() {
    let gh = FakeGh::new();
    for how in [End::Account, End::Rejected, End::Close] {
        let mut run = Run::new(&gh, NEVER);
        let scope = viewer(&mut run);
        let selection = run.selection(scope);
        // The read before the POST is held.
        while run.server.requests.try_recv().is_ok() {}
        let release = run.server.hold();
        let (_, slot) = run.start(scope, failed_jobs(&selection, Uuid::new_v4()));
        run.server.arrived();
        end(&mut run, scope, how);
        assert_eq!(
            run.caller.wait(&slot).value,
            json!({"backend": {"_0": {"cancelled": {}}}}),
            "{how:?}"
        );
        drop(release);
        assert_eq!(run.total(), 0, "{how:?}");
    }
}

#[test]
fn a_rejected_token_on_the_log_api_signs_out() {
    let gh = FakeGh::new();
    let mut run = Run::new(&gh, WAIT);
    let scope = viewer(&mut run);
    let selection = run.selection(scope);
    run.server.answer(Answer::Json(
        401,
        br#"{"message":"Bad credentials"}"#.to_vec(),
    ));
    let log = json!({"read": feature(json!({"jobLog": {"_0": selection}}))});
    let signed_out = json!({"backend": {"_0": {"signedOut": {}}}});
    assert_eq!(run.send(scope, log).value, signed_out);
    let again = run.send(scope, wire::request(&address(), "checks", json!({})));
    assert!(!again.success, "{again:?}");
}

/// A dashboard of the corpus, and the reference of its first row.
fn dashboard(run: &mut Run) -> (ScopeId, Value, impl Fn(&mut Run, Uuid) -> bool + use<>) {
    let scope = run
        .caller
        .host
        .open(Scope::Dashboard(Category::ReviewRequested))
        .unwrap();
    run.server
        .answer(Answer::Json(200, corpus("review-checks")));
    let (dashboard_scope, notification_scope) = (Uuid::new_v4(), Uuid::new_v4());
    let configure = move |run: &mut Run, dashboard_scope: Uuid| {
        let configure = json!({"configure": {"_0": {
            "id": Uuid::new_v4(), "dashboardScope": dashboard_scope,
            "notificationScope": notification_scope, "retiredNotificationScopes": [],
            "configuration": {"category": "reviewRequested",
                "repositories": [{"owner": "Fixture", "name": "project"}],
                "notifications": [], "pageSize": 8, "interval": 60}
        }}});
        run.send(ScopeId::ROOT, configure).success
    };
    assert!(configure(run, dashboard_scope));
    let synchronize = json!({"synchronize": {"wait": true}});
    let row = loop {
        let listed = run.send(scope, synchronize.clone());
        let rows = &listed.value["feed"]["_0"]["snapshot"]["dashboard"]["_0"]["partial"]["_0"];
        if let Some(row) = rows.get(0) {
            break row.clone();
        }
    };
    (scope, row["reference"].clone(), configure)
}

fn job_command(name: &str, reference: &Value, command: Uuid) -> Value {
    let fields = json!({"_0": reference, "runID": 918, "jobID": 49, "command": command});
    json!({"_0": {"dashboard": {"_0": {name: fields}}}})
}

/// The reads before the POST of a rerun of one dashboard job.
fn job_preflight(run: &Run, head: &str) {
    run.answer(self::run(head));
    run.answer(json!({"total_count": 1, "jobs": [job(head)]}));
    run.answer(access(head));
    run.answer(self::run(head));
}

#[test]
fn a_dashboard_retry_is_confirmed_without_a_second_post() {
    let gh = FakeGh::new();
    for accepted in [true, false] {
        let mut run = Run::new(&gh, WAIT);
        let (scope, reference, _) = dashboard(&mut run);
        job_preflight(&run, reference["head"].as_str().unwrap());
        let status = if accepted { 201 } else { 502 };
        run.server.answer(Answer::Json(status, b"{}".to_vec()));
        let command = Uuid::new_v4();
        let rerun = json!({"write": job_command("rerunJob", &reference, command)});
        let written = run.send(scope, rerun);
        assert_eq!(written.success, accepted, "{written:?}");
        if !accepted {
            run.answer(self::run(reference["head"].as_str().unwrap()));
        }
        let confirm = json!({"read": job_command("confirmRetry", &reference, command)});
        let confirmed = run.send(scope, confirm);
        let answer = json!({"retryConfirmed": {"_0": accepted}});
        assert_eq!(
            confirmed.value,
            json!({"read": {"_0": {"dashboard": {"_0": answer}}}})
        );
        assert_eq!(run.total(), 1);
    }
}

#[test]
fn a_configuration_change_retires_a_sent_retry() {
    let gh = FakeGh::new();
    let mut run = Run::new(&gh, NEVER);
    let (scope, reference, configure) = dashboard(&mut run);
    job_preflight(&run, reference["head"].as_str().unwrap());
    let release = run.server.hold();
    let command = Uuid::new_v4();
    let rerun = json!({"write": job_command("rerunJob", &reference, command)});
    let (_, slot) = run.start(scope, rerun.clone());
    run.posted();
    assert!(configure(&mut run, Uuid::new_v4()));
    assert_eq!(run.caller.wait(&slot).value, uncertain(command));
    drop(release);
    assert!(!run.send(scope, rerun).success);
    assert_eq!(run.total(), 1);
}
