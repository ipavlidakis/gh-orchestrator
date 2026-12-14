import Foundation
import GHOrchestratorCore
import Synchronization

/// Applies dashboard snapshots from the helper. All GitHub polling stays in the service.
@MainActor
final class BackendXPCDashboardDriver: DashboardRefreshDriving {
    let dataSource: any DashboardDataSource
    var onUpdate: (@MainActor (DashboardRefreshScheduler.Update) -> Void)?

    private let connection: XPCBackendConnection
    private let projection: BackendXPCDashboardProjection
    private let revisions = Mutex(0)
    private let onSessionRejected: @MainActor () -> Void
    private var authentication: GitHubAuthenticationState = .signedOut
    private var settings: AppSettings?
    private var settingsTask: Task<Void, Never>?
    private var updates: Task<Void, Never>?
    private var recoveringConnection = false

    init(
        connection: XPCBackendConnection, projection: BackendXPCDashboardProjection, dataSource: any DashboardDataSource,
        onSessionRejected: @escaping @MainActor () -> Void
    ) {
        self.connection = connection
        self.projection = projection
        self.dataSource = dataSource
        self.onSessionRejected = onSessionRejected
    }

    deinit {
        settingsTask?.cancel()
        updates?.cancel()
    }

    nonisolated func authenticationWillChange() { revisions.withLock { $0 += 1 } }

    nonisolated func settingsDidChange(from old: AppSettings, to new: AppSettings) {
        if BackendXPCConfiguration(old) != BackendXPCConfiguration(new) { revisions.withLock { $0 += 1 } }
    }

    func setAuthenticationState(_ state: GitHubAuthenticationState, settings: AppSettings, onChange: () -> Void) {
        guard state != authentication else { return }
        authentication = state
        self.settings = nil
        settingsTask?.cancel()
        settingsTask = nil
        updates?.cancel()
        updates = nil
        onChange()
        applySettings(settings)
    }

    func applySettings(_ settings: AppSettings) {
        let previous = self.settings
        self.settings = settings
        guard case .authenticated = authentication else { return }
        let next = BackendXPCConfiguration(settings)
        guard previous.map(BackendXPCConfiguration.init) != next else { return }
        recoveringConnection = false
        let previousSettingsTask = settingsTask
        let revision = revisions.withLock { $0 }
        updates?.cancel()
        settingsTask = Task { [weak self, connection] in
            await previousSettingsTask?.value
            guard !Task.isCancelled else { return }
            do {
                try await connection.configure(next)
            } catch {
                if self?.isCurrent(revision) == true { self?.report(error) }
            }
        }
        let setup = settingsTask
        updates = Task { [weak self, connection] in
            await setup?.value
            let feed = await connection.makeSubscription(for: .dashboard(next.category))
            while !Task.isCancelled {
                guard await self?.receiveOne(feed, revision: revision) == true else { break }
            }
            await feed.close()
        }
    }

    func refresh(settings: AppSettings, afterMutation: Bool) {
        applySettings(settings)
        guard case .authenticated = authentication else { return }
        let revision = revisions.withLock { $0 }
        let setup = settingsTask
        Task { [weak self, connection] in
            await setup?.value
            guard self?.isCurrent(revision) == true else { return }
            do {
                try await connection.refreshDashboard(BackendXPCConfiguration(settings).category, afterMutation: afterMutation)
            } catch {
                if self?.isCurrent(revision) == true { self?.report(error) }
            }
        }
    }

    private func receiveOne(_ feed: BackendXPCSubscriptionClient, revision: Int) async -> Bool {
        guard isCurrent(revision) else { return false }
        do {
            let change = try await feed.synchronize(wait: true)
            recoveringConnection = false
            if case .changed = change,
               let checkpoint = await feed.checkpoint,
               case .dashboard(let snapshot) = await feed.snapshot,
               isCurrent(revision) {
                try await apply(snapshot, generation: checkpoint.generation, revision: revision)
            }
        } catch {
            guard isCurrent(revision) else { return false }
            if case BackendXPCFailure.disconnected = error, !recoveringConnection {
                recoveringConnection = true
                return true
            }
            report(error)
            if case BackendXPCFailure.incompatibleVersion = error { return false }
            do { try await Task.sleep(for: .seconds(1)) }
            catch { return false }
        }
        return isCurrent(revision)
    }

    private func apply(_ snapshot: BackendXPCDashboardSnapshot, generation: BackendXPCGeneration, revision: Int) async throws {
        guard let settings else { return }
        switch snapshot {
        case .loading: onUpdate?(.loading)
        case .stale(_, let error): report(error)
        case .throttled(_, let throttle): onUpdate?(.failed(BackendXPCFailure.throttled(throttle).localizedDescription))
        case .signedOut: report(BackendXPCFailure.signedOut)
        case .empty, .ready, .partial:
            await projection.replace(snapshot, generation: generation)
            let filter = DashboardFilter(
                pullRequestScope: settings.dashboardPullRequestScope, focusedRepositoryID: settings.dashboardFocusedRepositoryID
            )
            let result = try await dataSource.loadDashboard(for: settings, filter: filter)
            if isCurrent(revision) { onUpdate?(.loaded(result, scope: filter.pullRequestScope)) }
        }
    }

    private func isCurrent(_ revision: Int) -> Bool {
        !Task.isCancelled && revisions.withLock { $0 } == revision
    }

    private func report(_ error: any Error) {
        switch error {
        case BackendXPCFailure.signedOut, XPCSessionControlError.expired, XPCSessionControlError.rejected:
            onSessionRejected()
        case is CancellationError, BackendXPCFailure.cancelled:
            onUpdate?(.cancelled)
        default:
            onUpdate?(.failed(error.localizedDescription))
        }
    }
}
