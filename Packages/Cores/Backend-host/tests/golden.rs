//! The replies equal those of the Swift host. See `fixtures/README.md`.

mod support;

use serde_json::{Value, json};
use support::*;

/// The two permitted differences: the authority UUID and the name of the engine capability,
/// which is `rustIntegratedFixture` in the signed fixture and `rustGitHub` in production.
fn normalized(mut reply: Value) -> Value {
    if let Some(authority) = reply.get_mut("authority") {
        uuid::Uuid::parse_str(authority.as_str().unwrap()).unwrap();
        *authority = json!("<uuid>");
    }
    if let Some(capabilities) = reply.pointer_mut("/reply/ready/capabilities") {
        for capability in capabilities.as_array_mut().unwrap() {
            if capability == "rustIntegratedFixture" {
                *capability = json!("rustGitHub");
            }
        }
    }
    reply
}

fn wire(outcome: Outcome) -> Value {
    if !outcome.success {
        return outcome.value;
    }
    match outcome.authority {
        Some(authority) => json!({"authority": authority.to_string(), "reply": outcome.value}),
        None => json!({"reply": outcome.value}),
    }
}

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
        assert_eq!(
            normalized(reply),
            normalized(golden[&name].clone()),
            "{name}"
        );
    }
}
