import GitHubPublicReleases
import GitHubCoreModels
import AppKit
import Foundation
import GHOrchestratorCore
#if !RUST_ONLY_BACKEND
import GitHubCore
#endif
import Observation

@MainActor
@Observable
final class AppController {
#if RUST_ONLY_BACKEND
    private(set) var rustBackendHandle: UInt64?
#endif
    let settingsStore: SettingsStore
    let authController: any GitHubAuthControlling
    let dashboardModel: MenuBarDashboardModel
    let settingsModel: SettingsModel
    let requestLogModel: GitHubRequestLogModel
    private let notificationPoller: any RepositoryNotificationDriving
    private let backendDiagnostics: BackendXPCDiagnosticsDriver?
    let softwareUpdateModel: SoftwareUpdateModel
    private(set) var prViewerWindows: [GitHubCoreModels.PullRequestAddress: PRViewerWindowController] = [:]
    private let makePullRequestService: @MainActor (GitHubCoreModels.PullRequestAddress) -> any PullRequestDetailLoading
    private let dockIconVisibilityController: any DockIconVisibilityControlling
    private let applicationIconController: any ApplicationIconControlling
    private let startAtLoginController: any StartAtLoginControlling
    private let notificationDelivery: any LocalNotificationDelivering
    private let openURLAction: @MainActor (URL) -> Void
    private let notificationSettingsHandlerID: UUID
    private var isSettingsWindowVisible = false

#if RUST_ONLY_BACKEND
    convenience init(applicationIconController: any ApplicationIconControlling) {
        let store = LegacyOAuthCredentialStore(KeychainGitHubCredentialStore())
        let configuration: GitHubCoreModels.OAuthAppConfiguration?
        switch BundleGitHubOAuthConfigurationProvider().configurationResolution() {
        case .configured(let supplied):
            configuration = .init(
                clientID: supplied.clientID, scopes: supplied.scopes,
                deviceCodeURL: supplied.deviceCodeURL, accessTokenURL: supplied.accessTokenURL
            )
        case .notConfigured:
            configuration = nil
        }
        let host = RustFrontendBackendHost.forLaunch(credentials: AppGitHubCredentials(store: store), configuration: configuration)
        let requestLog = GitHubRequestLogModel()
        let auth = RustGitHubAuthController(host: host, configured: configuration != nil) {
            requestLog.discardAuthenticatedRecords()
        }
        let frontend = BackendXPCFrontend(connection: host.connection)
        self.init(
            settingsStore: SettingsStore(), authController: auth, requestLogModel: requestLog,
            dockIconVisibilityController: DockIconVisibilityController(), applicationIconController: applicationIconController,
            startAtLoginController: StartAtLoginController(),
            makePullRequestService: { frontend.viewerService(address: $0) },
            settingsService: frontend.settingsService(),
            dashboardDriver: frontend.dashboardDriver(onSessionRejected: auth.sessionWasRejected),
            diagnosticsConnection: host.connection,
            makeNotificationPoller: { delivery in
                BackendXPCNotificationDriver(
                    connection: frontend.connection, settingsChanges: frontend.settingsChanges,
                    authenticationState: auth.state,
                    onEvents: { events, isCurrent in await delivery.deliver(events) { isCurrent() && auth.isSessionAvailable } }
                )
            }
        )
        rustBackendHandle = RustFrontendBackendABI.register(host)
    }
#else
    convenience init(
        settingsStore: SettingsStore = SettingsStore(),
        backendSelection: BackendLaunchSelection = .inProcess,
        dashboardEngine: BackendXPCDashboardEngine = .swift,
        xpcConnectionFactory: (@MainActor (XPCSessionBroker) -> XPCBackendConnection)? = nil,
        dataSource: (any DashboardDataSource)? = nil,
        authController: (any GitHubAuthControlling)? = nil,
        sleeper: any DashboardSleepProviding = TaskSleepProvider(),
        requestLogModel: GitHubRequestLogModel? = nil,
        dockIconVisibilityController: any DockIconVisibilityControlling = DockIconVisibilityController(),
        applicationIconController: (any ApplicationIconControlling)? = nil,
        startAtLoginController: any StartAtLoginControlling = StartAtLoginController(),
        notificationDelivery: (any LocalNotificationDelivering)? = nil,
        softwareUpdateChecker: (any SoftwareUpdateChecking)? = nil,
        softwareUpdateInstaller: (any SoftwareUpdateInstalling)? = nil,
        startsAutomaticUpdateChecks: Bool = true,
        prDetailService: (any PullRequestDetailLoading)? = nil,
        gitHubTransport: any GitHubCoreModels.GitHubHTTPTransport = GitHubCoreModels.URLSessionGitHubHTTPTransport(session: .shared),
        credentialStore: any GitHubCredentialStore = KeychainGitHubCredentialStore(),
        gitHubConfiguration: any GitHubOAuthConfigurationProviding = BundleGitHubOAuthConfigurationProvider(),
        gitHubNow: @escaping @Sendable () -> Date = { Date() },
        openURL: @escaping @MainActor (URL) -> Void = { url in
            NSWorkspace.shared.open(url)
        }
    ) {
        let resolvedRequestLogModel = requestLogModel ?? GitHubRequestLogModel()
        let xpcSession: (broker: XPCSessionBroker, connection: XPCBackendConnection)?
        if backendSelection == .xpc || backendSelection.usesRustRuntime {
            let rust = backendSelection.usesRustRuntime
            let installedStore: any GitHubCredentialStore
#if RUST_BACKEND_RUNTIME
            if rust, let keychain = credentialStore as? KeychainGitHubCredentialStore {
                installedStore = LegacyOAuthCredentialStore(keychain)
            } else {
                installedStore = credentialStore
            }
#else
            installedStore = credentialStore
#endif
            let broker = XPCSessionBroker(
                credentials: AppGitHubCredentials(store: installedStore), dashboardEngine: dashboardEngine,
                usesRustGitHub: rust, now: gitHubNow
            )
            let connection = xpcConnectionFactory?(broker) ?? XPCBackendConnection(
                peer: XPCPeerIdentity(), broker: broker, requiring: rust ? [.rustGitHub] : []
            )
            xpcSession = (broker, connection)
        } else {
            xpcSession = nil
        }
        let xpcFrontend = xpcSession.map { BackendXPCFrontend(connection: $0.connection) }
        let backend = SwiftGitHubBackend(
            configuration: gitHubConfiguration.configurationResolution(),
            credentialStore: credentialStore,
            transport: gitHubTransport,
            now: gitHubNow,
            metricsRecorder: resolvedRequestLogModel,
            xpcSession: xpcSession,
            rustAuthorization: backendSelection.usesRustRuntime,
            onSessionChanged: xpcSession == nil
                ? resolvedRequestLogModel.discardRetiredSessionRecords : resolvedRequestLogModel.discardAuthenticatedRecords
        )
        let resolvedAuthController = authController ?? GitHubAuthController(backend: backend)
        let makePullRequestService: @MainActor (GitHubCoreModels.PullRequestAddress) -> any PullRequestDetailLoading = { address in
            if let prDetailService { return prDetailService }
            if let xpcFrontend { return xpcFrontend.viewerService(address: address) }
            return backend.makePullRequestService()
        }
        let settingsService: any (RepositoryListing & ActionsWorkflowListing & ActionsWorkflowJobListing & ActionsInsightsLoading)
        let dashboardDriver: any DashboardRefreshDriving
        if let xpcFrontend {
            settingsService = xpcFrontend.settingsService()
            dashboardDriver = xpcFrontend.dashboardDriver(onSessionRejected: backend.sessionWasRejected)
        } else {
            settingsService = backend.makeSettingsService()
            dashboardDriver = backend.makeDashboardRefreshScheduler(dataSource: dataSource, sleeper: sleeper)
        }
        self.init(
            settingsStore: settingsStore, authController: resolvedAuthController, requestLogModel: resolvedRequestLogModel,
            dockIconVisibilityController: dockIconVisibilityController,
            applicationIconController: applicationIconController ?? ApplicationIconController(),
            startAtLoginController: startAtLoginController, notificationDelivery: notificationDelivery,
            softwareUpdateChecker: softwareUpdateChecker, softwareUpdateInstaller: softwareUpdateInstaller,
            startsAutomaticUpdateChecks: startsAutomaticUpdateChecks,
            makePullRequestService: makePullRequestService, settingsService: settingsService, dashboardDriver: dashboardDriver,
            diagnosticsConnection: xpcSession?.connection,
            makeNotificationPoller: { delivery in
                let onEvents: RepositoryNotificationEventHandler = { [weak backend] events, isCurrent in
                    await delivery.deliver(events) { isCurrent() && backend?.isSessionAvailable == true }
                }
                if let xpcFrontend {
                    return BackendXPCNotificationDriver(
                        connection: xpcFrontend.connection, settingsChanges: xpcFrontend.settingsChanges,
                        authenticationState: resolvedAuthController.state, onEvents: onEvents
                    )
                }
                return backend.makeNotificationPoller(
                    settings: settingsStore.settings, sleeper: sleeper,
                    authenticationState: resolvedAuthController.state, onEvents: onEvents
                )
            },
            openURL: openURL
        )
    }
#endif

    private init(
        settingsStore: SettingsStore, authController: any GitHubAuthControlling, requestLogModel: GitHubRequestLogModel,
        dockIconVisibilityController: any DockIconVisibilityControlling, applicationIconController: any ApplicationIconControlling,
        startAtLoginController: any StartAtLoginControlling,
        notificationDelivery: (any LocalNotificationDelivering)? = nil,
        softwareUpdateChecker: (any SoftwareUpdateChecking)? = nil,
        softwareUpdateInstaller: (any SoftwareUpdateInstalling)? = nil,
        startsAutomaticUpdateChecks: Bool = true,
        makePullRequestService: @escaping @MainActor (GitHubCoreModels.PullRequestAddress) -> any PullRequestDetailLoading,
        settingsService: any (RepositoryListing & ActionsWorkflowListing & ActionsWorkflowJobListing & ActionsInsightsLoading),
        dashboardDriver: any DashboardRefreshDriving, diagnosticsConnection: XPCBackendConnection?,
        makeNotificationPoller: (any LocalNotificationDelivering) -> any RepositoryNotificationDriving,
        openURL: @escaping @MainActor (URL) -> Void = { NSWorkspace.shared.open($0) }
    ) {
        let resolvedAuthController = authController
        let resolvedRequestLogModel = requestLogModel
        let appControllerBox = WeakObjectBox<AppController>()
        let resolvedNotificationDelivery = notificationDelivery ?? UserNotificationCenterDelivery(
            responseRouter: NotificationResponseRouter { url in
                appControllerBox.value?.openURL(url)
            }
        )

        self.settingsStore = settingsStore
        self.requestLogModel = resolvedRequestLogModel
        self.dockIconVisibilityController = dockIconVisibilityController
        self.applicationIconController = applicationIconController
        self.startAtLoginController = startAtLoginController
        self.notificationDelivery = resolvedNotificationDelivery
        self.openURLAction = openURL

        self.makePullRequestService = makePullRequestService
        let resolvedSoftwareUpdateChecker = softwareUpdateChecker ?? ReleaseUpdateChecker(
            client: GitHubPublicReleaseClient(metricsRecorder: requestLogModel),
            repository: GitHubRepository(owner: AppMetadata.releaseRepositoryOwner, name: AppMetadata.releaseRepositoryName)!
        )
        let resolvedSoftwareUpdateInstaller = softwareUpdateInstaller ?? DMGSoftwareUpdateInstaller()

        self.authController = resolvedAuthController
        backendDiagnostics = diagnosticsConnection.map {
            BackendXPCDiagnosticsDriver(
                connection: $0, model: resolvedRequestLogModel, authenticationState: resolvedAuthController.state
            )
        }
        self.dashboardModel = MenuBarDashboardModel(
            settingsStore: settingsStore,
            refreshScheduler: dashboardDriver,
            authenticationState: resolvedAuthController.state
        )
        self.softwareUpdateModel = SoftwareUpdateModel(
            store: settingsStore,
            checker: resolvedSoftwareUpdateChecker,
            installer: resolvedSoftwareUpdateInstaller
        )

        let settingsModelBox = WeakObjectBox<SettingsModel>()
#if DEBUG
        let notificationPreviewAction: (@MainActor (RepositoryNotificationEvent) async throws -> Void)? = { [resolvedNotificationDelivery] event in
            try await resolvedNotificationDelivery.deliverPreview(event)
        }
#else
        let notificationPreviewAction: (@MainActor (RepositoryNotificationEvent) async throws -> Void)? = nil
#endif
        var resolvedSettingsModel: SettingsModel!
        resolvedSettingsModel = SettingsModel(
            store: settingsStore,
            authenticationState: resolvedAuthController.state,
            startAtLoginRegistrationStatus: startAtLoginController.registrationStatus,
            manualRefreshAction: { [dashboardModel] in
                dashboardModel.refresh()
            },
            signInAction: { [resolvedAuthController] in
                resolvedAuthController.startSignIn()
            },
            signOutAction: { [resolvedAuthController] in
                resolvedAuthController.signOut()
            },
            requestNotificationAuthorizationAction: { [resolvedNotificationDelivery, settingsModelBox] in
                Task { @MainActor in
                    do {
                        settingsModelBox.value?.notificationAuthorizationStatus = try await resolvedNotificationDelivery.requestAuthorization()
                    } catch {
                        settingsModelBox.value?.notificationAuthorizationStatus = await resolvedNotificationDelivery.authorizationStatus()
                    }
                }
            },
            openLoginItemsSettingsAction: { [startAtLoginController] in
                startAtLoginController.openSystemSettingsLoginItems()
            },
            workflowListService: settingsService,
            workflowJobListService: settingsService,
            actionsInsightsService: settingsService,
            repositoryListService: settingsService,
            repositorySuggestions: { [dashboardModel] in dashboardModel.availableRepositories },
            sendNotificationPreviewAction: notificationPreviewAction
        )
        settingsModelBox.value = resolvedSettingsModel
        self.settingsModel = resolvedSettingsModel
        let notificationPoller = makeNotificationPoller(resolvedNotificationDelivery)
        self.notificationPoller = notificationPoller
        self.notificationSettingsHandlerID = settingsStore.addSettingsChangeHandler { [weak notificationPoller] old, new in
            notificationPoller?.settingsDidChange(from: old, to: new)
        }
        appControllerBox.value = self

        observeAuthenticationState()
        observeDockIconPreference()
        observeStartAtLoginPreference()
        Task { @MainActor [weak self] in
            self?.applyDockIconPreference()
            self?.applyInitialStartAtLoginPreference()
        }
        Task { @MainActor [resolvedNotificationDelivery, resolvedSettingsModel] in
            resolvedSettingsModel?.notificationAuthorizationStatus = await resolvedNotificationDelivery.authorizationStatus()
        }
        if startsAutomaticUpdateChecks {
            let updateModel = softwareUpdateModel
            Task { @MainActor [updateModel] in
                updateModel.startAutomaticChecks()
            }
        }
    }

    deinit {
        settingsStore.removeSettingsChangeHandler(id: notificationSettingsHandlerID)
    }

    func setMenuVisible(_ isVisible: Bool) {
        dashboardModel.setMenuVisible(isVisible)
    }

    func setSettingsWindowVisible(_ isVisible: Bool) {
        guard isSettingsWindowVisible != isVisible else {
            return
        }

        isSettingsWindowVisible = isVisible
        applyDockIconPreference()
        if isVisible {
            refreshStartAtLoginStatus()
        }
    }

    func openURL(_ url: URL) {
        if settingsStore.settings.pullRequestOpenDestination == .inApp,
           let address = GitHubCoreModels.PullRequestAddress(url: url, host: "github.com") {
            let viewer: PRViewerWindowController
            if let existing = prViewerWindows[address] {
                viewer = existing
            } else {
                viewer = PRViewerWindowController(address: address, service: makePullRequestService(address),
                    openBrowser: { [weak self] url in self?.openInBrowser(url) },
                    openContentURL: { [weak self] url in self?.openURL(url) },
                    onClose: { [weak self] in
                        self?.prViewerWindows[address] = nil
                        self?.applyDockIconPreference()
                    })
                prViewerWindows[address] = viewer
            }
            applyDockIconPreference()
            viewer.present(url: url)
            return
        }
        openInBrowser(url)
    }

    func openInBrowser(_ url: URL) {
        openURLAction(url)
        Task { @MainActor [weak self] in
            self?.applyDockIconPreference()
        }
    }

    private func observeAuthenticationState() {
        let notificationPoller = notificationPoller
        let dashboardModel = dashboardModel
        withObservationTracking {
            _ = authController.state
        } onChange: { [weak self, weak notificationPoller, weak dashboardModel] in
            notificationPoller?.authenticationWillChange()
            dashboardModel?.authenticationWillChange()
            Task { @MainActor in
                guard let self else {
                    return
                }

                let state = self.authController.state
                for viewer in Array(self.prViewerWindows.values) { viewer.close() }
                self.settingsModel.authenticationState = state
                self.dashboardModel.setAuthenticationState(state)
                self.notificationPoller.setAuthenticationState(state)
                self.backendDiagnostics?.setAuthenticationState(state)
                self.observeAuthenticationState()
            }
        }
    }

    private func observeDockIconPreference() {
        withObservationTracking {
            _ = settingsStore.settings.hideDockIcon
        } onChange: { [weak self] in
            Task { @MainActor in
                guard let self else {
                    return
                }

                self.applyDockIconPreference()
                self.observeDockIconPreference()
            }
        }
    }

    private func observeStartAtLoginPreference() {
        withObservationTracking {
            _ = settingsStore.settings.startAtLogin
        } onChange: { [weak self] in
            Task { @MainActor in
                guard let self else {
                    return
                }

                self.applyStartAtLoginPreference()
                self.observeStartAtLoginPreference()
            }
        }
    }

    private func applyDockIconPreference() {
        let shouldHideDockIcon = settingsStore.settings.hideDockIcon && !isSettingsWindowVisible && prViewerWindows.isEmpty
        dockIconVisibilityController.apply(hideDockIcon: shouldHideDockIcon)

        guard !shouldHideDockIcon else {
            return
        }

        applicationIconController.applyCurrentSystemAppearance()
    }

    private func applyStartAtLoginPreference() {
        do {
            try startAtLoginController.setStartAtLoginEnabled(settingsStore.settings.startAtLogin)
            settingsModel.startAtLoginErrorMessage = nil
        } catch {
            settingsModel.startAtLoginErrorMessage = error.localizedDescription
        }

        refreshStartAtLoginStatus()
    }

    private func applyInitialStartAtLoginPreference() {
        refreshStartAtLoginStatus()

        guard settingsStore.settings.startAtLogin else {
            return
        }

        applyStartAtLoginPreference()
    }

    private func refreshStartAtLoginStatus() {
        let status = startAtLoginController.registrationStatus
        settingsModel.startAtLoginRegistrationStatus = status

        if (settingsStore.settings.startAtLogin && status == .enabled) ||
            (!settingsStore.settings.startAtLogin && status == .disabled) {
            settingsModel.startAtLoginErrorMessage = nil
        }
    }
}

private final class WeakObjectBox<Value: AnyObject> {
    weak var value: Value?
}
