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
    private let authenticationRevision = Mutex(0)
    private let settingsChanges: BackendXPCSettingsChanges
    private let onSessionRejected: @MainActor () -> Void
    private var authentication: GitHubAuthenticationState = .signedOut
    private var appliedAuthenticationRevision = 0
    private var settings: AppSettings?
    private var dashboardScope: UUID?
    private var settingsTask: Task<Void, Never>?
    private var updates: Task<Void, Never>?
    private var recoveringConnection = false

    init(
        connection: XPCBackendConnection, projection: BackendXPCDashboardProjection, dataSource: any DashboardDataSource,
        settingsChanges: BackendXPCSettingsChanges, onSessionRejected: @escaping @MainActor () -> Void
    ) {
        self.connection = connection
        self.projection = projection
        self.dataSource = dataSource
        self.settingsChanges = settingsChanges
        self.onSessionRejected = onSessionRejected
    }

    deinit {
        settingsTask?.cancel()
        updates?.cancel()
    }

    nonisolated func authenticationWillChange() { authenticationRevision.withLock { $0 += 1 } }

    nonisolated func settingsDidChange(from old: AppSettings, to new: AppSettings) {
        settingsChanges.record(from: old, to: new)
    }

    func setAuthenticationState(_ state: GitHubAuthenticationState, settings: AppSettings, onChange: () -> Void) {
        let revision = authenticationRevision.withLock { $0 }
        guard state != authentication || revision != appliedAuthenticationRevision else { return }
        authentication = state
        appliedAuthenticationRevision = revision
        self.settings = nil
        dashboardScope = nil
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
        guard let change = settingsChanges.next(next, force: previous == nil) else { return }
        let scope = change.dashboardScope
        let revision = authenticationRevision.withLock { $0 }
        let previousSettingsTask = settingsTask
        settingsTask = Task { [weak self, connection, settingsChanges] in
            await previousSettingsTask?.value
            guard !Task.isCancelled, self?.authenticationRevision.withLock({ $0 }) == revision else { return }
            do {
                try await connection.configure(change)
                settingsChanges.acknowledge(change.id)
            } catch {
                if self?.isCurrent(revision, dashboardScope: scope) == true { self?.report(error) }
            }
        }
        guard dashboardScope != scope || updates == nil else { return }
        dashboardScope = scope
        recoveringConnection = false
        updates?.cancel()
        onUpdate?(.serviceConnection(.connecting))
        let setup = settingsTask
        updates = Task { [weak self, connection] in
            await setup?.value
            let feed = await connection.makeSubscription(for: .dashboard(next.category))
            while !Task.isCancelled {
                guard await self?.receiveOne(feed, revision: revision, dashboardScope: scope) == true else { break }
            }
            await feed.close()
        }
    }

    func refresh(settings: AppSettings, afterMutation: Bool) {
        applySettings(settings)
        guard case .authenticated = authentication, let dashboardScope else { return }
        let revision = authenticationRevision.withLock { $0 }
        let setup = settingsTask
        Task { [weak self, connection] in
            await setup?.value
            guard self?.isCurrent(revision, dashboardScope: dashboardScope) == true else { return }
            do {
                try await connection.refreshDashboard(BackendXPCConfiguration(settings).category, afterMutation: afterMutation)
            } catch {
                if self?.isCurrent(revision, dashboardScope: dashboardScope) == true { self?.report(error) }
            }
        }
    }

    private func receiveOne(_ feed: BackendXPCSubscriptionClient, revision: Int, dashboardScope: UUID) async -> Bool {
        guard isCurrent(revision, dashboardScope: dashboardScope) else { return false }
        do {
            let change = try await feed.synchronize(wait: true)
            guard isCurrent(revision, dashboardScope: dashboardScope) else { return false }
            recoveringConnection = false
            onUpdate?(.serviceConnection(nil))
#if BACKEND_NATIVE_PROBE
            if change == .kept { BackendNativeProbeEvents.dashboardConsumerReady(feed: ObjectIdentifier(feed)) }
#endif
            if case .changed = change,
               let checkpoint = await feed.checkpoint,
               case .dashboard(let snapshot) = await feed.snapshot,
               isCurrent(revision, dashboardScope: dashboardScope) {
                try await apply(snapshot, checkpoint: checkpoint, revision: revision, dashboardScope: dashboardScope)
            }
        } catch {
            guard isCurrent(revision, dashboardScope: dashboardScope) else { return false }
            report(error)
            if case BackendXPCFailure.disconnected = error, !recoveringConnection {
                recoveringConnection = true
                return true
            }
            if case BackendXPCFailure.incompatibleVersion = error { return false }
            do { try await Task.sleep(for: .seconds(1)) }
            catch { return false }
        }
        return isCurrent(revision, dashboardScope: dashboardScope)
    }

    private func apply(
        _ snapshot: BackendXPCDashboardSnapshot, checkpoint: BackendXPCCursor, revision: Int, dashboardScope: UUID
    ) async throws {
        guard let settings else { return }
        switch snapshot {
        case .loading: onUpdate?(.loading)
        case .stale(_, let error): report(error)
        case .throttled(_, let throttle): onUpdate?(.failed(BackendXPCFailure.throttled(throttle).localizedDescription))
        case .signedOut: report(BackendXPCFailure.signedOut)
        case .empty, .ready, .partial:
            await projection.replace(snapshot, generation: checkpoint.generation)
            let filter = DashboardFilter(
                pullRequestScope: settings.dashboardPullRequestScope, focusedRepositoryID: settings.dashboardFocusedRepositoryID
            )
            let result = try await dataSource.loadDashboard(for: settings, filter: filter)
            if isCurrent(revision, dashboardScope: dashboardScope) {
                onUpdate?(.loaded(result, scope: filter.pullRequestScope))
#if BACKEND_NATIVE_PROBE
                BackendNativeProbeEvents.dashboardApplied(checkpoint, rows: snapshot.rows.count)
#endif
            }
        }
    }

    private func isCurrent(_ revision: Int, dashboardScope: UUID) -> Bool {
        !Task.isCancelled && authenticationRevision.withLock { $0 } == revision && settingsChanges.isCurrentDashboard(dashboardScope)
    }

    private func report(_ error: any Error) {
        switch error {
        case BackendXPCFailure.signedOut, XPCSessionControlError.expired, XPCSessionControlError.rejected:
            onSessionRejected()
        case BackendXPCFailure.disconnected, XPCSessionControlError.unavailable:
            onUpdate?(.serviceConnection(.reconnecting))
        case BackendXPCFailure.incompatibleVersion:
            onUpdate?(.serviceConnection(.incompatibleVersion))
        case is CancellationError, BackendXPCFailure.cancelled:
            onUpdate?(.cancelled)
        default:
            onUpdate?(.failed(error.localizedDescription))
        }
    }
}
