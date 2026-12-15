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
    init(
        id: UUID, verifiedConnection connection: NSXPCConnection, timeout: Duration = .seconds(15),
        isCurrent: @escaping @Sendable () -> Bool
    ) {
        let endpoint = Endpoint(connection, timeout: timeout)
        self.init(id: id, prepare: {
            try await endpoint.request { proxy, finish in
#if BACKEND_NATIVE_PROBE
                BackendNativeProbeEvents.ipc("appToService", "prepareSession", 0)
#endif
                proxy.prepareSession { id, key in
#if BACKEND_NATIVE_PROBE
                    BackendNativeProbeEvents.ipc("serviceToApp", "prepareSession", (id?.utf8.count ?? 0) + (key?.count ?? 0))
#endif
                    guard let id = id.flatMap(UUID.init(uuidString:)), let key, key.count == 32 else {
                        finish(.failure(XPCSessionControlError.rejected))
                        return
                    }
                    finish(.success(XPCSessionMaterial.Offer(id: id, publicKey: key)))
                }
            }
        }, install: { installation in
            try await endpoint.request { proxy, finish in
                let offer = installation.offer.uuidString
                let generation = installation.generation.uuidString
#if BACKEND_NATIVE_PROBE
                BackendNativeProbeEvents.ipc(
                    "appToService", "installSession",
                    offer.utf8.count + generation.utf8.count + installation.encapsulatedKey.count + installation.ciphertext.count
                )
#endif
                proxy.installSession(
                    offer, accountGeneration: generation,
                    encapsulatedKey: installation.encapsulatedKey, ciphertext: installation.ciphertext
                ) { accepted in
#if BACKEND_NATIVE_PROBE
                    BackendNativeProbeEvents.ipc("serviceToApp", "installSession", 1)
                    if accepted {
                        BackendNativeProbeEvents.reconnect("reconnectSessionAcknowledged", fields: ["connectionID": id.uuidString])
                    }
#endif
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
        private let timeout: Duration

        init(_ connection: NSXPCConnection, timeout: Duration) {
            self.connection = connection
            self.timeout = timeout
        }

        func invalidate() {
            connection.invalidate()
        }

        func request<Value: Sendable>(
            _ send: (XPCPrivateSessionControl, @escaping @Sendable (Result<Value, Error>) -> Void) -> Void
        ) async throws -> Value {
            let reply = Reply<Value>()
            let timer = Task { [timeout] in
                do {
                    try await Task.sleep(for: timeout)
                    reply.finish(.failure(XPCSessionControlError.timedOut))
                } catch { /* The request already ended. */ }
            }
            defer { timer.cancel() }

            do {
                return try await withTaskCancellationHandler {
                    try await withCheckedThrowingContinuation { continuation in
                        guard reply.register(continuation) else { return }
                        guard let proxy = connection.remoteObjectProxyWithErrorHandler({ _ in
                            reply.finish(.failure(XPCSessionControlError.unavailable))
                        }) as? XPCPrivateSessionControl else {
                            reply.finish(.failure(XPCSessionControlError.unavailable))
                            return
                        }
                        send(proxy, reply.finish)
                    }
                } onCancel: {
                    reply.finish(.failure(CancellationError()))
                }
            } catch {
                // An unanswered install could have reached the service. Invalidate this
                // physical channel before letting the broker retire its attempt.
                invalidate()
                throw error
            }
        }
    }

    private final class Reply<Value: Sendable>: Sendable {
        private struct State {
            var continuation: CheckedContinuation<Value, Error>?
            var result: Result<Value, Error>?
        }

        private let state = OSAllocatedUnfairLock(initialState: State())

        func register(_ continuation: CheckedContinuation<Value, Error>) -> Bool {
            let result = state.withLock {
                if $0.result == nil { $0.continuation = continuation }
                return $0.result
            }
            if let result { continuation.resume(with: result) }
            return result == nil
        }

        func finish(_ result: Result<Value, Error>) {
            let continuation = state.withLock {
                guard $0.result == nil else { return nil as CheckedContinuation<Value, Error>? }
                $0.result = result
                let continuation = $0.continuation
                $0.continuation = nil
                return continuation
            }
            continuation?.resume(with: result)
        }
    }
}
