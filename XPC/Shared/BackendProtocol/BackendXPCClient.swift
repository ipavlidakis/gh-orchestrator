import CryptoKit
import Foundation

/// Connects lazily. Feature calls are never automatically repeated after connection loss.
actor BackendXPCClient {
    struct MissingRequiredCapabilities: Error {}
    typealias Factory = @Sendable (_ connectionID: UUID, _ onLoss: @escaping @Sendable () -> Void) throws -> any BackendXPCChannel

    private struct Verified: Sendable {
        let peer: BackendXPCPeer
        let seal: BackendXPCSeal
    }

    private struct Connection {
        let id: UUID
        let channel: any BackendXPCChannel
        let verification: Task<Verified, Error>
    }

    private let factory: Factory
    private let versions: BackendXPCVersionRange
    private let capabilities: Set<BackendXPCCapability>
    private let requiredCapabilities: Set<BackendXPCCapability>
    private let distinguishMissingCapabilities: Bool
    private var connection: Connection?
    private var observedGeneration: (incarnation: UUID, value: BackendXPCGeneration)?
    private var stopped = false

    init(
        versions: BackendXPCVersionRange = .current,
        capabilities: Set<BackendXPCCapability> = BackendXPCCapability.ordinary,
        requiredCapabilities: Set<BackendXPCCapability> = [],
        distinguishMissingCapabilities: Bool = false,
        factory: @escaping Factory
    ) {
        self.factory = factory
        self.versions = versions
        self.capabilities = capabilities.union(requiredCapabilities)
        self.requiredCapabilities = requiredCapabilities
        self.distinguishMissingCapabilities = distinguishMissingCapabilities
    }

    deinit { connection?.channel.invalidate() }

    func ready() async throws -> BackendXPCPeer {
        let (_, verified) = try await verifiedConnection()
        return verified.peer
    }

    /// Use the channel only for this verified peer. The caller must keep the captured physical
    /// channel and use its own private protocol rather than resolving a new channel on loss.
    func channel(for peer: BackendXPCPeer) async throws -> any BackendXPCChannel {
        guard let connection, connection.id == peer.connectionID else { throw BackendXPCFailure.disconnected }
        let verified = try await connection.verification.value
        guard self.connection?.id == connection.id, verified.peer == peer else { throw BackendXPCFailure.disconnected }
        return connection.channel
    }

    private func verifiedConnection() async throws -> (Connection, Verified) {
        guard !stopped else { throw BackendXPCFailure.disconnected }
        let current: Connection
        if let connection {
            current = connection
        } else {
            let id = UUID()
            let channel = try factory(id) { [weak self] in
                Task { await self?.lost(id) }
            }
            let privateKey = Curve25519.KeyAgreement.PrivateKey()
            let hello = BackendXPCHello(
                nonce: UUID(), versions: versions, capabilities: capabilities.map(\.rawValue).sorted(),
                publicKey: privateKey.publicKey.rawRepresentation
            )
            let verification = Task { [requiredCapabilities, distinguishMissingCapabilities] in
                let encoded = try BackendXPCCodec.encode(hello, limit: BackendXPCCodec.maximumHelloBytes)
#if BACKEND_NATIVE_PROBE
                BackendNativeProbeEvents.ipc("appToService", "hello", encoded.count)
#endif
                let bytes = try await channel.hello(encoded)
#if BACKEND_NATIVE_PROBE
                BackendNativeProbeEvents.ipc("serviceToApp", "hello", bytes.count)
#endif
                let reply = try BackendXPCCodec.decode(BackendXPCHelloReply.self, from: bytes, limit: BackendXPCCodec.maximumHelloBytes)
                guard reply.nonce == hello.nonce else { throw BackendXPCFailure.invalidMessage }
                guard let version = reply.version, hello.versions.contains(version) else {
                    throw BackendXPCFailure.incompatibleVersion
                }
                let enabled = Set(reply.capabilities.compactMap(BackendXPCCapability.init(rawValue:)))
                guard Set(reply.capabilities).isSubset(of: hello.capabilities), let publicKey = reply.publicKey else {
                    throw BackendXPCFailure.invalidMessage
                }
                guard requiredCapabilities.isSubset(of: enabled) else {
                    if distinguishMissingCapabilities { throw MissingRequiredCapabilities() }
                    throw BackendXPCFailure.unavailable
                }
                return Verified(peer: BackendXPCPeer(
                    connectionID: id, incarnation: reply.incarnation, version: version, capabilities: enabled
                ), seal: try BackendXPCSeal(
                    privateKey: privateKey, peerKey: publicKey, nonce: hello.nonce, incarnation: reply.incarnation, version: version
                ))
            }
            current = Connection(id: id, channel: channel, verification: verification)
            connection = current
        }
        do {
            let verified = try await current.verification.value
            guard connection?.id == current.id else { throw BackendXPCFailure.disconnected }
            return (current, verified)
        } catch {
            lost(current.id)
            throw error
        }
    }

    func send(_ operation: BackendXPCOperation, id: UUID = UUID(), on peer: BackendXPCPeer? = nil) async throws -> BackendXPCResult {
        if let peer, connection?.id != peer.connectionID { throw BackendXPCFailure.disconnected }
        let (current, verified) = try await verifiedConnection()
        if let peer, peer != verified.peer { throw BackendXPCFailure.disconnected }
        if !operation.isAvailable(to: verified.peer.capabilities) {
            throw BackendXPCFailure.unavailable
        }
        try Task.checkCancellation()
        let request = BackendXPCRequest(id: id, version: verified.peer.version, operation: operation)
        let bytes = try verified.seal.encode(request, as: .request)
        let response: BackendXPCResponse
        do {
            response = try await withTaskCancellationHandler {
                let reply = try await Self.exchange(bytes, operation: operation, on: current.channel)
                let initial = try verified.seal.decode(BackendXPCResponse.self, from: reply, as: .reply)
                if case .readTransfer(let transfer) = initial.result {
                    return try await completeTransfer(transfer, reply: initial, request: request, on: current, verified: verified)
                }
                return initial
            } onCancel: {
                Task {
                    let cancel = BackendXPCRequest(id: UUID(), version: verified.peer.version, operation: .cancel(id))
                    if let bytes = try? verified.seal.encode(cancel, as: .request) {
                        _ = try? await Self.exchange(bytes, operation: cancel.operation, on: current.channel)
                    }
                }
            }
            guard response.id == id, response.version == verified.peer.version,
                  response.incarnation == verified.peer.incarnation else { throw BackendXPCFailure.invalidMessage }
        } catch {
            if !(error is CancellationError) { lost(current.id) }
            if operation.isWrite { throw BackendXPCFailure.uncertain(command: id) }
            throw error
        }
        guard connection?.id == current.id else {
            throw operation.isWrite ? BackendXPCFailure.uncertain(command: id) : BackendXPCFailure.disconnected
        }
        if case .failed(let failure) = response.result { throw failure }
        do { try validate(response.result, for: operation) }
        catch {
            if operation.isWrite { throw BackendXPCFailure.uncertain(command: id) }
            throw error
        }
        switch response.result {
        case .read(_, let generation) where superseded(generation, peer: verified.peer):
            throw BackendXPCFailure.staleGeneration
        case .written(_, let generation) where superseded(generation, peer: verified.peer):
            throw BackendXPCFailure.uncertain(command: id)
        default: break
        }
        if !operation.isWrite { try Task.checkCancellation() }
        return response.result
    }

    private func completeTransfer(
        _ transfer: BackendXPCReadTransfer, reply: BackendXPCResponse, request: BackendXPCRequest,
        on current: Connection, verified: Verified
    ) async throws -> BackendXPCResponse {
        guard reply.id == request.id, reply.version == verified.peer.version, reply.incarnation == verified.peer.incarnation,
              verified.peer.capabilities.contains(.readTransfers),
              case .read(_, let expected) = request.operation, expected == transfer.generation,
              transfer.size > BackendXPCCodec.maximumMessageBytes, transfer.size <= BackendXPCReadTransfer.maximumResultBytes,
              transfer.firstChunk.count == BackendXPCReadTransfer.chunkBytes else {
            throw BackendXPCFailure.invalidMessage
        }
        var data = transfer.firstChunk
        data.reserveCapacity(transfer.size)
        while data.count < transfer.size {
            try Task.checkCancellation()
            guard connection?.id == current.id else { throw BackendXPCFailure.disconnected }
            let chunk = BackendXPCRequest(
                id: UUID(), version: verified.peer.version, operation: .readTransferChunk(request.id, offset: data.count)
            )
            let bytes = try verified.seal.encode(chunk, as: .request)
            let sealedReply = try await Self.exchange(bytes, operation: chunk.operation, on: current.channel)
            let response = try verified.seal.decode(BackendXPCResponse.self, from: sealedReply, as: .reply)
            guard response.id == chunk.id, response.version == reply.version, response.incarnation == reply.incarnation else {
                throw BackendXPCFailure.invalidMessage
            }
            if case .failed(let failure) = response.result {
                return BackendXPCResponse(id: request.id, version: reply.version, incarnation: reply.incarnation, result: .failed(failure))
            }
            guard case .readTransferChunk(let value) = response.result,
                  value.count == min(BackendXPCReadTransfer.chunkBytes, transfer.size - data.count) else {
                throw BackendXPCFailure.invalidMessage
            }
            data.append(value)
        }
        let response = try BackendXPCCodec.decode(BackendXPCResponse.self, from: data, limit: BackendXPCReadTransfer.maximumResultBytes)
        guard case .read = response.result else { throw BackendXPCFailure.invalidMessage }
        return response
    }

    nonisolated private static func exchange(
        _ bytes: Data, operation: BackendXPCOperation, on channel: any BackendXPCChannel
    ) async throws -> Data {
#if BACKEND_NATIVE_PROBE
        BackendNativeProbeEvents.ipc("appToService", operation.probeLabel, bytes.count)
#endif
        let reply = try await channel.exchange(bytes)
#if BACKEND_NATIVE_PROBE
        BackendNativeProbeEvents.ipc("serviceToApp", operation.probeLabel, reply.count)
#endif
        return reply
    }

    private func superseded(_ generation: BackendXPCGeneration, peer: BackendXPCPeer) -> Bool {
        guard let observedGeneration, observedGeneration.incarnation == peer.incarnation else { return false }
        return generation != observedGeneration.value && generation.epoch <= observedGeneration.value.epoch
    }

    private func validate(_ result: BackendXPCResult, for operation: BackendXPCOperation) throws {
        switch (operation, result) {
        case (.rustFixtureRead, .rustFixtureRead(let data)) where data.count <= 256 * 1024: break
        case (.rustFixtureAudit, .rustFixtureAudit), (.rustSettingsAudit, .rustFixtureAudit): break
        case (.rustSchedulerClock, .rustSchedulerAudit): break
        case (.rustViewerFiles(.audit), .rustFixtureAudit),
             (.rustViewerFiles(.bind), .acknowledged), (.rustViewerFiles(.unbind), .acknowledged),
             (.rustViewerFiles(.bindAddress), .acknowledged), (.rustViewerFiles(.closeAddress), .acknowledged): break
        case (.rustDashboard(let operation), .rustDashboard(let result)) where operation.accepts(result): break
        case (.rustOAuth(.takeSession), .rustOAuth(.session)): break
        case (.rustOAuth(.begin), .rustOAuth(.prompt)),
             (.rustOAuth(.beginGitHub), .rustOAuth(.prompt)),
             (.rustOAuth(.advance), .rustOAuth(.wait)),
             (.rustOAuth(.advance), .rustOAuth(.progress)),
             (.rustOAuth(.advance), .rustOAuth(.ready)),
             (.rustOAuth(.retire), .acknowledged),
             (.rustOAuth(.verifyAccount), .rustOAuth(.account)),
             (.rustOAuth, .rustOAuth(.expired)),
             (.rustOAuth, .rustOAuth(.accessDenied)),
             (.rustOAuth, .rustOAuth(.rejected)): break
        case (.subscribe(let scope, _), .subscribed(let subscription)) where subscription.checkpoint.scope == scope: return
        case (.configure, .configured(let cursor)) where cursor.scope == .status: return
        case (.next, .delivery), (.refresh, .acknowledged), (.unsubscribe, .acknowledged), (.cancel, .acknowledged),
             (.retireAccount, .acknowledged): return
        case (.read(let read, let expected), .read(let value, let generation)):
            guard generation == expected else { throw BackendXPCFailure.staleGeneration }
            guard read.accepts(value) else { throw BackendXPCFailure.invalidMessage }
        case (.write(let write, let expected), .written(let value, let generation)):
            guard generation == expected, write.accepts(value) else { throw BackendXPCFailure.invalidMessage }
        default: throw BackendXPCFailure.invalidMessage
        }
    }

    func observe(_ cursor: BackendXPCCursor, from peer: BackendXPCPeer) throws {
        guard connection?.id == peer.connectionID, cursor.incarnation == peer.incarnation else {
            throw BackendXPCFailure.disconnected
        }
        // Notification replay validates its own scoped generation. It cannot advance a feature request fence.
        if cursor.scope == .notifications { return }
        if let observedGeneration, observedGeneration.incarnation == cursor.incarnation,
           cursor.generation != observedGeneration.value, cursor.generation.epoch <= observedGeneration.value.epoch {
            throw BackendXPCFailure.staleGeneration
        }
        observedGeneration = (cursor.incarnation, cursor.generation)
    }

    func disconnect() {
        if let connection { lost(connection.id) }
    }

    func shutdown() {
        stopped = true
        disconnect()
    }

    private func lost(_ id: UUID) {
        guard let connection, connection.id == id else { return }
        self.connection = nil
        connection.verification.cancel()
        connection.channel.invalidate()
    }
}
