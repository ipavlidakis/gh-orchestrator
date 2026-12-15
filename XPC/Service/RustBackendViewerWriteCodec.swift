#if RUST_BACKEND_BRIDGE
import Foundation
import GitHubCore

/// Carries the sealed command to Rust and projects accepted Rust values into v2.
enum RustBackendViewerWriteCodec {
    enum Reply {
        case acknowledged, comment
    }

    static func encode(
        _ operation: BackendXPCViewerWrite.Operation, generation: BackendXPCGeneration, command: UUID
    ) throws -> (code: UInt32, bytes: Data, reply: Reply) {
        var bytes = Data()
        RustBackendDashboardCodec.append(generation.configuration, to: &bytes)
        RustBackendDashboardCodec.append(generation.epoch, to: &bytes)
        RustBackendDashboardCodec.append(command, to: &bytes)
        switch operation {
        case .setFileViewed(let path, let viewed, let revision):
            try text(path, to: &bytes)
            bytes.append(viewed ? 1 : 0)
            try text(revision.id, to: &bytes)
            try text(revision.baseRefOid, to: &bytes)
            try text(revision.headRefOid, to: &bytes)
            return (UInt32(GH_BRIDGE_VIEWER_WRITE_FILE), bytes, .acknowledged)
        case .updateComment(let target, let body, let version):
            bytes.append(target.kind == .issue ? 0 : 1)
            try text(target.id, to: &bytes)
            try text(target.pullRequestID, to: &bytes)
            try text(body, to: &bytes)
            try text(version.body, to: &bytes)
            if let date = version.lastEditedAt {
                guard let (seconds, nanos) = RustBackendSettingsCodec.timeParts(date) else {
                    throw BackendXPCFailure.invalidMessage
                }
                bytes.append(1)
                withUnsafeBytes(of: seconds.bigEndian) { bytes.append(contentsOf: $0) }
                withUnsafeBytes(of: nanos.bigEndian) { bytes.append(contentsOf: $0) }
            } else {
                bytes.append(0)
            }
            guard bytes.count <= GH_BRIDGE_MAX_BODY else { throw BackendXPCFailure.capacityExceeded }
            return (UInt32(GH_BRIDGE_VIEWER_WRITE_EDIT), bytes, .comment)
        default:
            throw BackendXPCFailure.unavailable
        }
    }

    static func decode(_ reply: Reply, bytes: Data) throws -> BackendXPCViewerWriteResult {
        switch reply {
        case .acknowledged:
            guard bytes.isEmpty else { throw BackendXPCFailure.invalidMessage }
            return .acknowledged
        case .comment:
            var input = RustBackendSettingsCodec.Input(bytes)
            let fields: [String: Any] = try commentFields(&input)
            guard input.remaining == 0 else { throw BackendXPCFailure.invalidMessage }
            let decoder = JSONDecoder()
            return .comment(try decoder.decode(PRComment.self, from: JSONSerialization.data(withJSONObject: fields)))
        }
    }

    private static func commentFields(_ input: inout RustBackendSettingsCodec.Input) throws -> [String: Any] {
        var fields: [String: Any] = [:]
        fields["id"] = try text(&input)
        fields["body"] = try text(&input)
        fields["bodyHTML"] = try optionalText(&input)
        fields["url"] = try text(&input)
        fields["createdAt"] = try input.date().timeIntervalSinceReferenceDate
        if try input.flag() {
            var author: [String: String] = [:]
            author["login"] = try text(&input)
            author["avatarUrl"] = try optionalText(&input)
            author["url"] = try optionalText(&input)
            fields["author"] = author
        }
        if let review = try optionalText(&input) { fields["pullRequestReview"] = ["id": review] }
        if let parent = try optionalText(&input) { fields["pullRequest"] = ["id": parent] }
        fields["viewerDidAuthor"] = try optionalFlag(&input)
        fields["viewerCanDelete"] = try optionalFlag(&input)
        fields["viewerCanUpdate"] = try optionalFlag(&input)
        if try input.flag() { fields["lastEditedAt"] = try input.date().timeIntervalSinceReferenceDate }
        fields["viewerCanReact"] = try optionalFlag(&input)
        if try input.flag() {
            let count = Int(try input.byte())
            fields["reactionGroups"] = try input.rows(count, minimum: 10) { input in
                let index = Int(try input.byte())
                let content = PRReactionContent.allCases
                guard content.indices.contains(index) else { throw BackendXPCFailure.invalidMessage }
                return [
                    "content": content[index].rawValue,
                    "viewerHasReacted": try input.flag(),
                    "reactors": ["totalCount": try input.integer(Int64.self)]
                ] as [String: Any]
            }
        }
        return fields
    }

    private static func text(_ value: String, to bytes: inout Data) throws {
        guard let count = UInt32(exactly: value.utf8.count),
              bytes.count + MemoryLayout<UInt32>.size + Int(count) <= GH_BRIDGE_MAX_BODY else {
            throw BackendXPCFailure.capacityExceeded
        }
        withUnsafeBytes(of: count.bigEndian) { bytes.append(contentsOf: $0) }
        bytes.append(contentsOf: value.utf8)
    }

    private static func text(_ input: inout RustBackendSettingsCodec.Input) throws -> String {
        let count = Int(try input.integer(UInt32.self))
        guard let value = String(data: try input.take(count), encoding: .utf8) else { throw BackendXPCFailure.invalidMessage }
        return value
    }

    private static func optionalText(_ input: inout RustBackendSettingsCodec.Input) throws -> String? {
        try input.flag() ? text(&input) : nil
    }

    private static func optionalFlag(_ input: inout RustBackendSettingsCodec.Input) throws -> Bool? {
        switch try input.byte() {
        case 0: nil
        case 1: false
        case 2: true
        default: throw BackendXPCFailure.invalidMessage
        }
    }
}
#endif
