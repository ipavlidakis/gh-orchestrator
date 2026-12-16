import Foundation

struct BackendXPCReadTransfer: Codable, Equatable, Sendable {
    static let maximumResultBytes = 16 * 1024 * 1024
    static let chunkBytes = 256 * 1024

    let size: Int
    let generation: BackendXPCGeneration
    let firstChunk: Data
}

/// Retains a read result on exactly one physical connection. No operation is repeated for its chunks.
struct BackendXPCReadTransfers {
    struct Viewer: Equatable {
        let address: BackendXPCAddress
        let binding: UUID
    }

    private struct Entry {
        let data: Data
        let generation: BackendXPCGeneration
        let viewer: Viewer?
        let expires: ContinuousClock.Instant
        var next: Int
    }

    private var entries: [UUID: Entry] = [:]
    private var retainedBytes = 0

    mutating func begin(_ data: Data, id: UUID, generation: BackendXPCGeneration, viewer: Viewer? = nil) throws -> BackendXPCReadTransfer {
        discardExpired()
        guard entries[id] == nil, entries.count < 8, data.count > BackendXPCCodec.maximumMessageBytes,
              data.count <= BackendXPCReadTransfer.maximumResultBytes - retainedBytes else {
            throw BackendXPCFailure.capacityExceeded
        }
        let next = BackendXPCReadTransfer.chunkBytes
        entries[id] = Entry(data: data, generation: generation, viewer: viewer, expires: .now + .seconds(30), next: next)
        retainedBytes += data.count
        return BackendXPCReadTransfer(size: data.count, generation: generation, firstChunk: Data(data.prefix(next)))
    }

    mutating func next(id: UUID, offset: Int, generation: BackendXPCGeneration) throws -> Data {
        discardExpired()
        guard var entry = entries[id] else { throw BackendXPCFailure.expiredReference }
        guard entry.generation == generation else {
            cancel(id)
            throw BackendXPCFailure.staleGeneration
        }
        guard offset == entry.next else { throw BackendXPCFailure.invalidMessage }
        let end = min(offset + BackendXPCReadTransfer.chunkBytes, entry.data.count)
        let chunk = entry.data.subdata(in: offset..<end)
        if end == entry.data.count {
            cancel(id)
        } else {
            entry.next = end
            entries[id] = entry
        }
        return chunk
    }

    mutating func cancel(_ id: UUID) {
        if let entry = entries.removeValue(forKey: id) { retainedBytes -= entry.data.count }
    }

    func viewer(of id: UUID) -> Viewer? { entries[id]?.viewer }

    mutating func retire(_ viewer: Viewer) {
        for id in entries.keys.filter({ entries[$0]?.viewer == viewer }) { cancel(id) }
    }

    mutating func retain(generation: BackendXPCGeneration) {
        for id in entries.keys.filter({ entries[$0]?.generation != generation }) { cancel(id) }
    }

    private mutating func discardExpired() {
        let now = ContinuousClock.now
        for id in entries.keys.filter({ (entries[$0]?.expires ?? now) <= now }) { cancel(id) }
    }
}
