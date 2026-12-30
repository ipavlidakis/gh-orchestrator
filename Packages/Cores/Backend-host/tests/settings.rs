//! The settings reads of a repositories scope.

mod support;

use gh_backend::{Backend, Scope, ScopeId};
use gh_settings::Category;
use serde_json::{Value, json};
use support::golden::Golden;
use support::*;
use uuid::Uuid;

const DISCOVERY: &str = "/user/repos?affiliation=owner,collaborator,organization_member&sort=full_name&per_page=100&page=";
const WORKFLOWS: &str = "/repos/fixture/project/actions/workflows";

struct Settings {
    server: Server,
    _gh: FakeGh,
    caller: Caller,
    authority: Uuid,
    scope: ScopeId,
}

impl Settings {
    fn new() -> Self {
        let (server, gh) = (Server::new(), FakeGh::new());
        let mut caller = Caller::new(&server, &gh);
        server.answer(Answer::Json(200, account("signed-rust-fixture")));
        let authority = caller.request("status").authority.unwrap();
        let scope = caller.host.open(Scope::Repositories).unwrap();
        Self {
            server,
            _gh: gh,
            caller,
            authority,
            scope,
        }
    }

    fn send(&mut self, command: Value) -> Slot {
        let (scope, authority) = (self.scope, self.authority);
        self.caller.send(scope, Some(authority), command).1
    }

    fn request(&mut self, command: Value) -> Outcome {
        let slot = self.send(command);
        self.caller.wait(&slot)
    }
}

fn read(operation: Value) -> Value {
    json!({"read": {"_0": {"settings": {"_0": operation}}}})
}

fn listing() -> Value {
    read(json!({"repositories": {}}))
}

fn repository(owner: &str, name: &str) -> Value {
    json!({"owner": owner, "name": name})
}

fn workflows(owner: &str, name: &str) -> Value {
    read(json!({"workflows": {"_0": repository(owner, name)}}))
}

fn jobs(workflow: i64) -> Value {
    read(json!({"jobNames": {
        "_0": repository("fixture", "project"),
        "workflow": {"id": workflow, "name": "Build", "path": ".github/build.yml", "state": "active"}
    }}))
}

fn at(target: String, status: u16, body: Value) -> Answer {
    headed(target, status, String::new(), body)
}

/// The server sees the request line in lower case.
fn headed(target: String, status: u16, headers: String, body: Value) -> Answer {
    let target = Box::leak(format!("get {} ", target.to_lowercase()).into_boxed_str());
    let body = body.to_string().into_bytes();
    Answer::At(target, Box::new(Answer::Headed(status, headers, body)))
}

/// The scenarios of `script/rust_backend_settings_fixture.py`, which gave the replies.
#[test]
fn settings_replies_equal_the_swift_host() {
    let replies = serde_json::from_str(include_str!("fixtures/settings_replies.json")).unwrap();
    let mut golden = Golden::new(replies, None);
    let mut settings = Settings::new();
    macro_rules! case {
        ($name:expr, $command:expr, $($answer:expr),*) => {{
            $(settings.server.answer($answer);)*
            let outcome = settings.request($command);
            golden.check($name, outcome);
            settings.server.assert_all_used();
        }};
    }

    let rows = |names: &[String]| {
        Value::from(
            names
                .iter()
                .map(|name| json!({"full_name": name}))
                .collect::<Vec<_>>(),
        )
    };
    let mut first = vec!["fixture/Repo10".to_owned(), "fixture/repo2".to_owned()];
    first.extend((0..98).map(|n| format!("fixture/z{n:03}")));
    case!(
        "repositories",
        listing(),
        at(format!("{DISCOVERY}1"), 200, rows(&first)),
        at(
            format!("{DISCOVERY}2"),
            200,
            rows(&["fixture/project".into(), "FIXTURE/REPO2".into()])
        )
    );
    let large = json!([{"full_name": "fixture/large", "description": "x".repeat(9 << 20)}]);
    case!(
        "repositoriesTooLarge",
        listing(),
        at(format!("{DISCOVERY}1"), 200, large)
    );

    let denied = "Although you appear to have the correct authorization credentials, the `orbit` organization has ";
    let sso = "x-github-sso: required; url=https://github.test/orgs/orbit/sso\r\n";
    for (case, name, status, headers, body) in [
        (
            "repository_public",
            "public",
            200,
            "",
            json!({"full_name": "Orbit/Public"}),
        ),
        (
            "repository_PUBLIC",
            "PUBLIC",
            200,
            "",
            json!({"full_name": "Orbit/Public"}),
        ),
        (
            "repository_missing",
            "missing",
            404,
            "",
            json!({"message": "Not Found"}),
        ),
        (
            "repository_renamed",
            "renamed",
            301,
            "location: /repositories/1\r\n",
            json!({}),
        ),
        (
            "repository_denied",
            "denied",
            403,
            "",
            json!({"message": "Forbidden"}),
        ),
        (
            "repository_saml",
            "saml",
            403,
            sso,
            json!({"message": "Forbidden"}),
        ),
        (
            "repository_network",
            "network",
            403,
            "",
            json!({"message": format!("{denied}an IP allow list enabled, and your IP address is not permitted.")}),
        ),
        (
            "repository_oauth",
            "oauth",
            403,
            "",
            json!({"message": format!("{denied}enabled OAuth App access restrictions.")}),
        ),
    ] {
        case!(
            case,
            read(json!({"repository": {"_0": repository("orbit", name)}})),
            headed(format!("/repos/orbit/{name}"), status, headers.into(), body)
        );
    }
    case!(
        "repository_invalid",
        read(json!({"repository": {"_0": repository("orbit", "bad name")}})),
    );

    // The Swift host drops the decomposed "Café". This host has no NFC yet, so it lists both.
    settings.server.answer(at(
        WORKFLOWS.into(),
        200,
        json!({"workflows": [
            {"id": 80, "name": "Café", "state": "active", "path": "cafe.yml"},
            {"id": 81, "name": "Cafe\u{301}", "state": "active", "path": "duplicate.yml"},
            {"id": 42, "name": " Build ", "path": ".github/build.yml", "state": "active",
             "html_url": "actions/workflow a.yml", "badge_url": null},
        ]}),
    ));
    let mut listed = settings.request(workflows("fixture", "project"));
    let found = listed.value["read"]["_0"]["settings"]["_0"]["workflows"]["_0"]
        .as_array_mut()
        .unwrap();
    let decomposed = found.iter().position(|row| row["name"] == "Cafe\u{301}");
    found.remove(decomposed.unwrap());
    golden.check("workflows", listed);

    case!(
        "workflows_missing",
        workflows("fixture", "absent"),
        at(
            "/repos/fixture/absent/actions/workflows".into(),
            404,
            json!({})
        )
    );
    let jobs_path = "/repos/fixture/project/actions/runs/121/jobs";
    case!(
        "jobNames",
        jobs(42),
        at(
            format!("{WORKFLOWS}/42/runs"),
            200,
            json!({"workflow_runs": [{"id": 121}]})
        ),
        at(
            jobs_path.into(),
            200,
            json!({"total_count": 2, "jobs": [{"id": 1, "name": " Build ", "status": "queued"}]})
        ),
        at(
            format!("{jobs_path}?page=2"),
            200,
            json!({"total_count": 2, "jobs": [{"id": 2, "name": "Test", "status": "completed"}]})
        )
    );
    case!(
        "jobNames_missing",
        jobs(7),
        at(format!("{WORKFLOWS}/7/runs"), 404, json!({}))
    );

    let (scope, authority) = (settings.scope, settings.authority);
    let dashboard = settings
        .caller
        .host
        .open(Scope::Dashboard(Category::ReviewRequested))
        .unwrap();
    for (name, scope, authority, command) in [
        ("onRoot", ScopeId::ROOT, Some(authority), listing()),
        ("onDashboard", dashboard, Some(authority), listing()),
        ("staleAuthority", scope, Some(Uuid::new_v4()), listing()),
        ("withoutAuthority", scope, None, listing()),
        (
            "refreshOnRepositories",
            scope,
            Some(authority),
            json!({"refresh": {"_0": "reviewRequested", "afterMutation": false}}),
        ),
        (
            "statusOnRepositories",
            scope,
            Some(authority),
            json!({"status": {}}),
        ),
    ] {
        let (_, slot) = settings.caller.send(scope, authority, command);
        golden.check(name, settings.caller.wait(&slot));
    }

    case!(
        "workflows_redirect",
        workflows("fixture", "project"),
        headed(
            WORKFLOWS.into(),
            302,
            "location: /user\r\n".into(),
            json!({})
        )
    );
    let exhausted = |seconds| quota(0, seconds).replace("graphql", "core");
    case!(
        "workflows_throttle",
        workflows("fixture", "project"),
        headed(
            WORKFLOWS.into(),
            403,
            exhausted(15),
            json!({"message": "API rate limit exceeded"})
        )
    );
    case!("whileThrottled", listing(),);

    // The capture waited for the limit to end. A new session has none.
    settings = Settings::new();
    case!(
        "workflows_permission",
        workflows("fixture", "project"),
        headed(
            WORKFLOWS.into(),
            403,
            exhausted(60),
            json!({"message": "Resource not accessible by integration"})
        )
    );
    golden.all_compared(&[]);
}

#[test]
fn a_fifth_read_is_refused_and_a_cancelled_one_ends() {
    let mut settings = Settings::new();
    let releases: Vec<_> = (0..4).map(|_| settings.server.hold()).collect();
    let slots: Vec<_> = (0..4)
        .map(|n| settings.send(workflows("fixture", &format!("held{n}"))))
        .collect();
    let fifth = settings.request(listing());
    assert_eq!(
        fifth.value,
        json!({"backend": {"_0": {"capacityExceeded": {}}}})
    );

    let (scope, authority) = (settings.scope, settings.authority);
    let cancelled = {
        let (ticket, slot) = settings.caller.send(scope, Some(authority), listing());
        settings.caller.host.cancel(ticket);
        slot
    };
    assert!(!settings.caller.wait(&cancelled).success);
    settings.caller.host.close(scope);
    for slot in &slots {
        let ended = settings.caller.wait(slot);
        assert_eq!(
            ended.value,
            json!({"backend": {"_0": {"expiredReference": {}}}})
        );
    }
    drop(releases);
    // The closed scope gave its places back.
    settings.scope = settings.caller.host.open(Scope::Repositories).unwrap();
    settings
        .server
        .answer(at(format!("{DISCOVERY}1"), 200, json!([])));
    assert!(settings.request(listing()).success);
}

#[test]
fn a_rejected_token_ends_the_waiting_reads() {
    let mut settings = Settings::new();
    let release = settings.server.hold();
    let waiting = settings.send(workflows("fixture", "project"));
    settings.server.arrived();
    settings.server.arrived();
    settings
        .server
        .answer(at(format!("{DISCOVERY}1"), 401, json!({})));
    let rejected = settings.request(listing());
    let signed_out = json!({"backend": {"_0": {"signedOut": {}}}});
    assert_eq!(rejected.value, signed_out);
    assert_eq!(settings.caller.wait(&waiting).value, signed_out);
    drop(release);
}
