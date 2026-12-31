//! The reads that the pickers and the write confirmations use.

#![cfg(unix)]

mod support;
// Each test crate uses its own part of the table.
#[allow(dead_code)]
#[path = "viewer_writes/table.rs"]
mod table;

use gh_backend::viewer::{self as wire, metadata};
use serde_json::{Value, json};
use support::once::*;
use support::scripted::{address, pull_request};
use support::*;
use table::*;

fn page(nodes: Value) -> Value {
    json!({"nodes": nodes, "pageInfo": {"hasNextPage": false, "endCursor": null}})
}

// A macro, so this test needs no `serde` dependency of its own.
macro_rules! decoded {
    ($value:expr) => {
        serde_json::from_value($value["_0"].clone()).unwrap()
    };
}

/// Reads `name` after GitHub answers with `data`.
fn answered(data: Value, name: &str, reply: &str, fields: Value) -> Value {
    let gh = FakeGh::new();
    let mut run = Run::new(&gh, WAIT);
    let scope = run.viewer();
    run.answer(json!({ "data": data }));
    let outcome = run.send(scope, wire::request(&address(), name, fields));
    assert!(outcome.success, "{name}: {outcome:?}");
    outcome.value["read"]["_0"]["viewer"]["_0"][reply].clone()
}

fn search(data: Value, name: &str, source: Option<&str>) -> Value {
    let mut fields = json!({"query": "a", "after": null});
    if let Some(source) = source {
        fields["source"] = source.into();
    }
    answered(data, name, name, fields)
}

#[test]
fn each_picker_search_answers_a_page_of_the_ui_type() {
    let person = json!({"id": "U1", "login": "dev"});
    let label = json!({"id": "L1", "name": "bug", "color": "ffffff"});
    let milestone = json!({"id": "M1", "number": 1, "title": "One",
        "url": "https://github.com/m", "dueOn": "2001-01-01T00:01:00Z",
        "progressPercentage": 0.0});
    let project = json!({"id": "P1", "title": "Roadmap", "url": "https://github.com/p",
        "closed": false, "viewerCanUpdate": true});
    let team = json!({"id": "T1", "name": "Core", "slug": "core"});
    let repository = |key: &str, node: &Value| json!({"repository": {key: page(json!([node]))}});
    let owner =
        |key: &str, node: &Value| json!({"repository": {"owner": {key: page(json!([node]))}}});

    let data = repository("assignableUsers", &person);
    let found: wire::Page<metadata::Person> = decoded!(search(data, "reviewers", None));
    assert_eq!(found.nodes[0].login, "dev");
    let data = repository("labels", &label);
    let found: wire::Page<metadata::Label> = decoded!(search(data, "labels", None));
    assert_eq!(found.nodes[0].name, "bug");
    let data = repository("milestones", &milestone);
    let found: wire::Page<metadata::Milestone> = decoded!(search(data, "milestones", None));
    assert_eq!(found.nodes[0].due_on, Some(60.));
    for (data, source) in [
        (repository("projectsV2", &project), "repository"),
        (owner("projectsV2", &project), "owner"),
    ] {
        let found: wire::Page<metadata::Project> = decoded!(search(data, "projects", Some(source)));
        assert_eq!(found.nodes[0].id, "P1", "{source}");
    }
    let found: wire::Page<metadata::Team> = decoded!(search(owner("teams", &team), "teams", None));
    assert_eq!(found.nodes[0].slug, "core");
}

/// A user owns the repository, so there is no organization with teams.
#[test]
fn a_repository_without_an_organization_has_no_teams() {
    let data = json!({"repository": {"owner": {}}});
    let found: wire::Page<metadata::Team> = decoded!(search(data, "teams", None));
    assert!(found.nodes.is_empty() && !found.page_info.has_next_page);
}

#[test]
fn the_comment_read_answers_the_comment_as_it_is_now() {
    let mut node = comment("- [x] done");
    node["__typename"] = "IssueComment".into();
    let target = json!({"id": "c", "pullRequestID": "pr", "kind": "IssueComment"});
    let gh = FakeGh::new();
    let mut run = Run::new(&gh, WAIT);
    let scope = run.viewer();
    summary(&mut run, scope);
    run.answer(json!({"data": {"node": node}}));
    let outcome = run.send(
        scope,
        wire::request(&address(), "comment", json!({"_0": target})),
    );
    assert!(outcome.success, "{outcome:?}");
    let found: wire::Comment =
        decoded!(outcome.value["read"]["_0"]["viewer"]["_0"]["comment"].clone());
    assert_eq!((found.body.as_str(), found.created_at), ("- [x] done", 60.));
}

#[test]
fn the_comment_read_also_reads_a_review_body() {
    let mut node = comment("- [x] done");
    node["__typename"] = "PullRequestReview".into();
    let target = json!({"id": "c", "pullRequestID": "pr", "kind": "PullRequestReview"});
    let gh = FakeGh::new();
    let mut run = Run::new(&gh, WAIT);
    let scope = run.viewer();
    summary(&mut run, scope);
    run.answer(json!({"data": {"node": node}}));
    let outcome = run.send(
        scope,
        wire::request(&address(), "comment", json!({"_0": target})),
    );
    assert!(outcome.success, "{outcome:?}");
}

#[test]
fn the_viewed_read_answers_the_state_of_one_loaded_file() {
    for (state, viewed) in [("VIEWED", true), ("UNVIEWED", false)] {
        let gh = FakeGh::new();
        let mut run = Run::new(&gh, WAIT);
        let scope = run.viewer();
        diff(&mut run, scope);
        let file = json!({"path": "a.txt", "additions": 1, "deletions": 0,
            "changeType": "MODIFIED", "viewerViewedState": state});
        let mut fields = pull_request(json!({"changedFiles": 1, "files": page(json!([file]))}));
        let node = &mut fields["data"]["repository"]["pullRequest"];
        node["id"] = "pr".into();
        run.answer(fields);
        let request = json!({"path": "a.txt", "expected": revision()});
        let outcome = run.send(scope, wire::request(&address(), "fileViewed", request));
        assert!(outcome.success, "{outcome:?}");
        let value = &outcome.value["read"]["_0"]["viewer"]["_0"]["fileViewed"]["_0"];
        assert_eq!(value, &json!(viewed), "{state}");
    }
}
