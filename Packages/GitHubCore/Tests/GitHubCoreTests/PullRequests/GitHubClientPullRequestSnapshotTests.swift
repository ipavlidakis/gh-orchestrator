import Foundation
#if canImport(FoundationNetworking)
import FoundationNetworking
#endif
import XCTest
@testable import GitHubCore

final class GitHubClientPullRequestSnapshotTests: XCTestCase {
    func testAllScopeIncludesOnlySuppliedRepositories() async throws {
        let transport = PullRequestQueuedHTTPTransport(results: [.success(
            data: try pullRequestFixture(named: "no_prs"),
            response: makePullRequestTestHTTPResponse(url: "https://api.github.example/graphql", statusCode: 200)
        )])
        let client = makePullRequestTestClient(transport: transport)
        let repositories = try [
            XCTUnwrap(GitHubRepository(owner: "openai", name: "codex")),
            XCTUnwrap(GitHubRepository(owner: "cli", name: "cli"))
        ]
        _ = try await client.listPullRequestSnapshots(for: repositories, scope: .all, queryLimits: fixtureQueryLimits)
        let requests = await transport.recordedRequests()
        let payload = try JSONDecoder().decode(PullRequestGraphQLPayload.self, from: XCTUnwrap(requests.first?.httpBody))
        XCTAssertEqual(payload.variables.searchQuery, "is:pr is:open repo:openai/codex repo:cli/cli archived:false sort:updated-desc")
    }

    func testAllScopeWithoutRepositoriesMakesNoRequest() async throws {
        let transport = PullRequestQueuedHTTPTransport(results: [])
        let client = makePullRequestTestClient(transport: transport)
        let snapshots = try await client.listPullRequestSnapshots(for: [], scope: .all, queryLimits: fixtureQueryLimits)
        XCTAssertTrue(snapshots.isEmpty)
        let requests = await transport.recordedRequests()
        XCTAssertTrue(requests.isEmpty)
    }

    func testGlobalSearchGroupsDiscoveredRepositoriesWithOneRequest() async throws {
        let transport = PullRequestRoutingHTTPTransport { _ in
            Data(#"{"data":{"search":{"issueCount":2,"pageInfo":{"hasNextPage":false,"endCursor":null},"nodes":[{"__typename":"PullRequest","repository":{"nameWithOwner":"outside/first"},"number":1,"title":"First","url":"https://github.com/outside/first/pull/1","isDraft":false,"updatedAt":"2026-10-08T10:00:00Z"},{"__typename":"PullRequest","repository":{"nameWithOwner":"outside/second"},"number":1,"title":"Second","url":"https://github.com/outside/second/pull/1","isDraft":false,"updatedAt":"2026-10-08T10:00:00Z"}]}}}"#.utf8)
        }
        let client = makePullRequestTestClient(transport: transport)
        let snapshots = try await client.listPullRequestSnapshots(for: [
            try XCTUnwrap(GitHubRepository(owner: "configured", name: "one")),
            try XCTUnwrap(GitHubRepository(owner: "configured", name: "two"))
        ], scope: .mine, queryLimits: fixtureQueryLimits)
        XCTAssertEqual(snapshots.map(\.repository.fullName).sorted(), ["outside/first", "outside/second"])
        XCTAssertEqual(snapshots.flatMap(\.pullRequests).map(\.id).sorted(), ["outside/first#1", "outside/second#1"])
        let requests = await transport.recordedRequests()
        XCTAssertEqual(requests.count, 1)
        let payload = try JSONDecoder().decode(PullRequestGraphQLPayload.self, from: XCTUnwrap(requests.first?.httpBody))
        XCTAssertFalse(payload.variables.searchQuery.contains("repo:"))
    }

    func testMergeabilityIsMappedIndependentlyOfApprovalAndChecks() async throws {
        let repository = try XCTUnwrap(GitHubRepository(owner: "cli", name: "cli"))
        for (raw, expected) in [("CONFLICTING", MergeableState.conflicting), ("MERGEABLE", .mergeable), ("UNKNOWN", .unknown), ("FUTURE_VALUE", .unknown), ("", .unknown)] {
            let fixture = try XCTUnwrap(JSONSerialization.jsonObject(with: try pullRequestFixture(named: "approved_pr")) as? [String: Any])
            var data = try XCTUnwrap(fixture["data"] as? [String: Any])
            var search = try XCTUnwrap(data["search"] as? [String: Any])
            var nodes = try XCTUnwrap(search["nodes"] as? [[String: Any]])
            nodes[0]["mergeable"] = raw.isEmpty ? nil : raw
            nodes[0]["statusCheckRollup"] = ["state": "SUCCESS", "contexts": ["nodes": []]]
            search["nodes"] = nodes; data["search"] = search
            let client = makeClient(results: [.success(
                data: try JSONSerialization.data(withJSONObject: ["data": data]),
                response: makePullRequestTestHTTPResponse(url: "https://api.github.example/graphql", statusCode: 200)
            )])
            let snapshots = try await client.listPullRequestSnapshots(for: [repository], scope: .mine, queryLimits: fixtureQueryLimits)
            let item = try XCTUnwrap(snapshots.first?.pullRequests.first)
            XCTAssertEqual(item.mergeable, expected, "Snapshot mergeability for \(raw)")
            XCTAssertEqual(item.reviewStatus, .approved, "Approval does not imply conflict-free status")
            XCTAssertEqual(item.checkRollupState, .passing)
        }
    }

    func testListPullRequestSnapshotsReturnsEmptyListForNoPullRequestsFixture() async throws {
        let repository = try XCTUnwrap(GitHubRepository(owner: "openai", name: "codex"))
        let client = makeClient(
            results: [
                .success(
                    data: try pullRequestFixture(named: "no_prs"),
                    response: makePullRequestTestHTTPResponse(url: "https://api.github.example/graphql", statusCode: 200)
                )
            ]
        )

        let snapshots = try await client.listPullRequestSnapshots(for: [repository], scope: .mine, queryLimits: fixtureQueryLimits)

        XCTAssertTrue(snapshots.isEmpty)
    }

    func testListPullRequestSnapshotsMapsApprovedPullRequestFixture() async throws {
        let repository = try XCTUnwrap(GitHubRepository(owner: "cli", name: "cli"))
        let client = makeClient(
            results: [
                .success(
                    data: try pullRequestFixture(named: "approved_pr"),
                    response: makePullRequestTestHTTPResponse(url: "https://api.github.example/graphql", statusCode: 200)
                )
            ]
        )

        let snapshots = try await client.listPullRequestSnapshots(for: [repository], scope: .mine, queryLimits: fixtureQueryLimits)
        let pullRequest = try XCTUnwrap(snapshots.first?.pullRequests.first)

        XCTAssertEqual(pullRequest.reviewStatus, .approved)
        XCTAssertEqual(pullRequest.createdAt, ISO8601DateFormatter().date(from: "2026-04-01T06:01:33Z"))
        XCTAssertEqual(pullRequest.authorLogin, "dependabot")
        XCTAssertEqual(pullRequest.checkRollupState, .passing)
        XCTAssertEqual(pullRequest.unresolvedReviewThreadCount, 0)
        XCTAssertEqual(pullRequest.checkRuns.first?.workflowRun?.id, 123456789)
        XCTAssertEqual(pullRequest.checkRuns.first?.appSlug, "github-actions")
        XCTAssertEqual(pullRequest.statusContexts.first?.context, "mergeable")
    }

    func testListPullRequestSnapshotsMapsReviewRequiredFixtureCountingOnlyActiveThreads() async throws {
        let repository = try XCTUnwrap(GitHubRepository(owner: "cli", name: "cli"))
        let client = makeClient(
            results: [
                .success(
                    data: try pullRequestFixture(named: "review_required_pr"),
                    response: makePullRequestTestHTTPResponse(url: "https://api.github.example/graphql", statusCode: 200)
                )
            ]
        )

        let snapshots = try await client.listPullRequestSnapshots(for: [repository], scope: .mine, queryLimits: fixtureQueryLimits)
        let pullRequest = try XCTUnwrap(snapshots.first?.pullRequests.first)

        XCTAssertEqual(pullRequest.reviewStatus, .reviewRequired)
        XCTAssertEqual(pullRequest.checkRollupState, .pending)
        XCTAssertEqual(pullRequest.unresolvedReviewThreadCount, 2)
        XCTAssertEqual(
            pullRequest.unresolvedReviewComments.map(\.authorLogin),
            ["octocat", "monalisa"]
        )
        XCTAssertEqual(
            pullRequest.unresolvedReviewComments.map(\.filePath),
            ["Sources/Feature/CallView.swift", "Sources/Core/Store.swift"]
        )
        XCTAssertEqual(
            pullRequest.unresolvedReviewComments.first?.authorAvatarURL?.absoluteString,
            "https://avatars.githubusercontent.com/u/583231?s=56&v=4"
        )
        XCTAssertEqual(
            pullRequest.unresolvedReviewComments.first?.createdAt,
            ISO8601DateFormatter().date(from: "2026-04-14T07:00:00Z")
        )
        XCTAssertNil(pullRequest.unresolvedReviewComments.last?.authorAvatarURL)
        XCTAssertNil(pullRequest.unresolvedReviewComments.last?.createdAt)
    }

    func testListPullRequestSnapshotsMapsDraftPullRequestFixture() async throws {
        let repository = try XCTUnwrap(GitHubRepository(owner: "cli", name: "cli"))
        let client = makeClient(
            results: [
                .success(
                    data: try pullRequestFixture(named: "draft_pr"),
                    response: makePullRequestTestHTTPResponse(url: "https://api.github.example/graphql", statusCode: 200)
                )
            ]
        )

        let snapshots = try await client.listPullRequestSnapshots(for: [repository], scope: .mine, queryLimits: fixtureQueryLimits)
        let pullRequest = try XCTUnwrap(snapshots.first?.pullRequests.first)

        XCTAssertTrue(pullRequest.isDraft)
        XCTAssertEqual(pullRequest.reviewStatus, .none)
        XCTAssertEqual(pullRequest.checkRollupState, .failing)
    }

    func testListPullRequestSnapshotsBuildsGlobalAuthoredQuery() async throws {
        let repository = try XCTUnwrap(GitHubRepository(owner: "openai", name: "codex"))
        let transport = PullRequestQueuedHTTPTransport(
            results: [
                .success(
                    data: try pullRequestFixture(named: "no_prs"),
                    response: makePullRequestTestHTTPResponse(url: "https://api.github.example/graphql", statusCode: 200)
                )
            ]
        )
        let client = makePullRequestTestClient(transport: transport)

        _ = try await client.listPullRequestSnapshots(for: [repository], scope: .mine, queryLimits: fixtureQueryLimits)

        let requests = await transport.recordedRequests()
        let request = try XCTUnwrap(requests.first)
        let body = try XCTUnwrap(request.httpBody)
        let payload = try JSONDecoder().decode(PullRequestGraphQLPayload.self, from: body)

        XCTAssertEqual(request.url?.absoluteString, "https://api.github.example/graphql")
        XCTAssertEqual(request.httpMethod, "POST")
        XCTAssertEqual(request.value(forHTTPHeaderField: "Authorization"), "Bearer access-token")
        XCTAssertTrue(payload.query.contains("search(query: $searchQuery, type: ISSUE"))
        XCTAssertEqual(payload.variables.searchQuery, "is:pr is:open author:@me archived:false sort:updated-desc")
    }

    func testSearchQueryClampsOnlyToGitHubConnectionBounds() async throws {
        let limits = PullRequestSnapshotQueryLimits(
            searchResultLimit: 101,
            reviewThreadLimit: 0,
            reviewThreadCommentLimit: 80,
            checkContextLimit: -1
        )
        let query = try await recordedSearchQuery(limits: limits)
        XCTAssertTrue(query.contains("search(query: $searchQuery, type: ISSUE, first: 100, after: $cursor)"))
        XCTAssertTrue(query.contains("reviewThreads(first: 1)"))
        XCTAssertTrue(query.contains("comments(last: 80)"))
        XCTAssertTrue(query.contains("contexts(first: 1)"))
    }

    func testSearchQueryUsesCallerConnectionLimits() async throws {
        let query = try await recordedSearchQuery(limits: PullRequestSnapshotQueryLimits(
            searchResultLimit: 7,
            reviewThreadLimit: 8,
            reviewThreadCommentLimit: 4,
            checkContextLimit: 9
        ))

        XCTAssertTrue(query.contains("search(query: $searchQuery, type: ISSUE, first: 7, after: $cursor)"))
        XCTAssertTrue(query.contains("reviewThreads(first: 8)"))
        XCTAssertTrue(query.contains("comments(last: 4)"))
        XCTAssertTrue(query.contains("contexts(first: 9)"))
    }

    func testListPullRequestSnapshotsBuildsRequestedReviewsQuery() async throws {
        let repository = try XCTUnwrap(GitHubRepository(owner: "openai", name: "codex"))
        let transport = PullRequestQueuedHTTPTransport(
            results: [
                .success(
                    data: try pullRequestFixture(named: "no_prs"),
                    response: makePullRequestTestHTTPResponse(url: "https://api.github.example/graphql", statusCode: 200)
                )
            ]
        )
        let client = makePullRequestTestClient(transport: transport)

        _ = try await client.listPullRequestSnapshots(
            for: [repository],
            scope: .reviewRequested,
            queryLimits: fixtureQueryLimits
        )

        let requests = await transport.recordedRequests()
        let request = try XCTUnwrap(requests.first)
        let body = try XCTUnwrap(request.httpBody)
        let payload = try JSONDecoder().decode(PullRequestGraphQLPayload.self, from: body)

        XCTAssertEqual(payload.variables.searchQuery, "is:pr is:open review-requested:@me archived:false sort:updated-desc")
    }

    func testGlobalSearchLoadsEveryPageAndDeduplicatesMovingResults() async throws {
        let transport = PullRequestQueuedHTTPTransport(results: [
            .success(data: try searchPage(repositories: ["outside/first"], hasNextPage: true, endCursor: "page-one", issueCount: 2),
                     response: makePullRequestTestHTTPResponse(url: "https://api.github.example/graphql", statusCode: 200)),
            .success(data: try searchPage(repositories: ["outside/first", "outside/second"], issueCount: 2),
                     response: makePullRequestTestHTTPResponse(url: "https://api.github.example/graphql", statusCode: 200))
        ])
        let client = makePullRequestTestClient(transport: transport)
        let snapshots = try await client.listPullRequestSnapshots(
            for: [],
            scope: .mine,
            queryLimits: .init(searchResultLimit: 1, reviewThreadLimit: 8, reviewThreadCommentLimit: 4, checkContextLimit: 9)
        )
        XCTAssertEqual(snapshots.map(\.repository.fullName), ["outside/first", "outside/second"])
        XCTAssertEqual(snapshots.flatMap(\.pullRequests).count, 2)
        let requests = await transport.recordedRequests()
        let payloads = try requests.map { try JSONDecoder().decode(PullRequestGraphQLPayload.self, from: XCTUnwrap($0.httpBody)) }
        XCTAssertEqual(payloads.map(\.variables.cursor), [nil, "page-one"])
        XCTAssertTrue(payloads.allSatisfy { !$0.variables.searchQuery.contains("repo:") })
    }

    func testLaterSearchPageFailureDoesNotReturnAnIncompleteCategory() async throws {
        let client = makeClient(results: [
            .success(data: try searchPage(repositories: ["outside/first"], hasNextPage: true, endCursor: "page-one", issueCount: 2),
                     response: makePullRequestTestHTTPResponse(url: "https://api.github.example/graphql", statusCode: 200)),
            .failure(GitHubAPIClientError.transportFailed(message: "network unavailable"))
        ])
        do {
            _ = try await client.listPullRequestSnapshots(for: [], scope: .mine, queryLimits: fixtureQueryLimits)
            XCTFail("An incomplete category must not be reported as loaded")
        } catch let error as PullRequestSnapshotServiceError {
            XCTAssertTrue(error.localizedDescription.contains("network unavailable"))
        }
    }

    func testAccessibleSearchKeepsAvailableRowsAcrossPages() async throws {
        let transport = PullRequestQueuedHTTPTransport(results: [
            .success(
                data: try searchPage(
                    repositories: ["outside/first"], hasNextPage: true, endCursor: "next",
                    issueCount: 4, accessDeniedMessage: "This organization uses an IP allowlist."
                ),
                response: makePullRequestTestHTTPResponse(url: "https://api.github.example/graphql", statusCode: 200)
            ),
            .success(
                data: try searchPage(
                    repositories: ["outside/second"], issueCount: 4,
                    accessDeniedMessage: "This organization uses an IP allowlist."
                ),
                response: makePullRequestTestHTTPResponse(url: "https://api.github.example/graphql", statusCode: 200)
            ),
        ])
        let client = makePullRequestTestClient(transport: transport)

        let result = try await client.listAccessiblePullRequestSnapshots(for: [], scope: .mine, queryLimits: fixtureQueryLimits)

        XCTAssertEqual(result.snapshots.map(\.repository.fullName), ["outside/first", "outside/second"])
        XCTAssertEqual(result.accessMessages, ["This organization uses an IP allowlist."])
        let requests = await transport.recordedRequests()
        let payloads = try requests.map { try JSONDecoder().decode(PullRequestGraphQLPayload.self, from: XCTUnwrap($0.httpBody)) }
        XCTAssertEqual(payloads.map(\.variables.cursor), [nil, "next"])
    }

    func testStrictSearchPreservesForbiddenErrorWhenAResultIsNull() async throws {
        let client = makeClient(results: [.success(
            data: try searchPage(repositories: ["outside/first"], accessDeniedMessage: "Access restricted."),
            response: makePullRequestTestHTTPResponse(url: "https://api.github.example/graphql", statusCode: 200)
        )])

        do {
            _ = try await client.listPullRequestSnapshots(for: [], scope: .mine, queryLimits: fixtureQueryLimits)
            XCTFail("The strict search requires complete results")
        } catch let error as PullRequestSnapshotServiceError {
            XCTAssertEqual(error, .requestFailed(
                message: "Access restricted.",
                underlying: .graphQLRequestFailed(messages: ["Access restricted."])
            ))
        }
    }

    @MainActor
    func testStrictAndPartialSearchShareTheWireResponseAndInterpretItIndependently() async throws {
        let transport = GitHubReadFixture.GatedTransport()
        defer { Task { await transport.close() } }
        let fixture = GitHubReadFixture()
        let client = fixture.client(transport)
        let limits = fixtureQueryLimits
        let strict = Task { try await client.listPullRequestSnapshots(for: [], scope: .mine, queryLimits: limits) }
        let partial = Task { try await client.listAccessiblePullRequestSnapshots(for: [], scope: .mine, queryLimits: limits) }
        try await fixture.eventually { await client.api.reads.pendingSubscriberCount == 2 }
        try await fixture.eventually { await transport.requests.count >= 1 }
        try await transport.complete(0, with: .init(data: searchPage(
            repositories: ["outside/first"], accessDeniedMessage: "Access restricted."
        )))
        await transport.close()

        do {
            _ = try await strict.value
            XCTFail("Strict callers require complete results")
        } catch let error as PullRequestSnapshotServiceError {
            XCTAssertEqual(error, .requestFailed(
                message: "Access restricted.", underlying: .graphQLRequestFailed(messages: ["Access restricted."])
            ))
        }
        let allowed = try await partial.value
        let requests = await transport.requests
        XCTAssertEqual(allowed.snapshots.map(\.repository.fullName), ["outside/first"])
        XCTAssertEqual(allowed.accessMessages, ["Access restricted."])
        XCTAssertEqual(requests.count, 1)
    }

    func testAccessibleSearchPreservesQueryFailureWhenSearchDataIsNull() async throws {
        let client = makeClient(results: [.success(
            data: Data(#"{"errors":[{"type":"RATE_LIMITED","path":["search"],"message":"API rate limit exceeded."}],"data":{"search":null}}"#.utf8),
            response: makePullRequestTestHTTPResponse(url: "https://api.github.example/graphql", statusCode: 200)
        )])

        do {
            _ = try await client.listAccessiblePullRequestSnapshots(for: [], scope: .mine, queryLimits: fixtureQueryLimits)
            XCTFail("A query failure must not appear as partial access")
        } catch let error as PullRequestSnapshotServiceError {
            XCTAssertEqual(error, .requestFailed(
                message: "API rate limit exceeded.",
                underlying: .rateLimited(GitHubRateLimitError(
                    kind: .primary, statusCode: 200, resource: nil,
                    retryAt: Date(timeIntervalSince1970: 60), message: "API rate limit exceeded."
                ))
            ))
        }
    }

    func testGlobalSearchRejectsMissingAndRepeatedPaginationCursors() async throws {
        for cursor in [nil, "", "repeated"] as [String?] {
            let page = try searchPage(repositories: ["outside/first"], hasNextPage: true, endCursor: cursor, issueCount: 2)
            let transport = PullRequestRoutingHTTPTransport { _ in page }
            let client = makePullRequestTestClient(transport: transport)
            do {
                _ = try await client.listPullRequestSnapshots(for: [], scope: .mine, queryLimits: fixtureQueryLimits)
                XCTFail("Invalid pagination must fail rather than truncate or loop")
            } catch let error as PullRequestSnapshotServiceError {
                XCTAssertTrue(error.localizedDescription.contains("pagination cursor"))
            }
        }
    }

    func testGlobalSearchReportsGitHubResultLimitInsteadOfTruncating() async throws {
        let client = makeClient(results: [.success(
            data: try searchPage(repositories: [], issueCount: 1_001),
            response: makePullRequestTestHTTPResponse(url: "https://api.github.example/graphql", statusCode: 200)
        )])
        do {
            _ = try await client.listPullRequestSnapshots(for: [], scope: .mine, queryLimits: fixtureQueryLimits)
            XCTFail("A category above GitHub's search limit must not appear complete")
        } catch let error as PullRequestSnapshotServiceError {
            XCTAssertTrue(error.localizedDescription.contains("1,000-result search limit"))
        }
    }

    func testGlobalSearchRejectsPullRequestsWithoutRepositoryIdentity() async throws {
        var page = try XCTUnwrap(JSONSerialization.jsonObject(with: searchPage(repositories: ["outside/first"])) as? [String: Any])
        var data = try XCTUnwrap(page["data"] as? [String: Any])
        var search = try XCTUnwrap(data["search"] as? [String: Any])
        var nodes = try XCTUnwrap(search["nodes"] as? [[String: Any]])
        nodes[0].removeValue(forKey: "repository")
        search["nodes"] = nodes; data["search"] = search; page["data"] = data
        let client = makeClient(results: [.success(
            data: try JSONSerialization.data(withJSONObject: page),
            response: makePullRequestTestHTTPResponse(url: "https://api.github.example/graphql", statusCode: 200)
        )])
        do {
            _ = try await client.listPullRequestSnapshots(for: [], scope: .mine, queryLimits: fixtureQueryLimits)
            XCTFail("A PR without repository identity cannot be grouped safely")
        } catch let error as PullRequestSnapshotServiceError {
            XCTAssertTrue(error.localizedDescription.contains("repository"))
        }
    }

    func testListPullRequestSnapshotsFormatsGitHubAPIErrorsForDisplay() async throws {
        let repository = try XCTUnwrap(GitHubRepository(owner: "ipavlidakis", name: "gh-orchestrator"))
        let client = makeClient(
            results: [
                .success(
                    data: Data(#"{"errors":[{"message":"API rate limit exceeded for user ID 472467."}]}"#.utf8),
                    response: makePullRequestTestHTTPResponse(url: "https://api.github.example/graphql", statusCode: 403)
                )
            ]
        )

        do {
            _ = try await client.listPullRequestSnapshots(for: [repository], scope: .mine, queryLimits: fixtureQueryLimits)
            XCTFail("Expected listPullRequestSnapshots to throw")
        } catch let error as PullRequestSnapshotServiceError {
            guard case .requestFailed(_, let underlying) = error else { return XCTFail("Expected a request failure") }
            XCTAssertEqual(underlying, .rateLimited(GitHubRateLimitError(
                kind: .primary, statusCode: 403, resource: nil, retryAt: Date(timeIntervalSince1970: 60),
                message: "API rate limit exceeded for user ID 472467."
            )))
            XCTAssertEqual(
                error.localizedDescription,
                "Failed to load pull requests: API rate limit exceeded for user ID 472467."
            )
        } catch {
            XCTFail("Unexpected error: \(error)")
        }
    }

    private let fixtureQueryLimits = PullRequestSnapshotQueryLimits(
        searchResultLimit: 10,
        reviewThreadLimit: 10,
        reviewThreadCommentLimit: 5,
        checkContextLimit: 15
    )

    private func recordedSearchQuery(limits: PullRequestSnapshotQueryLimits) async throws -> String {
        let transport = PullRequestQueuedHTTPTransport(results: [.success(
            data: try pullRequestFixture(named: "no_prs"),
            response: makePullRequestTestHTTPResponse(url: "https://api.github.example/graphql", statusCode: 200)
        )])
        let client = makePullRequestTestClient(transport: transport)
        _ = try await client.listPullRequestSnapshots(for: [], scope: .mine, queryLimits: limits)

        let requests = await transport.recordedRequests()
        let body = try XCTUnwrap(requests.first?.httpBody)
        return try JSONDecoder().decode(PullRequestGraphQLPayload.self, from: body).query
    }

    private func searchPage(
        repositories: [String],
        hasNextPage: Bool = false,
        endCursor: String? = nil,
        issueCount: Int? = nil,
        accessDeniedMessage: String? = nil
    ) throws -> Data {
        let fixture = try XCTUnwrap(JSONSerialization.jsonObject(with: try pullRequestFixture(named: "approved_pr")) as? [String: Any])
        let data = try XCTUnwrap(fixture["data"] as? [String: Any])
        let search = try XCTUnwrap(data["search"] as? [String: Any])
        let template = try XCTUnwrap((search["nodes"] as? [[String: Any]])?.first)
        var nodes: [Any] = repositories.map { repository -> [String: Any] in
            var node = template
            node["repository"] = ["nameWithOwner": repository]
            node["url"] = "https://github.com/\(repository)/pull/13152"
            return node
        }
        if accessDeniedMessage != nil { nodes.insert(NSNull(), at: 0) }
        var envelope: [String: Any] = ["data": ["search": [
            "nodes": nodes,
            "issueCount": issueCount ?? nodes.count,
            "pageInfo": ["hasNextPage": hasNextPage, "endCursor": endCursor.map { $0 as Any } ?? NSNull()]
        ]]]
        if let message = accessDeniedMessage {
            envelope["errors"] = [["type": "FORBIDDEN", "path": ["search", "nodes", 0], "message": message]]
        }
        return try JSONSerialization.data(withJSONObject: envelope)
    }

    private func makeClient(
        results: [PullRequestQueuedHTTPTransport.Result]
    ) -> GitHubClient {
        makePullRequestTestClient(transport: PullRequestQueuedHTTPTransport(results: results))
    }

    private struct PullRequestGraphQLPayload: Decodable {
        let query: String
        let variables: Variables

        struct Variables: Decodable {
            let searchQuery: String
            let cursor: String?
        }
    }
}
