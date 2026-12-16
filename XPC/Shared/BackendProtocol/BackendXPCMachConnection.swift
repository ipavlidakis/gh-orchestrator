import Foundation
import os

/// The ordinary selector allowlist is two Foundation Data exchanges. The hello reply is
/// intentionally separate so an unsigned peer cannot elicit ordinary data from the genuine client.
@objc(GHOrchestratorBackendXPCWire)
protocol BackendXPCWire {
    func backendHello(_ bytes: Data, reply: @escaping @Sendable (Data?) -> Void)
    func backendExchange(_ bytes: Data, reply: @escaping @Sendable (Data?) -> Void)
}

final class BackendXPCMachConnection: BackendXPCChannel, @unchecked Sendable {
    struct SigningRejected: Error {}

    private final class Reply: Sendable {
        private struct State {
            var continuation: CheckedContinuation<Data, Error>?
            var result: Result<Data, Error>?
        }

        private let state = OSAllocatedUnfairLock(initialState: State())

        func install(_ continuation: CheckedContinuation<Data, Error>) -> Bool {
            let result = state.withLock { state in
                if state.result == nil { state.continuation = continuation }
                return state.result
            }
            if let result { continuation.resume(with: result) }
            return result == nil
        }

        func finish(_ result: Result<Data, Error>) {
            let continuation = state.withLock { state in
                guard state.result == nil else { return nil as CheckedContinuation<Data, Error>? }
                state.result = result
                let continuation = state.continuation
                state.continuation = nil
                return continuation
            }
            continuation?.resume(with: result)
        }
    }

    private let connection: NSXPCConnection
    private let timeout: Duration
    private let reportSigningRejection: Bool
    private let current = OSAllocatedUnfairLock(initialState: true)

    var isCurrent: Bool { current.withLock { $0 } }
    var physicalConnection: NSXPCConnection { connection }

    convenience init(peer: XPCPeerIdentity, onLoss: @escaping @Sendable () -> Void) {
        self.init(connection: NSXPCConnection(serviceName: peer.identifier), requirement: peer.requirement, onLoss: onLoss)
    }

    /// The caller can supply a composed interface for private control on this physical connection.
    init(
        connection: NSXPCConnection,
        requirement: String,
        interface: NSXPCInterface = NSXPCInterface(with: BackendXPCWire.self),
        timeout: Duration = .seconds(15),
        reportSigningRejection: Bool = false,
        onLoss: @escaping @Sendable () -> Void
    ) {
        self.connection = connection
        self.timeout = timeout
        self.reportSigningRejection = reportSigningRejection
        connection.setCodeSigningRequirement(requirement)
        connection.remoteObjectInterface = interface
        let current = self.current
        let ended: @Sendable () -> Void = {
            let wasCurrent = current.withLock {
                let wasCurrent = $0
                $0 = false
                return wasCurrent
            }
            if wasCurrent { onLoss() }
        }
        connection.interruptionHandler = { [weak connection] in
            // Disable Foundation's automatic reconnect on this physical channel.
            ended()
            connection?.invalidate()
        }
        connection.invalidationHandler = ended
        connection.resume()
    }

    func hello(_ bytes: Data) async throws -> Data {
        try await invoke { $0.backendHello(bytes, reply: $1) }
    }

    func exchange(_ bytes: Data) async throws -> Data {
        try await invoke { $0.backendExchange(bytes, reply: $1) }
    }

    func invalidate() {
        current.withLock { $0 = false }
        connection.invalidate()
    }

    private func invoke(_ send: (BackendXPCWire, @escaping @Sendable (Data?) -> Void) -> Void) async throws -> Data {
        let reply = Reply()
        let timer = Task { [timeout] in
            do {
                try await Task.sleep(for: timeout)
                reply.finish(.failure(BackendXPCFailure.disconnected))
            } catch { /* The reply won the race. */ }
        }
        defer { timer.cancel() }
        return try await withTaskCancellationHandler {
            try await withCheckedThrowingContinuation { continuation in
                guard reply.install(continuation) else { return }
                guard let proxy = connection.remoteObjectProxyWithErrorHandler({ [reportSigningRejection] error in
                    let underlying = error as NSError
                    let failure: any Error = if reportSigningRejection &&
                        underlying.domain == NSCocoaErrorDomain && underlying.code == 4102 {
                        SigningRejected()
                    } else {
                        BackendXPCFailure.disconnected
                    }
                    reply.finish(.failure(failure))
                }) as? BackendXPCWire else {
                    reply.finish(.failure(BackendXPCFailure.disconnected))
                    return
                }
                send(proxy) { bytes in
                    guard let bytes else {
                        reply.finish(.failure(BackendXPCFailure.disconnected))
                        return
                    }
                    reply.finish(.success(bytes))
                }
            }
        } onCancel: {
            reply.finish(.failure(CancellationError()))
        }
    }
}

/// Installs the service side of the ordinary channel before resuming the accepted connection.
final class BackendXPCExport: NSObject, BackendXPCWire, Sendable {
    private let session: BackendXPCServiceConnection

    init(session: BackendXPCServiceConnection) {
        self.session = session
    }

    func install(on connection: NSXPCConnection, requirement: String) {
        connection.setCodeSigningRequirement(requirement)
        connection.exportedInterface = NSXPCInterface(with: BackendXPCWire.self)
        connection.exportedObject = self
        connection.interruptionHandler = { [weak connection, session] in
            connection?.invalidate()
            Task { await session.close() }
        }
        connection.invalidationHandler = { [session] in Task { await session.close() } }
        connection.resume()
    }

    func backendHello(_ bytes: Data, reply: @escaping @Sendable (Data?) -> Void) {
        Task { reply(await session.hello(bytes)) }
    }

    func backendExchange(_ bytes: Data, reply: @escaping @Sendable (Data?) -> Void) {
        Task { reply(await session.exchange(bytes)) }
    }
}
