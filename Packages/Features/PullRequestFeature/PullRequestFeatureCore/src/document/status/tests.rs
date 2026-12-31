use super::*;
use crate::fixture::{page, response};
use gh_presentation::Link;

/// Reads the Conversation once. `overrides` replace fields of the summary.
fn state(overrides: Value, replace: impl Fn(&Resource) -> Option<Value>) -> State {
    let mut state =
        State::new(Link::parse("https://github.com/octo-labs/workbench/pull/42").unwrap());
    for read in state.drain() {
        let mut value = replace(&read.resource).unwrap_or_else(|| response(&read));
        if read.resource == Resource::Summary {
            for (key, field) in json!({"mergeStateStatus":"CLEAN", "isMergeQueueEnabled":false,
                "mergeable":"MERGEABLE", "repository":{"viewerPermission":"WRITE",
                "mergeCommitAllowed":true, "squashMergeAllowed":true, "rebaseMergeAllowed":true,
                "autoMergeAllowed":true}})
            .as_object()
            .unwrap()
            .iter()
            .chain(overrides.as_object().unwrap())
            {
                value[key] = field.clone();
            }
        }
        state.complete(read, Ok(value));
    }
    state
}

fn plain(overrides: Value) -> State {
    state(overrides, |_| None)
}

fn check(id: usize, status: &str, conclusion: Option<&str>) -> Value {
    json!({"id":id.to_string(), "name":"Check", "status":status, "conclusion":conclusion})
}

#[test]
fn every_status_offers_only_the_action_that_the_merge_status_section_allows() {
    let read_only = json!({"viewerPermission":"READ", "mergeCommitAllowed":true,
        "squashMergeAllowed":true, "rebaseMergeAllowed":true, "autoMergeAllowed":true});
    let auto = json!({"mergeMethod":"REBASE"});
    let open = "Open merge queue on GitHub";
    #[rustfmt::skip]
    let cases = [
        (json!({}), "Able to merge", Some(("Squash and merge", true))),
        (json!({"repository":read_only}), "Able to merge", None),
        (json!({"mergeStateStatus":"BLOCKED"}), "Merging is blocked", Some(("Squash and merge", false))),
        (json!({"mergeable":"UNKNOWN"}), "Checking merge status", Some(("Squash and merge", false))),
        (json!({"mergeable":"CONFLICTING"}), "Merge conflicts", Some(("Resolve conflicts", true))),
        (json!({"isDraft":true, "viewerDidAuthor":true}), "Draft", Some(("Ready for review", true))),
        (json!({"isDraft":true, "viewerDidAuthor":false, "repository":read_only}), "Draft", None),
        (json!({"isMergeQueueEnabled":true}), "Able to merge", Some((open, true))),
        (json!({"isMergeQueueEnabled":true, "repository":read_only}), "Able to merge", None),
        (json!({"autoMergeRequest":auto, "viewerCanDisableAutoMerge":true, "mergeStateStatus":"BLOCKED"}),
            "Merging is blocked", Some(("Disable auto-merge", true))),
        (json!({"state":"MERGED"}), "Merged", None),
        (json!({"state":"CLOSED", "viewerCanReopen":false}), "Closed", None),
        (json!({"state":"CLOSED", "viewerCanReopen":true}), "Closed", Some(("Reopen pull request", true))),
    ];
    for (overrides, title, action) in cases {
        let card = status(&plain(overrides.clone()), None, false);
        assert_eq!(card["title"], title, "{overrides}");
        let reason = card["reason"].as_str().unwrap();
        assert!(!reason.is_empty(), "{overrides}");
        let clean = title == "Able to merge" && overrides.get("isMergeQueueEnabled").is_none();
        assert_eq!(
            reason == "This branch has no conflicts with main.",
            clean,
            "{overrides}"
        );
        let found = card["action"]["title"]
            .as_str()
            .map(|title| (title, card["action"]["enabled"] == true));
        assert_eq!(found, action, "{overrides}");
    }
}

#[test]
fn a_draft_with_conflicts_can_also_be_marked_ready() {
    let read_only = json!({"viewerPermission":"READ"});
    #[rustfmt::skip]
    let cases = [
        (json!({"isDraft":true, "viewerDidAuthor":true}), Some("Ready for review")),
        (json!({"isDraft":true, "viewerDidAuthor":false, "repository":read_only}), None),
        (json!({"isDraft":false, "viewerDidAuthor":true}), None),
    ];
    for (mut overrides, second) in cases {
        overrides["mergeable"] = "CONFLICTING".into();
        let card = status(&plain(overrides.clone()), None, false);
        assert_eq!(card["action"]["title"], "Resolve conflicts", "{overrides}");
        assert_eq!(card["second"]["title"].as_str(), second, "{overrides}");
        assert_eq!(card["second"]["enabled"] == true, second.is_some());
        assert_eq!(
            card["reason"],
            "Resolve the merge conflicts before this can merge."
        );
        assert_eq!(
            card["link"]["url"],
            "https://github.com/octo-labs/workbench/pull/42/conflicts"
        );
    }
    let card = status(&plain(json!({})), None, false);
    assert!(card["second"].is_null() && card["link"].is_null());
}

#[test]
fn the_card_follows_the_chosen_method_and_the_bypass_choice() {
    let ready = plain(json!({}));
    let card = status(&ready, Some(MergeMethod::Rebase), true);
    assert_eq!(card["action"]["title"], MergeMethod::Rebase.title());
    assert_eq!(card["action"]["methods"].as_array().unwrap().len(), 3);
    let blocked = plain(json!({"mergeStateStatus":"BLOCKED", "viewerCanMergeAsAdmin":true}));
    let card = status(&blocked, None, true);
    assert_eq!(card["action"]["title"], "Bypass rules and merge");
    assert_eq!(status(&blocked, None, false)["action"]["enabled"], false);
}

#[test]
fn checks_that_still_run_explain_an_unstable_merge() {
    let state = state(json!({"mergeStateStatus":"UNSTABLE"}), |resource| {
        (*resource == Resource::Checks).then(|| {
            json!({"headRefOid":"bf309f3947283f8f6aae0bc44df1df7da863b36a", "rollupState":"PENDING", "checks":page(vec![
                check(1, "IN_PROGRESS", None), check(2, "COMPLETED", Some("SUCCESS")),
                check(3, "COMPLETED", Some("SKIPPED")),
            ], None)})
        })
    });
    let card = status(&state, None, false);
    assert_eq!(
        card["reason"],
        "Some checks that are not required are still in progress."
    );
    let tile = &card["tiles"][0];
    assert_eq!(tile["text"], "1 pending");
    assert!(tile["note"].is_null());
    let tints: Vec<_> = tile["segments"].as_array().unwrap().iter().collect();
    assert_eq!(tints[0], &json!({"count":1, "tint":"warning"}));
    assert_eq!(tints[2], &json!({"count":1, "tint":"success"}));
}

#[test]
fn partial_and_missing_data_never_look_complete() {
    let partial = state(json!({}), |resource| match resource {
        Resource::Checks => Some(
            json!({"headRefOid":"bf309f3947283f8f6aae0bc44df1df7da863b36a", "rollupState":"FAILURE",
            "checks":page(vec![check(1, "COMPLETED", Some("SUCCESS"))], Some("next"))}),
        ),
        Resource::Threads => Some(page(Vec::new(), None)),
        _ => None,
    });
    let card = status(&partial, None, false);
    let [checks, comments, approvals] = [0, 1, 2].map(|index| &card["tiles"][index]);
    assert_eq!(checks["text"], "Some failing");
    assert_eq!(checks["rest"], "danger");
    assert_eq!(checks["note"], "More not loaded");
    assert_eq!(comments["text"], "No threads");
    assert_eq!(comments["segments"], json!([]));
    // The first activity page of the fixture has one comment review and a next page.
    assert_eq!(approvals["text"], "2+ pending");
    assert_eq!(approvals["note"], "More not loaded");
    assert!(approvals["section"].is_null());

    let mut loading =
        State::new(Link::parse("https://github.com/octo-labs/workbench/pull/42").unwrap());
    assert!(status(&loading, None, false).is_null());
    for read in loading.drain() {
        if read.resource == Resource::Summary {
            let value = response(&read);
            loading.complete(read, Ok(value));
        }
    }
    let card = status(&loading, None, false);
    for tile in card["tiles"].as_array().unwrap() {
        assert_eq!(
            (&tile["text"], &tile["segments"]),
            (&"Loading…".into(), &json!([]))
        );
    }
}

#[test]
fn threads_and_reviews_are_counted_by_result() {
    let review = |id: &str, state: &str| {
        json!({"id":id, "__typename":"PullRequestReview", "body":"",
        "createdAt":819_124_500.0, "state":state, "author":{"login":id}})
    };
    let thread = |id: &str, resolved: bool| {
        json!({"id":id, "path":"a.swift", "line":1,
        "isResolved":resolved, "isOutdated":false, "comments":page(Vec::new(), None)})
    };
    let state = state(json!({}), |resource| match resource {
        Resource::Activity => Some(page(
            vec![
                review("ann", "APPROVED"),
                review("ben", "APPROVED"),
                review("cat", "CHANGES_REQUESTED"),
                review("dan", "COMMENTED"),
            ],
            None,
        )),
        Resource::Threads => Some(page(
            vec![thread("1", true), thread("2", false), thread("3", true)],
            None,
        )),
        _ => None,
    });
    let card = status(&state, None, false);
    assert_eq!(card["tiles"][1]["text"], "1 unresolved");
    assert_eq!(card["tiles"][1]["detail"], "1 unresolved, 2 resolved");
    assert_eq!(card["tiles"][2]["text"], "Changes requested");
    assert_eq!(
        card["tiles"][2]["detail"],
        "1 changes requested, 2 approved, 2 pending"
    );
}
