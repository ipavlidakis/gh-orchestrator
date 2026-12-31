#if RUST_BACKEND_BRIDGE
import Foundation
import GitHubCoreModels

/// The fixture submits the same scoped viewer read and produces the existing v2 DTO.
enum RustBackendViewerFilesCodec {
    enum Reply {
        case bind
        case files
        case fileText
        case checks(BackendXPCAddress)
        case patch(BackendXPCViewerPatchTransfers.Key)
        case conversation(RustBackendViewerConversationCodec.Reply)
    }

    private struct ChecksEnvelope: Decodable {
        struct Content: Decodable {
            struct Repository: Decodable { let pullRequest: PRCheckPage }
            let repository: Repository
        }
        let data: Content
    }

    private struct FilesEnvelope: Decodable {
        struct Content: Decodable {
            struct Repository: Decodable { let pullRequest: PRDiffSnapshot }
            let repository: Repository
        }
        let data: Content
    }

    private struct FileTextEnvelope: Decodable {
        struct Content: Decodable {
            struct Repository: Decodable { let object: BackendXPCFileText? }
            let repository: Repository
        }
        let data: Content
    }

    static func address(_ address: BackendXPCAddress, generation: BackendXPCGeneration) throws -> Data {
        guard address.number > 0 else { throw BackendXPCFailure.invalidMessage }
        var bytes = Data()
        RustBackendDashboardCodec.append(generation.configuration, to: &bytes)
        RustBackendDashboardCodec.append(generation.epoch, to: &bytes)
        try append(address.owner, to: &bytes)
        try append(address.repository, to: &bytes)
        withUnsafeBytes(of: Int64(address.number).bigEndian) { bytes.append(contentsOf: $0) }
        return bytes
    }

    static func encode(
        _ operation: BackendXPCViewerRead, generation: BackendXPCGeneration
    ) throws -> (code: UInt32, bytes: Data, reply: Reply) {
        var bytes = Data()
        withUnsafeBytes(of: generation.configuration.uuid) { bytes.append(contentsOf: $0) }
        withUnsafeBytes(of: generation.epoch.bigEndian) { bytes.append(contentsOf: $0) }
        switch operation.operation {
        case .files(let after), .checks(let after):
            if let after {
                bytes.append(1)
                try append(after, to: &bytes)
            } else {
                bytes.append(0)
            }
            if case .checks = operation.operation {
                return (UInt32(GH_BRIDGE_VIEWER_CHECKS), bytes, .checks(operation.address))
            }
            return (UInt32(GH_BRIDGE_VIEWER_CATALOG), bytes, .files)
        case .fileText(let path, let head):
            try append(path, to: &bytes)
            try append(head, to: &bytes)
            return (UInt32(GH_BRIDGE_VIEWER_FILE_TEXT), bytes, .fileText)
        case .patchPage(let page, offset: 0):
            guard let address = operation.address.viewerAddress, (1...30).contains(page.number) else {
                throw BackendXPCFailure.invalidMessage
            }
            bytes.append(UInt8(page.number))
            try append(page.revision.id, to: &bytes)
            try append(page.revision.baseRefOid, to: &bytes)
            try append(page.revision.headRefOid, to: &bytes)
            if let commit = page.commit { try append(commit, to: &bytes) }
            return (UInt32(GH_BRIDGE_VIEWER_PATCH), bytes, .patch(.init(address: address, page: page, generation: generation)))
        default:
            throw BackendXPCFailure.unavailable
        }
    }

    static func files(_ bytes: Data) throws -> PRDiffSnapshot {
        try BackendXPCCodec.decode(FilesEnvelope.self, from: bytes, limit: Int(GH_BRIDGE_MAX_LARGE_BODY)).data.repository.pullRequest
    }

    static func checks(
        _ bytes: Data, address: BackendXPCAddress, generation: BackendXPCGeneration, incarnation: UUID
    ) throws -> BackendXPCViewerCheckPage {
        let id: UUID?
        let prefix: Int
        switch bytes.first {
        case 0:
            id = nil
            prefix = 1
        case 1 where bytes.count >= 17:
            id = bytes.dropFirst().prefix(16).withUnsafeBytes { UUID(uuid: $0.loadUnaligned(as: uuid_t.self)) }
            prefix = 17
        default:
            throw BackendXPCFailure.invalidMessage
        }
        let page = try BackendXPCCodec.decode(
            ChecksEnvelope.self, from: Data(bytes.dropFirst(prefix)), limit: Int(GH_BRIDGE_MAX_LARGE_BODY)
        ).data.repository.pullRequest
        let reference: BackendXPCReference?
        if let id {
            guard let head = page.headRefOid?.lowercased() else { throw BackendXPCFailure.invalidMessage }
            reference = BackendXPCReference(
                incarnation: incarnation, generation: generation, scope: .pullRequest(address),
                id: id, address: address, head: head, base: nil
            )
        } else {
            reference = nil
        }
        return BackendXPCViewerCheckPage(headRefOid: page.headRefOid, checks: page.checks, actionsReference: reference, rollupState: page.rollupState)
    }

    static func fileText(_ bytes: Data) throws -> BackendXPCFileText {
        try BackendXPCCodec.decode(FileTextEnvelope.self, from: bytes, limit: Int(GH_BRIDGE_MAX_LARGE_BODY))
            .data.repository.object ?? BackendXPCFileText()
    }

    static func patch(_ bytes: Data, commit: String?) throws -> Data {
        // The bridge writes commit reads in their final form.
        if commit != nil { return bytes }
        let patches = try BackendXPCCodec.decode([PRDiffPatch].self, from: bytes, limit: Int(GH_BRIDGE_MAX_PATCH_BODY))
        return try BackendXPCCodec.encode(patches, limit: BackendXPCViewerPatchPage.maximumBytes)
    }

#if !RUST_ONLY_BACKEND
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
#endif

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
