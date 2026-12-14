import Foundation
#if canImport(FoundationNetworking)
import FoundationNetworking
#endif
import GitHubCore
import XCTest

final class GitHubClientPullRequestLifecycleEditingTests: XCTestCase {
    private let address = PullRequestAddress(url: URL(string: "https://github.com/orbit/nova/pull/42")!, host: "github.com")!
    private let original = PRCommentVersion(body: "Original text", lastEditedAt: nil)

    func testEveryLifecycleTransitionUsesItsTypedMutationAndStopsWhenAlreadyApplied() async throws {
        for (action, mutation, beforeState, beforeDraft, afterState, afterDraft) in [
            (PRLifecycleAction.readyForReview, "markPullRequestReadyForReview", "OPEN", true, "OPEN", false),
            (.convertToDraft, "convertPullRequestToDraft", "OPEN", false, "OPEN", true),
            (.close, "closePullRequest", "OPEN", true, "CLOSED", true),
            (.reopen, "reopenPullRequest", "CLOSED", true, "OPEN", true)
        ] {
            let before = lifecycle(state: beforeState, draft: beforeDraft)
            let after = lifecycle(state: afterState, draft: afterDraft)
            let expected = try status(before)
            XCTAssertTrue(expected.permits(action))
            let transport = try queued([
                lifecycleRead(before), ["action": ["pullRequest": after]], lifecycleRead(after)
            ])
            let client = makePullRequestTestClient(transport: transport)
            let updated = try await client.updatePullRequestLifecycle(address, action: action, expected: expected)
            XCTAssertTrue(action.isApplied(to: updated))
            let alreadyApplied = try await client.updatePullRequestLifecycle(address, action: action, expected: expected)
            XCTAssertTrue(alreadyApplied.hasSameState(as: updated))
            let requests = try await transport.recordedRequests().map(Self.envelope)
            XCTAssertEqual(requests.count, 3)
            XCTAssertEqual(requests[1].variables["input"] as? [String: String], ["pullRequestId": "PR42"])
            XCTAssertTrue(requests[1].query.contains("action: \(mutation)(input: $input)"))
            XCTAssertTrue(requests[1].query.contains("$input: \(mutation.prefix(1).uppercased() + mutation.dropFirst())Input!"))
            XCTAssertTrue(requests[0].query.contains("viewerCanClose viewerCanReopen"))
            XCTAssertTrue(requests[2].query.hasPrefix("query "))
        }
    }

    func testLifecycleChecksDedicatedCapabilitiesAndFreshOriginalState() async throws {
        let cases: [(PRLifecycleAction, [String: Any], [String: Any], PRActionRejection)] = [
            (.readyForReview, lifecycle(draft: true), lifecycle(draft: true, permission: "READ"), .unavailableLifecycle),
            (.convertToDraft, lifecycle(), lifecycle(archived: true), .unavailableLifecycle),
            (.close, lifecycle(), lifecycle(canClose: false), .unavailableLifecycle),
            (.reopen, lifecycle(state: "CLOSED"), lifecycle(state: "CLOSED", canReopen: false), .unavailableLifecycle),
            (.close, lifecycle(), lifecycle(draft: true), .staleLifecycle),
            (.reopen, lifecycle(state: "CLOSED"), lifecycle(state: "MERGED"), .staleLifecycle),
            (.close, lifecycle(), lifecycle(state: "CLOSED", id: "another-pr"), .staleLifecycle)
        ]
        for (action, displayed, server, rejection) in cases {
            let transport = try queued([lifecycleRead(server)])
            let client = makePullRequestTestClient(transport: transport)
            do {
                _ = try await client.updatePullRequestLifecycle(address, action: action, expected: status(displayed))
                XCTFail("Expected \(rejection)")
            } catch let error as PRActionRejection {
                XCTAssertEqual(error, rejection)
            }
            let requests = await transport.recordedRequests()
            XCTAssertEqual(requests.count, 1)
        }

        let ownDraft = try status(lifecycle(draft: true, permission: "READ", isAuthor: true))
        XCTAssertTrue(ownDraft.permits(.readyForReview))
        let writerDraft = try status(lifecycle(draft: true, permission: "WRITE"))
        XCTAssertTrue(writerDraft.permits(.readyForReview))
        let readOnly = try status(lifecycle(permission: "READ", canClose: true))
        XCTAssertTrue(readOnly.permits(.close), "Close uses GitHub's dedicated capability")
    }

    func testLifecycleMismatchedMutationResponseUsesOnlyReadBackAndCanStayUncertain() async throws {
        for confirmed in [true, false] {
            let open = lifecycle()
            let closed = lifecycle(state: "CLOSED")
            let transport = try queued([lifecycleRead(open), ["action": ["pullRequest": open]], lifecycleRead(confirmed ? closed : open)])
            let client = makePullRequestTestClient(transport: transport)
            do {
                let updated = try await client.updatePullRequestLifecycle(address, action: .close, expected: status(open))
                XCTAssertTrue(confirmed)
                XCTAssertEqual(updated.state, .closed)
            } catch is PRWriteUnconfirmed {
                XCTAssertFalse(confirmed)
            }
            let requests = try await transport.recordedRequests().map(Self.envelope)
            XCTAssertEqual(requests.count, 3)
            XCTAssertEqual(requests.filter { $0.query.hasPrefix("mutation ") }.count, 1)
        }
    }

    func testCommentTypesUseTheirOwnInputsAndReturnConfirmedMarkdownAndHTML() async throws {
        for (kind, mutation, inputID, responseKey) in [
            (PRCommentTarget.Kind.issue, "updateIssueComment", "id", "issueComment"),
            (.review, "updatePullRequestReviewComment", "pullRequestReviewCommentId", "pullRequestReviewComment")
        ] {
            let updated = comment(body: "New **Markdown**", editedAt: "2026-12-14T12:05:00Z")
            let transport = try queued([["node": comment()], ["action": ["comment": updated]], ["node": updated]])
            let client = makePullRequestTestClient(transport: transport)
            let target = PRCommentTarget(id: "C42", pullRequestID: "PR42", kind: kind)
            let result = try await client.updatePullRequestComment(target, body: "New **Markdown**", expected: original)
            XCTAssertEqual(result.body, "New **Markdown**")
            XCTAssertEqual(result.bodyHTML, "<p>New **Markdown**</p>")
            XCTAssertNotNil(result.lastEditedAt)
            XCTAssertEqual(result.viewerCanUpdate, true)
            XCTAssertEqual(result.viewerDidAuthor, false, "Author and edit permissions are distinct")
            let alreadyApplied = try await client.updatePullRequestComment(target, body: result.body, expected: original)
            XCTAssertEqual(alreadyApplied, result)
            let requests = try await transport.recordedRequests().map(Self.envelope)
            XCTAssertEqual(requests.count, 3)
            XCTAssertTrue(requests[0].query.contains("... on \(kind.rawValue)"))
            XCTAssertTrue(requests[0].query.contains("viewerCanUpdate lastEditedAt"))
            XCTAssertTrue(requests[1].query.contains("\(mutation)(input: {\(inputID): $id, body: $body})"))
            XCTAssertTrue(requests[1].query.contains("comment: \(responseKey)"))
            XCTAssertEqual(requests[1].variables["id"] as? String, "C42")
        }
    }

    func testCommentPermissionParentAndNewerVersionsPreventWriting() async throws {
        for (node, rejection) in [
            (comment(canUpdate: false), PRActionRejection.unavailableComment),
            (comment(parent: "another-pr"), .unavailableComment),
            ([:], .unavailableComment),
            (comment(body: "Changed elsewhere"), .staleComment),
            (comment(editedAt: "2026-12-14T12:04:00Z"), .staleComment)
        ] {
            let transport = try queued([["node": node]])
            let client = makePullRequestTestClient(transport: transport)
            let target = PRCommentTarget(id: "C42", pullRequestID: "PR42", kind: .issue)
            do {
                _ = try await client.updatePullRequestComment(target, body: "My draft", expected: original)
                XCTFail("Expected \(rejection)")
            } catch let error as PRActionRejection {
                XCTAssertEqual(error, rejection)
            }
            let requests = await transport.recordedRequests()
            XCTAssertEqual(requests.count, 1)
        }
    }

    func testLostCommentEditDoesNotReplayAndReconcilingReturnsServerBody() async throws {
        let before = comment()
        let after = comment(body: "New body", editedAt: "2026-12-14T12:05:00Z")
        let transport = PullRequestQueuedHTTPTransport(results: [
            try reply(["node": before]), .failure(URLError(.networkConnectionLost)),
            try reply(["node": before]), try reply(["node": after])
        ])
        let client = makePullRequestTestClient(transport: transport)
        let target = PRCommentTarget(id: "C42", pullRequestID: "PR42", kind: .review)
        do {
            _ = try await client.updatePullRequestComment(target, body: "New body", expected: original)
            XCTFail("The unchanged read cannot confirm the write")
        } catch is PRWriteUnconfirmed {
            let confirmed = try await client.pullRequestComment(target)
            XCTAssertEqual(confirmed.body, "New body")
        }
        let requests = try await transport.recordedRequests().map(Self.envelope)
        XCTAssertEqual(requests.count, 4)
        XCTAssertEqual(requests.filter { $0.query.hasPrefix("mutation ") }.count, 1)
    }

    func testSessionChangeAfterPreflightStopsEitherMutationBeforeDispatch() async throws {
        for isComment in [true, false] {
            let credentials = GitHubReadFixture.Credentials()
            let current = lifecycle()
            let preflight = isComment ? ["node": comment()] : lifecycleRead(current)
            let data = try JSONSerialization.data(withJSONObject: ["data": preflight])
            let transport = PullRequestRoutingHTTPTransport { request in
                XCTAssertEqual(request.value(forHTTPHeaderField: "Authorization"), "Bearer first-token")
                credentials.use(token: "changed", login: "other")
                return data
            }
            let client = GitHubClient(transport: transport, credentialSource: credentials,
                apiBaseURL: URL(string: "https://api.github.example")!, graphQLURL: URL(string: "https://api.github.example/graphql")!, now: { .now })
            do {
                if isComment {
                    let target = PRCommentTarget(id: "C42", pullRequestID: "PR42", kind: .issue)
                    _ = try await client.updatePullRequestComment(target, body: "My draft", expected: original)
                } else {
                    _ = try await client.updatePullRequestLifecycle(address, action: .close, expected: status(current))
                }
                XCTFail("A rotated session cannot send the write")
            } catch {
                XCTAssertFalse(error is PRWriteUnconfirmed)
            }
            let requests = try await transport.recordedRequests().map(Self.envelope)
            XCTAssertEqual(requests.count, 1)
            XCTAssertTrue(requests[0].query.hasPrefix("query "))
        }
    }

    private func lifecycle(state: String = "OPEN", draft: Bool = false, archived: Bool = false,
                           permission: String = "WRITE", isAuthor: Bool = false, canClose: Bool = true,
                           canReopen: Bool = true, id: String = "PR42") -> [String: Any] {
        ["id": id, "state": state, "isDraft": draft, "isArchived": archived, "viewerDidAuthor": isAuthor,
         "viewerCanClose": canClose, "viewerCanReopen": canReopen, "repository": [
            "viewerPermission": permission, "mergeCommitAllowed": true, "squashMergeAllowed": true,
            "rebaseMergeAllowed": true, "autoMergeAllowed": true
         ]]
    }

    private func status(_ fields: [String: Any]) throws -> PRLifecycleStatus {
        try JSONDecoder().decode(PRLifecycleStatus.self, from: JSONSerialization.data(withJSONObject: fields))
    }

    private func lifecycleRead(_ fields: [String: Any]) -> [String: Any] {
        ["repository": ["pullRequest": fields]]
    }

    private func comment(body: String = "Original text", editedAt: String? = nil, canUpdate: Bool = true,
                         parent: String = "PR42") -> [String: Any] {
        var fields: [String: Any] = ["id": "C42", "body": body, "bodyHTML": "<p>\(body)</p>",
            "url": "https://github.com/orbit/nova/pull/42#C42", "createdAt": "2026-12-14T12:00:00Z",
            "viewerCanUpdate": canUpdate, "viewerDidAuthor": false, "viewerCanDelete": false,
            "pullRequest": ["id": parent]]
        fields["lastEditedAt"] = editedAt
        return fields
    }

    private func queued(_ payloads: [[String: Any]]) throws -> PullRequestQueuedHTTPTransport {
        try PullRequestQueuedHTTPTransport(results: payloads.map(reply))
    }

    private func reply(_ payload: [String: Any]) throws -> PullRequestQueuedHTTPTransport.Result {
        .success(data: try JSONSerialization.data(withJSONObject: ["data": payload]),
                 response: makePullRequestTestHTTPResponse(url: "https://api.github.example/graphql", statusCode: 200))
    }

    private static func envelope(_ request: URLRequest) throws -> (query: String, variables: [String: Any]) {
        let fields = try XCTUnwrap(JSONSerialization.jsonObject(with: XCTUnwrap(request.httpBody)) as? [String: Any])
        return (try XCTUnwrap(fields["query"] as? String), try XCTUnwrap(fields["variables"] as? [String: Any]))
    }
}
