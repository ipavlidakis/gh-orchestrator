import Foundation
import GitHubCore

/// Serializes legacy Keychain changes and private session provisioning for the XPC composition.
/// The backing store must be app-owned and exclusive to this runtime for the duration of a launch.
actor XPCSessionBroker {
    struct ConnectionAttempt: Equatable, Sendable {
        fileprivate let id: UUID
        let accountGeneration: UUID
    }

    struct Receipt: Equatable, Sendable {
        let connectionID: UUID
        let accountGeneration: UUID
        fileprivate let expiresAt: Date?
    }

    private let credentials: AppGitHubCredentials
    private let dashboardEngine: BackendXPCDashboardEngine
    private let now: @Sendable () -> Date
    private var authorization: UUID?
    private var attempt: ConnectionAttempt?
    private var connection: XPCVerifiedSessionConnection?
    private var receipt: Receipt?
    private var persistenceFailed = false
    private var stopped = false
    private(set) var accountGeneration = UUID()

    init(
        credentials: AppGitHubCredentials, dashboardEngine: BackendXPCDashboardEngine = .swift,
        now: @escaping @Sendable () -> Date = { Date() }
    ) {
        self.credentials = credentials
        self.dashboardEngine = dashboardEngine
        self.now = now
    }

    deinit { connection?.invalidate() }

    func beginAuthorization() throws -> UUID {
        try checkRunning()
        retireConnection()
        let authorization = UUID()
        self.authorization = authorization
        return authorization
    }

    func cancelAuthorization(_ authorization: UUID) {
        guard self.authorization == authorization else { return }
        self.authorization = nil
    }

    /// Call with the result of the app's device flow after it resolves the account identity.
    func commitAuthorization(_ session: GitHubSession, using authorization: UUID) throws {
        try checkRunning()
        guard self.authorization == authorization else { throw CancellationError() }
        self.authorization = nil
        guard hasResolvedAccount(session) else { throw XPCSessionControlError.invalidCredential }
        try material(from: session).validate(at: now())
        try replaceSession(with: session)
    }

    /// Commits a session offered by the exact peer that completed provisional authorization.
    /// The peer may invalidate on another executor while the synchronous store write is held.
    func commitProvisionalAuthorization(
        _ session: GitHubSession, using authorization: UUID, isCurrent: @Sendable () -> Bool
    ) throws {
        try checkRunning()
        guard self.authorization == authorization else { throw CancellationError() }
        self.authorization = nil
        guard hasResolvedAccount(session) else { throw XPCSessionControlError.invalidCredential }
        let material = material(from: session)
        try material.validate(at: now())
        guard isCurrent() else { throw CancellationError() }
        let previous = try credentials.loadSession()
        let wasPersistenceFailed = persistenceFailed
        try checkRunning()
        guard isCurrent() else { throw CancellationError() }

        beginPersistence()
        do {
            try credentials.replaceSession(session)
            try checkRunning()
            try material.validate(at: now())
            // This check decides the winning order. No broker command can enter
            // between the check and publication of the committed generation.
            guard isCurrent() else { throw CancellationError() }
        } catch {
            try restoreSession(previous)
            persistenceFailed = wasPersistenceFailed
            throw error
        }
        persistenceFailed = false
    }

    func signOut() throws {
        guard !stopped else { throw CancellationError() }
        authorization = nil
        try replaceSession(with: nil)
    }

    /// Reserve an attempt before starting the signing-gated handshake on a fresh connection.
    func beginConnection() throws -> ConnectionAttempt {
        try checkRunning()
        guard authorization == nil, !persistenceFailed else { throw XPCSessionControlError.unavailable }
        retireConnection()
        let attempt = ConnectionAttempt(id: UUID(), accountGeneration: accountGeneration)
        self.attempt = attempt
        return attempt
    }

    /// The caller passes the exact fresh connection whose successful reply completed this attempt.
    /// Invalidation closes that connection and fences subsequent replies, without touching a replacement.
    func provision(
        on candidate: XPCVerifiedSessionConnection, for attempt: ConnectionAttempt
    ) async throws -> Receipt? {
        guard !Task.isCancelled, self.attempt == attempt, !stopped, connection == nil else {
            if connection?.id != candidate.id { candidate.invalidate() }
            throw CancellationError()
        }
        connection = candidate
        do {
            try check(attempt: attempt)
            guard let saved = try credentials.loadSession(), hasResolvedAccount(saved) else { return nil }
            let material = material(from: saved)
            try material.validate(at: now())
            let offer = try await candidate.prepare()
            try check(attempt: attempt)
            try material.validate(at: now())
            try await candidate.install(material.seal(for: offer, generation: attempt.accountGeneration))
            try check(attempt: attempt)
            try material.validate(at: now())
            let receipt = Receipt(
                connectionID: candidate.id, accountGeneration: attempt.accountGeneration, expiresAt: material.expiresAt
            )
            self.receipt = receipt
            return receipt
        } catch {
            if self.attempt == attempt { retireConnection() }
            throw error
        }
    }

    /// Call for both the interruption and invalidation events of the pinned connection.
    func connectionEnded(_ id: UUID) {
        guard connection?.id == id else { return }
        retireConnection()
    }

    func checkCurrent(_ receipt: Receipt) throws {
        try checkRunning()
        guard self.receipt == receipt, connection?.isCurrent() == true else { throw CancellationError() }
        if let expiresAt = receipt.expiresAt, expiresAt <= now() {
            retireConnection()
            throw XPCSessionControlError.expired
        }
    }

    func shutdown() {
        stopped = true
        authorization = nil
        retireConnection()
    }

    private func replaceSession(with session: GitHubSession?) throws {
        // Retire the runtime before changing persistence. A failed write must never make
        // a previously signed-out or superseded account eligible for new provisioning.
        beginPersistence()
        try credentials.replaceSession(session)
        persistenceFailed = false
    }

    private func beginPersistence() {
        retireConnection()
        accountGeneration = UUID()
        persistenceFailed = true
    }

    private func restoreSession(_ previous: GitHubSession?) throws {
        // A failed save can leave the prior value in place. Avoid rewriting it
        // when a read verifies that storage already holds the snapshot.
        if (try? credentials.loadSession() == previous) == true { return }
        do {
            try credentials.replaceSession(previous)
        } catch {
            throw XPCSessionControlError.persistenceRecoveryFailed
        }
    }

    private func retireConnection() {
        let retired = connection
        attempt = nil
        connection = nil
        receipt = nil
        retired?.invalidate()
    }

    private func checkRunning() throws {
        try Task.checkCancellation()
        guard !stopped else { throw CancellationError() }
    }

    private func check(attempt: ConnectionAttempt) throws {
        try checkRunning()
        guard self.attempt == attempt, connection?.isCurrent() == true else { throw CancellationError() }
    }

    private func material(from session: GitHubSession) -> XPCSessionMaterial {
        var material = XPCSessionMaterial(
            accessToken: session.accessToken,
            tokenType: session.tokenType.trimmingCharacters(in: .whitespacesAndNewlines),
            expiresAt: session.accessTokenExpirationDate
        )
        material.dashboardEngine = dashboardEngine
#if BACKEND_NATIVE_PROBE
        material.fixtureEndpoint = BackendNativeProbeEvents.fixtureEndpoint
#endif
        return material
    }

    private func hasResolvedAccount(_ session: GitHubSession) -> Bool {
        session.username?.trimmingCharacters(in: .whitespacesAndNewlines).isEmpty == false
    }
}
