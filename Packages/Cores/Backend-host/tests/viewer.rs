//! The reads of a pull request scope. Only GitHub mode binds by address, so a fake transport
//! stands for api.github.com.

mod support;

use gh_backend::{Backend, Scope, ScopeId, viewer as wire};
use gh_models::dashboard::Authority;
use gh_settings::Category;
use serde_json::{Value, json};
use support::scripted::*;
use support::*;
use uuid::Uuid;

#[test]
fn a_file_page_and_its_patches_arrive_in_chunks() {
    let gh = FakeGh::new();
    let (mut caller, github, scope, authority) = signed_in(&gh);
    let mut read = |name: &str, fields: Value| {
        let command = wire::request(&address(), name, fields);
        let (_, slot) = caller.send(scope, Some(authority), command);
        caller.wait(&slot)
    };

    let file = json!({"path": "a.txt", "additions": 1, "deletions": 0,
        "changeType": "MODIFIED", "viewerViewedState": "UNVIEWED"});
    github.answer(pull_request(json!({"changedFiles": 1,
        "files": {"nodes": [file, null], "pageInfo": {"hasNextPage": false, "endCursor": null}}})));
    let files = read("files", json!({}));
    assert!(files.success, "{files:?}");
    let value = &files.value["read"]["_0"]["viewer"]["_0"]["files"]["_0"];
    assert_eq!(value["files"]["nodes"].as_array().unwrap().len(), 1);
    assert_eq!(value["headRefOid"], "head");

    let text = "+line\n".repeat(20_000);
    github.answer(json!([{"filename": "a.txt", "sha": "0", "patch": text},
        {"filename": "b.bin", "sha": "1"}]));
    github.answer(pull_request(json!({})));
    let page = json!({"id": Uuid::new_v4(), "number": 1,
        "revision": {"id": "pr", "baseRefOid": "base", "headRefOid": "head"}});
    let mut offset = 0;
    let mut bytes = Vec::new();
    let mut chunks = 0;
    loop {
        let reply = read("patchPage", json!({"_0": page, "offset": offset}));
        assert!(reply.success, "{reply:?}");
        let chunk = reply.value["read"]["_0"]["viewer"]["_0"]["patchPage"]["_0"].clone();
        let chunk: wire::PatchChunk = serde_json::from_value(chunk).unwrap();
        bytes.extend(wire::patch_bytes(&chunk.bytes).unwrap());
        chunks += 1;
        let Some(next) = chunk.next_offset else { break };
        offset = next;
    }
    assert!(chunks > 1);
    let patches: Vec<wire::Patch> = serde_json::from_slice(&bytes).unwrap();
    assert_eq!(patches[0].patch.as_deref(), Some(text.as_str()));
    assert!(patches[1].unavailable.is_some());
    // The page is complete, so its transfer is gone.
    let gone = read("patchPage", json!({"_0": page, "offset": 65_536}));
    assert_eq!(
        gone.value,
        json!({"backend": {"_0": {"expiredReference": {}}}})
    );
    let urls = github.urls.lock().unwrap();
    assert!(
        urls.iter()
            .any(|url| url.ends_with("/pulls/1/files?per_page=100&page=1")),
        "{urls:?}"
    );
}

#[test]
fn another_address_and_a_closed_scope_are_refused() {
    let gh = FakeGh::new();
    let (mut caller, github, scope, authority) = signed_in(&gh);
    let other = pull(2);
    let (_, slot) = caller.send(
        scope,
        Some(authority),
        wire::request(&other, "files", json!({})),
    );
    assert_eq!(
        caller.wait(&slot).value,
        json!({"backend": {"_0": {"expiredReference": {}}}})
    );
    assert_eq!(
        github.urls.lock().unwrap().len(),
        1,
        "no read for another address"
    );
    caller.host.close(scope);
    let command = wire::request(&address(), "files", json!({}));
    let refused = caller.host.submit(
        scope,
        Some(Authority(authority.into_bytes())),
        command,
        Box::new(|_, _, _| {}),
    );
    assert!(refused.is_none(), "a closed scope");
}

fn viewer_failure(reason: Value) -> Value {
    json!({"backend": {"_0": {"viewer": {"_0": reason}}}})
}

fn github_failure(failure: Value) -> Value {
    viewer_failure(json!({"gitHub": {"_0": failure}}))
}

#[test]
fn each_failure_has_its_own_reply() {
    let gh = FakeGh::new();
    let (mut caller, github, scope, authority) = signed_in(&gh);
    let mut read = || {
        let command = wire::request(&address(), "summary", json!({}));
        let (_, slot) = caller.send(scope, Some(authority), command);
        caller.wait(&slot).value
    };

    github.respond(404, "", json!({"message": "Not Found"}));
    assert_eq!(
        read(),
        github_failure(json!({"httpStatus": {"_0": 404}})),
        "not found"
    );
    // GraphQL answers a hidden or absent repository with 200 and an error.
    github.answer(json!({"data": {"repository": null},
        "errors": [{"type": "NOT_FOUND", "message": "Could not resolve to a Repository"}]}));
    assert_eq!(
        read(),
        github_failure(json!({"graphQLRejected": {}})),
        "not found, GraphQL"
    );
    github.respond(
        403,
        "x-ratelimit-remaining:10\n",
        json!({"message": "Forbidden"}),
    );
    assert_eq!(
        read(),
        github_failure(json!({"httpStatus": {"_0": 403}})),
        "no access"
    );
    // Offline: the transport has no answer.
    assert_eq!(
        read(),
        github_failure(json!({"transportUnavailable": {}})),
        "offline"
    );
    github.respond(
        403,
        "retry-after:60\n",
        json!({"message": "secondary rate limit"}),
    );
    let limited = read();
    let throttled = &limited["backend"]["_0"]["viewer"]["_0"]["gitHub"]["_0"]["throttled"]["_0"];
    assert_eq!(throttled["bucket"], "secondary", "{limited}");
    assert!(throttled["retryAt"].is_number());
}

#[test]
fn a_rejected_token_ends_the_read_as_signed_out() {
    let gh = FakeGh::new();
    let (mut caller, github, scope, authority) = signed_in(&gh);
    github.respond(401, "", json!({"message": "Bad credentials"}));
    let command = wire::request(&address(), "summary", json!({}));
    let (_, slot) = caller.send(scope, Some(authority), command);
    assert_eq!(
        caller.wait(&slot).value,
        json!({"backend": {"_0": {"signedOut": {}}}})
    );
}

#[test]
fn a_new_head_between_files_and_patches_is_reported() {
    let gh = FakeGh::new();
    let (mut caller, github, scope, authority) = signed_in(&gh);
    let mut read = |name: &str, fields: Value| {
        let (_, slot) = caller.send(
            scope,
            Some(authority),
            wire::request(&address(), name, fields),
        );
        caller.wait(&slot)
    };
    let file = json!({"path": "a.txt", "additions": 1, "deletions": 0,
        "changeType": "MODIFIED", "viewerViewedState": "UNVIEWED"});
    github.answer(pull_request(json!({"changedFiles": 1,
        "files": {"nodes": [file], "pageInfo": {"hasNextPage": false, "endCursor": null}}})));
    assert!(read("files", json!({})).success);
    github.answer(json!([{"filename": "a.txt", "sha": "0", "patch": "+a"}]));
    github.answer(pull_request(json!({"headRefOid": "newer"})));
    let page = json!({"id": Uuid::new_v4(), "number": 1,
        "revision": {"id": "pr", "baseRefOid": "base", "headRefOid": "head"}});
    let reply = read("patchPage", json!({"_0": page, "offset": 0}));
    assert_eq!(
        reply.value,
        viewer_failure(json!({"diffRevisionChanged": {}}))
    );
}

#[test]
fn the_ui_types_accept_each_conversation_reply() {
    let gh = FakeGh::new();
    let (mut caller, github, scope, authority) = signed_in(&gh);
    let mut read = |name: &str, fields: Value| {
        let (_, slot) = caller.send(
            scope,
            Some(authority),
            wire::request(&address(), name, fields),
        );
        let reply = caller.wait(&slot);
        assert!(reply.success, "{name}: {reply:?}");
        reply.value["read"]["_0"]["viewer"]["_0"][name]["_0"].clone()
    };
    let at = "2001-01-01T00:01:00Z";
    let page = json!({"hasNextPage": false, "endCursor": null});
    let comment = json!({"id": "c", "body": "text", "url": "https://github.com/c",
        "createdAt": at, "lastEditedAt": null});

    github.answer(pull_request(
        json!({"title": "T", "body": "", "state": "OPEN",
        "isDraft": false, "createdAt": at, "headRefName": "h", "baseRefName": "b",
        "additions": 1, "deletions": 0, "mergeable": "MERGEABLE", "commits": {"totalCount": 1},
        "labels": {"nodes": [null], "pageInfo": page}}),
    ));
    let summary: wire::Summary = serde_json::from_value(read("summary", json!({}))).unwrap();
    // Dates count from 2001, as Swift writes them.
    assert_eq!(summary.created_at, Some(60.));
    assert!(summary.labels.unwrap().nodes.is_empty());

    let event = json!({"__typename": "IssueComment", "id": "e", "createdAt": at,
        "actor": {"login": "a"}});
    let commit = json!({"__typename": "PullRequestCommit", "commit": {"oid": "abc",
        "messageHeadline": "Fix", "committedDate": at, "url": "https://github.com/x",
        "author": {"name": "Ada", "avatarUrl": "https://github.com/a.png", "user": null}}});
    github.answer(pull_request(json!({"timelineItems":
        {"nodes": [event, {}, commit], "pageInfo": page}})));
    let activity: wire::Page<wire::Activity> =
        serde_json::from_value(read("activity", json!({}))).unwrap();
    assert_eq!(activity.nodes.len(), 2);
    assert_eq!(
        (
            activity.nodes[0].body.as_str(),
            activity.nodes[0].created_at
        ),
        ("", 60.)
    );
    assert_eq!(activity.nodes[1].id, "abc");
    assert_eq!(activity.nodes[1].body, "Fix");
    assert_eq!(activity.nodes[1].author.as_ref().unwrap().login, "Ada");

    github.answer(pull_request(
        json!({"reviewThreads": {"pageInfo": page, "nodes": [{
        "id": "t", "path": "a.txt", "isResolved": false, "isOutdated": false,
        "comments": {"nodes": [comment], "pageInfo": page}}]}}),
    ));
    let threads: wire::Page<wire::Thread> =
        serde_json::from_value(read("threads", json!({}))).unwrap();
    assert_eq!(threads.nodes[0].comments.nodes[0].created_at, 60.);

    github.answer(
        json!({"data": {"node": {"__typename": "PullRequestReviewThread", "id": "t",
        "pullRequest": {"id": "pr"}, "comments": {"nodes": [comment], "pageInfo": page}}}}),
    );
    let replies: wire::Page<wire::Comment> =
        serde_json::from_value(read("replies", json!({"threadID": "t"}))).unwrap();
    assert_eq!(replies.nodes[0].id, "c");

    let run = json!({"__typename": "CheckRun", "name": "build", "status": "COMPLETED",
        "conclusion": "SUCCESS", "detailsUrl": "https://github.com/r"});
    let status = json!({"__typename": "StatusContext", "context": "ci", "state": "FAILURE",
        "targetUrl": "https://ci.example"});
    github.answer(pull_request(
        json!({"commits": {"nodes": [{"commit": {"oid": "head",
        "statusCheckRollup": {"state": "FAILURE",
            "contexts": {"nodes": [run, status], "pageInfo": page}}}}]}}),
    ));
    let checks: wire::ChecksPage = serde_json::from_value(read("checks", json!({}))).unwrap();
    assert_eq!(checks.rollup_state.as_deref(), Some("FAILURE"));
    let row = &checks.checks.nodes[1];
    assert_eq!(
        (row.name.as_str(), row.status.as_str()),
        ("ci", "COMPLETED")
    );
    assert_eq!(row.conclusion.as_deref(), Some("FAILURE"));
}

#[test]
fn the_details_of_a_listed_check_load() {
    let gh = FakeGh::new();
    let (mut caller, github, scope, authority) = signed_in(&gh);
    let mut send = |command: Value| {
        let (_, slot) = caller.send(scope, Some(authority), command);
        caller.wait(&slot)
    };
    let head = "0123456789012345678901234567890123456789";
    let url = "https://github.com/fixture/project/actions/runs/918/job/49";
    let run = json!({"__typename": "CheckRun", "name": "build", "status": "COMPLETED",
        "conclusion": "FAILURE", "detailsUrl": url});
    github.answer(pull_request(
        json!({"headRefOid": head, "commits": {"nodes": [{"commit": {
        "oid": head, "statusCheckRollup": {"state": "FAILURE", "contexts": {"nodes": [run],
        "pageInfo": {"hasNextPage": false, "endCursor": null}}}}}]}}),
    ));
    let checks = send(wire::request(&address(), "checks", json!({})));
    assert!(checks.success, "{checks:?}");
    let reference =
        checks.value["read"]["_0"]["viewer"]["_0"]["checks"]["_0"]["actionsReference"].clone();
    let _: wire::ActionsReference = serde_json::from_value(reference.clone()).unwrap();
    let details = json!({"read": {"_0": {"actionsFeature": {"_0": {"details": {
        "_0": {"viewer": {"_0": reference}}, "target": {"job": {"id": 49, "runID": 918}}}}}}}});

    github.respond(404, "", json!({"message": "Not Found"}));
    let missing = send(details.clone());
    assert_eq!(
        missing.value,
        json!({"backend": {"_0": {"actions": {"_0": {"requestStatus": {"_0": 404}}}}}})
    );

    github.answer(
        json!({"id": 49, "run_id": 918, "run_attempt": 2, "head_sha": head,
        "name": "Integration tests", "status": "completed", "conclusion": "failure"}),
    );
    github.answer(
        json!({"id": 918, "run_attempt": 3, "head_sha": head, "status": "completed",
        "conclusion": "failure", "created_at": "2026-10-10T00:00:00Z"}),
    );
    github.answer(
        json!({"data": {"repository": {"pullRequest": {"headRefOid": head,
        "repository": {"viewerPermission": "READ"}}}}}),
    );
    let loaded = send(details);
    assert!(loaded.success, "{loaded:?}");
    let details = &loaded.value["read"]["_0"]["actionsFeature"]["_0"]["details"];
    assert_eq!(details["_0"]["address"]["number"], 1);
    let shown = &details["_1"];
    assert_eq!(
        (&shown["runID"], &shown["runAttempt"]),
        (&json!(918), &json!(3))
    );
    assert_eq!(
        (&shown["jobID"], &shown["jobAttempt"]),
        (&json!(49), &json!(2))
    );
    assert_eq!(shown["viewerCanRetry"], false);
    assert_eq!(shown["jobSummary"]["name"], "Integration tests", "{shown}");
}

#[test]
fn review_requests_and_project_items_load() {
    let gh = FakeGh::new();
    let (mut caller, github, scope, authority) = signed_in(&gh);
    let mut read = |name: &str| {
        let command = wire::request(&address(), name, json!({}));
        let (_, slot) = caller.send(scope, Some(authority), command);
        caller.wait(&slot)
    };
    let page = json!({"hasNextPage": false, "endCursor": null});

    github.answer(pull_request(
        json!({"reviewRequests": {"pageInfo": page, "nodes": [
        {"id": "r1", "asCodeOwner": true, "requestedReviewer":
            {"__typename": "Team", "id": "t", "teamName": "Core", "slug": "core",
             "teamAvatarUrl": "https://github.com/t.png", "url": "https://github.com/t"}},
        {"id": "r2", "asCodeOwner": false, "requestedReviewer":
            {"__typename": "User", "id": "u", "login": "ada", "name": null}},
        null]}}),
    ));
    let reply = read("reviewRequests");
    assert!(reply.success, "{reply:?}");
    let value = reply.value["read"]["_0"]["viewer"]["_0"]["reviewRequests"]["_0"].clone();
    let requests: wire::metadata::ReviewRequests = serde_json::from_value(value).unwrap();
    assert_eq!(requests.review_requests.nodes.len(), 2);
    let team = requests.review_requests.nodes[0]
        .requested_reviewer
        .as_ref();
    let team = team.unwrap();
    assert_eq!(team.name.as_deref(), Some("Core"));
    assert_eq!(team.avatar_url.as_deref(), Some("https://github.com/t.png"));

    let item = json!({"id": "i", "isArchived": false, "fieldValueByName": {"optionId": "o"},
        "project": {"id": "p", "title": "Roadmap", "url": "https://github.com/p",
            "closed": false, "viewerCanUpdate": true, "field": null}});
    github.answer(pull_request(
        json!({"projectItems": {"nodes": [item, null], "pageInfo": page}}),
    ));
    let reply = read("projectItems");
    assert!(reply.success, "{reply:?}");
    let value = reply.value["read"]["_0"]["viewer"]["_0"]["projectItems"]["_0"].clone();
    let items: wire::Page<wire::metadata::ProjectItem> = serde_json::from_value(value).unwrap();
    assert_eq!(items.nodes.len(), 1);
    assert_eq!(items.nodes[0].project.title, "Roadmap");

    // A token without the scope of a read says which one.
    for (name, scope_name) in [("projectItems", "project"), ("reviewRequests", "readOrg")] {
        let needed = if scope_name == "project" {
            "['read:project']"
        } else {
            "['read:org']"
        };
        github.answer(json!({"errors": [{"type": "INSUFFICIENT_SCOPES",
            "message": format!("requires one of the following scopes: {needed}.")}]}));
        assert_eq!(
            read(name).value,
            viewer_failure(json!({"scopeMissing": {"_0": scope_name}})),
            "{name}"
        );
    }
}

#[test]
fn the_details_of_a_dashboard_check_load() {
    let gh = FakeGh::new();
    let (mut caller, github, _, authority) = signed_in(&gh);
    let dashboard = caller
        .host
        .open(Scope::Dashboard(Category::ReviewRequested))
        .unwrap();
    let mut send = |scope: ScopeId, command: Value| {
        let (_, slot) = caller.send(scope, Some(authority), command);
        caller.wait(&slot)
    };
    github.answer(serde_json::from_slice(&corpus("review-checks")).unwrap());
    let configure = json!({"configure": {"_0": {
        "id": Uuid::new_v4(), "dashboardScope": Uuid::new_v4(), "notificationScope": Uuid::new_v4(),
        "retiredNotificationScopes": [], "configuration": {
            "category": "reviewRequested", "repositories": [{"owner": "Fixture", "name": "project"}],
            "notifications": [], "pageSize": 8, "interval": 60,
        }
    }}});
    assert!(send(ScopeId::ROOT, configure).success);
    let synchronize = json!({"synchronize": {"wait": true}});
    let row = loop {
        let listed = send(dashboard, synchronize.clone());
        let rows = &listed.value["feed"]["_0"]["snapshot"]["dashboard"]["_0"]["partial"]["_0"];
        if let Some(row) = rows.get(0) {
            break row.clone();
        }
    };
    let reference = row["reference"].clone();
    let head = reference["head"].clone();
    let details = |reference: &Value| {
        json!({"read": {"_0": {"actionsFeature": {"_0": {"details": {
            "_0": {"dashboard": {"_0": reference}}, "target": {"job": {"id": 49, "runID": 918}}}}}}}})
    };

    let mut changed = reference.clone();
    changed["head"] = json!("another");
    assert_eq!(
        send(dashboard, details(&changed)).value,
        json!({"backend": {"_0": {"expiredReference": {}}}}),
        "a reference that the listing does not show"
    );

    github.answer(
        json!({"id": 49, "run_id": 918, "run_attempt": 2, "head_sha": head,
        "name": "Integration tests", "status": "completed", "conclusion": "failure"}),
    );
    github.answer(
        json!({"id": 918, "run_attempt": 3, "head_sha": head, "status": "completed",
        "conclusion": "failure", "created_at": "2026-10-10T00:00:00Z"}),
    );
    github.answer(
        json!({"data": {"repository": {"pullRequest": {"headRefOid": head,
        "repository": {"viewerPermission": "READ"}}}}}),
    );
    let loaded = send(dashboard, details(&reference));
    assert!(loaded.success, "{loaded:?}");
    let shown = &loaded.value["read"]["_0"]["actionsFeature"]["_0"]["details"];
    assert_eq!(shown["_0"]["address"], reference["address"]);
    assert_eq!(shown["_1"]["jobID"], 49);
}

#[test]
fn the_primary_rate_limit_names_its_bucket_and_reset() {
    let gh = FakeGh::new();
    let (mut caller, github, scope, authority) = signed_in(&gh);
    let reset = std::time::UNIX_EPOCH.elapsed().unwrap().as_secs() + 600;
    github.respond(
        403,
        &format!(
            "x-ratelimit-resource:graphql\nx-ratelimit-limit:5000\nx-ratelimit-used:5000\n\
             x-ratelimit-remaining:0\nx-ratelimit-reset:{reset}\n"
        ),
        json!({"message": "API rate limit exceeded"}),
    );
    let command = wire::request(&address(), "summary", json!({}));
    let (_, slot) = caller.send(scope, Some(authority), command);
    let limited = caller.wait(&slot).value;
    let throttled = &limited["backend"]["_0"]["viewer"]["_0"]["gitHub"]["_0"]["throttled"]["_0"];
    assert_eq!(throttled["bucket"], "graphQL", "{limited}");
    // Swift dates count from 2001.
    let retry = throttled["retryAt"].as_f64().unwrap() + 978_307_200.;
    assert!((retry - reset as f64).abs() < 2., "{limited}");
}
