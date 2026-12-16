import GitHubCoreModels
import AppKit
import GHOrchestratorCore
import struct GHOrchestratorCore.GitHubSession
import struct GHOrchestratorCore.OAuthAppConfiguration
import GitHubCore
import SwiftUI
import Vision
import XCTest
@testable import GHOrchestrator

@MainActor
final class ActionsCheckDiagnosticsTests: XCTestCase {
    private let address = PullRequestAddress(repository: GitHubRepository(owner: "fixture", name: "project")!, number: 1)!

    func testViewerActionsReadsOnlyAnExplicitlyRequestedLogAndRefreshesOnlyChecks() async throws {
        let transport = Transport()
        let service = makeService(transport)
        let viewer = PRViewerModel(address: address, service: service)
        defer { viewer.cancel() }
        viewer.loadChecks()
        try await waitUntil { viewer.checks.count == 2 }
        let revision = try XCTUnwrap(viewer.actionsCheckRevision)
        let target = try XCTUnwrap(viewer.checks.first?.actionsTarget(in: address.repository))
        XCTAssertNil(viewer.checks.last?.actionsTarget(in: address.repository))
        XCTAssertEqual(viewer.checks.last?.url?.host, "ci.example.test")
        XCTAssertEqual(target, .job(id: 50, runID: 99))

        let model = ActionsCheckPanelModel(provider: service, revision: revision, target: target)
        await model.loadDetails()
        let beforeLog = await transport.requests
        XCTAssertEqual(beforeLog, ["checks", "job", "run", "permission"])

        await transport.setStorageStatus(403)
        await model.loadLog()
        XCTAssertTrue(model.logError?.contains("expired") == true)
        XCTAssertNil(model.log)
        await transport.setStorageStatus(200)
        await model.loadLog()
        XCTAssertEqual(model.log?.text.utf8.count, 8)
        model.discardLog()
        XCTAssertNil(model.log)

        let retried = await model.retryFailedJobs()
        XCTAssertTrue(retried)
        XCTAssertEqual(model.retryState, .requested)
        let duplicate = await model.retryFailedJobs()
        XCTAssertFalse(duplicate)
        viewer.reloadActionsChecks(for: revision)
        try await waitUntil { viewer.loading.isEmpty }
        let requests = await transport.requests
        XCTAssertEqual(Array(requests.suffix(4)), ["permission", "run", "retry", "checks"])
        XCTAssertTrue(requests.allSatisfy { !["activity", "threads", "summary", "patches"].contains($0) })
    }

    func testDashboardLoadsActionsDetailsAndReloadsOnlyTheExpandedChecksAfterRetry() async throws {
        let transport = Transport()
        let directory = FileManager.default.temporaryDirectory.appendingPathComponent(UUID().uuidString)
        try FileManager.default.createDirectory(at: directory, withIntermediateDirectories: true)
        defer { try? FileManager.default.removeItem(at: directory) }
        let controller = AppController(
            settingsStore: SettingsStore(storageURL: directory.appendingPathComponent("settings.json")),
            sleeper: CancellingSleeper(),
            dockIconVisibilityController: RecordingDockIconVisibilityController(),
            startAtLoginController: RecordingStartAtLoginController(),
            notificationDelivery: AppControllerRecordingNotificationDelivery(),
            startsAutomaticUpdateChecks: false,
            gitHubTransport: transport,
            credentialStore: AppGitHubFixtureCredentialStore(session: GitHubSession(
                accessToken: "fixture", tokenType: "Bearer", username: "fixture"
            )),
            gitHubConfiguration: BundleGitHubOAuthConfigurationProvider(
                environment: ["GH_ORCHESTRATOR_GITHUB_CLIENT_ID": "fixture-client"]
            )
        )
        let dashboard = controller.dashboardModel
        let id = "fixture/project#1"
        try await waitUntil { dashboard.lastRefreshedAt != nil }
        let collapsedRequests = await transport.requests
        XCTAssertEqual(collapsedRequests, ["dashboard"])

        dashboard.toggleCommentsExpansion(for: id)
        try await waitUntil { dashboard.commentDetails(for: id).value?.comments.count == 1 }
        XCTAssertEqual(dashboard.commentDetails(for: id).value?.comments.first?.bodyText, "Fixture comment")

        dashboard.toggleChecksExpansion(for: id)
        try await waitUntil { dashboard.checkDetails(for: id).value?.workflowRuns.first?.jobs.count == 1 }
        let workflow = try XCTUnwrap(dashboard.checkDetails(for: id).value?.workflowRuns.first)
        XCTAssertEqual(workflow.jobs.first?.steps.first?.name, "Test")
        XCTAssertEqual(workflow.jobs.first?.detailsURL?.host, "github.com")
        let expandedRequests = await transport.requests
        XCTAssertTrue(expandedRequests.contains("jobs"))
        XCTAssertFalse(expandedRequests.contains("log entry"))

        let revision = try XCTUnwrap(dashboard.actionsCheckRevision(for: id))
        let provider = try XCTUnwrap(dashboard.actionsCheckProvider)
        let panel = ActionsCheckPanelModel(provider: provider, revision: revision, target: .job(id: 50, runID: workflow.id))
        await panel.loadDetails()
        await panel.loadLog()
        XCTAssertEqual(panel.log?.text, "AAAAAAAA")
        let accepted = await panel.retryFailedJobs()
        XCTAssertTrue(accepted)
        dashboard.reloadActionsChecks(for: revision)
        try await waitUntil { dashboard.checkDetails(for: id).value?.workflowRuns.first?.status == "queued" }
        let completedRequests = await transport.requests
        XCTAssertEqual(completedRequests.filter { $0 == "dashboard" }.count, 1)
        XCTAssertEqual(completedRequests.filter { $0 == "jobs" }.count, 2)
        XCTAssertEqual(completedRequests.filter { $0 == "retry" }.count, 1)
        XCTAssertEqual(completedRequests.filter { $0 == "log entry" }.count, 1)
    }

    func testRetryCompletingAfterSignOutCannotRestoreAuthenticatedQuota() async throws {
        let transport = Transport()
        let log = GitHubRequestLogModel()
        let store = AppGitHubFixtureCredentialStore(session: GitHubSession(
            accessToken: "fixture", tokenType: "Bearer", username: "fixture"
        ))
        let backend = SwiftGitHubBackend(
            configuration: OAuthAppConfiguration.resolve(clientID: "fixture-client"),
            credentialStore: store, transport: transport, metricsRecorder: log,
            onSessionChanged: log.discardRetiredSessionRecords
        )
        _ = try await backend.client.latestPublicRelease(in: address.repository)
        let service = PullRequestBackend(client: backend.client)
        let revision = try await service.checks(address, after: nil).actionsRevision
        let panel = ActionsCheckPanelModel(provider: service, revision: .inProcess(try XCTUnwrap(revision)), target: .run(id: 99))
        await panel.loadDetails()
        await transport.holdRetryResponse()
        defer { Task { await transport.finishRetryResponse() } }
        let retry = Task { await panel.retryFailedJobs() }
        try await waitUntil { await transport.retryIsPending }

        backend.signOut()
        try await waitUntil {
            if case .signedOut = backend.authentication { return true }
            return false
        }
        XCTAssertEqual(log.records.compactMap(\.operation), ["latestPublicRelease"])
        await transport.finishRetryResponse()

        let accepted = await retry.value
        XCTAssertTrue(accepted)
        XCTAssertEqual(panel.retryState, .requested)
        let requests = await transport.requests
        XCTAssertEqual(requests.filter { $0 == "retry" }.count, 1)
        XCTAssertEqual(log.records.compactMap(\.operation), ["latestPublicRelease"])
        XCTAssertNil(log.latestRateLimit)
    }

    func testActionsPanelShowsAttemptsRetryLogAndGitHubFallbackInBothAppearances() async throws {
        let transport = Transport()
        let service = makeService(transport)
        let revision = try await service.checks(address, after: nil).actionsRevision
        let model = ActionsCheckPanelModel(
            provider: service, revision: .inProcess(try XCTUnwrap(revision)), target: .job(id: 50, runID: 99)
        )
        await model.loadDetails()
        for appearance in [ColorScheme.light, .dark] {
            let text = try capture(model, appearance: appearance, name: "actions-check-\(appearance)")
            for label in ["Workflow attempt 3", "Job attempt 2", "Retry failed jobs", "Load job log", "Open on GitHub"] {
                XCTAssertTrue(text.contains(label), "Missing \(label) in \(appearance)")
            }
        }
        let requests = await transport.requests
        XCTAssertEqual(requests, ["checks", "job", "run", "permission"])
    }

    func testActionsPanelShowsPermissionAndExpiredLogFailureWithGitHubFallback() async throws {
        let transport = Transport()
        await transport.setReadOnly()
        await transport.setStorageStatus(403)
        let service = makeService(transport)
        let revision = try await service.checks(address, after: nil).actionsRevision
        let model = ActionsCheckPanelModel(
            provider: service, revision: .inProcess(try XCTUnwrap(revision)), target: .job(id: 50, runID: 99)
        )
        await model.loadDetails()
        await model.loadLog()
        let text = try capture(model, appearance: .light, name: "actions-check-read-only-expired")
        XCTAssertTrue(text.contains("requires repository write access"))
        XCTAssertTrue(text.contains("temporary log link expired"))
        XCTAssertTrue(text.contains("Load log again") && text.contains("Open on GitHub"))
    }

    private func capture(_ model: ActionsCheckPanelModel, appearance: ColorScheme, name: String) throws -> String {
        let panel = ActionsCheckPanel(
            title: "Build and test", fallbackURL: URL(string: "https://github.com/fixture/project/actions/runs/99/job/50"),
            model: model, openURL: { _ in }, checksDidChange: {}
        )
        .background(Color(nsColor: .windowBackgroundColor))
        .environment(\.colorScheme, appearance)
        let renderer = ImageRenderer(content: panel)
        renderer.scale = 2
        let image = try XCTUnwrap(renderer.cgImage)
        let bitmap = NSBitmapImageRep(cgImage: image)
        let attachment = XCTAttachment(data: try XCTUnwrap(bitmap.representation(using: .png, properties: [:])),
                                       uniformTypeIdentifier: "public.png")
        attachment.name = name
        attachment.lifetime = .keepAlways
        add(attachment)

        let recognize = VNRecognizeTextRequest()
        try VNImageRequestHandler(cgImage: image).perform([recognize])
        return (recognize.results ?? []).compactMap { $0.topCandidates(1).first?.string }.joined(separator: " ")
    }

    private func makeService(_ transport: Transport) -> PullRequestBackend {
        PullRequestBackend(client: GitHubClient(
            transport: transport, credentialSource: Credential(),
            apiBaseURL: URL(string: "https://api.example.test")!,
            graphQLURL: URL(string: "https://api.example.test/graphql")!,
            now: { .now }
        ))
    }

    private func waitUntil(_ condition: () async -> Bool) async throws {
        let deadline = ContinuousClock.now + .seconds(5)
        while await !condition() {
            if ContinuousClock.now >= deadline { throw URLError(.timedOut) }
            try await Task.sleep(for: .milliseconds(5))
        }
    }

    private struct Credential: GitHubCredentialSource {
        func loadSession() throws -> GitHubCoreModels.GitHubSession? {
            GitHubCoreModels.GitHubSession(accessToken: "fixture", tokenType: "Bearer")
        }
    }

    private actor Transport: ActionsLogHTTPTransport {
        private let head = String(repeating: "a", count: 40)
        private var storageStatus = 200
        private var permission = "WRITE"
        private var requeued = false
        private var holdRetry = false
        private var pendingRetry: CheckedContinuation<Void, Never>?
        private(set) var requests: [String] = []
        var retryIsPending: Bool { pendingRetry != nil }

        func setStorageStatus(_ code: Int) { storageStatus = code }
        func setReadOnly() { permission = "READ" }
        func holdRetryResponse() { holdRetry = true }

        func finishRetryResponse() {
            holdRetry = false
            pendingRetry?.resume()
            pendingRetry = nil
        }

        func data(for request: URLRequest) async throws -> (Data, URLResponse) {
            let url = try XCTUnwrap(request.url)
            let body: [String: Any]
            var status = 200
            var headers: [String: String]?
            if url.path == "/graphql" {
                let payload = try JSONSerialization.jsonObject(with: XCTUnwrap(request.httpBody)) as? [String: Any]
                let query = try XCTUnwrap(payload?["query"] as? String)
                if query.contains("search(query:") {
                    requests.append("dashboard")
                    let commit: [String: Any] = ["oid": head, "statusCheckRollup": ["state": "FAILURE"]]
                    let row: [String: Any] = [
                        "__typename": "PullRequest", "repository": ["nameWithOwner": "fixture/project"],
                        "number": 1, "title": "Fixture", "url": "https://github.com/fixture/project/pull/1",
                        "isDraft": false, "updatedAt": "2026-12-01T10:00:00Z",
                        "headRefOid": head, "commits": ["nodes": [["commit": commit]]]
                    ]
                    body = ["data": ["search": ["nodes": [row], "issueCount": 1, "pageInfo": ["hasNextPage": false]]]]
                } else if query.contains("contexts(") {
                    requests.append("checks")
                    let nodes: [[String: Any]] = [
                        ["id": "job", "name": "Build and test", "status": "COMPLETED", "conclusion": "FAILURE",
                         "detailsUrl": "https://github.com/fixture/project/actions/runs/99/job/50",
                         "checkSuite": ["app": ["slug": "github-actions"]]],
                        ["context": "External CI", "state": "SUCCESS", "targetUrl": "https://ci.example.test/result"]
                    ]
                    let checks: [String: Any] = ["nodes": nodes, "pageInfo": ["hasNextPage": false]]
                    let commit = ["statusCheckRollup": ["contexts": checks]]
                    body = envelope(["headRefOid": head, "commits": ["nodes": [["commit": commit]]]])
                } else if query.contains("viewerPermission") {
                    requests.append("permission")
                    body = envelope(["headRefOid": head, "repository": ["viewerPermission": permission]])
                } else if query.contains("reviewThreads") {
                    requests.append("comments")
                    body = envelope(["headRefOid": head, "reviewThreads": ["nodes": [[
                        "isResolved": false, "isOutdated": false, "path": "File.swift",
                        "comments": ["nodes": [[
                            "url": "https://github.com/fixture/project/pull/1#discussion_r1",
                            "bodyText": "Fixture comment", "author": ["login": "reviewer"],
                        ]]],
                    ]]]])
                } else if query.contains("headRefOid") {
                    requests.append("head")
                    body = envelope(["headRefOid": head])
                } else {
                    throw URLError(.unsupportedURL)
                }
            } else if url.path.hasSuffix("/check-runs") {
                requests.append("check runs")
                body = ["check_runs": [[
                    "name": "Build and test", "head_sha": head, "status": "completed", "conclusion": "failure",
                    "app": ["slug": "github-actions"],
                    "details_url": "https://github.com/fixture/project/actions/runs/99/job/50"
                ]]]
            } else if url.path.hasSuffix("/status") {
                requests.append("commit statuses")
                body = ["sha": head, "statuses": []]
            } else if url.path.hasSuffix("/actions/runs") {
                requests.append("workflows")
                body = ["workflow_runs": [[
                    "id": 99, "name": "CI", "status": requeued ? "queued" : "completed",
                    "html_url": "https://github.com/fixture/project/actions/runs/99"
                ]]]
            } else if url.path.hasSuffix("/runs/99/jobs") {
                requests.append("jobs")
                body = ["total_count": 1, "jobs": [[
                    "id": 50, "name": "Build and test", "status": requeued ? "queued" : "completed",
                    "conclusion": "failure", "html_url": "https://github.com/fixture/project/actions/runs/99/job/50",
                    "steps": [["number": 1, "name": "Test", "status": "completed", "conclusion": "failure"]]
                ]]]
            } else if url.path.hasSuffix("/jobs/50") {
                requests.append("job")
                body = ["id": 50, "run_id": 99, "run_attempt": 2, "status": "completed", "conclusion": "failure", "head_sha": head]
            } else if url.path.hasSuffix("/runs/99") {
                requests.append("run")
                body = ["id": 99, "run_attempt": 3, "created_at": Date.now.ISO8601Format(), "status": "completed", "conclusion": "failure", "head_sha": head]
            } else if url.path.hasSuffix("/rerun-failed-jobs") {
                requests.append("retry")
                requeued = true
                XCTAssertEqual(request.httpMethod, "POST")
                if holdRetry {
                    await withCheckedContinuation { pendingRetry = $0 }
                }
                body = [:]
                status = 201
                headers = [
                    "x-ratelimit-limit": "5000", "x-ratelimit-remaining": "4990",
                    "x-ratelimit-used": "10", "x-ratelimit-reset": "1800000000", "x-ratelimit-resource": "core",
                ]
            } else if url.path.hasSuffix("/releases/latest") {
                XCTAssertNil(request.value(forHTTPHeaderField: "Authorization"))
                body = ["tag_name": "v1.0", "html_url": "https://github.com/fixture/project/releases/1", "assets": []]
            } else {
                throw URLError(.unsupportedURL)
            }
            return (
                try JSONSerialization.data(withJSONObject: body),
                try XCTUnwrap(HTTPURLResponse(url: url, statusCode: status, httpVersion: nil, headerFields: headers))
            )
        }

        func actionsLogResponse(for request: URLRequest, limit: Int) async throws -> ActionsLogHTTPResponse {
            let url = try XCTUnwrap(request.url)
            if url.path.hasSuffix("/logs") {
                requests.append("log entry")
                XCTAssertEqual(limit, 0)
                return ActionsLogHTTPResponse(response: try XCTUnwrap(HTTPURLResponse(
                    url: url, statusCode: 302, httpVersion: nil,
                    headerFields: ["Location": "https://productionresultssa18.blob.core.windows.net/test?sig=fixture"]
                )))
            }
            requests.append("log storage")
            XCTAssertNil(request.value(forHTTPHeaderField: "Authorization"))
            return ActionsLogHTTPResponse(
                response: try XCTUnwrap(HTTPURLResponse(url: url, statusCode: storageStatus, httpVersion: nil, headerFields: nil)),
                bytes: storageStatus == 200 ? Data(repeating: 65, count: 8) : Data()
            )
        }

        private func envelope(_ pullRequest: [String: Any]) -> [String: Any] {
            ["data": ["repository": ["pullRequest": pullRequest]]]
        }
    }
}
