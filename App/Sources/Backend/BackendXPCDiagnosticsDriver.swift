import GHOrchestratorCore

/// Replays the helper's bounded diagnostics into the app's existing log and quota display.
@MainActor
final class BackendXPCDiagnosticsDriver {
    private let connection: XPCBackendConnection
    private let model: GitHubRequestLogModel
    private var updates: Task<Void, Never>?

    init(connection: XPCBackendConnection, model: GitHubRequestLogModel, authenticationState: GitHubAuthenticationState) {
        self.connection = connection
        self.model = model
        setAuthenticationState(authenticationState)
    }

    deinit { updates?.cancel() }

    func setAuthenticationState(_ state: GitHubAuthenticationState) {
        updates?.cancel()
        updates = nil
        guard case .authenticated = state else {
            model.discardAuthenticatedRecords()
            return
        }
        updates = Task { [weak self, connection] in
            let feed = await connection.makeSubscription(for: .diagnostics)
            while !Task.isCancelled {
                guard await self?.receiveOne(from: feed) == true else { break }
            }
            await feed.close()
        }
    }

    private func receiveOne(from feed: BackendXPCSubscriptionClient) async -> Bool {
        do {
            if case .changed = try await feed.synchronize(wait: true),
               let checkpoint = await feed.checkpoint,
               case .diagnostics(let diagnostics) = await feed.snapshot,
               !Task.isCancelled {
                model.mergeRemote(diagnostics.map(\.record), account: checkpoint.generation.account)
            }
        } catch {
            if case BackendXPCFailure.incompatibleVersion = error { return false }
            do { try await Task.sleep(for: .seconds(1)) }
            catch { return false }
        }
        return !Task.isCancelled
    }
}
