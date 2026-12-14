import Foundation
import Observation
import Synchronization
import SwiftUI
import UserNotifications
import WebKit
import XCTest
@testable import GHOrchestrator
import GHOrchestratorCore

@MainActor
final class AppControllerTests: XCTestCase {
    func testXPCLaunchRoutesAppFeaturesNotificationsAndDiagnosticsThroughOneService() async throws {
        let transport = try BackendXPCFeatureParityHTTP()
        let publicTransport = AppGitHubFixtureTransport([
            .init(#"{"tag_name":"v999.0.0","html_url":"https://github.com/orbit/app/releases/1","assets":[{"name":"App.dmg","browser_download_url":"https://github.com/orbit/app/App.dmg","size":2},{"name":"App.dmg.sha256.txt","browser_download_url":"https://github.com/orbit/app/App.dmg.sha256.txt","size":64}]}"#)
        ])
        let diagnostics = BackendXPCDiagnosticRecorder()
        let incarnation = UUID()
        let runtime = BackendXPCServiceRuntime(
            incarnation: incarnation, transport: transport, apiBaseURL: URL(string: "https://api.example.test")!,
            graphQLURL: URL(string: "https://api.example.test/graphql")!, metricsRecorder: diagnostics
        )
        let ticks = AsyncStream<Void>.makeStream()
        let clock = XPCTestPollClock(stream: ticks.stream)
        let service = BackendXPCState(
            runtime: runtime, requiresSessionInstallation: true, incarnation: incarnation,
            sleep: { schedule, duration in
                if schedule == .notifications { try await clock.sleep(duration) }
                else { try await Task.sleep(for: duration) }
            }
        )
        diagnostics.bind(service)
        let identifier = try XCTUnwrap(Bundle.main.bundleIdentifier)
        let team = try XCTUnwrap(Bundle.main.object(forInfoDictionaryKey: "XPCSigningTeamIdentifier") as? String)
        let requirement = "anchor apple generic and identifier \"\(identifier)\" and certificate leaf[subject.OU] = \"\(team)\""
        let listener = BackendXPCFixtureListener(state: service, requirement: requirement, installsSession: true)
        defer { ticks.continuation.finish(); listener.invalidate() }
        let credentials = AppGitHubFixtureCredentialStore(session: GitHubSession(
            accessToken: "fixture-token", tokenType: "Bearer", username: "fixture"
        ))
        let repository = ObservedRepository(owner: "fixture", name: "project")
        let store = SettingsStore(storageURL: makeIsolatedStorageURL())
        store.settings = AppSettings(
            observedRepositories: [repository], pullRequestOpenDestination: .inApp,
            graphQLSearchResultLimit: 50,
            repositoryNotificationSettings: [.init(repository: repository, enabled: true, enabledTriggers: [.approval])]
        )
        let delivery = AppControllerRecordingNotificationDelivery()
        var client: XPCBackendConnection?
        let controller = AppController(
            settingsStore: store, backendSelection: .xpc,
            xpcConnectionFactory: { broker in
                let connection = XPCBackendConnection(broker: broker, requirement: requirement) {
                    NSXPCConnection(listenerEndpoint: listener.endpoint)
                }
                client = connection
                return connection
            },
            dockIconVisibilityController: RecordingDockIconVisibilityController(),
            startAtLoginController: RecordingStartAtLoginController(), notificationDelivery: delivery,
            startsAutomaticUpdateChecks: false, gitHubTransport: publicTransport, credentialStore: credentials,
            gitHubConfiguration: BundleGitHubOAuthConfigurationProvider(
                environment: ["GH_ORCHESTRATOR_GITHUB_CLIENT_ID": "fixture-oauth-client"]
            )
        )
        let connection = try XCTUnwrap(client)
        try await waitForNativeViewer {
            if case .loaded(let sections) = controller.dashboardModel.contentState {
                return sections.flatMap(\.pullRequests).count == 100
                    && controller.requestLogModel.records.contains { $0.operation == "listDashboardPullRequests" }
            }
            return false
        }
        controller.settingsModel.loadRepositoryCatalogIfNeeded()
        try await waitForNativeViewer { controller.settingsModel.discoveredRepositories == [repository] }
        controller.openURL(URL(string: "https://github.com/fixture/project/pull/1")!)
        let viewer = try XCTUnwrap(controller.prViewerWindows.values.first)
        defer { viewer.close() }
        try await waitForNativeViewer { viewer.model.summary?.title == "Fixture PR" && viewer.model.loading.isEmpty }
        XCTAssertTrue(delivery.deliveredEvents.isEmpty)

        let before = await transport.requests
        let checkpoint = try await connection.status().checkpoint
        await connection.disconnect()
        let resumed = try await connection.status(after: checkpoint)
        XCTAssertEqual(resumed.checkpoint, checkpoint)
        let after = await transport.requests
        XCTAssertEqual(after, before)
        XCTAssertNil(controller.dashboardModel.refreshWarningMessage)

        await transport.approveFirstPullRequest()
        ticks.continuation.yield(())
        try await waitForNativeViewer { delivery.deliveredEvents.count == 1 }
        XCTAssertEqual(delivery.deliveredEvents.first?.trigger, .approval)
        XCTAssertEqual(delivery.deliveredEvents.first?.pullRequestNumber, 1)

        await controller.softwareUpdateModel.checkForUpdatesNow()
        XCTAssertEqual(controller.softwareUpdateModel.availableUpdate?.version, "999.0.0")
        let appRequests = await publicTransport.requests
        XCTAssertEqual(appRequests.map { $0.url?.path }, ["/repos/ipavlidakis/gh-orchestrator/releases/latest"])
        XCTAssertNil(appRequests.first?.value(forHTTPHeaderField: "Authorization"))
        let serviceRequests = await transport.requests
        XCTAssertTrue(serviceRequests.allSatisfy { $0.value(forHTTPHeaderField: "Authorization") == "Bearer fixture-token" })

        controller.authController.signOut()
        try await waitForNativeViewer { controller.settingsModel.authenticationState == .signedOut }
        XCTAssertNil(try credentials.loadSession())
        XCTAssertTrue(controller.prViewerWindows.isEmpty)
        XCTAssertEqual(controller.requestLogModel.records.map(\.operation), ["latestPublicRelease"])
    }

    func testNativeViewerUsesTheDefaultBackendForConversationChecksFilesAndReview() async throws {
        let transport = PRViewerFixtureTransport(host: "api.github.com")
        await transport.release(.catalog)
        await transport.release(.patches)
        let store = SettingsStore(storageURL: makeIsolatedStorageURL())
        store.settings = AppSettings(pullRequestOpenDestination: .inApp)
        let controller = AppController(
            settingsStore: store,
            dataSource: MutableDashboardDataSource(),
            sleeper: CancellingSleeper(),
            dockIconVisibilityController: RecordingDockIconVisibilityController(),
            startAtLoginController: RecordingStartAtLoginController(),
            notificationDelivery: AppControllerRecordingNotificationDelivery(),
            startsAutomaticUpdateChecks: false,
            gitHubTransport: transport,
            credentialStore: AppGitHubFixtureCredentialStore(session: GitHubSession(
                accessToken: "fixture-token", tokenType: "Bearer", username: "fixture"
            )),
            gitHubConfiguration: BundleGitHubOAuthConfigurationProvider(
                environment: ["GH_ORCHESTRATOR_GITHUB_CLIENT_ID": "fixture-oauth-client"]
            ),
            openURL: { _ in XCTFail("The viewer must stay in the app") }
        )
        let url = try XCTUnwrap(URL(string: "https://github.com/orbit/nova/pull/42"))
        controller.openURL(url)
        let viewer = try XCTUnwrap(controller.prViewerWindows.values.first)
        defer { viewer.close() }
        let model = viewer.model
        let root = try XCTUnwrap(viewer.window?.contentView)
        try await waitForNativeViewer {
            guard let web = self.firstWebView(in: root) else { return false }
            return (try? await web.evaluateJavaScript("document.querySelector('article.summary h1')?.textContent")) as? String == "Fixture PR"
                && model.checks.map(\.name) == ["build"] && model.loading.isEmpty
        }
        model.loadChecks()
        try await waitForNativeViewer { model.checks.map(\.name) == ["build", "lint"] }
        let initialPages = await transport.patchPages
        XCTAssertEqual(initialPages, [])

        model.showsDiffs = true
        try await waitForNativeViewer {
            guard let web = self.firstWebView(in: root) else { return false }
            return (try? await web.evaluateJavaScript("!!window.prDiff")) as? Bool == true
                && model.diffs?.patches.count == 101 && model.diffs?.loading == false
        }
        model.showsDiffs = false
        model.refreshCurrentSection()
        try await waitForNativeViewer { model.loading.isEmpty }
        let refreshedPages = await transport.patchPages
        XCTAssertEqual(refreshedPages, [1, 2])

        model.openReview()
        try await waitForNativeViewer { viewer.window?.attachedSheet != nil }
        model.reviewDraft.body = "Review from the signed app host."
        await transport.setReviewResponse(.lost)
        model.submitReview()
        try await waitForNativeViewer { model.reviewDraft.uncertain != nil && model.loading.isEmpty }
        XCTAssertEqual(model.reviewDraft.body, "Review from the signed app host.")
        model.submitReview()
        await transport.showReview()
        model.checkReviewConfirmation()
        try await waitForNativeViewer { viewer.window?.attachedSheet == nil && model.loading.isEmpty }
        let writes = await transport.mutations
        XCTAssertEqual(writes, ["COMMENT"])
        XCTAssertEqual(model.activity.last?.body, "Review from the signed app host.")
    }

    private func firstWebView(in view: NSView) -> WKWebView? {
        if let web = view as? WKWebView { return web }
        return view.subviews.lazy.compactMap { self.firstWebView(in: $0) }.first
    }

    private func waitForNativeViewer(
        file: StaticString = #filePath, line: UInt = #line, _ condition: () async -> Bool
    ) async throws {
        let deadline = ContinuousClock.now + .seconds(10)
        while await !condition() {
            guard ContinuousClock.now < deadline else {
                XCTFail("The native viewer did not reach the expected state", file: file, line: line)
                throw URLError(.timedOut)
            }
            try await Task.sleep(for: .milliseconds(10))
        }
    }

    func testProductionDashboardSettingsAndReleaseReadsUseTheSharedBackend() async throws {
        let runs = #"{"total_count":1,"workflow_runs":[{"id":91,"status":"completed","conclusion":"success","created_at":"2026-12-13T10:00:00Z","updated_at":"2026-12-13T10:02:00Z"}]}"#
        let transport = AppGitHubFixtureTransport([
            .init("""
            {"data":{"search":{"issueCount":1,"pageInfo":{"hasNextPage":false},"nodes":[{
              "__typename":"PullRequest","repository":{"nameWithOwner":"orbit/nova"},"number":42,
              "title":"Dashboard fixture","url":"https://github.com/orbit/nova/pull/42","isDraft":false,
              "updatedAt":"2026-12-01T10:00:00Z","headRefOid":"aaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaa",
              "commits":{"nodes":[{"commit":{"oid":"aaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaa","statusCheckRollup":{"state":"PENDING"}}}]}
            }]}}}
            """),
            .init(#"[{"full_name":"orbit/nova"}]"#, headers: [
                "x-ratelimit-limit": "5000", "x-ratelimit-remaining": "4999",
                "x-ratelimit-used": "1", "x-ratelimit-reset": "1800000000",
                "x-ratelimit-resource": "core",
            ]),
            .init(#"{"message":"Actions access denied"}"#, status: 403),
            .init(#"{"workflows":[{"id":9,"name":"CI","state":"active","path":".github/workflows/ci.yml"}]}"#),
            .init(runs),
            .init(#"{"total_count":1,"jobs":[{"id":21,"name":"Build","status":"completed"}]}"#),
            .init(runs),
            .init(#"{"tag_name":"v999.0.0","html_url":"https://github.com/orbit/app/releases/1","assets":[{"name":"App.dmg","browser_download_url":"https://github.com/orbit/app/App.dmg","size":2},{"name":"App.dmg.sha256.txt","browser_download_url":"https://github.com/orbit/app/App.dmg.sha256.txt","size":64}]}"#, headers: [
                "x-ratelimit-limit": "60", "x-ratelimit-remaining": "59",
                "x-ratelimit-used": "1", "x-ratelimit-reset": "1800000000",
                "x-ratelimit-resource": "core",
            ]),
        ])
        let credentials = AppGitHubFixtureCredentialStore(session: GitHubSession(
            accessToken: "fixture-token", tokenType: "Bearer", username: "octocat"
        ))
        let now = Date(timeIntervalSince1970: 1_799_999_900)
        let controller = AppController(
            settingsStore: configuredSettingsStore(),
            sleeper: CancellingSleeper(),
            dockIconVisibilityController: RecordingDockIconVisibilityController(),
            startAtLoginController: RecordingStartAtLoginController(),
            notificationDelivery: AppControllerRecordingNotificationDelivery(),
            softwareUpdateInstaller: RecordingSoftwareUpdateInstaller(),
            startsAutomaticUpdateChecks: false,
            gitHubTransport: transport,
            credentialStore: credentials,
            gitHubConfiguration: BundleGitHubOAuthConfigurationProvider(
                environment: ["GH_ORCHESTRATOR_GITHUB_CLIENT_ID": "fixture-oauth-client"]
            ),
            gitHubNow: { now }
        )

        XCTAssertEqual(controller.authController.state, .authenticated(username: "octocat"))
        await waitUntil("the collapsed dashboard") { controller.dashboardModel.lastRefreshedAt != nil }
        guard case .loaded(let sections) = controller.dashboardModel.contentState else {
            return XCTFail("Expected rows through the production dashboard composition.")
        }
        let row = try XCTUnwrap(sections.first?.pullRequests.first)
        XCTAssertEqual(row.id, "orbit/nova#42")
        XCTAssertEqual(row.checkRollupState, .pending)
        XCTAssertTrue(controller.dashboardModel.usesOnDemandDetails(for: row.id))

        controller.settingsModel.loadRepositoryCatalogIfNeeded()
        await waitUntil("the repository catalog") { controller.settingsModel.repositoryListState == .loaded }
        XCTAssertEqual(controller.settingsModel.discoveredRepositories.map(\.fullName), ["orbit/nova"])

        let settings = controller.settingsModel
        let repository = "openai/codex"
        settings.refreshWorkflowNames(repositoryID: repository)
        await waitUntil("the Settings permission error") {
            if case .failed(let message) = settings.workflowListState(repositoryID: repository) {
                return message.contains("Actions access denied")
            }
            return false
        }
        settings.refreshWorkflowNames(repositoryID: repository)
        await waitUntil("the workflow catalog") { settings.actionsInsightsSelectedWorkflowID == 9 }
        settings.loadActionsInsightsDependenciesIfNeeded()
        await waitUntil("the job catalog") { settings.actionsInsightsSelectedJobName == "Build" }
        settings.setActionsInsightsJobName(nil)
        await waitUntil("the Insights dashboard") {
            if case .loaded(let dashboard) = settings.actionsInsightsState { return dashboard.summary.successCount == 1 }
            return false
        }

        await controller.softwareUpdateModel.checkForUpdatesNow()
        XCTAssertEqual(controller.softwareUpdateModel.availableUpdate?.version, "999.0.0")

        let requests = await transport.requests
        XCTAssertEqual(requests.map { $0.url?.path }, [
            "/graphql", "/user/repos", "/repos/openai/codex/actions/workflows", "/repos/openai/codex/actions/workflows",
            "/repos/openai/codex/actions/workflows/9/runs", "/repos/openai/codex/actions/runs/91/jobs",
            "/repos/openai/codex/actions/workflows/9/runs", "/repos/ipavlidakis/gh-orchestrator/releases/latest",
        ])
        XCTAssertTrue(requests.dropLast().allSatisfy { $0.value(forHTTPHeaderField: "Authorization") == "Bearer fixture-token" })
        XCTAssertEqual(controller.requestLogModel.records.first { $0.operation == "listDashboardPullRequests" }?.statusCode, 200)
        XCTAssertNil(requests.last?.value(forHTTPHeaderField: "Authorization"))
        XCTAssertEqual(controller.requestLogModel.records.first?.timestamp, now)
        XCTAssertEqual(controller.requestLogModel.records.first { $0.rateLimit?.remaining == 59 }?.statusCode, 200)
        XCTAssertEqual(controller.requestLogModel.latestRateLimit?.remaining, 4999)
        XCTAssertEqual(controller.requestLogModel.latestRateLimitsByResource.map(\.remaining), [4999])

        controller.authController.signOut()
        await waitUntil("sign-out reaches Settings") { controller.settingsModel.authenticationState == .signedOut }
        XCTAssertEqual(settings.workflowListState(repositoryID: repository), .idle)
        XCTAssertEqual(settings.workflowJobListState(repositoryID: repository, workflowName: "CI"), .idle)
        XCTAssertEqual(settings.actionsInsightsState, .idle)
        XCTAssertTrue(settings.discoveredRepositories.isEmpty)
        XCTAssertNil(controller.requestLogModel.latestRateLimit)
        XCTAssertEqual(controller.requestLogModel.records.first?.operation, "latestPublicRelease")
    }

    func testPRDestinationRoutesToReusableWindowAndRestoresDockOnClose() async throws {
        let store = configuredSettingsStore(hideDockIcon: true)
        let dock = RecordingDockIconVisibilityController()
        let auth = MutableAuthController(state: .authenticated(username: "alex"))
        var browserURLs: [URL] = []
        let controller = AppController(settingsStore: store, dataSource: MutableDashboardDataSource(),
            authController: auth, sleeper: CancellingSleeper(),
            dockIconVisibilityController: dock, applicationIconController: RecordingApplicationIconController(),
            startAtLoginController: RecordingStartAtLoginController(), notificationDelivery: AppControllerRecordingNotificationDelivery(),
            softwareUpdateChecker: StubSoftwareUpdateChecker(), softwareUpdateInstaller: RecordingSoftwareUpdateInstaller(),
            startsAutomaticUpdateChecks: false, prDetailService: PRViewerFixtureService(), openURL: { browserURLs.append($0) })
        let url = URL(string: "https://github.com/orbit/nova/pull/42")!
        controller.openURL(url)
        XCTAssertEqual(browserURLs, [url])
        XCTAssertTrue(controller.prViewerWindows.isEmpty)
        controller.settingsModel.pullRequestOpenDestination = .inApp
        controller.openURL(url)
        let viewer = try XCTUnwrap(controller.prViewerWindows.values.first)
        defer { viewer.close() }
        XCTAssertTrue(try XCTUnwrap(viewer.window).isVisible)
        XCTAssertEqual(dock.appliedValues.last, false)
        controller.openURL(URL(string: "https://github.com/ORBIT/NOVA/pull/42#discussion_r1")!)
        XCTAssertEqual(controller.prViewerWindows.count, 1)
        controller.openInBrowser(url)
        XCTAssertEqual(browserURLs, [url, url])
        let job = URL(string: "https://github.com/orbit/nova/actions/runs/1")!
        controller.openURL(job)
        XCTAssertEqual(browserURLs.last, job)
        viewer.close()
        XCTAssertTrue(controller.prViewerWindows.isEmpty)
        XCTAssertEqual(dock.appliedValues.last, true)
        controller.openURL(url)
        let signedInViewer = try XCTUnwrap(controller.prViewerWindows.values.first)
        auth.state = .signedOut
        await waitUntil("PR viewer closes after sign out") { controller.prViewerWindows.isEmpty }
        XCTAssertFalse(try XCTUnwrap(signedInViewer.window).isVisible)
        XCTAssertTrue(signedInViewer.model.loading.isEmpty)
    }

    func testAppControllerSeedsAndPropagatesAuthenticationStateIntoSettingsAndDashboardModels() async {
        let authController = MutableAuthController(state: .authenticated(username: "octocat"))
        let dataSource = MutableDashboardDataSource()
        let controller = AppController(
            settingsStore: configuredSettingsStore(),
            dataSource: dataSource,
            authController: authController,
            sleeper: CancellingSleeper(),
            dockIconVisibilityController: RecordingDockIconVisibilityController(),
            startAtLoginController: RecordingStartAtLoginController(),
            notificationDelivery: AppControllerRecordingNotificationDelivery(),
            softwareUpdateChecker: StubSoftwareUpdateChecker(),
            softwareUpdateInstaller: RecordingSoftwareUpdateInstaller(),
            startsAutomaticUpdateChecks: false
        )

        XCTAssertEqual(
            controller.settingsModel.authenticationState,
            .authenticated(username: "octocat")
        )
        XCTAssertEqual(
            controller.dashboardModel.authenticationState,
            .authenticated(username: "octocat")
        )

        authController.state = .signedOut

        await waitUntil("settings model authentication state update") {
            controller.settingsModel.authenticationState == .signedOut
        }

        XCTAssertEqual(controller.dashboardModel.authenticationState, .signedOut)
        XCTAssertEqual(controller.dashboardModel.state, .signedOut)
    }

    func testManualRefreshActionTriggersDashboardRefreshThroughSettingsModel() async {
        let dataSource = MutableDashboardDataSource()
        let controller = AppController(
            settingsStore: configuredSettingsStore(),
            dataSource: dataSource,
            authController: MutableAuthController(state: .authenticated(username: "octocat")),
            sleeper: CancellingSleeper(),
            dockIconVisibilityController: RecordingDockIconVisibilityController(),
            startAtLoginController: RecordingStartAtLoginController(),
            notificationDelivery: AppControllerRecordingNotificationDelivery(),
            softwareUpdateChecker: StubSoftwareUpdateChecker(),
            softwareUpdateInstaller: RecordingSoftwareUpdateInstaller(),
            startsAutomaticUpdateChecks: false
        )

        await waitUntil("initial dashboard refresh") {
            dataSource.currentLoadCount() == 1
        }

        XCTAssertTrue(controller.settingsModel.hasManualRefreshAction)

        controller.settingsModel.requestManualRefresh()

        await waitUntil("manual refresh to reach dashboard model") {
            dataSource.currentLoadCount() == 2
        }
    }

    func testSettingsAuthActionsDelegateToAuthController() {
        let authController = MutableAuthController(state: .signedOut)
        let controller = AppController(
            settingsStore: configuredSettingsStore(),
            dataSource: MutableDashboardDataSource(),
            authController: authController,
            sleeper: CancellingSleeper(),
            dockIconVisibilityController: RecordingDockIconVisibilityController(),
            startAtLoginController: RecordingStartAtLoginController(),
            notificationDelivery: AppControllerRecordingNotificationDelivery(),
            softwareUpdateChecker: StubSoftwareUpdateChecker(),
            softwareUpdateInstaller: RecordingSoftwareUpdateInstaller(),
            startsAutomaticUpdateChecks: false
        )

        controller.settingsModel.requestSignIn()
        controller.settingsModel.requestSignOut()

        XCTAssertEqual(authController.signInCount, 1)
        XCTAssertEqual(authController.signOutCount, 1)
    }

#if DEBUG
    func testNotificationDebugPreviewUsesPreviewDeliveryPath() async {
        let notificationDelivery = AppControllerRecordingNotificationDelivery()
        let controller = AppController(
            settingsStore: configuredSettingsStore(),
            dataSource: MutableDashboardDataSource(),
            authController: MutableAuthController(state: .authenticated(username: "octocat")),
            sleeper: CancellingSleeper(),
            dockIconVisibilityController: RecordingDockIconVisibilityController(),
            startAtLoginController: RecordingStartAtLoginController(),
            notificationDelivery: notificationDelivery,
            softwareUpdateChecker: StubSoftwareUpdateChecker(),
            softwareUpdateInstaller: RecordingSoftwareUpdateInstaller(),
            startsAutomaticUpdateChecks: false
        )

        XCTAssertTrue(controller.settingsModel.canSendNotificationDebugPreview)

        controller.settingsModel.requestNotificationDebugPreview()

        await waitUntil("notification debug preview delivery") {
            notificationDelivery.previewedEvents.count == 1
        }

        XCTAssertTrue(notificationDelivery.deliveredEvents.isEmpty)
        XCTAssertEqual(notificationDelivery.previewedEvents[0].trigger, .pullRequestCreated)
    }
#endif

    func testAppControllerAppliesDockIconPreferenceAtLaunchAndWhenSettingsChange() async {
        let store = configuredSettingsStore(hideDockIcon: true)
        let dockIconController = RecordingDockIconVisibilityController()
        let applicationIconController = RecordingApplicationIconController()
        let controller = AppController(
            settingsStore: store,
            dataSource: MutableDashboardDataSource(),
            authController: MutableAuthController(state: .authenticated(username: "octocat")),
            sleeper: CancellingSleeper(),
            dockIconVisibilityController: dockIconController,
            applicationIconController: applicationIconController,
            startAtLoginController: RecordingStartAtLoginController(),
            notificationDelivery: AppControllerRecordingNotificationDelivery(),
            softwareUpdateChecker: StubSoftwareUpdateChecker(),
            softwareUpdateInstaller: RecordingSoftwareUpdateInstaller(),
            startsAutomaticUpdateChecks: false
        )

        await waitUntil("initial dock icon preference application") {
            dockIconController.appliedValues == [true]
        }
        XCTAssertTrue(controller.settingsModel.hideDockIcon)

        controller.settingsModel.hideDockIcon = false

        await waitUntil("dock icon preference update") {
            dockIconController.appliedValues == [true, false]
        }
        XCTAssertEqual(applicationIconController.applyCurrentSystemAppearanceCallCount, 1)
    }

    func testSettingsWindowVisibilityTemporarilyShowsDockIconWhenPreferenceIsHidden() async {
        let store = configuredSettingsStore(hideDockIcon: true)
        let dockIconController = RecordingDockIconVisibilityController()
        let applicationIconController = RecordingApplicationIconController()
        let controller = AppController(
            settingsStore: store,
            dataSource: MutableDashboardDataSource(),
            authController: MutableAuthController(state: .authenticated(username: "octocat")),
            sleeper: CancellingSleeper(),
            dockIconVisibilityController: dockIconController,
            applicationIconController: applicationIconController,
            startAtLoginController: RecordingStartAtLoginController(),
            notificationDelivery: AppControllerRecordingNotificationDelivery(),
            softwareUpdateChecker: StubSoftwareUpdateChecker(),
            softwareUpdateInstaller: RecordingSoftwareUpdateInstaller(),
            startsAutomaticUpdateChecks: false
        )

        await waitUntil("initial hidden Dock icon preference application") {
            dockIconController.appliedValues == [true]
        }

        controller.setSettingsWindowVisible(true)

        XCTAssertEqual(dockIconController.appliedValues, [true, false])
        XCTAssertEqual(applicationIconController.applyCurrentSystemAppearanceCallCount, 1)

        controller.setSettingsWindowVisible(false)

        XCTAssertEqual(dockIconController.appliedValues, [true, false, true])
        XCTAssertEqual(applicationIconController.applyCurrentSystemAppearanceCallCount, 1)
    }

    func testOpeningDashboardURLReappliesHiddenDockIconPreference() async {
        let store = configuredSettingsStore(hideDockIcon: true)
        let dockIconController = RecordingDockIconVisibilityController()
        var openedURLs: [URL] = []
        let controller = AppController(
            settingsStore: store,
            dataSource: MutableDashboardDataSource(),
            authController: MutableAuthController(state: .authenticated(username: "octocat")),
            sleeper: CancellingSleeper(),
            dockIconVisibilityController: dockIconController,
            applicationIconController: RecordingApplicationIconController(),
            startAtLoginController: RecordingStartAtLoginController(),
            notificationDelivery: AppControllerRecordingNotificationDelivery(),
            softwareUpdateChecker: StubSoftwareUpdateChecker(),
            softwareUpdateInstaller: RecordingSoftwareUpdateInstaller(),
            startsAutomaticUpdateChecks: false,
            openURL: { openedURLs.append($0) }
        )

        await waitUntil("initial hidden Dock icon preference application") {
            dockIconController.appliedValues == [true]
        }

        let url = URL(string: "https://github.com/openai/codex/actions/runs/1/job/2")!
        controller.openURL(url)

        XCTAssertEqual(openedURLs, [url])
        await waitUntil("hidden Dock icon preference reapplication") {
            dockIconController.appliedValues == [true, true]
        }
    }

    func testNotificationClickRestoresDockPreferenceAndPreservesSettingsOverride() async throws {
        let center = UNUserNotificationCenter.current()
        let previousDelegate = center.delegate
        defer { center.delegate = previousDelegate }

        let store = configuredSettingsStore(hideDockIcon: true)
        let dockIconController = RecordingDockIconVisibilityController()
        var openedURLs: [URL] = []
        var dockApplicationCountAtLastOpen: Int?
        let controller = AppController(
            settingsStore: store,
            dataSource: MutableDashboardDataSource(),
            authController: MutableAuthController(state: .signedOut),
            sleeper: CancellingSleeper(),
            dockIconVisibilityController: dockIconController,
            applicationIconController: RecordingApplicationIconController(),
            startAtLoginController: RecordingStartAtLoginController(),
            softwareUpdateChecker: StubSoftwareUpdateChecker(),
            softwareUpdateInstaller: RecordingSoftwareUpdateInstaller(),
            startsAutomaticUpdateChecks: false,
            openURL: { url in
                openedURLs.append(url)
                dockApplicationCountAtLastOpen = dockIconController.appliedValues.count
            }
        )
        await waitUntil("initial hidden Dock policy") {
            dockIconController.appliedValues.last == true
        }

        let delivery = try XCTUnwrap(center.delegate as? UserNotificationCenterDelivery)
        let url = URL(string: "https://github.com/openai/codex/actions/runs/1/job/2")!
        let content = UNMutableNotificationContent()
        content.userInfo = [LocalNotificationUserInfo.targetURLKey: url.absoluteString]
        let request = UNNotificationRequest(identifier: "dock-regression", content: content, trigger: nil)
        let notification = try XCTUnwrap(UNNotification(coder: NotificationResponseDecoder(values: [
            "request": request,
            "date": Date()
        ])))
        let response = try XCTUnwrap(UNNotificationResponse(coder: NotificationResponseDecoder(values: [
            "notification": notification,
            "actionIdentifier": UNNotificationDefaultActionIdentifier
        ])))
        for (settingsVisible, hidesDockIcon) in [(false, true), (true, true), (false, false)] {
            controller.setSettingsWindowVisible(settingsVisible)
            if store.settings.hideDockIcon != hidesDockIcon {
                store.settings.hideDockIcon = hidesDockIcon
            }
            let shouldHideDockIcon = hidesDockIcon && !settingsVisible
            await waitUntil("Dock policy before notification click") {
                dockIconController.appliedValues.last == shouldHideDockIcon
            }
            dockApplicationCountAtLastOpen = nil
            let openedCount = openedURLs.count
            await delivery.userNotificationCenter(center, didReceive: response)
            await waitUntil("notification URL and restored Dock policy") {
                guard let countAtOpen = dockApplicationCountAtLastOpen else { return false }
                return dockIconController.appliedValues.count > countAtOpen
            }
            XCTAssertEqual(openedURLs.last, url)
            XCTAssertEqual(openedURLs.count, openedCount + 1)
            XCTAssertEqual(dockIconController.appliedValues.last, shouldHideDockIcon)
        }
    }

    func testVisibleDockIconPreferenceReappliesCustomDockIconAtLaunch() async {
        let dockIconController = RecordingDockIconVisibilityController()
        let applicationIconController = RecordingApplicationIconController()
        let controller = AppController(
            settingsStore: configuredSettingsStore(hideDockIcon: false),
            dataSource: MutableDashboardDataSource(),
            authController: MutableAuthController(state: .authenticated(username: "octocat")),
            sleeper: CancellingSleeper(),
            dockIconVisibilityController: dockIconController,
            applicationIconController: applicationIconController,
            startAtLoginController: RecordingStartAtLoginController(),
            notificationDelivery: AppControllerRecordingNotificationDelivery(),
            softwareUpdateChecker: StubSoftwareUpdateChecker(),
            softwareUpdateInstaller: RecordingSoftwareUpdateInstaller(),
            startsAutomaticUpdateChecks: false
        )

        await waitUntil("initial visible Dock icon preference application") {
            dockIconController.appliedValues == [false]
        }

        XCTAssertFalse(controller.settingsModel.hideDockIcon)
        XCTAssertEqual(applicationIconController.applyCurrentSystemAppearanceCallCount, 1)
    }

    func testAppControllerAppliesStartAtLoginPreferenceAtLaunchAndWhenSettingsChange() async {
        let store = configuredSettingsStore(startAtLogin: true)
        let startAtLoginController = RecordingStartAtLoginController(status: .disabled)
        let controller = AppController(
            settingsStore: store,
            dataSource: MutableDashboardDataSource(),
            authController: MutableAuthController(state: .authenticated(username: "octocat")),
            sleeper: CancellingSleeper(),
            dockIconVisibilityController: RecordingDockIconVisibilityController(),
            startAtLoginController: startAtLoginController,
            notificationDelivery: AppControllerRecordingNotificationDelivery(),
            softwareUpdateChecker: StubSoftwareUpdateChecker(),
            softwareUpdateInstaller: RecordingSoftwareUpdateInstaller(),
            startsAutomaticUpdateChecks: false
        )

        await waitUntil("initial start at login preference application") {
            startAtLoginController.appliedValues == [true]
        }
        XCTAssertTrue(controller.settingsModel.startAtLogin)
        XCTAssertEqual(controller.settingsModel.startAtLoginRegistrationStatus, .enabled)

        controller.settingsModel.startAtLogin = false

        await waitUntil("start at login preference update") {
            startAtLoginController.appliedValues == [true, false]
        }
        XCTAssertEqual(controller.settingsModel.startAtLoginRegistrationStatus, .disabled)
    }

    func testSettingsStartAtLoginSystemSettingsActionDelegatesToController() {
        let startAtLoginController = RecordingStartAtLoginController(
            status: .requiresApproval,
            updatesStatusOnSet: false
        )
        let controller = AppController(
            settingsStore: configuredSettingsStore(startAtLogin: true),
            dataSource: MutableDashboardDataSource(),
            authController: MutableAuthController(state: .authenticated(username: "octocat")),
            sleeper: CancellingSleeper(),
            dockIconVisibilityController: RecordingDockIconVisibilityController(),
            startAtLoginController: startAtLoginController,
            notificationDelivery: AppControllerRecordingNotificationDelivery(),
            softwareUpdateChecker: StubSoftwareUpdateChecker(),
            softwareUpdateInstaller: RecordingSoftwareUpdateInstaller(),
            startsAutomaticUpdateChecks: false
        )

        XCTAssertTrue(controller.settingsModel.canOpenLoginItemsSettings)

        controller.settingsModel.requestOpenLoginItemsSettings()

        XCTAssertEqual(startAtLoginController.openSystemSettingsCallCount, 1)
    }

    private func configuredSettingsStore(
        hideDockIcon: Bool = false,
        startAtLogin: Bool = false
    ) -> SettingsStore {
        let store = SettingsStore(storageURL: makeIsolatedStorageURL())
        store.settings = AppSettings(
            observedRepositories: [
                ObservedRepository(owner: "openai", name: "codex")
            ],
            hideDockIcon: hideDockIcon,
            startAtLogin: startAtLogin
        )
        return store
    }

    private func waitUntil(
        _ description: String,
        condition: @escaping () -> Bool
    ) async {
        let deadline = ContinuousClock.now + .seconds(2)
        while ContinuousClock.now < deadline {
            if condition() {
                return
            }

            try? await Task.sleep(for: .milliseconds(5))
        }

        XCTFail("Timed out waiting for \(description)")
    }

    private func makeIsolatedStorageURL() -> URL {
        let rootURL = FileManager.default.temporaryDirectory
            .appendingPathComponent("GHOrchestrator.AppControllerTests.\(UUID().uuidString)", isDirectory: true)
        let storageURL = rootURL
            .appendingPathComponent("Application Support", isDirectory: true)
            .appendingPathComponent("GHOrchestrator", isDirectory: true)
            .appendingPathComponent("settings.json", isDirectory: false)

        addTeardownBlock {
            try? FileManager.default.removeItem(at: rootURL)
        }

        return storageURL
    }
}

private struct XPCTestPollClock: Sendable {
    let stream: AsyncStream<Void>

    func sleep(_ duration: Duration) async throws {
        XCTAssertEqual(duration, .seconds(60))
        var next = stream.makeAsyncIterator()
        guard await next.next() != nil else { throw CancellationError() }
    }
}

private final class MutableDashboardDataSource: DashboardDataSource, @unchecked Sendable {
    private let loadCount = Mutex(0)
    private let sections: [RepositorySection]

    init(sections: [RepositorySection] = []) {
        self.sections = sections
    }

    func loadDashboard(
        for _: AppSettings,
        filter _: DashboardFilter
    ) async throws -> DashboardRefreshResult {
        loadCount.withLock { count in
            count += 1
        }

        return DashboardRefreshResult(sections: sections)
    }

    func rerunWorkflowJob(
        repository _: ObservedRepository,
        jobID _: Int
    ) async throws {}

    func currentLoadCount() -> Int {
        loadCount.withLock { count in
            count
        }
    }
}

@MainActor
@Observable
private final class MutableAuthController: GitHubAuthControlling {
    var state: GitHubAuthenticationState
    private(set) var signInCount = 0
    private(set) var signOutCount = 0

    init(state: GitHubAuthenticationState) {
        self.state = state
    }

    func startSignIn() {
        signInCount += 1
    }

    func signOut() {
        signOutCount += 1
    }
}

struct CancellingSleeper: DashboardSleepProviding {
    func sleep(for _: Duration) async throws {
        throw CancellationError()
    }
}

@MainActor
final class AppControllerRecordingNotificationDelivery: LocalNotificationDelivering {
    private(set) var deliveredEvents: [RepositoryNotificationEvent] = []
    private(set) var previewedEvents: [RepositoryNotificationEvent] = []

    func authorizationStatus() async -> LocalNotificationAuthorizationStatus {
        .authorized
    }

    func requestAuthorization() async throws -> LocalNotificationAuthorizationStatus {
        .authorized
    }

    func deliver(_ event: RepositoryNotificationEvent) async throws {
        deliveredEvents.append(event)
    }

    func deliverPreview(_ event: RepositoryNotificationEvent) async throws {
        previewedEvents.append(event)
    }
}

private final class NotificationResponseDecoder: NSCoder {
    private let values: [String: Any]

    init(values: [String: Any]) {
        self.values = values
        super.init()
    }

    override var allowsKeyedCoding: Bool { true }

    override func decodeObject(forKey key: String) -> Any? {
        values[key]
    }
}

@MainActor
final class RecordingDockIconVisibilityController: DockIconVisibilityControlling {
    private(set) var appliedValues: [Bool] = []

    func apply(hideDockIcon: Bool) {
        appliedValues.append(hideDockIcon)
    }
}

@MainActor
private final class RecordingApplicationIconController: ApplicationIconControlling {
    private(set) var applyColorSchemeCallCount = 0
    private(set) var applyCurrentSystemAppearanceCallCount = 0

    func apply(colorScheme _: ColorScheme) {
        applyColorSchemeCallCount += 1
    }

    func applyCurrentSystemAppearance() {
        applyCurrentSystemAppearanceCallCount += 1
    }
}

@MainActor
final class RecordingStartAtLoginController: StartAtLoginControlling {
    var registrationStatus: StartAtLoginRegistrationStatus
    private(set) var appliedValues: [Bool] = []
    private(set) var openSystemSettingsCallCount = 0
    var errorToThrow: Error?
    private let updatesStatusOnSet: Bool

    init(
        status: StartAtLoginRegistrationStatus = .disabled,
        updatesStatusOnSet: Bool = true
    ) {
        self.registrationStatus = status
        self.updatesStatusOnSet = updatesStatusOnSet
    }

    func setStartAtLoginEnabled(_ isEnabled: Bool) throws {
        appliedValues.append(isEnabled)

        if let errorToThrow {
            throw errorToThrow
        }

        if updatesStatusOnSet {
            registrationStatus = isEnabled ? .enabled : .disabled
        }
    }

    func openSystemSettingsLoginItems() {
        openSystemSettingsCallCount += 1
    }
}
