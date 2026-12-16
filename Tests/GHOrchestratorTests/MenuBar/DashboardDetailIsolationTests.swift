import GitHubCoreModels
import Foundation
import GHOrchestratorCore
import struct GHOrchestratorCore.PullRequestItem
import GitHubCore
import XCTest
@testable import GHOrchestrator

@MainActor
final class DashboardDetailIsolationTests: XCTestCase {
    func testRowsPublishWhileDetailsAreBlockedAndLatePreviousHeadCannotReplaceThem() async throws {
        let transport = Transport()
        let model = makeModel(transport)
        let retainedID = "fixture/one#1"
        let secondID = "fixture/two#2"
        defer { Task { await transport.releaseOldCheck() } }

        try await waitUntil { model.lastRefreshedAt != nil }
        XCTAssertEqual(rows(model).map(\.id), [retainedID, secondID])
        XCTAssertEqual(rows(model).map(\.checkRollupState), [.pending, .unavailable])
        XCTAssertTrue(rows(model).allSatisfy { !$0.isReadyToMerge })
        XCTAssertEqual(model.checkDetails(for: retainedID), .unloaded)
        let beforeOpening = await transport.paths
        XCTAssertEqual(beforeOpening, ["/graphql"])

        model.toggleChecksExpansion(for: retainedID)
        try await waitUntil { await transport.isOldCheckBlocked }
        XCTAssertEqual(model.checkDetails(for: retainedID), .loading(nil))
        XCTAssertEqual(rows(model).count, 2)

        await transport.forcePush()
        model.refresh()
        try await waitUntil { model.checkDetails(for: retainedID).value?.isEmpty == true }
        XCTAssertEqual(rows(model).map(\.checkRollupState), [.none, .unavailable])
        XCTAssertEqual(model.attentionCount, 0)
        await transport.releaseOldCheck()
        try await waitUntil { await transport.didReturnOldCheck }
        XCTAssertEqual(model.checkDetails(for: retainedID), .loaded(DashboardChecks(workflowRuns: [], externalChecks: [])))

        model.toggleChecksExpansion(for: secondID)
        try await waitUntil {
            if case .failed = model.checkDetails(for: secondID) { return true }
            return false
        }
        XCTAssertEqual(rows(model).map(\.id), [retainedID, secondID])
        XCTAssertNil(model.refreshWarningMessage)
        XCTAssertTrue(model.expandedChecksPullRequestIDs.contains(secondID))

        await transport.recoverSecondCheck()
        model.retryExpandedDetail(for: secondID)
        try await waitUntil { model.checkDetails(for: secondID).value?.externalChecks.first?.name == "External CI" }
        XCTAssertEqual(rows(model).map(\.checkRollupState), [.none, .unavailable])
    }

    func testRepositoryFocusAndSignOutClearABlockedDetail() async throws {
        let transport = Transport()
        let model = makeModel(transport)
        let id = "fixture/one#1"
        defer { Task { await transport.releaseOldCheck() } }

        try await waitUntil { model.lastRefreshedAt != nil }
        model.toggleChecksExpansion(for: id)
        try await waitUntil { await transport.isOldCheckBlocked }

        model.setFocusedRepositoryID("fixture/two")
        XCTAssertEqual(model.checkDetails(for: id), .unloaded)
        XCTAssertEqual(rows(model).map(\.id), ["fixture/two#2"])
        model.setAuthenticationState(.signedOut)
        await transport.releaseOldCheck()
        try await waitUntil { await transport.didReturnOldCheck }
        XCTAssertEqual(model.contentState, .signedOut)
        XCTAssertEqual(model.checkDetails(for: id), .unloaded)
    }

    private func makeModel(_ transport: Transport) -> MenuBarDashboardModel {
        let storage = FileManager.default.temporaryDirectory.appendingPathComponent(UUID().uuidString)
        addTeardownBlock { try? FileManager.default.removeItem(at: storage) }
        let store = SettingsStore(storageURL: storage.appendingPathComponent("settings.json"))
        let client = GitHubClient(
            transport: transport, credentialSource: Credential(),
            apiBaseURL: URL(string: "https://api.example.test")!,
            graphQLURL: URL(string: "https://api.example.test/graphql")!,
            now: { .now }, readPolicy: .standard
        )
        return MenuBarDashboardModel(
            settingsStore: store,
            dataSource: LiveDashboardDataSource(listing: client, details: client),
            sleeper: NoPolling(),
            authenticationState: .authenticated(username: "fixture")
        )
    }

    private func rows(_ model: MenuBarDashboardModel) -> [PullRequestItem] {
        guard case .loaded(let sections) = model.contentState else { return [] }
        return sections.flatMap(\.pullRequests)
    }

    private func waitUntil(_ condition: () async -> Bool) async throws {
        let deadline = ContinuousClock.now + .seconds(5)
        while await !condition() {
            guard ContinuousClock.now < deadline else {
                XCTFail("Dashboard fixture did not reach the expected state")
                throw URLError(.timedOut)
            }
            try await Task.sleep(for: .milliseconds(5))
        }
    }

    private struct Credential: GitHubCredentialSource {
        func loadSession() throws -> GitHubCoreModels.GitHubSession? {
            GitHubCoreModels.GitHubSession(accessToken: "fixture", tokenType: "Bearer")
        }
    }

    private struct NoPolling: DashboardSleepProviding {
        func sleep(for _: Duration) async throws { throw CancellationError() }
    }

    private actor Transport: GitHubCoreModels.GitHubHTTPTransport {
        private let oldHead = String(repeating: "a", count: 40)
        private let newHead = String(repeating: "b", count: 40)
        private let secondHead = String(repeating: "c", count: 40)
        private var wasPushed = false
        private var secondCheckHasRecovered = false
        private var oldCheck: CheckedContinuation<Void, Never>?
        private(set) var paths: [String] = []
        private(set) var didReturnOldCheck = false

        var isOldCheckBlocked: Bool { oldCheck != nil }

        func forcePush() { wasPushed = true }
        func recoverSecondCheck() { secondCheckHasRecovered = true }

        func releaseOldCheck() {
            oldCheck?.resume()
            oldCheck = nil
        }

        func data(for request: URLRequest) async throws -> (Data, URLResponse) {
            let url = try XCTUnwrap(request.url)
            let path = url.path
            paths.append(path)
            let body: [String: Any]
            var code = 200
            if path == "/graphql" {
                let payload = try JSONSerialization.jsonObject(with: XCTUnwrap(request.httpBody)) as? [String: Any]
                let query = try XCTUnwrap(payload?["query"] as? String)
                if query.contains("search(query:") {
                    let first = row(1, name: "one", head: wasPushed ? newHead : oldHead, rollup: wasPushed ? NSNull() : ["state": "PENDING"])
                    let second = row(2, name: "two", head: secondHead, rollup: nil)
                    body = ["data": ["search": ["issueCount": 2, "nodes": [first, second], "pageInfo": ["hasNextPage": false]]]]
                } else {
                    let number = (payload?["variables"] as? [String: Any])?["number"] as? Int
                    body = ["data": ["repository": ["pullRequest": ["headRefOid": number == 1 ? newHead : secondHead]]]]
                }
            } else if path.hasSuffix("/check-runs") {
                if path.contains(oldHead) {
                    await withCheckedContinuation { oldCheck = $0 }
                    didReturnOldCheck = true
                }
                if path.contains(secondHead), !secondCheckHasRecovered { code = 500 }
                body = ["check_runs": []]
            } else if path.hasSuffix("/status") {
                let sha = String(url.deletingLastPathComponent().lastPathComponent)
                let statuses = sha == secondHead ? [["context": "External CI", "state": "failure"]] : []
                body = ["sha": sha, "statuses": statuses]
            } else {
                throw URLError(.unsupportedURL)
            }
            return (try JSONSerialization.data(withJSONObject: body), HTTPURLResponse(
                url: url, statusCode: code, httpVersion: nil, headerFields: nil
            )!)
        }

        private func row(_ number: Int, name: String, head: String, rollup: Any?) -> [String: Any] {
            var commit: [String: Any] = ["oid": head]
            commit["statusCheckRollup"] = rollup
            return [
                "__typename": "PullRequest", "repository": ["nameWithOwner": "fixture/\(name)"],
                "number": number, "title": "Pull request \(number)", "url": "https://github.com/fixture/\(name)/pull/\(number)",
                "isDraft": false, "updatedAt": "2026-12-01T10:00:00Z", "mergeable": "MERGEABLE",
                "reviewDecision": "APPROVED", "headRefOid": head, "commits": ["nodes": [["commit": commit]]],
            ]
        }
    }
}
