import Foundation
import GHOrchestratorCore
import Synchronization

/// Delivers service occurrences while the app still owns native permissions and notification actions.
@MainActor
final class BackendXPCNotificationDriver: RepositoryNotificationDriving {
    private let connection: XPCBackendConnection
    private let onEvents: RepositoryNotificationPoller.EventHandler
    private let revision = Mutex(0)
    private var updates: Task<Void, Never>?

    init(
        connection: XPCBackendConnection, authenticationState: GitHubAuthenticationState,
        onEvents: @escaping RepositoryNotificationPoller.EventHandler
    ) {
        self.connection = connection
        self.onEvents = onEvents
        setAuthenticationState(authenticationState)
    }

    deinit { updates?.cancel() }

    nonisolated func settingsDidChange(from old: AppSettings, to new: AppSettings) {
        if RepositoryNotificationSubscription.enabled(in: old) != RepositoryNotificationSubscription.enabled(in: new) {
            revision.withLock { $0 += 1 }
        }
    }

    nonisolated func authenticationWillChange() { revision.withLock { $0 += 1 } }

    func setAuthenticationState(_ authenticationState: GitHubAuthenticationState) {
        updates?.cancel()
        updates = nil
        guard case .authenticated = authenticationState else { return }
        updates = Task { [weak self, connection] in
            let feed = await connection.makeSubscription(for: .notifications)
            while !Task.isCancelled {
                guard await self?.receiveOne(from: feed) == true else { break }
            }
            await feed.close()
        }
    }

    private func receiveOne(from feed: BackendXPCSubscriptionClient) async -> Bool {
        let expected = revision.withLock { $0 }
        do {
            if case .changed(let occurrences) = try await feed.synchronize(wait: true), isCurrent(expected) {
                let events = occurrences.compactMap(\.event)
                if !events.isEmpty { await onEvents(events) { [weak self] in self?.isCurrent(expected) == true } }
            }
        } catch {
            if case BackendXPCFailure.incompatibleVersion = error { return false }
            do { try await Task.sleep(for: .seconds(1)) }
            catch { return false }
        }
        return !Task.isCancelled
    }

    private func isCurrent(_ expected: Int) -> Bool {
        !Task.isCancelled && revision.withLock { $0 } == expected
    }
}
