//! The replies equal those of the Swift host. See `fixtures/README.md`.

mod support;

use gh_backend::{Backend, Scope, ScopeId};
use gh_backend_host::{Config, Endpoint, GitHubCli, UreqTransport};
use gh_settings::Category;
use std::sync::atomic::Ordering;
use std::sync::{Arc, mpsc};

use serde_json::{Value, json};
use support::*;

#[test]
fn replies_equal_the_swift_host() {
    let golden: serde_json::Map<String, Value> =
        serde_json::from_str(include_str!("fixtures/session_replies.json")).unwrap();
    let (server, gh) = (Server::new(), FakeGh::new());
    let mut caller = Caller::new(&server, &gh);
    let mut replies = serde_json::Map::new();
    let signed_in = || Answer::Json(200, account("signed-rust-fixture"));

    server.answer(signed_in());
    replies.insert("ready".into(), wire(caller.request("status")));
    server.answer(signed_in());
    replies.insert(
        "authorized".into(),
        wire(caller.request("connectGitHubCLI")),
    );
    for (name, mode) in [
        ("loggedOut", "logged-out"),
        ("outdated", "outdated"),
        ("unusable", "malformed"),
    ] {
        gh.mode(mode);
        replies.insert(name.into(), wire(caller.request("connectGitHubCLI")));
    }
    gh.mode("ok");
    for (name, status) in [("rejected", 401), ("unverified", 403)] {
        server.answer(Answer::Json(status, Vec::new()));
        replies.insert(name.into(), wire(caller.request("connectGitHubCLI")));
    }
    gh.mode("hang");
    let second = std::time::Duration::from_secs(1);
    let mut slow = Caller::with(server.port, gh.path(), second, second);
    replies.insert("timedOut".into(), wire(slow.request("connectGitHubCLI")));
    let mut without = Caller::with(server.port, gh.directory.join("absent"), second, second);
    replies.insert("missing".into(), wire(without.request("connectGitHubCLI")));

    assert_eq!(replies.len(), golden.len());
    for (name, reply) in replies {
        let (mut reply, mut expected) = (reply, golden[&name].clone());
        normalized(&mut reply);
        normalized(&mut expected);
        assert_eq!(reply, expected, "{name}");
    }
}

/// The permitted differences: UUIDs, instants of the capture and the name of the engine
/// capability, which is `rustIntegratedFixture` in the signed fixture and `rustGitHub` in production.
fn normalized(value: &mut Value) {
    match value {
        Value::String(text) if text == "rustIntegratedFixture" => *text = "rustGitHub".into(),
        Value::String(text) if uuid::Uuid::parse_str(text).is_ok() => *text = "<uuid>".into(),
        Value::Array(values) => values.iter_mut().for_each(normalized),
        Value::Object(object) => {
            for (name, value) in object {
                if matches!(name.as_str(), "dashboardRefreshedAt" | "retryAt") {
                    assert!(value.as_f64().is_some(), "{name}");
                    *value = json!("<time>");
                } else {
                    normalized(value);
                }
            }
        }
        _ => {}
    }
}

fn check(golden: &Value, name: &str, outcome: Outcome) {
    let (mut reply, mut expected) = (wire(outcome), golden[name].clone());
    assert!(!expected.is_null(), "{name}");
    normalized(&mut reply);
    normalized(&mut expected);
    assert_eq!(reply, expected, "{name}");
}

#[test]
fn dashboard_replies_equal_the_swift_host() {
    let golden: Value =
        serde_json::from_str(include_str!("fixtures/dashboard_replies.json")).unwrap();
    let (server, gh) = (Server::new(), FakeGh::new());
    let clock = Arc::new(Clocked::default());
    let mut caller = Caller::from_config(Config {
        endpoint: Endpoint::Loopback(server.port),
        clock: clock.clone(),
        credentials: Arc::new(GitHubCli {
            executables: vec![gh.path()],
            timeout: WAIT,
        }),
        transport: Arc::new(UreqTransport::new(WAIT, WAIT)),
    });
    server.answer(Answer::Json(200, account("signed-rust-fixture")));
    let authority = caller.request("status").authority;
    let scope = caller
        .host
        .open(Scope::Dashboard(Category::ReviewRequested))
        .unwrap();
    let synchronize = |wait: bool| json!({"synchronize": {"wait": wait}});
    let refresh = |category: &str| json!({"refresh": {"_0": category, "afterMutation": false}});
    let other = Some(uuid::Uuid::new_v4());
    macro_rules! request {
        ($scope:expr, $authority:expr, $command:expr) => {{
            let (_, slot) = caller.send($scope, $authority, $command);
            caller.wait(&slot)
        }};
    }

    server.answer(Answer::Headed(
        200,
        quota(4998, 3600),
        corpus("review-checks"),
    ));
    let configure = json!({"configure": {"_0": golden["configure"]}});
    check(
        &golden,
        "configured",
        request!(ScopeId::ROOT, authority, configure),
    );
    let mut listed = request!(scope, authority, synchronize(false));
    while listed.value["feed"]["_0"]["snapshot"]["dashboard"]["_0"]["loading"].is_object() {
        listed = request!(scope, authority, synchronize(true));
    }
    check(&golden, "listed", listed);

    let (_, quiet) = caller.send(scope, authority, synchronize(true));
    check(
        &golden,
        "synchronizeBusy",
        request!(scope, authority, synchronize(false)),
    );
    clock.ahead_ms.fetch_add(8_000, Ordering::SeqCst);
    // The engine sleeps in real time, so another request wakes it.
    check(
        &golden,
        "synchronizeOnRoot",
        request!(ScopeId::ROOT, authority, synchronize(false)),
    );
    check(&golden, "quiet", caller.wait(&quiet));

    check(
        &golden,
        "synchronizeStaleAuthority",
        request!(scope, other, synchronize(false)),
    );
    let status = json!({"status": {}});
    check(
        &golden,
        "statusOnScope",
        request!(scope, authority, status.clone()),
    );
    check(
        &golden,
        "statusStaleAuthority",
        request!(ScopeId::ROOT, other, status),
    );
    check(
        &golden,
        "refreshOtherCategory",
        request!(scope, authority, refresh("authored")),
    );
    check(
        &golden,
        "refreshWithoutAuthority",
        request!(scope, None, refresh("reviewRequested")),
    );
    check(
        &golden,
        "refreshOnRoot",
        request!(ScopeId::ROOT, authority, refresh("reviewRequested")),
    );

    for (loading, refreshed, settled, answer) in [
        (
            "refreshing",
            Some("refreshed"),
            "denied",
            Answer::Headed(200, quota(4998, 3600), corpus("graphql-permission")),
        ),
        (
            "refreshingDenied",
            None,
            "throttled",
            Answer::Headed(200, quota(0, 30), corpus("primary-limit")),
        ),
    ] {
        let (release, released) = mpsc::channel();
        server.answer(Answer::Gated(released, Box::new(answer)));
        let (_, waiting) = caller.send(scope, authority, synchronize(true));
        let (_, done) = caller.send(scope, authority, refresh("reviewRequested"));
        check(&golden, loading, caller.wait(&waiting));
        let (_, next) = caller.send(scope, authority, synchronize(true));
        release.send(()).unwrap();
        let done = caller.wait(&done);
        if let Some(refreshed) = refreshed {
            check(&golden, refreshed, done);
        }
        check(&golden, settled, caller.wait(&next));
    }

    let (ticket, cancelled) = caller.send(scope, authority, synchronize(true));
    caller.host.cancel(ticket);
    check(&golden, "cancelled", caller.wait(&cancelled));

    let (_, retired) = caller.send(scope, authority, synchronize(true));
    gh.mode("logged-out");
    check(
        &golden,
        "reconnectFailed",
        caller.request("connectGitHubCLI"),
    );
    check(&golden, "retiredByReconnect", caller.wait(&retired));
    check(
        &golden,
        "afterFailedReconnect",
        request!(ScopeId::ROOT, None, synchronize(false)),
    );
}
