import Foundation
import GitHubCoreModels

/// Retains incomplete patch pages long enough to finish the bounded transfer.
struct BackendXPCViewerPatchTransfers {
    struct Key: Equatable {
        let address: PullRequestAddress
        let page: BackendXPCViewerPatchPage
        let generation: BackendXPCGeneration
    }

    private struct Transfer {
        let key: Key
        let bytes: Data
        let offset: Int
    }

    private let byteLimit = 64 * 1024 * 1024
    private let transferLimit = 8
    private var pending: [Transfer] = []

    mutating func start(_ key: Key, bytes: Data) -> BackendXPCViewerPatchChunk {
        pending.removeAll { $0.key == key }
        return chunk(key, bytes: bytes, offset: 0)
    }

    mutating func next(_ key: Key, offset: Int) throws -> BackendXPCViewerPatchChunk {
        guard let index = pending.firstIndex(where: { $0.key == key && $0.offset == offset }) else {
            throw BackendXPCFailure.expiredReference
        }
        let transfer = pending.remove(at: index)
        return chunk(key, bytes: transfer.bytes, offset: offset)
    }

    mutating func retire(where matches: (BackendXPCGeneration) -> Bool) {
        pending.removeAll { matches($0.key.generation) }
    }

    func contains(_ key: Key) -> Bool { pending.contains { $0.key == key } }

    mutating func retire(_ key: Key) { pending.removeAll { $0.key == key } }

    private mutating func chunk(_ key: Key, bytes: Data, offset: Int) -> BackendXPCViewerPatchChunk {
        let end = min(offset + BackendXPCViewerPatchChunk.maximumBytes, bytes.count)
        let next = end < bytes.count ? end : nil
        if let next {
            var retained = pending.reduce(bytes.count) { $0 + $1.bytes.count }
            while pending.count >= transferLimit || retained > byteLimit {
                retained -= pending.removeFirst().bytes.count
            }
            pending.append(Transfer(key: key, bytes: bytes, offset: next))
        }
        return BackendXPCViewerPatchChunk(page: key.page, bytes: bytes.subdata(in: offset..<end), nextOffset: next)
    }
}
