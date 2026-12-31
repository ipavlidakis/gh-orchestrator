//! The comment, review and page state writes. Each row of `WRITES` meets the same tests: one user action sends at most
//! one mutation, and a sent one ends as success, as uncertain, or with what GitHub answered.

#![cfg(unix)]

#[path = "viewer_writes/review_body.rs"]
mod review_body;
mod support;
#[path = "viewer_writes/table.rs"]
mod table;

use gh_backend::{Backend, ScopeId, viewer as wire};
use serde_json::{Value, json};
use std::sync::mpsc::Sender;
use std::time::Duration;
use support::once::*;
use support::scripted::{address, pull_request};
use support::*;
use table::*;
use uuid::Uuid;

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

fn viewed(stage: &str) -> Value {
    let failure = json!({"stage": stage, "reason": "accessDenied", "code": "forbidden"});
    json!({"backend": {"_0": {"viewer": {"_0": {"fileViewedGraphQL": failure}}}}})
}

/// The preflight of a Viewed change fails with the same reason, and sends nothing.
#[test]
fn a_refused_viewed_preflight_keeps_the_reason() {
    let gh = FakeGh::new();
    let mut run = Run::new(&gh, WAIT);
    let scope = run.viewer();
    diff(&mut run, scope);
    run.answer(json!({"errors": [{"type": "FORBIDDEN", "message": "m"}]}));
    let operation = (row("setFileViewed").operation)();
    let reply = run.send(scope, command(operation, Uuid::new_v4()));
    assert_eq!(reply.value, viewed("preflight"));
    assert_eq!(run.total(), 0);
}

/// The reply values, as the UI reads them.
#[test]
fn a_page_state_write_answers_what_github_stored() {
    let gh = FakeGh::new();
    for (name, pointer, expected) in [
        ("updateText", "/text/_0/title", json!(DRAFT)),
        (
            "setDescriptionTask",
            "/description/_0/body",
            json!(format!("- [x] {DRAFT}")),
        ),
        (
            "setResolved",
            "/resolution/_0/viewerCanUnresolve",
            json!(true),
        ),
        (
            "setReaction",
            "/reaction/_0/reactionGroups/0/reactors/totalCount",
            json!(7),
        ),
    ] {
        let write = row(name);
        let value = answered(&gh, write, 200, (write.accepted)().to_string().into_bytes());
        let reply = &value["written"]["_0"]["viewer"]["_0"];
        assert_eq!(reply.pointer(pointer), Some(&expected), "{name}: {value}");
    }
}

#[test]
fn each_write_sends_one_mutation_and_answers_the_ui_types() {
    let gh = FakeGh::new();
    for write in &WRITES {
        let body = (write.accepted)().to_string().into_bytes();
        let value = answered(&gh, write, write.status, body);
        let reply = &value["written"]["_0"]["viewer"]["_0"][write.reply];
        assert!(reply.is_object(), "{}: {value}", write.name);
        if write.reply == "comment" {
            let comment: wire::Comment = serde_json::from_value(reply["_0"].clone()).unwrap();
            assert_eq!((comment.body.as_str(), comment.created_at), (DRAFT, 60.));
        }
        if write.reply == "review" {
            let review: wire::Activity = serde_json::from_value(reply["_0"].clone()).unwrap();
            assert_eq!((review.body.as_str(), review.created_at), (DRAFT, 60.));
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
        assert_eq!(
            answered(&gh, write, write.status, b"{".to_vec()),
            "uncertain",
            "{name}"
        );
        let large = vec![b' '; 300 * 1024];
        assert_eq!(
            answered(&gh, write, write.status, large),
            "uncertain",
            "{name}: too large"
        );
        if write.status == 201 {
            // REST has no error list. Any other success status says nothing.
            assert_eq!(answer(200, (write.accepted)()), "uncertain", "{name}");
            continue;
        }
        let only_errors = match name {
            // A Viewed change keeps GitHub's reason.
            "setFileViewed" => viewed("mutation"),
            _ => rejected.clone(),
        };
        assert_eq!(
            answer(200, json!({"errors": errors})),
            only_errors,
            "{name}"
        );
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

#[test]
fn a_review_confirmation_uses_the_attempt_of_the_write() {
    let gh = FakeGh::new();
    let write = WRITES
        .iter()
        .find(|write| write.name == "submitReview")
        .unwrap();
    let mut run = Run::new(&gh, WAIT);
    let (scope, _) = ready(&mut run, write);
    run.server.answer(Answer::Json(502, b"{}".to_vec()));
    let id = Uuid::new_v4();
    assert_eq!(
        run.send(scope, command((write.operation)(), id)).value,
        uncertain(id)
    );
    run.answer(pull_request(json!({"reviews": {"nodes": []}})));
    let confirm = wire::request(&address(), "confirmReview", json!({"attempt": id}));
    let reply = run.send(scope, confirm);
    let case = &reply.value["read"]["_0"]["viewer"]["_0"]["confirmedReview"];
    assert_eq!(case, &json!({}), "{reply:?}");
    assert_eq!(run.total(), 1);
}

#[test]
fn a_line_or_file_confirmation_finds_nothing_without_a_sent_attempt() {
    let gh = FakeGh::new();
    let mut run = Run::new(&gh, WAIT);
    let scope = run.viewer();
    diff(&mut run, scope);
    let confirmation = json!({"body": DRAFT, "started": 30., "knownIDs": []});
    for (name, fields) in [
        (
            "confirmLineComment",
            json!({"selection": selection(), "confirmation": confirmation}),
        ),
        (
            "confirmFileComment",
            json!({"path": "a.txt", "confirmation": confirmation}),
        ),
    ] {
        let reply = run.send(scope, wire::request(&address(), name, fields));
        let case = &reply.value["read"]["_0"]["viewer"]["_0"]["confirmedComment"];
        assert_eq!(case, &json!({}), "{name}: {reply:?}");
    }
    assert_eq!(run.total(), 0);
}

/// A range over both sides, so a swapped field does not find the item.
fn range() -> Value {
    json!({"path": "a.txt", "start": 3, "end": 2, "startSide": "LEFT", "endSide": "RIGHT"})
}

fn row(name: &str) -> &'static Write {
    WRITES.iter().find(|write| write.name == name).unwrap()
}

/// Sends one write that GitHub answers with 502, then confirms it from `answers`.
fn confirm_uncertain(
    name: &str,
    operation: Value,
    confirmation: (&str, Value),
    answers: Vec<Value>,
) -> Value {
    let gh = FakeGh::new();
    let mut run = Run::new(&gh, WAIT);
    let (scope, _) = ready(&mut run, row(name));
    run.server.answer(Answer::Json(502, b"{}".to_vec()));
    let id = Uuid::new_v4();
    let outcome = run.send(scope, command(operation, id));
    assert_eq!(outcome.value, uncertain(id), "{name}");
    answers.into_iter().for_each(|answer| run.answer(answer));
    let (read, mut fields) = confirmation;
    if read == "confirmReview" {
        fields = json!({"attempt": id});
    }
    let reply = run.send(scope, wire::request(&address(), read, fields));
    assert!(reply.success, "{name}: {reply:?}");
    assert_eq!(run.total(), 1, "{name}");
    reply.value["read"]["_0"]["viewer"]["_0"].clone()
}

/// The threads of a pull request: one that starts with the draft, after an older copy of it.
fn draft_thread(subject: &str) -> Value {
    let mut older = comment(DRAFT);
    older["id"] = "older".into();
    older["createdAt"] = "2001-01-01T00:00:20Z".into();
    let thread = |comment: Value| {
        json!({"id": "t", "path": "a.txt", "subjectType": subject, "line": 2,
            "diffSide": "RIGHT", "startLine": 3, "startDiffSide": "LEFT",
            "isResolved": false, "isOutdated": false,
            "comments": {"nodes": [comment], "pageInfo": {"hasNextPage": false}}})
    };
    pull_request(json!({"reviewThreads": {"pageInfo": {"hasNextPage": false},
        "nodes": [thread(older), thread(comment(DRAFT))]}}))
}

#[test]
fn a_confirmation_returns_the_comment_of_an_uncertain_diff_write() {
    let confirmation = json!({"body": DRAFT, "started": 30., "knownIDs": []});
    for (name, operation, read, fields, subject) in [
        (
            "addLineComment",
            json!({"addLineComment": {"selection": range(), "body": DRAFT,
                "expected": revision()}}),
            "confirmLineComment",
            json!({"selection": range(), "confirmation": confirmation}),
            "LINE",
        ),
        (
            "addFileComment",
            (row("addFileComment").operation)(),
            "confirmFileComment",
            json!({"path": "a.txt", "confirmation": confirmation}),
            "FILE",
        ),
    ] {
        let answers = vec![draft_thread(subject)];
        let reply = confirm_uncertain(name, operation, (read, fields), answers);
        assert_eq!(
            reply["confirmedComment"]["_0"]["id"], "c",
            "{name}: {reply}"
        );
    }
}

#[test]
fn a_confirmation_returns_the_review_of_an_uncertain_write() {
    let annotations = json!([{"selection": range(), "body": DRAFT}]);
    let operation = json!({"submitReview": {"_0": {"revision": revision(), "event": "COMMENT",
        "body": DRAFT, "annotations": annotations}}});
    let mut review = review();
    // GitHub stores it after the write started.
    review["submittedAt"] = "2100-01-01T00:00:00Z".into();
    let thread = json!({"path": "a.txt", "originalLine": 2, "originalStartLine": 3,
        "diffSide": "RIGHT", "startDiffSide": "LEFT",
        "comments": {"nodes": [{"body": DRAFT, "pullRequestReview": {"id": "r"}}]}});
    let answers = vec![
        pull_request(json!({"reviews": {"nodes": [review]}})),
        pull_request(json!({"reviewThreads": {"nodes": [thread]}})),
    ];
    let fields = ("confirmReview", Value::Null);
    let reply = confirm_uncertain("submitReview", operation, fields, answers);
    assert_eq!(reply["confirmedReview"]["_0"]["id"], "r", "{reply}");
}

#[test]
fn a_rejected_review_sends_nothing() {
    let gh = FakeGh::new();
    let mut run = Run::new(&gh, WAIT);
    let scope = run.viewer();
    diff(&mut run, scope);
    run.answer(pull_request(
        json!({"state": "OPEN", "isArchived": false, "locked": false,
        "viewerDidAuthor": true, "repository": {"viewerPermission": "WRITE"},
        "reviews": {"nodes": []}}),
    ));
    let operation = json!({"submitReview": {"_0": {"revision": revision(), "event": "APPROVE",
        "body": DRAFT, "annotations": []}}});
    let reply = run.send(scope, command(operation, Uuid::new_v4()));
    let rejected = json!({"backend": {"_0": {"viewer": {"_0": {"reviewRejected": {"_0":
        {"ownPullRequest": {}}}}}}}});
    assert_eq!(reply.value, rejected);
    assert_eq!(run.total(), 0);
}
