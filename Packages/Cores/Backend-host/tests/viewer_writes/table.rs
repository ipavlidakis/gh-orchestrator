//! One row for each write: the reads before it, its input and the answer of a success.

use super::support::once::*;
use super::support::scripted::{address, pull_request};
use gh_backend::{ScopeId, viewer as wire};
use serde_json::{Value, json};
use uuid::Uuid;

/// The text that the user wrote. No failure may repeat it.
pub const DRAFT: &str = "secret-draft-text";
pub const AT: &str = "2001-01-01T00:01:00Z";

/// One write.
pub struct Write {
    pub name: &'static str,
    /// The read that the UI did before it offers the write.
    pub loaded: fn(&mut Run, ScopeId),
    /// The reads of the core before the mutation.
    pub preflight: fn() -> Vec<Value>,
    pub operation: fn() -> Value,
    pub accepted: fn() -> Value,
    /// The case of a success reply.
    pub reply: &'static str,
    /// The status of a success. Only the file comment is not GraphQL.
    pub status: u16,
}

pub const WRITES: [Write; 18] = [
    Write {
        name: "addComment",
        loaded: summary,
        preflight: Vec::new,
        operation: || json!({"addComment": {"pullRequestID": "pr", "body": DRAFT}}),
        accepted: || json!({"data": {"addComment": {"commentEdge": {"node": comment(DRAFT)}}}}),
        reply: "comment",
        status: 200,
    },
    Write {
        name: "reply",
        loaded: threads,
        preflight: Vec::new,
        operation: || json!({"reply": {"threadID": "t", "body": DRAFT}}),
        accepted: || json!({"data": {"addPullRequestReviewThreadReply": {"comment": comment(DRAFT)}}}),
        reply: "comment",
        status: 200,
    },
    Write {
        name: "updateComment",
        loaded: summary,
        preflight: || {
            let mut node = comment("text");
            node["__typename"] = "IssueComment".into();
            vec![json!({"data": {"node": node}})]
        },
        operation: || {
            let target = json!({"id": "c", "pullRequestID": "pr", "kind": "IssueComment"});
            json!({"updateComment": {"_0": target, "body": DRAFT, "expected": {"body": "text"}}})
        },
        accepted: || json!({"data": {"action": {"comment": comment(DRAFT)}}}),
        reply: "comment",
        status: 200,
    },
    Write {
        name: "deleteComment",
        loaded: threads,
        preflight: || {
            vec![
                json!({"data": {"node": {"id": "c", "__typename": "PullRequestReviewComment",
                "viewerDidAuthor": true, "viewerCanDelete": true}}}),
            ]
        },
        operation: || json!({"deleteComment": {"commentID": "c"}}),
        accepted: || json!({"data": {"action": {"clientMutationId": "MUTATION_ID"}}}),
        reply: "acknowledged",
        status: 200,
    },
    Write {
        name: "addLineComment",
        loaded: diff,
        preflight: || vec![pull_request(json!({}))],
        operation: || {
            json!({"addLineComment": {"selection": selection(), "body": DRAFT,
                "expected": revision()}})
        },
        accepted: || {
            json!({"data": {"addPullRequestReview": {"pullRequestReview":
                {"state": "COMMENTED", "comments": {"nodes": [comment(DRAFT)]}}}}})
        },
        reply: "comment",
        status: 200,
    },
    Write {
        name: "addFileComment",
        loaded: diff,
        preflight: || vec![pull_request(json!({}))],
        operation: || json!({"addFileComment": {"path": "a.txt", "body": DRAFT, "expected": revision()}}),
        accepted: || {
            json!({"node_id": "c", "body": DRAFT, "path": "a.txt", "commit_id": "head",
                "html_url": "https://github.com/c", "created_at": AT})
        },
        reply: "comment",
        status: 201,
    },
    Write {
        name: "submitReview",
        loaded: diff,
        preflight: || {
            vec![pull_request(
                json!({"state": "OPEN", "isArchived": false, "locked": false,
                "viewerDidAuthor": false, "repository": {"viewerPermission": "WRITE"},
                "reviews": {"nodes": []}}),
            )]
        },
        operation: || {
            let annotations = json!([{"selection": selection(), "body": DRAFT}]);
            json!({"submitReview": {"_0": {"revision": revision(), "event": "COMMENT",
                "body": DRAFT, "annotations": annotations}}})
        },
        accepted: || {
            json!({"data": {"addPullRequestReview": {"clientMutationId": "MUTATION_ID",
                "pullRequestReview": review()}}})
        },
        reply: "review",
        status: 200,
    },
    Write {
        name: "setFileViewed",
        loaded: diff,
        preflight: || vec![pull_request(json!({}))],
        operation: || json!({"setFileViewed": {"path": "a.txt", "viewed": true, "expected": revision()}}),
        accepted: || json!({"data": {"action": {"pullRequest": revision()}}}),
        reply: "acknowledged",
        status: 200,
    },
    Write {
        name: "updateText",
        loaded: summary,
        preflight: || vec![summary_fields("", true)],
        operation: || {
            json!({"updateText": {"title": DRAFT, "body": DRAFT, "expectedTitle": "T",
                "expectedBody": ""}})
        },
        accepted: || stored(DRAFT),
        reply: "text",
        status: 200,
    },
    Write {
        name: "setDescriptionTask",
        loaded: summary,
        preflight: || vec![summary_fields(&format!("- [ ] {DRAFT}"), true)],
        operation: || {
            json!({"setDescriptionTask": {"offset": 3, "checked": true,
                "expectedBody": format!("- [ ] {DRAFT}")}})
        },
        accepted: || stored(&format!("- [x] {DRAFT}")),
        reply: "description",
        status: 200,
    },
    Write {
        name: "setResolved",
        loaded: threads,
        preflight: Vec::new,
        operation: || json!({"setResolved": {"threadID": "t", "resolved": true}}),
        accepted: || {
            json!({"data": {"action": {"thread": {"id": "t", "isResolved": true,
                "viewerCanResolve": false, "viewerCanUnresolve": true}}}})
        },
        reply: "resolution",
        status: 200,
    },
    Write {
        name: "setReaction",
        loaded: threads,
        preflight: Vec::new,
        operation: || json!({"setReaction": {"subjectID": "c", "content": "HEART", "added": true}}),
        accepted: || {
            json!({"data": {"action": {"subject": {"id": "c", "viewerCanReact": true,
                "reactionGroups": [{"content": "HEART", "viewerHasReacted": true,
                    "reactors": {"totalCount": 7}}]}}}})
        },
        reply: "reaction",
        status: 200,
    },
    Write {
        name: "updateLifecycle",
        loaded: summary,
        preflight: || vec![lifecycle("OPEN")],
        operation: || {
            let expected = json!({"id": "pr", "state": "OPEN", "isDraft": false});
            json!({"updateLifecycle": {"action": "close", "expected": expected}})
        },
        accepted: || changed("CLOSED"),
        reply: "lifecycle",
        status: 200,
    },
    Write {
        name: "merge",
        loaded: summary,
        preflight: || vec![summary_fields("", true)],
        operation: || merge("head", false),
        accepted: || changed("MERGED"),
        reply: "merge",
        status: 200,
    },
    Write {
        name: "requestReviewers",
        loaded: summary,
        preflight: || vec![summary_fields("", true)],
        operation: || json!({"requestReviewers": {"userIDs": ["U1"]}}),
        accepted: || {
            json!({"data": {"requestReviews": {"pullRequest":
                {"id": "pr", "reviewRequests": requested()}}}})
        },
        reply: "reviewers",
        status: 200,
    },
    Write {
        name: "updateReviewers",
        loaded: summary,
        preflight: || vec![summary_fields("", true)],
        operation: || {
            json!({"updateReviewers": {"addUserIDs": ["U1"], "addTeamIDs": [],
                "removeIDs": []}})
        },
        accepted: || {
            json!({"data": {"action": {"pullRequest":
                {"id": "pr", "reviewRequests": requested()}}}})
        },
        reply: "reviewers",
        status: 200,
    },
    Write {
        name: "setLabels",
        loaded: summary,
        preflight: || vec![summary_fields("", true)],
        operation: || json!({"setLabels": {"ids": ["L"], "expected": []}}),
        accepted: || {
            let done = json!({"hasNextPage": false, "endCursor": null});
            let label = json!({"id": "L", "name": "bug", "color": "fff"});
            json!({"data": {"action": {"pullRequest": {"id": "pr", "milestone": null,
                "assignees": {"nodes": [], "pageInfo": done},
                "labels": {"nodes": [label], "pageInfo": done}}}}})
        },
        reply: "metadata",
        status: 200,
    },
    Write {
        name: "removeProjectItem",
        loaded: summary,
        preflight: || {
            let project = json!({"id": "P1", "title": "Roadmap", "url": "https://github.com/p",
                "closed": false, "viewerCanUpdate": true, "field": {"id": "F1", "options": []}});
            let item = json!({"id": "I1", "isArchived": false, "fieldValueByName": {},
                "project": project});
            vec![pull_request(
                json!({"id": "pr", "projectItems": {"nodes": [item],
                "pageInfo": {"hasNextPage": false, "endCursor": null}}}),
            )]
        },
        operation: || json!({"removeProjectItem": {"projectID": "P1", "itemID": "I1"}}),
        accepted: || json!({"data": {"action": {"deletedItemId": "I1"}}}),
        reply: "projectItem",
        status: 200,
    },
];

/// The loaded diff of one changed file.
pub fn diff(run: &mut Run, scope: ScopeId) {
    let file = json!({"path": "a.txt", "additions": 1, "deletions": 0,
        "changeType": "MODIFIED", "viewerViewedState": "UNVIEWED"});
    run.answer(pull_request(json!({"changedFiles": 1,
        "files": {"nodes": [file], "pageInfo": {"hasNextPage": false, "endCursor": null}}})));
    read(run, scope, "files", json!({}));
    run.answer(json!([{"filename": "a.txt", "sha": "0", "patch": "+line"}]));
    run.answer(pull_request(json!({})));
    let page = json!({"id": Uuid::new_v4(), "number": 1, "revision": revision()});
    read(run, scope, "patchPage", json!({"_0": page, "offset": 0}));
}

pub fn revision() -> Value {
    json!({"id": "pr", "baseRefOid": "base", "headRefOid": "head"})
}

pub fn selection() -> Value {
    json!({"path": "a.txt", "start": 1, "end": 1, "startSide": "RIGHT", "endSide": "RIGHT"})
}

pub fn review() -> Value {
    json!({"__typename": "PullRequestReview", "id": "r", "body": DRAFT,
        "url": "https://github.com/r", "createdAt": AT, "submittedAt": AT,
        "viewerDidAuthor": true, "state": "COMMENTED", "reviewedCommit": {"oid": "head"},
        "comments": {"totalCount": 1}})
}

pub fn comment(body: &str) -> Value {
    json!({"id": "c", "body": body, "url": "https://github.com/c", "createdAt": AT,
        "lastEditedAt": null, "viewerDidAuthor": true, "viewerCanDelete": true,
        "viewerCanUpdate": true, "pullRequest": {"id": "pr"}})
}

pub fn read(run: &mut Run, scope: ScopeId, name: &str, fields: Value) -> Value {
    let reply = run.send(scope, wire::request(&address(), name, fields));
    assert!(reply.success, "{name}: {reply:?}");
    reply.value["read"]["_0"]["viewer"]["_0"][name].clone()
}

pub fn summary_fields(body: &str, editable: bool) -> Value {
    let page = json!({"hasNextPage": false, "endCursor": null});
    pull_request(json!({"title": "T", "body": body, "state": "OPEN",
        "isDraft": false, "createdAt": AT, "headRefName": "h", "baseRefName": "b",
        "additions": 1, "deletions": 0, "mergeable": "MERGEABLE", "commits": {"totalCount": 1},
        "labels": {"nodes": [], "pageInfo": page}, "viewerCanUpdate": editable,
        "bodyHTML": "<p></p>", "headRefOid": "head", "mergeStateStatus": "CLEAN",
        "isMergeQueueEnabled": false, "viewerCanMergeAsAdmin": false, "isArchived": false,
        "viewerCanLabel": true, "viewerCanAssign": true, "milestone": null,
        "assignees": {"nodes": [], "pageInfo": page}, "reviewRequests": {"nodes": [], "pageInfo": page},
        "repository": {"mergeCommitAllowed": true, "squashMergeAllowed": true,
            "rebaseMergeAllowed": true, "autoMergeAllowed": true, "viewerPermission": "WRITE"}}))
}

pub fn summary(run: &mut Run, scope: ScopeId) {
    run.answer(summary_fields("", false));
    read(run, scope, "summary", json!({}));
}

fn threads(run: &mut Run, scope: ScopeId) {
    let page = json!({"hasNextPage": false, "endCursor": null});
    run.answer(pull_request(
        json!({"reviewThreads": {"pageInfo": page, "nodes": [{
        "id": "t", "path": "a.txt", "isResolved": false, "isOutdated": false,
        "viewerCanReply": true,
        "comments": {"nodes": [comment("text")], "pageInfo": page}}]}}),
    ));
    read(run, scope, "threads", json!({}));
}

pub fn command(operation: Value, id: Uuid) -> Value {
    let viewer = json!({"address": wire::address(&address()), "operation": operation});
    json!({"write": {"_0": {"viewer": {"_0": viewer}}, "command": id}})
}

/// A scope with the loaded pull request, and the preflight answers of one write.
pub fn ready(run: &mut Run, write: &Write) -> (ScopeId, usize) {
    let scope = run.viewer();
    (write.loaded)(run, scope);
    let preflight = (write.preflight)();
    let reads = preflight.len();
    preflight.into_iter().for_each(|answer| run.answer(answer));
    run.quiet();
    (scope, reads)
}

/// The text that GitHub stored.
fn stored(body: &str) -> Value {
    json!({"data": {"updatePullRequest": {"pullRequest":
        {"id": "pr", "title": DRAFT, "body": body, "bodyHTML": "<p></p>"}}}})
}

/// The fresh state that a lifecycle change reads before it sends, and after a lost answer.
pub fn lifecycle(state: &str) -> Value {
    pull_request(json!({"id": "pr", "state": state, "isDraft": false,
        "viewerCanClose": true, "viewerCanReopen": true, "isArchived": false}))
}

/// The answer of a lifecycle change or a merge.
fn changed(state: &str) -> Value {
    json!({"data": {"action": {"pullRequest": {"id": "pr", "state": state, "isDraft": false,
        "autoMergeRequest": null}}}})
}

pub fn merge(head: &str, bypass: bool) -> Value {
    json!({"merge": {"_0": {"action": {"merge": {}}, "method": "SQUASH",
        "expectedHeadOID": head, "expectedBaseRefName": "b", "bypassRules": bypass}}})
}

fn requested() -> Value {
    let reviewer = json!({"__typename": "User", "id": "U1", "login": "dev"});
    json!({"nodes": [{"id": "R1", "requestedReviewer": reviewer}],
        "pageInfo": {"hasNextPage": false, "endCursor": null}})
}
