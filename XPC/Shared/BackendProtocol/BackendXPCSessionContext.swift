import Foundation
import GitHubCore

/// The service's credential source can read material only from the operation's physical session.
struct BackendXPCSessionContext: Sendable {
    @TaskLocal static var current: BackendXPCSessionContext?
    @TaskLocal static var requestGeneration: BackendXPCGeneration?

    let session: XPCServiceSession
    let account: UUID
    let lease: GitHubCredentialSnapshot.Lease

    init(session: XPCServiceSession, account: UUID) {
        self.session = session
        self.account = account
        lease = GitHubCredentialSnapshot.Lease {
            (try? session.checkCurrent(generation: account)) != nil
        }
    }

    func snapshot() throws -> GitHubCredentialSnapshot {
        try GitHubCredentialSnapshot(session: loadSession(), cacheIdentity: account, lease: lease)
    }

    func loadSession() throws -> GitHubSession {
        let material = try session.material(for: account)
        return GitHubSession(
            accessToken: material.accessToken, tokenType: material.tokenType, accessTokenExpirationDate: material.expiresAt
        )
    }

#if RUST_DASHBOARD_FIXTURE
    func dashboardEngine() throws -> BackendXPCDashboardEngine {
        try session.material(for: account).dashboardEngine
    }
#endif

#if BACKEND_NATIVE_PROBE || RUST_DASHBOARD_HOSTED_FIXTURE || RUST_ACTIONS_WRITES_ROLLBACK_FIXTURE
    func fixtureEndpoint() throws -> URL? {
#if RUST_ACTIONS_WRITES_ROLLBACK_FIXTURE
        let material = try session.material(for: account)
        guard material.rustFixtureEndpoint == nil else { throw URLError(.unsupportedURL) }
        return material.fixtureEndpoint
#else
        try session.material(for: account).fixtureEndpoint
#endif
    }
#endif
}
