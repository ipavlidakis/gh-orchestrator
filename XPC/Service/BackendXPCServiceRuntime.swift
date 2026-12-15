import Foundation
import GitHubCore

/// Composes the backend's shared client independently of physical connections.
struct BackendXPCServiceRuntime: BackendXPCFeatureRuntime {
    let client: GitHubClient
    private let dashboardListing: @Sendable (GitHubClient, DashboardListingRequest) async throws -> DashboardListing
    private let catalog: BackendXPCDashboardCatalog
    private let dashboard: BackendXPCDashboardService
    private let viewer: BackendXPCViewerService
    private let actions: BackendXPCActionsService
    private let settings: BackendXPCSettingsService
    private let notifications: BackendXPCNotificationSchedule

    init(
        incarnation: UUID = UUID(),
        transport: any GitHubHTTPTransport = URLSessionGitHubHTTPTransport(session: .shared),
        apiBaseURL: URL = URL(string: "https://api.github.com")!,
        graphQLURL: URL = URL(string: "https://api.github.com/graphql")!,
        now: @escaping @Sendable () -> Date = { Date() },
        metricsRecorder: (any GitHubRequestMetricsRecording)? = nil,
        dashboardListing: @escaping @Sendable (GitHubClient, DashboardListingRequest) async throws -> DashboardListing = {
            try await $0.loadDashboard($1)
        }
    ) {
        let client = GitHubClient(
            transport: transport, credentialSource: CredentialSource(), apiBaseURL: apiBaseURL, graphQLURL: graphQLURL,
            now: now, metricsRecorder: metricsRecorder, readPolicy: .standard
        )
        self.client = client
        self.dashboardListing = dashboardListing
        let catalog = BackendXPCDashboardCatalog(incarnation: incarnation)
        self.catalog = catalog
        let viewer = BackendXPCViewerService(
            backend: PullRequestBackend(client: client, pinsWindowSession: false), incarnation: incarnation
        )
        self.viewer = viewer
        let resolveDashboard: BackendXPCActionsService.ResolveDashboard = { reference, generation in
            try await catalog.resolve(reference, generation: generation)
        }
        dashboard = BackendXPCDashboardService(client: client, resolve: resolveDashboard)
        actions = BackendXPCActionsService(client: client, resolveDashboard: resolveDashboard) { reference, generation in
            try await viewer.resolveActionsRevision(reference, generation: generation)
        }
        settings = BackendXPCSettingsService(client: client)
        notifications = BackendXPCNotificationSchedule(dataSource: LiveRepositoryNotificationDataSource(client: client), now: now)
    }

    func read(_ operation: BackendXPCRead, generation: BackendXPCGeneration) async throws -> BackendXPCReadResult {
        switch operation {
        case .viewer(let request):
            return .viewer(try await viewer.read(request, generation: generation))
        case .dashboard(let request):
            return .dashboard(try await dashboard.read(request, generation: generation))
        case .actionsFeature(let request):
            return .actionsFeature(try await actions.read(request, generation: generation))
        case .settings(let request):
            return .settings(try await settings.read(request))
        case .repositories(after: nil):
            let repositories = try await client.listRepositories().map { repository in
                BackendXPCRepository(
                    owner: repository.owner, name: repository.name,
                    url: URL(string: "https://github.com")!.appending(path: repository.fullName)
                )
            }
            return .repositories(.init(items: repositories, next: nil))
        default:
            throw BackendXPCFailure.unavailable
        }
    }

    func write(_ operation: BackendXPCWrite, generation: BackendXPCGeneration) async throws -> BackendXPCWriteResult {
        throw BackendXPCFailure.unavailable
    }

    func write(_ operation: BackendXPCWrite, id: UUID, generation: BackendXPCGeneration) async throws -> BackendXPCWriteResult {
        switch operation {
        case .viewer(let request):
            return .viewer(try await viewer.write(request, id: id, generation: generation))
        case .dashboard(let request):
            guard id == request.commandID else { throw BackendXPCFailure.invalidMessage }
            return .dashboard(try await dashboard.write(request, generation: generation))
        case .actionsFeature(let request):
            guard id == request.commandID else { throw BackendXPCFailure.invalidMessage }
            return .actionsFeature(try await actions.write(request, generation: generation))
        default:
            throw BackendXPCFailure.unavailable
        }
    }

    func refresh(
        _ category: BackendXPCDashboardCategory, generation: BackendXPCGeneration
    ) async throws -> BackendXPCDashboardSnapshot {
        let listingCategory: DashboardListingRequest.Category = switch category {
        case .authored: .authored
        case .reviewRequested: .reviewRequested
        case .observed: .observedRepositories([])
        }
        return try await refresh(.init(category: listingCategory, pageSize: 10), category: category, generation: generation)
    }

    func retireAccount(_ account: UUID) async {
        await client.retireAuthenticatedSession(cacheIdentity: account)
        await catalog.retireAccount(account)
        await notifications.retireAccount(account)
        await viewer.retireAccount(account)
        await actions.retireAccount(account)
        await dashboard.retireAccount(account)
    }

    func retireConfiguration(_ generation: BackendXPCGeneration) async {
        await catalog.retireConfiguration(generation)
        await viewer.retireConfiguration(generation)
        await actions.retireConfiguration(generation)
        await dashboard.retireConfiguration(generation)
    }

    func refresh(
        _ configuration: BackendXPCConfiguration, generation: BackendXPCGeneration
    ) async throws -> BackendXPCDashboardSnapshot {
        try await refresh(configuration.dashboardRequest, category: configuration.category, generation: generation)
    }

    private func refresh(
        _ request: DashboardListingRequest, category: BackendXPCDashboardCategory, generation: BackendXPCGeneration
    ) async throws -> BackendXPCDashboardSnapshot {
        do {
            let listing = try await dashboardListing(client, request)
            return try await catalog.snapshot(listing, category: category, generation: generation)
        } catch let error as GitHubAPIClientError {
            throw BackendXPCGitHubFailure.shared(error) ?? .unavailable
        } catch PullRequestSnapshotServiceError.requestFailed(_, .some(let underlying)) {
            throw BackendXPCGitHubFailure.shared(underlying) ?? .unavailable
        }
    }

    func configureNotifications(_ change: BackendXPCConfigurationChange, generation: BackendXPCGeneration) async {
        await notifications.configure(change, generation: generation)
    }

    func pollNotifications(
        _ configuration: BackendXPCConfiguration, generation: BackendXPCGeneration
    ) async throws -> [BackendXPCNotification] {
        try await notifications.poll(configuration, generation: generation)
    }

    private struct CredentialSource: GitHubCredentialSource {
        func loadSession() throws -> GitHubSession? {
            try BackendXPCSessionContext.current?.loadSession()
        }

        func loadCredentialSnapshot() throws -> GitHubCredentialSnapshot? {
            try BackendXPCSessionContext.current?.snapshot()
        }
    }
}
