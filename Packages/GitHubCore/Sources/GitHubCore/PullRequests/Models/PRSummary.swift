import Foundation

/// Pull request metadata, review requests, and a page of checks for the head commit.
public struct PRSummary: Decodable, Sendable {
    public let id: String?
    public let locked: Bool?
    public let viewerCanUpdate: Bool?
    public var title: String
    public var body: String
    public var bodyHTML: String?
    public var state: String
    public let isDraft: Bool
    public let author: PRActor?
    public let createdAt: Date
    public let headRefName: String
    public let baseRefName: String
    public let additions: Int
    public let deletions: Int
    public let changedFiles: Int?
    public let mergeable: String
    public let reviewDecision: String?
    public let headRefOid: String?
    public let mergeStateStatus: String?
    public let isMergeQueueEnabled: Bool?
    public let viewerCanMergeAsAdmin: Bool?
    public let viewerCanEnableAutoMerge: Bool?
    public let viewerCanDisableAutoMerge: Bool?
    public let repository: PRMergeRepository?
    public var autoMergeRequest: PRAutoMergeRequest?
    public var reviewRequests: PRConnection<PRReviewRequest>?
    public let commits: CommitConnection

    /// The total commit count and the commit nodes returned for this summary.
    public struct CommitConnection: Decodable, Sendable {
        public let totalCount: Int?
        public let nodes: [CommitNode]

        private enum CodingKeys: String, CodingKey { case totalCount, nodes }

        /// Decodes the commit count, with optional nodes when the request includes check details.
        public init(from decoder: any Decoder) throws {
            let values = try decoder.container(keyedBy: CodingKeys.self)
            totalCount = try values.decodeIfPresent(Int.self, forKey: .totalCount)
            nodes = try values.decodeIfPresent([CommitNode].self, forKey: .nodes) ?? []
        }
    }
    /// A commit in the summary's GraphQL commit connection.
    public struct CommitNode: Decodable, Sendable {
        public let commit: Commit
    }
    /// The commit data used to read its combined check status.
    public struct Commit: Decodable, Sendable {
        public let statusCheckRollup: Rollup?
    }
    /// The check runs and legacy status contexts reported for a commit.
    public struct Rollup: Decodable, Sendable {
        public let contexts: PRConnection<PRCheck>
    }
    /// The currently loaded check contexts for the head commit.
    public var checks: [PRCheck] { commits.nodes.first?.commit.statusCheckRollup?.contexts.nodes ?? [] }
    /// The cursor metadata for the head commit's checks, if it has a rollup.
    public var checksPageInfo: PRPageInfo? { commits.nodes.first?.commit.statusCheckRollup?.contexts.pageInfo }

    /// Checks whether the loaded summary permits an immediate merge with the selected method.
    ///
    /// Set `bypassRules` to evaluate an administrative bypass when branch rules block the merge.
    public func canMerge(method: PRMergeMethod, bypassRules: Bool = false) -> Bool {
        guard state == "OPEN", !isDraft, mergeable == "MERGEABLE", isMergeQueueEnabled == false,
              repository?.canWrite == true, repository?.methods.contains(method) == true,
              id?.isEmpty == false, headRefOid?.isEmpty == false,
              !bypassRules || viewerCanMergeAsAdmin == true else { return false }
        return ["CLEAN", "HAS_HOOKS", "UNSTABLE"].contains(mergeStateStatus ?? "") ||
            (bypassRules && ["BLOCKED", "BEHIND"].contains(mergeStateStatus ?? ""))
    }

    /// Checks whether the loaded summary permits enabling automatic merge with the selected method.
    public func canEnableAutoMerge(method: PRMergeMethod) -> Bool {
        state == "OPEN" && !isDraft && mergeable == "MERGEABLE" && isMergeQueueEnabled == false &&
            viewerCanEnableAutoMerge == true && repository?.autoMergeAllowed == true &&
            repository?.canWrite == true && repository?.methods.contains(method) == true && autoMergeRequest == nil &&
            id?.isEmpty == false && headRefOid?.isEmpty == false
    }
}
