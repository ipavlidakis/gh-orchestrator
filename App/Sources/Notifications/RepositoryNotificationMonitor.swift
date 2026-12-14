import Foundation
import GHOrchestratorCore
import Synchronization

@MainActor
final class RepositoryNotificationMonitor {
    private let settingsStore: SettingsStore
    private let dataSource: any RepositoryNotificationDataSource
    private let sleeper: any DashboardSleepProviding
    private let delivery: any LocalNotificationDelivering
    private let evaluator = RepositoryNotificationEventEvaluator()
    private let currentAuthenticationState: (@MainActor () -> GitHubAuthenticationState)?
    private let authenticationGeneration = Mutex(0)
    private let settingsChanges = Mutex(SettingsChanges())

    private var authenticationState: GitHubAuthenticationState
    private var baseline = RepositoryNotificationBaseline()
    private var pollingTask: Task<Void, Never>?
    private var refreshTask: Task<Void, Never>?
    private var refreshGeneration = 0
    private var appliedAuthenticationGeneration = 0
    private var appliedSettingsGeneration = 0
    private var settingsChangeHandlerID: UUID?

    init(
        settingsStore: SettingsStore,
        dataSource: any RepositoryNotificationDataSource,
        sleeper: any DashboardSleepProviding,
        delivery: any LocalNotificationDelivering,
        authenticationState: GitHubAuthenticationState = .signedOut,
        currentAuthenticationState: (@MainActor () -> GitHubAuthenticationState)? = nil
    ) {
        self.settingsStore = settingsStore
        self.dataSource = dataSource
        self.sleeper = sleeper
        self.delivery = delivery
        self.authenticationState = authenticationState
        self.currentAuthenticationState = currentAuthenticationState

        self.settingsChangeHandlerID = settingsStore.addSettingsChangeHandler { [weak self] oldSettings, newSettings in
            guard let self else { return }
            let old = Configuration(oldSettings)
            let new = Configuration(newSettings)
            guard old != new else { return }
            self.settingsChanges.withLock { changes in
                changes.generation += 1
                changes.pending.append(new)
            }
            Task { @MainActor [weak self] in
                self?.applySettingsChanges()
            }
        }

        restartPolling()
    }

    deinit {
        pollingTask?.cancel()
        refreshTask?.cancel()

        if let settingsChangeHandlerID {
            settingsStore.removeSettingsChangeHandler(id: settingsChangeHandlerID)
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
        guard !changes.pending.isEmpty else { return }
        for configuration in changes.pending {
            baseline.retainScopes(in: configuration.subscriptions.map(\.settings))
        }
        appliedSettingsGeneration = changes.generation
        restartPolling()
    }

    private func restartPolling() {
        pollingTask?.cancel()
        pollingTask = nil
        refreshTask?.cancel()
        refreshTask = nil
        refreshGeneration += 1

        let configuration = Configuration(settingsStore.settings)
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
        guard refreshTask == nil,
              settingsChanges.withLock({ $0.generation }) == appliedSettingsGeneration,
              authenticationGeneration.withLock({ $0 }) == appliedAuthenticationGeneration else { return }
        let generation = refreshGeneration
        let settingsVersion = appliedSettingsGeneration
        let authenticationVersion = appliedAuthenticationGeneration
        let account = authenticationState
        refreshTask = Task { [weak self, dataSource] in
            defer { self?.finishRefresh(generation: generation) }
            guard !Task.isCancelled,
                  self?.settingsChanges.withLock({ $0.generation }) == settingsVersion,
                  self?.authenticationGeneration.withLock({ $0 }) == authenticationVersion else { return }
            guard let snapshots = try? await dataSource.load(configuration.subscriptions) else { return }
            await self?.apply(
                snapshots, configuration: configuration,
                generation: generation, settingsVersion: settingsVersion,
                authenticationVersion: authenticationVersion, account: account
            )
        }
    }

    private func finishRefresh(generation: Int) {
        if generation == refreshGeneration { refreshTask = nil }
    }

    private func apply(
        _ snapshots: [RepositoryNotificationSnapshot],
        configuration: Configuration,
        generation: Int,
        settingsVersion: Int,
        authenticationVersion: Int,
        account: GitHubAuthenticationState
    ) async {
        func isCurrent() -> Bool {
            !Task.isCancelled && refreshGeneration == generation &&
                settingsChanges.withLock { $0.generation == settingsVersion } &&
                authenticationGeneration.withLock { $0 == authenticationVersion } &&
                (currentAuthenticationState?() ?? authenticationState) == account
        }

        guard isCurrent() else { return }
        let evaluation = evaluator.evaluate(
            previousBaseline: baseline, snapshots: snapshots, settings: configuration.subscriptions.map(\.settings)
        )
        baseline = evaluation.baseline

        guard !evaluation.events.isEmpty else { return }
        let authorization = await delivery.authorizationStatus()
        guard authorization.allowsDelivery, isCurrent() else { return }
        for event in evaluation.events {
            guard isCurrent() else { return }
            try? await delivery.deliver(event)
        }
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
