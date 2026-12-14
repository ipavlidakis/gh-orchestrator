import Foundation
#if canImport(FoundationNetworking)
import FoundationNetworking
#endif
import XCTest
@testable import GitHubCore

final class ActionsJobsEnrichmentServiceTests: XCTestCase {
    private let support = ActionsTestSupport()

    func testBuildPullRequestItemsMapsCompletedJobsWithStepLinks() async throws {
        let repository = support.repository
        let snapshot = PullRequestSnapshotItem(
            repository: repository,
            number: 100,
            title: "Add workflow details",
            url: URL(string: "https://github.com/cli/cli/pull/100")!,
            authorLogin: "octocat",
            isDraft: false,
            createdAt: Date(timeIntervalSince1970: 1_600_000_000),
            updatedAt: Date(timeIntervalSince1970: 1_700_000_000),
            reviewStatus: .approved,
            unresolvedReviewThreadCount: 1,
            unresolvedReviewComments: [UnresolvedReviewCommentSnapshot(
                url: URL(string: "https://github.com/cli/cli/pull/100#discussion_r1")!,
                authorLogin: "octocat",
                bodyText: "Please keep this on the main actor.",
                filePath: "Sources/Feature.swift",
                authorAvatarURL: URL(string: "https://avatars.githubusercontent.com/u/583231?s=56&v=4"),
                createdAt: Date(timeIntervalSince1970: 1_700_000_000)
            )],
            checkRollupState: .passing,
            checkRuns: [
                CheckRunSnapshot(
                    name: "lint",
                    status: "COMPLETED",
                    conclusion: "SUCCESS",
                    detailsURL: URL(string: "https://github.com/cli/cli/actions/runs/321/job/654"),
                    appName: "GitHub Actions",
                    appSlug: "github-actions",
                    workflowRun: WorkflowRunReferenceSnapshot(
                        id: 321,
                        url: URL(string: "https://github.com/cli/cli/actions/runs/321"),
                        workflowName: "Lint"
                    )
                )
            ],
            statusContexts: []
        )

        let service = makeActionsService(
            results: [
                .success(
                    data: support.fixture(named: "completed_jobs"),
                    response: support.httpResponse(url: "https://actions-api.example.test/repos/cli/cli/actions/runs/321/jobs", statusCode: 200)
                )
            ]
        )
        let items = try await service.buildPullRequestItems(
            from: [RepositoryPullRequestSnapshot(repository: repository, pullRequests: [snapshot])]
        )

        let workflowRun = try XCTUnwrap(items.first?.workflowRuns.first)
        let job = try XCTUnwrap(workflowRun.jobs.first)
        let step = try XCTUnwrap(job.steps.first)

        XCTAssertEqual(workflowRun.name, "Lint")
        XCTAssertEqual(items.first?.authorLogin, "octocat")
        XCTAssertEqual(items.first?.createdAt, snapshot.createdAt)
        XCTAssertEqual(items.first?.unresolvedReviewComments.first?.authorAvatarURL, snapshot.unresolvedReviewComments.first?.authorAvatarURL)
        XCTAssertEqual(items.first?.unresolvedReviewComments.first?.createdAt, snapshot.unresolvedReviewComments.first?.createdAt)
        XCTAssertEqual(job.name, "lint")
        XCTAssertEqual(job.createdAt, date("2026-04-14T06:09:30Z"))
        XCTAssertEqual(job.startedAt, date("2026-04-14T06:10:00Z"))
        XCTAssertEqual(job.completedAt, date("2026-04-14T06:12:00Z"))
        XCTAssertEqual(step.startedAt, date("2026-04-14T06:10:00Z"))
        XCTAssertEqual(step.completedAt, date("2026-04-14T06:10:30Z"))
        XCTAssertEqual(step.detailsURL?.absoluteString, "https://github.com/cli/cli/actions/runs/321/job/654#step:1:1")
        XCTAssertEqual(items.first?.externalChecks, [])
    }

    func testBuildPullRequestItemsMapsQueuedJobsWithoutSteps() async throws {
        let repository = support.repository
        let snapshot = PullRequestSnapshotItem(
            repository: repository,
            number: 101,
            title: "Queue workflow",
            url: URL(string: "https://github.com/cli/cli/pull/101")!,
            isDraft: false,
            updatedAt: Date(timeIntervalSince1970: 1_700_000_100),
            reviewStatus: .reviewRequired,
            unresolvedReviewThreadCount: 1,
            unresolvedReviewComments: [],
            checkRollupState: .pending,
            checkRuns: [
                CheckRunSnapshot(
                    name: "unit-tests",
                    status: "QUEUED",
                    conclusion: nil,
                    detailsURL: URL(string: "https://github.com/cli/cli/actions/runs/555/job/777"),
                    appName: "GitHub Actions",
                    appSlug: "github-actions",
                    workflowRun: WorkflowRunReferenceSnapshot(
                        id: 555,
                        url: URL(string: "https://github.com/cli/cli/actions/runs/555"),
                        workflowName: "Unit Tests"
                    )
                )
            ],
            statusContexts: []
        )

        let service = makeActionsService(
            results: [
                .success(
                    data: support.fixture(named: "queued_jobs"),
                    response: support.httpResponse(url: "https://actions-api.example.test/repos/cli/cli/actions/runs/555/jobs", statusCode: 200)
                )
            ]
        )
        let items = try await service.buildPullRequestItems(
            from: [RepositoryPullRequestSnapshot(repository: repository, pullRequests: [snapshot])]
        )

        let job = try XCTUnwrap(items.first?.workflowRuns.first?.jobs.first)
        XCTAssertEqual(job.status, "queued")
        XCTAssertEqual(job.createdAt, date("2026-04-14T06:20:00Z"))
        XCTAssertTrue(job.steps.isEmpty)
    }

    func testBuildPullRequestItemsKeepsMixedExternalChecksAlongsideActionsRuns() async throws {
        let repository = support.repository
        let snapshot = PullRequestSnapshotItem(
            repository: repository,
            number: 102,
            title: "Mixed checks",
            url: URL(string: "https://github.com/cli/cli/pull/102")!,
            isDraft: false,
            updatedAt: Date(timeIntervalSince1970: 1_700_000_200),
            reviewStatus: .approved,
            unresolvedReviewThreadCount: 0,
            unresolvedReviewComments: [],
            checkRollupState: .passing,
            checkRuns: [
                CheckRunSnapshot(
                    name: "lint",
                    status: "COMPLETED",
                    conclusion: "SUCCESS",
                    detailsURL: URL(string: "https://github.com/cli/cli/actions/runs/321/job/654"),
                    appName: "GitHub Actions",
                    appSlug: "github-actions",
                    workflowRun: WorkflowRunReferenceSnapshot(
                        id: 321,
                        url: URL(string: "https://github.com/cli/cli/actions/runs/321"),
                        workflowName: "Lint"
                    )
                ),
                CheckRunSnapshot(
                    name: "third-party-scan",
                    status: "COMPLETED",
                    conclusion: "SUCCESS",
                    detailsURL: URL(string: "https://checks.example.com/scan/42"),
                    appName: "Example CI",
                    appSlug: "example-ci",
                    workflowRun: nil
                )
            ],
            statusContexts: [
                StatusContextSnapshot(
                    context: "mergeable",
                    state: "SUCCESS",
                    targetURL: URL(string: "https://github.com/cli/cli/pull/102"),
                    description: "Merge checks passed"
                )
            ]
        )

        let service = makeActionsService(
            results: [
                .success(
                    data: support.fixture(named: "completed_jobs"),
                    response: support.httpResponse(url: "https://actions-api.example.test/repos/cli/cli/actions/runs/321/jobs", statusCode: 200)
                )
            ]
        )
        let items = try await service.buildPullRequestItems(
            from: [RepositoryPullRequestSnapshot(repository: repository, pullRequests: [snapshot])]
        )

        let externalChecks = try XCTUnwrap(items.first?.externalChecks)
        XCTAssertEqual(externalChecks.map(\.name), ["third-party-scan", "mergeable"])
        XCTAssertEqual(items.first?.workflowRuns.count, 1)
    }

    func testBuildPullRequestItemsFetchesWorkflowRunJobsOncePerRun() async throws {
        let repository = support.repository
        let sharedRun = WorkflowRunReferenceSnapshot(
            id: 321,
            url: URL(string: "https://github.com/cli/cli/actions/runs/321"),
            workflowName: "Lint"
        )
        let snapshot = PullRequestSnapshotItem(
            repository: repository,
            number: 103,
            title: "Duplicate checks",
            url: URL(string: "https://github.com/cli/cli/pull/103")!,
            isDraft: false,
            updatedAt: Date(timeIntervalSince1970: 1_700_000_300),
            reviewStatus: .approved,
            unresolvedReviewThreadCount: 0,
            unresolvedReviewComments: [],
            checkRollupState: .passing,
            checkRuns: [
                CheckRunSnapshot(
                    name: "lint-linux",
                    status: "COMPLETED",
                    conclusion: "SUCCESS",
                    detailsURL: URL(string: "https://github.com/cli/cli/actions/runs/321/job/111"),
                    appName: "GitHub Actions",
                    appSlug: "github-actions",
                    workflowRun: sharedRun
                ),
                CheckRunSnapshot(
                    name: "lint-macos",
                    status: "COMPLETED",
                    conclusion: "SUCCESS",
                    detailsURL: URL(string: "https://github.com/cli/cli/actions/runs/321/job/222"),
                    appName: "GitHub Actions",
                    appSlug: "github-actions",
                    workflowRun: sharedRun
                )
            ],
            statusContexts: []
        )

        let transport = StubActionsHTTPTransport(
            results: [
                .success(
                    data: support.fixture(named: "completed_jobs"),
                    response: support.httpResponse(url: "https://actions-api.example.test/repos/cli/cli/actions/runs/321/jobs", statusCode: 200)
                )
            ]
        )
        let client = support.makeClient(
            transport: transport
        )
        let service = ActionsJobsEnrichmentService(client: client)

        let items = try await service.buildPullRequestItems(
            from: [RepositoryPullRequestSnapshot(repository: repository, pullRequests: [snapshot])]
        )
        let requests = await transport.recordedRequests()

        XCTAssertEqual(items.first?.workflowRuns.count, 1)
        XCTAssertEqual(requests.map { $0.url?.absoluteString }, ["https://actions-api.example.test/repos/cli/cli/actions/runs/321/jobs"])
    }

    func testCompletedRunJobsAreCachedUntilTheRunIsRerun() async throws {
        let repository = support.repository
        let credentials = SwitchingActionsCredentials()
        credentials.setToken("first")
        let transport = RoutingActionsHTTPTransport { [support] _ in
            support.fixture(named: "completed_jobs")
        }
        let service = ActionsJobsEnrichmentService(
            client: support.makeClient(
                transport: transport,
                credentials: credentials
            )
        )

        func snapshots(completedAt: TimeInterval) -> [RepositoryPullRequestSnapshot] {
            let snapshot = PullRequestSnapshotItem(
                repository: repository,
                number: 105,
                title: "Cached checks",
                url: URL(string: "https://github.com/cli/cli/pull/105")!,
                isDraft: false,
                updatedAt: Date(timeIntervalSince1970: 1_700_000_300),
                reviewStatus: .approved,
                unresolvedReviewThreadCount: 0,
                unresolvedReviewComments: [],
                checkRollupState: .passing,
                checkRuns: [
                    CheckRunSnapshot(
                        name: "guard",
                        status: "COMPLETED",
                        conclusion: "SUCCESS",
                        completedAt: Date(timeIntervalSince1970: 1_699_999_900),
                        appName: "GitHub Actions",
                        appSlug: "github-actions",
                        workflowRun: WorkflowRunReferenceSnapshot(id: 321, url: nil, workflowName: "Lint")
                    ),
                    CheckRunSnapshot(
                        name: "lint-linux",
                        status: "COMPLETED",
                        conclusion: "SUCCESS",
                        completedAt: Date(timeIntervalSince1970: completedAt),
                        appName: "GitHub Actions",
                        appSlug: "github-actions",
                        workflowRun: WorkflowRunReferenceSnapshot(id: 321, url: nil, workflowName: "Lint")
                    )
                ],
                statusContexts: []
            )
            return [RepositoryPullRequestSnapshot(repository: repository, pullRequests: [snapshot])]
        }

        let first = try await service.buildPullRequestItems(from: snapshots(completedAt: 1_700_000_000))
        let second = try await service.buildPullRequestItems(from: snapshots(completedAt: 1_700_000_000))
        let afterCachedLoads = await transport.recordedRequests().count
        _ = try await service.buildPullRequestItems(from: snapshots(completedAt: 1_700_000_900))
        let afterRerun = await transport.recordedRequests().count
        credentials.setToken("second")
        _ = try await service.buildPullRequestItems(from: snapshots(completedAt: 1_700_000_900))
        credentials.setToken(nil)
        do {
            _ = try await service.buildPullRequestItems(from: snapshots(completedAt: 1_700_000_900))
            XCTFail("Expected a signed-out client to reject cached jobs")
        } catch let error as GitHubAPIClientError {
            XCTAssertEqual(error, .missingSession)
        }

        XCTAssertEqual(afterCachedLoads, 1)
        XCTAssertEqual(afterRerun, 2)
        XCTAssertEqual(first, second)
        XCTAssertFalse(first.first?.workflowRuns.first?.jobs.isEmpty ?? true)
        let authorization = await transport.recordedRequests().map { $0.value(forHTTPHeaderField: "Authorization") }
        XCTAssertEqual(authorization, ["Bearer first", "Bearer first", "Bearer second"])
    }

    func testWorkflowRunJobsReadAllAdvertisedPages() async throws {
        let transport = RoutingActionsHTTPTransport { request in
            let id = request.url?.query == "page=2" ? 2 : 1
            return Data("""
            { "total_count": 2, "jobs": [{ "id": \(id), "name": "Job \(id)", "status": "completed" }] }
            """.utf8)
        }
        let client = support.makeClient(transport: transport)

        let jobs = try await WorkflowRunJobs(client: client).load(repository: support.repository, runID: 321)

        XCTAssertEqual(jobs.map(\.id), [1, 2])
    }

    func testEarlyCompletedCheckDoesNotFreezeQueuedOrRunningJobs() async throws {
        let repository = support.repository
        let snapshot = PullRequestSnapshotItem(
            repository: repository,
            number: 106,
            title: "Guard completes before tests",
            url: URL(string: "https://github.com/cli/cli/pull/106")!,
            isDraft: false,
            updatedAt: Date(timeIntervalSince1970: 1_700_000_300),
            reviewStatus: .approved,
            unresolvedReviewThreadCount: 0,
            unresolvedReviewComments: [],
            checkRollupState: .pending,
            checkRuns: [CheckRunSnapshot(
                name: "Guard",
                status: "COMPLETED",
                conclusion: "SUCCESS",
                completedAt: date("2026-04-14T06:10:05Z"),
                appName: "GitHub Actions",
                appSlug: "github-actions",
                workflowRun: WorkflowRunReferenceSnapshot(id: 321, url: nil, workflowName: "Smoke Checks")
            )],
            statusContexts: []
        )
        let transport = StubActionsHTTPTransport(results: ["queued", "in_progress", "completed"].map { status in
            let conclusion = status == "completed" ? #""failure""# : "null"
            let payload = """
            {"jobs":[
                {"id":1,"name":"Guard","status":"completed","conclusion":"success"},
                {"id":2,"name":"Tests","status":"\(status)","conclusion":\(conclusion)}
            ]}
            """
            return .success(
                data: Data(payload.utf8),
                response: support.httpResponse(url: "https://actions-api.example.test/repos/cli/cli/actions/runs/321/jobs", statusCode: 200)
            )
        })
        let service = ActionsJobsEnrichmentService(client: support.makeClient(
            transport: transport
        ))
        let snapshots = [RepositoryPullRequestSnapshot(repository: repository, pullRequests: [snapshot])]

        let queued = try await service.buildPullRequestItems(from: snapshots)
        let running = try await service.buildPullRequestItems(from: snapshots)
        let completed = try await service.buildPullRequestItems(from: snapshots)
        let cached = try await service.buildPullRequestItems(from: snapshots)
        let requests = await transport.recordedRequests()

        XCTAssertEqual(queued.first?.workflowRuns.first?.jobs.last?.status, "queued")
        XCTAssertEqual(running.first?.workflowRuns.first?.jobs.last?.status, "in_progress")
        XCTAssertEqual(completed.first?.workflowRuns.first?.jobs.last?.status, "completed")
        XCTAssertEqual(queued.first?.workflowRuns.first?.status, "queued")
        XCTAssertNil(queued.first?.workflowRuns.first?.conclusion)
        XCTAssertEqual(running.first?.workflowRuns.first?.status, "in_progress")
        XCTAssertEqual(completed.first?.workflowRuns.first?.conclusion, "failure")
        XCTAssertEqual(completed, cached)
        XCTAssertEqual(requests.count, 3)
    }

    func testActionsStepLinkBuilderFallsBackToJobURLWhenStepNumberIsInvalid() {
        let jobURL = URL(string: "https://github.com/cli/cli/actions/runs/321/job/654")

        XCTAssertEqual(
            ActionsStepLinkBuilder.stepURL(jobURL: jobURL, stepNumber: 0),
            jobURL
        )
    }

    func testBuildPullRequestItemsFormatsGitHubAPIErrorsForDisplay() async {
        let repository = support.repository
        let snapshot = PullRequestSnapshotItem(
            repository: repository,
            number: 104,
            title: "Rate limited workflow",
            url: URL(string: "https://github.com/cli/cli/pull/104")!,
            isDraft: false,
            updatedAt: Date(timeIntervalSince1970: 1_700_000_400),
            reviewStatus: .approved,
            unresolvedReviewThreadCount: 0,
            unresolvedReviewComments: [],
            checkRollupState: .pending,
            checkRuns: [
                CheckRunSnapshot(
                    name: "lint",
                    status: "COMPLETED",
                    conclusion: "SUCCESS",
                    detailsURL: URL(string: "https://github.com/cli/cli/actions/runs/321/job/654"),
                    appName: "GitHub Actions",
                    appSlug: "github-actions",
                    workflowRun: WorkflowRunReferenceSnapshot(
                        id: 321,
                        url: URL(string: "https://github.com/cli/cli/actions/runs/321"),
                        workflowName: "Lint"
                    )
                )
            ],
            statusContexts: []
        )

        let service = makeActionsService(
            results: [
                .success(
                    data: Data(#"{"message":"API rate limit exceeded for user ID 472467."}"#.utf8),
                    response: support.httpResponse(url: "https://actions-api.example.test/repos/cli/cli/actions/runs/321/jobs", statusCode: 403)
                )
            ]
        )

        do {
            _ = try await service.buildPullRequestItems(
                from: [RepositoryPullRequestSnapshot(repository: repository, pullRequests: [snapshot])]
            )
            XCTFail("Expected buildPullRequestItems to throw")
        } catch let error as ActionsJobsEnrichmentError {
            XCTAssertEqual(
                error.localizedDescription,
                "Failed to load Actions jobs for cli/cli: API rate limit exceeded for user ID 472467."
            )
        } catch {
            XCTFail("Unexpected error: \(error)")
        }
    }

    private final class SwitchingActionsCredentials: GitHubCredentialSource, @unchecked Sendable {
        private let lock = NSLock()
        private var token: String?

        func setToken(_ token: String?) {
            lock.withLock { self.token = token }
        }

        func loadSession() throws -> GitHubSession? {
            lock.withLock { token.map { GitHubSession(accessToken: $0, tokenType: "Bearer") } }
        }
    }

    private func makeActionsService(
        results: [StubActionsHTTPTransport.Result]
    ) -> ActionsJobsEnrichmentService {
        let client = support.makeClient(
            transport: StubActionsHTTPTransport(results: results)
        )

        return ActionsJobsEnrichmentService(client: client)
    }

    private func date(_ iso8601String: String) -> Date {
        ISO8601DateFormatter().date(from: iso8601String)!
    }
}
