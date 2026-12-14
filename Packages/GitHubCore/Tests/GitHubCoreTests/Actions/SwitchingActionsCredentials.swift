import Foundation
import GitHubCore

final class SwitchingActionsCredentials: GitHubCredentialSource, @unchecked Sendable {
    private let lock = NSLock()
    private var token: String?

    func setToken(_ token: String?) {
        lock.withLock { self.token = token }
    }

    func loadSession() throws -> GitHubSession? {
        lock.withLock { token.map { GitHubSession(accessToken: $0, tokenType: "Bearer") } }
    }
}
