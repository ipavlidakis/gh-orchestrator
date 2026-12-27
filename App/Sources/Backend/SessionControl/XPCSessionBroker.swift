import Foundation
import struct GHOrchestratorCore.GitHubSession
import GitHubCoreModels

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

#if !RUST_ONLY_BACKEND
    /// Call with the result of the app's device flow after it resolves the account identity.
    func commitAuthorization(_ session: GitHubCoreModels.GitHubSession, using authorization: UUID) throws {
        try checkRunning()
        guard self.authorization == authorization else { throw CancellationError() }
        self.authorization = nil
        guard hasResolvedAccount(session) else { throw XPCSessionControlError.invalidCredential }
        try material(from: session).validate(at: now())
        try replaceSession(with: session)
    }

#endif
    /// Commits a session offered by the exact peer that completed provisional authorization.
    /// The backing store must support staging, publication and exact receipt readback.
    func commitProvisionalAuthorization(
        _ session: GitHubCoreModels.GitHubSession, using authorization: UUID, isCurrent: @Sendable () -> Bool
    ) throws {
        try checkRunning()
        guard self.authorization == authorization else { throw CancellationError() }
        self.authorization = nil
        guard let store = credentials.store as? any AppProvisionalOAuthCredentialStore else {
            throw XPCSessionControlError.unavailable
        }
        guard hasResolvedAccount(session) else { throw XPCSessionControlError.invalidCredential }
        let material = material(from: session)
        try material.validate(at: now())
        guard isCurrent() else { throw CancellationError() }
        let wasPersistenceFailed = persistenceFailed
        let stored = credentials.storedSession(from: session)

        beginPersistence()
        do {
            try store.stage(stored, authorization: authorization)
        } catch {
            try discardProvisionalStage(in: store, authorization: authorization)
            persistenceFailed = wasPersistenceFailed
            throw error
        }
        var promotionError: (any Error)?
        do {
            try store.promote(authorization) {
                try checkRunning()
                try Task.checkCancellation()
                try material.validate(at: now())
                // This sample decides admission. The atomic image replacement
                // then makes the session durable, even if its reply is lost.
                guard isCurrent() else { throw CancellationError() }
            }
        } catch {
            promotionError = error
        }
        guard try didCommit(authorization, session: stored, in: store) else {
            try discardProvisionalStage(in: store, authorization: authorization)
            if let promotionError {
                persistenceFailed = wasPersistenceFailed
                throw promotionError
            }
            throw XPCSessionControlError.persistenceRecoveryFailed
        }
        persistenceFailed = false
    }

    /// Selects a GitHub CLI session whose account the helper confirmed. It starts a new account generation and
    /// leaves the saved OAuth session in place.
    func commitGitHubCLI(
        _ session: GitHubCoreModels.GitHubSession, using authorization: UUID, isCurrent: @Sendable () -> Bool
    ) throws {
        try checkRunning()
        guard self.authorization == authorization else { throw CancellationError() }
        self.authorization = nil
        guard let store = credentials.store as? GitHubCLICredentialStore else { throw XPCSessionControlError.unavailable }
        guard hasResolvedAccount(session) else { throw XPCSessionControlError.invalidCredential }
        try material(from: session).validate(at: now())
        guard isCurrent() else { throw CancellationError() }
        beginPersistence()
        store.select(credentials.storedSession(from: session))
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
        if let store = credentials.store as? any AppProvisionalOAuthCredentialStore {
            try discardProvisionalStage(in: store)
        }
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
        beginPersistence()
        try credentials.replaceSession(session)
        persistenceFailed = false
    }

    private func beginPersistence() {
        retireConnection()
        accountGeneration = UUID()
        persistenceFailed = true
    }

    private func discardProvisionalStage(in store: any AppProvisionalOAuthCredentialStore, authorization: UUID? = nil) throws {
        do {
            try store.discardStage(authorization: authorization)
        } catch {
            persistenceFailed = true
            retireConnection()
            throw XPCSessionControlError.persistenceRecoveryFailed
        }
    }

    private func didCommit(
        _ authorization: UUID, session: GitHubSession, in store: any AppProvisionalOAuthCredentialStore
    ) throws -> Bool {
        do {
            return try store.didCommit(authorization, session: session)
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
