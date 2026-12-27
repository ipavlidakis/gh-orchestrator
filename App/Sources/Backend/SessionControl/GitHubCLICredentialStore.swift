import struct GHOrchestratorCore.GitHubSession
import protocol GHOrchestratorCore.GitHubCredentialStore
import Synchronization

/// Holds the session that GitHub CLI supplied, in memory only. Nothing here reads a saved session.
final class GitHubCLICredentialStore: GitHubCredentialStore {
    private let session = Mutex<GitHubSession?>(nil)

    /// True until GitHub CLI supplies a session, and again after that session ends.
    var needsToken: Bool { session.withLock { $0 == nil } }

    func loadSession() -> GitHubSession? { session.withLock { $0 } }
    func saveSession(_ session: GitHubSession) { self.session.withLock { $0 = session } }
    func deleteSession() { session.withLock { $0 = nil } }
}
