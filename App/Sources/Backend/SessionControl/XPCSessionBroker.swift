import Foundation
import GitHubCoreModels

/// Serializes session changes and private session provisioning for the XPC composition.
/// The backing store must be app-owned and exclusive to this runtime for the duration of a launch.
actor XPCSessionBroker {
    struct ConnectionAttempt: Equatable, Sendable {
        fileprivate let id: UUID
        let accountGeneration: UUID
    }

    struct Receipt: Equatable, Sendable {
        let connectionID: UUID
        let accountGeneration: UUID
        let username: String?
        fileprivate let expiresAt: Date?
    }

    private let credentials: AppGitHubCredentials
#if !RUST_ONLY_BACKEND
    private let dashboardEngine: BackendXPCDashboardEngine
    private let usesRustGitHub: Bool
#endif
    private let now: @Sendable () -> Date
#if RUST_BACKEND_FIXTURE_APP
    private var dashboardFixtureEndpoint: URL?
#endif
    private var authorization: UUID?
    private var attempt: ConnectionAttempt?
    private var connection: XPCVerifiedSessionConnection?
    private var receipt: Receipt?
    private var persistenceFailed = false
    private var stopped = false
    private(set) var accountGeneration = UUID()

#if RUST_ONLY_BACKEND
    init(credentials: AppGitHubCredentials, now: @escaping @Sendable () -> Date = { Date() }) {
        self.credentials = credentials
        self.now = now
    }
#else
    init(
        credentials: AppGitHubCredentials, dashboardEngine: BackendXPCDashboardEngine = .swift,
        usesRustGitHub: Bool = false,
        now: @escaping @Sendable () -> Date = { Date() }
    ) {
        self.credentials = credentials
        self.dashboardEngine = dashboardEngine
        self.usesRustGitHub = usesRustGitHub
        self.now = now
    }

#endif

#if RUST_BACKEND_FIXTURE_APP
    init(credentials: AppGitHubCredentials, dashboardFixtureEndpoint: URL) throws {
        guard XPCSessionMaterial.rustFixturePort(dashboardFixtureEndpoint) != nil else {
            throw XPCSessionControlError.invalidCredential
        }
        self.credentials = credentials
        dashboardEngine = .swift
        usesRustGitHub = false
        now = { Date() }
        self.dashboardFixtureEndpoint = dashboardFixtureEndpoint
    }
#endif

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

    /// Starts a new account generation with a session whose account is resolved.
    /// `isCurrent` reports whether the peer that confirmed the account is still connected.
    func commitAuthorization(
        _ session: GitHubCoreModels.GitHubSession, using authorization: UUID, isCurrent: @Sendable () -> Bool = { true }
    ) throws {
        try checkRunning()
        guard self.authorization == authorization else { throw CancellationError() }
        self.authorization = nil
        guard hasResolvedAccount(session) else { throw XPCSessionControlError.invalidCredential }
        try material(from: session).validate(at: now())
        guard isCurrent() else { throw CancellationError() }
        try replaceSession(with: session)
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
                connectionID: candidate.id, accountGeneration: attempt.accountGeneration, username: saved.username,
                expiresAt: material.expiresAt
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

    private func replaceSession(with session: GitHubCoreModels.GitHubSession?) throws {
        // Retire the runtime before changing persistence. A failed write must never make
        // a previously signed-out or superseded account eligible for new provisioning.
        retireConnection()
        accountGeneration = UUID()
        persistenceFailed = true
        try credentials.replaceSession(session)
        persistenceFailed = false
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

    private func material(from session: GitHubCoreModels.GitHubSession) -> XPCSessionMaterial {
        let tokenType = session.tokenType.trimmingCharacters(in: .whitespacesAndNewlines)
#if RUST_ONLY_BACKEND
        let material = sessionMaterial(from: session, tokenType: tokenType)
#else
        var material = sessionMaterial(from: session, tokenType: tokenType)
        material.dashboardEngine = dashboardEngine
        material.usesRustGitHub = usesRustGitHub

#if RUST_BACKEND_FIXTURE_APP
        material.rustFixtureEndpoint = dashboardFixtureEndpoint
#endif
#if BACKEND_NATIVE_PROBE
        if BackendNativeProbeEvents.usesRustRuntime {
            material.rustFixtureEndpoint = BackendNativeProbeEvents.fixtureEndpoint
        } else {
            material.fixtureEndpoint = BackendNativeProbeEvents.fixtureEndpoint
        }
#endif
#endif
        return material
    }

    private func sessionMaterial(from session: GitHubCoreModels.GitHubSession, tokenType: String) -> XPCSessionMaterial {
        XPCSessionMaterial(
            accessToken: session.accessToken,
            tokenType: tokenType.caseInsensitiveCompare("Bearer") == .orderedSame ? "Bearer" : tokenType,
            expiresAt: session.accessTokenExpirationDate
        )
    }

    private func hasResolvedAccount(_ session: GitHubCoreModels.GitHubSession) -> Bool {
        session.username?.trimmingCharacters(in: .whitespacesAndNewlines).isEmpty == false
    }
}
