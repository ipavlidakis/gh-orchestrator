#if BACKEND_NATIVE_PROBE
import AppKit
import GHOrchestratorCore
import Synchronization
import WebKit

/// Runs the app's normal window and model entry points with a private settings profile and fixture transport.
@MainActor
final class BackendNativeProbe {
    private let mode: BackendLaunchSelection
    private let rustRuntime: Bool
    private let dashboardEngine: BackendXPCDashboardEngine
    private let endpoint: URL
    private let settingsURL: URL
    private var connection: XPCBackendConnection?
    private var lastPeer: BackendXPCPeer?
    private var window: String?

    static func launch() -> BackendNativeProbe {
        do {
            return try BackendNativeProbe(environment: ProcessInfo.processInfo.environment)
        } catch {
            FileHandle.standardError.write(Data("Native backend probe rejected its fixture inputs.\n".utf8))
            exit(EX_CONFIG)
        }
    }

    private init(environment: [String: String]) throws {
        guard Bundle.main.object(forInfoDictionaryKey: "BackendNativeProbe") as? Bool == true,
              let mode = environment["GH_ORCHESTRATOR_BACKEND"].flatMap(BackendLaunchSelection.init(rawValue:)),
              let endpoint = environment["GH_BACKEND_FIXTURE_URL"].flatMap(URL.init(string:)),
              BackendNativeProbeHTTPTransport.endpoint(endpoint) != nil,
              let path = environment["GH_BACKEND_FIXTURE_EVENTS"], path.hasPrefix("/") else { throw Failure.invalidInputs }
        let events = URL(fileURLWithPath: path).standardizedFileURL
        let directory = events.deletingLastPathComponent()
        let profile = directory.appendingPathComponent("home", isDirectory: true)
        guard environment["CFFIXED_USER_HOME"] == profile.path,
              FileManager.default.homeDirectoryForCurrentUser.resolvingSymlinksInPath() == profile.resolvingSymlinksInPath()
        else { throw Failure.invalidInputs }
        let engine = environment["GH_BACKEND_PROBE_RUNTIME"] ?? "swift"
        guard engine == "swift" || engine == "rust" else { throw Failure.invalidInputs }
        let rustRuntime = engine == "rust"
        if rustRuntime {
#if RUST_BACKEND_NATIVE_PROBE
            guard mode == .xpc, Bundle.main.object(forInfoDictionaryKey: "BackendRustNativeProbe") as? Bool == true,
                  BackendXPCDashboardEngine.forLaunch(environment: environment) == .swift else {
                throw Failure.invalidInputs
            }
#else
            throw Failure.invalidInputs
#endif
        }
        self.mode = mode
        self.rustRuntime = rustRuntime
        dashboardEngine = .forLaunch(environment: environment)
        self.endpoint = endpoint
        settingsURL = directory.appendingPathComponent("settings.json")
        try BackendNativeProbeEvents.open(events, mode: mode.rawValue, endpoint: endpoint, rustRuntime: rustRuntime)
        BackendNativeProbeEvents.emit("actionStart", scenario: "startup")
        BackendNativeProbeEvents.emit("fixtureGuard", fields: [
            "details": [
                "endpoint": endpoint.absoluteString, "redirects": false, "profilePath": profile.path, "runtime": engine,
                "pollIntervalSeconds": AppSettings.allowedPollingIntervalRange.lowerBound
            ] as [String: any Sendable]
        ])
    }

    func makeController(applicationIconController: ApplicationIconController) -> AppController {
        let store = SettingsStore(storageURL: settingsURL)
        let repository = ObservedRepository(owner: "fixture", name: "project")
        store.settings = AppSettings(
            observedRepositories: [repository], pullRequestOpenDestination: .inApp,
            pollingIntervalSeconds: AppSettings.allowedPollingIntervalRange.lowerBound, automaticallyCheckForUpdates: false,
            graphQLSearchResultLimit: 50,
            repositoryNotificationSettings: [.init(repository: repository, enabled: true, enabledTriggers: [.approval])]
        )
        return AppController(
            settingsStore: store, backendSelection: mode, dashboardEngine: dashboardEngine,
            xpcConnectionFactory: { [weak self] broker in
                let required: Set<BackendXPCCapability> = self?.rustRuntime == true
                    ? BackendXPCCapability.ordinary.union([.rustIntegratedFixture]) : []
                let backend = XPCBackendConnection(peer: XPCPeerIdentity(), broker: broker, requiring: required)
                self?.connection = backend
                return backend
            },
            applicationIconController: applicationIconController, startAtLoginController: LoginItems(),
            notificationDelivery: NotificationDelivery(), softwareUpdateInstaller: ProbeUpdateInstaller(),
            startsAutomaticUpdateChecks: false,
            gitHubTransport: BackendNativeProbeHTTPTransport(
                appEndpoint: endpoint,
                publicReleasePath: "/repos/\(AppMetadata.releaseRepositoryOwner)/\(AppMetadata.releaseRepositoryName)/releases/latest"
            ), credentialStore: Credentials(),
            gitHubConfiguration: BundleGitHubOAuthConfigurationProvider(
                environment: ["GH_ORCHESTRATOR_GITHUB_CLIENT_ID": "fixture-oauth-client"]
            ),
            openURL: { _ in }
        )
    }

    func start(controller: AppController, menu: MenuBarPopoverPresenter) {
        Task.detached { [self, controller, menu] in
            do {
                try await startup(controller, menu: menu)
                while let line = readLine(), !line.isEmpty {
                    if try await execute(line, controller: controller, menu: menu) { return }
                }
                await quit(controller)
            } catch let failure as Failure {
                BackendNativeProbeEvents.emit("error", fields: ["code": failure.rawValue])
                exit(EX_SOFTWARE)
            } catch {
                BackendNativeProbeEvents.emit("error", fields: ["code": "operationFailed"])
                exit(EX_SOFTWARE)
            }
        }
    }

    private func startup(_ controller: AppController, menu: MenuBarPopoverPresenter) async throws {
        do {
            try await wait {
                if NSApp.isRunning { menu.showPopover() }
                return self.rows(in: controller).count == 100 && menu.layoutVisibleProbeContent()
            }
        } catch {
            BackendNativeProbeEvents.emit("startupState", fields: [
                "rows": rows(in: controller).count, "popoverVisible": menu.layoutVisibleProbeContent(),
                "refreshing": controller.dashboardModel.isRefreshing,
                "operations": controller.requestLogModel.records.map { "\($0.operation ?? "unknown"):\($0.statusCode ?? 0)" },
                "authenticated": controller.authController.state == .authenticated(username: "fixture")
            ])
            throw error
        }
        BackendNativeProbeEvents.emit("useful", scenario: "startup", fields: ["rows": 100])
        let peer = try await peerFields()
        BackendNativeProbeEvents.emit("complete", scenario: "startup", fields: peer)
    }

    private func execute(_ line: String, controller: AppController, menu: MenuBarPopoverPresenter) async throws -> Bool {
        let parts = line.split(separator: " ", maxSplits: 1)
        guard let command = parts.first.map(String.init) else { throw Failure.invalidCommand }
        if command == "windowBegin" || command == "windowEnd" {
            guard parts.count == 2, parts[1].wholeMatch(of: /[a-zA-Z0-9._-]{1,64}/) != nil else { throw Failure.invalidCommand }
            let scenario = String(parts[1])
            guard command == "windowBegin" ? window == nil : window == scenario else { throw Failure.invalidCommand }
            let fields = try await peerFields()
            window = command == "windowBegin" ? scenario : nil
            BackendNativeProbeEvents.emit(command, scenario: scenario, fields: fields)
            return false
        }
        guard parts.count == 1 else { throw Failure.invalidCommand }
        BackendNativeProbeEvents.emit("actionStart", scenario: command)
        let fields: [String: any Sendable]
        switch command {
        case "dashboard", "refresh":
            menu.showPopover()
            let dashboard = controller.dashboardModel
            let previous = dashboard.lastRefreshedAt
            if command == "refresh" { dashboard.refresh() }
            try await wait {
                self.rows(in: controller).count == 100 && menu.layoutVisibleProbeContent()
                    && (command == "dashboard" || dashboard.lastRefreshedAt != previous)
            }
            fields = ["rows": 100]
            BackendNativeProbeEvents.emit("useful", scenario: command, fields: fields)
        case "actionsExpanded", "actionsReexpanded", "dashboardCommentsExpanded":
            menu.showPopover()
            try await dashboardDetail(command, controller: controller)
            try await wait { menu.layoutVisibleProbeContent() }
            fields = [:]
            BackendNativeProbeEvents.emit("useful", scenario: command)
        case "retryDashboardJob":
            menu.showPopover()
            let dashboard = controller.dashboardModel
            let previous = dashboard.lastRefreshedAt
            dashboard.retryWorkflowJob(repository: .init(owner: "fixture", name: "project"), jobID: 1)
            try await wait {
                !dashboard.isRetryingJob(1) && dashboard.retryErrorMessage(for: 1) == nil
                    && dashboard.lastRefreshedAt != previous && self.rows(in: controller).count == 100
                    && menu.layoutVisibleProbeContent()
            }
            fields = ["rows": 100]
            BackendNativeProbeEvents.emit("useful", scenario: command, fields: fields)
        case "conversation", "conversationRefresh":
            try await conversation(command, controller: controller, menu: menu)
            fields = [:]
        case "checks":
            let model = try viewer(in: controller).model
            model.loadChecks()
            try await wait { model.loading.isEmpty && model.checks.count == 2 && model.errors.isEmpty }
            fields = ["checks": 2]
        case "firstPatch":
            try await firstPatch(in: viewer(in: controller))
            fields = ["files": 101]
        case "firstPatchProfile", "cachedPatchProfile":
            try await firstPatchProfile(command, in: viewer(in: controller))
            fields = ["files": 101]
        case "disconnect":
            try await disconnect(controller)
            return false
        case "recover":
            fields = try await recover()
            BackendNativeProbeEvents.emit("useful", scenario: command, fields: fields)
        case "status":
            fields = try await peerFields()
        case "updater":
            await controller.softwareUpdateModel.checkForUpdatesNow()
            switch controller.softwareUpdateModel.state {
            case .updateAvailable(let update):
                fields = ["result": "available", "version": update.version, "asset": update.downloadAsset.name,
                          "checksum": update.checksumAsset.name]
            case .failed:
                fields = ["result": "failed"]
            default:
                throw Failure.invalidInputs
            }
        case "signOut":
            controller.authController.signOut()
            try await wait { controller.authController.state == .signedOut && self.rows(in: controller).isEmpty }
            fields = ["rows": 0]
        case "quit":
            BackendNativeProbeEvents.emit("complete", scenario: command)
            await quit(controller)
            return true
        default: throw Failure.invalidCommand
        }
        BackendNativeProbeEvents.emit("complete", scenario: command, fields: fields)
        return false
    }

    private func conversation(_ command: String, controller: AppController, menu: MenuBarPopoverPresenter) async throws {
        if command == "conversation" {
#if RUST_BACKEND_NATIVE_PROBE
            if rustRuntime {
                guard let connection else { throw Failure.missingView }
                try await connection.probeBindViewer(address: .init(owner: "fixture", repository: "project", number: 1))
            }
#endif
            menu.closePopover()
            controller.openURL(URL(string: "https://github.com/fixture/project/pull/1")!)
        } else {
            let model = try viewer(in: controller).model
            model.showsDiffs = false
            model.refreshCurrentSection()
        }
        let viewer = try viewer(in: controller)
        try await wait {
            guard viewer.window?.isVisible == true, let web = self.webView(in: viewer.window?.contentView) else { return false }
            return (try? await web.evaluateJavaScript("document.querySelector('article.summary h1')?.textContent")) as? String == "Fixture PR"
        }
        BackendNativeProbeEvents.emit("useful", scenario: command)
        let model = viewer.model
        try await wait { model.loading.isEmpty && model.activity.count == 1 && model.threads.count == 1 && model.errors.isEmpty }
    }

    private func firstPatch(in viewer: PRViewerWindowController) async throws {
        let model = viewer.model
        guard let diff = model.diffs else { throw Failure.missingView }
        model.showsDiffs = true
        try await wait {
            guard let patch = diff.selectedPatch, patch.patch != nil, let web = self.webView(in: viewer.window?.contentView),
                  let encodedPath = try? JSONEncoder().encode(patch.filename) else { return false }
            let path = String(decoding: encodedPath, as: UTF8.self)
            let script = """
            Array.from(document.querySelectorAll('diffs-container')).some(container =>
                container.querySelector('[data-native-header]')?.dataset.nativeHeader === \(path) &&
                Array.from(container.shadowRoot?.querySelectorAll('[data-line]') ?? []).some(line => {
                    const rect = line.getBoundingClientRect();
                    return rect.height > 0 && rect.bottom > 0 && rect.top < innerHeight;
                }));
            """
            return (try? await web.evaluateJavaScript(script)) as? Bool == true
        }
        BackendNativeProbeEvents.emit("useful", scenario: "firstPatch")
        try await wait { !diff.loading && diff.files.count == 101 && diff.patches.count == 101 && diff.errors.isEmpty }
    }

    private func firstPatchProfile(_ command: String, in viewer: PRViewerWindowController) async throws {
        let model = viewer.model
        guard let diff = model.diffs else { throw Failure.missingView }
        if command == "cachedPatchProfile" {
            guard model.showsDiffs, diff.patches.count == 101 else { throw Failure.missingView }
            weak var previousWeb = webView(in: viewer.window?.contentView)
            guard previousWeb != nil else { throw Failure.missingView }
            model.showsDiffs = false
            try await wait { previousWeb?.window == nil }
        } else {
            guard !model.showsDiffs, diff.patches.isEmpty else { throw Failure.missingView }
        }
        let probe = BackendFirstPatchProbe(scenario: command)
        diff.firstPatchProbe = probe
        defer { diff.firstPatchProbe = nil }
        let selection = diff.selection
        let draft = diff.commentDraft
        probe.record("patchRendererOpen")
        model.showsDiffs = true
        try await wait { probe.visiblePath != nil }
        try await wait {
            !diff.loading && diff.files.count == 101 && diff.patches.count == 101
                && diff.errors.isEmpty && diff.renderErrors.isEmpty
        }
        guard diff.selectedPath == probe.visiblePath, diff.selection == selection, diff.commentDraft == draft else {
            throw Failure.patchStateMismatch
        }
    }

    private func dashboardDetail(_ command: String, controller: AppController) async throws {
        let dashboard = controller.dashboardModel
        guard let row = rows(in: controller).first(where: { $0.number == 1 }) else { throw Failure.missingView }
        if command == "dashboardCommentsExpanded" {
            dashboard.toggleCommentsExpansion(for: row.id)
            try await wait { dashboard.commentDetails(for: row.id).value?.comments.count == 1 }
        } else {
            if command == "actionsReexpanded" {
                guard dashboard.expandedChecksPullRequestIDs.contains(row.id) else { throw Failure.invalidCommand }
                dashboard.toggleChecksExpansion(for: row.id)
            }
            dashboard.toggleChecksExpansion(for: row.id)
            try await wait { dashboard.checkDetails(for: row.id).value?.workflowRuns.first { $0.id == 10 }?.jobs.count == 31 }
        }
    }

    private func disconnect(_ controller: AppController) async throws {
        guard let backend = connection else {
            BackendNativeProbeEvents.emit("useful", scenario: "disconnect", fields: ["route": "inProcess"])
            BackendNativeProbeEvents.emit("complete", scenario: "disconnect", fields: ["route": "inProcess"])
            return
        }
        let before = try await backend.probePeer()
        let checkpoint = try await backend.status().checkpoint
        guard let dashboard = BackendNativeProbeEvents.presentedDashboard else { throw Failure.recoveryMismatch }
        let cachedRows = rows(in: controller)
        BackendNativeProbeEvents.reconnect("reconnectDisconnecting")
        await backend.disconnect()
        BackendNativeProbeEvents.reconnect("reconnectDisconnected")
        let resumed = try await backend.status(after: checkpoint)
        BackendNativeProbeEvents.reconnect("reconnectStatusChecked")
        let after = try await backend.probePeer(reportReconnectCheck: true)
        guard resumed.delivery == .events([]), resumed.checkpoint == checkpoint,
              before.pid == after.pid, before.peer.incarnation == after.peer.incarnation,
              before.peer.connectionID != after.peer.connectionID, BackendNativeProbeEvents.presentedDashboard == dashboard
        else { throw Failure.recoveryMismatch }
        lastPeer = after.peer
        let fields: [String: any Sendable] = [
            "servicePID": after.pid, "incarnation": after.peer.incarnation.uuidString, "route": "resumed"
        ]
        BackendNativeProbeEvents.emit("useful", scenario: "disconnect", fields: fields)
        BackendNativeProbeEvents.emit("complete", scenario: "disconnect", fields: fields)

        // The historical markers measure the probe's status and peer checks. The dashboard
        // independently consumes the retained checkpoint and can finish on either side of them.
        try await wait { BackendNativeProbeEvents.hasResumedDashboard(on: after.peer, at: dashboard) }
        guard cachedRows.count == 100, rows(in: controller) == cachedRows,
              BackendNativeProbeEvents.presentedDashboard == dashboard else { throw Failure.recoveryMismatch }
        BackendNativeProbeEvents.finishReconnect(rows: cachedRows.count)
    }

    private func recover() async throws -> [String: any Sendable] {
        guard let backend = connection else { return ["route": "inProcess"] }
        guard let previous = lastPeer else { throw Failure.recoveryMismatch }
        var recovered: (pid: Int32, peer: BackendXPCPeer)?
        try await wait {
            guard let candidate = try? await backend.probePeer(), previous.incarnation != candidate.peer.incarnation,
                  BackendNativeProbeEvents.presentedDashboard?.incarnation == candidate.peer.incarnation else { return false }
            recovered = candidate
            return true
        }
        guard let peer = recovered else { throw Failure.recoveryMismatch }
        lastPeer = peer.peer
        return ["servicePID": peer.pid, "incarnation": peer.peer.incarnation.uuidString, "route": "refetched"]
    }

    private func peerFields() async throws -> [String: any Sendable] {
        guard let backend = connection else { return [:] }
        let peer = try await backend.probePeer()
        lastPeer = peer.peer
        return ["servicePID": peer.pid, "incarnation": peer.peer.incarnation.uuidString, "connectionID": peer.peer.connectionID.uuidString]
    }

    private func quit(_ controller: AppController) async {
        for viewer in Array(controller.prViewerWindows.values) { viewer.close() }
        if let connection { await connection.probeShutdown() }
        NSApp.terminate(nil)
    }

    private func rows(in controller: AppController) -> [PullRequestItem] {
        guard case .loaded(let sections) = controller.dashboardModel.contentState else { return [] }
        return sections.flatMap(\.pullRequests)
    }

    private func viewer(in controller: AppController) throws -> PRViewerWindowController {
        guard let viewer = controller.prViewerWindows.values.first else { throw Failure.missingView }
        return viewer
    }

    private func webView(in view: NSView?) -> WKWebView? {
        guard let view else { return nil }
        if let web = view as? WKWebView, !web.isHiddenOrHasHiddenAncestor { return web }
        return view.subviews.lazy.compactMap { self.webView(in: $0) }.first
    }

    private func wait(_ condition: () async -> Bool) async throws {
        let deadline = ContinuousClock.now + .seconds(12)
        while await !condition() {
            guard ContinuousClock.now < deadline else { throw Failure.viewTimedOut }
            try await Task.sleep(for: .milliseconds(2))
        }
    }

    private enum Failure: String, Error {
        case invalidInputs, invalidCommand, missingView, viewTimedOut, recoveryMismatch, patchStateMismatch
    }

    private final class Credentials: GitHubCredentialStore {
        private let session = Mutex<GitHubSession?>(.init(accessToken: "fixture-token", tokenType: "Bearer", username: "fixture"))
        func loadSession() throws -> GitHubSession? { session.withLock { $0 } }
        func saveSession(_ replacement: GitHubSession) throws { session.withLock { $0 = replacement } }
        func deleteSession() throws { session.withLock { $0 = nil } }
    }

    private struct LoginItems: StartAtLoginControlling {
        let registrationStatus: StartAtLoginRegistrationStatus = .disabled
        func setStartAtLoginEnabled(_: Bool) throws {}
        func openSystemSettingsLoginItems() {}
    }

    private struct ProbeUpdateInstaller: SoftwareUpdateInstalling {
        func install(_ update: SoftwareUpdate) async throws { throw Failure.invalidInputs }
    }

    private final class NotificationDelivery: LocalNotificationDelivering {
        func authorizationStatus() async -> LocalNotificationAuthorizationStatus { .authorized }
        func requestAuthorization() async throws -> LocalNotificationAuthorizationStatus { .authorized }
        func deliver(_ event: RepositoryNotificationEvent) async throws {
            BackendNativeProbeEvents.emit("notification", fields: [
                "trigger": event.trigger.rawValue, "pullRequestNumber": event.pullRequestNumber
            ])
        }
        func deliverPreview(_ event: RepositoryNotificationEvent) async throws { try await deliver(event) }
    }
}
#endif
