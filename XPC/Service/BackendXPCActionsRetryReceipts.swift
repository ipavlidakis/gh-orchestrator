import Foundation

/// Remembers the outcome of an explicit retry across a reconnect to this service.
actor BackendXPCActionsRetryReceipts<Scope: Equatable & Sendable> {
    private struct Entry {
        let scope: Scope
        var inFlight = true
        var accepted = false
        var checked = false
    }

    private var entries: [UUID: Entry] = [:]
    private var order: [UUID] = []
    private let capacity = 128

    func begin(_ command: UUID, scope: Scope) throws {
        guard entries[command] == nil else { throw BackendXPCFailure.alreadySubmitted }
        if entries.count == capacity {
            guard let index = order.firstIndex(where: { entries[$0]?.inFlight == false }) else {
                throw BackendXPCFailure.capacityExceeded
            }
            entries.removeValue(forKey: order.remove(at: index))
        }
        entries[command] = Entry(scope: scope)
        order.append(command)
    }

    func finish(_ command: UUID, accepted: Bool) {
        entries[command]?.inFlight = false
        entries[command]?.accepted = accepted
    }

    func reconcile(_ command: UUID, scope: Scope, observe: @Sendable () async throws -> Void) async throws -> Bool {
        guard let entry = entries[command], entry.scope == scope else { return false }
        if entry.accepted { return true }
        guard !entry.checked else { return false }
        entries[command]?.checked = true
        try await observe()
        // A current run may have been rerun by another actor. Only our own
        // successful POST response establishes that this command was accepted.
        return entries[command]?.scope == scope && entries[command]?.accepted == true
    }

    func retire(where matches: @Sendable (Scope) -> Bool) {
        order.removeAll { id in
            guard let entry = entries[id], matches(entry.scope) else { return false }
            entries.removeValue(forKey: id)
            return true
        }
    }
}
