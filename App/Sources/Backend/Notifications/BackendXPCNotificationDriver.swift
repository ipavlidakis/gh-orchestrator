import Foundation
import GHOrchestratorCore
import Synchronization

/// Delivers service occurrences while the app still owns native permissions and notification actions.
@MainActor
final class BackendXPCNotificationDriver: RepositoryNotificationDriving {
    private let connection: XPCBackendConnection
    private let settingsChanges: BackendXPCSettingsChanges
    private let onEvents: RepositoryNotificationPoller.EventHandler
    private let revision = Mutex(0)
    private var updates: Task<Void, Never>?

    init(
        connection: XPCBackendConnection, settingsChanges: BackendXPCSettingsChanges, authenticationState: GitHubAuthenticationState,
        onEvents: @escaping RepositoryNotificationPoller.EventHandler
    ) {
        self.connection = connection
        self.settingsChanges = settingsChanges
        self.onEvents = onEvents
        setAuthenticationState(authenticationState)
    }

    deinit { updates?.cancel() }

    // The dashboard settings observer records every transition for both XPC consumers.
    nonisolated func settingsDidChange(from old: AppSettings, to new: AppSettings) {}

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
            if case .changed(let occurrences) = try await feed.synchronize(wait: true), !occurrences.isEmpty,
               let checkpoint = await feed.checkpoint, !Task.isCancelled {
                let context = try await connection.requestContext()
                guard checkpoint.incarnation == context.incarnation, checkpoint.generation == context.generation,
                      let configurationID = context.configurationID, isCurrent(expected, configurationID: configurationID)
                else { return !Task.isCancelled }
                let events = occurrences.compactMap(\.event)
                if !events.isEmpty {
                    await onEvents(events) { [weak self] in
                        self?.isCurrent(expected, configurationID: configurationID) == true
                    }
                }
            }
        } catch {
            if case BackendXPCFailure.incompatibleVersion = error { return false }
            do { try await Task.sleep(for: .seconds(1)) }
            catch { return false }
        }
        return !Task.isCancelled
    }

    private func isCurrent(_ expected: Int, configurationID: UUID) -> Bool {
        !Task.isCancelled && revision.withLock { $0 } == expected && settingsChanges.isCurrent(configurationID)
    }
}
