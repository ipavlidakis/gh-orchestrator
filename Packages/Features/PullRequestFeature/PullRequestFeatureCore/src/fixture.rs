use crate::state::{Read, Resource};
use serde_json::{Value, json};

pub fn page(nodes: Vec<Value>, after: Option<&str>) -> Value {
    json!({"nodes":nodes, "pageInfo":{"hasNextPage":after.is_some(),"endCursor":after}})
}

fn comment(id: &str, fragment: &str, body: &str, author: &str, time: f64) -> Value {
    json!({"id":id,"__typename":"IssueComment", "createdAt":time,"body":body,
        "bodyHTML":format!("<p>{body}</p>"),"author":{"login":author,"url":format!("https://github.com/{author}")},
        "url":format!("https://github.com/octo-labs/workbench/pull/42#{fragment}")})
}

pub fn response(read: &Read) -> Value {
    let first = read.after.is_none();
    match &read.resource {
        Resource::Summary => json!({
            "id":"PR_viewer_fixture","title":"Cache branch metadata for offline review",
            "author":{"login":"fixture-maintainer","url":"https://github.com/fixture-maintainer"},
            "createdAt":818_956_800.0,"body":"Keep branch metadata available during reconnect.",
            "bodyHTML":"<p>Keep branch metadata available during reconnect so opening a pull request stays responsive.</p><h3>What changed</h3><ul><li>Cache branch display names with the current head.</li><li>Keep the last successful snapshot during a transient read failure.</li></ul>",
            "headRefName":"cache-branch-metadata","baseRefName":"main","state":"OPEN","isDraft":false,"isArchived":false,"locked":false,"viewerDidAuthor":false,
            "headRefOid":"bf309f3947283f8f6aae0bc44df1df7da863b36a","baseRefOid":"a733d5f569bdd7c4c56f6e1d3832004939162916",
            "additions":32,"deletions":8,"changedFiles":3,"mergeable":"MERGEABLE","reviewDecision":"REVIEW_REQUIRED",
            "reviewRequests":page(vec![
                json!({"id":"request-1","requestedReviewer":{"login":"fixture-pending"}}),
                json!({"id":"request-2","requestedReviewer":{"__typename":"Team"}}),
            ],None)
        }),
        Resource::Activity if first => page(
            vec![
                comment(
                    "issue-1",
                    "issuecomment-1",
                    "I verified the cache survives a transient reconnect.",
                    "fixture-reviewer",
                    819_123_500.0,
                ),
                json!({"id":"review-7","__typename":"PullRequestReview","body":"The offline path looks good. One question about the cache key.",
                "bodyHTML":"<p>The offline path looks good. One question about the cache key.</p>","createdAt":819_124_500.0,
                "url":"https://github.com/octo-labs/workbench/pull/42#pullrequestreview-7",
                "state":"COMMENTED","author":{"login":"fixture-reviewer"}}),
            ],
            Some("activity-2"),
        ),
        Resource::Activity => page(
            vec![comment(
                "issue-99",
                "issuecomment-99",
                "This comment arrived on a later activity page.",
                "fixture-maintainer",
                819_125_500.0,
            )],
            None,
        ),
        Resource::Threads | Resource::FileThreads => page(
            vec![json!({
                "id":"thread-3","path":"Sources/Branches.swift","line":2,"diffSide":"RIGHT","isResolved":false,"isOutdated":false,
                "viewerCanReply":true,"viewerCanResolve":true,"viewerCanUnresolve":true,
                "comments":page(vec![{
                    let mut row = comment("thread-root","discussion_r3","Can we keep the branch name in the cached snapshot?", "fixture-reviewer",819_124_500.0);
                    row["pullRequestReview"] = json!({"id":"review-7"});
                    row
                }], Some("reply-2"))
            })],
            None,
        ),
        Resource::Replies(_) | Resource::FileReplies(_) if first => page(
            vec![comment(
                "thread-root",
                "discussion_r3",
                "Can we keep the branch name in the cached snapshot?",
                "fixture-reviewer",
                819_124_500.0,
            )],
            Some("reply-2"),
        ),
        Resource::Replies(_) | Resource::FileReplies(_) => page(
            vec![comment(
                "thread-reply",
                "discussion_r9",
                "Yes. The snapshot now stores it alongside the revision.",
                "fixture-maintainer",
                819_124_800.0,
            )],
            None,
        ),
        Resource::Reviewers(query) => {
            let people = [
                ("fixture-reviewer", "Robin Reviewer"),
                ("fixture-designer", "Dana Designer"),
                ("fixture-triager", ""),
                ("fixture-contributor", "Casey Contributor"),
                ("fixture-release-engineer", "Remy Release"),
                ("fixture-docs", "Dev Docs"),
            ];
            let found = people
                .iter()
                .filter(|(login, name)| {
                    login.contains(query.as_str()) || name.to_lowercase().contains(query.as_str())
                })
                .map(|(login, name)| {
                    json!({"id":format!("U_{login}"),"login":login,"name":name,
                        "avatarUrl":format!("https://avatars.githubusercontent.com/{login}?s=56")})
                });
            page(found.collect(), None)
        }
        Resource::Checks => {
            let entries = if first {
                vec![
                    json!({"id":"unit","name":"macOS · unit tests","status":"COMPLETED","conclusion":"FAILURE",
                    "detailsUrl":"https://github.com/octo-labs/workbench/actions/runs/918/attempts/2#step:4:21",
                    "checkSuite":{"app":{"slug":"github-actions"}}}),
                    json!({"id":"compile","name":"Compile arm64","status":"COMPLETED","conclusion":"SUCCESS"}),
                    json!({"id":"integration","name":"Integration tests","status":"COMPLETED","conclusion":"FAILURE",
                        "detailsUrl":"https://github.com/octo-labs/workbench/actions/runs/918/attempts/2/job/49?view=%2f#step:4:21",
                        "checkSuite":{"app":{"slug":"github-actions"}}}),
                    json!({"id":"regression","name":"Offline regression tests","status":"IN_PROGRESS"}),
                    json!({"id":"intel","name":"Compile Intel","status":"QUEUED"}),
                ]
            } else {
                vec![
                    json!({"id":"notices","name":"Dependency notices","status":"COMPLETED","conclusion":"SUCCESS"}),
                ]
            };
            let head = "bf309f3947283f8f6aae0bc44df1df7da863b36a";
            let address = json!({"owner":"octo-labs","repository":"workbench","number":42});
            json!({"headRefOid":head,"rollupState":"FAILURE","checks":page(entries, first.then_some("checks-2")),
            "actionsReference":{
                "incarnation":"00000000-0000-0000-0000-000000000001",
                "generation":{"account":"00000000-0000-0000-0000-000000000002",
                    "configuration":"00000000-0000-0000-0000-000000000003","epoch":1},
                "scope":{"pullRequest":{"_0":address}}, "address":address, "head":head,
                "id":"00000000-0000-0000-0000-000000000004"
            }})
        }
        Resource::Files => {
            let entries = if first {
                vec![
                    file("Sources/Branches.swift", 18, 5, "UNVIEWED"),
                    file(
                        "Tests/BranchCache/Fixtures/BranchCacheTests.swift",
                        12,
                        3,
                        "VIEWED",
                    ),
                ]
            } else {
                vec![file("README.md", 2, 0, "UNVIEWED")]
            };
            json!({"id":"PR_viewer_fixture","headRefOid":"bf309f3947283f8f6aae0bc44df1df7da863b36a",
                "baseRefOid":"a733d5f569bdd7c4c56f6e1d3832004939162916","changedFiles":3,
                "files":page(entries, first.then_some("files-2"))})
        }
        Resource::Patch => {
            let patches = json!([
                {"filename":"Sources/Branches.swift","sha":"file-1","patch":"@@ -1,5 +1,8 @@\n struct BranchSnapshot {\n-    let oid: String\n+    let revision: String\n+    let branchName: String\n     let repository: String\n }\n+\n+// Branch names remain available during reconnect.\n "},
                {"filename":"Tests/BranchCache/Fixtures/BranchCacheTests.swift","sha":"file-2","patch":"@@ -1,2 +1,3 @@\n func testReconnect() {\n+    assert(snapshot.branchName == \"main\")\n }"},
                {"filename":"README.md","sha":"file-3","patch":"@@ -1,2 +1,4 @@\n # Workbench\n \n+Branch metadata is available offline.\n+"}
            ]);
            json!({"page":read.patch,"bytes":base64(patches.to_string().as_bytes())})
        }
    }
}

pub fn file(path: &str, additions: u32, deletions: u32, viewed: &str) -> Value {
    json!({"path":path, "additions":additions, "deletions":deletions, "changeType":"MODIFIED","viewerViewedState":viewed})
}

pub fn base64(bytes: &[u8]) -> String {
    const ALPHABET: &[u8] = b"ABCDEFGHIJKLMNOPQRSTUVWXYZabcdefghijklmnopqrstuvwxyz0123456789+/";
    let mut encoded = String::new();
    for group in bytes.chunks(3) {
        let first = group[0];
        let second = group.get(1).copied().unwrap_or_default();
        let third = group.get(2).copied().unwrap_or_default();
        encoded.push(ALPHABET[(first >> 2) as usize] as char);
        encoded.push(ALPHABET[((first & 3) << 4 | second >> 4) as usize] as char);
        encoded.push(if group.len() > 1 {
            ALPHABET[((second & 15) << 2 | third >> 6) as usize] as char
        } else {
            '='
        });
        encoded.push(if group.len() > 2 {
            ALPHABET[(third & 63) as usize] as char
        } else {
            '='
        });
    }
    encoded
}
