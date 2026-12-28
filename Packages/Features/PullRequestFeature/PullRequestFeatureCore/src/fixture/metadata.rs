//! Synthetic people, labels, milestones and projects.
use super::page;
use crate::picker::Source;
use crate::state::{Read, Resource};
use serde_json::{Value, json};

pub(super) fn response(read: &Read) -> Value {
    let Resource::Choices(source, query) = &read.resource else {
        return if read.resource == Resource::ProjectItems {
            page(vec![project_item("roadmap", Some("progress"))], None)
        } else {
            json!({"id":"PR_viewer_fixture","reviewRequests":page(vec![
                json!({"id":"request-1","requestedReviewer":{"__typename":"User","id":"U_fixture-pending","login":"fixture-pending"}}),
                json!({"id":"request-2","asCodeOwner":true,"requestedReviewer":{"__typename":"Team","id":"T_platform","name":"Platform","slug":"platform"}}),
            ],None)})
        };
    };
    let rows = match source {
        Source::Users => people(),
        Source::Teams => [("T_platform", "Platform"), ("T_docs", "Documentation")]
            .map(|(id, name)| json!({"id":id,"name":name,"slug":name.to_lowercase()}))
            .to_vec(),
        Source::Labels => labels(),
        Source::Milestones => milestones(),
        Source::RepositoryProjects => vec![project("roadmap", "Roadmap")],
        Source::OwnerProjects => vec![
            project("roadmap", "Roadmap"),
            project("release", "Release 2.0"),
            project("quality", "Quality"),
        ],
    };
    let query = query.to_lowercase();
    let found = rows.into_iter().filter(|row| {
        ["login", "name", "title"]
            .iter()
            .filter_map(|key| row[*key].as_str())
            .any(|text| text.to_lowercase().contains(&query))
    });
    page(found.collect(), None)
}

fn people() -> Vec<Value> {
    [
        ("fixture-reviewer", "Robin Reviewer"),
        ("fixture-designer", "Dana Designer"),
        ("fixture-triager", ""),
        ("fixture-contributor", "Casey Contributor"),
        ("fixture-maintainer", "Morgan Maintainer"),
        ("fixture-release-engineer", "Remy Release"),
        ("fixture-docs", "Dev Docs"),
    ]
    .map(|(login, name)| person(login, name))
    .to_vec()
}

fn person(login: &str, name: &str) -> Value {
    json!({"id":format!("U_{login}"),"login":login,"name":name,
        "avatarUrl":format!("https://avatars.githubusercontent.com/{login}?s=56")})
}

pub fn assignees() -> Vec<Value> {
    vec![person("fixture-maintainer", "Morgan Maintainer")]
}

pub fn labels() -> Vec<Value> {
    [
        ("offline", "0e8a16", "Works without a connection"),
        ("performance", "fbca04", "Speed and memory"),
        ("bug", "d73a4a", "Something isn't working"),
        ("documentation", "0075ca", ""),
        ("good first issue", "7057ff", "Good for newcomers"),
    ]
    .map(|(name, color, detail)| {
        json!({"id":format!("L_{name}"),"name":name,"color":color,"description":detail})
    })
    .to_vec()
}

pub fn milestones() -> Vec<Value> {
    [
        ("Offline support", 62.5),
        ("Reconnect", 20.),
        ("Backlog", 0.),
    ]
    .iter()
    .enumerate()
    .map(|(index, (title, progress))| {
        json!({"id":format!("M_{index}"),"number":index + 1,"title":title,
            "url":format!("https://github.com/octo-labs/workbench/milestone/{}", index + 1),
            "dueOn":819_900_000.0,"progressPercentage":progress})
    })
    .collect()
}

fn project(id: &str, title: &str) -> Value {
    json!({"id":format!("P_{id}"),"title":title,"url":format!("https://github.com/orgs/octo-labs/projects/{id}"),
        "closed":false,"viewerCanUpdate":true})
}

/// This pull request in one project. `status` is an option ID.
pub fn project_item(id: &str, status: Option<&str>) -> Value {
    let title = match id {
        "roadmap" => "Roadmap",
        "release" => "Release 2.0",
        _ => "Quality",
    };
    let mut project = project(id, title);
    let option = |id: &str, name: &str, color: &str| json!({"id":id,"name":name,"color":color,"description":""});
    project["field"] = json!({"id":format!("F_{id}"),"options":[
        option("todo", "Todo", "GRAY"),
        option("progress", "In progress", "YELLOW"),
        option("review", "In review", "BLUE"),
        option("done", "Done", "GREEN"),
    ]});
    json!({"id":format!("I_{id}"),"isArchived":false,"project":project,
        "fieldValueByName":status.map(|option| json!({"optionId":option}))})
}
