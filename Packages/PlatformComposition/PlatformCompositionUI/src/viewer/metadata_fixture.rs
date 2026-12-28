//! Synthetic reviewers, assignees, labels, milestones and projects that confirmed writes change.
use super::BackendFailure;
use super::review_data::{SUMMARY, actor, html, variant};
use super::state::{Read, Resource};
use gh_backend::viewer::metadata::MissingScope;
use pull_request_feature_core::fixture::{assignees, labels, milestones, page, project_item};
use serde_json::{Value, json};
use std::cell::RefCell;

thread_local! {
    static STORE: RefCell<Value> = RefCell::new(json!({
        "reviewRequests": page(vec![team("T_platform", true), user("U_fixture-designer")], None),
        "assignees": page(assignees(), None),
        "labels": page(labels()[..2].to_vec(), None),
        "milestone": milestones()[0],
        "items": [project_item("roadmap", Some("progress")), project_item("quality", None)],
    }));
}

fn user(id: &str) -> Value {
    let mut reviewer = actor(id.strip_prefix("U_").unwrap_or(id));
    reviewer["__typename"] = "User".into();
    reviewer["id"] = id.into();
    json!({"id":format!("request-{id}"), "requestedReviewer":reviewer})
}

fn team(id: &str, owner: bool) -> Value {
    let name = if id == "T_docs" {
        "Documentation"
    } else {
        "Platform"
    };
    json!({"id":format!("request-{id}"), "asCodeOwner":owner,
        "requestedReviewer":{"__typename":"Team","id":id,"name":name,"slug":name.to_lowercase()}})
}

/// Later reads report the values that a confirmed write left behind.
pub(super) fn keep(receipt: &Value) {
    STORE.with_borrow_mut(|store| {
        for key in ["reviewRequests", "assignees", "labels"] {
            if !receipt[key].is_null() {
                store[key] = receipt[key].clone();
            }
        }
        // GitHub reports no milestone by leaving it out.
        if !receipt["assignees"].is_null() {
            store["milestone"] = receipt["milestone"].clone();
        }
        if let (Some(project), Some(items)) =
            (receipt["projectID"].as_str(), store["items"].as_array_mut())
        {
            let place = items
                .iter()
                .position(|item| item["project"]["id"] == project);
            match (place, &receipt["item"]) {
                (Some(place), Value::Null) => {
                    items.remove(place);
                }
                (Some(place), item) => items[place] = item.clone(),
                (None, Value::Null) => {}
                (None, item) => items.push(item.clone()),
            }
        }
    });
}

/// The receipt for one title or sidebar change.
pub(super) fn receipt(tag: &str, fields: &Value) -> Option<Value> {
    let ids = |key: &str| -> Vec<String> {
        let ids = fields[key].as_array().into_iter().flatten();
        ids.filter_map(Value::as_str).map(str::to_owned).collect()
    };
    let chosen = |rows: Vec<Value>| -> Value {
        let wanted = ids("ids");
        let kept = rows
            .into_iter()
            .filter(|row| wanted.iter().any(|id| row["id"] == id.as_str()));
        page(kept.collect(), None)
    };
    let mut store = STORE.with_borrow(Clone::clone);
    match tag {
        "updateText" => {
            let body = fields["body"].as_str().unwrap_or_default();
            return Some(
                json!({"id":SUMMARY, "title":fields["title"], "body":body, "bodyHTML":html(body)}),
            );
        }
        "requestReviewers" | "updateReviewers" => {
            let removed = ids("removeIDs");
            let nodes = store["reviewRequests"]["nodes"].as_array_mut()?;
            nodes.retain(|row| {
                removed
                    .iter()
                    .all(|id| row["requestedReviewer"]["id"] != id.as_str())
            });
            let users = ids("userIDs").into_iter().chain(ids("addUserIDs"));
            nodes.extend(users.map(|id| user(&id)));
            nodes.extend(ids("addTeamIDs").iter().map(|id| team(id, false)));
            return Some(json!({"id":SUMMARY, "reviewRequests":store["reviewRequests"]}));
        }
        "setAssignees" => {
            store["assignees"] = page(
                ids("ids")
                    .iter()
                    .map(|id| {
                        let mut person = actor(id.strip_prefix("U_").unwrap_or(id));
                        person["id"] = id.as_str().into();
                        person
                    })
                    .collect(),
                None,
            );
        }
        "setLabels" => store["labels"] = chosen(labels()),
        "setMilestone" => {
            let milestone = milestones()
                .into_iter()
                .find(|row| row["id"] == fields["id"]);
            store["milestone"] = milestone.unwrap_or_default();
        }
        "addProjectItem" | "setProjectStatus" => {
            let project = fields["projectID"].as_str()?;
            let item = project_item(project.strip_prefix("P_")?, fields["optionID"].as_str());
            return Some(json!({"projectID":project, "item":item}));
        }
        "removeProjectItem" => return Some(json!({"projectID":fields["projectID"]})),
        _ => return None,
    }
    Some(
        json!({"id":SUMMARY, "assignees":store["assignees"], "labels":store["labels"],
        "milestone":store["milestone"]}),
    )
}

/// Fills one read. `no-projects` and `no-teams` act like a token without that scope.
pub(super) fn apply(read: &Read, response: &mut Value) -> Result<(), BackendFailure> {
    let missing = |scope: MissingScope| {
        Err(BackendFailure::Request {
            status: None,
            message: scope.message().into(),
        })
    };
    if !variant("") {
        return Ok(());
    }
    let store = STORE.with_borrow(Clone::clone);
    let can_edit = !variant("read-only");
    match &read.resource {
        Resource::ProjectItems if variant("no-projects") => return missing(MissingScope::Project),
        Resource::ReviewRequests if variant("no-teams") => return missing(MissingScope::ReadOrg),
        Resource::ProjectItems => {
            let mut items = store["items"].as_array().cloned().unwrap_or_default();
            for item in &mut items {
                item["project"]["viewerCanUpdate"] = can_edit.into();
            }
            *response = page(items, None);
        }
        Resource::ReviewRequests => {
            *response = json!({"id":SUMMARY, "reviewRequests":store["reviewRequests"]});
        }
        Resource::Summary => {
            for key in ["assignees", "labels", "milestone"] {
                response[key] = store[key].clone();
            }
            // The summary never names a team.
            let mut requests = store["reviewRequests"].clone();
            for row in requests["nodes"].as_array_mut().into_iter().flatten() {
                if row["requestedReviewer"]["__typename"] == "Team" {
                    row["requestedReviewer"] = json!({"__typename":"Team"});
                }
            }
            response["reviewRequests"] = requests;
            response["viewerCanAssign"] = can_edit.into();
            response["viewerCanLabel"] = can_edit.into();
            response["timelineCommits"] = json!({"filteredCount":3});
            response["timelineRefChanges"] = json!({"filteredCount":2});
            response["timelineComments"] = json!({"filteredCount":6});
            response["closingIssuesReferences"] = page(
                vec![
                    json!({"id":"issue-31","number":31,"title":"Branch names vanish offline","state":"OPEN",
                        "url":"https://github.com/octo-labs/workbench/issues/31"}),
                    json!({"id":"issue-27","number":27,"title":"Keep the last snapshot","state":"CLOSED",
                        "url":"https://github.com/octo-labs/workbench/issues/27"}),
                ],
                None,
            );
        }
        _ => {}
    }
    Ok(())
}

/// A force push and a base change for the timeline.
pub(super) fn ref_changes() -> [Value; 2] {
    [
        json!({"id":"base-change","__typename":"BaseRefChangedEvent","body":"","createdAt":819_121_500.0,
            "author":actor("fixture-contributor"),"before":"develop","after":"main"}),
        json!({"id":"force-push","__typename":"HeadRefForcePushedEvent","body":"","createdAt":819_121_600.0,
            "author":actor("fixture-contributor"),
            "before":"0d4c1f2e9b7a","after":"4f2c9d7be1a3"}),
    ]
}
