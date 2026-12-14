import Foundation
#if canImport(FoundationNetworking)
import FoundationNetworking
#endif
import Testing
@testable import GitHubCore

struct ActionsCheckDiagnosticsTests {
    private let address = PullRequestAddress(repository: GitHubRepository(owner: "fixture", name: "project")!, number: 1)!

    @Test
    func openingActionsDetailsDoesNotReadLogsAndTheJobKeepsItsOwnAttempt() async throws {
        let transport = ActionsCheckFixture()
        let journal = ActionsCheckMetrics()
        let client = makeClient(transport, metrics: journal)
        let page = try await client.pullRequestChecks(address)
        let check = try #require(page.checks.nodes.first)
        let target = try #require(check.actionsTarget(in: address.repository))
        #expect(target == .job(id: 50, runID: 99))
        let revision = try #require(page.actionsRevision)
        let details = try await client.loadActionsCheckDetails(for: revision, target: target)
        #expect(details.jobID == 50)
        #expect(details.jobAttempt == 2)
        #expect(details.runID == 99)
        #expect(details.runAttempt == 3)
        #expect(details.isFailedRun)
        #expect(await transport.logRequests.isEmpty)

        let log = try await client.loadActionsJobLog(for: details)
        #expect(log.text.utf8.count == 40)
        #expect(!log.isTruncated)
        let legs = await transport.logRequests
        #expect(legs.count == 2)
        #expect(legs.map(\.api) == [true, false])
        #expect(legs.map(\.bound) == [0, 64 * 1024])
        #expect(legs.map(\.bearer) == [true, false])
        #expect(legs.allSatisfy { $0.cookiesDisabled && !$0.hasCookie })
        #expect(legs.last?.signedQueryIntact == true)
        #expect(await journal.endpoints.allSatisfy { !$0.contains("/logs") && !$0.contains("blob") })

        _ = try await client.loadActionsJobLog(for: details)
        #expect(await transport.logRequests.count == 4)
    }

    @Test(arguments: [
        "http://productionresultssa18.blob.core.windows.net/log?sig=fixture",
        "https://productionresultssa18.blob.core.windows.net.example.test/log?sig=fixture",
        "https://user@productionresultssa18.blob.core.windows.net/log?sig=fixture",
        "https://productionresultssa18.blob.core.windows.net:1234/log?sig=fixture",
        "https://productionresultssa999.blob.core.windows.net/log?sig=fixture",
        "https://productionresultssa18.blob.core.windows.net/log",
        "https://127.0.0.1/log?sig=fixture",
        "/relative?sig=fixture"
    ])
    func untrustedRedirectNeverMakesADownload(location: String) async throws {
        let transport = ActionsCheckFixture()
        await transport.setRedirect(location)
        let client = makeClient(transport)
        let details = try await job(client)
        await #expect(throws: ActionsCheckError.logRedirectRejected) {
            _ = try await client.loadActionsJobLog(for: details)
        }
        #expect(await transport.logRequests.count == 1)
    }

    @Test(arguments: [
        (403, 200, ActionsCheckError.logAccessDenied),
        (404, 200, ActionsCheckError.logUnavailable),
        (302, 403, ActionsCheckError.logExpired),
        (302, 410, ActionsCheckError.logExpired),
        (302, 404, ActionsCheckError.logUnavailable),
        (302, 302, ActionsCheckError.logRedirectRejected)
    ])
    func unavailableAndExpiredLogsHaveSafeErrors(apiStatus: Int, storageStatus: Int, expected: ActionsCheckError) async throws {
        let transport = ActionsCheckFixture()
        await transport.setRedirect(ActionsCheckFixture.storage, status: apiStatus)
        await transport.setDownload(storageStatus)
        let client = makeClient(transport)
        let details = try await job(client)
        await #expect(throws: expected) { _ = try await client.loadActionsJobLog(for: details) }
        #expect(await transport.logRequests.count == (apiStatus == 302 ? 2 : 1))
    }

    @Test
    func largeLogPreviewHasByteAndLineBounds() async throws {
        let transport = ActionsCheckFixture()
        let client = makeClient(transport)
        let details = try await job(client)
        await transport.setDownload(200, bytes: Data(repeating: 65, count: 200_000))
        let byteBound = try await client.loadActionsJobLog(for: details)
        #expect(byteBound.text.utf8.count == 65_536 && byteBound.truncation == .beginning)

        await transport.setDownload(200, bytes: Data((String(repeating: "A\r\n", count: 999) + "Z\r\n").utf8))
        let lineBound = try await client.loadActionsJobLog(for: details)
        #expect(lineBound.text.split(whereSeparator: \.isNewline).count == 400 && lineBound.truncation == .end)
        #expect(lineBound.text.last == "Z")
    }

    @Test
    func canceledOrChangedCredentialCannotPublishALateLog() async throws {
        let transport = ActionsCheckFixture()
        let credentials = SwitchingActionsCredentials()
        credentials.setToken("fixture")
        let client = makeClient(transport, credentials: credentials)
        let details = try await job(client)
        await transport.gateLogDownload()
        let canceled = Task { try await client.loadActionsJobLog(for: details) }
        defer {
            canceled.cancel()
            Task { await transport.releaseStorage() }
        }
        try await waitUntil { await transport.isStorageHeld }
        canceled.cancel()
        await transport.releaseStorage()
        await #expect(throws: CancellationError.self) { _ = try await canceled.value }

        await transport.gateLogDownload()
        let rotated = Task { try await client.loadActionsJobLog(for: details) }
        try await waitUntil { await transport.isStorageHeld }
        credentials.setToken("other fixture")
        await transport.releaseStorage()
        await #expect(throws: CancellationError.self) { _ = try await rotated.value }
        await #expect(throws: DashboardDetailError.changedSession) {
            _ = try await client.loadActionsJobLog(for: details)
        }
    }

    @Test(arguments: [
        ("other-app", "https://github.com/fixture/project/actions/runs/99/job/50"),
        ("github-actions", "https://github.com/other/project/actions/runs/99/job/50"),
        ("github-actions", "https://ci.example.test/fixture/project/actions/runs/99/job/50"),
        ("github-actions", "https://github.com/fixture/project/actions/runs/99"),
        ("github-actions", "https://github.com/fixture/project/actions/runs/-1/job/50")
    ])
    func externalChecksDoNotBecomeActionsJobs(slug: String, url: String) throws {
        let json = try JSONSerialization.data(withJSONObject: [
            "name": "external", "status": "COMPLETED", "detailsUrl": url,
            "checkSuite": ["app": ["slug": slug]]
        ])
        let check = try JSONDecoder().decode(PRCheck.self, from: json)
        #expect(check.actionsTarget(in: address.repository) == nil)
        #expect(check.url?.absoluteString == url)
    }

    @Test
    func ungroupedDashboardActionsJobRemainsActionableWithoutPromotingExternalStatusLinks() async throws {
        let fixture = ActionsCheckFixture()
        let client = makeClient(fixture)
        let revision = try await revision(client)
        let checks = try await client.loadDashboardChecks(
            for: revision, verdict: .failing, queryLimits: PullRequestSnapshotQueryLimits(
                searchResultLimit: 20, reviewThreadLimit: 5, reviewThreadCommentLimit: 5, checkContextLimit: 20
            )
        )
        #expect(checks.workflowRuns.isEmpty)
        #expect(checks.externalChecks.map(\.actionsTarget) == [.job(id: 50, runID: nil), nil])
        #expect(await fixture.logRequests.isEmpty)
    }

    @Test
    func legacyActionsCheckLinksUseTheJobIDOnly() throws {
        let json = Data(#"{"name":"Build","status":"COMPLETED","detailsUrl":"https://github.com/fixture/project/runs/50","checkSuite":{"app":{"slug":"github-actions"}}}"#.utf8)
        let check = try JSONDecoder().decode(PRCheck.self, from: json)
        #expect(check.actionsTarget(in: address.repository) == .job(id: 50, runID: nil))
    }

    @Test
    func completedFailuresPastGitHubRetryLimitsCannotPost() async throws {
        let fixture = ActionsCheckFixture()
        let client = makeClient(fixture)
        let displayed = try await job(client)
        await fixture.setCreationDate(Date.now.addingTimeInterval(-31 * 24 * 60 * 60))
        await #expect(throws: ActionsCheckError.retryLimitReached) { try await client.rerunFailedActionsJobs(for: displayed) }
        let expired = try await job(client)
        #expect(expired.isFailedRun && expired.retryLimitReached)
        await fixture.setCreationDate(.now)
        await fixture.setRun(attempt: 51, status: "completed", conclusion: "failure")
        let exhausted = try await job(client)
        #expect(exhausted.retryLimitReached)
        await #expect(throws: ActionsCheckError.retryLimitReached) { try await client.rerunFailedActionsJobs(for: exhausted) }
        #expect(await fixture.writes.isEmpty)
    }

    @Test
    func conflictingJobRunIsRejected() async throws {
        let fixture = ActionsCheckFixture()
        let client = makeClient(fixture)
        let revision = try await revision(client)
        await #expect(throws: ActionsCheckError.unsupportedCheck) {
            _ = try await client.loadActionsCheckDetails(for: revision, target: .job(id: 50, runID: 98))
        }
        #expect(await fixture.logRequests.isEmpty)
    }

    @Test
    func retryRequiresPermissionsAndAPIDenialStaysVisible() async throws {
        let fixture = ActionsCheckFixture()
        let client = makeClient(fixture)
        await fixture.setPermission("READ")
        let denied = try await job(client)
        #expect(denied.isFailedRun && !denied.viewerCanRetry)
        await #expect(throws: ActionsCheckError.retryNotPermitted) { try await client.rerunFailedActionsJobs(for: denied) }
        #expect(await fixture.writes.isEmpty)

        await fixture.setPermission("MAINTAIN")
        let permitted = try await job(client)
        await fixture.setPermission("TRIAGE")
        await #expect(throws: ActionsCheckError.retryNotPermitted) { try await client.rerunFailedActionsJobs(for: permitted) }
        #expect(await fixture.writes.isEmpty)

        await fixture.setPermission("WRITE")
        await fixture.setPostStatus(403)
        await #expect(throws: ActionsCheckError.retryNotPermitted) { try await client.rerunFailedActionsJobs(for: permitted) }
        #expect(await fixture.writes.count == 1)

        await fixture.setPostStatus(500)
        await #expect(throws: ActionsCheckError.retryUnconfirmed) { try await client.rerunFailedActionsJobs(for: permitted) }
        #expect(await fixture.writes.count == 2)
    }

    @Test
    func retryRejectsAChangedHeadOrAttemptAndARunningWorkflow() async throws {
        let fixture = ActionsCheckFixture()
        let client = makeClient(fixture)
        let displayed = try await job(client)
        await fixture.setHead(String(repeating: "b", count: 40))
        await #expect(throws: DashboardDetailError.changedHead) { try await client.rerunFailedActionsJobs(for: displayed) }
        await fixture.setHead(ActionsCheckFixture.head)
        await fixture.setRun(attempt: 4, status: "in_progress", conclusion: nil)
        await #expect(throws: ActionsCheckError.runChanged) { try await client.rerunFailedActionsJobs(for: displayed) }
        let active = try await job(client)
        #expect(!active.isFailedRun && active.runAttempt == 4 && active.jobAttempt == 2)
        await #expect(throws: ActionsCheckError.runChanged) { try await client.rerunFailedActionsJobs(for: active) }
        #expect(await fixture.writes.isEmpty)
    }

    @Test
    func successfulRetryEvictsOnlyAffectedViewerChecksAndRejectsDuplicateWrites() async throws {
        let fixture = ActionsCheckFixture()
        let client = makeClient(fixture)
        let displayed = try await job(client)
        let otherPR = PullRequestAddress(repository: address.repository, number: 2)!
        await fixture.gatePost()
        let retry = Task { try await client.rerunFailedActionsJobs(for: displayed) }
        defer {
            retry.cancel()
            Task { await fixture.releasePost(); await fixture.releaseChecks() }
        }
        try await waitUntil { await fixture.isPostHeld }
        let revision = try #require(displayed.revision)
        let secondSurface = try await client.loadActionsCheckDetails(for: revision, target: .run(id: 99))
        await #expect(throws: ActionsCheckError.retryInProgress) { try await client.rerunFailedActionsJobs(for: secondSurface) }
        await #expect(throws: ActionsCheckError.retryInProgress) {
            try await client.rerunDashboardWorkflowJob(for: revision, runID: 99, jobID: 50)
        }

        await fixture.gateCheckReads()
        let matching = Task { try await client.pullRequestChecks(address) }
        let different = Task { try await client.pullRequestChecks(otherPR) }
        try await waitUntil { await fixture.heldChecks == 2 }
        await fixture.releasePost()
        try await retry.value
        await fixture.releaseChecks()
        await #expect(throws: CancellationError.self) { _ = try await matching.value }
        #expect(try await different.value.checks.nodes.count == 1)
        #expect(await fixture.writes == ["/repos/fixture/project/actions/runs/99/rerun-failed-jobs"])
        let queued = try await job(client)
        #expect(queued.runStatus == "queued" && queued.runAttempt == 4 && queued.jobAttempt == 2)
    }

    private func job(_ client: GitHubClient) async throws -> ActionsCheckDetails {
        try await client.loadActionsCheckDetails(for: revision(client), target: .job(id: 50, runID: 99))
    }

    private func revision(_ client: GitHubClient) async throws -> DashboardPullRequestRevision {
        try #require(try await client.pullRequestChecks(address).actionsRevision)
    }

    private func makeClient(
        _ fixture: ActionsCheckFixture,
        credentials: (any GitHubCredentialSource)? = nil,
        metrics: ActionsCheckMetrics? = nil
    ) -> GitHubClient {
        let fallback = SwitchingActionsCredentials()
        fallback.setToken("fixture")
        return GitHubClient(
            transport: fixture, credentialSource: credentials ?? fallback,
            apiBaseURL: URL(string: "https://api.example.test")!,
            graphQLURL: URL(string: "https://api.example.test/graphql")!,
            now: { .now }, metricsRecorder: metrics, readPolicy: .standard
        )
    }

    private func waitUntil(_ condition: () async -> Bool) async throws {
        let deadline = ContinuousClock.now + .seconds(5)
        while await !condition() {
            try #require(ContinuousClock.now < deadline, "The request did not reach the fixture")
            try await Task.sleep(for: .milliseconds(5))
        }
    }
}

private actor ActionsCheckMetrics: GitHubRequestMetricsRecording {
    private(set) var endpoints: [String] = []
    func record(_ request: GitHubRequestRecord) { endpoints.append(request.endpoint) }
}
