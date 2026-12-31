#if RUST_BACKEND_BRIDGE
import Foundation
import GitHubCoreModels

/// Projects bytes accepted by the Rust Conversation reader into existing v2 DTOs.
enum RustBackendViewerConversationCodec {
    enum Reply {
        case summary, activity, threads, replies, reviewers, lifecycleStatus, fileViewed, comment
        case labels, milestones, projects, ownerProjects, teams, projectItems, reviewRequests
    }

    private struct Envelope<Content: Decodable>: Decodable {
        let data: Content
    }

    private struct PullRequest<Fields: Decodable>: Decodable {
        struct Repository: Decodable { let pullRequest: Fields }
        let repository: Repository
    }

    private struct Activity: Decodable { let timelineItems: PRConnection<PRActivity> }
    private struct Threads: Decodable { let reviewThreads: PRConnection<PRThread> }
    private struct Replies: Decodable {
        struct Thread: Decodable { let comments: PRConnection<PRComment> }
        let node: Thread
    }
    private struct Reviewers: Decodable {
        struct Repository: Decodable { let assignableUsers: PRConnection<PRReviewer> }
        let repository: Repository
    }
    private struct Comment: Decodable { let node: PRComment }
    private struct Candidates: Decodable {
        /// An owner type without the connection leaves it out.
        struct Owner: Decodable {
            let projectsV2: PRConnection<PRProject>?
            let teams: PRConnection<PRTeam>?
        }
        struct Repository: Decodable {
            let labels: PRConnection<PRLabel>?
            let milestones: PRConnection<PRMilestone>?
            let projectsV2: PRConnection<PRProject>?
            let owner: Owner?
        }
        let repository: Repository
    }
    private struct ProjectItems: Decodable { let projectItems: PRConnection<PRProjectItem> }

    static func encode(
        _ operation: BackendXPCViewerRead.Operation, generation: BackendXPCGeneration, freshReads: Bool
    ) throws -> (code: UInt32, bytes: Data, reply: Reply) {
        var bytes = Data()
        withUnsafeBytes(of: generation.configuration.uuid) { bytes.append(contentsOf: $0) }
        withUnsafeBytes(of: generation.epoch.bigEndian) { bytes.append(contentsOf: $0) }
        switch operation {
        case .summary:
            return (UInt32(GH_BRIDGE_VIEWER_SUMMARY), bytes, .summary)
        case .activity(let after):
            try appendCursor(after, to: &bytes)
            return (UInt32(GH_BRIDGE_VIEWER_ACTIVITY), bytes, .activity)
        case .threads(let after):
            try appendCursor(after, to: &bytes)
            return (UInt32(GH_BRIDGE_VIEWER_THREADS), bytes, .threads)
        case .replies(let threadID, let after):
            try append(threadID, to: &bytes)
            try appendCursor(after, to: &bytes)
            return (UInt32(GH_BRIDGE_VIEWER_REPLIES), bytes, .replies)
        case .reviewers(let query, let after):
            return try search(GH_BRIDGE_VIEWER_REVIEWERS, query, after, bytes, .reviewers)
        case .labels(let query, let after):
            return try search(GH_BRIDGE_VIEWER_LABELS, query, after, bytes, .labels)
        case .milestones(let query, let after):
            return try search(GH_BRIDGE_VIEWER_MILESTONES, query, after, bytes, .milestones)
        case .projects(.repository, let query, let after):
            return try search(GH_BRIDGE_VIEWER_REPOSITORY_PROJECTS, query, after, bytes, .projects)
        case .projects(.owner, let query, let after):
            return try search(GH_BRIDGE_VIEWER_OWNER_PROJECTS, query, after, bytes, .ownerProjects)
        case .teams(let query, let after):
            return try search(GH_BRIDGE_VIEWER_TEAMS, query, after, bytes, .teams)
        case .projectItems:
            return (UInt32(GH_BRIDGE_VIEWER_PROJECT_ITEMS), bytes, .projectItems)
        case .reviewRequests:
            return (UInt32(GH_BRIDGE_VIEWER_REVIEW_REQUESTS), bytes, .reviewRequests)
        case .lifecycleStatus:
            return (UInt32(GH_BRIDGE_VIEWER_LIFECYCLE_STATUS), bytes, .lifecycleStatus)
        case .fileViewed(let path, let after, let expected) where freshReads:
            try append(path, to: &bytes)
            try appendCursor(after, to: &bytes)
            try append(expected.id, to: &bytes)
            try append(expected.baseRefOid, to: &bytes)
            try append(expected.headRefOid, to: &bytes)
            return (UInt32(GH_BRIDGE_VIEWER_FILE_VIEWED), bytes, .fileViewed)
        case .comment(let target) where freshReads:
            switch target.kind {
            case .issue: bytes.append(0)
            case .review: bytes.append(1)
            case .reviewBody: bytes.append(2)
            }
            try append(target.id, to: &bytes)
            try append(target.pullRequestID, to: &bytes)
            return (UInt32(GH_BRIDGE_VIEWER_COMMENT), bytes, .comment)
        default:
            throw BackendXPCFailure.unavailable
        }
    }

    static func decode(_ reply: Reply, bytes: Data) throws -> BackendXPCViewerReadResult {
        guard bytes.count <= GH_BRIDGE_MAX_LARGE_BODY else { throw BackendXPCFailure.responseTooLarge }
        let decoder = gitHubDecoder()
        func payload<T: Decodable>(_ type: T.Type) throws -> T {
            try decoder.decode(Envelope<T>.self, from: bytes).data
        }
        do {
            switch reply {
            case .summary:
                return .summary(try payload(PullRequest<PRSummary>.self).repository.pullRequest)
            case .activity:
                return .activity(try payload(PullRequest<Activity>.self).repository.pullRequest.timelineItems)
            case .threads:
                return .threads(try payload(PullRequest<Threads>.self).repository.pullRequest.reviewThreads)
            case .replies:
                return .replies(try payload(Replies.self).node.comments)
            case .reviewers:
                return .reviewers(try payload(Reviewers.self).repository.assignableUsers)
            case .labels:
                return .labels(try page(payload(Candidates.self).repository.labels))
            case .milestones:
                return .milestones(try page(payload(Candidates.self).repository.milestones))
            case .projects:
                return .projects(try page(payload(Candidates.self).repository.projectsV2))
            case .ownerProjects:
                return .projects(try page(payload(Candidates.self).repository.owner?.projectsV2))
            case .teams:
                return .teams(try page(payload(Candidates.self).repository.owner?.teams))
            case .projectItems:
                return .projectItems(try payload(PullRequest<ProjectItems>.self).repository.pullRequest.projectItems)
            case .reviewRequests:
                return .reviewRequests(try payload(PullRequest<PRReviewersUpdate>.self).repository.pullRequest)
            case .lifecycleStatus:
                return .lifecycleStatus(try payload(PullRequest<PRLifecycleStatus>.self).repository.pullRequest)
            case .fileViewed:
                guard bytes.count == 1, let value = bytes.first, value <= 1 else {
                    throw BackendXPCFailure.invalidMessage
                }
                return .fileViewed(value == 1)
            case .comment:
                return .comment(try payload(Comment.self).node)
            }
        } catch {
            throw BackendXPCFailure.invalidMessage
        }
    }

    /// Decodes GitHub's own field names and date format.
    static func gitHubDecoder() -> JSONDecoder {
        let decoder = JSONDecoder()
        let dates = GitHubDates()
        decoder.dateDecodingStrategy = .custom { input in
            let value = try input.singleValueContainer().decode(String.self)
            guard let date = dates.parse(value) else { throw BackendXPCFailure.invalidMessage }
            return date
        }
        return decoder
    }

    /// Rust rejects a reply without a required connection. Only an owner can lack one.
    private static func page<Node>(_ page: PRConnection<Node>?) -> PRConnection<Node> {
        page ?? PRConnection(nodes: [], pageInfo: PRPageInfo(hasNextPage: false, endCursor: nil))
    }

    private static func search(
        _ code: Int, _ query: String, _ after: String?, _ envelope: Data, _ reply: Reply
    ) throws -> (code: UInt32, bytes: Data, reply: Reply) {
        var bytes = envelope
        try append(query, to: &bytes)
        try appendCursor(after, to: &bytes)
        return (UInt32(code), bytes, reply)
    }

    private static func appendCursor(_ value: String?, to bytes: inout Data) throws {
        guard bytes.count < GH_BRIDGE_MAX_DASHBOARD_INPUT else { throw BackendXPCFailure.capacityExceeded }
        if let value {
            bytes.append(1)
            try append(value, to: &bytes)
        } else {
            bytes.append(0)
        }
    }

    private static func append(_ value: String, to bytes: inout Data) throws {
        guard let count = UInt16(exactly: value.utf8.count),
              bytes.count + 2 + Int(count) <= GH_BRIDGE_MAX_DASHBOARD_INPUT else {
            throw BackendXPCFailure.capacityExceeded
        }
        withUnsafeBytes(of: count.bigEndian) { bytes.append(contentsOf: $0) }
        bytes.append(contentsOf: value.utf8)
    }

    private final class GitHubDates: @unchecked Sendable {
        private let lock = NSLock()
        private let fractional = ISO8601DateFormatter()
        private let whole = ISO8601DateFormatter()

        init() {
            fractional.formatOptions = [.withInternetDateTime, .withFractionalSeconds]
            whole.formatOptions = [.withInternetDateTime]
        }

        func parse(_ value: String) -> Date? {
            lock.withLock { fractional.date(from: value) ?? whole.date(from: value) }
        }
    }
}
#endif
