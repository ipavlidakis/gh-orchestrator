import Foundation
import GHOrchestratorCore
import Synchronization

@MainActor
final class RepositoryNotificationPoller: RepositoryNotificationDriving {
    typealias EventHandler = @MainActor ([RepositoryNotificationEvent], _ isCurrent: @MainActor () -> Bool) async -> Void

    private let dataSource: any RepositoryNotificationDataSource
    private let sleeper: any DashboardSleepProviding
    private let onEvents: EventHandler
    private let evaluator = RepositoryNotificationEventEvaluator()
    private let isSessionAvailable: @MainActor () -> Bool
    private let authenticationGeneration = Mutex(0)
    private let settingsChanges = Mutex(SettingsChanges())

    private var configuration: Configuration
    private var authenticationState: GitHubAuthenticationState
    private var baseline = RepositoryNotificationBaseline()
    private var pollingTask: Task<Void, Never>?
    private var refreshTask: Task<Void, Never>?
    private var refreshGeneration = 0
    private var appliedAuthenticationGeneration = 0
    private var appliedSettingsGeneration = 0

    var isRefreshing: Bool { refreshTask != nil }

    init(
        settings: AppSettings,
        dataSource: any RepositoryNotificationDataSource,
        sleeper: any DashboardSleepProviding,
        authenticationState: GitHubAuthenticationState,
        isSessionAvailable: @escaping @MainActor () -> Bool = { true },
        onEvents: @escaping EventHandler
    ) {
        self.configuration = Configuration(settings)
        self.dataSource = dataSource
        self.sleeper = sleeper
        self.onEvents = onEvents
        self.authenticationState = authenticationState
        self.isSessionAvailable = isSessionAvailable
        restartPolling()
    }

    deinit {
        pollingTask?.cancel()
        refreshTask?.cancel()
    }

    nonisolated func settingsDidChange(from old: AppSettings, to new: AppSettings) {
        let next = Configuration(new)
        guard Configuration(old) != next else { return }
        settingsChanges.withLock { changes in
            changes.generation += 1
            changes.pending.append(next)
        }
        Task { @MainActor [weak self] in
            self?.applySettingsChanges()
        }
    }

    nonisolated func authenticationWillChange() {
        authenticationGeneration.withLock { $0 += 1 }
    }

    func setAuthenticationState(_ authenticationState: GitHubAuthenticationState) {
        let generation = authenticationGeneration.withLock { $0 }
        guard self.authenticationState != authenticationState || appliedAuthenticationGeneration != generation else { return }
        self.authenticationState = authenticationState
        appliedAuthenticationGeneration = generation
        baseline = RepositoryNotificationBaseline()
        restartPolling()
    }

    private func applySettingsChanges() {
        let changes = settingsChanges.withLock { changes in
            let pending = changes
            changes.pending.removeAll()
            return pending
        }
        guard let latest = changes.pending.last else { return }
        // Apply every removal or filter change even if the scope was restored before this task ran.
        for configuration in changes.pending {
            baseline.retainScopes(in: configuration.subscriptions.map(\.settings))
        }
        configuration = latest
        appliedSettingsGeneration = changes.generation
        restartPolling()
    }

    private func restartPolling() {
        pollingTask?.cancel()
        pollingTask = nil
        refreshTask?.cancel()
        refreshTask = nil
        refreshGeneration += 1

        let configuration = configuration
        guard case .authenticated = authenticationState, !configuration.subscriptions.isEmpty else { return }
        refresh(configuration: configuration)
        pollingTask = Task { [weak self, sleeper] in
            while !Task.isCancelled {
                do {
                    try await sleeper.sleep(for: .seconds(configuration.interval))
                } catch {
                    return
                }

                guard let self, !Task.isCancelled else { return }
                self.refresh(configuration: configuration)
            }
        }
    }

    private func refresh(configuration: Configuration) {
        let generation = refreshGeneration
        guard !isRefreshing, isCurrent(generation: generation) else { return }
        refreshTask = Task { [weak self, dataSource, onEvents] in
            defer {
                if let self, self.refreshGeneration == generation { self.refreshTask = nil }
            }
            guard self?.isCurrent(generation: generation) == true,
                  let snapshots = try? await dataSource.load(configuration.subscriptions),
                  self?.isCurrent(generation: generation) == true,
                  let events = self?.evaluate(snapshots, configuration: configuration), !events.isEmpty else { return }
            await onEvents(events) { [weak self] in self?.isCurrent(generation: generation) == true }
        }
    }

    private func evaluate(
        _ snapshots: [RepositoryNotificationSnapshot], configuration: Configuration
    ) -> [RepositoryNotificationEvent] {
        let evaluation = evaluator.evaluate(
            previousBaseline: baseline, snapshots: snapshots, settings: configuration.subscriptions.map(\.settings)
        )
        baseline = evaluation.baseline
        return evaluation.events
    }

    private func isCurrent(generation: Int) -> Bool {
        !Task.isCancelled && refreshGeneration == generation && isSessionAvailable()
            && settingsChanges.withLock { $0.generation } == appliedSettingsGeneration
            && authenticationGeneration.withLock { $0 } == appliedAuthenticationGeneration
    }

    private struct SettingsChanges {
        var generation = 0
        var pending: [Configuration] = []
    }

    private struct Configuration: Equatable {
        let subscriptions: [RepositoryNotificationSubscription]
        let interval: Int

        init(_ settings: AppSettings) {
            subscriptions = RepositoryNotificationSubscription.enabled(in: settings)
            interval = settings.pollingIntervalSeconds
        }
    }
}
