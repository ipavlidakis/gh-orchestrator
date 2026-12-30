//! The notices of the configured rules, as the app's own host delivers them.

mod support;

use gh_backend::{Backend, Scope, ScopeId};
use gh_backend_host::{Config, Endpoint, GitHubCli, Request, Response, Transport, TransportError};
use serde_json::{Value, json};
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Arc, Mutex};
use std::time::Duration;
use support::*;
use uuid::Uuid;

/// A GitHub whose one pull request has the given title and review decision.
#[derive(Default)]
struct GitHub {
    pull: Mutex<(String, String)>,
    offline: AtomicBool,
    polls: std::sync::atomic::AtomicUsize,
}

impl Transport for GitHub {
    fn send(&self, request: &Request, _: &AtomicBool) -> Result<Response, TransportError> {
        if self.offline.load(Ordering::SeqCst) {
            return Err(TransportError::Failed);
        }
        let body = String::from_utf8_lossy(request.body.as_deref().unwrap_or_default());
        let reply = if request.url.ends_with("/user") {
            json!({"login": "fixture"})
        } else if body.contains("search(") {
            json!({"data": {"search": {
                "pageInfo": {"hasNextPage": false, "endCursor": null}, "nodes": []
            }}})
        } else {
            self.polls.fetch_add(1, Ordering::SeqCst);
            let (title, decision) = self.pull.lock().unwrap().clone();
            json!({"data": {"repository": {"isArchived": false, "pullRequests": {
                "totalCount": 1, "pageInfo": {"hasNextPage": false, "endCursor": null},
                "nodes": [{
                    "number": 7, "title": title,
                    "url": "https://github.com/Fixture/Project/pull/7",
                    "author": {"login": "writer"}, "reviewDecision": decision,
                }],
            }}}})
        };
        Ok(Response {
            status: 200,
            headers: "content-type:application/json\n".into(),
            body: serde_json::to_vec(&reply).unwrap(),
        })
    }
}

fn configure(repositories: usize) -> Value {
    let rules: Vec<_> = (0..repositories)
        .map(|index| {
            json!({
                "repositoryID": format!("fixture/project{index}"), "enabled": true,
                "enabledTriggers": ["approval", "workflowJobCompleted"],
                "workflowNameFilters": ["Build"],
                "workflowJobNameFiltersByWorkflowName": {"Build": ["test"]},
            })
        })
        .collect();
    let repositories: Vec<_> = (0..repositories)
        .map(|index| json!({"owner": "Fixture", "name": format!("Project{index}")}))
        .collect();
    json!({"configure": {"_0": {
        "id": Uuid::new_v4(), "dashboardScope": Uuid::new_v4(), "notificationScope": Uuid::new_v4(),
        "retiredNotificationScopes": [], "configuration": {
            "category": "authored", "repositories": repositories, "notifications": rules,
            "pageSize": 8, "interval": 15,
        }
    }}})
}

struct App {
    caller: Caller,
    clock: Arc<Clocked>,
    authority: Option<Uuid>,
    notices: ScopeId,
}

impl App {
    fn new(github: &Arc<GitHub>, gh: &FakeGh) -> Self {
        let clock = Arc::new(Clocked::default());
        let mut caller = Caller::from_config(Config {
            endpoint: Endpoint::GitHub,
            clock: clock.clone(),
            credentials: Arc::new(GitHubCli {
                executables: vec![gh.path()],
                timeout: WAIT,
            }),
            transport: github.clone(),
        });
        let authority = caller.request("status").authority;
        let notices = caller.host.open(Scope::Notifications).unwrap();
        Self {
            caller,
            clock,
            authority,
            notices,
        }
    }

    fn watch(&mut self) {
        let (_, slot) = self
            .caller
            .send(ScopeId::ROOT, self.authority, configure(1));
        let outcome = self.caller.wait(&slot);
        assert!(outcome.success, "{outcome:?}");
    }

    fn synchronize(&mut self, wait: bool) -> Vec<Value> {
        let command = json!({"synchronize": {"wait": wait}});
        let (_, slot) = self.caller.send(self.notices, self.authority, command);
        let outcome = self.caller.wait(&slot);
        assert!(outcome.success, "{outcome:?}");
        outcome.value["feed"]["_0"]["notifications"]
            .as_array()
            .unwrap()
            .clone()
    }

    /// Moves through intervals until GitHub is read again, and lets the host take the answer.
    fn poll(&mut self, github: &GitHub) {
        let polls = github.polls.load(Ordering::SeqCst);
        let deadline = std::time::Instant::now() + WAIT;
        while github.polls.load(Ordering::SeqCst) == polls {
            // Any request wakes the host, which then sees the time.
            self.clock.ahead_ms.fetch_add(20_000, Ordering::SeqCst);
            self.caller.request("status");
            std::thread::sleep(Duration::from_millis(20));
            assert!(std::time::Instant::now() < deadline, "no poll");
        }
        std::thread::sleep(Duration::from_millis(200));
        self.caller.request("status");
    }
}

#[test]
fn a_change_is_one_notice_and_a_new_start_is_quiet() {
    let gh = FakeGh::new();
    let github = Arc::new(GitHub::default());
    *github.pull.lock().unwrap() = ("Keep <b>& as text".into(), "REVIEW_REQUIRED".into());
    let mut app = App::new(&github, &gh);
    app.watch();
    app.poll(&github);
    assert!(app.synchronize(false).is_empty());

    github.pull.lock().unwrap().1 = "APPROVED".into();
    app.poll(&github);
    let notices = app.synchronize(true);
    assert_eq!(notices.len(), 1, "{notices:?}");
    assert_eq!(notices[0]["trigger"], "approval");
    assert_eq!(notices[0]["repository"], "Fixture/Project0");
    assert_eq!(notices[0]["number"], 7);
    assert_eq!(notices[0]["title"], "Keep <b>& as text");
    assert_eq!(
        notices[0]["url"],
        "https://github.com/Fixture/Project/pull/7"
    );
    assert!(app.synchronize(false).is_empty());

    // A lost network keeps the baseline, so the same approval is not told again.
    github.offline.store(true, Ordering::SeqCst);
    app.clock.ahead_ms.fetch_add(20_000, Ordering::SeqCst);
    app.caller.request("status");
    github.offline.store(false, Ordering::SeqCst);
    app.poll(&github);
    app.poll(&github);
    assert!(app.synchronize(false).is_empty());

    // Another start of the app, as another sign-in, takes what it finds as known.
    let mut next = App::new(&github, &gh);
    next.watch();
    next.poll(&github);
    next.poll(&github);
    assert!(next.synchronize(false).is_empty());
}

#[test]
fn a_new_connection_of_gh_starts_quietly() {
    let gh = FakeGh::new();
    let github = Arc::new(GitHub::default());
    *github.pull.lock().unwrap() = ("Title".into(), "REVIEW_REQUIRED".into());
    let mut app = App::new(&github, &gh);
    app.watch();
    app.poll(&github);
    assert!(app.synchronize(false).is_empty());
    assert!(app.caller.request("connectGitHubCLI").success);
    github.pull.lock().unwrap().1 = "APPROVED".into();
    app.authority = app.caller.request("status").authority;
    app.notices = app.caller.host.open(Scope::Notifications).unwrap();
    app.watch();
    app.poll(&github);
    app.poll(&github);
    assert!(app.synchronize(false).is_empty());
}

#[test]
fn rules_that_the_bridge_cannot_take_leave_the_dashboard() {
    let gh = FakeGh::new();
    let github = Arc::new(GitHub::default());
    let mut app = App::new(&github, &gh);
    let mut change = configure(17);
    let scopes: Vec<_> = (0..102)
        .map(|index| json!({"repositoryID": format!("old/{index}"), "trigger": "approval"}))
        .collect();
    change["configure"]["_0"]["retiredNotificationScopes"] = json!(scopes);
    let (_, slot) = app.caller.send(ScopeId::ROOT, app.authority, change);
    let outcome = app.caller.wait(&slot);
    assert!(outcome.success, "{outcome:?}");
    assert!(app.synchronize(false).is_empty());
    assert_eq!(github.polls.load(Ordering::SeqCst), 0);
}
