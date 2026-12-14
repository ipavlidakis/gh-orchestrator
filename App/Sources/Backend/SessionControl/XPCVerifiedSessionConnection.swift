import Foundation
import os

/// A private control channel pinned to the physical connection that completed peer verification.
/// The generic transport must construct this only after checking its signing-gated handshake reply.
struct XPCVerifiedSessionConnection: Sendable {
    let id: UUID
    let prepare: @Sendable () async throws -> XPCSessionMaterial.Offer
    let install: @Sendable (XPCSessionMaterial.Installation) async throws -> Void
    let invalidate: @Sendable () -> Void
    let isCurrent: @Sendable () -> Bool

    init(
        id: UUID,
        prepare: @escaping @Sendable () async throws -> XPCSessionMaterial.Offer,
        install: @escaping @Sendable (XPCSessionMaterial.Installation) async throws -> Void,
        invalidate: @escaping @Sendable () -> Void,
        isCurrent: @escaping @Sendable () -> Bool
    ) {
        self.id = id
        self.prepare = prepare
        self.install = install
        self.invalidate = invalidate
        self.isCurrent = isCurrent
    }

    /// The transport updates `isCurrent` synchronously when the connection is lost.
    init(id: UUID, verifiedConnection connection: NSXPCConnection, isCurrent: @escaping @Sendable () -> Bool) {
        let endpoint = Endpoint(connection)
        self.init(id: id, prepare: {
            try await endpoint.request { proxy, finish in
                proxy.prepareSession { id, key in
                    guard let id = id.flatMap(UUID.init(uuidString:)), let key, key.count == 32 else {
                        finish(.failure(XPCSessionControlError.rejected))
                        return
                    }
                    finish(.success(XPCSessionMaterial.Offer(id: id, publicKey: key)))
                }
            }
        }, install: { installation in
            try await endpoint.request { proxy, finish in
                proxy.installSession(
                    installation.offer.uuidString, accountGeneration: installation.generation.uuidString,
                    encapsulatedKey: installation.encapsulatedKey, ciphertext: installation.ciphertext
                ) { accepted in
                    if accepted {
                        finish(.success(()))
                    } else {
                        finish(.failure(XPCSessionControlError.rejected))
                    }
                }
            }
        }, invalidate: {
            endpoint.invalidate()
        }, isCurrent: isCurrent)
    }

    // Foundation documents NSXPCConnection as safe for concurrent proxy creation and sends.
    // The transport configures the connection before handing it to this private endpoint.
    private final class Endpoint: @unchecked Sendable {
        private let connection: NSXPCConnection

        init(_ connection: NSXPCConnection) {
            self.connection = connection
        }

        func invalidate() {
            connection.invalidate()
        }

        func request<Value: Sendable>(
            _ send: (XPCPrivateSessionControl, @escaping @Sendable (Result<Value, Error>) -> Void) -> Void
        ) async throws -> Value {
            try await withTaskCancellationHandler {
                try Task.checkCancellation()
                return try await withCheckedThrowingContinuation { continuation in
                    let pending = OSAllocatedUnfairLock(initialState: Optional(continuation))
                    let finish: @Sendable (Result<Value, Error>) -> Void = { result in
                        let completion = pending.withLock {
                            let completion = $0
                            $0 = nil
                            return completion
                        }
                        completion?.resume(with: result)
                    }
                    guard let proxy = connection.remoteObjectProxyWithErrorHandler({ _ in
                        finish(.failure(XPCSessionControlError.unavailable))
                    }) as? XPCPrivateSessionControl else {
                        finish(.failure(XPCSessionControlError.unavailable))
                        return
                    }
                    send(proxy, finish)
                }
            } onCancel: {
                invalidate()
            }
        }
    }
}
