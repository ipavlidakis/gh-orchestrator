#if RUST_BACKEND_BRIDGE
import Foundation
import GitHubCoreModels

/// Carries the sealed command to Rust and projects accepted Rust values into v2.
enum RustBackendViewerWriteCodec {
    enum Reply: Equatable {
        case acknowledged, fileViewed, comment, lifecycle, merge, text, description, reviewers, resolution, reaction, review
        case metadata, reviewRequests, projectItem
        case confirmedComment, confirmedReview

        var isConfirmation: Bool { self == .confirmedComment || self == .confirmedReview }
    }

    static func encode(
        _ operation: BackendXPCViewerWrite.Operation, generation: BackendXPCGeneration, command: UUID
    ) throws -> (code: UInt32, bytes: Data, reply: Reply) {
        var bytes = envelope(generation, command)
        let route: (code: UInt32, reply: Reply)
        switch operation {
        case .setFileViewed(let path, let viewed, let revision):
            try text(path, to: &bytes)
            bytes.append(viewed ? 1 : 0)
            try encode(revision, to: &bytes)
            route = (UInt32(GH_BRIDGE_VIEWER_WRITE_FILE), .fileViewed)
        case .updateComment(let target, let body, let version):
            switch target.kind {
            case .issue: bytes.append(0)
            case .review: bytes.append(1)
            case .reviewBody: bytes.append(2)
            }
            try text(target.id, to: &bytes)
            try text(target.pullRequestID, to: &bytes)
            try text(body, to: &bytes)
            try text(version.body, to: &bytes)
            if let date = version.lastEditedAt {
                bytes.append(1)
                try encode(date, to: &bytes)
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
            case .archive: bytes.append(4)
            case .unarchive: bytes.append(5)
            case .lock: bytes.append(6)
            case .unlock: bytes.append(7)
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
        case .updateText(let title, let body, let expectedTitle, let expectedBody):
            try text(title, to: &bytes)
            try text(body, to: &bytes)
            try text(expectedTitle, to: &bytes)
            try text(expectedBody, to: &bytes)
            route = (UInt32(GH_BRIDGE_VIEWER_WRITE_TEXT), .text)
        case .setDescriptionTask(let offset, let checked, let expectedBody):
            RustBackendDashboardCodec.append(Int64(offset), to: &bytes)
            bytes.append(checked ? 1 : 0)
            try text(expectedBody, to: &bytes)
            route = (UInt32(GH_BRIDGE_VIEWER_WRITE_TASK), .description)
        case .requestReviewers(let ids):
            try texts(ids, to: &bytes)
            route = (UInt32(GH_BRIDGE_VIEWER_WRITE_REVIEWERS), .reviewers)
        case .updateReviewers(let addUserIDs, let addTeamIDs, let removeIDs):
            bytes.append(0)
            for ids in [addUserIDs, addTeamIDs, removeIDs] { try texts(ids, to: &bytes) }
            route = (UInt32(GH_BRIDGE_VIEWER_WRITE_METADATA), .reviewRequests)
        case .setAssignees(let ids, let expected):
            bytes.append(1)
            for ids in [ids, expected] { try texts(ids, to: &bytes) }
            route = (UInt32(GH_BRIDGE_VIEWER_WRITE_METADATA), .metadata)
        case .setLabels(let ids, let expected):
            bytes.append(2)
            for ids in [ids, expected] { try texts(ids, to: &bytes) }
            route = (UInt32(GH_BRIDGE_VIEWER_WRITE_METADATA), .metadata)
        case .setMilestone(let id, let expected):
            bytes.append(3)
            for id in [id, expected] { try optionalText(id, to: &bytes) }
            route = (UInt32(GH_BRIDGE_VIEWER_WRITE_METADATA), .metadata)
        case .addProjectItem(let projectID):
            bytes.append(4)
            try text(projectID, to: &bytes)
            route = (UInt32(GH_BRIDGE_VIEWER_WRITE_METADATA), .projectItem)
        case .removeProjectItem(let projectID, let itemID):
            bytes.append(5)
            for id in [projectID, itemID] { try text(id, to: &bytes) }
            route = (UInt32(GH_BRIDGE_VIEWER_WRITE_METADATA), .projectItem)
        case .setProjectStatus(let projectID, let itemID, let optionID, let expected):
            bytes.append(6)
            for id in [projectID, itemID] { try text(id, to: &bytes) }
            for id in [optionID, expected] { try optionalText(id, to: &bytes) }
            route = (UInt32(GH_BRIDGE_VIEWER_WRITE_METADATA), .projectItem)
        case .deleteComment(let id):
            try text(id, to: &bytes)
            RustBackendDashboardCodec.append(UUID(), to: &bytes)
            route = (UInt32(GH_BRIDGE_VIEWER_WRITE_DELETE), .acknowledged)
        case .setResolved(let thread, let resolved):
            try text(thread, to: &bytes)
            bytes.append(resolved ? 1 : 0)
            route = (UInt32(GH_BRIDGE_VIEWER_WRITE_RESOLVE), .resolution)
        case .setReaction(let id, let content, let added):
            try text(id, to: &bytes)
            guard let index = PRReactionContent.allCases.firstIndex(of: content), let code = UInt8(exactly: index) else {
                throw BackendXPCFailure.invalidMessage
            }
            bytes.append(code)
            bytes.append(added ? 1 : 0)
            route = (UInt32(GH_BRIDGE_VIEWER_WRITE_REACT), .reaction)
        case .addComment(let id, let body):
            try text(id, to: &bytes)
            try text(body, to: &bytes)
            route = (UInt32(GH_BRIDGE_VIEWER_WRITE_ADD_COMMENT), .comment)
        case .reply(let thread, let body):
            try text(thread, to: &bytes)
            try text(body, to: &bytes)
            route = (UInt32(GH_BRIDGE_VIEWER_WRITE_REPLY), .comment)
        case .addLineComment(let selection, let body, let revision):
            try encode(selection, to: &bytes)
            try text(body, to: &bytes)
            try encode(revision, to: &bytes)
            route = (UInt32(GH_BRIDGE_VIEWER_WRITE_LINE_COMMENT), .comment)
        case .addFileComment(let path, let body, let revision):
            try text(path, to: &bytes)
            try text(body, to: &bytes)
            try encode(revision, to: &bytes)
            route = (UInt32(GH_BRIDGE_VIEWER_WRITE_FILE_COMMENT), .comment)
        case .submitReview(let review):
            RustBackendDashboardCodec.append(UUID(), to: &bytes)
            try encode(review.revision, to: &bytes)
            switch review.event {
            case .comment: bytes.append(0)
            case .approve: bytes.append(1)
            case .requestChanges: bytes.append(2)
            }
            try text(review.body, to: &bytes)
            guard let count = UInt32(exactly: review.annotations.count) else { throw BackendXPCFailure.capacityExceeded }
            RustBackendDashboardCodec.append(count, to: &bytes)
            for annotation in review.annotations {
                try encode(annotation.selection, to: &bytes)
                try text(annotation.body, to: &bytes)
            }
            route = (UInt32(GH_BRIDGE_VIEWER_WRITE_REVIEW), .review)
        }
        guard bytes.count <= GH_BRIDGE_MAX_BODY else { throw BackendXPCFailure.capacityExceeded }
        return (route.code, bytes, route.reply)
    }

    static func encodeConfirmation(
        _ operation: BackendXPCViewerRead.Operation, generation: BackendXPCGeneration, request: UUID
    ) throws -> (code: UInt32, bytes: Data, reply: Reply)? {
        var bytes = envelope(generation, request)
        let route: (UInt32, Reply)
        switch operation {
        case .confirmComment(let thread, let confirmation):
            bytes.append(thread == nil ? 0 : 1)
            if let thread { try text(thread, to: &bytes) }
            try encode(confirmation, to: &bytes)
            route = (UInt32(GH_BRIDGE_VIEWER_CONFIRM_COMMENT), .confirmedComment)
        case .confirmLineComment(let selection, let confirmation):
            try encode(selection, to: &bytes)
            try encode(confirmation, to: &bytes)
            route = (UInt32(GH_BRIDGE_VIEWER_CONFIRM_LINE), .confirmedComment)
        case .confirmFileComment(let path, let confirmation):
            try text(path, to: &bytes)
            try encode(confirmation, to: &bytes)
            route = (UInt32(GH_BRIDGE_VIEWER_CONFIRM_FILE_COMMENT), .confirmedComment)
        case .confirmReview(let attempt):
            RustBackendDashboardCodec.append(attempt, to: &bytes)
            route = (UInt32(GH_BRIDGE_VIEWER_CONFIRM_REVIEW), .confirmedReview)
        default: return nil
        }
        guard bytes.count <= GH_BRIDGE_MAX_BODY else { throw BackendXPCFailure.capacityExceeded }
        return (route.0, bytes, route.1)
    }

    static func decode(_ reply: Reply, bytes: Data) throws -> BackendXPCViewerWriteResult {
        var input = RustBackendSettingsCodec.Input(bytes)
        switch reply {
        case .acknowledged, .fileViewed:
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
        case .text:
            let fields: [String: String] = ["id": try text(&input), "title": try text(&input), "body": try text(&input), "bodyHTML": try text(&input)]
            return .text(try project(PRTextUpdate.self, fields: fields, input: input))
        case .description:
            let fields: [String: String] = ["id": try text(&input), "body": try text(&input), "bodyHTML": try text(&input)]
            return .description(try project(PRDescriptionUpdate.self, fields: fields, input: input))
        case .reviewers:
            let fields = try reviewerFields(&input)
            return .reviewers(try project(PRReviewersUpdate.self, fields: fields, input: input))
        case .metadata:
            return .metadata(try RustBackendViewerConversationCodec.gitHubDecoder().decode(PRMetadata.self, from: bytes))
        case .reviewRequests:
            return .reviewers(try RustBackendViewerConversationCodec.gitHubDecoder().decode(PRReviewersUpdate.self, from: bytes))
        case .projectItem:
            return .projectItem(try RustBackendViewerConversationCodec.gitHubDecoder().decode(PRProjectUpdate.self, from: bytes))
        case .resolution:
            let fields: [String: Any] = [
                "id": try text(&input), "isResolved": try input.flag(),
                "viewerCanResolve": try input.flag(), "viewerCanUnresolve": try input.flag()
            ]
            return .resolution(try project(PRThreadResolution.self, fields: fields, input: input))
        case .reaction:
            let fields: [String: Any] = [
                "id": try text(&input), "viewerCanReact": try input.flag(), "reactionGroups": try reactionGroups(&input)
            ]
            return .reaction(try project(PRReactionSubject.self, fields: fields, input: input))
        case .review:
            let fields = try activityFields(&input)
            return .review(try project(PRActivity.self, fields: fields, input: input))
        case .confirmedComment, .confirmedReview:
            throw BackendXPCFailure.invalidMessage
        }
    }

    static func decodeConfirmation(_ reply: Reply, bytes: Data) throws -> BackendXPCViewerReadResult {
        var input = RustBackendSettingsCodec.Input(bytes)
        switch reply {
        case .confirmedComment:
            guard !bytes.isEmpty else { return .confirmedComment(nil) }
            let fields = try commentFields(&input)
            return .confirmedComment(try project(PRComment.self, fields: fields, input: input))
        case .confirmedReview:
            guard !bytes.isEmpty else { return .confirmedReview(nil) }
            let fields = try activityFields(&input)
            return .confirmedReview(try project(PRActivity.self, fields: fields, input: input))
        default:
            throw BackendXPCFailure.invalidMessage
        }
    }

    private static func envelope(_ generation: BackendXPCGeneration, _ id: UUID) -> Data {
        var bytes = Data()
        RustBackendDashboardCodec.append(generation.configuration, to: &bytes)
        RustBackendDashboardCodec.append(generation.epoch, to: &bytes)
        RustBackendDashboardCodec.append(id, to: &bytes)
        return bytes
    }

    private static func encode(_ revision: PRDiffRevision, to bytes: inout Data) throws {
        try text(revision.id, to: &bytes)
        try text(revision.baseRefOid, to: &bytes)
        try text(revision.headRefOid, to: &bytes)
    }

    private static func encode(_ selection: PRDiffLineSelection, to bytes: inout Data) throws {
        try text(selection.path, to: &bytes)
        RustBackendDashboardCodec.append(Int64(selection.start), to: &bytes)
        RustBackendDashboardCodec.append(Int64(selection.end), to: &bytes)
        bytes.append(selection.startSide == .right ? 1 : 0)
        bytes.append(selection.endSide == .right ? 1 : 0)
    }

    private static func encode(_ confirmation: PRCommentConfirmation, to bytes: inout Data) throws {
        try text(confirmation.body, to: &bytes)
        try encode(confirmation.started, to: &bytes)
        guard let count = UInt32(exactly: confirmation.knownIDs.count) else { throw BackendXPCFailure.capacityExceeded }
        RustBackendDashboardCodec.append(count, to: &bytes)
        for id in confirmation.knownIDs { try text(id, to: &bytes) }
    }

    private static func encode(_ date: Date, to bytes: inout Data) throws {
        guard let (seconds, nanos) = RustBackendSettingsCodec.timeParts(date) else { throw BackendXPCFailure.invalidMessage }
        RustBackendDashboardCodec.append(seconds, to: &bytes)
        RustBackendDashboardCodec.append(nanos, to: &bytes)
    }

    private static func project<T: Decodable>(
        _ type: T.Type, fields: [String: Any], input: RustBackendSettingsCodec.Input
    ) throws -> T {
        guard input.remaining == 0 else { throw BackendXPCFailure.invalidMessage }
        return try JSONDecoder().decode(type, from: JSONSerialization.data(withJSONObject: fields))
    }

    private static func reviewerFields(_ input: inout RustBackendSettingsCodec.Input) throws -> [String: Any] {
        let id = try text(&input)
        var page: [String: Any] = ["hasNextPage": try input.flag()]
        page["endCursor"] = try optionalText(&input)
        let count = Int(try input.integer(UInt32.self))
        let nodes: [[String: Any]] = try input.rows(count, minimum: 5) { input in
            var request: [String: Any] = ["id": try text(&input)]
            switch try input.byte() {
            case 0: break
            case 1: request["requestedReviewer"] = ["__typename": "Team"]
            case 2:
                var reviewer = ["id": try text(&input), "login": try text(&input)]
                reviewer["name"] = try optionalText(&input)
                reviewer["avatarUrl"] = try optionalText(&input)
                reviewer["url"] = try optionalText(&input)
                request["requestedReviewer"] = reviewer
            default: throw BackendXPCFailure.invalidMessage
            }
            return request
        }
        return ["id": id, "reviewRequests": ["nodes": nodes, "pageInfo": page]]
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
        status["locked"] = try optionalFlag(&input)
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
        fields["author"] = try authorFields(&input)
        if let review = try optionalText(&input) { fields["pullRequestReview"] = ["id": review] }
        if let parent = try optionalText(&input) { fields["pullRequest"] = ["id": parent] }
        fields["viewerDidAuthor"] = try optionalFlag(&input)
        fields["viewerCanDelete"] = try optionalFlag(&input)
        fields["viewerCanUpdate"] = try optionalFlag(&input)
        if try input.flag() { fields["lastEditedAt"] = try input.date().timeIntervalSinceReferenceDate }
        fields["viewerCanReact"] = try optionalFlag(&input)
        if try input.flag() { fields["reactionGroups"] = try reactionGroups(&input) }
        return fields
    }

    private static func activityFields(_ input: inout RustBackendSettingsCodec.Input) throws -> [String: Any] {
        var fields: [String: Any] = [
            "id": try text(&input), "__typename": try text(&input), "body": try text(&input)
        ]
        fields["bodyHTML"] = try optionalText(&input)
        fields["url"] = try optionalText(&input)
        fields["createdAt"] = try input.date().timeIntervalSinceReferenceDate
        fields["author"] = try authorFields(&input)
        fields["state"] = try optionalText(&input)
        if try input.flag() { fields["comments"] = ["totalCount": try input.integer(Int64.self)] }
        fields["viewerDidAuthor"] = try optionalFlag(&input)
        fields["viewerCanDelete"] = try optionalFlag(&input)
        fields["viewerCanUpdate"] = try optionalFlag(&input)
        if try input.flag() { fields["lastEditedAt"] = try input.date().timeIntervalSinceReferenceDate }
        fields["viewerCanReact"] = try optionalFlag(&input)
        if try input.flag() { fields["reactionGroups"] = try reactionGroups(&input) }
        return fields
    }

    private static func authorFields(_ input: inout RustBackendSettingsCodec.Input) throws -> [String: String]? {
        guard try input.flag() else { return nil }
        var author = ["login": try text(&input)]
        author["avatarUrl"] = try optionalText(&input)
        author["url"] = try optionalText(&input)
        return author
    }
    private static func reactionGroups(_ input: inout RustBackendSettingsCodec.Input) throws -> [[String: Any]] {
        let count = Int(try input.byte())
        let content = PRReactionContent.allCases
        return try input.rows(count, minimum: 10) { input in
            let index = Int(try input.byte())
            guard content.indices.contains(index) else { throw BackendXPCFailure.invalidMessage }
            return [
                "content": content[index].rawValue,
                "viewerHasReacted": try input.flag(),
                "reactors": ["totalCount": try input.integer(Int64.self)]
            ]
        }
    }

    private static func text(_ value: String, to bytes: inout Data) throws {
        guard let count = UInt32(exactly: value.utf8.count),
              bytes.count + MemoryLayout<UInt32>.size + Int(count) <= GH_BRIDGE_MAX_BODY else {
            throw BackendXPCFailure.capacityExceeded
        }
        withUnsafeBytes(of: count.bigEndian) { bytes.append(contentsOf: $0) }
        bytes.append(contentsOf: value.utf8)
    }

    private static func texts(_ values: [String], to bytes: inout Data) throws {
        guard let count = UInt32(exactly: values.count) else { throw BackendXPCFailure.capacityExceeded }
        RustBackendDashboardCodec.append(count, to: &bytes)
        for value in values { try text(value, to: &bytes) }
    }

    private static func optionalText(_ value: String?, to bytes: inout Data) throws {
        bytes.append(value == nil ? 0 : 1)
        if let value { try text(value, to: &bytes) }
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
