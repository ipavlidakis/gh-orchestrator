import Foundation

/// Prepares the app-owned session on the same connection that negotiated the ordinary protocol.
actor XPCBackendConnection {
    fileprivate struct Provisioned: Sendable {
        let peer: BackendXPCPeer
        let receipt: XPCSessionBroker.Receipt
    }

    struct Context: Sendable {
        fileprivate let session: Provisioned
        let generation: BackendXPCGeneration
    }

    private let client: BackendXPCClient
    private let broker: XPCSessionBroker
    private let makeChannel: BackendXPCClient.Factory
    private var provisioned: Provisioned?
    private var setup: Task<Provisioned, Error>?
    private var context: Context?

    init(peer: XPCPeerIdentity, broker: XPCSessionBroker) {
        self.init(broker: broker, requirement: peer.requirement) {
            NSXPCConnection(serviceName: peer.identifier)
        }
    }

    init(broker: XPCSessionBroker, requirement: String, makeConnection: @escaping @Sendable () -> NSXPCConnection) {
        self.broker = broker
        let makeChannel: BackendXPCClient.Factory = { [weak broker] id, onLoss in
            BackendXPCMachConnection(
                connection: makeConnection(),
                requirement: requirement,
                interface: NSXPCInterface(with: BackendXPCServiceWire.self)
            ) { [weak broker] in
                onLoss()
                Task { await broker?.connectionEnded(id) }
            }
        }
        self.makeChannel = makeChannel
        client = BackendXPCClient(factory: makeChannel)
    }

    deinit { setup?.cancel() }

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
        return subscription
    }

    func requestContext() async throws -> Context {
        let current = try await ready()
        if let context, context.session.peer == current.peer {
            return context
        }
        let subscription = try await status(current, after: nil)
        let context = Context(session: current, generation: subscription.checkpoint.generation)
        self.context = context
        return context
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

    /// Delete the app-owned session first. Then clear retained state on a verified cleanup channel.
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
        if couldHaveInstalled {
            let cleanup = BackendXPCClient(factory: makeChannel)
            _ = try? await cleanup.send(.retireAccount(account))
            await cleanup.shutdown()
        }
        try result.get()
    }

    /// Retire the physical connection. The next call must negotiate and provision again.
    func disconnect() async {
        let pending = setup
        pending?.cancel()
        await client.disconnect()
        _ = await pending?.result
        provisioned = nil
        context = nil
    }

    private func ready() async throws -> Provisioned {
        if let provisioned {
            if (try? await broker.checkCurrent(provisioned.receipt)) != nil,
               (try? await client.channel(for: provisioned.peer)) != nil,
               self.provisioned?.peer == provisioned.peer {
                return provisioned
            }
            if self.provisioned?.peer == provisioned.peer { self.provisioned = nil }
        }
        if let setup { return try await setup.value }
        let setup = Task { [client, broker] in
            do {
                // An account change retires the broker's channel synchronously, before the
                // asynchronous transport callback necessarily clears its cached peer.
                await client.disconnect()
                let attempt = try await broker.beginConnection()
                let peer = try await client.ready()
                guard let channel = try await client.channel(for: peer) as? BackendXPCMachConnection else {
                    throw BackendXPCFailure.invalidMessage
                }
                let privateControl = XPCVerifiedSessionConnection(
                    id: peer.connectionID, verifiedConnection: channel.physicalConnection,
                    isCurrent: { channel.isCurrent }
                )
                guard let receipt = try await broker.provision(on: privateControl, for: attempt) else {
                    throw BackendXPCFailure.signedOut
                }
                return Provisioned(peer: peer, receipt: receipt)
            } catch {
                await client.disconnect()
                throw error
            }
        }
        self.setup = setup
        defer { self.setup = nil }
        let current = try await setup.value
        try await broker.checkCurrent(current.receipt)
        provisioned = current
        return current
    }
}
