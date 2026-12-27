import GHOrchestratorCore
import Synchronization

/// Deletes the OAuth session that earlier versions saved in the app's own Keychain item. It never reads that item.
/// One attempt per launch is enough, because the next launch tries again after a failure.
final class RetiredOAuthSession: Sendable {
    private let attempted = Mutex(false)
    private let delete: @Sendable () throws -> Void

    init(delete: @escaping @Sendable () throws -> Void = { try KeychainGitHubCredentialStore().deleteSession() }) {
        self.delete = delete
    }

    /// Call after a GitHub CLI session is current. A failure or a slow Keychain does not affect that session.
    @discardableResult
    func remove() -> Task<Void, Never>? {
        let first = attempted.withLock { attempted in
            defer { attempted = true }
            return !attempted
        }
        guard first else { return nil }
        return Task.detached(priority: .utility) { [delete] in try? delete() }
    }
}
