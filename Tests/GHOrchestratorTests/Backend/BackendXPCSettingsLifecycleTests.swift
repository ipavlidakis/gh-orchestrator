import Foundation
import GHOrchestratorCore
import GitHubCore
import XCTest
@testable import GHOrchestrator

@MainActor
final class BackendXPCSettingsLifecycleTests: XCTestCase {
    func testRestoredSettingsReplaceTheInFlightDashboardAndReseedOnlyRemovedNotificationScopes() async throws {
        let project = ObservedRepository(owner: "fixture", name: "project")
        let tools = ObservedRepository(owner: "fixture", name: "tools")
        let transport = ScopedHTTP()
        let diagnostics = BackendXPCDiagnosticRecorder()
        let incarnation = UUID()
        let runtime = BackendXPCServiceRuntime(incarnation: incarnation, transport: transport, metricsRecorder: diagnostics)
        let clock = NotificationPollingSleeper()
        let service = BackendXPCState(
            runtime: runtime, requiresSessionInstallation: true, incarnation: incarnation,
            sleep: { duration in try await clock.sleep(for: duration) }
        )
        diagnostics.bind(service)
        let identifier = try XCTUnwrap(Bundle.main.bundleIdentifier)
        let team = try XCTUnwrap(Bundle.main.object(forInfoDictionaryKey: "XPCSigningTeamIdentifier") as? String)
        let requirement = "anchor apple generic and identifier \"\(identifier)\" and certificate leaf[subject.OU] = \"\(team)\""
        let listener = BackendXPCFixtureListener(state: service, requirement: requirement, installsSession: true)
        defer { listener.invalidate() }
        let directory = FileManager.default.temporaryDirectory.appendingPathComponent(UUID().uuidString)
        defer { try? FileManager.default.removeItem(at: directory) }
        let store = SettingsStore(storageURL: directory.appendingPathComponent("settings.json"))
        let original = AppSettings(
            observedRepositories: [project, tools], dashboardPullRequestScope: .all,
            repositoryNotificationSettings: [project, tools].map {
                .init(repository: $0, enabled: true, enabledTriggers: [.approval, .changesRequested])
            }
        )
        store.settings = original
        let delivery = PendingDelivery()
        let credentials = AppGitHubFixtureCredentialStore(session: .init(
            accessToken: "fixture-token", tokenType: "Bearer", username: "fixture"
        ))
        let controller = AppController(
            settingsStore: store, backendSelection: .xpc,
            xpcConnectionFactory: { broker in
                XPCBackendConnection(broker: broker, requirement: requirement) {
                    NSXPCConnection(listenerEndpoint: listener.endpoint)
                }
            },
            dockIconVisibilityController: RecordingDockIconVisibilityController(),
            startAtLoginController: RecordingStartAtLoginController(), notificationDelivery: delivery,
            startsAutomaticUpdateChecks: false, gitHubTransport: transport, credentialStore: credentials,
            gitHubConfiguration: BundleGitHubOAuthConfigurationProvider(
                environment: ["GH_ORCHESTRATOR_GITHUB_CLIENT_ID": "fixture-oauth-client"]
            )
        )
        defer {
            delivery.releaseAuthorization()
            Task { await transport.releaseListing() }
        }
        try await waitUntil {
            let reads = await transport.notificationReads
            return self.title(in: controller) == "Initial listing" && reads == 2
        }
        let previous = await service.generation

        await transport.holdListing()
        controller.dashboardModel.refresh()
        try await waitUntil { await transport.listingIsHeld }
        delivery.holdNextAuthorization = true
        await transport.setReview("CHANGES_REQUESTED", for: project.name)
        await clock.wake()
        try await waitUntil { delivery.authorizationIsHeld }

        await transport.setReview("APPROVED", for: project.name)
        await transport.setReview("APPROVED", for: tools.name)
        store.settings.observedRepositories = [tools]
        store.settings = original
        delivery.releaseAuthorization()
        try await waitUntil {
            let generation = await service.generation
            return generation != previous && self.title(in: controller) == "Current listing" && delivery.events.count == 1
        }
        XCTAssertEqual(delivery.events.map(\.repository), [tools])
        XCTAssertEqual(delivery.events.map(\.trigger), [.approval])
        await transport.releaseListing()

        await transport.setReview("REVIEW_REQUIRED", for: project.name)
        await clock.wake()
        try await waitUntil { await transport.notificationReads >= 8 }
        await transport.setReview("APPROVED", for: project.name)
        await clock.wake()
        try await waitUntil { delivery.events.count == 2 }
        XCTAssertEqual(delivery.events.map(\.repository), [tools, project])
        XCTAssertTrue(delivery.events.allSatisfy { $0.trigger == .approval })
        XCTAssertEqual(title(in: controller), "Current listing")
    }

    private func title(in controller: AppController) -> String? {
        guard case .loaded(let sections) = controller.dashboardModel.contentState else { return nil }
        return sections.flatMap(\.pullRequests).first?.title
    }

    private func waitUntil(file: StaticString = #filePath, line: UInt = #line, _ condition: () async -> Bool) async throws {
        let deadline = ContinuousClock.now + .seconds(5)
        while await !condition() {
            guard ContinuousClock.now < deadline else {
                XCTFail("The scoped XPC state did not reach the expected checkpoint", file: file, line: line)
                throw URLError(.timedOut)
            }
            try await Task.sleep(for: .milliseconds(5))
        }
    }

    private actor ScopedHTTP: GitHubCore.GitHubHTTPTransport {
        private struct GraphQL: Decodable {
            struct Variables: Decodable { let name: String? }
            let query: String
            let variables: Variables?
        }

        private var blockedListing: CheckedContinuation<Void, Never>?
        private var holdNextListing = false
        private var listings = 0
        private var reviews: [String: String] = [:]
        private(set) var notificationReads = 0
        var listingIsHeld: Bool { blockedListing != nil }

        func holdListing() { holdNextListing = true }
        func releaseListing() {
            blockedListing?.resume()
            blockedListing = nil
        }
        func setReview(_ review: String, for repository: String) { reviews[repository] = review }

        func data(for request: URLRequest) async throws -> (Data, URLResponse) {
            guard let url = request.url, url.host == "api.github.com", url.path == "/graphql",
                  request.value(forHTTPHeaderField: "Authorization") == "Bearer fixture-token",
                  let body = request.httpBody else { throw URLError(.unsupportedURL) }
            let query = try JSONDecoder().decode(GraphQL.self, from: body)
            let payload: Data
            if query.query.contains("NotificationPullRequests"), let name = query.variables?.name, ["project", "tools"].contains(name) {
                notificationReads += 1
                let review = reviews[name, default: "REVIEW_REQUIRED"]
                payload = Data("""
                {"data":{"repository":{"isArchived":false,"pullRequests":{"totalCount":1,"pageInfo":{"hasNextPage":false},"nodes":[
                {"number":1,"title":"Fixture PR","url":"https://github.com/fixture/\(name)/pull/1","reviewDecision":"\(review)"}
                ]}}}}
                """.utf8)
            } else if query.query.contains("search(query:") {
                listings += 1
                let title: String
                if holdNextListing {
                    holdNextListing = false
                    title = "Retired listing"
                    await withCheckedContinuation { blockedListing = $0 }
                } else {
                    title = listings == 1 ? "Initial listing" : "Current listing"
                }
                payload = Data("""
                {"data":{"search":{"issueCount":1,"pageInfo":{"hasNextPage":false},"nodes":[
                {"__typename":"PullRequest","repository":{"nameWithOwner":"fixture/project"},"number":1,
                "title":"\(title)","url":"https://github.com/fixture/project/pull/1","isDraft":false,
                "updatedAt":"2026-10-10T00:00:00Z","headRefOid":"aaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaa"}
                ]}}}
                """.utf8)
            } else {
                throw URLError(.unsupportedURL)
            }
            return (payload, HTTPURLResponse(url: url, statusCode: 200, httpVersion: nil, headerFields: nil)!)
        }
    }

    private final class PendingDelivery: LocalNotificationDelivering {
        var holdNextAuthorization = false
        private var authorization: CheckedContinuation<Void, Never>?
        private(set) var events: [RepositoryNotificationEvent] = []
        var authorizationIsHeld: Bool { authorization != nil }

        func releaseAuthorization() {
            authorization?.resume()
            authorization = nil
        }

        func authorizationStatus() async -> LocalNotificationAuthorizationStatus {
            if holdNextAuthorization {
                holdNextAuthorization = false
                await withCheckedContinuation { authorization = $0 }
            }
            return .authorized
        }

        func requestAuthorization() async throws -> LocalNotificationAuthorizationStatus { .authorized }
        func deliver(_ event: RepositoryNotificationEvent) async throws { events.append(event) }
        func deliverPreview(_ event: RepositoryNotificationEvent) async throws {}
    }
}
