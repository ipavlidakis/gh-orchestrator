import Foundation

/// Holds one consumer's checkpoint across physical reconnects. Call `synchronize` to establish a
/// baseline, then use `wait: true` to receive new state without a GitHub read or a busy poll.
actor BackendXPCSubscriptionClient {
    struct State: Codable, Sendable {
        let checkpoint: BackendXPCCursor
        let snapshot: BackendXPCSnapshot?
        let notifications: [BackendXPCNotification]
        let changed: Bool
        let dashboardRefreshedAt: Date?
    }

    private let client: BackendXPCClient
    private let ready: @Sendable () async throws -> BackendXPCPeer
    private var replay: BackendXPCReplay
    private var active: (peer: BackendXPCPeer, id: UUID)?
    private var busy = false
    private var closed = false

    init(
        client: BackendXPCClient, scope: BackendXPCScope,
        ready: (@Sendable () async throws -> BackendXPCPeer)? = nil
    ) {
        self.client = client
        self.ready = ready ?? { try await client.ready() }
        replay = BackendXPCReplay(scope: scope)
    }

    var snapshot: BackendXPCSnapshot? { replay.snapshot }
    var checkpoint: BackendXPCCursor? { replay.cursor }

    func synchronizeState(wait: Bool, on peer: BackendXPCPeer) async throws -> State {
        let (outcome, checkpoint, candidate) = try await synchronize(wait: wait, on: peer)
        switch outcome {
        case .kept:
            return State(
                checkpoint: checkpoint, snapshot: candidate.snapshot, notifications: [], changed: false,
                dashboardRefreshedAt: candidate.dashboardRefreshedAt
            )
        case .changed(let notifications):
            return State(
                checkpoint: checkpoint, snapshot: candidate.snapshot, notifications: notifications, changed: true,
                dashboardRefreshedAt: candidate.dashboardRefreshedAt
            )
        case .resyncRequired: throw BackendXPCFailure.invalidMessage
        }
    }

    func synchronize(wait: Bool = false) async throws -> BackendXPCReplay.Applied {
        try await synchronize(wait: wait, on: nil).0
    }

    private func synchronize(
        wait: Bool, on pinnedPeer: BackendXPCPeer?
    ) async throws -> (BackendXPCReplay.Applied, BackendXPCCursor, BackendXPCReplay) {
        guard !closed else { throw BackendXPCFailure.cancelled }
        guard !busy else { throw BackendXPCFailure.alreadySubmitted }
        busy = true
        defer { busy = false }
        let peer: BackendXPCPeer
        if let pinnedPeer {
            peer = pinnedPeer
        } else {
            peer = try await ready()
        }
        guard !closed else { throw BackendXPCFailure.cancelled }
        let delivery: BackendXPCDelivery
#if BACKEND_NATIVE_PROBE
        let previousPeer = active?.peer
#endif
        if let active, active.peer == peer {
            delivery = try await next(active.id, after: replay.cursor, wait: wait, peer: peer)
        } else {
            let response = try await client.send(.subscribe(scope: replay.scope, after: replay.cursor), on: peer)
            guard case .subscribed(let subscription) = response else { throw BackendXPCFailure.invalidMessage }
            if closed {
                _ = try? await client.send(.unsubscribe(subscription.id), on: peer)
                throw BackendXPCFailure.cancelled
            }
            active = (peer, subscription.id)
            delivery = subscription.delivery
        }
        var candidate = replay
        var outcome = candidate.apply(delivery, from: peer)
        if outcome == .resyncRequired, let active, !closed {
            let baseline = try await next(active.id, after: nil, wait: false, peer: peer)
            outcome = candidate.apply(baseline, from: peer)
        }
        guard outcome != .resyncRequired, let cursor = candidate.cursor else { throw BackendXPCFailure.invalidMessage }
        try await client.observe(cursor, from: peer)
        guard !closed else { throw BackendXPCFailure.cancelled }
        try Task.checkCancellation()
#if BACKEND_NATIVE_PROBE
        let retainedDashboard = previousPeer?.incarnation == peer.incarnation
            && previousPeer?.connectionID != peer.connectionID
            && replay.cursor == cursor && delivery == .events([])
#endif
        replay = candidate
#if BACKEND_NATIVE_PROBE
        if case .dashboard = replay.scope, retainedDashboard {
            BackendNativeProbeEvents.dashboardResubscribed(feed: ObjectIdentifier(self), peer: peer, checkpoint: cursor)
        }
#endif
        return (outcome, cursor, candidate)
    }

    private func next(_ id: UUID, after: BackendXPCCursor?, wait: Bool, peer: BackendXPCPeer) async throws -> BackendXPCDelivery {
        let response = try await client.send(.next(subscription: id, after: after, wait: wait), on: peer)
        guard case .delivery(let delivery) = response else { throw BackendXPCFailure.invalidMessage }
        return delivery
    }

    func close() async {
        closed = true
        guard let active else { return }
        self.active = nil
        _ = try? await client.send(.unsubscribe(active.id), on: active.peer)
    }
}
