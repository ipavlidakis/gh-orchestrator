import Foundation
import GitHubCore
import XCTest

actor PRLifecycleEditingTransport: GitHubHTTPTransport {
    private struct Comment {
        var body: String
        var canUpdate = true
        var editedAt: String?
    }

    private enum PendingWrite {
        case lifecycle(state: String, draft: Bool)
        case comment(id: String, body: String)
    }

    private var state = "OPEN"
    private var draft = true
    private var canClose = true
    private var comments = [
        "top": Comment(body: "Top-level comment"),
        "restricted": Comment(body: "Read-only comment", canUpdate: false),
        "inline": Comment(body: "Inline starter"),
        "reply": Comment(body: "Inline reply")
    ]
    private var editCount = 0
    private var loseMutation = false
    private var pendingWrite: PendingWrite?
    private var holdActivity = false
    private var activityGate: CheckedContinuation<Void, Never>?
    private(set) var heldActivityFinished = false
    private(set) var reads: [String] = []
    private(set) var writes: [String] = []

    var activityIsHeld: Bool { activityGate != nil }

    func setLifecycle(state: String, draft: Bool, canClose: Bool = true) {
        self.state = state
        self.draft = draft
        self.canClose = canClose
    }

    func changeComment(_ id: String, body: String, canUpdate: Bool) {
        editCount += 1
        comments[id] = Comment(body: body, canUpdate: canUpdate, editedAt: "2026-12-14T12:05:0\(editCount)Z")
    }

    func setCommentPermission(_ id: String, canUpdate: Bool) { comments[id]?.canUpdate = canUpdate }

    func holdNextActivity() { holdActivity = true }

    func releaseActivity() {
        holdActivity = false
        activityGate?.resume()
        activityGate = nil
    }

    func loseNextMutation() { loseMutation = true }

    func revealPendingWrite() {
        guard let pendingWrite else { return }
        apply(pendingWrite)
        self.pendingWrite = nil
    }

    func data(for request: URLRequest) async throws -> (Data, URLResponse) {
        let url = try XCTUnwrap(request.url)
        XCTAssertEqual(url.host, "api.example.test")
        XCTAssertEqual(request.value(forHTTPHeaderField: "Authorization"), "Bearer fixture-token")
        let response = try XCTUnwrap(HTTPURLResponse(url: url, statusCode: 200, httpVersion: nil, headerFields: nil))
        if url.path == "/repos/orbit/nova/pulls/42/files" {
            let patch = [["filename": "File.swift", "sha": "file-head", "patch": "@@ -1,2 +1,3 @@\n unchanged\n-old\n+new\n+more"]]
            return (try JSONSerialization.data(withJSONObject: patch), response)
        }
        XCTAssertEqual(url.path, "/graphql")
        let envelope = try XCTUnwrap(JSONSerialization.jsonObject(with: XCTUnwrap(request.httpBody)) as? [String: Any])
        let query = try XCTUnwrap(envelope["query"] as? String)
        let variables = try XCTUnwrap(envelope["variables"] as? [String: Any])
        let fields = try await payload(query, variables: variables)
        return (try JSONSerialization.data(withJSONObject: ["data": fields]), response)
    }

    private func payload(_ query: String, variables: [String: Any]) async throws -> [String: Any] {
        if query.hasPrefix("query PRViewer") {
            return ["repository": ["pullRequest": try await pullRequest(query)]]
        }
        if query.hasPrefix("query PRReplies") {
            reads.append("replies")
            XCTAssertEqual(variables["id"] as? String, "thread")
            let ids = variables["after"] == nil ? ["inline", "reply"] : ["reply"]
            return ["node": ["comments": connection(ids.map(comment))]]
        }
        if query.hasPrefix("query PREditableComment") {
            reads.append("comment")
            let id = try XCTUnwrap(variables["id"] as? String)
            return ["node": comment(id)]
        }
        if query.hasPrefix("mutation PRLifecycle") {
            XCTAssertEqual((variables["input"] as? [String: String])?["pullRequestId"], "PR42")
            let transitions: [(String, String, Bool)] = [
                ("markPullRequestReadyForReview", "OPEN", false), ("convertPullRequestToDraft", "OPEN", true),
                ("closePullRequest", "CLOSED", draft), ("reopenPullRequest", "OPEN", draft)
            ]
            let (operation, state, draft) = try XCTUnwrap(transitions.first { query.contains("action: \($0.0)(") })
            try perform(operation, write: .lifecycle(state: state, draft: draft))
            return ["action": ["pullRequest": lifecycle]]
        }
        if query.hasPrefix("mutation PREditComment") {
            let id = try XCTUnwrap(variables["id"] as? String)
            let body = try XCTUnwrap(variables["body"] as? String)
            let operation = id == "top" ? "updateIssueComment" : "updatePullRequestReviewComment"
            XCTAssertTrue(query.contains("action: \(operation)("))
            try perform(operation, write: .comment(id: id, body: body))
            return ["action": ["comment": comment(id)]]
        }
        throw URLError(.unsupportedURL)
    }

    private func perform(_ operation: String, write: PendingWrite) throws {
        writes.append(operation)
        if loseMutation {
            loseMutation = false
            pendingWrite = write
            throw URLError(.networkConnectionLost)
        }
        apply(write)
    }

    private func apply(_ write: PendingWrite) {
        switch write {
        case let .lifecycle(state, draft): setLifecycle(state: state, draft: draft)
        case let .comment(id, body): changeComment(id, body: body, canUpdate: true)
        }
    }

    private func pullRequest(_ query: String) async throws -> [String: Any] {
        if query.contains("files(first:") {
            return ["id": "PR42", "baseRefOid": "base", "headRefOid": "head", "changedFiles": 1,
                    "files": connection([["path": "File.swift", "changeType": "MODIFIED", "additions": 2,
                                          "deletions": 1, "viewerViewedState": "UNVIEWED"]])]
        }
        if query.contains("id baseRefOid headRefOid") && !query.contains("title") {
            return ["id": "PR42", "baseRefOid": "base", "headRefOid": "head"]
        }
        if query.contains("timelineItems(first:") {
            reads.append("activity")
            let fields = ["timelineItems": connection([comment("top"), comment("restricted")])]
            if holdActivity {
                holdActivity = false
                await withCheckedContinuation { activityGate = $0 }
                heldActivityFinished = true
            }
            return fields
        }
        if query.contains("reviewThreads(first:") {
            reads.append("threads")
            let thread: [String: Any] = ["id": "thread", "path": "File.swift", "line": 2, "diffSide": "RIGHT",
                "isResolved": false, "isOutdated": false, "viewerCanReply": true, "viewerCanResolve": true,
                "comments": connection([comment("inline")], next: "replies-next")]
            return ["reviewThreads": connection([thread])]
        }
        if query.contains("contexts(first:") {
            reads.append("checks")
            return ["headRefOid": "head", "commits": ["nodes": []]]
        }
        if query.contains("title body bodyHTML") {
            reads.append("summary")
            return lifecycle.merging([
                "title": "Lifecycle fixture", "body": "Fixture description", "bodyHTML": "<p>Fixture description</p>",
                "viewerCanUpdate": true, "createdAt": "2026-12-14T12:00:00Z", "headRefName": "feature",
                "baseRefName": "main", "baseRefOid": "base", "headRefOid": "head", "additions": 2, "deletions": 1,
                "mergeable": "MERGEABLE", "mergeStateStatus": "CLEAN", "isMergeQueueEnabled": false,
                "commits": ["totalCount": 1]
            ]) { _, new in new }
        }
        if query.contains("viewerCanClose viewerCanReopen") {
            reads.append("lifecycle")
            return lifecycle
        }
        throw URLError(.unsupportedURL)
    }

    private var lifecycle: [String: Any] {
        ["id": "PR42", "state": state, "isDraft": draft, "isArchived": false, "viewerDidAuthor": false,
         "viewerCanClose": canClose, "viewerCanReopen": state == "CLOSED", "repository": [
            "viewerPermission": "WRITE", "mergeCommitAllowed": true, "squashMergeAllowed": true,
            "rebaseMergeAllowed": true, "autoMergeAllowed": true
         ]]
    }

    private func comment(_ id: String) -> [String: Any] {
        guard let comment = comments[id] else { return [:] }
        let kind = id == "top" || id == "restricted" ? "IssueComment" : "PullRequestReviewComment"
        var fields: [String: Any] = ["id": id, "__typename": kind, "body": comment.body,
            "bodyHTML": "<p>\(comment.body)</p>", "viewerCanUpdate": comment.canUpdate,
            "viewerCanDelete": false, "viewerDidAuthor": false, "viewerCanReact": true, "author": ["login": "fixture-reviewer"],
            "createdAt": id == "restricted" ? "2026-12-14T12:02:00Z" : "2026-12-14T12:01:00Z",
            "url": "https://github.com/orbit/nova/pull/42#\(id)", "pullRequest": ["id": "PR42"]]
        fields["lastEditedAt"] = comment.editedAt
        return fields
    }

    private func connection(_ nodes: [[String: Any]], next: String? = nil) -> [String: Any] {
        ["nodes": nodes, "pageInfo": next.map { ["hasNextPage": true, "endCursor": $0] } ?? ["hasNextPage": false]]
    }
}
