import Foundation

/// Pull request metadata, review requests, and a page of checks for the head commit.
public struct PRSummary: Codable, Equatable, Sendable {
    public let id: String?
    public private(set) var locked: Bool?
    public private(set) var isArchived: Bool?
    public private(set) var viewerDidAuthor: Bool?
    public let viewerCanUpdate: Bool?
    public private(set) var viewerCanClose: Bool?
    public private(set) var viewerCanReopen: Bool?
    public var title: String
    public var body: String
    public var bodyHTML: String?
    public var state: String
    public private(set) var isDraft: Bool
    public let author: PRActor?
    public let createdAt: Date
    public let headRefName: String
    public let baseRefName: String
    public let additions: Int
    public let deletions: Int
    public let changedFiles: Int?
    public let mergeable: String
    public let reviewDecision: String?
    public let baseRefOid: String?
    public let headRefOid: String?
    public let mergeStateStatus: String?
    public let isMergeQueueEnabled: Bool?
    public let viewerCanMergeAsAdmin: Bool?
    public let viewerCanEnableAutoMerge: Bool?
    public let viewerCanDisableAutoMerge: Bool?
    public private(set) var repository: PRMergeRepository?
    public var autoMergeRequest: PRAutoMergeRequest?
    public var reviewRequests: PRConnection<PRReviewRequest>?
    /// The people who took part in the pull request.
    public var participants: Participants?
    public let commits: CommitConnection
    public private(set) var viewerCanAssign: Bool?
    public private(set) var viewerCanLabel: Bool?
    /// The assigned users and bots.
    public var assignees: PRConnection<PRReviewer>?
    public var labels: PRConnection<PRLabel>?
    public var milestone: PRMilestone?
    /// The issues that merging this pull request closes.
    public private(set) var closingIssuesReferences: PRConnection<PRLinkedIssue>?
    public private(set) var timelineCommits: PRTimelineCount?
    /// The base branch changes and force pushes in the timeline.
    public private(set) var timelineRefChanges: PRTimelineCount?
    /// The comments and reviews in the timeline.
    public private(set) var timelineComments: PRTimelineCount?

    /// The participant count and the first page of participants.
    public struct Participants: Codable, Equatable, Sendable {
        public let totalCount: Int
        public let nodes: [PRActor]
    }

    /// The total commit count and the commit nodes returned for this summary.
    public struct CommitConnection: Codable, Equatable, Sendable {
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
    public struct CommitNode: Codable, Equatable, Sendable {
        public let commit: Commit
    }
    /// The commit data used to read its combined check status.
    public struct Commit: Codable, Equatable, Sendable {
        public let statusCheckRollup: Rollup?
    }
    /// The check runs and legacy status contexts reported for a commit.
    public struct Rollup: Codable, Equatable, Sendable {
        public let state: String?
        public let contexts: PRConnection<PRCheck>
    }
    /// The currently loaded check contexts for the head commit.
    public var checks: [PRCheck] { commits.nodes.first?.commit.statusCheckRollup?.contexts.nodes ?? [] }
    /// The cursor metadata for the head commit's checks, if it has a rollup.
    public var checksPageInfo: PRPageInfo? { commits.nodes.first?.commit.statusCheckRollup?.contexts.pageInfo }

    /// The displayed lifecycle state to bind to a confirmation.
    public var lifecycleStatus: PRLifecycleStatus? {
        guard let id, let state = PRLifecycleStatus.State(rawValue: state) else { return nil }
        return PRLifecycleStatus(id: id, state: state, isDraft: isDraft, isArchived: isArchived, locked: locked,
                                 viewerDidAuthor: viewerDidAuthor, viewerCanClose: viewerCanClose,
                                 viewerCanReopen: viewerCanReopen, repository: repository,
                                 autoMergeRequest: autoMergeRequest)
    }

    /// Applies a confirmed lifecycle result for this pull request.
    public mutating func applyLifecycle(_ status: PRLifecycleStatus) {
        guard id == status.id else { return }
        state = status.state.rawValue
        isDraft = status.isDraft
        isArchived = status.isArchived
        locked = status.locked
        viewerDidAuthor = status.viewerDidAuthor
        viewerCanClose = status.viewerCanClose
        viewerCanReopen = status.viewerCanReopen
        repository = status.repository
        autoMergeRequest = status.autoMergeRequest
    }

    /// The revision displayed in the summary, when all required identifiers are available.
    public var reviewRevision: PRDiffRevision? {
        guard let id, !id.isEmpty, let baseRefOid, !baseRefOid.isEmpty, let headRefOid, !headRefOid.isEmpty else { return nil }
        return PRDiffRevision(id: id, baseRefOid: baseRefOid, headRefOid: headRefOid)
    }

    /// A known restriction from the displayed summary. GitHub evaluates authorization on submission.
    public func reviewRestriction(for event: PRReviewEvent) -> PRReviewRejection? {
        event.restriction(state: state, isArchived: isArchived, locked: locked, viewerDidAuthor: viewerDidAuthor,
                          permission: repository?.viewerPermission)
    }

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
