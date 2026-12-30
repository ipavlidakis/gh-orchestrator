//! Each metadata change sends its own mutation and answers the UI types.

#![cfg(unix)]

mod support;
// Each test crate uses its own part of the table.
#[allow(dead_code)]
#[path = "viewer_writes/table.rs"]
mod table;

use gh_backend::viewer::metadata as wire;
use serde_json::{Value, json};
use support::once::*;
use support::scripted::pull_request;
use support::*;
use table::*;
use uuid::Uuid;

fn page(nodes: Value) -> Value {
    json!({"nodes": nodes, "pageInfo": {"hasNextPage": false, "endCursor": null}})
}

fn person(id: &str) -> Value {
    json!({"__typename": "User", "id": id, "login": id})
}

fn label(id: &str) -> Value {
    json!({"id": id, "name": "bug", "color": "ffffff"})
}

fn milestone(id: &str) -> Value {
    json!({"id": id, "number": 1, "title": "One", "url": "https://github.com/m",
        "progressPercentage": 50.0})
}

fn values(assignees: Value, labels: Value, milestone: Value) -> Value {
    json!({"id": "pr", "assignees": page(assignees), "labels": page(labels),
        "milestone": milestone})
}

fn project() -> Value {
    json!({"id": "P1", "title": "Roadmap", "url": "https://github.com/p", "closed": false,
        "viewerCanUpdate": true, "field": {"id": "F1", "options":
            [{"id": "done", "name": "Done", "color": "GREEN", "description": ""}]}})
}

fn item(option: Option<&str>) -> Value {
    let status = option.map_or(json!({}), |option| json!({"optionId": option}));
    json!({"id": "I1", "isArchived": false, "fieldValueByName": status, "project": project()})
}

/// The project preflight, with the project that an addition names.
fn items(nodes: Value) -> Value {
    let mut fields = pull_request(json!({"id": "pr", "projectItems": page(nodes)}));
    fields["data"]["node"] = project();
    fields
}

/// The input of the one mutation, and the reply under `name`.
fn sent(preflight: Value, action: Value, operation: Value, name: &str) -> (Value, Value) {
    let gh = FakeGh::new();
    let mut run = Run::new(&gh, WAIT);
    let scope = run.viewer();
    summary(&mut run, scope);
    run.answer(preflight);
    run.answer(json!({"data": {"action": action}}));
    let reply = run.send(scope, command(operation, Uuid::new_v4()));
    assert!(reply.success, "{reply:?}");
    let bodies = run.bodies.lock().unwrap();
    let [body] = bodies.as_slice() else {
        panic!("one mutation: {bodies:?}")
    };
    let value = reply.value["written"]["_0"]["viewer"]["_0"][name]["_0"].clone();
    (body["variables"]["input"].clone(), value)
}

#[test]
fn assignees_labels_and_milestone_send_their_own_fields() {
    let before = || {
        let mut fields = summary_fields("", true);
        let node = &mut fields["data"]["repository"]["pullRequest"];
        node["labels"] = page(json!([]));
        fields
    };
    for (operation, input, after) in [
        (
            json!({"setAssignees": {"ids": ["U1"], "expected": []}}),
            json!({"actorIds": ["U1"], "assignableId": "pr"}),
            values(json!([person("U1")]), json!([]), Value::Null),
        ),
        (
            json!({"setLabels": {"ids": ["L1"], "expected": []}}),
            json!({"labelIds": ["L1"], "pullRequestId": "pr"}),
            values(json!([]), json!([label("L1")]), Value::Null),
        ),
        (
            json!({"setMilestone": {"id": "M1"}}),
            json!({"milestoneId": "M1", "pullRequestId": "pr"}),
            values(json!([]), json!([]), milestone("M1")),
        ),
    ] {
        let action = json!({"pullRequest": after});
        let (body, reply) = sent(before(), action, operation, "metadata");
        assert_eq!(body, input);
        let reply: wire::Metadata = serde_json::from_value(reply).unwrap();
        assert_eq!(reply.id, "pr");
    }
}

#[test]
fn a_reviewer_change_adds_and_removes_what_it_says() {
    let mut before = summary_fields("", true);
    let request = json!({"id": "R0", "requestedReviewer": person("U0")});
    before["data"]["repository"]["pullRequest"]["reviewRequests"] = page(json!([request]));
    let after = page(json!([{"id": "R1", "requestedReviewer": person("U1")}]));
    let action = json!({"pullRequest": {"id": "pr", "reviewRequests": after}});
    let operation = json!({"updateReviewers": {"addUserIDs": ["U1"], "addTeamIDs": [],
        "removeIDs": ["U0"]}});
    let (input, reply) = sent(before, action, operation, "reviewers");
    assert_eq!(
        input,
        json!({"botIds": [], "pullRequestId": "pr", "teamIds": [], "union": false,
            "userIds": ["U1"]})
    );
    let reply: wire::ReviewRequests = serde_json::from_value(reply).unwrap();
    assert_eq!(reply.review_requests.nodes.len(), 1);
}

#[test]
fn each_project_change_sends_its_own_mutation() {
    let status = |option: Value| {
        json!({"setProjectStatus": {"projectID": "P1", "itemID": "I1", "optionID": option,
            "expected": null}})
    };
    for (before, action, operation, input, option) in [
        (
            items(json!([])),
            json!({"item": item(None)}),
            json!({"addProjectItem": {"projectID": "P1"}}),
            json!({"contentId": "pr", "projectId": "P1"}),
            Some(None),
        ),
        (
            items(json!([item(None)])),
            json!({"deletedItemId": "I1"}),
            json!({"removeProjectItem": {"projectID": "P1", "itemID": "I1"}}),
            json!({"itemId": "I1", "projectId": "P1"}),
            None,
        ),
        (
            items(json!([item(None)])),
            json!({"item": item(Some("done"))}),
            status(json!("done")),
            json!({"fieldId": "F1", "itemId": "I1", "projectId": "P1",
                "value": {"singleSelectOptionId": "done"}}),
            Some(Some("done")),
        ),
    ] {
        let (body, reply) = sent(before, action, operation, "projectItem");
        assert_eq!(body, input);
        let reply: wire::ProjectUpdate = serde_json::from_value(reply).unwrap();
        assert_eq!(reply.project_id, "P1");
        assert_eq!(reply.item.as_ref().map(|item| item.status_option()), option);
    }
}
