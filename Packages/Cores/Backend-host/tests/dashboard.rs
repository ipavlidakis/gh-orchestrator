//! The dashboard commands: what the golden replies do not show.

mod support;

use gh_backend::{Backend, Scope, ScopeId};
use gh_settings::Category;
use serde_json::{Value, json};
use std::sync::mpsc::{self, Sender};
use support::*;
use uuid::Uuid;

fn backend(name: &str) -> Value {
    json!({"backend": {"_0": {name: {}}}})
}

struct Dashboard {
    server: Server,
    gh: FakeGh,
    caller: Caller,
    authority: Option<Uuid>,
    scope: ScopeId,
}

fn change(notifications: Value) -> Value {
    json!({
        "id": Uuid::new_v4(), "dashboardScope": Uuid::new_v4(), "notificationScope": Uuid::new_v4(),
        "retiredNotificationScopes": [], "configuration": {
            "category": "reviewRequested", "repositories": [{"owner": "Fixture", "name": "project"}],
            "notifications": notifications, "pageSize": 8, "interval": 60,
        }
    })
}

fn synchronize(wait: bool) -> Value {
    json!({"synchronize": {"wait": wait}})
}

fn refresh() -> Value {
    json!({"refresh": {"_0": "reviewRequested", "afterMutation": false}})
}

fn listing() -> Answer {
    Answer::Headed(200, quota(4998, 3600), corpus("review-checks"))
}

fn rows(reply: &Value) -> usize {
    let snapshot = &reply["feed"]["_0"]["snapshot"]["dashboard"]["_0"];
    snapshot
        .pointer("/partial/_0")
        .map_or(0, |rows| rows.as_array().unwrap().len())
}

impl Dashboard {
    /// Signed in, with one page listed and delivered.
    fn new() -> Self {
        let (server, gh) = (Server::new(), FakeGh::new());
        let mut caller = Caller::new(&server, &gh);
        let authority = caller.request("status").authority;
        let scope = caller
            .host
            .open(Scope::Dashboard(Category::ReviewRequested))
            .unwrap();
        server.arrived();
        let mut dashboard = Self {
            server,
            gh,
            caller,
            authority,
            scope,
        };
        dashboard.server.answer(listing());
        let configure = json!({"configure": {"_0": change(json!([]))}});
        assert!(dashboard.request(ScopeId::ROOT, configure).success);
        dashboard.server.arrived();
        let mut listed = dashboard.request(scope, synchronize(false));
        for _ in 0..5 {
            if rows(&listed.value) != 0 {
                break;
            }
            listed = dashboard.request(scope, synchronize(true));
        }
        assert_eq!(rows(&listed.value), 8);
        dashboard
    }

    fn send(&mut self, scope: ScopeId, command: Value) -> Slot {
        self.caller.send(scope, self.authority, command).1
    }

    fn request(&mut self, scope: ScopeId, command: Value) -> Outcome {
        let slot = self.send(scope, command);
        self.caller.wait(&slot)
    }

    /// Queues an answer that waits for the returned sender.
    fn held(&self, answer: Answer) -> Sender<()> {
        let (release, released) = mpsc::channel();
        self.server
            .answer(Answer::Gated(released, Box::new(answer)));
        release
    }
}

#[test]
fn a_rejected_token_ends_the_session_and_status_reads_gh_again() {
    let mut dashboard = Dashboard::new();
    let release = dashboard.held(Answer::Json(401, Vec::new()));
    let scope = dashboard.scope;
    let loading = dashboard.send(scope, synchronize(true));
    let refreshed = dashboard.send(scope, refresh());
    dashboard.caller.wait(&loading);
    let waiting = dashboard.send(scope, synchronize(true));
    release.send(()).unwrap();

    assert_eq!(
        dashboard.caller.wait(&refreshed).value,
        backend("signedOut")
    );
    assert_eq!(dashboard.caller.wait(&waiting).value, backend("signedOut"));
    dashboard.authority = None;
    assert_eq!(
        dashboard.request(scope, synchronize(false)).value,
        backend("signedOut")
    );

    let reads = dashboard.gh.calls().len();
    assert!(dashboard.caller.request("status").success);
    assert_eq!(dashboard.gh.calls().len(), reads + 1);
}

#[test]
fn another_account_retires_every_waiting_request() {
    let mut dashboard = Dashboard::new();
    let _held = dashboard.held(listing());
    let scope = dashboard.scope;
    let loading = dashboard.send(scope, synchronize(true));
    let refreshed = dashboard.send(scope, refresh());
    dashboard.caller.wait(&loading);
    let waiting = dashboard.send(scope, synchronize(true));

    dashboard
        .server
        .answer(Answer::Json(200, account("second")));
    assert!(dashboard.caller.request("connectGitHubCLI").success);
    assert_eq!(
        dashboard.caller.wait(&refreshed).value,
        backend("staleGeneration")
    );
    assert_eq!(
        dashboard.caller.wait(&waiting).value,
        backend("staleGeneration")
    );

    // The new account starts with an empty feed.
    dashboard.authority = dashboard.caller.request("status").authority;
    let scope = dashboard
        .caller
        .host
        .open(Scope::Dashboard(Category::ReviewRequested))
        .unwrap();
    let first = dashboard.request(scope, synchronize(false));
    assert_eq!(
        first.value["feed"]["_0"]["snapshot"],
        json!({"dashboard": {"_0": {"loading": {"lastGood": []}}}})
    );
}

#[test]
fn an_unchanged_row_keeps_its_handle() {
    // Six of the eight rows carry a reference, as in the Swift host's reply.
    let mut dashboard = Dashboard::new();
    let scope = dashboard.scope;
    let first = dashboard.request(scope, synchronize(false));
    let second = dashboard.request(scope, synchronize(false));
    assert_eq!(
        first.value["feed"]["dashboardReferences"],
        second.value["feed"]["dashboardReferences"]
    );
    assert_eq!(second.value["feed"]["_0"]["changed"], false);
    assert_eq!(
        second.value["feed"]["dashboardReferences"]
            .as_array()
            .unwrap()
            .len(),
        6
    );
}

#[test]
fn a_second_refresh_does_not_end_the_first() {
    let mut dashboard = Dashboard::new();
    let release = dashboard.held(listing());
    let scope = dashboard.scope;
    let first = dashboard.send(scope, refresh());
    let second = dashboard.send(scope, refresh());
    assert!(dashboard.caller.wait(&second).success);
    // A later reply arrives, so the engine has handled both refreshes.
    assert!(dashboard.request(scope, synchronize(false)).success);
    assert_eq!(*first.borrow(), None);
    release.send(()).unwrap();
    assert!(dashboard.caller.wait(&first).success);
}

#[test]
fn a_cancelled_refresh_ends_once() {
    let mut dashboard = Dashboard::new();
    let _held = dashboard.held(listing());
    let scope = dashboard.scope;
    let (ticket, refreshed) = dashboard.caller.send(scope, dashboard.authority, refresh());
    dashboard.caller.host.cancel(ticket);
    assert_eq!(
        dashboard.caller.wait(&refreshed).value,
        backend("cancelled")
    );
    assert!(dashboard.request(scope, synchronize(false)).success);
}

#[test]
fn a_closed_scope_expires_its_wait() {
    let mut dashboard = Dashboard::new();
    let scope = dashboard.scope;
    let waiting = dashboard.send(scope, synchronize(true));
    dashboard.caller.host.close(scope);
    assert_eq!(
        dashboard.caller.wait(&waiting).value,
        backend("expiredReference")
    );
}

#[test]
fn notification_subscriptions_are_refused_until_their_slice() {
    let mut dashboard = Dashboard::new();
    let rule = json!([{
        "repositoryID": "fixture/project", "enabled": true, "enabledTriggers": ["approval"],
        "workflowNameFilters": [], "workflowJobNameFiltersByWorkflowName": {},
    }]);
    let configure = json!({"configure": {"_0": change(rule)}});
    assert_eq!(
        dashboard.request(ScopeId::ROOT, configure).value,
        backend("unavailable")
    );
}

#[test]
fn two_status_calls_at_launch_end_in_one_session() {
    let (server, gh) = (Server::new(), FakeGh::new());
    let mut caller = Caller::new(&server, &gh);
    let release = server.hold();
    let (_, first) = caller.submit("status");
    let (_, second) = caller.submit("status");
    server.arrived();
    release.send(account("fixture")).unwrap();
    let outcomes = [caller.wait(&first), caller.wait(&second)];
    assert_eq!(outcomes.iter().filter(|outcome| outcome.success).count(), 1);
    let refused = outcomes.iter().find(|outcome| !outcome.success).unwrap();
    // Both read `gh` first, so the later answer retires the earlier request, or finds its check.
    assert!(
        refused.value == backend("staleGeneration") || refused.value == backend("unavailable"),
        "{}",
        refused.value
    );
}

impl Dashboard {
    /// The check details of `elsewhere/library#2`.
    fn checks(&mut self) -> Value {
        let listed = self.request(self.scope, synchronize(false));
        let references = listed.value["feed"]["dashboardReferences"].clone();
        let row = references.as_array().unwrap().iter().find(|row| {
            row["address"] == json!({"owner": "elsewhere", "repository": "library", "number": 2})
        });
        json!({"dashboardChecks": {"reference": row.unwrap()["handle"], "limit": 9}})
    }
}

#[test]
fn check_details_load_one_at_a_time_and_can_be_cancelled() {
    let mut dashboard = Dashboard::new();
    let checks = dashboard.checks();
    let _held = [dashboard.held(listing()), dashboard.held(listing())];
    let scope = dashboard.scope;
    let (ticket, loading) = dashboard
        .caller
        .send(scope, dashboard.authority, checks.clone());
    assert_eq!(
        dashboard.request(scope, checks.clone()).value,
        backend("capacityExceeded")
    );
    dashboard.caller.host.cancel(ticket);
    assert_eq!(dashboard.caller.wait(&loading).value, backend("cancelled"));
}

#[test]
fn a_rejected_token_ends_a_check_read() {
    let mut dashboard = Dashboard::new();
    let checks = dashboard.checks();
    dashboard.server.answer(Answer::Json(401, Vec::new()));
    dashboard.server.answer(Answer::Json(401, Vec::new()));
    let scope = dashboard.scope;
    assert_eq!(dashboard.request(scope, checks).value, backend("signedOut"));
}

#[test]
fn another_account_retires_a_check_read() {
    let mut dashboard = Dashboard::new();
    let checks = dashboard.checks();
    let _held = [dashboard.held(listing()), dashboard.held(listing())];
    let scope = dashboard.scope;
    let loading = dashboard.send(scope, checks);
    dashboard.server.arrived();
    dashboard.server.arrived();
    dashboard
        .server
        .answer(Answer::Json(200, account("second")));
    assert!(dashboard.caller.request("connectGitHubCLI").success);
    assert_eq!(
        dashboard.caller.wait(&loading).value,
        backend("staleGeneration")
    );
}

#[test]
fn a_link_that_cannot_be_converted_does_not_hide_the_checks() {
    let mut dashboard = Dashboard::new();
    let checks = dashboard.checks();
    let head = "b".repeat(40);
    let run = "https://github.com/elsewhere/library/actions/runs/99";
    let bad = "https://b\u{fc}cher.example/build";
    let body = |value: Value| Answer::Json(200, value.to_string().into_bytes());
    let at = |text, value| Answer::At(text, Box::new(body(value)));
    let check = |name: &str, app: &str, url: &str| {
        json!({"name": name, "app": {"slug": app}, "status": "completed", "conclusion": "success",
               "head_sha": head, "details_url": url})
    };
    let server = &dashboard.server;
    server.answer(at(
        "/check-runs?",
        json!({"check_runs": [check("Build", "github-actions", run), check("Strange", "other", bad)]}),
    ));
    server.answer(at("/status?", json!({"sha": head, "statuses": []})));
    server.answer(at(
        "/actions/runs?",
        json!({"workflow_runs": [{"id": 99, "name": "CI", "head_sha": head, "status": "completed",
               "conclusion": "success", "html_url": run}]}),
    ));
    server.answer(at(
        "/runs/99/jobs ",
        json!({"total_count": 1, "jobs": [{"id": 50, "name": "Build", "status": "completed",
               "conclusion": "success", "html_url": bad,
               "steps": [{"number": 2, "name": "Compile", "status": "completed"}]}]}),
    ));
    server.answer(body(
        json!({"data": {"repository": {"pullRequest": {"headRefOid": head}}}}),
    ));
    let scope = dashboard.scope;
    let reply = dashboard.request(scope, checks).value;
    let details = &reply["read"]["_0"]["dashboard"]["_0"]["checks"]["_0"];
    let external = &details["externalChecks"][0];
    assert_eq!(external["name"], "Strange", "{reply}");
    assert_eq!(external.get("detailsURL"), None);
    let workflow = &details["workflowRuns"][0];
    assert_eq!(workflow["detailsURL"], run);
    let job = &workflow["jobs"][0];
    assert_eq!(job.get("detailsURL"), None);
    assert_eq!(job["steps"][0]["name"], "Compile");
    assert_eq!(job["steps"][0].get("detailsURL"), None);
}
