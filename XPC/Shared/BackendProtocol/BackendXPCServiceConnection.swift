import CryptoKit
import Foundation

/// One actor per accepted, signing-gated connection. Backend state lives across accepted connections.
actor BackendXPCServiceConnection {
    nonisolated let id = UUID()
    private let state: BackendXPCState
    private let versions: BackendXPCVersionRange
    private let capabilities: Set<BackendXPCCapability>
    private let session: XPCServiceSession?
    private let didClose: @Sendable () async -> Void
    private var negotiated: (version: UInt16, capabilities: Set<BackendXPCCapability>, seal: BackendXPCSeal)?
    private var receivedHello = false
    private var closed = false
    private var transfers = BackendXPCReadTransfers()
#if RUST_BACKEND_BRIDGE
    private var oauthFixture: RustOAuthFixture?
#endif

    init(
        state: BackendXPCState,
        versions: BackendXPCVersionRange = .current,
        capabilities: Set<BackendXPCCapability> = BackendXPCCapability.ordinary,
        session: XPCServiceSession? = nil,
        didClose: @escaping @Sendable () async -> Void = {}
    ) {
        self.state = state
        self.versions = versions
        self.capabilities = capabilities
        self.session = session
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
        let requested = Set(hello.capabilities.compactMap(BackendXPCCapability.init(rawValue:)))
        let fixtures = requested.intersection(BackendXPCCapability.rustFixtures)
        var enabled = fixtures.isEmpty ? capabilities.intersection(requested).subtracting(BackendXPCCapability.rustFixtures) : []
        enabled.remove(.rustActionsLogPreviewFixture)
        enabled.remove(.rustDashboardDetailsFixture)
        enabled.remove(.rustViewerFreshReadsFixture)
        enabled.remove(.rustViewerWritesFixture)
        enabled.remove(.rustActionsWritesFixture)
#if RUST_BACKEND_BRIDGE
        if fixtures == [.rustOAuthFixture], let session, await state.prepareRustOAuthFixture(id, session: session) {
            oauthFixture = RustOAuthFixture(session: session)
            enabled = [.rustOAuthFixture]
        } else if fixtures.count == 1, let fixture = fixtures.first, fixture != .rustOAuthFixture,
                  session != nil, await state.prepareRustFixture(
                    dashboard: fixture == .rustDashboardFixture, settings: fixture == .rustSettingsFixture,
                    viewerFiles: fixture == .rustViewerFilesFixture, dashboardActions: fixture == .rustDashboardActionsFixture,
                    viewerActions: fixture == .rustViewerActionsFixture,
                    viewerConversation: fixture == .rustViewerConversationFixture,
                    scheduler: fixture == .rustSchedulerFixture
                  ) {
            enabled = requested.intersection([fixture, .scopedState])
            if fixture == .rustSettingsFixture { enabled.formUnion(requested.intersection([.repositories])) }
        }
        if !enabled.isDisjoint(with: [
            .rustDashboardFixture, .rustViewerFilesFixture, .rustDashboardActionsFixture, .rustViewerActionsFixture,
            .rustViewerConversationFixture, .rustSchedulerFixture
        ]) {
            enabled.formUnion(requested.intersection([.dashboard, .lifecycle]))
        }
        if !enabled.isDisjoint(with: [.rustViewerFilesFixture, .rustViewerActionsFixture, .rustViewerConversationFixture]) {
            enabled.formUnion(requested.intersection([.pullRequests]))
        }
        if !enabled.isDisjoint(with: [.rustDashboardActionsFixture, .rustViewerActionsFixture]) {
            enabled.formUnion(requested.intersection([.actions]))
            if enabled.contains(.actions), requested.contains(.rustActionsWritesFixture) {
                enabled.insert(.rustActionsWritesFixture)
            }
            if enabled.contains(.actions), requested.contains(.rustActionsLogPreviewFixture) {
                enabled.insert(.rustActionsLogPreviewFixture)
            }
        }
        if enabled.contains(.rustDashboardActionsFixture), enabled.contains(.dashboard),
           requested.contains(.rustDashboardDetailsFixture) {
            enabled.insert(.rustDashboardDetailsFixture)
        }
        if enabled.contains(.rustViewerConversationFixture), enabled.contains(.pullRequests),
           requested.contains(.rustViewerFreshReadsFixture) {
            enabled.insert(.rustViewerFreshReadsFixture)
            if chosen == 2, requested.contains(.rustViewerWritesFixture) {
                enabled.insert(.rustViewerWritesFixture)
            }
        }
#endif
        guard !closed else { return nil }
        if fixtures.isEmpty || !enabled.isEmpty {
            session?.authorizeHandshake(
                rustFixture: !enabled.isDisjoint(with: BackendXPCCapability.rustFixtures.subtracting([.rustOAuthFixture])),
                rustOAuthFixture: enabled.contains(.rustOAuthFixture)
            )
        }
        negotiated = (chosen, enabled, seal)
        return try? BackendXPCCodec.encode(BackendXPCHelloReply(
            nonce: hello.nonce, version: chosen, capabilities: enabled.map(\.rawValue).sorted(),
            incarnation: state.incarnation, publicKey: privateKey.publicKey.rawRepresentation
        ))
    }

    var usesRustDashboardFixture: Bool { negotiated?.capabilities.contains(.rustDashboardFixture) == true }
    var usesRustSettingsFixture: Bool { negotiated?.capabilities.contains(.rustSettingsFixture) == true }
    var usesRustViewerFilesFixture: Bool { negotiated?.capabilities.contains(.rustViewerFilesFixture) == true }
    var usesRustDashboardActionsFixture: Bool { negotiated?.capabilities.contains(.rustDashboardActionsFixture) == true }
    var usesRustSchedulerFixture: Bool { negotiated?.capabilities.contains(.rustSchedulerFixture) == true }
    var usesRustDashboardDetailsFixture: Bool { negotiated?.capabilities.contains(.rustDashboardDetailsFixture) == true }
    var usesRustViewerActionsFixture: Bool { negotiated?.capabilities.contains(.rustViewerActionsFixture) == true }
    var usesRustViewerConversationFixture: Bool { negotiated?.capabilities.contains(.rustViewerConversationFixture) == true }
    var usesRustViewerFreshReadsFixture: Bool { negotiated?.capabilities.contains(.rustViewerFreshReadsFixture) == true }
    var usesRustViewerWritesFixture: Bool { negotiated?.capabilities.contains(.rustViewerWritesFixture) == true }
    var usesRustActionsWritesFixture: Bool { negotiated?.capabilities.contains(.rustActionsWritesFixture) == true }
    var usesRustActionsLogPreviewFixture: Bool { negotiated?.capabilities.contains(.rustActionsLogPreviewFixture) == true }

    func exchange(_ bytes: Data) async -> Data? {
        guard !closed, let negotiated,
              let request = try? negotiated.seal.decode(BackendXPCRequest.self, from: bytes, as: .request) else { return nil }
        var outcome: BackendXPCResult
        if request.version != negotiated.version {
            outcome = .failed(.incompatibleVersion)
        } else if !request.operation.isAvailable(to: negotiated.capabilities) {
            outcome = .failed(.unavailable)
        } else {
            outcome = await dispatch(request, capabilities: negotiated.capabilities)
        }
        guard !closed else { return nil }
        let response = BackendXPCResponse(
            id: request.id, version: negotiated.version, incarnation: state.incarnation, result: outcome
        )
#if RUST_BACKEND_BRIDGE
        if negotiated.capabilities.contains(.rustOAuthFixture), let session {
            return try? session.withCurrentRustOAuthFixture {
                encode(response, seal: negotiated.seal, request: request, capabilities: negotiated.capabilities)
            }
        }
#endif
        return encode(response, seal: negotiated.seal, request: request, capabilities: negotiated.capabilities)
    }

    private func dispatch(_ request: BackendXPCRequest, capabilities: Set<BackendXPCCapability>) async -> BackendXPCResult {
#if RUST_BACKEND_BRIDGE
        if capabilities.contains(.rustOAuthFixture), let oauthFixture {
            return await oauthFixture.dispatch(request)
        }
#endif
        if case .readTransferChunk(let transfer, let offset) = request.operation {
            return await transferChunk(transfer, offset: offset)
        }
        if case .cancel(let id) = request.operation { transfers.cancel(id) }
        var outcome: BackendXPCResult
#if RUST_BACKEND_BRIDGE
        if !capabilities.isDisjoint(with: BackendXPCCapability.rustFixtures.subtracting([.rustOAuthFixture])) {
            outcome = await state.dispatchRustFixture(
                request, connection: id, dashboard: capabilities.contains(.rustDashboardFixture),
                settings: capabilities.contains(.rustSettingsFixture),
                viewerFiles: capabilities.contains(.rustViewerFilesFixture),
                dashboardActions: capabilities.contains(.rustDashboardActionsFixture),
                viewerActions: capabilities.contains(.rustViewerActionsFixture),
                actionsLogs: capabilities.contains(.rustActionsLogPreviewFixture),
                viewerConversation: capabilities.contains(.rustViewerConversationFixture),
                dashboardDetails: capabilities.contains(.rustDashboardDetailsFixture),
                viewerFreshReads: capabilities.contains(.rustViewerFreshReadsFixture),
                scheduler: capabilities.contains(.rustSchedulerFixture),
                actionsWrites: capabilities.contains(.rustActionsWritesFixture),
                viewerWrites: capabilities.contains(.rustViewerWritesFixture)
            )
        } else {
            outcome = await state.dispatch(request, connection: id)
        }
#else
        outcome = await state.dispatch(request, connection: id)
#endif
        // A wait can finish after the private session expires or a newer connection supersedes it.
        if !request.operation.retiresAccount, outcome.isSuccessful, let failure = await connectionFailure() {
            outcome = .failed(request.operation.isWrite ? .uncertain(command: request.id) : failure)
        }
        switch outcome {
        case .configured(let cursor): transfers.retain(generation: cursor.generation)
        case .failed(.signedOut), .failed(.disconnected): transfers = BackendXPCReadTransfers()
        default: break
        }
        return outcome
    }

    private func encode(
        _ response: BackendXPCResponse, seal: BackendXPCSeal, request: BackendXPCRequest,
        capabilities: Set<BackendXPCCapability>
    ) -> Data? {
        do {
            if case .read(_, let generation) = response.result, capabilities.contains(.readTransfers) {
                let data = try BackendXPCCodec.encode(response, limit: BackendXPCReadTransfer.maximumResultBytes)
                if data.count <= BackendXPCCodec.maximumMessageBytes {
                    return try seal.seal(data, as: .reply)
                }
                let transfer = try transfers.begin(data, id: request.id, generation: generation)
                return try seal.encode(BackendXPCResponse(
                    id: request.id, version: response.version, incarnation: state.incarnation, result: .readTransfer(transfer)
                ), as: .reply)
            }
            return try seal.encode(response, as: .reply)
        } catch {
            let failure: BackendXPCFailure = request.operation.isWrite
                ? .uncertain(command: request.id) : (error as? BackendXPCFailure ?? .responseTooLarge)
            return try? seal.encode(BackendXPCResponse(
                id: request.id, version: response.version, incarnation: state.incarnation, result: .failed(failure)
            ), as: .reply)
        }
    }

    private func transferChunk(_ transfer: UUID, offset: Int) async -> BackendXPCResult {
        if let failure = await connectionFailure() {
            transfers.cancel(transfer)
            return .failed(failure)
        }
        let generation = await state.generation
        guard !closed else { return .failed(.disconnected) }
        do {
            return .readTransferChunk(try transfers.next(id: transfer, offset: offset, generation: generation))
        } catch let failure as BackendXPCFailure {
            return .failed(failure)
        } catch {
            return .failed(.invalidMessage)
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
        transfers = BackendXPCReadTransfers()
#if RUST_BACKEND_BRIDGE
        await oauthFixture?.close()
        oauthFixture = nil
#endif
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
