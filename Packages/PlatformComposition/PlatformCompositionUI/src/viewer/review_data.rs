//! Synthetic review data: permissions, badges and diffs long enough to scroll.

use super::state::{Read, Resource};
use pull_request_feature_core::fixture::{base64, file, page};
use serde_json::{Value, json};

const VARIABLE: &str = "GHO_FRONTEND_VIEWER_REVIEW_FIXTURE";
const VIEWER: &str = "fixture-maintainer";

thread_local! {
    static DRAFT: std::cell::Cell<Option<bool>> = const { std::cell::Cell::new(None) };
}

/// Later reads report the draft state that a confirmed write left behind.
pub(super) fn set_draft(draft: bool) {
    DRAFT.set(Some(draft));
}

/// `GHO_FRONTEND_VIEWER_REVIEW_FIXTURE` names a comma-separated set of
/// `own`, `draft` and `read-only`. Any value selects the long review data.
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
            response["isDraft"] = DRAFT.get().unwrap_or(has("draft")).into();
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
            if let Some(nodes) = response["nodes"].as_array_mut() {
                nodes.insert(1, own);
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
