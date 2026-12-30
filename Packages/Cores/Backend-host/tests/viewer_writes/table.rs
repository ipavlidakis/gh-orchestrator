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

pub const WRITES: [Write; 7] = [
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

pub fn summary(run: &mut Run, scope: ScopeId) {
    let page = json!({"hasNextPage": false, "endCursor": null});
    run.answer(pull_request(
        json!({"title": "T", "body": "", "state": "OPEN",
        "isDraft": false, "createdAt": AT, "headRefName": "h", "baseRefName": "b",
        "additions": 1, "deletions": 0, "mergeable": "MERGEABLE", "commits": {"totalCount": 1},
        "labels": {"nodes": [], "pageInfo": page}}),
    ));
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
