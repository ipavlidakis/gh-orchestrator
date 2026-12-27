import Foundation
import struct GHOrchestratorCore.GitHubSession
import Synchronization

/// Loads either the saved OAuth session or the GitHub CLI session, according to the user's stored choice.
/// It never substitutes one for the other. The CLI session exists only in memory, and the OAuth session
/// stays in its own store while the CLI is selected.
final class GitHubCLICredentialStore: AppProvisionalOAuthCredentialStore {
    static let sourceKey = "GitHubCredentialSource"
    private static let gitHubCLI = "gitHubCLI"

    private let oauth: any AppProvisionalOAuthCredentialStore
    // UserDefaults is thread-safe but does not declare it.
    nonisolated(unsafe) private let defaults: UserDefaults
    private let session = Mutex<GitHubSession?>(nil)

    init(oauth: any AppProvisionalOAuthCredentialStore, defaults: UserDefaults = .standard) {
        self.oauth = oauth
        self.defaults = defaults
    }

    var isSelected: Bool { defaults.string(forKey: Self.sourceKey) == Self.gitHubCLI }

    /// True at launch, before the selected CLI has supplied a token.
    var needsToken: Bool { session.withLock { isSelected && $0 == nil } }

    func select(_ supplied: GitHubSession) {
        session.withLock {
            $0 = supplied
            defaults.set(Self.gitHubCLI, forKey: Self.sourceKey)
        }
    }

    /// Forget the choice and the token. The saved OAuth session becomes current again.
    func deselect() {
        session.withLock {
            $0 = nil
            defaults.removeObject(forKey: Self.sourceKey)
        }
    }

    func loadSession() throws -> GitHubSession? {
        try session.withLock { isSelected ? $0 : try oauth.loadSession() }
    }

    func saveSession(_ session: GitHubSession) throws {
        try oauth.saveSession(session)
        deselect()
    }

    /// Clears the current source only. While the CLI is selected this forgets its token and keeps the choice.
    func deleteSession() throws {
        try session.withLock {
            guard isSelected else { return try oauth.deleteSession() }
            $0 = nil
        }
    }

    func stage(_ session: GitHubSession, authorization: UUID) throws {
        try oauth.stage(session, authorization: authorization)
    }

    func promote(_ authorization: UUID, authorizing authorize: () throws -> Void) throws {
        try oauth.promote(authorization, authorizing: authorize)
    }

    /// The broker calls this after every promotion. Proof of the new OAuth session is also the user's choice of OAuth.
    func didCommit(_ authorization: UUID, session: GitHubSession) throws -> Bool {
        let committed = try oauth.didCommit(authorization, session: session)
        if committed { deselect() }
        return committed
    }

    func discardStage(authorization: UUID?) throws {
        try oauth.discardStage(authorization: authorization)
    }
}
