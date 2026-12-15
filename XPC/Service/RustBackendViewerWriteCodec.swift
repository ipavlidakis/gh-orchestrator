#if RUST_BACKEND_BRIDGE
import Foundation
import GitHubCore

/// Carries the sealed command to Rust and projects accepted Rust values into v2.
enum RustBackendViewerWriteCodec {
    enum Reply {
        case acknowledged, comment, lifecycle, merge
    }

    static func encode(
        _ operation: BackendXPCViewerWrite.Operation, generation: BackendXPCGeneration, command: UUID
    ) throws -> (code: UInt32, bytes: Data, reply: Reply) {
        var bytes = Data()
        RustBackendDashboardCodec.append(generation.configuration, to: &bytes)
        RustBackendDashboardCodec.append(generation.epoch, to: &bytes)
        RustBackendDashboardCodec.append(command, to: &bytes)
        let route: (code: UInt32, reply: Reply)
        switch operation {
        case .setFileViewed(let path, let viewed, let revision):
            try text(path, to: &bytes)
            bytes.append(viewed ? 1 : 0)
            try text(revision.id, to: &bytes)
            try text(revision.baseRefOid, to: &bytes)
            try text(revision.headRefOid, to: &bytes)
            route = (UInt32(GH_BRIDGE_VIEWER_WRITE_FILE), .acknowledged)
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
            route = (UInt32(GH_BRIDGE_VIEWER_WRITE_EDIT), .comment)
        case .updateLifecycle(let action, let expected):
            switch action {
            case .readyForReview: bytes.append(0)
            case .convertToDraft: bytes.append(1)
            case .close: bytes.append(2)
            case .reopen: bytes.append(3)
            }
            try text(expected.id, to: &bytes)
            switch expected.state {
            case .open: bytes.append(0)
            case .closed: bytes.append(1)
            case .merged: bytes.append(2)
            }
            bytes.append(expected.isDraft ? 1 : 0)
            route = (UInt32(GH_BRIDGE_VIEWER_WRITE_LIFECYCLE), .lifecycle)
        case .merge(let merge):
            switch merge.action {
            case .merge: bytes.append(0)
            case .enableAutoMerge: bytes.append(1)
            case .disableAutoMerge: bytes.append(2)
            }
            switch merge.method {
            case .merge: bytes.append(0)
            case .squash: bytes.append(1)
            case .rebase: bytes.append(2)
            }
            try text(merge.expectedHeadOID, to: &bytes)
            try text(merge.expectedBaseRefName, to: &bytes)
            bytes.append(merge.bypassRules ? 1 : 0)
            route = (UInt32(GH_BRIDGE_VIEWER_WRITE_MERGE), .merge)
        default:
            throw BackendXPCFailure.unavailable
        }
        guard bytes.count <= GH_BRIDGE_MAX_BODY else { throw BackendXPCFailure.capacityExceeded }
        return (route.code, bytes, route.reply)
    }

    static func decode(_ reply: Reply, bytes: Data) throws -> BackendXPCViewerWriteResult {
        var input = RustBackendSettingsCodec.Input(bytes)
        switch reply {
        case .acknowledged:
            guard bytes.isEmpty else { throw BackendXPCFailure.invalidMessage }
            return .acknowledged
        case .comment:
            let fields = try commentFields(&input)
            return .comment(try project(PRComment.self, fields: fields, input: input))
        case .lifecycle:
            let fields = try lifecycleFields(&input)
            return .lifecycle(try project(PRLifecycleStatus.self, fields: fields, input: input))
        case .merge:
            var fields: [String: Any] = ["id": try text(&input), "state": try text(&input)]
            if let request = try autoMerge(&input) { fields["autoMergeRequest"] = request }
            else { fields["autoMergeRequest"] = NSNull() }
            return .merge(try project(PRMergeUpdate.self, fields: fields, input: input))
        }
    }

    private static func project<T: Decodable>(
        _ type: T.Type, fields: [String: Any], input: RustBackendSettingsCodec.Input
    ) throws -> T {
        guard input.remaining == 0 else { throw BackendXPCFailure.invalidMessage }
        return try JSONDecoder().decode(type, from: JSONSerialization.data(withJSONObject: fields))
    }

    private static func lifecycleFields(_ input: inout RustBackendSettingsCodec.Input) throws -> [String: Any] {
        var status: [String: Any] = ["id": try text(&input)]
        switch try input.byte() {
        case 0: status["state"] = PRLifecycleStatus.State.open.rawValue
        case 1: status["state"] = PRLifecycleStatus.State.closed.rawValue
        case 2: status["state"] = PRLifecycleStatus.State.merged.rawValue
        default: throw BackendXPCFailure.invalidMessage
        }
        status["isDraft"] = try input.flag()
        status["isArchived"] = try optionalFlag(&input)
        status["viewerDidAuthor"] = try optionalFlag(&input)
        status["viewerCanClose"] = try optionalFlag(&input)
        status["viewerCanReopen"] = try optionalFlag(&input)
        if try input.flag() {
            var repository: [String: Any] = [
                "mergeCommitAllowed": try input.flag(),
                "squashMergeAllowed": try input.flag(),
                "rebaseMergeAllowed": try input.flag(),
                "autoMergeAllowed": try input.flag()
            ]
            repository["viewerPermission"] = try optionalText(&input)
            status["repository"] = repository
        }
        status["autoMergeRequest"] = try autoMerge(&input)
        return status
    }

    private static func autoMerge(_ input: inout RustBackendSettingsCodec.Input) throws -> [String: String]? {
        let method: PRMergeMethod
        switch try input.byte() {
        case 0: return nil
        case 1: method = .merge
        case 2: method = .squash
        case 3: method = .rebase
        default: throw BackendXPCFailure.invalidMessage
        }
        return ["mergeMethod": method.rawValue]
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
