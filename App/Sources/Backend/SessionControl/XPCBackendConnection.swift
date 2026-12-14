import Foundation

/// Prepares the app-owned session on the same connection that negotiated the ordinary protocol.
actor XPCBackendConnection {
    private struct Provisioned: Sendable {
        let peer: BackendXPCPeer
        let receipt: XPCSessionBroker.Receipt
    }

    private let client: BackendXPCClient
    private let broker: XPCSessionBroker
    private var provisioned: Provisioned?
    private var setup: Task<Provisioned, Error>?

    init(peer: XPCPeerIdentity, broker: XPCSessionBroker) {
        self.broker = broker
        client = BackendXPCClient { id, onLoss in
            BackendXPCMachConnection(
                connection: NSXPCConnection(serviceName: peer.identifier),
                requirement: peer.requirement,
                interface: NSXPCInterface(with: BackendXPCServiceWire.self)
            ) { [weak broker] in
                onLoss()
                Task { await broker?.connectionEnded(id) }
            }
        }
    }

    deinit { setup?.cancel() }

    func status(after checkpoint: BackendXPCCursor? = nil) async throws -> BackendXPCSubscription {
        let current = try await ready()
        try Task.checkCancellation()
        let result = try await client.send(.subscribe(scope: .status, after: checkpoint), on: current.peer)
        guard case .subscribed(let subscription) = result else { throw BackendXPCFailure.invalidMessage }
        // Release this one-shot subscription even if its caller cancels after receiving the baseline.
        await Task { [client] in
            _ = try? await client.send(.unsubscribe(subscription.id), on: current.peer)
        }.value
        try await broker.checkCurrent(current.receipt)
        return subscription
    }

    /// Retire the physical connection. The next call must negotiate and provision again.
    func disconnect() async {
        let pending = setup
        pending?.cancel()
        await client.disconnect()
        _ = await pending?.result
        provisioned = nil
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
