import GHOrchestratorCore
import struct GHOrchestratorCore.GitHubSession
import GitHubCore

/// Keeps GitHubCore sessions compatible with the app's existing Keychain entry.
struct AppGitHubCredentials: GitHubCredentialSource {
    let store: any GitHubCredentialStore

    func loadSession() throws -> GitHubCore.GitHubSession? {
        try store.loadSession().map { session in
            GitHubCore.GitHubSession(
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

    func replaceSession(_ session: GitHubCore.GitHubSession?) throws {
        guard let session else {
            try store.deleteSession()
            return
        }

        try store.saveSession(storedSession(from: session))
    }

    func storedSession(from session: GitHubCore.GitHubSession) -> GitHubSession {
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
