//! Synthetic review data: permissions, badges and diffs long enough to scroll.

use super::state::{Read, Resource};
use pull_request_feature_core::fixture::{base64, file, page};
use serde_json::{Value, json};
use std::cell::RefCell;

const VARIABLE: &str = "GHO_FRONTEND_VIEWER_REVIEW_FIXTURE";
const VIEWER: &str = "fixture-maintainer";
const SUMMARY: &str = "PR_viewer_fixture";

thread_local! {
    static STATUS: RefCell<Value> = const { RefCell::new(Value::Null) };
    static TEXTS: RefCell<Vec<Value>> = const { RefCell::new(Vec::new()) };
    static REQUESTS: RefCell<Vec<String>> = const { RefCell::new(Vec::new()) };
}

/// Later reads report the lifecycle state or text that a confirmed write left behind.
pub(super) fn keep(receipt: &Value) {
    if receipt["isDraft"].is_boolean() {
        STATUS.set(receipt.clone());
    } else if let Some(requests) = receipt["reviewRequests"]["nodes"].as_array() {
        REQUESTS.set(
            requests
                .iter()
                .filter_map(|request| request["requestedReviewer"]["login"].as_str())
                .map(str::to_owned)
                .collect(),
        );
    } else if receipt["bodyHTML"].is_string() {
        TEXTS.with_borrow_mut(|texts| texts.push(receipt.clone()));
    }
}

/// The receipt for one task change. The fixture text before each task is ASCII.
pub(super) fn edited(fields: &Value) -> Value {
    let mut body = fields["expectedBody"]
        .as_str()
        .or(fields["body"].as_str())
        .unwrap_or_default()
        .to_owned();
    if let Some(offset) = fields["offset"].as_u64() {
        let mark = if fields["checked"] == true { "x" } else { " " };
        let offset = usize::try_from(offset).unwrap_or_default();
        body.replace_range(offset..=offset, mark);
    }
    json!({"id":fields["_0"]["id"].as_str().unwrap_or(SUMMARY), "body":body, "bodyHTML":html(&body),
        "createdAt":819_122_000.0, "lastEditedAt":819_126_000.0,
        "url":"https://github.com/octo-labs/workbench/pull/42"})
}

/// The receipt for a title change or for new review requests.
pub(super) fn metadata(tag: &str, fields: &Value) -> Value {
    if tag == "updateText" {
        let body = fields["body"].as_str().unwrap_or_default();
        return json!({"id":SUMMARY, "title":fields["title"], "body":body, "bodyHTML":html(body)});
    }
    let mut logins = REQUESTS.with_borrow(Clone::clone);
    let added = fields["userIDs"].as_array().into_iter().flatten();
    logins.extend(added.filter_map(|id| Some(id.as_str()?.strip_prefix("U_")?.to_owned())));
    json!({"id":SUMMARY, "reviewRequests":requests(&logins)})
}

fn requests(logins: &[String]) -> Value {
    let mut nodes = vec![json!({"id":"request-team", "requestedReviewer":{"__typename":"Team"}})];
    nodes.extend(logins.iter().map(|login| {
        let mut reviewer = actor(login);
        reviewer["__typename"] = "User".into();
        reviewer["id"] = format!("U_{login}").into();
        json!({"id":format!("request-{login}"), "requestedReviewer":reviewer})
    }));
    page(nodes, None)
}

/// Renders the paragraphs and task lists that this fixture uses.
fn html(body: &str) -> String {
    let mut out = String::new();
    for block in body.split("\n\n") {
        if block.starts_with("- [") {
            out.push_str("<ul class=\"contains-task-list\">");
            for line in block.lines() {
                let checked = if line.starts_with("- [x]") {
                    " checked"
                } else {
                    ""
                };
                out.push_str(&format!("<li class=\"task-list-item\"><input type=\"checkbox\" disabled{checked}> {}</li>", &line[6..]));
            }
            out.push_str("</ul>");
        } else {
            out.push_str(&format!("<p>{block}</p>"));
        }
    }
    out
}

fn text(row: &mut Value) {
    TEXTS.with_borrow(|texts| {
        if let Some(text) = texts.iter().rev().find(|text| text["id"] == row["id"]) {
            for key in ["title", "body", "bodyHTML"] {
                if !text[key].is_null() {
                    row[key] = text[key].clone();
                }
            }
            row["lastEditedAt"] = text["lastEditedAt"].clone();
        }
    });
}

/// `GHO_FRONTEND_VIEWER_REVIEW_FIXTURE` names a comma-separated set of
/// `own`, `draft`, `merged` and `read-only`. Any value selects the long review data.
pub(super) fn apply(read: &Read, response: &mut Value) {
    let Ok(variant) = std::env::var(VARIABLE) else {
        return;
    };
    let has = |name| variant.split(',').any(|part| part == name);
    match read.resource {
        Resource::Summary => {
            let author = if has("own") {
                VIEWER
            } else {
                "fixture-contributor"
            };
            response["author"] = actor(author);
            response["viewerDidAuthor"] = has("own").into();
            response["viewerCanUpdate"] = (!has("read-only")).into();
            response["repository"] =
                json!({"viewerPermission":if has("read-only") { "READ" } else { "WRITE" }});
            response["isDraft"] = has("draft").into();
            response["commits"] = json!({"totalCount":3});
            REQUESTS.with_borrow_mut(|logins| {
                if logins.is_empty() {
                    logins.push("fixture-designer".into());
                }
                response["reviewRequests"] = requests(logins);
            });
            if has("merged") {
                response["state"] = "MERGED".into();
            }
            response["viewerCanClose"] = (!has("read-only")).into();
            response["viewerCanReopen"] = (!has("read-only")).into();
            response["participants"] = json!({"totalCount":3, "nodes":[
                actor(VIEWER), actor("fixture-contributor"), actor("fixture-reviewer")]});
            let body = "Keep branch metadata available during reconnect so opening a pull request stays responsive.\n\n- [x] Cache branch display names with the current head\n- [ ] Keep the last snapshot during a failed read\n- [ ] Add a cold start test";
            response["body"] = body.into();
            response["bodyHTML"] = html(body).into();
            STATUS.with_borrow(|status| {
                for key in ["state", "isDraft", "isArchived", "locked"] {
                    if !status[key].is_null() {
                        response[key] = status[key].clone();
                    }
                }
            });
            text(response);
            response["changedFiles"] = json!(4);
            response["additions"] = json!(124);
            response["deletions"] = json!(78);
        }
        Resource::Files if read.after.is_some() => response["changedFiles"] = json!(4),
        Resource::Files => {
            response["changedFiles"] = json!(4);
            response["files"]["nodes"] = json!([
                file("Sources/Branches.swift", 40, 30, "UNVIEWED"),
                file("Sources/SnapshotCache.swift", 24, 18, "UNVIEWED"),
                file(
                    "Tests/BranchCache/Fixtures/BranchCacheTests.swift",
                    58,
                    30,
                    "VIEWED"
                ),
            ]);
        }
        Resource::Activity if read.after.is_none() => {
            let mut own = comment(
                "issue-own",
                "I will add a test for the cold start.",
                VIEWER,
                "MEMBER",
                819_124_000.0,
            );
            own["__typename"] = "IssueComment".into();
            let checklist =
                "Checks passed on the release build.\n\n- [x] Unit tests\n- [ ] Offline regression";
            let mut bot = comment(
                "issue-bot",
                checklist,
                "workbench-checks",
                "NONE",
                819_122_000.0,
            );
            bot["__typename"] = "IssueComment".into();
            bot["bodyHTML"] = html(checklist).into();
            bot["viewerCanUpdate"] = (!has("read-only")).into();
            bot["author"]["url"] = "https://github.com/apps/workbench-checks".into();
            bot["reactionGroups"] = json!([{"content":"THUMBS_UP","viewerHasReacted":false,"reactors":{"totalCount":2}}]);
            if let Some(nodes) = response["nodes"].as_array_mut() {
                nodes.insert(1, own);
                nodes.insert(0, bot);
                nodes.insert(
                    0,
                    commit("4f2c9d7be1", "Cache branch display names", 819_121_000.0),
                );
                nodes.insert(
                    0,
                    commit(
                        "a81e07c35d",
                        "Store the head revision with each snapshot",
                        819_120_000.0,
                    ),
                );
            }
        }
        Resource::Activity => {
            if let Some(nodes) = response["nodes"].as_array_mut() {
                nodes.push(
                    json!({"id":"reopened","__typename":"ReopenedEvent","body":"",
                    "createdAt":819_125_700.0,"author":actor("fixture-contributor")}),
                );
                nodes.push(commit(
                    "c03b5518fa",
                    "Keep the last snapshot after a failed read",
                    819_125_800.0,
                ));
                if has("merged") {
                    nodes.push(json!({"id":"merged","__typename":"MergedEvent","body":"",
                        "createdAt":819_126_400.0,"author":actor(VIEWER)}));
                }
                nodes.push(
                    json!({"id":"review-approved","__typename":"PullRequestReview","body":"",
                    "createdAt":819_126_000.0,"state":"APPROVED","author":actor("fixture-reviewer"),
                    "url":"https://github.com/octo-labs/workbench/pull/42#pullrequestreview-9"}),
                );
            }
        }
        Resource::FileThreads if read.after.is_none() => {
            *response = page(
                vec![
                    thread(
                        "thread-3",
                        12,
                        vec![
                            comment(
                                "thread-root",
                                "Can we keep the branch name in the cached snapshot? `revision` alone is **not** enough offline.",
                                "fixture-reviewer",
                                "CONTRIBUTOR",
                                819_124_500.0,
                            ),
                            comment(
                                "thread-own-reply",
                                "Yes. The snapshot now stores it alongside the revision.",
                                VIEWER,
                                "MEMBER",
                                819_124_800.0,
                            ),
                        ],
                    ),
                    thread(
                        "thread-own",
                        30,
                        vec![comment(
                            "thread-own-root",
                            "This lookup can use the cached value.",
                            VIEWER,
                            "MEMBER",
                            819_125_000.0,
                        )],
                    ),
                ],
                None,
            );
        }
        Resource::Patch => {
            let patches = json!([
                {"filename":"Sources/Branches.swift","sha":"file-1","patch":patch("branch", 10, 3)},
                {"filename":"Sources/SnapshotCache.swift","sha":"file-4","patch":patch("cache", 6, 3)},
                {"filename":"Tests/BranchCache/Fixtures/BranchCacheTests.swift","sha":"file-2","patch":patch("test", 10, 3)},
                {"filename":"README.md","sha":"file-3","patch":"@@ -1,2 +1,4 @@\n # Workbench\n \n+Branch metadata is available offline.\n+"}
            ]);
            response["bytes"] = base64(patches.to_string().as_bytes()).into();
        }
        _ => {}
    }
    if read.resource == Resource::Activity
        && let Some(nodes) = response["nodes"].as_array_mut()
    {
        nodes.iter_mut().for_each(text);
    }
    add_avatars(response);
}

fn add_avatars(value: &mut Value) {
    match value {
        Value::Array(values) => values.iter_mut().for_each(add_avatars),
        Value::Object(fields) => {
            for (key, value) in fields {
                if key == "author"
                    && let Some(login) = value["login"].as_str().map(str::to_owned)
                {
                    value["avatarUrl"] = actor(&login)["avatarUrl"].clone();
                }
                add_avatars(value);
            }
        }
        _ => {}
    }
}

fn commit(oid: &str, message: &str, time: f64) -> Value {
    json!({"id":oid, "__typename":"PullRequestCommit", "body":message, "createdAt":time,
        "author":actor("fixture-contributor"),
        "url":format!("https://github.com/octo-labs/workbench/commit/{oid}")})
}

fn actor(login: &str) -> Value {
    json!({"login":login, "url":format!("https://github.com/{login}"),
        "avatarUrl":format!("https://avatars.githubusercontent.com/{login}?s=56")})
}

fn comment(id: &str, body: &str, author: &str, association: &str, time: f64) -> Value {
    let own = author == VIEWER;
    json!({"id":id, "createdAt":time, "body":body, "bodyHTML":format!("<p>{body}</p>"),
        "author":actor(author), "authorAssociation":association,
        "viewerDidAuthor":own, "viewerCanDelete":own,
        "url":format!("https://github.com/octo-labs/workbench/pull/42#discussion_{id}")})
}

fn thread(id: &str, line: u32, comments: Vec<Value>) -> Value {
    json!({"id":id, "path":"Sources/Branches.swift", "line":line, "diffSide":"RIGHT",
        "isResolved":false, "isOutdated":false, "viewerCanReply":true,
        "viewerCanResolve":true, "viewerCanUnresolve":true, "comments":page(comments, None)})
}

/// One hunk of functions. Each one replaces `changed` lines and adds one more.
fn patch(name: &str, functions: usize, changed: usize) -> String {
    let mut lines = Vec::new();
    for index in 1..=functions {
        lines.push(format!(
            " func {name}{index}(in snapshot: Snapshot) -> String {{"
        ));
        for step in 1..=changed {
            lines.push(format!("-    let value{step} = load(\"{name}-{step}\")"));
        }
        for step in 1..=changed {
            lines.push(format!(
                "+    let value{step} = snapshot.cached(\"{name}-{step}\")"
            ));
        }
        lines.push("+    snapshot.touch()".into());
        lines.push("     return value1".into());
        lines.push(" }".into());
        lines.push(" ".into());
    }
    let old = functions * (4 + changed);
    format!(
        "@@ -1,{old} +1,{} @@\n{}",
        old + functions,
        lines.join("\n")
    )
}
