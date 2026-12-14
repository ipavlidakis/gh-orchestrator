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
    private struct Entry {
        let data: Data
        let generation: BackendXPCGeneration
        let expires: ContinuousClock.Instant
        var next: Int
    }

    private var entries: [UUID: Entry] = [:]
    private var retainedBytes = 0

    mutating func begin(_ data: Data, id: UUID, generation: BackendXPCGeneration) throws -> BackendXPCReadTransfer {
        discardExpired()
        guard entries[id] == nil, entries.count < 8, data.count > BackendXPCCodec.maximumMessageBytes,
              data.count <= BackendXPCReadTransfer.maximumResultBytes - retainedBytes else {
            throw BackendXPCFailure.capacityExceeded
        }
        let next = BackendXPCReadTransfer.chunkBytes
        entries[id] = Entry(data: data, generation: generation, expires: .now + .seconds(30), next: next)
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

    mutating func retain(generation: BackendXPCGeneration) {
        for id in entries.keys.filter({ entries[$0]?.generation != generation }) { cancel(id) }
    }

    private mutating func discardExpired() {
        let now = ContinuousClock.now
        for id in entries.keys.filter({ (entries[$0]?.expires ?? now) <= now }) { cancel(id) }
    }
}
