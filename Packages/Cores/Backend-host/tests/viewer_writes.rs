//! The comment writes. Each row of `WRITES` meets the same tests: one user action sends at most
//! one mutation, and a sent one ends as success, as uncertain, or with what GitHub answered.

#![cfg(unix)]

mod support;

use gh_backend::{Backend, ScopeId, viewer as wire};
use serde_json::{Value, json};
use std::sync::mpsc::Sender;
use std::time::Duration;
use support::once::*;
use support::scripted::{address, pull_request};
use support::*;
use uuid::Uuid;

/// The text that the user wrote. No failure may repeat it.
const DRAFT: &str = "secret-draft-text";
const AT: &str = "2001-01-01T00:01:00Z";

/// One comment write.
struct Write {
    name: &'static str,
    /// The read that the UI did before it offers the write.
    loaded: fn(&mut Run, ScopeId),
    /// The reads of the core before the mutation.
    preflight: fn() -> Vec<Value>,
    operation: fn() -> Value,
    accepted: fn() -> Value,
    /// The case of a success reply.
    reply: &'static str,
}

const WRITES: [Write; 4] = [
    Write {
        name: "addComment",
        loaded: summary,
        preflight: Vec::new,
        operation: || json!({"addComment": {"pullRequestID": "pr", "body": DRAFT}}),
        accepted: || json!({"data": {"addComment": {"commentEdge": {"node": comment(DRAFT)}}}}),
        reply: "comment",
    },
    Write {
        name: "reply",
        loaded: threads,
        preflight: Vec::new,
        operation: || json!({"reply": {"threadID": "t", "body": DRAFT}}),
        accepted: || json!({"data": {"addPullRequestReviewThreadReply": {"comment": comment(DRAFT)}}}),
        reply: "comment",
    },
    Write {
        name: "updateComment",
        loaded: summary,
        preflight: || {
            let mut node = comment("text");
            node["__typename"] = "IssueComment".into();
            vec![json!({"data": {"node": node}})]
        },
        operation: || {
            let target = json!({"id": "c", "pullRequestID": "pr", "kind": "IssueComment"});
            json!({"updateComment": {"_0": target, "body": DRAFT, "expected": {"body": "text"}}})
        },
        accepted: || json!({"data": {"action": {"comment": comment(DRAFT)}}}),
        reply: "comment",
    },
    Write {
        name: "deleteComment",
        loaded: threads,
        preflight: || {
            vec![
                json!({"data": {"node": {"id": "c", "__typename": "PullRequestReviewComment",
                "viewerDidAuthor": true, "viewerCanDelete": true}}}),
            ]
        },
        operation: || json!({"deleteComment": {"commentID": "c"}}),
        accepted: || json!({"data": {"action": {"clientMutationId": "MUTATION_ID"}}}),
        reply: "acknowledged",
    },
];

fn comment(body: &str) -> Value {
    json!({"id": "c", "body": body, "url": "https://github.com/c", "createdAt": AT,
        "lastEditedAt": null, "viewerDidAuthor": true, "viewerCanDelete": true,
        "viewerCanUpdate": true, "pullRequest": {"id": "pr"}})
}

fn read(run: &mut Run, scope: ScopeId, name: &str, fields: Value) -> Value {
    let reply = run.send(scope, wire::request(&address(), name, fields));
    assert!(reply.success, "{name}: {reply:?}");
    reply.value["read"]["_0"]["viewer"]["_0"][name].clone()
}

fn summary(run: &mut Run, scope: ScopeId) {
    let page = json!({"hasNextPage": false, "endCursor": null});
    run.answer(pull_request(
        json!({"title": "T", "body": "", "state": "OPEN",
        "isDraft": false, "createdAt": AT, "headRefName": "h", "baseRefName": "b",
        "additions": 1, "deletions": 0, "mergeable": "MERGEABLE", "commits": {"totalCount": 1},
        "labels": {"nodes": [], "pageInfo": page}}),
    ));
    read(run, scope, "summary", json!({}));
}

fn threads(run: &mut Run, scope: ScopeId) {
    let page = json!({"hasNextPage": false, "endCursor": null});
    run.answer(pull_request(
        json!({"reviewThreads": {"pageInfo": page, "nodes": [{
        "id": "t", "path": "a.txt", "isResolved": false, "isOutdated": false,
        "viewerCanReply": true,
        "comments": {"nodes": [comment("text")], "pageInfo": page}}]}}),
    ));
    read(run, scope, "threads", json!({}));
}

fn command(operation: Value, id: Uuid) -> Value {
    let viewer = json!({"address": wire::address(&address()), "operation": operation});
    json!({"write": {"_0": {"viewer": {"_0": viewer}}, "command": id}})
}

/// A scope with the loaded pull request, and the preflight answers of one write.
fn ready(run: &mut Run, write: &Write) -> (ScopeId, usize) {
    let scope = run.viewer();
    (write.loaded)(run, scope);
    let preflight = (write.preflight)();
    let reads = preflight.len();
    preflight.into_iter().for_each(|answer| run.answer(answer));
    run.quiet();
    (scope, reads)
}

/// Starts a write and holds its mutation. Dropping the sender closes the connection.
fn held(
    run: &mut Run,
    write: &Write,
) -> (ScopeId, Uuid, gh_backend::Ticket, Slot, Sender<Vec<u8>>) {
    let (scope, reads) = ready(run, write);
    let release = run.server.hold();
    let id = Uuid::new_v4();
    let (ticket, slot) = run.start(scope, command((write.operation)(), id));
    run.posted(reads);
    (scope, id, ticket, slot, release)
}

/// The answer of one write whose mutation gets `status` and `body`.
fn answered(gh: &FakeGh, write: &Write, status: u16, body: Vec<u8>) -> Value {
    let mut run = Run::new(gh, WAIT);
    let (scope, _) = ready(&mut run, write);
    run.server.answer(Answer::Json(status, body));
    let id = Uuid::new_v4();
    let outcome = run.send(scope, command((write.operation)(), id));
    assert_eq!(run.total(), 1, "{} {status}", write.name);
    if status == 401 {
        // The write got its answer, and the session ended besides.
        let after = wire::request(&address(), "summary", json!({}));
        assert!(!run.send(scope, after).success, "{}", write.name);
    }
    let text = outcome.value.to_string();
    assert!(outcome.success || !text.contains(DRAFT), "{text}");
    match outcome.value == uncertain(id) {
        true => "uncertain".into(),
        false => outcome.value,
    }
}

fn github(status: u16) -> Value {
    let status = json!({"httpStatus": {"_0": status}});
    json!({"backend": {"_0": {"viewer": {"_0": {"gitHub": {"_0": status}}}}}})
}

#[test]
fn each_write_sends_one_mutation_and_answers_the_ui_types() {
    let gh = FakeGh::new();
    for write in &WRITES {
        let body = (write.accepted)().to_string().into_bytes();
        let value = answered(&gh, write, 200, body);
        let reply = &value["written"]["_0"]["viewer"]["_0"][write.reply];
        assert!(reply.is_object(), "{}: {value}", write.name);
        if write.reply == "comment" {
            let comment: wire::Comment = serde_json::from_value(reply["_0"].clone()).unwrap();
            assert_eq!((comment.body.as_str(), comment.created_at), (DRAFT, 60.));
        }
    }
}

/// What the core makes of each answer to the mutation.
#[test]
fn only_an_answer_that_github_gave_about_the_write_is_a_rejection() {
    let gh = FakeGh::new();
    let rejected = json!({"backend": {"_0": {"viewer": {"_0": {"gitHub": {"_0":
        {"graphQLRejected": {}}}}}}}});
    let errors = json!([{"type": "FORBIDDEN", "message": DRAFT}]);
    for write in &WRITES {
        let answer =
            |status: u16, body: Value| answered(&gh, write, status, body.to_string().into_bytes());
        let name = write.name;
        for status in [408, 500, 502, 503] {
            assert_eq!(answer(status, json!({})), "uncertain", "{name} {status}");
        }
        for status in [401, 404, 409, 422] {
            assert_eq!(answer(status, json!({})), github(status), "{name} {status}");
        }
        assert_eq!(answer(200, json!({"errors": errors})), rejected, "{name}");
        let mut both = (write.accepted)();
        both["errors"] = errors.clone();
        // An answer with data does not say that nothing happened.
        assert_eq!(
            answer(200, both.clone()),
            "uncertain",
            "{name}: data and errors"
        );
        for partial in [
            json!([{"type": "FORBIDDEN", "message": "m", "path": ["action", "comment"]}]),
            json!([{"type": "SOMETHING_NEW", "message": "m"}]),
        ] {
            both["errors"] = partial;
            assert_eq!(answer(200, both.clone()), "uncertain", "{name}: {both}");
        }
        assert_eq!(
            answered(&gh, write, 200, b"{".to_vec()),
            "uncertain",
            "{name}"
        );
        let large = vec![b' '; 300 * 1024];
        assert_eq!(
            answered(&gh, write, 200, large),
            "uncertain",
            "{name}: too large"
        );
    }
}

#[test]
fn a_timeout_or_a_lost_connection_is_not_repeated() {
    let gh = FakeGh::new();
    for write in &WRITES {
        for (timeout, offline) in [(Duration::from_secs(1), false), (WAIT, true)] {
            let mut run = Run::new(&gh, timeout);
            let (scope, id, _, slot, release) = held(&mut run, write);
            // Offline closes the connection with no answer. Otherwise the request times out.
            let release = (!offline).then_some(release);
            assert_eq!(
                run.caller.wait(&slot).value,
                uncertain(id),
                "{}",
                write.name
            );
            drop(release);
            assert!(!run.send(scope, command((write.operation)(), id)).success);
            assert_eq!(run.total(), 1, "{} offline: {offline}", write.name);
        }
    }
}

#[test]
fn a_cancelled_write_keeps_its_one_mutation() {
    let gh = FakeGh::new();
    for write in &WRITES {
        let mut run = Run::new(&gh, NEVER);
        let (scope, id, ticket, slot, release) = held(&mut run, write);
        run.caller.host.cancel(ticket);
        assert_eq!(
            run.caller.wait(&slot).value,
            uncertain(id),
            "{}",
            write.name
        );
        run.answer_late(release);
        assert!(!run.send(scope, command((write.operation)(), id)).success);
        assert_eq!(run.total(), 1, "{}", write.name);
    }
}

#[test]
fn a_sent_write_stays_uncertain_when_its_session_or_scope_ends() {
    let gh = FakeGh::new();
    for write in &WRITES {
        for how in ENDS {
            let mut run = Run::new(&gh, NEVER);
            let (scope, id, _, slot, release) = held(&mut run, write);
            end(&mut run, scope, how);
            let name = write.name;
            assert_eq!(
                run.caller.wait(&slot).value,
                uncertain(id),
                "{name} {how:?}"
            );
            // A second answer would panic in the completion.
            run.answer_late(release);
            assert_eq!(run.total(), 1, "{name} {how:?}");
        }
    }
}

#[test]
fn a_write_that_was_not_sent_ends_with_no_mutation() {
    let gh = FakeGh::new();
    // Only a write with a preflight read waits before its mutation.
    for write in WRITES
        .iter()
        .filter(|write| !(write.preflight)().is_empty())
    {
        for how in ENDS {
            let mut run = Run::new(&gh, NEVER);
            let scope = run.viewer();
            (write.loaded)(&mut run, scope);
            run.quiet();
            let release = run.server.hold();
            let (_, slot) = run.start(scope, command((write.operation)(), Uuid::new_v4()));
            run.server.arrived();
            end(&mut run, scope, how);
            assert_eq!(
                run.caller.wait(&slot).value,
                json!({"backend": {"_0": {"cancelled": {}}}}),
                "{} {how:?}",
                write.name
            );
            drop(release);
            assert_eq!(run.total(), 0, "{} {how:?}", write.name);
        }
    }
}

#[test]
fn an_uncertain_edit_succeeds_only_if_the_readback_holds_the_new_text() {
    let gh = FakeGh::new();
    let edit = WRITES
        .iter()
        .find(|write| write.name == "updateComment")
        .unwrap();
    let failed = || Answer::Json(502, b"{}".to_vec());
    let holds = |body: &str| {
        let mut node = comment(body);
        node["__typename"] = "IssueComment".into();
        Answer::Json(
            200,
            json!({"data": {"node": node}}).to_string().into_bytes(),
        )
    };
    let rejected = Answer::Json(401, br#"{"message":"Bad credentials"}"#.to_vec());
    for (readback, saved) in [
        (holds(DRAFT), true),
        (holds("someone else"), false),
        (rejected, false),
    ] {
        let mut run = Run::new(&gh, WAIT);
        let (scope, _) = ready(&mut run, edit);
        run.server.answer(failed());
        run.server.answer(readback);
        let id = Uuid::new_v4();
        let outcome = run.send(scope, command((edit.operation)(), id));
        assert_eq!(outcome.success, saved, "{outcome:?}");
        assert!(saved || outcome.value == uncertain(id), "{outcome:?}");
        assert_eq!(run.total(), 1);
    }
}

#[test]
fn a_confirmation_finds_the_comment_or_nothing() {
    let gh = FakeGh::new();
    let mut run = Run::new(&gh, WAIT);
    let scope = run.viewer();
    summary(&mut run, scope);
    for (body, found) in [(DRAFT, true), ("another", false)] {
        run.answer(pull_request(
            json!({"comments": {"nodes": [comment(body)]}}),
        ));
        let confirmation = json!({"body": DRAFT, "started": 30., "knownIDs": []});
        let fields = json!({"confirmation": confirmation});
        let command = wire::request(&address(), "confirmComment", fields);
        let value = run.send(scope, command).value;
        let case = &value["read"]["_0"]["viewer"]["_0"]["confirmedComment"];
        assert_eq!(case.get("_0").is_some(), found, "{value}");
    }
    assert_eq!(run.total(), 0);
}
