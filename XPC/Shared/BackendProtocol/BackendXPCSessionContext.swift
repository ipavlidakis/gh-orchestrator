import Foundation
#if !RUST_ONLY_BACKEND
import GitHubCore
#endif

/// The service's credential source can read material only from the operation's physical session.
struct BackendXPCSessionContext: Sendable {
    @TaskLocal static var current: BackendXPCSessionContext?
    @TaskLocal static var requestGeneration: BackendXPCGeneration?

    let session: XPCServiceSession
    let account: UUID
#if !RUST_ONLY_BACKEND
    let lease: GitHubCredentialSnapshot.Lease
#endif

    init(session: XPCServiceSession, account: UUID) {
        self.session = session
        self.account = account
#if !RUST_ONLY_BACKEND
        lease = GitHubCredentialSnapshot.Lease {
            (try? session.checkCurrent(generation: account)) != nil
        }
#endif
    }

#if !RUST_ONLY_BACKEND
    func snapshot() throws -> GitHubCredentialSnapshot {
        try GitHubCredentialSnapshot(session: loadSession(), cacheIdentity: account, lease: lease)
    }

    func loadSession() throws -> GitHubSession {
        let material = try session.material(for: account)
        return GitHubSession(
            accessToken: material.accessToken, tokenType: material.tokenType, accessTokenExpirationDate: material.expiresAt
        )
    }

#endif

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
