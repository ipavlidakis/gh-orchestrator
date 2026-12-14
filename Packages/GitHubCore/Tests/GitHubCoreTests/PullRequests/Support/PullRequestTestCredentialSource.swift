@testable import GitHubCore

struct PullRequestTestCredentialSource: GitHubCredentialSource {
    let session: GitHubSession

    init(session: GitHubSession = GitHubSession(accessToken: "access-token", tokenType: "bearer")) {
        self.session = session
    }

    func loadSession() throws -> GitHubSession? {
        session
    }
}
