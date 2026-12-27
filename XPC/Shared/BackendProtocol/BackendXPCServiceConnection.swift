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
    private var accountChecker: GitHubAccountChecker?
    private var accountCheckRoute: XPCServiceSession.AccountCheckRoute?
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
#if RUST_ONLY_BACKEND
        var enabled: Set<BackendXPCCapability> = []
#if RUST_BACKEND_BRIDGE
        if requested == BackendXPCCapability.ordinary.union([.rustGitHub]),
           chosen == 2, let session, await state.prepareRustRuntime() {
            enabled = requested
            session.authorizeHandshake(transport: .rustGitHub)
        } else if requested == [.accountCheck], chosen == 2, let session,
                  await state.prepareAccountCheck(id, session: session) {
            accountCheckRoute = .gitHub
            accountChecker = GitHubAccountChecker(session: session, route: .gitHub)
            enabled = [.accountCheck]
            session.authorizeHandshake(transport: .rustGitHub, accountCheck: .gitHub)
        }
#endif
        guard !closed else { return nil }
#else
        let fixtures = requested.intersection(BackendXPCCapability.rustFixtures)
        let production = requested.intersection([.rustGitHub, .accountCheck])
        let ordinary = requested.intersection(capabilities).intersection(BackendXPCCapability.ordinary)
        var enabled = fixtures.isEmpty && production.isEmpty ? ordinary : []
#if RUST_BACKEND_BRIDGE
#if RUST_BACKEND_RUNTIME
        if fixtures.isEmpty, chosen == 2, let session {
            if production == [.accountCheck], await state.prepareAccountCheckFixture(id, session: session, production: true) {
                accountCheckRoute = .gitHub
                accountChecker = GitHubAccountChecker(session: session, route: .gitHub)
                enabled = [.accountCheck]
            } else if production == [.rustGitHub], await state.prepareRustFixture(.rustGitHub) {
                enabled = ordinary.union([.rustGitHub])
            }
        }
#endif
#if !RUST_BACKEND_RELEASE
        if production.isEmpty, fixtures == [.accountCheckFixture], let session, await state.prepareAccountCheckFixture(id, session: session) {
            accountCheckRoute = .loopback
            accountChecker = GitHubAccountChecker(session: session, route: .loopback)
            enabled = [.accountCheckFixture]
        } else if production.isEmpty, fixtures.count == 1, let fixture = fixtures.first, fixture != .accountCheckFixture,
                  fixture != .rustIntegratedFixture || chosen == 2,
                  session != nil, await state.prepareRustFixture(fixture) {
            enabled = requested.intersection([fixture, .scopedState])
            if fixture == .rustSettingsFixture { enabled.formUnion(requested.intersection([.repositories])) }
            if fixture == .rustIntegratedFixture { enabled.formUnion(requested.intersection(BackendXPCCapability.ordinary)) }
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
#endif
        guard !closed else { return nil }
        if (fixtures.isEmpty && production.isEmpty) || !enabled.isEmpty {
            let loopback = !enabled.isDisjoint(with: BackendXPCCapability.rustFixtures.subtracting([.accountCheckFixture]))
            let transport: XPCSessionMaterial.Transport = enabled.contains(.rustGitHub) ? .rustGitHub : (loopback ? .rustLoopback : .swift)
            let route: XPCServiceSession.AccountCheckRoute? = if enabled.contains(.accountCheck) { .gitHub }
                else if enabled.contains(.accountCheckFixture) { .loopback } else { nil }
            session?.authorizeHandshake(transport: transport, accountCheck: route)
        }
#endif
        negotiated = (chosen, enabled, seal)
        return try? BackendXPCCodec.encode(BackendXPCHelloReply(
            nonce: hello.nonce, version: chosen, capabilities: enabled.map(\.rawValue).sorted(),
            incarnation: state.incarnation, publicKey: privateKey.publicKey.rawRepresentation
        ))
    }

    func installSession(_ installation: XPCSessionMaterial.Installation) async -> Bool {
        guard !closed, let negotiated, let session else { return false }
        return await state.install(installation, on: session, connection: id, capabilities: negotiated.capabilities)
    }

    func exchange(_ bytes: Data) async -> Data? {
        guard !closed, let negotiated,
              let request = try? negotiated.seal.decode(BackendXPCRequest.self, from: bytes, as: .request) else { return nil }
        var viewer: BackendXPCReadTransfers.Viewer? = nil
        var outcome: BackendXPCResult
        if request.version != negotiated.version {
            outcome = .failed(.incompatibleVersion)
        } else if negotiated.capabilities.isEmpty || !request.operation.isAvailable(to: negotiated.capabilities) {
            outcome = .failed(.unavailable)
        } else {
#if RUST_BACKEND_BRIDGE
            if negotiated.capabilities.contains(.rustGitHub), case .read(.viewer(let operation), _) = request.operation,
               let binding = await state.currentRustViewer(operation.address, connection: id) {
                viewer = .init(address: operation.address, binding: binding)
            }
#endif
            outcome = await dispatch(request, capabilities: negotiated.capabilities)
#if RUST_BACKEND_BRIDGE
            if negotiated.capabilities.contains(.rustGitHub), case .read(.viewer, _) = request.operation, case .read = outcome {
                let current = if let viewer { await state.currentRustViewer(viewer.address, connection: id) == viewer.binding }
                    else { false }
                if !current { outcome = .failed(.expiredReference) }
            }
#endif
        }
        guard !closed else { return nil }
        let response = BackendXPCResponse(
            id: request.id, version: negotiated.version, incarnation: state.incarnation, result: outcome
        )
#if RUST_BACKEND_BRIDGE
        if let accountCheckRoute, let session {
            return try? session.withCurrentAccountCheck(accountCheckRoute) {
                encode(response, seal: negotiated.seal, request: request, capabilities: negotiated.capabilities)
            }
        }
#endif
        return encode(response, seal: negotiated.seal, request: request, capabilities: negotiated.capabilities, viewer: viewer)
    }

    private func dispatch(_ request: BackendXPCRequest, capabilities: Set<BackendXPCCapability>) async -> BackendXPCResult {
#if RUST_BACKEND_BRIDGE
        if let accountChecker {
            return await accountChecker.dispatch(request)
        }
#endif
#if !RUST_ONLY_BACKEND || RUST_BACKEND_BRIDGE
        if case .readTransferChunk(let transfer, let offset) = request.operation {
            return await transferChunk(transfer, offset: offset)
        }
        if case .cancel(let id) = request.operation { transfers.cancel(id) }
        var outcome: BackendXPCResult
#if RUST_ONLY_BACKEND
#if RUST_BACKEND_BRIDGE
        guard capabilities.contains(.rustGitHub) else { return .failed(.unavailable) }
        outcome = await state.dispatchRustRuntime(request, connection: id)
#endif
#else
#if RUST_BACKEND_BRIDGE
        if capabilities.contains(.rustGitHub) || !capabilities.isDisjoint(with: BackendXPCCapability.rustFixtures.subtracting([.accountCheckFixture])) {
            outcome = await state.dispatchRustFixture(request, connection: id, capabilities: capabilities)
        } else {
            outcome = await state.dispatch(request, connection: id)
        }
#else
        outcome = await state.dispatch(request, connection: id)
#endif
#endif
        // A wait can finish after the private session expires or a newer connection supersedes it.
        if !request.operation.retiresAccount, outcome.isSuccessful, let failure = await connectionFailure() {
            outcome = .failed(request.operation.isWrite ? .uncertain(command: request.id) : failure)
        }
        switch outcome {
        case .configured(let cursor): transfers.retain(generation: cursor.generation)
        case .acknowledged:
            if case .rustViewerFiles(.closeAddress(let address, let viewer, _)) = request.operation {
                transfers.retire(.init(address: address, binding: viewer))
            }
        case .failed(.signedOut), .failed(.disconnected): transfers = BackendXPCReadTransfers()
        default: break
        }
        return outcome
#else
        return .failed(.unavailable)
#endif
    }

    private func encode(
        _ response: BackendXPCResponse, seal: BackendXPCSeal, request: BackendXPCRequest,
        capabilities: Set<BackendXPCCapability>, viewer: BackendXPCReadTransfers.Viewer? = nil
    ) -> Data? {
        do {
            if case .read(_, let generation) = response.result, capabilities.contains(.readTransfers) {
                let data = try BackendXPCCodec.encode(response, limit: BackendXPCReadTransfer.maximumResultBytes)
                if data.count <= BackendXPCCodec.maximumMessageBytes {
                    return try seal.seal(data, as: .reply)
                }
                let transfer = try transfers.begin(data, id: request.id, generation: generation, viewer: viewer)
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
#if RUST_BACKEND_BRIDGE
        if let viewer = transfers.viewer(of: transfer),
           await state.currentRustViewer(viewer.address, connection: id) != viewer.binding {
            transfers.cancel(transfer)
            return .failed(.expiredReference)
        }
#endif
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
        await accountChecker?.close()
        accountChecker = nil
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
