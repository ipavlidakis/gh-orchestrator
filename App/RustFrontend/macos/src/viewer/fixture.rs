use super::{
    Windows, complete, handle, native, route,
    state::{Read, Resource},
    update,
};
use gh_rust_frontend::viewer::Section;
use gpui::App;
use serde_json::{Value, json};
use std::time::Duration;

thread_local! {
    static REVISED: std::cell::Cell<bool> = const { std::cell::Cell::new(false) };
}

pub(in crate::viewer) fn record(kind: &str, value: &str) {
    eprintln!("viewer {kind} {value}");
}

pub(crate) fn command(line: &str, cx: &mut App) -> bool {
    if super::review_fixture::command(line, cx) {
        return true;
    }
    if line == "viewer-preference-in-app" {
        crate::dispatch(
            gh_rust_frontend::frontend::Event::ChangeSettings(
                gh_rust_frontend::settings::SettingsChange::OpenDestination(
                    gh_rust_frontend::settings::OpenDestination::InApp,
                ),
            ),
            cx,
        );
        return true;
    }
    if let Some(url) = line.strip_prefix("viewer-open ") {
        route(url, cx);
        return true;
    }
    let ids: Vec<_> = cx
        .global::<Windows>()
        .entries
        .values()
        .map(|entry| entry.id)
        .collect();
    if let Some(query) = line.strip_prefix("viewer-search ") {
        with_last(&ids, cx, |id, _| {
            native::fixture_footer(id, true, Some(query))
        });
        return true;
    }
    if let Some(extension) = line.strip_prefix("viewer-extension ") {
        with_last(&ids, cx, |id, _| {
            native::fixture_footer(id, false, Some(extension))
        });
        return true;
    }
    if let Some((x, y)) = line
        .strip_prefix("viewer-click ")
        .and_then(|point| point.split_once(' '))
        && let (Ok(x), Ok(y)) = (x.parse::<f64>(), y.parse::<f64>())
    {
        with_last(&ids, cx, |id, cx| {
            if let Some(window) = handle(id, cx) {
                window
                    .update(cx, |_, window, _| native::fixture_click(window, x, y))
                    .ok();
            }
        });
        return true;
    }
    match line {
        "viewer-scroll-end" => with_last(&ids, cx, |id, _| native::fixture_scroll_end(id)),
        "viewer-arm-footer-menu" => {
            with_last(&ids, cx, |id, _| native::fixture_arm_footer_menu(id))
        }
        "viewer-clear-search" => {
            with_last(&ids, cx, |id, _| native::fixture_footer(id, true, None))
        }
        "viewer-all-extensions" => {
            with_last(&ids, cx, |id, _| native::fixture_footer(id, false, None))
        }
        "viewer-rotate-head" => with_last(&ids, cx, |id, cx| {
            REVISED.set(true);
            record("fixture", "head changed");
            update(id, cx, |view| view.state.refresh());
        }),
        "viewer-space" => with_last(&ids, cx, |id, cx| {
            if let Some(window) = handle(id, cx) {
                window
                    .update(cx, |_, window, _| native::fixture_space(window))
                    .ok();
            }
        }),
        "viewer-report" => {
            record("window-count", &ids.len().to_string());
            for id in ids {
                if let Some(handle) = handle(id, cx) {
                    handle.update(cx, |viewer, window, _| {
                        eprintln!("viewer state id={id} section={:?} file={:?} comment={:?} rev={} activity={} checks={} files={} errors={:?} renderer={:?}",
                            viewer.state.section, viewer.state.selected.as_ref().map(|selection| &selection.path),
                            viewer.state.comment_focus, viewer.state.file_document,
                            viewer.state.activity.rows.len(), viewer.state.checks.rows.rows.len(), viewer.state.files.rows.len(),
                            viewer.state.errors, viewer.state.renderer_error);
                        if viewer.state.section == Section::Files {
                            eprintln!("viewer sidebar visible={:?} matched={} viewed={}",
                                viewer.sidebar.visible_file, viewer.sidebar.paths.len(), viewer.sidebar.viewed);
                        }
                        native::fixture_report(window);
                    }).ok();
                }
            }
        }
        "viewer-refresh" => with_last(&ids, cx, |id, cx| {
            update(id, cx, |view| view.state.refresh())
        }),
        "viewer-conversation" => with_last(&ids, cx, |id, cx| {
            update(id, cx, |view| {
                view.state.select_section(Section::Conversation)
            })
        }),
        "viewer-failed-job" => with_last(&ids, cx, super::actions::open_fixture_job),
        "viewer-capture" => with_last(&ids, cx, |id, cx| {
            let Some(directory) = std::env::var_os("GHO_FRONTEND_FIXTURE_DIRECTORY") else {
                return;
            };
            let Some(view) = handle(id, cx) else { return };
            let path = std::path::PathBuf::from(directory).join("viewer-checks.png");
            let _ = view.update(cx, |_, window, _| {
                crate::fixture::capture_window(window, path)
            });
        }),
        "viewer-checks" => with_last(&ids, cx, |id, cx| {
            update(id, cx, |view| view.state.select_section(Section::Checks))
        }),
        "viewer-files" => with_last(&ids, cx, |id, cx| {
            update(id, cx, |view| view.state.select_section(Section::Files))
        }),
        "viewer-close" => with_last(&ids, cx, |id, cx| {
            if let Some(handle) = handle(id, cx) {
                handle
                    .update(cx, |_, window, _| native::fixture_close(window))
                    .ok();
            }
        }),
        _ => return false,
    }
    true
}

fn with_last(ids: &[u64], cx: &mut App, use_id: impl FnOnce(u64, &mut App)) {
    if let Some(id) = ids.iter().max() {
        use_id(*id, cx);
    }
}

pub(super) fn submit(id: u64, read: Read, cx: &mut App) {
    eprintln!(
        "viewer read id={id} resource={:?} after={:?} offset={}",
        read.resource, read.after, read.offset
    );
    let mut response = response(&read);
    if std::env::var_os("GHO_FRONTEND_VIEWER_SCROLL_FIXTURE").is_some() {
        match read.resource {
            Resource::Summary => response["changedFiles"] = json!(73),
            Resource::Files => {
                response["changedFiles"] = json!(73);
                if read.after.is_some()
                    && let Some(nodes) = response["files"]["nodes"].as_array_mut()
                {
                    nodes.extend((1..=70).map(|index| {
                        file(
                            &format!("Zoo/Reading/Fixture-{index:02}.swift"),
                            0,
                            0,
                            "VIEWED",
                        )
                    }));
                }
            }
            _ => {}
        }
    }
    if REVISED.get() {
        match read.resource {
            Resource::Summary | Resource::Files | Resource::Checks => {
                response["headRefOid"] = json!("d7eaebdb9ec839e6afc56afe438b07cdc41350a5");
                if read.resource == Resource::Checks {
                    response["actionsReference"]["head"] = response["headRefOid"].clone();
                }
            }
            Resource::FileThreads => response = page(Vec::new(), None),
            _ => {}
        }
    }
    cx.spawn(async move |cx| {
        cx.background_executor()
            .timer(Duration::from_millis(if read.after.is_some() {
                220
            } else {
                75
            }))
            .await;
        cx.update(|cx| complete(id, read, Ok(response), cx));
    })
    .detach();
}

pub(super) fn actions(window: u64, request: super::actions::Request, cx: &mut App) {
    let wire = request.wire();
    let target = &wire["read"]["_0"]["actionsFeature"]["_0"]["details"]["target"];
    let job = target["job"]["id"].as_u64();
    let payload = json!({
        "_0":{"address":{"owner":"octo-labs","repository":"workbench","number":42}},
        "_1":{"runID":918,"runAttempt":if job.is_some() {3} else {2},"runStatus":"completed","runConclusion":"failure",
            "jobID":job,"jobAttempt":job.map(|_| 2),"jobStatus":"completed","jobConclusion":"failure",
            "jobSummary":job.map(|_| json!({"name":"Integration tests","startedAt":819124500.0,
                "completedAt":819124545.0,"failedStep":"Run integration tests"}))}
    });
    eprintln!("viewer Action details target {target}");
    super::actions::complete(window, &request, Ok(payload), cx);
}

fn page(nodes: Vec<Value>, after: Option<&str>) -> Value {
    json!({"nodes":nodes, "pageInfo":{"hasNextPage":after.is_some(),"endCursor":after}})
}

fn comment(id: &str, fragment: &str, body: &str, author: &str, time: f64) -> Value {
    json!({"id":id,"kind":"IssueComment", "createdAt":time,"body":body,
        "bodyHTML":format!("<p>{body}</p>"),"author":{"login":author,"url":format!("https://github.com/{author}")},
        "url":format!("https://github.com/octo-labs/workbench/pull/42#{fragment}")})
}

pub(super) fn response(read: &Read) -> Value {
    let first = read.after.is_none();
    match &read.resource {
        Resource::Summary => json!({
            "id":"PR_viewer_fixture","title":"Cache branch metadata for offline review",
            "author":{"login":"fixture-maintainer","url":"https://github.com/fixture-maintainer"},
            "createdAt":818_956_800.0,"body":"Keep branch metadata available during reconnect.",
            "bodyHTML":"<p>Keep branch metadata available during reconnect so opening a pull request stays responsive.</p><h3>What changed</h3><ul><li>Cache branch display names with the current head.</li><li>Keep the last successful snapshot during a transient read failure.</li></ul>",
            "headRefName":"cache-branch-metadata","baseRefName":"main","state":"OPEN","isDraft":false,"locked":false,"viewerDidAuthor":false,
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
                json!({"id":"review-7","kind":"PullRequestReview","body":"The offline path looks good. One question about the cache key.",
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

fn file(path: &str, additions: u32, deletions: u32, viewed: &str) -> Value {
    json!({"path":path, "additions":additions, "deletions":deletions, "changeType":"MODIFIED","viewerViewedState":viewed})
}

fn base64(bytes: &[u8]) -> String {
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
