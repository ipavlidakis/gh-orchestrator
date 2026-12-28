//! Synthetic merge states and review threads for the Merge status and Comments sections.

use super::{Windows, handle, state::Read, state::Resource, update};
use gpui::App;
use platform_composition_core::viewer::Section;
use pull_request_feature_core::{
    fixture::page,
    review::{MergeAction, MergeMethod},
    state::CommentFilter,
};
use serde_json::{Value, json};
use std::cell::RefCell;

thread_local! {
    static VARIANT: RefCell<String> = const { RefCell::new(String::new()) };
    static MERGED: RefCell<Option<Value>> = const { RefCell::new(None) };
}

/// `viewer-merge-state <names>` selects a comma-separated set of `ready`, `blocked`,
/// `behind`, `conflicts`, `draft`, `merged`, `closed`, `unknown`, `admin`, `queue`,
/// `auto`, `auto-on`, `read-only`, `one-method`, `many-checks`, `no-checks`,
/// `pending-checks`, `more-checks`, `threads`, `no-threads`, `approved`, `changes` and
/// `no-reviews`, `long-path` and `partial` (both with `threads`), then reloads.
pub(super) fn command(line: &str, cx: &mut App) -> bool {
    let Some(id) = cx
        .global::<Windows>()
        .entries
        .values()
        .map(|entry| entry.id)
        .max()
    else {
        return false;
    };
    if let Some(variant) = line.strip_prefix("viewer-merge-state ") {
        VARIANT.set(variant.to_owned());
        MERGED.set(None);
        update(id, cx, |view| {
            for section in [Section::Conversation, view.state.section] {
                view.state.select_section(section);
                view.state.refresh();
            }
        });
        return true;
    }
    if let Some(name) = line.strip_prefix("viewer-comments-filter ") {
        update(id, cx, |view| {
            if let Some(filter) = CommentFilter::ALL
                .into_iter()
                .find(|filter| filter.title().eq_ignore_ascii_case(name))
            {
                view.comment_options.filter = filter;
            }
        });
        return true;
    }
    match line {
        "viewer-merge" | "viewer-comments" => update(id, cx, |view| {
            view.state.select_section(if line == "viewer-merge" {
                Section::Merge
            } else {
                Section::Comments
            });
        }),
        "viewer-merge-confirm" | "viewer-merge-bypass" | "viewer-merge-auto" => {
            update(id, cx, |view| {
                let action = if line == "viewer-merge-auto" {
                    MergeAction::EnableAutoMerge {}
                } else {
                    MergeAction::Merge {}
                };
                let bypass = line == "viewer-merge-bypass";
                match view
                    .state
                    .merge_request(action, MergeMethod::Squash, bypass)
                {
                    Some(request) => view.state.open_merge(request),
                    None => super::fixture::record("merge", "not permitted"),
                }
            });
        }
        "viewer-merge-report" => {
            if let Some(view) = handle(id, cx).and_then(|window| window.read(cx).ok()) {
                let state = &view.state;
                super::fixture::record(
                    "merge",
                    &format!(
                        "section={:?} status={:?} phase={:?} message={:?}",
                        state.section,
                        state.merge_status(),
                        state.writes.phase(),
                        state.writes.message
                    ),
                );
            }
        }
        _ => return false,
    }
    true
}

/// The state GitHub would report after the merge change in `fields`.
pub(super) fn receipt(fields: &Value) -> Value {
    let request = &fields["_0"];
    let action = &request["action"];
    let auto =
        (!action["enableAutoMerge"].is_null()).then(|| json!({"mergeMethod":request["method"]}));
    let state = if action["merge"].is_null() {
        "OPEN"
    } else {
        "MERGED"
    };
    json!({"id":"PR_viewer_fixture", "state":state, "autoMergeRequest":auto})
}

/// Later reads report a confirmed merge change.
pub(super) fn keep(operation: &str, receipt: &Value) {
    if operation == "merge" {
        MERGED.set(Some(receipt.clone()));
    }
}

pub(super) fn apply(read: &Read, response: &mut Value) {
    let variant = VARIANT.with_borrow(String::clone);
    let has = |name| variant.split(',').any(|part| part == name);
    match read.resource {
        Resource::Summary => {
            let read_only =
                has("read-only") || response["repository"]["viewerPermission"] == "READ";
            let methods = !has("one-method");
            response["repository"] = json!({
                "viewerPermission":if read_only { "READ" } else { "WRITE" },
                "mergeCommitAllowed":methods, "squashMergeAllowed":true,
                "rebaseMergeAllowed":methods, "autoMergeAllowed":has("auto") || has("auto-on"),
            });
            if response["isDraft"] != true {
                response["isDraft"] = has("draft").into();
            }
            for right in ["viewerCanUpdate", "viewerCanClose", "viewerCanReopen"] {
                response[right] = (!read_only).into();
            }
            let conflicts = has("conflicts");
            response["mergeable"] = if conflicts {
                "CONFLICTING"
            } else if has("unknown") {
                "UNKNOWN"
            } else {
                "MERGEABLE"
            }
            .into();
            response["mergeStateStatus"] = if conflicts {
                "DIRTY"
            } else if has("unknown") {
                "UNKNOWN"
            } else if response["isDraft"] == true {
                "DRAFT"
            } else if has("behind") {
                "BEHIND"
            } else if has("pending-checks") {
                "UNSTABLE"
            } else if has("ready") {
                "CLEAN"
            } else {
                "BLOCKED"
            }
            .into();
            response["isMergeQueueEnabled"] = has("queue").into();
            response["viewerCanMergeAsAdmin"] = has("admin").into();
            response["viewerCanEnableAutoMerge"] = has("auto").into();
            response["viewerCanDisableAutoMerge"] = (!read_only).into();
            if has("auto-on") {
                response["autoMergeRequest"] = json!({"mergeMethod":"SQUASH"});
            }
            if has("ready") {
                response["reviewDecision"] = "APPROVED".into();
            }
            if has("merged") || has("closed") {
                response["state"] = if has("merged") { "MERGED" } else { "CLOSED" }.into();
            }
            MERGED.with_borrow(|receipt| {
                if let Some(receipt) = receipt {
                    response["state"] = receipt["state"].clone();
                    response["autoMergeRequest"] = receipt["autoMergeRequest"].clone();
                }
            });
        }
        Resource::Checks if has("no-checks") => {
            response["checks"] = page(Vec::new(), None);
            response["rollupState"] = Value::Null;
        }
        Resource::Checks if has("pending-checks") => {
            let mut rows = checks(false);
            for row in &mut rows[5..] {
                row["status"] = "IN_PROGRESS".into();
                row["conclusion"] = Value::Null;
            }
            response["rollupState"] = "PENDING".into();
            response["checks"] = page(rows, None);
        }
        Resource::Checks if has("more-checks") => {
            response["rollupState"] = "FAILURE".into();
            response["checks"] = page(checks(false), Some("next"));
        }
        Resource::ReviewRequests if has("no-reviews") => {
            response["reviewRequests"] = page(Vec::new(), None);
        }
        Resource::Activity if has("no-reviews") || has("approved") || has("changes") => {
            let mut rows = Vec::new();
            for (name, state, login) in [
                ("approved", "APPROVED", "fixture-reviewer"),
                ("changes", "CHANGES_REQUESTED", "fixture-contributor"),
            ] {
                if has(name) {
                    rows.push(
                        json!({"id":format!("review-{name}"), "__typename":"PullRequestReview",
                        "body":"", "createdAt":819_124_500.0, "state":state,
                        "author":{"login":login}}),
                    );
                }
            }
            *response = page(rows, None);
        }
        Resource::Checks if read.after.is_none() && (has("ready") || has("many-checks")) => {
            let failing = !has("ready");
            response["rollupState"] = if failing { "FAILURE" } else { "SUCCESS" }.into();
            response["checks"] = page(checks(failing), None);
        }
        Resource::Threads | Resource::FileThreads if has("no-threads") => {
            *response = page(Vec::new(), None);
        }
        Resource::Threads if has("threads") && read.after.is_none() => {
            let mut rows = threads();
            if has("long-path") {
                rows[0]["path"] = "Sources/Persistence/BranchSnapshotCacheReconnectCompatibilityRegressionCoordinatorTests.swift".into();
            }
            *response = page(rows, has("partial").then_some("threads-2"));
        }
        // Every page has a next one, so the list stops at the eager page limit.
        Resource::Threads if has("partial") => {
            let next = format!("{}+", read.after.as_deref().unwrap_or_default());
            *response = page(Vec::new(), Some(&next));
        }
        _ => {}
    }
}

fn checks(failing: bool) -> Vec<Value> {
    let run = |job: u32| {
        json!(format!(
            "https://github.com/octo-labs/workbench/actions/runs/918/attempts/2/job/{job}"
        ))
    };
    let check = |job: u32, name: &str, status: &str, conclusion: Option<&str>| {
        json!({"id":format!("check-{job}"), "name":name, "status":status, "conclusion":conclusion,
            "detailsUrl":run(job), "checkSuite":{"app":{"slug":"github-actions"}}})
    };
    let mut rows = Vec::new();
    if failing {
        rows.push(check(
            41,
            "Bundle size / Compare (pull_request)",
            "COMPLETED",
            Some("FAILURE"),
        ));
        rows.push(check(
            42,
            "Integration tests / Offline snapshot (pull_request)",
            "COMPLETED",
            Some("FAILURE"),
        ));
        rows.push(json!({"id":"check-43","name":"Release approval","status":"EXPECTED"}));
    }
    for (job, name) in (50..).zip(["Preview build", "Localisation", "Nightly benchmarks"]) {
        rows.push(check(job, name, "COMPLETED", Some("SKIPPED")));
    }
    let passed = [
        "Unit tests",
        "Compile arm64",
        "Compile Intel",
        "Formatting",
        "Dependency notices",
        "Documentation",
    ];
    for (job, name) in (60..).zip(passed) {
        rows.push(check(job, name, "COMPLETED", Some("SUCCESS")));
    }
    rows
}

fn threads() -> Vec<Value> {
    let comment = |id: &str, body: &str, author: &str, time: f64| {
        json!({"id":id, "body":body, "createdAt":time, "viewerDidAuthor":author == "fixture-maintainer",
            "author":{"login":author, "url":format!("https://github.com/{author}"),
                "avatarUrl":format!("https://avatars.githubusercontent.com/{author}?s=56")},
            "url":format!("https://github.com/octo-labs/workbench/pull/42#discussion_r{}", time as u64 % 100_000)})
    };
    let thread = |id: &str,
                  path: &str,
                  line: Option<u32>,
                  resolved: bool,
                  outdated: bool,
                  comments: Vec<Value>| {
        json!({"id":id, "path":path, "line":line, "originalLine":8, "diffSide":"RIGHT",
            "isResolved":resolved, "isOutdated":outdated, "viewerCanReply":true,
            "viewerCanResolve":!resolved, "viewerCanUnresolve":resolved, "comments":page(comments, None)})
    };
    vec![
        thread(
            "thread-3",
            "Sources/Branches.swift",
            Some(2),
            false,
            false,
            vec![
                comment(
                    "c1",
                    "Can we keep the **branch name** in the cached snapshot? `revision` alone is not enough offline.",
                    "fixture-reviewer",
                    819_124_500.0,
                ),
                comment(
                    "c2",
                    "Yes. The snapshot now stores it alongside the revision.",
                    "fixture-maintainer",
                    819_124_800.0,
                ),
            ],
        ),
        thread(
            "thread-readme",
            "README.md",
            Some(3),
            false,
            false,
            vec![comment(
                "c3",
                "Please say how long the offline copy stays valid.",
                "fixture-contributor",
                819_125_200.0,
            )],
        ),
        thread(
            "thread-tests",
            "Tests/BranchCache/Fixtures/BranchCacheTests.swift",
            Some(2),
            true,
            false,
            vec![
                comment(
                    "c4",
                    "Add a case for a second reconnect.",
                    "fixture-reviewer",
                    819_123_000.0,
                ),
                comment("c5", "Added.", "fixture-contributor", 819_123_400.0),
                comment("c6", "Thank you.", "fixture-reviewer", 819_123_900.0),
            ],
        ),
        thread(
            "thread-old",
            "Sources/Branches.swift",
            None,
            false,
            true,
            vec![comment(
                "c7",
                "This lookup can use the cached value.",
                "fixture-maintainer",
                819_121_000.0,
            )],
        ),
    ]
}
