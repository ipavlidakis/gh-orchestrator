import Foundation

/// An atomic credential and a caller-owned lifetime for the work it authorizes.
public struct GitHubCredentialSnapshot: Sendable {
    /// Separates in-flight work on one credential lease from work on its replacement.
    public struct Lease: Sendable {
        package let id = UUID()
        private let isCurrent: @Sendable () -> Bool

        /// Reuse this value for one lease. Supply a synchronous validity check that
        /// returns false after the lease expires or is retired.
        public init(isCurrent: @escaping @Sendable () -> Bool) {
            self.isCurrent = isCurrent
        }

        package func checkCurrent() throws {
            guard isCurrent() else { throw CancellationError() }
        }
    }

    package let session: GitHubSession
    package let cacheIdentity: UUID?
    package let lease: Lease?

    /// Supplies a credential without making the token the retained cache identity.
    ///
    /// Create a new `cacheIdentity` when the account or token changes. Reuse it for
    /// another lease of the same credential if its cached reads remain valid.
    public init(session: GitHubSession, cacheIdentity: UUID, lease: Lease) {
        self.session = session
        self.cacheIdentity = cacheIdentity
        self.lease = lease
    }

    init(session: GitHubSession) {
        self.session = session
        cacheIdentity = nil
        lease = nil
    }
}
