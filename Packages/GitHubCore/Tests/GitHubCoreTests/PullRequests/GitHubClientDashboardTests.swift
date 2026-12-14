import Foundation
#if canImport(FoundationNetworking)
import FoundationNetworking
#endif
import Testing
@testable import GitHubCore

struct GitHubClientDashboardTests {
    @Test
    func listingsDistinguishExternalFailureEmptyAndUnavailable() async throws {
        let transport = DashboardTransport()
        let client = makeClient(transport)
        let first = try await client.listDashboardPullRequests(for: [], scope: .reviewRequested, queryLimits: limits)
        let rows = first.snapshots.flatMap(\.pullRequests)
        #expect(rows.map(\.checkRollupState) == [.pending, .failing, .none, .unavailable, .unavailable])
        #expect(rows.allSatisfy { $0.checkRuns.isEmpty && $0.statusContexts.isEmpty && $0.unresolvedReviewComments.isEmpty })
        #expect(first.accessMessages == ["Checks restricted"])
        let records = await transport.records
        #expect(records.count == 1)
        #expect(records.first?.searchTerms?.contains("review-requested:@me") == true)
        #expect(records.first?.query?.contains("first: 7") == true)
        #expect(records.first?.query?.contains("contexts(") == false)
        #expect(records.first?.query?.contains("reviewThreads") == false)

        await transport.finishChecks()
        let updated = try await client.listDashboardPullRequests(for: [], scope: .reviewRequested, queryLimits: limits)
        let updatedRows = updated.snapshots.flatMap(\.pullRequests)
        #expect(updatedRows.first?.dashboardRevision == rows.first?.dashboardRevision)
        #expect(updatedRows.first?.checkRollupState == .passing)

        let external = try #require(rows[1].dashboardRevision)
        let checks = try await client.loadDashboardChecks(for: external, verdict: .failing, queryLimits: limits)
        #expect(checks.workflowRuns.isEmpty)
        #expect(checks.externalChecks.map(\.status) == ["failure"])
        #expect(checks.externalChecks.first?.detailsURL?.host == "ci.example")
        #expect(await transport.records.allSatisfy { !$0.path.contains("/actions/") })
    }

    @Test(arguments: [31, 100, 101])
    func dashboardJobsPageAndRevalidateWithoutReusingPreRerunDetails(jobCount: Int) async throws {
        let transport = DashboardTransport(jobCount: jobCount)
        let client = makeClient(transport)
        let revision = try await firstRevision(client)
        let active = try await client.loadDashboardChecks(for: revision, verdict: .pending, queryLimits: limits)
        let activeRun = try #require(active.workflowRuns.first)
        #expect(activeRun.jobs.count == jobCount)
        #expect(activeRun.status == "in_progress")

        await transport.finishChecks()
        let completed = try await client.loadDashboardChecks(for: revision, verdict: .pending, queryLimits: limits)
        let completedRun = try #require(completed.workflowRuns.first)
        #expect(completedRun.jobs.map(\.id) == Array(1...jobCount))
        #expect(completedRun.status == "completed")
        #expect(completedRun.jobs.first?.detailsURL?.lastPathComponent == "1")
        #expect(completedRun.jobs.first?.steps.first?.detailsURL?.fragment == "step:2:1")
        #expect(completed.externalChecks.map(\.status) == ["success"])

        let revalidated = try await client.loadDashboardChecks(for: revision, verdict: .passing, queryLimits: limits)
        #expect(revalidated == completed)
        let lastReads = await transport.records.suffix(4 + (jobCount + 29) / 30)
        let conditional = lastReads.filter { $0.path != "/graphql" }
        #expect(conditional.count == 3 + (jobCount + 29) / 30)
        #expect(conditional.allSatisfy { $0.status == 304 && $0.validator != nil })
        #expect(conditional.filter { $0.path.hasSuffix("/jobs") }.map(\.page) == Array(1...((jobCount + 29) / 30)))

        try await client.rerunDashboardWorkflowJob(for: revision, runID: completedRun.id, jobID: 1)
        let requeued = try await client.loadDashboardChecks(for: revision, verdict: .passing, queryLimits: limits)
        #expect(requeued.workflowRuns.first?.status == "in_progress")
        #expect(requeued.workflowRuns.first?.jobs.first?.status == "in_progress")
        let requests = await transport.records
        #expect(requests.filter { $0.path.hasSuffix("/rerun") }.count == 1)
        let freshReads = requests.suffix(4 + (jobCount + 29) / 30)
        #expect(freshReads.allSatisfy { $0.status == 200 && $0.validator == nil })
    }

    @Test
    func boundedFallbackRevalidatesTheHeadBeforePublishing() async throws {
        let transport = DashboardTransport(restSupported: false)
        let client = makeClient(transport)
        let revision = try await firstRevision(client)
        let value = try await client.loadDashboardChecks(for: revision, verdict: .pending, queryLimits: limits)
        #expect(value.externalChecks.map(\.name) == ["External CI"])
        #expect(await transport.records.contains { $0.query?.contains("contexts(first: 9)") == true })
        #expect(await transport.records.allSatisfy { !$0.path.contains("/actions/") })

        await transport.forcePushAfterFallback()
        await #expect(throws: DashboardDetailError.changedHead) {
            _ = try await client.loadDashboardChecks(for: revision, verdict: .pending, queryLimits: limits)
        }
    }

    @Test
    func invalidatedCredentialsCannotReuseAListedRevision() async throws {
        let transport = DashboardTransport()
        let client = makeClient(transport)
        let revision = try await firstRevision(client)
        await client.invalidateReads()
        await #expect(throws: DashboardDetailError.changedSession) {
            _ = try await client.loadDashboardChecks(for: revision, verdict: .pending, queryLimits: limits)
        }
        #expect(await transport.records.count == 1)
    }

    @Test
    func dashboardRerunDoesNotPostIfCredentialsRotateDuringTheHeadCheck() async throws {
        let transport = DashboardTransport()
        let credentials = SwitchingActionsCredentials()
        credentials.setToken("original")
        let client = makeClient(transport, credentialSource: credentials)
        let revision = try await firstRevision(client)
        await transport.gateNextHeadCheck()
        let rerun = Task {
            try await client.rerunDashboardWorkflowJob(for: revision, runID: 99, jobID: 1)
        }
        defer {
            rerun.cancel()
            Task { await transport.releaseHeadCheck() }
        }
        let deadline = ContinuousClock.now + .seconds(5)
        while await !transport.isHeadCheckBlocked {
            try #require(ContinuousClock.now < deadline, "The head confirmation did not reach the fixture")
            try await Task.sleep(for: .milliseconds(5))
        }

        credentials.setToken("replacement")
        await transport.releaseHeadCheck()
        await #expect(throws: CancellationError.self) { try await rerun.value }
        #expect(await transport.records.allSatisfy { !$0.path.hasSuffix("/rerun") })
    }

    @Test
    func dashboardRerunCancelsOnlyTheMatchingViewerCheckRead() async throws {
        let transport = DashboardTransport()
        let client = makeClient(transport)
        let revision = try await firstRevision(client)
        let same = ViewerVariables(owner: "Fixture", name: "PROJECT", number: 1)
        let anotherPR = ViewerVariables(owner: "fixture", name: "project", number: 2)
        let anotherRepository = ViewerVariables(owner: "fixture", name: "another", number: 1)
        let matching = Task { try await viewerChecks(client, variables: same) }
        let differentPR = Task { try await viewerChecks(client, variables: anotherPR) }
        let differentRepository = Task { try await viewerChecks(client, variables: anotherRepository) }
        defer {
            matching.cancel()
            differentPR.cancel()
            differentRepository.cancel()
            Task { await transport.releaseViewerChecks() }
        }
        let deadline = ContinuousClock.now + .seconds(5)
        while await transport.blockedViewerReads < 3 {
            try #require(ContinuousClock.now < deadline, "Viewer reads did not reach the fixture")
            try await Task.sleep(for: .milliseconds(5))
        }

        try await client.rerunDashboardWorkflowJob(for: revision, runID: 99, jobID: 1)
        await transport.releaseViewerChecks()
        await #expect(throws: CancellationError.self) { _ = try await matching.value }
        #expect(try await differentPR.value.ok)
        #expect(try await differentRepository.value.ok)
    }

    private func viewerChecks(_ client: GitHubClient, variables: ViewerVariables) async throws -> ViewerChecks {
        try await client.api.graphQL(
            operation: "pullRequestChecks",
            query: "query ViewerChecks($owner: String!, $name: String!, $number: Int!) { ok }",
            variables: variables
        )
    }

    private struct ViewerVariables: Encodable, Sendable {
        let owner: String
        let name: String
        let number: Int
    }

    private struct ViewerChecks: Decodable, Sendable { let ok: Bool }

    private let limits = PullRequestSnapshotQueryLimits(
        searchResultLimit: 7, reviewThreadLimit: 8, reviewThreadCommentLimit: 4, checkContextLimit: 9
    )

    private func firstRevision(_ client: GitHubClient) async throws -> DashboardPullRequestRevision {
        let result = try await client.listDashboardPullRequests(for: [], scope: .mine, queryLimits: limits)
        return try #require(result.snapshots.first?.pullRequests.first?.dashboardRevision)
    }

    private func makeClient(
        _ transport: DashboardTransport,
        credentialSource: any GitHubCredentialSource = PullRequestTestCredentialSource()
    ) -> GitHubClient {
        GitHubClient(
            transport: transport, credentialSource: credentialSource,
            apiBaseURL: URL(string: "https://api.example.test")!,
            graphQLURL: URL(string: "https://api.example.test/graphql")!,
            now: { .now }, readPolicy: .standard
        )
    }

    private actor DashboardTransport: GitHubHTTPTransport {
        private let jobCount: Int
        private let restSupported: Bool
        private var checksCompleted = false
        private var pushesOnConfirmation = false
        private var version = 0
        private let head = String(repeating: "a", count: 40)
        private let externalHead = String(repeating: "b", count: 40)
        private(set) var records: [Record] = []
        private var blockedChecks: [CheckedContinuation<Void, Never>] = []
        private var gatesHeadCheck = false
        private var blockedHeadCheck: CheckedContinuation<Void, Never>?

        var isHeadCheckBlocked: Bool { blockedHeadCheck != nil }

        func gateNextHeadCheck() { gatesHeadCheck = true }

        func releaseHeadCheck() {
            blockedHeadCheck?.resume()
            blockedHeadCheck = nil
        }

        var blockedViewerReads: Int { blockedChecks.count }

        func releaseViewerChecks() {
            blockedChecks.forEach { $0.resume() }
            blockedChecks.removeAll()
        }

        struct Record {
            let path: String
            let page: Int
            let query: String?
            let searchTerms: String?
            let validator: String?
            let status: Int
        }

        init(jobCount: Int = 0, restSupported: Bool = true) {
            self.jobCount = jobCount
            self.restSupported = restSupported
        }

        func finishChecks() {
            checksCompleted = true
            version += 1
        }

        func forcePushAfterFallback() { pushesOnConfirmation = true }

        func data(for request: URLRequest) async throws -> (Data, URLResponse) {
            let url = try #require(request.url)
            let path = url.path
            let pathParts = path.split(separator: "/")
            let page = URLComponents(url: url, resolvingAgainstBaseURL: false)?.queryItems?
                .first { $0.name == "page" }?.value.flatMap(Int.init) ?? 1
            let supplied = request.value(forHTTPHeaderField: "If-None-Match")
            let etag = "\"v\(version)\""
            var query: String?
            var terms: String?
            var status = 200
            var body: [String: Any] = [:]
            var headers: [String: String] = [:]

            switch (request.httpMethod, path) {
            case ("POST", "/graphql"):
                let encoded = try #require(request.httpBody)
                let payload = try #require(JSONSerialization.jsonObject(with: encoded) as? [String: Any])
                query = payload["query"] as? String
                let vars = payload["variables"] as? [String: Any]
                terms = vars?["searchQuery"] as? String
                if query?.contains("query ViewerChecks") == true {
                    await withCheckedContinuation { blockedChecks.append($0) }
                    body = ["data": ["ok": true]]
                } else if query?.contains("search(query:") == true {
                    body = listing()
                } else if query?.contains("contexts(") == true {
                    body = detail([
                        "headRefOid": head,
                        "statusCheckRollup": ["contexts": ["nodes": [[
                            "__typename": "StatusContext", "context": "External CI", "state": "PENDING",
                        ]]]],
                    ])
                } else {
                    if gatesHeadCheck {
                        gatesHeadCheck = false
                        await withCheckedContinuation { blockedHeadCheck = $0 }
                    }
                    let isExternal = vars?["number"] as? Int == 2
                    body = detail(["headRefOid": isExternal || pushesOnConfirmation ? externalHead : head])
                }
            case ("POST", _) where path.hasSuffix("/rerun"):
                checksCompleted = false
                version += 1
                status = 201
            case ("GET", _) where !restSupported:
                status = 404
            case ("GET", _) where supplied == etag:
                status = 304
                headers["ETag"] = etag
            case ("GET", _) where path.hasSuffix("/check-runs"):
                headers["ETag"] = etag
                let checks: [[String: Any]] = path.contains(externalHead) ? [] : [[
                    "name": "Build", "head_sha": head, "status": checksCompleted ? "completed" : "in_progress",
                    "app": ["slug": "github-actions"], "details_url": "https://github.com/fixture/project/actions/runs/99/job/1",
                ]]
                body = ["check_runs": checks]
            case ("GET", _) where path.hasSuffix("/status"):
                headers["ETag"] = etag
                let isExternal = path.contains(externalHead)
                body = ["sha": String(pathParts[pathParts.count - 2]), "statuses": [[
                    "context": "External CI", "state": isExternal ? "failure" : (checksCompleted ? "success" : "pending"),
                    "target_url": "https://ci.example/job",
                ]]]
            case ("GET", _) where path.hasSuffix("/actions/runs"):
                headers["ETag"] = etag
                body = ["workflow_runs": [[
                    "id": 99, "name": "CI", "status": checksCompleted ? "completed" : "in_progress",
                ]]]
            case ("GET", _) where path.hasSuffix("/jobs"):
                headers["ETag"] = etag
                let start = 1 + (page - 1) * 30
                let end = min(page * 30, jobCount)
                let jobs = (start...end).map { job($0) }
                body = ["total_count": jobCount, "jobs": jobs]
            default:
                throw URLError(.unsupportedURL)
            }

            records.append(Record(path: path, page: page, query: query, searchTerms: terms, validator: supplied, status: status))
            let data = status == 304 ? Data() : try JSONSerialization.data(withJSONObject: body)
            return (data, HTTPURLResponse(url: url, statusCode: status, httpVersion: nil, headerFields: headers)!)
        }

        private func listing() -> [String: Any] {
            let nodes = [
                row(1, oid: head, rollup: ["state": checksCompleted ? "SUCCESS" : "PENDING"]),
                row(2, oid: externalHead, rollup: ["state": "FAILURE"]),
                row(3, oid: head, rollup: NSNull()),
                row(4, oid: head, rollup: nil),
                row(5, oid: head, rollup: ["state": "SUCCESS"]),
            ]
            return [
                "data": ["search": ["nodes": nodes, "issueCount": 5, "pageInfo": ["hasNextPage": false]]],
                "errors": [["type": "FORBIDDEN", "message": "Checks restricted", "path": ["search", "nodes", 4, "commits"]]],
            ]
        }

        private func row(_ number: Int, oid: String, rollup: Any?) -> [String: Any] {
            var commit: [String: Any] = ["oid": oid]
            commit["statusCheckRollup"] = rollup
            return [
                "__typename": "PullRequest", "repository": ["nameWithOwner": "fixture/project"],
                "number": number, "title": "Fixture", "url": "https://github.com/fixture/project/pull/\(number)",
                "isDraft": false, "updatedAt": "2026-12-01T10:00:00Z",
                "headRefOid": oid, "commits": ["nodes": [["commit": commit]]],
            ]
        }

        private func job(_ number: Int) -> [String: Any] {
            let active = !checksCompleted && number == 1
            var value: [String: Any] = [
                "id": number, "name": "Job \(number)", "status": active ? "in_progress" : "completed",
                "html_url": "https://github.com/fixture/project/actions/runs/99/job/\(number)",
                "steps": [["number": 2, "name": "Build", "status": active ? "in_progress" : "completed"]],
            ]
            if !active { value["conclusion"] = "success" }
            return value
        }

        private func detail(_ pullRequest: [String: Any]) -> [String: Any] {
            ["data": ["repository": ["pullRequest": pullRequest]]]
        }
    }
}
