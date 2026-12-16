import GHOrchestratorCore
import struct GHOrchestratorCore.GitHubSession
import GitHubCoreModels

/// Keeps GitHubCore sessions compatible with the app's existing Keychain entry.
struct AppGitHubCredentials: GitHubCredentialSource {
    let store: any GitHubCredentialStore

    func loadSession() throws -> GitHubCoreModels.GitHubSession? {
        try store.loadSession().map { session in
            GitHubCoreModels.GitHubSession(
                accessToken: session.accessToken,
                tokenType: session.tokenType,
                scopes: session.scopes,
                refreshToken: session.refreshToken,
                accessTokenExpirationDate: session.accessTokenExpirationDate,
                refreshTokenExpirationDate: session.refreshTokenExpirationDate,
                username: session.username
            )
        }
    }

    func replaceSession(_ session: GitHubCoreModels.GitHubSession?) throws {
        guard let session else {
            try store.deleteSession()
            return
        }

        try store.saveSession(storedSession(from: session))
    }

    func storedSession(from session: GitHubCoreModels.GitHubSession) -> GitHubSession {
        GitHubSession(
            accessToken: session.accessToken,
            tokenType: session.tokenType,
            scopes: session.scopes,
            refreshToken: session.refreshToken,
            accessTokenExpirationDate: session.accessTokenExpirationDate,
            refreshTokenExpirationDate: session.refreshTokenExpirationDate,
            username: session.username
        )
    }
}
