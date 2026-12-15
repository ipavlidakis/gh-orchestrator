#if RUST_BACKEND_BRIDGE
import Foundation
import GitHubCore

/// The fixture submits the same scoped viewer read and produces the existing v2 DTO.
enum RustBackendViewerFilesCodec {
    enum Reply {
        case bind
        case files
        case patch(BackendXPCViewerPatchTransfers.Key)
    }

    private struct FilesEnvelope: Decodable {
        struct Content: Decodable {
            struct Repository: Decodable { let pullRequest: PRDiffSnapshot }
            let repository: Repository
        }
        let data: Content
    }

    static func encode(
        _ operation: BackendXPCViewerRead, generation: BackendXPCGeneration
    ) throws -> (code: UInt32, bytes: Data, reply: Reply) {
        var bytes = Data()
        withUnsafeBytes(of: generation.configuration.uuid) { bytes.append(contentsOf: $0) }
        withUnsafeBytes(of: generation.epoch.bigEndian) { bytes.append(contentsOf: $0) }
        switch operation.operation {
        case .files(let after):
            if let after {
                bytes.append(1)
                try append(after, to: &bytes)
            } else {
                bytes.append(0)
            }
            return (UInt32(GH_BRIDGE_VIEWER_CATALOG), bytes, .files)
        case .patchPage(let page, offset: 0):
            guard let address = operation.address.viewerAddress, (1...30).contains(page.number) else {
                throw BackendXPCFailure.invalidMessage
            }
            bytes.append(UInt8(page.number))
            try append(page.revision.id, to: &bytes)
            try append(page.revision.baseRefOid, to: &bytes)
            try append(page.revision.headRefOid, to: &bytes)
            return (UInt32(GH_BRIDGE_VIEWER_PATCH), bytes, .patch(.init(address: address, page: page, generation: generation)))
        default:
            throw BackendXPCFailure.unavailable
        }
    }

    static func files(_ bytes: Data) throws -> PRDiffSnapshot {
        try BackendXPCCodec.decode(FilesEnvelope.self, from: bytes, limit: Int(GH_BRIDGE_MAX_BODY)).data.repository.pullRequest
    }

    static func patch(_ bytes: Data) throws -> Data {
        let patches = try BackendXPCCodec.decode([PRDiffPatch].self, from: bytes, limit: Int(GH_BRIDGE_MAX_BODY))
        return try BackendXPCCodec.encode(patches, limit: BackendXPCViewerPatchPage.maximumBytes)
    }

    static func loopbackURL(target: String, post: Bool, port: UInt16) -> URL? {
        if post {
            guard target == "/graphql" else { return nil }
        } else {
            let prefix = "/repos/fixture/project/pulls/1/files?per_page=100&page="
            guard target.hasPrefix(prefix), let page = Int(target.dropFirst(prefix.count)),
                  (1...30).contains(page), target == prefix + String(page) else { return nil }
        }
        return URL(string: "http://127.0.0.1:\(port)\(target)")
    }

    private static func append(_ value: String, to bytes: inout Data) throws {
        guard let count = UInt16(exactly: value.utf8.count),
              bytes.count + 2 + Int(count) <= GH_BRIDGE_MAX_DASHBOARD_INPUT else {
            throw BackendXPCFailure.capacityExceeded
        }
        withUnsafeBytes(of: count.bigEndian) { bytes.append(contentsOf: $0) }
        bytes.append(contentsOf: value.utf8)
    }
}
#endif
