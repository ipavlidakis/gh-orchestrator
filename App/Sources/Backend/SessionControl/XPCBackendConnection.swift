import Foundation

/// Prepares the app-owned session on the same connection that negotiated the ordinary protocol.
actor XPCBackendConnection: XPCBackendRequesting {
    fileprivate struct Provisioned: Sendable {
        let peer: BackendXPCPeer
        let receipt: XPCSessionBroker.Receipt
    }

    struct Context: Sendable {
        fileprivate let session: Provisioned
        let generation: BackendXPCGeneration
        let configurationID: UUID?
        var peer: BackendXPCPeer { session.peer }
        var username: String? { session.receipt.username }
    }

    private struct SessionSetup {
        let id: UUID
        let task: Task<Provisioned, Error>
    }

    private struct ContextSetup {
        let id: UUID
        let peer: BackendXPCPeer
        let task: Task<Context, Error>
    }

    private let client: BackendXPCClient
    private let broker: XPCSessionBroker
    private let makeChannel: BackendXPCClient.Factory
    private let requiredCapabilities: Set<BackendXPCCapability>
    private var provisioned: Provisioned?
    private var setup: SessionSetup?
    private var context: Context?
    private var contextSetup: ContextSetup?
    private var configuration: BackendXPCConfigurationChange?
#if FRONTEND_LOOPBACK_FIXTURE
    private var loopbackViewer: (id: UUID, peer: BackendXPCPeer, subscription: UUID)?
#endif
    private var configurationAccount: UUID?
    private var scopedConfiguration: (id: UUID, peer: BackendXPCPeer)?

    init(
        peer: XPCPeerIdentity?, broker: XPCSessionBroker, requiring capabilities: Set<BackendXPCCapability> = [],
        reportNegotiationFailures: Bool = false
    ) {
        if let peer {
            self.init(
                broker: broker, requirement: peer.requirement, requiring: capabilities,
                reportNegotiationFailures: reportNegotiationFailures
            ) {
                NSXPCConnection(serviceName: peer.identifier)
            }
        } else {
            self.init(broker: broker, requiring: capabilities) { _, _ in
                if reportNegotiationFailures { throw RustFrontendBackendFailure.helperUnavailable }
                throw BackendXPCFailure.unavailable
            }
        }
    }

    init(
        broker: XPCSessionBroker, requirement: String, requiring capabilities: Set<BackendXPCCapability> = [],
        reportNegotiationFailures: Bool = false,
        makeConnection: @escaping @Sendable () -> NSXPCConnection
    ) {
        self.init(
            broker: broker, requiring: capabilities, reportNegotiationFailures: reportNegotiationFailures
        ) { [weak broker] id, onLoss in
            BackendXPCMachConnection(
                connection: makeConnection(),
                requirement: requirement,
                interface: NSXPCInterface(with: BackendXPCServiceWire.self),
                reportSigningRejection: reportNegotiationFailures
            ) { [weak broker] in
                onLoss()
                Task { await broker?.connectionEnded(id) }
            }
        }
    }

    private init(
        broker: XPCSessionBroker, requiring capabilities: Set<BackendXPCCapability>, reportNegotiationFailures: Bool = false,
        makeChannel: @escaping BackendXPCClient.Factory
    ) {
        self.broker = broker
        self.makeChannel = makeChannel
        requiredCapabilities = capabilities
        client = BackendXPCClient(
            requiredCapabilities: capabilities, distinguishMissingCapabilities: reportNegotiationFailures, factory: makeChannel
        )
    }

#if RUST_BACKEND_FIXTURE_APP
    init(broker: XPCSessionBroker, dashboardFixtureClient: BackendXPCClient, makeChannel: @escaping BackendXPCClient.Factory) {
        self.broker = broker
        self.makeChannel = makeChannel
        requiredCapabilities = []
        client = dashboardFixtureClient
    }
#endif

    deinit {
        setup?.task.cancel()
        contextSetup?.task.cancel()
    }

    func status(after checkpoint: BackendXPCCursor? = nil) async throws -> BackendXPCSubscription {
        try await status(ready(), after: checkpoint)
    }

    private func status(_ current: Provisioned, after checkpoint: BackendXPCCursor?) async throws -> BackendXPCSubscription {
        try Task.checkCancellation()
        let result = try await client.send(.subscribe(scope: .status, after: checkpoint), on: current.peer)
        guard case .subscribed(let subscription) = result else { throw BackendXPCFailure.invalidMessage }
        // Release this one-shot subscription even if its caller cancels after receiving the baseline.
        await Task { [client] in
            _ = try? await client.send(.unsubscribe(subscription.id), on: current.peer)
        }.value
        try await broker.checkCurrent(current.receipt)
        try await client.observe(subscription.checkpoint, from: current.peer)
#if BACKEND_NATIVE_PROBE
        if checkpoint != nil { BackendNativeProbeEvents.reconnect("reconnectStatusVerified") }
#endif
        return subscription
    }

    func requestContext() async throws -> Context {
        while true {
            try Task.checkCancellation()
            let current = try await ready()
            let cached = context.flatMap { $0.session.peer == current.peer ? $0 : nil }
            if let configurationAccount, configurationAccount != current.receipt.accountGeneration {
                configuration = nil
                self.configurationAccount = nil
            }
            let desired = configuration
            if let cached, cached.configurationID == desired?.id { return cached }
            if let contextSetup, contextSetup.peer == current.peer {
                try await finishContext(contextSetup)
                continue
            }
            contextSetup?.task.cancel()
            let id = UUID()
            let task = Task {
                let generation: BackendXPCGeneration
                if let cached {
                    generation = cached.generation
                } else {
                    generation = try await status(current, after: nil).checkpoint.generation
                }
                guard let desired else { return Context(session: current, generation: generation, configurationID: nil) }
                let result = try await client.send(.configure(desired, generation: generation), on: current.peer)
                guard case .configured(let checkpoint) = result else { throw BackendXPCFailure.invalidMessage }
                try await client.observe(checkpoint, from: current.peer)
                try await broker.checkCurrent(current.receipt)
                return Context(session: current, generation: checkpoint.generation, configurationID: desired.id)
            }
            let setup = ContextSetup(id: id, peer: current.peer, task: task)
            contextSetup = setup
            try await finishContext(setup)
        }
    }

    /// Validate the receipt and physical peer captured by the native frontend.
    func checkCurrent(_ context: Context) async throws {
        try await broker.checkCurrent(context.session.receipt)
        guard provisioned?.peer == context.peer else { throw BackendXPCFailure.disconnected }
        try Task.checkCancellation()
    }

    private func finishContext(_ setup: ContextSetup) async throws {
        do {
            let prepared = try await setup.task.value
            if contextSetup?.id == setup.id {
                contextSetup = nil
                context = prepared
            }
        } catch {
            if contextSetup?.id == setup.id {
                contextSetup = nil
                context = nil
            }
            throw error
        }
    }

    func configure(_ configuration: BackendXPCConfigurationChange) async throws {
        self.configuration = configuration
        configurationAccount = nil
        _ = try await requestContext()
    }

    /// Apply a frontend transition on its admitted physical context. Only an acknowledged
    /// transition is eligible for replay, and only for the account that acknowledged it.
    func configure(_ change: BackendXPCConfigurationChange, in admitted: Context) async throws {
        try await checkCurrent(admitted)
        guard matchesConfiguration(admitted) else { throw BackendXPCFailure.staleGeneration }
        guard scopedConfiguration?.peer != admitted.peer, contextSetup == nil else {
            throw BackendXPCFailure.alreadySubmitted
        }
        let id = UUID()
        scopedConfiguration = (id, admitted.peer)
        defer {
            if scopedConfiguration?.id == id {
                scopedConfiguration = nil
                // The helper may have accepted the change before its reply was lost.
                // Re-read status before using this physical connection again.
                if matchesConfiguration(admitted) { context = nil }
            }
        }
        let result = try await client.send(.configure(change, generation: admitted.generation), on: admitted.peer)
        guard case .configured(let checkpoint) = result else { throw BackendXPCFailure.invalidMessage }
        try await client.observe(checkpoint, from: admitted.peer)
        try await checkCurrent(admitted)
        try Task.checkCancellation()
        guard scopedConfiguration?.id == id, matchesConfiguration(admitted) else { throw BackendXPCFailure.staleGeneration }
        configuration = change
        configurationAccount = admitted.generation.account
        context = Context(session: admitted.session, generation: checkpoint.generation, configurationID: change.id)
        scopedConfiguration = nil
    }

    private func matchesConfiguration(_ admitted: Context) -> Bool {
        context?.peer == admitted.peer && context?.generation == admitted.generation &&
            context?.configurationID == admitted.configurationID
    }

    func refreshDashboard(_ category: BackendXPCDashboardCategory, afterMutation: Bool) async throws {
        try await refreshDashboard(category, afterMutation: afterMutation, in: requestContext())
    }

    func refreshDashboard(
        _ category: BackendXPCDashboardCategory, afterMutation: Bool, in context: Context
    ) async throws {
        try await broker.checkCurrent(context.session.receipt)
        _ = try await client.send(
            .refresh(category, generation: context.generation, afterMutation: afterMutation), on: context.session.peer
        )
    }

    func makeSubscription(for scope: BackendXPCScope) -> BackendXPCSubscriptionClient {
        BackendXPCSubscriptionClient(client: client, scope: scope) { [weak self] in
            guard let self else { throw BackendXPCFailure.disconnected }
            return try await self.requestContext().session.peer
        }
    }

    func isCurrentNotificationPeer(_ checkpoint: BackendXPCCursor) async -> Bool {
        guard let current = provisioned, current.peer.incarnation == checkpoint.incarnation,
              current.receipt.accountGeneration == checkpoint.generation.account,
              (try? await broker.checkCurrent(current.receipt)) != nil else { return false }
        return provisioned?.peer == current.peer
    }

    func read(_ operation: BackendXPCRead) async throws -> BackendXPCReadResult {
        try await read(operation, in: requestContext())
    }

    func write(_ operation: BackendXPCWrite, id: UUID) async throws -> BackendXPCWriteResult {
        try await write(operation, id: id, in: requestContext())
    }

    func read(_ operation: BackendXPCRead, in context: Context) async throws -> BackendXPCReadResult {
        let session = context.session
        try await broker.checkCurrent(session.receipt)
        let result = try await client.send(.read(operation, generation: context.generation), on: session.peer)
        try await broker.checkCurrent(session.receipt)
        guard case .read(let value, _) = result else { throw BackendXPCFailure.invalidMessage }
        return value
    }

    func write(_ operation: BackendXPCWrite, id: UUID, in context: Context) async throws -> BackendXPCWriteResult {
        let session = context.session
        try await broker.checkCurrent(session.receipt)
        let result = try await client.send(.write(operation, generation: context.generation), id: id, on: session.peer)
        guard (try? await broker.checkCurrent(session.receipt)) != nil else {
            throw BackendXPCFailure.uncertain(command: id)
        }
        guard case .written(let value, _) = result else { throw BackendXPCFailure.uncertain(command: id) }
        return value
    }

    func bindViewer(address: BackendXPCAddress, viewer: UUID, in context: Context) async throws {
        let session = context.session
        try await broker.checkCurrent(session.receipt)
#if FRONTEND_LOOPBACK_FIXTURE
        let subscription = try await bindFixtureViewer(address: address, in: context)
        loopbackViewer = (viewer, session.peer, subscription)
#else
        let operation = BackendXPCRustViewerFilesOperation.bindAddress(address: address, viewer: viewer, generation: context.generation)
        guard case .acknowledged = try await client.send(.rustViewerFiles(operation), on: session.peer) else {
            throw BackendXPCFailure.invalidMessage
        }
        try await broker.checkCurrent(session.receipt)
#endif
    }

    func closeViewer(address: BackendXPCAddress, viewer: UUID, in context: Context) async {
        let session = context.session
        guard (try? await broker.checkCurrent(session.receipt)) != nil else { return }
#if FRONTEND_LOOPBACK_FIXTURE
        guard let binding = loopbackViewer, binding.id == viewer, binding.peer == session.peer else { return }
        loopbackViewer = nil
        _ = try? await client.send(.rustViewerFiles(.unbind), on: session.peer)
        _ = try? await client.send(.unsubscribe(binding.subscription), on: session.peer)
#else
        let operation = BackendXPCRustViewerFilesOperation.closeAddress(address: address, viewer: viewer, generation: context.generation)
        _ = try? await client.send(.rustViewerFiles(operation), on: session.peer)
#endif
    }

    /// End the app's session first. Then clear retained state on a verified cleanup channel.
    func signOut() async throws {
        let account = await broker.accountGeneration
        let couldHaveInstalled = provisioned != nil || setup != nil
        let result: Result<Void, Error>
        do {
            try await broker.signOut()
            result = .success(())
        } catch {
            result = .failure(error)
        }
        if couldHaveInstalled { await retireAccount(account) }
        try result.get()
    }

    /// End an installed session before its replacement authorizes. The helper admits an authorization peer only
    /// after the installed connection is gone, and an invalidated connection reaches it asynchronously.
    func retireInstalledAccount() async {
        let couldHaveInstalled = provisioned != nil || setup != nil
        await disconnect()
        if couldHaveInstalled { await retireAccount(broker.accountGeneration) }
    }

    private func retireAccount(_ account: UUID) async {
        let cleanup = BackendXPCClient(requiredCapabilities: requiredCapabilities, factory: makeChannel)
        _ = try? await cleanup.send(.retireAccount(account))
        await cleanup.shutdown()
    }

    /// Retire the physical connection. The next call must negotiate and provision again.
    func disconnect() async {
        let pending = setup
        pending?.task.cancel()
        contextSetup?.task.cancel()
        contextSetup = nil
        provisioned = nil
        context = nil
        scopedConfiguration = nil
        await client.disconnect()
        _ = await pending?.task.result
    }

#if RUST_BACKEND_RUNTIME
    /// Reads the account of a token on its own connection, before that token becomes the session.
    func accountCheckClient() async -> BackendXPCClient {
        await disconnect()
        return BackendXPCClient(
            capabilities: [], requiredCapabilities: [.accountCheck], distinguishMissingCapabilities: true, factory: makeChannel
        )
    }
#endif

#if RUST_BACKEND_FIXTURE_APP
    /// Observe the real private installation and status on the exact verified channel.
    func fixtureStatus() async throws -> (
        status: BackendXPCSubscription, receipt: XPCSessionBroker.Receipt, channel: BackendXPCMachConnection
    ) {
        let current = try await ready()
        let status = try await self.status(current, after: nil)
        guard let channel = try await client.channel(for: current.peer) as? BackendXPCMachConnection,
              channel.isCurrent else { throw BackendXPCFailure.disconnected }
        try await broker.checkCurrent(current.receipt)
        return (status, current.receipt, channel)
    }

    func frontendFixtureAudit() async throws -> BackendXPCRustFixtureAudit {
        let current = try await requestContext()
        guard current.peer.capabilities.contains(.rustIntegratedFixture),
              case .rustFixtureAudit(let audit) = try await client.send(
                  .rustFixtureAudit(account: current.generation.account), on: current.peer
              ) else { throw BackendXPCFailure.unavailable }
        try await checkCurrent(current)
        return audit
    }
#endif

    private func ready() async throws -> Provisioned {
        try Task.checkCancellation()
        if let provisioned {
            let receiptIsCurrent = (try? await broker.checkCurrent(provisioned.receipt)) != nil
            try Task.checkCancellation()
            if receiptIsCurrent {
                let peerIsCurrent = (try? await client.channel(for: provisioned.peer)) != nil
                try Task.checkCancellation()
                if peerIsCurrent, self.provisioned?.peer == provisioned.peer { return provisioned }
            }
            if self.provisioned?.peer == provisioned.peer { self.provisioned = nil }
        }
        let pending = setup ?? startSetup()
        let result = await pending.task.result
        try Task.checkCancellation()
        let current = try result.get()
        guard provisioned?.peer == current.peer else { throw BackendXPCFailure.disconnected }
        return current
    }

    private func finishSetup(_ id: UUID, with current: Provisioned?) throws {
        guard setup?.id == id else { throw BackendXPCFailure.disconnected }
        if current != nil { try Task.checkCancellation() }
        provisioned = current
        setup = nil
    }

    private func startSetup() -> SessionSetup {
        let id = UUID()
        let task = Task { [weak self, client, broker] in
            var acceptedChannel: (any BackendXPCChannel)?
            do {
                try Task.checkCancellation()
                // The old broker lease can end before the transport loss callback clears its peer.
                await client.disconnect()
                try Task.checkCancellation()
                let attempt = try await broker.beginConnection()
                try Task.checkCancellation()
                let peer = try await client.ready()
                let accepted = try await client.channel(for: peer)
                acceptedChannel = accepted
                try Task.checkCancellation()
                guard let channel = accepted as? BackendXPCMachConnection else {
                    throw BackendXPCFailure.invalidMessage
                }
#if BACKEND_NATIVE_PROBE
                BackendNativeProbeEvents.emit("peer", fields: [
                    "servicePID": channel.physicalConnection.processIdentifier, "incarnation": peer.incarnation.uuidString,
                    "connectionID": peer.connectionID.uuidString
                ])
#endif
                let privateControl = XPCVerifiedSessionConnection(
                    id: peer.connectionID, verifiedConnection: channel.physicalConnection,
                    isCurrent: { channel.isCurrent }
                )
                guard let receipt = try await broker.provision(on: privateControl, for: attempt) else {
                    throw BackendXPCFailure.signedOut
                }
                try await broker.checkCurrent(receipt)
                guard let self else { throw BackendXPCFailure.disconnected }
                let current = Provisioned(peer: peer, receipt: receipt)
                // Publish before any waiter resumes, even when the caller that started setup is gone.
                try await self.finishSetup(id, with: current)
                return current
            } catch {
                // Invalidate only the physical channel this setup negotiated.
                acceptedChannel?.invalidate()
                try? await self?.finishSetup(id, with: nil)
                throw error
            }
        }
        let pending = SessionSetup(id: id, task: task)
        setup = pending
        return pending
    }

#if FRONTEND_LOOPBACK_FIXTURE || (BACKEND_NATIVE_PROBE && RUST_BACKEND_NATIVE_PROBE)
    /// Bind an issued dashboard reference on the signed fixture peer.
    private func bindFixtureViewer(address: BackendXPCAddress, in context: Context) async throws -> UUID {
        let peer = context.session.peer
        guard peer.capabilities.contains(.rustIntegratedFixture), let configuration else {
            throw BackendXPCFailure.unavailable
        }
        let result = try await client.send(.subscribe(scope: .dashboard(configuration.configuration.category), after: nil), on: peer)
        guard case .subscribed(let subscription) = result else { throw BackendXPCFailure.invalidMessage }
        do {
            guard case .snapshot(let event) = subscription.delivery,
                  case .snapshot(.dashboard(let snapshot)) = event.update,
                  let reference = snapshot.rows.first(where: { $0.address == address })?.reference else {
                throw BackendXPCFailure.expiredReference
            }
            let result = try await client.send(.rustViewerFiles(.bind(reference: reference, subscription: subscription.id)), on: peer)
            guard result == .acknowledged else { throw BackendXPCFailure.invalidMessage }
            try await broker.checkCurrent(context.session.receipt)
            return subscription.id
        } catch {
            _ = try? await client.send(.unsubscribe(subscription.id), on: peer)
            throw error
        }
    }
#endif

#if BACKEND_NATIVE_PROBE
#if RUST_BACKEND_NATIVE_PROBE
    func probeBindViewer(address: BackendXPCAddress) async throws {
        _ = try await bindFixtureViewer(address: address, in: requestContext())
    }
#endif

    func probePeer(reportReconnectCheck: Bool = false) async throws -> (pid: Int32, peer: BackendXPCPeer) {
        let context = try await requestContext()
        let peer = context.session.peer
        guard let channel = try await client.channel(for: peer) as? BackendXPCMachConnection,
              channel.isCurrent, channel.physicalConnection.processIdentifier > 0 else {
            throw BackendXPCFailure.disconnected
        }
        if reportReconnectCheck {
            BackendNativeProbeEvents.reconnect("reconnectPeerChecked", fields: ["connectionID": peer.connectionID.uuidString])
        }
        return (channel.physicalConnection.processIdentifier, peer)
    }

    func probeShutdown() async {
        await broker.shutdown()
        await client.shutdown()
    }
#endif
}
