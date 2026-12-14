import CryptoKit
import Foundation

/// One actor per accepted, signing-gated connection. Backend state lives across accepted connections.
actor BackendXPCServiceConnection {
    nonisolated let id = UUID()
    private let state: BackendXPCState
    private let versions: BackendXPCVersionRange
    private let capabilities: Set<BackendXPCCapability>
    private let didNegotiate: @Sendable () async -> Void
    private let didClose: @Sendable () async -> Void
    private var negotiated: (version: UInt16, capabilities: Set<BackendXPCCapability>, seal: BackendXPCSeal)?
    private var receivedHello = false
    private var closed = false

    init(
        state: BackendXPCState,
        versions: BackendXPCVersionRange = .current,
        capabilities: Set<BackendXPCCapability> = Set(BackendXPCCapability.allCases),
        didNegotiate: @escaping @Sendable () async -> Void = {},
        didClose: @escaping @Sendable () async -> Void = {}
    ) {
        self.state = state
        self.versions = versions
        self.capabilities = capabilities
        self.didNegotiate = didNegotiate
        self.didClose = didClose
    }

    func hello(_ bytes: Data) async -> Data? {
        guard !closed, !receivedHello else { return nil }
        guard let hello = try? BackendXPCCodec.decode(BackendXPCHello.self, from: bytes, limit: BackendXPCCodec.maximumHelloBytes)
        else { return nil }
        receivedHello = true
        let chosen = min(versions.maximum, hello.versions.maximum)
        guard versions.contains(chosen), hello.versions.contains(chosen) else {
            return try? BackendXPCCodec.encode(BackendXPCHelloReply(
                nonce: hello.nonce, version: nil, capabilities: [], incarnation: state.incarnation, publicKey: nil
            ))
        }
        let privateKey = Curve25519.KeyAgreement.PrivateKey()
        let seal: BackendXPCSeal
        do {
            seal = try BackendXPCSeal(
                privateKey: privateKey, peerKey: hello.publicKey, nonce: hello.nonce, incarnation: state.incarnation, version: chosen
            )
            try await state.attach(id)
        } catch { return nil }
        guard !closed else {
            await state.detach(id)
            return nil
        }
        await didNegotiate()
        guard !closed else { return nil }
        let enabled = capabilities.intersection(hello.capabilities.compactMap(BackendXPCCapability.init(rawValue:)))
        negotiated = (chosen, enabled, seal)
        return try? BackendXPCCodec.encode(BackendXPCHelloReply(
            nonce: hello.nonce, version: chosen, capabilities: enabled.map(\.rawValue).sorted(),
            incarnation: state.incarnation, publicKey: privateKey.publicKey.rawRepresentation
        ))
    }

    func exchange(_ bytes: Data) async -> Data? {
        guard !closed, let negotiated,
              let request = try? negotiated.seal.decode(BackendXPCRequest.self, from: bytes, as: .request) else { return nil }
        var outcome: BackendXPCResult
        if request.version != negotiated.version {
            outcome = .failed(.incompatibleVersion)
        } else if let capability = request.operation.capability, !negotiated.capabilities.contains(capability) {
            outcome = .failed(.unavailable)
        } else {
            outcome = await state.dispatch(request, connection: id)
            // A wait can finish after the private session expires or a newer connection supersedes it.
            if !request.operation.retiresAccount, outcome.isSuccessful, let failure = await connectionFailure() {
                outcome = .failed(request.operation.isWrite ? .uncertain(command: request.id) : failure)
            }
        }
        guard !closed else { return nil }
        let response = BackendXPCResponse(
            id: request.id, version: negotiated.version, incarnation: state.incarnation, result: outcome
        )
        do {
            return try negotiated.seal.encode(response, as: .reply)
        } catch {
            let failure: BackendXPCFailure = request.operation.isWrite ? .uncertain(command: request.id) : .responseTooLarge
            return try? negotiated.seal.encode(BackendXPCResponse(
                id: request.id, version: negotiated.version, incarnation: state.incarnation, result: .failed(failure)
            ), as: .reply)
        }
    }

    private func connectionFailure() async -> BackendXPCFailure? {
        do {
            try await state.checkConnection(id)
            return nil
        } catch let failure as BackendXPCFailure {
            return failure
        } catch {
            return .disconnected
        }
    }

    func close() async {
        guard !closed else { return }
        closed = true
        negotiated = nil
        await state.detach(id)
        await didClose()
    }
}

private extension BackendXPCResult {
    var isSuccessful: Bool {
        if case .failed = self { return false }
        return true
    }
}
