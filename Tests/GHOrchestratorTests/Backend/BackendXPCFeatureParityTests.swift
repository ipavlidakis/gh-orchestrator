import Foundation
import struct GHOrchestratorCore.ObservedRepository
import GitHubCore
import XCTest
@testable import GHOrchestrator

@MainActor
final class BackendXPCFeatureParityTests: XCTestCase {
    func testDashboardDetailsStayLazyAndRetainAllJobPagesAndReviewComments() async throws {
        for jobCount in [31, 100, 101] {
            let fixture = try await makeFixture(transport: BackendXPCFeatureParityHTTP(jobCount: jobCount))
            let collapsed = await fixture.transport.requests
            XCTAssertEqual(collapsed.count, 2)
            XCTAssertTrue(collapsed.allSatisfy { $0.url?.path == "/graphql" })
            XCTAssertTrue(collapsed.allSatisfy { !query(in: $0).contains("reviewThreads") && !query(in: $0).contains("contexts(") })

            let comments = try await fixture.details.loadDashboardReviewComments(for: fixture.revision, queryLimits: limits)
            XCTAssertEqual(comments.threadCount, 1)
            XCTAssertEqual(comments.comments.first?.bodyText, "Fixture review comment")
            XCTAssertEqual(comments.comments.first?.filePath, "File1.swift")
            XCTAssertEqual(comments.comments.first?.authorLogin, "fixture-reviewer")
            let afterComments = await fixture.transport.requests
            XCTAssertTrue(query(in: try XCTUnwrap(afterComments.last)).contains("reviewThreads(first: 8)"))
            XCTAssertTrue(query(in: try XCTUnwrap(afterComments.last)).contains("comments(last: 4)"))

            let checks = try await fixture.details.loadDashboardChecks(
                for: fixture.revision, verdict: .passing, queryLimits: limits
            )
            let run = try XCTUnwrap(checks.workflowRuns.first(where: { $0.id == 10 }))
            XCTAssertEqual(run.jobs.map(\.id), Array(1...jobCount))
            XCTAssertEqual(run.jobs.last?.steps.first?.detailsURL?.fragment, "step:2:1")
            XCTAssertEqual(checks.externalChecks.first?.detailsURL?.host, "ci.example.test")

            let requested = await fixture.transport.requests
            let jobPages = requested.filter { $0.url?.path.hasSuffix("/runs/10/jobs") == true }
            XCTAssertEqual(jobPages.count, (jobCount + 29) / 30)
            XCTAssertEqual(requested.filter { query(in: $0).contains("search(query:") }.count, 2)
            XCTAssertFalse(requested.contains { $0.url?.path.contains("/patch") == true || $0.url?.path.hasSuffix("/logs") == true })
        }
    }

    func testDashboardAndViewerShareTheVerifiedActionsSelectionAndBoundedLog() async throws {
        let fixture = try await makeFixture(transport: BackendXPCFeatureParityHTTP())
        let viewerChecks = try await fixture.client.pullRequestChecks(fixture.revision.address)
        let viewerRevision = try XCTUnwrap(viewerChecks.actionsRevision)
        let viewerReference = BackendXPCReference(
            incarnation: fixture.reference.incarnation, generation: fixture.reference.generation,
            scope: .pullRequest(fixture.reference.address), id: UUID(), address: fixture.reference.address,
            head: fixture.reference.head, base: nil
        )
        let actions = BackendXPCActionsService(
            client: fixture.client,
            resolveDashboard: { reference, _ in
                guard reference == fixture.reference else { throw BackendXPCFailure.expiredReference }
                return fixture.revision
            },
            resolveViewer: { reference, _ in
                guard reference == viewerReference else { throw BackendXPCFailure.expiredReference }
                return viewerRevision
            }
        )
        let viewer = makeActionsProvider(service: actions, generation: fixture.reference.generation) { (_: DashboardPullRequestRevision) in
            .viewer(viewerReference)
        }
        let dashboard = makeActionsProvider(service: actions, generation: fixture.reference.generation) { (_: DashboardRevisionReference) in
            .dashboard(fixture.reference)
        }
        let target = ActionsCheckTarget.job(id: 1, runID: 10)
        let first = try await dashboard.loadActionsCheckDetails(for: fixture.revision, target: target)
        let second = try await viewer.loadActionsCheckDetails(for: viewerRevision, target: target)
        XCTAssertEqual(first.presentation, second.presentation)
        XCTAssertEqual(second.runAttempt, 2)
        XCTAssertEqual(second.jobAttempt, 1)
        XCTAssertTrue(second.canReadJobLog)
        XCTAssertTrue(second.viewerCanRetry)
        let beforeLog = await fixture.transport.requests
        XCTAssertFalse(beforeLog.contains { $0.url?.path.hasSuffix("/logs") == true })

        let log = try await viewer.loadActionsJobLog(for: second)
        XCTAssertEqual(log.truncation, .beginning)
        XCTAssertEqual(log.text.split(separator: "\n").count, 400)
        XCTAssertEqual(log.text.split(separator: "\n").last, "fixture line 400")
        let withLog = await fixture.transport.requests
        XCTAssertEqual(withLog.count - beforeLog.count, 2)

        do {
            _ = try await actions.read(
                .jobLog(.init(id: try XCTUnwrap(second.independentReference?.id), address: viewerReference.address)),
                generation: .init()
            )
            XCTFail("Expected a retired account to fail before a log request")
        } catch BackendXPCFailure.staleGeneration {}
        let afterRetired = await fixture.transport.requests
        XCTAssertEqual(afterRetired, withLog)
    }

    func testJobRetryAndFailedJobsRetryUseOnePostAndOnlyReadBackUncertainResults() async throws {
        for losesReply in [false, true] {
            for individualJob in [false, true] {
                let fixture = try await makeFixture(transport: BackendXPCFeatureParityHTTP(losesRetryReply: losesReply))
                let action = try await fixture.details.loadActionsCheckDetails(for: fixture.revision, target: .run(id: 10))
                let beforeRetry = await fixture.transport.requests

                do {
                    if individualJob {
                        try await fixture.details.rerunDashboardWorkflowJob(for: fixture.revision, runID: 10, jobID: 1)
                    } else {
                        try await fixture.details.rerunFailedActionsJobs(for: action)
                    }
                    XCTAssertFalse(losesReply, "An unrelated new attempt cannot confirm this retry")
                } catch ActionsCheckError.retryUnconfirmed {
                    XCTAssertTrue(losesReply)
                }

                let affected = Array((await fixture.transport.requests).dropFirst(beforeRetry.count))
                let writes = affected.filter { $0.url?.path.hasSuffix("/rerun") == true || $0.url?.path.hasSuffix("/rerun-failed-jobs") == true }
                XCTAssertEqual(writes.count, 1)
                XCTAssertEqual(writes.first?.httpMethod, "POST")
                XCTAssertEqual(writes.first?.url?.path, individualJob
                    ? "/repos/fixture/project/actions/jobs/1/rerun"
                    : "/repos/fixture/project/actions/runs/10/rerun-failed-jobs")
                let writePosition = try XCTUnwrap(affected.firstIndex(of: XCTUnwrap(writes.first)))
                XCTAssertEqual(affected.dropFirst(writePosition + 1).map { $0.url?.path }, losesReply
                    ? ["/repos/fixture/project/actions/runs/10"] : [])
                XCTAssertFalse(affected.contains { query(in: $0).contains("search(query:") })
            }
        }
    }

    func testAcceptedRetrySurvivesALostWireReplyWithoutAnExtraGitHubRequest() async throws {
        let fixture = try await makeFixture(transport: BackendXPCFeatureParityHTTP())
        let source = fixture.details
        let details = BackendXPCDashboardDetails(
            read: source.read,
            write: { operation in
                _ = try await source.write(operation)
                throw BackendXPCFailure.uncertain(command: operation.commandID)
            },
            resolve: source.resolve,
            actions: source.actions
        )

        try await details.rerunDashboardWorkflowJob(for: fixture.revision, runID: 10, jobID: 1)
        let requests = await fixture.transport.requests
        XCTAssertEqual(requests.last?.url?.path, "/repos/fixture/project/actions/jobs/1/rerun")
        XCTAssertEqual(requests.filter { $0.url?.path.hasSuffix("/rerun") == true }.count, 1)
    }

    func testSettingsKeepsCatalogJobsAndInsightsAndPreservesDeniedStatus() async throws {
        let client = makeClient(SettingsFixtureTransport(), credentials: SettingsFixtureCredentials())
        let service = BackendXPCSettingsService(client: client)
        let adapter = BackendXPCSettingsAdapter { input in
            try await roundTrip(service.read(roundTrip(input)))
        }
        let repositories = try await adapter.listRepositories()
        XCTAssertEqual(repositories.count, 101)
        let repository = try XCTUnwrap(repositories.first(where: { $0.fullName == "Orbit/App" }))
        let workflows = try await adapter.listWorkflows(repository: repository)
        let workflow = try XCTUnwrap(workflows.first)
        XCTAssertEqual(workflow.name, "CI")
        XCTAssertEqual(workflow.badgeURL?.lastPathComponent, "badge.svg")
        let names = try await adapter.listJobNames(repository: repository, workflow: workflow)
        XCTAssertEqual(names, ["Build", "Test"])
        let now = Date(timeIntervalSince1970: 1_798_718_400)
        let insights = try await adapter.loadInsights(
            repository: repository, workflow: workflow, jobName: "Build", period: .last7Days, now: now
        )
        XCTAssertEqual(insights.summary.totalCount, 1)
        XCTAssertEqual(insights.summary.averageDurationSeconds, 60)
        XCTAssertEqual(insights.dataPoints.first?.successCount, 1)
        XCTAssertFalse(insights.isWorkflowRunResultCapped)
        XCTAssertTrue(insights.isJobResultCapped)

        do {
            _ = try await adapter.listWorkflows(repository: ObservedRepository(owner: "Orbit", name: "Forbidden"))
            XCTFail("Expected the workflow catalog permission failure")
        } catch let failure as BackendXPCSettingsFailure {
            let decoded = try roundTrip(failure)
            XCTAssertEqual(decoded.feature, .workflows)
            XCTAssertEqual(decoded.reason, .requestStatus(403))
            XCTAssertTrue(decoded.localizedDescription.contains("denied"))
        }
    }

    private struct Fixture: Sendable {
        let transport: BackendXPCFeatureParityHTTP
        let client: GitHubClient
        let revision: DashboardRevisionReference
        let reference: BackendXPCReference
        let details: BackendXPCDashboardDetails
    }

    private let limits = PullRequestSnapshotQueryLimits(
        searchResultLimit: 50, reviewThreadLimit: 8, reviewThreadCommentLimit: 4, checkContextLimit: 9
    )

    private func makeFixture(transport: BackendXPCFeatureParityHTTP) async throws -> Fixture {
        let client = makeClient(transport, credentials: SettingsFixtureCredentials())
        let listing = try await client.loadDashboard(.init(category: .authored, pageSize: 50))
        let revision = try XCTUnwrap(listing.rows.first?.revision)
        let reference = BackendXPCReference(
            incarnation: UUID(), generation: .init(), scope: .dashboard(.authored), id: UUID(),
            address: .init(owner: "fixture", repository: "project", number: 1),
            head: try XCTUnwrap(revision.headOID), base: nil
        )
        let resolve: BackendXPCActionsService.ResolveDashboard = { given, generation in
            guard reference == given, generation == reference.generation else { throw BackendXPCFailure.expiredReference }
            return revision
        }
        let service = BackendXPCDashboardService(client: client, resolve: resolve)
        let actionsService = BackendXPCActionsService(client: client, resolveDashboard: resolve, resolveViewer: { _, _ in
            throw BackendXPCFailure.expiredReference
        })
        let actions = makeActionsProvider(service: actionsService, generation: reference.generation) { (_: DashboardRevisionReference) in
            .dashboard(reference)
        }
        let details = BackendXPCDashboardDetails(
            read: { try await roundTrip(service.read(roundTrip($0), generation: reference.generation)) },
            write: { try await roundTrip(service.write(roundTrip($0), generation: reference.generation)) },
            resolve: {
                guard $0 == revision else { throw BackendXPCFailure.expiredReference }
                return reference
            },
            actions: actions
        )
        return .init(transport: transport, client: client, revision: revision, reference: reference, details: details)
    }

    private func makeActionsProvider<Revision: Sendable>(
        service: BackendXPCActionsService, generation: BackendXPCGeneration,
        origin: @escaping @Sendable (Revision) async throws -> BackendXPCActionsOrigin
    ) -> BackendXPCActionsProvider<Revision> {
        .init(
            read: { try await roundTrip(service.read(roundTrip($0), generation: generation)) },
            write: { try await roundTrip(service.write(roundTrip($0), generation: generation)) },
            origin: origin
        )
    }

    private func makeClient(_ transport: any GitHubHTTPTransport, credentials: any GitHubCredentialSource) -> GitHubClient {
        GitHubClient(
            transport: transport, credentialSource: credentials,
            apiBaseURL: URL(string: "https://api.example.test")!, graphQLURL: URL(string: "https://api.example.test/graphql")!,
            now: { Date(timeIntervalSince1970: 1_791_590_400) }
        )
    }

    private func query(in request: URLRequest) -> String {
        guard let data = request.httpBody,
              let object = try? JSONSerialization.jsonObject(with: data) as? [String: Any] else { return "" }
        return object["query"] as? String ?? ""
    }
}

private func roundTrip<Value: Codable>(_ value: Value) throws -> Value {
    try BackendXPCCodec.decode(Value.self, from: BackendXPCCodec.encode(value))
}
