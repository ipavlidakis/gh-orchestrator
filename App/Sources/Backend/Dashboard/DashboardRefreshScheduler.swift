import Foundation
import GHOrchestratorCore
import Synchronization

/// Schedules collapsed reads for one dashboard and publishes only the current listing.
@MainActor
final class DashboardRefreshScheduler: DashboardRefreshDriving {
    enum ServiceConnection: Equatable {
        case connecting
        case reconnecting
        case incompatibleVersion

        var isWaiting: Bool { self != .incompatibleVersion }

        var title: String {
            switch self {
            case .connecting: "Connecting to the GitHub service"
            case .reconnecting: "Reconnecting to the GitHub service"
            case .incompatibleVersion: "Incompatible GitHub service"
            }
        }

        var guidance: String? {
            switch self {
            case .connecting: nil
            case .reconnecting: "Use Refresh to try again. If the service stays unavailable, quit and reopen GHOrchestrator."
            case .incompatibleVersion: "Quit and reopen GHOrchestrator."
            }
        }
    }

    enum Update {
        case serviceConnection(ServiceConnection?)
        case loading
        case loaded(DashboardRefreshResult, scope: PullRequestScope)
        case failed(String)
        case cancelled
    }

    let dataSource: any DashboardDataSource
    var onUpdate: (@MainActor (Update) -> Void)?

    private let sleeper: any DashboardSleepProviding
    private let isSessionAvailable: @MainActor () -> Bool
    private let sessionGeneration = Mutex(0)
    private let listingGeneration = Mutex(0)
    private var appliedSessionGeneration = 0
    private var appliedListingGeneration = 0
    private var appliedInterval: Int?
    private var request: AppSettings?
    private var authenticationState: GitHubAuthenticationState = .signedOut
    private var refreshTask: Task<Void, Never>?
    private var pollingTask: Task<Void, Never>?
    private var refreshAfterCurrentRead = false

    init(
        dataSource: any DashboardDataSource,
        sleeper: any DashboardSleepProviding,
        isSessionAvailable: @escaping @MainActor () -> Bool = { true }
    ) {
        self.dataSource = dataSource
        self.sleeper = sleeper
        self.isSessionAvailable = isSessionAvailable
    }

    deinit {
        pollingTask?.cancel()
        refreshTask?.cancel()
    }

    nonisolated func authenticationWillChange() {
        sessionGeneration.withLock { $0 += 1 }
    }

    nonisolated func settingsDidChange(from old: AppSettings, to new: AppSettings) {
        if ListingScope(old) != ListingScope(new) {
            listingGeneration.withLock { $0 += 1 }
        }
    }

    func applySettings(_ settings: AppSettings) {
        let generation = listingGeneration.withLock { $0 }
        let listingChanged = appliedListingGeneration != generation
        let intervalChanged = appliedInterval != settings.pollingIntervalSeconds
        request = settings
        guard listingChanged || intervalChanged else { return }
        if listingChanged {
            cancelRefresh()
            appliedListingGeneration = generation
        }
        appliedInterval = settings.pollingIntervalSeconds
        refresh()
        restartPolling()
    }

    func setAuthenticationState(
        _ state: GitHubAuthenticationState, settings: AppSettings, onChange: () -> Void
    ) {
        let generation = sessionGeneration.withLock { $0 }
        guard authenticationState != state || appliedSessionGeneration != generation else { return }
        cancelRefresh()
        authenticationState = state
        appliedSessionGeneration = generation
        appliedListingGeneration = listingGeneration.withLock { $0 }
        appliedInterval = settings.pollingIntervalSeconds
        request = settings
        onChange()
        refresh()
        restartPolling()
    }

    func refresh(settings: AppSettings, afterMutation: Bool = false) {
        request = settings
        refresh(afterMutation: afterMutation)
    }

    private func refresh(afterMutation: Bool = false) {
        guard case .authenticated = authenticationState, let request,
              isCurrent(session: appliedSessionGeneration, listing: appliedListingGeneration) else { return }
        guard refreshTask == nil else {
            // A read already underway may have started before the mutation was confirmed.
            refreshAfterCurrentRead = refreshAfterCurrentRead || afterMutation
            return
        }

        let session = appliedSessionGeneration
        let listing = appliedListingGeneration
        let filter = DashboardFilter(
            pullRequestScope: request.dashboardPullRequestScope,
            focusedRepositoryID: request.dashboardFocusedRepositoryID
        )
        onUpdate?(.loading)
        refreshTask = Task { [weak self, dataSource] in
            guard self?.isCurrent(session: session, listing: listing) == true else { return }
            let update: Update
            do {
                let result = try await dataSource.loadDashboard(for: request, filter: filter)
                update = .loaded(result, scope: filter.pullRequestScope)
            } catch is CancellationError {
                update = .cancelled
            } catch {
                update = .failed(error.localizedDescription)
            }
            guard let self, self.isCurrent(session: session, listing: listing) else { return }
            self.refreshTask = nil
            if self.refreshAfterCurrentRead {
                self.refreshAfterCurrentRead = false
                self.refresh()
                return
            }
            if case .failed(let message) = update, message.localizedCaseInsensitiveContains("rate limit") {
                self.pollingTask?.cancel()
                self.pollingTask = nil
            }
            self.onUpdate?(update)
        }
    }

    private func isCurrent(session: Int, listing: Int) -> Bool {
        !Task.isCancelled && isSessionAvailable()
            && sessionGeneration.withLock { $0 } == session
            && listingGeneration.withLock { $0 } == listing
    }

    private func cancelRefresh() {
        refreshTask?.cancel()
        refreshTask = nil
        refreshAfterCurrentRead = false
    }

    private func restartPolling() {
        pollingTask?.cancel()
        pollingTask = nil
        guard case .authenticated = authenticationState, let request else { return }

        pollingTask = Task { [weak self, sleeper] in
            while !Task.isCancelled {
                do {
                    try await sleeper.sleep(for: .seconds(request.pollingIntervalSeconds))
                } catch {
                    return
                }
                guard let self, !Task.isCancelled else { return }
                self.refresh()
            }
        }
    }

    private struct ListingScope: Equatable {
        let repositories: [ObservedRepository]
        let category: PullRequestScope
        let searchLimit: Int

        init(_ settings: AppSettings) {
            repositories = settings.observedRepositories
            category = settings.dashboardPullRequestScope
            searchLimit = settings.graphQLSearchResultLimit
        }
    }
}
