import AppKit
import Combine
import Foundation
import GHOrchestratorCore
import Observation

enum SoftwareUpdateState: Equatable {
    case idle
    case checking
    case upToDate(version: String)
    case updateAvailable(SoftwareUpdate)
    case installing(SoftwareUpdate)
    case failed(String)
}

@MainActor
@Observable
final class SoftwareUpdateModel {
    static let automaticCheckInterval: Duration = .seconds(24 * 60 * 60)
    private static let startupDelay: Duration = .seconds(5)
    private static let automaticCheckFreshness: TimeInterval = 5 * 60
    private static let automaticRetryDelay: Duration = .seconds(60)

    private let store: SettingsStore
    private let checker: any SoftwareUpdateChecking
    private let installer: any SoftwareUpdateInstalling
    private let sleeper: any DashboardSleepProviding
    private let currentVersionProvider: () -> String
    private let wakeNotificationCenter: NotificationCenter
    private let now: () -> Date

    @ObservationIgnored
    private var automaticCheckTask: Task<Void, Never>?

    @ObservationIgnored
    private var wakeObserver: AnyCancellable?

    @ObservationIgnored
    private var automaticRetryTask: Task<Void, Never>?

    @ObservationIgnored
    private var checkTask: Task<Void, Never>?

    @ObservationIgnored
    private var manualCheckRequested = false

    @ObservationIgnored
    private var lastAttemptAt: Date?

    @ObservationIgnored
    private var installTask: Task<Void, Never>?

    var state: SoftwareUpdateState = .idle
    var lastCheckedAt: Date?

    var automaticallyCheckForUpdates: Bool {
        didSet {
            syncAutomaticallyCheckForUpdates()
            if !automaticallyCheckForUpdates {
                cancelAutomaticRetry()
            }
        }
    }

    init(
        store: SettingsStore,
        checker: any SoftwareUpdateChecking,
        installer: any SoftwareUpdateInstalling,
        sleeper: any DashboardSleepProviding = TaskSleepProvider(),
        currentVersionProvider: @escaping () -> String = { AppMetadata.currentVersion },
        wakeNotificationCenter: NotificationCenter = NSWorkspace.shared.notificationCenter,
        now: @escaping () -> Date = { Date() }
    ) {
        self.store = store
        self.checker = checker
        self.installer = installer
        self.sleeper = sleeper
        self.currentVersionProvider = currentVersionProvider
        self.wakeNotificationCenter = wakeNotificationCenter
        self.now = now
        self.automaticallyCheckForUpdates = store.settings.automaticallyCheckForUpdates
    }

    deinit {
        automaticCheckTask?.cancel()
        automaticRetryTask?.cancel()
        checkTask?.cancel()
        installTask?.cancel()
    }

    var currentVersion: String {
        currentVersionProvider()
    }

    var canCheckForUpdates: Bool {
        switch state {
        case .checking, .installing:
            return false
        case .idle, .upToDate, .updateAvailable, .failed:
            return true
        }
    }

    var canInstallUpdate: Bool {
        guard installTask == nil else {
            return false
        }

        if case .updateAvailable = state {
            return true
        }

        return false
    }

    var availableUpdate: SoftwareUpdate? {
        if case .updateAvailable(let update) = state {
            return update
        }

        if case .installing(let update) = state {
            return update
        }

        return nil
    }

    var statusDescription: String {
        switch state {
        case .idle:
            return "Current version \(currentVersion)"
        case .checking:
            return "Checking for updates"
        case .upToDate(let version):
            return "Version \(version) is current"
        case .updateAvailable(let update):
            return "Version \(update.version) is available"
        case .installing(let update):
            return "Installing version \(update.version)"
        case .failed(let message):
            return "Update check failed: \(message)"
        }
    }

    var checkButtonTitle: String {
        if case .checking = state {
            return "Checking..."
        }

        return "Check Now"
    }

    var installButtonTitle: String {
        if case .installing = state {
            return "Installing..."
        }

        return "Install Update"
    }

    func startAutomaticChecks() {
        guard automaticCheckTask == nil else {
            return
        }

        wakeObserver = wakeNotificationCenter.publisher(for: NSWorkspace.didWakeNotification)
            .receive(on: DispatchQueue.main)
            .sink { [weak self] _ in
                MainActor.assumeIsolated {
                    self?.checkAutomatically()
                }
            }

        automaticCheckTask = Task { @MainActor [weak self, sleeper] in
            do {
                try await sleeper.sleep(for: Self.startupDelay)
                while !Task.isCancelled {
                    self?.checkAutomatically()
                    try await sleeper.sleep(for: Self.automaticCheckInterval)
                }
            } catch {
                return
            }
        }
    }

    func stopAutomaticChecks() {
        automaticCheckTask?.cancel()
        automaticCheckTask = nil
        wakeObserver = nil
        cancelAutomaticRetry()
    }

    func requestCheckForUpdates() {
        _ = beginCheck(.manual)
    }

    func checkForUpdatesNow() async {
        await beginCheck(.manual)?.value
    }

    private func checkAutomatically() {
        guard automaticCheckTask != nil, automaticallyCheckForUpdates, automaticRetryTask == nil else { return }
        if let lastAttemptAt,
           (0..<Self.automaticCheckFreshness).contains(now().timeIntervalSince(lastAttemptAt)) {
            return
        }
        _ = beginCheck(.automatic)
    }

    private func beginCheck(_ trigger: CheckTrigger) -> Task<Void, Never>? {
        if let checkTask {
            if trigger == .manual { manualCheckRequested = true }
            return checkTask
        }
        guard canCheckForUpdates, installTask == nil, !Task.isCancelled else { return nil }
        if trigger == .manual { cancelAutomaticRetry() }

        manualCheckRequested = trigger == .manual
        let previousState = state
        state = .checking
        let task = Task<Void, Never> { @MainActor [weak self] in
            await self?.performCheck(trigger, previousState: previousState)
        }
        checkTask = task
        return task
    }

    private func performCheck(_ trigger: CheckTrigger, previousState: SoftwareUpdateState) async {
        defer { checkTask = nil }

        do {
            let result = try await checker.checkForUpdates(currentVersion: currentVersion)
            try Task.checkCancellation()
            let checkedAt = now()
            lastAttemptAt = checkedAt
            lastCheckedAt = checkedAt

            switch result {
            case .upToDate(let version):
                state = .upToDate(version: version)
            case .updateAvailable(let update):
                state = .updateAvailable(update)
            }
        } catch is CancellationError {
            state = previousState
        } catch {
            lastAttemptAt = now()
            if !manualCheckRequested, case .updateAvailable = previousState {
                state = previousState
            } else {
                state = .failed(error.localizedDescription)
            }
            if trigger == .automatic, !manualCheckRequested, shouldRetry(error) {
                scheduleAutomaticRetry()
            }
        }
    }

    private func scheduleAutomaticRetry() {
        guard automaticCheckTask != nil, automaticallyCheckForUpdates else { return }
        automaticRetryTask = Task { @MainActor [weak self, sleeper] in
            do {
                try await sleeper.sleep(for: Self.automaticRetryDelay)
                try Task.checkCancellation()
            } catch {
                if !Task.isCancelled { self?.automaticRetryTask = nil }
                return
            }
            self?.automaticRetryTask = nil
            _ = self?.beginCheck(.automaticRetry)
        }
    }

    private func cancelAutomaticRetry() {
        automaticRetryTask?.cancel()
        automaticRetryTask = nil
    }

    private func shouldRetry(_ error: any Error) -> Bool {
        switch error as? SoftwareUpdateCheckError {
        case .transportFailed:
            return true
        case .requestFailed(let statusCode, _):
            return (500..<600).contains(statusCode)
        default:
            return false
        }
    }

    func requestInstallUpdate() {
        guard canInstallUpdate, installTask == nil else {
            return
        }

        installTask = Task { @MainActor [weak self] in
            await self?.installAvailableUpdateNow()
        }
    }

    func installAvailableUpdateNow() async {
        guard case .updateAvailable(let update) = state else {
            return
        }

        state = .installing(update)

        do {
            try await installer.install(update)
            state = .upToDate(version: update.version)
        } catch {
            state = .failed(error.localizedDescription)
        }

        installTask = nil
    }

    private func syncAutomaticallyCheckForUpdates() {
        guard store.settings.automaticallyCheckForUpdates != automaticallyCheckForUpdates else {
            return
        }

        store.settings.automaticallyCheckForUpdates = automaticallyCheckForUpdates
    }

    private enum CheckTrigger {
        case manual
        case automatic
        case automaticRetry
    }
}
