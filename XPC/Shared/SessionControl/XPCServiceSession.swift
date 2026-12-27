import CryptoKit
import Foundation
import os

/// Owns the ephemeral credential and cancellable authenticated work for one accepted connection.
/// The listener must call `invalidate()` on interruption, invalidation and shutdown.
final class XPCServiceSession: Sendable {
    enum AccountCheckRoute: Equatable, Sendable {
#if !RUST_ONLY_BACKEND
        case loopback
#endif
        case gitHub
    }

    private struct PendingOffer {
        let id: UUID
        let key: Curve25519.KeyAgreement.PrivateKey
        let transport: XPCSessionMaterial.Transport
    }

    private struct Installed {
        let generation: UUID
        let material: XPCSessionMaterial
        let onExpiry: @Sendable () async -> Void
    }

    private enum Phase {
        case awaitingHandshake
        case verified(transport: XPCSessionMaterial.Transport)
        case accountCheck(AccountCheckRoute)
        case offered(PendingOffer)
        case installed(Installed)
        case closed
    }

    private struct State {
        var phase = Phase.awaitingHandshake
        var expiry: Task<Void, Never>?
        var operations: [UUID: @Sendable () -> Void] = [:]

        mutating func close() -> [@Sendable () -> Void] {
            phase = .closed
            expiry?.cancel()
            expiry = nil
            let cancel = Array(operations.values)
            operations.removeAll()
            return cancel
        }
    }

    private let state = OSAllocatedUnfairLock(initialState: State())
    private let now: @Sendable () -> Date

    init(now: @escaping @Sendable () -> Date = { Date() }) {
        self.now = now
    }

    deinit { invalidate() }

    /// Call from a signing-gated generic handshake handler after validating the handshake.
#if !RUST_ONLY_BACKEND
    func authorizeHandshake(accountCheck: AccountCheckRoute? = nil) {
        authorizeHandshake(transport: .swift, accountCheck: accountCheck)
    }
#endif

    func authorizeHandshake(transport: XPCSessionMaterial.Transport, accountCheck: AccountCheckRoute? = nil) {
        state.withLock {
            guard case .awaitingHandshake = $0.phase else { return }
            $0.phase = accountCheck.map(Phase.accountCheck) ?? .verified(transport: transport)
        }
    }

    func prepare() -> XPCSessionMaterial.Offer? {
        state.withLock {
            guard case .verified(let transport) = $0.phase else { return nil }
            let offer = PendingOffer(id: UUID(), key: Curve25519.KeyAgreement.PrivateKey(), transport: transport)
            $0.phase = .offered(offer)
            return XPCSessionMaterial.Offer(id: offer.id, publicKey: offer.key.publicKey.rawRepresentation)
        }
    }

    func install(
        _ installation: XPCSessionMaterial.Installation, onExpiry: @escaping @Sendable () async -> Void = {}
    ) -> Bool {
        state.withLock {
            guard case .offered(let offer) = $0.phase, offer.id == installation.offer else { return false }
            $0.phase = .closed   // A matching installation consumes the private key even on failure.
            guard let material = try? XPCSessionMaterial(installation: installation, privateKey: offer.key),
                  material.transport == offer.transport,
                  (try? material.validate(at: now())) != nil
            else { return false }
            let generation = installation.generation
            $0.phase = .installed(Installed(generation: generation, material: material, onExpiry: onExpiry))
            if let deadline = material.expiresAt {
                $0.expiry = Task { [weak self, now] in
                    while now() < deadline {
                        do {
                            try await Task.sleep(for: .seconds(max(0, deadline.timeIntervalSince(now()))))
                        } catch { return }
                    }
                    guard !Task.isCancelled else { return }
                    self?.expire(generation: generation)
                }
            }
            return true
        }
    }

    func invalidate() {
        let cancel = state.withLock { $0.close() }
        for operation in cancel { operation() }
    }

    private func expire(generation: UUID) {
        let expired = state.withLock { state -> (Installed, [@Sendable () -> Void])? in
            guard case .installed(let installed) = state.phase, installed.generation == generation else { return nil }
            state.expiry?.cancel()
            state.expiry = nil
            return (installed, state.close())
        }
        guard let (installed, cancelled) = expired else { return }
        for operation in cancelled { operation() }
        Task { await installed.onExpiry() }
    }

    /// Run a scoped operation and recheck its generation before returning any result or error.
    /// Keep publication on the dispatcher's matching connection and account generation.
    func withSession<Result: Sendable>(
        generation: UUID,
        operation: @escaping @Sendable (XPCSessionMaterial) async throws -> Result
    ) async throws -> Result {
        try Task.checkCancellation()
        try checkCurrent(generation: generation)
        let id = UUID()
        let task = try state.withLock {
            let material = try session(in: $0, generation: generation)
            let task = Task {
                try Task.checkCancellation()
                try checkCurrent(generation: generation)
                return try await operation(material)
            }
            $0.operations[id] = { task.cancel() }
            return task
        }
        defer { state.withLock { _ = $0.operations.removeValue(forKey: id) } }
        let completed = await withTaskCancellationHandler {
            await task.result
        } onCancel: {
            task.cancel()
        }
        try Task.checkCancellation()
        try checkCurrent(generation: generation)
        return try completed.get()
    }

    func checkCurrent(generation: UUID) throws {
        do {
            try state.withLock { _ = try session(in: $0, generation: generation) }
        } catch XPCSessionControlError.expired {
            expire(generation: generation)
            throw XPCSessionControlError.expired
        }
    }

#if RUST_BACKEND_BRIDGE || RUST_BACKEND_FIXTURE_APP
    func requireAccountCheck(_ route: AccountCheckRoute) throws {
        try withCurrentAccountCheck(route) {}
    }

    func withCurrentAccountCheck<Value>(_ route: AccountCheckRoute, _ body: () -> Value) throws -> Value {
        try state.withLock {
            guard case .accountCheck(route) = $0.phase else { throw CancellationError() }
            return body()
        }
    }

    func startAccountCheckTask(route: AccountCheckRoute, id: UUID, makeTask: () -> URLSessionDataTask) throws {
        try state.withLock {
            guard case .accountCheck(route) = $0.phase else { throw CancellationError() }
            let task = makeTask()
            $0.operations[id] = { task.cancel() }
            task.resume()
        }
    }

    func cancelAccountCheckTask(_ id: UUID) {
        let cancel = state.withLock { $0.operations.removeValue(forKey: id) }
        cancel?()
    }

    /// Serializes the actual task start with connection loss and expiry.
    @discardableResult
    func startRequestTask(
        generation: UUID, id: UUID, makeTask: (XPCSessionMaterial) throws -> URLSessionDataTask
    ) throws -> URLSessionDataTask {
        try state.withLock { state in
            let material = try session(in: state, generation: generation)
            let task = try makeTask(material)
            state.operations[id] = { task.cancel() }
            task.resume()
            return task
        }
    }

    func finishRequestTask(_ id: UUID) {
        state.withLock { _ = $0.operations.removeValue(forKey: id) }
    }

    func withCurrentSession<Value>(
        generation: UUID, _ action: (XPCSessionMaterial) throws -> Value
    ) throws -> Value {
        try state.withLock { state in
            try action(session(in: state, generation: generation))
        }
    }
#endif

    func material(for generation: UUID) throws -> XPCSessionMaterial {
        try Task.checkCancellation()
        return try state.withLock { try session(in: $0, generation: generation) }
    }

    private func session(in state: State, generation: UUID) throws -> XPCSessionMaterial {
        guard case .installed(let current) = state.phase, current.generation == generation else {
            throw CancellationError()
        }
        // Installation already validated the token and scheme.
        if let expiresAt = current.material.expiresAt, expiresAt <= now() {
            throw XPCSessionControlError.expired
        }
        return current.material
    }
}
