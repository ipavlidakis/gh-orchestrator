//! The request history of the Diagnostics subscription.

mod support;

use gh_backend::dashboard::Diagnostic;
use gh_backend::support::{AppTimeline, support_report};
use gh_backend::{Backend, Scope, ScopeId, viewer as wire};
use gh_backend_host::{
    Config, Endpoint, GitHubCli, Request, Response, SystemClock, Transport, TransportError,
    UreqTransport,
};
use gh_settings::Category;
use serde_json::{Value, json};
use std::sync::Arc;
use std::sync::atomic::{AtomicBool, Ordering};
use std::time::Duration;
use support::scripted::*;
use support::*;
use uuid::Uuid;

#[derive(Default)]
struct Offline {
    offline: AtomicBool,
    inner: UreqTransport,
}

impl Transport for Offline {
    fn send(&self, request: &Request, cancel: &AtomicBool) -> Result<Response, TransportError> {
        if self.offline.load(Ordering::SeqCst) {
            return Err(TransportError::Failed);
        }
        self.inner.send(request, cancel)
    }
}

fn records(caller: &mut Caller, scope: ScopeId, authority: Option<Uuid>) -> Vec<Value> {
    let command = json!({"synchronize": {"wait": false}});
    let (_, slot) = caller.send(scope, authority, command);
    let outcome = caller.wait(&slot);
    assert!(outcome.success, "{outcome:?}");
    let records = &outcome.value["feed"]["_0"]["snapshot"]["diagnostics"]["_0"];
    records.as_array().unwrap().clone()
}

/// Waits on the subscription until it lists `count` requests.
fn listed(
    caller: &mut Caller,
    scope: ScopeId,
    authority: Option<Uuid>,
    count: usize,
) -> Vec<Value> {
    loop {
        let records = records(caller, scope, authority);
        if records.len() >= count {
            return records;
        }
        let wait = json!({"synchronize": {"wait": true}});
        let (_, slot) = caller.send(scope, authority, wait);
        caller.wait(&slot);
    }
}

#[test]
fn records_each_outcome_without_secrets_until_the_account_changes() {
    let (server, gh) = (Server::new(), FakeGh::new());
    let transport = Arc::new(Offline::default());
    let mut caller = Caller::from_config(Config {
        endpoint: Endpoint::Loopback(server.port),
        clock: Arc::new(SystemClock::default()),
        credentials: Arc::new(GitHubCli {
            executables: vec![gh.path()],
            timeout: Duration::from_secs(5),
        }),
        transport: transport.clone(),
    });
    let authority = caller.request("status").authority;
    let diagnostics = caller.host.open(Scope::Diagnostics).unwrap();
    // The account check is not recorded.
    assert_eq!(
        records(&mut caller, diagnostics, authority),
        Vec::<Value>::new()
    );

    let dashboard = caller
        .host
        .open(Scope::Dashboard(Category::ReviewRequested))
        .unwrap();
    server.answer(Answer::Headed(
        200,
        quota(4998, 3600),
        corpus("review-checks"),
    ));
    let configure = json!({"configure": {"_0": {
        "id": Uuid::new_v4(), "dashboardScope": Uuid::new_v4(), "notificationScope": Uuid::new_v4(),
        "retiredNotificationScopes": [], "configuration": {
            "category": "reviewRequested", "repositories": [{"owner": "Private", "name": "hidden"}],
            "notifications": [], "pageSize": 8, "interval": 60,
        }
    }}});
    let (_, slot) = caller.send(ScopeId::ROOT, authority, configure);
    assert!(caller.wait(&slot).success);
    listed(&mut caller, diagnostics, authority, 1);
    let refresh = json!({"refresh": {"_0": "reviewRequested", "afterMutation": false}});
    let refreshed = |caller: &mut Caller, count| {
        let (_, slot) = caller.send(dashboard, authority, refresh.clone());
        caller.wait(&slot);
        listed(caller, diagnostics, authority, count)
    };
    server.answer(Answer::Json(
        200,
        br#"{"errors":[{"message":"body-text"}]}"#.to_vec(),
    ));
    refreshed(&mut caller, 2);
    transport.offline.store(true, Ordering::SeqCst);
    refreshed(&mut caller, 3);
    transport.offline.store(false, Ordering::SeqCst);
    server.answer(Answer::Headed(403, quota(0, 3600), b"body-text".to_vec()));
    let history = refreshed(&mut caller, 4);

    let errors: Vec<_> = history
        .iter()
        .filter_map(|r| r["errorMessage"].as_str())
        .collect();
    assert!(
        errors.contains(&"GitHub GraphQL request failed."),
        "{history:?}"
    );
    assert!(errors.contains(&"GitHub transport failed."), "{history:?}");
    assert!(
        history
            .iter()
            .any(|r| r["status"] == 403 && r["rateLimit"]["remaining"] == 0)
    );
    let listed = history.last().unwrap();
    assert_eq!(listed["method"], "POST");
    assert_eq!(listed["endpoint"], "127.0.0.1/graphql");
    assert_eq!(listed["status"], 200);
    assert_eq!(listed["rateLimit"]["remaining"], 4998);

    let text = json!(history).to_string().to_lowercase();
    let typed: Vec<Diagnostic> = serde_json::from_value(json!(history)).unwrap();
    let report = support_report("1.0", "1", &AppTimeline::default(), &typed);
    for secret in [
        TOKEN,
        "authorization",
        "bearer",
        "variables",
        "private",
        "hidden",
        "body-text",
        "?",
    ] {
        assert!(!text.contains(secret), "{secret}: {text}");
        assert!(
            !report.to_lowercase().contains(secret),
            "{secret}: {report}"
        );
    }
    assert!(report.contains("HTTP 403"), "{report}");
    assert!(report.contains("Transport error"), "{report}");

    assert!(caller.request("connectGitHubCLI").success);
    let authority = caller.request("status").authority;
    let diagnostics = caller.host.open(Scope::Diagnostics).unwrap();
    assert_eq!(
        records(&mut caller, diagnostics, authority),
        Vec::<Value>::new()
    );
}

#[test]
fn a_waiting_subscriber_receives_the_next_request() {
    let (server, gh) = (Server::new(), FakeGh::new());
    let mut caller = Caller::new(&server, &gh);
    let authority = caller.request("status").authority;
    let diagnostics = caller.host.open(Scope::Diagnostics).unwrap();
    records(&mut caller, diagnostics, authority);
    let wait = json!({"synchronize": {"wait": true}});
    let (_, waiting) = caller.send(diagnostics, authority, wait);
    server.answer(Answer::Headed(
        200,
        quota(4998, 3600),
        corpus("review-checks"),
    ));
    let configure = json!({"configure": {"_0": {
        "id": Uuid::new_v4(), "dashboardScope": Uuid::new_v4(), "notificationScope": Uuid::new_v4(),
        "retiredNotificationScopes": [], "configuration": {
            "category": "reviewRequested", "repositories": [{"owner": "Fixture", "name": "project"}],
            "notifications": [], "pageSize": 8, "interval": 60,
        }
    }}});
    caller.send(ScopeId::ROOT, authority, configure);
    let outcome = caller.wait(&waiting);
    let records = &outcome.value["feed"]["_0"]["snapshot"]["diagnostics"]["_0"];
    assert_eq!(records.as_array().unwrap().len(), 1, "{outcome:?}");
}

#[cfg(unix)]
#[test]
fn viewer_and_actions_reads_are_recorded_without_their_query() {
    let gh = FakeGh::new();
    let (mut caller, github, scope, authority) = signed_in(&gh);
    let history = caller.host.open(Scope::Diagnostics).unwrap();
    let mut send = |command: Value| {
        let (_, slot) = caller.send(scope, Some(authority), command);
        caller.wait(&slot)
    };
    let head = "0123456789012345678901234567890123456789";
    let url = "https://github.com/fixture/project/actions/runs/918/job/49";
    let check = json!({"__typename": "CheckRun", "name": "build", "status": "COMPLETED",
        "conclusion": "FAILURE", "detailsUrl": url});
    github.answer(pull_request(
        json!({"headRefOid": head, "commits": {"nodes": [{"commit": {
        "oid": head, "statusCheckRollup": {"state": "FAILURE", "contexts": {"nodes": [check],
        "pageInfo": {"hasNextPage": false, "endCursor": null}}}}}]}}),
    ));
    let checks = send(wire::request(&address(), "checks", json!({})));
    let reference =
        checks.value["read"]["_0"]["viewer"]["_0"]["checks"]["_0"]["actionsReference"].clone();
    github.respond(404, "", json!({"message": "Not Found"}));
    send(
        json!({"read": {"_0": {"actionsFeature": {"_0": {"details": {
        "_0": {"viewer": {"_0": reference}}, "target": {"job": {"id": 49, "runID": 918}}}}}}}}),
    );
    github.answer(pull_request(
        json!({"changedFiles": 1, "files": {"nodes": [],
        "pageInfo": {"hasNextPage": false, "endCursor": null}}}),
    ));
    send(wire::request(&address(), "files", json!({})));
    github.answer(json!([]));
    github.answer(pull_request(json!({})));
    let page = json!({"id": Uuid::new_v4(), "number": 1,
        "revision": {"id": "pr", "baseRefOid": "base", "headRefOid": "head"}});
    send(wire::request(
        &address(),
        "patchPage",
        json!({"_0": page, "offset": 0}),
    ));

    let sent = github.urls.lock().unwrap().clone();
    assert!(sent.iter().any(|url| url.contains('?')), "{sent:?}");
    // The account check is not recorded, as in the Swift host.
    let records = listed(&mut caller, history, Some(authority), sent.len() - 1);
    let endpoints: Vec<_> = records
        .iter()
        .rev()
        .map(|record| record["endpoint"].as_str().unwrap().to_owned())
        .collect();
    let expected: Vec<_> = sent[1..]
        .iter()
        .map(|url| {
            url["https://".len()..]
                .split('?')
                .next()
                .unwrap()
                .to_owned()
        })
        .collect();
    assert_eq!(endpoints, expected);
}
