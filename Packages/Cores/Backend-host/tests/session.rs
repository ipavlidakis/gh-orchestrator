//! The session commands against a loopback GitHub and a fake `gh`.

mod support;

use gh_backend::{Backend, Scope, ScopeId};
use gh_backend_host::{
    CliFailure, Clock, Config, Credentials, Endpoint, GitHubCli, Request, Response, SystemClock,
    Token, Transport, TransportError,
};
use serde_json::{Value, json};
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Arc, mpsc};
use std::time::{Duration, Instant};
use support::*;

fn cli(name: &str) -> Value {
    json!({"gitHubCLI": {"_0": name}})
}

fn backend(name: &str) -> Value {
    json!({"backend": {"_0": {name: {}}}})
}

fn login(outcome: &Outcome) -> &str {
    outcome
        .value
        .pointer("/ready/account")
        .and_then(Value::as_str)
        .unwrap_or_else(|| panic!("{outcome:?}"))
}

#[test]
fn status_connects_once_and_keeps_the_authority() {
    let (server, gh) = (Server::new(), FakeGh::new());
    let mut caller = Caller::new(&server, &gh);
    let first = caller.request("status");
    assert_eq!(login(&first), "fixture");
    let second = caller.request("status");
    assert_eq!(first, second);
    assert_eq!(gh.calls().len(), 1, "a session does not read gh again");
    assert_eq!(server.count.load(std::sync::atomic::Ordering::SeqCst), 1);
    let head = server.arrived();
    assert!(head.starts_with("get /user http/1.1"), "{head}");
    assert!(
        head.contains(&format!("authorization: bearer {TOKEN}")),
        "{head}"
    );
    assert!(!head.contains("cookie"), "{head}");
    assert!(!format!("{first:?}").contains(TOKEN));
    assert_eq!(
        gh_rust_backend_bridge::host::platform_calls(),
        0,
        "no session command converts"
    );
}

#[test]
fn a_reconnect_replaces_the_account_the_authority_and_the_scopes() {
    let (server, gh) = (Server::new(), FakeGh::new());
    let mut caller = Caller::new(&server, &gh);
    let first = caller.request("status");
    let scope = caller.host.open(Scope::Diagnostics).unwrap();
    server.answer(Answer::Json(200, account("other")));
    let connected = caller.request("connectGitHubCLI");
    assert_eq!(connected.value, json!({"authorized": {"account": "other"}}));
    assert_eq!(connected.authority, None);
    let second = caller.request("status");
    assert_eq!(login(&second), "other");
    assert_ne!(first.authority, second.authority);
    assert!(
        caller
            .host
            .submit(scope, None, json!({"status": {}}), Box::new(|_, _, _| {}))
            .is_none()
    );
    let (_, stale) = caller.submit_on(gh_backend::ScopeId::ROOT, first.authority, "status");
    assert_eq!(caller.wait(&stale).value, backend("staleGeneration"));
}

#[test]
fn gh_failures_end_the_session() {
    let (server, gh) = (Server::new(), FakeGh::new());
    let mut caller = Caller::new(&server, &gh);
    for (mode, reason) in [
        ("logged-out", "loggedOut"),
        ("outdated", "outdated"),
        ("broken", "unusable"),
        ("malformed", "unusable"),
        ("flood", "unusable"),
    ] {
        gh.mode("ok");
        assert!(caller.request("status").success);
        gh.mode(mode);
        assert_eq!(caller.failure("connectGitHubCLI"), cli(reason), "{mode}");
        assert_eq!(
            caller.failure("status"),
            cli(reason),
            "{mode}: the session ended"
        );
    }
}

#[test]
fn a_missing_gh_is_missing() {
    let (server, gh) = (Server::new(), FakeGh::new());
    let mut caller = Caller::with(server.port, gh.directory.join("absent"), WAIT, WAIT);
    assert_eq!(caller.failure("status"), cli("missing"));
}

#[test]
fn github_rejects_or_cannot_confirm_the_account() {
    let (server, gh) = (Server::new(), FakeGh::new());
    let elsewhere = Server::new();
    let mut caller = Caller::new(&server, &gh);
    for (answer, reason) in [
        (Answer::Json(401, b"{}".to_vec()), "rejected"),
        (Answer::Json(403, b"{}".to_vec()), "unverified"),
        (Answer::Json(500, Vec::new()), "unverified"),
        (Answer::Json(200, b"not json".to_vec()), "unverified"),
        (Answer::Json(200, account("")), "unverified"),
        (Answer::Json(200, vec![b' '; 256 * 1024 + 1]), "unverified"),
        (
            Answer::Redirect(format!("http://127.0.0.1:{}/user", elsewhere.port)),
            "unverified",
        ),
    ] {
        server.answer(answer);
        assert_eq!(caller.failure("connectGitHubCLI"), cli(reason));
    }
    assert_eq!(
        elsewhere.count.load(std::sync::atomic::Ordering::SeqCst),
        0,
        "no redirect is followed"
    );
    assert!(caller.request("status").success);
}

#[test]
fn a_slow_gh_and_a_slow_github_time_out() {
    let (server, gh) = (Server::new(), FakeGh::new());
    let short = Duration::from_millis(500);
    let mut caller = Caller::with(server.port, gh.path(), WAIT, short);
    let held = server.hold();
    assert_eq!(caller.failure("status"), cli("unverified"));
    drop(held);
    gh.mode("hang");
    let mut caller = Caller::with(server.port, gh.path(), short, short);
    let started = Instant::now();
    assert_eq!(caller.failure("status"), cli("timedOut"));
    assert!(started.elapsed() < Duration::from_secs(5));
}

#[test]
fn a_cancel_during_gh_keeps_the_session_and_kills_the_read() {
    let (server, gh) = (Server::new(), FakeGh::new());
    let mut caller = Caller::new(&server, &gh);
    let first = caller.request("status");
    gh.mode("hang");
    let (ticket, slot) = caller.submit("connectGitHubCLI");
    caller.host.cancel(ticket);
    assert_eq!(caller.wait(&slot).value, backend("cancelled"));
    assert_eq!(caller.request("status"), first);

    let cancel = AtomicBool::new(true);
    let started = Instant::now();
    let gh = GitHubCli {
        executables: vec![gh.path()],
        timeout: WAIT,
    };
    assert_eq!(gh.token(&cancel).err(), Some(CliFailure::Cancelled));
    assert!(started.elapsed() < Duration::from_secs(5));
}

#[test]
fn a_cancel_during_the_account_check_ends_the_session() {
    let (server, gh) = (Server::new(), FakeGh::new());
    let mut caller = Caller::new(&server, &gh);
    for name in ["connectGitHubCLI", "status"] {
        let held = server.hold();
        // The held request is only reachable without a session.
        if name == "status" {
            gh.mode("logged-out");
            caller.failure("connectGitHubCLI");
            gh.mode("ok");
        }
        let (ticket, slot) = caller.submit(name);
        server.arrived();
        caller.host.cancel(ticket);
        assert_eq!(caller.wait(&slot).value, backend("cancelled"), "{name}");
        let _ = held.send(account("late"));
        assert_eq!(login(&caller.request("status")), "fixture", "{name}");
        while server.requests.try_recv().is_ok() {}
    }
}

#[test]
fn a_late_reply_from_a_replaced_session_reaches_nothing() {
    let (server, gh) = (Server::new(), FakeGh::new());
    let mut caller = Caller::new(&server, &gh);
    let old = server.hold();
    let (_, replaced) = caller.submit("connectGitHubCLI");
    server.arrived();
    server.answer(Answer::Json(200, account("new")));
    let current = caller.request("connectGitHubCLI");
    assert_eq!(current.value, json!({"authorized": {"account": "new"}}));
    assert_eq!(caller.wait(&replaced).value, backend("staleGeneration"));
    old.send(account("old")).unwrap();
    std::thread::sleep(Duration::from_millis(200));
    assert_eq!(login(&caller.request("status")), "new");
}

#[test]
fn a_status_during_the_account_check_is_unavailable() {
    let (server, gh) = (Server::new(), FakeGh::new());
    let mut caller = Caller::new(&server, &gh);
    let held = server.hold();
    let (_, connect) = caller.submit("connectGitHubCLI");
    server.arrived();
    assert_eq!(caller.failure("status"), backend("unavailable"));
    held.send(account("fixture")).unwrap();
    assert!(caller.wait(&connect).success);
}

#[test]
fn worker_threads_stay_within_the_bridge_limit() {
    let (server, gh) = (Server::new(), FakeGh::new());
    let mut caller = Caller::new(&server, &gh);
    gh.mode("hang");
    let pending: Vec<_> = (0..16).map(|_| caller.submit("status")).collect();
    assert_eq!(caller.failure("status"), backend("capacityExceeded"));
    assert!(pending.iter().all(|(_, slot)| slot.borrow().is_none()));
}

#[test]
fn shutdown_returns_at_once_and_runs_no_completion() {
    let (server, gh) = (Server::new(), FakeGh::new());
    let mut caller = Caller::new(&server, &gh);
    let held = server.hold();
    let (_, checking) = caller.submit("status");
    server.arrived();
    // This one already has its outcome, but the caller has not run it.
    let (ticket, decided) = caller.submit("status");
    caller.host.cancel(ticket);
    let ready = caller.host.deliveries();
    assert!(!ready.is_empty());
    let started = Instant::now();
    caller.host.shutdown();
    assert!(started.elapsed() < Duration::from_millis(500));
    held.send(account("late")).unwrap();
    for delivery in ready {
        delivery.run();
    }
    std::thread::sleep(Duration::from_millis(200));
    for delivery in caller.host.deliveries() {
        delivery.run();
    }
    assert!(checking.borrow().is_none() && decided.borrow().is_none());
    assert!(
        caller
            .host
            .submit(
                gh_backend::ScopeId::ROOT,
                None,
                json!({"status": {}}),
                Box::new(|_, _, _| {})
            )
            .is_none()
    );
    assert!(caller.host.open(Scope::Diagnostics).is_none());
}

#[cfg(unix)]
#[test]
fn gh_gets_a_fixed_command_and_environment() {
    let (server, gh) = (Server::new(), FakeGh::new());
    let mut caller = Caller::new(&server, &gh);
    assert!(caller.request("status").success);
    let call = gh.calls().remove(0);
    let (arguments, environment) = call.split_once(" | ").unwrap();
    assert_eq!(arguments, "auth token --hostname github.com");
    assert!(environment.contains("GH_DEBUG= ") && environment.contains("GH_PROMPT_DISABLED=1"));
    assert!(!environment.contains("GH_TOKEN") && !environment.contains("GITHUB_TOKEN"));
    assert!(!environment.contains("CARGO"), "{environment}");
}

/// Blocks each request until its cancel flag is set, then reports that.
struct Blocked(mpsc::Sender<&'static str>);

impl Transport for Blocked {
    fn send(&self, _: &Request, cancel: &AtomicBool) -> Result<Response, TransportError> {
        let _ = self.0.send("sent");
        while !cancel.load(Ordering::Acquire) {
            std::thread::sleep(Duration::from_millis(5));
        }
        let _ = self.0.send("cancelled");
        Err(TransportError::Cancelled)
    }
}

struct Panics;

impl Transport for Panics {
    fn send(&self, _: &Request, _: &AtomicBool) -> Result<Response, TransportError> {
        panic!("test transport")
    }
}

impl Credentials for Panics {
    fn token(&self, _: &AtomicBool) -> Result<Token, CliFailure> {
        panic!("test credentials")
    }
}

impl Clock for Panics {
    fn monotonic_ms(&self) -> u64 {
        panic!("test clock")
    }

    fn unix_ms(&self) -> u64 {
        0
    }
}

struct FixedToken;

impl Credentials for FixedToken {
    fn token(&self, _: &AtomicBool) -> Result<Token, CliFailure> {
        Token::new(TOKEN.into()).ok_or(CliFailure::Unusable)
    }
}

fn config() -> Config {
    Config {
        endpoint: Endpoint::Loopback(1),
        clock: Arc::new(SystemClock::default()),
        credentials: Arc::new(FixedToken),
        transport: Arc::new(Panics),
    }
}

#[test]
fn shutdown_cancels_a_request_in_flight() {
    let (seen, requests) = mpsc::channel();
    let mut caller = Caller::from_config(Config {
        transport: Arc::new(Blocked(seen)),
        ..config()
    });
    let _pending = caller.submit("status");
    assert_eq!(requests.recv_timeout(WAIT), Ok("sent"));
    caller.host.shutdown();
    assert_eq!(requests.recv_timeout(WAIT), Ok("cancelled"));
}

#[test]
fn a_panic_in_a_worker_still_ends_the_request() {
    let mut caller = Caller::from_config(config());
    assert_eq!(caller.failure("status"), cli("unverified"));
    let mut caller = Caller::from_config(Config {
        credentials: Arc::new(Panics),
        ..config()
    });
    assert_eq!(caller.failure("status"), cli("unusable"));
}

#[test]
fn a_dead_engine_ends_every_request() {
    let mut caller = Caller::from_config(Config {
        clock: Arc::new(Panics),
        ..config()
    });
    assert_eq!(caller.failure("status"), backend("unavailable"));
    assert_eq!(
        caller.failure("status"),
        backend("unavailable"),
        "also a later request"
    );
}

#[test]
fn a_scope_of_the_old_session_never_runs_on_the_new_one() {
    let (server, gh) = (Server::new(), FakeGh::new());
    let mut caller = Caller::new(&server, &gh);
    assert!(caller.request("status").success);
    let scope = caller.host.open(Scope::Diagnostics).unwrap();
    while caller.try_woken() {}

    let (_, connected) = caller.submit("connectGitHubCLI");
    // The engine now has the new session. This thread has not seen the change.
    caller.woken();
    let (_, late) = caller.submit_on(scope, None, "status");
    assert_eq!(caller.wait(&late).value, backend("staleGeneration"));
    assert!(caller.wait(&connected).success);
    assert!(
        caller
            .host
            .submit(scope, None, json!({"status": {}}), Box::new(|_, _, _| {}))
            .is_none()
    );
}

#[test]
fn pending_requests_are_limited_and_session_changes_keep_two_places() {
    let (server, gh) = (Server::new(), FakeGh::new());
    let mut caller = Caller::new(&server, &gh);
    let mut submit = |command: &str| {
        let host = &mut caller.host;
        host.submit(
            ScopeId::ROOT,
            None,
            json!({ command: {} }),
            Box::new(|_, _, _| {}),
        )
    };
    for _ in 0..64 {
        assert!(submit("unknown").is_some());
    }
    assert!(submit("unknown").is_none());
    assert!(submit("connectGitHubCLI").is_some() && submit("connectGitHubCLI").is_some());
    assert!(submit("connectGitHubCLI").is_none());
}
